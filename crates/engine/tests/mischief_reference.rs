//! Renders samples/brushes.art and compares it with Mischief's own export,
//! samples/brushes.png. The samples folder holds personal files and is not
//! committed, so this test passes trivially without it.

use std::path::Path;

use kurrawong_engine::compare::stats;
use kurrawong_engine::image::Image;
use kurrawong_engine::render::{RenderOptions, render};
use kurrawong_engine::replay::replay;

#[test]
fn brushes_sample_matches_mischief_export() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let (Ok(art), Ok(reference)) = (std::fs::read(dir.join("brushes.art")), Image::load_png(&dir.join("brushes.png")))
    else {
        eprintln!("samples/brushes.art or .png missing; skipping");
        return;
    };
    let doc = art_format::parse(&art).unwrap().document;
    let log = replay(&doc);
    let ours = render(&doc, &log, reference.width, reference.height, RenderOptions::default());

    let overall = stats(&ours, &reference, (0, 0, ours.width, ours.height));
    eprintln!("overall: {overall}");
    // Thresholds sit a little below today's results (38.6 dB, 0.09%), so a
    // regression in any brush shows up. Tighten as fidelity improves.
    assert!(overall.psnr() > 36.0, "PSNR dropped: {overall}");
    assert!(overall.over[2] < 0.002, "too many pixels far off: {overall}");
}
