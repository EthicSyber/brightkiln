//! Lossless compression: DEFLATE (RFC 1951) inside the zlib (RFC 1950) and gzip (RFC 1952) wrappers, plus the
//! CRC-32 and Adler-32 checksums they use.
//!
//! Everything here is written in-house, is always built, and is safe to point at untrusted input: inflating never
//! panics, never allocates past its [`Limits`], and reports problems as a [`CompressError`] with the byte offset in
//! the compressed input where the problem was found.
//!
//! Whole buffers go through [`inflate`] / [`inflate_with`]. Large inputs, sockets and files can be inflated a piece
//! at a time with an [`Inflater`] (feed input, take output, in pieces of any size) or read through an
//! [`InflateReader`].
//!
//! Compressing works the same way: [`deflate`] / [`deflate_with`] for whole buffers ([`DeflateOptions`]: level 0
//! to 9, a [`Strategy`], a preset dictionary, gzip header fields), a [`Deflater`] for pieces with [`Flush`] points,
//! or a [`DeflateWriter`]. The compressed bytes depend only on the data, the options and the flush points: the same
//! on every machine, and the same whether the input arrives at once or in pieces of any size.
//!
//! Zip archives are read and written by [`zip`]: stored and deflated entries, ZIP64, UTF-8 names.
//!
//! ```
//! use brightkiln::compress::{inflate, Format};
//!
//! // "hello" as a zlib stream
//! let z = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
//! assert_eq!(inflate(&z, Format::Zlib).unwrap(), b"hello");
//! // the wrapper can also be detected
//! assert_eq!(inflate(&z, Format::Auto).unwrap(), b"hello");
//!
//! // and back
//! use brightkiln::compress::deflate;
//! assert_eq!(inflate(&deflate(b"hello", Format::Gzip, 6).unwrap(), Format::Auto).unwrap(), b"hello");
//! ```

use std::fmt;

mod checksum;
mod deflate;
pub(crate) mod huffman;
mod inflate;
mod io;
pub mod zip;

pub use checksum::{adler32_update, crc32_update};
pub use deflate::{deflate, deflate_on, deflate_with, Deflater};
pub use inflate::{inflate, inflate_on, inflate_with, Inflater};
pub use io::{DeflateWriter, InflateReader};

/// Which wrapper surrounds the DEFLATE data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Bare DEFLATE data with no header or checksum.
    Raw,
    /// The zlib wrapper: a two-byte header, an optional preset-dictionary id and an Adler-32 trailer.
    Zlib,
    /// The gzip wrapper: a header with optional name, comment and extra field, and a CRC-32 and size trailer.
    Gzip,
    /// Inflating only: gzip when the data starts with the gzip magic byte, zlib otherwise (raw data cannot be told
    /// apart, so it is never guessed).
    Auto,
}

/// What kind of problem a [`CompressError`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The data is malformed: a bad header, block type, code or distance.
    Format,
    /// The data decoded, but its checksum or recorded size does not match.
    Checksum,
    /// The input ended before the stream did.
    Truncated,
    /// The output (or a gzip header field) is larger than the [`Limits`] allow.
    Limit,
    /// A zlib stream needs a preset dictionary that was not given, or a different one was given.
    Dictionary,
    /// A call's arguments do not fit (an option out of range).
    Invalid,
    /// Reading or writing the underlying stream failed.
    Io,
    /// Something valid that is not supported: a zip entry's compression method or its encryption, or an archive
    /// split over several disks.
    Unsupported,
    /// The call was cancelled through its [`Runner`](crate::Runner)'s cancel flag (the `_on` forms).
    Cancelled,
}

/// An error from the compress module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressError {
    /// The kind of problem.
    pub kind: ErrorKind,
    /// The byte offset in the compressed input where the problem was found (0 for problems not tied to input).
    pub offset: u64,
    /// What went wrong, in words.
    pub message: String,
}

impl CompressError {
    /// An error of the given kind at the given input offset.
    pub fn new(kind: ErrorKind, offset: u64, message: impl Into<String>) -> Self {
        CompressError { kind, offset, message: message.into() }
    }
}

impl fmt::Display for CompressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for CompressError {}

/// Limits against hostile or broken input.
///
/// ```
/// use brightkiln::compress::Limits;
///
/// let l = Limits { max_output: 1 << 20, ..Limits::default() };
/// assert_eq!(l.max_header, 64 << 10);
/// assert_eq!(Limits::none().max_output, u64::MAX);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes one stream may inflate to (default 1 GiB).
    pub max_output: u64,
    /// The longest gzip name, comment or extra field accepted (default 64 KiB).
    pub max_header: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_output: 1 << 30, max_header: 64 << 10 }
    }
}

impl Limits {
    /// No limits at all (for trusted input).
    pub fn none() -> Limits {
        Limits { max_output: u64::MAX, max_header: usize::MAX }
    }
}

/// The optional fields of a gzip header.
///
/// The default (no name, comment or extra field, time 0, system 255 "unknown") makes output that depends only on
/// the data.
///
/// ```
/// use brightkiln::compress::GzipHeader;
///
/// let h = GzipHeader { name: Some(b"notes.txt".to_vec()), ..GzipHeader::default() };
/// assert_eq!(h.os, 255);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GzipHeader {
    /// The original file name (bytes, without the terminating zero).
    pub name: Option<Vec<u8>>,
    /// A comment (bytes, without the terminating zero).
    pub comment: Option<Vec<u8>>,
    /// The extra field's raw bytes.
    pub extra: Option<Vec<u8>>,
    /// Modification time in seconds since 1970 (0: none).
    pub mtime: u32,
    /// The system that wrote the file (255: unknown).
    pub os: u8,
    /// Whether the data is marked as probably text.
    pub text: bool,
}

impl Default for GzipHeader {
    fn default() -> Self {
        GzipHeader { name: None, comment: None, extra: None, mtime: 0, os: 255, text: false }
    }
}

/// Options for inflating.
///
/// ```
/// use brightkiln::compress::{inflate_with, Format, InflateOptions, Limits};
///
/// let z = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
/// let limits = Limits { max_output: 3, ..Limits::default() };
/// let opts = InflateOptions { limits, ..InflateOptions::new(Format::Zlib) };
/// let err = inflate_with(&z, &opts).unwrap_err();
/// assert_eq!(err.kind, brightkiln::compress::ErrorKind::Limit);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InflateOptions {
    /// The wrapper (default [`Format::Auto`]).
    pub format: Format,
    /// Limits against hostile input.
    pub limits: Limits,
    /// A preset dictionary: what a zlib stream with a dictionary id needs, or history a raw stream may refer back
    /// to (ignored for gzip).
    pub dictionary: Option<Vec<u8>>,
    /// gzip: decode every concatenated member, not only the first (default true).
    pub all_members: bool,
}

impl InflateOptions {
    /// The defaults with the given wrapper.
    pub fn new(format: Format) -> InflateOptions {
        InflateOptions { format, limits: Limits::default(), dictionary: None, all_members: true }
    }
}

impl Default for InflateOptions {
    fn default() -> Self {
        InflateOptions::new(Format::Auto)
    }
}

/// How far a streaming call got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Input bytes used.
    pub consumed: usize,
    /// Output bytes written.
    pub written: usize,
    /// Why the call returned.
    pub status: Status,
}

/// Why a streaming call returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// All input was used and the stream is not finished: call again with more.
    NeedInput,
    /// The output buffer is full: call again with more room (and any input not yet used).
    OutputFull,
    /// The stream is complete. For gzip with [`InflateOptions::all_members`], more members may still follow in
    /// later input.
    Done,
}

/// How the compressor looks for repeats.
///
/// ```
/// use brightkiln::compress::{deflate_with, inflate, DeflateOptions, Format, Strategy};
///
/// // a row of an image where each byte repeats the one before it
/// let row = [7u8; 300];
/// let opts = DeflateOptions { strategy: Strategy::Rle, ..DeflateOptions::new(Format::Raw) };
/// let z = deflate_with(&row, &opts).unwrap();
/// assert!(z.len() < 10);
/// assert_eq!(inflate(&z, Format::Raw).unwrap(), row);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Strategy {
    /// Repeats at any distance, found through hash chains (how hard it looks depends on the level).
    #[default]
    Default,
    /// No repeats at all: Huffman coding of the bytes only (fast; good for data with no repeats but uneven bytes).
    HuffmanOnly,
    /// Only runs of the same byte (repeats at distance 1): fast, and good for filtered image rows.
    Rle,
}

/// How much output a [`Deflater::compress`] call must produce.
///
/// ```
/// use brightkiln::compress::Flush;
///
/// assert_ne!(Flush::Sync, Flush::Full);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flush {
    /// Take the input; output comes out when there is enough of it.
    None,
    /// Write everything taken so far and end on a byte boundary (with an empty stored block), so a reader can
    /// decode all of it now.
    Sync,
    /// As [`Flush::Sync`], and forget the history: later data never refers back past this point, so a reader can
    /// start decoding from here.
    Full,
    /// End the stream: the final block and the trailer.
    Finish,
}

/// Options for compressing.
///
/// ```
/// use brightkiln::compress::{deflate_with, inflate_with, DeflateOptions, Format, GzipHeader, InflateOptions};
/// use brightkiln::compress::Inflater;
///
/// let opts = DeflateOptions {
///     level: 9,
///     gzip: GzipHeader { name: Some(b"level.json".to_vec()), mtime: 1_700_000_000, ..GzipHeader::default() },
///     ..DeflateOptions::new(Format::Gzip)
/// };
/// let gz = deflate_with(b"{\"tiles\": []}", &opts).unwrap();
/// let mut inf = Inflater::new(&InflateOptions::new(Format::Gzip));
/// let mut out = [0u8; 64];
/// let p = inf.decompress(&gz, &mut out).unwrap();
/// assert_eq!(&out[..p.written], b"{\"tiles\": []}");
/// assert_eq!(inf.header().unwrap().name.as_deref(), Some(&b"level.json"[..]));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeflateOptions {
    /// The wrapper: [`Format::Raw`], [`Format::Zlib`] or [`Format::Gzip`] ([`Format::Auto`] is only for inflating).
    pub format: Format,
    /// 0 (stored, no compression), 1 (fastest) to 9 (smallest); default 6.
    pub level: u8,
    /// How repeats are looked for (default [`Strategy::Default`]).
    pub strategy: Strategy,
    /// A preset dictionary: history the data may refer back to from its first byte (its last 32 KiB are used).
    /// zlib records its Adler-32 in the header, and the reader must give the same dictionary; not for gzip.
    pub dictionary: Option<Vec<u8>>,
    /// The gzip header's fields (used only with [`Format::Gzip`]).
    pub gzip: GzipHeader,
}

impl DeflateOptions {
    /// The defaults (level 6, [`Strategy::Default`], no dictionary, an empty gzip header) with the given wrapper.
    pub fn new(format: Format) -> DeflateOptions {
        DeflateOptions { format, level: 6, strategy: Strategy::Default, dictionary: None, gzip: GzipHeader::default() }
    }
}

impl Default for DeflateOptions {
    /// zlib at level 6.
    fn default() -> Self {
        DeflateOptions::new(Format::Zlib)
    }
}
