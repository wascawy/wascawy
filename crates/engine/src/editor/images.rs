// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Mischief's Import Image (`_appProcessImportImage`): the file is
//! embedded in the document and drawn on a new layer by action `0x07`,
//! centred in the window at its own size, or shrunk to fit 95% of the
//! window. Mischief then lets it be moved and scaled (its place-image
//! mode, 14), changing that action until it's done.

use super::*;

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

impl Editor {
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
        self.cache.sync_layers(&self.art.document);
        let image_id = self.art.document.images.len() as u32;
        self.art.document.images.push(art_format::Image { kind, data });
        self.cache.scene.images.push(Some(decoded));
        self.images_revision += 1;
        // Pen state as for a stroke (the new layer has none yet).
        let actions = self.pen_actions(&self.input_to_layer(canvas_to_output));
        self.art.document.actions.extend(actions);
        self.cache.extend(&self.art.document, from);
        // The scene before the image, to redraw it as it moves.
        let scene = self.cache.scene.lens();
        let action = self.art.document.actions.len();
        let kind = ActionKind::DrawImage { dst_center: [cx, cy], dst_size: [w, h], unknown: 0, src_size, image_id };
        self.art.document.actions.push(Action { layer: self.active_layer, kind });
        self.cache.extend(&self.art.document, action);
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
        self.cache.truncate(lens);
        self.cache.extend(&self.art.document, action);
    }

    /// Ends placing an image (it stays where it is).
    pub fn finish_placing(&mut self) {
        self.placing = None;
    }

    /// Whether an imported image is being placed.
    pub fn placing_image(&self) -> bool {
        self.placing.is_some()
    }

    /// Bumped whenever the document's embedded images change, or the
    /// scene gains an image of a sketch (the renderer uploads them again).
    pub fn images_revision(&self) -> u64 {
        // Both only grow while the scene lives (opening makes a new editor).
        self.images_revision + self.cache.scene.rasters.len() as u64
    }
}
