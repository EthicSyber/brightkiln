//! The 2 × 3 matrix of an affine transform, its helpers, and the sampling footprint it gives.

use crate::imaging::math::cos_turns;
use crate::surface::Rect;

/// An affine map from source to output coordinates: `x' = a·x + b·y + c`, `y' = d·x + e·y + f`.
///
/// Coordinates are pixel-area coordinates, as everywhere in [`resample`](super): pixel `k` covers `k..k + 1`,
/// with its centre at `k + 0.5`; y points down. Positive angles turn clockwise on screen, as
/// [`Orientation::Rotate90`](crate::imaging::Orientation::Rotate90) does.
///
/// ```
/// use brightkiln::imaging::resample::Affine;
///
/// let m = Affine::rotate(90.0);
/// assert_eq!(m.apply(1.0, 0.0), (0.0, 1.0)); // right turns to down
/// let back = Affine::scale(2.0, 3.0).then(&Affine::translate(5.0, -1.0));
/// assert_eq!(back.apply(1.0, 1.0), (7.0, 2.0));
/// assert_eq!(back.inverse().unwrap().apply(7.0, 2.0), (1.0, 1.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// x' per x.
    pub a: f64,
    /// x' per y.
    pub b: f64,
    /// x' offset.
    pub c: f64,
    /// y' per x.
    pub d: f64,
    /// y' per y.
    pub e: f64,
    /// y' offset.
    pub f: f64,
}

impl Default for Affine {
    fn default() -> Affine {
        Affine::IDENTITY
    }
}

/// Snaps a bound within 1e-9 of a whole number to it (so turns by 90° fit exactly).
pub(super) fn snap(v: f64) -> f64 {
    let r = v.round();
    if (v - r).abs() <= 1e-9 {
        r
    } else {
        v
    }
}

impl Affine {
    /// The map that leaves every point where it is.
    pub const IDENTITY: Affine = Affine::rows([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);

    /// The map with rows `[a, b, c]` and `[d, e, f]`.
    const fn rows([a, b, c]: [f64; 3], [d, e, f]: [f64; 3]) -> Affine {
        Affine { a, b, c, d, e, f }
    }

    /// A move by (`tx`, `ty`).
    pub fn translate(tx: f64, ty: f64) -> Affine {
        Affine { c: tx, f: ty, ..Affine::IDENTITY }
    }

    /// A scale by `sx` and `sy` about the origin.
    pub fn scale(sx: f64, sy: f64) -> Affine {
        Affine { a: sx, e: sy, ..Affine::IDENTITY }
    }

    /// A turn by `deg` degrees about the origin, clockwise on screen. Multiples of 90° give exact 0 and ±1.
    pub fn rotate(deg: f64) -> Affine {
        let q = deg.rem_euclid(360.0);
        let (cos, sin) = if q == 0.0 {
            (1.0, 0.0)
        } else if q == 90.0 {
            (0.0, 1.0)
        } else if q == 180.0 {
            (-1.0, 0.0)
        } else if q == 270.0 {
            (0.0, -1.0)
        } else {
            let t = q / 360.0;
            (cos_turns(t), cos_turns(t - 0.25))
        };
        Affine { a: cos, b: -sin, c: 0.0, d: sin, e: cos, f: 0.0 }
    }

    /// A turn by `deg` degrees about (`cx`, `cy`).
    pub fn rotate_about(deg: f64, cx: f64, cy: f64) -> Affine {
        let r = Affine::rotate(deg);
        Affine { c: cx - (r.a * cx + r.b * cy), f: cy - (r.d * cx + r.e * cy), ..r }
    }

    /// A shear: `x' = x + kx·y`, `y' = ky·x + y`.
    pub fn shear(kx: f64, ky: f64) -> Affine {
        Affine { b: kx, d: ky, ..Affine::IDENTITY }
    }

    /// A mirror left to right of an image `w` wide: `x' = w − x`.
    pub fn flip_h(w: f64) -> Affine {
        Affine { a: -1.0, c: w, ..Affine::IDENTITY }
    }

    /// A mirror top to bottom of an image `h` high: `y' = h − y`.
    pub fn flip_v(h: f64) -> Affine {
        Affine { e: -1.0, f: h, ..Affine::IDENTITY }
    }

    /// This map followed by `next`.
    pub fn then(&self, next: &Affine) -> Affine {
        let (p, q) = (self, next);
        Affine {
            a: q.a * p.a + q.b * p.d,
            b: q.a * p.b + q.b * p.e,
            c: q.a * p.c + q.b * p.f + q.c,
            d: q.d * p.a + q.e * p.d,
            e: q.d * p.b + q.e * p.e,
            f: q.d * p.c + q.e * p.f + q.f,
        }
    }

    /// The map that undoes this one, if there is one (not for a singular or non-finite matrix).
    pub fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.e - self.b * self.d;
        if !self.is_finite() || det == 0.0 || !det.is_finite() {
            return None;
        }
        let (a, b, d, e) = (self.e / det, -self.b / det, -self.d / det, self.a / det);
        let m = Affine { a, b, c: -(a * self.c + b * self.f), d, e, f: -(d * self.c + e * self.f) };
        m.is_finite().then_some(m)
    }

    /// Where the map takes the point (`x`, `y`).
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.b * y + self.c, self.d * x + self.e * y + self.f)
    }

    /// The whole-pixel rectangle covering a `w` x `h` image after the map (the output [`Frame::Fit`](super::Frame)
    /// gives), or `None` when the map is not finite or the rectangle is beyond the `i32` range. Bounds within 1e-9
    /// of a whole pixel are taken as on it.
    ///
    /// ```
    /// use brightkiln::imaging::resample::Affine;
    /// use brightkiln::Rect;
    ///
    /// assert_eq!(Affine::rotate(90.0).bounds(4, 3), Some(Rect { x: -3, y: 0, w: 3, h: 4 }));
    /// ```
    pub fn bounds(&self, w: u32, h: u32) -> Option<Rect> {
        if !self.is_finite() {
            return None;
        }
        let (w, h) = (w as f64, h as f64);
        let pts = [self.apply(0.0, 0.0), self.apply(w, 0.0), self.apply(0.0, h), self.apply(w, h)];
        let lo = |f: fn(&(f64, f64)) -> f64| snap(pts.iter().map(f).fold(f64::INFINITY, f64::min)).floor();
        let hi = |f: fn(&(f64, f64)) -> f64| snap(pts.iter().map(f).fold(f64::NEG_INFINITY, f64::max)).ceil();
        let (x0, x1, y0, y1) = (lo(|p| p.0), hi(|p| p.0), lo(|p| p.1), hi(|p| p.1));
        let fits = |v: f64| v.is_finite() && v.abs() <= i32::MAX as f64;
        if !(fits(x0) && fits(y0) && fits(x1 - x0) && fits(y1 - y0)) {
            return None;
        }
        Some(Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
    }

    pub(crate) fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f].iter().all(|v| v.is_finite())
    }

    /// The linear part, row by row.
    pub(crate) fn linear(&self) -> [[f64; 2]; 2] {
        [[self.a, self.b], [self.d, self.e]]
    }
}

/// How the sampling window sits in the source for a map with linear part `l` (source to output): the source
/// offset `d` from a mapped centre weighs `k(e₁)·k(e₂)` with `e = B·d`, `B = V·min(Σ, 1)·Vᵀ` from the singular
/// value decomposition `l = U·Σ·Vᵀ`, so the window stretches along the directions that shrink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Footprint {
    /// `B` is diagonal: `e = (bx·dx, by·dy)`, so the weights separate along the axes (the identity when nothing
    /// shrinks).
    Axes { bx: f64, by: f64 },
    /// A general symmetric `B`, row by row.
    General([[f64; 2]; 2]),
}

impl Footprint {
    /// The footprint of linear part `l` (finite and not singular).
    pub(crate) fn of(l: [[f64; 2]; 2]) -> Footprint {
        let [[a, b], [d, e]] = l;
        // lᵀl = [[p, q], [q, r]]
        let p = a * a + d * d;
        let q = a * b + d * e;
        let r = b * b + e * e;
        if q == 0.0 {
            return Footprint::Axes { bx: p.sqrt().min(1.0), by: r.sqrt().min(1.0) };
        }
        let mid = 0.5 * (p + r);
        let rad = (0.25 * (p - r) * (p - r) + q * q).sqrt();
        let (l1, l2) = (mid + rad, (mid - rad).max(0.0));
        let (s1, s2) = (l1.sqrt().min(1.0), l2.sqrt().min(1.0));
        if s1 == 1.0 && s2 == 1.0 {
            return Footprint::Axes { bx: 1.0, by: 1.0 };
        }
        // eigenvector of l1: (l1 − r, q) or (q, l1 − p), whichever is longer (the other may be all rounding);
        // the second eigenvector is its perpendicular
        let (vx, vy) = if (l1 - r).abs() >= (l1 - p).abs() { (l1 - r, q) } else { (q, l1 - p) };
        let n = (vx * vx + vy * vy).sqrt();
        let (vx, vy) = (vx / n, vy / n);
        // B = s1 v vᵀ + s2 v⊥ v⊥ᵀ
        let b11 = s1 * vx * vx + s2 * vy * vy;
        let b12 = (s1 - s2) * vx * vy;
        let b22 = s1 * vy * vy + s2 * vx * vx;
        Footprint::General([[b11, b12], [b12, b22]])
    }

    /// [`Footprint::of`] with the singular values held between `lo` and 1 (`min(max(σ, lo), 1)`): the window is
    /// stretched at most `1 / lo` times (the perspective sampler's bound).
    pub(crate) fn of_at_least(l: [[f64; 2]; 2], lo: f64) -> Footprint {
        let [[a, b], [d, e]] = l;
        let p = a * a + d * d;
        let q = a * b + d * e;
        let r = b * b + e * e;
        let clamp = |v: f64| v.max(lo).min(1.0);
        if q == 0.0 {
            return Footprint::Axes { bx: clamp(p.sqrt()), by: clamp(r.sqrt()) };
        }
        let mid = 0.5 * (p + r);
        let rad = (0.25 * (p - r) * (p - r) + q * q).sqrt();
        let (l1, l2) = (mid + rad, (mid - rad).max(0.0));
        let (s1, s2) = (clamp(l1.sqrt()), clamp(l2.sqrt()));
        if s1 == 1.0 && s2 == 1.0 {
            return Footprint::Axes { bx: 1.0, by: 1.0 };
        }
        let (vx, vy) = if (l1 - r).abs() >= (l1 - p).abs() { (l1 - r, q) } else { (q, l1 - p) };
        let n = (vx * vx + vy * vy).sqrt();
        let (vx, vy) = (vx / n, vy / n);
        let b11 = s1 * vx * vx + s2 * vy * vy;
        let b12 = (s1 - s2) * vx * vy;
        let b22 = s1 * vy * vy + s2 * vx * vx;
        Footprint::General([[b11, b12], [b12, b22]])
    }

    /// How far the window reaches from its centre along x and y, in source pixels, for kernel radius `r`.
    pub(crate) fn reach(&self, r: f64) -> (f64, f64) {
        match *self {
            Footprint::Axes { bx, by } => (r / bx, r / by),
            Footprint::General([[b11, b12], [_, b22]]) => {
                let det = b11 * b22 - b12 * b12;
                let (i11, i12, i22) = (b22 / det, -b12 / det, b11 / det);
                (r * (i11.abs() + i12.abs()), r * (i12.abs() + i22.abs()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_are_exact_at_quarter_turns_and_compose() {
        for (deg, want) in [(0.0, (1.0, 0.0)), (90.0, (0.0, 1.0)), (-90.0, (0.0, -1.0)), (540.0, (-1.0, 0.0))] {
            let m = Affine::rotate(deg);
            assert_eq!((m.a, m.d), want, "{deg}");
            assert_eq!((m.b, m.e), (-want.1, want.0), "{deg}");
        }
        let m = Affine::rotate(30.0);
        assert!((m.a - 3f64.sqrt() / 2.0).abs() < 1e-15 && (m.d - 0.5).abs() < 1e-15);
        let twice = Affine::rotate(17.0).then(&Affine::rotate(73.0));
        assert!(twice.a.abs() < 1e-15 && (twice.d - 1.0).abs() < 1e-15);
        let about = Affine::rotate_about(90.0, 2.0, 1.0);
        assert_eq!(about.apply(2.0, 1.0), (2.0, 1.0));
        assert_eq!(about.apply(3.0, 1.0), (2.0, 2.0));
        assert_eq!(Affine::flip_h(4.0).apply(1.0, 2.0), (3.0, 2.0));
        assert_eq!(Affine::flip_v(4.0).apply(1.0, 1.0), (1.0, 3.0));
        assert_eq!(Affine::shear(0.5, 0.0).apply(0.0, 2.0), (1.0, 2.0));
        assert!(Affine::scale(0.0, 1.0).inverse().is_none());
        assert!(Affine::translate(f64::NAN, 0.0).inverse().is_none());
        let m = Affine::rotate(33.0).then(&Affine::shear(0.3, -0.2)).then(&Affine::translate(4.0, -9.5));
        let (x, y) = m.inverse().unwrap().apply(m.apply(1.25, 7.5).0, m.apply(1.25, 7.5).1);
        assert!((x - 1.25).abs() < 1e-12 && (y - 7.5).abs() < 1e-12);
    }

    #[test]
    fn bounds_fit_quarter_turns_exactly() {
        assert_eq!(Affine::IDENTITY.bounds(5, 3), Some(Rect { x: 0, y: 0, w: 5, h: 3 }));
        assert_eq!(Affine::rotate(180.0).bounds(5, 3), Some(Rect { x: -5, y: -3, w: 5, h: 3 }));
        assert_eq!(Affine::scale(0.5, 0.5).bounds(5, 3), Some(Rect { x: 0, y: 0, w: 3, h: 2 }));
        let r = Affine::rotate_about(45.0, 5.0, 5.0).bounds(10, 10).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (-3, -3, 16, 16));
        assert_eq!(Affine::scale(1e12, 1.0).bounds(10, 10), None);
    }

    #[test]
    fn footprints_stretch_only_where_the_map_shrinks() {
        assert_eq!(Footprint::of(Affine::rotate(17.0).linear()), Footprint::Axes { bx: 1.0, by: 1.0 });
        assert_eq!(Footprint::of(Affine::scale(0.25, 3.0).linear()), Footprint::Axes { bx: 0.25, by: 1.0 });
        let m = Affine::scale(0.5, 0.5).then(&Affine::rotate(30.0));
        match Footprint::of(m.linear()) {
            Footprint::Axes { bx, by } => assert!((bx - 0.5).abs() < 1e-15 && (by - 0.5).abs() < 1e-15),
            f => panic!("{f:?}"),
        }
        // squash along x, then turn: B shrinks along the source x axis only
        let m = Affine::scale(0.25, 1.0).then(&Affine::rotate(30.0));
        let f = Footprint::of(m.linear());
        let Footprint::General(b) = f else {
            // the turn leaves lᵀl diagonal up to rounding; either form must describe the same B
            assert_eq!(f, Footprint::Axes { bx: 0.25, by: 1.0 });
            return;
        };
        assert!((b[0][0] - 0.25).abs() < 1e-12 && b[0][1].abs() < 1e-12 && (b[1][1] - 1.0).abs() < 1e-12);
        // a shear that shrinks along a diagonal
        let f = Footprint::of(Affine::shear(-0.9, -0.9).linear());
        let Footprint::General(b) = f else { panic!("{f:?}") };
        // the (1, 1) direction scales by 0.1 and the (1, -1) direction grows (1.9), so B = diag-free mix
        assert!((b[0][0] - 0.55).abs() < 1e-12 && (b[0][1] + 0.45).abs() < 1e-12, "{b:?}");
        let (rx, ry) = f.reach(1.0);
        assert!((rx - 10.0).abs() < 1e-9 && (ry - 10.0).abs() < 1e-9, "{rx} {ry}");
    }
}
