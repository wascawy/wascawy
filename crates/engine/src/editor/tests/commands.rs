// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use crate::editor::*;

fn draw(editor: &mut Editor, y: f32) {
    let pts: Vec<Sample> = (0..=60).map(|i| Sample { x: 50.0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
    editor.begin_stroke(&Affine::IDENTITY, pts[0]);
    for &p in &pts[1..] {
        editor.add_sample(p);
    }
    editor.end_stroke();
}

/// Darkness (0..1) at output (x, y) after saving and reopening.
fn ink_at(editor: &mut Editor, x: usize, y: usize) -> f32 {
    let bytes = editor.to_bytes(&Affine::IDENTITY);
    let doc = art_format::parse(&bytes).unwrap().document;
    let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
    1.0 - img.get(x, 300 - 1 - y).r
}

/// The incremental scene matches one rebuilt from the document.
fn assert_scene_fresh(e: &Editor) {
    let d = e.document();
    let fresh = gpu::build(d, &replay(d), e.cache.px_per_unit);
    let s = e.scene();
    assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
    assert_eq!(s.ops.len(), fresh.ops.len());
    assert_eq!(s.op_actions, fresh.op_actions);
    assert_eq!(s.order, fresh.order);
}

/// A `w` × `h` PNG file of one colour.
fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w8 = enc.write_header().unwrap();
    w8.write_image_data(&rgb.repeat((w * h) as usize)).unwrap();
    w8.finish().unwrap();
    out
}

#[test]
fn imported_images_go_on_a_new_layer_and_can_be_placed() {
    let mut e = Editor::new();
    draw(&mut e, 40.0);
    let window = (400.0, 300.0);
    // At its own size, centred in the window.
    let at = e.import_image(&Affine::IDENTITY, png(40, 20, [0, 0, 0]), window).unwrap();
    assert_eq!(at, [200.0, 150.0, 40.0, 20.0]);
    assert_eq!((e.document().layers.len(), e.active_layer(), e.document().images.len()), (2, 1, 1));
    assert_eq!(e.document().images[0].kind, 5);
    assert!(e.placing_image());
    assert_scene_fresh(&e);
    assert_eq!(e.scene().images.len(), 1);
    assert!(ink_at(&mut e, 200, 150) > 0.9);
    assert!(ink_at(&mut e, 100, 100) < 0.1);
    // Moved and scaled: the action changes, no new undo step.
    e.place_image((100.0, 100.0), (80.0, 40.0));
    assert_scene_fresh(&e);
    assert!(ink_at(&mut e, 100, 100) > 0.9);
    assert!(ink_at(&mut e, 135, 100) > 0.9);
    assert!(ink_at(&mut e, 200, 150) < 0.1);
    e.finish_placing();
    assert!(!e.placing_image());

    // Undo takes the layer and the image away; redo brings them back.
    let revision = e.images_revision();
    assert!(e.undo());
    assert_eq!((e.document().layers.len(), e.document().images.len(), e.scene().images.len()), (1, 0, 0));
    assert!(e.images_revision() > revision);
    assert!(ink_at(&mut e, 100, 100) < 0.1);
    assert!(e.redo());
    assert_eq!((e.document().layers.len(), e.document().images.len(), e.scene().images.len()), (2, 1, 1));
    assert_scene_fresh(&e);
    assert!(ink_at(&mut e, 100, 100) > 0.9);
}

#[test]
fn large_images_shrink_to_the_window_and_bad_ones_are_refused() {
    let mut e = Editor::new();
    // Mischief's fit: 95% of the window on the tighter side.
    let at = e.import_image(&Affine::IDENTITY, png(1000, 100, [9, 9, 9]), (400.0, 300.0)).unwrap();
    assert_eq!(at, [200.0, 150.0, 380.0, 38.0]);
    let at = e.import_image(&Affine::IDENTITY, png(100, 1000, [9, 9, 9]), (400.0, 300.0)).unwrap();
    assert_eq!(at, [200.0, 150.0, 28.0, 285.0]);
    let actions = e.document().actions.len();
    assert_eq!(e.import_image(&Affine::IDENTITY, b"not an image".to_vec(), (400.0, 300.0)), Err(ImportError::Unsupported));
    while e.document().layer_order.len() < MAX_LAYERS {
        e.add_layer();
    }
    let actions_full = e.document().actions.len();
    assert!(actions_full > actions);
    assert_eq!(e.import_image(&Affine::IDENTITY, png(4, 4, [0, 0, 0]), (400.0, 300.0)), Err(ImportError::TooManyLayers));
    assert_eq!(e.document().actions.len(), actions_full);
}

/// The document rendered after saving and reopening, at `view`.
fn reopened(editor: &mut Editor, view: &Affine) -> Image {
    let bytes = editor.to_bytes(view);
    let mut e = Editor::from_bytes(&bytes).unwrap();
    assert_scene_fresh(&e);
    let doc = e.art.document.clone();
    let _ = e.to_bytes(view);
    render(&doc, &replay(&doc), 400, 300, RenderOptions::default())
}

/// Darkness at output (x, y) of an image (y up).
fn dark(img: &Image, x: usize, y: usize) -> f32 {
    1.0 - img.get(x, img.height - 1 - y).r
}

#[test]
fn copy_and_paste_place_the_selection_on_a_new_layer() {
    let mut e = Editor::new();
    draw(&mut e, 100.0); // x 50..350
    assert!(!e.copy_selection(&Affine::IDENTITY, [100.0, 200.0, 50.0, 50.0]), "nothing there");
    let steps = e.undo.len();
    assert!(e.copy_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]));
    assert!(e.undo.len() == steps && e.clipboard_size() == Some((100.0, 100.0)), "copying isn't an edit");
    assert!(e.paste(&Affine::IDENTITY, (150.0, 170.0))); // 120 up
    assert_eq!(e.active_layer(), 1);
    assert_eq!(e.layer_order(), &[0, 1]);
    assert_scene_fresh(&e);
    let img = reopened(&mut e, &Affine::IDENTITY);
    assert!(dark(&img, 200, 100) > 0.9, "the original stays");
    assert!(dark(&img, 200, 220) > 0.9, "pasted 120 up");
    assert!(dark(&img, 160, 220) > 0.9);
    assert!(dark(&img, 120, 220) < 0.01 && dark(&img, 300, 220) < 0.01, "clipped to the selection");
    // The sketch layer is in the file, out of the display order.
    let doc = art_format::parse(&e.to_bytes(&Affine::IDENTITY)).unwrap().document;
    assert_eq!((doc.layers.len(), doc.sketch_layers.len(), doc.layer_order.len()), (3, 1, 2));
    // Undo removes the layer and the sketch; pasting again re-adds it.
    assert!(e.undo());
    assert_eq!((e.document().layers.len(), e.document().sketch_layers.len()), (1, 0));
    assert_scene_fresh(&e);
    assert!(e.redo());
    assert_eq!((e.document().layers.len(), e.document().sketch_layers.len()), (3, 1));
    assert_scene_fresh(&e);
    assert!(e.paste(&Affine::IDENTITY, (150.0, 0.0)));
    assert_eq!(e.document().sketch_layers.len(), 1, "pasting again reuses the sketch layer");
}

#[test]
fn selection_document_keeps_each_layers_selected_part_in_place() {
    let mut e = Editor::new();
    draw(&mut e, 100.0); // layer 0: x 50..350
    e.add_layer();
    draw(&mut e, 200.0); // layer 1, hidden below
    e.set_layer_name(1, "Top");
    e.set_layer_visible(1, false);
    e.set_layer_opacity(1, 0.5);
    e.add_layer(); // empty
    let ident = Affine::IDENTITY;
    assert!(e.selection_document(&ident, [600.0, 600.0, 20.0, 20.0]).is_none(), "nothing there");
    let rect = [150.0, 50.0, 100.0, 200.0];
    let mut out = e.selection_document(&ident, rect).expect("something selected");
    let d = out.document();
    assert_eq!(d.layer_order.len(), 3);
    let names: Vec<&str> = d.layer_order.iter().map(|&l| d.layers[l as usize].name.as_str()).collect();
    assert_eq!(names, ["Layer 1", "Top", "Layer 3"]);
    let top = &d.layers[d.layer_order[1] as usize];
    assert!(!top.visible && top.opacity == 0.5);
    assert!(out.pins().is_empty(), "pins aren't kept");
    // In place and clipped: shown, the bottom layer's stroke is there
    // inside the selection only.
    let img = reopened(&mut out, &ident);
    assert!(dark(&img, 200, 100) > 0.9, "selected part kept");
    assert!(dark(&img, 100, 100) < 0.01 && dark(&img, 300, 100) < 0.01, "clipped to the selection");
    // The hidden layer's part is in the file: showing it shows it.
    let top_index = out.document().layer_order[1];
    out.set_layer_visible(top_index, true);
    out.set_layer_opacity(top_index, 1.0);
    let img = reopened(&mut out, &ident);
    assert!(dark(&img, 200, 200) > 0.9 && dark(&img, 100, 200) < 0.01);
}

#[test]
fn cut_clears_the_selection() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    assert!(e.cut_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]));
    let img = reopened(&mut e, &Affine::IDENTITY);
    assert!(dark(&img, 200, 100) < 0.01, "cut");
    assert!(dark(&img, 100, 100) > 0.9 && dark(&img, 300, 100) > 0.9, "outside stays");
    assert!(e.undo());
    assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 100) > 0.9);
    e.set_layer_visible(0, false);
    assert!(!e.cut_selection(&Affine::IDENTITY, [150.0, 50.0, 100.0, 100.0]), "hidden layers refuse");
}

// Under a zoomed, rotated view the pasted pixels are the copied ones,
// moved by the paste offset on screen.
#[test]
fn selections_follow_the_view() {
    let view = Affine { a: 1.2, b: 0.5, c: -0.5, d: 1.2, tx: 120.0, ty: -60.0 };
    let mut e = Editor::new();
    let pts: Vec<Sample> =
        (0..=60).map(|i| Sample { x: 60.0 + i as f32 * 4.0, y: 120.0 + (i as f32 * 0.2).sin() * 30.0, pressure: 0.9 }).collect();
    e.begin_stroke(&view, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
    let rect = [120.0, 70.0, 90.0, 100.0];
    assert!(e.copy_selection(&view, rect));
    // Somewhere the stroke doesn't reach.
    assert!(e.paste(&view, (rect[0] + 150.0, rect[1] + 120.0)));
    let img = reopened(&mut e, &view);
    let mut worst = 0.0f32;
    let mut ink = 0;
    for y in (rect[1] as usize + 2)..(rect[1] + rect[3]) as usize - 2 {
        for x in (rect[0] as usize + 2)..(rect[0] + rect[2]) as usize - 2 {
            let (a, b) = (dark(&img, x, y), dark(&img, x + 150, y + 120));
            worst = worst.max((a - b).abs());
            ink += (a > 0.5) as usize;
        }
    }
    assert!(ink > 200, "something was selected");
    assert!(worst < 0.02, "pasted pixels differ by {worst}");
}

#[test]
fn moving_a_selection_cuts_and_pastes_in_place() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    let rect = [150.0, 50.0, 100.0, 100.0];
    // Not moved: nothing changes, nothing to undo.
    let steps = e.undo.len();
    assert!(e.begin_selection_transform(&Affine::IDENTITY, rect));
    assert!(e.moving_selection());
    assert!(!e.end_selection_transform());
    assert!(e.undo.len() == steps && !e.can_redo());
    assert_eq!(e.document().layers.len(), 1);
    assert_scene_fresh(&e);

    assert!(e.begin_selection_transform(&Affine::IDENTITY, rect));
    for dy in [10.0, 40.0, 80.0] {
        e.set_selection_transform(&Affine { ty: dy, ..Affine::IDENTITY }, 1.0);
        assert_scene_fresh(&e);
    }
    assert!(e.end_selection_transform());
    let img = reopened(&mut e, &Affine::IDENTITY);
    assert!(dark(&img, 200, 100) < 0.01, "moved away");
    assert!(dark(&img, 200, 180) > 0.9, "moved 80 up");
    assert!(dark(&img, 100, 100) > 0.9, "outside stays");
    assert_eq!(e.document().layers.len(), 2, "one layer and the sketch layer");

    // Moving it again: the second selection holds the first paste.
    assert!(e.begin_selection_transform(&Affine::IDENTITY, [150.0, 130.0, 100.0, 100.0]));
    e.set_selection_transform(&Affine { tx: 0.0, ty: -80.0, ..Affine::IDENTITY }, 1.0);
    assert!(e.end_selection_transform());
    assert_scene_fresh(&e);
    let img = reopened(&mut e, &Affine::IDENTITY);
    assert!(dark(&img, 200, 100) > 0.9 && dark(&img, 200, 180) < 0.01, "back where it was");

    // Undo goes back a move at a time.
    assert!(e.undo());
    assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 180) > 0.9);
    assert!(e.undo());
    assert!(dark(&reopened(&mut e, &Affine::IDENTITY), 200, 100) > 0.9);
    assert_scene_fresh(&e);
}

#[test]
fn clear_erases_the_layer_and_undoes() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    assert!(ink_at(&mut e, 200, 100) > 0.9);
    assert!(e.clear_active_layer());
    assert!(ink_at(&mut e, 200, 100) < 0.01, "cleared layer still has ink");
    assert_scene_fresh(&e);
    draw(&mut e, 200.0);
    assert!(ink_at(&mut e, 200, 200) > 0.9, "can draw after clearing");
    assert!(e.undo() && e.undo());
    assert!(ink_at(&mut e, 200, 100) > 0.9, "undo brings the stroke back");
    assert_scene_fresh(&e);
    assert!(e.redo());
    assert!(ink_at(&mut e, 200, 100) < 0.01);
    assert_scene_fresh(&e);
}

#[test]
fn clear_canvas_clears_every_layer_in_one_step() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    let top = e.add_layer();
    draw(&mut e, 200.0);
    e.set_layer_visible(top, false); // hidden layers are cleared too
    assert!(e.clear_canvas());
    assert!(ink_at(&mut e, 200, 100) < 0.01, "bottom layer still has ink");
    e.set_layer_visible(top, true);
    assert!(ink_at(&mut e, 200, 200) < 0.01, "hidden layer still has ink");
    assert_scene_fresh(&e);
    assert!(e.undo());
    assert!(ink_at(&mut e, 200, 100) > 0.9 && ink_at(&mut e, 200, 200) > 0.9, "one undo brings both back");
    assert_scene_fresh(&e);
}

#[test]
fn clear_and_merge_refuse_hidden_layers() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    e.add_layer();
    e.set_layer_visible(1, false);
    assert!(!e.clear_active_layer());
    assert!(!e.merge_active_layer_down());
    assert!(!e.can_redo());
}

#[test]
fn delete_hides_the_layer_and_undoes() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    let top = e.add_layer();
    draw(&mut e, 200.0);
    assert!(e.delete_active_layer());
    assert_eq!(e.layer_order(), &[0]);
    assert_eq!(e.active_layer(), 0);
    assert!(ink_at(&mut e, 200, 200) < 0.01, "deleted layer still shown");
    assert!(ink_at(&mut e, 200, 100) > 0.9);
    assert!(e.undo());
    assert_eq!(e.layer_order(), &[0, top]);
    assert_eq!(e.active_layer(), top);
    assert!(ink_at(&mut e, 200, 200) > 0.9);
    assert!(e.redo());
    assert_eq!(e.layer_order(), &[0]);
}

#[test]
fn deleting_the_only_layer_clears_it() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    assert!(e.delete_active_layer());
    assert_eq!(e.layer_order(), &[0]);
    assert!(ink_at(&mut e, 200, 100) < 0.01);
}

#[test]
fn merge_down_combines_layers_like_mischief() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    assert!(!e.merge_active_layer_down(), "bottom layer can't merge down");
    let top = e.add_layer();
    draw(&mut e, 200.0);
    e.set_layer_opacity(top, 0.5);
    let half = ink_at(&mut e, 200, 200);
    assert!(e.merge_active_layer_down());
    assert_eq!(e.layer_order(), &[0]);
    assert_eq!(e.active_layer(), 0);
    // Recorded on the layer below with both opacities, as in merge.art.
    let last = e.document().actions.last().unwrap();
    assert_eq!(last.layer, 0);
    assert!(matches!(last.kind, ActionKind::MergeLayer { from_layer, opacity_src, opacity_dst, zoom, .. }
        if from_layer == top && opacity_src == 0.5 && opacity_dst == 1.0 && zoom == 1.0));
    assert!((ink_at(&mut e, 200, 200) - half).abs() < 0.02, "merged look changed");
    assert!(ink_at(&mut e, 200, 100) > 0.9);
    assert_scene_fresh(&e);
    assert!(e.undo());
    assert_eq!(e.layer_order(), &[0, top]);
    assert_eq!(e.document().layers[top as usize].opacity, 0.5);
    assert_scene_fresh(&e);
    assert!(e.redo());
    assert_eq!(e.layer_order(), &[0]);
    assert_scene_fresh(&e);
}

#[test]
fn transforming_a_layer_moves_its_strokes_and_undoes() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    // Zoomed-in view: a 20 px move on screen is 10 canvas units.
    let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: 0.0, ty: 0.0 };
    let shift = Affine { tx: 0.0, ty: 200.0, ..Affine::IDENTITY };
    assert!(e.transform_active_layer(&view, &shift, 1.0));
    let m = Affine::from_matrix(&e.document().layers[0].matrix);
    assert!((m.ty - 100.0).abs() < 1e-4 && (m.a - 1.0).abs() < 1e-6, "{m:?}");
    assert!(ink_at(&mut e, 200, 100) < 0.01);
    assert!(ink_at(&mut e, 200, 200) > 0.9, "stroke didn't move with the layer");
    // Mischief's undo record: the old matrix and zoom.
    let last = e.document().actions.last().unwrap();
    assert!(matches!(last.kind, ActionKind::LayerTransform { matrix, zoom } if matrix == IDENTITY && zoom == 1.0));
    assert_scene_fresh(&e);
    // New strokes land where drawn, on the moved layer.
    draw(&mut e, 50.0);
    assert!(ink_at(&mut e, 200, 50) > 0.9);
    assert!(e.undo() && e.undo());
    assert_eq!(e.document().layers[0].matrix, IDENTITY);
    assert!(ink_at(&mut e, 200, 100) > 0.9);
    assert!(e.redo());
    assert!(ink_at(&mut e, 200, 200) > 0.9);
    // Uniform scale about a point multiplies the zoom.
    let scale = Affine { a: 2.0, d: 2.0, ..Affine::IDENTITY };
    assert!(e.transform_active_layer(&Affine::IDENTITY, &scale, 2.0));
    assert_eq!(e.document().layers[0].zoom, 2.0);
    e.set_layer_visible(0, false);
    assert!(!e.transform_active_layer(&Affine::IDENTITY, &shift, 1.0));
}

#[test]
fn shapes_are_recorded_like_mischief_and_drawn() {
    let s = |x: f32, y: f32| Sample { x, y, pressure: 1.0 };
    let mut e = Editor::new();
    // Zoomed 2x: shapes are in input pixels, mapped by the pen transform.
    let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: 0.0, ty: 0.0 };
    let rect = Shape::Rect { cx: 200.0, cy: 200.0, w: 200.0, h: 100.0, angle: 0.0 };
    e.set_live_shape(&view, Some(&rect));
    let live = e.live_scene().marker.clone();
    assert!(!live.is_empty(), "no live preview");
    e.add_shape(&view, &rect);
    assert!(e.live_scene().ops.is_empty(), "preview not cleared");
    // The preview is exactly the shape's final geometry.
    assert!(e.scene().marker.ends_with(&live));
    assert!(matches!(e.document().actions.last().unwrap().kind,
        ActionKind::Rect { x, y, w, h, angle } if (x, y, w, h, angle) == (200.0, 200.0, 200.0, 100.0, 0.0)));
    // Canvas: centre (100, 100), 100 x 50; edges inked, middle not.
    assert!(ink_at(&mut e, 50, 100) > 0.9, "left edge");
    assert!(ink_at(&mut e, 100, 125) > 0.9, "top edge");
    assert!(ink_at(&mut e, 100, 100) < 0.01, "inside");

    e.add_shape(&Affine::IDENTITY, &Shape::Ellipse { cx: 300.0, cy: 150.0, w: 100.0, h: 100.0, angle: 0.0 });
    assert!(ink_at(&mut e, 350, 150) > 0.9 && ink_at(&mut e, 300, 150) < 0.01);
    e.add_shape(&Affine::IDENTITY, &Shape::Line([s(20.0, 250.0), s(380.0, 250.0)]));
    assert!(ink_at(&mut e, 200, 250) > 0.9);
    let tri = vec![s(20.0, 20.0), s(120.0, 20.0), s(70.0, 60.0)];
    e.add_shape(&Affine::IDENTITY, &Shape::Polyline { points: tri.clone(), closed: true });
    assert!(ink_at(&mut e, 45, 40) > 0.5, "closing edge drawn");
    assert!(matches!(&e.document().actions.last().unwrap().kind, ActionKind::Polyline { code: 4, points } if points.len() == 3));
    assert_scene_fresh(&e);
    assert!(e.undo());
    assert!(ink_at(&mut e, 45, 40) < 0.01);
    assert_scene_fresh(&e);
}

#[test]
fn turned_shapes_keep_their_angle_and_draw_turned() {
    let mut e = Editor::new();
    // 200 x 100, turned a quarter: 100 wide and 200 tall on the canvas.
    e.add_shape(&Affine::IDENTITY, &Shape::Rect { cx: 250.0, cy: 150.0, w: 200.0, h: 100.0, angle: 90.0 });
    assert!(matches!(e.document().actions.last().unwrap().kind, ActionKind::Rect { angle: 90.0, .. }));
    assert!(ink_at(&mut e, 200, 150) > 0.9, "left edge, now 50 from the centre");
    assert!(ink_at(&mut e, 250, 250) > 0.9, "top edge, now 100 from the centre");
    assert!(ink_at(&mut e, 150, 150) < 0.01, "where the unturned left edge was");
    // An ellipse 160 x 60 turned a quarter: its long axis is vertical.
    e.add_shape(&Affine::IDENTITY, &Shape::Ellipse { cx: 100.0, cy: 150.0, w: 160.0, h: 60.0, angle: 90.0 });
    assert!(ink_at(&mut e, 100, 230) > 0.9 && ink_at(&mut e, 130, 150) > 0.9);
    assert!(ink_at(&mut e, 180, 150) < 0.01, "where the unturned right end was");
    assert_scene_fresh(&e);
}

#[test]
fn undoing_a_stroke_keeps_later_opacity_changes() {
    let mut e = Editor::new();
    draw(&mut e, 100.0);
    e.set_layer_opacity(0, 0.3);
    assert!(e.undo());
    assert_eq!(e.document().layers[0].opacity, 0.3);
}
