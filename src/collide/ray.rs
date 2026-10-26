//! Casting a segment (a ray with an end) against a shape.

use super::shape::Shape;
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
                let m = from - c.center;
                let a = dir.dot(dir);
                let b = m.dot(dir);
                let k = m.dot(m) - c.radius * c.radius;
                let disc = b * b - a * k;
                if a <= 0.0 || disc < 0.0 || disc.is_nan() || b > 0.0 {
                    return None;
                }
                let t = (-b - disc.sqrt()) / a;
                let point = from + dir * t;
                (t, (point - c.center).normalized().or((-dir).normalized())?)
            }
            _ => {
                // Clip the cast by each face's half-plane `u . x <= offset` (Cyrus-Beck). A segment is the meeting
                // of four half-planes: both sides and both ends.
                let core = self.core();
                let mut planes = [(Vec2::ZERO, 0.0f32); 8];
                let mut k = 0;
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
                    2 => {
                        let (a, b) = (core.v[0], core.v[1]);
                        let d = (b - a).normalized()?;
                        let n = Vec2::new(d.y, -d.x);
                        planes[0] = (n, a.dot(n));
                        planes[1] = (-n, -a.dot(n));
                        planes[2] = (d, b.dot(d));
                        planes[3] = (-d, -a.dot(d));
                        k = 4;
                    }
                    n => {
                        for i in 0..n {
                            let (a, b) = core.edge(i);
                            let u = Vec2::new(b.y - a.y, a.x - b.x).normalized()?;
                            planes[k] = (u, a.dot(u));
                            k += 1;
                        }
                    }
                }
                let (mut t_in, mut t_out) = (0.0f32, 1.0f32);
                let mut normal = None;
                for &(u, offset) in &planes[..k] {
                    let denom = u.dot(dir);
                    let num = offset - u.dot(from);
                    if denom == 0.0 {
                        if num < 0.0 {
                            return None;
                        }
                        continue;
                    }
                    let t = num / denom;
                    if denom < 0.0 {
                        if normal.is_none() || t > t_in {
                            t_in = t.max(t_in);
                            normal = Some(u);
                        }
                    } else if t < t_out {
                        t_out = t;
                    }
                }
                if t_in > t_out || t_in.is_nan() || t_out.is_nan() {
                    return None;
                }
                (t_in, normal?)
            }
        };
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        Some(RayHit { t, point: from + dir * t, normal, inside: false })
    }
}
