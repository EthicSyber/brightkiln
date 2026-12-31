//! Which declarations win on each element of a document, and what values they come out as
//! ([CSS Cascade 5](https://www.w3.org/TR/css-cascade-5/)).

mod color;
mod compute;
mod hints;
mod math;
mod media;
mod props;
mod rich;
mod rules;
mod shorthand;
mod vars;

pub use media::Media;
pub use rich::{RichPage, TextLink};

use super::parse::{CssOptions, StyleSheet};
use super::selector::{Matcher, Rows, Specificity};
use crate::data::{Document, HtmlNamespace, HtmlQuirks, Kind, Node, NodeId, Pos};
use crate::text::{
    DecorationLine, DecorationStyle, DecorationThickness, FontSize, FontStyle, FontWeight, Length, LineHeight, Rgba,
    Style,
};
use crate::web::url::{Url, UrlOptions};
use color::Paint;
use compute::{ids, number_of, Applied, Home, Rank, Values, What};
use math::Unit;
use props::{Id, Val, PROPS};
use rules::{Added, Decl, Rules, Sets};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

/// Whose a style sheet is. The page's own wins over the user's, and that over the browser's; for `!important` it is the other way
/// round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// What the browser itself says of HTML's elements.
    Browser = 0,
    /// What the person reading wants for every page.
    User = 1,
    /// The page's own.
    #[default]
    Author = 2,
}

/// How a sheet is added: see [`Cascade::add_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetOptions<'a> {
    /// Whose it is (default the page's).
    pub origin: Origin,
    /// Media queries, as in a `<link>`'s `media` attribute, or `""`: if they are not true the sheet is left out.
    pub media: &'a str,
    /// The sheet's own address, or `""`. What its `@import`s ask for is from there.
    pub address: &'a str,
}

/// Style sheets in the order they count in, on a screen or paper that is described ([`Media`]): what a browser has before it
/// looks at a page.
///
/// What holds, as in browsers: importance, origins, the `style` attribute, layers (`@layer`), specificity and order;
/// `@media`, `@supports` and `@import`; rules in rules, with `&`; custom properties and `var()`; `initial`, `inherit`, `unset`,
/// `revert`, `revert-layer` and `all`; HTML's own style sheet, and old attributes such as `bgcolor` and `<font size>`.
///
/// What does not: rules in `@container`, `@scope` and `@starting-style` are left out, as nothing is laid out here. Pseudo-elements
/// (`::before`), animations and `@property` are not looked at, and what only a page in use can answer (`:hover`) is false.
///
/// ```
/// use brightkiln::data::Document;
/// use brightkiln::web::css::{Cascade, Media, StyleSheet};
///
/// let page = Document::parse_html("<nav><a href=/ style='margin: 1em'>Home</a></nav>").unwrap();
/// let mut cascade = Cascade::new(Media::screen(800.0, 600.0));
/// cascade.add(StyleSheet::parse("
///     :root { --warm: #ff8800 }
///     nav { font-size: 20px; & a { color: var(--warm); width: calc(100% - 2em) } }
///     @media (width >= 1000px) { a { color: blue !important } }
/// ").unwrap());
///
/// let styles = cascade.styles(&page);
/// let link = styles.get(page.query("a").unwrap().unwrap()).unwrap();
/// assert_eq!(link.get("color").as_deref(), Some("rgb(255, 136, 0)"));
/// assert_eq!(link.get("width").as_deref(), Some("calc(100% - 40px)"));
/// assert_eq!(link.px("width", Some(500.0)), Some(460.0));
/// assert_eq!(link.px("margin-left", None), Some(20.0));
/// assert_eq!(link.get("text-decoration-line").as_deref(), Some("underline")); // (HTML's own)
/// ```
#[derive(Clone, Debug)]
pub struct Cascade {
    rules: Arc<Rules>,
    media: Media,
    /// Whether HTML's old attributes count.
    hints: bool,
}

impl Cascade {
    /// With HTML's own style sheet, as browsers have it.
    pub fn new(media: Media) -> Cascade {
        static HTML: OnceLock<Arc<Rules>> = OnceLock::new();
        static WITH_SCRIPTS: OnceLock<Arc<Rules>> = OnceLock::new();
        let make = |media: &Media| {
            let mut rules = Rules::new();
            let sheets = [include_str!("html.css"), include_str!("quirks.css"), include_str!("hints.css")];
            for (text, i) in sheets.into_iter().zip(0..) {
                let (quirks, hint) = (i == 1, i == 2);
                let from = rules.blocks.len();
                let how = Added { origin: if hint { Origin::Author } else { Origin::Browser }, base: "" };
                let sheet = StyleSheet::parse(text).unwrap_or_default();
                rules.add(sheet, &how, media, &mut |_| None);
                rules.blocks.iter_mut().skip(from).for_each(|b| (b.hint, b.quirks) = (hint, quirks));
            }
            rules.sheets = 0;
            Arc::new(rules)
        };
        // (only `scripting` makes a difference to it)
        let made = if media.get("scripting") == Some("none") { &HTML } else { &WITH_SCRIPTS };
        let rules = made.get_or_init(|| make(&media)).clone();
        Cascade { rules, media, hints: true }
    }

    /// With no style sheet and no look at HTML's old attributes: for other documents, or for sheets that say everything.
    pub fn bare(media: Media) -> Cascade {
        Cascade { rules: Arc::new(Rules::new()), media, hints: false }
    }

    /// The screen or paper it is for.
    pub fn media(&self) -> &Media {
        &self.media
    }

    /// Adds one of the page's sheets, after those that are there. Its `@import`s are left out: see [`Cascade::add_with`].
    pub fn add(&mut self, sheet: StyleSheet) {
        self.add_with(sheet, &SheetOptions::default(), &mut |_| None);
    }

    /// Adds a sheet with options. `files` is given the address of each sheet that an `@import` asks for, made whole by the
    /// address of the sheet that asks, and gives the sheet, or `None` if there is none. Where that has no address either,
    /// what is given is a path with its `.` and `..` worked out. Sheets that ask for each other in a circle are left out, and
    /// so are those after a thousand.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::web::css::{Cascade, Media, SheetOptions, StyleSheet};
    ///
    /// let mut cascade = Cascade::new(Media::default());
    /// let main = StyleSheet::parse("@import '../base.css' layer(base); p { color: red }").unwrap();
    /// let options = SheetOptions { address: "css/site/main.css", ..Default::default() };
    /// cascade.add_with(main, &options, &mut |address| {
    ///     assert_eq!(address, "css/base.css");
    ///     StyleSheet::parse("p#a { color: blue; margin: 0 }").ok()
    /// });
    /// let page = Document::parse_html("<p id=a>").unwrap();
    /// let p = cascade.styles(&page).get(page.query("p").unwrap().unwrap()).unwrap().clone();
    /// assert_eq!(p.get("color").as_deref(), Some("rgb(255, 0, 0)")); // (what is in no layer wins)
    /// assert_eq!(p.get("margin-top").as_deref(), Some("0px"));
    /// ```
    pub fn add_with(
        &mut self,
        sheet: StyleSheet,
        options: &SheetOptions,
        files: &mut dyn FnMut(&str) -> Option<StyleSheet>,
    ) {
        if rules::media_text(options.media, &self.media) {
            let how = Added { origin: options.origin, base: options.address };
            Arc::make_mut(&mut self.rules).add(sheet, &how, &self.media, files);
        }
    }

    /// Adds the sheets of an HTML page, in its order: what is in its `<style>`s, and those its `<link rel=stylesheet>`s ask
    /// `files` for, as in [`Cascade::add_with`]. `address` is the page's own, or `""`.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::web::css::{Cascade, Media, StyleSheet};
    ///
    /// let page = Document::parse_html("<link rel=stylesheet href=/look.css><style media=print>b { color: red }</style><b>").unwrap();
    /// let mut cascade = Cascade::new(Media::default());
    /// cascade.add_page(&page, "https://example.com/a/b.html", &mut |address| {
    ///     assert_eq!(address, "https://example.com/look.css");
    ///     StyleSheet::parse("b { color: green }").ok()
    /// });
    /// let styles = cascade.styles(&page);
    /// let b = styles.get(page.query("b").unwrap().unwrap()).unwrap();
    /// assert_eq!(b.color("color"), Some([0.0, 128.0 / 255.0, 0.0, 1.0]));
    /// ```
    pub fn add_page(&mut self, page: &Document, address: &str, files: &mut dyn FnMut(&str) -> Option<StyleSheet>) {
        let all = |selector: &str| page.query_all(selector).unwrap_or_default();
        let base = all("base[href]").first().and_then(|b| b.attr("href")).map(|h| self::address(h, address));
        let base = base.as_deref().unwrap_or(address);
        for e in all("style, link[rel~=stylesheet i][href]:not([rel~=alternate i], [disabled])") {
            if e.html_namespace().is_none() {
                continue;
            }
            let kind = e.attr("type").map(str::trim).unwrap_or("");
            if !kind.is_empty() && !kind.eq_ignore_ascii_case("text/css") {
                continue;
            }
            let media = e.attr("media").unwrap_or("");
            if e.name() == Some("style") {
                if let Ok(sheet) = StyleSheet::parse_with(&e.text_content(), &CssOptions::default()) {
                    self.add_with(sheet, &SheetOptions { media, address: base, ..Default::default() }, files);
                }
            } else if let Some(href) = e.attr("href").filter(|h| !h.trim().is_empty()) {
                if rules::media_text(media, &self.media) {
                    let own = self::address(href, base);
                    if let Some(sheet) = files(&own) {
                        self.add_with(sheet, &SheetOptions { address: &own, ..Default::default() }, files);
                    }
                }
            }
        }
    }

    /// The styles of all of a document's elements but those in a `<template>`. They are for the document as it is now: when it
    /// changes, ask again.
    ///
    /// The time grows with the elements times the rules that are about any of them.
    pub fn styles(&self, doc: &Document) -> Styles {
        styles(self, doc)
    }
}

/// The address that `url` stands for in something at `base`. Where that is no whole address, a path from the same place.
fn address(url: &str, base: &str) -> String {
    const NOWHERE: &str = "http://nowhere.invalid/";
    let from = |text: &str, base: &Url| Url::parse_with(text, &UrlOptions { base: Some(base), ..Default::default() });
    let Ok(nowhere) = Url::parse(NOWHERE) else { return url.to_string() };
    let base = if base.is_empty() { nowhere } else { from(base, &nowhere).unwrap_or(nowhere) };
    match from(url, &base) {
        Ok(u) => {
            let text = u.to_string();
            text.strip_prefix(NOWHERE).map(str::to_string).unwrap_or(text)
        }
        Err(_) => url.to_string(),
    }
}

/// Elements by a name, each by its number in the document's order.
pub(super) type Index = HashMap<String, Vec<u32>>;

/// The names in a document, in small letters, with the elements that have them: a rule is only asked about those it can match.
#[derive(Default)]
pub(super) struct Seen {
    pub(super) names: Index,
    pub(super) ids: Index,
    pub(super) classes: Index,
    /// Those with a prefix are here without it too.
    pub(super) attrs: Index,
}

fn see(set: &mut Index, name: &str, element: usize) {
    // (most names are there already, and in small letters)
    let list = if name.bytes().any(|b| b.is_ascii_uppercase()) {
        set.entry(name.to_ascii_lowercase()).or_default()
    } else if let Some(list) = set.get_mut(name) {
        list
    } else {
        set.entry(name.to_string()).or_default()
    };
    let element = element as u32;
    if list.last() != Some(&element) {
        list.push(element);
    }
}

/// What applies to an element.
#[derive(Clone, Debug, Default)]
struct Matched {
    /// Rules, by their number, with what the selectors that match count for.
    blocks: Vec<(u32, Specificity)>,
    /// The `style` attribute's.
    own: Vec<Decl>,
    /// The old attributes'.
    hints: Vec<(Id, Val)>,
}

/// The styles of a document's elements, which [`Cascade::styles`] gives.
#[derive(Clone, Debug)]
pub struct Styles {
    rules: Arc<Rules>,
    of: HashMap<NodeId, (ComputedStyle, Arc<Matched>)>,
}

fn styles(cascade: &Cascade, doc: &Document) -> Styles {
    let rules = &cascade.rules;
    let mut found: HashMap<NodeId, Matched> = HashMap::new();
    let mut seen = Seen::default();
    // The elements in order, each with the one it is in.
    let mut elements: Vec<(Node, Option<usize>)> = Vec::new();
    let mut stack = Vec::new();
    if let Some(top) = doc.node(doc.root()) {
        stack.push((top, None));
    }
    while let Some((n, parent)) = stack.pop() {
        let mut around = parent;
        match n.kind() {
            Kind::Element => {
                let own = elements.len();
                around = Some(own);
                elements.push((n, parent));
                let name = n.name().unwrap_or("");
                // (as the selectors see it: only in XML is there a prefix)
                let prefix = name.split_once(':').filter(|_| n.html_namespace().is_none());
                see(&mut seen.names, prefix.map_or(name, |p| p.1), own);
                if let Some(id) = n.attr("id") {
                    see(&mut seen.ids, id, own);
                }
                for class in n.attr("class").unwrap_or("").split_ascii_whitespace() {
                    see(&mut seen.classes, class, own);
                }
                for (name, _) in n.attrs() {
                    see(&mut seen.attrs, name, own);
                    if let Some((_, local)) = name.rsplit_once(':') {
                        see(&mut seen.attrs, local, own);
                    }
                }
                if name == "template" && n.html_namespace() == Some(HtmlNamespace::Html) {
                    continue;
                }
            }
            Kind::Array => {}
            _ => continue,
        }
        let from = stack.len();
        stack.extend(n.items().map(|c| (c, around)));
        stack[from..].reverse();
    }

    // The rules for each set of selectors.
    let mut blocks: Vec<Vec<u32>> = vec![Vec::new(); rules.selects.len()];
    let quirks = doc.html_quirks() == HtmlQuirks::Full;
    rules.blocks.iter().zip(0..).filter(|(b, _)| quirks || !b.quirks).for_each(|(b, i)| blocks[b.select].push(i));
    // Those whose matches rules in them ask for.
    let mut asked = vec![false; rules.selects.len()];
    rules.selects.iter().filter_map(|s| s.parent).for_each(|p| asked[p] = true);
    let mut sets = vec![None; rules.selects.len()];
    let mut rows = Rows::default();
    for (i, s) in rules.selects.iter().enumerate() {
        let nesting = match s.parent {
            Some(p) => match &sets[p] {
                Some(found) => Some(std::rc::Rc::clone(found)),
                None => continue,
            },
            None => None,
        };
        if blocks[i].is_empty() && !asked[i] || !s.selector.can_match(&seen) {
            continue;
        }
        let mut hits: Vec<(NodeId, Specificity)> = Vec::new();
        let some = s.selector.candidates(&seen);
        let some = some.as_ref().map(|l| (&**l, elements.as_slice(), &mut rows));
        let set = Matcher::new(&s.selector, doc).whole(nesting, some, &mut |n, which| {
            let counts = s.counts.get(which).copied().unwrap_or_default();
            match hits.last_mut() {
                Some(last) if last.0 == n.id() => last.1 = last.1.max(counts),
                _ => hits.push((n.id(), counts)),
            }
        });
        if asked[i] {
            sets[i] = Some(set);
        }
        for (id, counts) in hits {
            let m = found.entry(id).or_default();
            m.blocks.extend(blocks[i].iter().map(|b| (*b, counts)));
        }
    }

    let budget = vars::Budget::new();
    let start = Values::start(&cascade.media);
    let mut done: Vec<Arc<Values>> = Vec::with_capacity(elements.len());
    // Elements in alike ones to which the same rules apply are alike.
    #[allow(clippy::type_complexity)]
    let mut alike: HashMap<(usize, Vec<(u32, Specificity)>), Arc<Values>> = HashMap::new();
    let mut of = HashMap::with_capacity(elements.len());
    for (n, parent) in elements {
        let mut m = found.remove(&n.id()).unwrap_or_default();
        m.own = match n.attr("style") {
            Some(text) if n.html_namespace().is_some() => rules::attribute(text),
            _ => Vec::new(),
        };
        if cascade.hints {
            m.hints = hints::of(n);
        }
        let around = parent.map(|p| &done[p]);
        let work = || {
            Arc::new(around.map_or(&start, |p| p).child(&m.applied(rules), parent.is_none(), &cascade.media, &budget))
        };
        let values = if m.own.is_empty() && m.hints.is_empty() {
            let key = (around.map_or(0, |p| Arc::as_ptr(p) as usize), m.blocks.clone());
            alike.entry(key).or_insert_with(work).clone()
        } else {
            work()
        };
        of.insert(n.id(), (ComputedStyle(values.clone()), Arc::new(m)));
        done.push(values);
    }
    Styles { rules: rules.clone(), of }
}

impl Matched {
    /// The declarations from the weakest to the strongest.
    fn applied<'a>(&'a self, rules: &'a Rules) -> Vec<Applied<'a>> {
        let mut all = Vec::new();
        for (n, counts) in &self.blocks {
            let Some(b) = rules.blocks.get(*n as usize) else { continue };
            let layer = rules.rank(b.layer);
            for (i, d) in b.decls.iter().enumerate() {
                let important = d.source.important && !b.hint;
                let level = match (b.origin, important) {
                    _ if b.hint => 2,
                    (Origin::Browser, false) => 0,
                    (Origin::User, false) => 1,
                    (Origin::Author, false) => 3,
                    (Origin::Author, true) => 5,
                    (Origin::User, true) => 7,
                    (Origin::Browser, true) => 8,
                };
                let rank = Rank {
                    level,
                    layer: match important {
                        _ if b.hint => 0,
                        true => u32::MAX - layer,
                        false => layer,
                    },
                    counts: if b.hint { Specificity::default() } else { *counts },
                    order: (*n, i as u32),
                };
                let normal = match b.origin {
                    _ if b.hint => 2,
                    Origin::Browser => 0,
                    Origin::User => 1,
                    Origin::Author => 3,
                };
                let home = Home { origin: b.origin, place: (level, rank.layer), normal: (normal, layer), style: false };
                all.push(Applied { rank, home, what: What::Decl(d) });
            }
        }
        let rank = |level, i| Rank { level, layer: 0, counts: Specificity::default(), order: (u32::MAX, i) };
        for (i, d) in self.own.iter().enumerate() {
            let level = if d.source.important { 6 } else { 4 };
            let home = Home { origin: Origin::Author, place: (level, 0), normal: (4, 0), style: true };
            all.push(Applied { rank: rank(level, i as u32), home, what: What::Decl(d) });
        }
        for (i, (id, v)) in self.hints.iter().enumerate() {
            let home = Home { origin: Origin::Author, place: (2, 0), normal: (2, 0), style: false };
            all.push(Applied { rank: rank(2, i as u32), home, what: What::Hint(*id, v) });
        }
        all.sort_by_key(|a| a.rank);
        all
    }
}

/// A declaration that applies to an element: see [`Styles::declarations`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AppliedDeclaration {
    /// The property, as it was written: `margin` also where `margin-top` was asked for.
    pub name: String,
    /// The value, as CSS.
    pub value: String,
    /// Whether it is `!important`.
    pub important: bool,
    /// The selectors of its rule. `None` for one of the element's `style` attribute.
    pub selector: Option<String>,
    /// How much the strongest of its selectors that match counts for.
    pub specificity: Specificity,
    /// Whose it is.
    pub origin: Origin,
    /// The name of its layer, with that of the layers around it: `base.buttons`. A layer without a name is `<anonymous>`.
    pub layer: Option<String>,
    /// The sheet's number, from 0, in the order in which they were read, those that others import before them. `None` for the
    /// `style` attribute and for the browser's own.
    pub sheet: Option<usize>,
    /// Where it starts in its sheet or attribute.
    pub pos: Pos,
}

impl Styles {
    /// An element's style. `None` for what is no element, and for what is in a `<template>`.
    pub fn get(&self, node: Node) -> Option<&ComputedStyle> {
        self.by_id(node.id())
    }

    pub(crate) fn by_id(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.of.get(&id).map(|s| &s.0)
    }

    /// How many elements have a style.
    pub fn len(&self) -> usize {
        self.of.len()
    }

    /// Whether no element has.
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The declarations that set a property of an element, or one of a shorthand's, from the strongest to the weakest: the first is the
    /// one that counts, unless its value is `revert` or `revert-layer`. HTML's old attributes are not among them. A
    /// property that is not computed here can be asked for too.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::web::css::{Cascade, Media, StyleSheet};
    ///
    /// let page = Document::parse_html("<p class=note>Hot").unwrap();
    /// let mut cascade = Cascade::new(Media::default());
    /// cascade.add(StyleSheet::parse(".note { margin: 0 }\np { margin-top: 2em; color: red }").unwrap());
    /// let styles = cascade.styles(&page);
    /// let all = styles.declarations(page.query("p").unwrap().unwrap(), "margin-top");
    /// let from: Vec<_> = all.iter().map(|d| (d.selector.as_deref().unwrap(), d.name.as_str(), d.pos.line)).collect();
    /// assert_eq!(from[..2], [(".note", "margin", 1), ("p", "margin-top", 2)]);
    /// assert_eq!(all.len(), 3); // (the last is HTML's own)
    /// ```
    pub fn declarations(&self, node: Node, property: &str) -> Vec<AppliedDeclaration> {
        self.declarations_by_id(node.id(), property)
    }

    pub(crate) fn declarations_by_id(&self, id: NodeId, property: &str) -> Vec<AppliedDeclaration> {
        let Some((style, m)) = self.of.get(&id) else { return Vec::new() };
        let lower = property.to_ascii_lowercase();
        let name = if property.starts_with("--") { property } else { props::real_name(&lower) };
        let own = |id: Id| style.physical(id);
        let wanted: Vec<Id> = props::id(name).map(|i| vec![i]).or_else(|| shorthand::ids(name)).unwrap_or_default();
        let wanted: Vec<Id> = wanted.into_iter().map(own).collect();
        let mut out = Vec::new();
        for a in m.applied(&self.rules).iter().rev() {
            let What::Decl(d) = a.what else { continue };
            let hit = |id: &Id| wanted.contains(&own(*id));
            let sets = match &d.sets {
                Sets::Values(l) => l.iter().any(|v| hit(&v.0)),
                Sets::Wide(_, l) | Sets::Later(l) => l.iter().any(hit),
                Sets::Custom(_) => d.source.name == name,
                Sets::Other => d.source.name.eq_ignore_ascii_case(name),
            };
            let block = self.rules.blocks.get(a.rank.order.0 as usize);
            if !sets || block.is_some_and(|b| b.hint) {
                continue;
            }
            out.push(AppliedDeclaration {
                name: d.source.name.clone(),
                value: d.source.value_text(),
                important: d.source.important,
                selector: block.and_then(|b| self.rules.selects.get(b.select)).map(|s| s.selector.to_string()),
                specificity: a.rank.counts,
                origin: a.home.origin,
                layer: block.and_then(|b| self.rules.layer_name(b.layer)),
                sheet: block.filter(|b| b.origin != Origin::Browser).map(|b| b.sheet),
                pos: d.source.pos,
            });
        }
        out
    }
}

/// The values of an element's properties, computed: lengths in pixels, colours without names, and percentages of what is not known
/// here, such as the width of the box around, as they are. That is what `getComputedStyle()` gives in a browser for
/// an element that is not laid out.
///
/// Known are the properties for text, colours, boxes and their borders, `display`, `position` and flexible boxes:
/// [`ComputedStyle::properties`] has them all. What needs a font is worked out without one: an `ex` and a `ch` are half an
/// `em`, a `cap` is one, and an `lh` where `line-height` is `normal` is 1.2.
#[derive(Clone)]
pub struct ComputedStyle(Arc<Values>);

impl PartialEq for ComputedStyle {
    fn eq(&self, o: &ComputedStyle) -> bool {
        Arc::ptr_eq(&self.0, &o.0) || self.0.all == o.0.all && self.0.vars == o.0.vars
    }
}

impl fmt::Debug for ComputedStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all = ComputedStyle::properties().map(|p| (p, self.get(p).unwrap_or_default()));
        f.debug_map().entries(all).entries(self.custom_properties()).finish()
    }
}

impl ComputedStyle {
    /// The names of all properties that are computed, but those by the direction of text (`margin-inline-start`) and shorthands,
    /// which can be asked for too.
    pub fn properties() -> impl Iterator<Item = &'static str> {
        PROPS.iter().map(|p| p.name)
    }

    /// An id as that of one of [`PROPS`].
    fn physical(&self, id: Id) -> Id {
        let ids = ids();
        props::physical(id, self.0.key(ids.direction) == "rtl", self.0.key(ids.mode))
    }

    fn value(&self, name: &str) -> Option<(Id, &Val)> {
        let lower = name.to_ascii_lowercase();
        let id = self.physical(props::id(props::real_name(&lower))?);
        Some((id, self.0.used(id)))
    }

    /// A property's value as CSS, written as browsers write it: `rgb(255, 0, 0)`, `12px`. A custom property's is as it was
    /// written, with every `var()` put in place. Shorthands can be asked for too, but `background`: one whose parts no single value
    /// can say, such as a `border` with unlike sides, gives an empty string. A `line-height` that is a number comes out in pixels, as browsers have it:
    /// [`ComputedStyle::number`] has the number. `None` for a property that is not known, and a custom one without a value.
    pub fn get(&self, name: &str) -> Option<String> {
        if name.starts_with("--") {
            return self.0.vars.get(name).map(|v| v.text.to_string());
        }
        let mut out = String::new();
        if let Some((id, v)) = self.value(name) {
            if props::prop(id).name == "letter-spacing" && *v == Val::Is(0.0, Unit::Px) {
                return Some("normal".into());
            }
            if let (props::Takes::LineHeight, Val::Is(n, Unit::One)) = (props::prop(id).takes, v) {
                math::Math::Is(math::finite(n * self.0.units.em), Unit::Px).write(&mut out);
                return Some(out);
            }
            compute::write(props::prop(id).takes, v, self.0.color(), &mut out);
            return Some(out);
        }
        let lower = name.to_ascii_lowercase();
        let lower = props::real_name(&lower);
        let sets = shorthand::sets(lower)?;
        let mut parts: Vec<String> = sets.iter().filter_map(|s| self.get(s)).collect();
        if lower == "text-decoration"
            && self.value("text-decoration-color").is_some_and(|v| *v.1 == Val::Color(Paint::Current))
        {
            parts[2].clear();
        }
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        shorthand::write(lower, &parts)
    }

    /// A length in pixels. If there is a percentage in it, it is of `whole`, and there is no answer without that. `None` too
    /// for what is no length: `auto`, a colour, the number that `line-height` can be.
    pub fn px(&self, name: &str, whole: Option<f64>) -> Option<f64> {
        let (id, v) = self.value(name)?;
        let percent = match v {
            Val::Is(_, Unit::Px) => false,
            Val::Is(_, Unit::Percent) => true,
            Val::Math(m, _) => m.has_percent(),
            _ => return None,
        };
        if percent && props::prop(id).takes == props::Takes::Stretch {
            return None;
        }
        let n = number_of(v, &self.0.units, if percent { whole? } else { 0.0 })?;
        let positive = matches!(props::prop(id).takes, props::Takes::Length(_, true, _));
        Some(if positive { math::finite(n).max(0.0) } else { math::finite(n) })
    }

    /// A plain number: `opacity`, `font-weight`, `flex-grow`, `z-index`, and `line-height` where it is one.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.value(name)?.1 {
            Val::Is(n, Unit::One) => Some(*n),
            _ => None,
        }
    }

    /// A colour in sRGB, `currentcolor` looked up: red, green, blue and alpha, 0 to 1. One that sRGB does not have is the nearest
    /// by each of the three.
    pub fn color(&self, name: &str) -> Option<Rgba> {
        match self.value(name)?.1 {
            Val::Color(p) => Some(p.resolve(self.0.color()).rgba()),
            _ => None,
        }
    }

    /// The custom properties that have a value, with their `--`, by name.
    pub fn custom_properties(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.vars.iter().map(|(n, v)| (&**n, &*v.text))
    }

    /// What it says of text, as the text engine's own [`Style`], with every field set but the decorations that are not there.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::text::{FontSize, FontWeight};
    /// use brightkiln::web::css::{Cascade, Media};
    ///
    /// let page = Document::parse_html("<h1>Kiln</h1>").unwrap();
    /// let styles = Cascade::new(Media::default()).styles(&page);
    /// let style = styles.get(page.query("h1").unwrap().unwrap()).unwrap().text_style();
    /// assert_eq!((style.font_size, style.font_weight), (Some(FontSize::Px(32.0)), Some(FontWeight::bold())));
    /// ```
    pub fn text_style(&self) -> Style {
        let px = |n| self.px(n, None).unwrap_or(0.0) as f32;
        let mut s = Style::new();
        if let Some((_, Val::Families(l))) = self.value("font-family") {
            s.font_family = Some(l.to_vec());
        }
        s.font_size = Some(FontSize::Px(px("font-size")));
        s.font_weight = self.number("font-weight").map(|w| FontWeight::Absolute(w as f32));
        s.font_style = Some(match self.value("font-style") {
            Some((_, Val::Key("italic"))) => FontStyle::Italic,
            Some((_, Val::Key("oblique"))) => FontStyle::oblique(),
            Some((_, Val::Is(a, _))) => FontStyle::Oblique((*a as f32).clamp(-90.0, 90.0)),
            _ => FontStyle::Normal,
        });
        if let Some((_, Val::Is(w, _))) = self.value("font-stretch") {
            s.font_stretch = Some(*w as f32);
        }
        s.color = self.color("color");
        s.line_height = Some(match (self.number("line-height"), self.px("line-height", None)) {
            (Some(n), _) => LineHeight::Number(n as f32),
            (_, Some(px)) => LineHeight::Length(Length::Px(px as f32)),
            _ => LineHeight::Normal,
        });
        let em = self.0.units.em;
        s.letter_spacing = Some(Length::Px(self.px("letter-spacing", Some(em)).unwrap_or(0.0) as f32));
        let lines = self.get("text-decoration-line").unwrap_or_default();
        let has = |k| lines.split(' ').any(|l| l == k);
        let line = DecorationLine {
            underline: has("underline"),
            overline: has("overline"),
            line_through: has("line-through"),
        };
        if !line.is_none() {
            s.text_decoration_line = Some(line);
            if let Some((_, Val::Color(p))) = self.value("text-decoration-color") {
                s.text_decoration_color = (*p != Paint::Current).then(|| p.resolve(self.0.color()).rgba());
            }
            s.text_decoration_style = Some(match self.get("text-decoration-style").as_deref() {
                Some("double") => DecorationStyle::Double,
                Some("dotted") => DecorationStyle::Dotted,
                Some("dashed") => DecorationStyle::Dashed,
                Some("wavy") => DecorationStyle::Wavy,
                _ => DecorationStyle::Solid,
            });
            s.text_decoration_thickness = Some(match self.value("text-decoration-thickness") {
                Some((_, Val::Key("from-font"))) => DecorationThickness::FromFont,
                Some((_, v @ (Val::Is(..) | Val::Math(..)))) => {
                    let n = number_of(v, &self.0.units, em).unwrap_or(0.0).max(0.0);
                    DecorationThickness::Length(Length::Px(n as f32))
                }
                _ => DecorationThickness::Auto,
            });
        }
        s
    }
}
