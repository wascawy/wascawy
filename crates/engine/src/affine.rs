// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! 2D affine transforms taken from Mischief's 4×4 matrices.

/// 2D part of a column-major 4×4 matrix: `x' = a·x + c·y + tx`,
/// `y' = b·x + d·y + ty`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

    pub fn from_matrix(m: &art_format::Matrix) -> Self {
        let m = m.map(f64::from);
        Affine { a: m[0], b: m[1], c: m[4], d: m[5], tx: m[12], ty: m[13] }
    }

    /// `self ∘ other` (apply `other` first).
    pub fn then_after(&self, other: &Affine) -> Self {
        Affine {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            tx: self.a * other.tx + self.c * other.ty + self.tx,
            ty: self.b * other.tx + self.d * other.ty + self.ty,
        }
    }

    pub fn apply(&self, (x, y, p): (f64, f64, f64)) -> (f64, f64, f64) {
        (self.a * x + self.c * y + self.tx, self.b * x + self.d * y + self.ty, p)
    }

    /// Uniform scale factor (assumes no shear).
    pub fn scale(&self) -> f64 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// The inverse, or the identity if there is none (a map that
    /// collapses the plane, from a zero-scale layer or a bad file), like
    /// the app's `Affine2::inverse`, so nothing downstream sees inf or NaN.
    pub fn inverse(&self) -> Self {
        self.try_inverse().unwrap_or(Affine::IDENTITY)
    }

    /// The inverse, if it exists and is finite.
    pub fn try_inverse(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        let inv = Affine { a, b, c, d, tx: -(a * self.tx + c * self.ty), ty: -(b * self.tx + d * self.ty) };
        [inv.a, inv.b, inv.c, inv.d, inv.tx, inv.ty].iter().all(|v| v.is_finite()).then_some(inv)
    }
}
