//! The first half of reading: lines into blocks, by CommonMark's own algorithm (its appendix, "A parsing strategy"). Each line goes
//! down the blocks that are still open; what is left of it may open new ones, or is text of the last.

use std::collections::HashMap;

use super::link::{self, definition, is_space};
use super::Markdown;

/// How deep quotations and lists may nest; what goes deeper is text. (Each line is held against every open block.)
const MAX_NEST: usize = 100;
/// How many cells may be filled in for short rows in all, so that a small text does not make a huge table.
const MAX_FILLED: usize = 100_000;

/// How a table's column is aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct List {
    /// The number it starts with, if it has numbers.
    pub start: Option<u32>,
    /// `-`, `+`, `*`, `.` or `)`: another one is another list.
    mark: u8,
    pub tight: bool,
}

#[derive(Debug)]
pub(super) enum Kind {
    Document,
    Quote,
    List(List),
    /// How far what is in it is indented.
    Item(usize),
    Paragraph,
    Heading(u8),
    /// A fence, or `None` if the code is indented.
    Code(Option<Fence>),
    /// By the number of its start condition.
    Html(u8),
    Break,
    /// Whether its end has been found; if none comes, it is a paragraph.
    Formula(bool),
    Table(Vec<Align>),
    Row,
    Cell,
}

#[derive(Debug)]
pub(super) struct Fence {
    mark: u8,
    len: usize,
    indent: usize,
    pub info: String,
}

#[derive(Debug)]
pub(super) struct Block {
    pub kind: Kind,
    pub parent: usize,
    pub children: Vec<usize>,
    pub text: String,
    open: bool,
    /// Its first and last line.
    start: usize,
    end: usize,
}

/// What a definition gives: an address and a title.
pub(super) type References = HashMap<String, (String, String)>;

pub(super) struct Blocks<'a> {
    opts: &'a Markdown,
    pub all: Vec<Block>,
    pub refs: References,
    /// The last open block.
    tip: usize,
    /// The last one the line went on with.
    matched: usize,
    /// How many quotations and items are around what the line has reached.
    nest: usize,
    number: usize,
    line: Line<'a>,
    filled: usize,
}

/// A line and how far it has been read. Columns count tabs as up to four spaces.
#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    at: usize,
    column: usize,
    /// Part of the tab at `at` has been read.
    in_tab: bool,
    /// The next character that is no space, and its column.
    next: usize,
    next_column: usize,
}

impl Line<'_> {
    fn byte(&self, i: usize) -> u8 {
        self.text.as_bytes().get(i).copied().unwrap_or(0)
    }

    fn look(&mut self) {
        (self.next, self.next_column) = (self.at, self.column);
        loop {
            match self.byte(self.next) {
                b' ' => self.next_column += 1,
                b'\t' => self.next_column += 4 - self.next_column % 4,
                _ => break,
            }
            self.next += 1;
        }
    }

    fn indent(&self) -> usize {
        self.next_column - self.column
    }

    fn is_indented(&self) -> bool {
        self.indent() >= 4
    }

    fn is_blank(&self) -> bool {
        self.next == self.text.len()
    }

    /// What is left after the spaces.
    fn rest(&self) -> &str {
        &self.text[self.next..]
    }

    fn pass_spaces(&mut self) {
        (self.at, self.column, self.in_tab) = (self.next, self.next_column, false);
    }

    /// Goes on by some columns, all of them spaces, tabs or ASCII marks.
    fn skip(&mut self, columns: usize) {
        let mut left = columns;
        while left > 0 && self.at < self.text.len() {
            if self.byte(self.at) == b'\t' {
                let width = 4 - self.column % 4;
                self.in_tab = width > left;
                let step = width.min(left);
                self.column += step;
                self.at += usize::from(!self.in_tab);
                left -= step;
            } else {
                self.in_tab = false;
                self.at += 1;
                self.column += 1;
                left -= 1;
            }
        }
    }

    fn skip_one_space(&mut self) {
        if matches!(self.byte(self.at), b' ' | b'\t') {
            self.skip(1);
        }
    }
}

enum Start {
    No,
    Container,
    Leaf,
    /// The line is used up.
    Done,
}

impl<'a> Blocks<'a> {
    pub(super) fn read(text: &'a str, opts: &'a Markdown) -> Blocks<'a> {
        let first = Block {
            kind: Kind::Document,
            parent: 0,
            children: Vec::new(),
            text: String::new(),
            open: true,
            start: 1,
            end: 1,
        };
        let line = Line { text: "", at: 0, column: 0, in_tab: false, next: 0, next_column: 0 };
        let mut b = Blocks {
            opts,
            all: vec![first],
            refs: HashMap::new(),
            tip: 0,
            matched: 0,
            nest: 0,
            number: 0,
            line,
            filled: 0,
        };
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.bytes().position(|c| c == b'\n' || c == b'\r').unwrap_or(rest.len());
            let after = end + if rest[end..].starts_with("\r\n") { 2 } else { usize::from(end < rest.len()) };
            b.line = Line { text: &rest[..end], ..line };
            b.number += 1;
            b.read_line();
            rest = &rest[after..];
        }
        loop {
            let tip = b.tip;
            b.close(tip, b.number);
            if tip == 0 {
                return b;
            }
        }
    }

    fn read_line(&mut self) {
        let old_tip = self.tip;
        let mut at = 0;
        self.nest = 0;
        while let Some(&child) = self.all[at].children.last().filter(|c| self.all[**c].open) {
            self.line.look();
            match self.goes_on(child) {
                Some(true) => {
                    self.nest += usize::from(matches!(self.all[child].kind, Kind::Quote | Kind::Item(_)));
                    at = child;
                }
                Some(false) => break,
                None => return, // (the end of a fence)
            }
        }
        self.matched = at;
        let lazy = at != old_tip && matches!(self.all[old_tip].kind, Kind::Paragraph);
        while !matches!(self.all[at].kind, Kind::Code(_) | Kind::Html(_) | Kind::Formula(_)) {
            self.line.look();
            match self.starts(at, lazy && self.tip == old_tip) {
                Start::Container => at = self.tip,
                Start::Leaf => {
                    at = self.tip;
                    break;
                }
                Start::Done => return,
                Start::No => {
                    self.line.pass_spaces();
                    break;
                }
            }
        }
        self.line.look();
        let blank = self.line.is_blank();
        if lazy && self.tip == old_tip && !blank {
            self.add_text(old_tip);
            return;
        }
        self.close_unmatched();
        match self.all[at].kind {
            Kind::Paragraph | Kind::Code(_) | Kind::Formula(false) => self.add_text(at),
            Kind::Html(kind) => {
                self.add_text(at);
                if ends_html(kind, &self.line.text[self.line.at..]) {
                    self.close(at, self.number);
                }
            }
            Kind::Table(_) if !blank => self.add_row(at),
            _ if !blank && self.line.at < self.line.text.len() => {
                let p = self.open(Kind::Paragraph);
                self.line.pass_spaces();
                self.add_text(p);
            }
            _ => {}
        }
    }

    /// Whether the line goes on with an open block; `None` if it was its last.
    fn goes_on(&mut self, id: usize) -> Option<bool> {
        let line = &mut self.line;
        let yes = match &self.all[id].kind {
            Kind::Document | Kind::List(_) => true,
            Kind::Quote => {
                let yes = !line.is_indented() && line.byte(line.next) == b'>';
                if yes {
                    line.pass_spaces();
                    line.skip(1);
                    line.skip_one_space();
                }
                yes
            }
            Kind::Item(indent) => {
                if line.is_blank() {
                    // (an item can begin with one empty line, not two)
                    let yes = !self.all[id].children.is_empty();
                    if yes {
                        line.pass_spaces();
                    }
                    yes
                } else if line.indent() >= *indent {
                    line.skip(*indent);
                    true
                } else {
                    false
                }
            }
            Kind::Code(Some(fence)) => {
                let rest = line.rest();
                let marks = rest.bytes().take_while(|b| *b == fence.mark).count();
                if !line.is_indented() && marks >= fence.len && rest[marks..].bytes().all(is_space) {
                    self.close(id, self.number);
                    return None;
                }
                let spaces = fence.indent.min(line.indent());
                line.skip(spaces);
                true
            }
            Kind::Code(None) => {
                if line.is_indented() {
                    line.skip(4);
                } else if line.is_blank() {
                    line.pass_spaces();
                } else {
                    return Some(false);
                }
                true
            }
            Kind::Html(kind) => !(line.is_blank() && *kind >= 6),
            Kind::Paragraph | Kind::Table(_) => !line.is_blank(),
            Kind::Formula(false) => {
                let rest = line.text[line.next..].trim_end_matches([' ', '\t']);
                if rest.is_empty() {
                    return Some(false);
                }
                line.pass_spaces();
                let Some(i) = rest.find("$$") else { return Some(true) };
                let b = &mut self.all[id];
                if i + 2 < rest.len() || (i == 0 && b.text.trim().is_empty()) {
                    // (more after its end: a paragraph with a formula in it)
                    b.kind = Kind::Paragraph;
                    b.text.insert_str(0, "$$");
                    return Some(true);
                }
                b.text.push_str(&rest[..i]);
                b.kind = Kind::Formula(true);
                self.close(id, self.number);
                return None;
            }
            Kind::Formula(true) | Kind::Heading(_) | Kind::Break | Kind::Row | Kind::Cell => false,
        };
        Some(yes)
    }

    /// Opens a block that starts here, if one does. `lazy`: what is here may also go on with a paragraph further in.
    fn starts(&mut self, at: usize, lazy: bool) -> Start {
        let line = self.line;
        let in_paragraph = matches!(self.all[at].kind, Kind::Paragraph);
        if line.is_indented() {
            if matches!(self.all[self.tip].kind, Kind::Paragraph) || line.is_blank() {
                return Start::No;
            }
            self.line.skip(4);
            self.close_unmatched();
            self.open(Kind::Code(None));
            return Start::Leaf;
        }
        let rest = line.rest();
        let first = rest.as_bytes().first().copied().unwrap_or(0);
        if first == b'>' && self.nest < MAX_NEST {
            self.line.pass_spaces();
            self.line.skip(1);
            self.line.skip_one_space();
            self.close_unmatched();
            self.open(Kind::Quote);
            self.nest += 1;
            return Start::Container;
        }
        if let Some((level, text)) = heading(rest) {
            let text = text.to_string();
            self.close_unmatched();
            let id = self.open(Kind::Heading(level));
            self.all[id].text = text;
            self.line.at = self.line.text.len();
            return Start::Leaf;
        }
        if let Some((mark, len)) = fence(rest) {
            let info = link::unescape(rest[len..].trim_matches([' ', '\t']));
            self.close_unmatched();
            self.open(Kind::Code(Some(Fence { mark, len, indent: line.indent(), info })));
            return Start::Done;
        }
        if first == b'$' && self.opts.formulas {
            if let Some((text, whole)) = formula(rest) {
                // (the line may end one that began in the middle of the paragraph)
                let tip = &self.all[self.tip];
                let ends = !whole && matches!(tip.kind, Kind::Paragraph) && tip.text.matches("$$").count() % 2 == 1;
                if !ends {
                    let text = if whole { text.to_string() } else { format!("{text}\n") };
                    self.close_unmatched();
                    let id = self.open(Kind::Formula(whole));
                    self.all[id].text = text;
                    self.line.at = self.line.text.len();
                    return Start::Done;
                }
            }
        }
        if first == b'<' {
            if let Some(kind) = html_start(rest).filter(|k| *k < 7 || !(in_paragraph || lazy)) {
                self.close_unmatched();
                self.open(Kind::Html(kind));
                return Start::Leaf;
            }
        }
        if in_paragraph {
            if let Some(level) = underline(rest) {
                self.close_unmatched();
                self.take_definitions(at);
                if !self.all[at].text.is_empty() {
                    let text = self.all[at].text.trim_end().to_string();
                    let start = self.all[at].start;
                    self.unlink(at);
                    let id = self.open(Kind::Heading(level));
                    (self.all[id].text, self.all[id].start) = (text, start);
                    self.line.at = self.line.text.len();
                    return Start::Leaf;
                }
            }
            if self.opts.tables && self.starts_table(at, rest) {
                return Start::Leaf;
            }
        }
        if is_break(rest) {
            self.close_unmatched();
            self.open(Kind::Break);
            self.line.at = self.line.text.len();
            return Start::Leaf;
        }
        if self.nest < MAX_NEST && self.starts_item(in_paragraph) {
            self.nest += 1;
            return Start::Container;
        }
        Start::No
    }

    fn starts_item(&mut self, in_paragraph: bool) -> bool {
        let rest = self.line.rest();
        let b = rest.as_bytes();
        let digits = b.iter().take(10).take_while(|b| b.is_ascii_digit()).count();
        let (start, len) = match b.get(digits) {
            Some(b'*' | b'+' | b'-') if digits == 0 => (None, 1),
            Some(b'.' | b')') if (1..=9).contains(&digits) => (rest[..digits].parse().ok(), digits + 1),
            _ => return false,
        };
        let after = &b[len..];
        let empty = after.iter().all(|b| is_space(*b));
        if !(empty || is_space(after[0])) || (in_paragraph && (empty || start.is_some_and(|n: u32| n != 1))) {
            return false;
        }
        let list = List { start, mark: b[len - 1], tight: true };
        let before = self.line.indent();
        self.line.pass_spaces();
        self.line.skip(len);
        // One to four spaces belong to the mark; with more, all but one are the start of indented code.
        let mark_end = self.line;
        self.line.look();
        let spaces = self.line.indent();
        let spaces = if empty || spaces > 4 { 1 } else { spaces };
        self.line = mark_end;
        self.line.skip(spaces);
        self.close_unmatched();
        let same = |k: &Kind| matches!(k, Kind::List(l) if l.mark == list.mark && l.start.is_some() == start.is_some());
        if !same(&self.all[self.tip].kind) {
            self.open(Kind::List(list));
        }
        self.open(Kind::Item(before + len + spaces));
        true
    }

    /// Whether `rest` is the line under a table's head, which is the last line of the paragraph.
    fn starts_table(&mut self, at: usize, rest: &str) -> bool {
        let Some(aligns) = delimiters(rest) else { return false };
        let text = self.all[at].text.trim_end_matches('\n');
        let from = text.rfind('\n').map_or(0, |i| i + 1);
        let head = cells(&text[from..]);
        if head.len() != aligns.len() {
            return false;
        }
        self.close_unmatched();
        self.all[at].text.truncate(from);
        let line = self.number - 1;
        if from == 0 {
            self.unlink(at);
        } else {
            self.close(at, line - 1);
        }
        let id = self.open(Kind::Table(aligns));
        self.all[id].start = line;
        self.push_row(id, head);
        self.line.at = self.line.text.len();
        true
    }

    fn add_row(&mut self, table: usize) {
        let mut row = cells(self.line.rest());
        let Kind::Table(aligns) = &self.all[table].kind else { return };
        let columns = aligns.len();
        self.filled += columns.saturating_sub(row.len());
        if self.filled > MAX_FILLED {
            let p = self.open(Kind::Paragraph);
            self.line.pass_spaces();
            self.add_text(p);
            return;
        }
        row.resize(columns, String::new());
        self.push_row(table, row);
    }

    fn push_row(&mut self, table: usize, cells: Vec<String>) {
        let row = self.add(table, Kind::Row);
        for text in cells {
            let cell = self.add(row, Kind::Cell);
            self.all[cell].text = text;
        }
    }

    fn add(&mut self, parent: usize, kind: Kind) -> usize {
        let (id, line) = (self.all.len(), self.number);
        let b = Block { kind, parent, children: Vec::new(), text: String::new(), open: false, start: line, end: line };
        self.all.push(b);
        self.all[parent].children.push(id);
        id
    }

    /// Adds a block to the tip, which closes until it can have one.
    fn open(&mut self, kind: Kind) -> usize {
        loop {
            let ok = match self.all[self.tip].kind {
                Kind::Document | Kind::Quote | Kind::Item(_) => !matches!(kind, Kind::Item(_)),
                Kind::List(_) => matches!(kind, Kind::Item(_)),
                _ => false,
            };
            if ok {
                break;
            }
            self.close(self.tip, self.number - 1);
        }
        let id = self.add(self.tip, kind);
        self.all[id].open = true;
        self.tip = id;
        self.matched = id;
        id
    }

    fn close_unmatched(&mut self) {
        while self.tip != self.matched {
            self.close(self.tip, self.number - 1);
        }
    }

    /// Closes the tip.
    fn close(&mut self, id: usize, line: usize) {
        self.all[id].open = false;
        self.all[id].end = line;
        self.tip = self.all[id].parent;
        match self.all[id].kind {
            Kind::Paragraph => self.take_definitions(id),
            Kind::Formula(false) => {
                let b = &mut self.all[id];
                b.kind = Kind::Paragraph;
                b.text.insert_str(0, "$$");
            }
            Kind::Code(None) => {
                let b = &mut self.all[id];
                let len = b.text.trim_end_matches([' ', '\t', '\n']).len();
                let cut = b.text[len..].find('\n').map_or(b.text.len(), |i| len + i + 1);
                b.end -= b.text[cut..].matches('\n').count();
                b.text.truncate(cut);
            }
            Kind::Html(_) => {
                self.all[id].text.pop(); // (the last line's end)
            }
            Kind::Item(_) => self.all[id].end = self.last_line(id).unwrap_or(self.all[id].start),
            Kind::List(_) => {
                self.all[id].end = self.last_line(id).unwrap_or(line);
                let tight = !self.has_gap(id) && !self.all[id].children.iter().any(|i| self.has_gap(*i));
                if let Kind::List(list) = &mut self.all[id].kind {
                    list.tight = tight;
                }
            }
            _ => {}
        }
    }

    fn last_line(&self, id: usize) -> Option<usize> {
        self.all[id].children.last().map(|c| self.all[*c].end)
    }

    /// Whether there is an empty line between two blocks in this one.
    fn has_gap(&self, id: usize) -> bool {
        self.all[id].children.windows(2).any(|w| self.all[w[0]].end + 1 < self.all[w[1]].start)
    }

    /// Takes out a block that is the last of its parent.
    fn unlink(&mut self, id: usize) {
        let parent = self.all[id].parent;
        if self.all[parent].children.last() == Some(&id) {
            self.all[parent].children.pop();
        }
        if self.tip == id {
            self.tip = parent;
        }
        if self.matched == id {
            self.matched = parent;
        }
    }

    /// Takes the definitions off the start of a paragraph. (One of nothing else stays, empty, as a list's gaps count.)
    fn take_definitions(&mut self, id: usize) {
        let text = std::mem::take(&mut self.all[id].text);
        let mut from = 0;
        while let Some((label, dest, title, next)) = definition(&text, from) {
            self.refs.entry(label).or_insert((dest, title));
            from = next;
        }
        self.all[id].text = if from == 0 { text } else { text[from..].to_string() };
    }

    fn add_text(&mut self, id: usize) {
        let line = &self.line;
        let text = &mut self.all[id].text;
        let mut from = line.at;
        if line.in_tab {
            from += 1;
            text.extend(std::iter::repeat_n(' ', 4 - line.column % 4));
        }
        text.push_str(&line.text[from..]);
        text.push('\n');
    }
}

/// `## text ##`: its level and text.
fn heading(s: &str) -> Option<(u8, &str)> {
    let level = s.bytes().take(7).take_while(|b| *b == b'#').count();
    let rest = &s[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let text = rest.trim_matches([' ', '\t']);
    let open = text.trim_end_matches('#');
    let text = if open.is_empty() || open.ends_with([' ', '\t']) { open.trim_end_matches([' ', '\t']) } else { text };
    Some((level as u8, text))
}

/// `$$` at the start of a line: the formula after it, and whether it ends there too.
fn formula(s: &str) -> Option<(&str, bool)> {
    let s = s.strip_prefix("$$")?.trim_end_matches([' ', '\t']);
    match s.find("$$") {
        None if s.starts_with('$') => None,
        None => Some((s, false)),
        Some(i) => (i + 2 == s.len() && !s[..i].trim().is_empty()).then_some((&s[..i], true)),
    }
}

fn fence(s: &str) -> Option<(u8, usize)> {
    let mark = s.bytes().next().filter(|b| matches!(b, b'`' | b'~'))?;
    let len = s.bytes().take_while(|b| *b == mark).count();
    (len >= 3 && !(mark == b'`' && s[len..].contains('`'))).then_some((mark, len))
}

/// The line under a heading: its level.
fn underline(s: &str) -> Option<u8> {
    let s = s.trim_end_matches([' ', '\t']);
    match s.bytes().next()? {
        b'=' if s.bytes().all(|b| b == b'=') => Some(1),
        b'-' if s.bytes().all(|b| b == b'-') => Some(2),
        _ => None,
    }
}

fn is_break(s: &str) -> bool {
    let Some(mark @ (b'*' | b'-' | b'_')) = s.bytes().next() else { return false };
    s.bytes().all(|b| b == mark || is_space(b)) && s.bytes().filter(|b| *b == mark).count() >= 3
}

/// What a row's text is made of. A `|` that is text has a backslash, in code too.
fn cells(s: &str) -> Vec<String> {
    let s = s.trim_matches(|c: char| c.is_ascii() && is_space(c as u8));
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut from = usize::from(s.starts_with('|'));
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\\' if b.get(i + 1) == Some(&b'|') => {
                cell.push_str(&s[from..i]);
                from = i + 1;
                i += 2;
            }
            // (`\\|` is a backslash that is text and an end)
            b'\\' if b.get(i + 1) == Some(&b'\\') => i += 2,
            b'|' => {
                cell.push_str(&s[from..i]);
                out.push(std::mem::take(&mut cell).trim_matches([' ', '\t']).to_string());
                from = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    cell.push_str(&s[from.min(s.len())..]);
    if !cell.trim_matches([' ', '\t']).is_empty() {
        out.push(cell.trim_matches([' ', '\t']).to_string());
    }
    out
}

/// The line under a table's head: `|:--|--:|`.
fn delimiters(s: &str) -> Option<Vec<Align>> {
    if !s.bytes().all(|b| matches!(b, b'|' | b':' | b'-') || is_space(b)) || !s.contains('-') {
        return None;
    }
    let align = |c: &String| {
        let (left, right) = (c.starts_with(':'), c.ends_with(':'));
        let dashes = c.strip_prefix(':').unwrap_or(c);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        (!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')).then_some(match (left, right) {
            (false, false) => Align::None,
            (true, false) => Align::Left,
            (true, true) => Align::Center,
            (false, true) => Align::Right,
        })
    };
    let out: Option<Vec<Align>> = cells(s).iter().map(align).collect();
    out.filter(|o| !o.is_empty())
}

/// Elements that start a block of HTML up to an empty line.
#[rustfmt::skip]
const BLOCK_TAGS: [&str; 62] = [
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup", "dd", "details",
    "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3",
    "h4", "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link", "main", "menu", "menuitem", "nav", "noframes",
    "ol", "optgroup", "option", "p", "param", "search", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title",
    "tr", "track", "ul",
];
/// ... and those that start one up to an end tag.
const TEXT_TAGS: [&str; 4] = ["pre", "script", "style", "textarea"];

/// Which of the spec's seven start conditions a line meets.
fn html_start(s: &str) -> Option<u8> {
    if s.starts_with("<!--") {
        return Some(2);
    }
    if s.starts_with("<?") {
        return Some(3);
    }
    if s.starts_with("<![CDATA[") {
        return Some(5);
    }
    let b = s.as_bytes();
    if s.starts_with("<!") && b.get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Some(4);
    }
    let closing = usize::from(b.get(1) == Some(&b'/'));
    let from = 1 + closing;
    let n = b[from..].iter().take(12).take_while(|b| b.is_ascii_alphanumeric()).count();
    let name = s[from..from + n].to_ascii_lowercase();
    let after = &s[from + n..];
    let ends = after.is_empty() || after.starts_with([' ', '\t', '>']);
    if closing == 0 && ends && TEXT_TAGS.contains(&&*name) {
        return Some(1);
    }
    if (ends || after.starts_with("/>")) && BLOCK_TAGS.contains(&&*name) {
        return Some(6);
    }
    let end = link::tag(s, 0)?;
    s[end..].bytes().all(is_space).then_some(7)
}

fn ends_html(kind: u8, s: &str) -> bool {
    match kind {
        1 => {
            let s = s.to_ascii_lowercase();
            TEXT_TAGS.iter().any(|t| {
                s.match_indices("</").any(|(i, _)| s[i + 2..].strip_prefix(t).is_some_and(|r| r.starts_with('>')))
            })
        }
        2 => s.contains("-->"),
        3 => s.contains("?>"),
        4 => s.contains('>'),
        5 => s.contains("]]>"),
        _ => false,
    }
}
