//! HTML from people you do not trust, cleaned: a comment, a message, a description that a page is to show.
//!
//! ```
//! use brightkiln::web::sanitize::Sanitizer;
//!
//! let text = "Hi <b onclick='steal()'>you</b><script>steal()</script> <a href='javascript:steal()'>look</a>";
//! assert_eq!(Sanitizer::new().clean(text).unwrap(), "Hi <b>you</b> <a>look</a>");
//! ```
//!
//! A [`Sanitizer`] keeps the elements and attributes on its list, and nothing else. The list it starts with is that of the HTML
//! Standard's own sanitizer: text, headings, lists, tables, links, formulas and simple SVG, but no pictures, forms, styles, classes or
//! ids. It can be made longer and shorter:
//!
//! ```
//! use brightkiln::web::sanitize::Sanitizer;
//!
//! let posts = Sanitizer::new()
//!     .allow_element("img", &["src", "alt", "width", "height"])
//!     .allow_styles(&["color", "text-align"])
//!     .remove_element("h1")
//!     .link_rel("nofollow ugc");
//! posts.check().unwrap();
//! let text = "<h1>Me</h1><p style='color: red; position: fixed'><img src=/a.png onerror=x> <a href='https://a.org'>a</a>";
//! assert_eq!(
//!     posts.clean(text).unwrap(),
//!     "<p style=\"color: red\"><img src=\"/a.png\"> <a href=\"https://a.org\" rel=\"nofollow ugc\">a</a></p>"
//! );
//! ```
//!
//! Some things are never on the list, as nobody can say what they do: scripts, `<iframe>`, `<object>`, `<style>`, `on...` attributes,
//! `javascript:` addresses and a few others. To ask for one is an error ([`Sanitizer::check`]).
//!
//! An element that is not on the list goes with all that is in it. [`Sanitizer::keep_text`] keeps what is in it, but not of a script and
//! the like.
//!
//! # Where what it gives is safe
//!
//! In a page, as what is in an element such as a `<div>`: `bk-html` in a [template](super::template),
//! [`Child::trusted_html`](super::html::Child::trusted_html), [`Document::set_inner_html`]. Not in an attribute, nor in a `<script>` or
//! `<style>`. Clean it when it is shown, and change nothing in the text after that: a change can make it something else. It is still
//! someone else's text: it can say what it likes and link to where it likes.
//!
//! HTML can come out differently when it is written and read again, which attacks on sanitizers use. So what is cleaned is read
//! again as a browser would, until there is nothing in it to take out.

use std::collections::{BTreeMap, BTreeSet};

use super::address::{addresses, check_address, is_address, runs};
use super::css::{parse_components, parse_declarations, Component, ComponentKind, Item, Token};
use super::formula::is_own;
use super::html::context;
use super::url::Url;
use crate::data::{
    holds_raw_text, DataError, Document, HtmlNamespace, Kind, Limits, Node, NodeId, Pos, ReadOptions, Value,
};

/// How often a text is read again. Hostile text needs two or three.
const ROUNDS: usize = 8;

/// The HTML Standard's "built-in safe default configuration": elements with attributes of their own...
#[rustfmt::skip]
const ELEMENTS: &[(&str, &str)] = &[
    ("html head title body article section nav aside h1 h2 h3 h4 h5 h6 hgroup header footer address p hr pre ul menu dl dt dd", ""),
    ("figure figcaption main search div em strong small s cite q dfn abbr ruby rt rp code var samp kbd sub sup i b u mark bdi", ""),
    ("bdo span br wbr table caption tbody thead tfoot tr", ""),
    ("blockquote", "cite"),
    ("ol", "reversed start type"),
    ("li data", "value"),
    ("a", "href hreflang type"),
    ("time", "datetime"),
    ("ins del", "cite datetime"),
    ("colgroup col", "span"),
    ("td", "colspan headers rowspan"),
    ("th", "abbr colspan headers rowspan scope"),
];
#[rustfmt::skip]
const MATH: &[(&str, &str)] = &[
    ("math merror mfrac mi mmultiscripts mn mphantom mprescripts mroot mrow ms msqrt mstyle msub msubsup msup mtable mtext mtr", ""),
    ("semantics", ""),
    ("a", "href hreflang type"),
    ("mo", "fence form largeop lspace maxsize minsize movablelimits rspace separator stretchy symmetric"),
    ("mover", "accent"),
    ("mpadded", "depth height lspace voffset width"),
    ("mspace", "depth height width"),
    ("mtd", "columnspan rowspan"),
    ("munder", "accentunder"),
    ("munderover", "accent accentunder"),
];
#[rustfmt::skip]
const SVG: &[(&str, &str)] = &[
    ("defs desc g metadata title", ""),
    ("a", "href hreflang type"),
    ("circle", "cx cy pathLength r"),
    ("ellipse", "cx cy pathLength rx ry"),
    ("foreignObject", "height width x y"),
    ("line", "pathLength x1 x2 y1 y2"),
    ("marker", "markerHeight markerUnits markerWidth orient preserveAspectRatio refX refY viewBox"),
    ("path", "d pathLength"),
    ("polygon polyline", "pathLength points"),
    ("rect", "height pathLength rx ry width x y"),
    ("svg", "height preserveAspectRatio viewBox width x y"),
    ("text tspan", "dx dy lengthAdjust rotate textLength x y"),
    ("textPath", "lengthAdjust method path side spacing startOffset textLength"),
];
/// ... and those that every element can have.
const ATTRIBUTES: &str = "dir lang title alignment-baseline baseline-shift clip-path clip-rule color color-interpolation \
    cursor direction display displaystyle dominant-baseline fill fill-opacity fill-rule font-family font-size font-size-adjust \
    font-stretch font-style font-variant font-weight letter-spacing marker-end marker-mid marker-start mathbackground mathcolor \
    mathsize opacity paint-order pointer-events scriptlevel shape-rendering stop-color stop-opacity stroke stroke-dasharray \
    stroke-dashoffset stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width text-anchor text-decoration \
    text-overflow text-rendering transform transform-origin unicode-bidi vector-effect visibility white-space word-spacing \
    writing-mode";

/// Elements that nobody gets, by name in any of HTML's languages: they run something, change the page around them, or are
/// read in ways that depend on more than the text.
const NEVER: [&str; 17] = [
    "script",
    "style",
    "base",
    "link",
    "meta",
    "iframe",
    "frame",
    "frameset",
    "object",
    "embed",
    "applet",
    "portal",
    "fencedframe",
    "noscript",
    "use",
    "handler",
    "listener",
];

/// Elements whose text is not meant to be read as a part of what is around them.
const SILENT: [&str; 5] = ["title", "audio", "video", "canvas", "datalist"];

/// CSS functions that only work something out.
const FUNCTIONS: [&str; 18] = [
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "color",
    "color-mix",
    "light-dark",
    "calc",
    "min",
    "max",
    "clamp",
    "abs",
    "round",
];

/// What a [`Sanitizer`] took out.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Removed {
    /// What it was.
    pub kind: RemovedKind,
    /// The element's name, `svg` or `math` and a space before it if it is one of theirs; for an attribute that of the element it was on.
    pub element: String,
    /// The attribute's name, or empty.
    pub attribute: String,
    /// Where it was.
    pub pos: Pos,
}

/// What kind of thing a [`Removed`] was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RemovedKind {
    /// An element with all that was in it.
    Element,
    /// An element, but not what was in it.
    Tags,
    /// An attribute that is not on the list.
    Attribute,
    /// An attribute that is on the list, for its value: an address, some CSS.
    Value,
    /// A comment, an instruction or a DOCTYPE.
    Comment,
}

/// What [`Sanitizer::clean_report`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Cleaned {
    /// The text that is safe to show.
    pub html: String,
    /// What was taken out, in the text's order: the first 1,000 things.
    pub removed: Vec<Removed>,
}

/// The most that a report lists.
const MOST: usize = 1000;

/// Cleans HTML from people you do not trust. See the [module](self).
#[derive(Clone, Debug)]
#[must_use]
pub struct Sanitizer {
    /// By [`context`]'s names, in small letters as all names here.
    elements: BTreeMap<String, BTreeSet<String>>,
    /// Those that only their contents are kept of.
    bare: BTreeSet<String>,
    attributes: BTreeSet<String>,
    schemes: Vec<String>,
    styles: BTreeSet<String>,
    relative: bool,
    comments: bool,
    data: bool,
    keep_text: bool,
    rel: Option<String>,
    /// Keeps what formulas need on MathML's elements.
    formulas: bool,
    limits: Limits,
    error: Option<DataError>,
}

impl Default for Sanitizer {
    fn default() -> Sanitizer {
        Sanitizer::new()
    }
}

fn plain(message: impl Into<String>) -> DataError {
    DataError::plain(message)
}

/// `svg circle` as a language and a name.
fn split(name: &str) -> (HtmlNamespace, &str) {
    match name.split_once(' ') {
        Some(("svg", n)) => (HtmlNamespace::Svg, n),
        Some(("math", n)) => (HtmlNamespace::MathMl, n),
        _ => (HtmlNamespace::Html, name),
    }
}

/// Whether an element is never kept.
fn never(space: HtmlNamespace, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match space {
        // (`script` in MathML means nothing yet)
        HtmlNamespace::Html => (name != "use" && NEVER.contains(&name.as_str())) || holds_raw_text(&name),
        _ => NEVER.contains(&name.as_str()),
    }
}

impl Sanitizer {
    /// One with the list of the HTML Standard's sanitizer, that keeps addresses of the page's own site and those with `http`, `https`
    /// and `mailto`.
    pub fn new() -> Sanitizer {
        let mut s = Sanitizer::nothing();
        let lists = [(HtmlNamespace::Html, ELEMENTS), (HtmlNamespace::MathMl, MATH), (HtmlNamespace::Svg, SVG)];
        for (space, list) in lists {
            for (names, attrs) in list {
                for name in names.split(' ') {
                    let attrs = attrs.split_ascii_whitespace().map(str::to_ascii_lowercase).collect();
                    s.elements.insert(context(space, name).to_ascii_lowercase(), attrs);
                }
            }
        }
        s.attributes = ATTRIBUTES.split_ascii_whitespace().map(String::from).collect();
        s
    }

    /// One with an empty list, that keeps only text.
    ///
    /// ```
    /// use brightkiln::web::sanitize::Sanitizer;
    ///
    /// assert_eq!(Sanitizer::nothing().keep_text(true).clean("<p>a <b>b</b> &lt; c").unwrap(), "a b &lt; c");
    /// ```
    pub fn nothing() -> Sanitizer {
        Sanitizer {
            elements: BTreeMap::new(),
            bare: BTreeSet::new(),
            attributes: BTreeSet::new(),
            schemes: ["http", "https", "mailto"].map(String::from).to_vec(),
            styles: BTreeSet::new(),
            relative: true,
            comments: false,
            data: false,
            keep_text: false,
            rel: None,
            formulas: false,
            limits: Limits::default(),
            error: None,
        }
    }

    fn fail(&mut self, message: String) {
        self.error.get_or_insert_with(|| plain(message));
    }

    /// Says whether everything asked for can be had. If not, cleaning gives the same error, the first there was.
    ///
    /// ```
    /// use brightkiln::web::sanitize::Sanitizer;
    ///
    /// let e = Sanitizer::new().allow_element("iframe", &["src"]).check().unwrap_err();
    /// assert_eq!(e.message, "a sanitizer never keeps <iframe>");
    /// assert!(Sanitizer::new().allow_attributes(&["onclick"]).check().is_err());
    /// assert!(Sanitizer::new().allow_scheme("javascript").check().is_err());
    /// ```
    pub fn check(&self) -> Result<(), DataError> {
        self.error.clone().map_or(Ok(()), Err)
    }

    /// Whether elements with that name are kept: `p`, `svg circle`.
    pub fn allows(&self, element: &str) -> bool {
        self.elements.contains_key(&element.to_ascii_lowercase())
    }

    fn check_attribute(&mut self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        let why = match lower.as_str() {
            "" => "an attribute needs a name",
            "style" => "a sanitizer keeps 'style' for the properties given to 'allow_styles'",
            "srcdoc" | "http-equiv" | "ping" | "attributionsrc" | "is" | "shadowrootmode" => "",
            _ if runs(&lower) || lower.starts_with("xmlns") => "",
            _ => return true,
        };
        let never = format!("a sanitizer never keeps the attribute '{name}'");
        self.fail(if why.is_empty() { never } else { why.to_string() });
        false
    }

    /// Keeps elements with that name, and these attributes on them. Those of SVG and MathML are written `svg image`, `math mi`. Capitals and
    /// small letters are the same in all names.
    /// If it keeps them already, the attributes are added.
    pub fn allow_element(mut self, element: &str, attributes: &[&str]) -> Sanitizer {
        let (space, name) = split(element);
        if name.is_empty() || name.contains(|c: char| c.is_whitespace()) {
            self.fail(format!("'{element}' is not an element's name"));
            return self;
        }
        if never(space, name) {
            self.fail(format!("a sanitizer never keeps <{name}>"));
            return self;
        }
        for a in attributes {
            if !self.check_attribute(a) {
                return self;
            }
        }
        self.bare.remove(&element.to_ascii_lowercase());
        let list = self.elements.entry(element.to_ascii_lowercase()).or_default();
        list.extend(attributes.iter().map(|a| a.to_ascii_lowercase()));
        self
    }

    /// Takes out elements with that name, and all that is in them.
    pub fn remove_element(mut self, element: &str) -> Sanitizer {
        self.elements.remove(&element.to_ascii_lowercase());
        self.bare.remove(&element.to_ascii_lowercase());
        self
    }

    /// Takes out elements with that name, but keeps what is in them.
    pub fn unwrap_element(mut self, element: &str) -> Sanitizer {
        let (space, name) = split(element);
        // (what is in an <svg> or a <math> means nothing without it, and nobody sees what is in a <template>)
        if never(space, name) || ["svg svg", "math math", "template"].contains(&element.to_ascii_lowercase().as_str()) {
            self.fail(format!("a sanitizer cannot keep what is in <{name}> without it"));
            return self;
        }
        self.elements.remove(&element.to_ascii_lowercase());
        self.bare.insert(element.to_ascii_lowercase());
        self
    }

    /// Keeps these attributes on every element. With `id` and `name`, a text can take the names that a page's scripts look for.
    pub fn allow_attributes(mut self, names: &[&str]) -> Sanitizer {
        for name in names {
            if self.check_attribute(name) {
                self.attributes.insert(name.to_ascii_lowercase());
            }
        }
        self
    }

    /// Takes these attributes out everywhere.
    pub fn remove_attributes(mut self, names: &[&str]) -> Sanitizer {
        for name in names {
            let name = name.to_ascii_lowercase();
            self.attributes.remove(&name);
            self.elements.values_mut().for_each(|list| {
                list.remove(&name);
            });
        }
        self
    }

    /// Keeps `data-` attributes (default false). Some script libraries run what is in theirs.
    pub fn data_attributes(mut self, keep: bool) -> Sanitizer {
        self.data = keep;
        self
    }

    /// Keeps these CSS properties in `style` attributes, with values that are plain: words, numbers, colours, sums. An address in
    /// one takes the declaration out.
    pub fn allow_styles(mut self, properties: &[&str]) -> Sanitizer {
        self.styles.extend(properties.iter().map(|p| p.to_ascii_lowercase()));
        self
    }

    /// Keeps addresses with this scheme, such as `tel`.
    pub fn allow_scheme(mut self, scheme: &str) -> Sanitizer {
        let scheme = scheme.trim_end_matches(':').to_ascii_lowercase();
        if ["javascript", "vbscript"].contains(&scheme.as_str()) {
            self.fail(format!("a sanitizer never keeps '{scheme}:' addresses"));
        } else if !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) || scheme.is_empty() {
            self.fail(format!("'{scheme}' is not a scheme"));
        } else if !self.schemes.contains(&scheme) {
            self.schemes.push(scheme);
        }
        self
    }

    /// Takes out addresses with this scheme.
    pub fn remove_scheme(mut self, scheme: &str) -> Sanitizer {
        self.schemes.retain(|s| !s.eq_ignore_ascii_case(scheme.trim_end_matches(':')));
        self
    }

    /// Keeps addresses that go by the page they are on, such as `/a` and `#top` (default true).
    pub fn relative_addresses(mut self, keep: bool) -> Sanitizer {
        self.relative = keep;
        self
    }

    /// Gives each link this `rel`, in the place of its own: `nofollow ugc` tells search engines that the link is not yours.
    pub fn link_rel(mut self, rel: &str) -> Sanitizer {
        self.rel = Some(rel.to_string()).filter(|r| !r.is_empty());
        self
    }

    /// Keeps the few attributes that our own formulas have and that are not on the list.
    pub(super) fn for_formulas(&self) -> Sanitizer {
        Sanitizer { formulas: true, ..self.clone() }
    }

    /// Keeps comments (default false).
    pub fn comments(mut self, keep: bool) -> Sanitizer {
        self.comments = keep;
        self
    }

    /// Keeps what is in elements that are not on the list (default false): the text of a `<font>`. What is in scripts, pictures and
    /// the like goes all the same.
    pub fn keep_text(mut self, keep: bool) -> Sanitizer {
        self.keep_text = keep;
        self
    }

    /// The limits for reading (default [`Limits::default`]).
    pub fn limits(mut self, limits: Limits) -> Sanitizer {
        self.limits = limits;
        self
    }

    /// Cleans HTML that goes into a `<div>` or the like. Any text can be cleaned; only the limits are errors, and a sanitizer that
    /// was asked for what it never does ([`Sanitizer::check`]).
    pub fn clean(&self, html: &str) -> Result<String, DataError> {
        self.clean_in(html, "div")
    }

    /// Cleans HTML that goes into another element, where it is read differently: rows for a `tbody`, a part of a picture for
    /// `svg svg` ([`Document::read_html_fragment`] says how these are named).
    ///
    /// ```
    /// use brightkiln::web::sanitize::Sanitizer;
    ///
    /// let s = Sanitizer::new();
    /// assert_eq!(s.clean_in("<tr><td onclick=x>1", "tbody").unwrap(), "<tr><td>1</td></tr>");
    /// assert_eq!(s.clean("<tr><td onclick=x>1").unwrap(), "1");
    /// ```
    pub fn clean_in(&self, html: &str, element: &str) -> Result<String, DataError> {
        self.run(html, element, None)
    }

    /// Cleans HTML that goes into an element ([`Sanitizer::clean_in`]), and says what was taken out.
    ///
    /// ```
    /// use brightkiln::web::sanitize::{RemovedKind, Sanitizer};
    ///
    /// let cleaned = Sanitizer::new().clean_report("<p>Hi\n<img src=x>", "div").unwrap();
    /// assert_eq!(cleaned.html, "<p>Hi\n</p>");
    /// let r = &cleaned.removed[0];
    /// assert_eq!((r.kind, r.element.as_str(), r.pos.line), (RemovedKind::Element, "img", 2));
    /// ```
    pub fn clean_report(&self, html: &str, element: &str) -> Result<Cleaned, DataError> {
        let mut removed = Vec::new();
        let html = self.run(html, element, Some(&mut removed))?;
        Ok(Cleaned { html, removed })
    }

    /// Cleans what is in an element of a page, such as a `<body>`. The element itself stays as it is.
    ///
    /// ```
    /// use brightkiln::{data::Document, web::sanitize::Sanitizer};
    ///
    /// let mut page = Document::parse_html("<body><p onclick=x>Hi<script>x</script>").unwrap();
    /// let body = page.query("body").unwrap().unwrap().id();
    /// Sanitizer::new().clean_node(&mut page, body).unwrap();
    /// assert_eq!(page.inner_html(body).unwrap(), "<p>Hi</p>");
    /// ```
    pub fn clean_node(&self, page: &mut Document, element: NodeId) -> Result<(), DataError> {
        let n = page.node(element).filter(|n| n.kind() == Kind::Element);
        let around = n.and_then(|n| Some(context(n.html_namespace()?, n.name()?)));
        let around = around.ok_or_else(|| plain("that node is not an HTML document's element"))?;
        let clean = self.clean_in(&page.inner_html(element)?, &around)?;
        page.set_inner_html(element, &clean, &ReadOptions { limits: self.limits, ..ReadOptions::default() })
    }

    fn run(&self, html: &str, element: &str, mut report: Option<&mut Vec<Removed>>) -> Result<String, DataError> {
        self.check()?;
        let (space, name) = split(element);
        if never(space, name) || (space == HtmlNamespace::Html && matches!(name, "html" | "title" | "textarea")) {
            return Err(plain(format!("what is in a <{name}> cannot be cleaned")));
        }
        let opts = ReadOptions { limits: self.limits, ..ReadOptions::default() };
        let mut text = html.to_string();
        let mut words = String::new();
        for round in 0..ROUNDS {
            let read = Document::read_html_fragment(&text, element, &opts)?;
            let mut pass =
                Pass { by: self, out: Document::new(), changes: 0, report: report.take(), text: String::new() };
            pass.copy(&read)?;
            let next = pass.out.to_html_exact(pass.out.root())?;
            // (a text of our own writing, in which a browser finds nothing that is not on the list)
            let clean = round > 0 && pass.changes == 0;
            if clean && (next == text || round + 1 == ROUNDS) {
                return Ok(text);
            }
            text = next;
            if round + 1 == ROUNDS {
                words = pass.out.node(pass.out.root()).map(|n| n.text_content()).unwrap_or_default();
            }
        }
        // it never settles: nothing but its words
        let words = Document::from_value(&Value::String(words))?;
        words.to_html_exact(words.root())
    }

    fn is_allowed(&self, element: &str, attribute: &str) -> bool {
        let attribute = attribute.to_ascii_lowercase();
        self.attributes.contains(&attribute)
            || self.elements.get(&element.to_ascii_lowercase()).is_some_and(|list| list.contains(&attribute))
            || (self.data && attribute.starts_with("data-"))
    }

    fn is_good_address(&self, text: &str) -> bool {
        // (control characters: a browser reads `java\u{3}script:` as a path, but who knows what else does)
        let odd = text.trim_matches(|c| c <= ' ').contains(|c: char| c.is_control() && !"\t\n\r".contains(c));
        !odd && check_address(text, false, &self.schemes).is_ok() && (self.relative || Url::parse(text).is_ok())
    }

    /// What an attribute that is on the list becomes: itself, something else, or nothing.
    fn value(&self, space: HtmlNamespace, name: &str, value: &str) -> Option<String> {
        let ok = if is_address(name) {
            self.is_good_address(value)
        } else if matches!(name, "srcset" | "imagesrcset") {
            addresses(value).into_iter().all(|a| self.is_good_address(a))
        } else if name == "attributeName" {
            // (an animation can make an address of anything)
            !matches!(value.trim(), "href" | "xlink:href")
        } else {
            space != HtmlNamespace::Svg || is_plain_paint(value)
        };
        ok.then(|| value.to_string())
    }

    /// The declarations of a `style` that are kept, and whether any is not.
    fn style(&self, text: &str) -> (Vec<String>, bool) {
        let Ok(items) = parse_declarations(text) else { return (Vec::new(), true) };
        let count = items.len();
        let good = |i: Item| match i {
            Item::Declaration(d) => {
                let ok = self.styles.contains(&d.name.to_ascii_lowercase()) && is_plain_css(&d.value);
                ok.then(|| d.to_string())
            }
            Item::Rule(_) => None,
        };
        let kept: Vec<String> = items.into_iter().filter_map(good).collect();
        let less = kept.len() < count;
        (kept, less)
    }
}

/// CSS with nothing in it that is fetched, or is taken from elsewhere.
fn is_plain_css(value: &[Component]) -> bool {
    let mut work: Vec<&Component> = value.iter().collect();
    while let Some(c) = work.pop() {
        match &c.kind {
            ComponentKind::Token(
                Token::Ident(_)
                | Token::Hash { .. }
                | Token::Number(_)
                | Token::Percentage(_)
                | Token::Dimension { .. }
                | Token::String(_)
                | Token::Whitespace
                | Token::Comma
                | Token::Delim('+' | '-' | '*' | '/'),
            ) => {}
            ComponentKind::Function { name, args } if FUNCTIONS.contains(&name.to_ascii_lowercase().as_str()) => {
                work.extend(args);
            }
            _ => return false,
        }
    }
    true
}

/// Whether an SVG attribute, many of which are CSS, fetches nothing: `url(#here)` is in the page.
fn is_plain_paint(value: &str) -> bool {
    if !value.contains(['(', '\\', '@']) {
        return true;
    }
    let Ok(list) = parse_components(value) else { return false };
    let mut work: Vec<&Component> = list.iter().collect();
    while let Some(c) = work.pop() {
        match &c.kind {
            ComponentKind::Token(Token::Url(url)) if !url.trim_start().starts_with('#') => return false,
            ComponentKind::Token(Token::BadUrl | Token::BadString) => return false,
            ComponentKind::Function { name, args } => {
                let fetches =
                    ["url", "src", "image", "image-set", "-webkit-image-set", "cross-fade", "var", "attr", "env"];
                let here =
                    matches!(args.first().and_then(Component::token), Some(Token::String(s)) if s.starts_with('#'));
                if fetches.contains(&name.to_ascii_lowercase().as_str()) && !(here && name.eq_ignore_ascii_case("url"))
                {
                    return false;
                }
                work.extend(args);
            }
            ComponentKind::Block { items, .. } => work.extend(items),
            ComponentKind::Token(_) => {}
        }
    }
    true
}

/// One reading of the text.
struct Pass<'a, 'r> {
    by: &'a Sanitizer,
    out: Document,
    /// How much was not as it may be.
    changes: usize,
    report: Option<&'r mut Vec<Removed>>,
    /// Text that is not in `out` yet, as more may come.
    text: String,
}

enum Step<'d> {
    Node(Node<'d>),
    Close,
}

impl Pass<'_, '_> {
    fn note(&mut self, kind: RemovedKind, element: &str, attribute: &str, pos: Pos) {
        self.changes += 1;
        if let Some(list) = self.report.as_mut().filter(|l| l.len() < MOST) {
            list.push(Removed { kind, element: element.to_string(), attribute: attribute.to_string(), pos });
        }
    }

    fn flush(&mut self, to: NodeId) -> Result<(), DataError> {
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.out.push(to, Value::String(text))?;
        }
        Ok(())
    }

    fn copy(&mut self, from: &Document) -> Result<(), DataError> {
        let root = self.out.root();
        self.out.set(root, Value::Array(Vec::new()))?;
        let mut open = vec![root];
        let mut work: Vec<Step> = Vec::new();
        plan(&mut work, from.node(from.root()));
        while let Some(step) = work.pop() {
            let to = open.last().copied().unwrap_or(root);
            let n = match step {
                Step::Node(n) => n,
                Step::Close => {
                    self.flush(to)?;
                    open.pop();
                    continue;
                }
            };
            match n.kind() {
                Kind::String | Kind::CData => self.text.push_str(n.text().unwrap_or("")),
                Kind::Element => {
                    let space = n.html_namespace().unwrap_or(HtmlNamespace::Html);
                    let name = context(space, n.name().unwrap_or(""));
                    if let Some(value) = self.element(&n, space, &name) {
                        self.flush(to)?;
                        open.push(self.out.push(to, value)?);
                        work.push(Step::Close);
                        plan(&mut work, Some(n));
                    } else if self.is_bare(&n, space, &name) {
                        self.note(RemovedKind::Tags, &name, "", n.pos());
                        plan(&mut work, Some(n));
                    } else {
                        self.note(RemovedKind::Element, &name, "", n.pos());
                    }
                }
                Kind::Comment if self.by.comments => {
                    self.flush(to)?;
                    self.out.push(to, Value::Comment(n.text().unwrap_or("").to_string()))?;
                }
                _ => self.note(RemovedKind::Comment, "", "", n.pos()),
            }
        }
        self.flush(root)
    }

    /// Whether what is in an element is kept, without the element.
    fn is_bare(&self, n: &Node, space: HtmlNamespace, name: &str) -> bool {
        // (nobody sees what is in a template)
        if name == "template" {
            return false;
        }
        let silent = space != HtmlNamespace::Html || SILENT.contains(&name) || never(space, n.name().unwrap_or(""));
        self.by.bare.contains(&name.to_ascii_lowercase()) || (self.by.keep_text && !silent)
    }

    /// The element as it is kept, with nothing in it.
    fn element(&mut self, n: &Node, space: HtmlNamespace, name: &str) -> Option<Value> {
        if never(space, n.name()?) || !self.by.allows(name) {
            return None;
        }
        let by = self.by;
        let mut attrs: Vec<(String, String)> = Vec::new();
        for (attr, value) in n.attrs() {
            let pos = n.attr_pos(attr).unwrap_or(n.pos());
            if by.formulas && space == HtmlNamespace::MathMl && is_own(n.name()?, attr, value) {
                attrs.push((attr.to_string(), value.to_string()));
            } else if attr == "style" && !by.styles.is_empty() {
                let (kept, less) = by.style(value);
                if less {
                    self.note(RemovedKind::Value, name, attr, pos);
                }
                if !kept.is_empty() {
                    attrs.push((attr.to_string(), kept.join("; ")));
                }
            } else if !by.is_allowed(name, attr) {
                // (its own `rel` gives way to ours)
                if attr != "rel" || by.rel.as_deref() != Some(value) {
                    self.note(RemovedKind::Attribute, name, attr, pos);
                }
            } else if let Some(value) = by.value(space, attr, value) {
                attrs.push((attr.to_string(), value));
            } else {
                self.note(RemovedKind::Value, name, attr, pos);
            }
        }
        let is_link = matches!(name, "a" | "area" | "svg a" | "math a");
        if let Some(rel) = by.rel.as_ref().filter(|_| is_link && attrs.iter().any(|a| a.0.ends_with("href"))) {
            attrs.retain(|a| a.0 != "rel");
            attrs.push(("rel".to_string(), rel.clone()));
        }
        Some(Value::HtmlElement { namespace: space, name: n.name()?.to_string(), attrs, children: Vec::new() })
    }
}

/// What is in a node, to be done before all else.
fn plan<'d>(work: &mut Vec<Step<'d>>, n: Option<Node<'d>>) {
    let at = work.len();
    work.extend(n.into_iter().flat_map(|n| n.items()).map(Step::Node));
    work[at..].reverse();
}
