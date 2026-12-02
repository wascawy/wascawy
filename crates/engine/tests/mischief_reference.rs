//! Renders the sample .art files and compares them with Mischief's own
//! exports in samples/. The samples folder holds personal files and is not
//! committed, so missing samples are skipped.

use std::path::Path;

use kurrawong_engine::compare::{Stats, stats};
use kurrawong_engine::image::Image;
use kurrawong_engine::render::{RenderOptions, render};
use kurrawong_engine::replay::replay;

/// Compares `samples/{art}.art` with `samples/{png}.png`. `show_hidden`
/// makes hidden layers visible, for exports taken before hiding one.
fn compare(art: &str, png: &str, show_hidden: bool) -> Option<Stats> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let bytes = std::fs::read(dir.join(format!("{art}.art"))).ok()?;
    let reference = Image::load_png(&dir.join(format!("{png}.png"))).ok()?;
    let mut doc = art_format::parse(&bytes).unwrap().document;
    if show_hidden {
        doc.layers.iter_mut().for_each(|l| l.visible = true);
    }
    let ours = render(&doc, &replay(&doc), reference.width, reference.height, RenderOptions::default());
    let overall = stats(&ours, &reference, (0, 0, ours.width, ours.height));
    eprintln!("{png}: {overall}");
    Some(overall)
}

/// Fails if PSNR drops below `min_db` or too many pixels are far off.
fn check(art: &str, png: &str, show_hidden: bool, min_db: f64) {
    let Some(s) = compare(art, png, show_hidden) else { return };
    assert!(s.psnr() > min_db && s.over[2] < 0.002, "{png}: {s}");
}

// Thresholds sit a little below current results (in comments) so a
// regression shows up. Remaining differences: pencil grain (CPU vs GPU
// noise), single-pixel seams along chisel edges, hard selection edges.

#[test]
fn brushes() {
    check("brushes", "brushes", false, 49.0); // 51.5 dB
}

#[test]
fn brushes_zoomed_and_panned() {
    check("brushes_zoom_pan", "brushes_zoom_pan", false, 48.0); // 50.1 dB
}

#[test]
fn shapes() {
    check("shapes", "shapes", false, 75.0); // 81.4 dB
}

#[test]
fn shapes_on_rotated_canvas() {
    check("shapes_rotated", "shapes_rotated", false, 75.0); // 79.3 dB
}

#[test]
fn shapes_drawn_on_rotated_canvas() {
    // Same drawing exported at two canvas rotations.
    check("shape_drawn_rotated", "shape_drawn_rotated", false, 66.0); // 69.3 dB
    check("shape_drawn_rotated_tilted", "shape_drawn_rotated_tilted", false, 66.0); // 69.2 dB
}

#[test]
fn strokes_drawn_while_zoomed() {
    check("zoom_draw", "zoom_draw", false, 57.0); // 60.5 dB
    check("zoom_draw_zoomed", "zoom_draw_zoomed", false, 52.0); // 55.4 dB
}

#[test]
fn layer_opacity_and_visibility() {
    check("layers", "layers_hidden", false, 60.0); // 63.6 dB
    check("layers", "layers_3", true, 60.0); // 63.3 dB
}

#[test]
fn layer_order() {
    check("layer_order", "layer_order", false, 65.0); // 68.7 dB
}

#[test]
fn merge_down() {
    check("merge", "merge", false, 65.0); // 68.2 dB
}

#[test]
fn paper_colour() {
    check("paper_colour", "paper_colour", false, 50.0); // 53.3 dB
}

#[test]
fn paper_texture() {
    check("paper_texture", "paper_texture", false, 47.0); // 49.6 dB
}

#[test]
fn placed_images() {
    check("image_no_move", "image_no_move", false, 44.0); // 46.4 dB, 1:1 placement
    check("image", "image", false, 35.0); // 37.4 dB, scaled and rotated
}

#[test]
fn cut_copy_and_paste() {
    check("cut_paste", "cut_paste", false, 44.0); // 46.1 dB
}
