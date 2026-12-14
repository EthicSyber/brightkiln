//! C ABI for transformed blits and clip rectangles on software surfaces, and for sprite sheets and
//! animations. The GPU blits are in `ffi_gpu.rs` and take the same `BkBlitOptions`.

use crate::anim::{Animation, Playback, SpriteSheet};
use crate::ffi_collide::{fail, invalid};
use crate::ffi_handle::{as_ptr, handle_table, out_ptr, out_ref, run};
use crate::sprite::{BlendMode, BlitOptions};
use crate::{bytes, set_last_error, with_surface, Color, Rect, Surface, BK_ERR_INVALID, BK_ERR_NULL, BK_OK, SURFACES};
use std::os::raw::c_char;

/// `BkBlitOptions.flags`: mirror the image left to right.
pub const BK_BLIT_FLIP_X: u32 = 1;
/// `BkBlitOptions.flags`: mirror the image top to bottom.
pub const BK_BLIT_FLIP_Y: u32 = 2;
/// `BkBlitOptions.flags`: draw only the `area_*` rectangle of the image (cut to the image) instead of all of it.
pub const BK_BLIT_AREA: u32 = 4;
/// `BkBlitOptions.flags`: multiply every texel by the `tint` colour (without it, `tint` is ignored, so a zeroed
/// struct draws untinted).
pub const BK_BLIT_TINT: u32 = 8;
const KNOWN_FLAGS: u32 = BK_BLIT_FLIP_X | BK_BLIT_FLIP_Y | BK_BLIT_AREA | BK_BLIT_TINT;

/// `BkBlitOptions.blend` and `BkParticleStyle.blend`: straight-alpha "over", the usual see-through mix (the default).
pub const BK_BLEND_ALPHA: u32 = 0;
/// `BkBlitOptions.blend` and `BkParticleStyle.blend`: additive: colour times alpha is added to what is there,
/// saturating at 255 (fire, sparks, glows).
pub const BK_BLEND_ADD: u32 = 1;

/// The blend mode for a C `BK_BLEND_*` value, or `BK_ERR_INVALID`.
pub(crate) fn blend_mode(b: u32) -> Result<BlendMode, i32> {
    match b {
        BK_BLEND_ALPHA => Ok(BlendMode::Alpha),
        BK_BLEND_ADD => Ok(BlendMode::Add),
        _ => {
            set_last_error(format!("unknown blend mode {b} (use BK_BLEND_ALPHA or BK_BLEND_ADD)"));
            Err(BK_ERR_INVALID)
        }
    }
}

/// The C `BK_BLEND_*` value for a blend mode.
pub(crate) fn c_blend(b: BlendMode) -> u32 {
    match b {
        BlendMode::Alpha => BK_BLEND_ALPHA,
        BlendMode::Add => BK_BLEND_ADD,
    }
}

const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };

/// How `bk_surface_blit_ex` and `bk_gpu_canvas_blit_ex` draw an image. Start from `bk_blit_options_init`
/// (or pass `NULL` for the defaults: the whole image, unchanged, top-left corner at the position).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CBlitOptions {
    /// The part of the image to draw, used when `flags` has `BK_BLIT_AREA`.
    pub area_x: i32,
    /// Top edge of the drawn part.
    pub area_y: i32,
    /// Width of the drawn part.
    pub area_w: i32,
    /// Height of the drawn part.
    pub area_h: i32,
    /// The point of the drawn part, in its pixels, that lands on the position and that scaling and
    /// rotation turn about (0, 0 is its top-left corner).
    pub pivot_x: f32,
    /// The pivot's y.
    pub pivot_y: f32,
    /// Scale (1 is the image's own size). Outside `BK_MIN_SCALE..BK_MAX_SCALE`, or not finite, nothing is drawn.
    pub scale_x: f32,
    /// Vertical scale.
    pub scale_y: f32,
    /// Rotation in degrees, clockwise on screen.
    pub angle: f32,
    /// `BK_BLIT_FLIP_X`, `BK_BLIT_FLIP_Y`, `BK_BLIT_AREA`, `BK_BLIT_TINT`; any other bit is `BK_ERR_INVALID`.
    pub flags: u32,
    /// Opacity multiplied into the image's own alpha (255 leaves it unchanged, 0 draws nothing).
    pub alpha: u8,
    /// Colour `0xRRGGBBAA` multiplied into every texel, alpha included (`round(c * t / 255)` per channel), used when
    /// `flags` has `BK_BLIT_TINT`. White (`0xFFFFFFFF`, the default) leaves the image unchanged.
    pub tint: u32,
    /// `BK_BLEND_ALPHA` (0, the default) or `BK_BLEND_ADD`; anything else is `BK_ERR_INVALID`.
    pub blend: u32,
}

impl Default for CBlitOptions {
    fn default() -> Self {
        Self {
            area_x: 0,
            area_y: 0,
            area_w: 0,
            area_h: 0,
            pivot_x: 0.0,
            pivot_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            angle: 0.0,
            flags: 0,
            alpha: 255,
            tint: 0xFFFF_FFFF,
            blend: BK_BLEND_ALPHA,
        }
    }
}

/// The Rust options for `o` (the defaults for null), or `BK_ERR_INVALID` for unknown flag bits.
pub(crate) unsafe fn blit_options(o: *const CBlitOptions) -> Result<BlitOptions, i32> {
    let Some(o) = o.as_ref() else { return Ok(BlitOptions::default()) };
    if o.flags & !KNOWN_FLAGS != 0 {
        set_last_error(format!("unknown BkBlitOptions flag bits 0x{:x}", o.flags & !KNOWN_FLAGS));
        return Err(BK_ERR_INVALID);
    }
    let area = (o.flags & BK_BLIT_AREA != 0).then_some(Rect { x: o.area_x, y: o.area_y, w: o.area_w, h: o.area_h });
    Ok(BlitOptions {
        area,
        pivot: (o.pivot_x, o.pivot_y),
        scale: (o.scale_x, o.scale_y),
        angle: o.angle,
        flip_x: o.flags & BK_BLIT_FLIP_X != 0,
        flip_y: o.flags & BK_BLIT_FLIP_Y != 0,
        alpha: o.alpha,
        tint: if o.flags & BK_BLIT_TINT != 0 { Color::from_u32(o.tint) } else { WHITE },
        blend: blend_mode(o.blend)?,
    })
}

/// The C options for `o` (the inverse of `blit_options`).
pub(crate) fn c_blit_options(o: &BlitOptions) -> CBlitOptions {
    let a = o.area.unwrap_or(Rect { x: 0, y: 0, w: 0, h: 0 });
    let flags = if o.area.is_some() { BK_BLIT_AREA } else { 0 }
        | if o.flip_x { BK_BLIT_FLIP_X } else { 0 }
        | if o.flip_y { BK_BLIT_FLIP_Y } else { 0 }
        | if o.tint != WHITE { BK_BLIT_TINT } else { 0 };
    CBlitOptions {
        area_x: a.x,
        area_y: a.y,
        area_w: a.w,
        area_h: a.h,
        pivot_x: o.pivot.0,
        pivot_y: o.pivot.1,
        scale_x: o.scale.0,
        scale_y: o.scale.1,
        angle: o.angle,
        flags,
        alpha: o.alpha,
        tint: o.tint.to_u32(),
        blend: c_blend(o.blend),
    }
}

/// Fill `*out` with the default options: the whole image, scale 1, no rotation or flip, alpha 255, no tint (white),
/// alpha blending.
#[no_mangle]
pub unsafe extern "C" fn bk_blit_options_init(out: *mut CBlitOptions) -> i32 {
    let Some(out) = out.as_mut() else { return BK_ERR_NULL };
    *out = CBlitOptions::default();
    BK_OK
}

/// Reads blit options from JSON text (`len` bytes of UTF-8: `area` `[x, y, w, h]`, `pivot` and `scale` `[x, y]`,
/// `angle`, `flip_x`, `flip_y`, `alpha` 0 to 255, `tint` `[r, g, b, a]`, `blend` `"alpha"` or `"add"`; keys left out
/// keep the defaults of `bk_blit_options_init`) into `*out_options`, for settings files. `BK_ERR_INVALID` (with the
/// reason) if the text is wrong; `*out_options` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_blit_options_from_text(
    text: *const c_char,
    len: usize,
    out_options: *mut CBlitOptions,
) -> i32 {
    run(|| {
        let o = out_ref(out_options)?;
        let t = crate::ffi_tiles::text(text, len, "options text")?;
        *o = c_blit_options(&BlitOptions::from_text(t).map_err(crate::text_error)?);
        Ok(BK_OK)
    })
}

/// Writes blit options as one line of JSON (defaults left out; what `bk_blit_options_from_text` reads): up to `cap`
/// bytes into `buf` (null with 0 to learn the length), the full length to `*out_len`. `BK_ERR_INVALID` for unknown
/// flag bits or a number that is not finite.
#[no_mangle]
pub unsafe extern "C" fn bk_blit_options_to_text(
    options: *const CBlitOptions,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        if options.is_null() {
            return Err(fail(BK_ERR_NULL, "the options are null"));
        }
        let o = blit_options(options)?;
        crate::text_to_c(&o.to_text().map_err(crate::text_error)?, buf, cap, out_len)
    })
}

/// Draw `src` (or part of it) onto `dst` with its pivot at (`x`, `y`), scaled, rotated, flipped and faded as
/// `opts` says (`NULL` for none), alpha-blended and clipped. With default options and whole-number positions
/// this is exactly `bk_blit`. Options that cannot be drawn (see `BkBlitOptions`, `BK_MAX_COORD`) draw nothing
/// and still return `BK_OK`. `BK_ERR_INVALID` if `dst` and `src` are the same surface.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_blit_ex(
    dst: *mut Surface,
    src: *const Surface,
    x: f32,
    y: f32,
    opts: *const CBlitOptions,
) -> i32 {
    let o = match blit_options(opts) {
        Ok(o) => o,
        Err(e) => return e,
    };
    run(|| {
        SURFACES.with2(dst as usize, src as usize, "a surface cannot be drawn onto itself", |d, s| {
            d.blit_ex(s, x, y, &o)
        })?;
        Ok(BK_OK)
    })
}

/// Limit all drawing on `s` (including `bk_surface_fill` and blits) to the rectangle, cut to the surface. Reading
/// pixels is not limited. A rectangle with no width or height stops all drawing.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_set_clip(s: *mut Surface, x: i32, y: i32, w: i32, h: i32) -> i32 {
    run(|| with_surface(s, |s| s.set_clip(Some(Rect { x, y, w, h }))).map(|()| BK_OK))
}

/// Remove the clip rectangle of `s`, so the whole surface can be drawn on again.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_reset_clip(s: *mut Surface) -> i32 {
    run(|| with_surface(s, |s| s.set_clip(None)).map(|()| BK_OK))
}

/// Write the clip rectangle of `s` (the whole surface when there is none) to the non-null outputs.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_clip(s: *const Surface, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32) -> i32 {
    run(|| {
        write_rect(with_surface(s, |s| s.clip())?, x, y, w, h);
        Ok(BK_OK)
    })
}

pub(crate) unsafe fn write_rect(r: Rect, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32) {
    for (p, v) in [(x, r.x), (y, r.y), (w, r.w), (h, r.h)] {
        if let Some(p) = p.as_mut() {
            *p = v;
        }
    }
}

// ------------------------------------------------------------ sheets and animations

/// Fill `*out` with the grid of `frame_w` x `frame_h` frames that fits on an `image_w` x `image_h` image, `margin`
/// pixels in from its edges and `spacing` pixels apart (0 and 0 for a plain grid). Only whole frames count, so a
/// sheet may have no frames. `BK_ERR_INVALID` if a frame size is 0.
#[no_mangle]
pub unsafe extern "C" fn bk_sprite_sheet_init(
    out: *mut SpriteSheet,
    image_w: u32,
    image_h: u32,
    frame_w: u32,
    frame_h: u32,
    margin: u32,
    spacing: u32,
) -> i32 {
    let Some(out) = out.as_mut() else { return BK_ERR_NULL };
    match SpriteSheet::with_gaps(image_w, image_h, frame_w, frame_h, margin, spacing) {
        Some(s) => {
            *out = s;
            BK_OK
        }
        None => {
            set_last_error("a sprite sheet's frames must be at least 1 x 1");
            BK_ERR_INVALID
        }
    }
}

/// Write the rectangle of frame `index` (left to right, then top to bottom, from 0) to the non-null outputs, ready
/// for `BkBlitOptions.area_*`. `BK_ERR_INVALID` if the sheet has no such frame.
#[no_mangle]
pub unsafe extern "C" fn bk_sprite_sheet_frame(
    sheet: *const SpriteSheet,
    index: u32,
    x: *mut i32,
    y: *mut i32,
    w: *mut i32,
    h: *mut i32,
) -> i32 {
    let Some(sheet) = sheet.as_ref() else { return BK_ERR_NULL };
    match sheet.frame(index) {
        Some(r) => {
            write_rect(r, x, y, w, h);
            BK_OK
        }
        None => {
            set_last_error(format!("frame {index} is not on the sheet ({} frames)", sheet.len()));
            BK_ERR_INVALID
        }
    }
}

/// `bk_animation_new` playback: start again from the first frame after the last.
pub const BK_ANIM_LOOP: u32 = 0;
/// `bk_animation_new` playback: stop on the last frame (`bk_animation_finished` then returns 1).
pub const BK_ANIM_ONCE: u32 = 1;
/// `bk_animation_new` playback: back and forth, without showing the end frames twice.
pub const BK_ANIM_PINGPONG: u32 = 2;

handle_table!(pub(crate) ANIMATIONS: Animation, "animation");

fn with_anim<R>(a: *const Animation, f: impl FnOnce(&mut Animation) -> R) -> Result<R, i32> {
    ANIMATIONS.with(a as usize, f)
}

/// A new animation in `*out_animation` of `n` steps: step `i` shows frame number `frames[i]` for `seconds[i]`
/// seconds (each above 0 and at most `BK_MAX_FRAME_TIME`), played as `playback` says (`BK_ANIM_*`). Free it with
/// `bk_animation_free`. `BK_ERR_NULL` for a null array, `BK_ERR_INVALID` if `n` is 0, or a time or the playback is
/// out of range; `bk_last_error_message` says which.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_new(
    frames: *const u32,
    seconds: *const f64,
    n: usize,
    playback: u32,
    out_animation: *mut *mut Animation,
) -> i32 {
    run(|| {
        let o = out_ptr(out_animation, "out_animation")?;
        let playback = match playback {
            BK_ANIM_LOOP => Playback::Loop,
            BK_ANIM_ONCE => Playback::Once,
            BK_ANIM_PINGPONG => Playback::PingPong,
            _ => return Err(invalid("unknown playback (use BK_ANIM_LOOP, BK_ANIM_ONCE or BK_ANIM_PINGPONG)")),
        };
        let size = |each: usize| n.checked_mul(each).filter(|&b| b <= isize::MAX as usize);
        let (Some(fb), Some(sb)) = (size(4), size(8)) else { return Err(invalid("too many frames")) };
        if n == 0 {
            return Err(invalid("an animation needs at least one frame"));
        }
        let (Some(_), Some(_)) = (bytes(frames as *const u8, fb), bytes(seconds as *const u8, sb)) else {
            return Err(fail(BK_ERR_NULL, "null frames or seconds"));
        };
        let (frames, seconds) = (std::slice::from_raw_parts(frames, n), std::slice::from_raw_parts(seconds, n));
        let steps: Vec<(u32, f64)> = frames.iter().copied().zip(seconds.iter().copied()).collect();
        let a = Animation::with_times(&steps, playback)
            .ok_or_else(|| invalid("each frame's time must be above 0 and at most BK_MAX_FRAME_TIME"))?;
        *o = as_ptr(ANIMATIONS.insert(a));
        Ok(BK_OK)
    })
}

/// Frees an animation. Null is `BK_OK`; a handle not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_free(a: *mut Animation) -> i32 {
    ANIMATIONS.free(a as usize)
}

/// How many animation handles are live.
#[no_mangle]
pub extern "C" fn bk_animation_live_handles() -> usize {
    ANIMATIONS.live()
}

/// Let `seconds` pass. Negative, zero and non-finite times are ignored. Time is kept in whole microseconds, so the
/// same updates always give the same frames.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_update(a: *mut Animation, seconds: f64) -> i32 {
    run(|| with_anim(a, |a| a.update(seconds)).map(|()| BK_OK))
}

/// Jump to `seconds` after the start (0 restarts it).
#[no_mangle]
pub unsafe extern "C" fn bk_animation_set_time(a: *mut Animation, seconds: f64) -> i32 {
    run(|| with_anim(a, |a| a.set_time(seconds)).map(|()| BK_OK))
}

fn get<T>(a: *const Animation, out: *mut T, f: impl FnOnce(&Animation) -> T) -> i32 {
    run(|| {
        let o = out_ref(out)?;
        *o = with_anim(a, |a| f(a))?;
        Ok(BK_OK)
    })
}

/// Seconds since the start, in `*out_seconds`.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_time(a: *const Animation, out_seconds: *mut f64) -> i32 {
    get(a, out_seconds, |a| a.time())
}

/// The frame number to show now, in `*out_frame`.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_frame(a: *const Animation, out_frame: *mut u32) -> i32 {
    get(a, out_frame, |a| a.frame())
}

/// Which step is showing now (0 for the first), in `*out_step`.
#[no_mangle]
pub unsafe extern "C" fn bk_animation_step(a: *const Animation, out_step: *mut usize) -> i32 {
    get(a, out_step, |a| a.step())
}

/// 1 once a `BK_ANIM_ONCE` animation has played to the end, else 0 (also for a null or dead handle).
#[no_mangle]
pub unsafe extern "C" fn bk_animation_finished(a: *const Animation) -> i32 {
    with_anim(a, |a| a.is_finished()).unwrap_or(false) as i32
}
