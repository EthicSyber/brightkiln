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
//! ```
//! use brightkiln::compress::{inflate, Format};
//!
//! // "hello" as a zlib stream
//! let z = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
//! assert_eq!(inflate(&z, Format::Zlib).unwrap(), b"hello");
//! // the wrapper can also be detected
//! assert_eq!(inflate(&z, Format::Auto).unwrap(), b"hello");
//! ```

use std::fmt;

mod checksum;
mod huffman;
mod inflate;
mod io;

pub use checksum::{adler32_update, crc32_update};
pub use inflate::{inflate, inflate_with, Inflater};
pub use io::InflateReader;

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
