//! Checked streaming writers: events in, text or binary out, without building a tree.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write;

use super::base64::base64_encode;
use super::binary::Enc;
use super::csv::{check_options, line_end, put_str};
use super::error::{DataError, Pos};
use super::events::{Ctx, Ev, Order, Walk};
use super::json::{is_json_number, quote_json, write_str, Event};
use super::namespace::check_html;
use super::tree::{clip, Document, NodeId};
use super::xml::{check_html_doctype, escape, is_xml_name, is_xml_ws, name, quoted, raw, Scope};
use super::{NonFinite, WriteOptions};

const CHUNK: usize = 64 * 1024;

fn write_err(e: std::io::Error) -> DataError {
    DataError::io(format!("could not write the output: {e}"))
}

fn bignum_ok(t: &str) -> Result<(), DataError> {
    if is_json_number(t) {
        Ok(())
    } else {
        Err(DataError::plain(format!("not a valid number: {}", quote_json(clip(t)))))
    }
}

/// The XML rules the tree keeps (names, attributes, instruction targets), for events made in code.
pub(crate) fn xml_ok(ev: &Ev) -> Result<(), DataError> {
    match ev {
        Ev::StartElement(Some(ns), n, attrs) => check_html(*ns, n, (0..attrs.len()).map(|i| attrs.get(i).0)),
        Ev::StartElement(None, n, attrs) => {
            if !is_xml_name(n) {
                return Err(DataError::plain(format!("{} is not a valid XML name", quoted(n))));
            }
            let mut seen = std::collections::HashSet::new();
            for i in 0..attrs.len() {
                let (a, _, _) = attrs.get(i);
                if !is_xml_name(a) {
                    return Err(DataError::plain(format!("{} is not a valid XML name", quoted(a))));
                }
                if !seen.insert(a) {
                    return Err(DataError::plain(format!("duplicate attribute {}", quoted(a))));
                }
            }
            Ok(())
        }
        Ev::Instruction(t, _) if !is_xml_name(t) || t.eq_ignore_ascii_case("xml") => {
            Err(DataError::plain(format!("{} is not a valid instruction target", quoted(t))))
        }
        Ev::BigNum(t) => bignum_ok(t),
        _ => Ok(()),
    }
}

/// What every writer keeps: the order checker and the first error (after which every call gives it again).
struct Core {
    order: Order,
    failed: Option<DataError>,
}

impl Core {
    fn new(multiple: bool) -> Core {
        Core { order: Order::new(multiple), failed: None }
    }

    /// Checks the order, runs `emit` (which sees the state before the event), then takes the event.
    fn run(&mut self, ev: &Ev, emit: impl FnOnce(&Order) -> Result<(), DataError>) -> Result<(), DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        match self.order.check(ev).and_then(|_| emit(&self.order)) {
            Ok(()) => {
                self.order.apply(ev);
                Ok(())
            }
            Err(e) => {
                self.failed = Some(e.clone());
                Err(e)
            }
        }
    }

    fn fail(&mut self, r: Result<(), DataError>) -> Result<(), DataError> {
        if let Err(e) = &r {
            if self.failed.is_none() {
                self.failed = Some(e.clone());
            }
        }
        r
    }

    fn finish(&self) -> Result<(), DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        self.order.finish()
    }
}

fn flush_text(dest: &mut dyn Write, out: &mut String, all: bool) -> Result<(), DataError> {
    if all || out.len() >= CHUNK {
        dest.write_all(out.as_bytes()).map_err(write_err)?;
        out.clear();
    }
    Ok(())
}

macro_rules! common_calls {
    () => {
        /// Writes one event. Events must come in a valid order (an object's entries as `Key` then a value, every
        /// start closed by its own end, one root value); anything else is an error, and after an error every
        /// call gives that error again.
        pub fn write(&mut self, event: &Event) -> Result<(), DataError> {
            self.step(&Ev::of(event), Pos::default())
        }

        /// Writes one event with its source position (kept only by the binary form with
        /// [`WriteOptions::binary_positions`]).
        pub fn write_at(&mut self, event: &Event, pos: Pos) -> Result<(), DataError> {
            self.step(&Ev::of(event), pos)
        }

        /// Writes a node of a document and everything under it, as its events, wherever a value may come.
        pub fn write_node(&mut self, doc: &Document, id: NodeId) -> Result<(), DataError> {
            let mut walk = Walk::new(doc, id)?;
            while let Some((ev, pos)) = walk.next_ev() {
                self.step(&ev, pos)?;
            }
            Ok(())
        }

        /// Writes an owned [`Value`](super::Value) and everything in it, as its events, wherever a value may come: handy for
        /// writing a long run of records one at a time (each from [`ToData::to_data`](super::ToData)).
        pub fn write_value(&mut self, value: &super::Value) -> Result<(), DataError> {
            super::events::walk_value(value, |ev| self.step(ev, Pos::default()))
        }

        /// How many containers are open.
        pub fn depth(&self) -> usize {
            self.core.order.stack.len()
        }
    };
}

/// A streaming JSON writer: the same text as [`Document::to_json`] for the same events (keys in the order
/// written), to any [`Write`], with memory bounded by the nesting depth.
///
/// [`WriteOptions::sort_keys`] cannot apply to streamed entries and is refused; bytes are written as base64
/// strings; XML events are errors.
///
/// ```
/// use brightkiln::data::{Event, JsonWriter, WriteOptions};
///
/// let mut w = JsonWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
/// for e in [Event::StartObject, Event::Key("hp".into()), Event::Int(7), Event::EndObject] {
///     w.write(&e).unwrap();
/// }
/// assert_eq!(w.finish().unwrap(), br#"{"hp":7}"#);
/// ```
pub struct JsonWriter<W: Write> {
    dest: W,
    out: String,
    o: WriteOptions,
    core: Core,
    /// Items written so far in each open container.
    counts: Vec<usize>,
    lines: bool,
}

impl<W: Write> JsonWriter<W> {
    /// A writer of one JSON value.
    pub fn new(dest: W, opts: &WriteOptions) -> Result<JsonWriter<W>, DataError> {
        if opts.sort_keys {
            return Err(DataError::plain("a streaming writer cannot sort keys (sort them before writing)"));
        }
        Ok(JsonWriter { dest, out: String::new(), o: *opts, core: Core::new(false), counts: Vec::new(), lines: false })
    }

    /// A writer of JSON Lines: any number of values, each compact on a line of its own (what
    /// [`ReadOptions::multiple`](super::ReadOptions::multiple) reads).
    pub fn lines(dest: W, opts: &WriteOptions) -> Result<JsonWriter<W>, DataError> {
        if opts.indent > 0 || opts.tabs {
            return Err(DataError::plain("JSON Lines are written compact (indent 0, no tabs)"));
        }
        let mut w = JsonWriter::new(dest, opts)?;
        w.lines = true;
        w.core = Core::new(true);
        Ok(w)
    }

    common_calls!();

    /// Checks that everything is closed, writes out the rest and gives the destination back.
    pub fn finish(mut self) -> Result<W, DataError> {
        self.core.finish()?;
        flush_text(&mut self.dest, &mut self.out, true)?;
        self.dest.flush().map_err(write_err)?;
        Ok(self.dest)
    }

    fn step(&mut self, ev: &Ev, _pos: Pos) -> Result<(), DataError> {
        let (out, o, counts, lines) = (&mut self.out, &self.o, &mut self.counts, self.lines);
        self.core.run(ev, |order| json_emit(out, o, counts, lines, order, ev))?;
        let r = flush_text(&mut self.dest, &mut self.out, false);
        self.core.fail(r)
    }
}

fn json_emit(
    out: &mut String,
    o: &WriteOptions,
    counts: &mut Vec<usize>,
    lines: bool,
    order: &Order,
    ev: &Ev,
) -> Result<(), DataError> {
    let pretty = o.indent > 0 || o.tabs;
    let depth = order.stack.len();
    let prefix = |out: &mut String, counts: &mut Vec<usize>| {
        if let Some(c) = counts.last_mut() {
            if *c > 0 {
                out.push(',');
            }
            *c += 1;
            if pretty {
                super::json::newline(out, o, depth);
            }
        }
    };
    match ev {
        Ev::Key(k) => {
            prefix(out, counts);
            write_str(out, k, o.ascii_only);
            out.push_str(if pretty { ": " } else { ":" });
            return Ok(());
        }
        Ev::EndArray | Ev::EndObject => {
            if counts.pop().unwrap_or(0) > 0 && pretty {
                super::json::newline(out, o, depth - 1);
            }
            out.push(if matches!(ev, Ev::EndArray) { ']' } else { '}' });
            if lines && depth == 1 {
                out.push('\n');
            }
            return Ok(());
        }
        _ => {}
    }
    let check = match ev {
        Ev::StartElement(..) | Ev::EndElement => {
            Err(DataError::plain("an XML element cannot be written as JSON (to_plain turns it into an object)"))
        }
        Ev::Comment(_) | Ev::CData(_) | Ev::Instruction(..) | Ev::Doctype(_) => {
            Err(DataError::plain(format!("a {} node cannot be written as JSON", ev.kind_name())))
        }
        Ev::Float(f) if !f.is_finite() && o.non_finite == NonFinite::Error => {
            Err(DataError::plain("JSON cannot hold NaN or infinity (NonFinite::Null writes null)"))
        }
        Ev::BigNum(t) => bignum_ok(t),
        _ => Ok(()),
    };
    check?;
    if order.top() == Some(Ctx::Array) {
        prefix(out, counts);
    }
    match ev {
        Ev::Null => out.push_str("null"),
        Ev::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Ev::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Ev::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Ev::Float(_) => out.push_str("null"),
        Ev::BigNum(t) => out.push_str(t),
        Ev::Str(s) => write_str(out, s, o.ascii_only),
        Ev::Bytes(b) => write_str(out, &base64_encode(b), false),
        Ev::StartArray => {
            out.push('[');
            counts.push(0);
            return Ok(());
        }
        Ev::StartObject => {
            out.push('{');
            counts.push(0);
            return Ok(());
        }
        _ => {}
    }
    if lines && depth == 0 {
        out.push('\n');
    }
    Ok(())
}

struct XFrame {
    name: String,
    children: usize,
    indent: bool,
}

/// A streaming XML writer: the same text as [`Document::to_xml`] for the same events.
///
/// The root is one node (usually an element), or a document given as an array: `StartArray`, an optional
/// `Doctype`, comments and instructions around exactly one root element, `EndArray`. Scalars inside elements are
/// written as text. With indenting, an element's children go on lines of their own when its first child is an
/// element, comment or instruction; text after such children is then an error (write compact, or start the
/// element with its text), since streaming cannot go back and undo the indenting.
///
/// ```
/// use brightkiln::data::{Event, WriteOptions, XmlWriter};
///
/// let mut w = XmlWriter::new(Vec::new(), &WriteOptions::compact()).unwrap();
/// w.write(&Event::StartElement { name: "hp".into(), attrs: vec![("max".into(), "9".into())] }).unwrap();
/// w.write(&Event::Int(7)).unwrap();
/// w.write(&Event::EndElement).unwrap();
/// assert_eq!(w.finish().unwrap(), br#"<hp max="9">7</hp>"#);
/// ```
pub struct XmlWriter<W: Write> {
    dest: W,
    out: String,
    o: WriteOptions,
    core: Core,
    x: XState,
}

#[derive(Default)]
struct XState {
    frames: Vec<XFrame>,
    document: bool,
    elements: usize,
    items: usize,
    scope: Scope,
    doctype: Option<String>,
}

impl<W: Write> XmlWriter<W> {
    /// A writer of one XML node or document; [`WriteOptions::xml_declaration`] starts the text with one.
    pub fn new(dest: W, opts: &WriteOptions) -> Result<XmlWriter<W>, DataError> {
        let mut out = String::new();
        if opts.xml_declaration {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        }
        Ok(XmlWriter { dest, out, o: *opts, core: Core::new(false), x: XState::default() })
    }

    common_calls!();

    /// Checks that everything is closed, writes out the rest and gives the destination back.
    pub fn finish(mut self) -> Result<W, DataError> {
        self.core.finish()?;
        flush_text(&mut self.dest, &mut self.out, true)?;
        self.dest.flush().map_err(write_err)?;
        Ok(self.dest)
    }

    fn step(&mut self, ev: &Ev, _pos: Pos) -> Result<(), DataError> {
        let (out, o, x) = (&mut self.out, &self.o, &mut self.x);
        self.core.run(ev, |order| xml_emit(out, o, x, order, ev))?;
        let r = flush_text(&mut self.dest, &mut self.out, false);
        self.core.fail(r)
    }
}

const ONE_ROOT: &str = "an XML document needs exactly one root element";

fn xml_emit(out: &mut String, o: &WriteOptions, x: &mut XState, order: &Order, ev: &Ev) -> Result<(), DataError> {
    let pretty = o.indent > 0 || o.tabs;
    xml_ok(ev)?;
    match order.top() {
        None => match ev {
            Ev::StartArray => {
                x.document = true;
                Ok(())
            }
            Ev::StartObject => {
                Err(DataError::plain("an object cannot be written as XML (from_plain turns it into elements)"))
            }
            _ => {
                if pretty && o.xml_declaration {
                    out.push('\n');
                }
                xml_node(out, o, x, ev, true)
            }
        },
        Some(Ctx::Array) => {
            match ev {
                Ev::EndArray => return if x.elements == 1 { Ok(()) } else { Err(DataError::plain(ONE_ROOT)) },
                Ev::StartElement(..) => {
                    x.elements += 1;
                    if x.elements > 1 {
                        return Err(DataError::plain(ONE_ROOT));
                    }
                }
                Ev::Doctype(_) if x.elements > 0 => {
                    return Err(DataError::plain("a DOCTYPE must come before the root element"))
                }
                Ev::Doctype(_) | Ev::Comment(_) | Ev::Instruction(..) => {}
                _ => {
                    return Err(DataError::plain(
                        "an XML document holds only elements, comments, instructions and a DOCTYPE at the top",
                    ))
                }
            }
            if pretty && (x.items > 0 || o.xml_declaration) {
                out.push('\n');
            }
            x.items += 1;
            xml_node(out, o, x, ev, true)
        }
        Some(Ctx::Element) => {
            let Some(f) = x.frames.last_mut() else { return Ok(()) };
            if let Ev::EndElement = ev {
                let Some(f) = x.frames.pop() else { return Ok(()) };
                x.scope.end();
                if f.children == 0 {
                    out.push_str("/>");
                } else {
                    if f.indent {
                        super::xml::newline(out, o, x.frames.len());
                    }
                    out.push_str("</");
                    out.push_str(&f.name);
                    out.push('>');
                }
                return Ok(());
            }
            let markup = matches!(ev, Ev::StartElement(..) | Ev::Comment(_) | Ev::Instruction(..));
            if f.children == 0 {
                out.push('>');
                f.indent = pretty && markup;
            } else if f.indent && !markup {
                return Err(DataError::plain(
                    "text after indented children (write compact, or start the element with its text)",
                ));
            }
            f.children += 1;
            if f.indent {
                super::xml::newline(out, o, x.frames.len());
            }
            xml_node(out, o, x, ev, false)
        }
        Some(Ctx::Object) => {
            Err(DataError::plain("an object cannot be written as XML (from_plain turns it into elements)"))
        }
    }
}

/// Writes one node's start (an element is left open for its children).
fn xml_node(out: &mut String, o: &WriteOptions, x: &mut XState, ev: &Ev, top: bool) -> Result<(), DataError> {
    let a = o.ascii_only;
    match ev {
        Ev::Null => {}
        Ev::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Ev::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Ev::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Ev::Float(_) => match o.non_finite {
            NonFinite::Null => {}
            NonFinite::Error => {
                return Err(DataError::plain("XML cannot hold NaN or infinity (NonFinite::Null writes nothing)"))
            }
        },
        Ev::BigNum(t) => out.push_str(t),
        Ev::Str(s) => escape(out, s, false, a)?,
        Ev::Bytes(b) => out.push_str(&base64_encode(b)),
        Ev::StartArray | Ev::StartObject | Ev::Key(_) | Ev::EndArray | Ev::EndObject | Ev::EndElement => {
            return Err(DataError::plain(
                "an array or object cannot be written inside an XML element (from_plain turns objects into elements)",
            ))
        }
        Ev::Comment(t) => {
            if t.contains("--") || t.ends_with('-') {
                return Err(DataError::plain("a comment cannot hold \"--\" or end with \"-\""));
            }
            out.push_str("<!--");
            raw(out, t, "a comment", a)?;
            out.push_str("-->");
        }
        Ev::CData(t) => {
            if t.contains("]]>") {
                return Err(DataError::plain("a CDATA section cannot hold \"]]>\""));
            }
            out.push_str("<![CDATA[");
            raw(out, t, "a CDATA section", a)?;
            out.push_str("]]>");
        }
        Ev::Instruction(t, d) => {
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
        Ev::Doctype(t) => {
            if !top {
                return Err(DataError::plain("a DOCTYPE can only be at the top of a document"));
            }
            out.push_str("<!DOCTYPE ");
            raw(out, t, "a DOCTYPE", a)?;
            out.push('>');
            x.doctype = Some(t.to_string());
        }
        Ev::StartElement(space, n, attrs) => {
            if let (true, Some(_), Some(t)) = (top, space, &x.doctype) {
                check_html_doctype(t)?;
            }
            x.scope.start(out, (*space, n), *attrs, a)?;
            x.frames.push(XFrame { name: n.to_string(), children: 0, indent: false });
        }
    }
    Ok(())
}

/// A streaming CSV writer: the same text as [`Document::to_csv`] for the same events, one row at a time.
///
/// The events are a table: `StartArray`, then rows (arrays of fields, or objects), then `EndArray`. With object
/// rows the columns are the first row's keys (sorted with [`WriteOptions::sort_keys`]), or the ones given up front
/// with [`columns`](CsvWriter::columns); a later row with another key is an error, and missing fields are empty.
///
/// ```
/// use brightkiln::data::{CsvWriter, Event, WriteOptions};
///
/// let mut w = CsvWriter::new(Vec::new(), &WriteOptions::default()).unwrap();
/// w.columns(&["name", "hp"]).unwrap();
/// w.write(&Event::StartArray).unwrap();
/// for (name, hp) in [("ship", 7), ("rock", 1)] {
///     w.write(&Event::StartObject).unwrap();
///     w.write(&Event::Key("hp".into())).unwrap();
///     w.write(&Event::Int(hp)).unwrap();
///     w.write(&Event::Key("name".into())).unwrap();
///     w.write(&Event::String(name.into())).unwrap();
///     w.write(&Event::EndObject).unwrap();
/// }
/// w.write(&Event::EndArray).unwrap();
/// assert_eq!(w.finish().unwrap(), b"name,hp\nship,7\nrock,1\n");
/// ```
pub struct CsvWriter<W: Write> {
    dest: W,
    out: String,
    o: WriteOptions,
    core: Core,
    c: CState,
}

#[derive(Default)]
struct CState {
    rows: usize,
    objects: Option<bool>,
    columns: Option<Vec<(String, usize)>>,
    index: HashMap<(String, usize), usize>,
    header_done: bool,
    key: Option<String>,
    cells: Vec<(Option<String>, Event)>,
}

impl<W: Write> CsvWriter<W> {
    /// A writer of one table; the CSV options are checked here.
    pub fn new(dest: W, opts: &WriteOptions) -> Result<CsvWriter<W>, DataError> {
        check_options(&opts.csv)?;
        Ok(CsvWriter { dest, out: String::new(), o: *opts, core: Core::new(false), c: CState::default() })
    }

    /// Gives the columns of object rows up front (a repeated name takes another column, like a repeated key);
    /// the header is written even when no row follows. Only before the first row.
    pub fn columns(&mut self, names: &[&str]) -> Result<(), DataError> {
        if let Some(e) = &self.core.failed {
            return Err(e.clone());
        }
        let r = if self.c.rows > 0 || self.c.columns.is_some() {
            Err(DataError::plain("the columns must be given once, before the first row"))
        } else {
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let cols = names
                .iter()
                .map(|&n| {
                    let k = seen.entry(n).or_insert(0);
                    *k += 1;
                    (n.to_string(), *k - 1)
                })
                .collect();
            set_columns(&mut self.c, cols, &self.o)
        };
        self.core.fail(r)
    }

    common_calls!();

    /// Checks that the table is closed, writes out the rest and gives the destination back.
    pub fn finish(mut self) -> Result<W, DataError> {
        self.core.finish()?;
        flush_text(&mut self.dest, &mut self.out, true)?;
        self.dest.flush().map_err(write_err)?;
        Ok(self.dest)
    }

    fn step(&mut self, ev: &Ev, _pos: Pos) -> Result<(), DataError> {
        let (out, o, c) = (&mut self.out, &self.o, &mut self.c);
        self.core.run(ev, |order| csv_emit(out, o, c, order, ev))?;
        let r = flush_text(&mut self.dest, &mut self.out, false);
        self.core.fail(r)
    }
}

fn set_columns(c: &mut CState, mut cols: Vec<(String, usize)>, o: &WriteOptions) -> Result<(), DataError> {
    if cols.is_empty() {
        return Err(DataError::plain("objects with no keys give no columns to write"));
    }
    if o.sort_keys {
        cols.sort_by(|a, b| a.0.cmp(&b.0));
    }
    c.index = cols.iter().enumerate().map(|(i, k)| (k.clone(), i)).collect();
    c.columns = Some(cols);
    Ok(())
}

fn csv_header(out: &mut String, o: &WriteOptions, c: &mut CState) -> Result<(), DataError> {
    let Some(cols) = &c.columns else { return Ok(()) };
    if c.header_done {
        return Ok(());
    }
    c.header_done = true;
    for (i, (k, _)) in cols.iter().enumerate() {
        if i > 0 {
            out.push(o.csv.separator);
        }
        put_str(out, k, i == 0, false, o).map_err(|e| DataError::plain(format!("header: {}", e.message)))?;
    }
    out.push_str(line_end(o));
    Ok(())
}

fn csv_cell(out: &mut String, ev: &Event, first: bool, o: &WriteOptions) -> Result<(), DataError> {
    match ev {
        Event::Null => {}
        Event::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Event::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Event::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Event::Float(_) => match o.non_finite {
            NonFinite::Null => {}
            NonFinite::Error => {
                return Err(DataError::plain("CSV cannot hold NaN or infinity (NonFinite::Null writes an empty field)"))
            }
        },
        Event::BigNum(t) => out.push_str(t),
        Event::String(s) => put_str(out, s, first, true, o)?,
        Event::Bytes(b) => put_str(out, &base64_encode(b), first, true, o)?,
        _ => {}
    }
    Ok(())
}

fn csv_row(out: &mut String, o: &WriteOptions, c: &mut CState) -> Result<(), DataError> {
    let n = c.rows;
    let at = |e: DataError| DataError::plain(format!("row {n}: {}", e.message));
    let cells = std::mem::take(&mut c.cells);
    let row: Vec<Option<&Event>> = if c.objects == Some(true) {
        if c.columns.is_none() {
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let cols = cells
                .iter()
                .map(|(k, _)| {
                    let k = k.as_deref().unwrap_or("");
                    let m = seen.entry(k).or_insert(0);
                    *m += 1;
                    (k.to_string(), *m - 1)
                })
                .collect();
            set_columns(c, cols, o)?;
        }
        csv_header(out, o, c)?;
        let width = c.columns.as_ref().map_or(0, |v| v.len());
        let mut row = vec![None; width];
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (k, v) in &cells {
            let k = k.as_deref().unwrap_or("");
            let m = seen.entry(k).or_insert(0);
            match c.index.get(&(k.to_string(), *m)) {
                Some(&col) => row[col] = Some(v),
                None => {
                    return Err(at(DataError::plain(format!(
                        "key {} is not a column (give every column up front with CsvWriter::columns)",
                        quote_json(clip(k))
                    ))))
                }
            }
            *m += 1;
        }
        row
    } else {
        if cells.is_empty() {
            return Err(at(DataError::plain("a row with no fields cannot be written")));
        }
        cells.iter().map(|(_, v)| Some(v)).collect()
    };
    let start = out.len();
    for (i, cell) in row.iter().enumerate() {
        if i > 0 {
            out.push(o.csv.separator);
        }
        if let Some(v) = cell {
            csv_cell(out, v, i == 0, o).map_err(at)?;
        }
    }
    if out.len() == start && o.csv.skip_blank {
        return Err(at(DataError::plain(
            "a single empty field writes a blank line, which reading skips (turn skip_blank off to keep it)",
        )));
    }
    out.push_str(line_end(o));
    Ok(())
}

fn csv_emit(out: &mut String, o: &WriteOptions, c: &mut CState, order: &Order, ev: &Ev) -> Result<(), DataError> {
    match order.stack.len() {
        0 => match ev {
            Ev::StartArray => Ok(()),
            _ => Err(DataError::plain("CSV is written from an array of rows (arrays or objects)")),
        },
        1 => match ev {
            Ev::StartArray | Ev::StartObject => {
                let obj = matches!(ev, Ev::StartObject);
                if c.objects.is_some_and(|was| was != obj) || (!obj && c.columns.is_some()) {
                    return Err(DataError::plain("the rows must be all arrays or all objects"));
                }
                c.objects = Some(obj);
                c.rows += 1;
                c.cells.clear();
                Ok(())
            }
            Ev::EndArray => csv_header(out, o, c),
            _ => Err(DataError::plain(format!("row {}: a row must be an array or object", c.rows + 1))),
        },
        _ => {
            let n = c.rows;
            match ev {
                Ev::Key(k) => {
                    c.key = Some(k.to_string());
                    Ok(())
                }
                Ev::EndArray | Ev::EndObject => csv_row(out, o, c),
                Ev::StartArray | Ev::StartObject => {
                    Err(DataError::plain(format!("row {n}: a field cannot hold an array or object")))
                }
                Ev::StartElement(..) | Ev::Comment(_) | Ev::CData(_) | Ev::Instruction(..) | Ev::Doctype(_) => {
                    Err(DataError::plain(format!("row {n}: a {} node cannot be written as CSV", ev.kind_name())))
                }
                Ev::BigNum(t) => {
                    bignum_ok(t).map_err(|e| DataError::plain(format!("row {n}: {}", e.message)))?;
                    c.cells.push((c.key.take(), ev.to_event()));
                    Ok(())
                }
                _ => {
                    c.cells.push((c.key.take(), ev.to_event()));
                    Ok(())
                }
            }
        }
    }
}

/// A streaming writer of the binary form: the same bytes as [`Document::to_binary`] for the same events, to any
/// [`Write`], with memory bounded by the nesting depth and the string table.
///
/// ```
/// use brightkiln::data::{BinaryWriter, Document, Event, ReadOptions, WriteOptions};
///
/// let mut w = BinaryWriter::multiple(Vec::new(), &WriteOptions::default()).unwrap();
/// for i in 0..3 {
///     w.write(&Event::Int(i)).unwrap();
/// }
/// let doc = Document::read_binary(&w.finish().unwrap(), &ReadOptions::default()).unwrap();
/// assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), "[0,1,2]");
/// ```
pub struct BinaryWriter<W: Write> {
    dest: W,
    enc: Enc,
    core: Core,
}

impl<W: Write> BinaryWriter<W> {
    /// A writer of one value; the header is written at once.
    pub fn new(dest: W, opts: &WriteOptions) -> Result<BinaryWriter<W>, DataError> {
        Ok(BinaryWriter { dest, enc: Enc::new(opts, false), core: Core::new(false) })
    }

    /// A writer of any number of values, one after another, which read back as an array of them (for logs and
    /// records appended as they come).
    pub fn multiple(dest: W, opts: &WriteOptions) -> Result<BinaryWriter<W>, DataError> {
        Ok(BinaryWriter { dest, enc: Enc::new(opts, true), core: Core::new(true) })
    }

    common_calls!();

    /// Checks that everything is closed, ends the data (with its checksum) and gives the destination back.
    pub fn finish(mut self) -> Result<W, DataError> {
        self.core.finish()?;
        self.enc.end();
        self.dest.write_all(&self.enc.out).map_err(write_err)?;
        self.dest.flush().map_err(write_err)?;
        Ok(self.dest)
    }

    fn step(&mut self, ev: &Ev, pos: Pos) -> Result<(), DataError> {
        let enc = &mut self.enc;
        self.core.run(ev, |_| {
            xml_ok(ev)?;
            enc.ev(ev, pos);
            Ok(())
        })?;
        let r = self.enc.flush(&mut self.dest, false);
        self.core.fail(r)
    }
}
