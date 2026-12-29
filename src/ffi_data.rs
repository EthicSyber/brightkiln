//! The C API for data formats (`bk_data_*`): documents, nodes, streaming readers and writers, and ECS components
//! as data (`bk_ecs_entity_map_*`, `bk_ecs_component_to_data` / `_from_data`).
#![allow(clippy::missing_safety_doc)]

use crate::data::csv::{Row, Rows};
use crate::data::{
    BinaryReader, BinaryWriter, CsvEvent, CsvOptions, CsvReader, CsvWriter, DataError, DocBuilder, Document,
    Duplicates, ErrorKind as DataErrorKind, Event, Format as DataFormat, HtmlNamespace, JsonReader, JsonWriter, Kind,
    Limits, LineEnding, MapOptions, Node, NodeId, NonFinite, Pos, ReadOptions, Step, Unknown, Value, WriteOptions,
    XmlOptions, XmlReader, XmlWriter,
};
#[cfg(feature = "html")]
use crate::data::{HtmlEvent, HtmlReader};
use crate::ecs::{ComponentId, EntityMap, World};
use crate::ffi_collide::{fail, invalid, list, lock, out, put, yes};
use crate::ffi_ecs::{add, ecs, ent, find, slice, table, with, BkEcsWorld, Table};
use crate::ffi_imaging::{control_runner, BkControl};
use crate::ffi_tiles::text;
use crate::{
    set_last_error, BK_ERR_CANCELLED, BK_ERR_DECODE, BK_ERR_INVALID, BK_ERR_IO, BK_ERR_NULL, BK_ERR_PANIC, BK_OK,
};
use std::cell::RefCell;
use std::io::{BufWriter, Write};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// JSON text (RFC 8259); with `multiple` in the options, JSON Lines.
pub const BK_DATA_JSON: u32 = 0;
/// XML 1.0 text (UTF-8).
pub const BK_DATA_XML: u32 = 1;
/// CSV text.
pub const BK_DATA_CSV: u32 = 2;
/// brightkiln's binary form.
pub const BK_DATA_BINARY: u32 = 3;
/// HTML, read and written as browsers do (in a library with the `html` feature, as it is by default). `bk_html_parse`,
/// `bk_html_load` and `bk_html_write` take HTML's own options too.
pub const BK_DATA_HTML: u32 = 4;

/// Node kinds (`bk_data_node_kind`, `BkDataValue.kind`).
pub const BK_DATA_K_NULL: u32 = 0;
/// A boolean.
pub const BK_DATA_K_BOOL: u32 = 1;
/// An exact 64-bit integer.
pub const BK_DATA_K_INT: u32 = 2;
/// A double.
pub const BK_DATA_K_FLOAT: u32 = 3;
/// A number neither an int nor a float can hold, kept as its exact text.
pub const BK_DATA_K_BIGNUM: u32 = 4;
/// A UTF-8 string.
pub const BK_DATA_K_STRING: u32 = 5;
/// A byte string.
pub const BK_DATA_K_BYTES: u32 = 6;
/// An array of values.
pub const BK_DATA_K_ARRAY: u32 = 7;
/// An object: key and value pairs, in order.
pub const BK_DATA_K_OBJECT: u32 = 8;
/// An XML or HTML element: a name, attributes and children.
pub const BK_DATA_K_ELEMENT: u32 = 9;
/// An XML comment.
pub const BK_DATA_K_COMMENT: u32 = 10;
/// An XML CDATA section.
pub const BK_DATA_K_CDATA: u32 = 11;
/// An XML processing instruction: a target (the name) and data (the text).
pub const BK_DATA_K_INSTRUCTION: u32 = 12;
/// An XML document type declaration (its text).
pub const BK_DATA_K_DOCTYPE: u32 = 13;
/// Only going in (`bk_data_add`, `bk_data_set`): an element of an HTML document, with a `BK_HTML_NS_*` in `i`. Coming out,
/// it is a `BK_DATA_K_ELEMENT` whose `i` says so.
pub const BK_DATA_K_HTML_ELEMENT: u32 = 14;

/// An element of an XML document, whose namespace is in its `xmlns` attributes (`BkDataValue.i`).
pub const BK_HTML_NS_NONE: u32 = 0;
/// An HTML document's element: one of HTML itself.
pub const BK_HTML_NS_HTML: u32 = 1;
/// An HTML document's element: one of an SVG picture.
pub const BK_HTML_NS_SVG: u32 = 2;
/// An HTML document's element: one of MathML.
pub const BK_HTML_NS_MATHML: u32 = 3;

/// Event kinds (`BkDataEvent.kind`).
pub const BK_DATA_EV_START_OBJECT: u32 = 1;
/// An object's end.
pub const BK_DATA_EV_END_OBJECT: u32 = 2;
/// An array's start.
pub const BK_DATA_EV_START_ARRAY: u32 = 3;
/// An array's end.
pub const BK_DATA_EV_END_ARRAY: u32 = 4;
/// An object key (the text).
pub const BK_DATA_EV_KEY: u32 = 5;
/// Null.
pub const BK_DATA_EV_NULL: u32 = 6;
/// A boolean (`b`).
pub const BK_DATA_EV_BOOL: u32 = 7;
/// An integer (`i`).
pub const BK_DATA_EV_INT: u32 = 8;
/// A float (`f`).
pub const BK_DATA_EV_FLOAT: u32 = 9;
/// A bignum (its digits as the text).
pub const BK_DATA_EV_BIGNUM: u32 = 10;
/// A string (the text).
pub const BK_DATA_EV_STRING: u32 = 11;
/// A byte string (the text).
pub const BK_DATA_EV_BYTES: u32 = 12;
/// An element's start: the name and attributes.
pub const BK_DATA_EV_START_ELEMENT: u32 = 13;
/// An element's end.
pub const BK_DATA_EV_END_ELEMENT: u32 = 14;
/// A comment (the text).
pub const BK_DATA_EV_COMMENT: u32 = 15;
/// A CDATA section (the text).
pub const BK_DATA_EV_CDATA: u32 = 16;
/// A processing instruction: the target (the name) and data (the text).
pub const BK_DATA_EV_INSTRUCTION: u32 = 17;
/// A document type declaration (the text).
pub const BK_DATA_EV_DOCTYPE: u32 = 18;
/// A CSV reader's raw field (the text; `b` is 1 if it was quoted).
pub const BK_DATA_EV_FIELD: u32 = 19;
/// A CSV reader's end of a row.
pub const BK_DATA_EV_END_ROW: u32 = 20;
/// The start of an element of an HTML document, as the binary form has them: as `BK_DATA_EV_START_ELEMENT`, with a
/// `BK_HTML_NS_*` in `i`.
pub const BK_DATA_EV_START_HTML_ELEMENT: u32 = 21;

/// `bk_data_reader_next` / `_next_document`: everything fed so far is used up; feed more, or finish.
pub const BK_DATA_NEED_MORE: i32 = 0;
/// `bk_data_reader_next` / `_next_document`: an event or a document was given.
pub const BK_DATA_EVENT: i32 = 1;
/// `bk_data_reader_next` / `_next_document`: the input is complete.
pub const BK_DATA_END: i32 = 2;

/// Repeated object keys: an error.
pub const BK_DATA_DUP_ERROR: u32 = 0;
/// Repeated object keys: all kept, in order.
pub const BK_DATA_DUP_KEEP: u32 = 1;
/// Repeated object keys: the last one wins.
pub const BK_DATA_DUP_LAST: u32 = 2;
/// Writing: lines end with `\n`.
pub const BK_DATA_LF: u32 = 0;
/// Writing: lines end with `\r\n`.
pub const BK_DATA_CRLF: u32 = 1;
/// Writing NaN or an infinity: an error.
pub const BK_DATA_NONFINITE_ERROR: u32 = 0;
/// Writing NaN or an infinity: written as null.
pub const BK_DATA_NONFINITE_NULL: u32 = 1;
/// Mapping: object entries without a matching field are ignored.
pub const BK_DATA_UNKNOWN_IGNORE: u32 = 0;
/// Mapping: object entries without a matching field are an error.
pub const BK_DATA_UNKNOWN_ERROR: u32 = 1;

/// A document: a tree of nodes addressed by `uint32_t` ids (from 1, never reused). Free with `bk_data_doc_free`.
#[allow(dead_code)]
pub struct BkDataDoc {
    _private: [u8; 0],
}

/// A streaming reader: fed bytes, gives events or documents. Free with `bk_data_reader_free`.
#[allow(dead_code)]
pub struct BkDataReader {
    _private: [u8; 0],
}

/// A streaming writer: given events or nodes, writes to memory or a file. Free with `bk_data_writer_free`.
#[allow(dead_code)]
pub struct BkDataWriter {
    _private: [u8; 0],
}

/// Entity numbers for components as data: entity fields are written as these numbers, not raw entity bits.
#[allow(dead_code)]
pub struct BkEcsEntityMap {
    _private: [u8; 0],
}

/// CSV options. `separator`, `quote` and `comment` are Unicode code points (`comment` 0: none).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataCsvOptions {
    /// The field separator (`,` by default).
    pub separator: u32,
    /// The quote character (`"` by default).
    pub quote: u32,
    /// `BK_DATA_LF` or `BK_DATA_CRLF` (writing).
    pub line_ending: u32,
    /// The first row names the columns: rows become objects.
    pub header: u8,
    /// Unquoted fields are typed (empty is null, true/false, numbers); otherwise every field is a string.
    pub infer: u8,
    /// Rows may have fewer or more fields than the first.
    pub ragged: u8,
    /// Writing: quote every field.
    pub quote_all: u8,
    /// Reading: skip blank lines.
    pub skip_blank: u8,
    /// Reading: lines starting with this character are skipped (0: none).
    pub comment: u32,
}

/// Reading and writing options in one struct; fill it with `bk_data_options_default` first. Flags are 0 or 1.
/// Limits of 0 mean no limit.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataOptions {
    /// Nesting depth: 256 by default, which for the elements of HTML pages means 4,096.
    pub max_depth: u64,
    /// Bytes in one string, byte string or number.
    pub max_string: u64,
    /// Nodes in one document.
    pub max_nodes: u64,
    /// Bytes of input in all.
    pub max_input: u64,
    /// `BK_DATA_DUP_*`.
    pub duplicates: u32,
    /// Several top-level values (JSON Lines, several binary values): the root becomes an array of them.
    pub multiple: u8,
    /// Keep XML comments.
    pub xml_comments: u8,
    /// Keep CDATA sections as their own nodes.
    pub xml_cdata: u8,
    /// Keep XML processing instructions.
    pub xml_instructions: u8,
    /// Keep whitespace-only text between elements.
    pub xml_whitespace: u8,
    /// Trim text at its ends.
    pub xml_trim: u8,
    /// Check namespace prefixes.
    pub xml_namespaces: u8,
    /// CSV options.
    pub csv: BkDataCsvOptions,
    /// Writing: spaces per level (0: compact).
    pub indent: u32,
    /// Writing: indent with tabs instead of spaces.
    pub tabs: u8,
    /// Writing: object keys in sorted order.
    pub sort_keys: u8,
    /// Writing JSON: escape everything outside ASCII.
    pub ascii_only: u8,
    /// `BK_DATA_NONFINITE_*`.
    pub non_finite: u32,
    /// Writing XML: start with an XML declaration.
    pub xml_declaration: u8,
    /// Binary: a CRC-32 trailer.
    pub checksum: u8,
    /// Binary: keep node positions.
    pub binary_positions: u8,
}

/// A place in the input: `line` and `column` from 1 (`line` 0: made in code or read from the binary form),
/// `offset` in bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkDataPos {
    /// Line, from 1.
    pub line: u32,
    /// Column, from 1.
    pub column: u32,
    /// Offset in bytes.
    pub offset: u64,
}

/// One node's value. `kind` (a `BK_DATA_K_*`) says which members hold it: `b` (bool), `i` (int), `f` (float; also
/// the value of ints and bignums coming out), `text` (string, bignum digits, bytes, comment, CDATA, doctype,
/// instruction data) and `name` (element name, instruction target). An element's `i` is a `BK_HTML_NS_*`: 0 but in HTML
/// documents. Going in, `text`/`name` are `*_len` bytes
/// (UTF-8 except bytes); coming out they are null and `*_len` is the length: read them with `bk_data_node_text`
/// and `bk_data_node_name`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataValue {
    /// A `BK_DATA_K_*`.
    pub kind: u32,
    /// A bool's value.
    pub b: u8,
    /// An int's value.
    pub i: i64,
    /// A float's value.
    pub f: f64,
    /// The text (see above).
    pub text: *const c_char,
    /// The text's length in bytes.
    pub text_len: usize,
    /// The name (see above).
    pub name: *const c_char,
    /// The name's length in bytes.
    pub name_len: usize,
}

/// An XML attribute (name and value, UTF-8), or a CSV column name (`name` only).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataAttr {
    /// The name.
    pub name: *const c_char,
    /// The name's length in bytes.
    pub name_len: usize,
    /// The value.
    pub value: *const c_char,
    /// The value's length in bytes.
    pub value_len: usize,
}

/// One streaming event. `kind` is a `BK_DATA_EV_*`; the members are as in `BkDataValue`, plus the attributes of an
/// element start. Coming out of a reader, `text`, `name` and `attrs` are null and the lengths and `attr_count` are
/// set: read them with `bk_data_reader_text`, `_name`, `_attr_name` and `_attr_value` (valid until the next call
/// on the reader). Going into a writer, `pos` is kept only by the binary form with `binary_positions`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataEvent {
    /// A `BK_DATA_EV_*`.
    pub kind: u32,
    /// A bool's value.
    pub b: u8,
    /// An int's value.
    pub i: i64,
    /// A float's value.
    pub f: f64,
    /// The text.
    pub text: *const c_char,
    /// The text's length in bytes.
    pub text_len: usize,
    /// The name.
    pub name: *const c_char,
    /// The name's length in bytes.
    pub name_len: usize,
    /// An element start's attributes.
    pub attrs: *const BkDataAttr,
    /// How many attributes.
    pub attr_count: usize,
    /// Where it was in the input.
    pub pos: BkDataPos,
}

/// Mapping options for `bk_ecs_component_from_data`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDataMapOptions {
    /// `BK_DATA_UNKNOWN_*`.
    pub unknown_fields: u32,
    /// Read numbers and bools from strings too (and strings from numbers): for text-only sources.
    pub from_text: u8,
}

// ------------------------------------------------------------------ plumbing

static DOCS: Mutex<Option<Table<Document>>> = Mutex::new(None);
static READERS: Mutex<Option<Table<CReader>>> = Mutex::new(None);
static WRITERS: Mutex<Option<Table<CWriter>>> = Mutex::new(None);
static MAPS: Mutex<Option<Table<EntityMap>>> = Mutex::new(None);

thread_local! {
    /// The data error of the last data call on this thread (none when it succeeded or failed otherwise).
    static DATA_ERR: RefCell<Option<DataError>> = const { RefCell::new(None) };
}

pub(crate) fn clear_err() {
    DATA_ERR.with(|d| *d.borrow_mut() = None);
}

pub(crate) fn derr(code: i32, e: DataError) -> i32 {
    set_last_error(e.to_string());
    DATA_ERR.with(|d| *d.borrow_mut() = Some(e));
    code
}

/// An error in the input being read (a cancelled read is `BK_ERR_CANCELLED`).
pub(crate) fn decode(e: DataError) -> i32 {
    match e.kind {
        DataErrorKind::Cancelled => derr(BK_ERR_CANCELLED, e),
        _ => derr(BK_ERR_DECODE, e),
    }
}

/// An error in what was asked (building, writing).
pub(crate) fn bad(e: DataError) -> i32 {
    derr(BK_ERR_INVALID, e)
}

pub(crate) fn drun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    clear_err();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's data code panicked (this is a bug; please report it)")
        }
    }
}

pub(crate) fn with_doc(d: *const BkDataDoc, f: impl FnOnce(&mut Document) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&DOCS, d as usize, "document")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// Runs `f` on two documents (which may be the same), locking the lower handle first.
fn with_two(a: *const BkDataDoc, b: *const BkDataDoc, f: impl FnOnce(&Document, &Document) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let ha = find(&DOCS, a as usize, "document")?;
        if a == b {
            let g = lock(&ha);
            return f(&g, &g);
        }
        let hb = find(&DOCS, b as usize, "document")?;
        if (a as usize) < (b as usize) {
            let ga = lock(&ha);
            let gb = lock(&hb);
            f(&ga, &gb)
        } else {
            let gb = lock(&hb);
            let ga = lock(&ha);
            f(&ga, &gb)
        }
    })
}

pub(crate) fn node(doc: &Document, n: u32) -> Result<Node<'_>, i32> {
    NodeId::from_raw(n)
        .and_then(|id| doc.node(id))
        .ok_or_else(|| invalid(format!("no node {n} in this document (removed, or never made)")))
}

fn format_arg(f: u32) -> Result<u32, i32> {
    match f {
        BK_DATA_JSON | BK_DATA_XML | BK_DATA_CSV | BK_DATA_BINARY => Ok(f),
        BK_DATA_HTML if cfg!(feature = "html") => Ok(f),
        BK_DATA_HTML => Err(invalid("this library was built without HTML (cargo feature \"html\")")),
        _ => Err(invalid(format!("unknown data format {f} (BK_DATA_JSON, _XML, _CSV, _BINARY or _HTML)"))),
    }
}

pub(crate) fn flag(v: u8, what: &str) -> Result<bool, i32> {
    match v {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid(format!("{what} must be 0 or 1, not {v}"))),
    }
}

fn limit(v: u64) -> usize {
    if v == 0 {
        usize::MAX
    } else {
        usize::try_from(v).unwrap_or(usize::MAX)
    }
}

fn unlimit(v: usize) -> u64 {
    if v == usize::MAX {
        0
    } else {
        v as u64
    }
}

fn chr(v: u32, what: &str) -> Result<char, i32> {
    char::from_u32(v).ok_or_else(|| invalid(format!("{what} is not a Unicode code point: {v:#x}")))
}

fn csv_c(o: &CsvOptions) -> BkDataCsvOptions {
    BkDataCsvOptions {
        separator: o.separator as u32,
        quote: o.quote as u32,
        line_ending: match o.line_ending {
            LineEnding::Lf => BK_DATA_LF,
            LineEnding::CrLf => BK_DATA_CRLF,
        },
        header: u8::from(o.header),
        infer: u8::from(o.infer),
        ragged: u8::from(o.ragged),
        quote_all: u8::from(o.quote_all),
        skip_blank: u8::from(o.skip_blank),
        comment: o.comment.map_or(0, |c| c as u32),
    }
}

fn csv_rust(c: &BkDataCsvOptions) -> Result<CsvOptions, i32> {
    Ok(CsvOptions {
        separator: chr(c.separator, "csv.separator")?,
        quote: chr(c.quote, "csv.quote")?,
        line_ending: match c.line_ending {
            BK_DATA_LF => LineEnding::Lf,
            BK_DATA_CRLF => LineEnding::CrLf,
            v => return Err(invalid(format!("csv.line_ending must be BK_DATA_LF or BK_DATA_CRLF, not {v}"))),
        },
        header: flag(c.header, "csv.header")?,
        infer: flag(c.infer, "csv.infer")?,
        ragged: flag(c.ragged, "csv.ragged")?,
        quote_all: flag(c.quote_all, "csv.quote_all")?,
        skip_blank: flag(c.skip_blank, "csv.skip_blank")?,
        comment: match c.comment {
            0 => None,
            v => Some(chr(v, "csv.comment")?),
        },
    })
}

fn options_c(r: &ReadOptions, w: &WriteOptions) -> BkDataOptions {
    BkDataOptions {
        max_depth: unlimit(r.limits.max_depth),
        max_string: unlimit(r.limits.max_string),
        max_nodes: unlimit(r.limits.max_nodes),
        max_input: if r.limits.max_input == u64::MAX { 0 } else { r.limits.max_input },
        duplicates: match r.duplicates {
            Duplicates::Error => BK_DATA_DUP_ERROR,
            Duplicates::Keep => BK_DATA_DUP_KEEP,
            Duplicates::Last => BK_DATA_DUP_LAST,
        },
        multiple: u8::from(r.multiple),
        xml_comments: u8::from(r.xml.comments),
        xml_cdata: u8::from(r.xml.cdata),
        xml_instructions: u8::from(r.xml.instructions),
        xml_whitespace: u8::from(r.xml.whitespace),
        xml_trim: u8::from(r.xml.trim),
        xml_namespaces: u8::from(r.xml.namespaces),
        csv: csv_c(&r.csv),
        indent: u32::try_from(w.indent).unwrap_or(u32::MAX),
        tabs: u8::from(w.tabs),
        sort_keys: u8::from(w.sort_keys),
        ascii_only: u8::from(w.ascii_only),
        non_finite: match w.non_finite {
            NonFinite::Error => BK_DATA_NONFINITE_ERROR,
            NonFinite::Null => BK_DATA_NONFINITE_NULL,
        },
        xml_declaration: u8::from(w.xml_declaration),
        checksum: u8::from(w.checksum),
        binary_positions: u8::from(w.binary_positions),
    }
}

/// The options at `p` (null: the defaults), checked.
pub(crate) fn options(p: *const BkDataOptions) -> Result<(ReadOptions, WriteOptions), i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(o) = (unsafe { p.as_ref() }) else { return Ok((ReadOptions::default(), WriteOptions::default())) };
    let csv = csv_rust(&o.csv)?;
    let r = ReadOptions {
        limits: Limits {
            max_depth: limit(o.max_depth),
            max_string: limit(o.max_string),
            max_nodes: limit(o.max_nodes),
            max_input: if o.max_input == 0 { u64::MAX } else { o.max_input },
        },
        duplicates: match o.duplicates {
            BK_DATA_DUP_ERROR => Duplicates::Error,
            BK_DATA_DUP_KEEP => Duplicates::Keep,
            BK_DATA_DUP_LAST => Duplicates::Last,
            v => return Err(invalid(format!("duplicates must be a BK_DATA_DUP_* value, not {v}"))),
        },
        multiple: flag(o.multiple, "multiple")?,
        xml: XmlOptions {
            comments: flag(o.xml_comments, "xml_comments")?,
            cdata: flag(o.xml_cdata, "xml_cdata")?,
            instructions: flag(o.xml_instructions, "xml_instructions")?,
            whitespace: flag(o.xml_whitespace, "xml_whitespace")?,
            trim: flag(o.xml_trim, "xml_trim")?,
            namespaces: flag(o.xml_namespaces, "xml_namespaces")?,
        },
        csv,
        #[cfg(feature = "html")]
        html: Default::default(),
    };
    let w = WriteOptions {
        indent: o.indent as usize,
        tabs: flag(o.tabs, "tabs")?,
        sort_keys: flag(o.sort_keys, "sort_keys")?,
        ascii_only: flag(o.ascii_only, "ascii_only")?,
        non_finite: match o.non_finite {
            BK_DATA_NONFINITE_ERROR => NonFinite::Error,
            BK_DATA_NONFINITE_NULL => NonFinite::Null,
            v => return Err(invalid(format!("non_finite must be a BK_DATA_NONFINITE_* value, not {v}"))),
        },
        xml_declaration: flag(o.xml_declaration, "xml_declaration")?,
        csv,
        checksum: flag(o.checksum, "checksum")?,
        binary_positions: flag(o.binary_positions, "binary_positions")?,
        html_scripting: false,
    };
    Ok((r, w))
}

pub(crate) fn raw<'a>(p: *const c_char, len: usize, what: &str) -> Result<&'a [u8], i32> {
    if len == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("the {what} is null")));
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    Ok(unsafe { std::slice::from_raw_parts(p as *const u8, len) })
}

/// A key argument: null (with length 0) is no key.
fn key_arg<'a>(p: *const c_char, len: usize) -> Result<Option<&'a str>, i32> {
    if p.is_null() && len == 0 {
        return Ok(None);
    }
    text(p, len, "key").map(Some)
}

pub(crate) fn bytes_out(b: &[u8], buf: *mut u8, cap: usize, len: *mut usize) {
    if !buf.is_null() && cap > 0 {
        // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len().min(cap)) };
    }
    put(len, b.len());
}

fn pos_c(p: Pos) -> BkDataPos {
    BkDataPos { line: p.line, column: p.column, offset: p.offset }
}

fn kind_c(k: Kind) -> u32 {
    match k {
        Kind::Null => BK_DATA_K_NULL,
        Kind::Bool => BK_DATA_K_BOOL,
        Kind::Int => BK_DATA_K_INT,
        Kind::Float => BK_DATA_K_FLOAT,
        Kind::BigNum => BK_DATA_K_BIGNUM,
        Kind::String => BK_DATA_K_STRING,
        Kind::Bytes => BK_DATA_K_BYTES,
        Kind::Array => BK_DATA_K_ARRAY,
        Kind::Object => BK_DATA_K_OBJECT,
        Kind::Element => BK_DATA_K_ELEMENT,
        Kind::Comment => BK_DATA_K_COMMENT,
        Kind::CData => BK_DATA_K_CDATA,
        Kind::Instruction => BK_DATA_K_INSTRUCTION,
        Kind::Doctype => BK_DATA_K_DOCTYPE,
    }
}

/// A node's text (see `BkDataValue`), if its kind has one.
fn node_text<'a>(n: &Node<'a>) -> Option<&'a [u8]> {
    match n.kind() {
        Kind::BigNum => n.as_bignum().map(str::as_bytes),
        Kind::Bytes => n.as_bytes(),
        _ => n.text().map(str::as_bytes),
    }
}

fn html_ns_c(ns: HtmlNamespace) -> u32 {
    match ns {
        HtmlNamespace::Html => BK_HTML_NS_HTML,
        HtmlNamespace::Svg => BK_HTML_NS_SVG,
        HtmlNamespace::MathMl => BK_HTML_NS_MATHML,
    }
}

fn html_ns_in(i: i64) -> Result<HtmlNamespace, i32> {
    match u32::try_from(i) {
        Ok(BK_HTML_NS_HTML) => Ok(HtmlNamespace::Html),
        Ok(BK_HTML_NS_SVG) => Ok(HtmlNamespace::Svg),
        Ok(BK_HTML_NS_MATHML) => Ok(HtmlNamespace::MathMl),
        _ => Err(invalid(format!("an HTML element's i must be BK_HTML_NS_HTML, _SVG or _MATHML, not {i}"))),
    }
}

fn value_out(n: &Node) -> BkDataValue {
    BkDataValue {
        kind: kind_c(n.kind()),
        b: u8::from(n.as_bool().unwrap_or(false)),
        i: n.html_namespace().map_or(n.as_i64().unwrap_or(0), |ns| i64::from(html_ns_c(ns))),
        f: n.as_f64().unwrap_or(0.0),
        text: std::ptr::null(),
        text_len: node_text(n).map_or(0, <[u8]>::len),
        name: std::ptr::null(),
        name_len: n.name().map_or(0, str::len),
    }
}

fn value_in(v: &BkDataValue) -> Result<Value, i32> {
    let t = || text(v.text, v.text_len, "value's text").map(str::to_string);
    let nm = || text(v.name, v.name_len, "value's name").map(str::to_string);
    Ok(match v.kind {
        BK_DATA_K_NULL => Value::Null,
        BK_DATA_K_BOOL => Value::Bool(flag(v.b, "b")?),
        BK_DATA_K_INT => Value::Int(v.i),
        BK_DATA_K_FLOAT => Value::Float(v.f),
        BK_DATA_K_BIGNUM => Value::BigNum(t()?),
        BK_DATA_K_STRING => Value::String(t()?),
        BK_DATA_K_BYTES => Value::Bytes(raw(v.text, v.text_len, "value's bytes")?.to_vec()),
        BK_DATA_K_ARRAY => Value::Array(Vec::new()),
        BK_DATA_K_OBJECT => Value::Object(Vec::new()),
        BK_DATA_K_ELEMENT => Value::Element { name: nm()?, attrs: Vec::new(), children: Vec::new() },
        BK_DATA_K_HTML_ELEMENT => {
            Value::HtmlElement { namespace: html_ns_in(v.i)?, name: nm()?, attrs: Vec::new(), children: Vec::new() }
        }
        BK_DATA_K_COMMENT => Value::Comment(t()?),
        BK_DATA_K_CDATA => Value::CData(t()?),
        BK_DATA_K_INSTRUCTION => Value::Instruction { target: nm()?, data: t()? },
        BK_DATA_K_DOCTYPE => Value::Doctype(t()?),
        k => return Err(invalid(format!("unknown value kind {k} (a BK_DATA_K_* value)"))),
    })
}

/// Adds `v` under `parent`: pushed to an array or element, inserted (or with `append`, appended) in an object.
fn add_value(doc: &mut Document, parent: u32, key: Option<&str>, v: Value, append: bool) -> Result<u32, i32> {
    let p = node(doc, parent)?;
    let (pid, kind) = (p.id(), p.kind());
    let id = match (kind, key) {
        (Kind::Array | Kind::Element, None) if !append => doc.push(pid, v),
        (Kind::Array | Kind::Element, _) if append => {
            return Err(invalid("only an object's entries can be appended (with a key)"));
        }
        (Kind::Array | Kind::Element, Some(_)) => {
            return Err(invalid("only an object's entries have keys: pass a null key for an array or element"));
        }
        (Kind::Object, None) => return Err(invalid("an object entry needs a key")),
        (Kind::Object, Some(k)) if append => doc.append(pid, k, v),
        (Kind::Object, Some(k)) => doc.insert(pid, k, v),
        _ => return Err(invalid("that node is not an array, object or element")),
    };
    id.map(NodeId::get).map_err(bad)
}

pub(crate) fn element<'a>(doc: &'a Document, n: u32) -> Result<Node<'a>, i32> {
    let e = node(doc, n)?;
    if e.kind() == Kind::Element {
        Ok(e)
    } else {
        Err(invalid("that node is not an element"))
    }
}

fn attr_at<'a>(e: &Node<'a>, index: usize) -> Result<(&'a str, &'a str), i32> {
    let n = e.attrs().count();
    e.attrs().nth(index).ok_or_else(|| invalid(format!("no attribute {index} (the element has {n})")))
}

/// A path argument: the system's bytes (see `ffi_path`).
pub(crate) fn path_in(p: *const c_char, len: usize) -> Result<PathBuf, i32> {
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    unsafe { crate::ffi_path::path_in(p, len) }.map_err(|e| {
        if e.is_null() {
            fail(BK_ERR_NULL, e.message("path"))
        } else {
            invalid(e.message("path"))
        }
    })
}

pub(crate) fn write_file(p: &std::path::Path, bytes: &[u8]) -> Result<(), i32> {
    std::fs::write(p, bytes).map_err(|e| fail(BK_ERR_IO, format!("could not write {}: {e}", p.display())))
}

pub(crate) fn read_file(path: *const c_char, len: usize) -> Result<Vec<u8>, i32> {
    let p = path_in(path, len)?;
    std::fs::read(&p).map_err(|e| fail(BK_ERR_IO, format!("could not read {}: {e}", p.display())))
}

fn parse(format: u32, bytes: &[u8], o: &ReadOptions, run: &crate::Runner) -> Result<Document, DataError> {
    let f = match format {
        BK_DATA_JSON => DataFormat::Json,
        BK_DATA_XML => DataFormat::Xml,
        BK_DATA_CSV => DataFormat::Csv,
        #[cfg(feature = "html")]
        BK_DATA_HTML => DataFormat::Html,
        _ => DataFormat::Binary,
    };
    Document::read_on(f, bytes, o, run)
}

fn write_to(doc: &Document, id: NodeId, format: u32, o: &WriteOptions) -> Result<Vec<u8>, i32> {
    let mut v = Vec::new();
    match format {
        BK_DATA_JSON => doc.write_json(id, &mut v, o),
        BK_DATA_XML => doc.write_xml(id, &mut v, o),
        BK_DATA_CSV => doc.write_csv(id, &mut v, o),
        #[cfg(feature = "html")]
        BK_DATA_HTML => doc.write_html(id, &mut v, o),
        _ => doc.write_binary(id, &mut v, o),
    }
    .map_err(bad)?;
    Ok(v)
}

// ------------------------------------------------------------------ options and errors

/// Fills `*opts` with the defaults: limits of depth 256 and strings of 64 MiB, duplicate keys an error, XML
/// comments, CDATA, instructions, whitespace and namespaces kept, CSV comma separated with `"` quotes and blank
/// lines skipped, compact writing, and binary checksums on.
#[no_mangle]
pub unsafe extern "C" fn bk_data_options_default(opts: *mut BkDataOptions) -> i32 {
    drun(|| {
        *out(opts, "the options")? = options_c(&ReadOptions::default(), &WriteOptions::default());
        Ok(BK_OK)
    })
}

/// Where the error of the last data call on this thread was: 1 with its line, column and byte offset (line 0 with
/// an offset for the binary form), or 0 when that call succeeded or its error has no position. Null pointers are
/// skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_data_error_position(line: *mut u32, column: *mut u32, offset: *mut u64) -> i32 {
    let p = DATA_ERR.with(|d| d.borrow().as_ref().map(|e| (e.line, e.column, e.offset)));
    let (l, c, o) = p.unwrap_or((0, 0, 0));
    put(line, l);
    put(column, c);
    put(offset, o);
    yes(l > 0 || o > 0)
}

/// The mapping path of the last data call's error (`players[2].hp`), or empty. Writes up to `cap` bytes (not
/// zero-terminated) and the full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_error_path(buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    let s = DATA_ERR.with(|d| d.borrow().as_ref().map(|e| e.path.clone())).unwrap_or_default();
    bytes_out(s.as_bytes(), buf, cap, len);
    BK_OK
}

/// The last data call's error message alone, without position or path (`bk_last_error_message` has both), or
/// empty. Written as `bk_data_error_path`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_error_text(buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    let s = DATA_ERR.with(|d| d.borrow().as_ref().map(|e| e.message.clone())).unwrap_or_default();
    bytes_out(s.as_bytes(), buf, cap, len);
    BK_OK
}

// ------------------------------------------------------------------ documents

/// Makes a document whose root is null. Free with `bk_data_doc_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_doc_new(out_doc: *mut *mut BkDataDoc) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        *o = add_doc(Document::new());
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_data_doc_free(doc: *mut BkDataDoc) -> i32 {
    if doc.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&DOCS, doc as usize, "document")
}

/// How many document handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_data_doc_live_handles() -> usize {
    table(&DOCS, |t| t.len())
}

/// Reads `len` bytes in `format` (a `BK_DATA_*` format) into a new document. Errors in the input give
/// `BK_ERR_DECODE` (see `bk_data_error_position`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_parse(
    format: u32,
    bytes: *const u8,
    len: usize,
    opts: *const BkDataOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    bk_data_parse_ctl(format, bytes, len, opts, std::ptr::null(), out_doc)
}

/// `bk_data_parse` with a control (null: none): once its cancel flag is set (from any thread; checked every 64 KiB
/// of input), the call stops with `BK_ERR_CANCELLED`. The control's threads are not used.
#[no_mangle]
pub unsafe extern "C" fn bk_data_parse_ctl(
    format: u32,
    bytes: *const u8,
    len: usize,
    opts: *const BkDataOptions,
    control: *const BkControl,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let f = format_arg(format)?;
        let (r, _) = options(opts)?;
        let b = raw(bytes as *const c_char, len, "input")?;
        let run = control_runner(control)?;
        let d = parse(f, b, &r, &run).map_err(decode)?;
        *o = add_doc(d);
        Ok(BK_OK)
    })
}

/// Reads the file at `path` (`path_len` bytes, the system's) in `format` into a new document. A file that cannot be
/// read gives `BK_ERR_IO`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_load(
    format: u32,
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    bk_data_load_ctl(format, path, path_len, opts, std::ptr::null(), out_doc)
}

/// `bk_data_load` with a control (null: none), as `bk_data_parse_ctl`: cancelled before the file is read, or while
/// it is parsed, it gives `BK_ERR_CANCELLED`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_load_ctl(
    format: u32,
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
    control: *const BkControl,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    drun(|| {
        let o = out(out_doc, "the new document")?;
        let f = format_arg(format)?;
        let (r, _) = options(opts)?;
        let run = control_runner(control)?;
        if run.cancelled() {
            return Err(decode(DataError::cancelled(Default::default())));
        }
        let b = read_file(path, path_len)?;
        let d = parse(f, &b, &r, &run).map_err(decode)?;
        *o = add_doc(d);
        Ok(BK_OK)
    })
}

/// Writes the subtree at `node` in `format`: up to `cap` bytes to `buf` (not zero-terminated) and the full length
/// to `*len`; call again with a bigger buffer when `*len > cap`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_write(
    doc: *const BkDataDoc,
    node_id: u32,
    format: u32,
    opts: *const BkDataOptions,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let f = format_arg(format)?;
        let (_, w) = options(opts)?;
        let id = node(d, node_id)?.id();
        let v = write_to(d, id, f, &w)?;
        bytes_out(&v, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the subtree at `node` in `format` to the file at `path` (replacing it). HTML starts with a byte order mark if it
/// has more than ASCII and does not itself say it is in UTF-8.
#[no_mangle]
pub unsafe extern "C" fn bk_data_save(
    doc: *const BkDataDoc,
    node_id: u32,
    format: u32,
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
) -> i32 {
    with_doc(doc, |d| {
        let f = format_arg(format)?;
        let (_, w) = options(opts)?;
        let p = path_in(path, path_len)?;
        let id = node(d, node_id)?.id();
        let v = match f {
            #[cfg(feature = "html")]
            BK_DATA_HTML => d.html_file(id, &w).map_err(bad)?,
            _ => write_to(d, id, f, &w)?,
        };
        write_file(&p, &v)?;
        Ok(BK_OK)
    })
}

/// Writes the root's id to `*node`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_root(doc: *const BkDataDoc, node_id: *mut u32) -> i32 {
    with_doc(doc, |d| {
        *out(node_id, "the node")? = d.root().get();
        Ok(BK_OK)
    })
}

/// Writes how many nodes the document holds to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_count(doc: *const BkDataDoc, count: *mut usize) -> i32 {
    with_doc(doc, |d| {
        *out(count, "the count")? = d.node_count();
        Ok(BK_OK)
    })
}

/// Writes the node's kind (a `BK_DATA_K_*`) to `*kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_kind(doc: *const BkDataDoc, node_id: u32, kind: *mut u32) -> i32 {
    with_doc(doc, |d| {
        *out(kind, "the kind")? = kind_c(node(d, node_id)?.kind());
        Ok(BK_OK)
    })
}

/// Writes how many items an array, entries an object, or children an element has to `*len` (0 for other kinds).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_len(doc: *const BkDataDoc, node_id: u32, len: *mut usize) -> i32 {
    with_doc(doc, |d| {
        *out(len, "the length")? = node(d, node_id)?.len();
        Ok(BK_OK)
    })
}

/// Writes the node's parent to `*parent` (0 for the root).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_parent(doc: *const BkDataDoc, node_id: u32, parent: *mut u32) -> i32 {
    with_doc(doc, |d| {
        *out(parent, "the parent")? = node(d, node_id)?.parent().map_or(0, |p| p.id().get());
        Ok(BK_OK)
    })
}

/// Writes item `index` of an array, the value of entry `index` of an object, or child `index` of an element to
/// `*child`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_child(doc: *const BkDataDoc, node_id: u32, index: usize, child: *mut u32) -> i32 {
    with_doc(doc, |d| {
        let o = out(child, "the child")?;
        let n = node(d, node_id)?;
        let c = n.at(index).ok_or_else(|| invalid(format!("no item {index} (the node has {})", n.len())))?;
        *o = c.id().get();
        Ok(BK_OK)
    })
}

/// Writes the key of entry `index` of an object as text (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_key(
    doc: *const BkDataDoc,
    node_id: u32,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let n = node(d, node_id)?;
        if n.kind() != Kind::Object {
            return Err(invalid("that node is not an object"));
        }
        let k = n.key_at(index).ok_or_else(|| invalid(format!("no entry {index} (the object has {})", n.len())))?;
        bytes_out(k.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Finds the first entry with this key in an object: 1 with its value's id in `*child`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_object_find(
    doc: *const BkDataDoc,
    object: u32,
    key: *const c_char,
    key_len: usize,
    child: *mut u32,
) -> i32 {
    with_doc(doc, |d| {
        let o = out(child, "the child")?;
        let k = text(key, key_len, "key")?;
        let n = node(d, object)?;
        if n.kind() != Kind::Object {
            return Err(invalid("that node is not an object"));
        }
        *o = n.get(k).map_or(0, |c| c.id().get());
        Ok(yes(*o != 0))
    })
}

/// The values of every entry with this key in an object (repeated keys), in order: up to `cap` ids to `arr` and
/// their number to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_object_find_all(
    doc: *const BkDataDoc,
    object: u32,
    key: *const c_char,
    key_len: usize,
    arr: *mut u32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        let k = text(key, key_len, "key")?;
        let n = node(d, object)?;
        if n.kind() != Kind::Object {
            return Err(invalid("that node is not an object"));
        }
        let ids: Vec<u32> = n.entries().filter(|(kk, _)| *kk == k).map(|(_, c)| c.id().get()).collect();
        crate::ffi_collide::list(&ids, arr, cap, count)
    })
}

/// Writes the node's value to `*value` (see `BkDataValue`; text and name come out as lengths).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_get(doc: *const BkDataDoc, node_id: u32, value: *mut BkDataValue) -> i32 {
    with_doc(doc, |d| {
        *out(value, "the value")? = value_out(&node(d, node_id)?);
        Ok(BK_OK)
    })
}

/// Writes the node's text (string, bignum digits, raw bytes, comment, CDATA, doctype or instruction data): up to
/// `cap` bytes, full length to `*len`. Other kinds have no text (`BK_ERR_INVALID`; an element's text is
/// `bk_data_element_text`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_text(
    doc: *const BkDataDoc,
    node_id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let n = node(d, node_id)?;
        let t = node_text(&n).ok_or_else(|| invalid(format!("a node of kind {} has no text", n.kind().name())))?;
        bytes_out(t, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes an element's name or an instruction's target, as `bk_data_node_text`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_name(
    doc: *const BkDataDoc,
    node_id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let n = node(d, node_id)?;
        let t = n.name().ok_or_else(|| invalid(format!("a node of kind {} has no name", n.kind().name())))?;
        bytes_out(t.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes where the node was read from to `*pos` (line 0: made in code, or read from the binary form without
/// positions, where `offset` is its byte offset).
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_pos(doc: *const BkDataDoc, node_id: u32, pos: *mut BkDataPos) -> i32 {
    with_doc(doc, |d| {
        *out(pos, "the position")? = pos_c(node(d, node_id)?.pos());
        Ok(BK_OK)
    })
}

/// 1 if the subtrees are the same (kinds, values, keys in order, attributes; floats to the bit), else 0. The two
/// documents may be the same one.
#[no_mangle]
pub unsafe extern "C" fn bk_data_same(a_doc: *const BkDataDoc, a: u32, b_doc: *const BkDataDoc, b: u32) -> i32 {
    with_two(a_doc, b_doc, |da, db| {
        let (ia, ib) = (node(da, a)?.id(), node(db, b)?.id());
        Ok(yes(da.same(ia, db, ib)))
    })
}

// ------------------------------------------------------------------ elements

/// Writes how many attributes an element has to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr_count(doc: *const BkDataDoc, elem: u32, count: *mut usize) -> i32 {
    with_doc(doc, |d| {
        *out(count, "the count")? = element(d, elem)?.attrs().count();
        Ok(BK_OK)
    })
}

/// Writes the name of attribute `index` (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr_name(
    doc: *const BkDataDoc,
    elem: u32,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let (n, _) = attr_at(&element(d, elem)?, index)?;
        bytes_out(n.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the value of attribute `index` (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr_value(
    doc: *const BkDataDoc,
    elem: u32,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let (_, v) = attr_at(&element(d, elem)?, index)?;
        bytes_out(v.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Finds the attribute `name`: 1 with its value written (up to `cap` bytes, full length to `*len`), or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr(
    doc: *const BkDataDoc,
    elem: u32,
    name: *const c_char,
    name_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let n = text(name, name_len, "attribute name")?;
        match element(d, elem)?.attr(n) {
            Some(v) => {
                bytes_out(v.as_bytes(), buf, cap, len);
                Ok(1)
            }
            None => {
                put(len, 0);
                Ok(0)
            }
        }
    })
}

/// Finds the attribute `name`: 1 with where its name was read written to `*pos`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr_pos(
    doc: *const BkDataDoc,
    elem: u32,
    name: *const c_char,
    name_len: usize,
    pos: *mut BkDataPos,
) -> i32 {
    with_doc(doc, |d| {
        let o = out(pos, "the position")?;
        let n = text(name, name_len, "attribute name")?;
        match element(d, elem)?.attr_pos(n) {
            Some(p) => {
                *o = pos_c(p);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Sets the attribute `name` (replacing its value in place, or adding it last).
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_set_attr(
    doc: *mut BkDataDoc,
    elem: u32,
    name: *const c_char,
    name_len: usize,
    value: *const c_char,
    value_len: usize,
) -> i32 {
    with_doc(doc, |d| {
        let n = text(name, name_len, "attribute name")?;
        let v = text(value, value_len, "attribute value")?;
        let id = element(d, elem)?.id();
        d.set_attr(id, n, v).map_err(bad)?;
        Ok(BK_OK)
    })
}

/// Removes the attribute `name`: 1, or 0 if there was none.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_remove_attr(
    doc: *mut BkDataDoc,
    elem: u32,
    name: *const c_char,
    name_len: usize,
) -> i32 {
    with_doc(doc, |d| {
        let n = text(name, name_len, "attribute name")?;
        let id = element(d, elem)?.id();
        Ok(yes(d.remove_attr(id, n).map_err(bad)?))
    })
}

/// Writes all the text in a node, as a page's `textContent`: every string and CDATA section under it, however deep, joined, but
/// for what a `<template>` in it holds. A node that holds text itself gives that, and a number none. See also
/// `bk_data_element_text`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_node_text_content(
    doc: *const BkDataDoc,
    node_id: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        bytes_out(node(d, node_id)?.text_content().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes an element's own text: its string and CDATA children joined (comments and child elements skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_text(
    doc: *const BkDataDoc,
    elem: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let mut s = String::new();
        for c in element(d, elem)?.items() {
            if matches!(c.kind(), Kind::String | Kind::CData) {
                s.push_str(c.text().unwrap_or(""));
            }
        }
        bytes_out(s.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The namespace URI of an element's name: 1 with it written, or 0 when it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_namespace(
    doc: *const BkDataDoc,
    elem: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let id = element(d, elem)?.id();
        let ns = d.namespace(id).unwrap_or("");
        bytes_out(ns.as_bytes(), buf, cap, len);
        Ok(yes(d.namespace(id).is_some()))
    })
}

/// The namespace URI of the attribute `name` (prefixed names only): 1 with it written, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_data_element_attr_namespace(
    doc: *const BkDataDoc,
    elem: u32,
    name: *const c_char,
    name_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_doc(doc, |d| {
        out(len, "the length")?;
        let n = text(name, name_len, "attribute name")?;
        let id = element(d, elem)?.id();
        let ns = d.attr_namespace(id, n);
        bytes_out(ns.unwrap_or("").as_bytes(), buf, cap, len);
        Ok(yes(ns.is_some()))
    })
}

/// Normalizes the text under `node`: adjacent strings and CDATA joined into one string, empty strings removed.
#[no_mangle]
pub unsafe extern "C" fn bk_data_normalize_text(doc: *mut BkDataDoc, node_id: u32) -> i32 {
    with_doc(doc, |d| {
        let id = node(d, node_id)?.id();
        d.normalize_text(id).map_err(bad)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ building

/// Adds a value under `parent` and writes its id to `*node` (null is fine): pushed last in an array or element
/// (`key` null), or in an object under `key` (`key_len` bytes), replacing the value of the first entry with that
/// key in place if there is one (keeping its id). `BK_DATA_K_ARRAY`, `_OBJECT` and `_ELEMENT` add empty ones.
#[no_mangle]
pub unsafe extern "C" fn bk_data_add(
    doc: *mut BkDataDoc,
    parent: u32,
    key: *const c_char,
    key_len: usize,
    value: *const BkDataValue,
    node_id: *mut u32,
) -> i32 {
    with_doc(doc, |d| {
        let v = value_in(crate::ffi_ui::read(value, "value")?)?;
        let k = key_arg(key, key_len)?;
        put(node_id, add_value(d, parent, k, v, false)?);
        Ok(BK_OK)
    })
}

/// Adds an entry to an object even if the key is there already (repeated keys), as `bk_data_add`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_append(
    doc: *mut BkDataDoc,
    object: u32,
    key: *const c_char,
    key_len: usize,
    value: *const BkDataValue,
    node_id: *mut u32,
) -> i32 {
    with_doc(doc, |d| {
        let v = value_in(crate::ffi_ui::read(value, "value")?)?;
        let k = text(key, key_len, "key")?;
        put(node_id, add_value(d, object, Some(k), v, true)?);
        Ok(BK_OK)
    })
}

/// Replaces a node's value in place (its id stays; any children are removed).
#[no_mangle]
pub unsafe extern "C" fn bk_data_set(doc: *mut BkDataDoc, node_id: u32, value: *const BkDataValue) -> i32 {
    with_doc(doc, |d| {
        let v = value_in(crate::ffi_ui::read(value, "value")?)?;
        let id = node(d, node_id)?.id();
        d.set(id, v).map_err(bad)?;
        Ok(BK_OK)
    })
}

/// Removes a node and everything under it (not the root). Its id is never used again.
#[no_mangle]
pub unsafe extern "C" fn bk_data_remove(doc: *mut BkDataDoc, node_id: u32) -> i32 {
    with_doc(doc, |d| {
        let id = node(d, node_id)?.id();
        d.remove(id).map_err(bad)?;
        Ok(BK_OK)
    })
}

/// Copies the subtree at `src_node` of `src` (which may be `doc` itself) under `parent`, as `bk_data_add`. With
/// `parent` 0 the copy replaces the root's value.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_data_add_copy(
    doc: *mut BkDataDoc,
    parent: u32,
    key: *const c_char,
    key_len: usize,
    src: *const BkDataDoc,
    src_node: u32,
    node_id: *mut u32,
) -> i32 {
    drun(|| {
        let k = key_arg(key, key_len)?;
        // Copied into a scratch document first, so only one document is locked at a time (and a document can
        // copy from itself).
        let mut tmp = Document::new();
        {
            let h = find(&DOCS, src as usize, "document")?;
            let s = lock(&h);
            let id = node(&s, src_node)?.id();
            let root = tmp.root();
            tmp.graft(root, &s, id).map_err(bad)?;
        }
        let h = find(&DOCS, doc as usize, "document")?;
        let mut d = lock(&h);
        put(node_id, graft_at(&mut d, parent, k, &tmp)?);
        Ok(BK_OK)
    })
}

/// Copies the whole of `src` as `set_or_add` places a value; returns the new node's id.
fn graft_at(d: &mut Document, parent: u32, key: Option<&str>, src: &Document) -> Result<u32, i32> {
    let id = set_or_add(d, parent, key, Value::Null)?;
    let n = NodeId::from_raw(id).ok_or_else(|| invalid("no node"))?;
    d.graft(n, src, src.root()).map_err(bad)?;
    Ok(id)
}

/// With `parent` 0, sets the root to `v`; otherwise adds it as `bk_data_add` does.
fn set_or_add(d: &mut Document, parent: u32, key: Option<&str>, v: Value) -> Result<u32, i32> {
    if parent != 0 {
        return add_value(d, parent, key, v, false);
    }
    if key.is_some() {
        return Err(invalid("the root has no key: pass a null key with parent 0"));
    }
    let root = d.root();
    d.set(root, v).map_err(bad)?;
    Ok(root.get())
}

// ------------------------------------------------------------------ streaming readers

enum AnyReader {
    Json(JsonReader),
    Xml(XmlReader),
    Csv(CsvReader),
    Binary(BinaryReader),
    #[cfg(feature = "html")]
    Html(Box<HtmlReader>),
}

/// What a reader gave: a shared event, or one of CSV's raw ones.
enum Got {
    Ev(Event, Pos),
    Field(String, bool, Pos),
    EndRow(Pos),
    #[cfg(feature = "html")]
    Html(HtmlEvent, Pos),
    NeedMore,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unset,
    Events,
    Documents,
}

pub(crate) struct CReader {
    r: AnyReader,
    mode: Mode,
    build: DocBuilder,
    rows: Rows,
    row: Row,
    text: Vec<u8>,
    name: String,
    attrs: Vec<(String, String)>,
}

impl CReader {
    fn new(format: u32, o: &ReadOptions) -> CReader {
        let r = match format {
            BK_DATA_JSON => AnyReader::Json(JsonReader::new(o)),
            BK_DATA_XML => AnyReader::Xml(XmlReader::new(o)),
            BK_DATA_CSV => AnyReader::Csv(CsvReader::new(o)),
            #[cfg(feature = "html")]
            BK_DATA_HTML => AnyReader::Html(Box::new(HtmlReader::new(o))),
            _ => AnyReader::Binary(BinaryReader::new(o)),
        };
        CReader {
            r,
            mode: Mode::Unset,
            build: DocBuilder::new(o),
            rows: Rows::new(o),
            row: Vec::new(),
            text: Vec::new(),
            name: String::new(),
            attrs: Vec::new(),
        }
    }

    fn feed(&mut self, b: &[u8]) -> Result<(), DataError> {
        match &mut self.r {
            AnyReader::Json(r) => r.feed(b),
            AnyReader::Xml(r) => r.feed(b),
            AnyReader::Csv(r) => r.feed(b),
            AnyReader::Binary(r) => r.feed(b),
            #[cfg(feature = "html")]
            AnyReader::Html(r) => r.feed(b),
        }
    }

    fn finish(&mut self) {
        match &mut self.r {
            AnyReader::Json(r) => r.finish(),
            AnyReader::Xml(r) => r.finish(),
            AnyReader::Csv(r) => r.finish(),
            AnyReader::Binary(r) => r.finish(),
            #[cfg(feature = "html")]
            AnyReader::Html(r) => r.finish(),
        }
    }

    fn depth(&self) -> usize {
        match &self.r {
            AnyReader::Json(r) => r.depth(),
            AnyReader::Xml(r) => r.depth(),
            AnyReader::Csv(_) => 0,
            #[cfg(feature = "html")]
            AnyReader::Html(_) => 0,
            AnyReader::Binary(r) => r.depth(),
        }
    }

    fn is_xml(&self) -> bool {
        matches!(self.r, AnyReader::Xml(_))
    }

    fn step(&mut self) -> Result<Got, DataError> {
        fn shared(s: Step) -> Got {
            match s {
                Step::Event(e, p) => Got::Ev(e, p),
                Step::NeedMore => Got::NeedMore,
                Step::End => Got::End,
            }
        }
        Ok(match &mut self.r {
            AnyReader::Json(r) => shared(r.next()?),
            AnyReader::Binary(r) => shared(r.next()?),
            AnyReader::Xml(r) => match r.next()? {
                Step::Event(e, p) => Got::Ev(e.into_event(), p),
                Step::NeedMore => Got::NeedMore,
                Step::End => Got::End,
            },
            #[cfg(feature = "html")]
            AnyReader::Html(r) => match r.next()? {
                Step::Event(e, p) => Got::Html(e, p),
                Step::NeedMore => Got::NeedMore,
                Step::End => Got::End,
            },
            AnyReader::Csv(r) => match r.next()? {
                Step::Event(CsvEvent::Field { text, quoted }, p) => Got::Field(text, quoted, p),
                Step::Event(CsvEvent::EndRow, p) => Got::EndRow(p),
                Step::NeedMore => Got::NeedMore,
                Step::End => Got::End,
            },
        })
    }

    fn set_mode(&mut self, m: Mode) -> Result<(), i32> {
        match (self.mode, m) {
            (Mode::Unset, _) => {
                self.mode = m;
                Ok(())
            }
            (a, b) if a == b => Ok(()),
            (Mode::Events, _) => {
                Err(invalid("this reader gives events (bk_data_reader_next): it cannot also give documents"))
            }
            _ => Err(invalid("this reader gives documents (bk_data_reader_next_document): it cannot also give events")),
        }
    }

    /// Keeps an event's strings for the text calls and describes it.
    fn keep(&mut self, e: Event, pos: Pos) -> BkDataEvent {
        self.text.clear();
        self.name.clear();
        self.attrs.clear();
        let mut c = BkDataEvent {
            kind: 0,
            b: 0,
            i: 0,
            f: 0.0,
            text: std::ptr::null(),
            text_len: 0,
            name: std::ptr::null(),
            name_len: 0,
            attrs: std::ptr::null(),
            attr_count: 0,
            pos: pos_c(pos),
        };
        c.kind = match e {
            Event::StartObject => BK_DATA_EV_START_OBJECT,
            Event::EndObject => BK_DATA_EV_END_OBJECT,
            Event::StartArray => BK_DATA_EV_START_ARRAY,
            Event::EndArray => BK_DATA_EV_END_ARRAY,
            Event::Key(k) => {
                self.text = k.into_bytes();
                BK_DATA_EV_KEY
            }
            Event::Null => BK_DATA_EV_NULL,
            Event::Bool(b) => {
                c.b = u8::from(b);
                BK_DATA_EV_BOOL
            }
            Event::Int(i) => {
                c.i = i;
                c.f = i as f64;
                BK_DATA_EV_INT
            }
            Event::Float(f) => {
                c.f = f;
                BK_DATA_EV_FLOAT
            }
            Event::BigNum(t) => {
                c.f = t.parse().unwrap_or(0.0);
                self.text = t.into_bytes();
                BK_DATA_EV_BIGNUM
            }
            Event::String(s) => {
                self.text = s.into_bytes();
                BK_DATA_EV_STRING
            }
            Event::Bytes(b) => {
                self.text = b;
                BK_DATA_EV_BYTES
            }
            Event::StartHtmlElement { namespace, name, attrs } => {
                c.i = i64::from(html_ns_c(namespace));
                self.name = name;
                self.attrs = attrs;
                BK_DATA_EV_START_HTML_ELEMENT
            }
            Event::StartElement { name, attrs } => {
                self.name = name;
                self.attrs = attrs;
                BK_DATA_EV_START_ELEMENT
            }
            Event::EndElement => BK_DATA_EV_END_ELEMENT,
            Event::Comment(t) => {
                self.text = t.into_bytes();
                BK_DATA_EV_COMMENT
            }
            Event::CData(t) => {
                self.text = t.into_bytes();
                BK_DATA_EV_CDATA
            }
            Event::Instruction { target, data } => {
                self.name = target;
                self.text = data.into_bytes();
                BK_DATA_EV_INSTRUCTION
            }
            Event::Doctype(t) => {
                self.text = t.into_bytes();
                BK_DATA_EV_DOCTYPE
            }
        };
        c.text_len = self.text.len();
        c.name_len = self.name.len();
        c.attr_count = self.attrs.len();
        c
    }

    /// An HTML tag, text or the like, as the event that is nearest.
    #[cfg(feature = "html")]
    fn keep_html(&mut self, e: HtmlEvent, pos: Pos) -> BkDataEvent {
        let doctype = e.doctype_text();
        match e {
            HtmlEvent::Start { name, attrs, self_closing } => {
                let attrs = attrs.into_iter().map(|a| (a.name, a.value)).collect();
                let mut c = self.keep(Event::StartElement { name, attrs }, pos);
                c.b = u8::from(self_closing);
                c
            }
            HtmlEvent::End { name } => {
                let mut c = self.blank_event(BK_DATA_EV_END_ELEMENT, pos);
                c.name_len = name.len();
                self.name = name;
                c
            }
            HtmlEvent::Text(t) => self.keep(Event::String(t), pos),
            HtmlEvent::Comment(t) => self.keep(Event::Comment(t), pos),
            HtmlEvent::Instruction { target, data } => self.keep(Event::Instruction { target, data }, pos),
            HtmlEvent::Doctype { force_quirks, .. } => {
                let mut c = self.keep(Event::Doctype(doctype.unwrap_or_default()), pos);
                c.b = u8::from(force_quirks);
                c
            }
        }
    }

    fn blank_event(&mut self, kind: u32, pos: Pos) -> BkDataEvent {
        let mut c = self.keep(Event::Null, pos);
        c.kind = kind;
        c
    }

    fn next_event(&mut self) -> Result<(i32, Option<BkDataEvent>), i32> {
        self.set_mode(Mode::Events)?;
        Ok(match self.step().map_err(decode)? {
            Got::NeedMore => (BK_DATA_NEED_MORE, None),
            Got::End => (BK_DATA_END, None),
            Got::Ev(e, p) => (BK_DATA_EVENT, Some(self.keep(e, p))),
            #[cfg(feature = "html")]
            Got::Html(e, p) => (BK_DATA_EVENT, Some(self.keep_html(e, p))),
            Got::Field(t, quoted, p) => {
                let mut c = self.blank_event(BK_DATA_EV_FIELD, p);
                self.text = t.into_bytes();
                c.text_len = self.text.len();
                c.b = u8::from(quoted);
                (BK_DATA_EVENT, Some(c))
            }
            Got::EndRow(p) => (BK_DATA_EVENT, Some(self.blank_event(BK_DATA_EV_END_ROW, p))),
        })
    }

    fn next_document(&mut self) -> Result<(i32, Option<Document>), i32> {
        #[cfg(feature = "html")]
        if matches!(self.r, AnyReader::Html(_)) {
            return Err(invalid("an HTML reader gives only events: read whole pages with bk_data_parse"));
        }
        self.set_mode(Mode::Documents)?;
        loop {
            match self.step().map_err(decode)? {
                Got::NeedMore => return Ok((BK_DATA_NEED_MORE, None)),
                Got::End => {
                    self.build.finish().map_err(decode)?;
                    return Ok((BK_DATA_END, None));
                }
                Got::Ev(Event::String(s), _)
                    if self.is_xml() && self.build.depth() == 0 && s.chars().all(|c| " \t\r\n".contains(c)) => {}
                Got::Ev(e, p) => {
                    if let Some(d) = self.build.push(e, p).map_err(decode)? {
                        return Ok((BK_DATA_EVENT, Some(d)));
                    }
                }
                #[cfg(feature = "html")]
                Got::Html(..) => {}
                Got::Field(t, quoted, p) => self.row.push((t, quoted, p)),
                Got::EndRow(_) => {
                    let mut d = Document::empty();
                    if self.rows.add(std::mem::take(&mut self.row), &mut d, None).map_err(decode)?.is_some() {
                        return Ok((BK_DATA_EVENT, Some(d)));
                    }
                }
            }
        }
    }
}

#[cfg(feature = "html")]
impl CReader {
    pub(crate) fn html(&self) -> Result<&HtmlReader, i32> {
        match &self.r {
            AnyReader::Html(r) => Ok(r),
            _ => Err(invalid("that is not an HTML reader")),
        }
    }
}

#[cfg(feature = "html")]
pub(crate) fn add_html_reader(o: &ReadOptions) -> *mut BkDataReader {
    add(&READERS, CReader::new(BK_DATA_HTML, o)) as *mut BkDataReader
}

#[cfg(feature = "html")]
pub(crate) fn find_doc(d: *const BkDataDoc) -> Result<Arc<Mutex<Document>>, i32> {
    find(&DOCS, d as usize, "document")
}

pub(crate) fn add_doc(d: Document) -> *mut BkDataDoc {
    add(&DOCS, d) as *mut BkDataDoc
}

pub(crate) fn with_reader(r: *const BkDataReader, f: impl FnOnce(&mut CReader) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&READERS, r as usize, "reader")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// Makes a streaming reader of `format`. Feed it bytes with `bk_data_reader_feed` (pieces of any size; the
/// same events as feeding everything at once), say the input is complete with `bk_data_reader_finish`, and take
/// events with `bk_data_reader_next` or whole documents with `bk_data_reader_next_document`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_new(
    format: u32,
    opts: *const BkDataOptions,
    out_reader: *mut *mut BkDataReader,
) -> i32 {
    drun(|| {
        let o = out(out_reader, "the new reader")?;
        let f = format_arg(format)?;
        let (r, _) = options(opts)?;
        *o = add(&READERS, CReader::new(f, &r)) as *mut BkDataReader;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_free(reader: *mut BkDataReader) -> i32 {
    if reader.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&READERS, reader as usize, "reader")
}

/// How many reader handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_data_reader_live_handles() -> usize {
    table(&READERS, |t| t.len())
}

/// Hands the reader `len` more bytes (copied).
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_feed(reader: *mut BkDataReader, bytes: *const u8, len: usize) -> i32 {
    with_reader(reader, |r| {
        let b = raw(bytes as *const c_char, len, "input")?;
        r.feed(b).map_err(decode)?;
        Ok(BK_OK)
    })
}

/// Says the input is complete.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_finish(reader: *mut BkDataReader) -> i32 {
    with_reader(reader, |r| {
        r.finish();
        Ok(BK_OK)
    })
}

/// Writes how many containers are open to `*depth` (0 for CSV).
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_depth(reader: *const BkDataReader, depth: *mut usize) -> i32 {
    with_reader(reader, |r| {
        *out(depth, "the depth")? = r.depth();
        Ok(BK_OK)
    })
}

/// The next event: `BK_DATA_EVENT` with it in `*event`, `BK_DATA_NEED_MORE` (feed more, or finish), or
/// `BK_DATA_END`; errors in the input give `BK_ERR_DECODE` and stay (every later call gives the same error).
/// JSON, XML and the binary form give the shared events; CSV gives `BK_DATA_EV_FIELD` and `_END_ROW`. HTML gives its tags,
/// texts and comments as they were written, not a tree: ends have a name and may have no start, or be missing; a start's `b`
/// is 1 if it ends in `/>`, and a DOCTYPE's if it means quirks mode.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_next(reader: *mut BkDataReader, event: *mut BkDataEvent) -> i32 {
    with_reader(reader, |r| {
        let o = out(event, "the event")?;
        let (step, ev) = r.next_event()?;
        if let Some(ev) = ev {
            *o = ev;
        }
        Ok(step)
    })
}

/// The next whole document: `BK_DATA_EVENT` with a new document in `*out_doc` (free it with `bk_data_doc_free`),
/// `BK_DATA_NEED_MORE` or `BK_DATA_END`. One document per top-level value (JSON Lines, several binary values; in
/// XML each top-level node, whitespace between them skipped) and, for CSV, one per row (an array, or an object
/// with `csv.header`). A reader gives either events or documents, not both.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_next_document(reader: *mut BkDataReader, out_doc: *mut *mut BkDataDoc) -> i32 {
    with_reader(reader, |r| {
        let o = out(out_doc, "the new document")?;
        let (step, d) = r.next_document()?;
        if let Some(d) = d {
            *o = add_doc(d);
        }
        Ok(step)
    })
}

/// Writes the last event's text (up to `cap` bytes, full length to `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_text(
    reader: *const BkDataReader,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_reader(reader, |r| {
        out(len, "the length")?;
        bytes_out(&r.text, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the last event's name (element name, instruction target).
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_name(
    reader: *const BkDataReader,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_reader(reader, |r| {
        out(len, "the length")?;
        bytes_out(r.name.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

fn reader_attr(r: &CReader, index: usize) -> Result<&(String, String), i32> {
    r.attrs.get(index).ok_or_else(|| invalid(format!("no attribute {index} (the event has {})", r.attrs.len())))
}

/// Writes the name of the last element start's attribute `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_attr_name(
    reader: *const BkDataReader,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_reader(reader, |r| {
        out(len, "the length")?;
        bytes_out(reader_attr(r, index)?.0.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the value of the last element start's attribute `index`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_reader_attr_value(
    reader: *const BkDataReader,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_reader(reader, |r| {
        out(len, "the length")?;
        bytes_out(reader_attr(r, index)?.1.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ streaming writers

type Mem = Arc<Mutex<Vec<u8>>>;

/// Where a writer's bytes go: memory the caller drains, or a file.
enum Sink {
    Mem(Mem),
    File(BufWriter<std::fs::File>),
}

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Sink::Mem(m) => {
                lock(m).extend_from_slice(b);
                Ok(b.len())
            }
            Sink::File(f) => f.write(b),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Sink::Mem(_) => Ok(()),
            Sink::File(f) => f.flush(),
        }
    }
}

enum AnyWriter {
    Json(JsonWriter<Sink>),
    Xml(XmlWriter<Sink>),
    Csv(CsvWriter<Sink>),
    Binary(BinaryWriter<Sink>),
    Done,
}

struct CWriter {
    w: AnyWriter,
    mem: Option<Mem>,
}

macro_rules! each_writer {
    ($w:expr, $x:ident => $e:expr) => {
        match $w {
            AnyWriter::Json($x) => $e,
            AnyWriter::Xml($x) => $e,
            AnyWriter::Csv($x) => $e,
            AnyWriter::Binary($x) => $e,
            AnyWriter::Done => Err(invalid("this writer is finished")),
        }
    };
}

fn with_writer(w: *const BkDataWriter, f: impl FnOnce(&mut CWriter) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&WRITERS, w as usize, "writer")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// The kinds of writer: plain, JSON Lines, several binary values.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavour {
    Plain,
    Lines,
    Multiple,
}

fn new_writer(
    format: u32,
    flavour: Flavour,
    path: Option<(*const c_char, usize)>,
    opts: *const BkDataOptions,
    writer: *mut *mut BkDataWriter,
) -> i32 {
    drun(|| {
        let o = out(writer, "the new writer")?;
        let f = format_arg(format)?;
        let (_, wo) = options(opts)?;
        let (sink, mem) = match path {
            Some((p, n)) => {
                let p = path_in(p, n)?;
                let file = std::fs::File::create(&p)
                    .map_err(|e| fail(BK_ERR_IO, format!("could not create {}: {e}", p.display())))?;
                (Sink::File(BufWriter::new(file)), None)
            }
            None => {
                let m: Mem = Arc::new(Mutex::new(Vec::new()));
                (Sink::Mem(m.clone()), Some(m))
            }
        };
        let w = match (f, flavour) {
            (BK_DATA_JSON, Flavour::Lines) => JsonWriter::lines(sink, &wo).map(AnyWriter::Json),
            (BK_DATA_JSON, _) => JsonWriter::new(sink, &wo).map(AnyWriter::Json),
            (BK_DATA_XML, _) => XmlWriter::new(sink, &wo).map(AnyWriter::Xml),
            (BK_DATA_CSV, _) => CsvWriter::new(sink, &wo).map(AnyWriter::Csv),
            (BK_DATA_HTML, _) => {
                return Err(invalid("HTML has no streaming writer: make a document and write that"));
            }
            (_, Flavour::Multiple) => BinaryWriter::multiple(sink, &wo).map(AnyWriter::Binary),
            _ => BinaryWriter::new(sink, &wo).map(AnyWriter::Binary),
        }
        .map_err(bad)?;
        *o = add(&WRITERS, CWriter { w, mem }) as *mut BkDataWriter;
        Ok(BK_OK)
    })
}

fn path_arg(path: *const c_char, len: usize) -> Option<(*const c_char, usize)> {
    (!path.is_null()).then_some((path, len))
}

/// Makes a streaming writer of `format` that writes to memory: drain it with `bk_data_writer_take`. Bytes arrive
/// in pieces as the writer fills its buffer, and all of them after `bk_data_writer_finish`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_new(
    format: u32,
    opts: *const BkDataOptions,
    out_writer: *mut *mut BkDataWriter,
) -> i32 {
    new_writer(format, Flavour::Plain, None, opts, out_writer)
}

/// Makes a streaming writer of `format` that writes to the file at `path` (created or replaced).
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_new_file(
    format: u32,
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
    out_writer: *mut *mut BkDataWriter,
) -> i32 {
    if path.is_null() {
        return drun(|| Err(fail(BK_ERR_NULL, "the path is null")));
    }
    new_writer(format, Flavour::Plain, Some((path, path_len)), opts, out_writer)
}

/// Makes a JSON Lines writer (one compact value per line, any number of values): to the file at `path`, or to
/// memory when `path` is null.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_new_lines(
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
    out_writer: *mut *mut BkDataWriter,
) -> i32 {
    new_writer(BK_DATA_JSON, Flavour::Lines, path_arg(path, path_len), opts, out_writer)
}

/// Makes a binary-form writer of several values (any number): to the file at `path`, or to memory when `path`
/// is null.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_new_multiple(
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
    out_writer: *mut *mut BkDataWriter,
) -> i32 {
    new_writer(BK_DATA_BINARY, Flavour::Multiple, path_arg(path, path_len), opts, out_writer)
}

/// Frees the handle (null is fine). A file writer not finished leaves its file incomplete.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_free(writer: *mut BkDataWriter) -> i32 {
    if writer.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&WRITERS, writer as usize, "writer")
}

/// How many writer handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_data_writer_live_handles() -> usize {
    table(&WRITERS, |t| t.len())
}

fn event_in(e: &BkDataEvent) -> Result<Event, i32> {
    let t = || text(e.text, e.text_len, "event's text").map(str::to_string);
    let nm = || text(e.name, e.name_len, "event's name").map(str::to_string);
    Ok(match e.kind {
        BK_DATA_EV_START_OBJECT => Event::StartObject,
        BK_DATA_EV_END_OBJECT => Event::EndObject,
        BK_DATA_EV_START_ARRAY => Event::StartArray,
        BK_DATA_EV_END_ARRAY => Event::EndArray,
        BK_DATA_EV_KEY => Event::Key(t()?),
        BK_DATA_EV_NULL => Event::Null,
        BK_DATA_EV_BOOL => Event::Bool(flag(e.b, "b")?),
        BK_DATA_EV_INT => Event::Int(e.i),
        BK_DATA_EV_FLOAT => Event::Float(e.f),
        BK_DATA_EV_BIGNUM => Event::BigNum(t()?),
        BK_DATA_EV_STRING => Event::String(t()?),
        BK_DATA_EV_BYTES => Event::Bytes(raw(e.text, e.text_len, "event's bytes")?.to_vec()),
        BK_DATA_EV_START_ELEMENT | BK_DATA_EV_START_HTML_ELEMENT => {
            let mut attrs = Vec::new();
            for a in slice(e.attrs, e.attr_count, "attribute")? {
                let n = text(a.name, a.name_len, "attribute name")?.to_string();
                attrs.push((n, text(a.value, a.value_len, "attribute value")?.to_string()));
            }
            if e.kind == BK_DATA_EV_START_HTML_ELEMENT {
                Event::StartHtmlElement { namespace: html_ns_in(e.i)?, name: nm()?, attrs }
            } else {
                Event::StartElement { name: nm()?, attrs }
            }
        }
        BK_DATA_EV_END_ELEMENT => Event::EndElement,
        BK_DATA_EV_COMMENT => Event::Comment(t()?),
        BK_DATA_EV_CDATA => Event::CData(t()?),
        BK_DATA_EV_INSTRUCTION => Event::Instruction { target: nm()?, data: t()? },
        BK_DATA_EV_DOCTYPE => Event::Doctype(t()?),
        BK_DATA_EV_FIELD | BK_DATA_EV_END_ROW => {
            return Err(invalid("FIELD and END_ROW are only read: write CSV as an array of rows (arrays or objects)"));
        }
        k => return Err(invalid(format!("unknown event kind {k} (a BK_DATA_EV_* value)"))),
    })
}

/// Writes one event. Events are checked as they come (keys only in objects, one root, the tree's XML rules); the
/// first error sticks.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_write(writer: *mut BkDataWriter, event: *const BkDataEvent) -> i32 {
    with_writer(writer, |w| {
        let e = crate::ffi_ui::read(event, "event")?;
        let ev = event_in(e)?;
        let pos = Pos { line: e.pos.line, column: e.pos.column, offset: e.pos.offset };
        each_writer!(&mut w.w, x => x.write_at(&ev, pos).map_err(bad))?;
        Ok(BK_OK)
    })
}

/// Writes the subtree at `node` of `doc` as events.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_write_node(
    writer: *mut BkDataWriter,
    doc: *const BkDataDoc,
    node_id: u32,
) -> i32 {
    with_writer(writer, |w| {
        let h = find(&DOCS, doc as usize, "document")?;
        let d = lock(&h);
        let id = node(&d, node_id)?.id();
        each_writer!(&mut w.w, x => x.write_node(&d, id).map_err(bad))?;
        Ok(BK_OK)
    })
}

/// CSV: gives every column up front (`count` names, in the `name` members), before the first row; the header is
/// written even with no rows.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_columns(
    writer: *mut BkDataWriter,
    names: *const BkDataAttr,
    count: usize,
) -> i32 {
    with_writer(writer, |w| {
        let mut cols = Vec::new();
        for a in slice(names, count, "column name")? {
            cols.push(text(a.name, a.name_len, "column name")?);
        }
        match &mut w.w {
            AnyWriter::Csv(c) => c.columns(&cols).map_err(bad)?,
            AnyWriter::Done => return Err(invalid("this writer is finished")),
            _ => return Err(invalid("only a CSV writer has columns")),
        }
        Ok(BK_OK)
    })
}

/// Writes how many containers are open to `*depth`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_depth(writer: *const BkDataWriter, depth: *mut usize) -> i32 {
    with_writer(writer, |w| {
        let o = out(depth, "the depth")?;
        *o = each_writer!(&w.w, x => Ok(x.depth()))?;
        Ok(BK_OK)
    })
}

/// Checks that the output is complete and writes out the rest (closing a file). Later writes are refused; a
/// memory writer can still be drained.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_finish(writer: *mut BkDataWriter) -> i32 {
    with_writer(writer, |w| {
        let r = match std::mem::replace(&mut w.w, AnyWriter::Done) {
            AnyWriter::Json(x) => x.finish().map(drop),
            AnyWriter::Xml(x) => x.finish().map(drop),
            AnyWriter::Csv(x) => x.finish().map(drop),
            AnyWriter::Binary(x) => x.finish().map(drop),
            AnyWriter::Done => return Err(invalid("this writer is finished")),
        };
        r.map_err(bad)?;
        Ok(BK_OK)
    })
}

/// Writes how many bytes a memory writer holds, waiting to be taken, to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_pending(writer: *const BkDataWriter, count: *mut usize) -> i32 {
    with_writer(writer, |w| {
        let o = out(count, "the count")?;
        let m = w.mem.as_ref().ok_or_else(|| invalid("this writer writes to a file"))?;
        *o = lock(m).len();
        Ok(BK_OK)
    })
}

/// Moves up to `cap` of a memory writer's waiting bytes to `buf` (removing them) and writes how many were moved
/// to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_data_writer_take(
    writer: *mut BkDataWriter,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_writer(writer, |w| {
        let o = out(len, "the length")?;
        let m = w.mem.as_ref().ok_or_else(|| invalid("this writer writes to a file"))?;
        if buf.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the buffer is null"));
        }
        let mut g = lock(m);
        let n = g.len().min(cap);
        if n > 0 {
            // SAFETY: the caller promises `cap` writable bytes at a non-null `buf`.
            unsafe { std::ptr::copy_nonoverlapping(g.as_ptr(), buf, n) };
        }
        g.drain(..n);
        *o = n;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ ECS components as data

fn with_map(m: *const BkEcsEntityMap, f: impl FnOnce(&mut EntityMap) -> Result<i32, i32>) -> i32 {
    drun(|| {
        let h = find(&MAPS, m as usize, "entity map")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// Makes an empty entity map. Free with `bk_ecs_entity_map_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_new(out_map: *mut *mut BkEcsEntityMap) -> i32 {
    drun(|| {
        let o = out(out_map, "the new entity map")?;
        *o = add(&MAPS, EntityMap::new()) as *mut BkEcsEntityMap;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_free(map: *mut BkEcsEntityMap) -> i32 {
    if map.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&MAPS, map as usize, "entity map")
}

/// How many entity map handles are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_ecs_entity_map_live_handles() -> usize {
    table(&MAPS, |t| t.len())
}

/// Gives `entity` a number (its existing one, or one past the highest) and writes it to `*number`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_insert(map: *mut BkEcsEntityMap, entity: u64, number: *mut u32) -> i32 {
    with_map(map, |m| {
        *out(number, "the number")? = m.insert(ent(entity));
        Ok(BK_OK)
    })
}

/// Binds `number` to `entity`: 1, or 0 when `number` is 0 or either is taken already.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_bind(map: *mut BkEcsEntityMap, number: u32, entity: u64) -> i32 {
    with_map(map, |m| Ok(yes(m.bind(number, ent(entity)))))
}

/// The number of `entity`: 1 with it in `*number`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_local(map: *const BkEcsEntityMap, entity: u64, number: *mut u32) -> i32 {
    with_map(map, |m| {
        let o = out(number, "the number")?;
        *o = m.local(ent(entity)).unwrap_or(0);
        Ok(yes(*o != 0))
    })
}

/// The entity numbered `number`: 1 with it in `*entity`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_entity(map: *const BkEcsEntityMap, number: u32, entity: *mut u64) -> i32 {
    with_map(map, |m| {
        let o = out(entity, "the entity")?;
        let e = m.entity(number);
        *o = e.map_or(0, |e| e.to_bits());
        Ok(yes(e.is_some()))
    })
}

/// Writes how many entities are numbered to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_len(map: *const BkEcsEntityMap, len: *mut usize) -> i32 {
    with_map(map, |m| {
        *out(len, "the length")? = m.len();
        Ok(BK_OK)
    })
}

/// Writes up to `cap` pairs, by number, to `numbers` and `entities` (either may be null) and how many there are
/// to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_entity_map_entries(
    map: *const BkEcsEntityMap,
    numbers: *mut u32,
    entities: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_map(map, |m| {
        let o = out(count, "the count")?;
        let all = m.entries();
        for (k, (n, e)) in all.iter().take(cap).enumerate() {
            // SAFETY: the caller promises `cap` writable items at each non-null array.
            unsafe {
                if !numbers.is_null() {
                    *numbers.add(k) = *n;
                }
                if !entities.is_null() {
                    *entities.add(k) = e.to_bits();
                }
            }
        }
        *o = all.len();
        Ok(BK_OK)
    })
}

/// Runs `f` with the map at `m`, or an empty one when `m` is null.
fn map_or_empty(m: *const BkEcsEntityMap, f: impl FnOnce(&EntityMap) -> Result<i32, i32>) -> Result<i32, i32> {
    if m.is_null() {
        return f(&EntityMap::new());
    }
    let h = find(&MAPS, m as usize, "entity map")?;
    let g = lock(&h);
    f(&g)
}

/// Writes the component `component` of `entity` as data: an object of its fields in order (vec2 `[x, y]`, color
/// `"#rrggbbaa"`, enums by option name, entities as their number in `map` or null; a null `map` is an empty one),
/// added under `parent` of `doc` as `bk_data_add` does, or made the root with `parent` 0. Its id goes to `*node`.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_to_data(
    world: *const BkEcsWorld,
    entity: u64,
    component: u32,
    map: *const BkEcsEntityMap,
    doc: *mut BkDataDoc,
    parent: u32,
    key: *const c_char,
    key_len: usize,
    node_id: *mut u32,
) -> i32 {
    clear_err();
    with(world, |w| {
        let k = key_arg(key, key_len)?;
        let mut v = None;
        map_or_empty(map, |m| {
            v = Some(w.component_to_data(ent(entity), ComponentId(component), m).map_err(ecs)?);
            Ok(BK_OK)
        })?;
        let h = find(&DOCS, doc as usize, "document")?;
        let mut d = lock(&h);
        put(node_id, set_or_add(&mut d, parent, k, v.unwrap_or(Value::Null))?);
        Ok(BK_OK)
    })
}

/// Reads the component `component` of `entity` from the object or XML element at `node` of `doc` and adds or
/// updates it (missing fields keep their values; all fields are read before any is set, so on an error nothing
/// changes). Entity numbers are looked up in `map` (null: an empty one); null clears an entity field. `opts` may
/// be null. Errors give `BK_ERR_DECODE` with a position and path (`hp: out of range for i32: 3000000000`).
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_component_from_data(
    world: *mut BkEcsWorld,
    entity: u64,
    component: u32,
    doc: *const BkDataDoc,
    node_id: u32,
    map: *const BkEcsEntityMap,
    opts: *const BkDataMapOptions,
) -> i32 {
    clear_err();
    with(world, |w| {
        let mo = map_opts(opts, MapOptions::default())?;
        map_or_empty(map, |m| {
            let h = find(&DOCS, doc as usize, "document")?;
            let d = lock(&h);
            let n = node(&d, node_id)?;
            w.component_from_data(ent(entity), ComponentId(component), n, m, &mo).map_err(decode)?;
            Ok(BK_OK)
        })
    })
}

// ------------------------------------------------------------------ world as data

/// The map options at `p`, or `default` when it is null.
fn map_opts(p: *const BkDataMapOptions, default: MapOptions) -> Result<MapOptions, i32> {
    Ok(match crate::ffi_ui::maybe(p) {
        None => default,
        Some(o) => MapOptions {
            unknown_fields: match o.unknown_fields {
                BK_DATA_UNKNOWN_IGNORE => Unknown::Ignore,
                BK_DATA_UNKNOWN_ERROR => Unknown::Error,
                v => return Err(invalid(format!("unknown_fields must be a BK_DATA_UNKNOWN_* value, not {v}"))),
            },
            from_text: flag(o.from_text, "from_text")?,
        },
    })
}

/// A world format (JSON, XML or binary); CSV gives `BK_ERR_INVALID` "a world cannot be <verb> CSV".
fn world_format(format: u32, verb: &str) -> Result<u32, i32> {
    match format_arg(format)? {
        BK_DATA_CSV => Err(bad(DataError::plain(format!("a world cannot be {verb} CSV")))),
        BK_DATA_HTML => Err(bad(DataError::plain(format!("a world cannot be {verb} HTML")))),
        f => Ok(f),
    }
}

/// The world as a document in the shape for `format`: XML gives the `<world>` element, the others the object.
fn world_doc(w: &World, format: u32, flat: bool) -> Result<Document, i32> {
    match (format, flat) {
        (BK_DATA_XML, false) => w.to_element().map_err(bad),
        (BK_DATA_XML, true) => w.to_element_flat().map_err(bad),
        (_, false) => Ok(w.to_data()),
        (_, true) => Ok(w.to_data_flat()),
    }
}

/// Loads a world document into the world and lists the new roots.
fn world_load(
    w: &mut World,
    d: &Document,
    id: NodeId,
    mo: &MapOptions,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
) -> Result<i32, i32> {
    out(count, "the count")?;
    let r = w.load_data(d, id, mo).map_err(decode)?;
    let b: Vec<u64> = r.iter().map(|e| e.to_bits()).collect();
    list(&b, roots, cap, count)
}

/// Writes the world as data into `doc`, under `parent` as `bk_data_add` does (or as the root with `parent` 0), and
/// its id to `*node`. `format` chooses the shape: `BK_DATA_JSON` and `BK_DATA_BINARY` an object (`{"format":
/// "brightkiln-world", "version": 1, "prefabs": .., "entities": [..]}`), `BK_DATA_XML` a `<world>` element.
/// `flat` 1 writes every entity in full with no prefabs. A text field XML cannot hold is `BK_ERR_INVALID`.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_to_data(
    world: *const BkEcsWorld,
    format: u32,
    flat: u8,
    doc: *mut BkDataDoc,
    parent: u32,
    key: *const c_char,
    key_len: usize,
    node_id: *mut u32,
) -> i32 {
    clear_err();
    with(world, |w| {
        let f = world_format(format, "written as")?;
        let flat = flag(flat, "flat")?;
        let k = key_arg(key, key_len)?;
        let src = world_doc(w, f, flat)?;
        let h = find(&DOCS, doc as usize, "document")?;
        let mut d = lock(&h);
        put(node_id, graft_at(&mut d, parent, k, &src)?);
        Ok(BK_OK)
    })
}

/// Writes the world in `format` (as `bk_ecs_world_to_data` shapes it): up to `cap` bytes to `buf` (not
/// zero-terminated) and the full length to `*len`. `opts` may be null.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_write_data(
    world: *const BkEcsWorld,
    format: u32,
    flat: u8,
    opts: *const BkDataOptions,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    clear_err();
    with(world, |w| {
        out(len, "the length")?;
        let f = world_format(format, "written as")?;
        let flat = flag(flat, "flat")?;
        let (_, wo) = options(opts)?;
        let d = world_doc(w, f, flat)?;
        let v = write_to(&d, d.root(), f, &wo)?;
        bytes_out(&v, buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes the world in `format` to the file at `path` (`path_len` bytes, the system's), replacing it: `BK_ERR_IO` if
/// that fails.
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_save_data(
    world: *const BkEcsWorld,
    format: u32,
    flat: u8,
    path: *const c_char,
    path_len: usize,
    opts: *const BkDataOptions,
) -> i32 {
    clear_err();
    with(world, |w| {
        let f = world_format(format, "written as")?;
        let flat = flag(flat, "flat")?;
        let (_, wo) = options(opts)?;
        let p = path_in(path, path_len)?;
        let d = world_doc(w, f, flat)?;
        let v = write_to(&d, d.root(), f, &wo)?;
        std::fs::write(&p, v).map_err(|e| fail(BK_ERR_IO, format!("could not write {}: {e}", p.display())))?;
        Ok(BK_OK)
    })
}

/// Adds the entities in the world document at `node` of `doc` (the world object, the `<world>` element, or an
/// array holding exactly one element) as new roots after the existing ones, defines its prefabs, and lists the new
/// roots. `opts` may be null (unknown component fields ignored); the world's own keys are always checked. An error
/// gives `BK_ERR_DECODE` with a position and path, and nothing changes.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_load_data(
    world: *mut BkEcsWorld,
    doc: *const BkDataDoc,
    node_id: u32,
    opts: *const BkDataMapOptions,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    clear_err();
    with(world, |w| {
        let mo = map_opts(opts, MapOptions::default())?;
        let h = find(&DOCS, doc as usize, "document")?;
        let d = lock(&h);
        let id = node(&d, node_id)?.id();
        world_load(w, &d, id, &mo, roots, cap, count)
    })
}

/// Reads a world from `len` bytes in `format` and loads it as `bk_ecs_world_load_data` does. `read_opts` and
/// `map_opts` may be null (null read options: the defaults with no depth limit, so a hierarchy of any depth loads;
/// null map options: unknown component fields are errors too).
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_read_data(
    world: *mut BkEcsWorld,
    format: u32,
    bytes: *const u8,
    len: usize,
    read_opts: *const BkDataOptions,
    map_opts_p: *const BkDataMapOptions,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    clear_err();
    with(world, |w| {
        let f = world_format(format, "read from")?;
        let r = if read_opts.is_null() { crate::ecs::World::read_options() } else { options(read_opts)?.0 };
        let mo = map_opts(map_opts_p, MapOptions::strict())?;
        let b = raw(bytes as *const c_char, len, "input")?;
        let d = parse(f, b, &r, &crate::Runner::new(1)).map_err(decode)?;
        world_load(w, &d, d.root(), &mo, roots, cap, count)
    })
}

/// Like `bk_ecs_world_read_data` with the file at `path`: `BK_ERR_IO` if it cannot be read.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn bk_ecs_world_load_data_file(
    world: *mut BkEcsWorld,
    format: u32,
    path: *const c_char,
    path_len: usize,
    read_opts: *const BkDataOptions,
    map_opts_p: *const BkDataMapOptions,
    roots: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    clear_err();
    with(world, |w| {
        let f = world_format(format, "read from")?;
        let r = if read_opts.is_null() { crate::ecs::World::read_options() } else { options(read_opts)?.0 };
        let mo = map_opts(map_opts_p, MapOptions::strict())?;
        let b = read_file(path, path_len)?;
        let d = parse(f, &b, &r, &crate::Runner::new(1)).map_err(decode)?;
        world_load(w, &d, d.root(), &mo, roots, cap, count)
    })
}
