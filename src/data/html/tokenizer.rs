//! The HTML Standard's tokenizer (its section 13.2.5), state by state, on text that arrives in pieces.
//!
//! A state looks at the next character with [`Tokenizer::peek`] and takes it with [`Tokenizer::bump`]; the standard's
//! "reconsume" is then only not taking it. Plain runs (text, comments, values) are taken whole. States the standard writes
//! out once for each kind of text or quote are one here, with the kind in it.

use super::super::error::{DataError, Pos};
use super::super::json::Step;
use super::entities::{NAMES, REFERENCES};
use super::{HtmlAttr, HtmlError, HtmlEvent};
use std::collections::HashSet;

/// Attributes per tag beyond which repeated names are found through a set.
const ATTR_SET_FROM: usize = 16;

/// How the text of an element is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Data,
    /// With character references, up to the end tag (`title`, `textarea`).
    Rcdata,
    /// As written, up to the end tag (`style`, `iframe`...).
    Rawtext,
    Script,
    /// As written, to the end of the input.
    Plaintext,
}

/// The kinds of text that only their element's end tag ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Raw {
    Rcdata,
    Rawtext,
    Script,
    /// A script's text after `<!--`.
    Escaped,
}

impl Raw {
    fn state(self) -> State {
        match self {
            Raw::Rcdata => State::Text(Mode::Rcdata),
            Raw::Rawtext => State::Text(Mode::Rawtext),
            Raw::Script => State::Text(Mode::Script),
            Raw::Escaped => State::Escaped(0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Id {
    Public,
    System,
}

/// The standard's states. A number is how many hyphens came just before (2: two or more), a byte the quote to find (0: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Text(Mode),
    TagOpen,
    EndTagOpen,
    TagName,
    RawLessThan(Raw),
    RawEndOpen(Raw),
    RawEndName(Raw),
    EscapeStart(u8),
    Escaped(u8),
    DoubleEscapeStart,
    DoubleEscaped(u8),
    DoubleEscapedLessThan,
    DoubleEscapeEnd,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    AttrValue(u8),
    AfterAttrValue,
    SelfClosing,
    BogusComment,
    MarkupDeclaration,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThan,
    CommentLessThanBang,
    CommentLessThanBangDash,
    CommentLessThanBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypeKeyword(Id),
    BeforeDoctypeId(Id),
    DoctypeId(Id, u8),
    AfterDoctypePublic,
    BetweenDoctypeIds,
    AfterDoctypeSystem,
    BogusDoctype,
    Cdata,
    CdataBracket,
    CdataEnd,
    InstructionOpen,
    InstructionTarget,
    AfterInstructionTarget,
    InstructionData,
    InstructionQuestion,
    Reference,
    NamedReference,
    AmbiguousAmpersand,
    NumericReference,
    HexStart,
    /// The digits of a number in this base.
    Digits(u32),
    NumericEnd,
}

/// What a state found next in the input.
enum Next {
    Char(char),
    Eof,
    /// Nothing yet: more input may come.
    More,
}

/// What a state did.
enum Flow {
    Go,
    More,
    /// Give the text so far, and go on where it is.
    Text,
    Emit(HtmlEvent),
    /// The input's end.
    End,
    /// A last token at the input's end.
    EmitEnd(HtmlEvent),
}

/// The tag being read.
#[derive(Debug, Default)]
struct Tag {
    end: bool,
    name: String,
    attrs: Vec<HtmlAttr>,
    /// The attributes' names, once there are many.
    names: HashSet<String>,
}

/// The attribute being read. One whose name the tag has already is read to its end, then dropped.
#[derive(Debug, Default)]
struct Attr {
    open: bool,
    repeated: bool,
    name: String,
    value: String,
    pos: Pos,
}

#[derive(Debug, Default)]
struct DoctypeToken {
    name: Option<String>,
    public: Option<String>,
    system: Option<String>,
    quirks: bool,
}

#[derive(Debug)]
pub(super) struct Tokenizer {
    buf: String,
    at: usize,
    finished: bool,
    here: Pos,
    /// The last character taken was a carriage return: a line feed now is part of the same line end.
    after_cr: bool,
    state: State,
    /// Where a character reference goes back to.
    back: State,
    /// Text not reported yet, and where it starts.
    text: String,
    text_pos: Pos,
    /// Where the markup or the reference being read starts.
    mark: Pos,
    reference: Pos,
    tag: Tag,
    attr: Attr,
    /// A comment's or an instruction's text, and the instruction's target.
    data: String,
    target: String,
    doctype: DoctypeToken,
    /// The standard's temporary buffer.
    temp: String,
    code: u32,
    last_start: String,
    queued: Option<(HtmlEvent, Pos)>,
    done: bool,
    /// Whether `<![CDATA[` starts a section here: only in SVG and MathML.
    pub(super) cdata: bool,
    /// Give the text before a `<![CDATA[` on its own: what takes it may change [`cdata`](Self::cdata).
    pub(super) split_at_cdata: bool,
    max_string: usize,
    max_errors: usize,
    pub(super) errors: Vec<HtmlError>,
}

fn space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | ' ')
}

fn noncharacter(c: u32) -> bool {
    matches!(c, 0xFDD0..=0xFDEF) || c & 0xFFFE == 0xFFFE
}

fn control(c: u32) -> bool {
    matches!(c, 0..=0x1F | 0x7F..=0x9F) && !matches!(c, 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

/// What the numbers 0x80 to 0x9F stand for in a reference: windows-1252's characters, where it has any (0: none).
const WINDOWS: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0,
    0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// The name of reference `i`, its `;` included where it has one.
fn reference_name(i: usize) -> &'static [u8] {
    let (at, len, ..) = REFERENCES[i];
    &NAMES.as_bytes()[usize::from(at)..usize::from(at) + usize::from(len)]
}

/// The longest name `text` starts with. `None`: it depends on what comes after `text`.
fn find_reference(text: &[u8], finished: bool) -> Option<Option<usize>> {
    // The names that start with what was read so far are neighbours, the shortest first.
    let (mut low, mut high, mut found) = (0, REFERENCES.len(), None);
    for n in 0.. {
        if low < high && reference_name(low).len() == n {
            found = Some(low);
            low += 1;
        }
        if low == high {
            break;
        }
        let Some(&b) = text.get(n) else {
            return if finished { Some(found) } else { None };
        };
        let part = |high_too: bool| {
            let (mut a, mut z) = (low, high);
            while a < z {
                let mid = a + (z - a) / 2;
                let c = reference_name(mid)[n];
                if c < b || (high_too && c == b) {
                    a = mid + 1;
                } else {
                    z = mid;
                }
            }
            a
        };
        (low, high) = (part(false), part(true));
    }
    Some(found)
}

/// What `name` stands for, such as `amp;`: only whole names, with their `;`.
pub(crate) fn named_reference(name: &str) -> Option<(char, Option<char>)> {
    let i = find_reference(name.as_bytes(), true)??;
    if reference_name(i) != name.as_bytes() || !name.ends_with(';') {
        return None;
    }
    let (.., first, second) = REFERENCES[i];
    Some((char::from_u32(first)?, Some(second).filter(|s| *s != 0).and_then(|s| char::from_u32(u32::from(s)))))
}

impl Tokenizer {
    pub(super) fn new(max_string: usize, max_errors: usize) -> Tokenizer {
        Tokenizer {
            buf: String::new(),
            at: 0,
            finished: false,
            here: Pos::start(),
            after_cr: false,
            state: State::Text(Mode::Data),
            back: State::Text(Mode::Data),
            text: String::new(),
            text_pos: Pos::start(),
            mark: Pos::start(),
            reference: Pos::start(),
            tag: Tag::default(),
            attr: Attr::default(),
            data: String::new(),
            target: String::new(),
            doctype: DoctypeToken::default(),
            temp: String::new(),
            code: 0,
            last_start: String::new(),
            queued: None,
            done: false,
            cdata: false,
            split_at_cdata: false,
            max_string,
            max_errors,
            errors: Vec::new(),
        }
    }

    /// Where more input is to be added.
    pub(super) fn input(&mut self) -> &mut String {
        if self.at > 0 && self.at >= self.buf.len() / 2 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        &mut self.buf
    }

    pub(super) fn finish(&mut self) {
        self.finished = true;
    }

    /// Leaves out `bytes` before the text (a byte order mark), for the offsets.
    pub(super) fn skip(&mut self, bytes: usize) {
        self.here.offset += bytes as u64;
    }

    pub(super) fn position(&self) -> Pos {
        self.here
    }

    /// Reads what follows as `mode` says: to be called between a start tag and the next token.
    pub(super) fn set_mode(&mut self, mode: Mode) {
        self.state = State::Text(mode);
    }

    #[cfg(test)]
    pub(super) fn start_in(&mut self, mode: Option<Mode>, last_start: &str) {
        self.state = mode.map_or(State::Cdata, State::Text);
        self.last_start = last_start.to_string();
    }

    /// The next token, or [`Step::NeedMore`] when it takes more input to tell.
    pub(super) fn next(&mut self) -> Result<Step<HtmlEvent>, DataError> {
        if let Some((event, pos)) = self.queued.take() {
            return Ok(Step::Event(event, pos));
        }
        loop {
            if self.done {
                return Ok(if self.text.is_empty() { Step::End } else { self.take_text() });
            }
            let flow = self.step();
            if self.text.len() > self.max_string {
                return Err(self.too_long("text", self.text_pos));
            }
            if self.in_markup() && self.here.offset - self.mark.offset > self.max_string as u64 {
                return Err(self.too_long("a tag or comment", self.mark));
            }
            let event = match flow {
                Flow::Go => continue,
                Flow::More => return Ok(Step::NeedMore),
                Flow::End => {
                    self.done = true;
                    continue;
                }
                Flow::Text => return Ok(self.take_text()),
                Flow::Emit(event) => event,
                Flow::EmitEnd(event) => {
                    self.done = true;
                    event
                }
            };
            if self.text.is_empty() {
                return Ok(Step::Event(event, self.mark));
            }
            self.queued = Some((event, self.mark));
            return Ok(self.take_text());
        }
    }

    fn take_text(&mut self) -> Step<HtmlEvent> {
        Step::Event(HtmlEvent::Text(std::mem::take(&mut self.text)), self.text_pos)
    }

    fn too_long(&self, what: &str, pos: Pos) -> DataError {
        DataError::at(pos, format!("{what} is longer than the limit of {} bytes", self.max_string))
    }

    fn in_markup(&self) -> bool {
        let state = if self.in_reference() { self.back } else { self.state };
        !matches!(
            state,
            State::Text(_)
                | State::EscapeStart(_)
                | State::Escaped(_)
                | State::DoubleEscapeStart
                | State::DoubleEscaped(_)
                | State::DoubleEscapedLessThan
                | State::DoubleEscapeEnd
                | State::Cdata
                | State::CdataBracket
                | State::CdataEnd
        )
    }

    fn in_reference(&self) -> bool {
        matches!(
            self.state,
            State::Reference
                | State::NamedReference
                | State::AmbiguousAmpersand
                | State::NumericReference
                | State::HexStart
                | State::Digits(_)
                | State::NumericEnd
        )
    }

    // The input

    fn peek(&mut self) -> Next {
        let mut rest = &self.buf.as_bytes()[self.at..];
        if self.after_cr && !rest.is_empty() {
            self.after_cr = false;
            if rest[0] == b'\n' {
                self.at += 1;
                self.here.offset += 1;
                rest = &rest[1..];
            }
        }
        match rest.first() {
            None if self.finished => Next::Eof,
            None => Next::More,
            Some(b'\r') => Next::Char('\n'),
            Some(&b) if b.is_ascii() => Next::Char(char::from(b)),
            Some(_) => self.buf[self.at..].chars().next().map_or(Next::Eof, Next::Char),
        }
    }

    /// Takes the character that `peek` gave.
    fn bump(&mut self) {
        let Some(c) = self.buf[self.at..].chars().next() else { return };
        self.after_cr = c == '\r';
        self.advance(c.len_utf8());
    }

    /// Takes `n` bytes that start and end at characters.
    fn advance(&mut self, n: usize) {
        let taken = &self.buf[self.at..self.at + n];
        if self.errors.len() < self.max_errors {
            let mut pos = self.here;
            for c in taken.chars() {
                let code = match u32::from(c) {
                    n if noncharacter(n) => "noncharacter-in-input-stream",
                    n if n != 0 && control(n) => "control-character-in-input-stream",
                    _ => "",
                };
                if !code.is_empty() && self.errors.len() < self.max_errors {
                    self.errors.push(HtmlError { code, pos });
                }
                step_over(&mut pos, c);
            }
        }
        let bytes = taken.as_bytes();
        self.here.offset += n as u64;
        match bytes.iter().rposition(|b| matches!(b, b'\n' | b'\r')) {
            None => self.here.column = self.here.column.saturating_add(characters(bytes)),
            Some(last) => {
                let lines = bytes.iter().filter(|b| matches!(b, b'\n' | b'\r')).count();
                self.here.line = self.here.line.saturating_add(u32::try_from(lines).unwrap_or(u32::MAX));
                self.here.column = characters(&bytes[last + 1..]).saturating_add(1);
            }
        }
        self.at += n;
    }

    /// How many bytes from here on none of which is a NUL, a carriage return or one that `stop` names (ASCII only).
    fn run(&self, stop: impl Fn(u8) -> bool) -> usize {
        let rest = &self.buf.as_bytes()[self.at..];
        rest.iter().position(|&b| b == 0 || b == b'\r' || stop(b)).unwrap_or(rest.len())
    }

    fn error(&mut self, code: &'static str) {
        self.error_at(code, self.here);
    }

    fn error_at(&mut self, code: &'static str, pos: Pos) {
        if self.errors.len() < self.max_errors {
            self.errors.push(HtmlError { code, pos });
        }
    }

    // What states write to

    /// Adds to the text, which starts at `pos` if there is none yet.
    fn write(&mut self, text: &str, pos: Pos) {
        if self.text.is_empty() {
            self.text_pos = pos;
        }
        self.text.push_str(text);
    }

    fn write_char(&mut self, c: char, pos: Pos) {
        self.write(c.encode_utf8(&mut [0; 4]), pos);
    }

    /// Takes a run of text, or gives the character that ends it, taken too, and where it was.
    fn text_run(&mut self, stop: impl Fn(u8) -> bool) -> Result<(char, Pos), Flow> {
        if !matches!(self.peek(), Next::Char(_)) {
            return Err(if self.finished { Flow::End } else { Flow::More });
        }
        let n = self.run(stop);
        if n > 0 {
            if self.text.is_empty() {
                self.text_pos = self.here;
            }
            self.text.push_str(&self.buf[self.at..self.at + n]);
            self.advance(n);
            return Err(Flow::Go);
        }
        let Next::Char(c) = self.peek() else { return Err(Flow::More) };
        let pos = self.here;
        self.bump();
        Ok((c, pos))
    }

    /// Adds the run up to `stop` to a field, or the NUL or line end that is next. False: neither, look at what is next.
    fn field_run(&mut self, field: Field, stop: impl Fn(u8) -> bool) -> bool {
        let Next::Char(c) = self.peek() else { return false };
        let n = self.run(stop);
        if n > 0 {
            let Tokenizer { buf, at, data, attr, doctype, .. } = self;
            field.of(data, &mut attr.value, doctype).push_str(&buf[*at..*at + n]);
            self.advance(n);
            return true;
        }
        if !matches!(c, '\0' | '\n') {
            return false;
        }
        if c == '\0' {
            self.error("unexpected-null-character");
        }
        self.bump();
        field.of(&mut self.data, &mut self.attr.value, &mut self.doctype).push(if c == '\0' {
            char::REPLACEMENT_CHARACTER
        } else {
            c
        });
        true
    }

    fn go(&mut self, state: State) -> Flow {
        self.state = state;
        Flow::Go
    }

    /// Takes the next character and goes on in `state`.
    fn take(&mut self, state: State) -> Flow {
        self.bump();
        self.go(state)
    }

    fn new_tag(&mut self, end: bool) {
        self.tag = Tag { end, ..Tag::default() };
        self.attr = Attr::default();
    }

    fn new_attr(&mut self) {
        self.end_attr();
        self.attr = Attr { open: true, pos: self.here, ..Attr::default() };
    }

    /// Checks a whole attribute name against the tag's others.
    fn end_attr_name(&mut self) {
        let (attrs, names) = (&self.tag.attrs, &mut self.tag.names);
        self.attr.repeated = if attrs.len() < ATTR_SET_FROM {
            attrs.iter().any(|a| a.name == self.attr.name)
        } else {
            if names.is_empty() {
                names.extend(attrs.iter().map(|a| a.name.clone()));
            }
            !names.insert(self.attr.name.clone())
        };
        if self.attr.repeated {
            self.error("duplicate-attribute");
        }
    }

    /// Gives the tag the attribute read last.
    fn end_attr(&mut self) {
        let attr = std::mem::take(&mut self.attr);
        if attr.open && !attr.repeated {
            self.tag.attrs.push(HtmlAttr { name: attr.name, value: attr.value, pos: attr.pos });
        }
    }

    /// Takes the `>` that ends a tag and gives its token.
    fn emit_tag(&mut self, self_closing: bool) -> Flow {
        self.state = State::Text(Mode::Data);
        self.end_attr();
        let tag = std::mem::take(&mut self.tag);
        let event = if tag.end {
            if !tag.attrs.is_empty() {
                self.error("end-tag-with-attributes");
            }
            if self_closing {
                self.error("end-tag-with-trailing-solidus");
            }
            HtmlEvent::End { name: tag.name }
        } else {
            self.last_start.clone_from(&tag.name);
            HtmlEvent::Start { name: tag.name, attrs: tag.attrs, self_closing }
        };
        self.bump();
        Flow::Emit(event)
    }

    fn emit_comment(&mut self) -> Flow {
        self.bump();
        self.state = State::Text(Mode::Data);
        Flow::Emit(HtmlEvent::Comment(std::mem::take(&mut self.data)))
    }

    fn doctype_event(&mut self) -> HtmlEvent {
        let DoctypeToken { name, public, system, quirks } = std::mem::take(&mut self.doctype);
        HtmlEvent::Doctype { name, public, system, force_quirks: quirks }
    }

    fn emit_doctype(&mut self) -> Flow {
        self.bump();
        self.state = State::Text(Mode::Data);
        Flow::Emit(self.doctype_event())
    }

    /// Whether a character reference is in an attribute's value.
    fn in_attr(&self) -> bool {
        matches!(self.back, State::AttrValue(_))
    }

    /// Adds what a character reference stands for, or its own characters, where it was.
    fn flush(&mut self, text: &str) {
        if self.in_attr() {
            self.attr.value.push_str(text);
        } else {
            self.write(text, self.reference);
        }
    }

    // The states

    fn step(&mut self) -> Flow {
        match self.state {
            State::Text(mode) => return self.text_state(mode),
            State::Escaped(_) | State::DoubleEscaped(_) => return self.escaped_state(),
            State::Cdata => return self.cdata_state(),
            State::Comment => {
                if self.field_run(Field::Data, |b| matches!(b, b'<' | b'-')) {
                    return Flow::Go;
                }
            }
            State::BogusComment => {
                if self.field_run(Field::Data, |b| b == b'>') {
                    return Flow::Go;
                }
            }
            State::InstructionData => {
                if self.field_run(Field::Data, |b| matches!(b, b'?' | b'>')) {
                    return Flow::Go;
                }
            }
            State::AttrValue(quote) if quote != 0 => {
                if self.field_run(Field::Value, |b| b == quote || b == b'&') {
                    return Flow::Go;
                }
            }
            State::DoctypeId(id, quote) => {
                if self.field_run(Field::Doctype(id), |b| b == quote || b == b'>') {
                    return Flow::Go;
                }
            }
            State::NumericEnd => return self.numeric_end(),
            _ => {}
        }
        let c = match self.peek() {
            Next::Char(c) => c,
            Next::More => return Flow::More,
            Next::Eof => match self.eof_state() {
                Some(flow) => return flow,
                // one that no state looks for
                None => char::MAX,
            },
        };
        match self.state {
            State::Text(_) | State::Escaped(_) | State::DoubleEscaped(_) | State::Cdata | State::NumericEnd => Flow::Go,
            State::TagOpen
            | State::EndTagOpen
            | State::TagName
            | State::BeforeAttrName
            | State::AttrName
            | State::AfterAttrName
            | State::BeforeAttrValue
            | State::AttrValue(_)
            | State::AfterAttrValue
            | State::SelfClosing => self.tag_state(c),
            State::RawLessThan(raw) => self.raw_less_than(raw, c),
            State::RawEndOpen(raw) => {
                if c.is_ascii_alphabetic() {
                    self.new_tag(true);
                    return self.go(State::RawEndName(raw));
                }
                self.write("</", self.mark);
                self.go(raw.state())
            }
            State::RawEndName(raw) => self.raw_end_name(raw, c),
            State::EscapeStart(dashes) => match c {
                '-' => {
                    self.write("-", self.here);
                    self.take(if dashes == 0 { State::EscapeStart(1) } else { State::Escaped(2) })
                }
                _ => self.go(State::Text(Mode::Script)),
            },
            State::DoubleEscapeStart => self.double_escape(c, State::DoubleEscaped(0), State::Escaped(0)),
            State::DoubleEscapeEnd => self.double_escape(c, State::Escaped(0), State::DoubleEscaped(0)),
            State::DoubleEscapedLessThan => match c {
                '/' => {
                    self.temp.clear();
                    self.write("/", self.here);
                    self.take(State::DoubleEscapeEnd)
                }
                _ => self.go(State::DoubleEscaped(0)),
            },
            State::CdataBracket => match c {
                ']' => self.take(State::CdataEnd),
                _ => {
                    self.write("]", self.mark);
                    self.go(State::Cdata)
                }
            },
            State::CdataEnd => match c {
                ']' => {
                    self.write("]", self.mark);
                    self.take(State::CdataEnd)
                }
                '>' => self.take(State::Text(Mode::Data)),
                _ => {
                    self.write("]]", self.mark);
                    self.go(State::Cdata)
                }
            },
            State::BogusComment
            | State::MarkupDeclaration
            | State::CommentStart
            | State::CommentStartDash
            | State::Comment
            | State::CommentLessThan
            | State::CommentLessThanBang
            | State::CommentLessThanBangDash
            | State::CommentLessThanBangDashDash
            | State::CommentEndDash
            | State::CommentEnd
            | State::CommentEndBang => self.comment_state(c),
            State::Doctype
            | State::BeforeDoctypeName
            | State::DoctypeName
            | State::AfterDoctypeName
            | State::AfterDoctypeKeyword(_)
            | State::BeforeDoctypeId(_)
            | State::DoctypeId(..)
            | State::AfterDoctypePublic
            | State::BetweenDoctypeIds
            | State::AfterDoctypeSystem
            | State::BogusDoctype => self.doctype_state(c),
            State::InstructionOpen
            | State::InstructionTarget
            | State::AfterInstructionTarget
            | State::InstructionData
            | State::InstructionQuestion => self.instruction_state(c),
            State::Reference
            | State::NamedReference
            | State::AmbiguousAmpersand
            | State::NumericReference
            | State::HexStart
            | State::Digits(_) => self.reference_state(c),
        }
    }

    /// What a state does at the input's end, or `None` if that is what it does at any other character.
    fn eof_state(&mut self) -> Option<Flow> {
        Some(match self.state {
            State::TagOpen | State::EndTagOpen => {
                self.error("eof-before-tag-name");
                self.write(if self.state == State::TagOpen { "<" } else { "</" }, self.mark);
                Flow::End
            }
            State::TagName
            | State::BeforeAttrName
            | State::AttrName
            | State::AfterAttrName
            | State::BeforeAttrValue
            | State::AttrValue(_)
            | State::AfterAttrValue
            | State::SelfClosing => {
                if self.state == State::AttrName {
                    self.end_attr_name();
                }
                self.error("eof-in-tag");
                Flow::End
            }
            State::BogusComment => Flow::EmitEnd(HtmlEvent::Comment(std::mem::take(&mut self.data))),
            State::CommentLessThanBangDashDash => self.go(State::CommentEnd),
            State::CommentStartDash
            | State::Comment
            | State::CommentEndDash
            | State::CommentEnd
            | State::CommentEndBang => {
                self.error("eof-in-comment");
                Flow::EmitEnd(HtmlEvent::Comment(std::mem::take(&mut self.data)))
            }
            State::BogusDoctype => Flow::EmitEnd(self.doctype_event()),
            State::Doctype
            | State::BeforeDoctypeName
            | State::DoctypeName
            | State::AfterDoctypeName
            | State::AfterDoctypeKeyword(_)
            | State::BeforeDoctypeId(_)
            | State::DoctypeId(..)
            | State::AfterDoctypePublic
            | State::BetweenDoctypeIds
            | State::AfterDoctypeSystem => {
                self.error("eof-in-doctype");
                self.doctype.quirks = true;
                Flow::EmitEnd(self.doctype_event())
            }
            State::InstructionOpen
            | State::InstructionTarget
            | State::AfterInstructionTarget
            | State::InstructionData
            | State::InstructionQuestion => {
                self.error("eof-in-processing-instruction");
                Flow::End
            }
            _ => return None,
        })
    }

    fn text_state(&mut self, mode: Mode) -> Flow {
        let found = match mode {
            Mode::Data | Mode::Rcdata => self.text_run(|b| matches!(b, b'&' | b'<')),
            Mode::Rawtext | Mode::Script => self.text_run(|b| b == b'<'),
            Mode::Plaintext => self.text_run(|_| false),
        };
        let (c, pos) = match found {
            Ok(found) => found,
            Err(flow) => return flow,
        };
        match c {
            '&' => return self.start_reference(pos),
            '<' => {
                self.mark = pos;
                return self.go(match mode {
                    Mode::Rcdata => State::RawLessThan(Raw::Rcdata),
                    Mode::Rawtext => State::RawLessThan(Raw::Rawtext),
                    Mode::Script => State::RawLessThan(Raw::Script),
                    Mode::Data | Mode::Plaintext => State::TagOpen,
                });
            }
            '\0' => {
                self.error_at("unexpected-null-character", pos);
                self.write(if mode == Mode::Data { "\0" } else { "\u{FFFD}" }, pos);
            }
            c => self.write_char(c, pos),
        }
        Flow::Go
    }

    /// The text of a script after `<!--`, and after a `<script` inside that.
    fn escaped_state(&mut self) -> Flow {
        let (dashes, double) = match self.state {
            State::Escaped(n) => (n, false),
            State::DoubleEscaped(n) => (n, true),
            _ => return Flow::Go,
        };
        let with = |dashes| if double { State::DoubleEscaped(dashes) } else { State::Escaped(dashes) };
        if dashes == 2 && matches!(self.peek(), Next::Char('>')) {
            self.write(">", self.here);
            return self.take(State::Text(Mode::Script));
        }
        let (c, pos) = match self.text_run(|b| matches!(b, b'-' | b'<')) {
            Ok(found) => found,
            Err(flow) => {
                match flow {
                    Flow::Go => self.state = with(0),
                    Flow::End => self.error("eof-in-script-html-comment-like-text"),
                    _ => {}
                }
                return flow;
            }
        };
        if c == '<' && !double {
            self.mark = pos;
            return self.go(State::RawLessThan(Raw::Escaped));
        }
        if c == '\0' {
            self.error_at("unexpected-null-character", pos);
        }
        self.write_char(if c == '\0' { char::REPLACEMENT_CHARACTER } else { c }, pos);
        self.go(match c {
            '<' => State::DoubleEscapedLessThan,
            '-' => with((dashes + 1).min(2)),
            _ => with(0),
        })
    }

    fn cdata_state(&mut self) -> Flow {
        match self.text_run(|b| b == b']') {
            Ok((']', pos)) => {
                self.mark = pos;
                self.go(State::CdataBracket)
            }
            // a NUL too: tree building sees to it
            Ok((c, pos)) => {
                self.write_char(c, pos);
                Flow::Go
            }
            Err(Flow::End) => {
                self.error("eof-in-cdata");
                Flow::End
            }
            Err(flow) => flow,
        }
    }

    fn raw_less_than(&mut self, raw: Raw, c: char) -> Flow {
        match c {
            '/' => {
                self.temp.clear();
                self.take(State::RawEndOpen(raw))
            }
            '!' if raw == Raw::Script => {
                self.write("<!", self.mark);
                self.take(State::EscapeStart(0))
            }
            c => {
                self.write("<", self.mark);
                if raw == Raw::Escaped && c.is_ascii_alphabetic() {
                    self.temp.clear();
                    return self.go(State::DoubleEscapeStart);
                }
                self.go(raw.state())
            }
        }
    }

    fn raw_end_name(&mut self, raw: Raw, c: char) -> Flow {
        if c.is_ascii_alphabetic() {
            self.tag.name.push(c.to_ascii_lowercase());
            self.temp.push(c);
            self.bump();
            return Flow::Go;
        }
        if self.tag.name == self.last_start {
            match c {
                '/' => return self.take(State::SelfClosing),
                '>' => return self.emit_tag(false),
                c if space(c) => return self.take(State::BeforeAttrName),
                _ => {}
            }
        }
        self.write("</", self.mark);
        let name = std::mem::take(&mut self.temp);
        self.write(&name, self.mark);
        self.go(raw.state())
    }

    /// The name after a `<` or `</` in a script's escaped text: at its end, `script` leads to one state and others to the
    /// other.
    fn double_escape(&mut self, c: char, script: State, other: State) -> Flow {
        if c.is_ascii_alphabetic() {
            self.temp.push(c.to_ascii_lowercase());
        } else if space(c) || matches!(c, '/' | '>') {
            self.state = if self.temp == "script" { script } else { other };
        } else {
            return self.go(other);
        }
        self.write_char(c, self.here);
        self.bump();
        Flow::Go
    }

    fn tag_state(&mut self, c: char) -> Flow {
        // what a character adds to a name or an unquoted value
        let or_replacement = if c == '\0' { char::REPLACEMENT_CHARACTER } else { c };
        match (self.state, c) {
            (State::TagOpen, '!') => self.take(State::MarkupDeclaration),
            (State::TagOpen, '/') => self.take(State::EndTagOpen),
            (State::TagOpen, '?') => {
                self.temp.clear();
                self.take(State::InstructionOpen)
            }
            (State::TagOpen | State::EndTagOpen, 'a'..='z' | 'A'..='Z') => {
                self.new_tag(self.state == State::EndTagOpen);
                self.go(State::TagName)
            }
            (State::TagOpen, _) => {
                self.error("invalid-first-character-of-tag-name");
                self.write("<", self.mark);
                self.go(State::Text(Mode::Data))
            }
            (State::EndTagOpen, '>') => {
                self.error("missing-end-tag-name");
                self.take(State::Text(Mode::Data))
            }
            (State::EndTagOpen, _) => {
                self.error("invalid-first-character-of-tag-name");
                self.data.clear();
                self.go(State::BogusComment)
            }

            (State::TagName | State::AfterAttrName | State::AfterAttrValue, '/') => self.take(State::SelfClosing),
            (State::TagName | State::AfterAttrName | State::AfterAttrValue | State::AttrValue(0), '>') => {
                self.emit_tag(false)
            }
            (State::TagName | State::AfterAttrValue | State::AttrValue(0), c) if space(c) => {
                self.take(State::BeforeAttrName)
            }
            (State::TagName, _) => {
                if c == '\0' {
                    self.error("unexpected-null-character");
                }
                self.tag.name.push(or_replacement.to_ascii_lowercase());
                self.bump();
                Flow::Go
            }

            (State::BeforeAttrName | State::AfterAttrName | State::BeforeAttrValue, c) if space(c) => {
                self.bump();
                Flow::Go
            }
            (State::BeforeAttrName, '/' | '>') => self.go(State::AfterAttrName),
            (State::BeforeAttrName, '=') => {
                self.error("unexpected-equals-sign-before-attribute-name");
                self.new_attr();
                self.attr.name.push('=');
                self.take(State::AttrName)
            }
            (State::AttrName | State::AfterAttrName, '=') => {
                if self.state == State::AttrName {
                    self.end_attr_name();
                }
                self.take(State::BeforeAttrValue)
            }
            (State::BeforeAttrName | State::AfterAttrName, _) => {
                self.new_attr();
                self.go(State::AttrName)
            }
            (State::AttrName, c) if space(c) || matches!(c, '/' | '>') => {
                self.end_attr_name();
                self.go(State::AfterAttrName)
            }
            (State::AttrName, _) => {
                match c {
                    '\0' => self.error("unexpected-null-character"),
                    '"' | '\'' | '<' => self.error("unexpected-character-in-attribute-name"),
                    _ => {}
                }
                self.attr.name.push(or_replacement.to_ascii_lowercase());
                self.bump();
                Flow::Go
            }

            (State::BeforeAttrValue, '"') => self.take(State::AttrValue(b'"')),
            (State::BeforeAttrValue, '\'') => self.take(State::AttrValue(b'\'')),
            (State::BeforeAttrValue, '>') => {
                self.error("missing-attribute-value");
                self.emit_tag(false)
            }
            (State::BeforeAttrValue, _) => self.go(State::AttrValue(0)),
            (State::AttrValue(_), '&') => {
                let pos = self.here;
                self.bump();
                self.start_reference(pos)
            }
            (State::AttrValue(0), _) => {
                match c {
                    '\0' => self.error("unexpected-null-character"),
                    '"' | '\'' | '<' | '=' | '`' => self.error("unexpected-character-in-unquoted-attribute-value"),
                    _ => {}
                }
                self.attr.value.push(or_replacement);
                self.bump();
                Flow::Go
            }
            // the quote: `field_run` took everything else
            (State::AttrValue(_), _) => self.take(State::AfterAttrValue),
            (State::AfterAttrValue, _) => {
                self.error("missing-whitespace-between-attributes");
                self.go(State::BeforeAttrName)
            }
            (State::SelfClosing, '>') => self.emit_tag(true),
            _ => {
                self.error("unexpected-solidus-in-tag");
                self.go(State::BeforeAttrName)
            }
        }
    }

    /// Whether `word` (in any case if `any_case`) is next. `None`: more input will tell.
    fn ahead(&self, word: &str, any_case: bool) -> Option<bool> {
        let rest = &self.buf.as_bytes()[self.at..];
        let n = rest.len().min(word.len());
        let same = if any_case {
            rest[..n].eq_ignore_ascii_case(&word.as_bytes()[..n])
        } else {
            rest[..n] == word.as_bytes()[..n]
        };
        if same && n < word.len() && !self.finished {
            return None;
        }
        Some(same && n == word.len())
    }

    fn markup_declaration(&mut self) -> Flow {
        let words = [("--", false), ("DOCTYPE", true), ("[CDATA[", false)];
        for (i, (word, any_case)) in words.into_iter().enumerate() {
            match self.ahead(word, any_case) {
                None => return Flow::More,
                Some(false) => continue,
                Some(true) if i == 2 && self.split_at_cdata && !self.text.is_empty() => return Flow::Text,
                Some(true) if i == 2 && !self.cdata => {
                    self.advance(word.len() - 1);
                    self.error("cdata-in-html-content");
                    self.advance(1);
                }
                Some(true) => self.advance(word.len()),
            }
            self.data.clear();
            self.doctype = DoctypeToken::default();
            return match i {
                0 => self.go(State::CommentStart),
                1 => self.go(State::Doctype),
                _ if self.cdata => self.go(State::Cdata),
                _ => {
                    self.data.push_str(word);
                    self.go(State::BogusComment)
                }
            };
        }
        self.error("incorrectly-opened-comment");
        self.data.clear();
        self.go(State::BogusComment)
    }

    fn comment_state(&mut self, c: char) -> Flow {
        match (self.state, c) {
            (State::MarkupDeclaration, _) => self.markup_declaration(),
            (State::BogusComment | State::CommentEnd, '>') => self.emit_comment(),
            (State::CommentStart, '-') => self.take(State::CommentStartDash),
            (State::CommentStart | State::CommentStartDash, '>') => {
                self.error("abrupt-closing-of-empty-comment");
                self.emit_comment()
            }
            (State::CommentStartDash | State::CommentEndDash, '-') => self.take(State::CommentEnd),
            (State::Comment, '-') => self.take(State::CommentEndDash),
            (State::Comment | State::CommentLessThan, '<') => {
                self.data.push('<');
                self.take(State::CommentLessThan)
            }
            (State::CommentLessThan, '!') => {
                self.data.push('!');
                self.take(State::CommentLessThanBang)
            }
            (State::CommentLessThanBang, '-') => self.take(State::CommentLessThanBangDash),
            (State::CommentLessThanBangDash, '-') => self.take(State::CommentLessThanBangDashDash),
            (State::CommentLessThanBangDash, _) => self.go(State::CommentEndDash),
            (State::CommentLessThanBangDashDash, _) => {
                if c != '>' {
                    self.error("nested-comment");
                }
                self.go(State::CommentEnd)
            }
            (State::CommentEnd, '!') => self.take(State::CommentEndBang),
            (State::CommentEnd, '-') => {
                self.data.push('-');
                self.bump();
                Flow::Go
            }
            (State::CommentEndBang, '-') => {
                self.data.push_str("--!");
                self.take(State::CommentEndDash)
            }
            (State::CommentEndBang, '>') => {
                self.error("incorrectly-closed-comment");
                self.emit_comment()
            }
            (state, _) => {
                self.data.push_str(match state {
                    State::CommentStartDash | State::CommentEndDash => "-",
                    State::CommentEnd => "--",
                    State::CommentEndBang => "--!",
                    _ => "",
                });
                self.go(State::Comment)
            }
        }
    }

    /// An error after which the DOCTYPE asks for quirks mode, whatever it says.
    fn doctype_error(&mut self, code: &'static str) {
        self.error(code);
        self.doctype.quirks = true;
    }

    /// Goes on to read an identifier in quotes, from the quote.
    fn doctype_id(&mut self, id: Id, quote: char) -> Flow {
        Field::Doctype(id).of(&mut self.data, &mut self.attr.value, &mut self.doctype);
        self.take(State::DoctypeId(id, if quote == '"' { b'"' } else { b'\'' }))
    }

    fn doctype_state(&mut self, c: char) -> Flow {
        let blank = space(c);
        match self.state {
            State::Doctype => {
                if blank {
                    self.bump();
                } else if c != '>' {
                    self.error("missing-whitespace-before-doctype-name");
                }
                self.go(State::BeforeDoctypeName)
            }
            State::BeforeDoctypeName
            | State::AfterDoctypeName
            | State::BeforeDoctypeId(_)
            | State::BetweenDoctypeIds
                if blank =>
            {
                self.bump();
                Flow::Go
            }
            State::BeforeDoctypeName if c == '>' => {
                self.doctype_error("missing-doctype-name");
                self.emit_doctype()
            }
            State::BeforeDoctypeName => {
                self.doctype.name = Some(String::new());
                self.go(State::DoctypeName)
            }
            State::DoctypeName if blank => self.take(State::AfterDoctypeName),
            State::DoctypeName | State::AfterDoctypeName | State::BogusDoctype if c == '>' => self.emit_doctype(),
            State::DoctypeName => {
                if c == '\0' {
                    self.error("unexpected-null-character");
                }
                let c = if c == '\0' { char::REPLACEMENT_CHARACTER } else { c.to_ascii_lowercase() };
                self.doctype.name.get_or_insert_default().push(c);
                self.bump();
                Flow::Go
            }
            State::AfterDoctypeName => {
                for (word, id) in [("PUBLIC", Id::Public), ("SYSTEM", Id::System)] {
                    match self.ahead(word, true) {
                        None => return Flow::More,
                        Some(false) => {}
                        Some(true) => {
                            self.advance(word.len());
                            return self.go(State::AfterDoctypeKeyword(id));
                        }
                    }
                }
                self.doctype_error("invalid-character-sequence-after-doctype-name");
                self.go(State::BogusDoctype)
            }
            State::AfterDoctypeKeyword(id) if blank => self.take(State::BeforeDoctypeId(id)),
            State::AfterDoctypeKeyword(id) | State::BeforeDoctypeId(id) => {
                let public = id == Id::Public;
                match c {
                    '"' | '\'' => {
                        if self.state == State::AfterDoctypeKeyword(id) {
                            self.error(if public {
                                "missing-whitespace-after-doctype-public-keyword"
                            } else {
                                "missing-whitespace-after-doctype-system-keyword"
                            });
                        }
                        self.doctype_id(id, c)
                    }
                    '>' => {
                        self.doctype_error(if public {
                            "missing-doctype-public-identifier"
                        } else {
                            "missing-doctype-system-identifier"
                        });
                        self.emit_doctype()
                    }
                    _ => {
                        self.doctype_error(if public {
                            "missing-quote-before-doctype-public-identifier"
                        } else {
                            "missing-quote-before-doctype-system-identifier"
                        });
                        self.go(State::BogusDoctype)
                    }
                }
            }
            State::DoctypeId(id, _) if c == '>' => {
                self.doctype_error(if id == Id::Public {
                    "abrupt-doctype-public-identifier"
                } else {
                    "abrupt-doctype-system-identifier"
                });
                self.emit_doctype()
            }
            State::DoctypeId(Id::Public, _) => self.take(State::AfterDoctypePublic),
            State::DoctypeId(Id::System, _) => self.take(State::AfterDoctypeSystem),
            State::AfterDoctypePublic if blank => self.take(State::BetweenDoctypeIds),
            State::AfterDoctypePublic | State::BetweenDoctypeIds => match c {
                '>' => self.emit_doctype(),
                '"' | '\'' => {
                    if self.state == State::AfterDoctypePublic {
                        self.error("missing-whitespace-between-doctype-public-and-system-identifiers");
                    }
                    self.doctype_id(Id::System, c)
                }
                _ => {
                    self.doctype_error("missing-quote-before-doctype-system-identifier");
                    self.go(State::BogusDoctype)
                }
            },
            State::AfterDoctypeSystem => match c {
                '>' => self.emit_doctype(),
                _ if blank => self.take(State::AfterDoctypeSystem),
                _ => {
                    self.error("unexpected-character-after-doctype-system-identifier");
                    self.go(State::BogusDoctype)
                }
            },
            _ => {
                if c == '\0' {
                    self.error("unexpected-null-character");
                }
                match self.run(|b| b == b'>') {
                    0 => self.bump(),
                    n => self.advance(n),
                }
                Flow::Go
            }
        }
    }

    /// Reads what began as an instruction as a comment, from the `?` on.
    fn instruction_to_comment(&mut self, code: &'static str) -> Flow {
        self.error(code);
        self.data.clear();
        self.data.push('?');
        self.data.push_str(&self.temp);
        self.go(State::BogusComment)
    }

    fn instruction_state(&mut self, c: char) -> Flow {
        match (self.state, c) {
            (State::InstructionOpen, 'a'..='z' | 'A'..='Z' | '_') => self.go(State::InstructionTarget),
            (State::InstructionOpen, _) => {
                self.instruction_to_comment("invalid-first-character-of-processing-instruction-target")
            }
            (State::InstructionTarget, 'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_') => {
                self.temp.push(c);
                self.bump();
                Flow::Go
            }
            (State::InstructionTarget, c) if space(c) || matches!(c, '?' | '>') => {
                if ["xml", "xml-stylesheet"].iter().any(|t| self.temp.eq_ignore_ascii_case(t)) {
                    return self.instruction_to_comment("disallowed-processing-instruction-target");
                }
                self.target = std::mem::take(&mut self.temp);
                self.data.clear();
                self.go(State::AfterInstructionTarget)
            }
            (State::InstructionTarget, _) => self.instruction_to_comment("invalid-processing-instruction-target"),
            (State::AfterInstructionTarget, c) if space(c) => {
                self.bump();
                Flow::Go
            }
            (State::AfterInstructionTarget, _) => self.go(State::InstructionData),
            (State::InstructionData, '?') => self.take(State::InstructionQuestion),
            (_, '>') => {
                self.bump();
                self.state = State::Text(Mode::Data);
                let (target, data) = (std::mem::take(&mut self.target), std::mem::take(&mut self.data));
                Flow::Emit(HtmlEvent::Instruction { target, data })
            }
            _ => {
                self.data.push('?');
                self.go(State::InstructionData)
            }
        }
    }

    /// Reads a character reference from after its `&`, which was at `pos`.
    fn start_reference(&mut self, pos: Pos) -> Flow {
        self.reference = pos;
        self.back = self.state;
        self.go(State::Reference)
    }

    fn reference_state(&mut self, c: char) -> Flow {
        match self.state {
            State::Reference if c.is_ascii_alphanumeric() => self.go(State::NamedReference),
            State::Reference if c == '#' => self.take(State::NumericReference),
            State::Reference => {
                self.flush("&");
                self.go(self.back)
            }
            State::NamedReference => self.named_reference(),
            State::AmbiguousAmpersand if c.is_ascii_alphanumeric() => {
                self.flush(c.encode_utf8(&mut [0; 4]));
                self.bump();
                Flow::Go
            }
            State::AmbiguousAmpersand => {
                if c == ';' {
                    self.error("unknown-named-character-reference");
                }
                self.go(self.back)
            }
            State::NumericReference => {
                self.code = 0;
                self.temp.clear();
                self.temp.push_str("&#");
                match c {
                    'x' | 'X' => {
                        self.temp.push(c);
                        self.take(State::HexStart)
                    }
                    '0'..='9' => self.go(State::Digits(10)),
                    _ => self.no_digits(),
                }
            }
            State::HexStart if c.is_ascii_hexdigit() => self.go(State::Digits(16)),
            State::HexStart => self.no_digits(),
            State::Digits(base) => {
                if let Some(digit) = c.to_digit(base) {
                    // anything past the last character is the same error
                    self.code = (self.code * base + digit).min(0x11_0000);
                    self.bump();
                    return Flow::Go;
                }
                if c == ';' {
                    return self.take(State::NumericEnd);
                }
                self.error("missing-semicolon-after-character-reference");
                self.go(State::NumericEnd)
            }
            _ => Flow::Go,
        }
    }

    fn no_digits(&mut self) -> Flow {
        self.error("absence-of-digits-in-numeric-character-reference");
        let text = std::mem::take(&mut self.temp);
        self.flush(&text);
        self.go(self.back)
    }

    fn named_reference(&mut self) -> Flow {
        let rest = &self.buf.as_bytes()[self.at..];
        let Some(found) = find_reference(rest, self.finished) else { return Flow::More };
        let Some(i) = found else {
            self.flush("&");
            return self.go(State::AmbiguousAmpersand);
        };
        let (at, len, first, second) = REFERENCES[i];
        let (at, len) = (usize::from(at), usize::from(len));
        let name = &NAMES[at..at + len];
        let ended = name.ends_with(';');
        let next = rest.get(len).copied().unwrap_or(0);
        self.advance(len);
        if self.in_attr() && !ended && (next == b'=' || next.is_ascii_alphanumeric()) {
            // `?a=1&copy=2` in a link is no copyright sign
            self.flush("&");
            self.flush(name);
            return self.go(self.back);
        }
        if !ended {
            self.error("missing-semicolon-after-character-reference");
        }
        for c in [first, second.into()] {
            if let Some(c) = char::from_u32(c).filter(|&c| c != '\0') {
                self.flush(c.encode_utf8(&mut [0; 4]));
            }
        }
        self.go(self.back)
    }

    fn numeric_end(&mut self) -> Flow {
        let mut code = self.code;
        match code {
            0 => self.error("null-character-reference"),
            0x11_0000.. => self.error("character-reference-outside-unicode-range"),
            0xD800..=0xDFFF => self.error("surrogate-character-reference"),
            _ if noncharacter(code) => self.error("noncharacter-character-reference"),
            _ if code == 0x0D || control(code) => {
                self.error("control-character-reference");
                if let 0x80..=0x9F = code {
                    let windows = WINDOWS[(code - 0x80) as usize];
                    code = if windows == 0 { code } else { windows.into() };
                }
            }
            _ => {}
        }
        let c = char::from_u32(code).filter(|&c| c != '\0').unwrap_or(char::REPLACEMENT_CHARACTER);
        self.flush(c.encode_utf8(&mut [0; 4]));
        self.go(self.back)
    }
}

fn step_over(pos: &mut Pos, c: char) {
    pos.offset += c.len_utf8() as u64;
    if matches!(c, '\n' | '\r') {
        pos.line = pos.line.saturating_add(1);
        pos.column = 1;
    } else {
        pos.column = pos.column.saturating_add(1);
    }
}

fn characters(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.iter().filter(|&&b| b & 0xC0 != 0x80).count()).unwrap_or(u32::MAX)
}

/// The texts a token is made of, for [`Tokenizer::field_run`].
#[derive(Clone, Copy)]
enum Field {
    Data,
    Value,
    Doctype(Id),
}

impl Field {
    /// The one of these texts that it names.
    fn of<'a>(self, data: &'a mut String, value: &'a mut String, doctype: &'a mut DoctypeToken) -> &'a mut String {
        match self {
            Field::Data => data,
            Field::Value => value,
            Field::Doctype(Id::Public) => doctype.public.get_or_insert_default(),
            Field::Doctype(Id::System) => doctype.system.get_or_insert_default(),
        }
    }
}
