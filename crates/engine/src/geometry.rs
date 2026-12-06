// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Stroke geometry shared by the CPU reference renderer and the GPU scene
//! builder, so both draw from exactly the same points and stamps.

use pen_core::Sample;
use pen_core::fit::{FitScale, process_scaled};

use crate::replay::{Pen, StrokeOp};

/// A point with pressure: (x, y, p).
pub type P = (f64, f64, f64);

/// The points to draw for a stroke, in its own (layer) units: freehand
/// strokes go through Mischief's curve fitting; shapes are used as is.
pub fn stroke_points(stroke: &StrokeOp, fit: bool) -> Vec<P> {
    if !fit || !stroke.freehand {
        return stroke.points.clone();
    }
    let raw: Vec<Sample> = stroke.points.iter().map(|&(x, y, p)| Sample { x: x as f32, y: y as f32, pressure: p as f32 }).collect();
    process_scaled(&raw, 0, FitScale::new(1.0)).into_iter().map(|s| (s.x as f64, s.y as f64, s.pressure as f64)).collect()
}

/// Pressure response shared by all brushes: `ratio·(1 − p) + p`, where the
/// file stores `1 − ratio` as the "min" setting.
pub fn response(sensitivity: f32, p: f64) -> f64 {
    let ratio = 1.0 - sensitivity as f64;
    ratio * (1.0 - p) + p
}

/// The vertex colour Mischief sets: 8-bit RGB premultiplied by the 8-bit
/// pen opacity, with truncation (`SetOpenGLColorAndBlendState`). Returns
/// premultiplied RGBA in 0..1.
pub fn pen_color(pen: &Pen) -> [f32; 4] {
    let a = (pen.settings.opacity.clamp(0.0, 1.0) * 255.0).round();
    let k = a / 255.0;
    let c = |v: u8| (v as f32 * k).trunc() / 255.0;
    [c(pen.color.r), c(pen.color.g), c(pen.color.b), a / 255.0]
}

/// Pencil stamp centres with pressure, spaced as in `MakeCellVertices`
/// (pen kind 1). `size` is the pen size in the points' units.
pub fn pencil_stamps(pts: &[P], size: f64, size_sensitivity: f32) -> Vec<P> {
    let factor = |p: f64| response(size_sensitivity, p);
    let spacing = |p: f64| (0.2 * size).max(0.1) * factor(p).max(0.1);
    let mut out = Vec::new();
    let Some(&first) = pts.first() else { return out };
    out.push(first);
    let mut carry = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length == 0.0 {
            continue;
        }
        let at = |t: f64| (a.0 + dx * t, a.1 + dy * t, a.2 + (b.2 - a.2) * t);
        let mut pos = 0.0;
        loop {
            let to_next = spacing(at(pos / length).2) - carry;
            if pos + to_next > length {
                carry += length - pos;
                break;
            }
            pos += to_next;
            carry = 0.0;
            out.push(at(pos / length));
        }
    }
    out
}

/// Half-length of the chisel nib for pen radius `r` in output pixels:
/// 3 r, shortened below 0.8 px, a dot at 0.32 px (pen kind 2).
pub fn chisel_half_length(r: f64) -> f64 {
    if r >= 0.8 {
        3.0 * r
    } else if r * 2.5 <= 0.8 {
        0.0
    } else {
        3.0 * r + 2.0 * (r - 0.8)
    }
}
