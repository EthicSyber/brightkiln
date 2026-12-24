//! Names and texts of gamepads, as Python's `gamepad` module gives them (its `BUTTON_NAMES`, a `PadEvent`'s text).

use brightkiln::gamepad::*;

/// The standard buttons' names, by number.
pub const BUTTON_NAMES: [&str; BK_PAD_BUTTON_COUNT as usize] = [
    "south",
    "east",
    "west",
    "north",
    "back",
    "guide",
    "start",
    "left_stick",
    "right_stick",
    "left_shoulder",
    "right_shoulder",
    "dpad_up",
    "dpad_down",
    "dpad_left",
    "dpad_right",
    "misc1",
    "paddle1",
    "paddle2",
    "paddle3",
    "paddle4",
    "touchpad",
];
/// The standard axes' names, by number.
pub const AXIS_NAMES: [&str; BK_PAD_AXIS_COUNT as usize] =
    ["left_x", "left_y", "right_x", "right_y", "trigger_left", "trigger_right"];

/// A kind of pad (`BK_PAD_KIND_*`) as a word.
pub fn kind_name(kind: u32) -> &'static str {
    ["unknown", "xbox", "playstation", "nintendo"].get(kind as usize).copied().unwrap_or("unknown")
}

/// What a pad did, on one line.
pub fn event_text(e: &PadEvent) -> String {
    let i = e.control as usize;
    match e.kind {
        BK_PAD_EV_ADDED => format!("PadEvent(ADDED pad={} slot={i})", e.pad),
        BK_PAD_EV_REMOVED => format!("PadEvent(REMOVED pad={})", e.pad),
        BK_PAD_EV_BUTTONDOWN => format!("PadEvent(BUTTONDOWN pad={} button={})", e.pad, BUTTON_NAMES[i]),
        BK_PAD_EV_BUTTONUP => format!("PadEvent(BUTTONUP pad={} button={})", e.pad, BUTTON_NAMES[i]),
        _ => format!("PadEvent(AXIS pad={} axis={} value={:.3})", e.pad, AXIS_NAMES[i], e.value),
    }
}

/// What is known about a pad, on one line.
pub fn info_text(i: &PadInfo) -> String {
    let guessed = if i.known { "" } else { " (guessed)" };
    let ids = format!("{:04x}:{:04x}", i.vendor, i.product);
    format!("PadInfo(id={}, slot={}, name='{}', {ids}, kind={}{guessed})", i.id, i.slot, i.name, kind_name(i.kind))
}
