//! The C API for web documents: encodings (`bk_encoding_*`) and HTML pages (`bk_html_*`). Pages are `BkDataDoc` documents, so
//! all of `bk_data_*` works on them.
#![allow(clippy::missing_safety_doc)]

use crate::data::{DataError, Document, HtmlError, HtmlOptions, HtmlQuirks, ReadOptions, Value, WriteOptions};
use crate::ffi_collide::{fail, invalid, lock, out, put, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{control_runner, BkControl};
use crate::ffi_tiles::text;
use crate::web::encoding::{Decoder, Encoder, Encoding};
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::Mutex;

/// No encoding: in options, that nothing says which.
pub const BK_ENCODING_NONE: u32 = 0;
/// UTF-8, the one to write.
pub const BK_ENCODING_UTF8: u32 = 1;
/// IBM866.
pub const BK_ENCODING_IBM866: u32 = 2;
/// ISO-8859-2.
pub const BK_ENCODING_ISO_8859_2: u32 = 3;
/// ISO-8859-3.
pub const BK_ENCODING_ISO_8859_3: u32 = 4;
/// ISO-8859-4.
pub const BK_ENCODING_ISO_8859_4: u32 = 5;
/// ISO-8859-5.
pub const BK_ENCODING_ISO_8859_5: u32 = 6;
/// ISO-8859-6.
pub const BK_ENCODING_ISO_8859_6: u32 = 7;
/// ISO-8859-7.
pub const BK_ENCODING_ISO_8859_7: u32 = 8;
/// ISO-8859-8.
pub const BK_ENCODING_ISO_8859_8: u32 = 9;
/// ISO-8859-8-I.
pub const BK_ENCODING_ISO_8859_8_I: u32 = 10;
/// ISO-8859-10.
pub const BK_ENCODING_ISO_8859_10: u32 = 11;
/// ISO-8859-13.
pub const BK_ENCODING_ISO_8859_13: u32 = 12;
/// ISO-8859-14.
pub const BK_ENCODING_ISO_8859_14: u32 = 13;
/// ISO-8859-15.
pub const BK_ENCODING_ISO_8859_15: u32 = 14;
/// ISO-8859-16.
pub const BK_ENCODING_ISO_8859_16: u32 = 15;
/// KOI8-R.
pub const BK_ENCODING_KOI8_R: u32 = 16;
/// KOI8-U.
pub const BK_ENCODING_KOI8_U: u32 = 17;
/// macintosh.
pub const BK_ENCODING_MACINTOSH: u32 = 18;
/// windows-874.
pub const BK_ENCODING_WINDOWS_874: u32 = 19;
/// windows-1250.
pub const BK_ENCODING_WINDOWS_1250: u32 = 20;
/// windows-1251.
pub const BK_ENCODING_WINDOWS_1251: u32 = 21;
/// windows-1252: what `latin1`, `iso-8859-1` and `ascii` mean on the web.
pub const BK_ENCODING_WINDOWS_1252: u32 = 22;
/// windows-1253.
pub const BK_ENCODING_WINDOWS_1253: u32 = 23;
/// windows-1254.
pub const BK_ENCODING_WINDOWS_1254: u32 = 24;
/// windows-1255.
pub const BK_ENCODING_WINDOWS_1255: u32 = 25;
/// windows-1256.
pub const BK_ENCODING_WINDOWS_1256: u32 = 26;
/// windows-1257.
pub const BK_ENCODING_WINDOWS_1257: u32 = 27;
/// windows-1258.
pub const BK_ENCODING_WINDOWS_1258: u32 = 28;
/// x-mac-cyrillic.
pub const BK_ENCODING_X_MAC_CYRILLIC: u32 = 29;
/// GBK.
pub const BK_ENCODING_GBK: u32 = 30;
/// gb18030.
pub const BK_ENCODING_GB18030: u32 = 31;
/// Big5.
pub const BK_ENCODING_BIG5: u32 = 32;
/// EUC-JP.
pub const BK_ENCODING_EUC_JP: u32 = 33;
/// ISO-2022-JP.
pub const BK_ENCODING_ISO_2022_JP: u32 = 34;
/// Shift_JIS.
pub const BK_ENCODING_SHIFT_JIS: u32 = 35;
/// EUC-KR.
pub const BK_ENCODING_EUC_KR: u32 = 36;
/// replacement.
pub const BK_ENCODING_REPLACEMENT: u32 = 37;
/// UTF-16BE.
pub const BK_ENCODING_UTF16BE: u32 = 38;
/// UTF-16LE.
pub const BK_ENCODING_UTF16LE: u32 = 39;
/// x-user-defined.
pub const BK_ENCODING_X_USER_DEFINED: u32 = 40;

/// `bk_encoding_stream_new`: bytes in the encoding go in, UTF-8 text comes out.
pub const BK_ENCODING_DECODE: u32 = 0;
/// `bk_encoding_stream_new`: UTF-8 text goes in, bytes in the encoding come out.
pub const BK_ENCODING_ENCODE: u32 = 1;

/// `bk_html_quirks`: the page is shown as the standards say.
pub const BK_HTML_QUIRKS_NO: u32 = 0;
/// `bk_html_quirks`: "limited-quirks mode", where only the height of lines in tables differs.
pub const BK_HTML_QUIRKS_LIMITED: u32 = 1;
/// `bk_html_quirks`: "quirks mode", for a page without a DOCTYPE or with a very old or broken one.
pub const BK_HTML_QUIRKS_FULL: u32 = 2;

/// Reads or writes an encoding a piece at a time. Free with `bk_encoding_stream_free`.
#[allow(dead_code)]
pub struct BkEncodingStream {
    _private: [u8; 0],
}

/// What `bk_encoding_decode` and `bk_encoding_encode` found.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkEncodingResult {
    /// The encoding that was read (a byte order mark wins over the one asked for) or written (`bk_encoding_output`): a
    /// `BK_ENCODING_*`.
    pub encoding: u32,
    /// 0 (room for later fields).
    pub reserved: u32,
    /// Decoding: how many byte sequences are not valid, each read as U+FFFD. Encoding: how many characters the encoding
    /// lacks, each written as `&#1234;`.
    pub errors: u64,
}

/// How HTML is read, beside `BkDataOptions` (whose limits hold for it too). Fill it with `bk_html_options_default` first,
/// `struct_size` included. `struct_size` lets later versions add fields at the end: the library reads the fields that fit
/// in it, and gives the newer ones their defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkHtmlOptions {
    /// `sizeof(BkHtmlOptions)` as the caller's header has it (`bk_html_options_default` sets it).
    pub struct_size: usize,
    /// The encoding (a `BK_ENCODING_*`), where something outside the page says it, such as an HTTP `Content-Type`; only a byte
    /// order mark wins over it. `BK_ENCODING_NONE`, the default: the page is asked.
    pub encoding: u32,
    /// The encoding of a page that nothing says one for (`BK_ENCODING_UTF8` by default; browsers mostly take
    /// `BK_ENCODING_WINDOWS_1252`).
    pub fallback: u32,
    /// How many of the page's errors to report (0 by default).
    pub max_errors: u32,
    /// 1: read and write as a browser that runs scripts does, for which what is in a `<noscript>` is text (0 by default).
    pub scripting: u32,
}

// ------------------------------------------------------------------ plumbing

static STREAMS: Mutex<Option<Table<Stream>>> = Mutex::new(None);

/// An encoding's number, 0 being none.
pub(crate) fn encoding_or_none(n: u32, what: &str) -> Result<Option<Encoding>, i32> {
    if n == BK_ENCODING_NONE {
        return Ok(None);
    }
    Encoding::try_from(n).map(Some).map_err(|e| invalid(format!("{what}: {}", e.message)))
}

pub(crate) fn encoding_arg(n: u32) -> Result<Encoding, i32> {
    encoding_or_none(n, "encoding")?.ok_or_else(|| invalid("an encoding is needed (a BK_ENCODING_* but not _NONE)"))
}

/// Checks the size at the start of a caller's options, which the library knows as `have` bytes long.
pub(crate) fn sized<'a, T>(p: *const T, name: &str) -> Result<Option<&'a T>, i32> {
    if p.is_null() {
        return Ok(None);
    }
    let have = std::mem::size_of::<T>();
    // SAFETY: the caller promises options, whose first field is their size.
    let size = unsafe { *(p as *const usize) };
    if size != have {
        // (With the first field added after 0.37, sizes from 0.37's on are good, and the rest gets its defaults.)
        return Err(invalid(format!(
            "{name}.struct_size is {size} (this library reads {have}): fill the options with their _default call first"
        )));
    }
    // SAFETY: and all of them are there, as many bytes as they say.
    Ok(unsafe { p.as_ref() })
}

pub(crate) fn switch(v: u32, what: &str) -> Result<bool, i32> {
    match v {
        0 | 1 => Ok(v == 1),
        _ => Err(invalid(format!("{what} must be 0 or 1, not {v}"))),
    }
}

/// The options at the two places (null: the defaults), checked.
pub(crate) fn html_options(
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
) -> Result<(ReadOptions, WriteOptions), i32> {
    let (mut r, mut w) = options(data)?;
    if let Some(o) = sized(html, "BkHtmlOptions")? {
        let scripting = switch(o.scripting, "scripting")?;
        r.html = HtmlOptions {
            encoding: encoding_or_none(o.encoding, "encoding")?,
            fallback: encoding_or_none(o.fallback, "fallback")?.unwrap_or_default(),
            scripting,
            max_errors: o.max_errors as usize,
        };
        w.html_scripting = scripting;
    }
    Ok((r, w))
}

/// The errors' names and places as data.
fn errors_value(errors: &[HtmlError]) -> Value {
    let one = |e: &HtmlError| {
        Value::Object(vec![
            ("code".into(), Value::String(e.code.into())),
            ("line".into(), Value::Int(e.pos.line.into())),
            ("column".into(), Value::Int(e.pos.column.into())),
            ("offset".into(), Value::Int(e.pos.offset as i64)),
        ])
    };
    Value::Array(errors.iter().map(one).collect())
}

/// What a reading found beside the tree, as a document.
fn report(encoding: Option<Encoding>, decode_errors: usize, errors: &[HtmlError]) -> Result<Document, i32> {
    let mut d = Document::new();
    let root = d.root();
    let encoding = encoding.map_or(Value::Null, |e| Value::String(e.name().into()));
    let entries = vec![
        ("encoding".into(), encoding),
        ("decode_errors".into(), Value::Int(decode_errors as i64)),
        ("errors".into(), errors_value(errors)),
    ];
    d.set(root, Value::Object(entries)).map_err(bad)?;
    Ok(d)
}

// ------------------------------------------------------------------ encodings

/// The encoding that a label names (`utf8`, `latin1`, `shift-jis`...), in any case and with spaces around it: 1 with it in
/// `*encoding`, or 0 when the Encoding Standard does not know the label.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_from_label(label: *const c_char, len: usize, encoding: *mut u32) -> i32 {
    drun(|| {
        let o = out(encoding, "the encoding")?;
        let e = Encoding::from_label(text(label, len, "label")?);
        *o = e.map_or(BK_ENCODING_NONE, u32::from);
        Ok(yes(e.is_some()))
    })
}

/// The encoding that a byte order mark at the start of the input names: 1 with it in `*encoding` and the mark's length in
/// `*mark_len`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_from_bom(
    bytes: *const u8,
    len: usize,
    encoding: *mut u32,
    mark_len: *mut usize,
) -> i32 {
    drun(|| {
        let o = out(encoding, "the encoding")?;
        let found = Encoding::from_bom(raw(bytes as *const c_char, len, "input")?);
        *o = found.map_or(BK_ENCODING_NONE, |f| f.0.into());
        put(mark_len, found.map_or(0, |f| f.1));
        Ok(yes(found.is_some()))
    })
}

/// The encoding that the start of an HTML page declares in a `<meta>`, as browsers find it (they look at 1024 bytes): 1 with
/// it in `*encoding`, or 0. Reading a page does this by itself.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_from_html(bytes: *const u8, len: usize, encoding: *mut u32) -> i32 {
    drun(|| {
        let o = out(encoding, "the encoding")?;
        let e = Encoding::from_html(raw(bytes as *const c_char, len, "input")?);
        *o = e.map_or(BK_ENCODING_NONE, u32::from);
        Ok(yes(e.is_some()))
    })
}

/// Writes an encoding's name in the standard, such as `Shift_JIS` (up to `cap` bytes, full length to `*name_len`). The
/// encodings are numbered from 1 with none left out.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_name(encoding: u32, buf: *mut u8, cap: usize, name_len: *mut usize) -> i32 {
    drun(|| {
        out(name_len, "the length")?;
        bytes_out(encoding_arg(encoding)?.name().as_bytes(), buf, cap, name_len);
        Ok(BK_OK)
    })
}

/// Writes every label that names an encoding, in lower case and with a line end after each.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_labels(encoding: u32, buf: *mut u8, cap: usize, labels_len: *mut usize) -> i32 {
    drun(|| {
        out(labels_len, "the length")?;
        let all: String = encoding_arg(encoding)?.labels().iter().flat_map(|l| [l, "\n"]).collect();
        bytes_out(all.as_bytes(), buf, cap, labels_len);
        Ok(BK_OK)
    })
}

/// The encoding to write where `encoding` was read: itself, but UTF-8 for UTF-16 and `BK_ENCODING_REPLACEMENT`, which are
/// never written. Everything here that encodes goes through it.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_output(encoding: u32, output: *mut u32) -> i32 {
    drun(|| {
        *out(output, "the encoding")? = encoding_arg(encoding)?.output().into();
        Ok(BK_OK)
    })
}

/// Reads bytes in `encoding` as browsers do: the text as UTF-8 (up to `cap` bytes to `buf`, full length to `*text_len`), what is
/// not valid as U+FFFD. A byte order mark wins over `encoding` and is left out. `result` may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_decode(
    encoding: u32,
    bytes: *const u8,
    len: usize,
    buf: *mut u8,
    cap: usize,
    text_len: *mut usize,
    result: *mut BkEncodingResult,
) -> i32 {
    drun(|| {
        out(text_len, "the length")?;
        let d = encoding_arg(encoding)?.decode(raw(bytes as *const c_char, len, "input")?);
        bytes_out(d.text.as_bytes(), buf, cap, text_len);
        put(result, BkEncodingResult { encoding: d.encoding.into(), reserved: 0, errors: d.errors as u64 });
        Ok(BK_OK)
    })
}

/// Reads bytes that must all be valid in `encoding`; the first that are not give `BK_ERR_DECODE`, with their offset in
/// `bk_data_error_position`. A byte order mark is no exception: it is text.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_decode_strict(
    encoding: u32,
    bytes: *const u8,
    len: usize,
    buf: *mut u8,
    cap: usize,
    text_len: *mut usize,
) -> i32 {
    drun(|| {
        out(text_len, "the length")?;
        let b = raw(bytes as *const c_char, len, "input")?;
        let t = encoding_arg(encoding)?.decode_strict(b).map_err(|e| {
            decode(DataError { offset: e.offset as u64, ..DataError::plain(format!("not valid {}", e.encoding)) })
        })?;
        bytes_out(t.as_bytes(), buf, cap, text_len);
        Ok(BK_OK)
    })
}

/// Writes UTF-8 text in `encoding` (in `bk_encoding_output` of it): up to `cap` bytes to `buf`, full length to `*bytes_len`. A
/// character that the encoding lacks becomes `&#1234;`, as in forms on the web. `result` may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_encode(
    encoding: u32,
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    bytes_len: *mut usize,
    result: *mut BkEncodingResult,
) -> i32 {
    drun(|| {
        out(bytes_len, "the length")?;
        let e = encoding_arg(encoding)?.encode(text(s, len, "text")?);
        bytes_out(&e.bytes, buf, cap, bytes_len);
        put(result, BkEncodingResult { encoding: e.encoding.into(), reserved: 0, errors: e.errors as u64 });
        Ok(BK_OK)
    })
}

/// Writes text all of which `encoding` must have; the first character that it lacks gives `BK_ERR_INVALID`, with its offset
/// in `bk_data_error_position`.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_encode_strict(
    encoding: u32,
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    bytes_len: *mut usize,
) -> i32 {
    drun(|| {
        out(bytes_len, "the length")?;
        let t = text(s, len, "text")?;
        let b = encoding_arg(encoding)?.encode_strict(t).map_err(|e| {
            let message = format!("{} has no U+{:04X}", e.encoding, u32::from(e.character));
            bad(DataError { offset: e.offset as u64, ..DataError::plain(message) })
        })?;
        bytes_out(&b, buf, cap, bytes_len);
        Ok(BK_OK)
    })
}

enum Coder {
    Decode(Decoder),
    Encode(Encoder),
}

struct Stream {
    coder: Coder,
    errors: usize,
    out: Vec<u8>,
}

impl Stream {
    fn decode(&mut self, f: impl FnOnce(&mut Decoder, &mut String)) -> bool {
        let Coder::Decode(d) = &mut self.coder else { return false };
        let mut t = String::new();
        f(d, &mut t);
        self.out.extend_from_slice(t.as_bytes());
        self.errors = d.errors();
        true
    }
}

fn with_stream(s: *const BkEncodingStream, f: impl FnOnce(&mut Stream) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&STREAMS, s as usize, "encoding stream")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// Makes a stream that reads `encoding` (`direction` `BK_ENCODING_DECODE`; a byte order mark wins over it) or writes it
/// (`BK_ENCODING_ENCODE`). Give it input with `bk_encoding_stream_feed`, say when that is all with
/// `bk_encoding_stream_finish`, and take what has come of it with `bk_encoding_stream_take` whenever you like: altogether the
/// same as from `bk_encoding_decode` or `bk_encoding_encode`.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_new(
    encoding: u32,
    direction: u32,
    out_stream: *mut *mut BkEncodingStream,
) -> i32 {
    drun(|| {
        let o = out(out_stream, "the new stream")?;
        let e = encoding_arg(encoding)?;
        let coder = match direction {
            BK_ENCODING_DECODE => Coder::Decode(e.decoder()),
            BK_ENCODING_ENCODE => Coder::Encode(e.encoder()),
            _ => return Err(invalid(format!("direction must be BK_ENCODING_DECODE or _ENCODE, not {direction}"))),
        };
        *o = add(&STREAMS, Stream { coder, errors: 0, out: Vec::new() }) as *mut BkEncodingStream;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_free(stream: *mut BkEncodingStream) -> i32 {
    if stream.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&STREAMS, stream as usize, "encoding stream")
}

/// How many encoding streams are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_encoding_stream_live_handles() -> usize {
    table(&STREAMS, |t| t.len())
}

/// Gives the stream `len` more bytes. Bytes to decode may be cut anywhere; text to encode only between characters.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_feed(stream: *mut BkEncodingStream, bytes: *const u8, len: usize) -> i32 {
    with_stream(stream, |s| {
        let b = raw(bytes as *const c_char, len, "input")?;
        if s.decode(|d, t| d.decode(b, t)) {
            return Ok(BK_OK);
        }
        let t = text(bytes as *const c_char, len, "text")?;
        if let Coder::Encode(e) = &mut s.coder {
            s.errors += e.encode_all(t, &mut s.out);
        }
        Ok(BK_OK)
    })
}

/// Says that the input is complete. The stream can then take another input from its start; its errors go on counting.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_finish(stream: *mut BkEncodingStream) -> i32 {
    with_stream(stream, |s| {
        if !s.decode(|d, t| d.finish(t)) {
            if let Coder::Encode(e) = &mut s.coder {
                e.finish(&mut s.out);
            }
        }
        Ok(BK_OK)
    })
}

/// Writes how many output bytes wait to be taken to `*pending`, and to `*errors` how many errors there were so far (as
/// `BkEncodingResult.errors`). Null pointers are skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_info(
    stream: *const BkEncodingStream,
    pending: *mut usize,
    errors: *mut u64,
) -> i32 {
    with_stream(stream, |s| {
        put(pending, s.out.len());
        put(errors, s.errors as u64);
        Ok(BK_OK)
    })
}

/// Moves up to `cap` of the waiting output bytes to `buf` and writes how many were moved to `*taken`.
#[no_mangle]
pub unsafe extern "C" fn bk_encoding_stream_take(
    stream: *mut BkEncodingStream,
    buf: *mut u8,
    cap: usize,
    taken: *mut usize,
) -> i32 {
    with_stream(stream, |s| {
        let o = out(taken, "the length")?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        let n = s.out.len().min(cap);
        bytes_out(&s.out[..n], buf, cap, o);
        s.out.drain(..n);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ HTML

/// Fills `*opts` with the defaults: `struct_size` set, the page asked for its encoding and UTF-8 if it says none, no errors
/// reported, no scripting.
#[no_mangle]
pub unsafe extern "C" fn bk_html_options_default(opts: *mut BkHtmlOptions) -> i32 {
    drun(|| {
        *out(opts, "the options")? = BkHtmlOptions {
            struct_size: std::mem::size_of::<BkHtmlOptions>(),
            encoding: BK_ENCODING_NONE,
            fallback: BK_ENCODING_UTF8,
            max_errors: 0,
            scripting: 0,
        };
        Ok(BK_OK)
    })
}

fn html_in(
    bytes: &[u8],
    r: &ReadOptions,
    run: &crate::Runner,
    out_doc: &mut *mut BkDataDoc,
    out_report: *mut *mut BkDataDoc,
) -> Result<i32, i32> {
    let (d, found) = Document::read_html_report_run(bytes, r, run).map_err(decode)?;
    if !out_report.is_null() {
        put(out_report, add_doc(report(Some(found.encoding), found.decode_errors, &found.errors)?));
    }
    *out_doc = add_doc(d);
    Ok(BK_OK)
}

/// Reads an HTML page from bytes, as browsers do: bad markup never fails, only the limits in `data` do. The new document's root
/// is an array: the DOCTYPE, comments, and the `<html>` element.
///
/// `out_report` may be null. Otherwise it gets a second document: an object with `encoding` (the name of the one the page was
/// read in), `decode_errors` (how many byte sequences were not valid in it) and `errors`, an array of up to
/// `html->max_errors` objects with `code`, `line`, `column` and `offset`. `data`, `html` and `control` (as for
/// `bk_data_parse_ctl`) may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_html_parse(
    bytes: *const u8,
    len: usize,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
    control: *const BkControl,
    out_doc: *mut *mut BkDataDoc,
    out_report: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let (r, _) = html_options(data, html)?;
        let b = raw(bytes as *const c_char, len, "input")?;
        html_in(b, &r, &control_runner(control)?, o, out_report)
    })
}

/// Reads an HTML file (`path_len` bytes of path, the system's) as `bk_html_parse` does. A file that cannot be read gives
/// `BK_ERR_IO`.
#[no_mangle]
pub unsafe extern "C" fn bk_html_load(
    path: *const c_char,
    path_len: usize,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
    control: *const BkControl,
    out_doc: *mut *mut BkDataDoc,
    out_report: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let (r, _) = html_options(data, html)?;
        let run = control_runner(control)?;
        if run.cancelled() {
            return Err(decode(DataError::cancelled(Default::default())));
        }
        html_in(&read_file(path, path_len)?, &r, &run, o, out_report)
    })
}

/// Reads a piece of HTML (UTF-8) as what is in a `context` element, as a page's scripts do with `innerHTML`; the new
/// document's root is an array of its nodes. The context matters: `<td>` is one in a `tr`, and left out in a `div`. For SVG
/// and MathML elements, write `svg` or `math` before the name: `svg g`.
#[no_mangle]
pub unsafe extern "C" fn bk_html_parse_fragment(
    s: *const c_char,
    len: usize,
    context: *const c_char,
    context_len: usize,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let (r, _) = html_options(data, html)?;
        let (t, c) = (text(s, len, "text")?, text(context, context_len, "context")?);
        *o = add_doc(Document::read_html_fragment(t, c, &r).map_err(decode)?);
        Ok(BK_OK)
    })
}

/// Replaces what is in an HTML document's element with a piece of HTML (UTF-8), read as in that place. If it fails, nothing
/// changes.
#[no_mangle]
pub unsafe extern "C" fn bk_html_set_inner(
    doc: *mut BkDataDoc,
    elem: u32,
    s: *const c_char,
    len: usize,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
) -> i32 {
    with_doc(doc, |d| {
        let (r, _) = html_options(data, html)?;
        let t = text(s, len, "text")?;
        let id = node(d, elem)?.id();
        d.set_inner_html(id, t, &r).map_err(bad)?;
        Ok(BK_OK)
    })
}

/// Writes what is in an element as HTML, in UTF-8 (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_html_inner(
    doc: *const BkDataDoc,
    elem: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let t = d.inner_html(node(d, elem)?.id()).map_err(bad)?;
        bytes_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the subtree at `node` as HTML in UTF-8, as `bk_data_write` does with `BK_DATA_HTML`, and with HTML's own options:
/// `html->scripting`. `data->ascii_only` counts too.
#[no_mangle]
pub unsafe extern "C" fn bk_html_write(
    doc: *const BkDataDoc,
    node_id: u32,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let (_, w) = html_options(data, html)?;
        let t = d.to_html(node(d, node_id)?.id(), &w).map_err(bad)?;
        bytes_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the subtree at `node` to an HTML file, as `bk_data_save` does with `BK_DATA_HTML`, with HTML's own options.
#[no_mangle]
pub unsafe extern "C" fn bk_html_save(
    doc: *const BkDataDoc,
    node_id: u32,
    path: *const c_char,
    path_len: usize,
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
) -> i32 {
    with_doc(doc, |d| {
        let (_, w) = html_options(data, html)?;
        let p = path_in(path, path_len)?;
        let b = d.html_file(node(d, node_id)?.id(), &w).map_err(bad)?;
        write_file(&p, &b)?;
        Ok(BK_OK)
    })
}

/// Writes how a browser treats the page, by its DOCTYPE, to `*quirks`: a `BK_HTML_QUIRKS_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_html_quirks(doc: *const BkDataDoc, quirks: *mut u32) -> i32 {
    with_doc(doc, |d| {
        *out(quirks, "the mode")? = match d.html_quirks() {
            HtmlQuirks::No => BK_HTML_QUIRKS_NO,
            HtmlQuirks::Limited => BK_HTML_QUIRKS_LIMITED,
            HtmlQuirks::Full => BK_HTML_QUIRKS_FULL,
        };
        Ok(BK_OK)
    })
}

/// Makes a streaming reader of HTML with its own options, as `bk_data_reader_new` with `BK_DATA_HTML` does with the usual
/// ones; its events are told at `bk_data_reader_next`. Free it with `bk_data_reader_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_new_html(
    data: *const BkDataOptions,
    html: *const BkHtmlOptions,
    out_reader: *mut *mut BkDataReader,
) -> i32 {
    drun(|| {
        let o = out(out_reader, "the new reader")?;
        let (r, _) = html_options(data, html)?;
        *o = add_html_reader(&r);
        Ok(BK_OK)
    })
}

/// What an HTML reader found so far beside its events, as a new document like `bk_html_parse`'s `out_report`. `encoding` is
/// null until it is settled, which takes up to 1024 bytes of the page.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_html_report(
    reader: *const BkDataReader,
    out_report: *mut *mut BkDataDoc,
) -> i32 {
    with_reader(reader, |r| {
        let o = out(out_report, "the new document")?;
        let h = r.html()?;
        *o = add_doc(report(h.encoding(), h.decode_errors(), h.errors())?);
        Ok(BK_OK)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_have_the_constants_numbers() {
        let all = [
            (Encoding::Utf8, BK_ENCODING_UTF8),
            (Encoding::Ibm866, BK_ENCODING_IBM866),
            (Encoding::Iso8859_2, BK_ENCODING_ISO_8859_2),
            (Encoding::Iso8859_3, BK_ENCODING_ISO_8859_3),
            (Encoding::Iso8859_4, BK_ENCODING_ISO_8859_4),
            (Encoding::Iso8859_5, BK_ENCODING_ISO_8859_5),
            (Encoding::Iso8859_6, BK_ENCODING_ISO_8859_6),
            (Encoding::Iso8859_7, BK_ENCODING_ISO_8859_7),
            (Encoding::Iso8859_8, BK_ENCODING_ISO_8859_8),
            (Encoding::Iso8859_8I, BK_ENCODING_ISO_8859_8_I),
            (Encoding::Iso8859_10, BK_ENCODING_ISO_8859_10),
            (Encoding::Iso8859_13, BK_ENCODING_ISO_8859_13),
            (Encoding::Iso8859_14, BK_ENCODING_ISO_8859_14),
            (Encoding::Iso8859_15, BK_ENCODING_ISO_8859_15),
            (Encoding::Iso8859_16, BK_ENCODING_ISO_8859_16),
            (Encoding::Koi8R, BK_ENCODING_KOI8_R),
            (Encoding::Koi8U, BK_ENCODING_KOI8_U),
            (Encoding::Macintosh, BK_ENCODING_MACINTOSH),
            (Encoding::Windows874, BK_ENCODING_WINDOWS_874),
            (Encoding::Windows1250, BK_ENCODING_WINDOWS_1250),
            (Encoding::Windows1251, BK_ENCODING_WINDOWS_1251),
            (Encoding::Windows1252, BK_ENCODING_WINDOWS_1252),
            (Encoding::Windows1253, BK_ENCODING_WINDOWS_1253),
            (Encoding::Windows1254, BK_ENCODING_WINDOWS_1254),
            (Encoding::Windows1255, BK_ENCODING_WINDOWS_1255),
            (Encoding::Windows1256, BK_ENCODING_WINDOWS_1256),
            (Encoding::Windows1257, BK_ENCODING_WINDOWS_1257),
            (Encoding::Windows1258, BK_ENCODING_WINDOWS_1258),
            (Encoding::XMacCyrillic, BK_ENCODING_X_MAC_CYRILLIC),
            (Encoding::Gbk, BK_ENCODING_GBK),
            (Encoding::Gb18030, BK_ENCODING_GB18030),
            (Encoding::Big5, BK_ENCODING_BIG5),
            (Encoding::EucJp, BK_ENCODING_EUC_JP),
            (Encoding::Iso2022Jp, BK_ENCODING_ISO_2022_JP),
            (Encoding::ShiftJis, BK_ENCODING_SHIFT_JIS),
            (Encoding::EucKr, BK_ENCODING_EUC_KR),
            (Encoding::Replacement, BK_ENCODING_REPLACEMENT),
            (Encoding::Utf16Be, BK_ENCODING_UTF16BE),
            (Encoding::Utf16Le, BK_ENCODING_UTF16LE),
            (Encoding::XUserDefined, BK_ENCODING_X_USER_DEFINED),
        ];
        assert_eq!(all.len(), Encoding::all().len());
        for (i, (e, c)) in Encoding::all().zip(all).enumerate() {
            assert_eq!((u32::from(e), e), (i as u32 + 1, c.0));
            assert_eq!((c.1, Encoding::try_from(c.1)), (e.into(), Ok(e)));
        }
        assert!(Encoding::try_from(0).is_err() && Encoding::try_from(41).is_err());
    }
}
