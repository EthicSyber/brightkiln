//! Sweeping one shape along a straight motion against another: the time of impact.
//!
//! Conservative advancement on the cores: the closest points of the two cores give a separating line, and the
//! moving shape cannot cross it before it has closed the gap along that line, so stepping by that much is always
//! safe. Faces meet in one or two steps; corners close in geometrically. Translation only: the distance between two
//! convex shapes along a straight motion is convex in time, so once a step stops closing the gap it never will.

use super::narrow;
use super::shape::{Core, Shape};
use super::Vec2;

/// Where a moving shape first meets another. See [`Shape::cast`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastHit {
    /// How far along the motion, from 0 (where it starts) to 1 (the whole motion). At `t` the shapes touch, or are a
    /// hair apart (or, through rounding, a hair into each other).
    pub t: f32,
    /// The contact point on the other shape's surface.
    pub point: Vec2,
    /// Unit normal of the other shape's surface there, facing the moving shape.
    pub normal: Vec2,
    /// The shapes already overlapped at the start and the motion goes further in (then `t` is 0 and `normal` is the
    /// way out, as from [`collide`](super::collide)).
    pub start_overlap: bool,
}

/// The most advancement steps before a cast gives up and reports a hit where it got to (which is still safe).
const MAX_STEPS: usize = 64;

impl Shape {
    /// Sweeps this shape by `motion` against `other` (which stays put) and returns the first contact, or `None` if
    /// the motion stays clear of it.
    ///
    /// If the shapes already overlap (touching counts), the cast hits at once with `start_overlap` set when the
    /// motion goes deeper (`motion` against the way out); motion that leaves, or runs along, the overlap is not
    /// stopped, so a shape resting on a floor can slide along it or step off it. A zero motion never hits.
    pub fn cast(&self, motion: Vec2, other: &Shape) -> Option<CastHit> {
        cast_cores(&self.core(), motion, &other.core())
    }
}

pub(crate) fn cast_cores(a: &Core, motion: Vec2, b: &Core) -> Option<CastHit> {
    if !motion.is_finite() || motion == Vec2::ZERO {
        return None;
    }
    if let Some(c) = narrow::collide(a, b) {
        if motion.dot(c.normal) > 0.0 {
            let p = c.points()[0];
            return Some(CastHit { t: 0.0, point: p, normal: -c.normal, start_overlap: true });
        }
        return None;
    }
    let r = a.r + b.r;
    let mut extent = 0.0f32;
    for p in a.points().iter().chain(b.points()) {
        extent = extent.max(p.x.abs()).max(p.y.abs());
    }
    let tol = 1e-5 * (1.0 + motion.length()) + 4e-6 * (extent + r);
    let mut t = 0.0f32;
    // Unit vector from the moving core toward the other, from the last step that had one.
    let mut n = Vec2::ZERO;
    let mut moved = *a;
    for step in 0..MAX_STEPS {
        if step > 0 {
            // Rounding can carry the last step a hair into the other shape: that is the contact.
            if let Some(c) = narrow::collide(&moved, b) {
                return Some(CastHit { t, point: c.points()[0], normal: -n, start_overlap: false });
            }
        }
        let (pa, pb) = narrow::closest_pair(&moved, b);
        let d = pb - pa;
        let gap = d.length() - r;
        // The direction between the closest points is only trusted while they are clearly apart.
        if gap > tol || n == Vec2::ZERO {
            if let Some(u) = d.normalized() {
                n = u;
            }
        }
        if n == Vec2::ZERO {
            return Some(hit(t, pb, n, b.r));
        }
        if gap <= tol && step > 0 {
            // Got here by closing in, so this is the contact.
            return Some(hit(t, pb, n, b.r));
        }
        let closing = motion.dot(n);
        if closing <= 0.0 {
            return None;
        }
        if gap <= tol {
            return Some(hit(t, pb, n, b.r));
        }
        let next = t + gap / closing;
        if next > 1.0 {
            return None;
        }
        t = next;
        moved = translate(a, motion * t);
    }
    Some(hit(t, narrow::closest_pair(&moved, b).1, n, b.r))
}

fn hit(t: f32, pb: Vec2, n: Vec2, rb: f32) -> CastHit {
    let normal = if n == Vec2::ZERO { Vec2::new(0.0, -1.0) } else { -n };
    CastHit { t, point: pb + normal * rb, normal, start_overlap: false }
}

fn translate(c: &Core, d: Vec2) -> Core {
    let mut out = *c;
    for p in &mut out.v[..out.n] {
        *p += d;
    }
    out
}
