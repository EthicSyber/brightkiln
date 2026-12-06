//! Extended grapheme clusters (UAX #29, Unicode 17.0.0).
//!
//! Between two code points `a` and `b`, [`pair`] applies the rules that need nothing else (GB3 to GB9b, and
//! GB999's break) and says when a rule needs what came before (GB9c, GB11, GB12 and GB13); [`State`] holds that
//! context. Only joins depend on context, so a break that [`pair`] gives is a boundary whatever came before: that
//! is where [`safe_start`] restarts when going backwards.

use super::{Gcb, InCb, Props};
use std::iter::FusedIterator;

#[cfg(test)]
thread_local! {
    /// Steps taken by the ASCII fast path (tests check that it was used).
    pub(super) static FAST_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Turns the ASCII fast paths off, to compare them with the full rules.
    pub(super) static NO_FAST_PATH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
pub(super) fn fast_path_on() -> bool {
    #[cfg(test)]
    {
        if NO_FAST_PATH.with(|f| f.get()) {
            return false;
        }
        FAST_STEPS.with(|n| n.set(n.get() + 1));
    }
    true
}

/// What the rules say between two code points on their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pair {
    Break,
    Join,
    /// GB9c, GB11 or GB12/13 decides, from what came before.
    Context,
}

fn pair(a: Props, b: Props) -> Pair {
    let (ga, gb) = (a.gcb(), b.gcb());
    // GB3, GB4, GB5
    if ga == Gcb::Cr && gb == Gcb::Lf {
        return Pair::Join;
    }
    if matches!(ga, Gcb::Control | Gcb::Cr | Gcb::Lf) || matches!(gb, Gcb::Control | Gcb::Cr | Gcb::Lf) {
        return Pair::Break;
    }
    // GB6, GB7, GB8
    match (ga, gb) {
        (Gcb::L, Gcb::L | Gcb::V | Gcb::Lv | Gcb::Lvt)
        | (Gcb::Lv | Gcb::V, Gcb::V | Gcb::T)
        | (Gcb::Lvt | Gcb::T, Gcb::T) => return Pair::Join,
        _ => {}
    }
    // GB9, GB9a, GB9b
    if matches!(gb, Gcb::Extend | Gcb::Zwj | Gcb::SpacingMark) || ga == Gcb::Prepend {
        return Pair::Join;
    }
    // GB9c: Consonant [Extend Linker]* Linker [Extend Linker]* × Consonant
    if b.incb() == InCb::Consonant && matches!(a.incb(), InCb::Linker | InCb::Extend) {
        return Pair::Context;
    }
    // GB11: ExtPict Extend* ZWJ × ExtPict
    if ga == Gcb::Zwj && b.ext_pict() {
        return Pair::Context;
    }
    // GB12, GB13
    if ga == Gcb::RegionalIndicator && gb == Gcb::RegionalIndicator {
        return Pair::Context;
    }
    Pair::Break // GB999
}

/// The context GB9c, GB11 and GB12/13 need, from the code points since the last boundary.
#[derive(Clone, Copy, Default)]
struct State {
    /// GB9c: 0 nothing, 1 a consonant and extenders, 2 a consonant, extenders and a linker.
    conjunct: u8,
    /// GB11: 0 nothing, 1 ExtPict Extend*, 2 ExtPict Extend* ZWJ.
    emoji: u8,
    /// GB12/13: an odd number of regional indicators in a row just before.
    ri_odd: bool,
}

impl State {
    fn push(&mut self, p: Props) {
        self.conjunct = match (p.incb(), self.conjunct) {
            (InCb::Consonant, _) => 1,
            (InCb::Linker, 1 | 2) => 2,
            (InCb::Extend, s) => s,
            _ => 0,
        };
        self.emoji = if p.ext_pict() {
            1
        } else {
            match (p.gcb(), self.emoji) {
                (Gcb::Extend, 1) => 1,
                (Gcb::Zwj, 1) => 2,
                _ => 0,
            }
        };
        self.ri_odd = p.gcb() == Gcb::RegionalIndicator && !self.ri_odd;
    }

    /// Whether a [`Pair::Context`] pair joins, `b` being the second code point.
    fn joins(&self, b: Props) -> bool {
        if b.gcb() == Gcb::RegionalIndicator {
            self.ri_odd
        } else if b.incb() == InCb::Consonant && self.conjunct == 2 {
            true
        } else {
            b.ext_pict() && self.emoji == 2
        }
    }
}

/// The boundary after the cluster starting at `start` (which must be a boundary and a char boundary).
pub(super) fn next_boundary(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let Some(&b0) = bytes.get(start) else { return s.len() };
    // Two ASCII bytes always break between them, but for CR LF.
    if b0 < 0x80 {
        match bytes.get(start + 1) {
            None => return s.len(),
            Some(&b1) if b1 < 0x80 && !(b0 == b'\r' && b1 == b'\n') && fast_path_on() => return start + 1,
            _ => {}
        }
    }
    let mut chars = s[start..].char_indices();
    let Some((_, c0)) = chars.next() else { return s.len() };
    let mut prev = Props::of(c0);
    let mut state = State::default();
    state.push(prev);
    for (i, c) in chars {
        let p = Props::of(c);
        let join = match pair(prev, p) {
            Pair::Break => false,
            Pair::Join => true,
            Pair::Context => state.joins(p),
        };
        if !join {
            return start + i;
        }
        state.push(p);
        prev = p;
    }
    s.len()
}

fn floor_char_boundary(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut i = i;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// A boundary at or before `p` (a char boundary): steps back until a pair breaks without needing context.
fn safe_start(s: &str, p: usize) -> usize {
    let mut p = p;
    while p > 0 && p < s.len() {
        let Some(c2) = s[p..].chars().next() else { return p };
        let Some(c1) = s[..p].chars().next_back() else { return p };
        if pair(Props::of(c1), Props::of(c2)) == Pair::Break {
            return p;
        }
        p -= c1.len_utf8();
    }
    p
}

/// Whether byte offset `i` of `s` is a grapheme cluster boundary (the start and the end of the text are; offsets
/// inside a UTF-8 sequence or past the end are not).
pub fn is_grapheme_boundary(s: &str, i: usize) -> bool {
    if i == 0 || i == s.len() {
        return true;
    }
    if i > s.len() || !s.is_char_boundary(i) {
        return false;
    }
    let mut b = safe_start(s, i);
    while b < i {
        b = next_boundary(s, b);
    }
    b == i
}

/// The first grapheme cluster boundary after byte offset `i` (`s.len()` when `i` is at or past the last one).
/// `i` need not be a boundary nor a char boundary.
pub fn next_grapheme_boundary(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut b = safe_start(s, floor_char_boundary(s, i));
    loop {
        b = next_boundary(s, b);
        if b > i {
            return b;
        }
    }
}

/// The last grapheme cluster boundary before byte offset `i` (0 when `i` is 0; offsets past the end count as the
/// end). `i` need not be a boundary nor a char boundary.
pub fn prev_grapheme_boundary(s: &str, i: usize) -> usize {
    let i = i.min(s.len());
    if i == 0 {
        return 0;
    }
    let f = floor_char_boundary(s, i);
    // The last char boundary before i.
    let t = if f < i { f } else { floor_char_boundary(s, i - 1) };
    let mut b = safe_start(s, t);
    loop {
        let n = next_boundary(s, b);
        if n > t {
            return b;
        }
        b = n;
    }
}

/// The grapheme clusters of `s`, in order: see [`graphemes`].
#[derive(Clone, Debug)]
pub struct Graphemes<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> Graphemes<'a> {
    /// The text not yet given out.
    pub fn as_str(&self) -> &'a str {
        &self.s[self.pos..]
    }
}

impl<'a> Iterator for Graphemes<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        if self.pos >= self.s.len() {
            return None;
        }
        let end = next_boundary(self.s, self.pos);
        let item = &self.s[self.pos..end];
        self.pos = end;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.s.len() - self.pos;
        (left.min(1), Some(left))
    }
}

impl FusedIterator for Graphemes<'_> {}

/// The grapheme clusters of `s` with their byte offsets: see [`grapheme_indices`].
#[derive(Clone, Debug)]
pub struct GraphemeIndices<'a> {
    inner: Graphemes<'a>,
}

impl<'a> Iterator for GraphemeIndices<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<(usize, &'a str)> {
        let at = self.inner.pos;
        self.inner.next().map(|g| (at, g))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl FusedIterator for GraphemeIndices<'_> {}

/// The extended grapheme clusters of `s` (UAX #29): what a reader takes for one character, such as a letter and
/// its accents, a Hangul syllable from its jamo, an Indic conjunct, an emoji with its modifiers and ZWJ
/// sequence, a flag, or CR LF. Joined back together they give `s`.
///
/// ```
/// use brightkiln::unicode::graphemes;
/// // Devanagari "kṣi" (a conjunct and a vowel sign) is one cluster; so is a waving hand with a skin tone.
/// let g: Vec<&str> = graphemes("क्षि👋🏽!\r\n").collect();
/// assert_eq!(g, ["क्षि", "👋🏽", "!", "\r\n"]);
/// ```
pub fn graphemes(s: &str) -> Graphemes<'_> {
    Graphemes { s, pos: 0 }
}

/// The extended grapheme clusters of `s` with the byte offset each starts at.
///
/// ```
/// use brightkiln::unicode::grapheme_indices;
/// let g: Vec<(usize, &str)> = grapheme_indices("ae\u{301}b").collect();
/// assert_eq!(g, [(0, "a"), (1, "e\u{301}"), (4, "b")]);
/// ```
pub fn grapheme_indices(s: &str) -> GraphemeIndices<'_> {
    GraphemeIndices { inner: graphemes(s) }
}
