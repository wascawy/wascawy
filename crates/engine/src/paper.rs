// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Paper texture, after Mischief's `gfxRenderPaper` (docs/re-notes.md).
//!
//! The texture (embedded in the document as `images[0]`) is drawn in
//! several passes at different scales so its grain looks natural at any
//! zoom: a base pass at 1.5×, then extra passes at 3×, 6×, 12×… (or 0.5×,
//! 0.2×… when zoomed out) blended in with constant alphas. Texture
//! coordinates follow GL: pixel centres, y up from the bottom of the
//! output, texture rows flipped, wrapping, and trilinear (mipmapped)
//! filtering. Verified against an export at zoom 1 to within 0.66/255.

use crate::image::{Image, Px};

pub struct Paper {
    levels: Vec<Image>,
    /// Tint applied with GL_MODULATE (the paper colour).
    tint: Px,
    /// Texture strength 0..1: the result is mixed with a flat pass by 1 − s.
    strength: f32,
}

impl Paper {
    pub fn new(texture: &Image, tint: Px, strength: f32) -> Self {
        Paper { levels: pyramid(texture), tint, strength }
    }

    /// Renders the paper into a `width × height` output at `zoom`
    /// (Mischief's paper zoom; 1 for an unzoomed view).
    pub fn render(&self, width: usize, height: usize, zoom: f64) -> Image {
        let mut out = Image::new(width, height, Px::TRANSPARENT);
        let passes = passes(zoom * 1.25);
        let (tw, th) = (self.levels[0].width as f64, self.levels[0].height as f64);
        // The flat final pass samples texture coordinate (0, 0) (no texture
        // coordinates are given for it), tinted like the others.
        let flat = self.tinted(sample(&self.levels[0], 0.0, 0.0));
        for py in 0..height {
            for px in 0..width {
                let (gx, gy) = (px as f64 + 0.5, (height - py) as f64 - 0.5);
                let mut c = Px::TRANSPARENT;
                for (i, &(scale, alpha)) in passes.iter().enumerate() {
                    let texel = self.tinted(trilinear(&self.levels, gx / tw * scale, gy / th * scale, scale));
                    c = if i == 0 { texel } else { lerp(c, texel, alpha) };
                }
                c = lerp(c, flat, 1.0 - self.strength);
                c.a = 1.0;
                *out.get_mut(px, py) = c;
            }
        }
        out
    }

    fn tinted(&self, p: Px) -> Px {
        Px { r: p.r * self.tint.r, g: p.g * self.tint.g, b: p.b * self.tint.b, a: 1.0 }
    }
}

/// The texture passes as (scale, blend alpha), first one drawn opaque.
/// `z` is Mischief's `1.25 × paper zoom`.
pub fn passes(z: f64) -> Vec<(f64, f32)> {
    let mut out = Vec::new();
    let (z, base, first, step): (f64, f64, f64, fn(f64) -> f64) =
        if z >= 1.0 { (z, 1.5, 3.0, |f| f * 3.0) } else { (1.0 / z, 1.5, 0.5, |f| 0.4 / f) };
    // Octave weights: w[1] for the first extra pass, then one per doubling.
    let mut weights = vec![0.0, (z - 1.0) * 0.5];
    let mut f = 2.0;
    for _ in 0..27 {
        weights.push(if f <= z { (z - f) * 0.5 / f } else { 0.0 });
        f *= 2.0;
    }
    // Mischief skips the base pass outside 0.3 ≤ z ≤ 3, leaving whatever
    // was drawn before; we always draw it.
    out.push((base, 1.0));
    if weights[2] <= 1.0 {
        out.push((first, weights[1] as f32));
    }
    let mut f = 2.0;
    for k in 2..29 {
        if f <= z && weights.get(k + 1).is_some_and(|&w| w < 1.0) {
            out.push((step(f), weights[k] as f32));
        }
        f *= 2.0;
    }
    out
}

fn lerp(a: Px, b: Px, t: f32) -> Px {
    Px { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// Mip pyramid by 2×2 box filtering (level 0 = full size).
pub fn pyramid(base: &Image) -> Vec<Image> {
    let mut levels = vec![base.clone()];
    while levels.last().is_some_and(|l| l.width > 1 || l.height > 1) {
        let prev = levels.last().unwrap();
        let (w, h) = ((prev.width / 2).max(1), (prev.height / 2).max(1));
        let mut next = Image::new(w, h, Px::TRANSPARENT);
        for y in 0..h {
            for x in 0..w {
                let mut acc = Px::TRANSPARENT;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = prev.get((2 * x + dx).min(prev.width - 1), (2 * y + dy).min(prev.height - 1));
                    acc = Px { r: acc.r + p.r / 4.0, g: acc.g + p.g / 4.0, b: acc.b + p.b / 4.0, a: acc.a + p.a / 4.0 };
                }
                *next.get_mut(x, y) = acc;
            }
        }
        levels.push(next);
    }
    levels
}

/// Bilinear, wrapping sample at GL texture coordinate (s, t); t = 0 is the
/// image's last row (rows are flipped relative to the stored image).
pub fn sample(img: &Image, s: f64, t: f64) -> Px {
    let (w, h) = (img.width as f64, img.height as f64);
    let (fx, fy) = (s * w - 0.5, t * h - 0.5);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = ((fx - ix) as f32, (fy - iy) as f32);
    let at = |x: f64, y: f64| img.get(x.rem_euclid(w) as usize, img.height - 1 - y.rem_euclid(h) as usize);
    let top = lerp(at(ix, iy), at(ix + 1.0, iy), tx);
    let bottom = lerp(at(ix, iy + 1.0), at(ix + 1.0, iy + 1.0), tx);
    lerp(top, bottom, ty)
}

/// Trilinear sample for a texture minified by `texels_per_pixel`.
pub fn trilinear(levels: &[Image], s: f64, t: f64, texels_per_pixel: f64) -> Px {
    let lod = texels_per_pixel.max(1.0).log2();
    let l0 = (lod.floor() as usize).min(levels.len() - 1);
    let l1 = (l0 + 1).min(levels.len() - 1);
    lerp(sample(&levels[l0], s, t), sample(&levels[l1], s, t), (lod - lod.floor()) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_at_zoom_one_match_the_export() {
        // z = 1.25: base pass at 1.5×, one extra pass at 3× with α 0.125.
        let p = passes(1.25);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], (1.5, 1.0));
        assert_eq!(p[1].0, 3.0);
        assert!((p[1].1 - 0.125).abs() < 1e-6);
    }

    #[test]
    fn zooming_in_adds_finer_octaves() {
        let p = passes(1.25 * 4.0); // z = 5
        assert!(p.iter().any(|&(s, _)| s == 6.0), "{p:?}");
    }
}
