//! Builds what a GPU renderer needs to draw a document: an ordered list of
//! operations and vertex buffers per brush. Shading (the per-pixel brush
//! formulas) happens in the shaders, which mirror `render.rs`.
//!
//! Geometry is in each operation's own units ("geom space": layer units,
//! or sketch units for pastes). Quads carry two extrusions: one in geom
//! units (the brush radius) and one in output pixels (anti-aliasing room),
//! which the vertex shader scales by the current zoom. That keeps the
//! buffers valid for any view.
//!
//! Vertex layouts (f32):
//! - marker, stride 12: base(2), extrude_geom(2), extrude_px(2),
//!   segment start a(2), end b(2), pressure at a, at b
//! - chisel, stride 20: base(2), extrude_geom(2), extrude_px(2),
//!   swept quad corners(8), a(2), b(2), pressure at a, at b
//! - pencil, stride 8: base(2), extrude_geom(2), stamp centre(2),
//!   pressure, stamp radius (geom units)
//! - fill, stride 2: position (layer units)

use std::collections::HashMap;

use art_format::Document;

use crate::affine::Affine;
use crate::geometry::{P, chisel_half_length, pen_color, pencil_stamps, response, stroke_points};
use crate::replay::{Op, Pen, Replay, StrokeOp};

pub const MARKER_STRIDE: usize = 12;
pub const CHISEL_STRIDE: usize = 20;
pub const PENCIL_STRIDE: usize = 8;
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
    /// First vertex and vertex count in the brush's buffer.
    pub first: u32,
    pub count: u32,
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
    Clear { layer: u32, first: u32 },
    /// Composite layer `from` onto `into` (scaled by `opacity_src`), then
    /// empty `from`.
    Merge { into: u32, from: u32, opacity_src: f32, opacity_dst: f32 },
    /// Draw `GpuScene::images[image]` on the layer; `to_layer` maps image
    /// coordinates (u, v in 0..1, v down) to the layer.
    Image { layer: u32, image: u32, to_layer: Affine },
}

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
    pub marker: Vec<f32>,
    pub chisel: Vec<f32>,
    pub pencil: Vec<f32>,
    pub fill: Vec<f32>,
    /// Embedded images (`None` if one couldn't be decoded).
    pub images: Vec<Option<GpuImage>>,
    pub paper_texture: Option<GpuPaper>,
    pub warnings: Vec<String>,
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
        let decoded = crate::image::decode_embedded(&img.data).ok().map(|im| GpuImage {
            width: im.width as u32,
            height: im.height as u32,
            rgba: im.pixels.iter().flat_map(|p| [p.r, p.g, p.b, p.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect(),
        });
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

    for op in &replay.ops {
        add_op(&mut scene, op, &replay.sketch, px_per_unit);
    }
    scene
}

/// Appends one replay operation's GPU ops and geometry to `scene`.
/// `sketch` holds the sketch-layer strokes that pastes draw from.
pub fn add_op(scene: &mut GpuScene, op: &Op, sketch: &HashMap<u32, Vec<StrokeOp>>, px_per_unit: f64) {
    match op {
        Op::Draw(stroke) => add_stroke(scene, stroke, Affine::IDENTITY, None, px_per_unit),
        Op::Image { layer, image, to_layer, .. } => {
            scene.ops.push(GpuOp::Image { layer: *layer, image: *image, to_layer: *to_layer })
        }
        Op::Merge { into, from, opacity_src, opacity_dst, .. } => scene.ops.push(GpuOp::Merge {
            into: *into,
            from: *from,
            opacity_src: *opacity_src,
            opacity_dst: *opacity_dst,
        }),
        Op::Cut { layer, rect, .. } => {
            let [x, y, w, h] = *rect;
            let first = (scene.fill.len() / FILL_STRIDE) as u32;
            for (cx, cy) in [(x, y), (x + w, y), (x + w, y + h), (x, y), (x + w, y + h), (x, y + h)] {
                scene.fill.extend_from_slice(&[cx, cy]);
            }
            scene.ops.push(GpuOp::Clear { layer: *layer, first });
        }
        Op::Paste { layer, from, rect, source, place, .. } => {
            let xf = Affine::from_matrix(place).then_after(&Affine::from_matrix(source));
            if let Some(strokes) = sketch.get(from) {
                for s in strokes {
                    let mut s = s.clone();
                    s.layer = *layer;
                    add_stroke(scene, &s, xf, Some(*rect), px_per_unit);
                }
            }
        }
    }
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
        self.marker.truncate(lens[1]);
        self.chisel.truncate(lens[2]);
        self.pencil.truncate(lens[3]);
        self.fill.truncate(lens[4]);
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
            warnings: self.warnings.clone(),
            ..Default::default()
        }
    }
}

/// Appends one stroke's operation and vertices to `scene`.
pub fn add_stroke(scene: &mut GpuScene, stroke: &StrokeOp, geom_to_layer: Affine, clip: Option<[f32; 4]>, px_per_unit: f64) {
    let pts = stroke_points(stroke, true);
    if pts.is_empty() {
        return;
    }
    let pen = &stroke.pen;
    let brush = match pen.kind {
        1 => Brush::Pencil,
        2 => Brush::Chisel,
        _ => Brush::Marker,
    };
    let (buffer, stride) = match brush {
        Brush::Marker => (&mut scene.marker, MARKER_STRIDE),
        Brush::Chisel => (&mut scene.chisel, CHISEL_STRIDE),
        Brush::Pencil => (&mut scene.pencil, PENCIL_STRIDE),
    };
    let first = (buffer.len() / stride) as u32;
    let scale = px_per_unit * geom_to_layer.scale();
    match brush {
        Brush::Marker => marker_vertices(buffer, &pts, pen),
        Brush::Chisel => chisel_vertices(buffer, &pts, pen, scale),
        Brush::Pencil => pencil_vertices(buffer, &pts, pen),
    }
    let count = (buffer.len() / stride) as u32 - first;
    // Every layout starts base(2), extrude_geom(2): the quad corners.
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for v in buffer[first as usize * stride..].chunks_exact(stride) {
        let (x, y) = (v[0] + v[2], v[1] + v[3]);
        bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
    }
    scene.ops.push(GpuOp::Stroke(DrawStroke {
        layer: stroke.layer,
        brush,
        eraser: pen.eraser,
        color: pen_color(pen),
        size: pen.settings.size,
        size_ratio: 1.0 - pen.settings.size_min,
        opacity_ratio: 1.0 - pen.settings.opacity_min,
        noise: pen.settings.noise,
        strong: pen.settings.opacity >= 0.3,
        first,
        count,
        geom_to_layer,
        clip,
        bounds,
    }));
}

/// Six vertices (two triangles) from four corners given as
/// (base, extrude_geom, extrude_px) plus per-quad extra attributes.
fn push_quad(buf: &mut Vec<f32>, corners: [([f64; 2], [f64; 2], [f64; 2]); 4], extra: &[f32]) {
    for i in [0, 1, 2, 0, 2, 3] {
        let (b, e, x) = corners[i];
        buf.extend([b[0], b[1], e[0], e[1], x[0], x[1]].map(|v| v as f32));
        buf.extend_from_slice(extra);
    }
}

fn segments(pts: &[P]) -> Vec<(P, P)> {
    if pts.len() == 1 { vec![(pts[0], pts[0])] } else { pts.windows(2).map(|w| (w[0], w[1])).collect() }
}

fn marker_vertices(buf: &mut Vec<f32>, pts: &[P], pen: &Pen) {
    let radius = |p: f64| pen.settings.size as f64 * 0.5 * response(pen.settings.size_min, p);
    for (a, b) in segments(pts) {
        let r = radius(a.2).max(radius(b.2));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        let (d, n) = if len > 0.0 { ([dx / len, dy / len], [-dy / len, dx / len]) } else { ([1.0, 0.0], [0.0, 1.0]) };
        let corner = |base: P, sd: f64, sn: f64| {
            let dir = [d[0] * sd + n[0] * sn, d[1] * sd + n[1] * sn];
            ([base.0, base.1], [dir[0] * r, dir[1] * r], dir)
        };
        let extra = [a.0, a.1, b.0, b.1, a.2, b.2].map(|v| v as f32);
        push_quad(buf, [corner(a, -1.0, -1.0), corner(b, 1.0, -1.0), corner(b, 1.0, 1.0), corner(a, -1.0, 1.0)], &extra);
    }
}

fn chisel_vertices(buf: &mut Vec<f32>, pts: &[P], pen: &Pen, px_per_unit: f64) {
    let radius = |p: f64| pen.settings.size as f64 * 0.5 * response(pen.settings.size_min, p);
    let diag = std::f64::consts::FRAC_1_SQRT_2;
    let nib = |(x, y, p): P| {
        // The nib length rule works in output pixels.
        let l = chisel_half_length(radius(p) * px_per_unit) / px_per_unit * diag;
        ((x + l, y + l), (x - l, y - l))
    };
    for (a, b) in segments(pts) {
        let ((a1, a2), (b1, b2)) = (nib(a), nib(b));
        let quad = [a1, b1, b2, a2];
        let r = radius(a.2).max(radius(b.2));
        let (x0, x1) = quad.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.0), hi.max(q.0)));
        let (y0, y1) = quad.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
        let mut extra: Vec<f32> = quad.iter().flat_map(|q| [q.0 as f32, q.1 as f32]).collect();
        extra.extend([a.0, a.1, b.0, b.1, a.2, b.2].map(|v| v as f32));
        let corner = |x: f64, y: f64, sx: f64, sy: f64| ([x, y], [sx * r, sy * r], [sx, sy]);
        push_quad(buf, [corner(x0, y0, -1.0, -1.0), corner(x1, y0, 1.0, -1.0), corner(x1, y1, 1.0, 1.0), corner(x0, y1, -1.0, 1.0)], &extra);
    }
}

fn pencil_vertices(buf: &mut Vec<f32>, pts: &[P], pen: &Pen) {
    let size = pen.settings.size as f64;
    for (cx, cy, p) in pencil_stamps(pts, size, pen.settings.size_min) {
        let rad = response(pen.settings.size_min, p) * size * 0.5;
        if rad <= 0.0 {
            continue;
        }
        for i in [0, 1, 2, 0, 2, 3] {
            let (sx, sy) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i];
            buf.extend([cx, cy, sx * rad, sy * rad, cx, cy, p, rad].map(|v| v as f32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: &str) -> Option<Document> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples").join(path);
        Some(art_format::parse(&std::fs::read(p).ok()?).unwrap().document)
    }

    #[test]
    fn buffers_match_the_ops() {
        let Some(d) = doc("cut_paste.art") else { return };
        let scene = build(&d, &crate::replay::replay(&d), 1.0);
        for op in &scene.ops {
            if let GpuOp::Stroke(s) = op {
                let (len, stride) = match s.brush {
                    Brush::Marker => (scene.marker.len(), MARKER_STRIDE),
                    Brush::Chisel => (scene.chisel.len(), CHISEL_STRIDE),
                    Brush::Pencil => (scene.pencil.len(), PENCIL_STRIDE),
                };
                assert!(((s.first + s.count) as usize) * stride <= len);
                assert_eq!(s.count % 6, 0);
                assert!(s.bounds[0] <= s.bounds[2] && s.bounds[1] <= s.bounds[3]);
            }
        }
        assert!(scene.ops.iter().any(|o| matches!(o, GpuOp::Clear { .. })));
        assert!(scene.ops.iter().any(|o| matches!(o, GpuOp::Stroke(s) if s.clip.is_some())));
    }
}
