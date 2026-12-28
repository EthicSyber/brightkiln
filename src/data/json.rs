//! JSON: a pull reader fed in chunks, building a [`Document`], and a writer (compact or pretty).

use super::base64::base64_encode;
use super::error::{DataError, Pos};
use super::tree::{Data, Document, NodeId, NO_NODE};
use super::{NonFinite, ReadOptions, WriteOptions};
use crate::imaging::Runner;
use std::fmt::Write as _;
use std::path::Path;

/// Input is handed to the reader, and output to a writer, in pieces of this size.
const CHUNK: usize = 64 * 1024;

/// One step of JSON, from [`JsonReader::next`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// An object's start; keys and values follow, then [`EndObject`](Event::EndObject).
    StartObject,
    /// An object's end.
    EndObject,
    /// An array's start; its items follow, then [`EndArray`](Event::EndArray).
    StartArray,
    /// An array's end.
    EndArray,
    /// An object key; its value follows.
    Key(String),
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number that fits an `i64`.
    Int(i64),
    /// Any other number an `f64` holds.
    Float(f64),
    /// A number neither `Int` nor `Float` can hold exactly, as its text (see [`Kind::BigNum`](super::Kind)).
    BigNum(String),
    /// A string (inside an element: its text).
    String(String),
    /// Raw bytes (only the binary form holds them; the text formats write them as base64 strings).
    Bytes(Vec<u8>),
    /// An XML element's start: its name as written and its attributes in order. Its children follow, then
    /// [`EndElement`](Event::EndElement).
    StartElement {
        /// The element's name, prefix included.
        name: String,
        /// Its attributes, names and decoded values, in order.
        attrs: Vec<(String, String)>,
    },
    /// An HTML element's start. Its children follow, then [`EndElement`](Event::EndElement).
    StartHtmlElement {
        /// Whether it is HTML's own, SVG's or MathML's.
        namespace: super::HtmlNamespace,
        /// The element's name.
        name: String,
        /// Its attributes, names and values, in order.
        attrs: Vec<(String, String)>,
    },
    /// An element's end.
    EndElement,
    /// A comment's text.
    Comment(String),
    /// A CDATA section's text.
    CData(String),
    /// A processing instruction (`<?target data?>`).
    Instruction {
        /// The instruction's target name.
        target: String,
        /// Everything after the target and its whitespace.
        data: String,
    },
    /// A DOCTYPE's raw text.
    Doctype(String),
}

impl Event {
    /// A start event's namespace, name and attributes (nothing for other events).
    pub(crate) fn element(self) -> (Option<super::HtmlNamespace>, String, Vec<(String, String)>) {
        match self {
            Event::StartElement { name, attrs } => (None, name, attrs),
            Event::StartHtmlElement { namespace, name, attrs } => (Some(namespace), name, attrs),
            _ => Default::default(),
        }
    }
}

/// What a pull reader's `next` found: [`JsonReader::next`] gives [`Event`]s,
/// [`XmlReader::next`](super::XmlReader::next) gives [`XmlEvent`](super::XmlEvent)s.
#[derive(Clone, Debug, PartialEq)]
pub enum Step<E = Event> {
    /// An event and where it starts.
    Event(E, Pos),
    /// Everything fed so far is used up: [`feed`](JsonReader::feed) more, or [`finish`](JsonReader::finish).
    NeedMore,
    /// The input is complete.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Value,
    FirstValueOrEnd,
    FirstKeyOrEnd,
    Key,
    Colon,
    CommaOrEnd,
    AfterRoot,
}

/// A JSON pull reader: input is pushed in with [`feed`](JsonReader::feed) (any split, even inside a token) and
/// events are pulled out with [`next`](JsonReader::next), so a file of any size is read in bounded memory: the
/// reader holds only input it has not used yet, so its memory is bounded by the largest token (itself capped by
/// [`Limits::max_string`](super::Limits)).
///
/// The JSON is strict (RFC 8259): no comments, trailing commas, single quotes, `NaN` or leading zeros. A UTF-8
/// byte order mark at the start is skipped. With [`ReadOptions::multiple`], values may follow one another (JSON
/// Lines). After an error every call returns that error again.
///
/// ```
/// use brightkiln::data::{Event, JsonReader, ReadOptions, Step};
///
/// let mut r = JsonReader::new(&ReadOptions::default());
/// r.feed(b"[1, tr").unwrap();
/// let mut events = Vec::new();
/// loop {
///     match r.next().unwrap() {
///         Step::Event(e, _) => events.push(e),
///         Step::NeedMore if events.len() == 2 => r.feed(b"ue]").unwrap(),
///         Step::NeedMore => r.finish(),
///         Step::End => break,
///     }
/// }
/// assert_eq!(events, [Event::StartArray, Event::Int(1), Event::Bool(true), Event::EndArray]);
/// ```
#[derive(Debug)]
pub struct JsonReader {
    opts: ReadOptions,
    buf: Vec<u8>,
    at: usize,
    finished: bool,
    /// Open containers, `true` for objects.
    stack: Vec<bool>,
    state: State,
    here: Pos,
    fed: u64,
    bom_done: bool,
    /// How far into the current (unfinished) string the scan got, from `at`; and whether it saw an escape.
    scan: usize,
    scan_escaped: bool,
    failed: Option<DataError>,
}

impl JsonReader {
    /// A reader with nothing fed yet.
    pub fn new(opts: &ReadOptions) -> JsonReader {
        JsonReader {
            opts: *opts,
            buf: Vec::new(),
            at: 0,
            finished: false,
            stack: Vec::new(),
            state: State::Value,
            here: Pos::start(),
            fed: 0,
            bom_done: false,
            scan: 0,
            scan_escaped: false,
            failed: None,
        }
    }

    /// Hands the reader more input.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.finished {
            return Err(DataError::plain("no more input can be fed after finish"));
        }
        let total = self.fed.saturating_add(bytes.len() as u64);
        if total > self.opts.limits.max_input {
            let e =
                DataError::plain(format!("the input is larger than the limit of {} bytes", self.opts.limits.max_input));
            self.failed = Some(e.clone());
            return Err(e);
        }
        self.fed = total;
        if self.at > 0 && self.at >= self.buf.len() / 2 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Says that all input has been fed.
    pub fn finish(&mut self) {
        self.finished = true;
    }

    /// How many objects and arrays are open.
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Where the reader is: the first byte it has not used.
    pub fn position(&self) -> Pos {
        self.here
    }

    /// The next event, [`Step::NeedMore`] or [`Step::End`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Step, DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let step = self.step();
        if self.at == self.buf.len() && self.at > 0 {
            self.buf.clear();
            self.at = 0;
        }
        step.inspect_err(|e| self.failed = Some(e.clone()))
    }

    fn advance(&mut self, n: usize) {
        for &b in &self.buf[self.at..self.at + n] {
            self.here.offset += 1;
            if b == b'\n' {
                self.here.line += 1;
                self.here.column = 1;
            } else if b & 0xC0 != 0x80 {
                self.here.column += 1;
            }
        }
        self.at += n;
    }

    /// The position of byte `k` of the buffer (at or after `at`).
    fn pos_at(&self, k: usize) -> Pos {
        let mut p = self.here;
        for &b in &self.buf[self.at..k] {
            p.offset += 1;
            if b == b'\n' {
                p.line += 1;
                p.column = 1;
            } else if b & 0xC0 != 0x80 {
                p.column += 1;
            }
        }
        p
    }

    fn expected(&self, pos: Pos, what: &str) -> DataError {
        let rest = &self.buf[self.at..];
        let n = rest.len().min(4);
        let found = match std::str::from_utf8(&rest[..n]) {
            Ok(s) => s.chars().next(),
            Err(e) if e.valid_up_to() > 0 => {
                std::str::from_utf8(&rest[..e.valid_up_to()]).ok().and_then(|s| s.chars().next())
            }
            Err(_) => None,
        };
        let found = match found {
            Some(c) if c.is_control() => format!("U+{:04X}", c as u32),
            Some(c) => format!("'{c}'"),
            None => format!("byte 0x{:02X}", rest[0]),
        };
        DataError::at(pos, format!("expected {what}, found {found}"))
    }

    fn step(&mut self) -> Result<Step, DataError> {
        if !self.bom_done {
            const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];
            let rest = &self.buf[self.at..];
            if rest.len() < 3 && !self.finished && BOM.starts_with(rest) {
                return Ok(Step::NeedMore);
            }
            if rest.starts_with(&BOM) {
                self.at += 3;
                self.here.offset += 3;
            }
            self.bom_done = true;
        }
        loop {
            while let Some(&b) = self.buf.get(self.at) {
                match b {
                    b' ' | b'\t' | b'\r' => self.here.column += 1,
                    b'\n' => {
                        self.here.line += 1;
                        self.here.column = 1;
                    }
                    _ => break,
                }
                self.here.offset += 1;
                self.at += 1;
            }
            let pos = self.here;
            let Some(&c) = self.buf.get(self.at) else {
                if !self.finished {
                    return Ok(Step::NeedMore);
                }
                return match self.state {
                    State::AfterRoot => Ok(Step::End),
                    State::Value if self.stack.is_empty() && self.opts.multiple => Ok(Step::End),
                    _ => Err(DataError::at(pos, "unexpected end of input")),
                };
            };
            if c >= 0x80 && !self.finished {
                // Only ever an error here; wait for the whole character so the message names it.
                let need = match c {
                    0xF0.. => 4,
                    0xE0.. => 3,
                    0xC0.. => 2,
                    _ => 1,
                };
                if self.buf.len() - self.at < need {
                    return Ok(Step::NeedMore);
                }
            }
            let object = self.stack.last().copied().unwrap_or(false);
            let closer = if object { b'}' } else { b']' };
            match self.state {
                State::AfterRoot if self.opts.multiple => self.state = State::Value,
                State::AfterRoot => return Err(DataError::at(pos, "unexpected text after the value")),
                State::Colon if c == b':' => {
                    self.advance(1);
                    self.state = State::Value;
                }
                State::Colon => return Err(self.expected(pos, "':'")),
                State::CommaOrEnd if c == b',' => {
                    self.advance(1);
                    self.state = if object { State::Key } else { State::Value };
                }
                State::CommaOrEnd if c == closer => return Ok(self.close(pos, object)),
                State::CommaOrEnd => return Err(self.expected(pos, if object { "',' or '}'" } else { "',' or ']'" })),
                State::FirstKeyOrEnd | State::Key if c == b'"' => {
                    return Ok(match self.string(pos)? {
                        None => Step::NeedMore,
                        Some(s) => {
                            self.state = State::Colon;
                            Step::Event(Event::Key(s), pos)
                        }
                    })
                }
                State::FirstKeyOrEnd if c == b'}' => return Ok(self.close(pos, true)),
                State::Key if c == b'}' => return Err(DataError::at(pos, "a trailing comma is not allowed")),
                State::FirstKeyOrEnd | State::Key => return Err(self.expected(pos, "a key in double quotes")),
                State::FirstValueOrEnd if c == b']' => return Ok(self.close(pos, false)),
                State::Value if c == b']' && !self.stack.is_empty() && !object => {
                    return Err(DataError::at(pos, "a trailing comma is not allowed"))
                }
                State::Value | State::FirstValueOrEnd => return self.value(c, pos),
            }
        }
    }

    fn after_value(&mut self) {
        self.state = if self.stack.is_empty() { State::AfterRoot } else { State::CommaOrEnd };
    }

    fn close(&mut self, pos: Pos, object: bool) -> Step {
        self.advance(1);
        self.stack.pop();
        self.after_value();
        Step::Event(if object { Event::EndObject } else { Event::EndArray }, pos)
    }

    fn value(&mut self, c: u8, pos: Pos) -> Result<Step, DataError> {
        let event = match c {
            b'{' | b'[' => {
                let max = self.opts.limits.max_depth;
                if self.stack.len() >= max {
                    return Err(DataError::at(pos, format!("nesting is deeper than the limit of {max}")));
                }
                self.advance(1);
                let object = c == b'{';
                self.stack.push(object);
                self.state = if object { State::FirstKeyOrEnd } else { State::FirstValueOrEnd };
                return Ok(Step::Event(if object { Event::StartObject } else { Event::StartArray }, pos));
            }
            b'"' => match self.string(pos)? {
                Some(s) => Event::String(s),
                None => return Ok(Step::NeedMore),
            },
            b'-' | b'0'..=b'9' => match self.number(pos)? {
                Some(e) => e,
                None => return Ok(Step::NeedMore),
            },
            b'a'..=b'z' | b'A'..=b'Z' => match self.word(pos)? {
                Some(e) => e,
                None => return Ok(Step::NeedMore),
            },
            _ => return Err(self.expected(pos, "a value")),
        };
        self.after_value();
        Ok(Step::Event(event, pos))
    }

    fn word(&mut self, pos: Pos) -> Result<Option<Event>, DataError> {
        let rest = &self.buf[self.at..];
        let n = rest.iter().position(|b| !(b.is_ascii_alphanumeric() || *b == b'_')).unwrap_or(rest.len());
        if n == rest.len() && n <= 20 && !self.finished {
            return Ok(None);
        }
        let event = match &rest[..n] {
            b"true" => Event::Bool(true),
            b"false" => Event::Bool(false),
            b"null" => Event::Null,
            w => {
                let w = String::from_utf8_lossy(&w[..w.len().min(20)]).into_owned();
                return Err(DataError::at(pos, format!("expected a value, found '{w}'")));
            }
        };
        self.advance(n);
        Ok(Some(event))
    }

    fn number(&mut self, pos: Pos) -> Result<Option<Event>, DataError> {
        let rest = &self.buf[self.at..];
        let n = rest.iter().position(|b| !matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'));
        let n = n.unwrap_or(rest.len());
        let max = self.opts.limits.max_string;
        if n > max {
            return Err(DataError::at(pos, format!("a number is longer than the limit of {max} bytes")));
        }
        if n == rest.len() && !self.finished {
            return Ok(None);
        }
        let text = std::str::from_utf8(&rest[..n]).unwrap_or("");
        let event = number_event(text)
            .ok_or_else(|| DataError::at(pos, format!("not a valid number: {}", super::tree::clip(text))))?;
        self.advance(n);
        Ok(Some(event))
    }

    fn string(&mut self, pos: Pos) -> Result<Option<String>, DataError> {
        let max = self.opts.limits.max_string;
        let start = self.at + 1;
        let mut i = self.at + self.scan.max(1);
        let mut escaped = self.scan_escaped;
        let end = loop {
            if i - start > max {
                self.scan = 0;
                return Err(DataError::at(pos, format!("a string is longer than the limit of {max} bytes")));
            }
            let Some(&b) = self.buf.get(i) else {
                if self.finished {
                    return Err(DataError::at(pos, "this string has no closing quote"));
                }
                self.scan = i - self.at;
                self.scan_escaped = escaped;
                return Ok(None);
            };
            match b {
                b'"' => break i,
                b'\\' => {
                    escaped = true;
                    i += 2;
                }
                0..=0x1F => {
                    return Err(DataError::at(self.pos_at(i), "a control character in a string must be escaped"))
                }
                _ => i += 1,
            }
        };
        self.scan = 0;
        self.scan_escaped = false;
        let raw = &self.buf[start..end];
        let text = match std::str::from_utf8(raw) {
            Ok(t) => t,
            Err(e) => return Err(DataError::at(self.pos_at(start + e.valid_up_to()), "this text is not valid UTF-8")),
        };
        let out = if escaped {
            unescape(text).map_err(|(k, m)| DataError::at(self.pos_at(start + k), m))?
        } else {
            text.to_string()
        };
        self.advance(end + 1 - self.at);
        Ok(Some(out))
    }
}

fn hex4(b: &[u8], i: usize) -> Option<u32> {
    let h = b.get(i..i + 4)?;
    let s = std::str::from_utf8(h).ok()?;
    if !h.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/// Decodes the escapes of a string's raw text; errors give the byte index of the escape.
fn unescape(t: &str) -> Result<String, (usize, String)> {
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let (mut i, mut run) = (0, 0);
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        out.push_str(&t[run..i]);
        let at = i;
        let four = || (at, "\\u needs four hex digits".to_string());
        let ch = match b.get(i + 1) {
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                let hi = hex4(b, i + 2).ok_or_else(four)?;
                i += 4;
                if (0xD800..0xDC00).contains(&hi) {
                    let lo = match (b.get(i + 2), b.get(i + 3)) {
                        (Some(b'\\'), Some(b'u')) => hex4(b, i + 4).ok_or_else(|| (i + 2, four().1))?,
                        _ => 0,
                    };
                    if !(0xDC00..0xE000).contains(&lo) {
                        return Err((at, format!("unpaired surrogate \\u{hi:04X}")));
                    }
                    i += 6;
                    char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))
                        .unwrap_or(char::REPLACEMENT_CHARACTER)
                } else if (0xDC00..0xE000).contains(&hi) {
                    return Err((at, format!("unpaired surrogate \\u{hi:04X}")));
                } else {
                    char::from_u32(hi).unwrap_or(char::REPLACEMENT_CHARACTER)
                }
            }
            _ => return Err((at, "unknown escape".to_string())),
        };
        i += 2;
        out.push(ch);
        run = i;
    }
    out.push_str(&t[run..]);
    Ok(out)
}

/// Whether `t` is a number in JSON syntax.
pub(crate) fn is_json_number(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize| {
        let s = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - s
    };
    if b.first() == Some(&b'-') {
        i += 1;
    }
    if b.get(i) == Some(&b'0') {
        i += 1;
    } else if digits(&mut i) == 0 {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        if digits(&mut i) == 0 {
            return false;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return false;
        }
    }
    i == b.len()
}

/// The event for a number's text: an int when it has no fraction or exponent and fits an `i64`, a float when
/// the `f64` is finite (and not zero from nonzero digits), else a bignum. `-0` is the float `-0.0`.
pub(crate) fn number_event(t: &str) -> Option<Event> {
    if !is_json_number(t) {
        return None;
    }
    if !t.bytes().any(|b| matches!(b, b'.' | b'e' | b'E')) {
        if t == "-0" {
            return Some(Event::Float(-0.0));
        }
        return Some(t.parse().map_or_else(|_| Event::BigNum(t.to_string()), Event::Int));
    }
    let f: f64 = t.parse().ok()?;
    let mantissa = t.split(['e', 'E']).next().unwrap_or("");
    let nonzero = mantissa.bytes().any(|b| (b'1'..=b'9').contains(&b));
    if !f.is_finite() || (f == 0.0 && nonzero) {
        Some(Event::BigNum(t.to_string()))
    } else {
        Some(Event::Float(f))
    }
}

/// What a text would be typed as when guessing types (XML's plain mapping, CSV's `infer`): `true` and `false`,
/// or a number in JSON's syntax; `None` when it stays a string.
pub(crate) fn infer_event(t: &str) -> Option<Event> {
    match t {
        "true" => Some(Event::Bool(true)),
        "false" => Some(Event::Bool(false)),
        _ => number_event(t),
    }
}

/// `s` as a JSON string, for messages.
pub(crate) fn quote_json(s: &str) -> String {
    let mut out = String::new();
    write_str(&mut out, s, false);
    out
}

pub(crate) fn write_str(out: &mut String, s: &str, ascii_only: bool) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if ascii_only && !c.is_ascii() => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{u:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn build(
    opts: &ReadOptions,
    mut more: impl FnMut(&mut JsonReader) -> Result<(), DataError>,
) -> Result<Document, DataError> {
    let mut r = JsonReader::new(opts);
    let mut doc = Document::empty();
    let mut stack: Vec<NodeId> = Vec::new();
    let mut key: Option<(Box<str>, Pos)> = None;
    if opts.multiple {
        stack.push(doc.alloc(Data::Array(Vec::new()), 0, Pos::start())?);
    }
    loop {
        let (event, pos) = match r.next()? {
            Step::NeedMore => {
                more(&mut r)?;
                continue;
            }
            Step::End => break,
            Step::Event(e, pos) => (e, pos),
        };
        let data = match event {
            Event::Key(k) => {
                key = Some((k.into_boxed_str(), pos));
                continue;
            }
            Event::EndObject | Event::EndArray => {
                stack.pop();
                continue;
            }
            Event::StartObject => Data::Object(Default::default()),
            Event::StartArray => Data::Array(Vec::new()),
            Event::Null => Data::Null,
            Event::Bool(b) => Data::Bool(b),
            Event::Int(i) => Data::Int(i),
            Event::Float(f) => Data::Float(f),
            Event::BigNum(t) => Data::BigNum(t.into_boxed_str()),
            Event::String(s) => Data::Str(s.into_boxed_str()),
            _ => return Err(DataError::at(pos, "the JSON reader gave an event JSON cannot hold")),
        };
        let max = opts.limits.max_nodes;
        if doc.node_count() >= max {
            return Err(DataError::at(pos, format!("the document has more nodes than the limit of {max}")));
        }
        let container = matches!(data, Data::Object(_) | Data::Array(_));
        let id = match stack.last() {
            None => doc.alloc(data, 0, pos)?,
            Some(&parent) => doc.add_child(parent, key.take(), data, pos, opts.duplicates)?,
        };
        if container {
            stack.push(id);
        }
    }
    Ok(doc)
}

struct Frame {
    id: NodeId,
    order: Option<Vec<usize>>,
    next: usize,
    len: usize,
    object: bool,
}

struct Out<'w> {
    text: String,
    sink: Option<&'w mut dyn std::io::Write>,
}

impl Out<'_> {
    fn flush(&mut self, all: bool) -> Result<(), DataError> {
        if let Some(w) = self.sink.as_mut() {
            if all || self.text.len() >= CHUNK {
                w.write_all(self.text.as_bytes())
                    .map_err(|e| DataError::io(format!("could not write the output: {e}")))?;
                self.text.clear();
            }
        }
        Ok(())
    }
}

pub(crate) fn newline(out: &mut String, o: &WriteOptions, depth: usize) {
    out.push('\n');
    if o.tabs {
        out.extend(std::iter::repeat_n('\t', depth));
    } else {
        out.extend(std::iter::repeat_n(' ', depth * o.indent));
    }
}

/// Writes one node's own text; an array or object with items is opened and pushed onto `stack`.
fn open(
    doc: &Document,
    id: NodeId,
    o: &WriteOptions,
    out: &mut String,
    stack: &mut Vec<Frame>,
) -> Result<(), DataError> {
    match doc.data(id).ok_or_else(|| DataError::plain(NO_NODE))? {
        Data::Dead | Data::Null => out.push_str("null"),
        Data::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Data::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Data::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Data::Float(_) => match o.non_finite {
            NonFinite::Null => out.push_str("null"),
            NonFinite::Error => {
                return Err(DataError::plain("JSON cannot hold NaN or infinity (NonFinite::Null writes null)"))
            }
        },
        Data::BigNum(t) => out.push_str(t),
        Data::Element(_) => {
            return Err(DataError::plain("an XML element cannot be written as JSON (to_plain turns it into an object)"))
        }
        Data::Comment(_) | Data::Cdata(_) | Data::Instruction(..) | Data::Doctype(_) => {
            let kind = doc.kind(id).map_or("xml", |k| k.name());
            return Err(DataError::plain(format!("a {kind} node cannot be written as JSON")));
        }
        Data::Str(s) => write_str(out, s, o.ascii_only),
        Data::Bytes(b) => write_str(out, &base64_encode(b), false),
        Data::Array(a) if a.is_empty() => out.push_str("[]"),
        Data::Object(ob) if ob.entries.is_empty() => out.push_str("{}"),
        Data::Array(a) => {
            out.push('[');
            stack.push(Frame { id, order: None, next: 0, len: a.len(), object: false });
        }
        Data::Object(ob) => {
            out.push('{');
            let order = o.sort_keys.then(|| {
                let mut ord: Vec<usize> = (0..ob.entries.len()).collect();
                ord.sort_by_key(|&i| &ob.entries[i].0);
                ord
            });
            stack.push(Frame { id, order, next: 0, len: ob.entries.len(), object: true });
        }
    }
    Ok(())
}

fn write_tree(doc: &Document, root: NodeId, o: &WriteOptions, out: &mut Out) -> Result<(), DataError> {
    let pretty = o.indent > 0 || o.tabs;
    let mut stack: Vec<Frame> = Vec::new();
    open(doc, root, o, &mut out.text, &mut stack)?;
    while let Some(top) = stack.last_mut() {
        if top.next == top.len {
            let object = top.object;
            stack.pop();
            if pretty {
                newline(&mut out.text, o, stack.len());
            }
            out.text.push(if object { '}' } else { ']' });
            out.flush(false)?;
            continue;
        }
        if top.next > 0 {
            out.text.push(',');
        }
        let i = top.order.as_ref().map_or(top.next, |ord| ord[top.next]);
        top.next += 1;
        let parent = top.id;
        if pretty {
            newline(&mut out.text, o, stack.len());
        }
        let child = match doc.data(parent) {
            Some(Data::Array(a)) => a[i],
            Some(Data::Object(ob)) => {
                let (k, c) = &ob.entries[i];
                write_str(&mut out.text, k, o.ascii_only);
                out.text.push_str(if pretty { ": " } else { ":" });
                *c
            }
            _ => return Err(DataError::plain(NO_NODE)),
        };
        open(doc, child, o, &mut out.text, &mut stack)?;
    }
    out.flush(true)
}

impl Document {
    /// Reads JSON text with the default [`ReadOptions`].
    ///
    /// ```
    /// use brightkiln::data::Document;
    ///
    /// let err = Document::parse_json("{\n  \"a\": 1,\n  \"b\" 2\n}").unwrap_err();
    /// assert_eq!(err.to_string(), "line 3, column 7: expected ':', found '2'");
    /// ```
    pub fn parse_json(text: &str) -> Result<Document, DataError> {
        Document::read_json(text.as_bytes(), &ReadOptions::default())
    }

    /// Reads JSON from bytes. The root is the value read (with [`ReadOptions::multiple`], an array of them).
    pub fn read_json(bytes: &[u8], opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_json_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_json_run(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<Document, DataError> {
        let mut chunks = bytes.chunks(CHUNK);
        build(opts, |r| {
            if runner.cancelled() {
                return Err(DataError::cancelled(Pos::default()));
            }
            match chunks.next() {
                Some(c) => r.feed(c)?,
                None => r.finish(),
            }
            Ok(())
        })
    }

    /// Reads JSON from a stream (a file, a socket) a piece at a time.
    pub fn read_json_from(src: impl std::io::Read, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_json_from_run(src, opts, &Runner::default())
    }

    pub(crate) fn read_json_from_run(
        mut src: impl std::io::Read,
        opts: &ReadOptions,
        runner: &Runner,
    ) -> Result<Document, DataError> {
        let mut chunk = vec![0u8; CHUNK];
        build(opts, |r| {
            if runner.cancelled() {
                return Err(DataError::cancelled(Pos::default()));
            }
            let n = loop {
                match src.read(&mut chunk) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(DataError::io(format!("could not read the input: {e}"))),
                }
            };
            if n == 0 {
                r.finish();
            } else {
                r.feed(&chunk[..n])?;
            }
            Ok(())
        })
    }

    /// Reads a JSON file.
    pub fn load_json(path: impl AsRef<Path>, opts: &ReadOptions) -> Result<Document, DataError> {
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        Document::read_json_from(file, opts)
    }

    /// The node as JSON text.
    ///
    /// Floats are written in their shortest form that reads back to the same bits, always with a `.` or an
    /// exponent (`1.0`, `1e300`) so they read back as floats; NaN and infinities follow
    /// [`WriteOptions::non_finite`]. Bytes are written as base64 strings (they read back as strings).
    ///
    /// ```
    /// use brightkiln::data::{Document, WriteOptions};
    ///
    /// let doc = Document::parse_json(r#"{"b": [1, 2.0], "a": {}}"#).unwrap();
    /// let pretty = WriteOptions { sort_keys: true, ..WriteOptions::pretty() };
    /// assert_eq!(doc.to_json(doc.root(), &pretty).unwrap(), "{\n  \"a\": {},\n  \"b\": [\n    1,\n    2.0\n  ]\n}");
    /// ```
    pub fn to_json(&self, id: NodeId, opts: &WriteOptions) -> Result<String, DataError> {
        let mut out = Out { text: String::new(), sink: None };
        write_tree(self, id, opts, &mut out)?;
        Ok(out.text)
    }

    /// Writes the node as JSON to a stream, a piece at a time.
    pub fn write_json(&self, id: NodeId, mut dest: impl std::io::Write, opts: &WriteOptions) -> Result<(), DataError> {
        let mut out = Out { text: String::new(), sink: Some(&mut dest) };
        write_tree(self, id, opts, &mut out)?;
        dest.flush().map_err(|e| DataError::io(format!("could not write the output: {e}")))
    }

    /// Writes the whole document as a JSON file, ending with a newline.
    pub fn save_json(&self, path: impl AsRef<Path>, opts: &WriteOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let file = std::fs::File::create(path)
            .map_err(|e| DataError::plain(format!("could not create {}: {e}", path.display())))?;
        let mut w = std::io::BufWriter::new(file);
        self.write_json(self.root(), &mut w, opts)?;
        std::io::Write::write_all(&mut w, b"\n")
            .and_then(|_| std::io::Write::flush(&mut w))
            .map_err(|e| DataError::io(format!("could not write {}: {e}", path.display())))
    }
}
