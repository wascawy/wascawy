// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Builds what a GPU renderer needs to draw a document: an ordered list of
//! operations and vertex buffers per brush. Shading (the per-pixel brush
//! formulas) happens in the shaders, which mirror `render.rs`.
//!
//! Geometry is in each operation's own units ("geom space": layer units,
//! or sketch units for pastes). The buffers hold only the stroke's points
//! (or pencil stamps); the vertex shaders expand each segment or stamp into
//! a quad (instanced drawing, six vertices per instance), adding the brush
//! radius in geom units and a few pixels of anti-aliasing room scaled by
//! the current zoom. That keeps the buffers small and valid for any view.
//!
//! Buffer layouts (f32):
//! - marker and chisel, stride 3: points x, y, pressure. A stroke's
//!   instance `i` is the segment from point `first + i` to `first + i + 1`,
//!   so a stroke of `count` segments owns `count + 1` points (a single
//!   point is stored twice).
//! - pencil, stride 4: stamp centre x, y, pressure, radius (geom units);
//!   one instance per stamp.
//! - fill, stride 2: position (layer units), plain vertices.

use std::collections::HashMap;

use art_format::Document;

use crate::affine::Affine;
use crate::geometry::{P, chisel_half_length, pen_color, pencil_stamps, response, stroke_points};
use crate::render::{RasterCache, RasterKey, raster_size, raster_to_window, rasterize_sketch, to_gpu_image};
use crate::replay::{MAX_PASTE_OPS, Op, PasteDraw, PastePlanner, Replay, Sketch, StrokeOp};

pub const MARKER_STRIDE: usize = 3;
pub const CHISEL_STRIDE: usize = 3;
pub const PENCIL_STRIDE: usize = 4;
pub const FILL_STRIDE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brush {
    Marker,
    Pencil,
    Chisel,
}

/// One stroke to draw.
#[derive(Debug, Clone)]
pub struct DrawStroke {
    pub layer: u32,
    pub brush: Brush,
    pub eraser: bool,
    /// Premultiplied pen colour (8-bit quantised like Mischief's).
    pub color: [f32; 4],
    /// Pen size in geom units.
    pub size: f32,
    /// Pressure response ratios: width and opacity at zero pressure.
    pub size_ratio: f32,
    pub opacity_ratio: f32,
    pub noise: f32,
    /// Pen opacity ≥ 0.3 (selects the pencil's stamp correction).
    pub strong: bool,
    /// First point (or stamp) and instance count in the brush's buffer
    /// (segments for marker and chisel, stamps for pencil).
    pub first: u32,
    pub count: u32,
    /// Output pixels per geom unit that the chisel nib length is chosen
    /// for (the scale the scene was built at).
    pub nib_scale: f32,
    /// Maps geom space to the layer (identity except for pastes).
    pub geom_to_layer: Affine,
    /// Keep only fragments inside this `[x, y, w, h]` rect (geom units).
    pub clip: Option<[f32; 4]>,
    /// What the stroke can cover, `[x0, y0, x1, y1]` in geom units
    /// (before the few pixels of anti-aliasing room), for culling.
    pub bounds: [f32; 4],
}

#[derive(Debug, Clone)]
pub enum GpuOp {
    Stroke(DrawStroke),
    /// Clear the layer inside a quad: vertices `first..first + 6` of the
    /// fill buffer (two triangles, layer units).
    Clear {
        layer: u32,
        first: u32,
    },
    /// Composite layer `from` onto `into` (scaled by `opacity_src`), then
    /// empty `from`.
    Merge {
        into: u32,
        from: u32,
        opacity_src: f32,
        opacity_dst: f32,
    },
    /// Draw `GpuScene::images[image]` on the layer; `to_layer` maps image
    /// coordinates (u, v in 0..1, v down) to the layer.
    Image {
        layer: u32,
        image: u32,
        to_layer: Affine,
    },
    /// A paste: the ops up to the matching `PasteEnd` draw into an empty
    /// scratch layer instead of `layer` (pastes nest).
    PasteBegin {
        layer: u32,
    },
    /// Composite the scratch layer onto `layer` (or the enclosing paste's
    /// scratch) inside a quad, vertices `first..first + 6` of the fill
    /// buffer (layer units), as Mischief draws a pasted sketch layer.
    PasteEnd {
        layer: u32,
        first: u32,
    },
    /// Draw `GpuScene::rasters[raster]`, an image of a sketch standing in
    /// for a paste too costly to draw stroke by stroke, like `Image`.
    Raster {
        layer: u32,
        raster: u32,
        to_layer: Affine,
    },
}

pub use crate::replay::MAX_PASTE_DEPTH;

/// A decoded image, 8-bit premultiplied RGBA, rows top to bottom.
#[derive(Debug, Clone, Default)]
pub struct GpuImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The paper texture and how to draw it (see `paper.rs`).
#[derive(Debug, Clone)]
pub struct GpuPaper {
    /// Index into `GpuScene::images`.
    pub image: u32,
    /// Texture passes as (scale, alpha); the first is drawn opaque.
    pub passes: Vec<(f32, f32)>,
    pub strength: f32,
}

#[derive(Debug, Clone)]
pub struct GpuLayer {
    pub visible: bool,
    pub opacity: f32,
    /// The layer's matrix (layer → canvas); the view matrix comes after.
    pub matrix: Affine,
}

#[derive(Debug, Clone, Default)]
pub struct GpuScene {
    /// Paper colour, 0..1.
    pub paper: [f32; 3],
    /// Canvas → output pixels (y up) for the saved view.
    pub view: Option<Affine>,
    pub layers: Vec<GpuLayer>,
    /// Display order, bottom first.
    pub order: Vec<u32>,
    pub ops: Vec<GpuOp>,
    /// The action each op was drawn for (an index into the action log),
    /// one per op, never decreasing: the first ops for a prefix of the log
    /// draw that much of it (see `playback`).
    pub op_actions: Vec<u32>,
    pub marker: Vec<f32>,
    pub chisel: Vec<f32>,
    pub pencil: Vec<f32>,
    pub fill: Vec<f32>,
    /// Embedded images (`None` if one couldn't be decoded).
    pub images: Vec<Option<GpuImage>>,
    pub paper_texture: Option<GpuPaper>,
    /// Images of sketches, for pastes too costly to draw stroke by stroke
    /// (`GpuOp::Raster`). Kept when ops are truncated, for reuse.
    pub rasters: Vec<GpuImage>,
    /// Which raster shows what.
    raster_index: HashMap<RasterKey, u32>,
    /// The CPU images the rasters were made from, nested ones included.
    raster_cache: RasterCache,
    pub warnings: Vec<String>,
}

/// Decodes an embedded image (PNG or JPEG) for the GPU.
pub fn decode_image(data: &[u8]) -> Option<GpuImage> {
    crate::image::decode_embedded(data).ok().map(|im| to_gpu_image(&im))
}

/// Builds the GPU scene. `px_per_unit` is the output scale used for the
/// few zoom-dependent geometry choices (chisel nibs on very thin pens);
/// the saved view's scale is a good default.
pub fn build(doc: &Document, replay: &Replay, px_per_unit: f64) -> GpuScene {
    let bg = doc.background_color;
    let mut scene = GpuScene {
        paper: [bg.r, bg.g, bg.b].map(|v| v as f32 / 255.0),
        view: Some(Affine::from_matrix(&doc.view_matrix)),
        layers: doc
            .layers
            .iter()
            .map(|l| GpuLayer { visible: l.visible, opacity: l.opacity, matrix: Affine::from_matrix(&l.matrix) })
            .collect(),
        order: if doc.layer_order.is_empty() { (0..doc.layers.len() as u32).collect() } else { doc.layer_order.clone() },
        warnings: replay.warnings.clone(),
        ..Default::default()
    };
    if scene.layers.is_empty() {
        scene.layers.push(GpuLayer { visible: true, opacity: 1.0, matrix: Affine::IDENTITY });
        scene.order = vec![0];
    }
    for (i, img) in doc.images.iter().enumerate() {
        let decoded = decode_image(&img.data);
        if decoded.is_none() {
            scene.warnings.push(format!("image {i} couldn't be decoded"));
        }
        scene.images.push(decoded);
    }
    if doc.paper_texture != 0 && scene.images.first().is_some_and(|i| i.is_some()) {
        // Drawn as at zoom 1, fixed to the output, like the CPU reference.
        scene.paper_texture = Some(GpuPaper {
            image: 0,
            passes: crate::paper::passes(1.25).into_iter().map(|(s, a)| (s as f32, a)).collect(),
            strength: doc.paper_strength,
        });
    }

    // Each stroke's geometry (curve fitting, stamps, bounds) is independent:
    // build them on all cores, then append in log order.
    let mut strokes = stroke_geometries(&replay.ops, px_per_unit).into_iter();
    let size = |b: Brush| strokes.as_slice().iter().flatten().filter(|g| g.op.brush == b).map(|g| g.data.len()).sum();
    let (marker, chisel, pencil) = (size(Brush::Marker), size(Brush::Chisel), size(Brush::Pencil));
    scene.marker.reserve(marker);
    scene.chisel.reserve(chisel);
    scene.pencil.reserve(pencil);
    for op in &replay.ops {
        match op {
            Op::Draw(_) => {
                if let Some(g) = strokes.next().expect("one geometry per stroke") {
                    append_stroke(&mut scene, g);
                }
            }
            _ => add_op(&mut scene, op, &replay.sketch, px_per_unit),
        }
        scene.tag_ops(op.action());
    }
    scene
}

/// The geometry of every `Op::Draw` in `ops`, in order, built on several
/// threads.
fn stroke_geometries(ops: &[Op], px_per_unit: f64) -> Vec<Option<StrokeGeometry>> {
    let strokes: Vec<&StrokeOp> = ops
        .iter()
        .filter_map(|op| match op {
            Op::Draw(s) => Some(s),
            _ => None,
        })
        .collect();
    let build = |s: &&StrokeOp| stroke_geometry(s, stroke_points(s, true), Affine::IDENTITY, None, px_per_unit);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    if threads < 2 || strokes.len() < 256 {
        return strokes.iter().map(build).collect();
    }
    let chunk = strokes.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> = strokes.chunks(chunk).map(|part| scope.spawn(move || part.iter().map(build).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("geometry thread")).collect()
    })
}

/// Appends one replay operation's GPU ops and geometry to `scene`.
/// `sketch` holds the sketch layers' content that pastes draw from.
pub fn add_op(scene: &mut GpuScene, op: &Op, sketch: &HashMap<u32, Sketch>, px_per_unit: f64) {
    add_op_in(scene, op, sketch, &mut PastePlanner::default(), &Affine::IDENTITY, None, 0, px_per_unit);
}

/// `add_op` for an op inside pastes: `outer` maps its layer's coordinates
/// into the destination layer, `layer` overrides its layer, and `depth`
/// counts the enclosing pastes.
#[allow(clippy::too_many_arguments)]
fn add_op_in(
    scene: &mut GpuScene,
    op: &Op,
    sketch: &HashMap<u32, Sketch>,
    planner: &mut PastePlanner,
    outer: &Affine,
    layer: Option<u32>,
    depth: usize,
    px_per_unit: f64,
) {
    let on = |l: u32| layer.unwrap_or(l);
    match op {
        Op::Draw(stroke) if layer.is_some() => {
            let mut s = stroke.clone();
            s.layer = on(s.layer);
            add_stroke(scene, &s, *outer, None, px_per_unit)
        }
        Op::Draw(stroke) => add_stroke(scene, stroke, *outer, None, px_per_unit),
        Op::Image { layer: l, image, to_layer, .. } => {
            scene.ops.push(GpuOp::Image { layer: on(*l), image: *image, to_layer: outer.then_after(to_layer) })
        }
        Op::Merge { into, from, opacity_src, opacity_dst, .. } => {
            scene.ops.push(GpuOp::Merge { into: *into, from: *from, opacity_src: *opacity_src, opacity_dst: *opacity_dst })
        }
        Op::Cut { layer: l, rect, to_layer, .. } => {
            let first = push_quad(scene, Op::cut_corners(rect, &outer.then_after(to_layer)));
            scene.ops.push(GpuOp::Clear { layer: on(*l), first });
        }
        Op::Paste { action, layer: l, from, rect, source, place } => {
            let Some(content) = sketch.get(from) else { return };
            let plan = planner.plan(sketch, *from, depth, MAX_PASTE_OPS);
            if depth == 0 {
                scene.warnings.extend(planner.warning(sketch, *from, *action, plan));
            }
            let dest = on(*l);
            match plan {
                PasteDraw::Skip => return,
                PasteDraw::Raster => return add_raster(scene, sketch, content, op, &outer.then_after(place), dest, px_per_unit),
                PasteDraw::Expand => {}
            }
            let to_layer = outer.then_after(&content.to_layer(source, place));
            scene.ops.push(GpuOp::PasteBegin { layer: dest });
            for inner in &content.ops {
                add_op_in(scene, inner, sketch, planner, &to_layer, Some(dest), depth + 1, px_per_unit);
            }
            let first = push_quad(scene, Op::paste_clip(rect, &outer.then_after(place)));
            scene.ops.push(GpuOp::PasteEnd { layer: dest, first });
        }
    }
}

/// Appends a paste (`op`, of `content`) drawn from an image of its sketch
/// (made now, or earlier for the same paste); `window_to_layer` maps the
/// window it was copied from into `layer`. The image's resolution suits
/// the scale the scene is built for.
fn add_raster(
    scene: &mut GpuScene,
    sketch: &HashMap<u32, Sketch>,
    content: &Sketch,
    op: &Op,
    window_to_layer: &Affine,
    layer: u32,
    px_per_unit: f64,
) {
    let Op::Paste { from, rect, source, .. } = op else { return };
    let layer_scale = scene.layers.get(layer as usize).map_or(1.0, |l| l.matrix.scale());
    let Some(size) = raster_size(rect, px_per_unit * layer_scale * window_to_layer.scale()) else { return };
    let key = RasterKey::new(content, rect, source, size);
    let raster = match scene.raster_index.get(&key) {
        Some(&i) => i,
        None => {
            let Some(img) = rasterize_sketch(sketch, &scene.images, &mut scene.raster_cache, *from, rect, source, size) else {
                return;
            };
            scene.rasters.push(to_gpu_image(&img));
            let i = scene.rasters.len() as u32 - 1;
            scene.raster_index.insert(key, i);
            i
        }
    };
    scene.ops.push(GpuOp::Raster { layer, raster, to_layer: window_to_layer.then_after(&raster_to_window(rect)) });
}

/// Appends a quad (two triangles) to the fill buffer; returns its first
/// vertex.
fn push_quad(scene: &mut GpuScene, [a, b, c, d]: [(f64, f64); 4]) -> u32 {
    let first = (scene.fill.len() / FILL_STRIDE) as u32;
    for (x, y) in [a, b, c, a, c, d] {
        scene.fill.extend_from_slice(&[x as f32, y as f32]);
    }
    first
}

/// Lengths of a scene's op list and vertex arrays (marker, chisel, pencil,
/// fill, in floats), for truncating back to an earlier state.
pub type SceneLens = [usize; 5];

impl GpuScene {
    pub fn lens(&self) -> SceneLens {
        [self.ops.len(), self.marker.len(), self.chisel.len(), self.pencil.len(), self.fill.len()]
    }

    /// Drops everything appended after `lens` was taken.
    pub fn truncate(&mut self, lens: SceneLens) {
        self.ops.truncate(lens[0]);
        self.op_actions.truncate(lens[0]);
        self.marker.truncate(lens[1]);
        self.chisel.truncate(lens[2]);
        self.pencil.truncate(lens[3]);
        self.fill.truncate(lens[4]);
    }

    /// Records that the ops not yet tagged were drawn for `action`.
    pub fn tag_ops(&mut self, action: usize) {
        self.op_actions.resize(self.ops.len(), action as u32);
    }

    /// The scene without its ops and geometry: paper, view, layers, images.
    pub fn without_geometry(&self) -> GpuScene {
        GpuScene {
            paper: self.paper,
            view: self.view,
            layers: self.layers.clone(),
            order: self.order.clone(),
            images: self.images.clone(),
            paper_texture: self.paper_texture.clone(),
            rasters: self.rasters.clone(),
            warnings: self.warnings.clone(),
            ..Default::default()
        }
    }
}

/// Appends one stroke's operation and vertices to `scene`.
pub fn add_stroke(scene: &mut GpuScene, stroke: &StrokeOp, geom_to_layer: Affine, clip: Option<[f32; 4]>, px_per_unit: f64) {
    if let Some(g) = stroke_geometry(stroke, stroke_points(stroke, true), geom_to_layer, clip, px_per_unit) {
        append_stroke(scene, g);
    }
}

/// One stroke's buffer contents and op, with `first` still 0 (set by
/// [`append_stroke`]). `None` for a stroke with no points.
struct StrokeGeometry {
    data: Vec<f32>,
    op: DrawStroke,
}

/// Builds a stroke's geometry from its fitted points.
fn stroke_geometry(
    stroke: &StrokeOp,
    pts: Vec<P>,
    geom_to_layer: Affine,
    clip: Option<[f32; 4]>,
    px_per_unit: f64,
) -> Option<StrokeGeometry> {
    if pts.is_empty() {
        return None;
    }
    let pen = &stroke.pen;
    let brush = match pen.kind {
        1 => Brush::Pencil,
        2 => Brush::Chisel,
        _ => Brush::Marker,
    };
    let mut data = Vec::with_capacity(pts.len() * 4);
    let buffer = &mut data;
    let scale = px_per_unit * geom_to_layer.scale();
    let radius = |p: f64| pen.settings.size as f64 * 0.5 * response(pen.settings.size_min, p);
    // What the quads can cover, before the anti-aliasing room.
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut cover = |x: f64, y: f64, r: f64| {
        let (x0, y0, x1, y1) = ((x - r) as f32, (y - r) as f32, (x + r) as f32, (y + r) as f32);
        bounds = [bounds[0].min(x0), bounds[1].min(y0), bounds[2].max(x1), bounds[3].max(y1)];
    };
    let count = match brush {
        Brush::Marker | Brush::Chisel => {
            let pts = if pts.len() == 1 { vec![pts[0], pts[0]] } else { pts };
            for &(x, y, p) in &pts {
                buffer.extend([x, y, p].map(|v| v as f32));
            }
            for w in pts.windows(2) {
                let r = radius(w[0].2).max(radius(w[1].2));
                if brush == Brush::Marker {
                    // Segment quads extend r along and across the segment,
                    // so their corners are within r·√2 of the end points.
                    for &(x, y, _) in w {
                        cover(x, y, r * std::f64::consts::SQRT_2);
                    }
                } else {
                    for &(x, y, p) in w {
                        cover(x, y, chisel_nib(radius(p), scale) + r);
                    }
                }
            }
            pts.len() as u32 - 1
        }
        Brush::Pencil => {
            let mut n = 0;
            for (cx, cy, p) in pencil_stamps(&pts, pen.settings.size as f64, pen.settings.size_min) {
                let rad = radius(p);
                if rad > 0.0 {
                    buffer.extend([cx, cy, p, rad].map(|v| v as f32));
                    cover(cx, cy, rad);
                    n += 1;
                }
            }
            n
        }
    };
    let op = DrawStroke {
        layer: stroke.layer,
        brush,
        eraser: pen.eraser,
        color: pen_color(pen),
        size: pen.settings.size,
        size_ratio: 1.0 - pen.settings.size_min,
        opacity_ratio: 1.0 - pen.settings.opacity_min,
        noise: pen.settings.noise,
        strong: pen.settings.opacity >= 0.3,
        first: 0,
        count,
        nib_scale: scale as f32,
        geom_to_layer,
        clip,
        bounds,
    };
    Some(StrokeGeometry { data, op })
}

/// Appends a stroke's geometry to `scene`.
fn append_stroke(scene: &mut GpuScene, g: StrokeGeometry) {
    let StrokeGeometry { data, mut op } = g;
    let (buffer, stride) = match op.brush {
        Brush::Marker => (&mut scene.marker, MARKER_STRIDE),
        Brush::Chisel => (&mut scene.chisel, CHISEL_STRIDE),
        Brush::Pencil => (&mut scene.pencil, PENCIL_STRIDE),
    };
    op.first = (buffer.len() / stride) as u32;
    buffer.extend_from_slice(&data);
    scene.ops.push(GpuOp::Stroke(op));
}

/// Offset of a chisel nib's ends from its centre along each axis (the
/// nib is at 45°), for pen radius `r` in geom units at `scale` output
/// pixels per unit. The shader computes the same.
fn chisel_nib(r: f64, scale: f64) -> f64 {
    chisel_half_length(r * scale) / scale * std::f64::consts::FRAC_1_SQRT_2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: &str) -> Document {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata").join(path);
        art_format::parse(&std::fs::read(p).unwrap()).unwrap().document
    }

    #[test]
    fn buffers_match_the_ops() {
        let d = doc("cut_paste.art");
        let scene = build(&d, &crate::replay::replay(&d), 1.0);
        for op in &scene.ops {
            if let GpuOp::Stroke(s) = op {
                let (len, stride) = match s.brush {
                    Brush::Marker => (scene.marker.len(), MARKER_STRIDE),
                    Brush::Chisel => (scene.chisel.len(), CHISEL_STRIDE),
                    Brush::Pencil => (scene.pencil.len(), PENCIL_STRIDE),
                };
                let owned = if s.brush == Brush::Pencil { s.count } else { s.count + 1 };
                assert!(((s.first + owned) as usize) * stride <= len);
                assert!(s.bounds[0] <= s.bounds[2] && s.bounds[1] <= s.bounds[3]);
            }
        }
        assert!(scene.ops.iter().any(|o| matches!(o, GpuOp::Clear { .. })));
        let begins = scene.ops.iter().filter(|o| matches!(o, GpuOp::PasteBegin { .. })).count();
        let ends = scene.ops.iter().filter(|o| matches!(o, GpuOp::PasteEnd { .. })).count();
        assert!(begins == 2 && ends == 2, "two pastes, {begins} begins, {ends} ends");
    }
}
