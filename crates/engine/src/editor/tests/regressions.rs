// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Regression tests for docs/code-review.md findings 1–4.

use crate::editor::*;
use crate::gpu::GpuOp;

const ID: Affine = Affine::IDENTITY;

fn line(e: &mut Editor, view: &Affine, y: f32) {
    let pts: Vec<Sample> = (0..=60).map(|i| Sample { x: 50.0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
    e.begin_stroke(view, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
}

fn set_color(e: &mut Editor, r: u8, g: u8, b: u8) {
    let mut tool = e.tool();
    tool.color = Rgb { r, g, b };
    e.set_tool(tool);
}

/// The document after saving and reopening, with its CPU rendering
/// (400 × 300).
fn reopen(e: &mut Editor) -> (Document, Image) {
    let doc = art_format::parse(&e.to_bytes(&ID)).unwrap().document;
    let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
    (doc, img)
}

/// The pixel at output (x, y), y up.
fn px(img: &Image, x: usize, y: usize) -> crate::image::Px {
    img.get(x, img.height - 1 - y)
}

/// Darkness (0..1) at output (x, y), y up.
fn dark(img: &Image, x: usize, y: usize) -> f32 {
    let p = px(img, x, y);
    1.0 - p.r.min(p.g).min(p.b)
}

fn assert_scene_fresh(e: &Editor) {
    let d = e.document();
    let fresh = gpu::build(d, &replay(d), e.cache.px_per_unit);
    let s = e.scene();
    assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
    assert_eq!(s.ops.len(), fresh.ops.len());
    assert_eq!(s.op_actions, fresh.op_actions);
    assert_eq!(s.order, fresh.order);
}

/// The deepest paste nesting in the scene.
fn paste_depth(scene: &GpuScene) -> usize {
    let (mut depth, mut deepest) = (0, 0);
    for op in &scene.ops {
        match op {
            GpuOp::PasteBegin { .. } => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            GpuOp::PasteEnd { .. } => depth -= 1,
            _ => {}
        }
    }
    deepest
}

// ---- Finding 1: moving a selection again and again ---------------------

/// Moves what's in `rect` (output pixels) by `xf`.
fn move_sel(e: &mut Editor, view: &Affine, rect: [f32; 4], xf: Affine) {
    assert!(e.begin_selection_transform(view, rect), "nothing in {rect:?}");
    e.set_selection_transform(&xf, xf.scale() as f32);
    assert!(e.end_selection_transform());
}

/// Turns by `deg` about (cx, cy), then moves by (dx, dy).
fn turn(deg: f64, cx: f64, cy: f64, dx: f64, dy: f64) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    let r = Affine { a: c, b: s, c: -s, d: c, tx: 0.0, ty: 0.0 };
    let to = Affine { tx: cx + dx, ty: cy + dy, ..ID };
    let from = Affine { tx: -cx, ty: -cy, ..ID };
    to.then_after(&r).then_after(&from)
}

#[test]
fn moving_the_same_thing_again_and_again_stays_one_paste_deep() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0); // ink about y 90..110
    let mut y = 100.0;
    for _ in 0..30 {
        move_sel(&mut e, &ID, [150.0, y - 20.0, 100.0, 40.0], Affine { ty: 5.0, ..ID });
        y += 5.0;
    }
    assert_eq!(paste_depth(e.scene()), 1);
    assert!(e.scene().ops.len() < 300, "{} ops", e.scene().ops.len());
    assert_eq!(e.document().sketch_layers.len(), 1, "every move reuses the first sketch layer");
    assert_scene_fresh(&e);
    let (_, img) = reopen(&mut e);
    assert!(dark(&img, 200, 250) > 0.9, "moved 150 up");
    assert!(dark(&img, 200, 100) < 0.01 && dark(&img, 200, 180) < 0.01, "nothing left behind");
    assert!(dark(&img, 100, 100) > 0.9 && dark(&img, 300, 100) > 0.9, "outside stays");
    // Undo goes back a move at a time.
    for _ in 0..30 {
        assert!(e.undo());
    }
    let (_, img) = reopen(&mut e);
    assert!(dark(&img, 200, 100) > 0.9 && dark(&img, 200, 250) < 0.01);
    assert_scene_fresh(&e);
}

#[test]
fn nudging_with_tight_overlapping_selections_stays_one_paste_deep() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    // Lift x 150..250 clear of the rest of the stroke, then nudge it:
    // each selection is just around it (overlapping where it was).
    move_sel(&mut e, &ID, [150.0, 87.0, 100.0, 26.0], Affine { ty: 40.0, ..ID });
    let (mut x, mut y) = (150.0f32, 140.0f32);
    for i in 0..40 {
        let dx = if i % 2 == 0 { 2.0 } else { -1.0 };
        move_sel(&mut e, &ID, [x - 1.0, y - 14.0, 102.0, 28.0], Affine { tx: dx as f64, ty: 3.0, ..ID });
        (x, y) = (x + dx, y + 3.0);
    }
    assert_eq!(paste_depth(e.scene()), 1);
    assert!(e.scene().ops.len() < 400, "{} ops", e.scene().ops.len());
    assert_scene_fresh(&e);
}

/// The final image of `steps` (selection, move) after a stroke, with
/// paste reuse on or off.
fn moved_image(view: &Affine, steps: &[([f32; 4], Affine)], reuse: bool) -> (Image, usize, usize) {
    NO_REUSE.with(|c| c.set(!reuse));
    let mut e = Editor::new();
    let pts: Vec<Sample> =
        (0..=60).map(|i| Sample { x: 60.0 + i as f32 * 4.5, y: 80.0 + (i as f32 * 0.25).sin() * 5.0, pressure: 0.9 }).collect();
    e.begin_stroke(view, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
    for &(rect, xf) in steps {
        move_sel(&mut e, view, rect, xf);
    }
    assert_scene_fresh(&e);
    NO_REUSE.with(|c| c.set(false));
    let doc = art_format::parse(&e.to_bytes(view)).unwrap().document;
    let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
    (img, paste_depth(e.scene()), e.document().sketch_layers.len())
}

/// Reusing a paste's sketch layer draws exactly what nesting it would,
/// for turned and scaled moves, selections that cut across a paste or
/// lie inside it, and a turned, zoomed view.
#[test]
fn reused_pastes_draw_the_same_as_nested_ones() {
    let views = [ID, Affine { a: 1.3, b: 0.4, c: -0.4, d: 1.3, tx: 40.0, ty: -70.0 }];
    // The stroke runs along y ≈ 80 (in output pixels).
    let steps = [
        // Lift the middle, turn it 30° and move it up, clear of the rest.
        ([150.0, 40.0, 100.0, 80.0], turn(30.0, 200.0, 80.0, 0.0, 120.0)),
        // Select around all of it (turned: not a straight frame) and move.
        ([130.0, 130.0, 140.0, 140.0], Affine { tx: -40.0, ty: -20.0, ..ID }),
        // Select across it: only part of it moves.
        ([130.0, 150.0, 50.0, 80.0], Affine { tx: 120.0, ty: 60.0, ..ID }),
        // Inside what's left of the turned paste: the clip is the selection.
        ([183.0, 190.0, 16.0, 16.0], turn(-15.0, 191.0, 198.0, 10.0, 10.0)),
        // Around that, scaled up about its centre.
        ([180.0, 185.0, 40.0, 40.0], turn(0.0, 200.0, 205.0, 0.0, 0.0).then_after(&Affine { a: 1.5, d: 1.5, ..ID })),
    ];
    for view in &views {
        for n in 1..=steps.len() {
            let (reused, depth, sketches) = moved_image(view, &steps[..n], true);
            let (nested, nested_depth, _) = moved_image(view, &steps[..n], false);
            let mut worst = 0.0f32;
            let mut ink = 0;
            for (a, b) in reused.pixels.iter().zip(&nested.pixels) {
                worst = worst.max((a.r - b.r).abs()).max((a.g - b.g).abs()).max((a.b - b.b).abs());
                ink += (a.r < 0.5) as usize;
            }
            assert!(ink > 500, "steps 1..={n}: nothing drawn");
            assert!(worst < 0.02, "view {view:?}, steps 1..={n}: reused paste differs by {worst}");
            assert!(depth <= nested_depth, "steps 1..={n}: depth {depth} (nested {nested_depth})");
            if n <= 2 {
                assert!(depth == 1 && sketches == 1, "view {view:?} steps 1..={n}: depth {depth}, {sketches} sketch layers");
            }
        }
    }
}

#[test]
fn a_selection_holding_a_paste_and_more_still_nests() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    move_sel(&mut e, &ID, [150.0, 80.0, 100.0, 40.0], Affine { ty: 60.0, ..ID });
    line(&mut e, &ID, 170.0); // crosses the moved piece's area
    move_sel(&mut e, &ID, [150.0, 140.0, 100.0, 50.0], Affine { tx: 0.0, ty: 80.0, ..ID });
    assert_eq!(e.document().sketch_layers.len(), 2);
    assert_eq!(paste_depth(e.scene()), 2);
    assert_scene_fresh(&e);
    let (_, img) = reopen(&mut e);
    assert!(dark(&img, 200, 240) > 0.9 && dark(&img, 200, 250) > 0.9, "both moved");
    assert!(dark(&img, 200, 160) < 0.01 && dark(&img, 200, 170) < 0.01, "both lifted");
    assert!(dark(&img, 100, 170) > 0.9, "the new stroke outside stays");
}

#[test]
fn save_selection_as_keeps_pastes_of_earlier_pastes() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    move_sel(&mut e, &ID, [150.0, 80.0, 100.0, 40.0], Affine { ty: 60.0, ..ID });
    line(&mut e, &ID, 170.0);
    // Holds the first paste and part of the new stroke: a sketch layer
    // that pastes the first one.
    move_sel(&mut e, &ID, [150.0, 140.0, 100.0, 50.0], Affine { ty: 80.0, ..ID });
    assert_eq!(e.document().sketch_layers.len(), 2);
    let mut out = e.selection_document(&ID, [120.0, 200.0, 160.0, 70.0]).expect("something selected");
    let d = out.document();
    // The second move's sketch layer (reused: the selection holds just
    // that paste), and the first move's, which it pastes from.
    assert_eq!(d.sketch_layers.len(), 2);
    for sk in &d.sketch_layers {
        assert!(!d.layer_order.contains(&sk.layer), "sketch layers stay out of view");
        for a in &sk.actions {
            if let ActionKind::Paste { from_layer, .. } = a {
                assert!(d.sketch_layers.iter().any(|s| s.layer == *from_layer), "paste of a missing sketch layer");
            }
        }
    }
    assert_scene_fresh(&out);
    let (_, img) = reopen(&mut out);
    assert!(dark(&img, 200, 240) > 0.9, "the first paste, moved twice, is there");
    assert!(dark(&img, 200, 250) > 0.9, "the second stroke's part is there");
    assert!(dark(&img, 200, 100) < 0.01 && dark(&img, 100, 250) < 0.01, "nothing outside the selection");
}

// ---- Finding 2: one pen for all layers -------------------------------

#[test]
fn switching_back_to_a_layer_keeps_the_pen_colour() {
    let mut e = Editor::new();
    line(&mut e, &ID, 50.0); // black, layer 0
    e.add_layer();
    set_color(&mut e, 255, 0, 0);
    line(&mut e, &ID, 150.0); // red, layer 1
    e.set_active_layer(0);
    set_color(&mut e, 0, 0, 0);
    line(&mut e, &ID, 250.0); // black again, layer 0
    let (doc, img) = reopen(&mut e);
    let colors: Vec<Rgb> = replay(&doc).strokes().map(|s| s.pen.color).collect();
    assert_eq!(colors, [Rgb { r: 0, g: 0, b: 0 }, Rgb { r: 255, g: 0, b: 0 }, Rgb { r: 0, g: 0, b: 0 }]);
    let p = px(&img, 200, 250);
    assert!(p.r < 0.1 && p.g < 0.1, "third stroke replays red: {p:?}");
    let p = px(&img, 200, 150);
    assert!(p.r > 0.9 && p.g < 0.1, "second stroke isn't red: {p:?}");
    // The editor's scene agrees with a rebuild.
    assert_scene_fresh(&e);
}

#[test]
fn switching_back_to_a_layer_keeps_the_pen_transform_for_cuts() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0); // layer 0, identity view
    e.add_layer();
    let zoomed = Affine { a: 2.0, d: 2.0, ..ID };
    line(&mut e, &zoomed, 250.0); // layer 1, a different pen transform
    e.set_active_layer(0);
    assert!(e.cut_selection(&ID, [150.0, 50.0, 100.0, 100.0]));
    let (_, img) = reopen(&mut e);
    assert!(dark(&img, 200, 100) < 0.01, "cut didn't land where selected");
    assert!(dark(&img, 100, 100) > 0.9);
    assert_scene_fresh(&e);
}

// ---- Finding 3: undo only reverts its own step -----------------------

#[test]
fn reordering_layers_is_an_undo_step() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    let top = e.add_layer();
    line(&mut e, &ID, 200.0);
    let actions = e.document().actions.len();
    assert!(e.move_layer(top, false));
    assert_eq!(e.layer_order(), &[top, 0]);
    assert!(e.undo()); // the reorder, not the stroke
    assert_eq!(e.layer_order(), &[0, top]);
    assert_eq!(e.document().actions.len(), actions);
    assert!(e.undo()); // the stroke
    assert_eq!(e.layer_order(), &[0, top]);
    assert!(e.undo()); // the new layer
    assert_eq!(e.layer_order(), &[0]);
    while e.redo() {}
    assert_eq!(e.layer_order(), &[top, 0]);
    assert_scene_fresh(&e);
    assert!(!e.move_layer(top, false), "already at the bottom");
}

/// As in Mischief: delete B of A, B, C; move C below A; the first undo
/// moves C back above A, the second brings B back between them.
#[test]
fn undoing_a_delete_after_a_reorder_matches_mischief() {
    let mut e = Editor::new();
    let (b, c) = (e.add_layer(), e.add_layer()); // order [A, B, C]
    e.set_active_layer(b);
    assert!(e.delete_active_layer()); // [A, C]
    assert!(e.move_layer(c, false)); // [C, A]
    assert!(e.undo());
    assert_eq!(e.layer_order(), &[0, c]);
    assert!(e.undo());
    assert_eq!(e.layer_order(), &[0, b, c]);
    assert!(e.redo() && e.redo());
    assert_eq!(e.layer_order(), &[c, 0]);
}

#[test]
fn undoing_clear_or_merge_keeps_later_opacity_changes() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    let top = e.add_layer();
    line(&mut e, &ID, 200.0);
    // Clear, then change the cleared layer's opacity.
    assert!(e.clear_active_layer());
    e.set_layer_opacity(top, 0.4);
    assert!(e.undo());
    assert_eq!(e.document().layers[top as usize].opacity, 0.4, "undoing clear reverted opacity");
    assert!(e.redo());
    assert_eq!(e.document().layers[top as usize].opacity, 0.4);
    assert!(e.undo());

    // Merge (sets the lower layer's opacity to 1), then change the
    // other layer's opacity: undo restores only the lower layer's.
    e.set_layer_opacity(0, 0.7);
    assert!(e.merge_active_layer_down());
    assert_eq!(e.document().layers[0].opacity, 1.0);
    e.set_layer_opacity(top, 0.2);
    assert!(e.undo());
    assert_eq!(e.document().layers[0].opacity, 0.7, "lower layer's opacity is the merge's to restore");
    assert_eq!(e.document().layers[top as usize].opacity, 0.2, "undoing merge reverted another layer's opacity");
    assert_eq!(e.layer_order(), &[0, top]);
    assert!(e.redo());
    assert_eq!(e.document().layers[0].opacity, 1.0);
    assert_eq!(e.layer_order(), &[0]);
    assert_scene_fresh(&e);
}

#[test]
fn undoing_a_layer_transform_restores_only_transforms() {
    let mut e = Editor::new();
    line(&mut e, &ID, 100.0);
    let shift = Affine { ty: 50.0, ..ID };
    assert!(e.transform_active_layer(&ID, &shift, 1.0));
    e.set_layer_opacity(0, 0.5);
    assert!(e.undo());
    assert_eq!(e.document().layers[0].matrix, IDENTITY);
    assert_eq!(e.document().layers[0].opacity, 0.5);
    assert!(e.redo());
    assert!((Affine::from_matrix(&e.document().layers[0].matrix).ty - 50.0).abs() < 1e-4);
    assert_eq!(e.document().layers[0].opacity, 0.5);
}

// ---- Finding 4: malformed layer order ----------------------------------

#[test]
fn bad_layer_order_is_repaired_on_open() {
    let mut art = empty_document();
    art.document.layer_order = vec![0, 7, 0, u32::MAX];
    let mut e = Editor::from_bytes(&art_format::write(&art)).unwrap();
    assert_eq!(e.layer_order(), &[0]);
    assert!(e.scene().warnings.iter().any(|w| w.contains("layer order")));
    line(&mut e, &ID, 100.0);
    // Everything that walks the display order.
    assert!(e.selection_document(&ID, [100.0, 50.0, 100.0, 100.0]).is_some());
    assert!(e.clear_canvas());
    e.add_layer();
    assert!(e.merge_active_layer_down());
    assert!(e.delete_active_layer());
    while e.undo() {}
    assert_eq!(e.layer_order(), &[0]);
}

#[test]
fn real_files_need_no_layer_order_repair() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|x| x == "art") {
            let bytes = std::fs::read(&path).unwrap();
            let original = art_format::parse(&bytes).unwrap().document.layer_order;
            let e = Editor::from_bytes(&bytes).unwrap();
            assert!(!e.scene().warnings.iter().any(|w| w.contains("layer order")), "{path:?}");
            assert_eq!(e.layer_order(), original.as_slice(), "{path:?}");
        }
    }
}

#[test]
fn empty_layer_order_lists_every_drawing_layer() {
    let mut art = empty_document();
    let mut layer = art.document.layers[0].clone();
    layer.name = "Layer 2".into();
    art.document.layers.push(layer);
    art.document.layer_order.clear();
    let mut e = Editor::from_bytes(&art_format::write(&art)).unwrap();
    assert_eq!(e.layer_order(), &[0, 1]);
    let added = e.add_layer();
    assert_eq!(e.layer_order().len(), 3, "adding a layer hid the others: {:?} (+{added})", e.layer_order());
}
