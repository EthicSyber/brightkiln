//! What each token does to the tree: the HTML Standard's 21 insertion modes and its rules for SVG and MathML (sections
//! 13.2.6.2 to 13.2.6.5).
//!
//! A rule either is done with its token or has it looked at again, mostly in another mode ([`Next::Again`]). Text comes in
//! whole runs, which the rules cut where whitespace and other characters are treated differently.
//!
//! What the standard asks of a browser alone is left out: running scripts, shadow roots (`<template shadowrootmode>` is a
//! template like others) and moving the contents of `<template for>`.

use super::super::error::DataError;
use super::super::HtmlNamespace;
use super::tags::{attr_spelling, element_spelling, is, Tag};
use super::tree::{self, El, Tree, NIL, ROOT};
use super::{doctype, tokenizer, HtmlAttr, HtmlEvent, HtmlQuirks};
use crate::web::encoding::{from_content, Encoding};
use Tag::*;

/// The standard's insertion modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

/// Whether a rule is done with its token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Done,
    Again,
}

type Rule = Result<Next, DataError>;
const DONE: Rule = Ok(Next::Done);
const AGAIN: Rule = Ok(Next::Again);

#[derive(Debug)]
struct Start {
    tag: Tag,
    name: String,
    attrs: Vec<HtmlAttr>,
    self_closing: bool,
}

impl Start {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).map(|a| &*a.value)
    }

    fn hidden(&self) -> bool {
        self.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
    }
}

/// A token but for text, which goes to [`Tree::text`].
#[derive(Debug)]
enum Token {
    Start(Start),
    End(Tag, String),
    Comment(String),
    Instruction(String, String),
    Doctype { name: Option<String>, public: Option<String>, system: Option<String>, force_quirks: bool },
    Eof,
}

fn space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ')
}

/// The whitespace `text` starts with, and the rest.
fn cut_space(text: &str) -> (&str, &str) {
    text.split_at(text.len() - text.trim_start_matches(space).len())
}

/// The elements that `generate implied end tags` closes.
fn implied(tag: Tag) -> bool {
    matches!(tag, Dd | Dt | Li | Optgroup | Opt | P | Rb | Rp | Rt | Rtc)
}

fn implied_thoroughly(tag: Tag) -> bool {
    implied(tag) || matches!(tag, Caption | Colgroup | Tbody | Td | Tfoot | Th | Thead | Tr)
}

/// The elements that may be open at the page's end.
fn may_stay_open(tag: Tag) -> bool {
    implied(tag) || matches!(tag, Tbody | Td | Tfoot | Th | Thead | Tr | Body | Html)
}

fn table_part(tag: Tag) -> bool {
    matches!(tag, Table | Tbody | Template | Tfoot | Thead | Tr)
}

const HTML: HtmlNamespace = HtmlNamespace::Html;

impl Tree {
    // The dispatcher

    /// Takes a token.
    pub(super) fn take(&mut self, event: HtmlEvent) -> Result<(), DataError> {
        let skip = std::mem::take(&mut self.skip_line_end);
        let mut token = match event {
            HtmlEvent::Text(text) => {
                return self.text(if skip { text.strip_prefix('\n').unwrap_or(&text) } else { &text });
            }
            HtmlEvent::Start { name, attrs, self_closing } => {
                Token::Start(Start { tag: Tag::of(&name), name, attrs, self_closing })
            }
            HtmlEvent::End { name } => Token::End(Tag::of(&name), name),
            HtmlEvent::Comment(text) => Token::Comment(text),
            HtmlEvent::Instruction { target, data } => Token::Instruction(target, data),
            HtmlEvent::Doctype { name, public, system, force_quirks } => {
                Token::Doctype { name, public, system, force_quirks }
            }
        };
        self.token(&mut token)
    }

    /// Takes the end of the input.
    pub(super) fn end(&mut self) -> Result<(), DataError> {
        self.token(&mut Token::Eof)
    }

    fn token(&mut self, token: &mut Token) -> Result<(), DataError> {
        self.flush_table_text()?;
        while self.rule(token)? == Next::Again {}
        if let Token::Start(Start { self_closing: true, .. }) = token {
            // nothing acknowledged it
            self.error("non-void-html-element-start-tag-with-trailing-solidus");
        }
        Ok(())
    }

    fn rule(&mut self, token: &mut Token) -> Rule {
        if self.foreign(token) {
            self.in_foreign(token)
        } else {
            self.in_mode(self.mode, token)
        }
    }

    /// Whether the rules for SVG and MathML are the ones for `token`.
    fn foreign(&self, token: &Token) -> bool {
        let Some(e) = self.adjusted() else { return false };
        if e.space == HTML {
            return false;
        }
        match token {
            Token::Start(s) => {
                !(e.bits & is::HTML_POINT != 0
                    || (e.bits & is::TEXT_POINT != 0 && !matches!(s.tag, Mglyph | Malignmark))
                    || (e.space == HtmlNamespace::MathMl && e.tag == AnnotationXml && s.tag == Svg))
            }
            Token::Eof => false,
            _ => true,
        }
    }

    fn foreign_text(&self) -> bool {
        self.adjusted().is_some_and(|e| e.space != HTML && e.bits & (is::HTML_POINT | is::TEXT_POINT) == 0)
    }

    fn in_mode(&mut self, mode: Mode, token: &mut Token) -> Rule {
        match mode {
            Mode::Initial => self.initial(token),
            Mode::BeforeHtml => self.before_html(token),
            Mode::BeforeHead => self.before_head(token),
            Mode::InHead => self.in_head(token),
            Mode::InHeadNoscript => self.in_head_noscript(token),
            Mode::AfterHead => self.after_head(token),
            Mode::InBody => self.in_body(token),
            Mode::Text => self.in_text(token),
            // (its text is taken out before each token, so nothing is left in the mode)
            Mode::InTable | Mode::InTableText => self.in_table(token),
            Mode::InCaption => self.in_caption(token),
            Mode::InColumnGroup => self.in_column_group(token),
            Mode::InTableBody => self.in_table_body(token),
            Mode::InRow => self.in_row(token),
            Mode::InCell => self.in_cell(token),
            Mode::InTemplate => self.in_template(token),
            Mode::AfterBody => self.after_body(token),
            Mode::InFrameset => self.in_frameset(token),
            Mode::AfterFrameset => self.after_frameset(token),
            Mode::AfterAfterBody => self.after_after_body(token),
            Mode::AfterAfterFrameset => self.after_after_frameset(token),
        }
    }

    // Text

    fn text(&mut self, mut text: &str) -> Result<(), DataError> {
        while !text.is_empty() {
            if self.foreign_text() {
                if text.contains(|c| !space(c) && c != '\0') {
                    self.frameset_ok = false;
                }
                if !text.contains('\0') {
                    return self.insert_text(text);
                }
                self.error("unexpected-null-character");
                return self.insert_text(&text.replace('\0', "\u{FFFD}"));
            }
            let (white, rest) = cut_space(text);
            match self.mode {
                Mode::InBody | Mode::InCaption | Mode::InCell | Mode::InTemplate => return self.body_text(text),
                Mode::Text => return self.insert_text(text),
                Mode::InTableText => {
                    if self.table_text.is_empty() {
                        self.table_text_pos = self.pos;
                    }
                    self.table_text.push_str(text);
                    return Ok(());
                }
                Mode::InTable | Mode::InTableBody | Mode::InRow => {
                    if !table_part(self.current_tag()) {
                        self.error("misplaced-in-table");
                        return self.fostering(|t| t.body_text(text));
                    }
                    (self.original, self.mode) = (self.mode, Mode::InTableText);
                    continue;
                }
                Mode::Initial => {
                    if !rest.is_empty() {
                        self.no_doctype();
                    }
                }
                Mode::BeforeHtml => {
                    if !rest.is_empty() {
                        self.implied_html()?;
                    }
                }
                Mode::BeforeHead => {
                    if !rest.is_empty() {
                        self.implied_head()?;
                    }
                }
                Mode::InHead => {
                    self.insert_text(white)?;
                    if !rest.is_empty() {
                        self.leave_head();
                    }
                }
                Mode::InHeadNoscript => {
                    self.insert_text(white)?;
                    if !rest.is_empty() {
                        self.leave_noscript();
                    }
                }
                Mode::AfterHead => {
                    self.insert_text(white)?;
                    if !rest.is_empty() {
                        self.implied_body()?;
                    }
                }
                Mode::InColumnGroup => {
                    self.insert_text(white)?;
                    if !rest.is_empty() && !self.leave_column_group() {
                        // the characters that are not whitespace are left out
                        text = rest.trim_start_matches(|c| !space(c));
                        continue;
                    }
                }
                Mode::AfterBody | Mode::AfterAfterBody => {
                    self.body_text(white)?;
                    if !rest.is_empty() {
                        self.error("unexpected-after-body");
                        self.mode = Mode::InBody;
                    }
                }
                Mode::InFrameset | Mode::AfterFrameset | Mode::AfterAfterFrameset => {
                    let kept: String = text.chars().filter(|&c| space(c)).collect();
                    if kept.len() < text.len() {
                        self.error("unexpected-in-frameset");
                    }
                    if self.mode == Mode::AfterAfterFrameset {
                        return self.body_text(&kept);
                    }
                    return self.insert_text(&kept);
                }
            }
            text = rest;
        }
        Ok(())
    }

    fn body_text(&mut self, text: &str) -> Result<(), DataError> {
        let kept;
        let text = if text.contains('\0') {
            self.error("unexpected-null-character");
            kept = text.replace('\0', "");
            &kept
        } else {
            text
        };
        if text.is_empty() {
            return Ok(());
        }
        self.reopen_formatting()?;
        if text.contains(|c| !space(c)) {
            self.frameset_ok = false;
        }
        self.insert_text(text)
    }

    /// Puts what is done in it before the table that is open, where it would go into the table's own parts.
    fn fostering<T>(&mut self, f: impl FnOnce(&mut Tree) -> T) -> T {
        self.foster = true;
        let done = f(self);
        self.foster = false;
        done
    }

    /// The "in table text" mode's end, before any token but text.
    fn flush_table_text(&mut self) -> Result<(), DataError> {
        if self.mode != Mode::InTableText {
            return Ok(());
        }
        self.mode = self.original;
        let text = std::mem::take(&mut self.table_text);
        let pos = std::mem::replace(&mut self.pos, self.table_text_pos);
        self.place_table_text(&text)?;
        self.pos = pos;
        Ok(())
    }

    fn place_table_text(&mut self, text: &str) -> Result<(), DataError> {
        if text.contains(|c| !space(c) && c != '\0') {
            self.error("misplaced-in-table");
            return self.fostering(|t| t.body_text(text));
        }
        if text.contains('\0') {
            self.error("unexpected-null-character");
        }
        self.insert_text(&text.replace('\0', ""))
    }

    // Shared steps

    /// Inserts the element of a start tag, HTML's own.
    fn insert(&mut self, s: &mut Start) -> Result<u32, DataError> {
        let (name, attrs) = (std::mem::take(&mut s.name), std::mem::take(&mut s.attrs));
        self.insert_element(El::new(HTML, s.tag, name, attrs))
    }

    fn insert_new(&mut self, tag: Tag, name: &str) -> Result<u32, DataError> {
        self.insert_element(El::new(HTML, tag, name.to_string(), Vec::new()))
    }

    /// Inserts an element that has no contents.
    fn insert_void(&mut self, s: &mut Start) -> Rule {
        self.insert(s)?;
        self.pop();
        s.self_closing = false;
        DONE
    }

    /// Inserts an element that holds only text, up to its end tag.
    fn insert_raw(&mut self, s: &mut Start, mode: tokenizer::Mode) -> Rule {
        self.insert(s)?;
        self.read_as = Some(mode);
        (self.original, self.mode) = (self.mode, Mode::Text);
        DONE
    }

    fn insert_foreign(&mut self, s: &mut Start, space: HtmlNamespace) -> Rule {
        let mut name = std::mem::take(&mut s.name);
        let mut attrs = std::mem::take(&mut s.attrs);
        if let Some(n) = element_spelling(space, &name) {
            name = n.to_string();
        }
        for a in &mut attrs {
            if let Some(n) = attr_spelling(space, &a.name) {
                a.name = n.to_string();
            }
            let uri = match &*a.name {
                "xmlns" => space.uri(),
                "xmlns:xlink" => super::super::namespace::XLINK_NS,
                _ => continue,
            };
            if a.value != uri {
                self.error("unexpected-namespace");
            }
        }
        self.insert_element(El::new(space, s.tag, name, attrs))?;
        if std::mem::take(&mut s.self_closing) {
            self.pop();
        }
        DONE
    }

    /// Inserts a comment or instruction in the current node, or in `parent`.
    fn insert_other(&mut self, token: &mut Token, parent: Option<u32>) -> Rule {
        let at = parent.map_or_else(|| self.place(None), |p| (p, NIL));
        match token {
            Token::Comment(text) => self.insert_comment(text, at)?,
            Token::Instruction(target, data) => self.insert_instruction((target, data), at)?,
            _ => {}
        }
        DONE
    }

    fn ignore_start(&mut self) -> Rule {
        self.error("unexpected-start-tag");
        DONE
    }

    fn ignore_end(&mut self) -> Rule {
        self.error("unexpected-end-tag");
        DONE
    }

    fn ignore_doctype(&mut self) -> Rule {
        self.error("unexpected-doctype");
        DONE
    }

    fn close_implied(&mut self, but: Tag) {
        while implied(self.current_tag()) && self.current_tag() != but {
            self.pop();
        }
    }

    /// Closes an element and those left open in it.
    fn close_element(&mut self, tag: Tag) {
        self.close_implied(if implied(tag) { tag } else { Other });
        if self.current_tag() != tag {
            self.error("unclosed-element");
        }
        self.pop_to(|t| t == tag);
    }

    /// "Close a p element", if there is one in button scope.
    fn close_p(&mut self) {
        if self.in_scope(P, is::SCOPE | is::BUTTON_SCOPE) {
            self.close_element(P);
        }
    }

    fn no_doctype(&mut self) {
        self.error("missing-doctype");
        self.quirks = HtmlQuirks::Full;
        self.mode = Mode::BeforeHtml;
    }

    fn html(&mut self, attrs: Vec<HtmlAttr>) -> Result<(), DataError> {
        let node = self.make_element(El::new(HTML, Html, "html".to_string(), attrs))?;
        self.link(node, (ROOT, NIL));
        self.push(node)?;
        self.mode = Mode::BeforeHead;
        Ok(())
    }

    fn implied_html(&mut self) -> Rule {
        self.html(Vec::new())?;
        AGAIN
    }

    fn implied_head(&mut self) -> Rule {
        self.head = self.insert_new(Head, "head")?;
        self.mode = Mode::InHead;
        AGAIN
    }

    fn leave_head(&mut self) -> Next {
        self.pop();
        self.mode = Mode::AfterHead;
        Next::Again
    }

    fn leave_noscript(&mut self) -> Next {
        self.error("unexpected-in-noscript");
        self.pop();
        self.mode = Mode::InHead;
        Next::Again
    }

    fn implied_body(&mut self) -> Rule {
        self.insert_new(Body, "body")?;
        self.frameset_ok = true;
        self.mode = Mode::InBody;
        AGAIN
    }

    /// Leaves the column group; false if there is none, and what is not allowed in one is left out.
    fn leave_column_group(&mut self) -> bool {
        if self.current_tag() != Colgroup {
            self.error("misplaced-in-table");
            return false;
        }
        self.pop();
        self.mode = Mode::InTable;
        true
    }

    /// "Reset the insertion mode appropriately".
    pub(super) fn reset_mode(&mut self) {
        for i in (0..self.stack.len()).rev() {
            let last = i == 0;
            let tag = match &self.context {
                Some(e) if last => {
                    if e.space == HTML {
                        e.tag
                    } else {
                        Other
                    }
                }
                _ => self.tag(self.stack[i]),
            };
            self.mode = match tag {
                Td | Th if !last => Mode::InCell,
                Tr => Mode::InRow,
                Tbody | Thead | Tfoot => Mode::InTableBody,
                Caption => Mode::InCaption,
                Colgroup => Mode::InColumnGroup,
                Table => Mode::InTable,
                Template => self.templates.last().copied().unwrap_or(Mode::InBody),
                Head if !last => Mode::InHead,
                Body => Mode::InBody,
                Frameset => Mode::InFrameset,
                Html if self.head == NIL => Mode::BeforeHead,
                Html => Mode::AfterHead,
                _ if last => Mode::InBody,
                _ => continue,
            };
            return;
        }
    }

    // The modes

    fn initial(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => self.insert_other(token, Some(ROOT)),
            Token::Doctype { name, public, system, force_quirks } => {
                let text = doctype::text(name.as_deref(), public.as_deref(), system.as_deref(), *force_quirks);
                self.quirks = doctype::quirks(name.as_deref(), public.as_deref(), system.as_deref(), *force_quirks);
                let legacy = system.as_deref().is_none_or(|s| s == "about:legacy-compat");
                if name.as_deref() != Some("html") || public.is_some() || !legacy {
                    self.error("obsolete-doctype");
                }
                self.insert_doctype(text)?;
                self.mode = Mode::BeforeHtml;
                DONE
            }
            _ => {
                self.no_doctype();
                AGAIN
            }
        }
    }

    fn before_html(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Doctype { .. } => self.ignore_doctype(),
            Token::Comment(_) | Token::Instruction(..) => self.insert_other(token, Some(ROOT)),
            Token::Start(s) if s.tag == Html => {
                self.html(std::mem::take(&mut s.attrs))?;
                DONE
            }
            Token::End(tag, _) if !matches!(tag, Head | Body | Html | Br) => self.ignore_end(),
            _ => self.implied_html(),
        }
    }

    fn before_head(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Doctype { .. } => self.ignore_doctype(),
            Token::Comment(_) | Token::Instruction(..) => self.insert_other(token, None),
            Token::Start(s) if s.tag == Html => self.in_body(token),
            Token::Start(s) if s.tag == Head => {
                self.head = self.insert(s)?;
                self.mode = Mode::InHead;
                DONE
            }
            Token::End(tag, _) if !matches!(tag, Head | Body | Html | Br) => self.ignore_end(),
            _ => self.implied_head(),
        }
    }

    fn in_head(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Start(s) => match s.tag {
                Html => return self.in_body(token),
                Meta => {
                    self.declared = declared_encoding(s).or(self.declared);
                    return self.insert_void(s);
                }
                Base | Basefont | Bgsound | Link => return self.insert_void(s),
                Title => return self.insert_raw(s, tokenizer::Mode::Rcdata),
                Noscript if !self.scripting => {
                    self.insert(s)?;
                    self.mode = Mode::InHeadNoscript;
                    return DONE;
                }
                Noscript | Noframes | Style => return self.insert_raw(s, tokenizer::Mode::Rawtext),
                Script => return self.insert_raw(s, tokenizer::Mode::Script),
                Template => {
                    self.formatting.push(NIL);
                    self.frameset_ok = false;
                    self.mode = Mode::InTemplate;
                    self.templates.push(Mode::InTemplate);
                    self.insert(s)?;
                    return DONE;
                }
                Head => return self.ignore_start(),
                _ => {}
            },
            Token::End(tag, _) => match tag {
                Head => {
                    self.leave_head();
                    return DONE;
                }
                Template => {
                    if !self.is_open(Template) {
                        return self.ignore_end();
                    }
                    while implied_thoroughly(self.current_tag()) {
                        self.pop();
                    }
                    if self.current_tag() != Template {
                        self.error("unclosed-element");
                    }
                    self.leave_template();
                    return DONE;
                }
                Body | Html | Br => {}
                _ => return self.ignore_end(),
            },
            Token::Eof => {}
        }
        Ok(self.leave_head())
    }

    fn leave_template(&mut self) {
        self.pop_to(|t| t == Template);
        self.clear_formatting();
        self.templates.pop();
        self.reset_mode();
    }

    fn in_head_noscript(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Doctype { .. } => self.ignore_doctype(),
            Token::Start(s) if s.tag == Html => self.in_body(token),
            Token::End(Noscript, _) => {
                self.pop();
                self.mode = Mode::InHead;
                DONE
            }
            Token::Comment(_) | Token::Instruction(..) => self.in_head(token),
            Token::Start(s) if matches!(s.tag, Basefont | Bgsound | Link | Meta | Noframes | Style) => {
                self.in_head(token)
            }
            Token::Start(s) if matches!(s.tag, Head | Noscript) => self.ignore_start(),
            Token::End(tag, _) if *tag != Br => self.ignore_end(),
            _ => Ok(self.leave_noscript()),
        }
    }

    fn after_head(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Start(s) => match s.tag {
                Html => return self.in_body(token),
                Body => {
                    self.insert(s)?;
                    self.frameset_ok = false;
                    self.mode = Mode::InBody;
                    return DONE;
                }
                Frameset => {
                    self.insert(s)?;
                    self.mode = Mode::InFrameset;
                    return DONE;
                }
                Base | Basefont | Bgsound | Link | Meta | Noframes | Script | Style | Template | Title => {
                    self.error("unexpected-start-tag");
                    let head = self.head;
                    self.push(head)?;
                    let next = self.in_head(token)?;
                    self.close(head);
                    return Ok(next);
                }
                Head => return self.ignore_start(),
                _ => {}
            },
            Token::End(Template, _) => return self.in_head(token),
            Token::End(tag, _) if !matches!(tag, Body | Html | Br) => return self.ignore_end(),
            _ => {}
        }
        self.implied_body()
    }

    fn in_body(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => self.insert_other(token, None),
            Token::Doctype { .. } => self.ignore_doctype(),
            Token::Start(s) => match s.tag {
                Base | Basefont | Bgsound | Link | Meta | Noframes | Script | Style | Template | Title => {
                    self.in_head(token)
                }
                _ => self.body_start(s),
            },
            Token::End(Template, _) => self.in_head(token),
            Token::End(tag, name) => self.body_end(*tag, name),
            Token::Eof => {
                if !self.templates.is_empty() {
                    return self.in_template(token);
                }
                self.check_all_closed();
                DONE
            }
        }
    }

    fn check_all_closed(&mut self) {
        if !self.stack.iter().all(|&n| may_stay_open(self.tag(n))) {
            self.error("unclosed-element");
        }
    }

    fn body_start(&mut self, s: &mut Start) -> Rule {
        match s.tag {
            Html => {
                self.error("unexpected-start-tag");
                if !self.is_open(Template) {
                    self.add_attrs(0, std::mem::take(&mut s.attrs))?;
                }
            }
            Body => {
                self.error("unexpected-start-tag");
                if self.second_is_body() && !self.is_open(Template) {
                    self.frameset_ok = false;
                    self.add_attrs(1, std::mem::take(&mut s.attrs))?;
                }
            }
            Frameset => {
                self.error("unexpected-start-tag");
                if self.second_is_body() && self.frameset_ok {
                    self.unlink(self.stack[1]);
                    self.pop_until(|_| false);
                    self.insert(s)?;
                    self.mode = Mode::InFrameset;
                }
            }
            Address | Article | Aside | Blockquote | Center | Details | Dialog | Dir | Div | Dl | Fieldset
            | Figcaption | Figure | Footer | Header | Hgroup | Main | Menu | Nav | Ol | P | Search | Section
            | Summary | Ul => {
                self.close_p();
                self.insert(s)?;
            }
            H1 | H2 | H3 | H4 | H5 | H6 => {
                self.close_p();
                if self.current_tag().is_heading() {
                    self.error("unclosed-element");
                    self.pop();
                }
                self.insert(s)?;
            }
            Pre | Listing => {
                self.close_p();
                self.insert(s)?;
                self.skip_line_end = true;
                self.frameset_ok = false;
            }
            Form => {
                let template = self.is_open(Template) || self.context_tag() == Template;
                if self.form != tree::Form::None && !template {
                    return self.ignore_start();
                }
                self.close_p();
                let node = self.insert(s)?;
                if !template {
                    self.form = tree::Form::In(node);
                }
            }
            Li => {
                self.frameset_ok = false;
                self.close_item(|t| t == Li);
                self.insert(s)?;
            }
            Dd | Dt => {
                self.frameset_ok = false;
                self.close_item(|t| matches!(t, Dd | Dt));
                self.insert(s)?;
            }
            Plaintext => {
                self.close_p();
                self.insert(s)?;
                self.read_as = Some(tokenizer::Mode::Plaintext);
            }
            Button => {
                if self.in_scope(Button, is::SCOPE) {
                    self.error("unclosed-element");
                    self.close_implied(Other);
                    self.pop_to(|t| t == Button);
                }
                self.reopen_formatting()?;
                self.insert(s)?;
                self.frameset_ok = false;
            }
            A => {
                if let Some(i) = self.find_formatting(A) {
                    self.error("unclosed-element");
                    let old = self.formatting[i];
                    self.adopt(A, "a")?;
                    self.formatting.retain(|&n| n != old);
                    self.close(old);
                }
                self.reopen_formatting()?;
                let node = self.insert(s)?;
                self.add_formatting(node);
            }
            B | Big | Code | Em | Font | I | S | Small | Strike | Strong | Tt | U => {
                self.reopen_formatting()?;
                let node = self.insert(s)?;
                self.add_formatting(node);
            }
            Nobr => {
                self.reopen_formatting()?;
                if self.in_scope(Nobr, is::SCOPE) {
                    self.error("unclosed-element");
                    self.adopt(Nobr, "nobr")?;
                    self.reopen_formatting()?;
                }
                let node = self.insert(s)?;
                self.add_formatting(node);
            }
            Applet | Marquee | Object => {
                self.reopen_formatting()?;
                self.insert(s)?;
                self.formatting.push(NIL);
                self.frameset_ok = false;
            }
            Table => {
                if self.quirks != HtmlQuirks::Full {
                    self.close_p();
                }
                self.insert(s)?;
                self.frameset_ok = false;
                self.mode = Mode::InTable;
            }
            Area | Br | Embed | Img | Keygen | Wbr => {
                self.reopen_formatting()?;
                self.insert_void(s)?;
                self.frameset_ok = false;
            }
            Input => {
                if self.context_tag() == Select {
                    return self.ignore_start();
                }
                if self.in_scope(Select, is::SCOPE) {
                    self.error("unclosed-element");
                    self.pop_to(|t| t == Select);
                }
                self.reopen_formatting()?;
                if !s.hidden() {
                    self.frameset_ok = false;
                }
                self.insert_void(s)?;
            }
            Param | Source | Track => return self.insert_void(s),
            Hr => {
                self.close_p();
                if self.in_scope(Select, is::SCOPE) {
                    self.close_implied(Other);
                    if self.in_scope(Opt, is::SCOPE) || self.in_scope(Optgroup, is::SCOPE) {
                        self.error("unclosed-element");
                    }
                }
                self.insert_void(s)?;
                self.frameset_ok = false;
            }
            Image => {
                self.error("unexpected-start-tag");
                (s.tag, s.name) = (Img, "img".to_string());
                return AGAIN;
            }
            Textarea => {
                self.insert_raw(s, tokenizer::Mode::Rcdata)?;
                self.skip_line_end = true;
                self.frameset_ok = false;
            }
            Xmp => {
                self.close_p();
                self.reopen_formatting()?;
                self.frameset_ok = false;
                return self.insert_raw(s, tokenizer::Mode::Rawtext);
            }
            Iframe => {
                self.frameset_ok = false;
                return self.insert_raw(s, tokenizer::Mode::Rawtext);
            }
            Noembed => return self.insert_raw(s, tokenizer::Mode::Rawtext),
            Noscript if self.scripting => return self.insert_raw(s, tokenizer::Mode::Rawtext),
            Select => {
                if self.context_tag() == Select {
                    return self.ignore_start();
                }
                if self.in_scope(Select, is::SCOPE) {
                    self.error("unexpected-start-tag");
                    self.pop_to(|t| t == Select);
                    return DONE;
                }
                self.reopen_formatting()?;
                self.insert(s)?;
                self.frameset_ok = false;
            }
            Opt => {
                if self.in_scope(Select, is::SCOPE) {
                    self.close_implied(Optgroup);
                    if self.in_scope(Opt, is::SCOPE) {
                        self.error("unclosed-element");
                    }
                } else if self.current_tag() == Opt {
                    self.pop();
                }
                self.reopen_formatting()?;
                self.insert(s)?;
            }
            Optgroup => {
                if self.in_scope(Select, is::SCOPE) {
                    self.close_implied(Other);
                    if self.in_scope(Opt, is::SCOPE) || self.in_scope(Optgroup, is::SCOPE) {
                        self.error("unclosed-element");
                    }
                } else if self.current_tag() == Opt {
                    self.pop();
                }
                self.reopen_formatting()?;
                self.insert(s)?;
            }
            Rb | Rtc | Rp | Rt => {
                if self.in_scope(Ruby, is::SCOPE) {
                    let but = if matches!(s.tag, Rp | Rt) { Rtc } else { Other };
                    self.close_implied(but);
                    let current = self.current_tag();
                    if current != Ruby && (but == Other || current != but) {
                        self.error("unclosed-element");
                    }
                }
                self.insert(s)?;
            }
            Math | Svg => {
                self.reopen_formatting()?;
                let space = if s.tag == Math { HtmlNamespace::MathMl } else { HtmlNamespace::Svg };
                return self.insert_foreign(s, space);
            }
            Caption | Col | Colgroup | Frame | Head | Tbody | Td | Tfoot | Th | Thead | Tr => {
                return self.ignore_start();
            }
            _ => {
                self.reopen_formatting()?;
                self.insert(s)?;
            }
        }
        DONE
    }

    fn context_tag(&self) -> Tag {
        self.context.as_ref().filter(|e| e.space == HTML).map_or(Other, |e| e.tag)
    }

    fn second_is_body(&self) -> bool {
        self.stack.get(1).is_some_and(|&n| self.tag(n) == Body)
    }

    /// Closes the list item before one that starts.
    fn close_item(&mut self, item: impl Fn(Tag) -> bool) {
        for i in (0..self.stack.len()).rev() {
            let node = self.stack[i];
            let tag = self.tag(node);
            if item(tag) {
                self.close_element(tag);
                break;
            }
            if self.bits(node) & is::SPECIAL != 0 && !matches!(tag, Address | Div | P) {
                break;
            }
        }
        self.close_p();
    }

    fn body_end(&mut self, tag: Tag, name: &str) -> Rule {
        match tag {
            Body | Html => {
                if !self.in_scope(Body, is::SCOPE) {
                    return self.ignore_end();
                }
                self.check_all_closed();
                self.mode = Mode::AfterBody;
                if tag == Html {
                    return AGAIN;
                }
            }
            Address | Article | Aside | Blockquote | Button | Center | Details | Dialog | Dir | Div | Dl | Fieldset
            | Figcaption | Figure | Footer | Header | Hgroup | Listing | Main | Menu | Nav | Ol | Pre | Search
            | Section | Select | Summary | Ul | Dd | Dt => {
                if !self.in_scope(tag, is::SCOPE) {
                    return self.ignore_end();
                }
                self.close_element(tag);
            }
            Form if !(self.is_open(Template) || self.context_tag() == Template) => {
                let form = std::mem::replace(&mut self.form, tree::Form::None);
                let tree::Form::In(node) = form else { return self.ignore_end() };
                if !self.node_in_scope(node) {
                    return self.ignore_end();
                }
                self.close_implied(Other);
                if self.current() != node {
                    self.error("unclosed-element");
                }
                self.close(node);
            }
            Form => {
                if !self.in_scope(Form, is::SCOPE) {
                    return self.ignore_end();
                }
                self.close_element(Form);
            }
            P => {
                if !self.in_scope(P, is::SCOPE | is::BUTTON_SCOPE) {
                    self.error("unexpected-end-tag");
                    self.insert_new(P, "p")?;
                }
                self.close_p();
            }
            Li => {
                if !self.in_scope(Li, is::SCOPE | is::LIST_SCOPE) {
                    return self.ignore_end();
                }
                self.close_element(Li);
            }
            H1 | H2 | H3 | H4 | H5 | H6 => {
                if !self.any_in_scope(Tag::is_heading, is::SCOPE) {
                    return self.ignore_end();
                }
                self.close_implied(Other);
                if self.current_tag() != tag {
                    self.error("unclosed-element");
                }
                self.pop_to(Tag::is_heading);
            }
            A | B | Big | Code | Em | Font | I | Nobr | S | Small | Strike | Strong | Tt | U => {
                self.adopt(tag, name)?
            }
            Applet | Marquee | Object => {
                if !self.in_scope(tag, is::SCOPE) {
                    return self.ignore_end();
                }
                self.close_element(tag);
                self.clear_formatting();
            }
            Br => {
                self.error("unexpected-end-tag");
                self.reopen_formatting()?;
                self.insert_new(Br, "br")?;
                self.pop();
                self.frameset_ok = false;
            }
            _ => self.close_other(tag, name),
        }
        DONE
    }

    /// "Any other end tag".
    fn close_other(&mut self, tag: Tag, name: &str) {
        for i in (0..self.stack.len()).rev() {
            let node = self.stack[i];
            let Some(e) = self.el(node) else { break };
            if e.space == HTML && e.tag == tag && e.name == name {
                while self.current() != node && implied(self.current_tag()) && self.current_tag() != tag {
                    self.pop();
                }
                if self.current() != node {
                    self.error("unclosed-element");
                }
                while self.stack.len() > i {
                    self.pop();
                }
                return;
            }
            if e.bits & is::SPECIAL != 0 {
                break;
            }
        }
        self.error("unexpected-end-tag");
    }

    /// The "adoption agency algorithm": an end tag of a formatting element, wherever that is.
    fn adopt(&mut self, tag: Tag, name: &str) -> Result<(), DataError> {
        if self.current_tag() == tag && !self.formatting.contains(&self.current()) {
            self.pop();
            return Ok(());
        }
        for _ in 0..8 {
            let Some(entry) = self.find_formatting(tag) else {
                self.close_other(tag, name);
                return Ok(());
            };
            let old = self.formatting[entry];
            let Some(at) = self.stack.iter().rposition(|&n| n == old) else {
                self.error("unexpected-end-tag");
                self.formatting.remove(entry);
                return Ok(());
            };
            if !self.node_in_scope(old) {
                self.error("unexpected-end-tag");
                return Ok(());
            }
            if self.current() != old {
                self.error("misnested-end-tag");
            }
            let special = self.stack[at..].iter().position(|&n| self.bits(n) & is::SPECIAL != 0);
            let Some(mut i) = special.map(|n| at + n) else {
                while self.stack.len() > at {
                    self.pop();
                }
                self.formatting.remove(entry);
                return Ok(());
            };
            let block = self.stack[i];
            let around = self.stack[at.saturating_sub(1)];
            let mut bookmark = entry;
            let mut last = block;
            for inner in 1.. {
                i -= 1;
                let node = self.stack[i];
                if node == old {
                    break;
                }
                let mut place = self.formatting.iter().rposition(|&n| n == node);
                if let (true, Some(n)) = (inner > 3, place) {
                    self.formatting.remove(n);
                    if n < bookmark {
                        bookmark -= 1;
                    }
                    place = None;
                }
                let Some(n) = place else {
                    self.close_at(i);
                    continue;
                };
                let new = self.make_again(node)?;
                self.formatting[n] = new;
                self.close_at(i);
                self.open_at(i, new);
                if last == block {
                    bookmark = n + 1;
                }
                self.unlink(last);
                self.link(last, (new, NIL));
                last = new;
            }
            self.unlink(last);
            self.link(last, self.place(Some(around)));
            let new = self.make_again(old)?;
            self.move_children(block, new);
            self.link(new, (block, NIL));
            if let Some(n) = self.formatting.iter().rposition(|&n| n == old) {
                self.formatting.remove(n);
                if n < bookmark {
                    bookmark -= 1;
                }
            }
            self.formatting.insert(bookmark, new);
            self.close(old);
            let below = self.stack.iter().rposition(|&n| n == block).map_or(self.stack.len(), |n| n + 1);
            self.open_at(below, new);
        }
        Ok(())
    }

    fn in_text(&mut self, token: &mut Token) -> Rule {
        self.pop();
        self.mode = self.original;
        if let Token::Eof = token {
            self.error("unclosed-element");
            return AGAIN;
        }
        DONE
    }

    /// Closes elements until one of these is the current one.
    fn back_to(&mut self, context: impl Fn(Tag) -> bool) {
        self.pop_until(|t| context(t) || matches!(t, Template | Html));
    }

    fn in_table(&mut self, token: &mut Token) -> Rule {
        let table = |t| t == Table;
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Start(s) => match s.tag {
                Caption => {
                    self.back_to(table);
                    self.formatting.push(NIL);
                    self.insert(s)?;
                    self.mode = Mode::InCaption;
                    return DONE;
                }
                Colgroup => {
                    self.back_to(table);
                    self.insert(s)?;
                    self.mode = Mode::InColumnGroup;
                    return DONE;
                }
                Col => {
                    self.back_to(table);
                    self.insert_new(Colgroup, "colgroup")?;
                    self.mode = Mode::InColumnGroup;
                    return AGAIN;
                }
                Tbody | Tfoot | Thead => {
                    self.back_to(table);
                    self.insert(s)?;
                    self.mode = Mode::InTableBody;
                    return DONE;
                }
                Td | Th | Tr => {
                    self.back_to(table);
                    self.insert_new(Tbody, "tbody")?;
                    self.mode = Mode::InTableBody;
                    return AGAIN;
                }
                Table => {
                    self.error("unclosed-element");
                    if !self.in_scope(Table, is::TABLE_SCOPE) {
                        return DONE;
                    }
                    self.pop_to(table);
                    self.reset_mode();
                    return AGAIN;
                }
                Style | Script | Template => return self.in_head(token),
                Input if s.hidden() => {
                    self.error("misplaced-in-table");
                    return self.insert_void(s);
                }
                Form => {
                    self.error("misplaced-in-table");
                    let template = self.is_open(Template) || self.context_tag() == Template;
                    if self.form == tree::Form::None || template {
                        let node = self.insert(s)?;
                        if !template {
                            self.form = tree::Form::In(node);
                        }
                        self.pop();
                    }
                    return DONE;
                }
                _ => {}
            },
            Token::End(tag, _) => match tag {
                Table => {
                    if !self.in_scope(Table, is::TABLE_SCOPE) {
                        return self.ignore_end();
                    }
                    self.pop_to(table);
                    self.reset_mode();
                    return DONE;
                }
                Body | Caption | Col | Colgroup | Html | Tbody | Td | Tfoot | Th | Thead | Tr => {
                    return self.ignore_end();
                }
                Template => return self.in_head(token),
                _ => {}
            },
            Token::Eof => return self.in_body(token),
        }
        self.error("misplaced-in-table");
        self.fostering(|t| t.in_body(token))
    }

    fn in_caption(&mut self, token: &mut Token) -> Rule {
        let next = match token {
            Token::End(Caption, _) => Next::Done,
            Token::Start(Start { tag: Caption | Col | Colgroup | Tbody | Td | Tfoot | Th | Thead | Tr, .. })
            | Token::End(Table, _) => Next::Again,
            Token::End(Body | Col | Colgroup | Html | Tbody | Td | Tfoot | Th | Thead | Tr, _) => {
                return self.ignore_end();
            }
            _ => return self.in_body(token),
        };
        if !self.in_scope(Caption, is::TABLE_SCOPE) {
            self.error(if let Token::Start(_) = token { "unexpected-start-tag" } else { "unexpected-end-tag" });
            return DONE;
        }
        self.close_element(Caption);
        self.clear_formatting();
        self.mode = Mode::InTable;
        Ok(next)
    }

    fn in_column_group(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Start(s) => match s.tag {
                Html => return self.in_body(token),
                Col => return self.insert_void(s),
                Template => return self.in_head(token),
                _ => {}
            },
            Token::End(Colgroup, _) => {
                self.leave_column_group();
                return DONE;
            }
            Token::End(Col, _) => return self.ignore_end(),
            Token::End(Template, _) => return self.in_head(token),
            Token::Eof => return self.in_body(token),
            Token::End(..) => {}
        }
        Ok(if self.leave_column_group() { Next::Again } else { Next::Done })
    }

    fn in_table_body(&mut self, token: &mut Token) -> Rule {
        let body = |t| matches!(t, Tbody | Tfoot | Thead);
        let next = match token {
            Token::Start(s) => match s.tag {
                Tr => {
                    self.back_to(body);
                    self.insert(s)?;
                    self.mode = Mode::InRow;
                    return DONE;
                }
                Th | Td => {
                    self.error("unexpected-start-tag");
                    self.back_to(body);
                    self.insert_new(Tr, "tr")?;
                    self.mode = Mode::InRow;
                    return AGAIN;
                }
                Caption | Col | Colgroup | Tbody | Tfoot | Thead => Next::Again,
                _ => return self.in_table(token),
            },
            Token::End(tag, _) => match tag {
                Tbody | Tfoot | Thead => {
                    if !self.in_scope(*tag, is::TABLE_SCOPE) {
                        return self.ignore_end();
                    }
                    Next::Done
                }
                Table => Next::Again,
                Body | Caption | Col | Colgroup | Html | Td | Th | Tr => return self.ignore_end(),
                _ => return self.in_table(token),
            },
            _ => return self.in_table(token),
        };
        if !self.any_in_scope(body, is::TABLE_SCOPE) {
            self.error(if let Token::Start(_) = token { "unexpected-start-tag" } else { "unexpected-end-tag" });
            return DONE;
        }
        self.back_to(body);
        self.pop();
        self.mode = Mode::InTable;
        Ok(next)
    }

    fn in_row(&mut self, token: &mut Token) -> Rule {
        let row = |t| t == Tr;
        let next = match token {
            Token::Start(s) => match s.tag {
                Th | Td => {
                    self.back_to(row);
                    self.insert(s)?;
                    self.mode = Mode::InCell;
                    self.formatting.push(NIL);
                    return DONE;
                }
                Caption | Col | Colgroup | Tbody | Tfoot | Thead | Tr => Next::Again,
                _ => return self.in_table(token),
            },
            Token::End(tag, _) => match tag {
                Tr => Next::Done,
                Table => Next::Again,
                Tbody | Tfoot | Thead => {
                    if !self.in_scope(*tag, is::TABLE_SCOPE) {
                        return self.ignore_end();
                    }
                    if !self.in_scope(Tr, is::TABLE_SCOPE) {
                        return DONE;
                    }
                    Next::Again
                }
                Body | Caption | Col | Colgroup | Html | Td | Th => return self.ignore_end(),
                _ => return self.in_table(token),
            },
            _ => return self.in_table(token),
        };
        if !self.in_scope(Tr, is::TABLE_SCOPE) {
            self.error(if let Token::Start(_) = token { "unexpected-start-tag" } else { "unexpected-end-tag" });
            return DONE;
        }
        self.back_to(row);
        self.pop();
        self.mode = Mode::InTableBody;
        Ok(next)
    }

    fn in_cell(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::End(tag @ (Td | Th), _) => {
                let tag = *tag;
                if !self.in_scope(tag, is::TABLE_SCOPE) {
                    return self.ignore_end();
                }
                self.close_cell(|t| t == tag);
                DONE
            }
            Token::Start(Start { tag: Caption | Col | Colgroup | Tbody | Td | Tfoot | Th | Thead | Tr, .. }) => {
                self.close_cell(|t| matches!(t, Td | Th));
                AGAIN
            }
            Token::End(Body | Caption | Col | Colgroup | Html, _) => self.ignore_end(),
            Token::End(tag @ (Table | Tbody | Tfoot | Thead | Tr), _) => {
                if !self.in_scope(*tag, is::TABLE_SCOPE) {
                    return self.ignore_end();
                }
                self.close_cell(|t| matches!(t, Td | Th));
                AGAIN
            }
            _ => self.in_body(token),
        }
    }

    fn close_cell(&mut self, cell: impl Fn(Tag) -> bool) {
        self.close_implied(Other);
        if !cell(self.current_tag()) {
            self.error("unclosed-element");
        }
        self.pop_to(cell);
        self.clear_formatting();
        self.mode = Mode::InRow;
    }

    fn in_template(&mut self, token: &mut Token) -> Rule {
        let mode = match token {
            Token::Comment(_) | Token::Instruction(..) | Token::Doctype { .. } => return self.in_body(token),
            Token::Start(s) => match s.tag {
                Base | Basefont | Bgsound | Link | Meta | Noframes | Script | Style | Template | Title => {
                    return self.in_head(token);
                }
                Caption | Colgroup | Tbody | Tfoot | Thead => Mode::InTable,
                Col => Mode::InColumnGroup,
                Tr => Mode::InTableBody,
                Td | Th => Mode::InRow,
                _ => Mode::InBody,
            },
            Token::End(Template, _) => return self.in_head(token),
            Token::End(..) => return self.ignore_end(),
            Token::Eof => {
                if !self.is_open(Template) {
                    // (what goes into a template, read on its own)
                    self.check_all_closed();
                    return DONE;
                }
                self.error("unclosed-element");
                self.leave_template();
                return AGAIN;
            }
        };
        self.templates.pop();
        self.templates.push(mode);
        self.mode = mode;
        AGAIN
    }

    fn after_body(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => {
                let html = self.stack.first().copied();
                return self.insert_other(token, html);
            }
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Start(s) if s.tag == Html => return self.in_body(token),
            Token::End(Html, _) => {
                if self.context.is_some() {
                    return self.ignore_end();
                }
                self.mode = Mode::AfterAfterBody;
                return DONE;
            }
            Token::Eof => return DONE,
            _ => {}
        }
        self.error("unexpected-after-body");
        self.mode = Mode::InBody;
        AGAIN
    }

    fn in_frameset(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Start(s) => match s.tag {
                Html => return self.in_body(token),
                Frameset => {
                    self.insert(s)?;
                    return DONE;
                }
                Frame => return self.insert_void(s),
                Noframes => return self.in_head(token),
                _ => {}
            },
            Token::End(Frameset, _) if self.stack.len() > 1 => {
                self.pop();
                if self.context.is_none() && self.current_tag() != Frameset {
                    self.mode = Mode::AfterFrameset;
                }
                return DONE;
            }
            Token::Eof => {
                if self.stack.len() > 1 {
                    self.error("unclosed-element");
                }
                return DONE;
            }
            Token::End(..) => {}
        }
        self.error("unexpected-in-frameset");
        DONE
    }

    fn after_frameset(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, None),
            Token::Doctype { .. } => return self.ignore_doctype(),
            Token::Start(s) if s.tag == Html => return self.in_body(token),
            Token::Start(s) if s.tag == Noframes => return self.in_head(token),
            Token::End(Html, _) => {
                self.mode = Mode::AfterAfterFrameset;
                return DONE;
            }
            Token::Eof => return DONE,
            _ => {}
        }
        self.error("unexpected-in-frameset");
        DONE
    }

    fn after_after_body(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, Some(ROOT)),
            Token::Doctype { .. } => return self.in_body(token),
            Token::Start(s) if s.tag == Html => return self.in_body(token),
            Token::Eof => return DONE,
            _ => {}
        }
        self.error("unexpected-after-body");
        self.mode = Mode::InBody;
        AGAIN
    }

    fn after_after_frameset(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => return self.insert_other(token, Some(ROOT)),
            Token::Doctype { .. } => return self.in_body(token),
            Token::Start(s) if s.tag == Html => return self.in_body(token),
            Token::Start(s) if s.tag == Noframes => return self.in_head(token),
            Token::Eof => return DONE,
            _ => {}
        }
        self.error("unexpected-in-frameset");
        DONE
    }

    // SVG and MathML

    fn in_foreign(&mut self, token: &mut Token) -> Rule {
        match token {
            Token::Comment(_) | Token::Instruction(..) => self.insert_other(token, None),
            Token::Doctype { .. } => self.ignore_doctype(),
            Token::Start(s) => {
                if super::breaks_out(&s.name, &s.attrs) {
                    self.leave_foreign("unexpected-start-tag");
                    return self.in_mode(self.mode, token);
                }
                let space = self.adjusted().map_or(HTML, |e| e.space);
                self.insert_foreign(s, space)
            }
            Token::End(Br | P, _) => {
                self.leave_foreign("unexpected-end-tag");
                self.in_mode(self.mode, token)
            }
            Token::End(_, name) => {
                for i in (0..self.stack.len()).rev() {
                    let Some(e) = self.el(self.stack[i]) else { break };
                    let current = i + 1 == self.stack.len();
                    if e.space == HTML && !current {
                        return self.in_mode(self.mode, token);
                    }
                    let same = e.name.eq_ignore_ascii_case(name);
                    if current && !same {
                        self.error("unclosed-element");
                    }
                    if i == 0 {
                        break;
                    }
                    if same {
                        while self.stack.len() > i {
                            self.pop();
                        }
                        break;
                    }
                }
                DONE
            }
            Token::Eof => self.in_mode(self.mode, token),
        }
    }

    /// Closes the SVG or MathML around a tag that is not theirs, up to the nearest place for HTML.
    fn leave_foreign(&mut self, code: &'static str) {
        self.error(code);
        while self.stack.len() > 1 {
            let node = self.current();
            let html = self.el(node).is_some_and(|e| e.space == HTML);
            if html || self.bits(node) & (is::HTML_POINT | is::TEXT_POINT) != 0 {
                break;
            }
            self.pop();
        }
    }
}

/// The encoding a `<meta>` says the page is in.
fn declared_encoding(s: &Start) -> Option<Encoding> {
    if let Some(label) = s.attr("charset") {
        if let Some(encoding) = Encoding::from_label(label) {
            return Some(encoding);
        }
    }
    let content = s.attr("http-equiv").filter(|v| v.eq_ignore_ascii_case("content-type")).and(s.attr("content"))?;
    from_content(content.as_bytes())
}
