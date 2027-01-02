//! Blocks and their text as HTML, written as CommonMark's examples have it.

use std::borrow::Cow;

use super::block::{Align, Blocks, Kind as Block};
use super::inline::{self, Kind, Node, Shared};
use super::{link, Markdown};
use crate::data::DataError;
use crate::web::formula;
use crate::web::slug::Slugs;

/// What definitions may add to any text.
const BUDGET: usize = 100_000;

pub(super) fn html(opts: &Markdown, text: &str) -> Result<String, DataError> {
    if text.len() as u64 > opts.limits.max_input {
        return Err(DataError::plain(format!("the text is longer than the limit of {} bytes", opts.limits.max_input)));
    }
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let text = if text.contains('\0') { Cow::Owned(text.replace('\0', "\u{FFFD}")) } else { Cow::Borrowed(text) };
    let blocks = Blocks::read(&text, opts);
    let mut out = Writer {
        shared: Shared { opts, refs: &blocks.refs, budget: BUDGET.max(text.len()) },
        blocks: &blocks,
        out: String::with_capacity(text.len() + text.len() / 4),
        ids: Slugs::default(),
        nodes: blocks.all.len(),
    };
    out.count(0)?;
    out.blocks()?;
    Ok(out.out)
}

struct Writer<'a> {
    shared: Shared<'a>,
    blocks: &'a Blocks<'a>,
    out: String,
    /// The headings' names, and how often each was wanted.
    ids: Slugs,
    nodes: usize,
}

enum Step {
    Open(usize),
    Close(usize),
}

fn escape(out: &mut String, s: &str) {
    let mut from = 0;
    for (i, b) in s.bytes().enumerate() {
        let to = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => continue,
        };
        out.push_str(&s[from..i]);
        out.push_str(to);
        from = i + 1;
    }
    out.push_str(&s[from..]);
}

impl<'a> Writer<'a> {
    fn count(&mut self, more: usize) -> Result<(), DataError> {
        self.nodes += more;
        if self.nodes > self.shared.opts.limits.max_nodes {
            let max = self.shared.opts.limits.max_nodes;
            return Err(DataError::plain(format!("the text has more than the limit of {max} nodes")));
        }
        Ok(())
    }

    /// Starts a new line, if this one has something on it.
    fn line(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn blocks(&mut self) -> Result<(), DataError> {
        let mut work = vec![Step::Open(0)];
        while let Some(step) = work.pop() {
            match step {
                Step::Open(id) => {
                    if self.open(id)? {
                        work.push(Step::Close(id));
                        work.extend(self.blocks.all[id].children.iter().rev().map(|c| Step::Open(*c)));
                    }
                }
                Step::Close(id) => self.close(id),
            }
        }
        Ok(())
    }

    /// Writes the start of a block, or all of it (then false).
    fn open(&mut self, id: usize) -> Result<bool, DataError> {
        let b = &self.blocks.all[id];
        match &b.kind {
            Block::Document => return Ok(true),
            Block::Quote => {
                self.line();
                self.out.push_str("<blockquote>\n");
                return Ok(true);
            }
            Block::List(list) => {
                self.line();
                match list.start {
                    None => self.out.push_str("<ul>\n"),
                    Some(1) => self.out.push_str("<ol>\n"),
                    Some(n) => self.out.push_str(&format!("<ol start=\"{n}\">\n")),
                }
                return Ok(true);
            }
            Block::Item(_) => {
                self.out.push_str("<li>");
                return Ok(true);
            }
            Block::Table(_) => {
                self.line();
                self.out.push_str("<table>\n<thead>\n");
                return Ok(true);
            }
            Block::Row => {
                if self.row_number(id) == 1 {
                    self.out.push_str("<tbody>\n");
                }
                self.out.push_str("<tr>\n");
                return Ok(true);
            }
            Block::Cell => self.cell(id)?,
            Block::Paragraph if b.text.trim_matches([' ', '\t', '\n']).is_empty() => {}
            Block::Paragraph => {
                let parent = &self.blocks.all[b.parent];
                let tight = matches!(self.blocks.all[parent.parent].kind, Block::List(l) if l.tight)
                    && matches!(parent.kind, Block::Item(_));
                if !tight {
                    self.line();
                    self.out.push_str("<p>");
                }
                let mut text = b.text.trim_matches([' ', '\t', '\n']);
                if self.shared.opts.task_lists && matches!(parent.kind, Block::Item(_)) && parent.children[0] == id {
                    if let Some((done, rest)) = task(text) {
                        let checked = if done { "checked=\"\" " } else { "" };
                        self.out.push_str(&format!("<input {checked}disabled=\"\" type=\"checkbox\"> "));
                        text = rest;
                    }
                }
                self.text(text)?;
                if !tight {
                    self.out.push_str("</p>\n");
                }
            }
            Block::Heading(level) => {
                self.line();
                let nodes = self.read(b.text.trim_matches([' ', '\t', '\n']))?;
                let text = b.text.trim_matches([' ', '\t', '\n']);
                if self.shared.opts.heading_ids {
                    let id = self.ids.give(&plain(text, &nodes, 0, false));
                    self.out.push_str(&format!("<h{level} id=\""));
                    escape(&mut self.out, &id);
                    self.out.push_str("\">");
                } else {
                    self.out.push_str(&format!("<h{level}>"));
                }
                self.inlines(text, &nodes)?;
                self.out.push_str(&format!("</h{level}>\n"));
            }
            Block::Code(fence) => {
                self.line();
                let info = fence.as_ref().map_or("", |f| f.info.as_str());
                let made = self.shared.opts.code_blocks.as_ref().map(|make| make(info, &b.text)).transpose()?;
                if let Some(html) = made.flatten() {
                    self.out.push_str(&html);
                    self.out.push('\n');
                    return Ok(false);
                }
                if self.shared.opts.formulas && info.split_ascii_whitespace().next() == Some("math") {
                    self.formula(&b.text, &b.text, true)?;
                    self.out.push('\n');
                    return Ok(false);
                }
                self.out.push_str("<pre><code");
                if let Some(language) = info.split_ascii_whitespace().next() {
                    self.out.push_str(" class=\"language-");
                    escape(&mut self.out, language);
                    self.out.push('"');
                }
                self.out.push('>');
                escape(&mut self.out, &b.text);
                self.out.push_str("</code></pre>\n");
            }
            Block::Formula(_) => {
                self.line();
                self.formula(&b.text, &format!("$${}$$", b.text), true)?;
                self.out.push('\n');
            }
            Block::Html(_) => {
                self.line();
                self.out.push_str(&b.text);
                self.line();
            }
            Block::Break => {
                self.line();
                self.out.push_str("<hr />\n");
            }
        }
        Ok(false)
    }

    fn close(&mut self, id: usize) {
        match &self.blocks.all[id].kind {
            Block::Quote => {
                self.line();
                self.out.push_str("</blockquote>\n");
            }
            Block::List(list) => {
                self.line();
                self.out.push_str(if list.start.is_some() { "</ol>\n" } else { "</ul>\n" });
            }
            Block::Item(_) => self.out.push_str("</li>\n"),
            Block::Table(_) => {
                let rows = self.blocks.all[id].children.len();
                self.out.push_str(if rows > 1 { "</tbody>\n</table>\n" } else { "</table>\n" });
            }
            Block::Row => {
                self.out.push_str("</tr>\n");
                if self.row_number(id) == 0 {
                    self.out.push_str("</thead>\n");
                }
            }
            _ => {}
        }
    }

    /// 0 for a table's head, 1 for the first row under it, 2 for all others.
    fn row_number(&self, id: usize) -> usize {
        let rows = &self.blocks.all[self.blocks.all[id].parent].children;
        rows.iter().take(2).position(|r| *r == id).unwrap_or(2)
    }

    fn cell(&mut self, id: usize) -> Result<(), DataError> {
        let b = &self.blocks.all[id];
        let row = &self.blocks.all[b.parent];
        let tag = if self.row_number(b.parent) == 0 { "th" } else { "td" };
        // (a table's cells are made one after the other)
        let column = id - row.children[0];
        let align = match &self.blocks.all[row.parent].kind {
            Block::Table(aligns) => aligns.get(column).copied().unwrap_or(Align::None),
            _ => Align::None,
        };
        let align = match align {
            Align::None => "",
            Align::Left => " align=\"left\"",
            Align::Center => " align=\"center\"",
            Align::Right => " align=\"right\"",
        };
        self.out.push_str(&format!("<{tag}{align}>"));
        self.text(&b.text)?;
        self.out.push_str(&format!("</{tag}>\n"));
        Ok(())
    }

    /// Writes a formula; `source` is how it is written in the text, for one that cannot be read.
    fn formula(&mut self, tex: &str, source: &str, display: bool) -> Result<(), DataError> {
        let html = formula::mathml(tex, display).unwrap_or_else(|e| formula::failed(source, &e));
        self.count(html.matches("</").count())?;
        self.out.push_str(&html);
        Ok(())
    }

    fn read(&mut self, text: &'a str) -> Result<Vec<Node>, DataError> {
        let nodes = inline::read(text, &mut self.shared);
        self.count(nodes.len())?;
        Ok(nodes)
    }

    fn text(&mut self, text: &'a str) -> Result<(), DataError> {
        let nodes = self.read(text)?;
        self.inlines(text, &nodes)
    }

    fn inlines(&mut self, s: &str, nodes: &[Node]) -> Result<(), DataError> {
        // (what to write after what is in a node, and the node that is then next)
        let mut open: Vec<(&str, usize)> = Vec::new();
        let mut links = 0;
        // Text that has not been written, as an address in it may go on.
        let mut words = String::new();
        let mut at = nodes[0].first;
        loop {
            let Some(n) = nodes.get(at) else {
                let Some((end, next)) = open.pop() else { break };
                self.words(&mut words, links);
                links -= usize::from(end == "</a>");
                self.out.push_str(end);
                at = next;
                continue;
            };
            if let Kind::Text(from, to) = n.kind {
                words.push_str(&s[from..to]);
                at = n.next;
                continue;
            }
            self.words(&mut words, links);
            let end = match &n.kind {
                Kind::Emphasis => {
                    self.out.push_str("<em>");
                    "</em>"
                }
                Kind::Strong => {
                    self.out.push_str("<strong>");
                    "</strong>"
                }
                Kind::Strike => {
                    self.out.push_str("<del>");
                    "</del>"
                }
                Kind::Bare(_) if links > 0 => "",
                Kind::Link(address, _) | Kind::Bare(address) => {
                    links += 1;
                    self.out.push_str("<a href=\"");
                    escape(&mut self.out, address);
                    if let Kind::Link(_, title) = &n.kind {
                        self.title(title);
                    }
                    self.out.push_str("\">");
                    "</a>"
                }
                Kind::Image(address, title) => {
                    self.out.push_str("<img src=\"");
                    escape(&mut self.out, address);
                    self.out.push_str("\" alt=\"");
                    escape(&mut self.out, &plain(s, nodes, at, true));
                    self.title(title);
                    self.out.push_str("\" />");
                    at = n.next;
                    continue;
                }
                kind => {
                    match kind {
                        Kind::Fixed(t) => escape(&mut self.out, t),
                        Kind::Code(t) => {
                            self.out.push_str("<code>");
                            escape(&mut self.out, t);
                            self.out.push_str("</code>");
                        }
                        Kind::Formula(from, to, display) => {
                            let marks = 1 + usize::from(*display);
                            self.formula(&s[from + marks..to - marks], &s[*from..*to], *display)?;
                        }
                        Kind::Html(from, to) => self.out.push_str(&s[*from..*to]),
                        Kind::Hard => self.out.push_str("<br />\n"),
                        _ => self.out.push('\n'),
                    }
                    at = n.next;
                    continue;
                }
            };
            open.push((end, n.next));
            at = n.first;
        }
        self.words(&mut words, links);
        Ok(())
    }

    /// Adds a title, if there is one, to a tag whose last attribute is still open.
    fn title(&mut self, title: &str) {
        if !title.is_empty() {
            self.out.push_str("\" title=\"");
            escape(&mut self.out, title);
        }
    }

    /// Writes running text, with the mail addresses in it as links.
    fn words(&mut self, words: &mut String, links: usize) {
        let mut from = 0;
        if self.shared.opts.bare_links && links == 0 && words.contains('@') {
            let mut look = 0;
            while let Some(i) = words[look..].find('@') {
                let i = look + i;
                look = i + 1;
                if let Some((start, end)) = mail(words, from, i) {
                    escape(&mut self.out, &words[from..start]);
                    let scheme = if words[start..end].contains(':') { "" } else { "mailto:" };
                    self.out.push_str(&format!("<a href=\"{scheme}{0}\">{0}</a>", &words[start..end]));
                    (from, look) = (end, end);
                }
            }
        }
        escape(&mut self.out, &words[from..]);
        words.clear();
    }
}

/// `[x] text` in a list: whether it is done, and the text.
fn task(s: &str) -> Option<(bool, &str)> {
    let b = s.as_bytes();
    if b.len() < 5
        || b[0] != b'['
        || b[2] != b']'
        || !link::is_space(b[3])
        || !matches!(b[1], b' ' | b'\t' | b'\n' | b'x' | b'X')
    {
        return None;
    }
    Some((matches!(b[1], b'x' | b'X'), s[4..].trim_start_matches([' ', '\t', '\n'])))
}

/// The text in a node, without its marks; with its tags as they are written, or not.
fn plain(s: &str, nodes: &[Node], node: usize, tags: bool) -> String {
    let mut out = String::new();
    let (mut open, mut at) = (Vec::new(), nodes[node].first);
    loop {
        let Some(n) = nodes.get(at) else {
            let Some(next) = open.pop() else { return out };
            at = next;
            continue;
        };
        match &n.kind {
            Kind::Text(from, to) | Kind::Formula(from, to, _) => out.push_str(&s[*from..*to]),
            Kind::Fixed(t) | Kind::Code(t) => out.push_str(t),
            Kind::Html(from, to) if tags => out.push_str(&s[*from..*to]),
            Kind::Soft | Kind::Hard => out.push('\n'),
            _ => {}
        }
        open.push(n.next);
        at = n.first;
    }
}

/// The mail address around the `@` at `i`, with a `mailto:` or `xmpp:` before it, not before `least`.
fn mail(s: &str, least: usize, i: usize) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    let part = |b: &u8| b.is_ascii_alphanumeric() || b"+-._".contains(b);
    let start = i - b[least..i].iter().rev().take_while(|b| part(b)).count();
    let before = &s[least..start];
    if start == i || before.ends_with(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let mut end = i + 1 + b[i + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || b"-._".contains(b)).count();
    while b[end - 1] == b'.' {
        end -= 1;
    }
    let host = s.get(i + 1..end)?;
    if !host.contains('.') || host.starts_with('.') || host.contains("..") || !b[end - 1].is_ascii_alphanumeric() {
        return None;
    }
    let scheme = ["mailto:", "xmpp:"].into_iter().find(|p| {
        before.len() >= p.len() && b[start - p.len()..start].eq_ignore_ascii_case(p.as_bytes()) && {
            !before[..before.len() - p.len()].ends_with(|c: char| c.is_alphanumeric())
        }
    });
    // (a chat address can have one more part)
    if scheme == Some("xmpp:") && b.get(end) == Some(&b'/') {
        let n = b[end + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || b"@.".contains(b)).count();
        let part = s[end + 1..end + 1 + n].trim_end_matches('.');
        end += if part.is_empty() { 0 } else { 1 + part.len() };
    }
    Some((start - scheme.map_or(0, str::len), end))
}
