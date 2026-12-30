//! What tells directions apart when shapes nearly touch, in `f64`.
//!
//! The direction from one shape to the other is the difference of two points. In `f32`, once they are closer than about a
//! millionth of their coordinates, that difference is mostly rounding error, and can point anywhere. The difference of two `f32`
//! coordinates is almost always exact in `f64`, so these start from differences.

use super::shape::Core;
use super::Vec2;

/// A vector in `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct V {
    pub x: f64,
    pub y: f64,
}

impl V {
    pub fn new(x: f64, y: f64) -> V {
        V { x, y }
    }

    /// `b - a`.
    pub fn between(a: Vec2, b: Vec2) -> V {
        V::new(f64::from(b.x) - f64::from(a.x), f64::from(b.y) - f64::from(a.y))
    }

    pub fn dot(self, o: V) -> f64 {
        self.x * o.x + self.y * o.y
    }

    pub fn times(self, k: f64) -> V {
        V::new(self.x * k, self.y * k)
    }

    pub fn plus(self, o: V) -> V {
        V::new(self.x + o.x, self.y + o.y)
    }

    pub fn minus(self, o: V) -> V {
        V::new(self.x - o.x, self.y - o.y)
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn unit(self) -> Option<V> {
        let l = self.length();
        (l > 0.0 && l.is_finite()).then(|| self.times(1.0 / l))
    }

    pub fn to_f32(self) -> Vec2 {
        Vec2::new(self.x as f32, self.y as f32)
    }
}

impl From<Vec2> for V {
    fn from(v: Vec2) -> V {
        V::new(v.x.into(), v.y.into())
    }
}

/// Gives `see` every direction from `a` to `b` in which a face of one of them can keep them apart (a unit vector), and how far apart
/// the cores are along it (negative when they overlap). Points have no faces, so two points give none.
pub(crate) fn faces(a: &Core, b: &Core, mut see: impl FnMut(V, f64)) {
    for (of, other, side) in [(a, b, 1.0), (b, a, -1.0)] {
        let mut face = |at: Vec2, u: V| {
            let gap = other.points().iter().map(|p| V::between(at, *p).dot(u)).fold(f64::INFINITY, f64::min);
            see(u.times(side), gap);
        };
        for i in 0..of.edge_count() {
            let (p, q) = of.edge(i);
            let Some(d) = V::between(p, q).unit() else { continue };
            let u = V::new(d.y, -d.x);
            if of.n == 2 {
                face(q, d);
                face(p, d.times(-1.0));
                face(p, u.times(-1.0));
            }
            face(p, u);
        }
    }
}

/// The shortest way from `a`, moved by `by`, to `b`, and where on `b` it ends, for cores that do not overlap.
pub(crate) fn closest(a: &Core, by: V, b: &Core) -> (V, V) {
    let mut best = (f64::INFINITY, V::new(0.0, 0.0), V::new(0.0, 0.0));
    let mut see = |d: V, end: V| {
        let l = d.dot(d);
        if l < best.0 {
            best = (l, d, end);
        }
    };
    for p in a.points() {
        each_edge(b, |q0, q1| {
            let d = V::between(*p, q0).minus(by);
            let e = V::between(q0, q1);
            let along = e.times(nearest(d, e));
            see(d.plus(along), V::from(q0).plus(along));
        });
    }
    for q in b.points() {
        each_edge(a, |p0, p1| {
            let d = V::between(*q, p0).plus(by);
            let e = V::between(p0, p1);
            see(d.plus(e.times(nearest(d, e))).times(-1.0), V::from(*q));
        });
    }
    (best.1, best.2)
}

fn each_edge(c: &Core, mut f: impl FnMut(Vec2, Vec2)) {
    match c.edge_count() {
        0 => f(c.v[0], c.v[0]),
        n => (0..n).for_each(|i| f(c.edge(i).0, c.edge(i).1)),
    }
}

/// How far along `e`, which starts at `d`, it is nearest to the origin: 0 to 1.
fn nearest(d: V, e: V) -> f64 {
    let l = e.dot(e);
    if l > 0.0 {
        (-d.dot(e) / l).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The largest coordinate, for telling what is no more than rounding.
pub(crate) fn extent(a: &Core, b: &Core) -> f32 {
    a.points().iter().chain(b.points()).fold(0.0, |m, p| m.max(p.x.abs()).max(p.y.abs()))
}

/// The unit direction from `a` moved by `by` to `b`, when `d` is the shortest way between them. When that is too short to have one, or
/// leads out from inside, it is the direction of the face that keeps them furthest apart; `None` for two points in one place.
pub(crate) fn direction(a: &Core, by: V, b: &Core, d: V) -> Option<V> {
    let size = f64::from(extent(a, b)) + by.length();
    if d.length() > 1e-3 * size {
        return d.unit();
    }
    let mut best: Option<(f64, V)> = None;
    faces(a, b, |u, gap| {
        let gap = gap - by.dot(u);
        if best.is_none_or(|(g, _)| gap > g) {
            best = Some((gap, u));
        }
    });
    match best {
        Some((gap, u)) if gap <= 0.0 || d.length() <= 1e-12 * size => Some(u),
        _ => d.unit(),
    }
}

/// When core `a`, moving by `motion`, first touches core `b`, as a part of the motion from 0 to 1, and the direction from `a` to `b` of the
/// face it meets. The radii are left out, and one of the two must have faces.
///
/// Each face keeps them apart until some time, or from some time on, so they meet when the last face has let go, if none has taken
/// hold again by then.
pub(crate) fn meet(a: &Core, motion: V, b: &Core) -> Option<(f64, V)> {
    let mut start: Option<(f64, V)> = None;
    let mut end = 1.0f64;
    let mut misses = false;
    let mut widest: Option<(f64, V)> = None;
    faces(a, b, |u, gap| {
        let closing = motion.dot(u);
        if widest.is_none_or(|(g, _)| gap > g) {
            widest = Some((gap, u));
        }
        if gap > 0.0 {
            misses |= closing <= 0.0;
            let t = gap / closing;
            if start.is_none_or(|(s, _)| t > s) {
                start = Some((t, u));
            }
        } else if closing < 0.0 {
            end = end.min(gap / closing);
        }
    });
    // The sides of a polygon that is almost a line are all but parallel, and do not tell where it ends. Its box does.
    for u in [V::new(1.0, 0.0), V::new(-1.0, 0.0), V::new(0.0, 1.0), V::new(0.0, -1.0)] {
        let reach = |c: &Core, u: V| {
            c.points().iter().copied().reduce(|p, q| if V::between(p, q).dot(u) > 0.0 { q } else { p })
        };
        let (Some(p), Some(q)) = (reach(a, u), reach(b, u.times(-1.0))) else { continue };
        let (gap, closing) = (V::between(p, q).dot(u), motion.dot(u));
        if gap > 0.0 {
            misses |= closing <= 0.0;
            // (at a corner, the box and the sides give the same time but for rounding, and a side is what is met)
            if start.is_none_or(|(s, _)| gap / closing > s + 1e-9) {
                start = Some((gap / closing, u));
            }
        } else if closing < 0.0 {
            end = end.min(gap / closing + 1e-9);
        }
    }
    if misses {
        return None;
    }
    match start {
        // (a shape thinner than the rounding of these times is met all the same)
        Some((t, _)) => start.filter(|_| t <= end + 1e-12 && t <= 1.0),
        // They touch already.
        None => widest.filter(|(_, u)| motion.dot(*u) > 0.0).map(|(_, u)| (0.0, u)),
    }
}
