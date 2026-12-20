//! The C API for Unicode text (0.35, UCD 17.0): grapheme clusters, words and line breaks as byte offsets
//! into UTF-8 text, cell widths, normalization, case folding and finding text (0.36), and a code point's script, general category, East Asian
//! width and combining class. Text that is
//! not UTF-8 and offsets inside a UTF-8 sequence or past the end give `BK_ERR_INVALID`.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, list, out};
use crate::ffi_text::{offset_ok, trun};
use crate::ffi_tiles::text;
use crate::ffi_ui::text_out;
use crate::unicode::{self, AmbiguousWidth, BreakKind, FindOptions};
use crate::BK_OK;
use std::os::raw::c_char;

/// A word segment (UAX #29): bytes `start` to `end`, and whether it is word-like (holds a letter or a number, or a
/// connector such as `_`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUnicodeSegment {
    /// The first byte.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
    /// 1 for a word (letters, numbers, connectors), 0 for spaces, punctuation, symbols, emoji.
    pub word_like: u32,
    /// 0 (room for later fields).
    pub reserved: u32,
}

/// A line break opportunity (UAX #14): a line may end before byte `offset`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUnicodeBreak {
    /// The byte offset (the text's length for its end).
    pub offset: usize,
    /// 1 when the break must be taken (after a line or paragraph separator, and at the end of the text), else 0.
    pub mandatory: u32,
    /// 0 (room for later fields).
    pub reserved: u32,
}

fn chr(cp: u32) -> Result<char, i32> {
    char::from_u32(cp).ok_or_else(|| invalid(format!("U+{cp:04X} is not a Unicode scalar value")))
}

fn ambiguous(wide: u32) -> AmbiguousWidth {
    if wide != 0 {
        AmbiguousWidth::Wide
    } else {
        AmbiguousWidth::Narrow
    }
}

/// The version of the Unicode data (17.0.0) to the three pointers (any may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_version(major: *mut u32, minor: *mut u32, patch: *mut u32) -> i32 {
    let (a, b, c) = unicode::version();
    crate::ffi_collide::put(major, u32::from(a));
    crate::ffi_collide::put(minor, u32::from(b));
    crate::ffi_collide::put(patch, u32::from(c));
    BK_OK
}

/// The grapheme cluster boundaries of UTF-8 text (`len` bytes), from 0 to `len` (just 0 for empty text): up to
/// `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_graphemes(
    s: *const c_char,
    len: usize,
    arr: *mut usize,
    cap: usize,
    count: *mut usize,
) -> i32 {
    trun(|| {
        let t = text(s, len, "text")?;
        let mut v: Vec<usize> = unicode::grapheme_indices(t).map(|(i, _)| i).collect();
        v.push(t.len());
        if t.is_empty() {
            v.truncate(1);
        }
        list(&v, arr, cap, count)
    })
}

/// The word segments of UTF-8 text (UAX #29), in order, covering it: up to `cap` to `arr`, their number to
/// `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_words(
    s: *const c_char,
    len: usize,
    arr: *mut BkUnicodeSegment,
    cap: usize,
    count: *mut usize,
) -> i32 {
    trun(|| {
        let t = text(s, len, "text")?;
        let v: Vec<BkUnicodeSegment> = unicode::word_segment_indices(t)
            .map(|(i, w)| BkUnicodeSegment {
                start: i,
                end: i + w.len(),
                word_like: u32::from(unicode::is_word_like(w)),
                reserved: 0,
            })
            .collect();
        list(&v, arr, cap, count)
    })
}

/// The line break opportunities of UTF-8 text (UAX #14), in order (the last at its end, mandatory; none for empty
/// text): up to `cap` to `arr`, their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_line_breaks(
    s: *const c_char,
    len: usize,
    arr: *mut BkUnicodeBreak,
    cap: usize,
    count: *mut usize,
) -> i32 {
    trun(|| {
        let t = text(s, len, "text")?;
        let v: Vec<BkUnicodeBreak> = unicode::line_breaks(t)
            .map(|b| BkUnicodeBreak {
                offset: b.offset,
                mandatory: u32::from(b.kind == BreakKind::Mandatory),
                reserved: 0,
            })
            .collect();
        list(&v, arr, cap, count)
    })
}

/// Runs a boundary search from byte offset `at` of UTF-8 text.
fn boundary(s: *const c_char, len: usize, at: usize, to: *mut usize, f: fn(&str, usize) -> usize) -> i32 {
    trun(|| {
        let o = out(to, "the boundary")?;
        let t = text(s, len, "text")?;
        *o = f(t, offset_ok(t, at, "offset")?);
        Ok(BK_OK)
    })
}

/// The first grapheme cluster boundary after byte offset `at` (the text's length at or past the last), to `*to`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_next_grapheme(s: *const c_char, len: usize, at: usize, to: *mut usize) -> i32 {
    boundary(s, len, at, to, unicode::next_grapheme_boundary)
}

/// The last grapheme cluster boundary before byte offset `at` (0 at 0), to `*to`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_prev_grapheme(s: *const c_char, len: usize, at: usize, to: *mut usize) -> i32 {
    boundary(s, len, at, to, unicode::prev_grapheme_boundary)
}

/// The first word boundary after byte offset `at` (the text's length at or past the last), to `*to`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_next_word(s: *const c_char, len: usize, at: usize, to: *mut usize) -> i32 {
    boundary(s, len, at, to, unicode::next_word_boundary)
}

/// The last word boundary before byte offset `at` (0 at 0), to `*to`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_prev_word(s: *const c_char, len: usize, at: usize, to: *mut usize) -> i32 {
    boundary(s, len, at, to, unicode::prev_word_boundary)
}

/// The cells UTF-8 text takes in a terminal, each grapheme cluster 0, 1 or 2 (as terminals with mode 2027 count;
/// the C API guide has the rules), to `*width`. Ambiguous characters are wide when `ambiguous_wide` is not 0.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_width(s: *const c_char, len: usize, ambiguous_wide: u32, width: *mut usize) -> i32 {
    trun(|| {
        let o = out(width, "the width")?;
        *o = unicode::str_width(text(s, len, "text")?, ambiguous(ambiguous_wide));
        Ok(BK_OK)
    })
}

/// The cells one code point takes as `wcwidth` counts (0, 1 or 2; controls 0), to `*width`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_char_width(cp: u32, ambiguous_wide: u32, width: *mut u32) -> i32 {
    trun(|| {
        let o = out(width, "the width")?;
        *o = u32::from(unicode::char_width(chr(cp)?, ambiguous(ambiguous_wide)));
        Ok(BK_OK)
    })
}

fn normal_form(
    s: *const c_char,
    n: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
    f: impl for<'a> FnOnce(&'a str) -> std::borrow::Cow<'a, str>,
) -> i32 {
    trun(|| {
        out(len, "the length")?;
        text_out(&f(text(s, n, "text")?), buf, cap, len);
        Ok(BK_OK)
    })
}

/// UTF-8 text (`n` bytes) in Normalization Form C (UAX #15: letters and their marks as one character where Unicode
/// has it, the rest in one order): at most `cap` bytes to `buf`, the whole length to `*len` (call with `cap` 0
/// first for the size; it is at most 3 times `n`).
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_nfc(s: *const c_char, n: usize, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    normal_form(s, n, buf, cap, len, unicode::nfc)
}

/// UTF-8 text in Normalization Form D (every letter taken apart from its marks, the marks in one order), as
/// `bk_unicode_nfc` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_nfd(s: *const c_char, n: usize, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    normal_form(s, n, buf, cap, len, unicode::nfd)
}

/// UTF-8 text with its case folded away (Unicode's full case folding: `ß` and `SS` both give `ss`), for comparing
/// text, as `bk_unicode_nfc` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_fold_case(
    s: *const c_char,
    n: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    normal_form(s, n, buf, cap, len, unicode::fold_case)
}

/// Upper and lower case differ: `bk_unicode_find`'s and `bk_ui_set_find`'s `flags`.
pub const BK_FIND_MATCH_CASE: u32 = 1;
/// Only whole words (both ends of a match at word boundaries).
pub const BK_FIND_WHOLE_WORD: u32 = 2;

/// A match: bytes `start` to `end` of the text searched.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkFindMatch {
    /// The first byte.
    pub start: usize,
    /// The byte after the last.
    pub end: usize,
}

pub(crate) fn find_options(flags: u32) -> Result<FindOptions, i32> {
    if flags & !(BK_FIND_MATCH_CASE | BK_FIND_WHOLE_WORD) != 0 {
        return Err(invalid(format!("unknown find flags {flags:#x}")));
    }
    Ok(FindOptions { match_case: flags & BK_FIND_MATCH_CASE != 0, whole_word: flags & BK_FIND_WHOLE_WORD != 0 })
}

pub(crate) fn find_flags(o: FindOptions) -> u32 {
    let case = if o.match_case { BK_FIND_MATCH_CASE } else { 0 };
    case | if o.whole_word { BK_FIND_WHOLE_WORD } else { 0 }
}

/// Where UTF-8 text `query` (`query_len` bytes) is in UTF-8 text `s` (`len` bytes), left to right, none
/// overlapping: up to `cap` to `arr`, their number to `*count` (0 for an empty query). Case and how accents were
/// typed (one character, or a letter and U+0301) do not matter unless `flags` (`BK_FIND_*`) say so for case; both
/// ends of a match are grapheme cluster boundaries.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_find(
    s: *const c_char,
    len: usize,
    query: *const c_char,
    query_len: usize,
    flags: u32,
    arr: *mut BkFindMatch,
    cap: usize,
    count: *mut usize,
) -> i32 {
    trun(|| {
        let (t, q) = (text(s, len, "text")?, text(query, query_len, "query")?);
        let v: Vec<BkFindMatch> =
            unicode::find(t, q, find_options(flags)?).map(|r| BkFindMatch { start: r.start, end: r.end }).collect();
        list(&v, arr, cap, count)
    })
}

/// 1 to `*normal` when UTF-8 text is in Normalization Form C already, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_is_nfc(s: *const c_char, len: usize, normal: *mut u32) -> i32 {
    trun(|| {
        let o = out(normal, "the answer")?;
        *o = u32::from(unicode::is_nfc(text(s, len, "text")?));
        Ok(BK_OK)
    })
}

/// 1 to `*normal` when UTF-8 text is in Normalization Form D already, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_is_nfd(s: *const c_char, len: usize, normal: *mut u32) -> i32 {
    trun(|| {
        let o = out(normal, "the answer")?;
        *o = u32::from(unicode::is_nfd(text(s, len, "text")?));
        Ok(BK_OK)
    })
}

/// A code point's Canonical_Combining_Class (0 for letters, 1 to 240 for marks), to `*ccc`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_combining_class(cp: u32, ccc: *mut u32) -> i32 {
    trun(|| {
        let o = out(ccc, "the combining class")?;
        *o = u32::from(unicode::combining_class(chr(cp)?));
        Ok(BK_OK)
    })
}

/// Writes a code point's property abbreviation as `bk_ui_text` gives text.
fn abbr(cp: u32, buf: *mut u8, cap: usize, len: *mut usize, f: fn(char) -> &'static str) -> i32 {
    trun(|| {
        out(len, "the length")?;
        text_out(f(chr(cp)?), buf, cap, len);
        Ok(BK_OK)
    })
}

/// A code point's script as its ISO 15924 code (`Latn`, `Grek`, `Zyyy` for Common, `Zinh` for Inherited, `Zzzz`
/// for Unknown): at most `cap` bytes to `buf`, its length (4) to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_script(cp: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    abbr(cp, buf, cap, len, |c| unicode::script(c).code())
}

/// A code point's General_Category as its two-letter abbreviation (`Lu`, `Nd`, `Zs`, `Cn` for unassigned), as
/// `bk_unicode_script` gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_general_category(cp: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    abbr(cp, buf, cap, len, |c| unicode::general_category(c).abbr())
}

/// A code point's East_Asian_Width as its abbreviation (`N`, `A`, `H`, `F`, `Na` or `W`), as `bk_unicode_script`
/// gives text.
#[no_mangle]
pub unsafe extern "C" fn bk_unicode_east_asian_width(cp: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    abbr(cp, buf, cap, len, |c| unicode::east_asian_width(c).abbr())
}
