// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! In-memory form of a Mischief `.art` file.
//!
//! Field names follow what is known. Anything not yet understood is kept
//! as raw values named after its byte offset, so nothing is lost and a
//! future writer can round-trip it. See `docs/art-format.md`.

/// A whole `.art` file.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtFile {
    /// Which of the two known magic numbers the file starts with.
    pub magic: Magic,
    /// Container version (`0x81`, `0x82`, or a value whose low byte is 0).
    pub container_version: u32,
    /// Unexplained header bytes between the version and the pins/size.
    pub header_unknown: Vec<u8>,
    /// Saved named views (container version `0x82` only).
    pub pins: Vec<Pin>,
    /// The decompressed document.
    pub document: Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Magic {
    /// `c5 b3 8b e9`
    E9,
    /// `c5 b3 8b e7`
    E7,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub matrix: Matrix,
    /// Decoded name (trimmed, cut at the first NUL).
    pub name: String,
    /// The name field as stored, written back unchanged.
    pub name_bytes: Vec<u8>,
}

/// Column-major 4x4 float matrix as stored in the file.
pub type Matrix = [f32; 16];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// The decompressed body: canvas settings, layers, images and the action log.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub version: u32,
    pub active_layer: u32,
    /// 1 when a paper texture is used, stored as `images[0]`; 0 otherwise.
    /// (Inferred from samples.)
    pub paper_texture: u32,
    /// Paper colour. Drawn as plain RGB.
    pub background_color: Rgb,
    /// Paper texture strength, 0..1. Stored even without a texture; it is
    /// not the background's transparency. (Inferred from samples.)
    pub paper_strength: f32,
    pub unknown_13: u32,
    pub unknown_17: u32,
    pub unknown_1b: u32,
    pub unknown_1f: u32,
    /// Pen settings at the time of saving.
    pub pen: Pen,
    pub unknown_42: u32,
    /// Raw bits; the Python reference reads this as an `f32` (1.0 in samples).
    pub unknown_46: u32,
    pub view_matrix: Matrix,
    pub view_zoom: f32,
    /// Layer indices in display order.
    pub layer_order: Vec<u32>,
    pub layers: Vec<Layer>,
    pub images: Vec<Image>,
    /// Everything drawn, in the order it was done. Replaying this log
    /// produces the picture.
    pub actions: Vec<Action>,
    /// Contents of the hidden sketch layers behind cut/copy and paste.
    pub sketch_layers: Vec<SketchLayer>,
    /// Whether the body has a sketch-layer section (older or unusual files
    /// may not). It's written back only then, or if there are sketch
    /// layers now, so such files round-trip exactly.
    pub sketch_section: bool,
    /// Bytes after everything understood (empty in all samples so far).
    pub trailing: Vec<u8>,
}

/// A hidden layer holding copies of the strokes a selection was cut or
/// copied from; `Paste` actions draw from it, clipped to the selection.
#[derive(Debug, Clone, PartialEq)]
pub struct SketchLayer {
    /// Index into [`Document::layers`].
    pub layer: u32,
    /// Its drawing actions, in order (pen settings, strokes, ...).
    pub actions: Vec<ActionKind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pen {
    /// Brush type: 0 marker, 1 pencil, 2 chisel (45° calligraphy nib).
    pub kind: u32,
    pub color: Rgb,
    pub settings: PenSettings,
    pub is_eraser: bool,
}

/// The adjustable brush parameters; also what action `0x34` sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenSettings {
    pub noise: f32,
    pub size: f32,
    /// How much pressure affects size: width at zero pressure is
    /// `size × (1 − size_min)`. The name follows the reference parser.
    pub size_min: f32,
    pub opacity: f32,
    /// How much pressure affects opacity, like `size_min`.
    pub opacity_min: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub visible: bool,
    pub opacity: f32,
    /// Decoded name (cut at the first NUL).
    pub name: String,
    /// The 256-byte name field as stored, written back unchanged.
    pub name_bytes: Vec<u8>,
    /// Named `action_count` in the reference, but the sample file has 392
    /// here with a single action, so the meaning is unclear.
    pub unknown_count: u32,
    pub matrix: Matrix,
    pub zoom: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Encoding type; values not yet mapped (the app bundles libjpeg).
    pub kind: u32,
    pub data: Vec<u8>,
}

/// One entry of the action log, applied to `layer`.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub layer: u32,
    pub kind: ActionKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ActionKind {
    /// `0x01`: a freehand pen stroke.
    Stroke(Stroke),
    /// `0x02`: straight line (two points with pressure).
    Line([ShapePoint; 2]),
    /// `0x03`: open polyline; `0x04`: closed polygon (drawn back to the
    /// first point). Confirmed against a Mischief export.
    Polyline { code: u32, points: Vec<ShapePoint> },
    /// `0x05`: rectangle by center and size.
    Rect { x: f32, y: f32, w: f32, h: f32, angle: f32 },
    /// `0x06`: ellipse by center and full width/height (Mischief draws
    /// radii `w/2`, `h/2`). Where `angle` is applied is not known yet.
    Ellipse { cx: f32, cy: f32, w: f32, h: f32, angle: f32 },
    /// `0x07`: place an image from [`Document::images`].
    DrawImage { dst_center: [f32; 2], dst_size: [f32; 2], unknown: u32, src_size: [u32; 2], image_id: u32 },
    /// `0x08`: a layer was created (the action's layer). The meaning of the
    /// argument isn't known yet.
    AddLayer(u32),
    /// `0x0c`: merge another layer into this one.
    MergeLayer { from_layer: u32, opacity_src: f32, opacity_dst: f32, matrix: Matrix, zoom: f32 },
    /// `0x0d`: set the layer's transform.
    LayerTransform { matrix: Matrix, zoom: f32 },
    /// `0x0e`: cut a rectangle out of the layer.
    Cut { rect: [f32; 4] },
    /// `0x0f`: paste a region from another layer.
    Paste { from_layer: u32, rect: [f32; 4], matrix1: Matrix, zoom1: f32, matrix2: Matrix, zoom2: f32 },
    /// `0x33`: the view (frame of reference) for the strokes that follow.
    PenTransform { matrix: Matrix, zoom: f32 },
    /// `0x34`: brush type and settings for the strokes that follow.
    PenSettings { kind: u32, settings: PenSettings },
    /// `0x35`: pen color.
    PenColor(Rgb),
    /// `0x36`: switch between eraser and pen.
    PenEraser(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapePoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// A freehand stroke exactly as stored: a full-precision first point, then
/// small integer steps. Keeping the raw form allows exact round-tripping.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub start: ShapePoint,
    pub steps: Vec<StrokeStep>,
}

/// One step of a stroke: movement in 1/32 units and a 10-bit pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrokeStep {
    pub dx: i16,
    pub dy: i16,
    pub pressure: u16,
    /// The stored sign bits (bit 0: x, bit 1: y). Normally they follow from
    /// `dx` and `dy`, but Mischief sometimes stores a zero move as "−0";
    /// keeping the bits lets such files round-trip byte for byte.
    pub sign_bits: u8,
}

impl StrokeStep {
    pub const UNITS_PER_STEP: f64 = 32.0;
    pub const MAX_PRESSURE: u16 = 0x3ff;

    /// A step with the sign bits implied by `dx` and `dy`.
    pub fn new(dx: i16, dy: i16, pressure: u16) -> Self {
        StrokeStep { dx, dy, pressure, sign_bits: (dx < 0) as u8 | ((dy < 0) as u8) << 1 }
    }
}

impl Stroke {
    /// Absolute points with pressure in `0.0..=1.0`, accumulated in `f64`.
    ///
    /// Whether Mischief itself accumulates in `f32` is not known yet; that
    /// matters for pixel-identical output on very long strokes.
    pub fn points(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        let first = (self.start.x as f64, self.start.y as f64, self.start.pressure as f64);
        let mut x = first.0;
        let mut y = first.1;
        std::iter::once(first).chain(self.steps.iter().map(move |s| {
            x += s.dx as f64 / StrokeStep::UNITS_PER_STEP;
            y += s.dy as f64 / StrokeStep::UNITS_PER_STEP;
            (x, y, s.pressure as f64 / StrokeStep::MAX_PRESSURE as f64)
        }))
    }

    pub fn len(&self) -> usize {
        1 + self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}
