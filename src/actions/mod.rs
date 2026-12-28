//! Input actions: named buttons and axes that a game reads instead of raw keys, mouse buttons and gamepad controls.
//!
//! An action is bound to any number of inputs, and the bindings can change while the game runs. Each frame:
//!
//! 1. feed the actions every input event (`Actions::handle_event` for window events, with the `window` feature;
//!    [`Actions::handle_pad`] for gamepad events; or [`Actions::handle`] for input from elsewhere);
//! 2. call [`Actions::update`] once;
//! 3. read the actions ([`Actions::down`], [`Actions::pressed`], [`Actions::released`], [`Actions::value`]).
//!
//! This works the same with the polling loop and the callback loop (call `update` at the start of the frame
//! callback), and with software and GPU windows. What the reads answer is fixed at `update`, so it does not change
//! during a frame. Because the actions follow events rather than sampling the state once a frame, a key tapped and
//! released between two updates still reads as pressed (and released) in the frame after.
//!
//! - A **button** action is down while any of its bindings is active: a key or a mouse or pad button held, or a pad
//!   axis (or half of one) pushed at least as far as the action's threshold. Its value is 0 or 1.
//! - An **axis** action's value runs from -1 to 1: the binding pushed furthest wins (they are not added up), then the
//!   action's deadzone is applied (values inside it read 0 and the rest is stretched back to the full range). A key or
//!   button reads 1, a pair of keys or pad buttons reads -1 / +1 (0 when both or neither are held), a pad axis reads
//!   its value and a half of one reads 0..1. An axis action is down while its value is at least the threshold
//!   either way, so it has pressed and released edges too (handy for menus driven by a stick).
//!
//! Gamepad bindings apply to every connected pad: a button is held if it is held on any pad, an axis reads the pad
//! pushing it furthest. For local multiplayer, give each player their own `Actions` and limit it to one pad with
//! [`Actions::set_pad`] (feed every set every event; each reads only its own pad, and the keyboard and mouse as usual).
//!
//! A **chord** is a key or mouse button that needs modifiers held (Ctrl+S: [`Binding::KeyChord`]). Which bindings a
//! press fires is decided when the key or button goes down, from the modifiers held then (either side's key counts):
//! of the set's bindings on that key whose modifiers are all held, the ones needing the most win. So with Ctrl+S bound,
//! a plain S does not fire on Ctrl+S, but with nothing bound to Shift+W a plain W still fires while Shift is held (run
//! on Shift, walk on W). The press stays as it was decided until the key is let go: letting go of Ctrl first does not
//! release Ctrl+S, and pressing Ctrl while S is held does not make it Ctrl+S. Losing the window focus releases the keys and mouse buttons (their release events will not
//! arrive); a pad that goes away releases its controls. Auto-repeated key presses are ignored. Changing bindings,
//! the deadzone or the threshold takes effect at once but makes no pressed or released edge.
//!
//! For a controls screen: [`Actions::save`] and [`Actions::load`] write and read the bindings as text (the format is
//! in [`text`]), [`Actions::conflicts`] finds the actions already using an input, and [`Actions::listen`] waits for
//! the player to press whatever they want to bind.
//!
//! ```
//! use brightkiln::actions::{Actions, Binding, RawInput};
//! use brightkiln::keys::BK_K_SPACE;
//!
//! let mut actions = Actions::new();
//! let jump = actions.add_button("jump").unwrap();
//! actions.bind(jump, Binding::Key(BK_K_SPACE)).unwrap();
//! actions.handle(RawInput::Key { key: BK_K_SPACE, down: true });
//! actions.update();
//! assert!(actions.pressed(jump) && actions.down(jump));
//! actions.update(); // still held: down, but no new press
//! assert!(!actions.pressed(jump) && actions.down(jump));
//! ```

pub(crate) mod label;
#[cfg(test)]
mod tests;
pub mod text;

pub use text::{key_name, MOUSE_NAMES};

use crate::gamepad::{
    Half, PadEvent, BK_PAD_AXIS_COUNT, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_COUNT,
    BK_PAD_EV_ADDED, BK_PAD_EV_AXIS, BK_PAD_EV_BUTTONDOWN, BK_PAD_EV_BUTTONUP, BK_PAD_EV_REMOVED,
};
use crate::keys::KEYS;
use crate::keys::{BK_K_LALT, BK_K_LCTRL, BK_K_LSHIFT, BK_K_LSUPER, BK_K_RALT, BK_K_RCTRL, BK_K_RSHIFT, BK_K_RSUPER};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::BitOr;

/// How far an axis must be pushed to count as down, unless set otherwise.
pub const BK_ACTION_DEFAULT_THRESHOLD: f32 = 0.5;
/// The longest action name, in bytes.
pub const BK_ACTION_MAX_NAME: usize = 64;
/// The most bindings one action can have.
pub const BK_ACTION_MAX_BINDINGS: usize = 32;
/// The highest mouse button a binding can name (1 left, 2 middle, 3 right, 4 back, 5 forward).
pub const BK_ACTION_MAX_MOUSE_BUTTON: i32 = 5;
/// How far a pad axis must be pushed for [`Actions::listen`] to hear it.
pub const BK_ACTION_LISTEN_PUSH: f32 = 0.5;

/// Shift held: a bit of an event's `mods`, of `bk_ui_key`'s and of [`Mods`] (one set of bits everywhere since 0.37).
pub const BK_MOD_SHIFT: u32 = 1;
/// Ctrl.
pub const BK_MOD_CTRL: u32 = 2;
/// Alt (Option on macOS).
pub const BK_MOD_ALT: u32 = 4;
/// The Command key on macOS, the Windows key elsewhere.
pub const BK_MOD_SUPER: u32 = 8;

/// Modifier keys held, or needed by a chord ([`Binding::KeyChord`], [`Binding::MouseChord`]). Either side's key
/// counts: left or right Ctrl is `CTRL`, and so on. Combine them with `|`. The bits are `BK_MOD_*`, as in a window
/// event's `mods`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(u32);

impl Mods {
    /// No modifiers.
    pub const NONE: Mods = Mods(0);
    /// Ctrl.
    pub const CTRL: Mods = Mods(BK_MOD_CTRL);
    /// Shift.
    pub const SHIFT: Mods = Mods(BK_MOD_SHIFT);
    /// Alt (Option on macOS).
    pub const ALT: Mods = Mods(BK_MOD_ALT);
    /// The Command key on a Mac, the Windows key on a PC.
    pub const SUPER: Mods = Mods(BK_MOD_SUPER);
    /// Every modifier.
    pub const ALL: Mods = Mods(BK_MOD_SHIFT | BK_MOD_CTRL | BK_MOD_ALT | BK_MOD_SUPER);

    /// The modifiers from their bits (`BK_MOD_*`: `SHIFT` 1, `CTRL` 2, `ALT` 4, `SUPER` 8), or `None` if other bits are set.
    pub fn from_bits(bits: u32) -> Option<Mods> {
        (bits & !Mods::ALL.0 == 0).then_some(Mods(bits))
    }

    /// The modifiers among `bits`, any other bit left out.
    #[cfg(feature = "window")]
    pub(crate) fn known(bits: u32) -> Mods {
        Mods(bits & Mods::ALL.0)
    }

    /// The modifier bits (`BK_MOD_*`).
    pub fn bits(self) -> u32 {
        self.0
    }

    /// Are all of `other`'s modifiers in these?
    pub fn contains(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    /// True when no modifier is held.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// How many modifiers.
    pub fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// The modifier the key is (`BK_K_LCTRL` and `BK_K_RCTRL` are `CTRL`...), or `NONE` for any other key.
    pub fn of_key(key: i32) -> Mods {
        match key {
            BK_K_LCTRL | BK_K_RCTRL => Mods::CTRL,
            BK_K_LSHIFT | BK_K_RSHIFT => Mods::SHIFT,
            BK_K_LALT | BK_K_RALT => Mods::ALT,
            BK_K_LSUPER | BK_K_RSUPER => Mods::SUPER,
            _ => Mods::NONE,
        }
    }
}

impl BitOr for Mods {
    type Output = Mods;
    fn bitor(self, o: Mods) -> Mods {
        Mods(self.0 | o.0)
    }
}

/// The modifiers the held keys make.
fn mods_of<'a>(keys: impl Iterator<Item = &'a i32>) -> Mods {
    keys.fold(Mods::NONE, |m, &k| m | Mods::of_key(k))
}

/// Names an action. Ids are handed out in order (0, 1, 2...) and stay valid for the life of the [`Actions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(pub(crate) u32);

impl ActionId {
    /// The id's number (its position in [`Actions::ids`]).
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Whether an action is a button or an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Pressed or not, with presses and releases.
    Button,
    /// A value from -1 to 1.
    Axis,
}

/// One input an action is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A key (`BK_K_*`).
    Key(i32),
    /// A mouse button, 1 to [`BK_ACTION_MAX_MOUSE_BUTTON`].
    Mouse(i32),
    /// A standard pad button (`BK_PAD_BUTTON_*`).
    PadButton(i32),
    /// A standard pad axis (`BK_PAD_AXIS_*`), whole or one half of it.
    PadAxis(i32, Half),
    /// Two keys acting as an axis: the first reads -1, the second +1. Axis actions only.
    Keys(i32, i32),
    /// Two pad buttons acting as an axis: the first reads -1, the second +1. Axis actions only.
    PadButtons(i32, i32),
    /// A key pressed while the modifiers are held (Ctrl+S is `KeyChord(Mods::CTRL, BK_K_S)`). The modifiers must not
    /// be `NONE` (that is [`Key`](Self::Key)), and the key must not be a modifier itself.
    KeyChord(Mods, i32),
    /// A mouse button pressed while the modifiers are held (Shift+left click is `MouseChord(Mods::SHIFT, 1)`).
    MouseChord(Mods, i32),
}

fn mods_ok(m: Mods) -> Result<(), String> {
    if m.is_empty() || !Mods::ALL.contains(m) {
        return Err("a chord needs one or more modifiers (ctrl, shift, alt, super)".into());
    }
    Ok(())
}

fn mouse_ok(m: i32) -> Result<(), String> {
    if (1..=BK_ACTION_MAX_MOUSE_BUTTON).contains(&m) {
        Ok(())
    } else {
        Err(format!("{m} is not a mouse button (1 to {BK_ACTION_MAX_MOUSE_BUTTON})"))
    }
}

fn key_ok(k: i32) -> Result<(), String> {
    if KEYS.iter().any(|i| i.code == k) {
        Ok(())
    } else {
        Err(format!("{k} is not a key code"))
    }
}

fn pad_button_ok(b: i32) -> Result<(), String> {
    if (0..BK_PAD_BUTTON_COUNT).contains(&b) {
        Ok(())
    } else {
        Err(format!("{b} is not a pad button"))
    }
}

impl Binding {
    /// Check that the binding names real inputs.
    pub fn validate(&self) -> Result<(), ActionsError> {
        match *self {
            Binding::Key(k) => key_ok(k).map_err(ActionsError::from),
            Binding::Mouse(m) => mouse_ok(m).map_err(ActionsError::from),
            Binding::KeyChord(mods, k) => {
                mods_ok(mods)?;
                key_ok(k)?;
                if !Mods::of_key(k).is_empty() {
                    return Err("a modifier key cannot be the key of a chord (bind it on its own)".into());
                }
                Ok(())
            }
            Binding::MouseChord(mods, m) => {
                mods_ok(mods)?;
                mouse_ok(m).map_err(ActionsError::from)
            }
            Binding::PadButton(b) => pad_button_ok(b).map_err(ActionsError::from),
            Binding::PadAxis(a, _) if (0..BK_PAD_AXIS_COUNT).contains(&a) => Ok(()),
            Binding::PadAxis(a, _) => Err(format!("{a} is not a pad axis").into()),
            Binding::Keys(n, p) => {
                key_ok(n)?;
                key_ok(p)?;
                if n == p {
                    return Err("the two keys of a pair must differ".into());
                }
                Ok(())
            }
            Binding::PadButtons(n, p) => {
                pad_button_ok(n)?;
                pad_button_ok(p)?;
                if n == p {
                    return Err("the two buttons of a pair must differ".into());
                }
                Ok(())
            }
        }
    }

    /// Is this a pair (which only axis actions take)?
    pub fn is_pair(&self) -> bool {
        matches!(self, Binding::Keys(..) | Binding::PadButtons(..))
    }

    /// The same binding with a half of a pad axis widened to the whole axis (anything else is unchanged). What
    /// [`Actions::listen`] hears from a stick is the half it was pushed along; an axis action usually wants the whole
    /// (which [`Actions::listen_for`] gives it).
    pub fn whole(self) -> Binding {
        match self {
            Binding::PadAxis(a, _) => Binding::PadAxis(a, Half::Whole),
            b => b,
        }
    }

    /// The single inputs the binding reads (one, or two for a pair).
    fn inputs(&self) -> [Option<Binding>; 2] {
        match *self {
            Binding::Keys(n, p) => [Some(Binding::Key(n)), Some(Binding::Key(p))],
            Binding::PadButtons(n, p) => [Some(Binding::PadButton(n)), Some(Binding::PadButton(p))],
            b => [Some(b), None],
        }
    }

    /// Do the two bindings read any input in common (a key, a mouse or pad button, or the same part of a pad axis)?
    /// A chord only overlaps the same chord: Ctrl+S and a plain S never fire on the same press.
    pub fn overlaps(&self, other: &Binding) -> bool {
        let same = |x: &Binding, y: &Binding| match (*x, *y) {
            (Binding::PadAxis(a, h), Binding::PadAxis(b, g)) => {
                a == b && (h == g || h == Half::Whole || g == Half::Whole)
            }
            _ => x == y,
        };
        self.inputs().iter().flatten().any(|x| other.inputs().iter().flatten().any(|y| same(x, y)))
    }
}

/// One change of input, in a form that does not depend on where it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawInput {
    /// A key went down or up.
    Key {
        /// The key code (`BK_K_*`).
        key: i32,
        /// True for a press.
        down: bool,
    },
    /// A mouse button went down or up.
    Mouse {
        /// The button (1 left, 2 middle, 3 right, ...).
        button: i32,
        /// True for a press.
        down: bool,
    },
    /// A pad's standard button went down or up.
    PadButton {
        /// The pad's id.
        pad: u32,
        /// The button (`BK_PAD_BUTTON_*`).
        button: i32,
        /// True for a press.
        down: bool,
    },
    /// The axis's new value (after the pad's deadzone), -1..1 (triggers 0..1).
    PadAxis {
        /// The pad's id.
        pad: u32,
        /// The axis (`BK_PAD_AXIS_*`).
        axis: i32,
        /// The axis's value.
        value: f32,
    },
    /// A pad was connected.
    PadAdded {
        /// The pad's id.
        pad: u32,
    },
    /// Releases everything the pad was holding.
    PadRemoved {
        /// The pad's id.
        pad: u32,
    },
    /// The window lost the focus: releases every key and mouse button.
    FocusLost,
}

#[derive(Clone, Copy, Default)]
struct PadState {
    buttons: u32,
    axes: [f32; BK_PAD_AXIS_COUNT as usize],
}

struct Action {
    name: String,
    kind: ActionKind,
    bindings: Vec<Binding>,
    deadzone: f32,
    threshold: f32,
    // As of the last input.
    live_down: bool,
    live_value: f32,
    pend_pressed: bool,
    pend_released: bool,
    // As of the last update (what the reads answer).
    down: bool,
    pressed: bool,
    released: bool,
    value: f32,
}

/// Listening for the next input, and the inputs heard that are held back until let go.
#[derive(Default)]
struct Listen {
    on: bool,
    /// The kind of action the input is for ([`Actions::listen_for`]), if any.
    want: Option<ActionKind>,
    heard: Option<Binding>,
    /// A modifier key pressed while listening: heard when let go, unless something else is heard first.
    alone: Option<i32>,
    keys: HashSet<i32>,
    mouse: u32,
    pad_buttons: HashSet<(u32, i32)>,
    pad_axes: HashSet<(u32, i32)>,
}

/// A set of named actions and the input state behind them.
#[derive(Default)]
pub struct Actions {
    actions: Vec<Action>,
    by_name: HashMap<String, ActionId>,
    /// The keys held, each with the modifiers held when it went down.
    keys: HashMap<i32, Mods>,
    mouse: u32,
    /// The modifiers held when each mouse button went down.
    mouse_mods: [Mods; 32],
    pads: BTreeMap<u32, PadState>,
    /// The one pad read ([`Actions::set_pad`]), or `None` for every pad.
    pad: Option<u32>,
    pad_lost: bool,
    listen: Listen,
}

fn name_ok(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > BK_ACTION_MAX_NAME {
        return Err(format!("an action name must be 1 to {BK_ACTION_MAX_NAME} bytes long"));
    }
    if !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')) {
        return Err(format!("action name {name:?}: use letters, digits, '_', '-' and '.' only"));
    }
    Ok(())
}

fn apply_deadzone(v: f32, dz: f32) -> f32 {
    let m = v.abs();
    if m <= dz {
        0.0
    } else {
        (v.signum() * (m - dz) / (1.0 - dz)).clamp(-1.0, 1.0)
    }
}

impl Actions {
    /// An empty set of actions.
    pub fn new() -> Self {
        Self::default()
    }

    fn add(&mut self, name: &str, kind: ActionKind) -> Result<ActionId, String> {
        name_ok(name)?;
        if self.by_name.contains_key(name) {
            return Err(format!("there is already an action called {name:?}"));
        }
        let id = ActionId(self.actions.len() as u32);
        self.actions.push(Action {
            name: name.to_string(),
            kind,
            bindings: Vec::new(),
            deadzone: 0.0,
            threshold: BK_ACTION_DEFAULT_THRESHOLD,
            live_down: false,
            live_value: 0.0,
            pend_pressed: false,
            pend_released: false,
            down: false,
            pressed: false,
            released: false,
            value: 0.0,
        });
        self.by_name.insert(name.to_string(), id);
        Ok(id)
    }

    /// Add a button action with no bindings. Names are letters, digits, `_`, `-` and `.`, and must be unique.
    pub fn add_button(&mut self, name: &str) -> Result<ActionId, ActionsError> {
        self.add(name, ActionKind::Button).map_err(ActionsError::from)
    }

    /// Add an axis action with no bindings.
    pub fn add_axis(&mut self, name: &str) -> Result<ActionId, ActionsError> {
        self.add(name, ActionKind::Axis).map_err(ActionsError::from)
    }

    /// The action with this name.
    pub fn id(&self, name: &str) -> Option<ActionId> {
        self.by_name.get(name).copied()
    }

    /// Every action, in the order they were added.
    pub fn ids(&self) -> impl Iterator<Item = ActionId> {
        (0..self.actions.len() as u32).map(ActionId)
    }

    /// How many actions there are.
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// True when there are no actions.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    fn get(&self, id: ActionId) -> Option<&Action> {
        self.actions.get(id.index())
    }

    fn need(&mut self, id: ActionId) -> Result<&mut Action, String> {
        self.actions.get_mut(id.index()).ok_or_else(|| format!("no action with id {}", id.0))
    }

    /// An action's name.
    pub fn name(&self, id: ActionId) -> Option<&str> {
        self.get(id).map(|a| a.name.as_str())
    }

    /// An action's kind.
    pub fn kind(&self, id: ActionId) -> Option<ActionKind> {
        self.get(id).map(|a| a.kind)
    }

    /// The action's bindings, in the order they were added (empty for an unknown id).
    pub fn bindings(&self, id: ActionId) -> &[Binding] {
        self.get(id).map_or(&[], |a| &a.bindings)
    }

    /// Add a binding. Binding an action to something it already has does nothing. Pairs only suit axis actions.
    pub fn bind(&mut self, id: ActionId, b: Binding) -> Result<(), ActionsError> {
        b.validate()?;
        let a = self.need(id)?;
        if b.is_pair() && a.kind == ActionKind::Button {
            return Err(format!("{:?} is a button action, and a pair of inputs only suits an axis", a.name).into());
        }
        if a.bindings.contains(&b) {
            return Ok(());
        }
        if a.bindings.len() >= BK_ACTION_MAX_BINDINGS {
            return Err(format!("an action can have at most {BK_ACTION_MAX_BINDINGS} bindings").into());
        }
        a.bindings.push(b);
        self.refresh();
        Ok(())
    }

    /// Remove a binding. Returns whether the action had it.
    pub fn unbind(&mut self, id: ActionId, b: Binding) -> bool {
        let Some(a) = self.actions.get_mut(id.index()) else { return false };
        let before = a.bindings.len();
        a.bindings.retain(|x| *x != b);
        let had = a.bindings.len() != before;
        if had {
            self.refresh();
        }
        had
    }

    /// Remove all of an action's bindings.
    pub fn clear_bindings(&mut self, id: ActionId) {
        if let Some(a) = self.actions.get_mut(id.index()) {
            a.bindings.clear();
            self.refresh();
        }
    }

    /// Set an action's deadzone, from 0 up to but not including 1 (0 by default: the pads already have their own).
    /// Used by axis actions.
    pub fn set_deadzone(&mut self, id: ActionId, dz: f32) -> Result<(), ActionsError> {
        if !(0.0..1.0).contains(&dz) {
            return Err("a deadzone must be at least 0 and less than 1".into());
        }
        self.need(id)?.deadzone = dz;
        self.refresh();
        Ok(())
    }

    /// An axis action's deadzone.
    pub fn deadzone(&self, id: ActionId) -> Option<f32> {
        self.get(id).map(|a| a.deadzone)
    }

    /// Set how far an axis must be pushed to count as down, above 0 and at most 1
    /// ([`BK_ACTION_DEFAULT_THRESHOLD`] by default).
    pub fn set_threshold(&mut self, id: ActionId, t: f32) -> Result<(), ActionsError> {
        if !(t > 0.0 && t <= 1.0) {
            return Err("a threshold must be above 0 and at most 1".into());
        }
        self.need(id)?.threshold = t;
        self.refresh();
        Ok(())
    }

    /// A button action's threshold (the axis value that counts as pressed).
    pub fn threshold(&self, id: ActionId) -> Option<f32> {
        self.get(id).map(|a| a.threshold)
    }

    /// Read only pad `pad` (an id from the gamepads), or every pad with `None` (the default). For local multiplayer:
    /// one `Actions` per player, each fed every event. The keyboard and mouse are read as usual, and
    /// [`listen`](Self::listen) hears only this pad. Takes effect at once but makes no pressed or released edge.
    ///
    /// If the pad goes away its controls read as released or at rest, [`pad_lost`](Self::pad_lost) turns true, and
    /// the set keeps waiting for that pad: no other pad takes its place. A pad that comes back has a new id (ids are
    /// never reused), so the game assigns it again, e.g. with a "press a button to join" screen.
    pub fn set_pad(&mut self, pad: Option<u32>) {
        self.pad = pad;
        self.pad_lost = false;
        self.refresh();
    }

    /// The one pad this set reads, or `None` for every pad.
    pub fn pad(&self) -> Option<u32> {
        self.pad
    }

    /// Has the pad given to [`set_pad`](Self::set_pad) gone away (its removal handled) since it was set?
    pub fn pad_lost(&self) -> bool {
        self.pad_lost
    }

    // ---- input ----

    /// Take one change of input into account.
    pub fn handle(&mut self, input: RawInput) {
        let Some(input) = self.screen(input) else { return };
        if self.apply(input) {
            for i in 0..self.actions.len() {
                let (value, down) = self.evaluate(&self.actions[i]);
                let a = &mut self.actions[i];
                if down && !a.live_down {
                    a.pend_pressed = true;
                }
                if !down && a.live_down {
                    a.pend_released = true;
                }
                a.live_down = down;
                a.live_value = value;
            }
        }
    }

    /// Take a window event into account (keys, mouse buttons and focus; other events are ignored).
    #[cfg(feature = "window")]
    pub fn handle_event(&mut self, e: &crate::InputEvent) {
        use crate::{BK_EV_FOCUSLOST, BK_EV_KEYDOWN, BK_EV_KEYUP, BK_EV_MOUSEDOWN, BK_EV_MOUSEUP};
        let input = match e.kind {
            BK_EV_KEYDOWN if e.c == 0 => RawInput::Key { key: e.a, down: true },
            BK_EV_KEYUP => RawInput::Key { key: e.a, down: false },
            BK_EV_MOUSEDOWN => RawInput::Mouse { button: e.a, down: true },
            BK_EV_MOUSEUP => RawInput::Mouse { button: e.a, down: false },
            BK_EV_FOCUSLOST => RawInput::FocusLost,
            _ => return,
        };
        self.handle(input);
    }

    /// Take a gamepad event into account.
    pub fn handle_pad(&mut self, e: &PadEvent) {
        let (pad, control) = (e.pad, e.control);
        let input = match e.kind {
            BK_PAD_EV_ADDED => RawInput::PadAdded { pad },
            BK_PAD_EV_REMOVED => RawInput::PadRemoved { pad },
            BK_PAD_EV_BUTTONDOWN => RawInput::PadButton { pad, button: control, down: true },
            BK_PAD_EV_BUTTONUP => RawInput::PadButton { pad, button: control, down: false },
            BK_PAD_EV_AXIS => RawInput::PadAxis { pad, axis: control, value: e.value },
            _ => return,
        };
        self.handle(input);
    }

    /// Change the input state; returns whether anything changed.
    fn apply(&mut self, input: RawInput) -> bool {
        match input {
            RawInput::Key { key, down } => {
                if key == 0 {
                    false
                } else if down {
                    if self.keys.contains_key(&key) {
                        return false;
                    }
                    let mods = mods_of(self.keys.keys());
                    self.keys.insert(key, mods);
                    true
                } else {
                    self.keys.remove(&key).is_some()
                }
            }
            RawInput::Mouse { button, down } => {
                if !(1..=32).contains(&button) {
                    return false;
                }
                let before = self.mouse;
                let bit = 1u32 << (button - 1);
                if down {
                    if self.mouse & bit == 0 {
                        self.mouse_mods[(button - 1) as usize] = mods_of(self.keys.keys());
                    }
                    self.mouse |= bit;
                } else {
                    self.mouse &= !bit;
                }
                before != self.mouse
            }
            RawInput::PadButton { pad, button, down } => {
                if !(0..BK_PAD_BUTTON_COUNT).contains(&button) {
                    return false;
                }
                let p = self.pads.entry(pad).or_default();
                let before = p.buttons;
                if down {
                    p.buttons |= 1 << button;
                } else {
                    p.buttons &= !(1 << button);
                }
                before != p.buttons
            }
            RawInput::PadAxis { pad, axis, value } => {
                if !(0..BK_PAD_AXIS_COUNT).contains(&axis) {
                    return false;
                }
                let v = if value.is_nan() { 0.0 } else { value.clamp(-1.0, 1.0) };
                let slot = &mut self.pads.entry(pad).or_default().axes[axis as usize];
                let changed = *slot != v;
                *slot = v;
                changed
            }
            RawInput::PadAdded { pad } => {
                self.pads.entry(pad).or_default();
                false
            }
            RawInput::PadRemoved { pad } => {
                if self.pad == Some(pad) {
                    self.pad_lost = true;
                }
                self.pads.remove(&pad).is_some()
            }
            RawInput::FocusLost => {
                let had = !self.keys.is_empty() || self.mouse != 0;
                self.keys.clear();
                self.mouse = 0;
                had
            }
        }
    }

    /// Listening and held-back inputs: what of `input` goes on to the actions.
    fn screen(&mut self, input: RawInput) -> Option<RawInput> {
        let only = self.pad;
        let mine = |pad: u32| only.is_none_or(|p| p == pad);
        let l = &mut self.listen;
        // The modifiers held now, counting those held back.
        let mods = mods_of(self.keys.keys().chain(l.keys.iter()));
        match input {
            RawInput::Key { key, down } => {
                if l.keys.contains(&key) {
                    if !down {
                        l.keys.remove(&key);
                        if l.on && l.alone == Some(key) {
                            l.hear(Binding::Key(key));
                        }
                    }
                    return None;
                }
                if down && l.on && !self.keys.contains_key(&key) && key_ok(key).is_ok() {
                    l.keys.insert(key);
                    if !Mods::of_key(key).is_empty() {
                        // Perhaps the start of a chord: heard when let go, if nothing else is heard first.
                        l.alone = Some(key);
                    } else if mods.is_empty() {
                        l.hear(Binding::Key(key));
                    } else {
                        l.hear(Binding::KeyChord(mods, key));
                    }
                    return None;
                }
            }
            RawInput::Mouse { button, down } if (1..=32).contains(&button) => {
                let bit = 1u32 << (button - 1);
                if l.mouse & bit != 0 {
                    if !down {
                        l.mouse &= !bit;
                    }
                    return None;
                }
                if down && l.on && self.mouse & bit == 0 && button <= BK_ACTION_MAX_MOUSE_BUTTON {
                    l.mouse |= bit;
                    l.hear(if mods.is_empty() { Binding::Mouse(button) } else { Binding::MouseChord(mods, button) });
                    return None;
                }
            }
            RawInput::PadButton { pad, button, down } if (0..BK_PAD_BUTTON_COUNT).contains(&button) => {
                if l.pad_buttons.contains(&(pad, button)) {
                    if !down {
                        l.pad_buttons.remove(&(pad, button));
                    }
                    return None;
                }
                let held = self.pads.get(&pad).is_some_and(|p| p.buttons & (1 << button) != 0);
                if down && l.on && !held && mine(pad) {
                    l.pad_buttons.insert((pad, button));
                    l.hear(Binding::PadButton(button));
                    return None;
                }
            }
            RawInput::PadAxis { pad, axis, value } if (0..BK_PAD_AXIS_COUNT).contains(&axis) => {
                let v = if value.is_nan() { 0.0 } else { value.clamp(-1.0, 1.0) };
                if l.pad_axes.contains(&(pad, axis)) {
                    if v.abs() < BK_ACTION_LISTEN_PUSH {
                        l.pad_axes.remove(&(pad, axis));
                        return Some(input);
                    }
                    return None;
                }
                let old = self.pads.get(&pad).map_or(0.0, |p| p.axes[axis as usize]);
                // A fresh push: past the mark now, and not past it the same way before.
                if l.on && mine(pad) && v.abs() >= BK_ACTION_LISTEN_PUSH && old * v.signum() < BK_ACTION_LISTEN_PUSH {
                    let trigger = axis == BK_PAD_AXIS_TRIGGERLEFT || axis == BK_PAD_AXIS_TRIGGERRIGHT;
                    let half = if trigger || l.want == Some(ActionKind::Axis) {
                        Half::Whole
                    } else if v > 0.0 {
                        Half::Positive
                    } else {
                        Half::Negative
                    };
                    l.pad_axes.insert((pad, axis));
                    l.hear(Binding::PadAxis(axis, half));
                    // The axis counts as at rest until it is let go.
                    return Some(RawInput::PadAxis { pad, axis, value: 0.0 });
                }
            }
            RawInput::PadRemoved { pad } => {
                l.pad_buttons.retain(|&(p, _)| p != pad);
                l.pad_axes.retain(|&(p, _)| p != pad);
            }
            RawInput::FocusLost => {
                l.keys.clear();
                l.mouse = 0;
            }
            _ => {}
        }
        Some(input)
    }

    /// Does a binding on this key (or mouse button) needing more modifiers than `m`, all of which are in `held`,
    /// outrank `m`?
    fn outranked(&self, mouse: bool, code: i32, m: Mods, held: Mods) -> bool {
        self.actions.iter().flat_map(|a| &a.bindings).any(|b| match *b {
            Binding::KeyChord(m2, k) if !mouse && k == code => held.contains(m2) && m2.count() > m.count(),
            Binding::MouseChord(m2, b) if mouse && b == code => held.contains(m2) && m2.count() > m.count(),
            _ => false,
        })
    }

    /// Is the key held, and was its press decided for a binding needing modifiers `m`?
    fn key(&self, k: i32, m: Mods) -> f32 {
        match self.keys.get(&k) {
            Some(&held) if held.contains(m) && !self.outranked(false, k, m, held) => 1.0,
            _ => 0.0,
        }
    }

    fn mouse(&self, b: i32, m: Mods) -> f32 {
        let held = self.mouse_mods[(b - 1) as usize];
        if self.mouse & (1 << (b - 1)) != 0 && held.contains(m) && !self.outranked(true, b, m, held) {
            1.0
        } else {
            0.0
        }
    }

    /// The pads this set reads.
    fn my_pads(&self) -> impl Iterator<Item = &PadState> {
        self.pads.iter().filter(|(&id, _)| self.pad.is_none_or(|p| p == id)).map(|(_, p)| p)
    }

    fn pad_button(&self, b: i32) -> f32 {
        if self.my_pads().any(|p| p.buttons & (1 << b) != 0) {
            1.0
        } else {
            0.0
        }
    }

    /// One binding's reading, before the action's deadzone.
    fn binding_value(&self, b: &Binding) -> f32 {
        match *b {
            Binding::Key(k) => self.key(k, Mods::NONE),
            Binding::KeyChord(m, k) => self.key(k, m),
            Binding::Mouse(b) => self.mouse(b, Mods::NONE),
            Binding::MouseChord(m, b) => self.mouse(b, m),
            Binding::PadButton(btn) => self.pad_button(btn),
            Binding::PadAxis(ax, half) => {
                let mut best = 0.0f32;
                for p in self.my_pads() {
                    let v = p.axes[ax as usize];
                    let v = match half {
                        Half::Whole => v,
                        Half::Positive => v.max(0.0),
                        Half::Negative => (-v).max(0.0),
                    };
                    if v.abs() > best.abs() {
                        best = v;
                    }
                }
                best
            }
            Binding::Keys(n, p) => self.key(p, Mods::NONE) - self.key(n, Mods::NONE),
            Binding::PadButtons(n, p) => self.pad_button(p) - self.pad_button(n),
        }
    }

    /// An action's (value, down) for the current input state.
    fn evaluate(&self, a: &Action) -> (f32, bool) {
        let mut raw = 0.0f32;
        for b in &a.bindings {
            let v = self.binding_value(b);
            if v.abs() > raw.abs() {
                raw = v;
            }
        }
        match a.kind {
            ActionKind::Button => {
                let down = raw.abs() >= a.threshold;
                (if down { 1.0 } else { 0.0 }, down)
            }
            ActionKind::Axis => {
                let v = apply_deadzone(raw, a.deadzone);
                (v, v.abs() >= a.threshold)
            }
        }
    }

    /// Re-read the actions after their settings changed, without making an edge. All of them, as a new chord can
    /// outrank another action's binding on the same key.
    fn refresh(&mut self) {
        for i in 0..self.actions.len() {
            let (value, down) = self.evaluate(&self.actions[i]);
            let a = &mut self.actions[i];
            a.live_value = value;
            a.live_down = down;
        }
    }

    /// Start a new frame: from now until the next call, the reads answer for the input handled so far.
    pub fn update(&mut self) {
        for a in &mut self.actions {
            a.down = a.live_down;
            a.value = a.live_value;
            a.pressed = std::mem::take(&mut a.pend_pressed);
            a.released = std::mem::take(&mut a.pend_released);
        }
    }

    // ---- rebinding ----

    /// The actions with a binding that reads any input `b` reads (a key, a mouse or pad button, or the same part of a
    /// pad axis; see [`Binding::overlaps`]), in id order. A controls screen can use this to warn about, or undo, a
    /// clash before binding `b` somewhere else.
    pub fn conflicts(&self, b: Binding) -> Vec<ActionId> {
        self.ids().filter(|&id| self.bindings(id).iter().any(|x| x.overlaps(&b))).collect()
    }

    /// Start listening for the next fresh input, for a controls screen: a key or mouse button (1 to
    /// [`BK_ACTION_MAX_MOUSE_BUTTON`]) going down, a pad button going down, or a pad axis pushed at least
    /// [`BK_ACTION_LISTEN_PUSH`] either way from below that mark (on any pad). Anything already held when listening
    /// starts does not count until it is let go and pressed again. The first such input is heard as soon as it is
    /// handled (no need to wait for [`update`](Self::update)): [`take_listened`](Self::take_listened) then returns it
    /// as a binding and listening stops. A stick is heard as the half it was pushed along (`PadAxis(axis, Positive)`
    /// or `Negative`; [`Binding::whole`] widens it) and a trigger as the whole axis. A key or mouse button pressed
    /// while modifier keys are held is heard as a chord (`KeyChord`, `MouseChord`); a modifier key is heard (as a
    /// plain key) when it is let go with nothing heard since it went down, so it can start a chord instead. With
    /// [`set_pad`](Self::set_pad) only that pad is heard.
    ///
    /// The input heard does not reach the actions: it fires nothing, and counts as not held (a pad axis as at rest)
    /// until it is let go (a key or button released, an axis back under the mark), so binding it at once makes no
    /// edge either. Every other input goes on to the actions as usual. Calling `listen` again starts over and
    /// forgets anything heard and not yet taken.
    pub fn listen(&mut self) {
        self.listen.on = true;
        self.listen.want = None;
        self.listen.heard = None;
        self.listen.alone = None;
    }

    /// Like [`listen`](Self::listen), but what is heard suits the action `id`: for an axis action a stick is heard
    /// as the whole axis (`PadAxis(axis, Whole)`), for a button action as the half it was pushed along. Everything
    /// else is heard as by `listen`. An error (and no listening) for an unknown id.
    pub fn listen_for(&mut self, id: ActionId) -> Result<(), ActionsError> {
        let kind = self.need(id)?.kind;
        self.listen();
        self.listen.want = Some(kind);
        Ok(())
    }

    /// Is [`listen`](Self::listen) still waiting for an input?
    pub fn listening(&self) -> bool {
        self.listen.on
    }

    /// Stop listening without hearing anything (an input heard and not yet taken is dropped too).
    pub fn cancel_listen(&mut self) {
        self.listen.on = false;
        self.listen.heard = None;
    }

    /// The input [`listen`](Self::listen) heard, once (later calls return `None` until it hears another).
    pub fn take_listened(&mut self) -> Option<Binding> {
        self.listen.heard.take()
    }

    // ---- reads (as of the last update; false / 0 for an unknown id) ----

    /// Is the action held?
    pub fn down(&self, id: ActionId) -> bool {
        self.get(id).is_some_and(|a| a.down)
    }

    /// Did the action go down since the update before (even if it has been released again)?
    pub fn pressed(&self, id: ActionId) -> bool {
        self.get(id).is_some_and(|a| a.pressed)
    }

    /// Did the action go up since the update before (even if it has been pressed again)?
    pub fn released(&self, id: ActionId) -> bool {
        self.get(id).is_some_and(|a| a.released)
    }

    /// The action's value: -1..1 for an axis, 0 or 1 for a button.
    pub fn value(&self, id: ActionId) -> f32 {
        self.get(id).map_or(0.0, |a| a.value)
    }

    /// Two axis actions read as a direction, shortened to length 1 if longer (so diagonals are not faster).
    pub fn vector(&self, x: ActionId, y: ActionId) -> (f32, f32) {
        let (vx, vy) = (self.value(x), self.value(y));
        let len = vx.hypot(vy);
        if len > 1.0 {
            (vx / len, vy / len)
        } else {
            (vx, vy)
        }
    }
}

impl Listen {
    fn hear(&mut self, b: Binding) {
        self.on = false;
        self.alone = None;
        self.heard = Some(b);
    }
}

crate::error::area_error!(
    /// What went wrong in an [`Actions`] call or reading actions text (0.36: was a `String`): a
    /// [`kind`](crate::ErrorKind) and a message (always [`Invalid`](crate::ErrorKind::Invalid) so far).
    ActionsError
);
