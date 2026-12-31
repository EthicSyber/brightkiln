//! Finding what selectors match, in time that grows with the document and the selector but not with their squares.
//!
//! `a b > c` is matched from the left while the document is gone through once, in its order. For each element there is a bit
//! for each compound: whether the selector up to there matches it. The bits of the element's parent, of all it is in, and of
//! its siblings before it are what the next combinator asks. `:has()` is the same from the other end, in the opposite order.
//!
//! What a list inside a pseudo-class matches is found once for the whole document, when it is first needed and has
//! combinators. Only selectors in selectors make this recurse, whose number is limited.

use super::html::{any_case, XHTML};
use super::*;
use crate::data::{HtmlNamespace, HtmlQuirks, Kind, NodeId};
use std::collections::HashMap;
use std::rc::Rc;

/// After so many questions about single elements the answer is found for all.
const FEW: usize = 8;

/// An element, and its name without a prefix.
#[derive(Clone, Copy)]
pub(super) struct El<'a> {
    pub(super) node: Node<'a>,
    pub(super) local: &'a str,
    prefix: Option<&'a str>,
    space: Option<HtmlNamespace>,
}

impl<'a> El<'a> {
    pub(super) fn of(node: Node<'a>) -> Option<El<'a>> {
        if node.kind() != Kind::Element {
            return None;
        }
        let name = node.name()?;
        let space = node.html_namespace();
        let (prefix, local) = match name.split_once(':') {
            Some((p, l)) if space.is_none() => (Some(p), l),
            _ => (None, name),
        };
        Some(El { node, local, prefix, space })
    }
}

type Bits = [u64];

fn has(bits: &Bits, i: usize) -> bool {
    bits.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 == 1)
}

fn set(bits: &mut Bits, i: usize) {
    if let Some(w) = bits.get_mut(i / 64) {
        *w |= 1 << (i % 64);
    }
}

/// A list's compounds in a row, and which of them are related how.
struct Program<'s> {
    compounds: Vec<&'s Compound>,
    /// How many words the bits take.
    words: usize,
    start: Vec<u64>,
    end: Vec<u64>,
    /// The compounds that are related so to the one before.
    how: [Vec<u64>; 4],
    siblings: bool,
}

impl<'s> Program<'s> {
    fn new(list: &'s List) -> Program<'s> {
        let count: usize = list.args.iter().flatten().map(|c| c.parts.len()).sum();
        let words = count.div_ceil(64).max(1);
        let zero = || vec![0; words];
        let mut p = Program {
            compounds: Vec::with_capacity(count),
            words,
            start: zero(),
            end: zero(),
            how: [zero(), zero(), zero(), zero()],
            siblings: false,
        };
        for c in list.args.iter().flatten() {
            set(&mut p.start, p.compounds.len());
            for (i, (how, compound)) in c.parts.iter().enumerate() {
                set(&mut p.how[*how as usize], p.compounds.len());
                p.siblings |= i > 0 && matches!(how, Combinator::Next | Combinator::Later);
                p.compounds.push(compound);
            }
            set(&mut p.end, p.compounds.len() - 1);
        }
        p
    }

    fn hits(&self, bits: &Bits) -> bool {
        bits.iter().zip(&self.end).any(|(b, e)| b & e != 0)
    }

    /// Four rows of bits, one for each [`Combinator`]: what matches at the other end of each.
    fn level(&self) -> Vec<u64> {
        vec![0; 4 * self.words]
    }
}

/// Room for what is known of the elements that others are in, to use again for the next selector.
#[derive(Default)]
pub(crate) struct Rows {
    /// For each element, where in `bits` the rows for its children are, or 0.
    at: Vec<u32>,
    /// The elements that have one.
    used: Vec<usize>,
    /// First the rows for the topmost element.
    bits: Vec<u64>,
}

impl Rows {
    /// The rows for what is in an element, or at the top.
    fn of(&self, parent: Option<usize>, size: usize) -> &[u64] {
        let from = parent.map_or(0, |i| self.at[i] as usize * size);
        &self.bits[from..from + size]
    }
}

/// Elements of a document, by number.
pub(crate) type Found = Rc<Vec<u64>>;

/// Places from the start and from the end, both from 1, or 0 for what is not counted.
type Place = (u32, u32);

/// What an XML element declares prefixes to be, and the scope around it.
struct Scope<'a> {
    declared: HashMap<&'a str, &'a str>,
    outer: Option<usize>,
}

/// What is known of elements that take something from the nearest one around them that has it.
pub(super) type Known<T> = HashMap<NodeId, Option<T>>;

/// Everything known while a document is searched.
pub(super) struct Search<'s, 'a> {
    selector: &'s Selector,
    pub(super) doc: &'a Document,
    /// What `:scope` is; the root element if `None`.
    pub(super) scope: Option<NodeId>,
    root: Option<NodeId>,
    quirks: Option<bool>,
    /// What `&` is, where that is not `:scope`.
    nesting: Option<Found>,
    sets: Vec<Option<Found>>,
    /// By what is counted (0: all, 1: those of the same type, from 2: a list) and element.
    places: HashMap<(usize, NodeId), Place>,
    /// The scope of each element of an XML document that was asked.
    scopes: Vec<Scope<'a>>,
    scope_of: HashMap<NodeId, Option<usize>>,
    /// The option a `<select>` shows, and a `<fieldset>`'s first legend.
    pub(super) chosen: HashMap<NodeId, Option<NodeId>>,
    pub(super) dirs: HashMap<NodeId, Option<bool>>,
    pub(super) language: Option<&'a str>,
    /// What an element has from itself or from what it is in, for each that was on the way.
    pub(super) langs: Known<&'a str>,
    pub(super) ways: Known<bool>,
    pub(super) edited: Known<bool>,
    pub(super) barred: Known<bool>,
    pub(super) selects: Known<El<'a>>,
}

/// A [`Selector`] on one document, which keeps what it finds out: for asking about many of its elements.
///
/// ```
/// use brightkiln::data::Document;
/// use brightkiln::web::css::{Matcher, Selector};
///
/// let page = Document::parse_html("<p><b>1</b><b>2</b><p><b>3</b>").unwrap();
/// let last = Selector::parse("p:last-child > b").unwrap();
/// let mut matcher = Matcher::new(&last, &page);
/// let all = page.query_all("b").unwrap();
/// assert_eq!(all.iter().filter(|b| matcher.matches(**b)).count(), 1);
/// ```
pub struct Matcher<'s, 'a> {
    search: Search<'s, 'a>,
    asked: usize,
}

impl std::fmt::Debug for Matcher<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Matcher").field("selector", self.search.selector).finish_non_exhaustive()
    }
}

impl<'s, 'a> Matcher<'s, 'a> {
    /// The selector on `document`. All nodes that are asked about must be its.
    pub fn new(selector: &'s Selector, document: &'a Document) -> Matcher<'s, 'a> {
        let top = document.node(document.root());
        let root = top.and_then(|n| match n.kind() {
            Kind::Element => Some(n.id()),
            _ => {
                let mut elements = n.items().filter(|c| c.kind() == Kind::Element);
                elements.next().filter(|_| elements.next().is_none()).map(|n| n.id())
            }
        });
        let search = Search {
            selector,
            doc: document,
            scope: None,
            root,
            quirks: None,
            nesting: None,
            sets: vec![None; selector.sets],
            places: HashMap::new(),
            scopes: Vec::new(),
            scope_of: HashMap::new(),
            chosen: HashMap::new(),
            dirs: HashMap::new(),
            language: None,
            langs: Known::new(),
            ways: Known::new(),
            edited: Known::new(),
            barred: Known::new(),
            selects: Known::new(),
        };
        Matcher { search, asked: 0 }
    }

    fn start(&mut self, node: Node) {
        let scope = (node.kind() == Kind::Element).then(|| node.id());
        if self.search.scope != scope && self.search.selector.scoped {
            // What was found was for another `:scope`.
            self.search.sets.fill(None);
            self.search.places.clear();
        }
        self.search.scope = scope;
    }

    /// See [`Selector::query`].
    pub fn query(&mut self, node: Node<'a>) -> Option<Node<'a>> {
        let mut found = None;
        self.find(node, &mut |n| {
            found = Some(n);
            false
        });
        found
    }

    /// See [`Selector::query_all`].
    pub fn query_all(&mut self, node: Node<'a>) -> Vec<Node<'a>> {
        let mut found = Vec::new();
        self.find(node, &mut |n| {
            found.push(n);
            true
        });
        found
    }

    /// Gives `found` all matches under a node, until it says `false`.
    pub(super) fn find(&mut self, node: Node<'a>, found: &mut dyn FnMut(Node<'a>) -> bool) {
        self.start(node);
        let program = Program::new(&self.search.selector.list);
        let level = match El::of(node) {
            Some(e) if !self.search.is_template(e) => {
                let mut level = program.level();
                self.search.down_to(&program, node, &mut |_, bits, before| child_level(before, bits, &mut level));
                level
            }
            Some(_) => program.level(),
            None if matches!(node.kind(), Kind::Array | Kind::Object) => program.level(),
            None => return,
        };
        self.search.walk(&program, node, level, false, &mut |n, _| found(n));
    }

    /// Every element of the document that matches, where `&` is what `nesting` has. Gives `each` the elements, and the numbers of
    /// the selectors of the list that match each. If only `some` can match, they are given by their numbers, with all elements in order
    /// and the number of the one that each is in.
    #[allow(clippy::type_complexity)]
    pub(crate) fn whole(
        &mut self,
        nesting: Option<Found>,
        some: Option<(&[u32], &[(Node<'a>, Option<usize>)], &mut Rows)>,
        each: &mut dyn FnMut(Node<'a>, usize),
    ) -> Found {
        self.search.nesting = nesting;
        let mut all = self.search.all();
        let doc = self.search.doc;
        let list = &self.search.selector.list;
        let p = Program::new(list);
        // Which selector each compound ends.
        let mut ends = vec![0; p.compounds.len()];
        let mut at = 0;
        for (n, c) in list.args.iter().flatten().enumerate() {
            at += c.parts.len();
            ends[at - 1] = n;
        }
        let Some(top) = doc.node(doc.root()) else { return Rc::new(all) };
        let mut hit = |n: Node<'a>, bits: &Bits| {
            set(&mut all, n.id().get() as usize);
            for (i, (b, e)) in bits.iter().zip(&p.end).enumerate() {
                let mut left = b & e;
                while left != 0 {
                    each(n, ends[i * 64 + left.trailing_zeros() as usize]);
                    left &= left - 1;
                }
            }
            true
        };
        if let Some((some, elements, rows)) = some.filter(|_| !p.siblings) {
            self.search.among(&p, some, elements, rows, &mut hit);
            return Rc::new(all);
        }
        let mut level = p.level();
        if let Some(e) = El::of(top) {
            let mut bits = vec![0; p.words];
            if self.search.step(&p, &mut level, e, &mut bits) {
                hit(top, &bits);
            }
            let before = std::mem::replace(&mut level, p.level());
            child_level(&before, &bits, &mut level);
            if self.search.is_template(e) {
                return Rc::new(all);
            }
        }
        self.search.walk(&p, top, level, false, &mut hit);
        Rc::new(all)
    }

    /// See [`Selector::matches`].
    pub fn matches(&mut self, node: Node<'a>) -> bool {
        self.start(node);
        let Some(e) = El::of(node) else { return false };
        let list = &self.search.selector.list;
        self.asked += 1;
        if is_simple(list) || self.asked > FEW {
            return self.search.list(list, e);
        }
        let program = Program::new(list);
        let mut found = false;
        self.search.down_to(&program, node, &mut |_, bits, _| found = program.hits(bits));
        found
    }

    /// See [`Selector::closest`].
    pub fn closest(&mut self, node: Node<'a>) -> Option<Node<'a>> {
        self.start(node);
        let list = &self.search.selector.list;
        self.asked += 1;
        if is_simple(list) || self.asked > FEW {
            let mut at = Some(node);
            while let Some(n) = at {
                match El::of(n) {
                    // (what a template holds is not in it)
                    Some(e) if n.id() != node.id() && self.search.is_template(e) => return None,
                    Some(e) if self.search.list(list, e) => return at,
                    _ => at = n.parent(),
                }
            }
            return None;
        }
        let program = Program::new(list);
        let mut found = None;
        self.search.down_to(&program, node, &mut |n, bits, _| {
            if program.hits(bits) {
                found = Some(n);
            }
        });
        found
    }
}

/// Whether each selector of a list is about one element alone.
fn is_simple(list: &List) -> bool {
    list.args.iter().flatten().all(|c| c.parts.len() == 1)
}

/// The rows for an element's children, from those it was matched with and its own bits.
fn child_level(before: &Bits, bits: &Bits, level: &mut Bits) {
    let w = bits.len();
    level.fill(0);
    let above = Combinator::Descendant as usize * w;
    let parent = Combinator::Child as usize * w;
    for (i, b) in bits.iter().enumerate() {
        level[above + i] = before[above + i] | b;
        level[parent + i] = *b;
    }
}

impl<'s, 'a> Search<'s, 'a> {
    pub(super) fn is_root(&self, n: Node) -> bool {
        self.root == Some(n.id())
    }

    /// Whether what is in the element is no part of the page.
    fn is_template(&self, e: El) -> bool {
        e.space == Some(HtmlNamespace::Html) && e.local == "template"
    }

    /// Matches an element with what is known of those around it, and leaves its bits in `bits`. The rows of `level` that are
    /// about siblings are then the next one's.
    fn step(&mut self, p: &Program<'s>, level: &mut Bits, e: El<'a>, bits: &mut Bits) -> bool {
        let w = p.words;
        let mut carry = [0; 4];
        for i in 0..w {
            let mut maybe = p.start[i];
            for (how, carry) in carry.iter_mut().enumerate() {
                let row = level[how * w + i];
                maybe |= (row << 1 | *carry) & p.how[how][i] & !p.start[i];
                *carry = row >> 63;
            }
            bits[i] = 0;
            while maybe != 0 {
                let b = maybe.trailing_zeros() as usize;
                maybe &= maybe - 1;
                if self.compound(p.compounds[i * 64 + b], e) {
                    bits[i] |= 1 << b;
                }
            }
        }
        for (i, b) in bits.iter().enumerate() {
            level[Combinator::Next as usize * w + i] = *b;
            level[Combinator::Later as usize * w + i] |= *b;
        }
        p.hits(bits)
    }

    /// Matches everything under `top`, whose children `level` is for, and gives `found` each match until it says `false`. What
    /// is in templates is passed over, or is matched as pages of its own (`templates`).
    fn walk(
        &mut self,
        p: &Program<'s>,
        top: Node<'a>,
        level: Vec<u64>,
        templates: bool,
        found: &mut dyn FnMut(Node<'a>, &Bits) -> bool,
    ) {
        let size = level.len();
        let mut levels = level;
        let mut bits = vec![0; p.words];
        let mut stack = vec![top.items()];
        while let Some(rest) = stack.last_mut() {
            let Some(n) = rest.next() else {
                stack.pop();
                levels.truncate(levels.len() - size);
                continue;
            };
            let Some(e) = El::of(n) else { continue };
            let at = levels.len() - size;
            if self.step(p, &mut levels[at..], e, &mut bits) && !found(n, &bits) {
                return;
            }
            let template = self.is_template(e);
            if n.is_empty() || template && !templates {
                continue;
            }
            levels.resize(levels.len() + size, 0);
            if !template {
                let (before, level) = levels.split_at_mut(at + size);
                child_level(&before[at..], &bits, level);
            }
            stack.push(n.items());
        }
    }

    /// Matches some elements, and those that they are in, each once: see [`Matcher::whole`]. `p` does not ask about siblings.
    fn among(
        &mut self,
        p: &Program<'s>,
        some: &[u32],
        elements: &[(Node<'a>, Option<usize>)],
        rows: &mut Rows,
        found: &mut dyn FnMut(Node<'a>, &Bits) -> bool,
    ) {
        let size = 4 * p.words;
        let mut bits = vec![0; p.words];
        let mut level = p.level();
        let alone = p.compounds.iter().zip(0..).all(|(_, i)| has(&p.start, i));
        rows.at.resize(elements.len(), 0);
        rows.bits.clear();
        rows.bits.resize(size, 0);
        let mut way = Vec::new();
        for &n in some {
            let Some(&(node, parent)) = elements.get(n as usize) else { continue };
            let parent = parent.filter(|_| !alone);
            let mut at = parent;
            while let Some(i) = at.filter(|i| rows.at[*i] == 0) {
                way.push(i);
                at = elements[i].1;
            }
            while let Some(i) = way.pop() {
                let (node, parent) = elements[i];
                level.copy_from_slice(rows.of(parent, size));
                bits.fill(0);
                if let Some(e) = El::of(node) {
                    self.step(p, &mut level, e, &mut bits);
                }
                // (`step` changes only what is about siblings)
                let from = rows.bits.len();
                rows.bits.resize(from + size, 0);
                child_level(&level, &bits, &mut rows.bits[from..]);
                rows.at[i] = (from / size) as u32;
                rows.used.push(i);
            }
            level.copy_from_slice(rows.of(parent, size));
            if El::of(node).is_some_and(|e| self.step(p, &mut level, e, &mut bits)) {
                found(node, &bits);
            }
        }
        rows.used.drain(..).for_each(|i| rows.at[i] = 0);
    }

    /// Matches the elements that `node` is in, from the outermost, and `node`. Gives `each` them, their bits, and the rows they
    /// were matched with.
    fn down_to(&mut self, p: &Program<'s>, node: Node<'a>, each: &mut dyn FnMut(Node<'a>, &Bits, &Bits)) {
        let mut chain: Vec<El> = Vec::new();
        let mut at = El::of(node);
        while let Some(e) = at.filter(|e| chain.is_empty() || !self.is_template(*e)) {
            chain.push(e);
            at = e.node.parent().and_then(El::of);
        }
        let mut level = p.level();
        let mut below = p.level();
        let mut bits = vec![0; p.words];
        while let Some(e) = chain.pop() {
            if p.siblings {
                let siblings = e.node.parent().into_iter().flat_map(|n| n.items());
                for before in siblings.take_while(|n| n.id() != e.node.id()).filter_map(El::of) {
                    self.step(p, &mut level, before, &mut bits);
                }
            }
            self.step(p, &mut level, e, &mut bits);
            each(e.node, &bits, &level);
            child_level(&level, &bits, &mut below);
            std::mem::swap(&mut level, &mut below);
        }
    }

    /// The whole document, as the bits that a set is.
    fn all(&self) -> Vec<u64> {
        vec![0; self.doc.id_end().div_ceil(64)]
    }

    /// Whether any of a list's selectors matches.
    fn list(&mut self, list: &'s List, e: El<'a>) -> bool {
        if is_simple(list) {
            return list.args.iter().flatten().any(|c| c.parts.first().is_some_and(|(_, c)| self.compound(c, e)));
        }
        let found = match &self.sets[list.set] {
            Some(found) => found.clone(),
            None => {
                let mut all = self.all();
                let p = Program::new(list);
                if let Some(top) = self.doc.node(self.doc.root()) {
                    let mut level = p.level();
                    let mut hit = |n: Node<'a>| {
                        set(&mut all, n.id().get() as usize);
                        true
                    };
                    if let Some(e) = El::of(top) {
                        let mut bits = vec![0; p.words];
                        if self.step(&p, &mut level, e, &mut bits) {
                            hit(top);
                        }
                        let before = std::mem::replace(&mut level, p.level());
                        if !self.is_template(e) {
                            child_level(&before, &bits, &mut level);
                        }
                    }
                    self.walk(&p, top, level, true, &mut |n, _| hit(n));
                }
                let all = Rc::new(all);
                self.sets[list.set] = Some(all.clone());
                all
            }
        };
        has(&found, e.node.id().get() as usize)
    }

    /// Whether `:has(list)` matches: found for all elements at once, from the end of the document to its start.
    fn has(&mut self, list: &'s List, e: El<'a>) -> bool {
        let found = match &self.sets[list.set] {
            Some(found) => found.clone(),
            None => {
                let all = Rc::new(self.all_with(list));
                self.sets[list.set] = Some(all.clone());
                all
            }
        };
        has(&found, e.node.id().get() as usize)
    }

    fn all_with(&mut self, list: &'s List) -> Vec<u64> {
        let p = Program::new(list);
        let (w, size) = (p.words, 4 * p.words);
        let mut all = self.all();
        let Some(top) = self.doc.node(self.doc.root()) else { return all };
        // For each node that is being gone through: how many of its children are left, and two rows for its element (what is
        // directly in it, what is anywhere in it) and two for its children (what is right after them, what is after them).
        let mut stack = vec![(top, top.len())];
        let mut levels = p.level();
        let mut bits = vec![0; w];
        while let Some((node, left)) = stack.last_mut() {
            if *left > 0 {
                *left -= 1;
                let child = node.at(*left).filter(|n| n.kind() == Kind::Element);
                if let Some(n) = child {
                    stack.push((n, n.len()));
                    levels.resize(levels.len() + size, 0);
                }
                continue;
            }
            let node = *node;
            stack.pop();
            let at = levels.len() - size;
            if let Some(e) = El::of(node) {
                if self.is_template(e) {
                    levels[at..].fill(0);
                }
                // The rows for what is after it are its parent's.
                let mut rows = vec![0; size];
                let (outer, own) = levels.split_at(at);
                for how in [Combinator::Descendant, Combinator::Child] {
                    let r = how as usize * w..(how as usize + 1) * w;
                    rows[r.clone()].copy_from_slice(&own[r]);
                }
                if at > 0 {
                    for how in [Combinator::Next, Combinator::Later] {
                        let r = how as usize * w..(how as usize + 1) * w;
                        rows[r.clone()].copy_from_slice(&outer[at - size..][r]);
                    }
                }
                let mut anchor = false;
                let mut carry = 0;
                for i in (0..w).rev() {
                    let mut next = 0;
                    for how in 0..4 {
                        let related = rows[how * w + i] & p.how[how][i];
                        anchor |= related & p.start[i] != 0;
                        next |= related & !p.start[i];
                    }
                    let mut maybe = p.end[i] | next >> 1 | carry;
                    carry = next << 63;
                    bits[i] = 0;
                    while maybe != 0 {
                        let b = maybe.trailing_zeros() as usize;
                        maybe &= maybe - 1;
                        if self.compound(p.compounds[i * 64 + b], e) {
                            bits[i] |= 1 << b;
                        }
                    }
                }
                if anchor {
                    set(&mut all, node.id().get() as usize);
                }
                if at > 0 {
                    let outer = &mut levels[at - size..at];
                    for i in 0..w {
                        outer[Combinator::Next as usize * w + i] = bits[i];
                        outer[Combinator::Later as usize * w + i] |= bits[i];
                        outer[Combinator::Child as usize * w + i] |= bits[i];
                        outer[i] |= bits[i] | rows[i];
                    }
                }
            }
            levels.truncate(at);
        }
        all
    }

    fn compound(&mut self, c: &'s Compound, e: El<'a>) -> bool {
        if let Some(kind) = &c.kind {
            let named = kind.name.as_ref().is_none_or(|name| {
                let name = if e.space == Some(HtmlNamespace::Html) { &name.lower } else { &name.text };
                name == e.local
            });
            let there = match &kind.space {
                Space::Any => true,
                Space::None => named && self.space(e).is_none(),
                Space::Is(_, uri) => named && self.space(e).unwrap_or("") == uri,
            };
            if !named || !there {
                return false;
            }
        }
        c.simples.iter().all(|s| self.simple(s, e))
    }

    fn simple(&mut self, s: &'s Simple, e: El<'a>) -> bool {
        match s {
            Simple::Id(id) => e.node.attr("id").is_some_and(|v| self.same(v, id)),
            Simple::Class(name) => {
                let classes = e.node.attr("class").unwrap_or("");
                classes.split([' ', '\t', '\n', '\r', '\x0C']).any(|c| !c.is_empty() && self.same(c, name))
            }
            Simple::Attr(a) => self.attribute(a, e),
            Simple::State(s) => self.state(*s, e),
            Simple::Is(list, _) => self.list(list, e),
            Simple::Not(list) => !self.list(list, e),
            Simple::Has(list) => self.has(list, e),
            Simple::Only(of) => self.place(of, e) == (1, 1),
            Simple::Nth { nth, from_end, of, .. } => {
                let (start, end) = self.place(of, e);
                let place = if *from_end { end } else { start };
                place > 0 && nth.contains(place as usize)
            }
            Simple::Lang(ranges) => self.lang(ranges, e),
            Simple::Dir(dir) => self.dir(dir, e),
            Simple::Heading(levels) => self.heading_level(e).is_some_and(|l| levels.contains(&l)),
            Simple::Nesting => match &self.nesting {
                Some(found) => has(found, e.node.id().get() as usize),
                None => self.state(State::Scope, e),
            },
            Simple::Never { .. } => false,
        }
    }

    /// Whether two classes or ids are the same: in quirks mode in any case.
    fn same(&mut self, a: &str, b: &str) -> bool {
        a == b || a.eq_ignore_ascii_case(b) && self.quirks()
    }

    fn quirks(&mut self) -> bool {
        if let Some(q) = self.quirks {
            return q;
        }
        // (a fragment is no page, so it has no mode)
        let page = self
            .root
            .and_then(|r| self.doc.node(r))
            .and_then(El::of)
            .is_some_and(|e| e.space == Some(HtmlNamespace::Html) && e.local == "html");
        let q = page && self.doc.html_quirks() == HtmlQuirks::Full;
        self.quirks = Some(q);
        q
    }

    fn attribute(&mut self, a: &AttrTest, e: El<'a>) -> bool {
        let in_html = e.space == Some(HtmlNamespace::Html);
        let name = if in_html { &a.name.lower } else { &a.name.text };
        let ignore = match a.case {
            Case::Usual => in_html && a.space == Space::None && any_case(name),
            Case::Ignore => true,
            Case::Exact => false,
        };
        e.node.attrs().any(|(full, value)| {
            let there = match &a.space {
                Space::None => full == name && self.attr_space(full, e).is_none(),
                // (a prefix may be there, with any name)
                space => {
                    let uri = self.attr_space(full, e);
                    let local = if uri.is_some() { full.rsplit(':').next().unwrap_or(full) } else { full };
                    local == name
                        && match space {
                            Space::Is(_, want) => uri.unwrap_or("") == want,
                            _ => true,
                        }
                }
            };
            there && a.test.as_ref().is_none_or(|(op, want)| compare(*op, value, want, ignore))
        })
    }

    /// The namespace of an attribute's name.
    fn attr_space(&mut self, name: &'a str, e: El<'a>) -> Option<&'a str> {
        if e.space.is_some() || !name.contains(':') {
            return self.doc.attr_namespace(e.node.id(), name);
        }
        name.split_once(':').and_then(|(prefix, _)| self.resolve(e, Some(prefix)))
    }

    /// The namespace of an element's name.
    pub(super) fn space(&mut self, e: El<'a>) -> Option<&'a str> {
        match e.space {
            Some(s) => Some(s.uri()),
            None => self.resolve(e, e.prefix),
        }
    }

    pub(super) fn is_html(&mut self, e: El<'a>) -> bool {
        match e.space {
            Some(s) => s == HtmlNamespace::Html,
            None => self.resolve(e, e.prefix) == Some(XHTML),
        }
    }

    /// What a prefix is at an XML element. What each element declares is looked at once, however many ask.
    fn resolve(&mut self, e: El<'a>, prefix: Option<&'a str>) -> Option<&'a str> {
        if prefix == Some("xml") {
            return self.doc.attr_namespace(e.node.id(), "xml:lang");
        }
        let mut way = Vec::new();
        let mut at = Some(e.node);
        let mut scope = None;
        while let Some(n) = at {
            if let Some(&known) = self.scope_of.get(&n.id()) {
                scope = known;
                break;
            }
            way.push(n);
            at = n.parent();
        }
        while let Some(n) = way.pop() {
            let declared: HashMap<&str, &str> = n
                .attrs()
                .filter_map(|(name, uri)| match name.strip_prefix("xmlns") {
                    Some("") => Some(("", uri)),
                    Some(rest) => Some((rest.strip_prefix(':')?, uri)),
                    None => None,
                })
                .collect();
            if !declared.is_empty() {
                self.scopes.push(Scope { declared, outer: scope });
                scope = Some(self.scopes.len() - 1);
            }
            self.scope_of.insert(n.id(), scope);
        }
        let prefix = prefix.unwrap_or("");
        while let Some(s) = scope.and_then(|i| self.scopes.get(i)) {
            if let Some(&uri) = s.declared.get(prefix) {
                return Some(uri).filter(|u| !u.is_empty());
            }
            scope = s.outer;
        }
        None
    }

    /// The element's place among its siblings, or those of them that count. All of them are counted at once.
    fn place(&mut self, of: &'s Of, e: El<'a>) -> Place {
        let what = match of {
            Of::All => 0,
            Of::SameType => 1,
            Of::List(list) => 2 + list.set,
        };
        let id = e.node.id();
        if let Some(&place) = self.places.get(&(what, id)) {
            return place;
        }
        let siblings: Vec<El> = match e.node.parent() {
            Some(p) => p.items().filter_map(El::of).collect(),
            None => vec![e],
        };
        // How many there were of each type (or of all, as one type), and of which each sibling is.
        let mut counts: Vec<u32> = Vec::new();
        let mut types: HashMap<(Option<&str>, &str), usize> = HashMap::new();
        let mut places: Vec<Option<(usize, u32)>> = Vec::with_capacity(siblings.len());
        for &s in &siblings {
            let key = match of {
                Of::All => Some((None, "")),
                Of::SameType => Some((self.space(s), s.local)),
                Of::List(list) => self.list(list, s).then_some((None, "")),
            };
            places.push(key.map(|key| {
                let t = *types.entry(key).or_insert(counts.len());
                if t == counts.len() {
                    counts.push(0);
                }
                counts[t] += 1;
                (t, counts[t])
            }));
        }
        for (s, place) in siblings.iter().zip(places) {
            let place = place.map_or((0, 0), |(t, n)| (n, counts[t] - n + 1));
            self.places.insert((what, s.node.id()), place);
        }
        self.places.get(&(what, id)).copied().unwrap_or((0, 0))
    }
}

/// An attribute's value against a selector's.
fn compare(op: Operator, value: &str, want: &str, ignore: bool) -> bool {
    let (v, w) = (value.as_bytes(), want.as_bytes());
    let same = |a: &[u8], b: &[u8]| if ignore { a.eq_ignore_ascii_case(b) } else { a == b };
    let (n, m) = (v.len(), w.len());
    match op {
        Operator::Equals => same(v, w),
        Operator::Word => m > 0 && v.split(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)).any(|p| same(p, w)),
        Operator::Dash => n >= m && same(&v[..m], w) && v.get(m).is_none_or(|b| *b == b'-'),
        Operator::Start => m > 0 && n >= m && same(&v[..m], w),
        Operator::End => m > 0 && n >= m && same(&v[n - m..], w),
        Operator::Part if m == 0 => false,
        Operator::Part if ignore => value.to_ascii_lowercase().contains(&want.to_ascii_lowercase()),
        Operator::Part => value.contains(want),
    }
}
