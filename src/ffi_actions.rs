//! C interface to input actions (see `actions/mod.rs` for how they behave): named buttons and axes bound to keys,
//! mouse buttons and gamepad controls.
//!
//! Each frame: feed the actions every event (`bk_actions_handle_event` for window events, `bk_actions_handle_pad` for
//! gamepad events, `bk_actions_handle_input` for input from elsewhere), call `bk_actions_update` once, then read them
//! (`bk_actions_down`, `bk_actions_pressed`, `bk_actions_released`, `bk_actions_value`).
//!
//! **Handles** follow the gamepad API's rules: a `BkActions` is a number looked up in a table, never reused, so a freed
//! or made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is
//! `BK_ERR_NULL` (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Actions** are named by their id (`uint32_t`, from 0 in the order they were added). An id that names no action is
//! `BK_ERR_INVALID`. **Bindings** are passed and returned as bindings text, one binding at a time (`"key space"`,
//! `"pad left_y-"`, `"keys a d"`, `"key ctrl+s"`; the format is in the reference), so C and Python share one spelling
//! with save files.
//!
//! **Results.** Functions return 0 or a negative `BK_ERR_*` code with a message for `bk_last_error_message`; the yes/no
//! functions return 1 or 0. Text comes back as `bk_gamepads_mapping` gives it: written to `buf` without a terminating
//! zero, cut to `cap` bytes, with its full length in `*len` (so a call with `cap` 0 asks for the length).

use crate::actions::ActionsError;
use crate::actions::{ActionId, ActionKind, Actions, Binding, RawInput};
use crate::gamepad::{PadEvent, BK_PAD_KIND_NINTENDO};
use crate::{
    copy_out, next_handle, set_last_error, text_arg, BK_ERR_HANDLE, BK_ERR_INVALID, BK_ERR_NULL, BK_ERR_PANIC, BK_OK,
};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

/// A button action (`bk_actions_kind`).
pub const BK_ACTION_KIND_BUTTON: u32 = 0;
/// An axis action (`bk_actions_kind`).
pub const BK_ACTION_KIND_AXIS: u32 = 1;

/// Kinds of input for `bk_actions_handle_input`.
/// A key (`code` is a `BK_K_*`), down if `value` is not 0.
pub const BK_ACTION_INPUT_KEY: u32 = 1;
/// A mouse button (`code` 1 left, 2 middle, 3 right, 4 back, 5 forward), down if `value` is not 0.
pub const BK_ACTION_INPUT_MOUSE: u32 = 2;
/// A standard button (`code` is a `BK_PAD_BUTTON_*`) of pad `pad`, down if `value` is not 0.
pub const BK_ACTION_INPUT_PAD_BUTTON: u32 = 3;
/// A standard axis (`code` is a `BK_PAD_AXIS_*`) of pad `pad` moved to `value` (-1..1, triggers 0..1).
pub const BK_ACTION_INPUT_PAD_AXIS: u32 = 4;
/// Pad `pad` was connected.
pub const BK_ACTION_INPUT_PAD_ADDED: u32 = 5;
/// Pad `pad` went away: what it held is released.
pub const BK_ACTION_INPUT_PAD_REMOVED: u32 = 6;
/// The window lost the focus: every key and mouse button is released.
pub const BK_ACTION_INPUT_FOCUS_LOST: u32 = 7;

/// A set of named actions and the input state behind them.
#[allow(dead_code)]
pub struct BkActions {
    _private: [u8; 0],
}

static TABLE: Mutex<Option<HashMap<usize, Arc<Mutex<Actions>>>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn table<R>(f: impl FnOnce(&mut HashMap<usize, Arc<Mutex<Actions>>>) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

fn fail(code: i32, msg: impl Into<String>) -> i32 {
    set_last_error(msg);
    code
}

fn invalid(msg: impl Into<String>) -> i32 {
    fail(BK_ERR_INVALID, msg)
}

pub(crate) fn find(h: *const BkActions) -> Result<Arc<Mutex<Actions>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the actions handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live actions handle: it was freed already, never made, or is another kind")
    })
}

fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's actions code panicked (this is a bug; please report it)")
        }
    }
}

/// Runs the body of a C function with the actions locked: errors are codes (message set), a panic is `BK_ERR_PANIC`.
fn with(h: *const BkActions, f: impl FnOnce(&mut Actions) -> Result<i32, i32>) -> i32 {
    run(|| {
        let a = find(h)?;
        let mut a = lock(&a);
        f(&mut a)
    })
}

fn out<'a, T>(p: *mut T, what: &str) -> Result<&'a mut T, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for writes.
    unsafe { p.as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, format!("the pointer for {what} is null")))
}

fn put<T>(p: *mut T, v: T) {
    // SAFETY: as for `out`; null means "not wanted".
    if let Some(p) = unsafe { p.as_mut() } {
        *p = v;
    }
}

/// `len` bytes of UTF-8 at `p`.
fn text<'a>(p: *const c_char, len: usize, what: &str) -> Result<&'a str, i32> {
    if p.is_null() && len > 0 {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    unsafe { text_arg(p, len) }.ok_or_else(|| invalid(format!("the {what} is not UTF-8 text")))
}

fn binding(p: *const c_char, len: usize) -> Result<Binding, i32> {
    text(p, len, "binding")?.parse().map_err(invalid)
}

/// The action `id` names, or `BK_ERR_INVALID`.
pub(crate) fn action(a: &Actions, id: u32) -> Result<ActionId, i32> {
    a.ids().nth(id as usize).ok_or_else(|| invalid(format!("no action has the id {id} (there are {})", a.len())))
}

fn text_out(s: &str, buf: *mut u8, cap: usize, len: *mut usize) {
    // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
    put(len, unsafe { copy_out(s, buf, cap) });
}

/// Makes an empty set of actions. Free with `bk_actions_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_new(out_actions: *mut *mut BkActions) -> i32 {
    run(|| {
        let o = out(out_actions, "the new actions")?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(Actions::new()))));
        *o = h as *mut BkActions;
        Ok(BK_OK)
    })
}

/// Frees the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_free(a: *mut BkActions) -> i32 {
    if a.is_null() {
        return BK_OK;
    }
    run(|| match table(|t| t.remove(&(a as usize))) {
        Some(_) => Ok(BK_OK),
        None => Err(fail(BK_ERR_HANDLE, "that is not a live actions handle: freed twice?")),
    })
}

fn add(a: *mut BkActions, name: *const c_char, len: usize, id: *mut u32, kind: ActionKind) -> i32 {
    with(a, |a| {
        let name = text(name, len, "name")?;
        let new = match kind {
            ActionKind::Button => a.add_button(name),
            ActionKind::Axis => a.add_axis(name),
        }
        .map_err(ActionsError::fail)?;
        put(id, new.index() as u32);
        Ok(BK_OK)
    })
}

/// Adds a button action called `name` (`len` bytes: letters, digits, `_`, `-` and `.`, at most `BK_ACTION_MAX_NAME`,
/// not already taken) with no bindings, and writes its id to `*id` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_add_button(
    a: *mut BkActions,
    name: *const c_char,
    len: usize,
    id: *mut u32,
) -> i32 {
    add(a, name, len, id, ActionKind::Button)
}

/// Adds an axis action, as `bk_actions_add_button` adds a button.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_add_axis(a: *mut BkActions, name: *const c_char, len: usize, id: *mut u32) -> i32 {
    add(a, name, len, id, ActionKind::Axis)
}

/// The id of the action called `name`: 1 and `*id` written, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_id(a: *const BkActions, name: *const c_char, len: usize, id: *mut u32) -> i32 {
    with(a, |a| {
        let o = out(id, "the id")?;
        Ok(match a.id(text(name, len, "name")?) {
            Some(i) => {
                *o = i.index() as u32;
                1
            }
            None => 0,
        })
    })
}

/// How many actions there are (their ids are 0 to `*count` - 1).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_count(a: *const BkActions, count: *mut u32) -> i32 {
    with(a, |a| {
        *out(count, "the count")? = a.len() as u32;
        Ok(BK_OK)
    })
}

/// An action's name, written as described at the top.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_name(
    a: *const BkActions,
    id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        text_out(a.name(i).unwrap_or(""), buf, cap, len);
        Ok(BK_OK)
    })
}

/// An action's kind (`BK_ACTION_KIND_*`) to `*kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_kind(a: *const BkActions, id: u32, kind: *mut u32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        *out(kind, "the kind")? = match a.kind(i) {
            Some(ActionKind::Axis) => BK_ACTION_KIND_AXIS,
            _ => BK_ACTION_KIND_BUTTON,
        };
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ input

/// Takes a window event into account (keys, mouse buttons and focus loss; other events, and auto-repeated key
/// presses, are ignored). Works with events from either kind of window.
#[cfg(feature = "window")]
#[no_mangle]
pub unsafe extern "C" fn bk_actions_handle_event(a: *mut BkActions, event: *const crate::InputEvent) -> i32 {
    with(a, |a| {
        // SAFETY: the caller promises a non-null pointer is a valid event.
        let e = unsafe { event.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the event is null"))?;
        a.handle_event(e);
        Ok(BK_OK)
    })
}

/// Takes a gamepad event (from `bk_gamepads_poll_event`) into account.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_handle_pad(a: *mut BkActions, event: *const PadEvent) -> i32 {
    with(a, |a| {
        // SAFETY: as above.
        let e = unsafe { event.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the event is null"))?;
        a.handle_pad(e);
        Ok(BK_OK)
    })
}

/// Takes one change of input from elsewhere into account (another windowing library, a replay, a test): `kind` is a
/// `BK_ACTION_INPUT_*`, which says what `pad`, `code` and `value` mean. Codes that name nothing are ignored, as by
/// the other two; an unknown `kind` is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_handle_input(a: *mut BkActions, kind: u32, pad: u32, code: i32, value: f32) -> i32 {
    with(a, |a| {
        let down = value != 0.0;
        let input = match kind {
            BK_ACTION_INPUT_KEY => RawInput::Key { key: code, down },
            BK_ACTION_INPUT_MOUSE => RawInput::Mouse { button: code, down },
            BK_ACTION_INPUT_PAD_BUTTON => RawInput::PadButton { pad, button: code, down },
            BK_ACTION_INPUT_PAD_AXIS => RawInput::PadAxis { pad, axis: code, value },
            BK_ACTION_INPUT_PAD_ADDED => RawInput::PadAdded { pad },
            BK_ACTION_INPUT_PAD_REMOVED => RawInput::PadRemoved { pad },
            BK_ACTION_INPUT_FOCUS_LOST => RawInput::FocusLost,
            _ => return Err(invalid(format!("kind must be a BK_ACTION_INPUT_* (1 to 7), not {kind}"))),
        };
        a.handle(input);
        Ok(BK_OK)
    })
}

/// Starts a new frame: until the next call, the reads answer for the input handled so far. Call it once a frame.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_update(a: *mut BkActions) -> i32 {
    with(a, |a| {
        a.update();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ players

/// Reads only pad `pad` (an id from the gamepads), or every pad with 0 (the default; pad ids start at 1). For local
/// multiplayer: one set per player, each fed every event. Keys and mouse are read as usual, and listening hears only
/// this pad. If the pad goes away its controls read as released and `bk_actions_pad_lost` turns 1; no other pad
/// takes its place, and a pad that comes back has a new id, so assign it again. Makes no pressed or released edge.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_set_pad(a: *mut BkActions, pad: u32) -> i32 {
    with(a, |a| {
        a.set_pad((pad != 0).then_some(pad));
        Ok(BK_OK)
    })
}

/// The one pad the set reads to `*pad`, or 0 for every pad.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_pad(a: *const BkActions, pad: *mut u32) -> i32 {
    with(a, |a| {
        *out(pad, "the pad")? = a.pad().unwrap_or(0);
        Ok(BK_OK)
    })
}

/// 1 if the pad given to `bk_actions_set_pad` has gone away (its removal handled) since it was set, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_pad_lost(a: *const BkActions) -> i32 {
    with(a, |a| Ok(a.pad_lost() as i32))
}

// ------------------------------------------------------------------ reads

fn read(a: *const BkActions, id: u32, f: impl FnOnce(&Actions, ActionId) -> bool) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        Ok(f(a, i) as i32)
    })
}

/// 1 if the action is held, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_down(a: *const BkActions, id: u32) -> i32 {
    read(a, id, |a, i| a.down(i))
}

/// 1 if the action went down since the update before (even if it has been released again), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_pressed(a: *const BkActions, id: u32) -> i32 {
    read(a, id, |a, i| a.pressed(i))
}

/// 1 if the action went up since the update before (even if it has been pressed again), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_released(a: *const BkActions, id: u32) -> i32 {
    read(a, id, |a, i| a.released(i))
}

/// The action's value to `*value`: -1..1 for an axis, 0 or 1 for a button.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_value(a: *const BkActions, id: u32, value: *mut f32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        *out(value, "the value")? = a.value(i);
        Ok(BK_OK)
    })
}

/// Two axis actions read as a direction, shortened to length 1 if longer (so diagonals are not faster).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_vector(a: *const BkActions, x: u32, y: u32, vx: *mut f32, vy: *mut f32) -> i32 {
    with(a, |a| {
        let (ix, iy) = (action(a, x)?, action(a, y)?);
        let (ox, oy) = (out(vx, "x")?, out(vy, "y")?);
        (*ox, *oy) = a.vector(ix, iy);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ bindings

/// Adds a binding, given as bindings text (`len` bytes, such as `"key space"`). Adding one the action already has
/// does nothing; a pair (`keys`, `pads`) only suits an axis action. `BK_ERR_INVALID` with the reason otherwise.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_bind(a: *mut BkActions, id: u32, binding: *const c_char, len: usize) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        let b = self::binding(binding, len)?;
        a.bind(i, b).map_err(ActionsError::fail)?;
        Ok(BK_OK)
    })
}

/// Removes a binding (given as for `bk_actions_bind`): 1 if the action had it, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_unbind(a: *mut BkActions, id: u32, binding: *const c_char, len: usize) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        let b = self::binding(binding, len)?;
        Ok(a.unbind(i, b) as i32)
    })
}

/// Removes all of an action's bindings.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_clear_bindings(a: *mut BkActions, id: u32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        a.clear_bindings(i);
        Ok(BK_OK)
    })
}

/// How many bindings the action has (at most `BK_ACTION_MAX_BINDINGS`).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_binding_count(a: *const BkActions, id: u32, count: *mut u32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        *out(count, "the count")? = a.bindings(i).len() as u32;
        Ok(BK_OK)
    })
}

/// The action's binding number `index` (in the order they were added) as bindings text: 1 and the text written as
/// described at the top, or 0 if it has no such binding.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_binding(
    a: *const BkActions,
    id: u32,
    index: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        let Some(b) = a.bindings(i).get(index as usize) else { return Ok(0) };
        text_out(&b.to_string(), buf, cap, len);
        Ok(1)
    })
}

/// Sets an action's deadzone: at least 0 and less than 1 (0 by default). Used by axis actions.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_set_deadzone(a: *mut BkActions, id: u32, deadzone: f32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        a.set_deadzone(i, deadzone).map_err(ActionsError::fail)?;
        Ok(BK_OK)
    })
}

/// An action's deadzone to `*deadzone`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_deadzone(a: *const BkActions, id: u32, deadzone: *mut f32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        *out(deadzone, "the deadzone")? = a.deadzone(i).unwrap_or(0.0);
        Ok(BK_OK)
    })
}

/// Sets how far an axis must be pushed to count as down: above 0 and at most 1 (`BK_ACTION_DEFAULT_THRESHOLD` by
/// default).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_set_threshold(a: *mut BkActions, id: u32, threshold: f32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        a.set_threshold(i, threshold).map_err(ActionsError::fail)?;
        Ok(BK_OK)
    })
}

/// An action's threshold to `*threshold`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_threshold(a: *const BkActions, id: u32, threshold: *mut f32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        *out(threshold, "the threshold")? = a.threshold(i).unwrap_or(0.0);
        Ok(BK_OK)
    })
}

/// Every action and its bindings as bindings text, one line each in id order, written as described at the top.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_save(a: *const BkActions, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(a, |a| {
        text_out(&a.save(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads bindings text (`len` bytes): each action listed gets exactly the kind, settings and bindings given (added if
/// missing), and unlisted actions are left alone. `BK_ERR_INVALID` with the line and the problem in the message if
/// the text is wrong; then nothing changes.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_load(a: *mut BkActions, text: *const c_char, len: usize) -> i32 {
    with(a, |a| {
        a.load(self::text(text, len, "bindings text")?).map_err(ActionsError::fail)?;
        Ok(BK_OK)
    })
}

/// The actions with a binding that reads any input `binding` reads (a key of a pair, an overlapping half of an
/// axis...): their ids in id order to `ids` (at most `cap`; may be null when `cap` is 0), and how many there are to
/// `*count` (which can be more than `cap`).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_conflicts(
    a: *const BkActions,
    binding: *const c_char,
    len: usize,
    ids: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with(a, |a| {
        let n = out(count, "the count")?;
        if ids.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the ids array is null"));
        }
        let found = a.conflicts(self::binding(binding, len)?);
        for (k, id) in found.iter().take(cap).enumerate() {
            *ids.add(k) = id.index() as u32;
        }
        *n = found.len();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ listening

/// Starts listening for the next fresh input, for a controls screen (see `Actions::listen`): a key, mouse button or
/// pad button going down, or a pad axis pushed past `BK_ACTION_LISTEN_PUSH`. Inputs already held do not count. A
/// stick is heard as the half pushed along, a trigger whole. The input heard fires nothing and is held back until
/// let go. Take it with `bk_actions_take_listened`.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_listen(a: *mut BkActions) -> i32 {
    with(a, |a| {
        a.listen();
        Ok(BK_OK)
    })
}

/// Like `bk_actions_listen`, but what is heard suits action `id`: a stick is heard as the whole axis for an axis
/// action, and as the half pushed along for a button action.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_listen_for(a: *mut BkActions, id: u32) -> i32 {
    with(a, |a| {
        let i = action(a, id)?;
        a.listen_for(i).map_err(ActionsError::fail)?;
        Ok(BK_OK)
    })
}

/// 1 while listening is still waiting for an input, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_listening(a: *const BkActions) -> i32 {
    with(a, |a| Ok(a.listening() as i32))
}

/// Stops listening without hearing anything (an input heard and not yet taken is dropped too).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_cancel_listen(a: *mut BkActions) -> i32 {
    with(a, |a| {
        a.cancel_listen();
        Ok(BK_OK)
    })
}

/// The input listening heard, as bindings text: 1 and the text written as described at the top (once: later calls
/// give 0 until it hears another), or 0 if nothing was heard. With `cap` too small the binding is still taken, so ask
/// with a buffer big enough (64 bytes always is).
#[no_mangle]
pub unsafe extern "C" fn bk_actions_take_listened(a: *mut BkActions, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with(a, |a| {
        let Some(b) = a.take_listened() else { return Ok(0) };
        text_out(&b.to_string(), buf, cap, len);
        Ok(1)
    })
}

// ------------------------------------------------------------------ labels

/// How to show a binding (given as bindings text) to a player, written as described at the top: "Space", "Page Up",
/// "Mouse Left", "Left Stick ←", "A / D". Pad buttons and triggers are named as a pad of kind `pad_kind`
/// (`BK_PAD_KIND_*`) prints them ("A", "Cross", "RT", "L2"...), or by position for `BK_PAD_KIND_UNKNOWN`. Labels are
/// UTF-8 and only for showing; save the bindings text. Needs no handle.
#[no_mangle]
pub unsafe extern "C" fn bk_actions_label(
    binding: *const c_char,
    len: usize,
    pad_kind: u32,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        let b = self::binding(binding, len)?;
        if pad_kind > BK_PAD_KIND_NINTENDO {
            return Err(invalid(format!("pad_kind must be from 0 to {BK_PAD_KIND_NINTENDO}, not {pad_kind}")));
        }
        text_out(&b.label_for(pad_kind), buf, cap, out_len);
        Ok(BK_OK)
    })
}

/// How many actions handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_actions_live_handles() -> usize {
    catch_unwind(|| table(|t| t.len())).unwrap_or(0)
}
