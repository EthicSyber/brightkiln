//! Mapping text: a device's mapping written out by hand, to fix a pad the library maps wrongly or to add one it
//! does not know. The format is brightkiln's own.
//!
//! ```text
//! # A pad, by its USB vendor:product ids (hex), with an optional kind and `keep`.
//! pad 054c:09cc playstation
//! south = b1               # raw button 1
//! left_x = a0              # raw axis 0, whole
//! trigger_left = a3        # a trigger over a whole axis reads 0 at one end and 1 at the other
//! right_y = ~a5            # ~ flips the axis
//! dpad_up = h0.up, b11     # hat 0 pointing up, or raw button 11
//! left_shoulder = a4-      # the negative half of axis 4 (+ for the positive half)
//! ```
//!
//! - Lines may also be separated by `;`, so a whole entry fits on one line. `#` starts a comment, which runs to the
//!   end of the line (or the next `;`). Blank lines are skipped.
//! - `pad VVVV:PPPP [kind] [keep]` starts an entry; the lines after it, up to the next `pad`, belong to it. The kind is
//!   `xbox`, `playstation`, `nintendo` or `unknown` (by default the one the vendor suggests, or with `keep` the
//!   built-in mapping's). Without `keep` the entry *is* the mapping; with `keep` it starts from the built-in mapping
//!   and each control it lists gets only the sources given (`none` for no source at all).
//! - A line is `control = source, source...`, the control named as the Python module names it (`south`, `left_x`,
//!   `trigger_right`, `dpad_up`...). A control listed twice gets the sources of both lines.
//! - Sources are the raw controls, numbered as the raw functions number them: `bN` a button, `aN` an axis (`aN+` /
//!   `aN-` its positive / negative half, `~aN` flipped, before the half is taken), `hN.dir` a hat pointing that way
//!   (`up`, `down`, `left`, `right`, or several joined by `+`). How each source drives a button, stick or trigger is
//!   in [`super::mapping`].
//!
//! Raw numbers follow the system's backend, so an entry written on macOS may not suit the same pad on Linux.
//! [`format`] writes any mapping in this form, to start from.

use super::{
    Half, Mapping, Source, Target, BK_PAD_AXIS_COUNT, BK_PAD_BUTTON_COUNT, BK_PAD_HAT_DOWN, BK_PAD_HAT_LEFT,
    BK_PAD_HAT_RIGHT, BK_PAD_HAT_UP, BK_PAD_KIND_NINTENDO, BK_PAD_KIND_PLAYSTATION, BK_PAD_KIND_UNKNOWN,
    BK_PAD_KIND_XBOX, BK_PAD_MAX_RAW,
};

/// The standard buttons' names, by number (as the Python module has them).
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

/// A standard button's name (`BK_PAD_BUTTON_*`), `None` for any other number.
///
/// ```
/// use brightkiln::gamepad::{axis_name, button_name, BK_PAD_AXIS_LEFTX, BK_PAD_BUTTON_SOUTH};
/// assert_eq!(button_name(BK_PAD_BUTTON_SOUTH), Some("south"));
/// assert_eq!(axis_name(BK_PAD_AXIS_LEFTX), Some("left_x"));
/// assert_eq!(button_name(99), None);
/// ```
pub fn button_name(button: i32) -> Option<&'static str> {
    BUTTON_NAMES.get(usize::try_from(button).ok()?).copied()
}

/// A standard axis's name (`BK_PAD_AXIS_*`), `None` for any other number.
pub fn axis_name(axis: i32) -> Option<&'static str> {
    AXIS_NAMES.get(usize::try_from(axis).ok()?).copied()
}

const KINDS: [(&str, u32); 4] = [
    ("unknown", BK_PAD_KIND_UNKNOWN),
    ("xbox", BK_PAD_KIND_XBOX),
    ("playstation", BK_PAD_KIND_PLAYSTATION),
    ("nintendo", BK_PAD_KIND_NINTENDO),
];
const DIRECTIONS: [(&str, u8); 4] =
    [("up", BK_PAD_HAT_UP), ("right", BK_PAD_HAT_RIGHT), ("down", BK_PAD_HAT_DOWN), ("left", BK_PAD_HAT_LEFT)];

/// One `pad` entry of a mapping text.
#[derive(Clone, Debug, PartialEq)]
pub struct UserMapping {
    /// The USB vendor id it applies to.
    pub vendor: u16,
    /// The USB product id it applies to.
    pub product: u16,
    /// `BK_PAD_KIND_*`, if the entry names one.
    pub kind: Option<u32>,
    /// Start from the built-in mapping, changing only the controls listed.
    pub keep: bool,
    /// Each control listed, with its sources (in the order given; a control listed twice appears twice).
    pub controls: Vec<(Target, Vec<Source>)>,
}

impl UserMapping {
    /// The mapping for a pad whose built-in one is `base`.
    pub fn apply(&self, base: &Mapping) -> Mapping {
        let listed = |t: &Target| self.controls.iter().any(|(c, _)| c == t);
        let mut binds: Vec<(Source, Target)> =
            if self.keep { base.binds.iter().copied().filter(|(_, t)| !listed(t)).collect() } else { Vec::new() };
        for (t, sources) in &self.controls {
            binds.extend(sources.iter().map(|&s| (s, *t)));
        }
        let kind = self.kind.unwrap_or(if self.keep { base.kind } else { super::kind_for_vendor(self.vendor) });
        Mapping { kind, binds }
    }
}

fn target_name(t: Target) -> Option<&'static str> {
    match t {
        Target::Button(b) => button_name(b),
        Target::Axis(a) => axis_name(a),
    }
}

fn target_of(name: &str) -> Option<Target> {
    if let Some(b) = BUTTON_NAMES.iter().position(|&n| n == name) {
        return Some(Target::Button(b as i32));
    }
    AXIS_NAMES.iter().position(|&n| n == name).map(|a| Target::Axis(a as i32))
}

fn raw_index(s: &str) -> Result<u16, String> {
    let ok = !s.is_empty() && s.len() <= 3 && s.bytes().all(|c| c.is_ascii_digit());
    match s.parse::<usize>() {
        Ok(n) if ok && n < BK_PAD_MAX_RAW => Ok(n as u16),
        _ => Err(format!("a raw control number must be from 0 to {}", BK_PAD_MAX_RAW - 1)),
    }
}

fn source_of(s: &str) -> Result<Source, String> {
    let bad = || format!("\"{s}\" is not a source (bN, aN, aN+, aN-, ~aN or hN.dir)");
    if let Some(n) = s.strip_prefix('b') {
        return Ok(Source::Button(raw_index(n).map_err(|e| format!("\"{s}\": {e}"))?));
    }
    if let Some(rest) = s.strip_prefix('h') {
        let (n, dirs) = rest.split_once('.').ok_or_else(bad)?;
        let index = raw_index(n).map_err(|e| format!("\"{s}\": {e}"))?;
        let mut mask = 0u8;
        for d in dirs.split('+') {
            let (_, bit) = DIRECTIONS
                .iter()
                .find(|(name, _)| *name == d)
                .ok_or_else(|| format!("\"{s}\": a hat direction is up, down, left or right"))?;
            mask |= bit;
        }
        return Ok(Source::Hat { index, mask });
    }
    let (invert, rest) = match s.strip_prefix('~') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let n = rest.strip_prefix('a').ok_or_else(bad)?;
    let (n, half) = if let Some(n) = n.strip_suffix('+') {
        (n, Half::Positive)
    } else if let Some(n) = n.strip_suffix('-') {
        (n, Half::Negative)
    } else {
        (n, Half::Whole)
    };
    Ok(Source::Axis { index: raw_index(n).map_err(|e| format!("\"{s}\": {e}"))?, half, invert })
}

fn source_text(s: Source) -> String {
    match s {
        Source::Button(i) => format!("b{i}"),
        Source::Axis { index, half, invert } => {
            let sign = match half {
                Half::Whole => "",
                Half::Positive => "+",
                Half::Negative => "-",
            };
            format!("{}a{index}{sign}", if invert { "~" } else { "" })
        }
        Source::Hat { index, mask } => {
            let dirs: Vec<&str> = DIRECTIONS.iter().filter(|(_, b)| mask & b != 0).map(|(n, _)| *n).collect();
            format!("h{index}.{}", dirs.join("+"))
        }
    }
}

fn hex_id(s: &str) -> Option<u16> {
    (s.len() == 4).then(|| u16::from_str_radix(s, 16).ok()).flatten()
}

fn header(words: &[&str]) -> Result<UserMapping, String> {
    let ids = words.get(1).ok_or("a pad entry needs the pad's vendor:product ids, such as \"pad 054c:09cc\"")?;
    let (v, p) = ids
        .split_once(':')
        .and_then(|(v, p)| Some((hex_id(v)?, hex_id(p)?)))
        .ok_or_else(|| format!("\"{ids}\" is not vendor:product as four hex digits each, such as 054c:09cc"))?;
    if (v, p) == (0, 0) {
        return Err("0000:0000 is not a pad's ids (pads without USB ids cannot be matched)".to_string());
    }
    let mut m = UserMapping { vendor: v, product: p, kind: None, keep: false, controls: Vec::new() };
    for &w in &words[2..] {
        if w == "keep" && !m.keep {
            m.keep = true;
        } else if let (Some(&(_, k)), None) = (KINDS.iter().find(|(n, _)| *n == w), m.kind) {
            m.kind = Some(k);
        } else {
            return Err(format!("\"{w}\" is not a kind (xbox, playstation, nintendo, unknown) or \"keep\", once each"));
        }
    }
    Ok(m)
}

/// Read a mapping text. An error names the line (counted from 1, a `;` starting a new one) and what is wrong.
pub fn parse(text: &str) -> Result<Vec<UserMapping>, super::GamepadError> {
    let mut out: Vec<UserMapping> = Vec::new();
    let lines = text.split(['\n', ';']).map(|l| l.split('#').next().unwrap_or("").trim());
    for (n, line) in lines.enumerate() {
        let at = |e: String| format!("mapping text, line {}: {e}", n + 1);
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        if words[0] == "pad" {
            out.push(header(&words).map_err(at)?);
            continue;
        }
        let entry = out.last_mut().ok_or_else(|| at("a mapping line comes before any \"pad\" line".to_string()))?;
        let (name, sources) =
            line.split_once('=').ok_or_else(|| at(format!("\"{line}\" is not \"control = source, ...\"")))?;
        let name = name.trim();
        let target = target_of(name).ok_or_else(|| at(format!("\"{name}\" is not a standard button or axis")))?;
        let sources = sources.trim();
        let list = if sources == "none" {
            Vec::new()
        } else {
            sources.split(',').map(|s| source_of(s.trim())).collect::<Result<Vec<_>, _>>().map_err(at)?
        };
        entry.controls.push((target, list));
    }
    Ok(out)
}

/// Write a mapping as a mapping-text entry for the pad `vendor:product` (whole, not `keep`): each control in standard
/// order with its sources in the mapping's order. Reading it back gives the same binds, grouped by control.
pub fn format(m: &Mapping, vendor: u16, product: u16) -> String {
    let kind = KINDS.iter().find(|(_, k)| *k == m.kind).map_or("unknown", |(n, _)| n);
    let mut s = format!("pad {vendor:04x}:{product:04x} {kind}\n");
    let targets = (0..BK_PAD_BUTTON_COUNT).map(Target::Button).chain((0..BK_PAD_AXIS_COUNT).map(Target::Axis));
    for t in targets {
        let sources: Vec<String> = m.binds.iter().filter(|(_, x)| *x == t).map(|&(src, _)| source_text(src)).collect();
        if let (false, Some(name)) = (sources.is_empty(), target_name(t)) {
            s += &format!("{name} = {}\n", sources.join(", "));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BK_PAD_AXIS_LEFTY, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_BUTTON_DPAD_UP, BK_PAD_BUTTON_SOUTH};

    #[test]
    fn an_entry_reads_with_every_kind_of_source() {
        let text = "# a comment\npad 054C:09cc playstation\n south = b1  # trailing\nleft_y = ~a1\n\
                    trigger_left = a3+, b6; dpad_up = h0.up+left, b11\nleft_shoulder = a4-";
        let m = parse(text).unwrap();
        assert_eq!(m.len(), 1);
        let e = &m[0];
        assert_eq!((e.vendor, e.product, e.kind, e.keep), (0x054c, 0x09cc, Some(BK_PAD_KIND_PLAYSTATION), false));
        assert_eq!(e.controls[0], (Target::Button(BK_PAD_BUTTON_SOUTH), vec![Source::Button(1)]));
        assert_eq!(
            e.controls[1],
            (Target::Axis(BK_PAD_AXIS_LEFTY), vec![Source::Axis { index: 1, half: Half::Whole, invert: true }])
        );
        assert_eq!(
            e.controls[2],
            (
                Target::Axis(BK_PAD_AXIS_TRIGGERLEFT),
                vec![Source::Axis { index: 3, half: Half::Positive, invert: false }, Source::Button(6)]
            )
        );
        assert_eq!(
            e.controls[3],
            (
                Target::Button(BK_PAD_BUTTON_DPAD_UP),
                vec![Source::Hat { index: 0, mask: BK_PAD_HAT_UP | BK_PAD_HAT_LEFT }, Source::Button(11)]
            )
        );
        assert_eq!(e.controls[4].1, vec![Source::Axis { index: 4, half: Half::Negative, invert: false }]);
    }

    #[test]
    fn errors_name_the_line() {
        let cases = [
            ("south = b1", "line 1: a mapping line comes before"),
            ("pad", "line 1: a pad entry needs"),
            ("pad 54c:09cc", "line 1: \"54c:09cc\" is not vendor:product"),
            ("pad 0000:0000", "line 1: 0000:0000"),
            ("pad 054c:09cc sega", "line 1: \"sega\" is not a kind"),
            ("pad 054c:09cc xbox xbox", "line 1: \"xbox\" is not a kind"),
            ("pad 054c:09cc\njump = b1", "line 2: \"jump\" is not a standard"),
            ("pad 054c:09cc;south b1", "line 2: \"south b1\" is not"),
            ("pad 054c:09cc\n\nsouth = b64", "line 3: \"b64\": a raw control number must be from 0 to 63"),
            ("pad 054c:09cc\nsouth = b+1", "line 2: \"b+1\": a raw"),
            ("pad 054c:09cc\nsouth = x1", "line 2: \"x1\" is not a source"),
            ("pad 054c:09cc\nsouth = h0", "line 2: \"h0\" is not a source"),
            ("pad 054c:09cc\nsouth = h0.north", "line 2: \"h0.north\": a hat direction"),
            ("pad 054c:09cc\nsouth = b1,", "line 2: \"\" is not a source"),
        ];
        for (text, want) in cases {
            let e = parse(text).unwrap_err();
            assert!(e.message.contains(want), "{text:?} gave {e:?}");
        }
    }

    #[test]
    fn keep_starts_from_the_built_in_mapping() {
        let base = Mapping::standard(BK_PAD_KIND_XBOX);
        let m = &parse("pad 045e:02fd keep\nsouth = b1\neast = none").unwrap()[0];
        let out = m.apply(&base);
        assert_eq!(out.kind, BK_PAD_KIND_XBOX);
        assert!(out.binds.contains(&(Source::Button(1), Target::Button(BK_PAD_BUTTON_SOUTH))));
        assert!(!out.binds.contains(&(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))));
        assert!(!out.binds.iter().any(|b| b.1 == Target::Button(1)), "east has no source");
        assert_eq!(out.binds.len(), base.binds.len() - 1);
        // Without keep, the entry is the whole mapping; the kind comes from the vendor unless named.
        let whole = parse("pad 057e:2009\nsouth = b0").unwrap()[0].apply(&base);
        assert_eq!(whole, Mapping { kind: BK_PAD_KIND_NINTENDO, binds: vec![(Source::Button(0), Target::Button(0))] });
    }

    #[test]
    fn several_entries_and_one_line_form() {
        let m = parse("pad 054c:0ce6; south = b1 ;pad 057e:2009 nintendo keep;east=b0").unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!((m[1].product, m[1].keep, m[1].controls.len()), (0x2009, true, 1));
    }

    #[test]
    fn format_reads_back() {
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: u64| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng % n
        };
        for _ in 0..500 {
            let mut binds = Vec::new();
            for _ in 0..next(30) {
                let i = next(BK_PAD_MAX_RAW as u64) as u16;
                let s = match next(3) {
                    0 => Source::Button(i),
                    1 => Source::Axis {
                        index: i,
                        half: [Half::Whole, Half::Positive, Half::Negative][next(3) as usize],
                        invert: next(2) == 1,
                    },
                    _ => Source::Hat { index: i, mask: 1 + next(15) as u8 },
                };
                let t = if next(2) == 0 {
                    Target::Button(next(BK_PAD_BUTTON_COUNT as u64) as i32)
                } else {
                    Target::Axis(next(BK_PAD_AXIS_COUNT as u64) as i32)
                };
                binds.push((s, t));
            }
            let m = Mapping { kind: next(4) as u32, binds };
            let text = format(&m, 0x1234, 0xabcd);
            let back = parse(&text).unwrap();
            assert_eq!(back.len(), 1);
            let got = back[0].apply(&Mapping::default());
            assert_eq!(got.kind, m.kind);
            // The same binds, grouped by control in standard order.
            let mut want = m.binds.clone();
            let order = |t: &Target| match *t {
                Target::Button(b) => b,
                Target::Axis(a) => 100 + a,
            };
            want.sort_by_key(|b| order(&b.1));
            assert_eq!(got.binds, want, "{text}");
        }
    }
}
