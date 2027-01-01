// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Layer thumbnails, as in Mischief's layers panel: each layer's content
//! scaled to fit a small image over the paper colour.
//!
//! [`Editor::thumbnails`] snapshots the document; [`Thumbnails::render`]
//! draws with the CPU reference renderer and can run on another thread,
//! so the editor stays free while big drawings are rendered.

use std::collections::HashSet;

use art_format::Document;

use crate::affine::Affine;
use crate::editor::{Editor, to_matrix};
use crate::gpu::GpuOp;
use crate::image::{Image, Px};
use crate::render::{RenderOptions, render};
use crate::replay::{Op, replay};

/// Thumbnail strokes merge points closer than this (output pixels).
pub const SIMPLIFY_PX: f64 = 0.5;

/// Bounds `[x0, y0, x1, y1]` in canvas units.
pub(crate) type Rect = [f64; 4];

pub(crate) const EMPTY: Rect = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub(crate) fn is_empty(r: &Rect) -> bool {
    r[0] > r[2] || r[1] > r[3]
}

/// The canvas-space bounds of `[x0, y0, x1, y1]` mapped by `xf`.
pub(crate) fn mapped(xf: &Affine, r: [f64; 4]) -> Rect {
    [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])].into_iter().fold(EMPTY, |acc, (x, y)| {
        let (px, py, _) = xf.apply((x, y, 0.0));
        union(acc, [px, py, px, py])
    })
}

/// A document snapshot to render thumbnails of some layers from.
pub struct Thumbnails {
    doc: Document,
    /// Layer and the canvas area its content covers (`None`: empty).
    layers: Vec<(u32, Option<Rect>)>,
}

impl Editor {
    /// What each layer's content covers, in canvas units (`None` for an
    /// empty layer). From the scene's stroke bounds; a merge adds the
    /// merged layer's, a clear of the whole layer resets it, and partial
    /// cuts are ignored (the bounds can only be too large).
    pub fn layer_bounds(&self) -> Vec<Option<Rect>> {
        self.layer_bounds_in(&Affine::IDENTITY)
    }

    /// The bounds of all visible layers' content mapped by
    /// `canvas_to_output` (`None` if they're empty), for View All Strokes.
    pub fn content_bounds(&self, canvas_to_output: &Affine) -> Option<Rect> {
        let d = self.document();
        let b = self
            .layer_bounds_in(canvas_to_output)
            .into_iter()
            .enumerate()
            .filter(|(i, _)| d.layers.get(*i).is_none_or(|l| l.visible))
            .filter_map(|(_, b)| b)
            .fold(EMPTY, union);
        (!is_empty(&b)).then_some(b)
    }

    /// Like [`Self::layer_bounds`], in the coordinates `outer` maps canvas
    /// units to (bounds of the mapped content, not of the mapped canvas
    /// bounds, so a rotated view doesn't enlarge them).
    fn layer_bounds_in(&self, outer: &Affine) -> Vec<Option<Rect>> {
        let d = self.document();
        let scene = self.scene();
        let to_canvas = |layer: u32| {
            let l = d.layers.get(layer as usize).map_or(Affine::IDENTITY, |l| Affine::from_matrix(&l.matrix));
            outer.then_after(&l)
        };
        let mut bounds = vec![EMPTY; d.layers.len().max(1)];
        let slot = |layer: u32| (layer as usize).min(d.layers.len().max(1) - 1);
        // Inside a paste, ops draw on a scratch layer: what they add counts
        // for the paste's layer, and clears there don't empty it.
        let mut pasting = 0usize;
        for op in &scene.ops {
            match op {
                GpuOp::PasteBegin { .. } => pasting += 1,
                GpuOp::PasteEnd { .. } => pasting = pasting.saturating_sub(1),
                GpuOp::Clear { .. } if pasting > 0 => {}
                GpuOp::Stroke(s) => {
                    if s.count == 0 {
                        continue;
                    }
                    let xf = to_canvas(s.layer).then_after(&s.geom_to_layer);
                    let b = s.bounds.map(f64::from);
                    bounds[slot(s.layer)] = union(bounds[slot(s.layer)], mapped(&xf, b));
                }
                GpuOp::Image { layer, to_layer, .. } | GpuOp::Raster { layer, to_layer, .. } => {
                    let xf = to_canvas(*layer).then_after(to_layer);
                    bounds[slot(*layer)] = union(bounds[slot(*layer)], mapped(&xf, [0.0, 0.0, 1.0, 1.0]));
                }
                GpuOp::Merge { into, from, .. } => {
                    let moved = std::mem::replace(&mut bounds[slot(*from)], EMPTY);
                    bounds[slot(*into)] = union(bounds[slot(*into)], moved);
                }
                GpuOp::Clear { layer, first } => {
                    let f = *first as usize * crate::gpu::FILL_STRIDE;
                    let Some(v) = scene.fill.get(f..f + 12) else { continue };
                    let (xs, ys) = (v.iter().step_by(2), v.iter().skip(1).step_by(2));
                    let (x0, x1) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
                    let (y0, y1) = ys.fold((f32::MAX, f32::MIN), |(lo, hi), &y| (lo.min(y), hi.max(y)));
                    let cut = mapped(&to_canvas(*layer), [x0, y0, x1, y1].map(f64::from));
                    let b = &mut bounds[slot(*layer)];
                    if !is_empty(b) && cut[0] <= b[0] && cut[1] <= b[1] && cut[2] >= b[2] && cut[3] >= b[3] {
                        *b = EMPTY;
                    }
                }
            }
        }
        bounds.into_iter().map(|b| (!is_empty(&b)).then_some(b)).collect()
    }

    /// A value per layer that changes when its thumbnail would: a hash of
    /// the ops drawn on it (and merged into it) and its transform.
    pub fn layer_signatures(&self) -> Vec<u64> {
        use std::hash::{Hash, Hasher};
        let d = self.document();
        let n = d.layers.len().max(1);
        let slot = |layer: u32| (layer as usize).min(n - 1);
        let mut sig = vec![0u64; n];
        let mix = |h: u64, parts: &[u64]| {
            let mut s = std::collections::hash_map::DefaultHasher::new();
            h.hash(&mut s);
            parts.hash(&mut s);
            s.finish()
        };
        for (i, op) in self.scene().ops.iter().enumerate() {
            let i = i as u64;
            match op {
                GpuOp::Stroke(st) => {
                    let b = st.bounds.map(|v| v.to_bits() as u64);
                    let g = &st.geom_to_layer;
                    let m = [g.a, g.b, g.c, g.d, g.tx, g.ty].map(f64::to_bits);
                    let l = slot(st.layer);
                    sig[l] = mix(sig[l], &[i, st.first as u64, st.count as u64, b[0], b[1], b[2], b[3]]);
                    sig[l] = mix(sig[l], &m);
                }
                GpuOp::Image { layer, image, .. } => sig[slot(*layer)] = mix(sig[slot(*layer)], &[i, *image as u64]),
                GpuOp::Raster { layer, raster, to_layer } => {
                    let m = [to_layer.a, to_layer.b, to_layer.c, to_layer.d, to_layer.tx, to_layer.ty].map(f64::to_bits);
                    sig[slot(*layer)] = mix(sig[slot(*layer)], &[i, *raster as u64]);
                    sig[slot(*layer)] = mix(sig[slot(*layer)], &m);
                }
                // The quad's corners: a moved paste keeps its vertex slots.
                GpuOp::Clear { layer, first } | GpuOp::PasteEnd { layer, first } => {
                    let f = *first as usize * crate::gpu::FILL_STRIDE;
                    let quad: Vec<u64> = self.scene().fill.get(f..f + 12).unwrap_or(&[]).iter().map(|v| v.to_bits() as u64).collect();
                    sig[slot(*layer)] = mix(sig[slot(*layer)], &[i, *first as u64]);
                    sig[slot(*layer)] = mix(sig[slot(*layer)], &quad);
                }
                GpuOp::PasteBegin { layer } => sig[slot(*layer)] = mix(sig[slot(*layer)], &[i]),
                GpuOp::Merge { into, from, .. } => {
                    let f = sig[slot(*from)];
                    sig[slot(*into)] = mix(sig[slot(*into)], &[i, f]);
                    sig[slot(*from)] = mix(f, &[i]);
                }
            }
        }
        for (s, l) in sig.iter_mut().zip(&d.layers) {
            *s = mix(*s, &l.matrix.map(|v| v.to_bits() as u64));
        }
        sig
    }

    /// A snapshot for rendering the thumbnails of `layers`.
    pub fn thumbnails(&self, layers: &[u32]) -> Thumbnails {
        let bounds = self.layer_bounds();
        Thumbnails {
            doc: self.document().clone(),
            layers: layers.iter().map(|&l| (l, bounds.get(l as usize).copied().flatten())).collect(),
        }
    }
}

impl Thumbnails {
    pub fn layers(&self) -> Vec<u32> {
        self.layers.iter().map(|(l, _)| *l).collect()
    }

    /// Renders each layer's thumbnail, `width × height`, rows top first:
    /// the layer alone at full opacity over the paper colour, its content
    /// scaled to fit (empty layers are blank paper).
    pub fn render(self, width: usize, height: usize) -> Vec<(u32, Image)> {
        self.render_with(width, height, RenderOptions { simplify_px: SIMPLIFY_PX, ..RenderOptions::default() })
    }

    /// [`Thumbnails::render`] with other renderer options.
    pub fn render_with(mut self, width: usize, height: usize, opts: RenderOptions) -> Vec<(u32, Image)> {
        let bg = self.doc.background_color;
        let paper = Px { r: bg.r as f32 / 255.0, g: bg.g as f32 / 255.0, b: bg.b as f32 / 255.0, a: 1.0 };
        let mut full = replay(&self.doc);
        let ops = std::mem::take(&mut full.ops);
        // Rendering needs the layers, images and paper, not the actions.
        self.doc.actions = Vec::new();
        let saved_layers = self.doc.layers.clone();
        let mut out = Vec::new();
        for &(layer, bounds) in &self.layers {
            let Some(b) = bounds else {
                out.push((layer, Image::new(width, height, paper)));
                continue;
            };
            // The layer and every layer merged into it (merges replay
            // regardless of visibility); other layers' ops are skipped.
            let mut set = HashSet::from([layer]);
            for op in ops.iter().rev() {
                if let Op::Merge { into, from, .. } = op
                    && set.contains(into)
                {
                    set.insert(*from);
                }
            }
            full.ops = ops
                .iter()
                .filter(|op| match op {
                    Op::Draw(s) => set.contains(&s.layer),
                    Op::Image { layer, .. } | Op::Cut { layer, .. } | Op::Paste { layer, .. } => set.contains(layer),
                    Op::Merge { into, .. } => set.contains(into),
                })
                .cloned()
                .collect();
            self.doc.layers.clone_from(&saved_layers);
            self.doc.layer_order = vec![layer];
            if let Some(l) = self.doc.layers.get_mut(layer as usize) {
                (l.visible, l.opacity) = (true, 1.0);
            }
            self.doc.view_matrix = to_matrix(&fit(b, width as f64, height as f64));
            out.push((layer, render(&self.doc, &full, width, height, opts)));
        }
        out
    }
}

/// Canvas → output pixels (y up) placing `b` centred in `w × h`, scaled
/// to fit with a 6% margin on each side.
fn fit(b: Rect, w: f64, h: f64) -> Affine {
    let (bw, bh) = ((b[2] - b[0]).max(1e-3), (b[3] - b[1]).max(1e-3));
    let k = (w / bw).min(h / bh) * 0.88;
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    Affine { a: k, b: 0.0, c: 0.0, d: k, tx: w / 2.0 - k * cx, ty: h / 2.0 - k * cy }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pen_core::Sample;

    fn draw(e: &mut Editor, x0: f32, y: f32) {
        let pts: Vec<Sample> = (0..=40).map(|i| Sample { x: x0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
        e.begin_stroke(&Affine::IDENTITY, pts[0]);
        for &p in &pts[1..] {
            e.add_sample(p);
        }
        e.end_stroke();
    }

    fn dark(img: &Image) -> usize {
        img.pixels.iter().filter(|p| p.r < 0.5).count()
    }

    #[test]
    fn thumbnails_fit_each_layer_and_track_changes() {
        let mut e = Editor::new();
        draw(&mut e, 100.0, 100.0);
        let top = e.add_layer();
        let empty_sig = e.layer_signatures()[top as usize];
        assert_eq!(e.layer_bounds()[top as usize], None);
        draw(&mut e, 2000.0, 1500.0);
        let sigs = e.layer_signatures();
        assert_ne!(sigs[top as usize], empty_sig);
        let b = e.layer_bounds()[top as usize].unwrap();
        assert!(b[0] < 2000.0 && b[2] > 2200.0 && b[1] < 1500.0 && b[3] > 1500.0);

        let thumbs = e.thumbnails(&[0, top]).render(140, 100);
        assert_eq!(thumbs.len(), 2);
        for (layer, img) in &thumbs {
            assert_eq!((img.width, img.height), (140, 100));
            // A 200-unit stroke fills most of the thumbnail's width.
            assert!(dark(img) > 140, "layer {layer}: stroke not drawn to fit");
        }
        // Each thumbnail shows only its layer: same shape, so same ink.
        assert!(dark(&thumbs[0].1).abs_diff(dark(&thumbs[1].1)) < 20);

        // Drawing on the top layer changes only its signature.
        draw(&mut e, 2000.0, 1600.0);
        let after = e.layer_signatures();
        assert_eq!(after[0], sigs[0]);
        assert_ne!(after[top as usize], sigs[top as usize]);
        // Clearing empties it.
        assert!(e.clear_active_layer());
        assert_eq!(e.layer_bounds()[top as usize], None);
        let cleared = e.thumbnails(&[top]).render(70, 50);
        assert_eq!(dark(&cleared[0].1), 0);
        // Merging moves the content down.
        assert!(e.undo());
        assert!(e.merge_active_layer_down());
        let merged = e.layer_bounds()[0].unwrap();
        assert!(merged[0] < 150.0 && merged[2] > 2200.0);
    }

    #[test]
    fn content_bounds_cover_visible_layers_in_view_coordinates() {
        let mut e = Editor::new();
        assert_eq!(e.content_bounds(&Affine::IDENTITY), None);
        draw(&mut e, 100.0, 100.0); // x 100..300
        let top = e.add_layer();
        draw(&mut e, 1000.0, 500.0); // x 1000..1200
        let all = e.content_bounds(&Affine::IDENTITY).unwrap();
        assert!(all[0] < 100.0 && all[0] > 80.0 && all[2] > 1200.0 && all[2] < 1220.0, "{all:?}");
        assert!(all[1] < 100.0 && all[3] > 500.0);
        // Mapped by the view: doubling it doubles the bounds.
        let doubled = e.content_bounds(&Affine { a: 2.0, d: 2.0, ..Affine::IDENTITY }).unwrap();
        assert!((doubled[2] - 2.0 * all[2]).abs() < 1e-3);
        // Hidden layers don't count.
        e.set_layer_visible(top, false);
        let bottom = e.content_bounds(&Affine::IDENTITY).unwrap();
        assert!(bottom[2] < 400.0, "{bottom:?}");
    }
}
