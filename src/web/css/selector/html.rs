//! What pseudo-classes ask of an HTML element: is it a link, can it be changed, what language is it in.

use super::matching::{El, Known, Search};
use super::State;
use crate::data::{HtmlNamespace, Kind, Node, NodeId};

pub(super) const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// The attributes whose values match in any case on HTML's elements in HTML documents.
/// <https://html.spec.whatwg.org/multipage/semantics-other.html#case-sensitivity-of-selectors>
const ANY_CASE: &[&str] = &[
    "accept",
    "accept-charset",
    "align",
    "alink",
    "axis",
    "bgcolor",
    "charset",
    "checked",
    "clear",
    "codetype",
    "color",
    "compact",
    "declare",
    "defer",
    "dir",
    "direction",
    "disabled",
    "enctype",
    "face",
    "frame",
    "hreflang",
    "http-equiv",
    "lang",
    "language",
    "link",
    "media",
    "method",
    "multiple",
    "nohref",
    "noresize",
    "noshade",
    "nowrap",
    "readonly",
    "rel",
    "rev",
    "rules",
    "scope",
    "scrolling",
    "selected",
    "shape",
    "target",
    "text",
    "type",
    "valign",
    "valuetype",
    "vlink",
];

/// The `<input>` types that hold a text with `placeholder`.
const TEXTS: &[&str] = &["text", "search", "url", "tel", "email", "password", "number"];
/// The other types of `<input>` that a user can type into or pick a value of, unless they are `readonly`.
const DATES: &[&str] = &["date", "month", "week", "time", "datetime-local"];
/// The types for which `required` means nothing.
const NEVER_REQUIRED: &[&str] = &["hidden", "range", "color", "submit", "image", "reset", "button"];
/// All the others, so that anything else is `text`.
const OTHERS: &[&str] = &["checkbox", "radio", "file"];

pub(super) fn any_case(attr: &str) -> bool {
    ANY_CASE.binary_search(&attr).is_ok()
}

fn input_type(n: Node) -> &'static str {
    let given = n.attr("type").unwrap_or("");
    let all = TEXTS.iter().chain(DATES).chain(NEVER_REQUIRED).chain(OTHERS);
    all.copied().find(|t| given.eq_ignore_ascii_case(t)).unwrap_or("text")
}

fn has_text(n: Node) -> bool {
    n.items().any(|c| matches!(c.kind(), Kind::String | Kind::CData) && !c.text().unwrap_or("").is_empty())
}

/// Whether text starts with a letter of a script written from the right: `None` if there is no letter.
fn first_letter(text: &str) -> Option<bool> {
    text.chars().find_map(|c| match c {
        '\u{200E}' => Some(false),
        '\u{200F}' | '\u{61C}' => Some(true),
        c if !c.is_alphabetic() => None,
        '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}' => Some(true),
        '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}' => Some(true),
        _ => Some(false),
    })
}

/// Whether a language tag is in a range, as RFC 4647's extended filtering has it.
fn in_range(range: &str, tag: &str) -> bool {
    if range.is_empty() || tag.is_empty() {
        return range.is_empty() && tag.is_empty();
    }
    let good = |t: &str| t.split('-').all(|s| (1..=8).contains(&s.len()));
    if !good(tag) || !good(range) {
        return false;
    }
    let mut tags = tag.split('-');
    for (i, r) in range.split('-').enumerate() {
        if i > 0 && r == "*" {
            continue;
        }
        loop {
            let Some(t) = tags.next() else { return false };
            if r == "*" || r.eq_ignore_ascii_case(t) {
                break;
            }
            if i == 0 || t.len() == 1 {
                return false;
            }
        }
    }
    true
}

impl<'s, 'a> Search<'s, 'a> {
    /// The element's name, if it is one of HTML's.
    fn html(&mut self, e: El<'a>) -> Option<&'a str> {
        self.is_html(e).then_some(e.local)
    }

    fn up(&self, n: Node<'a>) -> Option<El<'a>> {
        n.parent().and_then(El::of)
    }

    /// What `own` finds at the element or at the nearest one around it. Each is asked once, however many are in it: a page may
    /// be thousands of elements deep.
    fn nearest<T: Copy>(
        &mut self,
        e: El<'a>,
        known: for<'m> fn(&'m mut Search<'s, 'a>) -> &'m mut Known<T>,
        own: fn(&mut Search<'s, 'a>, El<'a>) -> Option<T>,
    ) -> Option<T> {
        let mut way = Vec::new();
        let mut at = Some(e);
        let mut found = None;
        while let Some(e) = at {
            let id = e.node.id();
            if let Some(&before) = known(self).get(&id) {
                found = before;
                break;
            }
            way.push(id);
            found = own(self, e);
            if found.is_some() {
                break;
            }
            at = self.up(e.node);
        }
        known(self).extend(way.into_iter().map(|id| (id, found)));
        found
    }

    pub(super) fn state(&mut self, state: State, e: El<'a>) -> bool {
        let n = e.node;
        let tag = self.html(e);
        match state {
            State::Root => self.is_root(n),
            State::Scope => match self.scope {
                Some(s) => s == n.id(),
                None => self.is_root(n),
            },
            State::Empty => !has_text(n) && !n.items().any(|c| c.kind() == Kind::Element),
            State::AnyLink | State::Link => match tag {
                Some(tag) => matches!(tag, "a" | "area") && n.attr("href").is_some(),
                None => {
                    e.local == "a" && self.space(e) == Some(HtmlNamespace::Svg.uri()) && {
                        n.attrs().any(|(name, _)| name == "href" || name.ends_with(":href"))
                    }
                }
            },
            State::Checked => match tag {
                Some("input") => matches!(input_type(n), "checkbox" | "radio") && n.attr("checked").is_some(),
                Some("option") => self.is_selected(e),
                _ => false,
            },
            State::Enabled => {
                let can = matches!(
                    tag,
                    Some("button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset")
                );
                can && !self.is_disabled(e)
            }
            State::Disabled => self.is_disabled(e),
            State::Required | State::Optional => {
                let required =
                    n.attr("required").is_some() && !(tag == Some("input") && NEVER_REQUIRED.contains(&input_type(n)));
                matches!(tag, Some("input" | "select" | "textarea")) && required == (state == State::Required)
            }
            State::ReadWrite => self.is_writable(e),
            State::ReadOnly => !self.is_writable(e),
            State::PlaceholderShown => {
                n.attr("placeholder").is_some()
                    && match tag {
                        Some("input") => TEXTS.contains(&input_type(n)) && n.attr("value").unwrap_or("").is_empty(),
                        Some("textarea") => !has_text(n),
                        _ => false,
                    }
            }
            // A page's own elements are defined by its scripts.
            State::Defined => tag.is_none_or(|t| !t.contains('-')) && n.attr("is").is_none(),
            State::Open => matches!(tag, Some("details" | "dialog")) && n.attr("open").is_some(),
            State::Heading => self.heading_level(e).is_some(),
        }
    }

    pub(super) fn heading_level(&mut self, e: El<'a>) -> Option<i32> {
        match self.html(e)?.as_bytes() {
            [b'h', d @ b'1'..=b'6'] => Some(i32::from(d - b'0')),
            _ => None,
        }
    }

    fn is_disabled(&mut self, e: El<'a>) -> bool {
        let n = e.node;
        let (own, fields) = match self.html(e) {
            Some("button" | "input" | "select" | "textarea" | "fieldset") => (n.attr("disabled").is_some(), true),
            Some("optgroup") => (n.attr("disabled").is_some(), false),
            Some("option") => {
                let group = self.up(n).filter(|p| self.html(*p) == Some("optgroup"));
                (n.attr("disabled").is_some() || group.is_some_and(|g| g.node.attr("disabled").is_some()), false)
            }
            _ => return false,
        };
        if own || !fields {
            return own;
        }
        // In a disabled fieldset, but not in its first legend
        let barred = |s: &mut Search<'s, 'a>, inner: El<'a>| {
            let outer = s.up(inner.node)?;
            let bars = s.html(outer) == Some("fieldset")
                && outer.node.attr("disabled").is_some()
                && !(s.html(inner) == Some("legend") && s.first_legend(outer) == Some(inner.node.id()));
            bars.then_some(true)
        };
        self.nearest(e, |s| &mut s.barred, barred).is_some()
    }

    fn first_legend(&mut self, fieldset: El<'a>) -> Option<NodeId> {
        let id = fieldset.node.id();
        if let Some(&known) = self.chosen.get(&id) {
            return known;
        }
        let legend = fieldset.node.items().filter_map(El::of).find(|c| self.html(*c) == Some("legend"));
        let found = legend.map(|l| l.node.id());
        self.chosen.insert(id, found);
        found
    }

    /// Whether an option is, when nobody has touched the page.
    fn is_selected(&mut self, e: El<'a>) -> bool {
        let given = e.node.attr("selected").is_some();
        let select = self.nearest(e, |s| &mut s.selects, |s, e| (s.html(e) == Some("select")).then_some(e));
        let Some(select) = select.filter(|s| s.node.attr("multiple").is_none()) else { return given };
        let id = select.node.id();
        let known = self.chosen.get(&id).copied();
        let chosen = known.unwrap_or_else(|| {
            // Of several the last one is, and where there is none the first that can be.
            let (mut last, mut first) = (None, None);
            let mut stack = vec![select.node.items()];
            while let Some(rest) = stack.last_mut() {
                let Some(n) = rest.next() else {
                    stack.pop();
                    continue;
                };
                let Some(c) = El::of(n) else { continue };
                if self.html(c) == Some("option") {
                    if n.attr("selected").is_some() {
                        last = Some(n.id());
                    }
                    if first.is_none() && !self.is_disabled(c) {
                        first = Some(n.id());
                    }
                }
                stack.push(n.items());
            }
            let size = select.node.attr("size").and_then(|s| s.trim().parse().ok()).unwrap_or(1u32);
            let found = last.or(first.filter(|_| size <= 1));
            self.chosen.insert(id, found);
            found
        });
        chosen == Some(e.node.id())
    }

    fn is_writable(&mut self, e: El<'a>) -> bool {
        let n = e.node;
        let can = match self.html(e) {
            Some("input") => {
                let t = input_type(n);
                TEXTS.contains(&t) || DATES.contains(&t)
            }
            Some("textarea") => true,
            _ => {
                let own = |s: &mut Search<'s, 'a>, e: El<'a>| {
                    let edit = e.node.attr("contenteditable").filter(|_| s.is_html(e))?;
                    match edit.to_ascii_lowercase().as_str() {
                        "" | "true" | "plaintext-only" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    }
                };
                return self.nearest(e, |s| &mut s.edited, own).unwrap_or(false);
            }
        };
        can && n.attr("readonly").is_none() && !self.is_disabled(e)
    }

    pub(super) fn lang(&mut self, ranges: &[(String, bool)], e: El<'a>) -> bool {
        let own = |s: &mut Search<'s, 'a>, e: El<'a>| {
            let html = s.is_html(e);
            // (in an HTML document, `xml:lang` is nothing special on HTML's own elements)
            let xml = e.node.attr("xml:lang").filter(|_| e.node.html_namespace() != Some(HtmlNamespace::Html));
            xml.or_else(|| e.node.attr("lang").filter(|_| html))
        };
        let tag = self.nearest(e, |s| &mut s.langs, own).unwrap_or_else(|| self.page_language());
        ranges.iter().any(|(range, _)| in_range(range, tag))
    }

    /// What a `<meta http-equiv=content-language>` says, or nothing.
    fn page_language(&mut self) -> &'a str {
        if let Some(l) = self.language {
            return l;
        }
        let mut found = "";
        let mut stack: Vec<_> = self.doc.node(self.doc.root()).into_iter().map(|n| n.items()).collect();
        while let Some(rest) = stack.last_mut() {
            let Some(n) = rest.next() else {
                stack.pop();
                continue;
            };
            let Some(e) = El::of(n) else { continue };
            let says = n.attr("http-equiv").is_some_and(|h| h.eq_ignore_ascii_case("content-language"));
            if says && self.html(e) == Some("meta") {
                let content = n.attr("content").unwrap_or("");
                let word = content.split_ascii_whitespace().next().unwrap_or("");
                if !content.contains(',') && !word.is_empty() {
                    found = word;
                }
            }
            if self.html(e) != Some("template") {
                stack.push(n.items());
            }
        }
        self.language = Some(found);
        found
    }

    /// Whether the element's text goes this way.
    pub(super) fn dir(&mut self, dir: &str, e: El<'a>) -> bool {
        let rtl = dir.eq_ignore_ascii_case("rtl");
        if !rtl && !dir.eq_ignore_ascii_case("ltr") {
            return false;
        }
        self.nearest(e, |s| &mut s.ways, |s, e| s.own_dir(e)).unwrap_or(false) == rtl
    }

    /// Whether the element itself says that its text goes from the right.
    fn own_dir(&mut self, e: El<'a>) -> Option<bool> {
        let tag = self.html(e)?;
        let n = e.node;
        let given = n.attr("dir").unwrap_or("");
        if given.eq_ignore_ascii_case("ltr") {
            return Some(false);
        }
        if given.eq_ignore_ascii_case("rtl") {
            return Some(true);
        }
        let auto = given.eq_ignore_ascii_case("auto");
        if !auto && tag != "bdi" {
            // (telephone numbers go from the left wherever they are)
            return (tag == "input" && input_type(n) == "tel").then_some(false);
        }
        if let Some(&known) = self.dirs.get(&n.id()) {
            return known;
        }
        let found = match tag {
            "input" => {
                let t = input_type(n);
                let text = TEXTS.contains(&t) || matches!(t, "hidden" | "submit" | "reset" | "button");
                let value = n.attr("value").filter(|_| text && t != "number").unwrap_or("");
                Some(first_letter(value).unwrap_or(false))
            }
            "textarea" => Some(n.items().find_map(|c| first_letter(c.text()?)).unwrap_or(false)),
            _ => Some(self.text_dir(n).unwrap_or(false)),
        };
        self.dirs.insert(n.id(), found);
        found
    }

    /// Which way the first letter goes, passing over what has a direction of its own.
    fn text_dir(&mut self, n: Node<'a>) -> Option<bool> {
        let mut stack = vec![n.items()];
        while let Some(rest) = stack.last_mut() {
            let Some(n) = rest.next() else {
                stack.pop();
                continue;
            };
            if let Kind::String | Kind::CData = n.kind() {
                if let Some(found) = first_letter(n.text().unwrap_or("")) {
                    return Some(found);
                }
            }
            let Some(e) = El::of(n) else { continue };
            let known = |d: &str| ["ltr", "rtl", "auto"].iter().any(|k| d.eq_ignore_ascii_case(k));
            let tag = self.html(e);
            let own = matches!(tag, Some("bdi" | "script" | "style" | "textarea" | "template"));
            if !own && !(tag.is_some() && n.attr("dir").is_some_and(known)) {
                stack.push(n.items());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_in_order_for_its_search() {
        assert!(ANY_CASE.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn languages_are_filtered_as_rfc_4647_says() {
        for (range, tag, want) in [
            ("de-*-DE", "de-DE", true),
            ("de-*-DE", "de-Latn-DE-1996", true),
            ("de-*-DE", "de-x-DE", false),
            ("de-*-DE", "de-Deva", false),
            ("*", "de", true),
            ("*", "", false),
            ("", "", true),
            ("", "de", false),
            ("en", "eng", false),
            ("*-CH", "de-CH", true),
        ] {
            assert_eq!(in_range(range, tag), want, "{range} {tag}");
        }
    }
}
