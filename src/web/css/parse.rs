//! Rules, declarations and values (CSS Syntax 3, section 5).
//!
//! The standard goes back to an earlier token where a declaration turns out to be a rule. Here the tokens become a tree
//! first, whose brackets are matched, and a block's items are then told apart in the lists of that tree. Each list is
//! looked at a fixed number of times, so the time grows with the input and not with its square.

use super::token::{Bracket, Number, Token, Tokens};
use super::write::components_to_string;
use crate::data::{DataError, Limits, Pos};
use crate::web::encoding::Encoding;
use std::fmt;

/// An item, and what is in its block, to be read next.
type Opened = (Item, Option<Vec<Component>>);

/// The deepest that brackets may nest, whatever the limits say: these are ordinary nested Rust values.
const DEEPEST: usize = 1000;

/// One part of a value, or of what comes before a rule's block. The standard calls it a component value.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    /// What it is.
    pub kind: ComponentKind,
    /// Where it starts.
    pub pos: Pos,
    /// Where it ends, as a byte offset.
    pub end: u64,
}

/// What a [`Component`] is.
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentKind {
    /// A token by itself: any but [`Token::Function`] and [`Token::Open`]. A [`Token::Close`] is one that closes nothing.
    Token(Token),
    /// A function: `rgb(0 0 0)`.
    Function {
        /// Its name, as it was written.
        name: String,
        /// What is between its parentheses.
        args: Vec<Component>,
    },
    /// Brackets, and what is in them.
    Block {
        /// Which brackets.
        bracket: Bracket,
        /// What is in them.
        items: Vec<Component>,
    },
}

impl Component {
    /// A component made in code, with no place.
    pub fn new(kind: ComponentKind) -> Component {
        Component { kind, pos: Pos::default(), end: 0 }
    }

    /// The token, if it is one by itself.
    pub fn token(&self) -> Option<&Token> {
        match &self.kind {
            ComponentKind::Token(t) => Some(t),
            _ => None,
        }
    }

    /// The name, if it is one: `auto`.
    pub fn ident(&self) -> Option<&str> {
        match self.token() {
            Some(Token::Ident(name)) => Some(name),
            _ => None,
        }
    }

    /// The number, if it is one with no unit and no `%`.
    pub fn number(&self) -> Option<&Number> {
        match self.token() {
            Some(Token::Number(n)) => Some(n),
            _ => None,
        }
    }

    /// Whether it is whitespace.
    pub fn is_whitespace(&self) -> bool {
        self.is(&Token::Whitespace)
    }

    pub(crate) fn is(&self, token: &Token) -> bool {
        self.token() == Some(token)
    }

    fn is_curly(&self) -> bool {
        matches!(self.kind, ComponentKind::Block { bracket: Bracket::Curly, .. })
    }
}

/// A property and its value: `color: red`.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// The name, as it was written. Case means nothing, but in custom properties (`--Main`).
    pub name: String,
    /// The value, with no whitespace around it and without `!important`.
    pub value: Vec<Component>,
    /// Whether it ends in `!important`.
    pub important: bool,
    /// A custom property's value as it was written, comments and all, which is then what is written back. Set it to `None`
    /// when you change [`Declaration::value`].
    pub text: Option<String>,
    /// Where the name starts.
    pub pos: Pos,
}

/// A rule: a style rule (`a:hover { … }`), or an at-rule (`@media print { … }`, `@import "a.css";`).
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// An at-rule's name without the `@`, as it was written. `None` for a style rule.
    pub at: Option<String>,
    /// What is before the block or the `;`, with no whitespace around it: a style rule's selectors
    /// ([`Selector::from_components`](super::Selector::from_components)), an at-rule's conditions.
    pub prelude: Vec<Component>,
    /// What is in `{ }`. Only an at-rule can be without.
    pub block: Option<Block>,
    /// Where the rule starts.
    pub pos: Pos,
}

/// What is in a rule's `{ }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// Declarations and rules, in order.
    pub items: Vec<Item>,
    /// Where the `{` is.
    pub pos: Pos,
    /// Where the block ends, after its `}`, as a byte offset.
    pub end: u64,
}

/// One thing in a [`Block`].
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A declaration.
    Declaration(Declaration),
    /// A rule in the rule.
    Rule(Rule),
}

/// A style sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleSheet {
    /// Its rules, in order. An `@charset` is one too, though it means nothing by now.
    pub rules: Vec<Rule>,
    /// What was wrong with it, in order: as many as [`CssOptions::max_errors`].
    pub errors: Vec<CssError>,
}

/// Something in a text that is not as CSS wants it. Reading goes on as the standard says it must.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CssError {
    /// The error's name:
    ///
    /// - `bad-string`, `bad-url`, `bad-escape`: a string with a line end in it, a `url(` with quotes, brackets or spaces in it, a
    ///   `\` at the end of a line
    /// - `eof-in-comment`, `eof-in-string`, `eof-in-url`, `eof-in-escape`, `eof-in-block`: something still open at the end
    /// - `unmatched-bracket`: a `)`, `]` or `}` that closes nothing
    /// - `missing-block`: a rule with no block, which is left out
    /// - `invalid-declaration`: something in a block that is neither a declaration nor a rule, which is left out
    /// - `ambiguous-rule`: `--name:x { … }`, which could be either and is left out
    pub code: &'static str,
    /// Where it is.
    pub pos: Pos,
}

impl fmt::Display for CssError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.pos.line, self.pos.column, self.code)
    }
}

/// How CSS is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CssOptions {
    /// Limits against hostile input: how deeply brackets nest (never more than 1000), the longest token, how many
    /// components there are, and the input's size.
    pub limits: Limits,
    /// How many errors to keep (default 0).
    pub max_errors: usize,
    /// For [`StyleSheet::read`]: the encoding, where something outside the sheet says it, such as the `charset` of an HTTP
    /// `Content-Type`. It wins over what the sheet declares; only a byte order mark wins over it.
    pub encoding: Option<Encoding>,
    /// For [`StyleSheet::read`]: the encoding of a sheet that nothing says one for (default UTF-8). Browsers take that of the
    /// page it is linked from.
    pub fallback: Encoding,
}

/// Reads tokens into a tree of components, and that into rules.
struct Parser<'a> {
    text: &'a str,
    limits: Limits,
    max_errors: usize,
    errors: Vec<CssError>,
    nodes: usize,
    /// Whether something was still open when the text ended.
    unclosed: bool,
}

/// A function or bracket that is still open.
struct Open {
    /// A function's name.
    name: Option<String>,
    bracket: Bracket,
    pos: Pos,
    /// What came before it in the same list.
    before: Vec<Component>,
}

type Components = std::vec::IntoIter<Component>;

/// Where a list of items is.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Top,
    Block,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, opts: &CssOptions) -> Result<Parser<'a>, DataError> {
        if text.len() as u64 > opts.limits.max_input {
            let e = format!("the input is longer than the limit of {} bytes", opts.limits.max_input);
            return Err(DataError::plain(e));
        }
        Ok(Parser {
            text,
            limits: opts.limits,
            max_errors: opts.max_errors,
            errors: Vec::new(),
            nodes: 0,
            unclosed: false,
        })
    }

    fn error(&mut self, code: &'static str, pos: Pos) {
        // (they are put in order at the end, so none can be left out yet)
        if self.max_errors > 0 {
            self.errors.push(CssError { code, pos });
        }
    }

    fn finish_errors(&mut self) -> Vec<CssError> {
        let mut errors = std::mem::take(&mut self.errors);
        errors.sort_by_key(|e| e.pos.offset);
        errors.truncate(self.max_errors);
        errors
    }

    /// The whole text as components.
    fn components(&mut self) -> Result<Vec<Component>, DataError> {
        let mut tokens = Tokens::new(self.text);
        self.tree(&mut tokens)
    }

    fn tree(&mut self, tokens: &mut Tokens) -> Result<Vec<Component>, DataError> {
        let depth = self.limits.max_depth.min(DEEPEST);
        let mut open: Vec<Open> = Vec::new();
        let mut list: Vec<Component> = Vec::new();
        loop {
            let next = tokens.next();
            for (offset, code) in tokens.take_errors() {
                self.unclosed |= code.starts_with("eof");
                self.error(code, tokens.pos_of(offset));
            }
            let Some((token, pos)) = next else { break };
            let end = tokens.offset() as u64;
            if end - pos.offset > self.limits.max_string as u64 {
                let e = format!("a token is longer than the limit of {} bytes", self.limits.max_string);
                return Err(DataError::at(pos, e));
            }
            let (name, bracket) = match token {
                Token::Function(name) => (Some(name), Bracket::Round),
                Token::Open(bracket) => (None, bracket),
                Token::Close(b) if open.last().is_some_and(|o| o.bracket == b) => {
                    if let Some(o) = open.pop() {
                        close(o, &mut list, end);
                    }
                    continue;
                }
                token => {
                    if matches!(token, Token::Close(_)) {
                        self.error("unmatched-bracket", pos);
                    }
                    self.count(pos)?;
                    list.push(Component { kind: ComponentKind::Token(token), pos, end });
                    continue;
                }
            };
            self.count(pos)?;
            if open.len() >= depth {
                return Err(DataError::at(pos, format!("brackets nest deeper than the limit of {depth}")));
            }
            open.push(Open { name, bracket, pos, before: std::mem::take(&mut list) });
        }
        self.unclosed |= !open.is_empty();
        while let Some(o) = open.pop() {
            self.error("eof-in-block", o.pos);
            close(o, &mut list, tokens.offset() as u64);
        }
        Ok(list)
    }

    fn count(&mut self, pos: Pos) -> Result<(), DataError> {
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            return Err(DataError::at(pos, format!("more than the limit of {} components", self.limits.max_nodes)));
        }
        Ok(())
    }

    /// The items in a list of components: a style sheet's contents, or a block's. Inner blocks wait on a stack of their own.
    fn items(&mut self, list: Vec<Component>, place: Place) -> Result<Vec<Item>, DataError> {
        struct Frame {
            rest: Components,
            place: Place,
            items: Vec<Item>,
            /// The rule whose block this is.
            rule: Option<Rule>,
        }
        let mut stack = vec![Frame { rest: list.into_iter(), place, items: Vec::new(), rule: None }];
        loop {
            let Some(frame) = stack.last_mut() else { return Ok(Vec::new()) };
            match self.item(&mut frame.rest, frame.place)? {
                Some((Item::Rule(rule), Some(inner))) => {
                    let rest = inner.into_iter();
                    stack.push(Frame { rest, place: Place::Block, items: Vec::new(), rule: Some(rule) });
                }
                Some((item, _)) => frame.items.push(item),
                None => {
                    let Some(Frame { items, rule, .. }) = stack.pop() else { return Ok(Vec::new()) };
                    let (Some(mut rule), Some(outer)) = (rule, stack.last_mut()) else { return Ok(items) };
                    if let Some(block) = &mut rule.block {
                        block.items = items;
                    }
                    outer.items.push(Item::Rule(rule));
                }
            }
        }
    }

    /// The next item, and what is in its block.
    fn item(&mut self, rest: &mut Components, place: Place) -> Result<Option<Opened>, DataError> {
        while let Some(first) = rest.as_slice().first() {
            let pos = first.pos;
            match first.token() {
                Some(Token::Whitespace) => _ = rest.next(),
                Some(Token::Cdo | Token::Cdc) if place == Place::Top => _ = rest.next(),
                Some(Token::Semicolon) if place == Place::Block => _ = rest.next(),
                Some(Token::AtKeyword(_)) => {
                    let (rule, inner) = at_rule(rest);
                    return Ok(Some((Item::Rule(rule), inner)));
                }
                _ => {
                    if place == Place::Block {
                        if let Some(d) = self.declaration(rest)? {
                            return Ok(Some((Item::Declaration(d), None)));
                        }
                    }
                    match style_rule(rest, place) {
                        Ok((rule, inner)) => return Ok(Some((Item::Rule(rule), Some(inner)))),
                        Err(code) => self.error(code, pos),
                    }
                }
            }
        }
        Ok(None)
    }

    /// A declaration, if one is next, up to its `;`. Otherwise nothing is taken.
    fn declaration(&mut self, rest: &mut Components) -> Result<Option<Declaration>, DataError> {
        let list = rest.as_slice();
        let Some((name, pos)) = list.first().and_then(|c| Some((c.ident()?.to_string(), c.pos))) else {
            return Ok(None);
        };
        // (with a comment between there can be more than one)
        let colon = 1 + list[1..].iter().take_while(|c| c.is_whitespace()).count();
        if !list.get(colon).is_some_and(|c| c.is(&Token::Colon)) {
            return Ok(None);
        }
        let custom = name.starts_with("--");
        let Some(len) = value_length(&list[colon + 1..], custom) else { return Ok(None) };
        let mut value: Vec<Component> = rest.by_ref().take(colon + 1 + len).skip(colon + 1).collect();
        // The declaration ends at the `;`, which is the next.
        rest.next();
        trim_end(&mut value);
        let important = is_important(&value);
        if let Some(n) = important {
            value.truncate(n);
            trim_end(&mut value);
        }
        trim_start(&mut value);
        let mut text = None;
        if custom {
            text = Some(match (value.first(), value.last()) {
                // What is not closed cannot be written as it was, with something after it.
                (Some(_), Some(b)) if self.unclosed && b.end as usize == self.text.len() => {
                    components_to_string(&value)
                }
                (Some(a), Some(b)) => self.text[a.pos.offset as usize..b.end as usize].to_string(),
                _ => String::new(),
            });
        } else if name.eq_ignore_ascii_case("unicode-range") {
            if let (Some(a), Some(b)) = (value.first(), value.last()) {
                let mut tokens = Tokens::with_ranges(&self.text[..b.end as usize]);
                tokens.start_at(a.pos);
                // (its errors were found the first time)
                let errors = std::mem::take(&mut self.errors);
                value = self.tree(&mut tokens)?;
                self.errors = errors;
            }
        }
        Ok(Some(Declaration { name, value, important: important.is_some(), text, pos }))
    }
}

fn close(o: Open, list: &mut Vec<Component>, end: u64) {
    let inner = std::mem::replace(list, o.before);
    let kind = match o.name {
        Some(name) => ComponentKind::Function { name, args: inner },
        None => ComponentKind::Block { bracket: o.bracket, items: inner },
    };
    list.push(Component { kind, pos: o.pos, end });
}

fn trim_end(list: &mut Vec<Component>) {
    // (runs of whitespace are one token, but a comment can be between two)
    while list.last().is_some_and(Component::is_whitespace) {
        list.pop();
    }
}

fn trim_start(list: &mut Vec<Component>) {
    let n = list.iter().take_while(|c| c.is_whitespace()).count();
    list.drain(..n);
}

/// Where the `!important` starts that ends the list (which does not end in whitespace).
fn is_important(list: &[Component]) -> Option<usize> {
    let (last, before) = list.split_last()?;
    if !last.ident().is_some_and(|name| name.eq_ignore_ascii_case("important")) {
        return None;
    }
    before.iter().rposition(|c| !c.is_whitespace()).filter(|&i| before[i].is(&Token::Delim('!')))
}

/// How many of these components, up to a `;`, are a declaration's value. `None` if it is no declaration: one with a `{ }`
/// can have nothing else, but for custom properties. That ends the search at once, as a rule may be next, and another.
fn value_length(list: &[Component], custom: bool) -> Option<usize> {
    let mut other = false;
    let mut block = false;
    for (i, c) in list.iter().enumerate() {
        if c.is(&Token::Semicolon) {
            return Some(i);
        }
        if custom || c.is_whitespace() {
            continue;
        }
        if c.is_curly() {
            if other || block {
                return None;
            }
            block = true;
            continue;
        }
        if block {
            // Only `!important` may follow.
            let mut after = list[i..].iter().enumerate().filter(|(_, c)| !c.is_whitespace());
            let bang = after.next().is_some_and(|(_, c)| c.is(&Token::Delim('!')));
            let word = after.next().and_then(|(_, c)| c.ident()).is_some_and(|w| w.eq_ignore_ascii_case("important"));
            return match after.next() {
                _ if !(bang && word) => None,
                None => Some(list.len()),
                Some((n, c)) if c.is(&Token::Semicolon) => Some(i + n),
                Some(_) => None,
            };
        }
        other = true;
    }
    Some(list.len())
}

/// An at-rule, which is next, up to its block or `;`.
fn at_rule(rest: &mut Components) -> (Rule, Option<Vec<Component>>) {
    let n = rest.as_slice().iter().position(|c| c.is_curly() || c.is(&Token::Semicolon));
    let mut prelude: Vec<Component> = rest.by_ref().take(n.unwrap_or(usize::MAX)).collect();
    let first = prelude.remove(0);
    let at = match first.kind {
        ComponentKind::Token(Token::AtKeyword(name)) => name,
        _ => String::new(),
    };
    trim_end(&mut prelude);
    trim_start(&mut prelude);
    let (block, inner) = rest.next().and_then(open_block).unzip();
    (Rule { at: Some(at), prelude, block, pos: first.pos }, inner)
}

/// A block, still empty, and what is to go in it.
fn open_block(c: Component) -> Option<(Block, Vec<Component>)> {
    match c.kind {
        ComponentKind::Block { items, .. } => Some((Block { items: Vec::new(), pos: c.pos, end: c.end }, items)),
        _ => None,
    }
}

/// A style rule, which is next, up to its block. In a block it ends at a `;` too, and is then none.
fn style_rule(rest: &mut Components, place: Place) -> Result<(Rule, Vec<Component>), &'static str> {
    let nested = place == Place::Block;
    let n = rest.as_slice().iter().position(|c| c.is_curly() || nested && c.is(&Token::Semicolon));
    let mut prelude: Vec<Component> = rest.by_ref().take(n.unwrap_or(usize::MAX)).collect();
    let next = rest.as_slice().first();
    if !next.is_some_and(Component::is_curly) {
        return Err(if nested { "invalid-declaration" } else { "missing-block" });
    }
    let mut words = prelude.iter().filter(|c| !c.is_whitespace());
    if words.next().and_then(Component::ident).is_some_and(|name| name.starts_with("--"))
        && words.next().is_some_and(|c| c.is(&Token::Colon))
    {
        // (in a block it was a declaration, so this is not one)
        rest.next();
        return Err("ambiguous-rule");
    }
    trim_end(&mut prelude);
    let Some((block, inner)) = rest.next().and_then(open_block) else { return Err("missing-block") };
    let pos = prelude.first().map_or(block.pos, |c| c.pos);
    Ok((Rule { at: None, prelude, block: Some(block), pos }, inner))
}

impl StyleSheet {
    /// A text's components, with options.
    pub(super) fn components(text: &str, opts: &CssOptions) -> Result<Vec<Component>, DataError> {
        Parser::new(text, opts)?.components()
    }

    /// Reads a style sheet, with the usual limits. Only they can fail.
    pub fn parse(text: &str) -> Result<StyleSheet, DataError> {
        StyleSheet::parse_with(text, &CssOptions::default())
    }

    /// Reads a style sheet. Only the limits can fail.
    pub fn parse_with(text: &str, opts: &CssOptions) -> Result<StyleSheet, DataError> {
        let mut p = Parser::new(text, opts)?;
        let list = p.components()?;
        let items = p.items(list, Place::Top)?;
        let rules = items.into_iter().filter_map(|i| if let Item::Rule(r) = i { Some(r) } else { None }).collect();
        Ok(StyleSheet { rules, errors: p.finish_errors() })
    }

    /// Reads a style sheet's bytes, in the encoding that [`StyleSheet::encoding`] finds. Places are those in the text; their
    /// offsets count bytes of its UTF-8 form.
    ///
    /// ```
    /// use brightkiln::web::css::{CssOptions, StyleSheet, Token};
    ///
    /// let sheet = StyleSheet::read(b"@charset \"windows-1252\"; a { content: '\x80' }", &CssOptions::default()).unwrap();
    /// assert!(sheet.to_string().contains("content: \"€\""));
    /// ```
    pub fn read(bytes: &[u8], opts: &CssOptions) -> Result<StyleSheet, DataError> {
        if bytes.len() as u64 > opts.limits.max_input {
            let e = format!("the input is longer than the limit of {} bytes", opts.limits.max_input);
            return Err(DataError::plain(e));
        }
        let text = StyleSheet::encoding(bytes, opts).decode(bytes).text;
        StyleSheet::parse_with(&text, &CssOptions { limits: Limits { max_input: u64::MAX, ..opts.limits }, ..*opts })
    }

    /// The encoding of a style sheet: that of its byte order mark, else [`CssOptions::encoding`], else what an `@charset` at its
    /// very start says, else [`CssOptions::fallback`].
    pub fn encoding(bytes: &[u8], opts: &CssOptions) -> Encoding {
        let declared = || {
            let rest = bytes.strip_prefix(b"@charset \"")?;
            let rest = &rest[..rest.len().min(1024 - 10)];
            let n = rest.iter().position(|&b| b == b'"')?;
            let label = std::str::from_utf8(&rest[..n]).ok().filter(|_| rest.get(n + 1) == Some(&b';'))?;
            Some(match Encoding::from_label(label)? {
                // It could be read, so it is not.
                Encoding::Utf16Le | Encoding::Utf16Be => Encoding::Utf8,
                e => e,
            })
        };
        let bom = Encoding::from_bom(bytes).map(|b| b.0);
        bom.or(opts.encoding).or_else(declared).unwrap_or(opts.fallback)
    }
}

/// What is in a block or an HTML `style` attribute, with the usual limits: declarations and rules. Only the limits can fail.
///
/// ```
/// use brightkiln::web::css::{parse_declarations, Item};
///
/// let items = parse_declarations("color: red; oops; top: 0").unwrap();
/// let names: Vec<&str> =
///     items.iter().filter_map(|i| if let Item::Declaration(d) = i { Some(d.name.as_str()) } else { None }).collect();
/// assert_eq!(names, ["color", "top"]);
/// ```
pub fn parse_declarations(text: &str) -> Result<Vec<Item>, DataError> {
    Ok(read_declarations(text, &CssOptions::default())?.0)
}

/// [`parse_declarations`] with options. Gives the errors too.
pub fn read_declarations(text: &str, opts: &CssOptions) -> Result<(Vec<Item>, Vec<CssError>), DataError> {
    let mut p = Parser::new(text, opts)?;
    let mut list = p.components()?;
    // A `}` that closes nothing ends it, as it would end the block.
    if let Some(n) = list.iter().position(|c| c.is(&Token::Close(Bracket::Curly))) {
        list.truncate(n);
    }
    let items = p.items(list, Place::Block)?;
    Ok((items, p.finish_errors()))
}

/// A list of components, with the usual limits: a value, a rule's prelude, or anything else.
///
/// ```
/// use brightkiln::web::css::{parse_components, ComponentKind};
///
/// let value = parse_components("calc(100% - 2em)").unwrap();
/// assert!(matches!(&value[0].kind, ComponentKind::Function { name, args } if name == "calc" && args.len() == 5));
/// ```
pub fn parse_components(text: &str) -> Result<Vec<Component>, DataError> {
    Parser::new(text, &CssOptions::default())?.components()
}

/// One component, with the usual limits. Nothing but whitespace may be around it.
pub fn parse_component(text: &str) -> Result<Component, DataError> {
    let list = parse_components(text)?;
    let mut words = list.into_iter().filter(|c| !c.is_whitespace());
    let first = words.next().ok_or_else(|| DataError::plain("there is nothing but whitespace"))?;
    match words.next() {
        Some(c) => Err(DataError::at(c.pos, "expected one value, found more")),
        None => Ok(first),
    }
}

impl Declaration {
    /// Reads one declaration, with the usual limits. A `;` may not follow it.
    pub fn parse(text: &str) -> Result<Declaration, DataError> {
        let opts = CssOptions::default();
        let mut p = Parser::new(text, &opts)?;
        let mut list = p.components()?;
        trim_start(&mut list);
        let end = list.iter().find(|c| c.is(&Token::Semicolon)).map(|c| c.pos);
        let start = list.first().map_or(Pos::default(), |c| c.pos);
        match (p.declaration(&mut list.into_iter())?, end) {
            (None, _) => Err(DataError::at(start, "expected a declaration, as in 'color: red'")),
            (Some(_), Some(pos)) => Err(DataError::at(pos, "expected one declaration, found ';'")),
            (Some(d), None) => Ok(d),
        }
    }

    /// Whether this is the property `name`. Case means nothing, but in custom properties.
    pub fn is(&self, name: &str) -> bool {
        self.name == name || !name.starts_with("--") && self.name.eq_ignore_ascii_case(name)
    }
}

impl Rule {
    /// Reads one rule, with the usual limits. Nothing but whitespace may be around it.
    pub fn parse(text: &str) -> Result<Rule, DataError> {
        let mut p = Parser::new(text, &CssOptions::default())?;
        let mut rest = p.components()?.into_iter();
        while rest.as_slice().first().is_some_and(Component::is_whitespace) {
            rest.next();
        }
        let Some(first) = rest.as_slice().first() else {
            return Err(DataError::plain("expected a rule, found nothing but whitespace"));
        };
        let pos = first.pos;
        let (mut rule, inner) = if matches!(first.token(), Some(Token::AtKeyword(_))) {
            at_rule(&mut rest)
        } else {
            let (rule, inner) = style_rule(&mut rest, Place::Top)
                .map_err(|_| DataError::at(pos, "expected a rule, as in 'a { color: red }'"))?;
            (rule, Some(inner))
        };
        if let Some(c) = rest.find(|c| !c.is_whitespace()) {
            return Err(DataError::at(c.pos, "expected one rule, found more"));
        }
        if let (Some(block), Some(inner)) = (&mut rule.block, inner) {
            block.items = p.items(inner, Place::Block)?;
        }
        Ok(rule)
    }

    /// Whether this is the at-rule `name` (without the `@`). Case means nothing.
    pub fn is_at(&self, name: &str) -> bool {
        self.at.as_ref().is_some_and(|at| at.eq_ignore_ascii_case(name))
    }

    /// The declarations directly in its block, in order.
    pub fn declarations(&self) -> impl Iterator<Item = &Declaration> {
        let items = self.block.iter().flat_map(|b| &b.items);
        items.filter_map(|i| if let Item::Declaration(d) = i { Some(d) } else { None })
    }

    /// The rules directly in its block, in order.
    pub fn rules(&self) -> impl Iterator<Item = &Rule> {
        let items = self.block.iter().flat_map(|b| &b.items);
        items.filter_map(|i| if let Item::Rule(r) = i { Some(r) } else { None })
    }
}
