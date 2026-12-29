//! brightkiln's own binary form: every node kind kept exactly, written and read a piece at a time.

use crate::compress::crc32_update;
use crate::imaging::Runner;
use std::collections::HashMap;
use std::path::Path;

use super::error::{DataError, Pos};
use super::events::{Ev, Walk};
use super::json::{is_json_number, Event, Step};
use super::namespace::{is_html_attr_name, is_html_name, HtmlNamespace};
use super::tree::{Attr, Data, Document, Elem, NodeId};
use super::xml::{is_xml_name, quoted};
use super::{ReadOptions, WriteOptions};

const CHUNK: usize = 64 * 1024;
const MAGIC: [u8; 4] = *b"BKDT";
const VERSION: u8 = 1;
const F_MULTIPLE: u8 = 1;
const F_POSITIONS: u8 = 2;
const F_CHECKSUM: u8 = 4;
const F_KNOWN: u8 = 7;

const T_NULL: u8 = 0x01;
const T_FALSE: u8 = 0x02;
const T_TRUE: u8 = 0x03;
const T_INT: u8 = 0x04;
const T_FLOAT: u8 = 0x05;
const T_BIGNUM: u8 = 0x06;
const T_STRING: u8 = 0x07;
const T_BYTES: u8 = 0x08;
const T_TABLE: u8 = 0x09;
const T_ARRAY: u8 = 0x0A;
const T_OBJECT: u8 = 0x0B;
const T_ELEMENT: u8 = 0x0C;
const T_COMMENT: u8 = 0x0D;
const T_CDATA: u8 = 0x0E;
const T_DOCTYPE: u8 = 0x0F;
const T_INSTRUCTION: u8 = 0x10;
const T_HTML: u8 = 0x11;
const T_SVG: u8 = 0x12;
const T_MATHML: u8 = 0x13;
const T_END: u8 = 0x1F;
const T_SMALL: u8 = 0x80;
const SMALL_MIN: i64 = -32;
const SMALL_MAX: i64 = 95;

/// The string table holds at most this many strings, each at most `TABLE_STR_MAX` bytes.
const TABLE_MAX: usize = 65536;
const TABLE_STR_MAX: usize = 255;
/// String values up to this many bytes are written through the table.
const INTERN_MAX: usize = 32;

const EOF: &str = "unexpected end of input";

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn zigzag(i: i64) -> u64 {
    ((i << 1) ^ (i >> 63)) as u64
}

fn unzigzag(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

/// Whether a newly seen string joins the table (the same rule when writing and reading).
fn joins_table(s: &str, table_len: usize) -> bool {
    table_len < TABLE_MAX && s.len() <= TABLE_STR_MAX
}

fn write_err(e: std::io::Error) -> DataError {
    DataError::io(format!("could not write the output: {e}"))
}

/// Writes events in the binary form into `out`.
pub(crate) struct Enc {
    pub(crate) out: Vec<u8>,
    table: HashMap<Box<str>, u64>,
    positions: bool,
    checksum: bool,
    crc: u32,
}

impl Enc {
    pub(crate) fn new(opts: &WriteOptions, multiple: bool) -> Enc {
        let mut out = Vec::with_capacity(256);
        out.extend_from_slice(&MAGIC);
        out.push(VERSION);
        let mut flags = 0;
        if multiple {
            flags |= F_MULTIPLE;
        }
        if opts.binary_positions {
            flags |= F_POSITIONS;
        }
        if opts.checksum {
            flags |= F_CHECKSUM;
        }
        out.push(flags);
        Enc { out, table: HashMap::new(), positions: opts.binary_positions, checksum: opts.checksum, crc: 0 }
    }

    /// A string reference: `shift` (0, or 1 for object keys, where 0 ends the object) for a new string written
    /// inline, `shift + 1 + i` for table entry `i`.
    fn sref(&mut self, s: &str, shift: u64) {
        if let Some(&i) = self.table.get(s) {
            put_varint(&mut self.out, shift + 1 + i);
            return;
        }
        put_varint(&mut self.out, shift);
        put_bytes(&mut self.out, s.as_bytes());
        if joins_table(s, self.table.len()) {
            let n = self.table.len() as u64;
            self.table.insert(s.into(), n);
        }
    }

    fn pos(&mut self, p: Pos) {
        if self.positions {
            put_varint(&mut self.out, p.line as u64);
            put_varint(&mut self.out, p.column as u64);
            put_varint(&mut self.out, p.offset);
        }
    }

    fn tag(&mut self, t: u8, p: Pos) {
        self.out.push(t);
        self.pos(p);
    }

    fn text(&mut self, t: u8, s: &str, p: Pos) {
        self.tag(t, p);
        put_bytes(&mut self.out, s.as_bytes());
    }

    pub(crate) fn ev(&mut self, ev: &Ev, p: Pos) {
        match *ev {
            Ev::Null => self.tag(T_NULL, p),
            Ev::Bool(b) => self.tag(if b { T_TRUE } else { T_FALSE }, p),
            Ev::Int(i) if (SMALL_MIN..=SMALL_MAX).contains(&i) => self.tag(T_SMALL + (i - SMALL_MIN) as u8, p),
            Ev::Int(i) => {
                self.tag(T_INT, p);
                put_varint(&mut self.out, zigzag(i));
            }
            Ev::Float(f) => {
                self.tag(T_FLOAT, p);
                self.out.extend_from_slice(&f.to_bits().to_le_bytes());
            }
            Ev::BigNum(t) => self.text(T_BIGNUM, t, p),
            Ev::Str(t) if t.len() <= INTERN_MAX => {
                self.tag(T_TABLE, p);
                self.sref(t, 0);
            }
            Ev::Str(t) => self.text(T_STRING, t, p),
            Ev::Bytes(b) => {
                self.tag(T_BYTES, p);
                put_bytes(&mut self.out, b);
            }
            Ev::StartArray => self.tag(T_ARRAY, p),
            Ev::StartObject => self.tag(T_OBJECT, p),
            Ev::Key(k) => self.sref(k, 1),
            Ev::EndObject => self.out.push(0),
            Ev::EndArray | Ev::EndElement => self.out.push(T_END),
            Ev::StartElement(space, name, attrs) => {
                let tag = match space {
                    None => T_ELEMENT,
                    Some(HtmlNamespace::Html) => T_HTML,
                    Some(HtmlNamespace::Svg) => T_SVG,
                    Some(HtmlNamespace::MathMl) => T_MATHML,
                };
                self.tag(tag, p);
                self.sref(name, 0);
                put_varint(&mut self.out, attrs.len() as u64);
                for i in 0..attrs.len() {
                    let (n, v, p) = attrs.get(i);
                    self.sref(n, 0);
                    put_bytes(&mut self.out, v.as_bytes());
                    self.pos(p);
                }
            }
            Ev::Comment(t) => self.text(T_COMMENT, t, p),
            Ev::CData(t) => self.text(T_CDATA, t, p),
            Ev::Doctype(t) => self.text(T_DOCTYPE, t, p),
            Ev::Instruction(t, d) => {
                self.tag(T_INSTRUCTION, p);
                self.sref(t, 0);
                put_bytes(&mut self.out, d.as_bytes());
            }
        }
    }

    /// Moves the bytes so far to `sink` (counting them into the checksum) once there are enough, or all of them.
    pub(crate) fn flush(&mut self, sink: &mut dyn std::io::Write, all: bool) -> Result<(), DataError> {
        if all || self.out.len() >= CHUNK {
            self.crc = crc32_update(self.crc, &self.out);
            sink.write_all(&self.out).map_err(write_err)?;
            self.out.clear();
        }
        Ok(())
    }

    /// Ends the data with the checksum trailer, if on. Nothing may be written after.
    pub(crate) fn end(&mut self) {
        if self.checksum {
            let crc = crc32_update(self.crc, &self.out);
            self.out.extend_from_slice(&crc.to_le_bytes());
        }
    }
}

fn encode(
    doc: &Document,
    id: NodeId,
    opts: &WriteOptions,
    mut sink: Option<&mut dyn std::io::Write>,
) -> Result<Vec<u8>, DataError> {
    let mut walk = Walk::new(doc, id)?;
    let mut enc = Enc::new(opts, false);
    while let Some((ev, p)) = walk.next_ev() {
        enc.ev(&ev, p);
        if let Some(s) = sink.as_mut() {
            enc.flush(*s, false)?;
        }
    }
    enc.end();
    if let Some(s) = sink {
        s.write_all(&enc.out).map_err(write_err)?;
        enc.out.clear();
        s.flush().map_err(write_err)?;
    }
    Ok(enc.out)
}

enum Fail {
    /// More input is needed: at least this many bytes of the buffer (from its start).
    Short(usize),
    Bad(DataError),
}

impl From<DataError> for Fail {
    fn from(e: DataError) -> Fail {
        Fail::Bad(e)
    }
}

type R<T> = Result<T, Fail>;

fn bad_at(offset: u64, msg: impl Into<String>) -> DataError {
    DataError::at(Pos { line: 0, column: 0, offset }, msg)
}

/// A parse over the buffered bytes; nothing is used up until the reader commits it.
struct Cur<'b> {
    b: &'b [u8],
    i: usize,
    base: u64,
    table: &'b [Box<str>],
    added: Vec<Box<str>>,
    max_string: usize,
}

impl Cur<'_> {
    fn off(&self) -> u64 {
        self.base + self.i as u64
    }

    fn byte(&mut self) -> R<u8> {
        match self.b.get(self.i) {
            Some(&c) => {
                self.i += 1;
                Ok(c)
            }
            None => Err(Fail::Short(self.i + 1)),
        }
    }

    fn varint(&mut self) -> R<u64> {
        let start = self.off();
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let c = self.byte()?;
            if shift == 63 {
                if c & 0x80 != 0 {
                    return Err(bad_at(start, "a varint is longer than 10 bytes").into());
                }
                if c > 1 {
                    return Err(bad_at(start, "a varint does not fit in 64 bits").into());
                }
            }
            v |= ((c & 0x7F) as u64) << shift;
            if c & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
        }
    }

    fn take(&mut self, n: u64) -> R<&[u8]> {
        let end = (self.i as u64).saturating_add(n);
        if end > self.b.len() as u64 {
            return Err(Fail::Short(end.min(usize::MAX as u64) as usize));
        }
        let s = &self.b[self.i..end as usize];
        self.i = end as usize;
        Ok(s)
    }

    /// A length and that many bytes, at most `max_string` long (`what` names it in the limit message).
    fn raw(&mut self, what: &str) -> R<(u64, &[u8])> {
        let start = self.off();
        let n = self.varint()?;
        if n > self.max_string as u64 {
            return Err(bad_at(start, format!("{what} is longer than the limit of {} bytes", self.max_string)).into());
        }
        let at = self.off();
        Ok((at, self.take(n)?))
    }

    fn text(&mut self, what: &str) -> R<String> {
        let (at, raw) = self.raw(what)?;
        match std::str::from_utf8(raw) {
            Ok(s) => Ok(s.to_string()),
            Err(e) => Err(bad_at(at + e.valid_up_to() as u64, "invalid UTF-8").into()),
        }
    }

    /// The string a reference `r` (already read, starting at `start`) stands for: 0 a new string, else an entry.
    fn sref_of(&mut self, r: u64, start: u64) -> R<String> {
        if r == 0 {
            let s = self.text("a string")?;
            if joins_table(&s, self.table.len() + self.added.len()) {
                self.added.push(s.as_str().into());
            }
            return Ok(s);
        }
        let i = r - 1;
        let n = self.table.len() as u64;
        if i < n {
            Ok(self.table[i as usize].to_string())
        } else if i - n < self.added.len() as u64 {
            Ok(self.added[(i - n) as usize].to_string())
        } else {
            Err(bad_at(start, "a string table reference is out of range").into())
        }
    }

    fn sref(&mut self) -> R<String> {
        let start = self.off();
        let r = self.varint()?;
        self.sref_of(r, start)
    }

    fn pos(&mut self, at: u64, positions: bool) -> R<Pos> {
        if !positions {
            return Ok(Pos { line: 0, column: 0, offset: at });
        }
        let start = self.off();
        let line = self.varint()?;
        let column = self.varint()?;
        let offset = self.varint()?;
        if line > u32::MAX as u64 || column > u32::MAX as u64 {
            return Err(bad_at(start, "a position is out of range").into());
        }
        Ok(Pos { line: line as u32, column: column as u32, offset })
    }
}

enum Item {
    Event(Event, Pos),
    End,
    Element { space: Option<HtmlNamespace>, name: String, pos: Pos, count: u64 },
}

fn known_tag(t: u8) -> bool {
    matches!(t, T_NULL..=T_MATHML | T_END) || t >= T_SMALL
}

/// One value (or an end marker) and the offset of its tag.
fn value(cur: &mut Cur, positions: bool) -> R<(Item, u64)> {
    let at = cur.off();
    let t = cur.byte()?;
    if !known_tag(t) {
        return Err(bad_at(at, format!("unknown tag 0x{t:02x}")).into());
    }
    if t == T_END {
        return Ok((Item::End, at));
    }
    let pos = cur.pos(at, positions)?;
    let ev = match t {
        T_NULL => Event::Null,
        T_FALSE => Event::Bool(false),
        T_TRUE => Event::Bool(true),
        T_INT => Event::Int(unzigzag(cur.varint()?)),
        T_FLOAT => {
            let mut b = [0u8; 8];
            b.copy_from_slice(cur.take(8)?);
            Event::Float(f64::from_bits(u64::from_le_bytes(b)))
        }
        T_BIGNUM => {
            let s = cur.text("a number")?;
            if !is_json_number(&s) {
                return Err(bad_at(at, "a bignum is not number text").into());
            }
            Event::BigNum(s)
        }
        T_STRING => Event::String(cur.text("a string")?),
        T_TABLE => Event::String(cur.sref()?),
        T_BYTES => Event::Bytes(cur.raw("a byte string")?.1.to_vec()),
        T_ARRAY => Event::StartArray,
        T_OBJECT => Event::StartObject,
        T_ELEMENT | T_HTML | T_SVG | T_MATHML => {
            let space = match t {
                T_HTML => Some(HtmlNamespace::Html),
                T_SVG => Some(HtmlNamespace::Svg),
                T_MATHML => Some(HtmlNamespace::MathMl),
                _ => None,
            };
            let name = cur.sref()?;
            name_ok(space, &name, at, is_html_name)?;
            let count = cur.varint()?;
            return Ok((Item::Element { space, name, pos, count }, at));
        }
        T_COMMENT => Event::Comment(cur.text("a string")?),
        T_CDATA => Event::CData(cur.text("a string")?),
        T_DOCTYPE => Event::Doctype(cur.text("a string")?),
        T_INSTRUCTION => {
            let target = cur.sref()?;
            if !is_xml_name(&target) || target.eq_ignore_ascii_case("xml") {
                return Err(bad_at(at, format!("{} is not a valid instruction target", quoted(&target))).into());
            }
            let data = cur.text("a string")?;
            Event::Instruction { target, data }
        }
        _ => Event::Int(t as i64 - T_SMALL as i64 + SMALL_MIN),
    };
    Ok((Item::Event(ev, pos), at))
}

enum Got {
    Attr(String, String, Pos, u64),
    Key(Option<String>, u64),
    Value(Item, u64),
}

/// Checks an element's or attribute's name, HTML's with `html`.
fn name_ok(
    space: Option<HtmlNamespace>,
    name: &str,
    at: u64,
    html: impl Fn(HtmlNamespace, &str) -> bool,
) -> Result<(), DataError> {
    let (ok, what) = match space {
        Some(space) => (html(space, name), "HTML"),
        None => (is_xml_name(name), "XML"),
    };
    ok.then_some(()).ok_or_else(|| bad_at(at, format!("{} is not a valid {what} name", quoted(name))))
}

fn attr(cur: &mut Cur, space: Option<HtmlNamespace>, positions: bool) -> R<Got> {
    let at = cur.off();
    let name = cur.sref()?;
    name_ok(space, &name, at, is_html_attr_name)?;
    let value = cur.text("a string")?;
    let pos = cur.pos(at, positions)?;
    Ok(Got::Attr(name, value, pos, at))
}

/// An object entry's key reference: 0 ends the object, otherwise a string reference plus one.
fn key(cur: &mut Cur) -> R<Got> {
    let start = cur.off();
    let r = cur.varint()?;
    if r == 0 {
        return Ok(Got::Key(None, start));
    }
    Ok(Got::Key(Some(cur.sref_of(r - 1, start)?), start))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctx {
    Array,
    Object,
    Element,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Header,
    Body,
    Trailer,
    Done,
}

struct PendingElem {
    space: Option<HtmlNamespace>,
    name: String,
    pos: Pos,
    count: u64,
    attrs: Vec<(String, String)>,
    attr_pos: Vec<Pos>,
    seen: std::collections::HashSet<String>,
}

/// A pull reader for the binary form: [`feed`](BinaryReader::feed) it bytes in pieces of any size and take
/// [`Event`]s from [`next`](BinaryReader::next), the same way as [`JsonReader`](super::JsonReader). Feeding in
/// pieces gives exactly the events and errors of feeding everything at once, and tiny pieces stay linear.
///
/// Positions: with the positions flag (see [`WriteOptions::binary_positions`]) events carry the stored source
/// positions; otherwise line 0, column 0 and the byte offset of the value in the binary data. Errors carry line 0
/// and a byte offset (shown as `byte 12: ...`).
///
/// ```
/// use brightkiln::data::{BinaryReader, Document, Event, ReadOptions, Step, WriteOptions};
///
/// let doc = Document::parse_json("[1, \"two\"]").unwrap();
/// let bytes = doc.to_binary(doc.root(), &WriteOptions::default()).unwrap();
/// let mut r = BinaryReader::new(&ReadOptions::default());
/// let mut events = Vec::new();
/// for piece in bytes.chunks(3) {
///     r.feed(piece).unwrap();
///     while let Step::Event(e, _) = r.next().unwrap() {
///         events.push(e);
///     }
/// }
/// r.finish();
/// assert_eq!(r.next().unwrap(), Step::End);
/// assert_eq!(events, [Event::StartArray, Event::Int(1), Event::String("two".into()), Event::EndArray]);
/// ```
pub struct BinaryReader {
    opts: ReadOptions,
    buf: Vec<u8>,
    at: usize,
    /// Offset in the data of `buf[0]`.
    base: u64,
    fed: u64,
    finished: bool,
    failed: Option<DataError>,
    flags: u8,
    st: St,
    table: Vec<Box<str>>,
    stack: Vec<Ctx>,
    /// An object key was read; its value comes next.
    want_value: bool,
    root_done: bool,
    crc: u32,
    /// Bytes needed from `at` before parsing again is worth trying.
    need: usize,
    pending: Option<PendingElem>,
    attr_pos: Vec<Pos>,
}

impl BinaryReader {
    /// A reader with these options (limits and duplicates apply; `multiple` comes from the data itself).
    pub fn new(opts: &ReadOptions) -> BinaryReader {
        BinaryReader {
            opts: *opts,
            buf: Vec::new(),
            at: 0,
            base: 0,
            fed: 0,
            finished: false,
            failed: None,
            flags: 0,
            st: St::Header,
            table: Vec::new(),
            stack: Vec::new(),
            want_value: false,
            root_done: false,
            crc: 0,
            need: 0,
            pending: None,
            attr_pos: Vec::new(),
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
            self.base += self.at as u64;
            self.at = 0;
        }
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Says the input is complete.
    pub fn finish(&mut self) {
        self.finished = true;
    }

    /// How many containers (arrays, objects, elements) are open.
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Where reading has got to: line 0, column 0 and the byte offset.
    pub fn position(&self) -> Pos {
        Pos { line: 0, column: 0, offset: self.base + self.at as u64 }
    }

    /// Whether the data is a run of values (its root reads as an array of them); false until the header is read.
    pub fn is_multiple(&self) -> bool {
        self.flags & F_MULTIPLE != 0
    }

    /// Whether the data holds source positions; false until the header is read.
    pub fn has_positions(&self) -> bool {
        self.flags & F_POSITIONS != 0
    }

    /// Whether the data ends with a checksum (checked at the end); false until the header is read.
    pub fn has_checksum(&self) -> bool {
        self.flags & F_CHECKSUM != 0
    }

    /// The positions of the attributes of the last [`Event::StartElement`], in order.
    pub fn attr_positions(&self) -> &[Pos] {
        &self.attr_pos
    }

    /// The next event, [`Step::NeedMore`] when the input fed so far is used up, or [`Step::End`]. After an error
    /// every call gives the same error.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Step, DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let r = self.step();
        if let Err(e) = &r {
            self.failed = Some(e.clone());
        }
        r
    }

    fn eof(&self) -> DataError {
        bad_at(self.base + self.buf.len() as u64, EOF)
    }

    /// The end of the bytes values may be read from: with several values and a checksum, the last 4 bytes are
    /// held back for the trailer.
    fn avail_end(&self) -> usize {
        if self.st == St::Body && self.flags & (F_MULTIPLE | F_CHECKSUM) == F_MULTIPLE | F_CHECKSUM {
            self.buf.len().saturating_sub(4).max(self.at)
        } else {
            self.buf.len()
        }
    }

    fn consume(&mut self, to: usize, count: bool) {
        if count {
            self.crc = crc32_update(self.crc, &self.buf[self.at..to]);
        }
        self.at = to;
    }

    fn step(&mut self) -> Result<Step, DataError> {
        loop {
            match self.st {
                St::Header => {
                    let have = &self.buf[self.at..];
                    let n = have.len().min(4);
                    if have[..n] != MAGIC[..n] {
                        return Err(DataError::plain("not brightkiln binary data"));
                    }
                    if have.len() < 6 {
                        if self.finished {
                            return Err(if have.is_empty() {
                                DataError::plain("not brightkiln binary data")
                            } else {
                                self.eof()
                            });
                        }
                        return Ok(Step::NeedMore);
                    }
                    let version = have[4];
                    if version == 0 {
                        return Err(bad_at(4, "unsupported binary format version 0"));
                    }
                    if version > VERSION {
                        return Err(bad_at(4, format!("binary data of format {version} is newer than this library")));
                    }
                    let flags = have[5];
                    let unknown = flags & !F_KNOWN;
                    if unknown != 0 {
                        return Err(bad_at(5, format!("unknown binary flags 0x{unknown:02x}")));
                    }
                    self.flags = flags;
                    self.consume(self.at + 6, true);
                    self.st = St::Body;
                }
                St::Body => {
                    if self.stack.is_empty() && self.pending.is_none() && !self.want_value {
                        if !self.is_multiple() {
                            if self.root_done {
                                self.st = St::Trailer;
                                continue;
                            }
                        } else if self.at >= self.avail_end() {
                            if self.finished {
                                self.st = St::Trailer;
                                continue;
                            }
                            return Ok(Step::NeedMore);
                        }
                    }
                    if self.avail_end() - self.at < self.need {
                        if self.finished {
                            return Err(self.eof());
                        }
                        return Ok(Step::NeedMore);
                    }
                    if let Some(step) = self.parse_one()? {
                        return Ok(step);
                    }
                }
                St::Trailer => {
                    if self.has_checksum() {
                        if self.buf.len() - self.at < 4 {
                            if self.finished {
                                return Err(self.eof());
                            }
                            return Ok(Step::NeedMore);
                        }
                        let mut b = [0u8; 4];
                        b.copy_from_slice(&self.buf[self.at..self.at + 4]);
                        if u32::from_le_bytes(b) != self.crc {
                            return Err(bad_at(self.base + self.at as u64, "the checksum does not match"));
                        }
                        self.consume(self.at + 4, false);
                    }
                    self.st = St::Done;
                }
                St::Done => {
                    if self.at < self.buf.len() {
                        return Err(bad_at(self.base + self.at as u64, "unexpected data after the value"));
                    }
                    return Ok(if self.finished { Step::End } else { Step::NeedMore });
                }
            }
        }
    }

    /// Parses one item. `Some(step)` is returned to the caller; `None` means go on (an attribute was read).
    fn parse_one(&mut self) -> Result<Option<Step>, DataError> {
        let positions = self.has_positions();
        let end = self.avail_end();
        let top = self.stack.last().copied();
        let (res, i, added) = {
            let mut cur = Cur {
                b: &self.buf[..end],
                i: self.at,
                base: self.base,
                table: &self.table,
                added: Vec::new(),
                max_string: self.opts.limits.max_string,
            };
            let res = if let Some(p) = &self.pending {
                attr(&mut cur, p.space, positions)
            } else if top == Some(Ctx::Object) && !self.want_value {
                key(&mut cur)
            } else {
                value(&mut cur, positions).map(|(item, at)| Got::Value(item, at))
            };
            (res, cur.i, cur.added)
        };
        let got = match res {
            Ok(g) => g,
            Err(Fail::Bad(e)) => return Err(e),
            Err(Fail::Short(n)) => {
                if self.finished {
                    return Err(self.eof());
                }
                self.need = n - self.at;
                return Ok(Some(Step::NeedMore));
            }
        };
        self.need = 0;
        self.consume(i, true);
        self.table.extend(added);
        let step = match got {
            Got::Attr(name, value, pos, at) => {
                let Some(p) = self.pending.as_mut() else { return Ok(None) };
                if !p.seen.insert(name.clone()) {
                    return Err(bad_at(at, format!("duplicate attribute {}", quoted(&name))));
                }
                p.attrs.push((name, value));
                p.attr_pos.push(pos);
                if (p.attrs.len() as u64) < p.count {
                    return Ok(None);
                }
                let Some(p) = self.pending.take() else { return Ok(None) };
                self.open_element(p)
            }
            Got::Key(None, _) => {
                self.close();
                Step::Event(Event::EndObject, Pos::default())
            }
            Got::Key(Some(k), at) => {
                self.want_value = true;
                Step::Event(Event::Key(k), Pos { line: 0, column: 0, offset: at })
            }
            Got::Value(Item::End, at) => {
                if self.want_value {
                    return Err(bad_at(at, "expected an object value, found an end marker"));
                }
                let event = match top {
                    Some(Ctx::Array) => Event::EndArray,
                    Some(Ctx::Element) => Event::EndElement,
                    _ => return Err(bad_at(at, "an end marker outside a container")),
                };
                self.close();
                Step::Event(event, Pos::default())
            }
            Got::Value(Item::Element { space, name, pos, count }, at) => {
                let limits = self.opts.limits;
                match space {
                    // (the list of a page's top nodes is a level here, and none when HTML is read)
                    Some(_) => self.check_depth(at, limits.html_depth(), 1)?,
                    None => self.check_depth(at, limits.max_depth, 0)?,
                }
                self.want_value = false;
                let max = self.opts.limits.max_nodes;
                if count >= max as u64 {
                    return Err(bad_at(at, format!("the document has more nodes than the limit of {max}")));
                }
                let (attrs, attr_pos, seen) = Default::default();
                let p = PendingElem { space, name, pos, count, attrs, attr_pos, seen };
                if count == 0 {
                    self.open_element(p)
                } else {
                    self.pending = Some(p);
                    return Ok(None);
                }
            }
            Got::Value(Item::Event(ev, pos), at) => {
                self.want_value = false;
                match ev {
                    Event::StartArray => {
                        self.check_depth(at, self.opts.limits.max_depth, 0)?;
                        self.stack.push(Ctx::Array);
                    }
                    Event::StartObject => {
                        self.check_depth(at, self.opts.limits.max_depth, 0)?;
                        self.stack.push(Ctx::Object);
                    }
                    _ => {
                        if self.stack.is_empty() {
                            self.root_done = true;
                        }
                    }
                }
                Step::Event(ev, pos)
            }
        };
        Ok(Some(step))
    }

    fn check_depth(&self, at: u64, max: usize, more: usize) -> Result<(), DataError> {
        if self.stack.len() >= max.saturating_add(more) {
            return Err(bad_at(at, format!("nesting is deeper than the limit of {max}")));
        }
        Ok(())
    }

    fn close(&mut self) {
        self.stack.pop();
        if self.stack.is_empty() {
            self.root_done = true;
        }
    }

    fn open_element(&mut self, p: PendingElem) -> Step {
        self.stack.push(Ctx::Element);
        self.attr_pos = p.attr_pos;
        let PendingElem { space, name, attrs, pos, .. } = p;
        let event = match space {
            Some(namespace) => Event::StartHtmlElement { namespace, name, attrs },
            None => Event::StartElement { name, attrs },
        };
        Step::Event(event, pos)
    }
}

fn build(
    opts: &ReadOptions,
    mut more: impl FnMut(&mut BinaryReader) -> Result<(), DataError>,
) -> Result<Document, DataError> {
    let mut r = BinaryReader::new(opts);
    let mut doc = Document::empty();
    let mut stack: Vec<NodeId> = Vec::new();
    let mut key: Option<(Box<str>, Pos)> = None;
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
        if doc.node_count() == 0 && r.is_multiple() {
            stack.push(doc.alloc(Data::Array(Vec::new()), 0, Pos::default())?);
        }
        let mut need = 1;
        let data = match event {
            Event::Key(k) => {
                key = Some((k.into_boxed_str(), pos));
                continue;
            }
            Event::EndObject | Event::EndArray | Event::EndElement => {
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
            Event::Bytes(b) => Data::Bytes(b.into_boxed_slice()),
            Event::StartElement { .. } | Event::StartHtmlElement { .. } => {
                let (space, name, attrs) = event.element();
                need += attrs.len();
                let ps = r.attr_positions();
                let attrs = attrs
                    .into_iter()
                    .enumerate()
                    .map(|(i, (n, v))| Attr {
                        name: n.into_boxed_str(),
                        value: v.into_boxed_str(),
                        pos: ps.get(i).copied().unwrap_or_default(),
                    })
                    .collect();
                Data::Element(Box::new(Elem { space, name: name.into_boxed_str(), attrs, children: Vec::new() }))
            }
            Event::Comment(t) => Data::Comment(t.into_boxed_str()),
            Event::CData(t) => Data::Cdata(t.into_boxed_str()),
            Event::Instruction { target, data } => Data::Instruction(target.into_boxed_str(), data.into_boxed_str()),
            Event::Doctype(t) => Data::Doctype(t.into_boxed_str()),
        };
        let max = opts.limits.max_nodes;
        if doc.node_count().saturating_add(attrs_total).saturating_add(need) > max {
            return Err(DataError::at(pos, format!("the document has more nodes than the limit of {max}")));
        }
        attrs_total += need - 1;
        let container = matches!(data, Data::Object(_) | Data::Array(_) | Data::Element(_));
        let id = match stack.last() {
            None => doc.alloc(data, 0, pos)?,
            Some(&parent) => doc.add_child(parent, key.take(), data, pos, opts.duplicates)?,
        };
        if container {
            stack.push(id);
        }
    }
    if doc.node_count() == 0 {
        doc.alloc(Data::Array(Vec::new()), 0, Pos::default())?;
    }
    Ok(doc)
}

impl Document {
    /// The node (and everything under it) in brightkiln's binary form.
    ///
    /// Every node kind is kept exactly: ints, floats to the bit (NaN payloads, infinities and `-0.0` too),
    /// bignum text, bytes, key order and repeated keys, XML and HTML elements with their attributes, comments, CDATA,
    /// instructions and DOCTYPEs. [`WriteOptions::checksum`] (on by default) ends the data with a CRC-32 and
    /// [`WriteOptions::binary_positions`] keeps every node's source position; the text options don't apply.
    ///
    /// Byte layout (format version 1, little-endian):
    ///
    /// - Header: `BKDT`, the version byte `0x01`, a flags byte (bit 0: several values follow, read as an array;
    ///   bit 1: positions; bit 2: a 4-byte CRC-32 trailer of every byte before it). Other versions and unknown
    ///   flag bits are refused.
    /// - Numbers and lengths are LEB128 varints (ints zigzag-encoded), at most 10 bytes.
    /// - Each value starts with a tag byte (followed, with positions, by line, column and offset varints):
    ///   `01` null, `02` false, `03` true, `04` int, `05` float (8 bytes of f64 bits), `06` bignum (length and
    ///   text), `07` string (length and UTF-8), `08` bytes (length and bytes), `09` string through the string
    ///   table, `0A` array (values then `1F`), `0B` object (entries, then a key reference of 0), `0C` element
    ///   (name, attribute count, each attribute's name and value (and position), children, then `1F`), `0D`
    ///   comment, `0E` CDATA, `0F` DOCTYPE (each length and UTF-8), `10` instruction (target, then the data's
    ///   length and UTF-8), `11`, `12` and `13` HTML, SVG and MathML elements of an HTML document (each as `0C`; from
    ///   0.37, and an older brightkiln refuses them as unknown), `1F` end, and `80` to `FF` the ints -32 to 95 in the tag itself.
    /// - String table: keys, element and attribute names, instruction targets and tag-`09` strings are
    ///   references: 0 is a new string written inline (length and UTF-8), `n` is the `n`-th table entry. Object
    ///   keys add one (0 ends the object). A new string joins the table when it has at most 255 bytes and the
    ///   table has fewer than 65536 entries. The writer sends string values of up to 32 bytes through the table.
    ///
    /// ```
    /// use brightkiln::data::{Document, ReadOptions, WriteOptions};
    ///
    /// let doc = Document::parse_json(r#"{"hp": 7, "tags": ["a", "a"]}"#).unwrap();
    /// let plain = WriteOptions { checksum: false, ..WriteOptions::default() };
    /// let bytes = doc.to_binary(doc.root(), &plain).unwrap();
    /// assert_eq!(
    ///     bytes,
    ///     [
    ///         b'B', b'K', b'D', b'T', 1, 0, // header: version 1, no flags
    ///         0x0B, // object
    ///         1, 2, b'h', b'p', 0x80 + 7 + 32, // new key "hp" (table entry 0), the int 7
    ///         1, 4, b't', b'a', b'g', b's', 0x0A, // new key "tags" (entry 1), an array
    ///         0x09, 0, 1, b'a', 0x09, 3, // "a" new (entry 2), then "a" from entry 2
    ///         0x1F, 0, // end of the array, end of the object
    ///     ]
    /// );
    /// let back = Document::read_binary(&bytes, &ReadOptions::default()).unwrap();
    /// assert!(back.same(back.root(), &doc, doc.root()));
    /// ```
    pub fn to_binary(&self, id: NodeId, opts: &WriteOptions) -> Result<Vec<u8>, DataError> {
        encode(self, id, opts, None)
    }

    /// Writes the node in the binary form to a stream, a piece at a time.
    pub fn write_binary(
        &self,
        id: NodeId,
        mut dest: impl std::io::Write,
        opts: &WriteOptions,
    ) -> Result<(), DataError> {
        encode(self, id, opts, Some(&mut dest)).map(|_| ())
    }

    /// Writes the whole document as a binary file.
    pub fn save_binary(&self, path: impl AsRef<Path>, opts: &WriteOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let file = std::fs::File::create(path)
            .map_err(|e| DataError::plain(format!("could not create {}: {e}", path.display())))?;
        let mut w = std::io::BufWriter::new(file);
        self.write_binary(self.root(), &mut w, opts)
            .map_err(|e| DataError { message: format!("could not write {}: {}", path.display(), e.message), ..e })
    }

    /// Reads the binary form. The checksum (when the data has one) is checked; positions come from the data (or
    /// are line 0 with the byte offset); [`ReadOptions::duplicates`] and the limits apply, and whether the root is
    /// one value or an array of several comes from the data.
    pub fn read_binary(bytes: &[u8], opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_binary_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_binary_run(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<Document, DataError> {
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

    /// Reads the binary form from a stream (a file, a socket) a piece at a time.
    pub fn read_binary_from(src: impl std::io::Read, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_binary_from_run(src, opts, &Runner::default())
    }

    pub(crate) fn read_binary_from_run(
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

    /// Reads a binary file.
    pub fn load_binary(path: impl AsRef<Path>, opts: &ReadOptions) -> Result<Document, DataError> {
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        Document::read_binary_from(file, opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_check_value() {
        assert_eq!(crc32_update(0, b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_update(crc32_update(0, b"1234"), b"56789"), 0xCBF4_3926);
    }

    #[test]
    fn zigzag_round_trip() {
        for i in [0, 1, -1, 63, -64, i64::MAX, i64::MIN] {
            assert_eq!(unzigzag(zigzag(i)), i);
        }
        assert_eq!(zigzag(-1), 1);
        assert_eq!(zigzag(1), 2);
    }
}
