//! Worlds saved as indented text.

use super::layout::valid_name;
use super::transform::{propagate_from, GlobalTransform2D, Name};
use super::{ComponentId, Entity, FieldKind, Value, World};
use crate::collide::Vec2;
use crate::Color;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

const HEADER: &str = "brightkiln-world 1";

/// Why world text could not be read (or a world file written). `line` is 1-based, 0 when not about a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldTextError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for WorldTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for WorldTextError {}

fn quote(s: &str) -> String {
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

fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ' ' {
            i += 1;
            continue;
        }
        if chars[i] == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("unterminated text".into()),
                    Some('"') => break,
                    Some('\\') => {
                        text.push(match chars.get(i + 1) {
                            Some('"') => '"',
                            Some('\\') => '\\',
                            Some('n') => '\n',
                            Some('r') => '\r',
                            Some('t') => '\t',
                            _ => return Err("unknown escape in text".into()),
                        });
                        i += 1;
                    }
                    Some(&c) => text.push(c),
                }
                i += 1;
            }
            i += 1;
            if chars.get(i).is_some_and(|&c| c != ' ') {
                return Err("expected a space after text".into());
            }
            toks.push(Tok::Str(text));
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] != ' ' && chars[i] != '"' && chars[i] != '=' {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if chars.get(i) == Some(&'=') {
            if !valid_name(&word) {
                return Err(format!("bad field name {word:?}"));
            }
            toks.push(Tok::Key(word));
            i += 1;
        } else if word.is_empty() {
            return Err("expected a space before text".into());
        } else {
            toks.push(Tok::Word(word));
        }
    }
    Ok(toks)
}

/// A field value before entity references are resolved.
enum Pending {
    Value(Value),
    Ref(Option<usize>),
}

fn file_ref(w: &str) -> Option<Option<usize>> {
    if w == "none" {
        return Some(None);
    }
    let n: usize = w.strip_prefix('#')?.parse().ok()?;
    (n > 0 && w[1..].chars().all(|c| c.is_ascii_digit())).then_some(Some(n))
}

fn parse_value(kind: &FieldKind, toks: &[Tok]) -> Option<Pending> {
    let word = |i: usize| match toks.get(i) {
        Some(Tok::Word(w)) => Some(w.as_str()),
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
    Some(Pending::Value(match kind {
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
        FieldKind::Entity => return Some(Pending::Ref(file_ref(word(0)?)?)),
        FieldKind::Enum(options) => {
            let w = word(0)?;
            Value::Enum(options.iter().position(|o| o == w)? as u32)
        }
        FieldKind::Text => match &toks[0] {
            Tok::Str(s) => Value::Text(s.clone()),
            _ => return None,
        },
    }))
}

/// (field, value, line) of a component line.
type FieldValues = Vec<(usize, Pending, usize)>;

struct ParsedEntity {
    parent: Option<usize>,
    name: Option<String>,
    // (component, [(field, value, line)])
    components: Vec<(ComponentId, FieldValues)>,
}

fn err(line: usize, message: impl Into<String>) -> WorldTextError {
    WorldTextError { line, message: message.into() }
}

impl World {
    /// The world as indented text, which [`World::load_text`] reads back.
    ///
    /// The first line is `brightkiln-world 1`. Each entity is a line `entity`, followed by `#n` when another
    /// entity's field refers to it and by its [`Name`] in quotes; its components follow on lines indented two
    /// spaces more (in component id order, every field as `name=value`), then its children, indented the same.
    /// [`GlobalTransform2D`] is not written (loading computes it), nor is [`Body`](super::Body) (a sync remakes it). Values: `true` / `false`, integers, floats
    /// written so they read back to the same bits, vec2 as `x y`, colors as `#rrggbbaa`, entities as `#n` or
    /// `none`, enums by option name, text in double quotes with `\"`, `\\`, `\n`, `\r` and `\t`.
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
    /// ```
    pub fn to_text(&self) -> String {
        let name_id = self.component_id::<Name>();
        let global_id = self.component_id::<GlobalTransform2D>();
        let body_id = self.component_id::<super::Body>();
        let mut order = Vec::new();
        let mut stack: Vec<(Entity, usize)> = self.roots().into_iter().rev().map(|r| (r, 0)).collect();
        while let Some((e, depth)) = stack.pop() {
            order.push((e, depth));
            stack.extend(self.children(e).into_iter().rev().map(|c| (c, depth + 1)));
        }
        let saved = |id: ComponentId| Some(id) != name_id && Some(id) != global_id && Some(id) != body_id;
        let mut referenced = BTreeSet::new();
        for &(e, _) in &order {
            for id in self.components_of(e).into_iter().filter(|&id| saved(id)) {
                for f in 0..self.component_info(id).map_or(0, |i| i.fields().len()) {
                    if let Ok(Value::Entity(t)) = self.get_field(e, id, f) {
                        if self.alive(t) {
                            referenced.insert(t);
                        }
                    }
                }
            }
        }
        let mut ids = BTreeMap::new();
        for &(e, _) in &order {
            if referenced.contains(&e) {
                let n = ids.len() + 1;
                ids.insert(e, n);
            }
        }
        let mut out = format!("{HEADER}\n");
        for &(e, depth) in &order {
            out.push_str(&"  ".repeat(depth));
            out.push_str("entity");
            if let Some(n) = ids.get(&e) {
                out.push_str(&format!(" #{n}"));
            }
            if let Some(name) = self.get::<Name>(e) {
                out.push(' ');
                out.push_str(&quote(&name.name));
            }
            out.push('\n');
            for id in self.components_of(e).into_iter().filter(|&id| saved(id)) {
                let Some(info) = self.component_info(id) else { continue };
                out.push_str(&"  ".repeat(depth + 1));
                out.push_str(info.name());
                for (f, def) in info.fields().iter().enumerate() {
                    if let Ok(v) = self.get_field(e, id, f) {
                        out.push(' ');
                        out.push_str(&def.name);
                        out.push('=');
                        write_value(&mut out, &def.kind, &v, &ids);
                    }
                }
                out.push('\n');
            }
        }
        out
    }

    /// Add the entities described by `text` (see [`World::to_text`]) as new roots after the existing ones, and
    /// return those roots. Their [`GlobalTransform2D`]s are computed. Missing fields keep their defaults; an
    /// unknown component or field, a bad value, bad indentation (tabs, odd counts, an entity more than one level
    /// under the one before) or an undefined `#n` is an error with its line, and then nothing is added.
    pub fn load_text(&mut self, text: &str) -> Result<Vec<Entity>, WorldTextError> {
        let mut parsed: Vec<ParsedEntity> = Vec::new();
        let mut file_ids: BTreeMap<usize, usize> = BTreeMap::new();
        let mut refs: Vec<(usize, usize)> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut header = false;
        let mut last_line = 0;
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            last_line = line;
            let content = raw.trim_start_matches(' ');
            if content.trim().is_empty() {
                continue;
            }
            let content = content.trim_end();
            if !header {
                if content != HEADER || raw.starts_with(' ') {
                    return Err(err(line, format!("expected {HEADER:?}")));
                }
                header = true;
                continue;
            }
            if content.starts_with('\t') {
                return Err(err(line, "indent with spaces, not tabs"));
            }
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            if indent % 2 != 0 {
                return Err(err(line, "indent by two spaces per level"));
            }
            let depth = indent / 2;
            let toks = tokenize(content).map_err(|m| err(line, m))?;
            if toks.first() == Some(&Tok::Word("entity".into())) {
                if depth > stack.len() {
                    return Err(err(line, "entity indented more than one level under the one before"));
                }
                stack.truncate(depth);
                let mut rest = &toks[1..];
                if let Some(Tok::Word(w)) = rest.first() {
                    let Some(Some(n)) = file_ref(w) else {
                        return Err(err(line, format!("expected #number, not {w:?}")));
                    };
                    if file_ids.insert(n, parsed.len()).is_some() {
                        return Err(err(line, format!("#{n} is used twice")));
                    }
                    rest = &rest[1..];
                }
                let name = match rest {
                    [] => None,
                    [Tok::Str(s)] => Some(s.clone()),
                    _ => return Err(err(line, "expected an optional #number and an optional name in quotes")),
                };
                stack.push(parsed.len());
                parsed.push(ParsedEntity {
                    parent: stack.len().checked_sub(2).map(|p| stack[p]),
                    name,
                    components: Vec::new(),
                });
                continue;
            }
            let Some(Tok::Word(cname)) = toks.first() else {
                return Err(err(line, "expected entity or a component name"));
            };
            if depth == 0 || depth > stack.len() {
                return Err(err(line, format!("component {cname} must be indented one level under its entity")));
            }
            stack.truncate(depth);
            let owner = stack[depth - 1];
            let id = self.component_named(cname).ok_or_else(|| err(line, format!("unknown component {cname}")))?;
            if parsed[owner].components.iter().any(|c| c.0 == id) {
                return Err(err(line, format!("component {cname} is given twice")));
            }
            let fields = self.component_info(id).map(|i| i.fields().to_vec()).unwrap_or_default();
            let mut values: FieldValues = Vec::new();
            let mut k = 1;
            while k < toks.len() {
                let Tok::Key(fname) = &toks[k] else {
                    return Err(err(line, "expected field=value"));
                };
                let mut end = k + 1;
                while end < toks.len() && !matches!(toks[end], Tok::Key(_)) {
                    end += 1;
                }
                let f = fields
                    .iter()
                    .position(|d| &d.name == fname)
                    .ok_or_else(|| err(line, format!("{cname} has no field {fname}")))?;
                if values.iter().any(|v| v.0 == f) {
                    return Err(err(line, format!("field {fname} is given twice")));
                }
                let v = parse_value(&fields[f].kind, &toks[k + 1..end])
                    .ok_or_else(|| err(line, format!("bad value for {cname}.{fname}")))?;
                if let Pending::Ref(Some(n)) = v {
                    refs.push((n, line));
                }
                values.push((f, v, line));
                k = end;
            }
            parsed[owner].components.push((id, values));
        }
        if !header {
            return Err(err(last_line.max(1), format!("expected {HEADER:?}")));
        }
        for &(n, line) in &refs {
            if !file_ids.contains_key(&n) {
                return Err(err(line, format!("#{n} is not defined")));
            }
        }
        // Everything checked: build.
        let mut made: Vec<Entity> = Vec::with_capacity(parsed.len());
        let mut roots = Vec::new();
        for p in &parsed {
            let e = self.spawn();
            match p.parent {
                Some(pi) => {
                    let _ = self.set_parent(e, Some(made[pi]), usize::MAX);
                }
                None => roots.push(e),
            }
            if let Some(name) = &p.name {
                self.insert(e, Name::new(name));
            }
            made.push(e);
        }
        for (p, &e) in parsed.iter().zip(&made) {
            for (id, values) in &p.components {
                let _ = self.add_id(e, *id);
                for (f, v, line) in values {
                    let value = match v {
                        Pending::Value(v) => v.clone(),
                        Pending::Ref(None) => Value::Entity(Entity::default()),
                        Pending::Ref(Some(n)) => Value::Entity(made[file_ids[n]]),
                    };
                    if self.set_field(e, *id, *f, &value).is_err() {
                        return Err(err(*line, "the value does not fit the field"));
                    }
                }
            }
        }
        propagate_from(self, &roots);
        Ok(roots)
    }

    /// Write [`World::to_text`] to a file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), WorldTextError> {
        std::fs::write(path, self.to_text()).map_err(|e| err(0, e.to_string()))
    }

    /// Read a file written by [`World::save`] (see [`World::load_text`]).
    pub fn load(&mut self, path: impl AsRef<Path>) -> Result<Vec<Entity>, WorldTextError> {
        let text = std::fs::read_to_string(path).map_err(|e| err(0, e.to_string()))?;
        self.load_text(&text)
    }
}
