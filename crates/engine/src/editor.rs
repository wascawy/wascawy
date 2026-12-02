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
//! The in-progress stroke has its own small GPU scene (`live_scene`), so the
//! document's scene is only rebuilt when a stroke ends.

use art_format::{
    Action, ActionKind, ArtFile, Document, Layer, Magic, Matrix, Pen as FilePen, PenSettings, Pin, Rgb, ShapePoint,
    Stroke, StrokeStep,
};
use pen_core::Sample;
use pen_core::fit::{FitScale, process_scaled};

use crate::affine::Affine;
use crate::gpu::{self, GpuScene};
use crate::replay::{Pen, StrokeOp, replay};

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

/// Pen state as last written to the action log.
#[derive(Default)]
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
    /// Curve-fit passes applied to new strokes (Mischief's "curve-fit level").
    smoothing: u32,
    active_layer: u32,
    live: Option<LiveStroke>,
    live_scene: GpuScene,
    live_revision: u64,
    /// Action counts before each undoable step.
    undo: Vec<usize>,
    written: Written,
}

/// The layer unknown field from an empty Mischief 2.1.5 document; its
/// meaning isn't known (it varies with content) and Mischief accepts it.
const LAYER_UNKNOWN_COUNT: u32 = 50948;

/// Header bytes of a Mischief 2.1.5 file (container version 0x82). Their
/// meaning isn't known; these come from an empty document.
const HEADER_0X82: [u8; 0x21] = [
    0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80,
    0x3f, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x4d, 0x00, 0x00, 0x00,
];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// A 256-byte layer name field.
fn layer_name_bytes(name: &str) -> Vec<u8> {
    let mut b = name.as_bytes()[..name.len().min(255)].to_vec();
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
            trailing: Vec::new(),
        },
    }
}

fn to_matrix(a: &Affine) -> Matrix {
    [
        a.a as f32, a.b as f32, 0.0, 0.0, a.c as f32, a.d as f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, a.tx as f32, a.ty as f32,
        0.0, 1.0,
    ]
}

/// Encodes points (stroke coordinates, pressure 0..1) as Mischief stores
/// them, splitting moves too long for one 14-bit step.
pub fn encode_stroke(points: &[Sample]) -> Option<Stroke> {
    let first = *points.first()?;
    let start = ShapePoint { x: first.x, y: first.y, pressure: first.pressure.clamp(0.0, 1.0) };
    let mut steps = Vec::new();
    // Track the position the decoder will reconstruct, so rounding errors
    // don't accumulate.
    let (mut qx, mut qy) = (start.x as f64, start.y as f64);
    const MAX: f64 = 0x3fff as f64;
    for p in &points[1..] {
        let pressure = (p.pressure.clamp(0.0, 1.0) * 1023.0).round() as u16;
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

    fn from_art(art: ArtFile) -> Self {
        let d = &art.document;
        let tool = Tool { kind: d.pen.kind, color: d.pen.color, settings: d.pen.settings, eraser: d.pen.is_eraser };
        let active_layer = d.active_layer.min(d.layers.len().saturating_sub(1) as u32);
        let mut editor = Editor {
            art,
            scene: GpuScene::default(),
            revision: 0,
            tool,
            smoothing: 3,
            active_layer,
            live: None,
            live_scene: GpuScene::default(),
            live_revision: 0,
            undo: Vec::new(),
            written: Written::default(),
        };
        editor.rebuild();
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

    /// Rebuilds the scene and the record of pen state written to the log.
    fn rebuild(&mut self) {
        let d = &self.art.document;
        let r = replay(d);
        self.scene = gpu::build(d, &r, Affine::from_matrix(&d.view_matrix).scale());
        self.revision += 1;
        self.written = Written::default();
        for a in &d.actions {
            match &a.kind {
                ActionKind::PenTransform { matrix, zoom } => self.written.transform = Some((*matrix, *zoom)),
                ActionKind::PenSettings { kind, settings } => self.written.settings = Some((*kind, *settings)),
                ActionKind::PenColor(c) => self.written.color = Some(*c),
                ActionKind::PenEraser(e) => self.written.eraser = Some(*e),
                _ => {}
            }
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
        let points = self
            .smoothed(&live.raw)
            .iter()
            .map(|s| live.input_to_layer.apply((s.x as f64, s.y as f64, s.pressure as f64)))
            .collect();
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

        let layer = self.active_layer;
        let transform = (to_matrix(&live.input_to_layer), live.input_to_layer.scale() as f32);
        let settings = (self.tool.kind, self.tool.settings);
        let (color, eraser) = (self.tool.color, self.tool.eraser);
        let actions = &mut self.art.document.actions;
        self.undo.push(actions.len());
        let mut push = |kind| actions.push(Action { layer, kind });
        if self.written.transform != Some(transform) {
            push(ActionKind::PenTransform { matrix: transform.0, zoom: transform.1 });
        }
        if self.written.settings != Some(settings) {
            push(ActionKind::PenSettings { kind: settings.0, settings: settings.1 });
        }
        if self.written.color != Some(color) {
            push(ActionKind::PenColor(color));
        }
        if self.written.eraser != Some(eraser) {
            push(ActionKind::PenEraser(eraser));
        }
        push(ActionKind::Stroke(stroke));
        self.rebuild();
    }

    pub fn cancel_stroke(&mut self) {
        self.live = None;
        self.live_scene = GpuScene::default();
        self.live_revision += 1;
    }

    /// Removes the last stroke drawn in this session.
    pub fn undo(&mut self) -> bool {
        let Some(len) = self.undo.pop() else { return false };
        self.art.document.actions.truncate(len);
        self.rebuild();
        true
    }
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
    fn long_moves_are_split_into_valid_steps() {
        let stroke = encode_stroke(&[s(0.0, 0.0, 1.0), s(2000.0, -1500.0, 0.5)]).unwrap();
        assert!(stroke.steps.len() >= 4);
        let end = stroke.points().last().unwrap();
        assert!((end.0 - 2000.0).abs() < 0.05 && (end.1 + 1500.0).abs() < 0.05, "{end:?}");
    }
}
