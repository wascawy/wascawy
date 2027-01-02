// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Renders the sample .art files and compares them with Mischief's own
//! exports. Most live in testdata/ (committed); the placed-image samples
//! hold other people's pictures and the paper-texture sample holds
//! Mischief's own paper, so they live in the uncommitted samples/ folder
//! and are skipped when it's missing.

use std::path::Path;

use wascawy_engine::compare::{Stats, stats};
use wascawy_engine::image::Image;
use wascawy_engine::render::{RenderOptions, render};
use wascawy_engine::replay::replay;

/// Compares `{art}.art` with Mischief's `{png}.png`, both from testdata/ or
/// samples/. `show_hidden` makes hidden layers visible, for exports taken
/// before hiding one. `None` if the files aren't there.
fn compare(art: &str, png: &str, show_hidden: bool) -> Option<Stats> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = ["testdata", "samples"].map(|d| root.join(d)).into_iter().find(|d| d.join(format!("{art}.art")).exists())?;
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

/// Fails if PSNR drops below `min_db` or too many pixels are far off, or
/// if the (committed) sample is missing.
fn check(art: &str, png: &str, show_hidden: bool, min_db: f64) {
    let s = compare(art, png, show_hidden).unwrap_or_else(|| panic!("{art}.art / {png}.png not found in testdata/"));
    assert!(s.psnr() > min_db && s.over[2] < 0.002, "{png}: {s}");
}

/// `check` for samples that only exist locally in samples/.
fn check_local(art: &str, png: &str, min_db: f64) {
    let Some(s) = compare(art, png, false) else {
        eprintln!("{art}.art not in samples/; skipping");
        return;
    };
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
fn shape_turned_while_editable() {
    // A rectangle turned by its corner before it was committed (angle −29°).
    check("shape_angle", "shape_angle", false, 85.0); // 88.8 dB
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
    check_local("paper_texture", "paper_texture", 47.0); // 49.6 dB
}

#[test]
fn placed_images() {
    check_local("image_no_move", "image_no_move", 44.0); // 46.4 dB, 1:1 placement
    check_local("image", "image", 35.0); // 37.4 dB, scaled and rotated
}

#[test]
fn cut_copy_and_paste() {
    check("cut_paste", "cut_paste", false, 44.0); // 46.1 dB
}

/// Mischief's pen is one for all layers (code review, finding 2): after a
/// red stroke on Layer 2, going back to Layer 1 and picking black again
/// writes the colour again, and the third stroke is black. This export is
/// at half the canvas resolution (Mischief recorded the strokes in Retina
/// pixels), so it's rendered at half scale.
#[test]
fn pen_colour_after_switching_layers() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let bytes = std::fs::read(dir.join("pen_layer_switch.art")).unwrap();
    let mut doc = art_format::parse(&bytes).unwrap().document;
    let colors: Vec<(u32, art_format::Rgb)> = replay(&doc).strokes().map(|s| (s.layer, s.pen.color)).collect();
    let rgb = |r, g, b| art_format::Rgb { r, g, b };
    assert_eq!(colors, [(0, rgb(0, 0, 0)), (1, rgb(250, 14, 14)), (0, rgb(12, 12, 12))]);

    let reference = Image::load_png(&dir.join("pen_layer_switch.png")).unwrap();
    doc.view_matrix[0] = 0.5;
    doc.view_matrix[5] = 0.5;
    let ours = render(&doc, &replay(&doc), reference.width, reference.height, RenderOptions::default());
    let s = stats(&ours, &reference, (0, 0, ours.width, ours.height));
    eprintln!("pen_layer_switch: {s}");
    assert!(s.psnr() > 68.0 && s.over[2] < 0.002, "pen_layer_switch: {s}"); // 71.9 dB
}
