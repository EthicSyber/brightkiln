//! A page's text as the text engine's rich text, with its links.

use super::Styles;
use crate::data::{HtmlNamespace, Kind, Node, NodeId};
use crate::text::{RichText, Span, Style};

/// A page's text with its styles and links: see [`Styles::rich_text`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct RichPage {
    /// The text. The one of a link is in a span whose tag is the link's place in [`RichPage::links`], counted from 1.
    pub text: RichText,
    /// The links, in the order in which they start.
    pub links: Vec<TextLink>,
}

/// A link in a page's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextLink {
    /// Its `href`, as it is in the page.
    pub href: String,
    /// The `<a>`.
    pub node: NodeId,
}

impl RichPage {
    /// The link with a tag, as hit testing gives it ([`Layout::span_at`](crate::text::Layout::span_at)).
    pub fn link(&self, tag: u64) -> Option<&TextLink> {
        self.links.get(usize::try_from(tag.checked_sub(1)?).ok()?)
    }
}

impl Styles {
    /// The text of an element and all in it, or of a whole document, with its styles: for the text engine to lay out, and for the user
    /// interface's rich text. Each `<a href>` is a tagged span, so that a click finds its link.
    ///
    /// White space is as `white-space` says, and `text-transform` is done. What is not shown (`display: none`,
    /// `visibility: hidden`) is left out. A block starts a line of its own, a `<p>` has an empty line around it, and the cells of a
    /// table's row have a tab between them, as in a browser's `innerText`. That is all there is of layout: there are no
    /// margins, borders, pictures or list markers.
    ///
    /// ```
    /// use brightkiln::data::Document;
    /// use brightkiln::web::css::{Cascade, Media};
    ///
    /// let page = Document::parse_html("<h1>Kiln</h1> <p>See  the <a href=/guide><b>guide</b></a>.").unwrap();
    /// let rich = Cascade::new(Media::default()).styles(&page).rich_text(page.node(page.root()).unwrap());
    /// assert_eq!(rich.text.text(), "Kiln\n\nSee the guide.");
    /// let hit = rich.text.tagged_span_at(16).unwrap();
    /// assert_eq!(&rich.text.text()[hit.range.clone()], "guide");
    /// assert_eq!(rich.link(hit.tag).unwrap().href, "/guide");
    /// ```
    pub fn rich_text(&self, node: Node) -> RichPage {
        let node = match self.get(node) {
            Some(_) => node,
            None => match node.items().find(|n| self.get(*n).is_some()) {
                Some(n) => n,
                None => return RichPage::default(),
            },
        };
        let mut w = Writer::default();
        let root = self.get(node).map(|s| s.text_style()).unwrap_or_default();
        enum Step<'a> {
            Open(Node<'a>, usize),
            Close(Close),
        }
        // The styles of the elements around, each once.
        let mut styles = vec![root.clone()];
        let mut stack = vec![Step::Open(node, 0)];
        while let Some(step) = stack.pop() {
            let (n, around) = match step {
                Step::Close(c) => {
                    w.close(&c);
                    if c.style {
                        styles.pop();
                    }
                    continue;
                }
                Step::Open(n, around) => (n, around),
            };
            if n.kind() == Kind::String {
                if let Some(parent) = n.parent().and_then(|p| self.get(p)) {
                    let key = |name| parent.get(name).unwrap_or_default();
                    if key("visibility") == "visible" {
                        w.text(n.as_str().unwrap_or(""), &key("white-space-collapse"), &key("text-transform"));
                    }
                }
                continue;
            }
            let Some(style) = self.get(n) else { continue };
            let html = n.html_namespace() == Some(HtmlNamespace::Html);
            let display = style.get("display").unwrap_or_default();
            if display == "none" {
                continue;
            }
            if html && n.name() == Some("br") {
                w.line();
                continue;
            }
            let top = n.id() == node.id();
            let inside = display == "contents" || display.starts_with("inline") || display.starts_with("ruby");
            let lines = match display.as_str() {
                _ if top || inside => 0,
                "table-cell" => 0,
                "table-column" | "table-column-group" => continue,
                _ if html && n.name() == Some("p") => 2,
                _ => 1,
            };
            let cell = display == "table-cell" && !top;
            w.need = w.need.max(lines);
            if cell && std::mem::take(&mut w.cell) {
                w.tab();
            }
            let link = html && n.name() == Some("a") && n.attr("href").is_some();
            let tag = if link {
                w.links.push(TextLink { href: n.attr("href").unwrap_or("").to_string(), node: n.id() });
                w.links.len() as u64
            } else {
                0
            };
            let own = style.text_style();
            let other = match styles.get(around) {
                Some(s) if !top => without_same(own.clone(), s),
                _ => Style::new(),
            };
            let span = tag != 0 || other != Style::new();
            if span {
                w.open.push(w.spans.len());
                w.spans.push((None, Span::new(0..0, other, tag)));
            }
            styles.push(own);
            stack.push(Step::Close(Close { span, style: true, lines, cell, row: display == "table-row" }));
            let from = stack.len();
            let around = styles.len() - 1;
            stack.extend(n.items().map(|c| Step::Open(c, around)));
            stack[from..].reverse();
        }
        w.end_soft();
        let spans = w.spans.into_iter().filter(|(at, s)| at.is_some() && !s.range.is_empty()).map(|(_, s)| s);
        RichPage { text: RichText::from_parts(w.out, root, spans.collect()), links: w.links }
    }
}

/// What to do where an element ends.
struct Close {
    span: bool,
    style: bool,
    lines: usize,
    cell: bool,
    row: bool,
}

/// A style without what the one around says too. Decorations are not handed down, so they stay.
fn without_same(mut s: Style, around: &Style) -> Style {
    macro_rules! same {
        ($($name:ident),*) => { $(if s.$name == around.$name { s.$name = None; })* };
    }
    same!(font_family, font_size, font_weight, font_style, font_stretch, color, line_height, letter_spacing);
    s
}

#[derive(Default)]
struct Writer {
    out: String,
    links: Vec<TextLink>,
    /// All spans in the order they open. Each starts where the first text in it is.
    spans: Vec<(Option<usize>, Span)>,
    /// Those that are open, by number, and how many of them have started.
    open: Vec<usize>,
    started: usize,
    /// Whether the last character is a space that goes if the line ends there.
    soft: bool,
    /// The spans that end after that space.
    ends: Vec<usize>,
    /// How many line ends there must be before the next text.
    need: usize,
    /// Whether there was a cell in this row.
    cell: bool,
}

impl Writer {
    /// Takes away a space at the end of a line.
    fn end_soft(&mut self) {
        if std::mem::take(&mut self.soft) {
            self.out.pop();
            for i in self.ends.drain(..) {
                if let Some((_, s)) = self.spans.get_mut(i) {
                    s.range.end = s.range.end.min(self.out.len());
                    s.range.start = s.range.start.min(s.range.end);
                }
            }
        }
    }

    /// Makes ready for text.
    fn ready(&mut self) {
        if self.need > 0 {
            self.end_soft();
            if !self.out.is_empty() {
                let there = self.out.bytes().rev().take(self.need).take_while(|b| *b == b'\n').count();
                (there..self.need).for_each(|_| self.out.push('\n'));
            }
            self.need = 0;
        }
        for i in self.open.iter().skip(self.started) {
            if let Some((at, s)) = self.spans.get_mut(*i) {
                *at = Some(self.out.len());
                s.range = self.out.len()..self.out.len();
            }
        }
        self.started = self.open.len();
    }

    fn put(&mut self, c: char, soft: bool) {
        self.ready();
        self.out.push(c);
        self.soft = soft;
        self.ends.clear();
    }

    fn line(&mut self) {
        self.ready();
        self.end_soft();
        self.put('\n', false);
    }

    fn tab(&mut self) {
        self.end_soft();
        if self.need == 0 {
            // (between the cells, so not in the spans of the next)
            self.out.push('\t');
            self.ends.clear();
        }
    }

    fn close(&mut self, c: &Close) {
        if c.span {
            if let Some(i) = self.open.pop() {
                self.started = self.started.min(self.open.len());
                if let Some((Some(_), s)) = self.spans.get_mut(i) {
                    s.range.end = self.out.len();
                    self.ends.push(i);
                }
            }
        }
        self.need = self.need.max(c.lines);
        if c.cell {
            self.cell = true;
        }
        if c.row {
            self.cell = false;
        }
    }

    fn text(&mut self, text: &str, space: &str, transform: &str) {
        let (spaces, breaks) = match space {
            "preserve" | "break-spaces" => (true, true),
            "preserve-breaks" => (false, true),
            "preserve-spaces" => (true, false),
            _ => (false, false),
        };
        let has = |k| transform.split(' ').any(|t| t == k);
        let changed;
        let text = if has("uppercase") {
            changed = text.to_uppercase();
            &changed
        } else if has("lowercase") {
            changed = text.to_lowercase();
            &changed
        } else {
            text
        };
        let words = has("capitalize");
        for c in text.chars() {
            match c {
                '\n' if breaks => self.line(),
                '\n' if spaces => self.put(' ', false),
                '\r' => {}
                ' ' | '\t' | '\n' if !spaces => {
                    let at_start = self.need > 0 || self.out.is_empty() || self.out.ends_with(['\n', '\t']);
                    if !at_start && !self.soft {
                        self.put(' ', true);
                    }
                }
                c if words && c.is_alphabetic() && !self.in_word() => {
                    c.to_uppercase().for_each(|c| self.put(c, false));
                }
                c => self.put(c, false),
            }
        }
    }

    /// Whether what comes next goes on with a word.
    fn in_word(&self) -> bool {
        self.need == 0 && self.out.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '_'))
    }
}
