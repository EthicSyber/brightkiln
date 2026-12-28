//! XML: a pull reader, reading into the value tree, writing, namespaces, and plain objects for mapping.

use super::base64::base64_encode;
use super::error::{DataError, Pos};
use super::events::Attrs;
use super::json::Step;
use super::namespace::{foreign_attr_namespace, is_html_attr_name, HtmlNamespace, XLINK_NS};
use super::tree::{Attr, Data, Document, Elem, NodeId, Value, NO_NODE};
use super::{NonFinite, ReadOptions, WriteOptions};
use crate::imaging::Runner;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

const CHUNK: usize = 64 * 1024;
/// The namespace the `xml` prefix is always bound to.
pub(crate) const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
/// The namespace of `xmlns` declarations themselves.
pub(crate) const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";
/// Attributes per element beyond which duplicates are found through a set.
const ATTR_SET_FROM: usize = 16;

impl XmlEvent {
    /// The same event as an [`Event`](super::Event), the one event type every format shares: `Start` becomes
    /// `StartElement` (attribute positions dropped), `End` becomes `EndElement`, `Text` becomes `String`.
    pub fn into_event(self) -> super::Event {
        use super::Event;
        match self {
            XmlEvent::Start { name, attrs } => {
                Event::StartElement { name, attrs: attrs.into_iter().map(|a| (a.name, a.value)).collect() }
            }
            XmlEvent::End { .. } => Event::EndElement,
            XmlEvent::Text(t) => Event::String(t),
            XmlEvent::CData(t) => Event::CData(t),
            XmlEvent::Comment(t) => Event::Comment(t),
            XmlEvent::Instruction { target, data } => Event::Instruction { target, data },
            XmlEvent::Doctype(t) => Event::Doctype(t),
        }
    }
}

/// One thing an [`XmlReader`] found.
#[derive(Clone, Debug, PartialEq)]
pub enum XmlEvent {
    /// An element's start tag. An empty element (`<a/>`) gives `Start` then `End`.
    Start {
        /// The element's name, prefix included.
        name: String,
        /// Its attributes, in order.
        attrs: Vec<XmlAttr>,
    },
    /// An element's end.
    End {
        /// The element's name (the same as its start's).
        name: String,
    },
    /// A whole run of character data between markup, with entities decoded and line ends as `\n`. Never split by
    /// how the input was fed. With [`XmlOptions::cdata`](super::XmlOptions::cdata) off, CDATA sections are part of it; dropped comments and
    /// instructions (see [`XmlOptions`](super::XmlOptions)) do not end it.
    Text(String),
    /// A CDATA section's text (with [`XmlOptions::cdata`](super::XmlOptions::cdata) on).
    CData(String),
    /// A comment's text (with [`XmlOptions::comments`](super::XmlOptions::comments) on).
    Comment(String),
    /// A processing instruction (`<?target data?>`); the XML declaration is checked, not reported.
    Instruction {
        /// The instruction's target name.
        target: String,
        /// Everything after the target and its whitespace.
        data: String,
    },
    /// A DOCTYPE's raw text, as between `<!DOCTYPE ` and `>`.
    Doctype(String),
}

/// An attribute of an [`XmlEvent::Start`], its value decoded, with where its name starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XmlAttr {
    /// The attribute's name as written, prefix included.
    pub name: String,
    /// The value with references decoded (`&amp;` is `&`).
    pub value: String,
    /// Where the name starts.
    pub pos: Pos,
}

pub(crate) fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

pub(crate) fn is_xml_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn is_name_start(c: char) -> bool {
    matches!(c, ':' | 'A'..='Z' | '_' | 'a'..='z'
        | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}'
        | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// Whether `name` is an XML name.
pub(crate) fn is_xml_name(name: &str) -> bool {
    let mut cs = name.chars();
    cs.next().is_some_and(is_name_start) && cs.all(is_name_char)
}

/// Whether a name fits namespaces: at most one `:`, with something on both sides.
fn is_qname(name: &str) -> bool {
    match name.split_once(':') {
        None => true,
        Some((p, l)) => !p.is_empty() && !l.is_empty() && !l.contains(':'),
    }
}

fn describe(c: Option<char>) -> String {
    match c {
        None => "the end".to_string(),
        Some(c) if c.is_control() => format!("U+{:04X}", c as u32),
        Some(c) => format!("'{c}'"),
    }
}

pub(crate) fn quoted(t: &str) -> String {
    super::json::quote_json(super::tree::clip(t))
}

/// Checks the XML parts of a value built in code (names, attributes, instruction targets).
pub(crate) fn check_value(value: &Value) -> Result<(), DataError> {
    match value {
        Value::Element { name, attrs, .. } => {
            if !is_xml_name(name) {
                return Err(DataError::plain(format!("{} is not a valid XML name", quoted(name))));
            }
            let mut seen = HashSet::new();
            for (n, _) in attrs {
                if !is_xml_name(n) {
                    return Err(DataError::plain(format!("{} is not a valid XML name", quoted(n))));
                }
                if !seen.insert(n.as_str()) {
                    return Err(DataError::plain(format!("duplicate attribute {}", quoted(n))));
                }
            }
            Ok(())
        }
        Value::Instruction { target, .. } if !is_xml_name(target) || target.eq_ignore_ascii_case("xml") => {
            Err(DataError::plain(format!("{} is not a valid instruction target", quoted(target))))
        }
        _ => Ok(()),
    }
}

/// A walk through text that keeps its position.
struct Cur<'s> {
    s: &'s str,
    i: usize,
    pos: Pos,
    /// What the end of `s` is called in messages.
    end: &'static str,
}

impl<'s> Cur<'s> {
    fn new(s: &'s str, pos: Pos) -> Cur<'s> {
        Cur { s, i: 0, pos, end: "the end" }
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn rest(&self) -> &'s str {
        &self.s[self.i..]
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        self.pos.offset += c.len_utf8() as u64;
        if c == '\n' {
            self.pos.line += 1;
            self.pos.column = 1;
        } else {
            self.pos.column += 1;
        }
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let yes = self.peek() == Some(c);
        if yes {
            self.bump();
        }
        yes
    }

    fn skip_ws(&mut self) -> bool {
        let mut any = false;
        while self.peek().is_some_and(is_xml_ws) {
            self.bump();
            any = true;
        }
        any
    }

    fn name(&mut self) -> Option<&'s str> {
        let start = self.i;
        if !self.peek().is_some_and(is_name_start) {
            return None;
        }
        self.bump();
        while self.peek().is_some_and(is_name_char) {
            self.bump();
        }
        Some(&self.s[start..self.i])
    }

    fn expected(&self, what: &str) -> DataError {
        let found = match self.peek() {
            None => self.end.to_string(),
            c => describe(c),
        };
        DataError::at(self.pos, format!("expected {what}, found {found}"))
    }
}

/// Decodes character data up to `stop` (or the end): entities, line ends, and (in attributes) whitespace.
fn decode(out: &mut String, cur: &mut Cur, stop: Option<char>, attr: bool) -> Result<(), DataError> {
    while let Some(c) = cur.peek() {
        if Some(c) == stop {
            break;
        }
        let pos = cur.pos;
        match c {
            '&' => {
                cur.bump();
                let body_len = cur.rest().find(';').filter(|&n| n <= 40);
                let bad = || DataError::at(pos, "an '&' must start an entity like &amp; or &#38;");
                let Some(n) = body_len else { return Err(bad()) };
                let body = &cur.rest()[..n];
                let ch = if let Some(num) = body.strip_prefix('#') {
                    let code = match num.strip_prefix('x') {
                        Some(h) if !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()) => {
                            u32::from_str_radix(h, 16).ok()
                        }
                        Some(_) => return Err(bad()),
                        None if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => num.parse().ok(),
                        None => return Err(bad()),
                    };
                    match code.and_then(char::from_u32).filter(|&c| is_xml_char(c)) {
                        Some(c) => c,
                        None => return Err(DataError::at(pos, format!("&{body}; is not a character allowed in XML"))),
                    }
                } else {
                    match body {
                        "lt" => '<',
                        "gt" => '>',
                        "amp" => '&',
                        "apos" => '\'',
                        "quot" => '"',
                        b if is_xml_name(b) => return Err(DataError::at(pos, format!("undefined entity &{b};"))),
                        _ => return Err(bad()),
                    }
                };
                for _ in 0..n + 1 {
                    cur.bump();
                }
                out.push(ch);
            }
            '<' if attr => return Err(DataError::at(pos, "'<' is not allowed in an attribute value")),
            '\r' => {
                cur.bump();
                cur.eat('\n');
                out.push(if attr { ' ' } else { '\n' });
            }
            '\n' | '\t' if attr => {
                cur.bump();
                out.push(' ');
            }
            ']' if !attr && cur.rest().starts_with("]]>") => {
                return Err(DataError::at(pos, "\"]]>\" is not allowed in text"))
            }
            c if !is_xml_char(c) => {
                return Err(DataError::at(pos, format!("U+{:04X} is not allowed in XML", c as u32)));
            }
            c => {
                cur.bump();
                out.push(c);
            }
        }
    }
    Ok(())
}

/// Checks raw text (comments, CDATA, instructions, DOCTYPE) and turns its line ends into `\n`.
fn raw_text(cur: &mut Cur) -> Result<String, DataError> {
    let mut out = String::with_capacity(cur.rest().len());
    while let Some(c) = cur.peek() {
        let pos = cur.pos;
        cur.bump();
        match c {
            '\r' => {
                cur.eat('\n');
                out.push('\n');
            }
            c if !is_xml_char(c) => {
                return Err(DataError::at(pos, format!("U+{:04X} is not allowed in XML", c as u32)));
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

fn find_bytes(hay: &[u8], pat: &[u8]) -> Option<usize> {
    if pat.len() == 1 {
        return hay.iter().position(|&b| b == pat[0]);
    }
    hay.windows(pat.len()).position(|w| w == pat)
}

#[derive(Clone, Copy, Debug, Default)]
struct DoctypeScan {
    quote: u8,
    depth: u32,
    comment: bool,
}

/// An XML pull reader in the shape of [`JsonReader`](super::JsonReader): input is pushed in with
/// [`feed`](XmlReader::feed) (any split, even inside a tag or a character) and [`XmlEvent`]s are pulled out with
/// [`next`](XmlReader::next). Events and errors are the same however the input was split. Memory is bounded by the
/// largest tag or text run, itself capped by [`Limits::max_string`](super::Limits).
///
/// The reader checks that the input is well-formed XML 1.x in UTF-8: one root element, matching tags, unique
/// attributes, valid names and characters, and (with [`XmlOptions::namespaces`](super::XmlOptions::namespaces)) declared prefixes. The five
/// predefined entities and character references are decoded; any other entity is an error, even one the DOCTYPE
/// declares, so entities are never expanded. After an error every call returns that error again.
///
/// ```
/// use brightkiln::data::{ReadOptions, Step, XmlEvent, XmlReader};
///
/// let mut r = XmlReader::new(&ReadOptions::default());
/// r.feed(b"<a x='1'>fish &amp; ch").unwrap();
/// r.feed(b"ips<b/></a>").unwrap();
/// r.finish();
/// let mut events = Vec::new();
/// while let Step::Event(e, _) = r.next().unwrap() {
///     events.push(e);
/// }
/// assert!(matches!(&events[0], XmlEvent::Start { name, attrs } if name == "a" && attrs[0].value == "1"));
/// assert_eq!(events[1], XmlEvent::Text("fish & chips".into()));
/// assert_eq!(events.len(), 5); // Start a, Text, Start b, End b, End a
/// ```
#[derive(Debug)]
pub struct XmlReader {
    opts: ReadOptions,
    buf: Vec<u8>,
    at: usize,
    finished: bool,
    here: Pos,
    fed: u64,
    started: bool,
    /// Open elements' names.
    stack: Vec<Box<str>>,
    /// Declared namespace prefixes in scope, and where each open element's declarations start.
    prefixes: Vec<Box<str>>,
    marks: Vec<usize>,
    seen_root: bool,
    root_done: bool,
    seen_doctype: bool,
    /// A run of text not reported yet: its text, where it starts, and how many input bytes it took.
    pending: Option<(String, Pos)>,
    pending_raw: usize,
    /// How far the search for the current construct's end got (from `at`), and its quote or DOCTYPE state there.
    scan: usize,
    scan_q: u8,
    dt: DoctypeScan,
    queued: Option<(XmlEvent, Pos)>,
    failed: Option<DataError>,
}

enum Markup {
    End,
    Instruction,
    Comment,
    CData,
    Doctype,
    Start,
}

impl XmlReader {
    /// A reader with nothing fed yet.
    pub fn new(opts: &ReadOptions) -> XmlReader {
        XmlReader {
            opts: *opts,
            buf: Vec::new(),
            at: 0,
            finished: false,
            here: Pos::start(),
            fed: 0,
            started: false,
            stack: Vec::new(),
            prefixes: Vec::new(),
            marks: Vec::new(),
            seen_root: false,
            root_done: false,
            seen_doctype: false,
            pending: None,
            pending_raw: 0,
            scan: 0,
            scan_q: 0,
            dt: DoctypeScan::default(),
            queued: None,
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

    /// How many elements are open.
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Where the reader is: the first byte it has not used.
    pub fn position(&self) -> Pos {
        self.here
    }

    /// The next event, [`Step::NeedMore`] or [`Step::End`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Step<XmlEvent>, DataError> {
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
        self.scan = 0;
        self.scan_q = 0;
        self.dt = DoctypeScan::default();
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

    /// Bytes `from..to` of the buffer as text, with a position for each part.
    fn text(&self, from: usize, to: usize) -> Result<Cur<'_>, DataError> {
        match std::str::from_utf8(&self.buf[from..to]) {
            Ok(s) => Ok(Cur::new(s, self.pos_at(from))),
            Err(e) => Err(DataError::at(self.pos_at(from + e.valid_up_to()), "invalid UTF-8")),
        }
    }

    fn too_long(&self, what: &str, pos: Pos) -> DataError {
        DataError::at(pos, format!("{what} is longer than the limit of {} bytes", self.opts.limits.max_string))
    }

    fn eof(&self) -> DataError {
        DataError::at(self.pos_at(self.buf.len()), "unexpected end of input")
    }

    /// Finds `pat` at or after byte `from` of the construct at `at`; its content (from `from`) plus `base` bytes
    /// must stay within the string limit. `None`: feed more.
    fn find(&mut self, from: usize, pat: &[u8], base: usize, start: Pos) -> Result<Option<usize>, DataError> {
        let max = self.opts.limits.max_string;
        let begin = self.at + from.max(self.scan);
        if let Some(k) = find_bytes(&self.buf[begin..], pat) {
            let end = begin + k;
            if base.saturating_add(end - self.at - from) > max {
                return Err(self.too_long("text", start));
            }
            return Ok(Some(end));
        }
        let len = self.buf.len() - self.at;
        let seen = len.saturating_sub(pat.len() - 1).max(from);
        self.scan = seen;
        if base.saturating_add(seen - from) > max {
            return Err(self.too_long("text", start));
        }
        if self.finished {
            return Err(self.eof());
        }
        Ok(None)
    }

    /// Finds the `>` ending a start tag, outside quoted values.
    fn find_tag_end(&mut self, pos: Pos) -> Result<Option<usize>, DataError> {
        let max = self.opts.limits.max_string;
        let mut i = self.at + self.scan.max(1);
        let mut q = self.scan_q;
        while i < self.buf.len() {
            let b = self.buf[i];
            if q != 0 {
                if b == q {
                    q = 0;
                }
            } else if b == b'"' || b == b'\'' {
                q = b;
            } else if b == b'>' {
                if i - self.at > max {
                    return Err(self.too_long("a tag", pos));
                }
                return Ok(Some(i));
            }
            i += 1;
        }
        self.scan = i - self.at;
        self.scan_q = q;
        if self.scan > max {
            return Err(self.too_long("a tag", pos));
        }
        if self.finished {
            return Err(self.eof());
        }
        Ok(None)
    }

    /// Finds the `>` ending a DOCTYPE, past quoted strings, its internal subset and comments in it.
    fn find_doctype_end(&mut self, pos: Pos) -> Result<Option<usize>, DataError> {
        let max = self.opts.limits.max_string;
        let len = self.buf.len();
        // Stop short of the end while more may come, so no marker is cut in two.
        let safe = if self.finished { len } else { len.saturating_sub(3) };
        let mut i = self.at + self.scan.max(9);
        let mut s = self.dt;
        while i < safe {
            let b = self.buf[i];
            if s.comment {
                if self.buf[i..].starts_with(b"-->") {
                    s.comment = false;
                    i += 3;
                    continue;
                }
            } else if s.quote != 0 {
                if b == s.quote {
                    s.quote = 0;
                }
            } else if s.depth > 0 && self.buf[i..].starts_with(b"<!--") {
                s.comment = true;
                i += 4;
                continue;
            } else {
                match b {
                    b'"' | b'\'' => s.quote = b,
                    b'[' => s.depth += 1,
                    b']' => s.depth = s.depth.saturating_sub(1),
                    b'>' if s.depth == 0 => {
                        if i - self.at - 9 > max {
                            return Err(self.too_long("text", pos));
                        }
                        return Ok(Some(i));
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        self.scan = (i - self.at).max(9);
        self.dt = s;
        if self.scan - 9 > max {
            return Err(self.too_long("text", pos));
        }
        if self.finished {
            return Err(self.eof());
        }
        Ok(None)
    }

    fn take_pending(&mut self) -> Option<Step<XmlEvent>> {
        let (text, pos) = self.pending.take()?;
        self.pending_raw = 0;
        let x = &self.opts.xml;
        let text = if x.trim { text.trim_matches(is_xml_ws).to_string() } else { text };
        if text.is_empty() || (!x.whitespace && text.chars().all(is_xml_ws)) {
            return None;
        }
        Some(Step::Event(XmlEvent::Text(text), pos))
    }

    fn add_pending(&mut self, text: &str, raw: usize, pos: Pos) {
        self.pending_raw += raw;
        match &mut self.pending {
            Some((t, _)) => t.push_str(text),
            None => self.pending = Some((text.to_string(), pos)),
        }
    }

    /// The BOM, a UTF-16 mark, and the XML declaration. `Some`: feed more.
    fn start(&mut self) -> Result<Option<Step<XmlEvent>>, DataError> {
        let rest = &self.buf[self.at..];
        if rest.len() < 9 && !self.finished {
            return Ok(Some(Step::NeedMore));
        }
        if rest.starts_with(&[0xFF, 0xFE]) || rest.starts_with(&[0xFE, 0xFF]) {
            return Err(DataError::at(
                Pos::start(),
                "only UTF-8 is supported (the input starts with a UTF-16 byte order mark)",
            ));
        }
        if rest.starts_with(&[0xEF, 0xBB, 0xBF]) {
            self.at += 3;
            self.here.offset += 3;
        }
        let rest = &self.buf[self.at..];
        if rest.starts_with(b"<?xml") && rest.get(5).is_some_and(|&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
            let pos = self.here;
            let Some(end) = self.find(5, b"?>", 0, pos)? else { return Ok(Some(Step::NeedMore)) };
            self.declaration(end)?;
            self.advance(end + 2 - self.at);
        }
        self.started = true;
        Ok(None)
    }

    fn declaration(&self, end: usize) -> Result<(), DataError> {
        let mut cur = self.text(self.at + 5, end)?;
        cur.end = "'?>'";
        let mut seen = Vec::new();
        loop {
            let ws = cur.skip_ws();
            if cur.peek().is_none() {
                break;
            }
            if !ws {
                return Err(cur.expected("whitespace"));
            }
            let pos = cur.pos;
            let Some(name) = cur.name() else { return Err(cur.expected("version, encoding or standalone")) };
            cur.skip_ws();
            if !cur.eat('=') {
                return Err(cur.expected("'='"));
            }
            cur.skip_ws();
            let q = match cur.peek() {
                Some(q @ ('"' | '\'')) => q,
                c => return Err(DataError::at(cur.pos, format!("expected a quoted value, found {}", describe(c)))),
            };
            cur.bump();
            let vstart = cur.i;
            while cur.peek().is_some_and(|c| c != q) {
                cur.bump();
            }
            let value = &cur.s[vstart..cur.i];
            if !cur.eat(q) {
                return Err(cur.expected("the closing quote"));
            }
            let order = ["version", "encoding", "standalone"];
            let Some(k) = order.iter().position(|&n| n == name) else {
                return Err(DataError::at(pos, format!("unknown setting {} in the XML declaration", quoted(name))));
            };
            if seen.last().is_some_and(|&l| l >= k) || (k > 0 && seen.is_empty()) {
                return Err(DataError::at(pos, "the XML declaration must give version, encoding, standalone in order"));
            }
            seen.push(k);
            let ok = match k {
                0 => value.strip_prefix("1.").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())),
                1 => value.eq_ignore_ascii_case("utf-8") || value.eq_ignore_ascii_case("utf8"),
                _ => value == "yes" || value == "no",
            };
            if !ok {
                let msg = match k {
                    0 => format!("unsupported XML version {}", quoted(value)),
                    1 => format!("only UTF-8 is supported, not {}", quoted(value)),
                    _ => format!("standalone must be \"yes\" or \"no\", not {}", quoted(value)),
                };
                return Err(DataError::at(pos, msg));
            }
        }
        if seen.is_empty() {
            return Err(DataError::at(self.here, "the XML declaration needs a version"));
        }
        Ok(())
    }

    fn step(&mut self) -> Result<Step<XmlEvent>, DataError> {
        if let Some((e, p)) = self.queued.take() {
            return Ok(Step::Event(e, p));
        }
        if !self.started {
            if let Some(step) = self.start()? {
                return Ok(step);
            }
        }
        loop {
            if self.stack.is_empty() {
                while let Some(&b) = self.buf.get(self.at) {
                    if !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                        break;
                    }
                    self.advance(1);
                }
                let pos = self.here;
                match self.buf.get(self.at) {
                    None if !self.finished => return Ok(Step::NeedMore),
                    None if self.root_done => return Ok(Step::End),
                    None if self.seen_root => return Err(self.eof()),
                    None => return Err(DataError::at(pos, "the document has no root element")),
                    Some(b'<') => {}
                    Some(_) => return Err(DataError::at(pos, "text is not allowed outside the root element")),
                }
            } else if self.buf.get(self.at) != Some(&b'<') {
                // Character data up to the next markup.
                let pos = self.here;
                let run_pos = self.pending.as_ref().map_or(pos, |p| p.1);
                let max = self.opts.limits.max_string;
                let begin = self.at + self.scan;
                let end = match find_bytes(&self.buf[begin..], b"<") {
                    Some(k) => begin + k,
                    None => {
                        self.scan = self.buf.len() - self.at;
                        if self.pending_raw.saturating_add(self.scan) > max {
                            return Err(self.too_long("text", run_pos));
                        }
                        if self.finished {
                            return Err(self.eof());
                        }
                        return Ok(Step::NeedMore);
                    }
                };
                let raw = end - self.at;
                if self.pending_raw.saturating_add(raw) > max {
                    return Err(self.too_long("text", run_pos));
                }
                let mut text = String::with_capacity(raw);
                let mut cur = self.text(self.at, end)?;
                decode(&mut text, &mut cur, None, false)?;
                self.advance(raw);
                self.add_pending(&text, raw, pos);
                continue;
            }
            let pos = self.here;
            let rest = &self.buf[self.at..];
            let kind = match rest.get(1) {
                None if !self.finished => return Ok(Step::NeedMore),
                None => return Err(self.eof()),
                Some(b'/') => Markup::End,
                Some(b'?') => Markup::Instruction,
                Some(b'!') => {
                    let opts: [(&[u8], Markup); 3] =
                        [(b"<!--", Markup::Comment), (b"<![CDATA[", Markup::CData), (b"<!DOCTYPE", Markup::Doctype)];
                    match opts.into_iter().find(|(m, _)| rest.starts_with(m)) {
                        Some((_, k)) => k,
                        None if !self.finished && opts_prefix(rest) => return Ok(Step::NeedMore),
                        None => {
                            let msg = "expected a comment, a CDATA section or a DOCTYPE after '<!'";
                            return Err(DataError::at(pos, msg));
                        }
                    }
                }
                Some(_) => Markup::Start,
            };
            let x = self.opts.xml;
            let merges = match kind {
                Markup::Comment => !x.comments,
                Markup::Instruction => !x.instructions,
                Markup::CData => !x.cdata && !self.stack.is_empty(),
                _ => false,
            };
            if !merges && self.pending.is_some() {
                if let Some(step) = self.take_pending() {
                    return Ok(step);
                }
                continue;
            }
            match kind {
                Markup::Comment => {
                    let Some(end) = self.find(4, b"-->", 0, pos)? else { return Ok(Step::NeedMore) };
                    let mut cur = self.text(self.at + 4, end)?;
                    if let Some(k) = cur.s.find("--").or_else(|| cur.s.ends_with('-').then(|| cur.s.len() - 1)) {
                        let at = self.pos_at(self.at + 4 + k);
                        return Err(DataError::at(at, "\"--\" is not allowed inside a comment"));
                    }
                    let text = raw_text(&mut cur)?;
                    self.advance(end + 3 - self.at);
                    if x.comments {
                        return Ok(Step::Event(XmlEvent::Comment(text), pos));
                    }
                }
                Markup::CData => {
                    if self.stack.is_empty() {
                        return Err(DataError::at(pos, "a CDATA section is only allowed inside an element"));
                    }
                    let (base, start) = match &self.pending {
                        Some((_, p)) if merges => (self.pending_raw, *p),
                        _ => (0, pos),
                    };
                    let Some(end) = self.find(9, b"]]>", base, start)? else { return Ok(Step::NeedMore) };
                    let text = raw_text(&mut self.text(self.at + 9, end)?)?;
                    let raw = end + 3 - self.at;
                    self.advance(raw);
                    if !merges {
                        return Ok(Step::Event(XmlEvent::CData(text), pos));
                    }
                    self.add_pending(&text, raw, pos);
                }
                Markup::Instruction => {
                    let Some(end) = self.find(2, b"?>", 0, pos)? else { return Ok(Step::NeedMore) };
                    let mut cur = self.text(self.at + 2, end)?;
                    cur.end = "'?>'";
                    let target = match cur.name() {
                        Some(t) => t,
                        None => return Err(cur.expected("an instruction target")),
                    };
                    if target.eq_ignore_ascii_case("xml") {
                        return Err(DataError::at(pos, "an XML declaration is only allowed at the very start"));
                    }
                    if x.namespaces && target.contains(':') {
                        return Err(DataError::at(
                            pos,
                            format!("{} is not a valid instruction target", quoted(target)),
                        ));
                    }
                    if !cur.skip_ws() && cur.peek().is_some() {
                        return Err(cur.expected("whitespace after the instruction target"));
                    }
                    let target = target.to_string();
                    let data = raw_text(&mut cur)?;
                    self.advance(end + 2 - self.at);
                    if x.instructions {
                        return Ok(Step::Event(XmlEvent::Instruction { target, data }, pos));
                    }
                }
                Markup::Doctype => {
                    if !self.stack.is_empty() || self.seen_root {
                        return Err(DataError::at(pos, "a DOCTYPE must come before the root element"));
                    }
                    if self.seen_doctype {
                        return Err(DataError::at(pos, "only one DOCTYPE is allowed"));
                    }
                    let Some(end) = self.find_doctype_end(pos)? else { return Ok(Step::NeedMore) };
                    let mut cur = self.text(self.at + 9, end)?;
                    cur.end = "'>'";
                    if !cur.skip_ws() {
                        return Err(cur.expected("whitespace after DOCTYPE"));
                    }
                    let mut body = Cur::new(cur.rest(), cur.pos);
                    if cur.name().is_none() {
                        return Err(cur.expected("the root element's name"));
                    }
                    let text = raw_text(&mut body)?;
                    let text = text.trim_end_matches(is_xml_ws).to_string();
                    self.seen_doctype = true;
                    self.advance(end + 1 - self.at);
                    return Ok(Step::Event(XmlEvent::Doctype(text), pos));
                }
                Markup::End => {
                    let Some(end) = self.find(2, b">", 0, pos)? else { return Ok(Step::NeedMore) };
                    let mut cur = self.text(self.at + 2, end)?;
                    cur.end = "'>'";
                    let Some(name) = cur.name() else { return Err(cur.expected("an element name")) };
                    cur.skip_ws();
                    if cur.peek().is_some() {
                        return Err(cur.expected("'>'"));
                    }
                    let Some(open) = self.stack.last() else {
                        return Err(DataError::at(pos, format!("unexpected end tag </{name}>")));
                    };
                    if **open != *name {
                        return Err(DataError::at(pos, format!("expected </{open}>, found </{name}>")));
                    }
                    let name = name.to_string();
                    self.close();
                    self.advance(end + 1 - self.at);
                    return Ok(Step::Event(XmlEvent::End { name }, pos));
                }
                Markup::Start => {
                    let Some(end) = self.find_tag_end(pos)? else { return Ok(Step::NeedMore) };
                    let (name, attrs, empty) = self.start_tag(end, pos)?;
                    self.advance(end + 1 - self.at);
                    if empty {
                        self.close();
                        self.queued = Some((XmlEvent::End { name: name.clone() }, pos));
                    }
                    return Ok(Step::Event(XmlEvent::Start { name, attrs }, pos));
                }
            }
        }
    }

    /// Ends the innermost element (pushed by `start_tag`).
    fn close(&mut self) {
        self.stack.pop();
        if let Some(m) = self.marks.pop() {
            self.prefixes.truncate(m);
        }
        if self.stack.is_empty() {
            self.root_done = true;
        }
    }

    fn start_tag(&mut self, end: usize, pos: Pos) -> Result<(String, Vec<XmlAttr>, bool), DataError> {
        let x = self.opts.xml;
        let mut cur = self.text(self.at + 1, end)?;
        cur.end = "'>'";
        let Some(name) = cur.name() else { return Err(cur.expected("an element name")) };
        let mut attrs: Vec<XmlAttr> = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        let mut set: HashSet<&str> = HashSet::new();
        let mut empty = false;
        loop {
            let ws = cur.skip_ws();
            match cur.peek() {
                None => break,
                Some('/') => {
                    cur.bump();
                    if cur.peek().is_some() {
                        return Err(cur.expected("'>' after '/'"));
                    }
                    empty = true;
                    break;
                }
                Some(_) if !ws => return Err(cur.expected("whitespace, '>' or '/>'")),
                Some(_) => {}
            }
            let apos = cur.pos;
            let Some(aname) = cur.name() else { return Err(cur.expected("an attribute name")) };
            cur.skip_ws();
            if !cur.eat('=') {
                return Err(cur.expected("'=' after the attribute name"));
            }
            cur.skip_ws();
            let q = match cur.peek() {
                Some(q @ ('"' | '\'')) => q,
                c => {
                    let msg = format!("expected a quoted attribute value, found {}", describe(c));
                    return Err(DataError::at(cur.pos, msg));
                }
            };
            cur.bump();
            let mut value = String::new();
            decode(&mut value, &mut cur, Some(q), true)?;
            if !cur.eat(q) {
                return Err(cur.expected("the closing quote"));
            }
            let dup = if names.len() < ATTR_SET_FROM {
                names.contains(&aname)
            } else {
                if set.is_empty() {
                    set.extend(names.iter().copied());
                }
                !set.insert(aname)
            };
            if dup {
                return Err(DataError::at(apos, format!("duplicate attribute {}", quoted(aname))));
            }
            names.push(aname);
            attrs.push(XmlAttr { name: aname.to_string(), value, pos: apos });
        }
        let name = name.to_string();
        let max = self.opts.limits.max_depth;
        if self.stack.len() >= max {
            return Err(DataError::at(pos, format!("nesting is deeper than the limit of {max}")));
        }
        if self.stack.is_empty() {
            if self.root_done {
                return Err(DataError::at(pos, "a document has only one root element"));
            }
            self.seen_root = true;
        }
        let name_pos = Pos { column: pos.column + 1, offset: pos.offset + 1, ..pos };
        self.marks.push(self.prefixes.len());
        if x.namespaces {
            for a in &attrs {
                if !is_qname(&a.name) {
                    return Err(DataError::at(a.pos, format!("{} is not a valid namespaced name", quoted(&a.name))));
                }
                if let Some(p) = a.name.strip_prefix("xmlns:") {
                    if p == "xmlns" || (p == "xml" && a.value != XML_NS) {
                        return Err(DataError::at(a.pos, format!("the prefix {} cannot be declared", quoted(p))));
                    }
                    if a.value.is_empty() {
                        return Err(DataError::at(
                            a.pos,
                            format!("the namespace prefix {} cannot be bound to an empty name", quoted(p)),
                        ));
                    }
                    self.prefixes.push(p.into());
                }
            }
            let declared = |prefixes: &[Box<str>], n: &str| match n.split_once(':') {
                None => true,
                Some(("xml" | "xmlns", _)) => true,
                Some((p, _)) => prefixes.iter().any(|d| &**d == p),
            };
            let check_name = |n: &str, at: Pos| -> Result<(), DataError> {
                if !is_qname(n) {
                    return Err(DataError::at(at, format!("{} is not a valid namespaced name", quoted(n))));
                }
                if !declared(&self.prefixes, n) {
                    let p = n.split_once(':').map_or("", |s| s.0);
                    return Err(DataError::at(at, format!("undeclared namespace prefix {}", quoted(p))));
                }
                Ok(())
            };
            if name.starts_with("xmlns:") {
                return Err(DataError::at(name_pos, "an element name cannot use the prefix \"xmlns\""));
            }
            check_name(&name, name_pos)?;
            for a in &attrs {
                check_name(&a.name, a.pos)?;
            }
        }
        self.stack.push(name.as_str().into());
        Ok((name, attrs, empty))
    }
}

/// Whether `rest` (starting `<!`) could still become a comment, CDATA section or DOCTYPE.
fn opts_prefix(rest: &[u8]) -> bool {
    [&b"<!--"[..], b"<![CDATA[", b"<!DOCTYPE"].iter().any(|m| m.starts_with(rest))
}

/// A plain value for text: with `infer`, `true`/`false` and JSON-style numbers become typed (ints with leading
/// zeros, a leading `+`, `NaN` and the like stay strings).
pub(crate) fn infer_scalar(text: &str, infer: bool) -> Value {
    if infer {
        match super::json::infer_event(text) {
            Some(super::json::Event::Bool(b)) => return Value::Bool(b),
            Some(super::json::Event::Int(i)) => return Value::Int(i),
            Some(super::json::Event::Float(f)) => return Value::Float(f),
            Some(super::json::Event::BigNum(t)) => return Value::BigNum(t),
            _ => {}
        }
    }
    Value::String(text.to_string())
}

fn build(
    opts: &ReadOptions,
    mut more: impl FnMut(&mut XmlReader) -> Result<(), DataError>,
) -> Result<Document, DataError> {
    let mut r = XmlReader::new(opts);
    let mut doc = Document::empty();
    let root = doc.alloc(Data::Array(Vec::new()), 0, Pos::start())?;
    let mut stack = vec![root];
    let mut attrs_total = 0usize;
    loop {
        let (event, pos) = match r.next()? {
            Step::NeedMore => {
                more(&mut r)?;
                continue;
            }
            Step::End => break,
            Step::Event(e, pos) => (e, pos),
        };
        let mut need = 1;
        let data = match event {
            XmlEvent::End { .. } => {
                stack.pop();
                continue;
            }
            XmlEvent::Start { name, attrs } => {
                need += attrs.len();
                let attrs = attrs
                    .into_iter()
                    .map(|a| Attr { name: a.name.into_boxed_str(), value: a.value.into_boxed_str(), pos: a.pos })
                    .collect();
                Data::Element(Box::new(Elem { space: None, name: name.into_boxed_str(), attrs, children: Vec::new() }))
            }
            XmlEvent::Text(t) => Data::Str(t.into_boxed_str()),
            XmlEvent::CData(t) => Data::Cdata(t.into_boxed_str()),
            XmlEvent::Comment(t) => Data::Comment(t.into_boxed_str()),
            XmlEvent::Instruction { target, data } => Data::Instruction(target.into_boxed_str(), data.into_boxed_str()),
            XmlEvent::Doctype(t) => Data::Doctype(t.into_boxed_str()),
        };
        let max = opts.limits.max_nodes;
        if doc.node_count().saturating_add(attrs_total).saturating_add(need) > max {
            return Err(DataError::at(pos, format!("the document has more nodes than the limit of {max}")));
        }
        attrs_total += need - 1;
        let element = matches!(data, Data::Element(_));
        let parent = *stack.last().ok_or_else(|| DataError::at(pos, NO_NODE))?;
        let id = doc.add_child(parent, None, data, pos, super::Duplicates::Keep)?;
        if element {
            stack.push(id);
        }
    }
    Ok(doc)
}

pub(crate) struct Out<'w> {
    pub(crate) text: String,
    pub(crate) sink: Option<&'w mut dyn std::io::Write>,
}

impl Out<'_> {
    pub(crate) fn flush(&mut self, all: bool) -> Result<(), DataError> {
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

fn bad_char(c: char, what: &str) -> DataError {
    DataError::plain(format!("U+{:04X} cannot be written in XML {what}", c as u32))
}

/// Text or an attribute value (`attr`), escaped.
pub(crate) fn escape(out: &mut String, s: &str, attr: bool, ascii_only: bool) -> Result<(), DataError> {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\n' if attr => out.push_str("&#10;"),
            '\t' if attr => out.push_str("&#9;"),
            c if !is_xml_char(c) => return Err(bad_char(c, if attr { "an attribute" } else { "text" })),
            c if ascii_only && !c.is_ascii() => {
                let _ = write!(out, "&#x{:X};", c as u32);
            }
            c => out.push(c),
        }
    }
    Ok(())
}

/// Raw text (comment, CDATA, instruction data, DOCTYPE): written as is, so it must read back the same.
pub(crate) fn raw(out: &mut String, s: &str, what: &str, ascii_only: bool) -> Result<(), DataError> {
    for c in s.chars() {
        if !is_xml_char(c) || c == '\r' {
            return Err(bad_char(c, what));
        }
        if ascii_only && !c.is_ascii() {
            return Err(DataError::plain(format!("{what} cannot be written as ASCII only")));
        }
    }
    out.push_str(s);
    Ok(())
}

pub(crate) fn name(out: &mut String, n: &str, ascii_only: bool) -> Result<(), DataError> {
    if ascii_only && !n.is_ascii() {
        return Err(DataError::plain(format!("the name {} cannot be written as ASCII only", quoted(n))));
    }
    out.push_str(n);
    Ok(())
}

/// Whether an element's children may go on lines of their own (no text among them).
fn indentable(doc: &Document, e: &Elem) -> bool {
    !e.children.is_empty()
        && e.children
            .iter()
            .all(|&c| matches!(doc.data(c), Some(Data::Element(_) | Data::Comment(_) | Data::Instruction(..))))
}

struct Frame {
    id: NodeId,
    next: usize,
    indent: bool,
}

/// What the open elements declare. HTML's elements know their namespaces where XML writes them out, so writing them as XML
/// adds the declarations.
#[derive(Default)]
pub(crate) struct Scope {
    /// Each open element's namespace, if it is HTML's, and how many prefixes it declares.
    open: Vec<(Option<HtmlNamespace>, usize)>,
    declared: Vec<Box<str>>,
    /// How many open elements declare a prefix.
    prefixes: HashMap<Box<str>, usize>,
}

impl Scope {
    fn declare(&mut self, prefix: &str) {
        *self.prefixes.entry(prefix.into()).or_insert(0) += 1;
        self.declared.push(prefix.into());
    }

    /// Writes an element's start tag up to its `>` or `/>`.
    pub(crate) fn start(
        &mut self,
        out: &mut String,
        (space, tag): (Option<HtmlNamespace>, &str),
        attrs: Attrs,
        ascii_only: bool,
    ) -> Result<(), DataError> {
        let before = self.declared.len();
        let all = || (0..attrs.len()).map(|i| attrs.get(i));
        for (n, v, _) in all() {
            if can_declare(n, v) {
                self.declare(&n["xmlns:".len()..]);
            }
        }
        if space.is_some() {
            if tag.starts_with("xmlns:") {
                let what = format!("{} cannot be written as XML: no element can use that prefix", quoted(tag));
                return Err(DataError::plain(what));
            }
            self.check(tag)?;
        }
        out.push('<');
        name(out, tag, ascii_only)?;
        if let Some(space) = space {
            if self.open.last().and_then(|o| o.0) != Some(space) {
                let _ = write!(out, " xmlns=\"{}\"", space.uri());
            }
            let xlink = |n: &str| space != HtmlNamespace::Html && foreign_attr_namespace(n) == Some(XLINK_NS);
            if !self.prefixes.contains_key("xlink") && all().any(|(n, ..)| xlink(n)) {
                let _ = write!(out, " xmlns:xlink=\"{XLINK_NS}\"");
                self.declare("xlink");
            }
        }
        for (n, v, _) in all() {
            if space.is_some() {
                if n == "xmlns" {
                    continue; // it says nothing in HTML
                }
                if n.starts_with("xmlns:") && !can_declare(n, v) {
                    let what = format!("the attribute {} cannot be written as XML: it declares no prefix", quoted(n));
                    return Err(DataError::plain(what));
                }
                self.check(n)?;
            }
            out.push(' ');
            name(out, n, ascii_only)?;
            out.push_str("=\"");
            escape(out, v, true, ascii_only)?;
            out.push('"');
        }
        self.open.push((space, self.declared.len() - before));
        Ok(())
    }

    /// Whether XML can hold a name of HTML's here.
    fn check(&self, n: &str) -> Result<(), DataError> {
        let why = match n.split_once(':') {
            _ if !is_xml_name(n) || !is_qname(n) => "it is not a valid XML name",
            Some(("xml", _)) | None => return Ok(()),
            Some(("xmlns", prefix)) if self.prefixes.contains_key(prefix) => return Ok(()),
            Some((prefix, _)) if self.prefixes.contains_key(prefix) => return Ok(()),
            Some(_) => "nothing declares its prefix",
        };
        Err(DataError::plain(format!("{} cannot be written as XML: {why}", quoted(n))))
    }

    /// Leaves the element started last.
    pub(crate) fn end(&mut self) {
        let (_, declared) = self.open.pop().unwrap_or_default();
        for prefix in self.declared.drain(self.declared.len() - declared..) {
            if let Entry::Occupied(mut e) = self.prefixes.entry(prefix) {
                *e.get_mut() -= 1;
                if *e.get() == 0 {
                    e.remove();
                }
            }
        }
    }
}

/// Whether an attribute is an `xmlns:` one that XML allows.
fn can_declare(n: &str, v: &str) -> bool {
    match n.strip_prefix("xmlns:") {
        None | Some("" | "xmlns") => false,
        Some(prefix) => !v.is_empty() && (prefix != "xml" || v == XML_NS),
    }
}

/// Whether an HTML document's DOCTYPE is one that XML can hold.
pub(crate) fn check_html_doctype(text: &str) -> Result<(), DataError> {
    let id = |t: &str| -> Option<usize> {
        let quote = t.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        t[1..].find(quote).map(|n| n + 2)
    };
    let (name, rest) = text.split_once(' ').unwrap_or((text, ""));
    let ok = is_xml_name(name)
        && match rest.split_once(' ') {
            None => rest.is_empty(),
            Some(("SYSTEM", system)) => id(system) == Some(system.len()),
            Some(("PUBLIC", ids)) => id(ids)
                .is_some_and(|n| ids[n..].strip_prefix(' ').is_some_and(|system| id(system) == Some(system.len()))),
            _ => false,
        };
    ok.then_some(()).ok_or_else(|| DataError::plain(format!("the DOCTYPE {} cannot be written as XML", quoted(text))))
}

/// Writes one node; an element with children is opened and pushed onto `stack`.
fn open(
    doc: &Document,
    id: NodeId,
    o: &WriteOptions,
    (out, scope): (&mut String, &mut Scope),
    stack: &mut Vec<Frame>,
) -> Result<(), DataError> {
    let a = o.ascii_only;
    match doc.data(id).ok_or_else(|| DataError::plain(NO_NODE))? {
        Data::Dead | Data::Null => {}
        Data::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Data::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Data::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Data::Float(_) => match o.non_finite {
            NonFinite::Null => {}
            NonFinite::Error => {
                return Err(DataError::plain("XML cannot hold NaN or infinity (NonFinite::Null writes nothing)"))
            }
        },
        Data::BigNum(t) => out.push_str(t),
        Data::Str(s) => escape(out, s, false, a)?,
        Data::Bytes(b) => out.push_str(&base64_encode(b)),
        Data::Array(_) | Data::Object(_) => {
            return Err(DataError::plain(
                "an array or object cannot be written inside an XML element (from_plain turns objects into elements)",
            ))
        }
        Data::Comment(t) => {
            if t.contains("--") || t.ends_with('-') {
                return Err(DataError::plain("a comment cannot hold \"--\" or end with \"-\""));
            }
            out.push_str("<!--");
            raw(out, t, "a comment", a)?;
            out.push_str("-->");
        }
        Data::Cdata(t) => {
            if t.contains("]]>") {
                return Err(DataError::plain("a CDATA section cannot hold \"]]>\""));
            }
            out.push_str("<![CDATA[");
            raw(out, t, "a CDATA section", a)?;
            out.push_str("]]>");
        }
        Data::Instruction(t, d) => {
            if d.contains("?>") {
                return Err(DataError::plain("an instruction's data cannot hold \"?>\""));
            }
            if d.starts_with(is_xml_ws) {
                return Err(DataError::plain("an instruction's data cannot start with whitespace"));
            }
            out.push_str("<?");
            name(out, t, a)?;
            if !d.is_empty() {
                out.push(' ');
                raw(out, d, "an instruction", a)?;
            }
            out.push_str("?>");
        }
        Data::Doctype(_) => return Err(DataError::plain("a DOCTYPE can only be at the top of a document")),
        Data::Element(e) => {
            scope.start(out, (e.space, &e.name), Attrs::Tree(&e.attrs), a)?;
            if e.children.is_empty() {
                scope.end();
                out.push_str("/>");
            } else {
                out.push('>');
                let pretty = o.indent > 0 || o.tabs;
                stack.push(Frame { id, next: 0, indent: pretty && indentable(doc, e) });
            }
        }
    }
    Ok(())
}

/// Writes one node and everything under it, without recursion.
fn write_node(doc: &Document, root: NodeId, o: &WriteOptions, out: &mut Out, base: usize) -> Result<(), DataError> {
    let (mut stack, mut scope) = (Vec::<Frame>::new(), Scope::default());
    open(doc, root, o, (&mut out.text, &mut scope), &mut stack)?;
    loop {
        let depth = base + stack.len();
        let Some(top) = stack.last_mut() else { break };
        let Some(Data::Element(e)) = doc.data(top.id) else { return Err(DataError::plain(NO_NODE)) };
        let indent = top.indent;
        if top.next == e.children.len() {
            stack.pop();
            scope.end();
            if indent {
                newline(&mut out.text, o, depth - 1);
            }
            out.text.push_str("</");
            out.text.push_str(&e.name);
            out.text.push('>');
            out.flush(false)?;
            continue;
        }
        let child = e.children[top.next];
        top.next += 1;
        if indent {
            newline(&mut out.text, o, depth);
        }
        open(doc, child, o, (&mut out.text, &mut scope), &mut stack)?;
        out.flush(false)?;
    }
    Ok(())
}

fn write_xml_tree(doc: &Document, id: NodeId, o: &WriteOptions, out: &mut Out) -> Result<(), DataError> {
    let pretty = o.indent > 0 || o.tabs;
    let items: Vec<NodeId> = match doc.data(id).ok_or_else(|| DataError::plain(NO_NODE))? {
        Data::Array(items) => {
            let (mut elements, mut doctype) = (0, None);
            for &c in items {
                match doc.data(c) {
                    Some(Data::Element(e)) => {
                        elements += 1;
                        if let (Some(t), true) = (doctype, e.space.is_some()) {
                            check_html_doctype(t)?;
                        }
                    }
                    Some(Data::Doctype(t)) if elements == 0 => doctype = Some(&**t),
                    Some(Data::Doctype(_)) => {
                        return Err(DataError::plain("a DOCTYPE must come before the root element"))
                    }
                    Some(Data::Comment(_) | Data::Instruction(..)) => {}
                    _ => {
                        return Err(DataError::plain(
                            "an XML document holds only elements, comments, instructions and a DOCTYPE at the top",
                        ))
                    }
                }
            }
            if elements != 1 {
                return Err(DataError::plain("an XML document needs exactly one root element"));
            }
            items.clone()
        }
        Data::Object(_) => {
            return Err(DataError::plain("an object cannot be written as XML (from_plain turns it into elements)"))
        }
        _ => vec![id],
    };
    if o.xml_declaration {
        out.text.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    }
    for (i, &c) in items.iter().enumerate() {
        if pretty && (i > 0 || o.xml_declaration) {
            out.text.push('\n');
        }
        if let Some(Data::Doctype(t)) = doc.data(c) {
            out.text.push_str("<!DOCTYPE ");
            raw(&mut out.text, t, "a DOCTYPE", o.ascii_only)?;
            out.text.push('>');
        } else {
            write_node(doc, c, o, out, 0)?;
        }
    }
    out.flush(true)
}

impl Document {
    /// Reads XML text with the default [`ReadOptions`].
    ///
    /// The root is an array of the document's top-level nodes in order (comments, processing instructions, the
    /// DOCTYPE and the one root element); [`Document::xml_element`] finds the element. Whitespace between them is
    /// dropped; the XML declaration is checked, not kept.
    ///
    /// ```
    /// use brightkiln::data::{Document, Kind};
    ///
    /// let text = "<?xml version=\"1.0\"?>\n<!-- level -->\n<level name=\"one\"><hp>100</hp></level>";
    /// let doc = Document::parse_xml(text).unwrap();
    /// let top = doc.node(doc.root()).unwrap();
    /// assert_eq!(top.len(), 2);
    /// assert_eq!(top.at(0).unwrap().kind(), Kind::Comment);
    /// let level = doc.node(doc.xml_element().unwrap()).unwrap();
    /// assert_eq!(level.name(), Some("level"));
    /// assert_eq!(level.attr("name"), Some("one"));
    /// assert_eq!(level.at(0).unwrap().at(0).unwrap().as_str(), Some("100"));
    ///
    /// let err = Document::parse_xml("<a>\n  <b></a>").unwrap_err();
    /// assert_eq!(err.to_string(), "line 2, column 6: expected </b>, found </a>");
    /// ```
    pub fn parse_xml(text: &str) -> Result<Document, DataError> {
        Document::read_xml(text.as_bytes(), &ReadOptions::default())
    }

    /// Reads XML from bytes (see [`Document::parse_xml`] and [`XmlOptions`](super::XmlOptions)).
    pub fn read_xml(bytes: &[u8], opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_xml_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_xml_run(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<Document, DataError> {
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

    /// Reads XML from a stream (a file, a socket) a piece at a time.
    pub fn read_xml_from(src: impl std::io::Read, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_xml_from_run(src, opts, &Runner::default())
    }

    pub(crate) fn read_xml_from_run(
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

    /// Reads an XML file.
    pub fn load_xml(path: impl AsRef<Path>, opts: &ReadOptions) -> Result<Document, DataError> {
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        Document::read_xml_from(file, opts)
    }

    /// The node as XML text.
    ///
    /// An array is written as a document: it must hold one element, with comments, processing instructions and a
    /// DOCTYPE (before the element) around it. Any other node is written on its own: an element with everything
    /// under it, or a piece of text. Inside elements, numbers, bools and bignums are written as text, bytes as
    /// base64 and null as nothing; an array or object there is an error ([`Value::from_plain`] turns plain values
    /// into elements). Pretty printing puts children on lines of their own only where an element holds no text,
    /// so text is never changed. [`WriteOptions::xml_declaration`](super::WriteOptions) starts the text with
    /// `<?xml version="1.0" encoding="UTF-8"?>`.
    ///
    /// An HTML document is written as XHTML, with the `xmlns` attributes that takes. HTML allows much that XML does
    /// not, such as an element named `a<b`: that is an error. An HTML element `<fb:like>` has a plain name; in XML it is `like` in
    /// the namespace that the page declares for `fb`, and an error if it declares none.
    ///
    /// ```
    /// use brightkiln::data::{Document, WriteOptions};
    ///
    /// let doc = Document::parse_xml("<a><b x=\"1\"/><c>some <i>mixed</i> text</c></a>").unwrap();
    /// let text = doc.to_xml(doc.root(), &WriteOptions::pretty()).unwrap();
    /// assert_eq!(text, "<a>\n  <b x=\"1\"/>\n  <c>some <i>mixed</i> text</c>\n</a>");
    /// ```
    pub fn to_xml(&self, id: NodeId, opts: &WriteOptions) -> Result<String, DataError> {
        let mut out = Out { text: String::new(), sink: None };
        write_xml_tree(self, id, opts, &mut out)?;
        Ok(out.text)
    }

    /// Writes the node as XML text (see [`Document::to_xml`]) to a stream.
    pub fn write_xml(&self, id: NodeId, mut dest: impl std::io::Write, opts: &WriteOptions) -> Result<(), DataError> {
        let mut out = Out { text: String::new(), sink: Some(&mut dest) };
        write_xml_tree(self, id, opts, &mut out)?;
        dest.flush().map_err(|e| DataError::io(format!("could not write the output: {e}")))
    }

    /// Writes the whole document as an XML file, ending with a line end.
    pub fn save_xml(&self, path: impl AsRef<Path>, opts: &WriteOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let file = std::fs::File::create(path)
            .map_err(|e| DataError::plain(format!("could not create {}: {e}", path.display())))?;
        let mut w = std::io::BufWriter::new(file);
        self.write_xml(self.root(), &mut w, opts)?;
        std::io::Write::write_all(&mut w, b"\n")
            .and_then(|_| std::io::Write::flush(&mut w))
            .map_err(|e| DataError::io(format!("could not write {}: {e}", path.display())))
    }

    /// The root element: the root itself if it is an element, else the first element in a root array.
    pub fn xml_element(&self) -> Option<NodeId> {
        match self.data(self.root())? {
            Data::Element(_) => Some(self.root()),
            Data::Array(items) => items.iter().copied().find(|&c| matches!(self.data(c), Some(Data::Element(_)))),
            _ => None,
        }
    }

    fn element_mut(&mut self, elem: NodeId) -> Result<&mut Elem, DataError> {
        match self.data_mut(elem) {
            None => Err(DataError::plain(NO_NODE)),
            Some(Data::Element(e)) => Ok(e),
            Some(_) => Err(DataError::plain("that node is not an element")),
        }
    }

    /// Sets an element's attribute: its value is replaced if it is there, else it is added at the end.
    pub fn set_attr(&mut self, elem: NodeId, name: &str, value: &str) -> Result<(), DataError> {
        let e = self.element_mut(elem)?;
        let (ok, what) = match e.space {
            Some(space) => (is_html_attr_name(space, name), "HTML attribute"),
            None => (is_xml_name(name), "XML"),
        };
        if !ok {
            return Err(DataError::plain(format!("{} is not a valid {what} name", quoted(name))));
        }
        match e.attrs.iter_mut().find(|a| &*a.name == name) {
            Some(a) => a.value = value.into(),
            None => e.attrs.push(Attr { name: name.into(), value: value.into(), pos: Pos::default() }),
        }
        Ok(())
    }

    /// Removes an element's attribute; whether it was there.
    pub fn remove_attr(&mut self, elem: NodeId, name: &str) -> Result<bool, DataError> {
        let e = self.element_mut(elem)?;
        let before = e.attrs.len();
        e.attrs.retain(|a| &*a.name != name);
        Ok(e.attrs.len() != before)
    }

    /// Merges neighbouring strings among the children of every element under `id` (and drops empty ones), as
    /// reading XML gives them; trees built in code should be normalized before comparing with what was read back.
    pub fn normalize_text(&mut self, id: NodeId) -> Result<(), DataError> {
        if !self.contains(id) {
            return Err(DataError::plain(NO_NODE));
        }
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let children = match self.data(n) {
                Some(Data::Element(e)) => e.children.clone(),
                Some(Data::Array(a)) => {
                    stack.extend(a.iter().copied());
                    continue;
                }
                Some(Data::Object(o)) => {
                    stack.extend(o.entries.iter().map(|e| e.1));
                    continue;
                }
                _ => continue,
            };
            let mut keep: Vec<NodeId> = Vec::with_capacity(children.len());
            let mut dead: Vec<NodeId> = Vec::new();
            let mut run: Option<(NodeId, String)> = None;
            for c in children {
                match self.data(c) {
                    Some(Data::Str(t)) if t.is_empty() => dead.push(c),
                    Some(Data::Str(t)) => match &mut run {
                        Some((_, text)) => {
                            text.push_str(t);
                            dead.push(c);
                        }
                        None => {
                            run = Some((c, t.to_string()));
                            keep.push(c);
                        }
                    },
                    other => {
                        if matches!(other, Some(Data::Element(_))) {
                            stack.push(c);
                        }
                        if let Some((first, text)) = run.take() {
                            self.merge_into(first, text);
                        }
                        keep.push(c);
                    }
                }
            }
            if let Some((first, text)) = run.take() {
                self.merge_into(first, text);
            }
            if !dead.is_empty() {
                if let Some(Data::Element(e)) = self.data_mut(n) {
                    e.children = keep;
                }
                for d in dead {
                    self.kill(d);
                }
            }
        }
        Ok(())
    }

    fn merge_into(&mut self, id: NodeId, text: String) {
        if let Some(d @ Data::Str(_)) = self.data_mut(id) {
            *d = Data::Str(text.into_boxed_str());
        }
    }

    fn resolve(&self, start: NodeId, prefix: Option<&str>) -> Option<&str> {
        match prefix {
            Some("xml") => return Some(XML_NS),
            Some("xmlns") => return Some(XMLNS_NS),
            _ => {}
        }
        let decl = match prefix {
            Some(p) => format!("xmlns:{p}"),
            None => "xmlns".to_string(),
        };
        let mut at = Some(start);
        while let Some(id) = at {
            let Some(Data::Element(e)) = self.data(id) else { return None };
            if e.space.is_some() {
                return None; // attributes declare nothing in HTML
            }
            if let Some(a) = e.attrs.iter().find(|a| *a.name == *decl) {
                return (!a.value.is_empty()).then_some(&*a.value);
            }
            at = self.parent(id);
        }
        None
    }

    /// The namespace of an element: the `xmlns` (or `xmlns:prefix`) declaration in scope for its name's prefix.
    /// `None` if there is none (or the default namespace was undeclared with `xmlns=""`). An HTML document's element
    /// has the one of its [`HtmlNamespace`], whatever its attributes say.
    ///
    /// ```
    /// use brightkiln::data::Document;
    ///
    /// let text = r#"<m:map xmlns:m="urn:maps" xmlns="urn:tiles"><tile m:layer="2"/></m:map>"#;
    /// let doc = Document::parse_xml(text).unwrap();
    /// let map = doc.xml_element().unwrap();
    /// let tile = doc.node(map).unwrap().at(0).unwrap().id();
    /// assert_eq!(doc.namespace(map), Some("urn:maps"));
    /// assert_eq!(doc.namespace(tile), Some("urn:tiles"));
    /// assert_eq!(doc.attr_namespace(tile, "m:layer"), Some("urn:maps"));
    /// ```
    pub fn namespace(&self, elem: NodeId) -> Option<&str> {
        let Some(Data::Element(e)) = self.data(elem) else { return None };
        if let Some(space) = e.space {
            return Some(space.uri());
        }
        self.resolve(elem, e.name.split_once(':').map(|s| s.0))
    }

    /// The namespace of an attribute name on an element: unprefixed attributes have none; `xmlns` and `xmlns:*`
    /// are in the namespace of declarations. In an HTML document only a few names on SVG's and MathML's elements have
    /// one, such as `xlink:href` and `xml:lang`.
    pub fn attr_namespace(&self, elem: NodeId, attr: &str) -> Option<&str> {
        if let Some(space) = self.node(elem).and_then(|n| n.html_namespace()) {
            return if space == HtmlNamespace::Html { None } else { foreign_attr_namespace(attr) };
        }
        if attr == "xmlns" {
            return Some(XMLNS_NS);
        }
        let (p, _) = attr.split_once(':')?;
        self.resolve(elem, Some(p))
    }

    /// An element as a plain value for mapping: attributes become `"@name"` entries and child elements entries
    /// by name (repeated names gather into an array at the first one's place); text (CDATA included) becomes
    /// `"#text"` unless it is only whitespace. An element with only text and no attributes becomes that text, and
    /// an empty one null. Comments and instructions are left out. With `infer`, text that reads as `true`,
    /// `false` or a number becomes typed. `None` if the node is not an element or nests deeper than 512 levels.
    ///
    /// ```
    /// use brightkiln::data::{Document, Value};
    ///
    /// let doc = Document::parse_xml("<unit id=\"7\"><hp>100</hp><tag>a</tag><tag>b</tag></unit>").unwrap();
    /// let plain = doc.to_plain(doc.xml_element().unwrap(), true).unwrap();
    /// let want = Value::Object(vec![
    ///     ("@id".into(), Value::Int(7)),
    ///     ("hp".into(), Value::Int(100)),
    ///     ("tag".into(), Value::Array(vec!["a".into(), "b".into()])),
    /// ]);
    /// assert!(plain.identical(&want));
    /// ```
    pub fn to_plain(&self, elem: NodeId, infer: bool) -> Option<Value> {
        self.plain_at(elem, infer, 0)
    }

    fn plain_at(&self, id: NodeId, infer: bool, depth: usize) -> Option<Value> {
        if depth > 512 {
            return None;
        }
        let Data::Element(e) = self.data(id)? else { return None };
        let mut text = String::new();
        let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
        for &c in &e.children {
            match self.data(c)? {
                Data::Element(ce) => {
                    let v = self.plain_at(c, infer, depth + 1)?;
                    match groups.iter_mut().find(|g| *g.0 == *ce.name) {
                        Some(g) => g.1.push(v),
                        None => groups.push((ce.name.to_string(), vec![v])),
                    }
                }
                Data::Str(t) | Data::Cdata(t) | Data::BigNum(t) => text.push_str(t),
                Data::Int(i) => {
                    let _ = write!(text, "{i}");
                }
                Data::Float(f) => {
                    let _ = write!(text, "{f:?}");
                }
                Data::Bool(b) => text.push_str(if *b { "true" } else { "false" }),
                Data::Bytes(b) => text.push_str(&base64_encode(b)),
                _ => {}
            }
        }
        if e.attrs.is_empty() && groups.is_empty() {
            return Some(if text.is_empty() { Value::Null } else { infer_scalar(&text, infer) });
        }
        let mut obj: Vec<(String, Value)> =
            e.attrs.iter().map(|a| (format!("@{}", a.name), infer_scalar(&a.value, infer))).collect();
        if text.chars().any(|c| !is_xml_ws(c)) {
            obj.push(("#text".to_string(), infer_scalar(&text, infer)));
        }
        for (name, mut vals) in groups {
            let v = if vals.len() == 1 { vals.pop().unwrap_or(Value::Null) } else { Value::Array(vals) };
            obj.push((name, v));
        }
        Some(Value::Object(obj))
    }
}

fn plain_text(v: &Value) -> Result<Option<String>, DataError> {
    Ok(match v {
        Value::Null => None,
        Value::Bool(b) => Some(b.to_string()),
        Value::Int(i) => Some(i.to_string()),
        Value::Float(f) if f.is_finite() => Some(format!("{f:?}")),
        Value::Float(_) => return Err(DataError::plain("XML cannot hold NaN or infinity")),
        Value::BigNum(t) | Value::String(t) => Some(t.clone()),
        Value::Bytes(b) => Some(base64_encode(b)),
        _ => return Err(DataError::plain("an attribute or #text must be a plain value, not an array or object")),
    })
}

impl Value {
    /// The inverse of [`Document::to_plain`]: a plain value as an element named `name`. In an object,
    /// `"@name"` entries become attributes, `"#text"` text, and other entries child elements (an array gives one
    /// element per item); any other value becomes the element's text (null: an empty element). Floats are written
    /// in their shortest form and bytes as base64.
    ///
    /// ```
    /// use brightkiln::data::{Document, Value, WriteOptions};
    ///
    /// let plain = Value::Object(vec![
    ///     ("@id".into(), Value::Int(7)),
    ///     ("tag".into(), Value::Array(vec!["a".into(), "b".into()])),
    /// ]);
    /// let doc = Document::from_value(&Value::from_plain("unit", &plain).unwrap()).unwrap();
    /// let text = doc.to_xml(doc.root(), &WriteOptions::compact()).unwrap();
    /// assert_eq!(text, "<unit id=\"7\"><tag>a</tag><tag>b</tag></unit>");
    /// ```
    pub fn from_plain(name: &str, value: &Value) -> Result<Value, DataError> {
        if !is_xml_name(name) {
            return Err(DataError::plain(format!("{} is not a valid XML name", quoted(name))));
        }
        let mut attrs = Vec::new();
        let mut children = Vec::new();
        match value {
            Value::Object(entries) => {
                for (k, v) in entries {
                    if let Some(a) = k.strip_prefix('@') {
                        if !is_xml_name(a) {
                            return Err(DataError::plain(format!("{} is not a valid XML name", quoted(a))));
                        }
                        if let Some(t) = plain_text(v)? {
                            attrs.push((a.to_string(), t));
                        }
                    } else if k == "#text" {
                        if let Some(t) = plain_text(v)?.filter(|t| !t.is_empty()) {
                            children.push(Value::String(t));
                        }
                    } else if let Value::Array(items) = v {
                        for item in items {
                            if matches!(item, Value::Array(_)) {
                                return Err(DataError::plain(format!(
                                    "{}: an array in an array cannot be written as elements",
                                    quoted(k)
                                )));
                            }
                            children.push(Value::from_plain(k, item)?);
                        }
                    } else {
                        children.push(Value::from_plain(k, v)?);
                    }
                }
            }
            Value::Array(_) => {
                return Err(DataError::plain(format!(
                    "{}: from_plain needs an object or a single value, not an array",
                    quoted(name)
                )))
            }
            Value::Element { .. }
            | Value::Comment(_)
            | Value::CData(_)
            | Value::Instruction { .. }
            | Value::Doctype(_) => return Err(DataError::plain("from_plain takes plain values, not XML nodes")),
            v => {
                if let Some(t) = plain_text(v)?.filter(|t| !t.is_empty()) {
                    children.push(Value::String(t));
                }
            }
        }
        let mut seen = HashSet::new();
        if let Some((a, _)) = attrs.iter().find(|(a, _)| !seen.insert(a.clone())) {
            return Err(DataError::plain(format!("duplicate attribute {}", quoted(a))));
        }
        Ok(Value::Element { name: name.to_string(), attrs, children })
    }
}
