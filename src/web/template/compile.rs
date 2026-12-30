//! From a template's text to the steps that write a page.

use std::collections::BTreeSet;

use super::expr::{self, Expr, Part};
use super::place::{self, Use};
use crate::data::{
    holds_raw_text, is_void, DataError, Document, HtmlNamespace, Kind, Limits, Node, NodeId, Pos, ReadOptions,
};
use crate::web::encoding::Encoding;

/// A template, ready to be filled in.
#[derive(Clone, Debug)]
pub(super) struct Program {
    /// What errors call it.
    pub name: String,
    /// The template as it was read.
    pub doc: Document,
    pub ops: Vec<Op>,
    /// Whether it is a whole page.
    pub page: bool,
    /// The places that a component has for what is in it.
    pub places: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Attr {
    pub name: String,
    pub value: Filled,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(super) enum Filled {
    Text(String),
    Parts(Vec<Part>, Use),
}

/// A component's use.
#[derive(Clone, Debug)]
pub(super) struct Call {
    pub name: String,
    pub args: Vec<(String, Vec<Part>)>,
    /// What goes into its places, and the steps that write it.
    pub fills: Vec<(String, usize)>,
    /// The step after them.
    pub next: usize,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(super) enum Op {
    /// The template's element, with its attributes filled in.
    Open(NodeId, Vec<Attr>),
    Close,
    Text(String),
    Value(Expr, Pos),
    /// A node of the template with all that is in it.
    Copy(NodeId),
    Comment(NodeId),
    Each {
        list: Expr,
        key: Option<String>,
        item: String,
        done: usize,
        pos: Pos,
    },
    /// The loop's next turn, whose first step this is.
    Next(usize),
    Unless(Expr, usize, Pos),
    Jump(usize),
    Call(Box<Call>),
    /// A place for what is in a component, and the step after what is there without that.
    Place(String, usize),
    Html(Expr, Pos),
    Json(Expr, Pos),
    /// The end of the template, or of what goes into a place.
    Return,
}

fn fail<T>(pos: Pos, message: impl Into<String>) -> Result<T, DataError> {
    Err(DataError::at(pos, message))
}

const DIRECTIVES: [&str; 10] =
    ["bk-each", "bk-if", "bk-else-if", "bk-else", "bk-html", "bk-json", "bk-use", "bk-slot", "bk-place", "bk-raw"];

/// Whether text in the element is code, or is written with no escapes.
pub(super) fn is_code(n: &Node) -> bool {
    let name = n.name().unwrap_or("");
    let raw = n.html_namespace() == Some(HtmlNamespace::Html) && holds_raw_text(name);
    raw || name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style")
}

/// Whether a text is a page of its own.
fn is_page(text: &str) -> bool {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    while let Some(after) = rest.strip_prefix("<!--").and_then(|r| r.split_once("-->")) {
        rest = after.1.trim_start();
    }
    let starts = |w: &str| rest.get(..w.len()).is_some_and(|r| r.eq_ignore_ascii_case(w));
    starts("<!doctype") || starts("<html")
}

pub(super) fn compile(name: &str, text: &str, context: &str) -> Result<Program, DataError> {
    // (deeper than that is a mistake, and browsers stop there too)
    let mut opts = ReadOptions { limits: Limits { max_depth: 512, ..Limits::default() }, ..ReadOptions::default() };
    opts.html.encoding = Some(Encoding::Utf8);
    opts.html.max_errors = 1;
    let page = context == "template" && is_page(text);
    let (doc, report) = match page {
        true => Document::read_html_report(text.as_bytes(), &opts)?,
        false => Document::read_html_fragment_report(text, context, &opts)?,
    };
    if let Some(e) = report.errors.first() {
        return fail(e.pos, format!("a template has to be HTML without mistakes: {}", e.code));
    }
    let root = doc.root();
    let mut c = Compiler {
        text,
        doc: &doc,
        ops: Vec::new(),
        work: Vec::new(),
        open: Vec::new(),
        chains: Vec::new(),
        slotted: BTreeSet::new(),
        places: BTreeSet::new(),
    };
    c.work.push(Work::Return);
    if let Some(root) = doc.node(root) {
        c.kids(root.items().collect())?;
    }
    while let Some(work) = c.work.pop() {
        c.step(work)?;
    }
    let (ops, places) = (c.ops, c.places);
    Ok(Program { name: name.to_string(), doc, ops, page, places })
}

enum Work {
    Node(NodeId),
    /// An element, its `bk-each` and `bk-if` done.
    Inner(NodeId),
    Each(NodeId),
    EndEach,
    Chain,
    /// The start of a chain's branch, with its condition.
    Branch(NodeId),
    EndBranch,
    EndChain,
    Close,
    Return,
    /// The start of what goes into a place of the last call.
    Fill(String),
    EndCall,
    EndPlace,
}

struct Compiler<'t> {
    text: &'t str,
    doc: &'t Document,
    ops: Vec<Op>,
    work: Vec<Work>,
    /// The steps that wait for the number of a later one.
    open: Vec<Option<usize>>,
    /// Of each chain, the jumps to its end.
    chains: Vec<Vec<usize>>,
    /// The elements that may have a `bk-slot`.
    slotted: BTreeSet<NodeId>,
    places: BTreeSet<String>,
}

fn directive<'a>(n: &Node<'a>, name: &str) -> Option<(&'a str, Pos)> {
    Some((n.attr(name)?, n.attr_pos(name).unwrap_or(n.pos())))
}

/// `<template bk-...>`: what is in it goes in its place.
fn is_bare(n: &Node) -> bool {
    n.name() == Some("template") && n.attrs().any(|(name, _)| name.starts_with("bk-"))
}

/// Whether a node is nothing that would be missed: a comment, or blank text.
fn is_filler(n: &Node) -> bool {
    match n.kind() {
        Kind::Comment => true,
        Kind::String => n.as_str().is_some_and(|t| t.trim().is_empty()),
        _ => false,
    }
}

impl<'t> Compiler<'t> {
    fn node(&self, id: NodeId) -> Result<Node<'t>, DataError> {
        self.doc.node(id).ok_or_else(|| DataError::plain("a template's node is gone"))
    }

    /// Plans the steps for nodes side by side, to come before all others.
    fn kids(&mut self, list: Vec<Node<'t>>) -> Result<(), DataError> {
        let mut work = Vec::new();
        let mut i = 0;
        while i < list.len() {
            let n = list[i];
            i += 1;
            if n.kind() != Kind::Element || n.attr("bk-if").is_none() || n.attr("bk-each").is_some() {
                for name in ["bk-else-if", "bk-else"] {
                    if let Some((_, pos)) = directive(&n, name) {
                        return fail(
                            pos,
                            format!("'{name}' has to come right after an element with 'bk-if' and no 'bk-each'"),
                        );
                    }
                }
                work.push(Work::Node(n.id()));
                continue;
            }
            work.extend([Work::Chain, Work::Branch(n.id()), Work::Inner(n.id()), Work::EndBranch]);
            loop {
                let next = (i..list.len()).find(|&j| !is_filler(&list[j]));
                let Some(j) = next else { break };
                let n = list[j];
                let last = n.attr("bk-else").is_some();
                if !last && n.attr("bk-else-if").is_none() {
                    break;
                }
                i = j + 1;
                work.push(Work::Branch(n.id()));
                match n.attr("bk-each") {
                    Some(_) => work.extend([Work::Each(n.id()), Work::Inner(n.id()), Work::EndEach]),
                    None => work.push(Work::Inner(n.id())),
                }
                work.push(Work::EndBranch);
                if last {
                    break;
                }
            }
            work.push(Work::EndChain);
        }
        work.reverse();
        self.work.append(&mut work);
        Ok(())
    }

    fn step(&mut self, work: Work) -> Result<(), DataError> {
        match work {
            Work::Node(id) => {
                let n = self.node(id)?;
                match n.kind() {
                    Kind::Element => {
                        let each = n.attr("bk-each").is_some();
                        let mut plan = vec![Work::Inner(id)];
                        if n.attr("bk-if").is_some() {
                            // (here only with a bk-each around it)
                            plan =
                                vec![Work::Chain, Work::Branch(id), Work::Inner(id), Work::EndBranch, Work::EndChain];
                        }
                        if each {
                            plan.insert(0, Work::Each(id));
                            plan.push(Work::EndEach);
                        }
                        self.work.extend(plan.into_iter().rev());
                    }
                    Kind::String => self.write_text(n)?,
                    Kind::Comment => self.ops.push(Op::Comment(id)),
                    _ => self.ops.push(Op::Copy(id)),
                }
            }
            Work::Inner(id) => {
                let n = self.node(id)?;
                self.inner(n)?;
            }
            Work::Each(id) => {
                let n = self.node(id)?;
                let (text, pos) = directive(&n, "bk-each").unwrap_or(("", n.pos()));
                let (key, item, list) = expr::parse_each(text).map_err(|e| expr::placed(e, pos))?;
                self.wait();
                self.ops.push(Op::Each { list, key, item, done: 0, pos });
            }
            Work::EndEach => {
                let start = self.open.last().copied().flatten().unwrap_or(0);
                self.ops.push(Op::Next(start + 1));
                self.arrive();
            }
            Work::Chain => self.chains.push(Vec::new()),
            Work::Branch(id) => {
                let n = self.node(id)?;
                let found = ["bk-if", "bk-else-if", "bk-else"].map(|name| directive(&n, name));
                if found.iter().flatten().count() != 1 {
                    return fail(n.pos(), "an element has one of 'bk-if', 'bk-else-if' and 'bk-else'");
                }
                let [first, other, rest] = found;
                match (first.or(other), rest) {
                    (Some((text, pos)), _) => {
                        let test = expr::parse(text).map_err(|e| expr::placed(e, pos))?;
                        self.wait();
                        self.ops.push(Op::Unless(test, 0, pos));
                    }
                    (None, Some((text, pos))) if !text.trim().is_empty() => {
                        return fail(pos, "'bk-else' has no condition; 'bk-else-if' has one");
                    }
                    _ => self.open.push(None),
                }
            }
            Work::EndBranch => {
                if let Some(chain) = self.chains.last_mut() {
                    chain.push(self.ops.len());
                }
                self.ops.push(Op::Jump(0));
                self.arrive();
            }
            Work::EndChain => {
                let here = self.ops.len();
                for i in self.chains.pop().unwrap_or_default() {
                    self.aim(i, here);
                }
            }
            Work::Close => self.ops.push(Op::Close),
            Work::Return => self.ops.push(Op::Return),
            Work::Fill(place) => {
                let here = self.ops.len();
                if let Some(Op::Call(call)) = self.open.last().copied().flatten().and_then(|i| self.ops.get_mut(i)) {
                    call.fills.push((place, here));
                }
            }
            Work::EndCall | Work::EndPlace => self.arrive(),
        }
        Ok(())
    }

    /// The next step waits for [`Compiler::arrive`].
    fn wait(&mut self) {
        self.open.push(Some(self.ops.len()));
    }

    /// The last step that waits is told the number of the one that comes now.
    fn arrive(&mut self) {
        if let Some(i) = self.open.pop().flatten() {
            self.aim(i, self.ops.len());
        }
    }

    fn aim(&mut self, op: usize, at: usize) {
        match self.ops.get_mut(op) {
            Some(Op::Each { done: to, .. } | Op::Unless(_, to, _) | Op::Jump(to) | Op::Place(_, to)) => *to = at,
            Some(Op::Call(call)) => call.next = at,
            _ => {}
        }
    }

    fn write_text(&mut self, n: Node<'t>) -> Result<(), DataError> {
        let text = n.as_str().unwrap_or("");
        if !text.contains("{{") {
            self.ops.push(Op::Text(text.to_string()));
            return Ok(());
        }
        let around =
            std::iter::successors(n.parent(), |p| p.parent()).find(|p| p.kind() != Kind::Element || !is_bare(p));
        if let Some(e) = around.filter(|p| p.kind() == Kind::Element && is_code(p)) {
            let name = e.name().unwrap_or("");
            return fail(
                n.pos(),
                format!("there can be no value in a <{name}>: 'bk-json' gives a script data, 'bk-raw' leaves braces as they are"),
            );
        }
        // (where each `{{` is in the text, which is not the same as in the node: that has its `&amp;` read)
        let from = usize::try_from(n.pos().offset).unwrap_or(usize::MAX);
        let mut at = (from, n.pos());
        for p in expr::parts(text).map_err(|e| expr::placed(e, n.pos()))? {
            match p {
                Part::Text(t) => self.ops.push(Op::Text(t)),
                Part::Hole(e) => {
                    let rest = self.text.get(at.0..).unwrap_or("");
                    let mut pos = at.1;
                    if let Some(i) = rest.find("{{") {
                        pos = moved(at.1, &rest[..i]);
                        at = (at.0 + i + 2, moved(pos, "{{"));
                    }
                    self.ops.push(Op::Value(e, pos));
                }
            }
        }
        Ok(())
    }

    fn inner(&mut self, n: Node<'t>) -> Result<(), DataError> {
        for (name, _) in n.attrs() {
            let pos = n.attr_pos(name).unwrap_or(n.pos());
            if name.starts_with("bk-") && !DIRECTIVES.contains(&name) {
                return fail(pos, format!("there is no '{name}'"));
            }
            if name == "bk-slot" && !self.slotted.contains(&n.id()) {
                return fail(pos, "'bk-slot' is for what is right in a component");
            }
            if name.contains("{{") {
                return fail(
                    pos,
                    "a value cannot be an attribute's name; an attribute whose value is false is left out",
                );
            }
        }
        let name = n.name().unwrap_or("");
        if name.contains("{{") {
            return fail(n.pos(), "a value cannot be an element's name");
        }
        let one = ["bk-html", "bk-json", "bk-use", "bk-place", "bk-raw"].iter().filter(|d| n.attr(d).is_some());
        if one.count() > 1 {
            return fail(n.pos(), "an element has one of 'bk-html', 'bk-json', 'bk-use', 'bk-place' and 'bk-raw'");
        }
        let bare = is_bare(&n);
        for name in ["bk-use", "bk-place"] {
            if let Some((_, pos)) = directive(&n, name).filter(|_| !bare) {
                return fail(pos, format!("'{name}' is for a <template>"));
            }
        }
        if let Some((name, pos)) = directive(&n, "bk-use") {
            return self.call(n, name, pos);
        }
        if let Some((name, _)) = directive(&n, "bk-place") {
            self.only(&n, &["bk-place"])?;
            return self.place(n, name);
        }
        if name == "bk-slot" {
            self.only(&n, &["name"])?;
            return self.place(n, n.attr("name").unwrap_or(""));
        }
        if let Some(name) = name.strip_prefix("bk-") {
            return self.call(n, name, n.pos());
        }
        if bare {
            self.only(&n, &["bk-html", "bk-raw"])?;
        } else {
            let attrs = self.attrs(&n)?;
            self.ops.push(Op::Open(n.id(), attrs));
            self.work.push(Work::Close);
        }
        let empty = n.items().all(|c| is_filler(&c));
        if let Some((text, pos)) = directive(&n, "bk-html") {
            if !empty || is_code(&n) || (n.html_namespace() == Some(HtmlNamespace::Html) && is_void(name)) {
                return fail(pos, "'bk-html' is for an element that can have others in it, and has none yet");
            }
            let e = expr::parse(text).map_err(|e| expr::placed(e, pos))?;
            self.ops.push(Op::Html(e, pos));
            return Ok(());
        }
        if let Some((text, pos)) = directive(&n, "bk-json") {
            let kind = n.attr("type").unwrap_or("").trim().to_ascii_lowercase();
            let json = kind.split(';').next().is_some_and(|k| k == "application/json" || k.ends_with("+json"));
            if !empty || name != "script" || !json {
                return fail(pos, "'bk-json' is for an empty <script type=\"application/json\">");
            }
            let e = expr::parse(text).map_err(|e| expr::placed(e, pos))?;
            self.ops.push(Op::Json(e, pos));
            return Ok(());
        }
        if n.attr("bk-raw").is_some() {
            self.ops.extend(n.items().map(|c| Op::Copy(c.id())));
            return Ok(());
        }
        self.kids(n.items().collect())
    }

    /// Refuses the attributes that an element of the template's own has no use for.
    fn only(&self, n: &Node<'t>, names: &[&str]) -> Result<(), DataError> {
        const ALWAYS: [&str; 5] = ["bk-each", "bk-if", "bk-else-if", "bk-else", "bk-slot"];
        match n.attrs().find(|(a, _)| !names.contains(a) && !ALWAYS.contains(a)) {
            None => Ok(()),
            Some((a, _)) => {
                let what = n.name().unwrap_or("");
                fail(
                    n.attr_pos(a).unwrap_or(n.pos()),
                    format!("'{a}' does nothing here: this <{what}> is not in the page"),
                )
            }
        }
    }

    fn attrs(&self, n: &Node<'t>) -> Result<Vec<Attr>, DataError> {
        let space = n.html_namespace().unwrap_or(HtmlNamespace::Html);
        let refresh = n.attr("http-equiv").is_some();
        // (a `rel` that is a value could become a style sheet's)
        let names = n.attr("rel").is_some_and(place::only_names);
        let mut out = Vec::new();
        for (name, value) in n.attrs().filter(|(name, _)| !name.starts_with("bk-")) {
            let pos = n.attr_pos(name).unwrap_or(n.pos());
            let value = match value.contains("{{") && n.attr("bk-raw").is_none() {
                false => Filled::Text(value.to_string()),
                true => {
                    let parts = expr::parts(value).map_err(|e| expr::placed(e, pos))?;
                    let how = place::use_of(space, n.name().unwrap_or(""), name, &parts, refresh, names);
                    Filled::Parts(parts, how.map_err(|e| expr::placed(e, pos))?)
                }
            };
            out.push(Attr { name: name.to_string(), value, pos });
        }
        Ok(out)
    }

    fn place(&mut self, n: Node<'t>, name: &str) -> Result<(), DataError> {
        self.places.insert(name.to_string());
        self.wait();
        self.ops.push(Op::Place(name.to_string(), 0));
        self.work.push(Work::EndPlace);
        self.kids(n.items().collect())
    }

    fn call(&mut self, n: Node<'t>, name: &str, pos: Pos) -> Result<(), DataError> {
        if name.is_empty() {
            return fail(pos, "a component needs a name");
        }
        if let Some(d) = ["bk-html", "bk-json", "bk-raw", "bk-place"].iter().find(|d| n.attr(d).is_some()) {
            return fail(pos, format!("a component cannot have '{d}'"));
        }
        let mut args = Vec::new();
        for (name, value) in n.attrs().filter(|(name, _)| !name.starts_with("bk-")) {
            let pos = n.attr_pos(name).unwrap_or(n.pos());
            args.push((name.to_string(), expr::parts(value).map_err(|e| expr::placed(e, pos))?));
        }
        // (what goes where, each with what is between it and the next of the same)
        let mut fills: Vec<(String, Vec<Node<'t>>)> = Vec::new();
        let mut at = String::new();
        for c in n.items() {
            if c.kind() == Kind::Element {
                let slot = c.attr("bk-slot");
                if slot.is_some() {
                    self.slotted.insert(c.id());
                }
                // (an else goes where its if went)
                if slot.is_some() || (c.attr("bk-else").is_none() && c.attr("bk-else-if").is_none()) {
                    at = slot.unwrap_or("").to_string();
                }
            } else if !is_filler(&c) {
                at.clear();
            }
            match fills.iter_mut().find(|f| f.0 == at) {
                Some(f) => f.1.push(c),
                None => fills.push((at.clone(), vec![c])),
            }
        }
        fills.retain(|f| f.1.iter().any(|c| !is_filler(c)));
        self.wait();
        let call = Call { name: name.to_string(), args, fills: Vec::new(), next: 0, pos };
        self.ops.push(Op::Call(Box::new(call)));
        self.work.push(Work::EndCall);
        for (place, list) in fills.into_iter().rev() {
            self.work.push(Work::Return);
            self.kids(list)?;
            self.work.push(Work::Fill(place));
        }
        Ok(())
    }
}

/// A place after some of the text there.
fn moved(pos: Pos, over: &str) -> Pos {
    let lines = over.matches('\n').count() as u32;
    let last = over.rsplit('\n').next().unwrap_or("").chars().count() as u32;
    let column = if lines > 0 { last + 1 } else { pos.column + last };
    Pos { line: pos.line + lines, column, offset: pos.offset + over.len() as u64 }
}
