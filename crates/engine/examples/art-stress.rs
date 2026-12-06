// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Performance stress test.
//!
//!   art-stress gen out.art STROKES [SEED]   write a synthetic drawing
//!   art-stress bench file.art               time editing operations on it
//!
//! `gen` writes random scribbles (marker, pencil and chisel, varied sizes,
//! 20–300 points each) over a 6000 × 4000 unit area, directly into the
//! action log, so generating is fast even for large counts. `bench` opens
//! the file in the editor and times what a user does: opening, drawing a
//! stroke (live updates and the end-of-stroke rebuild), undo, and copying
//! the scene for the render thread. GPU frame times are measured by the app:
//! `wascawy --benchmark file.art`.

use std::time::{Duration, Instant};

use art_format::{Action, ActionKind, PenSettings, Rgb};
use pen_core::Sample;
use wascawy_engine::affine::Affine;
use wascawy_engine::editor::{Editor, empty_document, encode_stroke};

/// Small deterministic generator (xorshift), so runs are repeatable.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

/// A wandering, smoothly curving scribble.
fn scribble(rng: &mut Rng, (w, h): (f64, f64)) -> Vec<Sample> {
    let n = rng.range(20.0, 300.0) as usize;
    let (mut x, mut y) = (rng.range(0.0, w), rng.range(0.0, h));
    let mut heading = rng.range(0.0, std::f64::consts::TAU);
    let mut turn = 0.0;
    let step = rng.range(1.5, 6.0);
    let phase = rng.range(0.0, 6.0);
    (0..n)
        .map(|i| {
            turn = (turn + rng.range(-0.05, 0.05)).clamp(-0.2, 0.2);
            heading += turn;
            x += step * heading.cos();
            y += step * heading.sin();
            let p = 0.55 + 0.4 * (i as f64 * 0.05 + phase).sin();
            Sample { x: x as f32, y: y as f32, pressure: p as f32 }
        })
        .collect()
}

fn generate(out: &str, strokes: usize, seed: u64) {
    let mut art = empty_document();
    let mut rng = Rng(seed.max(1) * 0x9E37_79B9_7F4A_7C15);
    let actions = &mut art.document.actions;
    actions.push(Action {
        layer: 0,
        kind: ActionKind::PenTransform { matrix: wascawy_engine::editor::to_matrix(&Affine::IDENTITY), zoom: 1.0 },
    });
    actions.push(Action { layer: 0, kind: ActionKind::PenEraser(false) });
    let mut points = 0;
    for i in 0..strokes {
        // Change pen every few strokes, like real drawing.
        if i % 7 == 0 {
            let kind = [0, 0, 1, 1, 2][(rng.next() * 5.0) as usize];
            let settings = PenSettings {
                noise: if kind == 1 { 0.3 } else { 0.0 },
                size: rng.range(2.0, 40.0) as f32,
                size_min: rng.range(0.2, 1.0) as f32,
                opacity: rng.range(0.3, 1.0) as f32,
                opacity_min: 0.0,
            };
            actions.push(Action { layer: 0, kind: ActionKind::PenSettings { kind, settings } });
            let v = (rng.next() * 200.0) as u8;
            actions.push(Action { layer: 0, kind: ActionKind::PenColor(Rgb { r: v, g: v / 2, b: 255 - v }) });
        }
        let pts = scribble(&mut rng, (6000.0, 4000.0));
        points += pts.len();
        if let Some(stroke) = encode_stroke(&pts) {
            actions.push(Action { layer: 0, kind: ActionKind::Stroke(stroke) });
        }
    }
    // A view that shows the whole area in a 1500 × 1000 window.
    art.document.view_matrix = wascawy_engine::editor::to_matrix(&Affine { a: 0.25, b: 0.0, c: 0.0, d: 0.25, tx: 0.0, ty: 0.0 });
    art.document.view_zoom = 0.25;
    let bytes = art_format::write(&art);
    std::fs::write(out, &bytes).expect("write");
    println!("wrote {out}: {strokes} strokes, {points} points, {} KB", bytes.len() / 1024);
}

fn ms(d: Duration) -> String {
    format!("{:8.2} ms", d.as_secs_f64() * 1000.0)
}

fn bench(path: &str) {
    let bytes = std::fs::read(path).expect("read");
    let t = Instant::now();
    let mut editor = Editor::from_bytes(&bytes).expect("parse");
    let open = t.elapsed();
    let scene = editor.scene();
    let floats = scene.marker.len() + scene.chisel.len() + scene.pencil.len() + scene.fill.len();
    println!(
        "{path}: {} actions, {} GPU ops, {:.1} MB geometry",
        editor.document().actions.len(),
        scene.ops.len(),
        (floats * 4) as f64 / 1e6
    );
    println!("  open (parse + replay + GPU geometry) {}", ms(open));

    let t = Instant::now();
    let copy = editor.scene().clone();
    println!("  copy scene for the render thread     {}", ms(t.elapsed()));
    drop(copy);

    // Draw a 300-sample stroke at the saved view, as the pen would.
    let view = Affine::from_matrix(&editor.document().view_matrix);
    let mut rng = Rng(42);
    let pts = scribble(&mut rng, (1500.0, 1000.0));
    let pts: Vec<Sample> = pts.iter().cycle().take(300).copied().collect();
    let t = Instant::now();
    editor.begin_stroke(&view, pts[0]);
    let mut slowest = Duration::ZERO;
    let mut last = Duration::ZERO;
    for &p in &pts[1..] {
        let s = Instant::now();
        editor.add_sample(p);
        last = s.elapsed();
        slowest = slowest.max(last);
    }
    let live = t.elapsed();
    println!("  live stroke: 300 samples              {}  (last sample {}, slowest {})", ms(live), ms(last).trim(), ms(slowest).trim());
    let t = Instant::now();
    editor.end_stroke();
    println!("  end stroke                            {}", ms(t.elapsed()));
    let t = Instant::now();
    editor.undo();
    println!("  undo                                  {}", ms(t.elapsed()));
    println!("  (at 120 Hz a frame is 8.3 ms; pen samples arrive every ~4–8 ms)");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gen") if args.len() >= 3 => {
            generate(&args[1], args[2].parse().expect("STROKES"), args.get(3).map_or(1, |s| s.parse().expect("SEED")))
        }
        Some("bench") if args.len() >= 2 => bench(&args[1]),
        _ => {
            eprintln!("usage: art-stress gen out.art STROKES [SEED] | art-stress bench file.art");
            std::process::exit(2);
        }
    }
}
