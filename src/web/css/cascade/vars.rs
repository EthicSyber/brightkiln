//! Custom properties, and `var()` and `env()`, which are put in place of themselves.

use super::super::parse::{Component, ComponentKind};
use super::super::token::Token;
use super::super::write::components_to_string;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The most components that one value can come to: `--a: var(--b) var(--b)` and so on doubles with each step.
const MOST: usize = 100_000;

/// A custom property's value.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Var {
    pub(super) list: Arc<[Component]>,
    /// As CSS.
    pub(super) text: Arc<str>,
}

impl Var {
    pub(super) fn new(list: Vec<Component>, text: Option<&str>) -> Var {
        let text = text.map_or_else(|| components_to_string(&list), str::to_string);
        Var { list: list.into(), text: text.into() }
    }
}

/// An element's custom properties, by their names with the `--`. One that has no value is not there.
pub(super) type Vars = BTreeMap<Arc<str>, Var>;

/// The parts of a function that is put in place of itself: its name, whether it is `var()`, and what comes after a comma.
type Reference<'a> = (&'a str, bool, Option<&'a [Component]>);

/// `None` if it is no such function, and `Some(None)` if it is one that is wrong.
fn reference(c: &Component) -> Option<Option<Reference<'_>>> {
    let ComponentKind::Function { name, args } = &c.kind else { return None };
    let var = name.eq_ignore_ascii_case("var");
    if !var && !name.eq_ignore_ascii_case("env") {
        return None;
    }
    let comma = args.iter().position(|c| c.is(&Token::Comma));
    let mut first = args[..comma.unwrap_or(args.len())].iter().filter(|c| !c.is_whitespace());
    let Some(name) = first.next().and_then(Component::ident) else { return Some(None) };
    if var && (name.len() < 3 || !name.starts_with("--") || first.next().is_some()) {
        return Some(None);
    }
    Some(Some((name, var, comma.map(|i| &args[i + 1..]))))
}

/// Whether there is what no value can have but in brackets: a `!` or a `;`.
fn is_wrong(list: &[Component]) -> bool {
    list.iter().any(|c| matches!(&c.kind, ComponentKind::Token(Token::Delim('!') | Token::Semicolon)))
}

/// Whether there is a `var()` or an `env()` in it. `None` if there is one that is wrong, or something else that no value of a
/// custom property can have.
pub(super) fn has_var(list: &[Component]) -> Option<bool> {
    let mut found = false;
    if is_wrong(list) {
        return None;
    }
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        let Some(c) = rest.next() else {
            stack.pop();
            continue;
        };
        found |= match reference(c) {
            Some(None) => return None,
            Some(Some((_, _, Some(rest)))) if is_wrong(rest) => return None,
            r => r.is_some(),
        };
        if matches!(&c.kind, ComponentKind::Token(Token::BadString | Token::BadUrl | Token::Close(_))) {
            return None;
        }
        if let ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. } = &c.kind {
            stack.push(items.iter());
        }
    }
    Some(found)
}

/// What is known of a custom property while others wait for it.
pub(super) enum Known {
    /// Not yet, with its number.
    Wait(usize),
    Value,
    Nothing,
}

/// The numbers of the properties that a value waits for. What a `var()` falls back on is looked at only if it is needed.
pub(super) fn waits(list: &[Component], known: &dyn Fn(&str) -> Known) -> Vec<usize> {
    let mut all = Vec::new();
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        let Some(c) = rest.next() else {
            stack.pop();
            continue;
        };
        match (reference(c), &c.kind) {
            (Some(Some((name, var, other))), _) => match if var { known(name) } else { Known::Nothing } {
                Known::Wait(i) => all.push(i),
                Known::Value => {}
                Known::Nothing => stack.extend(other.map(|o| o.iter())),
            },
            (_, ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. }) => {
                stack.push(items.iter());
            }
            _ => {}
        }
    }
    all
}

/// How much may still be put in place in a whole document, so that a small page cannot fill the memory.
pub(super) struct Budget {
    /// Components kept, in custom properties.
    pub(super) kept: Cell<usize>,
    /// Components read as other properties' values.
    pub(super) read: Cell<usize>,
}

impl Budget {
    pub(super) fn new() -> Budget {
        Budget { kept: Cell::new(4_000_000), read: Cell::new(50_000_000) }
    }
}

/// The value with every `var()` put in place. `None` if one has no value and nothing to fall back on.
pub(super) fn substitute(list: &[Component], vars: &Vars, budget: &Cell<usize>) -> Option<Vec<Component>> {
    let most = MOST.min(budget.get());
    let mut left = most;
    let done = put(list, vars, &mut left);
    budget.set(budget.get() - (most - left));
    done
}

/// (This recurses as deeply as the value nests, which the reader of CSS limits.)
fn put(list: &[Component], vars: &Vars, left: &mut usize) -> Option<Vec<Component>> {
    let mut out = Vec::with_capacity(list.len());
    for c in list {
        *left = left.checked_sub(1)?;
        if let Some(r) = reference(c) {
            let (name, var, other) = r?;
            // (a page here has no notch and no bars around it)
            let zero = || {
                Component::new(ComponentKind::Token(Token::Dimension {
                    number: super::super::token::Number::new(0.0),
                    unit: "px".into(),
                }))
            };
            if let Some(v) = vars.get(name).filter(|_| var) {
                *left = left.checked_sub(size(&v.list))?;
                out.extend(v.list.iter().cloned());
            } else if !var && name.starts_with("safe-area-") {
                out.push(zero());
            } else {
                out.extend(put(trimmed(other?), vars, left)?);
            }
            continue;
        }
        let kind = match &c.kind {
            ComponentKind::Function { name, args } => {
                ComponentKind::Function { name: name.clone(), args: put(args, vars, left)? }
            }
            ComponentKind::Block { bracket, items } => {
                ComponentKind::Block { bracket: *bracket, items: put(items, vars, left)? }
            }
            kind => kind.clone(),
        };
        out.push(Component { kind, pos: c.pos, end: c.end });
    }
    Some(out)
}

/// How many components it is, with those in others.
fn size(list: &[Component]) -> usize {
    let mut n = 0;
    let mut stack = vec![list.iter()];
    while let Some(rest) = stack.last_mut() {
        match rest.next().map(|c| &c.kind) {
            Some(ComponentKind::Function { args: items, .. } | ComponentKind::Block { items, .. }) => {
                n += 1;
                stack.push(items.iter());
            }
            Some(_) => n += 1,
            None => _ = stack.pop(),
        }
    }
    n
}

/// Without the space around it.
fn trimmed(mut list: &[Component]) -> &[Component] {
    while let Some((_, rest)) = list.split_first().filter(|l| l.0.is_whitespace()) {
        list = rest;
    }
    while let Some((_, rest)) = list.split_last().filter(|l| l.0.is_whitespace()) {
        list = rest;
    }
    list
}
