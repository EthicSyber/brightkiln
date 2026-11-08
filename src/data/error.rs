//! Errors with a place in the source.

use std::fmt;

/// A place in a source text: `line` and `column` from 1 (columns count characters, not bytes) and the byte
/// `offset` from 0. Nodes made in code, and errors that are not about a place, have line 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pos {
    pub line: u32,
    pub column: u32,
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
/// text. Shown as `line 3, column 14: expected ':'`; errors in the binary form (and about nodes read from it) have
/// line 0 and a byte offset, shown as `byte 1234: unknown tag 0x41`; otherwise just the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError {
    pub line: u32,
    pub column: u32,
    pub offset: u64,
    pub message: String,
}

impl DataError {
    pub(crate) fn at(pos: Pos, message: impl Into<String>) -> DataError {
        DataError { line: pos.line, column: pos.column, offset: pos.offset, message: message.into() }
    }

    pub(crate) fn plain(message: impl Into<String>) -> DataError {
        DataError::at(Pos::default(), message)
    }

    /// The place as a [`Pos`].
    pub fn pos(&self) -> Pos {
        Pos { line: self.line, column: self.column, offset: self.offset }
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 && self.offset > 0 {
            write!(f, "byte {}: {}", self.offset, self.message)
        } else if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
        }
    }
}

impl std::error::Error for DataError {}
