// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Replays a document's action log into an ordered list of drawing
//! operations.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use art_format::{Action, ActionKind, Document, Matrix, PenSettings, Rgb};

use crate::affine::Affine;

/// Pen state that applies to a stroke.
#[derive(Debug, Clone, PartialEq)]
pub struct Pen {
    /// 0 marker, 1 pencil, 2 chisel (45° calligraphy nib).
    pub kind: u32,
    pub color: Rgb,
    pub settings: PenSettings,
    pub eraser: bool,
}

/// Something to draw with the pen: layer-space points with pressure 0..1.
/// Shapes are also drawn this way, as point lists at full pressure.
#[derive(Debug, Clone)]
pub struct StrokeOp {
    /// Index into the action log, for reporting.
    pub action: usize,
    pub layer: u32,
    pub pen: Pen,
    pub points: Vec<(f64, f64, f64)>,
    /// Freehand strokes get Mischief's curve fitting; shapes don't.
    pub freehand: bool,
}

/// One step of the replay, in log order.
#[derive(Debug, Clone)]
pub enum Op {
    Draw(StrokeOp),
    /// Draw `Document::images[image]` on `layer`. `to_layer` maps image
    /// coordinates (u, v in 0..1, v pointing down) to layer space.
    Image {
        action: usize,
        layer: u32,
        image: u32,
        to_layer: Affine,
    },
    /// Composite layer `from` onto layer `into`, then empty `from`.
    Merge {
        action: usize,
        into: u32,
        from: u32,
        opacity_src: f32,
        opacity_dst: f32,
    },
    /// Clear the layer inside `rect` (`[x, y, w, h]`, y up), which
    /// `to_layer` (the pen transform: the view it was made in) maps into
    /// the layer.
    Cut {
        action: usize,
        layer: u32,
        rect: [f32; 4],
        to_layer: Affine,
    },
    /// Draw sketch layer `from` into `layer`, as Mischief does: the
    /// sketch's content (its ops, through the sketch layer's own matrix)
    /// is mapped by `source` (the view when it was copied) into the window
    /// it was copied from, clipped there to `rect` (`[x, y, w, h]`), then
    /// placed by `place` (the paste's own transform, then the pen
    /// transform) into the layer.
    Paste {
        action: usize,
        layer: u32,
        from: u32,
        rect: [f32; 4],
        source: Affine,
        place: Affine,
    },
}

impl Op {
    /// The action log entry this op replays.
    pub fn action(&self) -> usize {
        match self {
            Op::Draw(s) => s.action,
            Op::Image { action, .. } | Op::Merge { action, .. } | Op::Cut { action, .. } | Op::Paste { action, .. } => *action,
        }
    }

    /// Corners of a paste's clip rectangle in the layer it pastes into.
    pub fn paste_clip(rect: &[f32; 4], place: &Affine) -> [(f64, f64); 4] {
        let [x, y, w, h] = rect.map(f64::from);
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(px, py)| {
            let (qx, qy, _) = place.apply((px, py, 0.0));
            (qx, qy)
        })
    }

    /// Corners of a cut in its layer.
    pub fn cut_corners(rect: &[f32; 4], to_layer: &Affine) -> [(f64, f64); 4] {
        Self::paste_clip(rect, to_layer)
    }
}

/// A hidden sketch layer's content, which pastes draw from.
#[derive(Debug, Clone)]
pub struct Sketch {
    /// Unique to this content (copies keep it), so drawings of it can be
    /// cached even though undo can reuse its layer number.
    pub id: u64,
    /// The sketch layer's own matrix (the copied layer's, when copied).
    pub matrix: Affine,
    /// Its ops, in the sketch layer's coordinates.
    pub ops: Vec<Op>,
}

impl Sketch {
    /// Content → layer for a paste of this sketch.
    pub fn to_layer(&self, source: &Affine, place: &Affine) -> Affine {
        place.then_after(source).then_after(&self.matrix)
    }
}

#[derive(Debug, Default)]
pub struct Replay {
    pub ops: Vec<Op>,
    /// Each hidden sketch layer's content, which pastes draw from.
    pub sketch: HashMap<u32, Sketch>,
    /// Actions that were skipped or only partly understood.
    pub warnings: Vec<String>,
}

impl Replay {
    /// The drawing operations' strokes, in order.
    pub fn strokes(&self) -> impl Iterator<Item = &StrokeOp> {
        self.ops.iter().filter_map(|op| match op {
            Op::Draw(s) => Some(s),
            _ => None,
        })
    }
}

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// Pen state while walking a list of actions.
#[derive(Debug, Clone)]
struct PenState {
    pen: Pen,
    transform: (Matrix, f32),
}

impl PenState {
    fn new(doc: &Document) -> Self {
        let pen = Pen { kind: doc.pen.kind, color: doc.pen.color, settings: doc.pen.settings, eraser: doc.pen.is_eraser };
        PenState { pen, transform: (IDENTITY, 1.0) }
    }

    /// Applies a pen-state action; returns false if `kind` isn't one.
    fn update(&mut self, kind: &ActionKind) -> bool {
        match kind {
            ActionKind::PenSettings { kind, settings } => {
                self.pen.kind = *kind;
                self.pen.settings = *settings;
            }
            ActionKind::PenColor(c) => self.pen.color = *c,
            ActionKind::PenEraser(e) => self.pen.eraser = *e,
            // Strokes are recorded in the coordinates of the view they were
            // drawn in. The pen transform maps them into the layer, and its
            // zoom scales the brush, whose size is fixed on screen.
            ActionKind::PenTransform { matrix, zoom } => self.transform = (*matrix, *zoom),
            _ => return false,
        }
        true
    }

    /// A stroke or shape action as something to draw, if it is one. Both
    /// are recorded in the coordinates of the view they were drawn in
    /// (a shape's angle is its own turn, 0 even on a rotated canvas), so
    /// both go through the pen transform.
    fn drawable(&self, kind: &ActionKind, action: usize, layer: u32) -> Option<StrokeOp> {
        let (raw, freehand): (Vec<(f64, f64, f64)>, bool) = match kind {
            ActionKind::Stroke(stroke) => (stroke.points().collect(), true),
            ActionKind::Line(_) | ActionKind::Polyline { .. } | ActionKind::Rect { .. } | ActionKind::Ellipse { .. } => {
                (shape_points(kind)?, false)
            }
            _ => return None,
        };
        let m = self.transform.0.map(f64::from);
        // Column-major 4x4 matrix applied to (x, y, 0, 1).
        let points = raw.into_iter().map(|(x, y, p)| (m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13], p)).collect();
        let mut pen = self.pen.clone();
        pen.settings.size *= self.transform.1;
        Some(StrokeOp { action, layer, pen, points, freehand })
    }
}

/// Replays the action log one action at a time, so an editor can extend a
/// replay as actions are appended (and restore a saved copy on undo).
#[derive(Debug, Clone)]
pub struct Replayer {
    state: PenState,
}

impl Replayer {
    pub fn new(doc: &Document) -> Self {
        Replayer { state: PenState::new(doc) }
    }

    /// The current pen (one for all layers, as in Mischief).
    pub fn pen(&self) -> &Pen {
        &self.state.pen
    }

    /// The current pen transform and its zoom.
    pub fn transform(&self) -> (Matrix, f32) {
        self.state.transform
    }

    /// Pen-state actions that set the current state (transform, settings,
    /// colour, eraser), for copying drawings into another log.
    pub fn state_actions(&self) -> [ActionKind; 4] {
        let s = &self.state;
        [
            ActionKind::PenTransform { matrix: s.transform.0, zoom: s.transform.1 },
            ActionKind::PenSettings { kind: s.pen.kind, settings: s.pen.settings },
            ActionKind::PenColor(s.pen.color),
            ActionKind::PenEraser(s.pen.eraser),
        ]
    }

    /// Replays action `i`, appending any drawing operation to `out.ops`.
    pub fn step(&mut self, i: usize, action: &Action, out: &mut Replay) {
        let state = &mut self.state;
        let kind = &action.kind;
        if state.update(kind) {
            return;
        }
        if let Some(stroke) = state.drawable(kind, i, action.layer) {
            out.ops.push(Op::Draw(stroke));
            return;
        }
        match kind {
            ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, matrix, .. } => {
                if *matrix != IDENTITY {
                    out.warnings.push(format!("action {i}: merge matrix isn't identity; ignored"));
                }
                out.ops.push(Op::Merge {
                    action: i,
                    into: action.layer,
                    from: *from_layer,
                    opacity_src: *opacity_src,
                    opacity_dst: *opacity_dst,
                });
            }
            // Cuts and pastes are in the coordinates of the view they were
            // made in, like strokes (Mischief records the pen transform
            // first, in `gfxUpdateOperationToLayerXform`).
            ActionKind::Cut { rect } => {
                out.ops.push(Op::Cut { action: i, layer: action.layer, rect: *rect, to_layer: Affine::from_matrix(&state.transform.0) })
            }
            // Placed images: a rectangle by centre and size, positioned like
            // strokes (through the pen transform).
            ActionKind::DrawImage { dst_center, dst_size, image_id, .. } => {
                let [cx, cy] = dst_center.map(f64::from);
                let [w, h] = dst_size.map(f64::from);
                // The bottom-left corner is snapped to whole units (inferred
                // from a 1:1 export: with it, samples land on texel centres).
                let (left, bottom) = ((cx - w / 2.0).floor(), (cy - h / 2.0).floor());
                let rect = Affine { a: w, b: 0.0, c: 0.0, d: -h, tx: left, ty: bottom + h };
                let to_layer = Affine::from_matrix(&state.transform.0).then_after(&rect);
                out.ops.push(Op::Image { action: i, layer: action.layer, image: *image_id, to_layer });
            }
            ActionKind::Paste { from_layer, rect, matrix1, matrix2, .. } => out.ops.push(Op::Paste {
                action: i,
                layer: action.layer,
                from: *from_layer,
                rect: *rect,
                source: Affine::from_matrix(matrix1),
                place: Affine::from_matrix(&state.transform.0).then_after(&Affine::from_matrix(matrix2)),
            }),
            // Layer moves are undo history; the document header holds each
            // layer's final matrix, which the renderer applies.
            ActionKind::AddLayer(_) | ActionKind::LayerTransform { .. } => {}
            other => out.warnings.push(format!("action {i}: {} not rendered yet", kind_name(other))),
        }
    }
}

/// Pastes nested deeper than this are drawn from an image of their sketch
/// (see `PasteDraw`) instead of stroke by stroke.
pub const MAX_PASTE_DEPTH: usize = 32;

/// The most operations drawing one paste stroke by stroke may take, its
/// nested pastes expanded. Each paste re-draws its sketch, so pastes holding
/// pastes can multiply: a file a few kilobytes long can ask for billions.
/// Costlier pastes are drawn from an image of their sketch.
pub const MAX_PASTE_OPS: u64 = 1 << 20;

/// What drawing a paste of sketch layer `from` stroke by stroke takes: how
/// many operations, with nested pastes expanded (saturating), and whether
/// pastes nested deeper than `MAX_PASTE_DEPTH` get cut off.
pub fn paste_cost(sketch: &HashMap<u32, Sketch>, from: u32) -> (u64, bool) {
    fn cost(sketch: &HashMap<u32, Sketch>, from: u32, depth: usize, memo: &mut HashMap<(u32, usize), (u64, bool)>) -> (u64, bool) {
        let Some(content) = sketch.get(&from) else { return (0, false) };
        if depth >= MAX_PASTE_DEPTH {
            return (0, true);
        }
        if let Some(&c) = memo.get(&(from, depth)) {
            return c;
        }
        let mut total = (2u64, false); // the paste's begin and end
        for op in &content.ops {
            let (n, cut) = match op {
                Op::Paste { from, .. } => cost(sketch, *from, depth + 1, memo),
                _ => (1, false),
            };
            total = (total.0.saturating_add(n), total.1 || cut);
        }
        memo.insert((from, depth), total);
        total
    }
    cost(sketch, from, 0, &mut HashMap::new())
}

/// Whether sketch layer `from` pastes itself, directly or through other
/// sketches. Only damaged or crafted files do; such pastes can't be drawn
/// from an image of themselves, so they're cut off instead.
pub fn pastes_itself(sketch: &HashMap<u32, Sketch>, from: u32) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![from];
    while let Some(id) = todo.pop() {
        for op in sketch.get(&id).map_or(&[][..], |s| &s.ops) {
            if let Op::Paste { from: inner, .. } = op {
                if *inner == from {
                    return true;
                }
                if seen.insert(*inner) {
                    todo.push(*inner);
                }
            }
        }
    }
    false
}

/// How to draw a paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteDraw {
    /// Its sketch's operations, stroke by stroke (exact at any zoom).
    Expand,
    /// An image of its sketch, drawn once (pastes too costly to expand).
    Raster,
    /// Not at all (pastes of sketches that paste themselves, too deep).
    Skip,
}

/// Decides how pastes are drawn, remembering what it worked out about each
/// sketch. Use one per drawing of a fixed set of sketches.
#[derive(Debug, Default)]
pub struct PastePlanner {
    costs: HashMap<u32, (u64, bool)>,
    cyclic: HashMap<u32, bool>,
}

impl PastePlanner {
    /// How to draw a paste of `from` found `depth` pastes deep (0: not inside
    /// a paste being expanded), expanding pastes of up to `limit` operations.
    pub fn plan(&mut self, sketch: &HashMap<u32, Sketch>, from: u32, depth: usize, limit: u64) -> PasteDraw {
        let costly = depth >= MAX_PASTE_DEPTH || (depth == 0 && self.cost(sketch, from).0 > limit);
        match (costly, self.pastes_itself(sketch, from)) {
            (false, _) => PasteDraw::Expand,
            (true, false) => PasteDraw::Raster,
            // An image of it would contain itself.
            (true, true) => PasteDraw::Skip,
        }
    }

    /// `paste_cost`, remembered.
    pub fn cost(&mut self, sketch: &HashMap<u32, Sketch>, from: u32) -> (u64, bool) {
        *self.costs.entry(from).or_insert_with(|| paste_cost(sketch, from))
    }

    /// `pastes_itself`, remembered.
    pub fn pastes_itself(&mut self, sketch: &HashMap<u32, Sketch>, from: u32) -> bool {
        *self.cyclic.entry(from).or_insert_with(|| pastes_itself(sketch, from))
    }

    /// The warning for a top-level paste (action `action`) that `plan`
    /// didn't draw stroke by stroke, or only partly.
    pub fn warning(&mut self, sketch: &HashMap<u32, Sketch>, from: u32, action: usize, plan: PasteDraw) -> Option<String> {
        let (ops, cut) = self.cost(sketch, from);
        match plan {
            PasteDraw::Skip => Some(format!("action {action}: paste not drawn: its pastes of pastes would take {ops} drawing operations")),
            PasteDraw::Raster => Some(format!(
                "action {action}: paste drawn from an image (its pastes of pastes would take {ops} drawing operations); it may look soft when zoomed in"
            )),
            PasteDraw::Expand if cut && self.pastes_itself(sketch, from) => {
                Some(format!("action {action}: paste nested more than {MAX_PASTE_DEPTH} deep; its innermost pastes aren't drawn"))
            }
            PasteDraw::Expand => None,
        }
    }
}

/// Walks the action log (and the sketch layers), tracking pen state.
pub fn replay(doc: &Document) -> Replay {
    let mut out = Replay::default();
    let mut replayer = Replayer::new(doc);
    for (i, action) in doc.actions.iter().enumerate() {
        replayer.step(i, action, &mut out);
    }

    for sketch in &doc.sketch_layers {
        let matrix = doc.layers.get(sketch.layer as usize).map_or(Affine::IDENTITY, |l| Affine::from_matrix(&l.matrix));
        let (s, warnings) = replay_sketch(doc, sketch.layer, &sketch.actions, matrix);
        out.warnings.extend(warnings);
        out.sketch.insert(sketch.layer, s);
    }
    out
}

/// Replays a sketch layer's actions (its own log, with its own pen state)
/// into its content; warnings name the sketch layer.
pub fn replay_sketch(doc: &Document, layer: u32, actions: &[ActionKind], matrix: Affine) -> (Sketch, Vec<String>) {
    let mut replayer = Replayer::new(doc);
    let mut out = Replay::default();
    for (i, kind) in actions.iter().enumerate() {
        match kind {
            // Only drawing belongs in a sketch: merges would need the
            // merged layer's content too.
            ActionKind::MergeLayer { .. } | ActionKind::AddLayer(_) | ActionKind::LayerTransform { .. } => {
                out.warnings.push(format!("{} ignored", kind_name(kind)))
            }
            _ => replayer.step(i, &Action { layer, kind: kind.clone() }, &mut out),
        }
    }
    let warnings = out.warnings.into_iter().map(|w| format!("sketch layer {layer}: {w}")).collect();
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (Sketch { id, matrix, ops: out.ops }, warnings)
}

/// Point lists for shape actions, at full pressure, as built in Mischief's
/// `MakeCellVertices` (docs/re-notes.md, "Shapes").
fn shape_points(kind: &ActionKind) -> Option<Vec<(f64, f64, f64)>> {
    let full = |x: f32, y: f32| (x as f64, y as f64, 1.0);
    let mut points: Vec<(f64, f64, f64)> = match kind {
        ActionKind::Line(p) => p.iter().map(|s| full(s.x, s.y)).collect(),
        ActionKind::Polyline { points, .. } => points.iter().map(|s| full(s.x, s.y)).collect(),
        ActionKind::Rect { x, y, w, h, .. } => {
            let (x0, x1, y0, y1) = (x - w / 2.0, x + w / 2.0, y - h / 2.0, y + h / 2.0);
            vec![full(x0, y0), full(x1, y0), full(x1, y1), full(x0, y1)]
        }
        ActionKind::Ellipse { cx, cy, w, h, .. } => (0..120)
            .map(|i| {
                let a = (i as f64 * 3.0).to_radians();
                (*cx as f64 + a.cos() * *w as f64 * 0.5, *cy as f64 + a.sin() * *h as f64 * 0.5, 1.0)
            })
            .collect(),
        _ => return None,
    };
    let (closed, angle) = match kind {
        // 0x04 is drawn closed in Mischief's export; 0x03 open.
        ActionKind::Polyline { code, .. } => (*code == 4, 0.0),
        ActionKind::Rect { angle, .. } | ActionKind::Ellipse { angle, .. } => (true, *angle),
        _ => (false, 0.0),
    };
    // Rectangles and ellipses turned while still editable: degrees,
    // counter-clockwise (y up) about their centre (`testdata/shape_angle`).
    if angle != 0.0 {
        let (ActionKind::Rect { x: cx, y: cy, .. } | ActionKind::Ellipse { cx, cy, .. }) = kind else {
            unreachable!("only rectangles and ellipses have an angle")
        };
        let (cx, cy) = (*cx as f64, *cy as f64);
        let (s, c) = (angle as f64).to_radians().sin_cos();
        for p in &mut points {
            let (dx, dy) = (p.0 - cx, p.1 - cy);
            (p.0, p.1) = (cx + c * dx - s * dy, cy + s * dx + c * dy);
        }
    }
    if closed && let Some(&first) = points.first() {
        points.push(first);
    }
    Some(points)
}

fn kind_name(kind: &ActionKind) -> &'static str {
    match kind {
        ActionKind::Stroke(_) => "stroke",
        ActionKind::Line(_) => "line",
        ActionKind::Polyline { .. } => "polyline",
        ActionKind::Rect { .. } => "rectangle",
        ActionKind::Ellipse { .. } => "ellipse",
        ActionKind::DrawImage { .. } => "image",
        ActionKind::AddLayer(_) => "add layer",
        ActionKind::MergeLayer { .. } => "layer merge",
        ActionKind::LayerTransform { .. } => "layer transform",
        ActionKind::Cut { .. } => "cut",
        ActionKind::Paste { .. } => "paste",
        ActionKind::PenTransform { .. } => "pen transform",
        ActionKind::PenSettings { .. } => "pen settings",
        ActionKind::PenColor(_) => "pen color",
        ActionKind::PenEraser(_) => "eraser",
    }
}
