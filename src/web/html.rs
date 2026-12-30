//! Pages and elements made in code.
//!
//! [`el`] starts an [`Element`], which is given attributes, text and more elements, and becomes HTML text or a
//! [`Document`]. A [`Page`] is a whole one, with what every page needs. All text is escaped as it is written, so words from
//! anywhere can go in:
//!
//! ```
//! use brightkiln::web::html::{el, Page};
//!
//! let tools = [("Salt & fire", "/salt/"), ("Clay", "/clay/")];
//! let menu = el("ul").class("menu").children(tools.map(|(name, url)| el("li").child(el("a").attr("href", url).child(name))));
//! assert_eq!(
//!     menu.to_html().unwrap(),
//!     "<ul class=\"menu\"><li><a href=\"/salt/\">Salt &amp; fire</a></li><li><a href=\"/clay/\">Clay</a></li></ul>"
//! );
//!
//! let page = Page::new("Tools").stylesheet("style.css").child(el("h1").child("Tools")).child(menu);
//! assert!(page.to_html().unwrap().starts_with("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">"));
//! ```
//!
//! What cannot be HTML, such as a space in a name or something in a `<br>`, is an error when the element is written, so the
//! calls can be chained. Attributes are the code's own: an address or a script from someone you do not trust is not made
//! safe by being put in one. [Templates](super::template) look at that.
//!
//! HTML does not let every element be in every other: a browser reads a `<div>` in a `<p>` as one after it.
//! [`Document::check_html`] finds such places.

use super::css::{parse_declarations, Block, Declaration, StyleSheet};
use crate::data::{
    holds_raw_text, is_void, DataError, Document, HtmlNamespace, Kind, Node, NodeId, ReadOptions, Value,
};

/// The deepest that elements made in code nest: they are ordinary nested Rust values.
const DEEPEST: usize = 512;

/// An element made in code. See the [module](self).
#[derive(Clone, Debug)]
#[must_use]
pub struct Element {
    space: HtmlNamespace,
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Child>,
    /// How many elements deep it is.
    depth: usize,
    error: Option<DataError>,
}

/// What can be in an [`Element`]: made from an element, a text (`&str`, `String`), or a [`Document`], of which it is a copy.
#[derive(Clone, Debug)]
pub struct Child(Part);

#[derive(Clone, Debug)]
enum Part {
    Element(Box<Element>),
    Text(String),
    Comment(String),
    /// HTML as text, to be read in its place.
    Html(String),
    /// What is in the root of a document, or all of it if that is no array.
    Nodes(Box<Document>),
}

impl From<Element> for Child {
    fn from(e: Element) -> Child {
        Child(Part::Element(Box::new(e)))
    }
}

impl From<&str> for Child {
    fn from(text: &str) -> Child {
        Child(Part::Text(text.to_string()))
    }
}

impl From<String> for Child {
    fn from(text: String) -> Child {
        Child(Part::Text(text))
    }
}

impl From<Document> for Child {
    fn from(nodes: Document) -> Child {
        Child(Part::Nodes(Box::new(nodes)))
    }
}

impl Child {
    /// A comment.
    pub fn comment(text: impl Into<String>) -> Child {
        Child(Part::Comment(text.into()))
    }

    /// Ready-made HTML, read as what is in the element it is put in. It becomes part of the page as it is, scripts and all: only for
    /// HTML that you trust.
    pub fn trusted_html(html: impl Into<String>) -> Child {
        Child(Part::Html(html.into()))
    }
}

/// An HTML element with nothing in it: `el("p")`.
pub fn el(name: &str) -> Element {
    Element::new(HtmlNamespace::Html, name)
}

/// An element of an SVG picture: `svg("circle")`. The picture itself is `svg("svg")`.
pub fn svg(name: &str) -> Element {
    Element::new(HtmlNamespace::Svg, name)
}

impl Element {
    /// An element of any of HTML's languages, with nothing in it. [`el`] is shorter.
    pub fn new(space: HtmlNamespace, name: &str) -> Element {
        let (attrs, children) = (Vec::new(), Vec::new());
        Element { space, name: name.to_string(), attrs, children, depth: 1, error: None }
    }

    fn fail(&mut self, e: DataError) {
        self.error.get_or_insert(e);
    }

    /// Sets an attribute. The value is anything that can be shown as text, a number too.
    pub fn attr(mut self, name: &str, value: impl ToString) -> Element {
        let value = value.to_string();
        match self.attrs.iter_mut().find(|a| a.0 == name) {
            Some(a) => a.1 = value,
            None => self.attrs.push((name.to_string(), value)),
        }
        self
    }

    /// An attribute that is there or not, such as `disabled`.
    pub fn flag(mut self, name: &str, on: bool) -> Element {
        if on {
            return self.attr(name, "");
        }
        self.attrs.retain(|a| a.0 != name);
        self
    }

    /// Sets the `id`.
    pub fn id(self, id: &str) -> Element {
        self.attr("id", id)
    }

    /// Adds classes, separated by spaces, that the element does not have yet.
    pub fn class(self, classes: &str) -> Element {
        let mut all = self.get("class").unwrap_or("").to_string();
        add_words(&mut all, classes);
        if all.is_empty() {
            return self;
        }
        self.attr("class", all)
    }

    /// Sets a CSS property in the element's `style`. The value is one value and no more ([`Declaration::new`]).
    pub fn style(mut self, property: &str, value: &str) -> Element {
        match with_style(self.get("style").unwrap_or(""), property, value) {
            Ok(style) => self.attr("style", style),
            Err(e) => {
                self.fail(e);
                self
            }
        }
    }

    /// An attribute's value.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str())
    }

    /// Adds an element, a text or a document at the end of what is in it.
    pub fn child(mut self, child: impl Into<Child>) -> Element {
        self.push(child);
        self
    }

    /// Adds each of a list, or what an `Option` has.
    pub fn children<C: Into<Child>>(mut self, children: impl IntoIterator<Item = C>) -> Element {
        for c in children {
            self.push(c);
        }
        self
    }

    /// [`Element::child`] on an element that is kept, for loops.
    pub fn push(&mut self, child: impl Into<Child>) {
        let mut child = child.into();
        if let Part::Element(e) = &mut child.0 {
            if let Some(e) = e.error.take() {
                self.fail(e);
            }
            if e.depth >= DEEPEST {
                self.fail(DataError::plain(format!("elements made in code cannot nest more than {DEEPEST} deep")));
                return;
            }
            self.depth = self.depth.max(e.depth + 1);
        }
        self.children.push(child);
    }

    /// The element as a document, whose root is an array with the element in it.
    pub fn to_document(&self) -> Result<Document, DataError> {
        let mut doc = Document::new();
        let root = doc.root();
        doc.set(root, Value::Array(Vec::new()))?;
        self.add_to(&mut doc, root)?;
        Ok(doc)
    }

    /// The element as HTML.
    pub fn to_html(&self) -> Result<String, DataError> {
        let doc = self.to_document()?;
        doc.to_html_exact(doc.root())
    }

    /// Adds it at the end of an element or array of a document.
    ///
    /// ```
    /// use brightkiln::{data::Document, web::html::el};
    ///
    /// let mut page = Document::parse_html("<p>One").unwrap();
    /// let body = page.query("body").unwrap().unwrap().id();
    /// el("p").child("Two").add_to(&mut page, body).unwrap();
    /// assert_eq!(page.inner_html(body).unwrap(), "<p>One</p><p>Two</p>");
    /// ```
    pub fn add_to(&self, doc: &mut Document, parent: NodeId) -> Result<NodeId, DataError> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        let top = self.open(doc, parent)?;
        match self.fill(doc, top) {
            Ok(()) => Ok(top),
            Err(e) => {
                doc.remove(top)?;
                Err(e)
            }
        }
    }

    /// Puts in what is in it.
    fn fill(&self, doc: &mut Document, top: NodeId) -> Result<(), DataError> {
        // (texts side by side are one, as reading gives it)
        let mut text = String::new();
        let mut stack = vec![(self, top, self.children.iter())];
        while let Some((e, id, rest)) = stack.last_mut() {
            let (e, id) = (*e, *id);
            let Some(child) = rest.next() else {
                flush(doc, id, &mut text)?;
                check_raw(doc, e, id)?;
                stack.pop();
                continue;
            };
            if e.space == HtmlNamespace::Html && is_void(&e.name) {
                return Err(DataError::plain(format!("nothing can be in a <{}>", e.name)));
            }
            match &child.0 {
                Part::Element(c) => {
                    flush(doc, id, &mut text)?;
                    stack.push((c, c.open(doc, id)?, c.children.iter()));
                }
                Part::Text(t) => text.push_str(t),
                Part::Comment(t) => {
                    check_comment(t)?;
                    flush(doc, id, &mut text)?;
                    doc.push(id, Value::Comment(t.clone()))?;
                }
                Part::Html(t) => {
                    let context = context(e.space, &e.name);
                    add_nodes(
                        doc,
                        id,
                        &mut text,
                        &Document::read_html_fragment(t, &context, &ReadOptions::default())?,
                    )?;
                }
                Part::Nodes(nodes) => add_nodes(doc, id, &mut text, nodes)?,
            }
        }
        Ok(())
    }

    fn open(&self, doc: &mut Document, parent: NodeId) -> Result<NodeId, DataError> {
        doc.push(
            parent,
            Value::HtmlElement {
                namespace: self.space,
                name: self.name.clone(),
                attrs: self.attrs.clone(),
                children: Vec::new(),
            },
        )
    }
}

/// Adds something at the end of an element, or of a document's root array, that is there already. Gives the first node that was added, if
/// any was. If it fails, nothing changes.
pub(crate) fn add_child(doc: &mut Document, parent: NodeId, child: Child) -> Result<Option<NodeId>, DataError> {
    let n = doc.node(parent).ok_or_else(|| DataError::plain("there is no such node"))?;
    let place = match (n.kind(), n.html_namespace(), n.name()) {
        (Kind::Array, ..) => el("div"),
        (Kind::Element, Some(space), Some(name)) => Element::new(space, name),
        (kind, ..) => return Err(DataError::plain(format!("nothing can be added to {}", kind.name()))),
    };
    let before = n.len();
    let done = place.child(child).fill(doc, parent);
    if done.is_err() {
        while let Some(last) = doc.node(parent).filter(|n| n.len() > before).and_then(|n| n.at(before)) {
            let last = last.id();
            doc.remove(last)?;
        }
    }
    done.map(|()| doc.node(parent).and_then(|n| n.at(before)).map(|n| n.id()))
}

/// The language and name of an element as it is written here: `p`, `svg circle`, `math mi`.
pub(crate) fn split_name(name: &str) -> (HtmlNamespace, &str) {
    match name.split_once(' ') {
        Some(("svg", name)) => (HtmlNamespace::Svg, name),
        Some(("math", name)) => (HtmlNamespace::MathMl, name),
        _ => (HtmlNamespace::Html, name),
    }
}

/// An element's name as [`Document::read_html_fragment`] takes it.
pub(super) fn context(space: HtmlNamespace, name: &str) -> String {
    match space {
        HtmlNamespace::Html => name.to_string(),
        HtmlNamespace::Svg => format!("svg {name}"),
        HtmlNamespace::MathMl => format!("math {name}"),
    }
}

fn flush(doc: &mut Document, id: NodeId, text: &mut String) -> Result<(), DataError> {
    if !text.is_empty() {
        doc.push(id, std::mem::take(text))?;
    }
    Ok(())
}

fn add_nodes(doc: &mut Document, id: NodeId, text: &mut String, nodes: &Document) -> Result<(), DataError> {
    let Some(root) = nodes.node(nodes.root()) else { return Ok(()) };
    let mut add = |n: Node| match (n.kind(), n.as_str()) {
        (_, Some(t)) => {
            text.push_str(t);
            Ok(())
        }
        (Kind::Element | Kind::Comment | Kind::Instruction, _) => {
            flush(doc, id, text)?;
            doc.push_copy(id, nodes, n.id()).map(|_| ())
        }
        (Kind::Doctype, _) => Err(DataError::plain("a whole page cannot be in an element")),
        (kind, _) => Err(DataError::plain(format!("{} cannot be in an element", kind.name()))),
    };
    match root.kind() {
        Kind::Array => root.items().try_for_each(add),
        _ => add(root),
    }
}

/// A text that would end the comment it is in.
fn check_comment(text: &str) -> Result<(), DataError> {
    let bad = text.starts_with('>')
        || text.starts_with("->")
        || text.contains("<!--")
        || text.contains("-->")
        || text.contains("--!>")
        || text.ends_with("<!-");
    match bad {
        true => Err(DataError::plain("a comment cannot have a comment's end in it")),
        false => Ok(()),
    }
}

/// Where HTML has no escapes, as in a `<script>`: there is only text, and `</script` would end it.
fn check_raw(doc: &Document, e: &Element, id: NodeId) -> Result<(), DataError> {
    let name = e.name.as_str();
    if e.space != HtmlNamespace::Html || !holds_raw_text(name) {
        return Ok(());
    }
    let Some(n) = doc.node(id).filter(|n| !n.is_empty()) else { return Ok(()) };
    if name == "plaintext" {
        return Err(DataError::plain("a <plaintext> has no end"));
    }
    let text = match (n.len(), n.at(0).and_then(|t| t.as_str())) {
        (1, Some(text)) => text,
        _ => return Err(DataError::plain(format!("there can be only text in a <{name}>"))),
    };
    let ends =
        |i: usize| text.as_bytes()[i + 2..].get(..name.len()).is_some_and(|w| w.eq_ignore_ascii_case(name.as_bytes()));
    // (after `<!--`, a script's end is somewhere else)
    let hidden = name == "script" && text.contains("<!--");
    if hidden || text.match_indices("</").any(|(i, _)| ends(i)) {
        let what = if hidden { "<!--".to_string() } else { format!("</{name}") };
        return Err(DataError::plain(format!(
            "the text of a <{name}> cannot have '{what}' in it: HTML has no escape for it"
        )));
    }
    Ok(())
}

fn add_words(all: &mut String, words: &str) {
    for w in words.split_ascii_whitespace() {
        if !all.split_ascii_whitespace().any(|x| x == w) {
            if !all.is_empty() && !all.ends_with(|c: char| c.is_ascii_whitespace()) {
                all.push(' ');
            }
            all.push_str(w);
        }
    }
}

/// A `style` attribute with a property set in it.
fn with_style(style: &str, property: &str, value: &str) -> Result<String, DataError> {
    let mut block = Block { items: parse_declarations(style)?, ..Block::default() };
    block.set(property, value)?;
    Ok(style_text(&block))
}

fn style_text(block: &Block) -> String {
    let items = block.items.iter();
    items
        .map(|i| match i {
            super::css::Item::Declaration(d) => d.to_string(),
            super::css::Item::Rule(r) => r.to_string(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// A whole page made in code: `<!DOCTYPE html>`, a `<head>` that says it is in UTF-8 and fits a phone's screen, and a `<body>`.
///
/// ```
/// use brightkiln::web::css::{Rule, StyleSheet};
/// use brightkiln::web::html::{el, Page};
///
/// let mut sheet = StyleSheet::new();
/// sheet.push(Rule::style("h1", &[("color", "orange")]).unwrap());
/// let page = Page::new("Kiln").lang("en-GB").description("Pots & plates").style_sheet(&sheet).child(el("h1").child("Kiln"));
/// assert_eq!(
///     page.to_html().unwrap(),
///     "<!DOCTYPE html><html lang=\"en-GB\"><head><meta charset=\"utf-8\">\
///      <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Kiln</title>\
///      <meta name=\"description\" content=\"Pots &amp; plates\"><style>h1 {\n  color: orange;\n}\n</style></head>\
///      <body><h1>Kiln</h1></body></html>"
/// );
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct Page {
    lang: String,
    head: Element,
    body: Element,
}

impl Page {
    /// A page with a title, in English (`lang="en"`) until [`Page::lang`] says otherwise.
    pub fn new(title: &str) -> Page {
        let head = el("head")
            .child(el("meta").attr("charset", "utf-8"))
            .child(el("meta").attr("name", "viewport").attr("content", "width=device-width, initial-scale=1"))
            .child(el("title").child(title));
        Page { lang: "en".to_string(), head, body: el("body") }
    }

    /// The language the page is in, such as `de` or `pt-BR`.
    pub fn lang(mut self, lang: &str) -> Page {
        self.lang = lang.to_string();
        self
    }

    /// What the page is about, which search engines show.
    pub fn description(self, text: &str) -> Page {
        self.head(el("meta").attr("name", "description").attr("content", text))
    }

    /// A link to a style sheet.
    pub fn stylesheet(self, href: &str) -> Page {
        self.head(el("link").attr("rel", "stylesheet").attr("href", href))
    }

    /// A style sheet in the page itself.
    pub fn style_sheet(self, sheet: &StyleSheet) -> Page {
        self.head(el("style").child(sheet.to_style_text()))
    }

    /// A script that runs once the page is read (`defer`).
    pub fn script(self, src: &str) -> Page {
        self.head(el("script").attr("src", src).flag("defer", true))
    }

    /// Adds something at the end of the `<head>`.
    pub fn head(mut self, child: impl Into<Child>) -> Page {
        self.head.push(child);
        self
    }

    /// Sets an attribute of the `<body>`.
    pub fn body_attr(mut self, name: &str, value: impl ToString) -> Page {
        self.body = self.body.attr(name, value);
        self
    }

    /// Adds something at the end of the `<body>`.
    pub fn child(mut self, child: impl Into<Child>) -> Page {
        self.body.push(child);
        self
    }

    /// Adds each of a list at the end of the `<body>`.
    pub fn children<C: Into<Child>>(mut self, children: impl IntoIterator<Item = C>) -> Page {
        self.body = self.body.children(children);
        self
    }

    /// The page as a document, as [`Document::parse_html`] gives one.
    pub fn to_document(&self) -> Result<Document, DataError> {
        let mut doc = Document::new();
        let root = doc.root();
        doc.set(root, Value::Array(vec![Value::Doctype("html".to_string())]))?;
        let html = el("html").attr("lang", &self.lang).add_to(&mut doc, root)?;
        self.head.add_to(&mut doc, html)?;
        self.body.add_to(&mut doc, html)?;
        Ok(doc)
    }

    /// The page as HTML.
    pub fn to_html(&self) -> Result<String, DataError> {
        let doc = self.to_document()?;
        doc.to_html_exact(doc.root())
    }
}

/// Changing a page's elements.
impl Document {
    fn attr_of(&self, elem: NodeId, name: &str) -> Result<String, DataError> {
        match self.node(elem) {
            Some(n) if n.kind() == Kind::Element => Ok(n.attr(name).unwrap_or("").to_string()),
            _ => Err(DataError::plain("that node is not an element")),
        }
    }

    /// Adds classes, separated by spaces, that the element does not have yet.
    ///
    /// ```
    /// use brightkiln::data::Document;
    ///
    /// let mut page = Document::parse_html("<p class='a b'>").unwrap();
    /// let p = page.query("p").unwrap().unwrap().id();
    /// page.add_class(p, "b c").unwrap();
    /// page.remove_class(p, "a").unwrap();
    /// assert_eq!(page.node(p).unwrap().attr("class"), Some("b c"));
    /// assert!(page.node(p).unwrap().has_class("c"));
    /// ```
    pub fn add_class(&mut self, elem: NodeId, classes: &str) -> Result<(), DataError> {
        let before = self.attr_of(elem, "class")?;
        let mut all = before.clone();
        add_words(&mut all, classes);
        if all != before {
            self.set_attr(elem, "class", &all)?;
        }
        Ok(())
    }

    /// Takes classes, separated by spaces, away from an element.
    pub fn remove_class(&mut self, elem: NodeId, classes: &str) -> Result<(), DataError> {
        let before = self.attr_of(elem, "class")?;
        let gone = |w: &&str| !classes.split_ascii_whitespace().any(|x| x == *w);
        let left: Vec<&str> = before.split_ascii_whitespace().filter(gone).collect();
        if left.len() == before.split_ascii_whitespace().count() {
            return Ok(());
        }
        match left.is_empty() {
            true => self.remove_attr(elem, "class").map(|_| ()),
            false => self.set_attr(elem, "class", &left.join(" ")),
        }
    }

    /// Sets a CSS property in an element's `style`. The value is one value and no more ([`Declaration::new`]).
    ///
    /// ```
    /// use brightkiln::data::Document;
    ///
    /// let mut page = Document::parse_html("<p style='color: red; top: 0'>").unwrap();
    /// let p = page.query("p").unwrap().unwrap().id();
    /// page.set_style(p, "color", "blue").unwrap();
    /// assert_eq!(page.node(p).unwrap().attr("style"), Some("color: blue; top: 0"));
    /// page.remove_style(p, "top").unwrap();
    /// assert_eq!(page.node(p).unwrap().style("color").unwrap().value_text(), "blue");
    /// ```
    pub fn set_style(&mut self, elem: NodeId, property: &str, value: &str) -> Result<(), DataError> {
        let style = with_style(&self.attr_of(elem, "style")?, property, value)?;
        self.set_attr(elem, "style", &style)
    }

    /// Takes a CSS property out of an element's `style`. Gives whether it was there.
    pub fn remove_style(&mut self, elem: NodeId, property: &str) -> Result<bool, DataError> {
        let mut block = Block { items: parse_declarations(&self.attr_of(elem, "style")?)?, ..Block::default() };
        if !block.remove(property) {
            return Ok(false);
        }
        match block.items.is_empty() {
            true => self.remove_attr(elem, "style").map(|_| ())?,
            false => self.set_attr(elem, "style", &style_text(&block))?,
        }
        Ok(true)
    }

    /// Checks that a page, or a part of one, made in code is read by browsers as the same tree. HTML has rules for what can be
    /// where, and text cannot say it all: a `<div>` in a `<p>`, a link in a link, a `<tr>` outside a table. The error names the
    /// element that comes out otherwise. A tree that [`Document::parse_html`] gave is nearly always fine.
    ///
    /// ```
    /// use brightkiln::web::html::el;
    ///
    /// let good = el("div").child(el("p").child("One")).to_document().unwrap();
    /// assert!(good.check_html(good.root()).is_ok());
    /// let bad = el("p").child("One").child(el("div")).to_document().unwrap();
    /// let e = bad.check_html(bad.root()).unwrap_err();
    /// assert_eq!(e.message, "p > div: browsers read this as another tree");
    /// ```
    pub fn check_html(&self, id: NodeId) -> Result<(), DataError> {
        let mut made = Document::new();
        made.graft(made.root(), self, id)?;
        let text = made.to_html_exact(made.root())?;
        let page = |n: &Node| n.kind() == Kind::Doctype || (n.kind() == Kind::Element && n.name() == Some("html"));
        let root = made.node(made.root());
        let whole = root.is_some_and(|n| page(&n) || (n.kind() == Kind::Array && n.items().any(|c| page(&c))));
        let opts = ReadOptions::default();
        let read = match whole {
            true => Document::parse_html(&text)?,
            false => Document::read_html_fragment(&text, &self.context_of(id), &opts)?,
        };
        // (a page's body is read with an empty head before it)
        let half = root.and_then(|n| n.name()).filter(|n| matches!(*n, "head" | "body"));
        let same = half.and_then(|name| read.node(read.root())?.items().find(|n| n.name() == Some(name)));
        let read = Flat::of(&read, same.map_or(read.root(), |n| n.id()));
        let made = Flat::of(&made, made.root());
        match made.difference(&read) {
            None => Ok(()),
            Some(path) => Err(DataError::plain(format!("{path}: browsers read this as another tree"))),
        }
    }

    /// The element that a node is in, for reading what is in it. If there is none, any that lets it be there.
    fn context_of(&self, id: NodeId) -> String {
        const PARTS: [&str; 9] = ["tr", "td", "th", "tbody", "thead", "tfoot", "caption", "col", "colgroup"];
        let Some(n) = self.node(id) else { return "div".to_string() };
        let parent = n.parent().filter(|p| p.kind() == Kind::Element);
        if let Some(found) = parent.and_then(|p| Some(context(p.html_namespace()?, p.name()?))) {
            return found;
        }
        if n.kind() == Kind::Element && matches!(n.name(), Some("head" | "body")) {
            return "html".to_string();
        }
        let part = |n: &Node| n.kind() == Kind::Element && n.name().is_some_and(|n| PARTS.contains(&n));
        let part = part(&n) || (n.kind() == Kind::Array && n.items().any(|c| part(&c)));
        if part { "template" } else { "div" }.to_string()
    }
}

impl Node<'_> {
    /// Whether an element has a class.
    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class").is_some_and(|all| all.split_ascii_whitespace().any(|w| w == class))
    }

    /// A CSS property in the element's own `style`: the declaration that counts. What style sheets say of it is not looked at.
    pub fn style(&self, property: &str) -> Option<Declaration> {
        let items = parse_declarations(self.attr("style")?).ok()?;
        Block { items, ..Block::default() }.get(property).cloned()
    }
}

/// A tree as a list, to be compared with another.
struct Flat {
    /// How deep each thing is, an element's name if it is one, and what it is.
    list: Vec<(usize, String, String)>,
}

impl Flat {
    fn of(doc: &Document, root: NodeId) -> Flat {
        let mut list: Vec<(usize, String, String)> = Vec::new();
        let mut stack: Vec<(usize, Node)> = doc.node(root).map(|n| (0, n)).into_iter().collect();
        while let Some((depth, n)) = stack.pop() {
            let depth = match n.kind() {
                Kind::Array => depth,
                Kind::Element => {
                    let mut what = format!("{:?}", n.html_namespace());
                    for (name, value) in n.attrs() {
                        what.push_str(&format!(" {name}={value:?}"));
                    }
                    list.push((depth, n.name().unwrap_or("").to_string(), what));
                    depth + 1
                }
                Kind::Null => continue,
                Kind::Comment | Kind::CData | Kind::Doctype | Kind::Instruction => {
                    list.push((depth, String::new(), format!("{:?}", n.to_value())));
                    continue;
                }
                _ => {
                    let text = n.document().to_html(n.id(), &Default::default()).unwrap_or_default();
                    match list.last_mut() {
                        _ if text.is_empty() => {}
                        Some((d, name, before)) if *d == depth && name.is_empty() && before.starts_with('t') => {
                            before.push_str(&text);
                        }
                        _ => list.push((depth, String::new(), format!("t{text}"))),
                    }
                    continue;
                }
            };
            let at = stack.len();
            stack.extend(n.items().map(|c| (depth, c)));
            stack[at..].reverse();
        }
        Flat { list }
    }

    /// The path to the first thing that is not the same in both.
    fn difference(&self, other: &Flat) -> Option<String> {
        let same = self.list.iter().zip(&other.list).take_while(|(a, b)| a == b).count();
        if same == self.list.len() && same == other.list.len() {
            return None;
        }
        let at = same.min(self.list.len().checked_sub(1)?);
        let mut path = Vec::new();
        let mut depth = usize::MAX;
        for (d, name, _) in self.list[..=at].iter().rev() {
            if *d < depth {
                path.push(if name.is_empty() { "(text)" } else { name.as_str() });
                depth = *d;
            }
        }
        path.reverse();
        Some(path.join(" > "))
    }
}
