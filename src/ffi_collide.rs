//! C interface to 2D collision (see `collide/mod.rs` for how it behaves): shapes, contacts, raycasts, swept casts, a
//! spatial grid and move-and-slide.
//!
//! **Shapes** are plain values (`BkCollideShape`), checked on every call: a shape with a NaN or infinite number, a
//! negative radius, the wrong `count` for its kind, or a polygon that is not strictly convex is `BK_ERR_INVALID`.
//! Fill one by hand or with `bk_collide_rect`, `bk_collide_circle`, `bk_collide_segment`, `bk_collide_polygon`,
//! `bk_collide_rotated_rect` or `bk_collide_regular`. Shapes the API writes have their unused points zeroed, rect
//! corners in order (`points[0]` the min) and polygon points going clockwise on screen.
//!
//! **Grid handles** follow the gamepad API's rules: a `BkCollideGrid` is a number looked up in a table, never reused,
//! so a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Shape ids** (`uint32_t`) count up from 1 and are never reused, even after `bk_collide_grid_clear`; 0 is never an
//! id, so it means "none" where an id is optional. An id that names no shape (removed, or never handed out) is not an
//! error: the calls about one shape answer 0 for it.
//!
//! **Layers and filters.** Each shape is on layers (`layer`, a bit set, `BK_COLLIDE_DEFAULT_LAYER` at first) and
//! collides with the layers in its `mask` (`BK_COLLIDE_ALL_LAYERS` at first); see `bk_collide_grid_set_layers`.
//! Pairs and contacts list two shapes only when each one's mask holds a layer of the other. Queries, casts and slides
//! take `ignore`, an id to pass through (the moving shape itself, if it is in the grid; 0 ignores nothing), and
//! `mask`: only shapes on a layer in `mask` are looked at, and when `ignore` names a shape, only those on a layer in
//! its mask too, so asking as a shape follows its layers. Pass `BK_COLLIDE_ALL_LAYERS` to look at every layer.
//!
//! **Results.** Functions return 0 or a negative `BK_ERR_*` code with a message for `bk_last_error_message`; the yes/no
//! functions return 1 or 0 (and fill their out-structs, which may be null, only on 1). Lists come back as
//! `bk_actions_conflicts` gives them: up to `cap` items to the array (which may be null when `cap` is 0), sorted by id,
//! with how many there are in all to `*count` (which can be more than `cap`).

use crate::collide::{
    collide, overlaps, CastHit, Contact, GridError, PolygonError, QueryFilter, RayHit, Shape, ShapeId, SlideHit,
    SlideOptions, SlideResult, SpatialGrid, Vec2, ALL_LAYERS, DEFAULT_LAYER, MAX_POLYGON_POINTS,
};
use crate::{next_handle, set_last_error, BK_ERR_HANDLE, BK_ERR_INVALID, BK_ERR_NULL, BK_ERR_PANIC, BK_OK};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

/// A rectangle: `points[0]` and `points[1]` are opposite corners (`count` 2).
pub const BK_COLLIDE_RECT: u32 = 0;
/// A circle: `points[0]` is the center and `radius` (not negative) the radius (`count` 1).
pub const BK_COLLIDE_CIRCLE: u32 = 1;
/// A strictly convex polygon of `count` points (3 to `BK_COLLIDE_MAX_POLYGON_POINTS`), going either way round.
pub const BK_COLLIDE_POLYGON: u32 = 2;
/// A segment from `points[0]` to `points[1]` (`count` 2), with no thickness.
pub const BK_COLLIDE_SEGMENT: u32 = 3;
/// The most points a polygon can have.
pub const BK_COLLIDE_MAX_POLYGON_POINTS: u32 = 8;
/// Every layer: a mask that looks at everything, and every shape's mask at first.
pub const BK_COLLIDE_ALL_LAYERS: u32 = u32::MAX;
/// The layer every shape is on at first.
pub const BK_COLLIDE_DEFAULT_LAYER: u32 = 1;

/// A point or a vector, in screen coordinates (y down).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkVec2 {
    /// Across, to the right.
    pub x: f32,
    /// Down the screen.
    pub y: f32,
}

/// A shape to test for collision (see `BK_COLLIDE_*` for what each kind uses; the rest is ignored).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollideShape {
    /// A `BK_COLLIDE_*`.
    pub kind: u32,
    /// How many of `points` the shape uses.
    pub count: u32,
    /// A circle's radius; 0 for the other kinds.
    pub radius: f32,
    /// A polygon's (or segment's) points; the first `count` are used.
    pub points: [BkVec2; 8],
}

/// How two overlapping shapes meet (`bk_collide_contact`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollideContact {
    /// Unit vector from the first shape toward the second.
    pub normal: BkVec2,
    /// How far the shapes overlap along `normal` (0 when they only touch).
    pub depth: f32,
    /// 1 or 2.
    pub point_count: u32,
    /// Contact points; the ones past `point_count` are zero.
    pub points: [BkVec2; 2],
}

/// Where a cast segment first meets a shape (`bk_collide_raycast`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollideRayHit {
    /// How far along the cast, 0 (its start) to 1 (its end).
    pub t: f32,
    /// The point hit.
    pub point: BkVec2,
    /// Unit surface normal there, facing back toward the cast; zero when `inside`.
    pub normal: BkVec2,
    /// 1 if the cast started inside the shape (then `t` is 0 and `point` the start).
    pub inside: u32,
}

/// Where a moving shape first meets another (`bk_collide_cast`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollideCastHit {
    /// How far along the motion, 0 to 1.
    pub t: f32,
    /// The contact point on the other shape's surface.
    pub point: BkVec2,
    /// Unit normal of the other shape's surface there, facing the moving shape.
    pub normal: BkVec2,
    /// 1 if the shapes already overlapped and the motion goes further in (then `t` is 0 and `normal` the way out).
    pub start_overlap: u32,
}

/// Two overlapping shapes of a grid, `a < b` (`bk_collide_grid_pairs`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollidePair {
    /// The first shape's id.
    pub a: u32,
    /// The second shape's id.
    pub b: u32,
}

/// Two overlapping shapes of a grid, `a < b`, and how they meet, normal from `a` to `b` (`bk_collide_grid_contacts`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkCollidePairContact {
    /// The first shape's id.
    pub a: u32,
    /// The second shape's id.
    pub b: u32,
    /// How they meet.
    pub contact: BkCollideContact,
}

/// Settings for `bk_collide_grid_move_and_slide`; `bk_collide_slide_defaults` fills in the defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BkSlideOptions {
    /// Which way is up, for telling floors from walls and ceilings. Default (0, -1); zero or not finite counts as that.
    pub up: BkVec2,
    /// The most sweeps in one move. Default 4; 0 counts as 1.
    pub max_iterations: u32,
    /// How far the shape stops short of what it hits. Default 0.01; finite and not negative.
    pub skin: f32,
    /// The steepest slope, in degrees from flat, that counts as floor. Default 45; finite.
    pub floor_max_angle: f32,
}

/// One thing a slide ran into.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkSlideHit {
    /// The shape's id.
    pub id: u32,
    /// Unit surface normal there, facing the moving shape.
    pub normal: BkVec2,
    /// The contact point.
    pub point: BkVec2,
}

/// What `bk_collide_grid_move_and_slide` did (the hits are returned beside it).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkSlideResult {
    /// The moved shape's center: where it started plus `delta`.
    pub position: BkVec2,
    /// How far the shape moved in all.
    pub delta: BkVec2,
    /// 1 if it hit something flat enough to stand on.
    pub on_floor: u32,
    /// 1 if it hit something too steep for floor or ceiling.
    pub on_wall: u32,
    /// 1 if it hit something above it.
    pub on_ceiling: u32,
    /// 1 if `floor_normal` is set.
    pub has_floor_normal: u32,
    /// The normal of the floor hit that faces most nearly up (zero if none).
    pub floor_normal: BkVec2,
}

/// A spatial grid of shapes.
#[allow(dead_code)]
pub struct BkCollideGrid {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

type Table = HashMap<usize, Arc<Mutex<SpatialGrid>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

pub(crate) fn fail(code: i32, msg: impl Into<String>) -> i32 {
    set_last_error(msg);
    code
}

pub(crate) fn invalid(msg: impl Into<String>) -> i32 {
    fail(BK_ERR_INVALID, msg)
}

/// Whether `h` is a live grid handle, without setting an error.
pub(crate) fn live(h: usize) -> bool {
    table(|t| t.contains_key(&h))
}

pub(crate) fn find(h: *const BkCollideGrid) -> Result<Arc<Mutex<SpatialGrid>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the grid handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live grid handle: it was freed already, never made, or is another kind")
    })
}

pub(crate) fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's collision code panicked (this is a bug; please report it)")
        }
    }
}

/// Runs the body of a C function with the grid locked: errors are codes (message set), a panic is `BK_ERR_PANIC`.
fn with(h: *const BkCollideGrid, f: impl FnOnce(&mut SpatialGrid) -> Result<i32, i32>) -> i32 {
    run(|| {
        let g = find(h)?;
        let mut g = lock(&g);
        f(&mut g)
    })
}

pub(crate) fn out<'a, T>(p: *mut T, what: &str) -> Result<&'a mut T, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for writes.
    unsafe { p.as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, format!("the pointer for {what} is null")))
}

pub(crate) fn put<T>(p: *mut T, v: T) {
    // SAFETY: as for `out`; null means "not wanted".
    if let Some(p) = unsafe { p.as_mut() } {
        *p = v;
    }
}

pub(crate) fn v(p: BkVec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

pub(crate) fn c(p: Vec2) -> BkVec2 {
    BkVec2 { x: p.x, y: p.y }
}

pub(crate) fn finite(p: BkVec2, what: &str) -> Result<Vec2, i32> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(v(p))
    } else {
        Err(invalid(format!("the {what} is not finite")))
    }
}

fn polygon_error(e: PolygonError) -> i32 {
    invalid(e.to_string())
}

/// The Rust shape for a C one, checked.
pub(crate) fn to_shape(s: &BkCollideShape) -> Result<Shape, i32> {
    let want = |n: u32, kind: &str| {
        if s.count == n {
            Ok(())
        } else {
            Err(invalid(format!("a {kind} shape has a count of {n}, not {}", s.count)))
        }
    };
    let pt = |i: usize| finite(s.points[i], "shape");
    match s.kind {
        BK_COLLIDE_RECT => {
            want(2, "rect")?;
            let (a, b) = (pt(0)?, pt(1)?);
            Ok(Shape::Rect(crate::collide::Aabb::from_corners(a, b)))
        }
        BK_COLLIDE_CIRCLE => {
            want(1, "circle")?;
            let center = pt(0)?;
            if !s.radius.is_finite() || s.radius < 0.0 {
                return Err(invalid("a circle's radius must be a finite number, not negative"));
            }
            Ok(Shape::circle(center, s.radius))
        }
        BK_COLLIDE_SEGMENT => {
            want(2, "segment")?;
            Ok(Shape::segment(pt(0)?, pt(1)?))
        }
        BK_COLLIDE_POLYGON => {
            if s.count as usize > MAX_POLYGON_POINTS {
                return Err(polygon_error(PolygonError::TooMany));
            }
            let pts: Vec<Vec2> = s.points[..s.count as usize].iter().map(|&p| v(p)).collect();
            Shape::polygon(&pts).map_err(polygon_error)
        }
        k => Err(invalid(format!("{k} is not a shape kind (BK_COLLIDE_*)"))),
    }
}

/// The C shape for a Rust one.
pub(crate) fn from_shape(s: &Shape) -> BkCollideShape {
    let mut o = BkCollideShape::default();
    let mut set = |pts: &[Vec2]| {
        for (k, &p) in pts.iter().enumerate() {
            o.points[k] = c(p);
        }
        pts.len() as u32
    };
    let (kind, count) = match s {
        Shape::Rect(r) => (BK_COLLIDE_RECT, set(&[r.min, r.max])),
        Shape::Circle(ci) => (BK_COLLIDE_CIRCLE, set(&[ci.center])),
        Shape::Segment(sg) => (BK_COLLIDE_SEGMENT, set(&[sg.a, sg.b])),
        Shape::Polygon(p) => (BK_COLLIDE_POLYGON, set(p.points())),
    };
    if let Shape::Circle(ci) = s {
        o.radius = ci.radius;
    }
    o.kind = kind;
    o.count = count;
    o
}

pub(crate) fn shape_arg(p: *const BkCollideShape, what: &str) -> Result<Shape, i32> {
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    // SAFETY: the caller promises a non-null pointer to a readable shape; it is copied (it may alias an output).
    let s = unsafe { std::ptr::read(p) };
    to_shape(&s)
}

fn write_shape(p: *mut BkCollideShape, s: &Shape) -> Result<i32, i32> {
    *out(p, "the shape")? = from_shape(s);
    Ok(BK_OK)
}

pub(crate) fn contact(k: &Contact) -> BkCollideContact {
    BkCollideContact {
        normal: c(k.normal),
        depth: k.depth,
        point_count: u32::from(k.point_count),
        points: [c(k.points[0]), c(k.points[1])],
    }
}

pub(crate) fn ray_hit(h: &RayHit) -> BkCollideRayHit {
    BkCollideRayHit { t: h.t, point: c(h.point), normal: c(h.normal), inside: u32::from(h.inside) }
}

pub(crate) fn cast_hit(h: &CastHit) -> BkCollideCastHit {
    BkCollideCastHit { t: h.t, point: c(h.point), normal: c(h.normal), start_overlap: u32::from(h.start_overlap) }
}

pub(crate) fn slide_hit(h: &SlideHit) -> BkSlideHit {
    BkSlideHit { id: h.id.get(), normal: c(h.normal), point: c(h.point) }
}

/// The Rust slide options for C ones (null for the defaults), checked.
pub(crate) fn slide_options(options: *const BkSlideOptions) -> Result<SlideOptions, i32> {
    // SAFETY: the caller promises a non-null pointer to readable options.
    Ok(match unsafe { options.as_ref() } {
        None => SlideOptions::default(),
        Some(o) => {
            if !o.skin.is_finite() || o.skin < 0.0 {
                return Err(invalid("the skin must be a finite number, not negative"));
            }
            if !o.floor_max_angle.is_finite() {
                return Err(invalid("the floor angle is not finite"));
            }
            SlideOptions {
                up: v(o.up),
                max_iterations: o.max_iterations,
                skin: o.skin,
                floor_max_angle: o.floor_max_angle,
            }
        }
    })
}

pub(crate) fn slide_result(done: &SlideResult) -> BkSlideResult {
    BkSlideResult {
        position: c(done.position),
        delta: c(done.delta),
        on_floor: u32::from(done.on_floor),
        on_wall: u32::from(done.on_wall),
        on_ceiling: u32::from(done.on_ceiling),
        has_floor_normal: u32::from(done.floor_normal.is_some()),
        floor_normal: c(done.floor_normal.unwrap_or(Vec2::ZERO)),
    }
}

pub(crate) fn yes(b: bool) -> i32 {
    i32::from(b)
}

/// Writes `items` to `(arr, cap)` and their number to `*count`.
pub(crate) fn list<T: Copy>(items: &[T], arr: *mut T, cap: usize, count: *mut usize) -> Result<i32, i32> {
    let n = out(count, "the count")?;
    if arr.is_null() && cap > 0 {
        return Err(fail(BK_ERR_NULL, "the array is null"));
    }
    for (k, item) in items.iter().take(cap).enumerate() {
        // SAFETY: the caller promises `cap` writable items at a non-null `arr`.
        unsafe { *arr.add(k) = *item };
    }
    *n = items.len();
    Ok(BK_OK)
}

pub(crate) fn ids(found: impl IntoIterator<Item = ShapeId>) -> Vec<u32> {
    found.into_iter().map(ShapeId::get).collect()
}

pub(crate) fn filter(ignore: u32, mask: u32) -> QueryFilter {
    QueryFilter { ignore: (ignore != 0).then_some(ShapeId(ignore)), mask }
}

const _: () = assert!(BK_COLLIDE_ALL_LAYERS == ALL_LAYERS && BK_COLLIDE_DEFAULT_LAYER == DEFAULT_LAYER);

fn grid_error(e: GridError) -> i32 {
    invalid(e.to_string())
}

// ------------------------------------------------------------------ shapes

/// Fills `*out` with the rectangle at `(x, y)` (top left) of size `w` by `h` (a negative size goes the other way).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_rect(x: f32, y: f32, w: f32, h: f32, out: *mut BkCollideShape) -> i32 {
    run(|| {
        let s = BkCollideShape {
            kind: BK_COLLIDE_RECT,
            count: 2,
            points: {
                let mut p = [BkVec2::default(); 8];
                p[0] = BkVec2 { x, y };
                p[1] = BkVec2 { x: x + w, y: y + h };
                p
            },
            ..Default::default()
        };
        write_shape(out, &to_shape(&s)?)
    })
}

/// Fills `*out` with a circle; the radius must be finite and not negative.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_circle(center: BkVec2, radius: f32, out: *mut BkCollideShape) -> i32 {
    run(|| {
        let mut s = BkCollideShape { kind: BK_COLLIDE_CIRCLE, count: 1, radius, ..Default::default() };
        s.points[0] = center;
        write_shape(out, &to_shape(&s)?)
    })
}

/// Fills `*out` with the segment from `a` to `b`.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_segment(a: BkVec2, b: BkVec2, out: *mut BkCollideShape) -> i32 {
    run(|| {
        let mut s = BkCollideShape { kind: BK_COLLIDE_SEGMENT, count: 2, ..Default::default() };
        s.points[0] = a;
        s.points[1] = b;
        write_shape(out, &to_shape(&s)?)
    })
}

/// Fills `*out` with the polygon through `n` points (3 to `BK_COLLIDE_MAX_POLYGON_POINTS`, strictly convex, either
/// way round; kept clockwise on screen).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_polygon(points: *const BkVec2, n: usize, out: *mut BkCollideShape) -> i32 {
    run(|| {
        if points.is_null() && n > 0 {
            return Err(fail(BK_ERR_NULL, "the points are null"));
        }
        if n > MAX_POLYGON_POINTS {
            return Err(polygon_error(PolygonError::TooMany));
        }
        let pts: Vec<Vec2> = (0..n).map(|k| v(*points.add(k))).collect();
        write_shape(out, &Shape::polygon(&pts).map_err(polygon_error)?)
    })
}

/// Fills `*out` with a `size.x` by `size.y` rectangle around `center`, turned `degrees` clockwise on screen, as a
/// polygon.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_rotated_rect(
    center: BkVec2,
    size: BkVec2,
    degrees: f32,
    out: *mut BkCollideShape,
) -> i32 {
    run(|| {
        let p = crate::collide::Polygon::rotated_rect(v(center), v(size), degrees).map_err(polygon_error)?;
        write_shape(out, &Shape::Polygon(p))
    })
}

/// Fills `*out` with a regular polygon of `sides` corners (3 to 8) on a circle of `radius` around `center`, the first
/// corner straight up turned `degrees` clockwise on screen.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_regular(
    center: BkVec2,
    radius: f32,
    sides: u32,
    degrees: f32,
    out: *mut BkCollideShape,
) -> i32 {
    run(|| {
        let p = crate::collide::Polygon::regular(v(center), radius, sides as usize, degrees).map_err(polygon_error)?;
        write_shape(out, &Shape::Polygon(p))
    })
}

/// Checks a shape: 0 if it is valid, else `BK_ERR_INVALID` with the reason.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_check(shape: *const BkCollideShape) -> i32 {
    run(|| shape_arg(shape, "shape").map(|_| BK_OK))
}

/// Writes `shape` moved by `d` to `*out` (which may be `shape` itself).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_translate(
    shape: *const BkCollideShape,
    d: BkVec2,
    out: *mut BkCollideShape,
) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?.translated(finite(d, "offset")?);
        to_shape(&from_shape(&s))?; // the result must still be finite
        write_shape(out, &s)
    })
}

/// Writes the smallest axis-aligned rectangle holding `shape` to `*out` (which may be `shape` itself).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_aabb(shape: *const BkCollideShape, out: *mut BkCollideShape) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?;
        write_shape(out, &Shape::Rect(s.aabb()))
    })
}

/// Writes the shape's center to `*center`: a rect's or circle's center, a segment's midpoint, a polygon's centroid.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_center(shape: *const BkCollideShape, center: *mut BkVec2) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?;
        *out(center, "the center")? = c(s.center());
        Ok(BK_OK)
    })
}

/// 1 if `p` is inside or on the edge of `shape`, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_contains_point(shape: *const BkCollideShape, p: BkVec2) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?;
        Ok(yes(s.contains_point(finite(p, "point")?)))
    })
}

// ------------------------------------------------------------------ tests between shapes

/// 1 if `a` and `b` overlap (touching counts), with how to `*contact` (may be null; the normal points from `a` to
/// `b`), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_contact(
    a: *const BkCollideShape,
    b: *const BkCollideShape,
    contact: *mut BkCollideContact,
) -> i32 {
    run(|| {
        let (a, b) = (shape_arg(a, "first shape")?, shape_arg(b, "second shape")?);
        Ok(match collide(&a, &b) {
            Some(k) => {
                put(contact, self::contact(&k));
                1
            }
            None => 0,
        })
    })
}

/// 1 if `a` and `b` overlap (touching counts), else 0: the same answer as `bk_collide_contact`.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_overlaps(a: *const BkCollideShape, b: *const BkCollideShape) -> i32 {
    run(|| Ok(yes(overlaps(&shape_arg(a, "first shape")?, &shape_arg(b, "second shape")?))))
}

/// 1 if the segment from `from` to `to` meets `shape`, with the first hit to `*hit` (may be null), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_raycast(
    shape: *const BkCollideShape,
    from: BkVec2,
    to: BkVec2,
    hit: *mut BkCollideRayHit,
) -> i32 {
    run(|| {
        let s = shape_arg(shape, "shape")?;
        Ok(match s.raycast(finite(from, "start")?, finite(to, "end")?) {
            Some(h) => {
                put(hit, ray_hit(&h));
                1
            }
            None => 0,
        })
    })
}

/// 1 if `shape` moved by `motion` meets `other` (which stays put), with the first contact to `*hit` (may be null),
/// else 0. Shapes already overlapping hit at once only when the motion goes deeper; a zero motion never hits.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_cast(
    shape: *const BkCollideShape,
    motion: BkVec2,
    other: *const BkCollideShape,
    hit: *mut BkCollideCastHit,
) -> i32 {
    run(|| {
        let (s, o) = (shape_arg(shape, "moving shape")?, shape_arg(other, "other shape")?);
        Ok(match s.cast(finite(motion, "motion")?, &o) {
            Some(h) => {
                put(hit, cast_hit(&h));
                1
            }
            None => 0,
        })
    })
}

// ------------------------------------------------------------------ the grid

/// Makes an empty grid of square cells `cell_size` wide (finite, above 0; about the size of a typical shape works
/// well). Free with `bk_collide_grid_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_new(cell_size: f32, out_grid: *mut *mut BkCollideGrid) -> i32 {
    run(|| {
        let o = out(out_grid, "the new grid")?;
        let g = SpatialGrid::new(cell_size).map_err(grid_error)?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(g))));
        *o = h as *mut BkCollideGrid;
        Ok(BK_OK)
    })
}

/// Frees the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_free(g: *mut BkCollideGrid) -> i32 {
    if g.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(g as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live grid handle: freed twice?")),
    })
}

/// Adds a shape with a number of yours (`user_data`), and writes its new id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_insert(
    g: *mut BkCollideGrid,
    shape: *const BkCollideShape,
    user_data: u64,
    id: *mut u32,
) -> i32 {
    with(g, |g| {
        let s = shape_arg(shape, "shape")?;
        put(id, g.insert(s, user_data).map_err(grid_error)?.get());
        Ok(BK_OK)
    })
}

/// Replaces the shape with id `id`: 1, or 0 if there is no such shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_set_shape(
    g: *mut BkCollideGrid,
    id: u32,
    shape: *const BkCollideShape,
) -> i32 {
    with(g, |g| {
        let s = shape_arg(shape, "shape")?;
        Ok(yes(g.set_shape(ShapeId(id), s)))
    })
}

/// Moves the shape with id `id` by `d`: 1, or 0 if there is no such shape or the moved shape would not be finite.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_translate(g: *mut BkCollideGrid, id: u32, d: BkVec2) -> i32 {
    with(g, |g| Ok(yes(g.translate(ShapeId(id), finite(d, "offset")?))))
}

/// Takes the shape with id `id` out of the grid, writing it to `*shape` (may be null): 1, or 0 if there is no such
/// shape. Its id is never handed out again.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_remove(g: *mut BkCollideGrid, id: u32, shape: *mut BkCollideShape) -> i32 {
    with(g, |g| {
        Ok(match g.remove(ShapeId(id)) {
            Some(s) => {
                put(shape, from_shape(&s));
                1
            }
            None => 0,
        })
    })
}

/// Writes the shape with id `id` to `*shape` (may be null, to ask whether there is one): 1, or 0 if there is no such
/// shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_get(g: *const BkCollideGrid, id: u32, shape: *mut BkCollideShape) -> i32 {
    with(g, |g| {
        Ok(match g.get(ShapeId(id)) {
            Some(s) => {
                put(shape, from_shape(s));
                1
            }
            None => 0,
        })
    })
}

/// Writes the number given with the shape to `*user_data`: 1, or 0 if there is no such shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_user_data(g: *const BkCollideGrid, id: u32, user_data: *mut u64) -> i32 {
    with(g, |g| {
        let o = out(user_data, "the user data")?;
        Ok(match g.user_data(ShapeId(id)) {
            Some(d) => {
                *o = d;
                1
            }
            None => 0,
        })
    })
}

/// Changes the number given with the shape: 1, or 0 if there is no such shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_set_user_data(g: *mut BkCollideGrid, id: u32, user_data: u64) -> i32 {
    with(g, |g| Ok(yes(g.set_user_data(ShapeId(id), user_data))))
}

/// Puts the shape with id `id` on the layers `layer` (a bit set, usually one bit) and makes it collide only with
/// shapes on a layer in `mask`: 1, or 0 if there is no such shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_set_layers(g: *mut BkCollideGrid, id: u32, layer: u32, mask: u32) -> i32 {
    with(g, |g| Ok(yes(g.set_layers(ShapeId(id), layer, mask))))
}

/// Writes the shape's layers to `*layer` and its mask to `*mask` (either may be null): 1, or 0 if there is no such
/// shape.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_layers(
    g: *const BkCollideGrid,
    id: u32,
    layer: *mut u32,
    mask: *mut u32,
) -> i32 {
    with(g, |g| {
        Ok(match g.layers(ShapeId(id)) {
            Some((l, m)) => {
                put(layer, l);
                put(mask, m);
                1
            }
            None => 0,
        })
    })
}

/// Writes how many shapes the grid holds to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_len(g: *const BkCollideGrid, len: *mut usize) -> i32 {
    with(g, |g| {
        *out(len, "the length")? = g.len();
        Ok(BK_OK)
    })
}

/// Removes every shape (ids keep counting up).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_clear(g: *mut BkCollideGrid) -> i32 {
    with(g, |g| {
        g.clear();
        Ok(BK_OK)
    })
}

/// Writes the cell size to `*cell_size`.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_cell_size(g: *const BkCollideGrid, cell_size: *mut f32) -> i32 {
    with(g, |g| {
        *out(cell_size, "the cell size")? = g.cell_size();
        Ok(BK_OK)
    })
}

/// The ids of every shape, in order (a list: see the module notes).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_ids(
    g: *const BkCollideGrid,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| list(&self::ids(g.iter().map(|(id, _)| id)), ids, cap, count))
}

/// The ids of the shapes whose bounding rectangles overlap the rectangle at `(x, y)` of size `w` by `h` (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_query_aabb(
    g: *const BkCollideGrid,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let area = match to_shape(&{
            let mut s = BkCollideShape { kind: BK_COLLIDE_RECT, count: 2, ..Default::default() };
            s.points[0] = BkVec2 { x, y };
            s.points[1] = BkVec2 { x: x + w, y: y + h };
            s
        })? {
            Shape::Rect(r) => r,
            _ => unreachable!(),
        };
        list(&self::ids(g.query_aabb(&area)), ids, cap, count)
    })
}

/// The ids of the shapes that overlap `shape` (touching counts) that the filter `ignore`, `mask` lets through (a
/// list).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_query_shape(
    g: *const BkCollideGrid,
    shape: *const BkCollideShape,
    ignore: u32,
    mask: u32,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let s = shape_arg(shape, "shape")?;
        list(&self::ids(g.query_shape_with(&s, &filter(ignore, mask))), ids, cap, count)
    })
}

/// The ids of the shapes holding the point `p` (edges count) that the filter `ignore`, `mask` lets through (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_query_point(
    g: *const BkCollideGrid,
    p: BkVec2,
    ignore: u32,
    mask: u32,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let found = g.query_point_with(finite(p, "point")?, &filter(ignore, mask));
        list(&self::ids(found), ids, cap, count)
    })
}

/// Every pair of overlapping shapes whose layers match, `a < b`, sorted by `a` then `b` (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_pairs(
    g: *const BkCollideGrid,
    pairs: *mut BkCollidePair,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let found: Vec<BkCollidePair> =
            g.pairs().into_iter().map(|(a, b)| BkCollidePair { a: a.get(), b: b.get() }).collect();
        list(&found, pairs, cap, count)
    })
}

/// Every pair of overlapping shapes with how they meet, in the order of `bk_collide_grid_pairs` (a list).
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_contacts(
    g: *const BkCollideGrid,
    contacts: *mut BkCollidePairContact,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let found: Vec<BkCollidePairContact> = g
            .contacts()
            .into_iter()
            .map(|(a, b, k)| BkCollidePairContact { a: a.get(), b: b.get(), contact: contact(&k) })
            .collect();
        list(&found, contacts, cap, count)
    })
}

/// 1 if the segment from `from` to `to` meets a shape the filter `ignore`, `mask` lets through, with the first one's id to `*id` and the
/// hit to `*hit` (both may be null; a tie goes to the smaller id), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_raycast(
    g: *const BkCollideGrid,
    from: BkVec2,
    to: BkVec2,
    ignore: u32,
    mask: u32,
    id: *mut u32,
    hit: *mut BkCollideRayHit,
) -> i32 {
    with(g, |g| {
        let (from, to) = (finite(from, "start")?, finite(to, "end")?);
        Ok(match g.raycast_with(from, to, &filter(ignore, mask)) {
            Some((found, h)) => {
                put(id, found.get());
                put(hit, ray_hit(&h));
                1
            }
            None => 0,
        })
    })
}

/// 1 if `shape` moved by `motion` meets a shape of the grid the filter `ignore`, `mask` lets through, with the first one's id to `*id` and
/// the contact to `*hit` (both may be null), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_grid_cast(
    g: *const BkCollideGrid,
    shape: *const BkCollideShape,
    motion: BkVec2,
    ignore: u32,
    mask: u32,
    id: *mut u32,
    hit: *mut BkCollideCastHit,
) -> i32 {
    with(g, |g| {
        let s = shape_arg(shape, "moving shape")?;
        Ok(match g.cast_with(&s, finite(motion, "motion")?, &filter(ignore, mask)) {
            Some((found, h)) => {
                put(id, found.get());
                put(hit, cast_hit(&h));
                1
            }
            None => 0,
        })
    })
}

/// Fills `*options` with the defaults: up (0, -1), 4 iterations, a skin of 0.01, floors up to 45 degrees.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_slide_defaults(options: *mut BkSlideOptions) -> i32 {
    run(|| {
        let d = SlideOptions::default();
        *out(options, "the options")? = BkSlideOptions {
            up: c(d.up),
            max_iterations: d.max_iterations,
            skin: d.skin,
            floor_max_angle: d.floor_max_angle,
        };
        Ok(BK_OK)
    })
}

/// Moves `shape` (a character) by `motion` through the grid, stopping a skin short of what it meets and sliding along
/// it, after first pushing it out of anything it starts in; only shapes the filter `ignore`, `mask` lets through
/// count. `options` may be null
/// for the defaults. Writes what happened to `*result` and the hits, in order, as a list to `(hits, cap, *count)`.
/// The grid is not changed: move the character's own shape yourself.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn bk_collide_grid_move_and_slide(
    g: *const BkCollideGrid,
    shape: *const BkCollideShape,
    motion: BkVec2,
    options: *const BkSlideOptions,
    ignore: u32,
    mask: u32,
    result: *mut BkSlideResult,
    hits: *mut BkSlideHit,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(g, |g| {
        let s = shape_arg(shape, "moving shape")?;
        let motion = finite(motion, "motion")?;
        let o = slide_options(options)?;
        let r = out(result, "the result")?;
        if hits.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the hits array is null"));
        }
        out(count, "the count")?;
        let done = g.move_and_slide_with(&s, motion, &o, &filter(ignore, mask));
        *r = slide_result(&done);
        let found: Vec<BkSlideHit> = done.hits.iter().map(slide_hit).collect();
        list(&found, hits, cap, count)
    })
}

/// Writes `velocity` with the parts pushing into the `count` slide hits taken out to `*out`: keeps a falling speed
/// from building up while standing, and stops a jump at a ceiling.
#[no_mangle]
pub unsafe extern "C" fn bk_collide_clip(
    hits: *const BkSlideHit,
    count: usize,
    velocity: BkVec2,
    out_velocity: *mut BkVec2,
) -> i32 {
    run(|| {
        if hits.is_null() && count > 0 {
            return Err(fail(BK_ERR_NULL, "the hits are null"));
        }
        let o = out(out_velocity, "the velocity")?;
        let mut vel = finite(velocity, "velocity")?;
        for k in 0..count {
            let h = *hits.add(k);
            let normal = finite(h.normal, "hit normal")?;
            let into = vel.dot(normal);
            if into < 0.0 {
                vel -= normal * into;
            }
        }
        *o = c(vel);
        Ok(BK_OK)
    })
}

/// How many grid handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_collide_grid_live_handles() -> usize {
    table(|t| t.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> BkCollideShape {
        let mut s = BkCollideShape::default();
        assert_eq!(unsafe { bk_collide_rect(x, y, w, h, &mut s) }, BK_OK);
        s
    }

    #[test]
    fn shapes_round_trip_and_are_checked() {
        let r = rect(10.0, 20.0, -4.0, 5.0);
        assert_eq!((r.points[0], r.points[1]), (BkVec2 { x: 6.0, y: 20.0 }, BkVec2 { x: 10.0, y: 25.0 }));
        let pts = [BkVec2 { x: 0.0, y: 0.0 }, BkVec2 { x: 0.0, y: 10.0 }, BkVec2 { x: 10.0, y: 0.0 }];
        let mut p = BkCollideShape::default();
        assert_eq!(unsafe { bk_collide_polygon(pts.as_ptr(), 3, &mut p) }, BK_OK);
        let back = to_shape(&p).unwrap();
        assert_eq!(from_shape(&back), p);
        let mut bad = r;
        bad.count = 3;
        assert_eq!(unsafe { bk_collide_check(&bad) }, BK_ERR_INVALID);
        bad = r;
        bad.points[1].x = f32::NAN;
        assert_eq!(unsafe { bk_collide_check(&bad) }, BK_ERR_INVALID);
        let mut ci = BkCollideShape::default();
        assert_eq!(unsafe { bk_collide_circle(BkVec2::default(), -1.0, &mut ci) }, BK_ERR_INVALID);
        let line = [pts[0], pts[1], BkVec2 { x: 0.0, y: 20.0 }];
        assert_eq!(unsafe { bk_collide_polygon(line.as_ptr(), 3, &mut p) }, BK_ERR_INVALID);
        assert_eq!(unsafe { bk_collide_check(std::ptr::null()) }, BK_ERR_NULL);
    }

    #[test]
    fn contact_matches_rust() {
        let (a, b) = (rect(0.0, 0.0, 10.0, 10.0), rect(8.0, 0.0, 10.0, 10.0));
        let mut k = BkCollideContact::default();
        assert_eq!(unsafe { bk_collide_contact(&a, &b, &mut k) }, 1);
        let want = collide(&to_shape(&a).unwrap(), &to_shape(&b).unwrap()).unwrap();
        assert_eq!(k, contact(&want));
        assert_eq!(unsafe { bk_collide_contact(&a, &rect(50.0, 0.0, 1.0, 1.0), std::ptr::null_mut()) }, 0);
    }

    #[test]
    fn grid_handles_ids_and_lists() {
        let mut g: *mut BkCollideGrid = std::ptr::null_mut();
        assert_eq!(unsafe { bk_collide_grid_new(0.0, &mut g) }, BK_ERR_INVALID);
        assert_eq!(unsafe { bk_collide_grid_new(16.0, &mut g) }, BK_OK);
        let mut id = 0;
        assert_eq!(unsafe { bk_collide_grid_insert(g, &rect(0.0, 0.0, 10.0, 10.0), 7, &mut id) }, BK_OK);
        assert_eq!(id, 1);
        assert_eq!(unsafe { bk_collide_grid_insert(g, &rect(5.0, 5.0, 10.0, 10.0), 8, &mut id) }, BK_OK);
        let mut n = 0usize;
        assert_eq!(unsafe { bk_collide_grid_pairs(g, std::ptr::null_mut(), 0, &mut n) }, BK_OK);
        assert_eq!(n, 1);
        let mut found = [0u32; 1];
        let p = BkVec2 { x: 6.0, y: 6.0 };
        assert_eq!(unsafe { bk_collide_grid_query_point(g, p, 0, ALL_LAYERS, found.as_mut_ptr(), 1, &mut n) }, BK_OK);
        assert_eq!((n, found[0]), (2, 1));
        assert_eq!(unsafe { bk_collide_grid_query_point(g, p, 1, ALL_LAYERS, found.as_mut_ptr(), 1, &mut n) }, BK_OK);
        assert_eq!((n, found[0]), (1, 2));
        assert_eq!(unsafe { bk_collide_grid_remove(g, 1, std::ptr::null_mut()) }, 1);
        assert_eq!(unsafe { bk_collide_grid_remove(g, 1, std::ptr::null_mut()) }, 0);
        assert_eq!(unsafe { bk_collide_grid_get(g, 0, std::ptr::null_mut()) }, 0);
        assert_eq!(unsafe { bk_collide_grid_free(g) }, BK_OK);
        assert_eq!(unsafe { bk_collide_grid_free(g) }, BK_ERR_HANDLE);
        assert_eq!(unsafe { bk_collide_grid_clear(g) }, BK_ERR_HANDLE);
        assert_eq!(unsafe { bk_collide_grid_clear(std::ptr::null_mut()) }, BK_ERR_NULL);
    }

    #[test]
    fn slide_and_clip_match_rust() {
        let mut g: *mut BkCollideGrid = std::ptr::null_mut();
        assert_eq!(unsafe { bk_collide_grid_new(32.0, &mut g) }, BK_OK);
        let floor = rect(-100.0, 50.0, 200.0, 10.0);
        assert_eq!(unsafe { bk_collide_grid_insert(g, &floor, 0, std::ptr::null_mut()) }, BK_OK);
        let mut body = BkCollideShape::default();
        assert_eq!(unsafe { bk_collide_circle(BkVec2 { x: 0.0, y: 0.0 }, 10.0, &mut body) }, BK_OK);
        let motion = BkVec2 { x: 20.0, y: 100.0 };
        let (mut r, mut hits, mut n) = (BkSlideResult::default(), [BkSlideHit::default(); 4], 0usize);
        let code = unsafe {
            bk_collide_grid_move_and_slide(
                g,
                &body,
                motion,
                std::ptr::null(),
                0,
                ALL_LAYERS,
                &mut r,
                hits.as_mut_ptr(),
                4,
                &mut n,
            )
        };
        assert_eq!(code, BK_OK);
        let mut rg = SpatialGrid::new(32.0).unwrap();
        rg.insert(to_shape(&floor).unwrap(), 0).unwrap();
        let want: SlideResult =
            rg.move_and_slide(&to_shape(&body).unwrap(), v(motion), &SlideOptions::default(), |_| true);
        assert_eq!((r.position, r.on_floor, n), (c(want.position), 1, want.hits.len()));
        let mut vel = BkVec2::default();
        assert_eq!(unsafe { bk_collide_clip(hits.as_ptr(), n, BkVec2 { x: 3.0, y: 9.0 }, &mut vel) }, BK_OK);
        assert_eq!(vel, c(want.clip(Vec2::new(3.0, 9.0))));
        assert_eq!(unsafe { bk_collide_grid_free(g) }, BK_OK);
    }
}
