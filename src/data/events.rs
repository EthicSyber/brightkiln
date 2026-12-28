//! Walking a subtree as events, without recursion.

use super::error::{DataError, Pos};
use super::json::Event;
use super::json::Step;
use super::namespace::HtmlNamespace;
use super::tree::{Attr, Data, Document, NodeId, Value, NO_NODE};
use super::{BinaryReader, CsvEvent, CsvReader, JsonReader, XmlEvent, XmlReader};

/// A borrowed event: what writers consume, so walking a tree copies no text.
pub(crate) enum Ev<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    BigNum(&'a str),
    Str(&'a str),
    Bytes(&'a [u8]),
    StartArray,
    EndArray,
    StartObject,
    Key(&'a str),
    EndObject,
    /// An element's start, HTML's with their namespace.
    StartElement(Option<HtmlNamespace>, &'a str, Attrs<'a>),
    EndElement,
    Comment(&'a str),
    CData(&'a str),
    Instruction(&'a str, &'a str),
    Doctype(&'a str),
}

/// An element's attributes, from a tree or from an [`Event`].
#[derive(Clone, Copy)]
pub(crate) enum Attrs<'a> {
    Tree(&'a [Attr]),
    Pairs(&'a [(String, String)]),
}

impl<'a> Attrs<'a> {
    pub(crate) fn len(&self) -> usize {
        match self {
            Attrs::Tree(a) => a.len(),
            Attrs::Pairs(a) => a.len(),
        }
    }

    /// Name, value and position (line 0 for attributes from events).
    pub(crate) fn get(&self, i: usize) -> (&'a str, &'a str, Pos) {
        match *self {
            Attrs::Tree(a) => (&a[i].name, &a[i].value, a[i].pos),
            Attrs::Pairs(a) => (&a[i].0, &a[i].1, Pos::default()),
        }
    }
}

impl<'a> Ev<'a> {
    /// The borrowed form of an event.
    pub(crate) fn of(e: &'a Event) -> Ev<'a> {
        match e {
            Event::Null => Ev::Null,
            Event::Bool(b) => Ev::Bool(*b),
            Event::Int(i) => Ev::Int(*i),
            Event::Float(f) => Ev::Float(*f),
            Event::BigNum(t) => Ev::BigNum(t),
            Event::String(t) => Ev::Str(t),
            Event::Bytes(b) => Ev::Bytes(b),
            Event::StartArray => Ev::StartArray,
            Event::EndArray => Ev::EndArray,
            Event::StartObject => Ev::StartObject,
            Event::Key(k) => Ev::Key(k),
            Event::EndObject => Ev::EndObject,
            Event::StartElement { name, attrs } => Ev::StartElement(None, name, Attrs::Pairs(attrs)),
            Event::StartHtmlElement { namespace, name, attrs } => {
                Ev::StartElement(Some(*namespace), name, Attrs::Pairs(attrs))
            }
            Event::EndElement => Ev::EndElement,
            Event::Comment(t) => Ev::Comment(t),
            Event::CData(t) => Ev::CData(t),
            Event::Instruction { target, data } => Ev::Instruction(target, data),
            Event::Doctype(t) => Ev::Doctype(t),
        }
    }

    /// The kind name for messages ("comment", "element", ...).
    pub(crate) fn kind_name(&self) -> &'static str {
        match self {
            Ev::StartElement(..) | Ev::EndElement => "element",
            Ev::Comment(_) => "comment",
            Ev::CData(_) => "cdata",
            Ev::Instruction(..) => "instruction",
            Ev::Doctype(_) => "doctype",
            Ev::StartArray | Ev::EndArray => "array",
            Ev::StartObject | Ev::EndObject | Ev::Key(_) => "object",
            Ev::Str(_) => "string",
            Ev::Bytes(_) => "bytes",
            _ => "value",
        }
    }

    pub(crate) fn to_event(&self) -> Event {
        match *self {
            Ev::Null => Event::Null,
            Ev::Bool(b) => Event::Bool(b),
            Ev::Int(i) => Event::Int(i),
            Ev::Float(f) => Event::Float(f),
            Ev::BigNum(t) => Event::BigNum(t.to_string()),
            Ev::Str(t) => Event::String(t.to_string()),
            Ev::Bytes(b) => Event::Bytes(b.to_vec()),
            Ev::StartArray => Event::StartArray,
            Ev::EndArray => Event::EndArray,
            Ev::StartObject => Event::StartObject,
            Ev::Key(k) => Event::Key(k.to_string()),
            Ev::EndObject => Event::EndObject,
            Ev::StartElement(space, name, attrs) => {
                let name = name.to_string();
                let attrs = (0..attrs.len())
                    .map(|i| {
                        let (n, v, _) = attrs.get(i);
                        (n.to_string(), v.to_string())
                    })
                    .collect();
                match space {
                    Some(namespace) => Event::StartHtmlElement { namespace, name, attrs },
                    None => Event::StartElement { name, attrs },
                }
            }
            Ev::EndElement => Event::EndElement,
            Ev::Comment(t) => Event::Comment(t.to_string()),
            Ev::CData(t) => Event::CData(t.to_string()),
            Ev::Instruction(t, d) => Event::Instruction { target: t.to_string(), data: d.to_string() },
            Ev::Doctype(t) => Event::Doctype(t.to_string()),
        }
    }
}

enum ValueFrame<'a> {
    Seq(std::slice::Iter<'a, Value>, bool),
    Obj(std::slice::Iter<'a, (String, Value)>),
}

/// Hands every event of an owned value to `f`, depth first, without recursion.
pub(crate) fn walk_value(v: &Value, mut f: impl FnMut(&Ev) -> Result<(), DataError>) -> Result<(), DataError> {
    let mut stack: Vec<ValueFrame> = Vec::new();
    let mut cur = Some(v);
    loop {
        if let Some(v) = cur.take() {
            match v {
                Value::Array(items) => {
                    f(&Ev::StartArray)?;
                    stack.push(ValueFrame::Seq(items.iter(), false));
                }
                Value::Element { name, attrs, children } => {
                    f(&Ev::StartElement(None, name, Attrs::Pairs(attrs)))?;
                    stack.push(ValueFrame::Seq(children.iter(), true));
                }
                Value::HtmlElement { namespace, name, attrs, children } => {
                    f(&Ev::StartElement(Some(*namespace), name, Attrs::Pairs(attrs)))?;
                    stack.push(ValueFrame::Seq(children.iter(), true));
                }
                Value::Object(entries) => {
                    f(&Ev::StartObject)?;
                    stack.push(ValueFrame::Obj(entries.iter()));
                }
                Value::Null => f(&Ev::Null)?,
                Value::Bool(b) => f(&Ev::Bool(*b))?,
                Value::Int(i) => f(&Ev::Int(*i))?,
                Value::Float(x) => f(&Ev::Float(*x))?,
                Value::BigNum(t) => f(&Ev::BigNum(t))?,
                Value::String(t) => f(&Ev::Str(t))?,
                Value::Bytes(b) => f(&Ev::Bytes(b))?,
                Value::Comment(t) => f(&Ev::Comment(t))?,
                Value::CData(t) => f(&Ev::CData(t))?,
                Value::Instruction { target, data } => f(&Ev::Instruction(target, data))?,
                Value::Doctype(t) => f(&Ev::Doctype(t))?,
            }
        }
        let Some(top) = stack.last_mut() else { return Ok(()) };
        match top {
            ValueFrame::Seq(it, element) => match it.next() {
                Some(c) => cur = Some(c),
                None => {
                    let end = if *element { Ev::EndElement } else { Ev::EndArray };
                    stack.pop();
                    f(&end)?;
                }
            },
            ValueFrame::Obj(it) => match it.next() {
                Some((k, c)) => {
                    f(&Ev::Key(k))?;
                    cur = Some(c);
                }
                None => {
                    stack.pop();
                    f(&Ev::EndObject)?;
                }
            },
        }
    }
}

struct Frame {
    id: NodeId,
    next: usize,
}

/// A depth-first walk over a subtree giving [`Ev`]s.
pub(crate) struct Walk<'a> {
    doc: &'a Document,
    stack: Vec<Frame>,
    /// The next node to open: the start node, or an object value after its key.
    pending: Option<NodeId>,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(doc: &'a Document, id: NodeId) -> Result<Walk<'a>, DataError> {
        if !doc.contains(id) {
            return Err(DataError::plain(NO_NODE));
        }
        Ok(Walk { doc, stack: Vec::new(), pending: Some(id) })
    }

    fn pos(&self, id: NodeId) -> Pos {
        self.doc.node(id).map_or(Pos::default(), |n| n.pos())
    }

    fn open(&mut self, id: NodeId) -> (Ev<'a>, Pos) {
        let doc: &'a Document = self.doc;
        let pos = self.pos(id);
        let ev = match doc.data(id) {
            None | Some(Data::Dead) | Some(Data::Null) => Ev::Null,
            Some(Data::Bool(b)) => Ev::Bool(*b),
            Some(Data::Int(i)) => Ev::Int(*i),
            Some(Data::Float(f)) => Ev::Float(*f),
            Some(Data::BigNum(t)) => Ev::BigNum(t),
            Some(Data::Str(t)) => Ev::Str(t),
            Some(Data::Bytes(b)) => Ev::Bytes(b),
            Some(Data::Comment(t)) => Ev::Comment(t),
            Some(Data::Cdata(t)) => Ev::CData(t),
            Some(Data::Doctype(t)) => Ev::Doctype(t),
            Some(Data::Instruction(t, d)) => Ev::Instruction(t, d),
            Some(Data::Array(_)) => {
                self.stack.push(Frame { id, next: 0 });
                Ev::StartArray
            }
            Some(Data::Object(_)) => {
                self.stack.push(Frame { id, next: 0 });
                Ev::StartObject
            }
            Some(Data::Element(e)) => {
                self.stack.push(Frame { id, next: 0 });
                Ev::StartElement(e.space, &e.name, Attrs::Tree(&e.attrs))
            }
        };
        (ev, pos)
    }

    /// The next event and where its node starts (end events and keys: see [`NodeEvents`]).
    pub(crate) fn next_ev(&mut self) -> Option<(Ev<'a>, Pos)> {
        if let Some(id) = self.pending.take() {
            return Some(self.open(id));
        }
        let doc: &'a Document = self.doc;
        let top = self.stack.last_mut()?;
        let (id, i) = (top.id, top.next);
        top.next += 1;
        match doc.data(id) {
            Some(Data::Array(a)) => match a.get(i) {
                Some(&c) => Some(self.open(c)),
                None => {
                    self.stack.pop();
                    Some((Ev::EndArray, Pos::default()))
                }
            },
            Some(Data::Element(e)) => match e.children.get(i) {
                Some(&c) => Some(self.open(c)),
                None => {
                    self.stack.pop();
                    Some((Ev::EndElement, Pos::default()))
                }
            },
            Some(Data::Object(o)) => match o.entries.get(i) {
                Some((k, c)) => {
                    self.pending = Some(*c);
                    Some((Ev::Key(k), self.pos(*c)))
                }
                None => {
                    self.stack.pop();
                    Some((Ev::EndObject, Pos::default()))
                }
            },
            _ => {
                self.stack.clear();
                None
            }
        }
    }
}

/// The events of a subtree, from [`Document::events`]: the same events a reader gives for it, each with its
/// node's position. Keys carry their value's position; end events carry no position (line 0, offset 0).
pub struct NodeEvents<'a> {
    walk: Walk<'a>,
}

impl Iterator for NodeEvents<'_> {
    type Item = (Event, Pos);

    fn next(&mut self) -> Option<(Event, Pos)> {
        self.walk.next_ev().map(|(e, p)| (e.to_event(), p))
    }
}

impl Document {
    /// The node and everything under it as events, depth first, without recursion (any depth is fine). Objects
    /// give `StartObject`, then `Key` and the value for each entry in order, then `EndObject`; elements give
    /// `StartElement`, their children, then `EndElement`.
    ///
    /// ```
    /// use brightkiln::data::{Document, Event};
    ///
    /// let doc = Document::parse_json(r#"{"a": [1, true]}"#).unwrap();
    /// let events: Vec<Event> = doc.events(doc.root()).unwrap().map(|(e, _)| e).collect();
    /// assert_eq!(
    ///     events,
    ///     [
    ///         Event::StartObject,
    ///         Event::Key("a".into()),
    ///         Event::StartArray,
    ///         Event::Int(1),
    ///         Event::Bool(true),
    ///         Event::EndArray,
    ///         Event::EndObject
    ///     ]
    /// );
    /// ```
    pub fn events(&self, id: NodeId) -> Result<NodeEvents<'_>, DataError> {
        Ok(NodeEvents { walk: Walk::new(self, id)? })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctx {
    Array,
    Object,
    Element,
}

/// The order checker every streaming writer shares: `check` says whether an event may come next, `apply` takes it.
pub(crate) struct Order {
    pub(crate) stack: Vec<Ctx>,
    want_value: bool,
    roots: u64,
    multiple: bool,
}

fn plain<T>(m: &str) -> Result<T, DataError> {
    Err(DataError::plain(m))
}

impl Order {
    pub(crate) fn new(multiple: bool) -> Order {
        Order { stack: Vec::new(), want_value: false, roots: 0, multiple }
    }

    pub(crate) fn top(&self) -> Option<Ctx> {
        self.stack.last().copied()
    }

    pub(crate) fn check(&self, ev: &Ev) -> Result<(), DataError> {
        let top = self.top();
        let close = match ev {
            Ev::Key(_) => {
                if top != Some(Ctx::Object) {
                    return plain("a key can only be written inside an object");
                }
                if self.want_value {
                    return plain("the last key needs a value before the next key");
                }
                return Ok(());
            }
            Ev::EndArray => Some((Ctx::Array, "EndArray does not close an array")),
            Ev::EndObject => Some((Ctx::Object, "EndObject does not close an object")),
            Ev::EndElement => Some((Ctx::Element, "EndElement does not close an element")),
            _ => None,
        };
        if let Some((want, msg)) = close {
            if self.want_value {
                return plain("the last key needs a value before the object ends");
            }
            return if top == Some(want) { Ok(()) } else { plain(msg) };
        }
        if top.is_none() && self.roots > 0 && !self.multiple {
            return plain("the root value is complete; nothing more can be written");
        }
        if top == Some(Ctx::Object) && !self.want_value {
            return plain("an object value needs a key first");
        }
        Ok(())
    }

    pub(crate) fn apply(&mut self, ev: &Ev) {
        match ev {
            Ev::Key(_) => self.want_value = true,
            Ev::EndArray | Ev::EndObject | Ev::EndElement => {
                self.stack.pop();
                if self.stack.is_empty() {
                    self.roots += 1;
                }
            }
            _ => {
                self.want_value = false;
                match ev {
                    Ev::StartArray => self.stack.push(Ctx::Array),
                    Ev::StartObject => self.stack.push(Ctx::Object),
                    Ev::StartElement(..) => self.stack.push(Ctx::Element),
                    _ if self.stack.is_empty() => self.roots += 1,
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn finish(&self) -> Result<(), DataError> {
        match self.stack.len() {
            0 => {}
            1 => return plain("1 container is still open"),
            n => return Err(DataError::plain(format!("{n} containers are still open"))),
        }
        if self.roots == 0 && !self.multiple {
            return plain("nothing was written");
        }
        Ok(())
    }
}

/// A pull reader of any format, for [`Events`]: [`JsonReader`], [`XmlReader`], [`CsvReader`] and
/// [`BinaryReader`] all are.
pub trait PullReader {
    /// What the reader gives.
    type Event;
    /// Hands the reader more input.
    fn feed(&mut self, bytes: &[u8]) -> Result<(), DataError>;
    /// Says the input is complete.
    fn finish(&mut self);
    /// The next event, [`Step::NeedMore`] or [`Step::End`].
    fn next(&mut self) -> Result<Step<Self::Event>, DataError>;
}

macro_rules! pull_reader {
    ($t:ty, $e:ty) => {
        impl PullReader for $t {
            type Event = $e;
            fn feed(&mut self, bytes: &[u8]) -> Result<(), DataError> {
                <$t>::feed(self, bytes)
            }
            fn finish(&mut self) {
                <$t>::finish(self)
            }
            fn next(&mut self) -> Result<Step<$e>, DataError> {
                <$t>::next(self)
            }
        }
    };
}

pull_reader!(JsonReader, Event);
pull_reader!(XmlReader, XmlEvent);
pull_reader!(CsvReader, CsvEvent);
pull_reader!(BinaryReader, Event);
#[cfg(feature = "html")]
pull_reader!(super::HtmlReader, super::HtmlEvent);

const CHUNK: usize = 64 * 1024;

/// Events pulled from a stream (a file, a socket) through any [`PullReader`], as an iterator: the way to read a
/// file of any size without building a tree, with [`bytes_read`](Events::bytes_read) for progress.
///
/// After an error the iterator ends.
///
/// ```
/// use brightkiln::data::{Event, Events, JsonReader, ReadOptions};
///
/// let file = std::io::Cursor::new(b"[1, 2, 3]".to_vec());
/// let mut sum = 0;
/// let mut events = Events::new(file, JsonReader::new(&ReadOptions::default()));
/// for item in &mut events {
///     if let (Event::Int(i), _) = item.unwrap() {
///         sum += i;
///     }
/// }
/// assert_eq!((sum, events.bytes_read()), (6, 9));
/// ```
pub struct Events<R, P> {
    src: R,
    reader: P,
    chunk: Vec<u8>,
    read: u64,
    done: bool,
}

impl<R: std::io::Read, P: PullReader> Events<R, P> {
    /// Reads `src` through `reader`.
    pub fn new(src: R, reader: P) -> Events<R, P> {
        Events { src, reader, chunk: vec![0; CHUNK], read: 0, done: false }
    }

    /// How many bytes have been read from the stream so far.
    pub fn bytes_read(&self) -> u64 {
        self.read
    }

    /// The reader (for its depth, position and the like).
    pub fn reader(&self) -> &P {
        &self.reader
    }

    /// The stream and the reader back.
    pub fn into_parts(self) -> (R, P) {
        (self.src, self.reader)
    }

    fn pull(&mut self) -> Result<Option<(P::Event, Pos)>, DataError> {
        loop {
            match self.reader.next()? {
                Step::Event(e, p) => return Ok(Some((e, p))),
                Step::End => return Ok(None),
                Step::NeedMore => {
                    let n = loop {
                        match self.src.read(&mut self.chunk) {
                            Ok(n) => break n,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(e) => return Err(DataError::io(format!("could not read the input: {e}"))),
                        }
                    };
                    if n == 0 {
                        self.reader.finish();
                    } else {
                        self.read += n as u64;
                        self.reader.feed(&self.chunk[..n])?;
                    }
                }
            }
        }
    }
}

impl<R: std::io::Read, P: PullReader> Iterator for Events<R, P> {
    type Item = Result<(P::Event, Pos), DataError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let r = self.pull();
        if !matches!(r, Ok(Some(_))) {
            self.done = true;
        }
        r.transpose()
    }
}
