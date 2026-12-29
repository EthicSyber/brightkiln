//! What is between `{{` and `}}`, and in `bk-if` and `bk-each`.

use std::cmp::Ordering;
use std::rc::Rc;

use crate::data::{DataError, Kind, Node, Pos};

/// How deep parentheses and `not`s nest: reading and working out an expression are recursive.
const DEEPEST: usize = 32;

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    /// A name, and the keys and places after it.
    Path(Vec<String>),
    Not(Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Compare(Compare, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Compare {
    Equal,
    Unequal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

/// A piece of a text: as it is, or an expression.
#[derive(Clone, Debug)]
pub(super) enum Part {
    Text(String),
    Hole(Expr),
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Name(String),
    Text(String),
    Number(String),
    Compare(Compare),
    Dot,
    Open,
    Close,
    /// `[`
    From,
    /// `]`
    To,
}

fn fail<T>(message: impl Into<String>) -> Result<T, DataError> {
    Err(DataError::plain(message))
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The tokens up to `}}`, if `hole`, or the text's end, and how much of the text they are.
fn tokens(text: &str, hole: bool) -> Result<(Vec<Token>, usize), DataError> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let rest = &text[at..];
        let Some(c) = rest.chars().next() else {
            if hole {
                return fail("'{{' without a '}}' after it");
            }
            return Ok((out, at));
        };
        if hole && rest.starts_with("}}") {
            return Ok((out, at + 2));
        }
        let two = |with: Compare, without: Compare| match rest.as_bytes().get(1) {
            Some(b'=') => (2, Token::Compare(with)),
            _ => (1, Token::Compare(without)),
        };
        let (len, token) = match c {
            c if c.is_whitespace() => {
                at += c.len_utf8();
                continue;
            }
            '"' | '\'' => {
                let Some(end) = rest[1..].find(c) else { return fail("a string that does not end") };
                (end + 2, Token::Text(rest[1..=end].to_string()))
            }
            '.' => (1, Token::Dot),
            '(' => (1, Token::Open),
            ')' => (1, Token::Close),
            '[' => (1, Token::From),
            ']' => (1, Token::To),
            '<' => two(Compare::LessEqual, Compare::Less),
            '>' => two(Compare::GreaterEqual, Compare::Greater),
            '=' if rest.starts_with("==") => (2, Token::Compare(Compare::Equal)),
            '!' if rest.starts_with("!=") => (2, Token::Compare(Compare::Unequal)),
            '-' | '0'..='9' => {
                // (after a dot it is a place in a list, and the dot after it is one of the path's)
                let place = out.last() == Some(&Token::Dot);
                let more = |c: char| c.is_alphanumeric() || (!place && matches!(c, '.' | '-' | '+'));
                let len = rest[1..].find(|c| !more(c)).map_or(rest.len(), |i| i + 1);
                (len, Token::Number(rest[..len].to_string()))
            }
            c if is_name(c) => {
                let len = rest.find(|c| !is_name(c) && c != '-').unwrap_or(rest.len());
                (len, Token::Name(rest[..len].to_string()))
            }
            c => return fail(format!("'{c}' has no meaning in an expression")),
        };
        out.push(token);
        at += len;
    }
}

/// Splits a text at its `{{...}}`.
pub(super) fn parts(text: &str) -> Result<Vec<Part>, DataError> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("{{") {
        if i > 0 {
            out.push(Part::Text(rest[..i].to_string()));
        }
        let (tokens, len) = tokens(&rest[i + 2..], true)?;
        out.push(Part::Hole(whole(tokens)?));
        rest = &rest[i + 2 + len..];
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest.to_string()));
    }
    Ok(out)
}

/// An expression on its own.
pub(super) fn parse(text: &str) -> Result<Expr, DataError> {
    whole(tokens(text, false)?.0)
}

/// `item in list`, `i, item in list`: the names, and the list.
pub(super) fn parse_each(text: &str) -> Result<(Option<String>, String, Expr), DataError> {
    let usage = || DataError::plain("bk-each is written 'item in list', or 'i, item in list'");
    let (names, list) = text.split_once(" in ").ok_or_else(usage)?;
    let name = |t: &str| {
        let t = t.trim();
        let ok = t.starts_with(|c: char| is_name(c) && !c.is_numeric()) && t.chars().all(|c| is_name(c) || c == '-');
        match ok && t != "loop" && word(t).is_none() {
            true => Ok(t.to_string()),
            false => fail(format!("'{t}' cannot be the name of an item")),
        }
    };
    let list = parse(list)?;
    Ok(match names.split_once(',') {
        Some((key, item)) => (Some(name(key)?), name(item)?, list),
        None => (None, name(names)?, list),
    })
}

/// The names that are no names.
fn word(name: &str) -> Option<Option<Expr>> {
    match name {
        "true" => Some(Some(Expr::Bool(true))),
        "false" => Some(Some(Expr::Bool(false))),
        "null" => Some(Some(Expr::Null)),
        "and" | "or" | "not" | "in" => Some(None),
        _ => None,
    }
}

fn whole(tokens: Vec<Token>) -> Result<Expr, DataError> {
    if tokens.is_empty() {
        return fail("an expression with nothing in it");
    }
    let mut p = Parser { tokens, at: 0 };
    let e = p.any(0)?;
    match p.at == p.tokens.len() {
        true => Ok(e),
        false => fail("an expression with something after its end"),
    }
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, token: &Token) -> bool {
        let found = self.peek() == Some(token);
        self.at += found as usize;
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Some(Token::Name(n)) if n == word);
        self.at += found as usize;
        found
    }

    fn any(&mut self, depth: usize) -> Result<Expr, DataError> {
        let mut list = vec![self.all(depth)?];
        while self.eat_word("or") {
            list.push(self.all(depth)?);
        }
        Ok(if list.len() == 1 { list.remove(0) } else { Expr::Or(list) })
    }

    fn all(&mut self, depth: usize) -> Result<Expr, DataError> {
        let mut list = vec![self.not(depth)?];
        while self.eat_word("and") {
            list.push(self.not(depth)?);
        }
        Ok(if list.len() == 1 { list.remove(0) } else { Expr::And(list) })
    }

    fn not(&mut self, depth: usize) -> Result<Expr, DataError> {
        if self.eat_word("not") {
            return Ok(Expr::Not(Box::new(self.not(deeper(depth)?)?)));
        }
        let left = self.one(depth)?;
        let Some(&Token::Compare(how)) = self.peek() else { return Ok(left) };
        self.at += 1;
        let right = self.one(depth)?;
        Ok(Expr::Compare(how, Box::new(left), Box::new(right)))
    }

    fn one(&mut self, depth: usize) -> Result<Expr, DataError> {
        let token = self.peek().cloned();
        self.at += 1;
        match token {
            None => fail("an expression that ends too early"),
            Some(Token::Text(t)) => Ok(Expr::Text(t)),
            Some(Token::Number(n)) => number(&n),
            Some(Token::Open) => {
                let e = self.any(deeper(depth)?)?;
                match self.eat(&Token::Close) {
                    true => Ok(e),
                    false => fail("a '(' without its ')'"),
                }
            }
            Some(Token::Name(n)) => match word(&n) {
                Some(Some(value)) => Ok(value),
                Some(None) => fail(format!("'{n}' without a value before or after it")),
                None => self.path(n),
            },
            Some(_) => fail("an expression with a value missing"),
        }
    }

    fn path(&mut self, name: String) -> Result<Expr, DataError> {
        let mut path = vec![name];
        loop {
            let bracket = match self.peek() {
                Some(Token::Dot) => false,
                Some(Token::From) => true,
                _ => return Ok(Expr::Path(path)),
            };
            self.at += 1;
            let key = match self.peek() {
                Some(Token::Number(n)) if n.bytes().all(|b| b.is_ascii_digit()) => n.clone(),
                Some(Token::Name(n)) if !bracket => n.clone(),
                Some(Token::Text(t)) if bracket => t.clone(),
                _ => return fail("a path is written 'a.b', 'a.0' or 'a[\"b c\"]'"),
            };
            self.at += 1;
            path.push(key);
            if bracket && !self.eat(&Token::To) {
                return fail("a '[' without its ']'");
            }
        }
    }
}

fn deeper(depth: usize) -> Result<usize, DataError> {
    match depth < DEEPEST {
        true => Ok(depth + 1),
        false => fail(format!("an expression nests at most {DEEPEST} deep")),
    }
}

fn number(text: &str) -> Result<Expr, DataError> {
    if let Ok(i) = text.parse::<i64>() {
        return Ok(Expr::Int(i));
    }
    match text.parse::<f64>() {
        // (no `-inf`)
        Ok(f) if f.is_finite() && text.ends_with(|c: char| c.is_ascii_digit()) => Ok(Expr::Float(f)),
        _ => fail(format!("'{text}' is not a number")),
    }
}

/// A value while a template is filled in. `'a` is the data and the template.
#[derive(Clone, Debug)]
pub(super) enum Val<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(&'a str),
    Made(Rc<str>),
    /// Everything else in the data: an array, an object, bytes, an element.
    Node(Node<'a>),
    /// `loop`: the turn, from 0, and how many there are.
    Loop(usize, usize),
}

impl<'a> Val<'a> {
    pub fn of(n: Node<'a>) -> Val<'a> {
        match n.kind() {
            Kind::Null => Val::Null,
            Kind::Bool => Val::Bool(n.as_bool() == Some(true)),
            Kind::Int => n.as_i64().map_or(Val::Node(n), Val::Int),
            Kind::Float => n.as_f64().map_or(Val::Node(n), Val::Float),
            Kind::String => Val::Str(n.as_str().unwrap_or("")),
            _ => Val::Node(n),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            Val::Made(s) => Some(s),
            _ => None,
        }
    }

    /// What `if` goes by.
    pub fn truth(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Bool(b) => *b,
            Val::Int(i) => *i != 0,
            Val::Float(f) => *f != 0.0 && !f.is_nan(),
            Val::Str(s) => !s.is_empty(),
            Val::Made(s) => !s.is_empty(),
            Val::Loop(..) => true,
            Val::Node(n) => match n.kind() {
                Kind::Array | Kind::Object | Kind::Bytes => !n.is_empty(),
                Kind::BigNum => n.as_f64() != Some(0.0),
                _ => true,
            },
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Val::Null => "null",
            Val::Bool(_) => "a bool",
            Val::Int(_) | Val::Float(_) => "a number",
            Val::Str(_) | Val::Made(_) => "a string",
            Val::Loop(..) => "a loop",
            Val::Node(n) => match n.kind() {
                Kind::Array => "a list",
                Kind::Object => "an object",
                Kind::BigNum => "a number",
                Kind::Bytes => "bytes",
                _ => "a node",
            },
        }
    }

    /// The value as a text's part. Null is nothing.
    pub fn write(&self, out: &mut String) -> Result<(), DataError> {
        match self {
            Val::Null => {}
            Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Val::Int(i) => out.push_str(&i.to_string()),
            Val::Float(f) => out.push_str(&float(*f)),
            Val::Str(s) => out.push_str(s),
            Val::Made(s) => out.push_str(s),
            Val::Node(n) => match n.as_bignum() {
                Some(b) => out.push_str(b),
                None => return fail(format!("{} cannot be text", self.what())),
            },
            Val::Loop(..) => return fail("a loop is not text: it has 'index', 'first', 'last' and 'length'"),
        }
        Ok(())
    }

    fn get(&self, key: &str) -> Option<Val<'a>> {
        match self {
            Val::Node(n) if n.kind() == Kind::Object => n.get(key).map(Val::of),
            Val::Node(n) if n.kind() == Kind::Array => match key {
                "length" => Some(Val::Int(n.len() as i64)),
                _ => n.at(key.parse().ok()?).map(Val::of),
            },
            Val::Loop(at, len) => match key {
                "index" => Some(Val::Int(*at as i64 + 1)),
                "first" => Some(Val::Bool(*at == 0)),
                "last" => Some(Val::Bool(at + 1 == *len)),
                "length" => Some(Val::Int(*len as i64)),
                _ => None,
            },
            _ => None,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Val::Int(i) => Some(*i as f64),
            Val::Float(f) => Some(*f),
            Val::Node(n) if n.kind() == Kind::BigNum => n.as_f64(),
            _ => None,
        }
    }

    fn order(&self, other: &Val) -> Option<Ordering> {
        match (self, other) {
            (Val::Int(a), Val::Int(b)) => Some(a.cmp(b)),
            (Val::Int(a), Val::Float(b)) => int_with_float(*a, *b),
            (Val::Float(a), Val::Int(b)) => int_with_float(*b, *a).map(Ordering::reverse),
            _ => match (self.as_str(), other.as_str()) {
                (Some(a), Some(b)) => Some(a.cmp(b)),
                _ => self.number()?.partial_cmp(&other.number()?),
            },
        }
    }

    fn same(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Null, Val::Null) => true,
            (Val::Bool(a), Val::Bool(b)) => a == b,
            (Val::Node(a), Val::Node(b)) if a.kind() != Kind::BigNum || b.kind() != Kind::BigNum => {
                a.document().same(a.id(), b.document(), b.id())
            }
            (Val::Node(a), Val::Node(b)) if a.as_bignum() == b.as_bignum() => true,
            _ => self.order(other) == Some(Ordering::Equal),
        }
    }
}

/// As exact as both are: 2^53 + 1 is not 2^53.
fn int_with_float(a: i64, b: f64) -> Option<Ordering> {
    const TOP: f64 = 9_223_372_036_854_775_808.0;
    if b.is_nan() {
        return None;
    }
    if b >= TOP {
        return Some(Ordering::Less);
    }
    if b < -TOP {
        return Some(Ordering::Greater);
    }
    let whole = b.trunc();
    Some(a.cmp(&(whole as i64)).then(0.0_f64.partial_cmp(&(b - whole))?))
}

/// As short as it can be, as JavaScript would: no `.0`, and an exponent only where there would be many zeros.
fn float(f: f64) -> String {
    let size = f.abs();
    if f.is_nan() {
        "NaN".to_string()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else if size == 0.0 {
        "0".to_string()
    } else if (1e-6..1e21).contains(&size) {
        f.to_string()
    } else {
        format!("{f:e}")
    }
}

/// The names an expression can use.
pub(super) trait Scope<'a> {
    fn look_up(&self, name: &str) -> Option<Val<'a>>;
}

impl Expr {
    /// The value. A name that is not there is an error, unless it is `asked` whether there is something.
    pub fn eval<'a>(&'a self, scope: &impl Scope<'a>, asked: bool) -> Result<Val<'a>, DataError> {
        Ok(match self {
            Expr::Null => Val::Null,
            Expr::Bool(b) => Val::Bool(*b),
            Expr::Int(i) => Val::Int(*i),
            Expr::Float(f) => Val::Float(*f),
            Expr::Text(t) => Val::Str(t),
            Expr::Path(path) => {
                let mut value = path.first().and_then(|name| scope.look_up(name));
                for (i, key) in path.iter().enumerate() {
                    if i > 0 {
                        value = value.and_then(|v| v.get(key));
                    }
                    if value.is_none() {
                        if asked {
                            return Ok(Val::Null);
                        }
                        return fail(format!("there is no '{}'", path[..=i].join(".")));
                    }
                }
                value.unwrap_or(Val::Null)
            }
            Expr::Not(e) => Val::Bool(!e.eval(scope, true)?.truth()),
            Expr::And(list) => {
                let mut last = Val::Null;
                for (i, e) in list.iter().enumerate() {
                    last = e.eval(scope, asked || i + 1 < list.len())?;
                    if !last.truth() {
                        // (nothing, so that `{{new and "new"}}` is not "false")
                        return Ok(Val::Null);
                    }
                }
                last
            }
            Expr::Or(list) => {
                let mut last = Val::Null;
                for (i, e) in list.iter().enumerate() {
                    last = e.eval(scope, asked || i + 1 < list.len())?;
                    if last.truth() {
                        break;
                    }
                }
                last
            }
            Expr::Compare(how, a, b) => {
                let (a, b) = (a.eval(scope, asked)?, b.eval(scope, asked)?);
                Val::Bool(match how {
                    Compare::Equal => a.same(&b),
                    Compare::Unequal => !a.same(&b),
                    _ => {
                        let numbers = a.number().is_some() && b.number().is_some();
                        let texts = a.as_str().is_some() && b.as_str().is_some();
                        let nothing = matches!(a, Val::Null) || matches!(b, Val::Null);
                        if !numbers && !texts && !(asked && nothing) {
                            return fail(format!("{} and {} have no order", a.what(), b.what()));
                        }
                        let order = a.order(&b);
                        match how {
                            Compare::Less => order == Some(Ordering::Less),
                            Compare::LessEqual => matches!(order, Some(Ordering::Less | Ordering::Equal)),
                            Compare::Greater => order == Some(Ordering::Greater),
                            _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
                        }
                    }
                })
            }
        })
    }
}

/// An error with a place, if it has none of its own.
pub(super) fn placed(e: DataError, pos: Pos) -> DataError {
    match e.line {
        0 => DataError { kind: e.kind, path: e.path, ..DataError::at(pos, e.message) },
        _ => e,
    }
}
