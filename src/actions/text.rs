//! Bindings text: a set of actions and their bindings written out, to save a player's controls and load them back.
//! The format is brightkiln's own, in the style of the gamepad mapping text.
//!
//! ```text
//! # One action per line: its kind, its name, optional settings, then its bindings.
//! button jump = key space, pad south, mouse left
//! axis move_x (deadzone 0.2) = keys a d, pad left_x, pads dpad_left dpad_right
//! axis throttle = pad trigger_right
//! button menu_down (threshold 0.7) = pad left_y+, key down
//! button unused = none
//! button save = key ctrl+s, key super+s
//! button select_all = mouse shift+left
//! ```
//!
//! - Lines may also be separated by `;`. `#` starts a comment, which runs to the end of the line (or the next `;`).
//!   Blank lines are skipped.
//! - A line is `button NAME` or `axis NAME`, then optionally `(deadzone D, threshold T)` (either or both, in any
//!   order; a setting left out takes its default, 0 and 0.5), then `=` and the bindings separated by `,`, or `none`.
//! - Bindings: `key K` (the key's Python constant name in lower case, without `K_`: `space`, `a`, `lshift`, `kp0`,
//!   `semicolon`...), `mouse M` (`left`, `middle`, `right`, `back`, `forward`), `pad B` (a standard pad button or
//!   axis named as the Python module names it: `south`, `dpad_up`, `left_x`, `trigger_right`...; `left_y+` / `left_y-`
//!   for one half of an axis), and for axis actions `keys NEG POS` and `pads NEG POS` (the first reads -1, the second
//!   +1).
//! - Chords: modifiers joined to a key or mouse button with `+`, in any order: `key ctrl+s`, `key ctrl+shift+z`,
//!   `mouse alt+left`. The modifiers are `ctrl`, `shift`, `alt` and `super` (Command on a Mac); either side's key
//!   counts. A chord's key cannot be a modifier key, and pairs and pad bindings take no modifiers. Saved text writes
//!   them in the order ctrl, shift, alt, super.
//!
//! [`Actions::load`](super::Actions::load) reads a text: each action it lists gets exactly the kind, settings and
//! bindings given (its old bindings are replaced; an action not there yet is added), and actions it does not list are
//! left alone. A text with any error changes nothing. [`Actions::save`](super::Actions::save) writes every action in
//! id order, settings only where they differ from the defaults; loading that text into any set of actions gives each
//! listed action the same settings and bindings, and saving again gives the same text.

use super::{
    name_ok, ActionKind, Actions, ActionsError, Binding, Mods, BK_ACTION_DEFAULT_THRESHOLD, BK_ACTION_MAX_BINDINGS,
};
use crate::gamepad::{Half, AXIS_NAMES, BUTTON_NAMES};
use crate::keys::KEYS;
use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

/// The mouse buttons' names, from button 1.
pub const MOUSE_NAMES: [&str; 5] = ["left", "middle", "right", "back", "forward"];

/// A key's name in bindings text (its Python constant name in lower case, without `K_`).
pub fn key_name(code: i32) -> Option<String> {
    KEYS.iter().find(|k| k.code == code).map(|k| k.constant.trim_start_matches("K_").to_ascii_lowercase())
}

pub(crate) fn key_of(name: &str) -> Result<i32, String> {
    KEYS.iter()
        .find(|k| k.constant.strip_prefix("K_").is_some_and(|c| c.to_ascii_lowercase() == name))
        .map(|k| k.code)
        .ok_or_else(|| format!("\"{name}\" is not a key name (space, a, lshift, kp0, semicolon...)"))
}

/// The modifiers' names in bindings text, in the order saved text writes them.
pub const MOD_NAMES: [(&str, Mods); 4] =
    [("ctrl", Mods::CTRL), ("shift", Mods::SHIFT), ("alt", Mods::ALT), ("super", Mods::SUPER)];

/// Split `ctrl+shift+s` into the modifiers and the rest (`s`).
fn chord_of(word: &str) -> Result<(Mods, &str), String> {
    let mut parts: Vec<&str> = word.split('+').collect();
    let last = parts.pop().unwrap_or("");
    let mut mods = Mods::NONE;
    for p in parts {
        let m = MOD_NAMES
            .iter()
            .find(|(n, _)| *n == p)
            .map(|&(_, m)| m)
            .ok_or_else(|| format!("\"{p}\" in \"{word}\" is not a modifier (ctrl, shift, alt, super)"))?;
        if mods.contains(m) {
            return Err(format!("\"{word}\" names {p} twice"));
        }
        mods = mods | m;
    }
    if last.is_empty() {
        return Err(format!("\"{word}\" has nothing after the last \"+\""));
    }
    Ok((mods, last))
}

fn mods_text(m: Mods) -> String {
    MOD_NAMES.iter().filter(|(_, x)| m.contains(*x)).map(|(n, _)| format!("{n}+")).collect()
}

fn mouse_name(m: i32) -> String {
    let name = usize::try_from(m - 1).ok().and_then(|i| MOUSE_NAMES.get(i)).map(|s| s.to_string());
    name.unwrap_or_else(|| format!("#{m}"))
}

fn pad_button_of(name: &str) -> Result<i32, String> {
    BUTTON_NAMES
        .iter()
        .position(|&n| n == name)
        .map(|b| b as i32)
        .ok_or_else(|| format!("\"{name}\" is not a standard pad button (south, east, dpad_up...)"))
}

fn pad_control_of(name: &str) -> Result<Binding, String> {
    if let Ok(b) = pad_button_of(name) {
        return Ok(Binding::PadButton(b));
    }
    let (base, half) = if let Some(n) = name.strip_suffix('+') {
        (n, Half::Positive)
    } else if let Some(n) = name.strip_suffix('-') {
        (n, Half::Negative)
    } else {
        (name, Half::Whole)
    };
    AXIS_NAMES
        .iter()
        .position(|&n| n == base)
        .map(|a| Binding::PadAxis(a as i32, half))
        .ok_or_else(|| format!("\"{name}\" is not a standard pad button or axis (south, left_x, left_y+...)"))
}

fn num_name(code: i32, f: impl Fn(i32) -> Option<String>) -> String {
    f(code).unwrap_or_else(|| format!("#{code}"))
}

fn pad_button_name(b: i32) -> Option<String> {
    BUTTON_NAMES.get(usize::try_from(b).ok()?).map(|s| s.to_string())
}

impl fmt::Display for Binding {
    /// The binding as bindings text writes it (`key space`, `pad left_x+`, `keys a d`...). A binding naming an input
    /// that does not exist shows its number after `#`, which does not read back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Binding::Key(k) => write!(f, "key {}", num_name(k, key_name)),
            Binding::KeyChord(m, k) => write!(f, "key {}{}", mods_text(m), num_name(k, key_name)),
            Binding::Mouse(m) => write!(f, "mouse {}", mouse_name(m)),
            Binding::MouseChord(mods, m) => write!(f, "mouse {}{}", mods_text(mods), mouse_name(m)),
            Binding::PadButton(b) => write!(f, "pad {}", num_name(b, pad_button_name)),
            Binding::PadAxis(a, half) => {
                let name = num_name(a, |a| AXIS_NAMES.get(usize::try_from(a).ok()?).map(|s| s.to_string()));
                let sign = match half {
                    Half::Whole => "",
                    Half::Positive => "+",
                    Half::Negative => "-",
                };
                write!(f, "pad {name}{sign}")
            }
            Binding::Keys(n, p) => write!(f, "keys {} {}", num_name(n, key_name), num_name(p, key_name)),
            Binding::PadButtons(n, p) => {
                write!(f, "pads {} {}", num_name(n, pad_button_name), num_name(p, pad_button_name))
            }
        }
    }
}

impl FromStr for Binding {
    type Err = String;

    /// Read one binding as bindings text writes it (`key space`, `mouse left`, `pad south`, `pad left_y-`,
    /// `keys a d`, `pads dpad_left dpad_right`, `key ctrl+s`, `mouse shift+left`).
    fn from_str(s: &str) -> Result<Self, String> {
        let words: Vec<&str> = s.split_whitespace().collect();
        let want = |n: usize, form: &str| {
            if words.len() == n {
                Ok(())
            } else {
                Err(format!("\"{}\" is not \"{form}\"", words.join(" ")))
            }
        };
        let b = match words.first().copied() {
            Some("key") => {
                want(2, "key NAME")?;
                let (mods, k) = chord_of(words[1])?;
                let k = key_of(k)?;
                if mods.is_empty() {
                    Binding::Key(k)
                } else {
                    Binding::KeyChord(mods, k)
                }
            }
            Some("mouse") => {
                want(2, "mouse BUTTON")?;
                let (mods, name) = chord_of(words[1])?;
                let m =
                    MOUSE_NAMES.iter().position(|&n| n == name).ok_or_else(|| {
                        format!("\"{name}\" is not a mouse button (left, middle, right, back, forward)")
                    })? as i32
                        + 1;
                if mods.is_empty() {
                    Binding::Mouse(m)
                } else {
                    Binding::MouseChord(mods, m)
                }
            }
            Some("pad") => {
                want(2, "pad CONTROL")?;
                pad_control_of(words[1])?
            }
            Some("keys") => {
                want(3, "keys NEG POS")?;
                Binding::Keys(key_of(words[1])?, key_of(words[2])?)
            }
            Some("pads") => {
                want(3, "pads NEG POS")?;
                Binding::PadButtons(pad_button_of(words[1])?, pad_button_of(words[2])?)
            }
            _ => {
                return Err(format!(
                    "\"{}\" is not a binding (key, mouse, pad, keys or pads, then what to bind)",
                    words.join(" ")
                ))
            }
        };
        b.validate().map_err(|e| e.message)?;
        Ok(b)
    }
}

/// One line of a bindings text, checked.
struct Entry {
    kind: ActionKind,
    name: String,
    deadzone: f32,
    threshold: f32,
    bindings: Vec<Binding>,
}

fn setting(text: &str, what: &str, ok: impl Fn(f32) -> bool, rule: &str) -> Result<f32, String> {
    match text.parse::<f32>() {
        Ok(v) if ok(v) => Ok(v),
        _ => Err(format!("\"{text}\" is not a {what} ({rule})")),
    }
}

fn entry(line: &str) -> Result<Entry, String> {
    let (head, list) = line
        .split_once('=')
        .ok_or_else(|| format!("\"{line}\" is not \"button NAME = bindings\" or \"axis NAME = bindings\""))?;
    let head = head.trim();
    let (word, rest) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
    let kind = match word {
        "button" => ActionKind::Button,
        "axis" => ActionKind::Axis,
        _ => return Err(format!("\"{head}\" does not start with \"button\" or \"axis\" and a name")),
    };
    let rest = rest.trim();
    let (name, settings) = match rest.split_once('(') {
        Some((n, s)) => {
            let s = s
                .trim_end()
                .strip_suffix(')')
                .ok_or_else(|| format!("\"({s}\" has no closing \")\" before the \"=\""))?;
            (n.trim_end(), Some(s))
        }
        None => (rest, None),
    };
    name_ok(name)?;
    let mut e = Entry {
        kind,
        name: name.to_string(),
        deadzone: 0.0,
        threshold: BK_ACTION_DEFAULT_THRESHOLD,
        bindings: Vec::new(),
    };
    if let Some(settings) = settings {
        let (mut dz, mut th) = (false, false);
        for item in settings.split(',') {
            let words: Vec<&str> = item.split_whitespace().collect();
            match words[..] {
                ["deadzone", v] if !dz => {
                    dz = true;
                    e.deadzone = setting(v, "deadzone", |d| (0.0..1.0).contains(&d), "at least 0 and less than 1")?;
                }
                ["threshold", v] if !th => {
                    th = true;
                    e.threshold = setting(v, "threshold", |t| t > 0.0 && t <= 1.0, "above 0 and at most 1")?;
                }
                _ => {
                    return Err(format!(
                        "\"{}\" is not a setting (\"deadzone D\" or \"threshold T\", once each)",
                        item.trim()
                    ))
                }
            }
        }
    }
    let list = list.trim();
    if list != "none" {
        for item in list.split(',') {
            let b: Binding = item.parse()?;
            if b.is_pair() && kind == ActionKind::Button {
                return Err(format!("{:?} is a button action, and \"{b}\" only suits an axis", e.name));
            }
            if !e.bindings.contains(&b) {
                e.bindings.push(b);
            }
        }
        if e.bindings.len() > BK_ACTION_MAX_BINDINGS {
            return Err(format!("an action can have at most {BK_ACTION_MAX_BINDINGS} bindings"));
        }
    }
    Ok(e)
}

impl Actions {
    /// Every action and its bindings as bindings text (see the [`text`](crate::actions::text) module), one line each in id order.
    pub fn save(&self) -> String {
        let mut s = String::new();
        for a in &self.actions {
            s += match a.kind {
                ActionKind::Button => "button ",
                ActionKind::Axis => "axis ",
            };
            s += &a.name;
            let mut settings = Vec::new();
            if a.deadzone != 0.0 {
                settings.push(format!("deadzone {}", a.deadzone));
            }
            if a.threshold != BK_ACTION_DEFAULT_THRESHOLD {
                settings.push(format!("threshold {}", a.threshold));
            }
            if !settings.is_empty() {
                s += &format!(" ({})", settings.join(", "));
            }
            s += " = ";
            if a.bindings.is_empty() {
                s += "none";
            } else {
                s += &a.bindings.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ");
            }
            s.push('\n');
        }
        s
    }

    /// Read bindings text (see the [`text`](crate::actions::text) module). Each action listed gets the kind, settings and bindings
    /// given, replacing its old bindings, and is added if it is not there yet; unlisted actions are left alone. Like
    /// every binding change, this makes no pressed or released edge. An error names the line (counted from 1, a `;`
    /// starting a new one) and what is wrong, and then nothing has changed.
    pub fn load(&mut self, text: &str) -> Result<(), ActionsError> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        let lines = text.split(['\n', ';']).map(|l| l.split('#').next().unwrap_or("").trim());
        for (n, line) in lines.enumerate() {
            let at = |e: String| format!("bindings text, line {}: {e}", n + 1);
            if line.is_empty() {
                continue;
            }
            let e = entry(line).map_err(at)?;
            if !seen.insert(e.name.clone()) {
                return Err(at(format!("{:?} is listed twice", e.name)).into());
            }
            if let Some(id) = self.id(&e.name) {
                let have = self.actions[id.index()].kind;
                if have != e.kind {
                    let word = |k| if k == ActionKind::Button { "a button" } else { "an axis" };
                    return Err(at(format!("{:?} is {} action, not {}", e.name, word(have), word(e.kind))).into());
                }
            }
            entries.push(e);
        }
        // Everything checked: nothing below can fail.
        for e in entries {
            let id = match self.id(&e.name) {
                Some(id) => id,
                None => self.add(&e.name, e.kind)?,
            };
            let a = &mut self.actions[id.index()];
            a.deadzone = e.deadzone;
            a.threshold = e.threshold;
            a.bindings = e.bindings;
        }
        self.refresh();
        Ok(())
    }
}
