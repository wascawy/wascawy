// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! C++ bridge for the Wascawy app (via `cxx`): opens a document and
//! hands the GPU renderer its scene (see `wascawy_engine::gpu`).
//!
//! Errors are `"<code>: <details>"` (or just the code): the app shows a
//! translated message for the code and logs the English details, so the
//! engine needs no translations. The codes: `not-art`, `unknown-version`,
//! `damaged` (opening); `too-many-layers`, `unsupported-image`
//! (importing).

use pen_core::Sample;
use wascawy_engine::affine::Affine;
use wascawy_engine::editor::{self, Tool};
use wascawy_engine::gpu::{self, Brush, GpuOp, GpuScene};

#[cxx::bridge(namespace = "wy")]
mod ffi {
    /// `x' = a·x + c·y + tx`, `y' = b·x + d·y + ty`.
    #[derive(Clone, Copy)]
    /// A 2D affine map, in f64 so views keep their precision far from the
    /// origin and at extreme zoom (the file stores f32).
    struct Xf {
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        tx: f64,
        ty: f64,
    }

    #[derive(Clone, Copy)]
    struct Rgba {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    }

    struct Layer {
        visible: bool,
        opacity: f32,
        /// Layer → canvas.
        matrix: Xf,
    }

    /// One operation. `kind`: 0 stroke, 1 clear (fill vertices
    /// `first..first + 6`), 2 merge `from` into `layer`, 3 draw image
    /// `from` on `layer` (`geom_to_layer` maps the unit square, v down),
    /// 4 begin a paste (the ops up to its end draw into an empty scratch
    /// layer), 5 end it: composite the scratch onto `layer` (or the
    /// enclosing paste's scratch) inside fill vertices `first..first + 6`.
    /// Images of sketches (pastes too costly to draw stroke by stroke) are
    /// drawn as images too, numbered after the document's.
    struct Op {
        kind: u8,
        layer: u32,
        /// 0 marker, 1 pencil, 2 chisel.
        brush: u8,
        eraser: bool,
        color: Rgba,
        size: f32,
        size_ratio: f32,
        opacity_ratio: f32,
        noise: f32,
        strong: bool,
        /// Strokes: first point (or pencil stamp) and instance count.
        first: u32,
        count: u32,
        /// Strokes: output pixels per geom unit the chisel nib is sized for.
        nib_scale: f32,
        geom_to_layer: Xf,
        has_clip: bool,
        /// x, y, w, h in geom units.
        clip: Rgba,
        from: u32,
        opacity_src: f32,
        opacity_dst: f32,
        /// Strokes: what they can cover, x0, y0, x1, y1 in geom units.
        bounds: Rgba,
    }

    /// The pen for new strokes. `kind`: 0 marker, 1 pencil, 2 chisel.
    /// Size is in screen pixels; `size_min`/`opacity_min` are pressure
    /// sensitivities (0 none, 1 full).
    #[derive(Clone, Copy)]
    struct ToolSettings {
        kind: u32,
        r: u8,
        g: u8,
        b: u8,
        size: f32,
        size_min: f32,
        opacity: f32,
        opacity_min: f32,
        noise: f32,
        eraser: bool,
    }

    /// A rendered layer thumbnail: 8-bit RGBA, rows top first.
    struct Thumb {
        layer: u32,
        rgba: Vec<u8>,
    }

    struct SyncLens {
        ops: usize,
        marker: usize,
        chisel: usize,
        pencil: usize,
        fill: usize,
    }

    struct LayerInfo {
        index: u32,
        name: String,
        visible: bool,
        opacity: f32,
    }

    struct PinInfo {
        name: String,
        /// The pin's matrix as a 2D map.
        matrix: Xf,
    }

    extern "Rust" {
        /// RGBA8 rows (top first) of a sample stroke drawn with `tool` on
        /// paper colour (r, g, b).
        fn brush_preview(tool: ToolSettings, width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8>;
        /// The pen pressure curve through `points` (x, y pairs; made valid
        /// as `PressureCurve::new` does) sampled at 1024 pressure levels.
        fn pressure_curve_table(points: &[f32]) -> Vec<f32>;
        /// The control points `PressureCurve::new` keeps (x, y pairs).
        fn pressure_curve_points(points: &[f32]) -> Vec<f32>;
        /// Pressure `p` mapped through such a table; an empty table leaves
        /// it unchanged (clamped to 0..1).
        fn map_pressure(table: &[f32], p: f32) -> f32;

        type Editor;
        fn new_editor() -> Box<Editor>;
        fn open_editor(path: &str) -> Result<Box<Editor>>;
        /// An editor for an .art file's contents. The app reads and writes
        /// files itself (Qt handles Android's content:// URIs). Errors:
        /// `not-art`, `unknown-version`, `damaged` (see the crate docs).
        fn editor_from_bytes(bytes: &[u8]) -> Result<Box<Editor>>;
        /// The document as an .art file, saving `view` (canvas → output pixels).
        fn save_bytes(self: &mut Editor, view: Xf) -> Vec<u8>;
        /// Save Selection As: what every layer has inside `rect` (output
        /// pixels, y up, for `view`) as a new .art file, with `view` as its
        /// view. Empty if nothing is selected.
        fn selection_bytes(self: &Editor, view: Xf, rect: Rgba) -> Vec<u8>;
        /// The view saved in the document.
        fn saved_view(self: &Editor) -> Xf;
        /// Bumped when the document's scene changes / when the live stroke does.
        fn revision(self: &Editor) -> u64;
        fn live_revision(self: &Editor) -> u64;
        /// Copies of the document scene and the in-progress stroke's scene.
        fn snapshot(self: &Editor) -> Box<Scene>;
        /// The document's paper, view, layers and images, without geometry
        /// (taken when a document is opened; geometry follows via sync).
        fn document_snapshot(self: &Editor) -> Box<Scene>;
        /// How much of the scene (ops; marker, chisel, pencil, fill
        /// floats) is unchanged since the last call; the rest is new.
        fn take_sync(self: &mut Editor) -> SyncLens;
        fn ops_from(self: &Editor, from: usize) -> Vec<Op>;
        fn scene_marker(self: &Editor) -> &[f32];
        fn scene_chisel(self: &Editor) -> &[f32];
        fn scene_pencil(self: &Editor) -> &[f32];
        fn scene_fill(self: &Editor) -> &[f32];
        fn scene_layers(self: &Editor) -> Vec<Layer>;
        fn scene_order(self: &Editor) -> Vec<u32>;
        fn live_snapshot(self: &Editor) -> Box<Scene>;
        fn editor_warnings(self: &Editor) -> Vec<String>;
        /// Samples are in output pixels (y up) of the view `view`.
        fn begin_stroke(self: &mut Editor, view: Xf, x: f32, y: f32, pressure: f32);
        fn add_sample(self: &mut Editor, x: f32, y: f32, pressure: f32);
        fn end_stroke(self: &mut Editor);
        /// Shapes, in input pixels for `view`. `kind`: 0 line, 1 polyline,
        /// 2 polygon (`values`: x, y, pressure per point), 3 rectangle,
        /// 4 ellipse (`values`: centre x, y, width, height, and optionally
        /// the angle in degrees, counter-clockwise).
        fn set_live_shape(self: &mut Editor, view: Xf, kind: u8, values: &[f32]);
        fn clear_live_shape(self: &mut Editor);
        fn add_shape(self: &mut Editor, view: Xf, kind: u8, values: &[f32]);
        fn cancel_stroke(self: &mut Editor);
        fn undo(self: &mut Editor) -> bool;
        fn can_undo(self: &Editor) -> bool;
        fn tool(self: &Editor) -> ToolSettings;
        fn set_tool(self: &mut Editor, tool: ToolSettings);
        fn set_smoothing(self: &mut Editor, passes: u32);
        fn redo(self: &mut Editor) -> bool;
        fn can_redo(self: &Editor) -> bool;
        fn layer_infos(self: &Editor) -> Vec<LayerInfo>;
        /// Display order, bottom first.
        fn layer_order(self: &Editor) -> Vec<u32>;
        fn active_layer(self: &Editor) -> u32;
        fn set_active_layer(self: &mut Editor, layer: u32);
        fn add_layer(self: &mut Editor) -> u32;
        fn set_layer_visible(self: &mut Editor, layer: u32, visible: bool);
        fn set_layer_opacity(self: &mut Editor, layer: u32, opacity: f32);
        fn set_layer_name(self: &mut Editor, layer: u32, name: &str);
        fn move_layer(self: &mut Editor, layer: u32, up: bool) -> bool;
        /// Delete, clear, merge down the active layer (as Mischief does);
        /// false if refused (clear and merge need a visible layer, merge
        /// one below).
        fn delete_active_layer(self: &mut Editor) -> bool;
        /// Moves, turns or scales the active layer by `xf` (output pixels,
        /// for the view `view`); false for a hidden layer.
        fn transform_active_layer(self: &mut Editor, view: Xf, xf: Xf, zoom_scale: f32) -> bool;
        /// Per layer: changes when the layer's thumbnail would.
        fn layer_signatures(self: &Editor) -> Vec<u64>;
        /// A snapshot for rendering these layers' thumbnails, on any thread.
        fn thumbnails(self: &Editor, layers: &[u32]) -> Box<Thumbnails>;
        fn clear_active_layer(self: &mut Editor) -> bool;
        fn clear_canvas(self: &mut Editor) -> bool;
        fn merge_active_layer_down(self: &mut Editor) -> bool;
        /// The visible layers' content in output pixels for the view:
        /// x0, y0, x1, y1 as r, g, b, a (all 0 if there's none).
        fn content_bounds(self: &Editor, view: Xf) -> Rgba;
        /// Selections: `rect` is x, y, w, h in output pixels (y up) for
        /// the view. Copy and cut are false for a hidden layer or an empty
        /// selection.
        fn copy_selection(self: &mut Editor, view: Xf, rect: Rgba) -> bool;
        fn cut_selection(self: &mut Editor, view: Xf, rect: Rgba) -> bool;
        /// The copied selection's width and height (0 if none).
        fn clipboard_width(self: &Editor) -> f32;
        fn clipboard_height(self: &Editor) -> f32;
        /// Pastes onto a new layer with the selection's corner at x, y.
        fn paste(self: &mut Editor, view: Xf, x: f32, y: f32) -> bool;
        /// Moving a selection: cut and paste in place, then placed by `xf`
        /// (output pixels) until the end; dropped if it didn't move.
        fn begin_selection_transform(self: &mut Editor, view: Xf, rect: Rgba) -> bool;
        fn set_selection_transform(self: &mut Editor, xf: Xf, zoom: f32);
        fn end_selection_transform(self: &mut Editor) -> bool;
        fn moving_selection(self: &Editor) -> bool;
        /// Imports a PNG or JPEG file's bytes onto a new layer, centred in
        /// a window of `width` × `height` output pixels (shrunk to fit
        /// 95% of it). Returns the placed centre and size (x, y, w, h in
        /// output pixels). Errors: `too-many-layers`, `unsupported-image`.
        fn import_image(self: &mut Editor, view: Xf, data: &[u8], width: f32, height: f32) -> Result<Rgba>;
        /// Moves or scales the image being placed (centre and size).
        fn place_image(self: &mut Editor, cx: f32, cy: f32, w: f32, h: f32);
        fn finish_placing(self: &mut Editor);
        fn placing_image(self: &Editor) -> bool;
        /// Bumped whenever the embedded images change.
        fn images_revision(self: &Editor) -> u64;
        fn pins(self: &Editor) -> Vec<PinInfo>;
        fn add_pin(self: &mut Editor, name: &str, matrix: Xf) -> bool;
        fn remove_pin(self: &mut Editor, index: usize);

        /// The document's history, for playing it back (see
        /// `wascawy_engine::playback`); valid until the document changes.
        fn playback(self: &Editor) -> Box<Playback>;

        type Playback;
        /// Visible steps of the drawing (strokes, shapes, cuts, pastes,
        /// images, merges, layer moves).
        fn beat_count(self: &Playback) -> usize;
        /// How many of the editor's scene ops draw the first `beat` beats.
        fn ops_at(self: &Playback, beat: usize) -> usize;
        /// The layers as they were after the first `beat` beats.
        fn layers_at(self: &Playback, beat: usize) -> Vec<Layer>;
        /// Display order for playback, bottom first.
        fn order(self: &Playback) -> Vec<u32>;
        /// How many beats show `t` seconds into a playback `total` seconds
        /// long (lead-in, drawing, hold), and when `beat` beats are all
        /// showing.
        fn beat_at(self: &Playback, t: f64, total: f64) -> usize;
        fn time_of(self: &Playback, beat: usize, total: f64) -> f64;
        /// The camera's view `t` seconds into a playback `total` seconds
        /// long, in a window `width` × `height` output pixels: canvas to
        /// output pixels, following the artist or showing the whole
        /// drawing. (Worked out ahead once for each length, size and mode.)
        fn camera_at(self: &mut Playback, t: f64, total: f64, width: f64, height: f64, follow: bool) -> Xf;
        /// The view the camera ends on: `view` in a window `width` ×
        /// `height` output pixels (centred on the same point in others).
        fn set_end_view(self: &mut Playback, view: Xf, width: f64, height: f64);

        type Thumbnails;
        /// Renders the thumbnails (slow for big drawings: use a worker).
        fn render_thumbnails(thumbs: Box<Thumbnails>, width: u32, height: u32) -> Vec<Thumb>;

        type Scene;
        /// Opens an .art file and builds its GPU scene.
        fn open_scene(path: &str) -> Result<Box<Scene>>;
        fn paper(self: &Scene) -> Rgba;
        /// Canvas → output pixels (y up) for the saved view.
        fn view(self: &Scene) -> Xf;
        fn layers(self: &Scene) -> Vec<Layer>;
        /// Display order, bottom first.
        fn order(self: &Scene) -> Vec<u32>;
        fn ops(self: &Scene) -> Vec<Op>;
        fn marker_vertices(self: &Scene) -> &[f32];
        fn chisel_vertices(self: &Scene) -> &[f32];
        fn pencil_vertices(self: &Scene) -> &[f32];
        fn fill_vertices(self: &Scene) -> &[f32];
        fn warnings(self: &Scene) -> Vec<String>;
        fn image_count(self: &Scene) -> usize;
        /// 0 × 0 if the image couldn't be decoded.
        fn image_width(self: &Scene, index: usize) -> u32;
        fn image_height(self: &Scene, index: usize) -> u32;
        /// 8-bit premultiplied RGBA, rows top to bottom.
        fn image_pixels(self: &Scene, index: usize) -> &[u8];
        /// Index of the paper texture image, or -1 for plain colour.
        fn paper_image(self: &Scene) -> i32;
        /// Paper texture passes as (scale, alpha) pairs, flattened.
        fn paper_passes(self: &Scene) -> Vec<f32>;
        fn paper_strength(self: &Scene) -> f32;
    }
}

pub struct Scene(GpuScene);

pub struct Thumbnails(wascawy_engine::thumbnail::Thumbnails);

fn render_thumbnails(thumbs: Box<Thumbnails>, width: u32, height: u32) -> Vec<ffi::Thumb> {
    thumbs
        .0
        .render(width as usize, height as usize)
        .into_iter()
        .map(|(layer, img)| ffi::Thumb {
            layer,
            rgba: img.pixels.iter().flat_map(|p| [p.r, p.g, p.b, p.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect(),
        })
        .collect()
}

pub struct Editor(editor::Editor);

pub struct Playback(wascawy_engine::playback::Playback, Option<((f64, f64, f64, bool), wascawy_engine::playback::Camera)>);

impl Playback {
    fn beat_count(&self) -> usize {
        self.0.beats().len()
    }

    fn ops_at(&self, beat: usize) -> usize {
        self.0.ops_at(beat)
    }

    fn layers_at(&self, beat: usize) -> Vec<ffi::Layer> {
        self.0.layers_at(beat).iter().map(ffi_layer).collect()
    }

    fn order(&self) -> Vec<u32> {
        self.0.order().to_vec()
    }

    fn beat_at(&self, t: f64, total: f64) -> usize {
        self.0.beat_at(t, total)
    }

    fn time_of(&self, beat: usize, total: f64) -> f64 {
        self.0.time_of(beat, total)
    }

    fn camera_at(&mut self, t: f64, total: f64, width: f64, height: f64, follow: bool) -> ffi::Xf {
        let key = (total, width, height, follow);
        let camera = match &mut self.1 {
            Some((k, c)) if *k == key => c,
            slot => &mut slot.insert((key, self.0.camera(total, (width, height), follow))).1,
        };
        xf(&camera.at(t))
    }

    fn set_end_view(&mut self, view: ffi::Xf, width: f64, height: f64) {
        self.0.set_end_view(affine(&view), (width, height));
        self.1 = None;
    }
}

fn shape(kind: u8, v: &[f32]) -> Option<editor::Shape> {
    use editor::Shape;
    let points = || -> Vec<Sample> { v.as_chunks::<3>().0.iter().map(|&[x, y, pressure]| Sample { x, y, pressure }).collect() };
    let box4 = || (v.len() >= 4).then(|| (v[0], v[1], v[2], v[3], v.get(4).copied().unwrap_or(0.0)));
    match kind {
        0 => {
            let p = points();
            (p.len() >= 2).then(|| Shape::Line([p[0], p[p.len() - 1]]))
        }
        1 | 2 => {
            let points = points();
            (points.len() >= 2).then_some(Shape::Polyline { points, closed: kind == 2 })
        }
        3 => box4().map(|(cx, cy, w, h, angle)| Shape::Rect { cx, cy, w, h, angle }),
        4 => box4().map(|(cx, cy, w, h, angle)| Shape::Ellipse { cx, cy, w, h, angle }),
        _ => None,
    }
}

fn affine(x: &ffi::Xf) -> Affine {
    Affine { a: x.a, b: x.b, c: x.c, d: x.d, tx: x.tx, ty: x.ty }
}

fn tool_from(t: &ffi::ToolSettings) -> Tool {
    Tool {
        kind: t.kind,
        color: art_format::Rgb { r: t.r, g: t.g, b: t.b },
        settings: art_format::PenSettings {
            noise: t.noise,
            size: t.size,
            size_min: t.size_min,
            opacity: t.opacity,
            opacity_min: t.opacity_min,
        },
        eraser: t.eraser,
    }
}

fn brush_preview(tool: ffi::ToolSettings, width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let (w, h) = (width.clamp(1, 2048) as usize, height.clamp(1, 2048) as usize);
    editor::brush_preview(tool_from(&tool), w, h, art_format::Rgb { r, g, b }).to_rgba8()
}

fn pressure_curve_table(points: &[f32]) -> Vec<f32> {
    wascawy_engine::pressure::PressureCurve::from_flat(points).table()
}

fn pressure_curve_points(points: &[f32]) -> Vec<f32> {
    wascawy_engine::pressure::PressureCurve::from_flat(points).points().iter().flat_map(|&(x, y)| [x, y]).collect()
}

fn map_pressure(table: &[f32], p: f32) -> f32 {
    wascawy_engine::pressure::map_with_table(table, p)
}

fn new_editor() -> Box<Editor> {
    Box::new(Editor(editor::Editor::new()))
}

fn open_editor(path: &str) -> Result<Box<Editor>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    editor_from_bytes(&bytes).map_err(|e| format!("{path}: {e}"))
}

fn editor_from_bytes(bytes: &[u8]) -> Result<Box<Editor>, String> {
    guarded(|| editor::Editor::from_bytes(bytes).map(|e| Box::new(Editor(e))).map_err(|e| open_error(&e)))
}

/// An .art file that couldn't be read, as `"<code>: <details>"`.
fn open_error(e: &art_format::Error) -> String {
    let code = match e {
        art_format::Error::BadMagic(_) => "not-art",
        art_format::Error::UnknownVersion(_) => "unknown-version",
        _ => "damaged",
    };
    format!("{code}: {e}")
}

/// Runs `f`, turning a panic into an error. A panic in a bridge function
/// aborts the app, so opening a file (the untrusted input) can fail
/// instead; the half-built document is dropped.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let why = panic.downcast_ref::<&str>().copied().or(panic.downcast_ref::<String>().map(String::as_str)).unwrap_or("unknown error");
        Err(format!("damaged: couldn't read the file ({why})"))
    })
}

impl Editor {
    fn save_bytes(&mut self, view: ffi::Xf) -> Vec<u8> {
        self.0.to_bytes(&affine(&view))
    }
    fn selection_bytes(&self, view: ffi::Xf, rect: ffi::Rgba) -> Vec<u8> {
        let view = affine(&view);
        match self.0.selection_document(&view, [rect.r, rect.g, rect.b, rect.a]) {
            Some(mut doc) => doc.to_bytes(&view),
            None => Vec::new(),
        }
    }
    fn saved_view(&self) -> ffi::Xf {
        xf(&Affine::from_matrix(&self.0.document().view_matrix))
    }
    fn revision(&self) -> u64 {
        self.0.revision()
    }
    fn live_revision(&self) -> u64 {
        self.0.live_revision()
    }
    fn document_snapshot(&self) -> Box<Scene> {
        Box::new(Scene(self.0.scene().without_geometry()))
    }
    fn take_sync(&mut self) -> ffi::SyncLens {
        let [ops, marker, chisel, pencil, fill] = self.0.take_sync();
        ffi::SyncLens { ops, marker, chisel, pencil, fill }
    }
    fn ops_from(&self, from: usize) -> Vec<ffi::Op> {
        let scene = self.0.scene();
        ffi_ops(scene.ops.get(from..).unwrap_or(&[]), scene.images.len())
    }
    fn scene_marker(&self) -> &[f32] {
        &self.0.scene().marker
    }
    fn scene_chisel(&self) -> &[f32] {
        &self.0.scene().chisel
    }
    fn scene_pencil(&self) -> &[f32] {
        &self.0.scene().pencil
    }
    fn scene_fill(&self) -> &[f32] {
        &self.0.scene().fill
    }
    fn scene_layers(&self) -> Vec<ffi::Layer> {
        layers_of(self.0.scene())
    }
    fn scene_order(&self) -> Vec<u32> {
        self.0.scene().order.clone()
    }

    fn playback(&self) -> Box<Playback> {
        Box::new(Playback(self.0.playback(), None))
    }
    fn snapshot(&self) -> Box<Scene> {
        Box::new(Scene(self.0.scene().clone()))
    }
    fn live_snapshot(&self) -> Box<Scene> {
        Box::new(Scene(self.0.live_scene().clone()))
    }
    fn editor_warnings(&self) -> Vec<String> {
        self.0.scene().warnings.clone()
    }
    fn begin_stroke(&mut self, view: ffi::Xf, x: f32, y: f32, pressure: f32) {
        self.0.begin_stroke(&affine(&view), Sample { x, y, pressure });
    }
    fn add_sample(&mut self, x: f32, y: f32, pressure: f32) {
        self.0.add_sample(Sample { x, y, pressure });
    }
    fn set_live_shape(&mut self, view: ffi::Xf, kind: u8, values: &[f32]) {
        let shape = shape(kind, values);
        self.0.set_live_shape(&affine(&view), shape.as_ref());
    }
    fn clear_live_shape(&mut self) {
        self.0.set_live_shape(&Affine::IDENTITY, None);
    }
    fn add_shape(&mut self, view: ffi::Xf, kind: u8, values: &[f32]) {
        if let Some(shape) = shape(kind, values) {
            self.0.add_shape(&affine(&view), &shape);
        }
    }
    fn end_stroke(&mut self) {
        self.0.end_stroke();
    }
    fn cancel_stroke(&mut self) {
        self.0.cancel_stroke();
    }
    fn undo(&mut self) -> bool {
        self.0.undo()
    }
    fn can_undo(&self) -> bool {
        self.0.can_undo()
    }
    fn tool(&self) -> ffi::ToolSettings {
        let t = self.0.tool();
        ffi::ToolSettings {
            kind: t.kind,
            r: t.color.r,
            g: t.color.g,
            b: t.color.b,
            size: t.settings.size,
            size_min: t.settings.size_min,
            opacity: t.settings.opacity,
            opacity_min: t.settings.opacity_min,
            noise: t.settings.noise,
            eraser: t.eraser,
        }
    }
    fn set_tool(&mut self, t: ffi::ToolSettings) {
        self.0.set_tool(tool_from(&t));
    }
    fn redo(&mut self) -> bool {
        self.0.redo()
    }
    fn can_redo(&self) -> bool {
        self.0.can_redo()
    }
    fn layer_infos(&self) -> Vec<ffi::LayerInfo> {
        self.0
            .layers()
            .into_iter()
            .map(|l| ffi::LayerInfo { index: l.index, name: l.name, visible: l.visible, opacity: l.opacity })
            .collect()
    }
    fn layer_order(&self) -> Vec<u32> {
        self.0.layer_order().to_vec()
    }
    fn active_layer(&self) -> u32 {
        self.0.active_layer()
    }
    fn set_active_layer(&mut self, layer: u32) {
        self.0.set_active_layer(layer);
    }
    fn add_layer(&mut self) -> u32 {
        self.0.add_layer()
    }
    fn set_layer_visible(&mut self, layer: u32, visible: bool) {
        self.0.set_layer_visible(layer, visible);
    }
    fn set_layer_opacity(&mut self, layer: u32, opacity: f32) {
        self.0.set_layer_opacity(layer, opacity);
    }
    fn set_layer_name(&mut self, layer: u32, name: &str) {
        self.0.set_layer_name(layer, name);
    }
    fn move_layer(&mut self, layer: u32, up: bool) -> bool {
        self.0.move_layer(layer, up)
    }
    fn delete_active_layer(&mut self) -> bool {
        self.0.delete_active_layer()
    }
    fn transform_active_layer(&mut self, view: ffi::Xf, xf: ffi::Xf, zoom_scale: f32) -> bool {
        self.0.transform_active_layer(&affine(&view), &affine(&xf), zoom_scale)
    }
    fn layer_signatures(&self) -> Vec<u64> {
        self.0.layer_signatures()
    }
    fn thumbnails(&self, layers: &[u32]) -> Box<Thumbnails> {
        Box::new(Thumbnails(self.0.thumbnails(layers)))
    }
    fn clear_active_layer(&mut self) -> bool {
        self.0.clear_active_layer()
    }
    fn clear_canvas(&mut self) -> bool {
        self.0.clear_canvas()
    }
    fn merge_active_layer_down(&mut self) -> bool {
        self.0.merge_active_layer_down()
    }
    fn content_bounds(&self, view: ffi::Xf) -> ffi::Rgba {
        let [r, g, b, a] = self.0.content_bounds(&affine(&view)).map_or([0.0; 4], |b| b.map(|v| v as f32));
        ffi::Rgba { r, g, b, a }
    }
    fn copy_selection(&mut self, view: ffi::Xf, rect: ffi::Rgba) -> bool {
        self.0.copy_selection(&affine(&view), [rect.r, rect.g, rect.b, rect.a])
    }
    fn cut_selection(&mut self, view: ffi::Xf, rect: ffi::Rgba) -> bool {
        self.0.cut_selection(&affine(&view), [rect.r, rect.g, rect.b, rect.a])
    }
    fn clipboard_width(&self) -> f32 {
        self.0.clipboard_size().map_or(0.0, |s| s.0)
    }
    fn clipboard_height(&self) -> f32 {
        self.0.clipboard_size().map_or(0.0, |s| s.1)
    }
    fn paste(&mut self, view: ffi::Xf, x: f32, y: f32) -> bool {
        self.0.paste(&affine(&view), (x, y))
    }
    fn begin_selection_transform(&mut self, view: ffi::Xf, rect: ffi::Rgba) -> bool {
        self.0.begin_selection_transform(&affine(&view), [rect.r, rect.g, rect.b, rect.a])
    }
    fn set_selection_transform(&mut self, xf: ffi::Xf, zoom: f32) {
        self.0.set_selection_transform(&affine(&xf), zoom)
    }
    fn end_selection_transform(&mut self) -> bool {
        self.0.end_selection_transform()
    }
    fn moving_selection(&self) -> bool {
        self.0.moving_selection()
    }
    fn import_image(&mut self, view: ffi::Xf, data: &[u8], width: f32, height: f32) -> Result<ffi::Rgba, String> {
        use wascawy_engine::editor::ImportError;
        match self.0.import_image(&affine(&view), data.to_vec(), (width, height)) {
            Ok([r, g, b, a]) => Ok(ffi::Rgba { r, g, b, a }),
            Err(ImportError::TooManyLayers) => Err("too-many-layers".into()),
            Err(ImportError::Unsupported) => Err("unsupported-image".into()),
        }
    }
    fn place_image(&mut self, cx: f32, cy: f32, w: f32, h: f32) {
        self.0.place_image((cx, cy), (w, h))
    }
    fn finish_placing(&mut self) {
        self.0.finish_placing()
    }
    fn placing_image(&self) -> bool {
        self.0.placing_image()
    }
    fn images_revision(&self) -> u64 {
        self.0.images_revision()
    }
    fn pins(&self) -> Vec<ffi::PinInfo> {
        self.0.pins().iter().map(|p| ffi::PinInfo { name: p.name.clone(), matrix: xf(&Affine::from_matrix(&p.matrix)) }).collect()
    }
    fn add_pin(&mut self, name: &str, matrix: ffi::Xf) -> bool {
        self.0.add_pin(name, editor::to_matrix(&affine(&matrix)))
    }
    fn remove_pin(&mut self, index: usize) {
        self.0.remove_pin(index);
    }
    fn set_smoothing(&mut self, passes: u32) {
        self.0.set_smoothing(passes);
    }
}

/// Converts GPU ops for C++.
/// `images`: how many document images come before the scene's rasters.
fn ffi_ops(ops: &[GpuOp], images: usize) -> Vec<ffi::Op> {
    let blank = ffi::Op {
        kind: 0,
        layer: 0,
        brush: 0,
        eraser: false,
        color: ffi::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
        size: 0.0,
        size_ratio: 1.0,
        opacity_ratio: 1.0,
        noise: 0.0,
        strong: true,
        first: 0,
        count: 0,
        nib_scale: 1.0,
        geom_to_layer: xf(&Affine::IDENTITY),
        has_clip: false,
        clip: ffi::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
        from: 0,
        opacity_src: 1.0,
        opacity_dst: 1.0,
        bounds: ffi::Rgba { r: f32::MIN, g: f32::MIN, b: f32::MAX, a: f32::MAX },
    };
    ops.iter()
        .map(|op| match op {
            GpuOp::Stroke(s) => {
                let [r, g, b, a] = s.color;
                let clip = s.clip.unwrap_or_default();
                ffi::Op {
                    kind: 0,
                    layer: s.layer,
                    brush: match s.brush {
                        Brush::Marker => 0,
                        Brush::Pencil => 1,
                        Brush::Chisel => 2,
                    },
                    eraser: s.eraser,
                    color: ffi::Rgba { r, g, b, a },
                    size: s.size,
                    size_ratio: s.size_ratio,
                    opacity_ratio: s.opacity_ratio,
                    noise: s.noise,
                    strong: s.strong,
                    first: s.first,
                    count: s.count,
                    nib_scale: s.nib_scale,
                    geom_to_layer: xf(&s.geom_to_layer),
                    has_clip: s.clip.is_some(),
                    clip: ffi::Rgba { r: clip[0], g: clip[1], b: clip[2], a: clip[3] },
                    bounds: ffi::Rgba { r: s.bounds[0], g: s.bounds[1], b: s.bounds[2], a: s.bounds[3] },
                    ..blank
                }
            }
            GpuOp::Clear { layer, first } => ffi::Op { kind: 1, layer: *layer, first: *first, count: 6, ..blank },
            GpuOp::Image { layer, image, to_layer } => {
                ffi::Op {
                    kind: 3,
                    layer: *layer,
                    from: *image,
                    count: 6,
                    geom_to_layer: xf(to_layer),
                    // Geom units are the image's (u, v).
                    bounds: ffi::Rgba { r: 0.0, g: 0.0, b: 1.0, a: 1.0 },
                    ..blank
                }
            }
            GpuOp::Raster { layer, raster, to_layer } => ffi::Op {
                kind: 3,
                layer: *layer,
                from: images as u32 + *raster,
                count: 6,
                geom_to_layer: xf(to_layer),
                bounds: ffi::Rgba { r: 0.0, g: 0.0, b: 1.0, a: 1.0 },
                ..blank
            },
            GpuOp::PasteBegin { layer } => ffi::Op { kind: 4, layer: *layer, ..blank },
            GpuOp::PasteEnd { layer, first } => ffi::Op { kind: 5, layer: *layer, first: *first, count: 6, ..blank },
            GpuOp::Merge { into, from, opacity_src, opacity_dst } => {
                ffi::Op { kind: 2, layer: *into, from: *from, opacity_src: *opacity_src, opacity_dst: *opacity_dst, ..blank }
            }
        })
        .collect()
}

fn layers_of(scene: &GpuScene) -> Vec<ffi::Layer> {
    scene.layers.iter().map(ffi_layer).collect()
}

fn ffi_layer(l: &gpu::GpuLayer) -> ffi::Layer {
    ffi::Layer { visible: l.visible, opacity: l.opacity, matrix: xf(&l.matrix) }
}

fn xf(a: &Affine) -> ffi::Xf {
    ffi::Xf { a: a.a, b: a.b, c: a.c, d: a.d, tx: a.tx, ty: a.ty }
}

fn open_scene(path: &str) -> Result<Box<Scene>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    guarded(|| {
        let doc = art_format::parse(&bytes).map_err(|e| open_error(&e))?.document;
        let replay = wascawy_engine::replay::replay(&doc);
        let px_per_unit = Affine::from_matrix(&doc.view_matrix).scale();
        Ok(Box::new(Scene(gpu::build(&doc, &replay, px_per_unit))))
    })
    .map_err(|e| format!("{path}: {e}"))
}

impl Scene {
    fn paper(&self) -> ffi::Rgba {
        let [r, g, b] = self.0.paper;
        ffi::Rgba { r, g, b, a: 1.0 }
    }

    fn view(&self) -> ffi::Xf {
        xf(&self.0.view.unwrap_or(Affine::IDENTITY))
    }

    fn layers(&self) -> Vec<ffi::Layer> {
        layers_of(&self.0)
    }

    fn order(&self) -> Vec<u32> {
        self.0.order.clone()
    }

    fn ops(&self) -> Vec<ffi::Op> {
        ffi_ops(&self.0.ops, self.0.images.len())
    }

    fn marker_vertices(&self) -> &[f32] {
        &self.0.marker
    }
    fn chisel_vertices(&self) -> &[f32] {
        &self.0.chisel
    }
    fn pencil_vertices(&self) -> &[f32] {
        &self.0.pencil
    }
    fn fill_vertices(&self) -> &[f32] {
        &self.0.fill
    }
    fn warnings(&self) -> Vec<String> {
        self.0.warnings.clone()
    }
    /// Document images, then images of sketches.
    fn image_count(&self) -> usize {
        self.0.images.len() + self.0.rasters.len()
    }
    fn image_width(&self, index: usize) -> u32 {
        self.image(index).map_or(0, |i| i.width)
    }
    fn image_height(&self, index: usize) -> u32 {
        self.image(index).map_or(0, |i| i.height)
    }
    fn image_pixels(&self, index: usize) -> &[u8] {
        self.image(index).map_or(&[], |i| &i.rgba)
    }
    fn image(&self, index: usize) -> Option<&gpu::GpuImage> {
        match index.checked_sub(self.0.images.len()) {
            None => self.0.images[index].as_ref(),
            Some(r) => self.0.rasters.get(r),
        }
    }
    fn paper_image(&self) -> i32 {
        self.0.paper_texture.as_ref().map_or(-1, |p| p.image as i32)
    }
    fn paper_passes(&self) -> Vec<f32> {
        self.0.paper_texture.as_ref().map_or(Vec::new(), |p| p.passes.iter().flat_map(|&(s, a)| [s, a]).collect())
    }
    fn paper_strength(&self) -> f32 {
        self.0.paper_texture.as_ref().map_or(1.0, |p| p.strength)
    }
}

// The app opens documents on a worker thread and hands the editor to the UI
// thread, so it must stay `Send`.
const _: () = {
    const fn send<T: Send>() {}
    send::<Editor>();
    send::<Thumbnails>();
};
