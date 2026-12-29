//! Encoders. Each looks a character up in its index turned round, which is made from the decoder's table when it is
//! first needed.

use super::tables::{BIG5, EUC_KR, GB18030, GB18030_RANGES, ISO_2022_JP_KATAKANA, JIS0208};
use super::{ascii_run, index_char, index_u16, Encoding};
use std::borrow::Cow;
use std::fmt;
use std::sync::OnceLock;

/// What [`Encoding::encode`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Encoded<'a> {
    /// The bytes; borrowed when they are the text's own (UTF-8).
    pub bytes: Cow<'a, [u8]>,
    /// The encoding they are in ([`Encoding::output`] of the one asked for).
    pub encoding: Encoding,
    /// How many characters the encoding lacks and were written as `&#1234;`.
    pub errors: usize,
}

/// A character an encoding lacks ([`Encoding::encode_strict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EncodeError {
    /// The encoding that lacks it.
    pub encoding: Encoding,
    /// Where it is in the text, in bytes.
    pub offset: usize,
    /// The character.
    pub character: char,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} has no U+{:04X} (at byte {})", self.encoding, u32::from(self.character), self.offset)
    }
}

impl std::error::Error for EncodeError {}

/// An index turned round: the pointers in the order of their characters, one for each character.
struct Inverse {
    index: (usize, usize),
    pointers: Vec<u16>,
}

impl Inverse {
    /// Of the pointers `keep` allows, a character gets its first, or its last if `last` says so.
    fn new(index: (usize, usize), keep: impl Fn(usize) -> bool, last: impl Fn(char) -> bool) -> Inverse {
        let mut found: Vec<(char, u16)> = (0..index.1)
            .filter(|&p| keep(p))
            .filter_map(|p| Some((index_char(index, p)?, u16::try_from(p).ok()?)))
            .collect();
        found.sort_unstable();
        let mut pointers: Vec<u16> = Vec::with_capacity(found.len());
        let mut before = None;
        for (c, p) in found {
            if before != Some(c) {
                pointers.push(p);
            } else if last(c) {
                if let Some(end) = pointers.last_mut() {
                    *end = p;
                }
            }
            before = Some(c);
        }
        Inverse { index, pointers }
    }

    fn find(&self, c: char) -> Option<usize> {
        let at = self.pointers.binary_search_by_key(&Some(c), |&p| index_char(self.index, usize::from(p))).ok()?;
        Some(usize::from(self.pointers[at]))
    }
}

macro_rules! inverse {
    ($name:ident, $index:expr, $keep:expr, $last:expr) => {
        fn $name() -> &'static Inverse {
            static TABLE: OnceLock<Inverse> = OnceLock::new();
            TABLE.get_or_init(|| Inverse::new($index, $keep, $last))
        }
    };
}

inverse!(jis0208, JIS0208, |_| true, |_| false);
// Shift_JIS writes the characters of NEC's rows with IBM's later pointers
inverse!(shift_jis, JIS0208, |p| !(8272..=8835).contains(&p), |_| false);
inverse!(euc_kr, EUC_KR, |_| true, |_| false);
inverse!(gb18030, GB18030, |_| true, |_| false);
// the Hong Kong characters before the first row of Big5 proper are only read
inverse!(big5, BIG5, |p| p >= (0xA1 - 0x81) * 157, |c| {
    matches!(c, '\u{2550}' | '\u{255E}' | '\u{2561}' | '\u{256A}' | '\u{5341}' | '\u{5345}')
});

/// The two bytes gb18030 keeps for characters of the private use area that its 2005 edition had there.
fn gb18030_2005(c: char) -> Option<[u8; 2]> {
    Some(match u32::from(c) {
        c @ 0xE78D..=0xE793 => [0xA6, 0xD9 + (c - 0xE78D) as u8],
        c @ 0xE794..=0xE795 => [0xA6, 0xEC + (c - 0xE794) as u8],
        0xE796 => [0xA6, 0xF3],
        0xE81E => [0xFE, 0x59],
        0xE826 => [0xFE, 0x61],
        0xE82B => [0xFE, 0x66],
        0xE82C => [0xFE, 0x67],
        0xE832 => [0xFE, 0x6D],
        0xE843 => [0xFE, 0x7E],
        0xE854 => [0xFE, 0x90],
        0xE864 => [0xFE, 0xA0],
        _ => return None,
    })
}

fn gb18030_range(c: char) -> usize {
    match u32::from(c) {
        0xE7C7 => 7457,
        c @ 0x1_0000.. => 189_000 + (c - 0x1_0000) as usize,
        c => {
            let i = GB18030_RANGES.partition_point(|&(_, from)| u32::from(from) <= c);
            let (p, from) = GB18030_RANGES[i.saturating_sub(1)];
            usize::from(p) + (c.wrapping_sub(u32::from(from))) as usize
        }
    }
}

/// A pointer as two bytes: its row from `lead`, and its column from `low`, or from `high` where the column is not
/// below `split`.
fn two(pointer: usize, columns: usize, lead: usize, split: usize, low: usize, high: usize) -> [u8; 2] {
    let (row, column) = (pointer / columns, pointer % columns);
    [(row + lead) as u8, (column + if column < split { low } else { high }) as u8]
}

/// The bytes of `c`, which is not ASCII, in an encoding without state.
fn bytes_of(encoding: Encoding, c: char, out: &mut Vec<u8>) -> Option<()> {
    let halfwidth = matches!(c, '\u{FF61}'..='\u{FF9F}').then(|| (u32::from(c) - 0xFF61 + 0xA1) as u8);
    let minus = if c == '\u{2212}' { '\u{FF0D}' } else { c };
    match encoding {
        Encoding::Utf8 | Encoding::Utf16Be | Encoding::Utf16Le | Encoding::Replacement => {
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        Encoding::Gbk | Encoding::Gb18030 => {
            let gbk = encoding == Encoding::Gbk;
            if c == '\u{E5E5}' {
                return None;
            } else if gbk && c == '\u{20AC}' {
                out.push(0x80);
            } else if let Some(b) = gb18030_2005(c) {
                out.extend_from_slice(&b);
            } else if let Some(p) = gb18030().find(c) {
                out.extend_from_slice(&two(p, 190, 0x81, 0x3F, 0x40, 0x41));
            } else if gbk {
                return None;
            } else {
                let p = gb18030_range(c);
                let [a, b, c, d] = [p / 12600, p / 1260 % 10, p / 10 % 126, p % 10];
                out.extend_from_slice(&[a as u8 + 0x81, b as u8 + b'0', c as u8 + 0x81, d as u8 + b'0']);
            }
        }
        Encoding::Big5 => out.extend_from_slice(&two(big5().find(c)?, 157, 0x81, 0x3F, 0x40, 0x62)),
        Encoding::EucKr => out.extend_from_slice(&two(euc_kr().find(c)?, 190, 0x81, 190, 0x41, 0x41)),
        Encoding::EucJp | Encoding::ShiftJis if c == '\u{A5}' => out.push(0x5C),
        Encoding::EucJp | Encoding::ShiftJis if c == '\u{203E}' => out.push(0x7E),
        Encoding::EucJp => match halfwidth {
            Some(b) => out.extend_from_slice(&[0x8E, b]),
            None => out.extend_from_slice(&two(jis0208().find(minus)?, 94, 0xA1, 94, 0xA1, 0xA1)),
        },
        Encoding::ShiftJis => match halfwidth {
            Some(b) => out.push(b),
            None if c == '\u{80}' => out.push(0x80),
            None => {
                let p = shift_jis().find(minus)?;
                let lead = if p / 188 < 0x1F { 0x81 } else { 0xC1 };
                out.extend_from_slice(&two(p, 188, lead, 0x3F, 0x40, 0x41));
            }
        },
        Encoding::XUserDefined => match c {
            '\u{F780}'..='\u{F7FF}' => out.push((u32::from(c) - 0xF700) as u8),
            _ => return None,
        },
        single => {
            let (at, want) = (single.single()?, u16::try_from(u32::from(c)).ok()?);
            out.push((0..0x80u8).find(|&i| index_u16(at, usize::from(i)) == want)? + 0x80);
        }
    }
    Some(())
}

impl Encoding {
    /// Writes `text` in this encoding ([`Encoding::output`] of it), a character it lacks as `&#1234;` (the standard's
    /// "encode", which forms use). What is written that way can't be told from text that had `&#1234;` in it: write
    /// UTF-8 where there is a choice.
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// let out = Encoding::Windows1252.encode("é ☃");
    /// assert_eq!((&*out.bytes, out.errors), (&b"\xE9 &#9731;"[..], 1));
    /// ```
    pub fn encode(self, text: &str) -> Encoded<'_> {
        let encoding = self.output();
        if encoding == Encoding::Utf8 {
            return Encoded { bytes: Cow::Borrowed(text.as_bytes()), encoding, errors: 0 };
        }
        let (mut out, mut encoder) = (Vec::with_capacity(text.len()), encoding.encoder());
        let errors = encoder.encode_all(text, &mut out);
        encoder.finish(&mut out);
        Encoded { bytes: Cow::Owned(out), encoding, errors }
    }

    /// Writes `text` in this encoding ([`Encoding::output`] of it), or names the first character it lacks.
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// let err = Encoding::Koi8R.encode_strict("да ☃").unwrap_err();
    /// assert_eq!(err.to_string(), "KOI8-R has no U+2603 (at byte 5)");
    /// ```
    pub fn encode_strict(self, text: &str) -> Result<Cow<'_, [u8]>, EncodeError> {
        let encoding = self.output();
        if encoding == Encoding::Utf8 {
            return Ok(Cow::Borrowed(text.as_bytes()));
        }
        let (mut out, mut encoder) = (Vec::with_capacity(text.len()), encoding.encoder());
        if let Some((_, end)) = encoder.encode(text, &mut out) {
            let character = text[..end].chars().next_back().unwrap_or(char::REPLACEMENT_CHARACTER);
            return Err(EncodeError { encoding, offset: end - character.len_utf8(), character });
        }
        encoder.finish(&mut out);
        Ok(Cow::Owned(out))
    }

    /// An encoder that takes its text a piece at a time and leaves what to do about missing characters to you. It
    /// writes [`Encoding::output`] of this encoding.
    pub fn encoder(self) -> Encoder {
        Encoder { encoding: self.output(), set: Set::Ascii }
    }
}

/// The character set ISO-2022-JP's encoder is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Ascii,
    Roman,
    Jis0208,
}

/// Writes an encoding a piece at a time.
///
/// ```
/// use brightkiln::web::encoding::Encoding;
///
/// let (mut encoder, mut out, text) = (Encoding::Iso2022Jp.encoder(), Vec::new(), "日☃");
/// // stops after the snowman, which the encoding lacks: 6 bytes of the text are dealt with
/// assert_eq!(encoder.encode(text, &mut out), Some(('☃', 6)));
/// out.push(b'?');
/// assert_eq!(encoder.encode(&text[6..], &mut out), None);
/// encoder.finish(&mut out);
/// assert_eq!(out, b"\x1B$BF|\x1B(B?");
/// ```
#[derive(Clone, Debug)]
pub struct Encoder {
    encoding: Encoding,
    set: Set,
}

impl Encoder {
    /// The encoding it writes.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Adds `text` to `out` up to the first character the encoding lacks. `None`: all of it was written. Otherwise the
    /// character to report, and how much of `text` is dealt with, that character included; write something in its place
    /// (in ASCII, but not `\` or `~`, which ISO-2022-JP may read as `¥` and `‾` there), then go on from there.
    ///
    /// The character to report is the one at that place, but U+FFFD for the control characters that ISO-2022-JP uses
    /// itself (U+000E, U+000F and U+001B).
    pub fn encode(&mut self, text: &str, out: &mut Vec<u8>) -> Option<(char, usize)> {
        if self.encoding == Encoding::Utf8 {
            out.extend_from_slice(text.as_bytes());
            return None;
        }
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if self.encoding != Encoding::Iso2022Jp {
                let n = ascii_run(&bytes[at..]);
                out.extend_from_slice(&bytes[at..at + n]);
                at += n;
            }
            let Some(c) = text[at..].chars().next() else { break };
            at += c.len_utf8();
            if self.encoding == Encoding::Iso2022Jp {
                if let Some(missing) = self.iso_2022_jp(c, out) {
                    return Some((missing, at));
                }
            } else if bytes_of(self.encoding, c, out).is_none() {
                return Some((c, at));
            }
        }
        None
    }

    /// Adds all of `text`, characters that the encoding lacks as `&#1234;`. Gives how many those are.
    pub(crate) fn encode_all(&mut self, text: &str, out: &mut Vec<u8>) -> usize {
        let (mut at, mut errors) = (0, 0);
        while let Some((c, n)) = self.encode(&text[at..], out) {
            out.extend_from_slice(format!("&#{};", u32::from(c)).as_bytes());
            at += n;
            errors += 1;
        }
        errors
    }

    /// Ends the text: ISO-2022-JP goes back to ASCII, other encodings add nothing. The encoder can then write another.
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        self.switch(Set::Ascii, out);
    }

    fn switch(&mut self, set: Set, out: &mut Vec<u8>) {
        if self.set != set {
            self.set = set;
            out.extend_from_slice(match set {
                Set::Ascii => b"\x1B(B",
                Set::Roman => b"\x1B(J",
                Set::Jis0208 => b"\x1B$B",
            });
        }
    }

    /// Writes one character, or gives the one to report.
    fn iso_2022_jp(&mut self, c: char, out: &mut Vec<u8>) -> Option<char> {
        match c {
            '\u{0E}' | '\u{0F}' | '\u{1B}' => {
                if self.set == Set::Jis0208 {
                    self.switch(Set::Ascii, out);
                }
                return Some(char::REPLACEMENT_CHARACTER);
            }
            '\0'..='\x7F' => {
                if self.set == Set::Jis0208 || matches!(c, '\\' | '~') {
                    self.switch(Set::Ascii, out);
                }
                out.push(c as u8);
                return None;
            }
            '\u{A5}' | '\u{203E}' => {
                self.switch(Set::Roman, out);
                out.push(if c == '\u{A5}' { 0x5C } else { 0x7E });
                return None;
            }
            _ => {}
        }
        let wide = match c {
            '\u{2212}' => '\u{FF0D}',
            '\u{FF61}'..='\u{FF9F}' => index_char(ISO_2022_JP_KATAKANA, (u32::from(c) - 0xFF61) as usize).unwrap_or(c),
            c => c,
        };
        let Some(p) = jis0208().find(wide) else {
            if self.set == Set::Jis0208 {
                self.switch(Set::Ascii, out);
            }
            return Some(c);
        };
        self.switch(Set::Jis0208, out);
        out.extend_from_slice(&two(p, 94, 0x21, 94, 0x21, 0x21));
        None
    }
}
