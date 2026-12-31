// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Playback of a drawing as it was made: the action log, a step ("beat")
//! at a time, drawn as a prefix of the document's GPU scene. Nothing is
//! rebuilt, so going to any point costs only drawing.
//!
//! What the log doesn't record comes from the document as it is now:
//! layer visibility, names, the display order and the paper. Hidden
//! layers stay hidden. What it does record is put back as it was at each
//! point:
//! - Layer transforms: action `0x0d` holds the layer's matrix *before*
//!   the move, so a layer's matrix at a point is the one its next
//!   transform recorded, or the header's if none follows. (Clearing a
//!   layer also resets its matrix without a record; before a clear the
//!   matrix after it is used.)
//! - Merges: the merged layer leaves the display order, so until its merge
//!   it's put back just above the layer it merges into, at the opacity the
//!   merge recorded; the layer below shows at its recorded opacity too.
//!
//! Layers that were deleted leave no record (Mischief drops their actions
//! when saving), so they're never shown.

use art_format::{ActionKind, Document};

use crate::affine::Affine;
use crate::gpu::{GpuLayer, GpuScene};

/// One visible step of the drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// Its action in the log.
    pub action: usize,
    /// How many of the scene's ops draw everything up to and including it.
    pub ops_end: usize,
}

#[derive(Debug, Clone)]
struct Merge {
    action: usize,
    into: u32,
    from: u32,
    opacity_src: f32,
    opacity_dst: f32,
}

/// A document's history, for playing it back over its scene.
#[derive(Debug, Clone)]
pub struct Playback {
    beats: Vec<Beat>,
    /// The layers now (visibility, opacity and matrix).
    layers: Vec<GpuLayer>,
    /// The display order, merged layers put back (bottom first).
    order: Vec<u32>,
    /// Per layer: (action, matrix before it) for each layer transform.
    transforms: Vec<Vec<(usize, Affine)>>,
    merges: Vec<Merge>,
}

impl Playback {
    /// The history of `doc`, whose scene is `scene` (tagged with its
    /// actions, see `GpuScene::op_actions`).
    pub fn new(doc: &Document, scene: &GpuScene) -> Self {
        let mut beats = Vec::new();
        let mut transforms = vec![Vec::new(); scene.layers.len()];
        let mut merges = Vec::new();
        let mut next_op = 0;
        for (i, a) in doc.actions.iter().enumerate() {
            let start = next_op;
            while next_op < scene.op_actions.len() && scene.op_actions[next_op] as usize <= i {
                next_op += 1;
            }
            let mut visible = next_op > start;
            match &a.kind {
                ActionKind::LayerTransform { matrix, .. } => {
                    if let Some(t) = transforms.get_mut(a.layer as usize) {
                        t.push((i, Affine::from_matrix(matrix)));
                        visible = true;
                    }
                }
                ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, .. } => {
                    merges.push(Merge { action: i, into: a.layer, from: *from_layer, opacity_src: *opacity_src, opacity_dst: *opacity_dst })
                }
                _ => {}
            }
            if visible {
                beats.push(Beat { action: i, ops_end: next_op });
            }
        }

        // Put merged layers back, latest merge first, so a layer merged into
        // one that was itself merged later finds that one already there.
        let mut order = scene.order.clone();
        for m in merges.iter().rev() {
            if order.contains(&m.from) || m.from as usize >= scene.layers.len() {
                continue;
            }
            if let Some(p) = order.iter().position(|&l| l == m.into) {
                order.insert(p + 1, m.from);
            }
        }
        Playback { beats, layers: scene.layers.clone(), order, transforms, merges }
    }

    pub fn beats(&self) -> &[Beat] {
        &self.beats
    }

    /// The scene ops that draw the first `beat` beats (all of them past the
    /// end).
    pub fn ops_at(&self, beat: usize) -> usize {
        match beat.min(self.beats.len()) {
            0 => 0,
            n => self.beats[n - 1].ops_end,
        }
    }

    /// The layers as they were after the first `beat` beats.
    pub fn layers_at(&self, beat: usize) -> Vec<GpuLayer> {
        // Actions before `until` have happened.
        let until = match beat.min(self.beats.len()) {
            0 => 0,
            n => self.beats[n - 1].action + 1,
        };
        let mut layers = self.layers.clone();
        for (l, t) in layers.iter_mut().zip(&self.transforms) {
            let next = t.partition_point(|&(a, _)| a < until);
            if let Some((_, m)) = t.get(next) {
                l.matrix = *m;
            }
        }
        // The first merge still to come sets each layer's opacity (as it was
        // then); a merged layer was visible when merged.
        let mut set = vec![false; layers.len()];
        for m in self.merges.iter().filter(|m| m.action >= until) {
            if let Some(l) = layers.get_mut(m.from as usize)
                && !set[m.from as usize]
            {
                l.opacity = m.opacity_src;
                l.visible = true;
                set[m.from as usize] = true;
            }
            if let Some(l) = layers.get_mut(m.into as usize)
                && !set[m.into as usize]
            {
                l.opacity = m.opacity_dst;
                set[m.into as usize] = true;
            }
        }
        layers
    }

    /// The display order for playback (bottom first): the document's, with
    /// merged layers put back above the layers they merge into.
    pub fn order(&self) -> &[u32] {
        &self.order
    }
}

#[cfg(test)]
mod tests;
