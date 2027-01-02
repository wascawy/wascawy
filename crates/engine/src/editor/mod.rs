// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Document editing: drawing new strokes the way Mischief records them.
//!
//! - Input samples are in output pixels (y up) of the view being drawn in.
//!   Like Mischief, a stroke is stored in those coordinates, preceded by a
//!   pen transform that maps them onto the layer; the transform's zoom
//!   scales the brush, whose size is fixed on screen.
//! - Input is smoothed first (Mischief's curve-fit passes), then stored as
//!   a full-precision first point plus steps of 1/32 unit with 10-bit
//!   pressure.
//! - Pen transform, settings, colour and eraser actions are written only
//!   when they change.
//!
//! The in-progress stroke has its own small GPU scene (`live_scene`). A
//! finished stroke is replayed on its own and its geometry appended to the
//! document's scene; undo truncates the scene back. The whole scene is only
//! built when a document is opened. `take_sync` tells the renderer how much
//! of the scene is unchanged since it last looked, so it uploads only the
//! rest.

use std::collections::HashMap;

use art_format::{
    Action, ActionKind, ArtFile, Document, Layer, Magic, Matrix, Pen as FilePen, PenSettings, Pin, Rgb, ShapePoint, SketchLayer, Stroke,
    StrokeStep,
};
use pen_core::Sample;
use pen_core::fit::{FitScale, process_scaled};

use crate::affine::Affine;
use crate::gpu::SceneLens;
use crate::gpu::{self, GpuScene};
use crate::image::Image;
use crate::render::{RenderOptions, render};
use crate::replay::{Op, Pen, Replay, Replayer, Sketch, StrokeOp, replay, replay_sketch};

mod drawing;
mod images;
mod layers;
mod region;
mod scene;
mod selection;
#[cfg(test)]
mod tests;
mod undo;

pub use self::drawing::{brush_preview, encode_stroke};
pub use self::images::{ImportError, MAX_LAYERS};
pub use self::layers::LayerInfo;
use self::{drawing::*, layers::*, region::*, scene::*, selection::*, undo::*};

/// A shape in input pixels (y up), as Mischief's shape tools record them.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line([Sample; 2]),
    /// Open (a polyline) or closed (a polygon).
    Polyline {
        points: Vec<Sample>,
        closed: bool,
    },
    /// Centre and size; `angle` in degrees, counter-clockwise about the
    /// centre (turned while still editable, as in Mischief).
    Rect {
        cx: f32,
        cy: f32,
        w: f32,
        h: f32,
        angle: f32,
    },
    /// Centre, full width and height, and angle as for `Rect`.
    Ellipse {
        cx: f32,
        cy: f32,
        w: f32,
        h: f32,
        angle: f32,
    },
}

impl Shape {
    fn action(&self) -> ActionKind {
        let pt = |s: &Sample| art_format::ShapePoint { x: s.x, y: s.y, pressure: s.pressure };
        match self {
            Shape::Line([a, b]) => ActionKind::Line([pt(a), pt(b)]),
            Shape::Polyline { points, closed } => {
                ActionKind::Polyline { code: if *closed { 4 } else { 3 }, points: points.iter().map(pt).collect() }
            }
            &Shape::Rect { cx, cy, w, h, angle } => ActionKind::Rect { x: cx, y: cy, w, h, angle },
            &Shape::Ellipse { cx, cy, w, h, angle } => ActionKind::Ellipse { cx, cy, w, h, angle },
        }
    }
}

/// The pen used for new strokes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tool {
    /// 0 marker, 1 pencil, 2 chisel.
    pub kind: u32,
    pub color: Rgb,
    /// Size is in screen pixels, as in Mischief.
    pub settings: PenSettings,
    pub eraser: bool,
}

impl Default for Tool {
    fn default() -> Self {
        Tool {
            kind: 0,
            color: Rgb { r: 0, g: 0, b: 0 },
            settings: PenSettings { noise: 0.0, size: 20.0, size_min: 1.0, opacity: 1.0, opacity_min: 0.0 },
            eraser: false,
        }
    }
}

pub struct Editor {
    art: ArtFile,
    /// The GPU scene of `art`, and what keeps it in step.
    cache: SceneCache,
    tool: Tool,
    /// Curve-fit passes applied to new strokes: 4, 8, 16 or 24 for
    /// Mischief's curve-fit levels 0–3 (Preferences ▸ Freehand curve
    /// smoothing; `gfxSetCanvasAttrs`).
    smoothing: u32,
    active_layer: u32,
    live: Option<LiveStroke>,
    live_scene: GpuScene,
    live_revision: u64,
    undo: Vec<Step>,
    redo: Vec<Redo>,
    /// The last copied or cut selection.
    clipboard: Option<Clipboard>,
    /// A selection being moved (see `begin_selection_transform`).
    moving: Option<Moving>,
    /// An imported image being placed (see `import_image`).
    placing: Option<Moving>,
    /// Bumped whenever the document's images change.
    images_revision: u64,
}

/// The layer unknown field from an empty Mischief 2.1.5 document; its
/// meaning isn't known (it varies with content) and Mischief accepts it.
const LAYER_UNKNOWN_COUNT: u32 = 50948;

/// Header bytes of a Mischief 2.1.5 file (container version 0x82). Their
/// meaning isn't known; these come from an empty document.
const HEADER_0X82: [u8; 0x21] = [
    0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00,
    0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x4d, 0x00, 0x00, 0x00,
];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// An empty document like the one Mischief creates: one layer, white paper,
/// black marker.
pub fn empty_document() -> ArtFile {
    let tool = Tool::default();
    ArtFile {
        magic: Magic::E9,
        container_version: 0x82,
        header_unknown: HEADER_0X82.to_vec(),
        pins: vec![Pin { matrix: IDENTITY, name: "Home".into(), name_bytes: b"Home\0".to_vec() }],
        document: Document {
            version: 2,
            active_layer: 0,
            paper_texture: 0,
            background_color: Rgb { r: 255, g: 255, b: 255 },
            paper_strength: 1.0,
            unknown_13: 1,
            unknown_17: 1,
            unknown_1b: 0,
            unknown_1f: 0,
            pen: FilePen { kind: tool.kind, color: tool.color, settings: tool.settings, is_eraser: false },
            unknown_42: 0,
            unknown_46: 1.0f32.to_bits(),
            view_matrix: IDENTITY,
            view_zoom: 1.0,
            layer_order: vec![0],
            layers: vec![Layer {
                visible: true,
                opacity: 1.0,
                name: "Layer 1".into(),
                name_bytes: layer_name_bytes("Layer 1"),
                unknown_count: LAYER_UNKNOWN_COUNT,
                matrix: IDENTITY,
                zoom: 1.0,
            }],
            images: Vec::new(),
            actions: vec![Action { layer: 0, kind: ActionKind::AddLayer(0) }],
            sketch_layers: Vec::new(),
            sketch_section: true,
            trailing: Vec::new(),
        },
    }
}

/// Makes a file's display order safe to edit: every entry names a layer,
/// once. An empty order (which renderers read as every layer) lists the
/// layers that aren't sketch layers, so adding a layer doesn't hide the
/// rest. Returns a warning for each repair.
fn repair_layer_order(d: &mut Document) -> Vec<String> {
    let mut warnings = Vec::new();
    let n = d.layers.len();
    let mut seen = vec![false; n];
    let before = d.layer_order.len();
    d.layer_order.retain(|&l| {
        let ok = (l as usize) < n && !seen[l as usize];
        if ok {
            seen[l as usize] = true;
        } else {
            warnings.push(format!("layer order: entry {l} dropped (no such layer, or listed twice)"));
        }
        ok
    });
    if d.layer_order.is_empty() && n > 0 {
        if before > 0 {
            warnings.push("layer order: no valid entries; showing every layer".into());
        }
        let sketches: Vec<u32> = d.sketch_layers.iter().map(|s| s.layer).collect();
        d.layer_order = (0..n as u32).filter(|l| !sketches.contains(l)).collect();
    }
    warnings
}

/// The file's 4x4 matrix for a 2D affine map.
pub fn to_matrix(a: &Affine) -> Matrix {
    [a.a as f32, a.b as f32, 0.0, 0.0, a.c as f32, a.d as f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, a.tx as f32, a.ty as f32, 0.0, 1.0]
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    pub fn new() -> Self {
        Self::from_art(empty_document())
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, art_format::Error> {
        Ok(Self::from_art(art_format::parse(bytes)?))
    }

    fn from_art(mut art: ArtFile) -> Self {
        let repairs = repair_layer_order(&mut art.document);
        let d = &art.document;
        let tool = Tool { kind: d.pen.kind, color: d.pen.color, settings: d.pen.settings, eraser: d.pen.is_eraser };
        let active_layer = d.active_layer.min(d.layers.len().saturating_sub(1) as u32);
        let mut cache = SceneCache::new(d);
        cache.scene.warnings.extend(repairs);
        Editor {
            art,
            cache,
            tool,
            smoothing: 4,
            active_layer,
            live: None,
            live_scene: GpuScene::default(),
            live_revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: None,
            moving: None,
            placing: None,
            images_revision: 0,
        }
    }

    /// The file bytes, with `view` (canvas → output pixels) saved as the
    /// document's view.
    pub fn to_bytes(&mut self, view: &Affine) -> Vec<u8> {
        let d = &mut self.art.document;
        d.view_matrix = to_matrix(view);
        d.view_zoom = view.scale() as f32;
        d.active_layer = self.active_layer;
        d.pen = FilePen { kind: self.tool.kind, color: self.tool.color, settings: self.tool.settings, is_eraser: self.tool.eraser };
        art_format::write(&self.art)
    }

    pub fn document(&self) -> &Document {
        &self.art.document
    }

    pub fn scene(&self) -> &GpuScene {
        &self.cache.scene
    }

    /// The document's history, to play back over `scene()` (valid until
    /// the document changes).
    pub fn playback(&self) -> crate::playback::Playback {
        let mut p = crate::playback::Playback::new(&self.art.document, &self.cache.scene);
        p.set_whole(self.content_bounds(&crate::affine::Affine::IDENTITY));
        p
    }

    pub fn revision(&self) -> u64 {
        self.cache.revision
    }

    pub fn live_scene(&self) -> &GpuScene {
        &self.live_scene
    }

    pub fn live_revision(&self) -> u64 {
        self.live_revision
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
    }

    pub fn set_smoothing(&mut self, passes: u32) {
        self.smoothing = passes;
    }

    pub fn pins(&self) -> &[Pin] {
        &self.art.pins
    }

    /// Pins are stored only in container version 0x82 files.
    pub fn add_pin(&mut self, name: &str, matrix: Matrix) -> bool {
        if self.art.container_version < 0x82 {
            return false;
        }
        let mut name_bytes = name.as_bytes().to_vec();
        name_bytes.push(0);
        self.art.pins.push(Pin { matrix, name: name.into(), name_bytes });
        true
    }

    pub fn remove_pin(&mut self, index: usize) {
        if index < self.art.pins.len() {
            self.art.pins.remove(index);
        }
    }
}
