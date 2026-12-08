// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Mischief's rectangle selection (docs/re-notes.md, "Selections"): the
//! selection is a rectangle in output pixels. Copying keeps the active
//! layer's drawings that touch it in a sketch layer, outside the
//! document; pasting adds that sketch layer to the document and a paste
//! action that draws it clipped to the selection. Cutting also clears
//! the selection; moving a selection is a cut and a paste in place whose
//! placement then follows the pointer.

use super::*;

/// A copied selection: what pasting draws, like Mischief's sketch layer.
#[derive(Debug, Clone)]
pub(super) struct Clipboard {
    /// The sketch layer's log: the copied drawings with their pen state.
    pub(super) actions: Vec<ActionKind>,
    /// The copied layer's matrix and zoom, which the sketch layer keeps.
    pub(super) matrix: Matrix,
    pub(super) zoom: f32,
    /// The selection, `[x, y, w, h]` in output pixels (y up).
    pub(super) selection: [f32; 4],
    /// The paste's clip, `[x, y, w, h]` in the paste's own frame, which
    /// `base` maps to output pixels as copied. For a plain copy that is
    /// the selection, and `base` is the identity.
    pub(super) rect: [f32; 4],
    pub(super) base: Affine,
    /// Sketch content → the paste's frame (the paste's `matrix1`): the
    /// view when copied, for a plain copy.
    pub(super) view: Affine,
    /// Its sketch layer in this document, once pasted.
    pub(super) sketch_layer: Option<u32>,
}

/// A selection being moved: the paste action that places it, and the
/// scene before that paste's ops, to replace them as it moves.
#[derive(Debug, Clone)]
pub(super) struct Moving {
    pub(super) action: usize,
    pub(super) scene: SceneLens,
    pub(super) moved: bool,
    /// The paste's frame → output pixels before it moves.
    pub(super) base: Affine,
}

#[cfg(test)]
fn reuse_disabled() -> bool {
    NO_REUSE.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn reuse_disabled() -> bool {
    false
}

impl Editor {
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
        out.cache.rebuild(&out.art.document);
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
        self.cache.extend(&self.art.document, from);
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
        self.cache.sync_layers(&self.art.document);
        self.push_paste(canvas_to_output, &place);
        self.cache.extend(&self.art.document, from);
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
        self.cache.extend(&self.art.document, from);
        let action = self.art.document.actions.len();
        let scene = self.cache.scene.lens();
        let from = self.art.document.actions.len();
        self.push_paste(canvas_to_output, &Affine::IDENTITY);
        let action = (action..self.art.document.actions.len())
            .find(|&i| matches!(self.art.document.actions[i].kind, ActionKind::Paste { .. }))
            .expect("pasted");
        self.cache.extend(&self.art.document, from);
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
        self.cache.truncate(lens);
        self.cache.extend(&self.art.document, action);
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
                let Some(content) = self.cache.sketch.get(from) else {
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
        let Some(content) = self.cache.sketch.get(&layer) else { return NO_BOUNDS };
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
                self.cache.add_sketch(&self.art.document, &sk);
                self.art.document.sketch_layers.push(sk);
                self.clipboard.as_mut().expect("clipboard").sketch_layer = Some(index);
                self.cache.sync_layers(&self.art.document);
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
        if self.cache.replayer.transform() == transform && self.cache.written.get(&layer).is_some_and(|w| w.transform == Some(transform)) {
            return Vec::new();
        }
        vec![Action { layer, kind: ActionKind::PenTransform { matrix: transform.0, zoom: transform.1 } }]
    }
}
