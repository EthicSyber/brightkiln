//! Building documents from events, one value at a time.

use super::error::{DataError, Pos};
use super::events::{Ev, Order};
use super::json::Event;
use super::tree::{Attr, Data, Document, Elem, NodeId};
use super::writers::xml_ok;
use super::{Duplicates, ReadOptions};

/// Builds a [`Document`] from events: hand it every event of a value (from any reader, or made in code) and it
/// gives back the document when the value is complete, then starts on the next. Events keep their positions,
/// so mapping errors ([`Document::map`]) point into the source.
///
/// With [`Events`](super::Events) this reads a file of any size one record at a time: take the outer array's
/// start yourself, then build each item.
///
/// ```
/// use brightkiln::data::{DocBuilder, Event, Events, JsonReader, MapOptions, ReadOptions};
///
/// let file = std::io::Cursor::new(br#"[{"hp": 3}, {"hp": 5}, {"hp": 7}]"#.to_vec());
/// let opts = ReadOptions::default();
/// let mut events = Events::new(file, JsonReader::new(&opts));
/// assert_eq!(events.next().unwrap().unwrap().0, Event::StartArray);
/// let mut builder = DocBuilder::new(&opts);
/// let mut total = 0;
/// for item in events {
///     let (event, pos) = item.unwrap();
///     if builder.depth() == 0 && event == Event::EndArray {
///         break;
///     }
///     if let Some(doc) = builder.push(event, pos).unwrap() {
///         let hp = doc.node(doc.root()).unwrap().get("hp").unwrap().id();
///         total += doc.map::<i32>(hp, &MapOptions::default()).unwrap();
///     }
/// }
/// assert_eq!(total, 15);
/// ```
pub struct DocBuilder {
    doc: Document,
    stack: Vec<NodeId>,
    key: Option<(Box<str>, Pos)>,
    order: Order,
    dup: Duplicates,
    max_depth: usize,
    html_depth: usize,
    max_nodes: usize,
    attrs_total: usize,
    failed: Option<DataError>,
}

impl DocBuilder {
    /// A builder keeping `opts`' duplicate-key rule and its depth and node limits.
    pub fn new(opts: &ReadOptions) -> DocBuilder {
        DocBuilder {
            doc: Document::empty(),
            stack: Vec::new(),
            key: None,
            order: Order::new(true),
            dup: opts.duplicates,
            max_depth: opts.limits.max_depth,
            html_depth: opts.limits.html_depth(),
            max_nodes: opts.limits.max_nodes,
            attrs_total: 0,
            failed: None,
        }
    }

    /// How many containers of the value being built are open (0 between values).
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Takes one event (`pos` is where it was read; `Pos::default()` for none). Gives the document when this
    /// event completes a value. Events must come in a valid order (as for the streaming writers) and follow the
    /// tree's rules; after an error every call gives that error again.
    pub fn push(&mut self, event: Event, pos: Pos) -> Result<Option<Document>, DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        match self.take(event, pos) {
            Ok(done) => Ok(done),
            Err(e) => {
                self.failed = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Checks that no value is half built: an error when containers are still open.
    pub fn finish(&self) -> Result<(), DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        self.order.finish()
    }

    fn take(&mut self, event: Event, pos: Pos) -> Result<Option<Document>, DataError> {
        let ev = Ev::of(&event);
        self.order.check(&ev).map_err(|e| DataError::at(pos, e.message))?;
        xml_ok(&ev).map_err(|e| DataError::at(pos, e.message))?;
        let opens = matches!(ev, Ev::StartArray | Ev::StartObject | Ev::StartElement(..));
        // (the list of a page's top nodes is a level here, and none when HTML is read)
        let html = matches!(event, Event::StartHtmlElement { .. });
        let max = if html { self.html_depth } else { self.max_depth };
        if opens && self.stack.len() >= max.saturating_add(usize::from(html)) {
            return Err(DataError::at(pos, format!("nesting is deeper than the limit of {max}")));
        }
        self.order.apply(&ev);
        let mut need = 1;
        let data = match event {
            Event::Key(k) => {
                self.key = Some((k.into_boxed_str(), pos));
                return Ok(None);
            }
            Event::EndObject | Event::EndArray | Event::EndElement => {
                self.stack.pop();
                return Ok(self.complete());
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
                let attrs = attrs
                    .into_iter()
                    .map(|(n, v)| Attr { name: n.into_boxed_str(), value: v.into_boxed_str(), pos: Pos::default() })
                    .collect();
                Data::Element(Box::new(Elem { space, name: name.into_boxed_str(), attrs, children: Vec::new() }))
            }
            Event::Comment(t) => Data::Comment(t.into_boxed_str()),
            Event::CData(t) => Data::Cdata(t.into_boxed_str()),
            Event::Instruction { target, data } => Data::Instruction(target.into_boxed_str(), data.into_boxed_str()),
            Event::Doctype(t) => Data::Doctype(t.into_boxed_str()),
        };
        let max = self.max_nodes;
        if self.doc.node_count().saturating_add(self.attrs_total).saturating_add(need) > max {
            return Err(DataError::at(pos, format!("the document has more nodes than the limit of {max}")));
        }
        self.attrs_total += need - 1;
        let id = match self.stack.last() {
            None => self.doc.alloc(data, 0, pos)?,
            Some(&parent) => self.doc.add_child(parent, self.key.take(), data, pos, self.dup)?,
        };
        if opens {
            self.stack.push(id);
            return Ok(None);
        }
        Ok(self.complete())
    }

    fn complete(&mut self) -> Option<Document> {
        if !self.stack.is_empty() {
            return None;
        }
        self.attrs_total = 0;
        Some(std::mem::replace(&mut self.doc, Document::empty()))
    }
}
