//! CPU reference renderer following Mischief's brush model
//! (docs/re-notes.md). Slow but deterministic: it is the yardstick the GPU
//! renderer will be checked against, and is itself checked against images
//! exported from Mischief.
//!
//! Coordinates: canvas units equal output pixels (zoom 1), canvas y points
//! up, so pixel row `py` covers canvas y `height − py − 1 .. height − py`.

use art_format::Document;
use pen_core::Sample;
use pen_core::fit::{FitScale, process_scaled};

pub use crate::affine::Affine;
use crate::image::{Image, Px};
use crate::replay::{Op, Pen, Replay, StrokeOp};

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    /// Re-fit stroke points with Mischief's Bézier fitting before drawing.
    pub fit: bool,
    /// Round to 8 bits after every blend, like an RGBA8 framebuffer.
    pub quantize: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { fit: true, quantize: true }
    }
}

/// Whether a layer-space point lies in `[x, y, w, h]` (y up).
fn in_rect((x, y): (f64, f64), r: [f32; 4]) -> bool {
    let [rx, ry, rw, rh] = r.map(f64::from);
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

/// Maps a layer's points to output pixels (y up): view matrix × layer matrix.
pub fn layer_to_output(doc: &Document, layer: usize) -> Affine {
    let view = Affine::from_matrix(&doc.view_matrix);
    match doc.layers.get(layer) {
        Some(l) => view.then_after(&Affine::from_matrix(&l.matrix)),
        None => view,
    }
}

/// Renders the document's current view into a `width × height` image,
/// like Mischief's image export.
pub fn render(doc: &Document, replay: &Replay, width: usize, height: usize, opts: RenderOptions) -> Image {
    let layer_count = doc.layers.len().max(1);
    let mut layers = vec![Image::new(width, height, Px::TRANSPARENT); layer_count];
    let mut coverage = Coverage::new(width, height);
    let to_output: Vec<Affine> = (0..layer_count).map(|i| layer_to_output(doc, i)).collect();

    // Embedded images, decoded on first use.
    let mut decoded: Vec<Option<Image>> = vec![None; doc.images.len()];

    for op in &replay.ops {
        match op {
            Op::Image { layer, image, to_layer, .. } => {
                let li = (*layer as usize).min(layer_count - 1);
                let Some(entry) = decoded.get_mut(*image as usize) else { continue };
                if entry.is_none() {
                    *entry = crate::image::decode_embedded(&doc.images[*image as usize].data).ok();
                }
                let Some(src) = entry.as_ref() else { continue };
                draw_image(&mut layers[li], src, &to_output[li].then_after(to_layer), opts);
            }
            Op::Draw(stroke) => {
                let li = (stroke.layer as usize).min(layer_count - 1);
                draw_stroke(&mut layers[li], &mut coverage, stroke, &to_output[li], opts);
            }
            Op::Merge { into, from, opacity_src, opacity_dst, .. } => {
                let (into, from) = (*into as usize, *from as usize);
                if into >= layer_count || from >= layer_count || into == from {
                    continue;
                }
                let src = std::mem::replace(&mut layers[from], Image::new(width, height, Px::TRANSPARENT));
                for (dst, s) in layers[into].pixels.iter_mut().zip(&src.pixels) {
                    *dst = s.scale(*opacity_src).over(dst.scale(*opacity_dst));
                    if opts.quantize {
                        *dst = dst.quantized();
                    }
                }
            }
            Op::Cut { layer, rect, .. } => {
                let li = (*layer as usize).min(layer_count - 1);
                let back = to_output[li].inverse();
                let img = &mut layers[li];
                for py in 0..height {
                    for px in 0..width {
                        let (x, y, _) = back.apply({
                            let (cx, cy) = centre(img, px, py);
                            (cx, cy, 0.0)
                        });
                        if in_rect((x, y), *rect) {
                            *img.get_mut(px, py) = Px::TRANSPARENT;
                        }
                    }
                }
            }
            Op::Paste { layer, from, rect, source, place, .. } => {
                let li = (*layer as usize).min(layer_count - 1);
                let Some(strokes) = replay.sketch.get(from) else { continue };
                // The selection is placed by the paste's matrices, then the
                // whole layer by its own (header) matrix.
                let xf = to_output[li]
                    .then_after(&Affine::from_matrix(place))
                    .then_after(&Affine::from_matrix(source));
                let mut tmp = Image::new(width, height, Px::TRANSPARENT);
                for stroke in strokes {
                    draw_stroke(&mut tmp, &mut coverage, stroke, &xf, opts);
                }
                // Keep only what falls inside the selection (sketch coords).
                let back = xf.inverse();
                for py in 0..height {
                    for px in 0..width {
                        let src = tmp.get(px, py);
                        if src.a <= 0.0 {
                            continue;
                        }
                        let (cx, cy) = centre(&tmp, px, py);
                        let (x, y, _) = back.apply((cx, cy, 0.0));
                        if in_rect((x, y), *rect) {
                            let dst = layers[li].get_mut(px, py);
                            *dst = src.over(*dst);
                        }
                    }
                }
            }
        }
    }

    // Background, then layers in display order (assumed bottom first).
    let bg = doc.background_color;
    // Paper: plain colour (RenderCanvasPaper), or the embedded texture
    // tinted by it. The paper zoom/transform isn't known for zoomed views
    // yet, so the texture is drawn as at zoom 1, fixed to the output.
    let colour = Px::opaque(bg.r, bg.g, bg.b);
    let texture = (doc.paper_texture != 0)
        .then(|| doc.images.first())
        .flatten()
        .and_then(|img| crate::image::decode_embedded(&img.data).ok());
    let mut out = match texture {
        Some(tex) => crate::paper::Paper::new(&tex, colour, doc.paper_strength).render(width, height, 1.0),
        None => Image::new(width, height, colour),
    };
    let order: Vec<usize> = if doc.layer_order.is_empty() {
        (0..layer_count).collect()
    } else {
        doc.layer_order.iter().map(|&i| i as usize).filter(|&i| i < layer_count).collect()
    };
    for i in order {
        let (visible, opacity) = doc.layers.get(i).map(|l| (l.visible, l.opacity)).unwrap_or((true, 1.0));
        if !visible {
            continue;
        }
        for (dst, src) in out.pixels.iter_mut().zip(&layers[i].pixels) {
            *dst = src.scale(opacity).over(*dst);
        }
    }
    out
}

/// Draws `src` into `layer`, where `xf` maps image coordinates (u, v in
/// 0..1, v down) to output pixels. Bilinear sampling (texel centres at
/// half-integers); quad edges aren't anti-aliased: pixel centres inside
/// are drawn.
fn draw_image(layer: &mut Image, src: &Image, xf: &Affine, opts: RenderOptions) {
    let back = xf.inverse();
    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(u, v)| xf.apply((u, v, 0.0)));
    let (x0, x1) = corners.iter().fold((f64::MAX, f64::MIN), |(lo, hi), c| (lo.min(c.0), hi.max(c.0)));
    let (y0, y1) = corners.iter().fold((f64::MAX, f64::MIN), |(lo, hi), c| (lo.min(c.1), hi.max(c.1)));
    let Some((px0, px1, py0, py1)) = pixel_range(layer, x0, x1, y0, y1) else { return };
    let (sw, sh) = (src.width as f64, src.height as f64);
    let texel = |x: isize, y: isize| src.get(x.clamp(0, src.width as isize - 1) as usize, y.clamp(0, src.height as isize - 1) as usize);
    let mix = |a: Px, b: Px, t: f32| Px {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    };
    for py in py0..=py1 {
        for px in px0..=px1 {
            let (cx, cy) = centre(layer, px, py);
            let (u, v, _) = back.apply((cx, cy, 0.0));
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let (fx, fy) = (u * sw - 0.5, v * sh - 0.5);
            let (ix, iy) = (fx.floor(), fy.floor());
            let (tx, ty) = ((fx - ix) as f32, (fy - iy) as f32);
            let (ix, iy) = (ix as isize, iy as isize);
            let top = mix(texel(ix, iy), texel(ix + 1, iy), tx);
            let bottom = mix(texel(ix, iy + 1), texel(ix + 1, iy + 1), tx);
            let dst = layer.get_mut(px, py);
            *dst = mix(top, bottom, ty).over(*dst);
            if opts.quantize {
                *dst = dst.quantized();
            }
        }
    }
}

/// Draws one stroke into `layer`, mapping layer space to output with `xf`.
fn draw_stroke(layer: &mut Image, coverage: &mut Coverage, stroke: &StrokeOp, xf: &Affine, opts: RenderOptions) {
    // Fit in layer units (Mischief's thresholds), then map to output.
    let points: Vec<_> = stroke_points(stroke, opts).into_iter().map(|p| xf.apply(p)).collect();
    let mut pen = stroke.pen.clone();
    pen.settings.size *= xf.scale() as f32;
    match pen.kind {
        1 => draw_pencil(layer, &points, &pen, opts),
        2 => draw_chisel(layer, coverage, &points, &pen, opts),
        _ => draw_marker(layer, coverage, &points, &pen, opts),
    }
}

fn stroke_points(stroke: &StrokeOp, opts: RenderOptions) -> Vec<(f64, f64, f64)> {
    if !opts.fit || !stroke.freehand {
        return stroke.points.clone();
    }
    let raw: Vec<Sample> = stroke
        .points
        .iter()
        .map(|&(x, y, p)| Sample { x: x as f32, y: y as f32, pressure: p as f32 })
        .collect();
    process_scaled(&raw, 0, FitScale::new(1.0))
        .into_iter()
        .map(|s| (s.x as f64, s.y as f64, s.pressure as f64))
        .collect()
}

/// Pressure response shared by both shaders: `ratio·(1 − p) + p`, where
/// the file stores `1 − ratio` as the "min" setting.
fn response(sensitivity: f32, p: f64) -> f64 {
    let ratio = 1.0 - sensitivity as f64;
    ratio * (1.0 - p) + p
}

/// The vertex color Mischief sets: 8-bit RGB premultiplied by the 8-bit pen
/// opacity, with truncation (`SetOpenGLColorAndBlendState`).
fn pen_color(pen: &Pen) -> Px {
    let a = (pen.settings.opacity.clamp(0.0, 1.0) * 255.0).round();
    let k = a / 255.0;
    let c = |v: u8| (v as f32 * k).trunc() / 255.0;
    Px { r: c(pen.color.r), g: c(pen.color.g), b: c(pen.color.b), a: a / 255.0 }
}

/// Applies one fragment of `density` (0..1) for `pen` onto `dst`.
fn blend(dst: &mut Px, pen: &Pen, color: Px, density: f32, quantize: bool) {
    let src = color.scale(density);
    // Pen: ONE, ONE_MINUS_SRC_ALPHA. Eraser: ZERO, ONE_MINUS_SRC_ALPHA.
    *dst = if pen.eraser { dst.scale(1.0 - src.a) } else { src.over(*dst) };
    if quantize {
        *dst = dst.quantized();
    }
}

/// Pixel range covering canvas x in [x0, x1] and canvas y in [y0, y1].
fn pixel_range(img: &Image, x0: f64, x1: f64, y0: f64, y1: f64) -> Option<(usize, usize, usize, usize)> {
    let h = img.height as f64;
    let (px0, px1) = ((x0 - 0.5).floor().max(0.0), (x1 + 0.5).ceil().min(img.width as f64 - 1.0));
    let (py0, py1) = ((h - y1 - 0.5).floor().max(0.0), (h - y0 + 0.5).ceil().min(h - 1.0));
    (px0 <= px1 && py0 <= py1).then_some((px0 as usize, px1 as usize, py0 as usize, py1 as usize))
}

/// Canvas coordinates of a pixel's centre.
fn centre(img: &Image, px: usize, py: usize) -> (f64, f64) {
    (px as f64 + 0.5, img.height as f64 - py as f64 - 0.5)
}

// ---- Marker ---------------------------------------------------------------

/// Per-stroke coverage, so a stroke overlapping itself keeps its densest
/// value instead of blending twice (Mischief's depth-band trick).
struct Coverage {
    width: usize,
    values: Vec<f32>,
}

impl Coverage {
    fn new(width: usize, height: usize) -> Self {
        Coverage { width, values: vec![0.0; width * height] }
    }
}

/// Marker cross-section: a ±0.8 px anti-aliasing ramp centred on the edge,
/// narrowing for thin strokes so they fade instead of vanishing.
fn marker_profile(rad: f64, dist: f64) -> f64 {
    ((rad - dist + rad.min(0.8)) / 1.6).clamp(0.0, 1.0)
}

fn draw_marker(img: &mut Image, cov: &mut Coverage, pts: &[(f64, f64, f64)], pen: &Pen, opts: RenderOptions) {
    if pts.is_empty() {
        return;
    }
    let size = pen.settings.size as f64;
    let width = |p: f64| size * response(pen.settings.size_min, p);
    let density = |p: f64, dist: f64| {
        response(pen.settings.opacity_min, p) * marker_profile(width(p) * 0.5, dist)
    };

    // Accumulate the stroke's coverage, remembering the touched area.
    let (mut bx0, mut bx1, mut by0, mut by1) = (usize::MAX, 0, usize::MAX, 0);
    let segments: Vec<_> = if pts.len() == 1 { vec![(pts[0], pts[0])] } else { pts.windows(2).map(|w| (w[0], w[1])).collect() };
    for (a, b) in segments {
        let reach = width(a.2).max(width(b.2)) * 0.5 + 1.6;
        let Some((x0, x1, y0, y1)) =
            pixel_range(img, a.0.min(b.0) - reach, a.0.max(b.0) + reach, a.1.min(b.1) - reach, a.1.max(b.1) + reach)
        else {
            continue;
        };
        (bx0, bx1, by0, by1) = (bx0.min(x0), bx1.max(x1), by0.min(y0), by1.max(y1));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let (x, y) = centre(img, px, py);
                let t = if len2 > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let (cx, cy) = (a.0 + dx * t, a.1 + dy * t);
                let p = a.2 + (b.2 - a.2) * t;
                let d = density(p, ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()) as f32;
                let slot = &mut cov.values[py * cov.width + px];
                *slot = slot.max(d);
            }
        }
    }
    apply_coverage(img, cov, (bx0, bx1, by0, by1), pen, opts);
}

/// Blends a stroke's accumulated coverage in `(x0, x1, y0, y1)` (inclusive;
/// empty if x0 > x1) onto the layer and clears it.
fn apply_coverage(img: &mut Image, cov: &mut Coverage, (x0, x1, y0, y1): (usize, usize, usize, usize), pen: &Pen, opts: RenderOptions) {
    if x0 > x1 {
        return;
    }
    let color = pen_color(pen);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let slot = &mut cov.values[py * cov.width + px];
            if *slot > 0.0 {
                blend(img.get_mut(px, py), pen, color, *slot, opts.quantize);
                *slot = 0.0;
            }
        }
    }
}

// ---- Chisel ---------------------------------------------------------------

/// Half-length of the chisel nib for pen radius `r` (output pixels):
/// 3 r, shortened for radii under 0.8 px and collapsing to a dot at
/// 0.32 px (`MakeCellVertices`, pen kind 2).
fn chisel_half_length(r: f64) -> f64 {
    if r >= 0.8 {
        3.0 * r
    } else if r * 2.5 <= 0.8 {
        0.0
    } else {
        3.0 * r + 2.0 * (r - 0.8)
    }
}

type Pt = (f64, f64);

fn segment_distance(q: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((q.0 - a.0) * dx + (q.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    ((q.0 - a.0 - dx * t).powi(2) + (q.1 - a.1 - dy * t).powi(2)).sqrt()
}

/// Distance from `q` to a quadrilateral (0 inside, even-odd rule).
fn quad_distance(q: Pt, quad: [Pt; 4]) -> f64 {
    let mut inside = false;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < a.0 + (q.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    if inside {
        return 0.0;
    }
    (0..4).map(|i| segment_distance(q, quad[i], quad[(i + 1) % 4])).fold(f64::MAX, f64::min)
}

/// Chisel pen: a flat nib at a fixed 45° diagonal, half-length 3 × pen
/// radius, swept along the stroke. Shaded with the marker's edge profile at
/// the pen radius around the swept shape.
fn draw_chisel(img: &mut Image, cov: &mut Coverage, pts: &[(f64, f64, f64)], pen: &Pen, opts: RenderOptions) {
    if pts.is_empty() {
        return;
    }
    let size = pen.settings.size as f64;
    let radius = |p: f64| size * 0.5 * response(pen.settings.size_min, p);
    let diag = std::f64::consts::FRAC_1_SQRT_2;
    let nib = |(x, y, p): (f64, f64, f64)| {
        let l = chisel_half_length(radius(p)) * diag;
        ((x + l, y + l), (x - l, y - l))
    };

    let (mut bx0, mut bx1, mut by0, mut by1) = (usize::MAX, 0, usize::MAX, 0);
    let steps: Vec<_> = if pts.len() == 1 { vec![(pts[0], pts[0])] } else { pts.windows(2).map(|w| (w[0], w[1])).collect() };
    for (a, b) in steps {
        let ((a1, a2), (b1, b2)) = (nib(a), nib(b));
        let quad = [a1, b1, b2, a2];
        let reach = radius(a.2).max(radius(b.2)) + 1.6;
        let xs = quad.map(|v| v.0);
        let ys = quad.map(|v| v.1);
        let (minx, maxx) = (xs.iter().cloned().fold(f64::MAX, f64::min), xs.iter().cloned().fold(f64::MIN, f64::max));
        let (miny, maxy) = (ys.iter().cloned().fold(f64::MAX, f64::min), ys.iter().cloned().fold(f64::MIN, f64::max));
        let Some((x0, x1, y0, y1)) = pixel_range(img, minx - reach, maxx + reach, miny - reach, maxy + reach) else {
            continue;
        };
        (bx0, bx1, by0, by1) = (bx0.min(x0), bx1.max(x1), by0.min(y0), by1.max(y1));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let (x, y) = centre(img, px, py);
                let t = if len2 > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let p = a.2 + (b.2 - a.2) * t;
                let dist = quad_distance((x, y), quad);
                let d = (response(pen.settings.opacity_min, p) * marker_profile(radius(p), dist)) as f32;
                let slot = &mut cov.values[py * cov.width + px];
                *slot = slot.max(d);
            }
        }
    }
    apply_coverage(img, cov, (bx0, bx1, by0, by1), pen, opts);
}

// ---- Pencil ---------------------------------------------------------------

/// GLSL `fract(sin(dot(v, vec2(12.9898, 78.233))) * 43758.5453)` in f32.
fn hash(x: f32, y: f32) -> f32 {
    let v = (x * 12.9898 + y * 78.233).sin() * 43758.547;
    v - v.floor()
}

fn draw_pencil(img: &mut Image, pts: &[(f64, f64, f64)], pen: &Pen, opts: RenderOptions) {
    let size = pen.settings.size as f64;
    let factor = |p: f64| response(pen.settings.size_min, p);
    let spacing = |p: f64| (0.2 * size).max(0.1) * factor(p).max(0.1);
    let color = pen_color(pen);
    let noise_scale = pen.settings.noise;
    let strong = pen.settings.opacity >= 0.3;

    let stamp = |img: &mut Image, (cx, cy, p): (f64, f64, f64)| {
        let rad = factor(p) * size * 0.5;
        if rad <= 0.0 {
            return;
        }
        let Some((x0, x1, y0, y1)) = pixel_range(img, cx - rad, cx + rad, cy - rad, cy + rad) else { return };
        let opacity = response(pen.settings.opacity_min, p) as f32;
        for py in y0..=y1 {
            for px in x0..=x1 {
                let (x, y) = centre(img, px, py);
                // Square cell: only pixel centres inside it are drawn.
                if (x - cx).abs() > rad || (y - cy).abs() > rad {
                    continue;
                }
                let d = (((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / rad) as f32;
                let noise = noise_scale * (hash(x as f32 * d, y as f32 * d) - 0.5)
                    * (4.0 * (1.0 - d)).clamp(0.0, 1.0);
                let mut o = opacity * (0.95 - d + noise).clamp(0.0, 1.0);
                // Mischief's correction against visible stamp circles.
                if strong {
                    if o <= 0.5 {
                        o = o * o * 2.0;
                    }
                } else if o <= 0.35 {
                    o = o * o * 2.85714;
                }
                if o > 0.0 {
                    blend(img.get_mut(px, py), pen, color, o, opts.quantize);
                }
            }
        }
    };

    let Some(&first) = pts.first() else { return };
    stamp(img, first);
    let mut carry = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length == 0.0 {
            continue;
        }
        let at = |t: f64| (a.0 + dx * t, a.1 + dy * t, a.2 + (b.2 - a.2) * t);
        let mut pos = 0.0;
        loop {
            let to_next = spacing(at(pos / length).2) - carry;
            if pos + to_next > length {
                carry += length - pos;
                break;
            }
            pos += to_next;
            carry = 0.0;
            stamp(img, at(pos / length));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_profile_has_a_soft_edge() {
        assert_eq!(marker_profile(10.0, 0.0), 1.0);
        assert!((marker_profile(10.0, 10.0) - 0.5).abs() < 1e-9); // half at the edge
        assert_eq!(marker_profile(10.0, 11.0), 0.0);
    }

    #[test]
    fn pressure_response_matches_shader() {
        // size_min 1.0 means "fully pressure sensitive": zero at p = 0.
        assert_eq!(response(1.0, 0.0), 0.0);
        assert_eq!(response(0.0, 0.0), 1.0);
        assert!((response(0.5, 0.5) - 0.75).abs() < 1e-9);
    }

    #[test]
    fn pen_color_is_premultiplied_and_truncated() {
        let pen = Pen {
            kind: 0,
            color: art_format::Rgb { r: 255, g: 100, b: 0 },
            settings: art_format::PenSettings { noise: 0.0, size: 1.0, size_min: 0.0, opacity: 0.5, opacity_min: 0.0 },
            eraser: false,
        };
        let c = pen_color(&pen);
        assert_eq!(c.a, 128.0 / 255.0);
        assert_eq!((c.r * 255.0).round(), 128.0); // 255 × 128/255
        assert_eq!((c.g * 255.0).round(), 50.0); // trunc(100 × 0.50196)
    }
}
