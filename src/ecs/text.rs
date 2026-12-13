//! Worlds saved as indented text.

use super::layout::valid_name;
use super::prefab::{parse_path, path_text, At, Comp, Loc, Slot, Spec};
use super::{ComponentId, Entity, FieldKind, Value, World};
use crate::collide::Vec2;
use crate::imaging::Runner;
use crate::Color;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

const HEADER: &str = "brightkiln-world 1";
const HEADER_2: &str = "brightkiln-world 2";

/// Why world text could not be read (or a world file written, or a prefab call failed). `line` and `column`
/// are 1-based, 0 when not about a place in text. Displayed as `line 3, column 9: message` (or `line 3: message`
/// without a column, or the bare message).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorldTextError {
    /// What kind of problem it is.
    pub kind: WorldTextErrorKind,
    /// 1-based line.
    pub line: usize,
    /// 1-based, in characters; 0 when not about a place on the line.
    pub column: usize,
    /// What is wrong.
    pub message: String,
}

/// What kind of problem a [`WorldTextError`] reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WorldTextErrorKind {
    /// The text, or a call's arguments, are not what is needed.
    #[default]
    Invalid,
    /// Reading or writing the file failed.
    Io,
    /// The call was cancelled through its [`Runner`]'s cancel flag ([`World::load_on`]).
    Cancelled,
}

impl WorldTextError {
    /// An error of kind [`WorldTextErrorKind::Invalid`] at `line` and `column` (1-based; 0 when not about a place).
    pub fn new(line: usize, column: usize, message: impl Into<String>) -> WorldTextError {
        WorldTextError { kind: WorldTextErrorKind::Invalid, line, column, message: message.into() }
    }

    /// Whether this is a cancelled call's error.
    pub fn is_cancelled(&self) -> bool {
        self.kind == WorldTextErrorKind::Cancelled
    }

    pub(crate) fn of_kind(kind: WorldTextErrorKind, message: impl Into<String>) -> WorldTextError {
        WorldTextError { kind, ..WorldTextError::new(0, 0, message) }
    }

    pub(crate) fn cancelled() -> WorldTextError {
        WorldTextError::of_kind(WorldTextErrorKind::Cancelled, "cancelled")
    }
}

impl fmt::Display for WorldTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else if self.column > 0 {
            write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for WorldTextError {}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_value(out: &mut String, kind: &FieldKind, v: &Value, ids: &BTreeMap<Entity, usize>) {
    use std::fmt::Write;
    let _ = match v {
        Value::Bool(b) => write!(out, "{b}"),
        Value::I32(x) => write!(out, "{x}"),
        Value::U32(x) => write!(out, "{x}"),
        Value::F32(x) => write!(out, "{x}"),
        Value::Vec2(p) => write!(out, "{} {}", p.x, p.y),
        Value::Color(c) => write!(out, "#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a),
        Value::Entity(e) => match ids.get(e) {
            Some(n) => write!(out, "#{n}"),
            None => write!(out, "none"),
        },
        Value::Enum(i) => match kind {
            FieldKind::Enum(options) => write!(out, "{}", options.get(*i as usize).map_or("?", |s| s.as_str())),
            _ => Ok(()),
        },
        Value::Text(s) => write!(out, "{}", quote(s)),
    };
}

#[derive(Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Key(String),
}

/// Tokens of `s` with their 1-based columns; `base` is the number of characters before `s` on its line.
fn tokenize(s: &str, base: usize) -> Result<Vec<(Tok, usize)>, (String, usize)> {
    let chars: Vec<char> = s.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ' ' {
            i += 1;
            continue;
        }
        let col = base + i + 1;
        if chars[i] == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(("unterminated text".into(), col)),
                    Some('"') => break,
                    Some('\\') => {
                        text.push(match chars.get(i + 1) {
                            Some('"') => '"',
                            Some('\\') => '\\',
                            Some('n') => '\n',
                            Some('r') => '\r',
                            Some('t') => '\t',
                            _ => return Err(("unknown escape in text".into(), base + i + 1)),
                        });
                        i += 1;
                    }
                    Some(&c) => text.push(c),
                }
                i += 1;
            }
            i += 1;
            if chars.get(i).is_some_and(|&c| c != ' ') {
                return Err(("expected a space after text".into(), base + i + 1));
            }
            toks.push((Tok::Str(text), col));
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] != ' ' && chars[i] != '"' && chars[i] != '=' {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if chars.get(i) == Some(&'=') {
            if !valid_name(&word) {
                return Err((format!("bad field name {word:?}"), col));
            }
            toks.push((Tok::Key(word), col));
            i += 1;
        } else if word.is_empty() {
            return Err(("expected a space before text".into(), col));
        } else {
            toks.push((Tok::Word(word), col));
        }
    }
    Ok(toks)
}

fn file_ref(w: &str) -> Option<Option<usize>> {
    if w == "none" {
        return Some(None);
    }
    let n: usize = w.strip_prefix('#')?.parse().ok()?;
    (n > 0 && w[1..].chars().all(|c| c.is_ascii_digit())).then_some(Some(n))
}

fn parse_value(kind: &FieldKind, toks: &[(Tok, usize)]) -> Option<Slot> {
    let word = |i: usize| match toks.get(i) {
        Some((Tok::Word(w), _)) => Some(w.as_str()),
        _ => None,
    };
    let count = match kind {
        FieldKind::Vec2 => 2,
        _ => 1,
    };
    if toks.len() != count {
        return None;
    }
    let f32_at = |i: usize| word(i)?.parse::<f32>().ok();
    Some(Slot::Value(match kind {
        FieldKind::Bool => match word(0)? {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => return None,
        },
        FieldKind::I32 => Value::I32(word(0)?.parse().ok()?),
        FieldKind::U32 => Value::U32(word(0)?.parse().ok()?),
        FieldKind::F32 => Value::F32(f32_at(0)?),
        FieldKind::Vec2 => Value::Vec2(Vec2 { x: f32_at(0)?, y: f32_at(1)? }),
        FieldKind::Color => {
            let h = word(0)?.strip_prefix('#')?;
            if h.len() != 8 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
            Value::Color(Color { r: b(0)?, g: b(2)?, b: b(4)?, a: b(6)? })
        }
        FieldKind::Entity => return Some(Slot::Ref(file_ref(word(0)?)?)),
        FieldKind::Enum(options) => {
            let w = word(0)?;
            Value::Enum(options.iter().position(|o| o == w)? as u32)
        }
        FieldKind::Text => match &toks[0].0 {
            Tok::Str(s) => Value::Text(s.clone()),
            _ => return None,
        },
    }))
}

fn err(line: usize, column: usize, message: impl Into<String>) -> WorldTextError {
    WorldTextError::new(line, column, message)
}

/// One `entity`, `prefab` or `at` line while reading; children are indices of later items.
struct Raw {
    is_at: bool,
    prefab: Option<(String, Loc)>,
    spec: Spec,
    at: At,
    kids: Vec<usize>,
    ats: Vec<usize>,
    scope: usize,
}

impl Raw {
    fn instance(&self) -> bool {
        !self.is_at && self.spec.from.is_some()
    }
    fn comps(&mut self) -> &mut Vec<Comp> {
        if self.is_at {
            &mut self.at.comps
        } else {
            &mut self.spec.comps
        }
    }
    fn removes(&mut self) -> &mut Vec<(ComponentId, Loc)> {
        if self.is_at {
            &mut self.at.removes
        } else {
            &mut self.spec.removes
        }
    }
}

type Parsed = (Vec<(String, Spec, Loc)>, Vec<Spec>);

/// The optional `#n` at `toks[*k]` (not the word `from`).
fn take_id(toks: &[(Tok, usize)], k: &mut usize, line: usize) -> Result<Option<(usize, usize)>, WorldTextError> {
    if let Some((Tok::Word(w), c)) = toks.get(*k) {
        if w != "from" {
            let Some(Some(n)) = file_ref(w) else {
                return Err(err(line, *c, format!("expected #number, not {w:?}")));
            };
            *k += 1;
            return Ok(Some((n, *c)));
        }
    }
    Ok(None)
}

fn take_from(toks: &[(Tok, usize)], k: &mut usize, line: usize) -> Result<Option<(String, Loc)>, WorldTextError> {
    if let Some((Tok::Word(w), c)) = toks.get(*k) {
        if w == "from" {
            let Some((Tok::Str(p), pc)) = toks.get(*k + 1) else {
                return Err(err(line, *c, "expected a prefab name in quotes after from"));
            };
            *k += 2;
            return Ok(Some((p.clone(), (line, *pc))));
        }
    }
    Ok(None)
}

impl World {
    fn parse_text(&self, text: &str, runner: &Runner) -> Result<Parsed, WorldTextError> {
        let mut raws: Vec<Raw> = Vec::new();
        let mut tops: Vec<usize> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut scopes = 1;
        let mut defined: BTreeMap<(usize, usize), ()> = BTreeMap::new();
        let mut header = false;
        let mut last_line = 0;
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            last_line = line;
            if i.is_multiple_of(1024) && runner.cancelled() {
                return Err(WorldTextError::cancelled());
            }
            let content = raw.trim_start_matches(' ');
            if content.trim().is_empty() {
                continue;
            }
            let content = content.trim_end();
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            if !header {
                if raw.starts_with(' ') || (content != HEADER && content != HEADER_2) {
                    let newer = content.strip_prefix("brightkiln-world ").and_then(|v| v.parse::<u32>().ok());
                    if let Some(v) = newer.filter(|&v| v > 2 && !raw.starts_with(' ')) {
                        return Err(err(line, 1, format!("world text of format {v} is newer than this library")));
                    }
                    return Err(err(line, indent + 1, format!("expected {HEADER:?}")));
                }
                header = true;
                continue;
            }
            if content.starts_with('\t') {
                return Err(err(line, indent + 1, "indent with spaces, not tabs"));
            }
            if indent % 2 != 0 {
                return Err(err(line, indent + 1, "indent by two spaces per level"));
            }
            let depth = indent / 2;
            let toks = tokenize(content, indent).map_err(|(m, c)| err(line, c, m))?;
            let (first, fc) = match toks.first() {
                Some((Tok::Word(w), c)) => (w.as_str(), *c),
                Some((_, c)) => return Err(err(line, *c, "expected entity or a component name")),
                None => continue,
            };
            let rest_err = |k: usize, msg: &str| -> Result<(), WorldTextError> {
                match toks.get(k) {
                    Some((_, c)) => Err(err(line, *c, msg)),
                    None => Ok(()),
                }
            };
            // The item a line at this depth belongs to (for components, removals and at).
            let owner_of = |stack: &mut Vec<usize>, what: &str| -> Result<usize, WorldTextError> {
                if depth == 0 || depth > stack.len() {
                    return Err(err(line, fc, format!("{what} must be indented one level under its entity")));
                }
                stack.truncate(depth);
                Ok(stack[depth - 1])
            };
            match first {
                "entity" => {
                    if depth > stack.len() {
                        return Err(err(line, fc, "entity indented more than one level under the one before"));
                    }
                    stack.truncate(depth);
                    let mut k = 1;
                    let id = take_id(&toks, &mut k, line)?;
                    let mut name = None;
                    if let Some((Tok::Str(s), _)) = toks.get(k) {
                        name = Some(s.clone());
                        k += 1;
                    }
                    let from = take_from(&toks, &mut k, line)?;
                    rest_err(k, "expected an optional #number and an optional name in quotes")?;
                    let (scope, parent) = match depth {
                        0 => (0, None),
                        _ => {
                            let o = stack[depth - 1];
                            if raws[o].is_at && raws[o].at.removed {
                                return Err(err(line, fc, "a removed child has nothing under it"));
                            }
                            (raws[o].scope, Some(o))
                        }
                    };
                    if let Some((n, c)) = id {
                        if defined.insert((scope, n), ()).is_some() {
                            return Err(err(line, c, format!("#{n} is used twice")));
                        }
                    }
                    let idx = raws.len();
                    let (from, from_loc) = from.map_or((None, (0, 0)), |(p, l)| (Some(p), l));
                    raws.push(Raw {
                        is_at: false,
                        prefab: None,
                        spec: {
                            let mut sp = Spec::new();
                            sp.id = id.map(|x| x.0);
                            sp.name = name;
                            sp.from = from;
                            sp.from_loc = from_loc;
                            sp
                        },
                        at: At::default(),
                        kids: Vec::new(),
                        ats: Vec::new(),
                        scope,
                    });
                    match parent {
                        Some(o) => raws[o].kids.push(idx),
                        None => tops.push(idx),
                    }
                    stack.push(idx);
                }
                "prefab" => {
                    if depth != 0 {
                        return Err(err(line, fc, "a prefab starts at the left edge, not indented"));
                    }
                    stack.clear();
                    let mut k = 1;
                    let id = take_id(&toks, &mut k, line)?;
                    let Some((Tok::Str(name), nc)) = toks.get(k) else {
                        let c = toks.get(k).map_or(content.chars().count() + indent + 1, |t| t.1);
                        return Err(err(line, c, "expected a prefab name in quotes"));
                    };
                    if name.is_empty() {
                        return Err(err(line, *nc, "a prefab name cannot be empty"));
                    }
                    k += 1;
                    let from = take_from(&toks, &mut k, line)?;
                    rest_err(k, "expected prefab, an optional #number, a name in quotes and an optional from")?;
                    let scope = scopes;
                    scopes += 1;
                    if let Some((n, _)) = id {
                        defined.insert((scope, n), ());
                    }
                    let idx = raws.len();
                    let (from, from_loc) = from.map_or((None, (0, 0)), |(p, l)| (Some(p), l));
                    raws.push(Raw {
                        is_at: false,
                        prefab: Some((name.clone(), (line, *nc))),
                        spec: {
                            let mut sp = Spec::new();
                            sp.id = id.map(|x| x.0);
                            sp.from = from;
                            sp.from_loc = from_loc;
                            sp
                        },
                        at: At::default(),
                        kids: Vec::new(),
                        ats: Vec::new(),
                        scope,
                    });
                    tops.push(idx);
                    stack.push(idx);
                }
                "at" | "-" => {
                    let removed_at = first == "-" && matches!(toks.get(1), Some((Tok::Word(w), _)) if w == "at");
                    if first == "-" && !removed_at {
                        // `- Component`
                        let o = owner_of(&mut stack, "a removal")?;
                        let Some((Tok::Word(cname), cc)) = toks.get(1) else {
                            let c = toks.get(1).map_or(fc, |t| t.1);
                            return Err(err(line, c, "expected a component name after -"));
                        };
                        rest_err(2, "expected only a component name after -")?;
                        if !(raws[o].instance() || raws[o].is_at && !raws[o].at.removed) {
                            return Err(err(line, fc, "- needs an entity made from a prefab (one with from)"));
                        }
                        let id = self
                            .component_named(cname)
                            .ok_or_else(|| err(line, *cc, format!("unknown component {cname}")))?;
                        if raws[o].removes().iter().any(|r| r.0 == id) {
                            return Err(err(line, *cc, format!("component {cname} is removed twice")));
                        }
                        if raws[o].comps().iter().any(|c| c.id == id) {
                            return Err(err(line, *cc, format!("component {cname} is both given and removed")));
                        }
                        raws[o].removes().push((id, (line, *cc)));
                        continue;
                    }
                    let o = owner_of(&mut stack, "at")?;
                    if !raws[o].instance() {
                        return Err(err(line, fc, "at needs an entity made from a prefab (one with from)"));
                    }
                    let mut k = if removed_at { 2 } else { 1 };
                    let id = if removed_at { None } else { take_id(&toks, &mut k, line)? };
                    let Some((Tok::Str(ptext), pc)) = toks.get(k) else {
                        let c = toks.get(k).map_or(fc, |t| t.1);
                        return Err(err(line, c, "expected a child path in quotes"));
                    };
                    let Some(path) = parse_path(ptext) else {
                        return Err(err(
                            line,
                            *pc,
                            format!("bad child path {} (names joined by /, or [index])", quote(ptext)),
                        ));
                    };
                    k += 1;
                    let mut rename = None;
                    if !removed_at {
                        if let Some((Tok::Str(r), _)) = toks.get(k) {
                            rename = Some(r.clone());
                            k += 1;
                        }
                    }
                    rest_err(
                        k,
                        if removed_at {
                            "expected only a child path after - at"
                        } else {
                            "expected at, an optional #number, a child path in quotes and an optional new name"
                        },
                    )?;
                    let scope = raws[o].scope;
                    if let Some((n, c)) = id {
                        if defined.insert((scope, n), ()).is_some() {
                            return Err(err(line, c, format!("#{n} is used twice")));
                        }
                    }
                    let idx = raws.len();
                    raws.push(Raw {
                        is_at: true,
                        prefab: None,
                        spec: Spec::default(),
                        at: {
                            let mut at = At::new(path);
                            at.id = id.map(|x| x.0);
                            at.rename = rename;
                            at.removed = removed_at;
                            at.loc = (line, *pc);
                            at
                        },
                        kids: Vec::new(),
                        ats: Vec::new(),
                        scope,
                    });
                    raws[o].ats.push(idx);
                    stack.push(idx);
                }
                cname => {
                    let what = format!("component {cname}");
                    let o = owner_of(&mut stack, &what)?;
                    if raws[o].is_at && raws[o].at.removed {
                        return Err(err(line, fc, "a removed child has nothing under it"));
                    }
                    let id = self
                        .component_named(cname)
                        .ok_or_else(|| err(line, fc, format!("unknown component {cname}")))?;
                    if raws[o].comps().iter().any(|c| c.id == id) {
                        return Err(err(line, fc, format!("component {cname} is given twice")));
                    }
                    if raws[o].removes().iter().any(|r| r.0 == id) {
                        return Err(err(line, fc, format!("component {cname} is both given and removed")));
                    }
                    let fields = self.component_info(id).map(|i| i.fields().to_vec()).unwrap_or_default();
                    let mut values: Vec<(usize, Slot, Loc)> = Vec::new();
                    let mut k = 1;
                    while k < toks.len() {
                        let (Tok::Key(fname), kc) = &toks[k] else {
                            return Err(err(line, toks[k].1, "expected field=value"));
                        };
                        let mut end = k + 1;
                        while end < toks.len() && !matches!(toks[end].0, Tok::Key(_)) {
                            end += 1;
                        }
                        let f = fields
                            .iter()
                            .position(|d| &d.name == fname)
                            .ok_or_else(|| err(line, *kc, format!("{cname} has no field {fname}")))?;
                        if values.iter().any(|v| v.0 == f) {
                            return Err(err(line, *kc, format!("field {fname} is given twice")));
                        }
                        let vc = toks.get(k + 1).map_or(*kc + fname.chars().count() + 1, |t| t.1);
                        let v = parse_value(&fields[f].kind, &toks[k + 1..end])
                            .ok_or_else(|| err(line, vc, format!("bad value for {cname}.{fname}")))?;
                        values.push((f, v, (line, vc)));
                        k = end;
                    }
                    raws[o].comps().push(Comp { id, fields: values });
                }
            }
        }
        if !header {
            return Err(err(last_line.max(1), 1, format!("expected {HEADER:?}")));
        }
        // Assemble from the last item back: children always come after their parents.
        let n = raws.len();
        let mut specs: Vec<Option<Spec>> = (0..n).map(|_| None).collect();
        let mut ats: Vec<Option<At>> = (0..n).map(|_| None).collect();
        for i in (0..n).rev() {
            let r = &mut raws[i];
            let kids: Vec<Spec> = r.kids.iter().map(|&k| specs[k].take().expect("child built")).collect();
            if r.is_at {
                let mut a = std::mem::take(&mut r.at);
                a.children = kids;
                ats[i] = Some(a);
            } else {
                let mut s = std::mem::take(&mut r.spec);
                s.ats = r.ats.iter().map(|&k| ats[k].take().expect("at built")).collect();
                s.children = kids;
                specs[i] = Some(s);
            }
        }
        let mut prefabs = Vec::new();
        let mut roots = Vec::new();
        for t in tops {
            let s = specs[t].take().expect("top built");
            match raws[t].prefab.take() {
                Some((name, loc)) => prefabs.push((name, s, loc)),
                None => roots.push(s),
            }
        }
        Ok((prefabs, roots))
    }

    fn write_edits(&self, out: &mut String, comps: &[Comp], removes: &[(ComponentId, Loc)], depth: usize) {
        let none = BTreeMap::new();
        for c in comps {
            let Some(info) = self.component_info(c.id) else { continue };
            out.push_str(&"  ".repeat(depth));
            out.push_str(info.name());
            for (f, v, _) in &c.fields {
                let Some(def) = info.fields().get(*f) else { continue };
                out.push(' ');
                out.push_str(&def.name);
                out.push('=');
                match v {
                    Slot::Ref(Some(n)) => out.push_str(&format!("#{n}")),
                    Slot::Ref(None) => out.push_str("none"),
                    Slot::Value(v) => write_value(out, &def.kind, v, &none),
                }
            }
            out.push('\n');
        }
        for (id, _) in removes {
            out.push_str(&"  ".repeat(depth));
            out.push_str("- ");
            out.push_str(self.component_info(*id).map_or("?", |i| i.name()));
            out.push('\n');
        }
    }

    /// Writes `s` and everything under it, with an explicit stack (any depth is fine).
    fn write_spec(&self, out: &mut String, title: Option<&str>, s: &Spec, depth: usize) {
        enum Item<'a> {
            Spec(&'a Spec, Option<&'a str>, usize),
            At(&'a At, usize),
        }
        let mut stack = vec![Item::Spec(s, title, depth)];
        while let Some(item) = stack.pop() {
            match item {
                Item::Spec(s, title, depth) => {
                    out.push_str(&"  ".repeat(depth));
                    out.push_str(if title.is_some() { "prefab" } else { "entity" });
                    if let Some(n) = s.id {
                        out.push_str(&format!(" #{n}"));
                    }
                    if let Some(name) = title.or(s.name.as_deref()) {
                        out.push(' ');
                        out.push_str(&quote(name));
                    }
                    if let Some(f) = &s.from {
                        out.push_str(" from ");
                        out.push_str(&quote(f));
                    }
                    out.push('\n');
                    self.write_edits(out, &s.comps, &s.removes, depth + 1);
                    stack.extend(s.children.iter().rev().map(|c| Item::Spec(c, None, depth + 1)));
                    stack.extend(s.ats.iter().rev().map(|a| Item::At(a, depth + 1)));
                }
                Item::At(at, depth) => {
                    out.push_str(&"  ".repeat(depth));
                    if at.removed {
                        out.push_str("- at ");
                        out.push_str(&quote(&path_text(&at.path)));
                        out.push('\n');
                        continue;
                    }
                    out.push_str("at");
                    if let Some(n) = at.id {
                        out.push_str(&format!(" #{n}"));
                    }
                    out.push(' ');
                    out.push_str(&quote(&path_text(&at.path)));
                    if let Some(r) = &at.rename {
                        out.push(' ');
                        out.push_str(&quote(r));
                    }
                    out.push('\n');
                    self.write_edits(out, &at.comps, &at.removes, depth + 1);
                    stack.extend(at.children.iter().rev().map(|c| Item::Spec(c, None, depth + 1)));
                }
            }
        }
    }

    fn write_text(&self, flat: bool) -> String {
        let groups = BTreeMap::new();
        let groups = if flat { groups } else { self.groups_for_text() };
        let mut specs: Vec<Spec> = self.roots().into_iter().map(|r| self.live_spec(r, flat, &groups)).collect();
        let _ = self.localize(&mut specs, false);
        let prefabs = !flat && !self.prefabs.map.is_empty();
        let v2 = prefabs || specs.iter().any(uses_prefabs);
        let mut out = format!("{}\n", if v2 { HEADER_2 } else { HEADER });
        if prefabs {
            for (name, pf) in &self.prefabs.map {
                self.write_spec(&mut out, Some(name), &pf.spec, 0);
            }
        }
        for s in &specs {
            self.write_spec(&mut out, None, s, 0);
        }
        out
    }

    /// The world as indented text, which [`World::load_text`] reads back.
    ///
    /// The first line is `brightkiln-world 1` (`brightkiln-world 2` when the world has prefabs). Each entity is a
    /// line `entity`, followed by `#n` when another entity's field refers to it and by its [`Name`](super::Name) in quotes;
    /// its components follow on lines indented two spaces more (in component id order, every field as
    /// `name=value`), then its children, indented the same. [`GlobalTransform2D`](super::GlobalTransform2D) is not written (loading computes
    /// it), nor is [`Body`](super::Body) (a sync remakes it). Values: `true` / `false`, integers, floats
    /// written so they read back to the same bits, vec2 as `x y`, colors as `#rrggbbaa`, entities as `#n` or
    /// `none`, enums by option name, text in double quotes with `\"`, `\\`, `\n`, `\r` and `\t`.
    ///
    /// Prefabs ([`World::define_prefab`]) come first, each as a block `prefab "Name"` (`prefab #n "Name"` when a
    /// field inside refers to its root; `from "Other"` for a prefab made from another) written like an entity;
    /// `#n` inside a prefab is local to it. An instance is written `entity "Name" from "Prefab"` followed only by
    /// what differs from the prefab:
    ///
    /// - component lines with just the changed fields (a component the prefab lacks in full), `- Component` for a
    ///   prefab component it no longer has (`- Name` for a removed name);
    /// - `at "Path"` for a prefab child with changes (its path is child names joined by `/`, or `[index]` where a
    ///   name is missing, repeated among its siblings or holds `/`), optionally followed by `#n` before the path
    ///   and a new name after it; the child's changes and extra children go under it, indented once more;
    ///   `- at "Path"` for a prefab child it no longer has;
    /// - its extra children, after the prefab's.
    ///
    /// An instance whose prefab children were reordered, or moved in among its extra children, is written in full
    /// (no longer an instance after loading).
    ///
    /// Saving and loading walk the hierarchy without recursion, so any depth works; each level indents two more
    /// spaces, though, so the text of a hierarchy thousands deep is large (the data forms, [`World::to_data`], are
    /// not indented when written compact).
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::ecs::{Name, Transform2D, World};
    ///
    /// let mut world = World::new();
    /// let ship = world.spawn();
    /// world.insert(ship, Name::new("Ship"));
    /// world.insert(ship, Transform2D::at(Vec2::new(10.0, 20.5)));
    /// let gun = world.spawn();
    /// world.set_parent(gun, Some(ship), 0).unwrap();
    /// let text = world.to_text();
    /// assert_eq!(
    ///     text,
    ///     "brightkiln-world 1\nentity \"Ship\"\n  Transform2D pos=10 20.5 angle=0 scale=1 1\n  entity\n"
    /// );
    ///
    /// let mut copy = World::new();
    /// let roots = copy.load_text(&text).unwrap();
    /// assert_eq!(copy.children(roots[0]).len(), 1);
    /// assert_eq!(copy.to_text(), text);
    ///
    /// // Prefabs: only what differs is written.
    /// world.define_prefab("Ship", ship).unwrap();
    /// let other = world.instantiate("Ship", None).unwrap();
    /// world.get_mut::<Transform2D>(other).unwrap().angle = 90.0;
    /// assert!(world.to_text().ends_with("entity \"Ship\" from \"Ship\"\n  Transform2D angle=90\n"));
    /// ```
    pub fn to_text(&self) -> String {
        self.write_text(false)
    }

    /// [`World::to_text`] with every instance written in full and no prefabs, as `brightkiln-world 1` text.
    pub fn to_text_flat(&self) -> String {
        self.write_text(true)
    }

    /// Add the entities described by `text` (see [`World::to_text`]) as new roots after the existing ones, and
    /// return those roots. Their [`GlobalTransform2D`](super::GlobalTransform2D)s are computed. Missing fields keep their defaults (an
    /// instance's, its prefab's values). Prefab blocks define prefabs, replacing ones of the same name (live
    /// instances are updated wherever they still hold the old prefab value); `from` may name a prefab in the text
    /// or one the world already has. An unknown component, prefab or field, a bad value, bad indentation (tabs,
    /// odd counts, an entity more than one level under the one before), an undefined `#n`, a missing prefab child
    /// or a prefab that uses itself is an error with its line and column, and then nothing changes.
    pub fn load_text(&mut self, text: &str) -> Result<Vec<Entity>, WorldTextError> {
        self.load_text_run(text, &Runner::default())
    }

    fn load_text_run(&mut self, text: &str, runner: &Runner) -> Result<Vec<Entity>, WorldTextError> {
        let (prefabs, roots) = self.parse_text(text, runner)?;
        self.load_specs(prefabs, roots, runner)
    }

    /// Write [`World::to_text`] to a file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), WorldTextError> {
        std::fs::write(path, self.to_text()).map_err(|e| WorldTextError::of_kind(WorldTextErrorKind::Io, e.to_string()))
    }

    /// Read a file written by [`World::save`] (see [`World::load_text`]).
    pub fn load(&mut self, path: impl AsRef<Path>) -> Result<Vec<Entity>, WorldTextError> {
        self.load_on(path, &Runner::default())
    }

    /// [`World::load`] with a [`Runner`]'s cancel flag (its threads are not used), checked every 1024 lines of the
    /// text and every 256 entities made from it: once it is set, the call stops with
    /// [`WorldTextErrorKind::Cancelled`] and the world is as before. A file that cannot be read gives
    /// [`WorldTextErrorKind::Io`].
    ///
    /// ```
    /// use brightkiln::ecs::{World, WorldTextErrorKind};
    /// use brightkiln::Runner;
    /// use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    ///
    /// let path = std::env::temp_dir().join(format!("bk_world_load_on_{}.txt", std::process::id()));
    /// let mut w = World::new();
    /// w.save(&path).unwrap();
    /// let stop = Arc::new(AtomicBool::new(true));
    /// let e = w.load_on(&path, &Runner::new(1).with_cancel(stop.clone())).unwrap_err();
    /// assert_eq!(e.kind, WorldTextErrorKind::Cancelled);
    /// stop.store(false, Ordering::Relaxed);
    /// assert!(w.load_on(&path, &Runner::new(1).with_cancel(stop)).is_ok());
    /// std::fs::remove_file(&path).unwrap();
    /// ```
    pub fn load_on(&mut self, path: impl AsRef<Path>, runner: &Runner) -> Result<Vec<Entity>, WorldTextError> {
        if runner.cancelled() {
            return Err(WorldTextError::cancelled());
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| WorldTextError::of_kind(WorldTextErrorKind::Io, e.to_string()))?;
        self.load_text_run(&text, runner)
    }
}

fn uses_prefabs(s: &Spec) -> bool {
    let mut stack = vec![s];
    while let Some(s) = stack.pop() {
        if s.from.is_some() {
            return true;
        }
        stack.extend(s.children.iter());
    }
    false
}
