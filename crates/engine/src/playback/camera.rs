// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Playback's camera: the view the drawing is shown in at each moment, a
//! pure function of time, worked out ahead for a playback's length and
//! window.
//!
//! Showing the whole drawing, it's the finished drawing, upright, filling
//! the window but for a margin. Either way it ends on the drawing as it
//! opens (the view it was saved with, see `Playback::set_end_view`), moving
//! there once the drawing is done.
//!
//! Following the artist, it works like a camera operator. A shot frames
//! the strokes of its first moments (`MIN_SHOT`): where most of them are
//! (a stray stroke far off or a huge one can fall outside), turned to the
//! average angle they were drawn at, no closer than the closest zoom they
//! were drawn at and no farther out than the whole drawing. It holds while
//! the strokes that follow land in it, and cuts to a new shot when one
//! doesn't, or when the artist zooms well in for detail. The camera gets
//! to each shot a moment before its first stroke, easing pan, zoom and
//! rotation (the short way round) and pulling out partway for a long move.

use std::f64::consts::PI;

use super::{Playback, lead_in_and_hold};
use crate::affine::Affine;
use crate::thumbnail::{EMPTY, Rect, is_empty, union};

/// The whole drawing's margin, and a shot's, as parts of the window.
const WHOLE_MARGIN: f64 = 0.06;
const SHOT_MARGIN: f64 = 0.12;
/// The shortest shot, in seconds (less in playbacks too short for three),
/// and the strokes a shot is framed on: those of its first this long.
const MIN_SHOT: f64 = 1.5;
/// A shot frames where all but this part of its strokes (by weight, on
/// each side) are.
const TRIM: f64 = 0.1;
/// A stroke lands in a shot if this much of it (its bounds' area) is in
/// the window.
const LANDS: f64 = 0.5;
/// The artist zoomed in this much closer than a shot cuts to a closer one.
const CLOSER: f64 = 2.0;
/// The camera settles on a shot this long before its first stroke.
const AHEAD: f64 = 0.2;
/// A move between shots takes this long, longer for a longer move.
const MOVE_MIN: f64 = 0.6;
const MOVE_MAX: f64 = 1.5;
/// The move to the view it ends on, at most.
const PULL_BACK: f64 = 1.5;
/// Mischief's zoom range.
const MIN_ZOOM: f64 = 1e-9;
const MAX_ZOOM: f64 = 50000.0;

/// What the camera looks at: the canvas point in the window's centre, the
/// zoom (output pixels per canvas unit), the angle (radians) and whether
/// it's flipped (canvas y mirrored before turning).
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    centre: (f64, f64),
    zoom: f64,
    angle: f64,
    flip: bool,
}

impl View {
    /// An upright, unflipped view.
    fn upright(centre: (f64, f64), zoom: f64, angle: f64) -> View {
        View { centre, zoom, angle, flip: false }
    }

    /// The view `m` (canvas units to output pixels) in a window `size`,
    /// if it's a view (a turn, a zoom and perhaps a flip).
    fn of(m: &Affine, size: (f64, f64)) -> Option<View> {
        let det = m.a * m.d - m.b * m.c;
        let zoom = det.abs().sqrt();
        if zoom.is_nan() || zoom <= 0.0 || !zoom.is_finite() {
            return None;
        }
        let (x, y, _) = m.try_inverse()?.apply((size.0 / 2.0, size.1 / 2.0, 0.0));
        Some(View { centre: (x, y), zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM), angle: m.b.atan2(m.a), flip: det < 0.0 })
    }

    fn to_affine(self, size: (f64, f64)) -> Affine {
        let (c, s) = (self.angle.cos() * self.zoom, self.angle.sin() * self.zoom);
        let f = if self.flip { -1.0 } else { 1.0 };
        // Turned and zoomed after y is mirrored (if flipped).
        let (a, b, cc, d) = (c, s, -s * f, c * f);
        let (x, y) = self.centre;
        Affine { a, b, c: cc, d, tx: size.0 / 2.0 - (a * x + cc * y), ty: size.1 / 2.0 - (b * x + d * y) }
    }
}

/// `angle` in (−π, π].
pub(super) fn wrap(angle: f64) -> f64 {
    let a = angle.rem_euclid(2.0 * PI);
    if a > PI { a - 2.0 * PI } else { a }
}

/// `p` turned by `angle`.
fn turn((x, y): (f64, f64), angle: f64) -> (f64, f64) {
    let (c, s) = (angle.cos(), angle.sin());
    (c * x - s * y, s * x + c * y)
}

/// The bounds of `r` turned by `angle` (of its corners).
fn turned(r: Rect, angle: f64) -> Rect {
    let mut out = EMPTY;
    for p in [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])] {
        let (x, y) = turn(p, angle);
        out = union(out, [x, y, x, y]);
    }
    out
}

/// The view that fits `t` (bounds in the frame turned by `angle`, canvas
/// units) in `size` with `margin` on each side; `None` for empty bounds.
fn fit_turned(t: Rect, angle: f64, size: (f64, f64), margin: f64) -> Option<View> {
    if is_empty(&t) {
        return None;
    }
    let (w, h) = (t[2] - t[0], t[3] - t[1]);
    let kx = if w > 0.0 { size.0 * (1.0 - 2.0 * margin) / w } else { f64::INFINITY };
    let ky = if h > 0.0 { size.1 * (1.0 - 2.0 * margin) / h } else { f64::INFINITY };
    let zoom = kx.min(ky);
    let zoom = if zoom.is_finite() { zoom.clamp(MIN_ZOOM, MAX_ZOOM) } else { 1.0 };
    let centre = turn(((t[0] + t[2]) / 2.0, (t[1] + t[3]) / 2.0), -angle);
    Some(View::upright(centre, zoom, angle))
}

/// A stroke as the camera sees it.
#[derive(Debug, Clone, Copy)]
struct Item {
    /// When it appears (seconds).
    start: f64,
    bounds: Rect,
    weight: f64,
    /// The view it was drawn in: zoom and angle.
    zoom: f64,
    angle: f64,
}

/// The view framing `items` (see the module docs); `whole` is the whole
/// drawing's.
fn frame(items: &[Item], size: (f64, f64), whole: &View) -> View {
    let (sx, sy) = items.iter().fold((0.0, 0.0), |(x, y), i| (x + i.angle.cos() * i.weight, y + i.angle.sin() * i.weight));
    let angle = sy.atan2(sx);
    let parts: Vec<(Rect, f64)> = items.iter().map(|i| (turned(i.bounds, angle), i.weight)).collect();
    let total: f64 = parts.iter().map(|p| p.1).sum();
    // The weighted `q` quantile of side `k` of the turned bounds.
    let quantile = |k: usize, q: f64| {
        let mut v: Vec<(f64, f64)> = parts.iter().map(|(b, w)| (b[k], *w)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut at = 0.0;
        for (x, w) in &v {
            at += w;
            if at >= q * total {
                return *x;
            }
        }
        v.last().map_or(0.0, |p| p.0)
    };
    let mut t = [quantile(0, TRIM), quantile(1, TRIM), quantile(2, 1.0 - TRIM), quantile(3, 1.0 - TRIM)];
    if is_empty(&t) {
        t = parts.iter().fold(EMPTY, |a, p| union(a, p.0));
    }
    let closest = items.iter().map(|i| i.zoom).fold(0.0, f64::max);
    let v = fit_turned(t, angle, size, SHOT_MARGIN).unwrap_or(*whole);
    View { zoom: v.zoom.min(closest).max(whole.zoom), ..v }
}

/// How much of `r` (canvas units) shows in the window in view `v`, as a
/// part of its area.
fn shown(r: Rect, v: &View, size: (f64, f64)) -> f64 {
    let s = turned(r, v.angle);
    let c = turn(v.centre, v.angle);
    let (hw, hh) = (size.0 / 2.0 / v.zoom, size.1 / 2.0 / v.zoom);
    let overlap = |lo: f64, hi: f64, at: f64, half: f64| {
        if hi > lo {
            ((hi.min(at + half) - lo.max(at - half)) / (hi - lo)).clamp(0.0, 1.0)
        } else {
            f64::from(u8::from((lo - at).abs() <= half))
        }
    };
    overlap(s[0], s[2], c.0, hw) * overlap(s[1], s[3], c.1, hh)
}

/// One stretch of the camera's path: from `from` to `to` between `t0` and
/// `t1` (the same view for a hold).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    t0: f64,
    t1: f64,
    from: View,
    to: View,
}

/// The camera for one playback length and window size.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    size: (f64, f64),
    segments: Vec<Segment>,
}

impl Camera {
    pub(super) fn new(p: &Playback, total: f64, size: (f64, f64), follow: bool) -> Camera {
        let size = (size.0.max(1.0), size.1.max(1.0));
        let total = total.max(0.0);
        let whole =
            p.whole.and_then(|b| fit_turned(b, 0.0, size, WHOLE_MARGIN)).unwrap_or(View::upright((size.0 / 2.0, size.1 / 2.0), 1.0, 0.0));
        // The view it ends on: the saved one, centred where it was.
        let last = p.end.and_then(|(m, at)| View::of(&m, at)).unwrap_or(whole);
        let shots = if follow { shots(p, total, size, &whole) } else { Vec::new() };
        let first = shots.first().map_or(whole, |s| s.2);

        let mut segments = Vec::new();
        let mut at = 0.0; // where the path has got to
        let mut view = first;
        for (i, &(start, _, next)) in shots.iter().enumerate().skip(1) {
            // The move goes between the last shot's last stroke and just
            // before this one's first. Without time for that, it starts
            // that much before the one and ends that much after the other
            // (easing, it's still near each then); never before halfway
            // through the shot before.
            let (shown_from, last, _) = shots[i - 1];
            let length = move_length(view, next, size);
            let over = (length + AHEAD - (start - last)).max(0.0);
            let begin = (start - AHEAD - length + over / 2.0).max((shown_from + start) / 2.0).max(at);
            let end = (begin + length).max(at);
            segments.push(Segment { t0: at, t1: begin, from: view, to: view });
            segments.push(Segment { t0: begin, t1: end, from: view, to: next });
            at = end;
            view = next;
        }
        // Once the drawing is done, on to the view it ends on.
        let (lead, hold_time) = lead_in_and_hold(total);
        let done = (total - hold_time).max(lead).max(at);
        let back = (hold_time * 0.6).min(PULL_BACK);
        segments.push(Segment { t0: at, t1: done, from: view, to: view });
        segments.push(Segment { t0: done, t1: done + back, from: view, to: last });
        segments.push(Segment { t0: done + back, t1: total.max(done + back), from: last, to: last });
        segments.retain(|s| s.t1 > s.t0 || s.from != s.to);
        if segments.is_empty() {
            segments.push(Segment { t0: 0.0, t1: total, from: last, to: last });
        }
        Camera { size, segments }
    }

    /// The view `t` seconds in: canvas units to output pixels.
    pub fn at(&self, t: f64) -> Affine {
        let i = self.segments.partition_point(|s| s.t1 <= t).min(self.segments.len() - 1);
        let s = &self.segments[i];
        let u = if s.t1 > s.t0 { ((t - s.t0) / (s.t1 - s.t0)).clamp(0.0, 1.0) } else { 1.0 };
        view_between(s, u, self.size).to_affine(self.size)
    }
}

/// The view part `u` of the way along `s`, eased in and out: pan and zoom
/// along van Wijk and Nuij's path ("Smooth and efficient zooming and
/// panning", 2003), which pulls out for a long move and keeps the apparent
/// speed even; the angle turns the short way round. A flip can't ease: it
/// happens halfway.
fn view_between(s: &Segment, u: f64, size: (f64, f64)) -> View {
    if s.from == s.to {
        return s.from;
    }
    let e = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
    let (a, b) = (s.from, s.to);
    let path = ZoomPath::new(a, b, size);
    let (along, zoom) = path.at(e * path.length);
    View {
        centre: (a.centre.0 + (b.centre.0 - a.centre.0) * along, a.centre.1 + (b.centre.1 - a.centre.1) * along),
        zoom,
        angle: a.angle + wrap(b.angle - a.angle) * e,
        flip: if e < 0.5 { a.flip } else { b.flip },
    }
}

/// van Wijk and Nuij's curvature: √2 is their recommendation.
const RHO: f64 = std::f64::consts::SQRT_2;

/// A zoom-and-pan path between two views, by the view's width (canvas
/// units across the window's shorter side) and the distance along the
/// line between their centres.
struct ZoomPath {
    w0: f64,
    distance: f64,
    span: f64,
    r0: f64,
    /// Zoom only: the log of the width's change.
    log_change: f64,
    /// Its length, in the paper's units (about: windows travelled).
    length: f64,
}

impl ZoomPath {
    fn new(a: View, b: View, size: (f64, f64)) -> ZoomPath {
        let span = size.0.min(size.1);
        let (w0, w1) = (span / a.zoom, span / b.zoom);
        let distance = (b.centre.0 - a.centre.0).hypot(b.centre.1 - a.centre.1);
        let r2 = RHO * RHO;
        if distance * r2 < 1e-9 * w0.max(w1) {
            let log_change = (w1 / w0).ln();
            return ZoomPath { w0, distance: 0.0, span, r0: 0.0, log_change, length: log_change.abs() / RHO };
        }
        let b0 = (w1 * w1 - w0 * w0 + r2 * r2 * distance * distance) / (2.0 * w0 * r2 * distance);
        let b1 = (w1 * w1 - w0 * w0 - r2 * r2 * distance * distance) / (2.0 * w1 * r2 * distance);
        let r = |b: f64| (-b + (b * b + 1.0).sqrt()).ln();
        let (r0, r1) = (r(b0), r(b1));
        ZoomPath { w0, distance, span, r0, log_change: 0.0, length: (r1 - r0) / RHO }
    }

    /// At `s` along it: the part of the way between the centres, and the
    /// zoom.
    fn at(&self, s: f64) -> (f64, f64) {
        if self.distance == 0.0 {
            let t = if self.length > 0.0 { s / self.length } else { 1.0 };
            return (1.0, self.span / (self.w0 * (self.log_change * t).exp()));
        }
        let (r0, r2) = (self.r0, RHO * RHO);
        let u = self.w0 / r2 * (r0.cosh() * (RHO * s + r0).tanh() - r0.sinh());
        let w = self.w0 * r0.cosh() / (RHO * s + r0).cosh();
        (u / self.distance, self.span / w)
    }
}

/// How long a move from `a` to `b` takes: longer for a longer path, and
/// a little for turning.
fn move_length(a: View, b: View, size: (f64, f64)) -> f64 {
    let path = ZoomPath::new(a, b, size).length;
    (MOVE_MIN + 0.3 * path + 0.2 * wrap(b.angle - a.angle).abs()).min(MOVE_MAX)
}

/// The shots of a playback `total` seconds long in a window `size`: when
/// its first and last strokes appear, and its view.
fn shots(p: &Playback, total: f64, size: (f64, f64), whole: &View) -> Vec<(f64, f64, View)> {
    let (lead, hold) = lead_in_and_hold(total);
    let drawing = (total - lead - hold).max(0.0);
    let time = |beat: usize| lead + drawing * p.starts.get(beat).copied().unwrap_or(1.0);
    let items: Vec<Item> = p
        .frames
        .iter()
        .zip(&p.beats)
        .enumerate()
        .filter_map(|(i, (f, beat))| {
            let f = f.as_ref()?;
            let v = &f.view;
            let zoom = (v.a * v.d - v.b * v.c).abs().sqrt();
            (zoom > 0.0 && zoom.is_finite()).then(|| Item {
                start: time(i),
                bounds: f.bounds,
                weight: beat.weight,
                zoom,
                angle: v.b.atan2(v.a),
            })
        })
        .collect();

    let min = MIN_SHOT.min(drawing / 3.0);
    // The strokes from `i` on that appear within `min` of it.
    let opening = |i: usize| {
        let until = items[i].start + min;
        let n = items[i..].partition_point(|it| it.start < until).max(1);
        &items[i..i + n]
    };
    let mut shots = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let first = opening(i);
        let view = frame(first, size, whole);
        // Hold while the strokes land in it.
        let mut j = i + first.len();
        while j < items.len() {
            let it = &items[j];
            if shown(it.bounds, &view, size) < LANDS {
                break;
            }
            if it.zoom > CLOSER * view.zoom && frame(opening(j), size, whole).zoom > CLOSER * view.zoom {
                break;
            }
            j += 1;
        }
        shots.push((items[i].start, items[j - 1].start, view));
        i = j;
    }
    shots
}
