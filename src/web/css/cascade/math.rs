//! Numbers with units, and the functions that work with them: `calc()`, `min()`, `round()` and the rest of CSS Values 4.

use super::super::parse::{Component, ComponentKind};
use super::super::token::{Bracket, Token};
use std::fmt::Write;

/// How deeply brackets and functions may nest in one expression.
const DEEPEST: usize = 64;

/// What a number counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    /// Nothing: a plain number.
    One,
    Px,
    Percent,
    Deg,
    /// Dots for each `px`.
    Dppx,
    Em,
    Ex,
    Ch,
    Cap,
    Ic,
    Lh,
    Rem,
    Rex,
    Rch,
    Rcap,
    Ric,
    Rlh,
    Vw,
    Vh,
    Vi,
    Vb,
    Vmin,
    Vmax,
    /// The product of lengths and the like, which only a division makes useful.
    Odd,
}

/// What an expression is, as powers of a length, an angle, a resolution and a percentage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Type {
    length: i32,
    angle: i32,
    dots: i32,
    percent: i32,
}

impl Type {
    pub(super) const NUMBER: Type = Type { length: 0, angle: 0, dots: 0, percent: 0 };
    pub(super) const LENGTH: Type = Type { length: 1, ..Type::NUMBER };
    pub(super) const ANGLE: Type = Type { angle: 1, ..Type::NUMBER };
    pub(super) const DOTS: Type = Type { dots: 1, ..Type::NUMBER };
    pub(super) const PERCENT: Type = Type { percent: 1, ..Type::NUMBER };

    fn times(self, o: Type, sign: i32) -> Type {
        let add = |a: i32, b: i32| a.saturating_add(b.saturating_mul(sign));
        Type {
            length: add(self.length, o.length),
            angle: add(self.angle, o.angle),
            dots: add(self.dots, o.dots),
            percent: add(self.percent, o.percent),
        }
    }

    fn unit(self) -> Unit {
        match self {
            Type::NUMBER => Unit::One,
            Type::LENGTH => Unit::Px,
            Type::ANGLE => Unit::Deg,
            Type::DOTS => Unit::Dppx,
            Type::PERCENT => Unit::Percent,
            _ => Unit::Odd,
        }
    }
}

/// How percentages count where an expression is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Percents {
    /// There can be none.
    No,
    /// They are lengths, of something that is known later.
    Lengths,
    /// They are a type of their own.
    Own,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Function {
    Min,
    Max,
    Clamp,
    Nearest,
    Up,
    Down,
    ToZero,
    Mod,
    Rem,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Pow,
    Sqrt,
    Hypot,
    Log,
    Exp,
    Abs,
    Sign,
}

const FUNCTIONS: &[(&str, Function)] = &[
    ("min", Function::Min),
    ("max", Function::Max),
    ("clamp", Function::Clamp),
    ("round", Function::Nearest),
    ("mod", Function::Mod),
    ("rem", Function::Rem),
    ("sin", Function::Sin),
    ("cos", Function::Cos),
    ("tan", Function::Tan),
    ("asin", Function::Asin),
    ("acos", Function::Acos),
    ("atan", Function::Atan),
    ("atan2", Function::Atan2),
    ("pow", Function::Pow),
    ("sqrt", Function::Sqrt),
    ("hypot", Function::Hypot),
    ("log", Function::Log),
    ("exp", Function::Exp),
    ("abs", Function::Abs),
    ("sign", Function::Sign),
];

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Math {
    Is(f64, Unit),
    Sum(Vec<Math>),
    Times(Box<Math>, Box<Math>),
    /// One divided by it.
    Inverse(Box<Math>),
    Call(Function, Vec<Math>),
}

/// How many `px` the relative lengths are.
#[derive(Clone, Copy, Debug)]
pub(super) struct Units {
    pub(super) em: f64,
    pub(super) lh: f64,
    pub(super) rem: f64,
    pub(super) rlh: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    /// Whether lines go down the page, as in upright Japanese.
    pub(super) vertical: bool,
}

impl Units {
    /// What `v` of a unit is in its type's own unit: `px`, `deg`, `dppx`, or as it is.
    pub(super) fn of(&self, v: f64, unit: Unit) -> f64 {
        v * match unit {
            Unit::One | Unit::Px | Unit::Percent | Unit::Deg | Unit::Dppx | Unit::Odd => 1.0,
            Unit::Em | Unit::Ic | Unit::Cap => self.em,
            // (what the standard says to take where the font's own cannot be known)
            Unit::Ex | Unit::Ch => self.em / 2.0,
            Unit::Lh => self.lh,
            Unit::Rem | Unit::Ric | Unit::Rcap => self.rem,
            Unit::Rex | Unit::Rch => self.rem / 2.0,
            Unit::Rlh => self.rlh,
            Unit::Vw => self.width / 100.0,
            Unit::Vh => self.height / 100.0,
            Unit::Vi => (if self.vertical { self.height } else { self.width }) / 100.0,
            Unit::Vb => (if self.vertical { self.width } else { self.height }) / 100.0,
            Unit::Vmin => self.width.min(self.height) / 100.0,
            Unit::Vmax => self.width.max(self.height) / 100.0,
        }
    }
}

/// A dimension's unit by its name, and what the number is to be multiplied by.
fn unit(name: &str) -> Option<(f64, Unit)> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "px" => (1.0, Unit::Px),
        "cm" => (96.0 / 2.54, Unit::Px),
        "mm" => (96.0 / 25.4, Unit::Px),
        "q" => (96.0 / 101.6, Unit::Px),
        "in" => (96.0, Unit::Px),
        "pc" => (16.0, Unit::Px),
        "pt" => (96.0 / 72.0, Unit::Px),
        "em" => (1.0, Unit::Em),
        "ex" => (1.0, Unit::Ex),
        "ch" => (1.0, Unit::Ch),
        "cap" => (1.0, Unit::Cap),
        "ic" => (1.0, Unit::Ic),
        "lh" => (1.0, Unit::Lh),
        "rem" => (1.0, Unit::Rem),
        "rex" => (1.0, Unit::Rex),
        "rch" => (1.0, Unit::Rch),
        "rcap" => (1.0, Unit::Rcap),
        "ric" => (1.0, Unit::Ric),
        "rlh" => (1.0, Unit::Rlh),
        "vw" | "svw" | "lvw" | "dvw" => (1.0, Unit::Vw),
        "vh" | "svh" | "lvh" | "dvh" => (1.0, Unit::Vh),
        "vi" | "svi" | "lvi" | "dvi" => (1.0, Unit::Vi),
        "vb" | "svb" | "lvb" | "dvb" => (1.0, Unit::Vb),
        "vmin" | "svmin" | "lvmin" | "dvmin" => (1.0, Unit::Vmin),
        "vmax" | "svmax" | "lvmax" | "dvmax" => (1.0, Unit::Vmax),
        "deg" => (1.0, Unit::Deg),
        "grad" => (0.9, Unit::Deg),
        "rad" => (180.0 / std::f64::consts::PI, Unit::Deg),
        "turn" => (360.0, Unit::Deg),
        "dppx" | "x" => (1.0, Unit::Dppx),
        "dpi" => (1.0 / 96.0, Unit::Dppx),
        "dpcm" => (2.54 / 96.0, Unit::Dppx),
        _ => return None,
    })
}

impl Math {
    /// Reads one component that is a number, a dimension, a percentage or a function of them. A plain `0` is only a number.
    pub(super) fn read(c: &Component, percents: Percents) -> Option<(Math, Type)> {
        Math::one(c, percents, 0).filter(|(_, t)| t.unit() != Unit::Odd)
    }

    fn one(c: &Component, percents: Percents, depth: usize) -> Option<(Math, Type)> {
        match &c.kind {
            ComponentKind::Token(Token::Number(n)) => Some((Math::Is(n.value(), Unit::One), Type::NUMBER)),
            ComponentKind::Token(Token::Percentage(n)) => {
                let t = match percents {
                    Percents::No => return None,
                    Percents::Lengths => Type::LENGTH,
                    Percents::Own => Type::PERCENT,
                };
                Some((Math::Is(n.value(), Unit::Percent), t))
            }
            ComponentKind::Token(Token::Dimension { number, unit: name }) => {
                let (factor, unit) = unit(name)?;
                let t = match unit {
                    Unit::Deg => Type::ANGLE,
                    Unit::Dppx => Type::DOTS,
                    _ => Type::LENGTH,
                };
                Some((Math::Is(number.value() * factor, unit), t))
            }
            ComponentKind::Function { name, args } if depth < DEEPEST => {
                if name.eq_ignore_ascii_case("calc") || name.eq_ignore_ascii_case("-webkit-calc") {
                    return Math::sum(args, percents, depth + 1);
                }
                let f = FUNCTIONS.iter().find(|f| f.0.eq_ignore_ascii_case(name))?.1;
                Math::call(f, args, percents, depth + 1)
            }
            _ => None,
        }
    }

    /// `a + b - c`, with spaces around the signs.
    fn sum(list: &[Component], percents: Percents, depth: usize) -> Option<(Math, Type)> {
        let mut parts: Vec<Math> = Vec::new();
        let mut of: Option<Type> = None;
        let (mut from, mut minus) = (0, false);
        for i in 0..=list.len() {
            let sign = match list.get(i) {
                Some(c) => match c.kind {
                    ComponentKind::Token(Token::Delim(d @ ('+' | '-'))) => Some(d == '-'),
                    _ => continue,
                },
                None => None,
            };
            if sign.is_some() {
                let space = |j: Option<usize>| j.and_then(|j| list.get(j)).is_some_and(Component::is_whitespace);
                if !space(i.checked_sub(1)) || !space(Some(i + 1)) {
                    return None;
                }
            }
            let (m, t) = Math::product(list.get(from..i)?, percents, depth)?;
            if of.is_some_and(|of| of != t) {
                return None;
            }
            of = Some(t);
            parts.push(if minus { Math::Times(Box::new(Math::Is(-1.0, Unit::One)), Box::new(m)) } else { m });
            (from, minus) = (i + 1, sign == Some(true));
        }
        let of = of?;
        Some((if parts.len() == 1 { parts.pop()? } else { Math::Sum(parts) }, of))
    }

    /// `a * b / c`.
    fn product(list: &[Component], percents: Percents, depth: usize) -> Option<(Math, Type)> {
        let mut done: Option<(Math, Type)> = None;
        let mut divide = false;
        let mut want = true;
        for c in list.iter().filter(|c| !c.is_whitespace()) {
            if !want {
                divide = match c.kind {
                    ComponentKind::Token(Token::Delim('*')) => false,
                    ComponentKind::Token(Token::Delim('/')) => true,
                    _ => return None,
                };
                want = true;
                continue;
            }
            want = false;
            let (m, t) = match &c.kind {
                ComponentKind::Block { bracket: Bracket::Round, items } if depth < DEEPEST => {
                    Math::sum(items, percents, depth + 1)?
                }
                ComponentKind::Token(Token::Ident(name)) => {
                    let v = match name.to_ascii_lowercase().as_str() {
                        "e" => std::f64::consts::E,
                        "pi" => std::f64::consts::PI,
                        "infinity" => f64::INFINITY,
                        "-infinity" => f64::NEG_INFINITY,
                        "nan" => f64::NAN,
                        _ => return None,
                    };
                    (Math::Is(v, Unit::One), Type::NUMBER)
                }
                _ => Math::one(c, percents, depth)?,
            };
            done = Some(match done {
                None => (m, t),
                Some((before, bt)) => {
                    let m = if divide { Math::Inverse(Box::new(m)) } else { m };
                    (Math::Times(Box::new(before), Box::new(m)), bt.times(t, if divide { -1 } else { 1 }))
                }
            });
        }
        done.filter(|_| !want)
    }

    fn call(f: Function, list: &[Component], percents: Percents, depth: usize) -> Option<(Math, Type)> {
        let mut parts: Vec<&[Component]> = list.split(|c| c.is(&Token::Comma)).collect();
        let mut f = f;
        let word = |part: &[Component]| {
            let mut own = part.iter().filter(|c| !c.is_whitespace());
            let first = own.next().and_then(Component::ident).map(str::to_ascii_lowercase);
            first.filter(|_| own.next().is_none())
        };
        if f == Function::Nearest {
            let how = parts.first().and_then(|p| word(p));
            let named = match how.as_deref() {
                Some("nearest") => Some(Function::Nearest),
                Some("up") => Some(Function::Up),
                Some("down") => Some(Function::Down),
                Some("to-zero") => Some(Function::ToZero),
                _ => None,
            };
            if let Some(named) = named {
                f = named;
                parts.remove(0);
            }
        }
        let mut args = Vec::with_capacity(parts.len());
        let mut types: Vec<Type> = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            // (`none` is no limit)
            if f == Function::Clamp && i != 1 && word(part).as_deref() == Some("none") {
                args.push(Math::Is(if i == 0 { f64::NEG_INFINITY } else { f64::INFINITY }, Unit::Odd));
                continue;
            }
            let (m, t) = Math::sum(part, percents, depth)?;
            args.push(m);
            types.push(t);
        }
        let first = *types.first()?;
        if types.iter().any(|t| *t != first) {
            return None;
        }
        let number = first == Type::NUMBER;
        let count = args.len();
        let of = match f {
            Function::Min | Function::Max | Function::Hypot => first,
            Function::Clamp if count == 3 => first,
            Function::Nearest | Function::Up | Function::Down | Function::ToZero if count == 2 => first,
            Function::Nearest | Function::Up | Function::Down | Function::ToZero if count == 1 && number => {
                args.push(Math::Is(1.0, Unit::One));
                first
            }
            Function::Mod | Function::Rem if count == 2 => first,
            Function::Sin | Function::Cos | Function::Tan if count == 1 && (number || first == Type::ANGLE) => {
                if number {
                    let turn = Math::Is(180.0 / std::f64::consts::PI, Unit::One);
                    args = vec![Math::Times(Box::new(args.pop()?), Box::new(turn))];
                }
                Type::NUMBER
            }
            Function::Asin | Function::Acos | Function::Atan if count == 1 && number => Type::ANGLE,
            Function::Atan2 if count == 2 => Type::ANGLE,
            Function::Pow if count == 2 && number => first,
            Function::Sqrt | Function::Exp if count == 1 && number => first,
            Function::Log if (count == 1 || count == 2) && number => first,
            Function::Abs if count == 1 => first,
            Function::Sign if count == 1 => Type::NUMBER,
            _ => return None,
        };
        Some((Math::Call(f, args), of))
    }

    /// Whether a percentage is in it.
    pub(super) fn has_percent(&self) -> bool {
        match self {
            Math::Is(_, u) => *u == Unit::Percent,
            Math::Sum(l) | Math::Call(_, l) => l.iter().any(Math::has_percent),
            Math::Times(a, b) => a.has_percent() || b.has_percent(),
            Math::Inverse(a) => a.has_percent(),
        }
    }

    /// Its value, where a hundred percent is `whole`.
    pub(super) fn value(&self, units: &Units, whole: f64) -> f64 {
        let v = |m: &Math| m.value(units, whole);
        match self {
            Math::Is(n, Unit::Percent) => n * whole / 100.0,
            Math::Is(n, u) => units.of(*n, *u),
            Math::Sum(l) => l.iter().map(v).sum(),
            Math::Times(a, b) => v(a) * v(b),
            Math::Inverse(a) => 1.0 / v(a),
            Math::Call(f, l) => apply(*f, &l.iter().map(v).collect::<Vec<_>>()),
        }
    }

    /// The same with all but percentages worked out, given what it is.
    pub(super) fn compute(&self, units: &Units, of: Type) -> Math {
        if !self.has_percent() {
            return Math::Is(self.value(units, 0.0), of.unit());
        }
        match self {
            Math::Is(..) => self.clone(),
            Math::Sum(l) => {
                let mut rest = Vec::new();
                let (mut percent, mut px) = (None, None);
                let mut stack: Vec<Math> = l.iter().rev().map(|m| m.compute(units, of)).collect();
                while let Some(m) = stack.pop() {
                    match m {
                        Math::Is(v, Unit::Percent) => *percent.get_or_insert(0.0) += v,
                        Math::Is(v, _) => *px.get_or_insert(0.0) += v,
                        Math::Sum(l) => stack.extend(l.into_iter().rev()),
                        m => rest.push(m),
                    }
                }
                let mut all: Vec<Math> = percent.map(|v| Math::Is(v, Unit::Percent)).into_iter().collect();
                all.extend(px.map(|v| Math::Is(v, of.unit())));
                all.extend(rest);
                match all.len() {
                    1 => all.swap_remove(0),
                    _ => Math::Sum(all),
                }
            }
            Math::Times(a, b) => {
                // (one side of it is a number in all but odd cases)
                let (by, of_it) = match (a.has_percent(), b.has_percent()) {
                    (true, false) => (b, a),
                    (false, true) => (a, b),
                    _ => {
                        return Math::Times(
                            Box::new(a.compute(units, Type { length: 9, ..of })),
                            Box::new(b.compute(units, Type { length: 9, ..of })),
                        )
                    }
                };
                let n = by.value(units, 0.0);
                match of_it.compute(units, of) {
                    Math::Is(v, u) => Math::Is(v * n, u),
                    Math::Sum(l) if l.iter().all(|m| matches!(m, Math::Is(..))) => Math::Sum(
                        l.into_iter().map(|m| if let Math::Is(v, u) = m { Math::Is(v * n, u) } else { m }).collect(),
                    ),
                    m => Math::Times(Box::new(Math::Is(n, Unit::One)), Box::new(m)),
                }
            }
            Math::Inverse(a) => Math::Inverse(Box::new(a.compute(units, Type { length: 9, ..of }))),
            Math::Call(f, l) => Math::Call(*f, l.iter().map(|m| m.compute(units, of)).collect()),
        }
    }

    /// Writes a computed expression.
    pub(super) fn write(&self, out: &mut String) {
        match self {
            Math::Is(v, u) => write_value(*v, *u, out),
            Math::Call(f, list) => {
                let name = FUNCTIONS.iter().find(|x| x.1 == *f).map_or("round", |x| x.0);
                let _ = write!(out, "{name}(");
                match f {
                    Function::Up => out.push_str("up, "),
                    Function::Down => out.push_str("down, "),
                    Function::ToZero => out.push_str("to-zero, "),
                    _ => {}
                }
                for (i, m) in list.iter().enumerate() {
                    out.push_str(if i > 0 { ", " } else { "" });
                    match m {
                        Math::Is(v, _) if *f == Function::Clamp && i != 1 && v.is_infinite() => out.push_str("none"),
                        m => m.write_in(out),
                    }
                }
                out.push(')');
            }
            _ => {
                out.push_str("calc(");
                self.write_in(out);
                out.push(')');
            }
        }
    }

    fn write_in(&self, out: &mut String) {
        match self {
            Math::Sum(l) => {
                for (i, m) in l.iter().enumerate() {
                    match m {
                        Math::Is(v, u) if i > 0 && *v < 0.0 => {
                            out.push_str(" - ");
                            write_value(-v, *u, out);
                            continue;
                        }
                        _ if i > 0 => out.push_str(" + "),
                        _ => {}
                    }
                    m.write_in(out);
                }
            }
            Math::Times(a, b) => {
                a.write_part(out);
                match &**b {
                    Math::Inverse(b) => {
                        out.push_str(" / ");
                        b.write_part(out);
                    }
                    b => {
                        out.push_str(" * ");
                        b.write_part(out);
                    }
                }
            }
            Math::Inverse(a) => {
                out.push_str("1 / ");
                a.write_part(out);
            }
            m => m.write(out),
        }
    }

    fn write_part(&self, out: &mut String) {
        if matches!(self, Math::Is(..) | Math::Call(..)) {
            return self.write(out);
        }
        out.push('(');
        self.write_in(out);
        out.push(')');
    }
}

fn write_value(v: f64, unit: Unit, out: &mut String) {
    write_number(v, out);
    out.push_str(match unit {
        Unit::Percent => "%",
        Unit::Px => "px",
        Unit::Deg => "deg",
        Unit::Dppx => "dppx",
        _ => "",
    });
}

/// A number with six places at most.
pub(super) fn write_number(v: f64, out: &mut String) {
    let from = out.len();
    let _ = write!(out, "{v:.6}");
    if out[from..].contains('.') {
        let len = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(len);
    }
    if &out[from..] == "-0" {
        out.remove(from);
    }
}

/// What the end of an expression makes of its value: `NaN` is 0, and nothing is infinite.
pub(super) fn finite(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-33_554_432.0, 33_554_432.0)
    }
}

fn apply(f: Function, args: &[f64]) -> f64 {
    let a = args.first().copied().unwrap_or(f64::NAN);
    let b = args.get(1).copied().unwrap_or(f64::NAN);
    let nan = args.iter().any(|v| v.is_nan());
    // Between which multiples of `b` it is.
    let multiples = || {
        let low = (a / b.abs()).floor() * b.abs();
        (low, if low == a { a } else { low + b.abs() })
    };
    match f {
        _ if nan && !matches!(f, Function::Log) => f64::NAN,
        Function::Min => args.iter().copied().fold(f64::INFINITY, f64::min),
        Function::Max => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        Function::Clamp => b.min(args.get(2).copied().unwrap_or(f64::NAN)).max(a),
        Function::Nearest | Function::Up | Function::Down | Function::ToZero => {
            if b == 0.0 || a.is_infinite() && b.is_infinite() {
                return f64::NAN;
            }
            if a.is_infinite() {
                return a;
            }
            if b.is_infinite() {
                return match f {
                    Function::Up if a > 0.0 => f64::INFINITY,
                    Function::Down if a < 0.0 => f64::NEG_INFINITY,
                    _ => 0.0,
                };
            }
            let (low, high) = multiples();
            match f {
                Function::Up => high,
                Function::Down => low,
                Function::ToZero => {
                    if low.abs() < high.abs() {
                        low
                    } else {
                        high
                    }
                }
                _ => {
                    if a - low < high - a {
                        low
                    } else {
                        high
                    }
                }
            }
        }
        Function::Mod => {
            if b.is_infinite() && a.is_finite() {
                return if a == 0.0 || (a < 0.0) == (b < 0.0) { a } else { f64::NAN };
            }
            a - b * (a / b).floor()
        }
        Function::Rem => a % b,
        Function::Sin => a.to_radians().sin(),
        Function::Cos => a.to_radians().cos(),
        Function::Tan => a.to_radians().tan(),
        Function::Asin => a.asin().to_degrees(),
        Function::Acos => a.acos().to_degrees(),
        Function::Atan => a.atan().to_degrees(),
        Function::Atan2 => a.atan2(b).to_degrees(),
        Function::Pow => a.powf(b),
        Function::Sqrt => a.sqrt(),
        Function::Hypot => args.iter().map(|v| v * v).sum::<f64>().sqrt(),
        Function::Log if args.len() > 1 => a.ln() / b.ln(),
        Function::Log => a.ln(),
        Function::Exp => a.exp(),
        Function::Abs => a.abs(),
        Function::Sign => {
            if a == 0.0 {
                a
            } else {
                a.signum()
            }
        }
    }
}
