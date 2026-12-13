//! CSV: a pull reader fed in chunks, building a [`Document`] of rows, and a writer.

use super::base64::base64_encode;
use super::error::{DataError, Pos};
use super::json::{infer_event, quote_json, Event, Step};
use super::tree::{Data, Document, NodeId, NO_NODE};
use super::{CsvOptions, Duplicates, LineEnding, NonFinite, ReadOptions, WriteOptions};
use crate::imaging::Runner;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

/// Input is handed to the reader, and output to a writer, in pieces of this size.
const CHUNK: usize = 64 * 1024;

/// One step of CSV, from [`CsvReader::next`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CsvEvent {
    /// A field's text (quotes removed, doubled quotes undone) and whether it was quoted.
    Field {
        /// The field's text.
        text: String,
        /// Whether it was in quotes.
        quoted: bool,
    },
    /// The end of a row (at its line end, or at the end of the input).
    EndRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    RowStart,
    FieldStart,
    Unquoted,
    Quoted,
    QuoteSeen,
    Comment,
    Done,
}

enum Peek {
    Char(char, usize),
    More,
    Eof,
}

/// Checks the separator, quote and comment characters.
pub(crate) fn check_options(o: &CsvOptions) -> Result<(), DataError> {
    let line = |c: char| c == '\n' || c == '\r';
    if line(o.separator) {
        return Err(DataError::plain("the CSV separator cannot be a line end"));
    }
    if line(o.quote) {
        return Err(DataError::plain("the CSV quote cannot be a line end"));
    }
    if o.separator == o.quote {
        return Err(DataError::plain("the CSV separator and quote must differ"));
    }
    if let Some(c) = o.comment {
        if line(c) || c == o.separator || c == o.quote {
            return Err(DataError::plain(
                "the CSV comment character must differ from the separator and quote and not be a line end",
            ));
        }
    }
    Ok(())
}

fn shown(c: char) -> String {
    format!("'{}'", c.escape_debug())
}

/// A CSV pull reader in the shape of [`JsonReader`](super::JsonReader): input is pushed in with
/// [`feed`](CsvReader::feed) (any split, even inside a field or a character) and [`CsvEvent`]s are pulled out with
/// [`next`](CsvReader::next): a [`CsvEvent::Field`] per field and a [`CsvEvent::EndRow`] per row. Events and errors
/// are the same however the input was split, and memory is bounded by the largest field (itself capped by
/// [`Limits::max_string`](super::Limits)).
///
/// The options are [`ReadOptions::csv`]: the separator, quote and comment characters; reading accepts `\n`,
/// `\r\n` and `\r` line ends. A quoted field may hold separators and line ends, and a doubled quote stands for one
/// quote; a quote inside an unquoted field, or anything but a separator or line end after a closing quote, is an
/// error. A UTF-8 byte order mark at the start is skipped. Blank lines are skipped
/// ([`CsvOptions::skip_blank`]), and so are lines starting with the comment character, if one is set. Headers and
/// typing are the tree's business ([`Document::read_csv`]): the reader gives text. After an error every call
/// returns that error again.
///
/// ```
/// use brightkiln::data::{CsvEvent, CsvReader, ReadOptions, Step};
///
/// let mut r = CsvReader::new(&ReadOptions::default());
/// r.feed(b"name,note\nShip,\"fast, \"\"red\"\"").unwrap();
/// r.feed(b"\"\n").unwrap();
/// r.finish();
/// let mut fields = Vec::new();
/// while let Step::Event(e, pos) = r.next().unwrap() {
///     if let CsvEvent::Field { text, .. } = e {
///         fields.push((text, pos.line, pos.column));
///     }
/// }
/// assert_eq!(fields[3], ("fast, \"red\"".to_string(), 2, 6));
/// ```
#[derive(Debug)]
pub struct CsvReader {
    opts: ReadOptions,
    buf: Vec<u8>,
    at: usize,
    finished: bool,
    here: Pos,
    /// The last character used was `\r` (a `\n` after it starts no new line).
    last_cr: bool,
    /// A row or line ended at a `\r`: a `\n` right after it belongs to that line end.
    eat_lf: bool,
    fed: u64,
    started: bool,
    state: State,
    field: String,
    field_pos: Pos,
    queued: Option<(CsvEvent, Pos)>,
    failed: Option<DataError>,
}

impl CsvReader {
    /// A reader with nothing fed yet.
    pub fn new(opts: &ReadOptions) -> CsvReader {
        CsvReader {
            opts: *opts,
            buf: Vec::new(),
            at: 0,
            finished: false,
            here: Pos::start(),
            last_cr: false,
            eat_lf: false,
            fed: 0,
            started: false,
            state: State::RowStart,
            field: String::new(),
            field_pos: Pos::start(),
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

    /// Where the reader is: the first byte it has not used.
    pub fn position(&self) -> Pos {
        self.here
    }

    /// The next event, [`Step::NeedMore`] or [`Step::End`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Step<CsvEvent>, DataError> {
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

    fn peek(&self) -> Result<Peek, DataError> {
        let rest = &self.buf[self.at..];
        let Some(&lead) = rest.first() else {
            return Ok(if self.finished { Peek::Eof } else { Peek::More });
        };
        let len = match lead {
            0..=0x7F => return Ok(Peek::Char(lead as char, 1)),
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return Err(DataError::at(self.here, "invalid UTF-8")),
        };
        if rest.len() < len {
            // Fail as soon as a byte that is there is wrong, so a split changes nothing.
            if self.finished || std::str::from_utf8(rest).is_err_and(|e| e.error_len().is_some()) {
                return Err(DataError::at(self.here, "invalid UTF-8"));
            }
            return Ok(Peek::More);
        }
        match std::str::from_utf8(&rest[..len]) {
            Ok(s) => Ok(Peek::Char(s.chars().next().unwrap_or('\0'), len)),
            Err(_) => Err(DataError::at(self.here, "invalid UTF-8")),
        }
    }

    fn take(&mut self, c: char, len: usize) {
        self.at += len;
        self.here.offset += len as u64;
        match c {
            '\n' if self.last_cr => {}
            '\n' | '\r' => {
                self.here.line += 1;
                self.here.column = 1;
            }
            _ => self.here.column += 1,
        }
        self.last_cr = c == '\r';
    }

    /// Uses a line end that ends a row or line.
    fn take_end(&mut self, c: char) {
        self.take(c, 1);
        self.eat_lf = c == '\r';
        self.state = State::RowStart;
    }

    fn push(&mut self, c: char) -> Result<(), DataError> {
        self.field.push(c);
        let max = self.opts.limits.max_string;
        if self.field.len() > max {
            return Err(DataError::at(self.field_pos, format!("a field is longer than the limit of {max} bytes")));
        }
        Ok(())
    }

    fn field(&mut self, quoted: bool) -> Step<CsvEvent> {
        Step::Event(CsvEvent::Field { text: std::mem::take(&mut self.field), quoted }, self.field_pos)
    }

    fn step(&mut self) -> Result<Step<CsvEvent>, DataError> {
        if let Some((e, p)) = self.queued.take() {
            return Ok(Step::Event(e, p));
        }
        if !self.started {
            check_options(&self.opts.csv)?;
            let rest = &self.buf[self.at..];
            if rest.len() < 3 && !self.finished && b"\xEF\xBB\xBF".starts_with(rest) {
                return Ok(Step::NeedMore);
            }
            if rest.starts_with(b"\xEF\xBB\xBF") {
                self.at += 3;
                self.here.offset += 3;
            }
            self.started = true;
        }
        let o = self.opts.csv;
        loop {
            let (c, len) = match self.peek()? {
                Peek::Char(c, len) => (c, len),
                Peek::More => return Ok(Step::NeedMore),
                Peek::Eof => return self.at_end(),
            };
            if self.eat_lf {
                self.eat_lf = false;
                if c == '\n' {
                    self.take(c, 1);
                    continue;
                }
            }
            let end = c == '\n' || c == '\r';
            match self.state {
                State::Done => return Ok(Step::End),
                State::RowStart => {
                    if o.comment == Some(c) {
                        self.take(c, len);
                        self.state = State::Comment;
                    } else if end {
                        let pos = self.here;
                        self.take_end(c);
                        if !o.skip_blank {
                            self.queued = Some((CsvEvent::EndRow, pos));
                            return Ok(Step::Event(CsvEvent::Field { text: String::new(), quoted: false }, pos));
                        }
                    } else {
                        self.state = State::FieldStart;
                    }
                }
                State::FieldStart => {
                    self.field_pos = self.here;
                    if c == o.quote {
                        self.take(c, len);
                        self.state = State::Quoted;
                    } else if c == o.separator {
                        self.take(c, len);
                        return Ok(self.field(false));
                    } else if end {
                        let pos = self.here;
                        self.take_end(c);
                        self.queued = Some((CsvEvent::EndRow, pos));
                        return Ok(self.field(false));
                    } else {
                        self.state = State::Unquoted;
                    }
                }
                State::Unquoted => {
                    if c == o.separator {
                        self.take(c, len);
                        self.state = State::FieldStart;
                        return Ok(self.field(false));
                    } else if end {
                        let pos = self.here;
                        self.take_end(c);
                        self.queued = Some((CsvEvent::EndRow, pos));
                        return Ok(self.field(false));
                    } else if c == o.quote {
                        return Err(DataError::at(
                            self.here,
                            "a quote inside an unquoted field (quote the whole field and double the quote)",
                        ));
                    }
                    self.push(c)?;
                    self.take(c, len);
                }
                State::Quoted => {
                    if c == o.quote {
                        self.state = State::QuoteSeen;
                    } else {
                        self.push(c)?;
                    }
                    self.take(c, len);
                }
                State::QuoteSeen => {
                    if c == o.quote {
                        self.push(c)?;
                        self.take(c, len);
                        self.state = State::Quoted;
                    } else if c == o.separator {
                        self.take(c, len);
                        self.state = State::FieldStart;
                        return Ok(self.field(true));
                    } else if end {
                        let pos = self.here;
                        self.take_end(c);
                        self.queued = Some((CsvEvent::EndRow, pos));
                        return Ok(self.field(true));
                    } else {
                        return Err(DataError::at(
                            self.here,
                            format!("expected a separator or a line end after the closing quote, found {}", shown(c)),
                        ));
                    }
                }
                State::Comment => {
                    if end {
                        self.take_end(c);
                    } else {
                        self.take(c, len);
                    }
                }
            }
        }
    }

    fn at_end(&mut self) -> Result<Step<CsvEvent>, DataError> {
        let pos = self.here;
        let state = std::mem::replace(&mut self.state, State::Done);
        let quoted = match state {
            State::RowStart | State::Comment | State::Done => return Ok(Step::End),
            State::Quoted => return Err(DataError::at(self.field_pos, "a quoted field is not closed")),
            State::FieldStart => {
                self.field_pos = pos;
                false
            }
            State::Unquoted => false,
            State::QuoteSeen => true,
        };
        self.queued = Some((CsvEvent::EndRow, pos));
        Ok(self.field(quoted))
    }
}

/// A field's node: typed by [`CsvOptions::infer`] when it was not quoted.
fn field_data(text: String, quoted: bool, infer: bool) -> Data {
    if infer && !quoted {
        if text.is_empty() {
            return Data::Null;
        }
        match infer_event(&text) {
            Some(Event::Bool(b)) => return Data::Bool(b),
            Some(Event::Int(i)) => return Data::Int(i),
            Some(Event::Float(f)) => return Data::Float(f),
            Some(Event::BigNum(t)) => return Data::BigNum(t.into_boxed_str()),
            _ => {}
        }
    }
    Data::Str(text.into_boxed_str())
}

pub(crate) type Row = Vec<(String, bool, Pos)>;

/// Turns finished rows into nodes: the header row, width checks and field typing shared by the tree reader and
/// the C reader's one-document-per-row mode.
pub(crate) struct Rows {
    o: CsvOptions,
    dup: Duplicates,
    max_nodes: usize,
    header: Option<Vec<Box<str>>>,
    width: Option<usize>,
}

impl Rows {
    pub(crate) fn new(opts: &ReadOptions) -> Rows {
        Rows { o: opts.csv, dup: opts.duplicates, max_nodes: opts.limits.max_nodes, header: None, width: None }
    }

    /// Adds one finished row under `parent`, or as the root of `doc` when `parent` is `None`. Gives `None` for
    /// the header row (which makes no node).
    pub(crate) fn add(
        &mut self,
        fields: Row,
        doc: &mut Document,
        parent: Option<NodeId>,
    ) -> Result<Option<NodeId>, DataError> {
        let start = fields.first().map_or(Pos::start(), |f| f.2);
        if self.o.header && self.header.is_none() {
            if self.dup == Duplicates::Error {
                let mut seen = HashSet::new();
                for (t, _, p) in &fields {
                    if !seen.insert(t.as_str()) {
                        return Err(DataError::at(*p, format!("duplicate column name {}", quote_json(t))));
                    }
                }
            }
            self.header = Some(fields.into_iter().map(|f| f.0.into_boxed_str()).collect());
            return Ok(None);
        }
        let expected = match &self.header {
            Some(h) => h.len(),
            None => *self.width.get_or_insert(fields.len()),
        };
        if !self.o.ragged && fields.len() != expected {
            let what = if self.header.is_some() { "the header has" } else { "the first row has" };
            let s = if fields.len() == 1 { "" } else { "s" };
            return Err(DataError::at(start, format!("this row has {} field{s}, but {what} {expected}", fields.len())));
        }
        let max = self.max_nodes;
        if doc.node_count().saturating_add(1 + fields.len()) > max {
            return Err(DataError::at(start, format!("the document has more nodes than the limit of {max}")));
        }
        let data = if self.header.is_some() { Data::Object(Default::default()) } else { Data::Array(Vec::new()) };
        let id = match parent {
            Some(p) => doc.add_child(p, None, data, start, self.dup)?,
            None => doc.alloc(data, 0, start)?,
        };
        for (i, (text, quoted, pos)) in fields.into_iter().enumerate() {
            let key = self.header.as_ref().map(|h| match h.get(i) {
                Some(k) => (k.clone(), pos),
                None => ((i + 1).to_string().into_boxed_str(), pos),
            });
            doc.add_child(id, key, field_data(text, quoted, self.o.infer), pos, self.dup)?;
        }
        Ok(Some(id))
    }
}

fn build(
    opts: &ReadOptions,
    mut more: impl FnMut(&mut CsvReader) -> Result<(), DataError>,
) -> Result<Document, DataError> {
    let mut r = CsvReader::new(opts);
    let mut doc = Document::empty();
    let root = doc.alloc(Data::Array(Vec::new()), 0, Pos::start())?;
    let mut row: Row = Vec::new();
    let mut rows = Rows::new(opts);
    loop {
        match r.next()? {
            Step::NeedMore => more(&mut r)?,
            Step::End => break,
            Step::Event(CsvEvent::Field { text, quoted }, pos) => row.push((text, quoted, pos)),
            Step::Event(CsvEvent::EndRow, _) => {
                rows.add(std::mem::take(&mut row), &mut doc, Some(root))?;
            }
        }
    }
    Ok(doc)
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

/// Writes `s` as a field, quoted when it must be (or always, with `quote_all`). `typed` also quotes text that
/// [`CsvOptions::infer`] would read as something other than this string.
pub(crate) fn put_str(out: &mut String, s: &str, first: bool, typed: bool, o: &WriteOptions) -> Result<(), DataError> {
    let c = &o.csv;
    if o.ascii_only && !s.is_ascii() {
        return Err(DataError::plain("CSV has no escapes for non-ASCII text (ascii_only)"));
    }
    let edge = |ch: Option<char>| matches!(ch, Some(' ' | '\t'));
    let quote = c.quote_all
        || s.is_empty()
        || s.chars().any(|ch| ch == c.separator || ch == c.quote || ch == '\n' || ch == '\r')
        || edge(s.chars().next())
        || edge(s.chars().next_back())
        || (first && (s.starts_with('\u{feff}') || c.comment.is_some_and(|m| s.starts_with(m))))
        || (typed && infer_event(s).is_some());
    if !quote {
        out.push_str(s);
        return Ok(());
    }
    out.push(c.quote);
    for ch in s.chars() {
        if ch == c.quote {
            out.push(ch);
        }
        out.push(ch);
    }
    out.push(c.quote);
    Ok(())
}

fn put_cell(
    doc: &Document,
    cell: Option<NodeId>,
    first: bool,
    o: &WriteOptions,
    out: &mut String,
) -> Result<(), DataError> {
    let Some(id) = cell else { return Ok(()) };
    match doc.data(id).ok_or_else(|| DataError::plain(NO_NODE))? {
        Data::Dead => return Err(DataError::plain(NO_NODE)),
        Data::Null => {}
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
                return Err(DataError::plain("CSV cannot hold NaN or infinity (NonFinite::Null writes an empty field)"))
            }
        },
        Data::BigNum(t) => out.push_str(t),
        Data::Str(s) => put_str(out, s, first, true, o)?,
        Data::Bytes(b) => put_str(out, &base64_encode(b), first, true, o)?,
        Data::Array(_) | Data::Object(_) => return Err(DataError::plain("a field cannot hold an array or object")),
        Data::Element(_) | Data::Comment(_) | Data::Cdata(_) | Data::Instruction(..) | Data::Doctype(_) => {
            let kind = doc.kind(id).map_or("xml", |k| k.name());
            return Err(DataError::plain(format!("a {kind} node cannot be written as CSV")));
        }
    }
    Ok(())
}

fn write_row(
    doc: &Document,
    cells: &[Option<NodeId>],
    n: usize,
    o: &WriteOptions,
    out: &mut Out,
) -> Result<(), DataError> {
    let at = |e: DataError| DataError::plain(format!("row {n}: {}", e.message));
    let start = out.text.len();
    for (i, &cell) in cells.iter().enumerate() {
        if i > 0 {
            out.text.push(o.csv.separator);
        }
        put_cell(doc, cell, i == 0, o, &mut out.text).map_err(at)?;
    }
    if out.text.len() == start && o.csv.skip_blank {
        return Err(at(DataError::plain(
            "a single empty field writes a blank line, which reading skips (turn skip_blank off to keep it)",
        )));
    }
    out.text.push_str(line_end(o));
    out.flush(false)
}

pub(crate) fn line_end(o: &WriteOptions) -> &'static str {
    match o.csv.line_ending {
        LineEnding::Lf => "\n",
        LineEnding::CrLf => "\r\n",
    }
}

fn write_csv_tree(doc: &Document, id: NodeId, o: &WriteOptions, out: &mut Out) -> Result<(), DataError> {
    check_options(&o.csv)?;
    let rows = match doc.data(id) {
        Some(Data::Array(a)) => a,
        Some(Data::Dead) | None => return Err(DataError::plain(NO_NODE)),
        _ => return Err(DataError::plain("CSV is written from an array of rows (arrays or objects)")),
    };
    let mut objects = None;
    for (i, &r) in rows.iter().enumerate() {
        let obj = match doc.data(r) {
            Some(Data::Object(_)) => true,
            Some(Data::Array(_)) => false,
            _ => return Err(DataError::plain(format!("row {}: a row must be an array or object", i + 1))),
        };
        if objects.is_some_and(|was| was != obj) {
            return Err(DataError::plain("the rows must be all arrays or all objects"));
        }
        objects = Some(obj);
    }
    if objects != Some(true) {
        for (i, &r) in rows.iter().enumerate() {
            let Some(Data::Array(items)) = doc.data(r) else { return Err(DataError::plain(NO_NODE)) };
            if items.is_empty() {
                return Err(DataError::plain(format!("row {}: a row with no fields cannot be written", i + 1)));
            }
            let cells: Vec<Option<NodeId>> = items.iter().map(|&c| Some(c)).collect();
            write_row(doc, &cells, i + 1, o, out)?;
        }
        return out.flush(true);
    }
    // The header: every key in first-seen order, a key repeated in a row taking as many columns.
    let mut cols: Vec<(&str, usize)> = Vec::new();
    let mut index: HashMap<(&str, usize), usize> = HashMap::new();
    for &r in rows {
        let Some(Data::Object(ob)) = doc.data(r) else { continue };
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (k, _) in &ob.entries {
            let n = seen.entry(k).or_insert(0);
            let key = (&**k, *n);
            *n += 1;
            if let std::collections::hash_map::Entry::Vacant(v) = index.entry(key) {
                v.insert(cols.len());
                cols.push(key);
            }
        }
    }
    if cols.is_empty() {
        return Err(DataError::plain("objects with no keys give no columns to write"));
    }
    if o.sort_keys {
        cols.sort_by_key(|c| c.0);
        index = cols.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    }
    for (i, (k, _)) in cols.iter().enumerate() {
        if i > 0 {
            out.text.push(o.csv.separator);
        }
        put_str(&mut out.text, k, i == 0, false, o).map_err(|e| DataError::plain(format!("header: {}", e.message)))?;
    }
    out.text.push_str(line_end(o));
    let mut cells: Vec<Option<NodeId>> = vec![None; cols.len()];
    for (i, &r) in rows.iter().enumerate() {
        let Some(Data::Object(ob)) = doc.data(r) else { return Err(DataError::plain(NO_NODE)) };
        cells.fill(None);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (k, c) in &ob.entries {
            let n = seen.entry(k).or_insert(0);
            if let Some(&col) = index.get(&(&**k, *n)) {
                cells[col] = Some(*c);
            }
            *n += 1;
        }
        write_row(doc, &cells, i + 1, o, out)?;
    }
    out.flush(true)
}

impl Document {
    /// Reads CSV text with the default [`ReadOptions`]: comma separated, no header, every field a string.
    ///
    /// The root is an array of rows: each an array of fields or, with [`CsvOptions::header`], an object keyed
    /// by the first row's names. With [`CsvOptions::infer`], unquoted fields are typed: empty is null, `true`
    /// and `false` are bools, and numbers in JSON's syntax are ints, floats or bignums (`007`, `+5`, `1.` and `NaN`
    /// stay strings). Every row must have as many fields as the first (or the header) unless
    /// [`CsvOptions::ragged`] is on; then, with a header, missing fields are left out and extra fields are keyed by
    /// their column number from 1.
    ///
    /// ```
    /// use brightkiln::data::{CsvOptions, Document, Kind, ReadOptions};
    ///
    /// let text = "name,hp,boss\nSlime,12,false\n\"Dragon, red\",900,true\n";
    /// let opts = ReadOptions { csv: CsvOptions { header: true, infer: true, ..CsvOptions::default() }, ..ReadOptions::default() };
    /// let doc = Document::read_csv(text.as_bytes(), &opts).unwrap();
    /// let rows = doc.node(doc.root()).unwrap();
    /// assert_eq!(rows.len(), 2);
    /// assert_eq!(rows.at(1).unwrap().get("name").unwrap().as_str(), Some("Dragon, red"));
    /// assert_eq!(rows.at(1).unwrap().get("hp").unwrap().as_i64(), Some(900));
    /// assert_eq!(rows.at(0).unwrap().get("boss").unwrap().kind(), Kind::Bool);
    ///
    /// let err = Document::parse_csv("a,b\n1,2,3\n").unwrap_err();
    /// assert_eq!(err.to_string(), "line 2, column 1: this row has 3 fields, but the first row has 2");
    /// ```
    pub fn parse_csv(text: &str) -> Result<Document, DataError> {
        Document::read_csv(text.as_bytes(), &ReadOptions::default())
    }

    /// Reads CSV from bytes (see [`Document::parse_csv`] and [`CsvOptions`]).
    pub fn read_csv(bytes: &[u8], opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_csv_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_csv_run(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<Document, DataError> {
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

    /// Reads CSV from a stream (a file, a socket) a piece at a time.
    pub fn read_csv_from(src: impl std::io::Read, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_csv_from_run(src, opts, &Runner::default())
    }

    pub(crate) fn read_csv_from_run(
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

    /// Reads a CSV file.
    pub fn load_csv(path: impl AsRef<Path>, opts: &ReadOptions) -> Result<Document, DataError> {
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        Document::read_csv_from(file, opts)
    }

    /// The node, an array of rows, as CSV text; every row ends with a line end ([`CsvOptions::line_ending`]).
    ///
    /// Rows are all arrays (written as they are) or all objects (a header row first: every key in first-seen
    /// order, sorted with [`WriteOptions::sort_keys`]; a missing field is written empty). A field must not be an
    /// array or object. Numbers and bools are written bare (floats in their shortest form, NaN and infinities per
    /// [`WriteOptions::non_finite`]), null as an empty field, bytes as base64. A string is quoted when it must be:
    /// when it is empty, holds the separator, the quote or a line end, starts or ends with a space or tab, starts
    /// the row with the comment character, or would be read as something else by [`CsvOptions::infer`] (`"12"`,
    /// `"true"`), so the text reads back to the same tree with or without `infer`. [`CsvOptions::quote_all`]
    /// quotes every string. A row of one empty field would be a blank line: an error while
    /// [`CsvOptions::skip_blank`] (which would skip it) is on.
    ///
    /// ```
    /// use brightkiln::data::{Document, Value, WriteOptions};
    ///
    /// let rows = Value::Array(vec![
    ///     Value::Array(vec!["plain".into(), "a, b".into(), "12".into(), 12.into(), Value::Null, "".into()]),
    /// ]);
    /// let doc = Document::from_value(&rows).unwrap();
    /// assert_eq!(doc.to_csv(doc.root(), &WriteOptions::default()).unwrap(), "plain,\"a, b\",\"12\",12,,\"\"\n");
    /// ```
    pub fn to_csv(&self, id: NodeId, opts: &WriteOptions) -> Result<String, DataError> {
        let mut out = Out { text: String::new(), sink: None };
        write_csv_tree(self, id, opts, &mut out)?;
        Ok(out.text)
    }

    /// Writes the node as CSV text (see [`Document::to_csv`]) to a stream, a piece at a time.
    pub fn write_csv(&self, id: NodeId, mut dest: impl std::io::Write, opts: &WriteOptions) -> Result<(), DataError> {
        let mut out = Out { text: String::new(), sink: Some(&mut dest) };
        write_csv_tree(self, id, opts, &mut out)?;
        dest.flush().map_err(|e| DataError::io(format!("could not write the output: {e}")))
    }

    /// Writes the whole document as a CSV file.
    pub fn save_csv(&self, path: impl AsRef<Path>, opts: &WriteOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let file = std::fs::File::create(path)
            .map_err(|e| DataError::plain(format!("could not create {}: {e}", path.display())))?;
        let mut w = std::io::BufWriter::new(file);
        self.write_csv(self.root(), &mut w, opts)?;
        std::io::Write::flush(&mut w).map_err(|e| DataError::io(format!("could not write {}: {e}", path.display())))
    }
}
