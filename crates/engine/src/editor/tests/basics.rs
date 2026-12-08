// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use crate::editor::*;
use crate::render::{RenderOptions, render};

fn s(x: f32, y: f32, p: f32) -> Sample {
    Sample { x, y, pressure: p }
}

fn draw(editor: &mut Editor, view: &Affine, pts: &[Sample]) {
    editor.begin_stroke(view, pts[0]);
    for &p in &pts[1..] {
        editor.add_sample(p);
    }
    editor.end_stroke();
}

/// Darkness (0..1) of the output pixel containing output point (x, y).
fn ink_at(editor: &mut Editor, view: &Affine, x: f64, y: f64) -> f32 {
    let bytes = editor.to_bytes(view);
    let doc = art_format::parse(&bytes).unwrap().document;
    let img = render(&doc, &replay(&doc), 400, 300, RenderOptions::default());
    1.0 - img.get(x as usize, 300 - 1 - y as usize).r
}

#[test]
fn new_document_round_trips() {
    let mut e = Editor::new();
    let bytes = e.to_bytes(&Affine::IDENTITY);
    let art = art_format::parse(&bytes).unwrap();
    assert_eq!(art.document.layers.len(), 1);
    assert_eq!(art_format::write(&art), bytes);
}

#[test]
fn strokes_land_where_drawn_at_any_view() {
    // Zoomed in 2× and panned: a stroke along output y = 150.
    let view = Affine { a: 2.0, b: 0.0, c: 0.0, d: 2.0, tx: -100.0, ty: 20.0 };
    let mut e = Editor::new();
    let line: Vec<Sample> = (0..=60).map(|i| s(50.0 + i as f32 * 5.0, 150.0, 0.9)).collect();
    draw(&mut e, &view, &line);
    assert!(ink_at(&mut e, &view, 200.0, 150.0) > 0.9, "no ink on the stroke");
    assert!(ink_at(&mut e, &view, 200.0, 200.0) < 0.01, "ink away from the stroke");
    // Recorded like Mischief: a pen transform with zoom 1/2.
    let actions = &e.document().actions;
    assert!(actions.iter().any(|a| matches!(a.kind, ActionKind::PenTransform { zoom, .. } if (zoom - 0.5).abs() < 1e-6)));
}

#[test]
fn pen_state_is_written_only_when_it_changes() {
    let mut e = Editor::new();
    let line = [s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)];
    draw(&mut e, &Affine::IDENTITY, &line);
    let after_first = e.document().actions.len();
    draw(&mut e, &Affine::IDENTITY, &line);
    assert_eq!(e.document().actions.len(), after_first + 1, "second stroke should only add the stroke");
    let mut tool = e.tool();
    tool.color = Rgb { r: 255, g: 0, b: 0 };
    e.set_tool(tool);
    draw(&mut e, &Affine::IDENTITY, &line);
    assert_eq!(e.document().actions.len(), after_first + 3, "colour change adds one action");
}

#[test]
fn undo_removes_the_last_stroke() {
    let mut e = Editor::new();
    let before = e.document().actions.len();
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
    assert!(e.undo());
    assert_eq!(e.document().actions.len(), before);
    assert!(!e.undo());
}

#[test]
fn redo_restores_strokes_and_layers() {
    let mut e = Editor::new();
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
    let layer = e.add_layer();
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 50.0, 1.0), s(100.0, 50.0, 1.0)]);
    let full = e.document().actions.len();
    assert!(e.undo() && e.undo());
    assert_eq!(e.document().layers.len(), 1);
    assert_eq!(e.active_layer(), 0);
    assert!(e.redo() && e.redo());
    assert_eq!(e.document().actions.len(), full);
    assert_eq!(e.active_layer(), layer);
    assert!(!e.redo());
}

#[test]
fn new_layers_get_their_own_pen_state_and_save() {
    let mut e = Editor::new();
    let line = [s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)];
    draw(&mut e, &Affine::IDENTITY, &line);
    let layer = e.add_layer();
    let before = e.document().actions.len();
    draw(&mut e, &Affine::IDENTITY, &line);
    // Like Mischief: transform, settings, colour, eraser, then the stroke.
    assert_eq!(e.document().actions.len(), before + 5);
    assert!(e.document().actions[before..].iter().all(|a| a.layer == layer));
    let bytes = e.to_bytes(&Affine::IDENTITY);
    let doc = art_format::parse(&bytes).unwrap().document;
    assert_eq!(doc.layers.len(), 2);
    assert_eq!(doc.layer_order, vec![0, 1]);
}

/// The scene built incrementally (strokes, layers, undo, redo) matches
/// one built from scratch from the same document.
#[test]
fn incremental_scene_matches_a_rebuild() {
    let view = Affine { a: 1.5, b: 0.2, c: -0.2, d: 1.5, tx: 30.0, ty: -10.0 };
    let mut e = Editor::new();
    let line = |y: f32| -> Vec<Sample> { (0..40).map(|i| s(10.0 + i as f32 * 6.0, y + (i as f32 * 0.3).sin() * 20.0, 0.7)).collect() };
    draw(&mut e, &view, &line(50.0));
    let mut tool = e.tool();
    tool.kind = 2;
    e.set_tool(tool);
    draw(&mut e, &view, &line(120.0));
    e.add_layer();
    tool.kind = 1;
    e.set_tool(tool);
    draw(&mut e, &Affine::IDENTITY, &line(200.0));
    assert!(e.undo() && e.undo());
    assert!(e.redo());
    draw(&mut e, &view, &line(260.0));
    let d = e.document();
    let fresh = gpu::build(d, &replay(d), e.cache.px_per_unit);
    let s = e.scene();
    assert_eq!(format!("{:?}", s.ops), format!("{:?}", fresh.ops));
    assert_eq!((&s.marker, &s.chisel, &s.pencil, &s.fill), (&fresh.marker, &fresh.chisel, &fresh.pencil, &fresh.fill));
    assert_eq!(format!("{:?}{:?}", s.layers, s.order), format!("{:?}{:?}", fresh.layers, fresh.order));
}

#[test]
fn take_sync_reports_the_unchanged_prefix() {
    let mut e = Editor::new();
    assert_eq!(e.take_sync(), [0; 5]);
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
    let after_one = e.scene().lens();
    assert_eq!(e.take_sync(), [0; 5]);
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 50.0, 1.0), s(100.0, 50.0, 1.0)]);
    assert_eq!(e.take_sync(), after_one);
    // Undo then a new stroke: the undone part counts as changed.
    e.undo();
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 90.0, 1.0), s(100.0, 99.0, 1.0)]);
    assert_eq!(e.take_sync(), after_one);
}

#[test]
fn preview_has_ink() {
    let img = brush_preview(Tool::default(), 120, 40, Rgb { r: 255, g: 255, b: 255 });
    let dark = (0..40).flat_map(|y| (0..120).map(move |x| (x, y))).filter(|&(x, y)| img.get(x, y).r < 0.5).count();
    assert!(dark > 100, "{dark}");
}

#[test]
fn wild_points_are_left_out_of_strokes() {
    // Code review finding 7: a 10⁹ px jump wrote 2 million steps, and
    // an infinite coordinate never left the loop.
    let stroke =
        encode_stroke(&[s(0.0, 0.0, 1.0), s(1.0e9, 0.0, 1.0), s(f32::INFINITY, 0.0, 1.0), s(f32::NAN, 5.0, 1.0), s(10.0, 0.0, 1.0)])
            .unwrap();
    assert_eq!(stroke.steps.len(), 1);
    assert_eq!(stroke.points().last().unwrap().0, 10.0);
    assert!(encode_stroke(&[s(f32::NAN, 0.0, 1.0), s(3.0, 4.0, 1.0)]).is_some_and(|st| st.start.x == 3.0));
    assert!(encode_stroke(&[s(f32::NAN, 0.0, 1.0)]).is_none());
    // A layer scaled to nothing has no inverse: views fall back to the
    // identity instead of inf or NaN.
    let flat = Affine { a: 0.0, b: 0.0, c: 0.0, d: 0.0, tx: 5.0, ty: 5.0 };
    assert!(flat.try_inverse().is_none());
    assert_eq!(flat.inverse(), Affine::IDENTITY);
    let mut e = Editor::new();
    e.art.document.layers[0].matrix = to_matrix(&flat);
    draw(&mut e, &Affine::IDENTITY, &[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]);
    let bytes = e.to_bytes(&Affine::IDENTITY);
    let doc = art_format::parse(&bytes).unwrap().document;
    assert!(doc.actions.iter().all(|a| match &a.kind {
        ActionKind::PenTransform { matrix, zoom } => matrix.iter().all(|v| v.is_finite()) && zoom.is_finite(),
        _ => true,
    }));
}

/// A document whose sketch layer holds a stroke and `copies` pastes of
/// itself, pasted once onto layer 0.
fn self_pasting(copies: usize) -> ArtFile {
    let mut art = empty_document();
    let d = &mut art.document;
    let mut sketch = d.layers[0].clone();
    sketch.name = "Sketch Layer".into();
    d.layers.push(sketch);
    let paste =
        ActionKind::Paste { from_layer: 1, rect: [0.0, 0.0, 400.0, 300.0], matrix1: IDENTITY, zoom1: 1.0, matrix2: IDENTITY, zoom2: 1.0 };
    let stroke = encode_stroke(&[s(10.0, 10.0, 1.0), s(100.0, 10.0, 1.0)]).unwrap();
    let mut actions = vec![ActionKind::Stroke(stroke)];
    actions.extend(std::iter::repeat_n(paste.clone(), copies));
    d.sketch_layers.push(SketchLayer { layer: 1, actions });
    d.actions.push(Action { layer: 0, kind: paste });
    art
}

/// Code review findings 1 and 6 for a sketch that pastes itself (only in
/// damaged or crafted files): it can't be drawn from an image of itself,
/// so pastes that multiply are refused with a warning instead of freezing
/// the app, and pastes cut off at the depth limit say so. (Other costly
/// pastes are drawn from an image: `tests/pastes.rs`.)
#[test]
fn pastes_that_multiply_are_refused_with_a_warning() {
    let started = std::time::Instant::now();
    let e = Editor::from_art(self_pasting(2)); // 2^32 copies
    assert!(started.elapsed().as_secs_f64() < 5.0);
    assert!(e.scene().ops.len() < 10, "{} ops", e.scene().ops.len());
    assert!(e.scene().warnings.iter().any(|w| w.contains("paste not drawn")), "{:?}", e.scene().warnings);
    let d = e.document();
    let _ = render(d, &replay(d), 100, 100, RenderOptions::default());
    assert!(started.elapsed().as_secs_f64() < 5.0);

    let e = Editor::from_art(self_pasting(1)); // a chain, cut at the depth limit
    assert!(e.scene().warnings.iter().any(|w| w.contains("nested more than 32 deep")), "{:?}", e.scene().warnings);
    let strokes = e.scene().ops.iter().filter(|o| matches!(o, gpu::GpuOp::Stroke(_))).count();
    assert_eq!(strokes, crate::replay::MAX_PASTE_DEPTH);
}

#[test]
fn long_layer_names_keep_whole_characters() {
    let mut e = Editor::new();
    let name = "画".repeat(100); // 300 bytes
    e.set_layer_name(0, &name);
    let kept = e.document().layers[0].name.clone();
    assert_eq!(kept, "画".repeat(85)); // 255 bytes
    let doc = art_format::parse(&e.to_bytes(&Affine::IDENTITY)).unwrap().document;
    assert_eq!(doc.layers[0].name, kept, "no replacement character after reopening");
    e.set_layer_name(0, "a\0b");
    assert_eq!(e.document().layers[0].name, "ab");
}

#[test]
fn long_moves_are_split_into_valid_steps() {
    let stroke = encode_stroke(&[s(0.0, 0.0, 1.0), s(2000.0, -1500.0, 0.5)]).unwrap();
    assert!(stroke.steps.len() >= 4);
    let end = stroke.points().last().unwrap();
    assert!((end.0 - 2000.0).abs() < 0.05 && (end.1 + 1500.0).abs() < 0.05, "{end:?}");
}
