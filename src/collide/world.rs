//! Simple rigid bodies: [`World`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::grid::{GridError, ShapeId, SpatialGrid, ALL_LAYERS, DEFAULT_LAYER};
use super::shape::Shape;
use super::{collide, Contact, Vec2};

/// Names a body in a [`World`]; it is the body's shape id in the world's [grid](World::grid).
pub type BodyId = ShapeId;

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Never moves on its own and is never pushed (level geometry).
    Static,
    /// Moves by its velocity, pushes dynamic bodies, and is not pushed back (moving platforms, a character moved by
    /// your own code).
    Kinematic,
    /// Falls, bounces and is pushed.
    Dynamic,
}

/// What [`World::add`] makes. [`BodyDef::new`] gives the defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyDef {
    /// Static, kinematic or dynamic.
    pub kind: BodyKind,
    /// The body's shape, where it starts.
    pub shape: Shape,
    /// Starting velocity, in units per second. Default zero.
    pub velocity: Vec2,
    /// Mass of a dynamic body; 0 (the default) means `density` times the shape's area.
    pub mass: f32,
    /// Mass per square unit, used when `mass` is 0. Default 1.
    pub density: f32,
    /// Bounciness from 0 (none, the default) to 1 (keeps all its speed).
    pub restitution: f32,
    /// Friction, 0 for ice; default 0.5.
    pub friction: f32,
    /// How much of the world's gravity the body feels. Default 1.
    pub gravity_scale: f32,
    /// Layers the body is on (see [`SpatialGrid::set_layers`]). Default [`DEFAULT_LAYER`].
    pub layer: u32,
    /// Layers it collides with. Default [`ALL_LAYERS`].
    pub mask: u32,
    /// Overlaps are reported but nothing is pushed. Default false.
    pub sensor: bool,
    /// A number of your choosing, kept as the grid shape's user data. Default 0.
    pub user_data: u64,
}

impl BodyDef {
    /// A body of this kind and shape with the defaults above.
    pub fn new(kind: BodyKind, shape: Shape) -> BodyDef {
        BodyDef {
            kind,
            shape,
            velocity: Vec2::ZERO,
            mass: 0.0,
            density: 1.0,
            restitution: 0.0,
            friction: 0.5,
            gravity_scale: 1.0,
            layer: DEFAULT_LAYER,
            mask: ALL_LAYERS,
            sensor: false,
            user_data: 0,
        }
    }
}

/// Why a world could not be made or a body added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldError {
    /// From the grid: a bad cell size, a shape that is not finite, or no ids left.
    Grid(GridError),
    /// A dynamic body's mass (given, or density times area) is not a finite number above 0. A segment has no area,
    /// so a dynamic segment needs a mass.
    BadMass,
    /// A velocity is not finite, or a density, restitution, friction or gravity scale is negative or not finite.
    BadValue,
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorldError::Grid(e) => e.fmt(f),
            WorldError::BadMass => f.write_str("a dynamic body's mass must be a finite number above 0"),
            WorldError::BadValue => f.write_str("a body value is negative or not finite"),
        }
    }
}

impl std::error::Error for WorldError {}

impl From<GridError> for WorldError {
    fn from(e: GridError) -> WorldError {
        WorldError::Grid(e)
    }
}

/// Two bodies touching in the last fixed step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyContact {
    /// The smaller id.
    pub a: BodyId,
    /// The larger id.
    pub b: BodyId,
    /// How they meet; the normal points from `a` to `b`.
    pub contact: Contact,
    /// One of them is a sensor, so nothing was pushed.
    pub sensor: bool,
    /// The impulse pushing them apart along the normal in that step (0 for sensors).
    pub normal_impulse: f32,
    /// The friction impulse along the normal turned a quarter turn clockwise (0 for sensors).
    pub tangent_impulse: f32,
}

/// Two bodies starting or stopping touching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactEvent {
    /// The smaller id.
    pub a: BodyId,
    /// The larger id.
    pub b: BodyId,
    /// True when they started touching, false when they stopped.
    pub begin: bool,
}

#[derive(Clone, Debug)]
struct Body {
    kind: BodyKind,
    velocity: Vec2,
    force: Vec2,
    mass: f32,
    inv_mass: f32,
    restitution: f32,
    friction: f32,
    gravity_scale: f32,
    sensor: bool,
}

/// How far two bodies may overlap before the position fix pushes them apart.
const SLOP: f32 = 0.05;
/// The share of the overlap past the slop the position fix removes per pass.
const PERCENT: f32 = 0.2;
/// The most one position fix pass moves a pair.
const MAX_CORRECTION: f32 = 8.0;
/// Position fix passes per fixed step.
const POSITION_PASSES: u32 = 3;
/// A dynamic body moving further in one step than this fraction of its smaller side is swept against static bodies,
/// so it stops at the first one it would hit instead of sinking deep into it (or through a corner between two).
const SWEEP_FRACTION: f32 = 0.25;
/// A gap to a static body of no more than this part of the smaller side counts as touching when a move is swept: a round shape stops
/// a hair before what it hits, and coordinates are rounded.
const HAIR: f32 = 1e-3;
/// How many static bodies one swept move may hit (sliding along each) before it stops.
const SWEEP_PASSES: u32 = 3;

/// What a swept move meets first.
struct SweepHit {
    on: BodyId,
    /// The fraction of the move up to there.
    t: f32,
    /// Its surface's normal, facing the mover.
    normal: Vec2,
    /// The restitution of the two.
    restitution: f32,
    /// The mover's smaller side.
    size: f32,
}

/// The area of a shape (0 for a segment).
pub fn shape_area(shape: &Shape) -> f32 {
    match shape {
        Shape::Rect(r) => r.width() * r.height(),
        Shape::Circle(c) => std::f32::consts::PI * c.radius * c.radius,
        Shape::Polygon(p) => {
            let pts = p.points();
            let o = pts[0];
            let mut a2 = 0.0f32;
            for i in 1..pts.len() - 1 {
                a2 += (pts[i] - o).cross(pts[i + 1] - o);
            }
            (a2 * 0.5).abs()
        }
        Shape::Segment(_) => 0.0,
    }
}

fn ok_value(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

/// A world of static, kinematic and dynamic bodies with gravity, impulses, restitution and friction, stepped at a
/// fixed rate.
///
/// Bodies move but do not turn: there is no rotation, so a box stays upright however it lands (the usual choice for
/// platformer-style games). Each body is a shape in the world's [`SpatialGrid`], so the grid's queries, raycasts,
/// casts and slides see bodies too, and its [layers](SpatialGrid::set_layers) decide which bodies collide.
///
/// [`World::step`] adds the frame time to an accumulator and runs as many fixed steps (default 1/60 s) as fit, at
/// most [`World::max_substeps`]. Each fixed step:
///
/// 1. adds gravity and applied forces to dynamic bodies' velocities;
/// 2. finds the overlapping pairs (at least one dynamic body, or a sensor with at least one body that is not
///    static);
/// 3. solves contacts with sequential impulses ([`World::iterations`] passes, warm-started from the last step):
///    bodies stop pushing into each other, bounce by the larger restitution of the two (above
///    [`World::bounce_threshold`]), and rub with Coulomb friction using the square root of the product of the two
///    friction values;
/// 4. moves dynamic and kinematic bodies by their velocities; a dynamic body (not a sensor) moving more than a
///    quarter of its smaller side in the step is swept against static bodies it is not touching yet: at the first
///    it would hit it loses its speed into that body (or bounces, as a contact would) and slides along it for the
///    rest of the move (up to three hits), so it cannot pass through thin walls or be driven deep into the seam
///    between two; speed that is still left into one it touches, squeezed by a heavier body, is taken the same way;
/// 5. pushes overlapping pairs apart a little (a fraction of the depth past a small slop), without adding velocity.
///
/// Static bodies never move on their own. Kinematic bodies move by their velocity (or where you put them), push
/// dynamic bodies and are not pushed back. Sensors take part in no response; their overlaps are only reported.
/// There is no continuous collision: a body moving further than its own size in one step can pass through thin
/// things (cast bullets with [`SpatialGrid::cast`] instead).
///
/// The same calls give bit-identical results on the same machine (see the [collide module docs](super)).
///
/// A ball dropped on a floor bounces, then comes to rest:
///
/// ```
/// use brightkiln::collide::{BodyDef, BodyKind, Shape, Vec2, World};
///
/// let mut world = World::new(64.0).unwrap(); // gravity (0, 980): down the screen
/// world.add(&BodyDef::new(BodyKind::Static, Shape::rect(0.0, 400.0, 640.0, 40.0))).unwrap();
/// let mut def = BodyDef::new(BodyKind::Dynamic, Shape::circle(Vec2::new(300.0, 100.0), 15.0));
/// def.restitution = 0.5;
/// let ball = world.add(&def).unwrap();
/// let mut bounced = false;
/// for _ in 0..300 {
///     world.step(1.0 / 60.0); // five seconds of frames
///     bounced |= world.velocity(ball).unwrap().y < 0.0;
/// }
/// assert!(bounced);
/// assert!((world.position(ball).unwrap().y - 385.0).abs() < 0.5); // resting on the floor's top at y = 400
/// ```
///
/// # Characters
///
/// A character is best a kinematic body moved by a slide rather than a dynamic body shoved about by the solver.
/// Slide its shape through [`World::grid`] with a [`QueryFilter`](super::QueryFilter) that ignores the body itself
/// and masks out what it should push, then, for one fixed step, put the body back where it started with the velocity
/// of that move (so the solver sees it coming and pushes dynamic bodies out of its way) and afterwards exactly where
/// the slide said:
///
/// ```
/// use brightkiln::collide::{BodyDef, BodyKind, QueryFilter, Shape, SlideOptions, Vec2, World};
///
/// const LEVEL: u32 = 1;
/// const HERO: u32 = 2;
/// const CRATES: u32 = 4;
/// let mut world = World::new(64.0).unwrap();
/// let mut def = BodyDef::new(BodyKind::Static, Shape::rect(0.0, 400.0, 640.0, 40.0));
/// def.layer = LEVEL;
/// world.add(&def).unwrap();
/// let mut def = BodyDef::new(BodyKind::Kinematic, Shape::rect(100.0, 364.0, 24.0, 36.0));
/// def.layer = HERO;
/// let hero = world.add(&def).unwrap();
/// let mut def = BodyDef::new(BodyKind::Dynamic, Shape::rect(160.0, 370.0, 30.0, 30.0));
/// def.layer = CRATES;
/// let crate_id = world.add(&def).unwrap();
///
/// let step = world.fixed_step();
/// let filter = QueryFilter::new().ignoring(hero).with_mask(LEVEL); // the floor stops the hero, crates do not
/// for _ in 0..60 {
///     let shape = *world.shape(hero).unwrap();
///     let motion = Vec2::new(200.0 * step, 0.0);
///     let r = world.grid().move_and_slide_with(&shape, motion, &SlideOptions::default(), &filter);
///     let start = world.position(hero).unwrap();
///     world.set_velocity(hero, r.delta * (1.0 / step));
///     world.step_once();
///     world.set_position(hero, start + r.delta);
/// }
/// let (h, c) = (world.position(hero).unwrap(), world.position(crate_id).unwrap());
/// assert!(h.x > 300.0 && c.x > h.x + 20.0); // walked on, shoving the crate in front
/// ```
#[derive(Clone, Debug)]
pub struct World {
    grid: SpatialGrid,
    bodies: BTreeMap<BodyId, Body>,
    gravity: Vec2,
    fixed_step: f32,
    max_substeps: u32,
    iterations: u32,
    bounce_threshold: f32,
    accumulator: f32,
    contacts: Vec<BodyContact>,
    events: Vec<ContactEvent>,
    touching: BTreeSet<(BodyId, BodyId)>,
    warm: BTreeMap<(BodyId, BodyId), (f32, f32)>,
}

struct Constraint {
    /// Index into the contacts list.
    at: usize,
    a: usize,
    b: usize,
    n: Vec2,
    ia: f32,
    ib: f32,
    mass: f32,
    friction: f32,
    bias: f32,
    jn: f32,
    jt: f32,
}

impl World {
    /// An empty world whose grid has cells `cell_size` wide, with gravity (0, 980) (down the screen, in units per
    /// second squared), a fixed step of 1/60 s, at most 8 steps per [`step`](Self::step), 8 solver iterations and
    /// a bounce threshold of 20 units per second.
    pub fn new(cell_size: f32) -> Result<World, WorldError> {
        Ok(World {
            grid: SpatialGrid::new(cell_size)?,
            bodies: BTreeMap::new(),
            gravity: Vec2::new(0.0, 980.0),
            fixed_step: 1.0 / 60.0,
            max_substeps: 8,
            iterations: 8,
            bounce_threshold: 20.0,
            accumulator: 0.0,
            contacts: Vec::new(),
            events: Vec::new(),
            touching: BTreeSet::new(),
            warm: BTreeMap::new(),
        })
    }

    /// The grid holding the bodies' shapes, for queries, raycasts, casts and slides (body ids are shape ids).
    pub fn grid(&self) -> &SpatialGrid {
        &self.grid
    }

    /// The world's gravity, in units per second squared.
    pub fn gravity(&self) -> Vec2 {
        self.gravity
    }

    /// Sets the gravity; false (changing nothing) if it is not finite.
    pub fn set_gravity(&mut self, gravity: Vec2) -> bool {
        gravity.is_finite() && {
            self.gravity = gravity;
            true
        }
    }

    /// The length of one fixed step, in seconds.
    pub fn fixed_step(&self) -> f32 {
        self.fixed_step
    }

    /// Sets the fixed step; false unless it is a finite number above 0.
    pub fn set_fixed_step(&mut self, seconds: f32) -> bool {
        seconds.is_finite() && seconds > 0.0 && {
            self.fixed_step = seconds;
            true
        }
    }

    /// The most fixed steps one [`step`](Self::step) runs.
    pub fn max_substeps(&self) -> u32 {
        self.max_substeps
    }

    /// Sets the most fixed steps per [`step`](Self::step) (at least 1).
    pub fn set_max_substeps(&mut self, n: u32) {
        self.max_substeps = n.max(1);
    }

    /// Contact solver passes per fixed step.
    pub fn iterations(&self) -> u32 {
        self.iterations
    }

    /// Sets the solver passes (at least 1); more make stacks stiffer.
    pub fn set_iterations(&mut self, n: u32) {
        self.iterations = n.max(1);
    }

    /// The closing speed below which bodies do not bounce, so resting bodies stay at rest.
    pub fn bounce_threshold(&self) -> f32 {
        self.bounce_threshold
    }

    /// Sets the bounce threshold; false unless it is finite and not negative.
    pub fn set_bounce_threshold(&mut self, speed: f32) -> bool {
        ok_value(speed) && {
            self.bounce_threshold = speed;
            true
        }
    }

    /// How far into the next fixed step the time stepped so far reaches, from 0 to 1: for drawing bodies between
    /// their last two positions.
    pub fn alpha(&self) -> f32 {
        (self.accumulator / self.fixed_step).clamp(0.0, 1.0)
    }

    /// How many bodies there are.
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// Whether there are no bodies.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Whether `id` is a body of this world.
    pub fn contains(&self, id: BodyId) -> bool {
        self.bodies.contains_key(&id)
    }

    /// Every body's id, in order.
    pub fn ids(&self) -> Vec<BodyId> {
        self.bodies.keys().copied().collect()
    }

    /// Adds a body and returns its id.
    pub fn add(&mut self, def: &BodyDef) -> Result<BodyId, WorldError> {
        let values = [def.density, def.restitution, def.friction, def.gravity_scale];
        if !def.velocity.is_finite() || !values.iter().all(|&v| ok_value(v)) || !ok_value(def.mass) {
            return Err(WorldError::BadValue);
        }
        let (mass, inv_mass) = if def.kind == BodyKind::Dynamic {
            let m = if def.mass > 0.0 { def.mass } else { def.density * shape_area(&def.shape) };
            let inv = 1.0 / m;
            if !(m > 0.0 && m.is_finite() && inv.is_finite()) {
                return Err(WorldError::BadMass);
            }
            (m, inv)
        } else {
            (0.0, 0.0)
        };
        let id = self.grid.insert(def.shape, def.user_data)?;
        self.grid.set_layers(id, def.layer, def.mask);
        let velocity = if def.kind == BodyKind::Static { Vec2::ZERO } else { def.velocity };
        self.bodies.insert(
            id,
            Body {
                kind: def.kind,
                velocity,
                force: Vec2::ZERO,
                mass,
                inv_mass,
                restitution: def.restitution,
                friction: def.friction,
                gravity_scale: def.gravity_scale,
                sensor: def.sensor,
            },
        );
        Ok(id)
    }

    /// Takes a body out and returns its shape. No end event is reported for what it was touching.
    pub fn remove(&mut self, id: BodyId) -> Option<Shape> {
        self.bodies.remove(&id)?;
        self.touching.retain(|&(a, b)| a != id && b != id);
        self.warm.retain(|&(a, b), _| a != id && b != id);
        self.contacts.retain(|c| c.a != id && c.b != id);
        self.grid.remove(id)
    }

    /// Removes every body. Ids are still not reused.
    pub fn clear(&mut self) {
        self.bodies.clear();
        self.grid.clear();
        self.touching.clear();
        self.warm.clear();
        self.contacts.clear();
        self.events.clear();
    }

    /// A body's kind.
    pub fn kind(&self, id: BodyId) -> Option<BodyKind> {
        self.bodies.get(&id).map(|b| b.kind)
    }

    /// A body's shape where it is now.
    pub fn shape(&self, id: BodyId) -> Option<&Shape> {
        self.grid.get(id)
    }

    /// A body's position: its shape's [center](Shape::center).
    pub fn position(&self, id: BodyId) -> Option<Vec2> {
        self.grid.get(id).map(Shape::center)
    }

    /// Moves a body so its center is at `p` (a teleport: the velocity is kept). False if there is no such body or
    /// `p` is not finite.
    pub fn set_position(&mut self, id: BodyId, p: Vec2) -> bool {
        match self.position(id) {
            Some(c) if p.is_finite() => self.grid.translate(id, p - c),
            _ => false,
        }
    }

    /// Gives a body a new shape (to turn or resize it); its mass is kept. False if there is no such body or the
    /// shape is not finite.
    pub fn set_shape(&mut self, id: BodyId, shape: Shape) -> bool {
        self.bodies.contains_key(&id) && self.grid.set_shape(id, shape)
    }

    /// A body's velocity in units per second.
    pub fn velocity(&self, id: BodyId) -> Option<Vec2> {
        self.bodies.get(&id).map(|b| b.velocity)
    }

    /// Sets a kinematic or dynamic body's velocity. False if there is no such body, it is static, or `v` is not
    /// finite.
    pub fn set_velocity(&mut self, id: BodyId, v: Vec2) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if b.kind != BodyKind::Static && v.is_finite() => {
                b.velocity = v;
                true
            }
            _ => false,
        }
    }

    /// Changes a dynamic body's velocity by `impulse / mass` at once. False if there is no such body, it is not
    /// dynamic, or the impulse is not finite.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec2) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if b.kind == BodyKind::Dynamic && impulse.is_finite() => {
                b.velocity += impulse * b.inv_mass;
                true
            }
            _ => false,
        }
    }

    /// Adds a force to a dynamic body for the next [`step`](Self::step) that runs at least one fixed step (it acts
    /// through each of that call's fixed steps and is then cleared). False as for
    /// [`apply_impulse`](Self::apply_impulse).
    pub fn apply_force(&mut self, id: BodyId, force: Vec2) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if b.kind == BodyKind::Dynamic && force.is_finite() => {
                b.force += force;
                true
            }
            _ => false,
        }
    }

    /// A dynamic body's mass; 0 for static and kinematic bodies (which act as if infinitely heavy).
    pub fn mass(&self, id: BodyId) -> Option<f32> {
        self.bodies.get(&id).map(|b| b.mass)
    }

    /// Sets a dynamic body's mass. False if there is no such body, it is not dynamic, or the mass is not a finite
    /// number above 0.
    pub fn set_mass(&mut self, id: BodyId, mass: f32) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if b.kind == BodyKind::Dynamic && mass > 0.0 && (1.0 / mass).is_finite() && mass.is_finite() => {
                b.mass = mass;
                b.inv_mass = 1.0 / mass;
                true
            }
            _ => false,
        }
    }

    /// A body's `(restitution, friction)`.
    pub fn material(&self, id: BodyId) -> Option<(f32, f32)> {
        self.bodies.get(&id).map(|b| (b.restitution, b.friction))
    }

    /// Sets a body's restitution and friction. False if there is no such body or either is negative or not finite.
    pub fn set_material(&mut self, id: BodyId, restitution: f32, friction: f32) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if ok_value(restitution) && ok_value(friction) => {
                b.restitution = restitution;
                b.friction = friction;
                true
            }
            _ => false,
        }
    }

    /// How strongly gravity pulls a body.
    pub fn gravity_scale(&self, id: BodyId) -> Option<f32> {
        self.bodies.get(&id).map(|b| b.gravity_scale)
    }

    /// Sets how much gravity a body feels. False if there is no such body or the scale is negative or not finite.
    pub fn set_gravity_scale(&mut self, id: BodyId, scale: f32) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) if ok_value(scale) => {
                b.gravity_scale = scale;
                true
            }
            _ => false,
        }
    }

    /// Is the body a sensor?
    pub fn is_sensor(&self, id: BodyId) -> Option<bool> {
        self.bodies.get(&id).map(|b| b.sensor)
    }

    /// Makes a body a sensor or a solid body; false if there is no such body.
    pub fn set_sensor(&mut self, id: BodyId, sensor: bool) -> bool {
        match self.bodies.get_mut(&id) {
            Some(b) => {
                b.sensor = sensor;
                true
            }
            None => false,
        }
    }

    /// Puts a body on layers and sets what it collides with (see [`SpatialGrid::set_layers`]).
    pub fn set_layers(&mut self, id: BodyId, layer: u32, mask: u32) -> bool {
        self.bodies.contains_key(&id) && self.grid.set_layers(id, layer, mask)
    }

    /// A body's `(layer, mask)`.
    pub fn layers(&self, id: BodyId) -> Option<(u32, u32)> {
        self.grid.layers(id)
    }

    /// The number the program stored with a body.
    pub fn user_data(&self, id: BodyId) -> Option<u64> {
        self.grid.user_data(id)
    }

    /// Stores a number with a body; false if there is no such body.
    pub fn set_user_data(&mut self, id: BodyId, user_data: u64) -> bool {
        self.grid.set_user_data(id, user_data)
    }

    /// What was touching in the last fixed step, sorted by `(a, b)`.
    pub fn contacts(&self) -> &[BodyContact] {
        &self.contacts
    }

    /// Pairs that started or stopped touching during the last [`step`](Self::step) (or
    /// [`step_once`](Self::step_once)), in the order they happened, each fixed step's sorted by `(a, b)`.
    pub fn events(&self) -> &[ContactEvent] {
        &self.events
    }

    /// Advances the world by `dt` seconds of frame time: as many fixed steps as the time saved up allows, at most
    /// [`max_substeps`](Self::max_substeps) (time left over beyond that is dropped, so a long stall doesn't make the
    /// next frames slower still). Returns how many fixed steps ran. A negative or non-finite `dt` adds nothing.
    pub fn step(&mut self, dt: f32) -> u32 {
        self.events.clear();
        if dt.is_finite() && dt > 0.0 {
            self.accumulator += dt;
        }
        let mut n = 0;
        while self.accumulator >= self.fixed_step && n < self.max_substeps {
            self.substep();
            self.accumulator -= self.fixed_step;
            n += 1;
        }
        if self.accumulator >= self.fixed_step {
            self.accumulator %= self.fixed_step;
        }
        if n > 0 {
            self.clear_forces();
        }
        n
    }

    /// Runs exactly one fixed step, leaving the saved-up time alone.
    pub fn step_once(&mut self) {
        self.events.clear();
        self.substep();
        self.clear_forces();
    }

    fn clear_forces(&mut self) {
        for b in self.bodies.values_mut() {
            b.force = Vec2::ZERO;
        }
    }

    /// For a dynamic body about to move by `motion`: if the move is long for its size and it would hit a static
    /// body that is not among `rests_on`, or go deep into one it touches, the first such hit. Ties go to the lower id.
    fn sweep(&self, id: BodyId, motion: Vec2, rests_on: &[BodyId]) -> Option<SweepHit> {
        let shape = self.grid.get(id)?;
        let bb = shape.aabb();
        let size = bb.width().min(bb.height());
        let len = motion.length();
        if len.is_nan() || len <= SWEEP_FRACTION * size {
            return None;
        }
        let mover = &self.bodies[&id];
        let mut near = self.grid.query_aabb(&bb.union(&shape.translated(motion).aabb()));
        near.sort();
        let mut best: Option<SweepHit> = None;
        for other in near {
            let Some(o) = self.bodies.get(&other) else { continue };
            if other == id
                || o.kind != BodyKind::Static
                || o.sensor
                || !self.grid.layers_match(id, other)
                || rests_on.contains(&other)
            {
                continue;
            }
            let Some(os) = self.grid.get(other) else { continue };
            // The lower id first, as the contact solver has it; the normal is to face the mover.
            let touching =
                if id < other { collide(shape, os).map(|c| -c.normal) } else { collide(os, shape).map(|c| c.normal) };
            let (t, normal, restitution) = if let Some(normal) = touching {
                // Already touching: the contact solver has dealt with it, but its passes may not have been enough for a light body
                // between this one and a heavy one. What would still drive it deep into this one is stopped here.
                if -motion.dot(normal) > SWEEP_FRACTION * size {
                    (0.0, normal, 0.0)
                } else {
                    continue;
                }
            } else {
                let Some(hit) = shape.cast(motion, os) else { continue };
                if hit.start_overlap || hit.t.is_nan() || hit.t < 0.0 {
                    continue;
                }
                (hit.t, hit.normal, mover.restitution.max(o.restitution))
            };
            match best {
                Some(SweepHit { t: first, .. }) if first <= t => {}
                _ => best = Some(SweepHit { on: other, t, normal, restitution, size }),
            }
        }
        best
    }

    /// Moves a dynamic body out of another by `motion`, but not on into a static body that it is a quarter of its smaller side deep
    /// in, or would then be: from there it could come out on the wrong side, or stay in the seam between two.
    fn push(&mut self, id: BodyId, motion: Vec2) {
        let Some(shape) = self.grid.get(id) else { return };
        let bb = shape.aabb();
        let deepest = SWEEP_FRACTION * bb.width().min(bb.height());
        // The passes of one step together cannot do that with less.
        if motion.length() * POSITION_PASSES as f32 <= deepest {
            self.grid.translate(id, motion);
            return;
        }
        let motion = motion * self.sweep(id, motion, &[]).map_or(1.0, |hit| hit.t);
        let moved = shape.translated(motion);
        let mut near = self.grid.query_aabb(&moved.aabb());
        near.sort();
        let mut back = Vec2::ZERO;
        for other in near {
            let Some(o) = self.bodies.get(&other) else { continue };
            if other == id || o.kind != BodyKind::Static || o.sensor || !self.grid.layers_match(id, other) {
                continue;
            }
            let Some(c) = self.grid.get(other).and_then(|os| collide(&moved, os)) else { continue };
            let into = (motion + back).dot(c.normal);
            if c.depth > deepest && into > 0.0 {
                back -= c.normal * (c.depth - deepest).min(into);
            }
        }
        self.grid.translate(id, motion + back);
    }

    fn substep(&mut self) {
        let h = self.fixed_step;
        let ids: Vec<BodyId> = self.bodies.keys().copied().collect();
        let slot = |id: BodyId| ids.binary_search(&id).expect("every grid shape is a body");

        // 1. Gravity and forces. A bounce is judged on the velocities from before them: judged after, this step's
        // gravity would be bounced back too and a resting bouncy body would never settle.
        let before: Vec<Vec2> = self.bodies.values().map(|b| b.velocity).collect();
        for b in self.bodies.values_mut() {
            if b.kind == BodyKind::Dynamic {
                b.velocity += (self.gravity * b.gravity_scale + b.force * b.inv_mass) * h;
            }
        }

        // 2. Contacts.
        self.contacts.clear();
        let mut now = BTreeSet::new();
        let mut constraints = Vec::new();
        let mut vel: Vec<Vec2> = self.bodies.values().map(|b| b.velocity).collect();
        for (a, b) in self.grid.candidate_pairs() {
            let (ba, bb) = (&self.bodies[&a], &self.bodies[&b]);
            let dynamic = ba.kind == BodyKind::Dynamic || bb.kind == BodyKind::Dynamic;
            let sensor = ba.sensor || bb.sensor;
            let both_static = ba.kind == BodyKind::Static && bb.kind == BodyKind::Static;
            if both_static || !(dynamic || sensor) {
                continue;
            }
            let (Some(sa), Some(sb)) = (self.grid.get(a), self.grid.get(b)) else { continue };
            let Some(c) = collide(sa, sb) else { continue };
            now.insert((a, b));
            if !sensor {
                let (ia, ib) = (ba.inv_mass, bb.inv_mass);
                let (sa, sb) = (slot(a), slot(b));
                let n = c.normal;
                let vn = (before[sb] - before[sa]).dot(n);
                let e = ba.restitution.max(bb.restitution);
                let bias = if -vn > self.bounce_threshold { -e * vn } else { 0.0 };
                constraints.push(Constraint {
                    at: self.contacts.len(),
                    a: sa,
                    b: sb,
                    n,
                    ia,
                    ib,
                    mass: if ia + ib > 0.0 { 1.0 / (ia + ib) } else { 0.0 },
                    friction: (ba.friction * bb.friction).sqrt(),
                    bias,
                    jn: 0.0,
                    jt: 0.0,
                });
            }
            self.contacts.push(BodyContact { a, b, contact: c, sensor, normal_impulse: 0.0, tangent_impulse: 0.0 });
        }

        // Events: what started and stopped touching, in pair order.
        let mut changes: Vec<ContactEvent> = now
            .difference(&self.touching)
            .map(|&(a, b)| ContactEvent { a, b, begin: true })
            .chain(self.touching.difference(&now).map(|&(a, b)| ContactEvent { a, b, begin: false }))
            .collect();
        changes.sort_by_key(|e| (e.a, e.b));
        self.events.extend(changes);
        self.touching = now;

        // 3. Velocities: warm start, then sequential impulses.
        for c in &mut constraints {
            let key = (self.contacts[c.at].a, self.contacts[c.at].b);
            if let Some(&(jn, jt)) = self.warm.get(&key) {
                c.jn = jn;
                c.jt = jt;
                let p = c.n * jn + c.n.perp() * jt;
                vel[c.a] -= p * c.ia;
                vel[c.b] += p * c.ib;
            }
        }
        for _ in 0..self.iterations {
            for c in &mut constraints {
                let t = c.n.perp();
                // Friction first, limited by the normal impulse so far.
                let vt = (vel[c.b] - vel[c.a]).dot(t);
                let max_f = c.friction * c.jn;
                let jt = (c.jt - vt * c.mass).clamp(-max_f, max_f);
                let d = jt - c.jt;
                c.jt = jt;
                vel[c.a] -= t * (d * c.ia);
                vel[c.b] += t * (d * c.ib);
                // Then the push apart (and bounce).
                let vn = (vel[c.b] - vel[c.a]).dot(c.n);
                let jn = (c.jn - (vn - c.bias) * c.mass).max(0.0);
                let d = jn - c.jn;
                c.jn = jn;
                vel[c.a] -= c.n * (d * c.ia);
                vel[c.b] += c.n * (d * c.ib);
            }
        }
        self.warm.clear();
        for c in &constraints {
            let bc = &mut self.contacts[c.at];
            bc.normal_impulse = c.jn;
            bc.tangent_impulse = c.jt;
            self.warm.insert((bc.a, bc.b), (c.jn, c.jt));
        }
        for (b, v) in self.bodies.values_mut().zip(&vel) {
            if b.kind == BodyKind::Dynamic && v.is_finite() {
                b.velocity = *v;
            }
        }

        // 4. Positions. A fast dynamic body is swept against static bodies it is not touching yet: at a hit it
        // loses its speed into that body (bouncing as a contact would) and slides along it for the rest of the move.
        for &id in &ids {
            let b = &self.bodies[&id];
            if b.kind == BodyKind::Static || b.velocity == Vec2::ZERO {
                continue;
            }
            let mut rest = b.velocity * h;
            if b.kind != BodyKind::Dynamic || b.sensor {
                self.grid.translate(id, rest);
                continue;
            }
            // Up to SWEEP_PASSES hits; after each the rest of the move slides along the surface hit.
            let (mut hits, mut rests_on) = (0, Vec::new());
            while hits < SWEEP_PASSES {
                let Some(SweepHit { on, t, normal: n, restitution: e, size }) = self.sweep(id, rest, &rests_on) else {
                    self.grid.translate(id, rest);
                    break;
                };
                let into = -rest.dot(n);
                if into <= SWEEP_FRACTION * size && into * t <= HAIR * size {
                    // All but touching it from the start: the move goes on along it, and into it by no more than a resting body may be, so that
                    // the contact solver has it from the next step on. Stopped here at each step, a round body would glide without
                    // friction, or stay where it is for all its speed.
                    rest += n * (into - SLOP).max(0.0);
                    rests_on.push(on);
                    continue;
                }
                hits += 1;
                rests_on.clear();
                self.grid.translate(id, rest * t);
                let b = self.bodies.get_mut(&id).expect("listed body");
                let vn = b.velocity.dot(n);
                if vn < 0.0 {
                    let e = if -vn > self.bounce_threshold { e } else { 0.0 };
                    b.velocity -= n * ((1.0 + e) * vn);
                }
                let left = rest * (1.0 - t);
                let into = left.dot(n);
                rest = if into < 0.0 { left - n * into } else { left };
            }
        }

        // 5. Push apart what still overlaps.
        for _ in 0..POSITION_PASSES {
            let mut moved = false;
            for c in &constraints {
                let (a, b) = (ids[c.a], ids[c.b]);
                if c.ia + c.ib <= 0.0 {
                    continue;
                }
                let (Some(sa), Some(sb)) = (self.grid.get(a), self.grid.get(b)) else { continue };
                let Some(k) = collide(sa, sb) else { continue };
                let fix = (PERCENT * (k.depth - SLOP)).min(MAX_CORRECTION);
                if fix.is_nan() || fix <= 0.0 {
                    continue;
                }
                let share = fix / (c.ia + c.ib);
                if c.ia > 0.0 {
                    self.push(a, -k.normal * (share * c.ia));
                }
                if c.ib > 0.0 {
                    self.push(b, k.normal * (share * c.ib));
                }
                moved = true;
            }
            if !moved {
                break;
            }
        }
    }
}
