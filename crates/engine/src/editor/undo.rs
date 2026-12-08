// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Undo and redo. Each undoable step saves the state before it; strokes
//! and new layers only append, so undo truncates back to it.

use super::*;

/// The state before an undoable step. Strokes and new layers only append,
/// so undo truncates back to it.
///
/// Visibility, opacity and names are changed outside undo (as in
/// Mischief), so of the layer properties, undo puts back only those its
/// own step changed (`props`). Every change to the display order is an
/// undoable step, so undo restores it whole.
pub(super) struct Step {
    pub(super) actions: usize,
    pub(super) layers: usize,
    pub(super) order: Vec<u32>,
    pub(super) active_layer: u32,
    pub(super) scene: SceneMark,
    /// Sketch layers (pastes add them).
    pub(super) sketches: usize,
    /// Embedded images (imports add them).
    pub(super) images: usize,
    /// Layer properties the step changes, as they were before it.
    pub(super) props: LayerProps,
}

/// Layer properties an undoable step changed, to put back.
#[derive(Debug, Default)]
pub(super) struct LayerProps {
    /// Every layer's matrix and zoom, for steps that change them (clear,
    /// layer transform). Only undoable steps change them, so restoring all
    /// of them undoes just the step.
    pub(super) transforms: Option<Vec<(Matrix, f32)>>,
    /// A layer's opacity, for a merge (which sets the lower layer's to 1).
    pub(super) opacity: Option<(u32, f32)>,
}

/// What an undo removed, to put back.
pub(super) struct Redo {
    pub(super) actions: Vec<Action>,
    pub(super) layers: Vec<Layer>,
    pub(super) sketches: Vec<SketchLayer>,
    pub(super) images: Vec<art_format::Image>,
    pub(super) gpu_images: Vec<Option<gpu::GpuImage>>,
    pub(super) order: Vec<u32>,
    pub(super) active_layer: u32,
    pub(super) props: LayerProps,
}

impl Editor {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn step_here(&self) -> Step {
        let d = &self.art.document;
        Step {
            actions: d.actions.len(),
            layers: d.layers.len(),
            order: d.layer_order.clone(),
            active_layer: self.active_layer,
            scene: self.cache.mark(),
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
    pub(super) fn checkpoint_with_transforms(&mut self) {
        let mut step = self.step_here();
        step.props.transforms = Some(self.layer_transforms());
        self.undo.push(step);
        self.redo.clear();
    }

    pub(super) fn checkpoint(&mut self) {
        let step = self.step_here();
        self.undo.push(step);
        self.redo.clear();
    }

    /// Undoes the last stroke or new layer from this session.
    pub fn undo(&mut self) -> bool {
        let Some(mut step) = self.undo.pop() else { return false };
        let props_after = self.swap_layer_props(std::mem::take(&mut step.props));
        self.moving = None;
        self.placing = None;
        let d = &mut self.art.document;
        let images = d.images.split_off(step.images.min(d.images.len()));
        let gpu_images = self.cache.scene.images.split_off(step.images.min(self.cache.scene.images.len()));
        if !images.is_empty() {
            self.images_revision += 1;
        }
        let sketches = d.sketch_layers.split_off(step.sketches.min(d.sketch_layers.len()));
        for sk in &sketches {
            self.cache.sketch.remove(&sk.layer);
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
        self.cache.restore(step.scene);
        self.cache.sync_layers(&self.art.document);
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
            self.cache.scene.images.extend(r.gpu_images);
            self.images_revision += 1;
        }
        for sk in r.sketches {
            self.cache.add_sketch(&self.art.document, &sk);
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
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, from);
        true
    }
}
