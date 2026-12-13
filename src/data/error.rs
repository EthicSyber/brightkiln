//! Errors with a place in the source.

use std::fmt;

/// A place in a source text: `line` and `column` from 1 (columns count characters, not bytes) and the byte
/// `offset` from 0. Nodes made in code, and errors that are not about a place, have line 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pos {
    /// The line, from 1; 0 for nodes made in code or read from the binary form without positions.
    pub line: u32,
    /// The column in characters (not bytes), from 1; 0 with line 0.
    pub column: u32,
    /// The byte offset from the start of the input, from 0.
    pub offset: u64,
}

impl Pos {
    /// The start of a text: line 1, column 1, offset 0.
    pub const fn start() -> Pos {
        Pos { line: 1, column: 1, offset: 0 }
    }
}

/// Why data could not be read, written or changed.
///
/// `line` and `column` are from 1 and `offset` is in bytes; `line` is 0 when the error is not about a place in a
/// text. Shown as `line 3, column 14: expected ':'` (with a mapping path: `line 3, column 14: players[2].hp:
/// expected an integer, found a string`); errors in the binary form (and about nodes read from it) have
/// line 0 and a byte offset, shown as `byte 1234: unknown tag 0x41`; otherwise just the message.
///
/// ```
/// use brightkiln::data::{from_json, Document, MapOptions};
///
/// let err = Document::parse_json("{\"hp\": 10,\n \"mp\": }").unwrap_err();
/// assert_eq!((err.line, err.column, err.offset), (2, 8, 18));
/// assert_eq!(err.to_string(), "line 2, column 8: expected a value, found '}'");
///
/// let err = from_json::<Vec<u8>>("[1, 300]", &MapOptions::default()).unwrap_err();
/// assert_eq!(err.path, "[1]");
/// assert_eq!(err.to_string(), "line 1, column 5: [1]: out of range for u8: 300");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DataError {
    /// What kind of problem it is.
    pub kind: ErrorKind,
    /// The line of the place, from 1; 0 when the error is not about a place in a text.
    pub line: u32,
    /// The column in characters, from 1; 0 with line 0.
    pub column: u32,
    /// The byte offset of the place; for the binary form (line 0) the only position.
    pub offset: u64,
    /// What went wrong, without the place or the path (`expected ':'`).
    pub message: String,
    /// Where in the data a mapping error happened (`players[2].hp`), or empty: see [`DataError::in_key`].
    pub path: String,
}

/// What kind of problem a [`DataError`] reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The data or a call's arguments are not what is needed: a syntax error, a mapping error, a limit passed.
    #[default]
    Invalid,
    /// Opening, reading or writing a file or stream failed.
    Io,
    /// The call was cancelled through its [`Runner`](crate::Runner)'s cancel flag (the `_on` forms).
    Cancelled,
}

impl DataError {
    pub(crate) fn at(pos: Pos, message: impl Into<String>) -> DataError {
        DataError {
            kind: ErrorKind::Invalid,
            line: pos.line,
            column: pos.column,
            offset: pos.offset,
            message: message.into(),
            path: String::new(),
        }
    }

    pub(crate) fn plain(message: impl Into<String>) -> DataError {
        DataError::at(Pos::default(), message)
    }

    /// An error of kind [`ErrorKind::Io`] (no place).
    pub(crate) fn io(message: impl Into<String>) -> DataError {
        DataError { kind: ErrorKind::Io, ..DataError::plain(message) }
    }

    /// The error a cancelled `_on` call gives: kind [`ErrorKind::Cancelled`], at `pos` (where reading stopped).
    pub fn cancelled(pos: Pos) -> DataError {
        DataError { kind: ErrorKind::Cancelled, ..DataError::at(pos, "cancelled") }
    }

    /// Whether this is a cancelled call's error.
    pub fn is_cancelled(&self) -> bool {
        self.kind == ErrorKind::Cancelled
    }

    /// An error at `pos` (line 0 for none) with no path, for hand-written [`FromData`](super::FromData) impls.
    pub fn new(pos: Pos, message: impl Into<String>) -> DataError {
        DataError::at(pos, message)
    }

    /// The error with an object key in front of its path: `hp` becomes `player.hp`, and keys that are not plain
    /// names are quoted (`["max hp"]`).
    pub fn in_key(mut self, key: &str) -> DataError {
        let plain = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        let seg = if plain { key.to_string() } else { format!("[{}]", super::json::quote_json(key)) };
        self.path = join(seg, &self.path);
        self
    }

    /// The error with an array index in front of its path: `hp` becomes `[2].hp`.
    pub fn in_index(mut self, index: usize) -> DataError {
        self.path = join(format!("[{index}]"), &self.path);
        self
    }

    /// The place as a [`Pos`].
    pub fn pos(&self) -> Pos {
        Pos { line: self.line, column: self.column, offset: self.offset }
    }
}

fn join(seg: String, rest: &str) -> String {
    if rest.is_empty() {
        seg
    } else if rest.starts_with('[') {
        seg + rest
    } else {
        seg + "." + rest
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 && self.offset > 0 {
            write!(f, "byte {}: ", self.offset)?;
        } else if self.line > 0 {
            write!(f, "line {}, column {}: ", self.line, self.column)?;
        }
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path)?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for DataError {}
