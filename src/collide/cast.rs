//! Sweeping one shape along a straight motion against another: the time of impact.
//!
//! Between shapes with straight sides, the faces give the time and the normal at once ([`exact::meet`]). With a radius, it is
//! conservative advancement on the cores: the closest points of the two cores give a separating line, and the
//! moving shape cannot cross it before it has closed the gap along that line, so stepping by that much is always
//! safe. Faces meet in one or two steps; corners close in geometrically. Translation only: the distance between two
//! convex shapes along a straight motion is convex in time, so once a step stops closing the gap it never will.

use super::exact::{self, V};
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
    let m = V::from(motion);
    let faces = a.edge_count() + b.edge_count() > 0;
    let r = f64::from(a.r) + f64::from(b.r);
    if faces && r == 0.0 {
        let (t, n) = exact::meet(a, m, b)?;
        let at = exact::closest(a, m.times(t), b).1;
        return Some(hit(t, at, n, b));
    }
    let tol = 1e-5 * (1.0 + m.length()) + 4e-6 * (f64::from(exact::extent(a, b)) + r);
    let mut t = 0.0;
    for _ in 0..MAX_STEPS {
        let (d, at) = exact::closest(a, m.times(t), b);
        let Some(n) = exact::direction(a, m.times(t), b, d) else {
            // Two points in one place.
            return Some(hit(t, at, m.unit()?, b));
        };
        let gap = d.length() - r;
        let closing = m.dot(n);
        if closing <= 0.0 {
            return None;
        }
        if gap <= tol {
            return Some(hit(t, at, n, b));
        }
        t += gap / closing;
        if t > 1.0 {
            return None;
        }
    }
    let (d, at) = exact::closest(a, m.times(t), b);
    let n = exact::direction(a, m.times(t), b, d).or(m.unit())?;
    Some(hit(t, at, n, b))
}

/// The hit at `t`, with `at` on the core of `b` and `n` the direction from `a` to `b`.
fn hit(t: f64, at: V, n: V, b: &Core) -> CastHit {
    let normal = n.times(-1.0);
    let point = at.plus(normal.times(b.r.into())).to_f32();
    CastHit { t: t as f32, point, normal: normal.to_f32(), start_overlap: false }
}
