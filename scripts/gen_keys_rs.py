#!/usr/bin/env python3
"""Generate src/keys.rs: the key table that is the single source of truth for key codes.

    python3 scripts/gen_keys_rs.py            # rewrite src/keys.rs
    python3 scripts/gen_keys_rs.py --check    # exit 1 if it is out of date

From this one table come the C constants (BK_K_*), the Python constants (K_*, via scripts/gen_keys.py) and
the mapping from winit's physical key codes. Edit the table here, regenerate, and run the tests: they check
that every winit key is mapped and that no code or name is used twice.

Codes: letters, digits and the classic editing keys keep the values programs have always used (ASCII for
letters, digits, space, return, escape, tab, backspace, delete and punctuation; 256-321 for keypad,
arrows, F1-F15, locks and modifiers, the long-standing game-library numbering). Keys with no classic value are numbered from 400 and
F16-F35 from 330."""
import os

rows = []  # (winit variant, python constant, human name, code)


def add(variant, const, human, code):
    rows.append((variant, const, human, code))


for ch in "abcdefghijklmnopqrstuvwxyz":
    add(f"Key{ch.upper()}", f"K_{ch}", ch, ord(ch))
for d in "0123456789":
    add(f"Digit{d}", f"K_{d}", d, ord(d))

for v, c, h, code in [
    ("Backquote", "K_BACKQUOTE", "`", 96), ("Backslash", "K_BACKSLASH", "\\", 92),
    ("BracketLeft", "K_LEFTBRACKET", "[", 91), ("BracketRight", "K_RIGHTBRACKET", "]", 93),
    ("Comma", "K_COMMA", ",", 44), ("Equal", "K_EQUALS", "=", 61), ("Minus", "K_MINUS", "-", 45),
    ("Period", "K_PERIOD", ".", 46), ("Quote", "K_QUOTE", "'", 39), ("Semicolon", "K_SEMICOLON", ";", 59),
    ("Slash", "K_SLASH", "/", 47),
    ("Backspace", "K_BACKSPACE", "backspace", 8), ("Tab", "K_TAB", "tab", 9), ("Enter", "K_RETURN", "return", 13),
    ("Escape", "K_ESCAPE", "escape", 27), ("Space", "K_SPACE", "space", 32), ("Delete", "K_DELETE", "delete", 127),
    ("Pause", "K_PAUSE", "pause", 19),
    ("ArrowUp", "K_UP", "up", 273), ("ArrowDown", "K_DOWN", "down", 274), ("ArrowRight", "K_RIGHT", "right", 275),
    ("ArrowLeft", "K_LEFT", "left", 276), ("Insert", "K_INSERT", "insert", 277), ("Home", "K_HOME", "home", 278),
    ("End", "K_END", "end", 279), ("PageUp", "K_PAGEUP", "page up", 280), ("PageDown", "K_PAGEDOWN", "page down", 281),
    ("NumLock", "K_NUMLOCK", "num lock", 300), ("CapsLock", "K_CAPSLOCK", "caps lock", 301),
    ("ScrollLock", "K_SCROLLLOCK", "scroll lock", 302),
    ("ShiftRight", "K_RSHIFT", "right shift", 303), ("ShiftLeft", "K_LSHIFT", "left shift", 304),
    ("ControlRight", "K_RCTRL", "right ctrl", 305), ("ControlLeft", "K_LCTRL", "left ctrl", 306),
    ("AltRight", "K_RALT", "right alt", 307), ("AltLeft", "K_LALT", "left alt", 308),
    ("SuperLeft", "K_LSUPER", "left super", 311), ("SuperRight", "K_RSUPER", "right super", 312),
    ("Help", "K_HELP", "help", 315), ("PrintScreen", "K_PRINTSCREEN", "print screen", 316),
    ("ContextMenu", "K_MENU", "menu", 319), ("Power", "K_POWER", "power", 320),
]:
    add(v, c, h, code)

for i in range(10):
    add(f"Numpad{i}", f"K_KP{i}", f"keypad {i}", 256 + i)
for v, c, h, code in [
    ("NumpadDecimal", "K_KP_PERIOD", "keypad .", 266), ("NumpadDivide", "K_KP_DIVIDE", "keypad /", 267),
    ("NumpadMultiply", "K_KP_MULTIPLY", "keypad *", 268), ("NumpadSubtract", "K_KP_MINUS", "keypad -", 269),
    ("NumpadAdd", "K_KP_PLUS", "keypad +", 270), ("NumpadEnter", "K_KP_ENTER", "keypad enter", 271),
    ("NumpadEqual", "K_KP_EQUALS", "keypad =", 272),
]:
    add(v, c, h, code)

for i in range(1, 16):
    add(f"F{i}", f"K_F{i}", f"f{i}", 281 + i)
for i in range(16, 36):
    add(f"F{i}", f"K_F{i}", f"f{i}", 330 + (i - 16))

# Everything else: numbered from 400, in this order (never renumber; append new keys at the end).
extra = [
    ("IntlBackslash", "K_INTL_BACKSLASH", "international backslash"), ("IntlRo", "K_INTL_RO", "international ro"),
    ("IntlYen", "K_INTL_YEN", "international yen"), ("Convert", "K_CONVERT", "convert"),
    ("KanaMode", "K_KANA", "kana"), ("Lang1", "K_LANG1", "language 1"), ("Lang2", "K_LANG2", "language 2"),
    ("Lang3", "K_LANG3", "language 3"), ("Lang4", "K_LANG4", "language 4"), ("Lang5", "K_LANG5", "language 5"),
    ("NonConvert", "K_NONCONVERT", "non-convert"), ("Fn", "K_FN", "fn"), ("FnLock", "K_FNLOCK", "fn lock"),
    ("NumpadBackspace", "K_KP_BACKSPACE", "keypad backspace"), ("NumpadClear", "K_KP_CLEAR", "keypad clear"),
    ("NumpadClearEntry", "K_KP_CLEARENTRY", "keypad clear entry"), ("NumpadComma", "K_KP_COMMA", "keypad ,"),
    ("NumpadHash", "K_KP_HASH", "keypad #"), ("NumpadMemoryAdd", "K_KP_MEMADD", "keypad memory add"),
    ("NumpadMemoryClear", "K_KP_MEMCLEAR", "keypad memory clear"),
    ("NumpadMemoryRecall", "K_KP_MEMRECALL", "keypad memory recall"),
    ("NumpadMemoryStore", "K_KP_MEMSTORE", "keypad memory store"),
    ("NumpadMemorySubtract", "K_KP_MEMSUBTRACT", "keypad memory subtract"),
    ("NumpadParenLeft", "K_KP_LEFTPAREN", "keypad ("), ("NumpadParenRight", "K_KP_RIGHTPAREN", "keypad )"),
    ("NumpadStar", "K_KP_STAR", "keypad star"),
    ("BrowserBack", "K_BROWSER_BACK", "browser back"), ("BrowserFavorites", "K_BROWSER_FAVORITES", "browser favorites"),
    ("BrowserForward", "K_BROWSER_FORWARD", "browser forward"), ("BrowserHome", "K_BROWSER_HOME", "browser home"),
    ("BrowserRefresh", "K_BROWSER_REFRESH", "browser refresh"), ("BrowserSearch", "K_BROWSER_SEARCH", "browser search"),
    ("BrowserStop", "K_BROWSER_STOP", "browser stop"), ("Eject", "K_EJECT", "eject"),
    ("LaunchApp1", "K_LAUNCH_APP1", "launch app 1"), ("LaunchApp2", "K_LAUNCH_APP2", "launch app 2"),
    ("LaunchMail", "K_LAUNCH_MAIL", "launch mail"), ("MediaPlayPause", "K_MEDIA_PLAY_PAUSE", "play/pause"),
    ("MediaSelect", "K_MEDIA_SELECT", "media select"), ("MediaStop", "K_MEDIA_STOP", "media stop"),
    ("MediaTrackNext", "K_MEDIA_NEXT", "next track"), ("MediaTrackPrevious", "K_MEDIA_PREVIOUS", "previous track"),
    ("Sleep", "K_SLEEP", "sleep"), ("AudioVolumeDown", "K_VOLUME_DOWN", "volume down"),
    ("AudioVolumeMute", "K_VOLUME_MUTE", "volume mute"), ("AudioVolumeUp", "K_VOLUME_UP", "volume up"),
    ("WakeUp", "K_WAKEUP", "wake up"), ("Meta", "K_META", "meta"), ("Hyper", "K_HYPER", "hyper"),
    ("Turbo", "K_TURBO", "turbo"), ("Abort", "K_ABORT", "abort"), ("Resume", "K_RESUME", "resume"),
    ("Suspend", "K_SUSPEND", "suspend"), ("Again", "K_AGAIN", "again"), ("Copy", "K_COPY", "copy"),
    ("Cut", "K_CUT", "cut"), ("Find", "K_FIND", "find"), ("Open", "K_OPEN", "open"), ("Paste", "K_PASTE", "paste"),
    ("Props", "K_PROPS", "props"), ("Select", "K_SELECT", "select"), ("Undo", "K_UNDO", "undo"),
    ("Hiragana", "K_HIRAGANA", "hiragana"), ("Katakana", "K_KATAKANA", "katakana"),
]
for i, (v, c, h) in enumerate(extra):
    add(v, c, h, 400 + i)

assert len({r[3] for r in rows}) == len(rows), "duplicate key code"
assert len({r[1] for r in rows}) == len(rows), "duplicate constant name"
assert len({r[0] for r in rows}) == len(rows), "duplicate winit variant"
rows.sort(key=lambda r: r[3])


def c_name(py):
    return "BK_" + py[:2] + py[2:].upper()  # K_a -> BK_K_A


out = ['''//! Keyboard key codes. GENERATED by scripts/gen_keys_rs.py: edit the script, not this file.
//!
//! One table, three uses: the C constants below (`BK_K_*`), the Python constants (generated from this table by
//! scripts/gen_keys.py), and the mapping from the window system's physical key codes. Keys are identified by
//! *position* (the key in the "A" place on a US keyboard is always `BK_K_A`, whatever the layout), which is what
//! games want; to receive the characters a person types, use text input events instead.
//!
//! ```
//! use brightkiln::keys::{BK_K_A, BK_K_SPACE, KEYS};
//!
//! assert_eq!((BK_K_A, BK_K_SPACE), (97, 32));
//! let space = KEYS.iter().find(|k| k.code == BK_K_SPACE).unwrap();
//! assert_eq!((space.constant, space.name), ("K_SPACE", "space"));
//! ```

/// One key: its code, the name of its Python constant, and a human-readable name.
pub struct KeyInfo {
    /// The key code (`BK_K_*` in C, `K_*` in Python).
    pub code: i32,
    /// The name of its Python constant, such as `K_a`.
    pub constant: &'static str,
    /// A human-readable name, such as `left shift`.
    pub name: &'static str,
}
''']
for v, c, h, code in rows:
    out.append(f'/// The "{h}" key.' if len(h) == 1 else f"/// The {h} key.")
    out.append(f"pub const {c_name(c)}: i32 = {code};")
out.append("\n/// Every key, in code order.\npub const KEYS: &[KeyInfo] = &[")
for v, c, h, code in rows:
    out.append(f'    KeyInfo {{ code: {code}, constant: "{c}", name: "{h.replace(chr(92), chr(92) * 2)}" }},')
out.append("];\n")
out.append("/// The code for a winit physical key; 0 is not used by any key.\n#[cfg(feature = \"window\")]\npub(crate) fn from_winit(key: winit::keyboard::KeyCode) -> i32 {\n    use winit::keyboard::KeyCode::*;\n    match key {")
for v, c, h, code in rows:
    out.append(f"        {v} => {c_name(c)},")
out.append("        _ => 0,\n    }\n}\n")
out.append("/// Every winit key code this table maps (used by the tests to prove none is missing).\n#[cfg(all(test, feature = \"window\"))]\npub(crate) const ALL_WINIT: &[winit::keyboard::KeyCode] = &[")
for v, c, h, code in rows:
    out.append(f"    winit::keyboard::KeyCode::{v},")
out.append("];\n")
out.append('''#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_key_has_a_unique_code_constant_and_name() {
        let codes: HashSet<_> = KEYS.iter().map(|k| k.code).collect();
        let consts: HashSet<_> = KEYS.iter().map(|k| k.constant).collect();
        let names: HashSet<_> = KEYS.iter().map(|k| k.name).collect();
        assert_eq!(codes.len(), KEYS.len(), "a key code is used twice");
        assert_eq!(consts.len(), KEYS.len(), "a constant name is used twice");
        assert_eq!(names.len(), KEYS.len(), "a human name is used twice");
        assert!(KEYS.iter().all(|k| k.code > 0), "0 is reserved for 'no key'");
        assert!(KEYS.windows(2).all(|w| w[0].code < w[1].code), "KEYS must be in code order");
    }

    #[test]
    fn the_classic_codes_have_not_moved() {
        assert_eq!((BK_K_A, BK_K_Z, BK_K_0, BK_K_9), (97, 122, 48, 57));
        assert_eq!((BK_K_SPACE, BK_K_RETURN, BK_K_ESCAPE, BK_K_TAB, BK_K_BACKSPACE), (32, 13, 27, 9, 8));
        assert_eq!((BK_K_UP, BK_K_DOWN, BK_K_RIGHT, BK_K_LEFT), (273, 274, 275, 276));
        assert_eq!((BK_K_RSHIFT, BK_K_LSHIFT, BK_K_RCTRL, BK_K_LCTRL), (303, 304, 305, 306));
    }

    #[cfg(feature = "window")]
    #[test]
    fn every_winit_key_maps_to_its_own_table_entry() {
        let mut seen = HashSet::new();
        for k in ALL_WINIT {
            let code = from_winit(*k);
            assert!(code != 0, "{k:?} is not mapped");
            assert!(KEYS.iter().any(|e| e.code == code), "{k:?} maps to a code that is not in KEYS");
            assert!(seen.insert(code), "{k:?} shares a code with another key");
        }
        assert_eq!(seen.len(), KEYS.len(), "the table has keys that no winit key maps to");
    }
}
''')
import sys

path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src", "keys.rs")
text = "\n".join(out)
if "--check" in sys.argv:
    if not os.path.exists(path) or open(path, encoding="utf-8").read() != text:
        sys.exit("src/keys.rs is out of date (run: python3 scripts/gen_keys_rs.py)")
    print("src/keys.rs up to date")
else:
    open(path, "w", encoding="utf-8").write(text)
    print(f"wrote src/keys.rs with {len(rows)} keys")
