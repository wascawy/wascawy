// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pixel comparison between a render and a reference image.

use crate::image::{Image, Px};

#[derive(Debug, Clone)]
pub struct Stats {
    pub pixels: usize,
    /// Mean absolute difference per channel (RGB), in 0..255 units.
    pub mean_abs: f64,
    /// Root-mean-square difference per channel, 0..255 units.
    pub rmse: f64,
    /// Share of pixels whose largest channel difference exceeds 2 / 16 / 64.
    pub over: [f64; 3],
    pub max: u8,
}

impl Stats {
    pub fn psnr(&self) -> f64 {
        if self.rmse == 0.0 { f64::INFINITY } else { 20.0 * (255.0 / self.rmse).log10() }
    }
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "mean |Δ| {:.2}, RMSE {:.2}, PSNR {:.1} dB, max {}, pixels off by >2: {:.2}%, >16: {:.2}%, >64: {:.2}%",
            self.mean_abs,
            self.rmse,
            self.psnr(),
            self.max,
            self.over[0] * 100.0,
            self.over[1] * 100.0,
            self.over[2] * 100.0
        )
    }
}

fn rgb8(p: Px) -> [i32; 3] {
    // Both inputs are opaque here, so premultiplied = straight.
    [p.r, p.g, p.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as i32)
}

/// Compares the rectangle `[x0, x1) × [y0, y1)` of two same-sized images.
pub fn stats(ours: &Image, reference: &Image, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> Stats {
    let (mut sum, mut sq, mut over, mut max, mut n) = (0.0, 0.0, [0usize; 3], 0u8, 0usize);
    for y in y0..y1.min(ours.height) {
        for x in x0..x1.min(ours.width) {
            let (a, b) = (rgb8(ours.get(x, y)), rgb8(reference.get(x, y)));
            let mut worst = 0;
            for c in 0..3 {
                let d = (a[c] - b[c]).abs();
                sum += d as f64;
                sq += (d * d) as f64;
                worst = worst.max(d);
            }
            for (slot, limit) in over.iter_mut().zip([2, 16, 64]) {
                *slot += (worst > limit) as usize;
            }
            max = max.max(worst as u8);
            n += 1;
        }
    }
    let channels = (n * 3).max(1) as f64;
    Stats { pixels: n, mean_abs: sum / channels, rmse: (sq / channels).sqrt(), over: over.map(|o| o as f64 / n.max(1) as f64), max }
}

/// Difference picture: the reference faded to light grey, with red where
/// our render is darker and blue where it is lighter (amplified ×4).
pub fn heatmap(ours: &Image, reference: &Image) -> Image {
    let mut out = Image::new(ours.width, ours.height, Px::TRANSPARENT);
    for (i, (a, b)) in ours.pixels.iter().zip(&reference.pixels).enumerate() {
        let lum = |p: &Px| 0.299 * p.r + 0.587 * p.g + 0.114 * p.b;
        let d = ((lum(a) - lum(b)) * 4.0).clamp(-1.0, 1.0);
        let base = 0.85 + 0.15 * lum(b);
        out.pixels[i] = if d < 0.0 {
            Px { r: base, g: base * (1.0 + d), b: base * (1.0 + d), a: 1.0 }
        } else {
            Px { r: base * (1.0 - d), g: base * (1.0 - d), b: base, a: 1.0 }
        };
    }
    out
}
