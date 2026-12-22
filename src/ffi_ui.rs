//! C interface to the UI toolkit (see `ui/mod.rs` for how it behaves).
//!
//! **Ui handles** follow the collision grid's rules: a `BkUi` is a number looked up in a table, never reused, so a
//! freed or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Widgets, fonts and images** are `uint32_t` ids from 1 (0 is never an id; `BK_UI_ROOT` is the root and
//! `BK_UI_BUILTIN_FONT` the built-in font). A removed or never-made widget id is `BK_ERR_INVALID`, as is a call that
//! does not apply to a widget's kind; `bk_last_error_message` says which.
//!
//! **Plain values**: `BkUiSize`, `BkUiEdges`, `BkUiRect`, `BkUiStateColors`, `BkUiStyle`, `BkUiTheme`, `BkUiNav`,
//! `BkUiEvent` and `BkUiDrawCmd` are plain structs, checked on every call. Colours are `0xRRGGBBAA`; enums are the
//! `BK_UI_*` constants. An optional value is passed by pointer, null meaning "none" (the theme's padding or style, no
//! slider step, no character limit).
//!
//! **Results** are 0 (`BK_OK`) or a negative `BK_ERR_*` code, 1 or 0 for the yes/no calls, and lists as
//! `(array, cap, *count)`. A refused setting is `BK_ERR_INVALID` and leaves everything unchanged.

use crate::actions::Mods;
use crate::ffi_collide::{fail, invalid, list, lock, out, put, run, yes};
use crate::ffi_tiles::text;
use crate::text::Font;
use crate::ui::{
    Align, Anchor, DrawCmd, Edges, FontId, ImageId, Size, StateColors, Theme, ThemeError, Ui, UiError, UiEventKind,
    UiNav, WidgetId, WidgetKind, WidgetStyle,
};
use crate::{copy_out, next_handle, Color, Rect, Surface, BK_ERR_HANDLE, BK_ERR_IO, BK_ERR_NULL, BK_OK};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};

/// A tree of widgets with its layout, look and input state.
#[allow(dead_code)]
pub struct BkUi {
    _private: [u8; 0],
}

/// The root widget's id: an anchor box that always fills the viewport.
pub const BK_UI_ROOT: u32 = 1;
/// The built-in font's id (`bk_sans`), registered in every Ui.
pub const BK_UI_BUILTIN_FONT: u32 = 1;

/// `BkUiSize.kind`: just big enough for the content (the default; `value` is unused and reads back as 0).
pub const BK_UI_SIZE_FIT: u32 = 0;
/// `BkUiSize.kind`: exactly `value` logical pixels (padding included), 0 to 1e6.
pub const BK_UI_SIZE_FIXED: u32 = 1;
/// `BkUiSize.kind`: a share of the space left, by the weight `value` (above 0, at most 1e6).
pub const BK_UI_SIZE_FILL: u32 = 2;

/// `bk_ui_set_align`: top (in a row) or left (in a column).
pub const BK_UI_ALIGN_START: u32 = 0;
/// Centred.
pub const BK_UI_ALIGN_CENTER: u32 = 1;
/// Bottom or right.
pub const BK_UI_ALIGN_END: u32 = 2;
/// The whole cross size (the default).
pub const BK_UI_ALIGN_STRETCH: u32 = 3;

/// `bk_ui_set_anchor`: the nine points of an anchor box.
pub const BK_UI_ANCHOR_TOP_LEFT: u32 = 0;
/// Top edge, centred across.
pub const BK_UI_ANCHOR_TOP: u32 = 1;
/// Top-right corner.
pub const BK_UI_ANCHOR_TOP_RIGHT: u32 = 2;
/// Left edge, centred down.
pub const BK_UI_ANCHOR_LEFT: u32 = 3;
/// The centre.
pub const BK_UI_ANCHOR_CENTER: u32 = 4;
/// Right edge, centred down.
pub const BK_UI_ANCHOR_RIGHT: u32 = 5;
/// Bottom-left corner.
pub const BK_UI_ANCHOR_BOTTOM_LEFT: u32 = 6;
/// Bottom edge, centred across.
pub const BK_UI_ANCHOR_BOTTOM: u32 = 7;
/// Bottom-right corner.
pub const BK_UI_ANCHOR_BOTTOM_RIGHT: u32 = 8;

/// `bk_ui_kind`: what a widget is.
pub const BK_UI_KIND_ROW: u32 = 0;
/// A column: children top to bottom.
pub const BK_UI_KIND_COLUMN: u32 = 1;
/// A grid of cells.
pub const BK_UI_KIND_GRID: u32 = 2;
/// An anchor box: children placed at anchor points.
pub const BK_UI_KIND_ANCHOR_BOX: u32 = 3;
/// A text label.
pub const BK_UI_KIND_LABEL: u32 = 4;
/// A button.
pub const BK_UI_KIND_BUTTON: u32 = 5;
/// An image.
pub const BK_UI_KIND_IMAGE: u32 = 6;
/// A checkbox.
pub const BK_UI_KIND_CHECKBOX: u32 = 7;
/// A slider.
pub const BK_UI_KIND_SLIDER: u32 = 8;
/// A one-line text input.
pub const BK_UI_KIND_TEXT_INPUT: u32 = 9;
/// A viewport: a rectangle the app draws into.
pub const BK_UI_KIND_VIEWPORT: u32 = 10;
/// A split: two panes with a draggable bar.
pub const BK_UI_KIND_SPLIT: u32 = 11;
/// Tabs: a header bar and one page at a time.
pub const BK_UI_KIND_TABS: u32 = 12;
/// A scroll box.
pub const BK_UI_KIND_SCROLL: u32 = 13;
/// A dock (named panels in a tree of splits and stacks, plus floating windows).
pub const BK_UI_KIND_DOCK: u32 = 14;
/// A dock's floating window.
pub const BK_UI_KIND_FLOAT: u32 = 15;
/// A list of rows from a row source (only those that show are made).
pub const BK_UI_KIND_LIST: u32 = 16;
/// A list whose rows have children, shown indented while expanded.
pub const BK_UI_KIND_TREE: u32 = 17;
/// A tree whose rows show cells in columns under a header.
pub const BK_UI_KIND_TABLE: u32 = 18;
/// Many lines of editable text.
pub const BK_UI_KIND_TEXT_AREA: u32 = 19;
/// A property inspector.
pub const BK_UI_KIND_INSPECTOR: u32 = 20;
/// A menu bar.
pub const BK_UI_KIND_MENU_BAR: u32 = 21;
/// A menu (shown only while open).
pub const BK_UI_KIND_MENU: u32 = 22;
/// A menu item.
pub const BK_UI_KIND_MENU_ITEM: u32 = 23;
/// A menu separator.
pub const BK_UI_KIND_MENU_SEPARATOR: u32 = 24;
/// A modal dialog (shown only while open).
pub const BK_UI_KIND_DIALOG: u32 = 25;
/// A colour picker.
pub const BK_UI_KIND_COLOR_PICKER: u32 = 26;
/// A thumbnail grid.
pub const BK_UI_KIND_THUMBNAILS: u32 = 27;
/// A find bar (`bk_ui_add_find_bar`; 0.36).
pub const BK_UI_KIND_FIND_BAR: u32 = 28;

/// `BkUiEvent.kind`: a button was clicked (or pressed through the keyboard or the accept action).
pub const BK_UI_EVENT_CLICKED: u32 = 0;
/// The user changed a checkbox, a slider's value or a text input's text, moved a split's bar or picked a tab.
pub const BK_UI_EVENT_CHANGED: u32 = 1;
/// Enter (or the accept action) in a text input.
pub const BK_UI_EVENT_SUBMITTED: u32 = 2;
/// Escape or the back action; the widget is the focused one, or the root when nothing has focus.
pub const BK_UI_EVENT_BACK: u32 = 3;
/// The user scrolled a scroll box.
pub const BK_UI_EVENT_SCROLLED: u32 = 4;
/// The user moved a tab to another place.
pub const BK_UI_EVENT_REORDERED: u32 = 5;
/// The user changed a dock's arrangement (the widget is the dock).
pub const BK_UI_EVENT_DOCKED: u32 = 6;
/// The user expanded a tree's (or table's) row; `data` is its key: load its children now if they are not yet.
pub const BK_UI_EVENT_EXPANDED: u32 = 7;
/// The user collapsed a row; `data` is its key.
pub const BK_UI_EVENT_COLLAPSED: u32 = 8;
/// The user clicked a row's check box (or pressed Space on it); `data` is its key: change your data and call
/// `bk_ui_view_invalidate`.
pub const BK_UI_EVENT_TOGGLED: u32 = 9;
/// The user clicked a table's column header; `data` is the column and `ascending` the direction: sort your data and
/// call `bk_ui_view_invalidate`.
pub const BK_UI_EVENT_SORTED: u32 = 10;
/// The user resized a table's column by dragging its edge; `data` is the column (read `bk_ui_column_width`).
pub const BK_UI_EVENT_COLUMN_RESIZED: u32 = 11;
/// An inspector's property was edited and the source accepted it (`data` is its key).
pub const BK_UI_EVENT_EDITED: u32 = 12;
/// An animation of the widget ended (`data` is its id; not when cancelled, replaced or removed).
pub const BK_UI_EVENT_ANIM_DONE: u32 = 13;
/// The user ran a command (`data` is its id): chose a menu item (the widget) or pressed a shortcut (the widget is the
/// focused one, or the root).
pub const BK_UI_EVENT_COMMAND: u32 = 14;
/// The user opened this menu.
pub const BK_UI_EVENT_MENU_OPENED: u32 = 15;
/// This menu closed.
pub const BK_UI_EVENT_MENU_CLOSED: u32 = 16;
/// The dialog closed; `data` is its result (a built-in dialog is gone by now).
pub const BK_UI_EVENT_DIALOG_CLOSED: u32 = 17;
/// The user answered a dialog that holds; `data` is the result. It stays open until `bk_ui_close_dialog`.
pub const BK_UI_EVENT_DIALOG_RESPONSE: u32 = 18;
/// An item shows in a thumbnail grid without a thumbnail; `data` is its key: give it one with `bk_ui_set_thumbnail`.
pub const BK_UI_EVENT_THUMBNAIL_WANTED: u32 = 19;
/// The user dragged a movable row among its siblings; `data` is its key and `ascending` its new index among them
/// (counted with it taken out): move it in the source's data, then `bk_ui_view_invalidate`.
pub const BK_UI_EVENT_ROW_MOVED: u32 = 20;
/// Tab was pressed in a text input that completes (`bk_ui_set_tab_completes`): complete its text.
pub const BK_UI_EVENT_COMPLETE: u32 = 21;
/// The user asked to close a tab page made closable (its close mark, or a middle click on its header); the widget
/// is the page: remove it, or keep it (after asking, say).
pub const BK_UI_EVENT_CLOSE_REQUESTED: u32 = 22;
/// The user dragged a movable row under another parent, in a tree whose rows move anywhere
/// (`bk_ui_set_rows_move_anywhere`); `data` is its key, `ascending` its index among the new parent's rows, and
/// `parent` the new parent's key when `has_parent` is 1 (0: the top level): move it in the source's data, then
/// `bk_ui_view_invalidate`.
pub const BK_UI_EVENT_ROW_MOVED_TO: u32 = 23;
/// The user opened a rich label's link (0.36): clicked it, or pressed Enter, Space or accept while it had the
/// focus; `data` is the link's tag (`bk_rich_text_push_span_tagged`).
pub const BK_UI_EVENT_LINK: u32 = 24;
/// The user dragged rows out of a view that lets them be (`bk_ui_set_rows_drag_out`, 0.36): what is dragged is the
/// view's selection, `data` the key of the row pressed. While the button is held, give what they stand for to the
/// system (`bk_display_drag_files` for files).
pub const BK_UI_EVENT_DRAG_OUT: u32 = 25;

/// `BkUiDrawCmd.kind`: fill `rect` with `color`.
pub const BK_UI_DRAW_RECT: u32 = 0;
/// Outline `rect` inward, `thickness` pixels wide, in `color`.
pub const BK_UI_DRAW_RECT_OUTLINE: u32 = 1;
/// Text (fetch it with `bk_ui_draw_text`) with its top-left corner at (`x`, `y`), `px` pixels high, in `color`,
/// with the font `font`.
pub const BK_UI_DRAW_TEXT: u32 = 2;
/// The `src` part of registered image `image` stretched over `rect`, its colours multiplied by `color`.
pub const BK_UI_DRAW_IMAGE: u32 = 3;
/// Limit what follows (until the matching `BK_UI_DRAW_POP_CLIP`) to `rect`, within any limit already in effect.
pub const BK_UI_DRAW_PUSH_CLIP: u32 = 4;
/// End the limit set by the matching `BK_UI_DRAW_PUSH_CLIP`.
pub const BK_UI_DRAW_POP_CLIP: u32 = 5;
/// One line of laid-out text (a wrapping, rich or cut label; 0.35): its text (fetch it with `bk_ui_draw_text`)
/// with the line's top-left corner at (`x`, `y`), in `color`, laid out from font `font` at `px` pixels.
/// `bk_ui_draw` and `bk_ui_draw_canvas` draw it fully (rich styles, justification, kerning); a renderer of your own
/// can draw the text as a `BK_UI_DRAW_TEXT` until the glyphs come to C.
pub const BK_UI_DRAW_LAYOUT: u32 = 6;

/// `bk_ui_key` modifier bits (the bits the actions layer uses for chords; not the window's `BK_MOD_*` bits).
pub const BK_UI_MOD_CTRL: u32 = 1;
/// Shift.
pub const BK_UI_MOD_SHIFT: u32 = 2;
/// Alt (Option on macOS).
pub const BK_UI_MOD_ALT: u32 = 4;
/// Super (Command on macOS; acts like Ctrl for editing shortcuts).
pub const BK_UI_MOD_SUPER: u32 = 8;

/// A size rule for one axis: `BK_UI_SIZE_*` and its value.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkUiSize {
    /// A `BK_UI_SIZE_*`.
    pub kind: u32,
    /// The size in logical pixels (`BK_UI_SIZE_FIXED`) or the share of spare room (`BK_UI_SIZE_FILL`).
    pub value: f32,
}

/// Space on each side, in logical pixels (0 to 1e6).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkUiEdges {
    /// Left.
    pub left: f32,
    /// Top.
    pub top: f32,
    /// Right.
    pub right: f32,
    /// Bottom.
    pub bottom: f32,
}

/// A rectangle in physical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUiRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

/// The colours of a widget in one state (`0xRRGGBBAA`; fully transparent parts are not drawn).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUiStateColors {
    /// Background colour.
    pub background: u32,
    /// Border colour.
    pub border: u32,
    /// Text colour.
    pub text: u32,
}

/// How one kind of widget (or one widget) looks.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkUiStyle {
    /// At rest.
    pub normal: BkUiStateColors,
    /// Under the pointer.
    pub hovered: BkUiStateColors,
    /// Held down, or dragged (sliders).
    pub pressed: BkUiStateColors,
    /// Disabled.
    pub disabled: BkUiStateColors,
    /// Used when the widget has no padding of its own.
    pub padding: BkUiEdges,
    /// Text size in logical pixels, 1 to 512.
    pub text_px: f32,
    /// Border thickness in logical pixels, 0 to 64.
    pub border_width: f32,
}

/// One style per kind of widget (and part), plus the focus and selection colours and the theme-wide lengths. Set
/// `struct_size` to `sizeof(BkUiTheme)` first (`BkUiTheme t = {.struct_size = sizeof t};`), then fill it with
/// `bk_ui_theme_default` (a dark theme) or `bk_ui_theme`. `struct_size` lets later versions add fields at the end
/// (0.36): every call reads and writes only the fields that fit in it, and reading gives newer fields the default
/// theme's values.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BkUiTheme {
    /// `sizeof(BkUiTheme)` as the caller's header has it: set it before any call that takes or fills a theme.
    pub struct_size: usize,
    /// Rows, columns, grids and anchor boxes.
    pub panel: BkUiStyle,
    /// Labels.
    pub label: BkUiStyle,
    /// Buttons.
    pub button: BkUiStyle,
    /// Images.
    pub image: BkUiStyle,
    /// Checkboxes.
    pub checkbox: BkUiStyle,
    /// Sliders.
    pub slider: BkUiStyle,
    /// Text inputs and text areas.
    pub text_input: BkUiStyle,
    /// Viewports.
    pub viewport: BkUiStyle,
    /// A split's bars (the split itself draws no background).
    pub split: BkUiStyle,
    /// Tabs (the widget around the header bar and the page).
    pub tabs: BkUiStyle,
    /// Tab headers; padding is around each title.
    pub tab: BkUiStyle,
    /// Scroll boxes.
    pub scroll: BkUiStyle,
    /// Scrollbars: the track and the thumb.
    pub scrollbar: BkUiStyle,
    /// Docks (behind their tree, where it shows).
    pub dock: BkUiStyle,
    /// A dock's floating windows (the topmost uses the `pressed` colours).
    pub float: BkUiStyle,
    /// Dock drop targets (`normal`, `hovered` under the pointer) and the landing preview (`pressed`).
    pub dock_preview: BkUiStyle,
    /// Lists, trees and tables (behind their rows).
    pub view: BkUiStyle,
    /// A view's rows: selected `pressed`, under the pointer `hovered`; the cursor's row outlined while focused.
    pub row: BkUiStyle,
    /// A table's column headers (the sorted one `pressed`).
    pub column_header: BkUiStyle,
    /// Menu bars (a title `hovered` under the pointer, `pressed` while open).
    pub menu_bar: BkUiStyle,
    /// Open menus (the border also the separators' colour).
    pub menu: BkUiStyle,
    /// Menu rows (`hovered` highlighted, `disabled` not choosable) and the padding of bar titles.
    pub menu_item: BkUiStyle,
    /// Dialogs (around their body and buttons, under the title bar).
    pub dialog: BkUiStyle,
    /// A dialog's title bar.
    pub dialog_title: BkUiStyle,
    /// Colour pickers (`normal.border` frames the square and strips, `normal.text` is the markers' colour).
    pub color_picker: BkUiStyle,
    /// The outline drawn on the focused widget (transparent: none).
    pub focus: u32,
    /// A slider's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub slider_length: f32,
    /// A text input's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub text_input_length: f32,
    /// How thick a split's bars are, in logical pixels (0 to 1e6).
    pub split_width: f32,
    /// How thick scrollbars are, in logical pixels (0 to 1e6).
    pub scrollbar_width: f32,
    /// How far (logical pixels) a dock's tab header is dragged out of its strip before it tears off.
    pub dock_tear: f32,
    /// How thick (logical pixels) the edges are that resize a floating window.
    pub float_border: f32,
    /// The side of a dock drop target square (logical pixels).
    pub dock_target: f32,
    /// How far (logical pixels) each level of a tree is indented.
    pub tree_indent: f32,
    /// What selected text in text inputs and text areas is underlaid with (`0xRRGGBBAA`).
    pub selection: u32,
    /// Seconds a widget's colours take to blend into its new state's (normal, hovered, pressed, disabled); 0: at once.
    pub hover_fade: f32,
    /// Seconds a newly shown tab page (tabs and dock stacks) takes to slide in from the side; 0: none.
    pub tab_slide: f32,
    /// Seconds a new floating window takes to fade in; 0: none.
    pub float_fade: f32,
    /// What is drawn over everything under the top open dialog (`0xRRGGBBAA`; transparent: nothing).
    pub dim: u32,
    /// A thumbnail grid's items (selected `pressed`, the cursor's outlined in the border colour while focused).
    pub thumbnail: BkUiStyle,
    /// What fills a thumbnail grid's box until its thumbnail comes (`0xRRGGBBAA`; transparent: nothing).
    pub placeholder: u32,
    /// The space between a thumbnail grid's items, in logical pixels (0 to 1e6).
    pub thumbnail_gap: f32,
    /// Seconds per phase of a focused text field's blinking caret (0 to 1e6; 0: steady), on `bk_ui_step`'s clock.
    pub caret_blink: f32,
    /// The caret's width in logical pixels (0.25 to 64).
    pub caret_width: f32,
    /// What the selection is underlaid with while the window does not have the keyboard focus (`0xRRGGBBAA`;
    /// 0.36).
    pub selection_inactive: u32,
    /// The colour of links in rich labels whose own style leaves the colour unset (`0xRRGGBBAA`; 0.36).
    pub link: u32,
    /// A link's colour while the pointer is over it (`0xRRGGBBAA`; 0.36).
    pub link_hover: u32,
    /// What the matches of `bk_ui_set_find` are underlaid with (`0xRRGGBBAA`; 0.36).
    pub find_match: u32,
    /// What the match selected is underlaid with, in place of the selection's colour (`0xRRGGBBAA`; 0.36).
    pub find_current: u32,
}

impl Default for BkUiTheme {
    /// Every field zero but `struct_size`, which is set.
    fn default() -> BkUiTheme {
        // SAFETY: every field is a number (or a struct of numbers), for which zero bits are a value.
        let mut t: BkUiTheme = unsafe { std::mem::zeroed() };
        t.struct_size = std::mem::size_of::<BkUiTheme>();
        t
    }
}

/// The size of the first `BkUiTheme` with `struct_size` (0.36): smaller sizes are refused.
const THEME_SIZE_0_36: usize = std::mem::size_of::<BkUiTheme>();

/// The caller's `struct_size`, checked.
fn theme_size(t: &BkUiTheme) -> Result<usize, i32> {
    let have = std::mem::size_of::<BkUiTheme>();
    if t.struct_size < THEME_SIZE_0_36 || t.struct_size > have {
        return Err(invalid(format!(
            "BkUiTheme.struct_size is {} (this library reads {THEME_SIZE_0_36} to {have}): set it to \
             sizeof(BkUiTheme) first",
            t.struct_size
        )));
    }
    Ok(t.struct_size)
}

/// Reads a caller's theme: the fields its `struct_size` covers, the default theme's for the rest.
fn read_theme(t: *const BkUiTheme) -> Result<Theme, i32> {
    if t.is_null() {
        return Err(fail(BK_ERR_NULL, "the theme is null"));
    }
    // SAFETY: the caller promises a theme of at least `struct_size` bytes, whose first field is that size.
    let size = unsafe { std::ptr::read_unaligned(t.cast::<usize>()) };
    let mut full = c_theme(&Theme::default());
    full.struct_size = size;
    theme_size(&full)?;
    // SAFETY: as above; `size` is at most `BkUiTheme`'s own.
    unsafe { std::ptr::copy_nonoverlapping(t.cast::<u8>(), (&mut full as *mut BkUiTheme).cast::<u8>(), size) };
    Ok(theme(&full))
}

/// A theme to fill: not null, and its `struct_size` one this library reads.
fn theme_out(t: *mut BkUiTheme) -> Result<usize, i32> {
    if t.is_null() {
        return Err(fail(BK_ERR_NULL, "the theme is null"));
    }
    // SAFETY: the caller promises a theme of at least `struct_size` bytes, whose first field is that size.
    let size = unsafe { std::ptr::read_unaligned(t.cast::<usize>()) };
    theme_size(&BkUiTheme { struct_size: size, ..BkUiTheme::default() })
}

/// Writes `th` into a caller's theme: the fields its `struct_size` covers (`struct_size` kept).
fn write_theme(t: *mut BkUiTheme, th: &Theme) -> Result<(), i32> {
    let size = theme_out(t)?;
    let mut c = c_theme(th);
    c.struct_size = size;
    // The fields' bytes only: the padding after the last field is written as zeros, so two themes of the same
    // settings compare equal byte for byte (`memcmp`).
    let fields = size.min(THEME_FIELDS_END);
    // SAFETY: as above; `size` is at most `BkUiTheme`'s own, and `fields` at most `size`.
    unsafe {
        std::ptr::copy_nonoverlapping((&c as *const BkUiTheme).cast::<u8>(), t.cast::<u8>(), fields);
        std::ptr::write_bytes(t.cast::<u8>().add(fields), 0, size - fields);
    }
    Ok(())
}

/// Where `BkUiTheme`'s last field ends (padding may follow it).
const THEME_FIELDS_END: usize = std::mem::offset_of!(BkUiTheme, find_current) + std::mem::size_of::<u32>();

/// The actions (ids from a `BkActions`) that move focus and press widgets, for `bk_ui_handle_actions`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUiNav {
    /// Moves focus up.
    pub up: u32,
    /// Moves focus down.
    pub down: u32,
    /// Moves focus left.
    pub left: u32,
    /// Moves focus right.
    pub right: u32,
    /// Presses the focused widget (as Enter does).
    pub accept: u32,
    /// Queues `BK_UI_EVENT_BACK` (as Escape does).
    pub back: u32,
}

/// Something that happened to a widget, from `bk_ui_poll`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUiEvent {
    /// The widget it happened to.
    pub widget: u32,
    /// `BK_UI_EVENT_*`.
    pub kind: u32,
    /// The property's key (`BK_UI_EVENT_EDITED`), the animation's id (`BK_UI_EVENT_ANIM_DONE`), or:
    /// The row's key (`BK_UI_EVENT_EXPANDED`, `_COLLAPSED`, `_TOGGLED`, `_ROW_MOVED`; the item's for `_THUMBNAIL_WANTED`) or the
    /// column (`BK_UI_EVENT_SORTED`, `_COLUMN_RESIZED`), or the link's tag (`BK_UI_EVENT_LINK`); 0 for the other
    /// kinds.
    pub data: u64,
    /// 1 if a `BK_UI_EVENT_SORTED` column sorts ascending, else 0; a `BK_UI_EVENT_ROW_MOVED` or
    /// `_ROW_MOVED_TO` row's new index.
    pub ascending: u32,
    /// A `BK_UI_EVENT_ROW_MOVED_TO` row's new parent (when `has_parent` is 1); 0 for the other kinds (0.34).
    pub parent: u64,
    /// 1 when `parent` holds a key, else 0 (the top level, or another kind).
    pub has_parent: u32,
}

/// One drawing step, in physical pixels; `kind` (`BK_UI_DRAW_*`) says which fields are used, the rest are 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BkUiDrawCmd {
    /// A `BK_UI_DRAW_*`.
    pub kind: u32,
    /// The rectangle (rects, outlines, images and clips).
    pub rect: BkUiRect,
    /// The colour (rects, outlines and text) or the tint (images), `0xRRGGBBAA`.
    pub color: u32,
    /// An outline's thickness in pixels.
    pub thickness: i32,
    /// Text: its top-left corner, its size in pixels, its font id and its length in bytes.
    pub x: i32,
    /// Text: its top edge.
    pub y: i32,
    /// Text: its size in pixels.
    pub px: f32,
    /// Text: its font id.
    pub font: u32,
    /// Text: its length in bytes (read it with `bk_ui_draw_text`).
    pub text_len: usize,
    /// Image: the registered image id and the part of it shown.
    pub image: u32,
    /// Image: the part of it shown.
    pub src: BkUiRect,
}

// ------------------------------------------------------------------ plumbing

type Table = HashMap<usize, Arc<Mutex<Ui>>>;
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

fn table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

pub(crate) fn find(h: *const BkUi) -> Result<Arc<Mutex<Ui>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the ui handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live ui handle: it was freed already, never made, or is another kind")
    })
}

pub(crate) fn with(h: *const BkUi, f: impl FnOnce(&mut Ui) -> Result<i32, i32>) -> i32 {
    run(|| {
        let u = find(h)?;
        let _busy = Busy::enter(h as usize)?;
        let mut u = lock(&u);
        f(&mut u)
    })
}

thread_local! {
    /// The Ui handles this thread has locked (a callback calling back into one of them would deadlock).
    static BUSY: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// What kind of callback this thread is running for a Ui ("row", "clipboard"), if any.
    static CALLBACK: Cell<&'static str> = const { Cell::new("") };
}

/// A Ui handle marked busy on this thread while a call holds its lock.
struct Busy(usize);

impl Busy {
    fn enter(h: usize) -> Result<Busy, i32> {
        BUSY.with(|b| {
            let mut b = b.borrow_mut();
            if b.contains(&h) {
                let what = match CALLBACK.with(Cell::get) {
                    "" => "ui",
                    w => w,
                };
                return Err(invalid(format!("this ui is busy: the call came from inside a {what} callback")));
            }
            b.push(h);
            Ok(Busy(h))
        })
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.with(|b| {
            let mut b = b.borrow_mut();
            if let Some(i) = b.iter().rposition(|&x| x == self.0) {
                b.remove(i);
            }
        })
    }
}

/// Runs a C callback of kind `what` (for the busy message).
pub(crate) fn callback<R>(what: &'static str, f: impl FnOnce() -> R) -> R {
    let old = CALLBACK.with(|c| c.replace(what));
    let r = f();
    CALLBACK.with(|c| c.set(old));
    r
}

pub(crate) fn err(e: UiError) -> i32 {
    invalid(e.to_string())
}

pub(crate) fn ok(r: Result<(), UiError>) -> Result<i32, i32> {
    r.map(|_| BK_OK).map_err(err)
}

/// Why a getter found nothing: the id is not a widget, or the call does not apply to its kind.
pub(crate) fn missing(u: &Ui, id: u32) -> i32 {
    err(if u.contains(WidgetId(id)) { UiError::WrongKind } else { UiError::NoSuchWidget })
}

pub(crate) fn live(u: &Ui, id: u32) -> Result<WidgetId, i32> {
    let w = WidgetId(id);
    if u.contains(w) {
        Ok(w)
    } else {
        Err(err(UiError::NoSuchWidget))
    }
}

pub(crate) fn new_id(r: Result<WidgetId, UiError>, o: *mut u32) -> Result<i32, i32> {
    let o = out(o, "the new widget id")?;
    *o = r.map_err(err)?.0;
    Ok(BK_OK)
}

fn rgba(c: u32) -> Color {
    Color::from_u32(c)
}

pub(crate) fn size(s: BkUiSize) -> Result<Size, i32> {
    match s.kind {
        BK_UI_SIZE_FIT => Ok(Size::Fit),
        BK_UI_SIZE_FIXED => Ok(Size::Fixed(s.value)),
        BK_UI_SIZE_FILL => Ok(Size::Fill(s.value)),
        k => Err(invalid(format!("{k} is not a BK_UI_SIZE_* kind"))),
    }
}

pub(crate) fn c_size(s: Size) -> BkUiSize {
    match s {
        Size::Fit => BkUiSize { kind: BK_UI_SIZE_FIT, value: 0.0 },
        Size::Fixed(v) => BkUiSize { kind: BK_UI_SIZE_FIXED, value: v },
        Size::Fill(v) => BkUiSize { kind: BK_UI_SIZE_FILL, value: v },
    }
}

fn sizes(p: *const BkUiSize, count: usize) -> Result<Vec<Size>, i32> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, "the column array is null"));
    }
    if count > 65536 {
        return Err(invalid("at most 65536 grid columns"));
    }
    // SAFETY: the caller promises `count` readable items at a non-null `p`.
    unsafe { std::slice::from_raw_parts(p, count) }.iter().map(|&s| size(s)).collect()
}

fn edges(e: BkUiEdges) -> Edges {
    Edges::new(e.left, e.top, e.right, e.bottom)
}

fn c_edges(e: Edges) -> BkUiEdges {
    BkUiEdges { left: e.left, top: e.top, right: e.right, bottom: e.bottom }
}

pub(crate) fn c_rect(r: Rect) -> BkUiRect {
    BkUiRect { x: r.x, y: r.y, w: r.w, h: r.h }
}

fn colors(c: BkUiStateColors) -> StateColors {
    StateColors { background: rgba(c.background), border: rgba(c.border), text: rgba(c.text) }
}

fn c_colors(c: StateColors) -> BkUiStateColors {
    BkUiStateColors { background: c.background.to_u32(), border: c.border.to_u32(), text: c.text.to_u32() }
}

fn style(s: &BkUiStyle) -> WidgetStyle {
    WidgetStyle {
        normal: colors(s.normal),
        hovered: colors(s.hovered),
        pressed: colors(s.pressed),
        disabled: colors(s.disabled),
        padding: edges(s.padding),
        text_px: s.text_px,
        border_width: s.border_width,
    }
}

fn c_style(s: &WidgetStyle) -> BkUiStyle {
    BkUiStyle {
        normal: c_colors(s.normal),
        hovered: c_colors(s.hovered),
        pressed: c_colors(s.pressed),
        disabled: c_colors(s.disabled),
        padding: c_edges(s.padding),
        text_px: s.text_px,
        border_width: s.border_width,
    }
}

fn theme(t: &BkUiTheme) -> Theme {
    Theme {
        panel: style(&t.panel),
        label: style(&t.label),
        button: style(&t.button),
        image: style(&t.image),
        checkbox: style(&t.checkbox),
        slider: style(&t.slider),
        text_input: style(&t.text_input),
        viewport: style(&t.viewport),
        focus: rgba(t.focus),
        slider_length: t.slider_length,
        text_input_length: t.text_input_length,
        split: style(&t.split),
        tabs: style(&t.tabs),
        tab: style(&t.tab),
        scroll: style(&t.scroll),
        scrollbar: style(&t.scrollbar),
        dock: style(&t.dock),
        float: style(&t.float),
        dock_preview: style(&t.dock_preview),
        view: style(&t.view),
        row: style(&t.row),
        column_header: style(&t.column_header),
        menu_bar: style(&t.menu_bar),
        menu: style(&t.menu),
        menu_item: style(&t.menu_item),
        dialog: style(&t.dialog),
        dialog_title: style(&t.dialog_title),
        color_picker: style(&t.color_picker),
        dim: rgba(t.dim),
        thumbnail: style(&t.thumbnail),
        placeholder: rgba(t.placeholder),
        thumbnail_gap: t.thumbnail_gap,
        split_width: t.split_width,
        scrollbar_width: t.scrollbar_width,
        dock_tear: t.dock_tear,
        float_border: t.float_border,
        dock_target: t.dock_target,
        tree_indent: t.tree_indent,
        selection: rgba(t.selection),
        selection_inactive: rgba(t.selection_inactive),
        link: rgba(t.link),
        link_hover: rgba(t.link_hover),
        find_match: rgba(t.find_match),
        find_current: rgba(t.find_current),
        hover_fade: t.hover_fade,
        tab_slide: t.tab_slide,
        float_fade: t.float_fade,
        caret_blink: t.caret_blink,
        caret_width: t.caret_width,
    }
}

fn c_theme(t: &Theme) -> BkUiTheme {
    BkUiTheme {
        struct_size: std::mem::size_of::<BkUiTheme>(),
        panel: c_style(&t.panel),
        label: c_style(&t.label),
        button: c_style(&t.button),
        image: c_style(&t.image),
        checkbox: c_style(&t.checkbox),
        slider: c_style(&t.slider),
        text_input: c_style(&t.text_input),
        viewport: c_style(&t.viewport),
        focus: t.focus.to_u32(),
        slider_length: t.slider_length,
        text_input_length: t.text_input_length,
        split: c_style(&t.split),
        tabs: c_style(&t.tabs),
        tab: c_style(&t.tab),
        scroll: c_style(&t.scroll),
        scrollbar: c_style(&t.scrollbar),
        dock: c_style(&t.dock),
        float: c_style(&t.float),
        dock_preview: c_style(&t.dock_preview),
        view: c_style(&t.view),
        row: c_style(&t.row),
        column_header: c_style(&t.column_header),
        menu_bar: c_style(&t.menu_bar),
        menu: c_style(&t.menu),
        menu_item: c_style(&t.menu_item),
        dialog: c_style(&t.dialog),
        dialog_title: c_style(&t.dialog_title),
        color_picker: c_style(&t.color_picker),
        dim: t.dim.to_u32(),
        thumbnail: c_style(&t.thumbnail),
        placeholder: t.placeholder.to_u32(),
        thumbnail_gap: t.thumbnail_gap,
        split_width: t.split_width,
        scrollbar_width: t.scrollbar_width,
        dock_tear: t.dock_tear,
        float_border: t.float_border,
        dock_target: t.dock_target,
        tree_indent: t.tree_indent,
        selection: t.selection.to_u32(),
        selection_inactive: t.selection_inactive.to_u32(),
        link: t.link.to_u32(),
        link_hover: t.link_hover.to_u32(),
        find_match: t.find_match.to_u32(),
        find_current: t.find_current.to_u32(),
        hover_fade: t.hover_fade,
        tab_slide: t.tab_slide,
        float_fade: t.float_fade,
        caret_blink: t.caret_blink,
        caret_width: t.caret_width,
    }
}

fn align(a: u32) -> Result<Align, i32> {
    Ok(match a {
        BK_UI_ALIGN_START => Align::Start,
        BK_UI_ALIGN_CENTER => Align::Center,
        BK_UI_ALIGN_END => Align::End,
        BK_UI_ALIGN_STRETCH => Align::Stretch,
        _ => return Err(invalid(format!("{a} is not a BK_UI_ALIGN_* value"))),
    })
}

fn anchor(a: u32) -> Result<Anchor, i32> {
    use Anchor::*;
    const ALL: [Anchor; 9] = [TopLeft, Top, TopRight, Left, Center, Right, BottomLeft, Bottom, BottomRight];
    ALL.get(a as usize).copied().ok_or_else(|| invalid(format!("{a} is not a BK_UI_ANCHOR_* value")))
}

pub(crate) fn c_kind(k: WidgetKind) -> u32 {
    match k {
        WidgetKind::Row => BK_UI_KIND_ROW,
        WidgetKind::Column => BK_UI_KIND_COLUMN,
        WidgetKind::Grid => BK_UI_KIND_GRID,
        WidgetKind::AnchorBox => BK_UI_KIND_ANCHOR_BOX,
        WidgetKind::Label => BK_UI_KIND_LABEL,
        WidgetKind::Button => BK_UI_KIND_BUTTON,
        WidgetKind::Image => BK_UI_KIND_IMAGE,
        WidgetKind::Checkbox => BK_UI_KIND_CHECKBOX,
        WidgetKind::Slider => BK_UI_KIND_SLIDER,
        WidgetKind::TextInput => BK_UI_KIND_TEXT_INPUT,
        WidgetKind::Viewport => BK_UI_KIND_VIEWPORT,
        WidgetKind::Split => BK_UI_KIND_SPLIT,
        WidgetKind::Tabs => BK_UI_KIND_TABS,
        WidgetKind::Scroll => BK_UI_KIND_SCROLL,
        WidgetKind::Dock => BK_UI_KIND_DOCK,
        WidgetKind::Float => BK_UI_KIND_FLOAT,
        WidgetKind::List => BK_UI_KIND_LIST,
        WidgetKind::Tree => BK_UI_KIND_TREE,
        WidgetKind::Table => BK_UI_KIND_TABLE,
        WidgetKind::TextArea => BK_UI_KIND_TEXT_AREA,
        WidgetKind::Inspector => BK_UI_KIND_INSPECTOR,
        WidgetKind::MenuBar => BK_UI_KIND_MENU_BAR,
        WidgetKind::Menu => BK_UI_KIND_MENU,
        WidgetKind::MenuItem => BK_UI_KIND_MENU_ITEM,
        WidgetKind::MenuSeparator => BK_UI_KIND_MENU_SEPARATOR,
        WidgetKind::Dialog => BK_UI_KIND_DIALOG,
        WidgetKind::ColorPicker => BK_UI_KIND_COLOR_PICKER,
        WidgetKind::Thumbnails => BK_UI_KIND_THUMBNAILS,
        WidgetKind::FindBar => BK_UI_KIND_FIND_BAR,
    }
}

fn c_event_kind(k: UiEventKind) -> u32 {
    match k {
        UiEventKind::Clicked => BK_UI_EVENT_CLICKED,
        UiEventKind::Changed => BK_UI_EVENT_CHANGED,
        UiEventKind::Submitted => BK_UI_EVENT_SUBMITTED,
        UiEventKind::Back => BK_UI_EVENT_BACK,
        UiEventKind::Scrolled => BK_UI_EVENT_SCROLLED,
        UiEventKind::Reordered => BK_UI_EVENT_REORDERED,
        UiEventKind::Docked => BK_UI_EVENT_DOCKED,
        UiEventKind::Expanded { .. } => BK_UI_EVENT_EXPANDED,
        UiEventKind::Collapsed { .. } => BK_UI_EVENT_COLLAPSED,
        UiEventKind::Toggled { .. } => BK_UI_EVENT_TOGGLED,
        UiEventKind::Sorted { .. } => BK_UI_EVENT_SORTED,
        UiEventKind::ColumnResized { .. } => BK_UI_EVENT_COLUMN_RESIZED,
        UiEventKind::Edited { .. } => BK_UI_EVENT_EDITED,
        UiEventKind::AnimDone { .. } => BK_UI_EVENT_ANIM_DONE,
        UiEventKind::Command { .. } => BK_UI_EVENT_COMMAND,
        UiEventKind::MenuOpened => BK_UI_EVENT_MENU_OPENED,
        UiEventKind::MenuClosed => BK_UI_EVENT_MENU_CLOSED,
        UiEventKind::DialogClosed { .. } => BK_UI_EVENT_DIALOG_CLOSED,
        UiEventKind::DialogResponse { .. } => BK_UI_EVENT_DIALOG_RESPONSE,
        UiEventKind::ThumbnailWanted { .. } => BK_UI_EVENT_THUMBNAIL_WANTED,
        UiEventKind::RowMoved { .. } => BK_UI_EVENT_ROW_MOVED,
        UiEventKind::RowMovedTo { .. } => BK_UI_EVENT_ROW_MOVED_TO,
        UiEventKind::Complete => BK_UI_EVENT_COMPLETE,
        UiEventKind::CloseRequested => BK_UI_EVENT_CLOSE_REQUESTED,
        UiEventKind::LinkActivated { .. } => BK_UI_EVENT_LINK,
        UiEventKind::DragOut { .. } => BK_UI_EVENT_DRAG_OUT,
    }
}

/// A C event back as the Rust one (for handles that take the Ui's events: the browser's dialogs and panel), or
/// `None` for an unknown kind.
pub(crate) fn rust_event(e: &BkUiEvent) -> Option<crate::ui::UiEvent> {
    use crate::ui::{AnimId, CommandId};
    let key = e.data;
    let kind = match e.kind {
        BK_UI_EVENT_CLICKED => UiEventKind::Clicked,
        BK_UI_EVENT_CHANGED => UiEventKind::Changed,
        BK_UI_EVENT_SUBMITTED => UiEventKind::Submitted,
        BK_UI_EVENT_BACK => UiEventKind::Back,
        BK_UI_EVENT_SCROLLED => UiEventKind::Scrolled,
        BK_UI_EVENT_REORDERED => UiEventKind::Reordered,
        BK_UI_EVENT_DOCKED => UiEventKind::Docked,
        BK_UI_EVENT_EXPANDED => UiEventKind::Expanded { key },
        BK_UI_EVENT_COLLAPSED => UiEventKind::Collapsed { key },
        BK_UI_EVENT_TOGGLED => UiEventKind::Toggled { key },
        BK_UI_EVENT_SORTED => UiEventKind::Sorted { column: key as u32, ascending: e.ascending != 0 },
        BK_UI_EVENT_COLUMN_RESIZED => UiEventKind::ColumnResized { column: key as u32 },
        BK_UI_EVENT_EDITED => UiEventKind::Edited { key },
        BK_UI_EVENT_ANIM_DONE => UiEventKind::AnimDone { anim: AnimId(key as u32) },
        BK_UI_EVENT_COMMAND => UiEventKind::Command { command: CommandId(key as u32) },
        BK_UI_EVENT_MENU_OPENED => UiEventKind::MenuOpened,
        BK_UI_EVENT_MENU_CLOSED => UiEventKind::MenuClosed,
        BK_UI_EVENT_DIALOG_CLOSED => UiEventKind::DialogClosed { result: key as u32 },
        BK_UI_EVENT_DIALOG_RESPONSE => UiEventKind::DialogResponse { result: key as u32 },
        BK_UI_EVENT_THUMBNAIL_WANTED => UiEventKind::ThumbnailWanted { key },
        BK_UI_EVENT_ROW_MOVED => UiEventKind::RowMoved { key, index: e.ascending },
        BK_UI_EVENT_ROW_MOVED_TO => {
            UiEventKind::RowMovedTo { key, parent: (e.has_parent != 0).then_some(e.parent), index: e.ascending }
        }
        BK_UI_EVENT_COMPLETE => UiEventKind::Complete,
        BK_UI_EVENT_CLOSE_REQUESTED => UiEventKind::CloseRequested,
        BK_UI_EVENT_LINK => UiEventKind::LinkActivated { tag: key },
        BK_UI_EVENT_DRAG_OUT => UiEventKind::DragOut { key },
        _ => return None,
    };
    Some(crate::ui::UiEvent { widget: WidgetId(e.widget), kind })
}

/// An event as a C struct, with its data.
pub(crate) fn c_event(e: crate::ui::UiEvent) -> BkUiEvent {
    let (data, ascending) = match e.kind {
        UiEventKind::Expanded { key }
        | UiEventKind::Collapsed { key }
        | UiEventKind::Toggled { key }
        | UiEventKind::Edited { key }
        | UiEventKind::ThumbnailWanted { key }
        | UiEventKind::DragOut { key }
        | UiEventKind::LinkActivated { tag: key } => (key, 0),
        UiEventKind::Sorted { column, ascending } => (column as u64, ascending as u32),
        UiEventKind::RowMoved { key, index } | UiEventKind::RowMovedTo { key, index, .. } => (key, index),
        UiEventKind::AnimDone { anim } => (anim.0 as u64, 0),
        UiEventKind::ColumnResized { column } => (column as u64, 0),
        UiEventKind::Command { command } => (command.0 as u64, 0),
        UiEventKind::DialogClosed { result } | UiEventKind::DialogResponse { result } => (result as u64, 0),
        _ => (0, 0),
    };
    let (parent, has_parent) = match e.kind {
        UiEventKind::RowMovedTo { parent: Some(p), .. } => (p, 1),
        _ => (0, 0),
    };
    BkUiEvent { widget: e.widget.0, kind: c_event_kind(e.kind), data, ascending, parent, has_parent }
}

/// A draw list as C structs: one per command, but one per line for laid-out text.
pub(crate) fn c_cmds(cmds: &[DrawCmd]) -> Vec<BkUiDrawCmd> {
    let mut out = Vec::with_capacity(cmds.len());
    for c in cmds {
        match c {
            DrawCmd::Layout { .. } => {
                let mut i = 0;
                while let Some((cmd, _)) = layout_line(c, i) {
                    out.push(cmd);
                    i += 1;
                }
            }
            _ => out.push(c_cmd(c)),
        }
    }
    out
}

/// Line `i` (of those drawn) of a `DrawCmd::Layout`, as a C struct and its text.
fn layout_line(c: &DrawCmd, i: usize) -> Option<(BkUiDrawCmd, &str)> {
    let DrawCmd::Layout { x, y, layout, lines, color } = c else { return None };
    let li = lines.start.checked_add(i).filter(|&l| l < lines.end)?;
    let line = layout.lines().get(li)?;
    let t = &layout.text()[line.range.clone()];
    let text = t.strip_suffix('\n').unwrap_or(t);
    let (font, px) = crate::ui::layout_font_num(layout);
    let at = |o: i32, v: f32| (o as f64 + v as f64).round().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    let cmd = BkUiDrawCmd {
        kind: BK_UI_DRAW_LAYOUT,
        x: at(*x, line.x),
        y: at(*y, line.top),
        px,
        color: color.to_u32(),
        font,
        text_len: text.len(),
        ..BkUiDrawCmd::default()
    };
    Some((cmd, text))
}

/// The text of C draw command `index` (as `c_cmds` numbers them), if it is text.
fn c_text(cmds: &[DrawCmd], index: usize) -> Result<Option<&str>, ()> {
    let mut at = 0usize;
    for c in cmds {
        let n = match c {
            DrawCmd::Layout { lines, layout, .. } => lines.end.min(layout.lines().len()).saturating_sub(lines.start),
            _ => 1,
        };
        if index < at + n {
            return Ok(match c {
                DrawCmd::Text { text, .. } => Some(text),
                DrawCmd::Layout { .. } => layout_line(c, index - at).map(|(_, t)| t),
                _ => None,
            });
        }
        at += n;
    }
    Err(())
}

/// The laid-out text line that C draw command `index` (as `c_cmds` numbers them) is: the command (its position,
/// layout and colour) and the layout's line. `Err(true)` when the list has no such command, `Err(false)` when it is
/// another kind.
pub(crate) fn c_layout_line(cmds: &[DrawCmd], index: usize) -> Result<(&DrawCmd, usize), bool> {
    let mut at = 0usize;
    for c in cmds {
        let n = match c {
            DrawCmd::Layout { lines, layout, .. } => lines.end.min(layout.lines().len()).saturating_sub(lines.start),
            _ => 1,
        };
        if index < at + n {
            return match c {
                DrawCmd::Layout { lines, .. } => Ok((c, lines.start + (index - at))),
                _ => Err(false),
            };
        }
        at += n;
    }
    Err(true)
}

/// A draw command as a C struct (text fetched separately); laid-out text goes through `c_cmds`.
pub(crate) fn c_cmd(c: &DrawCmd) -> BkUiDrawCmd {
    let z = BkUiDrawCmd::default();
    match c {
        DrawCmd::Rect { rect, color } => {
            BkUiDrawCmd { kind: BK_UI_DRAW_RECT, rect: c_rect(*rect), color: color.to_u32(), ..z }
        }
        DrawCmd::RectOutline { rect, thickness, color } => BkUiDrawCmd {
            kind: BK_UI_DRAW_RECT_OUTLINE,
            rect: c_rect(*rect),
            thickness: *thickness,
            color: color.to_u32(),
            ..z
        },
        DrawCmd::Text { x, y, text, px, color, font } => BkUiDrawCmd {
            kind: BK_UI_DRAW_TEXT,
            x: *x,
            y: *y,
            px: *px,
            color: color.to_u32(),
            font: font.0,
            text_len: text.len(),
            ..z
        },
        DrawCmd::Image { rect, image, src, tint } => BkUiDrawCmd {
            kind: BK_UI_DRAW_IMAGE,
            rect: c_rect(*rect),
            image: image.0,
            src: c_rect(*src),
            color: tint.to_u32(),
            ..z
        },
        DrawCmd::PushClip(r) => BkUiDrawCmd { kind: BK_UI_DRAW_PUSH_CLIP, rect: c_rect(*r), ..z },
        DrawCmd::PopClip => BkUiDrawCmd { kind: BK_UI_DRAW_POP_CLIP, ..z },
        DrawCmd::Layout { .. } => layout_line(c, 0).map_or(BkUiDrawCmd { kind: BK_UI_DRAW_LAYOUT, ..z }, |l| l.0),
    }
}

pub(crate) fn read<'a, T>(p: *const T, what: &str) -> Result<&'a T, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    unsafe { p.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, format!("the {what} is null")))
}

/// An optional value: null is `None`.
pub(crate) fn maybe<T: Copy>(p: *const T) -> Option<T> {
    // SAFETY: as for `read`.
    unsafe { p.as_ref() }.copied()
}

pub(crate) fn text_out(s: &str, buf: *mut u8, cap: usize, len: *mut usize) {
    // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
    put(len, unsafe { copy_out(s, buf, cap) });
}

// ------------------------------------------------------------------ the Ui

/// Makes a Ui for a `width` x `height` viewport in physical pixels, at scale 1 with the default theme: just the root
/// (`BK_UI_ROOT`) and the built-in font. Free with `bk_ui_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_new(width: u32, height: u32, out_ui: *mut *mut BkUi) -> i32 {
    run(|| {
        let o = out(out_ui, "the new ui")?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(Ui::new(width, height)))));
        *o = h as *mut BkUi;
        Ok(BK_OK)
    })
}

/// Frees a Ui and everything in it. Null does nothing; a freed handle is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_free(ui: *mut BkUi) -> i32 {
    if ui.is_null() {
        return BK_OK;
    }
    run(|| match Busy::enter(ui as usize).map(|_| table(|t| t.remove(&(ui as usize))))? {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live ui handle (freed twice?)")),
    })
}

/// How many Ui handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ui_live_handles() -> usize {
    table(|t| t.len())
}

/// Changes the viewport size in physical pixels (when the window is resized).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_viewport(ui: *mut BkUi, width: u32, height: u32) -> i32 {
    with(ui, |u| {
        u.set_viewport(width, height);
        Ok(BK_OK)
    })
}

/// The viewport size in physical pixels (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_viewport(ui: *const BkUi, width: *mut u32, height: *mut u32) -> i32 {
    with(ui, |u| {
        let (w, h) = u.viewport();
        put(width, w);
        put(height, h);
        Ok(BK_OK)
    })
}

/// Sets the physical pixels per logical pixel, 0.25 to 16.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_scale(ui: *mut BkUi, scale: f32) -> i32 {
    with(ui, |u| ok(u.set_scale(scale)))
}

/// The physical pixels per logical pixel.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scale(ui: *const BkUi, scale: *mut f32) -> i32 {
    with(ui, |u| {
        *out(scale, "the scale")? = u.scale();
        Ok(BK_OK)
    })
}

/// 1 if `id` is a live widget, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_contains(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.contains(WidgetId(id)))))
}

// ------------------------------------------------------------------ widgets

/// Adds a row (children side by side) at the end of `parent`'s children.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_row(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_row(WidgetId(parent)), id))
}

/// Adds a column (children one under another).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_column(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_column(WidgetId(parent)), id))
}

/// Adds a grid with `count` column tracks (at least 1; `Fixed`, `Fit` or `Fill`); children fill it row by row.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_grid(
    ui: *mut BkUi,
    parent: u32,
    columns: *const BkUiSize,
    count: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let c = sizes(columns, count)?;
        new_id(u.add_grid(WidgetId(parent), &c), id)
    })
}

/// Adds an anchor box (children pinned to anchor points, overlapping).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_anchor_box(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_anchor_box(WidgetId(parent)), id))
}

/// Adds a label showing `len` bytes of UTF-8 text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_label(
    ui: *mut BkUi,
    parent: u32,
    s: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        new_id(u.add_label(WidgetId(parent), t), id)
    })
}

/// Adds a button with `len` bytes of UTF-8 text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_button(
    ui: *mut BkUi,
    parent: u32,
    s: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        new_id(u.add_button(WidgetId(parent), t), id)
    })
}

/// Adds an image widget showing registered image `image`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_image(ui: *mut BkUi, parent: u32, image: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_image(WidgetId(parent), ImageId(image)), id))
}

/// Adds a checkbox with a label, checked if `checked` is not 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_checkbox(
    ui: *mut BkUi,
    parent: u32,
    s: *const c_char,
    len: usize,
    checked: i32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        new_id(u.add_checkbox(WidgetId(parent), t, checked != 0), id)
    })
}

/// Adds a slider over `min..=max` (finite, `min` not above `max`) at `value` (finite; limited to the range).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_slider(
    ui: *mut BkUi,
    parent: u32,
    min: f32,
    max: f32,
    value: f32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| new_id(u.add_slider(WidgetId(parent), min, max, value), id))
}

/// Adds a one-line text input holding `len` bytes of UTF-8 text (control characters dropped).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_text_input(
    ui: *mut BkUi,
    parent: u32,
    s: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        new_id(u.add_text_input(WidgetId(parent), t), id)
    })
}

/// Adds a viewport showing registered image `image` (a render target the app redraws); pointer input over it goes on
/// to the game.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_viewport(ui: *mut BkUi, parent: u32, image: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_viewport(WidgetId(parent), ImageId(image)), id))
}

/// Removes a widget and everything under it (not the root). Its ids are never used again.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_remove(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| ok(u.remove(WidgetId(id))))
}

/// A widget's parent to `*parent` (0 for the root).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_parent(ui: *const BkUi, id: u32, parent: *mut u32) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        *out(parent, "the parent")? = u.parent(w).map_or(0, |p| p.0);
        Ok(BK_OK)
    })
}

/// A widget's children, in order (empty for widgets that hold none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_children(ui: *const BkUi, id: u32, arr: *mut u32, cap: usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        let ids: Vec<u32> = u.children(w).unwrap_or(&[]).iter().map(|c| c.0).collect();
        list(&ids, arr, cap, count)
    })
}

/// What kind of widget `id` is (`BK_UI_KIND_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_kind(ui: *const BkUi, id: u32, kind: *mut u32) -> i32 {
    with(ui, |u| {
        let k = u.kind(WidgetId(id)).ok_or_else(|| err(UiError::NoSuchWidget))?;
        *out(kind, "the kind")? = c_kind(k);
        Ok(BK_OK)
    })
}

/// The text of a label, button, checkbox or text input: at most `cap` bytes to `buf` (not terminated), the full
/// length to `*len` (pass a null `buf` to ask for the length first).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_text(ui: *const BkUi, id: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let t = u.text(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        text_out(t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Changes the text of a label, button, checkbox or text input (`len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_text(ui: *mut BkUi, id: u32, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        ok(u.set_text(WidgetId(id), t))
    })
}

// ------------------------------------------------------------------ layout

/// Sets a widget's width and height rules (not the root's).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_size(ui: *mut BkUi, id: u32, width: BkUiSize, height: BkUiSize) -> i32 {
    with(ui, |u| ok(u.set_size(WidgetId(id), size(width)?, size(height)?)))
}

/// A widget's width and height rules (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_size(ui: *const BkUi, id: u32, width: *mut BkUiSize, height: *mut BkUiSize) -> i32 {
    with(ui, |u| {
        let (w, h) = u.size(WidgetId(id)).ok_or_else(|| err(UiError::NoSuchWidget))?;
        put(width, c_size(w));
        put(height, c_size(h));
        Ok(BK_OK)
    })
}

/// Sets a widget's smallest and largest size in logical pixels (0 to 1e6; a maximum may also be `INFINITY`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_min_max(
    ui: *mut BkUi,
    id: u32,
    min_w: f32,
    min_h: f32,
    max_w: f32,
    max_h: f32,
) -> i32 {
    with(ui, |u| ok(u.set_min_max(WidgetId(id), (min_w, min_h), (max_w, max_h))))
}

/// Sets the space inside a widget; null uses the theme's padding for its kind.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_padding(ui: *mut BkUi, id: u32, padding: *const BkUiEdges) -> i32 {
    with(ui, |u| ok(u.set_padding(WidgetId(id), maybe(padding).map(edges))))
}

/// Sets the space outside a widget, kept free by its container (not the root's).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_margin(ui: *mut BkUi, id: u32, margin: BkUiEdges) -> i32 {
    with(ui, |u| ok(u.set_margin(WidgetId(id), edges(margin))))
}

/// Sets the space between the children of a row, column or grid.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_gap(ui: *mut BkUi, id: u32, gap: f32) -> i32 {
    with(ui, |u| ok(u.set_gap(WidgetId(id), gap)))
}

/// Sets where a container's children go across it (`BK_UI_ALIGN_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_align(ui: *mut BkUi, id: u32, align_: u32) -> i32 {
    with(ui, |u| ok(u.set_align(WidgetId(id), align(align_)?)))
}

/// Changes a grid's column tracks (`count` of them, at least 1).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_columns(ui: *mut BkUi, id: u32, columns: *const BkUiSize, count: usize) -> i32 {
    with(ui, |u| {
        let c = sizes(columns, count)?;
        ok(u.set_columns(WidgetId(id), &c))
    })
}

/// Pins a child of an anchor box to `anchor` (`BK_UI_ANCHOR_*`), moved by (`dx`, `dy`) logical pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_anchor(ui: *mut BkUi, id: u32, anchor_: u32, dx: f32, dy: f32) -> i32 {
    with(ui, |u| ok(u.set_anchor(WidgetId(id), anchor(anchor_)?, (dx, dy))))
}

/// Shows (`visible` not 0) or hides a widget and everything under it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_visible(ui: *mut BkUi, id: u32, visible: i32) -> i32 {
    with(ui, |u| ok(u.set_visible(WidgetId(id), visible != 0)))
}

/// 1 if the widget is set visible, else 0 (also for a removed id).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_visible(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.is_visible(WidgetId(id)))))
}

/// Enables (`enabled` not 0) or disables a widget and everything under it.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_enabled(ui: *mut BkUi, id: u32, enabled: i32) -> i32 {
    with(ui, |u| ok(u.set_enabled(WidgetId(id), enabled != 0)))
}

/// 1 if the widget is set enabled, else 0 (also for a removed id).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_enabled(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.is_enabled(WidgetId(id)))))
}

/// 1 if the widget is under the pointer, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_hovered(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.is_hovered(WidgetId(id)))))
}

/// 1 if the widget is held down (or a slider dragged), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_pressed(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.is_pressed(WidgetId(id)))))
}

/// The mouse cursor shape the UI wants now (a `BK_CURSOR_*` value) to `*shape`: from a drag in progress, else the
/// widget under the pointer (its own cursor, its kind's: resize arrows over bars and edges, an I-beam over text, a hand
/// over a label's link, then an ancestor's own), else `BK_CURSOR_ARROW`. Show it with the window's `set_cursor` once a
/// frame.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_cursor(ui: *const BkUi, shape: *mut u32) -> i32 {
    with(ui, |u| {
        *out(shape, "the shape")? = u.cursor_num();
        Ok(BK_OK)
    })
}

/// The link under the pointer (0.36): the rich label to `*widget` and the link's tag to `*tag` (either may be
/// null), returning 1, or 0 when the pointer is over no link.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_hovered_link(ui: *const BkUi, widget: *mut u32, tag: *mut u64) -> i32 {
    with(ui, |u| match u.hovered_link() {
        Some((w, t)) => {
            put(widget, w.0);
            put(tag, t);
            Ok(1)
        }
        None => Ok(0),
    })
}

/// Give a widget a cursor shape of its own (a `BK_CURSOR_*` value), shown over it and its descendants that have
/// none of their own or of their kind; `BK_CURSOR_AUTO` takes it away.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_widget_cursor(ui: *mut BkUi, id: u32, shape: u32) -> i32 {
    with(ui, |u| {
        let shape = match shape {
            crate::cursor::BK_CURSOR_AUTO => None,
            s => Some(
                crate::cursor::CursorShape::try_from(s)
                    .map_err(|_| invalid("invalid value: cursor shape (a BK_CURSOR_* value, or BK_CURSOR_AUTO)"))?,
            ),
        };
        ok(u.set_widget_cursor(WidgetId(id), shape))
    })
}

/// A widget's own cursor shape to `*shape`, or `BK_CURSOR_AUTO` if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_widget_cursor(ui: *const BkUi, id: u32, shape: *mut u32) -> i32 {
    with(ui, |u| {
        *out(shape, "the shape")? =
            u.widget_cursor(WidgetId(id)).map_err(err)?.map_or(crate::cursor::BK_CURSOR_AUTO, u32::from);
        Ok(BK_OK)
    })
}

/// Runs the layout if anything changed since the last run.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_layout(ui: *mut BkUi) -> i32 {
    with(ui, |u| {
        u.layout();
        Ok(BK_OK)
    })
}

/// A widget's rectangle in physical pixels as of the last layout to `*rect`: returns 1, or 0 if it is not shown.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_rect(ui: *const BkUi, id: u32, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        let o = out(rect, "the rectangle")?;
        match u.rect(w) {
            Some(r) => {
                *o = c_rect(r);
                Ok(1)
            }
            None => {
                *o = BkUiRect::default();
                Ok(0)
            }
        }
    })
}

// ------------------------------------------------------------------ look

/// Gives one widget its own style; null goes back to the theme's style for its kind.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_style(ui: *mut BkUi, id: u32, s: *const BkUiStyle) -> i32 {
    with(ui, |u| {
        // SAFETY: as for `read`.
        let s = unsafe { s.as_ref() }.map(style);
        ok(u.set_style(WidgetId(id), s))
    })
}

/// A widget's style: its own, or the theme's for its kind.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_style(ui: *const BkUi, id: u32, s: *mut BkUiStyle) -> i32 {
    with(ui, |u| {
        let st = u.style(WidgetId(id)).ok_or_else(|| err(UiError::NoSuchWidget))?;
        *out(s, "the style")? = c_style(&st);
        Ok(BK_OK)
    })
}

/// Fills `*theme` with the default (dark) theme (its `struct_size` set first).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme_default(t: *mut BkUiTheme) -> i32 {
    run(|| {
        write_theme(t, &Theme::default())?;
        Ok(BK_OK)
    })
}

/// Sets the theme (every style and length checked).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_theme(ui: *mut BkUi, t: *const BkUiTheme) -> i32 {
    with(ui, |u| ok(u.set_theme(read_theme(t)?)))
}

/// The theme to `*theme` (its `struct_size` set first).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme(ui: *const BkUi, t: *mut BkUiTheme) -> i32 {
    with(ui, |u| {
        write_theme(t, u.theme())?;
        Ok(BK_OK)
    })
}

/// The code for a theme text error, with its message set; a parse error's line goes to `*line` (may be null).
fn theme_error(e: ThemeError, line: *mut u32) -> i32 {
    match &e {
        ThemeError::Parse { line: n, .. } => put(line, u32::try_from(*n).unwrap_or(u32::MAX)),
        ThemeError::Io(_) => return fail(BK_ERR_IO, e.to_string()),
    }
    invalid(e.to_string())
}

/// A theme argument, checked as `bk_ui_set_theme` checks it.
fn valid_theme(t: *const BkUiTheme) -> Result<Theme, i32> {
    let t = read_theme(t)?;
    t.check().map_err(err)?;
    Ok(t)
}

/// The theme as theme text (UTF-8, not zero-terminated; the format is in the C API guide): every setting in a fixed
/// order, with numbers that read back exactly. Writes at most `cap` bytes to `buf` (may be null when `cap` is 0) and
/// the full length to `*len`; call with a null buffer first to learn the length. `BK_ERR_INVALID` if the theme is
/// not valid.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme_to_text(t: *const BkUiTheme, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    run(|| {
        let th = valid_theme(t)?;
        let n = out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        *n = unsafe { copy_out(&th.to_text(), buf, cap) };
        Ok(BK_OK)
    })
}

/// Reads a theme from theme text (`len` bytes of UTF-8) into `*theme`; settings left out keep the default theme's
/// values. `BK_ERR_INVALID` if the text is wrong, with the line (from 1) written to `*line` (may be null) and the
/// problem in the message; `*theme` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme_from_text(
    text: *const c_char,
    len: usize,
    line: *mut u32,
    t: *mut BkUiTheme,
) -> i32 {
    run(|| {
        theme_out(t)?;
        let s = self::text(text, len, "theme text")?;
        write_theme(t, &Theme::from_text(s).map_err(|e| theme_error(e, line))?)?;
        Ok(BK_OK)
    })
}

/// Reads a theme from the theme text file at `path` (`len` bytes of UTF-8) into `*theme`. `BK_ERR_IO` if it cannot
/// be read, or `BK_ERR_INVALID` as for `bk_ui_theme_from_text`; `*theme` is then unchanged.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme_load(path: *const c_char, len: usize, line: *mut u32, t: *mut BkUiTheme) -> i32 {
    run(|| {
        theme_out(t)?;
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        write_theme(t, &Theme::load(&p).map_err(|e| theme_error(e, line))?)?;
        Ok(BK_OK)
    })
}

/// Writes the theme as theme text to the file at `path` (`len` bytes of UTF-8). `BK_ERR_INVALID` if the theme is
/// not valid, `BK_ERR_IO` if the file cannot be written.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_theme_save(t: *const BkUiTheme, path: *const c_char, len: usize) -> i32 {
    run(|| {
        let th = valid_theme(t)?;
        let p = crate::ffi_imaging::named_path(path, len, "path")?;
        th.save(&p).map_err(|e| theme_error(e, std::ptr::null_mut()))?;
        Ok(BK_OK)
    })
}

/// Registers a copy of a font (from `bk_font_load`; the handle stays yours) and gives its id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_register_font(ui: *mut BkUi, font: *const Font, id: *mut u32) -> i32 {
    with(ui, |u| {
        let f = crate::with_font(font, |f| f.duplicate())?;
        let o = out(id, "the font id")?;
        *o = u.register_font(f).map_err(err)?.0;
        Ok(BK_OK)
    })
}

/// Sets the font of a widget's text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_font(ui: *mut BkUi, id: u32, font: u32) -> i32 {
    with(ui, |u| ok(u.set_font(WidgetId(id), FontId(font))))
}

/// Registers a copy of a surface's pixels as an image (for image widgets and viewports) and gives its id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_register_image(ui: *mut BkUi, s: *const Surface, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(id, "the image id")?;
        *o = crate::with_surface(s, |s| u.register_image(s))?.map_err(err)?.0;
        Ok(BK_OK)
    })
}

/// Replaces a registered image's pixels with a copy of a surface's (any size).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_update_image(ui: *mut BkUi, image: u32, s: *const Surface) -> i32 {
    with(ui, |u| ok(crate::with_surface(s, |s| u.update_image(ImageId(image), s))?))
}

/// Shows another registered image in an image widget or viewport.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_image(ui: *mut BkUi, id: u32, image: u32) -> i32 {
    with(ui, |u| ok(u.set_image(WidgetId(id), ImageId(image))))
}

/// Multiplies an image widget's colours by `tint` (`0xRRGGBBAA`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_tint(ui: *mut BkUi, id: u32, tint: u32) -> i32 {
    with(ui, |u| ok(u.set_tint(WidgetId(id), rgba(tint))))
}

/// Draws registered image `image` from a GPU image on canvases of the image's own GPU context (the same size as the
/// registered image); the GPU image handle stays yours.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_gpu_image(ui: *mut BkUi, image: u32, gpu: *const crate::gpu::GpuImage) -> i32 {
    with(ui, |u| {
        let g = crate::ffi_gpu::GPU_IMAGES.with(gpu as usize, |g| g.share())?;
        ok(u.set_gpu_image(ImageId(image), g))
    })
}

// ------------------------------------------------------------------ controls

/// 1 if a checkbox is checked, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_checked(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| u.checked(WidgetId(id)).map(yes).ok_or_else(|| missing(u, id)))
}

/// Checks (`checked` not 0) or unchecks a checkbox (no event is queued).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_checked(ui: *mut BkUi, id: u32, checked: i32) -> i32 {
    with(ui, |u| ok(u.set_checked(WidgetId(id), checked != 0)))
}

/// A slider's value.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_value(ui: *const BkUi, id: u32, value: *mut f32) -> i32 {
    with(ui, |u| {
        let v = u.value(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(value, "the value")? = v;
        Ok(BK_OK)
    })
}

/// Sets a slider's value (finite; limited to the range and moved onto the step; no event is queued).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_value(ui: *mut BkUi, id: u32, value: f32) -> i32 {
    with(ui, |u| ok(u.set_value(WidgetId(id), value)))
}

/// A slider's range (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_slider_range(ui: *const BkUi, id: u32, min: *mut f32, max: *mut f32) -> i32 {
    with(ui, |u| {
        let (lo, hi) = u.slider_range(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        put(min, lo);
        put(max, hi);
        Ok(BK_OK)
    })
}

/// Makes a slider's values `min + k * step` (`*step` above 0, finite), or any value in its range with null.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_slider_step(ui: *mut BkUi, id: u32, step: *const f32) -> i32 {
    with(ui, |u| ok(u.set_slider_step(WidgetId(id), maybe(step))))
}

/// A slider's step to `*step`: returns 1, or 0 (and writes 0) if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_slider_step(ui: *const BkUi, id: u32, step: *mut f32) -> i32 {
    with(ui, |u| {
        u.slider_range(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        let o = out(step, "the step")?;
        let s = u.slider_step(WidgetId(id));
        *o = s.unwrap_or(0.0);
        Ok(yes(s.is_some()))
    })
}

/// Where a text input's or text area's caret is: a byte offset into its text (0.36: bytes, as the text engine
/// counts; before, characters).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_caret(ui: *const BkUi, id: u32, caret: *mut usize) -> i32 {
    with(ui, |u| {
        let c = u.caret(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        *out(caret, "the caret")? = c;
        Ok(BK_OK)
    })
}

/// Makes Tab in a text input queue `BK_UI_EVENT_COMPLETE` instead of moving the focus on (`on` 1), or not (0):
/// for completing what was typed, as a path field does. Shift+Tab still moves back.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_tab_completes(ui: *mut BkUi, id: u32, on: i32) -> i32 {
    with(ui, |u| ok(u.set_tab_completes(WidgetId(id), on != 0)))
}

/// Whether Tab in a text input queues `BK_UI_EVENT_COMPLETE`: 1 or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_tab_completes(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(i32::from(u.tab_completes(WidgetId(id)))))
}

/// Limits a text input or text area to `*max` characters (longer text is cut at once), or lifts the limit with null.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_max_chars(ui: *mut BkUi, id: u32, max: *const usize) -> i32 {
    with(ui, |u| ok(u.set_max_chars(WidgetId(id), maybe(max))))
}

/// A text input's or text area's character limit to `*max`: returns 1, or 0 (and writes 0) if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_max_chars(ui: *const BkUi, id: u32, max: *mut usize) -> i32 {
    with(ui, |u| {
        u.caret(WidgetId(id)).ok_or_else(|| missing(u, id))?;
        let o = out(max, "the limit")?;
        let m = u.max_chars(WidgetId(id));
        *o = m.unwrap_or(0);
        Ok(yes(m.is_some()))
    })
}

/// Types `len` bytes of UTF-8 text into the focused text input or text area, replacing its selection (a text area
/// keeps line breaks, other control characters are dropped), or finds a row with it in a focused list, tree, table
/// or grid (type-ahead): 1 if either took it (so the game should not take the text), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_type_text(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        Ok(yes(u.type_text(t)))
    })
}

/// Where physical pixel (`x`, `y`) falls in a viewport's image, in image pixels: returns 1, or 0 if it is outside
/// the viewport's visible content (or the viewport is hidden).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_viewport_point(
    ui: *const BkUi,
    id: u32,
    x: i32,
    y: i32,
    image_x: *mut f32,
    image_y: *mut f32,
) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        if u.kind(w) != Some(WidgetKind::Viewport) {
            return Err(err(UiError::WrongKind));
        }
        let p = u.viewport_point(w, x, y);
        put(image_x, p.map_or(0.0, |p| p.0));
        put(image_y, p.map_or(0.0, |p| p.1));
        Ok(yes(p.is_some()))
    })
}

// ------------------------------------------------------------------ focus and keys

/// Focuses a shown, enabled button, checkbox, slider, text input or viewport.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_focus(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| ok(u.focus(WidgetId(id))))
}

/// The focused widget to `*id`: returns 1, or 0 (and writes 0) if nothing has focus.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_focused(ui: *const BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(id, "the focused id")?;
        let f = u.focused();
        *o = f.map_or(0, |f| f.0);
        Ok(yes(f.is_some()))
    })
}

/// Takes focus away from any widget.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_clear_focus(ui: *mut BkUi) -> i32 {
    with(ui, |u| {
        u.clear_focus();
        Ok(BK_OK)
    })
}

/// Turns keyboard navigation (Tab, the arrows, Enter and Space) on (`on` not 0, the default) or off.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_key_nav(ui: *mut BkUi, on: i32) -> i32 {
    with(ui, |u| {
        u.set_key_nav(on != 0);
        Ok(BK_OK)
    })
}

/// 1 if keyboard navigation is on, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_key_nav(ui: *const BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.key_nav())))
}

/// A key (`BK_K_*`) went down (`down` not 0) or up, with modifiers `mods` (`BK_UI_MOD_*` bits): 1 if the UI
/// consumed it (the game should skip it), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_key(ui: *mut BkUi, code: i32, down: i32, mods: u32) -> i32 {
    with(ui, |u| {
        let m = u8::try_from(mods)
            .ok()
            .and_then(Mods::from_bits)
            .ok_or_else(|| invalid(format!("{mods:#x} is not a set of BK_UI_MOD_* bits")))?;
        Ok(yes(u.key(code, down != 0, m)))
    })
}

/// Moves focus and presses widgets from the app's actions (read as of their last update): 1 if any of `nav`'s
/// actions was pressed, else 0. Every id in `nav` must be an action of `actions`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_handle_actions(
    ui: *mut BkUi,
    actions: *const crate::BkActions,
    nav: *const BkUiNav,
) -> i32 {
    with(ui, |u| {
        let n = *read(nav, "nav")?;
        let a = crate::ffi_actions::find(actions)?;
        let a = lock(&a);
        let id = |i| crate::ffi_actions::action(&a, i);
        let nav = UiNav {
            up: id(n.up)?,
            down: id(n.down)?,
            left: id(n.left)?,
            right: id(n.right)?,
            accept: id(n.accept)?,
            back: id(n.back)?,
        };
        Ok(yes(u.handle_actions(&a, &nav)))
    })
}

// ------------------------------------------------------------------ pointer and events

/// The pointer moved to physical pixel (`x`, `y`): 1 if the UI consumed it, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_pointer_moved(ui: *mut BkUi, x: i32, y: i32) -> i32 {
    with(ui, |u| Ok(yes(u.pointer_moved(x, y))))
}

/// Mouse button `button` (1 left, 2 middle, 3 right) went down (`down` not 0) or up at (`x`, `y`): 1 if the UI
/// consumed it, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_pointer_button(ui: *mut BkUi, button: i32, down: i32, x: i32, y: i32) -> i32 {
    with(ui, |u| Ok(yes(u.pointer_button(button, down != 0, x, y))))
}

/// The pointer left the window (nothing is hovered or held any more).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_pointer_left(ui: *mut BkUi) -> i32 {
    with(ui, |u| {
        u.pointer_left();
        Ok(BK_OK)
    })
}

/// Takes a window event into account (pointer, wheel, leaving, focus, keys and typed text): 1 if the UI consumed it
/// (the game should skip it), else 0.
#[cfg(feature = "window")]
#[no_mangle]
pub unsafe extern "C" fn bk_ui_handle_event(ui: *mut BkUi, event: *const crate::InputEvent) -> i32 {
    with(ui, |u| Ok(yes(u.handle_event(read(event, "event")?))))
}

/// The next event, oldest first, to `*event`: returns 1, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_poll(ui: *mut BkUi, event: *mut BkUiEvent) -> i32 {
    with(ui, |u| {
        let o = out(event, "the event")?;
        match u.poll() {
            Some(e) => {
                *o = c_event(e);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// 1 if the widget was clicked this frame (since the last draw), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_clicked(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.clicked(WidgetId(id)))))
}

/// 1 if the text input was submitted (Enter, or the accept action) this frame (since the last draw), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_submitted(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.submitted(WidgetId(id)))))
}

// ------------------------------------------------------------------ immediate style

/// Starts an immediate-style frame building into the container `panel`; see docs/c-api.md, "Immediate style".
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin(ui: *mut BkUi, panel: u32) -> i32 {
    with(ui, |u| ok(u.imm_begin(WidgetId(panel))))
}

/// Finishes the immediate-style frame: closes open scopes, removes widgets not called this frame, orders the rest.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_end(ui: *mut BkUi) -> i32 {
    with(ui, |u| ok(u.imm_end()))
}

/// 1 if an immediate-style frame is open, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_active(ui: *const BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.imm_active())))
}

/// Gives the next immediate call the id `len` bytes of UTF-8 at `s` instead of its place in the call order.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_id(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "id")?;
        ok(u.imm_id(t))
    })
}

/// The widget of the last immediate call this frame to `*id` (0 before the first).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_last(ui: *const BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        *out(id, "the widget id")? = u.imm_last().map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// 1 if the last immediate call made its widget (its first frame), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_created(ui: *const BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.imm_created())))
}

/// An immediate label showing `len` bytes of UTF-8; its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_label(ui: *mut BkUi, s: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        put(id, u.imm_label(t).map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// An immediate button: 1 if it was clicked this frame, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_button(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        Ok(yes(u.imm_button(t).map_err(err)?))
    })
}

/// An immediate image widget showing registered image `image`; its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_image(ui: *mut BkUi, image: u32, id: *mut u32) -> i32 {
    with(ui, |u| {
        put(id, u.imm_image(ImageId(image)).map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// An immediate checkbox showing `*checked` (0 or not 0). 1 if the user toggled it since the last call (the new
/// state, 0 or 1, is written to `*checked`), else 0 (a changed `*checked` is shown instead).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_checkbox(ui: *mut BkUi, s: *const c_char, len: usize, checked: *mut i32) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        let c = out(checked, "the checked state")?;
        let mut v = *c != 0;
        let changed = u.imm_checkbox(t, &mut v).map_err(err)?;
        if changed {
            *c = yes(v);
        }
        Ok(yes(changed))
    })
}

/// An immediate slider over `min..=max` showing `*value`. 1 if the user moved it since the last call (the new value
/// is written to `*value`), else 0 (a changed `*value` is shown instead).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_slider(ui: *mut BkUi, min: f32, max: f32, value: *mut f32) -> i32 {
    with(ui, |u| {
        let v = out(value, "the value")?;
        Ok(yes(u.imm_slider(min, max, v).map_err(err)?))
    })
}

/// An immediate text input showing `len` bytes of UTF-8. 1 if the user edited it since the last call (read the new
/// text with `bk_ui_text` on `bk_ui_imm_last`), else 0 (a changed text is shown instead).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_text_input(ui: *mut BkUi, s: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let mut t = text(s, len, "text")?.to_string();
        Ok(yes(u.imm_text_input(&mut t).map_err(err)?))
    })
}

/// Opens an immediate row scope (closed by `bk_ui_imm_end_scope`); its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_row(ui: *mut BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        put(id, u.imm_begin_row().map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Opens an immediate column scope; its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_column(ui: *mut BkUi, id: *mut u32) -> i32 {
    with(ui, |u| {
        put(id, u.imm_begin_column().map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Opens an immediate grid scope with `count` column tracks; its widget id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_begin_grid(
    ui: *mut BkUi,
    columns: *const BkUiSize,
    count: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let c = sizes(columns, count)?;
        put(id, u.imm_begin_grid(&c).map_err(err)?.0);
        Ok(BK_OK)
    })
}

/// Closes the immediate scope opened last (not the panel: that is `bk_ui_imm_end`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_imm_end_scope(ui: *mut BkUi) -> i32 {
    with(ui, |u| ok(u.imm_end_scope()))
}

// ------------------------------------------------------------------ drawing

/// Draws the UI onto a surface (within its clip rectangle). Ends the frame.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw(ui: *mut BkUi, dst: *mut Surface) -> i32 {
    with(ui, |u| {
        crate::with_surface(dst, |s| u.draw(s))?;
        Ok(BK_OK)
    })
}

/// Draws the UI onto a GPU canvas (the same pixels as `bk_ui_draw`, within 2 per channel). Ends the frame.
#[cfg(feature = "gpu")]
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_canvas(ui: *mut BkUi, dst: *mut crate::gpu::Canvas) -> i32 {
    with(ui, |u| {
        crate::ffi_gpu::with_canvas(dst, |c| u.draw_canvas(c))?;
        Ok(BK_OK)
    })
}

/// Builds the draw list (for your own renderer) and copies it as `(arr, cap, *count)`. Ends the frame. If `cap` was
/// too small, `bk_ui_last_draw_list` copies the same list again without ending another frame.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_list(ui: *mut BkUi, arr: *mut BkUiDrawCmd, cap: usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let cmds = c_cmds(u.draw_list());
        list(&cmds, arr, cap, count)
    })
}

/// The draw list as last built (by `bk_ui_draw_list`, `bk_ui_draw` or `bk_ui_draw_canvas`), without ending the frame.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_last_draw_list(
    ui: *const BkUi,
    arr: *mut BkUiDrawCmd,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(ui, |u| {
        let cmds = c_cmds(u.last_draw_list());
        list(&cmds, arr, cap, count)
    })
}

/// The text of command `index` of the last built draw list (a `BK_UI_DRAW_TEXT` or a `BK_UI_DRAW_LAYOUT` line): at
/// most `cap` bytes to `buf`, the full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_draw_text(
    ui: *const BkUi,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        match c_text(u.last_draw_list(), index) {
            Ok(Some(text)) => {
                text_out(text, buf, cap, len);
                Ok(BK_OK)
            }
            Ok(None) => Err(invalid(format!("draw command {index} is not text"))),
            Err(()) => Err(invalid(format!("the draw list has no command {index}"))),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wrapping label's lines come to C one command each, with their text, and the commands after them keep
    /// their texts by index (0.35; written before C could set wrapping, so this builds the list in Rust).
    #[test]
    fn laid_out_text_comes_line_by_line() {
        let mut ui = Ui::new(200, 120);
        let a = ui.add_label(ui.root(), "A label long enough to wrap onto lines\nand a hard break").unwrap();
        ui.set_wrap_width(a, Some(90.0)).unwrap();
        ui.add_button(ui.root(), "Go").unwrap();
        let cmds = ui.draw_list().to_vec();
        let c = c_cmds(&cmds);
        let lines: Vec<(usize, &BkUiDrawCmd)> =
            c.iter().enumerate().filter(|(_, c)| c.kind == BK_UI_DRAW_LAYOUT).collect();
        assert!(lines.len() >= 3, "{lines:?}");
        assert!(lines.windows(2).all(|w| w[1].1.y > w[0].1.y), "one under another");
        let px = ui.theme().label.text_px;
        assert!(lines.iter().all(|(_, c)| c.font == 1 && c.px == px));
        let texts: Vec<&str> = lines.iter().map(|(i, _)| c_text(&cmds, *i).unwrap().unwrap()).collect();
        assert_eq!(texts.concat(), "A label long enough to wrap onto linesand a hard break");
        assert!(lines.iter().zip(&texts).all(|((_, c), t)| c.text_len == t.len()));
        let go = c.iter().position(|c| c.kind == BK_UI_DRAW_TEXT).unwrap();
        assert_eq!(c_text(&cmds, go), Ok(Some("Go")));
        assert!(go > lines.last().unwrap().0);
        if let Some(r) = c.iter().position(|c| c.kind == BK_UI_DRAW_RECT) {
            assert_eq!(c_text(&cmds, r), Ok(None));
        }
        assert_eq!(c_text(&cmds, c.len()), Err(()));
    }
}
