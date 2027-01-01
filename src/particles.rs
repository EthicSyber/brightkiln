//! Particle effects: emitters that spawn many small, short-lived particles (sparks, smoke, dust, rain, debris).
//!
//! An [`Emitter`] has an [`EmitterConfig`] (where particles appear, how many per second, how fast and which way they
//! go, how long they live, and how their size, colour and rotation change), a position and an angle, and its own
//! seeded [`Rng`]. Call [`Emitter::update`] once per step; [`Emitter::particles`] are then ready to draw, oldest
//! first. A [`ParticleSet`] owns many emitters by id and can fire one-shot effects that remove themselves when done.
//!
//! Positions are world coordinates with y down; angles are degrees, clockwise on screen (0 points right, 90 down).
//! Everything is `f32` math with only `+ - * /`, `floor` and `sqrt` and seeded randomness, so the same inputs give
//! bit-identical particles on the same machine.
//!
//! Particles can collide with the shapes of a [`SpatialGrid`] (so with a [`TileCollider`](crate::tiles::TileCollider)
//! synced into one, or a [`World`](crate::collide::World) through [`World::grid`](crate::collide::World::grid)):
//! set [`EmitterConfig::collision`] and call [`Emitter::update_colliding`] or [`ParticleSet::update_colliding`]
//! instead of `update`. See [`Collision`] for how a particle's move is swept so fast ones never pass through thin
//! walls.
//!
//! Configs save to and load from a small text format, one setting per line, so effects can live in files as
//! presets ([`EmitterConfig::to_text`], [`EmitterConfig::from_text`], [`EmitterConfig::save`], [`EmitterConfig::load`]).
//!
//! ```
//! use brightkiln::collide::Vec2;
//! use brightkiln::particles::{Emitter, EmitterConfig};
//!
//! // 100 particles a second shooting up in a 30-degree cone, pulled down by gravity, living 1 second.
//! let mut cfg = EmitterConfig::default();
//! cfg.rate = 100.0;
//! cfg.direction = 270.0;
//! cfg.spread = 30.0;
//! cfg.speed = (80.0, 120.0);
//! cfg.gravity = Vec2::new(0.0, 200.0);
//! let mut fountain = Emitter::new(cfg, 1).unwrap();
//! fountain.set_position(Vec2::new(160.0, 200.0)).unwrap();
//! fountain.start();
//! for _ in 0..30 {
//!     fountain.update(1.0 / 60.0);
//! }
//! assert_eq!(fountain.count(), 50); // half a second at 100 a second
//! assert!(fountain.particles().iter().all(|p| p.pos.y <= 200.0)); // none below the emitter yet
//! ```

use crate::collide::{collide, QueryFilter, RayHit, Shape, ShapeId, SpatialGrid, Vec2, ALL_LAYERS};
use crate::rng::Rng;
use crate::sprite::sin_cos_deg;
use crate::Color;
use std::collections::BTreeMap;
use std::fmt;

pub use crate::particle_draw::{ParticleShape, ParticleSprite, ParticleStyle};
pub use crate::particle_text::PresetError;
pub use crate::sprite::BlendMode;

/// The most particles one emitter may hold (`max_particles`).
pub const BK_MAX_PARTICLES: u32 = 262_144;
/// The most colour stops in [`EmitterConfig::colors`].
pub const BK_MAX_COLOR_STOPS: usize = 4;
/// Speeds, sizes, rates, gravity, drag, spin and shape sizes must be no bigger than this (a million).
pub const BK_MAX_PARTICLE_VALUE: f32 = 1_000_000.0;
/// The longest a particle may live, and the longest emission `duration`: an hour, in seconds.
pub const BK_MAX_PARTICLE_LIFE: f32 = 3600.0;

/// Why a particle setting was refused. Nothing is changed.
///
/// ```
/// use brightkiln::particles::{Emitter, EmitterConfig, ParticleError};
/// let mut cfg = EmitterConfig::default();
/// cfg.life = (2.0, 1.0); // min above max
/// assert_eq!(Emitter::new(cfg, 0).err(), Some(ParticleError::BadValue));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParticleError {
    /// A value is not finite, out of its range, or a (min, max) pair has min above max.
    BadValue,
    /// A [`ParticleSet`] has used up its ids (more than four billion emitters added).
    Full,
}

impl fmt::Display for ParticleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParticleError::BadValue => {
                f.write_str("a particle value is not finite, out of range, or has min above max")
            }
            ParticleError::Full => f.write_str("the particle set has used up its emitter ids"),
        }
    }
}

impl std::error::Error for ParticleError {}

/// Where new particles appear, around the emitter's position and turned by its angle.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::particles::{Emitter, EmitterConfig, SpawnShape};
///
/// let mut cfg = EmitterConfig::default();
/// cfg.shape = SpawnShape::Ring { r: 10.0 };
/// cfg.burst = 8;
/// cfg.speed = (0.0, 0.0);
/// let mut e = Emitter::new(cfg, 3).unwrap();
/// e.set_position(Vec2::new(50.0, 50.0)).unwrap();
/// e.start();
/// for p in e.particles() {
///     let (dx, dy) = (p.pos.x - 50.0, p.pos.y - 50.0);
///     assert!(((dx * dx + dy * dy).sqrt() - 10.0).abs() < 1e-3); // all on the ring
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpawnShape {
    /// At the emitter's position.
    Point,
    /// Anywhere in a `w` by `h` rectangle centred on the emitter.
    Rect {
        /// Width.
        w: f32,
        /// Height.
        h: f32,
    },
    /// Anywhere in a disc of radius `r` (evenly over its area).
    Circle {
        /// Radius.
        r: f32,
    },
    /// On the edge of a circle of radius `r`.
    Ring {
        /// Radius.
        r: f32,
    },
    /// On a line `len` long through the emitter, along its angle (horizontal at angle 0).
    Line {
        /// Length.
        len: f32,
    },
}

/// Whether live particles move when the emitter moves.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::particles::{Emitter, EmitterConfig, Space};
///
/// let mut cfg = EmitterConfig::default();
/// cfg.rate = 0.0;
/// cfg.burst = 1;
/// cfg.speed = (0.0, 0.0);
/// let mut trail = Emitter::new(cfg, 0).unwrap();
/// cfg.space = Space::Local;
/// let mut torch = Emitter::new(cfg, 0).unwrap();
/// for e in [&mut trail, &mut torch] {
///     e.start();
///     e.set_position(Vec2::new(30.0, 0.0)).unwrap();
/// }
/// assert_eq!(trail.particles()[0].pos, Vec2::ZERO); // left behind
/// assert_eq!(torch.particles()[0].pos, Vec2::new(30.0, 0.0)); // carried along
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Space {
    /// Particles stay where they are in the world when the emitter moves (a trail behind a rocket).
    #[default]
    World,
    /// Particles move along with the emitter (a torch flame carried by a player).
    Local,
}

/// What a particle does when it meets a shape of the grid passed to [`Emitter::update_colliding`] (plain
/// [`Emitter::update`] never collides).
///
/// Each step, a colliding particle's move from where it was to where it would end up is cast as a segment through the
/// grid ([`SpatialGrid::raycast_with`], with [`EmitterConfig::collision_mask`] as the mask), so however fast it goes it
/// cannot pass through a wall, and the first shape on the way (the smaller id on a tie) is the one it hits. The
/// particle is a point: its drawn size plays no part.
///
/// - `Die`: the particle is removed where it hit.
/// - `Bounce`: the particle's velocity is split along the surface normal; the part into the surface is reversed and
///   scaled by [`EmitterConfig::restitution`], the part along it is scaled by `1 - friction`. It is put back a hair
///   off the surface (1/64 unit plus about a millionth of its distance from the origin, so it starts the next cast
///   outside; where that would be at or in another shape, as in a corner, a little back the way it came), and goes on
///   for the rest of the step with its new velocity. A move that ends within a sixteenth of that hair of a surface is a
///   hit too. At most 4 hits are followed in one step; after the 4th the particle stays where it last hit until the
///   next step.
///
/// A particle whose cast starts inside a shape (born inside, or carried into one by a [`Space::Local`] emitter's move,
/// which is not swept) dies with `Die`, and with `Bounce` moves freely for that step, so it can get out. Hits are
/// counted in [`Emitter::hits`].
///
/// ```
/// use brightkiln::collide::{Shape, SpatialGrid, Vec2};
/// use brightkiln::particles::{Collision, Emitter, EmitterConfig};
///
/// let mut floor = SpatialGrid::new(32.0).unwrap();
/// floor.insert(Shape::rect(0.0, 100.0, 200.0, 10.0), 0).unwrap();
/// let mut cfg = EmitterConfig::default();
/// cfg.direction = 90.0; // straight down
/// cfg.speed = (6000.0, 6000.0); // 100 units a step at 60 steps a second: one step crosses the floor
/// cfg.collision = Collision::Bounce;
/// cfg.restitution = 0.5;
/// let mut e = Emitter::new(cfg, 1).unwrap();
/// e.set_position(Vec2::new(50.0, 50.0)).unwrap();
/// e.burst(1);
/// e.update_colliding(1.0 / 60.0, &floor);
/// let p = e.particles()[0];
/// assert!(p.pos.y < 100.0 && p.vel.y == -3000.0); // bounced off the top, at half the speed
/// assert_eq!(e.hits(), 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Collision {
    /// Particles pass through everything (the default).
    #[default]
    Off,
    /// Particles are removed when they hit a shape.
    Die,
    /// Particles bounce off shapes.
    Bounce,
}

/// How an emitter makes particles. Pairs are `(min, max)`: each particle draws its own value between them.
///
/// Every number must be finite. [`Emitter::new`] and [`Emitter::set_config`] check the limits given here and refuse
/// the config with [`ParticleError::BadValue`] otherwise.
///
/// ```
/// use brightkiln::particles::{EmitterConfig, SpawnShape};
/// use brightkiln::{collide::Vec2, Color};
///
/// let clear = Color::new(0, 0, 0, 0);
/// let smoke = EmitterConfig {
///     shape: SpawnShape::Circle { r: 6.0 },
///     rate: 30.0,
///     life: (1.0, 2.0),
///     speed: (10.0, 30.0),
///     spread: 40.0,
///     gravity: Vec2::new(0.0, -20.0), // drifts up
///     drag: 0.5,
///     size_start: (4.0, 6.0),
///     size_end: (12.0, 16.0),
///     colors: [Color::new(90, 90, 90, 200), Color::new(60, 60, 60, 0), clear, clear],
///     color_count: 2,
///     ..EmitterConfig::default()
/// };
/// assert!(smoke.validate().is_ok());
/// assert_eq!(smoke.color_at(0.5), Color::new(75, 75, 75, 100)); // halfway between the two stops
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitterConfig {
    /// Where particles appear. Sizes 0 to [`BK_MAX_PARTICLE_VALUE`].
    pub shape: SpawnShape,
    /// Particles per second while emitting, 0 to [`BK_MAX_PARTICLE_VALUE`]. Fractions carry over between updates,
    /// so 2.5 a second gives 5 every 2 seconds.
    pub rate: f32,
    /// Particles made at once by [`Emitter::start`], 0 to [`BK_MAX_PARTICLES`].
    pub burst: u32,
    /// Seconds of emission after `start`, then the emitter stops by itself; 0 emits until [`Emitter::stop`].
    /// 0 to [`BK_MAX_PARTICLE_LIFE`].
    pub duration: f32,
    /// The most live particles, 1 to [`BK_MAX_PARTICLES`]. New particles beyond it are dropped (and counted in
    /// [`Emitter::dropped`]).
    pub max_particles: u32,
    /// Seconds each particle lives, above 0 and up to [`BK_MAX_PARTICLE_LIFE`].
    pub life: (f32, f32),
    /// Starting speed in units per second, 0 to [`BK_MAX_PARTICLE_VALUE`].
    pub speed: (f32, f32),
    /// The middle of the direction particles leave in, degrees clockwise from right, added to the emitter's angle.
    /// Any finite value.
    pub direction: f32,
    /// How wide the cone of directions is, degrees, 0 to 360 (360 is every direction).
    pub spread: f32,
    /// Acceleration in units per second per second (`y` positive pulls down). Each part within
    /// ±[`BK_MAX_PARTICLE_VALUE`].
    pub gravity: Vec2,
    /// How fast particles slow down: each step multiplies speed by `1 - drag * dt` (never below 0). 0 to
    /// [`BK_MAX_PARTICLE_VALUE`].
    pub drag: f32,
    /// Size at birth, 0 to [`BK_MAX_PARTICLE_VALUE`]. What size means is up to drawing: the side of a square, the
    /// diameter of a disc, or the scale of a sprite in pixels across.
    pub size_start: (f32, f32),
    /// Size at the end of life; the size goes in a straight line from start to end.
    pub size_end: (f32, f32),
    /// Turning speed in degrees per second, clockwise; within ±[`BK_MAX_PARTICLE_VALUE`].
    pub spin: (f32, f32),
    /// Starting rotation in degrees; within ±[`BK_MAX_PARTICLE_VALUE`].
    pub rotation: (f32, f32),
    /// Colour stops spread evenly over a particle's life (the first at birth, the last at death), blended in a
    /// straight line between neighbours, alpha included. Only the first `color_count` are used.
    pub colors: [Color; BK_MAX_COLOR_STOPS],
    /// How many of `colors` are used, 1 to [`BK_MAX_COLOR_STOPS`]. 1 keeps one colour for the whole life.
    pub color_count: u8,
    /// Whether particles move with the emitter.
    pub space: Space,
    /// What particles do when they meet a shape in [`Emitter::update_colliding`]; [`Collision::Off`] by default.
    pub collision: Collision,
    /// With [`Collision::Bounce`], how much of the speed into a surface comes back out of it, 0 (none: the particle
    /// slides along) to 1 (all). 0.5 by default.
    pub restitution: f32,
    /// With [`Collision::Bounce`], how much of the speed along a surface each bounce takes away, 0 (none, the
    /// default) to 1 (all).
    pub friction: f32,
    /// Which grid layers particles collide with: a shape is hit only when its layer shares a bit with this mask (see
    /// [`QueryFilter`]). Every layer ([`ALL_LAYERS`]) by default; 0 collides with nothing.
    pub collision_mask: u32,
}

const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };

impl Default for EmitterConfig {
    /// 10 white 4-unit particles a second from a point, going up at 50 units a second for 1 second, at most 256.
    fn default() -> Self {
        EmitterConfig {
            shape: SpawnShape::Point,
            rate: 10.0,
            burst: 0,
            duration: 0.0,
            max_particles: 256,
            life: (1.0, 1.0),
            speed: (50.0, 50.0),
            direction: 270.0,
            spread: 0.0,
            gravity: Vec2::ZERO,
            drag: 0.0,
            size_start: (4.0, 4.0),
            size_end: (4.0, 4.0),
            spin: (0.0, 0.0),
            rotation: (0.0, 0.0),
            colors: [WHITE; BK_MAX_COLOR_STOPS],
            color_count: 1,
            space: Space::World,
            collision: Collision::Off,
            restitution: 0.5,
            friction: 0.0,
            collision_mask: ALL_LAYERS,
        }
    }
}

fn in_range(v: f32, lo: f32, hi: f32) -> bool {
    v.is_finite() && v >= lo && v <= hi
}

fn pair_ok(p: (f32, f32), lo: f32, hi: f32) -> bool {
    in_range(p.0, lo, hi) && in_range(p.1, lo, hi) && p.0 <= p.1
}

impl EmitterConfig {
    /// Check every limit; `Err(BadValue)` names no field, so check one change at a time if you need to know which.
    ///
    /// ```
    /// # use brightkiln::particles::EmitterConfig;
    /// let mut cfg = EmitterConfig::default();
    /// assert!(cfg.validate().is_ok());
    /// cfg.spread = 400.0;
    /// assert!(cfg.validate().is_err());
    /// ```
    pub fn validate(&self) -> Result<(), ParticleError> {
        let m = BK_MAX_PARTICLE_VALUE;
        let shape_ok = match self.shape {
            SpawnShape::Point => true,
            SpawnShape::Rect { w, h } => in_range(w, 0.0, m) && in_range(h, 0.0, m),
            SpawnShape::Circle { r } | SpawnShape::Ring { r } => in_range(r, 0.0, m),
            SpawnShape::Line { len } => in_range(len, 0.0, m),
        };
        let ok = shape_ok
            && in_range(self.rate, 0.0, m)
            && self.burst <= BK_MAX_PARTICLES
            && in_range(self.duration, 0.0, BK_MAX_PARTICLE_LIFE)
            && (1..=BK_MAX_PARTICLES).contains(&self.max_particles)
            && pair_ok(self.life, 0.0, BK_MAX_PARTICLE_LIFE)
            && self.life.0 > 0.0
            && pair_ok(self.speed, 0.0, m)
            && self.direction.is_finite()
            && in_range(self.spread, 0.0, 360.0)
            && in_range(self.gravity.x, -m, m)
            && in_range(self.gravity.y, -m, m)
            && in_range(self.drag, 0.0, m)
            && pair_ok(self.size_start, 0.0, m)
            && pair_ok(self.size_end, 0.0, m)
            && pair_ok(self.spin, -m, m)
            && pair_ok(self.rotation, -m, m)
            && (1..=BK_MAX_COLOR_STOPS as u8).contains(&self.color_count)
            && in_range(self.restitution, 0.0, 1.0)
            && in_range(self.friction, 0.0, 1.0);
        if ok {
            Ok(())
        } else {
            Err(ParticleError::BadValue)
        }
    }

    /// The colour at `t` of the way through a life (0 at birth, 1 at death; clamped), from the colour stops.
    ///
    /// ```
    /// # use brightkiln::{particles::EmitterConfig, Color};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.colors[0] = Color { r: 255, g: 200, b: 0, a: 255 };
    /// cfg.colors[1] = Color { r: 255, g: 0, b: 0, a: 0 };
    /// cfg.color_count = 2;
    /// assert_eq!(cfg.color_at(0.5), Color { r: 255, g: 100, b: 0, a: 128 });
    /// ```
    pub fn color_at(&self, t: f32) -> Color {
        let n = self.color_count.clamp(1, BK_MAX_COLOR_STOPS as u8) as usize;
        if n == 1 {
            return self.colors[0];
        }
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let seg = t * (n - 1) as f32;
        let i = (seg.floor() as usize).min(n - 2);
        let f = seg - i as f32;
        let (a, b) = (self.colors[i], self.colors[i + 1]);
        let ch = |x: u8, y: u8| -> u8 {
            let v = x as f32 + (y as f32 - x as f32) * f;
            (v + 0.5).floor().clamp(0.0, 255.0) as u8
        };
        Color { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: ch(a.a, b.a) }
    }
}

/// One live particle, as [`Emitter::particles`] shows it after an update: ready to draw.
///
/// ```
/// # use brightkiln::collide::Vec2;
/// # use brightkiln::particles::{Emitter, EmitterConfig};
/// let mut cfg = EmitterConfig::default();
/// cfg.rate = 0.0;
/// cfg.burst = 1;
/// cfg.life = (2.0, 2.0);
/// cfg.size_start = (2.0, 2.0);
/// cfg.size_end = (10.0, 10.0);
/// let mut e = Emitter::new(cfg, 0).unwrap();
/// e.start();
/// for _ in 0..60 {
///     e.update(1.0 / 60.0);
/// }
/// let p = e.particles()[0];
/// assert!((p.age - 1.0).abs() < 1e-3 && p.life == 2.0);
/// assert!((p.size - 6.0).abs() < 1e-2); // halfway from 2 to 10
/// assert!(p.pos.y < 0.0); // the default config goes up
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    /// Where it is, in world coordinates.
    pub pos: Vec2,
    /// Its velocity in units per second.
    pub vel: Vec2,
    /// Seconds since it was born.
    pub age: f32,
    /// Seconds it lives in all; it is removed once `age` reaches this.
    pub life: f32,
    /// Its size now (from `size_start` to `size_end` over its life).
    pub size: f32,
    /// Its rotation now, degrees clockwise, from 0 up to 360.
    pub angle: f32,
    /// Its colour now (from the colour stops).
    pub color: Color,
    /// Its size at birth and at death.
    pub size_start: f32,
    /// Its size at death.
    pub size_end: f32,
    /// Its turning speed, degrees per second.
    pub spin: f32,
}

impl Particle {
    /// How far through its life it is: `age / life`, from 0 up to 1.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.life = (4.0, 4.0);
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.burst(1);
    /// e.update(1.0);
    /// assert!((e.particles()[0].progress() - 0.25).abs() < 1e-3);
    /// ```
    pub fn progress(&self) -> f32 {
        self.age / self.life
    }
}

/// Degrees brought into 0 up to 360 (with `floor`, the same everywhere).
fn wrap_deg(a: f32) -> f32 {
    let w = a - 360.0 * (a / 360.0).floor();
    if w >= 360.0 {
        0.0
    } else {
        w
    }
}

/// An emitter of particles. See the [module docs](self) for an example.
///
/// ```
/// use brightkiln::particles::{Emitter, EmitterConfig};
///
/// let mut e = Emitter::new(EmitterConfig::default(), 1).unwrap(); // 10 a second
/// e.start();
/// e.update(0.5);
/// assert_eq!(e.count(), 5);
/// ```
#[derive(Clone, Debug)]
pub struct Emitter {
    config: EmitterConfig,
    pos: Vec2,
    angle: f32,
    rng: Rng,
    particles: Vec<Particle>,
    emitting: bool,
    /// Seconds since `start`, and the time and count since the rate last changed.
    emit_time: f64,
    phase_start: f64,
    phase_count: u64,
    dropped: u64,
    hits: u64,
}

impl Emitter {
    /// A stopped emitter at (0, 0) with angle 0, drawing its randomness from `seed`. Call [`Emitter::start`] to
    /// begin. `Err(BadValue)` if the config fails [`EmitterConfig::validate`].
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let e = Emitter::new(EmitterConfig::default(), 9).unwrap();
    /// assert!(!e.is_emitting() && e.count() == 0);
    /// let mut bad = EmitterConfig::default();
    /// bad.max_particles = 0;
    /// assert!(Emitter::new(bad, 9).is_err());
    /// ```
    pub fn new(config: EmitterConfig, seed: u32) -> Result<Emitter, ParticleError> {
        config.validate()?;
        Ok(Emitter {
            config,
            pos: Vec2::ZERO,
            angle: 0.0,
            rng: Rng::new(seed),
            particles: Vec::new(),
            emitting: false,
            emit_time: 0.0,
            phase_start: 0.0,
            phase_count: 0,
            dropped: 0,
            hits: 0,
        })
    }

    /// The config.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// assert_eq!(e.config().rate, 10.0);
    /// ```
    pub fn config(&self) -> &EmitterConfig {
        &self.config
    }

    /// Change the config; live particles keep the values they were born with but take the new gravity, drag and
    /// colours. If `max_particles` shrinks below the live count, the oldest particles go.
    ///
    /// ```
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.burst = 10;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.start();
    /// cfg.max_particles = 4;
    /// e.set_config(cfg).unwrap();
    /// assert_eq!(e.count(), 4);
    /// ```
    pub fn set_config(&mut self, config: EmitterConfig) -> Result<(), ParticleError> {
        config.validate()?;
        if config.rate != self.config.rate {
            self.phase_start = self.emit_time;
            self.phase_count = 0;
        }
        self.config = config;
        let max = config.max_particles as usize;
        if self.particles.len() > max {
            let extra = self.particles.len() - max;
            self.particles.drain(..extra);
        }
        Ok(())
    }

    /// Where new particles appear.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// assert_eq!(e.position(), Vec2::ZERO);
    /// e.set_position(Vec2::new(3.0, 4.0)).unwrap();
    /// assert_eq!(e.position(), Vec2::new(3.0, 4.0));
    /// ```
    pub fn position(&self) -> Vec2 {
        self.pos
    }

    /// Move the emitter. With [`Space::Local`], live particles move by the same amount. `Err(BadValue)` unless both
    /// parts are finite.
    ///
    /// ```
    /// # use brightkiln::{collide::Vec2, particles::{Emitter, EmitterConfig, Space}};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.burst = 1;
    /// cfg.space = Space::Local;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.start();
    /// e.set_position(Vec2::new(10.0, 5.0)).unwrap();
    /// assert_eq!(e.particles()[0].pos, Vec2::new(10.0, 5.0));
    /// ```
    pub fn set_position(&mut self, pos: Vec2) -> Result<(), ParticleError> {
        if !(pos.x.is_finite() && pos.y.is_finite()) {
            return Err(ParticleError::BadValue);
        }
        if self.config.space == Space::Local {
            let d = Vec2::new(pos.x - self.pos.x, pos.y - self.pos.y);
            for p in &mut self.particles {
                p.pos.x += d.x;
                p.pos.y += d.y;
            }
        }
        self.pos = pos;
        Ok(())
    }

    /// The emitter's angle in degrees, clockwise.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.set_angle(90.0).unwrap();
    /// assert_eq!(e.angle(), 90.0);
    /// ```
    pub fn angle(&self) -> f32 {
        self.angle
    }

    /// Turn the emitter: it turns the spawn shape and the direction of new particles (live ones keep going their
    /// way). `Err(BadValue)` unless finite.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap(); // direction 270: up
    /// e.set_angle(90.0).unwrap(); // a quarter turn clockwise: right
    /// e.burst(1);
    /// assert!(e.particles()[0].vel.x > 49.9); // 50 units a second to the right
    /// assert!(e.set_angle(f32::NAN).is_err());
    /// ```
    pub fn set_angle(&mut self, degrees: f32) -> Result<(), ParticleError> {
        if !degrees.is_finite() {
            return Err(ParticleError::BadValue);
        }
        self.angle = degrees;
        Ok(())
    }

    /// The generator's state; with [`Emitter::set_rng_state`] it replays the same randomness.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.spread = 360.0;
    /// let mut e = Emitter::new(cfg, 5).unwrap();
    /// let saved = e.rng_state();
    /// e.burst(3);
    /// let first = e.particles().to_vec();
    /// e.clear();
    /// e.set_rng_state(saved);
    /// e.burst(3);
    /// assert_eq!(e.particles(), &first[..]); // the same three again
    /// ```
    pub fn rng_state(&self) -> u32 {
        self.rng.state()
    }

    /// Put the generator back to a state from [`Emitter::rng_state`] (or reseed it with any number).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.spread = 360.0;
    /// let mut a = Emitter::new(cfg, 1).unwrap();
    /// let mut b = Emitter::new(cfg, 2).unwrap();
    /// b.set_rng_state(a.rng_state()); // now b draws what a draws
    /// a.burst(4);
    /// b.burst(4);
    /// assert_eq!(a.particles(), b.particles());
    /// ```
    pub fn set_rng_state(&mut self, state: u32) {
        self.rng.set_state(state);
    }

    /// Begin emitting (again): make `burst` particles now, then `rate` a second for `duration` seconds (or until
    /// [`Emitter::stop`] when it is 0). Live particles stay.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.burst = 6;
    /// cfg.duration = 1.0;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.start();
    /// assert_eq!(e.count(), 6); // the burst, at once
    /// for _ in 0..120 {
    ///     e.update(1.0 / 60.0);
    /// }
    /// assert!(!e.is_emitting()); // the duration is over
    /// ```
    pub fn start(&mut self) {
        self.emitting = true;
        self.emit_time = 0.0;
        self.phase_start = 0.0;
        self.phase_count = 0;
        let n = self.config.burst;
        self.burst(n);
    }

    /// Stop making new particles; live ones play out.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.start();
    /// e.update(0.5);
    /// e.stop();
    /// e.update(0.25);
    /// assert_eq!(e.count(), 5); // no new ones; the old ones play out
    /// ```
    pub fn stop(&mut self) {
        self.emitting = false;
    }

    /// Whether it is making particles (between `start` and `stop` or the end of `duration`).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// assert!(!e.is_emitting());
    /// e.start();
    /// assert!(e.is_emitting());
    /// ```
    pub fn is_emitting(&self) -> bool {
        self.emitting
    }

    /// Stopped and with no particles left: a one-shot effect has finished.
    ///
    /// ```
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.rate = 0.0;
    /// cfg.burst = 20;
    /// cfg.duration = 0.1;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.start();
    /// assert!(!e.is_done());
    /// for _ in 0..61 {
    ///     e.update(1.0 / 60.0);
    /// }
    /// assert!(e.is_done());
    /// ```
    pub fn is_done(&self) -> bool {
        !self.emitting && self.particles.is_empty()
    }

    /// Make `n` particles now (whether or not it is emitting). Those that do not fit are dropped.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.max_particles = 8;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.burst(5);
    /// assert_eq!(e.count(), 5);
    /// assert!(!e.is_emitting()); // a burst does not start it
    /// e.burst(5);
    /// assert_eq!((e.count(), e.dropped()), (8, 2));
    /// ```
    pub fn burst(&mut self, n: u32) {
        for i in 0..n {
            if !self.spawn(0.0, None) {
                self.dropped += (n - i - 1) as u64;
                break;
            }
        }
    }

    /// The live particles, oldest first (draw in this order so newer ones go on top).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.start();
    /// for _ in 0..30 {
    ///     e.update(1.0 / 60.0);
    /// }
    /// assert!(e.particles().windows(2).all(|w| w[0].age >= w[1].age)); // oldest first
    /// ```
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    /// How many particles are live.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.burst(3);
    /// assert_eq!(e.count(), e.particles().len());
    /// ```
    pub fn count(&self) -> usize {
        self.particles.len()
    }

    /// How many particles were not made because `max_particles` were live, since the emitter was made.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.max_particles = 2;
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.burst(5);
    /// assert_eq!(e.dropped(), 3);
    /// ```
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Remove every live particle (emission carries on if it was on).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.start();
    /// e.clear();
    /// assert_eq!(e.count(), 0);
    /// assert!(e.is_emitting()); // still on
    /// ```
    pub fn clear(&mut self) {
        self.particles.clear();
    }

    /// Let `dt` seconds pass: move, age and remove particles, then make new ones. Particles made during the step are
    /// moved on by the part of the step after their birth, so a fast emitter makes an even stream rather than
    /// clumps. If more particles are due in one step than `max_particles`, only the newest `max_particles` are tried
    /// and the rest count as dropped, so a step's work stays bounded. Negative, zero and non-finite times are ignored.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.start();
    /// e.update(0.3);
    /// assert_eq!(e.count(), 3);
    /// e.update(-1.0); // ignored, like 0 and NaN
    /// e.update(f32::NAN);
    /// assert_eq!(e.count(), 3);
    /// ```
    pub fn update(&mut self, dt: f32) {
        self.advance(dt, None);
    }

    /// As [`update`](Self::update), with particles colliding with the shapes in `grid` as
    /// [`EmitterConfig::collision`] says (see [`Collision`]). Particles made during the step collide for the part of
    /// the step after their birth too. With [`Collision::Off`] it is the same as `update`.
    ///
    /// To collide with tiles, sync a [`TileCollider`](crate::tiles::TileCollider) into the grid; to collide with a
    /// physics [`World`](crate::collide::World)'s bodies, pass [`World::grid`](crate::collide::World::grid).
    ///
    /// ```
    /// use brightkiln::collide::{Shape, SpatialGrid, Vec2};
    /// use brightkiln::particles::{Collision, Emitter, EmitterConfig};
    ///
    /// let mut walls = SpatialGrid::new(32.0).unwrap();
    /// walls.insert(Shape::rect(0.0, 0.0, 10.0, 200.0), 0).unwrap();
    /// let mut cfg = EmitterConfig::default();
    /// cfg.direction = 180.0; // left, into the wall
    /// cfg.speed = (100.0, 100.0);
    /// cfg.rate = 60.0;
    /// cfg.collision = Collision::Die;
    /// let mut e = Emitter::new(cfg, 2).unwrap();
    /// e.set_position(Vec2::new(30.0, 100.0)).unwrap();
    /// e.start();
    /// for _ in 0..60 {
    ///     e.update_colliding(1.0 / 60.0, &walls);
    /// }
    /// assert!(e.particles().iter().all(|p| p.pos.x > 10.0)); // none got into the wall
    /// assert!(e.hits() > 40); // most of the 60 died on it
    /// ```
    pub fn update_colliding(&mut self, dt: f32, grid: &SpatialGrid) {
        self.advance(dt, Some(grid));
    }

    /// How many times this emitter's particles have hit a shape (bounces and deaths) since it was made.
    ///
    /// ```
    /// # use brightkiln::particles::{Emitter, EmitterConfig};
    /// let e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// assert_eq!(e.hits(), 0);
    /// ```
    pub fn hits(&self) -> u64 {
        self.hits
    }

    fn advance(&mut self, dt: f32, grid: Option<&SpatialGrid>) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let cfg = self.config;
        let grid = grid.filter(|_| cfg.collision != Collision::Off && cfg.collision_mask != 0);
        let hits = &mut self.hits;
        self.particles.retain_mut(|p| step(p, &cfg, dt, grid, hits) && p.age < p.life);
        if !self.emitting {
            return;
        }
        // The k-th particle since the rate last changed is born at phase_start + k / rate. Counting births from
        // there (rather than adding up fractions) keeps the rate exact over any number of steps.
        let t_end = self.emit_time + dt as f64;
        let t1 = if cfg.duration > 0.0 { t_end.min(cfg.duration as f64) } else { t_end };
        if cfg.rate > 0.0 && t1 > self.emit_time {
            let rate = cfg.rate as f64;
            let target = (rate * (t1 - self.phase_start)).floor() as u64;
            if target > self.phase_count {
                let mut first = self.phase_count + 1;
                // Skip births that would be dead by the end of the step even with the longest life.
                let dead = rate * (t_end - self.phase_start - cfg.life.1 as f64);
                if dead >= 0.0 {
                    first = first.max(dead.floor() as u64 + 1);
                }
                if first <= target {
                    // More due than can ever be live: only the newest max_particles are tried.
                    let max = cfg.max_particles as u64;
                    if target + 1 - first > max {
                        self.dropped += target + 1 - first - max;
                        first = target + 1 - max;
                    }
                    for k in first..=target {
                        let born = self.phase_start + k as f64 / rate;
                        let age = ((t_end - born) as f32).max(0.0);
                        if !self.spawn(age, grid) {
                            self.dropped += target - k;
                            break;
                        }
                    }
                }
                self.phase_count = target;
            }
        }
        self.emit_time = t_end;
        if cfg.duration > 0.0 && t_end >= cfg.duration as f64 {
            self.emitting = false;
        }
    }

    /// Make one particle and move it on by `age` seconds. `false` (counting it as dropped) if the pool is full.
    fn spawn(&mut self, age: f32, grid: Option<&SpatialGrid>) -> bool {
        let cfg = &self.config;
        if self.particles.len() >= cfg.max_particles as usize {
            self.dropped += 1;
            return false;
        }
        let r = &mut self.rng;
        let (sa, ca) = sin_cos_deg(self.angle as f64);
        let (sa, ca) = (sa as f32, ca as f32);
        let off = match cfg.shape {
            SpawnShape::Point => Vec2::ZERO,
            SpawnShape::Rect { w, h } => Vec2::new(r.range(-0.5, 0.5) * w, r.range(-0.5, 0.5) * h),
            SpawnShape::Circle { r: rad } => {
                let d = rad * r.next_f32().sqrt();
                let (s, c) = sin_cos_deg(r.range(0.0, 360.0) as f64);
                Vec2::new(c as f32 * d, s as f32 * d)
            }
            SpawnShape::Ring { r: rad } => {
                let (s, c) = sin_cos_deg(r.range(0.0, 360.0) as f64);
                Vec2::new(c as f32 * rad, s as f32 * rad)
            }
            SpawnShape::Line { len } => Vec2::new(r.range(-0.5, 0.5) * len, 0.0),
        };
        let pos = Vec2::new(self.pos.x + off.x * ca - off.y * sa, self.pos.y + off.x * sa + off.y * ca);
        let dir = self.angle + cfg.direction + cfg.spread * r.range(-0.5, 0.5);
        let speed = r.range(cfg.speed.0, cfg.speed.1);
        let (s, c) = sin_cos_deg(dir as f64);
        let life = r.range(cfg.life.0, cfg.life.1);
        let size_start = r.range(cfg.size_start.0, cfg.size_start.1);
        let size_end = r.range(cfg.size_end.0, cfg.size_end.1);
        let spin = r.range(cfg.spin.0, cfg.spin.1);
        let angle = wrap_deg(r.range(cfg.rotation.0, cfg.rotation.1));
        let mut p = Particle {
            pos,
            vel: Vec2::new(c as f32 * speed, s as f32 * speed),
            age: 0.0,
            life,
            size: size_start,
            angle,
            color: cfg.color_at(0.0),
            size_start,
            size_end,
            spin,
        };
        if age > 0.0 && !(step(&mut p, cfg, age, grid, &mut self.hits) && p.age < p.life) {
            return true; // born and gone within the step
        }
        self.particles.push(p);
        true
    }
}

/// The most hits followed in one step (see [`Collision`]).
const MAX_HITS: u32 = 4;
/// How far off a surface a bounced particle is put back: this, plus `SKIN_SCALE` times `|x| + |y|`.
const SKIN: f32 = 1.0 / 64.0;
const SKIN_SCALE: f32 = 1.0 / 1_048_576.0;

/// Move a particle on by `h` seconds and refresh its size, angle and colour. With a grid, the move is swept through
/// it (see [`Collision`]); `false` if the particle hit something and dies.
fn step(p: &mut Particle, cfg: &EmitterConfig, h: f32, grid: Option<&SpatialGrid>, hits: &mut u64) -> bool {
    let damp = (1.0 - cfg.drag * h).max(0.0);
    p.vel.x = (p.vel.x + cfg.gravity.x * h) * damp;
    p.vel.y = (p.vel.y + cfg.gravity.y * h) * damp;
    let alive = match grid {
        Some(g) => sweep(p, cfg, h, g, hits),
        None => {
            p.pos.x += p.vel.x * h;
            p.pos.y += p.vel.y * h;
            true
        }
    };
    p.angle = wrap_deg(p.angle + p.spin * h);
    p.age += h;
    let t = (p.age / p.life).min(1.0);
    p.size = p.size_start + (p.size_end - p.size_start) * t;
    p.color = cfg.color_at(t);
    alive
}

/// Where a particle goes that came from `start` and hit a shape at `hit` with another one close by: there a hair off the
/// first (`off`) can be on the other or behind it. So `off` only if the way there is free and it touches nothing, else the
/// last place on its way, which is free, that is not too close to any shape to tell its sides apart.
fn in_corner(grid: &SpatialGrid, filter: &QueryFilter, start: Vec2, hit: Vec2, off: Vec2, skin: f32) -> Vec2 {
    let clear = |at: Vec2| !grid.any_near(at, 0.25 * skin, filter, None);
    if clear(off) && grid.raycast_with(start, off, filter).is_none() {
        return off;
    }
    let (dx, dy) = (f64::from(start.x) - f64::from(hit.x), f64::from(start.y) - f64::from(hit.y));
    let length = (dx * dx + dy * dy).sqrt();
    for back in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0] {
        let t = back * f64::from(skin) / length;
        if t < 1.0 {
            let at = Vec2::new((f64::from(hit.x) + dx * t) as f32, (f64::from(hit.y) + dy * t) as f32);
            if clear(at) {
                return at;
            }
        }
    }
    start
}

/// A move from `start` that is free but ends at `to` right at a surface, closer than rounding can tell on which side: a
/// hit there. Else the next step would take the particle to be inside. `alone`: the cast to `to` saw no shape at all.
fn touch(grid: &SpatialGrid, filter: &QueryFilter, start: Vec2, to: Vec2, alone: bool) -> Option<(ShapeId, RayHit)> {
    let distance = skin(to) / 16.0;
    if alone && grid.in_one_cell(to, distance) {
        return None; // the usual case, in the open
    }
    let at = Shape::circle(to, distance);
    grid.find_near(to, distance, filter, |id, shape| {
        let n = collide(shape, &at)?.normal;
        // The side the particle comes from, also when `to` is a hair beyond a wall with no thickness.
        let from = (start.x - to.x) * n.x + (start.y - to.y) * n.y;
        let normal = if from < 0.0 { Vec2::new(-n.x, -n.y) } else { n };
        Some((id, RayHit { t: 1.0, point: to, normal, inside: false }))
    })
}

/// How far off a surface near `at` a particle is put back.
fn skin(at: Vec2) -> f32 {
    SKIN + (at.x.abs() + at.y.abs()) * SKIN_SCALE
}

/// Move a particle by its velocity for `h` seconds through `grid`, dying or bouncing as `cfg.collision` says.
fn sweep(p: &mut Particle, cfg: &EmitterConfig, h: f32, grid: &SpatialGrid, hits: &mut u64) -> bool {
    let filter = QueryFilter::new().with_mask(cfg.collision_mask);
    let die = cfg.collision == Collision::Die;
    let mut left = h;
    for _ in 0..MAX_HITS {
        let to = Vec2::new(p.pos.x + p.vel.x * left, p.pos.y + p.vel.y * left);
        let mut alone = true;
        let mut found = grid.raycast_filtered(p.pos, to, |id| {
            alone = false;
            grid.accepts(&filter, id)
        });
        if found.is_none() && !die {
            found = touch(grid, &filter, p.pos, to, alone);
        }
        let Some((id, hit)) = found else {
            p.pos = to;
            return true;
        };
        if hit.inside && !die {
            p.pos = to; // started inside: move freely this step so it can get out
            return true;
        }
        *hits += 1;
        if die {
            p.pos = hit.point;
            return false;
        }
        let n = hit.normal;
        let vn = p.vel.x * n.x + p.vel.y * n.y;
        // Away from it only at the end of a move along a surface: then it is put back off it, no more.
        if vn <= 0.0 {
            let (tx, ty) = (p.vel.x - vn * n.x, p.vel.y - vn * n.y);
            let keep = 1.0 - cfg.friction;
            let back = vn * cfg.restitution;
            p.vel = Vec2::new(tx * keep - back * n.x, ty * keep - back * n.y);
        }
        let skin = skin(hit.point);
        let off = Vec2::new(hit.point.x + n.x * skin, hit.point.y + n.y * skin);
        p.pos = if grid.any_near(hit.point, 1.5 * skin, &filter, Some(id)) {
            in_corner(grid, &filter, p.pos, hit.point, off, skin)
        } else {
            off
        };
        left *= 1.0 - hit.t;
        if left <= 0.0 {
            return true;
        }
    }
    true
}

struct Entry {
    emitter: Emitter,
    one_shot: bool,
}

/// Many emitters by id, updated together. Ids are `u32` from 1, never 0 and never reused.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::particles::{EmitterConfig, ParticleSet};
///
/// let mut set = ParticleSet::new(7);
/// let mut puff = EmitterConfig::default();
/// puff.rate = 0.0;
/// puff.burst = 12;
/// puff.duration = 0.01;
/// puff.spread = 360.0;
/// puff.life = (0.3, 0.5);
/// let id = set.spawn(puff, Vec2::new(40.0, 60.0)).unwrap(); // fire and forget
/// assert_eq!(set.particle_count(), 12);
/// for _ in 0..60 {
///     set.update(1.0 / 60.0);
/// }
/// assert!(set.get(id).is_none()); // gone by itself once its particles died
/// ```
pub struct ParticleSet {
    emitters: BTreeMap<u32, Entry>,
    next_id: u32,
    rng: Rng,
}

impl ParticleSet {
    /// An empty set; the emitters it makes with [`ParticleSet::spawn`] take seeds drawn from `seed`.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let set = ParticleSet::new(1);
    /// assert!(set.is_empty() && set.particle_count() == 0);
    /// ```
    pub fn new(seed: u32) -> ParticleSet {
        ParticleSet { emitters: BTreeMap::new(), next_id: 1, rng: Rng::new(seed) }
    }

    fn insert(&mut self, emitter: Emitter, one_shot: bool) -> Result<u32, ParticleError> {
        if self.next_id == 0 {
            return Err(ParticleError::Full);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.emitters.insert(id, Entry { emitter, one_shot });
        Ok(id)
    }

    /// Add an emitter you made; it stays until [`ParticleSet::remove`]. Returns its id.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let mut e = Emitter::new(EmitterConfig::default(), 2).unwrap();
    /// e.start();
    /// let id = set.add(e).unwrap();
    /// assert_eq!(id, 1);
    /// assert!(!set.is_one_shot(id)); // it stays until removed
    /// ```
    pub fn add(&mut self, emitter: Emitter) -> Result<u32, ParticleError> {
        self.insert(emitter, false)
    }

    /// Make an emitter from `config` at `pos` (seeded from the set), start it, and remove it by itself once it
    /// [`is_done`](Emitter::is_done). Give it a `duration` (or call `stop` on it) or it never finishes.
    /// `Err(BadValue)` for a bad config or position.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let mut pop = EmitterConfig::default();
    /// pop.rate = 0.0;
    /// pop.burst = 5;
    /// pop.duration = 0.01;
    /// let id = set.spawn(pop, Vec2::new(10.0, 10.0)).unwrap();
    /// assert!(set.is_one_shot(id) && set.particle_count() == 5);
    /// assert!(set.spawn(pop, Vec2::new(f32::NAN, 0.0)).is_err());
    /// ```
    pub fn spawn(&mut self, config: EmitterConfig, pos: Vec2) -> Result<u32, ParticleError> {
        let mut e = Emitter::new(config, 0)?;
        e.set_position(pos)?;
        if self.next_id == 0 {
            return Err(ParticleError::Full);
        }
        e.set_rng_state(self.rng.next_u32());
        e.start();
        self.insert(e, true)
    }

    /// The emitter with this id, if it is still in the set.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let id = set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// assert_eq!(set.get(id).unwrap().count(), 0);
    /// assert!(set.get(0).is_none() && set.get(id + 1).is_none());
    /// ```
    pub fn get(&self, id: u32) -> Option<&Emitter> {
        self.emitters.get(&id).map(|e| &e.emitter)
    }

    /// The emitter with this id, to move, turn, stop or change.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let id = set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// set.get_mut(id).unwrap().set_position(Vec2::new(5.0, 5.0)).unwrap(); // follow a player, say
    /// assert_eq!(set.get(id).unwrap().position(), Vec2::new(5.0, 5.0));
    /// ```
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Emitter> {
        self.emitters.get_mut(&id).map(|e| &mut e.emitter)
    }

    /// Whether the emitter was made by [`ParticleSet::spawn`] and so removes itself when done.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let kept = set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// let mut once = EmitterConfig::default();
    /// once.duration = 0.1;
    /// let shot = set.spawn(once, Vec2::ZERO).unwrap();
    /// assert!(!set.is_one_shot(kept) && set.is_one_shot(shot));
    /// ```
    pub fn is_one_shot(&self, id: u32) -> bool {
        self.emitters.get(&id).is_some_and(|e| e.one_shot)
    }

    /// Take an emitter out, particles and all; `None` if there is no such id.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let id = set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// let e = set.remove(id).unwrap(); // yours again
    /// assert!(set.get(id).is_none() && set.remove(id).is_none());
    /// assert_ne!(set.add(e).unwrap(), id); // ids are never reused
    /// ```
    pub fn remove(&mut self, id: u32) -> Option<Emitter> {
        self.emitters.remove(&id).map(|e| e.emitter)
    }

    /// How many emitters are in the set.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// assert_eq!(set.len(), 1);
    /// ```
    pub fn len(&self) -> usize {
        self.emitters.len()
    }

    /// Whether the set has no emitters.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// assert!(set.is_empty());
    /// set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// assert!(!set.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.emitters.is_empty()
    }

    /// The emitters' ids, lowest first.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// for _ in 0..3 {
    ///     set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// }
    /// set.remove(2);
    /// assert_eq!(set.ids().collect::<Vec<_>>(), [1, 3]);
    /// ```
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.emitters.keys().copied()
    }

    /// The emitters with their ids, lowest id first (the order to draw them in).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// for n in 1..=3 {
    ///     let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    ///     e.burst(n);
    ///     set.add(e).unwrap();
    /// }
    /// let counts: Vec<(u32, usize)> = set.iter().map(|(id, e)| (id, e.count())).collect();
    /// assert_eq!(counts, [(1, 1), (2, 2), (3, 3)]);
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = (u32, &Emitter)> + '_ {
        self.emitters.iter().map(|(&id, e)| (id, &e.emitter))
    }

    /// Every live particle: emitters lowest id first, each emitter's oldest first (the order to draw them in).
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// for n in [2, 3] {
    ///     let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    ///     e.burst(n);
    ///     set.add(e).unwrap();
    /// }
    /// assert_eq!(set.particles().count(), 5); // pass this to draw_particles
    /// ```
    pub fn particles(&self) -> impl Iterator<Item = &Particle> + '_ {
        self.emitters.values().flat_map(|e| e.emitter.particles())
    }

    /// Live particles over all emitters.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.burst(4);
    /// set.add(e).unwrap();
    /// assert_eq!(set.particle_count(), 4);
    /// ```
    pub fn particle_count(&self) -> usize {
        self.emitters.values().map(|e| e.emitter.count()).sum()
    }

    /// Remove every emitter. Ids are still never reused.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let id = set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap();
    /// set.clear();
    /// assert!(set.is_empty());
    /// assert!(set.add(Emitter::new(EmitterConfig::default(), 0).unwrap()).unwrap() > id);
    /// ```
    pub fn clear(&mut self) {
        self.emitters.clear();
    }

    /// Update every emitter (lowest id first), then remove one-shot emitters that are done. Negative, zero and
    /// non-finite times are ignored.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::{Emitter, EmitterConfig, ParticleSet};
    /// let mut set = ParticleSet::new(1);
    /// let mut e = Emitter::new(EmitterConfig::default(), 0).unwrap();
    /// e.start();
    /// set.add(e).unwrap();
    /// set.update(0.5);
    /// assert_eq!(set.particle_count(), 5); // 10 a second
    /// ```
    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for e in self.emitters.values_mut() {
            e.emitter.update(dt);
        }
        self.emitters.retain(|_, e| !(e.one_shot && e.emitter.is_done()));
    }

    /// As [`update`](Self::update), with every emitter's particles colliding with `grid` as its config says (see
    /// [`Emitter::update_colliding`]).
    ///
    /// ```
    /// use brightkiln::collide::{Shape, SpatialGrid, Vec2};
    /// use brightkiln::particles::{Collision, EmitterConfig, ParticleSet};
    ///
    /// let mut ground = SpatialGrid::new(64.0).unwrap();
    /// ground.insert(Shape::rect(-100.0, 20.0, 200.0, 20.0), 0).unwrap();
    /// let mut debris = EmitterConfig::default();
    /// debris.rate = 0.0;
    /// debris.burst = 16;
    /// debris.duration = 0.01;
    /// debris.spread = 120.0;
    /// debris.gravity = Vec2::new(0.0, 400.0);
    /// debris.life = (3.0, 3.0);
    /// debris.collision = Collision::Bounce;
    /// debris.friction = 0.3;
    /// let mut set = ParticleSet::new(4);
    /// set.spawn(debris, Vec2::ZERO).unwrap();
    /// for _ in 0..120 {
    ///     set.update_colliding(1.0 / 60.0, &ground);
    /// }
    /// assert_eq!(set.particle_count(), 16);
    /// assert!(set.particles().all(|p| p.pos.y < 20.0)); // all resting on (or bouncing above) the ground
    /// ```
    pub fn update_colliding(&mut self, dt: f32, grid: &SpatialGrid) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for e in self.emitters.values_mut() {
            e.emitter.update_colliding(dt, grid);
        }
        self.emitters.retain(|_, e| !(e.one_shot && e.emitter.is_done()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> EmitterConfig {
        EmitterConfig::default()
    }

    #[test]
    fn rate_is_exact_over_time() {
        let mut c = cfg();
        c.rate = 2.5;
        c.life = (100.0, 100.0);
        c.max_particles = 1000;
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        for _ in 0..120 {
            e.update(1.0 / 60.0);
        }
        assert_eq!(e.count(), 5);
    }

    #[test]
    fn spawns_within_a_step_are_spread_out() {
        let mut c = cfg();
        c.rate = 600.0;
        c.speed = (60.0, 60.0);
        c.direction = 0.0;
        c.max_particles = 100;
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        e.update(1.0 / 60.0);
        let xs: Vec<f32> = e.particles().iter().map(|p| p.pos.x).collect();
        assert_eq!(xs.len(), 10);
        for w in xs.windows(2) {
            assert!(w[0] > w[1], "oldest first and furthest along: {xs:?}");
        }
        assert!(xs[9] >= 0.0 && xs[0] <= 1.0 + 1e-4);
    }

    #[test]
    fn full_pool_drops_and_counts() {
        let mut c = cfg();
        c.rate = 0.0;
        c.burst = 10;
        c.max_particles = 4;
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        assert_eq!((e.count(), e.dropped()), (4, 6));
        c.rate = 600.0;
        e.set_config(c).unwrap();
        e.update(1.0 / 60.0);
        assert_eq!(e.count(), 4);
        assert_eq!(e.dropped(), 16);
    }

    #[test]
    fn huge_step_does_not_loop_forever() {
        let mut c = cfg();
        c.rate = 1_000_000.0;
        c.life = (0.5, 0.5);
        c.max_particles = 10;
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        e.update(3600.0);
        assert_eq!(e.count(), 10);
        assert!(e.particles().iter().all(|p| p.age < 0.5));
    }

    #[test]
    fn duration_stops_it() {
        let mut c = cfg();
        c.rate = 60.0;
        c.duration = 0.5;
        c.life = (10.0, 10.0);
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        for _ in 0..60 {
            e.update(1.0 / 60.0);
        }
        assert!(!e.is_emitting());
        assert_eq!(e.count(), 30);
    }

    #[test]
    fn gradient_and_size_follow_life() {
        let mut c = cfg();
        c.burst = 1;
        c.rate = 0.0;
        c.speed = (0.0, 0.0);
        c.size_start = (10.0, 10.0);
        c.size_end = (0.0, 0.0);
        c.colors[0] = Color { r: 0, g: 0, b: 0, a: 255 };
        c.colors[1] = Color { r: 200, g: 100, b: 0, a: 255 };
        c.colors[2] = Color { r: 200, g: 100, b: 0, a: 0 };
        c.color_count = 3;
        c.spin = (90.0, 90.0);
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        e.update(0.5);
        let p = e.particles()[0];
        assert_eq!(p.size, 5.0);
        assert_eq!(p.color, Color { r: 200, g: 100, b: 0, a: 255 });
        assert_eq!(p.angle, 45.0);
        e.update(0.25);
        assert_eq!(e.particles()[0].color.a, 128);
    }

    #[test]
    fn shapes_stay_inside() {
        let shapes = [
            SpawnShape::Rect { w: 20.0, h: 10.0 },
            SpawnShape::Circle { r: 8.0 },
            SpawnShape::Ring { r: 8.0 },
            SpawnShape::Line { len: 30.0 },
        ];
        for shape in shapes {
            let mut c = cfg();
            c.shape = shape;
            c.rate = 0.0;
            c.burst = 200;
            c.speed = (0.0, 0.0);
            let mut e = Emitter::new(c, 3).unwrap();
            e.set_position(Vec2::new(100.0, 50.0)).unwrap();
            e.set_angle(90.0).unwrap(); // turned a quarter: the rect is 10 wide and 20 tall, the line vertical
            e.start();
            for p in e.particles() {
                let (dx, dy) = (p.pos.x - 100.0, p.pos.y - 50.0);
                let d = (dx * dx + dy * dy).sqrt();
                match shape {
                    SpawnShape::Rect { .. } => assert!(dx.abs() <= 5.0 + 1e-4 && dy.abs() <= 10.0 + 1e-4),
                    SpawnShape::Circle { r } => assert!(d <= r + 1e-3),
                    SpawnShape::Ring { r } => assert!((d - r).abs() < 1e-3),
                    SpawnShape::Line { .. } => assert!(dx.abs() < 1e-4 && dy.abs() <= 15.0 + 1e-4),
                    SpawnShape::Point => {}
                }
            }
        }
    }

    #[test]
    fn spread_cone_and_direction() {
        let mut c = cfg();
        c.rate = 0.0;
        c.burst = 300;
        c.max_particles = 300;
        c.direction = 0.0;
        c.spread = 90.0;
        let mut e = Emitter::new(c, 9).unwrap();
        e.set_angle(90.0).unwrap(); // pointing down
        e.start();
        for p in e.particles() {
            // within 45 degrees of straight down
            assert!(p.vel.y > 0.0 && p.vel.x.abs() <= p.vel.y + 1e-3, "{:?}", p.vel);
        }
    }

    #[test]
    fn drag_never_reverses() {
        let mut c = cfg();
        c.burst = 1;
        c.rate = 0.0;
        c.drag = 100.0;
        let mut e = Emitter::new(c, 0).unwrap();
        e.start();
        e.update(0.5);
        assert_eq!(e.particles()[0].vel, Vec2::ZERO);
    }

    #[test]
    fn bad_values_refused() {
        let bad = [
            |c: &mut EmitterConfig| c.rate = f32::NAN,
            |c: &mut EmitterConfig| c.max_particles = 0,
            |c: &mut EmitterConfig| c.max_particles = BK_MAX_PARTICLES + 1,
            |c: &mut EmitterConfig| c.life = (0.0, 1.0),
            |c: &mut EmitterConfig| c.speed = (-1.0, 1.0),
            |c: &mut EmitterConfig| c.color_count = 0,
            |c: &mut EmitterConfig| c.color_count = 5,
            |c: &mut EmitterConfig| c.shape = SpawnShape::Circle { r: -1.0 },
            |c: &mut EmitterConfig| c.gravity = Vec2::new(f32::INFINITY, 0.0),
            |c: &mut EmitterConfig| c.direction = f32::NAN,
            |c: &mut EmitterConfig| c.duration = 4000.0,
        ];
        for f in bad {
            let mut c = cfg();
            f(&mut c);
            assert_eq!(c.validate(), Err(ParticleError::BadValue), "{c:?}");
        }
        let mut e = Emitter::new(cfg(), 0).unwrap();
        assert!(e.set_position(Vec2::new(f32::NAN, 0.0)).is_err());
        assert!(e.set_angle(f32::INFINITY).is_err());
    }

    #[test]
    fn set_ids_count_up_and_one_shots_go() {
        let mut set = ParticleSet::new(1);
        let mut c = cfg();
        let keep = set.add(Emitter::new(c, 0).unwrap()).unwrap();
        c.burst = 3;
        c.rate = 0.0;
        c.duration = 0.01;
        let shot = set.spawn(c, Vec2::ZERO).unwrap();
        assert_eq!((keep, shot), (1, 2));
        assert!(set.is_one_shot(shot) && !set.is_one_shot(keep));
        for _ in 0..70 {
            set.update(1.0 / 60.0);
        }
        assert_eq!(set.ids().collect::<Vec<_>>(), vec![1]);
        assert!(set.remove(keep).is_some());
        assert_eq!(set.add(Emitter::new(cfg(), 0).unwrap()), Ok(3));
        assert!(set.spawn(cfg(), Vec2::new(f32::NAN, 0.0)).is_err());
    }
}
