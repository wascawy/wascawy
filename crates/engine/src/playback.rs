// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Playback of a drawing as it was made: the action log, a step ("beat")
//! at a time, drawn as a prefix of the document's GPU scene. Nothing is
//! rebuilt, so going to any point costs only drawing.
//!
//! What the log doesn't record comes from the document as it is now:
//! layer visibility, names, the display order and the paper. What it does
//! record is put back as it was at each point:
//! - Hidden layers: a layer hidden now (a sketch, say) was shown while it
//!   was worked on, so it shows from the start until the last thing done
//!   to it (its last stroke, cut, paste or move), then hides.
//! - Layer transforms: action `0x0d` holds the layer's matrix *before*
//!   the move, so a layer's matrix at a point is the one its next
//!   transform recorded, or the header's if none follows. (Clearing a
//!   layer also resets its matrix without a record; before a clear the
//!   matrix after it is used.)
//! - Merges: the merged layer leaves the display order, so until its merge
//!   it's put back just above the layer it merges into, at the opacity the
//!   merge recorded; the layer below shows at its recorded opacity too.
//!
//! Layers that were deleted leave no record (Mischief drops their actions
//! when saving), so they're never shown.
//!
//! Timing: the log has no times, so playback takes a chosen total time: a
//! short lead-in on blank paper, the drawing, then a hold on the finished
//! piece. Each beat appears whole and gets a share of the drawing time by
//! its weight: about √ of a stroke's or shape's length as recorded, in
//! screen pixels of the view it was drawn in (so detail drawn zoomed in
//! gets its time), and a fixed weight for cuts, pastes, images, merges and
//! layer moves.
//!
//! The camera (`camera`) either shows the whole finished drawing or
//! follows the artist, from the view each stroke was drawn in.

use art_format::{ActionKind, Document};

use crate::affine::Affine;
use crate::gpu::{GpuLayer, GpuOp, GpuScene};
use crate::thumbnail::{EMPTY, Rect, is_empty, mapped, union};

mod camera;
pub use camera::Camera;

/// One visible step of the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// Its action in the log.
    pub action: usize,
    /// How many of the scene's ops draw everything up to and including it.
    pub ops_end: usize,
    /// Its share of the drawing time, relative to the others.
    pub weight: f64,
}

/// Strokes and shapes shorter than this (screen pixels) weigh as much as
/// one this long: a dab still takes a moment.
const MIN_LENGTH: f64 = 16.0;
/// The weight of a beat that isn't a stroke or shape (√ of a 200-pixel
/// stroke's length).
const EVENT_WEIGHT: f64 = 14.0;

/// How long a stroke or shape action is as recorded (pen transform
/// coordinates: screen pixels of the view it was drawn in), if it is one.
fn drawn_length(kind: &ActionKind) -> Option<f64> {
    let path = |pts: &mut dyn Iterator<Item = (f64, f64)>| {
        let mut len = 0.0;
        let mut last: Option<(f64, f64)> = None;
        for (x, y) in pts {
            if let Some((lx, ly)) = last {
                len += (x - lx).hypot(y - ly);
            }
            last = Some((x, y));
        }
        len
    };
    let (w, h) = match kind {
        ActionKind::Stroke(s) => return Some(path(&mut s.points().map(|(x, y, _)| (x, y)))),
        ActionKind::Line(p) => return Some(path(&mut p.iter().map(|q| (q.x as f64, q.y as f64)))),
        ActionKind::Polyline { points, .. } => return Some(path(&mut points.iter().map(|q| (q.x as f64, q.y as f64)))),
        ActionKind::Rect { w, h, .. } | ActionKind::Ellipse { w, h, .. } => ((*w as f64).abs(), (*h as f64).abs()),
        _ => return None,
    };
    // Perimeters: the ellipse's by Ramanujan's first approximation.
    Some(match kind {
        ActionKind::Rect { .. } => 2.0 * (w + h),
        _ => {
            let (a, b) = (w / 2.0, h / 2.0);
            std::f64::consts::PI * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt())
        }
    })
}

/// A beat's weight for an action of `kind`.
fn weight(kind: &ActionKind) -> f64 {
    drawn_length(kind).map_or(EVENT_WEIGHT, |len| len.max(MIN_LENGTH).sqrt())
}

/// The lead-in and hold for a playback `total` seconds long: about 4% and
/// 10% of it, within 0.25–1 s and 0.5–3 s.
pub fn lead_in_and_hold(total: f64) -> (f64, f64) {
    let total = total.max(0.0);
    ((total * 0.04).clamp(0.25, 1.0), (total * 0.1).clamp(0.5, 3.0))
}

/// Where a beat drew and how the artist saw it then, for the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    /// What it drew covers this, in canvas units.
    bounds: Rect,
    /// The view it was drawn in: canvas units to the artist's screen
    /// pixels.
    view: Affine,
}

#[derive(Debug, Clone)]
struct Merge {
    action: usize,
    into: u32,
    from: u32,
    opacity_src: f32,
    opacity_dst: f32,
}

/// A document's history, for playing it back over its scene.
#[derive(Debug, Clone)]
pub struct Playback {
    beats: Vec<Beat>,
    /// The layers now (visibility, opacity and matrix).
    layers: Vec<GpuLayer>,
    /// The display order, merged layers put back (bottom first).
    order: Vec<u32>,
    /// Per layer: (action, matrix before it) for each layer transform.
    transforms: Vec<Vec<(usize, Affine)>>,
    merges: Vec<Merge>,
    /// Where each beat starts, as a fraction of the drawing time.
    starts: Vec<f64>,
    /// Per beat: where it drew and the view it was drawn in (`None` for
    /// beats that drew nothing visible, or only moved or merged layers).
    frames: Vec<Option<Frame>>,
    /// The finished drawing's bounds in canvas units (visible layers).
    whole: Option<Rect>,
    /// The view it ends on (canvas units to output pixels) and the window
    /// size it's for, if set.
    end: Option<(Affine, (f64, f64))>,
    /// Per layer hidden now: the last action that changed it, after which
    /// it hides.
    hide_after: Vec<Option<usize>>,
}

impl Playback {
    /// The history of `doc`, whose scene is `scene` (tagged with its
    /// actions, see `GpuScene::op_actions`).
    pub fn new(doc: &Document, scene: &GpuScene) -> Self {
        let merges: Vec<Merge> = doc
            .actions
            .iter()
            .enumerate()
            .filter_map(|(i, a)| match &a.kind {
                ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, .. } => {
                    Some(Merge { action: i, into: a.layer, from: *from_layer, opacity_src: *opacity_src, opacity_dst: *opacity_dst })
                }
                _ => None,
            })
            .collect();
        // Put merged layers back, latest merge first, so a layer merged into
        // one that was itself merged later finds that one already there.
        let mut order = scene.order.clone();
        for m in merges.iter().rev() {
            if order.contains(&m.from) || m.from as usize >= scene.layers.len() {
                continue;
            }
            if let Some(p) = order.iter().position(|&l| l == m.into) {
                order.insert(p + 1, m.from);
            }
        }
        let mut p = Playback {
            beats: Vec::new(),
            layers: scene.layers.clone(),
            order,
            transforms: vec![Vec::new(); scene.layers.len()],
            merges,
            starts: Vec::new(),
            frames: Vec::new(),
            whole: None,
            end: None,
            hide_after: vec![None; scene.layers.len()],
        };
        for (i, a) in doc.actions.iter().enumerate() {
            if let ActionKind::LayerTransform { matrix, .. } = &a.kind
                && let Some(t) = p.transforms.get_mut(a.layer as usize)
            {
                t.push((i, Affine::from_matrix(matrix)));
            }
            let changes = drawn_length(&a.kind).is_some()
                || matches!(
                    a.kind,
                    ActionKind::Cut { .. }
                        | ActionKind::Paste { .. }
                        | ActionKind::DrawImage { .. }
                        | ActionKind::LayerTransform { .. }
                        | ActionKind::MergeLayer { .. }
                );
            if changes
                && let Some(l) = p.layers.get(a.layer as usize)
                && !l.visible
            {
                p.hide_after[a.layer as usize] = Some(i);
            }
        }

        // The beats: actions that change what shows (drawing on a layer
        // that shows then, moving one, merging into one).
        let mut beats = Vec::new();
        let mut next_op = 0;
        // The pen transform (view to layer) in effect, and each beat's.
        let mut pen = Affine::IDENTITY;
        let mut pens = Vec::new();
        for (i, a) in doc.actions.iter().enumerate() {
            if let ActionKind::PenTransform { matrix, .. } = &a.kind {
                pen = Affine::from_matrix(matrix);
            }
            let start = next_op;
            while next_op < scene.op_actions.len() && scene.op_actions[next_op] as usize <= i {
                next_op += 1;
            }
            let shows = |layer: u32| p.shows_at(layer, i);
            let visible = match &a.kind {
                ActionKind::LayerTransform { .. } => (a.layer as usize) < p.transforms.len() && shows(a.layer),
                _ => scene.ops[start..next_op].iter().any(|op| match op {
                    GpuOp::Stroke(s) => shows(s.layer),
                    GpuOp::Clear { layer, .. }
                    | GpuOp::Image { layer, .. }
                    | GpuOp::Raster { layer, .. }
                    | GpuOp::PasteBegin { layer }
                    | GpuOp::PasteEnd { layer, .. } => shows(*layer),
                    GpuOp::Merge { into, .. } => shows(*into),
                }),
            };
            if visible {
                beats.push(Beat { action: i, ops_end: next_op, weight: weight(&a.kind) });
                pens.push(drawn_length(&a.kind).map(|_| pen));
            }
        }
        let sum: f64 = beats.iter().map(|b| b.weight).sum();
        let mut at = 0.0;
        let starts = beats
            .iter()
            .map(|b| {
                let start = at / sum;
                at += b.weight;
                start
            })
            .collect();
        p.beats = beats;
        p.starts = starts;
        p.frames = p.frames(scene, &pens);
        p
    }

    /// Sets the finished drawing's bounds (canvas units), which the camera
    /// shows whole.
    pub fn set_whole(&mut self, bounds: Option<Rect>) {
        self.whole = bounds;
    }

    /// Sets the view the camera ends on: `view` (canvas units to output
    /// pixels) in a window `size` output pixels, as the drawing opens. In
    /// another window it's centred on the same point.
    pub fn set_end_view(&mut self, view: Affine, size: (f64, f64)) {
        self.end = Some((view, size));
    }

    /// Layer `layer`'s matrix (layer to canvas units) just after action
    /// `action`.
    fn matrix_at(&self, layer: u32, action: usize) -> Option<Affine> {
        let l = self.layers.get(layer as usize)?;
        let t = &self.transforms[layer as usize];
        Some(t.get(t.partition_point(|&(a, _)| a <= action)).map_or(l.matrix, |&(_, m)| m))
    }

    /// Whether `layer` shows just after action `action`: layers out of the
    /// display order (sketch layers) don't, nor hidden ones after the last
    /// change to them, unless merged later (see `layers_at`).
    fn shows_at(&self, layer: u32, action: usize) -> bool {
        self.order.contains(&layer)
            && (self.layers.get(layer as usize).is_some_and(|l| l.visible)
                || self.hide_after.get(layer as usize).copied().flatten().is_some_and(|a| action <= a)
                || self.merges.iter().any(|m| m.from == layer && m.action > action))
    }

    /// Each beat's frame: strokes and shapes only (`pens`: the pen
    /// transform each was drawn with), on layers that show.
    fn frames(&self, scene: &GpuScene, pens: &[Option<Affine>]) -> Vec<Option<Frame>> {
        let mut from = 0;
        self.beats
            .iter()
            .zip(pens)
            .map(|(b, pen)| {
                let ops = &scene.ops[from.min(b.ops_end)..b.ops_end];
                from = b.ops_end;
                let pen = (*pen)?;
                let mut bounds = EMPTY;
                let mut layer = None;
                for op in ops {
                    if let GpuOp::Stroke(s) = op
                        && s.count > 0
                        && self.shows_at(s.layer, b.action)
                        && let Some(m) = self.matrix_at(s.layer, b.action)
                    {
                        bounds = union(bounds, mapped(&m.then_after(&s.geom_to_layer), s.bounds.map(f64::from)));
                        layer.get_or_insert(s.layer);
                    }
                }
                if is_empty(&bounds) {
                    return None;
                }
                let view = self.matrix_at(layer?, b.action)?.then_after(&pen).try_inverse()?;
                Some(Frame { bounds, view })
            })
            .collect()
    }

    /// The camera for a playback `total` seconds long in a window `size`
    /// output pixels: following the artist, or showing the whole drawing.
    pub fn camera(&self, total: f64, size: (f64, f64), follow: bool) -> Camera {
        Camera::new(self, total, size, follow)
    }

    /// How many beats show `t` seconds into a playback `total` seconds long
    /// (none during the lead-in, all from the hold on).
    pub fn beat_at(&self, t: f64, total: f64) -> usize {
        let (lead, hold) = lead_in_and_hold(total);
        let drawing = total - lead - hold;
        if t < lead {
            return 0;
        }
        if drawing <= 0.0 || t >= lead + drawing {
            return self.beats.len();
        }
        let f = (t - lead) / drawing;
        // (A little slack, so `time_of` round-trips despite rounding.)
        self.starts.partition_point(|&s| s <= f + 1e-9)
    }

    /// When the first `beat` beats are all showing, in seconds into a
    /// playback `total` seconds long (the inverse of `beat_at`).
    pub fn time_of(&self, beat: usize, total: f64) -> f64 {
        let (lead, hold) = lead_in_and_hold(total);
        let drawing = (total - lead - hold).max(0.0);
        match beat {
            0 => 0.0,
            n => lead + drawing * self.starts.get(n - 1).copied().unwrap_or(1.0),
        }
    }

    pub fn beats(&self) -> &[Beat] {
        &self.beats
    }

    /// The scene ops that draw the first `beat` beats (all of them past the
    /// end).
    pub fn ops_at(&self, beat: usize) -> usize {
        match beat.min(self.beats.len()) {
            0 => 0,
            n => self.beats[n - 1].ops_end,
        }
    }

    /// The layers as they were after the first `beat` beats.
    pub fn layers_at(&self, beat: usize) -> Vec<GpuLayer> {
        // Actions before `until` have happened.
        let until = match beat.min(self.beats.len()) {
            0 => 0,
            n => self.beats[n - 1].action + 1,
        };
        let mut layers = self.layers.clone();
        // Hidden layers show until the last change to them has happened.
        for (l, hide) in layers.iter_mut().zip(&self.hide_after) {
            if let Some(a) = hide {
                l.visible = until <= a + 1;
            }
        }
        for (l, t) in layers.iter_mut().zip(&self.transforms) {
            let next = t.partition_point(|&(a, _)| a < until);
            if let Some((_, m)) = t.get(next) {
                l.matrix = *m;
            }
        }
        // The first merge still to come sets each layer's opacity (as it was
        // then); a merged layer was visible when merged.
        let mut set = vec![false; layers.len()];
        for m in self.merges.iter().filter(|m| m.action >= until) {
            if let Some(l) = layers.get_mut(m.from as usize)
                && !set[m.from as usize]
            {
                l.opacity = m.opacity_src;
                l.visible = true;
                set[m.from as usize] = true;
            }
            if let Some(l) = layers.get_mut(m.into as usize)
                && !set[m.into as usize]
            {
                l.opacity = m.opacity_dst;
                set[m.into as usize] = true;
            }
        }
        layers
    }

    /// The display order for playback (bottom first): the document's, with
    /// merged layers put back above the layers they merge into.
    pub fn order(&self) -> &[u32] {
        &self.order
    }
}

#[cfg(test)]
mod tests;
