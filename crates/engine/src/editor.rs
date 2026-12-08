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

/// A shape in input pixels (y up), as Mischief's shape tools record them.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line([Sample; 2]),
    /// Open (a polyline) or closed (a polygon).
    Polyline {
        points: Vec<Sample>,
        closed: bool,
    },
    /// Centre and size.
    Rect {
        cx: f32,
        cy: f32,
        w: f32,
        h: f32,
    },
    /// Centre and full width and height.
    Ellipse {
        cx: f32,
        cy: f32,
        w: f32,
        h: f32,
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
            &Shape::Rect { cx, cy, w, h } => ActionKind::Rect { x: cx, y: cy, w, h, angle: 0.0 },
            &Shape::Ellipse { cx, cy, w, h } => ActionKind::Ellipse { cx, cy, w, h, angle: 0.0 },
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

struct LiveStroke {
    raw: Vec<Sample>,
    /// Input pixels → layer (the pen transform).
    input_to_layer: Affine,
}

/// Pen state as last written to the action log for one layer. (Mischief
/// writes the pen state again after adding a layer, so it's tracked per
/// layer.)
#[derive(Default, Clone)]
struct Written {
    transform: Option<(Matrix, f32)>,
    settings: Option<(u32, PenSettings)>,
    color: Option<Rgb>,
    eraser: Option<bool>,
}

pub struct Editor {
    art: ArtFile,
    scene: GpuScene,
    /// Bumped whenever `scene` changes.
    revision: u64,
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
    written: HashMap<u32, Written>,
    /// Replay state after the last action, to extend the scene from.
    replayer: Replayer,
    /// Sketch-layer strokes (pastes draw from them; edits don't change them).
    sketch: HashMap<u32, Sketch>,
    /// Output scale used for zoom-dependent geometry, fixed when opened.
    px_per_unit: f64,
    /// The scene prefix unchanged since the last `take_sync`.
    sync_keep: SceneLens,
    /// The last copied or cut selection.
    clipboard: Option<Clipboard>,
    /// A selection being moved (see `begin_selection_transform`).
    moving: Option<Moving>,
    /// An imported image being placed (see `import_image`).
    placing: Option<Moving>,
    /// Bumped whenever the document's images change.
    images_revision: u64,
}

/// Why an image couldn't be imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportError {
    /// Mischief allows 20 layers.
    TooManyLayers,
    /// Not a PNG or JPEG that can be decoded.
    Unsupported,
}

/// The most layers an import may add to, like Mischief
/// (`_appProcessImportImage`).
pub const MAX_LAYERS: usize = 20;

/// A copied selection: what pasting draws, like Mischief's sketch layer.
#[derive(Debug, Clone)]
struct Clipboard {
    /// The sketch layer's log: the copied drawings with their pen state.
    actions: Vec<ActionKind>,
    /// The copied layer's matrix and zoom, which the sketch layer keeps.
    matrix: Matrix,
    zoom: f32,
    /// The selection, `[x, y, w, h]` in output pixels (y up).
    selection: [f32; 4],
    /// The paste's clip, `[x, y, w, h]` in the paste's own frame, which
    /// `base` maps to output pixels as copied. For a plain copy that is
    /// the selection, and `base` is the identity.
    rect: [f32; 4],
    base: Affine,
    /// Sketch content → the paste's frame (the paste's `matrix1`): the
    /// view when copied, for a plain copy.
    view: Affine,
    /// Its sketch layer in this document, once pasted.
    sketch_layer: Option<u32>,
}

/// A selection being moved: the paste action that places it, and the
/// scene before that paste's ops, to replace them as it moves.
#[derive(Debug, Clone)]
struct Moving {
    action: usize,
    scene: SceneLens,
    moved: bool,
    /// The paste's frame → output pixels before it moves.
    base: Affine,
}

/// The state before an undoable step. Strokes and new layers only append,
/// so undo truncates back to it.
///
/// Visibility, opacity and names are changed outside undo (as in
/// Mischief), so of the layer properties, undo puts back only those its
/// own step changed (`props`). Every change to the display order is an
/// undoable step, so undo restores it whole.
struct Step {
    actions: usize,
    layers: usize,
    order: Vec<u32>,
    active_layer: u32,
    scene: SceneLens,
    warnings: usize,
    replayer: Replayer,
    written: HashMap<u32, Written>,
    /// Sketch layers (pastes add them).
    sketches: usize,
    /// Embedded images (imports add them).
    images: usize,
    /// Layer properties the step changes, as they were before it.
    props: LayerProps,
}

/// Layer properties an undoable step changed, to put back.
#[derive(Debug, Default)]
struct LayerProps {
    /// Every layer's matrix and zoom, for steps that change them (clear,
    /// layer transform). Only undoable steps change them, so restoring all
    /// of them undoes just the step.
    transforms: Option<Vec<(Matrix, f32)>>,
    /// A layer's opacity, for a merge (which sets the lower layer's to 1).
    opacity: Option<(u32, f32)>,
}

/// What an undo removed, to put back.
struct Redo {
    actions: Vec<Action>,
    layers: Vec<Layer>,
    sketches: Vec<SketchLayer>,
    images: Vec<art_format::Image>,
    gpu_images: Vec<Option<gpu::GpuImage>>,
    order: Vec<u32>,
    active_layer: u32,
    props: LayerProps,
}

/// A layer as the layers panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerInfo {
    pub index: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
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

/// The most of `name` a 256-byte, NUL-terminated name field holds: up to
/// 255 bytes, cut between characters (code review finding 10).
fn fit_layer_name(name: &str) -> &str {
    &name[..name.floor_char_boundary(255)]
}

/// A 256-byte layer name field.
fn layer_name_bytes(name: &str) -> Vec<u8> {
    let mut b = fit_layer_name(name).as_bytes().to_vec();
    b.resize(256, 0);
    b
}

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

/// The most 14-bit steps one move may be split into: 1024 steps of up to
/// 512 units is half a million input pixels, far more than a pointer moves
/// between two samples.
const MAX_SPLIT: f64 = 1024.0;

/// Encodes points (stroke coordinates, pressure 0..1) as Mischief stores
/// them, splitting moves too long for one 14-bit step. Points that aren't
/// finite, or that jump further than `MAX_SPLIT` steps, come from a bug
/// rather than a pointer and are left out.
pub fn encode_stroke(points: &[Sample]) -> Option<Stroke> {
    let mut points = points.iter().filter(|p| p.x.is_finite() && p.y.is_finite());
    let first = *points.next()?;
    let start = ShapePoint { x: first.x, y: first.y, pressure: first.pressure.clamp(0.0, 1.0) };
    let mut steps = Vec::new();
    // Track the position the decoder will reconstruct, so rounding errors
    // don't accumulate.
    let (mut qx, mut qy) = (start.x as f64, start.y as f64);
    const MAX: f64 = 0x3fff as f64;
    for p in points {
        let pressure = (p.pressure.clamp(0.0, 1.0) * 1023.0).round() as u16;
        let (dx, dy) = ((p.x as f64 - qx) * 32.0, (p.y as f64 - qy) * 32.0);
        if dx.abs().max(dy.abs()) / MAX > MAX_SPLIT {
            continue;
        }
        loop {
            let (dx, dy) = ((p.x as f64 - qx) * 32.0, (p.y as f64 - qy) * 32.0);
            let k = (dx.abs().max(dy.abs()) / MAX).ceil().max(1.0);
            let (sx, sy) = ((dx / k).round(), (dy / k).round());
            steps.push(StrokeStep::new(sx as i16, sy as i16, pressure));
            qx += sx / 32.0;
            qy += sy / 32.0;
            if k <= 1.0 {
                break;
            }
        }
    }
    Some(Stroke { start, steps })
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
        let replayer = Replayer::new(d);
        let mut editor = Editor {
            art,
            scene: GpuScene::default(),
            revision: 0,
            tool,
            smoothing: 4,
            active_layer,
            live: None,
            live_scene: GpuScene::default(),
            live_revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            written: HashMap::new(),
            replayer,
            sketch: HashMap::new(),
            px_per_unit: 1.0,
            sync_keep: [0; 5],
            clipboard: None,
            moving: None,
            placing: None,
            images_revision: 0,
        };
        editor.rebuild();
        editor.scene.warnings.extend(repairs);
        editor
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
        &self.scene
    }
    pub fn revision(&self) -> u64 {
        self.revision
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
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // ---- Layers -------------------------------------------------------------

    pub fn layers(&self) -> Vec<LayerInfo> {
        self.art
            .document
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| LayerInfo { index: i as u32, name: l.name.clone(), visible: l.visible, opacity: l.opacity })
            .collect()
    }
    /// Display order, bottom first.
    pub fn layer_order(&self) -> &[u32] {
        &self.art.document.layer_order
    }
    pub fn active_layer(&self) -> u32 {
        self.active_layer
    }
    pub fn set_active_layer(&mut self, layer: u32) {
        if (layer as usize) < self.art.document.layers.len() {
            self.active_layer = layer;
        }
    }

    fn step_here(&self) -> Step {
        let d = &self.art.document;
        Step {
            actions: d.actions.len(),
            layers: d.layers.len(),
            order: d.layer_order.clone(),
            active_layer: self.active_layer,
            scene: self.scene.lens(),
            warnings: self.scene.warnings.len(),
            replayer: self.replayer.clone(),
            written: self.written.clone(),
            sketches: d.sketch_layers.len(),
            images: d.images.len(),
            props: LayerProps::default(),
        }
    }

    fn layer_transforms(&self) -> Vec<(Matrix, f32)> {
        self.art.document.layers.iter().map(|l| (l.matrix, l.zoom)).collect()
    }

    /// Sets the layer properties in `props`; returns what they replaced.
    fn swap_layer_props(&mut self, props: LayerProps) -> LayerProps {
        let layers = &mut self.art.document.layers;
        let transforms = props.transforms.map(|saved| {
            layers
                .iter_mut()
                .zip(saved)
                .map(|(l, (matrix, zoom))| {
                    let old = (l.matrix, l.zoom);
                    (l.matrix, l.zoom) = (matrix, zoom);
                    old
                })
                .collect()
        });
        let opacity = props
            .opacity
            .and_then(|(layer, opacity)| layers.get_mut(layer as usize).map(|l| (layer, std::mem::replace(&mut l.opacity, opacity))));
        LayerProps { transforms, opacity }
    }

    /// Like `checkpoint`, also saving every layer's matrix and zoom.
    fn checkpoint_with_transforms(&mut self) {
        let mut step = self.step_here();
        step.props.transforms = Some(self.layer_transforms());
        self.undo.push(step);
        self.redo.clear();
    }

    fn checkpoint(&mut self) {
        let step = self.step_here();
        self.undo.push(step);
        self.redo.clear();
    }

    /// How much of the scene is unchanged since the last call (ops, then
    /// marker, chisel, pencil and fill vertex floats). Everything after
    /// that is new or replaced.
    pub fn take_sync(&mut self) -> SceneLens {
        std::mem::replace(&mut self.sync_keep, self.scene.lens())
    }

    /// Replays actions `from..` and appends their geometry to the scene.
    fn extend_scene(&mut self, from: usize) {
        let d = &self.art.document;
        let mut out = Replay::default();
        for (i, action) in d.actions.iter().enumerate().skip(from) {
            self.replayer.step(i, action, &mut out);
            note_written(&mut self.written, action);
        }
        for op in &out.ops {
            gpu::add_op(&mut self.scene, op, &self.sketch, self.px_per_unit);
        }
        self.scene.warnings.extend(out.warnings);
        self.revision += 1;
    }

    fn sync_layers(&mut self) {
        let d = &self.art.document;
        self.scene.layers = d
            .layers
            .iter()
            .map(|l| gpu::GpuLayer { visible: l.visible, opacity: l.opacity, matrix: Affine::from_matrix(&l.matrix) })
            .collect();
        self.scene.order = d.layer_order.clone();
    }

    /// Adds a layer above the active one, like Mischief: a new layer entry
    /// and an add-layer action. Returns its index.
    pub fn add_layer(&mut self) -> u32 {
        self.checkpoint();
        let index = self.push_layer();
        self.sync_layers();
        self.extend_scene(self.art.document.actions.len() - 1);
        index
    }

    /// `add_layer` without the undo step or scene update.
    fn push_layer(&mut self) -> u32 {
        let d = &mut self.art.document;
        let index = d.layers.len() as u32;
        let name = format!("Layer {}", index + 1);
        d.layers.push(Layer {
            visible: true,
            opacity: 1.0,
            name_bytes: layer_name_bytes(&name),
            name,
            unknown_count: LAYER_UNKNOWN_COUNT,
            matrix: IDENTITY,
            zoom: 1.0,
        });
        let at = d.layer_order.iter().position(|&l| l == self.active_layer).map_or(d.layer_order.len(), |p| p + 1);
        d.layer_order.insert(at, index);
        d.actions.push(Action { layer: index, kind: ActionKind::AddLayer(index) });
        self.active_layer = index;
        index
    }

    /// Visibility and opacity are stored with the layer, not as actions.
    pub fn set_layer_visible(&mut self, layer: u32, visible: bool) {
        if let Some(l) = self.art.document.layers.get_mut(layer as usize) {
            l.visible = visible;
            if let Some(g) = self.scene.layers.get_mut(layer as usize) {
                g.visible = visible;
            }
            self.revision += 1;
        }
    }
    pub fn set_layer_opacity(&mut self, layer: u32, opacity: f32) {
        if let Some(l) = self.art.document.layers.get_mut(layer as usize) {
            l.opacity = opacity.clamp(0.0, 1.0);
            if let Some(g) = self.scene.layers.get_mut(layer as usize) {
                g.opacity = l.opacity;
            }
            self.revision += 1;
        }
    }
    pub fn set_layer_name(&mut self, layer: u32, name: &str) {
        if let Some(l) = self.art.document.layers.get_mut(layer as usize) {
            // At most 100 characters (as in Mischief) that fit the field;
            // a NUL would end the name when read back.
            let name: String = name.chars().filter(|&c| c != '\0').take(100).collect();
            l.name = fit_layer_name(&name).to_string();
            l.name_bytes = layer_name_bytes(&l.name);
        }
    }
    /// Moves a layer one place up (towards the top) or down the stack, as
    /// an undoable step (as in Mischief).
    pub fn move_layer(&mut self, layer: u32, up: bool) -> bool {
        let order = &self.art.document.layer_order;
        let Some(p) = order.iter().position(|&l| l == layer) else { return false };
        let q = if up { p + 1 } else { p.wrapping_sub(1) };
        if q >= order.len() {
            return false;
        }
        self.checkpoint();
        let order = &mut self.art.document.layer_order;
        order.swap(p, q);
        self.scene.order = order.clone();
        self.revision += 1;
        true
    }

    /// Deletes the active layer, like Mischief: it leaves the display order
    /// (it stays in the file, as merged layers do, so undo can bring it
    /// back) and the layer below becomes active. The only layer is cleared
    /// instead. Mischief doesn't save deleted layers at all; Wascawy keeps
    /// them out of view, which Mischief opens the same way.
    pub fn delete_active_layer(&mut self) -> bool {
        let order = &self.art.document.layer_order;
        let Some(p) = order.iter().position(|&l| l == self.active_layer) else { return false };
        if order.len() == 1 {
            return self.clear_active_layer();
        }
        self.checkpoint();
        let order = &mut self.art.document.layer_order;
        order.remove(p);
        self.active_layer = order[p.saturating_sub(1)];
        self.sync_layers();
        self.revision += 1;
        true
    }

    /// Clears the active layer, like Mischief: everything on it so far is
    /// erased and its transform reset. Mischief records no action (saving
    /// drops the layer's earlier actions); Wascawy appends a cut covering
    /// the whole layer, which replays the same. Refused for hidden layers.
    pub fn clear_active_layer(&mut self) -> bool {
        let layer = self.active_layer;
        if !self.art.document.layers.get(layer as usize).is_some_and(|l| l.visible) {
            return false;
        }
        self.checkpoint_with_transforms();
        let from = self.art.document.actions.len();
        self.push_clear(layer);
        self.sync_layers();
        self.extend_scene(from);
        true
    }

    /// Clears every layer in the display order, hidden ones too, as one
    /// undo step, like Mischief's Edit ▸ Clear Canvas (`gfxClearAllLayers`
    /// records a clear for each layer). False if there are no layers.
    pub fn clear_canvas(&mut self) -> bool {
        if self.art.document.layer_order.is_empty() {
            return false;
        }
        self.checkpoint_with_transforms();
        let from = self.art.document.actions.len();
        for layer in self.art.document.layer_order.clone() {
            self.push_clear(layer);
        }
        self.sync_layers();
        self.extend_scene(from);
        true
    }

    /// Resets a layer's transform and appends a cut covering all of it.
    fn push_clear(&mut self, layer: u32) {
        let d = &mut self.art.document;
        let l = &mut d.layers[layer as usize];
        (l.matrix, l.zoom) = (IDENTITY, 1.0);
        const FAR: f32 = CLEAR_SIZE / 2.0;
        d.actions.push(Action { layer, kind: ActionKind::Cut { rect: [-FAR, -FAR, 2.0 * FAR, 2.0 * FAR] } });
    }

    /// Merges the active layer into the one below it, like Mischief: a
    /// merge action on the layer below (with both opacities and the upper
    /// layer's transform relative to it), the merged layer leaves the
    /// display order, and the layer below becomes active at full opacity.
    /// Refused for the bottom layer and hidden layers.
    pub fn merge_active_layer_down(&mut self) -> bool {
        let d = &self.art.document;
        let upper = self.active_layer;
        let Some(p) = d.layer_order.iter().position(|&l| l == upper) else { return false };
        if p == 0 || !d.layers.get(upper as usize).is_some_and(|l| l.visible) {
            return false;
        }
        let lower = d.layer_order[p - 1];
        let (u, l) = (&d.layers[upper as usize], &d.layers[lower as usize]);
        let (matrix, zoom) = if u.matrix == l.matrix {
            (IDENTITY, 1.0)
        } else {
            let rel = Affine::from_matrix(&l.matrix).inverse().then_after(&Affine::from_matrix(&u.matrix));
            (to_matrix(&rel), rel.scale() as f32)
        };
        let kind = ActionKind::MergeLayer { from_layer: upper, opacity_src: u.opacity, opacity_dst: l.opacity, matrix, zoom };
        let lower_opacity = l.opacity;
        self.checkpoint();
        if let Some(step) = self.undo.last_mut() {
            step.props.opacity = Some((lower, lower_opacity));
        }
        let d = &mut self.art.document;
        d.actions.push(Action { layer: lower, kind });
        d.layer_order.remove(p);
        d.layers[lower as usize].opacity = 1.0;
        self.active_layer = lower;
        self.sync_layers();
        self.extend_scene(self.art.document.actions.len() - 1);
        true
    }

    /// Transforms the active layer by `xf`, given in output pixels for the
    /// view `canvas_to_output` (so it moves, turns or scales the layer as
    /// seen on screen), like Mischief's layer tools: the new layer matrix
    /// is view⁻¹ · xf · view · old, and an action `0x0d` records the old
    /// matrix and zoom (Mischief's undo history; the header holds the
    /// result). `zoom_scale` multiplies the layer's zoom (Mischief does so
    /// for its uniform scale tool only). Refused for hidden layers.
    pub fn transform_active_layer(&mut self, canvas_to_output: &Affine, xf: &Affine, zoom_scale: f32) -> bool {
        let layer = self.active_layer;
        let Some(l) = self.art.document.layers.get(layer as usize) else { return false };
        if !l.visible {
            return false;
        }
        let old = Affine::from_matrix(&l.matrix);
        let new = canvas_to_output.inverse().then_after(xf).then_after(canvas_to_output).then_after(&old);
        let kind = ActionKind::LayerTransform { matrix: l.matrix, zoom: l.zoom };
        self.checkpoint_with_transforms();
        let d = &mut self.art.document;
        d.actions.push(Action { layer, kind });
        let l = &mut d.layers[layer as usize];
        l.matrix = to_matrix(&new);
        l.zoom *= zoom_scale;
        self.sync_layers();
        self.extend_scene(self.art.document.actions.len() - 1);
        true
    }

    // ---- Selections ---------------------------------------------------------
    //
    // Mischief's rectangle selection (docs/re-notes.md, "Selections"): the
    // selection is a rectangle in output pixels. Copying keeps the active
    // layer's drawings that touch it in a sketch layer, outside the
    // document; pasting adds that sketch layer to the document and a paste
    // action that draws it clipped to the selection. Cutting also clears
    // the selection; moving a selection is a cut and a paste in place whose
    // placement then follows the pointer.

    /// Copies what the active layer has inside `rect` (`[x, y, w, h]`,
    /// output pixels, y up, for the view `canvas_to_output`). False if the
    /// layer is hidden or nothing on it touches the selection.
    pub fn copy_selection(&mut self, canvas_to_output: &Affine, rect: [f32; 4]) -> bool {
        match self.selection_contents(canvas_to_output, rect) {
            Some(clip) => {
                self.clipboard = Some(clip);
                true
            }
            None => false,
        }
    }

    /// Mischief's Save Selection As (`_gfxSaveCanvasRegion`): a new
    /// document with the same paper and layers (names, visibility,
    /// opacity, order), each holding what that layer has inside `rect`,
    /// pasted in place. Hidden layers keep their content too (Mischief's
    /// copy skips them). Pins aren't kept, as in Mischief. None if no layer
    /// has anything in the selection.
    pub fn selection_document(&self, canvas_to_output: &Affine, rect: [f32; 4]) -> Option<Editor> {
        let src = &self.art.document;
        let clips: Vec<(u32, Option<Clipboard>)> = src
            .layer_order
            .iter()
            .map(|&l| {
                // The new document has none of this one's sketch layers.
                let clip = self.layer_selection(l, canvas_to_output, rect).map(|c| Clipboard { sketch_layer: None, ..c });
                (l, clip)
            })
            .collect();
        if clips.iter().all(|(_, c)| c.is_none()) {
            return None;
        }
        let mut doc = empty_document();
        doc.pins.clear();
        let d = &mut doc.document;
        d.paper_texture = src.paper_texture;
        d.background_color = src.background_color;
        d.paper_strength = src.paper_strength;
        // Pasted images refer to the document's images by index.
        d.images = src.images.clone();
        let mut out = Editor::from_art(doc);
        // This document's sketch layers that the selection pastes from, by
        // their index in the new one.
        let mut copied = HashMap::new();
        for (i, (layer, mut clip)) in clips.into_iter().enumerate() {
            if i > 0 {
                out.push_layer();
            }
            let index = out.active_layer as usize;
            let from = &src.layers[layer as usize];
            let to = &mut out.art.document.layers[index];
            to.name = from.name.clone();
            to.name_bytes = from.name_bytes.clone();
            to.visible = from.visible;
            to.opacity = from.opacity;
            if let Some(c) = &mut clip {
                self.copy_sketches(&mut out, &mut c.actions, &mut copied);
                out.clipboard = clip;
                out.push_paste(canvas_to_output, &Affine::IDENTITY);
            }
        }
        out.clipboard = None;
        out.rebuild();
        Some(out)
    }

    /// Copies the sketch layers that `actions` paste from (and those they
    /// paste from) into `out`, out of its display order, and points the
    /// pastes at the copies. `copied` maps this document's sketch layers to
    /// their copies.
    fn copy_sketches(&self, out: &mut Editor, actions: &mut [ActionKind], copied: &mut HashMap<u32, u32>) {
        for a in actions {
            if let ActionKind::Paste { from_layer, .. } = a {
                *from_layer = self.copy_sketch(out, *from_layer, copied);
            }
        }
    }

    fn copy_sketch(&self, out: &mut Editor, layer: u32, copied: &mut HashMap<u32, u32>) -> u32 {
        if let Some(&index) = copied.get(&layer) {
            return index;
        }
        let src = &self.art.document;
        let (Some(sketch), Some(entry)) = (src.sketch_layers.iter().find(|s| s.layer == layer), src.layers.get(layer as usize)) else {
            return u32::MAX; // pastes nothing here either
        };
        let d = &mut out.art.document;
        let index = d.layers.len() as u32;
        d.layers.push(entry.clone());
        copied.insert(layer, index); // before its own pastes, in case it pastes itself
        let mut actions = sketch.actions.clone();
        self.copy_sketches(out, &mut actions, copied);
        out.art.document.sketch_layers.push(SketchLayer { layer: index, actions });
        index
    }

    /// Copies, then clears the selection on the active layer (one undo
    /// step), like Mischief's cut.
    pub fn cut_selection(&mut self, canvas_to_output: &Affine, rect: [f32; 4]) -> bool {
        if !self.copy_selection(canvas_to_output, rect) {
            return false;
        }
        self.checkpoint();
        let from = self.art.document.actions.len();
        self.push_cut(canvas_to_output, rect);
        self.extend_scene(from);
        true
    }

    /// The copied selection's size in output pixels, if there is one.
    pub fn clipboard_size(&self) -> Option<(f32, f32)> {
        self.clipboard.as_ref().map(|c| (c.selection[2], c.selection[3]))
    }

    /// Pastes onto a new layer above the active one, the copied selection's
    /// corner at `at` (output pixels), like Mischief's paste (which centres
    /// it in the window). One undo step.
    pub fn paste(&mut self, canvas_to_output: &Affine, at: (f32, f32)) -> bool {
        let Some(clip) = &self.clipboard else { return false };
        let place = Affine { tx: (at.0 - clip.selection[0]) as f64, ty: (at.1 - clip.selection[1]) as f64, ..Affine::IDENTITY };
        self.checkpoint();
        let from = self.art.document.actions.len();
        self.push_layer();
        self.sync_layers();
        self.push_paste(canvas_to_output, &place);
        self.extend_scene(from);
        true
    }

    /// Starts moving the selection on the active layer: cuts it and pastes
    /// it back in place (one undo step), so `set_selection_transform` can
    /// move it. False if the layer is hidden or nothing is selected.
    pub fn begin_selection_transform(&mut self, canvas_to_output: &Affine, rect: [f32; 4]) -> bool {
        let Some(clip) = self.selection_contents(canvas_to_output, rect) else { return false };
        self.clipboard = Some(clip);
        self.checkpoint();
        let from = self.art.document.actions.len();
        self.push_cut(canvas_to_output, rect);
        self.extend_scene(from);
        let action = self.art.document.actions.len();
        let scene = self.scene.lens();
        let from = self.art.document.actions.len();
        self.push_paste(canvas_to_output, &Affine::IDENTITY);
        let action = (action..self.art.document.actions.len())
            .find(|&i| matches!(self.art.document.actions[i].kind, ActionKind::Paste { .. }))
            .expect("pasted");
        self.extend_scene(from);
        let base = self.clipboard.as_ref().map_or(Affine::IDENTITY, |c| c.base);
        self.moving = Some(Moving { action, scene, moved: false, base });
        true
    }

    /// Moves the selection being transformed: `xf` (output pixels) maps
    /// where it was to where it goes; `zoom` scales its pens' zoom.
    pub fn set_selection_transform(&mut self, xf: &Affine, zoom: f32) {
        let Some(m) = &mut self.moving else { return };
        m.moved = *xf != Affine::IDENTITY;
        let (action, lens) = (m.action, m.scene);
        let place = xf.then_after(&m.base);
        if let ActionKind::Paste { matrix2, zoom2, .. } = &mut self.art.document.actions[action].kind {
            (*matrix2, *zoom2) = (to_matrix(&place), zoom * m.base.scale() as f32);
        }
        self.scene.truncate(lens);
        for (keep, len) in self.sync_keep.iter_mut().zip(lens) {
            *keep = (*keep).min(len);
        }
        self.extend_scene(action);
    }

    /// Ends a selection transform. If the selection didn't move, the cut
    /// and paste are dropped (as Mischief does). True if it moved.
    pub fn end_selection_transform(&mut self) -> bool {
        let Some(m) = self.moving.take() else { return false };
        if !m.moved {
            self.undo();
            self.redo.pop();
        }
        m.moved
    }

    /// Whether a selection is being moved.
    pub fn moving_selection(&self) -> bool {
        self.moving.is_some()
    }

    /// The sketch layer's log for what the active layer has inside `rect`:
    /// its drawings since it was last cleared that touch the selection,
    /// each after the pen state it was drawn with, and its cuts and pastes.
    fn selection_contents(&self, canvas_to_output: &Affine, rect: [f32; 4]) -> Option<Clipboard> {
        self.art.document.layers.get(self.active_layer as usize).filter(|l| l.visible)?;
        self.layer_selection(self.active_layer, canvas_to_output, rect)
    }

    /// What `layer` (visible or not) has inside `rect`; see
    /// [`Self::selection_contents`].
    ///
    /// Drawings that a later cut erases entirely are left out. If what's
    /// left is a single earlier paste, the selection reuses that paste's
    /// sketch layer instead of nesting it in a new one, so moving the same
    /// thing again and again stays one paste deep.
    fn layer_selection(&self, layer: u32, canvas_to_output: &Affine, rect: [f32; 4]) -> Option<Clipboard> {
        let d = &self.art.document;
        let l = d.layers.get(layer as usize)?;
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return None;
        }
        // Layer → output pixels, the selection's space.
        let to_window = canvas_to_output.then_after(&Affine::from_matrix(&l.matrix));
        let from_window = to_window.try_inverse()?;
        let sel = rect_bounds(&rect);

        /// A kept action and the pen state it was drawn with; `region` is
        /// `None` for cuts.
        struct Kept {
            state: [ActionKind; 4],
            kind: ActionKind,
            op: Option<Op>,
            region: Option<Region>,
        }
        let mut kept: Vec<Kept> = Vec::new();
        let mut bounds = HashMap::new();
        let mut replayer = Replayer::new(d);
        for (i, a) in d.actions.iter().enumerate() {
            let mut out = Replay::default();
            let state = replayer.state_actions();
            replayer.step(i, a, &mut out);
            if a.layer != layer {
                continue;
            }
            let op = out.ops.into_iter().next();
            match (&a.kind, &op) {
                (ActionKind::Cut { rect: r }, _) if r[2] >= CLEAR_SIZE => kept.clear(), // cleared: nothing before counts
                (_, Some(Op::Cut { rect: r, to_layer, .. })) => {
                    if let Some(to_cut) = to_layer.try_inverse() {
                        let cut = rect_bounds(r);
                        kept.retain(|k| !k.region.as_ref().is_some_and(|region| covers(cut, region_in(region, &to_cut, INK_PAD))));
                    }
                    // A cut only matters after a drawing.
                    if kept.iter().any(|k| k.region.is_some()) {
                        kept.push(Kept { state, kind: a.kind.clone(), op: None, region: None });
                    }
                }
                (_, Some(op)) => {
                    // Pasting clips to the selection, so only the part of a
                    // drawing inside it counts (and only it need be cut).
                    if let Some(mut region) = self.op_region(op, &mut bounds)
                        && ({
                            region.push(Part::Box { xf: from_window, bounds: sel, ink: false });
                            !is_empty(region_in(&region, &to_window, INK_PAD))
                        })
                    {
                        kept.push(Kept { state, kind: a.kind.clone(), op: Some(op.clone()), region: Some(region) });
                    }
                }
                _ => {}
            }
        }
        let mut drawings = kept.iter().filter(|k| k.region.is_some());
        let first = drawings.next()?;
        if drawings.next().is_none()
            && !reuse_disabled()
            && kept.last().is_some_and(|k| k.region.is_some())
            && let Some(Op::Paste { from, rect: clip, source, place, .. }) = &first.op
            && let Some(reused) = self.reuse_paste(*from, clip, source, place, &to_window, rect)
        {
            return Some(reused);
        }
        let mut actions: Vec<ActionKind> = Vec::new();
        let mut written: Option<&[ActionKind; 4]> = None;
        for k in &kept {
            if written != Some(&k.state) {
                actions.extend(k.state.iter().cloned());
                written = Some(&k.state);
            }
            actions.push(k.kind.clone());
        }
        Some(Clipboard {
            actions,
            matrix: l.matrix,
            zoom: l.zoom,
            selection: rect,
            rect,
            base: Affine::IDENTITY,
            view: *canvas_to_output,
            sketch_layer: None,
        })
    }

    /// A selection that is all of one earlier paste (of sketch layer
    /// `from`, clipped to `clip` placed by `place`), as a paste of the same
    /// sketch layer clipped to the selection too. None if the two clips
    /// can't be expressed as one rectangle (a turned paste the selection
    /// cuts across).
    fn reuse_paste(
        &self,
        from: u32,
        clip: &[f32; 4],
        source: &Affine,
        place: &Affine,
        to_window: &Affine,
        selection: [f32; 4],
    ) -> Option<Clipboard> {
        let d = &self.art.document;
        let sketch = d.sketch_layers.iter().find(|s| s.layer == from)?;
        let sketch_layer = d.layers.get(from as usize)?;
        // The earlier paste's frame → output pixels.
        let frame = to_window.then_after(place);
        let to_frame = frame.try_inverse()?;
        let (clip, sel) = (rect_bounds(clip), rect_bounds(&selection));
        let straight = frame.b.abs() + frame.c.abs() <= 1e-6 * (frame.a.abs() + frame.d.abs());
        let (rect, base, view) = if straight {
            // Both clips are rectangles in the paste's frame.
            (intersect(clip, map_bounds(&to_frame, sel)), frame, *source)
        } else if covers(sel, map_bounds(&frame, clip)) {
            (clip, frame, *source) // the selection holds the whole paste
        } else if covers(clip, map_bounds(&to_frame, sel)) {
            // The paste holds the whole selection: clip in output pixels.
            (sel, Affine::IDENTITY, frame.then_after(source))
        } else {
            return None;
        };
        if is_empty(rect) {
            return None;
        }
        Some(Clipboard {
            actions: sketch.actions.clone(),
            matrix: sketch_layer.matrix,
            zoom: sketch_layer.zoom,
            selection,
            rect: [rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]].map(|v| v as f32),
            base,
            view,
            sketch_layer: Some(from),
        })
    }

    /// Where a replayed drawing can leave ink, in its layer; `None` if the
    /// op isn't a drawing. `bounds` caches each sketch layer's bounds.
    fn op_region(&self, op: &Op, bounds: &mut HashMap<u32, Bounds>) -> Option<Region> {
        match op {
            Op::Draw(s) => Some(vec![ink_part(s)]),
            Op::Image { to_layer, .. } => Some(vec![Part::Box { xf: *to_layer, bounds: [0.0, 0.0, 1.0, 1.0], ink: true }]),
            Op::Paste { from, rect, source, place, .. } => {
                let Some(content) = self.sketch.get(from) else {
                    return Some(vec![Part::Box { xf: Affine::IDENTITY, bounds: NO_BOUNDS, ink: false }]);
                };
                let inner = self.sketch_bounds(*from, bounds);
                Some(vec![
                    Part::Box { xf: *place, bounds: rect_bounds(rect), ink: false },
                    Part::Box { xf: content.to_layer(source, place), bounds: inner, ink: true },
                ])
            }
            Op::Cut { .. } | Op::Merge { .. } => None,
        }
    }

    /// What a sketch layer's content can cover, in its own coordinates.
    fn sketch_bounds(&self, layer: u32, bounds: &mut HashMap<u32, Bounds>) -> Bounds {
        if let Some(&b) = bounds.get(&layer) {
            return b;
        }
        let Some(content) = self.sketch.get(&layer) else { return NO_BOUNDS };
        bounds.insert(layer, ALL_BOUNDS); // a sketch that pastes itself
        let b = content
            .ops
            .iter()
            .filter_map(|op| self.op_region(op, bounds))
            .fold(NO_BOUNDS, |b, region| union(b, region_in(&region, &Affine::IDENTITY, 0.0)));
        bounds.insert(layer, b);
        b
    }

    /// Appends the pen transform (if it changed) and a cut of `rect` on the
    /// active layer.
    fn push_cut(&mut self, canvas_to_output: &Affine, rect: [f32; 4]) {
        let layer = self.active_layer;
        let mut actions = self.transform_action(canvas_to_output);
        actions.push(Action { layer, kind: ActionKind::Cut { rect } });
        self.art.document.actions.extend(actions);
    }

    /// Appends the clipboard's sketch layer (the first time) and a paste of
    /// it on the active layer, placed by `place` (output pixels).
    fn push_paste(&mut self, canvas_to_output: &Affine, place: &Affine) {
        let Some(clip) = self.clipboard.clone() else { return };
        let from_layer = match clip.sketch_layer {
            Some(l) => l,
            None => {
                let d = &mut self.art.document;
                let index = d.layers.len() as u32;
                let name = "Sketch Layer".to_string();
                d.layers.push(Layer {
                    visible: true,
                    opacity: 1.0,
                    name_bytes: layer_name_bytes(&name),
                    name,
                    unknown_count: LAYER_UNKNOWN_COUNT,
                    matrix: clip.matrix,
                    zoom: clip.zoom,
                });
                let sk = SketchLayer { layer: index, actions: clip.actions.clone() };
                self.add_sketch_content(&sk);
                self.art.document.sketch_layers.push(sk);
                self.clipboard.as_mut().expect("clipboard").sketch_layer = Some(index);
                self.sync_layers();
                index
            }
        };
        let layer = self.active_layer;
        let mut actions = self.transform_action(canvas_to_output);
        actions.push(Action {
            layer,
            kind: ActionKind::Paste {
                from_layer,
                rect: clip.rect,
                matrix1: to_matrix(&clip.view),
                zoom1: clip.view.scale() as f32,
                matrix2: to_matrix(&place.then_after(&clip.base)),
                zoom2: place.then_after(&clip.base).scale() as f32,
            },
        });
        self.art.document.actions.extend(actions);
    }

    /// The pen transform for the view on the active layer, if the log
    /// doesn't already have it (Mischief writes only this before cuts and
    /// pastes). Like `pen_actions`, it compares with both the replay's
    /// (global) transform and what was written since the layer was added.
    fn transform_action(&self, canvas_to_output: &Affine) -> Vec<Action> {
        let to_layer = self.input_to_layer(canvas_to_output);
        let transform = (to_matrix(&to_layer), to_layer.scale() as f32);
        let layer = self.active_layer;
        if self.replayer.transform() == transform && self.written.get(&layer).is_some_and(|w| w.transform == Some(transform)) {
            return Vec::new();
        }
        vec![Action { layer, kind: ActionKind::PenTransform { matrix: transform.0, zoom: transform.1 } }]
    }

    /// Replays a sketch layer into `self.sketch`, which pastes draw from.
    fn add_sketch_content(&mut self, sk: &SketchLayer) {
        let d = &self.art.document;
        let matrix = d.layers.get(sk.layer as usize).map_or(Affine::IDENTITY, |l| Affine::from_matrix(&l.matrix));
        let (content, warnings) = replay_sketch(d, sk.layer, &sk.actions, matrix);
        self.scene.warnings.extend(warnings);
        self.sketch.insert(sk.layer, content);
    }

    // ---- Imported images ----------------------------------------------------
    //
    // Mischief's Import Image (`_appProcessImportImage`): the file is
    // embedded in the document and drawn on a new layer by action `0x07`,
    // centred in the window at its own size, or shrunk to fit 95% of the
    // window. Mischief then lets it be moved and scaled (its place-image
    // mode, 14), changing that action until it's done.

    /// Imports `data` (a PNG or JPEG file) onto a new layer above the
    /// active one, centred in a window of `window` output pixels, in the
    /// view `canvas_to_output` (one undo step). Returns where it was
    /// placed, `[cx, cy, w, h]` in output pixels; `place_image` moves it.
    pub fn import_image(&mut self, canvas_to_output: &Affine, data: Vec<u8>, window: (f32, f32)) -> Result<[f32; 4], ImportError> {
        if self.art.document.layer_order.len() >= MAX_LAYERS {
            return Err(ImportError::TooManyLayers);
        }
        let decoded = gpu::decode_image(&data).ok_or(ImportError::Unsupported)?;
        let kind = if data.starts_with(&[0x89, b'P', b'N', b'G']) { 5 } else { 0 };
        let src_size = [decoded.width, decoded.height];
        let (iw, ih) = (decoded.width as f32, decoded.height as f32);
        let (ww, wh) = window;
        let (mut w, mut h) = (iw, ih);
        if iw > ww * 0.95 || ih > wh * 0.95 {
            // Mischief's fit (truncated to whole pixels).
            let k = if ih / wh <= iw / ww { ww * 0.95 / iw } else { wh * 0.95 / ih };
            (w, h) = ((iw * k).trunc().max(1.0), (ih * k).trunc().max(1.0));
        }
        let (cx, cy) = (ww * 0.5, wh * 0.5);

        self.finish_placing();
        self.checkpoint();
        let from = self.art.document.actions.len();
        self.push_layer();
        self.sync_layers();
        let image_id = self.art.document.images.len() as u32;
        self.art.document.images.push(art_format::Image { kind, data });
        self.scene.images.push(Some(decoded));
        self.images_revision += 1;
        // Pen state as for a stroke (the new layer has none yet).
        let actions = self.pen_actions(&self.input_to_layer(canvas_to_output));
        self.art.document.actions.extend(actions);
        self.extend_scene(from);
        // The scene before the image, to redraw it as it moves.
        let scene = self.scene.lens();
        let action = self.art.document.actions.len();
        let kind = ActionKind::DrawImage { dst_center: [cx, cy], dst_size: [w, h], unknown: 0, src_size, image_id };
        self.art.document.actions.push(Action { layer: self.active_layer, kind });
        self.extend_scene(action);
        self.placing = Some(Moving { action, scene, moved: false, base: Affine::IDENTITY });
        Ok([cx, cy, w, h])
    }

    /// Moves or scales the image being placed: centre and size in output
    /// pixels of the view it was imported in.
    pub fn place_image(&mut self, centre: (f32, f32), size: (f32, f32)) {
        let Some(m) = &mut self.placing else { return };
        m.moved = true;
        let (action, lens) = (m.action, m.scene);
        if let ActionKind::DrawImage { dst_center, dst_size, .. } = &mut self.art.document.actions[action].kind {
            *dst_center = [centre.0, centre.1];
            *dst_size = [size.0.max(1.0), size.1.max(1.0)];
        }
        self.scene.truncate(lens);
        for (keep, len) in self.sync_keep.iter_mut().zip(lens) {
            *keep = (*keep).min(len);
        }
        self.extend_scene(action);
    }

    /// Ends placing an image (it stays where it is).
    pub fn finish_placing(&mut self) {
        self.placing = None;
    }

    /// Whether an imported image is being placed.
    pub fn placing_image(&self) -> bool {
        self.placing.is_some()
    }

    /// Bumped whenever the document's embedded images change (the
    /// renderer uploads them again).
    pub fn images_revision(&self) -> u64 {
        self.images_revision
    }

    // ---- Pins ---------------------------------------------------------------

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

    /// Builds the scene, replay state and the record of pen state written
    /// to the log from scratch (when a document is opened).
    fn rebuild(&mut self) {
        let d = &self.art.document;
        let r = replay(d);
        self.px_per_unit = Affine::from_matrix(&d.view_matrix).scale();
        self.scene = gpu::build(d, &r, self.px_per_unit);
        self.sketch = r.sketch;
        self.replayer = Replayer::new(d);
        let mut scratch = Replay::default();
        for (i, a) in d.actions.iter().enumerate() {
            self.replayer.step(i, a, &mut scratch);
            scratch.ops.clear();
        }
        self.revision += 1;
        self.sync_keep = [0; 5];
        self.written.clear();
        for a in &d.actions {
            note_written(&mut self.written, a);
        }
    }

    /// Starts a stroke. `canvas_to_output` is the current view (canvas →
    /// output pixels, y up); samples are in output pixels.
    pub fn begin_stroke(&mut self, canvas_to_output: &Affine, sample: Sample) {
        let layer = self.art.document.layers.get(self.active_layer as usize);
        let layer_to_output = match layer {
            Some(l) => canvas_to_output.then_after(&Affine::from_matrix(&l.matrix)),
            None => *canvas_to_output,
        };
        self.live = Some(LiveStroke { raw: vec![sample], input_to_layer: layer_to_output.inverse() });
        self.update_live();
    }

    pub fn add_sample(&mut self, sample: Sample) {
        if let Some(live) = &mut self.live {
            live.raw.push(sample);
            self.update_live();
        }
    }

    /// The pen for a stroke drawn through `input_to_layer`.
    fn stroke_pen(&self, input_to_layer: &Affine) -> Pen {
        let mut settings = self.tool.settings;
        settings.size *= input_to_layer.scale() as f32;
        Pen { kind: self.tool.kind, color: self.tool.color, settings, eraser: self.tool.eraser }
    }

    fn smoothed(&self, raw: &[Sample]) -> Vec<Sample> {
        process_scaled(raw, self.smoothing, FitScale::new(1.0))
    }

    fn update_live(&mut self) {
        let Some(live) = &self.live else { return };
        let points =
            self.smoothed(&live.raw).iter().map(|s| live.input_to_layer.apply((s.x as f64, s.y as f64, s.pressure as f64))).collect();
        let stroke = StrokeOp {
            action: self.art.document.actions.len(),
            layer: self.active_layer,
            pen: self.stroke_pen(&live.input_to_layer),
            points,
            freehand: true,
        };
        let mut scene = GpuScene::default();
        gpu::add_stroke(&mut scene, &stroke, Affine::IDENTITY, None, 1.0);
        self.live_scene = scene;
        self.live_revision += 1;
    }

    /// Finishes the stroke and appends it to the document.
    pub fn end_stroke(&mut self) {
        let Some(live) = self.live.take() else { return };
        self.live_scene = GpuScene::default();
        self.live_revision += 1;
        let Some(stroke) = encode_stroke(&self.smoothed(&live.raw)) else { return };

        self.checkpoint();
        let mut actions = self.pen_actions(&live.input_to_layer);
        actions.push(Action { layer: self.active_layer, kind: ActionKind::Stroke(stroke) });
        self.art.document.actions.extend(actions);
        let from = self.undo.last().map_or(0, |s| s.actions);
        self.extend_scene(from);
    }

    /// The pen-state actions a drawing through `input_to_layer` on the
    /// active layer needs first (transform, settings, colour, eraser):
    /// those that differ from the pen the log replays with, which is one
    /// for all layers (as in Mischief), and those the log hasn't set since
    /// the layer was added (Mischief writes the whole pen state again for a
    /// new layer).
    fn pen_actions(&self, input_to_layer: &Affine) -> Vec<Action> {
        let layer = self.active_layer;
        let transform = (to_matrix(input_to_layer), input_to_layer.scale() as f32);
        let settings = (self.tool.kind, self.tool.settings);
        let (color, eraser) = (self.tool.color, self.tool.eraser);
        let written = self.written.get(&layer).cloned().unwrap_or_default();
        let pen = self.replayer.pen();
        let mut out = Vec::new();
        let mut push = |kind| out.push(Action { layer, kind });
        if written.transform != Some(transform) || self.replayer.transform() != transform {
            push(ActionKind::PenTransform { matrix: transform.0, zoom: transform.1 });
        }
        if written.settings != Some(settings) || (pen.kind, pen.settings) != settings {
            push(ActionKind::PenSettings { kind: settings.0, settings: settings.1 });
        }
        if written.color != Some(color) || pen.color != color {
            push(ActionKind::PenColor(color));
        }
        if written.eraser != Some(eraser) || pen.eraser != eraser {
            push(ActionKind::PenEraser(eraser));
        }
        out
    }

    /// Input (output pixels, y up) → active layer, for the view.
    fn input_to_layer(&self, canvas_to_output: &Affine) -> Affine {
        self.input_to_layer_of(self.active_layer, canvas_to_output)
    }

    fn input_to_layer_of(&self, layer: u32, canvas_to_output: &Affine) -> Affine {
        let layer = self.art.document.layers.get(layer as usize);
        let layer_to_output = match layer {
            Some(l) => canvas_to_output.then_after(&Affine::from_matrix(&l.matrix)),
            None => *canvas_to_output,
        };
        layer_to_output.inverse()
    }

    /// The shape's actions: pen state, then the shape (in input pixels,
    /// mapped by the pen transform, as Mischief records shapes).
    fn shape_actions(&self, canvas_to_output: &Affine, shape: &Shape) -> Vec<Action> {
        let mut actions = self.pen_actions(&self.input_to_layer(canvas_to_output));
        actions.push(Action { layer: self.active_layer, kind: shape.action() });
        actions
    }

    /// Shows `shape` as the in-progress drawing (None clears it).
    pub fn set_live_shape(&mut self, canvas_to_output: &Affine, shape: Option<&Shape>) {
        let mut scene = GpuScene::default();
        if let Some(shape) = shape {
            let mut replayer = self.replayer.clone();
            let mut out = Replay::default();
            let base = self.art.document.actions.len();
            for (i, a) in self.shape_actions(canvas_to_output, shape).iter().enumerate() {
                replayer.step(base + i, a, &mut out);
            }
            for op in &out.ops {
                gpu::add_op(&mut scene, op, &self.sketch, self.px_per_unit);
            }
        }
        self.live_scene = scene;
        self.live_revision += 1;
    }

    /// Adds `shape` to the document (one undo step) and clears the live one.
    pub fn add_shape(&mut self, canvas_to_output: &Affine, shape: &Shape) {
        self.set_live_shape(canvas_to_output, None);
        let actions = self.shape_actions(canvas_to_output, shape);
        self.checkpoint();
        let from = self.art.document.actions.len();
        self.art.document.actions.extend(actions);
        self.extend_scene(from);
    }

    pub fn cancel_stroke(&mut self) {
        self.live = None;
        self.live_scene = GpuScene::default();
        self.live_revision += 1;
    }

    /// Undoes the last stroke or new layer from this session.
    pub fn undo(&mut self) -> bool {
        let Some(mut step) = self.undo.pop() else { return false };
        let props_after = self.swap_layer_props(std::mem::take(&mut step.props));
        self.moving = None;
        self.placing = None;
        let d = &mut self.art.document;
        let images = d.images.split_off(step.images.min(d.images.len()));
        let gpu_images = self.scene.images.split_off(step.images.min(self.scene.images.len()));
        if !images.is_empty() {
            self.images_revision += 1;
        }
        let sketches = d.sketch_layers.split_off(step.sketches.min(d.sketch_layers.len()));
        for sk in &sketches {
            self.sketch.remove(&sk.layer);
        }
        if let Some(c) = &mut self.clipboard
            && c.sketch_layer.is_some_and(|l| l as usize >= step.layers)
        {
            c.sketch_layer = None; // its layer is gone
        }
        self.redo.push(Redo {
            actions: d.actions.split_off(step.actions.min(d.actions.len())),
            layers: d.layers.split_off(step.layers.min(d.layers.len())),
            sketches,
            images,
            gpu_images,
            order: std::mem::replace(&mut d.layer_order, step.order),
            active_layer: self.active_layer,
            props: props_after,
        });
        self.active_layer = step.active_layer;
        self.replayer = step.replayer;
        self.written = step.written;
        self.scene.truncate(step.scene);
        self.scene.warnings.truncate(step.warnings);
        for (keep, len) in self.sync_keep.iter_mut().zip(step.scene) {
            *keep = (*keep).min(len);
        }
        self.sync_layers();
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(r) = self.redo.pop() else { return false };
        let mut step = self.step_here();
        let from = step.actions;
        let d = &mut self.art.document;
        d.layer_order = r.order;
        d.actions.extend(r.actions);
        d.layers.extend(r.layers);
        if !r.images.is_empty() {
            d.images.extend(r.images);
            self.scene.images.extend(r.gpu_images);
            self.images_revision += 1;
        }
        for sk in r.sketches {
            self.add_sketch_content(&sk);
            if let Some(c) = &mut self.clipboard
                && c.sketch_layer.is_none()
                && c.actions == sk.actions
            {
                c.sketch_layer = Some(sk.layer); // the clipboard's, back again
            }
            self.art.document.sketch_layers.push(sk);
        }
        step.props = self.swap_layer_props(r.props);
        self.undo.push(step);
        self.active_layer = r.active_layer;
        self.sync_layers();
        self.extend_scene(from);
        true
    }
}

/// The width of the cut that clears a whole layer (see
/// `Editor::clear_active_layer`).
const CLEAR_SIZE: f32 = 2.0e7;

#[cfg(test)]
thread_local! {
    /// Tests turn paste reuse off to compare with plain nesting.
    static NO_REUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn reuse_disabled() -> bool {
    NO_REUSE.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn reuse_disabled() -> bool {
    false
}

/// A box, `[x0, y0, x1, y1]`; empty when `x0 > x1` or `y0 > y1`.
type Bounds = [f64; 4];

const NO_BOUNDS: Bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
const ALL_BOUNDS: Bounds = [f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY];

/// Where a drawing can leave ink: inside every part.
type Region = Vec<Part>;

/// Part of a [`Region`], in the layer.
#[derive(Debug, Clone)]
enum Part {
    /// A box mapped into the layer by an affine. `ink` boxes bound ink
    /// (which anti-aliasing reaches a little past); the others are clip
    /// edges, which are exact.
    Box { xf: Affine, bounds: Bounds, ink: bool },
    /// Within `radius` of a stroke's points.
    Ink { points: Vec<(f64, f64)>, radius: f64 },
}

/// How far past its bounds, in output pixels, ink is assumed to reach.
const INK_PAD: f64 = 2.0;

/// Slack, in output pixels, when checking that a cut covers a drawing.
const COVER_SLACK: f64 = 0.01;

fn is_empty(b: Bounds) -> bool {
    !(b[0] <= b[2] && b[1] <= b[3])
}

/// `[x, y, w, h]` as a box.
fn rect_bounds(r: &[f32; 4]) -> Bounds {
    let [x, y, w, h] = r.map(f64::from);
    [x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]
}

fn intersect(a: Bounds, b: Bounds) -> Bounds {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The box around `b` mapped by `xf`.
fn map_bounds(xf: &Affine, b: Bounds) -> Bounds {
    if is_empty(b) {
        return NO_BOUNDS;
    }
    if !b.iter().all(|v| v.is_finite()) {
        return ALL_BOUNDS;
    }
    [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].iter().fold(NO_BOUNDS, |acc, &(x, y)| {
        let (px, py, _) = xf.apply((x, y, 0.0));
        union(acc, [px, py, px, py])
    })
}

/// A box around `region` in the space `layer_to_space` maps the layer to,
/// with ink grown by `pad`.
fn region_in(region: &Region, layer_to_space: &Affine, pad: f64) -> Bounds {
    let grow = |b: Bounds, by: f64| if is_empty(b) { b } else { [b[0] - by, b[1] - by, b[2] + by, b[3] + by] };
    region.iter().fold(ALL_BOUNDS, |acc, part| {
        let b = match part {
            Part::Box { xf, bounds, ink } => {
                let b = map_bounds(&layer_to_space.then_after(xf), *bounds);
                if *ink { grow(b, pad) } else { b }
            }
            Part::Ink { points, radius } => {
                let m = layer_to_space;
                let b = points.iter().fold(NO_BOUNDS, |b, &(x, y)| {
                    let (px, py, _) = m.apply((x, y, 0.0));
                    union(b, [px, py, px, py])
                });
                // The most the map can stretch a radius (at least its
                // largest singular value).
                let stretch = (m.a * m.a + m.b * m.b + m.c * m.c + m.d * m.d).sqrt();
                grow(b, radius * stretch + pad)
            }
        };
        intersect(acc, b)
    })
}

/// Whether box `outer` holds all of `inner`.
fn covers(outer: Bounds, inner: Bounds) -> bool {
    let e = COVER_SLACK;
    is_empty(inner) || (inner[0] >= outer[0] - e && inner[1] >= outer[1] - e && inner[2] <= outer[2] + e && inner[3] <= outer[3] + e)
}

/// Where a stroke's ink can reach: its points and the widest the pen gets
/// (a chisel's nib reaches 3 radii along its 45° slant).
fn ink_part(s: &StrokeOp) -> Part {
    let pen = &s.pen;
    let widest = (1.0 - pen.settings.size_min as f64).max(1.0);
    let nib = if pen.kind == 2 { 1.0 + 3.0 * std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
    let radius = pen.settings.size.abs() as f64 * 0.5 * widest * nib;
    Part::Ink { points: s.points.iter().map(|&(x, y, _)| (x, y)).collect(), radius }
}

/// Records the pen state an action writes for its layer.
fn note_written(written: &mut HashMap<u32, Written>, a: &Action) {
    let w = written.entry(a.layer).or_default();
    match &a.kind {
        ActionKind::AddLayer(_) => *w = Written::default(),
        ActionKind::PenTransform { matrix, zoom } => w.transform = Some((*matrix, *zoom)),
        ActionKind::PenSettings { kind, settings } => w.settings = Some((*kind, *settings)),
        ActionKind::PenColor(c) => w.color = Some(*c),
        ActionKind::PenEraser(e) => w.eraser = Some(*e),
        _ => {}
    }
}

/// A sample stroke drawn with `tool` on `paper`, for brush buttons:
/// an S-curve across a `width` × `height` image with pressure rising then
/// falling, rendered by the CPU reference renderer. Rows are top first.
pub fn brush_preview(tool: Tool, width: usize, height: usize, paper: Rgb) -> Image {
    let mut e = Editor::new();
    e.art.document.background_color = paper;
    let mut tool = tool;
    // Fit the stroke in the image (a chisel's nib is about 3× its radius).
    let max = height as f32 * if tool.kind == 2 { 0.15 } else { 0.4 };
    tool.settings.size = tool.settings.size.min(max);
    e.set_tool(tool);
    let (w, h) = (width as f32, height as f32);
    let n = 48;
    let pts: Vec<Sample> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let x = w * (0.12 + 0.76 * t);
            let y = h * (0.5 + 0.22 * (t * std::f32::consts::TAU).sin());
            Sample { x, y, pressure: (t * std::f32::consts::PI).sin().max(0.05) }
        })
        .collect();
    e.begin_stroke(&Affine::IDENTITY, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
    let d = &e.art.document;
    let mut img = render(d, &replay(d), width, height, RenderOptions::default());
    // The renderer's rows are bottom first.
    for y in 0..height / 2 {
        for x in 0..width {
            let (a, b) = (img.get(x, y), img.get(x, height - 1 - y));
            *img.get_mut(x, y) = b;
            *img.get_mut(x, height - 1 - y) = a;
        }
    }
    img
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{RenderOptions, render};

    fn s(x: f32, y: f32, p: f32) -> Sample {
        Sample { x, y, pressure: p }
    }

    fn draw(editor: &mut Editor, view: &Affine, pts: &[Sample]) {
        editor.begin_stroke(view, pts[0]);
        for &p in &pts[1..] {
            editor.add_sample(p);
        }
        editor.end_stroke();
    }

    /// Darkness (0..1) of the output pixel containing output point (x, y).
    fn ink_at(editor: &mut Editor, view: &Affine, x: f64, y: f64) -> f32 {
        let bytes = editor.to_bytes(view);
        let doc = art_format::parse(&bytes).unwrap().document;
        let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
        1.0 - img.get(x as usize, 300 - 1 - y as usize).r
    }

    #[test]
    fn new_document_round_trips() {
        let mut e = Editor::new();
        let bytes = e.to_bytes(&Affine::IDENTITY);
        let art = art_format::parse(&bytes).unwrap();
        assert_eq!(art.document.layers.len(), 1);
        assert_eq!(art_format::write(&art), bytes);
    }

    #[test]
    fn strokes_land_where_drawn_at_any_view() {
        // Zoomed in 2× and panned: a stroke along output y = 150.
        let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: -100.0, ty: 20.0 };
        let mut e = Editor::new();
        let line: Vec<Sample> = (0..=60).map(|i| s(50.0 + i as f32 * 5.0, 150.0, 0.9)).collect();
        draw(&mut e, &view, &line);
        assert!(ink_at(&mut e, &view, 200.0, 150.0) > 0.9, "no ink on the stroke");
        assert!(ink_at(&mut e, &view, 200.0, 200.0) < 0.01, "ink away from the stroke");
        // Recorded like Mischief: a pen transform with zoom 1/2.
        let actions = &e.document().actions;
        assert!(actions.iter().any(|a| matches!(a.kind, ActionKind::PenTransform { zoom, .. } if (zoom - 0.5).abs() < 1e-6)));
    }

    #[test]
    fn pen_state_is_written_only_when_it_changes() {
        let mut e = Editor::new();
        let line = [s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)];
        draw(&mut e, &Affine::IDENTITY, &line);
        let after_first = e.document().actions.len();
        draw(&mut e, &Affine::IDENTITY, &line);
        assert_eq!(e.document().actions.len(), after_first + 1, "second stroke should only add the stroke");
        let mut tool = e.tool();
        tool.color = Rgb { r: 255, g: 0, b: 0 };
        e.set_tool(tool);
        draw(&mut e, &Affine::IDENTITY, &line);
        assert_eq!(e.document().actions.len(), after_first + 3, "colour change adds one action");
    }

    #[test]
    fn undo_removes_the_last_stroke() {
        let mut e = Editor::new();
        let before = e.document().actions.len();
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
        assert!(e.undo());
        assert_eq!(e.document().actions.len(), before);
        assert!(!e.undo());
    }

    #[test]
    fn redo_restores_strokes_and_layers() {
        let mut e = Editor::new();
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
        let layer = e.add_layer();
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 50.0, 1.0), s(100.0, 50.0, 1.0)]);
        let full = e.document().actions.len();
        assert!(e.undo() && e.undo());
        assert_eq!(e.document().layers.len(), 1);
        assert_eq!(e.active_layer(), 0);
        assert!(e.redo() && e.redo());
        assert_eq!(e.document().actions.len(), full);
        assert_eq!(e.active_layer(), layer);
        assert!(!e.redo());
    }

    #[test]
    fn new_layers_get_their_own_pen_state_and_save() {
        let mut e = Editor::new();
        let line = [s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)];
        draw(&mut e, &Affine::IDENTITY, &line);
        let layer = e.add_layer();
        let before = e.document().actions.len();
        draw(&mut e, &Affine::IDENTITY, &line);
        // Like Mischief: transform, settings, colour, eraser, then the stroke.
        assert_eq!(e.document().actions.len(), before + 5);
        assert!(e.document().actions[before..].iter().all(|a| a.layer == layer));
        let bytes = e.to_bytes(&Affine::IDENTITY);
        let doc = art_format::parse(&bytes).unwrap().document;
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(doc.layer_order, vec![0, 1]);
    }

    /// The scene built incrementally (strokes, layers, undo, redo) matches
    /// one built from scratch from the same document.
    #[test]
    fn incremental_scene_matches_a_rebuild() {
        let view = Affine { a: 1.5, b: 0.2, c: -0.2, d: 1.5, tx: 30.0, ty: -10.0 };
        let mut e = Editor::new();
        let line = |y: f32| -> Vec<Sample> { (0..40).map(|i| s(10.0 + i as f32 * 6.0, y + (i as f32 * 0.3).sin() * 20.0, 0.7)).collect() };
        draw(&mut e, &view, &line(50.0));
        let mut tool = e.tool();
        tool.kind = 2;
        e.set_tool(tool);
        draw(&mut e, &view, &line(120.0));
        e.add_layer();
        tool.kind = 1;
        e.set_tool(tool);
        draw(&mut e, &Affine::IDENTITY, &line(200.0));
        assert!(e.undo() && e.undo());
        assert!(e.redo());
        draw(&mut e, &view, &line(260.0));
        let d = e.document();
        let fresh = gpu::build(d, &replay(d), e.px_per_unit);
        let s = e.scene();
        assert_eq!(format!("{:?}", s.ops), format!("{:?}", fresh.ops));
        assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
        assert_eq!(format!("{:?}{:?}", s.layers, s.order), format!("{:?}{:?}", fresh.layers, fresh.order));
    }

    #[test]
    fn take_sync_reports_the_unchanged_prefix() {
        let mut e = Editor::new();
        assert_eq!(e.take_sync(), [0; 5]);
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
        let after_one = e.scene().lens();
        assert_eq!(e.take_sync(), [0; 5]);
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 50.0, 1.0), s(100.0, 50.0, 1.0)]);
        assert_eq!(e.take_sync(), after_one);
        // Undo then a new stroke: the undone part counts as changed.
        e.undo();
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 90.0, 1.0), s(100.0, 99.0, 1.0)]);
        assert_eq!(e.take_sync(), after_one);
    }

    #[test]
    fn preview_has_ink() {
        let img = brush_preview(Tool::default(), 120, 40, Rgb { r: 255, g: 255, b: 255 });
        let dark = (0..40).flat_map(|y| (0..120).map(move |x| (x, y))).filter(|&(x, y)| img.get(x, y).r < 0.5).count();
        assert!(dark > 100, "{dark}");
    }

    #[test]
    fn wild_points_are_left_out_of_strokes() {
        // Code review finding 7: a 10⁹ px jump wrote 2 million steps, and
        // an infinite coordinate never left the loop.
        let stroke =
            encode_stroke(&[s(0.0, 0.0, 1.0), s(1.0e9, 0.0, 1.0), s(f32::INFINITY, 0.0, 1.0), s(f32::NAN, 5.0, 1.0), s(10.0, 0.0, 1.0)])
                .unwrap();
        assert_eq!(stroke.steps.len(), 1);
        assert_eq!(stroke.points().last().unwrap().0, 10.0);
        assert!(encode_stroke(&[s(f32::NAN, 0.0, 1.0), s(3.0, 4.0, 1.0)]).is_some_and(|st| st.start.x == 3.0));
        assert!(encode_stroke(&[s(f32::NAN, 0.0, 1.0)]).is_none());
        // A layer scaled to nothing has no inverse: views fall back to the
        // identity instead of inf or NaN.
        let flat = Affine { a: 0.0, b: 0.0, c: 0.0, d: 0.0, tx: 5.0, ty: 5.0 };
        assert!(flat.try_inverse().is_none());
        assert_eq!(flat.inverse(), Affine::IDENTITY);
        let mut e = Editor::new();
        e.art.document.layers[0].matrix = to_matrix(&flat);
        draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
        let bytes = e.to_bytes(&Affine::IDENTITY);
        let doc = art_format::parse(&bytes).unwrap().document;
        assert!(doc.actions.iter().all(|a| match &a.kind {
            ActionKind::PenTransform { matrix, zoom } => matrix.iter().all(|v| v.is_finite()) && zoom.is_finite(),
            _ => true,
        }));
    }

    /// A document whose sketch layer holds a stroke and `copies` pastes of
    /// itself, pasted once onto layer 0.
    fn self_pasting(copies: usize) -> ArtFile {
        let mut art = empty_document();
        let d = &mut art.document;
        let mut sketch = d.layers[0].clone();
        sketch.name = "Sketch Layer".into();
        d.layers.push(sketch);
        let paste = ActionKind::Paste {
            from_layer: 1,
            rect: [0.0, 0.0, 400.0, 300.0],
            matrix1: IDENTITY,
            zoom1: 1.0,
            matrix2: IDENTITY,
            zoom2: 1.0,
        };
        let stroke = encode_stroke(&[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]).unwrap();
        let mut actions = vec![ActionKind::Stroke(stroke)];
        actions.extend(std::iter::repeat_n(paste.clone(), copies));
        d.sketch_layers.push(SketchLayer { layer: 1, actions });
        d.actions.push(Action { layer: 0, kind: paste });
        art
    }

    /// Code review finding 6, and what finding 1 left: pastes that multiply
    /// are refused with a warning instead of freezing the app, and pastes
    /// cut off at the depth limit say so.
    #[test]
    fn pastes_that_multiply_are_refused_with_a_warning() {
        let started = std::time::Instant::now();
        let e = Editor::from_art(self_pasting(2)); // 2^32 copies
        assert!(started.elapsed().as_secs_f64() < 5.0);
        assert!(e.scene().ops.len() < 10, "{} ops", e.scene().ops.len());
        assert!(e.scene().warnings.iter().any(|w| w.contains("paste not drawn")), "{:?}", e.scene().warnings);
        let d = e.document();
        let _ = render(d, &replay(d), 100, 100, RenderOptions::default());
        assert!(started.elapsed().as_secs_f64() < 5.0);

        let e = Editor::from_art(self_pasting(1)); // a chain, cut at the depth limit
        assert!(e.scene().warnings.iter().any(|w| w.contains("nested more than 32 deep")), "{:?}", e.scene().warnings);
        let strokes = e.scene().ops.iter().filter(|o| matches!(o, gpu::GpuOp::Stroke(_))).count();
        assert_eq!(strokes, crate::replay::MAX_PASTE_DEPTH);
    }

    #[test]
    fn long_layer_names_keep_whole_characters() {
        let mut e = Editor::new();
        let name = "画".repeat(100); // 300 bytes
        e.set_layer_name(0, &name);
        let kept = e.document().layers[0].name.clone();
        assert_eq!(kept, "画".repeat(85)); // 255 bytes
        let doc = art_format::parse(&e.to_bytes(&Affine::IDENTITY)).unwrap().document;
        assert_eq!(doc.layers[0].name, kept, "no replacement character after reopening");
        e.set_layer_name(0, "a\0b");
        assert_eq!(e.document().layers[0].name, "ab");
    }

    #[test]
    fn long_moves_are_split_into_valid_steps() {
        let stroke = encode_stroke(&[s(0.0, 0.0, 1.0), s(2000.0, -1500.0, 0.5)]).unwrap();
        assert!(stroke.steps.len() >= 4);
        let end = stroke.points().last().unwrap();
        assert!((end.0 - 2000.0).abs() < 0.05 && (end.1 + 1500.0).abs() < 0.05, "{end:?}");
    }
}

#[cfg(test)]
mod layer_command_tests {
    use super::*;

    fn draw(editor: &mut Editor, y: f32) {
        let pts: Vec<Sample> = (0..=60).map(|i| Sample { x: 50.0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
        editor.begin_stroke(&Affine::IDENTITY, pts[0]);
        for &p in &pts[1..] {
            editor.add_sample(p);
        }
        editor.end_stroke();
    }

    /// Darkness (0..1) at output (x, y) after saving and reopening.
    fn ink_at(editor: &mut Editor, x: usize, y: usize) -> f32 {
        let bytes = editor.to_bytes(&Affine::IDENTITY);
        let doc = art_format::parse(&bytes).unwrap().document;
        let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
        1.0 - img.get(x, 300 - 1 - y).r
    }

    /// The incremental scene matches one rebuilt from the document.
    fn assert_scene_fresh(e: &Editor) {
        let d = e.document();
        let fresh = gpu::build(d, &replay(d), e.px_per_unit);
        let s = e.scene();
        assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
        assert_eq!(s.ops.len(), fresh.ops.len());
        assert_eq!(s.order, fresh.order);
    }

    /// A `w` × `h` PNG file of one colour.
    fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w8 = enc.write_header().unwrap();
        w8.write_image_data(&rgb.repeat((w * h) as usize)).unwrap();
        w8.finish().unwrap();
        out
    }

    #[test]
    fn imported_images_go_on_a_new_layer_and_can_be_placed() {
        let mut e = Editor::new();
        draw(&mut e, 40.0);
        let window = (400.0, 300.0);
        // At its own size, centred in the window.
        let at = e.import_image(&Affine::IDENTITY, png(40, 20, [0, 0, 0]), window).unwrap();
        assert_eq!(at, [200.0, 150.0, 40.0, 20.0]);
        assert_eq!((e.document().layers.len(), e.active_layer(), e.document().images.len()), (2, 1, 1));
        assert_eq!(e.document().images[0].kind, 5);
        assert!(e.placing_image());
        assert_scene_fresh(&e);
        assert_eq!(e.scene().images.len(), 1);
        assert!(ink_at(&mut e, 200, 150) > 0.9);
        assert!(ink_at(&mut e, 100, 100) < 0.1);
        // Moved and scaled: the action changes, no new undo step.
        e.place_image((100.0, 100.0), (80.0, 40.0));
        assert_scene_fresh(&e);
        assert!(ink_at(&mut e, 100, 100) > 0.9);
        assert!(ink_at(&mut e, 135, 100) > 0.9);
        assert!(ink_at(&mut e, 200, 150) < 0.1);
        e.finish_placing();
        assert!(!e.placing_image());

        // Undo takes the layer and the image away; redo brings them back.
        let revision = e.images_revision();
        assert!(e.undo());
        assert_eq!((e.document().layers.len(), e.document().images.len(), e.scene().images.len()), (1, 0, 0));
        assert!(e.images_revision() > revision);
        assert!(ink_at(&mut e, 100, 100) < 0.1);
        assert!(e.redo());
        assert_eq!((e.document().layers.len(), e.document().images.len(), e.scene().images.len()), (2, 1, 1));
        assert_scene_fresh(&e);
        assert!(ink_at(&mut e, 100, 100) > 0.9);
    }

    #[test]
    fn large_images_shrink_to_the_window_and_bad_ones_are_refused() {
        let mut e = Editor::new();
        // Mischief's fit: 95% of the window on the tighter side.
        let at = e.import_image(&Affine::IDENTITY, png(1000, 100, [9, 9, 9]), (400.0, 300.0)).unwrap();
        assert_eq!(at, [200.0, 150.0, 380.0, 38.0]);
        let at = e.import_image(&Affine::IDENTITY, png(100, 1000, [9, 9, 9]), (400.0, 300.0)).unwrap();
        assert_eq!(at, [200.0, 150.0, 28.0, 285.0]);
        let actions = e.document().actions.len();
        assert_eq!(e.import_image(&Affine::IDENTITY, b"not an image".to_vec(), (400.0, 300.0)), Err(ImportError::Unsupported));
        while e.document().layer_order.len() < MAX_LAYERS {
            e.add_layer();
        }
        let actions_full = e.document().actions.len();
        assert!(actions_full > actions);
        assert_eq!(e.import_image(&Affine::IDENTITY, png(4, 4, [0, 0, 0]), (400.0, 300.0)), Err(ImportError::TooManyLayers));
        assert_eq!(e.document().actions.len(), actions_full);
    }

    /// The document rendered after saving and reopening, at `view`.
    fn reopened(editor: &mut Editor, view: &Affine) -> Image {
        let bytes = editor.to_bytes(view);
        let mut e = Editor::from_bytes(&bytes).unwrap();
        assert_scene_fresh(&e);
        let doc = e.art.document.clone();
        let _ = e.to_bytes(view);
        render(&doc, &replay(&doc), 400, 300, RenderOptions::default())
    }

    /// Darkness at output (x, y) of an image (y up).
    fn dark(img: &Image, x: usize, y: usize) -> f32 {
        1.0 - img.get(x, img.height - 1 - y).r
    }

    #[test]
    fn copy_and_paste_place_the_selection_on_a_new_layer() {
        let mut e = Editor::new();
        draw(&mut e, 100.0); // x 50..350
        assert!(!e.copy_selection(&Affine::IDENTITY, [100.0, 200.0, 50.0, 50.0]), "nothing there");
        let steps = e.undo.len();
        assert!(e.copy_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]));
        assert!(e.undo.len() == steps && e.clipboard_size() == Some((100.0, 100.0)), "copying isn't an edit");
        assert!(e.paste(&Affine::IDENTITY, (150.0, 170.0))); // 120 up
        assert_eq!(e.active_layer(), 1);
        assert_eq!(e.layer_order(), &[0, 1]);
        assert_scene_fresh(&e);
        let img = reopened(&mut e, &Affine::IDENTITY);
        assert!(dark(&img, 200, 100) > 0.9, "the original stays");
        assert!(dark(&img, 200, 220) > 0.9, "pasted 120 up");
        assert!(dark(&img, 160, 220) > 0.9);
        assert!(dark(&img, 120, 220) < 0.01 && dark(&img, 300, 220) < 0.01, "clipped to the selection");
        // The sketch layer is in the file, out of the display order.
        let doc = art_format::parse(&e.to_bytes(&Affine::IDENTITY)).unwrap().document;
        assert_eq!((doc.layers.len(), doc.sketch_layers.len(), doc.layer_order.len()), (3, 1, 2));
        // Undo removes the layer and the sketch; pasting again re-adds it.
        assert!(e.undo());
        assert_eq!((e.document().layers.len(), e.document().sketch_layers.len()), (1, 0));
        assert_scene_fresh(&e);
        assert!(e.redo());
        assert_eq!((e.document().layers.len(), e.document().sketch_layers.len()), (3, 1));
        assert_scene_fresh(&e);
        assert!(e.paste(&Affine::IDENTITY, (150.0, 0.0)));
        assert_eq!(e.document().sketch_layers.len(), 1, "pasting again reuses the sketch layer");
    }

    #[test]
    fn selection_document_keeps_each_layers_selected_part_in_place() {
        let mut e = Editor::new();
        draw(&mut e, 100.0); // layer 0: x 50..350
        e.add_layer();
        draw(&mut e, 200.0); // layer 1, hidden below
        e.set_layer_name(1, "Top");
        e.set_layer_visible(1, false);
        e.set_layer_opacity(1, 0.5);
        e.add_layer(); // empty
        let ident = Affine::IDENTITY;
        assert!(e.selection_document(&ident, [600.0, 600.0, 20.0, 20.0]).is_none(), "nothing there");
        let rect = [150.0, 50.0, 100.0, 200.0];
        let mut out = e.selection_document(&ident, rect).expect("something selected");
        let d = out.document();
        assert_eq!(d.layer_order.len(), 3);
        let names: Vec<&str> = d.layer_order.iter().map(|&l| d.layers[l as usize].name.as_str()).collect();
        assert_eq!(names, ["Layer 1", "Top", "Layer 3"]);
        let top = &d.layers[d.layer_order[1] as usize];
        assert!(!top.visible && top.opacity == 0.5);
        assert!(out.pins().is_empty(), "pins aren't kept");
        // In place and clipped: shown, the bottom layer's stroke is there
        // inside the selection only.
        let img = reopened(&mut out, &ident);
        assert!(dark(&img, 200, 100) > 0.9, "selected part kept");
        assert!(dark(&img, 100, 100) < 0.01 && dark(&img, 300, 100) < 0.01, "clipped to the selection");
        // The hidden layer's part is in the file: showing it shows it.
        let top_index = out.document().layer_order[1];
        out.set_layer_visible(top_index, true);
        out.set_layer_opacity(top_index, 1.0);
        let img = reopened(&mut out, &ident);
        assert!(dark(&img, 200, 200) > 0.9 && dark(&img, 100, 200) < 0.01);
    }

    #[test]
    fn cut_clears_the_selection() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        assert!(e.cut_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]));
        let img = reopened(&mut e, &Affine::IDENTITY);
        assert!(dark(&img, 200, 100) < 0.01, "cut");
        assert!(dark(&img, 100, 100) > 0.9 && dark(&img, 300, 100) > 0.9, "outside stays");
        assert!(e.undo());
        assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 100) > 0.9);
        e.set_layer_visible(0, false);
        assert!(!e.cut_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]), "hidden layers refuse");
    }

    // Under a zoomed, rotated view the pasted pixels are the copied ones,
    // moved by the paste offset on screen.
    #[test]
    fn selections_follow_the_view() {
        let view = Affine { a: 1.2, b: 0.5, c: -0.5, d: 1.2, tx: 120.0, ty: -60.0 };
        let mut e = Editor::new();
        let pts: Vec<Sample> =
            (0..=60).map(|i| Sample { x: 60.0 + i as f32 * 4.0, y: 120.0 + (i as f32 * 0.2).sin() * 30.0, pressure: 0.9 }).collect();
        e.begin_stroke(&view, pts[0]);
        for &p in &pts[1..] {
            e.add_sample(p);
        }
        e.end_stroke();
        let rect = [120.0, 70.0, 90.0, 100.0];
        assert!(e.copy_selection(&view, rect));
        // Somewhere the stroke doesn't reach.
        assert!(e.paste(&view, (rect[0] + 150.0, rect[1] + 120.0)));
        let img = reopened(&mut e, &view);
        let mut worst = 0.0f32;
        let mut ink = 0;
        for y in (rect[1] as usize + 2)..(rect[1] + rect[3]) as usize - 2 {
            for x in (rect[0] as usize + 2)..(rect[0] + rect[2]) as usize - 2 {
                let (a, b) = (dark(&img, x, y), dark(&img, x + 150, y + 120));
                worst = worst.max((a - b).abs());
                ink += (a > 0.5) as usize;
            }
        }
        assert!(ink > 200, "something was selected");
        assert!(worst < 0.02, "pasted pixels differ by {worst}");
    }

    #[test]
    fn moving_a_selection_cuts_and_pastes_in_place() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        let rect = [150.0, 50.0, 100.0, 100.0];
        // Not moved: nothing changes, nothing to undo.
        let steps = e.undo.len();
        assert!(e.begin_selection_transform(&Affine::IDENTITY, rect));
        assert!(e.moving_selection());
        assert!(!e.end_selection_transform());
        assert!(e.undo.len() == steps && !e.can_redo());
        assert_eq!(e.document().layers.len(), 1);
        assert_scene_fresh(&e);

        assert!(e.begin_selection_transform(&Affine::IDENTITY, rect));
        for dy in [10.0, 40.0, 80.0] {
            e.set_selection_transform(&Affine { ty: dy, ..Affine::IDENTITY }, 1.0);
            assert_scene_fresh(&e);
        }
        assert!(e.end_selection_transform());
        let img = reopened(&mut e, &Affine::IDENTITY);
        assert!(dark(&img, 200, 100) < 0.01, "moved away");
        assert!(dark(&img, 200, 180) > 0.9, "moved 80 up");
        assert!(dark(&img, 100, 100) > 0.9, "outside stays");
        assert_eq!(e.document().layers.len(), 2, "one layer and the sketch layer");

        // Moving it again: the second selection holds the first paste.
        assert!(e.begin_selection_transform(&Affine::IDENTITY, [150.0, 130.0, 100.0, 100.0]));
        e.set_selection_transform(&Affine { tx: 0.0, ty: -80.0, ..Affine::IDENTITY }, 1.0);
        assert!(e.end_selection_transform());
        assert_scene_fresh(&e);
        let img = reopened(&mut e, &Affine::IDENTITY);
        assert!(dark(&img, 200, 100) > 0.9 && dark(&img, 200, 180) < 0.01, "back where it was");

        // Undo goes back a move at a time.
        assert!(e.undo());
        assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 180) > 0.9);
        assert!(e.undo());
        assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 100) > 0.9);
        assert_scene_fresh(&e);
    }

    #[test]
    fn clear_erases_the_layer_and_undoes() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        assert!(ink_at(&mut e, 200, 100) > 0.9);
        assert!(e.clear_active_layer());
        assert!(ink_at(&mut e, 200, 100) < 0.01, "cleared layer still has ink");
        assert_scene_fresh(&e);
        draw(&mut e, 200.0);
        assert!(ink_at(&mut e, 200, 200) > 0.9, "can draw after clearing");
        assert!(e.undo() && e.undo());
        assert!(ink_at(&mut e, 200, 100) > 0.9, "undo brings the stroke back");
        assert_scene_fresh(&e);
        assert!(e.redo());
        assert!(ink_at(&mut e, 200, 100) < 0.01);
        assert_scene_fresh(&e);
    }

    #[test]
    fn clear_canvas_clears_every_layer_in_one_step() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        let top = e.add_layer();
        draw(&mut e, 200.0);
        e.set_layer_visible(top, false); // hidden layers are cleared too
        assert!(e.clear_canvas());
        assert!(ink_at(&mut e, 200, 100) < 0.01, "bottom layer still has ink");
        e.set_layer_visible(top, true);
        assert!(ink_at(&mut e, 200, 200) < 0.01, "hidden layer still has ink");
        assert_scene_fresh(&e);
        assert!(e.undo());
        assert!(ink_at(&mut e, 200, 100) > 0.9 && ink_at(&mut e, 200, 200) > 0.9, "one undo brings both back");
        assert_scene_fresh(&e);
    }

    #[test]
    fn clear_and_merge_refuse_hidden_layers() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        e.add_layer();
        e.set_layer_visible(1, false);
        assert!(!e.clear_active_layer());
        assert!(!e.merge_active_layer_down());
        assert!(!e.can_redo());
    }

    #[test]
    fn delete_hides_the_layer_and_undoes() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        let top = e.add_layer();
        draw(&mut e, 200.0);
        assert!(e.delete_active_layer());
        assert_eq!(e.layer_order(), &[0]);
        assert_eq!(e.active_layer(), 0);
        assert!(ink_at(&mut e, 200, 200) < 0.01, "deleted layer still shown");
        assert!(ink_at(&mut e, 200, 100) > 0.9);
        assert!(e.undo());
        assert_eq!(e.layer_order(), &[0, top]);
        assert_eq!(e.active_layer(), top);
        assert!(ink_at(&mut e, 200, 200) > 0.9);
        assert!(e.redo());
        assert_eq!(e.layer_order(), &[0]);
    }

    #[test]
    fn deleting_the_only_layer_clears_it() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        assert!(e.delete_active_layer());
        assert_eq!(e.layer_order(), &[0]);
        assert!(ink_at(&mut e, 200, 100) < 0.01);
    }

    #[test]
    fn merge_down_combines_layers_like_mischief() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        assert!(!e.merge_active_layer_down(), "bottom layer can't merge down");
        let top = e.add_layer();
        draw(&mut e, 200.0);
        e.set_layer_opacity(top, 0.5);
        let half = ink_at(&mut e, 200, 200);
        assert!(e.merge_active_layer_down());
        assert_eq!(e.layer_order(), &[0]);
        assert_eq!(e.active_layer(), 0);
        // Recorded on the layer below with both opacities, as in merge.art.
        let last = e.document().actions.last().unwrap();
        assert_eq!(last.layer, 0);
        assert!(matches!(last.kind, ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, zoom, .. }
            if from_layer == top && opacity_src == 0.5 && opacity_dst == 1.0 && zoom == 1.0));
        assert!((ink_at(&mut e, 200, 200) - half).abs() < 0.02, "merged look changed");
        assert!(ink_at(&mut e, 200, 100) > 0.9);
        assert_scene_fresh(&e);
        assert!(e.undo());
        assert_eq!(e.layer_order(), &[0, top]);
        assert_eq!(e.document().layers[top as usize].opacity, 0.5);
        assert_scene_fresh(&e);
        assert!(e.redo());
        assert_eq!(e.layer_order(), &[0]);
        assert_scene_fresh(&e);
    }

    #[test]
    fn transforming_a_layer_moves_its_strokes_and_undoes() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        // Zoomed-in view: a 20 px move on screen is 10 canvas units.
        let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: 0.0, ty: 0.0 };
        let shift = Affine { tx: 0.0, ty: 200.0, ..Affine::IDENTITY };
        assert!(e.transform_active_layer(&view, &shift, 1.0));
        let m = Affine::from_matrix(&e.document().layers[0].matrix);
        assert!((m.ty - 100.0).abs() < 1e-4 && (m.a - 1.0).abs() < 1e-6, "{m:?}");
        assert!(ink_at(&mut e, 200, 100) < 0.01);
        assert!(ink_at(&mut e, 200, 200) > 0.9, "stroke didn't move with the layer");
        // Mischief's undo record: the old matrix and zoom.
        let last = e.document().actions.last().unwrap();
        assert!(matches!(last.kind, ActionKind::LayerTransform { matrix, zoom } if matrix == IDENTITY && zoom == 1.0));
        assert_scene_fresh(&e);
        // New strokes land where drawn, on the moved layer.
        draw(&mut e, 50.0);
        assert!(ink_at(&mut e, 200, 50) > 0.9);
        assert!(e.undo() && e.undo());
        assert_eq!(e.document().layers[0].matrix, IDENTITY);
        assert!(ink_at(&mut e, 200, 100) > 0.9);
        assert!(e.redo());
        assert!(ink_at(&mut e, 200, 200) > 0.9);
        // Uniform scale about a point multiplies the zoom.
        let scale = Affine { a: 2.0, d: 2.0, ..Affine::IDENTITY };
        assert!(e.transform_active_layer(&Affine::IDENTITY, &scale, 2.0));
        assert_eq!(e.document().layers[0].zoom, 2.0);
        e.set_layer_visible(0, false);
        assert!(!e.transform_active_layer(&Affine::IDENTITY, &shift, 1.0));
    }

    #[test]
    fn shapes_are_recorded_like_mischief_and_drawn() {
        let s = |x: f32, y: f32| Sample { x, y, pressure: 1.0 };
        let mut e = Editor::new();
        // Zoomed 2x: shapes are in input pixels, mapped by the pen transform.
        let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: 0.0, ty: 0.0 };
        let rect = Shape::Rect { cx: 200.0, cy: 200.0, w: 200.0, h: 100.0 };
        e.set_live_shape(&view, Some(&rect));
        let live = e.live_scene().marker.clone();
        assert!(!live.is_empty(), "no live preview");
        e.add_shape(&view, &rect);
        assert!(e.live_scene().ops.is_empty(), "preview not cleared");
        // The preview is exactly the shape's final geometry.
        assert!(e.scene().marker.ends_with(&live));
        assert!(matches!(e.document().actions.last().unwrap().kind,
            ActionKind::Rect { x, y, w, h, angle } if (x, y, w, h, angle) == (200.0, 200.0, 200.0, 100.0, 0.0)));
        // Canvas: centre (100, 100), 100 x 50; edges inked, middle not.
        assert!(ink_at(&mut e, 50, 100) > 0.9, "left edge");
        assert!(ink_at(&mut e, 100, 125) > 0.9, "top edge");
        assert!(ink_at(&mut e, 100, 100) < 0.01, "inside");

        e.add_shape(&Affine::IDENTITY, &Shape::Ellipse { cx: 300.0, cy: 150.0, w: 100.0, h: 100.0 });
        assert!(ink_at(&mut e, 350, 150) > 0.9 && ink_at(&mut e, 300, 150) < 0.01);
        e.add_shape(&Affine::IDENTITY, &Shape::Line([s(20.0, 250.0), s(380.0, 250.0)]));
        assert!(ink_at(&mut e, 200, 250) > 0.9);
        let tri = vec![s(20.0, 20.0), s(120.0, 20.0), s(70.0, 60.0)];
        e.add_shape(&Affine::IDENTITY, &Shape::Polyline { points: tri.clone(), closed: true });
        assert!(ink_at(&mut e, 45, 40) > 0.5, "closing edge drawn");
        assert!(matches!(&e.document().actions.last().unwrap().kind, ActionKind::Polyline { code: 4, points } if points.len() == 3));
        assert_scene_fresh(&e);
        assert!(e.undo());
        assert!(ink_at(&mut e, 45, 40) < 0.01);
        assert_scene_fresh(&e);
    }

    #[test]
    fn undoing_a_stroke_keeps_later_opacity_changes() {
        let mut e = Editor::new();
        draw(&mut e, 100.0);
        e.set_layer_opacity(0, 0.3);
        assert!(e.undo());
        assert_eq!(e.document().layers[0].opacity, 0.3);
    }
}

/// Regression tests for docs/code-review.md findings 1–4.
#[cfg(test)]
mod review_fixes {
    use super::*;
    use crate::gpu::GpuOp;

    const ID: Affine = Affine::IDENTITY;

    fn line(e: &mut Editor, view: &Affine, y: f32) {
        let pts: Vec<Sample> = (0..=60).map(|i| Sample { x: 50.0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
        e.begin_stroke(view, pts[0]);
        for &p in &pts[1..] {
            e.add_sample(p);
        }
        e.end_stroke();
    }

    fn set_color(e: &mut Editor, r: u8, g: u8, b: u8) {
        let mut tool = e.tool();
        tool.color = Rgb { r, g, b };
        e.set_tool(tool);
    }

    /// The document after saving and reopening, with its CPU rendering
    /// (400 × 300).
    fn reopen(e: &mut Editor) -> (Document, Image) {
        let doc = art_format::parse(&e.to_bytes(&ID)).unwrap().document;
        let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
        (doc, img)
    }

    /// The pixel at output (x, y), y up.
    fn px(img: &Image, x: usize, y: usize) -> crate::image::Px {
        img.get(x, img.height - 1 - y)
    }

    /// Darkness (0..1) at output (x, y), y up.
    fn dark(img: &Image, x: usize, y: usize) -> f32 {
        let p = px(img, x, y);
        1.0 - p.r.min(p.g).min(p.b)
    }

    fn assert_scene_fresh(e: &Editor) {
        let d = e.document();
        let fresh = gpu::build(d, &replay(d), e.px_per_unit);
        let s = e.scene();
        assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
        assert_eq!(s.ops.len(), fresh.ops.len());
        assert_eq!(s.order, fresh.order);
    }

    /// The deepest paste nesting in the scene.
    fn paste_depth(scene: &GpuScene) -> usize {
        let (mut depth, mut deepest) = (0, 0);
        for op in &scene.ops {
            match op {
                GpuOp::PasteBegin { .. } => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                GpuOp::PasteEnd { .. } => depth -= 1,
                _ => {}
            }
        }
        deepest
    }

    // ---- Finding 1: moving a selection again and again ---------------------

    /// Moves what's in `rect` (output pixels) by `xf`.
    fn move_sel(e: &mut Editor, view: &Affine, rect: [f32; 4], xf: Affine) {
        assert!(e.begin_selection_transform(view, rect), "nothing in {rect:?}");
        e.set_selection_transform(&xf, xf.scale() as f32);
        assert!(e.end_selection_transform());
    }

    /// Turns by `deg` about (cx, cy), then moves by (dx, dy).
    fn turn(deg: f64, cx: f64, cy: f64, dx: f64, dy: f64) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        let r = Affine { a: c, b: s, c: -s, d: c, tx: 0.0, ty: 0.0 };
        let to = Affine { tx: cx + dx, ty: cy + dy, ..ID };
        let from = Affine { tx: -cx, ty: -cy, ..ID };
        to.then_after(&r).then_after(&from)
    }

    #[test]
    fn moving_the_same_thing_again_and_again_stays_one_paste_deep() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0); // ink about y 90..110
        let mut y = 100.0;
        for _ in 0..30 {
            move_sel(&mut e, &ID, [150.0, y - 20.0, 100.0, 40.0], Affine { ty: 5.0, ..ID });
            y += 5.0;
        }
        assert_eq!(paste_depth(e.scene()), 1);
        assert!(e.scene().ops.len() < 300, "{} ops", e.scene().ops.len());
        assert_eq!(e.document().sketch_layers.len(), 1, "every move reuses the first sketch layer");
        assert_scene_fresh(&e);
        let (_, img) = reopen(&mut e);
        assert!(dark(&img, 200, 250) > 0.9, "moved 150 up");
        assert!(dark(&img, 200, 100) < 0.01 && dark(&img, 200, 180) < 0.01, "nothing left behind");
        assert!(dark(&img, 100, 100) > 0.9 && dark(&img, 300, 100) > 0.9, "outside stays");
        // Undo goes back a move at a time.
        for _ in 0..30 {
            assert!(e.undo());
        }
        let (_, img) = reopen(&mut e);
        assert!(dark(&img, 200, 100) > 0.9 && dark(&img, 200, 250) < 0.01);
        assert_scene_fresh(&e);
    }

    #[test]
    fn nudging_with_tight_overlapping_selections_stays_one_paste_deep() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        // Lift x 150..250 clear of the rest of the stroke, then nudge it:
        // each selection is just around it (overlapping where it was).
        move_sel(&mut e, &ID, [150.0, 87.0, 100.0, 26.0], Affine { ty: 40.0, ..ID });
        let (mut x, mut y) = (150.0f32, 140.0f32);
        for i in 0..40 {
            let dx = if i % 2 == 0 { 2.0 } else { -1.0 };
            move_sel(&mut e, &ID, [x - 1.0, y - 14.0, 102.0, 28.0], Affine { tx: dx as f64, ty: 3.0, ..ID });
            (x, y) = (x + dx, y + 3.0);
        }
        assert_eq!(paste_depth(e.scene()), 1);
        assert!(e.scene().ops.len() < 400, "{} ops", e.scene().ops.len());
        assert_scene_fresh(&e);
    }

    /// The final image of `steps` (selection, move) after a stroke, with
    /// paste reuse on or off.
    fn moved_image(view: &Affine, steps: &[([f32; 4], Affine)], reuse: bool) -> (Image, usize, usize) {
        NO_REUSE.with(|c| c.set(!reuse));
        let mut e = Editor::new();
        let pts: Vec<Sample> =
            (0..=60).map(|i| Sample { x: 60.0 + i as f32 * 4.5, y: 80.0 + (i as f32 * 0.25).sin() * 5.0, pressure: 0.9 }).collect();
        e.begin_stroke(view, pts[0]);
        for &p in &pts[1..] {
            e.add_sample(p);
        }
        e.end_stroke();
        for &(rect, xf) in steps {
            move_sel(&mut e, view, rect, xf);
        }
        assert_scene_fresh(&e);
        NO_REUSE.with(|c| c.set(false));
        let doc = art_format::parse(&e.to_bytes(view)).unwrap().document;
        let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
        (img, paste_depth(e.scene()), e.document().sketch_layers.len())
    }

    /// Reusing a paste's sketch layer draws exactly what nesting it would,
    /// for turned and scaled moves, selections that cut across a paste or
    /// lie inside it, and a turned, zoomed view.
    #[test]
    fn reused_pastes_draw_the_same_as_nested_ones() {
        let views = [ID, Affine { a: 1.3, b: 0.4, c: -0.4, d: 1.3, tx: 40.0, ty: -70.0 }];
        // The stroke runs along y ≈ 80 (in output pixels).
        let steps = [
            // Lift the middle, turn it 30° and move it up, clear of the rest.
            ([150.0, 40.0, 100.0, 80.0], turn(30.0, 200.0, 80.0, 0.0, 120.0)),
            // Select around all of it (turned: not a straight frame) and move.
            ([130.0, 130.0, 140.0, 140.0], Affine { tx: -40.0, ty: -20.0, ..ID }),
            // Select across it: only part of it moves.
            ([130.0, 150.0, 50.0, 80.0], Affine { tx: 120.0, ty: 60.0, ..ID }),
            // Inside what's left of the turned paste: the clip is the selection.
            ([183.0, 190.0, 16.0, 16.0], turn(-15.0, 191.0, 198.0, 10.0, 10.0)),
            // Around that, scaled up about its centre.
            ([180.0, 185.0, 40.0, 40.0], turn(0.0, 200.0, 205.0, 0.0, 0.0).then_after(&Affine { a: 1.5, d: 1.5, ..ID })),
        ];
        for view in &views {
            for n in 1..=steps.len() {
                let (reused, depth, sketches) = moved_image(view, &steps[..n], true);
                let (nested, nested_depth, _) = moved_image(view, &steps[..n], false);
                let mut worst = 0.0f32;
                let mut ink = 0;
                for (a, b) in reused.pixels.iter().zip(&nested.pixels) {
                    worst = worst.max((a.r - b.r).abs()).max((a.g - b.g).abs()).max((a.b - b.b).abs());
                    ink += (a.r < 0.5) as usize;
                }
                assert!(ink > 500, "steps 1..={n}: nothing drawn");
                assert!(worst < 0.02, "view {view:?}, steps 1..={n}: reused paste differs by {worst}");
                assert!(depth <= nested_depth, "steps 1..={n}: depth {depth} (nested {nested_depth})");
                if n <= 2 {
                    assert!(depth == 1 && sketches == 1, "view {view:?} steps 1..={n}: depth {depth}, {sketches} sketch layers");
                }
            }
        }
    }

    #[test]
    fn a_selection_holding_a_paste_and_more_still_nests() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        move_sel(&mut e, &ID, [150.0, 80.0, 100.0, 40.0], Affine { ty: 60.0, ..ID });
        line(&mut e, &ID, 170.0); // crosses the moved piece's area
        move_sel(&mut e, &ID, [150.0, 140.0, 100.0, 50.0], Affine { tx: 0.0, ty: 80.0, ..ID });
        assert_eq!(e.document().sketch_layers.len(), 2);
        assert_eq!(paste_depth(e.scene()), 2);
        assert_scene_fresh(&e);
        let (_, img) = reopen(&mut e);
        assert!(dark(&img, 200, 240) > 0.9 && dark(&img, 200, 250) > 0.9, "both moved");
        assert!(dark(&img, 200, 160) < 0.01 && dark(&img, 200, 170) < 0.01, "both lifted");
        assert!(dark(&img, 100, 170) > 0.9, "the new stroke outside stays");
    }

    #[test]
    fn save_selection_as_keeps_pastes_of_earlier_pastes() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        move_sel(&mut e, &ID, [150.0, 80.0, 100.0, 40.0], Affine { ty: 60.0, ..ID });
        line(&mut e, &ID, 170.0);
        // Holds the first paste and part of the new stroke: a sketch layer
        // that pastes the first one.
        move_sel(&mut e, &ID, [150.0, 140.0, 100.0, 50.0], Affine { ty: 80.0, ..ID });
        assert_eq!(e.document().sketch_layers.len(), 2);
        let mut out = e.selection_document(&ID, [120.0, 200.0, 160.0, 70.0]).expect("something selected");
        let d = out.document();
        // The second move's sketch layer (reused: the selection holds just
        // that paste), and the first move's, which it pastes from.
        assert_eq!(d.sketch_layers.len(), 2);
        for sk in &d.sketch_layers {
            assert!(!d.layer_order.contains(&sk.layer), "sketch layers stay out of view");
            for a in &sk.actions {
                if let ActionKind::Paste { from_layer, .. } = a {
                    assert!(d.sketch_layers.iter().any(|s| s.layer == *from_layer), "paste of a missing sketch layer");
                }
            }
        }
        assert_scene_fresh(&out);
        let (_, img) = reopen(&mut out);
        assert!(dark(&img, 200, 240) > 0.9, "the first paste, moved twice, is there");
        assert!(dark(&img, 200, 250) > 0.9, "the second stroke's part is there");
        assert!(dark(&img, 200, 100) < 0.01 && dark(&img, 100, 250) < 0.01, "nothing outside the selection");
    }

    // ---- Finding 2: one pen for all layers -------------------------------

    #[test]
    fn switching_back_to_a_layer_keeps_the_pen_colour() {
        let mut e = Editor::new();
        line(&mut e, &ID, 50.0); // black, layer 0
        e.add_layer();
        set_color(&mut e, 255, 0, 0);
        line(&mut e, &ID, 150.0); // red, layer 1
        e.set_active_layer(0);
        set_color(&mut e, 0, 0, 0);
        line(&mut e, &ID, 250.0); // black again, layer 0
        let (doc, img) = reopen(&mut e);
        let colors: Vec<Rgb> = replay(&doc).strokes().map(|s| s.pen.color).collect();
        assert_eq!(colors, [Rgb { r: 0, g: 0, b: 0 }, Rgb { r: 255, g: 0, b: 0 }, Rgb { r: 0, g: 0, b: 0 }]);
        let p = px(&img, 200, 250);
        assert!(p.r < 0.1 && p.g < 0.1, "third stroke replays red: {p:?}");
        let p = px(&img, 200, 150);
        assert!(p.r > 0.9 && p.g < 0.1, "second stroke isn't red: {p:?}");
        // The editor's scene agrees with a rebuild.
        assert_scene_fresh(&e);
    }

    #[test]
    fn switching_back_to_a_layer_keeps_the_pen_transform_for_cuts() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0); // layer 0, identity view
        e.add_layer();
        let zoomed = Affine { a: 2.0, d: 2.0, ..ID };
        line(&mut e, &zoomed, 250.0); // layer 1, a different pen transform
        e.set_active_layer(0);
        assert!(e.cut_selection(&ID, [150.0, 50.0, 100.0, 100.0]));
        let (_, img) = reopen(&mut e);
        assert!(dark(&img, 200, 100) < 0.01, "cut didn't land where selected");
        assert!(dark(&img, 100, 100) > 0.9);
        assert_scene_fresh(&e);
    }

    // ---- Finding 3: undo only reverts its own step -----------------------

    #[test]
    fn reordering_layers_is_an_undo_step() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        let top = e.add_layer();
        line(&mut e, &ID, 200.0);
        let actions = e.document().actions.len();
        assert!(e.move_layer(top, false));
        assert_eq!(e.layer_order(), &[top, 0]);
        assert!(e.undo()); // the reorder, not the stroke
        assert_eq!(e.layer_order(), &[0, top]);
        assert_eq!(e.document().actions.len(), actions);
        assert!(e.undo()); // the stroke
        assert_eq!(e.layer_order(), &[0, top]);
        assert!(e.undo()); // the new layer
        assert_eq!(e.layer_order(), &[0]);
        while e.redo() {}
        assert_eq!(e.layer_order(), &[top, 0]);
        assert_scene_fresh(&e);
        assert!(!e.move_layer(top, false), "already at the bottom");
    }

    /// As in Mischief: delete B of A, B, C; move C below A; the first undo
    /// moves C back above A, the second brings B back between them.
    #[test]
    fn undoing_a_delete_after_a_reorder_matches_mischief() {
        let mut e = Editor::new();
        let (b, c) = (e.add_layer(), e.add_layer()); // order [A, B, C]
        e.set_active_layer(b);
        assert!(e.delete_active_layer()); // [A, C]
        assert!(e.move_layer(c, false)); // [C, A]
        assert!(e.undo());
        assert_eq!(e.layer_order(), &[0, c]);
        assert!(e.undo());
        assert_eq!(e.layer_order(), &[0, b, c]);
        assert!(e.redo() && e.redo());
        assert_eq!(e.layer_order(), &[c, 0]);
    }

    #[test]
    fn undoing_clear_or_merge_keeps_later_opacity_changes() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        let top = e.add_layer();
        line(&mut e, &ID, 200.0);
        // Clear, then change the cleared layer's opacity.
        assert!(e.clear_active_layer());
        e.set_layer_opacity(top, 0.4);
        assert!(e.undo());
        assert_eq!(e.document().layers[top as usize].opacity, 0.4, "undoing clear reverted opacity");
        assert!(e.redo());
        assert_eq!(e.document().layers[top as usize].opacity, 0.4);
        assert!(e.undo());

        // Merge (sets the lower layer's opacity to 1), then change the
        // other layer's opacity: undo restores only the lower layer's.
        e.set_layer_opacity(0, 0.7);
        assert!(e.merge_active_layer_down());
        assert_eq!(e.document().layers[0].opacity, 1.0);
        e.set_layer_opacity(top, 0.2);
        assert!(e.undo());
        assert_eq!(e.document().layers[0].opacity, 0.7, "lower layer's opacity is the merge's to restore");
        assert_eq!(e.document().layers[top as usize].opacity, 0.2, "undoing merge reverted another layer's opacity");
        assert_eq!(e.layer_order(), &[0, top]);
        assert!(e.redo());
        assert_eq!(e.document().layers[0].opacity, 1.0);
        assert_eq!(e.layer_order(), &[0]);
        assert_scene_fresh(&e);
    }

    #[test]
    fn undoing_a_layer_transform_restores_only_transforms() {
        let mut e = Editor::new();
        line(&mut e, &ID, 100.0);
        let shift = Affine { ty: 50.0, ..ID };
        assert!(e.transform_active_layer(&ID, &shift, 1.0));
        e.set_layer_opacity(0, 0.5);
        assert!(e.undo());
        assert_eq!(e.document().layers[0].matrix, IDENTITY);
        assert_eq!(e.document().layers[0].opacity, 0.5);
        assert!(e.redo());
        assert!((Affine::from_matrix(&e.document().layers[0].matrix).ty - 50.0).abs() < 1e-4);
        assert_eq!(e.document().layers[0].opacity, 0.5);
    }

    // ---- Finding 4: malformed layer order ----------------------------------

    #[test]
    fn bad_layer_order_is_repaired_on_open() {
        let mut art = empty_document();
        art.document.layer_order = vec![0, 7, 0, u32::MAX];
        let mut e = Editor::from_bytes(&art_format::write(&art)).unwrap();
        assert_eq!(e.layer_order(), &[0]);
        assert!(e.scene().warnings.iter().any(|w| w.contains("layer order")));
        line(&mut e, &ID, 100.0);
        // Everything that walks the display order.
        assert!(e.selection_document(&ID, [100.0, 50.0, 100.0, 100.0]).is_some());
        assert!(e.clear_canvas());
        e.add_layer();
        assert!(e.merge_active_layer_down());
        assert!(e.delete_active_layer());
        while e.undo() {}
        assert_eq!(e.layer_order(), &[0]);
    }

    #[test]
    fn real_files_need_no_layer_order_repair() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "art") {
                let bytes = std::fs::read(&path).unwrap();
                let original = art_format::parse(&bytes).unwrap().document.layer_order;
                let e = Editor::from_bytes(&bytes).unwrap();
                assert!(!e.scene().warnings.iter().any(|w| w.contains("layer order")), "{path:?}");
                assert_eq!(e.layer_order(), original.as_slice(), "{path:?}");
            }
        }
    }

    #[test]
    fn empty_layer_order_lists_every_drawing_layer() {
        let mut art = empty_document();
        let mut layer = art.document.layers[0].clone();
        layer.name = "Layer 2".into();
        art.document.layers.push(layer);
        art.document.layer_order.clear();
        let mut e = Editor::from_bytes(&art_format::write(&art)).unwrap();
        assert_eq!(e.layer_order(), &[0, 1]);
        let added = e.add_layer();
        assert_eq!(e.layer_order().len(), 3, "adding a layer hid the others: {:?} (+{added})", e.layer_order());
    }
}
