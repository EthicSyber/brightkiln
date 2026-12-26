//! C interface to gamepads (see `gamepad/mod.rs` for how pads behave): game-style polling plus events.
//!
//! Call `bk_gamepads_update` once a frame, then take the events with `bk_gamepads_poll_event` and/or ask for the state
//! (`bk_gamepads_button_down`, `bk_gamepads_axis`). The state changes as events are taken, so it always agrees with the
//! events the program has seen.
//!
//! **Handles** follow the audio API's rules: a `BkGamepads` is a number looked up in a table, never reused, so a freed or
//! made-up handle is `BK_ERR_HANDLE` instead of a crash, and freeing twice is an error. A null handle is `BK_ERR_NULL`
//! (freeing null does nothing). Any handle can be used from any thread; each call locks it.
//!
//! **Pads and virtual pads.** Pads are named by their id (from 1, never reused), which comes with
//! `BK_PAD_EV_ADDED`. Virtual pads are named by the handle `bk_gamepads_add_virtual` gives, a 64-bit number of their own.
//!
//! **Results.** Functions return 0 or a negative `BK_ERR_*` code with a message for `bk_last_error_message`; the
//! "is it there" functions return 1 (yes) or 0 (no). Asking for the state of a pad that is not connected is not an
//! error: buttons are up and axes are 0, as for a pad at rest, so a game loop needs no checks.

use crate::gamepad::GamepadError;
use crate::gamepad::{
    Gamepads, PadEvent, PadInfo, BK_PAD_AXIS_COUNT, BK_PAD_BUTTON_COUNT, BK_PAD_KIND_NINTENDO, BK_PAD_KIND_UNKNOWN,
};
use crate::{
    copy_out, next_handle, set_last_error, text_arg, BK_ERR_HANDLE, BK_ERR_INVALID, BK_ERR_NULL, BK_ERR_PANIC, BK_OK,
};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

/// The longest pad name `BkGamepadInfo` holds, in bytes (longer names are cut at a character boundary).
pub const BK_GAMEPAD_NAME_MAX: usize = 128;

/// A set of gamepads: the system's (where the platform has a backend) and the program's virtual pads.
#[allow(dead_code)]
pub struct BkGamepads {
    _private: [u8; 0],
}

/// What is known about a pad. `name` is UTF-8 and zero-terminated.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BkGamepadInfo {
    /// The pad's id (from 1, never reused).
    pub id: u32,
    /// The lowest number (from 0) not taken by another connected pad: "player 1" is slot 0.
    pub slot: u32,
    /// The device's name.
    pub name: [u8; 129],
    /// USB vendor and product ids (0 if unknown).
    pub vendor: u16,
    /// USB product id (0 if unknown).
    pub product: u16,
    /// `BK_PAD_KIND_*`.
    pub kind: u32,
    /// 1 if the library knows this device; 0 if its mapping is a guess.
    pub known: i32,
    /// How many raw buttons, axes and hats the device has (see `bk_gamepads_raw_*`).
    pub raw_buttons: u32,
    /// How many raw axes.
    pub raw_axes: u32,
    /// How many raw hats.
    pub raw_hats: u32,
}

static TABLE: Mutex<Option<HashMap<usize, Arc<Mutex<Gamepads>>>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn table<R>(f: impl FnOnce(&mut HashMap<usize, Arc<Mutex<Gamepads>>>) -> R) -> R {
    f(lock(&TABLE).get_or_insert_with(HashMap::new))
}

fn fail(code: i32, msg: impl Into<String>) -> i32 {
    set_last_error(msg);
    code
}

fn invalid(msg: impl Into<String>) -> i32 {
    fail(BK_ERR_INVALID, msg)
}

fn find(h: *const BkGamepads) -> Result<Arc<Mutex<Gamepads>>, i32> {
    if h.is_null() {
        return Err(fail(BK_ERR_NULL, "the gamepads handle is null"));
    }
    table(|t| t.get(&(h as usize)).cloned()).ok_or_else(|| {
        fail(BK_ERR_HANDLE, "that is not a live gamepads handle: it was freed already, never made, or is another kind")
    })
}

/// Runs the body of a C function with the pads locked: errors are codes (message set), a panic is `BK_ERR_PANIC`.
fn with(h: *const BkGamepads, f: impl FnOnce(&mut Gamepads) -> Result<i32, i32>) -> i32 {
    run(|| {
        let g = find(h)?;
        let mut g = lock(&g);
        f(&mut g)
    })
}

fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's gamepad code panicked (this is a bug; please report it)")
        }
    }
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

fn button_arg(button: i32) -> Result<(), i32> {
    if (0..BK_PAD_BUTTON_COUNT).contains(&button) {
        Ok(())
    } else {
        Err(invalid(format!("button must be from 0 to {}, not {button}", BK_PAD_BUTTON_COUNT - 1)))
    }
}

fn axis_arg(axis: i32) -> Result<(), i32> {
    if (0..BK_PAD_AXIS_COUNT).contains(&axis) {
        Ok(())
    } else {
        Err(invalid(format!("axis must be from 0 to {}, not {axis}", BK_PAD_AXIS_COUNT - 1)))
    }
}

fn new_handle(g: Gamepads, out_pads: *mut *mut BkGamepads) -> i32 {
    run(|| {
        let o = out(out_pads, "the new gamepads")?;
        let h = next_handle();
        table(|t| t.insert(h, Arc::new(Mutex::new(g))));
        *o = h as *mut BkGamepads;
        Ok(BK_OK)
    })
}

/// Gamepads from the operating system (IOKit on macOS, evdev on Linux, XInput on Windows) plus any virtual pads you add.
/// System pads already connected show up as `BK_PAD_EV_ADDED` events after the first updates. Free with
/// `bk_gamepads_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_new(out_pads: *mut *mut BkGamepads) -> i32 {
    match catch_unwind(Gamepads::new) {
        Ok(g) => new_handle(g, out_pads),
        Err(_) => fail(BK_ERR_PANIC, "internal error: starting the gamepad backend panicked"),
    }
}

/// Only virtual pads: nothing from the operating system (for tests, replays, bots and headless runs).
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_new_virtual_only(out_pads: *mut *mut BkGamepads) -> i32 {
    new_handle(Gamepads::virtual_only(), out_pads)
}

/// Frees the handle (and stops the system backend's thread, if it has one).
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_free(g: *mut BkGamepads) -> i32 {
    if g.is_null() {
        return BK_OK;
    }
    run(|| {
        let taken = table(|t| t.remove(&(g as usize)));
        // Dropped here, outside the table's lock (stopping a backend waits for its thread).
        match taken {
            Some(_) => Ok(BK_OK),
            None => Err(fail(BK_ERR_HANDLE, "that is not a live gamepads handle: freed twice?")),
        }
    })
}

/// Reads what the devices did since the last call and queues the events for it. Call it once a frame.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_update(g: *mut BkGamepads) -> i32 {
    with(g, |g| {
        g.update();
        Ok(BK_OK)
    })
}

/// Takes the next event into `*event`: 1 if there was one, 0 if the queue is empty (then `*event` is untouched).
/// This is when the polling state takes the event into account.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_poll_event(g: *mut BkGamepads, event: *mut PadEvent) -> i32 {
    with(g, |g| {
        let o = out(event, "the event")?;
        Ok(match g.poll_event() {
            Some(e) => {
                *o = e;
                1
            }
            None => 0,
        })
    })
}

/// How many events are waiting, and how many were skipped because the queue was full (their effect on the state is
/// kept). Either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_queue(g: *const BkGamepads, pending: *mut usize, dropped: *mut u64) -> i32 {
    with(g, |g| {
        put(pending, g.pending());
        put(dropped, g.dropped_events());
        Ok(BK_OK)
    })
}

/// Writes the ids of the connected pads (in id order, at most `cap`) to `ids` and how many are connected to `*count`
/// (which can be more than `cap`). `ids` may be null when `cap` is 0, to ask for the count.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_pads(g: *const BkGamepads, ids: *mut u32, cap: usize, count: *mut usize) -> i32 {
    with(g, |g| {
        let n = out(count, "the count")?;
        if ids.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the ids array is null"));
        }
        let pads = g.pads();
        for (i, id) in pads.iter().take(cap).enumerate() {
            *ids.add(i) = *id;
        }
        *n = pads.len();
        Ok(BK_OK)
    })
}

fn info_out(i: &PadInfo) -> BkGamepadInfo {
    let mut name = [0u8; 129];
    let mut cut = i.name.len().min(BK_GAMEPAD_NAME_MAX);
    while !i.name.is_char_boundary(cut) {
        cut -= 1;
    }
    name[..cut].copy_from_slice(&i.name.as_bytes()[..cut]);
    BkGamepadInfo {
        id: i.id,
        slot: i.slot,
        name,
        vendor: i.vendor,
        product: i.product,
        kind: i.kind,
        known: i.known as i32,
        raw_buttons: i.raw_buttons,
        raw_axes: i.raw_axes,
        raw_hats: i.raw_hats,
    }
}

/// Describes a connected pad: 1 and `*info` filled, or 0 if no pad has that id.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_info(g: *const BkGamepads, pad: u32, info: *mut BkGamepadInfo) -> i32 {
    with(g, |g| {
        let o = out(info, "the info")?;
        Ok(match g.info(pad) {
            Some(i) => {
                *o = info_out(&i);
                1
            }
            None => 0,
        })
    })
}

/// 1 if the standard button (`BK_PAD_BUTTON_*`) is held, 0 if not (or the pad is not connected).
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_button_down(g: *const BkGamepads, pad: u32, button: i32) -> i32 {
    with(g, |g| {
        button_arg(button)?;
        Ok(g.button_down(pad, button) as i32)
    })
}

/// The standard buttons held, as a bit mask (bit `n` for `BK_PAD_BUTTON_*` number `n`); 0 for a pad not connected.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_buttons(g: *const BkGamepads, pad: u32, mask: *mut u32) -> i32 {
    with(g, |g| {
        *out(mask, "the mask")? = g.buttons(pad);
        Ok(BK_OK)
    })
}

/// A standard axis (`BK_PAD_AXIS_*`) after the deadzone: sticks -1..1 (y positive down), triggers 0..1; 0 for a pad
/// not connected.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_axis(g: *const BkGamepads, pad: u32, axis: i32, value: *mut f32) -> i32 {
    with(g, |g| {
        axis_arg(axis)?;
        *out(value, "the value")? = g.axis(pad, axis);
        Ok(BK_OK)
    })
}

/// Raw button `index` of the device as of the last update (not tied to taking events): 1 and `*down` written (1 or
/// 0), or 0 if there is no such pad or button (`BkGamepadInfo.raw_buttons` says how many).
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_raw_button(g: *const BkGamepads, pad: u32, index: u32, down: *mut i32) -> i32 {
    with(g, |g| {
        let o = out(down, "the result")?;
        Ok(g.raw_button(pad, index).map_or(0, |b| {
            *o = b as i32;
            1
        }))
    })
}

/// Raw axis `index`, -1..1 over the range the device declares: 1 and `*value` written, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_raw_axis(g: *const BkGamepads, pad: u32, index: u32, value: *mut f32) -> i32 {
    with(g, |g| {
        let o = out(value, "the value")?;
        Ok(g.raw_axis(pad, index).map_or(0, |v| {
            *o = v;
            1
        }))
    })
}

/// Raw hat `index` as a bit mask of `BK_PAD_HAT_*` (0 when centred): 1 and `*hat` written, or 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_raw_hat(g: *const BkGamepads, pad: u32, index: u32, hat: *mut u8) -> i32 {
    with(g, |g| {
        let o = out(hat, "the hat")?;
        Ok(g.raw_hat(pad, index).map_or(0, |v| {
            *o = v;
            1
        }))
    })
}

/// Sets a pad's stick and trigger deadzones (each at least 0 and less than 1; the defaults are
/// `BK_PAD_DEFAULT_STICK_DEADZONE` and `BK_PAD_DEFAULT_TRIGGER_DEADZONE`). Takes effect at the next update.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_set_deadzone(g: *mut BkGamepads, pad: u32, stick: f32, trigger: f32) -> i32 {
    with(g, |g| {
        g.set_deadzone(pad, stick, trigger).map_err(GamepadError::fail)?;
        Ok(BK_OK)
    })
}

/// A pad's deadzones: 1 and the values written (either pointer may be null), or 0 if no pad has that id.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_deadzone(
    g: *const BkGamepads,
    pad: u32,
    stick: *mut f32,
    trigger: *mut f32,
) -> i32 {
    with(g, |g| {
        Ok(g.deadzone(pad).map_or(0, |(s, t)| {
            put(stick, s);
            put(trigger, t);
            1
        }))
    })
}

/// Runs the low- and high-frequency motors at `low` and `high` (0..1) for `ms` milliseconds; a new call replaces the
/// old one, and 0, 0 stops. `BK_ERR_UNSUPPORTED` if the pad cannot rumble (yet), `BK_ERR_INVALID` for no such pad or
/// a strength out of range.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_rumble(g: *mut BkGamepads, pad: u32, low: f32, high: f32, ms: u32) -> i32 {
    with(g, |g| {
        if !(0.0..=1.0).contains(&low) || !(0.0..=1.0).contains(&high) {
            return Err(invalid("rumble strengths must be from 0 to 1"));
        }
        if g.deadzone(pad).is_none() {
            return Err(invalid(format!("no pad has the id {pad}")));
        }
        g.rumble(pad, low, high, ms).map_err(GamepadError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ names

fn name_out(name: Option<&str>, what: &str, number: i32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    match name {
        Some(n) => {
            // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
            put(len, unsafe { copy_out(n, buf, cap) });
            BK_OK
        }
        None => invalid(format!("there is no standard {what} {number}")),
    }
}

/// The name of a standard button (`BK_PAD_BUTTON_*`), as bindings and mapping texts write it: `south`, `dpad_up`, ...
/// Written like `bk_last_error_message`: not zero-terminated, cut to `cap` bytes; its full length goes to `*len`, which
/// may be null. `BK_ERR_INVALID` for any other number.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepad_button_name(button: i32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    name_out(crate::gamepad::button_name(button), "button", button, buf, cap, len)
}

/// The name of a standard axis (`BK_PAD_AXIS_*`): `left_x`, `trigger_right`, ... Written as `bk_gamepad_button_name`
/// does.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepad_axis_name(axis: i32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    name_out(crate::gamepad::axis_name(axis), "axis", axis, buf, cap, len)
}

// ------------------------------------------------------------------ mappings

/// Reads a mapping text (`len` bytes of UTF-8; the format is in the reference) and uses its entries from now on: for
/// pads that appear later and, at once, for pads already connected (with events for whatever changes). `*count` (may
/// be null) gets the number of entries. `BK_ERR_INVALID` with the line and the problem in the message if the text is
/// wrong; then nothing changes.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_add_mappings(
    g: *mut BkGamepads,
    text: *const c_char,
    len: usize,
    count: *mut u32,
) -> i32 {
    with(g, |g| {
        if text.is_null() && len > 0 {
            return Err(fail(BK_ERR_NULL, "the mapping text is null"));
        }
        let text = text_arg(text, len).ok_or_else(|| invalid("the mapping text is not UTF-8"))?;
        let n = g.add_mappings(text).map_err(GamepadError::fail)?;
        put(count, n as u32);
        Ok(BK_OK)
    })
}

/// A connected pad's mapping as mapping text, a whole entry ready to edit and give back to `bk_gamepads_add_mappings`
/// (written like `bk_last_error_message`: not zero-terminated, cut to `cap` bytes; its full length goes to `*len`,
/// which may be null). 1, or 0 if no pad has that id.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_mapping(
    g: *const BkGamepads,
    pad: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with(g, |g| {
        let Some(t) = g.mapping_text(pad) else { return Ok(0) };
        put(len, copy_out(&t, buf, cap));
        Ok(1)
    })
}

// ------------------------------------------------------------------ virtual pads

/// Adds a virtual pad called `name` (`len` bytes of UTF-8) of kind `BK_PAD_KIND_*` and writes its handle to
/// `*virtual_pad`. It appears (with `BK_PAD_EV_ADDED`, which gives its pad id) at the next update. Its controls are
/// the standard ones: raw button `n` is `BK_PAD_BUTTON_*` `n`, raw axis `n` is `BK_PAD_AXIS_*` `n`.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_add_virtual(
    g: *mut BkGamepads,
    name: *const c_char,
    len: usize,
    kind: u32,
    virtual_pad: *mut u64,
) -> i32 {
    with(g, |g| {
        let o = out(virtual_pad, "the virtual pad")?;
        if name.is_null() && len > 0 {
            return Err(fail(BK_ERR_NULL, "the name is null"));
        }
        let name = text_arg(name, len).ok_or_else(|| invalid("the name is not UTF-8 text"))?;
        if !(BK_PAD_KIND_UNKNOWN..=BK_PAD_KIND_NINTENDO).contains(&kind) {
            return Err(invalid(format!("kind must be from 0 to {BK_PAD_KIND_NINTENDO}, not {kind}")));
        }
        *o = g.add_virtual(name, kind);
        Ok(BK_OK)
    })
}

/// Presses (`down` nonzero) or releases a virtual pad's button; it takes effect at the next update.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_virtual_button(
    g: *mut BkGamepads,
    virtual_pad: u64,
    button: i32,
    down: i32,
) -> i32 {
    with(g, |g| {
        g.virtual_button(virtual_pad, button, down != 0).map_err(GamepadError::fail)?;
        Ok(BK_OK)
    })
}

/// Moves a virtual pad's axis (sticks -1..1, triggers 0..1; values outside are limited to the range); it takes
/// effect at the next update.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_virtual_axis(g: *mut BkGamepads, virtual_pad: u64, axis: i32, value: f32) -> i32 {
    with(g, |g| {
        g.virtual_axis(virtual_pad, axis, value).map_err(GamepadError::fail)?;
        Ok(BK_OK)
    })
}

/// The last rumble asked of a virtual pad: 1 and the values written (any pointer may be null), or 0 if none was asked
/// yet. `BK_ERR_INVALID` if there is no such virtual pad.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_virtual_rumble(
    g: *const BkGamepads,
    virtual_pad: u64,
    low: *mut f32,
    high: *mut f32,
    ms: *mut u32,
) -> i32 {
    with(g, |g| {
        if !g.is_virtual(virtual_pad) {
            return Err(invalid("no such virtual pad"));
        }
        let Some((l, h, m)) = g.virtual_rumble(virtual_pad) else { return Ok(0) };
        put(low, l);
        put(high, h);
        put(ms, m);
        Ok(1)
    })
}

/// Unplugs a virtual pad: at the next update its held controls are released and `BK_PAD_EV_REMOVED` follows.
#[no_mangle]
pub unsafe extern "C" fn bk_gamepads_remove_virtual(g: *mut BkGamepads, virtual_pad: u64) -> i32 {
    with(g, |g| {
        g.remove_virtual(virtual_pad).map_err(GamepadError::fail)?;
        Ok(BK_OK)
    })
}

/// How many gamepads handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_gamepads_live_handles() -> usize {
    catch_unwind(|| table(|t| t.len())).unwrap_or(0)
}
