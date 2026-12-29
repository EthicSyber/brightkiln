//! Reading whole pages and fragments into a [`Document`].

use super::super::error::{DataError, Pos};
use super::super::json::Step;
use super::super::tree::{Data, Document, NodeId, NO_NODE};
use super::super::{HtmlNamespace, Limits, ReadOptions};
use super::tags::Tag;
use super::tokenizer::Tokenizer;
use super::tree::{Context, El, Form, Tree, ROOT};
use super::{mode_of, settle, HtmlAttr, HtmlError, HtmlQuirks, Settled};
use crate::imaging::Runner;
use crate::web::encoding::Encoding;
use std::io::Read;
use std::path::Path;

const CHUNK: usize = 64 * 1024;

/// What [`Document::read_html_report`] tells about a page beside its tree.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HtmlReport {
    /// The encoding the page was read in.
    pub encoding: Encoding,
    /// The page's errors in order, the first [`HtmlOptions::max_errors`](super::HtmlOptions::max_errors) of them (none, unless
    /// that is set).
    pub errors: Vec<HtmlError>,
    /// How many byte sequences were not valid in the encoding; each reads as U+FFFD.
    pub decode_errors: usize,
}

/// A page as far as it was read.
enum Read1 {
    Done(Document, HtmlReport),
    /// It turned out to be in this encoding.
    Restart(Encoding),
}

fn cancelled(runner: &Runner, pos: Pos) -> Result<(), DataError> {
    if runner.cancelled() {
        return Err(DataError::cancelled(pos));
    }
    Ok(())
}

fn read_in(
    bytes: &[u8],
    how: &Settled,
    opts: &ReadOptions,
    runner: &Runner,
    context: Option<Context>,
) -> Result<Read1, DataError> {
    let html = &opts.html;
    let mut tokens = Tokenizer::new(opts.limits.max_string, html.max_errors);
    tokens.split_at_cdata = true;
    let mut tree = Tree::new(opts.limits, html.scripting, html.max_errors);
    if let Some(context) = context {
        if context.element.space == HtmlNamespace::Html {
            if let Some(mode) = mode_of(&context.element.name, html.scripting) {
                tokens.set_mode(mode);
            }
        }
        tree.start_in(context)?;
    }
    if how.encoding == Encoding::Utf8 {
        tokens.skip(how.mark);
    }
    let mut decoder = how.encoding.decoder();
    let mut chunks = bytes[how.mark..].chunks(CHUNK);
    let mut certain = how.certain;
    loop {
        let event = match tokens.next()? {
            Step::NeedMore => {
                cancelled(runner, tokens.position())?;
                match chunks.next() {
                    Some(chunk) => decoder.decode(chunk, tokens.input()),
                    None => {
                        decoder.finish(tokens.input());
                        tokens.finish();
                    }
                }
                continue;
            }
            Step::Event(event, pos) => {
                tree.pos = pos;
                Some(event)
            }
            Step::End => {
                tree.pos = tokens.position();
                None
            }
        };
        tree.used = tokens.position().offset;
        let Some(event) = event else { break };
        tree.take(event)?;
        if let Some(mode) = tree.read_as.take() {
            tokens.set_mode(mode);
        }
        tokens.cdata = tree.adjusted().is_some_and(|e| e.space != HtmlNamespace::Html);
        if let (false, Some(declared)) = (certain, tree.declared.take()) {
            // the standard's "change the encoding"
            let declared = match declared {
                Encoding::Utf16Be | Encoding::Utf16Le => Encoding::Utf8,
                Encoding::XUserDefined => Encoding::Windows1252,
                e => e,
            };
            if declared != how.encoding {
                return Ok(Read1::Restart(declared));
            }
            certain = true;
        }
    }
    tree.end()?;
    let mut errors = std::mem::take(&mut tokens.errors);
    errors.append(&mut tree.errors);
    errors.sort_by_key(|e| e.pos.offset);
    errors.truncate(html.max_errors);
    let report = HtmlReport { encoding: how.encoding, errors, decode_errors: decoder.errors() };
    Ok(Read1::Done(tree.finish()?, report))
}

fn too_large(limits: &Limits) -> DataError {
    DataError::plain(format!("the input is larger than the limit of {} bytes", limits.max_input))
}

fn read_page(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<(Document, HtmlReport), DataError> {
    if bytes.len() as u64 > opts.limits.max_input {
        return Err(too_large(&opts.limits));
    }
    let mut how = settle(bytes, &opts.html);
    loop {
        match read_in(bytes, &how, opts, runner, None)? {
            Read1::Done(doc, report) => return Ok((doc, report)),
            Read1::Restart(encoding) => how = Settled { encoding, certain: true, ..how },
        }
    }
}

fn read_fragment(text: &str, context: Context, opts: &ReadOptions) -> Result<(Document, HtmlReport), DataError> {
    if text.len() as u64 > opts.limits.max_input {
        return Err(too_large(&opts.limits));
    }
    let how = Settled { encoding: Encoding::Utf8, certain: true, mark: 0 };
    match read_in(text.as_bytes(), &how, opts, &Runner::default(), Some(context))? {
        Read1::Done(doc, report) => Ok((doc, report)),
        Read1::Restart(_) => Err(DataError::plain("a fragment has no encoding to change")),
    }
}

impl Tree {
    /// Starts a fragment: the standard's "HTML fragment parsing algorithm".
    fn start_in(&mut self, context: Context) -> Result<(), DataError> {
        let Context { element, in_form, quirks } = context;
        let template = element.space == HtmlNamespace::Html && element.tag == Tag::Template;
        self.context = Some(element);
        let root = self.make_element(El::new(HtmlNamespace::Html, Tag::Html, "html".to_string(), Vec::new()))?;
        self.link(root, (ROOT, super::tree::NIL));
        self.push(root)?;
        if template {
            self.templates.push(super::rules::Mode::InTemplate);
        }
        self.reset_mode();
        if in_form {
            self.form = Form::Outside;
        }
        self.quirks = quirks;
        Ok(())
    }
}

impl Document {
    /// Reads an HTML page with the default [`ReadOptions`], as browsers read it. Bad markup never fails, only the limits do:
    /// elements nested more than 256 deep, and a page that makes far more nodes than one of its size should.
    ///
    /// The root is an array of the page's top-level nodes, as for XML: the DOCTYPE, comments, and the `<html>` element, which
    /// is there even if its tags are not, as are its `<head>` and `<body>`. Text is strings, comments are
    /// [`Kind::Comment`](super::super::Kind::Comment); what is in a `<template>` is its children. Elements know whether they
    /// are HTML's, SVG's or MathML's ([`Node::html_namespace`](super::super::Node::html_namespace)).
    ///
    /// ```
    /// use brightkiln::data::{Document, WriteOptions};
    ///
    /// let doc = Document::parse_html("<title>Kiln</title><p>One<p>Two <b><i>three</b> four").unwrap();
    /// let html = doc.to_html(doc.root(), &WriteOptions::default()).unwrap();
    /// assert_eq!(
    ///     html,
    ///     "<html><head><title>Kiln</title></head>\
    ///      <body><p>One</p><p>Two <b><i>three</i></b><i> four</i></p></body></html>"
    /// );
    /// ```
    pub fn parse_html(text: &str) -> Result<Document, DataError> {
        let opts = ReadOptions::default();
        let html = super::HtmlOptions { encoding: Some(Encoding::Utf8), ..opts.html };
        Document::read_html(text.as_bytes(), &ReadOptions { html, ..opts })
    }

    /// Reads an HTML page from bytes, in the encoding that a byte order mark, [`ReadOptions::html`] or the page's own `<meta>`
    /// says (see [`HtmlOptions`](super::HtmlOptions)). `<script>`s are kept, not run.
    ///
    /// With [`Limits::max_nodes`](super::super::Limits::max_nodes) not set, a page has a limit that grows with its size: 50,000
    /// nodes and one for each byte. Tags alone never reach it; a page can only by leaving hundreds of tags like `<b>`
    /// open, which HTML then repeats in each paragraph. [`Limits::none`](super::super::Limits::none) turns that off too.
    pub fn read_html(bytes: &[u8], opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_html_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_html_run(bytes: &[u8], opts: &ReadOptions, runner: &Runner) -> Result<Document, DataError> {
        read_page(bytes, opts, runner).map(|(doc, _)| doc)
    }

    /// Reads an HTML page as [`Document::read_html`], and tells its encoding and errors too.
    ///
    /// ```
    /// use brightkiln::data::{Document, HtmlOptions, ReadOptions};
    ///
    /// let html = HtmlOptions { max_errors: 10, ..HtmlOptions::default() };
    /// let opts = ReadOptions { html, ..ReadOptions::default() };
    /// let (_, report) = Document::read_html_report(b"<!DOCTYPE html>\n<p id=a id=b>x</div>", &opts).unwrap();
    /// let errors: Vec<String> = report.errors.iter().map(|e| e.to_string()).collect();
    /// assert_eq!(errors, ["line 2, column 11: duplicate-attribute", "line 2, column 15: unexpected-end-tag"]);
    /// ```
    pub fn read_html_report(bytes: &[u8], opts: &ReadOptions) -> Result<(Document, HtmlReport), DataError> {
        Document::read_html_report_run(bytes, opts, &Runner::default())
    }

    pub(crate) fn read_html_report_run(
        bytes: &[u8],
        opts: &ReadOptions,
        runner: &Runner,
    ) -> Result<(Document, HtmlReport), DataError> {
        read_page(bytes, opts, runner)
    }

    /// Reads an HTML page from a stream (a file, a socket). All of it is held in memory, as finding its encoding can take a
    /// second reading; [`HtmlReader`](super::HtmlReader) reads without.
    pub fn read_html_from(src: impl Read, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_html_from_run(src, opts, &Runner::default())
    }

    pub(crate) fn read_html_from_run(
        mut src: impl Read,
        opts: &ReadOptions,
        runner: &Runner,
    ) -> Result<Document, DataError> {
        let (mut bytes, mut chunk) = (Vec::new(), vec![0u8; CHUNK]);
        loop {
            cancelled(runner, Pos::default())?;
            let n = match src.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(DataError::io(format!("could not read the input: {e}"))),
            };
            bytes.extend_from_slice(&chunk[..n]);
            if bytes.len() as u64 > opts.limits.max_input {
                return Err(too_large(&opts.limits));
            }
        }
        Document::read_html_run(&bytes, opts, runner)
    }

    /// Reads an HTML file (see [`Document::read_html`]).
    pub fn load_html(path: impl AsRef<Path>, opts: &ReadOptions) -> Result<Document, DataError> {
        let path = path.as_ref();
        let file =
            std::fs::File::open(path).map_err(|e| DataError::io(format!("could not open {}: {e}", path.display())))?;
        Document::read_html_from(file, opts)
    }

    /// Reads a piece of HTML as what is in a `context` element, as a page's scripts do with `innerHTML`. The root is an array of
    /// its nodes. The context matters: `<td>` is one in a `tr`, and left out in a `div`. For SVG and MathML elements,
    /// write `svg` or `math` before the name: `svg g`.
    ///
    /// ```
    /// use brightkiln::data::{Document, ReadOptions, WriteOptions};
    ///
    /// let html = |context| {
    ///     let doc = Document::read_html_fragment("<td>1<td>2", context, &ReadOptions::default()).unwrap();
    ///     doc.to_html(doc.root(), &WriteOptions::default()).unwrap()
    /// };
    /// assert_eq!(html("tr"), "<td>1</td><td>2</td>");
    /// assert_eq!(html("div"), "12");
    /// ```
    pub fn read_html_fragment(text: &str, context: &str, opts: &ReadOptions) -> Result<Document, DataError> {
        Document::read_html_fragment_report(text, context, opts).map(|(doc, _)| doc)
    }

    pub(crate) fn read_html_fragment_report(
        text: &str,
        context: &str,
        opts: &ReadOptions,
    ) -> Result<(Document, HtmlReport), DataError> {
        let (space, name) = match context.split_once(' ') {
            Some(("svg", name)) => (HtmlNamespace::Svg, name),
            Some(("math", name)) => (HtmlNamespace::MathMl, name),
            _ => (HtmlNamespace::Html, context),
        };
        super::super::namespace::check_html(space, name, std::iter::empty())?;
        let element = El::new(space, Tag::of(&name.to_ascii_lowercase()), name.to_string(), Vec::new());
        let in_form = space == HtmlNamespace::Html && name == "form";
        read_fragment(text, Context { element, in_form, quirks: HtmlQuirks::No }, opts)
    }

    /// Replaces what is in an HTML document's element with a piece of HTML, read as in that place. If it fails, nothing
    /// changes.
    ///
    /// ```
    /// use brightkiln::data::{Document, ReadOptions};
    ///
    /// let mut doc = Document::parse_html("<table><tr id=a>").unwrap();
    /// let find = |doc: &Document, name| {
    ///     let mut at = doc.node(doc.root())?;
    ///     while at.name() != Some(name) {
    ///         at = at.items().last()?;
    ///     }
    ///     Some(at.id())
    /// };
    /// let row = find(&doc, "tr").unwrap();
    /// doc.set_inner_html(row, "<td>new", &ReadOptions::default()).unwrap();
    /// assert_eq!(doc.inner_html(row).unwrap(), "<td>new</td>");
    /// ```
    pub fn set_inner_html(&mut self, elem: NodeId, text: &str, opts: &ReadOptions) -> Result<(), DataError> {
        let element = match self.data(elem) {
            None => return Err(DataError::plain(NO_NODE)),
            Some(Data::Element(e)) => e.space.map(|space| {
                let attr = |a: &super::super::tree::Attr| HtmlAttr {
                    name: a.name.to_string(),
                    value: a.value.to_string(),
                    pos: a.pos,
                };
                let attrs = e.attrs.iter().map(attr).collect();
                El::new(space, Tag::of(&e.name.to_ascii_lowercase()), e.name.to_string(), attrs)
            }),
            Some(_) => None,
        };
        let element = element.ok_or_else(|| DataError::plain("that node is not an HTML document's element"))?;
        let form = |id: &NodeId| match self.data(*id) {
            Some(Data::Element(e)) => e.space == Some(HtmlNamespace::Html) && &*e.name == "form",
            _ => false,
        };
        let in_form = std::iter::successors(Some(elem), |&id| self.parent(id)).any(|id| form(&id));
        let (new, _) = read_fragment(text, Context { element, in_form, quirks: self.html_quirks() }, opts)?;
        self.replace_children(elem, &new)
    }
}
