//! The machinery of the text form: a context carrying the path and the first error, an object visitor ([`Obj`])
//! that reads or writes a struct's fields with the same code in both directions, and [`Text`] for each value type.

use super::Sources;
use crate::data::{self, DataError, Kind, Node, Value};
use crate::imaging::{OpenOptions, Raster};
use std::path::{Path, PathBuf};

/// One step of a path into the document.
#[derive(Clone, Debug)]
enum Seg {
    Key(String),
    Index(usize),
}

/// What reading needs besides the document.
pub(crate) struct ReadEnv<'o> {
    /// Relative paths are joined to this.
    pub(crate) base: PathBuf,
    /// Reads a step's file.
    pub(crate) files: &'o dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
    /// How step pictures are decoded.
    pub(crate) open: OpenOptions,
    /// The files read so far.
    pub(crate) sources: Sources,
}

/// What writing needs besides the value.
pub(crate) struct WriteEnv<'o> {
    /// Paths inside this folder are written relative to it.
    pub(crate) base: PathBuf,
    /// Where step pictures and data came from.
    pub(crate) sources: Option<&'o Sources>,
}

/// Which way the context goes.
pub(crate) enum Dir<'o> {
    Read(ReadEnv<'o>),
    Write(WriteEnv<'o>),
}

/// The path, the first error and the direction.
pub(crate) struct Ctx<'o> {
    path: Vec<Seg>,
    pub(crate) err: Option<DataError>,
    pub(crate) dir: Dir<'o>,
}

impl<'o> Ctx<'o> {
    pub(crate) fn new(dir: Dir<'o>) -> Ctx<'o> {
        Ctx { path: Vec::new(), err: None, dir }
    }

    pub(crate) fn reading(&self) -> bool {
        matches!(self.dir, Dir::Read(_))
    }

    pub(crate) fn failed(&self) -> bool {
        self.err.is_some()
    }

    /// Records an error at `pos` (line 0: none) under the current path, unless one is already recorded.
    pub(crate) fn fail_at(&mut self, pos: data::Pos, msg: impl Into<String>) {
        if self.err.is_some() {
            return;
        }
        let mut e = DataError::new(pos, msg);
        for s in self.path.iter().rev() {
            e = match s {
                Seg::Key(k) => e.in_key(k),
                Seg::Index(i) => e.in_index(*i),
            };
        }
        self.err = Some(e);
    }

    /// An error at a node.
    pub(crate) fn fail(&mut self, n: Node<'_>, msg: impl Into<String>) {
        self.fail_at(n.pos(), msg)
    }

    /// An error with no place (writing).
    pub(crate) fn fail_plain(&mut self, msg: impl Into<String>) {
        self.fail_at(data::Pos::default(), msg)
    }

    /// "expected ..., found ..." at a node.
    pub(crate) fn expected(&mut self, n: Node<'_>, what: &str) {
        let e = data::expected(n, what);
        self.fail(n, e.message);
    }

    /// Runs `f` with `key` on the path.
    pub(crate) fn key<R>(&mut self, key: &str, f: impl FnOnce(&mut Ctx<'o>) -> R) -> R {
        self.path.push(Seg::Key(key.to_string()));
        let r = f(self);
        self.path.pop();
        r
    }

    /// Runs `f` with index `i` on the path.
    pub(crate) fn index<R>(&mut self, i: usize, f: impl FnOnce(&mut Ctx<'o>) -> R) -> R {
        self.path.push(Seg::Index(i));
        let r = f(self);
        self.path.pop();
        r
    }

    /// The read environment (reading only).
    pub(crate) fn read_env(&mut self) -> Option<&mut ReadEnv<'o>> {
        match &mut self.dir {
            Dir::Read(r) => Some(r),
            Dir::Write(_) => None,
        }
    }

    /// The write environment (writing only).
    pub(crate) fn write_env(&self) -> Option<&WriteEnv<'o>> {
        match &self.dir {
            Dir::Write(w) => Some(w),
            Dir::Read(_) => None,
        }
    }
}

/// A value type of the text form: read from a node, written as a [`Value`], and compared bit for bit (so a
/// default is left out only when it is exactly the default: `-0.0` is not `0.0`).
pub(crate) trait Text: Sized + Clone {
    /// Reads the value; `None` when an error was recorded.
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Self>;
    /// Writes the value; `None` when an error was recorded.
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value>;
    /// Exactly equal (floats by their bits).
    fn same(&self, o: &Self) -> bool;
}

/// A struct's fields, read from an object or written into one by the same visiting code.
pub(crate) struct Obj<'c, 'o, 'n> {
    pub(crate) c: &'c mut Ctx<'o>,
    /// The object read (reading).
    node: Option<Node<'n>>,
    /// The entries written (writing).
    out: Vec<(String, Value)>,
    /// The keys visited, for unknown-key errors.
    known: Vec<&'static str>,
}

impl<'c, 'o, 'n> Obj<'c, 'o, 'n> {
    /// Starts reading the object `n` (an error unless it is an object) or, with `None`, writing one.
    pub(crate) fn new(c: &'c mut Ctx<'o>, n: Option<Node<'n>>) -> Option<Obj<'c, 'o, 'n>> {
        if let Some(n) = n {
            if n.kind() != Kind::Object {
                c.expected(n, "an object");
                return None;
            }
        }
        Some(Obj { c, node: n, out: Vec::new(), known: Vec::new() })
    }

    pub(crate) fn reading(&self) -> bool {
        self.node.is_some()
    }

    /// The node of `key` (reading).
    pub(crate) fn node_of(&self, key: &str) -> Option<Node<'n>> {
        self.node.and_then(|n| n.get(key))
    }

    /// A field with a default: read when present, written when it differs from `def`.
    pub(crate) fn opt<T: Text>(&mut self, key: &'static str, v: &mut T, def: &T) {
        self.known.push(key);
        if self.c.failed() {
            return;
        }
        match self.node {
            Some(n) => {
                if let Some(ch) = n.get(key) {
                    if let Some(x) = self.c.key(key, |c| T::get(c, ch)) {
                        *v = x;
                    }
                }
            }
            None => {
                if !v.same(def) {
                    self.put(key, v);
                }
            }
        }
    }

    /// A field with no default: an error when missing, always written.
    pub(crate) fn req<T: Text>(&mut self, key: &'static str, v: &mut T) {
        self.known.push(key);
        if self.c.failed() {
            return;
        }
        match self.node {
            Some(n) => match n.get(key) {
                Some(ch) => {
                    if let Some(x) = self.c.key(key, |c| T::get(c, ch)) {
                        *v = x;
                    }
                }
                None => self.c.fail(n, format!("missing key \"{key}\"")),
            },
            None => self.put(key, v),
        }
    }

    /// An optional field: absent is `None`.
    pub(crate) fn some<T: Text>(&mut self, key: &'static str, v: &mut Option<T>) {
        self.known.push(key);
        if self.c.failed() {
            return;
        }
        match self.node {
            Some(n) => {
                *v = None;
                if let Some(ch) = n.get(key) {
                    *v = self.c.key(key, |c| T::get(c, ch));
                }
            }
            None => {
                if let Some(x) = v {
                    self.put(key, x);
                }
            }
        }
    }

    /// Writes one entry.
    pub(crate) fn put<T: Text>(&mut self, key: &'static str, v: &T) {
        if let Some(x) = self.c.key(key, |c| v.put(c)) {
            self.out.push((key.to_string(), x));
        }
    }

    /// Writes an entry already made.
    pub(crate) fn put_value(&mut self, key: &'static str, v: Value) {
        self.out.push((key.to_string(), v));
    }

    /// Marks keys as known without visiting them (read elsewhere).
    pub(crate) fn know(&mut self, keys: &[&'static str]) {
        self.known.extend_from_slice(keys);
    }

    /// Reading: which one of `keys` the object holds (an error for none or several). Writing: `None`.
    pub(crate) fn pick(&mut self, keys: &[&'static str], what: &str) -> Option<&'static str> {
        self.known.extend_from_slice(keys);
        let n = self.node?;
        if self.c.failed() {
            return None;
        }
        let found: Vec<&'static str> = keys.iter().copied().filter(|k| n.get(k).is_some()).collect();
        match found.as_slice() {
            [k] => Some(k),
            [] => {
                self.c.fail(n, format!("missing {what}: one of {}", list(keys)));
                None
            }
            _ => {
                self.c.fail(n, format!("more than one {what}: {}", found.join(" and ")));
                None
            }
        }
    }

    /// A check on values already visited: `msg` at `key` (the object itself when it is absent) unless `ok`.
    pub(crate) fn check(&mut self, key: &'static str, ok: bool, msg: &str) {
        if ok || self.c.failed() {
            return;
        }
        match self.node {
            Some(n) => match n.get(key) {
                Some(ch) => self.c.key(key, |c| c.fail(ch, msg)),
                None => self.c.fail(n, msg),
            },
            None => self.c.key(key, |c| c.fail_plain(msg)),
        }
    }

    /// A check on the object as a whole.
    pub(crate) fn check_all(&mut self, ok: bool, msg: &str) {
        if ok || self.c.failed() {
            return;
        }
        match self.node {
            Some(n) => self.c.fail(n, msg),
            None => self.c.fail_plain(msg),
        }
    }

    /// Ends the object: reading checks for unknown keys; writing gives the object.
    pub(crate) fn finish(self) -> Option<Value> {
        if self.c.failed() {
            return None;
        }
        match self.node {
            Some(n) => {
                let keys: Vec<&str> = n.entries().map(|(k, _)| k).collect();
                for (i, (k, v)) in n.entries().enumerate() {
                    if keys[..i].contains(&k) {
                        self.c.fail(v, format!("the key \"{k}\" is given twice"));
                        return None;
                    }
                    if !self.known.contains(&k) {
                        let known = if self.known.is_empty() {
                            "this object holds no keys".to_string()
                        } else {
                            let mut seen: Vec<&str> = Vec::new();
                            for k in &self.known {
                                if !seen.contains(k) {
                                    seen.push(k);
                                }
                            }
                            format!("known: {}", seen.join(", "))
                        };
                        self.c.fail(v, format!("unknown key \"{k}\" ({known})"));
                        return None;
                    }
                }
                Some(Value::Null)
            }
            None => Some(Value::Object(self.out)),
        }
    }
}

/// `a, b or c`.
pub(crate) fn list(keys: &[&str]) -> String {
    match keys {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// Implements [`Text`] for a struct through its field visitor `$f(&mut Obj, &mut T)`, reading from its
/// `Default`.
macro_rules! text_struct {
    ($t:ty, $f:path) => {
        impl $crate::imaging::batch::text::io::Text for $t {
            fn get(c: &mut $crate::imaging::batch::text::io::Ctx<'_>, n: $crate::data::Node<'_>) -> Option<Self> {
                let mut v = <$t>::default();
                let mut o = $crate::imaging::batch::text::io::Obj::new(c, Some(n))?;
                $f(&mut o, &mut v);
                o.finish()?;
                Some(v)
            }
            fn put(&self, c: &mut $crate::imaging::batch::text::io::Ctx<'_>) -> Option<$crate::data::Value> {
                let mut v = self.clone();
                let mut o = $crate::imaging::batch::text::io::Obj::new(c, None)?;
                $f(&mut o, &mut v);
                o.finish()
            }
            fn same(&self, o: &Self) -> bool {
                $crate::imaging::batch::text::io::same_by_value(self, o)
            }
        }
    };
}
pub(crate) use text_struct;

/// Implements [`Text`] for an enum of unit variants written as names.
macro_rules! text_names {
    ($t:ty, $what:expr, { $($v:path => $s:expr),+ $(,)? }) => {
        impl $crate::imaging::batch::text::io::Text for $t {
            fn get(c: &mut $crate::imaging::batch::text::io::Ctx<'_>, n: $crate::data::Node<'_>) -> Option<Self> {
                const NAMES: &[&str] = &[$($s),+];
                let s = $crate::imaging::batch::text::io::name(c, n, $what, NAMES)?;
                match s {
                    $($s => Some($v),)+
                    _ => None,
                }
            }
            fn put(&self, _c: &mut $crate::imaging::batch::text::io::Ctx<'_>) -> Option<$crate::data::Value> {
                let s = match self {
                    $($v => $s,)+
                };
                Some($crate::data::Value::String(s.to_string()))
            }
            fn same(&self, o: &Self) -> bool {
                self == o
            }
        }
    };
}
pub(crate) use text_names;

/// Reads a name that must be one of `names`.
pub(crate) fn name<'n>(c: &mut Ctx<'_>, n: Node<'n>, what: &str, names: &[&str]) -> Option<&'n str> {
    let Some(s) = n.as_str() else {
        c.expected(n, &format!("{what} name ({})", list(names)));
        return None;
    };
    if names.contains(&s) {
        Some(s)
    } else {
        c.fail(n, format!("unknown {what} \"{s}\" (expected {})", list(names)));
        None
    }
}

/// An enum written as a name (variants without data) or a one-key object (variants with data): the name and,
/// for an object, its value.
pub(crate) fn variant<'n>(
    c: &mut Ctx<'_>,
    n: Node<'n>,
    what: &str,
    units: &[&str],
    datas: &[&str],
) -> Option<(&'n str, Option<Node<'n>>)> {
    let all: Vec<&str> = units.iter().chain(datas).copied().collect();
    match n.kind() {
        Kind::String if !units.is_empty() => {
            let s = n.as_str().unwrap_or("");
            if units.contains(&s) {
                return Some((s, None));
            }
            if datas.contains(&s) {
                c.fail(n, format!("{what} \"{s}\" is written as an object: {{\"{s}\": ...}}"));
            } else {
                c.fail(n, format!("unknown {what} \"{s}\" (expected {})", list(&all)));
            }
            None
        }
        Kind::Object if !datas.is_empty() => {
            if n.len() != 1 {
                c.fail(n, format!("expected {what} as an object with one key, found {} keys", n.len()));
                return None;
            }
            let k = n.key_at(0).unwrap_or("");
            let v = n.at(0)?;
            if datas.contains(&k) {
                return Some((k, Some(v)));
            }
            if units.contains(&k) {
                c.fail(n, format!("{what} \"{k}\" is written as a name: \"{k}\""));
            } else {
                c.fail(n, format!("unknown {what} \"{k}\" (expected {})", list(&all)));
            }
            None
        }
        _ => {
            let shape = match (units.is_empty(), datas.is_empty()) {
                (false, true) => "a name",
                (true, false) => "an object with one key",
                _ => "a name or an object with one key",
            };
            c.expected(n, &format!("{what} ({shape}: {})", list(&all)));
            None
        }
    }
}

/// Reads the payload of a data variant `k` as `T`.
pub(crate) fn payload<T: Text>(c: &mut Ctx<'_>, k: &str, n: Option<Node<'_>>) -> Option<T> {
    let n = n?;
    c.key(k, |c| T::get(c, n))
}

/// Writes a data variant.
pub(crate) fn one(k: &str, v: Value) -> Value {
    Value::Object(vec![(k.to_string(), v)])
}

/// Writes a data variant from a value.
pub(crate) fn put_one<T: Text>(c: &mut Ctx<'_>, k: &str, v: &T) -> Option<Value> {
    let x = c.key(k, |c| v.put(c))?;
    Some(one(k, x))
}

/// Exact equality through the written form (floats by their bits).
pub(crate) fn same_by_value<T: Text>(a: &T, b: &T) -> bool {
    let w = || Ctx::new(Dir::Write(WriteEnv { base: PathBuf::new(), sources: None }));
    match (a.put(&mut w()), b.put(&mut w())) {
        (Some(x), Some(y)) => same_value(&x, &y),
        _ => false,
    }
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_value(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|((k, p), (l, q))| k == l && same_value(p, q))
        }
        _ => a == b,
    }
}

impl Text for bool {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<bool> {
        let b = n.as_bool();
        if b.is_none() {
            c.expected(n, "true or false");
        }
        b
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::Bool(*self))
    }
    fn same(&self, o: &bool) -> bool {
        self == o
    }
}

/// A whole number in `lo..=hi`.
fn whole(c: &mut Ctx<'_>, n: Node<'_>, lo: i128, hi: i128) -> Option<i128> {
    let v = match n.kind() {
        Kind::Int => n.as_i64().map(|v| v as i128),
        Kind::BigNum => n.as_bignum().and_then(|t| t.parse::<i128>().ok()),
        Kind::Float => {
            // a float that is a whole number is not accepted: integers are written without a point
            c.expected(n, &format!("a whole number from {lo} to {hi}"));
            return None;
        }
        _ => None,
    };
    match v {
        Some(v) if (lo..=hi).contains(&v) => Some(v),
        Some(_) | None if matches!(n.kind(), Kind::Int | Kind::BigNum) => {
            let shown = n.as_i64().map(|v| v.to_string()).or(n.as_bignum().map(str::to_string)).unwrap_or_default();
            c.fail(n, format!("expected a whole number from {lo} to {hi}, found {shown}"));
            None
        }
        _ => {
            c.expected(n, &format!("a whole number from {lo} to {hi}"));
            None
        }
    }
}

macro_rules! text_int {
    ($($t:ty),*) => {$(
        impl Text for $t {
            fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<$t> {
                whole(c, n, <$t>::MIN as i128, <$t>::MAX as i128).map(|v| v as $t)
            }
            fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
                Some(match i64::try_from(*self) {
                    Ok(v) => Value::Int(v),
                    Err(_) => Value::BigNum(self.to_string()),
                })
            }
            fn same(&self, o: &$t) -> bool {
                self == o
            }
        }
    )*};
}
text_int!(u8, u16, u32, u64, i32, i64, usize);

impl Text for f64 {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<f64> {
        match n.kind() {
            Kind::Int | Kind::Float | Kind::BigNum => {}
            _ => {
                c.expected(n, "a number");
                return None;
            }
        }
        match n.as_f64() {
            Some(v) if v.is_finite() => Some(v),
            _ => {
                c.fail(n, "expected a finite number");
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if !self.is_finite() {
            c.fail_plain(format!("{self} is not a finite number"));
            return None;
        }
        Some(Value::Float(*self))
    }
    fn same(&self, o: &f64) -> bool {
        self.to_bits() == o.to_bits()
    }
}

impl Text for f32 {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<f32> {
        let v = f64::get(c, n)?;
        let f = v as f32;
        if !f.is_finite() {
            c.fail(n, "out of range for a 32-bit float");
            return None;
        }
        Some(f)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if !self.is_finite() {
            c.fail_plain(format!("{self} is not a finite number"));
            return None;
        }
        // the shortest decimal that reads back as this f32, as an f64
        let v: f64 = format!("{self}").parse().unwrap_or(*self as f64);
        // guard against double rounding (decimal to f64 to f32): fall back to the f32's exact value
        let v = if (v as f32).to_bits() == self.to_bits() { v } else { *self as f64 };
        Some(Value::Float(v))
    }
    fn same(&self, o: &f32) -> bool {
        self.to_bits() == o.to_bits()
    }
}

impl Text for String {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<String> {
        let s = n.as_str().map(str::to_string);
        if s.is_none() {
            c.expected(n, "a string");
        }
        s
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::String(self.clone()))
    }
    fn same(&self, o: &String) -> bool {
        self == o
    }
}

impl Text for PathBuf {
    /// A path, joined to the base folder when relative.
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<PathBuf> {
        let s = String::get(c, n)?;
        if s.is_empty() {
            c.fail(n, "a path is not empty");
            return None;
        }
        if s.contains('\0') {
            c.fail(n, "a path holds no NUL");
            return None;
        }
        let base = c.read_env().map(|r| r.base.clone()).unwrap_or_default();
        Some(base.join(s))
    }
    /// A path, relative to the base folder when both are absolute or both relative.
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let base = c.write_env().map(|w| w.base.clone()).unwrap_or_default();
        let rel = relative(self, &base);
        let p = rel.as_deref().unwrap_or(self.as_path());
        match p.to_str() {
            Some(s) if !s.is_empty() => Some(Value::String(s.to_string())),
            Some(_) => {
                c.fail_plain("a path is not empty");
                None
            }
            None => {
                c.fail_plain(format!("the path {} is not UTF-8", p.display()));
                None
            }
        }
    }
    fn same(&self, o: &PathBuf) -> bool {
        self == o
    }
}

/// `path` relative to `base`, by their parts alone (no file system): `None` for an empty base, a base with `..`
/// in it, or one absolute and one relative (or on different drives). Its parts are joined with `/` on Windows too (which
/// reads it as well as its own `\`), so a file written there finds its pictures on every system.
pub(crate) fn relative(path: &Path, base: &Path) -> Option<PathBuf> {
    use std::path::Component;
    if base.as_os_str().is_empty() || path.is_absolute() != base.is_absolute() {
        return None;
    }
    let keep = |c: &Component<'_>| !matches!(c, Component::CurDir);
    let p: Vec<Component<'_>> = path.components().filter(keep).collect();
    let b: Vec<Component<'_>> = base.components().filter(keep).collect();
    if b.iter().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let n = p.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let rooted =
        |c: &[Component<'_>]| c.iter().filter(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).count();
    if n < rooted(&b) || n < rooted(&p) {
        return None;
    }
    let up = b[n..].iter().map(|_| std::ffi::OsStr::new(".."));
    let mut out = std::ffi::OsString::new();
    for part in up.chain(p[n..].iter().map(|c| c.as_os_str())) {
        if !out.is_empty() {
            out.push("/");
        }
        out.push(part);
    }
    if out.is_empty() {
        out.push(".");
    }
    Some(out.into())
}

impl<T: Text, const N: usize> Text for [T; N] {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<[T; N]> {
        if n.kind() != Kind::Array || n.len() != N {
            c.expected(n, &format!("an array of {N}"));
            return None;
        }
        let mut v = Vec::with_capacity(N);
        for (i, x) in n.items().enumerate() {
            v.push(c.index(i, |c| T::get(c, x))?);
        }
        v.try_into().ok()
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut v = Vec::with_capacity(N);
        for (i, x) in self.iter().enumerate() {
            v.push(c.index(i, |c| x.put(c))?);
        }
        Some(Value::Array(v))
    }
    fn same(&self, o: &[T; N]) -> bool {
        self.iter().zip(o).all(|(a, b)| a.same(b))
    }
}

impl<T: Text> Text for Vec<T> {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Vec<T>> {
        if n.kind() != Kind::Array {
            c.expected(n, "an array");
            return None;
        }
        let mut v = Vec::with_capacity(n.len());
        for (i, x) in n.items().enumerate() {
            v.push(c.index(i, |c| T::get(c, x))?);
        }
        Some(v)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut v = Vec::with_capacity(self.len());
        for (i, x) in self.iter().enumerate() {
            v.push(c.index(i, |c| x.put(c))?);
        }
        Some(Value::Array(v))
    }
    fn same(&self, o: &Vec<T>) -> bool {
        self.len() == o.len() && self.iter().zip(o).all(|(a, b)| a.same(b))
    }
}

/// Pairs are arrays of two.
impl<A: Text, B: Text> Text for (A, B) {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<(A, B)> {
        if n.kind() != Kind::Array || n.len() != 2 {
            c.expected(n, "an array of 2");
            return None;
        }
        let a = c.index(0, |c| A::get(c, n.at(0)?))?;
        let b = c.index(1, |c| B::get(c, n.at(1)?))?;
        Some((a, b))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let a = c.index(0, |c| self.0.put(c))?;
        let b = c.index(1, |c| self.1.put(c))?;
        Some(Value::Array(vec![a, b]))
    }
    fn same(&self, o: &(A, B)) -> bool {
        self.0.same(&o.0) && self.1.same(&o.1)
    }
}

/// A picture held by a step, written as the path it was read from ([`Sources`]).
#[derive(Clone, Debug)]
pub(crate) struct Picture(pub(crate) Raster);

impl Text for Picture {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Picture> {
        let path = PathBuf::get(c, n)?;
        let shown = n.as_str().unwrap_or("").to_string();
        let env = c.read_env()?;
        if let Some(r) = env.sources.image_of(&path) {
            return Some(Picture(r.clone()));
        }
        let bytes = match read_limited(env.files, &path, env.open.max_file_bytes) {
            Ok(b) => b,
            Err(m) => {
                c.fail(n, format!("could not read {shown}: {m}"));
                return None;
            }
        };
        let open = env.open;
        match crate::imaging::decode(&bytes, &open) {
            Ok(o) => {
                let env = c.read_env()?;
                env.sources.image(path, &o.raster);
                Some(Picture(o.raster))
            }
            Err(e) => {
                c.fail(n, format!("could not read {shown}: {}", e.message));
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let found = c.write_env().and_then(|w| w.sources).and_then(|s| s.image_path(&self.0)).map(Path::to_path_buf);
        match found {
            Some(p) => p.put(c),
            None => {
                c.fail_plain("this image was not read from a file (record its path in Pipeline::sources)");
                None
            }
        }
    }
    fn same(&self, o: &Picture) -> bool {
        self.0 == o.0
    }
}

/// Bytes held by a step (an ICC profile), written as the path they were read from.
#[derive(Clone, Debug)]
pub(crate) struct FileBytes(pub(crate) Vec<u8>);

impl Text for FileBytes {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<FileBytes> {
        let path = PathBuf::get(c, n)?;
        let shown = n.as_str().unwrap_or("").to_string();
        let env = c.read_env()?;
        if let Some(b) = env.sources.bytes_of(&path) {
            return Some(FileBytes(b.to_vec()));
        }
        match read_limited(env.files, &path, env.open.limits.max_metadata) {
            Ok(b) => {
                env.sources.bytes(path, &b);
                Some(FileBytes(b))
            }
            Err(m) => {
                c.fail(n, format!("could not read {shown}: {m}"));
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let found = c.write_env().and_then(|w| w.sources).and_then(|s| s.bytes_path(&self.0)).map(Path::to_path_buf);
        match found {
            Some(p) => p.put(c),
            None => {
                c.fail_plain("these bytes were not read from a file (record their path in Pipeline::sources)");
                None
            }
        }
    }
    fn same(&self, o: &FileBytes) -> bool {
        self.0 == o.0
    }
}

/// Reads a file through `files`, refusing one larger than `max` bytes.
fn read_limited(files: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let b = files(path).map_err(|e| e.to_string())?;
    if b.len() as u64 > max {
        return Err(format!("it is larger than the limit of {max} bytes"));
    }
    Ok(b)
}
