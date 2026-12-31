//! What HTML's old attributes say about looks: `bgcolor`, `width`, `<font size>`. The attributes with a few words to choose
//! from are in `html.css`.

use super::color::{hex, Color, Paint, Space};
use super::math::Unit;
use super::props::{id, Id, Val};
use crate::data::{HtmlNamespace, Node};
use crate::text::Family;
use std::sync::Arc;

fn html<'a>(node: Node<'a>) -> Option<&'a str> {
    node.name().filter(|_| node.html_namespace() == Some(HtmlNamespace::Html))
}

/// The nearest `<table>` that a cell is in.
fn table_of<'a>(cell: Node<'a>) -> Option<Node<'a>> {
    let mut at = cell.parent()?;
    for _ in 0..3 {
        match html(at)? {
            "table" => return Some(at),
            "tr" | "tbody" | "thead" | "tfoot" => at = at.parent()?,
            _ => return None,
        }
    }
    None
}

/// The values that an element's attributes give it.
pub(super) fn of(node: Node) -> Vec<(Id, Val)> {
    let mut out: Vec<(Id, Val)> = Vec::new();
    let Some(name) = html(node) else { return out };
    let mut set = |names: &[&str], v: Option<Val>| {
        if let Some(v) = v {
            out.extend(names.iter().filter_map(|n| id(n)).map(|i| (i, v.clone())));
        }
    };
    let attr = |n: &str| node.attr(n);
    let size = |n: &str, zero: bool| attr(n).and_then(|t| dimension(t, zero));
    let px = |v: u32| Val::Is(f64::from(v), Unit::Px);
    let whole = |n: &str| attr(n).and_then(whole_number);
    const X: &[&str] = &["margin-left", "margin-right"];
    const Y: &[&str] = &["margin-top", "margin-bottom"];
    const BORDER: [&str; 4] = ["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"];
    let cell = matches!(name, "td" | "th");
    if cell || matches!(name, "body" | "table" | "thead" | "tbody" | "tfoot" | "tr") {
        set(&["background-color"], attr("bgcolor").and_then(color));
        let picture = attr("background").map(str::trim).filter(|u| !u.is_empty());
        set(&["background-image"], picture.map(|u| Val::List(vec![Val::Url(u.into())].into())));
    }
    match name {
        "body" => {
            set(&["color"], attr("text").and_then(color));
            for (side, names) in [
                ("margin-top", ["marginheight", "topmargin"]),
                ("margin-bottom", ["marginheight", "bottommargin"]),
                ("margin-left", ["marginwidth", "leftmargin"]),
                ("margin-right", ["marginwidth", "rightmargin"]),
            ] {
                set(&[side], names.iter().find_map(|n| attr(n)).and_then(whole_number).map(px));
            }
        }
        "table" => {
            set(&["width"], size("width", false));
            set(&["height"], size("height", true));
            let gap = whole("cellspacing").map(px);
            set(&["border-spacing"], gap.map(|g| Val::Row(vec![g.clone(), g].into())));
            let border = attr("border").map(|b| whole_number(b).unwrap_or(1));
            set(&BORDER, border.map(px));
            set(
                &["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"],
                match border {
                    Some(b) if b > 0 && attr("rules").is_none() && attr("frame").is_none() => Some(Val::Key("outset")),
                    _ => None,
                },
            );
            set(
                &["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"],
                attr("bordercolor").and_then(color),
            );
        }
        "thead" | "tbody" | "tfoot" | "tr" => set(&["height"], size("height", true)),
        "td" | "th" => {
            set(&["width"], size("width", false));
            set(&["height"], size("height", false));
            if let Some(t) = table_of(node) {
                let pad = t.attr("cellpadding").and_then(whole_number).map(px);
                set(&["padding-top", "padding-right", "padding-bottom", "padding-left"], pad);
                let border = t.attr("border").map_or(0, |b| whole_number(b).unwrap_or(1));
                if border > 0 && t.attr("rules").is_none() {
                    set(&BORDER, Some(px(1)));
                    let styles = ["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"];
                    set(&styles, Some(Val::Key("inset")));
                }
            }
        }
        "col" | "colgroup" => set(&["width"], size("width", true)),
        "hr" => {
            let paint = attr("color").and_then(color);
            set(&["color"], paint);
            set(&["width"], size("width", true));
            if let Some(n) = whole("size") {
                if attr("color").is_some() || attr("noshade").is_some() {
                    set(&BORDER, Some(Val::Is(f64::from(n) / 2.0, Unit::Px)));
                } else if n == 1 {
                    set(&["border-bottom-width"], Some(px(0)));
                } else if n > 1 {
                    set(&["height"], Some(px(n - 2)));
                }
            }
        }
        "font" => {
            set(&["color"], attr("color").and_then(color));
            set(&["font-size"], attr("size").and_then(font_size));
            set(
                &["font-family"],
                attr("face").map(Family::parse_list).filter(|l| !l.is_empty()).map(|l| Val::Families(Arc::from(l))),
            );
        }
        "img" | "object" | "embed" | "iframe" | "video" | "canvas" | "marquee" | "input" => {
            let image = name == "input" && attr("type").is_some_and(|t| t.eq_ignore_ascii_case("image"));
            if name == "input" && !image {
                return out;
            }
            if name != "canvas" {
                set(&["width"], size("width", true));
                set(&["height"], size("height", true));
            }
            if !matches!(name, "iframe" | "video" | "canvas") {
                set(X, size("hspace", true));
                set(Y, size("vspace", true));
            }
            if matches!(name, "img" | "object") || image {
                if let Some(b) = whole("border") {
                    set(&BORDER, Some(px(b)));
                    let styles = ["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"];
                    set(&styles, Some(Val::Key("solid")));
                }
            }
            if matches!(name, "img" | "video" | "canvas") || image {
                let side = |n| match size(n, true) {
                    Some(Val::Is(v, Unit::Px)) => Some(Val::Is(v, Unit::One)),
                    _ => None,
                };
                let ratio = side("width").zip(side("height"));
                set(
                    &["aspect-ratio"],
                    ratio.map(|(w, h)| Val::Row(vec![Val::Key("auto"), w, Val::Key("/"), h].into())),
                );
            }
        }
        _ => {}
    }
    out
}

/// HTML's rules for parsing non-negative integers.
fn whole_number(text: &str) -> Option<u32> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0C']);
    let t = t.strip_prefix('+').unwrap_or(t);
    let (t, minus) = t.strip_prefix('-').map_or((t, false), |t| (t, true));
    let len = t.bytes().take_while(u8::is_ascii_digit).count();
    let n = t.get(..len).filter(|t| !t.is_empty())?.parse::<u32>().unwrap_or(u32::MAX).min(33_554_432);
    (!minus || n == 0).then_some(n)
}

/// HTML's rules for parsing dimension values: `120`, `50%`.
fn dimension(text: &str, zero: bool) -> Option<Val> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0C']);
    let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
    let mut len = digits(t);
    if len == 0 {
        return None;
    }
    if t[len..].starts_with('.') {
        len += 1 + digits(&t[len + 1..]);
    }
    let v: f64 = t[..len].trim_end_matches('.').parse().ok()?;
    if v == 0.0 && !zero {
        return None;
    }
    let unit = if t[len..].starts_with('%') { Unit::Percent } else { Unit::Px };
    Some(Val::Is(v.min(33_554_432.0), unit))
}

/// HTML's rules for parsing a legacy colour value, which make a colour of nearly anything.
fn color(text: &str) -> Option<Val> {
    let t = text.trim_matches([' ', '\t', '\n', '\r', '\x0C']);
    if t.is_empty() || t.eq_ignore_ascii_case("transparent") {
        return None;
    }
    let paint = |c: Color| Some(Val::Color(Paint::Is(c)));
    let named = crate::text::css::NAMED;
    if let Ok(i) = named.binary_search_by(|e| e.0.cmp(t.to_ascii_lowercase().as_str())) {
        return paint(Color::from_rgba(named[i].1 << 8 | 0xff));
    }
    if t.len() == 4 && t.starts_with('#') {
        if let Some(c) = hex(&t[1..]) {
            return paint(c);
        }
    }
    // (a character past U+FFFF is two)
    let mut d: Vec<u8> = Vec::new();
    for c in t.chars() {
        match c {
            c if c as u32 > 0xFFFF => d.extend(*b"00"),
            c if c.is_ascii_hexdigit() || c == '#' && d.is_empty() => d.push(c as u8),
            _ => d.push(b'0'),
        }
        if d.len() >= 128 {
            d.truncate(128);
            break;
        }
    }
    if d.first() == Some(&b'#') {
        d.remove(0);
    }
    while d.is_empty() || !d.len().is_multiple_of(3) {
        d.push(b'0');
    }
    let mut parts: Vec<&[u8]> = d.chunks(d.len() / 3).collect();
    if let Some(cut) = parts[0].len().checked_sub(8) {
        parts.iter_mut().for_each(|p| *p = &p[cut..]);
    }
    while parts[0].len() > 2 && parts.iter().all(|p| p[0] == b'0') {
        parts.iter_mut().for_each(|p| *p = &p[1..]);
    }
    let digit = |b: u8| f32::from((b as char).to_digit(16).unwrap_or(0) as u8);
    let one = |p: &[u8]| match p {
        [a] => digit(*a),
        [a, b, ..] => digit(*a) * 16.0 + digit(*b),
        [] => 0.0,
    };
    let c = [one(parts[0]), one(parts[1]), one(parts[2])].map(|v| v / 255.0);
    paint(Color { space: Space::Rgb, c, alpha: 1.0 })
}

/// `<font size>`: 1 to 7, or more or less than 3.
fn font_size(text: &str) -> Option<Val> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0C']);
    let (sign, t) = match t.as_bytes().first()? {
        b'+' => (1, &t[1..]),
        b'-' => (-1, &t[1..]),
        _ => (0, t),
    };
    let len = t.bytes().take_while(u8::is_ascii_digit).count();
    let n = t.get(..len).filter(|t| !t.is_empty())?.parse::<i64>().unwrap_or(i64::from(i32::MAX));
    let n = if sign == 0 { n } else { 3 + sign * n };
    Some(Val::Key(match n.clamp(1, 7) {
        1 => "x-small",
        2 => "small",
        3 => "medium",
        4 => "large",
        5 => "x-large",
        6 => "xx-large",
        _ => "xxx-large",
    }))
}
