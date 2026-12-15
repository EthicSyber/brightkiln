//! C interface to the rigid-body world (see `collide/world.rs` for how it behaves).
//!
//! **World handles** follow the grid's rules: a `BkPhysicsWorld` is a number looked up in a table, never reused, so a
//! freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Bodies** are named by ids (`uint32_t`) that count up from 1 and are never reused; 0 is never an id. A body's id is
//! also its shape's id in the world's grid. An id that names no body is not an error: the calls about one body answer 0
//! for it, and so do calls that do not apply to its kind (a velocity for a static body, an impulse for a kinematic
//! one). A value that is not finite (or a negative restitution, friction, gravity scale, or a mass that is not above
//! 0) is `BK_ERR_INVALID`.
//!
//! **Results** are as for the grid: 0 or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, and lists as
//! `(array, cap, *count)`.

use crate::collide::{BodyContact, BodyDef, BodyId, BodyKind, ContactEvent, Shape, ShapeId, World, WorldError};
use crate::ffi_collide::{
    c, cast_hit, contact, fail, filter, finite, from_shape, ids, invalid, list, lock, out, put, ray_hit, run,
    shape_arg, slide_hit, slide_options, slide_result, to_shape, yes, BkCollideCastHit, BkCollideContact,
    BkCollideRayHit, BkCollideShape, BkSlideHit, BkSlideOptions, BkSlideResult, BkVec2,
};
use crate::{next_handle, BK_ERR_HANDLE, BK_ERR_NULL, BK_OK};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Never moves on its own and is never pushed (level geometry).
pub const BK_BODY_STATIC: u32 = 0;
/// Moves by its velocity, pushes dynamic bodies and is not pushed back (moving platforms, a character you move).
pub const BK_BODY_KINEMATIC: u32 = 1;
/// Falls, bounces and is pushed.
pub const BK_BODY_DYNAMIC: u32 = 2;

/// Setting of `bk_physics_world_update_settings` (a bit of its `which`): `gravity`.
pub const BK_PHYSICS_SET_GRAVITY: u32 = 1;
/// `fixed_step`.
pub const BK_PHYSICS_SET_FIXED_STEP: u32 = 2;
/// `max_substeps`.
pub const BK_PHYSICS_SET_MAX_SUBSTEPS: u32 = 4;
/// `iterations`.
pub const BK_PHYSICS_SET_ITERATIONS: u32 = 8;
/// `bounce_threshold`.
pub const BK_PHYSICS_SET_BOUNCE_THRESHOLD: u32 = 16;
/// Every setting (`bk_physics_world_set_settings`).
pub const BK_PHYSICS_SET_ALL: u32 = 31;

/// What `bk_physics_world_add` makes; `bk_body_def_defaults` fills in the defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkBodyDef {
    /// A `BK_BODY_*`.
    pub kind: u32,
    /// The body's shape.
    pub shape: BkCollideShape,
    /// Starting velocity, in units per second. Default zero.
    pub velocity: BkVec2,
    /// Mass of a dynamic body; 0 (the default) means `density` times the shape's area (a dynamic segment needs one).
    pub mass: f32,
    /// Mass per square unit, used when `mass` is 0. Default 1.
    pub density: f32,
    /// Bounciness, 0 (none, the default) to 1.
    pub restitution: f32,
    /// Friction, 0 for ice. Default 0.5.
    pub friction: f32,
    /// How much of the world's gravity the body feels. Default 1.
    pub gravity_scale: f32,
    /// Layers the body is on. Default `BK_COLLIDE_DEFAULT_LAYER`.
    pub layer: u32,
    /// Layers it collides with. Default `BK_COLLIDE_ALL_LAYERS`.
    pub mask: u32,
    /// Nonzero: overlaps are reported but nothing is pushed. Default 0.
    pub sensor: u32,
    /// A number of yours. Default 0.
    pub user_data: u64,
}

/// A world's settings (`bk_physics_world_settings`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkPhysicsSettings {
    /// Units per second squared. Default (0, 980); finite.
    pub gravity: BkVec2,
    /// Seconds per fixed step. Default 1/60; finite, above 0.
    pub fixed_step: f32,
    /// The most fixed steps one `bk_physics_world_step` runs (time beyond that is dropped). Default 8; 0 counts as 1.
    pub max_substeps: u32,
    /// Solver passes per fixed step. Default 8; 0 counts as 1.
    pub iterations: u32,
    /// The closing speed below which bodies do not bounce. Default 20; finite, not negative.
    pub bounce_threshold: f32,
}

/// Two bodies touching in the last fixed step, `a < b`, normal from `a` to `b`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkBodyContact {
    /// The first body's id.
    pub a: u32,
    /// The second body's id.
    pub b: u32,
    /// How they meet.
    pub contact: BkCollideContact,
    /// 1 if one of them is a sensor (then nothing was pushed).
    pub sensor: u32,
    /// The impulse pushing them apart along the normal in that step (0 for sensors).
    pub normal_impulse: f32,
    /// The friction impulse along the normal turned a quarter turn clockwise (0 for sensors).
    pub tangent_impulse: f32,
}

/// Two bodies starting (`begin` 1) or stopping (`begin` 0) touching, `a < b`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkContactEvent {
    /// The first body's id.
    pub a: u32,
    /// The second body's id.
    pub b: u32,
    /// 1 when they start touching, 0 when they stop.
    pub begin: u32,
}

/// A world of rigid bodies.
#[allow(dead_code)]
pub struct BkPhysicsWorld {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

type Table = HashMap<usize, Arc<Mutex<World>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

/// Whether `h` is a live world handle, without setting an error.
pub(crate) fn live(h: usize) -> bool {
    table(|t| t.contains_key(&h))
}

pub(crate) fn find(h: *const BkPhysicsWorld) -> Result<Arc<Mutex<World>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the world handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live world handle: it was freed already, never made, or is another kind")
    })
}

fn with(h: *const BkPhysicsWorld, f: impl FnOnce(&mut World) -> Result<i32, i32>) -> i32 {
    run(|| {
        let w = find(h)?;
        let mut w = lock(&w);
        f(&mut w)
    })
}

fn world_error(e: WorldError) -> i32 {
    invalid(e.to_string())
}

fn kind_from(k: u32) -> Result<BodyKind, i32> {
    match k {
        BK_BODY_STATIC => Ok(BodyKind::Static),
        BK_BODY_KINEMATIC => Ok(BodyKind::Kinematic),
        BK_BODY_DYNAMIC => Ok(BodyKind::Dynamic),
        k => Err(invalid(format!("{k} is not a body kind (BK_BODY_*)"))),
    }
}

fn kind_to(k: BodyKind) -> u32 {
    match k {
        BodyKind::Static => BK_BODY_STATIC,
        BodyKind::Kinematic => BK_BODY_KINEMATIC,
        BodyKind::Dynamic => BK_BODY_DYNAMIC,
    }
}

/// Checks a value that must be finite and not negative.
fn amount(x: f32, what: &str) -> Result<f32, i32> {
    if x.is_finite() && x >= 0.0 {
        Ok(x)
    } else {
        Err(invalid(format!("the {what} must be a finite number, not negative")))
    }
}

fn id(n: u32) -> BodyId {
    ShapeId(n)
}

/// Writes `got` to `*p` (may be null): 1, or 0 if there is none.
fn answer<T>(got: Option<T>, p: *mut T) -> Result<i32, i32> {
    Ok(match got {
        Some(x) => {
            put(p, x);
            1
        }
        None => 0,
    })
}

fn body_contact(k: &BodyContact) -> BkBodyContact {
    BkBodyContact {
        a: k.a.get(),
        b: k.b.get(),
        contact: contact(&k.contact),
        sensor: u32::from(k.sensor),
        normal_impulse: k.normal_impulse,
        tangent_impulse: k.tangent_impulse,
    }
}

fn event(e: &ContactEvent) -> BkContactEvent {
    BkContactEvent { a: e.a.get(), b: e.b.get(), begin: u32::from(e.begin) }
}

// ------------------------------------------------------------------ body definitions

/// Fills `*def` with a body of kind `kind` (a `BK_BODY_*`) and shape `*shape` (checked), with the other defaults:
/// zero velocity, mass 0 (from density 1), restitution 0, friction 0.5, gravity scale 1, the default layer, every layer
/// in the mask, not a sensor, user data 0.
#[no_mangle]
pub unsafe extern "C" fn bk_body_def_defaults(def: *mut BkBodyDef, kind: u32, shape: *const BkCollideShape) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?;
        let k = kind_from(kind)?;
        let o = out(def, "the body definition")?;
        let d = BodyDef::new(k, s);
        *o = BkBodyDef {
            kind,
            shape: from_shape(&d.shape),
            velocity: c(d.velocity),
            mass: d.mass,
            density: d.density,
            restitution: d.restitution,
            friction: d.friction,
            gravity_scale: d.gravity_scale,
            layer: d.layer,
            mask: d.mask,
            sensor: u32::from(d.sensor),
            user_data: d.user_data,
        };
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the world

/// Makes an empty world whose grid has cells `cell_size` wide (finite, above 0), with the default settings. Free with
/// `bk_physics_world_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_new(cell_size: f32, out_world: *mut *mut BkPhysicsWorld) -> i32 {
    run(|| {
        let o = out(out_world, "the new world")?;
        let w = World::new(cell_size).map_err(world_error)?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(w))));
        *o = h as *mut BkPhysicsWorld;
        Ok(BK_OK)
    })
}

/// Frees the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_free(w: *mut BkPhysicsWorld) -> i32 {
    if w.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(w as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live world handle: freed twice?")),
    })
}

/// Writes the world's settings to `*settings`.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_settings(w: *const BkPhysicsWorld, settings: *mut BkPhysicsSettings) -> i32 {
    with(w, |w| {
        *out(settings, "the settings")? = BkPhysicsSettings {
            gravity: c(w.gravity()),
            fixed_step: w.fixed_step(),
            max_substeps: w.max_substeps(),
            iterations: w.iterations(),
            bounce_threshold: w.bounce_threshold(),
        };
        Ok(BK_OK)
    })
}

/// Changes all the world's settings at once (none of them if any is invalid). Changing the fixed step keeps the time
/// saved up.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_settings(
    w: *mut BkPhysicsWorld,
    settings: *const BkPhysicsSettings,
) -> i32 {
    update_settings(w, settings, BK_PHYSICS_SET_ALL)
}

/// Changes only the settings that `which` names (`BK_PHYSICS_SET_*` bits) from `*settings`, under the world's
/// lock, so calls from several threads changing different settings never lose one (none of them change if a
/// named one is invalid or `which` has an unknown bit). Changing the fixed step keeps the time saved up.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_update_settings(
    w: *mut BkPhysicsWorld,
    settings: *const BkPhysicsSettings,
    which: u32,
) -> i32 {
    update_settings(w, settings, which)
}

fn update_settings(w: *mut BkPhysicsWorld, settings: *const BkPhysicsSettings, which: u32) -> i32 {
    with(w, |w| {
        // SAFETY: the caller promises a non-null pointer to readable settings.
        let s = unsafe { settings.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the settings are null"))?;
        if which & !BK_PHYSICS_SET_ALL != 0 {
            return Err(invalid(format!("unknown physics settings {which:#x} (BK_PHYSICS_SET_*)")));
        }
        let has = |bit: u32| which & bit != 0;
        let gravity = if has(BK_PHYSICS_SET_GRAVITY) { finite(s.gravity, "gravity")? } else { w.gravity() };
        let step = if has(BK_PHYSICS_SET_FIXED_STEP) { s.fixed_step } else { w.fixed_step() };
        if !step.is_finite() || step <= 0.0 {
            return Err(invalid("the fixed step must be a finite number above 0"));
        }
        let threshold = if has(BK_PHYSICS_SET_BOUNCE_THRESHOLD) {
            amount(s.bounce_threshold, "bounce threshold")?
        } else {
            w.bounce_threshold()
        };
        // Checked above, so none of these refuses (the unnamed ones are set to what they are).
        if !(w.set_gravity(gravity) && w.set_fixed_step(step) && w.set_bounce_threshold(threshold)) {
            return Err(invalid("a setting is out of range"));
        }
        if has(BK_PHYSICS_SET_MAX_SUBSTEPS) {
            w.set_max_substeps(s.max_substeps.max(1));
        }
        if has(BK_PHYSICS_SET_ITERATIONS) {
            w.set_iterations(s.iterations.max(1));
        }
        Ok(BK_OK)
    })
}

/// Sets the gravity (finite), in units per second squared.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_gravity(w: *mut BkPhysicsWorld, gravity: BkVec2) -> i32 {
    with(w, |w| {
        let g = finite(gravity, "gravity")?;
        w.set_gravity(g);
        Ok(BK_OK)
    })
}

/// Adds a body as `*def` describes, and writes its new id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_add(w: *mut BkPhysicsWorld, def: *const BkBodyDef, id: *mut u32) -> i32 {
    with(w, |w| {
        if def.is_null() {
            return Err(fail(BK_ERR_NULL, "the body definition is null"));
        }
        // SAFETY: checked non-null above; the caller promises it is readable. Copied, as it may alias `id`.
        let d = unsafe { std::ptr::read(def) };
        let mut b = BodyDef::new(kind_from(d.kind)?, to_shape(&d.shape)?);
        b.velocity = finite(d.velocity, "velocity")?;
        b.mass = d.mass;
        b.density = d.density;
        b.restitution = d.restitution;
        b.friction = d.friction;
        b.gravity_scale = d.gravity_scale;
        b.layer = d.layer;
        b.mask = d.mask;
        b.sensor = d.sensor != 0;
        b.user_data = d.user_data;
        put(id, w.add(&b).map_err(world_error)?.get());
        Ok(BK_OK)
    })
}

/// Takes the body with id `id` out of the world, writing its shape to `*shape` (may be null): 1, or 0 if there is no
/// such body. No end event is reported for its contacts.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_remove(w: *mut BkPhysicsWorld, id: u32, shape: *mut BkCollideShape) -> i32 {
    with(w, |w| answer(w.remove(self::id(id)).map(|s| from_shape(&s)), shape))
}

/// Removes every body (ids keep counting up).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_clear(w: *mut BkPhysicsWorld) -> i32 {
    with(w, |w| {
        w.clear();
        Ok(BK_OK)
    })
}

/// 1 if the world holds a body with id `id`, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_contains(w: *const BkPhysicsWorld, id: u32) -> i32 {
    with(w, |w| Ok(yes(w.contains(self::id(id)))))
}

/// Writes how many bodies the world holds to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_len(w: *const BkPhysicsWorld, len: *mut usize) -> i32 {
    with(w, |w| {
        *out(len, "the length")? = w.len();
        Ok(BK_OK)
    })
}

/// The ids of every body, in order (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_ids(
    w: *const BkPhysicsWorld,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| list(&self::ids(w.ids()), ids, cap, count))
}

// ------------------------------------------------------------------ one body

/// Writes the body's kind (a `BK_BODY_*`) to `*kind` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_kind(w: *const BkPhysicsWorld, id: u32, kind: *mut u32) -> i32 {
    with(w, |w| answer(w.kind(self::id(id)).map(kind_to), kind))
}

/// Writes the body's shape, where it is now, to `*shape` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_shape(w: *const BkPhysicsWorld, id: u32, shape: *mut BkCollideShape) -> i32 {
    with(w, |w| answer(w.shape(self::id(id)).map(from_shape), shape))
}

/// Gives the body a new shape (to turn or resize it; the mass is kept): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_shape(
    w: *mut BkPhysicsWorld,
    id: u32,
    shape: *const BkCollideShape,
) -> i32 {
    with(w, |w| {
        let s: Shape = shape_arg(shape, "shape")?;
        Ok(yes(w.set_shape(self::id(id), s)))
    })
}

/// Writes the body's position (its shape's center) to `*position` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_position(w: *const BkPhysicsWorld, id: u32, position: *mut BkVec2) -> i32 {
    with(w, |w| answer(w.position(self::id(id)).map(c), position))
}

/// Moves the body so its center is at `position` (a teleport: the velocity is kept): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_position(w: *mut BkPhysicsWorld, id: u32, position: BkVec2) -> i32 {
    with(w, |w| {
        let p = finite(position, "position")?;
        Ok(yes(w.set_position(self::id(id), p)))
    })
}

/// Writes the body's velocity to `*velocity` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_velocity(w: *const BkPhysicsWorld, id: u32, velocity: *mut BkVec2) -> i32 {
    with(w, |w| answer(w.velocity(self::id(id)).map(c), velocity))
}

/// Sets a kinematic or dynamic body's velocity: 1, or 0 if there is no such body or it is static.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_velocity(w: *mut BkPhysicsWorld, id: u32, velocity: BkVec2) -> i32 {
    with(w, |w| {
        let v = finite(velocity, "velocity")?;
        Ok(yes(w.set_velocity(self::id(id), v)))
    })
}

/// Changes a dynamic body's velocity by `impulse / mass` at once: 1, or 0 if there is no such body or it is not
/// dynamic.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_apply_impulse(w: *mut BkPhysicsWorld, id: u32, impulse: BkVec2) -> i32 {
    with(w, |w| {
        let i = finite(impulse, "impulse")?;
        Ok(yes(w.apply_impulse(self::id(id), i)))
    })
}

/// Adds a force to a dynamic body for the next `bk_physics_world_step` that runs a fixed step (through each of its
/// fixed steps; then it is cleared): 1, or 0 if there is no such body or it is not dynamic.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_apply_force(w: *mut BkPhysicsWorld, id: u32, force: BkVec2) -> i32 {
    with(w, |w| {
        let f = finite(force, "force")?;
        Ok(yes(w.apply_force(self::id(id), f)))
    })
}

/// Writes the body's mass to `*mass` (may be null; 0 for static and kinematic bodies): 1, or 0 if there is no such
/// body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_mass(w: *const BkPhysicsWorld, id: u32, mass: *mut f32) -> i32 {
    with(w, |w| answer(w.mass(self::id(id)), mass))
}

/// Sets a dynamic body's mass (finite, above 0): 1, or 0 if there is no such body or it is not dynamic.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_mass(w: *mut BkPhysicsWorld, id: u32, mass: f32) -> i32 {
    with(w, |w| {
        if !mass.is_finite() || mass <= 0.0 || !(1.0 / mass).is_finite() {
            return Err(invalid("a mass must be a finite number above 0"));
        }
        Ok(yes(w.set_mass(self::id(id), mass)))
    })
}

/// Writes the body's restitution and friction (either pointer may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_material(
    w: *const BkPhysicsWorld,
    id: u32,
    restitution: *mut f32,
    friction: *mut f32,
) -> i32 {
    with(w, |w| {
        Ok(match w.material(self::id(id)) {
            Some((r, f)) => {
                put(restitution, r);
                put(friction, f);
                1
            }
            None => 0,
        })
    })
}

/// Sets the body's restitution and friction (finite, not negative): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_material(
    w: *mut BkPhysicsWorld,
    id: u32,
    restitution: f32,
    friction: f32,
) -> i32 {
    with(w, |w| {
        let (r, f) = (amount(restitution, "restitution")?, amount(friction, "friction")?);
        Ok(yes(w.set_material(self::id(id), r, f)))
    })
}

/// Writes how much of the gravity the body feels to `*scale` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_gravity_scale(w: *const BkPhysicsWorld, id: u32, scale: *mut f32) -> i32 {
    with(w, |w| answer(w.gravity_scale(self::id(id)), scale))
}

/// Sets how much of the gravity the body feels (finite, not negative): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_gravity_scale(w: *mut BkPhysicsWorld, id: u32, scale: f32) -> i32 {
    with(w, |w| {
        let s = amount(scale, "gravity scale")?;
        Ok(yes(w.set_gravity_scale(self::id(id), s)))
    })
}

/// Writes 1 to `*sensor` (may be null) if the body is a sensor, else 0: 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_sensor(w: *const BkPhysicsWorld, id: u32, sensor: *mut u32) -> i32 {
    with(w, |w| answer(w.is_sensor(self::id(id)).map(u32::from), sensor))
}

/// Makes the body a sensor (`sensor` nonzero) or solid: 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_sensor(w: *mut BkPhysicsWorld, id: u32, sensor: u32) -> i32 {
    with(w, |w| Ok(yes(w.set_sensor(self::id(id), sensor != 0))))
}

/// Puts the body on the layers `layer` and makes it collide only with bodies on a layer in `mask`: 1, or 0 if there is
/// no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_layers(w: *mut BkPhysicsWorld, id: u32, layer: u32, mask: u32) -> i32 {
    with(w, |w| Ok(yes(w.set_layers(self::id(id), layer, mask))))
}

/// Writes the body's layers to `*layer` and its mask to `*mask` (either may be null): 1, or 0 if there is no such
/// body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_layers(
    w: *const BkPhysicsWorld,
    id: u32,
    layer: *mut u32,
    mask: *mut u32,
) -> i32 {
    with(w, |w| {
        Ok(match w.layers(self::id(id)) {
            Some((l, m)) => {
                put(layer, l);
                put(mask, m);
                1
            }
            None => 0,
        })
    })
}

/// Writes the body's number of yours to `*user_data` (may be null): 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_user_data(w: *const BkPhysicsWorld, id: u32, user_data: *mut u64) -> i32 {
    with(w, |w| answer(w.user_data(self::id(id)), user_data))
}

/// Changes the body's number of yours: 1, or 0 if there is no such body.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_set_user_data(w: *mut BkPhysicsWorld, id: u32, user_data: u64) -> i32 {
    with(w, |w| Ok(yes(w.set_user_data(self::id(id), user_data))))
}

// ------------------------------------------------------------------ stepping

/// Advances the world by `dt` seconds of frame time: as many fixed steps as the saved-up time allows, at most
/// `max_substeps` (time beyond that is dropped). A negative or non-finite `dt` adds nothing. Writes how many fixed steps
/// ran to `*substeps` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_step(w: *mut BkPhysicsWorld, dt: f32, substeps: *mut u32) -> i32 {
    with(w, |w| {
        put(substeps, w.step(dt));
        Ok(BK_OK)
    })
}

/// Runs exactly one fixed step, leaving the saved-up time alone.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_step_once(w: *mut BkPhysicsWorld) -> i32 {
    with(w, |w| {
        w.step_once();
        Ok(BK_OK)
    })
}

/// Writes how far the saved-up time is into the next fixed step (0 to 1, for drawing between steps) to `*alpha`.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_alpha(w: *const BkPhysicsWorld, alpha: *mut f32) -> i32 {
    with(w, |w| {
        *out(alpha, "alpha")? = w.alpha();
        Ok(BK_OK)
    })
}

/// What was touching in the last fixed step, sorted by `a` then `b` (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_contacts(
    w: *const BkPhysicsWorld,
    contacts: *mut BkBodyContact,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let found: Vec<BkBodyContact> = w.contacts().iter().map(body_contact).collect();
        list(&found, contacts, cap, count)
    })
}

/// The pairs that started or stopped touching during the last step call, in the order they happened, each fixed
/// step's sorted by `a` then `b` (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_events(
    w: *const BkPhysicsWorld,
    events: *mut BkContactEvent,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let found: Vec<BkContactEvent> = w.events().iter().map(event).collect();
        list(&found, events, cap, count)
    })
}

// ------------------------------------------------------------------ queries

/// As `bk_collide_grid_raycast`, over the world's bodies.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_raycast(
    w: *const BkPhysicsWorld,
    from: BkVec2,
    to: BkVec2,
    ignore: u32,
    mask: u32,
    id: *mut u32,
    hit: *mut BkCollideRayHit,
) -> i32 {
    with(w, |w| {
        let (from, to) = (finite(from, "start")?, finite(to, "end")?);
        Ok(match w.grid().raycast_with(from, to, &filter(ignore, mask)) {
            Some((found, h)) => {
                put(id, found.get());
                put(hit, ray_hit(&h));
                1
            }
            None => 0,
        })
    })
}

/// As `bk_collide_grid_cast`, over the world's bodies.
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_cast(
    w: *const BkPhysicsWorld,
    shape: *const BkCollideShape,
    motion: BkVec2,
    ignore: u32,
    mask: u32,
    id: *mut u32,
    hit: *mut BkCollideCastHit,
) -> i32 {
    with(w, |w| {
        let s = shape_arg(shape, "moving shape")?;
        Ok(match w.grid().cast_with(&s, finite(motion, "motion")?, &filter(ignore, mask)) {
            Some((found, h)) => {
                put(id, found.get());
                put(hit, cast_hit(&h));
                1
            }
            None => 0,
        })
    })
}

/// As `bk_collide_grid_query_shape`, over the world's bodies (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_query_shape(
    w: *const BkPhysicsWorld,
    shape: *const BkCollideShape,
    ignore: u32,
    mask: u32,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let s = shape_arg(shape, "shape")?;
        list(&self::ids(w.grid().query_shape_with(&s, &filter(ignore, mask))), ids, cap, count)
    })
}

/// As `bk_collide_grid_query_point`, over the world's bodies (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_physics_world_query_point(
    w: *const BkPhysicsWorld,
    p: BkVec2,
    ignore: u32,
    mask: u32,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let found = w.grid().query_point_with(finite(p, "point")?, &filter(ignore, mask));
        list(&self::ids(found), ids, cap, count)
    })
}

/// Works out how the body with id `id` (usually a kinematic character) would move by `motion` through the world, as
/// `bk_collide_grid_move_and_slide` does for its shape, passing through the body itself and looking only at bodies on a
/// layer in `mask` and in the body's own mask. `options` may be null for the defaults. Writes what happened to
/// `*result` and the hits to `(hits, cap, *count)`, and returns 1; or returns 0, writing nothing, if there is no such
/// body. The body is not moved: use `bk_physics_world_set_position` (and give a kinematic body the matching velocity
/// so what it runs into is pushed).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn bk_physics_world_move_and_slide(
    w: *const BkPhysicsWorld,
    id: u32,
    motion: BkVec2,
    options: *const BkSlideOptions,
    mask: u32,
    result: *mut BkSlideResult,
    hits: *mut BkSlideHit,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let motion = finite(motion, "motion")?;
        let o = slide_options(options)?;
        let r = out(result, "the result")?;
        if hits.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the hits array is null"));
        }
        out(count, "the count")?;
        let Some(s) = w.shape(self::id(id)).copied() else { return Ok(0) };
        let done = w.grid().move_and_slide_with(&s, motion, &o, &filter(id, mask));
        *r = slide_result(&done);
        let found: Vec<BkSlideHit> = done.hits.iter().map(slide_hit).collect();
        list(&found, hits, cap, count)?;
        Ok(1)
    })
}

/// How many world handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_physics_world_live_handles() -> usize {
    table(|t| t.len())
}

#[cfg(test)]
#[path = "ffi_world_tests.rs"]
mod tests;
