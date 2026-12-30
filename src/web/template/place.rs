//! What a value may be where it is put: the rules that keep a value a value.

use super::expr::{Expr, Part};
use crate::data::{DataError, HtmlNamespace};
use crate::web::address::{check_address, is_address, place, runs, BASES};
use crate::web::url::{percent_encode, Url};

/// What an attribute's values go through.
#[derive(Clone, Debug)]
pub(super) enum Use {
    /// Text.
    Text,
    /// Text in an attribute where `false` is a word.
    Word,
    /// CSS.
    Style,
    /// An address: `true` if what is there is run, or changes what other addresses mean.
    Url(bool),
    /// Addresses with sizes.
    Sources(Vec<Source>),
}

/// A piece of a `srcset`.
#[derive(Clone, Debug)]
pub(super) enum Source {
    Text(String),
    Url(Vec<Part>),
    Size(Expr),
    /// All of it.
    Whole(Expr),
}

fn fail<T>(message: impl Into<String>) -> Result<T, DataError> {
    Err(DataError::plain(message))
}

/// Whether a `<link>` with this `rel` only says where something is: nothing there is loaded as a part of the page, but for icons.
pub(super) fn only_names(rel: &str) -> bool {
    const NAMES: [&str; 14] = [
        "alternate",
        "apple-touch-icon",
        "author",
        "canonical",
        "help",
        "icon",
        "license",
        "me",
        "next",
        "prev",
        "search",
        "shortcut",
        "shortlink",
        "tag",
    ];
    let mut words = rel.split_ascii_whitespace().peekable();
    words.peek().is_some() && words.all(|w| NAMES.iter().any(|n| w.eq_ignore_ascii_case(n)))
}

/// What the values in an attribute go through, or why there can be none. `refresh`: the element has an `http-equiv`; `names`: it
/// is a `<link>` that [only names](only_names) something.
pub(super) fn use_of(
    space: HtmlNamespace,
    elem: &str,
    name: &str,
    parts: &[Part],
    refresh: bool,
    names: bool,
) -> Result<Use, DataError> {
    let html = space == HtmlNamespace::Html;
    let (elem, name) = (elem.to_ascii_lowercase(), name.to_ascii_lowercase());
    let (elem, name) = (elem.as_str(), name.as_str());
    let no = |why: &str| fail(format!("there can be no value in '{name}': {why}"));
    if runs(name) {
        return no("it is run as a script");
    }
    match name {
        "srcdoc" => return no("it is a page of its own"),
        "ping" | "attributionsrc" => return no("it is a list of addresses"),
        "http-equiv" => return no("it decides what the page does"),
        "content" if refresh => return no("with 'http-equiv' it can lead somewhere else"),
        "type" | "language" if matches!(elem, "script" | "style") => return no("it decides what is run"),
        "attributename" | "to" | "from" | "by" | "values" if !html => {
            return no("an animation can put it in another attribute");
        }
        "style" => {
            check_style(parts)?;
            return Ok(Use::Style);
        }
        "srcset" | "imagesrcset" => return sources(parts).map(Use::Sources),
        _ => {}
    }
    if is_address(name) {
        let code = match elem {
            "script" | "iframe" | "frame" | "embed" | "object" | "applet" | "base" | "use" => true,
            "link" => !names,
            _ => matches!(name, "manifest" | "codebase" | "classid" | "archive"),
        };
        if let Some(Part::Text(t)) = parts.first() {
            if let Some((scheme, _)) = t.split_once(':') {
                let scheme: String = scheme.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
                if ["javascript", "vbscript", "data"].contains(&scheme.to_ascii_lowercase().as_str()) {
                    return no("the address is a script or a page itself");
                }
            }
        }
        return Ok(Use::Url(code));
    }
    if name.starts_with("aria-") || name.starts_with("data-") {
        return Ok(Use::Word);
    }
    Ok(match name {
        "contenteditable" | "draggable" | "spellcheck" | "autocorrect" | "writingsuggestions" => Use::Word,
        _ => Use::Text,
    })
}

/// Values in a `style` come after a property's `:`.
fn check_style(parts: &[Part]) -> Result<(), DataError> {
    let mut open = false;
    for p in parts {
        match p {
            Part::Text(t) => {
                if let Some(i) = t.rfind([':', ';']) {
                    open = t.as_bytes()[i] == b':';
                }
            }
            Part::Hole(_) if !open => {
                return fail("a value in 'style' has to be a property's: style=\"color: {{color}}\"");
            }
            Part::Hole(_) => {}
        }
    }
    Ok(())
}

/// A value in a `style`: words, numbers, colours, lists of them.
pub(super) fn style_value(text: &str) -> Result<(), DataError> {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '#' | '.' | '%' | '_' | ' ' | ',' | '+' | '-');
    match text.chars().find(|c| !ok(*c)) {
        None => Ok(()),
        Some(c) => fail(format!(
            "a value in 'style' has only letters, digits, spaces and #.%_,+- in it, not {c:?}; use Document::set_style for others"
        )),
    }
}

/// A `srcset` with values, in pieces.
fn sources(parts: &[Part]) -> Result<Vec<Source>, DataError> {
    if let [Part::Hole(e)] = parts {
        return Ok(vec![Source::Whole(e.clone())]);
    }
    let mut out = Vec::new();
    let mut url: Vec<Part> = Vec::new();
    // (whether what comes is an address, as at the start and after a comma)
    let mut at_url = true;
    for p in parts {
        let text = match p {
            Part::Hole(e) if at_url => {
                url.push(Part::Hole(e.clone()));
                continue;
            }
            Part::Hole(e) => {
                out.push(Source::Size(e.clone()));
                continue;
            }
            Part::Text(t) => t,
        };
        for c in text.chars() {
            let space = c.is_ascii_whitespace();
            if at_url && !space && (c != ',' || !url.is_empty()) {
                push(&mut url, c);
                continue;
            }
            if !url.is_empty() {
                // (an address that ends in a comma has no size)
                let ends = match url.last_mut() {
                    Some(Part::Text(t)) if t.ends_with(',') => {
                        t.truncate(t.trim_end_matches(',').len());
                        true
                    }
                    _ => false,
                };
                out.push(Source::Url(std::mem::take(&mut url)));
                at_url = ends;
                if ends {
                    out.push(Source::Text(",".to_string()));
                }
            } else if c == ',' {
                at_url = true;
            }
            match out.last_mut() {
                Some(Source::Text(t)) => t.push(c),
                _ => out.push(Source::Text(c.to_string())),
            }
        }
    }
    if !url.is_empty() {
        out.push(Source::Url(url));
    }
    Ok(out)
}

fn push(parts: &mut Vec<Part>, c: char) {
    match parts.last_mut() {
        Some(Part::Text(t)) => t.push(c),
        _ => parts.push(Part::Text(c.to_string())),
    }
}

/// An address made of a template's text and values.
#[derive(Default)]
pub(super) struct Address {
    text: String,
    /// The same with nothing for each value after the start, with `x`, and with `y`.
    models: [String; 3],
    /// Whether its start is a value.
    given: bool,
}

/// Browsers skip these before an address.
fn blank(text: &str) -> bool {
    text.chars().all(|c| c <= ' ')
}

impl Address {
    pub fn text(&mut self, text: &str) {
        self.text.push_str(text);
        for m in &mut self.models {
            m.push_str(text);
        }
    }

    pub fn value(&mut self, value: &str) -> Result<(), DataError> {
        if blank(&self.text) {
            self.text(value);
            self.given = true;
            return Ok(());
        }
        self.models[1].push('x');
        self.models[2].push('y');
        if self.text.contains(['?', '#']) {
            self.text.push_str(&percent_encode(value));
            return Ok(());
        }
        if value.split('/').any(|s| s == "." || s == "..") {
            return fail(format!("the value {value:?} would lead out of its folder"));
        }
        for c in value.chars() {
            if c.is_ascii_alphanumeric() || "/-._~!$&'()*+,;=:@".contains(c) {
                self.text.push(c);
            } else {
                self.text.push_str(&percent_encode(c.encode_utf8(&mut [0; 4])));
            }
        }
        Ok(())
    }

    /// The address, if it leads where it may.
    pub fn done(self, code: bool, schemes: &[String]) -> Result<String, DataError> {
        if self.given {
            check_address(&self.text, code, schemes)?;
        }
        for base in BASES {
            let Some(url) = place(&self.text, base) else { return fail(format!("{:?} is not an address", self.text)) };
            let same = |a: &Url, b: &Url| {
                a.scheme() == b.scheme() && a.host() == b.host() && a.port() == b.port() && a.username() == b.username()
            };
            let [none, x, y] = self.models.each_ref().map(|m| place(m, base));
            // (where `x` and `y` are two sites, a value is a part of the site's name, and has to be nothing)
            let fixed = x.filter(|x| y.is_some_and(|y| same(x, &y)));
            if !none.iter().chain(&fixed).any(|m| same(m, &url)) {
                return fail(format!("the values make the address {:?} lead to another site", self.text));
            }
        }
        Ok(self.text)
    }
}
