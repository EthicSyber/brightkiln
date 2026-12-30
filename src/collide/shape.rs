//! The shapes, and the convex "core plus radius" form the tests work on.

use super::Vec2;
use crate::sprite::sin_cos_deg;
use std::fmt;

/// The most points a [`Polygon`] can have.
pub const MAX_POLYGON_POINTS: usize = 8;

/// An axis-aligned rectangle from `min` (top left) to `max` (bottom right), edges included.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aabb {
    /// The smallest corner (top-left).
    pub min: Vec2,
    /// The largest corner (bottom-right).
    pub max: Vec2,
}

impl Aabb {
    /// The rectangle at `(x, y)` (top left) of size `w` by `h`. A negative size extends left or up instead.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Aabb {
        Aabb::from_corners(Vec2::new(x, y), Vec2::new(x + w, y + h))
    }

    /// The rectangle with these two opposite corners, in any order.
    pub fn from_corners(a: Vec2, b: Vec2) -> Aabb {
        Aabb { min: Vec2::new(a.x.min(b.x), a.y.min(b.y)), max: Vec2::new(a.x.max(b.x), a.y.max(b.y)) }
    }

    /// The rectangle of size `size` centred on `center`.
    pub fn from_center(center: Vec2, size: Vec2) -> Aabb {
        let h = Vec2::new(size.x.abs(), size.y.abs()) * 0.5;
        Aabb { min: center - h, max: center + h }
    }

    /// Its width.
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    /// Its height.
    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    /// Its centre.
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Whether the two rectangles overlap (touching counts).
    pub fn overlaps(&self, o: &Aabb) -> bool {
        self.min.x <= o.max.x && o.min.x <= self.max.x && self.min.y <= o.max.y && o.min.y <= self.max.y
    }

    /// The smallest rectangle holding both.
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb {
            min: Vec2::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: Vec2::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
}

/// A circle (with its inside).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Circle {
    /// The centre.
    pub center: Vec2,
    /// Not negative.
    pub radius: f32,
}

/// A line segment from `a` to `b`, with no thickness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Segment {
    /// One end.
    pub a: Vec2,
    /// The other end.
    pub b: Vec2,
}

/// Why [`Polygon::new`] refused its points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolygonError {
    /// Fewer than 3 points.
    TooFew,
    /// More than [`MAX_POLYGON_POINTS`].
    TooMany,
    /// A coordinate is NaN or infinite.
    NotFinite,
    /// The points do not go around a convex shape with every corner turning the same way (this includes repeated
    /// points, three points in a line, and a polygon with no area).
    NotConvex,
}

impl fmt::Display for PolygonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PolygonError::TooFew => "a polygon needs at least 3 points",
            PolygonError::TooMany => "a polygon has at most 8 points",
            PolygonError::NotFinite => "a polygon point is not finite",
            PolygonError::NotConvex => "the polygon is not strictly convex",
        })
    }
}

impl std::error::Error for PolygonError {}

/// A convex polygon of 3 to [`MAX_POLYGON_POINTS`] points (with its inside).
///
/// The points may be given going either way round; they are kept going clockwise on screen (each corner turns
/// right, so `cross > 0` with y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Polygon {
    pts: [Vec2; MAX_POLYGON_POINTS],
    len: u8,
}

impl Polygon {
    /// A polygon through `points`, which must be strictly convex (see [`PolygonError`]).
    pub fn new(points: &[Vec2]) -> Result<Polygon, PolygonError> {
        let n = points.len();
        if n < 3 {
            return Err(PolygonError::TooFew);
        }
        if n > MAX_POLYGON_POINTS {
            return Err(PolygonError::TooMany);
        }
        if !points.iter().all(|p| p.is_finite()) {
            return Err(PolygonError::NotFinite);
        }
        // Strictly convex and going round once: every other point lies strictly on the same side of every edge.
        let first = (points[1] - points[0]).cross(points[2] - points[1]);
        let inside = |i: usize, k: usize| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            (b - a).cross(points[k] - a) * first > 0.0
        };
        if first == 0.0 || !(0..n).all(|i| (0..n).filter(|&k| k != i && k != (i + 1) % n).all(|k| inside(i, k))) {
            return Err(PolygonError::NotConvex);
        }
        let mut pts = [Vec2::ZERO; MAX_POLYGON_POINTS];
        if first > 0.0 {
            pts[..n].copy_from_slice(points);
        } else {
            for (i, p) in points.iter().rev().enumerate() {
                pts[i] = *p;
            }
        }
        Ok(Polygon { pts, len: n as u8 })
    }

    /// A rectangle of size `size` centred on `center`, turned `degrees` clockwise. Fails if a side is 0.
    pub fn rotated_rect(center: Vec2, size: Vec2, degrees: f32) -> Result<Polygon, PolygonError> {
        let h = Vec2::new(size.x.abs(), size.y.abs()) * 0.5;
        let p =
            Polygon::new(&[Vec2::new(-h.x, -h.y), Vec2::new(h.x, -h.y), Vec2::new(h.x, h.y), Vec2::new(-h.x, h.y)])?;
        Ok(p.rotated(degrees, Vec2::ZERO).translated(center))
    }

    /// A regular polygon with `sides` corners (3 to 8) at `radius` from `center`, the first one straight right of
    /// the center before turning everything `degrees` clockwise.
    pub fn regular(center: Vec2, radius: f32, sides: usize, degrees: f32) -> Result<Polygon, PolygonError> {
        if sides < 3 {
            return Err(PolygonError::TooFew);
        }
        if sides > MAX_POLYGON_POINTS {
            return Err(PolygonError::TooMany);
        }
        let mut pts = [Vec2::ZERO; MAX_POLYGON_POINTS];
        for (i, p) in pts.iter_mut().enumerate().take(sides) {
            let (s, c) = sin_cos_deg(degrees as f64 + 360.0 * i as f64 / sides as f64);
            *p = center + Vec2::new((c * radius as f64) as f32, (s * radius as f64) as f32);
        }
        Polygon::new(&pts[..sides])
    }

    /// The points, going clockwise on screen.
    pub fn points(&self) -> &[Vec2] {
        &self.pts[..self.len as usize]
    }

    /// The polygon moved by `d`.
    pub fn translated(&self, d: Vec2) -> Polygon {
        let mut p = *self;
        for v in p.pts[..p.len as usize].iter_mut() {
            *v += d;
        }
        p
    }

    /// The polygon turned `degrees` clockwise on screen around `pivot`.
    pub fn rotated(&self, degrees: f32, pivot: Vec2) -> Polygon {
        let (s, c) = sin_cos_deg(degrees as f64);
        let mut p = *self;
        for v in p.pts[..p.len as usize].iter_mut() {
            let (x, y) = ((v.x - pivot.x) as f64, (v.y - pivot.y) as f64);
            *v = pivot + Vec2::new((x * c - y * s) as f32, (x * s + y * c) as f32);
        }
        p
    }

    /// The center of the area.
    pub fn centroid(&self) -> Vec2 {
        let pts = self.points();
        let o = pts[0];
        let (mut area2, mut cx, mut cy) = (0.0f32, 0.0f32, 0.0f32);
        for i in 1..pts.len() - 1 {
            let (a, b) = (pts[i] - o, pts[i + 1] - o);
            let w = a.cross(b);
            area2 += w;
            cx += w * (a.x + b.x);
            cy += w * (a.y + b.y);
        }
        o + Vec2::new(cx, cy) / (3.0 * area2)
    }
}

/// A shape to test for collision. See the [module docs](super).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// An axis-aligned rectangle.
    Rect(Aabb),
    /// A circle.
    Circle(Circle),
    /// A convex polygon.
    Polygon(Polygon),
    /// A line segment.
    Segment(Segment),
}

impl Shape {
    /// The rectangle at `(x, y)` (top left) of size `w` by `h` (see [`Aabb::new`]).
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Shape {
        Shape::Rect(Aabb::new(x, y, w, h))
    }

    /// A circle; a negative radius counts as 0.
    pub fn circle(center: Vec2, radius: f32) -> Shape {
        Shape::Circle(Circle { center, radius: radius.max(0.0) })
    }

    /// The segment from `a` to `b`.
    pub fn segment(a: Vec2, b: Vec2) -> Shape {
        Shape::Segment(Segment { a, b })
    }

    /// A convex polygon (see [`Polygon::new`]).
    pub fn polygon(points: &[Vec2]) -> Result<Shape, PolygonError> {
        Polygon::new(points).map(Shape::Polygon)
    }

    /// The smallest axis-aligned rectangle holding the shape.
    pub fn aabb(&self) -> Aabb {
        match self {
            Shape::Rect(r) => *r,
            Shape::Circle(c) => {
                let r = Vec2::new(c.radius, c.radius);
                Aabb { min: c.center - r, max: c.center + r }
            }
            Shape::Polygon(p) => {
                let pts = p.points();
                let mut b = Aabb { min: pts[0], max: pts[0] };
                for v in &pts[1..] {
                    b = b.union(&Aabb { min: *v, max: *v });
                }
                b
            }
            Shape::Segment(s) => Aabb::from_corners(s.a, s.b),
        }
    }

    /// The shape moved by `d`.
    pub fn translated(&self, d: Vec2) -> Shape {
        match self {
            Shape::Rect(r) => Shape::Rect(Aabb { min: r.min + d, max: r.max + d }),
            Shape::Circle(c) => Shape::Circle(Circle { center: c.center + d, radius: c.radius }),
            Shape::Polygon(p) => Shape::Polygon(p.translated(d)),
            Shape::Segment(s) => Shape::Segment(Segment { a: s.a + d, b: s.b + d }),
        }
    }

    /// The point the shape is placed by: a rectangle's or circle's center, a polygon's centroid, a segment's middle.
    pub fn center(&self) -> Vec2 {
        match self {
            Shape::Rect(r) => r.center(),
            Shape::Circle(c) => c.center,
            Shape::Polygon(p) => p.centroid(),
            Shape::Segment(s) => (s.a + s.b) * 0.5,
        }
    }

    /// Whether `p` is in the shape (the boundary counts).
    pub fn contains_point(&self, p: Vec2) -> bool {
        self.core().contains(p)
    }

    /// The convex core and radius the tests work on. Degenerate shapes get a smaller core (a rectangle with no width
    /// is a segment, a segment with both ends equal is a point), so every edge of a core has a length.
    pub(crate) fn core(&self) -> Core {
        match self {
            Shape::Rect(r) => {
                if r.min.x == r.max.x || r.min.y == r.max.y {
                    Core::segment(r.min, r.max, 0.0)
                } else {
                    Core::new(&[r.min, Vec2::new(r.max.x, r.min.y), r.max, Vec2::new(r.min.x, r.max.y)], 0.0)
                }
            }
            Shape::Circle(c) => Core::new(&[c.center], c.radius.max(0.0)),
            Shape::Polygon(p) => Core::new(p.points(), 0.0),
            Shape::Segment(s) => Core::segment(s.a, s.b, 0.0),
        }
    }
}

/// A convex point set (1 point, a segment of 2, or a polygon of 3+ going clockwise on screen) grown by `r`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Core {
    pub v: [Vec2; MAX_POLYGON_POINTS],
    pub n: usize,
    pub r: f32,
}

impl Core {
    pub fn new(points: &[Vec2], r: f32) -> Core {
        let mut v = [Vec2::ZERO; MAX_POLYGON_POINTS];
        v[..points.len()].copy_from_slice(points);
        Core { v, n: points.len(), r }
    }

    pub fn segment(a: Vec2, b: Vec2, r: f32) -> Core {
        if a == b {
            Core::new(&[a], r)
        } else {
            Core::new(&[a, b], r)
        }
    }

    pub fn points(&self) -> &[Vec2] {
        &self.v[..self.n]
    }

    /// The edges as `(start, end)`: none for a point, one for a segment, `n` for a polygon.
    pub fn edge(&self, i: usize) -> (Vec2, Vec2) {
        (self.v[i], self.v[(i + 1) % self.n])
    }

    pub fn edge_count(&self) -> usize {
        match self.n {
            1 => 0,
            2 => 1,
            n => n,
        }
    }

    /// The point of the core closest to `p`, ignoring the inside of a polygon (so for a point inside a polygon this
    /// is on its boundary).
    pub fn closest_on_boundary(&self, p: Vec2) -> Vec2 {
        if self.n == 1 {
            return self.v[0];
        }
        let mut best = self.v[0];
        let mut best_d = f32::INFINITY;
        for i in 0..self.edge_count() {
            let (a, b) = self.edge(i);
            let q = closest_on_segment(p, a, b);
            let d = (p - q).length_squared();
            if d < best_d {
                best_d = d;
                best = q;
            }
        }
        best
    }

    /// Whether `p` is inside a polygon core (edges included); false for points and segments.
    pub fn polygon_contains(&self, p: Vec2) -> bool {
        // (a polygon that is almost a line has sides all but parallel, which do not tell where it ends; its box does)
        let within = |of: fn(&Vec2) -> f32| {
            let v = of(&p);
            self.points().iter().any(|q| of(q) <= v) && self.points().iter().any(|q| of(q) >= v)
        };
        self.n >= 3
            && within(|q| q.x)
            && within(|q| q.y)
            && (0..self.n).all(|i| {
                let (a, b) = self.edge(i);
                is_right_of(b - a, p - a)
            })
    }

    /// Whether `p` is within `r` of the core.
    pub fn contains(&self, p: Vec2) -> bool {
        if self.polygon_contains(p) {
            return true;
        }
        let q = self.closest_on_boundary(p);
        (p - q).length_squared() <= self.r * self.r
    }
}

/// Whether `w` is clockwise from `d` on screen, or along its line: `d.cross(w) >= 0`, but for products too small for an `f32`,
/// which would round to 0 and put a point beside a very thin shape on its edge. Those are compared in `f64`, where they are exact.
fn is_right_of(d: Vec2, w: Vec2) -> bool {
    let (l, r) = (d.x * w.y, d.y * w.x);
    if l.abs() < f32::MIN_POSITIVE && r.abs() < f32::MIN_POSITIVE {
        return f64::from(d.x) * f64::from(w.y) >= f64::from(d.y) * f64::from(w.x);
    }
    l - r >= 0.0
}

/// The point of segment `ab` closest to `p` (`a` when the segment has no length).
pub(crate) fn closest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    let len2 = d.length_squared();
    if len2 <= 0.0 {
        return a;
    }
    let t = ((p - a).dot(d) / len2).clamp(0.0, 1.0);
    if t == 1.0 {
        b
    } else {
        a + d * t
    }
}
