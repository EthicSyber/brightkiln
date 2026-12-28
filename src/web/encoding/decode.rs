//! Decoders. The standard describes them as machines that take a byte at a time and may give bytes back; here each
//! looks at the bytes from one position on and says what they start with ([`step`]), which comes to the same and needs
//! no state but ISO-2022-JP's.

use super::tables::{BIG5, EUC_KR, GB18030, GB18030_RANGES, JIS0208, JIS0212};
use super::{ascii_run, index_char, index_u16, Encoding};
use std::borrow::Cow;
use std::fmt;

/// What [`Encoding::decode`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Decoded<'a> {
    /// The text; borrowed when the input is UTF-8 without a fault.
    pub text: Cow<'a, str>,
    /// The encoding it was read in: the one asked for, or the byte order mark's.
    pub encoding: Encoding,
    /// How many malformed sequences became U+FFFD.
    pub errors: usize,
}

/// Bytes that are not text in an encoding ([`Encoding::decode_strict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodeError {
    /// The encoding they were read in.
    pub encoding: Encoding,
    /// Where the first malformed sequence starts, in bytes.
    pub offset: usize,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not valid {} at byte {}", self.encoding, self.offset)
    }
}

impl std::error::Error for DecodeError {}

/// What the bytes at a position start with; the numbers are the bytes it takes, never 0.
#[derive(Clone, Copy, Debug)]
enum Step {
    Char(char, usize),
    /// Big5 has four sequences of two characters.
    Two(char, char, usize),
    /// Bytes that say nothing by themselves (an escape sequence).
    Skip(usize),
    /// One malformed sequence.
    Bad(usize),
    /// Nothing more comes of the input (the replacement encoding).
    Done,
    /// A sequence that more input may complete.
    More,
}

/// ISO-2022-JP's character sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Set {
    #[default]
    Ascii,
    Roman,
    Katakana,
    Jis0208,
}

/// What a decoder keeps between sequences; only ISO-2022-JP and the replacement encoding do.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    set: Set,
    /// An escape sequence came last (another right after it is an error).
    escaped: bool,
    /// The replacement encoding has given its one error.
    done: bool,
}

/// What `b`, which is not empty, starts with. With `last`, no more input follows, and never `Step::More` comes.
fn step(encoding: Encoding, b: &[u8], last: bool, state: &mut State) -> Step {
    match encoding {
        Encoding::Replacement => {
            return if std::mem::replace(&mut state.done, true) { Step::Done } else { Step::Bad(b.len()) };
        }
        Encoding::Iso2022Jp => return iso_2022_jp(b, last, state),
        Encoding::Utf16Be => return utf_16(b, last, u16::from_be_bytes),
        Encoding::Utf16Le => return utf_16(b, last, u16::from_le_bytes),
        _ => {}
    }
    let lead = b[0];
    if lead.is_ascii() {
        return Step::Char(char::from(lead), 1);
    }
    match encoding {
        Encoding::Utf8 => utf_8(b, last),
        Encoding::Gbk | Encoding::Gb18030 => gb18030(b, last),
        Encoding::Big5 => pair(b, last, matches!(lead, 0x81..=0xFE), |t| {
            let offset = if t < 0x7F { 0x40 } else { 0x62 };
            let pointer = matches!(t, 0x40..=0x7E | 0xA1..=0xFE)
                .then(|| usize::from(lead - 0x81) * 157 + usize::from(t - offset))?;
            match pointer {
                1133 => Some(Step::Two('\u{CA}', '\u{304}', 2)),
                1135 => Some(Step::Two('\u{CA}', '\u{30C}', 2)),
                1164 => Some(Step::Two('\u{EA}', '\u{304}', 2)),
                1166 => Some(Step::Two('\u{EA}', '\u{30C}', 2)),
                p => index_char(BIG5, p).map(|c| Step::Char(c, 2)),
            }
        }),
        Encoding::EucKr => pair(b, last, matches!(lead, 0x81..=0xFE), |t| {
            let pointer = matches!(t, 0x41..=0xFE).then(|| usize::from(lead - 0x81) * 190 + usize::from(t - 0x41))?;
            index_char(EUC_KR, pointer).map(|c| Step::Char(c, 2))
        }),
        Encoding::ShiftJis => match lead {
            0x80 => Step::Char('\u{80}', 1),
            0xA1..=0xDF => Step::Char(katakana(lead - 0xA1), 1),
            _ => pair(b, last, matches!(lead, 0x81..=0x9F | 0xE0..=0xFC), |t| {
                let offset = if t < 0x7F { 0x40 } else { 0x41 };
                let lead_offset = if lead < 0xA0 { 0x81 } else { 0xC1 };
                let pointer = matches!(t, 0x40..=0x7E | 0x80..=0xFC)
                    .then(|| usize::from(lead - lead_offset) * 188 + usize::from(t - offset))?;
                let c = match pointer {
                    8836..=10715 => char::from_u32(0xE000 - 8836 + pointer as u32),
                    p => index_char(JIS0208, p),
                };
                c.map(|c| Step::Char(c, 2))
            }),
        },
        Encoding::EucJp => euc_jp(b, last),
        Encoding::XUserDefined => match char::from_u32(0xF700 + u32::from(lead)) {
            Some(c) => Step::Char(c, 1),
            None => Step::Bad(1),
        },
        single => match single.single().map_or(0, |at| index_u16(at, usize::from(lead - 0x80))) {
            0 => Step::Bad(1),
            c => Step::Char(char::from_u32(u32::from(c)).unwrap_or(char::REPLACEMENT_CHARACTER), 1),
        },
    }
}

/// Halfwidth katakana `i`, from U+FF61.
fn katakana(i: u8) -> char {
    char::from_u32(0xFF61 + u32::from(i)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// A sequence cut off: wait for the rest, or, when there is none, one error for all of it.
fn cut(b: &[u8], last: bool) -> Step {
    if last {
        Step::Bad(b.len())
    } else {
        Step::More
    }
}

/// A two-byte sequence that `find` looks its second byte up for. A second byte that makes no character is part of the
/// malformed sequence, unless it is ASCII.
fn pair(b: &[u8], last: bool, lead: bool, find: impl FnOnce(u8) -> Option<Step>) -> Step {
    if !lead {
        return Step::Bad(1);
    }
    let Some(&trail) = b.get(1) else { return cut(b, last) };
    find(trail).unwrap_or(Step::Bad(if trail.is_ascii() { 1 } else { 2 }))
}

fn utf_8(b: &[u8], last: bool) -> Step {
    let (len, low, high) = match b[0] {
        0xC2..=0xDF => (2, 0x80, 0xBF),
        0xE0 => (3, 0xA0, 0xBF),
        0xED => (3, 0x80, 0x9F),
        0xE1..=0xEF => (3, 0x80, 0xBF),
        0xF0 => (4, 0x90, 0xBF),
        0xF4 => (4, 0x80, 0x8F),
        0xF1..=0xF3 => (4, 0x80, 0xBF),
        _ => return Step::Bad(1),
    };
    let mut c = u32::from(b[0]) & (0x7F >> len);
    for i in 1..len {
        let Some(&t) = b.get(i) else { return cut(b, last) };
        let range = if i == 1 { low..=high } else { 0x80..=0xBF };
        if !range.contains(&t) {
            return Step::Bad(i);
        }
        c = c << 6 | (u32::from(t) & 0x3F);
    }
    char::from_u32(c).map_or(Step::Bad(len), |c| Step::Char(c, len))
}

fn utf_16(b: &[u8], last: bool, unit: fn([u8; 2]) -> u16) -> Step {
    let &[x, y, ref rest @ ..] = b else { return cut(b, last) };
    let first = u32::from(unit([x, y]));
    match first {
        0xD800..=0xDBFF => {
            let &[x, y, ..] = rest else { return cut(b, last) };
            match u32::from(unit([x, y])) {
                second @ 0xDC00..=0xDFFF => {
                    let c = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                    char::from_u32(c).map_or(Step::Bad(2), |c| Step::Char(c, 4))
                }
                _ => Step::Bad(2),
            }
        }
        _ => char::from_u32(first).map_or(Step::Bad(2), |c| Step::Char(c, 2)),
    }
}

/// The character of a four-byte sequence's pointer.
fn gb18030_range(pointer: usize) -> Option<char> {
    let c = match pointer {
        7457 => 0xE7C7,
        0..=39419 => {
            let i = GB18030_RANGES.partition_point(|&(p, _)| usize::from(p) <= pointer);
            let (p, c) = GB18030_RANGES[i.saturating_sub(1)];
            u32::from(c) + (pointer - usize::from(p)) as u32
        }
        189_000..=1_237_575 => 0x1_0000 + (pointer - 189_000) as u32,
        _ => return None,
    };
    char::from_u32(c)
}

fn gb18030(b: &[u8], last: bool) -> Step {
    let lead = b[0];
    match lead {
        0x80 => return Step::Char('\u{20AC}', 1),
        0xFF => return Step::Bad(1),
        _ => {}
    }
    let Some(&second) = b.get(1) else { return cut(b, last) };
    if !second.is_ascii_digit() {
        return pair(b, last, true, |t| {
            let offset = if t < 0x7F { 0x40 } else { 0x41 };
            let pointer = matches!(t, 0x40..=0x7E | 0x80..=0xFE)
                .then(|| usize::from(lead - 0x81) * 190 + usize::from(t - offset))?;
            index_char(GB18030, pointer).map(|c| Step::Char(c, 2))
        });
    }
    let Some(&third) = b.get(2) else { return cut(b, last) };
    if !matches!(third, 0x81..=0xFE) {
        return Step::Bad(1);
    }
    let Some(&fourth) = b.get(3) else { return cut(b, last) };
    if !fourth.is_ascii_digit() {
        return Step::Bad(1);
    }
    let pointer = usize::from(lead - 0x81) * 12600
        + usize::from(second - b'0') * 1260
        + usize::from(third - 0x81) * 10
        + usize::from(fourth - b'0');
    gb18030_range(pointer).map_or(Step::Bad(4), |c| Step::Char(c, 4))
}

fn euc_jp(b: &[u8], last: bool) -> Step {
    let lead = b[0];
    let find = |index, a: u8, t: u8| {
        matches!((a, t), (0xA1..=0xFE, 0xA1..=0xFE))
            .then(|| index_char(index, usize::from(a - 0xA1) * 94 + usize::from(t - 0xA1)))
            .flatten()
    };
    if let (0x8F, Some(&second @ 0xA1..=0xFE)) = (lead, b.get(1)) {
        let Some(&third) = b.get(2) else { return cut(b, last) };
        return match find(JIS0212, second, third) {
            Some(c) => Step::Char(c, 3),
            None => Step::Bad(if third.is_ascii() { 2 } else { 3 }),
        };
    }
    pair(b, last, matches!(lead, 0x8E | 0x8F | 0xA1..=0xFE), |t| match (lead, t) {
        (0x8E, 0xA1..=0xDF) => Some(Step::Char(katakana(t - 0xA1), 2)),
        _ => find(JIS0208, lead, t).map(|c| Step::Char(c, 2)),
    })
}

fn iso_2022_jp(b: &[u8], last: bool, state: &mut State) -> Step {
    if b[0] == 0x1B {
        let set = match b {
            [_, b'(', b'B', ..] => Set::Ascii,
            [_, b'(', b'J', ..] => Set::Roman,
            [_, b'(', b'I', ..] => Set::Katakana,
            [_, b'$', b'@' | b'B', ..] => Set::Jis0208,
            [_] | [_, b'(' | b'$'] if !last => return Step::More,
            _ => {
                state.escaped = false;
                return Step::Bad(1);
            }
        };
        state.set = set;
        return if std::mem::replace(&mut state.escaped, true) { Step::Bad(3) } else { Step::Skip(3) };
    }
    let found = match (state.set, b[0]) {
        (Set::Jis0208, lead @ 0x21..=0x7E) => match b.get(1) {
            None => match cut(b, last) {
                Step::More => return Step::More, // read again with the next byte: the state stays as it was
                bad => bad,
            },
            // the escape that cuts the character short is not part of it
            Some(0x1B) => Step::Bad(1),
            Some(&t @ 0x21..=0x7E) => index_char(JIS0208, usize::from(lead - 0x21) * 94 + usize::from(t - 0x21))
                .map_or(Step::Bad(2), |c| Step::Char(c, 2)),
            Some(_) => Step::Bad(2),
        },
        (Set::Roman, 0x5C) => Step::Char('\u{A5}', 1),
        (Set::Roman, 0x7E) => Step::Char('\u{203E}', 1),
        (Set::Ascii | Set::Roman, 0x0E | 0x0F) => Step::Bad(1),
        (Set::Ascii | Set::Roman, c @ 0..=0x7F) => Step::Char(char::from(c), 1),
        (Set::Katakana, c @ 0x21..=0x5F) => Step::Char(katakana(c - 0x21), 1),
        _ => Step::Bad(1),
    };
    state.escaped = false;
    found
}

/// Whether ASCII bytes between sequences are always themselves.
fn ascii_is_ascii(encoding: Encoding) -> bool {
    !matches!(encoding, Encoding::Iso2022Jp | Encoding::Utf16Be | Encoding::Utf16Le | Encoding::Replacement)
}

/// Reads as much of `b` as it can into `out`. Gives how many bytes it read, how many malformed sequences it met and,
/// with `strict`, stops before the first of them.
fn run(encoding: Encoding, b: &[u8], last: bool, strict: bool, state: &mut State, out: &mut String) -> (usize, usize) {
    let (mut at, mut errors) = (0, 0);
    while at < b.len() {
        if ascii_is_ascii(encoding) && b[at].is_ascii() {
            let n = ascii_run(&b[at..]);
            out.push_str(std::str::from_utf8(&b[at..at + n]).unwrap_or_default());
            at += n;
            continue;
        }
        match step(encoding, &b[at..], last, state) {
            Step::Char(c, n) => {
                out.push(c);
                at += n;
            }
            Step::Two(c, d, n) => {
                out.push(c);
                out.push(d);
                at += n;
            }
            Step::Skip(n) => at += n,
            Step::Bad(n) => {
                errors += 1;
                if strict {
                    break;
                }
                out.push(char::REPLACEMENT_CHARACTER);
                at += n;
            }
            Step::Done => at = b.len(),
            Step::More => break,
        }
    }
    (at, errors)
}

impl Encoding {
    /// Reads `bytes` as a page in this encoding: a byte order mark is taken off and wins over it, and each malformed
    /// sequence becomes U+FFFD (the standard's "decode").
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// let page = Encoding::Windows1252.decode(b"\xEF\xBB\xBFcaf\xC3\xA9");
    /// assert_eq!((&*page.text, page.encoding, page.errors), ("café", Encoding::Utf8, 0));
    /// ```
    pub fn decode(self, bytes: &[u8]) -> Decoded<'_> {
        let (encoding, bom) = Encoding::from_bom(bytes).unwrap_or((self, 0));
        let (text, errors) = encoding.decode_without_bom(&bytes[bom..]);
        Decoded { text, encoding, errors }
    }

    /// Reads `bytes` in this encoding whatever they start with (a byte order mark reads as U+FEFF). Gives the text and
    /// how many malformed sequences became U+FFFD.
    pub fn decode_without_bom(self, bytes: &[u8]) -> (Cow<'_, str>, usize) {
        if self == Encoding::Utf8 {
            if let Ok(text) = std::str::from_utf8(bytes) {
                return (Cow::Borrowed(text), 0);
            }
        }
        let mut out = String::with_capacity(bytes.len());
        let (_, errors) = run(self, bytes, true, false, &mut State::default(), &mut out);
        (Cow::Owned(out), errors)
    }

    /// Reads `bytes` in this encoding, or says where the first malformed sequence starts. A byte order mark reads as
    /// U+FEFF.
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// let err = Encoding::EucKr.decode_strict(b"ab\xFF").unwrap_err();
    /// assert_eq!(err.to_string(), "not valid EUC-KR at byte 2");
    /// ```
    pub fn decode_strict(self, bytes: &[u8]) -> Result<Cow<'_, str>, DecodeError> {
        if self == Encoding::Utf8 {
            return match std::str::from_utf8(bytes) {
                Ok(text) => Ok(Cow::Borrowed(text)),
                Err(e) => Err(DecodeError { encoding: self, offset: e.valid_up_to() }),
            };
        }
        let mut out = String::with_capacity(bytes.len());
        match run(self, bytes, true, true, &mut State::default(), &mut out) {
            (_, 0) => Ok(Cow::Owned(out)),
            (offset, _) => Err(DecodeError { encoding: self, offset }),
        }
    }

    /// A decoder that takes its input a piece at a time.
    pub fn decoder(self) -> Decoder {
        Decoder { encoding: self, state: State::default(), held: Vec::new(), errors: 0 }
    }
}

/// Reads an encoding a piece at a time, however the pieces are cut, giving what [`Encoding::decode_without_bom`] gives
/// for the whole.
///
/// ```
/// use brightkiln::web::encoding::Encoding;
///
/// let (mut decoder, mut text) = (Encoding::Big5.decoder(), String::new());
/// for piece in [&b"\xA4"[..], b"\xA4\xA4", b"\xE5"] {
///     decoder.decode(piece, &mut text);
/// }
/// decoder.finish(&mut text);
/// assert_eq!((&*text, decoder.errors()), ("中文", 0));
/// ```
#[derive(Clone, Debug)]
pub struct Decoder {
    encoding: Encoding,
    state: State,
    /// The start of a sequence that the input so far cuts off: at most 3 bytes.
    held: Vec<u8>,
    errors: usize,
}

impl Decoder {
    /// The encoding it reads.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// How many malformed sequences it has met.
    pub fn errors(&self) -> usize {
        self.errors
    }

    fn run(&mut self, bytes: &[u8], last: bool, out: &mut String) -> usize {
        let (n, errors) = run(self.encoding, bytes, last, false, &mut self.state, out);
        self.errors += errors;
        n
    }

    /// Reads the next piece of the input, adding its text to `out`. A sequence the piece cuts off is kept for the next.
    pub fn decode(&mut self, bytes: &[u8], out: &mut String) {
        let mut rest = bytes;
        while !self.held.is_empty() {
            // a byte at a time until what was held is read: it is never more than a sequence's start
            let Some((&b, after)) = rest.split_first() else { return };
            rest = after;
            self.held.push(b);
            let held = std::mem::take(&mut self.held);
            let n = self.run(&held, false, out);
            self.held.extend_from_slice(&held[n..]);
        }
        let n = self.run(rest, false, out);
        self.held.extend_from_slice(&rest[n..]);
    }

    /// Ends the input: a sequence still cut off is one malformed one. The decoder can then read another input from its
    /// start ([`Decoder::errors`] goes on counting).
    pub fn finish(&mut self, out: &mut String) {
        let held = std::mem::take(&mut self.held);
        self.run(&held, true, out);
        self.state = State::default();
    }
}
