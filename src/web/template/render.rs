//! Filling a template in.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use super::compile::{is_code, Attr, Call, Filled, Op, Program};
use super::expr::{placed, Expr, Part, Scope, Val};
use super::place::{style_value, Address, Source, Use};
use super::TemplateOptions;
use crate::data::{DataError, Document, HtmlNamespace, Kind, Node, NodeId, Pos, ReadOptions, Value, WriteOptions};
use crate::web::address::{addresses, check_address};
use crate::web::html::context;

/// How deep components, and what is put in them, may be in each other.
const DEEPEST: usize = 1000;

struct Name<'a> {
    name: &'a str,
    value: Val<'a>,
    /// The one to look at after this.
    outer: Option<usize>,
}

/// Where a template is being filled in.
#[derive(Clone, Copy)]
struct Frame<'a> {
    program: &'a Program,
    at: usize,
    /// The innermost name.
    names: Option<usize>,
    /// Whether the data's own names count.
    data: bool,
    /// The use of a component whose places this fills: a place in `calls`.
    call: Option<usize>,
}

/// A use of a component, for what goes into its places.
#[derive(Clone, Copy)]
struct Used<'a> {
    call: &'a Call,
    from: Frame<'a>,
}

struct Loop<'a> {
    list: Node<'a>,
    turn: usize,
    len: usize,
    op: &'a Op,
    /// How many names there are outside it, and the innermost of them.
    before: (usize, Option<usize>),
}

struct Machine<'a> {
    data: Node<'a>,
    names: Vec<Name<'a>>,
    frame: Frame<'a>,
    calls: Vec<Used<'a>>,
    /// Where to go on after a component or what is put in one, and how many names and calls there were.
    back: Vec<(Frame<'a>, usize, usize)>,
    loops: Vec<Loop<'a>>,
}

impl<'a> Scope<'a> for Machine<'a> {
    fn look_up(&self, name: &str) -> Option<Val<'a>> {
        let mut at = self.frame.names;
        while let Some(n) = at.and_then(|i| self.names.get(i)) {
            if n.name == name {
                return Some(n.value.clone());
            }
            at = n.outer;
        }
        if name == "loop" || !self.frame.data {
            return None;
        }
        self.data.get(name).map(Val::of)
    }
}

/// The page as far as it is made.
struct Out<'a> {
    doc: Document,
    /// The elements that are open, the root first.
    open: Vec<NodeId>,
    /// Text that is not in the page yet, as more may come.
    text: String,
    opts: &'a TemplateOptions,
}

impl Out<'_> {
    fn top(&self) -> NodeId {
        self.open.last().copied().unwrap_or(self.doc.root())
    }

    fn count(&self) -> Result<(), DataError> {
        match self.doc.node_count() > self.opts.limits.max_nodes {
            true => Err(DataError::plain(format!("the page has more than {} nodes", self.opts.limits.max_nodes))),
            false => Ok(()),
        }
    }

    fn flush(&mut self) -> Result<(), DataError> {
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.doc.push(self.top(), Value::String(text))?;
        }
        self.count()
    }

    fn copy(&mut self, from: Node) -> Result<(), DataError> {
        if let Some(t) = from.as_str() {
            self.text.push_str(t);
            return Ok(());
        }
        self.flush()?;
        self.doc.push_copy(self.top(), from.document(), from.id())?;
        self.count()
    }

    /// Refuses a value where it would be code.
    fn check_text(&self) -> Result<(), DataError> {
        match self.doc.node(self.top()).filter(|n| n.kind() == Kind::Element && is_code(n)) {
            None => Ok(()),
            Some(n) => Err(DataError::plain(format!("there can be no value in a <{}>", n.name().unwrap_or("")))),
        }
    }
}

pub(super) fn render(
    program: &Program,
    set: &BTreeMap<String, Arc<Program>>,
    data: &Document,
    opts: &TemplateOptions,
) -> Result<Document, DataError> {
    let root = data.node(data.root()).ok_or_else(|| DataError::plain("the data has no root"))?;
    if !matches!(root.kind(), Kind::Object | Kind::Null) {
        return Err(DataError::plain(format!("a template is filled in from an object, not {}", root.kind().name())));
    }
    let mut m = Machine {
        data: root,
        names: Vec::new(),
        frame: Frame { program, at: 0, names: None, data: true, call: None },
        calls: Vec::new(),
        back: Vec::new(),
        loops: Vec::new(),
    };
    let mut doc = Document::new();
    let top = doc.root();
    doc.set(top, Value::Array(Vec::new()))?;
    let mut out = Out { doc, open: vec![top], text: String::new(), opts };
    loop {
        match m.step(set, &mut out) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) => return Err(named(e, &m.frame.program.name)),
        }
    }
    out.flush()?;
    finish_page(&mut out.doc)?;
    Ok(out.doc)
}

/// An error that says which template it is about.
pub(super) fn named(e: DataError, name: &str) -> DataError {
    if name.is_empty() {
        return e;
    }
    DataError { message: format!("template '{name}': {}", e.message), ..e }
}

/// A whole page, as a component around what is in it, has only blanks beside it.
fn finish_page(doc: &mut Document) -> Result<(), DataError> {
    let Some(root) = doc.node(doc.root()) else { return Ok(()) };
    let whole = |n: &Node| n.kind() == Kind::Doctype || n.name() == Some("html");
    if !root.items().any(|n| whole(&n)) {
        return Ok(());
    }
    let mut blanks = Vec::new();
    let mut pages = 0;
    for n in root.items() {
        match n.kind() {
            Kind::String if n.as_str().is_some_and(|t| t.trim().is_empty()) => blanks.push(n.id()),
            Kind::Comment | Kind::Doctype => {}
            Kind::Element if whole(&n) && pages == 0 => pages = 1,
            _ => return Err(DataError::plain("there is something beside a whole page")),
        }
    }
    for id in blanks {
        doc.remove(id)?;
    }
    Ok(())
}

impl<'a> Machine<'a> {
    fn bind(&mut self, name: &'a str, value: Val<'a>) {
        self.names.push(Name { name, value, outer: self.frame.names });
        self.frame.names = Some(self.names.len() - 1);
    }

    fn eval(&self, e: &'a Expr, asked: bool, pos: Pos) -> Result<Val<'a>, DataError> {
        e.eval(self, asked).map_err(|e| placed(e, pos))
    }

    /// Does the next thing. `false` at the end.
    fn step(&mut self, set: &'a BTreeMap<String, Arc<Program>>, out: &mut Out) -> Result<bool, DataError> {
        let program = self.frame.program;
        let Some(op) = program.ops.get(self.frame.at) else { return Ok(false) };
        self.frame.at += 1;
        match op {
            Op::Text(t) => out.text.push_str(t),
            Op::Value(e, pos) => {
                let value = self.eval(e, false, *pos)?;
                out.check_length()?;
                out.check_text().and_then(|()| value.write(&mut out.text)).map_err(|e| placed(e, *pos))?;
            }
            Op::Open(id, attrs) => {
                let node = program.doc.node(*id).ok_or_else(|| DataError::plain("a template's node is gone"))?;
                let mut list = Vec::with_capacity(attrs.len());
                for a in attrs {
                    if let Some(value) = self.attr(a, out.opts).map_err(|e| placed(e, a.pos))? {
                        list.push((a.name.clone(), value));
                    }
                }
                out.flush()?;
                let element = Value::HtmlElement {
                    namespace: node.html_namespace().unwrap_or(HtmlNamespace::Html),
                    name: node.name().unwrap_or("").to_string(),
                    attrs: list,
                    children: Vec::new(),
                };
                let new = out.doc.push(out.top(), element).map_err(|e| placed(e, node.pos()))?;
                out.open.push(new);
            }
            Op::Close => {
                out.flush()?;
                out.open.pop();
            }
            Op::Copy(id) => {
                if let Some(n) = program.doc.node(*id) {
                    if n.kind() == Kind::Doctype && out.open.len() > 1 {
                        return Err(DataError::at(n.pos(), "a whole page cannot be in an element"));
                    }
                    out.copy(n)?;
                }
            }
            Op::Comment(id) => {
                if let Some(n) = program.doc.node(*id).filter(|_| out.opts.comments) {
                    out.copy(n)?;
                }
            }
            Op::Each { list, done, pos, .. } => self.each(op, list, *done, *pos)?,
            Op::Next(first) => self.next(*first),
            Op::Unless(e, to, pos) => {
                if !self.eval(e, true, *pos)?.truth() {
                    self.frame.at = *to;
                }
            }
            Op::Jump(to) => self.frame.at = *to,
            Op::Call(call) => self.call(call, set, out).map_err(|e| placed(e, call.pos))?,
            Op::Place(name, after) => {
                let used = self.frame.call.and_then(|i| self.calls.get(i)).copied();
                let fill = used.and_then(|u| Some((u, u.call.fills.iter().find(|f| f.0 == *name)?.1)));
                if let Some((u, at)) = fill {
                    self.frame.at = *after;
                    self.enter(Frame { at, ..u.from })?;
                }
            }
            Op::Html(e, pos) => {
                let value = self.eval(e, false, *pos)?;
                html(&value, out).map_err(|e| placed(e, *pos))?;
            }
            Op::Json(e, pos) => {
                let value = self.eval(e, false, *pos)?;
                json(&value, &mut out.text).map_err(|e| placed(e, *pos))?;
            }
            Op::Return => {
                let Some((frame, names, calls)) = self.back.pop() else { return Ok(false) };
                self.frame = frame;
                self.names.truncate(names);
                self.calls.truncate(calls);
            }
        }
        Ok(true)
    }

    /// Goes on in another frame, until its [`Op::Return`].
    fn enter(&mut self, frame: Frame<'a>) -> Result<(), DataError> {
        if self.back.len() >= DEEPEST {
            return Err(DataError::plain(format!("components nest more than {DEEPEST} deep: does one use itself?")));
        }
        self.back.push((self.frame, self.names.len(), self.calls.len()));
        self.frame = frame;
        Ok(())
    }

    fn call(&mut self, call: &'a Call, set: &'a BTreeMap<String, Arc<Program>>, out: &Out) -> Result<(), DataError> {
        let program = find(set, &call.name)?;
        check_fills(program, call)?;
        if program.page && out.open.len() > 1 {
            return Err(DataError::plain(format!(
                "the component '{}' is a whole page, and cannot be in an element",
                call.name
            )));
        }
        let mut args = Vec::with_capacity(call.args.len());
        for (name, parts) in &call.args {
            let value = match parts.as_slice() {
                [] => Val::Str(""),
                [Part::Text(t)] => Val::Str(t),
                [Part::Hole(e)] => e.eval(self, false)?,
                parts => Val::Made(Rc::from(self.join(parts)?)),
            };
            args.push((name.as_str(), value));
        }
        self.frame.at = call.next;
        let from = self.frame;
        self.enter(Frame { program, at: 0, names: None, data: false, call: Some(self.calls.len()) })?;
        self.calls.push(Used { call, from });
        for (name, value) in args {
            self.bind(name, value);
        }
        Ok(())
    }

    fn join(&self, parts: &'a [Part]) -> Result<String, DataError> {
        let mut text = String::new();
        for p in parts {
            match p {
                Part::Text(t) => text.push_str(t),
                Part::Hole(e) => e.eval(self, false)?.write(&mut text)?,
            }
        }
        Ok(text)
    }

    fn each(&mut self, op: &'a Op, list: &'a Expr, done: usize, pos: Pos) -> Result<(), DataError> {
        let list = match self.eval(list, false, pos)? {
            Val::Null => None,
            Val::Node(n) if matches!(n.kind(), Kind::Array | Kind::Object) => Some(n).filter(|n| !n.is_empty()),
            other => {
                let mut text = String::new();
                let what = if other.write(&mut text).is_ok() { "a text or number" } else { "that" };
                return Err(DataError::at(pos, format!("'bk-each' needs a list or an object, and {what} is neither")));
            }
        };
        let Some(list) = list else {
            self.frame.at = done;
            return Ok(());
        };
        let before = (self.names.len(), self.frame.names);
        self.loops.push(Loop { list, turn: 0, len: list.len(), op, before });
        self.turn();
        Ok(())
    }

    /// Gives the innermost loop's names their values.
    fn turn(&mut self) {
        let Some(l) = self.loops.last() else { return };
        let (list, turn, len, op) = (l.list, l.turn, l.len, l.op);
        let Op::Each { key, item, .. } = op else { return };
        self.bind("loop", Val::Loop(turn, len));
        if let Some(key) = key {
            let name = list.key_at(turn).map_or(Val::Int(turn as i64), Val::Str);
            self.bind(key, name);
        }
        self.bind(item, list.at(turn).map_or(Val::Null, Val::of));
    }

    fn next(&mut self, first: usize) {
        let Some(l) = self.loops.last_mut() else { return };
        l.turn += 1;
        let (names, innermost) = l.before;
        let more = l.turn < l.len;
        self.names.truncate(names);
        self.frame.names = innermost;
        if more {
            self.frame.at = first;
            self.turn();
        } else {
            self.loops.pop();
        }
    }

    /// An attribute's value, or none if it is left out.
    fn attr(&self, a: &'a Attr, opts: &TemplateOptions) -> Result<Option<String>, DataError> {
        let (parts, how) = match &a.value {
            Filled::Text(t) => return Ok(Some(t.clone())),
            Filled::Parts(parts, how) => (parts, how),
        };
        if let [Part::Hole(e)] = parts.as_slice() {
            // (one value is the attribute: it is there or not)
            match (e.eval(self, false)?, how) {
                (Val::Null, _) => return Ok(None),
                (Val::Bool(b), Use::Text | Use::Url(_) | Use::Sources(_)) => return Ok(b.then(String::new)),
                _ => {}
            }
        }
        let text = |e: &'a Expr| {
            let mut text = String::new();
            e.eval(self, false)?.write(&mut text)?;
            Ok::<_, DataError>(text)
        };
        let address = |parts: &'a [Part], code: bool| {
            let mut address = Address::default();
            for p in parts {
                match p {
                    Part::Text(t) => address.text(t),
                    Part::Hole(e) => address.value(&text(e)?)?,
                }
            }
            address.done(code, &opts.schemes)
        };
        let mut out = String::new();
        match how {
            Use::Text | Use::Word => out = self.join(parts)?,
            Use::Style => {
                for p in parts {
                    match p {
                        Part::Text(t) => out.push_str(t),
                        Part::Hole(e) => {
                            let value = text(e)?;
                            style_value(&value)?;
                            out.push_str(&value);
                        }
                    }
                }
            }
            Use::Url(code) => out = address(parts, *code)?,
            Use::Sources(list) => {
                for s in list {
                    match s {
                        Source::Text(t) => out.push_str(t),
                        Source::Url(parts) => {
                            let url = address(parts, false)?;
                            if url.contains(|c: char| c.is_ascii_whitespace())
                                || url.starts_with(',')
                                || url.ends_with(',')
                            {
                                return Err(DataError::plain(format!("{url:?} is not one address")));
                            }
                            out.push_str(&url);
                        }
                        Source::Size(e) => {
                            let size = text(e)?;
                            if !size.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
                                return Err(DataError::plain(format!("{size:?} is not a size")));
                            }
                            out.push_str(&size);
                        }
                        Source::Whole(e) => {
                            let set = text(e)?;
                            addresses(&set).into_iter().try_for_each(|a| check_address(a, false, &opts.schemes))?;
                            out.push_str(&set);
                        }
                    }
                }
            }
        }
        Ok(Some(out))
    }
}

impl Out<'_> {
    /// Text that waits is not let grow without end.
    fn check_length(&mut self) -> Result<(), DataError> {
        match self.text.len() > self.opts.limits.max_string {
            true => {
                Err(DataError::plain(format!("the page has a text of more than {} bytes", self.opts.limits.max_string)))
            }
            false => Ok(()),
        }
    }
}

pub(super) fn find<'a>(set: &'a BTreeMap<String, Arc<Program>>, name: &str) -> Result<&'a Program, DataError> {
    set.get(name).map(|p| &**p).ok_or_else(|| DataError::plain(format!("there is no template '{name}'")))
}

/// Whether a component has the places that something is put in.
pub(super) fn check_fills(program: &Program, call: &Call) -> Result<(), DataError> {
    match call.fills.iter().find(|f| !program.places.contains(&f.0)) {
        None => Ok(()),
        Some((place, _)) if place.is_empty() => {
            Err(DataError::plain(format!("the component '{}' has no <bk-slot> for what is in it", call.name)))
        }
        Some((place, _)) => Err(DataError::plain(format!("the component '{}' has no slot '{place}'", call.name))),
    }
}

/// Puts HTML that is trusted into the page.
fn html(value: &Val, out: &mut Out) -> Result<(), DataError> {
    let nodes = match value {
        Val::Null => return Ok(()),
        Val::Node(n) if n.kind() == Kind::Array => n.items().collect(),
        Val::Node(n) => vec![*n],
        _ => {
            let Some(text) = value.as_str() else {
                return Err(DataError::plain("'bk-html' needs HTML: a string, or elements"));
            };
            let around = out.doc.node(out.top()).filter(|n| n.kind() == Kind::Element);
            let around = around.and_then(|n| Some(context(n.html_namespace()?, n.name()?)));
            let around = around.unwrap_or_else(|| "template".to_string());
            let opts = ReadOptions { limits: out.opts.limits, ..ReadOptions::default() };
            let read = Document::read_html_fragment(text, &around, &opts)?;
            let nodes: Vec<Node> = read.node(read.root()).map(|r| r.items().collect()).unwrap_or_default();
            return nodes.into_iter().try_for_each(|n| out.copy(n));
        }
    };
    for n in nodes {
        let ok = match n.kind() {
            Kind::Element => n.html_namespace().is_some(),
            Kind::Comment | Kind::String => true,
            _ => false,
        };
        if !ok {
            return Err(DataError::plain("'bk-html' needs HTML: a string, or elements of an HTML document"));
        }
        out.copy(n)?;
    }
    Ok(())
}

/// Puts a value into a `<script>` as JSON, so that nothing in it can end the script.
fn json(value: &Val, out: &mut String) -> Result<(), DataError> {
    let opts = WriteOptions::compact();
    let text = match value {
        Val::Node(n) => n.document().to_json(n.id(), &opts)?,
        _ => {
            let v = match value {
                Val::Null | Val::Loop(..) | Val::Node(_) => Value::Null,
                Val::Bool(b) => Value::Bool(*b),
                Val::Int(i) => Value::Int(*i),
                Val::Float(f) => Value::Float(*f),
                Val::Str(s) => Value::String(s.to_string()),
                Val::Made(s) => Value::String(s.to_string()),
            };
            let doc = Document::from_value(&v)?;
            doc.to_json(doc.root(), &opts)?
        }
    };
    // (only strings can have these)
    for c in text.chars() {
        match c {
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    Ok(())
}
