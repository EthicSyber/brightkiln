//! brightkiln: one library for making games and the tools around them.
//!
//! brightkiln is a kiln: a Rust core, written in-house, that grows one piece at a time towards 2D and 3D games of
//! every scale, the tools to make them (scene editors, modeling and animation, image and video editors) and media
//! processing (images, audio, video, data). Everything it does is reachable from three languages: Rust (this
//! crate), C (the header `include/brightkiln.h`, described in `docs/c-api.md`) and Python (the `brightkiln`
//! package, a thin layer over the C ABI, described in `docs/reference.md` and `docs/tutorial.md`).
//!
//! # A first program
//!
//! Draw on a [`Surface`] (an RGBA image in memory) with the built-in font, then save it as PNG:
//!
//! ```
//! use brightkiln::{imageio, Color, Font, Rect, Surface};
//!
//! let mut screen = Surface::new(160, 40);
//! screen.fill(Color::new(20, 24, 32, 255));
//! screen.rect(Rect { x: 4, y: 4, w: 8, h: 32 }, Color::new(255, 140, 40, 255));
//! let mut font = Font::builtin();
//! font.draw(&mut screen, "hello, kiln", 20, 10, 16.0, Color::new(240, 240, 240, 255));
//! let png = imageio::encode_png(&screen).unwrap();
//! assert_eq!(imageio::decode(&png).unwrap(), screen);
//! ```
//!
//! # What is here
//!
//! - **Drawing.** [`Surface`] (software drawing: shapes, text with [`Font`], images with [`BlitOptions`]: scale,
//!   rotation, flips, tint, blend modes), [`imageio`] (PNG and JPEG), [`sprite`] (the shared pixel rules),
//!   [`anim`] (sprite sheets and frame animation), [`fontgen`] (building TrueType fonts in-house; the built-in
//!   font is made by it). With the `gpu` feature, the `gpu` module draws the same things on the GPU.
//! - **Windows and input** (`window` feature). Software windows (`Display`) and, with `gpu`, GPU windows; several
//!   windows at once, polled or driven by one `run` loop; window modes, monitors, cursors and dropped files
//!   ([`window_size`], [`cursor`]); key codes ([`keys`]); [`gamepad`] (game-style polling plus events, rumble,
//!   mappings as text); [`actions`] (named buttons and axes bound to keys, mouse and pads, rebindable at run
//!   time); [`timers`].
//! - **2D game systems.** [`collide`] (shapes, raycasts, a spatial grid, move-and-slide and a physics world),
//!   [`camera`] (a 2D camera), [`tiles`] and [`tile_collide`] (tile maps and their collision), [`particles`]
//!   (emitters and presets as text), [`rng`] (seeded random numbers).
//! - **UI.** [`ui`]: a retained widget tree with an immediate-style layer, themes as text, docking panels,
//!   virtualized lists, trees and tables, text editing, a property inspector and widget animation. It draws
//!   through a renderer-independent draw list, so it works in games, in tools and on either renderer.
//! - **ECS.** [`ecs`]: entities, components (Rust or registered at run time), queries, systems, events, a
//!   transform hierarchy, built-in components with syncs to physics, particles and the camera, the world as text
//!   or data, and prefabs.
//! - **Data.** [`data`]: one value tree for JSON, XML, CSV and a binary form, with pull readers, checked
//!   streaming writers and mapping to Rust types and ECS components.
//! - **Images.** [`imaging`]: [`imaging::Raster`], images in grey, RGB, RGBA or palette modes at 8 or 16 bits or as
//!   floats, sRGB or linear, stored in copy-on-write tiles, with conversions, dithering, palette quantizing,
//!   multi-threaded work with thread-independent results and the PNM file family.
//! - **Audio** (`audio` feature). The `audio` module: decoding many file formats, buffers, synthesis, effects, a
//!   mixer with buses and voices, streaming and a soundboard, played through the system's sound output.
//!
//! # Features
//!
//! - `window` (default): windows, input events and the software presenter.
//! - `audio` (default): the audio module. It adds no dependencies.
//! - `gpu`: the GPU renderer (Vulkan, Metal and DirectX 12), and GPU windows together with `window`.
//! - `wayland`: Wayland support for windows on Linux.
//!
//! Everything else (drawing on surfaces, collision, tiles, particles, UI, ECS, data, actions, gamepads and
//! timers) is always built, so tools and servers can use it with no window at all.
//!
//! # Conventions
//!
//! - Screen and world coordinates have y pointing down; world and collision math is `f32`; angles are in degrees,
//!   clockwise on screen.
//! - Results are deterministic: the same inputs give bit-identical results on the same machine. Randomness is
//!   always seeded ([`rng`]), and nothing depends on hash order or the wall clock (animation and simulation run on
//!   fixed steps).
//! - Colours are straight-alpha RGBA; in C and Python a colour is one `0xRRGGBBAA` number. The software and GPU
//!   renderers follow the same pixel rules and agree within 2 per channel.
//! - Ids are numbers from 1 that are never reused.
//!
//! # The C ABI
//!
//! The `bk_*` functions, `BK_*` constants and `Bk*` types at the root of this crate are the C ABI that
//! `include/brightkiln.h` declares (the header is generated from them). Handles are opaque and owned by the caller
//! until the matching `*_free`; every call checks its pointers and lengths, never unwinds across the boundary, and
//! returns 0 (`BK_OK`) on success or a negative `BK_ERR_*` code, with the message available from
//! `bk_last_error_message`. Calls that answer yes or no return 1 or 0; lists come back as an array, its capacity and
//! a count. The other language bindings are built on this ABI.

#![warn(missing_docs)]
#![allow(clippy::missing_safety_doc)]
// Newer clippy (1.88+) suggests `as_chunks` here, which does not exist on older toolchains.
// Revisit when the minimum supported Rust version is raised.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

pub mod actions;
pub mod anim;
pub mod camera;
pub mod collide;
pub mod compress;
pub mod cursor;
pub mod data;
pub mod ecs;
pub mod editor;
pub mod font;
pub mod fontgen;
mod image_io;
pub mod imaging;
/// Runs long calls: threads and a cancel flag (an [`imaging::Runner`]). Imaging calls take one (`_on` forms);
/// the data, compress, zip and ECS calls that can run long have `_on` forms taking one for its cancel flag.
pub use imaging::Runner;
#[rustfmt::skip] // generated by scripts/gen_keys_rs.py
pub mod keys;
#[cfg(feature = "audio")]
pub mod audio;
// The audio guide's examples are compiled and run as doctests, so they cannot go stale.
#[cfg(all(doctest, feature = "audio"))]
#[doc = include_str!("../docs/audio.md")]
#[allow(dead_code)]
struct AudioGuide;
// The imaging guide's Rust examples are doctests too.
#[cfg(doctest)]
#[doc = include_str!("../docs/imaging.md")]
#[allow(dead_code)]
struct ImagingGuide;
// So are the image editor guide's.
#[cfg(doctest)]
#[doc = include_str!("../docs/editor.md")]
#[allow(dead_code)]
struct EditorGuide;
// And the text guide's.
#[cfg(doctest)]
#[doc = include_str!("../docs/text.md")]
#[allow(dead_code)]
struct TextGuide;
// And the compression guide's.
#[cfg(doctest)]
#[doc = include_str!("../docs/compress.md")]
#[allow(dead_code)]
struct CompressGuide;
#[cfg(feature = "audio")]
mod ffi_audio;
#[cfg(feature = "audio")]
pub use ffi_audio::*;
mod ffi_actions;
pub use ffi_actions::*;
mod ffi_collide;
pub use ffi_collide::*;
mod ffi_world;
pub use ffi_world::*;
mod ffi_camera;
pub use ffi_camera::*;
mod ffi_tiles;
pub use ffi_tiles::*;
mod ffi_tile_collide;
pub use ffi_tile_collide::*;
mod ffi_gamepad;
pub use ffi_gamepad::*;
mod ffi_sprite;
pub use ffi_sprite::*;
mod ffi_particles;
pub use ffi_particles::*;
mod ffi_timers;
mod ffi_ui;
pub use ffi_ui::*;
mod ffi_ui_adv;
pub use ffi_ui_adv::*;
mod ffi_ui_insp;
pub use ffi_ui_insp::*;
mod ffi_ui_menus;
pub use ffi_ui_menus::*;
mod ffi_ui_dialogs;
pub use ffi_ui_dialogs::*;
mod ffi_ui_picker;
pub use ffi_ui_picker::*;
mod ffi_ui_thumbs;
pub use ffi_ui_thumbs::*;
mod ffi_ui_text;
pub use ffi_ui_text::*;
mod ffi_text;
pub use ffi_text::*;
mod ffi_path;
mod ffi_unicode;
pub use ffi_unicode::*;
mod ffi_ecs;
pub use ffi_ecs::*;
mod ffi_ecs_sync;
pub use ffi_ecs_sync::*;
mod ffi_data;
pub use ffi_data::*;
mod ffi_compress;
pub use ffi_compress::*;
mod ffi_imaging;
pub use ffi_imaging::*;
mod ffi_imaging_anim;
pub use ffi_imaging_anim::*;
mod ffi_imaging_ops;
pub use ffi_imaging_ops::*;
mod ffi_imaging_data;
pub use ffi_imaging_data::*;
mod ffi_imaging_batch;
pub use ffi_imaging_batch::*;
mod ffi_imaging_doc;
pub use ffi_imaging_doc::*;
mod ffi_imaging_doc_file;
pub use ffi_imaging_doc_file::*;
mod ffi_imaging_doc_paint;
pub use ffi_imaging_doc_paint::*;
mod ffi_imaging_doc_script;
pub use ffi_imaging_doc_script::*;
mod ffi_imaging_doc_geom;
pub use ffi_imaging_doc_geom::*;
mod ffi_imaging_doc_select;
pub use ffi_imaging_doc_select::*;
mod ffi_imaging_doc_xform;
pub use ffi_imaging_doc_xform::*;
mod ffi_imaging_doc_text;
pub use ffi_imaging_doc_text::*;
mod ffi_imaging_doc_filter;
pub use ffi_imaging_doc_filter::*;
mod ffi_imaging_doc_view;
pub use ffi_imaging_doc_view::*;
mod ffi_editor;
mod ffi_imaging_doc_tools;
pub use ffi_editor::*;
pub use ffi_imaging_doc_tools::*;
mod ffi_imaging_doc_guides;
pub use ffi_imaging_doc_guides::*;
mod ffi_imaging_color;
pub use ffi_imaging_color::*;
mod ffi_imaging_browse;
pub use ffi_imaging_browse::*;
pub mod gamepad;
mod particle_draw;
mod particle_text;
pub mod particles;
pub mod present;
pub mod rng;
pub mod sprite;
mod surface;
pub mod text;
pub mod tile_collide;
pub mod tiles;
pub mod timers;
pub mod ui;
pub mod unicode;
pub mod window_size;

#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
mod ffi_gpu;
#[cfg(feature = "window")]
mod ffi_window;

#[cfg(feature = "window")]
mod display;
#[cfg(feature = "window")]
pub use display::*;

pub use anim::{Animation, Playback, SpriteSheet, BK_MAX_FRAME_TIME};
pub use camera::{Camera2D, CameraError};
pub use cursor::{
    BK_CURSOR_ARROW, BK_CURSOR_AUTO, BK_CURSOR_CROSSHAIR, BK_CURSOR_GRAB, BK_CURSOR_GRABBING, BK_CURSOR_HAND,
    BK_CURSOR_MOVE, BK_CURSOR_NOT_ALLOWED, BK_CURSOR_RESIZE_EW, BK_CURSOR_RESIZE_NESW, BK_CURSOR_RESIZE_NS,
    BK_CURSOR_RESIZE_NWSE, BK_CURSOR_TEXT, BK_CURSOR_WAIT,
};
pub use keys::{KeyInfo, KEYS};
pub use particles::{
    Emitter, EmitterConfig, Particle, ParticleError, ParticleSet, ParticleShape, ParticleSprite, ParticleStyle,
    PresetError, SpawnShape,
};
pub use sprite::{BlendMode, BlitOptions, BK_MAX_COORD, BK_MAX_SCALE, BK_MIN_SCALE};
pub use surface::{Color, Rect, Surface, BK_MAX_PIXELS};
pub use text::Font;
pub use tiles::{SolidTiles, TileBodyOptions, TileCollider, TileError, TileLayer, TileSet};
pub use timers::{Timers, BK_MAX_TIMERS};
pub use window_size::{
    MonitorInfo, VideoMode, WindowOptions, BK_SURFACE_FIXED, BK_SURFACE_FOLLOW, BK_VSYNC_FIFO, BK_VSYNC_IMMEDIATE,
    BK_VSYNC_MAILBOX, BK_WINDOW_BORDERLESS, BK_WINDOW_EXCLUSIVE, BK_WINDOW_MAXIMIZED, BK_WINDOW_WINDOWED,
};

/// Image files: decoding PNG and JPEG into a surface, and encoding a surface as PNG.
pub mod imageio {
    pub use crate::image_io::{decode, encode_png};
}

use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Success.
pub const BK_OK: i32 = 0;
/// A required pointer was null.
pub const BK_ERR_NULL: i32 = -1;
/// The library panicked inside the call (a bug; the message says where).
pub const BK_ERR_PANIC: i32 = -2;
/// The window or display failed.
pub const BK_ERR_DISPLAY: i32 = -3;
/// An argument was out of range, or the call does not apply here.
pub const BK_ERR_INVALID: i32 = -4;
/// A file or byte string could not be decoded.
pub const BK_ERR_DECODE: i32 = -5;
/// The GPU reported a failure; `bk_last_error_message` says what.
pub const BK_ERR_GPU: i32 = -6;
/// The handle is not a live handle of the kind the function takes: it was freed, was never made, or is another kind.
pub const BK_ERR_HANDLE: i32 = -7;
/// A file could not be read or written.
pub const BK_ERR_IO: i32 = -9;
/// The device cannot do that (for example, a gamepad that cannot rumble).
pub const BK_ERR_UNSUPPORTED: i32 = -10;
/// A size or memory limit was exceeded (an image too large for the limits given, say).
pub const BK_ERR_LIMIT: i32 = -11;
/// The work was cancelled (see `bk_control_cancel`).
pub const BK_ERR_CANCELLED: i32 = -12;

/// Maximum polygon vertex count accepted over the C ABI.
pub const BK_MAX_POLY_POINTS: usize = 1 << 20;

thread_local! {
    static LAST_ERROR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// How many keys the key table has (see `bk_key_info`).
#[no_mangle]
pub extern "C" fn bk_key_count() -> usize {
    keys::KEYS.len()
}

/// Describe key number `index` (0-based, in code order): its code (`BK_K_*`), the name of its Python
/// constant (such as `K_SPACE`) and a human-readable name (such as `space`). The names are written like
/// `bk_last_error_message`: zero-terminated and cut to fit. `BK_ERR_INVALID` if `index` is out of range.
#[no_mangle]
pub unsafe extern "C" fn bk_key_info(
    index: usize,
    code: *mut i32,
    constant: *mut u8,
    constant_cap: usize,
    name: *mut u8,
    name_cap: usize,
) -> i32 {
    let Some(k) = keys::KEYS.get(index) else { return BK_ERR_INVALID };
    if !code.is_null() {
        *code = k.code;
    }
    copy_out_z(k.constant, constant, constant_cap);
    copy_out_z(k.name, name, name_cap);
    BK_OK
}

/// Handle numbers (for the audio and gamepad handles) count up and are never reused, across every kind, so a freed
/// handle can never come to mean a new object, and a handle of one kind is never a live handle of another.
static NEXT_HANDLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

#[allow(dead_code)] // unused when built without audio, until a gamepad handle is made
pub(crate) fn next_handle() -> usize {
    use std::sync::atomic::Ordering;
    // Skips 0 (null) if the counter ever wraps around.
    let mut id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if id == 0 {
        id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    }
    id
}

/// Remember a human-readable message for the most recent failure on this thread.
pub(crate) fn set_last_error(msg: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = msg.into());
}

/// Copy `s` into `buf` (at most `cap` bytes, no terminator) and return the full length of `s`.
pub(crate) unsafe fn copy_out(s: &str, buf: *mut u8, cap: usize) -> usize {
    let b = s.as_bytes();
    if !buf.is_null() && cap > 0 {
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len().min(cap));
    }
    b.len()
}

/// Like `copy_out`, but the text is always zero-terminated (cut to fit if need be): for C strings.
pub(crate) unsafe fn copy_out_z(s: &str, buf: *mut u8, cap: usize) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let n = s.len().min(cap - 1);
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf, n);
    *buf.add(n) = 0;
}

/// Message describing the last failure on this thread (UTF-8, not NUL-terminated). Returns its full
/// length; pass a null buffer to ask for the length first.
#[no_mangle]
pub unsafe extern "C" fn bk_last_error_message(buf: *mut u8, cap: usize) -> usize {
    LAST_ERROR.with(|e| copy_out(&e.borrow(), buf, cap))
}

fn guard<F: FnOnce() -> i32>(f: F) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(BK_ERR_PANIC)
}

unsafe fn bytes<'a>(p: *const u8, len: usize) -> Option<&'a [u8]> {
    if len > isize::MAX as usize {
        None
    } else if len == 0 {
        Some(&[])
    } else if p.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts(p, len))
    }
}

unsafe fn text_arg<'a>(p: *const c_char, len: usize) -> Option<&'a str> {
    std::str::from_utf8(bytes(p as *const u8, len)?).ok()
}

macro_rules! surf {
    ($p:expr) => {
        match unsafe { $p.as_mut() } {
            Some(s) => s,
            None => return BK_ERR_NULL,
        }
    };
}

/// The library's version as `0x00MMmmpp` (major, minor, patch).
#[no_mangle]
pub extern "C" fn bk_version() -> u32 {
    0x0000_2300
}

// ------------------------------------------------------------------ surfaces

/// Returns null if the size is too large (see `BK_MAX_PIXELS`) or allocation fails.
#[no_mangle]
pub extern "C" fn bk_surface_new(w: u32, h: u32) -> *mut Surface {
    catch_unwind(|| Surface::try_new(w, h).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s))))
        .unwrap_or(std::ptr::null_mut())
}

/// Copies `len` RGBA bytes; `len` must equal w*h*4.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_from_rgba(w: u32, h: u32, data: *const u8, len: usize) -> *mut Surface {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| {
        Surface::from_rgba(w, h, d.to_vec()).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s)))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Decode PNG/JPEG bytes. Returns null on any failure.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_load(data: *const u8, len: usize) -> *mut Surface {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| image_io::decode(d).map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s)))))
        .unwrap_or(std::ptr::null_mut())
}

/// Encode as PNG. On success `*out`/`*out_len` describe a buffer to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_encode_png(s: *const Surface, out: *mut *mut u8, out_len: *mut usize) -> i32 {
    let (Some(s), false, false) = (s.as_ref(), out.is_null(), out_len.is_null()) else { return BK_ERR_NULL };
    guard(|| match image_io::encode_png(s) {
        Ok(v) => {
            let b = v.into_boxed_slice();
            *out_len = b.len();
            *out = Box::into_raw(b) as *mut u8;
            BK_OK
        }
        Err(_) => BK_ERR_DECODE,
    })
}

/// Frees a byte buffer the library handed out (`p` and `len` as it gave them). Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_buffer_free(p: *mut u8, len: usize) {
    if !p.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)));
    }
}

/// Frees a surface. Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_free(s: *mut Surface) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}

/// Change a surface's size in place, keeping the pixels that still fit (top-left aligned); new pixels are
/// transparent and the clip is reset to the whole surface. The surface pointer stays valid; pointers from
/// `bk_surface_pixels` do not. `BK_ERR_INVALID` (nothing changed) if the size is too large (see `BK_MAX_PIXELS`).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_resize(s: *mut Surface, w: u32, h: u32) -> i32 {
    let Some(s) = s.as_mut() else { return BK_ERR_NULL };
    match catch_unwind(AssertUnwindSafe(|| s.resize(w, h))) {
        Ok(true) => BK_OK,
        Ok(false) => {
            set_last_error("surface too large");
            BK_ERR_INVALID
        }
        Err(_) => BK_ERR_PANIC,
    }
}

/// Default options for a `w` x `h` window (logical pixels): a fixed surface of that size, resizable, high-DPI on, no
/// size limits, windowed, `BK_VSYNC_FIFO`. Change the fields you need and pass them to `bk_display_open_ex`.
#[no_mangle]
pub extern "C" fn bk_window_options(w: u32, h: u32) -> WindowOptions {
    WindowOptions::new(w, h)
}

/// Check window options without opening a window: `BK_OK`, or `BK_ERR_INVALID` with the reason in `bk_last_error`.
#[no_mangle]
pub unsafe extern "C" fn bk_window_options_check(opts: *const WindowOptions) -> i32 {
    let Some(o) = opts.as_ref() else { return BK_ERR_NULL };
    match o.validate() {
        Ok(()) => BK_OK,
        Err(e) => {
            set_last_error(e);
            BK_ERR_INVALID
        }
    }
}

/// A surface's width in pixels (0 for null).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_width(s: *const Surface) -> u32 {
    s.as_ref().map_or(0, |s| s.width())
}

/// A surface's height in pixels (0 for null).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_height(s: *const Surface) -> u32 {
    s.as_ref().map_or(0, |s| s.height())
}

/// Pointer to w*h*4 RGBA bytes; valid until the surface is freed or resized.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_pixels(s: *const Surface) -> *const u8 {
    s.as_ref().map_or(std::ptr::null(), |s| s.as_bytes().as_ptr())
}

/// Fills the whole surface with `rgba` (`0xRRGGBBAA`), replacing what was there.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_fill(s: *mut Surface, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.fill(Color::from_u32(rgba));
        BK_OK
    })
}

/// Blends `rgba` over the pixel at (`x`, `y`); points outside the surface are ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_set_pixel(s: *mut Surface, x: i32, y: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.set(x, y, Color::from_u32(rgba));
        BK_OK
    })
}

/// Writes the pixel as 0xRRGGBBAA to `*out`; BK_ERR_INVALID if out of bounds.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_get_pixel(s: *const Surface, x: i32, y: i32, out: *mut u32) -> i32 {
    let (Some(s), false) = (s.as_ref(), out.is_null()) else { return BK_ERR_NULL };
    match s.get(x, y) {
        Some(c) => {
            *out = c.to_u32();
            BK_OK
        }
        None => BK_ERR_INVALID,
    }
}

// ------------------------------------------------------------------- drawing

/// Fills a rectangle (clipped to the surface and its clip rectangle).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_rect(s: *mut Surface, x: i32, y: i32, w: i32, h: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.rect(Rect { x, y, w, h }, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draws a rectangle's outline, `thickness` pixels wide, inside the rectangle.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_rect_outline(
    s: *mut Surface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    thickness: i32,
    rgba: u32,
) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.rect_outline(Rect { x, y, w, h }, thickness, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draws a one-pixel line from (`x0`, `y0`) to (`x1`, `y1`).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_line(s: *mut Surface, x0: i32, y0: i32, x1: i32, y1: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.line(x0, y0, x1, y1, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draws a line `width` pixels wide (a width of 1 or less draws a one-pixel line).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_line_thick(
    s: *mut Surface,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: f32,
    rgba: u32,
) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.line_thick(x0, y0, x1, y1, width, Color::from_u32(rgba));
        BK_OK
    })
}

/// Fills a circle of radius `r` around (`cx`, `cy`).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.circle(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draws a circle's one-pixel outline.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle_outline(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    let s = surf!(s);
    guard(|| {
        s.circle_outline(cx, cy, r, Color::from_u32(rgba));
        BK_OK
    })
}

/// `pts` holds `n` (x, y) pairs, i.e. 2*n i32 values.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_polygon(s: *mut Surface, pts: *const i32, n: usize, rgba: u32) -> i32 {
    let s = surf!(s);
    if n > BK_MAX_POLY_POINTS {
        return BK_ERR_INVALID;
    }
    if n > 0 && pts.is_null() {
        return BK_ERR_NULL;
    }
    let raw: &[i32] = if n == 0 { &[] } else { std::slice::from_raw_parts(pts, n * 2) };
    guard(|| {
        let v: Vec<(i32, i32)> = raw.chunks_exact(2).map(|c| (c[0], c[1])).collect();
        s.polygon(&v, Color::from_u32(rgba));
        BK_OK
    })
}

/// Draws `src` onto `dst` with its top-left corner at (`x`, `y`), blending. `src` must not be `dst`.
#[no_mangle]
pub unsafe extern "C" fn bk_blit(dst: *mut Surface, src: *const Surface, x: i32, y: i32) -> i32 {
    if dst.is_null() || src.is_null() {
        return BK_ERR_NULL;
    }
    // Compare the raw pointers *before* creating any references: a `&mut` and a `&` to the same
    // surface existing together is undefined behaviour in Rust, even if we return right after.
    if std::ptr::eq(dst as *const Surface, src) {
        return BK_ERR_INVALID; // a surface cannot be blitted onto itself
    }
    let (dst, src) = (&mut *dst, &*src);
    guard(|| {
        dst.blit(src, x, y);
        BK_OK
    })
}

// --------------------------------------------------------------------- fonts

/// Parse TTF/OTF bytes. Returns null on failure.
#[no_mangle]
pub unsafe extern "C" fn bk_font_load(data: *const u8, len: usize) -> *mut Font {
    let Some(d) = bytes(data, len) else { return std::ptr::null_mut() };
    catch_unwind(AssertUnwindSafe(|| Font::from_bytes(d).map_or(std::ptr::null_mut(), |f| Box::into_raw(Box::new(f)))))
        .unwrap_or(std::ptr::null_mut())
}

/// brightkiln's built-in font (bk_sans: ASCII, Latin-1, Latin Extended-A, Greek, Cyrillic and common symbols) as a
/// new font, which you release with `bk_font_free` like a loaded one. Each call gives a fresh copy with its own glyph
/// cache. Returns null only if something went badly wrong.
#[no_mangle]
pub extern "C" fn bk_font_builtin() -> *mut Font {
    catch_unwind(|| Box::into_raw(Box::new(Font::builtin()))).unwrap_or(std::ptr::null_mut())
}

/// The built-in font's TrueType file: writes its length to `len` and returns its bytes, or returns null when `len`
/// is null. The bytes belong to the library and stay valid while it is loaded: never free or change them. Save them
/// as a `.ttf` file, or pass them to `bk_font_load`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_builtin_data(len: *mut usize) -> *const u8 {
    let Some(len) = len.as_mut() else { return std::ptr::null() };
    let data = Font::builtin_bytes();
    *len = data.len();
    data.as_ptr()
}

/// Frees a font. Null is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_font_free(f: *mut Font) {
    if !f.is_null() {
        drop(Box::from_raw(f));
    }
}

/// Draw UTF-8 `text` (`len` bytes) with its top-left at (x, y).
#[no_mangle]
pub unsafe extern "C" fn bk_font_draw(
    f: *mut Font,
    dst: *mut Surface,
    text: *const c_char,
    len: usize,
    x: i32,
    y: i32,
    px: f32,
    rgba: u32,
) -> i32 {
    let (Some(f), Some(dst)) = (f.as_mut(), dst.as_mut()) else { return BK_ERR_NULL };
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    guard(|| {
        f.draw(dst, t, x, y, px, Color::from_u32(rgba));
        BK_OK
    })
}

/// Measures `len` bytes of UTF-8 text at `px` pixels: its width and height go to `*w` and `*h` (the height of `""`
/// is the line height).
#[no_mangle]
pub unsafe extern "C" fn bk_font_measure(
    f: *mut Font,
    text: *const c_char,
    len: usize,
    px: f32,
    w: *mut i32,
    h: *mut i32,
) -> i32 {
    let (Some(f), false, false) = (f.as_mut(), w.is_null(), h.is_null()) else { return BK_ERR_NULL };
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    guard(|| {
        let (mw, mh) = f.measure(t, px);
        *w = mw;
        *h = mh;
        BK_OK
    })
}

// ---------------------------------------------------------------- display

#[cfg(feature = "window")]
mod display_ffi {
    use super::*;
    use crate::window_size::{MonitorInfo, VideoMode};
    use std::ffi::{c_char, CStr};

    unsafe fn cstr(p: *const c_char) -> String {
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }

    /// Must be called on the main thread (required on macOS). Returns null on failure.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_open(w: u32, h: u32, title: *const c_char) -> *mut Display {
        let title = cstr(title);
        match catch_unwind(AssertUnwindSafe(|| Display::open(w, h, &title))) {
            Ok(Ok(d)) => Box::into_raw(Box::new(d)),
            Ok(Err(e)) => {
                set_last_error(format!("display open failed: {e}"));
                eprintln!("brightkiln: display open failed: {e}");
                std::ptr::null_mut()
            }
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// The window's framebuffer; owned by the display, valid until `bk_display_close`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_surface(d: *mut Display) -> *mut Surface {
        if d.is_null() {
            std::ptr::null_mut()
        } else {
            (*d).surface_ptr()
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_display_flip(d: *mut Display) -> i32 {
        if d.is_null() {
            return BK_ERR_NULL;
        }
        match catch_unwind(AssertUnwindSafe(|| (*d).flip())) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(_)) => -3,
            Err(_) => BK_ERR_PANIC,
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_title(d: *mut Display, title: *const c_char) -> i32 {
        if d.is_null() {
            return BK_ERR_NULL;
        }
        (*d).set_title(&cstr(title));
        BK_OK
    }

    /// Open a window as `opts` says (see `bk_window_options`), titled with `title_len` bytes of UTF-8 at `title`
    /// (null with 0 for no title). Must be called on the main thread. Returns null on failure, with the reason in
    /// `bk_last_error`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_open_ex(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
    ) -> *mut Display {
        let fail = |e: String| {
            set_last_error(format!("display open failed: {e}"));
            std::ptr::null_mut()
        };
        let Some(o) = opts.as_ref() else { return fail("the options are null".to_string()) };
        let Some(t) = bytes(title as *const u8, title_len) else { return fail("the title is null".to_string()) };
        let title = String::from_utf8_lossy(t).into_owned();
        match catch_unwind(AssertUnwindSafe(|| Display::open_with(o, &title))) {
            Ok(Ok(d)) => Box::into_raw(Box::new(d)),
            Ok(Err(e)) => fail(e),
            Err(_) => std::ptr::null_mut(),
        }
    }

    /// `BK_SURFACE_FIXED` or `BK_SURFACE_FOLLOW` (or an error).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_surface_mode(d: *const Display) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.surface_mode() as i32)
    }

    /// The window's id: the `window` field of its events (from 1, never reused while the program runs; software
    /// and GPU windows share the numbering). 0 if `d` is null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_id(d: *const Display) -> u32 {
        d.as_ref().map_or(0, |d| d.id())
    }

    /// 1 if a following surface has one pixel per screen pixel, 0 if one per logical pixel.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_high_dpi(d: *const Display) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.high_dpi() as i32)
    }

    /// Switch the surface between fixed and following the window's size. Switching to `BK_SURFACE_FOLLOW` resizes
    /// it at once and queues a `BK_EV_RESIZED` event; switching to `BK_SURFACE_FIXED` keeps its current size.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_surface_mode(d: *mut Display, mode: u32, high_dpi: i32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        if !matches!(high_dpi, 0 | 1) {
            set_last_error("high_dpi must be 0 or 1");
            return BK_ERR_INVALID;
        }
        match d.set_surface_mode(mode, high_dpi == 1) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_scale_factor(d: *const Display, out: *mut f64) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        *out = d.scale_factor();
        BK_OK
    }

    /// The window's inner size in screen (physical) pixels.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_size(d: *const Display, w: *mut u32, h: *mut u32) -> i32 {
        let (Some(d), Some(w), Some(h)) = (d.as_ref(), w.as_mut(), h.as_mut()) else { return BK_ERR_NULL };
        (*w, *h) = d.window_size();
        BK_OK
    }

    /// Let the user resize the window (1) or not (0).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_resizable(d: *mut Display, resizable: i32) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        d.set_resizable(resizable != 0);
        BK_OK
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is larger than the maximum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_min_size(d: *mut Display, w: u32, h: u32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        match d.set_min_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is smaller than the minimum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_max_size(d: *mut Display, w: u32, h: u32) -> i32 {
        let Some(d) = d.as_mut() else { return BK_ERR_NULL };
        match d.set_max_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// The window's mode now: `BK_WINDOW_WINDOWED`, `BK_WINDOW_BORDERLESS`, `BK_WINDOW_MAXIMIZED` or
    /// `BK_WINDOW_EXCLUSIVE`, as the system reports it (the user may have changed it); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_mode(d: *const Display) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.window_mode() as i32)
    }

    /// Change the window's mode. `monitor` (borderless and exclusive fullscreen) is a monitor number from 0, or -1
    /// for the window's own monitor. Exclusive fullscreen needs `video`, one of that monitor's modes from
    /// `bk_display_video_modes`; the other modes ignore it (it may be null). `BK_ERR_INVALID` for an unknown mode,
    /// monitor or video mode. The window system answers with a `BK_EV_RESIZED` event once the size has changed.
    /// Asked for while an earlier change is under way, it waits (see `bk_display_window_mode_changing`).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_window_mode(
        d: *const Display,
        mode: u32,
        monitor: i32,
        video: *const VideoMode,
    ) -> i32 {
        let Some(d) = d.as_ref() else { return BK_ERR_NULL };
        let mon = match monitor {
            -1 => None,
            m if m >= 0 => Some(m as u32),
            _ => {
                set_last_error("the monitor must be a number from 0, or -1 for the window's own");
                return BK_ERR_INVALID;
            }
        };
        match catch_unwind(AssertUnwindSafe(|| d.set_window_mode(mode, mon, video.as_ref()))) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// 1 while a mode change from `bk_display_set_window_mode` is still under way or waiting for an earlier one,
    /// else 0 (also for null). A change asked for during another (a fullscreen animation, say) is held until the window
    /// has settled, and only the last one asked for is kept, so the window ends in the mode asked for last. Changes are
    /// carried on while the program polls or runs the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_mode_changing(d: *const Display) -> i32 {
        d.as_ref().map_or(0, |d| d.mode_changing() as i32)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_count(d: *const Display) -> i32 {
        d.as_ref().map_or(BK_ERR_NULL, |d| d.monitor_count() as i32)
    }

    /// Write the number of the monitor the window is on to `out`. `BK_ERR_INVALID` if the system does not say.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_current_monitor(d: *const Display, out: *mut u32) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        match d.current_monitor() {
            Some(i) => {
                *out = i;
                BK_OK
            }
            None => {
                set_last_error("the system does not say which monitor the window is on");
                BK_ERR_INVALID
            }
        }
    }

    /// Where monitor `i` is on the desktop and how large (screen pixels). `BK_ERR_INVALID` if there is no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_info(d: *const Display, i: u32, out: *mut MonitorInfo) -> i32 {
        let (Some(d), Some(out)) = (d.as_ref(), out.as_mut()) else { return BK_ERR_NULL };
        match d.monitor_info(i) {
            Ok(m) => {
                *out = m;
                BK_OK
            }
            Err(e) => {
                set_last_error(e);
                BK_ERR_INVALID
            }
        }
    }

    /// Monitor `i`'s name as UTF-8, copied into `buf` (at most `cap` bytes, no terminator). Returns the name's
    /// full length; 0 if it has none, or there is no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_name(d: *const Display, i: u32, buf: *mut u8, cap: usize) -> usize {
        d.as_ref().and_then(|d| d.monitor_name(i).ok()).map_or(0, |n| copy_out(&n, buf, cap))
    }

    /// Write up to `cap` of monitor `i`'s video modes to `out` (largest first, then highest refresh rate), for
    /// exclusive fullscreen. Returns how many it has in all (0 for no such monitor). `out` may be null to count.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_video_modes(
        d: *const Display,
        i: u32,
        out: *mut VideoMode,
        cap: usize,
    ) -> usize {
        let Some(modes) = d.as_ref().and_then(|d| d.video_modes(i).ok()) else { return 0 };
        if !out.is_null() {
            for (k, m) in modes.iter().take(cap).enumerate() {
                *out.add(k) = *m;
            }
        }
        modes.len()
    }

    /// 1 = event written to `out`, 0 = queue empty, <0 = error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_poll(d: *mut Display, out: *mut InputEvent) -> i32 {
        if d.is_null() || out.is_null() {
            return BK_ERR_NULL;
        }
        match catch_unwind(AssertUnwindSafe(|| (*d).poll())) {
            Ok(Some(e)) => {
                *out = e;
                1
            }
            Ok(None) => 0,
            Err(_) => BK_ERR_PANIC,
        }
    }
}
