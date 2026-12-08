// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pastes too costly to draw stroke by stroke are drawn from an image of
//! their sketch (code review findings 1 and 6).

use crate::editor::*;
use crate::render::{RasterCache, RenderOptions, rasterize_sketch, render};

const W: usize = 400;
const H: usize = 300;
const RECT: [f32; 4] = [0.0, 0.0, W as f32, H as f32];

/// Where sketch `k`'s own stroke is (y, output pixels).
fn line_y(k: usize) -> f32 {
    10.0 + 7.0 * (k - 1) as f32
}

/// A chain of `levels` sketch layers: sketch 1 holds a stroke; sketch k
/// holds its own stroke and `copies` pastes of sketch k − 1. Layer 0 gets
/// one paste of the last. Sketch k is layer k.
fn chain(levels: usize, copies: usize) -> ArtFile {
    let mut art = empty_document();
    let d = &mut art.document;
    let paste =
        |from: u32| ActionKind::Paste { from_layer: from, rect: RECT, matrix1: IDENTITY, zoom1: 1.0, matrix2: IDENTITY, zoom2: 1.0 };
    for k in 1..=levels {
        let mut layer = d.layers[0].clone();
        layer.name = "Sketch Layer".into();
        d.layers.push(layer);
        let y = line_y(k);
        let stroke = encode_stroke(&[Sample { x: 10.0, y, pressure: 1.0 }, Sample { x: 100.0, y, pressure: 1.0 }]).unwrap();
        // A thin pen, a colour per level.
        let settings = art_format::PenSettings { noise: 0.0, size: 3.0, size_min: 0.0, opacity: 1.0, opacity_min: 0.0 };
        let color = art_format::Rgb { r: (k * 37 % 200) as u8, g: (k * 91 % 200) as u8, b: 40 };
        let mut actions = vec![ActionKind::PenSettings { kind: 0, settings }, ActionKind::PenColor(color), ActionKind::Stroke(stroke)];
        if k > 1 {
            actions.extend(std::iter::repeat_n(paste(k as u32 - 1), copies));
        }
        d.sketch_layers.push(SketchLayer { layer: k as u32, actions });
    }
    d.actions.push(Action { layer: 0, kind: paste(levels as u32) });
    art
}

fn rendered(e: &Editor) -> crate::image::Image {
    let d = e.document();
    render(d, &replay(d), W, H, RenderOptions::default())
}

/// Ink at output point (x, y), y up: how far its darkest channel is from
/// the white paper.
fn ink(img: &crate::image::Image, x: f32, y: f32) -> f32 {
    let p = img.get(x as usize, H - 1 - y as usize);
    1.0 - p.r.min(p.g).min(p.b)
}

fn rasters(e: &Editor) -> usize {
    e.scene().ops.iter().filter(|o| matches!(o, gpu::GpuOp::Raster { .. })).count()
}

#[test]
fn pastes_nested_too_deep_are_drawn_from_an_image() {
    // Before: everything below 32 pastes deep was left out.
    let e = Editor::from_art(chain(40, 1));
    assert_eq!(rasters(&e), 1);
    assert_eq!(e.scene().rasters.len(), 1);
    assert!(e.scene().warnings.is_empty(), "{:?}", e.scene().warnings);
    let img = rendered(&e);
    for k in 1..=40 {
        assert!(ink(&img, 50.0, line_y(k)) > 0.5, "sketch {k}'s stroke missing");
    }
}

#[test]
fn pastes_that_multiply_are_drawn_from_an_image() {
    // Each level pastes the one below twice: 2^20 copies of sketch 1.
    let started = std::time::Instant::now();
    let e = Editor::from_art(chain(21, 2));
    assert!(e.scene().ops.len() < 10, "{} ops", e.scene().ops.len());
    assert_eq!(rasters(&e), 1);
    assert!(e.scene().warnings.iter().any(|w| w.contains("paste drawn from an image")), "{:?}", e.scene().warnings);
    let img = rendered(&e);
    assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}", started.elapsed());
    for k in 1..=21 {
        assert!(ink(&img, 50.0, line_y(k)) > 0.5, "sketch {k}'s stroke missing");
    }
}

#[test]
fn an_image_of_a_sketch_matches_drawing_it_stroke_by_stroke() {
    // Cheap enough to expand: rendering draws it stroke by stroke.
    let e = Editor::from_art(chain(6, 2));
    assert_eq!(rasters(&e), 0);
    let expanded = rendered(&e);
    let sketch = &e.cache.sketch;
    let raster = rasterize_sketch(sketch, &[], &mut RasterCache::default(), 6, &RECT, &Affine::IDENTITY, (W, H)).unwrap();
    assert_eq!((raster.width, raster.height), (W, H));
    let mut worst = 0.0f32;
    for (r, x) in raster.pixels.iter().zip(&expanded.pixels) {
        let on_white = r.over(crate::image::Px::opaque(255, 255, 255));
        worst = worst.max((on_white.r - x.r).abs()).max((on_white.g - x.g).abs());
    }
    assert!(worst <= 1.5 / 255.0, "differs by {}", worst * 255.0);
    assert!(expanded.pixels.iter().any(|p| p.r < 0.5), "something drawn");
}

#[test]
fn moving_part_of_a_costly_paste_draws_the_new_paste_from_an_image() {
    let mut e = Editor::from_art(chain(21, 2));
    let images = e.images_revision();
    // Move the top part (sketches 14 to 21's strokes) right: the new paste
    // holds the old one, so it costs as much.
    let view = Affine::IDENTITY;
    assert!(e.begin_selection_transform(&view, [0.0, 100.0, 400.0, 200.0]));
    e.set_selection_transform(&Affine { tx: 200.0, ..Affine::IDENTITY }, 1.0);
    assert!(e.end_selection_transform());
    assert_eq!(rasters(&e), 2);
    assert!(e.images_revision() > images, "the renderer must upload the new image");
    let img = rendered(&e);
    for k in [14, 17, 21] {
        assert!(ink(&img, 250.0, line_y(k)) > 0.5, "sketch {k}'s stroke not moved");
        assert!(ink(&img, 50.0, line_y(k)) < 0.1, "sketch {k}'s stroke left behind");
    }
    for k in [1, 5, 13] {
        assert!(ink(&img, 50.0, line_y(k)) > 0.5, "sketch {k}'s stroke missing");
    }
}
