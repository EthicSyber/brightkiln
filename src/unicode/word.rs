//! Word boundaries (UAX #29, Unicode 17.0.0).
//!
//! The text is read as elements (WB4): a code point and the Extend, Format and ZWJ code points after it, except
//! after CR, LF and Newline (and at the start of the text), where those stand on their own. Between two elements,
//! [`joins`] applies WB3 to WB999 with the element before the pair and the one after it (WB6, WB7, WB7b, WB7c,
//! WB11, WB12) and the count of regional indicators before (WB15, WB16); WB3c and WB3d look at the code points on
//! either side of the boundary themselves.
//!
//! Going backwards starts from a [`safe_start`]: a point where the rules break whatever came before and where no
//! rule after it looks back past it.

use super::{general_category, Props, Wb};
use std::iter::FusedIterator;

/// One element: a code point and the Extend, Format and ZWJ after it (WB4).
#[derive(Clone, Copy, Debug)]
struct El {
    start: usize,
    end: usize,
    /// The first code point's Word_Break.
    wb: Wb,
    /// The first code point is Extended_Pictographic (WB3c).
    pict: bool,
    /// The last code point is ZWJ (WB3c).
    zwj_last: bool,
    /// The element is one WSegSpace code point (WB3d's left side).
    lone_space: bool,
}

fn newline(w: Wb) -> bool {
    matches!(w, Wb::Cr | Wb::Lf | Wb::Newline)
}

fn ignored(w: Wb) -> bool {
    matches!(w, Wb::Extend | Wb::Format | Wb::Zwj)
}

/// The element starting at `i` (a char boundary), `None` at the end.
fn element(s: &str, i: usize) -> Option<El> {
    let mut chars = s.get(i..)?.char_indices();
    let (_, c) = chars.next()?;
    let p = Props::of(c);
    let wb = p.wb();
    let mut el = El {
        start: i,
        end: i + c.len_utf8(),
        wb,
        pict: p.ext_pict(),
        zwj_last: wb == Wb::Zwj,
        lone_space: wb == Wb::WSegSpace,
    };
    if newline(wb) {
        return Some(el);
    }
    for (j, c) in chars {
        let w = Props::of(c).wb();
        if !ignored(w) {
            break;
        }
        el.end = i + j + c.len_utf8();
        el.zwj_last = w == Wb::Zwj;
        el.lone_space = false;
    }
    Some(el)
}

fn ah(w: Wb) -> bool {
    matches!(w, Wb::ALetter | Wb::HebrewLetter)
}

fn mid_letter(w: Wb) -> bool {
    matches!(w, Wb::MidLetter | Wb::MidNumLet | Wb::SingleQuote)
}

fn mid_num(w: Wb) -> bool {
    matches!(w, Wb::MidNum | Wb::MidNumLet | Wb::SingleQuote)
}

/// Whether the rules join elements `a` and `b`, with the element before `a` (`p`), the one after `b` (`n`) and
/// whether an odd number of regional indicators ends at `a`.
fn joins(p: Option<Wb>, a: &El, b: &El, n: Option<Wb>, ri_odd: bool) -> bool {
    let (x, y) = (a.wb, b.wb);
    // WB3, WB3a, WB3b
    if x == Wb::Cr && y == Wb::Lf {
        return true;
    }
    if newline(x) || newline(y) {
        return false;
    }
    // WB3c: ZWJ × \p{Extended_Pictographic}
    if a.zwj_last && b.pict {
        return true;
    }
    // WB3d: WSegSpace × WSegSpace
    if a.lone_space && y == Wb::WSegSpace {
        return true;
    }
    match (x, y) {
        // WB5
        (x, y) if ah(x) && ah(y) => true,
        // WB6, WB7
        (x, y) if ah(x) && mid_letter(y) && n.is_some_and(ah) => true,
        (x, y) if p.is_some_and(ah) && mid_letter(x) && ah(y) => true,
        // WB7a, WB7b, WB7c
        (Wb::HebrewLetter, Wb::SingleQuote) => true,
        (Wb::HebrewLetter, Wb::DoubleQuote) if n == Some(Wb::HebrewLetter) => true,
        (Wb::DoubleQuote, Wb::HebrewLetter) if p == Some(Wb::HebrewLetter) => true,
        // WB8, WB9, WB10
        (Wb::Numeric, Wb::Numeric) => true,
        (x, Wb::Numeric) if ah(x) => true,
        (Wb::Numeric, y) if ah(y) => true,
        // WB11, WB12
        (x, Wb::Numeric) if p == Some(Wb::Numeric) && mid_num(x) => true,
        (Wb::Numeric, y) if mid_num(y) && n == Some(Wb::Numeric) => true,
        // WB13, WB13a, WB13b
        (Wb::Katakana, Wb::Katakana) => true,
        (Wb::ALetter | Wb::HebrewLetter | Wb::Numeric | Wb::Katakana | Wb::ExtendNumLet, Wb::ExtendNumLet) => true,
        (Wb::ExtendNumLet, Wb::ALetter | Wb::HebrewLetter | Wb::Numeric | Wb::Katakana) => true,
        // WB15, WB16
        (Wb::RegionalIndicator, Wb::RegionalIndicator) => ri_odd,
        // WB999
        _ => false,
    }
}

/// Walks the elements from a boundary, giving each boundary after it.
#[derive(Clone, Debug)]
struct Walk<'a> {
    s: &'a str,
    prev: Option<Wb>,
    cur: Option<El>,
    ahead: Option<El>,
    ri_odd: bool,
}

impl<'a> Walk<'a> {
    /// From `start`, which must be a boundary from which nothing before matters: the start of the text or a
    /// [`safe_start`].
    fn new(s: &'a str, start: usize) -> Walk<'a> {
        let cur = element(s, start);
        let ahead = cur.and_then(|c| element(s, c.end));
        let ri_odd = cur.is_some_and(|c| c.wb == Wb::RegionalIndicator);
        Walk { s, prev: None, cur, ahead, ri_odd }
    }

    /// The next boundary, `None` past the end.
    fn next_break(&mut self) -> Option<usize> {
        loop {
            let a = self.cur?;
            let Some(b) = self.ahead else {
                self.cur = None;
                return Some(a.end);
            };
            let n = element(self.s, b.end);
            let join = joins(self.prev, &a, &b, n.map(|e| e.wb), self.ri_odd);
            self.ri_odd = b.wb == Wb::RegionalIndicator && !(a.wb == Wb::RegionalIndicator && self.ri_odd);
            self.prev = Some(a.wb);
            self.cur = Some(b);
            self.ahead = n;
            if !join {
                return Some(b.start);
            }
        }
    }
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

/// A boundary at or before `p` (a char boundary, before the end) from which [`Walk`] may start: the start of the
/// text, or a point between code points `x` and `y` where the rules break whatever came before and none after it
/// looks back past it: `y` is Other (but an Extended_Pictographic after a ZWJ), WSegSpace (but after one), CR, LF
/// or Newline (but LF after CR), or `x` is CR, LF or Newline (but before LF).
fn safe_start(s: &str, p: usize) -> usize {
    let mut p = p.min(s.len());
    while p > 0 {
        let (Some(x), Some(y)) = (s[..p].chars().next_back(), s[p..].chars().next()) else {
            // At the end: step back.
            p -= s[..p].chars().next_back().map_or(1, char::len_utf8);
            continue;
        };
        let (px, py) = (Props::of(x), Props::of(y));
        let (wx, wy) = (px.wb(), py.wb());
        let safe = match wy {
            _ if wx == Wb::Cr && wy == Wb::Lf => false,
            _ if newline(wx) => true,
            Wb::Cr | Wb::Lf | Wb::Newline => true,
            Wb::Other => !(wx == Wb::Zwj && py.ext_pict()),
            Wb::WSegSpace => wx != Wb::WSegSpace && wx != Wb::Zwj,
            _ => false,
        };
        if safe {
            return p;
        }
        p -= x.len_utf8();
    }
    0
}

/// Whether byte offset `i` of `s` is a word boundary (the start and the end of the text are; offsets inside a
/// UTF-8 sequence or past the end are not).
pub fn is_word_boundary(s: &str, i: usize) -> bool {
    if i == 0 || i == s.len() {
        return true;
    }
    if i > s.len() || !s.is_char_boundary(i) {
        return false;
    }
    let start = safe_start(s, i);
    if start == i {
        return true;
    }
    let mut w = Walk::new(s, start);
    while let Some(b) = w.next_break() {
        if b >= i {
            return b == i;
        }
    }
    false
}

/// The first word boundary after byte offset `i` (`s.len()` when `i` is at or past the last one). `i` need not be
/// a boundary nor a char boundary.
pub fn next_word_boundary(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut w = Walk::new(s, safe_start(s, floor_char_boundary(s, i)));
    while let Some(b) = w.next_break() {
        if b > i {
            return b;
        }
    }
    s.len()
}

/// The last word boundary before byte offset `i` (0 when `i` is 0; offsets past the end count as the end). `i`
/// need not be a boundary nor a char boundary.
pub fn prev_word_boundary(s: &str, i: usize) -> usize {
    let i = i.min(s.len());
    if i == 0 {
        return 0;
    }
    let f = floor_char_boundary(s, i);
    // The last char boundary before i.
    let t = if f < i { f } else { floor_char_boundary(s, i - 1) };
    let start = safe_start(s, t);
    let mut last = start;
    let mut w = Walk::new(s, start);
    while let Some(b) = w.next_break() {
        if b >= i {
            break;
        }
        last = b;
    }
    last
}

/// Whether a word segment is a word: it holds a letter or a number (General_Category L or N), or a connector such
/// as `_` (Word_Break ExtendNumLet). Spaces, punctuation, symbols and emoji are not.
///
/// ```
/// use brightkiln::unicode::is_word_like;
/// assert!(is_word_like("don't") && is_word_like("3.14") && is_word_like("日") && is_word_like("_"));
/// assert!(!is_word_like("  ") && !is_word_like("!") && !is_word_like("👍🏽"));
/// ```
pub fn is_word_like(segment: &str) -> bool {
    segment.chars().any(|c| {
        let g = general_category(c);
        g.is_letter() || g.is_number() || Props::of(c).wb() == Wb::ExtendNumLet
    })
}

/// The word segments of `s`, in order: see [`word_segments`].
#[derive(Clone, Debug)]
pub struct WordSegments<'a> {
    walk: Walk<'a>,
    pos: usize,
}

impl<'a> WordSegments<'a> {
    /// The text not yet given out.
    pub fn as_str(&self) -> &'a str {
        &self.walk.s[self.pos..]
    }
}

impl<'a> Iterator for WordSegments<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let end = self.walk.next_break()?;
        let item = &self.walk.s[self.pos..end];
        self.pos = end;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.walk.s.len() - self.pos;
        (left.min(1), Some(left))
    }
}

impl FusedIterator for WordSegments<'_> {}

/// The word segments of `s` with their byte offsets: see [`word_segment_indices`].
#[derive(Clone, Debug)]
pub struct WordSegmentIndices<'a> {
    inner: WordSegments<'a>,
}

impl<'a> Iterator for WordSegmentIndices<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<(usize, &'a str)> {
        let at = self.inner.pos;
        self.inner.next().map(|g| (at, g))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl FusedIterator for WordSegmentIndices<'_> {}

/// The text between word boundaries (UAX #29's default word boundaries): words (letters and numbers with what
/// joins them, such as `don't`, `3.14` or `foo_bar`), runs of spaces, and each other character (punctuation,
/// symbols, emoji sequences, ideographs; no dictionary is used, so Chinese, Japanese and Thai text gives a segment
/// per ideograph or letter run as the rules say). Joined back together they give `s`; [`is_word_like`] tells
/// words from the rest.
///
/// ```
/// use brightkiln::unicode::{is_word_like, word_segments};
/// let s: Vec<&str> = word_segments("Don't pay $3.14, ok?").collect();
/// assert_eq!(s, ["Don't", " ", "pay", " ", "$", "3.14", ",", " ", "ok", "?"]);
/// let words: Vec<&str> = word_segments("Don't pay $3.14, ok?").filter(|w| is_word_like(w)).collect();
/// assert_eq!(words, ["Don't", "pay", "3.14", "ok"]);
/// ```
pub fn word_segments(s: &str) -> WordSegments<'_> {
    WordSegments { walk: Walk::new(s, 0), pos: 0 }
}

/// The word segments of `s` with the byte offset each starts at.
///
/// ```
/// use brightkiln::unicode::word_segment_indices;
/// let s: Vec<(usize, &str)> = word_segment_indices("a1 b").collect();
/// assert_eq!(s, [(0, "a1"), (2, " "), (3, "b")]);
/// ```
pub fn word_segment_indices(s: &str) -> WordSegmentIndices<'_> {
    WordSegmentIndices { inner: word_segments(s) }
}
