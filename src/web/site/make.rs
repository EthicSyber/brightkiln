//! Making the pages: which are under which, what is in them, and where their links lead.

use std::collections::{HashMap, HashSet};

use super::check::{Checker, Problem, ProblemKind, Report};
use super::view::{Heading, PageView};
use super::{address, walk, words, Content, Site, SitePage};
use crate::data::{DataError, Document, Kind, Node, Value};
use crate::web::address::addresses;
use crate::web::css::{Token, Tokens};
use crate::web::html::add_child;
use crate::web::slug::Slugs;
use crate::web::url::percent_decode;

/// How long a description made from a paragraph is.
const ABOUT: usize = 200;
/// How deep pages may be under each other.
const DEEPEST: usize = 100;

pub(super) struct Body {
    pub doc: Document,
    pub headings: Vec<Heading>,
    pub description: String,
    pub ids: HashSet<String>,
}

/// Everything that is known before the first page is made.
pub(super) struct Plan<'a> {
    pub site: &'a Site,
    pub bodies: Vec<Body>,
    /// The page that each is under.
    above: Vec<Option<usize>>,
    /// The pages in the menu under each, and under none.
    pub under: Vec<Vec<usize>>,
    pub top: Vec<usize>,
    /// The pages before and after each.
    pub around: Vec<(Option<usize>, Option<usize>)>,
    /// The pages, and the files, that come from a source.
    sources: HashMap<&'a str, Vec<usize>>,
    files: HashMap<&'a str, &'a str>,
    pub has_home: bool,
    problems: Vec<Problem>,
}

pub(super) struct MadePage {
    pub html: String,
    pub links: Vec<String>,
    pub ids: HashSet<String>,
}

pub(super) struct Made<'a> {
    pub plan: Plan<'a>,
    pub pages: Vec<String>,
    pub report: Report,
}

impl Site {
    pub(super) fn make(&self) -> Result<Made<'_>, DataError> {
        let plan = Plan::new(self)?;
        let mut problems = plan.problems.clone();
        let (mut pages, mut links, mut ids) = (Vec::new(), Vec::new(), Vec::new());
        for at in 0..self.pages.len() {
            let made = plan.page(at, &mut problems)?;
            pages.push(made.html);
            links.push(made.links);
            ids.push(made.ids);
        }
        let mut checker = Checker::new(self, &ids);
        checker.clashes();
        for (page, links) in self.pages.iter().zip(&links) {
            links.iter().for_each(|l| checker.follow(&page.address, l));
        }
        for f in self.files.iter().filter(|f| f.address.ends_with(".css")) {
            let bytes = f.content.read()?;
            for l in css_links(&String::from_utf8_lossy(&bytes)) {
                // (`#a` in a style sheet is of the page that uses it)
                if !l.starts_with('#') {
                    checker.follow(&f.address, &l);
                }
            }
        }
        let mut report = checker.done();
        problems.append(&mut report.problems);
        let place = |p: &Problem| self.pages.iter().position(|q| p.place[1..] == q.address).unwrap_or(usize::MAX);
        problems.sort_by_cached_key(place);
        report.problems = problems;
        Ok(Made { plan, pages, report })
    }
}

impl Content {
    pub(super) fn read(&self) -> Result<Vec<u8>, DataError> {
        match self {
            Content::Bytes(b) => Ok(b.to_vec()),
            Content::Path(p) => std::fs::read(p).map_err(|e| DataError::io(format!("{}: {e}", p.display()))),
        }
    }
}

/// The error with the page it is about.
fn on(page: &SitePage, mut e: DataError) -> DataError {
    e.message = format!("the page /{}: {}", page.address, e.message);
    e
}

impl<'a> Plan<'a> {
    pub(super) fn new(site: &'a Site) -> Result<Plan<'a>, DataError> {
        let mut by_address: HashMap<&str, usize> = HashMap::new();
        let mut sources: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, p) in site.pages.iter().enumerate() {
            by_address.entry(&p.address).or_insert(i);
            if let Some(s) = &p.source {
                sources.entry(s).or_default().push(i);
            }
        }
        let files = site.files.iter().filter_map(|f| Some((f.source.as_deref()?, f.address.as_str()))).collect();
        let bodies = site.pages.iter().map(|p| body(p).map_err(|e| on(p, e))).collect::<Result<Vec<_>, _>>()?;
        let mut plan = Plan {
            site,
            bodies,
            above: Vec::new(),
            under: vec![Vec::new(); site.pages.len()],
            top: Vec::new(),
            around: vec![(None, None); site.pages.len()],
            sources,
            files,
            has_home: by_address.contains_key(""),
            problems: Vec::new(),
        };
        plan.menu(&by_address)?;
        Ok(plan)
    }

    /// Finds which pages are under which, and the order they are read in.
    fn menu(&mut self, by_address: &HashMap<&str, usize>) -> Result<(), DataError> {
        let pages = &self.site.pages;
        for (i, p) in pages.iter().enumerate() {
            let shown = |a: &str| by_address.get(a).copied().filter(|j| *j != i && pages[*j].in_menu);
            let above = match &p.under {
                Some(a) if *a == p.address => None,
                Some(a) => {
                    let found = shown(a);
                    if found.is_none() {
                        self.problems.push(Problem::new(&p.address, a, ProblemKind::NotInMenu));
                    }
                    found
                }
                None => {
                    let mut rest = p.address.strip_suffix('/').unwrap_or(&p.address);
                    loop {
                        let Some(end) = rest.rfind('/') else { break None };
                        if let Some(found) = shown(&rest[..=end]) {
                            break Some(found);
                        }
                        rest = &rest[..end];
                    }
                }
            };
            self.above.push(above);
        }
        // (`under` can make a ring; longer than any way up that is allowed is as bad)
        for (i, p) in pages.iter().enumerate() {
            let (mut at, mut steps) = (self.above[i], 0);
            while let Some(j) = at {
                steps += 1;
                if steps > DEEPEST {
                    let why = "is under itself, or more than 100 deep under other pages";
                    return Err(DataError::plain(format!("the page /{} {why}", p.address)));
                }
                at = self.above[j];
            }
        }
        for i in (0..pages.len()).filter(|i| pages[*i].in_menu) {
            match self.above[i] {
                Some(j) => self.under[j].push(i),
                None => self.top.push(i),
            }
        }
        let first = |i: &usize| pages[*i].in_menu && (self.above[*i].is_none() || pages[*i].starts_part);
        for start in (0..pages.len()).filter(first) {
            let (mut before, mut work) = (None, vec![start]);
            while let Some(i) = work.pop() {
                self.around[i].0 = before;
                if let Some(b) = before.replace(i) {
                    self.around[b].1 = Some(i);
                }
                work.extend(self.under[i].iter().rev().filter(|j| !pages[**j].starts_part));
            }
        }
        Ok(())
    }

    /// The pages above one, from the outermost.
    pub(super) fn above(&self, at: usize) -> Vec<usize> {
        let mut out: Vec<usize> = std::iter::successors(self.above[at], |i| self.above[*i]).collect();
        out.reverse();
        out
    }

    /// Makes a page: its text in its layout, with links that work where it will be.
    pub(super) fn page(&self, at: usize, problems: &mut Vec<Problem>) -> Result<MadePage, DataError> {
        let page = &self.site.pages[at];
        self.lay_out(at, problems).map_err(|e| on(page, e))
    }

    fn lay_out(&self, at: usize, problems: &mut Vec<Problem>) -> Result<MadePage, DataError> {
        let page = &self.site.pages[at];
        let sourced = match &page.source {
            Some(source) => {
                let mut doc = self.bodies[at].doc.clone();
                let mut failed = None;
                rewrite(&mut doc, |link| {
                    self.source_link(at, source, link, problems).unwrap_or_else(|e| {
                        failed.get_or_insert(e);
                        None
                    })
                })?;
                if let Some(e) = failed {
                    return Err(e);
                }
                Some(doc)
            }
            None => None,
        };
        let view = PageView { plan: self, at, body: sourced.as_ref().unwrap_or(&self.bodies[at].doc) };
        let mut doc = match &self.site.layout {
            Some(make) => make(&view)?,
            None => view.plain()?,
        };
        if !self.site.head.is_empty() {
            let head = doc.query("head")?.map(|n| n.id());
            let head = head.ok_or_else(|| DataError::plain("its layout has no <head>"))?;
            for e in &self.site.head {
                add_child(&mut doc, head, e.clone())?;
            }
        }
        rewrite(&mut doc, |link| {
            let (to, rest) = split(link.trim().strip_prefix("site:")?);
            let way = self.site.way(&page.address, &decoded(to));
            Some(if to == page.address && rest.starts_with('#') { rest.to_string() } else { way + rest })
        })?;
        // (the address of a page's picture for other sites has to be whole)
        let metas: Vec<_> = doc
            .query_all("meta[content^='site:']")?
            .iter()
            .map(|n| (n.id(), n.attr("content")))
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|(id, c)| Some((id, c?.strip_prefix("site:")?.to_string())))
            .collect();
        for (id, content) in metas {
            let (to, rest) = split(&content);
            let url = self.site.url(&decoded(to)) + rest;
            doc.set_attr(id, "content", &url)?;
        }
        if let Err(e) = doc.check_html(doc.root()) {
            problems.push(Problem::new(&page.address, &e.message, ProblemKind::OtherTree));
        }
        let (links, ids) =
            found_in(&doc, |id| problems.push(Problem::new(&page.address, &format!("#{id}"), ProblemKind::TwoPlaces)));
        Ok(MadePage { html: doc.to_html_exact(doc.root())?, links, ids })
    }

    /// Where a link leads that starts from the file its page came from.
    fn source_link(
        &self,
        at: usize,
        source: &str,
        link: &str,
        problems: &mut Vec<Problem>,
    ) -> Result<Option<String>, DataError> {
        let link = link.trim();
        if link.is_empty() || link.starts_with('/') || link.starts_with('?') || has_scheme(link) {
            return Ok(None);
        }
        let (path, rest) = split(link);
        let place = rest.find('#').map_or("", |i| &rest[i + 1..]);
        let file = match path.is_empty() {
            true => Some(source.to_string()),
            false => address::beside(source, &decoded(path)),
        };
        let site = |to: &str| Some(format!("site:{}{rest}", address::encoded(to)));
        if let Some(file) = &file {
            if let Some(pages) = self.sources.get(file.as_str()) {
                let has = |i: &&usize| self.bodies[**i].ids.contains(&decoded(place));
                // (a place that is on none is told where the link would have led)
                let own = path.is_empty().then_some(&at);
                let to = pages.iter().filter(|i| **i == at).chain(pages).find(has).or(own).or(pages.first());
                let Some(to) = to else { return Ok(None) };
                return Ok(if *to == at && !place.is_empty() {
                    Some(rest.to_string())
                } else {
                    site(&self.site.pages[*to].address)
                });
            }
            if let Some(to) = self.files.get(file.as_str()) {
                return Ok(site(to));
            }
            let find = self.site.elsewhere.as_ref();
            if let Some(to) = find.map(|find| find(file, &decoded(place))).transpose()?.flatten() {
                return Ok(Some(to));
            }
        }
        problems.push(Problem::new(&self.site.pages[at].address, link, ProblemKind::NoSource));
        // (one mistake is told once)
        Ok(Some(self.site.url("")))
    }
}

/// What is before a link's `?` or `#`, and the rest.
fn split(link: &str) -> (&str, &str) {
    link.split_at(link.find(['?', '#']).unwrap_or(link.len()))
}

pub(super) fn decoded(text: &str) -> String {
    String::from_utf8_lossy(&percent_decode(text)).into_owned()
}

fn has_scheme(link: &str) -> bool {
    let name = link.split([':', '/', '?', '#']).next().unwrap_or("");
    link[name.len()..].starts_with(':') && name.starts_with(|c: char| c.is_ascii_alphabetic())
}

pub(super) fn is_heading(n: &Node) -> Option<u8> {
    let b = n.name()?.as_bytes();
    let own = n.html_namespace() == Some(crate::data::HtmlNamespace::Html);
    (own && b.len() == 2 && b[0] == b'h' && (b'1'..=b'6').contains(&b[1])).then(|| b[1] - b'0')
}

/// A page's own text, with an `id` on each heading.
fn body(page: &SitePage) -> Result<Body, DataError> {
    let made = page.body.to_document()?;
    let mut doc = Document::new();
    let root = doc.root();
    doc.set(root, Value::Array(Vec::new()))?;
    let inside = made.node(made.root()).and_then(|r| r.at(0));
    for n in inside.iter().flat_map(|d| d.items()) {
        doc.push_copy(root, &made, n.id())?;
    }
    let (mut slugs, mut found, mut about) = (Slugs::default(), Vec::new(), String::new());
    walk(
        &doc,
        |_| true,
        |n, left| {
            if left || n.kind() != Kind::Element {
                return;
            }
            n.attr("id").into_iter().for_each(|id| slugs.take(id));
            if let Some(level) = is_heading(&n) {
                found.push((n.id(), n.attr("id").map(String::from), level, words(&n.text_content())));
            } else if about.is_empty() && n.name() == Some("p") {
                about = words(&n.text_content());
            }
        },
    );
    let mut headings = Vec::new();
    for (node, id, level, text) in found {
        let id = match id {
            Some(id) => id,
            None => {
                let named = text.contains(|c: char| c.is_alphanumeric());
                let id = slugs.give(if named { &text } else { "section" });
                doc.set_attr(node, "id", &id)?;
                id
            }
        };
        headings.push(Heading { id, level, text });
    }
    let (_, ids) = found_in(&doc, |_| {});
    let description = page.description.clone().unwrap_or_else(|| shortened(about));
    Ok(Body { doc, headings, description, ids })
}

/// The start of a text, to the end of a word.
fn shortened(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(ABOUT) {
        let end = text[..end].rfind(' ').unwrap_or(end);
        text.truncate(end);
        text.push('…');
    }
    text
}

enum Has {
    One,
    /// Several, as in `srcset`.
    Several,
}

/// Whether an attribute has an address that leads somewhere.
fn link_in(n: &Node, name: &str) -> Option<Has> {
    let e = n.name()?;
    match name {
        "href" | "xlink:href" | "src" | "poster" | "formaction" => Some(Has::One),
        "srcset" | "imagesrcset" => Some(Has::Several),
        "action" if e == "form" => Some(Has::One),
        "data" if e == "object" => Some(Has::One),
        "cite" if matches!(e, "blockquote" | "q" | "ins" | "del") => Some(Has::One),
        "background" if matches!(e, "body" | "table" | "td" | "th" | "tr") => Some(Has::One),
        _ => None,
    }
}

/// Puts other addresses in a document's links.
fn rewrite(doc: &mut Document, mut other: impl FnMut(&str) -> Option<String>) -> Result<(), DataError> {
    let mut changes = Vec::new();
    walk(
        doc,
        |_| true,
        |n, left| {
            for (name, value) in n.attrs().filter(|_| !left) {
                let new = match link_in(&n, name) {
                    Some(Has::One) => other(value),
                    Some(Has::Several) => {
                        let (mut out, mut from, mut any) = (String::new(), 0, false);
                        for a in addresses(value) {
                            // (each is a part of the value, in its order)
                            let start = from + value[from..].find(a).unwrap_or(0);
                            let to = other(a);
                            any |= to.is_some();
                            out.push_str(&value[from..start]);
                            out.push_str(to.as_deref().unwrap_or(a));
                            from = start + a.len();
                        }
                        any.then(|| out + &value[from..])
                    }
                    None => None,
                };
                new.into_iter().for_each(|v| changes.push((n.id(), name.to_string(), v)));
            }
        },
    );
    changes.into_iter().try_for_each(|(id, name, value)| doc.set_attr(id, &name, &value))
}

/// The links of a page, its places, and by `twice` those that are there again.
fn found_in(doc: &Document, mut twice: impl FnMut(&str)) -> (Vec<String>, HashSet<String>) {
    let (mut links, mut ids) = (Vec::new(), HashSet::new());
    let mut names = Vec::new();
    walk(
        doc,
        |_| true,
        |n, left| {
            if left {
                return;
            }
            for (name, value) in n.attrs() {
                match (link_in(&n, name), name) {
                    (Some(Has::One), _) => links.push(value.trim().to_string()),
                    (Some(Has::Several), _) => links.extend(addresses(value).into_iter().map(String::from)),
                    (None, "id") if !value.is_empty() && !ids.insert(value.to_string()) => twice(value),
                    (None, "name") if n.name() == Some("a") => names.push(value.to_string()),
                    (None, "style") => links.extend(css_links(value)),
                    _ => {}
                }
            }
            if n.name() == Some("style") {
                links.extend(css_links(&n.text_content()));
            }
        },
    );
    ids.extend(names);
    (links, ids)
}

/// The addresses in a style sheet: `url(…)`, and what `@import` names.
fn css_links(text: &str) -> Vec<String> {
    let (mut out, mut wanted) = (Vec::new(), false);
    if text.contains(['(', '@']) {
        for (token, _) in Tokens::new(text) {
            wanted = match token {
                Token::Url(a) => {
                    out.push(a);
                    false
                }
                Token::String(a) => {
                    out.extend(wanted.then_some(a));
                    false
                }
                Token::Function(name) => name.eq_ignore_ascii_case("url"),
                Token::AtKeyword(name) => name.eq_ignore_ascii_case("import"),
                Token::Whitespace => wanted,
                _ => false,
            };
        }
    }
    out
}
