//! Shorthands: one declaration that sets several properties.

use super::super::parse::Component;
use super::super::token::Token;
use super::color::Paint;
use super::math::Unit;
use super::props::*;

/// What a shorthand sets: each property, and its value if the shorthand's does not say it, which is where it starts.
type Parts = Vec<(&'static str, Option<Val>)>;

/// The four sides' properties, and those with two ends.
const FOURS: &[(&str, [&str; 4])] = &[
    ("margin", ["margin-top", "margin-right", "margin-bottom", "margin-left"]),
    ("padding", ["padding-top", "padding-right", "padding-bottom", "padding-left"]),
    ("inset", ["top", "right", "bottom", "left"]),
    ("border-width", ["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"]),
    ("border-style", ["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"]),
    ("border-color", ["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"]),
];
const TWOS: &[(&str, [&str; 2])] = &[
    ("margin-block", ["margin-block-start", "margin-block-end"]),
    ("margin-inline", ["margin-inline-start", "margin-inline-end"]),
    ("padding-block", ["padding-block-start", "padding-block-end"]),
    ("padding-inline", ["padding-inline-start", "padding-inline-end"]),
    ("inset-block", ["inset-block-start", "inset-block-end"]),
    ("inset-inline", ["inset-inline-start", "inset-inline-end"]),
    ("border-block-width", ["border-block-start-width", "border-block-end-width"]),
    ("border-inline-width", ["border-inline-start-width", "border-inline-end-width"]),
    ("border-block-style", ["border-block-start-style", "border-block-end-style"]),
    ("border-inline-style", ["border-inline-start-style", "border-inline-end-style"]),
    ("border-block-color", ["border-block-start-color", "border-block-end-color"]),
    ("border-inline-color", ["border-inline-start-color", "border-inline-end-color"]),
    ("overflow", ["overflow-x", "overflow-y"]),
    ("gap", ["row-gap", "column-gap"]),
];
/// A width, a style and a colour in any order, for one or more sides.
const LINES: &[(&str, &[&str])] = &[
    (
        "border",
        &[
            "border-top-width",
            "border-top-style",
            "border-top-color",
            "border-right-width",
            "border-right-style",
            "border-right-color",
            "border-bottom-width",
            "border-bottom-style",
            "border-bottom-color",
            "border-left-width",
            "border-left-style",
            "border-left-color",
        ],
    ),
    ("border-top", &["border-top-width", "border-top-style", "border-top-color"]),
    ("border-right", &["border-right-width", "border-right-style", "border-right-color"]),
    ("border-bottom", &["border-bottom-width", "border-bottom-style", "border-bottom-color"]),
    ("border-left", &["border-left-width", "border-left-style", "border-left-color"]),
    (
        "border-block",
        &[
            "border-block-start-width",
            "border-block-start-style",
            "border-block-start-color",
            "border-block-end-width",
            "border-block-end-style",
            "border-block-end-color",
        ],
    ),
    (
        "border-inline",
        &[
            "border-inline-start-width",
            "border-inline-start-style",
            "border-inline-start-color",
            "border-inline-end-width",
            "border-inline-end-style",
            "border-inline-end-color",
        ],
    ),
    ("border-block-start", &["border-block-start-width", "border-block-start-style", "border-block-start-color"]),
    ("border-block-end", &["border-block-end-width", "border-block-end-style", "border-block-end-color"]),
    ("border-inline-start", &["border-inline-start-width", "border-inline-start-style", "border-inline-start-color"]),
    ("border-inline-end", &["border-inline-end-width", "border-inline-end-style", "border-inline-end-color"]),
    ("outline", &["outline-width", "outline-style", "outline-color"]),
];
/// The others.
const OTHERS: &[(&str, &[&str])] = &[
    (
        "border-radius",
        &[
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ],
    ),
    (
        "font",
        &["font-style", "font-variant-caps", "font-weight", "font-stretch", "font-size", "line-height", "font-family"],
    ),
    ("font-variant", &["font-variant-caps"]),
    (
        "text-decoration",
        &["text-decoration-line", "text-decoration-style", "text-decoration-color", "text-decoration-thickness"],
    ),
    ("list-style", &["list-style-position", "list-style-image", "list-style-type"]),
    (
        "background",
        &[
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
            "background-attachment",
            "background-origin",
            "background-clip",
            "background-color",
        ],
    ),
    ("flex", &["flex-grow", "flex-shrink", "flex-basis"]),
    ("flex-flow", &["flex-direction", "flex-wrap"]),
    ("place-content", &["align-content", "justify-content"]),
    ("place-items", &["align-items", "justify-items"]),
    ("place-self", &["align-self", "justify-self"]),
    ("white-space", &["white-space-collapse", "text-wrap-mode"]),
    ("text-wrap", &["text-wrap-mode", "text-wrap-style"]),
];

/// The properties that a shorthand sets.
pub(super) fn sets(name: &str) -> Option<&'static [&'static str]> {
    if let Some(s) = FOURS.iter().find(|s| s.0 == name) {
        return Some(&s.1);
    }
    if let Some(s) = TWOS.iter().find(|s| s.0 == name) {
        return Some(&s.1);
    }
    LINES.iter().chain(OTHERS).find(|s| s.0 == name).map(|s| s.1)
}

/// A shorthand's value from those of the properties it sets. Empty if it cannot say them, and `None` for one that is not written.
pub(super) fn write(name: &str, parts: &[&str]) -> Option<String> {
    let some = |all: &[&str]| all.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let line = |p: &[&str]| if p.chunks(3).all(|c| c == &p[..3]) { p[..3].join(" ") } else { String::new() };
    if LINES.iter().any(|s| s.0 == name) && parts.len() >= 3 {
        return Some(line(parts));
    }
    Some(match (name, parts) {
        ("background", _) => return None,
        ("white-space", ["collapse", "wrap"]) => "normal".into(),
        ("white-space", ["preserve", "nowrap"]) => "pre".into(),
        ("white-space", ["preserve", "wrap"]) => "pre-wrap".into(),
        ("white-space", ["preserve-breaks", "wrap"]) => "pre-line".into(),
        ("white-space", [a, "wrap"]) => a.to_string(),
        ("white-space", ["collapse", b]) => b.to_string(),
        ("text-wrap", ["wrap", "auto"]) => "wrap".into(),
        ("text-wrap", [a, "auto"]) => a.to_string(),
        ("text-wrap", ["wrap", b]) => b.to_string(),
        ("flex-flow" | "flex" | "list-style" | "white-space" | "text-wrap", l) => l.join(" "),
        ("text-decoration", [line, style, color, thick]) => {
            let own = |v: &'static str, p: &&str| if *p == v { "" } else { *p }.to_string();
            let l = [own("none", line), own("auto", thick), own("solid", style), color.to_string()];
            let l = some(&l.iter().map(String::as_str).collect::<Vec<_>>());
            if l.is_empty() {
                "none".into()
            } else {
                l
            }
        }
        ("font", [style, caps, weight, stretch, size, line, family]) => {
            let widths = [
                "ultra-condensed",
                "extra-condensed",
                "condensed",
                "semi-condensed",
                "",
                "semi-expanded",
                "expanded",
                "extra-expanded",
                "ultra-expanded",
            ];
            let at = ["50%", "62.5%", "75%", "87.5%", "100%", "112.5%", "125%", "150%", "200%"]
                .iter()
                .position(|w| w == stretch);
            let (Some(stretch), "normal" | "small-caps") = (at.map(|i| widths[i]), *caps) else {
                return Some(String::new());
            };
            let not = |v: &str, p: &'_ str| if p == v { String::new() } else { p.to_string() };
            let size = if *line == "normal" { size.to_string() } else { format!("{size} / {line}") };
            let l = [
                not("normal", style),
                not("normal", caps),
                not("400", weight),
                stretch.into(),
                size,
                family.to_string(),
            ];
            some(&l.iter().map(String::as_str).collect::<Vec<_>>())
        }
        ("border-radius", [a, b, c, d]) => {
            let two =
                |p: &&str| match p.split_once(' ') {
                    // (in `calc(1px + 2%)` there are spaces too)
                    Some(_) if !p.contains('(') => p.split_once(' ').map(|(x, y)| (x.to_string(), y.to_string())),
                    None => Some((p.to_string(), p.to_string())),
                    _ => {
                        let mut depth = 0;
                        let at = p.char_indices().find(|(_, c)| {
                            depth += i32::from(*c == '(') - i32::from(*c == ')');
                            *c == ' ' && depth == 0
                        });
                        Some(at.map_or((p.to_string(), p.to_string()), |(i, _)| {
                            (p[..i].to_string(), p[i + 1..].to_string())
                        }))
                    }
                };
            let l: Vec<(String, String)> = [a, b, c, d].into_iter().filter_map(two).collect();
            let across = sides(&l.iter().map(|p| p.0.as_str()).collect::<Vec<_>>());
            let down = sides(&l.iter().map(|p| p.1.as_str()).collect::<Vec<_>>());
            if across == down {
                across
            } else {
                format!("{across} / {down}")
            }
        }
        (_, l) => sides(l),
    })
}

/// Two or four values, without those at the end that go without saying.
fn sides(l: &[&str]) -> String {
    match l {
        [a, b] if a == b => a.to_string(),
        [a, b, c, d] if b == d => match (a == c, a == b) {
            (true, true) => a.to_string(),
            (true, false) => format!("{a} {b}"),
            _ => format!("{a} {b} {c}"),
        },
        l => l.join(" "),
    }
}

/// The ids of what a shorthand sets: for `all` everything but the direction of text.
pub(super) fn ids(name: &str) -> Option<Vec<Id>> {
    if name == "all" {
        let but = |p: &&(usize, &Prop)| !matches!(p.1.name, "direction" | "unicode-bidi");
        return Some(PROPS.iter().enumerate().collect::<Vec<_>>().iter().filter(but).map(|p| p.0 as Id).collect());
    }
    sets(name).map(|s| s.iter().filter_map(|n| id(n)).collect())
}

/// Reads a shorthand's value.
pub(super) fn read(name: &str, list: &[&Component]) -> Option<Vec<(Id, Val)>> {
    let done = parts(name, list)?;
    let own = |(name, v): (&'static str, Option<Val>)| {
        let id = id(name)?;
        Some((id, v.unwrap_or_else(|| initial_of(id))))
    };
    done.into_iter().map(own).collect()
}

fn initial_of(id: Id) -> Val {
    let i = PROPS.iter().position(|p| p.name == prop(id).name).unwrap_or(0);
    initial(i as Id).clone()
}

fn one(name: &str, list: &[&Component]) -> Option<Val> {
    value(prop(id(name)?).takes, list)
}

fn parts(name: &str, list: &[&Component]) -> Option<Parts> {
    if let Some((_, sides)) = FOURS.iter().find(|s| s.0 == name) {
        let v: Vec<Val> = list.iter().map(|c| one(sides[0], &[c])).collect::<Option<_>>()?;
        let at = around(v.len())?;
        return Some(sides.iter().zip(at).map(|(s, i)| (*s, v.get(i).cloned())).collect());
    }
    if let Some((_, ends)) = TWOS.iter().find(|s| s.0 == name) {
        let v: Vec<Val> = list.iter().map(|c| one(ends[0], &[c])).collect::<Option<_>>()?;
        let (a, b) = match v.as_slice() {
            [a] => (a, a),
            [a, b] => (a, b),
            _ => return None,
        };
        return Some(vec![(ends[0], Some(a.clone())), (ends[1], Some(b.clone()))]);
    }
    if let Some((_, sides)) = LINES.iter().find(|s| s.0 == name) {
        let got = any_order(&sides[..3], list)?;
        return Some(sides.iter().enumerate().map(|(i, s)| (*s, got[i % 3].clone())).collect());
    }
    let sets = sets(name)?;
    let all = |v: Vec<Option<Val>>| sets.iter().copied().zip(v).collect();
    Some(match name {
        "border-radius" => {
            let slash = list.iter().position(|c| c.is(&Token::Delim('/')));
            let (a, b) = match slash {
                Some(i) => (&list[..i], &list[i + 1..]),
                None => (list, list),
            };
            let read = |l: &[&Component]| {
                let v: Vec<Val> = l.iter().map(|c| length(c, true, true)).collect::<Option<_>>()?;
                let at = around(v.len())?;
                Some(at.map(|i| v[i].clone()))
            };
            let (a, b) = (read(a)?, read(b)?);
            all(a.into_iter().zip(b).map(|(a, b)| Some(Val::Row(vec![a, b].into()))).collect())
        }
        "font" => all(font(list)?),
        "font-variant" => {
            // (the other kinds of variants are read, and are no property here)
            const REST: &[&str] = &[
                "common-ligatures",
                "no-common-ligatures",
                "discretionary-ligatures",
                "no-discretionary-ligatures",
                "historical-ligatures",
                "no-historical-ligatures",
                "contextual",
                "no-contextual",
                "lining-nums",
                "oldstyle-nums",
                "proportional-nums",
                "tabular-nums",
                "diagonal-fractions",
                "stacked-fractions",
                "ordinal",
                "slashed-zero",
                "jis78",
                "jis83",
                "jis90",
                "jis04",
                "simplified",
                "traditional",
                "full-width",
                "proportional-width",
                "ruby",
                "sub",
                "super",
                "text",
                "emoji",
                "unicode",
                "historical-forms",
            ];
            if let [c] = list {
                if key(c, &["normal", "none"]).is_some() {
                    return Some(all(vec![None]));
                }
            }
            let mut caps = None;
            for c in list {
                match one("font-variant-caps", &[c]) {
                    Some(v) if caps.is_none() && v != Val::Key("normal") => caps = Some(v),
                    None if key(c, REST).is_some() => {}
                    _ => return None,
                }
            }
            all(vec![caps])
        }
        "text-decoration" => {
            let mut got: [Option<Val>; 4] = [None, None, None, None];
            let mut lines: Vec<&Component> = Vec::new();
            for c in list {
                let line = super::props::lines(&[c]).is_some();
                if line {
                    lines.push(c);
                    continue;
                }
                let i = (1..4).find(|i| got[*i].is_none() && one(sets[*i], &[c]).is_some())?;
                got[i] = one(sets[i], &[c]);
            }
            if !lines.is_empty() {
                got[0] = Some(super::props::lines(&lines)?);
            }
            all(got.into())
        }
        "list-style" => {
            let mut got: [Option<Val>; 3] = [None, None, None];
            let mut nones = 0;
            for c in list {
                if key(c, &["none"]).is_some() {
                    nones += 1;
                    continue;
                }
                let i = (0..3).find(|i| got[*i].is_none() && one(sets[*i], &[c]).is_some())?;
                got[i] = one(sets[i], &[c]);
            }
            // (a `none` is for the picture, the marker, or both)
            for i in [2, 1] {
                if nones > 0 && got[i].is_none() {
                    got[i] = Some(Val::Key("none"));
                    nones = if nones == 1 && i == 2 { 0 } else { nones - 1 };
                }
            }
            if nones > 0 {
                return None;
            }
            all(got.into())
        }
        "background" => all(background(list)?),
        "flex" => {
            let basis = "flex-basis";
            let n = |v: f64| Some(Val::Is(v, Unit::One));
            if let [c] = list {
                if key(c, &["none"]).is_some() {
                    return Some(all(vec![n(0.0), n(0.0), Some(Val::Key("auto"))]));
                }
            }
            let (mut numbers, mut size) = (Vec::new(), None);
            let mut ended = false;
            for c in list {
                match number(c, false, 0.0) {
                    Some(v) if numbers.len() < 2 && !ended => numbers.push(v),
                    _ if size.is_none() => {
                        size = Some(one(basis, &[c])?);
                        ended = !numbers.is_empty();
                    }
                    _ => return None,
                }
            }
            let (grow, shrink) = (numbers.first().cloned(), numbers.get(1).cloned());
            let size = size.unwrap_or(Val::Is(0.0, Unit::Percent));
            all(vec![grow.or(n(1.0)), shrink.or(n(1.0)), Some(size)])
        }
        "flex-flow" => all(any_order(sets, list)?),
        "place-content" | "place-items" | "place-self" => {
            // (one value is for both, but where it only means something for the first)
            let whole = one(sets[0], list).zip(one(sets[1], list));
            if let Some((a, b)) = whole {
                return Some(all(vec![Some(a), Some(b)]));
            }
            if name == "place-content" {
                if let (Some(a @ Val::Key("baseline" | "last baseline")), _) = (one(sets[0], list), ()) {
                    return Some(all(vec![Some(a), Some(Val::Key("start"))]));
                }
            }
            let cut = (1..list.len()).find_map(|i| one(sets[0], &list[..i]).zip(one(sets[1], &list[i..])))?;
            all(vec![Some(cut.0), Some(cut.1)])
        }
        "white-space" => {
            if let [c] = list {
                let two = match c.ident()?.to_ascii_lowercase().as_str() {
                    "normal" => Some(("collapse", "wrap")),
                    "pre" => Some(("preserve", "nowrap")),
                    "pre-wrap" => Some(("preserve", "wrap")),
                    "pre-line" => Some(("preserve-breaks", "wrap")),
                    _ => None,
                };
                if let Some((a, b)) = two {
                    return Some(all(vec![Some(Val::Key(a)), Some(Val::Key(b))]));
                }
            }
            all(any_order(sets, list)?)
        }
        "text-wrap" => all(any_order(sets, list)?),
        _ => return None,
    })
}

/// Which of one to four values each of the four sides takes.
fn around(count: usize) -> Option<[usize; 4]> {
    Some(match count {
        1 => [0; 4],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return None,
    })
}

/// Values that say by themselves which property they are of.
fn any_order(names: &[&str], list: &[&Component]) -> Option<Vec<Option<Val>>> {
    let mut got = vec![None; names.len()];
    for c in list {
        let (i, v) = names.iter().enumerate().find_map(|(i, n)| {
            let v = one(n, &[c])?;
            got[i].is_none().then_some((i, v))
        })?;
        got[i] = Some(v);
    }
    (!list.is_empty()).then_some(got)
}

fn font(list: &[&Component]) -> Option<Vec<Option<Val>>> {
    const SYSTEM: &[&str] = &["caption", "icon", "menu", "message-box", "small-caption", "status-bar"];
    if let [c] = list {
        // (a system's own font is not known here)
        return key(c, SYSTEM).map(|_| vec![None; 7]);
    }
    let mut got: Vec<Option<Val>> = vec![None; 7];
    let (mut i, mut normals) = (0, 0);
    loop {
        let c = *list.get(i)?;
        if key(c, &["normal"]).is_some() {
            normals += 1;
        } else if got[0].is_none() && one("font-style", &[c]).is_some() {
            let two = list.get(i..i + 2).and_then(|l| one("font-style", l));
            i += usize::from(two.is_some());
            got[0] = two.or_else(|| one("font-style", &[c]));
        } else if got[1].is_none() && key(c, &["small-caps"]).is_some() {
            got[1] = Some(Val::Key("small-caps"));
        } else if got[2].is_none() && one("font-weight", &[c]).is_some() {
            got[2] = one("font-weight", &[c]);
        } else if got[3].is_none() && c.ident().is_some() && one("font-stretch", &[c]).is_some() {
            got[3] = one("font-stretch", &[c]);
        } else {
            break;
        }
        i += 1;
    }
    if normals + got.iter().flatten().count() > 4 {
        return None;
    }
    got[4] = Some(one("font-size", &[list.get(i)?])?);
    i += 1;
    if list.get(i)?.is(&Token::Delim('/')) {
        got[5] = Some(one("line-height", &[list.get(i + 1)?])?);
        i += 2;
    }
    got[6] = Some(families(list.get(i..).filter(|l| !l.is_empty())?)?);
    Some(got)
}

fn background(list: &[&Component]) -> Option<Vec<Option<Val>>> {
    let layers = commas(list)?;
    let mut lists: Vec<Vec<Val>> = vec![Vec::new(); 7];
    let mut color = None;
    let first = |name: &str| match id(name).map(initial_of) {
        Some(Val::List(l)) => l.first().cloned(),
        v => v,
    };
    let names = sets("background")?;
    for (n, layer) in layers.iter().enumerate() {
        let mut got: Vec<Option<Val>> = vec![None; 7];
        let mut i = 0;
        // The one value of a list with one.
        let single = |name: &str, l: &[&Component]| match one(name, l)? {
            Val::List(v) if v.len() == 1 => v.first().cloned(),
            _ => None,
        };
        while let Some(c) = layer.get(i) {
            let this = &layer[i..=i];
            if got[0].is_none() && single(names[0], this).is_some() {
                got[0] = single(names[0], this);
            } else if let (true, Some(v)) = (got[3].is_none(), layer.get(i..i + 2).and_then(|l| single(names[3], l))) {
                got[3] = Some(v);
                i += 1;
            } else if got[3].is_none() && single(names[3], this).is_some() {
                got[3] = single(names[3], this);
            } else if got[4].is_none() && single(names[4], this).is_some() {
                got[4] = single(names[4], this);
            } else if got[5].is_none() && single(names[5], this).is_some() {
                got[5] = single(names[5], this);
            } else if got[6].is_none() && single(names[6], this).is_some() {
                got[6] = single(names[6], this);
            } else if let (true, Some((len, v))) =
                (got[1].is_none(), (1..=4).rev().find_map(|len| Some((len, position(layer.get(i..i + len)?)?))))
            {
                got[1] = Some(v);
                i += len;
                if layer.get(i).is_some_and(|c| c.is(&Token::Delim('/'))) {
                    let (len, v) =
                        (1..=2).rev().find_map(|l| Some((l, background_size(layer.get(i + 1..i + 1 + l)?)?)))?;
                    got[2] = Some(v);
                    i += 1 + len;
                }
                continue;
            } else if let (true, None, Some(v)) = (n + 1 == layers.len(), &color, super::props::color(c)) {
                color = Some(v);
            } else {
                return None;
            }
            i += 1;
        }
        // (one box is for both)
        if let (Some(v), None) = (&got[5], &got[6]) {
            got[6] = Some(v.clone());
        } else if let (None, Some(v)) = (&got[5], &got[6]) {
            // (`text` is only a clip)
            got[5] = Some(v.clone()).filter(|v| *v != Val::Key("text"));
        }
        for (k, v) in got.into_iter().enumerate() {
            lists[k].push(v.or_else(|| first(names[k]))?);
        }
    }
    let mut all: Vec<Option<Val>> = lists.into_iter().map(|l| Some(Val::List(l.into()))).collect();
    all.push(Some(color.unwrap_or(Val::Color(Paint::Is(super::color::Color::CLEAR)))));
    Some(all)
}
