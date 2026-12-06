// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Turns pen samples into stamp geometry, for the pen-input test app.
//!
//! Follows Mischief's pencil model (docs/re-notes.md): square stamps along
//! the stroke, spaced by a fraction of the pen width, with width and opacity
//! interpolated by pressure. Each stamp is two triangles; each vertex is
//! `[x, y, alpha, dx, dy]` where `(dx, dy)` runs from -1 to 1 across the
//! stamp so the fragment shader can draw an anti-aliased disc.
//!
//! Input goes through Mischief-style curve fitting and smoothing first
//! (`fit`). The stroke being drawn is rebuilt on every sample; finished
//! strokes are never touched again, so a renderer only re-uploads vertices
//! after `stable_len`.
//!
//! The C interface at the bottom is what the Qt app calls; see
//! `include/pen_core.h`.

pub mod fit;

pub const DEFAULT_SMOOTHING: u32 = 3;
pub const FLOATS_PER_VERTEX: usize = 5;
pub const VERTICES_PER_STAMP: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    /// Width in canvas units at full pressure.
    pub size: f32,
    /// Pressure sensitivity of width: 0 = none, 1 = zero width at no pressure.
    pub size_min: f32,
    /// Opacity at full pressure.
    pub opacity: f32,
    /// Pressure sensitivity of opacity, like `size_min`.
    pub opacity_min: f32,
}

impl Default for Brush {
    fn default() -> Self {
        Brush { size: 12.0, size_min: 0.8, opacity: 0.8, opacity_min: 0.5 }
    }
}

impl Brush {
    /// Mischief: `value × (ratio·(1 − p) + p)` with `ratio = 1 − sensitivity`.
    fn width(&self, p: f32) -> f32 {
        self.size * ((1.0 - self.size_min) * (1.0 - p) + p)
    }

    fn alpha(&self, p: f32) -> f32 {
        self.opacity * ((1.0 - self.opacity_min) * (1.0 - p) + p)
    }

    /// Mischief pencil spacing: 0.2 × size (at least 0.1), scaled by the
    /// width factor (at least 0.1).
    fn spacing(&self, p: f32) -> f32 {
        let factor = ((1.0 - self.size_min) * (1.0 - p) + p).max(0.1);
        (0.2 * self.size).max(0.1) * factor
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

pub struct Canvas {
    brush: Brush,
    smoothing: u32,
    vertices: Vec<f32>,
    /// Vertex floats belonging to finished strokes.
    stable_len: usize,
    stable_stamps: usize,
    stamps: usize,
    /// Raw samples of the stroke being drawn.
    raw: Vec<Sample>,
    in_stroke: bool,
    /// Bumped by `clear`, so a renderer knows to re-upload from scratch.
    generation: u64,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            brush: Brush::default(),
            smoothing: DEFAULT_SMOOTHING,
            vertices: Vec::new(),
            stable_len: 0,
            stable_stamps: 0,
            stamps: 0,
            raw: Vec::new(),
            in_stroke: false,
            generation: 0,
        }
    }
}

impl Canvas {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_brush(&mut self, brush: Brush) {
        self.brush = brush;
    }

    /// Number of smoothing passes (Mischief's curve-fit level).
    pub fn set_smoothing(&mut self, passes: u32) {
        self.smoothing = passes;
    }

    pub fn begin_stroke(&mut self, s: Sample) {
        self.raw.clear();
        self.raw.push(s);
        self.in_stroke = true;
        self.rebuild();
    }

    pub fn add_sample(&mut self, s: Sample) {
        if !self.in_stroke {
            return self.begin_stroke(s);
        }
        self.raw.push(s);
        self.rebuild();
    }

    pub fn end_stroke(&mut self) {
        if !self.in_stroke {
            return;
        }
        self.rebuild();
        self.stable_len = self.vertices.len();
        self.stable_stamps = self.stamps;
        self.raw.clear();
        self.in_stroke = false;
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.raw.clear();
        self.in_stroke = false;
        self.stable_len = 0;
        self.stable_stamps = 0;
        self.stamps = 0;
        self.generation += 1;
    }

    pub fn vertices(&self) -> &[f32] {
        &self.vertices
    }

    /// Vertex floats before this index won't change until `clear`.
    pub fn stable_len(&self) -> usize {
        self.stable_len
    }

    pub fn stamp_count(&self) -> usize {
        self.stamps
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Regenerates the current stroke's stamps from its processed points.
    fn rebuild(&mut self) {
        self.vertices.truncate(self.stable_len);
        self.stamps = self.stable_stamps;
        let points = fit::process(&self.raw, self.smoothing);
        let Some(&first) = points.first() else { return };
        self.stamp(first);
        let mut carry = 0.0;
        for pair in points.windows(2) {
            carry = self.stamp_segment(pair[0], pair[1], carry);
        }
    }

    /// Stamps along one segment; `carry` is the distance since the last
    /// stamp. Returns the new carry.
    fn stamp_segment(&mut self, a: Sample, b: Sample, mut carry: f32) -> f32 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = (dx * dx + dy * dy).sqrt();
        if length == 0.0 {
            return carry;
        }
        let at = |t: f32| Sample { x: a.x + dx * t, y: a.y + dy * t, pressure: a.pressure + (b.pressure - a.pressure) * t };
        let mut pos = 0.0;
        loop {
            let to_next = self.brush.spacing(at(pos / length).pressure) - carry;
            if pos + to_next > length {
                return carry + (length - pos);
            }
            pos += to_next;
            carry = 0.0;
            self.stamp(at(pos / length));
        }
    }

    fn stamp(&mut self, s: Sample) {
        let p = s.pressure.clamp(0.0, 1.0);
        let r = self.brush.width(p) * 0.5;
        if r <= 0.0 {
            return;
        }
        let a = self.brush.alpha(p);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for (cx, cy) in corners {
            self.vertices.extend_from_slice(&[s.x + cx * r, s.y + cy * r, a, cx, cy]);
        }
        self.stamps += 1;
    }
}

// ---- C interface -----------------------------------------------------------

/// # Safety
/// Returns an owned pointer; free it with `pen_canvas_free`.
#[unsafe(no_mangle)]
pub extern "C" fn pen_canvas_new() -> *mut Canvas {
    Box::into_raw(Box::new(Canvas::new()))
}

/// # Safety
/// `c` must come from `pen_canvas_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_free(c: *mut Canvas) {
    if !c.is_null() {
        drop(unsafe { Box::from_raw(c) });
    }
}

/// Runs `f` on the canvas if the pointer is non-null.
unsafe fn with<R: Default>(c: *mut Canvas, f: impl FnOnce(&mut Canvas) -> R) -> R {
    match unsafe { c.as_mut() } {
        Some(c) => f(c),
        None => R::default(),
    }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_set_brush(c: *mut Canvas, size: f32, size_min: f32, opacity: f32, opacity_min: f32) {
    unsafe { with(c, |c| c.set_brush(Brush { size, size_min, opacity, opacity_min })) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_set_smoothing(c: *mut Canvas, passes: u32) {
    unsafe { with(c, |c| c.set_smoothing(passes)) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_stable_len(c: *mut Canvas) -> usize {
    unsafe { with(c, |c| c.stable_len()) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_stroke_begin(c: *mut Canvas, x: f32, y: f32, pressure: f32) {
    unsafe { with(c, |c| c.begin_stroke(Sample { x, y, pressure })) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_stroke_add(c: *mut Canvas, x: f32, y: f32, pressure: f32) {
    unsafe { with(c, |c| c.add_sample(Sample { x, y, pressure })) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_stroke_end(c: *mut Canvas) {
    unsafe { with(c, |c| c.end_stroke()) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_clear(c: *mut Canvas) {
    unsafe { with(c, |c| c.clear()) }
}

/// Returns the vertex floats and writes their count to `len`. The pointer
/// is valid until the next call that changes the canvas.
///
/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`; `len` must be
/// null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_vertices(c: *mut Canvas, len: *mut usize) -> *const f32 {
    let (ptr, n) = unsafe { with(c, |c| (c.vertices.as_ptr() as usize, c.vertices.len())) };
    if let Some(len) = unsafe { len.as_mut() } {
        *len = n;
    }
    ptr as *const f32
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_stamp_count(c: *mut Canvas) -> usize {
    unsafe { with(c, |c| c.stamp_count()) }
}

/// # Safety
/// `c` must be null or a live pointer from `pen_canvas_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pen_canvas_generation(c: *mut Canvas) -> u64 {
    unsafe { with(c, |c| c.generation()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(x: f32, p: f32) -> Sample {
        Sample { x, y: 0.0, pressure: p }
    }

    #[test]
    fn finished_strokes_are_stable_while_drawing() {
        let mut c = Canvas::new();
        c.begin_stroke(sample(0.0, 1.0));
        c.add_sample(sample(30.0, 1.0));
        c.end_stroke();
        let first = c.vertices().to_vec();
        assert_eq!(c.stable_len(), first.len());

        c.begin_stroke(Sample { x: 0.0, y: 20.0, pressure: 1.0 });
        for i in 1..20 {
            c.add_sample(Sample { x: i as f32 * 1.5, y: 20.0 + (i % 2) as f32 * 0.4, pressure: 1.0 });
            assert_eq!(&c.vertices()[..first.len()], &first[..], "finished stroke changed");
        }
        c.end_stroke();
        assert!(c.stable_len() > first.len());
    }

    #[test]
    fn stamps_are_evenly_spaced_at_constant_pressure() {
        let mut c = Canvas::new();
        c.set_smoothing(0);
        c.set_brush(Brush { size: 10.0, size_min: 0.0, opacity: 1.0, opacity_min: 0.0 });
        c.begin_stroke(sample(0.0, 1.0));
        // Spacing is 0.2 × 10 = 2, so 0..20 split over several samples
        // gives stamps at 0, 2, 4, ..., 20.
        for x in [3.0, 7.5, 12.0, 20.0] {
            c.add_sample(sample(x, 1.0));
        }
        assert_eq!(c.stamp_count(), 11);
        let centers: Vec<f32> = c
            .vertices()
            .chunks(FLOATS_PER_VERTEX * VERTICES_PER_STAMP)
            .map(|s| (s[0] + s[5]) / 2.0) // first two vertices: left and right of center
            .collect();
        for (i, x) in centers.iter().enumerate() {
            assert!((x - 2.0 * i as f32).abs() < 1e-4, "stamp {i} at {x}");
        }
    }

    #[test]
    fn pressure_scales_width_and_alpha() {
        let brush = Brush { size: 10.0, size_min: 0.8, opacity: 1.0, opacity_min: 0.5 };
        assert_eq!(brush.width(1.0), 10.0);
        assert!((brush.width(0.0) - 2.0).abs() < 1e-6);
        assert!((brush.alpha(0.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn clear_resets_and_bumps_generation() {
        let mut c = Canvas::new();
        c.begin_stroke(sample(0.0, 1.0));
        c.add_sample(sample(50.0, 1.0));
        assert!(c.stamp_count() > 1);
        c.clear();
        assert_eq!((c.stamp_count(), c.vertices().len(), c.generation()), (0, 0, 1));
    }

    #[test]
    fn c_interface_tolerates_null() {
        unsafe {
            pen_stroke_add(std::ptr::null_mut(), 1.0, 1.0, 1.0);
            let mut n = 99;
            pen_canvas_vertices(std::ptr::null_mut(), &mut n);
            assert_eq!(n, 0);
            pen_canvas_free(std::ptr::null_mut());
        }
    }
}
