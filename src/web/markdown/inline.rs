//! The second half of reading: the text of a block into words, emphasis, links and code, by CommonMark's own algorithm: a list of
//! nodes, with one stack of the runs of `*`, `_` and `~` in it and one of the open brackets.

use std::collections::HashMap;

use super::block::References;
use super::link::{self, is_space, skip_space};
use super::Markdown;
use crate::unicode::general_category;

/// No node, or no delimiter.
pub(super) const NONE: usize = usize::MAX;

#[derive(Debug)]
pub(super) enum Kind {
    /// A part of the text.
    Text(usize, usize),
    /// Text that is not as it was written: an escape, a character reference.
    Fixed(String),
    Code(String),
    /// A tag or a comment, as it is.
    Html(usize, usize),
    Soft,
    Hard,
    Emphasis,
    Strong,
    Strike,
    /// Its address and title.
    Link(String, String),
    /// An address that was found in the text, with nothing around it: no link where it is in one already.
    Bare(String),
    Image(String, String),
    /// A formula, with its marks: where it is, and whether it stands alone (`$$`).
    Formula(usize, usize, bool),
    /// Holds all the others.
    Root,
}

#[derive(Debug)]
pub(super) struct Node {
    pub kind: Kind,
    prev: usize,
    pub next: usize,
    pub first: usize,
    last: usize,
}

/// A run of `*`, `_` or `~` that may begin or end something.
struct Delimiter {
    mark: u8,
    left: usize,
    len: usize,
    node: usize,
    prev: usize,
    next: usize,
    opens: bool,
    closes: bool,
}

struct Bracket {
    node: usize,
    /// The last delimiter before it.
    delimiter: usize,
    /// Where its `[` is.
    at: usize,
    image: bool,
    /// There was another bracket after it, so what is between it and a `]` is no label.
    holds: bool,
}

/// What all the texts of a page share.
pub(super) struct Shared<'a> {
    pub opts: &'a Markdown,
    pub refs: &'a References,
    /// How many bytes definitions may still add: a long address that is used often makes a huge page of a small text.
    pub budget: usize,
}

pub(super) struct Inlines<'s, 'a> {
    shared: &'s mut Shared<'a>,
    s: &'a str,
    at: usize,
    pub nodes: Vec<Node>,
    delimiters: Vec<Delimiter>,
    top: usize,
    brackets: Vec<Bracket>,
    /// The link brackets below this place are no good any more, as they hold a link.
    dead: usize,
    /// Where the last run of so many backquotes is, once they have been looked for.
    backquotes: Option<HashMap<usize, usize>>,
    /// The kinds of tag whose end is not in the rest of the text: `-->`, `?>`, `>` and `]]>`.
    unended: [bool; 4],
    /// There is no `$$` any more.
    no_display: bool,
}

/// Reads a text. The first node holds the others.
pub(super) fn read<'a>(s: &'a str, shared: &mut Shared<'a>) -> Vec<Node> {
    let root = Node { kind: Kind::Root, prev: NONE, next: NONE, first: NONE, last: NONE };
    let mut p = Inlines {
        shared,
        s,
        at: 0,
        nodes: vec![root],
        delimiters: Vec::new(),
        top: NONE,
        brackets: Vec::new(),
        dead: 0,
        backquotes: None,
        unended: [false; 4],
        no_display: false,
    };
    while p.at < s.len() {
        p.step();
    }
    p.emphasis(NONE);
    p.nodes
}

impl Inlines<'_, '_> {
    fn byte(&self, i: usize) -> u8 {
        self.s.as_bytes().get(i).copied().unwrap_or(0)
    }

    fn push(&mut self, kind: Kind) -> usize {
        let (id, prev) = (self.nodes.len(), self.nodes[0].last);
        self.nodes.push(Node { kind, prev, next: NONE, first: NONE, last: NONE });
        if prev == NONE {
            self.nodes[0].first = id;
        } else {
            self.nodes[prev].next = id;
        }
        self.nodes[0].last = id;
        id
    }

    /// Adds the text up to `end`, which goes on from there.
    fn text_to(&mut self, end: usize) -> usize {
        let from = self.at;
        self.at = end;
        self.push(Kind::Text(from, end))
    }

    /// Takes a node out of the list.
    fn unlink(&mut self, id: usize) {
        let (prev, next) = (self.nodes[id].prev, self.nodes[id].next);
        if prev == NONE {
            self.nodes[0].first = next;
        } else {
            self.nodes[prev].next = next;
        }
        if next == NONE {
            self.nodes[0].last = prev;
        } else {
            self.nodes[next].prev = prev;
        }
    }

    /// Puts what is after `open`, up to and without `close` or to the end, into a new node there.
    fn wrap(&mut self, open: usize, close: usize, kind: Kind) {
        let id = self.nodes.len();
        let first = self.nodes[open].next;
        let last = if close == NONE { self.nodes[0].last } else { self.nodes[close].prev };
        let (first, last) = if last == open { (NONE, NONE) } else { (first, last) };
        self.nodes.push(Node { kind, prev: open, next: close, first, last });
        if first != NONE {
            self.nodes[first].prev = NONE;
            self.nodes[last].next = NONE;
        }
        self.nodes[open].next = id;
        if close == NONE {
            self.nodes[0].last = id;
        } else {
            self.nodes[close].prev = id;
        }
    }

    fn step(&mut self) {
        let (s, at) = (self.s, self.at);
        match self.byte(at) {
            b'\n' => self.line_end(),
            b'\\' => {
                let next = self.byte(at + 1);
                if next == b'\n' {
                    self.at += 2;
                    self.push(Kind::Hard);
                    self.skip_spaces();
                } else if next.is_ascii_punctuation() {
                    self.at += 2;
                    self.push(Kind::Fixed(char::from(next).to_string()));
                } else {
                    self.text_to(at + 1);
                }
            }
            b'`' => self.code(),
            b'*' | b'_' => self.delimiter(),
            b'~' if self.shared.opts.strikethrough => self.delimiter(),
            b'[' => {
                let node = self.text_to(at + 1);
                self.bracket(node, at, false);
            }
            b'!' if self.byte(at + 1) == b'[' => {
                let node = self.text_to(at + 2);
                self.bracket(node, at + 1, true);
            }
            b']' => self.close_bracket(),
            b'$' if self.shared.opts.formulas => self.formula(),
            b'<' => self.angle(),
            b'&' => match link::reference(s, at) {
                Some((c, end)) => {
                    self.at = end;
                    self.push(Kind::Fixed(c));
                }
                None => {
                    self.text_to(at + 1);
                }
            },
            b'h' | b'H' | b'w' | b'W' | b'f' | b'F' if self.shared.opts.bare_links && self.bare_link() => {}
            _ => {
                let special = |i: usize, b: u8| match b {
                    b'\n' | b'\\' | b'`' | b'*' | b'_' | b'[' | b']' | b'!' | b'<' | b'&' => true,
                    b'~' => self.shared.opts.strikethrough,
                    b'$' => self.shared.opts.formulas,
                    // (only where a word begins, or every letter would be looked at twice)
                    b'h' | b'H' | b'w' | b'W' | b'f' | b'F' => {
                        self.shared.opts.bare_links && !self.byte(i - 1).is_ascii_alphabetic()
                    }
                    _ => false,
                };
                let n = s.as_bytes()[at + 1..].iter().enumerate().position(|(i, b)| special(at + 1 + i, *b));
                self.text_to(n.map_or(s.len(), |n| at + 1 + n));
            }
        }
    }

    fn skip_spaces(&mut self) {
        while self.byte(self.at) == b' ' || self.byte(self.at) == b'\t' {
            self.at += 1;
        }
    }

    fn line_end(&mut self) {
        let mut spaces = 0;
        let last = self.nodes[0].last;
        if last != NONE {
            if let Kind::Text(from, to) = &mut self.nodes[last].kind {
                let text = &self.s[*from..*to];
                spaces = text.len() - text.trim_end_matches(' ').len();
                *to -= spaces;
            }
        }
        self.at += 1;
        self.push(if spaces >= 2 { Kind::Hard } else { Kind::Soft });
        self.skip_spaces();
    }

    fn code(&mut self) {
        let b = self.s.as_bytes();
        let run = |i: usize| b[i..].iter().take_while(|b| **b == b'`').count();
        let from = self.at;
        let len = run(from);
        let start = from + len;
        // (each length is looked for only while there is one of it: else many runs of different lengths would be slow)
        let last = self.backquotes.get_or_insert_with(|| {
            let (mut found, mut i) = (HashMap::new(), start);
            while i < b.len() {
                let n = run(i);
                if n > 0 {
                    found.insert(n, i);
                }
                i += n.max(1);
            }
            found
        });
        if last.get(&len).is_none_or(|at| *at < start) {
            self.text_to(start);
            return;
        }
        let mut end = start;
        loop {
            let n = run(end);
            if n == len {
                break;
            }
            end += n.max(1);
        }
        let mut text = self.s[start..end].replace('\n', " ");
        if text.starts_with(' ') && text.ends_with(' ') && text.bytes().any(|b| b != b' ') {
            text = text[1..text.len() - 1].to_string();
        }
        self.at = end + len;
        self.push(Kind::Code(text));
    }

    /// `$x$` or `$$x$$`; any other `$` is text.
    fn formula(&mut self) {
        let (b, from) = (self.s.as_bytes(), self.at);
        let len = b[from..].iter().take_while(|b| **b == b'$').count();
        let before = self.s[..from].chars().next_back().is_some_and(char::is_alphanumeric);
        if len > 2 || (len == 1 && before) || (len == 2 && self.no_display) {
            self.text_to(from + len);
            return;
        }
        // (`\$` in it does not end it)
        let mut end = from + len;
        while end < b.len() && !b[end..].starts_with(&b"$$"[..len]) {
            end += if b[end] == b'\\' { 2 } else { 1 };
        }
        let found = end < b.len();
        self.no_display |= !found && len == 2;
        let inside = b.get(from + len..end).unwrap_or(&[]);
        let good = if len == 2 {
            inside.iter().any(|b| !is_space(*b) && *b != b'\n')
        } else {
            let space = |b: Option<&u8>| b.is_none_or(|b| is_space(*b) || *b == b'\n');
            !space(inside.first()) && !space(inside.last()) && !self.byte(end + 1).is_ascii_digit()
        };
        if found && good {
            self.at = end + len;
            self.push(Kind::Formula(from, end + len, len == 2));
        } else {
            self.text_to(from + len);
        }
    }

    fn angle(&mut self) {
        let (s, at) = (self.s, self.at);
        if let Some((address, mail, end)) = link::autolink(s, at) {
            let to = link::address(address);
            let node = self.push(Kind::Link(if mail { format!("mailto:{to}") } else { to }, String::new()));
            self.nodes[node].first = self.nodes.len();
            self.nodes[node].last = self.nodes.len();
            let text = Kind::Fixed(address.to_string());
            self.nodes.push(Node { kind: text, prev: NONE, next: NONE, first: NONE, last: NONE });
            self.at = end;
            return;
        }
        let rest = &s[at..];
        let b = rest.as_bytes();
        // What starts like this ends at the first of that; if there is none, there is none for the next either.
        let special = if rest.starts_with("<!--") {
            // (`<!-->` and `<!--->` are whole)
            let short = ["<!-->", "<!--->"].iter().find(|c| rest.starts_with(**c));
            Some((0, 4, "-->", short.map(|c| c.len())))
        } else if rest.starts_with("<?") {
            Some((1, 2, "?>", None))
        } else if rest.starts_with("<![CDATA[") {
            Some((3, 9, "]]>", None))
        } else if rest.starts_with("<!") && b.get(2).is_some_and(u8::is_ascii_alphabetic) {
            Some((2, 3, ">", None))
        } else {
            None
        };
        let end = match special {
            Some((.., Some(whole))) => Some(at + whole),
            Some((kind, ..)) if self.unended[kind] => None,
            Some((kind, from, end, None)) => {
                let found = rest[from..].find(end).map(|i| at + from + i + end.len());
                self.unended[kind] = found.is_none();
                found
            }
            None => link::tag(s, at),
        };
        match end {
            Some(end) => {
                self.at = end;
                self.push(Kind::Html(at, end));
            }
            None => {
                self.text_to(at + 1);
            }
        }
    }

    /// The characters beside a place, as a space at the ends of the text.
    fn beside(&self, before: usize, after: usize) -> (char, char) {
        (self.s[..before].chars().next_back().unwrap_or(' '), self.s[after..].chars().next().unwrap_or(' '))
    }

    fn delimiter(&mut self) {
        let from = self.at;
        let mark = self.byte(from);
        let len = self.s.as_bytes()[from..].iter().take_while(|b| **b == mark).count();
        let (before, after) = self.beside(from, from + len);
        let node = self.text_to(from + len);
        let is_mark = |c: char| {
            let g = general_category(c);
            g.is_punctuation() || g.is_symbol()
        };
        let left = !after.is_whitespace() && (!is_mark(after) || before.is_whitespace() || is_mark(before));
        let right = !before.is_whitespace() && (!is_mark(before) || after.is_whitespace() || is_mark(after));
        let (opens, closes) = match mark {
            b'_' => (left && (!right || is_mark(before)), right && (!left || is_mark(after))),
            b'~' if len > 2 => (false, false),
            _ => (left, right),
        };
        if !opens && !closes {
            return;
        }
        let id = self.delimiters.len();
        self.delimiters.push(Delimiter { mark, left: len, len, node, prev: self.top, next: NONE, opens, closes });
        if self.top != NONE {
            self.delimiters[self.top].next = id;
        }
        self.top = id;
    }

    fn drop_delimiter(&mut self, id: usize) {
        let (prev, next) = (self.delimiters[id].prev, self.delimiters[id].next);
        if prev != NONE {
            self.delimiters[prev].next = next;
        }
        if next == NONE {
            self.top = prev;
        } else {
            self.delimiters[next].prev = prev;
        }
    }

    /// Takes marks off a run, and the run away once it has none.
    fn use_marks(&mut self, id: usize, n: usize) {
        let d = &mut self.delimiters[id];
        d.left -= n;
        let node = d.node;
        if d.left == 0 {
            self.unlink(node);
            self.drop_delimiter(id);
        } else if let Kind::Text(_, to) = &mut self.nodes[node].kind {
            *to -= n;
        }
    }

    /// Finds the pairs among the delimiters after `bottom`.
    fn emphasis(&mut self, bottom: usize) {
        // For each kind of closer, where looking for an opener has failed before.
        let mut bottoms = [bottom; 14];
        let mut closer = NONE;
        let mut at = self.top;
        while at != bottom && at != NONE {
            (closer, at) = (at, self.delimiters[at].prev);
        }
        while closer != NONE {
            let c = &self.delimiters[closer];
            let next = c.next;
            if !c.closes {
                closer = next;
                continue;
            }
            let kind = match c.mark {
                b'~' => 11 + c.len,
                mark => usize::from(mark == b'*') * 6 + usize::from(c.opens) * 3 + c.len % 3,
            };
            let mut opener = c.prev;
            while opener != NONE && opener != bottom && opener != bottoms[kind] {
                let o = &self.delimiters[opener];
                let fits = if c.mark == b'~' {
                    o.len == c.len
                } else {
                    // (`a**b*`: neither is a pair)
                    !((c.opens || o.closes) && !c.len.is_multiple_of(3) && (o.len + c.len).is_multiple_of(3))
                };
                if o.mark == c.mark && o.opens && fits {
                    break;
                }
                opener = o.prev;
            }
            if opener == NONE || opener == bottom || opener == bottoms[kind] {
                bottoms[kind] = c.prev;
                if !c.opens {
                    self.drop_delimiter(closer);
                }
                closer = next;
                continue;
            }
            let o = &self.delimiters[opener];
            let (n, wrap) = match c.mark {
                b'~' => (c.len, Kind::Strike),
                _ if c.left >= 2 && o.left >= 2 => (2, Kind::Strong),
                _ => (1, Kind::Emphasis),
            };
            self.wrap(o.node, c.node, wrap);
            // (what is between them pairs with nothing outside)
            self.delimiters[opener].next = closer;
            self.delimiters[closer].prev = opener;
            self.use_marks(opener, n);
            self.use_marks(closer, n);
            if self.delimiters[closer].left == 0 {
                closer = next;
            }
        }
        while self.top != bottom && self.top != NONE {
            self.drop_delimiter(self.top);
        }
    }

    fn bracket(&mut self, node: usize, at: usize, image: bool) {
        if let Some(b) = self.brackets.last_mut() {
            b.holds = true;
        }
        self.brackets.push(Bracket { node, delimiter: self.top, at, image, holds: false });
    }

    fn close_bracket(&mut self) {
        let at = self.at;
        self.at += 1;
        let Some(open) = self.brackets.pop() else {
            self.push(Kind::Text(at, at + 1));
            return;
        };
        let is_dead = !open.image && self.brackets.len() < self.dead;
        self.dead = self.dead.min(self.brackets.len());
        let target = if is_dead { None } else { self.target(&open, at) };
        let Some((address, title, end)) = target else {
            self.push(Kind::Text(at, at + 1));
            return;
        };
        self.at = end;
        // (the marks inside it pair among themselves)
        self.emphasis(open.delimiter);
        self.wrap(open.node, NONE, if open.image { Kind::Image(address, title) } else { Kind::Link(address, title) });
        self.unlink(open.node);
        if !open.image {
            self.dead = self.brackets.len();
        }
    }

    /// The address and title of a link whose text ends with the `]` at `close`, and where it ends.
    fn target(&mut self, open: &Bracket, close: usize) -> Option<(String, String, usize)> {
        let s = self.s;
        let from = close + 1;
        if self.byte(from) == b'(' {
            let inline = || {
                let (address, end) = link::destination(s, skip_space(s, from + 1))?;
                let next = skip_space(s, end);
                let (title, end) =
                    (next > end).then(|| link::title(s, next)).flatten().unwrap_or((String::new(), next));
                let end = skip_space(s, end);
                (s.as_bytes().get(end) == Some(&b')')).then_some((address, title, end + 1))
            };
            if let Some(found) = inline() {
                return Some(found);
            }
        }
        let (label, end) = match link::label(s, from) {
            Some(end) => (from..end, end),
            None if open.holds => return None,
            // `[label][]` and `[label]`
            None => (open.at..from, if s[from..].starts_with("[]") { from + 2 } else { from }),
        };
        if link::label(s, label.start) != Some(label.end) {
            return None;
        }
        let (address, title) = self.shared.refs.get(&link::normalize(&s[label]))?;
        self.shared.budget = self.shared.budget.checked_sub(address.len() + title.len())?;
        Some((address.clone(), title.clone(), end))
    }

    /// An address with nothing around it, at the `h` of `https://` or the `w` of `www.`.
    fn bare_link(&mut self) -> bool {
        let (s, at) = (self.s, self.at);
        let b = s.as_bytes();
        let before = if at == 0 { b' ' } else { b[at - 1] };
        let starts = |p: &str| b[at..].len() > p.len() && b[at..at + p.len()].eq_ignore_ascii_case(p.as_bytes());
        let host = if starts("www.") && (is_space(before) || b"*_~([]".contains(&before)) {
            at
        } else if let Some(p) =
            ["http://", "https://", "ftp://"].iter().find(|p| starts(p) && !before.is_ascii_alphabetic())
        {
            at + p.len()
        } else {
            return false;
        };
        let in_host = |c: char| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.')
                || !(c.is_ascii() || c.is_whitespace() || c.is_control() || general_category(c).is_punctuation())
        };
        let host_end = s[host..].find(|c| !in_host(c)).map_or(s.len(), |i| host + i);
        let name = s[host..host_end].trim_end_matches(['.', '_']);
        if name.is_empty() || name.starts_with('.') || name.rsplit('.').take(2).any(|part| part.contains('_')) {
            return false;
        }
        // To the next space or `<`; in brackets, to the one that ends them.
        let mut depth = 0;
        let end = s[host_end..].find(|c: char| {
            depth += match c {
                '[' => 1,
                ']' => -1,
                _ => 0,
            };
            c.is_whitespace() || c == '<' || (depth < 0 && !self.brackets.is_empty())
        });
        let end = trim(s, host_end.min(host + name.len()), end.map_or(s.len(), |i| host_end + i));
        // (`__www.a.org__` is fine, `www.a_/b` is not)
        if end > host + name.len() && s[host + name.len()..host_end].contains('_') {
            return false;
        }
        let address = link::address(&s[at..end]);
        let node = self.push(Kind::Bare(if host == at { format!("http://{address}") } else { address }));
        self.nodes[node].first = self.nodes.len();
        self.nodes[node].last = self.nodes.len();
        self.nodes.push(Node { kind: Kind::Text(at, end), prev: NONE, next: NONE, first: NONE, last: NONE });
        self.at = end;
        true
    }
}

/// Where an address in running text ends: not with the sentence's marks, nor a `)` or `]` that nothing in it opens.
fn trim(s: &str, least: usize, mut end: usize) -> usize {
    let b = s.as_bytes();
    let count = |c: u8| b[least..end].iter().filter(|b| **b == c).count();
    let (open, mut close) = (count(b'('), count(b')'));
    let (square, mut square_close) = (count(b'['), count(b']'));
    while end > least {
        match b[end - 1] {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' => end -= 1,
            b')' if close > open => {
                close -= 1;
                end -= 1;
            }
            b']' if square_close > square => {
                square_close -= 1;
                end -= 1;
            }
            b';' => {
                // `&copy;` belongs to the sentence
                let name = b[least..end - 1].iter().rev().take_while(|b| b.is_ascii_alphanumeric()).count();
                let from = end - 1 - name;
                if name == 0 || from == least || b[from - 1] != b'&' {
                    break;
                }
                end = from - 1;
            }
            _ => break,
        }
    }
    end
}
