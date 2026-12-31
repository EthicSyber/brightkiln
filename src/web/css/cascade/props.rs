//! The properties that are known: what values each takes, whether it is inherited and where it starts.

use super::super::parse::{Component, ComponentKind};
use super::super::token::Token;
use super::color::Paint;
use super::math::{Math, Percents, Type, Unit};
use crate::text::{Family, Generic};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// A property's place in [`PROPS`], or, from [`PROPS`]'s length on, in [`LOGICAL`].
pub(super) type Id = u16;

/// A value, as it is specified or as it is computed.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Val {
    Key(&'static str),
    /// A number with a unit. When it is computed, the units are `One`, `Px`, `Percent` and `Deg`.
    Is(f64, Unit),
    /// An expression. When it is computed there is a percentage in it.
    Math(Arc<Math>, Type),
    Color(Paint),
    /// A name of the author's own.
    Name(Arc<str>),
    Text(Arc<str>),
    Url(Arc<str>),
    Families(Arc<[Family]>),
    /// Values with spaces between.
    Row(Arc<[Val]>),
    /// Values with commas between.
    List(Arc<[Val]>),
    /// Something that is only kept, as it was written: a gradient.
    Raw(Arc<str>),
}

/// What a property takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Takes {
    Key(&'static [&'static str]),
    Color,
    /// A length or a keyword; with percentages or not, and no less than 0 or not.
    Length(bool, bool, &'static [&'static str]),
    /// A number or a keyword; a whole one or not, and the least it can be.
    Number(bool, f64, &'static [&'static str]),
    Opacity,
    LineWidth,
    Families,
    FontSize,
    Weight,
    FontStyle,
    Stretch,
    LineHeight,
    Display,
    Lines,
    Transform,
    /// One or two lengths.
    Radius,
    Spacing,
    TabSize,
    Shadow(bool),
    /// A comma list of keywords.
    Keys(&'static [&'static str]),
    Images,
    Image,
    Positions,
    Sizes,
    Repeats,
    ListType,
    Scheme,
    Ratio,
    /// `align-items` and its kind: `first baseline`, `safe center`. Along the lines there is a left and a right.
    Align(bool, &'static [&'static str]),
    Thickness,
}

pub(super) struct Prop {
    pub(super) name: &'static str,
    pub(super) inherited: bool,
    pub(super) takes: Takes,
    /// As CSS.
    initial: &'static str,
}

/// What a `<th>` is in the browser's sheet: in the middle, unless something around it says where text goes.
pub(super) const TH_CENTER: &str = "-internal-th-center";

const LINE_STYLES: Takes =
    Takes::Key(&["none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset"]);
const SIZE: Takes = Takes::Length(true, true, &["auto", "min-content", "max-content", "fit-content", "stretch"]);
const MAX: Takes = Takes::Length(true, true, &["none", "min-content", "max-content", "fit-content", "stretch"]);
const MARGIN: Takes = Takes::Length(true, false, &["auto"]);
const PADDING: Takes = Takes::Length(true, true, &[]);
const OVERFLOW: Takes = Takes::Key(&["visible", "hidden", "clip", "scroll", "auto"]);
const BOXES: Takes = Takes::Keys(&["border-box", "padding-box", "content-box"]);
const CLIPS: Takes = Takes::Keys(&["border-box", "padding-box", "content-box", "text"]);
const PLACES: &[&str] = &["center", "start", "end", "flow-start", "flow-end", "left", "right"];
const SELVES: &[&str] =
    &["center", "start", "end", "self-start", "self-end", "flow-start", "flow-end", "left", "right"];

const fn p(name: &'static str, inherited: bool, takes: Takes, initial: &'static str) -> Prop {
    Prop { name, inherited, takes, initial }
}

/// The properties. Those with sides are in the order top, right, bottom, left, one after the other.
pub(super) static PROPS: &[Prop] = &[
    p("direction", true, Takes::Key(&["ltr", "rtl"]), "ltr"),
    p(
        "writing-mode",
        true,
        Takes::Key(&["horizontal-tb", "vertical-rl", "vertical-lr", "sideways-rl", "sideways-lr"]),
        "horizontal-tb",
    ),
    p("color-scheme", true, Takes::Scheme, "normal"),
    p("font-size", true, Takes::FontSize, "medium"),
    p("font-family", true, Takes::Families, "sans-serif"),
    p("font-weight", true, Takes::Weight, "normal"),
    p("font-style", true, Takes::FontStyle, "normal"),
    p("font-stretch", true, Takes::Stretch, "normal"),
    p(
        "font-variant-caps",
        true,
        Takes::Key(&[
            "normal",
            "small-caps",
            "all-small-caps",
            "petite-caps",
            "all-petite-caps",
            "unicase",
            "titling-caps",
        ]),
        "normal",
    ),
    p("line-height", true, Takes::LineHeight, "normal"),
    p("color", true, Takes::Color, "canvastext"),
    p("letter-spacing", true, Takes::Length(true, false, &["normal"]), "normal"),
    p("word-spacing", true, Takes::Length(true, false, &["normal"]), "normal"),
    p(
        "text-align",
        true,
        Takes::Key(&["start", "end", "left", "right", "center", "justify", "match-parent", TH_CENTER]),
        "start",
    ),
    p("text-indent", true, Takes::Length(true, false, &[]), "0"),
    p("text-transform", true, Takes::Transform, "none"),
    p("text-shadow", true, Takes::Shadow(false), "none"),
    p(
        "white-space-collapse",
        true,
        Takes::Key(&["collapse", "preserve", "preserve-breaks", "preserve-spaces", "break-spaces"]),
        "collapse",
    ),
    p("text-wrap-mode", true, Takes::Key(&["wrap", "nowrap"]), "wrap"),
    p("text-wrap-style", true, Takes::Key(&["auto", "balance", "pretty", "stable"]), "auto"),
    p("overflow-wrap", true, Takes::Key(&["normal", "break-word", "anywhere"]), "normal"),
    p("word-break", true, Takes::Key(&["normal", "break-all", "keep-all", "break-word", "auto-phrase"]), "normal"),
    p("hyphens", true, Takes::Key(&["none", "manual", "auto"]), "manual"),
    p("tab-size", true, Takes::TabSize, "8"),
    p("visibility", true, Takes::Key(&["visible", "hidden", "collapse"]), "visible"),
    p("list-style-type", true, Takes::ListType, "disc"),
    p("list-style-position", true, Takes::Key(&["outside", "inside"]), "outside"),
    p("list-style-image", true, Takes::Image, "none"),
    p("border-collapse", true, Takes::Key(&["separate", "collapse"]), "separate"),
    p("border-spacing", true, Takes::Spacing, "0"),
    p("caption-side", true, Takes::Key(&["top", "bottom"]), "top"),
    p("empty-cells", true, Takes::Key(&["show", "hide"]), "show"),
    p("display", false, Takes::Display, "inline"),
    p("position", false, Takes::Key(&["static", "relative", "absolute", "fixed", "sticky"]), "static"),
    p("float", false, Takes::Key(&["none", "left", "right", "inline-start", "inline-end"]), "none"),
    p("clear", false, Takes::Key(&["none", "left", "right", "both", "inline-start", "inline-end"]), "none"),
    p("top", false, MARGIN, "auto"),
    p("right", false, MARGIN, "auto"),
    p("bottom", false, MARGIN, "auto"),
    p("left", false, MARGIN, "auto"),
    p("z-index", false, Takes::Number(true, f64::NEG_INFINITY, &["auto"]), "auto"),
    p("box-sizing", false, Takes::Key(&["content-box", "border-box"]), "content-box"),
    p("width", false, SIZE, "auto"),
    p("height", false, SIZE, "auto"),
    p("min-width", false, SIZE, "auto"),
    p("min-height", false, SIZE, "auto"),
    p("max-width", false, MAX, "none"),
    p("max-height", false, MAX, "none"),
    p("aspect-ratio", false, Takes::Ratio, "auto"),
    p("margin-top", false, MARGIN, "0"),
    p("margin-right", false, MARGIN, "0"),
    p("margin-bottom", false, MARGIN, "0"),
    p("margin-left", false, MARGIN, "0"),
    p("padding-top", false, PADDING, "0"),
    p("padding-right", false, PADDING, "0"),
    p("padding-bottom", false, PADDING, "0"),
    p("padding-left", false, PADDING, "0"),
    p("border-top-width", false, Takes::LineWidth, "medium"),
    p("border-right-width", false, Takes::LineWidth, "medium"),
    p("border-bottom-width", false, Takes::LineWidth, "medium"),
    p("border-left-width", false, Takes::LineWidth, "medium"),
    p("border-top-style", false, LINE_STYLES, "none"),
    p("border-right-style", false, LINE_STYLES, "none"),
    p("border-bottom-style", false, LINE_STYLES, "none"),
    p("border-left-style", false, LINE_STYLES, "none"),
    p("border-top-color", false, Takes::Color, "currentcolor"),
    p("border-right-color", false, Takes::Color, "currentcolor"),
    p("border-bottom-color", false, Takes::Color, "currentcolor"),
    p("border-left-color", false, Takes::Color, "currentcolor"),
    p("border-top-left-radius", false, Takes::Radius, "0"),
    p("border-top-right-radius", false, Takes::Radius, "0"),
    p("border-bottom-right-radius", false, Takes::Radius, "0"),
    p("border-bottom-left-radius", false, Takes::Radius, "0"),
    p("outline-width", false, Takes::LineWidth, "medium"),
    p(
        "outline-style",
        false,
        Takes::Key(&["auto", "none", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset"]),
        "none",
    ),
    p("outline-color", false, Takes::Color, "currentcolor"),
    p("outline-offset", false, Takes::Length(false, false, &[]), "0"),
    p("box-shadow", false, Takes::Shadow(true), "none"),
    p("background-color", false, Takes::Color, "transparent"),
    p("background-image", false, Takes::Images, "none"),
    p("background-position", false, Takes::Positions, "0% 0%"),
    p("background-size", false, Takes::Sizes, "auto"),
    p("background-repeat", false, Takes::Repeats, "repeat"),
    p("background-attachment", false, Takes::Keys(&["scroll", "fixed", "local"]), "scroll"),
    p("background-origin", false, BOXES, "padding-box"),
    p("background-clip", false, CLIPS, "border-box"),
    p("opacity", false, Takes::Opacity, "1"),
    p("overflow-x", false, OVERFLOW, "visible"),
    p("overflow-y", false, OVERFLOW, "visible"),
    p("text-overflow", false, Takes::Key(&["clip", "ellipsis"]), "clip"),
    p(
        "vertical-align",
        false,
        Takes::Length(true, false, &["baseline", "sub", "super", "text-top", "text-bottom", "middle", "top", "bottom"]),
        "baseline",
    ),
    p(
        "unicode-bidi",
        false,
        Takes::Key(&["normal", "embed", "isolate", "bidi-override", "isolate-override", "plaintext"]),
        "normal",
    ),
    p("table-layout", false, Takes::Key(&["auto", "fixed"]), "auto"),
    p("text-decoration-line", false, Takes::Lines, "none"),
    p("text-decoration-style", false, Takes::Key(&["solid", "double", "dotted", "dashed", "wavy"]), "solid"),
    p("text-decoration-color", false, Takes::Color, "currentcolor"),
    p("text-decoration-thickness", false, Takes::Thickness, "auto"),
    p("flex-direction", false, Takes::Key(&["row", "row-reverse", "column", "column-reverse"]), "row"),
    p("flex-wrap", false, Takes::Key(&["nowrap", "wrap", "wrap-reverse"]), "nowrap"),
    p("flex-grow", false, Takes::Number(false, 0.0, &[]), "0"),
    p("flex-shrink", false, Takes::Number(false, 0.0, &[]), "1"),
    p(
        "flex-basis",
        false,
        Takes::Length(true, true, &["auto", "content", "min-content", "max-content", "fit-content", "stretch"]),
        "auto",
    ),
    p("order", false, Takes::Number(true, f64::NEG_INFINITY, &[]), "0"),
    p(
        "justify-content",
        false,
        Takes::Align(true, &["normal", "stretch", "space-between", "space-around", "space-evenly"]),
        "normal",
    ),
    p(
        "align-content",
        false,
        Takes::Align(false, &["normal", "stretch", "space-between", "space-around", "space-evenly", "baseline"]),
        "normal",
    ),
    p("justify-items", false, Takes::Align(true, &["normal", "stretch", "baseline", "legacy"]), "legacy"),
    p("align-items", false, Takes::Align(false, &["normal", "stretch", "baseline"]), "normal"),
    p("justify-self", false, Takes::Align(true, &["auto", "normal", "stretch", "baseline"]), "auto"),
    p("align-self", false, Takes::Align(false, &["auto", "normal", "stretch", "baseline"]), "auto"),
    p("row-gap", false, Takes::Length(true, true, &["normal"]), "normal"),
    p("column-gap", false, Takes::Length(true, true, &["normal"]), "normal"),
];

/// A side or a size by the direction of the text: `margin-inline-start`.
pub(super) struct Logical {
    pub(super) name: &'static str,
    /// The first of the four sides (or of width and height, or of the four corners) that it is one of.
    pub(super) first: &'static str,
    pub(super) which: Which,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Which {
    /// Along the lines or across them, and the start or the end.
    Side {
        inline: bool,
        end: bool,
    },
    Size {
        inline: bool,
    },
    /// The end of the block axis, of the inline axis.
    Corner(bool, bool),
}

const fn side(name: &'static str, first: &'static str, inline: bool, end: bool) -> Logical {
    Logical { name, first, which: Which::Side { inline, end } }
}

const fn size(name: &'static str, first: &'static str, inline: bool) -> Logical {
    Logical { name, first, which: Which::Size { inline } }
}

const fn corner(name: &'static str, block: bool, inline: bool) -> Logical {
    Logical { name, first: "border-top-left-radius", which: Which::Corner(block, inline) }
}

pub(super) static LOGICAL: &[Logical] = &[
    side("inset-block-start", "top", false, false),
    side("inset-block-end", "top", false, true),
    side("inset-inline-start", "top", true, false),
    side("inset-inline-end", "top", true, true),
    side("margin-block-start", "margin-top", false, false),
    side("margin-block-end", "margin-top", false, true),
    side("margin-inline-start", "margin-top", true, false),
    side("margin-inline-end", "margin-top", true, true),
    side("padding-block-start", "padding-top", false, false),
    side("padding-block-end", "padding-top", false, true),
    side("padding-inline-start", "padding-top", true, false),
    side("padding-inline-end", "padding-top", true, true),
    side("border-block-start-width", "border-top-width", false, false),
    side("border-block-end-width", "border-top-width", false, true),
    side("border-inline-start-width", "border-top-width", true, false),
    side("border-inline-end-width", "border-top-width", true, true),
    side("border-block-start-style", "border-top-style", false, false),
    side("border-block-end-style", "border-top-style", false, true),
    side("border-inline-start-style", "border-top-style", true, false),
    side("border-inline-end-style", "border-top-style", true, true),
    side("border-block-start-color", "border-top-color", false, false),
    side("border-block-end-color", "border-top-color", false, true),
    side("border-inline-start-color", "border-top-color", true, false),
    side("border-inline-end-color", "border-top-color", true, true),
    size("inline-size", "width", true),
    size("block-size", "width", false),
    size("min-inline-size", "min-width", true),
    size("min-block-size", "min-width", false),
    size("max-inline-size", "max-width", true),
    size("max-block-size", "max-width", false),
    size("overflow-inline", "overflow-x", true),
    size("overflow-block", "overflow-x", false),
    corner("border-start-start-radius", false, false),
    corner("border-start-end-radius", false, true),
    corner("border-end-start-radius", true, false),
    corner("border-end-end-radius", true, true),
];

/// Other names of properties.
const ALIASES: &[(&str, &str)] = &[
    ("word-wrap", "overflow-wrap"),
    ("font-width", "font-stretch"),
    ("-webkit-align-content", "align-content"),
    ("-webkit-align-items", "align-items"),
    ("-webkit-align-self", "align-self"),
    ("-webkit-background-clip", "background-clip"),
    ("-webkit-background-origin", "background-origin"),
    ("-webkit-background-size", "background-size"),
    ("-webkit-border-bottom-left-radius", "border-bottom-left-radius"),
    ("-webkit-border-bottom-right-radius", "border-bottom-right-radius"),
    ("-webkit-border-top-left-radius", "border-top-left-radius"),
    ("-webkit-border-top-right-radius", "border-top-right-radius"),
    ("-webkit-border-radius", "border-radius"),
    ("-webkit-box-shadow", "box-shadow"),
    ("-webkit-box-sizing", "box-sizing"),
    ("-webkit-flex", "flex"),
    ("-webkit-flex-basis", "flex-basis"),
    ("-webkit-flex-direction", "flex-direction"),
    ("-webkit-flex-flow", "flex-flow"),
    ("-webkit-flex-grow", "flex-grow"),
    ("-webkit-flex-shrink", "flex-shrink"),
    ("-webkit-flex-wrap", "flex-wrap"),
    ("-webkit-justify-content", "justify-content"),
    ("-webkit-opacity", "opacity"),
    ("-webkit-order", "order"),
    ("grid-row-gap", "row-gap"),
    ("grid-column-gap", "column-gap"),
    ("grid-gap", "gap"),
];

/// What a lowercase name stands for, if it is another name of something.
pub(super) fn real_name(name: &str) -> &str {
    ALIASES.iter().find(|a| a.0 == name).map_or(name, |a| a.1)
}

/// The id of a property that is no shorthand, by its lowercase name.
pub(super) fn id(name: &str) -> Option<Id> {
    static IDS: OnceLock<HashMap<&'static str, Id>> = OnceLock::new();
    let ids = IDS.get_or_init(|| PROPS.iter().map(|p| p.name).chain(LOGICAL.iter().map(|l| l.name)).zip(0..).collect());
    ids.get(name).copied()
}

/// The property of an id, or for a side by the text's direction one of those it can be.
pub(super) fn prop(id: Id) -> &'static Prop {
    let i = usize::from(id);
    let own = PROPS.get(i).or_else(|| {
        let first = LOGICAL.get(i.checked_sub(PROPS.len())?)?.first;
        PROPS.iter().find(|p| p.name == first)
    });
    own.unwrap_or(&PROPS[0])
}

/// The property itself for a side by the text's direction.
pub(super) fn physical(id: Id, rtl: bool, mode: &str) -> Id {
    let i = usize::from(id);
    let Some(l) = i.checked_sub(PROPS.len()).and_then(|i| LOGICAL.get(i)) else { return id };
    let vertical = mode != "horizontal-tb";
    let place = match l.which {
        Which::Size { inline } => usize::from(inline == vertical),
        Which::Side { inline, end } => side_of(inline, end, rtl, mode),
        Which::Corner(block, inline) => {
            let (a, b) = (side_of(false, block, rtl, mode), side_of(true, inline, rtl, mode));
            match (a.min(b), a.max(b)) {
                (0, 3) => 0,
                (0, 1) => 1,
                (1, 2) => 2,
                _ => 3,
            }
        }
    };
    self::id(l.first).unwrap_or(0) + place as Id
}

/// Which of top, right, bottom and left it is.
fn side_of(inline: bool, end: bool, rtl: bool, mode: &str) -> usize {
    if inline {
        let end = end != rtl;
        return match mode {
            "horizontal-tb" => {
                if end {
                    1
                } else {
                    3
                }
            }
            // (its lines go up)
            "sideways-lr" => {
                if end {
                    0
                } else {
                    2
                }
            }
            _ => {
                if end {
                    2
                } else {
                    0
                }
            }
        };
    }
    match mode {
        "horizontal-tb" => {
            if end {
                2
            } else {
                0
            }
        }
        "vertical-lr" | "sideways-lr" => {
            if end {
                1
            } else {
                3
            }
        }
        _ => {
            if end {
                3
            } else {
                1
            }
        }
    }
}

/// Where each property starts, as specified.
pub(super) fn initial(id: Id) -> &'static Val {
    static ALL: OnceLock<Vec<Val>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let read = |p: &Prop| {
            let list = super::super::parse::parse_components(p.initial).ok()?;
            value(p.takes, &words(&list))
        };
        PROPS.iter().map(|p| read(p).unwrap_or(Val::Key("none"))).collect()
    });
    all.get(usize::from(id)).unwrap_or(&Val::Key("none"))
}

/// Components without the space between.
pub(super) fn words(list: &[Component]) -> Vec<&Component> {
    list.iter().filter(|c| !c.is_whitespace()).collect()
}

/// A keyword of a list.
pub(super) fn key(c: &Component, keys: &'static [&'static str]) -> Option<Val> {
    let name = c.ident()?;
    keys.iter().find(|k| k.eq_ignore_ascii_case(name)).map(|k| Val::Key(k))
}

fn is_key(c: &Component, name: &str) -> bool {
    c.ident().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

fn math(c: &Component, percents: Percents, want: Type, least: f64) -> Option<Val> {
    let (m, t) = Math::read(c, percents)?;
    match m {
        // (a plain 0 is a length too)
        Math::Is(v, Unit::One) if v == 0.0 && want == Type::LENGTH && c.number().is_some() => {
            Some(Val::Is(v, Unit::Px))
        }
        _ if t != want => None,
        Math::Is(v, _) if v < least && !matches!(c.kind, ComponentKind::Function { .. }) => None,
        Math::Is(v, u) if !matches!(c.kind, ComponentKind::Function { .. }) => Some(Val::Is(v, u)),
        m => Some(Val::Math(Arc::new(m), t)),
    }
}

/// A length, no less than 0 if `positive`.
pub(super) fn length(c: &Component, percent: bool, positive: bool) -> Option<Val> {
    let percents = if percent { Percents::Lengths } else { Percents::No };
    math(c, percents, Type::LENGTH, if positive { 0.0 } else { f64::NEG_INFINITY })
}

pub(super) fn number(c: &Component, whole: bool, least: f64) -> Option<Val> {
    if whole && c.number().is_some_and(|n| !n.is_integer()) {
        return None;
    }
    math(c, Percents::No, Type::NUMBER, least)
}

fn percent(c: &Component, least: f64) -> Option<Val> {
    math(c, Percents::Own, Type::PERCENT, least)
}

pub(super) fn color(c: &Component) -> Option<Val> {
    Paint::read(c).map(Val::Color)
}

pub(super) fn text(s: &str) -> Arc<str> {
    Arc::from(s)
}

/// The parts between commas, none of them empty.
pub(super) fn commas<'a, 'c>(list: &'a [&'c Component]) -> Option<Vec<&'a [&'c Component]>> {
    let parts: Vec<_> = list.split(|c| c.is(&Token::Comma)).collect();
    parts.iter().all(|p| !p.is_empty()).then_some(parts)
}

/// Reads a value for something that takes `takes`. CSS-wide keywords are none.
pub(super) fn value(takes: Takes, list: &[&Component]) -> Option<Val> {
    let first = *list.first()?;
    if let Some(v) = many(takes, list) {
        return v;
    }
    if list.len() != 1 {
        return None;
    }
    let c = first;
    match takes {
        Takes::Key(keys) => key(c, keys),
        Takes::Color => color(c),
        Takes::Length(percent, positive, keys) => key(c, keys).or_else(|| length(c, percent, positive)),
        Takes::Number(whole, least, keys) => key(c, keys).or_else(|| number(c, whole, least)),
        Takes::Opacity => number(c, false, f64::NEG_INFINITY).or_else(|| percent(c, f64::NEG_INFINITY)),
        Takes::LineWidth => key(c, &["thin", "medium", "thick"]).or_else(|| length(c, false, true)),
        Takes::FontSize => key(
            c,
            &[
                "xx-small",
                "x-small",
                "small",
                "medium",
                "large",
                "x-large",
                "xx-large",
                "xxx-large",
                "smaller",
                "larger",
            ],
        )
        .or_else(|| length(c, true, true)),
        Takes::Weight => key(c, &["normal", "bold", "bolder", "lighter"]).or_else(|| {
            let v = number(c, false, 1.0)?;
            (!matches!(v, Val::Is(n, _) if n > 1000.0)).then_some(v)
        }),
        Takes::Stretch => key(
            c,
            &[
                "normal",
                "ultra-condensed",
                "extra-condensed",
                "condensed",
                "semi-condensed",
                "semi-expanded",
                "expanded",
                "extra-expanded",
                "ultra-expanded",
            ],
        )
        .or_else(|| percent(c, 0.0)),
        Takes::LineHeight => key(c, &["normal"]).or_else(|| number(c, false, 0.0)).or_else(|| length(c, true, true)),
        Takes::TabSize => number(c, false, 0.0).or_else(|| length(c, false, true)),
        Takes::Image => image(c),
        Takes::ListType => match c.token() {
            Some(Token::String(s)) => Some(Val::Text(text(s))),
            Some(Token::Ident(n)) => {
                let lower = n.to_ascii_lowercase();
                if wide(&lower) || lower == "default" {
                    return None;
                }
                Some(if lower == "none" {
                    Val::Key("none")
                } else {
                    Val::Name(text(if COUNTERS.contains(&lower.as_str()) { &lower } else { n }))
                })
            }
            _ => None,
        },
        Takes::Thickness => key(c, &["auto", "from-font"]).or_else(|| length(c, true, false)),
        _ => None,
    }
}

/// The counter styles that CSS names itself, whose case means nothing.
const COUNTERS: &[&str] = &[
    "decimal",
    "decimal-leading-zero",
    "arabic-indic",
    "armenian",
    "upper-armenian",
    "lower-armenian",
    "bengali",
    "cambodian",
    "khmer",
    "cjk-decimal",
    "devanagari",
    "georgian",
    "gujarati",
    "gurmukhi",
    "hebrew",
    "kannada",
    "lao",
    "malayalam",
    "mongolian",
    "myanmar",
    "oriya",
    "persian",
    "lower-roman",
    "upper-roman",
    "tamil",
    "telugu",
    "thai",
    "tibetan",
    "lower-alpha",
    "lower-latin",
    "upper-alpha",
    "upper-latin",
    "lower-greek",
    "hiragana",
    "hiragana-iroha",
    "katakana",
    "katakana-iroha",
    "disc",
    "circle",
    "square",
    "disclosure-open",
    "disclosure-closed",
    "cjk-earthly-branch",
    "cjk-heavenly-stem",
    "japanese-informal",
    "japanese-formal",
    "korean-hangul-formal",
    "korean-hanja-informal",
    "korean-hanja-formal",
    "simp-chinese-informal",
    "simp-chinese-formal",
    "trad-chinese-informal",
    "trad-chinese-formal",
    "ethiopic-numeric",
];

/// Whether a lowercase name is a keyword that every property takes.
pub(super) fn wide(name: &str) -> bool {
    matches!(name, "initial" | "inherit" | "unset" | "revert" | "revert-layer")
}

fn image(c: &Component) -> Option<Val> {
    match &c.kind {
        ComponentKind::Token(Token::Ident(n)) if n.eq_ignore_ascii_case("none") => Some(Val::Key("none")),
        ComponentKind::Token(Token::Url(u)) => Some(Val::Url(text(u))),
        ComponentKind::Function { name, args } => {
            let lower = name.to_ascii_lowercase();
            if lower == "url" {
                let [c] = words(args)[..] else { return None };
                return match c.token() {
                    Some(Token::String(u)) => Some(Val::Url(text(u))),
                    _ => None,
                };
            }
            let known =
                matches!(
                    lower.strip_prefix("-webkit-").unwrap_or(&lower).strip_prefix("repeating-").unwrap_or(&lower),
                    "linear-gradient" | "radial-gradient" | "conic-gradient"
                ) || matches!(lower.as_str(), "image-set" | "-webkit-image-set" | "cross-fade" | "linear-gradient")
                    || lower.ends_with("-gradient") && lower.starts_with("-webkit-");
            (known && args.iter().any(|c| !c.is_whitespace())).then(|| Val::Raw(text(&c.to_string())))
        }
        _ => None,
    }
}

/// Those that can have more than one component. `None` if it is not one of them.
fn many(takes: Takes, list: &[&Component]) -> Option<Option<Val>> {
    let row = |v: Vec<Val>| Val::Row(v.into());
    Some(match takes {
        Takes::Families => families(list),
        Takes::Display => display(list),
        Takes::FontStyle => match list {
            [c] => key(c, &["normal", "italic", "oblique"]),
            [c, a] if is_key(c, "oblique") => {
                let (m, t) = Math::read(a, Percents::No)?;
                match m {
                    _ if t != Type::ANGLE => None,
                    Math::Is(v, _) if !(-90.0..=90.0).contains(&v) && a.token().is_some() => None,
                    Math::Is(v, u) => Some(Val::Is(v, u)),
                    m => Some(Val::Math(Arc::new(m), t)),
                }
            }
            _ => None,
        },
        Takes::Lines => lines(list),
        Takes::Transform => {
            if let [c] = list {
                if let Some(v) = key(c, &["none", "math-auto"]) {
                    return Some(Some(v));
                }
            }
            let kinds: [&'static [&'static str]; 3] =
                [&["capitalize", "uppercase", "lowercase"], &["full-width"], &["full-size-kana"]];
            let mut got: [Option<Val>; 3] = [None, None, None];
            for c in list {
                let i = kinds.iter().position(|k| key(c, k).is_some());
                match i {
                    Some(i) if got[i].is_none() => got[i] = key(c, kinds[i]),
                    _ => return Some(None),
                }
            }
            let mut all: Vec<Val> = got.into_iter().flatten().collect();
            Some(if all.len() == 1 { all.remove(0) } else { row(all) })
        }
        Takes::Radius | Takes::Spacing => {
            let one = |c: &Component| length(c, takes == Takes::Radius, true);
            let (a, b) = match list {
                [a] => (one(a), one(a)),
                [a, b] => (one(a), one(b)),
                _ => (None, None),
            };
            a.zip(b).map(|(a, b)| row(vec![a, b]))
        }
        Takes::Shadow(boxes) => {
            if let [c] = list {
                if is_key(c, "none") {
                    return Some(Some(Val::Key("none")));
                }
            }
            commas(list)?.into_iter().map(|p| shadow(p, boxes)).collect::<Option<Vec<_>>>().map(|v| Val::List(v.into()))
        }
        Takes::Keys(keys) => each(list, |p| if let [c] = p { key(c, keys) } else { None }),
        Takes::Images => each(list, |p| if let [c] = p { image(c) } else { None }),
        Takes::Positions => each(list, position),
        Takes::Sizes => each(list, background_size),
        Takes::Repeats => each(list, repeat),
        Takes::Scheme => {
            if let [c] = list {
                if is_key(c, "normal") {
                    return Some(Some(Val::Key("normal")));
                }
            }
            let mut names = Vec::new();
            let mut only = false;
            for (i, c) in list.iter().enumerate() {
                let n = c.ident()?;
                let lower = n.to_ascii_lowercase();
                match lower.as_str() {
                    "only" if !only && (i == 0 || i + 1 == list.len()) => only = true,
                    "only" | "normal" | "default" => return Some(None),
                    l if wide(l) => return Some(None),
                    "light" => names.push(Val::Key("light")),
                    "dark" => names.push(Val::Key("dark")),
                    _ => names.push(Val::Name(text(n))),
                }
            }
            if names.is_empty() {
                return Some(None);
            }
            names.extend(only.then_some(Val::Key("only")));
            Some(row(names))
        }
        Takes::Ratio => ratio(list),
        Takes::Align(along, keys) => align(list, along, keys),
        _ => return None,
    })
}

fn each(list: &[&Component], one: impl Fn(&[&Component]) -> Option<Val>) -> Option<Val> {
    commas(list)?.into_iter().map(one).collect::<Option<Vec<_>>>().map(|v| Val::List(v.into()))
}

pub(super) fn families(list: &[&Component]) -> Option<Val> {
    let one = |p: &[&Component]| {
        if let [c] = p {
            match c.token() {
                Some(Token::String(s)) => return Some(Family::Named(s.clone())),
                Some(Token::Ident(n)) => {
                    let lower = n.to_ascii_lowercase();
                    if let Some(g) = Generic::from_keyword(&lower) {
                        return Some(Family::Generic(g));
                    }
                    if wide(&lower) || lower == "default" {
                        return None;
                    }
                }
                _ => {}
            }
        }
        let names: Option<Vec<&str>> = p.iter().map(|c| c.ident()).collect();
        names.map(|n| Family::Named(n.join(" ")))
    };
    commas(list)?.into_iter().map(one).collect::<Option<Vec<_>>>().map(|v| Val::Families(v.into()))
}

fn display(list: &[&Component]) -> Option<Val> {
    const ONE: &[&str] = &[
        "none",
        "contents",
        "block",
        "inline",
        "flow-root",
        "inline-block",
        "list-item",
        "table",
        "inline-table",
        "flex",
        "inline-flex",
        "grid",
        "inline-grid",
        "ruby",
        "math",
        "table-row-group",
        "table-header-group",
        "table-footer-group",
        "table-row",
        "table-cell",
        "table-column-group",
        "table-column",
        "table-caption",
        "ruby-base",
        "ruby-text",
        "ruby-base-container",
        "ruby-text-container",
    ];
    if let [c] = list {
        return match c.ident()?.to_ascii_lowercase().as_str() {
            "flow" => Some(Val::Key("block")),
            "-webkit-flex" => Some(Val::Key("flex")),
            "-webkit-inline-flex" => Some(Val::Key("inline-flex")),
            _ => key(c, ONE),
        };
    }
    let (mut outer, mut inner, mut item) = (None, None, false);
    for c in list {
        let name = c.ident()?.to_ascii_lowercase();
        match name.as_str() {
            "block" | "inline" if outer.is_none() => outer = Some(name),
            "flow" | "flow-root" | "table" | "flex" | "grid" | "ruby" | "math" if inner.is_none() => inner = Some(name),
            "list-item" if !item => item = true,
            _ => return None,
        }
    }
    let inner = inner.as_deref();
    if item {
        return Some(Val::Key(match (outer.as_deref(), inner == Some("flow-root")) {
            _ if !matches!(inner, None | Some("flow" | "flow-root")) => return None,
            (Some("inline"), true) => "inline flow-root list-item",
            (Some("inline"), _) => "inline list-item",
            (_, true) => "flow-root list-item",
            _ => "list-item",
        }));
    }
    Some(Val::Key(match (outer.as_deref(), inner?) {
        (Some("inline"), "flow") => "inline",
        (Some("inline"), "flow-root") => "inline-block",
        (Some("inline"), "table") => "inline-table",
        (Some("inline"), "flex") => "inline-flex",
        (Some("inline"), "grid") => "inline-grid",
        (Some("block"), "ruby") => "block ruby",
        (Some("block"), "math") => "block math",
        (_, "ruby") => "ruby",
        (_, "math") => "math",
        (_, "flow") => "block",
        (_, "flow-root") => "flow-root",
        (_, "table") => "table",
        (_, "flex") => "flex",
        _ => "grid",
    }))
}

pub(super) fn lines(list: &[&Component]) -> Option<Val> {
    const ALL: &[&str] = &["underline", "overline", "line-through", "blink"];
    if let [c] = list {
        if let Some(v) = key(c, &["none"]) {
            return Some(v);
        }
    }
    let mut got = [false; 4];
    for c in list {
        let i = ALL.iter().position(|k| is_key(c, k))?;
        if std::mem::replace(&mut got[i], true) {
            return None;
        }
    }
    let all: Vec<Val> = ALL.iter().zip(got).filter(|(_, g)| *g).map(|(k, _)| Val::Key(k)).collect();
    Some(if let [one] = all.as_slice() { one.clone() } else { Val::Row(all.into()) })
}

/// Written as a colour, the lengths, and `inset`.
fn shadow(list: &[&Component], boxes: bool) -> Option<Val> {
    let mut lengths: Vec<Val> = Vec::new();
    let (mut paint, mut inset, mut done) = (None, false, false);
    for c in list {
        if lengths.len() < if boxes { 4 } else { 3 } && !done {
            // (the blur is not negative)
            if let Some(v) = length(c, false, lengths.len() == 2) {
                lengths.push(v);
                continue;
            }
        }
        done = !lengths.is_empty();
        if boxes && !inset && is_key(c, "inset") {
            inset = true;
        } else if paint.is_none() {
            paint = Some(color(c)?);
        } else {
            return None;
        }
    }
    if lengths.len() < 2 {
        return None;
    }
    lengths.resize(if boxes { 4 } else { 3 }, Val::Is(0.0, Unit::Px));
    lengths.insert(0, paint.unwrap_or(Val::Color(Paint::Current)));
    lengths.extend(inset.then_some(Val::Key("inset")));
    Some(Val::Row(lengths.into()))
}

/// `left 10px top 20%` as a place across and one down.
pub(super) fn position(list: &[&Component]) -> Option<Val> {
    #[derive(PartialEq, Clone, Copy)]
    enum Axis {
        Across,
        Down,
        Either,
    }
    let percent = |v: f64| Val::Is(v, Unit::Percent);
    let word = |c: &Component| {
        Some(match c.ident()?.to_ascii_lowercase().as_str() {
            "left" => (Axis::Across, 0.0),
            "right" => (Axis::Across, 100.0),
            "top" => (Axis::Down, 0.0),
            "bottom" => (Axis::Down, 100.0),
            "center" => (Axis::Either, 50.0),
            _ => return None,
        })
    };
    let two = |a: Val, b: Val| Some(Val::Row(vec![a, b].into()));
    if let [a] = list {
        return match word(a) {
            Some((Axis::Down, v)) => two(percent(50.0), percent(v)),
            Some((_, v)) => two(percent(v), percent(50.0)),
            None => two(length(a, true, false)?, percent(50.0)),
        };
    }
    if let [a, b] = list {
        return match (word(a), word(b)) {
            (Some((x, v)), Some((y, w))) => {
                if x == y && x != Axis::Either {
                    None
                } else if x == Axis::Down || y == Axis::Across {
                    two(percent(w), percent(v))
                } else {
                    two(percent(v), percent(w))
                }
            }
            (Some((x, v)), None) if x != Axis::Down => two(percent(v), length(b, true, false)?),
            (None, Some((y, w))) if y != Axis::Across => two(length(a, true, false)?, percent(w)),
            (None, None) => two(length(a, true, false)?, length(b, true, false)?),
            _ => None,
        };
    }
    if list.len() > 4 {
        return None;
    }
    // An edge, and how far from it.
    let mut parts: Vec<(Axis, Val)> = Vec::new();
    let mut i = 0;
    while let Some(c) = list.get(i) {
        let (axis, v) = word(c)?;
        i += 1;
        let off = if axis == Axis::Either { None } else { list.get(i).and_then(|c| length(c, true, false)) };
        i += usize::from(off.is_some());
        parts.push((
            axis,
            match off {
                None => percent(v),
                Some(off) if v == 0.0 => off,
                Some(off) => {
                    let off = match off {
                        Val::Is(v, u) => Math::Is(-v, u),
                        Val::Math(m, _) => Math::Times(Box::new(Math::Is(-1.0, Unit::One)), Box::new((*m).clone())),
                        _ => return None,
                    };
                    Val::Math(Arc::new(Math::Sum(vec![Math::Is(100.0, Unit::Percent), off])), Type::LENGTH)
                }
            },
        ));
    }
    match parts.as_slice() {
        [(x, _), (y, _)] if x == y && *x != Axis::Either => None,
        [(x, a), (y, b)] if *x == Axis::Down || *y == Axis::Across => two(b.clone(), a.clone()),
        [(_, a), (_, b)] => two(a.clone(), b.clone()),
        _ => None,
    }
}

pub(super) fn background_size(list: &[&Component]) -> Option<Val> {
    if let [c] = list {
        if let Some(v) = key(c, &["cover", "contain"]) {
            return Some(v);
        }
    }
    let one = |c: &Component| key(c, &["auto"]).or_else(|| length(c, true, true));
    match list {
        [a] => match one(a)? {
            Val::Key(k) => Some(Val::Key(k)),
            v => Some(Val::Row(vec![v, Val::Key("auto")].into())),
        },
        [a, b] => Some(match (one(a)?, one(b)?) {
            (Val::Key(k), Val::Key(_)) => Val::Key(k),
            (a, b) => Val::Row(vec![a, b].into()),
        }),
        _ => None,
    }
}

pub(super) fn repeat(list: &[&Component]) -> Option<Val> {
    const KEYS: &[&str] = &["repeat", "space", "round", "no-repeat"];
    match list {
        [c] => key(c, &["repeat-x", "repeat-y"]).or_else(|| key(c, KEYS)),
        [a, b] => Some(match (key(a, KEYS)?, key(b, KEYS)?) {
            (a, b) if a == b => a,
            (Val::Key("repeat"), Val::Key("no-repeat")) => Val::Key("repeat-x"),
            (Val::Key("no-repeat"), Val::Key("repeat")) => Val::Key("repeat-y"),
            (a, b) => Val::Row(vec![a, b].into()),
        }),
        _ => None,
    }
}

/// `16 / 9`, with `auto` before or after.
fn ratio(list: &[&Component]) -> Option<Val> {
    let (auto, rest) = match list {
        [a] if is_key(a, "auto") => return Some(Val::Key("auto")),
        [a, rest @ ..] if is_key(a, "auto") => (true, rest),
        [rest @ .., a] if is_key(a, "auto") => (true, rest),
        rest => (false, rest),
    };
    let (a, b) = match rest {
        [a] => (number(a, false, 0.0)?, Val::Is(1.0, Unit::One)),
        [a, slash, b] if slash.is(&Token::Delim('/')) => (number(a, false, 0.0)?, number(b, false, 0.0)?),
        _ => return None,
    };
    let mut all = vec![a, Val::Key("/"), b];
    if auto {
        all.insert(0, Val::Key("auto"));
    }
    Some(Val::Row(all.into()))
}

pub(super) fn align(list: &[&Component], along: bool, keys: &'static [&'static str]) -> Option<Val> {
    let places = if keys.contains(&"space-between") { PLACES } else { SELVES };
    let old = |c: &Component| match key(c, &["flex-start", "flex-end"])? {
        Val::Key("flex-start") => Some(Val::Key("flow-start")),
        _ => Some(Val::Key("flow-end")),
    };
    let place =
        |c: &Component| old(c).or_else(|| key(c, places)).filter(|v| along || !matches!(v, Val::Key("left" | "right")));
    match list {
        [c] => key(c, keys).or_else(|| place(c)),
        [a, b] if is_key(b, "baseline") && keys.contains(&"baseline") => match key(a, &["first", "last"])? {
            Val::Key("first") => Some(Val::Key("baseline")),
            _ => Some(Val::Key("last baseline")),
        },
        [a, b] => {
            if let (true, Some(legacy), Some(p)) = (
                keys.contains(&"legacy"),
                key(a, &["legacy"]).or_else(|| key(b, &["legacy"])),
                key(a, &["left", "right", "center"]).or_else(|| key(b, &["left", "right", "center"])),
            ) {
                return Some(Val::Row(vec![legacy, p].into()));
            }
            Some(Val::Row(vec![key(a, &["safe", "unsafe"])?, place(b)?].into()))
        }
        _ => None,
    }
}
