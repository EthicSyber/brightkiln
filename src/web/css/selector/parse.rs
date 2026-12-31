//! Selectors read from components.
//!
//! Selectors nest, and this recurses for each level: the limit on nesting (100 at most) holds that.

use super::super::anb::Nth;
use super::super::parse::{Component, ComponentKind, CssOptions, StyleSheet};
use super::super::token::{Bracket, Token};
use super::super::write::{components_to_string, needs_line_end};
use super::*;
use crate::data::{Limits, Pos};

/// Pseudo-classes that only a page on a screen can answer.
const NEVER: &[&str] = &[
    "active",
    "active-view-transition",
    "autofill",
    "-webkit-autofill",
    "blank",
    "buffering",
    "current",
    "default",
    "focus",
    "focus-visible",
    "focus-within",
    "fullscreen",
    "-webkit-full-screen",
    "future",
    "has-slotted",
    "host",
    "hover",
    "in-range",
    "indeterminate",
    "interest-source",
    "interest-target",
    "invalid",
    "local-link",
    "modal",
    "muted",
    "out-of-range",
    "past",
    "paused",
    "picture-in-picture",
    "playing",
    "popover-open",
    "seeking",
    "stalled",
    "target",
    "target-after",
    "target-before",
    "target-current",
    "target-within",
    "user-invalid",
    "user-valid",
    "valid",
    "visited",
    "volume-locked",
    "xr-overlay",
];

/// The pseudo-elements that take no argument.
const ELEMENTS: &[&str] = &[
    "after",
    "backdrop",
    "before",
    "checkmark",
    "column",
    "cue",
    "cue-region",
    "details-content",
    "file-selector-button",
    "first-letter",
    "first-line",
    "grammar-error",
    "marker",
    "picker-icon",
    "placeholder",
    "scroll-marker",
    "scroll-marker-group",
    "search-text",
    "selection",
    "spelling-error",
    "target-text",
    "view-transition",
];

/// Those that may be after a pseudo-element: what a user does to it.
const ACTIONS: &[&str] = &["active", "focus", "focus-visible", "focus-within", "hover"];

/// What may be in a list of selectors, by where it is.
#[derive(Clone, Copy)]
struct Context {
    depth: usize,
    /// Pseudo-elements may be there.
    elements: bool,
    /// `:has()` may not be in `:has()`.
    has: bool,
    /// Only compounds: in `:host()` and `::slotted()`, and what is in them.
    compound: bool,
    /// After `::part()` or another pseudo-element, whose state is all that can be asked.
    after: Option<After>,
}

#[derive(Clone, Copy, PartialEq)]
enum After {
    /// `::part()` stands for an element, of which nothing is known but its state.
    Part,
    /// `::slotted()`: nothing but a pseudo-element can follow.
    Slotted,
    Other,
}

struct Reader<'a> {
    opts: &'a SelectorOptions<'a>,
    /// The text the places are in, if there is one.
    source: Option<&'a str>,
    sets: usize,
    scoped: bool,
}

type Read<T> = Result<T, DataError>;

pub(super) fn text(text: &str, opts: &SelectorOptions) -> Read<Selector> {
    if text.len() > opts.max_length {
        return Err(DataError::plain(format!("the selector is longer than the limit of {} bytes", opts.max_length)));
    }
    let list = StyleSheet::components(text, &CssOptions { limits: Limits::default(), ..CssOptions::default() })?;
    read(&list, Some(text), opts)
}

pub(super) fn components(list: &[Component], opts: &SelectorOptions) -> Read<Selector> {
    components_length(list, opts)?;
    read(list, None, opts)
}

fn components_length(list: &[Component], opts: &SelectorOptions) -> Read<()> {
    // (how long it is as text may not be known, but no component is shorter than a byte)
    let mut left = opts.max_length;
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        let Some(c) = rest.next() else {
            stack.pop();
            continue;
        };
        let size = match &c.kind {
            ComponentKind::Token(Token::Ident(t) | Token::String(t) | Token::Hash { name: t, .. }) => t.len().max(1),
            ComponentKind::Token(_) => 1,
            ComponentKind::Function { name, args } => {
                stack.push(args.iter());
                name.len() + 1
            }
            ComponentKind::Block { items, .. } => {
                stack.push(items.iter());
                2
            }
        };
        left = left.checked_sub(size).ok_or_else(|| {
            DataError::at(c.pos, format!("the selector is longer than the limit of {} bytes", opts.max_length))
        })?;
    }
    Ok(())
}

const TOP: Context = Context { depth: 0, elements: true, has: true, compound: false, after: None };

/// The selectors of a rule in a rule: one that starts with a combinator, or has no `&`, has one put before it.
pub(super) fn nested(list: &[Component], opts: &SelectorOptions) -> Read<Selector> {
    components_length(list, opts)?;
    let mut r = Reader { opts, source: None, sets: 0, scoped: true };
    let set = r.number();
    let mut args = Vec::new();
    for part in commas(list) {
        let pos = part.first().map_or(Pos::default(), |c| c.pos);
        let mut complex = r.complex(part, pos, TOP, true)?;
        if combinator(trim(part)).is_some() || !has_nesting(part) {
            let first = Compound { kind: None, simples: vec![Simple::Nesting] };
            complex.parts.insert(0, (Combinator::Descendant, first));
        }
        args.push(Ok(complex));
    }
    Ok(Selector { list: List { args, set }, sets: r.sets, scoped: true })
}

/// Whether there is an `&` anywhere in it.
fn has_nesting(list: &[Component]) -> bool {
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        match rest.next().map(|c| &c.kind) {
            Some(ComponentKind::Token(Token::Delim('&'))) => return true,
            Some(ComponentKind::Token(_)) => {}
            Some(ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. }) => {
                stack.push(items.iter())
            }
            None => _ = stack.pop(),
        }
    }
    false
}

fn read(list: &[Component], source: Option<&str>, opts: &SelectorOptions) -> Read<Selector> {
    let mut r = Reader { opts, source, sets: 0, scoped: false };
    let list = r.list(list, Pos::default(), TOP)?;
    Ok(Selector { list, sets: r.sets, scoped: r.scoped })
}

fn fail<T>(pos: Pos, message: impl Into<String>) -> Read<T> {
    Err(DataError::at(pos, message))
}

fn trim(mut list: &[Component]) -> &[Component] {
    while let [first, rest @ ..] = list {
        if !first.is_whitespace() {
            break;
        }
        list = rest;
    }
    while let [rest @ .., last] = list {
        if !last.is_whitespace() {
            break;
        }
        list = rest;
    }
    list
}

fn is_delim(c: Option<&Component>, d: char) -> bool {
    c.is_some_and(|c| c.is(&Token::Delim(d)))
}

/// The parts between commas.
fn commas(list: &[Component]) -> impl Iterator<Item = &[Component]> {
    list.split(|c| c.is(&Token::Comma))
}

/// Whether there is nothing in it that is an error wherever it is: a bad string or URL, or a bracket that closes nothing.
fn is_any_value(list: &[Component]) -> bool {
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        match rest.next().map(|c| &c.kind) {
            Some(ComponentKind::Token(Token::BadString | Token::BadUrl | Token::Close(_))) => return false,
            Some(ComponentKind::Token(_)) => {}
            Some(ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. }) => {
                stack.push(items.iter())
            }
            None => _ = stack.pop(),
        }
    }
    true
}

impl Reader<'_> {
    fn number(&mut self) -> usize {
        self.sets += 1;
        self.sets - 1
    }

    /// The context in parentheses, if that is not too deep.
    fn inside(&self, cx: Context, pos: Pos) -> Read<Context> {
        let max = self.opts.max_depth.min(DEEPEST);
        if cx.depth >= max {
            return fail(pos, format!("selectors nest deeper than the limit of {max}"));
        }
        Ok(Context { depth: cx.depth + 1, elements: false, ..cx })
    }

    fn list(&mut self, list: &[Component], pos: Pos, cx: Context) -> Read<List> {
        let set = self.number();
        let mut args = Vec::new();
        let mut last = pos;
        for part in commas(list) {
            last = part.first().map_or(last, |c| c.pos);
            args.push(Ok(self.complex(part, last, cx, false)?));
        }
        Ok(List { args, set })
    }

    /// A list that leaves out what is no selector.
    fn forgiving(&mut self, list: &[Component], pos: Pos, cx: Context) -> Read<List> {
        let set = self.number();
        if !is_any_value(list) {
            return fail(pos, "a bracket or a quote in it has no match");
        }
        if trim(list).is_empty() {
            return Ok(List { args: Vec::new(), set });
        }
        let args = commas(list).map(|part| {
            // Those numbers that it took are free again.
            let sets = self.sets;
            self.complex(part, pos, cx, false).map_err(|_| {
                self.sets = sets;
                self.written(trim(part))
            })
        });
        Ok(List { args: args.collect(), set })
    }

    /// Components as they were written.
    fn written(&self, list: &[Component]) -> String {
        if let (Some(source), [a, .., _] | [a], Some(b)) = (self.source, list, list.last()) {
            // (at the very end, something in it may not be closed)
            match source.get(a.pos.offset as usize..b.end as usize) {
                Some(t) if b.end < source.len() as u64 && !needs_line_end(list) => return t.to_string(),
                _ => {}
            }
        }
        components_to_string(list)
    }

    /// Compounds with combinators between; `relative` ones may start with a combinator.
    fn complex(&mut self, list: &[Component], pos: Pos, cx: Context, relative: bool) -> Read<Complex> {
        let mut rest = trim(list);
        let Some(first) = rest.first() else { return fail(pos, "expected a selector") };
        let mut parts = Vec::new();
        let mut how = Combinator::Descendant;
        if relative {
            if let Some((c, after)) = combinator(rest) {
                (how, rest) = (c, after);
            }
        }
        let mut place = first.pos;
        loop {
            let (compound, after) = self.compound(rest, place, cx)?;
            let hidden = compound.simples.iter().any(|s| matches!(s, Simple::Never { element: true, .. }));
            parts.push((how, compound));
            rest = after;
            let Some(next) = rest.first() else { return Ok(Complex { parts }) };
            place = trim(rest).first().map_or(next.pos, |c| c.pos);
            let Some((c, after)) = combinator(rest) else {
                return fail(place, format!("unexpected {}", quoted(next)));
            };
            if hidden {
                return fail(place, "nothing can follow a pseudo-element");
            }
            if cx.compound {
                return fail(place, "there can be no combinator here");
            }
            (how, rest) = (c, after);
        }
    }

    /// One compound, and what follows it.
    fn compound<'c>(&mut self, list: &'c [Component], pos: Pos, cx: Context) -> Read<(Compound, &'c [Component])> {
        let mut after = cx.after;
        let (kind, mut rest) = match self.name(list, true)? {
            Some((space, name, rest)) => (Some(TypeName { space, name }), rest),
            None => (None, list),
        };
        if kind.is_some() && after.is_some() {
            return fail(pos, "an element's name cannot be here");
        }
        let mut simples = Vec::new();
        while let Some(c) = rest.first() {
            let simple = match &c.kind {
                ComponentKind::Token(Token::Hash { name, id: true }) => Simple::Id(name.clone()),
                ComponentKind::Token(Token::Hash { name, .. }) => {
                    return fail(c.pos, format!("'#{name}' is no id: its start needs a '\\'"));
                }
                ComponentKind::Token(Token::Delim('&')) => {
                    self.scoped = true;
                    Simple::Nesting
                }
                ComponentKind::Token(Token::Delim('.')) => {
                    let Some(name) = rest.get(1).and_then(Component::ident) else {
                        return fail(c.pos, "expected a class's name after '.'");
                    };
                    rest = &rest[1..];
                    Simple::Class(name.to_string())
                }
                ComponentKind::Block { bracket: Bracket::Square, items } => Simple::Attr(self.attribute(items, c.pos)?),
                ComponentKind::Token(Token::Colon) => {
                    let (simple, len) = self.pseudo(rest, Context { after, ..cx })?;
                    if let Simple::Never { name, element: true, .. } = &simple {
                        after = Some(match name.as_str() {
                            "part" => After::Part,
                            "slotted" => After::Slotted,
                            _ => After::Other,
                        });
                    }
                    rest = &rest[len..];
                    simples.push(simple);
                    continue;
                }
                _ => break,
            };
            if after.is_some() {
                return fail(c.pos, format!("unexpected {} after a pseudo-element", quoted(c)));
            }
            rest = &rest[1..];
            simples.push(simple);
        }
        if kind.is_none() && simples.is_empty() {
            return match rest.first() {
                Some(c) => fail(c.pos, format!("expected a selector, found {}", quoted(c))),
                None => fail(pos, "expected a selector after this"),
            };
        }
        Ok((Compound { kind, simples }, rest))
    }

    /// A name with its namespace, as an element's (`*` too) or an attribute's: `a`, `svg|a`, `*|a`, `|a`.
    #[allow(clippy::type_complexity)]
    fn name<'c>(&self, list: &'c [Component], element: bool) -> Read<Option<(Space, Option<Name>, &'c [Component])>> {
        let star = |i: usize| is_delim(list.get(i), '*');
        let word = |i: usize| list.get(i).and_then(Component::ident);
        let named = |i: usize| word(i).is_some() || element && star(i);
        // `a|=b` is a comparison, and `a||b` is none of these.
        let (prefix, at) = if is_delim(list.first(), '|') && named(1) {
            (Some(""), 1)
        } else if (word(0).is_some() || star(0)) && is_delim(list.get(1), '|') && named(2) {
            (Some(word(0).unwrap_or("*")), 2)
        } else if named(0) {
            (None, 0)
        } else {
            return Ok(None);
        };
        let find = |p: &str| self.opts.namespaces.iter().rev().find(|n| n.0 == p).map(|n| n.1.to_string());
        let space = match prefix {
            Some("") => Space::None,
            Some("*") => Space::Any,
            Some(p) => match find(p) {
                Some(uri) => Space::Is(Some(p.to_string()), uri),
                None => return fail(list[0].pos, format!("the prefix '{p}' stands for no namespace")),
            },
            // Attributes are in none unless they say so.
            None if element => find("").map_or(Space::Any, |uri| Space::Is(None, uri)),
            None => Space::None,
        };
        Ok(Some((space, word(at).map(Name::new), &list[at + 1..])))
    }

    fn attribute(&mut self, items: &[Component], pos: Pos) -> Read<AttrTest> {
        let Some((space, Some(name), rest)) = self.name(trim(items), false)? else {
            return fail(pos, "expected an attribute's name after '['");
        };
        let mut rest = trim(rest);
        let mut attr = AttrTest { space, name, test: None, case: Case::Usual };
        let Some(first) = rest.first() else { return Ok(attr) };
        let op = match first.token() {
            Some(Token::Delim('=')) => Operator::Equals,
            Some(Token::Delim('~')) => Operator::Word,
            Some(Token::Delim('|')) => Operator::Dash,
            Some(Token::Delim('^')) => Operator::Start,
            Some(Token::Delim('$')) => Operator::End,
            Some(Token::Delim('*')) => Operator::Part,
            _ => return fail(first.pos, format!("expected ']' or '=', found {}", quoted(first))),
        };
        rest = &rest[1..];
        if op != Operator::Equals {
            if !is_delim(rest.first(), '=') {
                return fail(first.pos, format!("expected '=' after {}", quoted(first)));
            }
            rest = &rest[1..];
        }
        rest = trim(rest);
        let value = match rest.first().and_then(Component::token) {
            Some(Token::Ident(v) | Token::String(v)) => v.clone(),
            _ => return fail(first.pos, "expected a name or a string to compare with"),
        };
        attr.test = Some((op, value));
        rest = trim(&rest[1..]);
        if let Some(c) = rest.first() {
            attr.case = match c.ident() {
                Some("i" | "I") => Case::Ignore,
                Some("s" | "S") => Case::Exact,
                _ => return fail(c.pos, format!("expected ']', found {}", quoted(c))),
            };
            if let Some(c) = rest.get(1) {
                return fail(c.pos, format!("expected ']', found {}", quoted(c)));
            }
        }
        Ok(attr)
    }

    /// A pseudo-class or pseudo-element, whose `:` is first, and how many components it is.
    fn pseudo(&mut self, list: &[Component], cx: Context) -> Read<(Simple, usize)> {
        let pos = list[0].pos;
        let double = list.get(1).is_some_and(|c| c.is(&Token::Colon));
        let at = 1 + usize::from(double);
        let (name, args) = match list.get(at).map(|c| &c.kind) {
            Some(ComponentKind::Token(Token::Ident(name))) => (name.to_ascii_lowercase(), None),
            Some(ComponentKind::Function { name, args }) => (name.to_ascii_lowercase(), Some(args.as_slice())),
            _ => return fail(pos, "expected a name after ':'"),
        };
        let old = matches!(name.as_str(), "before" | "after" | "first-line" | "first-letter") && args.is_none();
        let simple = if double || old {
            if !cx.elements || cx.after.is_some_and(|a| !matches!(a, After::Part | After::Slotted)) {
                return fail(pos, format!("the pseudo-element '::{name}' cannot be here"));
            }
            self.element(&name, args, pos, cx)?
        } else {
            let simple = match args {
                None => self.class(&name),
                Some(args) => self.function(&name, args, pos, cx)?,
            };
            let Some(simple) = simple else {
                let brackets = if args.is_some() { "()" } else { "" };
                return fail(pos, format!("':{name}{brackets}' is no pseudo-class"));
            };
            let allowed = match (cx.after, &simple) {
                (None, _) | (_, Simple::Is(..) | Simple::Not(_)) => cx.after != Some(After::Slotted),
                (Some(After::Part), Simple::Nth { .. } | Simple::Has(_)) => false,
                (Some(After::Part), Simple::State(s)) => !matches!(s, State::Root | State::Scope | State::Empty),
                (Some(After::Part), _) => true,
                (Some(After::Slotted), _) => false,
                (Some(After::Other), Simple::Never { name, .. }) => ACTIONS.contains(&name.as_str()),
                (Some(After::Other), _) => false,
            };
            if !allowed {
                return fail(pos, format!("':{name}' cannot follow a pseudo-element"));
            }
            simple
        };
        Ok((simple, at + 1))
    }

    fn element(&mut self, name: &str, args: Option<&[Component]>, pos: Pos, cx: Context) -> Read<Simple> {
        let args = match (name, args) {
            (_, None) if ELEMENTS.contains(&name) || name.starts_with("-webkit-") => NeverArgs::None,
            ("part", Some(args)) => self.names(args, pos, None)?,
            ("highlight" | "picker" | "scroll-button", Some(args)) => self.names(args, pos, Some(1))?,
            ("slotted" | "cue" | "cue-region", Some(args)) => self.one_compound(args, pos, cx)?,
            ("view-transition-group" | "view-transition-image-pair", Some(args))
            | ("view-transition-old" | "view-transition-new", Some(args)) => match trim(args) {
                [c] if c.is(&Token::Delim('*')) => NeverArgs::Names(vec!["*".to_string()]),
                args => self.names(args, pos, Some(1))?,
            },
            _ => {
                let brackets = if args.is_some() { "()" } else { "" };
                return fail(pos, format!("'::{name}{brackets}' is no pseudo-element"));
            }
        };
        Ok(Simple::Never { name: name.to_string(), element: true, args })
    }

    /// Names with spaces between.
    fn names(&self, args: &[Component], pos: Pos, max: Option<usize>) -> Read<NeverArgs> {
        let words = args.iter().filter(|c| !c.is_whitespace());
        let names: Option<Vec<String>> = words.map(|c| c.ident().map(str::to_string)).collect();
        match names {
            Some(names) if !names.is_empty() && max.is_none_or(|m| names.len() <= m) => Ok(NeverArgs::Names(names)),
            _ => fail(pos, "expected a name in the parentheses"),
        }
    }

    fn one_compound(&mut self, args: &[Component], pos: Pos, cx: Context) -> Read<NeverArgs> {
        let cx = Context { compound: true, after: None, ..self.inside(cx, pos)? };
        let mut complex = self.complex(args, pos, cx, false)?;
        match complex.parts.pop() {
            Some((_, compound)) => Ok(NeverArgs::Selector(Box::new(compound))),
            None => fail(pos, "expected a selector"),
        }
    }

    /// A pseudo-class with no argument.
    fn class(&mut self, name: &str) -> Option<Simple> {
        if let Some(&(_, state)) = STATES.iter().find(|s| s.0 == name) {
            self.scoped |= state == State::Scope;
            return Some(Simple::State(state));
        }
        let nth = |from_end, of, name| Simple::Nth { nth: Nth { a: 0, b: 1 }, from_end, of, name };
        Some(match name {
            "first-child" => nth(false, Of::All, "first-child"),
            "last-child" => nth(true, Of::All, "last-child"),
            "first-of-type" => nth(false, Of::SameType, "first-of-type"),
            "last-of-type" => nth(true, Of::SameType, "last-of-type"),
            // Both the first and the last.
            "only-child" => Simple::Only(Of::All),
            "only-of-type" => Simple::Only(Of::SameType),
            _ if NEVER.contains(&name) => {
                Simple::Never { name: name.to_string(), element: false, args: NeverArgs::None }
            }
            _ => return None,
        })
    }

    /// A pseudo-class with arguments.
    fn function(&mut self, name: &str, args: &[Component], pos: Pos, cx: Context) -> Read<Option<Simple>> {
        let never = |args| Simple::Never { name: name.to_string(), element: false, args };
        Ok(Some(match name {
            "is" | "where" | "matches" | "-webkit-any" => {
                let list = self.forgiving(args, pos, self.inside(cx, pos)?)?;
                Simple::Is(list, name != "where")
            }
            "not" => Simple::Not(self.list(args, pos, self.inside(cx, pos)?)?),
            "has" => {
                if !cx.has {
                    return fail(pos, "':has()' cannot be in ':has()'");
                }
                let cx = Context { has: false, compound: false, after: None, ..self.inside(cx, pos)? };
                let set = self.number();
                let list: Read<Vec<_>> = commas(args).map(|part| Ok(Ok(self.complex(part, pos, cx, true)?))).collect();
                Simple::Has(List { args: list?, set })
            }
            "nth-child" => self.nth("nth-child", args, pos, cx)?,
            "nth-last-child" => self.nth("nth-last-child", args, pos, cx)?,
            "nth-of-type" => self.nth("nth-of-type", args, pos, cx)?,
            "nth-last-of-type" => self.nth("nth-last-of-type", args, pos, cx)?,
            "lang" => {
                let mut ranges = Vec::new();
                for part in commas(args) {
                    ranges.push(match trim(part) {
                        [c] => match c.token() {
                            Some(Token::Ident(l)) => (l.clone(), false),
                            Some(Token::String(l)) => (l.clone(), true),
                            _ => return fail(c.pos, format!("expected a language, found {}", quoted(c))),
                        },
                        _ => return fail(pos, "expected a language, or several with commas between"),
                    });
                }
                Simple::Lang(ranges)
            }
            "dir" => match trim(args) {
                [c] if c.ident().is_some() => Simple::Dir(c.ident().unwrap_or("").to_string()),
                _ => return fail(pos, "expected 'ltr' or 'rtl' in the parentheses"),
            },
            "heading" => {
                let levels: Option<Vec<i32>> = commas(args)
                    .map(|part| match trim(part) {
                        [c] => c.number()?.as_i32(),
                        _ => None,
                    })
                    .collect();
                match levels {
                    Some(levels) => Simple::Heading(levels),
                    None => return fail(pos, "expected levels in the parentheses, as in ':heading(1, 2)'"),
                }
            }
            "host" | "host-context" | "current" => never(self.one_compound(args, pos, cx)?),
            "state" | "active-view-transition-type" => never(self.names(args, pos, Some(1))?),
            _ => return Ok(None),
        }))
    }

    fn nth(&mut self, name: &'static str, args: &[Component], pos: Pos, cx: Context) -> Read<Simple> {
        let Some((nth, rest)) = Nth::read(args) else {
            return fail(pos, format!("expected a formula in ':{name}()', as in '2n+1'"));
        };
        let mut of = if name.ends_with("type") { Of::SameType } else { Of::All };
        if let [first, list @ ..] = trim(rest) {
            let word = first.ident().is_some_and(|w| w.eq_ignore_ascii_case("of"));
            if !word || of == Of::SameType {
                return fail(first.pos, format!("expected ')', found {}", quoted(first)));
            }
            of = Of::List(self.list(list, first.pos, self.inside(cx, pos)?)?);
        }
        Ok(Simple::Nth { nth, from_end: name.starts_with("nth-last"), of, name })
    }
}

/// The combinator that is next, and what follows it.
fn combinator(list: &[Component]) -> Option<(Combinator, &[Component])> {
    let rest = trim(list);
    let c = match rest.first()?.token() {
        Some(Token::Delim('>')) => Combinator::Child,
        Some(Token::Delim('+')) => Combinator::Next,
        Some(Token::Delim('~')) => Combinator::Later,
        _ if rest.len() < list.len() => return Some((Combinator::Descendant, rest)),
        _ => return None,
    };
    Some((c, trim(&rest[1..])))
}

/// A component for a message: not all of it, if it is long.
fn quoted(c: &Component) -> String {
    let text = match &c.kind {
        ComponentKind::Token(t) => t.to_string(),
        ComponentKind::Function { name, .. } => format!("{name}("),
        ComponentKind::Block { bracket, .. } => bracket.open().to_string(),
    };
    format!("'{}'", text.chars().take(40).collect::<String>())
}
