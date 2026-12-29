//! Parsed CSS as a data document, which is how C and Python read it.

use super::parse::{Component, ComponentKind, CssError, Declaration, Item, Rule, StyleSheet};
use super::token::{Number, Token};
use super::write::components_to_string;
use crate::data::{DataError, DocBuilder, Document, Event, Limits, Pos, ReadOptions};
use crate::web::encoding::Encoding;

/// What is still to be written, the next on top.
enum Job<'a> {
    Event(Event),
    Items(std::slice::Iter<'a, Item>),
    Rules(std::slice::Iter<'a, Rule>),
    Components(std::slice::Iter<'a, Component>),
}

struct Writer<'a> {
    build: DocBuilder,
    done: Option<Document>,
    jobs: Vec<Job<'a>>,
}

impl<'a> Writer<'a> {
    fn new() -> Writer<'a> {
        let opts = ReadOptions { limits: Limits::none(), ..ReadOptions::default() };
        Writer { build: DocBuilder::new(&opts), done: None, jobs: Vec::new() }
    }

    fn at(&mut self, event: Event, pos: Pos) -> Result<(), DataError> {
        if let Some(doc) = self.build.push(event, pos)? {
            self.done = Some(doc);
        }
        Ok(())
    }

    fn put(&mut self, event: Event) -> Result<(), DataError> {
        self.at(event, Pos::default())
    }

    fn entry(&mut self, key: &str, value: Event) -> Result<(), DataError> {
        self.put(Event::Key(key.into()))?;
        self.put(value)
    }

    fn text(&mut self, key: &str, value: &str) -> Result<(), DataError> {
        self.entry(key, Event::String(value.into()))
    }

    /// An object's start, and what kind of thing it is.
    fn open(&mut self, kind: &str, pos: Pos) -> Result<(), DataError> {
        self.at(Event::StartObject, pos)?;
        self.text("type", kind)
    }

    fn number(&mut self, n: &Number) -> Result<(), DataError> {
        // Every whole number up to 2^53 is one as a float.
        let whole = n.is_integer() && n.value().abs() <= 9_007_199_254_740_992.0;
        self.entry("value", if whole { Event::Int(n.value() as i64) } else { Event::Float(n.value()) })?;
        self.text("text", n.text())
    }

    /// Writes what the jobs say, and what comes of them.
    fn run(&mut self) -> Result<(), DataError> {
        while let Some(job) = self.jobs.pop() {
            match job {
                Job::Event(e) => self.put(e)?,
                Job::Items(mut rest) => {
                    if let Some(item) = rest.next() {
                        self.jobs.push(Job::Items(rest));
                        match item {
                            Item::Declaration(d) => self.declaration(d)?,
                            Item::Rule(r) => self.rule(r)?,
                        }
                    }
                }
                Job::Rules(mut rest) => {
                    if let Some(rule) = rest.next() {
                        self.jobs.push(Job::Rules(rest));
                        self.rule(rule)?;
                    }
                }
                Job::Components(mut rest) => {
                    if let Some(c) = rest.next() {
                        self.jobs.push(Job::Components(rest));
                        self.component(c)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn rule(&mut self, rule: &'a Rule) -> Result<(), DataError> {
        self.open("rule", rule.pos)?;
        self.entry("at", rule.at.clone().map_or(Event::Null, Event::String))?;
        self.text("text", &components_to_string(&rule.prelude))?;
        self.put(Event::Key("prelude".into()))?;
        self.put(Event::StartArray)?;
        self.jobs.push(Job::Event(Event::EndObject));
        if let Some(block) = &rule.block {
            self.jobs.push(Job::Event(Event::EndArray));
            self.jobs.push(Job::Items(block.items.iter()));
            self.jobs.push(Job::Event(Event::StartArray));
        } else {
            self.jobs.push(Job::Event(Event::Null));
        }
        self.jobs.push(Job::Event(Event::Key("items".into())));
        self.jobs.push(Job::Event(Event::EndArray));
        self.jobs.push(Job::Components(rule.prelude.iter()));
        Ok(())
    }

    fn declaration(&mut self, d: &'a Declaration) -> Result<(), DataError> {
        self.open("declaration", d.pos)?;
        self.text("name", &d.name)?;
        match &d.text {
            Some(text) => self.text("text", text)?,
            None => self.text("text", &components_to_string(&d.value))?,
        }
        self.entry("important", Event::Bool(d.important))?;
        self.list("value", &d.value)
    }

    /// A list of components as the last entry of the object that is open, and that object's end.
    fn list(&mut self, key: &str, list: &'a [Component]) -> Result<(), DataError> {
        self.entry(key, Event::StartArray)?;
        self.jobs.push(Job::Event(Event::EndObject));
        self.jobs.push(Job::Event(Event::EndArray));
        self.jobs.push(Job::Components(list.iter()));
        Ok(())
    }

    fn component(&mut self, c: &'a Component) -> Result<(), DataError> {
        match &c.kind {
            ComponentKind::Function { name, args } => {
                self.open("function", c.pos)?;
                self.text("name", name)?;
                self.list("args", args)
            }
            ComponentKind::Block { bracket, items } => {
                self.open("block", c.pos)?;
                self.text("bracket", bracket.open().encode_utf8(&mut [0; 4]))?;
                self.list("items", items)
            }
            ComponentKind::Token(t) => {
                self.open(t.kind_name(), c.pos)?;
                self.token(t)?;
                self.put(Event::EndObject)
            }
        }
    }

    fn token(&mut self, t: &Token) -> Result<(), DataError> {
        match t {
            Token::Ident(s) | Token::Function(s) | Token::AtKeyword(s) | Token::String(s) | Token::Url(s) => {
                self.text("value", s)
            }
            Token::Hash { name, id } => {
                self.text("value", name)?;
                self.entry("id", Event::Bool(*id))
            }
            Token::Delim(ch) => self.text("value", ch.encode_utf8(&mut [0; 4])),
            Token::Number(n) | Token::Percentage(n) => self.number(n),
            Token::Dimension { number, unit } => {
                self.number(number)?;
                self.text("unit", unit)
            }
            Token::UnicodeRange { start, end } => {
                self.entry("start", Event::Int(i64::from(*start)))?;
                self.entry("end", Event::Int(i64::from(*end)))
            }
            Token::Open(b) => self.text("bracket", b.open().encode_utf8(&mut [0; 4])),
            Token::Close(b) => self.text("bracket", b.close().encode_utf8(&mut [0; 4])),
            Token::BadString
            | Token::BadUrl
            | Token::Whitespace
            | Token::Cdo
            | Token::Cdc
            | Token::Colon
            | Token::Semicolon
            | Token::Comma => Ok(()),
        }
    }

    /// The errors, as the last entry of the object that is open, and that object's end.
    fn errors(&mut self, errors: &[CssError]) -> Result<(), DataError> {
        self.entry("errors", Event::StartArray)?;
        for e in errors {
            self.at(Event::StartObject, e.pos)?;
            self.text("code", e.code)?;
            self.entry("line", Event::Int(e.pos.line.into()))?;
            self.entry("column", Event::Int(e.pos.column.into()))?;
            self.entry("offset", Event::Int(e.pos.offset as i64))?;
            self.put(Event::EndObject)?;
        }
        self.put(Event::EndArray)?;
        self.put(Event::EndObject)
    }

    fn end(self) -> Result<Document, DataError> {
        self.done.ok_or_else(|| DataError::plain("the document is not complete"))
    }
}

impl StyleSheet {
    /// The sheet as data: an object with `encoding`, `rules` and `errors`.
    pub(crate) fn to_data(&self, encoding: Encoding) -> Result<Document, DataError> {
        let mut w = Writer::new();
        w.put(Event::StartObject)?;
        w.text("encoding", encoding.name())?;
        w.entry("rules", Event::StartArray)?;
        w.jobs.push(Job::Rules(self.rules.iter()));
        w.run()?;
        w.put(Event::EndArray)?;
        w.errors(&self.errors)?;
        w.end()
    }
}

/// What is in a block as data: an object with `items` and `errors`.
pub(crate) fn items_to_data(items: &[Item], errors: &[CssError]) -> Result<Document, DataError> {
    let mut w = Writer::new();
    w.put(Event::StartObject)?;
    w.entry("items", Event::StartArray)?;
    w.jobs.push(Job::Items(items.iter()));
    w.run()?;
    w.put(Event::EndArray)?;
    w.errors(errors)?;
    w.end()
}

/// Components as data: an array.
pub(crate) fn components_to_data(list: &[Component]) -> Result<Document, DataError> {
    let mut w = Writer::new();
    w.put(Event::StartArray)?;
    w.jobs.push(Job::Components(list.iter()));
    w.run()?;
    w.put(Event::EndArray)?;
    w.end()
}
