//! The tree that HTML's rules build, while they build it: its nodes, the elements still open, the formatting that a badly
//! nested page repeats, and where the next node goes (the HTML Standard's sections 13.2.4 and 13.2.6.1). The rules themselves
//! are in `rules.rs`.
//!
//! Nodes are linked to their neighbours, so that the rules can move them anywhere at once; [`Tree::finish`] makes the
//! [`Document`] of what is left in the tree.

use super::super::error::{DataError, Pos};
use super::super::tree::{Attr, Data, Document, Elem};
use super::super::{Duplicates, HtmlNamespace, Limits};
use super::rules::Mode;
use super::tags::{bits, is, Tag, TAG_COUNT};
use super::{tokenizer, HtmlAttr, HtmlError, HtmlQuirks};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

/// No node, or in the list of formatting elements a marker.
pub(super) const NIL: u32 = u32::MAX;
/// The document's own node.
pub(super) const ROOT: u32 = 0;

/// The nodes a page may have when no limit is set: this many, and [`NODES_PER_BYTE`] for each byte of it read so far. A page's
/// own tags make at most one for two bytes; only elements that a badly nested page repeats go past this. Real pages of
/// more than 5 KB make 0.13 at most (dev/internals.md).
const NODES_FREE: u64 = 50_000;
const NODES_PER_BYTE: u64 = 1;
/// This much text in a repeated element's attributes counts as another node.
const REPEATED_TEXT: usize = 64;

/// An element from its start tag.
#[derive(Debug)]
pub(super) struct El {
    pub(super) space: HtmlNamespace,
    pub(super) tag: Tag,
    /// See [`is`].
    pub(super) bits: u8,
    /// Whether it is among the open elements.
    pub(super) open: bool,
    pub(super) name: String,
    pub(super) attrs: Vec<HtmlAttr>,
}

impl El {
    pub(super) fn new(space: HtmlNamespace, tag: Tag, name: String, attrs: Vec<HtmlAttr>) -> El {
        let holds_html = tag == Tag::AnnotationXml
            && attrs.iter().any(|a| {
                let html = |v: &str| a.value.eq_ignore_ascii_case(v);
                a.name == "encoding" && (html("text/html") || html("application/xhtml+xml"))
            });
        El { space, tag, bits: bits(space, tag, holds_html), open: false, name, attrs }
    }
}

#[derive(Debug)]
enum What {
    Root,
    Element(Box<El>),
    Text(String),
    Comment(String),
    Instruction(String, String),
    Doctype(String),
}

#[derive(Debug)]
struct Node {
    parent: u32,
    prev: u32,
    next: u32,
    first: u32,
    last: u32,
    pos: Pos,
    what: What,
}

/// Where a node goes: into a node, before one of its children or at its end ([`NIL`]).
type Place = (u32, u32);

/// The standard's "form element pointer".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    None,
    /// One around the element whose contents are being read.
    Outside,
    In(u32),
}

/// The element whose contents a fragment is.
#[derive(Debug)]
pub(super) struct Context {
    pub(super) element: El,
    /// Whether it is a `<form>` or in one.
    pub(super) in_form: bool,
    pub(super) quirks: HtmlQuirks,
}

#[derive(Debug)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    /// The open elements, the outermost first.
    pub(super) stack: Vec<u32>,
    /// How many open elements of HTML's own have each tag.
    open: [u32; TAG_COUNT],
    /// The "active formatting elements", with markers.
    pub(super) formatting: Vec<u32>,
    pub(super) mode: Mode,
    pub(super) original: Mode,
    pub(super) templates: Vec<Mode>,
    pub(super) head: u32,
    pub(super) form: Form,
    pub(super) context: Option<El>,
    pub(super) scripting: bool,
    pub(super) frameset_ok: bool,
    /// Put what does not belong in a table before it ("foster parenting").
    pub(super) foster: bool,
    /// Leave out a line end if it is next.
    pub(super) skip_line_end: bool,
    pub(super) table_text: String,
    pub(super) table_text_pos: Pos,
    pub(super) quirks: HtmlQuirks,
    /// How the tokenizer is to go on.
    pub(super) read_as: Option<tokenizer::Mode>,
    /// The encoding a `<meta>` names, the last one met.
    pub(super) declared: Option<crate::web::encoding::Encoding>,
    /// The names of the attributes of `<html>` and `<body>`, once more of those tags add to them.
    names: [Option<HashSet<String>>; 2],
    /// Where the token being read is.
    pub(super) pos: Pos,
    /// How far the input is read, in bytes.
    pub(super) used: u64,
    /// Nodes made, attributes counted too, and what repeated attributes add.
    made: u64,
    repeated: u64,
    limits: Limits,
    max_errors: usize,
    pub(super) errors: Vec<HtmlError>,
}

/// The attributes' hash, whatever their order.
fn attrs_hash(attrs: &[HtmlAttr]) -> u64 {
    attrs.iter().fold(attrs.len() as u64, |sum, a| {
        let mut h = DefaultHasher::new();
        (&a.name, &a.value).hash(&mut h);
        sum.wrapping_add(h.finish())
    })
}

fn same_attrs(a: &[HtmlAttr], b: &[HtmlAttr]) -> bool {
    let sorted = |attrs: &[HtmlAttr]| {
        let mut v: Vec<(String, String)> = attrs.iter().map(|a| (a.name.clone(), a.value.clone())).collect();
        v.sort_unstable();
        v
    };
    a.len() == b.len()
        && (a.iter().zip(b).all(|(x, y)| x.name == y.name && x.value == y.value)
            || (attrs_hash(a) == attrs_hash(b) && sorted(a) == sorted(b)))
}

impl Tree {
    pub(super) fn new(limits: Limits, scripting: bool, max_errors: usize) -> Tree {
        let root =
            Node { parent: NIL, prev: NIL, next: NIL, first: NIL, last: NIL, pos: Pos::start(), what: What::Root };
        Tree {
            nodes: vec![root],
            stack: Vec::new(),
            open: [0; TAG_COUNT],
            formatting: Vec::new(),
            mode: Mode::Initial,
            original: Mode::Initial,
            templates: Vec::new(),
            head: NIL,
            form: Form::None,
            context: None,
            scripting,
            frameset_ok: true,
            foster: false,
            skip_line_end: false,
            table_text: String::new(),
            table_text_pos: Pos::default(),
            quirks: HtmlQuirks::No,
            read_as: None,
            declared: None,
            names: [None, None],
            pos: Pos::start(),
            used: 0,
            made: 1,
            repeated: 0,
            limits,
            max_errors,
            errors: Vec::new(),
        }
    }

    pub(super) fn error(&mut self, code: &'static str) {
        if self.errors.len() < self.max_errors {
            self.errors.push(HtmlError { code, pos: self.pos });
        }
    }

    // Elements

    pub(super) fn el(&self, node: u32) -> Option<&El> {
        match &self.nodes.get(node as usize)?.what {
            What::Element(e) => Some(e),
            _ => None,
        }
    }

    fn el_mut(&mut self, node: u32) -> Option<&mut El> {
        match &mut self.nodes.get_mut(node as usize)?.what {
            What::Element(e) => Some(e),
            _ => None,
        }
    }

    /// HTML's own tag of an element, or `Other` for SVG's and MathML's.
    pub(super) fn tag(&self, node: u32) -> Tag {
        self.el(node).filter(|e| e.space == HtmlNamespace::Html).map_or(Tag::Other, |e| e.tag)
    }

    pub(super) fn bits(&self, node: u32) -> u8 {
        self.el(node).map_or(0, |e| e.bits)
    }

    /// The element opened last.
    pub(super) fn current(&self) -> u32 {
        self.stack.last().copied().unwrap_or(NIL)
    }

    pub(super) fn current_tag(&self) -> Tag {
        self.tag(self.current())
    }

    /// The standard's "adjusted current node".
    pub(super) fn adjusted(&self) -> Option<&El> {
        match &self.context {
            Some(e) if self.stack.len() == 1 => Some(e),
            _ => self.el(self.current()),
        }
    }

    // Nodes

    /// Checks the number of nodes, after `more` were made.
    fn count(&mut self, more: usize) -> Result<(), DataError> {
        self.made = self.made.saturating_add(more as u64);
        let (made, max) = if self.limits.max_nodes != usize::MAX {
            (self.made, self.limits.max_nodes as u64)
        } else if self.limits == Limits::none() {
            return Ok(());
        } else {
            let max = NODES_FREE.saturating_add(self.used.saturating_mul(NODES_PER_BYTE));
            (self.made.saturating_add(self.repeated), max)
        };
        if made <= max && self.nodes.len() < NIL as usize {
            return Ok(());
        }
        let why = if self.limits.max_nodes == usize::MAX { " for a page of its size" } else { "" };
        Err(DataError::at(self.pos, format!("the document has more nodes than the limit of {max}{why}")))
    }

    fn make(&mut self, what: What, pos: Pos) -> Result<u32, DataError> {
        let attrs = if let What::Element(e) = &what { e.attrs.len() } else { 0 };
        self.count(attrs + 1)?;
        self.nodes.push(Node { parent: NIL, prev: NIL, next: NIL, first: NIL, last: NIL, pos, what });
        Ok((self.nodes.len() - 1) as u32)
    }

    pub(super) fn make_element(&mut self, el: El) -> Result<u32, DataError> {
        self.make(What::Element(Box::new(el)), self.pos)
    }

    /// Another element from the start tag of `node`.
    pub(super) fn make_again(&mut self, node: u32) -> Result<u32, DataError> {
        let Some(e) = self.el(node) else { return Ok(node) };
        let text: usize = e.attrs.iter().map(|a| a.name.len() + a.value.len()).sum();
        let el = El::new(HtmlNamespace::Html, e.tag, e.name.clone(), e.attrs.clone());
        self.repeated = self.repeated.saturating_add((text / REPEATED_TEXT) as u64);
        let pos = self.nodes[node as usize].pos;
        self.make(What::Element(Box::new(el)), pos)
    }

    pub(super) fn unlink(&mut self, node: u32) {
        let Node { parent, prev, next, .. } = self.nodes[node as usize];
        if parent == NIL {
            return;
        }
        match self.nodes.get_mut(prev as usize) {
            Some(n) => n.next = next,
            None => self.nodes[parent as usize].first = next,
        }
        match self.nodes.get_mut(next as usize) {
            Some(n) => n.prev = prev,
            None => self.nodes[parent as usize].last = prev,
        }
        let n = &mut self.nodes[node as usize];
        (n.parent, n.prev, n.next) = (NIL, NIL, NIL);
    }

    pub(super) fn link(&mut self, node: u32, (parent, before): Place) {
        let prev = match self.nodes.get_mut(before as usize) {
            Some(n) => std::mem::replace(&mut n.prev, node),
            None => std::mem::replace(&mut self.nodes[parent as usize].last, node),
        };
        match self.nodes.get_mut(prev as usize) {
            Some(n) => n.next = node,
            None => self.nodes[parent as usize].first = node,
        }
        let n = &mut self.nodes[node as usize];
        (n.parent, n.prev, n.next) = (parent, prev, before);
    }

    /// Moves everything in `from` into `to`, which is empty.
    pub(super) fn move_children(&mut self, from: u32, to: u32) {
        let f = &mut self.nodes[from as usize];
        let (first, last) = (std::mem::replace(&mut f.first, NIL), std::mem::replace(&mut f.last, NIL));
        let t = &mut self.nodes[to as usize];
        (t.first, t.last) = (first, last);
        let mut at = first;
        while let Some(n) = self.nodes.get_mut(at as usize) {
            n.parent = to;
            at = n.next;
        }
    }

    /// The standard's "appropriate place for inserting a node", in `target` or the current node.
    pub(super) fn place(&self, target: Option<u32>) -> Place {
        let target = target.unwrap_or_else(|| self.current());
        let table = matches!(self.tag(target), Tag::Table | Tag::Tbody | Tag::Tfoot | Tag::Thead | Tag::Tr);
        if !(self.foster && table) {
            return (target, NIL);
        }
        let found = self.stack.iter().rposition(|&n| matches!(self.tag(n), Tag::Table | Tag::Template));
        let Some(at) = found else { return (self.stack[0], NIL) };
        let node = self.stack[at];
        if self.tag(node) == Tag::Template {
            return (node, NIL);
        }
        match self.nodes[node as usize].parent {
            NIL => (self.stack[at.saturating_sub(1)], NIL),
            parent => (parent, node),
        }
    }

    /// Adds text at the appropriate place, to the text that is there.
    pub(super) fn insert_text(&mut self, text: &str) -> Result<(), DataError> {
        if text.is_empty() || self.stack.is_empty() {
            return Ok(());
        }
        let (parent, before) = self.place(None);
        let prev = match self.nodes.get(before as usize) {
            Some(n) => n.prev,
            None => self.nodes[parent as usize].last,
        };
        let max = self.limits.max_string;
        let (long, start) = match self.nodes.get_mut(prev as usize) {
            Some(Node { what: What::Text(t), pos, .. }) => {
                t.push_str(text);
                (t.len() > max, *pos)
            }
            _ => (text.len() > max, self.pos),
        };
        if long {
            return Err(DataError::at(start, format!("text is longer than the limit of {max} bytes")));
        }
        if matches!(self.nodes.get(prev as usize), Some(Node { what: What::Text(_), .. })) {
            return Ok(());
        }
        let node = self.make(What::Text(text.to_string()), self.pos)?;
        self.link(node, (parent, before));
        Ok(())
    }

    pub(super) fn insert_comment(&mut self, text: &mut String, at: Place) -> Result<(), DataError> {
        let node = self.make(What::Comment(std::mem::take(text)), self.pos)?;
        self.link(node, at);
        Ok(())
    }

    pub(super) fn insert_instruction(
        &mut self,
        (target, data): (&mut String, &mut String),
        at: Place,
    ) -> Result<(), DataError> {
        let node = self.make(What::Instruction(std::mem::take(target), std::mem::take(data)), self.pos)?;
        self.link(node, at);
        Ok(())
    }

    pub(super) fn insert_doctype(&mut self, text: String) -> Result<(), DataError> {
        let node = self.make(What::Doctype(text), self.pos)?;
        self.link(node, (ROOT, NIL));
        Ok(())
    }

    /// Makes an element, puts it at the appropriate place and opens it.
    pub(super) fn insert_element(&mut self, el: El) -> Result<u32, DataError> {
        let node = self.make_element(el)?;
        self.link(node, self.place(None));
        self.push(node)?;
        Ok(node)
    }

    /// Gives an open element (`<html>`: 0, `<body>`: 1) the attributes it does not have.
    pub(super) fn add_attrs(&mut self, which: usize, attrs: Vec<HtmlAttr>) -> Result<(), DataError> {
        let Some(&node) = self.stack.get(which) else { return Ok(()) };
        self.count(attrs.len())?;
        let mut names = self.names[which].take();
        if let Some(e) = self.el_mut(node) {
            let names = names.get_or_insert_with(|| e.attrs.iter().map(|a| a.name.clone()).collect());
            e.attrs.extend(attrs.into_iter().filter(|a| names.insert(a.name.clone())));
        }
        self.names[which] = names;
        Ok(())
    }

    // The open elements

    pub(super) fn push(&mut self, node: u32) -> Result<(), DataError> {
        let max = self.limits.html_depth();
        // (a fragment's root is not in its document)
        if self.stack.len() - usize::from(self.context.is_some() && !self.stack.is_empty()) >= max {
            return Err(DataError::at(self.pos, format!("nesting is deeper than the limit of {max}")));
        }
        self.stack.push(node);
        self.opened(node);
        Ok(())
    }

    fn opened(&mut self, node: u32) {
        self.open[self.tag(node) as usize] += 1;
        if let Some(e) = self.el_mut(node) {
            e.open = true;
        }
    }

    fn closed(&mut self, node: u32) {
        self.open[self.tag(node) as usize] -= 1;
        if let Some(e) = self.el_mut(node) {
            e.open = false;
        }
    }

    pub(super) fn pop(&mut self) {
        if let Some(node) = self.stack.pop() {
            self.closed(node);
        }
    }

    /// Takes the open element at `at` out of the middle.
    pub(super) fn close_at(&mut self, at: usize) {
        let node = self.stack.remove(at);
        self.closed(node);
    }

    pub(super) fn close(&mut self, node: u32) {
        if let Some(at) = self.stack.iter().rposition(|&n| n == node) {
            self.close_at(at);
        }
    }

    pub(super) fn open_at(&mut self, at: usize, node: u32) {
        self.stack.insert(at, node);
        self.opened(node);
    }

    pub(super) fn is_open(&self, tag: Tag) -> bool {
        self.open[tag as usize] > 0
    }

    /// Closes elements up to and with the last for which `last` holds.
    pub(super) fn pop_to(&mut self, last: impl Fn(Tag) -> bool) {
        while let Some(&node) = self.stack.last() {
            let tag = self.tag(node);
            self.pop();
            if last(tag) {
                break;
            }
        }
    }

    /// Closes elements until one for which `keep` holds is the current one.
    pub(super) fn pop_until(&mut self, keep: impl Fn(Tag) -> bool) {
        while self.stack.len() > 1 && !keep(self.current_tag()) {
            self.pop();
        }
    }

    /// Whether an element of HTML's is open with no element between that has one of the bits `ends`.
    pub(super) fn in_scope(&self, tag: Tag, ends: u8) -> bool {
        self.is_open(tag) && self.any_in_scope(|t| t == tag, ends)
    }

    pub(super) fn any_in_scope(&self, wanted: impl Fn(Tag) -> bool, ends: u8) -> bool {
        for &node in self.stack.iter().rev() {
            if wanted(self.tag(node)) {
                return true;
            }
            if self.bits(node) & ends != 0 {
                break;
            }
        }
        false
    }

    pub(super) fn node_in_scope(&self, node: u32) -> bool {
        let up = self.stack.iter().rev();
        up.copied().find(|&n| n == node || self.bits(n) & is::SCOPE != 0) == Some(node)
    }

    // The active formatting elements

    pub(super) fn add_formatting(&mut self, node: u32) {
        let mut same = 0;
        let mut earliest = 0;
        if let Some(e) = self.el(node) {
            let since = self.formatting.iter().enumerate().rev().take_while(|(_, &n)| n != NIL);
            for (i, o) in since.filter_map(|(i, &n)| self.el(n).map(|o| (i, o))) {
                if o.tag == e.tag && same_attrs(&o.attrs, &e.attrs) {
                    same += 1;
                    earliest = i;
                }
            }
        }
        if same >= 3 {
            self.formatting.remove(earliest);
        }
        self.formatting.push(node);
    }

    /// Where the last formatting element with this tag is, if no marker follows it.
    pub(super) fn find_formatting(&self, tag: Tag) -> Option<usize> {
        let since = self.formatting.iter().enumerate().rev().take_while(|(_, &n)| n != NIL);
        since.filter(|(_, &n)| self.tag(n) == tag).map(|(i, _)| i).next()
    }

    pub(super) fn clear_formatting(&mut self) {
        while self.formatting.pop().is_some_and(|n| n != NIL) {}
    }

    /// Opens again the formatting elements that something closed too early.
    pub(super) fn reopen_formatting(&mut self) -> Result<(), DataError> {
        let closed = self.formatting.iter().rev().take_while(|&&n| self.el(n).is_some_and(|e| !e.open)).count();
        for i in self.formatting.len() - closed..self.formatting.len() {
            let node = self.make_again(self.formatting[i])?;
            self.link(node, self.place(None));
            self.push(node)?;
            self.formatting[i] = node;
        }
        Ok(())
    }

    // The end

    /// The document: what is in it, or in a fragment's root element.
    pub(super) fn finish(mut self) -> Result<Document, DataError> {
        let mut doc = Document::empty();
        let root = doc.alloc(Data::Array(Vec::new()), 0, Pos::start())?;
        let from = if self.context.is_some() { self.nodes[ROOT as usize].first } else { ROOT };
        let mut at = self.nodes[from as usize].first;
        // the elements around the node at `at`, and what each is in the document
        let mut stack = vec![(from, root)];
        while let Some(&(_, parent)) = stack.last() {
            let Some(node) = self.nodes.get_mut(at as usize) else {
                // the last child is done, so its parent is
                let done = stack.pop().map_or(NIL, |(n, _)| n);
                at = self.nodes.get(done as usize).map_or(NIL, |n| n.next);
                if stack.is_empty() {
                    break;
                }
                continue;
            };
            let (first, next, pos) = (node.first, node.next, node.pos);
            let data = match std::mem::replace(&mut node.what, What::Root) {
                What::Root => Data::Null,
                What::Text(t) => Data::Str(t.into()),
                What::Comment(t) => Data::Comment(t.into()),
                What::Instruction(t, d) => Data::Instruction(t.into(), d.into()),
                What::Doctype(t) => Data::Doctype(t.into()),
                What::Element(e) => {
                    let attr = |a: HtmlAttr| Attr { name: a.name.into(), value: a.value.into(), pos: a.pos };
                    Data::Element(Box::new(Elem {
                        space: Some(e.space),
                        name: e.name.into(),
                        attrs: e.attrs.into_iter().map(attr).collect(),
                        children: Vec::new(),
                    }))
                }
            };
            let element = matches!(data, Data::Element(_));
            let max = self.limits.html_depth();
            if element && stack.len() > max {
                return Err(DataError::at(pos, format!("nesting is deeper than the limit of {max}")));
            }
            let id = doc.add_child(parent, None, data, pos, Duplicates::Keep)?;
            if element {
                stack.push((at, id));
                at = first;
            } else {
                at = next;
            }
        }
        Ok(doc)
    }
}
