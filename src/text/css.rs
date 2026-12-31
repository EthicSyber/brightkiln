//! Styles as CSS declaration text ([`Style::to_css`], [`Style::from_css`]), as text layers' files, session scripts
//! and the C and Python APIs give them.

use super::style::{
    DecorationLine, DecorationStyle, DecorationThickness, Family, FontSize, FontStyle, FontWeight, Generic, Length,
    LineHeight, Rgba, Style, TextError,
};
use std::fmt::Write;

/// CSS's named colours (CSS Color 4), sorted by name.
pub(crate) const NAMED: [(&str, u32); 148] = [
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

/// `font-stretch`'s keywords, in percent.
const STRETCHES: [(&str, f32); 9] = [
    ("ultra-condensed", 50.0),
    ("extra-condensed", 62.5),
    ("condensed", 75.0),
    ("semi-condensed", 87.5),
    ("normal", 100.0),
    ("semi-expanded", 112.5),
    ("expanded", 125.0),
    ("extra-expanded", 150.0),
    ("ultra-expanded", 200.0),
];

/// One token of a declaration's value, with its byte offset in the whole text.
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// An identifier, lowercased for keywords (`raw` keeps its case, for family names).
    Ident {
        lower: String,
        raw: String,
    },
    /// A quoted string, its escapes resolved.
    Str(String),
    /// A number and its unit (lowercased; empty, `%`, `px`, ...).
    Num(f32, String),
    /// `#` and the digits after it.
    Hash(String),
    /// A function and its arguments.
    Func(String, Vec<(Tok, usize)>),
    Comma,
    Slash,
}

fn err(at: usize, msg: impl std::fmt::Display) -> TextError {
    TextError::new(format!("{msg} (at byte {at})"))
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '-' || !c.is_ascii()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii()
}

/// Reads tokens from `s[*i..]` up to its end or an unmatched `)` (for a function's arguments, `nested`), with
/// `base` added to offsets.
fn tokens(s: &str, i: &mut usize, base: usize, nested: bool, depth: u32) -> Result<Vec<(Tok, usize)>, TextError> {
    if depth > 4 {
        return Err(err(base + *i, "functions nested too deep"));
    }
    let b = s.as_bytes();
    let mut out = Vec::new();
    loop {
        while *i < b.len() && (b[*i] as char).is_ascii_whitespace() {
            *i += 1;
        }
        let at = base + *i;
        let Some(c) = s[*i..].chars().next() else {
            if nested {
                return Err(err(at, "a function is not closed with `)`"));
            }
            return Ok(out);
        };
        match c {
            ')' if nested => {
                *i += 1;
                return Ok(out);
            }
            ',' => {
                *i += 1;
                out.push((Tok::Comma, at));
            }
            '/' => {
                *i += 1;
                out.push((Tok::Slash, at));
            }
            '"' | '\'' => {
                *i += 1;
                let mut v = String::new();
                loop {
                    let Some(d) = s[*i..].chars().next() else { return Err(err(at, "a string is not closed")) };
                    *i += d.len_utf8();
                    if d == c {
                        break;
                    }
                    if d == '\\' {
                        v.push(escape(s, i, base)?);
                    } else if d == '\n' {
                        return Err(err(base + *i - 1, "a string holds a line break"));
                    } else {
                        v.push(d);
                    }
                }
                out.push((Tok::Str(v), at));
            }
            '#' => {
                *i += 1;
                let st = *i;
                while *i < b.len() && (b[*i] as char).is_ascii_alphanumeric() {
                    *i += 1;
                }
                out.push((Tok::Hash(s[st..*i].to_string()), at));
            }
            _ if c.is_ascii_digit()
                || c == '.'
                || ((c == '-' || c == '+')
                    && s[*i + 1..].chars().next().is_some_and(|d| d.is_ascii_digit() || d == '.')) =>
            {
                let st = *i;
                *i += 1;
                while *i < b.len() && ((b[*i] as char).is_ascii_digit() || b[*i] == b'.') {
                    *i += 1;
                }
                if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
                    let mut j = *i + 1;
                    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                        j += 1;
                    }
                    if j < b.len() && b[j].is_ascii_digit() {
                        *i = j;
                        while *i < b.len() && b[*i].is_ascii_digit() {
                            *i += 1;
                        }
                    }
                }
                let v: f32 = s[st..*i].parse().map_err(|_| err(at, format!("`{}` is not a number", &s[st..*i])))?;
                if !v.is_finite() {
                    return Err(err(at, format!("`{}` is out of range", &s[st..*i])));
                }
                let us = *i;
                if *i < b.len() && b[*i] == b'%' {
                    *i += 1;
                } else {
                    while *i < b.len() && (b[*i] as char).is_ascii_alphabetic() {
                        *i += 1;
                    }
                }
                out.push((Tok::Num(v, s[us..*i].to_ascii_lowercase()), at));
            }
            _ if is_ident_start(c) => {
                let st = *i;
                while let Some(d) = s[*i..].chars().next().filter(|&d| is_ident_char(d)) {
                    *i += d.len_utf8();
                }
                let raw = s[st..*i].to_string();
                let lower = raw.to_ascii_lowercase();
                if s[*i..].starts_with('(') {
                    *i += 1;
                    let args = tokens(s, i, base, true, depth + 1)?;
                    out.push((Tok::Func(lower, args), at));
                } else {
                    out.push((Tok::Ident { lower, raw }, at));
                }
            }
            _ => return Err(err(at, format!("unexpected `{c}`"))),
        }
    }
}

/// A string's escape after its `\`: one to six hex digits and an optional white space after them, or the
/// character itself.
fn escape(s: &str, i: &mut usize, base: usize) -> Result<char, TextError> {
    let at = base + *i;
    let b = s.as_bytes();
    let st = *i;
    while *i < b.len() && *i - st < 6 && b[*i].is_ascii_hexdigit() {
        *i += 1;
    }
    if *i > st {
        let v = u32::from_str_radix(&s[st..*i], 16).unwrap_or(u32::MAX);
        if *i < b.len() && (b[*i] == b' ' || b[*i] == b'\t' || b[*i] == b'\n') {
            *i += 1;
        }
        return char::from_u32(v).ok_or_else(|| err(at, "an escape is not a character"));
    }
    let Some(d) = s[*i..].chars().next() else { return Err(err(at, "a string ends in `\\`")) };
    if d == '\n' {
        return Err(err(at, "a string holds a line break"));
    }
    *i += d.len_utf8();
    Ok(d)
}

/// The declarations of `css`: each property's lowercased name, its value's tokens, and its offset.
/// A declaration: its property's lowercased name, its value's tokens and its offset.
type Decl = (String, Vec<(Tok, usize)>, usize);

fn declarations(css: &str) -> Result<Vec<Decl>, TextError> {
    let mut out = Vec::new();
    let b = css.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b';') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let at = i;
        let st = i;
        while i < b.len() && b[i] != b':' && b[i] != b';' {
            i += 1;
        }
        if i >= b.len() || b[i] != b':' {
            return Err(err(at, "a declaration has no `:`"));
        }
        let name = css[st..i].trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(err(at, format!("`{name}` is not a property name")));
        }
        i += 1;
        // the value: up to a `;` outside strings and brackets
        let vs = i;
        let (mut quote, mut depth) = (None::<u8>, 0i32);
        while i < b.len() {
            let c = b[i];
            match quote {
                Some(q) => {
                    if c == b'\\' {
                        i += 1;
                    } else if c == q {
                        quote = None;
                    }
                }
                None => match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b';' if depth <= 0 => break,
                    _ => {}
                },
            }
            i += 1;
        }
        let ve = i.min(b.len());
        let mut j = 0usize;
        let toks = tokens(&css[vs..ve], &mut j, vs, false, 0)?;
        if toks.is_empty() {
            return Err(err(at, format!("`{name}` has no value")));
        }
        out.push((name.to_ascii_lowercase(), toks, at));
    }
    Ok(out)
}

fn ident(t: &(Tok, usize)) -> Option<&str> {
    match &t.0 {
        Tok::Ident { lower, .. } => Some(lower),
        _ => None,
    }
}

/// One value of a single token.
fn single<'t>(name: &str, v: &'t [(Tok, usize)]) -> Result<&'t (Tok, usize), TextError> {
    match v {
        [t] => Ok(t),
        _ => Err(err(v.get(1).map_or(0, |t| t.1), format!("`{name}` takes one value"))),
    }
}

fn bad(name: &str, t: &(Tok, usize)) -> TextError {
    err(t.1, format!("not a value of `{name}`"))
}

/// A length: `px`, `em`, or (when `percent`) `%` as a factor of the font size; at least `min` when given.
fn length(name: &str, t: &(Tok, usize), min: Option<f32>) -> Result<Length, TextError> {
    let Tok::Num(v, unit) = &t.0 else { return Err(bad(name, t)) };
    if min.is_some_and(|m| *v < m) {
        return Err(err(t.1, format!("`{name}` is not negative")));
    }
    match unit.as_str() {
        "px" => Ok(Length::Px(*v)),
        "em" => Ok(Length::Em(*v)),
        "%" => Ok(Length::Em(*v / 100.0)),
        "" if *v == 0.0 => Ok(Length::Px(*v)),
        _ => Err(err(t.1, format!("`{name}` takes px, em or %"))),
    }
}

/// A colour channel of `rgb()`: a number 0 to 255 or a percentage, clamped.
fn channel(t: &(Tok, usize), alpha: bool) -> Result<f32, TextError> {
    let Tok::Num(v, unit) = &t.0 else { return Err(err(t.1, "a colour's channel is a number")) };
    let x = match (unit.as_str(), alpha) {
        ("%", _) => v / 100.0,
        ("", true) => *v,
        ("", false) => v / 255.0,
        _ => return Err(err(t.1, "a colour's channel is a number or a percentage")),
    };
    Ok(x.clamp(0.0, 1.0))
}

/// A sample of `color(srgb ...)`: a number 0 to 1 or a percentage, kept exactly.
fn sample(t: &(Tok, usize)) -> Result<f32, TextError> {
    let Tok::Num(v, unit) = &t.0 else { return Err(err(t.1, "a colour's sample is a number")) };
    let x = match unit.as_str() {
        "%" => v / 100.0,
        "" => *v,
        _ => return Err(err(t.1, "a colour's sample is a number or a percentage")),
    };
    if !(0.0..=1.0).contains(&x) {
        return Err(err(t.1, "a colour's samples are 0 to 1"));
    }
    Ok(x)
}

/// A colour (`None`: `currentcolor`, where `current` allows it).
fn color(name: &str, t: &(Tok, usize), current: bool) -> Result<Option<Rgba>, TextError> {
    let byte = |v: u32| v as f32 / 255.0;
    match &t.0 {
        Tok::Hash(h) => {
            let d: Vec<u32> = h.chars().map(|c| c.to_digit(16)).collect::<Option<_>>().ok_or_else(|| bad(name, t))?;
            let px = match d.len() {
                3 | 4 => d.iter().map(|v| byte(v * 17)).collect::<Vec<_>>(),
                6 | 8 => d.chunks(2).map(|p| byte(p[0] * 16 + p[1])).collect(),
                _ => return Err(err(t.1, "a hex colour has 3, 4, 6 or 8 digits")),
            };
            Ok(Some([px[0], px[1], px[2], px.get(3).copied().unwrap_or(1.0)]))
        }
        Tok::Ident { lower, .. } => match lower.as_str() {
            "transparent" => Ok(Some([0.0; 4])),
            "currentcolor" if current => Ok(None),
            n => match NAMED.binary_search_by(|e| e.0.cmp(n)) {
                Ok(k) => {
                    let v = NAMED[k].1;
                    Ok(Some([byte(v >> 16), byte((v >> 8) & 255), byte(v & 255), 1.0]))
                }
                Err(_) => Err(err(t.1, format!("`{n}` is not a colour"))),
            },
        },
        Tok::Func(f, args) if f == "rgb" || f == "rgba" => {
            let commas = args.iter().any(|a| a.0 == Tok::Comma);
            let vals: Vec<&(Tok, usize)> = args.iter().filter(|a| a.0 != Tok::Comma && a.0 != Tok::Slash).collect();
            let slash = args.iter().filter(|a| a.0 == Tok::Slash).count();
            let ok = if commas {
                slash == 0 && args.len() == 2 * vals.len() - 1 && (3..=4).contains(&vals.len())
            } else {
                (vals.len() == 3 && slash == 0) || (vals.len() == 4 && slash == 1 && args[3].0 == Tok::Slash)
            };
            if !ok {
                return Err(err(t.1, "rgb() takes three channels and an optional alpha"));
            }
            let a = match vals.get(3) {
                Some(v) => channel(v, true)?,
                None => 1.0,
            };
            Ok(Some([channel(vals[0], false)?, channel(vals[1], false)?, channel(vals[2], false)?, a]))
        }
        Tok::Func(f, args) if f == "color" => {
            let space = args.first().and_then(ident);
            if space != Some("srgb") {
                return Err(err(t.1, "color() takes the srgb space only"));
            }
            let rest = &args[1..];
            let (rgb, a) = match rest {
                [r, g, b] => ([r, g, b], None),
                [r, g, b, (Tok::Slash, _), a] => ([r, g, b], Some(a)),
                _ => return Err(err(t.1, "color(srgb r g b / a) takes three samples and an optional alpha")),
            };
            let a = a.map_or(Ok(1.0), sample)?;
            Ok(Some([sample(rgb[0])?, sample(rgb[1])?, sample(rgb[2])?, a]))
        }
        _ => Err(bad(name, t)),
    }
}

/// A `font-family` list.
fn families(v: &[(Tok, usize)]) -> Result<Vec<Family>, TextError> {
    let mut out = Vec::new();
    let mut groups: Vec<(&[(Tok, usize)], usize)> = Vec::new();
    let mut st = 0usize;
    for (k, t) in v.iter().enumerate() {
        if t.0 == Tok::Comma {
            groups.push((&v[st..k], t.1));
            st = k + 1;
        }
    }
    groups.push((&v[st..], v.last().map_or(0, |t| t.1)));
    for (part, comma) in groups {
        let at = part.first().map_or(comma, |t| t.1);
        match part {
            [] => return Err(err(at, "an empty entry in `font-family`")),
            [(Tok::Str(s), _)] => {
                if s.is_empty() {
                    return Err(err(at, "an empty family name"));
                }
                out.push(Family::Named(s.clone()));
            }
            [(Tok::Ident { lower, raw }, _)] if Generic::from_keyword(lower).is_some() => {
                out.push(Family::Generic(Generic::from_keyword(raw).unwrap_or(Generic::SansSerif)));
            }
            _ => {
                let mut names = Vec::new();
                for t in part {
                    match &t.0 {
                        Tok::Ident { raw, .. } => names.push(raw.as_str()),
                        _ => return Err(err(t.1, "a family name is quoted or made of identifiers")),
                    }
                }
                out.push(Family::Named(names.join(" ")));
            }
        }
    }
    Ok(out)
}

/// Reads `text-decoration`'s shorthand into `s`: its line keywords, style, colour and thickness in any order.
fn decoration_shorthand(s: &mut Style, v: &[(Tok, usize)]) -> Result<(), TextError> {
    let name = "text-decoration";
    let mut line: Option<DecorationLine> = None;
    let (mut style, mut col, mut thick) = (None, None, None);
    for t in v {
        let id = ident(t);
        let is_line = matches!(id, Some("none" | "underline" | "overline" | "line-through"));
        if is_line {
            let l = line.get_or_insert(DecorationLine::none());
            match id {
                Some("underline") => l.underline = true,
                Some("overline") => l.overline = true,
                Some("line-through") => l.line_through = true,
                _ => {}
            }
        } else if let Some(st) = id.and_then(decoration_style) {
            if style.replace(st).is_some() {
                return Err(err(t.1, "`text-decoration` gives a style twice"));
            }
        } else if matches!(id, Some("auto" | "from-font")) || matches!(t.0, Tok::Num(..)) {
            if thick.replace(thickness(t)?).is_some() {
                return Err(err(t.1, "`text-decoration` gives a thickness twice"));
            }
        } else {
            let c = color(name, t, true)?;
            if col.replace(c).is_some() {
                return Err(err(t.1, "`text-decoration` gives a colour twice"));
            }
        }
    }
    s.text_decoration_line = Some(line.unwrap_or(DecorationLine::none()));
    s.text_decoration_style = Some(style.unwrap_or_default());
    s.text_decoration_color = col.flatten();
    s.text_decoration_thickness = Some(thick.unwrap_or_default());
    Ok(())
}

fn decoration_style(k: &str) -> Option<DecorationStyle> {
    Some(match k {
        "solid" => DecorationStyle::Solid,
        "double" => DecorationStyle::Double,
        "dotted" => DecorationStyle::Dotted,
        "dashed" => DecorationStyle::Dashed,
        "wavy" => DecorationStyle::Wavy,
        _ => return None,
    })
}

fn thickness(t: &(Tok, usize)) -> Result<DecorationThickness, TextError> {
    match ident(t) {
        Some("auto") => Ok(DecorationThickness::Auto),
        Some("from-font") => Ok(DecorationThickness::FromFont),
        _ => Ok(DecorationThickness::Length(length("text-decoration-thickness", t, Some(0.0))?)),
    }
}

impl Style {
    /// The style as CSS declarations (`font-size: 24px; font-weight: 700; color: #cc0000`), one per field set, in
    /// the order of [`Style`]'s fields, longhands only; an empty string when no field is set. Numbers are written
    /// as the shortest decimals that read back to the same `f32`, colours as `#rrggbb` (`#rrggbbaa`) when each
    /// sample is a whole number of 255ths, else as `color(srgb r g b / a)`, family names quoted. Every style whose
    /// values [`Style::from_css`] accepts reads back equal ([`Style::is_valid`]).
    ///
    /// ```
    /// use brightkiln::text::{FontWeight, Style};
    ///
    /// let s = Style::new().family("Inter, sans-serif").size_px(24.0).weight(FontWeight::bold()).color([0.8, 0.0, 0.0, 1.0]);
    /// assert_eq!(s.to_css(), "font-family: \"Inter\", sans-serif; font-size: 24px; font-weight: 700; color: #cc0000");
    /// assert_eq!(Style::from_css(&s.to_css()).unwrap(), s);
    /// ```
    pub fn to_css(&self) -> String {
        let mut o = String::new();
        let mut decl = |name: &str, value: String| {
            if !o.is_empty() {
                o.push_str("; ");
            }
            let _ = write!(o, "{name}: {value}");
        };
        if let Some(list) = &self.font_family {
            let v: Vec<String> = list
                .iter()
                .map(|f| match f {
                    Family::Generic(g) => g.keyword().to_string(),
                    Family::Named(n) => quote(n),
                })
                .collect();
            decl("font-family", v.join(", "));
        }
        if let Some(sz) = self.font_size {
            decl(
                "font-size",
                match sz {
                    FontSize::Px(v) => format!("{v}px"),
                    FontSize::Em(v) => format!("{v}em"),
                },
            );
        }
        if let Some(w) = self.font_weight {
            decl(
                "font-weight",
                match w {
                    FontWeight::Absolute(v) => format!("{v}"),
                    FontWeight::Bolder => "bolder".into(),
                    FontWeight::Lighter => "lighter".into(),
                },
            );
        }
        if let Some(st) = self.font_style {
            decl(
                "font-style",
                match st {
                    FontStyle::Normal => "normal".into(),
                    FontStyle::Italic => "italic".into(),
                    FontStyle::Oblique(a) => format!("oblique {a}deg"),
                },
            );
        }
        if let Some(v) = self.font_stretch {
            decl("font-stretch", format!("{v}%"));
        }
        if let Some(c) = self.color {
            decl("color", color_css(c));
        }
        if let Some(lh) = self.line_height {
            decl(
                "line-height",
                match lh {
                    LineHeight::Normal => "normal".into(),
                    LineHeight::Number(v) => format!("{v}"),
                    LineHeight::Length(l) => length_css(l),
                },
            );
        }
        if let Some(l) = self.letter_spacing {
            decl("letter-spacing", length_css(l));
        }
        if let Some(l) = self.text_decoration_line {
            let mut parts = Vec::new();
            if l.underline {
                parts.push("underline");
            }
            if l.overline {
                parts.push("overline");
            }
            if l.line_through {
                parts.push("line-through");
            }
            decl("text-decoration-line", if parts.is_empty() { "none".into() } else { parts.join(" ") });
        }
        if let Some(c) = self.text_decoration_color {
            decl("text-decoration-color", color_css(c));
        }
        if let Some(st) = self.text_decoration_style {
            let k = match st {
                DecorationStyle::Solid => "solid",
                DecorationStyle::Double => "double",
                DecorationStyle::Dotted => "dotted",
                DecorationStyle::Dashed => "dashed",
                DecorationStyle::Wavy => "wavy",
            };
            decl("text-decoration-style", k.into());
        }
        if let Some(t) = self.text_decoration_thickness {
            decl(
                "text-decoration-thickness",
                match t {
                    DecorationThickness::Auto => "auto".into(),
                    DecorationThickness::FromFont => "from-font".into(),
                    DecorationThickness::Length(l) => length_css(l),
                },
            );
        }
        o
    }

    /// A style from CSS declarations (`prop: value`, separated by `;`): `font-family`, `font-size`, `font-weight`,
    /// `font-style`, `font-stretch`, `color`, `line-height`, `letter-spacing`, `text-decoration-line`,
    /// `-color`, `-style`, `-thickness` and the `text-decoration` shorthand. Property names and keywords are
    /// ASCII case-insensitive; a property given twice takes its last value.
    ///
    /// Read strictly, unlike a browser: an unknown property, a value that is not one of the property's, a
    /// negative size, line height or thickness, a weight outside 1 to 1000, an oblique angle outside −90° to 90°
    /// and a `color(srgb ...)` sample outside 0 to 1 are errors that give the byte offset where they are. Values:
    /// lengths in `px`, `em` and `%` (of the font size; for `font-size`, of the parent's), unitless `line-height`
    /// factors, `font-stretch` as a percentage or a keyword, weights as numbers, `normal`, `bold`, `bolder`,
    /// `lighter`, `font-style: oblique <angle>deg`, colours as `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()` and
    /// `rgba()` (channels clamped to 0 to 255), `color(srgb r g b / a)`, the 148 named colours, `transparent` and
    /// (for the decoration's colour) `currentcolor`. Family names are quoted strings (with CSS's escapes) or runs
    /// of identifiers; the generic families are keywords.
    pub fn from_css(css: &str) -> Result<Style, TextError> {
        let mut s = Style::new();
        for (name, v, at) in declarations(css)? {
            let n = name.as_str();
            match n {
                "font-family" => s.font_family = Some(families(&v)?),
                "font-size" => {
                    let t = single(n, &v)?;
                    s.font_size = Some(match length(n, t, Some(0.0))? {
                        Length::Px(p) => FontSize::Px(p),
                        Length::Em(e) => FontSize::Em(e),
                    });
                }
                "font-weight" => {
                    let t = single(n, &v)?;
                    s.font_weight = Some(match (&t.0, ident(t)) {
                        (_, Some("normal")) => FontWeight::normal(),
                        (_, Some("bold")) => FontWeight::bold(),
                        (_, Some("bolder")) => FontWeight::Bolder,
                        (_, Some("lighter")) => FontWeight::Lighter,
                        (Tok::Num(w, u), _) if u.is_empty() => {
                            if !(1.0..=1000.0).contains(w) {
                                return Err(err(t.1, "a weight is 1 to 1000"));
                            }
                            FontWeight::Absolute(*w)
                        }
                        _ => return Err(bad(n, t)),
                    });
                }
                "font-style" => {
                    s.font_style = Some(match v.as_slice() {
                        [t] => match ident(t) {
                            Some("normal") => FontStyle::Normal,
                            Some("italic") => FontStyle::Italic,
                            Some("oblique") => FontStyle::oblique(),
                            _ => return Err(bad(n, t)),
                        },
                        [t, a] if ident(t) == Some("oblique") => match &a.0 {
                            Tok::Num(d, u) if u == "deg" || (u.is_empty() && *d == 0.0) => {
                                if !(-90.0..=90.0).contains(d) {
                                    return Err(err(a.1, "an oblique angle is -90deg to 90deg"));
                                }
                                FontStyle::Oblique(*d)
                            }
                            _ => return Err(bad(n, a)),
                        },
                        _ => return Err(err(at, "`font-style` takes a keyword and an optional angle")),
                    });
                }
                "font-stretch" => {
                    let t = single(n, &v)?;
                    s.font_stretch = Some(match (&t.0, ident(t)) {
                        (_, Some(k)) => STRETCHES.iter().find(|e| e.0 == k).map(|e| e.1).ok_or_else(|| bad(n, t))?,
                        (Tok::Num(p, u), _) if u == "%" => {
                            if *p < 0.0 {
                                return Err(err(t.1, "`font-stretch` is not negative"));
                            }
                            *p
                        }
                        _ => return Err(bad(n, t)),
                    });
                }
                "color" => s.color = color(n, single(n, &v)?, false)?,
                "line-height" => {
                    let t = single(n, &v)?;
                    s.line_height = Some(match (&t.0, ident(t)) {
                        (_, Some("normal")) => LineHeight::Normal,
                        (Tok::Num(f, u), _) if u.is_empty() => {
                            if *f < 0.0 {
                                return Err(err(t.1, "`line-height` is not negative"));
                            }
                            LineHeight::Number(*f)
                        }
                        _ => LineHeight::Length(length(n, t, Some(0.0))?),
                    });
                }
                "letter-spacing" => {
                    let t = single(n, &v)?;
                    s.letter_spacing = Some(match ident(t) {
                        Some("normal") => Length::Px(0.0),
                        _ => length(n, t, None)?,
                    });
                }
                "text-decoration-line" => {
                    let mut l = DecorationLine::none();
                    if !(v.len() == 1 && ident(&v[0]) == Some("none")) {
                        for t in &v {
                            let slot = match ident(t) {
                                Some("underline") => &mut l.underline,
                                Some("overline") => &mut l.overline,
                                Some("line-through") => &mut l.line_through,
                                _ => return Err(bad(n, t)),
                            };
                            if std::mem::replace(slot, true) {
                                return Err(err(t.1, "a decoration line given twice"));
                            }
                        }
                    }
                    s.text_decoration_line = Some(l);
                }
                "text-decoration-color" => s.text_decoration_color = color(n, single(n, &v)?, true)?,
                "text-decoration-style" => {
                    let t = single(n, &v)?;
                    s.text_decoration_style = Some(ident(t).and_then(decoration_style).ok_or_else(|| bad(n, t))?);
                }
                "text-decoration-thickness" => s.text_decoration_thickness = Some(thickness(single(n, &v)?)?),
                "text-decoration" => decoration_shorthand(&mut s, &v)?,
                _ => return Err(err(at, format!("`{n}` is not a property brightkiln's styles have"))),
            }
        }
        Ok(s)
    }

    /// Whether the style reads back from its CSS text as itself ([`Style::to_css`]): every number finite and in
    /// the range [`Style::from_css`] accepts, colours' samples 0 to 1, family names not empty.
    pub fn is_valid(&self) -> bool {
        Style::from_css(&self.to_css()).is_ok_and(|s| s == *self)
    }
}

/// A family name as a CSS string.
fn quote(n: &str) -> String {
    let mut o = String::from("\"");
    for c in n.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            c if c.is_control() => {
                let _ = write!(o, "\\{:x} ", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn length_css(l: Length) -> String {
    match l {
        Length::Px(v) => format!("{v}px"),
        Length::Em(v) => format!("{v}em"),
    }
}

/// A colour: `#rrggbb(aa)` when every sample is a whole number of 255ths, else `color(srgb ...)`.
fn color_css(c: Rgba) -> String {
    let as_byte = |v: f32| {
        let n = (v * 255.0).round();
        ((0.0..=255.0).contains(&n) && n / 255.0 == v).then_some(n as u8)
    };
    let bytes: Option<Vec<u8>> = c.iter().map(|&v| as_byte(v)).collect();
    match bytes {
        Some(b) if b[3] == 255 => format!("#{:02x}{:02x}{:02x}", b[0], b[1], b[2]),
        Some(b) => format!("#{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]),
        None if c[3] == 1.0 => format!("color(srgb {} {} {})", c[0], c[1], c[2]),
        None => format!("color(srgb {} {} {} / {})", c[0], c[1], c[2], c[3]),
    }
}

#[cfg(test)]
#[path = "css_tests.rs"]
mod tests;
