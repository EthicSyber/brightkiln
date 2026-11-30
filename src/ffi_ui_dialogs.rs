//! C interface to the UI's modal dialogs (see `ui/dialogs.rs` for how they behave; the conventions are those of `ffi_ui.rs`). A dialog's result reaches the app as a
//! `BK_UI_EVENT_DIALOG_CLOSED` event (or `BK_UI_EVENT_DIALOG_RESPONSE` while it holds) with the result in `data`.

use crate::ffi_collide::{invalid, list, out, yes};
use crate::ffi_tiles::text;
use crate::ffi_ui::{live, new_id, ok, with, BkUi};
use crate::ui::{Buttons, WidgetId};
use crate::BK_OK;
use std::os::raw::c_char;

/// `bk_ui_question_dialog`: an OK button.
pub const BK_UI_BUTTONS_OK: u32 = 0;
/// OK and Cancel.
pub const BK_UI_BUTTONS_OK_CANCEL: u32 = 1;
/// Yes and No.
pub const BK_UI_BUTTONS_YES_NO: u32 = 2;
/// Yes, No and Cancel.
pub const BK_UI_BUTTONS_YES_NO_CANCEL: u32 = 3;

/// The result of a built-in dialog's OK button.
pub const BK_UI_ANSWER_OK: u32 = 1;
/// Cancel.
pub const BK_UI_ANSWER_CANCEL: u32 = 2;
/// Yes.
pub const BK_UI_ANSWER_YES: u32 = 3;
/// No.
pub const BK_UI_ANSWER_NO: u32 = 4;

fn buttons(b: u32) -> Result<Buttons, i32> {
    Ok(match b {
        BK_UI_BUTTONS_OK => Buttons::Ok,
        BK_UI_BUTTONS_OK_CANCEL => Buttons::OkCancel,
        BK_UI_BUTTONS_YES_NO => Buttons::YesNo,
        BK_UI_BUTTONS_YES_NO_CANCEL => Buttons::YesNoCancel,
        _ => return Err(invalid(format!("{b} is not a BK_UI_BUTTONS_* value"))),
    })
}

/// A dialog id (`BK_ERR_HANDLE`-free errors: a removed widget fails as `bk_ui_*` calls do).
fn dialog(u: &crate::ui::Ui, d: u32) -> Result<WidgetId, i32> {
    let w = live(u, d)?;
    u.dialog_body(w).ok_or_else(|| invalid(format!("widget {d} is not a dialog")))?;
    Ok(w)
}

// ------------------------------------------------------------------ dialogs

/// Makes a dialog titled by `len` bytes of UTF-8, closed (open it with `bk_ui_open_dialog`); fill its body
/// (`bk_ui_dialog_body`) and give it buttons (`bk_ui_add_dialog_button`). It stays until removed.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_dialog(ui: *mut BkUi, title: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(ui, |u| {
        let t = text(title, len, "dialog title")?;
        new_id(u.add_dialog(t), id)
    })
}

/// The scroll box holding a dialog's own widgets (add yours to it).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_body(ui: *const BkUi, dialog_id: u32, body: *mut u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        *out(body, "the body id")? = u.dialog_body(d).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// The row holding a dialog's buttons.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_button_row(ui: *const BkUi, dialog_id: u32, row: *mut u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        *out(row, "the row id")? = u.dialog_button_row(d).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// Adds a button labelled by `len` bytes of UTF-8 to a dialog's row, answering `result` (it closes the dialog with
/// that result, or queues `BK_UI_EVENT_DIALOG_RESPONSE` while the dialog holds), and gives its id.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_dialog_button(
    ui: *mut BkUi,
    dialog_id: u32,
    label: *const c_char,
    len: usize,
    result: u32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(label, len, "button text")?;
        new_id(u.add_dialog_button(WidgetId(dialog_id), t, result), id)
    })
}

/// The result a dialog button answers: 1 with it in `*result`, or 0 if the widget is not a dialog button.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_button_result(ui: *const BkUi, button: u32, result: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(result, "the result")?;
        live(u, button)?;
        Ok(match u.dialog_button_result(WidgetId(button)) {
            Some(r) => {
                *o = r;
                1
            }
            None => 0,
        })
    })
}

/// Sets the button Enter presses (0: none); it must be one of the dialog's buttons.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_dialog_default(ui: *mut BkUi, dialog_id: u32, button: u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        ok(u.set_dialog_default(d, (button != 0).then_some(WidgetId(button))))
    })
}

/// The button Enter presses (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_default(ui: *const BkUi, dialog_id: u32, button: *mut u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        *out(button, "the button id")? = u.dialog_default(d).map_or(0, |w| w.0);
        Ok(BK_OK)
    })
}

/// Sets the result Escape answers (`on` 1), or makes Escape do nothing (`on` 0, the default for your own dialogs).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_dialog_cancel(ui: *mut BkUi, dialog_id: u32, on: u32, result: u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        ok(u.set_dialog_cancel(d, (on != 0).then_some(result)))
    })
}

/// The result Escape answers: 1 with it in `*result`, or 0 if Escape does nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_cancel(ui: *const BkUi, dialog_id: u32, result: *mut u32) -> i32 {
    with(ui, |u| {
        let o = out(result, "the result")?;
        let d = dialog(u, dialog_id)?;
        Ok(match u.dialog_cancel(d) {
            Some(r) => {
                *o = r;
                1
            }
            None => 0,
        })
    })
}

/// Makes a dialog hold (`on` 1): its buttons, Enter and Escape queue `BK_UI_EVENT_DIALOG_RESPONSE` and leave it
/// open until `bk_ui_close_dialog`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_dialog_hold(ui: *mut BkUi, dialog_id: u32, on: u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        ok(u.set_dialog_hold(d, on != 0))
    })
}

/// 1 if a dialog holds, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialog_hold(ui: *const BkUi, dialog_id: u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        Ok(yes(u.dialog_hold(d)))
    })
}

/// Opens a dialog on top of any open ones (centred; it takes the keyboard and pointer until it closes). Opening an
/// open dialog does nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_open_dialog(ui: *mut BkUi, dialog_id: u32) -> i32 {
    with(ui, |u| ok(u.open_dialog(WidgetId(dialog_id))))
}

/// Closes an open dialog with `result`, queuing `BK_UI_EVENT_DIALOG_CLOSED`; a built-in dialog is removed.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_close_dialog(ui: *mut BkUi, dialog_id: u32, result: u32) -> i32 {
    with(ui, |u| ok(u.close_dialog(WidgetId(dialog_id), result)))
}

/// The open dialogs, bottom first, as `(arr, cap, *count)`.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_dialogs(ui: *const BkUi, arr: *mut u32, cap: usize, count: *mut usize) -> i32 {
    with(ui, |u| {
        let ids: Vec<u32> = u.dialogs().iter().map(|w| w.0).collect();
        list(&ids, arr, cap, count)
    })
}

/// 1 if a dialog is open, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_is_dialog_open(ui: *const BkUi, dialog_id: u32) -> i32 {
    with(ui, |u| {
        let d = dialog(u, dialog_id)?;
        Ok(yes(u.is_dialog_open(d)))
    })
}

/// Opens a message (`text`, one label per line, and OK) and gives its id; it is removed once closed.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_message_dialog(
    ui: *mut BkUi,
    title: *const c_char,
    title_len: usize,
    message: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(title, title_len, "dialog title")?;
        let m = text(message, len, "message text")?;
        new_id(u.message_dialog(t, m), id)
    })
}

/// Opens a question (`text` and the `BK_UI_BUTTONS_*` buttons: the first is the default, Escape answers the last;
/// each answers its `BK_UI_ANSWER_*`) and gives its id; it is removed once closed.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_question_dialog(
    ui: *mut BkUi,
    title: *const c_char,
    title_len: usize,
    question: *const c_char,
    len: usize,
    kind: u32,
    id: *mut u32,
) -> i32 {
    with(ui, |u| {
        let t = text(title, title_len, "dialog title")?;
        let q = text(question, len, "question text")?;
        let b = buttons(kind)?;
        new_id(u.question_dialog(t, q, b), id)
    })
}
