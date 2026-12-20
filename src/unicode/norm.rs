//! Canonical normalization (UAX #15): NFD and NFC.
//!
//! Text is taken in segments, each starting at a character that nothing before it can compose with or reorder past
//! (a starter with NFC_Quick_Check=Yes) and holding none after it. A segment is normalized on its own, so text that
//! is normal already is only read.

use super::norm_tables::{COMPOSE, DECOMP, NORM1, NORM2, NORM_RECORDS};
use std::borrow::Cow;

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const S_COUNT: u32 = L_COUNT * V_COUNT * T_COUNT;

/// A code point's normalization record (`NORM_FIELDS` in `scripts/gen_unicode.py`).
#[derive(Clone, Copy)]
struct Rec(u32);

impl Rec {
    fn of(c: char) -> Rec {
        let c = c as usize;
        match NORM1.get(c >> 6) {
            Some(&b) => Rec(NORM_RECORDS[usize::from(NORM2[usize::from(b) << 6 | (c & 63)])]),
            None => Rec(0),
        }
    }

    fn ccc(self) -> u8 {
        self.0 as u8
    }

    /// NFC_Quick_Check=Maybe.
    fn maybe(self) -> bool {
        self.0 >> 9 & 1 != 0
    }

    /// NFC_Quick_Check=Yes.
    fn nfc_yes(self) -> bool {
        self.0 >> 8 & 3 == 0
    }

    /// The full canonical decomposition (none for Hangul syllables, whose parts are worked out).
    fn decomposition(self) -> &'static [u32] {
        let (n, at) = ((self.0 >> 10 & 7) as usize, (self.0 >> 13) as usize);
        &DECOMP[at..at + n]
    }

    /// Whether a segment starts at this character wherever it stands.
    fn starts_segment(self) -> bool {
        self.ccc() == 0 && self.nfc_yes()
    }
}

/// The Canonical_Combining_Class of `c`: 0 for starters (letters, most characters), 1 to 240 for marks, which
/// normalization puts in the order of their classes (230: above, 220: below).
///
/// ```
/// use brightkiln::unicode::combining_class;
/// assert_eq!((combining_class('a'), combining_class('\u{301}'), combining_class('\u{323}')), (0, 230, 220));
/// ```
pub fn combining_class(c: char) -> u8 {
    Rec::of(c).ccc()
}

fn is_syllable(c: char) -> bool {
    (S_BASE..S_BASE + S_COUNT).contains(&(c as u32))
}

/// Gives each character of `c`'s full canonical decomposition (`c` itself where it has none), with its class.
pub(super) fn decompose(c: char, mut f: impl FnMut(char, u8)) {
    if c.is_ascii() {
        return f(c, 0);
    }
    let chr = |x: u32| char::from_u32(x).unwrap_or(char::REPLACEMENT_CHARACTER);
    if is_syllable(c) {
        let s = c as u32 - S_BASE;
        f(chr(L_BASE + s / (V_COUNT * T_COUNT)), 0);
        f(chr(V_BASE + s % (V_COUNT * T_COUNT) / T_COUNT), 0);
        if !s.is_multiple_of(T_COUNT) {
            f(chr(T_BASE + s % T_COUNT), 0);
        }
        return;
    }
    let r = Rec::of(c);
    let d = r.decomposition();
    if d.is_empty() {
        return f(c, r.ccc());
    }
    for &x in d {
        let x = chr(x);
        f(x, Rec::of(x).ccc());
    }
}

/// Puts each run of marks in the order of their classes, marks of one class staying in theirs.
pub(super) fn reorder(v: &mut [(char, u8)]) {
    let mut i = 0;
    while i < v.len() {
        let n = v[i..].iter().take_while(|x| x.1 != 0).count();
        if n > 1 {
            v[i..i + n].sort_by_key(|x| x.1);
        }
        i += n + 1;
    }
}

/// The primary composite of `a` and `b`, if they have one.
fn compose_pair(a: char, b: char) -> Option<char> {
    let (x, y) = (a as u32, b as u32);
    if (L_BASE..L_BASE + L_COUNT).contains(&x) && (V_BASE..V_BASE + V_COUNT).contains(&y) {
        return char::from_u32(S_BASE + ((x - L_BASE) * V_COUNT + (y - V_BASE)) * T_COUNT);
    }
    if is_syllable(a) && (x - S_BASE).is_multiple_of(T_COUNT) && (T_BASE + 1..T_BASE + T_COUNT).contains(&y) {
        return char::from_u32(x + (y - T_BASE));
    }
    let i = COMPOSE.binary_search_by_key(&(x, y), |p| (p.0, p.1)).ok()?;
    char::from_u32(COMPOSE[i].2)
}

/// Composes decomposed and ordered text in place (UAX #15's canonical composition).
fn compose(v: &mut Vec<(char, u8)>) {
    let mut kept = 0; // v[..kept] is done
    let mut starter: Option<usize> = None;
    for i in 0..v.len() {
        let (c, ccc) = v[i];
        if let Some(s) = starter {
            // Nothing kept between them blocks: none is there, or the last one's class is lower.
            let open = kept == s + 1 || v[kept - 1].1 < ccc;
            if open && Rec::of(c).maybe() {
                if let Some(whole) = compose_pair(v[s].0, c) {
                    v[s].0 = whole;
                    continue;
                }
            }
        }
        v[kept] = (c, ccc);
        if ccc == 0 {
            starter = Some(kept);
        }
        kept += 1;
    }
    v.truncate(kept);
}

/// Normalizes `s` segment by segment, giving each changed segment's byte range and characters to `f` in order until
/// it returns false.
fn changed(s: &str, nfc: bool, mut f: impl FnMut(std::ops::Range<usize>, &[(char, u8)]) -> bool) {
    let mut buf: Vec<(char, u8)> = Vec::new();
    let mut start = 0; // of the segment
    let mut normal = true; // the segment so far, for sure
    let mut last = 0; // the class of the character before
    let bytes = s.as_bytes();
    let mut i = 0;
    loop {
        let mut next = None;
        if i < bytes.len() {
            if bytes[i] < 0x80 {
                next = Some((1, true, true, 0));
            } else if let Some(c) = s[i..].chars().next() {
                let r = Rec::of(c);
                let same = if nfc { r.nfc_yes() } else { r.decomposition().is_empty() && !is_syllable(c) };
                next = Some((c.len_utf8(), r.starts_segment(), same, r.ccc()));
            }
        }
        if !normal && next.is_none_or(|n| n.1) {
            buf.clear();
            for c in s[start..i].chars() {
                decompose(c, |c, ccc| buf.push((c, ccc)));
            }
            reorder(&mut buf);
            if nfc {
                compose(&mut buf);
            }
            if !s[start..i].chars().eq(buf.iter().map(|x| x.0)) && !f(start..i, &buf) {
                return;
            }
        }
        let Some((len, starts, same, ccc)) = next else { return };
        if starts {
            (start, normal, last) = (i, true, 0);
        }
        normal &= same && (ccc == 0 || ccc >= last);
        last = ccc;
        i += len;
    }
}

fn normalize(s: &str, nfc: bool) -> Cow<'_, str> {
    let mut out = String::new();
    let mut done = 0;
    changed(s, nfc, |r, v| {
        out.push_str(&s[done..r.start]);
        out.extend(v.iter().map(|x| x.0));
        done = r.end;
        true
    });
    if done == 0 {
        return Cow::Borrowed(s);
    }
    out.push_str(&s[done..]);
    Cow::Owned(out)
}

fn is_normal(s: &str, nfc: bool) -> bool {
    let mut same = true;
    changed(s, nfc, |_, _| {
        same = false;
        false
    });
    same
}

/// `s` in Normalization Form D (UAX #15): every character that is a letter and its marks in one taken apart, and the
/// marks after each letter in one order. Two texts that differ only in how their accents were typed (`é`, or `e` and
/// U+0301) have the same NFD. Borrows `s` when it is in NFD already.
///
/// ```
/// use brightkiln::unicode::{nfc, nfd};
/// assert_eq!(nfd("café"), "cafe\u{301}");
/// assert_eq!(nfc("cafe\u{301}"), "café");
/// assert_eq!(nfd("\u{1EAD}"), nfd("a\u{302}\u{323}")); // the marks' order too
/// assert_eq!(nfd("한"), "\u{1112}\u{1161}\u{11AB}"); // Hangul syllables to their jamo
/// ```
pub fn nfd(s: &str) -> Cow<'_, str> {
    normalize(s, false)
}

/// `s` in Normalization Form C (UAX #15): as [`nfd`], then letters and marks put together into one character wherever
/// Unicode has it (the form most text is written in, and the web asks for). Borrows `s` when it is in NFC already.
///
/// Some characters never come out of it: `nfc("\u{212B}")` (the ångström sign) is the letter `Å`, and a few
/// composed characters stay apart by Unicode's exclusions (`nfc("\u{958}")` is U+0915 U+093C).
pub fn nfc(s: &str) -> Cow<'_, str> {
    normalize(s, true)
}

/// Whether `s` is in Normalization Form D: [`nfd`] gives it back unchanged.
pub fn is_nfd(s: &str) -> bool {
    is_normal(s, false)
}

/// Whether `s` is in Normalization Form C: [`nfc`] gives it back unchanged.
pub fn is_nfc(s: &str) -> bool {
    is_normal(s, true)
}
