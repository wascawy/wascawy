// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The pen pressure curve: a preference that reshapes raw pen pressure
//! before strokes are recorded (see `docs/pressure-curves.md`).
//!
//! The curve runs through control points with a monotone cubic spline
//! (Steffen 1990, "A simple method for monotonic interpolation in one
//! dimension"), so its output never decreases as pressure rises, even
//! where neighbouring points are level.

/// Entries in [`PressureCurve::table`]: one per 10-bit pressure level, as
/// stored in `.art` strokes.
pub const TABLE_LEN: usize = 1024;

/// The most control points a curve keeps, endpoints included.
pub const MAX_POINTS: usize = 8;

/// The smallest gap in x between control points; closer ones are dropped.
pub const MIN_GAP: f32 = 0.01;

/// A monotone pressure curve from 0..1 to 0..1.
#[derive(Clone, Debug, PartialEq)]
pub struct PressureCurve {
    /// Control points, x strictly rising from 0 to 1, y never falling.
    points: Vec<(f32, f32)>,
    /// The spline's slope at each point.
    slopes: Vec<f64>,
}

impl Default for PressureCurve {
    /// The straight line: pressure unchanged.
    fn default() -> Self {
        PressureCurve::new(&[])
    }
}

impl PressureCurve {
    /// A curve through `points`, made valid: points that aren't finite are
    /// dropped and the rest clamped to 0..1; they're sorted by x, and ones
    /// closer than [`MIN_GAP`] to a kept point are dropped. The first point
    /// is at x = 0 and the last at x = 1 (a point within `MIN_GAP` of
    /// either becomes it; otherwise (0, 0) and (1, 1) are added). At most
    /// [`MAX_POINTS`] are kept, and y is raised where needed so it never
    /// falls. No points gives the straight line.
    pub fn new(points: &[(f32, f32)]) -> Self {
        let mut pts: Vec<(f32, f32)> =
            points.iter().filter(|(x, y)| x.is_finite() && y.is_finite()).map(|&(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))).collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));

        let start = match pts.first() {
            Some(&(x, y)) if x < MIN_GAP => (0.0, y),
            _ => (0.0, 0.0),
        };
        let end = match pts.last() {
            Some(&(x, y)) if x > 1.0 - MIN_GAP => (1.0, y),
            _ => (1.0, 1.0),
        };
        let mut kept = vec![start];
        for &(x, y) in &pts {
            if x >= kept.last().unwrap().0 + MIN_GAP && x <= 1.0 - MIN_GAP && kept.len() < MAX_POINTS - 1 {
                kept.push((x, y));
            }
        }
        kept.push(end);
        let mut top = 0.0f32;
        for p in &mut kept {
            top = top.max(p.1);
            p.1 = top;
        }

        let slopes = steffen_slopes(&kept);
        PressureCurve { points: kept, slopes }
    }

    /// Builds a curve from flat x, y pairs, as the bridge passes them; an
    /// odd value at the end is ignored.
    pub fn from_flat(values: &[f32]) -> Self {
        let pairs: Vec<(f32, f32)> = values.as_chunks::<2>().0.iter().map(|&[x, y]| (x, y)).collect();
        PressureCurve::new(&pairs)
    }

    /// The control points after [`PressureCurve::new`] made them valid.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    /// The curve at pressure `p` (clamped to 0..1; NaN counts as 0).
    pub fn eval(&self, p: f64) -> f64 {
        let p = if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) };
        let pts = &self.points;
        // The interval holding p: the last point at or before it.
        let i = pts[1..pts.len() - 1].partition_point(|&(x, _)| x as f64 <= p);
        let (x0, y0) = (pts[i].0 as f64, pts[i].1 as f64);
        let (x1, y1) = (pts[i + 1].0 as f64, pts[i + 1].1 as f64);
        let h = x1 - x0;
        let t = (p - x0) / h;
        // Cubic Hermite basis.
        let t2 = t * t;
        let t3 = t2 * t;
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * self.slopes[i]
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * self.slopes[i + 1];
        // Steffen's slopes keep each piece within [y0, y1]; clamping only
        // guards against rounding.
        y.clamp(y0, y1)
    }

    /// The curve sampled at the [`TABLE_LEN`] pressure levels 0..=1.
    pub fn table(&self) -> Vec<f32> {
        (0..TABLE_LEN).map(|i| self.eval(i as f64 / (TABLE_LEN - 1) as f64) as f32).collect()
    }
}

/// Maps pressure `p` through a [`PressureCurve::table`], interpolating
/// between entries. An empty table is the straight line.
pub fn map_with_table(table: &[f32], p: f32) -> f32 {
    let p = if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) };
    if table.len() < 2 {
        return p;
    }
    let f = p * (table.len() - 1) as f32;
    let i = (f as usize).min(table.len() - 2);
    let t = f - i as f32;
    table[i] + (table[i + 1] - table[i]) * t
}

/// Steffen's slopes at each point. All interval slopes here are ≥ 0.
fn steffen_slopes(pts: &[(f32, f32)]) -> Vec<f64> {
    let n = pts.len();
    let h: Vec<f64> = pts.windows(2).map(|w| (w[1].0 - w[0].0) as f64).collect();
    let s: Vec<f64> = pts.windows(2).zip(&h).map(|(w, &h)| (w[1].1 - w[0].1) as f64 / h).collect();
    if n == 2 {
        return vec![s[0], s[0]];
    }
    let mut d = vec![0.0; n];
    for i in 1..n - 1 {
        let p = (s[i - 1] * h[i] + s[i] * h[i - 1]) / (h[i - 1] + h[i]);
        d[i] = if s[i - 1] > 0.0 && s[i] > 0.0 { (2.0 * s[i - 1]).min(2.0 * s[i]).min(p) } else { 0.0 };
    }
    // Ends: a parabola through the first (last) three points, limited so
    // the end piece can't overshoot.
    let end = |s0: f64, s1: f64, h0: f64, h1: f64| {
        let p = s0 * (1.0 + h0 / (h0 + h1)) - s1 * h0 / (h0 + h1);
        if p * s0 <= 0.0 {
            0.0
        } else if p > 2.0 * s0 {
            2.0 * s0
        } else {
            p
        }
    };
    d[0] = end(s[0], s[1], h[0], h[1]);
    d[n - 1] = end(s[n - 2], s[n - 3], h[n - 2], h[n - 3]);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small fixed-seed generator, so the tests need no dependency.
    struct XorShift(u64);
    impl XorShift {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn assert_monotone(c: &PressureCurve) {
        let mut last = c.eval(0.0);
        for i in 1..=10_000 {
            let y = c.eval(i as f64 / 10_000.0);
            assert!(y >= last, "{c:?} falls at {}: {last} → {y}", i as f64 / 10_000.0);
            assert!((0.0..=1.0).contains(&y));
            last = y;
        }
        let t = c.table();
        assert!(t.windows(2).all(|w| w[1] >= w[0]), "table falls for {c:?}");
    }

    #[test]
    fn default_is_identity() {
        let c = PressureCurve::default();
        assert_eq!(c.points(), &[(0.0, 0.0), (1.0, 1.0)]);
        for (i, &y) in c.table().iter().enumerate() {
            assert!((y as f64 - i as f64 / 1023.0).abs() < 1e-6);
        }
        for p in [0.0, 0.0784, 0.33, 0.5, 0.999, 1.0] {
            assert!((map_with_table(&c.table(), p) - p).abs() < 1e-6);
        }
    }

    #[test]
    fn passes_through_its_points() {
        let c = PressureCurve::new(&[(0.0, 0.1), (0.3, 0.5), (0.7, 0.8), (1.0, 1.0)]);
        for &(x, y) in c.points() {
            assert!((c.eval(x as f64) - y as f64).abs() < 1e-6, "({x}, {y})");
        }
        assert_monotone(&c);
    }

    #[test]
    fn saturating_curve_stays_full() {
        // Heavy-hand: full output from 0.6 up.
        let c = PressureCurve::new(&[(0.6, 1.0)]);
        // At the point itself, within rounding (0.6 is stored as an f32,
        // just above 0.6, so 0.6 lands at the end of the rising piece).
        assert!((c.eval(0.6) - 1.0).abs() < 1e-12);
        assert_eq!(c.table()[(0.6f64 * 1023.0).ceil() as usize], 1.0);
        for i in 601..=1000 {
            assert_eq!(c.eval(i as f64 / 1000.0), 1.0);
        }
        assert_monotone(&c);
    }

    #[test]
    fn flat_start_stays_zero() {
        let c = PressureCurve::new(&[(0.3, 0.0)]);
        for i in 0..=300 {
            assert_eq!(c.eval(i as f64 / 1000.0), 0.0);
        }
        assert_monotone(&c);
    }

    #[test]
    fn random_curves_never_fall() {
        let mut rng = XorShift(0x5eed_cafe_f00d_1234);
        for _ in 0..2_000 {
            let n = (rng.next() * 10.0) as usize;
            let pts: Vec<(f32, f32)> = (0..n).map(|_| (rng.next(), rng.next())).collect();
            let c = PressureCurve::new(&pts);
            assert!(c.points().len() <= MAX_POINTS);
            assert!(c.points().windows(2).all(|w| w[1].0 - w[0].0 >= MIN_GAP - 1e-6));
            assert_monotone(&c);
        }
    }

    #[test]
    fn bad_input_gives_valid_curve() {
        let cases: &[&[(f32, f32)]] = &[
            &[],
            &[(f32::NAN, 0.5), (0.5, f32::INFINITY)],
            &[(0.8, 0.2), (0.2, 0.9)],               // unsorted, and falling
            &[(0.5, 0.5), (0.5, 0.7), (0.502, 0.1)], // duplicate x
            &[(-3.0, -1.0), (7.0, 4.0)],
            &[(0.5, 0.4)],
        ];
        for pts in cases {
            let c = PressureCurve::new(pts);
            let p = c.points();
            assert_eq!(p.first().unwrap().0, 0.0);
            assert_eq!(p.last().unwrap().0, 1.0);
            assert!(p.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1), "{pts:?} → {p:?}");
            assert_monotone(&c);
        }
        // Falling points are raised: (0.2, 0.9) then (0.8, 0.9).
        assert_eq!(PressureCurve::new(&[(0.8, 0.2), (0.2, 0.9)]).points()[2], (0.8, 0.9));
    }

    #[test]
    fn keeps_at_most_max_points() {
        let pts: Vec<(f32, f32)> = (1..20).map(|i| (i as f32 / 20.0, i as f32 / 20.0)).collect();
        assert_eq!(PressureCurve::new(&pts).points().len(), MAX_POINTS);
    }

    #[test]
    fn from_flat_pairs() {
        let c = PressureCurve::from_flat(&[0.0, 0.2, 0.5, 0.8, 1.0, 1.0, 0.9]);
        assert_eq!(c.points(), &[(0.0, 0.2), (0.5, 0.8), (1.0, 1.0)]);
    }

    #[test]
    fn table_lookup_matches_eval() {
        let c = PressureCurve::new(&[(0.25, 0.6), (0.6, 0.85)]);
        let t = c.table();
        assert_eq!(t.len(), TABLE_LEN);
        for i in 0..=997 {
            let p = i as f32 / 997.0;
            assert!((map_with_table(&t, p) as f64 - c.eval(p as f64)).abs() < 1e-3);
        }
        assert_eq!(map_with_table(&t, f32::NAN), t[0]);
        assert_eq!(map_with_table(&t, 2.0), t[TABLE_LEN - 1]);
        assert_eq!(map_with_table(&[], 0.4), 0.4);
    }
}
