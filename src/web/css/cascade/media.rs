//! `@media`: Media Queries 4, with the user's preferences of level 5, against a screen that is described.

use super::super::parse::{parse_components, Component, ComponentKind};
use super::super::token::{Bracket, Token};
use super::math::{Math, Percents, Type, Units};
use super::props::words;
use crate::data::DataError;

/// The screen or paper that a page is shown on, for `@media` and for lengths such as `50vw`.
///
/// ```
/// use brightkiln::web::css::Media;
///
/// let mut phone = Media::screen(390.0, 844.0);
/// phone.scale = 3.0;
/// phone.set("prefers-color-scheme", "dark").unwrap();
/// phone.set("hover", "none").unwrap();
/// assert!(phone.matches("(width < 600px) and (prefers-color-scheme: dark)"));
/// assert!(!phone.matches("print, (hover)"));
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Media {
    /// The width of the window or the page, in CSS pixels.
    pub width: f64,
    /// Its height.
    pub height: f64,
    /// How many of the screen's dots there are for a CSS pixel, along one side.
    pub scale: f64,
    /// Whether it is paper: `print` and not `screen`.
    pub print: bool,
    /// What was set, over [`FEATURES`].
    set: Vec<(&'static str, String)>,
}

impl Default for Media {
    /// A screen of 1280 by 720.
    fn default() -> Media {
        Media::screen(1280.0, 720.0)
    }
}

enum Feature {
    /// Its values, and what it is on a screen and on paper. The last two of a kind that stands for the smaller ones too.
    Words(&'static [&'static str], &'static str, &'static str),
    /// A whole number, and what it is.
    Number(f64),
}

/// The features but those of size.
const FEATURES: &[(&str, Feature)] = &[
    ("any-hover", Feature::Words(&["none", "hover"], "hover", "none")),
    ("any-pointer", Feature::Words(&["none", "coarse", "fine"], "fine", "none")),
    ("color", Feature::Number(8.0)),
    ("color-gamut", Feature::Words(&["srgb", "p3", "rec2020"], "srgb", "srgb")),
    ("color-index", Feature::Number(0.0)),
    (
        "display-mode",
        Feature::Words(
            &["fullscreen", "standalone", "minimal-ui", "browser", "picture-in-picture", "window-controls-overlay"],
            "browser",
            "browser",
        ),
    ),
    ("dynamic-range", Feature::Words(&["standard", "high"], "standard", "standard")),
    ("forced-colors", Feature::Words(&["none", "active"], "none", "none")),
    ("grid", Feature::Number(0.0)),
    ("hover", Feature::Words(&["none", "hover"], "hover", "none")),
    ("inverted-colors", Feature::Words(&["none", "inverted"], "none", "none")),
    ("monochrome", Feature::Number(0.0)),
    ("overflow-block", Feature::Words(&["none", "scroll", "paged"], "scroll", "paged")),
    ("overflow-inline", Feature::Words(&["none", "scroll"], "scroll", "none")),
    ("pointer", Feature::Words(&["none", "coarse", "fine"], "fine", "none")),
    ("prefers-color-scheme", Feature::Words(&["light", "dark"], "light", "light")),
    (
        "prefers-contrast",
        Feature::Words(&["no-preference", "less", "more", "custom"], "no-preference", "no-preference"),
    ),
    ("prefers-reduced-data", Feature::Words(&["no-preference", "reduce"], "no-preference", "no-preference")),
    ("prefers-reduced-motion", Feature::Words(&["no-preference", "reduce"], "no-preference", "no-preference")),
    ("prefers-reduced-transparency", Feature::Words(&["no-preference", "reduce"], "no-preference", "no-preference")),
    ("scan", Feature::Words(&["interlace", "progressive"], "progressive", "progressive")),
    ("scripting", Feature::Words(&["none", "initial-only", "enabled"], "none", "none")),
    ("update", Feature::Words(&["none", "slow", "fast"], "fast", "none")),
    ("video-dynamic-range", Feature::Words(&["standard", "high"], "standard", "standard")),
];

/// How a feature's value is compared.
#[derive(Clone, Copy, PartialEq)]
enum Order {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

impl Order {
    fn holds(self, a: f64, b: f64) -> bool {
        // (a screen's size need not be a whole number)
        let same = (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0);
        match self {
            Order::Less => a < b && !same,
            Order::LessOrEqual => a < b || same,
            Order::Equal => same,
            Order::GreaterOrEqual => a > b || same,
            Order::Greater => a > b && !same,
        }
    }

    fn turned(self) -> Order {
        match self {
            Order::Less => Order::Greater,
            Order::LessOrEqual => Order::GreaterOrEqual,
            Order::Equal => Order::Equal,
            Order::GreaterOrEqual => Order::LessOrEqual,
            Order::Greater => Order::Less,
        }
    }
}

impl Media {
    /// A screen, with the size of the window in CSS pixels, one dot to a pixel, and a mouse.
    pub fn screen(width: f64, height: f64) -> Media {
        Media { width, height, scale: 1.0, print: false, set: Vec::new() }
    }

    /// Paper, with the size of the page in CSS pixels, of which 96 are an inch.
    pub fn paper(width: f64, height: f64) -> Media {
        Media { print: true, ..Media::screen(width, height) }
    }

    /// Sets another feature: what the user prefers (`"prefers-color-scheme"`, `"prefers-reduced-motion"`,
    /// `"prefers-contrast"`, `"forced-colors"`), what they point with (`"hover"`, `"pointer"`, `"any-hover"`, `"any-pointer"`),
    /// what the screen can do (`"color"`, `"color-gamut"`, `"dynamic-range"`, `"monochrome"`, `"update"`), `"scripting"`,
    /// `"display-mode"` and the like. An error is given for a feature or a value that there is not.
    pub fn set(&mut self, feature: &str, value: &str) -> Result<(), DataError> {
        let name = feature.trim().to_ascii_lowercase();
        let value = value.trim().to_ascii_lowercase();
        let Some((name, kind)) = FEATURES.iter().find(|f| f.0 == name) else {
            return Err(DataError::plain(format!("'{feature}' is no media feature that can be set")));
        };
        let good = match kind {
            Feature::Words(all, ..) => all.contains(&value.as_str()),
            Feature::Number(_) => value.parse::<u32>().is_ok(),
        };
        if !good {
            return Err(DataError::plain(format!("'{value}' is no value of '{name}'")));
        }
        self.set.retain(|s| s.0 != *name);
        self.set.push((name, value));
        Ok(())
    }

    /// The value of a feature that [`Media::set`] can set. `None` if there is no such feature.
    pub fn get(&self, feature: &str) -> Option<&str> {
        if let Some(s) = self.set.iter().find(|s| s.0 == feature) {
            return Some(&s.1);
        }
        Some(match FEATURES.iter().find(|f| f.0 == feature)?.1 {
            Feature::Words(_, screen, paper) => {
                if self.print {
                    paper
                } else {
                    screen
                }
            }
            Feature::Number(8.0) => "8",
            Feature::Number(_) => "0",
        })
    }

    /// Whether media queries, as they are after `@media`, are true here: one of those between commas. One that cannot be read is
    /// false, as in browsers, and so is one that asks for a feature that is not known.
    pub fn matches(&self, query: &str) -> bool {
        parse_components(query).is_ok_and(|q| self.matches_all(&q))
    }

    pub(super) fn matches_all(&self, list: &[Component]) -> bool {
        if words(list).is_empty() {
            return true;
        }
        list.split(|c| c.is(&Token::Comma)).any(|q| self.query(&words(q)).unwrap_or(false))
    }

    /// Whether the user prefers dark pages.
    pub(super) fn dark(&self) -> bool {
        self.get("prefers-color-scheme") == Some("dark")
    }

    /// For lengths in queries, which are of no element.
    pub(super) fn units(&self) -> Units {
        let fit = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Units {
            em: 16.0,
            lh: 19.2,
            rem: 16.0,
            rlh: 19.2,
            width: fit(self.width),
            height: fit(self.height),
            vertical: false,
        }
    }

    fn query(&self, q: &[&Component]) -> Option<bool> {
        let name = |c: Option<&&Component>| c.and_then(|c| c.ident()).map(str::to_ascii_lowercase);
        let (not, rest) = match name(q.first()).as_deref() {
            Some("not") if name(q.get(1)).is_some() => (true, &q[1..]),
            Some("only") => (false, &q[1..]),
            Some(_) if name(q.first()).as_deref() != Some("not") => (false, q),
            _ => return condition(q, true, 0, &|c, depth| self.part(c, depth))?,
        };
        let is = match name(rest.first())?.as_str() {
            "not" | "only" | "and" | "or" | "layer" => return None,
            "all" => true,
            "screen" => !self.print,
            "print" => self.print,
            _ => false,
        };
        let all = match name(rest.get(1)).as_deref() {
            None if rest.len() == 1 => Some(is),
            Some("and") => {
                let c = condition(&rest[2..], false, 0, &|c, depth| self.part(c, depth))?;
                both(Some(is), c)
            }
            _ => return None,
        };
        all.map(|v| v != not)
    }

    /// `(…)`, which is a condition or a feature.
    fn part(&self, c: &Component, depth: usize) -> Option<Option<bool>> {
        match &c.kind {
            ComponentKind::Block { bracket: Bracket::Round, items } => {
                let list = words(items);
                if let Some(v) = self.feature(&list) {
                    return Some(Some(v));
                }
                Some(condition(&list, true, depth + 1, &|c, depth| self.part(c, depth)).flatten())
            }
            // (something of a later level: nobody knows)
            ComponentKind::Function { .. } => Some(None),
            _ => None,
        }
    }

    /// `None` if it is no feature that is known.
    fn feature(&self, list: &[&Component]) -> Option<bool> {
        if let [c] = list {
            let name = c.ident()?.to_ascii_lowercase();
            return Some(match self.measure(&name) {
                Some((v, _)) => v != 0.0,
                None if name == "orientation" => true,
                None => !matches!(self.word(&name)?, (_, "none" | "no-preference")),
            });
        }
        if let [name, colon, rest @ ..] = list {
            if colon.is(&Token::Colon) {
                let name = name.ident()?.to_ascii_lowercase();
                let (order, plain) = if let Some(n) = name.strip_prefix("min-") {
                    (Order::GreaterOrEqual, n.to_string())
                } else if let Some(n) = name.strip_prefix("max-") {
                    (Order::LessOrEqual, n.to_string())
                } else if let Some(n) = name.strip_prefix("-webkit-min-") {
                    (Order::GreaterOrEqual, format!("-webkit-{n}"))
                } else if let Some(n) = name.strip_prefix("-webkit-max-") {
                    (Order::LessOrEqual, format!("-webkit-{n}"))
                } else {
                    (Order::Equal, name)
                };
                if self.measure(&plain).is_some() {
                    return self.compare(&plain, order, rest);
                }
                let [value] = rest else { return None };
                let value = value.ident()?.to_ascii_lowercase();
                if order != Order::Equal {
                    return None;
                }
                if plain == "orientation" {
                    let tall = self.height >= self.width;
                    return match value.as_str() {
                        "portrait" => Some(tall),
                        "landscape" => Some(!tall),
                        _ => None,
                    };
                }
                let (all, is) = self.word(&plain)?;
                let place = |w: &str| all.iter().position(|k| *k == w);
                let (want, have) = (place(&value)?, place(is)?);
                // (a wide gamut has the narrow ones in it)
                let wide = matches!(plain.as_str(), "color-gamut" | "dynamic-range" | "video-dynamic-range");
                return Some(want == have || wide && want < have);
            }
        }
        // `400px <= width < 700px`
        let mut parts: Vec<&[&Component]> = Vec::new();
        let mut signs = Vec::new();
        let (mut from, mut i) = (0, 0);
        while let Some(c) = list.get(i) {
            let sign = match c.token() {
                Some(Token::Delim(d @ ('<' | '>' | '='))) => *d,
                _ => {
                    i += 1;
                    continue;
                }
            };
            parts.push(&list[from..i]);
            let next = list.get(i + 1).filter(|n| n.is(&Token::Delim('=')) && n.pos.offset == c.end);
            signs.push(match (sign, next.is_some()) {
                ('<', false) => Order::Less,
                ('<', true) => Order::LessOrEqual,
                ('>', false) => Order::Greater,
                ('>', true) => Order::GreaterOrEqual,
                (_, false) => Order::Equal,
                _ => return None,
            });
            i += if next.is_some() { 2 } else { 1 };
            from = i;
        }
        parts.push(&list[from..]);
        let name = |p: &[&Component]| {
            let [c] = p else { return None };
            let n = c.ident()?.to_ascii_lowercase();
            self.measure(&n).is_some().then_some(n)
        };
        match (parts.as_slice(), signs.as_slice()) {
            ([a, b], [s]) => match (name(a), name(b)) {
                (Some(n), _) => self.compare(&n, *s, b),
                (_, Some(n)) => self.compare(&n, s.turned(), a),
                _ => None,
            },
            ([a, b, c], [s, t]) => {
                let up = |o: Order| matches!(o, Order::Less | Order::LessOrEqual);
                if *s == Order::Equal || *t == Order::Equal || up(*s) != up(*t) {
                    return None;
                }
                let n = name(b)?;
                Some(self.compare(&n, s.turned(), a)? & self.compare(&n, *t, c)?)
            }
            _ => None,
        }
    }

    /// A feature that is a number, and what kind.
    fn measure(&self, name: &str) -> Option<(f64, Type)> {
        let u = self.units();
        Some(match name {
            "width" | "device-width" => (u.width, Type::LENGTH),
            "height" | "device-height" => (u.height, Type::LENGTH),
            "aspect-ratio" | "device-aspect-ratio" => (u.width / u.height, Type::PERCENT),
            "resolution" => (self.scale, Type::DOTS),
            "-webkit-device-pixel-ratio" => (self.scale, Type::NUMBER),
            "horizontal-viewport-segments" | "vertical-viewport-segments" => (1.0, Type::NUMBER),
            _ => match FEATURES.iter().find(|f| f.0 == name)?.1 {
                Feature::Number(_) => (self.get(name)?.parse().ok()?, Type::NUMBER),
                Feature::Words(..) => return None,
            },
        })
    }

    fn word(&self, name: &str) -> Option<(&'static [&'static str], &str)> {
        match FEATURES.iter().find(|f| f.0 == name)?.1 {
            Feature::Words(all, ..) => Some((all, self.get(name)?)),
            Feature::Number(_) => None,
        }
    }

    fn compare(&self, name: &str, order: Order, value: &[&Component]) -> Option<bool> {
        let (have, of) = self.measure(name)?;
        let number = |c: &Component| {
            let (m, t) = Math::read(c, Percents::No)?;
            let v = m.value(&self.units(), 0.0);
            Some((if v.is_nan() { 0.0 } else { v }, t))
        };
        if of == Type::PERCENT {
            // (a ratio)
            let plain = |c: &Component| number(c).filter(|(v, t)| *t == Type::NUMBER && *v >= 0.0).map(|n| n.0);
            let want = match value {
                [a] => (plain(a)?, 1.0),
                [a, slash, b] if slash.is(&Token::Delim('/')) => (plain(a)?, plain(b)?),
                _ => return None,
            };
            let u = self.units();
            if want.1 == 0.0 || u.height == 0.0 {
                let ratio = |a: f64, b: f64| if a == 0.0 && b == 0.0 { 0.0 } else { a / b };
                let (a, b) = (ratio(u.width, u.height), ratio(want.0, want.1));
                return Some(a == b && !matches!(order, Order::Less | Order::Greater) || order.holds(a, b) && a != b);
            }
            return Some(order.holds(u.width * want.1, want.0 * u.height));
        }
        let [c] = value else { return None };
        if of == Type::DOTS && c.ident().is_some_and(|n| n.eq_ignore_ascii_case("infinite")) {
            return Some(matches!(order, Order::Less | Order::LessOrEqual));
        }
        let (v, t) = number(c)?;
        let zero = v == 0.0 && t == Type::NUMBER && of == Type::LENGTH;
        let whole = !name.starts_with('-') && of == Type::NUMBER;
        if !zero && t != of || whole && c.number().is_some_and(|n| !n.is_integer()) {
            return None;
        }
        // (`grid` is a yes or a no)
        if name == "grid" && (order != Order::Equal || v != 0.0 && v != 1.0) {
            return None;
        }
        Some(order.holds(have, v))
    }
}

fn both(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// How deeply conditions may nest.
const DEEPEST: usize = 64;

/// What reads a condition's `(…)`: `None` if that is none, and `Some(None)` if nobody knows whether it is true.
pub(super) type Part<'a> = &'a dyn Fn(&Component, usize) -> Option<Option<bool>>;

/// `not a`, `a and b`, `a or b`. `None` if it is no condition; `Some(None)` if it is not known.
pub(super) fn condition(list: &[&Component], or: bool, depth: usize, part: Part) -> Option<Option<bool>> {
    if depth > DEEPEST {
        return None;
    }
    let word = |c: &Component| c.ident().map(str::to_ascii_lowercase);
    if let [not, c] = list {
        if word(not).as_deref() == Some("not") {
            return part(c, depth).map(|v| v.map(|v| !v));
        }
    }
    let mut done = part(list.first()?, depth)?;
    let mut how: Option<String> = None;
    for two in list[1..].chunks(2) {
        let [sign, c] = two else { return None };
        let sign = word(sign).filter(|s| s == "and" || or && s == "or")?;
        if how.as_ref().is_some_and(|h| *h != sign) {
            return None;
        }
        let v = part(c, depth)?;
        done = if sign == "and" { both(done, v) } else { both(done.map(|d| !d), v.map(|v| !v)).map(|v| !v) };
        how = Some(sign);
    }
    Some(done)
}
