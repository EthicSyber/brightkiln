//! The C API for animations, TIFF pages and metadata entries (`bk_img_anim_*`, `bk_img_tiff_*`, `bk_img_meta_text*`,
//! `bk_img_meta_chunk*`, `bk_img_meta_segment*`), on the helpers of `ffi_imaging`.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    bad, copy_out, ctl, encode_text, format_num, free_keep, ierr, input, irun, meta_or_default, new_meta, new_raster,
    open_text, opt_text, path_arg, raster, terr, with_meta, BkControl, BkImgMeta, BkImgRaster, WARNINGS,
};
use crate::imaging::{
    self, tiff, AnimFrame, AnimatedRaster, Blend, ChunkPlace, ComposeOptions, Delay, Dispose, EncodeOptions,
    ImagingError, Raster, RawChunk, RawSegment, TextEntry, TextKind,
};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

// ------------------------------------------------------------------ constants

/// Frame disposal (`BkImgFrame.dispose`): leave the frame on the canvas.
pub const BK_IMG_DISPOSE_NONE: u32 = 0;
/// Clear the frame's rectangle to the background.
pub const BK_IMG_DISPOSE_BACKGROUND: u32 = 1;
/// Put the frame's rectangle back as it was before the frame.
pub const BK_IMG_DISPOSE_PREVIOUS: u32 = 2;

/// Frame blending (`BkImgFrame.blend`): replace the pixels, alpha included.
pub const BK_IMG_BLEND_SOURCE: u32 = 0;
/// Draw over them.
pub const BK_IMG_BLEND_OVER: u32 = 1;

/// Text entry kind (`BkImgText.kind`): Latin-1 (PNG tEXt and zTXt).
pub const BK_IMG_TEXT_LATIN1: u32 = 0;
/// UTF-8 with a language and translated key (PNG iTXt).
pub const BK_IMG_TEXT_UTF8: u32 = 1;

/// A text entry's part (`bk_img_meta_text`): the key.
pub const BK_IMG_TEXT_KEY: u32 = 0;
/// The value.
pub const BK_IMG_TEXT_VALUE: u32 = 1;
/// The language tag.
pub const BK_IMG_TEXT_LANGUAGE: u32 = 2;
/// The translated key.
pub const BK_IMG_TEXT_TRANSLATED_KEY: u32 = 3;

/// Where a raw PNG chunk sits (`bk_img_meta_chunk`): before the palette.
pub const BK_IMG_CHUNK_BEFORE_PLTE: u32 = 0;
/// After the palette, before the image data.
pub const BK_IMG_CHUNK_BEFORE_IDAT: u32 = 1;
/// After the image data.
pub const BK_IMG_CHUNK_AFTER_IDAT: u32 = 2;

/// Field of `bk_img_anim_update_info` (a bit of its `which`): `width`.
pub const BK_IMG_ANIM_SET_WIDTH: u32 = 1;
/// `height`.
pub const BK_IMG_ANIM_SET_HEIGHT: u32 = 2;
/// `plays`.
pub const BK_IMG_ANIM_SET_PLAYS: u32 = 4;
/// `has_background` and `background`.
pub const BK_IMG_ANIM_SET_BACKGROUND: u32 = 8;
/// Every field `bk_img_anim_set_info` sets.
pub const BK_IMG_ANIM_SET_ALL: u32 = 15;

// ------------------------------------------------------------------ types

/// An animation: a canvas size, frames (each a raster at a place on the canvas, with a delay, disposal and
/// blending), a play count, a suggested background, an optional still image and metadata. Free with
/// `bk_img_anim_free`.
#[allow(dead_code)]
pub struct BkImgAnim {
    _private: [u8; 0],
}

/// An animation's own fields (`bk_img_anim_info`, `bk_img_anim_set_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkImgAnimInfo {
    /// The canvas width.
    pub width: u32,
    /// The canvas height.
    pub height: u32,
    /// How many frames there are (read only: `bk_img_anim_set_info` ignores it).
    pub frames: u32,
    /// How many times it plays (0: forever).
    pub plays: u32,
    /// 1 if the file suggests a background colour.
    pub has_background: u8,
    /// The background, 8-bit straight RGBA.
    pub background: [u8; 4],
    /// 1 if there is a still image for readers that do not animate (read only: see `bk_img_anim_set_still`).
    pub has_still: u8,
}

/// A frame's place and timing (its pixels are a raster handle beside it).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkImgFrame {
    /// The frame's left edge on the canvas.
    pub x: u32,
    /// Its top edge.
    pub y: u32,
    /// The delay's numerator, in seconds.
    pub delay_num: u32,
    /// The delay's denominator (0 means 100).
    pub delay_den: u32,
    /// What happens after it is shown (`BK_IMG_DISPOSE_*`).
    pub dispose: u32,
    /// How it is drawn (`BK_IMG_BLEND_*`).
    pub blend: u32,
}

/// What `bk_img_decode_animated` and `bk_img_open_animated` give: a new animation handle and the file's format.
#[repr(C)]
#[derive(Debug)]
pub struct BkImgDecodedAnim {
    /// The animation (one frame for a still file).
    pub anim: *mut BkImgAnim,
    /// The file's format (`BK_IMG_FORMAT_*`).
    pub format: u32,
}

/// A TIFF page as `bk_img_tiff_pages` finds it. Codes are the TIFF tag values.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgTiffPage {
    /// Where the page's directory is in the file.
    pub ifd_offset: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits per sample (the first sample's).
    pub bits_per_sample: u16,
    /// Samples per pixel, extra samples included.
    pub samples_per_pixel: u16,
    /// SampleFormat (1 unsigned, 2 signed, 3 float).
    pub sample_format: u16,
    /// PhotometricInterpretation.
    pub photometric: u16,
    /// Compression.
    pub compression: u16,
    /// Predictor (1 none, 2 horizontal, 3 floating point).
    pub predictor: u16,
    /// 1 if each sample is stored in its own plane.
    pub planar: u8,
    /// 1 if the file is big-endian.
    pub big_endian: u8,
    /// 1 if the file is a BigTIFF.
    pub big_tiff: u8,
    /// 1 if the page is stored in tiles (`tile_width` and `tile_height`), 0 in strips (`rows_per_strip`).
    pub tiled: u8,
    /// Rows per strip, for strips.
    pub rows_per_strip: u32,
    /// Tile width, for tiles.
    pub tile_width: u32,
    /// Tile height, for tiles.
    pub tile_height: u32,
    /// NewSubfileType (1 reduced resolution, 2 one page of many, 4 transparency mask).
    pub subfile_type: u32,
    /// 1 if the page has a PageNumber tag.
    pub has_page_number: u8,
    /// The page's number (from 0).
    pub page_number: u16,
    /// The number of pages (0 when unknown).
    pub page_count: u16,
}

/// One page for `bk_img_tiff_encode_pages`: a raster and its metadata (null: none).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgPage {
    /// The page's pixels.
    pub raster: *const BkImgRaster,
    /// Its metadata, or null.
    pub meta: *const BkImgMeta,
}

/// A text entry to insert (`bk_img_meta_insert_text`): UTF-8 strings as pointer and length (null with length 0 is
/// empty).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgText {
    /// The key.
    pub key: *const c_char,
    /// Its length in bytes.
    pub key_len: usize,
    /// The value.
    pub value: *const c_char,
    /// Its length in bytes.
    pub value_len: usize,
    /// The language tag (UTF-8 entries).
    pub language: *const c_char,
    /// Its length in bytes.
    pub language_len: usize,
    /// The translated key (UTF-8 entries).
    pub translated_key: *const c_char,
    /// Its length in bytes.
    pub translated_key_len: usize,
    /// How it is stored (`BK_IMG_TEXT_LATIN1` or `_UTF8`).
    pub kind: u32,
    /// 1 to store the value compressed.
    pub compressed: u8,
}

/// A raw PNG chunk for `bk_img_meta_set_chunks`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgChunk {
    /// The four-letter name (ASCII letters).
    pub name: [u8; 4],
    /// Where it goes (`BK_IMG_CHUNK_*`).
    pub place: u32,
    /// The chunk's data (may be null when `len` is 0).
    pub data: *const u8,
    /// Its length in bytes.
    pub len: usize,
}

/// A raw JPEG application segment for `bk_img_meta_set_segments`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgSegment {
    /// The marker's second byte, 0xE0 to 0xEF (APP0 to APP15).
    pub marker: u8,
    /// The contents (may be null when `len` is 0).
    pub data: *const u8,
    /// Their length in bytes, up to 65 533.
    pub len: usize,
}

static ANIMS: Mutex<Option<Table<AnimatedRaster>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

/// Canvas options from text (empty: the defaults).
pub(crate) fn compose_text(p: *const c_char, len: usize) -> Result<ComposeOptions, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => ComposeOptions::from_text(t).map_err(terr),
        None => Ok(ComposeOptions::default()),
    }
}

pub(crate) fn new_anim(a: AnimatedRaster) -> *mut BkImgAnim {
    add(&ANIMS, a) as *mut BkImgAnim
}

/// A copy of the animation (its frames' tiles shared).
pub(crate) fn anim(h: *const BkImgAnim) -> Result<AnimatedRaster, i32> {
    let s = find(&ANIMS, h as usize, "animation")?;
    let a = lock(&s).clone();
    Ok(a)
}

fn with_anim(h: *const BkImgAnim, f: impl FnOnce(&mut AnimatedRaster) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&ANIMS, h as usize, "animation")?;
        let mut a = lock(&s);
        f(&mut a)
    })
}

fn frame_c(f: &AnimFrame) -> BkImgFrame {
    BkImgFrame {
        x: f.x,
        y: f.y,
        delay_num: f.delay.num,
        delay_den: f.delay.den,
        dispose: match f.dispose {
            Dispose::None => BK_IMG_DISPOSE_NONE,
            Dispose::Background => BK_IMG_DISPOSE_BACKGROUND,
            Dispose::Previous => BK_IMG_DISPOSE_PREVIOUS,
        },
        blend: match f.blend {
            Blend::Source => BK_IMG_BLEND_SOURCE,
            Blend::Over => BK_IMG_BLEND_OVER,
        },
    }
}

/// A frame from its C fields and raster.
fn frame_in(f: *const BkImgFrame, r: Raster) -> Result<AnimFrame, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let f = unsafe { f.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the frame is null"))?;
    let dispose = match f.dispose {
        BK_IMG_DISPOSE_NONE => Dispose::None,
        BK_IMG_DISPOSE_BACKGROUND => Dispose::Background,
        BK_IMG_DISPOSE_PREVIOUS => Dispose::Previous,
        v => return Err(bad(format!("unknown disposal {v} (BK_IMG_DISPOSE_*)"))),
    };
    let blend = match f.blend {
        BK_IMG_BLEND_SOURCE => Blend::Source,
        BK_IMG_BLEND_OVER => Blend::Over,
        v => return Err(bad(format!("unknown blending {v} (BK_IMG_BLEND_*)"))),
    };
    Ok(AnimFrame { raster: r, x: f.x, y: f.y, delay: Delay { num: f.delay_num, den: f.delay_den }, dispose, blend })
}

fn index_in(i: usize, n: usize, what: &str) -> Result<usize, i32> {
    if i < n {
        Ok(i)
    } else {
        Err(bad(format!("no {what} {i} (there are {n})")))
    }
}

fn insert_at(i: usize, n: usize, what: &str) -> Result<usize, i32> {
    if i <= n {
        Ok(i)
    } else {
        Err(bad(format!("cannot insert {what} {i}: there are {n}")))
    }
}

fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    crate::ffi_handle::bytes_out(b, data, len)
}

fn decoded_anim(o: imaging::OpenedAnimation, out: &mut BkImgDecodedAnim) {
    WARNINGS.with(|w| *w.borrow_mut() = o.warnings);
    out.format = format_num(o.format);
    out.anim = new_anim(o.animation);
}

fn str_arg(p: *const c_char, len: usize, what: &str) -> Result<String, i32> {
    Ok(opt_text(p, len, what)?.unwrap_or("").to_string())
}

// ------------------------------------------------------------------ animations

/// Makes an animation with a `w` x `h` canvas, no frames yet, playing forever. Free with `bk_img_anim_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_new(w: u32, h: u32, out_anim: *mut *mut BkImgAnim) -> i32 {
    irun(|| {
        *out(out_anim, "the new animation")? = new_anim(AnimatedRaster::new(w, h));
        Ok(BK_OK)
    })
}

/// Makes an animation of one frame: a copy of the raster filling the canvas, played once, with a copy of the
/// metadata (null: none).
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_from_raster(
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    out_anim: *mut *mut BkImgAnim,
) -> i32 {
    irun(|| {
        let o = out(out_anim, "the new animation")?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        *o = new_anim(AnimatedRaster::still_image(r, m));
        Ok(BK_OK)
    })
}

/// Makes an animation from whole pictures of one size and format, shown for `delays[i]` (`BkImgFrame`'s
/// `delay_num` and `delay_den`; its other fields are ignored). With `crop` 1, each frame after the first keeps only
/// the rectangle that changed.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_from_canvases(
    rasters: *const *const BkImgRaster,
    delays: *const BkImgFrame,
    count: usize,
    crop: u8,
    out_anim: *mut *mut BkImgAnim,
) -> i32 {
    irun(|| {
        let o = out(out_anim, "the new animation")?;
        if count > 0 && (rasters.is_null() || delays.is_null()) {
            return Err(fail(BK_ERR_NULL, "the pictures or delays are null"));
        }
        let mut pics = Vec::with_capacity(count.min(1 << 16));
        for i in 0..count {
            // SAFETY: the caller promises `count` readable entries in both arrays.
            let (r, d) = unsafe { (*rasters.add(i), *delays.add(i)) };
            pics.push((self::raster(r)?, Delay { num: d.delay_num, den: d.delay_den }));
        }
        let crop = match crop {
            0 => false,
            1 => true,
            v => return Err(bad(format!("crop must be 0 or 1, not {v}"))),
        };
        *o = new_anim(AnimatedRaster::from_canvases(pics, crop).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// A new handle to a copy of the animation (cheap: frames share their tiles).
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_clone(src: *const BkImgAnim, out_anim: *mut *mut BkImgAnim) -> i32 {
    irun(|| {
        let o = out(out_anim, "the new animation")?;
        let a = self::anim(src)?;
        *o = new_anim(a);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_free(anim: *mut BkImgAnim) -> i32 {
    if anim.is_null() {
        return BK_OK;
    }
    free_keep(&ANIMS, anim as usize, "animation")
}

/// How many animation handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_img_anim_live_handles() -> usize {
    table(&ANIMS, |t| t.len())
}

/// 1 if two animations are equal (canvas, frames, timing, play count, background, still image and metadata), 0
/// if not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_equal(a: *const BkImgAnim, b: *const BkImgAnim) -> i32 {
    irun(|| Ok(yes(anim(a)? == anim(b)?)))
}

/// The animation's own fields into `*info`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_info(anim: *const BkImgAnim, info: *mut BkImgAnimInfo) -> i32 {
    with_anim(anim, |a| {
        *out(info, "the info")? = BkImgAnimInfo {
            width: a.width,
            height: a.height,
            frames: a.frames.len().min(u32::MAX as usize) as u32,
            plays: a.plays,
            has_background: a.background.is_some() as u8,
            background: a.background.unwrap_or_default(),
            has_still: a.still.is_some() as u8,
        };
        Ok(BK_OK)
    })
}

/// Sets the canvas size, play count and background from `*info` (`frames` and `has_still` are ignored).
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_set_info(anim: *mut BkImgAnim, info: *const BkImgAnimInfo) -> i32 {
    with_anim(anim, |a| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let i = unsafe { info.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the info is null"))?;
        let bg = match i.has_background {
            0 => None,
            1 => Some(i.background),
            v => return Err(bad(format!("has_background must be 0 or 1, not {v}"))),
        };
        a.width = i.width;
        a.height = i.height;
        a.plays = i.plays;
        a.background = bg;
        Ok(BK_OK)
    })
}

/// Sets only the fields that `which` names (`BK_IMG_ANIM_SET_*` bits) from `*info`, under the handle's lock, so
/// calls from several threads changing different fields never lose one (`bk_img_anim_set_info` sets them all).
/// Nothing changes when a named value is invalid or `which` has an unknown bit.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_update_info(anim: *mut BkImgAnim, info: *const BkImgAnimInfo, which: u32) -> i32 {
    with_anim(anim, |a| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let i = unsafe { info.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the info is null"))?;
        if which & !BK_IMG_ANIM_SET_ALL != 0 {
            return Err(bad(format!("unknown animation fields {which:#x} (BK_IMG_ANIM_SET_*)")));
        }
        let has = |bit: u32| which & bit != 0;
        if has(BK_IMG_ANIM_SET_BACKGROUND) {
            a.background = match i.has_background {
                0 => None,
                1 => Some(i.background),
                v => return Err(bad(format!("has_background must be 0 or 1, not {v}"))),
            };
        }
        if has(BK_IMG_ANIM_SET_WIDTH) {
            a.width = i.width;
        }
        if has(BK_IMG_ANIM_SET_HEIGHT) {
            a.height = i.height;
        }
        if has(BK_IMG_ANIM_SET_PLAYS) {
            a.plays = i.plays;
        }
        Ok(BK_OK)
    })
}

/// Frame `index`: its fields into `*frame` and, when `out_raster` is not null, a new handle to a copy of its pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_frame(
    anim: *const BkImgAnim,
    index: usize,
    frame: *mut BkImgFrame,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    with_anim(anim, |a| {
        let f = &a.frames[index_in(index, a.frames.len(), "frame")?];
        put(frame, frame_c(f));
        if !out_raster.is_null() {
            // SAFETY: checked non-null; the caller promises it is writable.
            unsafe { *out_raster = new_raster(f.raster.clone()) };
        }
        Ok(BK_OK)
    })
}

/// Sets frame `index`'s fields from `*frame` and, when `raster` is not null, its pixels to a copy of that raster.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_set_frame(
    anim: *mut BkImgAnim,
    index: usize,
    frame: *const BkImgFrame,
    raster: *const BkImgRaster,
) -> i32 {
    irun(|| {
        let r = if raster.is_null() { None } else { Some(self::raster(raster)?) };
        let s = find(&ANIMS, anim as usize, "animation")?;
        let mut a = lock(&s);
        let i = index_in(index, a.frames.len(), "frame")?;
        let r = r.unwrap_or_else(|| a.frames[i].raster.clone());
        a.frames[i] = frame_in(frame, r)?;
        Ok(BK_OK)
    })
}

/// Inserts a frame (fields from `*frame`, pixels a copy of `raster`) before frame `index`; `index` equal to the
/// frame count appends it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_insert_frame(
    anim: *mut BkImgAnim,
    index: usize,
    frame: *const BkImgFrame,
    raster: *const BkImgRaster,
) -> i32 {
    irun(|| {
        let r = self::raster(raster)?;
        let f = frame_in(frame, r)?;
        let s = find(&ANIMS, anim as usize, "animation")?;
        let mut a = lock(&s);
        let i = insert_at(index, a.frames.len(), "frame")?;
        a.frames.insert(i, f);
        Ok(BK_OK)
    })
}

/// Removes frame `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_remove_frame(anim: *mut BkImgAnim, index: usize) -> i32 {
    with_anim(anim, |a| {
        let i = index_in(index, a.frames.len(), "frame")?;
        a.frames.remove(i);
        Ok(BK_OK)
    })
}

/// The still image for readers that do not animate: 1 with a new handle to a copy in `*out_raster`, 0 when there is
/// none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_still(anim: *const BkImgAnim, out_raster: *mut *mut BkImgRaster) -> i32 {
    with_anim(anim, |a| {
        let o = out(out_raster, "the raster")?;
        match &a.still {
            Some(r) => {
                *o = new_raster(r.clone());
                Ok(1)
            }
            None => {
                *o = std::ptr::null_mut();
                Ok(0)
            }
        }
    })
}

/// Sets the still image to a copy of `raster`; null removes it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_set_still(anim: *mut BkImgAnim, raster: *const BkImgRaster) -> i32 {
    irun(|| {
        let r = if raster.is_null() { None } else { Some(self::raster(raster)?) };
        let s = find(&ANIMS, anim as usize, "animation")?;
        lock(&s).still = r;
        Ok(BK_OK)
    })
}

/// A new metadata handle holding a copy of the animation's metadata.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_meta(anim: *const BkImgAnim, out_meta: *mut *mut BkImgMeta) -> i32 {
    with_anim(anim, |a| {
        *out(out_meta, "the new metadata")? = new_meta(a.meta.clone());
        Ok(BK_OK)
    })
}

/// Sets the animation's metadata to a copy of `meta` (null: empty metadata).
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_set_meta(anim: *mut BkImgAnim, meta: *const BkImgMeta) -> i32 {
    irun(|| {
        let m = meta_or_default(meta)?;
        let s = find(&ANIMS, anim as usize, "animation")?;
        lock(&s).meta = m;
        Ok(BK_OK)
    })
}

/// `BK_OK` if the animation can be composed and written (a canvas with pixels, frames that fit on it), else
/// `BK_ERR_INVALID` (or `BK_ERR_LIMIT` for a canvas too large) saying why.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_validate(anim: *const BkImgAnim) -> i32 {
    irun(|| {
        let a = self::anim(anim)?;
        a.validate().map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The canvas after frame `index` has been drawn (a new raster), with canvas options as text
/// (`BK_IMG_OPTIONS_COMPOSE`; empty: 8-bit RGBA on a transparent background). Drawing frame `index` replays the
/// frames before it; for every canvas, `bk_img_anim_canvases` is quicker.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_compose(
    anim: *const BkImgAnim,
    index: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the new raster")?;
        let a = self::anim(anim)?;
        let opts = compose_text(options, options_len)?;
        ctl(control)?;
        index_in(index, a.frames.len(), "frame")?;
        *o = new_raster(a.compose_frame(index, &opts).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// Every canvas, one per frame in order, as new raster handles into `out_rasters` (room for `cap`; `*count` is set to
/// the frame count first, and a `cap` below it is `BK_ERR_INVALID` before any work). The control's cancel flag is
/// checked before each canvas; on an error no handle is left behind.
#[no_mangle]
pub unsafe extern "C" fn bk_img_anim_canvases(
    anim: *const BkImgAnim,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_rasters: *mut *mut BkImgRaster,
    cap: usize,
    count: *mut usize,
) -> i32 {
    irun(|| {
        let a = self::anim(anim)?;
        let opts = compose_text(options, options_len)?;
        let (_, cancel) = ctl(control)?;
        let n = a.frames.len();
        put(count, n);
        if cap < n {
            return Err(bad(format!("room for {cap} canvases, the animation has {n} frames")));
        }
        if n > 0 && out_rasters.is_null() {
            return Err(fail(BK_ERR_NULL, "the raster array is null"));
        }
        let mut got = Vec::with_capacity(n);
        for c in a.canvases(&opts).map_err(ierr)? {
            if cancel.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)) {
                return Err(ierr(ImagingError::cancelled()));
            }
            got.push(c.map_err(ierr)?);
        }
        for (i, r) in got.into_iter().enumerate() {
            // SAFETY: the caller promises room for `cap` >= `n` handles.
            unsafe { *out_rasters.add(i) = new_raster(r) };
        }
        Ok(BK_OK)
    })
}

/// Decodes a file's bytes as an animation (a still file gives one frame), with decoding options as text and the
/// control's threads, into `*result`. Warnings as `bk_img_decode`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_decode_animated(
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgDecodedAnim,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let d = input(data, len, "data")?;
        let mut opts = open_text(options, options_len)?;
        opts.threads = ctl(control)?.0;
        decoded_anim(imaging::decode_animated(d, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Reads and decodes the file at `path` (the system's bytes) as `bk_img_decode_animated`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_open_animated(
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgDecodedAnim,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let p = path_arg(path, path_len)?;
        let mut opts = open_text(options, options_len)?;
        opts.threads = ctl(control)?.0;
        decoded_anim(imaging::open_animated(&p, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Encodes an animation with encoding options as text (GIF, PNG as APNG and WebP animate; other formats take one
/// frame) on the control's threads; the bytes as `bk_img_encode` gives them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_encode_animated(
    anim: *const BkImgAnim,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        out(data, "the data")?;
        out(len, "the length")?;
        let a = self::anim(anim)?;
        let opts = encode_text(options, options_len)?
            .ok_or_else(|| bad("encoding options are needed: they name the format"))?;
        let threads = ctl(control)?.0;
        bytes_out(imaging::encode_animated(&a, &opts.with_threads(threads)).map_err(ierr)?, data, len)
    })
}

/// Encodes as `bk_img_encode_animated` and writes the file at `path` (the system's bytes); empty options take the format from
/// the extension.
#[no_mangle]
pub unsafe extern "C" fn bk_img_save_animated(
    path: *const c_char,
    path_len: usize,
    anim: *const BkImgAnim,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let a = self::anim(anim)?;
        let opts = match encode_text(options, options_len)? {
            Some(o) => o,
            None => EncodeOptions::for_path(&p).map_err(ierr)?,
        };
        let threads = ctl(control)?.0;
        imaging::save_animated(&p, &a, &opts.with_threads(threads)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ TIFF pages

/// The pages of a TIFF file, in order: up to `cap` into `pages`, the page count in `*count`. Decode a page with
/// `"page"` in the decoding options.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tiff_pages(
    data: *const u8,
    len: usize,
    pages: *mut BkImgTiffPage,
    cap: usize,
    count: *mut usize,
) -> i32 {
    irun(|| {
        let d = input(data, len, "data")?;
        let ps = tiff::pages(d).map_err(ierr)?;
        put(count, ps.len());
        if !pages.is_null() {
            for (i, p) in ps.iter().take(cap).enumerate() {
                let (tiled, rows, tw, th) = match p.layout {
                    tiff::Layout::Strips { rows_per_strip } => (0, rows_per_strip, 0, 0),
                    tiff::Layout::Tiles { width, height } => (1, 0, width, height),
                };
                let c = BkImgTiffPage {
                    ifd_offset: p.ifd_offset,
                    width: p.width,
                    height: p.height,
                    bits_per_sample: p.bits_per_sample,
                    samples_per_pixel: p.samples_per_pixel,
                    sample_format: p.sample_format.code(),
                    photometric: p.photometric.code(),
                    compression: p.compression.code(),
                    predictor: p.predictor.code(),
                    planar: p.planar as u8,
                    big_endian: p.big_endian as u8,
                    big_tiff: p.big_tiff as u8,
                    tiled,
                    rows_per_strip: rows,
                    tile_width: tw,
                    tile_height: th,
                    subfile_type: p.subfile_type,
                    has_page_number: p.page_number.is_some() as u8,
                    page_number: p.page_number.map_or(0, |n| n.0),
                    page_count: p.page_number.map_or(0, |n| n.1),
                };
                // SAFETY: the caller promises room for `cap` pages.
                unsafe { *pages.add(i) = c };
            }
        }
        Ok(BK_OK)
    })
}

/// Encodes `count` pages into one TIFF file with encoding options as text (`{"tiff": {...}}`; empty: the TIFF
/// defaults) on the control's threads; the bytes as `bk_img_encode` gives them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tiff_encode_pages(
    pages: *const BkImgPage,
    count: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        out(data, "the data")?;
        out(len, "the length")?;
        if count > 0 && pages.is_null() {
            return Err(fail(BK_ERR_NULL, "the pages are null"));
        }
        let mut held = Vec::with_capacity(count.min(1 << 16));
        for i in 0..count {
            // SAFETY: the caller promises `count` readable pages.
            let p = unsafe { *pages.add(i) };
            held.push((self::raster(p.raster)?, meta_or_default(p.meta)?));
        }
        let opts = match encode_text(options, options_len)? {
            None => tiff::EncodeOptions::default(),
            Some(EncodeOptions::Tiff(o)) => o,
            Some(o) => return Err(bad(format!("pages are written as TIFF, not {}", o.format().name()))),
        };
        let threads = ctl(control)?.0;
        let opts = match EncodeOptions::Tiff(opts).with_threads(threads) {
            EncodeOptions::Tiff(o) => o,
            _ => unreachable!("with_threads keeps the format"),
        };
        let refs: Vec<_> = held.iter().map(|(r, m)| (r, m)).collect();
        bytes_out(tiff::encode_pages(&refs, &opts).map_err(ierr)?, data, len)
    })
}

// ------------------------------------------------------------------ metadata entries

/// The number of text entries into `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_text_count(meta: *const BkImgMeta, count: *mut usize) -> i32 {
    with_meta(meta, |m| {
        *out(count, "the count")? = m.text.len();
        Ok(BK_OK)
    })
}

/// One part (`BK_IMG_TEXT_KEY`, `_VALUE`, `_LANGUAGE`, `_TRANSLATED_KEY`) of text entry `index`, as UTF-8 (up to
/// `cap` bytes into `buf`, the full length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_text(
    meta: *const BkImgMeta,
    index: usize,
    part: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_meta(meta, |m| {
        let t = &m.text[index_in(index, m.text.len(), "text entry")?];
        let s = match part {
            BK_IMG_TEXT_KEY => &t.key,
            BK_IMG_TEXT_VALUE => &t.value,
            BK_IMG_TEXT_LANGUAGE => &t.language,
            BK_IMG_TEXT_TRANSLATED_KEY => &t.translated_key,
            v => return Err(bad(format!("unknown text part {v} (BK_IMG_TEXT_KEY ...)"))),
        };
        copy_out(s.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Text entry `index`'s kind (`BK_IMG_TEXT_LATIN1` or `_UTF8`) and whether it is stored compressed (null pointers
/// are skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_text_info(
    meta: *const BkImgMeta,
    index: usize,
    kind: *mut u32,
    compressed: *mut u8,
) -> i32 {
    with_meta(meta, |m| {
        let t = &m.text[index_in(index, m.text.len(), "text entry")?];
        put(kind, if t.kind == TextKind::Latin1 { BK_IMG_TEXT_LATIN1 } else { BK_IMG_TEXT_UTF8 });
        put(compressed, t.compressed as u8);
        Ok(BK_OK)
    })
}

/// Inserts a text entry before entry `index` (the count appends it). The key may not be empty; formats check the
/// rest when writing (a Latin-1 entry with other characters, a key too long for PNG).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_insert_text(meta: *mut BkImgMeta, index: usize, text: *const BkImgText) -> i32 {
    with_meta(meta, |m| {
        // SAFETY: the caller promises a non-null pointer is valid for reads.
        let t = unsafe { text.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the text is null"))?;
        let e = text_in(t)?;
        let i = insert_at(index, m.text.len(), "text entry")?;
        m.text.insert(i, e);
        Ok(BK_OK)
    })
}

/// Removes text entry `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_remove_text(meta: *mut BkImgMeta, index: usize) -> i32 {
    with_meta(meta, |m| {
        let i = index_in(index, m.text.len(), "text entry")?;
        m.text.remove(i);
        Ok(BK_OK)
    })
}

/// The first text entry with this key (exact match): 1 with its index in `*index`, 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_find_text(
    meta: *const BkImgMeta,
    key: *const c_char,
    key_len: usize,
    index: *mut usize,
) -> i32 {
    with_meta(meta, |m| {
        let k = str_arg(key, key_len, "key")?;
        let at = m.text.iter().position(|t| t.key == k);
        put(index, at.unwrap_or(0));
        Ok(yes(at.is_some()))
    })
}

/// The number of raw PNG chunks into `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_chunk_count(meta: *const BkImgMeta, count: *mut usize) -> i32 {
    with_meta(meta, |m| {
        *out(count, "the count")? = m.png_chunks.len();
        Ok(BK_OK)
    })
}

/// Raw PNG chunk `index`: its four-letter name into `name[4]`, its place (`BK_IMG_CHUNK_*`) and its data (up to
/// `cap` bytes into `buf`, the full length in `*len`); null pointers are skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_chunk(
    meta: *const BkImgMeta,
    index: usize,
    name: *mut u8,
    place: *mut u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_meta(meta, |m| {
        let c = &m.png_chunks[index_in(index, m.png_chunks.len(), "chunk")?];
        if !name.is_null() {
            // SAFETY: the caller promises four writable bytes at a non-null `name`.
            unsafe { std::ptr::copy_nonoverlapping(c.name.as_ptr(), name, 4) };
        }
        put(
            place,
            match c.place {
                ChunkPlace::BeforePlte => BK_IMG_CHUNK_BEFORE_PLTE,
                ChunkPlace::BeforeIdat => BK_IMG_CHUNK_BEFORE_IDAT,
                ChunkPlace::AfterIdat => BK_IMG_CHUNK_AFTER_IDAT,
            },
        );
        copy_out(&c.data, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Inserts a raw PNG chunk (a four-letter name, ASCII letters; its place, `BK_IMG_CHUNK_*`; its data) before
/// chunk `index` (the count appends it). PNG writes chunks it does not know only when they are ancillary.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_insert_chunk(
    meta: *mut BkImgMeta,
    index: usize,
    name: *const u8,
    place: u32,
    data: *const u8,
    len: usize,
) -> i32 {
    with_meta(meta, |m| {
        let n = input(name, 4, "chunk name")?;
        let c = chunk_in([n[0], n[1], n[2], n[3]], place, data, len)?;
        let i = insert_at(index, m.png_chunks.len(), "chunk")?;
        m.png_chunks.insert(i, c);
        Ok(BK_OK)
    })
}

/// Removes raw PNG chunk `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_remove_chunk(meta: *mut BkImgMeta, index: usize) -> i32 {
    with_meta(meta, |m| {
        let i = index_in(index, m.png_chunks.len(), "chunk")?;
        m.png_chunks.remove(i);
        Ok(BK_OK)
    })
}

/// The number of raw JPEG application segments into `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_segment_count(meta: *const BkImgMeta, count: *mut usize) -> i32 {
    with_meta(meta, |m| {
        *out(count, "the count")? = m.jpeg_segments.len();
        Ok(BK_OK)
    })
}

/// Raw JPEG segment `index`: its marker's second byte (0xE0 to 0xEF for APP0 to APP15) and its contents (up to
/// `cap` bytes into `buf`, the full length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_segment(
    meta: *const BkImgMeta,
    index: usize,
    marker: *mut u8,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_meta(meta, |m| {
        let s = &m.jpeg_segments[index_in(index, m.jpeg_segments.len(), "segment")?];
        put(marker, s.marker);
        copy_out(&s.data, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Inserts a raw JPEG application segment (marker 0xE0 to 0xEF, contents up to 65 533 bytes) before segment
/// `index` (the count appends it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_insert_segment(
    meta: *mut BkImgMeta,
    index: usize,
    marker: u8,
    data: *const u8,
    len: usize,
) -> i32 {
    with_meta(meta, |m| {
        let s = segment_in(marker, data, len)?;
        let i = insert_at(index, m.jpeg_segments.len(), "segment")?;
        m.jpeg_segments.insert(i, s);
        Ok(BK_OK)
    })
}

/// Removes raw JPEG segment `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_remove_segment(meta: *mut BkImgMeta, index: usize) -> i32 {
    with_meta(meta, |m| {
        let i = index_in(index, m.jpeg_segments.len(), "segment")?;
        m.jpeg_segments.remove(i);
        Ok(BK_OK)
    })
}

/// A text entry from C, checked.
fn text_in(t: &BkImgText) -> Result<TextEntry, i32> {
    let kind = match t.kind {
        BK_IMG_TEXT_LATIN1 => TextKind::Latin1,
        BK_IMG_TEXT_UTF8 => TextKind::Utf8,
        v => return Err(bad(format!("unknown text kind {v} (BK_IMG_TEXT_LATIN1 or _UTF8)"))),
    };
    let compressed = match t.compressed {
        0 => false,
        1 => true,
        v => return Err(bad(format!("compressed must be 0 or 1, not {v}"))),
    };
    let key = str_arg(t.key, t.key_len, "key")?;
    if key.is_empty() {
        return Err(bad("a text entry's key may not be empty"));
    }
    let e = TextEntry {
        key,
        value: str_arg(t.value, t.value_len, "value")?,
        language: str_arg(t.language, t.language_len, "language")?,
        translated_key: str_arg(t.translated_key, t.translated_key_len, "translated key")?,
        kind,
        compressed,
    };
    Ok(e)
}

/// A raw PNG chunk from C, checked.
fn chunk_in(name: [u8; 4], place: u32, data: *const u8, len: usize) -> Result<RawChunk, i32> {
    if !name.iter().all(u8::is_ascii_alphabetic) {
        return Err(bad("a chunk name is four ASCII letters"));
    }
    let place = match place {
        BK_IMG_CHUNK_BEFORE_PLTE => ChunkPlace::BeforePlte,
        BK_IMG_CHUNK_BEFORE_IDAT => ChunkPlace::BeforeIdat,
        BK_IMG_CHUNK_AFTER_IDAT => ChunkPlace::AfterIdat,
        v => return Err(bad(format!("unknown chunk place {v} (BK_IMG_CHUNK_*)"))),
    };
    Ok(RawChunk { name, data: input(data, len, "chunk data")?.to_vec(), place })
}

/// A raw JPEG segment from C, checked.
fn segment_in(marker: u8, data: *const u8, len: usize) -> Result<RawSegment, i32> {
    if !(0xE0..=0xEF).contains(&marker) {
        return Err(bad(format!("an application segment's marker is 0xE0 to 0xEF, not {marker:#04X}")));
    }
    if len > 65533 {
        return Err(bad(format!("a JPEG segment holds up to 65 533 bytes, not {len}")));
    }
    Ok(RawSegment { marker, data: input(data, len, "segment data")?.to_vec() })
}

/// `count` items at `p` (null is fine when `count` is 0).
fn items<'a, T>(p: *const T, count: usize, what: &str) -> Result<&'a [T], i32> {
    if count == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} array is null")));
    }
    // SAFETY: the caller promises `count` readable items at a non-null `p`.
    Ok(unsafe { std::slice::from_raw_parts(p, count) })
}

/// Replaces every text entry with the `count` entries at `texts`, in one call under the handle's lock (every
/// entry is checked first; nothing changes if one is refused).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_texts(meta: *mut BkImgMeta, texts: *const BkImgText, count: usize) -> i32 {
    with_meta(meta, |m| {
        let v = items(texts, count, "text")?.iter().map(text_in).collect::<Result<Vec<_>, _>>()?;
        m.text = v;
        Ok(BK_OK)
    })
}

/// Replaces every raw PNG chunk with the `count` chunks at `chunks`, in one call under the handle's lock (every
/// chunk is checked first; nothing changes if one is refused).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_chunks(meta: *mut BkImgMeta, chunks: *const BkImgChunk, count: usize) -> i32 {
    with_meta(meta, |m| {
        let v = items(chunks, count, "chunk")?
            .iter()
            .map(|c| chunk_in(c.name, c.place, c.data, c.len))
            .collect::<Result<Vec<_>, _>>()?;
        m.png_chunks = v;
        Ok(BK_OK)
    })
}

/// Replaces every raw JPEG application segment with the `count` segments at `segments`, in one call under the
/// handle's lock (every segment is checked first; nothing changes if one is refused).
#[no_mangle]
pub unsafe extern "C" fn bk_img_meta_set_segments(
    meta: *mut BkImgMeta,
    segments: *const BkImgSegment,
    count: usize,
) -> i32 {
    with_meta(meta, |m| {
        let v = items(segments, count, "segment")?
            .iter()
            .map(|x| segment_in(x.marker, x.data, x.len))
            .collect::<Result<Vec<_>, _>>()?;
        m.jpeg_segments = v;
        Ok(BK_OK)
    })
}
