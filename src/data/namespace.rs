//! The namespaces of HTML's elements, and the names they allow.

use super::error::DataError;
use super::xml::{quoted, XMLNS_NS, XML_NS};

/// Which of the languages in a web page an element belongs to. An HTML document's elements say it themselves
/// ([`Node::html_namespace`](super::Node::html_namespace)); an XML document's have `xmlns` attributes for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HtmlNamespace {
    /// HTML itself.
    Html,
    /// An SVG picture's elements (`<svg>` and what is in it).
    Svg,
    /// MathML's elements (`<math>` and what is in it).
    MathMl,
}

impl HtmlNamespace {
    /// The namespace as XML has it, such as `http://www.w3.org/2000/svg`.
    pub fn uri(self) -> &'static str {
        match self {
            HtmlNamespace::Html => "http://www.w3.org/1999/xhtml",
            HtmlNamespace::Svg => "http://www.w3.org/2000/svg",
            HtmlNamespace::MathMl => "http://www.w3.org/1998/Math/MathML",
        }
    }
}

pub(crate) const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// The namespace of an attribute of an SVG or MathML element in HTML, which only these names have.
pub(crate) fn foreign_attr_namespace(name: &str) -> Option<&'static str> {
    match name {
        "xlink:actuate" | "xlink:arcrole" | "xlink:href" | "xlink:role" | "xlink:show" | "xlink:title"
        | "xlink:type" => Some(XLINK_NS),
        "xml:lang" | "xml:space" => Some(XML_NS),
        "xmlns" | "xmlns:xlink" => Some(XMLNS_NS),
        _ => None,
    }
}

fn plain(b: u8) -> bool {
    !matches!(b, 0 | b'\t' | b'\n' | 0x0C | b'\r' | b' ' | b'/' | b'>')
}

/// Whether HTML's syntax can give an element this name.
pub(crate) fn is_html_name(ns: HtmlNamespace, name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| plain(b) && !(ns == HtmlNamespace::Html && b.is_ascii_uppercase()))
}

/// Whether HTML's syntax can give an attribute this name.
pub(crate) fn is_html_attr_name(ns: HtmlNamespace, name: &str) -> bool {
    !name.is_empty()
        && !name.bytes().skip(1).any(|b| b == b'=')
        && name.bytes().all(|b| plain(b) && !(ns == HtmlNamespace::Html && b.is_ascii_uppercase()))
}

/// The rules of an HTML element made in code: its name, and its attributes' names.
pub(crate) fn check_html<'a>(
    ns: HtmlNamespace,
    name: &str,
    attrs: impl Iterator<Item = &'a str>,
) -> Result<(), DataError> {
    if !is_html_name(ns, name) {
        return Err(DataError::plain(format!("{} is not a valid HTML element name", quoted(name))));
    }
    let mut seen = std::collections::HashSet::new();
    for a in attrs {
        if !is_html_attr_name(ns, a) {
            return Err(DataError::plain(format!("{} is not a valid HTML attribute name", quoted(a))));
        }
        if !seen.insert(a) {
            return Err(DataError::plain(format!("duplicate attribute {}", quoted(a))));
        }
    }
    Ok(())
}
