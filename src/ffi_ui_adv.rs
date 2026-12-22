//! C interface to the UI's panels, docking, views and text editing (see `ui/mod.rs` for how they behave; the
//! conventions are those of `ffi_ui.rs`).
//!
//! **Callbacks**: a view's rows come from a `BkUiRowSource` and the clipboard from a `BkUiClipboard`, structs of C
//! function pointers plus a `user` pointer handed back to each. They run while the Ui is locked, on the thread of
//! the call that needs them, so a callback cannot call into the same Ui: such a call is `BK_ERR_INVALID` ("inside a
//! row callback"). The Ui keeps the struct until it is replaced or the Ui is freed, then calls `release` (if set).

use crate::actions::Mods;
use crate::ffi_collide::{fail, invalid, list, out, put, run, yes};
use crate::ffi_tiles::text;
use crate::ffi_ui::{
    c_rect, c_size, callback, err, live, maybe, missing, new_id, ok, read, size, text_out, with, BkUi, BkUiRect,
    BkUiSize,
};
use crate::ui::{
    Clipboard, DockLayoutError, DockSide, DockTarget, FindBarPart, ImageId, Orientation, RowSource, SelectionMode, Ui,
    UiError, ViewRow, WidgetId, WidgetKind,
};
use crate::{BK_ERR_IO, BK_ERR_NULL, BK_OK};
use std::os::raw::{c_char, c_void};

/// A split lays its panes out side by side.
pub const BK_UI_HORIZONTAL: u32 = 0;
/// A split lays its panes out one under another.
pub const BK_UI_VERTICAL: u32 = 1;

/// `BkUiDockTarget.kind`: into a stack as a page.
pub const BK_UI_DOCK_TAB: u32 = 0;
/// `BkUiDockTarget.kind`: into a new stack beside a node.
pub const BK_UI_DOCK_SPLIT: u32 = 1;
/// `BkUiDockTarget.kind`: into a new floating window.
pub const BK_UI_DOCK_FLOAT: u32 = 2;

/// Sides, for `BK_UI_DOCK_SPLIT`.
pub const BK_UI_SIDE_LEFT: u32 = 0;
/// The right side.
pub const BK_UI_SIDE_RIGHT: u32 = 1;
/// The top side.
pub const BK_UI_SIDE_TOP: u32 = 2;
/// The bottom side.
pub const BK_UI_SIDE_BOTTOM: u32 = 3;

/// Selection modes: nothing is selected (the cursor still moves).
pub const BK_UI_SELECT_NONE: u32 = 0;
/// One row at most (the default).
pub const BK_UI_SELECT_SINGLE: u32 = 1;
/// Any rows (Ctrl+click, Shift+click, Space, Ctrl+A).
pub const BK_UI_SELECT_MULTI: u32 = 2;

/// Where `bk_ui_dock_move` puts a panel. `BK_UI_DOCK_TAB`: into stack `node` at page `index` (past the end
/// appends). `BK_UI_DOCK_SPLIT`: into a new stack on `side` (`BK_UI_SIDE_*`) of `node`, a stack, split, floating
/// window or the dock itself. `BK_UI_DOCK_FLOAT`: into a new floating window at `rect` (x, y, width, height in
/// logical pixels, relative to the dock's content box). Fields a kind does not use are ignored.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkUiDockTarget {
    /// `BK_UI_DOCK_*`.
    pub kind: u32,
    /// The stack or other dock node it goes into or beside.
    pub node: u32,
    /// `BK_UI_DOCK_TAB`: the page index.
    pub index: usize,
    /// `BK_UI_DOCK_SPLIT`: a `BK_UI_SIDE_*`.
    pub side: u32,
    /// `BK_UI_DOCK_FLOAT`: x, y, width and height.
    pub rect: [f32; 4],
}

/// A range of bytes, `start` to `end`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUiRange {
    /// The first byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
}

/// One row of a view while a `BkUiRowSource` fills it (only valid inside that call): set it with `bk_ui_row_*`.
#[allow(dead_code)]
pub struct BkUiRow {
    _private: [u8; 0],
}

/// Where a view's rows come from: the app's data, asked for only as far as it shows. `has_parent` is 0 for the
/// top level, else `parent` is a row's key. `count` and `row` are required; `key`, `parent`, `find` and `release`
/// may be null. The answers must not change until `bk_ui_view_invalidate`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkUiRowSource {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// How many rows the parent has.
    pub count: Option<unsafe extern "C" fn(user: *mut c_void, has_parent: i32, parent: u64) -> usize>,
    /// Fill row `index` of the parent with `bk_ui_row_*` calls (it comes empty, its key set to `index`).
    pub row:
        Option<unsafe extern "C" fn(user: *mut c_void, has_parent: i32, parent: u64, index: usize, row: *mut BkUiRow)>,
    /// The key of row `index` (null: fill the row and read its key).
    pub key: Option<unsafe extern "C" fn(user: *mut c_void, has_parent: i32, parent: u64, index: usize) -> u64>,
    /// The parent of the row with key `key`: 1 with `*parent` set, or 0 at the top level (null: always 0). Trees
    /// and tables with children must give it.
    pub parent: Option<unsafe extern "C" fn(user: *mut c_void, key: u64, parent: *mut u64) -> i32>,
    /// The index of the row with key `key` among the parent's rows: 1 with `*index` set, or 0 if there is none
    /// (null: look at index `key`, then at every row).
    pub find: Option<
        unsafe extern "C" fn(user: *mut c_void, has_parent: i32, parent: u64, key: u64, index: *mut usize) -> i32,
    >,
    /// Called once when the Ui lets go of the source (replaced, the view removed, or the Ui freed).
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

/// A clipboard for copy, cut and paste in text inputs and text areas. `get` puts the clipboard's text (UTF-8) in
/// `buf`: it writes at most `cap` bytes and the full length to `*len` and returns 1, or returns 0 if the clipboard
/// is empty (it is called again with a larger buffer if the text did not fit). `set` puts `len` bytes of UTF-8 on
/// the clipboard. Either may be null (nothing to paste; copies dropped).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkUiClipboard {
    /// Handed back to every callback.
    pub user: *mut c_void,
    /// Reads the clipboard's text (may be null).
    pub get: Option<unsafe extern "C" fn(user: *mut c_void, buf: *mut u8, cap: usize, len: *mut usize) -> i32>,
    /// Puts text on the clipboard (may be null).
    pub set: Option<unsafe extern "C" fn(user: *mut c_void, text: *const c_char, len: usize)>,
    /// Called once when the Ui lets go of the clipboard.
    pub release: Option<unsafe extern "C" fn(user: *mut c_void)>,
}

// ------------------------------------------------------------------ helpers

/// `id` if it is a live widget of one of these kinds.
fn kind_in(u: &Ui, id: u32, kinds: &[WidgetKind]) -> Result<WidgetId, i32> {
    let w = live(u, id)?;
    match u.kind(w) {
        Some(k) if kinds.contains(&k) => Ok(w),
        _ => Err(err(UiError::WrongKind)),
    }
}

const VIEWS: &[WidgetKind] = &[WidgetKind::List, WidgetKind::Tree, WidgetKind::Table, WidgetKind::Thumbnails];
const TEXTS: &[WidgetKind] = &[WidgetKind::TextInput, WidgetKind::TextArea];

fn pair_out<T>(a: *mut T, b: *mut T, v: (T, T)) {
    put(a, v.0);
    put(b, v.1);
}

/// A found value to `*o`: returns 1, or writes `zero` and returns 0 if there is none.
fn found<T>(o: *mut T, what: &str, v: Option<T>, zero: T) -> Result<i32, i32> {
    let o = out(o, what)?;
    let r = yes(v.is_some());
    *o = v.unwrap_or(zero);
    Ok(r)
}

fn no_column(table: u32, column: usize) -> i32 {
    invalid(format!("table {table} has no column {column}"))
}

fn par(p: Option<u64>) -> (i32, u64) {
    match p {
        Some(k) => (1, k),
        None => (0, 0),
    }
}

/// A C row source as a [`RowSource`].
struct CRows(BkUiRowSource);

// SAFETY: the caller of `bk_ui_set_view_source` promises the callbacks and `user` may be used from any thread
// that calls into the Ui (one at a time: the Ui is locked around every call).
unsafe impl Send for CRows {}

impl CRows {
    fn fill(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let (h, p) = par(parent);
        let f = self.0.row.expect("checked when set");
        let r = row as *mut ViewRow as *mut BkUiRow;
        // SAFETY: the callback was given by the caller for this purpose; `r` lives for the call.
        callback("row", || unsafe { f(self.0.user, h, p, index, r) });
    }
}

impl RowSource for CRows {
    fn count(&mut self, parent: Option<u64>) -> usize {
        let (h, p) = par(parent);
        let f = self.0.count.expect("checked when set");
        // SAFETY: as in `fill`.
        callback("row", || unsafe { f(self.0.user, h, p) })
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        self.fill(parent, index, row);
    }

    fn key(&mut self, parent: Option<u64>, index: usize) -> u64 {
        match self.0.key {
            Some(f) => {
                let (h, p) = par(parent);
                // SAFETY: as in `fill`.
                callback("row", || unsafe { f(self.0.user, h, p, index) })
            }
            None => {
                let mut row = ViewRow { key: index as u64, ..ViewRow::default() };
                self.fill(parent, index, &mut row);
                row.key
            }
        }
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        let f = self.0.parent?;
        let mut out = 0u64;
        // SAFETY: as in `fill`; `out` lives for the call.
        let r = callback("row", || unsafe { f(self.0.user, key, &mut out) });
        (r != 0).then_some(out)
    }

    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        match self.0.find {
            Some(f) => {
                let (h, p) = par(parent);
                let mut out = 0usize;
                // SAFETY: as in `fill`; `out` lives for the call.
                let r = callback("row", || unsafe { f(self.0.user, h, p, key, &mut out) });
                (r != 0).then_some(out)
            }
            None => {
                let n = self.count(parent);
                if key < n as u64 && self.key(parent, key as usize) == key {
                    return Some(key as usize);
                }
                (0..n).find(|&i| self.key(parent, i) == key)
            }
        }
    }
}

impl Drop for CRows {
    fn drop(&mut self) {
        if let Some(f) = self.0.release {
            // SAFETY: as in `fill`; called once.
            callback("row", || unsafe { f(self.0.user) });
        }
    }
}

/// A C clipboard as a [`Clipboard`].
struct CBoard(BkUiClipboard);

// SAFETY: as for `CRows`.
unsafe impl Send for CBoard {}

impl Clipboard for CBoard {
    fn get(&mut self) -> Option<String> {
        let f = self.0.get?;
        let mut buf = vec![0u8; 256];
        for _ in 0..8 {
            let mut len = 0usize;
            // SAFETY: as in `CRows::fill`; `buf` has `buf.len()` writable bytes and `len` lives for the call.
            let r = callback("clipboard", || unsafe { f(self.0.user, buf.as_mut_ptr(), buf.len(), &mut len) });
            if r == 0 {
                return None;
            }
            if len <= buf.len() {
                return Some(String::from_utf8_lossy(&buf[..len]).into_owned());
            }
            buf.resize(len, 0);
        }
        None
    }

    fn set(&mut self, text: &str) {
        if let Some(f) = self.0.set {
            // SAFETY: as in `CRows::fill`; `text` lives for the call.
            callback("clipboard", || unsafe { f(self.0.user, text.as_ptr() as *const c_char, text.len()) });
        }
    }
}

impl Drop for CBoard {
    fn drop(&mut self) {
        if let Some(f) = self.0.release {
            // SAFETY: as in `CRows::fill`; called once.
            callback("clipboard", || unsafe { f(self.0.user) });
        }
    }
}

/// The clipboard a Ui gets back with a null `BkUiClipboard`: a string kept in the Ui.
#[derive(Default)]
struct Local(Option<String>);

impl Clipboard for Local {
    fn get(&mut self) -> Option<String> {
        self.0.clone()
    }
    fn set(&mut self, text: &str) {
        self.0 = Some(text.to_string());
    }
}

fn row_arg<'a>(row: *mut BkUiRow) -> Result<&'a mut ViewRow, i32> {
    // SAFETY: a non-null row is one handed to a row callback, live for that call.
    unsafe { (row as *mut ViewRow).as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, "the row is null"))
}

fn orientation(o: u32) -> Result<Orientation, i32> {
    match o {
        BK_UI_HORIZONTAL => Ok(Orientation::Horizontal),
        BK_UI_VERTICAL => Ok(Orientation::Vertical),
        _ => Err(invalid(format!("{o} is not BK_UI_HORIZONTAL or BK_UI_VERTICAL"))),
    }
}

fn side(s: u32) -> Result<DockSide, i32> {
    Ok(match s {
        BK_UI_SIDE_LEFT => DockSide::Left,
        BK_UI_SIDE_RIGHT => DockSide::Right,
        BK_UI_SIDE_TOP => DockSide::Top,
        BK_UI_SIDE_BOTTOM => DockSide::Bottom,
        _ => return Err(invalid(format!("{s} is not a BK_UI_SIDE_* value"))),
    })
}

fn dock_target(t: &BkUiDockTarget) -> Result<DockTarget, i32> {
    Ok(match t.kind {
        BK_UI_DOCK_TAB => DockTarget::Tab { stack: WidgetId(t.node), index: t.index },
        BK_UI_DOCK_SPLIT => DockTarget::Split { node: WidgetId(t.node), side: side(t.side)? },
        BK_UI_DOCK_FLOAT => DockTarget::Float { rect: (t.rect[0], t.rect[1], t.rect[2], t.rect[3]) },
        k => return Err(invalid(format!("{k} is not a BK_UI_DOCK_* kind"))),
    })
}

/// The code for a dock layout error, with its message set; a parse error's line goes to `*line` (may be null).
fn dock_error(e: DockLayoutError, line: *mut u32) -> i32 {
    match e {
        DockLayoutError::Parse { line: n, .. } => {
            put(line, u32::try_from(n).unwrap_or(u32::MAX));
            invalid(e.to_string())
        }
        DockLayoutError::Io(_) => fail(BK_ERR_IO, e.to_string()),
        DockLayoutError::Widget(w) => err(w),
    }
}

fn mode(m: u32) -> Result<SelectionMode, i32> {
    Ok(match m {
        BK_UI_SELECT_NONE => SelectionMode::None,
        BK_UI_SELECT_SINGLE => SelectionMode::Single,
        BK_UI_SELECT_MULTI => SelectionMode::Multi,
        _ => return Err(invalid(format!("{m} is not a BK_UI_SELECT_* mode"))),
    })
}

// ------------------------------------------------------------------ splits

/// Adds a split (`BK_UI_HORIZONTAL`: panes side by side; `BK_UI_VERTICAL`: one under another) with a draggable bar
/// between each pair of panes (its children).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_split(ui: *mut BkUi, parent: u32, orientation_: u32, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = orientation(orientation_)?;
        new_id(u.add_split(WidgetId(parent), o), id)
    })
}

/// A split's orientation (`BK_UI_HORIZONTAL` or `BK_UI_VERTICAL`) to `*orientation`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_split_orientation(ui: *const BkUi, id: u32, orientation_: *mut u32) -> i32 {
    with(ui, |u| {
        let o = u.split_orientation(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(orientation_, "the orientation")? = match o {
            Orientation::Horizontal => BK_UI_HORIZONTAL,
            Orientation::Vertical => BK_UI_VERTICAL,
        };
        Ok(BK_OK)
    })
}

/// Sets a split pane's weight (more than 0, finite): panes share the split's length by weight (the user's drags
/// change the weights).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_pane_weight(ui: *mut BkUi, pane: u32, weight: f32) -> i32 {
    with(ui, |u| ok(u.set_pane_weight(WidgetId(pane), weight)))
}

/// A split pane's weight to `*weight`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_pane_weight(ui: *const BkUi, pane: u32, weight: *mut f32) -> i32 {
    with(ui, |u| {
        let w = u.pane_weight(WidgetId(pane)).ok_or_else(|| missing(u, pane))?;
        *out(weight, "the weight")? = w;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ tabs

/// Adds tabs: one page (child) shows at a time under a strip of headers; click a header to pick its page, drag it
/// to reorder.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_tabs(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_tabs(WidgetId(parent)), id))
}

/// Sets the header title of a page of tabs (`len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_tab_title(ui: *mut BkUi, page: u32, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "title")?;
        ok(u.set_tab_title(WidgetId(page), t))
    })
}

/// Makes a page of tabs closable (`on` 1) or not (0.34): its header shows a close mark, and a click on it (or a
/// middle click on the header) queues `BK_UI_EVENT_CLOSE_REQUESTED` on the page (the page stays until you remove
/// it).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_tab_closable(ui: *mut BkUi, page: u32, on: i32) -> i32 {
    with(ui, |u| ok(u.set_tab_closable(WidgetId(page), on != 0)))
}

/// 1 if a page of tabs is closable, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_tab_closable(ui: *const BkUi, page: u32) -> i32 {
    with(ui, |u| Ok(i32::from(u.tab_closable(WidgetId(page)))))
}

/// The header title of a page of tabs, as `bk_ui_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_tab_title(ui: *const BkUi, page: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let t = u.tab_title(WidgetId(page)).ok_or_else(|| missing(u, page))?;
        text_out(t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Shows a page of its tabs (no event).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_select_tab(ui: *mut BkUi, page: u32) -> i32 {
    with(ui, |u| ok(u.select_tab(WidgetId(page))))
}

/// The page tabs show to `*page`: returns 1, or 0 (and writes 0) if they have no pages.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_selected_tab(ui: *const BkUi, tabs: u32, page: *mut u32) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, tabs, &[WidgetKind::Tabs])?;
        found(page, "the page", u.selected_tab(w).map(|p| p.0), 0)
    })
}

/// Where a page's header is (physical pixels, as of the last layout): returns 1, or 0 if it is not shown.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_tab_rect(ui: *const BkUi, page: u32, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let p = live(u, page)?;
        found(rect, "the rect", u.tab_rect(p).map(c_rect), BkUiRect::default())
    })
}

// ------------------------------------------------------------------ scrolling

/// Adds a scroll box: its content (children, laid out as a column) scrolls inside it, with scrollbars.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_scroll(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_scroll(WidgetId(parent)), id))
}

/// Which axes a scroll box scrolls along (both by default); content is as wide (or tall) as the box along the
/// others.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_scroll_axes(ui: *mut BkUi, id: u32, x: i32, y: i32) -> i32 {
    with(ui, |u| ok(u.set_scroll_axes(WidgetId(id), x != 0, y != 0)))
}

/// Which axes a scroll box scrolls along (1 or 0 each; either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scroll_axes(ui: *const BkUi, id: u32, x: *mut i32, y: *mut i32) -> i32 {
    with(ui, |u| {
        let (a, b) = u.scroll_axes(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        pair_out(x, y, (yes(a), yes(b)));
        Ok(BK_OK)
    })
}

/// Scrolls a scroll box, view or text area to (`x`, `y`) logical pixels (kept within its content at layout).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_scroll_offset(ui: *mut BkUi, id: u32, x: f32, y: f32) -> i32 {
    with(ui, |u| ok(u.set_scroll_offset(WidgetId(id), (x, y))))
}

/// How far a scroll box, view or text area is scrolled, in logical pixels (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scroll_offset(ui: *const BkUi, id: u32, x: *mut f32, y: *mut f32) -> i32 {
    with(ui, |u| {
        let o = u.scroll_offset(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        pair_out(x, y, o);
        Ok(BK_OK)
    })
}

/// The size of what a scroll box, view or text area scrolls over, in logical pixels, as of the last layout.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scroll_content_size(ui: *const BkUi, id: u32, w: *mut f32, h: *mut f32) -> i32 {
    with(ui, |u| {
        let s = u.scroll_content_size(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        pair_out(w, h, s);
        Ok(BK_OK)
    })
}

/// Scrolls every scroll box around a widget just enough to show it (as of the last layout).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scroll_into_view(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| ok(u.scroll_into_view(WidgetId(id))))
}

/// A mouse wheel turned by (`dx`, `dy`) lines (40 logical pixels each; positive: right / up, as window events report
/// it) with the pointer at physical (`x`, `y`): the innermost scroller there that can move that way takes it. 1 if
/// the UI consumed it (the pointer is over a widget that takes the pointer, other than a viewport), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_pointer_wheel(ui: *mut BkUi, dx: f32, dy: f32, x: i32, y: i32) -> i32 {
    with(ui, |u| Ok(yes(u.pointer_wheel(dx, dy, x, y))))
}

// ------------------------------------------------------------------ docking

/// Adds a dock: panels in a tree of splits and stacks of tabs, plus floating windows, that the user rearranges by
/// dragging tabs.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_dock(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_dock(WidgetId(parent)), id))
}

/// Adds a panel named `name` (1 to 64 of `A-Z a-z 0-9 _ - .`, unique in the dock) with tab title `title` to a
/// dock's first stack. Put the panel's content in it like in a column.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_dock_panel(
    ui: *mut BkUi,
    dock: u32,
    name: *const c_char,
    name_len: usize,
    title: *const c_char,
    title_len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let n = text(name, name_len, "name")?;
        let t = text(title, title_len, "title")?;
        new_id(u.add_dock_panel(WidgetId(dock), n, t), id)
    })
}

/// Moves a dock's panel to `*target` (no event).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_move(ui: *mut BkUi, panel: u32, target: *const BkUiDockTarget) -> i32 {
    with(ui, |u| {
        let t = dock_target(read(target, "target")?)?;
        ok(u.dock_move(WidgetId(panel), t))
    })
}

/// A dock's panel named `name` to `*panel`: returns 1, or 0 (and writes 0) if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_panel(
    ui: *const BkUi,
    dock: u32,
    name: *const c_char,
    len: usize,
    panel: *mut u32,
) -> i32 {
    with(ui, |u| {
        let d = kind_in(u, dock, &[WidgetKind::Dock])?;
        let n = text(name, len, "name")?;
        found(panel, "the panel", u.dock_panel(d, n).map(|p| p.0), 0)
    })
}

/// A dock panel's name, as `bk_ui_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_panel_name(
    ui: *const BkUi,
    panel: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let t = u.dock_panel_name(WidgetId(panel)).ok_or_else(|| missing(u, panel))?;
        text_out(t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// A dock's panels, in the order they were added.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_panels(
    ui: *const BkUi,
    dock: u32,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui, |u| {
        let d = kind_in(u, dock, &[WidgetKind::Dock])?;
        let ids: Vec<u32> = u.dock_panels(d).iter().map(|p| p.0).collect();
        list(&ids, arr, cap, count)
    })
}

/// The root of a dock's main tree (a split or a stack) to `*root`: returns 1, or 0 (and writes 0) if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_root(ui: *const BkUi, dock: u32, root: *mut u32) -> i32 {
    with(ui, |u| {
        let d = kind_in(u, dock, &[WidgetKind::Dock])?;
        found(root, "the root", u.dock_root(d).map(|r| r.0), 0)
    })
}

/// A dock's floating windows, bottom to top.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_floats(
    ui: *const BkUi,
    dock: u32,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui, |u| {
        let d = kind_in(u, dock, &[WidgetKind::Dock])?;
        let ids: Vec<u32> = u.dock_floats(d).iter().map(|p| p.0).collect();
        list(&ids, arr, cap, count)
    })
}

/// The dock that manages a widget (a panel, stack, split or floating window) to `*dock`: returns 1, or 0 (and
/// writes 0) if none does.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_of(ui: *const BkUi, id: u32, dock: *mut u32) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        found(dock, "the dock", u.dock_of(w).map(|d| d.0), 0)
    })
}

/// Puts a floating window on top of its dock's others.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_raise_float(ui: *mut BkUi, float_: u32) -> i32 {
    with(ui, |u| ok(u.raise_float(WidgetId(float_))))
}

/// Moves and sizes a floating window: (`x`, `y`), `w` x `h` logical pixels, relative to its dock's content box.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_float_rect(ui: *mut BkUi, float_: u32, x: f32, y: f32, w: f32, h: f32) -> i32 {
    with(ui, |u| ok(u.set_float_rect(WidgetId(float_), (x, y, w, h))))
}

/// A floating window's rectangle, as set (any pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_float_rect(
    ui: *const BkUi,
    float_: u32,
    x: *mut f32,
    y: *mut f32,
    w: *mut f32,
    h: *mut f32,
) -> i32 {
    with(ui, |u| {
        let r = u.float_rect(WidgetId(float_)).ok_or_else(|| missing(u, float_))?;
        pair_out(x, y, (r.0, r.1));
        pair_out(w, h, (r.2, r.3));
        Ok(BK_OK)
    })
}

/// A dock's arrangement as layout text (`brightkiln dock 1`; UTF-8, not terminated), as `bk_ui_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dock_layout_text(
    ui: *const BkUi,
    dock: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let t = u.dock_layout_text(WidgetId(dock)).map_err(err)?;
        text_out(&t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Rearranges a dock from layout text (`len` bytes of UTF-8). Wrong text is `BK_ERR_INVALID` with its line (from 1)
/// to `*line` (may be null); nothing changes then.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_dock_layout_text(
    ui: *mut BkUi,
    dock: u32,
    s: *const c_char,
    len: usize,
    line: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "layout text")?;
        u.set_dock_layout_text(WidgetId(dock), t).map_err(|e| dock_error(e, line))?;
        Ok(BK_OK)
    })
}

/// Writes a dock's layout text to the file at `path` (`len` bytes of UTF-8); `BK_ERR_IO` if it cannot be written.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_save_dock_layout(ui: *const BkUi, dock: u32, path: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        u.save_dock_layout(WidgetId(dock), &p).map_err(|e| dock_error(e, std::ptr::null_mut()))?;
        Ok(BK_OK)
    })
}

/// Rearranges a dock from the layout text file at `path`: `BK_ERR_IO` if it cannot be read, else as
/// `bk_ui_set_dock_layout_text`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_load_dock_layout(
    ui: *mut BkUi,
    dock: u32,
    path: *const c_char,
    len: usize,
    line: *mut u32,
) -> i32 {
    with(ui, |u| {
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        u.load_dock_layout(WidgetId(dock), &p).map_err(|e| dock_error(e, line))?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ views

/// Adds a list: rows from a row source (`bk_ui_set_view_source`), only the visible ones made.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_list(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_list(WidgetId(parent)), id))
}

/// Adds a tree: a list whose rows can have children, shown when expanded.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_tree(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_tree(WidgetId(parent)), id))
}

/// Adds a table: a tree with columns (`bk_ui_add_table_column`) under a header.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_table(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_table(WidgetId(parent)), id))
}

/// Gives a view its rows (null: none). The Ui keeps a copy of `*source`; the one it had is released.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_view_source(ui: *mut BkUi, id: u32, source: *const BkUiRowSource) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        match maybe(source) {
            None => {
                u.take_view_source(w).map_err(err)?;
            }
            Some(s) => {
                if s.count.is_none() || s.row.is_none() {
                    return Err(fail(BK_ERR_NULL, "a row source needs its count and row callbacks"));
                }
                u.set_view_source(w, Box::new(CRows(s))).map_err(err)?;
            }
        }
        Ok(BK_OK)
    })
}

/// Sets a row's key (unique in the view, stable while the data does not change).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_key(row: *mut BkUiRow, key: u64) -> i32 {
    run(|| {
        row_arg(row)?.key = key;
        Ok(BK_OK)
    })
}

/// Adds a row's next cell (`len` bytes of UTF-8; a list or tree shows the first).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_add_cell(row: *mut BkUiRow, s: *const c_char, len: usize) -> i32 {
    run(|| {
        let r = row_arg(row)?;
        r.cell(text(s, len, "cell")?);
        Ok(BK_OK)
    })
}

/// Sets a row's icon (a registered image id, drawn before the first cell), or none with 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_icon(row: *mut BkUiRow, image: u32) -> i32 {
    run(|| {
        row_arg(row)?.icon = (image != 0).then_some(ImageId(image));
        Ok(BK_OK)
    })
}

/// Gives a row a check box, checked if `*checked` is not 0, or none with null.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_check(row: *mut BkUiRow, checked: *const i32) -> i32 {
    run(|| {
        row_arg(row)?.check = maybe(checked).map(|c| c != 0);
        Ok(BK_OK)
    })
}

/// Says whether a row has children it can be expanded to show (trees and tables).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_has_children(row: *mut BkUiRow, has: i32) -> i32 {
    run(|| {
        row_arg(row)?.has_children = has != 0;
        Ok(BK_OK)
    })
}

/// Says whether the user may drag a row to another place among its siblings (`BK_UI_EVENT_ROW_MOVED`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_movable(row: *mut BkUiRow, movable: i32) -> i32 {
    run(|| {
        row_arg(row)?.movable = movable != 0;
        Ok(BK_OK)
    })
}

/// Says whether other rows may be dropped into this one (a folder or a group), in a tree whose rows move anywhere
/// (`bk_ui_set_rows_move_anywhere`; 0.34).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_holds_rows(row: *mut BkUiRow, holds: i32) -> i32 {
    run(|| {
        row_arg(row)?.holds_rows = holds != 0;
        Ok(BK_OK)
    })
}

/// Says whether a row's text is drawn dimmed, as a disabled row's (0.34); it still selects and clicks.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_row_set_dim(row: *mut BkUiRow, dim: i32) -> i32 {
    run(|| {
        row_arg(row)?.dim = dim != 0;
        Ok(BK_OK)
    })
}

/// Lets a tree's (or table's) movable rows be dragged anywhere (`on` 1): between any two rows or into a row that
/// holds rows, never into themselves; a move under another parent queues `BK_UI_EVENT_ROW_MOVED_TO` (0.34).
/// `BK_ERR_WRONG_KIND` for other widgets.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_rows_move_anywhere(ui: *mut BkUi, id: u32, on: i32) -> i32 {
    with(ui, |u| ok(u.set_rows_move_anywhere(WidgetId(id), on != 0)))
}

/// Lets a view's rows (a grid's items) be dragged out of it (`on` 1): a press on one that becomes a drag queues
/// `BK_UI_EVENT_DRAG_OUT`, the selection being what is dragged (0.36). Movable rows move instead, and a drag from
/// empty space, or from a row past its text, is still a rubber band. `BK_ERR_INVALID` for other widgets.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_rows_drag_out(ui: *mut BkUi, id: u32, on: i32) -> i32 {
    with(ui, |u| ok(u.set_rows_drag_out(WidgetId(id), on != 0)))
}

/// Tells a view its data changed: it asks its source again at the next layout.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_invalidate(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| ok(u.view_invalidate(WidgetId(id))))
}

/// How many rows a view shows (expanded children included) to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_row_count(ui: *mut BkUi, id: u32, count: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.view_row_count(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(count, "the count")? = n;
        Ok(BK_OK)
    })
}

/// The key of the view's shown row `index` to `*key`: returns 1, or 0 (and writes 0) if there is no such row.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_row_at(ui: *mut BkUi, id: u32, index: usize, key: *mut u64) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        found(key, "the key", u.view_row_at(w, index), 0)
    })
}

/// Where the row with this key shows (its index among shown rows) to `*index`: returns 1, or 0 (and writes 0) if
/// it does not show.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_row_index(ui: *mut BkUi, id: u32, key: u64, index: *mut usize) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        found(index, "the index", u.view_row_index(w, key), 0)
    })
}

/// The key of the row at physical pixel (`x`, `y`), as of the last layout: returns 1, or 0 (and writes 0) if no row
/// is there.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_row_at_point(ui: *const BkUi, id: u32, x: i32, y: i32, key: *mut u64) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        found(key, "the key", u.view_row_at_point(w, x, y), 0)
    })
}

/// Sets how a view's rows are selected (`BK_UI_SELECT_*`); a narrower mode trims the selection.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_selection_mode(ui: *mut BkUi, id: u32, mode_: u32) -> i32 {
    with(ui, |u| ok(u.set_selection_mode(WidgetId(id), mode(mode_)?)))
}

/// A view's selection mode (`BK_UI_SELECT_*`) to `*mode`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_selection_mode(ui: *const BkUi, id: u32, mode_: *mut u32) -> i32 {
    with(ui, |u| {
        let m = u.selection_mode(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(mode_, "the mode")? = match m {
            SelectionMode::None => BK_UI_SELECT_NONE,
            SelectionMode::Single => BK_UI_SELECT_SINGLE,
            SelectionMode::Multi => BK_UI_SELECT_MULTI,
        };
        Ok(BK_OK)
    })
}

/// The keys of a view's selected rows, smallest first.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_selection(
    ui: *const BkUi,
    id: u32,
    arr: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui, |u| {
        let keys = u.selection(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        list(&keys, arr, cap, count)
    })
}

/// 1 if the row with this key is selected, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_selected(ui: *const BkUi, id: u32, key: u64) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        Ok(yes(u.is_selected(w, key)))
    })
}

/// Selects exactly the rows with these `count` keys (no event); more than one only in `BK_UI_SELECT_MULTI`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_selection(ui: *mut BkUi, id: u32, keys: *const u64, count: usize) -> i32 {
    with(ui, |u| {
        let k: &[u64] = if count == 0 {
            &[]
        } else if keys.is_null() {
            return Err(fail(BK_ERR_NULL, "the key array is null"));
        } else {
            // SAFETY: the caller promises `count` readable keys at a non-null `keys`.
            std::slice::from_raw_parts(keys, count)
        };
        ok(u.set_selection(WidgetId(id), k))
    })
}

/// The key of a view's cursor row (where the keys act) to `*key`: returns 1, or 0 (and writes 0) if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_view_cursor(ui: *mut BkUi, id: u32, key: *mut u64) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        found(key, "the key", u.view_cursor(w), 0)
    })
}

/// Moves a view's cursor to the row with this key (it must show), without selecting it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_view_cursor(ui: *mut BkUi, id: u32, key: u64) -> i32 {
    with(ui, |u| ok(u.set_view_cursor(WidgetId(id), key)))
}

/// Scrolls a view to show the row with this key: 1 if it shows (expanded), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scroll_to_row(ui: *mut BkUi, id: u32, key: u64) -> i32 {
    with(ui, |u| u.scroll_to_row(WidgetId(id), key).map(yes).map_err(err))
}

/// Expands (`expanded` not 0) or collapses a tree's or table's row (no event).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_expanded(ui: *mut BkUi, id: u32, key: u64, expanded: i32) -> i32 {
    with(ui, |u| ok(u.set_expanded(WidgetId(id), key, expanded != 0)))
}

/// 1 if the row with this key is expanded, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_expanded(ui: *const BkUi, id: u32, key: u64) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, VIEWS)?;
        Ok(yes(u.is_expanded(w, key)))
    })
}

/// Adds a column to a table with header `title` and width rule `width`; its index to `*column`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_table_column(
    ui: *mut BkUi,
    table: u32,
    title: *const c_char,
    len: usize,
    width: BkUiSize,
    column: *mut usize,
) -> i32 {
    with(ui, |u| {
        let t = text(title, len, "title")?;
        let o = out(column, "the column")?;
        *o = u.add_table_column(WidgetId(table), t, size(width)?).map_err(err)?;
        Ok(BK_OK)
    })
}

/// Removes a table's column (later ones move down by one).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_remove_table_column(ui: *mut BkUi, table: u32, column: usize) -> i32 {
    with(ui, |u| ok(u.remove_table_column(WidgetId(table), column)))
}

/// How many columns a table has to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_table_column_count(ui: *const BkUi, table: u32, count: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.table_column_count(WidgetId(table)).ok_or_else(|| missing(u, table))?;
        *out(count, "the count")? = n;
        Ok(BK_OK)
    })
}

/// Sets a table column's width rule.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_column_width(ui: *mut BkUi, table: u32, column: usize, width: BkUiSize) -> i32 {
    with(ui, |u| ok(u.set_column_width(WidgetId(table), column, size(width)?)))
}

/// A table column's width rule to `*width`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_column_size(ui: *const BkUi, table: u32, column: usize, width: *mut BkUiSize) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, table, &[WidgetKind::Table])?;
        let s = u.column_size(w, column).ok_or_else(|| no_column(table, column))?;
        *out(width, "the width")? = c_size(s);
        Ok(BK_OK)
    })
}

/// A table column's width in logical pixels as of the last layout to `*width`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_column_width(ui: *const BkUi, table: u32, column: usize, width: *mut f32) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, table, &[WidgetKind::Table])?;
        let v = u.column_width(w, column).ok_or_else(|| no_column(table, column))?;
        *out(width, "the width")? = v;
        Ok(BK_OK)
    })
}

/// Sets a table column's header title (`len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_column_title(
    ui: *mut BkUi,
    table: u32,
    column: usize,
    s: *const c_char,
    len: usize,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "title")?;
        ok(u.set_column_title(WidgetId(table), column, t))
    })
}

/// A table column's header title, as `bk_ui_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_column_title(
    ui: *const BkUi,
    table: u32,
    column: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let w = kind_in(u, table, &[WidgetKind::Table])?;
        let t = u.column_title(w, column).ok_or_else(|| no_column(table, column))?;
        text_out(t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Shows the sort arrow on column `*column` (ascending if `ascending` is not 0), or on none with null.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_sort_indicator(
    ui: *mut BkUi,
    table: u32,
    column: *const usize,
    ascending: i32,
) -> i32 {
    with(ui, |u| ok(u.set_sort_indicator(WidgetId(table), maybe(column).map(|c| (c, ascending != 0)))))
}

/// The column with the sort arrow to `*column` and its direction to `*ascending` (1 or 0; may be null): returns 1,
/// or 0 (writing 0s) if none has it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_sort_indicator(
    ui: *const BkUi,
    table: u32,
    column: *mut usize,
    ascending: *mut i32,
) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, table, &[WidgetKind::Table])?;
        let s = u.sort_indicator(w);
        put(ascending, s.map_or(0, |s| yes(s.1)));
        found(column, "the column", s.map(|s| s.0), 0)
    })
}

/// The modifier keys held (`BK_UI_MOD_*` bits), for clicks; `bk_ui_key` keeps them up to date too.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_modifiers(ui: *mut BkUi, mods: u32) -> i32 {
    with(ui, |u| {
        let m = u8::try_from(mods)
            .ok()
            .and_then(Mods::from_bits)
            .ok_or_else(|| invalid(format!("{mods:#x} is not a set of BK_UI_MOD_* bits")))?;
        u.set_modifiers(m);
        Ok(BK_OK)
    })
}

/// Advances the UI's clock by `dt` seconds (0 or more): call it on the fixed step. It times double clicks and
/// text undo groups, and scrolls a text drag-selection; without it no press counts as a double click.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_step(ui: *mut BkUi, dt: f32) -> i32 {
    with(ui, |u| ok(u.step(dt)))
}

/// Seconds stepped so far to `*time`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_time(ui: *const BkUi, time: *mut f64) -> i32 {
    with(ui, |u| {
        *out(time, "the time")? = u.time();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ text editing

/// Adds a text area: multi-line text editing with selection, undo, the clipboard and scrolling.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_text_area(
    ui: *mut BkUi,
    parent: u32,
    s: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        new_id(u.add_text_area(WidgetId(parent), t), id)
    })
}

/// A text input's or text area's selection as byte offsets: where it started to `*anchor` and the caret to
/// `*caret` (equal when nothing is selected; either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_selection(ui: *const BkUi, id: u32, anchor: *mut usize, caret: *mut usize) -> i32 {
    with(ui, |u| {
        let s = u.text_selection(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        pair_out(anchor, caret, s);
        Ok(BK_OK)
    })
}

/// Selects from byte `anchor` to `caret` (equal: just places the caret); `BK_ERR_INVALID` for an offset past the
/// end or inside a character.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_text_selection(ui: *mut BkUi, id: u32, anchor: usize, caret: usize) -> i32 {
    with(ui, |u| ok(u.set_text_selection(WidgetId(id), anchor, caret)))
}

/// The selected text, as `bk_ui_text` gives text (empty when nothing is selected).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_selected_text(
    ui: *const BkUi,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let t = u.selected_text(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        text_out(&t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// The text's length in bytes (a line break is 1) to `*bytes` (0.36: bytes; before, characters).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_len(ui: *const BkUi, id: u32, bytes: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.text_len(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(bytes, "the length")? = n;
        Ok(BK_OK)
    })
}

/// How many characters (Unicode scalar values) the text has to `*chars`: what `bk_ui_set_max_chars` limits.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_chars(ui: *const BkUi, id: u32, chars: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.text_chars(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(chars, "the count")? = n;
        Ok(BK_OK)
    })
}

/// How many characters come before byte `byte` of the text, to `*chars`: a byte offset as a character offset
/// (Python's `str` index). `BK_ERR_INVALID` for a byte past the end or inside a character.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_bytes_to_chars(ui: *const BkUi, id: u32, byte: usize, chars: *mut usize) -> i32 {
    with(ui, |u| {
        u.text_len(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        let c = u
            .text_bytes_to_chars(WidgetId(id), byte)
            .ok_or_else(|| invalid(format!("byte {byte} is past the text's end or inside a character")))?;
        *out(chars, "the offset")? = c;
        Ok(BK_OK)
    })
}

/// The byte offset of character `chars` of the text, to `*byte` (`bk_ui_text_bytes_to_chars` the other way).
/// `BK_ERR_INVALID` past the end.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_chars_to_bytes(ui: *const BkUi, id: u32, chars: usize, byte: *mut usize) -> i32 {
    with(ui, |u| {
        u.text_len(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        let b = u
            .text_chars_to_bytes(WidgetId(id), chars)
            .ok_or_else(|| invalid(format!("character {chars} is past the text's end")))?;
        *out(byte, "the offset")? = b;
        Ok(BK_OK)
    })
}

/// How many lines the text has (line breaks plus 1) to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text_line_count(ui: *const BkUi, id: u32, count: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.text_line_count(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(count, "the count")? = n;
        Ok(BK_OK)
    })
}

/// Replaces bytes `start` to `end` (on character boundaries) with `len` bytes of UTF-8 (undoable on its own, no
/// event).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_replace_range(
    ui: *mut BkUi,
    id: u32,
    start: usize,
    end: usize,
    s: *const c_char,
    len: usize,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        ok(u.replace_range(WidgetId(id), start, end, t))
    })
}

/// Looks for `query` (`len` bytes of UTF-8; empty: ends it) in a text input or text area (0.36): every match is
/// underlaid with the theme's `find_match` colour, the one selected with `find_current`, as the text changes. Text
/// matches as `bk_unicode_find` says, by the same `flags` (`BK_FIND_*`). The selection stays: go to a match with
/// `bk_ui_find_next`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_find(ui: *mut BkUi, id: u32, query: *const c_char, len: usize, flags: u32) -> i32 {
    with(ui, |u| {
        let q = text(query, len, "query")?;
        ok(u.set_find(WidgetId(id), q, crate::ffi_unicode::find_options(flags)?))
    })
}

/// What `bk_ui_set_find` looks for in a text input or text area: the query, as `bk_ui_text` gives text (empty when
/// nothing is looked for), and its flags to `*flags` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_find_query(
    ui: *const BkUi,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
    flags: *mut u32,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        u.text_len(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        let (q, o) = u.find_query(WidgetId(id)).unwrap_or_default();
        put(flags, crate::ffi_unicode::find_flags(o));
        text_out(q, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Selects the next match after the selection (`forward` 0: the last before it), round the text's ends, and scrolls
/// to it; a selection that is no match is searched too. 1 to `*found` when there is a match, else 0 (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_find_next(ui: *mut BkUi, id: u32, forward: u32, found: *mut u32) -> i32 {
    with(ui, |u| {
        let f = u.find_next(WidgetId(id), forward != 0).map_err(err)?;
        put(found, u32::from(f));
        Ok(BK_OK)
    })
}

/// Which match is selected, from 1 (0: the selection is not a match), to `*current`, and how many there are to
/// `*count` (either may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_find_status(ui: *mut BkUi, id: u32, current: *mut usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let s = u.find_status(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        put(current, s.current);
        put(count, s.count);
        Ok(BK_OK)
    })
}

/// Replaces the match selected with `len` bytes of UTF-8 and selects the next one (one undo step, no event); when
/// the selection is not a match, only goes to the next. 1 to `*replaced` when it replaced (may be null), 0 also when
/// the new text does not fit `bk_ui_set_max_chars`. In a rich text area the new text takes the style and link of the
/// match's first character.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_replace_match(
    ui: *mut BkUi,
    id: u32,
    s: *const c_char,
    len: usize,
    replaced: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        let r = u.replace_match(WidgetId(id), t).map_err(err)?;
        put(replaced, u32::from(r));
        Ok(BK_OK)
    })
}

/// Replaces every match (`in_selection` not 0: those wholly inside the selection) with `len` bytes of UTF-8 as one
/// undo step, no event, stopping before the first that would take the text past `bk_ui_set_max_chars`; how many to
/// `*count` (may be null). The selection stays on the text it was on.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_replace_all(
    ui: *mut BkUi,
    id: u32,
    s: *const c_char,
    len: usize,
    in_selection: u32,
    count: *mut usize,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        let n = u.replace_all(WidgetId(id), t, in_selection != 0).map_err(err)?;
        put(count, n);
        Ok(BK_OK)
    })
}

/// `bk_ui_find_bar_part`: the field for the text to find.
pub const BK_UI_FIND_QUERY: u32 = 0;
/// Which match is selected and how many there are, as a label.
pub const BK_UI_FIND_COUNT: u32 = 1;
/// The button going to the match before.
pub const BK_UI_FIND_PREVIOUS: u32 = 2;
/// The button going to the next match.
pub const BK_UI_FIND_NEXT: u32 = 3;
/// The button closing the bar.
pub const BK_UI_FIND_CLOSE: u32 = 4;
/// The "Match case" box.
pub const BK_UI_FIND_MATCH_CASE: u32 = 5;
/// The "Whole word" box.
pub const BK_UI_FIND_WHOLE_WORD: u32 = 6;
/// The "In selection" box (Replace all only inside the text selected).
pub const BK_UI_FIND_IN_SELECTION: u32 = 7;
/// The field for the new text.
pub const BK_UI_FIND_REPLACEMENT: u32 = 8;
/// The button replacing the match selected.
pub const BK_UI_FIND_REPLACE: u32 = 9;
/// The button replacing every match.
pub const BK_UI_FIND_REPLACE_ALL: u32 = 10;

/// Adds a find bar for text input or text area `field` under `parent` (0.36): a field for the query, the number of
/// matches, buttons to the next and the one before, boxes for matching case and whole words, and, opened for
/// replacing, a field and buttons to replace one match or all. It is hidden, taking no room, until
/// `bk_ui_open_find_bar` or Ctrl+F in `field` opens it (Command+F on a Mac; Ctrl+H or Command+Alt+F for replacing;
/// Ctrl+G and Ctrl+Shift+G step through the matches; Escape in the bar closes it). Its own events are not queued;
/// replacing from it queues `BK_UI_EVENT_CHANGED` on `field`. `BK_ERR_INVALID` for another kind of widget, or a field
/// that has a bar.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_find_bar(ui: *mut BkUi, parent: u32, field: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_find_bar(WidgetId(parent), WidgetId(field)), id))
}

/// Opens a find bar (with `replace` not 0, its replacing parts too) and gives its query the focus. Text selected on
/// one line in the field becomes the query.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_open_find_bar(ui: *mut BkUi, bar: u32, replace: u32) -> i32 {
    with(ui, |u| ok(u.open_find_bar(WidgetId(bar), replace != 0)))
}

/// Closes a find bar: it hides, the field's matches are no longer underlaid, and the focus goes back to the field if
/// it was in the bar.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_close_find_bar(ui: *mut BkUi, bar: u32) -> i32 {
    with(ui, |u| ok(u.close_find_bar(WidgetId(bar))))
}

/// 1 if a find bar is open, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_find_bar_open(ui: *const BkUi, bar: u32) -> i32 {
    with(ui, |u| {
        find_bar(u, bar)?;
        Ok(yes(u.is_find_bar_open(WidgetId(bar))))
    })
}

fn find_bar(u: &Ui, id: u32) -> Result<WidgetId, i32> {
    let w = live(u, id)?;
    if u.kind(w) != Some(WidgetKind::FindBar) {
        return Err(invalid(format!("widget {id} is not a find bar")));
    }
    Ok(w)
}

/// The widget a find bar is made of for a `BK_UI_FIND_*` part (to focus or style it, or give its text in another
/// language with `bk_ui_set_text`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_find_bar_part(ui: *const BkUi, bar: u32, part: u32, widget: *mut u32) -> i32 {
    use FindBarPart::*;
    const ALL: [FindBarPart; 11] =
        [Query, Count, Previous, Next, Close, MatchCase, WholeWord, InSelection, Replacement, Replace, ReplaceAll];
    with(ui, |u| {
        let b = find_bar(u, bar)?;
        let o = out(widget, "the widget id")?;
        let p = ALL.get(part as usize).ok_or_else(|| invalid(format!("{part} is not a BK_UI_FIND_* part")))?;
        *o = u.find_bar_part(b, *p).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// Wraps a text area's lines at its width (`wrap` not 0) or lets them run on (scrolling sideways); a label (0.35)
/// wraps at the width the layout gives it, its height following its lines.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_wrap(ui: *mut BkUi, id: u32, wrap: i32) -> i32 {
    with(ui, |u| ok(u.set_wrap(WidgetId(id), wrap != 0)))
}

/// 1 if a text area or a label wraps its lines, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_wrap(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| u.wrap(WidgetId(id)).map(yes).ok_or_else(|| missing(u, id)))
}

/// How many undo steps a text input or text area keeps (1000 by default; 0 keeps none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_undo_limit(ui: *mut BkUi, id: u32, limit: usize) -> i32 {
    with(ui, |u| ok(u.set_undo_limit(WidgetId(id), limit)))
}

/// The undo limit to `*limit`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_undo_limit(ui: *const BkUi, id: u32, limit: *mut usize) -> i32 {
    with(ui, |u| {
        let n = u.undo_limit(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(limit, "the limit")? = n;
        Ok(BK_OK)
    })
}

/// Undoes the last edit (no event): 1 if there was one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_undo(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| u.undo(WidgetId(id)).map(yes).map_err(err))
}

/// Redoes the last undone edit (no event): 1 if there was one, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_redo(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| u.redo(WidgetId(id)).map(yes).map_err(err))
}

/// 1 if there is an edit to undo, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_can_undo(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, TEXTS)?;
        Ok(yes(u.can_undo(w)))
    })
}

/// 1 if there is an undone edit to redo, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_can_redo(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| {
        let w = kind_in(u, id, TEXTS)?;
        Ok(yes(u.can_redo(w)))
    })
}

/// Sets the clipboard copy, cut and paste use (null: a string kept in the Ui, the default). The Ui keeps a copy of
/// `*clipboard`; the one it had is released.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_clipboard(ui: *mut BkUi, clipboard: *const BkUiClipboard) -> i32 {
    with(ui, |u| {
        match maybe(clipboard) {
            Some(c) => u.set_clipboard(Box::new(CBoard(c))),
            None => u.set_clipboard(Box::new(Local::default())),
        }
        Ok(BK_OK)
    })
}

/// 1 if the focused widget takes text (a text input or text area): turn the platform's text input (IME) on.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_ime_wanted(ui: *const BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.ime_wanted())))
}

/// Shows text being composed by an IME (`len` bytes of UTF-8) at the caret of the focused text widget, with its
/// cursor range in bytes of that text (null: at its end); empty text ends the composition. 1 if a text widget has focus.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_ime_preedit(
    ui: *mut BkUi,
    s: *const c_char,
    len: usize,
    cursor: *const BkUiRange,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        Ok(yes(u.ime_preedit(t, maybe(cursor).map(|r| (r.start, r.end)))))
    })
}

/// Commits text from an IME into the focused text widget (replacing the composition and the selection; its own undo
/// step; `BK_UI_EVENT_CHANGED`). 1 if a text widget has focus.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_ime_commit(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        Ok(yes(u.ime_commit(t)))
    })
}

/// Drops the IME composition: 1 if a text widget has focus, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_ime_cancel(ui: *mut BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.ime_cancel())))
}

/// The focused text widget's caret rectangle (physical pixels, as of the last draw), for placing the IME's window:
/// returns 1, or 0 (and writes zeros) if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_ime_rect(ui: *const BkUi, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| found(rect, "the rect", u.ime_rect().map(c_rect), BkUiRect::default()))
}

// ------------------------------------------------------------------ immediate style: panels

/// Opens an immediate split scope (`BK_UI_HORIZONTAL` or `BK_UI_VERTICAL`; a changed orientation applies at once):
/// each call inside is a pane. Its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_split(ui: *mut BkUi, orientation_: u32, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = orientation(orientation_)?;
        put(id, u.imm_begin_split(o).map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Opens an immediate tabs scope for `bk_ui_imm_begin_tab` pages; closing it keeps the user's page order. Its widget
/// id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_tabs(ui: *mut BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        put(id, u.imm_begin_tabs().map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Opens an immediate tab page scope titled `len` bytes of UTF-8 at `title`, in a tabs scope: 1 if it is the page
/// the tabs show (as of this call), else 0. Call its content either way. The page is `bk_ui_imm_last`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_tab(ui: *mut BkUi, title: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(title, len, "title")?;
        Ok(yes(u.imm_begin_tab(t).map_err(err)?))
    })
}

/// Opens an immediate scroll box scope; its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_scroll(ui: *mut BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        put(id, u.imm_begin_scroll().map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Gives the current split pane (the last call's widget if it is one, else the innermost open scope that is one)
/// its weight, if this frame made it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_pane_weight(ui: *mut BkUi, weight: f32) -> i32 {
    with(ui, |u| ok(u.imm_pane_weight(weight)))
}
