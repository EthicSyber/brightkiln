//! C interface to tile collision (see `tile_collide.rs` for how it behaves).
//!
//! **Collider handles** follow the grid's rules: a `BkTileCollider` is a number looked up in a table, never reused, so
//! a freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it, then the
//! layer, then the grid or world.
//!
//! **Results** are 0 (`BK_OK`) or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, and lists as
//! `(array, cap, *count)`.

use crate::collide::ShapeId;
use crate::ffi_camera::{c_aabb, BkAabb};
use crate::ffi_collide::{fail, invalid, list, lock, out, put, run, yes, BkCollideGrid};
use crate::ffi_tiles::{err, BkTileLayer};
use crate::ffi_world::BkPhysicsWorld;
use crate::tiles::{SolidTiles, TileBodyOptions, TileCollider, TileError};
use crate::{next_handle, BK_ERR_HANDLE, BK_ERR_NULL, BK_OK};
use std::collections::HashMap;
use std::os::raw::c_void;
use std::sync::{Arc, Mutex};

/// Every non-empty cell is solid.
pub const BK_TILE_SOLID_ANY: u32 = 0;
/// Cells showing one of the listed frames (from 0), turned or flipped any way, are solid.
pub const BK_TILE_SOLID_FRAMES: u32 = 1;
/// Cells holding exactly one of the listed ids (flag bits included) are solid.
pub const BK_TILE_SOLID_IDS: u32 = 2;

/// Answers 1 if a cell holding tile id `id` is solid, 0 if not. Called with the `user` pointer given with it, at most
/// once per distinct id each rebuild (inside `bk_tile_collider_new_fn`, `_set_solid_fn`, `_rebuild` and the syncs),
/// never for id 0. It must not call brightkiln.
pub type BkTileSolidFn = Option<unsafe extern "C" fn(id: u32, user: *mut c_void) -> i32>;

/// How a collider adds its rectangles to a grid or world; `bk_tile_body_options_default` fills in the defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkTileBodyOptions {
    /// Layers the shapes are on (default 1).
    pub layer: u32,
    /// Layers they collide with (default all).
    pub mask: u32,
    /// Friction of world bodies, 0 for ice (default 0.5; unused for a grid).
    pub friction: f32,
    /// Bounciness of world bodies, 0 to 1 (default 0; unused for a grid).
    pub restitution: f32,
    /// The user data given to every shape (default 0).
    pub user_data: u64,
}

/// A tile layer's solid cells as rectangles, kept in a grid or world.
#[allow(dead_code)]
pub struct BkTileCollider {
    _private: [u8; 0],
}

// ------------------------------------------------------------------ plumbing

struct Entry {
    col: TileCollider,
    /// The grid or world handle it feeds (0: none).
    target: usize,
}

type Table = HashMap<usize, Arc<Mutex<Entry>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

fn find(h: *const BkTileCollider) -> Result<Arc<Mutex<Entry>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the tile collider handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(
            BK_ERR_HANDLE,
            "that is not a live tile collider handle: it was freed already, never made, or is another kind",
        )
    })
}

fn with(h: *const BkTileCollider, f: impl FnOnce(&mut Entry) -> Result<i32, i32>) -> i32 {
    run(|| {
        let e = find(h)?;
        let mut e = lock(&e);
        f(&mut e)
    })
}

/// A C predicate, safe to move between threads (the caller promises it may be called from any thread).
struct CSolid {
    f: unsafe extern "C" fn(u32, *mut c_void) -> i32,
    user: usize,
}

fn solid_list(mode: u32, items: *const u32, count: usize) -> Result<SolidTiles, i32> {
    let items: &[u32] = if count == 0 {
        &[]
    } else if items.is_null() {
        return Err(fail(BK_ERR_NULL, "the list of frames or ids is null"));
    } else {
        // SAFETY: the caller promises `count` readable ids at a non-null `items`.
        unsafe { std::slice::from_raw_parts(items, count) }
    };
    match mode {
        BK_TILE_SOLID_ANY => Ok(SolidTiles::any()),
        BK_TILE_SOLID_FRAMES => Ok(SolidTiles::frames(items)),
        BK_TILE_SOLID_IDS => Ok(SolidTiles::ids(items)),
        _ => Err(invalid("the solid mode must be BK_TILE_SOLID_ANY, BK_TILE_SOLID_FRAMES or BK_TILE_SOLID_IDS")),
    }
}

fn solid_fn(f: BkTileSolidFn, user: *mut c_void) -> Result<SolidTiles, i32> {
    let f = f.ok_or_else(|| fail(BK_ERR_NULL, "the solid function is null"))?;
    let c = CSolid { f, user: user as usize };
    // SAFETY: the caller promises the function may be called with `user` while the collider lives.
    Ok(SolidTiles::from_fn(move |id| unsafe { (c.f)(id, c.user as *mut c_void) } != 0))
}

fn new_collider(
    layer: *const BkTileLayer,
    solid: SolidTiles,
    chunk: u32,
    o: &mut *mut BkTileCollider,
) -> Result<i32, i32> {
    let l = crate::ffi_tiles::find(layer)?;
    let col = TileCollider::new(&lock(&l), solid, chunk).map_err(err)?;
    let h = next_handle();
    table(|t| t.insert(h, Arc::new(Mutex::new(Entry { col, target: 0 }))));
    *o = h as *mut BkTileCollider;
    Ok(BK_OK)
}

fn c_body_options(d: &TileBodyOptions) -> BkTileBodyOptions {
    BkTileBodyOptions {
        layer: d.layer,
        mask: d.mask,
        friction: d.friction,
        restitution: d.restitution,
        user_data: d.user_data,
    }
}

fn body_options(p: *const BkTileBodyOptions) -> TileBodyOptions {
    // SAFETY: the caller promises a null or readable pointer.
    match unsafe { p.as_ref() } {
        None => TileBodyOptions::default(),
        Some(o) => TileBodyOptions {
            layer: o.layer,
            mask: o.mask,
            friction: o.friction,
            restitution: o.restitution,
            user_data: o.user_data,
        },
    }
}

/// Checks that `target` is the handle `e` feeds (or that it feeds nothing). A handle it fed that is no longer live
/// is forgotten first.
fn bind(e: &mut Entry, target: usize) -> Result<(), i32> {
    if e.target != 0 && e.target != target {
        if live(e.target) {
            return Err(invalid(
                "the tile collider feeds another grid or world: detach it from that one first (bk_tile_collider_detach_*)",
            ));
        }
        e.col.forget_target();
        e.target = 0;
    }
    Ok(())
}

/// Whether `h` is a live grid or world handle (handle numbers are never shared between kinds).
fn live(h: usize) -> bool {
    crate::ffi_collide::live(h) || crate::ffi_world::live(h)
}

fn sync_error(e: TileError) -> i32 {
    match e {
        TileError::WrongTarget => invalid(
            "the tile collider feeds the other kind of target (a grid or a world): detach it from that one first",
        ),
        e => err(e),
    }
}

// ------------------------------------------------------------------ calls

/// Writes the default body options (layer 1, every mask bit, friction 0.5, restitution 0, user data 0) to `*options`.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_body_options_default(options: *mut BkTileBodyOptions) -> i32 {
    run(|| {
        let o = out(options, "the options")?;
        *o = c_body_options(&TileBodyOptions::default());
        Ok(BK_OK)
    })
}

/// Reads body options from JSON text (`len` bytes of UTF-8: `layer`, `mask`, `friction`, `restitution`,
/// `user_data`; keys left out keep the defaults of `bk_tile_body_options_default`) into `*out_options`.
/// `BK_ERR_INVALID` (with the reason) if the text is wrong; `*out_options` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_body_options_from_text(
    text: *const std::os::raw::c_char,
    len: usize,
    out_options: *mut BkTileBodyOptions,
) -> i32 {
    run(|| {
        let o = out(out_options, "the options")?;
        let t = crate::ffi_tiles::text(text, len, "options text")?;
        *o = c_body_options(&TileBodyOptions::from_text(t).map_err(crate::text_error)?);
        Ok(BK_OK)
    })
}

/// Writes body options as one line of JSON (defaults left out; what `bk_tile_body_options_from_text` reads): up to
/// `cap` bytes into `buf` (null with 0 to learn the length), the full length to `*out_len`. `BK_ERR_INVALID` for a
/// friction or restitution that is negative or not finite.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_body_options_to_text(
    options: *const BkTileBodyOptions,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        if options.is_null() {
            return Err(fail(BK_ERR_NULL, "the options are null"));
        }
        crate::text_to_c(&body_options(options).to_text().map_err(crate::text_error)?, buf, cap, out_len)
    })
}

/// Makes a collider for `layer`'s solid cells merged into rectangles within chunks of `chunk` x `chunk` cells (0: the
/// whole layer is one chunk; 16 suits most levels). `mode` says which cells are solid: `BK_TILE_SOLID_ANY` (every
/// non-empty cell; `items` may be null), `BK_TILE_SOLID_FRAMES` (cells showing one of the `count` frames in `items`)
/// or `BK_TILE_SOLID_IDS` (cells holding exactly one of the ids). The rectangles are built at once; nothing is in a
/// grid or world until a sync. Free with `bk_tile_collider_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_new(
    layer: *const BkTileLayer,
    mode: u32,
    items: *const u32,
    count: usize,
    chunk: u32,
    out_collider: *mut *mut BkTileCollider,
) -> i32 {
    run(|| {
        let o = out(out_collider, "the new collider")?;
        new_collider(layer, solid_list(mode, items, count)?, chunk, o)
    })
}

/// As `bk_tile_collider_new`, with `solid(id, user)` saying which ids are solid (see `BkTileSolidFn`).
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_new_fn(
    layer: *const BkTileLayer,
    solid: BkTileSolidFn,
    user: *mut c_void,
    chunk: u32,
    out_collider: *mut *mut BkTileCollider,
) -> i32 {
    run(|| {
        let o = out(out_collider, "the new collider")?;
        new_collider(layer, solid_fn(solid, user)?, chunk, o)
    })
}

/// Frees the handle. Its shapes stay in the grid or world: detach first to remove them.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_free(collider: *mut BkTileCollider) -> i32 {
    if collider.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(collider as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live tile collider handle: freed twice?")),
    })
}

/// Writes the chunk size in cells (0: the whole layer is one chunk) to `*chunk`.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_chunk(collider: *const BkTileCollider, chunk: *mut u32) -> i32 {
    with(collider, |e| {
        *out(chunk, "the chunk size")? = e.col.chunk();
        Ok(BK_OK)
    })
}

/// Changes which cells are solid, as for `bk_tile_collider_new`; everything is rebuilt on the next rebuild or sync.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_set_solid(
    collider: *mut BkTileCollider,
    mode: u32,
    items: *const u32,
    count: usize,
) -> i32 {
    with(collider, |e| {
        e.col.set_solid(solid_list(mode, items, count)?);
        Ok(BK_OK)
    })
}

/// Changes which cells are solid to those `solid(id, user)` answers 1 for; everything is rebuilt on the next rebuild
/// or sync.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_set_solid_fn(
    collider: *mut BkTileCollider,
    solid: BkTileSolidFn,
    user: *mut c_void,
) -> i32 {
    with(collider, |e| {
        e.col.set_solid(solid_fn(solid, user)?);
        Ok(BK_OK)
    })
}

/// Marks the chunks touching cells `x..x+w`, `y..y+h` (clipped to the layer) to be rebuilt: call it after changing
/// those cells.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_invalidate(
    collider: *mut BkTileCollider,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> i32 {
    with(collider, |e| {
        e.col.invalidate(x, y, w, h);
        Ok(BK_OK)
    })
}

/// Marks every chunk to be rebuilt.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_invalidate_all(collider: *mut BkTileCollider) -> i32 {
    with(collider, |e| {
        e.col.invalidate_all();
        Ok(BK_OK)
    })
}

/// Re-merges the marked chunks of `layer` (all of them if its size, tile size or offset changed) without touching
/// the grid or world, and writes how many chunks' rectangles changed to `*changed` (may be null). The syncs do
/// this themselves.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_rebuild(
    collider: *mut BkTileCollider,
    layer: *const BkTileLayer,
    changed: *mut usize,
) -> i32 {
    with(collider, |e| {
        let l = crate::ffi_tiles::find(layer)?;
        let n = e.col.rebuild(&lock(&l));
        put(changed, n);
        Ok(BK_OK)
    })
}

/// Every rectangle (world units) as of the last rebuild or sync, chunk by chunk, as a list.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_rects(
    collider: *const BkTileCollider,
    rects: *mut BkAabb,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(collider, |e| {
        let r: Vec<BkAabb> = e.col.rects().into_iter().map(c_aabb).collect();
        list(&r, rects, cap, count)
    })
}

/// The ids of the collider's shapes (or bodies) in its grid or world, in the order of `bk_tile_collider_rects` as of
/// the last sync, as a list; empty before the first sync and after a detach.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_ids(
    collider: *const BkTileCollider,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(collider, |e| {
        let v: Vec<u32> = e.col.ids().into_iter().map(ShapeId::get).collect();
        list(&v, ids, cap, count)
    })
}

/// 1 if shape or body `id` is one of the collider's, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_owns(collider: *const BkTileCollider, id: u32) -> i32 {
    with(collider, |e| Ok(yes(e.col.ids().into_iter().any(|s| s.get() == id))))
}

/// Rebuilds what is out of date and brings `grid`'s shapes in line: changed chunks' old shapes are removed and their
/// new rectangles inserted with the options' layer, mask and user data (`options` null: the defaults). Changed
/// options re-add every shape. A collider feeds one grid or world: another live one is `BK_ERR_INVALID` until you
/// detach (one that was freed is simply forgotten).
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_sync_grid(
    collider: *mut BkTileCollider,
    layer: *const BkTileLayer,
    grid: *mut BkCollideGrid,
    options: *const BkTileBodyOptions,
) -> i32 {
    with(collider, |e| {
        let l = crate::ffi_tiles::find(layer)?;
        let g = crate::ffi_collide::find(grid)?;
        bind(e, grid as usize)?;
        let l = lock(&l);
        let mut g = lock(&g);
        e.target = grid as usize;
        e.col.sync_grid(&l, &mut g, &body_options(options)).map_err(sync_error)?;
        Ok(BK_OK)
    })
}

/// As `bk_tile_collider_sync_grid`, with the rectangles as static bodies in `world`, given the options' friction and
/// restitution too.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_sync_world(
    collider: *mut BkTileCollider,
    layer: *const BkTileLayer,
    world: *mut BkPhysicsWorld,
    options: *const BkTileBodyOptions,
) -> i32 {
    with(collider, |e| {
        let l = crate::ffi_tiles::find(layer)?;
        let w = crate::ffi_world::find(world)?;
        bind(e, world as usize)?;
        let l = lock(&l);
        let mut w = lock(&w);
        e.target = world as usize;
        e.col.sync_world(&l, &mut w, &body_options(options)).map_err(sync_error)?;
        Ok(BK_OK)
    })
}

fn detach_check(e: &Entry, target: usize) -> Result<(), i32> {
    if e.target != 0 && e.target != target {
        return Err(invalid("the tile collider feeds another grid or world, not this one"));
    }
    Ok(())
}

/// Removes every shape the collider added to `grid`, so it can sync with another grid or a world.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_detach_grid(collider: *mut BkTileCollider, grid: *mut BkCollideGrid) -> i32 {
    with(collider, |e| {
        let g = crate::ffi_collide::find(grid)?;
        detach_check(e, grid as usize)?;
        e.col.detach_grid(&mut lock(&g)).map_err(sync_error)?;
        e.target = 0;
        Ok(BK_OK)
    })
}

/// Removes every body the collider added to `world`, so it can sync with another world or a grid.
#[no_mangle]
pub unsafe extern "C" fn bk_tile_collider_detach_world(
    collider: *mut BkTileCollider,
    world: *mut BkPhysicsWorld,
) -> i32 {
    with(collider, |e| {
        let w = crate::ffi_world::find(world)?;
        detach_check(e, world as usize)?;
        e.col.detach_world(&mut lock(&w)).map_err(sync_error)?;
        e.target = 0;
        Ok(BK_OK)
    })
}

/// How many tile collider handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_tile_collider_live_handles() -> usize {
    table(|t| t.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi_collide::{bk_collide_grid_free, bk_collide_grid_len, bk_collide_grid_new};
    use crate::ffi_tiles::{bk_tile_layer_fill_rect, bk_tile_layer_free, bk_tile_layer_new, bk_tile_layer_set};
    use crate::ffi_world::{bk_physics_world_free, bk_physics_world_len, bk_physics_world_new};
    use crate::BK_ERR_INVALID;
    use std::ptr::null_mut;

    unsafe extern "C" fn frame_two(id: u32, user: *mut c_void) -> i32 {
        *(user as *mut u32) += 1;
        i32::from(id == 3)
    }

    #[test]
    fn c_round_trip() {
        unsafe {
            let mut l = null_mut();
            assert_eq!(bk_tile_layer_new(8, 4, 8.0, 8.0, &mut l), BK_OK);
            assert_eq!(bk_tile_layer_fill_rect(l, 0, 3, 8, 1, 3), BK_OK);
            let mut c = null_mut();
            assert_eq!(bk_tile_collider_new(l, 7, std::ptr::null(), 0, 4, &mut c), BK_ERR_INVALID);
            assert_eq!(bk_tile_collider_new(l, BK_TILE_SOLID_FRAMES, std::ptr::null(), 1, 4, &mut c), BK_ERR_NULL);
            let frames = [2u32];
            assert_eq!(bk_tile_collider_new(l, BK_TILE_SOLID_FRAMES, frames.as_ptr(), 1, 4, &mut c), BK_OK);
            let mut rects = [BkAabb::default(); 4];
            let mut n = 0;
            assert_eq!(bk_tile_collider_rects(c, rects.as_mut_ptr(), 4, &mut n), BK_OK);
            assert_eq!(n, 2);
            assert_eq!((rects[1].min.x, rects[1].max.x, rects[1].max.y), (32.0, 64.0, 32.0));

            let mut g = null_mut();
            assert_eq!(bk_collide_grid_new(16.0, &mut g), BK_OK);
            assert_eq!(bk_tile_collider_sync_grid(c, l, g, std::ptr::null()), BK_OK);
            let mut len = 0;
            assert_eq!(bk_collide_grid_len(g, &mut len), BK_OK);
            assert_eq!(len, 2);
            let mut ids = [0u32; 4];
            assert_eq!(bk_tile_collider_ids(c, ids.as_mut_ptr(), 4, &mut n), BK_OK);
            assert_eq!(bk_tile_collider_owns(c, ids[0]), 1);
            assert_eq!(bk_tile_collider_owns(c, 999), 0);

            // Another grid while this one lives: refused.
            let mut g2 = null_mut();
            assert_eq!(bk_collide_grid_new(16.0, &mut g2), BK_OK);
            assert_eq!(bk_tile_collider_sync_grid(c, l, g2, std::ptr::null()), BK_ERR_INVALID);
            // A world: the wrong kind, refused too.
            let mut w = null_mut();
            assert_eq!(bk_physics_world_new(16.0, &mut w), BK_OK);
            assert_eq!(bk_tile_collider_sync_world(c, l, w, std::ptr::null()), BK_ERR_INVALID);

            // Edit, invalidate, resync.
            assert_eq!(bk_tile_layer_set(l, 0, 0, 3), BK_OK);
            assert_eq!(bk_tile_collider_invalidate(c, 0, 0, 1, 1), BK_OK);
            assert_eq!(bk_tile_collider_sync_grid(c, l, g, std::ptr::null()), BK_OK);
            assert_eq!(bk_collide_grid_len(g, &mut len), BK_OK);
            assert_eq!(len, 3);

            // Detach, then a world with a C predicate.
            assert_eq!(bk_tile_collider_detach_grid(c, g2), BK_ERR_INVALID);
            assert_eq!(bk_tile_collider_detach_grid(c, g), BK_OK);
            assert_eq!(bk_collide_grid_len(g, &mut len), BK_OK);
            assert_eq!(len, 0);
            let mut calls = 0u32;
            let user = &mut calls as *mut u32 as *mut c_void;
            assert_eq!(bk_tile_collider_set_solid_fn(c, None, user), BK_ERR_NULL);
            assert_eq!(bk_tile_collider_set_solid_fn(c, Some(frame_two), user), BK_OK);
            let mut o = BkTileBodyOptions::default();
            assert_eq!(bk_tile_body_options_default(&mut o), BK_OK);
            o.friction = -1.0;
            assert_eq!(bk_tile_collider_sync_world(c, l, w, &o), BK_ERR_INVALID);
            o.friction = 0.0;
            assert_eq!(bk_tile_collider_sync_world(c, l, w, &o), BK_OK);
            assert_eq!(calls, 1);
            assert_eq!(bk_physics_world_len(w, &mut len), BK_OK);
            assert_eq!(len, 3);

            // A freed target is forgotten: the next sync goes to a new one.
            assert_eq!(bk_physics_world_free(w), BK_OK);
            let mut w2 = null_mut();
            assert_eq!(bk_physics_world_new(16.0, &mut w2), BK_OK);
            assert_eq!(bk_tile_collider_sync_world(c, l, w2, &o), BK_OK);
            assert_eq!(bk_physics_world_len(w2, &mut len), BK_OK);
            assert_eq!(len, 3);

            let mut chunk = 0;
            assert_eq!(bk_tile_collider_chunk(c, &mut chunk), BK_OK);
            assert_eq!(chunk, 4);
            let mut changed = 9;
            assert_eq!(bk_tile_collider_invalidate_all(c), BK_OK);
            assert_eq!(bk_tile_collider_rebuild(c, l, &mut changed), BK_OK);
            assert_eq!(changed, 0);
            assert_eq!(bk_tile_collider_free(c), BK_OK);
            assert_eq!(bk_tile_collider_free(c), BK_ERR_HANDLE);
            for r in
                [bk_physics_world_free(w2), bk_collide_grid_free(g), bk_collide_grid_free(g2), bk_tile_layer_free(l)]
            {
                assert_eq!(r, BK_OK);
            }
        }
    }
}
