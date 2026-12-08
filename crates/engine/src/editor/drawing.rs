// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Drawing strokes and shapes, and the pen-state actions written before
//! them, the way Mischief records them (see the module docs).

use super::*;

pub(super) struct LiveStroke {
    pub(super) raw: Vec<Sample>,
    /// Input pixels → layer (the pen transform).
    pub(super) input_to_layer: Affine,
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

impl Editor {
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

    pub(super) fn smoothed(&self, raw: &[Sample]) -> Vec<Sample> {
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
        self.cache.extend(&self.art.document, from);
    }

    /// The pen-state actions a drawing through `input_to_layer` on the
    /// active layer needs first (transform, settings, colour, eraser):
    /// those that differ from the pen the log replays with, which is one
    /// for all layers (as in Mischief), and those the log hasn't set since
    /// the layer was added (Mischief writes the whole pen state again for a
    /// new layer).
    pub(super) fn pen_actions(&self, input_to_layer: &Affine) -> Vec<Action> {
        let layer = self.active_layer;
        let transform = (to_matrix(input_to_layer), input_to_layer.scale() as f32);
        let settings = (self.tool.kind, self.tool.settings);
        let (color, eraser) = (self.tool.color, self.tool.eraser);
        let written = self.cache.written.get(&layer).cloned().unwrap_or_default();
        let pen = self.cache.replayer.pen();
        let mut out = Vec::new();
        let mut push = |kind| out.push(Action { layer, kind });
        if written.transform != Some(transform) || self.cache.replayer.transform() != transform {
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
    pub(super) fn input_to_layer(&self, canvas_to_output: &Affine) -> Affine {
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
            let mut replayer = self.cache.replayer.clone();
            let mut out = Replay::default();
            let base = self.art.document.actions.len();
            for (i, a) in self.shape_actions(canvas_to_output, shape).iter().enumerate() {
                replayer.step(base + i, a, &mut out);
            }
            for op in &out.ops {
                gpu::add_op(&mut scene, op, &self.cache.sketch, self.cache.px_per_unit);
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
        self.cache.extend(&self.art.document, from);
    }

    pub fn cancel_stroke(&mut self) {
        self.live = None;
        self.live_scene = GpuScene::default();
        self.live_revision += 1;
    }
}
