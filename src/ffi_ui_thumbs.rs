//! C interface to the UI's thumbnail grids (see `ui/views/thumbs.rs` for how they behave; the conventions are those
//! of `ffi_ui.rs`). A grid is a view: its source, selection, cursor and scrolling are the views' calls
//! (`bk_ui_set_view_source`, `bk_ui_selection`, ...); thumbnails are asked for by `BK_UI_EVENT_THUMBNAIL_WANTED`
//! events (the key in `data`) and given with `bk_ui_set_thumbnail`.

use crate::ffi_collide::{out, put};
use crate::ffi_ui::{c_rect, err, live, new_id, ok, read, with, BkUi, BkUiRect};
use crate::surface::Surface;
use crate::ui::{Ui, UiError, WidgetId, WidgetKind};
use crate::BK_OK;

fn grid_of(u: &Ui, id: u32) -> Result<WidgetId, i32> {
    let w = live(u, id)?;
    match u.kind(w) {
        Some(WidgetKind::Thumbnails) => Ok(w),
        _ => Err(err(UiError::WrongKind)),
    }
}

/// Adds a thumbnail grid (a view: give it rows with `bk_ui_set_view_source`; each item's first cell is its label
/// and its icon shows until its thumbnail comes) and gives its id. Multiple selection at first, boxes of 96 logical
/// pixels, a budget of 64 MiB.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_thumbnail_grid(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_thumbnail_grid(WidgetId(parent)), id))
}

/// Gives the item with key `key` its thumbnail: the grid keeps a copy of `picture` that fits its box at the physical
/// size (shrunk keeping its shape by an area average, never enlarged); `picture` stays the caller's. Any key may be
/// given. Queues nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_thumbnail(ui: *mut BkUi, grid: u32, key: u64, picture: *const Surface) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        let p = read(picture, "picture")?;
        ok(u.set_thumbnail(g, key, p))
    })
}

/// Drops the copy of one item's thumbnail; if it shows, it is asked for again at the next layout.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_forget_thumbnail(ui: *mut BkUi, grid: u32, key: u64) -> i32 {
    with(ui, |u| ok(u.forget_thumbnail(grid_of(u, grid)?, Some(key))))
}

/// Drops every copy a grid keeps (the pictures changed); the items that show are asked for again.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_forget_thumbnails(ui: *mut BkUi, grid: u32) -> i32 {
    with(ui, |u| ok(u.forget_thumbnail(grid_of(u, grid)?, None)))
}

/// Sets the side of a grid's thumbnail boxes in logical pixels (16 to 1024); copies made for the old size are
/// dropped at the next layout and asked for again.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_thumbnail_size(ui: *mut BkUi, grid: u32, size: f32) -> i32 {
    with(ui, |u| ok(u.set_thumbnail_size(grid_of(u, grid)?, size)))
}

/// The side of a grid's thumbnail boxes, in logical pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_thumbnail_size(ui: *const BkUi, grid: u32, size: *mut f32) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        *out(size, "the size")? = u.thumbnail_size(g).unwrap_or(0.0);
        Ok(BK_OK)
    })
}

/// Sets how many bytes a grid's copies may take (4 per pixel), dropping the least recently shown ones now if they
/// take more; copies that show are kept past it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_thumbnail_budget(ui: *mut BkUi, grid: u32, bytes: usize) -> i32 {
    with(ui, |u| ok(u.set_thumbnail_budget(grid_of(u, grid)?, bytes)))
}

/// How many bytes a grid's copies may take.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_thumbnail_budget(ui: *const BkUi, grid: u32, bytes: *mut usize) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        *out(bytes, "the budget")? = u.thumbnail_budget(g).unwrap_or(0);
        Ok(BK_OK)
    })
}

/// How many copies a grid keeps now, and how many bytes they take (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_thumbnail_usage(
    ui: *const BkUi,
    grid: u32,
    count: *mut usize,
    bytes: *mut usize,
) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        put(count, u.thumbnail_count(g).unwrap_or(0));
        put(bytes, u.thumbnail_bytes(g).unwrap_or(0));
        Ok(BK_OK)
    })
}

/// The owned image holding the copy of an item's thumbnail (read it with `bk_ui_image_read`): 1 with its id in
/// `*image`, or 0 (and 0 there) if the grid keeps none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_thumbnail_image(ui: *const BkUi, grid: u32, key: u64, image: *mut u32) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        let o = out(image, "the image id")?;
        let found = u.thumbnail_image(g, key);
        *o = found.map_or(0, |i| i.0);
        Ok(i32::from(found.is_some()))
    })
}

/// An item's thumbnail box in physical pixels, as of the last layout: 1 with it in `*rect`, or 0 if the item does
/// not show.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_thumbnail_rect(ui: *const BkUi, grid: u32, key: u64, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        let o = out(rect, "the rect")?;
        let found = u.thumbnail_rect(g, key);
        *o = found.map(c_rect).unwrap_or_default();
        Ok(i32::from(found.is_some()))
    })
}

/// How many items a grid shows across, as of the last layout.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_grid_columns(ui: *const BkUi, grid: u32, columns: *mut usize) -> i32 {
    with(ui, |u| {
        let g = grid_of(u, grid)?;
        *out(columns, "the columns")? = u.grid_columns(g).unwrap_or(1);
        Ok(BK_OK)
    })
}
