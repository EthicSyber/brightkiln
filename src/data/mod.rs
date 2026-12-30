//! Data formats: one value tree for JSON, XML, CSV and brightkiln's own binary form,
//! with line-and-column errors, limits against hostile input, and pull readers for files of any size.
//!
//! A [`Document`] holds a tree of nodes addressed by [`NodeId`]. Numbers keep their exactness: a whole number
//! that fits an `i64` is an int, other numbers are `f64` floats, and a number neither can hold (a whole number
//! beyond `i64`, or one beyond the `f64` range) is a bignum kept as its exact text. Objects keep their key order;
//! repeated keys are an error by default ([`Duplicates`]).
//!
//! Writing a tree and reading it back gives the same tree (floats to the bit). The text itself is not kept: the
//! writer chooses spacing, number spelling and escapes. Bytes have no form in JSON and are written as base64
//! strings, which read back as strings.
//!
//! XML reads into the same tree with nodes of its own ([`Kind::Element`], [`Kind::Comment`], [`Kind::CData`],
//! [`Kind::Instruction`], [`Kind::Doctype`]; text is strings), so documents round-trip without any convention;
//! [`Document::to_plain`] and [`Value::from_plain`] map between elements and plain objects.
//!
//! The binary form ([`Document::to_binary`], [`Document::read_binary`]) holds every node kind exactly, bytes
//! included, in a compact self-describing layout that can be written and read a piece at a time
//! ([`BinaryReader`]); see [`Document::to_binary`] for the byte layout.
//!
//! CSV reads into an array of rows ([`Document::read_csv`]): arrays of fields, or objects keyed by a header row
//! ([`CsvOptions::header`]); fields are strings unless [`CsvOptions::infer`] types them.
//!
//! HTML (with the `html` feature) reads into the same tree exactly as browsers read it (`Document::read_html`), so bad markup
//! never fails; its elements also hold whether they are HTML's, SVG's or MathML's ([`HtmlNamespace`]). `HtmlReader` gives its
//! tokens a piece at a time.
//!
//! Rust types map to and from documents through [`ToData`] and [`FromData`] ([`Document::map`], [`from_json`],
//! [`to_json`]); [`bk_data_struct!`](crate::bk_data_struct) and [`bk_data_enum!`](crate::bk_data_enum) implement
//! them for your own types, and mapping errors name the path to the value (`players[2].hp`).
//!
//! ```
//! use brightkiln::data::{Document, Kind, WriteOptions};
//!
//! let doc = Document::parse_json(r#"{"name": "Ship", "hp": 100, "pos": [1.5, -2], "id": 18446744073709551616}"#).unwrap();
//! let root = doc.node(doc.root()).unwrap();
//! assert_eq!(root.get("name").unwrap().as_str(), Some("Ship"));
//! assert_eq!(root.get("hp").unwrap().as_i64(), Some(100));
//! assert_eq!(root.get("pos").unwrap().at(1).unwrap().as_f64(), Some(-2.0));
//! assert_eq!(root.get("id").unwrap().kind(), Kind::BigNum);
//! let text = doc.to_json(doc.root(), &WriteOptions::compact()).unwrap();
//! assert_eq!(text, r#"{"name":"Ship","hp":100,"pos":[1.5,-2],"id":18446744073709551616}"#);
//! ```

mod base64;
mod binary;
mod build;
pub(crate) mod csv;
mod error;
mod events;
#[cfg(feature = "html")]
mod html;
pub(crate) mod json;
mod map;
mod namespace;
mod tree;
mod writers;
mod xml;

pub use base64::{base64_decode, base64_encode};
pub use binary::BinaryReader;
pub use build::DocBuilder;
pub use csv::{CsvEvent, CsvReader};
pub use error::{DataError, ErrorKind, Pos};
pub use events::{Events, NodeEvents, PullReader};
#[cfg(feature = "html")]
pub(crate) use html::{holds_raw_text, is_void, named_reference};
#[cfg(feature = "html")]
pub use html::{HtmlAttr, HtmlError, HtmlEvent, HtmlOptions, HtmlQuirks, HtmlReader, HtmlReport};
pub use json::{Event, JsonReader, Step};
#[doc(hidden)]
pub use map::__macro;
pub use map::{
    expected, from_binary, from_csv, from_json, from_xml, to_binary, to_csv, to_element, to_json, to_xml, Bytes,
    DataKey, FromData, MapOptions, ToData, Unknown,
};
pub use namespace::HtmlNamespace;
pub use tree::{Document, Kind, Node, NodeId, Value};
pub use writers::{BinaryWriter, CsvWriter, JsonWriter, XmlWriter};
pub use xml::{XmlAttr, XmlEvent, XmlReader};

/// Caps that keep hostile or broken input from using unbounded time, memory or stack. Going over one is an error
/// at the place it happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How deeply arrays, objects and elements may nest (default 256). The elements of HTML pages, which nest deeper with every
    /// tag that a page leaves open, have a larger default of their own: as long as this is 256, they may nest 4,096 deep.
    pub max_depth: usize,
    /// The longest string or number, in bytes of source text (default 64 MiB).
    pub max_string: usize,
    /// The most nodes a document may hold (default: no limit).
    pub max_nodes: usize,
    /// The most input bytes (default: no limit).
    pub max_input: u64,
}

/// The usual [`Limits::max_depth`].
const USUAL_DEPTH: usize = 256;
/// What that is for the elements of HTML pages.
const HTML_DEPTH: usize = 4096;

impl Default for Limits {
    fn default() -> Self {
        Limits { max_depth: USUAL_DEPTH, max_string: 64 << 20, max_nodes: usize::MAX, max_input: u64::MAX }
    }
}

impl Limits {
    /// How deeply the elements of an HTML page may nest. (C and Python fill in the usual limits before they are changed, so
    /// one that is as usual cannot be told from one that was asked for.)
    pub(crate) fn html_depth(&self) -> usize {
        if self.max_depth == USUAL_DEPTH {
            HTML_DEPTH
        } else {
            self.max_depth
        }
    }

    /// No limits at all, for trusted input. Reading and writing never recurse, so any depth is safe.
    pub fn none() -> Limits {
        Limits { max_depth: usize::MAX, max_string: usize::MAX, max_nodes: usize::MAX, max_input: u64::MAX }
    }
}

/// What reading does with a key that is already in its object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Duplicates {
    /// An error at the second key (the default).
    #[default]
    Error,
    /// Keep every entry, in order ([`Node::get`] finds the first, [`Node::get_all`] all of them).
    Keep,
    /// The last value wins, at the place of the first entry.
    Last,
}

/// How to read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadOptions {
    /// Limits against hostile or broken input: depth, string length, node count and input size.
    pub limits: Limits,
    /// What a repeated object key does.
    pub duplicates: Duplicates,
    /// Read any number of values one after another (JSON Lines); the root is then an array of them.
    pub multiple: bool,
    /// What reading XML keeps.
    pub xml: XmlOptions,
    /// How CSV is laid out and typed.
    pub csv: CsvOptions,
    /// How HTML is read.
    #[cfg(feature = "html")]
    pub html: HtmlOptions,
}

/// What reading XML keeps. By default everything is kept as written: comments, CDATA sections, processing
/// instructions and whitespace-only text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XmlOptions {
    /// Keep comments (default true).
    pub comments: bool,
    /// Keep CDATA sections as nodes of their own (default true); off, their text joins the text around them.
    pub cdata: bool,
    /// Keep processing instructions (default true).
    pub instructions: bool,
    /// Keep text that is only whitespace (default true), as between the elements of indented XML.
    pub whitespace: bool,
    /// Trim whitespace from both ends of every text (default false); text left empty is dropped.
    pub trim: bool,
    /// Check names against namespaces (default true): a used prefix must be declared, a name has at most one `:`.
    pub namespaces: bool,
}

impl Default for XmlOptions {
    fn default() -> Self {
        XmlOptions { comments: true, cdata: true, instructions: true, whitespace: true, trim: false, namespaces: true }
    }
}

/// The line end CSV writes after each row. Reading accepts `\n`, `\r\n` and `\r` whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    /// `\n` (the default).
    #[default]
    Lf,
    /// `\r\n`.
    CrLf,
}

/// How CSV is laid out, read and written, in [`ReadOptions::csv`] and [`WriteOptions::csv`].
///
/// The separator, quote and comment characters must differ from each other and must not be `\r` or `\n`
/// (reading or writing fails at once otherwise).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvOptions {
    /// Between fields (default `,`); any character, such as `;` or `\t`.
    pub separator: char,
    /// Around fields that hold separators, quotes or line ends (default `"`); doubled inside them.
    pub quote: char,
    /// The line end written after each row (default `\n`).
    pub line_ending: LineEnding,
    /// Reading: the first row names the columns, and the other rows become objects keyed by them (default
    /// false: rows are arrays). Repeated names follow [`ReadOptions::duplicates`]. Writing ignores it: object
    /// rows always get a header row.
    pub header: bool,
    /// Reading: type unquoted fields (default false: every field is a string). Empty is null, `true` and
    /// `false` are bools, and numbers in JSON's syntax are ints, floats or bignums; anything else (`007`, `+5`,
    /// `1.`, `NaN`, `True`) stays a string.
    pub infer: bool,
    /// Reading: rows may have different numbers of fields (default false: an error).
    pub ragged: bool,
    /// Writing: quote every string, not only where needed (default false).
    pub quote_all: bool,
    /// Skip blank lines (default true). Off, a blank line is a row of one empty field. Writing refuses a row
    /// that would be a blank line while it is on.
    pub skip_blank: bool,
    /// Lines starting with this character are skipped (default none). Writing quotes a row's first field when it
    /// starts with it.
    pub comment: Option<char>,
}

impl Default for CsvOptions {
    fn default() -> Self {
        CsvOptions {
            separator: ',',
            quote: '"',
            line_ending: LineEnding::Lf,
            header: false,
            infer: false,
            ragged: false,
            quote_all: false,
            skip_blank: true,
            comment: None,
        }
    }
}

/// A data format, for calls that read or write any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// JSON (RFC 8259).
    Json,
    /// XML 1.0.
    Xml,
    /// Comma-separated values.
    Csv,
    /// brightkiln's binary form (see [`Document::to_binary`]).
    Binary,
    /// HTML, as browsers read it.
    #[cfg(feature = "html")]
    Html,
}

impl Document {
    /// Reads `bytes` in `format` (as [`Document::read_json`], [`read_xml`](Document::read_xml),
    /// [`read_csv`](Document::read_csv) or [`read_binary`](Document::read_binary)) with a
    /// [`Runner`](crate::Runner)'s cancel flag (its threads are not used), checked every 64 KiB: once it is set, the
    /// call stops with [`ErrorKind::Cancelled`]. The document is the same as the plain call's.
    ///
    /// ```
    /// use brightkiln::data::{Document, ErrorKind, Format, ReadOptions};
    /// use brightkiln::Runner;
    /// use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    ///
    /// let stop = Arc::new(AtomicBool::new(false));
    /// let run = Runner::new(1).with_cancel(stop.clone());
    /// let doc = Document::read_on(Format::Json, br#"{"hp": 10}"#, &ReadOptions::default(), &run).unwrap();
    /// assert_eq!(doc.to_json(doc.root(), &Default::default()).unwrap(), r#"{"hp":10}"#);
    /// stop.store(true, Ordering::Relaxed);
    /// let e = Document::read_on(Format::Json, b"[1]", &ReadOptions::default(), &run).unwrap_err();
    /// assert_eq!(e.kind, ErrorKind::Cancelled);
    /// ```
    pub fn read_on(
        format: Format,
        bytes: &[u8],
        opts: &ReadOptions,
        runner: &crate::Runner,
    ) -> Result<Document, DataError> {
        match format {
            Format::Json => Document::read_json_run(bytes, opts, runner),
            Format::Xml => Document::read_xml_run(bytes, opts, runner),
            Format::Csv => Document::read_csv_run(bytes, opts, runner),
            Format::Binary => Document::read_binary_run(bytes, opts, runner),
            #[cfg(feature = "html")]
            Format::Html => Document::read_html_run(bytes, opts, runner),
        }
    }

    /// Reads the file at `path` in `format` (as [`Document::load_json`] and the others) with a
    /// [`Runner`](crate::Runner)'s cancel flag, as [`Document::read_on`]: a file that cannot be opened or read
    /// gives [`ErrorKind::Io`].
    pub fn load_on(
        format: Format,
        path: impl AsRef<std::path::Path>,
        opts: &ReadOptions,
        runner: &crate::Runner,
    ) -> Result<Document, DataError> {
        if runner.cancelled() {
            return Err(DataError::cancelled(Pos::default()));
        }
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        match format {
            Format::Json => Document::read_json_from_run(file, opts, runner),
            Format::Xml => Document::read_xml_from_run(file, opts, runner),
            Format::Csv => Document::read_csv_from_run(file, opts, runner),
            Format::Binary => Document::read_binary_from_run(file, opts, runner),
            #[cfg(feature = "html")]
            Format::Html => Document::read_html_from_run(file, opts, runner),
        }
    }
}

/// What writing does with NaN and infinities, which JSON and CSV cannot hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NonFinite {
    /// Fail (the default).
    #[default]
    Error,
    /// Write `null` (JSON), nothing (XML text) or an empty field (CSV).
    Null,
}

/// How to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteOptions {
    /// Spaces per level; 0 (with `tabs` off) writes everything on one line with no spaces.
    pub indent: usize,
    /// Indent with one tab per level instead of spaces.
    pub tabs: bool,
    /// Write object entries sorted by key (byte order; repeated keys keep their order).
    pub sort_keys: bool,
    /// Escape every non-ASCII character (JSON: `\u00e9`, surrogate pairs above U+FFFF; XML: `&#xE9;` in text and
    /// attributes, and an error in names, comments, CDATA and instructions).
    pub ascii_only: bool,
    /// What a NaN or infinite float does in JSON and the other text formats (the binary form keeps them).
    pub non_finite: NonFinite,
    /// Start XML text with `<?xml version="1.0" encoding="UTF-8"?>`.
    pub xml_declaration: bool,
    /// How CSV is written (separator, quote, line ending, `quote_all`, `skip_blank`, comment).
    pub csv: CsvOptions,
    /// End the binary form with a CRC-32 of everything before it, so reading finds damaged data (default on).
    pub checksum: bool,
    /// Keep every node's source position (line, column, offset) in the binary form, so a file read from text and
    /// stored as binary still reports its source lines (default off).
    pub binary_positions: bool,
    /// Write HTML as a browser that runs scripts does: the text in a `<noscript>` as it is (default off). Set it for pages
    /// read with `HtmlOptions::scripting`.
    pub html_scripting: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            indent: 0,
            tabs: false,
            sort_keys: false,
            ascii_only: false,
            non_finite: NonFinite::Error,
            xml_declaration: false,
            csv: CsvOptions::default(),
            checksum: true,
            binary_positions: false,
            html_scripting: false,
        }
    }
}

impl WriteOptions {
    /// One line, no spaces.
    pub fn compact() -> WriteOptions {
        WriteOptions::default()
    }

    /// Two spaces per level.
    pub fn pretty() -> WriteOptions {
        WriteOptions { indent: 2, ..WriteOptions::default() }
    }
}
