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
fn hidden_layers_show_until_the_last_change_to_them() {
    // A sketch on the lower layer, drawn over on the upper, then hidden.
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    draw(&mut e, 12.0);
    let upper = e.add_layer();
    draw(&mut e, 20.0);
    draw(&mut e, 22.0);
    e.set_layer_visible(0, false);
    let p = e.playback();
    assert_eq!(p.beats().len(), 4); // its strokes take time
    let shows = |b: usize| p.layers_at(b)[0].visible;
    assert!(shows(1) && shows(2)); // while drawn
    assert!(!shows(3) && !shows(4)); // then hidden, as it ends
    assert!((0..=4).all(|b| p.layers_at(b)[upper as usize].visible));
}

#[test]
fn hidden_layers_moved_later_show_until_the_move() {
    let mut e = Editor::new();
    draw(&mut e, 10.0);
    e.add_layer();
    draw(&mut e, 20.0);
    e.set_active_layer(0);
    assert!(e.transform_active_layer(&Affine::IDENTITY, &Affine { tx: 5.0, ..Affine::IDENTITY }, 1.0));
    e.set_layer_visible(0, false);
    let p = e.playback();
    assert_eq!(p.beats().len(), 3);
    assert!(p.layers_at(2)[0].visible && p.layers_at(3)[0].visible);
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

fn zoom_and_angle(v: &Affine) -> (f64, f64) {
    ((v.a * v.d - v.b * v.c).abs().sqrt(), v.b.atan2(v.a))
}

/// Thirty strokes in the plain view, then thirty drawn zoomed in 8× and
/// turned, on a small patch elsewhere.
fn overview_then_detail() -> Editor {
    let mut e = Editor::new();
    for i in 0..30 {
        draw_at(&mut e, &Affine::IDENTITY, 10.0 + i as f32 * 10.0, 400.0);
    }
    let (c, s) = (0.6f64.cos() * 8.0, 0.6f64.sin() * 8.0);
    // Canvas (1000, 1000) at screen (100, 100).
    let detail = Affine { a: c, b: s, c: -s, d: c, tx: 100.0 - (c - s) * 1000.0, ty: 100.0 - (s + c) * 1000.0 };
    for i in 0..30 {
        draw_at(&mut e, &detail, 10.0 + i as f32 * 10.0, 200.0);
    }
    e
}

#[test]
fn the_whole_drawing_camera_is_upright_and_still() {
    let e = overview_then_detail();
    let p = e.playback();
    let size = (800.0, 600.0);
    let cam = p.camera(30.0, size, false);
    let v = cam.at(0.0);
    assert_eq!(v.b, 0.0);
    assert!([7.5, 15.0, 30.0].iter().all(|&t| cam.at(t) == v));
    // The finished drawing inside the window, but for the margin.
    let w = p.whole.unwrap();
    for (x, y) in [(w[0], w[1]), (w[2], w[3])] {
        let (ox, oy, _) = v.apply((x, y, 0.0));
        assert!(ox >= 0.05 * size.0 - 0.01 && ox <= 0.95 * size.0 + 0.01, "{ox}");
        assert!(oy >= 0.05 * size.1 - 0.01 && oy <= 0.95 * size.1 + 0.01, "{oy}");
    }
}

#[test]
fn the_follow_camera_sees_strokes_as_they_were_drawn() {
    let e = overview_then_detail();
    let p = e.playback();
    let (total, size) = (40.0, (800.0, 600.0));
    let cam = p.camera(total, size, true);
    let whole = zoom_and_angle(&p.camera(total, size, false).at(0.0)).0;
    // Overview strokes: as the artist saw them, upright and no closer.
    let (z, a) = zoom_and_angle(&cam.at(p.time_of(15, total)));
    assert!(z <= 1.0 + 1e-9 && z >= whole && a.abs() < 1e-6, "overview {z} {a}");
    // Detail: much closer, turned as drawn, no closer than drawn.
    let (z, a) = zoom_and_angle(&cam.at(p.time_of(50, total)));
    assert!(z > 4.0 && z <= 8.0 + 1e-6 && (a - 0.6).abs() < 1e-6, "detail {z} {a}");
    // It ends on the whole drawing, upright.
    assert_eq!(cam.at(total), p.camera(total, size, false).at(total));
    // Each stroke lands on screen as it appears.
    for (k, f) in p.frames.iter().enumerate() {
        let b = f.unwrap().bounds;
        let v = cam.at(p.time_of(k + 1, total));
        let (x, y, _) = v.apply(((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0, 0.0));
        assert!(x > 0.0 && x < size.0 && y > 0.0 && y < size.1, "stroke {k} at {x}, {y}");
    }
    // And it moves smoothly: no jumps from one frame to the next.
    let mut last = cam.at(0.0);
    for i in 1..=(total * 60.0) as usize {
        let v = cam.at(i as f64 / 60.0);
        let ((z0, a0), (z1, a1)) = (zoom_and_angle(&last), zoom_and_angle(&v));
        let (cx, cy, _) = v.apply(last.inverse().apply((size.0 / 2.0, size.1 / 2.0, 0.0)));
        assert!((z1 / z0).ln().abs() < 0.15 && super::camera::wrap(a1 - a0).abs() < 0.08, "frame {i}");
        assert!((cx - size.0 / 2.0).hypot(cy - size.1 / 2.0) < 120.0, "frame {i}: pans {cx}, {cy}");
        last = v;
    }
}

#[test]
fn both_cameras_end_on_the_saved_view() {
    let e = overview_then_detail();
    // Saved turned, flipped and zoomed, in a 400 × 300 window.
    let (c, s) = (0.9f64.cos() * 0.5, 0.9f64.sin() * 0.5);
    let saved = Affine { a: c, b: s, c: s, d: -c, tx: 120.0, ty: 80.0 };
    let mut p = e.playback();
    p.set_end_view(saved, (400.0, 300.0));
    let centre = saved.inverse().apply((200.0, 150.0, 0.0));
    let (total, size) = (30.0, (800.0, 600.0));
    for follow in [true, false] {
        let cam = p.camera(total, size, follow);
        let v = cam.at(total);
        // The same view, centred on the same point of the drawing.
        for (x, y) in [(v.a, saved.a), (v.b, saved.b), (v.c, saved.c), (v.d, saved.d)] {
            assert!((x - y).abs() < 1e-9, "follow {follow}: {v:?}");
        }
        let (x, y, _) = v.apply(centre);
        assert!((x - 400.0).abs() < 1e-6 && (y - 300.0).abs() < 1e-6, "follow {follow}: {x}, {y}");
        // Until the drawing is done, the whole-drawing camera stays upright.
        if !follow {
            assert!(cam.at(0.0) == cam.at(20.0) && cam.at(0.0).b == 0.0);
        }
    }
}
