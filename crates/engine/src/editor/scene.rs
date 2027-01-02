// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The editor's GPU scene, kept in step with the document: actions
//! appended to the log are replayed onto it, and the pen state they write is
//! recorded (`Written`) so later drawings repeat only what changed.

use super::*;

/// Pen state as last written to the action log for one layer. (Mischief
/// writes the pen state again after adding a layer, so it's tracked per
/// layer.)
#[derive(Default, Clone)]
pub(super) struct Written {
    pub(super) transform: Option<(Matrix, f32)>,
    pub(super) settings: Option<(u32, PenSettings)>,
    pub(super) color: Option<Rgb>,
    pub(super) eraser: Option<bool>,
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

/// The document's GPU scene, kept in step with its action log: what the
/// renderer draws, and what extending it needs (the replay state after the
/// last action, the pen state last written per layer, the sketch layers'
/// content). Commands append actions and `extend` the scene from the first
/// new one; undo goes back to a `mark` taken before the step.
pub(super) struct SceneCache {
    pub(super) scene: GpuScene,
    /// Bumped whenever `scene` changes.
    pub(super) revision: u64,
    /// Replay state after the last action, to extend the scene from.
    pub(super) replayer: Replayer,
    /// Pen state last written to the log, per layer.
    pub(super) written: HashMap<u32, Written>,
    /// Sketch layers' content (pastes draw from them; edits don't change
    /// them).
    pub(super) sketch: HashMap<u32, Sketch>,
    /// Output scale used for zoom-dependent geometry, fixed when opened.
    pub(super) px_per_unit: f64,
    /// The scene prefix unchanged since the last `take_sync`.
    sync_keep: SceneLens,
}

/// Where a `SceneCache` was, to go back to (see `SceneCache::restore`).
#[derive(Clone)]
pub(super) struct SceneMark {
    lens: SceneLens,
    warnings: usize,
    replayer: Replayer,
    written: HashMap<u32, Written>,
}

impl SceneCache {
    /// The whole scene for `d` (when a document is opened).
    pub(super) fn new(d: &Document) -> Self {
        let mut cache = SceneCache {
            scene: GpuScene::default(),
            revision: 0,
            replayer: Replayer::new(d),
            written: HashMap::new(),
            sketch: HashMap::new(),
            px_per_unit: 1.0,
            sync_keep: [0; 5],
        };
        cache.rebuild(d);
        cache
    }

    /// Builds the scene, replay state and the record of pen state written
    /// to the log from scratch.
    pub(super) fn rebuild(&mut self, d: &Document) {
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

    /// Replays `d`'s actions `from..` and appends their geometry.
    pub(super) fn extend(&mut self, d: &Document, from: usize) {
        let mut out = Replay::default();
        for (i, action) in d.actions.iter().enumerate().skip(from) {
            self.replayer.step(i, action, &mut out);
            note_written(&mut self.written, action);
        }
        for op in &out.ops {
            gpu::add_op(&mut self.scene, op, &self.sketch, self.px_per_unit);
            self.scene.tag_ops(op.action());
        }
        self.scene.warnings.extend(out.warnings);
        self.revision += 1;
    }

    /// Takes `d`'s layers (visibility, opacity, matrices) and order.
    pub(super) fn sync_layers(&mut self, d: &Document) {
        self.scene.layers = d
            .layers
            .iter()
            .map(|l| gpu::GpuLayer { visible: l.visible, opacity: l.opacity, matrix: Affine::from_matrix(&l.matrix) })
            .collect();
        self.scene.order = d.layer_order.clone();
    }

    /// Replays a sketch layer of `d` into `sketch`, which pastes draw from.
    pub(super) fn add_sketch(&mut self, d: &Document, sk: &SketchLayer) {
        let matrix = d.layers.get(sk.layer as usize).map_or(Affine::IDENTITY, |l| Affine::from_matrix(&l.matrix));
        let (content, warnings) = replay_sketch(d, sk.layer, &sk.actions, matrix);
        self.scene.warnings.extend(warnings);
        self.sketch.insert(sk.layer, content);
    }

    /// Marks the scene changed without new geometry (a layer shown, hidden,
    /// faded or reordered).
    pub(super) fn changed(&mut self) {
        self.revision += 1;
    }

    /// Drops the geometry appended after `lens`; the renderer redraws from
    /// there.
    pub(super) fn truncate(&mut self, lens: SceneLens) {
        self.scene.truncate(lens);
        for (keep, len) in self.sync_keep.iter_mut().zip(lens) {
            *keep = (*keep).min(len);
        }
    }

    /// How much of the scene is unchanged since the last call (ops, then
    /// marker, chisel, pencil and fill vertex floats). Everything after
    /// that is new or replaced.
    pub(super) fn take_sync(&mut self) -> SceneLens {
        std::mem::replace(&mut self.sync_keep, self.scene.lens())
    }

    /// Where the cache is now.
    pub(super) fn mark(&self) -> SceneMark {
        SceneMark {
            lens: self.scene.lens(),
            warnings: self.scene.warnings.len(),
            replayer: self.replayer.clone(),
            written: self.written.clone(),
        }
    }

    /// Goes back to `mark`: geometry, warnings and replay state after it are
    /// dropped.
    pub(super) fn restore(&mut self, mark: SceneMark) {
        self.truncate(mark.lens);
        self.scene.warnings.truncate(mark.warnings);
        self.replayer = mark.replayer;
        self.written = mark.written;
        self.revision += 1;
    }
}

impl Editor {
    /// How much of the scene is unchanged since the last call (ops, then
    /// marker, chisel, pencil and fill vertex floats). Everything after
    /// that is new or replaced.
    pub fn take_sync(&mut self) -> SceneLens {
        self.cache.take_sync()
    }
}
