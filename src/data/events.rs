//! Walking a subtree as events, without recursion.

use super::error::{DataError, Pos};
use super::json::Event;
use super::tree::{Attr, Data, Document, NodeId, NO_NODE};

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
    StartElement(&'a str, &'a [Attr]),
    EndElement,
    Comment(&'a str),
    CData(&'a str),
    Instruction(&'a str, &'a str),
    Doctype(&'a str),
}

impl Ev<'_> {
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
            Ev::StartElement(name, attrs) => Event::StartElement {
                name: name.to_string(),
                attrs: attrs.iter().map(|a| (a.name.to_string(), a.value.to_string())).collect(),
            },
            Ev::EndElement => Event::EndElement,
            Ev::Comment(t) => Event::Comment(t.to_string()),
            Ev::CData(t) => Event::CData(t.to_string()),
            Ev::Instruction(t, d) => Event::Instruction { target: t.to_string(), data: d.to_string() },
            Ev::Doctype(t) => Event::Doctype(t.to_string()),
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
                Ev::StartElement(&e.name, &e.attrs)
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
