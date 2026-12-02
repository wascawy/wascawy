//! Replays a document's action log into an ordered list of drawing
//! operations.

use std::collections::HashMap;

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
    Image { action: usize, layer: u32, image: u32, to_layer: Affine },
    /// Composite layer `from` onto layer `into`, then empty `from`.
    Merge { action: usize, into: u32, from: u32, opacity_src: f32, opacity_dst: f32 },
    /// Clear the layer inside `rect` (`[x, y, w, h]`, layer units, y up).
    Cut { action: usize, layer: u32, rect: [f32; 4] },
    /// Draw sketch layer `from` into `layer`: clipped to `rect` in the
    /// sketch's coordinates, then placed with `place` (the paste's second
    /// matrix) after `source` (its first; identity in samples so far).
    Paste { action: usize, layer: u32, from: u32, rect: [f32; 4], source: Matrix, place: Matrix },
}

#[derive(Debug, Default)]
pub struct Replay {
    pub ops: Vec<Op>,
    /// Strokes of each hidden sketch layer, which pastes draw from.
    pub sketch: HashMap<u32, Vec<StrokeOp>>,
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
    /// (shapes keep angle 0 even on a rotated canvas), so both go through
    /// the pen transform.
    fn drawable(&self, kind: &ActionKind, action: usize, layer: u32, warnings: &mut Vec<String>) -> Option<StrokeOp> {
        let (raw, freehand): (Vec<(f64, f64, f64)>, bool) = match kind {
            ActionKind::Stroke(stroke) => (stroke.points().collect(), true),
            ActionKind::Line(_) | ActionKind::Polyline { .. } | ActionKind::Rect { .. } | ActionKind::Ellipse { .. } => {
                (shape_points(kind, action, warnings)?, false)
            }
            _ => return None,
        };
        let m = self.transform.0.map(f64::from);
        // Column-major 4x4 matrix applied to (x, y, 0, 1).
        let points = raw
            .into_iter()
            .map(|(x, y, p)| (m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13], p))
            .collect();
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

    /// Replays action `i`, appending any drawing operation to `out.ops`.
    pub fn step(&mut self, i: usize, action: &Action, out: &mut Replay) {
        let state = &mut self.state;
        let kind = &action.kind;
        if state.update(kind) {
            return;
        }
        if let Some(stroke) = state.drawable(kind, i, action.layer, &mut out.warnings) {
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
            ActionKind::Cut { rect } => out.ops.push(Op::Cut { action: i, layer: action.layer, rect: *rect }),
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
                source: *matrix1,
                place: *matrix2,
            }),
            // Layer moves are undo history; the document header holds each
            // layer's final matrix, which the renderer applies.
            ActionKind::AddLayer(_) | ActionKind::LayerTransform { .. } => {}
            other => out.warnings.push(format!("action {i}: {} not rendered yet", kind_name(other))),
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
        let mut state = PenState::new(doc);
        let mut strokes = Vec::new();
        for (i, kind) in sketch.actions.iter().enumerate() {
            if state.update(kind) {
                continue;
            }
            match state.drawable(kind, i, sketch.layer, &mut out.warnings) {
                Some(stroke) => strokes.push(stroke),
                None => out.warnings.push(format!("sketch layer {}: {} ignored", sketch.layer, kind_name(kind))),
            }
        }
        out.sketch.insert(sketch.layer, strokes);
    }
    out
}

/// Point lists for shape actions, at full pressure, as built in Mischief's
/// `MakeCellVertices` (docs/re-notes.md, "Shapes").
fn shape_points(kind: &ActionKind, index: usize, warnings: &mut Vec<String>) -> Option<Vec<(f64, f64, f64)>> {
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
    if angle != 0.0 {
        warnings.push(format!("action {index}: shape angle {angle} ignored (units and pivot unknown)"));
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
