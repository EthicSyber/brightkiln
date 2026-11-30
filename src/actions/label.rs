//! Labels for players: how a controls screen shows a binding ("Space", "Left Stick ←", "A / D"). The bindings text
//! form (`key space`, `pad left_x-`) stays what save files use; labels are for showing only and do not read back.

use super::text::MOUSE_NAMES;
use super::{Binding, Mods};
use crate::gamepad::{
    Half, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_COUNT, BK_PAD_KIND_NINTENDO,
    BK_PAD_KIND_PLAYSTATION, BK_PAD_KIND_XBOX,
};
use crate::keys::KEYS;

const N: usize = BK_PAD_BUTTON_COUNT as usize;

/// The buttons from `BK_PAD_BUTTON_SOUTH` on, by position, for a pad of unknown kind.
const GENERIC: [&str; N] = [
    "South Button",
    "East Button",
    "West Button",
    "North Button",
    "Back",
    "Guide",
    "Start",
    "Left Stick Press",
    "Right Stick Press",
    "Left Shoulder",
    "Right Shoulder",
    "D-pad Up",
    "D-pad Down",
    "D-pad Left",
    "D-pad Right",
    "Misc",
    "Paddle 1",
    "Paddle 2",
    "Paddle 3",
    "Paddle 4",
    "Touchpad",
];

/// The face, menu and shoulder buttons (south to right shoulder, then misc1) as each kind of pad prints them; the
/// rest are as `GENERIC`.
const XBOX: [&str; 12] = ["A", "B", "X", "Y", "View", "Xbox", "Menu", "LS", "RS", "LB", "RB", "Share"];
const PLAYSTATION: [&str; 12] =
    ["Cross", "Circle", "Square", "Triangle", "Share", "PS", "Options", "L3", "R3", "L1", "R1", "Mute"];
// Nintendo pads are shown by position too, so the bottom button (south) is B.
const NINTENDO: [&str; 12] = ["B", "A", "Y", "X", "−", "Home", "+", "L Stick", "R Stick", "L", "R", "Capture"];

fn pad_button_label(b: i32, kind: u32) -> String {
    let Some(i) = usize::try_from(b).ok().filter(|&i| i < N) else { return format!("Pad Button #{b}") };
    let printed = match kind {
        BK_PAD_KIND_XBOX => Some(&XBOX),
        BK_PAD_KIND_PLAYSTATION => Some(&PLAYSTATION),
        BK_PAD_KIND_NINTENDO => Some(&NINTENDO),
        _ => None,
    };
    let slot = match i {
        0..=10 => Some(i),
        15 => Some(11),
        _ => None,
    };
    match (printed, slot) {
        (Some(names), Some(s)) => names[s].to_string(),
        _ => GENERIC[i].to_string(),
    }
}

fn pad_axis_label(a: i32, half: Half, kind: u32) -> String {
    let trigger = |generic: &str, xbox: &str, ps: &str, nin: &str| {
        let name = match kind {
            BK_PAD_KIND_XBOX => xbox,
            BK_PAD_KIND_PLAYSTATION => ps,
            BK_PAD_KIND_NINTENDO => nin,
            _ => generic,
        };
        // A trigger rests at 0, so its negative half never moves.
        if half == Half::Negative {
            format!("{name} (−)")
        } else {
            name.to_string()
        }
    };
    let stick = |name: &str, whole: &str, neg: &str, pos: &str| {
        let part = match half {
            Half::Whole => whole,
            Half::Negative => neg,
            Half::Positive => pos,
        };
        format!("{name} {part}")
    };
    match a {
        0 => stick("Left Stick", "X", "←", "→"),
        1 => stick("Left Stick", "Y", "↑", "↓"),
        2 => stick("Right Stick", "X", "←", "→"),
        3 => stick("Right Stick", "Y", "↑", "↓"),
        BK_PAD_AXIS_TRIGGERLEFT => trigger("Left Trigger", "LT", "L2", "ZL"),
        BK_PAD_AXIS_TRIGGERRIGHT => trigger("Right Trigger", "RT", "R2", "ZR"),
        _ => format!("Pad Axis #{a}"),
    }
}

/// A key's name with each word capitalised: "space" → "Space", "page up" → "Page Up", "f2" → "F2".
pub(crate) fn key_label(code: i32) -> String {
    let Some(k) = KEYS.iter().find(|k| k.code == code) else { return format!("Key #{code}") };
    k.name
        .split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The modifiers as a label's prefix: "Ctrl+", "Ctrl+Shift+", with the super key as "Cmd" on macOS and "Super"
/// elsewhere.
fn mods_label(m: Mods) -> String {
    let sup = if cfg!(target_os = "macos") { "Cmd" } else { "Super" };
    [(Mods::CTRL, "Ctrl"), (Mods::SHIFT, "Shift"), (Mods::ALT, "Alt"), (Mods::SUPER, sup)]
        .iter()
        .filter(|(x, _)| m.contains(*x))
        .map(|(_, n)| format!("{n}+"))
        .collect()
}

fn mouse_label(m: i32) -> String {
    match usize::try_from(m - 1).ok().and_then(|i| MOUSE_NAMES.get(i)) {
        Some(n) => {
            let mut c = n.chars();
            let first = c.next().map(|f| f.to_ascii_uppercase()).unwrap_or(' ');
            format!("Mouse {first}{}", c.as_str())
        }
        None => format!("Mouse #{m}"),
    }
}

impl Binding {
    /// How to show the binding to a player, for a pad of unknown kind: "Space", "Page Up", "Mouse Left",
    /// "South Button", "Left Stick ←", "Right Trigger", "A / D" for a pair, "Ctrl+S" for a chord (the super key is
    /// "Cmd" on macOS and "Super" elsewhere). Not for saving: use the bindings text
    /// form ([`Display`](std::fmt::Display)) for that.
    pub fn label(&self) -> String {
        self.label_for(crate::gamepad::BK_PAD_KIND_UNKNOWN)
    }

    /// Like [`label`](Self::label), with pad buttons and triggers named as a pad of kind `pad_kind`
    /// (`BK_PAD_KIND_*`) prints them: "A", "LB", "RT" on an Xbox pad, "Cross", "L1", "R2" on a PlayStation pad, and
    /// so on. Other kinds get the generic names.
    pub fn label_for(&self, pad_kind: u32) -> String {
        match *self {
            Binding::Key(k) => key_label(k),
            Binding::KeyChord(m, k) => format!("{}{}", mods_label(m), key_label(k)),
            Binding::Mouse(m) => mouse_label(m),
            Binding::MouseChord(mods, m) => format!("{}{}", mods_label(mods), mouse_label(m)),
            Binding::PadButton(b) => pad_button_label(b, pad_kind),
            Binding::PadAxis(a, half) => pad_axis_label(a, half, pad_kind),
            Binding::Keys(n, p) => format!("{} / {}", key_label(n), key_label(p)),
            Binding::PadButtons(n, p) => {
                format!("{} / {}", pad_button_label(n, pad_kind), pad_button_label(p, pad_kind))
            }
        }
    }
}
