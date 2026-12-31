//! Selectors (Selectors 4): read, written, and matched on [`data`](crate::data) documents.

mod html;
mod matching;
mod parse;
mod write;

pub use matching::Matcher;
pub(crate) use matching::Rows;

use super::anb::Nth;
use super::parse::Component;
use crate::data::{DataError, Document, Node};
use std::borrow::Cow;

/// The deepest that selectors may nest, whatever [`SelectorOptions::max_depth`] says.
const DEEPEST: usize = 100;

/// How a selector is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectorOptions<'a> {
    /// What the prefixes in selectors such as `svg|a` stand for: (prefix, namespace) pairs, as a sheet's `@namespace` rules
    /// give them. The prefix `""` is for names without one; if it is not there, those are in any namespace.
    pub namespaces: &'a [(&'a str, &'a str)],
    /// The longest selector, in bytes (default 10,000). The time to find elements grows with it.
    pub max_length: usize,
    /// How deeply selectors may nest, as in `:not(:is(a))` (default 16, never more than 100).
    pub max_depth: usize,
}

impl Default for SelectorOptions<'_> {
    fn default() -> Self {
        SelectorOptions { namespaces: &[], max_length: 10_000, max_depth: 16 }
    }
}

/// How much a selector counts for when rules disagree: ids first, then classes, then types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Specificity {
    /// Ids.
    pub ids: u32,
    /// Classes, attributes and pseudo-classes.
    pub classes: u32,
    /// Element names and pseudo-elements.
    pub types: u32,
}

/// CSS selectors, read once: `nav a[href]`, or several with commas between.
///
/// All of [Selectors 4](https://www.w3.org/TR/selectors-4/) that says something about a document is matched as browsers do:
/// `:is()`, `:where()`, `:not()`, `:has()`, `:nth-child(2n+1 of .a)`, `:lang()`, `:dir()`, `[type=a i]`, and the ones about
/// forms and links, such as `:checked`, `:disabled` and `:any-link`. What only a page on a screen can answer is read and
/// matches nothing: `:hover`, `:focus`, `:visited`, `:target`, `:valid`, `:indeterminate`, `:default` and the like, and all
/// pseudo-elements (`::before`).
///
/// In HTML documents names are matched in any case, and so are classes and ids in quirks mode. In XML documents case counts.
/// What is in a `<template>` is no part of the page: a search finds it only when it starts at the template or in it.
///
/// The time a search takes grows with the document's size times the selector's length, whatever the selector is.
///
/// ```
/// use brightkiln::data::Document;
/// use brightkiln::web::css::Selector;
///
/// let page = Document::parse_html("<ul><li class=on>One<li>Two<li>Three</ul>").unwrap();
/// let top = page.node(page.root()).unwrap();
/// let rest = Selector::parse("li:not(.on)").unwrap();
/// let found = rest.query_all(top);
/// assert_eq!(found.len(), 2);
/// assert!(rest.matches(found[0]));
/// assert_eq!(rest.closest(found[0].at(0).unwrap()).unwrap().id(), found[0].id());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    list: List,
    /// How many numbers its lists have.
    sets: usize,
    /// Whether it has a `:scope` or `&`, so that what it matches is not the same from everywhere.
    scoped: bool,
}

impl Selector {
    /// Reads selectors. An error says what is wrong and where.
    pub fn parse(text: &str) -> Result<Selector, DataError> {
        Selector::parse_with(text, &SelectorOptions::default())
    }

    /// Reads selectors with options.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::web::css::{Selector, SelectorOptions};
    ///
    /// let spaces = [("dc", "http://purl.org/dc/elements/1.1/")];
    /// let title = Selector::parse_with("dc|title", &SelectorOptions { namespaces: &spaces, ..Default::default() }).unwrap();
    /// let book = Document::parse_xml(r#"<b xmlns:x="http://purl.org/dc/elements/1.1/"><x:title/><title/></b>"#).unwrap();
    /// assert_eq!(title.query_all(book.node(book.root()).unwrap()).len(), 1);
    /// ```
    pub fn parse_with(text: &str, opts: &SelectorOptions) -> Result<Selector, DataError> {
        parse::text(text, opts)
    }

    /// Selectors from a style rule's [`prelude`](super::Rule::prelude).
    pub fn from_components(list: &[Component], opts: &SelectorOptions) -> Result<Selector, DataError> {
        parse::components(list, opts)
    }

    /// How much each of the selectors counts for, in order.
    ///
    /// ```
    /// use brightkiln::web::css::{Selector, Specificity};
    /// let s = Selector::parse("#nav a:hover, :where(#nav) a").unwrap();
    /// let want = [Specificity { ids: 1, classes: 1, types: 1 }, Specificity { ids: 0, classes: 0, types: 1 }];
    /// assert_eq!(s.specificities(), want);
    /// ```
    pub fn specificities(&self) -> Vec<Specificity> {
        self.specificities_in(Specificity::default())
    }

    /// The same where `&` counts for what the rule around does: the most of what its selectors count for.
    pub(crate) fn specificities_in(&self, parent: Specificity) -> Vec<Specificity> {
        self.list.args.iter().flatten().map(|c| c.specificity(parent)).collect()
    }

    /// Whether a document with these names in it can have something that matches. `true` may be wrong, `false` is not.
    pub(super) fn can_match(&self, seen: &super::cascade::Seen) -> bool {
        let there = |set: &super::cascade::Index, name: &str| set.contains_key(&name.to_ascii_lowercase());
        self.list.args.iter().flatten().any(|c| {
            c.parts.iter().all(|(_, c)| {
                let name = c.kind.as_ref().and_then(|k| k.name.as_ref());
                name.is_none_or(|n| seen.names.contains_key(&n.lower))
                    && c.simples.iter().all(|s| match s {
                        Simple::Id(id) => there(&seen.ids, id),
                        Simple::Class(name) => there(&seen.classes, name),
                        Simple::Never { .. } => false,
                        _ => true,
                    })
            })
        })
    }

    /// The elements that have a name, an id, a class or an attribute that what matches must have, by their numbers in order. `None` if
    /// all may match.
    pub(super) fn candidates<'a>(&self, seen: &'a super::cascade::Seen) -> Option<Cow<'a, [u32]>> {
        self.list.candidates(seen)
    }

    /// Selectors of a rule in a rule: those that do not say where `&` is are in it. See [`Selector::from_components`].
    pub(crate) fn nested(list: &[Component], opts: &SelectorOptions) -> Result<Selector, DataError> {
        parse::nested(list, opts)
    }

    /// The first element under `node` that matches, in the document's order. `node` itself is not looked at, but what it is in
    /// counts: `body p` finds a `<p>` from inside the body too. `:scope` is `node`.
    pub fn query<'a>(&self, node: Node<'a>) -> Option<Node<'a>> {
        Matcher::new(self, node.document()).query(node)
    }

    /// Every element under `node` that matches, in the document's order. See [`Selector::query`].
    pub fn query_all<'a>(&self, node: Node<'a>) -> Vec<Node<'a>> {
        Matcher::new(self, node.document()).query_all(node)
    }

    /// Gives `found` all of a document's matches, until it says `false`: its root too, if that is an element.
    fn find<'a>(&self, doc: &'a Document, found: &mut dyn FnMut(Node<'a>) -> bool) {
        let mut matcher = Matcher::new(self, doc);
        let Some(top) = doc.node(doc.root()) else { return };
        if !matcher.matches(top) || found(top) {
            matcher.find(top, found);
        }
    }

    /// A document's first match, its root included.
    pub(crate) fn first_in<'a>(&self, doc: &'a Document) -> Option<Node<'a>> {
        let mut found = None;
        self.find(doc, &mut |n| {
            found = Some(n);
            false
        });
        found
    }

    /// All of a document's matches, its root included.
    pub(crate) fn all_in<'a>(&self, doc: &'a Document) -> Vec<Node<'a>> {
        let mut found = Vec::new();
        self.find(doc, &mut |n| {
            found.push(n);
            true
        });
        found
    }

    /// Whether `node` is an element that matches. To ask about many of a document's elements, use a [`Matcher`].
    pub fn matches(&self, node: Node) -> bool {
        Matcher::new(self, node.document()).matches(node)
    }

    /// The nearest element that matches: `node` itself, or one that it is in.
    pub fn closest<'a>(&self, node: Node<'a>) -> Option<Node<'a>> {
        Matcher::new(self, node.document()).closest(node)
    }
}

/// CSS selectors on documents, HTML's and XML's (with the `html` feature). See [`Selector`] for what they can say, and to read
/// one once and use it often.
impl Document {
    /// The first element that `selector` matches, in the document's order. An error says what is wrong with the selector.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// let page = Document::parse_html("<h1>Kiln</h1><p id=a>One<p>Two").unwrap();
    /// assert_eq!(page.query("h1 + p").unwrap().unwrap().attr("id"), Some("a"));
    /// assert!(page.query("h2").unwrap().is_none());
    /// assert_eq!(page.query("p:first").unwrap_err().to_string(), "line 1, column 2: ':first' is no pseudo-class");
    /// ```
    pub fn query(&self, selector: &str) -> Result<Option<Node<'_>>, DataError> {
        Ok(Selector::parse(selector)?.first_in(self))
    }

    /// Every element that `selector` matches, in the document's order. An error says what is wrong with the selector.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// let feed = Document::parse_xml("<feed><item new=''><title>A</title></item><item><title>B</title></item></feed>").unwrap();
    /// let titles = feed.query_all("item[new] > title").unwrap();
    /// assert_eq!(titles.len(), 1);
    /// ```
    pub fn query_all(&self, selector: &str) -> Result<Vec<Node<'_>>, DataError> {
        Ok(Selector::parse(selector)?.all_in(self))
    }
}

/// CSS selectors from one node (with the `html` feature).
impl<'a> Node<'a> {
    /// The first element under this node that `selector` matches: see
    /// [`Selector::query`](crate::web::css::Selector::query). An error says what is wrong with the selector.
    pub fn query(&self, selector: &str) -> Result<Option<Node<'a>>, DataError> {
        Ok(Selector::parse(selector)?.query(*self))
    }

    /// Every element under this node that `selector` matches: see
    /// [`Selector::query`](crate::web::css::Selector::query). An error says what is wrong with the selector.
    pub fn query_all(&self, selector: &str) -> Result<Vec<Node<'a>>, DataError> {
        Ok(Selector::parse(selector)?.query_all(*self))
    }

    /// Whether this node is an element that `selector` matches. An error says what is wrong with the selector.
    pub fn matches(&self, selector: &str) -> Result<bool, DataError> {
        Ok(Selector::parse(selector)?.matches(*self))
    }

    /// The nearest element that `selector` matches: this one, or one that it is in. An error says what is wrong with the
    /// selector.
    pub fn closest(&self, selector: &str) -> Result<Option<Node<'a>>, DataError> {
        Ok(Selector::parse(selector)?.closest(*self))
    }
}

/// How two compounds are related.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Combinator {
    /// A space: the second is in the first.
    Descendant,
    /// `>`: directly in it.
    Child,
    /// `+`: right after it.
    Next,
    /// `~`: after it.
    Later,
}

/// Selectors with commas between.
#[derive(Clone, Debug, PartialEq)]
struct List {
    /// The selectors, or the text of what is none, where a list may hold such.
    args: Vec<Result<Complex, String>>,
    /// Its number, by which what it matches is kept while a document is searched.
    set: usize,
}

/// Compounds with combinators between.
#[derive(Clone, Debug, PartialEq)]
struct Complex {
    /// Each with what relates it to the one before; for the first that is to `:has()`'s element, and otherwise nothing.
    parts: Vec<(Combinator, Compound)>,
}

/// Everything that is said of one element.
#[derive(Clone, Debug, Default, PartialEq)]
struct Compound {
    /// The element's name, if there is one.
    kind: Option<TypeName>,
    simples: Vec<Simple>,
}

impl List {
    fn candidates<'a>(&self, seen: &'a super::cascade::Seen) -> Option<Cow<'a, [u32]>> {
        let of = |c: &Complex| c.parts.last()?.1.candidates(seen);
        one_or_more(self.args.iter().flatten().map(of))
    }
}

/// All of the elements in lists of them, or `None` if one is.
fn one_or_more<'a>(mut lists: impl Iterator<Item = Option<Cow<'a, [u32]>>>) -> Option<Cow<'a, [u32]>> {
    let Some(first) = lists.next() else { return Some(Cow::Borrowed(&[])) };
    let mut all = first?;
    for more in lists {
        let more = more?;
        if all.is_empty() {
            all = more;
        } else if !more.is_empty() {
            all.to_mut().extend_from_slice(&more);
        }
    }
    if let Cow::Owned(all) = &mut all {
        all.sort_unstable();
        all.dedup();
    }
    Some(all)
}

impl Compound {
    /// The fewest elements that have one of the names, ids, classes and attributes in it. `None` if it has none.
    fn candidates<'a>(&self, seen: &'a super::cascade::Seen) -> Option<Cow<'a, [u32]>> {
        let of = |set: &'a super::cascade::Index, name: &str| set.get(name).map_or(&[][..], |l| l.as_slice());
        let names = |names: &[&str]| one_or_more(names.iter().map(|n| Some(Cow::Borrowed(of(&seen.names, n)))));
        let kind = self.kind.as_ref().and_then(|k| k.name.as_ref()).map(|n| Cow::Borrowed(of(&seen.names, &n.lower)));
        let more = self.simples.iter().filter_map(|s| match s {
            Simple::Id(id) => Some(Cow::Borrowed(of(&seen.ids, &id.to_ascii_lowercase()))),
            Simple::Class(name) => Some(Cow::Borrowed(of(&seen.classes, &name.to_ascii_lowercase()))),
            Simple::Attr(a) => Some(Cow::Borrowed(of(&seen.attrs, &a.name.lower))),
            Simple::Is(list, _) => list.candidates(seen),
            Simple::Heading(_) => names(&["h1", "h2", "h3", "h4", "h5", "h6"]),
            Simple::State(State::Link | State::AnyLink) => names(&["a", "area"]),
            Simple::Never { .. } => Some(Cow::Borrowed(&[][..])),
            _ => None,
        });
        kind.into_iter().chain(more).min_by_key(|l| l.len())
    }
}

/// The namespace a name is in.
#[derive(Clone, Debug, PartialEq)]
enum Space {
    Any,
    None,
    /// The prefix it was written with, if any, and what that stands for.
    Is(Option<String>, String),
}

#[derive(Clone, Debug, PartialEq)]
struct TypeName {
    space: Space,
    /// `None` for `*`.
    name: Option<Name>,
}

/// A name, and how it is in HTML.
#[derive(Clone, Debug, PartialEq)]
struct Name {
    text: String,
    lower: String,
}

impl Name {
    fn new(text: &str) -> Name {
        Name { text: text.to_string(), lower: text.to_ascii_lowercase() }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Simple {
    Id(String),
    Class(String),
    Attr(AttrTest),
    /// A pseudo-class with no argument that can match.
    State(State),
    /// `:is()` (true) or `:where()`.
    Is(List, bool),
    Not(List),
    Has(List),
    /// `:only-child` and `:only-of-type`.
    Only(Of),
    /// A place among siblings, counted from the end or the start.
    Nth {
        nth: Nth,
        from_end: bool,
        of: Of,
        name: &'static str,
    },
    /// Languages, and whether each was written in quotes.
    Lang(Vec<(String, bool)>),
    Dir(String),
    /// `:heading()`'s levels.
    Heading(Vec<i32>),
    /// `&`.
    Nesting,
    /// Read, but never true of a document: a name and what was in its parentheses.
    Never {
        name: String,
        element: bool,
        args: NeverArgs,
    },
}

/// The arguments of what never matches, for writing it back and its specificity.
#[derive(Clone, Debug, PartialEq)]
enum NeverArgs {
    None,
    Names(Vec<String>),
    Selector(Box<Compound>),
}

/// Which siblings a place is counted among.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    All,
    SameType,
    List(List),
}

#[derive(Clone, Debug, PartialEq)]
struct AttrTest {
    space: Space,
    name: Name,
    test: Option<(Operator, String)>,
    case: Case,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    Equals,
    /// `~=`
    Word,
    /// `|=`
    Dash,
    /// `^=`
    Start,
    /// `$=`
    End,
    /// `*=`
    Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    /// In any case only for some of HTML's attributes.
    Usual,
    /// `i`
    Ignore,
    /// `s`
    Exact,
}

/// The pseudo-classes without arguments that say something about a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Root,
    Scope,
    Empty,
    AnyLink,
    Link,
    Checked,
    Enabled,
    Disabled,
    Required,
    Optional,
    ReadOnly,
    ReadWrite,
    PlaceholderShown,
    Defined,
    Open,
    Heading,
}

const STATES: &[(&str, State)] = &[
    ("root", State::Root),
    ("scope", State::Scope),
    ("empty", State::Empty),
    ("any-link", State::AnyLink),
    ("link", State::Link),
    ("checked", State::Checked),
    ("enabled", State::Enabled),
    ("disabled", State::Disabled),
    ("required", State::Required),
    ("optional", State::Optional),
    ("read-only", State::ReadOnly),
    ("read-write", State::ReadWrite),
    ("placeholder-shown", State::PlaceholderShown),
    ("defined", State::Defined),
    ("open", State::Open),
    ("heading", State::Heading),
];

impl Specificity {
    fn add(&mut self, other: Specificity) {
        self.ids = self.ids.saturating_add(other.ids);
        self.classes = self.classes.saturating_add(other.classes);
        self.types = self.types.saturating_add(other.types);
    }
}

impl List {
    fn specificity(&self, parent: Specificity) -> Specificity {
        self.args.iter().flatten().map(|c| c.specificity(parent)).max().unwrap_or_default()
    }
}

impl Complex {
    fn specificity(&self, parent: Specificity) -> Specificity {
        let mut sum = Specificity::default();
        self.parts.iter().for_each(|(_, c)| sum.add(c.specificity(parent)));
        sum
    }
}

impl Compound {
    fn specificity(&self, parent: Specificity) -> Specificity {
        let mut sum = Specificity::default();
        sum.types += u32::from(self.kind.as_ref().is_some_and(|k| k.name.is_some()));
        for s in &self.simples {
            let class = Specificity { classes: 1, ..Specificity::default() };
            match s {
                Simple::Id(_) => sum.ids += 1,
                Simple::Class(_) | Simple::Attr(_) | Simple::State(_) | Simple::Only(_) => sum.add(class),
                Simple::Lang(_) | Simple::Dir(_) | Simple::Heading(_) => sum.add(class),
                Simple::Is(_, false) => {}
                Simple::Nesting => sum.add(parent),
                Simple::Is(list, true) | Simple::Not(list) | Simple::Has(list) => sum.add(list.specificity(parent)),
                Simple::Nth { of, .. } => {
                    sum.add(class);
                    if let Of::List(list) = of {
                        sum.add(list.specificity(parent));
                    }
                }
                Simple::Never { element, args, .. } => {
                    sum.add(if *element { Specificity { types: 1, ..Specificity::default() } } else { class });
                    if let NeverArgs::Selector(c) = args {
                        sum.add(c.specificity(parent));
                    }
                }
            }
        }
        sum
    }
}
