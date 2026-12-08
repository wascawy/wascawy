// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where drawings can leave ink, as boxes in some space. Selections use
//! them to tell which drawings they hold, and which a later cut erased.

use super::*;

/// A box, `[x0, y0, x1, y1]`; empty when `x0 > x1` or `y0 > y1`.
pub(super) type Bounds = [f64; 4];

pub(super) const NO_BOUNDS: Bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

pub(super) const ALL_BOUNDS: Bounds = [f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY];

/// Where a drawing can leave ink: inside every part.
pub(super) type Region = Vec<Part>;

/// Part of a [`Region`], in the layer.
#[derive(Debug, Clone)]
pub(super) enum Part {
    /// A box mapped into the layer by an affine. `ink` boxes bound ink
    /// (which anti-aliasing reaches a little past); the others are clip
    /// edges, which are exact.
    Box { xf: Affine, bounds: Bounds, ink: bool },
    /// Within `radius` of a stroke's points.
    Ink { points: Vec<(f64, f64)>, radius: f64 },
}

/// How far past its bounds, in output pixels, ink is assumed to reach.
pub(super) const INK_PAD: f64 = 2.0;

/// Slack, in output pixels, when checking that a cut covers a drawing.
const COVER_SLACK: f64 = 0.01;

pub(super) fn is_empty(b: Bounds) -> bool {
    !(b[0] <= b[2] && b[1] <= b[3])
}

/// `[x, y, w, h]` as a box.
pub(super) fn rect_bounds(r: &[f32; 4]) -> Bounds {
    let [x, y, w, h] = r.map(f64::from);
    [x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]
}

pub(super) fn intersect(a: Bounds, b: Bounds) -> Bounds {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

pub(super) fn union(a: Bounds, b: Bounds) -> Bounds {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The box around `b` mapped by `xf`.
pub(super) fn map_bounds(xf: &Affine, b: Bounds) -> Bounds {
    if is_empty(b) {
        return NO_BOUNDS;
    }
    if !b.iter().all(|v| v.is_finite()) {
        return ALL_BOUNDS;
    }
    [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].iter().fold(NO_BOUNDS, |acc, &(x, y)| {
        let (px, py, _) = xf.apply((x, y, 0.0));
        union(acc, [px, py, px, py])
    })
}

/// A box around `region` in the space `layer_to_space` maps the layer to,
/// with ink grown by `pad`.
pub(super) fn region_in(region: &Region, layer_to_space: &Affine, pad: f64) -> Bounds {
    let grow = |b: Bounds, by: f64| if is_empty(b) { b } else { [b[0] - by, b[1] - by, b[2] + by, b[3] + by] };
    region.iter().fold(ALL_BOUNDS, |acc, part| {
        let b = match part {
            Part::Box { xf, bounds, ink } => {
                let b = map_bounds(&layer_to_space.then_after(xf), *bounds);
                if *ink { grow(b, pad) } else { b }
            }
            Part::Ink { points, radius } => {
                let m = layer_to_space;
                let b = points.iter().fold(NO_BOUNDS, |b, &(x, y)| {
                    let (px, py, _) = m.apply((x, y, 0.0));
                    union(b, [px, py, px, py])
                });
                // The most the map can stretch a radius (at least its
                // largest singular value).
                let stretch = (m.a * m.a + m.b * m.b + m.c * m.c + m.d * m.d).sqrt();
                grow(b, radius * stretch + pad)
            }
        };
        intersect(acc, b)
    })
}

/// Whether box `outer` holds all of `inner`.
pub(super) fn covers(outer: Bounds, inner: Bounds) -> bool {
    let e = COVER_SLACK;
    is_empty(inner) || (inner[0] >= outer[0] - e && inner[1] >= outer[1] - e && inner[2] <= outer[2] + e && inner[3] <= outer[3] + e)
}

/// Where a stroke's ink can reach: its points and the widest the pen gets
/// (a chisel's nib reaches 3 radii along its 45° slant).
pub(super) fn ink_part(s: &StrokeOp) -> Part {
    let pen = &s.pen;
    let widest = (1.0 - pen.settings.size_min as f64).max(1.0);
    let nib = if pen.kind == 2 { 1.0 + 3.0 * std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
    let radius = pen.settings.size.abs() as f64 * 0.5 * widest * nib;
    Part::Ink { points: s.points.iter().map(|&(x, y, _)| (x, y)).collect(), radius }
}
