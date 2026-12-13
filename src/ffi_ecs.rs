//! C interface to the entity-component-system (see `ecs/mod.rs` for how it behaves).
//!
//! **Handles.** `BkEcsWorld`, `BkEcsSchedule` and `BkEcsCommands` are numbers looked up in tables and never reused,
//! so a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle
//! is `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Entities** cross as `uint64_t` (`generation << 32 | (index + 1)`, 0 for none); component ids and event kinds
//! as `uint32_t` (the built-ins first, as the `BK_ECS_C_*` and `BK_ECS_EV_*` numbers). A call about one entity that
//! is not alive is `BK_ERR_INVALID`, except the yes/no calls (`bk_ecs_alive`, `bk_ecs_has_id`, `bk_ecs_destroy`),
//! which answer 0.
//!
//! **Systems** are C callbacks. While one runs, it may call any `bk_ecs_*` function on the world it was given (the
//! calls reach the world the schedule already holds), but not run a schedule on that world or free it, and not use
//! the schedule running it: those are `BK_ERR_INVALID`, as is any call on a world from inside a callback that runs
//! while that world is locked for something else. A world used from another thread while a schedule runs on it
//! waits for the run to end, so a system must not wait on such a thread.
//!
//! **Results:** 0 (`BK_OK`) or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, lists as
//! `(array, cap, *count)` and text as `(buf, cap, *len)` (at most `cap` bytes written, the full length in `*len`);
//! messages from `bk_last_error_message`.
#![allow(clippy::missing_safety_doc)]

use crate::collide::Vec2;
use crate::ecs::{
    propagate_transforms, Commands, ComponentId, ComponentInfo, EcsError, Entity, EventCursor, EventKind, FieldDef,
    FieldKind, GlobalTransform2D, Query, Schedule, System, SystemCtx, Transform2D, Value, World, WorldTextError,
};
use crate::ffi_collide::{fail, invalid, list, lock, out, put, yes, BkVec2};
use crate::ffi_imaging::{control_runner, BkControl};
use crate::ffi_tiles::text;
use crate::ffi_ui::{read, text_out};
use crate::{next_handle, Color, BK_ERR_CANCELLED, BK_ERR_HANDLE, BK_ERR_IO, BK_ERR_NULL, BK_ERR_PANIC, BK_OK};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::raw::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, TryLockError};

/// `BkEcsValue.kind` and field kinds: a bool (`i`, 0 or 1).
pub const BK_ECS_FIELD_BOOL: u32 = 0;
/// An `int32_t` (`i`).
pub const BK_ECS_FIELD_I32: u32 = 1;
/// A `uint32_t` (`u`).
pub const BK_ECS_FIELD_U32: u32 = 2;
/// A `float` (`f`).
pub const BK_ECS_FIELD_F32: u32 = 3;
/// Two floats (`v`).
pub const BK_ECS_FIELD_VEC2: u32 = 4;
/// A colour (`color`, `0xRRGGBBAA`).
pub const BK_ECS_FIELD_COLOR: u32 = 5;
/// An entity (`entity`, 0 for none).
pub const BK_ECS_FIELD_ENTITY: u32 = 6;
/// An option index (`u`) into the field's option names.
pub const BK_ECS_FIELD_ENUM: u32 = 7;
/// UTF-8 text (`text`, `text_len`).
pub const BK_ECS_FIELD_TEXT: u32 = 8;

/// The built-in component ids: `Name { name: text }`.
pub const BK_ECS_C_NAME: u32 = 1;
/// `Transform2D { pos: vec2, angle: f32, scale: vec2 }`, relative to the parent.
pub const BK_ECS_C_TRANSFORM2D: u32 = 2;
/// `GlobalTransform2D` (the same fields), kept by `bk_ecs_propagate_transforms`.
pub const BK_ECS_C_GLOBAL_TRANSFORM2D: u32 = 3;
/// `Velocity { linear: vec2, angular: f32 }`.
pub const BK_ECS_C_VELOCITY: u32 = 4;
/// `Sprite`.
pub const BK_ECS_C_SPRITE: u32 = 5;
/// `SpriteAnim`.
pub const BK_ECS_C_SPRITE_ANIM: u32 = 6;
/// `Body` (kept by the physics sync).
pub const BK_ECS_C_BODY: u32 = 7;
/// `Collider`.
pub const BK_ECS_C_COLLIDER: u32 = 8;
/// `Emitter`.
pub const BK_ECS_C_EMITTER: u32 = 9;
/// `CameraFollow`.
pub const BK_ECS_C_CAMERA_FOLLOW: u32 = 10;

/// The built-in event kinds: `Spawned { entity }`.
pub const BK_ECS_EV_SPAWNED: u32 = 1;
/// `Destroyed { entity }`.
pub const BK_ECS_EV_DESTROYED: u32 = 2;
/// `ComponentAdded { entity, component: u32 }`.
pub const BK_ECS_EV_COMPONENT_ADDED: u32 = 3;
/// `ComponentRemoved { entity, component: u32 }`.
pub const BK_ECS_EV_COMPONENT_REMOVED: u32 = 4;
/// `Contact { a, b: entity, begin: bool }`.
pub const BK_ECS_EV_CONTACT: u32 = 5;
/// `AnimFinished { entity }`.
pub const BK_ECS_EV_ANIM_FINISHED: u32 = 6;

/// A world of entities and their components.
#[allow(dead_code)]
pub struct BkEcsWorld {
    _private: [u8; 0],
}

/// An ordered list of named systems.
#[allow(dead_code)]
pub struct BkEcsSchedule {
    _private: [u8; 0],
}

/// Recorded changes to make to a world later (`bk_ecs_apply`).
#[allow(dead_code)]
pub struct BkEcsCommands {
    _private: [u8; 0],
}

/// What a running system is given: its step length, ticks, commands and event cursors. Valid only during the call.
#[allow(dead_code)]
pub struct BkEcsSystemCtx {
    _private: [u8; 0],
}

/// One field's value. `kind` (a `BK_ECS_FIELD_*`) says which member holds it. Text going in is `text_len` bytes of
/// UTF-8 at `text`; coming out, `text` is null and `text_len` the length (read it with the `_text` calls).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsValue {
    /// A `BK_ECS_FIELD_*`.
    pub kind: u32,
    /// bool (0 or 1) and i32.
    pub i: i32,
    /// u32 and enum option index.
    pub u: u32,
    /// f32.
    pub f: f32,
    /// Vec2.
    pub v: BkVec2,
    /// `0xRRGGBBAA`.
    pub color: u32,
    /// An entity's bits.
    pub entity: u64,
    /// Text going in (UTF-8; null coming out).
    pub text: *const c_char,
    /// The text's length in bytes.
    pub text_len: usize,
}

/// A field to register: `name_len` bytes of name and a `BK_ECS_FIELD_*` kind. An enum's option names are in
/// `options` (`options_len` bytes), separated by `\n`; other kinds take no options.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsFieldDef {
    /// The field's name (UTF-8).
    pub name: *const c_char,
    /// The name's length in bytes.
    pub name_len: usize,
    /// A `BK_ECS_FIELD_*`.
    pub kind: u32,
    /// An enum's option names, separated by `\n` (null for other kinds).
    pub options: *const c_char,
    /// The options' length in bytes.
    pub options_len: usize,
}

/// About a component or event type.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkEcsTypeInfo {
    /// How many fields it has.
    pub field_count: usize,
    /// The size of its bytes (runtime-registered types; 0 for Rust ones).
    pub size: usize,
    /// 1 for a type defined in Rust (its bytes cannot be read or written as such), else 0.
    pub is_rust: u32,
}

/// About one field.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkEcsFieldInfo {
    /// A `BK_ECS_FIELD_*`.
    pub kind: u32,
    /// How many options an enum has (0 for other kinds).
    pub option_count: u32,
    /// Where it is in the bytes of a runtime-registered type (`SIZE_MAX` for text, and for Rust types).
    pub offset: usize,
}

/// A component changed or added after `tick`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkEcsSince {
    /// The component's id.
    pub component: u32,
    /// The tick to compare with.
    pub tick: u64,
}

/// Which entities `bk_ecs_query` lists: those with every `with` component, none of the `without` ones, and each
/// `changed` / `added` component changed / added after its tick. Arrays may be null when their count is 0.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsQuery {
    /// Components every listed entity has.
    pub with: *const u32,
    /// How many `with` holds.
    pub with_count: usize,
    /// Components no listed entity has.
    pub without: *const u32,
    /// How many `without` holds.
    pub without_count: usize,
    /// Components that must have changed after their tick.
    pub changed: *const BkEcsSince,
    /// How many `changed` holds.
    pub changed_count: usize,
    /// Components that must have been added after their tick.
    pub added: *const BkEcsSince,
    /// How many `added` holds.
    pub added_count: usize,
}

/// Where a reader is in the events of one kind: start at `{0}`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkEcsEventCursor {
    /// The next event to read.
    pub next: u64,
}

/// A 2D transform: scale first, then rotate (degrees, clockwise on screen), then move to `pos`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkEcsTransform {
    /// Position.
    pub pos: BkVec2,
    /// Angle in degrees, clockwise on screen.
    pub angle: f32,
    /// Scale on each axis.
    pub scale: BkVec2,
}

/// A system. `run` is called once per `bk_ecs_schedule_run` with the world and the system's context; `release` (may
/// be null) once when the schedule lets go of it (removed, the schedule freed, or adding it failed).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsSystem {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Runs the system.
    pub run: Option<unsafe extern "C" fn(user: *mut c_void, world: *mut BkEcsWorld, ctx: *mut BkEcsSystemCtx)>,
    /// Lets go of `user` (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// A change to make with the world in hand: `run` is called when the commands are applied, `release` (may be null)
/// once afterwards, or when the commands are freed unapplied.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEcsCommandFn {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Makes the change.
    pub run: Option<unsafe extern "C" fn(user: *mut c_void, world: *mut BkEcsWorld)>,
    /// Lets go of `user` (may be null).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

// ------------------------------------------------------------------ plumbing

pub(crate) type Shared<T> = Arc<Mutex<T>>;
pub(crate) type Table<T> = HashMap<usize, Shared<T>>;
static WORLDS: Mutex<Option<Table<World>>> = Mutex::new(None);
static SCHEDULES: Mutex<Option<Table<Schedule>>> = Mutex::new(None);
static COMMANDS: Mutex<Option<Table<Commands>>> = Mutex::new(None);

pub(crate) fn table<T, R>(t: &Mutex<Option<Table<T>>>, f: impl FnOnce(&mut Table<T>) -> R) -> R {
    f(lock(t).get_or_insert_with(HashMap::new))
}

pub(crate) fn add<T>(t: &Mutex<Option<Table<T>>>, v: T) -> usize {
    let h = next_handle();
    table(t, |t| t.insert(h, Arc::new(Mutex::new(v))));
    h
}

pub(crate) fn find<T>(t: &Mutex<Option<Table<T>>>, h: usize, what: &str) -> Result<Shared<T>, i32> {
    if h == 0 {
        return Err(fail(BK_ERR_NULL, format!("the {what} handle is null")));
    }
    table(t, |t| t.get(&h).cloned()).ok_or_else(|| {
        fail(
            BK_ERR_HANDLE,
            format!("that is not a live {what} handle: it was freed already, never made, or is another kind"),
        )
    })
}

pub(crate) fn free<T>(t: &Mutex<Option<Table<T>>>, h: usize, what: &str) -> Result<i32, i32> {
    match table(t, |t| t.remove(&h)) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, format!("that is not a live {what} handle: freed twice?"))),
    }
}

/// Whether `h` is a live world handle, without setting an error.
pub(crate) fn live_world(h: usize) -> bool {
    table(&WORLDS, |t| t.contains_key(&h))
}

pub(crate) fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's ECS code panicked (this is a bug; please report it)")
        }
    }
}

/// A world in use on this thread: locked by a call (`world` null), or lent to a callback.
#[derive(Clone, Copy)]
struct Frame {
    handle: usize,
    world: *mut World,
    ctx: usize,
    ctx_ptr: *mut SystemCtx,
    cmds: usize,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    /// The schedules this thread is running.
    static RUNNING: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

struct Pushed;

impl Drop for Pushed {
    fn drop(&mut self) {
        FRAMES.with(|f| f.borrow_mut().pop());
    }
}

fn push(f: Frame) -> Pushed {
    FRAMES.with(|v| v.borrow_mut().push(f));
    Pushed
}

fn locked(handle: usize) -> Frame {
    Frame { handle, world: std::ptr::null_mut(), ctx: 0, ctx_ptr: std::ptr::null_mut(), cmds: 0 }
}

fn frame_where(p: impl Fn(&Frame) -> bool) -> Option<Frame> {
    FRAMES.with(|f| f.borrow().iter().rev().find(|x| p(x)).copied())
}

fn top_world() -> usize {
    FRAMES.with(|f| f.borrow().last().map_or(0, |x| x.handle))
}

fn busy(what: &str) -> i32 {
    invalid(format!("this world is busy: the call came from inside {what}"))
}

/// Runs `f` on the world `h`: the one lent to a running callback if there is one, else locked.
fn on_world(h: usize, f: impl FnOnce(&mut World) -> Result<i32, i32>) -> Result<i32, i32> {
    if h == 0 {
        return Err(fail(BK_ERR_NULL, "the world handle is null"));
    }
    if let Some(fr) = frame_where(|x| x.handle == h) {
        if fr.world.is_null() {
            return Err(busy("a callback while the world was locked"));
        }
        let _p = push(Frame { ctx: 0, ctx_ptr: std::ptr::null_mut(), cmds: 0, ..fr });
        // SAFETY: the pointer is the `&mut World` lent to a callback further up this thread's stack, which is not
        // used by its owner until the callback returns.
        return f(unsafe { &mut *fr.world });
    }
    let w = find(&WORLDS, h, "world")?;
    let mut w = lock(&w);
    let _p = push(locked(h));
    f(&mut w)
}

/// What `try_world` found.
pub(crate) enum Got<R> {
    Ok(R),
    /// In use (locked on this thread by a call, or on another thread).
    Busy,
    /// No such world (freed).
    Gone,
}

/// Runs `f` on the world `h` if it can be had without waiting: the one lent to a running callback, else locked
/// with `try_lock` (for the editor sources, which run inside Ui calls).
pub(crate) fn try_world<R>(h: usize, f: impl FnOnce(&mut World) -> R) -> Got<R> {
    if let Some(fr) = frame_where(|x| x.handle == h) {
        if fr.world.is_null() {
            return Got::Busy;
        }
        let _p = push(Frame { ctx: 0, ctx_ptr: std::ptr::null_mut(), cmds: 0, ..fr });
        // SAFETY: as in `on_world`.
        return Got::Ok(f(unsafe { &mut *fr.world }));
    }
    let Some(w) = table(&WORLDS, |t| t.get(&h).cloned()) else { return Got::Gone };
    let mut g = match w.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => return Got::Busy,
    };
    let _p = push(locked(h));
    Got::Ok(f(&mut g))
}

pub(crate) fn with(h: *const BkEcsWorld, f: impl FnOnce(&mut World) -> Result<i32, i32>) -> i32 {
    run(|| on_world(h as usize, f))
}

fn on_cmds(h: usize, f: impl FnOnce(&mut Commands) -> Result<i32, i32>) -> Result<i32, i32> {
    if h == 0 {
        return Err(fail(BK_ERR_NULL, "the commands handle is null"));
    }
    if let Some(fr) = frame_where(|x| x.cmds == h) {
        // SAFETY: the context lent to the running system (see `on_world`).
        return f(unsafe { &mut (*fr.ctx_ptr).commands });
    }
    let c = find(&COMMANDS, h, "commands")?;
    let mut c = lock(&c);
    f(&mut c)
}

fn with_cmds(h: *const BkEcsCommands, f: impl FnOnce(&mut Commands) -> Result<i32, i32>) -> i32 {
    run(|| on_cmds(h as usize, f))
}

fn with_sched(h: *const BkEcsSchedule, f: impl FnOnce(&mut Schedule) -> Result<i32, i32>) -> i32 {
    run(|| sched_run(h as *mut BkEcsSchedule, f))
}

pub(crate) fn with_ctx(h: *mut BkEcsSystemCtx, f: impl FnOnce(&mut World, &mut SystemCtx) -> Result<i32, i32>) -> i32 {
    run(|| {
        let h = h as usize;
        if h == 0 {
            return Err(fail(BK_ERR_NULL, "the system context is null"));
        }
        let fr = frame_where(|x| x.ctx == h).ok_or_else(|| {
            fail(BK_ERR_HANDLE, "that is not a live system context: it is valid only while its system runs")
        })?;
        // SAFETY: both were lent to the running system (see `on_world`); they are different objects.
        f(unsafe { &mut *fr.world }, unsafe { &mut *fr.ctx_ptr })
    })
}

pub(crate) fn ecs(e: EcsError) -> i32 {
    invalid(e.to_string())
}

pub(crate) fn ent(bits: u64) -> Entity {
    Entity::from_bits(bits)
}

pub(crate) fn alive(w: &World, bits: u64) -> Result<Entity, i32> {
    let e = ent(bits);
    if w.alive(e) {
        Ok(e)
    } else {
        Err(ecs(EcsError::DeadEntity))
    }
}

fn opt_ent(bits: u64) -> Option<Entity> {
    (bits != 0).then(|| ent(bits))
}

fn bits(es: &[Entity]) -> Vec<u64> {
    es.iter().map(|e| e.to_bits()).collect()
}

pub(crate) fn slice<'a, T>(p: *const T, n: usize, what: &str) -> Result<&'a [T], i32> {
    if n == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} array is null")));
    }
    // SAFETY: the caller promises `n` readable items at a non-null `p`.
    Ok(unsafe { std::slice::from_raw_parts(p, n) })
}

fn kind_num(k: &FieldKind) -> u32 {
    match k {
        FieldKind::Bool => BK_ECS_FIELD_BOOL,
        FieldKind::I32 => BK_ECS_FIELD_I32,
        FieldKind::U32 => BK_ECS_FIELD_U32,
        FieldKind::F32 => BK_ECS_FIELD_F32,
        FieldKind::Vec2 => BK_ECS_FIELD_VEC2,
        FieldKind::Color => BK_ECS_FIELD_COLOR,
        FieldKind::Entity => BK_ECS_FIELD_ENTITY,
        FieldKind::Enum(_) => BK_ECS_FIELD_ENUM,
        FieldKind::Text => BK_ECS_FIELD_TEXT,
    }
}

fn bad_kind(k: u32) -> i32 {
    invalid(format!("{k} is not a field kind (BK_ECS_FIELD_*)"))
}

fn field_def(d: &BkEcsFieldDef) -> Result<FieldDef, i32> {
    let name = text(d.name, d.name_len, "field name")?;
    let options = text(d.options, d.options_len, "option names")?;
    let kind = match d.kind {
        BK_ECS_FIELD_BOOL => FieldKind::Bool,
        BK_ECS_FIELD_I32 => FieldKind::I32,
        BK_ECS_FIELD_U32 => FieldKind::U32,
        BK_ECS_FIELD_F32 => FieldKind::F32,
        BK_ECS_FIELD_VEC2 => FieldKind::Vec2,
        BK_ECS_FIELD_COLOR => FieldKind::Color,
        BK_ECS_FIELD_ENTITY => FieldKind::Entity,
        BK_ECS_FIELD_ENUM => {
            let opts = if options.is_empty() { Vec::new() } else { options.split('\n').map(String::from).collect() };
            FieldKind::Enum(opts)
        }
        BK_ECS_FIELD_TEXT => FieldKind::Text,
        k => return Err(bad_kind(k)),
    };
    if d.kind != BK_ECS_FIELD_ENUM && !options.is_empty() {
        return Err(invalid(format!("field {name:?}: only enum fields take options")));
    }
    Ok(FieldDef::new(name, kind))
}

fn field_defs(defs: *const BkEcsFieldDef, n: usize) -> Result<Vec<FieldDef>, i32> {
    slice(defs, n, "field").and_then(|d| d.iter().map(field_def).collect())
}

fn to_value(v: &BkEcsValue) -> Result<Value, i32> {
    Ok(match v.kind {
        BK_ECS_FIELD_BOOL => match v.i {
            0 => Value::Bool(false),
            1 => Value::Bool(true),
            i => return Err(invalid(format!("a bool value is 0 or 1, not {i}"))),
        },
        BK_ECS_FIELD_I32 => Value::I32(v.i),
        BK_ECS_FIELD_U32 => Value::U32(v.u),
        BK_ECS_FIELD_F32 => Value::F32(v.f),
        BK_ECS_FIELD_VEC2 => Value::Vec2(Vec2::new(v.v.x, v.v.y)),
        BK_ECS_FIELD_COLOR => Value::Color(Color::from_u32(v.color)),
        BK_ECS_FIELD_ENTITY => Value::Entity(ent(v.entity)),
        BK_ECS_FIELD_ENUM => Value::Enum(v.u),
        BK_ECS_FIELD_TEXT => Value::Text(text(v.text, v.text_len, "text value")?.to_string()),
        k => return Err(bad_kind(k)),
    })
}

fn empty_value(kind: u32) -> BkEcsValue {
    BkEcsValue {
        kind,
        i: 0,
        u: 0,
        f: 0.0,
        v: BkVec2::default(),
        color: 0,
        entity: 0,
        text: std::ptr::null(),
        text_len: 0,
    }
}

fn from_value(v: &Value) -> BkEcsValue {
    match v {
        Value::Bool(b) => BkEcsValue { i: i32::from(*b), ..empty_value(BK_ECS_FIELD_BOOL) },
        Value::I32(i) => BkEcsValue { i: *i, ..empty_value(BK_ECS_FIELD_I32) },
        Value::U32(u) => BkEcsValue { u: *u, ..empty_value(BK_ECS_FIELD_U32) },
        Value::F32(f) => BkEcsValue { f: *f, ..empty_value(BK_ECS_FIELD_F32) },
        Value::Vec2(p) => BkEcsValue { v: BkVec2 { x: p.x, y: p.y }, ..empty_value(BK_ECS_FIELD_VEC2) },
        Value::Color(c) => BkEcsValue { color: c.to_u32(), ..empty_value(BK_ECS_FIELD_COLOR) },
        Value::Entity(e) => BkEcsValue { entity: e.to_bits(), ..empty_value(BK_ECS_FIELD_ENTITY) },
        Value::Enum(u) => BkEcsValue { u: *u, ..empty_value(BK_ECS_FIELD_ENUM) },
        Value::Text(s) => BkEcsValue { text_len: s.len(), ..empty_value(BK_ECS_FIELD_TEXT) },
    }
}

fn values(p: *const BkEcsValue, n: usize) -> Result<Vec<Value>, i32> {
    slice(p, n, "value").and_then(|v| v.iter().map(to_value).collect())
}

fn value_out(v: &Value, o: *mut BkEcsValue) -> Result<i32, i32> {
    *out(o, "the value")? = from_value(v);
    Ok(BK_OK)
}

fn text_value(v: &Value, buf: *mut u8, cap: usize, len: *mut usize) -> Result<i32, i32> {
    match v {
        Value::Text(s) => {
            text_out(s, buf, cap, len);
            Ok(BK_OK)
        }
        _ => Err(invalid("that field is not a text field")),
    }
}

fn transform_in(t: &BkEcsTransform) -> Result<Transform2D, i32> {
    let ok = [t.pos.x, t.pos.y, t.angle, t.scale.x, t.scale.y].iter().all(|x| x.is_finite());
    if !ok {
        return Err(invalid("a transform's numbers must be finite"));
    }
    Ok(Transform2D { pos: Vec2::new(t.pos.x, t.pos.y), angle: t.angle, scale: Vec2::new(t.scale.x, t.scale.y) })
}

fn transform_out(pos: Vec2, angle: f32, scale: Vec2) -> BkEcsTransform {
    BkEcsTransform { pos: BkVec2 { x: pos.x, y: pos.y }, angle, scale: BkVec2 { x: scale.x, y: scale.y } }
}

fn global_in(t: *const BkEcsTransform, what: &str) -> Result<GlobalTransform2D, i32> {
    Ok(transform_in(read(t, what)?)?.into())
}

fn global_out(g: &GlobalTransform2D) -> BkEcsTransform {
    transform_out(g.pos, g.angle, g.scale)
}

thread_local! {
    /// Where the last world text call on this thread failed: (line, column), or none.
    static TEXT_POS: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

fn text_pos(p: Option<(u32, u32)>) {
    TEXT_POS.with(|t| t.set(p));
}

fn text_error(e: WorldTextError, line: *mut u32) -> i32 {
    if e.is_cancelled() {
        put(line, 0);
        return fail(BK_ERR_CANCELLED, e.to_string());
    }
    put(line, u32::try_from(e.line).unwrap_or(u32::MAX));
    if e.line > 0 {
        let c = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        text_pos(Some((c(e.line), c(e.column))));
    }
    if e.line == 0 {
        fail(BK_ERR_IO, e.to_string())
    } else {
        invalid(e.to_string())
    }
}

// ------------------------------------------------------------------ type info (components and events)

#[derive(Clone, Copy)]
enum Of {
    Component,
    Event,
}

fn info_of(w: &World, of: Of, id: u32) -> Result<&ComponentInfo, i32> {
    match of {
        Of::Component => w.component_info(ComponentId(id)).ok_or_else(|| ecs(EcsError::UnknownComponent)),
        Of::Event => w.event_info(EventKind(id)).ok_or_else(|| ecs(EcsError::UnknownEvent)),
    }
}

fn field_of(info: &ComponentInfo, field: u32) -> Result<&FieldDef, i32> {
    info.fields().get(field as usize).ok_or_else(|| ecs(EcsError::UnknownField))
}

unsafe fn type_named(w: *const BkEcsWorld, of: Of, name: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(w, |w| {
        let n = text(name, len, "name")?;
        let found = match of {
            Of::Component => w.component_named(n).map(|c| c.0),
            Of::Event => w.event_kind_named(n).map(|k| k.0),
        };
        put(id, found.unwrap_or(0));
        Ok(yes(found.is_some()))
    })
}

unsafe fn type_info(w: *const BkEcsWorld, of: Of, id: u32, o: *mut BkEcsTypeInfo) -> i32 {
    with(w, |w| {
        let i = info_of(w, of, id)?;
        let size = if i.is_rust() { 0 } else { i.size() };
        *out(o, "the info")? = BkEcsTypeInfo { field_count: i.fields().len(), size, is_rust: u32::from(i.is_rust()) };
        Ok(BK_OK)
    })
}

unsafe fn type_name(w: *const BkEcsWorld, of: Of, id: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(w, |w| {
        text_out(info_of(w, of, id)?.name(), buf, cap, len);
        Ok(BK_OK)
    })
}

unsafe fn type_field(w: *const BkEcsWorld, of: Of, id: u32, field: u32, o: *mut BkEcsFieldInfo) -> i32 {
    with(w, |w| {
        let i = info_of(w, of, id)?;
        let f = field_of(i, field)?;
        let option_count = match &f.kind {
            FieldKind::Enum(o) => o.len() as u32,
            _ => 0,
        };
        let offset = if i.is_rust() { None } else { i.offset(field as usize) };
        *out(o, "the field info")? =
            BkEcsFieldInfo { kind: kind_num(&f.kind), option_count, offset: offset.unwrap_or(usize::MAX) };
        Ok(BK_OK)
    })
}

unsafe fn type_field_name(
    w: *const BkEcsWorld,
    of: Of,
    id: u32,
    field: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        text_out(&field_of(info_of(w, of, id)?, field)?.name, buf, cap, len);
        Ok(BK_OK)
    })
}

#[allow(clippy::too_many_arguments)]
unsafe fn type_option_name(
    w: *const BkEcsWorld,
    of: Of,
    id: u32,
    field: u32,
    option: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        let opts = match &field_of(info_of(w, of, id)?, field)?.kind {
            FieldKind::Enum(o) => o,
            _ => return Err(invalid("that field is not an enum field")),
        };
        let o = opts.get(option as usize).ok_or_else(|| invalid(format!("the enum has no option {option}")))?;
        text_out(o, buf, cap, len);
        Ok(BK_OK)
    })
}

unsafe fn type_field_index(
    w: *const BkEcsWorld,
    of: Of,
    id: u32,
    name: *const c_char,
    len: usize,
    index: *mut u32,
) -> i32 {
    with(w, |w| {
        let n = text(name, len, "field name")?;
        let found = info_of(w, of, id)?.field(n);
        put(index, found.map_or(0, |i| i as u32));
        Ok(yes(found.is_some()))
    })
}

// ------------------------------------------------------------------ the world

/// Makes an empty world (with the built-in components and events). Free with `bk_ecs_world_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_new(out_world: *mut *mut BkEcsWorld) -> i32 {
    run(|| {
        let o = out(out_world, "the new world")?;
        *o = add(&WORLDS, World::new()) as *mut BkEcsWorld;
        Ok(BK_OK)
    })
}

/// Frees the handle (not from inside one of the world's own callbacks).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_free(w: *mut BkEcsWorld) -> i32 {
    if w.is_null() {
        return BK_OK;
    }
    run(|| {
        if frame_where(|x| x.handle == w as usize).is_some() {
            return Err(busy("one of its callbacks: it cannot be freed now"));
        }
        free(&WORLDS, w as usize, "world")
    })
}

/// How many world handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_world_live_handles() -> usize {
    table(&WORLDS, |t| t.len())
}

/// Makes an entity (alive, without components, last among the roots) and writes it to `*entity`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_spawn(w: *mut BkEcsWorld, entity: *mut u64) -> i32 {
    with(w, |w| {
        let o = out(entity, "the entity")?;
        *o = w.spawn().to_bits();
        Ok(BK_OK)
    })
}

/// 1 if `entity` is alive, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_alive(w: *const BkEcsWorld, entity: u64) -> i32 {
    with(w, |w| Ok(yes(w.alive(ent(entity)))))
}

/// Destroys `entity` and its descendants: 1, or 0 if it was not alive.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_destroy(w: *mut BkEcsWorld, entity: u64) -> i32 {
    with(w, |w| Ok(yes(w.destroy(ent(entity)))))
}

/// Destroys `entity` only, moving its children to its parent (or the roots) where it was, keeping their place in
/// the world: 1, or 0 if it was not alive.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_destroy_keep_children(w: *mut BkEcsWorld, entity: u64) -> i32 {
    with(w, |w| Ok(yes(w.destroy_keep_children(ent(entity)))))
}

/// Writes how many entities are alive to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_len(w: *const BkEcsWorld, count: *mut usize) -> i32 {
    with(w, |w| {
        *out(count, "the count")? = w.len();
        Ok(BK_OK)
    })
}

/// Lists the live entities by slot index.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entities(w: *const BkEcsWorld, arr: *mut u64, cap: usize, count: *mut usize) -> i32 {
    with(w, |w| list(&bits(&w.entities()), arr, cap, count))
}

/// Destroys every entity.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_clear(w: *mut BkEcsWorld) -> i32 {
    with(w, |w| {
        w.clear();
        Ok(BK_OK)
    })
}

/// Writes the world's tick (it starts at 1) to `*tick`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_tick(w: *const BkEcsWorld, tick: *mut u64) -> i32 {
    with(w, |w| {
        *out(tick, "the tick")? = w.tick();
        Ok(BK_OK)
    })
}

/// Advances the tick by one and writes the new one to `*tick` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_advance_tick(w: *mut BkEcsWorld, tick: *mut u64) -> i32 {
    with(w, |w| {
        put(tick, w.advance_tick());
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ components

/// Registers a component of `n` fields named `name` (`len` bytes) and writes its id to `*id`. Its bytes are laid
/// out like a C struct of those fields in order (bools 1 byte, enums `uint32_t`, entities `uint64_t`, vec2 two
/// floats, colours 4 bytes r, g, b, a; text kept apart).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_register(
    w: *mut BkEcsWorld,
    name: *const c_char,
    len: usize,
    fields: *const BkEcsFieldDef,
    n: usize,
    id: *mut u32,
) -> i32 {
    with(w, |w| {
        let name = text(name, len, "component name")?;
        let defs = field_defs(fields, n)?;
        let o = out(id, "the id")?;
        *o = w.register_dynamic(name, &defs).map_err(ecs)?.0;
        Ok(BK_OK)
    })
}

/// Writes the id of the component named `name` to `*id` (0 if none): 1 if there is one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_named(
    w: *const BkEcsWorld,
    name: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    type_named(w, Of::Component, name, len, id)
}

/// Lists the component ids in order.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_ids(
    w: *const BkEcsWorld,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| list(&w.component_ids().iter().map(|c| c.0).collect::<Vec<_>>(), arr, cap, count))
}

/// Describes component `id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_info(w: *const BkEcsWorld, id: u32, info: *mut BkEcsTypeInfo) -> i32 {
    type_info(w, Of::Component, id, info)
}

/// Writes component `id`'s name.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_name(
    w: *const BkEcsWorld,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_name(w, Of::Component, id, buf, cap, len)
}

/// Describes field `field` of component `id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_field(
    w: *const BkEcsWorld,
    id: u32,
    field: u32,
    info: *mut BkEcsFieldInfo,
) -> i32 {
    type_field(w, Of::Component, id, field, info)
}

/// Writes the name of field `field` of component `id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_field_name(
    w: *const BkEcsWorld,
    id: u32,
    field: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_field_name(w, Of::Component, id, field, buf, cap, len)
}

/// Writes the name of option `option` of enum field `field` of component `id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_option_name(
    w: *const BkEcsWorld,
    id: u32,
    field: u32,
    option: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_option_name(w, Of::Component, id, field, option, buf, cap, len)
}

/// Writes the index of component `id`'s field named `name` to `*index`: 1 if there is one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_field_index(
    w: *const BkEcsWorld,
    id: u32,
    name: *const c_char,
    len: usize,
    index: *mut u32,
) -> i32 {
    type_field_index(w, Of::Component, id, name, len, index)
}

/// Lists the components `entity` has, in id order.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_components_of(
    w: *const BkEcsWorld,
    entity: u64,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        list(&w.components_of(e).iter().map(|c| c.0).collect::<Vec<_>>(), arr, cap, count)
    })
}

/// Gives `entity` component `id` with its default fields: 1, or 0 if it had it already.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_add_id(w: *mut BkEcsWorld, entity: u64, id: u32) -> i32 {
    with(w, |w| w.add_id(ent(entity), ComponentId(id)).map(yes).map_err(ecs))
}

/// Takes component `id` from `entity`: 1, or 0 if it did not have it.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_remove_id(w: *mut BkEcsWorld, entity: u64, id: u32) -> i32 {
    with(w, |w| w.remove_id(ent(entity), ComponentId(id)).map(yes).map_err(ecs))
}

/// 1 if `entity` is alive and has component `id`, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_has_id(w: *const BkEcsWorld, entity: u64, id: u32) -> i32 {
    with(w, |w| Ok(yes(w.has_id(ent(entity), ComponentId(id)))))
}

/// Reads field `field` of `entity`'s component `id` into `*value` (text: its length; see `bk_ecs_get_text`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_field(
    w: *const BkEcsWorld,
    entity: u64,
    id: u32,
    field: u32,
    value: *mut BkEcsValue,
) -> i32 {
    with(w, |w| value_out(&w.get_field(ent(entity), ComponentId(id), field as usize).map_err(ecs)?, value))
}

/// Reads text field `field` of `entity`'s component `id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_text(
    w: *const BkEcsWorld,
    entity: u64,
    id: u32,
    field: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| text_value(&w.get_field(ent(entity), ComponentId(id), field as usize).map_err(ecs)?, buf, cap, len))
}

/// Writes field `field` of `entity`'s component `id` (marking the component changed); the value's kind must match.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_field(
    w: *mut BkEcsWorld,
    entity: u64,
    id: u32,
    field: u32,
    value: *const BkEcsValue,
) -> i32 {
    with(w, |w| {
        let v = to_value(read(value, "value")?)?;
        w.set_field(ent(entity), ComponentId(id), field as usize, &v).map_err(ecs)?;
        Ok(BK_OK)
    })
}

/// Copies the bytes of `entity`'s runtime-registered component `id` (`bk_ecs_component_info`'s `size`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_bytes(
    w: *const BkEcsWorld,
    entity: u64,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        let b = w.bytes(ent(entity), ComponentId(id)).map_err(ecs)?;
        let n = out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        if !buf.is_null() {
            // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
            std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len().min(cap));
        }
        *n = b.len();
        Ok(BK_OK)
    })
}

/// Replaces the bytes of `entity`'s runtime-registered component `id` (exactly its size; bools 0 or 1 and enum
/// indexes in range), marking it changed.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_bytes(
    w: *mut BkEcsWorld,
    entity: u64,
    id: u32,
    bytes: *const u8,
    len: usize,
) -> i32 {
    with(w, |w| {
        let b = slice(bytes, len, "byte")?;
        w.set_bytes(ent(entity), ComponentId(id), b).map_err(ecs)?;
        Ok(BK_OK)
    })
}

/// Writes the tick at which `entity` got component `id`: 1, or 0 if it does not have it.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_added_tick(w: *const BkEcsWorld, entity: u64, id: u32, tick: *mut u64) -> i32 {
    with(w, |w| {
        let t = w.added_tick(ent(entity), ComponentId(id));
        put(tick, t.unwrap_or(0));
        Ok(yes(t.is_some()))
    })
}

/// Writes the tick at which `entity`'s component `id` last changed: 1, or 0 if it does not have it.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_changed_tick(w: *const BkEcsWorld, entity: u64, id: u32, tick: *mut u64) -> i32 {
    with(w, |w| {
        let t = w.changed_tick(ent(entity), ComponentId(id));
        put(tick, t.unwrap_or(0));
        Ok(yes(t.is_some()))
    })
}

/// Lists the entities `*query` matches, in the dense order of the smallest `with` component (by slot index without
/// one).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_query(
    w: *const BkEcsWorld,
    query: *const BkEcsQuery,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let q = read(query, "query")?;
        let q = Query {
            with: ids(q.with, q.with_count, "with")?,
            without: ids(q.without, q.without_count, "without")?,
            changed: since(q.changed, q.changed_count, "changed")?,
            added: since(q.added, q.added_count, "added")?,
        };
        list(&bits(&w.query_entities(&q)), arr, cap, count)
    })
}

fn ids(p: *const u32, n: usize, what: &str) -> Result<Vec<ComponentId>, i32> {
    Ok(slice(p, n, what)?.iter().map(|&c| ComponentId(c)).collect())
}

fn since(p: *const BkEcsSince, n: usize, what: &str) -> Result<Vec<(ComponentId, u64)>, i32> {
    Ok(slice(p, n, what)?.iter().map(|s| (ComponentId(s.component), s.tick)).collect())
}

// ------------------------------------------------------------------ events

/// Registers an event kind of `n` fields named `name` and writes it to `*kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_register_event(
    w: *mut BkEcsWorld,
    name: *const c_char,
    len: usize,
    fields: *const BkEcsFieldDef,
    n: usize,
    kind: *mut u32,
) -> i32 {
    with(w, |w| {
        let name = text(name, len, "event name")?;
        let defs = field_defs(fields, n)?;
        let o = out(kind, "the kind")?;
        *o = w.register_event_dynamic(name, &defs).map_err(ecs)?.0;
        Ok(BK_OK)
    })
}

/// Writes the event kind named `name` to `*kind` (0 if none): 1 if there is one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_named(
    w: *const BkEcsWorld,
    name: *const c_char,
    len: usize,
    kind: *mut u32,
) -> i32 {
    type_named(w, Of::Event, name, len, kind)
}

/// Lists the event kinds in order.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_kinds(w: *const BkEcsWorld, arr: *mut u32, cap: usize, count: *mut usize) -> i32 {
    with(w, |w| list(&w.event_kinds().iter().map(|k| k.0).collect::<Vec<_>>(), arr, cap, count))
}

/// Describes event kind `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_info(w: *const BkEcsWorld, kind: u32, info: *mut BkEcsTypeInfo) -> i32 {
    type_info(w, Of::Event, kind, info)
}

/// Writes event kind `kind`'s name.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_name(
    w: *const BkEcsWorld,
    kind: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_name(w, Of::Event, kind, buf, cap, len)
}

/// Describes field `field` of event kind `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_field(
    w: *const BkEcsWorld,
    kind: u32,
    field: u32,
    info: *mut BkEcsFieldInfo,
) -> i32 {
    type_field(w, Of::Event, kind, field, info)
}

/// Writes the name of field `field` of event kind `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_field_name(
    w: *const BkEcsWorld,
    kind: u32,
    field: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_field_name(w, Of::Event, kind, field, buf, cap, len)
}

/// Writes the name of option `option` of enum field `field` of event kind `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_option_name(
    w: *const BkEcsWorld,
    kind: u32,
    field: u32,
    option: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    type_option_name(w, Of::Event, kind, field, option, buf, cap, len)
}

/// Writes the index of event kind `kind`'s field named `name` to `*index`: 1 if there is one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_field_index(
    w: *const BkEcsWorld,
    kind: u32,
    name: *const c_char,
    len: usize,
    index: *mut u32,
) -> i32 {
    type_field_index(w, Of::Event, kind, name, len, index)
}

/// Sends an event with its first `n` fields from `values` (the rest default) and writes its sequence number to
/// `*seq` (may be null). Events are kept for the step they are sent in and the next (`bk_ecs_update_events`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_send_event(
    w: *mut BkEcsWorld,
    kind: u32,
    values: *const BkEcsValue,
    n: usize,
    seq: *mut u64,
) -> i32 {
    with(w, |w| {
        let v = self::values(values, n)?;
        put(seq, w.send_event_values(EventKind(kind), &v).map_err(ecs)?);
        Ok(BK_OK)
    })
}

/// Lists the sequence numbers of the events of kind `kind` after `*cursor`, oldest first, and moves the cursor past
/// them, but only if all of them fit in `cap` (check `*count`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_read_events(
    w: *const BkEcsWorld,
    kind: u32,
    cursor: *mut BkEcsEventCursor,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| {
        let c = out(cursor, "the cursor")?;
        let mut cur = EventCursor::at(c.next);
        let seqs = w.read_event_seqs(EventKind(kind), &mut cur).map_err(ecs)?;
        list(&seqs, arr, cap, count)?;
        if seqs.len() <= cap {
            c.next = cur.next_seq();
        }
        Ok(BK_OK)
    })
}

/// Reads field `field` of the event `seq` of kind `kind` (while it is kept).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_value(
    w: *const BkEcsWorld,
    kind: u32,
    seq: u64,
    field: u32,
    value: *mut BkEcsValue,
) -> i32 {
    with(w, |w| value_out(&w.event_field(EventKind(kind), seq, field as usize).map_err(ecs)?, value))
}

/// Reads text field `field` of the event `seq` of kind `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_event_text(
    w: *const BkEcsWorld,
    kind: u32,
    seq: u64,
    field: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| text_value(&w.event_field(EventKind(kind), seq, field as usize).map_err(ecs)?, buf, cap, len))
}

/// Starts a new step for events: those from two steps ago are dropped (`bk_ecs_schedule_run` does this first).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_update_events(w: *mut BkEcsWorld) -> i32 {
    with(w, |w| {
        w.update_events();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the hierarchy

/// Writes `entity`'s parent to `*parent`: 1, or 0 (with `*parent` 0) for a root.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_parent(w: *const BkEcsWorld, entity: u64, parent: *mut u64) -> i32 {
    with(w, |w| {
        let p = w.parent(alive(w, entity)?);
        put(parent, p.map_or(0, Entity::to_bits));
        Ok(yes(p.is_some()))
    })
}

/// Lists `entity`'s children in order.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_children(
    w: *const BkEcsWorld,
    entity: u64,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| list(&bits(&w.children(alive(w, entity)?)), arr, cap, count))
}

/// Writes how many children `entity` has to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_child_count(w: *const BkEcsWorld, entity: u64, count: *mut usize) -> i32 {
    with(w, |w| {
        let n = w.child_count(alive(w, entity)?);
        *out(count, "the count")? = n;
        Ok(BK_OK)
    })
}

/// Lists the roots (entities without a parent) in order.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_roots(w: *const BkEcsWorld, arr: *mut u64, cap: usize, count: *mut usize) -> i32 {
    with(w, |w| list(&bits(&w.roots()), arr, cap, count))
}

/// Writes where `entity` is among its parent's children (or the roots) to `*index`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_sibling_index(w: *const BkEcsWorld, entity: u64, index: *mut usize) -> i32 {
    with(w, |w| {
        let i = w.sibling_index(alive(w, entity)?).unwrap_or(0);
        *out(index, "the index")? = i;
        Ok(BK_OK)
    })
}

/// Lists `entity`'s descendants in preorder (not `entity` itself).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_descendants(
    w: *const BkEcsWorld,
    entity: u64,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(w, |w| list(&bits(&w.descendants(alive(w, entity)?)), arr, cap, count))
}

/// Moves `child` under `parent` (0: to the roots) at `index` among its new siblings (counted after taking it out;
/// past the end, such as `SIZE_MAX`, puts it last). A cycle is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_parent(w: *mut BkEcsWorld, child: u64, parent: u64, index: usize) -> i32 {
    with(w, |w| {
        w.set_parent(ent(child), opt_ent(parent), index).map_err(ecs)?;
        Ok(BK_OK)
    })
}

/// Like `bk_ecs_set_parent`, but rewrites `child`'s `Transform2D` (if it has one) to keep it where it is in the world.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_parent_keep_global(
    w: *mut BkEcsWorld,
    child: u64,
    parent: u64,
    index: usize,
) -> i32 {
    with(w, |w| {
        w.set_parent_keep_global(ent(child), opt_ent(parent), index).map_err(ecs)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ transforms

/// Writes `entity`'s `Transform2D` to `*t`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_transform(w: *const BkEcsWorld, entity: u64, t: *mut BkEcsTransform) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let o = out(t, "the transform")?;
        Ok(match w.get::<Transform2D>(e) {
            Some(x) => {
                *o = transform_out(x.pos, x.angle, x.scale);
                1
            }
            None => 0,
        })
    })
}

/// Gives `entity` the `Transform2D` `*t` (added if it had none; numbers finite). Its `GlobalTransform2D` follows at
/// the next `bk_ecs_propagate_transforms`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_set_transform(w: *mut BkEcsWorld, entity: u64, t: *const BkEcsTransform) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let x = transform_in(read(t, "transform")?)?;
        w.insert(e, x);
        Ok(BK_OK)
    })
}

/// Writes `entity`'s `GlobalTransform2D` to `*t`: 1, or 0 if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_get_global_transform(w: *const BkEcsWorld, entity: u64, t: *mut BkEcsTransform) -> i32 {
    with(w, |w| {
        let e = alive(w, entity)?;
        let o = out(t, "the transform")?;
        Ok(match w.get::<GlobalTransform2D>(e) {
            Some(g) => {
                *o = global_out(g);
                1
            }
            None => 0,
        })
    })
}

/// Sets every `GlobalTransform2D` from the `Transform2D`s down the hierarchy (adding it where missing).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_propagate_transforms(w: *mut BkEcsWorld) -> i32 {
    with(w, |w| {
        propagate_transforms(w);
        Ok(BK_OK)
    })
}

/// Writes the world position of local point `p` under the world transform `*t` to `*out_p`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_transform_apply(t: *const BkEcsTransform, p: BkVec2, out_p: *mut BkVec2) -> i32 {
    run(|| {
        let g = global_in(t, "transform")?;
        if !(p.x.is_finite() && p.y.is_finite()) {
            return Err(invalid("the point must be finite"));
        }
        let q = g.apply(Vec2::new(p.x, p.y));
        *out(out_p, "the point")? = BkVec2 { x: q.x, y: q.y };
        Ok(BK_OK)
    })
}

/// Writes the world transform of a child with local transform `*local` under world transform `*parent`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_transform_compose(
    parent: *const BkEcsTransform,
    local: *const BkEcsTransform,
    out_t: *mut BkEcsTransform,
) -> i32 {
    run(|| {
        let p = global_in(parent, "parent transform")?;
        let l = transform_in(read(local, "local transform")?)?;
        *out(out_t, "the transform")? = global_out(&p.compose(&l));
        Ok(BK_OK)
    })
}

/// Writes the local transform that puts a child at world transform `*global` under world transform `*parent`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_transform_local_of(
    parent: *const BkEcsTransform,
    global: *const BkEcsTransform,
    out_t: *mut BkEcsTransform,
) -> i32 {
    run(|| {
        let p = global_in(parent, "parent transform")?;
        let g = global_in(global, "world transform")?;
        let l = p.local_of(&g);
        *out(out_t, "the transform")? = transform_out(l.pos, l.angle, l.scale);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ world text

/// Writes the world as text ("brightkiln-world 1": entities, their names and components, indented by hierarchy).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_to_text(w: *const BkEcsWorld, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(w, |w| {
        text_out(&w.to_text(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Adds the entities in world text (`len` bytes) after the existing roots and lists the new roots. Nothing is added
/// if the text is bad: `BK_ERR_INVALID`, with its 1-based line in `*line` (may be null).
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn bk_ecs_world_load_text(
    w: *mut BkEcsWorld,
    text_in: *const c_char,
    len: usize,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
    line: *mut u32,
) -> i32 {
    with(w, |w| {
        text_pos(None);
        let t = text(text_in, len, "world text")?;
        put(line, 0);
        let r = w.load_text(t).map_err(|e| text_error(e, line))?;
        list(&bits(&r), roots, cap, count)
    })
}

/// Writes the world text to the file at `path` (`len` bytes of UTF-8): `BK_ERR_IO` if that fails.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_save(w: *const BkEcsWorld, path: *const c_char, len: usize) -> i32 {
    with(w, |w| {
        text_pos(None);
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        w.save(&p).map_err(|e| text_error(e, std::ptr::null_mut()))?;
        Ok(BK_OK)
    })
}

/// Like `bk_ecs_world_load_text` with the text of the file at `path`: `BK_ERR_IO` (line 0) if it cannot be read.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn bk_ecs_world_load(
    w: *mut BkEcsWorld,
    path: *const c_char,
    len: usize,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
    line: *mut u32,
) -> i32 {
    bk_ecs_world_load_ctl(w, path, len, std::ptr::null(), roots, cap, count, line)
}

/// `bk_ecs_world_load` with a control (null: none): once its cancel flag is set (from any thread; checked every
/// 1024 lines and every 256 entities), the call stops with `BK_ERR_CANCELLED` (line 0) and the world is as before.
/// The control's threads are not used.
#[no_mangle]
#[allow(clippy::too_many_arguments)] // the C ABI cannot group them; bk_ecs_world_load's 7 and the control
pub unsafe extern "C" fn bk_ecs_world_load_ctl(
    w: *mut BkEcsWorld,
    path: *const c_char,
    len: usize,
    control: *const BkControl,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
    line: *mut u32,
) -> i32 {
    with(w, |w| {
        text_pos(None);
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        put(line, 0);
        let run = control_runner(control)?;
        let r = w.load_on(&p, &run).map_err(|e| text_error(e, line))?;
        list(&bits(&r), roots, cap, count)
    })
}

/// Writes the line and column (1-based; column 0 when the error is about a whole line) of the last world text call
/// on this thread (`bk_ecs_world_load_text`, `bk_ecs_world_load`, `bk_ecs_world_save`) that failed at a place in
/// the text: 1, or 0 (both set to 0) when that call succeeded or failed otherwise. Either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_text_error_position(line: *mut u32, column: *mut u32) -> i32 {
    let p = TEXT_POS.with(|t| t.get());
    let (l, c) = p.unwrap_or((0, 0));
    put(line, l);
    put(column, c);
    yes(p.is_some())
}

/// Writes the world as text with no prefabs: every entity in full (header "brightkiln-world 1").
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_to_text_flat(
    w: *const BkEcsWorld,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        text_out(&w.to_text_flat(), buf, cap, len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ prefabs

/// A prefab call's error: `BK_ERR_INVALID` with its message.
fn prefab_error(e: WorldTextError) -> i32 {
    text_pos(None);
    invalid(e.message)
}

/// Makes the entity `root` (with its children) the prefab `name` (`len` bytes of UTF-8, any characters, not
/// empty), replacing a prefab of that name (its instances are updated). The root's name is not part of the prefab;
/// the root becomes an instance of it. A root that is an instance of another prefab gives a variant of that one.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_define(w: *mut BkEcsWorld, name: *const c_char, len: usize, root: u64) -> i32 {
    with(w, |w| {
        let n = text(name, len, "prefab name")?;
        w.define_prefab(n, ent(root)).map_err(prefab_error)?;
        Ok(BK_OK)
    })
}

/// Makes a new instance of the prefab `name` under `parent` (0: a new root), named after the prefab, and writes it
/// to `*entity`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_instantiate(
    w: *mut BkEcsWorld,
    name: *const c_char,
    len: usize,
    parent: u64,
    entity: *mut u64,
) -> i32 {
    with(w, |w| {
        let o = out(entity, "the entity")?;
        let n = text(name, len, "prefab name")?;
        *o = w.instantiate(n, opt_ent(parent)).map_err(prefab_error)?.to_bits();
        Ok(BK_OK)
    })
}

/// Removes the prefab `name`: 1, or 0 if there is none. Its instances become plain entities. A prefab another
/// prefab is made from cannot be removed (`BK_ERR_INVALID`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_remove(w: *mut BkEcsWorld, name: *const c_char, len: usize) -> i32 {
    with(w, |w| {
        let n = text(name, len, "prefab name")?;
        Ok(yes(w.remove_prefab(n).map_err(prefab_error)?))
    })
}

/// Makes the instance root `entity` a plain entity (its prefab no longer updates it): 1, or 0 if it is not an
/// instance root.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_unlink(w: *mut BkEcsWorld, entity: u64) -> i32 {
    with(w, |w| Ok(yes(w.unlink(ent(entity)))))
}

/// Writes how many prefabs the world has to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_count(w: *const BkEcsWorld, count: *mut usize) -> i32 {
    with(w, |w| {
        *out(count, "the count")? = w.prefab_names().len();
        Ok(BK_OK)
    })
}

/// Writes the name of prefab `index` (from 0, in name order) as UTF-8: up to `cap` bytes to `buf`, the full
/// length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_name(
    w: *const BkEcsWorld,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        out(len, "the length")?;
        let names = w.prefab_names();
        let n = names.len();
        let s = names.get(index).ok_or_else(|| {
            invalid(format!("no prefab at index {index} (the world has {n} prefab{})", if n == 1 { "" } else { "s" }))
        })?;
        text_out(s, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the name of the prefab `entity` is an instance root of (as `bk_ecs_prefab_name`): 1, or 0 (length 0)
/// if it is not an instance root.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_prefab_of(
    w: *const BkEcsWorld,
    entity: u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(w, |w| {
        out(len, "the length")?;
        match w.prefab_of(ent(entity)) {
            Some(s) => {
                text_out(&s, buf, cap, len);
                Ok(1)
            }
            None => {
                put(len, 0);
                Ok(0)
            }
        }
    })
}

// ------------------------------------------------------------------ commands

/// A C command callback as a Rust command.
struct CCommand(BkEcsCommandFn);

// SAFETY: the caller of `bk_ecs_cmd_push` promises the callbacks and `user` may be used from any thread that
// applies the commands.
unsafe impl Send for CCommand {}

impl CCommand {
    fn call(self, w: &mut World) {
        if let Some(f) = self.0.run {
            let h = top_world();
            let _p = push(Frame { handle: h, world: w, ctx: 0, ctx_ptr: std::ptr::null_mut(), cmds: 0 });
            // SAFETY: the callback was given for this purpose; the world is lent for the call.
            unsafe { f(self.0.user, h as *mut BkEcsWorld) };
        }
    }
}

impl Drop for CCommand {
    fn drop(&mut self) {
        if let Some(f) = self.0.release {
            // SAFETY: as in `call`; called once.
            unsafe { f(self.0.user) };
        }
    }
}

/// Makes an empty set of commands for `w` (entities they spawn are made in it at once). Free with
/// `bk_ecs_commands_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_commands_new(w: *const BkEcsWorld, out_cmds: *mut *mut BkEcsCommands) -> i32 {
    with(w, |w| {
        let o = out(out_cmds, "the new commands")?;
        *o = add(&COMMANDS, w.commands()) as *mut BkEcsCommands;
        Ok(BK_OK)
    })
}

/// Frees the handle, dropping the changes it still holds (entities it spawned stay). A system's commands are not
/// freed (`BK_ERR_INVALID`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_commands_free(c: *mut BkEcsCommands) -> i32 {
    if c.is_null() {
        return BK_OK;
    }
    run(|| {
        if frame_where(|x| x.cmds == c as usize).is_some() {
            return Err(invalid("a system's commands belong to its context: they cannot be freed"));
        }
        free(&COMMANDS, c as usize, "commands")
    })
}

/// How many commands handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_commands_live_handles() -> usize {
    table(&COMMANDS, |t| t.len())
}

/// Writes how many changes wait to `*count` (spawns are not counted: they happened already).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_commands_len(c: *const BkEcsCommands, count: *mut usize) -> i32 {
    with_cmds(c, |c| {
        *out(count, "the count")? = c.len();
        Ok(BK_OK)
    })
}

/// Makes an entity now and writes it to `*entity`; its `Spawned` event is sent when the commands are applied.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_spawn(c: *mut BkEcsCommands, entity: *mut u64) -> i32 {
    with_cmds(c, |c| {
        let o = out(entity, "the entity")?;
        *o = c.spawn().to_bits();
        Ok(BK_OK)
    })
}

/// Records destroying `entity` and its descendants.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_destroy(c: *mut BkEcsCommands, entity: u64) -> i32 {
    with_cmds(c, |c| {
        c.destroy(ent(entity));
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_destroy_keep_children`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_destroy_keep_children(c: *mut BkEcsCommands, entity: u64) -> i32 {
    with_cmds(c, |c| {
        c.destroy_keep_children(ent(entity));
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_add_id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_add_id(c: *mut BkEcsCommands, entity: u64, id: u32) -> i32 {
    with_cmds(c, |c| {
        c.add_id(ent(entity), ComponentId(id));
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_remove_id`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_remove_id(c: *mut BkEcsCommands, entity: u64, id: u32) -> i32 {
    with_cmds(c, |c| {
        c.remove_id(ent(entity), ComponentId(id));
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_set_field` (the value, text included, is copied now; a change that no longer applies is skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_set_field(
    c: *mut BkEcsCommands,
    entity: u64,
    id: u32,
    field: u32,
    value: *const BkEcsValue,
) -> i32 {
    with_cmds(c, |c| {
        let v = to_value(read(value, "value")?)?;
        c.set_field(ent(entity), ComponentId(id), field as usize, v);
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_set_parent`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_set_parent(c: *mut BkEcsCommands, child: u64, parent: u64, index: usize) -> i32 {
    with_cmds(c, |c| {
        c.set_parent(ent(child), opt_ent(parent), index);
        Ok(BK_OK)
    })
}

/// Records `bk_ecs_send_event` (values copied now).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_send_event(
    c: *mut BkEcsCommands,
    kind: u32,
    values: *const BkEcsValue,
    n: usize,
) -> i32 {
    with_cmds(c, |c| {
        let v = self::values(values, n)?;
        c.push(move |w: &mut World| {
            let _ = w.send_event_values(EventKind(kind), &v);
        });
        Ok(BK_OK)
    })
}

/// Records a call of `f->run` with the world when the commands are applied. The commands keep a copy of `*f`;
/// `release` is called once afterwards (or when they are freed unapplied, or at once if this call fails).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_cmd_push(c: *mut BkEcsCommands, f: *const BkEcsCommandFn) -> i32 {
    run(|| {
        let f = CCommand(*read(f, "command callback")?);
        if f.0.run.is_none() {
            return Err(fail(BK_ERR_NULL, "a command callback needs its run function"));
        }
        on_cmds(c as usize, |c| {
            c.push(move |w: &mut World| f.call(w));
            Ok(BK_OK)
        })
    })
}

/// Applies the commands to `w` in order and empties them (`BK_ERR_INVALID` if they belong to another world).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_apply(w: *mut BkEcsWorld, c: *mut BkEcsCommands) -> i32 {
    run(|| {
        let mut taken = None;
        on_cmds(c as usize, |c| {
            taken = Some(c.take());
            Ok(BK_OK)
        })?;
        let mut cmds = taken.expect("set above");
        on_world(w as usize, |w| w.apply(&mut cmds).map(|_| BK_OK).map_err(ecs))
    })
}

// ------------------------------------------------------------------ schedules

/// A C system as a Rust one.
struct CSystem(BkEcsSystem);

// SAFETY: the caller of `bk_ecs_schedule_add` promises the callbacks and `user` may be used from any thread that
// runs the schedule (one at a time: it is locked around every call).
unsafe impl Send for CSystem {}

impl System for CSystem {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        let Some(f) = self.0.run else { return };
        let h = top_world();
        let ctx_h = next_handle();
        let _p = push(Frame { handle: h, world, ctx: ctx_h, ctx_ptr: ctx, cmds: next_handle() });
        // SAFETY: the callback was given for this purpose; the world and context are lent for the call.
        unsafe { f(self.0.user, h as *mut BkEcsWorld, ctx_h as *mut BkEcsSystemCtx) };
    }
}

impl Drop for CSystem {
    fn drop(&mut self) {
        if let Some(f) = self.0.release {
            // SAFETY: as in `run`; called once.
            unsafe { f(self.0.user) };
        }
    }
}

fn system_arg(s: *const BkEcsSystem) -> Result<CSystem, i32> {
    let s = CSystem(*read(s, "system")?);
    if s.0.run.is_none() {
        return Err(fail(BK_ERR_NULL, "a system needs its run function"));
    }
    Ok(s)
}

/// Makes an empty schedule. Free with `bk_ecs_schedule_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_new(out_s: *mut *mut BkEcsSchedule) -> i32 {
    run(|| {
        let o = out(out_s, "the new schedule")?;
        *o = add(&SCHEDULES, Schedule::new()) as *mut BkEcsSchedule;
        Ok(BK_OK)
    })
}

/// Frees the handle (releasing its systems), not from inside one of its systems.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_free(s: *mut BkEcsSchedule) -> i32 {
    if s.is_null() {
        return BK_OK;
    }
    run(|| {
        if RUNNING.with(|r| r.borrow().contains(&(s as usize))) {
            return Err(invalid("this schedule is busy: the call came from inside one of its systems"));
        }
        free(&SCHEDULES, s as usize, "schedule")
    })
}

/// How many schedule handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_schedule_live_handles() -> usize {
    table(&SCHEDULES, |t| t.len())
}

/// Adds system `*system` named `name` at the end. Names follow the component name rules and are unique in a schedule.
/// The schedule keeps a copy of `*system`; if the call fails, `release` is called at once.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_add(
    s: *mut BkEcsSchedule,
    name: *const c_char,
    len: usize,
    system: *const BkEcsSystem,
) -> i32 {
    run(|| {
        let sys = system_arg(system)?;
        let name = text(name, len, "system name")?;
        sched_run(s, |s| s.add(name, sys).map(|_| BK_OK).map_err(ecs))
    })
}

/// Like `bk_ecs_schedule_add`, just before the system named `anchor`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_add_before(
    s: *mut BkEcsSchedule,
    anchor: *const c_char,
    anchor_len: usize,
    name: *const c_char,
    len: usize,
    system: *const BkEcsSystem,
) -> i32 {
    run(|| {
        let sys = system_arg(system)?;
        let a = text(anchor, anchor_len, "anchor name")?;
        let name = text(name, len, "system name")?;
        sched_run(s, |s| s.add_before(a, name, sys).map(|_| BK_OK).map_err(ecs))
    })
}

/// Like `bk_ecs_schedule_add`, just after the system named `anchor`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_add_after(
    s: *mut BkEcsSchedule,
    anchor: *const c_char,
    anchor_len: usize,
    name: *const c_char,
    len: usize,
    system: *const BkEcsSystem,
) -> i32 {
    run(|| {
        let sys = system_arg(system)?;
        let a = text(anchor, anchor_len, "anchor name")?;
        let name = text(name, len, "system name")?;
        sched_run(s, |s| s.add_after(a, name, sys).map(|_| BK_OK).map_err(ecs))
    })
}

fn sched_run(h: *mut BkEcsSchedule, f: impl FnOnce(&mut Schedule) -> Result<i32, i32>) -> Result<i32, i32> {
    let h = h as usize;
    if h != 0 && RUNNING.with(|r| r.borrow().contains(&h)) {
        return Err(invalid("this schedule is busy: the call came from inside one of its systems"));
    }
    let s = find(&SCHEDULES, h, "schedule")?;
    let mut s = lock(&s);
    f(&mut s)
}

/// Removes (and releases) the system named `name`: 1, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_remove(s: *mut BkEcsSchedule, name: *const c_char, len: usize) -> i32 {
    with_sched(s, |s| Ok(yes(s.remove(text(name, len, "system name")?))))
}

/// 1 if the schedule has a system named `name`, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_contains(s: *const BkEcsSchedule, name: *const c_char, len: usize) -> i32 {
    with_sched(s, |s| Ok(yes(s.contains(text(name, len, "system name")?))))
}

/// Writes how many systems the schedule has to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_len(s: *const BkEcsSchedule, count: *mut usize) -> i32 {
    with_sched(s, |s| {
        *out(count, "the count")? = s.len();
        Ok(BK_OK)
    })
}

/// Writes the name of system number `index` (in run order).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_name(
    s: *const BkEcsSchedule,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_sched(s, |s| {
        let names = s.names();
        let n = names.get(index).ok_or_else(|| invalid(format!("the schedule has no system {index}")))?;
        text_out(n, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the tick of the last run of the system named `name` (0 before its first) to `*tick`: 1, or 0 if there
/// is no such system.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_last_run(
    s: *const BkEcsSchedule,
    name: *const c_char,
    len: usize,
    tick: *mut u64,
) -> i32 {
    with_sched(s, |s| {
        let t = s.last_run(text(name, len, "system name")?);
        put(tick, t.unwrap_or(0));
        Ok(yes(t.is_some()))
    })
}

/// Runs one step of `dt` seconds (finite, not negative): starts a new step for events, then for each system in
/// order advances the tick, runs it and applies its commands.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_schedule_run(s: *mut BkEcsSchedule, w: *mut BkEcsWorld, dt: f32) -> i32 {
    run(|| {
        if dt.is_nan() || dt.is_infinite() || dt < 0.0 {
            return Err(invalid("dt must be finite and not negative"));
        }
        let wh = w as usize;
        if wh != 0 && frame_where(|x| x.handle == wh).is_some() {
            return Err(busy("one of its callbacks: a schedule cannot run on it now"));
        }
        let sh = s as usize;
        sched_run(s, |sched| {
            RUNNING.with(|r| r.borrow_mut().push(sh));
            struct Done;
            impl Drop for Done {
                fn drop(&mut self) {
                    RUNNING.with(|r| r.borrow_mut().pop());
                }
            }
            let _done = Done;
            on_world(wh, |w| sched.run(w, dt).map(|_| BK_OK).map_err(ecs))
        })
    })
}

// ------------------------------------------------------------------ system contexts

/// Writes the step length the system runs for to `*dt`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_ctx_dt(ctx: *mut BkEcsSystemCtx, dt: *mut f32) -> i32 {
    with_ctx(ctx, |_, c| {
        *out(dt, "dt")? = c.dt;
        Ok(BK_OK)
    })
}

/// Writes the tick of the system's previous run (0 on its first) to `*last_run` and of this run to `*this_run`
/// (either may be null): ask for changes after `last_run`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_ctx_ticks(ctx: *mut BkEcsSystemCtx, last_run: *mut u64, this_run: *mut u64) -> i32 {
    with_ctx(ctx, |_, c| {
        put(last_run, c.last_run);
        put(this_run, c.this_run);
        Ok(BK_OK)
    })
}

/// Writes the system's commands to `*out_cmds`: applied after it returns, usable only while it runs, never freed.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_ctx_commands(ctx: *mut BkEcsSystemCtx, out_cmds: *mut *mut BkEcsCommands) -> i32 {
    run(|| {
        let h = ctx as usize;
        let o = out(out_cmds, "the commands")?;
        if h == 0 {
            return Err(fail(BK_ERR_NULL, "the system context is null"));
        }
        let fr = frame_where(|x| x.ctx == h).ok_or_else(|| {
            fail(BK_ERR_HANDLE, "that is not a live system context: it is valid only while its system runs")
        })?;
        *o = fr.cmds as *mut BkEcsCommands;
        Ok(BK_OK)
    })
}

/// Lists the sequence numbers of the events of kind `kind` sent since this system last read them (each one once,
/// if it runs at least every other step), but marks them read only if all fit in `cap` (check `*count`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_ctx_read_events(
    ctx: *mut BkEcsSystemCtx,
    kind: u32,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_ctx(ctx, |w, c| {
        let k = EventKind(kind);
        let mut cur = c.cursor(k);
        let seqs = w.read_event_seqs(k, &mut cur).map_err(ecs)?;
        list(&seqs, arr, cap, count)?;
        if seqs.len() <= cap {
            c.set_cursor(k, cur);
        }
        Ok(BK_OK)
    })
}
