//! Move-and-slide for characters: sweep a shape through a [`SpatialGrid`], stop at what it meets, and slide along it.

use super::cast::CastHit;
use super::grid::{ShapeId, SpatialGrid};
use super::shape::Shape;
use super::Vec2;

/// Settings for [`SpatialGrid::move_and_slide`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideOptions {
    /// Which way is up, for telling floors from walls and ceilings. Default (0, -1), up the screen. A zero or
    /// non-finite vector counts as the default.
    pub up: Vec2,
    /// The most sweeps in one move: each hit uses one, sliding along what was hit. Default 4; at least 1.
    pub max_iterations: u32,
    /// How far along its motion the shape stops short of what it hits (at a shallow angle, at least half as far above it), so the next move starts clear.
    /// Default 0.01.
    pub skin: f32,
    /// The steepest slope, in degrees from flat, that counts as floor (anything flatter facing down counts as
    /// ceiling the same way). Default 45.
    pub floor_max_angle: f32,
}

impl Default for SlideOptions {
    fn default() -> SlideOptions {
        SlideOptions { up: Vec2::new(0.0, -1.0), max_iterations: 4, skin: 0.01, floor_max_angle: 45.0 }
    }
}

/// Motion that goes into a surface by no more than this part of its length goes along it.
const ALONG: f32 = 1e-6;
/// What is left of a motion after a slide goes into another surface if it does so by more than this part of its length.
const WEDGED: f32 = 1e-4;

/// One thing a slide ran into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideHit {
    /// What was hit.
    pub id: ShapeId,
    /// Unit surface normal there, facing the moving shape.
    pub normal: Vec2,
    /// The contact point.
    pub point: Vec2,
}

/// What [`SpatialGrid::move_and_slide`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideResult {
    /// The moved shape's [`center`](Shape::center): where it started plus `delta`.
    pub position: Vec2,
    /// How far the shape moved in all.
    pub delta: Vec2,
    /// What it ran into, in order (a shape it started inside comes first).
    pub hits: Vec<SlideHit>,
    /// It hit something flat enough to stand on.
    pub on_floor: bool,
    /// It hit something too steep for floor or ceiling.
    pub on_wall: bool,
    /// It hit something above it.
    pub on_ceiling: bool,
    /// The normal of the floor hit that faces most nearly up.
    pub floor_normal: Option<Vec2>,
}

impl SlideResult {
    /// `velocity` with the parts pushing into what was hit taken out: keeps a falling speed from building up while
    /// standing, and stops a jump at a ceiling.
    pub fn clip(&self, velocity: Vec2) -> Vec2 {
        let mut v = velocity;
        for h in &self.hits {
            let into = v.dot(h.normal);
            if into < 0.0 {
                v -= h.normal * into;
            }
        }
        v
    }
}

impl SpatialGrid {
    /// Moves `shape` (a character, say) by `motion` through the grid: it stops `skin` short of what it meets and
    /// slides along it for the rest of the motion, up to `options.max_iterations` times. A shape that starts
    /// overlapping something is first pushed out of it. `filter` returns false for shapes to pass through (the
    /// character's own shape, if it is in the grid). The grid is not changed: set the shape's new place yourself.
    ///
    /// A hit counts as floor when its normal is within `floor_max_angle` of `up`, as ceiling when within that of
    /// `-up`, and as wall otherwise.
    pub fn move_and_slide(
        &self,
        shape: &Shape,
        motion: Vec2,
        options: &SlideOptions,
        mut filter: impl FnMut(ShapeId) -> bool,
    ) -> SlideResult {
        self.slide_dyn(shape, motion, options, &mut filter)
    }

    /// As [`move_and_slide`](Self::move_and_slide), looking only at shapes `filter`
    /// [accepts](Self::accepts).
    pub fn move_and_slide_with(
        &self,
        shape: &Shape,
        motion: Vec2,
        options: &SlideOptions,
        filter: &super::QueryFilter,
    ) -> SlideResult {
        self.slide_dyn(shape, motion, options, &mut |id| self.accepts(filter, id))
    }

    fn slide_dyn(
        &self,
        shape: &Shape,
        motion: Vec2,
        options: &SlideOptions,
        filter: &mut dyn FnMut(ShapeId) -> bool,
    ) -> SlideResult {
        let up = options.up.normalized().unwrap_or(Vec2::new(0.0, -1.0));
        let iterations = options.max_iterations.max(1);
        let skin = if options.skin.is_finite() { options.skin.max(0.0) } else { 0.0 };
        let angle = options.floor_max_angle;
        let angle = if angle.is_finite() { angle.clamp(0.0, 90.0) } else { 45.0 };
        // A hair of slack so a slope at exactly the limit counts.
        let floor_cos = crate::sprite::sin_cos_deg(f64::from(angle)).1 as f32 - 1e-6;

        let mut out = SlideResult {
            position: shape.center(),
            delta: Vec2::ZERO,
            hits: Vec::new(),
            on_floor: false,
            on_wall: false,
            on_ceiling: false,
            floor_normal: None,
        };
        let record = |out: &mut SlideResult, h: SlideHit| {
            let along = h.normal.dot(up);
            if along >= floor_cos {
                out.on_floor = true;
                if out.floor_normal.is_none_or(|f| along > f.dot(up)) {
                    out.floor_normal = Some(h.normal);
                }
            } else if along <= -floor_cos {
                out.on_ceiling = true;
            } else {
                out.on_wall = true;
            }
            out.hits.push(h);
        };

        let mut cur = *shape;
        let mut delta = Vec2::ZERO;
        // Push out of anything the shape starts in, deepest first.
        for _ in 0..iterations {
            let contacts = self.contact_dyn(&cur, filter);
            let Some((id, c)) = contacts.into_iter().reduce(|a, b| if b.1.depth > a.1.depth { b } else { a }) else {
                break;
            };
            let push = -c.normal * (c.depth + skin);
            cur = cur.translated(push);
            delta += push;
            record(&mut out, SlideHit { id, normal: -c.normal, point: c.points()[0] });
        }

        let mut remaining = if motion.is_finite() { motion } else { Vec2::ZERO };
        for _ in 0..iterations {
            let dist = remaining.length();
            if dist <= 0.0 || !dist.is_finite() {
                break;
            }
            // Motion along a surface does not hit it, though a shape a hair above it seems to, through rounding: shapes are convex, so
            // it can go no further in than this either way.
            let hits = |h: &CastHit| remaining.dot(h.normal) < -ALONG * dist;
            let Some((id, h)) = self.cast_counting(&cur, remaining, filter, &hits) else {
                delta += remaining;
                break;
            };
            let dir = remaining / dist;
            let travel = (h.t * dist - skin).max(0.0);
            let step = dir * travel;
            cur = cur.translated(step);
            delta += step;
            record(&mut out, SlideHit { id, normal: h.normal, point: h.point });
            // Met at a shallow angle, `skin` along the motion is next to nothing above the surface: rounding would then have the shape
            // in it, and stop it at the next tile of a floor.
            let above = (h.t * dist - travel) * -dir.dot(h.normal);
            if above < 0.5 * skin {
                let out_of = h.normal * (0.5 * skin - above);
                if self.cast_dyn(&cur, out_of * 2.0, filter).is_none() {
                    cur = cur.translated(out_of);
                    delta += out_of;
                }
            }
            // Slide: what is left of the motion, less the part going into the surface.
            let mut left = remaining - step;
            let into = left.dot(h.normal);
            if into < 0.0 {
                left -= h.normal * into;
            }
            // Wedged between two surfaces facing each other: stop. (Not between two places on one shape, or two tiles of one floor, whose
            // normals differ by rounding.)
            if out.hits.iter().any(|o| o.id != id && left.dot(o.normal) < -WEDGED * dist) {
                break;
            }
            remaining = left;
        }
        out.delta = delta;
        out.position = shape.center() + delta;
        out
    }
}
