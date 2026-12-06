// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Experiment: which reading of Mischief's paper rendering matches an
//! export? Renders bare paper under several variants and compares it with
//! the export only where there are no strokes. This is how the paper model
//! in `src/paper.rs` was confirmed (flipped rows, mipmaps, 1.5× base pass
//! plus a 3× pass at α 0.125 for zoom 1). Runs in about a second.
//!
//!   cargo run --release -p wascawy-engine --example paper-probe -- \
//!       samples/paper_texture.art samples/paper_texture.png

use wascawy_engine::image::{Image, Px, decode_embedded};
use wascawy_engine::paper::{self, pyramid};
use wascawy_engine::render::{RenderOptions, render};
use wascawy_engine::replay::replay;

/// The image with its rows in reverse order.
fn mirrored(img: &Image) -> Image {
    Image { width: img.width, height: img.height, pixels: img.pixels.chunks(img.width).rev().flatten().copied().collect() }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let doc = art_format::parse(&std::fs::read(&args[0])?)?.document;
    let reference = Image::load_png(args[1].as_ref())?;
    let tex = decode_embedded(&doc.images[0].data)?;
    // `paper::sample` flips rows; the mirrored copy gives the unflipped reading.
    let (levels, levels_unflipped) = (pyramid(&tex), pyramid(&mirrored(&tex)));
    let (w, h) = (reference.width, reference.height);
    eprintln!("texture {}x{}, export {w}x{h}", tex.width, tex.height);

    // Mask: pixels with no stroke (our white-paper render is pure white
    // there, and the reference has no stroke either if ours has none nearby).
    let mut plain = doc.clone();
    plain.paper_texture = 0;
    let strokes = render(&plain, &replay(&plain), w, h, RenderOptions::default());
    let near_stroke = |x: usize, y: usize| {
        let r = 4isize;
        (-r..=r).any(|dy| {
            (-r..=r).any(|dx| {
                let (xx, yy) = (x as isize + dx, y as isize + dy);
                xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h && strokes.get(xx as usize, yy as usize).r < 0.999
            })
        })
    };
    let mask: Vec<(usize, usize)> =
        (0..h).step_by(2).flat_map(|y| (0..w).step_by(2).map(move |x| (x, y))).filter(|&(x, y)| !near_stroke(x, y)).collect();
    eprintln!("{} paper-only sample pixels", mask.len());

    let (tw, th) = (tex.width as f64, tex.height as f64);
    let mut results = Vec::new();
    for flip in [false, true] {
        for mip in [false, true] {
            for second in [0.0, 0.125] {
                for base in [1.5f64, 1.0, 4.0] {
                    let mut err = 0.0f64;
                    for &(x, y) in &mask {
                        // Texture coordinates in GL convention: pixel centre,
                        // y up from the bottom of the export.
                        let (gx, gy) = (x as f64 + 0.5, (h - y) as f64 - 0.5);
                        let pass = |k: f64| {
                            let (s, t) = (gx / tw * k, gy / th * k);
                            let lv = if flip { &levels } else { &levels_unflipped };
                            if mip { paper::trilinear(lv, s, t, k) } else { paper::sample(&lv[0], s, t) }
                        };
                        let a = pass(base);
                        let c = if second > 0.0 {
                            let b = pass(base * 2.0);
                            let k = second as f32;
                            Px { r: a.r * (1.0 - k) + b.r * k, g: a.g * (1.0 - k) + b.g * k, b: a.b * (1.0 - k) + b.b * k, a: 1.0 }
                        } else {
                            a
                        };
                        let r = reference.get(x, y);
                        err += ((c.r - r.r).abs() + (c.g - r.g).abs() + (c.b - r.b).abs()) as f64 * 255.0 / 3.0;
                    }
                    results.push((err / mask.len() as f64, flip, mip, second, base));
                }
            }
        }
    }
    results.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (e, flip, mip, second, base) in results.iter().take(8) {
        println!("mean |Δ| {e:6.2}  flip {flip:<5} mipmaps {mip:<5} second pass α {second:<5} base scale {base}");
    }
    Ok(())
}
