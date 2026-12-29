//! The value tree shared by every format: a [`Document`] of nodes addressed by [`NodeId`].

use super::error::{DataError, Pos};
use super::json::{is_json_number, quote_json};
use super::namespace::{check_html, HtmlNamespace};
use super::Duplicates;
use std::collections::HashMap;

pub(crate) const NO_NODE: &str = "no such node";
/// Objects with more keys than this keep a key index, so lookups in big objects stay fast.
const INDEX_FROM: usize = 16;

/// A node of a [`Document`]: a number from 1 that is never reused within its document, so an id kept after its
/// node was removed (or replaced by [`Document::set`]) is refused instead of reaching another node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// The id as a number (from 1).
    pub fn get(self) -> u32 {
        self.0
    }

    /// An id from its number; `None` for 0.
    pub fn from_raw(raw: u32) -> Option<NodeId> {
        (raw != 0).then_some(NodeId(raw))
    }

    fn slot(self) -> usize {
        (self.0 - 1) as usize
    }
}

/// What a node holds.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool,
    /// A whole number that fits an `i64`, held exactly.
    Int,
    /// An `f64`.
    Float,
    /// A number neither `Int` nor `Float` can hold exactly (a whole number beyond `i64`, or a value that
    /// overflows or underflows `f64`), kept as its exact text.
    BigNum,
    /// UTF-8 text.
    String,
    /// Raw bytes. The text formats write them as base64 strings, which read back as strings.
    Bytes,
    /// Items in order.
    Array,
    /// Keys and values, in the order they were added; keys may repeat (see [`Duplicates`]).
    Object,
    /// An XML or HTML element: a name, ordered attributes (name and value strings) and children (elements, text as
    /// strings, comments, CDATA sections, processing instructions). [`Node::html_namespace`] tells HTML's from XML's.
    Element,
    /// A comment's text, in XML or HTML.
    Comment,
    /// An XML CDATA section's text.
    CData,
    /// A processing instruction, in XML or HTML: a target name and its data.
    Instruction,
    /// A DOCTYPE. XML's is kept as its raw text (its entity declarations are never expanded), HTML's as its name and
    /// identifiers.
    Doctype,
}

impl Kind {
    /// A short name: `null`, `bool`, `int`, `float`, `bignum`, `string`, `bytes`, `array`, `object`, `element`,
    /// `comment`, `cdata`, `instruction` or `doctype`.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Null => "null",
            Kind::Bool => "bool",
            Kind::Int => "int",
            Kind::Float => "float",
            Kind::BigNum => "bignum",
            Kind::String => "string",
            Kind::Bytes => "bytes",
            Kind::Array => "array",
            Kind::Object => "object",
            Kind::Element => "element",
            Kind::Comment => "comment",
            Kind::CData => "cdata",
            Kind::Instruction => "instruction",
            Kind::Doctype => "doctype",
        }
    }
}

/// An owned tree of values, handy for building documents in Rust ([`Document::from_value`], [`Document::push`]
/// and the other building calls take one) and for comparing ([`Value::identical`]).
///
/// A `Value` is an ordinary recursive Rust value: keep very deep trees (thousands of levels) in a [`Document`].
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number that fits an `i64`.
    Int(i64),
    /// An `f64`.
    Float(f64),
    /// The exact number text, in JSON number syntax.
    BigNum(String),
    /// UTF-8 text.
    String(String),
    /// Raw bytes (the text formats write them as base64 strings).
    Bytes(Vec<u8>),
    /// Items in order.
    Array(Vec<Value>),
    /// Keys and values in order; keys may repeat.
    Object(Vec<(String, Value)>),
    /// An XML element: its name as written (`prefix:local`), attributes in order, and children.
    Element {
        /// The name, prefix included.
        name: String,
        /// Attribute names and values, in order.
        attrs: Vec<(String, String)>,
        /// Text (strings), elements and the other XML nodes, in order.
        children: Vec<Value>,
    },
    /// An element of an HTML document.
    HtmlElement {
        /// Whether it is HTML's own, SVG's or MathML's.
        namespace: HtmlNamespace,
        /// The name: in lower case, but for some of SVG's (`linearGradient`).
        name: String,
        /// Attribute names and values, in order.
        attrs: Vec<(String, String)>,
        /// Text (strings), elements, comments and instructions, in order. A `<template>`'s contents are here too.
        children: Vec<Value>,
    },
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
    /// A DOCTYPE's raw text, as between `<!DOCTYPE ` and `>`.
    Doctype(String),
}

impl Value {
    /// The kind of this value.
    pub fn kind(&self) -> Kind {
        match self {
            Value::Null => Kind::Null,
            Value::Bool(_) => Kind::Bool,
            Value::Int(_) => Kind::Int,
            Value::Float(_) => Kind::Float,
            Value::BigNum(_) => Kind::BigNum,
            Value::String(_) => Kind::String,
            Value::Bytes(_) => Kind::Bytes,
            Value::Array(_) => Kind::Array,
            Value::Object(_) => Kind::Object,
            Value::Element { .. } | Value::HtmlElement { .. } => Kind::Element,
            Value::Comment(_) => Kind::Comment,
            Value::CData(_) => Kind::CData,
            Value::Instruction { .. } => Kind::Instruction,
            Value::Doctype(_) => Kind::Doctype,
        }
    }

    /// The same tree, floats compared by their bits (so NaN equals the same NaN and `-0.0` differs from `0.0`).
    pub fn identical(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.identical(y)),
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && va.identical(vb))
            }
            (
                Value::Element { name: na, attrs: aa, children: ca },
                Value::Element { name: nb, attrs: ab, children: cb },
            ) => na == nb && aa == ab && ca.len() == cb.len() && ca.iter().zip(cb).all(|(x, y)| x.identical(y)),
            (
                Value::HtmlElement { namespace: sa, name: na, attrs: aa, children: ca },
                Value::HtmlElement { namespace: sb, name: nb, attrs: ab, children: cb },
            ) => {
                let head = sa == sb && na == nb && aa == ab;
                head && ca.len() == cb.len() && ca.iter().zip(cb).all(|(x, y)| x.identical(y))
            }
            _ => self == other,
        }
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Value {
        Value::Bool(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Value {
        Value::Int(v as i64)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Value {
        Value::Int(v as i64)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Value {
        Value::Int(v)
    }
}
impl From<f32> for Value {
    fn from(v: f32) -> Value {
        Value::Float(v as f64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Float(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Value {
        Value::String(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Value {
        Value::String(v)
    }
}
impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Value {
        Value::Array(v)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Value {
        v.map_or(Value::Null, Into::into)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Obj {
    pub(crate) entries: Vec<(Box<str>, NodeId)>,
    /// Key to the position of its first entry; only for objects with more than `INDEX_FROM` entries.
    index: Option<HashMap<Box<str>, usize>>,
}

impl Obj {
    fn find(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(ix) => ix.get(key).copied(),
            None => self.entries.iter().position(|(k, _)| &**k == key),
        }
    }

    fn push(&mut self, key: Box<str>, id: NodeId) {
        let at = self.entries.len();
        if let Some(ix) = &mut self.index {
            ix.entry(key.clone()).or_insert(at);
        }
        self.entries.push((key, id));
        if self.index.is_none() && self.entries.len() > INDEX_FROM {
            self.reindex();
        }
    }

    fn reindex(&mut self) {
        if self.entries.len() <= INDEX_FROM {
            self.index = None;
            return;
        }
        let mut ix = HashMap::with_capacity(self.entries.len());
        for (i, (k, _)) in self.entries.iter().enumerate() {
            ix.entry(k.clone()).or_insert(i);
        }
        self.index = Some(ix);
    }
}

/// An attribute held in its element (attributes are not nodes).
#[derive(Clone, Debug)]
pub(crate) struct Attr {
    pub(crate) name: Box<str>,
    pub(crate) value: Box<str>,
    pub(crate) pos: Pos,
}

#[derive(Clone, Debug)]
pub(crate) struct Elem {
    /// For HTML's elements; XML's have `xmlns` attributes.
    pub(crate) space: Option<HtmlNamespace>,
    pub(crate) name: Box<str>,
    pub(crate) attrs: Vec<Attr>,
    pub(crate) children: Vec<NodeId>,
}

#[derive(Clone, Debug)]
pub(crate) enum Data {
    Dead,
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    BigNum(Box<str>),
    Str(Box<str>),
    Bytes(Box<[u8]>),
    Array(Vec<NodeId>),
    Object(Obj),
    Element(Box<Elem>),
    Comment(Box<str>),
    Cdata(Box<str>),
    Instruction(Box<str>, Box<str>),
    Doctype(Box<str>),
}

impl Data {
    fn kind(&self) -> Option<Kind> {
        Some(match self {
            Data::Dead => return None,
            Data::Null => Kind::Null,
            Data::Bool(_) => Kind::Bool,
            Data::Int(_) => Kind::Int,
            Data::Float(_) => Kind::Float,
            Data::BigNum(_) => Kind::BigNum,
            Data::Str(_) => Kind::String,
            Data::Bytes(_) => Kind::Bytes,
            Data::Array(_) => Kind::Array,
            Data::Object(_) => Kind::Object,
            Data::Element(_) => Kind::Element,
            Data::Comment(_) => Kind::Comment,
            Data::Cdata(_) => Kind::CData,
            Data::Instruction(..) => Kind::Instruction,
            Data::Doctype(_) => Kind::Doctype,
        })
    }

    /// A copy of the node's own part (element name and attributes included); containers start empty.
    fn shallow_copy(&self) -> Data {
        match self {
            Data::Array(_) => Data::Array(Vec::new()),
            Data::Object(_) => Data::Object(Obj::default()),
            Data::Element(e) => Data::Element(Box::new(Elem {
                children: Vec::new(),
                attrs: e.attrs.clone(),
                name: e.name.clone(),
                ..**e
            })),
            d => d.clone(),
        }
    }

    /// The node's own part of a value; containers start empty.
    fn shallow(v: &Value) -> Data {
        match v {
            Value::Null => Data::Null,
            Value::Bool(b) => Data::Bool(*b),
            Value::Int(i) => Data::Int(*i),
            Value::Float(f) => Data::Float(*f),
            Value::BigNum(t) => Data::BigNum(t.as_str().into()),
            Value::String(s) => Data::Str(s.as_str().into()),
            Value::Bytes(b) => Data::Bytes(b.as_slice().into()),
            Value::Array(_) => Data::Array(Vec::new()),
            Value::Object(_) => Data::Object(Obj::default()),
            Value::Element { name, attrs, .. } | Value::HtmlElement { name, attrs, .. } => {
                Data::Element(Box::new(Elem {
                    space: match v {
                        Value::HtmlElement { namespace, .. } => Some(*namespace),
                        _ => None,
                    },
                    name: name.as_str().into(),
                    attrs: attrs
                        .iter()
                        .map(|(n, v)| Attr { name: n.as_str().into(), value: v.as_str().into(), pos: Pos::default() })
                        .collect(),
                    children: Vec::new(),
                }))
            }
            Value::Comment(t) => Data::Comment(t.as_str().into()),
            Value::CData(t) => Data::Cdata(t.as_str().into()),
            Value::Instruction { target, data } => Data::Instruction(target.as_str().into(), data.as_str().into()),
            Value::Doctype(t) => Data::Doctype(t.as_str().into()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Slot {
    data: Data,
    parent: u32,
    pos: Pos,
}

/// A tree of values: the one form every data format reads into and writes from.
///
/// Nodes are addressed by [`NodeId`]; the root is [`Document::root`] (id 1). Read through [`Document::node`]
/// views, change through [`Document::set`], [`Document::push`], [`Document::insert`], [`Document::append`] and
/// [`Document::remove`]. Nodes read from a text keep their [`Pos`] there, so later checks can point into the file.
///
/// ```
/// use brightkiln::data::{Document, Value, WriteOptions};
///
/// let mut doc = Document::new();
/// doc.set(doc.root(), Value::Object(vec![])).unwrap();
/// let tags = doc.insert(doc.root(), "tags", Value::Array(vec![])).unwrap();
/// doc.push(tags, "fast").unwrap();
/// doc.insert(doc.root(), "speed", 2.5).unwrap();
/// assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), r#"{"tags":["fast"],"speed":2.5}"#);
/// ```
#[derive(Clone, Debug)]
pub struct Document {
    slots: Vec<Slot>,
    alive: usize,
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

impl Document {
    /// A document whose root is null.
    pub fn new() -> Document {
        let mut doc = Document::empty();
        doc.slots.push(Slot { data: Data::Null, parent: 0, pos: Pos::default() });
        doc.alive = 1;
        doc
    }

    pub(crate) fn empty() -> Document {
        Document { slots: Vec::new(), alive: 0 }
    }

    /// A document holding `value`. Fails only for a [`Value::BigNum`] that is not a number.
    pub fn from_value(value: &Value) -> Result<Document, DataError> {
        let mut doc = Document::new();
        doc.set(doc.root(), value.clone())?;
        Ok(doc)
    }

    pub(crate) fn alloc(&mut self, data: Data, parent: u32, pos: Pos) -> Result<NodeId, DataError> {
        if self.slots.len() >= (u32::MAX - 1) as usize {
            return Err(DataError::at(pos, "a document holds at most 4294967294 nodes"));
        }
        self.slots.push(Slot { data, parent, pos });
        self.alive += 1;
        Ok(NodeId(self.slots.len() as u32))
    }

    /// Adds `value` under `parent` as [`Document::from_value`] would build it (checked the same way); `key` for an
    /// object parent. For building large trees a piece at a time without a deep [`Value`].
    pub(crate) fn add_value(&mut self, parent: NodeId, key: Option<&str>, value: &Value) -> Result<NodeId, DataError> {
        Document::check(value)?;
        let key = key.map(|k| (k.into(), Pos::default()));
        let c = self.add_child(parent, key, Data::shallow(value), Pos::default(), Duplicates::Keep)?;
        self.fill(c, value)?;
        Ok(c)
    }

    /// A string node with no parent (for reading XML text through [`FromData`](super::FromData)).
    pub(crate) fn loose_str(&mut self, s: &str, pos: Pos) -> Result<NodeId, DataError> {
        self.alloc(Data::Str(s.into()), 0, pos)
    }

    /// Adds `data` under `parent`: an array (no key) or an object (a key, with where it was read for errors).
    pub(crate) fn add_child(
        &mut self,
        parent: NodeId,
        key: Option<(Box<str>, Pos)>,
        data: Data,
        pos: Pos,
        dup: Duplicates,
    ) -> Result<NodeId, DataError> {
        let id = self.alloc(data, parent.0, pos)?;
        enum Outcome {
            Added,
            Replaced(NodeId),
            Duplicate(Box<str>, Pos),
            NotContainer,
        }
        let outcome = match (&mut self.slots[parent.slot()].data, key) {
            (Data::Array(items), None) => {
                items.push(id);
                Outcome::Added
            }
            (Data::Element(e), None) => {
                e.children.push(id);
                Outcome::Added
            }
            (Data::Object(obj), Some((k, kpos))) => match (obj.find(&k), dup) {
                (None, _) | (Some(_), Duplicates::Keep) => {
                    obj.push(k, id);
                    Outcome::Added
                }
                (Some(i), Duplicates::Last) => Outcome::Replaced(std::mem::replace(&mut obj.entries[i].1, id)),
                (Some(_), Duplicates::Error) => Outcome::Duplicate(k, kpos),
            },
            _ => Outcome::NotContainer,
        };
        match outcome {
            Outcome::Added => Ok(id),
            Outcome::Replaced(old) => {
                self.kill(old);
                Ok(id)
            }
            Outcome::Duplicate(k, kpos) => {
                self.kill(id);
                Err(DataError::at(kpos, format!("duplicate key {}", quote_json(&k))))
            }
            Outcome::NotContainer => {
                self.kill(id);
                Err(DataError::at(pos, "that node is not an array or object"))
            }
        }
    }

    /// The root node (id 1).
    pub fn root(&self) -> NodeId {
        NodeId(1)
    }

    /// How many nodes the document holds.
    pub fn node_count(&self) -> usize {
        self.alive
    }

    /// A number above that of every node there ever was.
    #[cfg(feature = "html")]
    pub(crate) fn id_end(&self) -> usize {
        self.slots.len() + 1
    }

    fn slot(&self, id: NodeId) -> Option<&Slot> {
        self.slots.get(id.slot()).filter(|s| !matches!(s.data, Data::Dead))
    }

    pub(crate) fn data(&self, id: NodeId) -> Option<&Data> {
        self.slot(id).map(|s| &s.data)
    }

    pub(crate) fn data_mut(&mut self, id: NodeId) -> Option<&mut Data> {
        self.slots.get_mut(id.slot()).map(|s| &mut s.data).filter(|d| !matches!(d, Data::Dead))
    }

    /// Whether `id` is a node of this document (not removed).
    pub fn contains(&self, id: NodeId) -> bool {
        self.slot(id).is_some()
    }

    /// A view of a node; `None` if there is no such node.
    pub fn node(&self, id: NodeId) -> Option<Node<'_>> {
        self.slot(id).map(|slot| Node { doc: self, id, slot })
    }

    /// The node's kind; `None` if there is no such node.
    pub fn kind(&self, id: NodeId) -> Option<Kind> {
        self.slot(id).and_then(|s| s.data.kind())
    }

    /// The array, object or element holding the node; `None` for the root (or no such node).
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id).and_then(|s| NodeId::from_raw(s.parent))
    }

    fn children(&self, id: NodeId) -> Vec<NodeId> {
        match self.data(id) {
            Some(Data::Array(a)) => a.clone(),
            Some(Data::Object(o)) => o.entries.iter().map(|e| e.1).collect(),
            Some(Data::Element(e)) => e.children.clone(),
            _ => Vec::new(),
        }
    }

    /// Makes node `dst` a copy of node `src` of `from` (everything under it, attributes and positions included),
    /// replacing what it held; `dst` keeps its id and its place. No recursion, so any depth is fine. To copy within
    /// one document, copy into a scratch document first.
    ///
    /// ```
    /// use brightkiln::data::{Document, WriteOptions};
    /// let from = Document::parse_json(r#"{"a": {"b": [1, 2]}}"#).unwrap();
    /// let mut doc = Document::parse_json(r#"{"x": null, "y": 3}"#).unwrap();
    /// let src = from.node(from.root()).unwrap().get("a").unwrap().id();
    /// let dst = doc.node(doc.root()).unwrap().get("x").unwrap().id();
    /// doc.graft(dst, &from, src).unwrap();
    /// assert_eq!(doc.to_json(doc.root(), &WriteOptions::compact()).unwrap(), r#"{"x":{"b":[1,2]},"y":3}"#);
    /// ```
    pub fn graft(&mut self, dst: NodeId, from: &Document, src: NodeId) -> Result<(), DataError> {
        let (Some(top), true) = (from.slot(src), self.contains(dst)) else {
            return Err(DataError::plain(NO_NODE));
        };
        for c in self.children(dst) {
            self.kill(c);
        }
        let slot = &mut self.slots[dst.slot()];
        slot.data = top.data.shallow_copy();
        slot.pos = top.pos;
        let mut stack = vec![(src, dst)];
        while let Some((s, d)) = stack.pop() {
            let kids: Vec<(Option<Box<str>>, NodeId)> = match &from.slots[s.slot()].data {
                Data::Array(a) => a.iter().map(|&c| (None, c)).collect(),
                Data::Element(e) => e.children.iter().map(|&c| (None, c)).collect(),
                Data::Object(o) => o.entries.iter().map(|(k, c)| (Some(k.clone()), *c)).collect(),
                _ => continue,
            };
            for (k, c) in kids {
                let cs = &from.slots[c.slot()];
                let key = k.map(|k| (k, Pos::default()));
                let n = self.add_child(d, key, cs.data.shallow_copy(), cs.pos, Duplicates::Keep)?;
                stack.push((c, n));
            }
        }
        Ok(())
    }

    /// Puts copies of the nodes in the root array of `from` in place of an element's children.
    #[cfg(feature = "html")]
    pub(crate) fn replace_children(&mut self, elem: NodeId, from: &Document) -> Result<(), DataError> {
        let old = match self.data_mut(elem) {
            Some(Data::Element(e)) => std::mem::take(&mut e.children),
            _ => Vec::new(),
        };
        for c in old {
            self.kill(c);
        }
        for c in from.children(from.root()) {
            self.push_copy(elem, from, c)?;
        }
        Ok(())
    }

    /// Adds a copy of a node of another document, and all under it, at the end of an array or element.
    #[cfg(feature = "html")]
    pub(crate) fn push_copy(&mut self, parent: NodeId, from: &Document, src: NodeId) -> Result<NodeId, DataError> {
        let id = self.add_child(parent, None, Data::Null, Pos::default(), Duplicates::Keep)?;
        self.graft(id, from, src)?;
        Ok(id)
    }

    /// Marks a node and everything under it dead (no recursion, so any depth is fine).
    pub(crate) fn kill(&mut self, id: NodeId) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let Some(slot) = self.slots.get_mut(n.slot()) else { continue };
            match std::mem::replace(&mut slot.data, Data::Dead) {
                Data::Dead => continue,
                Data::Array(a) => stack.extend(a),
                Data::Object(o) => stack.extend(o.entries.into_iter().map(|e| e.1)),
                Data::Element(e) => stack.extend(e.children),
                _ => {}
            }
            self.alive -= 1;
        }
    }

    fn check(value: &Value) -> Result<(), DataError> {
        match value {
            Value::BigNum(t) if !is_json_number(t) => {
                Err(DataError::plain(format!("not a valid number: {}", quote_json(clip(t)))))
            }
            Value::Array(items) => items.iter().try_for_each(Document::check),
            Value::Object(entries) => entries.iter().try_for_each(|(_, v)| Document::check(v)),
            Value::Element { children, .. } => {
                super::xml::check_value(value)?;
                children.iter().try_for_each(Document::check)
            }
            Value::HtmlElement { namespace, name, attrs, children } => {
                check_html(*namespace, name, attrs.iter().map(|a| a.0.as_str()))?;
                children.iter().try_for_each(Document::check)
            }
            Value::Instruction { .. } => super::xml::check_value(value),
            _ => Ok(()),
        }
    }

    fn fill(&mut self, id: NodeId, value: &Value) -> Result<(), DataError> {
        match value {
            Value::Array(items)
            | Value::Element { children: items, .. }
            | Value::HtmlElement { children: items, .. } => {
                for v in items {
                    let c = self.add_child(id, None, Data::shallow(v), Pos::default(), Duplicates::Keep)?;
                    self.fill(c, v)?;
                }
            }
            Value::Object(entries) => {
                for (k, v) in entries {
                    let key = Some((k.as_str().into(), Pos::default()));
                    let c = self.add_child(id, key, Data::shallow(v), Pos::default(), Duplicates::Keep)?;
                    self.fill(c, v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Replaces what the node holds with `value`. Its old children are removed (their ids are not reused); the
    /// node keeps its id and its place in its parent.
    pub fn set(&mut self, id: NodeId, value: impl Into<Value>) -> Result<(), DataError> {
        let value = value.into();
        Document::check(&value)?;
        if !self.contains(id) {
            return Err(DataError::plain(NO_NODE));
        }
        for c in self.children(id) {
            self.kill(c);
        }
        let slot = &mut self.slots[id.slot()];
        slot.data = Data::shallow(&value);
        slot.pos = Pos::default();
        self.fill(id, &value)
    }

    fn container(&self, id: NodeId, object: bool) -> Result<(), DataError> {
        match (self.data(id), object) {
            (None, _) => Err(DataError::plain(NO_NODE)),
            (Some(Data::Array(_)), false) | (Some(Data::Element(_)), false) | (Some(Data::Object(_)), true) => Ok(()),
            (Some(_), false) => Err(DataError::plain("that node is not an array")),
            (Some(_), true) => Err(DataError::plain("that node is not an object")),
        }
    }

    fn put(&mut self, parent: NodeId, key: Option<&str>, value: &Value) -> Result<NodeId, DataError> {
        Document::check(value)?;
        let key = key.map(|k| (k.into(), Pos::default()));
        let id = self.add_child(parent, key, Data::shallow(value), Pos::default(), Duplicates::Keep)?;
        self.fill(id, value)?;
        Ok(id)
    }

    /// Adds `value` at the end of an array, or as the last child of an element; returns its id.
    pub fn push(&mut self, array: NodeId, value: impl Into<Value>) -> Result<NodeId, DataError> {
        self.container(array, false)?;
        self.put(array, None, &value.into())
    }

    /// Sets `key` in an object: the value of its first entry is replaced (same id) if the key is there, else a
    /// new entry is added at the end. Returns the value's id.
    pub fn insert(&mut self, object: NodeId, key: &str, value: impl Into<Value>) -> Result<NodeId, DataError> {
        self.container(object, true)?;
        let existing = match self.data(object) {
            Some(Data::Object(o)) => o.find(key).map(|i| o.entries[i].1),
            _ => None,
        };
        match existing {
            Some(id) => self.set(id, value).map(|_| id),
            None => self.put(object, Some(key), &value.into()),
        }
    }

    /// Adds an entry at the end of an object even if the key is already there; returns the value's id.
    pub fn append(&mut self, object: NodeId, key: &str, value: impl Into<Value>) -> Result<NodeId, DataError> {
        self.container(object, true)?;
        self.put(object, Some(key), &value.into())
    }

    /// Removes a node (an array item, an object entry with its key, or an element's child) and everything under it.
    pub fn remove(&mut self, id: NodeId) -> Result<(), DataError> {
        if !self.contains(id) {
            return Err(DataError::plain(NO_NODE));
        }
        let Some(parent) = self.parent(id) else {
            return Err(DataError::plain("the root cannot be removed"));
        };
        match &mut self.slots[parent.slot()].data {
            Data::Array(a) => a.retain(|&c| c != id),
            Data::Element(e) => e.children.retain(|&c| c != id),
            Data::Object(o) => {
                o.entries.retain(|e| e.1 != id);
                o.reindex();
            }
            _ => {}
        }
        self.kill(id);
        Ok(())
    }

    /// The node and everything under it as a [`Value`]; `None` if there is no such node, or if the tree under it
    /// is nested deeper than 512 levels (a `Value` is an ordinary recursive Rust value; walk deeper trees with
    /// [`Node`] views instead).
    pub fn to_value(&self, id: NodeId) -> Option<Value> {
        self.value_at(id, 0)
    }

    fn value_at(&self, id: NodeId, depth: usize) -> Option<Value> {
        if depth > 512 {
            return None;
        }
        Some(match self.data(id)? {
            Data::Dead => return None,
            Data::Null => Value::Null,
            Data::Bool(b) => Value::Bool(*b),
            Data::Int(i) => Value::Int(*i),
            Data::Float(f) => Value::Float(*f),
            Data::BigNum(t) => Value::BigNum(t.to_string()),
            Data::Str(s) => Value::String(s.to_string()),
            Data::Bytes(b) => Value::Bytes(b.to_vec()),
            Data::Array(a) => Value::Array(a.iter().map(|&c| self.value_at(c, depth + 1)).collect::<Option<_>>()?),
            Data::Object(o) => Value::Object(
                o.entries
                    .iter()
                    .map(|(k, c)| Some((k.to_string(), self.value_at(*c, depth + 1)?)))
                    .collect::<Option<_>>()?,
            ),
            Data::Element(e) => {
                let name = e.name.to_string();
                let attrs = e.attrs.iter().map(|a| (a.name.to_string(), a.value.to_string())).collect();
                let children = e.children.iter().map(|&c| self.value_at(c, depth + 1)).collect::<Option<_>>()?;
                match e.space {
                    Some(namespace) => Value::HtmlElement { namespace, name, attrs, children },
                    None => Value::Element { name, attrs, children },
                }
            }
            Data::Comment(t) => Value::Comment(t.to_string()),
            Data::Cdata(t) => Value::CData(t.to_string()),
            Data::Instruction(t, d) => Value::Instruction { target: t.to_string(), data: d.to_string() },
            Data::Doctype(t) => Value::Doctype(t.to_string()),
        })
    }

    /// Whether node `a` here and node `b` in `other` hold the same tree: same kinds, values, key order and
    /// lengths, floats compared by their bits. Positions are not compared. Works at any depth.
    pub fn same(&self, a: NodeId, other: &Document, b: NodeId) -> bool {
        let mut stack = vec![(a, b)];
        while let Some((x, y)) = stack.pop() {
            let (Some(dx), Some(dy)) = (self.data(x), other.data(y)) else { return false };
            let equal = match (dx, dy) {
                (Data::Null, Data::Null) => true,
                (Data::Bool(p), Data::Bool(q)) => p == q,
                (Data::Int(p), Data::Int(q)) => p == q,
                (Data::Float(p), Data::Float(q)) => p.to_bits() == q.to_bits(),
                (Data::BigNum(p), Data::BigNum(q))
                | (Data::Str(p), Data::Str(q))
                | (Data::Comment(p), Data::Comment(q))
                | (Data::Cdata(p), Data::Cdata(q))
                | (Data::Doctype(p), Data::Doctype(q)) => p == q,
                (Data::Instruction(p, d), Data::Instruction(q, e)) => p == q && d == e,
                (Data::Element(p), Data::Element(q)) => {
                    let head = p.space == q.space
                        && p.name == q.name
                        && p.children.len() == q.children.len()
                        && p.attrs.len() == q.attrs.len()
                        && p.attrs.iter().zip(&q.attrs).all(|(x, y)| x.name == y.name && x.value == y.value);
                    stack.extend(p.children.iter().copied().zip(q.children.iter().copied()));
                    head
                }
                (Data::Bytes(p), Data::Bytes(q)) => p == q,
                (Data::Array(p), Data::Array(q)) => {
                    stack.extend(p.iter().copied().zip(q.iter().copied()));
                    p.len() == q.len()
                }
                (Data::Object(p), Data::Object(q)) => {
                    let keys =
                        p.entries.len() == q.entries.len() && p.entries.iter().zip(&q.entries).all(|(e, f)| e.0 == f.0);
                    stack.extend(p.entries.iter().zip(&q.entries).map(|(e, f)| (e.1, f.1)));
                    keys
                }
                _ => false,
            };
            if !equal {
                return false;
            }
        }
        true
    }
}

/// Text cut to at most 40 characters, for messages.
pub(crate) fn clip(t: &str) -> &str {
    match t.char_indices().nth(40) {
        Some((i, _)) => &t[..i],
        None => t,
    }
}

/// A read-only view of one node of a [`Document`].
///
/// ```
/// use brightkiln::data::{Document, Kind};
///
/// let doc = Document::parse_json("{\"a\": [1, 2.5, \"x\"],\n \"b\": null}").unwrap();
/// let a = doc.node(doc.root()).unwrap().get("a").unwrap();
/// assert_eq!(a.kind(), Kind::Array);
/// assert_eq!(a.len(), 3);
/// assert_eq!(a.at(0).unwrap().as_i64(), Some(1));
/// assert_eq!(a.at(1).unwrap().as_f64(), Some(2.5));
/// assert_eq!(a.at(2).unwrap().as_str(), Some("x"));
/// let b = doc.node(doc.root()).unwrap().get("b").unwrap();
/// assert_eq!((b.pos().line, b.pos().column), (2, 7));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    doc: &'a Document,
    id: NodeId,
    slot: &'a Slot,
}

impl<'a> Node<'a> {
    /// The node's id.
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// The document it is in.
    pub fn document(&self) -> &'a Document {
        self.doc
    }

    /// What the node holds.
    pub fn kind(&self) -> Kind {
        self.slot.data.kind().unwrap_or(Kind::Null)
    }

    /// Where the node was read from (line 0 for nodes made in code).
    pub fn pos(&self) -> Pos {
        self.slot.pos
    }

    /// The array, object or element holding this node; `None` for the root.
    pub fn parent(&self) -> Option<Node<'a>> {
        NodeId::from_raw(self.slot.parent).and_then(|p| self.doc.node(p))
    }

    /// Whether the node is null.
    pub fn is_null(&self) -> bool {
        matches!(self.slot.data, Data::Null)
    }

    /// The value of a bool node.
    pub fn as_bool(&self) -> Option<bool> {
        match self.slot.data {
            Data::Bool(b) => Some(b),
            _ => None,
        }
    }

    /// The value of an int node (exact).
    pub fn as_i64(&self) -> Option<i64> {
        match self.slot.data {
            Data::Int(i) => Some(i),
            _ => None,
        }
    }

    /// A number as an `f64`: a float as it is, an int or a bignum rounded to the nearest `f64` (a bignum beyond
    /// the `f64` range gives an infinity).
    pub fn as_f64(&self) -> Option<f64> {
        match &self.slot.data {
            Data::Float(f) => Some(*f),
            Data::Int(i) => Some(*i as f64),
            Data::BigNum(t) => t.parse().ok(),
            _ => None,
        }
    }

    /// The exact text of a bignum node.
    pub fn as_bignum(&self) -> Option<&'a str> {
        match &self.slot.data {
            Data::BigNum(t) => Some(t),
            _ => None,
        }
    }

    /// The text of a string node.
    pub fn as_str(&self) -> Option<&'a str> {
        match &self.slot.data {
            Data::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The bytes of a bytes node.
    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match &self.slot.data {
            Data::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// How many items (array), entries (object) or children (element) the node has; 0 for other kinds.
    pub fn len(&self) -> usize {
        match &self.slot.data {
            Data::Array(a) => a.len(),
            Data::Object(o) => o.entries.len(),
            Data::Element(e) => e.children.len(),
            _ => 0,
        }
    }

    /// Whether [`Node::len`] is 0.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Item `i` of an array, the value of entry `i` of an object, or child `i` of an element.
    pub fn at(&self, i: usize) -> Option<Node<'a>> {
        let id = match &self.slot.data {
            Data::Array(a) => *a.get(i)?,
            Data::Object(o) => o.entries.get(i)?.1,
            Data::Element(e) => *e.children.get(i)?,
            _ => return None,
        };
        self.doc.node(id)
    }

    /// The key of entry `i` of an object.
    pub fn key_at(&self, i: usize) -> Option<&'a str> {
        match &self.slot.data {
            Data::Object(o) => o.entries.get(i).map(|e| &*e.0),
            _ => None,
        }
    }

    /// The value of the first entry with this key, in an object.
    pub fn get(&self, key: &str) -> Option<Node<'a>> {
        match &self.slot.data {
            Data::Object(o) => o.find(key).and_then(|i| self.doc.node(o.entries[i].1)),
            _ => None,
        }
    }

    /// The values of every entry with this key, in order.
    pub fn get_all(&self, key: &'a str) -> impl Iterator<Item = Node<'a>> + 'a {
        self.entries().filter(move |(k, _)| *k == key).map(|(_, n)| n)
    }

    /// An array's items, an object's values, or an element's children, in order.
    pub fn items(&self) -> impl Iterator<Item = Node<'a>> + 'a {
        let doc = self.doc;
        let (items, entries): (&'a [NodeId], &'a [(Box<str>, NodeId)]) = match &self.slot.data {
            Data::Array(a) => (a, &[]),
            Data::Element(e) => (&e.children, &[]),
            Data::Object(o) => (&[], &o.entries),
            _ => (&[], &[]),
        };
        items.iter().copied().chain(entries.iter().map(|e| e.1)).filter_map(move |id| doc.node(id))
    }

    /// An object's entries as (key, value), in order; nothing for other kinds.
    pub fn entries(&self) -> impl Iterator<Item = (&'a str, Node<'a>)> + 'a {
        let doc = self.doc;
        let entries: &'a [(Box<str>, NodeId)] = match &self.slot.data {
            Data::Object(o) => &o.entries,
            _ => &[],
        };
        entries.iter().filter_map(move |(k, id)| doc.node(*id).map(|n| (&**k, n)))
    }

    /// The node and everything under it as a [`Value`]. [`Value::Null`] if it is nested deeper than 512 levels, as an HTML page
    /// can be: [`Document::to_value`] tells that apart.
    pub fn to_value(&self) -> Value {
        self.doc.to_value(self.id).unwrap_or(Value::Null)
    }

    /// An element's name (XML's as written, `prefix:local`), or a processing instruction's target.
    pub fn name(&self) -> Option<&'a str> {
        match &self.slot.data {
            Data::Element(e) => Some(&e.name),
            Data::Instruction(t, _) => Some(t),
            _ => None,
        }
    }

    /// Which language an HTML document's element belongs to: `<svg>` and what is in it are SVG's. `None` for an XML
    /// document's elements and for other nodes.
    pub fn html_namespace(&self) -> Option<HtmlNamespace> {
        match &self.slot.data {
            Data::Element(e) => e.space,
            _ => None,
        }
    }

    /// An element's attributes in order, as (name, value); empty for other nodes.
    pub fn attrs(&self) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        let attrs: &'a [super::tree::Attr] = match &self.slot.data {
            Data::Element(e) => &e.attrs,
            _ => &[],
        };
        attrs.iter().map(|a| (&*a.name, &*a.value))
    }

    /// The value of an element's attribute.
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.attr_slot(name).map(|a| &*a.value)
    }

    /// Where an element's attribute was read (line 0 if it was made in code).
    pub fn attr_pos(&self, name: &str) -> Option<Pos> {
        self.attr_slot(name).map(|a| a.pos)
    }

    fn attr_slot(&self, name: &str) -> Option<&'a Attr> {
        match &self.slot.data {
            Data::Element(e) => e.attrs.iter().find(|a| &*a.name == name),
            _ => None,
        }
    }

    /// The text a node holds: a string's, a comment's, a CDATA section's, a DOCTYPE's raw text, or a processing
    /// instruction's data.
    pub fn text(&self) -> Option<&'a str> {
        match &self.slot.data {
            Data::Str(t) | Data::Comment(t) | Data::Cdata(t) | Data::Doctype(t) | Data::Instruction(_, t) => Some(t),
            _ => None,
        }
    }

    /// All the text in a node, as a page's `textContent`: every string and CDATA section under it, however deep, joined. What a
    /// `<template>` in an HTML page holds is not in the page and left out, unless this is the template. A node that holds text
    /// itself gives [`Node::text`]; numbers and the like give nothing.
    ///
    /// ```
    /// use brightkiln::data::Document;
    ///
    /// let doc = Document::parse_xml("<p>One <b>and <i>two</i></b><!-- not this --></p>").unwrap();
    /// assert_eq!(doc.node(doc.root()).unwrap().text_content(), "One and two");
    /// ```
    pub fn text_content(&self) -> String {
        if let Some(t) = self.text() {
            return t.to_string();
        }
        let mut out = String::new();
        let mut work: Vec<Node<'a>> = self.items().collect();
        work.reverse();
        while let Some(n) = work.pop() {
            match n.kind() {
                Kind::String | Kind::CData => out.push_str(n.text().unwrap_or("")),
                Kind::Element if n.name() == Some("template") && n.html_namespace() == Some(HtmlNamespace::Html) => {}
                _ => {
                    let from = work.len();
                    work.extend(n.items());
                    work[from..].reverse();
                }
            }
        }
        out
    }
}
