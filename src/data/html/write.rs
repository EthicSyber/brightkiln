//! Writing a [`Document`] as HTML: the HTML Standard's serializer (section 13.3).

use super::super::base64::base64_encode;
use super::super::error::DataError;
use super::super::tree::{Data, Document, NodeId, NO_NODE};
use super::super::xml::Out;
use super::super::{HtmlNamespace, NonFinite, WriteOptions};
use super::tags::Tag;
use crate::web::encoding::Encoding;
use std::fmt::Write as _;
use std::path::Path;

/// `exact`: a carriage return is one when it is read again, and not a line end.
fn escape(out: &mut String, text: &str, attr: bool, exact: bool, ascii_only: bool) {
    let mut from = 0;
    for (i, c) in text.char_indices() {
        let entity = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' if attr => "&quot;",
            '\u{A0}' => "&nbsp;",
            '\r' if exact => "&#13;",
            c if ascii_only && !c.is_ascii() => "",
            _ => continue,
        };
        out.push_str(&text[from..i]);
        from = i + c.len_utf8();
        if entity.is_empty() {
            let _ = write!(out, "&#x{:X};", u32::from(c));
        }
        out.push_str(entity);
    }
    out.push_str(&text[from..]);
}

/// Text that HTML has no escapes in.
fn raw(out: &mut String, text: &str, what: &str, opts: &WriteOptions) -> Result<(), DataError> {
    if opts.ascii_only && !text.is_ascii() {
        return Err(DataError::plain(format!("{what} cannot be written as ASCII only")));
    }
    out.push_str(text);
    Ok(())
}

struct Frame {
    id: NodeId,
    next: usize,
    /// Text in it is written as it is.
    raw: bool,
    /// It is written without its own tags.
    bare: bool,
    /// A line end at its start is not read as a part of its text.
    skips_line: bool,
}

fn open(
    doc: &Document,
    id: NodeId,
    opts: &WriteOptions,
    exact: bool,
    out: &mut String,
    stack: &mut Vec<Frame>,
) -> Result<(), DataError> {
    match doc.data(id).ok_or_else(|| DataError::plain(NO_NODE))? {
        Data::Dead | Data::Null => {}
        Data::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Data::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Data::Float(f) if f.is_finite() => {
            let _ = write!(out, "{f:?}");
        }
        Data::Float(_) => {
            if opts.non_finite == NonFinite::Error {
                return Err(DataError::plain("HTML cannot hold NaN or infinity (NonFinite::Null writes nothing)"));
            }
        }
        Data::BigNum(t) => out.push_str(t),
        Data::Bytes(b) => out.push_str(&base64_encode(b)),
        Data::Str(t) | Data::Cdata(t) => {
            if stack.last().is_some_and(|f| f.raw) {
                raw(out, t, "the text of a script, a style or the like", opts)?;
            } else {
                if exact && t.starts_with('\n') && stack.last().is_some_and(|f| f.skips_line && f.next == 1) {
                    out.push('\n');
                }
                escape(out, t, false, exact, opts.ascii_only);
            }
        }
        Data::Array(_) if stack.is_empty() => {
            stack.push(Frame { id, next: 0, raw: false, bare: true, skips_line: false })
        }
        Data::Array(_) | Data::Object(_) => {
            return Err(DataError::plain("an array or object cannot be written as HTML"));
        }
        Data::Comment(t) => {
            out.push_str("<!--");
            raw(out, t, "a comment", opts)?;
            out.push_str("-->");
        }
        Data::Instruction(target, data) => {
            out.push_str("<?");
            raw(out, target, "an instruction", opts)?;
            out.push(' ');
            raw(out, data, "an instruction", opts)?;
            out.push_str("?>");
        }
        Data::Doctype(t) => {
            out.push_str("<!DOCTYPE ");
            raw(out, t, "a DOCTYPE", opts)?;
            out.push('>');
        }
        Data::Element(e) => {
            out.push('<');
            raw(out, &e.name, "an element's name", opts)?;
            for a in &e.attrs {
                out.push(' ');
                raw(out, &a.name, "an attribute's name", opts)?;
                out.push_str("=\"");
                escape(out, &a.value, true, exact, opts.ascii_only);
                out.push('"');
            }
            out.push('>');
            let tag = if e.space == Some(HtmlNamespace::Html) { Tag::of(&e.name) } else { Tag::Other };
            if !tag.is_void() {
                let (raw, skips_line) = (tag.holds_raw_text(opts.html_scripting), tag.skips_line());
                stack.push(Frame { id, next: 0, raw, bare: false, skips_line });
            }
        }
    }
    Ok(())
}

/// How much of a node is written, and how.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Whole,
    Inner,
    /// With what the standard's rules lose.
    Exact,
}

fn write(doc: &Document, id: NodeId, what: What, opts: &WriteOptions, out: &mut Out) -> Result<(), DataError> {
    let mut stack = Vec::new();
    let exact = what == What::Exact;
    open(doc, id, opts, exact, &mut out.text, &mut stack)?;
    if what == What::Inner {
        out.text.clear();
        if let Some(f) = stack.first_mut() {
            f.bare = true;
        }
    }
    while let Some(top) = stack.last_mut() {
        let (children, name) = match doc.data(top.id) {
            Some(Data::Element(e)) => (&e.children, &*e.name),
            Some(Data::Array(items)) => (items, ""),
            _ => return Err(DataError::plain(NO_NODE)),
        };
        if let Some(&child) = children.get(top.next) {
            top.next += 1;
            open(doc, child, opts, exact, &mut out.text, &mut stack)?;
        } else {
            if !top.bare {
                out.text.push_str("</");
                out.text.push_str(name);
                out.text.push('>');
            }
            stack.pop();
        }
        out.flush(false)?;
    }
    out.flush(true)
}

impl Document {
    /// The node as HTML, exactly as browsers write it (`outerHTML`; for an array, such as a whole document, what is in it). It
    /// is on one line but for the line ends in its text, since spacing between elements shows in HTML: indenting and the
    /// other options for it do nothing here. [`WriteOptions::ascii_only`] writes other characters as `&#xE9;`.
    ///
    /// Reading it again gives the same tree for a page of good markup. HTML and the standard's rules for writing it lose a few
    /// things: a line end that starts a `<pre>`, `<textarea>` or `<listing>`, a carriage return in text, the end of a
    /// `<plaintext>`, and the shape of some trees that only bad markup makes, such as a link in a link. A DOCTYPE is written whole,
    /// as its identifiers decide how a browser shows the page ([`Document::html_quirks`]); the standard's rules, which are for
    /// what is in a page, would leave them out.
    ///
    /// XML elements are written by the same rules, and numbers and bools as text.
    ///
    /// ```
    /// use brightkiln::data::{Document, WriteOptions};
    ///
    /// let doc = Document::parse_html("<!doctype html><BR>a &lt; b<svg><circle r=1 /></svg>").unwrap();
    /// assert_eq!(
    ///     doc.to_html(doc.root(), &WriteOptions::default()).unwrap(),
    ///     "<!DOCTYPE html><html><head></head><body><br>a &lt; b<svg><circle r=\"1\"></circle></svg></body></html>"
    /// );
    /// ```
    pub fn to_html(&self, id: NodeId, opts: &WriteOptions) -> Result<String, DataError> {
        let mut out = Out { text: String::new(), sink: None };
        write(self, id, What::Whole, opts, &mut out)?;
        Ok(out.text)
    }

    /// [`Document::to_html`] for pages made in code, where a text comes back as it was: a line end that starts a `<textarea>` and
    /// carriage returns are written so that they are read again.
    pub(crate) fn to_html_exact(&self, id: NodeId) -> Result<String, DataError> {
        let mut out = Out { text: String::new(), sink: None };
        write(self, id, What::Exact, &WriteOptions::default(), &mut out)?;
        Ok(out.text)
    }

    /// What is in an element, as HTML with the default [`WriteOptions`] (see [`Document::to_html`] and
    /// [`Document::set_inner_html`]).
    pub fn inner_html(&self, elem: NodeId) -> Result<String, DataError> {
        if !matches!(self.data(elem), Some(Data::Element(_))) {
            return Err(DataError::plain(if self.contains(elem) { "that node is not an element" } else { NO_NODE }));
        }
        let mut out = Out { text: String::new(), sink: None };
        write(self, elem, What::Inner, &WriteOptions::default(), &mut out)?;
        Ok(out.text)
    }

    /// Writes the node as HTML (see [`Document::to_html`]) to a stream, in UTF-8.
    pub fn write_html(&self, id: NodeId, mut dest: impl std::io::Write, opts: &WriteOptions) -> Result<(), DataError> {
        let mut out = Out { text: String::new(), sink: Some(&mut dest) };
        write(self, id, What::Whole, opts, &mut out)?;
        dest.flush().map_err(|e| DataError::io(format!("could not write the output: {e}")))
    }

    /// Writes the whole document as an HTML file in UTF-8. If the page itself does not say it is in UTF-8, or says another
    /// encoding, and that would matter, the file starts with a byte order mark, which browsers and
    /// [`Document::load_html`] go by first.
    pub fn save_html(&self, path: impl AsRef<Path>, opts: &WriteOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let bytes = self.html_file(self.root(), opts)?;
        std::fs::write(path, bytes).map_err(|e| DataError::io(format!("could not write {}: {e}", path.display())))
    }

    /// The bytes of an HTML file of a node, with a byte order mark if it takes one.
    pub(crate) fn html_file(&self, id: NodeId, opts: &WriteOptions) -> Result<Vec<u8>, DataError> {
        let text = self.to_html(id, opts)?;
        let head = &text.as_bytes()[..text.len().min(super::HEAD)];
        if text.is_ascii() || Encoding::from_html(head) == Some(Encoding::Utf8) {
            return Ok(text.into_bytes());
        }
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(text.as_bytes());
        Ok(bytes)
    }
}
