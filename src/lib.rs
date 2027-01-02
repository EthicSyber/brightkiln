//! brightkiln: one library for making games and the tools around them.
//!
//! brightkiln is a kiln: a Rust core, written in-house, that grows one piece at a time towards 2D and 3D games of
//! every scale, the tools to make them (scene editors, modeling and animation, image and video editors) and media
//! processing (images, audio, video, data). Everything it does is reachable from three languages: Rust (this
//! crate), C (the header `include/brightkiln.h`, described in `docs/c-api.md`) and Python (the `brightkiln`
//! package, a thin layer over the C ABI, described in `docs/reference.md`). `docs/` has a tutorial for each:
//! `tutorial-rust.md`, `tutorial-c.md` and `tutorial.md` (Python).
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
//! - **Web documents** (`html` feature). The `web` module: the character encodings web pages come in, read and written
//!   as the WHATWG Encoding Standard says; CSS as data; selectors that find elements in HTML and XML; URLs and
//!   international host names as browsers read them.
//! - **Images.** [`imaging`]: [`imaging::Raster`], images in grey, RGB, RGBA or palette modes at 8 or 16 bits or as
//!   floats, sRGB or linear, stored in copy-on-write tiles, with conversions, dithering, palette quantizing,
//!   multi-threaded work with thread-independent results and the PNM file family.
//! - **Numerics.** [`num`]: `sin`, `exp`, `ln`, `pow` and their relatives, and the error, gamma and beta functions, with the
//!   same bits on every system; arrays of numbers with any number of dimensions; NumPy's `.npy` and `.npz` files;
//!   linear algebra, from solving equations to eigenvalues; Fourier transforms and convolution;
//!   random numbers, statistics and noise; and roots, minimization, integrals, splines and Bézier curves;
//!   and charts of all of it.
//! - **Terminals.** [`term`]: programs that run in a terminal, which is put back as it was however they end.
//! - **The system.** [`platform`]: the local time zone, asked of the operating system.
//! - **Audio** (`audio` feature). The `audio` module: decoding many file formats, buffers, synthesis, effects, a
//!   mixer with buses and voices, streaming and a soundboard, played through the system's sound output.
//!
//! # Features
//!
//! - `window` (default): windows, input events and the software presenter.
//! - `audio` (default): the audio module. It adds no dependencies.
//! - `html` (default): the `web` module, and HTML in [`data`]. It adds no dependencies.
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
mod error;
pub use error::ErrorKind;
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
// And the web documents guide's.
#[cfg(all(doctest, feature = "html"))]
#[doc = include_str!("../docs/web.md")]
#[allow(dead_code)]
struct WebGuide;
// And the numerics guide's.
#[cfg(doctest)]
#[doc = include_str!("../docs/numerics.md")]
#[allow(dead_code)]
struct NumericsGuide;
// And the Rust tutorial's. Its examples open windows and draw on the GPU, so it takes both features, and `html`.
#[cfg(all(doctest, feature = "window", feature = "gpu", feature = "html"))]
#[doc = include_str!("../docs/tutorial-rust.md")]
#[allow(dead_code)]
struct RustTutorial;
// And the README's (its Python examples carry a `no-run` tag of their own).
#[cfg(all(doctest, feature = "audio"))]
#[doc = include_str!("../README.md")]
#[allow(dead_code, rustdoc::invalid_codeblock_attributes)]
struct Readme;
#[cfg(feature = "audio")]
mod ffi_audio;
#[cfg(feature = "audio")]
pub use ffi_audio::*;
mod ffi_actions;
pub use ffi_actions::*;
mod ffi_collide;
mod ffi_handle;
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
pub use ffi_timers::*;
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
#[cfg(feature = "html")]
mod ffi_html;
#[cfg(feature = "html")]
pub use ffi_html::*;
#[cfg(feature = "html")]
mod ffi_css;
#[cfg(feature = "html")]
pub use ffi_css::*;
#[cfg(feature = "html")]
mod ffi_url;
#[cfg(feature = "html")]
pub use ffi_url::*;
#[cfg(feature = "html")]
mod ffi_html_make;
#[cfg(feature = "html")]
pub use ffi_html_make::*;
#[cfg(feature = "html")]
mod ffi_template;
#[cfg(feature = "html")]
pub use ffi_template::*;
#[cfg(feature = "html")]
mod ffi_markdown;
#[cfg(feature = "html")]
pub use ffi_markdown::*;
#[cfg(feature = "html")]
mod ffi_cascade;
#[cfg(feature = "html")]
pub use ffi_cascade::*;
#[cfg(feature = "html")]
mod ffi_site;
#[cfg(feature = "html")]
pub use ffi_site::*;
#[cfg(feature = "html")]
mod ffi_pictures;
#[cfg(feature = "html")]
pub use ffi_pictures::*;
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
mod ffi_platform;
pub use ffi_platform::*;
pub mod gamepad;
pub mod num;
mod option_text;
mod particle_draw;
mod particle_text;
pub mod particles;
pub mod platform;
pub mod present;
pub mod rng;
pub mod sprite;
mod surface;
pub mod term;
pub mod text;
pub mod tile_collide;
pub mod tiles;
pub mod timers;
pub mod ui;
pub mod unicode;
#[cfg(feature = "html")]
pub mod web;
pub mod window_size;

#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
mod ffi_gpu;
#[cfg(feature = "gpu")]
pub use ffi_gpu::*;
#[cfg(feature = "window")]
mod ffi_window;
#[cfg(feature = "window")]
pub use ffi_window::*;
mod ffi_num;
mod ffi_num_chart;
pub use ffi_num::*;
pub use ffi_num_chart::*;
mod ffi_num_fit;
pub use ffi_num_fit::*;
mod ffi_num_geometry;
pub use ffi_num_geometry::*;
mod ffi_num_linalg;
pub use ffi_num_linalg::*;
mod ffi_num_methods;
pub use ffi_num_methods::*;
mod ffi_num_ode;
pub use ffi_num_ode::*;
mod ffi_num_signal;
pub use ffi_num_signal::*;
mod ffi_num_sparse;
pub use ffi_num_sparse::*;
mod ffi_num_stats;
pub use ffi_num_stats::*;

#[cfg(feature = "window")]
mod display;
#[cfg(feature = "window")]
pub use display::*;

pub use actions::{BK_MOD_ALT, BK_MOD_CTRL, BK_MOD_SHIFT, BK_MOD_SUPER};
pub use anim::{Animation, Playback, SpriteSheet, BK_MAX_FRAME_TIME};
pub use camera::{Camera2D, CameraError};
pub use cursor::{
    CursorShape, BK_CURSOR_ARROW, BK_CURSOR_AUTO, BK_CURSOR_CROSSHAIR, BK_CURSOR_GRAB, BK_CURSOR_GRABBING,
    BK_CURSOR_HAND, BK_CURSOR_MOVE, BK_CURSOR_NOT_ALLOWED, BK_CURSOR_RESIZE_EW, BK_CURSOR_RESIZE_NESW,
    BK_CURSOR_RESIZE_NS, BK_CURSOR_RESIZE_NWSE, BK_CURSOR_TEXT, BK_CURSOR_WAIT,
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
pub use timers::{Timers, TimersError, BK_MAX_TIMERS};
pub use window_size::{
    CursorGrab, MonitorInfo, SurfaceMode, VideoMode, VsyncMode, WindowError, WindowMode, WindowOptions,
    BK_SURFACE_FIXED, BK_SURFACE_FOLLOW, BK_VSYNC_FIFO, BK_VSYNC_IMMEDIATE, BK_VSYNC_MAILBOX, BK_WINDOW_BORDERLESS,
    BK_WINDOW_EXCLUSIVE, BK_WINDOW_MAXIMIZED, BK_WINDOW_WINDOWED,
};

/// Image files: decoding PNG and JPEG into a surface, and encoding a surface as PNG.
pub mod imageio {
    pub use crate::image_io::{decode, encode_png};
}

use std::os::raw::c_char;
#[cfg(feature = "window")]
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
/// Gives `s` out as text the C way: up to `cap` bytes into `buf` (null with 0 to learn the length), the full
/// length to `*out_len`.
pub(crate) unsafe fn text_to_c(s: &str, buf: *mut u8, cap: usize, out_len: *mut usize) -> Result<i32, i32> {
    let n = crate::ffi_collide::out(out_len, "the length")?;
    if buf.is_null() && cap > 0 {
        return Err(crate::ffi_collide::fail(BK_ERR_NULL, "the buffer is null"));
    }
    *n = copy_out(s, buf, cap);
    Ok(BK_OK)
}

/// A data error (an option text that is wrong) as `BK_ERR_INVALID` with its message.
pub(crate) fn text_error(e: crate::data::DataError) -> i32 {
    crate::ffi_collide::invalid(e.to_string())
}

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

/// The library's version as `0x00MMmmpp` (major, minor, patch).
#[no_mangle]
pub extern "C" fn bk_version() -> u32 {
    0x0000_2800
}

// ------------------------------------------------------------------ surfaces

ffi_handle::handle_table!(pub(crate) SURFACES: Surface, "surface");
ffi_handle::handle_table!(pub(crate) FONTS: Font, "font");

/// Runs `f` with the surface behind a C handle (see `ffi_handle`).
pub(crate) fn with_surface<R>(s: *const Surface, f: impl FnOnce(&mut Surface) -> R) -> Result<R, i32> {
    SURFACES.with(s as usize, f)
}

/// Runs `f` with the font behind a C handle.
pub(crate) fn with_font<R>(f: *const Font, g: impl FnOnce(&mut Font) -> R) -> Result<R, i32> {
    FONTS.with(f as usize, g)
}

/// Gives a new surface to C as a handle in `*out`.
pub(crate) fn surface_out(s: Surface, out: *mut *mut Surface) -> Result<i32, i32> {
    let o = ffi_handle::out_ptr(out, "out_surface")?;
    *o = ffi_handle::as_ptr(SURFACES.insert(s));
    Ok(BK_OK)
}

fn too_large(w: u32, h: u32) -> i32 {
    set_last_error(format!("a {w} x {h} surface is too large (at most BK_MAX_PIXELS pixels) or memory ran out"));
    BK_ERR_INVALID
}

/// Makes a transparent `w` x `h` surface in `*out_surface`. `BK_ERR_INVALID` if the size is too large (see
/// `BK_MAX_PIXELS`) or memory runs out.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_new(w: u32, h: u32, out_surface: *mut *mut Surface) -> i32 {
    ffi_handle::run(|| surface_out(Surface::try_new(w, h).ok_or_else(|| too_large(w, h))?, out_surface))
}

/// Makes a surface in `*out_surface` from `len` RGBA bytes (a copy); `len` must equal `w * h * 4`
/// (`BK_ERR_INVALID`).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_from_rgba(
    w: u32,
    h: u32,
    data: *const u8,
    len: usize,
    out_surface: *mut *mut Surface,
) -> i32 {
    ffi_handle::run(|| {
        let d = bytes(data, len).ok_or_else(|| ffi_collide::fail(BK_ERR_NULL, "data is null"))?;
        let s = Surface::from_rgba(w, h, d.to_vec())
            .ok_or_else(|| ffi_collide::invalid(format!("{len} bytes are not {w} x {h} RGBA pixels (or too large)")))?;
        surface_out(s, out_surface)
    })
}

/// Decodes PNG or JPEG bytes into a surface in `*out_surface`. `BK_ERR_DECODE` with the reason if they cannot be.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_load(data: *const u8, len: usize, out_surface: *mut *mut Surface) -> i32 {
    ffi_handle::run(|| {
        let d = bytes(data, len).ok_or_else(|| ffi_collide::fail(BK_ERR_NULL, "data is null"))?;
        let s = image_io::decode(d).map_err(|e| ffi_collide::fail(BK_ERR_DECODE, e.to_string()))?;
        surface_out(s, out_surface)
    })
}

/// Encode as PNG. On success `*out`/`*out_len` describe a buffer to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_encode_png(s: *const Surface, out: *mut *mut u8, out_len: *mut usize) -> i32 {
    if out.is_null() || out_len.is_null() {
        return BK_ERR_NULL;
    }
    ffi_handle::run(|| {
        let v = with_surface(s, |s| image_io::encode_png(s))?
            .map_err(|e| ffi_collide::fail(BK_ERR_DECODE, e.to_string()))?;
        ffi_handle::bytes_out(v, out, out_len)
    })
}

/// Frees a byte buffer the library handed out (`p` and `len` as it gave them). Null is `BK_OK`; a pointer the library
/// did not hand out (or one freed already) is `BK_ERR_HANDLE`, the right pointer with another length
/// `BK_ERR_INVALID` (nothing freed).
#[no_mangle]
pub unsafe extern "C" fn bk_buffer_free(p: *mut u8, len: usize) -> i32 {
    ffi_handle::buffer_free(p, len)
}

/// How many byte buffers the library has handed out and not yet had back (`bk_buffer_free`).
#[no_mangle]
pub extern "C" fn bk_buffer_live_handles() -> usize {
    ffi_handle::buffers_live()
}

/// Frees a surface. Null is `BK_OK`; a handle not live (freed already) is `BK_ERR_HANDLE`; a window's surface
/// (`bk_display_surface`) is `BK_ERR_INVALID`: its window frees it.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_free(s: *mut Surface) -> i32 {
    SURFACES.free(s as usize)
}

/// How many surface handles are live (windows' surfaces included).
#[no_mangle]
pub extern "C" fn bk_surface_live_handles() -> usize {
    SURFACES.live()
}

/// Change a surface's size in place, keeping the pixels that still fit (top-left aligned); new pixels are
/// transparent and the clip is reset to the whole surface. The handle stays the same; pointers from
/// `bk_surface_pixels` do not stay valid. `BK_ERR_INVALID` (nothing changed) if the size is too large (see
/// `BK_MAX_PIXELS`).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_resize(s: *mut Surface, w: u32, h: u32) -> i32 {
    ffi_handle::run(|| if with_surface(s, |s| s.resize(w, h))? { Ok(BK_OK) } else { Err(too_large(w, h)) })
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
        Err(e) => e.fail(),
    }
}

/// Reads window options from JSON text (`len` bytes of UTF-8; see `WindowOptions::from_text` in the Rust guide:
/// `width` and `height` needed, then `surface` (`"fixed"`, `"follow"`), `high_dpi`, `resizable`, `min_width`,
/// `min_height`, `max_width`, `max_height`, `window_mode` (`"windowed"`, `"borderless"`, `"maximized"`) and `vsync`
/// (`"fifo"`, `"mailbox"`, `"immediate"`)) into `*out_options`, checked as `bk_window_options_check` checks them.
/// `BK_ERR_INVALID` (with the reason) if the text is wrong; `*out_options` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_window_options_from_text(
    text: *const c_char,
    len: usize,
    out_options: *mut WindowOptions,
) -> i32 {
    ffi_handle::run(|| {
        let o = crate::ffi_collide::out(out_options, "the options")?;
        let t = crate::ffi_tiles::text(text, len, "options text")?;
        *o = WindowOptions::from_text(t).map_err(text_error)?;
        Ok(BK_OK)
    })
}

/// Writes window options as one line of JSON (defaults left out; what `bk_window_options_from_text` reads): up to
/// `cap` bytes into `buf` (null with 0 to learn the length), the full length to `*out_len`. `BK_ERR_INVALID` for
/// options `bk_window_options_check` refuses.
#[no_mangle]
pub unsafe extern "C" fn bk_window_options_to_text(
    options: *const WindowOptions,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_handle::run(|| {
        let o = options.as_ref().ok_or_else(|| crate::ffi_collide::fail(BK_ERR_NULL, "the options are null"))?;
        text_to_c(&o.to_text().map_err(text_error)?, buf, cap, out_len)
    })
}

/// A surface's width in pixels (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_width(s: *const Surface) -> u32 {
    with_surface(s, |s| s.width()).unwrap_or(0)
}

/// A surface's height in pixels (0 for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_surface_height(s: *const Surface) -> u32 {
    with_surface(s, |s| s.height()).unwrap_or(0)
}

/// Pointer to `w * h * 4` RGBA bytes (null for a null or dead handle); valid until the surface is freed or
/// resized. Reading or writing through it while another thread draws on the surface is a data race.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_pixels(s: *const Surface) -> *const u8 {
    with_surface(s, |s| s.as_bytes().as_ptr()).unwrap_or(std::ptr::null())
}

/// Runs a drawing call on a surface: the status of the lookup, or `BK_OK`.
fn draw(s: *const Surface, f: impl FnOnce(&mut Surface)) -> i32 {
    ffi_handle::run(|| with_surface(s, f).map(|()| BK_OK))
}

/// Fills the whole surface with `rgba` (`0xRRGGBBAA`), replacing what was there.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_fill(s: *mut Surface, rgba: u32) -> i32 {
    draw(s, |s| s.fill(Color::from_u32(rgba)))
}

/// Blends `rgba` over the pixel at (`x`, `y`); points outside the surface are ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_set_pixel(s: *mut Surface, x: i32, y: i32, rgba: u32) -> i32 {
    draw(s, |s| s.set(x, y, Color::from_u32(rgba)))
}

/// Writes the pixel as 0xRRGGBBAA to `*out`; BK_ERR_INVALID if out of bounds.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_get_pixel(s: *const Surface, x: i32, y: i32, out: *mut u32) -> i32 {
    let Some(out) = out.as_mut() else { return BK_ERR_NULL };
    ffi_handle::run(|| match with_surface(s, |s| s.get(x, y))? {
        Some(c) => {
            *out = c.to_u32();
            Ok(BK_OK)
        }
        None => Err(ffi_collide::invalid(format!("({x}, {y}) is outside the surface"))),
    })
}

// ------------------------------------------------------------------- drawing

/// Fills a rectangle (clipped to the surface and its clip rectangle).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_rect(s: *mut Surface, x: i32, y: i32, w: i32, h: i32, rgba: u32) -> i32 {
    draw(s, |s| s.rect(Rect { x, y, w, h }, Color::from_u32(rgba)))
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
    draw(s, |s| s.rect_outline(Rect { x, y, w, h }, thickness, Color::from_u32(rgba)))
}

/// Draws a one-pixel line from (`x0`, `y0`) to (`x1`, `y1`).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_line(s: *mut Surface, x0: i32, y0: i32, x1: i32, y1: i32, rgba: u32) -> i32 {
    draw(s, |s| s.line(x0, y0, x1, y1, Color::from_u32(rgba)))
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
    draw(s, |s| s.line_thick(x0, y0, x1, y1, width, Color::from_u32(rgba)))
}

/// Fills a circle of radius `r` around (`cx`, `cy`).
#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    draw(s, |s| s.circle(cx, cy, r, Color::from_u32(rgba)))
}

/// Draws a circle's one-pixel outline.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_circle_outline(s: *mut Surface, cx: i32, cy: i32, r: i32, rgba: u32) -> i32 {
    draw(s, |s| s.circle_outline(cx, cy, r, Color::from_u32(rgba)))
}

/// `pts` holds `n` (x, y) pairs, i.e. 2*n i32 values.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_polygon(s: *mut Surface, pts: *const i32, n: usize, rgba: u32) -> i32 {
    if n > BK_MAX_POLY_POINTS {
        return BK_ERR_INVALID;
    }
    if n > 0 && pts.is_null() {
        return BK_ERR_NULL;
    }
    let raw: &[i32] = if n == 0 { &[] } else { std::slice::from_raw_parts(pts, n * 2) };
    let v: Vec<(i32, i32)> = raw.chunks_exact(2).map(|c| (c[0], c[1])).collect();
    draw(s, |s| s.polygon(&v, Color::from_u32(rgba)))
}

/// Draws `src` onto `dst` with its top-left corner at (`x`, `y`), blending. `src` must not be `dst`
/// (`BK_ERR_INVALID`).
#[no_mangle]
pub unsafe extern "C" fn bk_blit(dst: *mut Surface, src: *const Surface, x: i32, y: i32) -> i32 {
    ffi_handle::run(|| {
        SURFACES.with2(dst as usize, src as usize, "a surface cannot be drawn onto itself", |d, s| d.blit(s, x, y))?;
        Ok(BK_OK)
    })
}

// --------------------------------------------------------------------- fonts

/// Parses TTF or OTF bytes into a font in `*out_font`. `BK_ERR_DECODE` with the reason if they cannot be.
#[no_mangle]
pub unsafe extern "C" fn bk_font_load(data: *const u8, len: usize, out_font: *mut *mut Font) -> i32 {
    ffi_handle::run(|| {
        let o = ffi_handle::out_ptr(out_font, "out_font")?;
        let d = bytes(data, len).ok_or_else(|| ffi_collide::fail(BK_ERR_NULL, "data is null"))?;
        let f = Font::from_bytes(d).map_err(|e| ffi_collide::fail(BK_ERR_DECODE, e.to_string()))?;
        *o = ffi_handle::as_ptr(FONTS.insert(f));
        Ok(BK_OK)
    })
}

/// brightkiln's built-in font (bk_sans: ASCII, Latin-1, Latin Extended-A, Greek, Cyrillic and common symbols) as a
/// new font in `*out_font`, which you release with `bk_font_free` like a loaded one. Each call gives a fresh copy with
/// its own glyph cache.
#[no_mangle]
pub unsafe extern "C" fn bk_font_builtin(out_font: *mut *mut Font) -> i32 {
    ffi_handle::run(|| {
        let o = ffi_handle::out_ptr(out_font, "out_font")?;
        *o = ffi_handle::as_ptr(FONTS.insert(Font::builtin()));
        Ok(BK_OK)
    })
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

/// Frees a font. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_font_free(f: *mut Font) -> i32 {
    FONTS.free(f as usize)
}

/// How many font handles are live.
#[no_mangle]
pub extern "C" fn bk_font_live_handles() -> usize {
    FONTS.live()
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
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    ffi_handle::run(|| {
        with_font(f, |f| with_surface(dst, |dst| f.draw(dst, t, x, y, px, Color::from_u32(rgba))))??;
        Ok(BK_OK)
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
    let (Some(w), Some(h)) = (w.as_mut(), h.as_mut()) else { return BK_ERR_NULL };
    let Some(t) = text_arg(text, len) else { return BK_ERR_INVALID };
    ffi_handle::run(|| {
        (*w, *h) = with_font(f, |f| f.measure(t, px))?;
        Ok(BK_OK)
    })
}

// ---------------------------------------------------------------- display

#[cfg(feature = "window")]
pub use display_ffi::*;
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

    pub(crate) static DISPLAYS: ffi_handle::RawTable<Display> = ffi_handle::RawTable::new("window");

    /// Each window's surface handle (`bk_display_surface`), by window handle.
    static WINDOW_SURFACES: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

    /// The window behind a C handle: a raw entry (see `ffi_handle`), used on the main thread.
    pub(crate) fn win<'a>(d: *const Display) -> Result<&'a mut Display, i32> {
        // SAFETY: the window lives while its handle is in the table (removed when it is closed).
        DISPLAYS.get(d as usize).map(|p| unsafe { &mut *p })
    }

    /// `win` for calls returning a status: returns the lookup's code.
    macro_rules! win_or {
        ($d:expr) => {
            match win($d) {
                Ok(d) => d,
                Err(e) => return e,
            }
        };
    }
    pub(crate) use win_or;

    /// The C handle of a window given to a callback as `&mut` (null if it has none).
    pub(crate) fn handle_of(d: &Display) -> *mut Display {
        ffi_handle::as_ptr(DISPLAYS.handle_of(d).unwrap_or(0))
    }

    /// Gives an opened window to C: its handle in `*out`, and a handle for its surface.
    fn display_out(d: Display, out: *mut *mut Display) -> Result<i32, i32> {
        let o = ffi_handle::out_ptr(out, "out_display")?;
        let p = Box::into_raw(Box::new(d));
        let h = DISPLAYS.insert(p);
        // SAFETY: `p` was just made; its framebuffer is boxed, so the pointer stays valid while the window lives.
        let s = SURFACES.insert_raw(unsafe { (*p).surface_ptr() });
        ffi_handle::lock(&WINDOW_SURFACES).push((h, s));
        *o = ffi_handle::as_ptr(h);
        Ok(BK_OK)
    }

    /// Takes a closed window's handles out (the window itself is freed by `close_raw`).
    pub(crate) fn forget_display(h: usize) {
        DISPLAYS.remove(h);
        let mut v = ffi_handle::lock(&WINDOW_SURFACES);
        if let Some(i) = v.iter().position(|&(d, _)| d == h) {
            SURFACES.remove(v.swap_remove(i).1);
        }
    }

    /// How many window handles are live (`bk_display_open`, `_open_ex`).
    #[no_mangle]
    pub extern "C" fn bk_display_live_handles() -> usize {
        DISPLAYS.live()
    }

    /// Opens a window in `*out_display`; `title` is zero-terminated UTF-8 (null: none). Must be called on the main
    /// thread (required on macOS). `BK_ERR_DISPLAY` with the reason if it cannot be opened.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_open(
        w: u32,
        h: u32,
        title: *const c_char,
        out_display: *mut *mut Display,
    ) -> i32 {
        let title = cstr(title);
        ffi_handle::run(|| {
            ffi_handle::out_ptr(out_display, "out_display")?;
            let d = Display::open(w, h, &title)
                .map_err(|e| ffi_collide::fail(BK_ERR_DISPLAY, format!("display open failed: {e}")))?;
            display_out(d, out_display)
        })
    }

    /// The window's framebuffer in `*out_surface`: the same handle every time, owned by the window, valid until
    /// `bk_display_close` (`bk_surface_free` refuses it).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_surface(d: *mut Display, out_surface: *mut *mut Surface) -> i32 {
        let Some(o) = out_surface.as_mut() else { return BK_ERR_NULL };
        let d = win_or!(d);
        let h = handle_of(d) as usize;
        match ffi_handle::lock(&WINDOW_SURFACES).iter().find(|&&(w, _)| w == h) {
            Some(&(_, s)) => {
                *o = ffi_handle::as_ptr(s);
                BK_OK
            }
            None => ffi_collide::fail(BK_ERR_HANDLE, "the window has no surface handle"),
        }
    }

    /// Shows the window's surface (outside a run loop; inside one, the loop presents). `BK_ERR_DISPLAY` if it cannot.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_flip(d: *mut Display) -> i32 {
        let d = win_or!(d);
        match catch_unwind(AssertUnwindSafe(|| d.flip())) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(_)) => -3,
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// Sets the window's title (zero-terminated UTF-8; null for none).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_title(d: *mut Display, title: *const c_char) -> i32 {
        let d = win_or!(d);
        d.set_title(&cstr(title));
        BK_OK
    }

    /// Opens a window in `*out_display` as `opts` says (see `bk_window_options`), titled with `title_len` bytes of
    /// UTF-8 at `title` (null with 0 for no title). Must be called on the main thread. `BK_ERR_INVALID` for options
    /// that cannot be (see `bk_window_options_check`), `BK_ERR_DISPLAY` when the system cannot open it; the reason
    /// in `bk_last_error_message`.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_open_ex(
        opts: *const WindowOptions,
        title: *const c_char,
        title_len: usize,
        out_display: *mut *mut Display,
    ) -> i32 {
        ffi_handle::run(|| {
            ffi_handle::out_ptr(out_display, "out_display")?;
            let o = opts.as_ref().ok_or_else(|| ffi_collide::fail(BK_ERR_NULL, "the options are null"))?;
            let t = bytes(title as *const u8, title_len)
                .ok_or_else(|| ffi_collide::fail(BK_ERR_NULL, "the title is null"))?;
            let title = String::from_utf8_lossy(t).into_owned();
            o.validate().map_err(WindowError::fail)?;
            let d = Display::open_with(o, &title)
                .map_err(|e| ffi_collide::fail(BK_ERR_DISPLAY, format!("display open failed: {e}")))?;
            display_out(d, out_display)
        })
    }

    /// `BK_SURFACE_FIXED` or `BK_SURFACE_FOLLOW` (or an error).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_surface_mode(d: *const Display) -> i32 {
        win(d).map_or_else(|e| e, |d| d.surface_mode() as i32)
    }

    /// The window's id: the `window` field of its events (from 1, never reused while the program runs; software
    /// and GPU windows share the numbering). 0 if `d` is null.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_id(d: *const Display) -> u32 {
        win(d).map_or(0, |d| d.id())
    }

    /// 1 if a following surface has one pixel per screen pixel, 0 if one per logical pixel.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_high_dpi(d: *const Display) -> i32 {
        win(d).map_or_else(|e| e, |d| d.high_dpi() as i32)
    }

    /// Switch the surface between fixed and following the window's size. Switching to `BK_SURFACE_FOLLOW` resizes
    /// it at once and queues a `BK_EV_RESIZED` event; switching to `BK_SURFACE_FIXED` keeps its current size.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_surface_mode(d: *mut Display, mode: u32, high_dpi: i32) -> i32 {
        let d = win_or!(d);
        if !matches!(high_dpi, 0 | 1) {
            set_last_error("high_dpi must be 0 or 1");
            return BK_ERR_INVALID;
        }
        match crate::window_size::SurfaceMode::try_from(mode).and_then(|m| d.set_surface_mode(m, high_dpi == 1)) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_scale_factor(d: *const Display, out: *mut f64) -> i32 {
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = win_or!(d);
        *out = d.scale_factor();
        BK_OK
    }

    /// The window's inner size in screen (physical) pixels.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_size(d: *const Display, w: *mut u32, h: *mut u32) -> i32 {
        let (Some(w), Some(h)) = (w.as_mut(), h.as_mut()) else { return BK_ERR_NULL };
        let d = win_or!(d);
        (*w, *h) = d.window_size();
        BK_OK
    }

    /// Let the user resize the window (1) or not (0).
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_resizable(d: *mut Display, resizable: i32) -> i32 {
        let d = win_or!(d);
        d.set_resizable(resizable != 0);
        BK_OK
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is larger than the maximum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_min_size(d: *mut Display, w: u32, h: u32) -> i32 {
        let d = win_or!(d);
        match d.set_min_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there).
    /// `BK_ERR_INVALID` if it is smaller than the minimum.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_set_max_size(d: *mut Display, w: u32, h: u32) -> i32 {
        let d = win_or!(d);
        match d.set_max_size(w, h) {
            Ok(()) => BK_OK,
            Err(e) => e.fail(),
        }
    }

    /// The window's mode now: `BK_WINDOW_WINDOWED`, `BK_WINDOW_BORDERLESS`, `BK_WINDOW_MAXIMIZED` or
    /// `BK_WINDOW_EXCLUSIVE`, as the system reports it (the user may have changed it); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_mode(d: *const Display) -> i32 {
        win(d).map_or_else(|e| e, |d| d.window_mode() as i32)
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
        let d = win_or!(d);
        let mon = match monitor {
            -1 => None,
            m if m >= 0 => Some(m as u32),
            _ => {
                set_last_error("the monitor must be a number from 0, or -1 for the window's own");
                return BK_ERR_INVALID;
            }
        };
        let mode = match crate::window_size::WindowMode::try_from(mode) {
            Ok(m) => m,
            Err(e) => return e.fail(),
        };
        match catch_unwind(AssertUnwindSafe(|| d.set_window_mode(mode, mon, video.as_ref()))) {
            Ok(Ok(())) => BK_OK,
            Ok(Err(e)) => e.fail(),
            Err(_) => BK_ERR_PANIC,
        }
    }

    /// 1 while a mode change from `bk_display_set_window_mode` is still under way or waiting for an earlier one,
    /// else 0 (also for null). A change asked for during another (a fullscreen animation, say) is held until the window
    /// has settled, and only the last one asked for is kept, so the window ends in the mode asked for last. Changes are
    /// carried on while the program polls or runs the window.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_window_mode_changing(d: *const Display) -> i32 {
        win(d).map_or(0, |d| d.mode_changing() as i32)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them); negative on error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_count(d: *const Display) -> i32 {
        win(d).map_or_else(|e| e, |d| d.monitor_count() as i32)
    }

    /// Write the number of the monitor the window is on to `out`. `BK_ERR_INVALID` if the system does not say.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_current_monitor(d: *const Display, out: *mut u32) -> i32 {
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = win_or!(d);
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
        let Some(out) = out.as_mut() else { return BK_ERR_NULL };
        let d = win_or!(d);
        match d.monitor_info(i) {
            Ok(m) => {
                *out = m;
                BK_OK
            }
            Err(e) => e.fail(),
        }
    }

    /// Monitor `i`'s name as UTF-8, copied into `buf` (at most `cap` bytes, no terminator), its full length in
    /// `*out_len` (0 if it has none). `BK_ERR_INVALID` for no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_name(
        d: *const Display,
        i: u32,
        buf: *mut u8,
        cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if out_len.is_null() {
            return BK_ERR_NULL;
        }
        let d = win_or!(d);
        match d.monitor_name(i) {
            Ok(n) => {
                ffi_imaging::copy_out(n.as_bytes(), buf, cap, out_len);
                BK_OK
            }
            Err(e) => e.fail(),
        }
    }

    /// Monitor `i`'s colour profile as the system keeps it (0.36): its ICC bytes in `*out_data` and `*out_len`, yours to
    /// free with `bk_buffer_free`; null and 0 when the system has none. `BK_ERR_INVALID` for no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_monitor_profile(
        d: *const Display,
        i: u32,
        out_data: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        let d = win_or!(d);
        ffi_platform::profile_out(d.monitor_profile(i), out_data, out_len)
    }

    /// The profile this window's pixels are shown in, in `*out_profile` (0.36; free it with `bk_img_profile_free`): what
    /// colours are converted to so that they look right on the screen the window is on. On macOS it is sRGB, as the
    /// system matches a software window's pixels to the screen itself; on Windows and Linux the monitor's. Null when
    /// the system has none (take it as sRGB); `BK_ERR_UNSUPPORTED` when it is one brightkiln cannot convert to. Ask
    /// now and then: it changes with the window's monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_pixel_profile(d: *const Display, out_profile: *mut *mut BkImgProfile) -> i32 {
        let d = win_or!(d);
        ffi_platform::pixel_profile_out(d.pixel_profile(), out_profile)
    }

    /// Writes up to `cap` of monitor `i`'s video modes to `out` (largest first, then highest refresh rate), for
    /// exclusive fullscreen, and how many it has in all to `*out_count`. `out` may be null with `cap` 0 to count.
    /// `BK_ERR_INVALID` for no such monitor.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_video_modes(
        d: *const Display,
        i: u32,
        out: *mut VideoMode,
        cap: usize,
        out_count: *mut usize,
    ) -> i32 {
        if out_count.is_null() {
            return BK_ERR_NULL;
        }
        let d = win_or!(d);
        match d.video_modes(i) {
            Ok(modes) => ffi_collide::list(&modes, out, cap, out_count).unwrap_or_else(|e| e),
            Err(e) => e.fail(),
        }
    }

    /// 1 = event written to `out`, 0 = queue empty, <0 = error.
    #[no_mangle]
    pub unsafe extern "C" fn bk_display_poll(d: *mut Display, out: *mut InputEvent) -> i32 {
        if out.is_null() {
            return BK_ERR_NULL;
        }
        let d = win_or!(d);
        match catch_unwind(AssertUnwindSafe(|| d.poll())) {
            Ok(Some(e)) => {
                *out = e;
                1
            }
            Ok(None) => 0,
            Err(_) => BK_ERR_PANIC,
        }
    }
}
