//! CSS written back (CSS Syntax 3, section 9; names and strings as in CSSOM).

use super::parse::{Block, Component, ComponentKind, Declaration, Item, Rule, StyleSheet};
use super::token::{is_name, Number, Token};
use std::fmt::{self, Write};

/// Rules nested deeper than this are not indented further, so that the text stays in proportion.
const DEEPEST_INDENT: usize = 16;

fn hex(c: char, out: &mut String) {
    _ = write!(out, "\\{:x} ", c as u32);
}

/// The rest of a name, where any of its characters may be.
fn name_rest(name: &str, out: &mut String) {
    for c in name.chars() {
        match c {
            '\0' => out.push('\u{FFFD}'),
            c if is_name(c) => out.push(c),
            ' '..='~' => {
                out.push('\\');
                out.push(c);
            }
            c => hex(c, out),
        }
    }
}

pub(super) fn ident(name: &str, out: &mut String) {
    let mut rest = name.chars();
    match (rest.next(), rest.clone().next()) {
        (Some(c @ '0'..='9'), _) => hex(c, out),
        (Some('-'), None) => return out.push_str("\\-"),
        (Some('-'), Some(c @ '0'..='9')) => {
            out.push('-');
            hex(c, out);
            rest.next();
        }
        _ => rest = name.chars(),
    }
    name_rest(rest.as_str(), out);
}

pub(super) fn string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\0' => out.push('\u{FFFD}'),
            '\u{1}'..='\u{1F}' | '\u{7F}' => hex(c, out),
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A name as CSS has it, with escapes where they are needed: for a class or an id in a selector.
///
/// ```
/// use brightkiln::web::css::quote_ident;
/// assert_eq!(quote_ident("5 a.m."), r"\35 \ a\.m\.");
/// ```
pub fn quote_ident(name: &str) -> String {
    let mut out = String::new();
    ident(name, &mut out);
    out
}

/// A string as CSS has it: in double quotes, with escapes where they are needed.
///
/// ```
/// use brightkiln::web::css::quote_string;
/// assert_eq!(quote_string("say \"hi\""), r#""say \"hi\"""#);
/// ```
pub fn quote_string(text: &str) -> String {
    let mut out = String::new();
    string(text, &mut out);
    out
}

/// What a token does to the next one, or has done to it by the one before.
#[derive(Clone, Copy, PartialEq)]
enum Glue {
    None,
    /// A name, or what starts with one: a function, a `url()`.
    Ident,
    /// `@name`, `#name` or a dimension, which a name would go on.
    Name,
    /// A number or a percentage.
    Number,
    Percentage,
    Dimension,
    Range,
    Cdc,
    /// `(`.
    Round,
    Space,
    /// Any other character that means nothing by itself.
    Delim(char),
}

/// Writes tokens so that they read back as the same ones, with a comment between two that would become others.
pub(super) struct Writer {
    pub(super) out: String,
    last: Glue,
    /// Whether the text ends in whitespace that a token needed.
    spaced: bool,
}

impl Writer {
    pub(super) fn new() -> Writer {
        Writer { out: String::new(), last: Glue::None, spaced: false }
    }

    /// Text that is no token here, after which nothing needs to be kept apart.
    pub(super) fn plain(&mut self, text: &str) {
        self.out.push_str(text);
        self.last = Glue::None;
        self.spaced = false;
    }

    fn join(&mut self, first: Glue, last: Glue) {
        use Glue::*;
        // (the standard's table, and what it leaves out: `-->` after a number, `@`, `#` or `-`, and `<!--` in pieces)
        let apart = match self.last {
            Ident => matches!(first, Ident | Number | Percentage | Dimension | Cdc | Round | Delim('-')),
            Name | Dimension => matches!(first, Ident | Number | Percentage | Dimension | Cdc | Delim('-')),
            Delim('#' | '@' | '-') => matches!(first, Ident | Number | Percentage | Dimension | Cdc | Delim('-')),
            Number => matches!(first, Ident | Number | Percentage | Dimension | Cdc | Delim('%')),
            Range => matches!(first, Ident | Number | Percentage | Dimension | Cdc | Delim('?' | '-')),
            Delim('.' | '+') => matches!(first, Number | Percentage | Dimension),
            Delim('/') => first == Delim('*'),
            Delim('<') => first == Delim('!'),
            _ => false,
        };
        if apart {
            self.out.push_str("/**/");
        }
        self.last = last;
        self.spaced = false;
    }

    fn one(&mut self, token: Glue) {
        self.join(token, token);
    }

    fn number(&mut self, n: &Number, glue: Glue) {
        self.one(glue);
        self.out.push_str(n.text());
    }

    /// A character that needs a line end after it to be what it is.
    fn broken(&mut self, text: &str) {
        self.join(Glue::None, Glue::None);
        self.out.push_str(text);
        self.spaced = true;
    }

    fn token(&mut self, t: &Token) {
        match t {
            Token::Ident(name) => {
                self.one(Glue::Ident);
                // (`--` and a `>` after it would be `-->`)
                if name == "--" {
                    return self.out.push_str("-\\-");
                }
                ident(name, &mut self.out);
            }
            Token::Function(name) => self.function(name),
            Token::AtKeyword(name) => {
                self.join(Glue::None, Glue::Name);
                self.out.push('@');
                ident(name, &mut self.out);
            }
            Token::Hash { name, id } => {
                self.join(Glue::None, Glue::Name);
                self.out.push('#');
                if *id {
                    ident(name, &mut self.out);
                } else {
                    name_rest(name, &mut self.out);
                }
            }
            Token::String(text) => {
                self.one(Glue::None);
                string(text, &mut self.out);
            }
            Token::BadString => self.broken("\"\n"),
            Token::Url(url) => {
                self.join(Glue::Ident, Glue::None);
                self.out.push_str("url(");
                for c in url.chars() {
                    match c {
                        '\0' => self.out.push('\u{FFFD}'),
                        '\u{1}'..=' ' | '\u{7F}' => hex(c, &mut self.out),
                        '"' | '\'' | '(' | ')' | '\\' => {
                            self.out.push('\\');
                            self.out.push(c);
                        }
                        c => self.out.push(c),
                    }
                }
                self.out.push(')');
            }
            Token::BadUrl => {
                self.join(Glue::Ident, Glue::None);
                self.out.push_str("url(()");
            }
            Token::Delim('\\') => self.broken("\\\n"),
            Token::Delim(c) => {
                self.one(Glue::Delim(*c));
                self.out.push(*c);
            }
            Token::Number(n) => self.number(n, Glue::Number),
            Token::Percentage(n) => {
                self.number(n, Glue::Percentage);
                self.last = Glue::None;
                self.out.push('%');
            }
            Token::Dimension { number, unit } => {
                self.number(number, Glue::Dimension);
                let mut c = unit.chars();
                let next = [c.next(), c.next(), c.next()];
                // `1e3` with the unit `e3` is not the number 1000.
                let power = matches!(
                    next,
                    [Some('e' | 'E'), Some('0'..='9'), _] | [Some('e' | 'E'), Some('-'), Some('0'..='9')]
                );
                if power {
                    let first = unit.chars().next().unwrap_or('e');
                    hex(first, &mut self.out);
                    name_rest(&unit[1..], &mut self.out);
                } else {
                    ident(unit, &mut self.out);
                }
            }
            Token::UnicodeRange { start, end } => {
                self.one(Glue::Range);
                _ = write!(self.out, "U+{start:X}");
                if start != end {
                    _ = write!(self.out, "-{end:X}");
                }
            }
            Token::Whitespace => {
                if !self.spaced {
                    self.out.push_str(if self.last == Glue::Space { "/**/ " } else { " " });
                }
                self.last = Glue::Space;
                self.spaced = false;
            }
            Token::Cdo => {
                self.one(Glue::None);
                self.out.push_str("<!--");
            }
            Token::Cdc => {
                self.join(Glue::Cdc, Glue::None);
                self.out.push_str("-->");
            }
            Token::Colon => self.mark(':'),
            Token::Semicolon => self.mark(';'),
            Token::Comma => self.mark(','),
            Token::Open(b) => self.mark(b.open()),
            Token::Close(b) => self.mark(b.close()),
        }
    }

    fn function(&mut self, name: &str) {
        self.join(Glue::Ident, Glue::None);
        ident(name, &mut self.out);
        self.out.push('(');
    }

    fn mark(&mut self, c: char) {
        self.join(if c == '(' { Glue::Round } else { Glue::None }, Glue::None);
        self.out.push(c);
    }

    /// Components and what is in them. The brackets that are open wait on a stack.
    pub(super) fn components(&mut self, list: &[Component]) {
        let mut stack = vec![(list.iter(), ' ')];
        while let Some((rest, end)) = stack.last_mut() {
            let end = *end;
            match rest.next().map(|c| &c.kind) {
                Some(ComponentKind::Token(t)) => self.token(t),
                Some(ComponentKind::Function { name, args }) => {
                    self.function(name);
                    stack.push((args.iter(), ')'));
                }
                Some(ComponentKind::Block { bracket, items }) => {
                    self.mark(bracket.open());
                    stack.push((items.iter(), bracket.close()));
                }
                None => {
                    stack.pop();
                    if !stack.is_empty() {
                        self.mark(end);
                    }
                }
            }
        }
    }

    fn line(&mut self, depth: usize) {
        self.plain("\n");
        for _ in 0..depth.min(DEEPEST_INDENT) {
            self.plain("  ");
        }
    }

    fn declaration(&mut self, d: &Declaration) {
        ident(&d.name, &mut self.out);
        self.plain(": ");
        match &d.text {
            Some(text) => {
                self.plain(text);
                if needs_line_end(&d.value) {
                    self.plain("\n");
                }
            }
            None => self.components(&d.value),
        }
        if d.important {
            self.plain(if self.out.ends_with(' ') { "!important" } else { " !important" });
        }
    }

    /// A rule up to its block or `;`.
    fn head(&mut self, r: &Rule) {
        self.plain("");
        if let Some(at) = &r.at {
            self.token(&Token::AtKeyword(at.clone()));
            if !r.prelude.is_empty() {
                self.plain(" ");
            }
        }
        self.components(&r.prelude);
    }

    /// Items at `depth`, each on lines of its own, and what is in them.
    fn items(&mut self, items: &[Item], depth: usize) {
        let mut stack = vec![items.iter()];
        while let Some(rest) = stack.last_mut() {
            let Some(item) = rest.next() else {
                stack.pop();
                if !stack.is_empty() {
                    self.line(depth + stack.len() - 1);
                    self.plain("}");
                }
                continue;
            };
            let at = depth + stack.len() - 1;
            if !self.out.is_empty() {
                self.line(at);
            }
            match item {
                Item::Declaration(d) => {
                    self.declaration(d);
                    self.plain(";");
                }
                Item::Rule(r) => {
                    if let Some(block) = self.rule_start(r) {
                        stack.push(block.items.iter());
                    }
                }
            }
        }
    }

    /// A rule up to and with its `{`, if there is something in its block.
    fn rule_start<'r>(&mut self, r: &'r Rule) -> Option<&'r Block> {
        self.head(r);
        let block = match &r.block {
            None if r.at.is_some() => {
                self.plain(";");
                return None;
            }
            block => block.as_ref().filter(|b| !b.items.is_empty()),
        };
        if !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.plain(" ");
        }
        self.plain(if block.is_some() { "{" } else { "{}" });
        block
    }

    fn rule(&mut self, r: &Rule) {
        if let Some(block) = self.rule_start(r) {
            self.items(&block.items, 1);
            self.plain("\n}");
        }
    }
}

/// Components as CSS that reads back as the same ones. Whitespace becomes one space, and there is a comment between two
/// tokens that would become others.
///
/// ```
/// use brightkiln::web::css::{components_to_string, parse_components};
/// assert_eq!(components_to_string(&parse_components("a/* */b  'c'").unwrap()), "a/**/b \"c\"");
/// ```
pub fn components_to_string(list: &[Component]) -> String {
    let mut w = Writer::new();
    w.components(list);
    w.out
}

/// Whether the text of components ends in what only a line end after it makes what it is: a string that is not closed, or a `\`.
pub(super) fn needs_line_end(list: &[Component]) -> bool {
    matches!(list.last().and_then(Component::token), Some(Token::BadString | Token::Delim('\\')))
}

/// The component as CSS.
impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&components_to_string(std::slice::from_ref(self)))
    }
}

/// The token as CSS.
impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut w = Writer::new();
        w.token(self);
        f.write_str(&w.out)
    }
}

/// The declaration as CSS, without a `;`.
impl fmt::Display for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut w = Writer::new();
        w.declaration(self);
        f.write_str(&w.out)
    }
}

/// The rule as CSS, each declaration on its own line.
impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut w = Writer::new();
        w.rule(self);
        f.write_str(&w.out)
    }
}

/// The sheet as CSS, each declaration on its own line. It reads back as the same, but for the last rule of a block if it has
/// nothing before its own block but `name:`, which is then a declaration.
impl fmt::Display for StyleSheet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for r in &self.rules {
            writeln!(f, "{r}")?;
        }
        Ok(())
    }
}
