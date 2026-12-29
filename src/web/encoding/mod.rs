//! Character encodings, exactly as the WHATWG Encoding Standard has them: every encoding a web page may be in, found
//! by its label, decoded to text and encoded from it.
//!
//! ```
//! use brightkiln::web::encoding::Encoding;
//!
//! let sjis = Encoding::from_label("Shift_JIS").unwrap();
//! assert_eq!(sjis.decode(b"\x93\xfa\x96\x7b").text, "日本");
//! assert_eq!(&*sjis.encode("日本").bytes, b"\x93\xfa\x96\x7b");
//! ```
//!
//! Three ways to treat what does not fit, as the standard has them:
//!
//! - [`Encoding::decode`] never fails: each malformed sequence becomes U+FFFD. A byte order mark wins over the encoding
//!   asked for, as it does in browsers. [`Encoding::decode_without_bom`] leaves such a mark alone.
//! - [`Encoding::encode`] never fails either: a character the encoding lacks is written as `&#1234;`, as forms do.
//! - [`Encoding::decode_strict`] and [`Encoding::encode_strict`] stop at the first problem and say where it is.
//!
//! [`Decoder`] and [`Encoder`] do the same a piece at a time, for input of any size.
//!
//! Many labels name a wider encoding than their own: `latin1` and `ascii` are windows-1252, `gb2312` is GBK. That is
//! the standard's doing, and what pages with those labels need.
//!
//! The tables are made from the standard's data files (`scripts/gen_encoding.py`), used under the BSD 3-Clause License
//! (`src/web/encoding/LICENSE-WHATWG.txt`).

mod decode;
mod encode;
mod sniff;
mod tables;

pub use decode::{DecodeError, Decoded, Decoder};
pub use encode::{EncodeError, Encoded, Encoder};
pub(crate) use sniff::from_content;

use crate::data::DataError;
use std::fmt;
use tables::{ENCODINGS, INDEXES, LABELS, SINGLE};

/// A character encoding of the WHATWG Encoding Standard. Its number (`u32::from`, and `Encoding::try_from` back) is C's
/// `BK_ENCODING_*`; 0 is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Encoding {
    /// UTF-8, the one to write.
    #[default]
    Utf8 = 1,
    /// IBM866: Cyrillic, from DOS.
    Ibm866,
    /// ISO-8859-2: Central European.
    Iso8859_2,
    /// ISO-8859-3: South European.
    Iso8859_3,
    /// ISO-8859-4: North European.
    Iso8859_4,
    /// ISO-8859-5: Cyrillic.
    Iso8859_5,
    /// ISO-8859-6: Arabic.
    Iso8859_6,
    /// ISO-8859-7: Greek.
    Iso8859_7,
    /// ISO-8859-8: Hebrew, in the order it is seen.
    Iso8859_8,
    /// ISO-8859-8-I: Hebrew, in the order it is read (the same bytes as [`Encoding::Iso8859_8`]).
    Iso8859_8I,
    /// ISO-8859-10: Nordic.
    Iso8859_10,
    /// ISO-8859-13: Baltic.
    Iso8859_13,
    /// ISO-8859-14: Celtic.
    Iso8859_14,
    /// ISO-8859-15: Western European with the euro sign.
    Iso8859_15,
    /// ISO-8859-16: South-Eastern European.
    Iso8859_16,
    /// KOI8-R: Russian.
    Koi8R,
    /// KOI8-U: Ukrainian.
    Koi8U,
    /// macintosh: Mac OS Roman.
    Macintosh,
    /// windows-874: Thai.
    Windows874,
    /// windows-1250: Central European.
    Windows1250,
    /// windows-1251: Cyrillic.
    Windows1251,
    /// windows-1252: Western European; what `latin1`, `iso-8859-1` and `ascii` mean on the web.
    Windows1252,
    /// windows-1253: Greek.
    Windows1253,
    /// windows-1254: Turkish.
    Windows1254,
    /// windows-1255: Hebrew.
    Windows1255,
    /// windows-1256: Arabic.
    Windows1256,
    /// windows-1257: Baltic.
    Windows1257,
    /// windows-1258: Vietnamese.
    Windows1258,
    /// x-mac-cyrillic: Mac OS Cyrillic.
    XMacCyrillic,
    /// GBK: simplified Chinese. Read as [`Encoding::Gb18030`] is; written without its four-byte sequences.
    Gbk,
    /// gb18030: Chinese, every Unicode character.
    Gb18030,
    /// Big5: traditional Chinese, with the Hong Kong characters when read.
    Big5,
    /// EUC-JP: Japanese.
    EucJp,
    /// ISO-2022-JP: Japanese in seven bits, switching between character sets with escape sequences.
    Iso2022Jp,
    /// Shift_JIS: Japanese.
    ShiftJis,
    /// EUC-KR: Korean, with all Hangul syllables (Windows code page 949).
    EucKr,
    /// replacement: what the labels of a few unsafe encodings name. Any input reads as one U+FFFD.
    Replacement,
    /// UTF-16, the high byte first.
    Utf16Be,
    /// UTF-16, the low byte first; what `utf-16` means on the web.
    Utf16Le,
    /// x-user-defined: bytes from 0x80 as U+F780 to U+F7FF, to carry binary data as text.
    XUserDefined,
}

/// An encoding, its name, its labels, and which single-byte index it has.
type Entry = (Encoding, &'static str, &'static [&'static str], Option<u8>);

impl Encoding {
    /// Every encoding, in the standard's order.
    pub fn all() -> impl ExactSizeIterator<Item = Encoding> {
        ENCODINGS.iter().map(|e| e.0)
    }

    /// The encoding a label names (`utf8`, `latin1`, `shift-jis`...), in any case and with ASCII whitespace around it
    /// ignored; `None` if the standard does not know the label.
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// assert_eq!(Encoding::from_label(" Latin1\n"), Some(Encoding::Windows1252));
    /// assert_eq!(Encoding::from_label("utf-7"), None);
    /// ```
    pub fn from_label(label: &str) -> Option<Encoding> {
        let label = label.trim_matches(['\t', '\n', '\x0C', '\r', ' ']);
        let lower = |b: &u8| b.to_ascii_lowercase();
        LABELS.binary_search_by(|(l, _)| l.bytes().cmp(label.as_bytes().iter().map(lower))).ok().map(|i| LABELS[i].1)
    }

    /// The encoding a byte order mark at the start of `bytes` names (UTF-8, UTF-16BE or UTF-16LE), with the mark's
    /// length.
    pub fn from_bom(bytes: &[u8]) -> Option<(Encoding, usize)> {
        match bytes {
            [0xEF, 0xBB, 0xBF, ..] => Some((Encoding::Utf8, 3)),
            [0xFE, 0xFF, ..] => Some((Encoding::Utf16Be, 2)),
            [0xFF, 0xFE, ..] => Some((Encoding::Utf16Le, 2)),
            _ => None,
        }
    }

    /// The standard's name for it, as `Shift_JIS`.
    pub fn name(self) -> &'static str {
        self.entry().1
    }

    /// Every label that names it, in lower case.
    pub fn labels(self) -> &'static [&'static str] {
        self.entry().2
    }

    /// The encoding to write where this one was read: itself, but UTF-8 for UTF-16 and [`Encoding::Replacement`],
    /// which are never written. Everything here that encodes goes through it.
    pub fn output(self) -> Encoding {
        match self {
            Encoding::Replacement | Encoding::Utf16Be | Encoding::Utf16Le => Encoding::Utf8,
            e => e,
        }
    }

    fn entry(self) -> &'static Entry {
        &ENCODINGS[self as usize - 1]
    }

    /// Where its single-byte index starts in `INDEXES`, if it has one.
    fn single(self) -> Option<usize> {
        self.entry().3.map(|n| SINGLE + usize::from(n) * 256)
    }
}

impl From<Encoding> for u32 {
    fn from(e: Encoding) -> u32 {
        e as u32
    }
}

impl TryFrom<u32> for Encoding {
    type Error = DataError;

    fn try_from(n: u32) -> Result<Encoding, DataError> {
        let entry = (n as usize).checked_sub(1).and_then(|i| ENCODINGS.get(i));
        entry.map(|e| e.0).ok_or_else(|| DataError::plain(format!("no encoding has the number {n}")))
    }
}

/// The name ([`Encoding::name`]).
impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

/// Entry `i` of the u16s that start at byte `at` of `INDEXES` (0: none; past the end too).
fn index_u16(at: usize, i: usize) -> u16 {
    match INDEXES.get(at + i * 2..at + i * 2 + 2) {
        Some(&[a, b]) => u16::from_le_bytes([a, b]),
        _ => 0,
    }
}

/// The character of a pointer in one of the multi-byte indexes.
fn index_char(index: (usize, usize), pointer: usize) -> Option<char> {
    if pointer >= index.1 {
        return None;
    }
    let low = u32::from(index_u16(index.0, pointer));
    let plane = if index == tables::BIG5 && INDEXES[tables::BIG5_PLANE_2 + pointer / 8] >> (pointer % 8) & 1 != 0 {
        0x2_0000
    } else {
        0
    };
    if low == 0 {
        return None;
    }
    char::from_u32(plane + low)
}

/// The length of the run of ASCII at the start of `bytes`.
fn ascii_run(bytes: &[u8]) -> usize {
    let mut n = 0;
    while bytes.get(n..n + 32).is_some_and(<[u8]>::is_ascii) {
        n += 32;
    }
    n + bytes[n..].iter().take_while(|b| b.is_ascii()).count()
}
