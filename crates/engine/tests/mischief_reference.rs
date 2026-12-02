//! Renders the sample .art files and compares them with Mischief's own
//! exports (samples/NAME.art + samples/NAME.png). The samples folder holds
//! personal files and is not committed, so missing samples are skipped.

use std::path::Path;

use kurrawong_engine::compare::{Stats, stats};
use kurrawong_engine::image::Image;
use kurrawong_engine::render::{RenderOptions, render};
use kurrawong_engine::replay::replay;

fn compare_sample(name: &str) -> Option<Stats> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let art = std::fs::read(dir.join(format!("{name}.art"))).ok()?;
    let reference = Image::load_png(&dir.join(format!("{name}.png"))).ok()?;
    let doc = art_format::parse(&art).unwrap().document;
    let ours = render(&doc, &replay(&doc), reference.width, reference.height, RenderOptions::default());
    let overall = stats(&ours, &reference, (0, 0, ours.width, ours.height));
    eprintln!("{name}: {overall}");
    Some(overall)
}

// Thresholds sit a little below current results so a regression in any
// brush shows up. Remaining differences: pencil grain (CPU vs GPU noise)
// and single-pixel seams along chisel edges.

#[test]
fn brushes_matches_export() {
    let Some(s) = compare_sample("brushes") else { return };
    assert!(s.psnr() > 49.0 && s.over[2] < 0.0005, "{s}"); // today 51.5 dB, 0.00%
}

#[test]
fn brushes_zoomed_and_panned_matches_export() {
    let Some(s) = compare_sample("brushes_zoom_pan") else { return };
    assert!(s.psnr() > 48.0 && s.over[2] < 0.0005, "{s}"); // today 50.1 dB, 0.00%
}

#[test]
fn shapes_match_export() {
    let Some(s) = compare_sample("shapes") else { return };
    assert!(s.psnr() > 70.0 && s.max <= 4, "{s}"); // today 81.4 dB, max 1
}
