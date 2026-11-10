//! C interface to the 2D camera (see `camera.rs` for how it behaves).
//!
//! **Camera handles** follow the collision grid's rules: a `BkCamera` is a number looked up in a table, never reused,
//! so a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Results** are 0 (`BK_OK`) or a negative `BK_ERR_*` code, and 1 or 0 for the yes/no calls. A setting that is
//! refused (a viewport with no width or height, a value that is not finite, is negative where it may not be, or lies
//! beyond ±`BK_MAX_COORD`) is `BK_ERR_INVALID` and leaves the camera unchanged. Out pointers that may be null say so.

use crate::camera::{Camera2D, CameraError};
use crate::collide::{Aabb, Vec2};
use crate::ffi_collide::{c, fail, finite, invalid, lock, out, put, run, yes, BkVec2};
use crate::ffi_sprite::{blit_options, c_blit_options, CBlitOptions};
use crate::{next_handle, Rect, BK_ERR_HANDLE, BK_ERR_NULL, BK_OK};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A rectangle of whole pixels: top-left corner (`x`, `y`), width `w` and height `h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

/// A world rectangle from its smallest corner `min` to its largest corner `max`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkAabb {
    /// The smallest corner (top-left).
    pub min: BkVec2,
    /// The largest corner (bottom-right).
    pub max: BkVec2,
}

/// A 2D camera.
#[allow(dead_code)]
pub struct BkCamera {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

type Table = HashMap<usize, Arc<Mutex<Camera2D>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

/// The camera behind handle `h`, for other C modules (tile drawing).
pub(crate) fn find(h: *const BkCamera) -> Result<Arc<Mutex<Camera2D>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the camera handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live camera handle: it was freed already, never made, or is another kind")
    })
}

fn with(h: *const BkCamera, f: impl FnOnce(&mut Camera2D) -> Result<i32, i32>) -> i32 {
    run(|| {
        let cam = find(h)?;
        let mut cam = lock(&cam);
        f(&mut cam)
    })
}

fn cam_error(e: CameraError) -> i32 {
    invalid(e.to_string())
}

fn done(r: Result<(), CameraError>) -> Result<i32, i32> {
    r.map(|()| BK_OK).map_err(cam_error)
}

pub(crate) fn rect(r: BkRect) -> Rect {
    Rect { x: r.x, y: r.y, w: r.w, h: r.h }
}

pub(crate) fn c_rect(r: Rect) -> BkRect {
    BkRect { x: r.x, y: r.y, w: r.w, h: r.h }
}

pub(crate) fn c_aabb(a: Aabb) -> BkAabb {
    BkAabb { min: c(a.min), max: c(a.max) }
}

/// Checks a C rectangle: finite corners, `min` not past `max`.
pub(crate) fn aabb(a: BkAabb, what: &str) -> Result<Aabb, i32> {
    let min = finite(a.min, what)?;
    let max = finite(a.max, what)?;
    if min.x > max.x || min.y > max.y {
        return Err(invalid(format!("the {what}'s min is past its max")));
    }
    Ok(Aabb { min, max })
}

fn vec(p: BkVec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

// ------------------------------------------------------------------ the camera

/// Makes a camera showing `viewport` (a screen rectangle, also its clip) with its centre on the viewport's middle
/// (world point (w/2, h/2), so world and screen agree before anything moves), zoom 1, no bounds, pixel snap on.
/// Free with `bk_camera_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_new(viewport: BkRect, out_camera: *mut *mut BkCamera) -> i32 {
    run(|| {
        let o = out(out_camera, "the new camera")?;
        let cam = Camera2D::new(rect(viewport)).map_err(cam_error)?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(cam))));
        *o = h as *mut BkCamera;
        Ok(BK_OK)
    })
}

/// Frees the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_free(cam: *mut BkCamera) -> i32 {
    if cam.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(cam as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live camera handle: freed twice?")),
    })
}

/// Writes the screen rectangle the camera draws into (and clips to) to `*viewport`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_viewport(cam: *const BkCamera, viewport: *mut BkRect) -> i32 {
    with(cam, |cam| {
        *out(viewport, "the viewport")? = c_rect(cam.viewport());
        Ok(BK_OK)
    })
}

/// Changes the viewport (width and height above 0); the centre stays on its world point.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_viewport(cam: *mut BkCamera, viewport: BkRect) -> i32 {
    with(cam, |cam| done(cam.set_viewport(rect(viewport))))
}

/// Writes the world point shown at the viewport's middle (before shake) to `*center`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_center(cam: *const BkCamera, center: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        *out(center, "the centre")? = c(cam.center());
        Ok(BK_OK)
    })
}

/// Moves the camera so `center` shows at the viewport's middle (kept inside the bounds, if any).
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_center(cam: *mut BkCamera, center: BkVec2) -> i32 {
    with(cam, |cam| done(cam.set_center(vec(center))))
}

/// Moves the camera by `delta` world units (kept inside the bounds, if any).
#[no_mangle]
pub unsafe extern "C" fn bk_camera_scroll(cam: *mut BkCamera, delta: BkVec2) -> i32 {
    with(cam, |cam| done(cam.scroll(vec(delta))))
}

/// Writes the zoom (screen pixels per world unit) to `*zoom`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_zoom(cam: *const BkCamera, zoom: *mut f32) -> i32 {
    with(cam, |cam| {
        *out(zoom, "the zoom")? = cam.zoom();
        Ok(BK_OK)
    })
}

/// Sets the zoom (finite, above 0), clamped to `BK_MIN_SCALE..BK_MAX_SCALE`; the centre stays put.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_zoom(cam: *mut BkCamera, zoom: f32) -> i32 {
    with(cam, |cam| done(cam.set_zoom(zoom)))
}

/// Sets the zoom (as `bk_camera_set_zoom`) keeping the world point under screen point `screen` where it is: zoom
/// toward the mouse.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_zoom_about(cam: *mut BkCamera, screen: BkVec2, zoom: f32) -> i32 {
    with(cam, |cam| done(cam.zoom_about(vec(screen), zoom)))
}

/// Writes the world rectangle the view is kept inside to `*bounds` (may be null): 1, or 0 if there are none.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_bounds(cam: *const BkCamera, bounds: *mut BkAabb) -> i32 {
    with(cam, |cam| {
        Ok(match cam.bounds() {
            Some(b) => {
                put(bounds, c_aabb(b));
                1
            }
            None => 0,
        })
    })
}

/// Keeps the view inside `*bounds` from now on (centred on an axis where the bounds are smaller than the view), or
/// lets it go anywhere if `bounds` is null.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_bounds(cam: *mut BkCamera, bounds: *const BkAabb) -> i32 {
    with(cam, |cam| {
        // SAFETY: the caller promises a null or readable pointer.
        let b = match unsafe { bounds.as_ref() } {
            Some(b) => Some(aabb(*b, "bounds")?),
            None => None,
        };
        done(cam.set_bounds(b))
    })
}

/// 1 if the drawing origin is rounded to whole pixels (the default), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_pixel_snap(cam: *const BkCamera) -> i32 {
    with(cam, |cam| Ok(yes(cam.pixel_snap())))
}

/// Turns pixel snapping on (nonzero) or off.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_pixel_snap(cam: *mut BkCamera, on: i32) -> i32 {
    with(cam, |cam| {
        cam.set_pixel_snap(on != 0);
        Ok(BK_OK)
    })
}

/// Writes the screen point world (0, 0) lands on now (shake included, rounded when snapping) to `*origin`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_origin(cam: *const BkCamera, origin: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        *out(origin, "the origin")? = c(cam.origin());
        Ok(BK_OK)
    })
}

/// Writes the screen point where world point `p` shows to `*screen`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_world_to_screen(cam: *const BkCamera, p: BkVec2, screen: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        let p = finite(p, "point")?;
        *out(screen, "the screen point")? = c(cam.world_to_screen(p));
        Ok(BK_OK)
    })
}

/// Writes the world point shown at screen point `s` (for example, under the mouse) to `*world`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_screen_to_world(cam: *const BkCamera, s: BkVec2, world: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        let s = finite(s, "screen point")?;
        *out(world, "the world point")? = c(cam.screen_to_world(s));
        Ok(BK_OK)
    })
}

/// Writes the world rectangle the viewport shows now (shake included) to `*area`: draw only what overlaps it.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_visible_world(cam: *const BkCamera, area: *mut BkAabb) -> i32 {
    with(cam, |cam| {
        *out(area, "the visible area")? = c_aabb(cam.visible_world());
        Ok(BK_OK)
    })
}

/// Writes the screen rectangle covering world rectangle `a` to `*screen`, each edge rounded to the nearest pixel on
/// its own, so world rectangles sharing an edge get screen rectangles sharing an edge at any zoom.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_world_rect_to_screen(cam: *const BkCamera, a: BkAabb, screen: *mut BkRect) -> i32 {
    with(cam, |cam| {
        let a = aabb(a, "rectangle")?;
        *out(screen, "the screen rectangle")? = c_rect(cam.world_rect_to_screen(a));
        Ok(BK_OK)
    })
}

/// Works out how to draw an image of `image_w` by `image_h` pixels placed at world point `pos` with `*opts` (null for
/// the defaults): writes the position for `bk_surface_blit_ex` / `bk_gpu_canvas_blit_ex` to `*x`, `*y` and the options
/// (scale multiplied by the zoom) to `*out_opts`, and returns 1; or returns 0, writing nothing, when none of it can
/// show in the viewport (or the area misses the image). `out_opts` may be the same pointer as `opts`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_place(
    cam: *const BkCamera,
    image_w: u32,
    image_h: u32,
    pos: BkVec2,
    opts: *const CBlitOptions,
    x: *mut f32,
    y: *mut f32,
    out_opts: *mut CBlitOptions,
) -> i32 {
    with(cam, |cam| {
        let pos = finite(pos, "position")?;
        // SAFETY: the caller promises a null or readable pointer.
        let o = unsafe { blit_options(opts) }?;
        if x.is_null() || y.is_null() || out_opts.is_null() {
            return Err(fail(BK_ERR_NULL, "an out pointer of bk_camera_place is null"));
        }
        Ok(match cam.place((image_w, image_h), pos, &o) {
            Some((px, py, po)) => {
                put(x, px);
                put(y, py);
                put(out_opts, c_blit_options(&po));
                1
            }
            None => 0,
        })
    })
}

/// Writes the point the camera follows to `*target` (may be null): 1, or 0 if it follows nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_target(cam: *const BkCamera, target: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        Ok(match cam.target() {
            Some(t) => {
                put(target, c(t));
                1
            }
            None => 0,
        })
    })
}

/// Follows `target` from the next `bk_camera_update` on. Call it again whenever the target moves.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_follow(cam: *mut BkCamera, target: BkVec2) -> i32 {
    with(cam, |cam| done(cam.follow(vec(target))))
}

/// Stops following (the camera stays where it is).
#[no_mangle]
pub unsafe extern "C" fn bk_camera_unfollow(cam: *mut BkCamera) -> i32 {
    with(cam, |cam| {
        cam.unfollow();
        Ok(BK_OK)
    })
}

/// Writes the dead zone's size (world units) to `*size`: a rectangle around the centre the target can move in
/// without the camera moving.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_dead_zone(cam: *const BkCamera, size: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        *out(size, "the dead zone")? = c(cam.dead_zone());
        Ok(BK_OK)
    })
}

/// Sets the dead zone's size (finite, not negative). Default (0, 0).
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_dead_zone(cam: *mut BkCamera, size: BkVec2) -> i32 {
    with(cam, |cam| done(cam.set_dead_zone(vec(size))))
}

/// Writes the follow speed to `*speed`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_follow_speed(cam: *const BkCamera, speed: *mut f32) -> i32 {
    with(cam, |cam| {
        *out(speed, "the follow speed")? = cam.follow_speed();
        Ok(BK_OK)
    })
}

/// Sets how fast the camera catches up (finite, not negative): each update moves it `speed * dt` of the way (at most
/// all of it) toward keeping the target inside the dead zone. 0 (the default) catches up at once.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_follow_speed(cam: *mut BkCamera, speed: f32) -> i32 {
    with(cam, |cam| done(cam.set_follow_speed(speed)))
}

/// Starts a shake of `amplitude` pixels (finite, not negative) lasting `duration` seconds (finite, not negative) at
/// `frequency` wobbles per second (finite, not negative). It fades with the square of the time left; a shake weaker
/// than the one running now is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_shake(cam: *mut BkCamera, amplitude: f32, duration: f32, frequency: f32) -> i32 {
    with(cam, |cam| done(cam.shake(amplitude, duration, frequency)))
}

/// Stops shaking at once.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_stop_shake(cam: *mut BkCamera) -> i32 {
    with(cam, |cam| {
        cam.stop_shake();
        Ok(BK_OK)
    })
}

/// 1 while a shake is running, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_is_shaking(cam: *const BkCamera) -> i32 {
    with(cam, |cam| Ok(yes(cam.is_shaking())))
}

/// Writes the shake's seed to `*seed`: the same seed and the same calls give the same shake.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_shake_seed(cam: *const BkCamera, seed: *mut u32) -> i32 {
    with(cam, |cam| {
        *out(seed, "the seed")? = cam.shake_seed();
        Ok(BK_OK)
    })
}

/// Sets the shake's seed (default 0).
#[no_mangle]
pub unsafe extern "C" fn bk_camera_set_shake_seed(cam: *mut BkCamera, seed: u32) -> i32 {
    with(cam, |cam| {
        cam.set_shake_seed(seed);
        Ok(BK_OK)
    })
}

/// Writes the shake's screen offset now, in pixels (not rounded), to `*offset`.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_shake_offset(cam: *const BkCamera, offset: *mut BkVec2) -> i32 {
    with(cam, |cam| {
        *out(offset, "the shake offset")? = c(cam.shake_offset());
        Ok(BK_OK)
    })
}

/// Moves time on by `dt` seconds: follows the target and runs the shake. A negative or non-finite `dt` does nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_update(cam: *mut BkCamera, dt: f32) -> i32 {
    with(cam, |cam| {
        cam.update(dt);
        Ok(BK_OK)
    })
}

/// Makes `dst` the camera for a parallax layer of `src`: one scrolling `fx` times as fast as `src` across and `fy`
/// times as fast down (0 stays put, below 1 is behind, 1 is `src` itself, above 1 in front). `dst` gets `src`'s
/// viewport, zoom, pixel snapping and current shake, no bounds and no target, and looks at `src`'s centre (after its
/// bounds) times the factors, so the layers line up at world (0, 0). Draw and place that layer's things through
/// `dst`, and call this again each frame after `bk_camera_update(src, ...)`. `dst` may be `src`. A factor that is
/// negative or not finite is `BK_ERR_INVALID`, changing nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_camera_parallax(dst: *mut BkCamera, src: *const BkCamera, fx: f32, fy: f32) -> i32 {
    run(|| {
        let src = find(src)?;
        let dst = find(dst)?;
        let made = lock(&src).parallax(fx, fy).map_err(cam_error)?;
        *lock(&dst) = made;
        Ok(BK_OK)
    })
}

/// How many camera handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_camera_live_handles() -> usize {
    table(|t| t.len())
}
