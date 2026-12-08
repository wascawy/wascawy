// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! CPU reference renderer following Mischief's brush model
//! (docs/re-notes.md). Slow but deterministic: it is the yardstick the GPU
//! renderer will be checked against, and is itself checked against images
//! exported from Mischief.
//!
//! Coordinates: canvas units equal output pixels (zoom 1), canvas y points
//! up, so pixel row `py` covers canvas y `height − py − 1 .. height − py`.

use std::collections::HashMap;
use std::sync::Arc;

pub use crate::affine::Affine;
use crate::geometry::{chisel_half_length, pen_color, pencil_stamps, response, stroke_points};
use crate::gpu::GpuImage;
use crate::image::{Image, Px};
use crate::replay::{MAX_PASTE_OPS, Op, PasteDraw, PastePlanner, Pen, Replay, Sketch, StrokeOp};
use art_format::Document;

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    /// Re-fit stroke points with Mischief's Bézier fitting before drawing.
    pub fit: bool,
    /// Round to 8 bits after every blend, like an RGBA8 framebuffer.
    pub quantize: bool,
    /// Merge marker and chisel stroke points closer together than this
    /// (output pixels; 0 keeps them all). For thumbnails: far faster when
    /// whole strokes are a few pixels long, and within a pixel of exact.
    /// Pencil strokes are kept: their tone builds up from every stamp.
    pub simplify_px: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { fit: true, quantize: true, simplify_px: 0.0 }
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
    let to_output: Vec<Affine> = (0..layer_count).map(|i| layer_to_output(doc, i)).collect();

    let mut rasters = RasterCache::default();
    let mut ctx = Ctx::new(&replay.sketch, Images::Document(doc), &mut rasters, width, height, opts);

    for op in &replay.ops {
        match op {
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
            Op::Draw(StrokeOp { layer, .. }) | Op::Image { layer, .. } | Op::Cut { layer, .. } | Op::Paste { layer, .. } => {
                let li = (*layer as usize).min(layer_count - 1);
                ctx.draw(&mut layers[li], op, &to_output[li], 0);
            }
        }
    }

    // Background, then layers in display order (assumed bottom first).
    let bg = doc.background_color;
    // Paper: plain colour (RenderCanvasPaper), or the embedded texture
    // tinted by it. The paper zoom/transform isn't known for zoomed views
    // yet, so the texture is drawn as at zoom 1, fixed to the output.
    let colour = Px::opaque(bg.r, bg.g, bg.b);
    let texture =
        (doc.paper_texture != 0).then(|| doc.images.first()).flatten().and_then(|img| crate::image::decode_embedded(&img.data).ok());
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
    let mut points: Vec<_> = stroke_points(stroke, opts.fit).into_iter().map(|p| xf.apply(p)).collect();
    if opts.simplify_px > 0.0 && stroke.pen.kind != 1 {
        points = simplify(&points, opts.simplify_px);
    }
    let mut pen = stroke.pen.clone();
    pen.settings.size *= xf.scale() as f32;
    match pen.kind {
        1 => draw_pencil(layer, &points, &pen, opts),
        2 => draw_chisel(layer, coverage, &points, &pen, opts),
        _ => draw_marker(layer, coverage, &points, &pen, opts),
    }
}

/// Where a drawing's embedded images come from.
enum Images<'a> {
    /// The document's, decoded on first use.
    Document(&'a Document),
    /// Already decoded for the GPU.
    Gpu(&'a [Option<GpuImage>]),
}

/// Pastes whose expansion would take more operations than this are drawn
/// from an image of their sketch while drawing such an image (the CPU is
/// slower than the GPU, and nesting is what makes them multiply).
const RASTER_EXPAND_OPS: u64 = 256;

/// How deep images of sketches may nest (each draws the next on the stack).
const MAX_RASTER_DEPTH: usize = 64;

/// Size limits for an image of a sketch, in pixels.
const MAX_RASTER_SIDE: f64 = 2048.0;
const MAX_RASTER_PIXELS: f64 = (1 << 21) as f64;

/// Identifies an image of a sketch: the sketch's content, the part of it
/// the paste shows and the image's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey {
    sketch: u64,
    rect: [u32; 4],
    source: [u64; 6],
    size: (usize, usize),
}

impl RasterKey {
    pub(crate) fn new(sketch: &Sketch, rect: &[f32; 4], source: &Affine, size: (usize, usize)) -> Self {
        let s = source;
        RasterKey { sketch: sketch.id, rect: rect.map(f32::to_bits), source: [s.a, s.b, s.c, s.d, s.tx, s.ty].map(f64::to_bits), size }
    }
}

/// Images of sketches already drawn, for pastes too costly to draw stroke
/// by stroke (see `PasteDraw::Raster`).
#[derive(Debug, Clone, Default)]
pub struct RasterCache {
    images: HashMap<RasterKey, Arc<Image>>,
}

/// The size of the image a paste showing `rect` (`[x, y, w, h]`, in the
/// window it was copied from) is drawn from, at `scale` pixels per window
/// unit, within the size limits. `None` for an empty or invalid rectangle.
pub fn raster_size(rect: &[f32; 4], scale: f64) -> Option<(usize, usize)> {
    let (w, h) = (rect[2] as f64 * scale, rect[3] as f64 * scale);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return None;
    }
    let shrink = (MAX_RASTER_SIDE / w.max(h)).min((MAX_RASTER_PIXELS / (w * h)).sqrt()).min(1.0);
    Some(((w * shrink).ceil().max(1.0) as usize, (h * shrink).ceil().max(1.0) as usize))
}

/// Maps an image of a paste's `rect` (u, v in 0..1, v down) to the window
/// the rectangle is in.
pub fn raster_to_window(rect: &[f32; 4]) -> Affine {
    let [x, y, w, h] = rect.map(f64::from);
    Affine { a: w, b: 0.0, c: 0.0, d: -h, tx: x, ty: y + h }
}

/// Draws what a paste of sketch layer `from` shows through `rect` (seen
/// through `source`, the view it was copied in) into a `size` image, as
/// `raster_to_window` places it. `images` are the document's embedded
/// images; `cache` keeps the images of nested pastes drawn the same way.
pub fn rasterize_sketch(
    sketch: &HashMap<u32, Sketch>,
    images: &[Option<GpuImage>],
    cache: &mut RasterCache,
    from: u32,
    rect: &[f32; 4],
    source: &Affine,
    size: (usize, usize),
) -> Option<Arc<Image>> {
    Ctx::new(sketch, Images::Gpu(images), cache, 1, 1, RenderOptions::default()).raster(from, rect, source, size)
}

/// What drawing an op needs besides its target.
struct Ctx<'a> {
    sketch: &'a HashMap<u32, Sketch>,
    images: Images<'a>,
    /// Embedded images, decoded on first use.
    decoded: HashMap<u32, Option<Image>>,
    /// For the image being drawn into (its size).
    coverage: Coverage,
    opts: RenderOptions,
    planner: PastePlanner,
    rasters: &'a mut RasterCache,
    /// How many images of sketches are being drawn (nested).
    raster_depth: usize,
}

impl<'a> Ctx<'a> {
    fn new(
        sketch: &'a HashMap<u32, Sketch>,
        images: Images<'a>,
        rasters: &'a mut RasterCache,
        width: usize,
        height: usize,
        opts: RenderOptions,
    ) -> Self {
        Ctx {
            sketch,
            images,
            decoded: HashMap::new(),
            coverage: Coverage::new(width, height),
            opts,
            planner: PastePlanner::default(),
            rasters,
            raster_depth: 0,
        }
    }

    /// Embedded image `index`, decoded.
    fn image(&mut self, index: u32) -> Option<&Image> {
        let images = &self.images;
        self.decoded
            .entry(index)
            .or_insert_with(|| match images {
                Images::Document(doc) => doc.images.get(index as usize).and_then(|i| crate::image::decode_embedded(&i.data).ok()),
                Images::Gpu(list) => list.get(index as usize).and_then(|i| i.as_ref()).map(from_gpu_image),
            })
            .as_ref()
    }

    /// Draws `op` onto `img`; `to_output` maps the op's layer coordinates
    /// to output pixels; `depth` counts the pastes being expanded around it.
    /// Pastes draw their sketch's ops into a temporary image, then
    /// composite what falls inside the selection, as Mischief draws a
    /// pasted sketch layer; or, when that would cost too much, draw an
    /// image of the sketch made once.
    fn draw(&mut self, img: &mut Image, op: &Op, to_output: &Affine, depth: usize) {
        let (width, height) = (img.width, img.height);
        match op {
            Op::Draw(stroke) => draw_stroke(img, &mut self.coverage, stroke, to_output, self.opts),
            Op::Image { image, to_layer, .. } => {
                let opts = self.opts;
                let Some(src) = self.image(*image) else { return };
                draw_image(img, src, &to_output.then_after(to_layer), opts);
            }
            // Merges belong to the top level (and sketches have none).
            Op::Merge { .. } => {}
            Op::Cut { rect, to_layer, .. } => {
                let back = to_output.then_after(to_layer).inverse();
                for py in 0..height {
                    for px in 0..width {
                        let (cx, cy) = centre(img, px, py);
                        let (x, y, _) = back.apply((cx, cy, 0.0));
                        if in_rect((x, y), *rect) {
                            *img.get_mut(px, py) = Px::TRANSPARENT;
                        }
                    }
                }
            }
            Op::Paste { from, rect, source, place, .. } => {
                let sketches = self.sketch;
                let Some(sketch) = sketches.get(from) else { return };
                // (The GPU scene builder reports pastes not drawn exactly.)
                let limit = if self.raster_depth > 0 { RASTER_EXPAND_OPS } else { MAX_PASTE_OPS };
                match self.planner.plan(sketches, *from, depth, limit) {
                    PasteDraw::Skip => return,
                    PasteDraw::Raster => {
                        let window_to_output = to_output.then_after(place);
                        let Some(size) = raster_size(rect, window_to_output.scale()) else { return };
                        if let Some(raster) = self.raster(*from, rect, source, size) {
                            draw_image(img, &raster, &window_to_output.then_after(&raster_to_window(rect)), self.opts);
                        }
                        return;
                    }
                    PasteDraw::Expand => {}
                }
                let xf = to_output.then_after(&sketch.to_layer(source, place));
                let mut tmp = Image::new(width, height, Px::TRANSPARENT);
                for inner in &sketch.ops {
                    self.draw(&mut tmp, inner, &xf, depth + 1);
                }
                // Keep what falls inside the selection (where it was copied).
                let back = to_output.then_after(place).inverse();
                for py in 0..height {
                    for px in 0..width {
                        let src = tmp.get(px, py);
                        if src.a <= 0.0 {
                            continue;
                        }
                        let (cx, cy) = centre(&tmp, px, py);
                        let (x, y, _) = back.apply((cx, cy, 0.0));
                        if in_rect((x, y), *rect) {
                            let dst = img.get_mut(px, py);
                            *dst = src.over(*dst);
                            if self.opts.quantize {
                                *dst = dst.quantized();
                            }
                        }
                    }
                }
            }
        }
    }

    /// The image of sketch layer `from` for a paste showing `rect` through
    /// `source` (see `rasterize_sketch`), drawn now or taken from the cache.
    fn raster(&mut self, from: u32, rect: &[f32; 4], source: &Affine, size: (usize, usize)) -> Option<Arc<Image>> {
        let sketches = self.sketch;
        let sketch = sketches.get(&from)?;
        let key = RasterKey::new(sketch, rect, source, size);
        if let Some(found) = self.rasters.images.get(&key) {
            return Some(found.clone());
        }
        if self.raster_depth >= MAX_RASTER_DEPTH {
            return None;
        }
        let (w, h) = size;
        let [x, y, rw, rh] = rect.map(f64::from);
        let (sx, sy) = (w as f64 / rw, h as f64 / rh);
        let window_to_image = Affine { a: sx, b: 0.0, c: 0.0, d: sy, tx: -x * sx, ty: -y * sy };
        let xf = window_to_image.then_after(source).then_after(&sketch.matrix);
        let mut img = Image::new(w, h, Px::TRANSPARENT);
        let coverage = std::mem::replace(&mut self.coverage, Coverage::new(w, h));
        self.raster_depth += 1;
        for op in &sketch.ops {
            self.draw(&mut img, op, &xf, 0);
        }
        self.raster_depth -= 1;
        self.coverage = coverage;
        let img = Arc::new(img);
        self.rasters.images.insert(key, img.clone());
        Some(img)
    }
}

/// A GPU image (8-bit premultiplied) as an `Image`.
fn from_gpu_image(g: &GpuImage) -> Image {
    let pixels = g.rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| Px {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    });
    Image { width: g.width as usize, height: g.height as usize, pixels: pixels.collect() }
}

/// An `Image` (premultiplied) as an 8-bit GPU image.
pub fn to_gpu_image(img: &Image) -> GpuImage {
    GpuImage {
        width: img.width as u32,
        height: img.height as u32,
        rgba: img.pixels.iter().flat_map(|p| [p.r, p.g, p.b, p.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect(),
    }
}

/// Drops points closer than `min_dist` to the last kept one (keeping the
/// first and last), carrying the highest pressure of each dropped run to
/// the next kept point so the stroke doesn't get thinner.
fn simplify(pts: &[(f64, f64, f64)], min_dist: f64) -> Vec<(f64, f64, f64)> {
    let Some((&first, rest)) = pts.split_first() else { return Vec::new() };
    let mut out = vec![first];
    let mut carried = f64::MIN;
    for (i, &(x, y, p)) in rest.iter().enumerate() {
        let last = *out.last().expect("first is kept");
        let far = (x - last.0).hypot(y - last.1) >= min_dist;
        if far || i == rest.len() - 1 {
            out.push((x, y, p.max(carried)));
            carried = f64::MIN;
        } else {
            carried = carried.max(p);
        }
    }
    out
}

/// Applies one fragment of `density` (0..1) for `pen` onto `dst`.
fn blend(dst: &mut Px, pen: &Pen, color: [f32; 4], density: f32, quantize: bool) {
    let color = Px { r: color[0], g: color[1], b: color[2], a: color[3] };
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
    let density = |p: f64, dist: f64| response(pen.settings.opacity_min, p) * marker_profile(width(p) * 0.5, dist);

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
                let noise = noise_scale * (hash(x as f32 * d, y as f32 * d) - 0.5) * (4.0 * (1.0 - d)).clamp(0.0, 1.0);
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

    for c in pencil_stamps(pts, size, pen.settings.size_min) {
        stamp(img, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_merges_close_points_keeping_ends_and_peak_pressure() {
        assert!(simplify(&[], 0.5).is_empty());
        assert_eq!(simplify(&[(1.0, 2.0, 0.3)], 0.5), vec![(1.0, 2.0, 0.3)]);
        // Points 0.1 apart: the middle ones merge; the end stays, carrying
        // the highest pressure of the points merged into it.
        let pts: Vec<_> = (0..=4).map(|i| (i as f64 * 0.1, 0.0, [0.2, 0.9, 0.4, 0.1, 0.3][i])).collect();
        assert_eq!(simplify(&pts, 0.5), vec![(0.0, 0.0, 0.2), (0.4, 0.0, 0.9)]);
        // Points further apart than the threshold are all kept.
        let far: Vec<_> = (0..5).map(|i| (i as f64, 0.0, 0.5)).collect();
        assert_eq!(simplify(&far, 0.5), far);
        // A merged run's peak goes to the next kept point, not further.
        let mix = [(0.0, 0.0, 0.1), (0.1, 0.0, 1.0), (1.0, 0.0, 0.2), (2.0, 0.0, 0.3)];
        assert_eq!(simplify(&mix, 0.5), vec![(0.0, 0.0, 0.1), (1.0, 0.0, 1.0), (2.0, 0.0, 0.3)]);
    }

    #[test]
    fn simplified_render_stays_close_to_full() {
        let mut e = crate::editor::Editor::new();
        e.begin_stroke(&crate::affine::Affine::IDENTITY, pen_core::Sample { x: 0.0, y: 0.0, pressure: 0.8 });
        for i in 1..400 {
            let t = i as f32 * 0.05;
            e.add_sample(pen_core::Sample { x: t * 20.0, y: (t * 0.7).sin() * 60.0, pressure: 0.8 });
        }
        e.end_stroke();
        let doc = e.document();
        let sc = crate::replay::replay(doc);
        let mut d = doc.clone();
        // Zoomed out: many points per output pixel.
        d.view_matrix = crate::editor::to_matrix(&crate::affine::Affine { a: 0.2, b: 0.0, c: 0.0, d: 0.2, tx: 10.0, ty: 40.0 });
        let full = render(&d, &sc, 100, 80, RenderOptions::default());
        let fast = render(&d, &sc, 100, 80, RenderOptions { simplify_px: 0.5, ..RenderOptions::default() });
        let worst = full.pixels.iter().zip(&fast.pixels).map(|(a, b)| (a.r - b.r).abs().max((a.a - b.a).abs())).fold(0.0, f32::max);
        assert!(full.pixels.iter().any(|p| p.r < 0.5), "stroke drawn");
        assert!(worst < 0.1, "simplified render differs by {worst}");
    }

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
        assert_eq!(c[3], 128.0 / 255.0);
        assert_eq!((c[0] * 255.0).round(), 128.0); // 255 × 128/255
        assert_eq!((c[1] * 255.0).round(), 50.0); // trunc(100 × 0.50196)
    }
}
