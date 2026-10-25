//! C ABI for transformed blits and clip rectangles on software surfaces. The GPU versions are in
//! `ffi_gpu.rs` and take the same `BkBlitOptions`.

use crate::sprite::BlitOptions;
use crate::{guard, set_last_error, Rect, Surface, BK_ERR_INVALID, BK_ERR_NULL, BK_OK};

/// `BkBlitOptions.flags`: mirror the image left to right.
pub const BK_BLIT_FLIP_X: u32 = 1;
/// `BkBlitOptions.flags`: mirror the image top to bottom.
pub const BK_BLIT_FLIP_Y: u32 = 2;
/// `BkBlitOptions.flags`: draw only the `area_*` rectangle of the image (cut to the image) instead of all of it.
pub const BK_BLIT_AREA: u32 = 4;
const KNOWN_FLAGS: u32 = BK_BLIT_FLIP_X | BK_BLIT_FLIP_Y | BK_BLIT_AREA;

/// How `bk_surface_blit_ex` and `bk_gpu_canvas_blit_ex` draw an image. Start from `bk_blit_options_init`
/// (or pass `NULL` for the defaults: the whole image, unchanged, top-left corner at the position).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CBlitOptions {
    /// The part of the image to draw, used when `flags` has `BK_BLIT_AREA`.
    pub area_x: i32,
    pub area_y: i32,
    pub area_w: i32,
    pub area_h: i32,
    /// The point of the drawn part, in its pixels, that lands on the position and that scaling and
    /// rotation turn about (0, 0 is its top-left corner).
    pub pivot_x: f32,
    pub pivot_y: f32,
    /// Scale (1 is the image's own size). Outside `BK_MIN_SCALE..BK_MAX_SCALE`, or not finite, nothing is drawn.
    pub scale_x: f32,
    pub scale_y: f32,
    /// Rotation in degrees, clockwise on screen.
    pub angle: f32,
    /// `BK_BLIT_FLIP_X`, `BK_BLIT_FLIP_Y`, `BK_BLIT_AREA`; any other bit is `BK_ERR_INVALID`.
    pub flags: u32,
    /// Opacity multiplied into the image's own alpha (255 leaves it unchanged, 0 draws nothing).
    pub alpha: u8,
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
    })
}

/// Fill `*out` with the default options: the whole image, scale 1, no rotation or flip, alpha 255.
#[no_mangle]
pub unsafe extern "C" fn bk_blit_options_init(out: *mut CBlitOptions) -> i32 {
    let Some(out) = out.as_mut() else { return BK_ERR_NULL };
    *out = CBlitOptions::default();
    BK_OK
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
    if dst.is_null() || src.is_null() {
        return BK_ERR_NULL;
    }
    if std::ptr::eq(dst as *const Surface, src) {
        set_last_error("a surface cannot be drawn onto itself");
        return BK_ERR_INVALID;
    }
    let o = match blit_options(opts) {
        Ok(o) => o,
        Err(e) => return e,
    };
    let (dst, src) = (&mut *dst, &*src);
    guard(|| {
        dst.blit_ex(src, x, y, &o);
        BK_OK
    })
}

/// Limit all drawing on `s` (including `bk_surface_fill` and blits) to the rectangle, cut to the surface. Reading
/// pixels is not limited. A rectangle with no width or height stops all drawing.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_set_clip(s: *mut Surface, x: i32, y: i32, w: i32, h: i32) -> i32 {
    let Some(s) = s.as_mut() else { return BK_ERR_NULL };
    s.set_clip(Some(Rect { x, y, w, h }));
    BK_OK
}

/// Remove the clip rectangle of `s`, so the whole surface can be drawn on again.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_reset_clip(s: *mut Surface) -> i32 {
    let Some(s) = s.as_mut() else { return BK_ERR_NULL };
    s.set_clip(None);
    BK_OK
}

/// Write the clip rectangle of `s` (the whole surface when there is none) to the non-null outputs.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_clip(s: *const Surface, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32) -> i32 {
    let Some(s) = s.as_ref() else { return BK_ERR_NULL };
    write_rect(s.clip(), x, y, w, h);
    BK_OK
}

pub(crate) unsafe fn write_rect(r: Rect, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32) {
    for (p, v) in [(x, r.x), (y, r.y), (w, r.w), (h, r.h)] {
        if let Some(p) = p.as_mut() {
            *p = v;
        }
    }
}
