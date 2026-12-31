//! Colours: CSS Color 4, and `color-mix()` and `light-dark()` of Color 5.

use super::super::parse::{Component, ComponentKind};
use super::super::token::Token;
use super::math::{write_number, Math, Percents, Type, Units};
use std::fmt::Write;
use std::sync::Arc;

/// How deeply colours may be in colours.
const DEEPEST: usize = 16;

/// What a colour's three numbers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Space {
    /// The old kind, sRGB written as `rgb()`: named, `#` and `hsl()` colours too.
    Rgb,
    Srgb,
    SrgbLinear,
    P3,
    P3Linear,
    A98,
    ProPhoto,
    Rec2020,
    Xyz50,
    Xyz65,
    Lab,
    Lch,
    Oklab,
    Oklch,
    Hsl,
    Hwb,
}

const SPACES: &[(&str, Space)] = &[
    ("srgb", Space::Srgb),
    ("srgb-linear", Space::SrgbLinear),
    ("display-p3", Space::P3),
    ("display-p3-linear", Space::P3Linear),
    ("a98-rgb", Space::A98),
    ("prophoto-rgb", Space::ProPhoto),
    ("rec2020", Space::Rec2020),
    ("xyz-d50", Space::Xyz50),
    ("xyz-d65", Space::Xyz65),
    ("xyz", Space::Xyz65),
];

/// Those only `color-mix()` names.
const MIXING: &[(&str, Space)] = &[
    ("lab", Space::Lab),
    ("lch", Space::Lch),
    ("oklab", Space::Oklab),
    ("oklch", Space::Oklch),
    ("hsl", Space::Hsl),
    ("hwb", Space::Hwb),
];

impl Space {
    /// Which of the three is a hue.
    fn hue(self) -> Option<usize> {
        match self {
            Space::Lch | Space::Oklch => Some(2),
            Space::Hsl | Space::Hwb => Some(0),
            _ => None,
        }
    }
}

/// A colour. A number that is `none` is `NaN`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Color {
    pub(super) space: Space,
    pub(super) c: [f32; 3],
    pub(super) alpha: f32,
}

impl PartialEq for Color {
    fn eq(&self, o: &Color) -> bool {
        let same = |a: f32, b: f32| a == b || a.is_nan() && b.is_nan();
        self.space == o.space && same(self.alpha, o.alpha) && self.c.iter().zip(o.c).all(|(a, b)| same(*a, b))
    }
}

/// A colour as a style sheet has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Paint {
    Is(Color),
    /// `currentcolor`.
    Current,
    /// One of the system's, by its place in [`SYSTEM`].
    System(u8),
    LightDark(Arc<[Paint; 2]>),
    Mix(Arc<Mix>),
}

/// `color-mix()`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mix {
    space: Space,
    hue: Hue,
    parts: [(Paint, f32); 2],
    /// What the result's alpha is multiplied by.
    alpha: f32,
}

/// Which way round the circle hues are mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hue {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

/// The system's colours in the light and in the dark, as Chrome has them, sorted.
const SYSTEM: &[(&str, u32, u32)] = &[
    ("accentcolor", 0x0075ffff, 0x0075ffff),
    ("accentcolortext", 0xffffffff, 0xffffffff),
    ("activeborder", 0x000000ff, 0xffffffff),
    ("activecaption", 0xffffffff, 0x121212ff),
    ("activetext", 0xff0000ff, 0xff0000ff),
    ("appworkspace", 0xffffffff, 0x121212ff),
    ("background", 0xffffffff, 0x121212ff),
    ("buttonborder", 0x000000ff, 0xffffffff),
    ("buttonface", 0xefefefff, 0x6b6b6bff),
    ("buttonhighlight", 0xefefefff, 0x6b6b6bff),
    ("buttonshadow", 0xefefefff, 0x6b6b6bff),
    ("buttontext", 0x000000ff, 0xffffffff),
    ("canvas", 0xffffffff, 0x121212ff),
    ("canvastext", 0x000000ff, 0xffffffff),
    ("captiontext", 0x000000ff, 0xffffffff),
    ("field", 0xffffffff, 0x3b3b3bff),
    ("fieldtext", 0x000000ff, 0xffffffff),
    ("graytext", 0x808080ff, 0x808080ff),
    ("highlight", 0x0041c6cc, 0x0041c6cc),
    ("highlighttext", 0xffffffff, 0xffffffff),
    ("inactiveborder", 0x000000ff, 0xffffffff),
    ("inactivecaption", 0xffffffff, 0x121212ff),
    ("inactivecaptiontext", 0x808080ff, 0x808080ff),
    ("infobackground", 0xffffffff, 0x121212ff),
    ("infotext", 0x000000ff, 0xffffffff),
    ("linktext", 0x0000eeff, 0x9e9effff),
    ("mark", 0xffff00ff, 0xffff00ff),
    ("marktext", 0x000000ff, 0x000000ff),
    ("menu", 0xffffffff, 0x121212ff),
    ("menutext", 0x000000ff, 0xffffffff),
    ("scrollbar", 0xffffffff, 0x121212ff),
    ("selecteditem", 0x1967d2ff, 0x99c8ffff),
    ("selecteditemtext", 0xffffffff, 0x3b3b3bff),
    ("threeddarkshadow", 0x000000ff, 0xffffffff),
    ("threedface", 0xefefefff, 0x6b6b6bff),
    ("threedhighlight", 0x000000ff, 0xffffffff),
    ("threedlightshadow", 0x000000ff, 0xffffffff),
    ("threedshadow", 0x000000ff, 0xffffffff),
    ("visitedtext", 0x551a8bff, 0xd0adf0ff),
    ("window", 0xffffffff, 0x121212ff),
    ("windowframe", 0x000000ff, 0xffffffff),
    ("windowtext", 0x000000ff, 0xffffffff),
];

/// For numbers in colours, which are of no element: a unit that needs one is no number there.
const NO_UNITS: Units = Units { em: 0.0, lh: 0.0, rem: 0.0, rlh: 0.0, width: 0.0, height: 0.0, vertical: false };

impl Color {
    pub(super) fn from_rgba(v: u32) -> Color {
        let b = |s: u32| (v >> s & 255) as f32 / 255.0;
        Color { space: Space::Rgb, c: [b(24), b(16), b(8)], alpha: b(0) }
    }

    pub(super) const BLACK: Color = Color { space: Space::Rgb, c: [0.0; 3], alpha: 1.0 };
    pub(super) const CLEAR: Color = Color { space: Space::Rgb, c: [0.0; 3], alpha: 0.0 };

    /// The colour in sRGB, each of the four from 0 to 1. One that no sRGB screen can show has its numbers cut off.
    pub(super) fn rgba(&self) -> [f32; 4] {
        let v = self.to(Space::Srgb);
        let cut = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        [cut(v.c[0]), cut(v.c[1]), cut(v.c[2]), cut(self.alpha)]
    }

    /// The same colour in another space.
    fn to(self, space: Space) -> Color {
        if self.space == space {
            return self;
        }
        let zero = |v: f32| if v.is_nan() { 0.0 } else { f64::from(v) };
        let c = self.c.map(zero);
        let old = |s| matches!(s, Space::Rgb | Space::Srgb);
        let rgb = match self.space {
            Space::Rgb | Space::Srgb => Some(c),
            Space::Hsl => Some(from_hsl(c)),
            Space::Hwb => Some(from_hwb(c)),
            _ => None,
        };
        let done = match (rgb, space) {
            (Some(rgb), s) if old(s) => rgb,
            (rgb, Space::Hsl | Space::Hwb) => {
                let rgb = rgb.unwrap_or_else(|| from_xyz(to_xyz(c, self.space), Space::Srgb));
                if space == Space::Hsl {
                    to_hsl(rgb)
                } else {
                    to_hwb(rgb)
                }
            }
            (Some(rgb), s) => from_xyz(to_xyz(rgb, Space::Srgb), s),
            (None, s) => from_xyz(to_xyz(c, self.space), s),
        };
        Color { space, c: done.map(|v| v as f32), alpha: self.alpha }
    }

    /// As browsers write it.
    pub(super) fn write(&self, out: &mut String) {
        let zero = |v: f32| if v.is_nan() { 0.0 } else { v };
        if self.space == Space::Rgb {
            let [r, g, b] = self.c.map(|v| (zero(v).clamp(0.0, 1.0) * 255.0).round() as u8);
            let a = zero(self.alpha).clamp(0.0, 1.0);
            if a == 1.0 {
                let _ = write!(out, "rgb({r}, {g}, {b})");
            } else {
                let _ = write!(out, "rgba({r}, {g}, {b}, ");
                // (two places if they say the same of 255)
                let byte = (a * 255.0).round();
                let two = (a * 100.0).round() / 100.0;
                let v = if (two * 255.0).round() == byte { two } else { (a * 1000.0).round() / 1000.0 };
                write_number(f64::from(v), out);
                out.push(')');
            }
            return;
        }
        let number = |v: f32, out: &mut String| {
            if v.is_nan() {
                out.push_str("none");
            } else {
                // (as many places as an `f32` is sure of)
                let v = f64::from(v);
                let digits = if v == 0.0 { 6 } else { (5 - v.abs().log10().floor() as i32).clamp(0, 6) };
                let t = 10f64.powi(digits);
                write_number((v * t).round() / t, out);
            }
        };
        match self.space {
            Space::Lab => out.push_str("lab("),
            Space::Lch => out.push_str("lch("),
            Space::Oklab => out.push_str("oklab("),
            Space::Oklch => out.push_str("oklch("),
            Space::Hsl => out.push_str("hsl("),
            Space::Hwb => out.push_str("hwb("),
            s => {
                let name = SPACES.iter().find(|x| x.1 == s).map_or("srgb", |x| x.0);
                let _ = write!(out, "color({name} ");
            }
        }
        for (i, v) in self.c.iter().enumerate() {
            out.push_str(if i > 0 { " " } else { "" });
            if i > 0 && !v.is_nan() && matches!(self.space, Space::Hsl | Space::Hwb) {
                number(*v * 100.0, out);
                out.push('%');
            } else {
                number(*v, out);
            }
        }
        if self.alpha != 1.0 {
            out.push_str(" / ");
            number(self.alpha, out);
        }
        out.push(')');
    }
}

impl Paint {
    /// Reads a colour.
    pub(super) fn read(c: &Component) -> Option<Paint> {
        Paint::inner(c, 0)
    }

    fn inner(c: &Component, depth: usize) -> Option<Paint> {
        match &c.kind {
            ComponentKind::Token(Token::Hash { name, .. }) => hex(name).map(Paint::Is),
            ComponentKind::Token(Token::Ident(name)) => named(&name.to_ascii_lowercase()),
            ComponentKind::Function { name, args } if depth < DEEPEST => {
                let name = name.to_ascii_lowercase();
                match name.as_str() {
                    "light-dark" => {
                        let two = split(args)?;
                        let [a, b] = two.as_slice() else { return None };
                        let one = |l: &[&Component]| if let [c] = l { Paint::inner(c, depth + 1) } else { None };
                        Some(Paint::LightDark(Arc::new([one(a)?, one(b)?])))
                    }
                    "color-mix" => mix(args, depth),
                    _ => function(&name, args).map(Paint::Is),
                }
            }
            _ => None,
        }
    }

    /// The colour with the scheme known. What has `currentcolor` in it stays as it is.
    pub(super) fn compute(&self, dark: bool) -> Paint {
        match self {
            Paint::System(i) => {
                let (_, light, night) = SYSTEM.get(usize::from(*i)).copied().unwrap_or(("", 0xff, 0xff));
                Paint::Is(Color::from_rgba(if dark { night } else { light }))
            }
            Paint::LightDark(two) => two[usize::from(dark)].compute(dark),
            Paint::Mix(m) => {
                let part = |i: usize| (m.parts[i].0.compute(dark), m.parts[i].1);
                let m = Mix { parts: [part(0), part(1)], ..(**m).clone() };
                match (&m.parts[0].0, &m.parts[1].0) {
                    (Paint::Is(a), Paint::Is(b)) => Paint::Is(m.done(*a, *b)),
                    _ => Paint::Mix(Arc::new(m)),
                }
            }
            p => p.clone(),
        }
    }

    /// A computed colour where `currentcolor` is `current`.
    pub(super) fn resolve(&self, current: Color) -> Color {
        match self {
            Paint::Is(c) => *c,
            Paint::Mix(m) => m.done(m.parts[0].0.resolve(current), m.parts[1].0.resolve(current)),
            _ => current,
        }
    }
}

impl Mix {
    fn done(&self, a: Color, b: Color) -> Color {
        let of = |c: Color| {
            let mut to = c.to(self.space);
            if c.space != self.space {
                carry(&c, &mut to);
            }
            to
        };
        let (mut a, mut b) = (of(a), of(b));
        let share = self.parts[0].1 / (self.parts[0].1 + self.parts[1].1);
        // (what is missing on one side is the other's)
        for i in 0..3 {
            match (a.c[i].is_nan(), b.c[i].is_nan()) {
                (true, false) => a.c[i] = b.c[i],
                (false, true) => b.c[i] = a.c[i],
                _ => {}
            }
        }
        let (aa, ba) = match (a.alpha.is_nan(), b.alpha.is_nan()) {
            (true, false) => (b.alpha, b.alpha),
            (false, true) => (a.alpha, a.alpha),
            _ => (a.alpha, b.alpha),
        };
        let between = |x: f32, y: f32| x * share + y * (1.0 - share);
        let alpha = between(aa, ba);
        let hue = self.space.hue();
        if let Some(h) = hue {
            let (x, y) = (&mut a.c[h], &mut b.c[h]);
            let d = *y - *x;
            match self.hue {
                Hue::Shorter if d > 180.0 => *x += 360.0,
                Hue::Shorter if d < -180.0 => *y += 360.0,
                Hue::Longer if d > 0.0 && d < 180.0 => *x += 360.0,
                Hue::Longer if d > -180.0 && d <= 0.0 => *y += 360.0,
                Hue::Increasing if d < 0.0 => *y += 360.0,
                Hue::Decreasing if d > 0.0 => *x += 360.0,
                _ => {}
            }
        }
        let mut c = [0.0f32; 3];
        for (i, c) in c.iter_mut().enumerate() {
            *c = if hue == Some(i) {
                between(a.c[i], b.c[i]).rem_euclid(360.0)
            } else if alpha.is_nan() {
                between(a.c[i], b.c[i])
            } else if alpha == 0.0 {
                0.0
            } else {
                between(a.c[i] * aa, b.c[i] * ba) / alpha
            };
        }
        let done = Color { space: self.space, c, alpha: alpha * self.alpha };
        match self.space {
            Space::Hsl | Space::Hwb if !done.alpha.is_nan() && !done.c.iter().any(|v| v.is_nan()) => {
                done.to(Space::Srgb)
            }
            _ => done,
        }
    }
}

/// Keeps `none` where the two spaces have a number that means the same, and makes a hue `none` that no colour has.
fn carry(from: &Color, to: &mut Color) {
    let kind = |s: Space| match s {
        Space::Lab | Space::Oklab => ["light", "a", "b"],
        Space::Lch | Space::Oklch => ["light", "chroma", "hue"],
        Space::Hsl => ["hue", "chroma", "light"],
        Space::Hwb => ["hue", "", ""],
        Space::Xyz50 | Space::Xyz65 => ["red", "green", "blue"],
        _ => ["red", "green", "blue"],
    };
    for (i, k) in kind(from.space).iter().enumerate().filter(|(i, k)| from.c[*i].is_nan() && !k.is_empty()) {
        if let Some(j) = kind(to.space).iter().position(|t| t == k) {
            to.c[j] = f32::NAN;
        }
        let _ = i;
    }
    let grey = match to.space {
        Space::Lch => to.c[1] <= 0.0015,
        Space::Oklch => to.c[1] <= 0.000004,
        Space::Hsl => to.c[1] <= 0.00001,
        Space::Hwb => to.c[1] + to.c[2] >= 0.99999,
        _ => false,
    };
    if let (true, Some(h)) = (grey, to.space.hue()) {
        to.c[h] = f32::NAN;
    }
}

/// What is between commas, without spaces.
fn split(list: &[Component]) -> Option<Vec<Vec<&Component>>> {
    let parts: Vec<Vec<&Component>> =
        list.split(|c| c.is(&Token::Comma)).map(|p| p.iter().filter(|c| !c.is_whitespace()).collect()).collect();
    parts.iter().all(|p: &Vec<&Component>| !p.is_empty()).then_some(parts)
}

fn named(name: &str) -> Option<Paint> {
    match name {
        "currentcolor" => return Some(Paint::Current),
        "transparent" => return Some(Paint::Is(Color::CLEAR)),
        _ => {}
    }
    let named = crate::text::css::NAMED;
    if let Ok(i) = named.binary_search_by(|e| e.0.cmp(name)) {
        return Some(Paint::Is(Color::from_rgba(named[i].1 << 8 | 0xff)));
    }
    SYSTEM.binary_search_by(|e| e.0.cmp(name)).ok().map(|i| Paint::System(i as u8))
}

/// The digits after a `#`.
pub(super) fn hex(digits: &str) -> Option<Color> {
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(digits, 16).ok()?;
    let twice = |v: u32| (0..4).fold(0, |n, i| n | ((v >> (4 * i) & 15) * 17) << (8 * i));
    Some(Color::from_rgba(match digits.len() {
        3 => twice(v << 4 | 15),
        4 => twice(v),
        6 => v << 8 | 0xff,
        8 => v,
        _ => return None,
    }))
}

/// One number of a colour, where a hundred percent is `whole`. `none` is `NaN`.
fn number(c: &Component, whole: f64, none: bool) -> Option<f64> {
    if none && c.ident().is_some_and(|n| n.eq_ignore_ascii_case("none")) {
        return Some(f64::NAN);
    }
    let (m, t) = Math::read(c, Percents::Own)?;
    let v = m.value(&NO_UNITS, 100.0);
    let v = match t {
        Type::NUMBER => v,
        Type::PERCENT => v * whole / 100.0,
        _ => return None,
    };
    // (`calc(NaN)` is 0)
    Some(if v.is_nan() { 0.0 } else { v })
}

fn angle(c: &Component, none: bool) -> Option<f64> {
    let (m, t) = match Math::read(c, Percents::No) {
        Some(v) => v,
        None => return number(c, 0.0, none).filter(|v| v.is_nan()),
    };
    matches!(t, Type::NUMBER | Type::ANGLE).then(|| {
        let v = m.value(&NO_UNITS, 0.0);
        if v.is_finite() {
            v.rem_euclid(360.0)
        } else {
            0.0
        }
    })
}

/// `rgb()`, `oklch()` and the like.
fn function(name: &str, args: &[Component]) -> Option<Color> {
    let old = args.iter().any(|c| c.is(&Token::Comma));
    let mut parts: Vec<&Component> = Vec::new();
    let mut alpha = None;
    if old {
        if !matches!(name, "rgb" | "rgba" | "hsl" | "hsla") {
            return None;
        }
        for p in split(args)? {
            let [c] = p.as_slice() else { return None };
            parts.push(c);
        }
        if parts.len() == 4 {
            alpha = parts.pop();
        }
    } else {
        let mut list = args.iter().filter(|c| !c.is_whitespace());
        parts.extend(list.by_ref().take_while(|c| !c.is(&Token::Delim('/'))));
        if args.iter().any(|c| c.is(&Token::Delim('/'))) {
            alpha = Some(list.next()?);
            if list.next().is_some() {
                return None;
            }
        }
    }
    let a = match alpha {
        Some(c) => number(c, 1.0, !old)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    let space = if name == "color" {
        let first = if parts.is_empty() { return None } else { parts.remove(0) }.ident()?;
        SPACES.iter().find(|s| s.0.eq_ignore_ascii_case(first))?.1
    } else {
        match name {
            "rgb" | "rgba" => Space::Rgb,
            "hsl" | "hsla" => Space::Hsl,
            "hwb" => Space::Hwb,
            "lab" => Space::Lab,
            "lch" => Space::Lch,
            "oklab" => Space::Oklab,
            "oklch" => Space::Oklch,
            _ => return None,
        }
    };
    let [x, y, z] = parts.as_slice() else { return None };
    let n = |c: &Component, whole: f64| number(c, whole, !old);
    let low = |v: f64, max: f64| if v.is_nan() { v } else { v.clamp(0.0, max) };
    let c = match space {
        Space::Rgb => {
            if old {
                // (with commas, all three are numbers or all are percentages)
                let percents = [x, y, z].map(|c| Math::read(c, Percents::Own).is_some_and(|m| m.1 == Type::PERCENT));
                if percents[0] != percents[1] || percents[1] != percents[2] {
                    return None;
                }
            }
            [n(x, 255.0)?, n(y, 255.0)?, n(z, 255.0)?].map(|v| low(v, 255.0) / 255.0)
        }
        Space::Hsl | Space::Hwb => {
            let share = |c: &Component| {
                if old && Math::read(c, Percents::Own)?.1 != Type::PERCENT {
                    return None;
                }
                n(c, 100.0).map(|v| low(v, 100.0) / 100.0)
            };
            let c = [angle(x, !old)?, share(y)?, share(z)?];
            if a.is_nan() || c.iter().any(|v| v.is_nan()) {
                // (one with a `none` stays as it is)
                return Some(Color { space, c: c.map(|v| v as f32), alpha: a as f32 });
            }
            let rgb = if space == Space::Hsl { from_hsl(c) } else { from_hwb(c) };
            return Some(Color { space: Space::Rgb, c: rgb.map(|v| v as f32), alpha: a as f32 });
        }
        Space::Lab => [low(n(x, 100.0)?, 100.0), n(y, 125.0)?, n(z, 125.0)?],
        Space::Oklab => [low(n(x, 1.0)?, 1.0), n(y, 0.4)?, n(z, 0.4)?],
        Space::Lch => [low(n(x, 100.0)?, 100.0), low(n(y, 150.0)?, f64::MAX), angle(z, true)?],
        Space::Oklch => [low(n(x, 1.0)?, 1.0), low(n(y, 0.4)?, f64::MAX), angle(z, true)?],
        _ => [n(x, 1.0)?, n(y, 1.0)?, n(z, 1.0)?],
    };
    let none = a.is_nan() || c.iter().any(|v| v.is_nan());
    let space = if none && space == Space::Rgb { Space::Srgb } else { space };
    let fit = |v: f64| if v.is_nan() { f32::NAN } else { v.clamp(-3.4e38, 3.4e38) as f32 };
    Some(Color { space, c: c.map(fit), alpha: a as f32 })
}

/// `color-mix(in oklch longer hue, red 30%, blue)`.
fn mix(args: &[Component], depth: usize) -> Option<Paint> {
    let parts = split(args)?;
    let (how, colors) = match parts.as_slice() {
        [how, a, b] => (Some(how), [a, b]),
        [a, b] => (None, [a, b]),
        _ => return None,
    };
    let (mut space, mut hue) = (Space::Oklab, Hue::Shorter);
    if let Some(how) = how {
        let words: Option<Vec<String>> = how.iter().map(|c| c.ident().map(str::to_ascii_lowercase)).collect();
        let words = words?;
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let (name, rest) = match words.as_slice() {
            ["in", name, rest @ ..] => (*name, rest),
            _ => return None,
        };
        space = SPACES.iter().chain(MIXING).find(|s| s.0 == name)?.1;
        hue = match rest {
            [] => Hue::Shorter,
            [way, "hue"] if space.hue().is_some() => match *way {
                "shorter" => Hue::Shorter,
                "longer" => Hue::Longer,
                "increasing" => Hue::Increasing,
                "decreasing" => Hue::Decreasing,
                _ => return None,
            },
            _ => return None,
        };
    }
    let part = |list: &[&Component]| -> Option<(Paint, Option<f64>)> {
        let percent = |c: &Component| {
            let (m, t) = Math::read(c, Percents::Own)?;
            let v = m.value(&NO_UNITS, 100.0);
            let fits = (0.0..=100.0).contains(&v) || c.token().is_none();
            (t == Type::PERCENT && fits).then(|| if v.is_nan() { 0.0 } else { v.clamp(0.0, 100.0) })
        };
        match list {
            [c] => Some((Paint::inner(c, depth + 1)?, None)),
            [a, b] => match Paint::inner(a, depth + 1) {
                Some(p) => Some((p, Some(percent(b)?))),
                None => Some((Paint::inner(b, depth + 1)?, Some(percent(a)?))),
            },
            _ => None,
        }
    };
    let (a, pa) = part(colors[0])?;
    let (b, pb) = part(colors[1])?;
    let (pa, pb) = match (pa, pb) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    let alpha = ((pa + pb) / 100.0).min(1.0) as f32;
    // (none of either is as much of both, and none of it is there)
    let (pa, pb) = if alpha > 0.0 { (pa, pb) } else { (50.0, 50.0) };
    Some(Paint::Mix(Arc::new(Mix { space, hue, parts: [(a, pa as f32), (b, pb as f32)], alpha })))
}

type Three = [f64; 3];

fn from_hsl([h, s, l]: Three) -> Three {
    let f = |n: f64| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

fn from_hwb([h, w, b]: Three) -> Three {
    if w + b >= 1.0 {
        return [w / (w + b); 3];
    }
    from_hsl([h, 1.0, 0.5]).map(|v| v * (1.0 - w - b) + w)
}

fn hue_of([r, g, b]: Three) -> f64 {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0).rem_euclid(360.0)
}

fn to_hsl(c: Three) -> Three {
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (max + min) / 2.0;
    let s = if max == min || l == 0.0 || l == 1.0 { 0.0 } else { (max - l) / l.min(1.0 - l) };
    // (a colour that sRGB cannot show can have less than no saturation)
    if s < 0.0 {
        return [(hue_of(c) + 180.0).rem_euclid(360.0), -s, l];
    }
    [hue_of(c), s, l]
}

fn to_hwb(c: Three) -> Three {
    [hue_of(c), c[0].min(c[1]).min(c[2]), 1.0 - c[0].max(c[1]).max(c[2])]
}

type Matrix = [Three; 3];

fn times(m: &Matrix, v: Three) -> Three {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

fn inverse(m: &Matrix) -> Matrix {
    let c = |a: usize, b: usize, x: usize, y: usize| m[a][x] * m[b][y] - m[a][y] * m[b][x];
    let d = m[0][0] * c(1, 2, 1, 2) - m[0][1] * c(1, 2, 0, 2) + m[0][2] * c(1, 2, 0, 1);
    [
        [c(1, 2, 1, 2) / d, -c(0, 2, 1, 2) / d, c(0, 1, 1, 2) / d],
        [-c(1, 2, 0, 2) / d, c(0, 2, 0, 2) / d, -c(0, 1, 0, 2) / d],
        [c(1, 2, 0, 1) / d, -c(0, 2, 0, 1) / d, c(0, 1, 0, 1) / d],
    ]
}

/// From each space's linear light to XYZ with the white D65 (ProPhoto's: D50), as CSS Color 4 gives them.
fn matrix(space: Space) -> Matrix {
    match space {
        Space::P3 | Space::P3Linear => [
            [608311.0 / 1250200.0, 189793.0 / 714400.0, 198249.0 / 1000160.0],
            [35783.0 / 156275.0, 247089.0 / 357200.0, 198249.0 / 2500400.0],
            [0.0, 32229.0 / 714400.0, 5220557.0 / 5000800.0],
        ],
        Space::A98 => [
            [573536.0 / 994567.0, 263643.0 / 1420810.0, 187206.0 / 994567.0],
            [591459.0 / 1989134.0, 6239551.0 / 9945670.0, 374412.0 / 4972835.0],
            [53769.0 / 1989134.0, 351524.0 / 4972835.0, 4929758.0 / 4972835.0],
        ],
        Space::ProPhoto => [
            [0.7977666449006423, 0.13518129740053308, 0.0313477341283922],
            [0.2880748288194013, 0.711835234241873, 0.00008993693872564],
            [0.0, 0.0, 0.8251046025104602],
        ],
        Space::Rec2020 => [
            [63426534.0 / 99577255.0, 20160776.0 / 139408157.0, 47086771.0 / 278816314.0],
            [26158966.0 / 99577255.0, 472592308.0 / 697040785.0, 8267143.0 / 139408157.0],
            [0.0, 19567812.0 / 697040785.0, 295819943.0 / 278816314.0],
        ],
        _ => [
            [506752.0 / 1228815.0, 87881.0 / 245763.0, 12673.0 / 70218.0],
            [87098.0 / 409605.0, 175762.0 / 245763.0, 12673.0 / 175545.0],
            [7918.0 / 409605.0, 87881.0 / 737289.0, 1001167.0 / 1053270.0],
        ],
    }
}

const TO_D65: Matrix = [
    [0.955473421488075, -0.02309845494876471, 0.06325924320057072],
    [-0.0283697093338637, 1.0099953980813041, 0.021041441191917323],
    [0.012314014864481998, -0.020507649298898964, 1.330365926242124],
];
const LMS: Matrix = [
    [0.819_022_437_996_703, 0.3619062600528904, -0.1288737815209879],
    [0.0329836539323885, 0.9292868615863434, 0.0361446663506424],
    [0.0481771893596242, 0.2642395317527308, 0.6335478284694309],
];
const OKLAB: Matrix = [
    [0.210_454_268_309_314, 0.7936177747023054, -0.0040720430116193],
    [1.9779985324311684, -2.428_592_242_048_58, 0.450_593_709_617_411],
    [0.0259040424655478, 0.7827717124575296, -0.8086757549230774],
];
const D50: Three = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];

/// What a space's stored numbers are as linear light.
fn linear(v: f64, space: Space) -> f64 {
    let a = v.abs();
    let l = match space {
        Space::Srgb | Space::P3 => {
            if a <= 0.04045 {
                a / 12.92
            } else {
                ((a + 0.055) / 1.055).powf(2.4)
            }
        }
        Space::A98 => a.powf(563.0 / 256.0),
        Space::ProPhoto => {
            if a <= 16.0 / 512.0 {
                a / 16.0
            } else {
                a.powf(1.8)
            }
        }
        Space::Rec2020 => a.powf(2.4),
        _ => a,
    };
    l.copysign(v)
}

fn stored(v: f64, space: Space) -> f64 {
    let a = v.abs();
    let s = match space {
        Space::Srgb | Space::P3 => {
            if a > 0.0031308 {
                1.055 * a.powf(1.0 / 2.4) - 0.055
            } else {
                12.92 * a
            }
        }
        Space::A98 => a.powf(256.0 / 563.0),
        Space::ProPhoto => {
            if a >= 1.0 / 512.0 {
                a.powf(1.0 / 1.8)
            } else {
                16.0 * a
            }
        }
        Space::Rec2020 => a.powf(1.0 / 2.4),
        _ => a,
    };
    s.copysign(v)
}

fn polar([l, c, h]: Three) -> Three {
    [l, c * h.to_radians().cos(), c * h.to_radians().sin()]
}

fn to_polar([l, a, b]: Three) -> Three {
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0)]
}

/// To XYZ with the white D65.
fn to_xyz(c: Three, space: Space) -> Three {
    match space {
        Space::Xyz65 => c,
        Space::Xyz50 => times(&TO_D65, c),
        Space::Lch => to_xyz(polar(c), Space::Lab),
        Space::Oklch => to_xyz(polar(c), Space::Oklab),
        Space::Lab => {
            let y = (c[0] + 16.0) / 116.0;
            let f = [c[1] / 500.0 + y, y, y - c[2] / 200.0];
            let (e, k) = (216.0 / 24389.0, 24389.0 / 27.0);
            let back = |f: f64| if f.powi(3) > e { f.powi(3) } else { (116.0 * f - 16.0) / k };
            let y = if c[0] > k * e { f[1].powi(3) } else { c[0] / k };
            times(&TO_D65, [back(f[0]) * D50[0], y, back(f[2]) * D50[2]])
        }
        Space::Oklab => times(&inverse(&LMS), times(&inverse(&OKLAB), c).map(|v| v.powi(3))),
        s => {
            let v = times(&matrix(s), c.map(|v| linear(v, s)));
            if s == Space::ProPhoto {
                times(&TO_D65, v)
            } else {
                v
            }
        }
    }
}

fn from_xyz(c: Three, space: Space) -> Three {
    match space {
        Space::Xyz65 => c,
        Space::Xyz50 => times(&inverse(&TO_D65), c),
        Space::Lch => to_polar(from_xyz(c, Space::Lab)),
        Space::Oklch => to_polar(from_xyz(c, Space::Oklab)),
        Space::Lab => {
            let v = times(&inverse(&TO_D65), c);
            let (e, k) = (216.0 / 24389.0, 24389.0 / 27.0);
            let f = [0, 1, 2].map(|i| {
                let v = v[i] / D50[i];
                if v > e {
                    v.cbrt()
                } else {
                    (k * v + 16.0) / 116.0
                }
            });
            [116.0 * f[1] - 16.0, 500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2])]
        }
        Space::Oklab => times(&OKLAB, times(&LMS, c).map(f64::cbrt)),
        s => {
            let v = if s == Space::ProPhoto { times(&inverse(&TO_D65), c) } else { c };
            times(&inverse(&matrix(s)), v).map(|v| stored(v, s))
        }
    }
}
