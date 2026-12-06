// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Stroke input processing, after Mischief's `CurveFitPointList`
//! (docs/re-notes.md, "Input smoothing"):
//!
//! 1. Drop samples that repeat the previous position.
//! 2. Replace long segments with cubic Béziers whose tangents come from the
//!    neighbouring points, then flatten them. Short segments stay straight.
//!    Sharp turns between long segments are kept as corners.
//! 3. Run `passes` in-place smoothing passes over x, y and pressure:
//!    `v[j] = 0.2·(v[j−1] + v[j+1]) + 0.6·v[j]`, with endpoints and corners
//!    fixed and pressure clamped to 0..1.
//!
//! Distances are in canvas units = logical points. Mischief's constants are
//! in its own units, inferred to be 2 per logical point (backing pixels).

use crate::Sample;

/// Mischief canvas units per logical point (inferred).
pub const MISCHIEF_UNITS_PER_POINT: f32 = 2.0;

/// Distance thresholds for fitting, in the caller's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitScale {
    /// Segments at least this long get a Bézier (Mischief: 11 units).
    pub long_segment: f32,
    /// Bézier flattening tolerance (Mischief: 0.25 units).
    pub tolerance: f32,
}

impl FitScale {
    /// Thresholds for coordinates where one unit is `mischief_units`
    /// Mischief units (1.0 for coordinates read from .art files).
    pub fn new(mischief_units: f32) -> Self {
        FitScale { long_segment: 11.0 / mischief_units, tolerance: 0.25 / mischief_units }
    }
}
/// A turn between long segments is a corner below this direction dot product.
const CORNER_DOT: f32 = 0.2;
/// Keeps handles finite when a tangent is nearly perpendicular to the chord.
const MIN_HANDLE_DOT: f32 = 0.3;
const MAX_DEPTH: u32 = 12;

/// Processes a stroke's raw samples (in logical points) into the points
/// to draw.
pub fn process(raw: &[Sample], passes: u32) -> Vec<Sample> {
    process_scaled(raw, passes, FitScale::new(MISCHIEF_UNITS_PER_POINT))
}

/// Like [`process`], with explicit distance thresholds.
pub fn process_scaled(raw: &[Sample], passes: u32, scale: FitScale) -> Vec<Sample> {
    let points = dedupe(raw);
    if points.len() < 2 {
        return points;
    }
    let (mut out, fixed) = fit(&points, scale);
    smooth(&mut out, &fixed, passes);
    out
}

fn dedupe(raw: &[Sample]) -> Vec<Sample> {
    let mut out: Vec<Sample> = Vec::with_capacity(raw.len());
    for &s in raw {
        match out.last() {
            Some(last) if last.x == s.x && last.y == s.y => {}
            _ => out.push(s),
        }
    }
    out
}

#[derive(Clone, Copy)]
struct V(f32, f32);

impl V {
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1)
    }
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1)
    }
    fn scale(self, k: f32) -> V {
        V(self.0 * k, self.1 * k)
    }
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1
    }
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> V {
        let l = self.len();
        if l > 0.0 { self.scale(1.0 / l) } else { self }
    }
}

fn pos(s: Sample) -> V {
    V(s.x, s.y)
}

/// Returns the fitted points and which of them must not move.
fn fit(p: &[Sample], scale: FitScale) -> (Vec<Sample>, Vec<bool>) {
    let n = p.len();
    let seg_len = |i: usize| pos(p[i + 1]).sub(pos(p[i])).len();
    let seg_dir = |i: usize| pos(p[i + 1]).sub(pos(p[i])).unit();
    // Corner at point j (an interior point between two long segments).
    let corner = |j: usize| {
        j > 0
            && j + 1 < n
            && seg_len(j - 1) >= scale.long_segment
            && seg_len(j) >= scale.long_segment
            && seg_dir(j - 1).dot(seg_dir(j)) < CORNER_DOT
    };

    let mut out = vec![p[0]];
    let mut fixed = vec![true];
    for i in 0..n - 1 {
        let (a, b) = (p[i], p[i + 1]);
        let length = seg_len(i);
        if length >= scale.long_segment {
            let d = seg_dir(i);
            let t0 = if i > 0 && !corner(i) { pos(b).sub(pos(p[i - 1])).unit() } else { d };
            let t1 = if i + 2 < n && !corner(i + 1) { pos(p[i + 2]).sub(pos(a)).unit() } else { d };
            let h0 = (length / 3.0) / t0.dot(d).max(MIN_HANDLE_DOT);
            let h1 = (length / 3.0) / t1.dot(d).max(MIN_HANDLE_DOT);
            let c1 = pos(a).add(t0.scale(h0));
            let c2 = pos(b).sub(t1.scale(h1));
            flatten([pos(a), c1, c2, pos(b)], (0.0, 1.0), 0, scale.tolerance, &mut |t, v| {
                out.push(Sample { x: v.0, y: v.1, pressure: a.pressure + (b.pressure - a.pressure) * t });
                fixed.push(false);
            });
            // The segment's end point is pushed last by flatten.
            *fixed.last_mut().unwrap() = corner(i + 1) || i + 1 == n - 1;
        } else {
            out.push(b);
            fixed.push(corner(i + 1) || i + 1 == n - 1);
        }
    }
    (out, fixed)
}

/// Adaptive subdivision; emits the end point of each flat piece in order.
fn flatten(c: [V; 4], (t0, t1): (f32, f32), depth: u32, tolerance: f32, emit: &mut impl FnMut(f32, V)) {
    let chord = c[3].sub(c[0]);
    let len = chord.len();
    let dist = |v: V| {
        let w = v.sub(c[0]);
        if len > 0.0 { (w.0 * chord.1 - w.1 * chord.0).abs() / len } else { w.len() }
    };
    if depth >= MAX_DEPTH || dist(c[1]).max(dist(c[2])) <= tolerance {
        emit(t1, c[3]);
        return;
    }
    // de Casteljau split at the middle.
    let mid = |a: V, b: V| a.add(b).scale(0.5);
    let (ab, bc, cd) = (mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[3]));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let m = mid(abc, bcd);
    let tm = (t0 + t1) * 0.5;
    flatten([c[0], ab, abc, m], (t0, tm), depth + 1, tolerance, emit);
    flatten([m, bcd, cd, c[3]], (tm, t1), depth + 1, tolerance, emit);
}

fn smooth(p: &mut [Sample], fixed: &[bool], passes: u32) {
    for _ in 0..passes {
        for j in 1..p.len().saturating_sub(1) {
            if fixed[j] {
                continue;
            }
            let (prev, next) = (p[j - 1], p[j + 1]);
            let s = &mut p[j];
            s.x = 0.2 * (prev.x + next.x) + 0.6 * s.x;
            s.y = 0.2 * (prev.y + next.y) + 0.6 * s.y;
            s.pressure = (0.2 * (prev.pressure + next.pressure) + 0.6 * s.pressure).clamp(0.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f32, y: f32) -> Sample {
        Sample { x, y, pressure: 0.5 }
    }

    /// Mean absolute turning angle per point, in degrees.
    fn wobble(p: &[Sample]) -> f32 {
        let turns: Vec<f32> = p
            .windows(3)
            .map(|w| {
                let (u, v) = (pos(w[1]).sub(pos(w[0])), pos(w[2]).sub(pos(w[1])));
                (u.0 * v.1 - u.1 * v.0).atan2(u.dot(v)).abs().to_degrees()
            })
            .collect();
        turns.iter().sum::<f32>() / turns.len() as f32
    }

    #[test]
    fn smoothing_reduces_jitter_and_keeps_endpoints() {
        // A slow horizontal stroke with ±0.4 pt zig-zag, 1.5 pt steps.
        let raw: Vec<Sample> = (0..60).map(|i| s(i as f32 * 1.5, if i % 2 == 0 { 0.4 } else { -0.4 })).collect();
        let out = process(&raw, 3);
        assert!(wobble(&out) < wobble(&raw) / 4.0, "{} vs {}", wobble(&out), wobble(&raw));
        assert_eq!((out[0].x, out[0].y), (raw[0].x, raw[0].y));
        let (a, b) = (out.last().unwrap(), raw.last().unwrap());
        assert_eq!((a.x, a.y), (b.x, b.y));
    }

    #[test]
    fn repeated_positions_are_dropped() {
        let raw = [s(0.0, 0.0), s(0.0, 0.0), s(1.0, 0.0), s(1.0, 0.0), s(2.0, 0.0)];
        assert_eq!(process(&raw, 0).len(), 3);
    }

    #[test]
    fn long_segments_become_curves() {
        // Three far-apart samples on an arc: the fit adds points between them.
        let raw = [s(0.0, 0.0), s(20.0, 10.0), s(40.0, 0.0)];
        let out = process(&raw, 0);
        assert!(out.len() > 6, "{} points", out.len());
        // The original samples are still passed through.
        assert!(out.iter().any(|p| p.x == 20.0 && p.y == 10.0));
    }

    #[test]
    fn sharp_corners_between_long_segments_stay_put() {
        let raw = [s(0.0, 0.0), s(30.0, 0.0), s(30.0, 30.0)];
        let out = process(&raw, 6);
        assert!(out.iter().any(|p| p.x == 30.0 && p.y == 0.0), "corner moved");
    }

    #[test]
    fn short_input_is_unchanged() {
        assert!(process(&[], 3).is_empty());
        assert_eq!(process(&[s(1.0, 2.0)], 3), vec![s(1.0, 2.0)]);
    }
}
