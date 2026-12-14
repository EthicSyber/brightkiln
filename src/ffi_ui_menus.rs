//! C interface to the UI's commands, menus, context menus and shortcuts (see `ui/menus.rs` and `ui/shortcuts.rs` for
//! how they behave; the conventions are those of `ffi_ui.rs`). Commands are `uint32_t` ids from 1; a shortcut is
//! given as its text (`"primary+shift+s"`), and a scope as a widget id, 0 meaning global.

use crate::ffi_collide::{fail, invalid, list, out, put, yes};
use crate::ffi_tiles::text;
use crate::ffi_ui::{c_rect, err, live, missing, new_id, ok, text_out, with, BkUi, BkUiRect};
use crate::ui::{Chord, CommandCheck, CommandId, ImageId, Platform, Scope, Ui, WidgetId};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;

/// `bk_ui_set_platform`: macOS conventions (primary is Cmd; F10 or Ctrl+F2 reach the menu bar).
pub const BK_UI_PLATFORM_MAC: u32 = 0;
/// Windows, Linux and the rest (primary is Ctrl; F10 or a tap of Alt reach the menu bar; Alt+letter mnemonics).
pub const BK_UI_PLATFORM_OTHER: u32 = 1;

/// `bk_ui_command_set_check`: a plain command.
pub const BK_UI_CHECK_NONE: u32 = 0;
/// A checkable command (running it flips it).
pub const BK_UI_CHECK_CHECK: u32 = 1;
/// One of a radio group (`group`): running it checks it and unchecks the others.
pub const BK_UI_CHECK_RADIO: u32 = 2;

fn cmd(u: &Ui, id: u32) -> Result<CommandId, i32> {
    let c = CommandId(id);
    u.command_enabled(c).map_err(err)?;
    Ok(c)
}

fn chord(s: *const c_char, len: usize) -> Result<Chord, i32> {
    Chord::parse(text(s, len, "shortcut text")?).map_err(|e| invalid(e.to_string()))
}

pub(crate) fn scope(u: &Ui, w: u32) -> Result<Scope, i32> {
    Ok(if w == 0 { Scope::Global } else { Scope::Widget(live(u, w)?) })
}

/// A text argument that may be null (none).
fn opt_text<'a>(s: *const c_char, len: usize, what: &str) -> Result<Option<&'a str>, i32> {
    if s.is_null() {
        return Ok(None);
    }
    text(s, len, what).map(Some)
}

// ------------------------------------------------------------------ commands

/// Adds a command, enabled and plain, named by `len` bytes of UTF-8 (null for an unnamed one; a name is 1 to 64
/// ASCII letters, digits, `.`, `_` or `-`, unique), and gives its id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_add(ui: *mut BkUi, name: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(id, "the command id")?;
        let n = opt_text(name, len, "command name")?;
        *o = u.add_command(n).map_err(err)?.0;
        Ok(BK_OK)
    })
}

/// Finds the command named by `len` bytes of UTF-8: 1 with its id in `*id`, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_find(ui: *const BkUi, name: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(id, "the command id")?;
        let n = text(name, len, "command name")?;
        Ok(match u.command(n) {
            Some(c) => {
                *o = c.0;
                1
            }
            None => 0,
        })
    })
}

/// A command's name (UTF-8, not zero-terminated; empty for an unnamed one), as `bk_ui_text` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_name(
    ui: *const BkUi,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let c = cmd(u, id)?;
        text_out(u.command_name(c).unwrap_or(""), buf, cap, len);
        Ok(BK_OK)
    })
}

/// How many commands there are (their ids run from 1 to it).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_count(ui: *const BkUi, count: *mut u32) -> i32 {
    with(ui, |u| {
        *out(count, "the count")? = u.command_count() as u32;
        Ok(BK_OK)
    })
}

/// Enables (1) or disables (0) a command: its items grey out and its shortcuts do nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_set_enabled(ui: *mut BkUi, id: u32, on: u32) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        ok(u.set_command_enabled(c, on != 0))
    })
}

/// 1 if the command is enabled, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_enabled(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.command_enabled(cmd(u, id)?).map_err(err)?)))
}

/// Makes a command plain (`BK_UI_CHECK_NONE`), checkable (`BK_UI_CHECK_CHECK`) or one of radio group `group`
/// (`BK_UI_CHECK_RADIO`), unchecked.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_set_check(ui: *mut BkUi, id: u32, kind: u32, group: u32) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        let k = match kind {
            BK_UI_CHECK_NONE => CommandCheck::None,
            BK_UI_CHECK_CHECK => CommandCheck::Check,
            BK_UI_CHECK_RADIO => CommandCheck::Radio(group),
            _ => return Err(invalid(format!("{kind} is not a BK_UI_CHECK_* value"))),
        };
        ok(u.set_command_check(c, k))
    })
}

/// A command's kind (`BK_UI_CHECK_*`) and radio group (0 for the other kinds); either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_check(ui: *const BkUi, id: u32, kind: *mut u32, group: *mut u32) -> i32 {
    with(ui, |u| {
        let (k, g) = match u.command_check(cmd(u, id)?).map_err(err)? {
            CommandCheck::None => (BK_UI_CHECK_NONE, 0),
            CommandCheck::Check => (BK_UI_CHECK_CHECK, 0),
            CommandCheck::Radio(g) => (BK_UI_CHECK_RADIO, g),
        };
        put(kind, k);
        put(group, g);
        Ok(BK_OK)
    })
}

/// Checks (1) or unchecks (0) a checkable command (checking a radio one unchecks its group's others).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_set_checked(ui: *mut BkUi, id: u32, on: u32) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        ok(u.set_command_checked(c, on != 0))
    })
}

/// 1 if the command is checked, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_command_checked(ui: *const BkUi, id: u32) -> i32 {
    with(ui, |u| Ok(yes(u.command_checked(cmd(u, id)?).map_err(err)?)))
}

/// Sets the keyboard conventions (`BK_UI_PLATFORM_*`; by default those of the platform the library was built for).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_platform(ui: *mut BkUi, platform: u32) -> i32 {
    with(ui, |u| {
        let p = match platform {
            BK_UI_PLATFORM_MAC => Platform::Mac,
            BK_UI_PLATFORM_OTHER => Platform::Other,
            _ => return Err(invalid(format!("{platform} is not a BK_UI_PLATFORM_* value"))),
        };
        u.set_platform(p);
        Ok(BK_OK)
    })
}

/// The keyboard conventions followed (`BK_UI_PLATFORM_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_platform(ui: *const BkUi, platform: *mut u32) -> i32 {
    with(ui, |u| {
        *out(platform, "the platform")? = match u.platform() {
            Platform::Mac => BK_UI_PLATFORM_MAC,
            Platform::Other => BK_UI_PLATFORM_OTHER,
        };
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ shortcuts

/// Binds a shortcut (its text, `len` bytes: `"primary+s"`, `"ctrl+shift+z"`, `"f5"`) to a command in a scope (a
/// widget, 0 for global). `BK_ERR_INVALID` if the text is wrong or the keys are already bound in that scope on either
/// platform (the message names the other command).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_bind(
    ui: *mut BkUi,
    id: u32,
    chord_text: *const c_char,
    len: usize,
    scope_widget: u32,
) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        let k = chord(chord_text, len)?;
        let s = scope(u, scope_widget)?;
        ok(u.bind_shortcut(c, k, s))
    })
}

/// Removes a shortcut from a command: 1 if it had it, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_unbind(
    ui: *mut BkUi,
    id: u32,
    chord_text: *const c_char,
    len: usize,
    scope_widget: u32,
) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        let k = chord(chord_text, len)?;
        let s = scope(u, scope_widget)?;
        Ok(yes(u.unbind_shortcut(c, k, s).map_err(err)?))
    })
}

/// Removes every shortcut of a command.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_clear(ui: *mut BkUi, id: u32) -> i32 {
    with(ui, |u| {
        let c = cmd(u, id)?;
        ok(u.clear_shortcuts(c))
    })
}

/// How many shortcuts a command has.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_count(ui: *const BkUi, id: u32, count: *mut u32) -> i32 {
    with(ui, |u| {
        *out(count, "the count")? = u.shortcuts(cmd(u, id)?).map_err(err)?.len() as u32;
        Ok(BK_OK)
    })
}

/// Shortcut `index` of a command (in the order bound): its text as `bk_ui_text` gives text, and its scope's widget
/// (0 for global) in `*scope_widget` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_get(
    ui: *const BkUi,
    id: u32,
    index: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
    scope_widget: *mut u32,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let list = u.shortcuts(cmd(u, id)?).map_err(err)?;
        let (k, s) = list.get(index as usize).ok_or_else(|| invalid(format!("the command has no shortcut {index}")))?;
        text_out(&k.to_string(), buf, cap, len);
        put(
            scope_widget,
            match s {
                Scope::Global => 0,
                Scope::Widget(w) => w.0,
            },
        );
        Ok(BK_OK)
    })
}

/// How a menu shows a shortcut (its text, `len` bytes) on this Ui's platform: "Ctrl+S", or "Cmd+S" on a Mac.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcut_label(
    ui: *const BkUi,
    chord_text: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(out_len, "the length")?;
        let k = chord(chord_text, len)?;
        text_out(&u.shortcut_label(k), buf, cap, out_len);
        Ok(BK_OK)
    })
}

/// Names a widget's scope for the shortcuts text (`len` bytes; null takes the name away).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_scope_name(ui: *mut BkUi, widget: u32, name: *const c_char, len: usize) -> i32 {
    with(ui, |u| {
        let n = opt_text(name, len, "scope name")?;
        ok(u.set_scope_name(WidgetId(widget), n))
    })
}

/// A widget's scope name, as `bk_ui_text` gives text (empty if it has none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_scope_name(
    ui: *const BkUi,
    widget: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        let w = live(u, widget)?;
        text_out(u.scope_name(w).unwrap_or(""), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The shortcuts of every named command as shortcuts text (the format is in the C API guide), as `bk_ui_text` gives
/// text.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_shortcuts_text(ui: *const BkUi, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(ui, |u| {
        out(len, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        text_out(&u.shortcuts_text(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads shortcuts text (`len` bytes of UTF-8): every command it lists gets exactly the shortcuts it gives.
/// `BK_ERR_INVALID` if the text is wrong, with the line (from 1; 0 for the text as a whole) in `*line` (may be null)
/// and the problem in the message; nothing changes then.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_shortcuts_text(ui: *mut BkUi, s: *const c_char, len: usize, line: *mut u32) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "shortcuts text")?;
        u.set_shortcuts_text(t).map_err(|e| {
            put(line, u32::try_from(e.line).unwrap_or(u32::MAX));
            invalid(e.to_string())
        })?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ menus

/// Adds a menu bar (a row of menu titles) as the last child of `parent`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_menu_bar(ui: *mut BkUi, parent: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_menu_bar(WidgetId(parent)), id))
}

/// Adds a menu titled by `len` bytes of UTF-8 (`&` marks the mnemonic): to a menu bar, to a menu (a submenu), or to
/// another container (a menu to open as a context menu). Menus show only while open.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_menu(
    ui: *mut BkUi,
    parent: u32,
    title: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(title, len, "title")?;
        new_id(u.add_menu(WidgetId(parent), t), id)
    })
}

/// Adds an item to a menu: its text (`len` bytes; `&` marks the mnemonic) and the command it runs (0 for a new
/// unnamed one; read it with `bk_ui_menu_item_command`).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_menu_item(
    ui: *mut BkUi,
    menu: u32,
    s: *const c_char,
    len: usize,
    command: u32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(s, len, "text")?;
        let c = if command == 0 { None } else { Some(cmd(u, command)?) };
        new_id(u.add_menu_item(WidgetId(menu), t, c), id)
    })
}

/// Adds a separator line to a menu.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_menu_separator(ui: *mut BkUi, menu: u32, id: *mut u32) -> i32 {
    with(ui, |u| new_id(u.add_menu_separator(WidgetId(menu)), id))
}

/// The command a menu item runs.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_item_command(ui: *const BkUi, item: u32, command: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(command, "the command id")?;
        *o = u.menu_item_command(WidgetId(item)).ok_or_else(|| missing(u, item))?.0;
        Ok(BK_OK)
    })
}

/// Shows a registered image before a menu item's text (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_menu_icon(ui: *mut BkUi, item: u32, image: u32) -> i32 {
    with(ui, |u| ok(u.set_menu_icon(WidgetId(item), (image != 0).then_some(ImageId(image)))))
}

/// A menu item's icon (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_icon(ui: *const BkUi, item: u32, image: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(image, "the image id")?;
        if u.menu_item_command(WidgetId(item)).is_none() {
            return Err(missing(u, item));
        }
        *o = u.menu_icon(WidgetId(item)).map_or(0, |i| i.0);
        Ok(BK_OK)
    })
}

/// Opens `menu` as the context menu of `widget` and what it holds (right click, the Menu key, Shift+F10); 0 takes it
/// away.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_context_menu(ui: *mut BkUi, widget: u32, menu: u32) -> i32 {
    with(ui, |u| ok(u.set_context_menu(WidgetId(widget), (menu != 0).then_some(WidgetId(menu)))))
}

/// The context menu set on `widget` itself (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_context_menu(ui: *const BkUi, widget: u32, menu: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(menu, "the menu id")?;
        let w = live(u, widget)?;
        *o = u.context_menu(w).map_or(0, |m| m.0);
        Ok(BK_OK)
    })
}

/// Opens a menu with its corner at (x, y) in physical pixels (moved to stay inside the viewport), closing any open
/// one. Queues nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_open_menu(ui: *mut BkUi, menu: u32, x: i32, y: i32) -> i32 {
    with(ui, |u| ok(u.open_menu(WidgetId(menu), x, y)))
}

/// Closes every open menu. Queues nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_close_menus(ui: *mut BkUi) -> i32 {
    with(ui, |u| {
        u.close_menus();
        Ok(BK_OK)
    })
}

/// The open menus, outermost first, as `(arr, cap, *count)`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_open_menus(ui: *const BkUi, arr: *mut u32, cap: usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let ids: Vec<u32> = u.open_menus().iter().map(|w| w.0).collect();
        list(&ids, arr, cap, count)
    })
}

/// The widget an open context menu was opened on (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_target(ui: *const BkUi, menu: u32, widget: *mut u32) -> i32 {
    with(ui, |u| {
        *out(widget, "the widget id")? = u.menu_target(WidgetId(menu)).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// The highlighted row of the innermost open menu (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_highlight(ui: *const BkUi, widget: *mut u32) -> i32 {
    with(ui, |u| {
        *out(widget, "the widget id")? = u.menu_highlight().map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// 1 if menus hold the keyboard (one is open, or a menu bar was reached from the keyboard), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menus_active(ui: *const BkUi) -> i32 {
    with(ui, |u| Ok(yes(u.menus_active())))
}

/// Where a menu bar's menu has its title, in physical pixels: 1 with it in `*rect`, or 0 if the menu is not in a
/// shown bar.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_title_rect(ui: *const BkUi, menu: u32, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let o = out(rect, "the rectangle")?;
        live(u, menu)?;
        Ok(match u.menu_title_rect(WidgetId(menu)) {
            Some(r) => {
                *o = c_rect(r);
                1
            }
            None => 0,
        })
    })
}

/// Where an open menu is, in physical pixels: 1 with it in `*rect`, or 0 if it is not open.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_popup_rect(ui: *const BkUi, menu: u32, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let o = out(rect, "the rectangle")?;
        live(u, menu)?;
        Ok(match u.menu_popup_rect(WidgetId(menu)) {
            Some(r) => {
                *o = c_rect(r);
                1
            }
            None => 0,
        })
    })
}

/// Where a row of an open menu is, in physical pixels: 1 with it in `*rect`, or 0 if it does not show.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_menu_row_rect(ui: *const BkUi, row: u32, rect: *mut BkUiRect) -> i32 {
    with(ui, |u| {
        let o = out(rect, "the rectangle")?;
        live(u, row)?;
        Ok(match u.menu_row_rect(WidgetId(row)) {
            Some(r) => {
                *o = c_rect(r);
                1
            }
            None => 0,
        })
    })
}
