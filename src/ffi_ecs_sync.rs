//! The C API for the ECS built-in components, the sync systems, sprite drawing and the editor views (see
//! `docs/c-api.md`, "Entities and systems").
//!
//! **Lock order**: an ECS world first, then a sync, then what the sync drives (a physics world, particle set or
//! camera). No call locks them the other way round. The editor sources run inside Ui calls and only `try_lock`
//! the world: while it is busy on another thread they answer from what they last read and refuse edits.

#![allow(clippy::missing_safety_doc)]

use crate::anim::{Animation, SpriteSheet};
use crate::camera::Camera2D;
use crate::collide::{BodyKind, ShapeId};
use crate::ecs::{
    draw_sprites, entity_label, inspector_count, inspector_property, inspector_set, integrate_velocity, outliner_fill,
    outliner_find, outliner_kids, outliner_parent, place_sprite, propagate_transforms, sprite_draws, AnimSync, Body,
    CameraFollow, CameraSync, Collider, ColliderShape, Component, EmitterSync, Entity, Name, PhysicsSync, Sprite,
    SpriteDraw, System, Velocity, World,
};
use crate::ffi_camera::BkCamera;
use crate::ffi_collide::{c, fail, finite, invalid, list, lock, out, put, BkVec2};
use crate::ffi_ecs::{
    add, alive, find, free, live_world, run, slice, table, try_world, with, with_ctx, BkEcsSystem, BkEcsSystemCtx,
    BkEcsWorld, Got, Shared, Table,
};
use crate::ffi_particles::{c_config, config, find_set, BkEmitterConfig, BkParticleSet};
use crate::ffi_sprite::{blit_options, c_blit_options, CBlitOptions};
use crate::ffi_tiles::text;
use crate::ffi_ui::{read, text_out};
use crate::ffi_ui_adv::{BkUiRow, BkUiRowSource};
use crate::ffi_ui_insp::{
    BkUiPropValue, BkUiProperty, BkUiPropertySource, BK_UI_PROP_BOOL, BK_UI_PROP_CHOICE, BK_UI_PROP_COLOR,
    BK_UI_PROP_NUMBER, BK_UI_PROP_TEXT, BK_UI_PROP_VECTOR,
};
use crate::ffi_world::BkPhysicsWorld;
use crate::ui::{PropValue, Property, ViewRow};
use crate::{Color, Surface, BK_ERR_NULL, BK_OK};
use std::collections::BTreeMap;
use std::os::raw::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

/// `BkEcsCollider.shape`: a rectangle `size.x` by `size.y`, centred on the entity's position plus the offset.
pub const BK_ECS_COLLIDER_RECT: u32 = 0;
/// A circle of radius `size.x`, centred on the entity's position plus the offset.
pub const BK_ECS_COLLIDER_CIRCLE: u32 = 1;
/// The segment from the entity's position plus the offset to that point plus `size`.
pub const BK_ECS_COLLIDER_SEGMENT: u32 = 2;

/// The `Velocity` component: `linear` in units per second, `angular` in degrees per second (clockwise on screen).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkEcsVelocity {
    /// Units per second.
    pub linear: BkVec2,
    /// Degrees per second, clockwise on screen.
    pub angular: f32,
}

/// The `Sprite` component: `image` is the app's key for a picture, `frame` a frame of its sprite sheet, `tint`
/// `0xRRGGBBAA`; the flags are 1 or 0. `z` orders drawing (lower first).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkEcsSprite {
    /// The app's key for the picture.
    pub image: u32,
    /// The frame of its sprite sheet.
    pub frame: u32,
    /// The point of the frame, in its pixels, that lands on the entity and that it turns and scales about.
    pub pivot: BkVec2,
    /// Tint, `0xRRGGBBAA`.
    pub tint: u32,
    /// 1 to flip left to right.
    pub flip_x: i32,
    /// 1 to flip top to bottom.
    pub flip_y: i32,
    /// Drawing order (lower first).
    pub z: i32,
    /// 1 to draw it.
    pub visible: i32,
}

/// The `Collider` component: `shape` is `BK_ECS_COLLIDER_*`, `kind` `BK_BODY_*`; the rest as in `BkBodyDef`
/// (`sensor` 1 or 0).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkEcsCollider {
    /// A `BK_ECS_COLLIDER_*`.
    pub shape: u32,
    /// The shape's size (see `BK_ECS_COLLIDER_*`).
    pub size: BkVec2,
    /// Where the shape sits from the entity.
    pub offset: BkVec2,
    /// A `BK_BODY_*`.
    pub kind: u32,
    /// Mass per unit of area.
    pub density: f32,
    /// Mass (0: worked out from `density`).
    pub mass: f32,
    /// Bounciness, 0 to 1.
    pub restitution: f32,
    /// Friction.
    pub friction: f32,
    /// How strongly gravity pulls it (1 is normal).
    pub gravity_scale: f32,
    /// Its collision layer bits.
    pub layer: u32,
    /// The layers it collides with.
    pub mask: u32,
    /// 1 for a sensor (reports touches, does not push).
    pub sensor: i32,
}

/// The `CameraFollow` component (`active` 1 or 0).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkEcsCameraFollow {
    /// Where the camera looks from the entity.
    pub offset: BkVec2,
    /// Of the active follows, the highest priority wins.
    pub priority: i32,
    /// 1 if this follow counts.
    pub active: i32,
}

/// A body made by a physics sync and its entity.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkEcsBody {
    /// The body's id in the physics world.
    pub body: u32,
    /// The entity's bits.
    pub entity: u64,
}

/// One sprite to draw (see `bk_ecs_sprite_draws`): its entity, image key, frame, z, world position and blit
/// options (angle, scale, pivot, flips, tint, alpha; `area` is set from the sprite sheet when drawn).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsSpriteDraw {
    /// The entity's bits.
    pub entity: u64,
    /// The image key.
    pub image: u32,
    /// The frame.
    pub frame: u32,
    /// Drawing order (lower first).
    pub z: i32,
    /// World position.
    pub pos: BkVec2,
    /// How to draw it.
    pub opts: CBlitOptions,
}

/// An image for `bk_ecs_draw_sprites`: the picture for sprites with image key `key`, cut into frames by `sheet`
/// (null: the whole picture is one frame).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsSpriteImage {
    /// The image key it serves.
    pub key: u32,
    /// The picture.
    pub surface: *const Surface,
    /// Its sprite sheet (null: one frame).
    pub sheet: *const SpriteSheet,
}

/// An image for `bk_ecs_draw_sprites_gpu` (as `BkEcsSpriteImage`, on the canvas's GPU context).
#[cfg(feature = "gpu")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsGpuSpriteImage {
    /// The image key it serves.
    pub key: u32,
    /// The picture, on the canvas's GPU context.
    pub image: *const crate::gpu::GpuImage,
    /// Its sprite sheet (null: one frame).
    pub sheet: *const SpriteSheet,
}

/// A physics sync: keeps a physics world's bodies in step with the entities that have a `Collider`.
#[allow(dead_code)]
pub struct BkEcsPhysicsSync {
    _private: [u8; 0],
}

/// An animation sync: plays the `SpriteAnim` clips it knows into `Sprite.frame`.
#[allow(dead_code)]
pub struct BkEcsAnimSync {
    _private: [u8; 0],
}

/// An emitter sync: makes and moves particle emitters for entities with an `Emitter`.
#[allow(dead_code)]
pub struct BkEcsEmitterSync {
    _private: [u8; 0],
}

/// A camera sync: makes a camera follow the entity with the highest-priority active `CameraFollow`.
#[allow(dead_code)]
pub struct BkEcsCameraSync {
    _private: [u8; 0],
}

/// An entity inspector: an ECS world and the entity whose components it shows in a Ui inspector.
#[allow(dead_code)]
pub struct BkEcsInspector {
    _private: [u8; 0],
}

static PHYSICS: Mutex<Option<Table<PhysicsSync>>> = Mutex::new(None);
static ANIMS: Mutex<Option<Table<AnimSync>>> = Mutex::new(None);
static EMITTERS: Mutex<Option<Table<EmitterSync>>> = Mutex::new(None);
static CAMERAS: Mutex<Option<Table<CameraSync>>> = Mutex::new(None);
static INSPECTORS: Mutex<Option<Table<InspState>>> = Mutex::new(None);

// ------------------------------------------------------------------ plumbing

fn num(x: f32, what: &str) -> Result<f32, i32> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(invalid(format!("{what} must be finite")))
    }
}

fn dt_ok(dt: f32) -> Result<f32, i32> {
    if dt.is_nan() || dt.is_infinite() || dt < 0.0 {
        return Err(invalid("dt must be finite and not negative"));
    }
    Ok(dt)
}

fn body_kind(k: u32) -> Result<BodyKind, i32> {
    match k {
        0 => Ok(BodyKind::Static),
        1 => Ok(BodyKind::Kinematic),
        2 => Ok(BodyKind::Dynamic),
        _ => Err(invalid(format!("{k} is not a BK_BODY_* value"))),
    }
}

fn kind_num(k: BodyKind) -> u32 {
    match k {
        BodyKind::Static => 0,
        BodyKind::Kinematic => 1,
        BodyKind::Dynamic => 2,
    }
}

fn shape_of(s: u32) -> Result<ColliderShape, i32> {
    match s {
        BK_ECS_COLLIDER_RECT => Ok(ColliderShape::Rect),
        BK_ECS_COLLIDER_CIRCLE => Ok(ColliderShape::Circle),
        BK_ECS_COLLIDER_SEGMENT => Ok(ColliderShape::Segment),
        _ => Err(invalid(format!("{s} is not a BK_ECS_COLLIDER_* value"))),
    }
}

fn shape_num(s: ColliderShape) -> u32 {
    match s {
        ColliderShape::Rect => BK_ECS_COLLIDER_RECT,
        ColliderShape::Circle => BK_ECS_COLLIDER_CIRCLE,
        ColliderShape::Segment => BK_ECS_COLLIDER_SEGMENT,
    }
}

fn velocity_in(v: &BkEcsVelocity) -> Result<Velocity, i32> {
    Ok(Velocity { linear: finite(v.linear, "the linear velocity")?, angular: num(v.angular, "the angular velocity")? })
}

fn velocity_out(v: &Velocity) -> BkEcsVelocity {
    BkEcsVelocity { linear: c(v.linear), angular: v.angular }
}

fn sprite_in(s: &BkEcsSprite) -> Result<Sprite, i32> {
    Ok(Sprite {
        image: s.image,
        frame: s.frame,
        pivot: finite(s.pivot, "the pivot")?,
        tint: Color::from_u32(s.tint),
        flip_x: s.flip_x != 0,
        flip_y: s.flip_y != 0,
        z: s.z,
        visible: s.visible != 0,
    })
}

fn sprite_out(s: &Sprite) -> BkEcsSprite {
    BkEcsSprite {
        image: s.image,
        frame: s.frame,
        pivot: c(s.pivot),
        tint: s.tint.to_u32(),
        flip_x: i32::from(s.flip_x),
        flip_y: i32::from(s.flip_y),
        z: s.z,
        visible: i32::from(s.visible),
    }
}

fn collider_in(k: &BkEcsCollider) -> Result<Collider, i32> {
    Ok(Collider {
        shape: shape_of(k.shape)?,
        size: finite(k.size, "the collider size")?,
        offset: finite(k.offset, "the collider offset")?,
        kind: body_kind(k.kind)?,
        density: num(k.density, "the density")?,
        mass: num(k.mass, "the mass")?,
        restitution: num(k.restitution, "the restitution")?,
        friction: num(k.friction, "the friction")?,
        gravity_scale: num(k.gravity_scale, "the gravity scale")?,
        layer: k.layer,
        mask: k.mask,
        sensor: k.sensor != 0,
    })
}

fn collider_out(k: &Collider) -> BkEcsCollider {
    BkEcsCollider {
        shape: shape_num(k.shape),
        size: c(k.size),
        offset: c(k.offset),
        kind: kind_num(k.kind),
        density: k.density,
        mass: k.mass,
        restitution: k.restitution,
        friction: k.friction,
        gravity_scale: k.gravity_scale,
        layer: k.layer,
        mask: k.mask,
        sensor: i32::from(k.sensor),
    }
}

fn follow_in(f: &BkEcsCameraFollow) -> Result<CameraFollow, i32> {
    Ok(CameraFollow { offset: finite(f.offset, "the offset")?, priority: f.priority, active: f.active != 0 })
}

fn follow_out(f: &CameraFollow) -> BkEcsCameraFollow {
    BkEcsCameraFollow { offset: c(f.offset), priority: f.priority, active: i32::from(f.active) }
}

fn get_c<T: Component, O>(w: *const BkEcsWorld, entity: u64, o: *mut O, what: &str, f: impl FnOnce(&T) -> O) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let o = out(o, what)?;
        Ok(match w.get::<T>(e) {
            Some(x) => {
                *o = f(x);
                1
            }
            None => 0,
        })
    })
}

fn set_c<T: Component, I>(
    w: *mut BkEcsWorld,
    entity: u64,
    i: *const I,
    what: &str,
    f: impl FnOnce(&I) -> Result<T, i32>,
) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let x = f(read(i, what)?)?;
        w.insert(e, x);
        Ok(BK_OK)
    })
}

fn init<T>(o: *mut T, what: &str, f: impl FnOnce() -> Result<T, i32>) -> i32 {
    run(|| {
        let o = out(o, what)?;
        *o = f()?;
        Ok(BK_OK)
    })
}

/// Runs a panicking-safe body of an `extern "C"` callback, `d` on a panic.
fn guard<R>(d: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(d)
}

// ------------------------------------------------------------------ built-in components

/// Writes `entity`'s `Velocity` to `*v`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_velocity(w: *const BkEcsWorld, entity: u64, v: *mut BkEcsVelocity) -> i32 {
    get_c(w, entity, v, "the velocity", velocity_out)
}

/// Gives `entity` the `Velocity` `*v` (added if it had none; numbers finite).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_velocity(w: *mut BkEcsWorld, entity: u64, v: *const BkEcsVelocity) -> i32 {
    set_c(w, entity, v, "velocity", velocity_in)
}

/// Fills `*s` with a default sprite of image `image` (frame 0, white, visible, z 0).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_sprite_init(s: *mut BkEcsSprite, image: u32) -> i32 {
    init(s, "the sprite", || Ok(sprite_out(&Sprite::new(image))))
}

/// Writes `entity`'s `Sprite` to `*s`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_sprite(w: *const BkEcsWorld, entity: u64, s: *mut BkEcsSprite) -> i32 {
    get_c(w, entity, s, "the sprite", sprite_out)
}

/// Gives `entity` the `Sprite` `*s` (added if it had none; pivot finite).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_sprite(w: *mut BkEcsWorld, entity: u64, s: *const BkEcsSprite) -> i32 {
    set_c(w, entity, s, "sprite", sprite_in)
}

/// Fills `*k` with the default collider: a static 16 x 16 rectangle with the `BkBodyDef` defaults.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_collider_init(k: *mut BkEcsCollider) -> i32 {
    init(k, "the collider", || Ok(collider_out(&Collider::default())))
}

/// Fills `*k` with a `kind` (`BK_BODY_*`) rectangle `w` by `h`, other fields default.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_collider_rect(k: *mut BkEcsCollider, kind: u32, w: f32, h: f32) -> i32 {
    init(k, "the collider", || {
        Ok(collider_out(&Collider::rect(body_kind(kind)?, num(w, "the width")?, num(h, "the height")?)))
    })
}

/// Fills `*k` with a `kind` (`BK_BODY_*`) circle of radius `radius`, other fields default.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_collider_circle(k: *mut BkEcsCollider, kind: u32, radius: f32) -> i32 {
    init(k, "the collider", || Ok(collider_out(&Collider::circle(body_kind(kind)?, num(radius, "the radius")?))))
}

/// Writes `entity`'s `Collider` to `*k`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_collider(w: *const BkEcsWorld, entity: u64, k: *mut BkEcsCollider) -> i32 {
    get_c(w, entity, k, "the collider", collider_out)
}

/// Gives `entity` the `Collider` `*k` (added if it had none; numbers finite). A physics sync applies it at its
/// next push.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_collider(w: *mut BkEcsWorld, entity: u64, k: *const BkEcsCollider) -> i32 {
    set_c(w, entity, k, "collider", collider_in)
}

/// Fills `*f` with the default `CameraFollow` (no offset, priority 0, active).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_follow_init(f: *mut BkEcsCameraFollow) -> i32 {
    init(f, "the camera follow", || Ok(follow_out(&CameraFollow::default())))
}

/// Writes `entity`'s `CameraFollow` to `*f`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_camera_follow(w: *const BkEcsWorld, entity: u64, f: *mut BkEcsCameraFollow) -> i32 {
    get_c(w, entity, f, "the camera follow", follow_out)
}

/// Gives `entity` the `CameraFollow` `*f` (added if it had none; offset finite).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_camera_follow(w: *mut BkEcsWorld, entity: u64, f: *const BkEcsCameraFollow) -> i32 {
    set_c(w, entity, f, "camera follow", follow_in)
}

/// Writes the id of `entity`'s physics body (its `Body`, kept by a physics sync) to `*body`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_body(w: *const BkEcsWorld, entity: u64, body: *mut u32) -> i32 {
    get_c(w, entity, body, "the body id", |b: &Body| b.id)
}

/// Puts `entity`'s `Name` in `buf` (at most `cap` bytes, the full length in `*len`): 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_name(
    w: *const BkEcsWorld,
    entity: u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        Ok(match w.get::<Name>(e) {
            Some(n) => {
                text_out(&n.name, buf, cap, len);
                1
            }
            None => 0,
        })
    })
}

/// Gives `entity` the `Name` of `len` bytes of UTF-8 at `name` (added if it had none).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_name(w: *mut BkEcsWorld, entity: u64, name: *const c_char, len: usize) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let n = text(name, len, "name")?;
        w.insert(e, Name::new(n));
        Ok(BK_OK)
    })
}

/// Moves the `Transform2D` of every entity with a `Velocity` and no `Body` by `dt` seconds (finite, not
/// negative) of it. Angles stay below 360 in size.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_integrate_velocity(w: *mut BkEcsWorld, dt: f32) -> i32 {
    with(w, |w| {
        integrate_velocity(w, dt_ok(dt)?);
        Ok(BK_OK)
    })
}

unsafe extern "C" fn velocity_run(_user: *mut c_void, _w: *mut BkEcsWorld, ctx: *mut BkEcsSystemCtx) {
    let _ = with_ctx(ctx, |w, c| {
        integrate_velocity(w, c.dt);
        Ok(BK_OK)
    });
}

unsafe extern "C" fn propagate_run(_user: *mut c_void, _w: *mut BkEcsWorld, ctx: *mut BkEcsSystemCtx) {
    let _ = with_ctx(ctx, |w, _| {
        propagate_transforms(w);
        Ok(BK_OK)
    });
}

/// Fills `*system` with a system that runs `bk_ecs_integrate_velocity` with the step's dt (for
/// `bk_ecs_schedule_add`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_velocity_system(system: *mut BkEcsSystem) -> i32 {
    init(system, "the system", || {
        Ok(BkEcsSystem { user: std::ptr::null_mut(), run: Some(velocity_run), release: None })
    })
}

/// Fills `*system` with a system that runs `bk_ecs_propagate_transforms`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_propagate_system(system: *mut BkEcsSystem) -> i32 {
    init(system, "the system", || {
        Ok(BkEcsSystem { user: std::ptr::null_mut(), run: Some(propagate_run), release: None })
    })
}

// ------------------------------------------------------------------ syncs

unsafe extern "C" fn sync_run<T: System + 'static>(user: *mut c_void, _w: *mut BkEcsWorld, ctx: *mut BkEcsSystemCtx) {
    // SAFETY: `user` is the `Box<Shared<T>>` made by `sync_system`, live until `sync_release`.
    let s = unsafe { &*(user as *const Shared<T>) };
    let _ = with_ctx(ctx, |w, c| {
        lock(s).run(w, c);
        Ok(BK_OK)
    });
}

unsafe extern "C" fn sync_release<T: 'static>(user: *mut c_void) {
    // SAFETY: as in `sync_run`; called once.
    drop(unsafe { Box::from_raw(user as *mut Shared<T>) });
}

fn sync_system<T: System + 'static>(t: &Mutex<Option<Table<T>>>, h: usize, what: &str, o: *mut BkEcsSystem) -> i32 {
    run(|| {
        let s = find(t, h, what)?;
        let o = out(o, "the system")?;
        let user = Box::into_raw(Box::new(s)) as *mut c_void;
        *o = BkEcsSystem { user, run: Some(sync_run::<T>), release: Some(sync_release::<T>) };
        Ok(BK_OK)
    })
}

fn new_sync<T, H>(t: &Mutex<Option<Table<T>>>, o: *mut *mut H, what: &str, f: impl FnOnce() -> Result<T, i32>) -> i32 {
    run(|| {
        let o = out(o, what)?;
        *o = add(t, f()?) as *mut H;
        Ok(BK_OK)
    })
}

fn free_sync<T>(t: &Mutex<Option<Table<T>>>, h: usize, what: &str) -> i32 {
    if h == 0 {
        return BK_OK;
    }
    run(|| free(t, h, what))
}

/// Runs `f` on world `w` and sync `s` (locked in that order).
fn on_sync<T>(
    w: *const BkEcsWorld,
    t: &Mutex<Option<Table<T>>>,
    s: usize,
    what: &str,
    f: impl FnOnce(&mut World, &mut T) -> Result<i32, i32>,
) -> i32 {
    with(w, |w| {
        let s = find(t, s, what)?;
        let mut s = lock(&s);
        f(w, &mut s)
    })
}

/// Runs `f` on sync `s` alone.
fn sync_only<T>(t: &Mutex<Option<Table<T>>>, s: usize, what: &str, f: impl FnOnce(&mut T) -> Result<i32, i32>) -> i32 {
    run(|| {
        let s = find(t, s, what)?;
        let mut s = lock(&s);
        f(&mut s)
    })
}

/// Makes a physics sync for physics world `physics` (shared: the world stays usable through its handle). Bodies
/// it did not make are never touched. Free with `bk_ecs_physics_sync_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_new(
    physics: *const BkPhysicsWorld,
    out_sync: *mut *mut BkEcsPhysicsSync,
) -> i32 {
    new_sync(&PHYSICS, out_sync, "the new physics sync", || Ok(PhysicsSync::new(crate::ffi_world::find(physics)?)))
}

/// Frees the handle (schedules it was added to keep using it). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_free(s: *mut BkEcsPhysicsSync) -> i32 {
    free_sync(&PHYSICS, s as usize, "physics sync")
}

/// How many physics sync handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_physics_sync_live_handles() -> usize {
    table(&PHYSICS, |t| t.len())
}

/// Fills `*system` with a system that runs `bk_ecs_physics_sync_update` with the step's dt (for
/// `bk_ecs_schedule_add`); it shares the sync.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_system(s: *mut BkEcsPhysicsSync, system: *mut BkEcsSystem) -> i32 {
    sync_system(&PHYSICS, s as usize, "physics sync", system)
}

/// Brings the physics world up to date with world `w`: removes bodies of dead or collider-less entities, makes
/// bodies for new colliders, applies changed colliders and velocities, and moves bodies whose entity was moved.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_push(s: *mut BkEcsPhysicsSync, w: *mut BkEcsWorld) -> i32 {
    on_sync(w, &PHYSICS, s as usize, "physics sync", |w, s| {
        let p = s.physics().clone();
        s.push(w, &mut lock(&p));
        Ok(BK_OK)
    })
}

/// Steps the physics world by `dt` seconds; `*steps` (may be null) gets the number of fixed steps taken.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_step(s: *mut BkEcsPhysicsSync, dt: f32, steps: *mut u32) -> i32 {
    sync_only(&PHYSICS, s as usize, "physics sync", |s| {
        let dt = dt_ok(dt)?;
        let p = s.physics().clone();
        put(steps, s.step(&mut lock(&p), dt));
        Ok(BK_OK)
    })
}

/// Copies moving bodies' positions and velocities into world `w` and sends `Contact` events.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_pull(s: *mut BkEcsPhysicsSync, w: *mut BkEcsWorld) -> i32 {
    on_sync(w, &PHYSICS, s as usize, "physics sync", |w, s| {
        let p = s.physics().clone();
        s.pull(w, &lock(&p));
        Ok(BK_OK)
    })
}

/// Push, step by `dt` seconds, then pull.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_update(s: *mut BkEcsPhysicsSync, w: *mut BkEcsWorld, dt: f32) -> i32 {
    on_sync(w, &PHYSICS, s as usize, "physics sync", |w, s| {
        let dt = dt_ok(dt)?;
        let p = s.physics().clone();
        s.update(w, &mut lock(&p), dt);
        Ok(BK_OK)
    })
}

/// Writes the entity of body `body` to `*entity`: 1, or 0 if this sync did not make that body.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_entity_of(s: *const BkEcsPhysicsSync, body: u32, entity: *mut u64) -> i32 {
    sync_only(&PHYSICS, s as usize, "physics sync", |s| {
        let o = out(entity, "the entity")?;
        Ok(match s.entity_of(ShapeId(body)) {
            Some(e) => {
                *o = e.to_bits();
                1
            }
            None => 0,
        })
    })
}

/// Lists the bodies this sync made, with their entities, by body id.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_physics_sync_bodies(
    s: *const BkEcsPhysicsSync,
    bodies: *mut BkEcsBody,
    cap: usize,
    count: *mut usize,
) -> i32 {
    sync_only(&PHYSICS, s as usize, "physics sync", |s| {
        let v: Vec<BkEcsBody> = s.bodies().iter().map(|(b, e)| BkEcsBody { body: b.0, entity: e.to_bits() }).collect();
        list(&v, bodies, cap, count)
    })
}

/// Makes an animation sync with no clips. Free with `bk_ecs_anim_sync_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_new(out_sync: *mut *mut BkEcsAnimSync) -> i32 {
    new_sync(&ANIMS, out_sync, "the new animation sync", || Ok(AnimSync::new()))
}

/// Frees the handle (schedules it was added to keep using it). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_free(s: *mut BkEcsAnimSync) -> i32 {
    free_sync(&ANIMS, s as usize, "animation sync")
}

/// How many animation sync handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_anim_sync_live_handles() -> usize {
    table(&ANIMS, |t| t.len())
}

/// Fills `*system` with a system that runs `bk_ecs_anim_sync_update` with the step's dt; it shares the sync.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_system(s: *mut BkEcsAnimSync, system: *mut BkEcsSystem) -> i32 {
    sync_system(&ANIMS, s as usize, "animation sync", system)
}

/// Adds (or replaces) clip `name` (`len` bytes of UTF-8): a copy of `*clip` (its own time is not used).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_add_clip(
    s: *mut BkEcsAnimSync,
    name: *const c_char,
    len: usize,
    clip: *const Animation,
) -> i32 {
    sync_only(&ANIMS, s as usize, "animation sync", |s| {
        let n = text(name, len, "clip name")?;
        let a = crate::ffi_sprite::ANIMATIONS.with(clip as usize, |a| a.clone())?;
        s.add_clip(n, a);
        Ok(BK_OK)
    })
}

/// Removes clip `name`: 1, or 0 if there was none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_remove_clip(s: *mut BkEcsAnimSync, name: *const c_char, len: usize) -> i32 {
    sync_only(&ANIMS, s as usize, "animation sync", |s| {
        let n = text(name, len, "clip name")?;
        Ok(i32::from(s.remove_clip(n).is_some()))
    })
}

/// Puts a new copy of clip `name` in `*out_clip` (free it with `bk_animation_free`): 1, or 0 (and null) if there
/// is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_clip(
    s: *const BkEcsAnimSync,
    name: *const c_char,
    len: usize,
    out_clip: *mut *mut Animation,
) -> i32 {
    sync_only(&ANIMS, s as usize, "animation sync", |s| {
        let n = text(name, len, "clip name")?;
        let o = out(out_clip, "the clip")?;
        Ok(match s.clip(n) {
            Some(a) => {
                *o = crate::ffi_handle::as_ptr(crate::ffi_sprite::ANIMATIONS.insert(a.clone()));
                1
            }
            None => {
                *o = std::ptr::null_mut();
                0
            }
        })
    })
}

/// Writes the number of clips to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_clip_count(s: *const BkEcsAnimSync, count: *mut usize) -> i32 {
    sync_only(&ANIMS, s as usize, "animation sync", |s| {
        *out(count, "the count")? = s.clip_names().len();
        Ok(BK_OK)
    })
}

/// Puts the name of clip `index` (in name order) in `buf` (at most `cap` bytes, the full length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_clip_name(
    s: *const BkEcsAnimSync,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    sync_only(&ANIMS, s as usize, "animation sync", |s| name_at(&s.clip_names(), index, "clip", buf, cap, len))
}

fn name_at(names: &[&str], index: usize, what: &str, buf: *mut u8, cap: usize, len: *mut usize) -> Result<i32, i32> {
    out(len, "the length")?;
    if buf.is_null() && cap > 0 {
        return Err(fail(BK_ERR_NULL, "the buffer is null"));
    }
    let n = names.get(index).ok_or_else(|| invalid(format!("there is no {what} {index}")))?;
    text_out(n, buf, cap, len);
    Ok(BK_OK)
}

/// Advances every playing `SpriteAnim` of world `w` by `dt` seconds times its speed and sets its `Sprite.frame`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_anim_sync_update(s: *mut BkEcsAnimSync, w: *mut BkEcsWorld, dt: f32) -> i32 {
    on_sync(w, &ANIMS, s as usize, "animation sync", |w, s| {
        s.update(w, dt_ok(dt)?);
        Ok(BK_OK)
    })
}

/// Makes an emitter sync for particle set `set` (shared), with no presets. Free with `bk_ecs_emitter_sync_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_new(
    set: *const BkParticleSet,
    out_sync: *mut *mut BkEcsEmitterSync,
) -> i32 {
    new_sync(&EMITTERS, out_sync, "the new emitter sync", || Ok(EmitterSync::new(find_set(set)?)))
}

/// Frees the handle (schedules it was added to keep using it). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_free(s: *mut BkEcsEmitterSync) -> i32 {
    free_sync(&EMITTERS, s as usize, "emitter sync")
}

/// How many emitter sync handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_emitter_sync_live_handles() -> usize {
    table(&EMITTERS, |t| t.len())
}

/// Fills `*system` with a system that runs `bk_ecs_emitter_sync_update` with the step's dt; it shares the sync.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_system(s: *mut BkEcsEmitterSync, system: *mut BkEcsSystem) -> i32 {
    sync_system(&EMITTERS, s as usize, "emitter sync", system)
}

/// Adds (or replaces) preset `name`: a copy of `*config` (validated).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_add_preset(
    s: *mut BkEcsEmitterSync,
    name: *const c_char,
    len: usize,
    cfg: *const BkEmitterConfig,
) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| {
        let n = text(name, len, "preset name")?;
        let c = config(read(cfg, "config")?)?;
        s.add_preset(n, c).map_err(|e| invalid(e.to_string()))?;
        Ok(BK_OK)
    })
}

/// Removes preset `name`: 1, or 0 if there was none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_remove_preset(
    s: *mut BkEcsEmitterSync,
    name: *const c_char,
    len: usize,
) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| {
        let n = text(name, len, "preset name")?;
        Ok(i32::from(s.remove_preset(n).is_some()))
    })
}

/// Writes preset `name` to `*cfg`: 1, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_preset(
    s: *const BkEcsEmitterSync,
    name: *const c_char,
    len: usize,
    cfg: *mut BkEmitterConfig,
) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| {
        let n = text(name, len, "preset name")?;
        let o = out(cfg, "the config")?;
        Ok(match s.preset(n) {
            Some(c) => {
                *o = c_config(c);
                1
            }
            None => 0,
        })
    })
}

/// Writes the number of presets to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_preset_count(s: *const BkEcsEmitterSync, count: *mut usize) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| {
        *out(count, "the count")? = s.preset_names().len();
        Ok(BK_OK)
    })
}

/// Puts the name of preset `index` (in name order) in `buf` (at most `cap` bytes, the full length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_preset_name(
    s: *const BkEcsEmitterSync,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| name_at(&s.preset_names(), index, "preset", buf, cap, len))
}

/// Writes the entity that owns emitter `emitter` of the particle set to `*entity`: 1, or 0 if none does.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_entity_of(
    s: *const BkEcsEmitterSync,
    emitter: u32,
    entity: *mut u64,
) -> i32 {
    sync_only(&EMITTERS, s as usize, "emitter sync", |s| {
        let o = out(entity, "the entity")?;
        Ok(match s.entity_of(emitter) {
            Some(e) => {
                *o = e.to_bits();
                1
            }
            None => 0,
        })
    })
}

/// Makes, moves and ends emitters for world `w`'s `Emitter` components, then updates the particle set by `dt`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_emitter_sync_update(s: *mut BkEcsEmitterSync, w: *mut BkEcsWorld, dt: f32) -> i32 {
    on_sync(w, &EMITTERS, s as usize, "emitter sync", |w, s| {
        let dt = dt_ok(dt)?;
        let set = s.particles().clone();
        s.update(w, &mut lock(&set), dt);
        Ok(BK_OK)
    })
}

/// Makes a camera sync for camera `camera` (shared). Free with `bk_ecs_camera_sync_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_sync_new(camera: *const BkCamera, out_sync: *mut *mut BkEcsCameraSync) -> i32 {
    new_sync(&CAMERAS, out_sync, "the new camera sync", || Ok(CameraSync::new(crate::ffi_camera::find(camera)?)))
}

/// Frees the handle (schedules it was added to keep using it). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_sync_free(s: *mut BkEcsCameraSync) -> i32 {
    free_sync(&CAMERAS, s as usize, "camera sync")
}

/// How many camera sync handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_camera_sync_live_handles() -> usize {
    table(&CAMERAS, |t| t.len())
}

/// Fills `*system` with a system that runs `bk_ecs_camera_sync_update` with the step's dt; it shares the sync.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_sync_system(s: *mut BkEcsCameraSync, system: *mut BkEcsSystem) -> i32 {
    sync_system(&CAMERAS, s as usize, "camera sync", system)
}

/// Makes the camera follow world `w`'s target (see `bk_ecs_camera_target`) and updates it by `dt`: 1 with
/// `*followed` (may be null) set to the target, or 0 if there is none (the camera stops following only if this
/// sync made it follow).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_sync_update(
    s: *mut BkEcsCameraSync,
    w: *mut BkEcsWorld,
    dt: f32,
    followed: *mut u64,
) -> i32 {
    on_sync(w, &CAMERAS, s as usize, "camera sync", |w, s| {
        let dt = dt_ok(dt)?;
        let cam = s.camera().clone();
        let target = s.update(w, &mut lock(&cam), dt);
        Ok(match target {
            Some(e) => {
                put(followed, e.to_bits());
                1
            }
            None => 0,
        })
    })
}

/// Writes the entity a camera sync would follow (the highest-priority active `CameraFollow` with a position,
/// the first on a tie) to `*entity`: 1, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_camera_target(w: *const BkEcsWorld, entity: *mut u64) -> i32 {
    with(w, |w| {
        let o = out(entity, "the entity")?;
        Ok(match CameraSync::target(w) {
            Some(e) => {
                *o = e.to_bits();
                1
            }
            None => 0,
        })
    })
}

// ------------------------------------------------------------------ sprite drawing

fn draw_out(d: &SpriteDraw) -> BkEcsSpriteDraw {
    BkEcsSpriteDraw {
        entity: d.entity.to_bits(),
        image: d.image,
        frame: d.frame,
        z: d.z,
        pos: c(d.pos),
        opts: c_blit_options(&d.opts),
    }
}

fn draw_in(d: &BkEcsSpriteDraw) -> Result<SpriteDraw, i32> {
    Ok(SpriteDraw {
        entity: Entity::from_bits(d.entity),
        image: d.image,
        frame: d.frame,
        z: d.z,
        pos: finite(d.pos, "the sprite position")?,
        // SAFETY: points at a field of `d`.
        opts: unsafe { blit_options(&d.opts) }?,
    })
}

fn draws_in(p: *const BkEcsSpriteDraw, n: usize) -> Result<Vec<SpriteDraw>, i32> {
    slice(p, n, "draw list")?.iter().map(draw_in).collect()
}

fn camera_opt(p: *const BkCamera) -> Result<Option<Shared<Camera2D>>, i32> {
    if p.is_null() {
        Ok(None)
    } else {
        crate::ffi_camera::find(p).map(Some)
    }
}

fn sheet_opt<'a>(p: *const SpriteSheet) -> Option<&'a SpriteSheet> {
    // SAFETY: the caller promises a null or readable pointer.
    unsafe { p.as_ref() }
}

/// Lists world `w`'s visible sprites in drawing order (by z; ties in hierarchy order), with their global
/// transforms worked out as `bk_ecs_propagate_transforms` would.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_sprite_draws(
    w: *const BkEcsWorld,
    draws: *mut BkEcsSpriteDraw,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let v: Vec<BkEcsSpriteDraw> = sprite_draws(w).iter().map(draw_out).collect();
        list(&v, draws, cap, count)
    })
}

/// Where `*draw` lands for an image `w` x `h` cut by `sheet` (null: the whole image) through `camera` (null: world
/// = screen): 1 with `*x`, `*y` and `*opts` set for `bk_surface_blit_ex`, or 0 if it is off screen or the frame
/// is not in the sheet.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_place_sprite(
    draw: *const BkEcsSpriteDraw,
    w: u32,
    h: u32,
    sheet: *const SpriteSheet,
    camera: *const BkCamera,
    x: *mut f32,
    y: *mut f32,
    opts: *mut CBlitOptions,
) -> i32 {
    run(|| {
        let d = draw_in(read(draw, "draw")?)?;
        let o = out(opts, "the options")?;
        let cam = camera_opt(camera)?;
        let g = cam.as_ref().map(|c| lock(c));
        Ok(match place_sprite(&d, (w, h), sheet_opt(sheet), g.as_deref()) {
            Some((px, py, po)) => {
                put(x, px);
                put(y, py);
                *o = c_blit_options(&po);
                1
            }
            None => 0,
        })
    })
}

type Images<'a, I> = BTreeMap<u32, (&'a I, Option<&'a SpriteSheet>)>;

/// The handles of an image list, checking none is null.
fn handles_of<I>(items: impl Iterator<Item = (u32, *const I)>, what: &str) -> Result<Vec<usize>, i32> {
    items
        .map(|(key, h)| {
            if h.is_null() {
                Err(fail(BK_ERR_NULL, format!("the {what} for key {key} is null")))
            } else {
                Ok(h as usize)
            }
        })
        .collect()
}

fn image_map<'a, I>(items: &'a [(u32, *const I, *const SpriteSheet)], what: &str) -> Result<Images<'a, I>, i32> {
    let mut m = BTreeMap::new();
    for &(key, img, sheet) in items {
        // SAFETY: the caller promises a null or readable pointer.
        let img =
            unsafe { img.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, format!("the {what} for key {key} is null")))?;
        if m.insert(key, (img, sheet_opt(sheet))).is_some() {
            return Err(invalid(format!("image key {key} is given twice")));
        }
    }
    Ok(m)
}

/// Draws `draws` (from `bk_ecs_sprite_draws`, maybe filtered) onto `target` through `camera` (null: world =
/// screen), each with the image of its key from `images` (sprites with a key not there are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_draw_sprites(
    target: *mut Surface,
    draws: *const BkEcsSpriteDraw,
    draw_count: usize,
    camera: *const BkCamera,
    images: *const BkEcsSpriteImage,
    image_count: usize,
) -> i32 {
    run(|| {
        let ds = draws_in(draws, draw_count)?;
        let list = slice(images, image_count, "image list")?;
        let mut hs = handles_of(list.iter().map(|i| (i.key, i.surface)), "surface")?;
        if hs.contains(&(target as usize)) {
            return Err(invalid("a surface cannot be drawn onto itself"));
        }
        hs.push(target as usize);
        let locked = crate::SURFACES.lock_many(&hs)?;
        let items: Vec<_> =
            list.iter().map(|i| (i.key, locked.get(i.surface as usize) as *const Surface, i.sheet)).collect();
        let m = image_map(&items, "surface")?;
        // SAFETY: locked above, and not one of the images.
        let t = unsafe { &mut *locked.get(target as usize) };
        let cam = camera_opt(camera)?;
        let g = cam.as_ref().map(|c| lock(c));
        draw_sprites(t, &ds, g.as_deref(), &|k| m.get(&k).copied());
        Ok(BK_OK)
    })
}

/// Draws `draws` onto GPU canvas `target`, as `bk_ecs_draw_sprites` (the images must be of the canvas's context).
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_draw_sprites_gpu(
    target: *mut crate::gpu::Canvas,
    draws: *const BkEcsSpriteDraw,
    draw_count: usize,
    camera: *const BkCamera,
    images: *const BkEcsGpuSpriteImage,
    image_count: usize,
) -> i32 {
    run(|| {
        let ds = draws_in(draws, draw_count)?;
        let list = slice(images, image_count, "image list")?;
        let hs = handles_of(list.iter().map(|i| (i.key, i.image)), "image")?;
        crate::ffi_gpu::with_canvas(target, |t| {
            let locked = crate::ffi_gpu::GPU_IMAGES.lock_many(&hs)?;
            let items: Vec<_> = list
                .iter()
                .map(|i| (i.key, locked.get(i.image as usize) as *const crate::gpu::GpuImage, i.sheet))
                .collect();
            let m = image_map(&items, "image")?;
            if m.values().any(|(img, _)| !std::sync::Arc::ptr_eq(img.context(), t.context())) {
                return Err(invalid("the image and the canvas belong to different GPU contexts"));
            }
            let cam = camera_opt(camera)?;
            let g = cam.as_ref().map(|c| lock(c));
            crate::ecs::draw_sprites_gpu(t, &ds, g.as_deref(), &|k| m.get(&k).copied());
            Ok(BK_OK)
        })?
    })
}

// ------------------------------------------------------------------ editor views

struct InspState {
    world: usize,
    entity: Entity,
}

/// The `user` of an inspector source: the inspector and what it last read.
struct InspSrc {
    state: Shared<InspState>,
    cache: Vec<Property>,
}

/// Makes an inspector of `entity` (0 for none: no rows) in world `w`. Give it to a Ui inspector with
/// `bk_ecs_inspector_source`. Free with `bk_ecs_inspector_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_inspector_new(
    w: *const BkEcsWorld,
    entity: u64,
    out_insp: *mut *mut BkEcsInspector,
) -> i32 {
    run(|| {
        let o = out(out_insp, "the new inspector")?;
        find_live(w)?;
        *o =
            add(&INSPECTORS, InspState { world: w as usize, entity: Entity::from_bits(entity) }) as *mut BkEcsInspector;
        Ok(BK_OK)
    })
}

fn find_live(w: *const BkEcsWorld) -> Result<(), i32> {
    if w.is_null() {
        return Err(fail(BK_ERR_NULL, "the world handle is null"));
    }
    if !live_world(w as usize) {
        return Err(fail(
            crate::BK_ERR_HANDLE,
            "that is not a live world handle: it was freed already, never made, or is another kind",
        ));
    }
    Ok(())
}

/// Frees the handle (Ui inspectors given its source keep showing it). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_inspector_free(i: *mut BkEcsInspector) -> i32 {
    free_sync(&INSPECTORS, i as usize, "inspector")
}

/// How many inspector handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_inspector_live_handles() -> usize {
    table(&INSPECTORS, |t| t.len())
}

/// Writes the entity shown to `*entity` (0 for none).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_inspector_entity(i: *const BkEcsInspector, entity: *mut u64) -> i32 {
    sync_only(&INSPECTORS, i as usize, "inspector", |s| {
        *out(entity, "the entity")? = s.entity.to_bits();
        Ok(BK_OK)
    })
}

/// Shows `entity` (0 for none) from now on; call `bk_ui_inspector_refresh` on the Ui inspectors showing it.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_inspector_set_entity(i: *mut BkEcsInspector, entity: u64) -> i32 {
    sync_only(&INSPECTORS, i as usize, "inspector", |s| {
        s.entity = Entity::from_bits(entity);
        Ok(BK_OK)
    })
}

/// Fills `*source` with a property source for `bk_ui_set_inspector_source`: a group per component, then its
/// fields. It shares the inspector. If `bk_ui_set_inspector_source` fails, call `source->release(source->user)`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_inspector_source(i: *const BkEcsInspector, source: *mut BkUiPropertySource) -> i32 {
    run(|| {
        let state = find(&INSPECTORS, i as usize, "inspector")?;
        let o = out(source, "the source")?;
        let user = Box::into_raw(Box::new(InspSrc { state, cache: Vec::new() })) as *mut c_void;
        *o = BkUiPropertySource {
            user,
            count: Some(insp_count),
            property: Some(insp_property),
            set: Some(insp_set),
            release: Some(insp_release),
        };
        Ok(BK_OK)
    })
}

fn insp_of<'a>(user: *mut c_void) -> &'a mut InspSrc {
    // SAFETY: `user` is the `Box<InspSrc>` made by `bk_ecs_inspector_source`, live until `insp_release`; the Ui
    // calls one callback at a time.
    unsafe { &mut *(user as *mut InspSrc) }
}

fn insp_target(s: &InspSrc) -> (usize, Entity) {
    let st = lock(&s.state);
    (st.world, st.entity)
}

/// All of `e`'s inspector rows.
fn insp_rows(w: &World, e: Entity) -> Vec<Property> {
    (0..inspector_count(w, e))
        .map(|i| {
            let mut p = Property::default();
            inspector_property(w, e, i, &mut p);
            p
        })
        .collect()
}

unsafe extern "C" fn insp_count(user: *mut c_void) -> usize {
    guard(0, || {
        let s = insp_of(user);
        let (h, e) = insp_target(s);
        let rows = try_world(h, |w| insp_rows(w, e));
        match rows {
            Got::Ok(v) => s.cache = v,
            Got::Busy => {}
            Got::Gone => s.cache.clear(),
        }
        s.cache.len()
    })
}

unsafe extern "C" fn insp_property(user: *mut c_void, index: usize, p: *mut BkUiProperty) {
    guard((), || {
        let s = insp_of(user);
        // SAFETY: the Ui hands a live `Property` for the call.
        let Some(o) = (unsafe { (p as *mut Property).as_mut() }) else { return };
        let (h, e) = insp_target(s);
        match try_world(h, |w| inspector_property(w, e, index, o)) {
            Got::Ok(()) => {
                if let Some(c) = s.cache.get_mut(index) {
                    c.clone_from(o);
                }
            }
            Got::Busy => *o = s.cache.get(index).cloned().unwrap_or_default(),
            Got::Gone => *o = Property::default(),
        }
    })
}

fn prop_in(v: &BkUiPropValue) -> PropValue {
    match v.kind {
        BK_UI_PROP_BOOL => PropValue::Bool(v.index != 0),
        BK_UI_PROP_NUMBER => PropValue::Number { value: v.number, min: v.min, max: v.max, step: v.step },
        BK_UI_PROP_TEXT => {
            let b = slice(v.text as *const u8, v.text_len, "text").unwrap_or(&[]);
            PropValue::Text(String::from_utf8_lossy(b).into_owned())
        }
        BK_UI_PROP_CHOICE => PropValue::Choice { index: v.index, options: Vec::new() },
        BK_UI_PROP_COLOR => PropValue::Color(Color::from_u32(v.color)),
        BK_UI_PROP_VECTOR => {
            PropValue::Vector { values: v.values, len: v.len.min(4) as u8, min: v.min, max: v.max, step: v.step }
        }
        _ => PropValue::Group,
    }
}

unsafe extern "C" fn insp_set(user: *mut c_void, key: u64, value: *const BkUiPropValue) -> i32 {
    guard(0, || {
        let s = insp_of(user);
        // SAFETY: the Ui hands a live value for the call.
        let Some(v) = (unsafe { value.as_ref() }) else { return 0 };
        let v = prop_in(v);
        let (h, e) = insp_target(s);
        let cache = &mut s.cache;
        let r = try_world(h, |w| {
            let ok = inspector_set(w, e, key, &v);
            if ok {
                *cache = insp_rows(w, e);
            }
            ok
        });
        match r {
            Got::Ok(ok) => i32::from(ok),
            Got::Busy | Got::Gone => 0,
        }
    })
}

unsafe extern "C" fn insp_release(user: *mut c_void) {
    // SAFETY: as in `insp_of`; called once.
    guard((), || drop(unsafe { Box::from_raw(user as *mut InspSrc) }));
}

/// The `user` of an outliner source: the world and the rows it last read.
struct OutSrc {
    world: usize,
    rows: BTreeMap<Option<u64>, Vec<(u64, String, bool)>>,
    parents: BTreeMap<u64, Option<u64>>,
}

/// Fills `*source` with a row source for `bk_ui_set_view_source` showing world `w`'s hierarchy: the roots at the
/// top level, key = entity, one cell (its `Name`, else `#3v1`). If `bk_ui_set_view_source` fails, call
/// `source->release(source->user)`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_outliner_source(w: *const BkEcsWorld, source: *mut BkUiRowSource) -> i32 {
    run(|| {
        find_live(w)?;
        let o = out(source, "the source")?;
        let src = OutSrc { world: w as usize, rows: BTreeMap::new(), parents: BTreeMap::new() };
        *o = BkUiRowSource {
            user: Box::into_raw(Box::new(src)) as *mut c_void,
            count: Some(out_count),
            row: Some(out_row),
            key: Some(out_key),
            parent: Some(out_parent),
            find: Some(out_find),
            release: Some(out_release),
        };
        Ok(BK_OK)
    })
}

fn out_of<'a>(user: *mut c_void) -> &'a mut OutSrc {
    // SAFETY: as in `insp_of`, for `bk_ecs_outliner_source`'s box.
    unsafe { &mut *(user as *mut OutSrc) }
}

fn par(has_parent: i32, parent: u64) -> Option<u64> {
    (has_parent != 0).then_some(parent)
}

unsafe extern "C" fn out_count(user: *mut c_void, has_parent: i32, parent: u64) -> usize {
    guard(0, || {
        let s = out_of(user);
        let p = par(has_parent, parent);
        let rows = try_world(s.world, |w| {
            outliner_kids(w, p)
                .into_iter()
                .map(|e| (e.to_bits(), entity_label(w, e), w.child_count(e) > 0))
                .collect::<Vec<_>>()
        });
        match rows {
            Got::Ok(v) => {
                for r in &v {
                    s.parents.insert(r.0, p);
                }
                s.rows.insert(p, v);
            }
            Got::Busy => {}
            Got::Gone => {
                s.rows.clear();
                s.parents.clear();
            }
        }
        s.rows.get(&p).map_or(0, |v| v.len())
    })
}

unsafe extern "C" fn out_row(user: *mut c_void, has_parent: i32, parent: u64, index: usize, row: *mut BkUiRow) {
    guard((), || {
        let s = out_of(user);
        let p = par(has_parent, parent);
        // SAFETY: the Ui hands a live `ViewRow` for the call.
        let Some(r) = (unsafe { (row as *mut ViewRow).as_mut() }) else { return };
        let live = try_world(s.world, |w| {
            if let Some(&e) = outliner_kids(w, p).get(index) {
                outliner_fill(w, e, r);
            }
        });
        if let Got::Busy = live {
            if let Some((k, label, kids)) = s.rows.get(&p).and_then(|v| v.get(index)) {
                r.key = *k;
                r.cells.clear();
                r.cells.push(label.clone());
                r.has_children = *kids;
            }
        }
    })
}

unsafe extern "C" fn out_key(user: *mut c_void, has_parent: i32, parent: u64, index: usize) -> u64 {
    guard(index as u64, || {
        let s = out_of(user);
        let p = par(has_parent, parent);
        match try_world(s.world, |w| outliner_kids(w, p).get(index).map(|e| e.to_bits())) {
            Got::Ok(k) => k,
            Got::Busy => s.rows.get(&p).and_then(|v| v.get(index)).map(|r| r.0),
            Got::Gone => None,
        }
        .unwrap_or(index as u64)
    })
}

unsafe extern "C" fn out_parent(user: *mut c_void, key: u64, parent: *mut u64) -> i32 {
    guard(0, || {
        let s = out_of(user);
        let p = match try_world(s.world, |w| outliner_parent(w, key)) {
            Got::Ok(p) => p,
            Got::Busy => s.parents.get(&key).copied().flatten(),
            Got::Gone => None,
        };
        match p {
            Some(p) => {
                put(parent, p);
                1
            }
            None => 0,
        }
    })
}

unsafe extern "C" fn out_find(user: *mut c_void, has_parent: i32, parent: u64, key: u64, index: *mut usize) -> i32 {
    guard(0, || {
        let s = out_of(user);
        let p = par(has_parent, parent);
        let i = match try_world(s.world, |w| outliner_find(w, p, key)) {
            Got::Ok(i) => i,
            Got::Busy => s.rows.get(&p).and_then(|v| v.iter().position(|r| r.0 == key)),
            Got::Gone => None,
        };
        match i {
            Some(i) => {
                put(index, i);
                1
            }
            None => 0,
        }
    })
}

unsafe extern "C" fn out_release(user: *mut c_void) {
    // SAFETY: as in `out_of`; called once.
    guard((), || drop(unsafe { Box::from_raw(user as *mut OutSrc) }));
}
