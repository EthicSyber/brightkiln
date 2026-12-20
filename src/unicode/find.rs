//! Case folding (the Unicode Standard, 3.13) and finding text: matches that ignore case and how accents were typed,
//! and whole words.
//!
//! Text is compared by keys: a grapheme cluster's key is its NFD, case folded and in NFD again unless the case
//! matters. Decomposing, folding and ordering marks never reach across a cluster boundary, so a text's key is its
//! clusters' keys one after another, and a match from boundary to boundary is the query's key found in it.

use super::fold_tables::{FOLD1, FOLD2, FOLD_FULL, FOLD_RECORDS};
use super::grapheme::next_boundary;
use super::norm::{decompose, reorder};
use super::{word_segment_indices, WordSegmentIndices};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::iter::FusedIterator;
use std::ops::Range;
use std::sync::Arc;

/// Gives the characters `c` folds to (full case folding: one to three).
fn fold_char(c: char, mut f: impl FnMut(char)) {
    if c.is_ascii() {
        return f(c.to_ascii_lowercase());
    }
    let chr = |x: u32| char::from_u32(x).unwrap_or(char::REPLACEMENT_CHARACTER);
    let x = c as usize;
    let rec = FOLD1.get(x >> 6).map_or(0, |&b| FOLD_RECORDS[usize::from(FOLD2[usize::from(b) << 6 | (x & 63)])]);
    match (rec & 3) as usize {
        0 => f(chr((c as u32).wrapping_add_signed(rec >> 2))),
        n => {
            let at = (rec >> 2) as usize;
            FOLD_FULL[at..at + n].iter().for_each(|&x| f(chr(x)));
        }
    }
}

/// `s` with its case folded away (Unicode's full case folding, `CaseFolding.txt`'s C and F): for comparing text, not
/// for showing it. `ß` and `ẞ` give `ss`, `Σ`, `σ` and the final `ς` one `σ`; Turkish's dotted and dotless i are not
/// told apart by language (`I` gives `i`, `İ` gives `i` and a combining dot, `ı` stays). Borrows `s` when nothing
/// changes. Accents typed differently stay different: take [`nfd`](super::nfd) before and after to compare those too,
/// or use [`find`].
///
/// ```
/// use brightkiln::unicode::fold_case;
/// assert_eq!(fold_case("Straße"), fold_case("STRASSE"));
/// assert_eq!(fold_case("ΣΊΣΥΦΟΣ"), "σίσυφοσ");
/// ```
pub fn fold_case(s: &str) -> Cow<'_, str> {
    let mut buf = ['\0'; 3];
    for (i, c) in s.char_indices() {
        let mut n = 0;
        fold_char(c, |x| {
            buf[n] = x;
            n += 1;
        });
        if n != 1 || buf[0] != c {
            let mut out = String::with_capacity(s.len());
            out.push_str(&s[..i]);
            s[i..].chars().for_each(|c| fold_char(c, |x| out.push(x)));
            return Cow::Owned(out);
        }
    }
    Cow::Borrowed(s)
}

/// How [`find`] matches. The default ignores case and finds parts of words.
///
/// ```
/// use brightkiln::unicode::{find, FindOptions};
/// let t = "Can't a can? I can.";
/// let exact = FindOptions { match_case: true, ..Default::default() };
/// assert_eq!(find(t, "can", FindOptions::default()).count(), 3);
/// assert_eq!(find(t, "can", exact).count(), 2);
/// assert_eq!(find(t, "can", FindOptions { whole_word: true, ..Default::default() }).next(), Some(8..11));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FindOptions {
    /// Upper and lower case differ (else text is compared by [`fold_case`]).
    pub match_case: bool,
    /// Both ends of a match must be word boundaries ([`is_word_boundary`](super::is_word_boundary)), as a double
    /// click selects words: `can` is not found in `can't` nor `foo` in `foo.bar` or `foo_bar`, each one word. Most
    /// Chinese and Japanese characters are words of their own.
    pub whole_word: bool,
}

/// A character's marks and classes while a cluster's key is made (kept between clusters to save allocating).
type Scratch = (Vec<(char, u8)>, Vec<(char, u8)>);

/// Puts the key of a grapheme cluster in `key`.
fn cluster_key(cluster: &str, match_case: bool, key: &mut Vec<char>, scratch: &mut Scratch) {
    key.clear();
    if let [b] = cluster.as_bytes() {
        let c = char::from(*b);
        key.push(if match_case { c } else { c.to_ascii_lowercase() });
        return;
    }
    let (a, b) = scratch;
    a.clear();
    cluster.chars().for_each(|c| decompose(c, |c, ccc| a.push((c, ccc))));
    reorder(a);
    if match_case {
        return key.extend(a.iter().map(|x| x.0));
    }
    b.clear();
    for &(c, _) in a.iter() {
        fold_char(c, |c| decompose(c, |c, ccc| b.push((c, ccc))));
    }
    reorder(b);
    key.extend(b.iter().map(|x| x.0));
}

/// The length of the part of `text` that `prefix` matches at its start (up to a grapheme boundary), ignoring case
/// and how accents were typed.
pub(crate) fn match_prefix(text: &str, prefix: &str) -> Option<usize> {
    // Most texts differ at once: a first character that is ASCII, alone in its cluster, and another letter.
    let lone = |s: &str| match s.as_bytes() {
        [a, rest @ ..] if rest.first().is_none_or(u8::is_ascii) && *a != b'\r' => a.is_ascii().then_some(*a),
        _ => None,
    };
    if let (Some(a), Some(b)) = (lone(text), lone(prefix)) {
        if !a.eq_ignore_ascii_case(&b) {
            return None;
        }
    }
    let (mut a, mut b, mut scratch) = (Vec::new(), Vec::new(), Scratch::default());
    let (mut i, mut j) = (0, 0); // in `text` and `prefix`
    let (mut x, mut y) = (0, 0); // in `a` and `b`
    loop {
        if y == b.len() {
            if j == prefix.len() {
                return (x == a.len()).then_some(i);
            }
            let e = next_boundary(prefix, j);
            cluster_key(&prefix[j..e], false, &mut b, &mut scratch);
            (j, y) = (e, 0);
        }
        if x == a.len() {
            if i == text.len() {
                return None;
            }
            let e = next_boundary(text, i);
            cluster_key(&text[i..e], false, &mut a, &mut scratch);
            (i, x) = (e, 0);
        }
        if a[x] != b[y] {
            return None;
        }
        (x, y) = (x + 1, y + 1);
    }
}

/// A query ready to search with: its key and, for each length matched, the longest shorter match its end also is
/// (Knuth, Morris and Pratt's table), so a search reads each character of the text once.
#[derive(Debug)]
pub(crate) struct Query {
    key: Vec<char>,
    back: Vec<u32>,
    options: FindOptions,
}

impl Query {
    pub fn new(query: &str, options: FindOptions) -> Query {
        let (mut key, mut part, mut scratch) = (Vec::new(), Vec::new(), Scratch::default());
        for g in super::graphemes(query) {
            cluster_key(g, options.match_case, &mut part, &mut scratch);
            key.append(&mut part);
        }
        // back[n]: for n characters matched.
        let mut back = vec![0u32; key.len() + 1];
        let mut k = 0;
        for i in 1..key.len() {
            while k > 0 && key[i] != key[k] {
                k = back[k] as usize;
            }
            k += usize::from(key[i] == key[k]);
            back[i + 1] = k as u32;
        }
        Query { key, back, options }
    }

    /// The matches in `text`, in order.
    pub fn find<'a>(self: &Arc<Query>, text: &'a str) -> Matches<'a> {
        Matches {
            text,
            pos: if self.key.is_empty() { text.len() } else { 0 },
            words: self.options.whole_word.then(|| Words { at: 0, walk: word_segment_indices(text) }),
            query: self.clone(),
            matched: 0,
            read: 0,
            starts: VecDeque::new(),
            key: Vec::new(),
            scratch: Scratch::default(),
        }
    }
}

/// The word boundaries of a text, walked forward beside a search.
#[derive(Clone, Debug)]
struct Words<'a> {
    /// The last boundary reached.
    at: usize,
    walk: WordSegmentIndices<'a>,
}

impl Words<'_> {
    /// Whether `i` is a word boundary (asked with offsets that never go down).
    fn is_boundary(&mut self, i: usize) -> bool {
        while self.at < i {
            let Some((start, word)) = self.walk.next() else { return false };
            self.at = start + word.len();
        }
        self.at == i
    }
}

/// The matches of a query in a text, as byte ranges: see [`find`].
#[derive(Clone, Debug)]
pub struct Matches<'a> {
    text: &'a str,
    query: Arc<Query>,
    /// The next cluster to read.
    pos: usize,
    /// How much of the query's key ends at `pos`.
    matched: usize,
    /// Characters of the text's key read so far.
    read: usize,
    /// Clusters a match under way may start at: where in the text's key, where in the text, and (for whole words)
    /// whether a word starts there.
    starts: VecDeque<(usize, usize, bool)>,
    words: Option<Words<'a>>,
    key: Vec<char>,
    scratch: Scratch,
}

impl Iterator for Matches<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        let (text, q) = (self.text, self.query.clone());
        let bytes = text.as_bytes();
        let m = q.key.len();
        while self.pos < bytes.len() {
            let at = self.pos;
            // A lone ASCII byte (the next one ASCII too, and no CR) is a cluster.
            let lone = |i: usize| bytes[i] < 0x80 && bytes[i] != b'\r' && bytes.get(i + 1).is_none_or(|&b| b < 0x80);
            let end = if lone(at) {
                if self.matched == 0 {
                    let first = q.key[0];
                    let differs =
                        |b: u8| char::from(if q.options.match_case { b } else { b.to_ascii_lowercase() }) != first;
                    let mut i = at;
                    while i < bytes.len() && lone(i) && differs(bytes[i]) {
                        i += 1;
                    }
                    if i > at {
                        self.pos = i;
                        continue;
                    }
                }
                at + 1
            } else {
                next_boundary(text, at)
            };
            let mut key = std::mem::take(&mut self.key);
            cluster_key(&text[at..end], q.options.match_case, &mut key, &mut self.scratch);
            let word = self.words.as_mut().is_none_or(|w| w.is_boundary(at));
            self.starts.push_back((self.read, at, word));
            self.pos = end;
            let mut found = None;
            for (i, &c) in key.iter().enumerate() {
                while self.matched > 0 && q.key[self.matched] != c {
                    self.matched = q.back[self.matched] as usize;
                }
                self.matched += usize::from(q.key[self.matched] == c);
                self.read += 1;
                while self.starts.front().is_some_and(|s| s.0 + self.matched < self.read) {
                    self.starts.pop_front();
                }
                if self.matched < m {
                    continue;
                }
                if i + 1 == key.len() {
                    if let Some(&(_, start, true)) = self.starts.front().filter(|s| s.0 + m == self.read) {
                        if self.words.as_mut().is_none_or(|w| w.is_boundary(end)) {
                            found = Some(start..end);
                            break;
                        }
                    }
                }
                self.matched = q.back[m] as usize;
                while self.starts.front().is_some_and(|s| s.0 + self.matched < self.read) {
                    self.starts.pop_front();
                }
            }
            self.key = key;
            if found.is_some() {
                self.matched = 0;
                self.starts.clear();
                return found;
            }
        }
        None
    }
}

impl FusedIterator for Matches<'_> {}

/// Where `query` is in `text`: the byte ranges of its matches, left to right, none overlapping (none for an empty
/// query).
///
/// Text compares by [`fold_case`] unless [`FindOptions::match_case`], and always by canonical equivalence: an accented
/// letter matches however it was typed (`é`, or `e` and U+0301; see [`nfd`](super::nfd)). Both ends of a match are
/// [grapheme boundaries](super::is_grapheme_boundary), so a match never takes part of what a reader sees as one
/// character: `ss` finds `ß`, `s` does not, and `e` does not find `é`. Takes time in proportion to the text,
/// whatever the query.
///
/// ```
/// use brightkiln::unicode::{find, FindOptions};
/// let t = "Straße, STRASSE; cafe\u{301}";
/// let all = |q| find(t, q, FindOptions::default()).map(|r| &t[r]).collect::<Vec<_>>();
/// assert_eq!(all("strasse"), ["Straße", "STRASSE"]);
/// assert_eq!(all("CAFÉ"), ["cafe\u{301}"]);
/// assert!(all("cafe").is_empty());
/// ```
pub fn find<'a>(text: &'a str, query: &str, options: FindOptions) -> Matches<'a> {
    Arc::new(Query::new(query, options)).find(text)
}
