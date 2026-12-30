//! Casting a segment (a ray with an end) against a shape.

use super::exact::{self, V};
use super::shape::{Core, Shape};
use super::Vec2;

/// Where a cast first meets a shape. See [`Shape::raycast`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// How far along the cast, from 0 (its start) to 1 (its end).
    pub t: f32,
    /// The point hit: `from + (to - from) * t`.
    pub point: Vec2,
    /// The unit surface normal there, facing back toward the cast; zero when `inside`.
    pub normal: Vec2,
    /// The cast started inside the shape (then `t` is 0 and `point` is the start).
    pub inside: bool,
}

impl Shape {
    /// The first point where the segment from `from` to `to` meets the shape, or `None` if it misses.
    ///
    /// A cast that starts inside (or on the edge of) the shape hits at once with `inside` set. Hitting a corner
    /// exactly gives the normal of one of the faces meeting there. A segment shape is hit on either side; a cast
    /// running along one hits its nearer end, with the normal pointing out of that end.
    pub fn raycast(&self, from: Vec2, to: Vec2) -> Option<RayHit> {
        if self.contains_point(from) {
            return Some(RayHit { t: 0.0, point: from, normal: Vec2::ZERO, inside: true });
        }
        let dir = to - from;
        let (t, normal) = match self {
            Shape::Circle(c) => {
                // |from + dir t - c| = r, the smaller root (the start is outside, so it is the entry).
                let (d, m, r) = (V::between(from, to), V::between(c.center, from), f64::from(c.radius));
                let (a, b) = (d.dot(d), m.dot(d));
                // How far the line passes from the center.
                let off = (m.x * d.y - m.y * d.x) / a.sqrt();
                let disc = (r - off) * (r + off);
                if a <= 0.0 || disc < 0.0 || disc.is_nan() || b > 0.0 {
                    return None;
                }
                let t = (-b / a.sqrt() - disc.sqrt()) / a.sqrt();
                let out = if r > 1e-9 * m.length() { m.plus(d.times(t)).unit() } else { None };
                (t as f32, out.or(d.times(-1.0).unit())?.to_f32())
            }
            _ => {
                let core = self.core();
                match core.n {
                    1 => {
                        // A point: hit only when the cast passes through it.
                        let c = core.v[0];
                        let a = dir.dot(dir);
                        if a <= 0.0 {
                            return None;
                        }
                        let t = (c - from).dot(dir) / a;
                        if !(0.0..=1.0).contains(&t) || from + dir * t != c {
                            return None;
                        }
                        return Some(RayHit { t, point: c, normal: (-dir).normalized()?, inside: false });
                    }
                    _ => {
                        let (t, n) = exact::meet(&Core::new(&[from], 0.0), V::between(from, to), &core)?;
                        (t as f32, n.times(-1.0).to_f32())
                    }
                }
            }
        };
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        Some(RayHit { t, point: from + dir * t, normal, inside: false })
    }
}
