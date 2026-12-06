// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Renders an .art file and compares it with an image exported from
//! Mischief at zoom 1 (export pixels = canvas units, origin at canvas 0,0).
//!
//!   cargo run --release -p wascawy-engine --example art-compare -- \
//!       samples/brushes.art samples/brushes.png [out-dir] [--no-fit] [--no-quantize] [--show-hidden]
//!
//! `--show-hidden` makes hidden layers visible, for exports taken before a
//! layer was hidden.
//!
//! Writes `render.png` and `diff.png` to out-dir (default target/compare)
//! and prints overall and per-stroke statistics.

use std::path::PathBuf;

use wascawy_engine::compare::{heatmap, stats};
use wascawy_engine::image::Image;
use wascawy_engine::render::{RenderOptions, layer_to_output, render};
use wascawy_engine::replay::replay;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [art, reference, rest @ ..] = positional.as_slice() else {
        eprintln!("usage: art-compare <file.art> <export.png> [out-dir] [--no-fit] [--no-quantize] [--show-hidden]");
        std::process::exit(2);
    };
    let out_dir = rest.first().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/compare"));
    std::fs::create_dir_all(&out_dir)?;
    let opts = RenderOptions {
        fit: !args.iter().any(|a| a == "--no-fit"),
        quantize: !args.iter().any(|a| a == "--no-quantize"),
        ..RenderOptions::default()
    };

    let mut doc = art_format::parse(&std::fs::read(art)?)?.document;
    if args.iter().any(|a| a == "--show-hidden") {
        doc.layers.iter_mut().for_each(|l| l.visible = true);
    }
    let reference = Image::load_png(reference.as_ref())?;
    let log = replay(&doc);
    for w in &log.warnings {
        eprintln!("note: {w}");
    }

    let started = std::time::Instant::now();
    let ours = render(&doc, &log, reference.width, reference.height, opts);
    eprintln!("rendered {}x{} in {:.2?} ({opts:?})", ours.width, ours.height, started.elapsed());
    ours.save_png(&out_dir.join("render.png"))?;
    heatmap(&ours, &reference).save_png(&out_dir.join("diff.png"))?;

    println!("overall: {}", stats(&ours, &reference, (0, 0, ours.width, ours.height)));
    // Per stroke, over its bounding box (overlapping boxes share pixels).
    for s in log.strokes() {
        let xf = layer_to_output(&doc, s.layer as usize);
        let reach = s.pen.settings.size as f64 * xf.scale() * 0.5 + 3.0;
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (x, y, _) in s.points.iter().map(|&p| xf.apply(p)) {
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
        }
        let h = ours.height as f64;
        let rect = (
            (x0 - reach).max(0.0) as usize,
            (h - y1 - reach).max(0.0) as usize,
            (x1 + reach).max(0.0) as usize,
            (h - y0 + reach).max(0.0) as usize,
        );
        let kind = match (s.pen.eraser, s.pen.kind) {
            (true, _) => "eraser",
            (_, 0) => "marker",
            (_, 1) => "pencil",
            (_, 2) => "chisel",
            _ => "other",
        };
        let region = stats(&ours, &reference, rect);
        let result = if region.pixels == 0 { "outside the view".to_string() } else { region.to_string() };
        println!("action {:>3} {kind:<6} size {:>4} opacity {:.2}: {result}", s.action, s.pen.settings.size, s.pen.settings.opacity);
    }
    println!("wrote {} and {}", out_dir.join("render.png").display(), out_dir.join("diff.png").display());
    Ok(())
}
