//! CSS's tokens (CSS Syntax 3, section 4).

use crate::data::Pos;

/// A kind of bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bracket {
    /// `(` and `)`.
    Round,
    /// `[` and `]`.
    Square,
    /// `{` and `}`.
    Curly,
}

impl Bracket {
    /// The opening character.
    pub fn open(self) -> char {
        match self {
            Bracket::Round => '(',
            Bracket::Square => '[',
            Bracket::Curly => '{',
        }
    }

    /// The closing character.
    pub fn close(self) -> char {
        match self {
            Bracket::Round => ')',
            Bracket::Square => ']',
            Bracket::Curly => '}',
        }
    }
}

/// A number: its value, and how it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    value: f64,
    text: Box<str>,
}

impl Number {
    /// A number to write. CSS has no NaN and no infinities: they become 0 and the largest number.
    pub fn new(value: f64) -> Number {
        let value = if value.is_nan() { 0.0 } else { value.clamp(-f64::MAX, f64::MAX) };
        Number { value, text: value.to_string().into() }
    }

    fn read(text: &str) -> Number {
        let value: f64 = text.parse().unwrap_or(0.0);
        Number { value: value.clamp(-f64::MAX, f64::MAX), text: text.into() }
    }

    /// The value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// As it was written: `+007`, `1e3`.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether it is written as a whole number, with no point and no exponent. `1.0` is not.
    pub fn is_integer(&self) -> bool {
        !self.text.contains(['.', 'e', 'E'])
    }

    /// Whether it starts with `+` or `-`.
    pub fn is_signed(&self) -> bool {
        self.text.starts_with(['+', '-'])
    }

    /// A whole number's value, held to what an `i32` can be.
    pub(crate) fn as_i32(&self) -> Option<i32> {
        self.is_integer().then_some(self.value as i32)
    }
}

/// One of CSS's tokens. Comments are none. Names and strings have their escapes decoded.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Token {
    /// A name: `color`, `--main`.
    Ident(String),
    /// A name with `(` right after it, which belongs to it: `rgb(`.
    Function(String),
    /// `@media`, without the `@`.
    AtKeyword(String),
    /// `#main` or `#0af`, without the `#`.
    Hash {
        /// What follows the `#`.
        name: String,
        /// Whether that is a name, so that it can be an id selector. `0af` is not.
        id: bool,
    },
    /// Quoted text.
    String(String),
    /// Quoted text with a line end in it, which is an error.
    BadString,
    /// `url(…)` with no quotes in it. With quotes, it is a function with a string.
    Url(String),
    /// A `url(…)` that is an error.
    BadUrl,
    /// A character that is none of the others: `>`, `*`, `.`.
    Delim(char),
    /// `12`, `-0.5`, `1e3`.
    Number(Number),
    /// `50%`.
    Percentage(Number),
    /// A number with a unit: `12px`.
    Dimension {
        /// The number.
        number: Number,
        /// The unit, as it was written.
        unit: String,
    },
    /// `U+26` or `U+0-7F`: only in a `unicode-range` declaration.
    UnicodeRange {
        /// The first character's number.
        start: u32,
        /// The last one's.
        end: u32,
    },
    /// Any run of spaces, tabs and line ends.
    Whitespace,
    /// `<!--`.
    Cdo,
    /// `-->`.
    Cdc,
    /// `:`.
    Colon,
    /// `;`.
    Semicolon,
    /// `,`.
    Comma,
    /// `(`, `[` or `{`.
    Open(Bracket),
    /// `)`, `]` or `}`.
    Close(Bracket),
}

impl Token {
    /// What a parsed sheet calls it in C and Python.
    pub(crate) fn kind_name(&self) -> &'static str {
        match self {
            Token::Ident(_) => "ident",
            Token::Function(_) => "function",
            Token::AtKeyword(_) => "at-keyword",
            Token::Hash { .. } => "hash",
            Token::String(_) => "string",
            Token::BadString => "bad-string",
            Token::Url(_) => "url",
            Token::BadUrl => "bad-url",
            Token::Delim(_) => "delim",
            Token::Number(_) => "number",
            Token::Percentage(_) => "percentage",
            Token::Dimension { .. } => "dimension",
            Token::UnicodeRange { .. } => "unicode-range",
            Token::Whitespace => "whitespace",
            Token::Cdo => "cdo",
            Token::Cdc => "cdc",
            Token::Colon => "colon",
            Token::Semicolon => "semicolon",
            Token::Comma => "comma",
            Token::Open(_) => "open",
            Token::Close(_) => "close",
        }
    }
}

pub(crate) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\x0C')
}

/// Whether a name can start with it. (NUL is read as U+FFFD, which can.)
pub(crate) fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c, '_' | '\0' | '\u{B7}' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{37D}'
            | '\u{37F}'..='\u{1FFF}' | '\u{200C}' | '\u{200D}' | '\u{203F}' | '\u{2040}' | '\u{2070}'..='\u{218F}'
            | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..)
}

pub(crate) fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

/// CSS's tokens, one after another, each with where it starts. Nothing is an error: what cannot be read is
/// [`Token::BadString`], [`Token::BadUrl`] or a [`Token::Delim`].
///
/// ```
/// use brightkiln::web::css::{Token, Tokens};
///
/// let tokens: Vec<Token> = Tokens::new("--gap: /* wide */ 1.5em").map(|(token, _)| token).collect();
/// assert_eq!(tokens[0], Token::Ident("--gap".into()));
/// assert!(matches!(&tokens[4], Token::Dimension { number, unit } if number.value() == 1.5 && unit == "em"));
/// ```
#[derive(Clone, Debug)]
pub struct Tokens<'a> {
    text: &'a str,
    at: usize,
    /// The place of the last token given, up to which lines are counted.
    mark: Pos,
    /// Whether `U+26` is one token.
    ranges: bool,
    errors: Vec<(usize, &'static str)>,
}

impl<'a> Tokens<'a> {
    /// The tokens of `text`.
    pub fn new(text: &'a str) -> Tokens<'a> {
        Tokens { text, at: 0, mark: Pos::start(), ranges: false, errors: Vec::new() }
    }

    /// With `U+26` as one token.
    pub(crate) fn with_ranges(text: &'a str) -> Tokens<'a> {
        Tokens { ranges: true, ..Tokens::new(text) }
    }

    /// Goes on from a place in the text.
    pub(crate) fn start_at(&mut self, pos: Pos) {
        self.at = pos.offset as usize;
        self.mark = pos;
    }

    /// How much of the text is read, in bytes.
    pub(crate) fn offset(&self) -> usize {
        self.at
    }

    /// The errors since the last call: where they are, and what they are called.
    pub(crate) fn take_errors(&mut self) -> Vec<(usize, &'static str)> {
        std::mem::take(&mut self.errors)
    }

    /// The place of a byte at or after the last token's.
    pub(crate) fn pos_of(&self, offset: usize) -> Pos {
        let mut pos = self.mark;
        let mut last = '\0';
        for c in self.text[pos.offset as usize..offset].chars() {
            match c {
                '\n' if last == '\r' => {}
                '\n' | '\r' => (pos.line, pos.column) = (pos.line.saturating_add(1), 1),
                _ => pos.column = pos.column.saturating_add(1),
            }
            last = c;
        }
        pos.offset = offset as u64;
        pos
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek3(&self) -> [Option<char>; 3] {
        let mut c = self.rest().chars();
        [c.next(), c.next(), c.next()]
    }

    /// Moves past `c`, which comes next.
    fn skip(&mut self, c: char) {
        self.at += c.len_utf8();
    }

    fn eat_while(&mut self, f: impl Fn(char) -> bool) -> &'a str {
        let rest = self.rest();
        let n = rest.find(|c| !f(c)).unwrap_or(rest.len());
        self.at += n;
        &rest[..n]
    }

    fn error(&mut self, code: &'static str) {
        self.errors.push((self.at, code));
    }

    /// Past comments, however many follow each other.
    fn comments(&mut self) {
        while let Some(rest) = self.rest().strip_prefix("/*") {
            match rest.find("*/") {
                Some(n) => self.at += n + 4,
                None => {
                    self.at = self.text.len();
                    self.error("eof-in-comment");
                }
            }
        }
    }

    /// The character an escape stands for, after its `\`.
    fn escape(&mut self) -> char {
        let Some(c) = self.peek() else {
            self.error("eof-in-escape");
            return '\u{FFFD}';
        };
        if !c.is_ascii_hexdigit() {
            self.skip(c);
            return if c == '\0' { '\u{FFFD}' } else { c };
        }
        let mut value = 0;
        for _ in 0..6 {
            let Some(d) = self.peek().and_then(|c| c.to_digit(16)) else { break };
            value = value * 16 + d;
            self.at += 1;
        }
        if self.rest().starts_with("\r\n") {
            self.at += 2;
        } else if let Some(c) = self.peek().filter(|&c| is_space(c)) {
            self.skip(c);
        }
        char::from_u32(value).filter(|&c| c != '\0').unwrap_or('\u{FFFD}')
    }

    fn name(&mut self) -> String {
        let mut out = String::new();
        loop {
            out.push_str(self.eat_while(|c| is_name(c) && c != '\0'));
            match self.peek3() {
                [Some('\0'), ..] => {
                    self.at += 1;
                    out.push('\u{FFFD}');
                }
                [Some('\\'), next, _] if !next.is_some_and(is_newline) => {
                    self.at += 1;
                    out.push(self.escape());
                }
                _ => return out,
            }
        }
    }

    fn number(&mut self) -> Number {
        let start = self.at;
        if matches!(self.peek(), Some('+' | '-')) {
            self.at += 1;
        }
        self.eat_while(|c| c.is_ascii_digit());
        if let [Some('.'), Some('0'..='9'), _] = self.peek3() {
            self.at += 1;
            self.eat_while(|c| c.is_ascii_digit());
        }
        match self.peek3() {
            [Some('e' | 'E'), Some('0'..='9'), _] => self.at += 1,
            [Some('e' | 'E'), Some('+' | '-'), Some('0'..='9')] => self.at += 2,
            _ => return Number::read(&self.text[start..self.at]),
        }
        self.eat_while(|c| c.is_ascii_digit());
        Number::read(&self.text[start..self.at])
    }

    fn numeric(&mut self) -> Token {
        let number = self.number();
        if starts_name(self.peek3()) {
            return Token::Dimension { number, unit: self.name() };
        }
        if self.peek() == Some('%') {
            self.at += 1;
            return Token::Percentage(number);
        }
        Token::Number(number)
    }

    fn string(&mut self, quote: char) -> Token {
        let mut out = String::new();
        loop {
            out.push_str(self.eat_while(|c| c != quote && !matches!(c, '\\' | '\0' | '\n' | '\r' | '\x0C')));
            match self.peek() {
                None => {
                    self.error("eof-in-string");
                    return Token::String(out);
                }
                Some('\0') => {
                    self.at += 1;
                    out.push('\u{FFFD}');
                }
                Some('\\') => {
                    self.at += 1;
                    let rest = self.rest();
                    match self.peek() {
                        None => {}
                        Some(c) if is_newline(c) => self.at += if rest.starts_with("\r\n") { 2 } else { 1 },
                        Some(_) => out.push(self.escape()),
                    }
                }
                Some(c) if c == quote => {
                    self.at += 1;
                    return Token::String(out);
                }
                Some(_) => {
                    self.error("bad-string");
                    return Token::BadString;
                }
            }
        }
    }

    /// A name, and what a `(` after it makes of it.
    fn ident_like(&mut self) -> Token {
        let name = self.name();
        if self.peek() != Some('(') {
            return Token::Ident(name);
        }
        self.at += 1;
        if !name.eq_ignore_ascii_case("url") {
            return Token::Function(name);
        }
        let start = self.at;
        self.eat_while(is_space);
        if matches!(self.peek(), Some('"' | '\'')) {
            // The whitespace, if any, is a token of its own.
            self.at = start;
            return Token::Function(name);
        }
        self.url()
    }

    fn url(&mut self) -> Token {
        let mut out = String::new();
        loop {
            let plain = |c| !matches!(c, ')' | '"' | '\'' | '(' | '\\' | '\0'..=' ' | '\x7F');
            out.push_str(self.eat_while(plain));
            match self.peek3() {
                [Some(')'), ..] => {
                    self.at += 1;
                    return Token::Url(out);
                }
                [None, ..] => {
                    self.error("eof-in-url");
                    return Token::Url(out);
                }
                [Some('\0'), ..] => {
                    self.at += 1;
                    out.push('\u{FFFD}');
                }
                [Some(c), ..] if is_space(c) => {
                    self.eat_while(is_space);
                    if !matches!(self.peek(), None | Some(')')) {
                        return self.bad_url();
                    }
                }
                [Some('\\'), next, _] if !next.is_some_and(is_newline) => {
                    self.at += 1;
                    out.push(self.escape());
                }
                _ => return self.bad_url(),
            }
        }
    }

    fn bad_url(&mut self) -> Token {
        self.error("bad-url");
        loop {
            self.eat_while(|c| c != ')' && c != '\\');
            match self.peek3() {
                [Some('\\'), next, _] => {
                    self.at += 1;
                    if !next.is_some_and(is_newline) {
                        self.escape();
                    }
                }
                [c, ..] => {
                    self.at += usize::from(c.is_some());
                    return Token::BadUrl;
                }
            }
        }
    }

    /// `U+26`, `U+4??` or `U+0-7F`, if one is next.
    fn unicode_range(&mut self) -> Option<Token> {
        let rest = self.rest();
        let b = rest.as_bytes();
        if !(matches!(b, [b'u' | b'U', b'+', c, ..] if c.is_ascii_hexdigit() || *c == b'?')) {
            return None;
        }
        let run = |from: usize, max: usize, f: fn(&u8) -> bool| b[from..].iter().take(max).take_while(|c| f(c)).count();
        let hex = |from: usize, to: usize| u32::from_str_radix(&rest[from..to], 16).unwrap_or(0);
        let digits = run(2, 6, u8::is_ascii_hexdigit);
        let wild = run(2 + digits, 6 - digits, |c| *c == b'?');
        let mut to = 2 + digits + wild;
        let start = hex(2, 2 + digits) << (4 * wild);
        let mut end = start + ((1 << (4 * wild)) - 1);
        if wild == 0 && b.get(to) == Some(&b'-') {
            let n = run(to + 1, 6, u8::is_ascii_hexdigit);
            if n > 0 {
                end = hex(to + 1, to + 1 + n);
                to += 1 + n;
            }
        }
        self.at += to;
        Some(Token::UnicodeRange { start, end })
    }

    fn token(&mut self) -> Option<Token> {
        let next = self.peek3();
        let c = next[0]?;
        if is_space(c) {
            self.eat_while(is_space);
            return Some(Token::Whitespace);
        }
        if self.ranges {
            if let Some(t) = self.unicode_range() {
                return Some(t);
            }
        }
        if starts_number(next) {
            return Some(self.numeric());
        }
        if c == '-' && self.rest().starts_with("-->") {
            self.at += 3;
            return Some(Token::Cdc);
        }
        if starts_name(next) {
            return Some(self.ident_like());
        }
        self.skip(c);
        Some(match c {
            '"' | '\'' => self.string(c),
            '#' => {
                let id = starts_name(self.peek3());
                let escape = matches!(next, [_, Some('\\'), n] if !n.is_some_and(is_newline));
                if next[1].is_some_and(is_name) || escape {
                    Token::Hash { name: self.name(), id }
                } else {
                    Token::Delim(c)
                }
            }
            '@' if starts_name(self.peek3()) => Token::AtKeyword(self.name()),
            '<' if self.rest().starts_with("!--") => {
                self.at += 3;
                Token::Cdo
            }
            '(' => Token::Open(Bracket::Round),
            '[' => Token::Open(Bracket::Square),
            '{' => Token::Open(Bracket::Curly),
            ')' => Token::Close(Bracket::Round),
            ']' => Token::Close(Bracket::Square),
            '}' => Token::Close(Bracket::Curly),
            ',' => Token::Comma,
            ':' => Token::Colon,
            ';' => Token::Semicolon,
            '\\' => {
                self.errors.push((self.at - 1, "bad-escape"));
                Token::Delim(c)
            }
            c => Token::Delim(c),
        })
    }
}

impl Iterator for Tokens<'_> {
    type Item = (Token, Pos);

    fn next(&mut self) -> Option<(Token, Pos)> {
        self.comments();
        self.mark = self.pos_of(self.at);
        let token = self.token()?;
        Some((token, self.mark))
    }
}

/// Whether these start a name.
pub(crate) fn starts_name(next: [Option<char>; 3]) -> bool {
    let escape = |a: Option<char>, b: Option<char>| a == Some('\\') && !b.is_some_and(is_newline);
    match next[0] {
        Some('-') => next[1].is_some_and(|c| c == '-' || is_name_start(c)) || escape(next[1], next[2]),
        Some(c) => is_name_start(c) || escape(next[0], next[1]),
        None => false,
    }
}

fn starts_number(next: [Option<char>; 3]) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let from_point = |a, b| digit(a) || a == Some('.') && digit(b);
    match next[0] {
        Some('+' | '-') => from_point(next[1], next[2]),
        _ => from_point(next[0], next[1]),
    }
}
