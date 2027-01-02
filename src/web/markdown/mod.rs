//! Markdown as HTML: [CommonMark](https://spec.commonmark.org/0.31.2/) 0.31.2, and GitHub's tables, strikethrough, task lists and
//! bare links.
//!
//! ```
//! use brightkiln::web::markdown::Markdown;
//!
//! let html = Markdown::new().to_html("# Pots\n\nFired at **1,200 °C**, see https://a.org.").unwrap();
//! assert_eq!(
//!     html,
//!     "<h1>Pots</h1>\n<p>Fired at <strong>1,200 °C</strong>, see <a href=\"https://a.org\">https://a.org</a>.</p>\n"
//! );
//! ```
//!
//! Any text is Markdown, so there are no mistakes to tell: what is not a mark is text. Only the limits are errors.
//!
//! # Text from others
//!
//! Markdown can have HTML in it, scripts too, and links to anywhere, `javascript:` addresses among them. That is right for your own
//! files. **For a text from anyone else, add a [`Sanitizer`]**: it cleans all that comes out.
//!
//! ```
//! use brightkiln::web::{markdown::Markdown, sanitize::Sanitizer};
//!
//! let comments = Markdown::new().sanitize(Sanitizer::new());
//! let html = comments.to_html("*Hi* <script>steal()</script> [look](javascript:steal())").unwrap();
//! assert_eq!(html, "<p><em>Hi</em>  <a>look</a></p>\n");
//! ```
//!
//! # As a document
//!
//! [`Markdown::to_document`] gives the same as a tree, in which [selectors](super::css) find things and which can be changed before it
//! is written: a page's links, its headings, its pictures.
//!
//! ```
//! use brightkiln::web::markdown::Markdown;
//!
//! let doc = Markdown::new().heading_ids(true).to_document("# One\n## A & b\n## A & b").unwrap();
//! let ids: Vec<_> = doc.query_all("h1, h2").unwrap().iter().map(|h| h.attr("id").unwrap().to_string()).collect();
//! assert_eq!(ids, ["one", "a--b", "a--b-1"]);
//! ```

mod block;
mod inline;
mod link;
mod render;

use std::fmt;
use std::sync::Arc;

use super::html::Element;
use super::sanitize::Sanitizer;
use crate::data::{DataError, Document, Limits, ReadOptions};

/// Makes the HTML for a block of code from what is behind its fence and the code, or leaves it.
pub(crate) type CodeBlocks = Arc<dyn Fn(&str, &str) -> Result<Option<String>, DataError> + Send + Sync>;

/// Makes HTML from Markdown. See the [module](self).
#[derive(Clone)]
#[must_use]
pub struct Markdown {
    tables: bool,
    strikethrough: bool,
    task_lists: bool,
    bare_links: bool,
    heading_ids: bool,
    formulas: bool,
    code_blocks: Option<CodeBlocks>,
    sanitizer: Option<Sanitizer>,
    limits: Limits,
}

impl Default for Markdown {
    fn default() -> Markdown {
        Markdown::new()
    }
}

impl fmt::Debug for Markdown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Markdown")
            .field("tables", &self.tables)
            .field("strikethrough", &self.strikethrough)
            .field("task_lists", &self.task_lists)
            .field("bare_links", &self.bare_links)
            .field("heading_ids", &self.heading_ids)
            .field("formulas", &self.formulas)
            .field("code_blocks", &self.code_blocks.is_some())
            .field("sanitizer", &self.sanitizer)
            .field("limits", &self.limits)
            .finish()
    }
}

impl Markdown {
    /// CommonMark with GitHub's additions.
    pub fn new() -> Markdown {
        Markdown { tables: true, strikethrough: true, task_lists: true, bare_links: true, ..Markdown::commonmark() }
    }

    /// CommonMark and nothing else.
    ///
    /// ```
    /// use brightkiln::web::markdown::Markdown;
    ///
    /// assert_eq!(Markdown::commonmark().to_html("~~a~~").unwrap(), "<p>~~a~~</p>\n");
    /// assert_eq!(Markdown::new().to_html("~~a~~").unwrap(), "<p><del>a</del></p>\n");
    /// ```
    pub fn commonmark() -> Markdown {
        Markdown {
            tables: false,
            strikethrough: false,
            task_lists: false,
            bare_links: false,
            heading_ids: false,
            formulas: false,
            code_blocks: None,
            sanitizer: None,
            limits: Limits::default(),
        }
    }

    /// Reads tables: rows with `|` between the cells, and `|---|:-:|--:|` under the first.
    pub fn tables(mut self, on: bool) -> Markdown {
        self.tables = on;
        self
    }

    /// Reads `~~this~~` and `~this~` as text that is struck out.
    pub fn strikethrough(mut self, on: bool) -> Markdown {
        self.strikethrough = on;
        self
    }

    /// Reads `- [ ]` and `- [x]` as items with a box, which cannot be clicked.
    pub fn task_lists(mut self, on: bool) -> Markdown {
        self.task_lists = on;
        self
    }

    /// Makes links of `https://a.org`, `www.a.org` and `me@a.org` where they are in the text.
    pub fn bare_links(mut self, on: bool) -> Markdown {
        self.bare_links = on;
        self
    }

    /// Gives headings an `id` made from their words, as GitHub names them, so that links can lead to them (default false). A second
    /// heading with the same words gets `-1` at its end, a third `-2`. (With a [`Sanitizer`], one that keeps `id`.)
    pub fn heading_ids(mut self, on: bool) -> Markdown {
        self.heading_ids = on;
        self
    }

    /// Reads formulas in TeX's notation as MathML (default false): `$x^2$` in running text, `$$x^2$$` on a line of its own, and blocks
    /// of code that are marked `math`. [`formula`](super::formula) has the list of what can be written in them. One that cannot be
    /// read is shown as it is written, marked as an error whose `title` says why.
    ///
    /// Prices stay what they are: there is no space after the `$` that begins a formula and none before the one that ends it, no
    /// letter or digit before the first and no digit after the last. `\$` is always text. In a table, write `\vert` for `|`.
    ///
    /// ```
    /// use brightkiln::web::markdown::Markdown;
    ///
    /// let md = Markdown::new().formulas(true);
    /// let html = md.to_html("Area $r^2$, for $5 to $10.").unwrap();
    /// assert_eq!(html, "<p>Area <math><msup><mi>r</mi><mn>2</mn></msup></math>, for $5 to $10.</p>\n");
    /// assert_eq!(md.to_html("$$\nx\n$$").unwrap(), "<math display=\"block\"><mi>x</mi></math>\n");
    /// assert!(md.to_html(r"$\oops$").unwrap().contains(r"the command \oops is not known here"));
    /// ```
    pub fn formulas(mut self, on: bool) -> Markdown {
        self.formulas = on;
        self
    }

    /// Lets you make the element for a block of code, to colour it. The function gets what is written behind the fence (`rust` and what
    /// follows it; empty if there is nothing) and the code. With `None`, it is a `<pre>` as ever.
    ///
    /// ```
    /// use brightkiln::web::{html::el, markdown::Markdown};
    ///
    /// let md = Markdown::new().code_blocks(|info, code| (info == "loud").then(|| el("pre").child(el("b").child(code))));
    /// assert_eq!(md.to_html("```loud\na < b\n```").unwrap(), "<pre><b>a &lt; b\n</b></pre>\n");
    /// assert_eq!(md.to_html("```c\nx\n```").unwrap(), "<pre><code class=\"language-c\">x\n</code></pre>\n");
    /// ```
    pub fn code_blocks(mut self, make: impl Fn(&str, &str) -> Option<Element> + Send + Sync + 'static) -> Markdown {
        self.code_blocks = Some(Arc::new(move |info, code| make(info, code).map(|e| e.to_html()).transpose()));
        self
    }

    /// The calls of [`Markdown`] on one that is kept: which additions are read, as bits in the order of the calls above.
    pub(crate) fn set_flags(&mut self, bits: u32) {
        let on = |i: u32| bits & (1 << i) != 0;
        self.tables = on(0);
        self.strikethrough = on(1);
        self.task_lists = on(2);
        self.bare_links = on(3);
        self.heading_ids = on(4);
        self.formulas = on(5);
    }

    pub(crate) fn set_code_blocks(&mut self, make: Option<CodeBlocks>) {
        self.code_blocks = make;
    }

    pub(crate) fn set_sanitizer(&mut self, sanitizer: Option<Sanitizer>) {
        self.sanitizer = sanitizer;
    }

    pub(crate) fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    /// Cleans all that comes out: for texts from people you do not trust. A sanitizer keeps what is on its list, and the list it
    /// starts with has no pictures, no boxes of task lists, no `class` for a code's language and no `id`. Formulas come through whole
    /// if it keeps MathML's elements, as that list does.
    ///
    /// ```
    /// use brightkiln::web::{markdown::Markdown, sanitize::Sanitizer};
    ///
    /// let list = Sanitizer::new().allow_element("code", &["class"]).allow_element("img", &["src", "alt", "title"]);
    /// let md = Markdown::new().sanitize(list.link_rel("nofollow ugc"));
    /// assert_eq!(md.to_html("![a](b.png)<b onclick=x>!</b>").unwrap(), "<p><img src=\"b.png\" alt=\"a\"><b>!</b></p>\n");
    /// ```
    pub fn sanitize(mut self, sanitizer: Sanitizer) -> Markdown {
        self.sanitizer = Some(sanitizer);
        self
    }

    /// The limits (default [`Limits::default`]): `max_input` for the text, `max_nodes` for its blocks, words and links, and all of them
    /// where the HTML is read again, for [`Markdown::to_document`] and a sanitizer.
    pub fn limits(mut self, limits: Limits) -> Markdown {
        self.limits = limits;
        self
    }

    /// The HTML for a text: what goes into a `<div>` or the like.
    pub fn to_html(&self, text: &str) -> Result<String, DataError> {
        let html = render::html(self, text)?;
        match &self.sanitizer {
            Some(s) if self.formulas => s.for_formulas().clean(&html),
            Some(s) => s.clean(&html),
            None => Ok(html),
        }
    }

    /// The same as a document, whose root is an array of what is in the text.
    pub fn to_document(&self, text: &str) -> Result<Document, DataError> {
        let opts = ReadOptions { limits: self.limits, ..ReadOptions::default() };
        Document::read_html_fragment(&self.to_html(text)?, "div", &opts)
    }
}
