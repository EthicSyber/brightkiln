//! C interface to tile layers (see `tiles.rs` for how they behave).
//!
//! **Layer handles** follow the collision grid's rules: a `BkTileLayer` is a number looked up in a table, never
//! reused, so a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null
//! handle is `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Tile sets** are not handles: the drawing calls borrow your image (a `BkSurface` or a `BkGpuImage`) and take the
//! `BkSpriteSheet` that cuts it into tiles, so the image stays yours and nothing is copied.
//!
//! **Results** are 0 (`BK_OK`) or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, and lists as
//! `(array, cap, *count)`. A refused setting is `BK_ERR_INVALID` and leaves the layer unchanged.

use crate::anim::SpriteSheet;
use crate::camera::Camera2D;
use crate::ffi_camera::{aabb, c_aabb, BkAabb, BkCamera};
use crate::ffi_collide::{c, fail, finite, invalid, list, lock, out, put, run, yes, BkVec2};
use crate::tiles::{tile_frame, tile_id, TileError, TileLayer};
use crate::{copy_out, next_handle, text_arg, Surface, BK_ERR_HANDLE, BK_ERR_IO, BK_ERR_NULL, BK_OK};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};

/// A grid of tile ids.
#[allow(dead_code)]
pub struct BkTileLayer {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

type Table = HashMap<usize, Arc<Mutex<TileLayer>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

pub(crate) fn find(h: *const BkTileLayer) -> Result<Arc<Mutex<TileLayer>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the tile layer handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(
            BK_ERR_HANDLE,
            "that is not a live tile layer handle: it was freed already, never made, or is another kind",
        )
    })
}

fn with(h: *const BkTileLayer, f: impl FnOnce(&mut TileLayer) -> Result<i32, i32>) -> i32 {
    run(|| {
        let l = find(h)?;
        let mut l = lock(&l);
        f(&mut l)
    })
}

/// The code for `e`, with its message set; a parse error's line goes to `*line` (may be null).
fn tile_error(e: TileError, line: *mut u32) -> i32 {
    match &e {
        TileError::Parse { line: n, .. } => put(line, u32::try_from(*n).unwrap_or(u32::MAX)),
        TileError::Io(_) => return fail(BK_ERR_IO, e.to_string()),
        _ => {}
    }
    invalid(e.to_string())
}

pub(crate) fn err(e: TileError) -> i32 {
    tile_error(e, std::ptr::null_mut())
}

fn new_handle(layer: TileLayer, o: &mut *mut BkTileLayer) -> Result<i32, i32> {
    let h = next_handle();
    table(|t| t.insert(h, Arc::new(Mutex::new(layer))));
    *o = h as *mut BkTileLayer;
    Ok(BK_OK)
}

pub(crate) fn text<'a>(p: *const c_char, len: usize, what: &str) -> Result<&'a str, i32> {
    if p.is_null() && len > 0 {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    unsafe { text_arg(p, len) }.ok_or_else(|| invalid(format!("the {what} is not UTF-8 text")))
}

/// Checks a C sprite sheet for drawing: frames at least 1 x 1.
fn sheet(p: *const SpriteSheet) -> Result<SpriteSheet, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let s = unsafe { p.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the sprite sheet is null"))?;
    if s.frame_w == 0 || s.frame_h == 0 {
        return Err(invalid("a sprite sheet's frames must be at least 1 x 1 (fill it with bk_sprite_sheet_init)"));
    }
    Ok(*s)
}

/// The layer and camera (each locked) for a draw call.
fn draw_with(
    layer: *const BkTileLayer,
    cam: *const BkCamera,
    f: impl FnOnce(&TileLayer, &Camera2D) -> Result<i32, i32>,
) -> i32 {
    run(|| {
        let l = find(layer)?;
        let cam = crate::ffi_camera::find(cam)?;
        let l = lock(&l);
        let cam = lock(&cam);
        f(&l, &cam)
    })
}

// ------------------------------------------------------------------ tile ids

/// Writes the id that shows frame `frame` (from 0) mirrored left to right if `flip_x` is nonzero, top to bottom if
/// `flip_y` is, and across its main diagonal (before the flips) if `diag` is, to `*id`: 1, or 0 (writing nothing) if
/// `frame` is too big for an id (`frame + 1` must fit in `BK_TILE_FRAME_MASK`).
#[no_mangle]
pub unsafe extern "C" fn bk_tile_id(frame: u32, flip_x: i32, flip_y: i32, diag: i32, id: *mut u32) -> i32 {
    run(|| {
        let o = out(id, "the id")?;
        Ok(match tile_id(frame, flip_x != 0, flip_y != 0, diag != 0) {
            Some(v) => {
                *o = v;
                1
            }
            None => 0,
        })
    })
}

/// Writes the frame tile id `id` shows to `*frame`: 1, or 0 (writing nothing) for an empty cell (an id whose frame
/// bits are 0).
#[no_mangle]
pub unsafe extern "C" fn bk_tile_frame(id: u32, frame: *mut u32) -> i32 {
    run(|| {
        let o = out(frame, "the frame")?;
        Ok(match tile_frame(id) {
            Some(v) => {
                *o = v;
                1
            }
            None => 0,
        })
    })
}

// ------------------------------------------------------------------ layers

/// Makes an empty layer of `width` by `height` cells (1 to `BK_MAX_TILE_CELLS` cells), each `tile_w` by `tile_h`
/// world units (finite, above 0), with its top-left corner at the world origin. Free with `bk_tilelayer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_new(
    width: u32,
    height: u32,
    tile_w: f32,
    tile_h: f32,
    out_layer: *mut *mut BkTileLayer,
) -> i32 {
    run(|| {
        let o = out(out_layer, "the new layer")?;
        new_handle(TileLayer::new(width, height, tile_w, tile_h).map_err(err)?, o)
    })
}

/// Frees the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_free(layer: *mut BkTileLayer) -> i32 {
    if layer.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(layer as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live tile layer handle: freed twice?")),
    })
}

/// Writes the layer's width and height, in cells, to `*width` and `*height` (either may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_size(layer: *const BkTileLayer, width: *mut u32, height: *mut u32) -> i32 {
    with(layer, |l| {
        put(width, l.width());
        put(height, l.height());
        Ok(BK_OK)
    })
}

/// Writes the size of one cell, in world units, to `*tile_w` and `*tile_h` (either may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_tile_size(layer: *const BkTileLayer, tile_w: *mut f32, tile_h: *mut f32) -> i32 {
    with(layer, |l| {
        let (w, h) = l.tile_size();
        put(tile_w, w);
        put(tile_h, h);
        Ok(BK_OK)
    })
}

/// Sets the size of one cell (finite, above 0; the whole layer must stay within ±`BK_MAX_COORD`).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set_tile_size(layer: *mut BkTileLayer, tile_w: f32, tile_h: f32) -> i32 {
    with(layer, |l| l.set_tile_size(tile_w, tile_h).map(|()| BK_OK).map_err(err))
}

/// Writes the world position of the layer's top-left corner to `*offset`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_offset(layer: *const BkTileLayer, offset: *mut BkVec2) -> i32 {
    with(layer, |l| {
        *out(offset, "the offset")? = c(l.offset());
        Ok(BK_OK)
    })
}

/// Moves the layer's top-left corner to world point `offset` (finite; the layer must stay within ±`BK_MAX_COORD`).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set_offset(layer: *mut BkTileLayer, offset: BkVec2) -> i32 {
    with(layer, |l| {
        let o = finite(offset, "offset")?;
        l.set_offset(o).map(|()| BK_OK).map_err(err)
    })
}

/// Writes the opacity the layer is drawn with (255 opaque, the default) to `*opacity`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_opacity(layer: *const BkTileLayer, opacity: *mut u8) -> i32 {
    with(layer, |l| {
        *out(opacity, "the opacity")? = l.opacity();
        Ok(BK_OK)
    })
}

/// Sets the opacity the layer is drawn with (0 draws nothing).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set_opacity(layer: *mut BkTileLayer, opacity: u8) -> i32 {
    with(layer, |l| {
        l.set_opacity(opacity);
        Ok(BK_OK)
    })
}

/// 1 if the layer is drawn (the default), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_visible(layer: *const BkTileLayer) -> i32 {
    with(layer, |l| Ok(yes(l.visible())))
}

/// Shows (nonzero) or hides the layer.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set_visible(layer: *mut BkTileLayer, visible: i32) -> i32 {
    with(layer, |l| {
        l.set_visible(visible != 0);
        Ok(BK_OK)
    })
}

/// Writes the tile id at cell (`x`, `y`) to `*id` (may be null): 1, or 0 outside the layer.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_get(layer: *const BkTileLayer, x: u32, y: u32, id: *mut u32) -> i32 {
    with(layer, |l| {
        Ok(match l.get(x, y) {
            Some(v) => {
                put(id, v);
                1
            }
            None => 0,
        })
    })
}

/// Puts tile id `id` at cell (`x`, `y`) (0 empties it). `BK_ERR_INVALID` outside the layer.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set(layer: *mut BkTileLayer, x: u32, y: u32, id: u32) -> i32 {
    with(layer, |l| l.set(x, y, id).map(|()| BK_OK).map_err(err))
}

/// Puts tile id `id` in every cell of the `w` by `h` block at (`x`, `y`); the part outside the layer is ignored.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_fill_rect(
    layer: *mut BkTileLayer,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    id: u32,
) -> i32 {
    with(layer, |l| {
        l.fill_rect(x, y, w, h, id);
        Ok(BK_OK)
    })
}

/// Empties every cell.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_clear(layer: *mut BkTileLayer) -> i32 {
    with(layer, |l| {
        l.clear();
        Ok(BK_OK)
    })
}

/// Every cell's id, row by row from the top (`width * height` of them), as a list.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_tiles(
    layer: *const BkTileLayer,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(layer, |l| list(l.tiles(), ids, cap, count))
}

/// Replaces every cell's id with `ids`, row by row from the top. `len` must be `width * height`
/// (`BK_ERR_INVALID` otherwise, changing nothing).
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_set_tiles(layer: *mut BkTileLayer, ids: *const u32, len: usize) -> i32 {
    with(layer, |l| {
        let n = l.tiles().len();
        if len != n {
            return Err(invalid(format!("the layer has {n} cells, not {len}")));
        }
        if ids.is_null() {
            return Err(fail(BK_ERR_NULL, "the ids array is null"));
        }
        // SAFETY: checked non-null; the caller promises `len` readable ids.
        l.tiles_mut().copy_from_slice(unsafe { std::slice::from_raw_parts(ids, len) });
        Ok(BK_OK)
    })
}

/// Writes the world rectangle of cell (`x`, `y`) to `*rect` (may be null): 1, or 0 outside the layer.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_cell_rect(layer: *const BkTileLayer, x: u32, y: u32, rect: *mut BkAabb) -> i32 {
    with(layer, |l| {
        Ok(match l.cell_rect(x, y) {
            Some(r) => {
                put(rect, c_aabb(r));
                1
            }
            None => 0,
        })
    })
}

/// Writes the world rectangle the whole layer covers to `*rect`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_world_bounds(layer: *const BkTileLayer, rect: *mut BkAabb) -> i32 {
    with(layer, |l| {
        *out(rect, "the bounds")? = c_aabb(l.world_bounds());
        Ok(BK_OK)
    })
}

/// Writes the cell world point `p` lies in to `*x`, `*y` (either may be null): 1, or 0 outside the layer. A point
/// on an edge belongs to the cell right of or below it.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_cell_at(layer: *const BkTileLayer, p: BkVec2, x: *mut u32, y: *mut u32) -> i32 {
    with(layer, |l| {
        let p = finite(p, "point")?;
        Ok(match l.cell_at(p) {
            Some((cx, cy)) => {
                put(x, cx);
                put(y, cy);
                1
            }
            None => 0,
        })
    })
}

/// Writes the block of cells touching world rectangle `r` to `*x0`, `*y0`, `*x1`, `*y1`: columns `x0..x1` and rows
/// `y0..y1`, half-open and inside the layer (empty when `r` misses it). It may hold one extra cell on each side.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_cells_in(
    layer: *const BkTileLayer,
    r: BkAabb,
    x0: *mut u32,
    y0: *mut u32,
    x1: *mut u32,
    y1: *mut u32,
) -> i32 {
    with(layer, |l| {
        let r = aabb(r, "rectangle")?;
        if x0.is_null() || y0.is_null() || x1.is_null() || y1.is_null() {
            return Err(fail(BK_ERR_NULL, "an out pointer of bk_tilelayer_cells_in is null"));
        }
        let (a, b, cc, d) = l.cells_in(r);
        put(x0, a);
        put(y0, b);
        put(x1, cc);
        put(y1, d);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ text

/// The layer as tile layer text (UTF-8, not zero-terminated): writes at most `cap` bytes to `buf` (may be null when
/// `cap` is 0) and the full length to `*len`. Call with a null buffer first to learn the length.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_to_text(
    layer: *const BkTileLayer,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(layer, |l| {
        let n = out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        *n = unsafe { copy_out(&l.to_text(), buf, cap) };
        Ok(BK_OK)
    })
}

/// Makes a layer from tile layer text (`len` bytes of UTF-8). `BK_ERR_INVALID` if the text is wrong, with the line
/// (from 1) written to `*line` (may be null) and the problem in the message. Free with `bk_tilelayer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_from_text(
    text: *const c_char,
    len: usize,
    line: *mut u32,
    out_layer: *mut *mut BkTileLayer,
) -> i32 {
    run(|| {
        let o = out(out_layer, "the new layer")?;
        let t = self::text(text, len, "tile layer text")?;
        new_handle(TileLayer::from_text(t).map_err(|e| tile_error(e, line))?, o)
    })
}

/// Reads a layer from the file at `path` (`len` bytes of UTF-8). `BK_ERR_IO` if it cannot be read, or
/// `BK_ERR_INVALID` as for `bk_tilelayer_from_text`. Free with `bk_tilelayer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_load(
    path: *const c_char,
    len: usize,
    line: *mut u32,
    out_layer: *mut *mut BkTileLayer,
) -> i32 {
    run(|| {
        let o = out(out_layer, "the new layer")?;
        let p = text(path, len, "path")?;
        new_handle(TileLayer::load(p).map_err(|e| tile_error(e, line))?, o)
    })
}

/// Writes the layer as tile layer text to the file at `path` (`len` bytes of UTF-8). `BK_ERR_IO` if it cannot be
/// written.
#[no_mangle]
pub unsafe extern "C" fn bk_tilelayer_save(layer: *const BkTileLayer, path: *const c_char, len: usize) -> i32 {
    with(layer, |l| {
        let p = text(path, len, "path")?;
        l.save(p).map(|()| BK_OK).map_err(err)
    })
}

// ------------------------------------------------------------------ drawing

/// Draws the cells of `layer` that `camera` can see onto `dst`, each frame cut from `image` by `*sheet` (filled by
/// `bk_sprite_sheet_init`) and stretched to fill its cell, inside the camera's viewport and `dst`'s clip. A hidden
/// layer draws nothing. `BK_ERR_INVALID` if `dst` and `image` are the same surface.
#[no_mangle]
pub unsafe extern "C" fn bk_surface_draw_tiles(
    dst: *mut Surface,
    layer: *const BkTileLayer,
    image: *const Surface,
    sheet: *const SpriteSheet,
    camera: *const BkCamera,
) -> i32 {
    draw_with(layer, camera, |l, cam| {
        if dst.is_null() || image.is_null() {
            return Err(fail(BK_ERR_NULL, "the surface or the tile image is null"));
        }
        if std::ptr::eq(dst as *const Surface, image) {
            return Err(invalid("a surface cannot be drawn onto itself"));
        }
        let s = self::sheet(sheet)?;
        // SAFETY: checked non-null and distinct; the caller promises valid surfaces.
        let (dst, image) = unsafe { (&mut *dst, &*image) };
        dst.draw_tiles_from(l, image, &s, cam);
        Ok(BK_OK)
    })
}

/// Draws the cells of `layer` that `camera` can see onto the canvas, as `bk_surface_draw_tiles` does (the same
/// pixels), each layer in one batch. The image and the canvas must belong to the same context (`BK_ERR_INVALID`
/// otherwise).
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_gpu_canvas_draw_tiles(
    canvas: *mut crate::gpu::Canvas,
    layer: *const BkTileLayer,
    image: *const crate::gpu::GpuImage,
    sheet: *const SpriteSheet,
    camera: *const BkCamera,
) -> i32 {
    draw_with(layer, camera, |l, cam| {
        // SAFETY: the caller promises null or valid pointers.
        let (Some(canvas), Some(image)) = (unsafe { canvas.as_mut() }, unsafe { image.as_ref() }) else {
            return Err(fail(BK_ERR_NULL, "the canvas or the tile image is null"));
        };
        if !Arc::ptr_eq(image.context(), canvas.context()) {
            return Err(invalid("the image and the canvas belong to different GPU contexts"));
        }
        let s = self::sheet(sheet)?;
        canvas.draw_tiles_from(l, image, &s, cam);
        Ok(BK_OK)
    })
}

/// How many tile layer handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_tilelayer_live_handles() -> usize {
    table(|t| t.len())
}
