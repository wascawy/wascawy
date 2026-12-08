// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Layer commands, as Mischief does them: adding, showing, naming,
//! reordering, deleting, clearing, merging and transforming layers.

use super::*;

/// A layer as the layers panel shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerInfo {
    pub index: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
}

/// The most of `name` a 256-byte, NUL-terminated name field holds: up to
/// 255 bytes, cut between characters (code review finding 10).
fn fit_layer_name(name: &str) -> &str {
    &name[..name.floor_char_boundary(255)]
}

/// A 256-byte layer name field.
pub(super) fn layer_name_bytes(name: &str) -> Vec<u8> {
    let mut b = fit_layer_name(name).as_bytes().to_vec();
    b.resize(256, 0);
    b
}

/// The width of the cut that clears a whole layer (see
/// `Editor::clear_active_layer`).
pub(super) const CLEAR_SIZE: f32 = 2.0e7;

#[cfg(test)]
thread_local! {
    /// Tests turn paste reuse off to compare with plain nesting.
    pub(super) static NO_REUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Editor {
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

    /// Adds a layer above the active one, like Mischief: a new layer entry
    /// and an add-layer action. Returns its index.
    pub fn add_layer(&mut self) -> u32 {
        self.checkpoint();
        let index = self.push_layer();
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, self.art.document.actions.len() - 1);
        index
    }

    /// `add_layer` without the undo step or scene update.
    pub(super) fn push_layer(&mut self) -> u32 {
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
            if let Some(g) = self.cache.scene.layers.get_mut(layer as usize) {
                g.visible = visible;
            }
            self.cache.changed();
        }
    }

    pub fn set_layer_opacity(&mut self, layer: u32, opacity: f32) {
        if let Some(l) = self.art.document.layers.get_mut(layer as usize) {
            l.opacity = opacity.clamp(0.0, 1.0);
            if let Some(g) = self.cache.scene.layers.get_mut(layer as usize) {
                g.opacity = l.opacity;
            }
            self.cache.changed();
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
        self.cache.scene.order = order.clone();
        self.cache.changed();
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
        self.cache.sync_layers(&self.art.document);
        self.cache.changed();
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
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, from);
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
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, from);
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
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, self.art.document.actions.len() - 1);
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
        self.cache.sync_layers(&self.art.document);
        self.cache.extend(&self.art.document, self.art.document.actions.len() - 1);
        true
    }
}
