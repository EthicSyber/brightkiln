//! 2D collision: shapes, overlap tests with contact information, segment casts and point tests.
//!
//! Coordinates are screen coordinates: x points right and **y points down**, in the same units as drawing (pixels,
//! or whatever the game chooses). Angles are in degrees, clockwise on screen, as for sprites. Everything is `f32`.
//!
//! The shapes ([`Shape`]) are an axis-aligned rectangle ([`Aabb`]), a [`Circle`], a convex [`Polygon`] of 3 to
//! [`MAX_POLYGON_POINTS`] points, and a line [`Segment`]. Every shape is a **closed** set: its boundary belongs to it,
//! so two shapes that only touch overlap with a depth of 0.
//!
//! - [`collide`] tells whether two shapes overlap and, if they do, returns a [`Contact`]: the unit `normal` pointing
//!   from the first shape toward the second, the `depth` (moving the first shape by `-normal * depth`, or the second
//!   by `normal * depth`, separates them, and no shorter move does), and one or two contact points in the overlap
//!   (two when two edges lie against each other, which keeps stacked boxes steady in a physics step). [`overlaps`] only
//!   answers yes or no.
//! - [`Shape::raycast`] casts the segment from one point to another against a shape and returns the first hit as a
//!   [`RayHit`]: `t` from 0 (the start) to 1 (the end), the point, and the surface normal there. A cast that starts
//!   inside the shape hits at once (`t = 0`, `inside = true`, zero normal).
//! - [`Shape::contains_point`] tests a point (the boundary counts as inside).
//! - [`Shape::cast`] sweeps a shape along a straight motion against another and returns the first contact as a
//!   [`CastHit`] (the time of impact).
//!
//! For many shapes, a [`SpatialGrid`] files them in square cells so queries only look at nearby ones: shapes in an
//! area, at a point or overlapping a shape, every overlapping pair, raycasts and swept casts, each returning ids
//! sorted. [`SpatialGrid::move_and_slide`] moves a character's shape through it, stopping at walls and sliding
//! along them, and reports floor, wall and ceiling hits (see [`SlideOptions`]). Each shape in a grid is on
//! [layers](SpatialGrid::set_layers) and has a mask of the layers it collides with; a [`QueryFilter`] applies them
//! to queries, casts and slides.
//!
//! A [`World`] holds simple rigid bodies (no rotation) in a grid and steps them at a fixed rate with gravity,
//! impulses, restitution and friction. A body ([`BodyDef`]) is static (level geometry), kinematic (moves only by
//! the velocity it is given: moving platforms and characters) or dynamic (falls, bounces and is pushed); sensors
//! report overlaps ([`World::contacts`], [`World::events`]) and push nothing. The [`World`] docs show a character
//! moved by a slide pushing crates.
//!
//! **Determinism.** The same inputs give bit-identical results on the same build and machine: there are no hash
//! orders or threads, the only math beyond `+ - * /` is `sqrt` (which IEEE 754 rounds exactly), and rotations take
//! their sine and cosine from the crate's own series once, when a shape is built. Results across platforms should
//! agree too but are not promised bit for bit. Non-finite inputs never panic, but their results are unspecified.
//!
//! ```
//! use brightkiln::collide::{collide, Circle, Shape, Vec2};
//!
//! let wall = Shape::rect(0.0, 0.0, 10.0, 100.0);
//! let ball = Shape::Circle(Circle { center: Vec2::new(12.0, 50.0), radius: 4.0 });
//! let contact = collide(&wall, &ball).unwrap();
//! assert_eq!((contact.normal, contact.depth), (Vec2::new(1.0, 0.0), 2.0));
//! let hit = wall.raycast(Vec2::new(50.0, 20.0), Vec2::new(-50.0, 20.0)).unwrap();
//! assert_eq!(hit.point, Vec2::new(10.0, 20.0));
//! ```

mod cast;
mod exact;
mod grid;
mod narrow;
mod ray;
mod shape;
mod slide;
#[cfg(test)]
mod tests;
mod world;
#[cfg(test)]
mod world_tests;

pub use cast::CastHit;
pub use grid::{GridError, QueryFilter, ShapeId, SpatialGrid, ALL_LAYERS, DEFAULT_LAYER};
pub use ray::RayHit;
pub use shape::{Aabb, Circle, Polygon, PolygonError, Segment, Shape, MAX_POLYGON_POINTS};
pub use slide::{SlideHit, SlideOptions, SlideResult};
pub use world::{shape_area, BodyContact, BodyDef, BodyId, BodyKind, ContactEvent, World, WorldError};

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// A 2D vector or point (y points down).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    /// Across, to the right.
    pub x: f32,
    /// Down the screen.
    pub y: f32,
}

impl Vec2 {
    /// (0, 0).
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    /// A vector from its parts.
    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }

    /// The dot product.
    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }

    /// The z part of the 3D cross product: positive when `o` is clockwise from `self` on screen.
    pub fn cross(self, o: Vec2) -> f32 {
        self.x * o.y - self.y * o.x
    }

    /// The squared length (no square root).
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// The length.
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    /// The unit vector in the same direction, or `None` for a zero or non-finite vector.
    ///
    /// A vector so short (or long) that its squared length leaves the normal `f32` range is scaled by its largest
    /// component first, so a very thin shape still has normals for its short edges.
    pub fn normalized(self) -> Option<Vec2> {
        let sq = self.length_squared();
        if sq >= f32::MIN_POSITIVE && sq.is_finite() {
            return Some(self / sq.sqrt());
        }
        let m = self.x.abs().max(self.y.abs());
        if !(m > 0.0 && m.is_finite()) {
            return None;
        }
        let s = self / m;
        Some(s / s.length())
    }

    /// The vector turned a quarter turn clockwise on screen: (x, y) becomes (-y, x).
    pub fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }

    /// `self + (o - self) * t`.
    pub fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        self + (o - self) * t
    }

    /// True when both parts are finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl From<(f32, f32)> for Vec2 {
    fn from((x, y): (f32, f32)) -> Vec2 {
        Vec2 { x, y }
    }
}

impl From<Vec2> for (f32, f32) {
    fn from(v: Vec2) -> (f32, f32) {
        (v.x, v.y)
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}

impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}

impl Neg for Vec2 {
    type Output = Vec2;
    fn neg(self) -> Vec2 {
        Vec2::new(-self.x, -self.y)
    }
}

impl Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, k: f32) -> Vec2 {
        Vec2::new(self.x * k, self.y * k)
    }
}

impl Mul<Vec2> for f32 {
    type Output = Vec2;
    fn mul(self, v: Vec2) -> Vec2 {
        v * self
    }
}

impl Div<f32> for Vec2 {
    type Output = Vec2;
    fn div(self, k: f32) -> Vec2 {
        Vec2::new(self.x / k, self.y / k)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, o: Vec2) {
        *self = *self + o;
    }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, o: Vec2) {
        *self = *self - o;
    }
}

/// How two overlapping shapes meet. See the [module docs](self).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Unit vector from the first shape toward the second.
    pub normal: Vec2,
    /// How far the shapes overlap along `normal` (0 when they only touch).
    pub depth: f32,
    /// Contact points; only the first `point_count` are meaningful (the rest are zero).
    pub points: [Vec2; 2],
    /// 1 or 2.
    pub point_count: u8,
}

impl Contact {
    /// The meaningful contact points.
    pub fn points(&self) -> &[Vec2] {
        &self.points[..self.point_count as usize]
    }

    /// The same contact seen from the other shape: the normal turned around.
    pub fn flipped(&self) -> Contact {
        Contact { normal: -self.normal, ..*self }
    }
}

/// Whether `a` and `b` overlap and, if so, how (see the [module docs](self)). The normal points from `a` to `b`.
///
/// When two circles share a center (or the shapes overlap with no better direction to choose), the normal is
/// (0, 1): moving `a` by `-normal * depth` moves it up the screen.
pub fn collide(a: &Shape, b: &Shape) -> Option<Contact> {
    narrow::collide(&a.core(), &b.core())
}

/// Whether `a` and `b` overlap (touching counts). Same answer as `collide(a, b).is_some()`.
pub fn overlaps(a: &Shape, b: &Shape) -> bool {
    narrow::overlaps(&a.core(), &b.core())
}
