//! Data formats: one value tree for JSON and XML (and, in later pieces, CSV and brightkiln's own binary form),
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
mod error;
mod json;
mod tree;
mod xml;

pub use base64::{base64_decode, base64_encode};
pub use error::{DataError, Pos};
pub use json::{Event, JsonReader, Step};
pub use tree::{Document, Kind, Node, NodeId, Value};
pub use xml::{XmlAttr, XmlEvent, XmlReader};

/// Caps that keep hostile or broken input from using unbounded time, memory or stack. Going over one is an error
/// at the place it happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How deeply arrays and objects may nest (default 256).
    pub max_depth: usize,
    /// The longest string or number, in bytes of source text (default 64 MiB).
    pub max_string: usize,
    /// The most nodes a document may hold (default: no limit).
    pub max_nodes: usize,
    /// The most input bytes (default: no limit).
    pub max_input: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_depth: 256, max_string: 64 << 20, max_nodes: usize::MAX, max_input: u64::MAX }
    }
}

impl Limits {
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
    pub limits: Limits,
    pub duplicates: Duplicates,
    /// Read any number of values one after another (JSON Lines); the root is then an array of them.
    pub multiple: bool,
    /// What reading XML keeps.
    pub xml: XmlOptions,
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

/// What writing JSON does with NaN and infinities, which JSON cannot hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NonFinite {
    /// Fail (the default).
    #[default]
    Error,
    /// Write `null`.
    Null,
}

/// How to write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    pub non_finite: NonFinite,
    /// Start XML text with `<?xml version="1.0" encoding="UTF-8"?>`.
    pub xml_declaration: bool,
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
