//! C interface to particles (see `particles.rs` for how they behave) and to the seeded `BkRng`.
//!
//! **Emitter and particle set handles** follow the collision grid's rules: a `BkEmitter` or `BkParticleSet` is a
//! number looked up in a table, never reused, so a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and
//! freeing twice is an error. A null handle is `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from
//! any thread; each call locks it.
//!
//! **Emitters in a set**: `bk_particle_set_emitter` gives a `BkEmitter` handle that refers to an emitter inside a set,
//! so every `bk_emitter_*` call works on it (move it, stop it, read its particles). Freeing that handle frees only
//! the handle. Once the emitter leaves the set (removed, or a one-shot that finished) or the set is freed, calls on it
//! are `BK_ERR_INVALID`.
//!
//! **Plain values**: `BkEmitterConfig` (fill with `bk_emitter_config_init`), `BkParticle`, `BkParticleStyle` and
//! `BkRng` are plain structs, checked on every call. Colours are `0xRRGGBBAA`.
//!
//! **Results** are 0 (`BK_OK`) or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, and lists as
//! `(array, cap, *count)`. A refused setting is `BK_ERR_INVALID` and leaves everything unchanged.

use crate::camera::Camera2D;
use crate::collide::Vec2;
use crate::ffi_camera::BkCamera;
use crate::ffi_collide::BkCollideGrid;
use crate::ffi_collide::{c, fail, invalid, list, lock, out, put, run, yes, BkVec2};
use crate::ffi_sprite::blend_mode;
use crate::ffi_tiles::text;
use crate::ffi_world::BkPhysicsWorld;
use crate::particles::{
    Collision, Emitter, EmitterConfig, Particle, ParticleError, ParticleSet, ParticleShape, ParticleSprite,
    ParticleStyle, PresetError, Space, SpawnShape, BK_MAX_COLOR_STOPS,
};
use crate::rng::Rng;
use crate::{copy_out, next_handle, Color, SpriteSheet, Surface, BK_ERR_HANDLE, BK_ERR_IO, BK_ERR_NULL, BK_OK};
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::{Arc, Mutex, MutexGuard};

/// `BkEmitterConfig.shape`: particles appear at the emitter's position.
pub const BK_SPAWN_POINT: u32 = 0;
/// `BkEmitterConfig.shape`: anywhere in a `shape_a` by `shape_b` rectangle centred on the emitter.
pub const BK_SPAWN_RECT: u32 = 1;
/// `BkEmitterConfig.shape`: anywhere in a disc of radius `shape_a`.
pub const BK_SPAWN_CIRCLE: u32 = 2;
/// `BkEmitterConfig.shape`: on the edge of a circle of radius `shape_a`.
pub const BK_SPAWN_RING: u32 = 3;
/// `BkEmitterConfig.shape`: on a line `shape_a` long through the emitter, along its angle.
pub const BK_SPAWN_LINE: u32 = 4;

/// `BkEmitterConfig.space`: live particles stay put in the world when the emitter moves (the default).
pub const BK_SPACE_WORLD: u32 = 0;
/// `BkEmitterConfig.space`: live particles move along with the emitter.
pub const BK_SPACE_LOCAL: u32 = 1;

/// `BkEmitterConfig.collision`: particles pass through everything (the default).
pub const BK_COLLISION_OFF: u32 = 0;
/// `BkEmitterConfig.collision`: particles are removed when they hit a shape in `bk_emitter_update_grid` and friends.
pub const BK_COLLISION_DIE: u32 = 1;
/// `BkEmitterConfig.collision`: particles bounce off shapes, keeping `restitution` of the speed into the surface and
/// losing `friction` of the speed along it.
pub const BK_COLLISION_BOUNCE: u32 = 2;

/// `BkParticleStyle.shape`: solid particles are squares `size` pixels across (the default).
pub const BK_PARTICLE_SQUARE: u32 = 0;
/// `BkParticleStyle.shape`: solid particles are discs `size` pixels across.
pub const BK_PARTICLE_DISC: u32 = 1;

/// A `(min, max)` pair: each particle draws its own value between them. `min` must not be above `max`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkParticleRange {
    /// The smallest value.
    pub min: f32,
    /// The largest value.
    pub max: f32,
}

/// How an emitter makes particles. Fill it with `bk_emitter_config_init`, then change what you need; every call that
/// takes one checks it (see `bk_emitter_config_validate`) and refuses it with `BK_ERR_INVALID`. The limits are those
/// of the Rust `EmitterConfig`: `BK_MAX_PARTICLE_VALUE` for sizes, speeds and rates, `BK_MAX_PARTICLE_LIFE` seconds
/// for times, `BK_MAX_PARTICLES` for counts.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BkEmitterConfig {
    /// `BK_SPAWN_*`: where particles appear, turned by the emitter's angle.
    pub shape: u32,
    /// The shape's size: a rectangle's width (`shape_b` its height), a circle's or ring's radius, a line's length.
    /// Unused values read back as 0.
    pub shape_a: f32,
    /// A rectangle's height (0 for the other shapes).
    pub shape_b: f32,
    /// Particles per second while emitting (fractions carry over).
    pub rate: f32,
    /// Particles made at once by `bk_emitter_start`.
    pub burst: u32,
    /// Seconds of emission after start, then it stops by itself; 0 emits until `bk_emitter_stop`.
    pub duration: f32,
    /// The most live particles, at least 1; new ones beyond it are dropped and counted.
    pub max_particles: u32,
    /// Seconds each particle lives (above 0).
    pub life: BkParticleRange,
    /// Starting speed in units per second.
    pub speed: BkParticleRange,
    /// The middle of the directions particles leave in, degrees clockwise from right, added to the emitter's angle.
    pub direction: f32,
    /// How wide the cone of directions is, 0 to 360 degrees.
    pub spread: f32,
    /// Acceleration in units per second per second (`y` positive pulls down).
    pub gravity: BkVec2,
    /// Each step multiplies speed by `1 - drag * dt` (never below 0).
    pub drag: f32,
    /// Size at birth and at the end of life (the side of a square, the diameter of a disc, a sprite's width).
    pub size_start: BkParticleRange,
    /// Size at the end of life.
    pub size_end: BkParticleRange,
    /// Turning speed in degrees per second, clockwise.
    pub spin: BkParticleRange,
    /// Starting rotation in degrees.
    pub rotation: BkParticleRange,
    /// Colour stops `0xRRGGBBAA`, spread evenly over a particle's life; only the first `color_count` are used.
    pub colors: [u32; BK_MAX_COLOR_STOPS],
    /// How many colour stops are used, 1 to `BK_MAX_COLOR_STOPS`.
    pub color_count: u32,
    /// `BK_SPACE_WORLD` or `BK_SPACE_LOCAL`.
    pub space: u32,
    /// `BK_COLLISION_OFF`, `BK_COLLISION_DIE` or `BK_COLLISION_BOUNCE`: what particles do when they meet a shape in
    /// `bk_emitter_update_grid` / `_world` (plain `bk_emitter_update` never collides).
    pub collision: u32,
    /// With `BK_COLLISION_BOUNCE`: how much of the speed into a surface comes back, 0 to 1 (0.5 by default).
    pub restitution: f32,
    /// With `BK_COLLISION_BOUNCE`: how much of the speed along a surface each bounce takes away, 0 to 1 (0 by
    /// default).
    pub friction: f32,
    /// Which layers particles collide with: a shape is hit only when its layer shares a bit with this mask
    /// (`0xFFFFFFFF`, every layer, by default; 0 collides with nothing).
    pub collision_mask: u32,
}

/// One live particle, as `bk_emitter_particles` reads it out (or as you pass it to `bk_surface_draw_particles`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkParticle {
    /// Where it is (world coordinates) and its velocity in units per second.
    pub pos: BkVec2,
    /// Its velocity in units per second.
    pub vel: BkVec2,
    /// Seconds since birth, and seconds it lives in all.
    pub age: f32,
    /// Seconds it lives in all.
    pub life: f32,
    /// Its size now.
    pub size: f32,
    /// Its rotation now, degrees clockwise, from 0 up to 360.
    pub angle: f32,
    /// Its colour now, `0xRRGGBBAA`.
    pub color: u32,
    /// Its size at birth and at death.
    pub size_start: f32,
    /// Its size at death.
    pub size_end: f32,
    /// Its turning speed, degrees per second.
    pub spin: f32,
}

/// How the particle drawing calls draw. Fill it with `bk_particle_style_init` (or pass `NULL` for solid squares,
/// alpha-blended). Without an image, particles are solid `shape`s in their colour; with one (an argument of the
/// drawing call), each is the image scaled to its size, turned by its angle and tinted by its colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BkParticleStyle {
    /// `BK_PARTICLE_SQUARE` or `BK_PARTICLE_DISC` (ignored with an image).
    pub shape: u32,
    /// `BK_BLEND_ALPHA` or `BK_BLEND_ADD`.
    pub blend: u32,
    /// Where the frames are in the image (filled by `bk_sprite_sheet_init`); `NULL` draws the whole image.
    pub sheet: *const SpriteSheet,
    /// With a sheet: the first frame, and how many frames from it play once over each particle's life (0 counts as
    /// 1).
    pub first: u32,
    /// How many frames play over each particle's life.
    pub frames: u32,
}

/// A seeded random number generator: a plain value (copy it to replay the same numbers). Fill it with
/// `bk_rng_init`; the same seed gives the same numbers in Rust, C and Python.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkRng {
    /// The generator's state (any value; `bk_rng_init` sets it from a seed).
    pub state: u32,
}

/// An emitter of particles (or a view of one inside a particle set).
#[allow(dead_code)]
pub struct BkEmitter {
    _private: [u8; 0],
}

/// A set of emitters, updated and drawn together.
#[allow(dead_code)]
pub struct BkParticleSet {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

#[derive(Clone)]
enum Slot {
    Own(Arc<Mutex<Emitter>>),
    /// An emitter inside a set: the set's handle number and the emitter's id.
    InSet(usize, u32),
}

type Emitters = HashMap<usize, Slot>;
type Sets = HashMap<usize, Arc<Mutex<ParticleSet>>>;
static EMITTERS: Mutex<Option<Emitters>> = Mutex::new(None);
static SETS: Mutex<Option<Sets>> = Mutex::new(None);

fn emitters<R>(f: impl FnOnce(&mut Emitters) -> R) -> R {
    f(lock(&EMITTERS).get_or_insert_with(HashMap::new))
}

fn sets<R>(f: impl FnOnce(&mut Sets) -> R) -> R {
    f(lock(&SETS).get_or_insert_with(HashMap::new))
}

pub(crate) fn find_set(h: *const BkParticleSet) -> Result<Arc<Mutex<ParticleSet>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the particle set handle is null"));
    }
    sets(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(
            BK_ERR_HANDLE,
            "that is not a live particle set handle: it was freed already, never made, or is another kind",
        )
    })
}

fn find_emitter(h: *const BkEmitter) -> Result<Slot, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the emitter handle is null"));
    }
    emitters(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live emitter handle: it was freed already, never made, or is another kind")
    })
}

/// Runs `f` on the emitter behind `h` (locked: the emitter, or the set it is in).
fn on_emitter<R>(h: *const BkEmitter, f: impl FnOnce(&mut Emitter) -> Result<R, i32>) -> Result<R, i32> {
    match find_emitter(h)? {
        Slot::Own(e) => f(&mut lock(&e)),
        Slot::InSet(set, id) => {
            let s = sets(|t| t.get(&set).cloned()).ok_or_else(|| invalid("this emitter's particle set was freed"))?;
            let mut s = lock(&s);
            let e = s.get_mut(id).ok_or_else(|| {
                invalid(format!("emitter {id} is no longer in its particle set (removed, or a finished one-shot)"))
            })?;
            f(e)
        }
    }
}

fn with(h: *const BkEmitter, f: impl FnOnce(&mut Emitter) -> Result<i32, i32>) -> i32 {
    run(|| on_emitter(h, f))
}

fn with_set(h: *const BkParticleSet, f: impl FnOnce(&mut ParticleSet) -> Result<i32, i32>) -> i32 {
    run(|| {
        let s = find_set(h)?;
        let mut s = lock(&s);
        f(&mut s)
    })
}

fn particle_error(e: ParticleError) -> i32 {
    invalid(e.to_string())
}

fn done(r: Result<(), ParticleError>) -> Result<i32, i32> {
    r.map(|()| BK_OK).map_err(particle_error)
}

fn range(r: BkParticleRange) -> (f32, f32) {
    (r.min, r.max)
}

fn c_range(r: (f32, f32)) -> BkParticleRange {
    BkParticleRange { min: r.0, max: r.1 }
}

/// The Rust config for a C one, checked (`BK_ERR_INVALID` with a message naming the problem).
pub(crate) fn config(c: &BkEmitterConfig) -> Result<EmitterConfig, i32> {
    let shape = match c.shape {
        BK_SPAWN_POINT => SpawnShape::Point,
        BK_SPAWN_RECT => SpawnShape::Rect { w: c.shape_a, h: c.shape_b },
        BK_SPAWN_CIRCLE => SpawnShape::Circle { r: c.shape_a },
        BK_SPAWN_RING => SpawnShape::Ring { r: c.shape_a },
        BK_SPAWN_LINE => SpawnShape::Line { len: c.shape_a },
        s => return Err(invalid(format!("unknown spawn shape {s} (use a BK_SPAWN_* value)"))),
    };
    let space = match c.space {
        BK_SPACE_WORLD => Space::World,
        BK_SPACE_LOCAL => Space::Local,
        s => return Err(invalid(format!("unknown space {s} (use BK_SPACE_WORLD or BK_SPACE_LOCAL)"))),
    };
    let collision = match c.collision {
        BK_COLLISION_OFF => Collision::Off,
        BK_COLLISION_DIE => Collision::Die,
        BK_COLLISION_BOUNCE => Collision::Bounce,
        v => return Err(invalid(format!("unknown collision {v} (use a BK_COLLISION_* value)"))),
    };
    if !(1..=BK_MAX_COLOR_STOPS as u32).contains(&c.color_count) {
        return Err(invalid(format!("color_count must be 1 to {BK_MAX_COLOR_STOPS}, not {}", c.color_count)));
    }
    let cfg = EmitterConfig {
        shape,
        rate: c.rate,
        burst: c.burst,
        duration: c.duration,
        max_particles: c.max_particles,
        life: range(c.life),
        speed: range(c.speed),
        direction: c.direction,
        spread: c.spread,
        gravity: Vec2::new(c.gravity.x, c.gravity.y),
        drag: c.drag,
        size_start: range(c.size_start),
        size_end: range(c.size_end),
        spin: range(c.spin),
        rotation: range(c.rotation),
        colors: c.colors.map(Color::from_u32),
        color_count: c.color_count as u8,
        space,
        collision,
        restitution: c.restitution,
        friction: c.friction,
        collision_mask: c.collision_mask,
    };
    cfg.validate().map_err(|_| {
        invalid("an emitter config value is not finite, out of range, or has min above max (see BkEmitterConfig)")
    })?;
    Ok(cfg)
}

/// The C config for a Rust one.
pub(crate) fn c_config(cfg: &EmitterConfig) -> BkEmitterConfig {
    let (shape, shape_a, shape_b) = match cfg.shape {
        SpawnShape::Point => (BK_SPAWN_POINT, 0.0, 0.0),
        SpawnShape::Rect { w, h } => (BK_SPAWN_RECT, w, h),
        SpawnShape::Circle { r } => (BK_SPAWN_CIRCLE, r, 0.0),
        SpawnShape::Ring { r } => (BK_SPAWN_RING, r, 0.0),
        SpawnShape::Line { len } => (BK_SPAWN_LINE, len, 0.0),
    };
    BkEmitterConfig {
        shape,
        shape_a,
        shape_b,
        rate: cfg.rate,
        burst: cfg.burst,
        duration: cfg.duration,
        max_particles: cfg.max_particles,
        life: c_range(cfg.life),
        speed: c_range(cfg.speed),
        direction: cfg.direction,
        spread: cfg.spread,
        gravity: c(cfg.gravity),
        drag: cfg.drag,
        size_start: c_range(cfg.size_start),
        size_end: c_range(cfg.size_end),
        spin: c_range(cfg.spin),
        rotation: c_range(cfg.rotation),
        colors: cfg.colors.map(Color::to_u32),
        color_count: cfg.color_count as u32,
        space: match cfg.space {
            Space::World => BK_SPACE_WORLD,
            Space::Local => BK_SPACE_LOCAL,
        },
        collision: match cfg.collision {
            Collision::Off => BK_COLLISION_OFF,
            Collision::Die => BK_COLLISION_DIE,
            Collision::Bounce => BK_COLLISION_BOUNCE,
        },
        restitution: cfg.restitution,
        friction: cfg.friction,
        collision_mask: cfg.collision_mask,
    }
}

pub(crate) fn c_particle(p: &Particle) -> BkParticle {
    BkParticle {
        pos: c(p.pos),
        vel: c(p.vel),
        age: p.age,
        life: p.life,
        size: p.size,
        angle: p.angle,
        color: p.color.to_u32(),
        size_start: p.size_start,
        size_end: p.size_end,
        spin: p.spin,
    }
}

pub(crate) fn particle(p: &BkParticle) -> Particle {
    Particle {
        pos: Vec2::new(p.pos.x, p.pos.y),
        vel: Vec2::new(p.vel.x, p.vel.y),
        age: p.age,
        life: p.life,
        size: p.size,
        angle: p.angle,
        color: Color::from_u32(p.color),
        size_start: p.size_start,
        size_end: p.size_end,
        spin: p.spin,
    }
}

fn config_arg(p: *const BkEmitterConfig) -> Result<EmitterConfig, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let c = unsafe { p.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the emitter config is null"))?;
    config(c)
}

fn finite_pos(p: BkVec2, what: &str) -> Result<Vec2, i32> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(Vec2::new(p.x, p.y))
    } else {
        Err(invalid(format!("the {what} must be finite")))
    }
}

fn new_emitter(e: Emitter, o: &mut *mut BkEmitter) -> i32 {
    let h = next_handle();
    emitters(|t| t.insert(h, Slot::Own(Arc::new(Mutex::new(e)))));
    *o = h as *mut BkEmitter;
    BK_OK
}

// ------------------------------------------------------------------ random numbers

/// Fills `*rng` to start from `seed` (every seed works, 0 included).
#[no_mangle]
pub unsafe extern "C" fn bk_rng_init(rng: *mut BkRng, seed: u32) -> i32 {
    run(|| {
        *out(rng, "the generator")? = BkRng { state: Rng::new(seed).state() };
        Ok(BK_OK)
    })
}

fn with_rng<T>(rng: *mut BkRng, value: *mut T, f: impl FnOnce(&mut Rng) -> T) -> i32 {
    run(|| {
        let g = out(rng, "the generator")?;
        let v = out(value, "the result")?;
        let mut r = Rng::new(g.state);
        *v = f(&mut r);
        g.state = r.state();
        Ok(BK_OK)
    })
}

/// Writes the next number, any `uint32_t`, to `*value`.
#[no_mangle]
pub unsafe extern "C" fn bk_rng_next_u32(rng: *mut BkRng, value: *mut u32) -> i32 {
    with_rng(rng, value, Rng::next_u32)
}

/// Writes the next number from 0 up to but not including 1, in steps of 2^-24, to `*value`.
#[no_mangle]
pub unsafe extern "C" fn bk_rng_next_f32(rng: *mut BkRng, value: *mut f32) -> i32 {
    with_rng(rng, value, Rng::next_f32)
}

/// Writes `a + (b - a) * next` (a number from `a` towards `b`, never reaching `b` unless rounding does) to `*value`.
/// `BK_ERR_INVALID` unless both are finite (the generator is not moved then).
#[no_mangle]
pub unsafe extern "C" fn bk_rng_range(rng: *mut BkRng, a: f32, b: f32, value: *mut f32) -> i32 {
    if !(a.is_finite() && b.is_finite()) {
        return invalid("the range ends must be finite");
    }
    with_rng(rng, value, |r| r.range(a, b))
}

/// Writes a whole number from 0 up to but not including `n` (0 when `n` is 0) to `*value`.
#[no_mangle]
pub unsafe extern "C" fn bk_rng_below(rng: *mut BkRng, n: u32, value: *mut u32) -> i32 {
    with_rng(rng, value, |r| r.below(n))
}

/// 1 with probability `p` (0 never, 1 always), else 0. `BK_ERR_INVALID` if `p` is NaN (the generator is not
/// moved then).
#[no_mangle]
pub unsafe extern "C" fn bk_rng_chance(rng: *mut BkRng, p: f32) -> i32 {
    if p.is_nan() {
        return invalid("the probability is NaN");
    }
    let mut hit = false;
    match with_rng(rng, &mut hit, |r| r.chance(p)) {
        BK_OK => yes(hit),
        e => e,
    }
}

// ------------------------------------------------------------------ configs and particles

/// Fills `*config` with the defaults: 10 white 4-unit particles a second from a point, going up at 50 units a second
/// for 1 second, at most 256.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_init(config: *mut BkEmitterConfig) -> i32 {
    run(|| {
        *out(config, "the config")? = c_config(&EmitterConfig::default());
        Ok(BK_OK)
    })
}

/// `BK_OK` if `*config` is a config every call accepts, else `BK_ERR_INVALID` with a message.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_validate(config: *const BkEmitterConfig) -> i32 {
    run(|| config_arg(config).map(|_| BK_OK))
}

/// Writes the colour at `t` of the way through a life (0 at birth, 1 at death; clamped) to `*color`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_color_at(config: *const BkEmitterConfig, t: f32, color: *mut u32) -> i32 {
    run(|| {
        let cfg = config_arg(config)?;
        *out(color, "the colour")? = cfg.color_at(t).to_u32();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ presets

/// The code for a preset error, with its message set; a parse error's line goes to `*line` (may be null).
fn preset_error(e: PresetError, line: *mut u32) -> i32 {
    match &e {
        PresetError::Parse { line: n, .. } => put(line, u32::try_from(*n).unwrap_or(u32::MAX)),
        PresetError::Io(_) => return fail(BK_ERR_IO, e.to_string()),
    }
    invalid(e.to_string())
}

/// The config as particle preset text (UTF-8, not zero-terminated; the format is in the C API guide): writes at most
/// `cap` bytes to `buf` (may be null when `cap` is 0) and the full length to `*len`. Call with a null buffer first
/// to learn the length. `BK_ERR_INVALID` if the config is not valid.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_to_text(
    config: *const BkEmitterConfig,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    run(|| {
        let cfg = config_arg(config)?;
        let n = out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        *n = unsafe { copy_out(&cfg.to_text(), buf, cap) };
        Ok(BK_OK)
    })
}

/// Reads a config from particle preset text (`len` bytes of UTF-8) into `*config`. `BK_ERR_INVALID` if the text is
/// wrong, with the line (from 1) written to `*line` (may be null) and the problem in the message; `*config` is then
/// unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_from_text(
    text: *const c_char,
    len: usize,
    line: *mut u32,
    config: *mut BkEmitterConfig,
) -> i32 {
    run(|| {
        let o = out(config, "the config")?;
        let t = self::text(text, len, "preset text")?;
        *o = c_config(&EmitterConfig::from_text(t).map_err(|e| preset_error(e, line))?);
        Ok(BK_OK)
    })
}

/// Reads a config from the particle preset file at `path` (`len` bytes of UTF-8) into `*config`. `BK_ERR_IO` if it
/// cannot be read, or `BK_ERR_INVALID` as for `bk_emitter_config_from_text`; `*config` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_load(
    path: *const c_char,
    len: usize,
    line: *mut u32,
    config: *mut BkEmitterConfig,
) -> i32 {
    run(|| {
        let o = out(config, "the config")?;
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        *o = c_config(&EmitterConfig::load(&p).map_err(|e| preset_error(e, line))?);
        Ok(BK_OK)
    })
}

/// Writes the config as particle preset text to the file at `path` (`len` bytes of UTF-8). `BK_ERR_INVALID` if the
/// config is not valid, `BK_ERR_IO` if the file cannot be written.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config_save(
    config: *const BkEmitterConfig,
    path: *const c_char,
    len: usize,
) -> i32 {
    run(|| {
        let cfg = config_arg(config)?;
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        cfg.save(&p).map_err(|e| preset_error(e, std::ptr::null_mut()))?;
        Ok(BK_OK)
    })
}

/// Writes how far through its life the particle is (`age / life`, from 0 up to 1) to `*progress`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_progress(particle: *const BkParticle, progress: *mut f32) -> i32 {
    run(|| {
        // SAFETY: the caller promises a null or readable pointer.
        let p = unsafe { particle.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the particle is null"))?;
        *out(progress, "the progress")? = self::particle(p).progress();
        Ok(BK_OK)
    })
}

/// Fills `*style` with the defaults: solid squares, alpha-blended, no sheet, frame 0, 1 frame.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_style_init(style: *mut BkParticleStyle) -> i32 {
    run(|| {
        *out(style, "the style")? = BkParticleStyle {
            shape: BK_PARTICLE_SQUARE,
            blend: crate::BK_BLEND_ALPHA,
            sheet: std::ptr::null(),
            first: 0,
            frames: 1,
        };
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ emitters

/// Makes a stopped emitter from `*config` at (0, 0) with angle 0, drawing its randomness from `seed`. Start it with
/// `bk_emitter_start`; free it with `bk_emitter_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_new(
    config: *const BkEmitterConfig,
    seed: u32,
    out_emitter: *mut *mut BkEmitter,
) -> i32 {
    run(|| {
        let o = out(out_emitter, "the new emitter")?;
        let cfg = config_arg(config)?;
        let e = Emitter::new(cfg, seed).map_err(particle_error)?;
        Ok(new_emitter(e, o))
    })
}

/// Frees the handle (for an emitter in a set, only the handle: the emitter stays in its set).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_free(emitter: *mut BkEmitter) -> i32 {
    if emitter.is_null() {
        return BK_OK;
    }
    run(|| match emitters(|t| t.remove(&(emitter as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live emitter handle: freed twice?")),
    })
}

/// Makes a new, separate emitter that is a copy of this one (particles, state and randomness included).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_clone(emitter: *const BkEmitter, out_emitter: *mut *mut BkEmitter) -> i32 {
    run(|| {
        let o = out(out_emitter, "the new emitter")?;
        let e = on_emitter(emitter, |e| Ok(e.clone()))?;
        Ok(new_emitter(e, o))
    })
}

/// Writes the emitter's config to `*config`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_config(emitter: *const BkEmitter, config: *mut BkEmitterConfig) -> i32 {
    with(emitter, |e| {
        *out(config, "the config")? = c_config(e.config());
        Ok(BK_OK)
    })
}

/// Changes the config; live particles keep the values they were born with but take the new gravity, drag and
/// colours. If `max_particles` shrinks below the live count, the oldest particles go.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_set_config(emitter: *mut BkEmitter, config: *const BkEmitterConfig) -> i32 {
    with(emitter, |e| {
        let cfg = config_arg(config)?;
        done(e.set_config(cfg))
    })
}

/// Writes where new particles appear to `*position`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_position(emitter: *const BkEmitter, position: *mut BkVec2) -> i32 {
    with(emitter, |e| {
        *out(position, "the position")? = c(e.position());
        Ok(BK_OK)
    })
}

/// Moves the emitter; with `BK_SPACE_LOCAL`, live particles move by the same amount.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_set_position(emitter: *mut BkEmitter, position: BkVec2) -> i32 {
    with(emitter, |e| {
        let p = finite_pos(position, "position")?;
        done(e.set_position(p))
    })
}

/// Writes the emitter's angle (degrees, clockwise) to `*degrees`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_angle(emitter: *const BkEmitter, degrees: *mut f32) -> i32 {
    with(emitter, |e| {
        *out(degrees, "the angle")? = e.angle();
        Ok(BK_OK)
    })
}

/// Turns the emitter: it turns the spawn shape and the direction of new particles (live ones keep going their way).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_set_angle(emitter: *mut BkEmitter, degrees: f32) -> i32 {
    with(emitter, |e| done(e.set_angle(degrees)))
}

/// Writes the generator's state to `*state`; `bk_emitter_set_rng_state` with it replays the same randomness.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_rng_state(emitter: *const BkEmitter, state: *mut u32) -> i32 {
    with(emitter, |e| {
        *out(state, "the state")? = e.rng_state();
        Ok(BK_OK)
    })
}

/// Puts the generator back to a state from `bk_emitter_rng_state` (or reseeds it with any number).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_set_rng_state(emitter: *mut BkEmitter, state: u32) -> i32 {
    with(emitter, |e| {
        e.set_rng_state(state);
        Ok(BK_OK)
    })
}

/// Begins emitting (again): makes `burst` particles now, then `rate` a second for `duration` seconds (or until
/// `bk_emitter_stop` when it is 0). Live particles stay.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_start(emitter: *mut BkEmitter) -> i32 {
    with(emitter, |e| {
        e.start();
        Ok(BK_OK)
    })
}

/// Stops making new particles; live ones play out.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_stop(emitter: *mut BkEmitter) -> i32 {
    with(emitter, |e| {
        e.stop();
        Ok(BK_OK)
    })
}

/// 1 if it is making particles (between start and stop or the end of `duration`), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_is_emitting(emitter: *const BkEmitter) -> i32 {
    with(emitter, |e| Ok(yes(e.is_emitting())))
}

/// 1 if it is stopped and has no particles left (a one-shot effect has finished), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_is_done(emitter: *const BkEmitter) -> i32 {
    with(emitter, |e| Ok(yes(e.is_done())))
}

/// Makes `n` particles now (whether or not it is emitting); those that do not fit are dropped.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_burst(emitter: *mut BkEmitter, n: u32) -> i32 {
    with(emitter, |e| {
        e.burst(n);
        Ok(BK_OK)
    })
}

/// Lets `dt` seconds pass: moves, ages and removes particles, then makes new ones. Negative, zero and non-finite
/// times are ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_update(emitter: *mut BkEmitter, dt: f32) -> i32 {
    with(emitter, |e| {
        e.update(dt);
        Ok(BK_OK)
    })
}

/// As `bk_emitter_update`, with particles colliding with the shapes in `grid` as the config's `collision` says:
/// each particle's move is cast as a segment through the grid (with `collision_mask`), so fast particles never pass
/// through thin walls; it dies or bounces at the first shape it meets. Feed tiles in with
/// `bk_tile_collider_sync_grid`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_update_grid(emitter: *mut BkEmitter, dt: f32, grid: *const BkCollideGrid) -> i32 {
    with(emitter, |e| {
        let g = crate::ffi_collide::find(grid)?;
        e.update_colliding(dt, &lock(&g));
        Ok(BK_OK)
    })
}

/// As `bk_emitter_update_grid`, colliding with the bodies of a physics world (static, kinematic and dynamic alike).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_update_world(
    emitter: *mut BkEmitter,
    dt: f32,
    world: *const BkPhysicsWorld,
) -> i32 {
    with(emitter, |e| {
        let w = crate::ffi_world::find(world)?;
        e.update_colliding(dt, lock(&w).grid());
        Ok(BK_OK)
    })
}

/// Writes how many times the emitter's particles have hit a shape (bounces and deaths) since it was made to `*hits`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_hits(emitter: *const BkEmitter, hits: *mut u64) -> i32 {
    with(emitter, |e| {
        *out(hits, "the hit count")? = e.hits();
        Ok(BK_OK)
    })
}

/// Writes the live particles, oldest first (the order to draw them in), to `(particles, cap, *count)`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_particles(
    emitter: *const BkEmitter,
    particles: *mut BkParticle,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(emitter, |e| {
        let ps: Vec<BkParticle> = e.particles().iter().take(cap).map(c_particle).collect();
        list(&ps, particles, cap, count)?;
        *out(count, "the count")? = e.count();
        Ok(BK_OK)
    })
}

/// Writes how many particles are live to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_count(emitter: *const BkEmitter, count: *mut usize) -> i32 {
    with(emitter, |e| {
        *out(count, "the count")? = e.count();
        Ok(BK_OK)
    })
}

/// Writes how many particles were not made because `max_particles` were live, since the emitter was made.
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_dropped(emitter: *const BkEmitter, dropped: *mut u64) -> i32 {
    with(emitter, |e| {
        *out(dropped, "the count")? = e.dropped();
        Ok(BK_OK)
    })
}

/// Removes every live particle (emission carries on if it was on).
#[no_mangle]
pub unsafe extern "C" fn bk_emitter_clear(emitter: *mut BkEmitter) -> i32 {
    with(emitter, |e| {
        e.clear();
        Ok(BK_OK)
    })
}

/// How many emitter handles are live, views of emitters in sets included (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_emitter_live_handles() -> usize {
    emitters(|t| t.len())
}

// ------------------------------------------------------------------ particle sets

/// Makes an empty particle set; the emitters it makes with `bk_particle_set_spawn` take seeds drawn from `seed`.
/// Free it with `bk_particle_set_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_new(seed: u32, out_set: *mut *mut BkParticleSet) -> i32 {
    run(|| {
        let o = out(out_set, "the new particle set")?;
        let h = next_handle();
        sets(|t| t.insert(h, Arc::new(Mutex::new(ParticleSet::new(seed)))));
        *o = h as *mut BkParticleSet;
        Ok(BK_OK)
    })
}

/// Frees the handle and every emitter in the set. Emitter handles from `bk_particle_set_emitter` stay live (free
/// them too) but their calls are `BK_ERR_INVALID` from now on.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_free(set: *mut BkParticleSet) -> i32 {
    if set.is_null() {
        return BK_OK;
    }
    run(|| match sets(|t| t.remove(&(set as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live particle set handle: freed twice?")),
    })
}

/// Adds a copy of `emitter` (particles, state and randomness included; your handle stays yours and unchanged). It
/// stays until `bk_particle_set_remove`. Writes its id (from 1) to `*id`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_add(set: *mut BkParticleSet, emitter: *const BkEmitter, id: *mut u32) -> i32 {
    run(|| {
        let o = out(id, "the id")?;
        let s = find_set(set)?;
        // Copied before the set is locked: `emitter` may be a view of an emitter in this very set.
        let e = on_emitter(emitter, |e| Ok(e.clone()))?;
        *o = lock(&s).add(e).map_err(particle_error)?;
        Ok(BK_OK)
    })
}

/// Makes an emitter from `*config` at `position` (seeded from the set), starts it, and removes it by itself once it
/// is done. Give it a `duration` (or stop it) or it never finishes. Writes its id to `*id`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_spawn(
    set: *mut BkParticleSet,
    config: *const BkEmitterConfig,
    position: BkVec2,
    id: *mut u32,
) -> i32 {
    with_set(set, |s| {
        let o = out(id, "the id")?;
        let cfg = config_arg(config)?;
        let p = finite_pos(position, "position")?;
        *o = s.spawn(cfg, p).map_err(particle_error)?;
        Ok(BK_OK)
    })
}

/// 1 and a new handle for the emitter with this id in `*out_emitter` (use it with every `bk_emitter_*` call; free it
/// with `bk_emitter_free`), or 0 and null if there is no such emitter.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_emitter(
    set: *const BkParticleSet,
    id: u32,
    out_emitter: *mut *mut BkEmitter,
) -> i32 {
    run(|| {
        let o = out(out_emitter, "the emitter")?;
        let s = find_set(set)?;
        if lock(&s).get(id).is_none() {
            *o = std::ptr::null_mut();
            return Ok(0);
        }
        let h = next_handle();
        emitters(|t| t.insert(h, Slot::InSet(set as usize, id)));
        *o = h as *mut BkEmitter;
        Ok(1)
    })
}

/// 1 if the set has an emitter with this id, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_contains(set: *const BkParticleSet, id: u32) -> i32 {
    with_set(set, |s| Ok(yes(s.get(id).is_some())))
}

/// 1 if the emitter was made by `bk_particle_set_spawn` and so removes itself when done, else 0 (also for no such id).
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_is_one_shot(set: *const BkParticleSet, id: u32) -> i32 {
    with_set(set, |s| Ok(yes(s.is_one_shot(id))))
}

/// Takes the emitter with this id out, particles and all: 1, with a new handle owning it in `*out_emitter` (which
/// may be null if you do not want it), or 0 if there is no such id.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_remove(
    set: *mut BkParticleSet,
    id: u32,
    out_emitter: *mut *mut BkEmitter,
) -> i32 {
    with_set(set, |s| {
        let Some(e) = s.remove(id) else {
            crate::ffi_collide::put(out_emitter, std::ptr::null_mut());
            return Ok(0);
        };
        // SAFETY: the caller promises a null or writable pointer.
        if let Some(o) = unsafe { out_emitter.as_mut() } {
            new_emitter(e, o);
        }
        Ok(1)
    })
}

/// Writes how many emitters are in the set to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_len(set: *const BkParticleSet, len: *mut usize) -> i32 {
    with_set(set, |s| {
        *out(len, "the length")? = s.len();
        Ok(BK_OK)
    })
}

/// Writes the emitters' ids, lowest first, to `(ids, cap, *count)`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_ids(
    set: *const BkParticleSet,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_set(set, |s| list(&s.ids().collect::<Vec<_>>(), ids, cap, count))
}

/// Writes every live particle (emitters lowest id first, each emitter's oldest first: the order to draw them in) to
/// `(particles, cap, *count)`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_particles(
    set: *const BkParticleSet,
    particles: *mut BkParticle,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_set(set, |s| {
        let ps: Vec<BkParticle> = s.particles().take(cap).map(c_particle).collect();
        list(&ps, particles, cap, count)?;
        *out(count, "the count")? = s.particle_count();
        Ok(BK_OK)
    })
}

/// Writes how many particles are live over all emitters to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_particle_count(set: *const BkParticleSet, count: *mut usize) -> i32 {
    with_set(set, |s| {
        *out(count, "the count")? = s.particle_count();
        Ok(BK_OK)
    })
}

/// Removes every emitter. Ids are still never reused.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_clear(set: *mut BkParticleSet) -> i32 {
    with_set(set, |s| {
        s.clear();
        Ok(BK_OK)
    })
}

/// Updates every emitter (lowest id first), then removes one-shot emitters that are done. Negative, zero and
/// non-finite times are ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_update(set: *mut BkParticleSet, dt: f32) -> i32 {
    with_set(set, |s| {
        s.update(dt);
        Ok(BK_OK)
    })
}

/// As `bk_particle_set_update`, with every emitter's particles colliding with `grid` (see `bk_emitter_update_grid`).
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_update_grid(
    set: *mut BkParticleSet,
    dt: f32,
    grid: *const BkCollideGrid,
) -> i32 {
    with_set(set, |s| {
        let g = crate::ffi_collide::find(grid)?;
        s.update_colliding(dt, &lock(&g));
        Ok(BK_OK)
    })
}

/// As `bk_particle_set_update_grid`, colliding with the bodies of a physics world.
#[no_mangle]
pub unsafe extern "C" fn bk_particle_set_update_world(
    set: *mut BkParticleSet,
    dt: f32,
    world: *const BkPhysicsWorld,
) -> i32 {
    with_set(set, |s| {
        let w = crate::ffi_world::find(world)?;
        s.update_colliding(dt, lock(&w).grid());
        Ok(BK_OK)
    })
}

/// How many particle set handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_particle_set_live_handles() -> usize {
    sets(|t| t.len())
}

// ------------------------------------------------------------------ drawing

/// What to draw: a C list, an emitter or a set.
enum Source {
    List(*const BkParticle, usize),
    Emitter(*const BkEmitter),
    Set(*const BkParticleSet),
}

/// The checked parts of a C style: shape, blend, and the sheet (copied) if any.
struct Style {
    shape: ParticleShape,
    blend: crate::BlendMode,
    sheet: Option<SpriteSheet>,
    first: u32,
    frames: u32,
}

fn style_arg(p: *const BkParticleStyle) -> Result<Style, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(s) = (unsafe { p.as_ref() }) else {
        return Ok(Style {
            shape: ParticleShape::Square,
            blend: crate::BlendMode::Alpha,
            sheet: None,
            first: 0,
            frames: 1,
        });
    };
    let shape = match s.shape {
        BK_PARTICLE_SQUARE => ParticleShape::Square,
        BK_PARTICLE_DISC => ParticleShape::Disc,
        k => return Err(invalid(format!("unknown particle shape {k} (use BK_PARTICLE_SQUARE or BK_PARTICLE_DISC)"))),
    };
    let blend = blend_mode(s.blend)?;
    // SAFETY: as above.
    let sheet = match unsafe { s.sheet.as_ref() } {
        None => None,
        Some(sh) if sh.frame_w == 0 || sh.frame_h == 0 => {
            return Err(invalid("a sprite sheet's frames must be at least 1 x 1 (fill it with bk_sprite_sheet_init)"))
        }
        Some(sh) => Some(*sh),
    };
    Ok(Style { shape, blend, sheet, first: s.first, frames: s.frames })
}

impl Style {
    fn rust<'a, I>(&'a self, image: Option<&'a I>) -> ParticleStyle<'a, I> {
        let sprite = image.map(|image| ParticleSprite {
            image,
            sheet: self.sheet.as_ref(),
            first: self.first,
            frames: self.frames,
        });
        ParticleStyle { sprite, shape: self.shape, blend: self.blend }
    }
}

/// Draws particles (in draw order) seen through an optional camera.
type Drawer<'f> = dyn FnMut(&mut dyn Iterator<Item = &Particle>, Option<&Camera2D>) + 'f;

/// Locks the camera (if any) and the source, and hands `f` the particles in draw order.
fn draw_source(source: Source, camera: *const BkCamera, f: &mut Drawer<'_>) -> Result<i32, i32> {
    let cam = if camera.is_null() { None } else { Some(crate::ffi_camera::find(camera)?) };
    let cam_guard: Option<MutexGuard<'_, Camera2D>> = cam.as_ref().map(|c| lock(c));
    let cam = cam_guard.as_deref();
    match source {
        Source::List(p, n) => {
            if p.is_null() && n > 0 {
                return Err(fail(BK_ERR_NULL, "the particle array is null"));
            }
            if n > isize::MAX as usize / std::mem::size_of::<BkParticle>() {
                return Err(invalid("the particle count is too big"));
            }
            let items: &[BkParticle] = if n == 0 {
                &[]
            } else {
                // SAFETY: the caller promises `n` readable particles at a non-null `p`.
                unsafe { std::slice::from_raw_parts(p, n) }
            };
            let ps: Vec<Particle> = items.iter().map(particle).collect();
            f(&mut ps.iter(), cam);
        }
        Source::Emitter(e) => on_emitter(e, |e| {
            f(&mut e.particles().iter(), cam);
            Ok(())
        })?,
        Source::Set(s) => {
            let s = find_set(s)?;
            let s = lock(&s);
            f(&mut s.particles(), cam);
        }
    }
    Ok(BK_OK)
}

fn draw_on_surface(
    dst: *mut Surface,
    source: Source,
    style: *const BkParticleStyle,
    image: *const Surface,
    camera: *const BkCamera,
) -> i32 {
    run(|| {
        let st = style_arg(style)?;
        if image.is_null() {
            let rs = st.rust(None);
            crate::with_surface(dst, |d| draw_source(source, camera, &mut |ps, cam| d.draw_particles(ps, &rs, cam)))?
        } else {
            crate::SURFACES.with2(dst as usize, image as usize, "a surface cannot be drawn onto itself", |d, img| {
                let rs = st.rust(Some(&*img));
                draw_source(source, camera, &mut |ps, cam| d.draw_particles(ps, &rs, cam))
            })?
        }
    })
}

/// Draws `count` particles from `particles` in order onto `dst` in `*style` (`NULL` for solid squares), as solid
/// shapes or, if `image` is not null, as that image (or frames of `style->sheet`) scaled, turned and tinted. Seen
/// through `camera` if it is not null (world coordinates, drawing kept inside its viewport), else at the particles'
/// positions as pixels. `BK_ERR_INVALID` if `dst` and `image` are the same surface.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_draw_particles(
    dst: *mut Surface,
    particles: *const BkParticle,
    count: usize,
    style: *const BkParticleStyle,
    image: *const Surface,
    camera: *const BkCamera,
) -> i32 {
    draw_on_surface(dst, Source::List(particles, count), style, image, camera)
}

/// Draws the emitter's particles, oldest first, as `bk_surface_draw_particles` does (without copying them out).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_draw_emitter(
    dst: *mut Surface,
    emitter: *const BkEmitter,
    style: *const BkParticleStyle,
    image: *const Surface,
    camera: *const BkCamera,
) -> i32 {
    draw_on_surface(dst, Source::Emitter(emitter), style, image, camera)
}

/// Draws every particle of the set in draw order, as `bk_surface_draw_particles` does.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_draw_particle_set(
    dst: *mut Surface,
    set: *const BkParticleSet,
    style: *const BkParticleStyle,
    image: *const Surface,
    camera: *const BkCamera,
) -> i32 {
    draw_on_surface(dst, Source::Set(set), style, image, camera)
}

#[cfg(feature = "gpu")]
fn draw_on_canvas(
    canvas: *mut crate::gpu::Canvas,
    source: Source,
    style: *const BkParticleStyle,
    image: *const crate::gpu::GpuImage,
    camera: *const BkCamera,
) -> i32 {
    run(|| {
        let st = style_arg(style)?;
        crate::ffi_gpu::with_canvas(canvas, |canvas| {
            let go = |image: Option<&crate::gpu::GpuImage>| {
                if let Some(img) = image {
                    if !Arc::ptr_eq(img.context(), canvas.context()) {
                        return Err(invalid("the image and the canvas belong to different GPU contexts"));
                    }
                }
                let rs = st.rust(image);
                draw_source(source, camera, &mut |ps, cam| canvas.draw_particles(ps, &rs, cam))
            };
            if image.is_null() {
                go(None)
            } else {
                crate::ffi_gpu::GPU_IMAGES.with(image as usize, |img| go(Some(img)))?
            }
        })?
    })
}

/// Draws particles from a list onto the canvas as `bk_surface_draw_particles` does (the same pixels, within 2 per
/// channel), in one batch. The image and the canvas must belong to the same context (`BK_ERR_INVALID` otherwise).
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_draw_particles(
    canvas: *mut crate::gpu::Canvas,
    particles: *const BkParticle,
    count: usize,
    style: *const BkParticleStyle,
    image: *const crate::gpu::GpuImage,
    camera: *const BkCamera,
) -> i32 {
    draw_on_canvas(canvas, Source::List(particles, count), style, image, camera)
}

/// Draws the emitter's particles onto the canvas, as `bk_gpu_canvas_draw_particles` does.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_draw_emitter(
    canvas: *mut crate::gpu::Canvas,
    emitter: *const BkEmitter,
    style: *const BkParticleStyle,
    image: *const crate::gpu::GpuImage,
    camera: *const BkCamera,
) -> i32 {
    draw_on_canvas(canvas, Source::Emitter(emitter), style, image, camera)
}

/// Draws every particle of the set onto the canvas, as `bk_gpu_canvas_draw_particles` does.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_draw_particle_set(
    canvas: *mut crate::gpu::Canvas,
    set: *const BkParticleSet,
    style: *const BkParticleStyle,
    image: *const crate::gpu::GpuImage,
    camera: *const BkCamera,
) -> i32 {
    draw_on_canvas(canvas, Source::Set(set), style, image, camera)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let cfg = EmitterConfig::default();
        assert_eq!(config(&c_config(&cfg)).unwrap(), cfg);
    }
}
