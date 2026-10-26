//! Move-and-slide for characters: sweep a shape through a [`SpatialGrid`], stop at what it meets, and slide along it.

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
    /// How far the shape stops short of what it hits, so the next move starts clear. Default 0.01.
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
            let Some((id, h)) = self.cast_dyn(&cur, remaining, filter) else {
                delta += remaining;
                break;
            };
            let dir = remaining / dist;
            let travel = (h.t * dist - skin).max(0.0);
            let step = dir * travel;
            cur = cur.translated(step);
            delta += step;
            record(&mut out, SlideHit { id, normal: h.normal, point: h.point });
            // Slide: what is left of the motion, less the part going into the surface.
            let mut left = remaining - step;
            let into = left.dot(h.normal);
            if into < 0.0 {
                left -= h.normal * into;
            }
            // Wedged between two surfaces facing each other: stop.
            if out.hits.iter().any(|o| left.dot(o.normal) < -1e-6 * dist) {
                break;
            }
            remaining = left;
        }
        out.delta = delta;
        out.position = shape.center() + delta;
        out
    }
}
