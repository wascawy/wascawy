// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use art_format::Rgb;
use pen_core::Sample;

use crate::affine::Affine;
use crate::editor::Editor;

fn draw(e: &mut Editor, y: f32) {
    let pts: Vec<Sample> = (0..=20).map(|i| Sample { x: 50.0 + i as f32 * 5.0, y, pressure: 0.9 }).collect();
    e.begin_stroke(&Affine::IDENTITY, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
}

#[test]
fn a_beat_per_stroke_and_pen_changes_take_none() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    let mut tool = e.tool();
    tool.color = Rgb { r: 200, g: 0, b: 0 };
    e.set_tool(tool);
    draw(&mut e, 20.0);
    draw(&mut e, 30.0);
    let p = e.playback();
    assert_eq!(p.beats().len(), 3);
    assert_eq!((0..=4).map(|b| p.ops_at(b)).collect::<Vec<_>>(), [0, 1, 2, 3, 3]);
    assert_eq!(p.ops_at(3), e.scene().ops.len());
}

#[test]
fn undone_strokes_are_not_played() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    draw(&mut e, 20.0);
    e.undo();
    draw(&mut e, 30.0);
    assert_eq!(e.playback().beats().len(), 2);
}

#[test]
fn layer_moves_happen_in_their_place() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    let shift = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 40.0, ty: 0.0 };
    assert!(e.transform_active_layer(&Affine::IDENTITY, &shift, 1.0));
    draw(&mut e, 20.0);
    let p = e.playback();
    assert_eq!(p.beats().len(), 3, "stroke, move, stroke");
    let tx = |b| p.layers_at(b)[0].matrix.tx;
    assert_eq!([tx(0), tx(1), tx(2), tx(3)], [0.0, 0.0, 40.0, 40.0]);
}

#[test]
fn merged_layers_show_until_their_merge() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    let upper = e.add_layer();
    draw(&mut e, 20.0);
    e.set_layer_opacity(0, 0.5);
    e.set_layer_opacity(upper, 0.25);
    assert!(e.merge_active_layer_down());
    e.set_layer_opacity(0, 0.75);
    assert_eq!(e.scene().order, [0]);

    let p = e.playback();
    assert_eq!(p.order(), [0, upper]);
    assert_eq!(p.beats().len(), 3, "stroke, stroke, merge");
    let before = p.layers_at(2);
    assert_eq!((before[0].opacity, before[upper as usize].opacity), (0.5, 0.25));
    assert!(before[upper as usize].visible);
    assert_eq!(p.layers_at(3)[0].opacity, 0.75, "after the merge: as now");
}

#[test]
fn merges_of_merged_layers_stack_in_order() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    let b = e.add_layer();
    draw(&mut e, 20.0);
    let c = e.add_layer();
    draw(&mut e, 30.0);
    assert!(e.merge_active_layer_down()); // c into b
    assert!(e.merge_active_layer_down()); // b into 0
    assert_eq!(e.playback().order(), [0, b, c]);
}

#[test]
fn hidden_layers_stay_hidden() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    let upper = e.add_layer();
    draw(&mut e, 20.0);
    e.set_layer_visible(upper, false);
    let p = e.playback();
    assert!((0..=2).all(|b| !p.layers_at(b)[upper as usize].visible));
}

#[test]
fn each_beat_is_the_scene_of_the_log_up_to_it() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    e.add_layer();
    draw(&mut e, 20.0);
    assert!(e.clear_active_layer());
    draw(&mut e, 30.0);
    assert!(e.merge_active_layer_down());
    draw(&mut e, 40.0);
    let p = e.playback();
    let d = e.document();
    for (b, beat) in p.beats().iter().enumerate() {
        let mut prefix = d.clone();
        prefix.actions.truncate(beat.action + 1);
        let built = crate::gpu::build(&prefix, &crate::replay::replay(&prefix), 1.0);
        assert_eq!(p.ops_at(b + 1), built.ops.len(), "beat {b}");
        assert_eq!(e.scene().op_actions[..built.ops.len()], built.op_actions[..], "beat {b}");
    }
}

fn draw_at(e: &mut Editor, view: &Affine, y: f32, len: f32) {
    let n = 20;
    let pts: Vec<Sample> = (0..=n).map(|i| Sample { x: 20.0 + i as f32 * len / n as f32, y, pressure: 0.9 }).collect();
    e.begin_stroke(view, pts[0]);
    for &p in &pts[1..] {
        e.add_sample(p);
    }
    e.end_stroke();
}

#[test]
fn timing_leads_in_draws_and_holds() {
    let mut e = Editor::new();
    for i in 0..10 {
        draw(&mut e, 10.0 + i as f32 * 10.0);
    }
    let p = e.playback();
    let total = 30.0;
    let (lead, hold) = super::lead_in_and_hold(total);
    assert_eq!((lead, hold), (1.0, 3.0));
    assert_eq!(p.beat_at(0.0, total), 0);
    assert_eq!(p.beat_at(lead - 0.01, total), 0, "blank during the lead-in");
    assert_eq!(p.beat_at(lead, total), 1, "the first beat when it ends");
    assert_eq!(p.beat_at(total - hold, total), 10, "everything for the hold");
    assert_eq!(p.beat_at(total + 5.0, total), 10);
    // Equal strokes share the drawing time equally.
    assert_eq!(p.beat_at(lead + (total - lead - hold) * 0.55, total), 6);
    let mut last = 0;
    for k in 0..=300 {
        let b = p.beat_at(k as f64 * 0.1, total);
        assert!(b >= last, "never goes back");
        last = b;
    }
    for b in 0..=10 {
        assert_eq!(p.beat_at(p.time_of(b, total), total), b, "time_of({b})");
    }
}

#[test]
fn longer_strokes_take_longer_whatever_the_zoom() {
    let mut e = Editor::new();
    draw_at(&mut e, &Affine::IDENTITY, 10.0, 100.0);
    draw_at(&mut e, &Affine::IDENTITY, 20.0, 400.0);
    // 100 screen pixels drawn zoomed in 4×: 25 canvas units, but the same
    // hand movement as the first.
    let zoomed = Affine { a: 4.0, b: 0.0, c: 0.0, d: 4.0, tx: 0.0, ty: 0.0 };
    draw_at(&mut e, &zoomed, 30.0, 100.0);
    let w: Vec<f64> = e.playback().beats().iter().map(|b| b.weight).collect();
    assert!((w[1] / w[0] - 2.0).abs() < 0.05, "√ of the length: {w:?}");
    assert!((w[2] / w[0] - 1.0).abs() < 0.05, "screen length, not canvas: {w:?}");
}

#[test]
fn short_playbacks_keep_some_drawing_time() {
    let (lead, hold) = super::lead_in_and_hold(5.0);
    assert!(lead + hold < 2.0);
    let (lead, hold) = super::lead_in_and_hold(600.0);
    assert_eq!((lead, hold), (1.0, 3.0));
}
