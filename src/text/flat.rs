//! Flat styles (0.36): one style per piece of text instead of nested spans, as rich text areas keep their runs.
//!
//! A flat style is a span's style taken as sitting directly under a root style: what nested spans give a piece of
//! text, folded into one ([`nest`]) so that it computes to the same values under that root. Sizes stay relative to
//! the root where the spans made them relative (an `em` of an `em` is one `em` of the root's size), so a root whose
//! size changes later carries them along; `bolder` and `lighter` become weights (taken from the root's computed
//! weight). Lengths in `em` (line height, letter spacing, decoration thickness) move to the flat style's own size,
//! or to pixels where one size is in pixels and the other relative to the root. Decorations of nested spans join
//! into one: their lines together, the innermost's colour, style and thickness; a flat style's decoration is
//! placed by its own font (nested, by the decorating span's), so an underline across text of mixed sizes sits
//! under each part at that part's own offset.
//!
//! Apart from those decorations the fold is exact up to `f32` rounding of multiplied sizes (and the largest-size
//! clamp), which `flat_tests.rs` and the `rich_area` fuzz target check against nested spans.

use super::style::{bolder, clamp_weight, lighter, MAX_SIZE};
use super::{Computed, DecorationLine, DecorationThickness, FontSize, FontWeight, Length, LineHeight, RichText, Style};
use std::ops::Range;
use std::sync::Arc;

/// A font size as a flat style gives it: a factor of the root's, or pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rel {
    Root(f32),
    Px(f32),
}

/// A flat style's size (`None`: the root's).
fn rel_of(s: &Style) -> Option<Rel> {
    match s.font_size {
        Some(FontSize::Px(v)) if v.is_finite() => Some(Rel::Px(v.clamp(0.0, MAX_SIZE))),
        Some(FontSize::Em(e)) if e.is_finite() => Some(Rel::Root(e)),
        _ => None,
    }
}

/// The size `inner` gives under a parent of size `parent` (as `Style::compute` takes it).
fn nest_size(parent: Option<Rel>, inner: Option<FontSize>) -> Option<Rel> {
    match inner {
        Some(FontSize::Px(v)) if v.is_finite() => Some(Rel::Px(v.clamp(0.0, MAX_SIZE))),
        Some(FontSize::Em(e)) => match parent {
            None if e.is_finite() => Some(Rel::Root(e)),
            Some(Rel::Root(a)) if (a * e).is_finite() => Some(Rel::Root(a * e)),
            Some(Rel::Px(v)) if (v * e).is_finite() => Some(Rel::Px((v * e).clamp(0.0, MAX_SIZE))),
            _ => parent,
        },
        _ => parent,
    }
}

fn size_of(r: Option<Rel>) -> Option<FontSize> {
    r.map(|r| match r {
        Rel::Root(f) => FontSize::Em(f),
        Rel::Px(v) => FontSize::Px(v),
    })
}

/// A length set at an element of size `from`, for an element of size `to` that inherits it (sizes relative to the
/// root, whose computed size is `root_px`).
fn rebase(l: Length, from: Option<Rel>, to: Option<Rel>, root_px: f32) -> Length {
    let Length::Em(e) = l else { return l };
    if from == to {
        return l;
    }
    match (from.unwrap_or(Rel::Root(1.0)), to.unwrap_or(Rel::Root(1.0))) {
        (Rel::Px(v), _) => Length::Px(e * v),
        (Rel::Root(a), Rel::Root(b)) if b > 0.0 && (e * a / b).is_finite() => Length::Em(e * a / b),
        (Rel::Root(a), _) => Length::Px(e * a * root_px),
    }
}

/// A flat style's weight as a number (`root` for none).
fn weight_of(s: &Style, root: f32) -> f32 {
    resolve_weight(s.font_weight, root)
}

fn resolve_weight(w: Option<FontWeight>, parent: f32) -> f32 {
    match w {
        Some(FontWeight::Absolute(w)) => clamp_weight(w),
        Some(FontWeight::Bolder) => bolder(parent),
        Some(FontWeight::Lighter) => lighter(parent),
        None => parent,
    }
}

fn has_lines(s: &Style) -> bool {
    s.text_decoration_line.is_some_and(|l| !l.is_none())
}

/// The flat style of text inside `inner`, a span directly inside `outer`, itself a flat style under a root that
/// computes to `root` ([`Style::compute`]): one style that computes to what the two nested do (see the module).
pub(crate) fn nest(outer: &Style, inner: &Style, root: &Computed) -> Style {
    let so = rel_of(outer);
    let sr = nest_size(so, inner.font_size);
    let rpx = root.font_size;
    let pw = weight_of(outer, root.font_weight);
    let font_weight = match inner.font_weight {
        None => outer.font_weight.map(|_| FontWeight::Absolute(pw)),
        Some(w) => Some(FontWeight::Absolute(resolve_weight(Some(w), pw))),
    };
    let line_height = match inner.line_height {
        Some(lh) => Some(lh),
        None => outer.line_height.map(|lh| match lh {
            LineHeight::Length(l) => LineHeight::Length(rebase(l, so, sr, rpx)),
            other => other,
        }),
    };
    let letter_spacing = inner.letter_spacing.or(outer.letter_spacing.map(|l| rebase(l, so, sr, rpx)));
    let color = inner.color.or(outer.color);
    let mut out = Style {
        font_family: inner.font_family.clone().or_else(|| outer.font_family.clone()),
        font_size: size_of(sr),
        font_weight,
        font_style: inner.font_style.or(outer.font_style),
        font_stretch: inner.font_stretch.or(outer.font_stretch),
        color,
        line_height,
        letter_spacing,
        ..Style::default()
    };
    if has_lines(inner) {
        let mut line = inner.text_decoration_line.unwrap_or_default();
        if let Some(o) = outer.text_decoration_line.filter(|_| has_lines(outer)) {
            line = DecorationLine {
                underline: line.underline || o.underline,
                overline: line.overline || o.overline,
                line_through: line.line_through || o.line_through,
            };
        }
        out.text_decoration_line = Some(line);
        out.text_decoration_color = inner.text_decoration_color;
        out.text_decoration_style = inner.text_decoration_style;
        out.text_decoration_thickness = inner.text_decoration_thickness;
    } else if has_lines(outer) {
        out.text_decoration_line = outer.text_decoration_line;
        // `currentcolor` is the decorating span's colour: keep it if the inner span changes the colour.
        out.text_decoration_color = match outer.text_decoration_color {
            None if inner.color.is_some() => Some(outer.color.unwrap_or(root.color)),
            c => c,
        };
        out.text_decoration_style = outer.text_decoration_style;
        out.text_decoration_thickness = outer.text_decoration_thickness.map(|t| match t {
            DecorationThickness::Length(l) => DecorationThickness::Length(rebase(l, so, sr, rpx)),
            other => other,
        });
    }
    out
}

/// A piece of rich text with one flat style and one tag (the innermost tagged span's; 0 for none).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FlatSpan {
    pub range: Range<usize>,
    pub style: Arc<Style>,
    pub tag: u64,
}

/// `rich`'s spans folded into flat styles under its root (which computes to `root`): pieces in order covering
/// the whole text, neighbours differing in style or tag (none for empty text).
pub(crate) fn flat_spans(rich: &RichText, root: &Computed) -> Vec<FlatSpan> {
    let spans = rich.spans();
    let len = rich.text().len();
    // Spans as a tree, as `RichText::style_runs` walks them: by start, longer (outer) first, then as pushed.
    let mut order: Vec<usize> = (0..spans.len()).filter(|&i| !spans[i].range.is_empty()).collect();
    order.sort_by(|&a, &b| {
        let (ra, rb) = (&spans[a].range, &spans[b].range);
        ra.start.cmp(&rb.start).then(rb.end.cmp(&ra.end)).then(a.cmp(&b))
    });
    let mut out: Vec<FlatSpan> = Vec::new();
    let mut push = |range: Range<usize>, style: &Arc<Style>, tag: u64| {
        if range.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.tag == tag && last.range.end == range.start && *last.style == **style {
                last.range.end = range.end;
                return;
            }
        }
        out.push(FlatSpan { range, style: style.clone(), tag });
    };
    let mut stack: Vec<(usize, Arc<Style>, u64)> = vec![(len, Arc::new(Style::new()), 0)];
    let mut at = 0usize;
    for &i in &order {
        let s = &spans[i];
        while stack.len() > 1 && stack.last().is_some_and(|t| t.0 <= s.range.start) {
            let (end, style, tag) = stack.pop().expect("more than the root");
            push(at..end, &style, tag);
            at = end;
        }
        let (_, parent, ptag) = stack.last().cloned().expect("the root stays");
        push(at..s.range.start, &parent, ptag);
        at = s.range.start;
        let style = Arc::new(nest(&parent, &s.style, root));
        stack.push((s.range.end, style, if s.tag != 0 { s.tag } else { ptag }));
    }
    while let Some((end, style, tag)) = stack.pop() {
        push(at..end, &style, tag);
        at = end;
    }
    out
}

/// `base` with what `over` sets put in its place, property by property, as a span directly under the root (an
/// `em` size of the root's size, `bolder` from the root's weight; lengths in `em` of the result's own size).
pub(crate) fn apply(base: &Style, over: &Style, root: &Computed) -> Style {
    let mut s = base.clone();
    macro_rules! take {
        ($($f:ident),*) => {$( if over.$f.is_some() { s.$f = over.$f.clone(); } )*};
    }
    take!(
        font_family,
        font_size,
        font_style,
        font_stretch,
        color,
        line_height,
        letter_spacing,
        text_decoration_line,
        text_decoration_color,
        text_decoration_style,
        text_decoration_thickness
    );
    if let Some(w) = over.font_weight {
        s.font_weight = Some(FontWeight::Absolute(resolve_weight(Some(w), root.font_weight)));
    }
    s
}

/// The CSS properties a flat style has, by name, for clearing them.
pub(crate) const PROPERTIES: [&str; 12] = [
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-stretch",
    "color",
    "line-height",
    "letter-spacing",
    "text-decoration-line",
    "text-decoration-color",
    "text-decoration-style",
    "text-decoration-thickness",
];

/// Properties to clear, from CSS property names (shorthands `font` and `text-decoration` name their parts): a mask
/// of [`PROPERTIES`] bits. `None` for a name that is not one of them.
pub(crate) fn property_mask<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<u16> {
    let mut mask = 0u16;
    for n in names {
        let n = n.trim().to_ascii_lowercase();
        let bits = match n.as_str() {
            "font" => 0b1_1111,
            "text-decoration" => 0b1111 << 8,
            _ => 1 << PROPERTIES.iter().position(|p| *p == n)?,
        };
        mask |= bits;
    }
    Some(mask)
}

/// The decoration's properties, as [`property_mask`] gives them for `text-decoration`.
pub(crate) const DECORATION: u16 = 0b1111 << 8;

/// The decoration a style draws, if it has any line: a style with nothing but it, its colour set when it is not the
/// text's own (`currentcolor` is the colour `s` gives, so text in another colour keeps the line's).
pub(crate) fn own_lines(s: &Style) -> Option<Style> {
    has_lines(s).then(|| Style {
        color: s.color,
        text_decoration_line: s.text_decoration_line,
        text_decoration_color: s.text_decoration_color,
        text_decoration_style: s.text_decoration_style,
        text_decoration_thickness: s.text_decoration_thickness,
        ..Style::default()
    })
}

/// `s` with the decoration [`own_lines`] gave for its root, whose size is `root_px`, as its own.
pub(crate) fn with_lines(s: &Style, lines: &Style, root_px: f32) -> Style {
    let sized = s.font_size.is_some();
    Style {
        text_decoration_line: lines.text_decoration_line,
        text_decoration_color: match lines.text_decoration_color {
            None if s.color.is_some() => Some(lines.color.unwrap_or(Computed::default().color)),
            c => c,
        },
        text_decoration_style: lines.text_decoration_style,
        text_decoration_thickness: lines.text_decoration_thickness.map(|t| match t {
            DecorationThickness::Length(Length::Em(e)) if sized => DecorationThickness::Length(Length::Px(e * root_px)),
            t => t,
        }),
        ..s.clone()
    }
}

/// `base` without the properties in `mask` ([`property_mask`]).
pub(crate) fn clear(base: &Style, mask: u16) -> Style {
    let mut s = base.clone();
    let on = |i: u32| mask & (1 << i) != 0;
    if on(0) {
        s.font_family = None;
    }
    if on(1) {
        s.font_size = None;
    }
    if on(2) {
        s.font_weight = None;
    }
    if on(3) {
        s.font_style = None;
    }
    if on(4) {
        s.font_stretch = None;
    }
    if on(5) {
        s.color = None;
    }
    if on(6) {
        s.line_height = None;
    }
    if on(7) {
        s.letter_spacing = None;
    }
    if on(8) {
        s.text_decoration_line = None;
    }
    if on(9) {
        s.text_decoration_color = None;
    }
    if on(10) {
        s.text_decoration_style = None;
    }
    if on(11) {
        s.text_decoration_thickness = None;
    }
    s
}

/// A computed style as a style with every property set (`text`: the colour to report for the UI's inherited
/// colour, [`super::INHERIT`]). Decorations join as [`nest`] joins them.
pub(crate) fn report(c: &Computed, text: super::Rgba) -> Style {
    let color = if c.color == super::INHERIT { text } else { c.color };
    let mut line = DecorationLine::none();
    for d in c.decorations.iter() {
        line.underline |= d.line.underline;
        line.overline |= d.line.overline;
        line.line_through |= d.line.line_through;
    }
    let last = c.decorations.last();
    let deco_color = last.map_or(color, |d| if d.color == super::INHERIT { text } else { d.color });
    let thickness = match last.map(|d| d.thickness) {
        None | Some(super::ComputedThickness::Auto) => DecorationThickness::Auto,
        Some(super::ComputedThickness::FromFont) => DecorationThickness::FromFont,
        Some(super::ComputedThickness::Px(v)) => DecorationThickness::Length(Length::Px(v)),
    };
    Style {
        font_family: Some(c.font_family.to_vec()),
        font_size: Some(FontSize::Px(c.font_size)),
        font_weight: Some(FontWeight::Absolute(c.font_weight)),
        font_style: Some(c.font_style),
        font_stretch: Some(c.font_stretch),
        color: Some(color),
        line_height: Some(match c.line_height {
            super::ComputedLineHeight::Normal => LineHeight::Normal,
            super::ComputedLineHeight::Number(n) => LineHeight::Number(n),
            super::ComputedLineHeight::Px(v) => LineHeight::Length(Length::Px(v)),
        }),
        letter_spacing: Some(Length::Px(c.letter_spacing)),
        text_decoration_line: Some(line),
        text_decoration_color: Some(deco_color),
        text_decoration_style: Some(last.map(|d| d.style).unwrap_or_default()),
        text_decoration_thickness: Some(thickness),
    }
}

/// The properties `a` and `b` agree on (others unset): what a range with several styles reports.
pub(crate) fn common(a: &Style, b: &Style) -> Style {
    let mut s = a.clone();
    macro_rules! keep {
        ($($f:ident),*) => {$( if a.$f != b.$f { s.$f = None; } )*};
    }
    keep!(
        font_family,
        font_size,
        font_weight,
        font_style,
        font_stretch,
        color,
        line_height,
        letter_spacing,
        text_decoration_line,
        text_decoration_color,
        text_decoration_style,
        text_decoration_thickness
    );
    s
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}

/// Whether two computed styles look the same as flattening keeps it (see the module): sizes and lengths within
/// rounding; decorations by their lines, colours and styles, and only when `a` has at most one (else by lines).
fn same_computed(a: &Computed, b: &Computed) -> Result<(), String> {
    use super::ComputedLineHeight as L;
    let lh = match (a.line_height, b.line_height) {
        (L::Px(x), L::Px(y)) => close(x, y),
        (L::Number(x), L::Number(y)) => close(x, y),
        (x, y) => x == y,
    };
    let lines = |c: &Computed| {
        c.decorations.iter().fold(DecorationLine::none(), |l, d| DecorationLine {
            underline: l.underline || d.line.underline,
            overline: l.overline || d.line.overline,
            line_through: l.line_through || d.line.line_through,
        })
    };
    let deco_ok = if a.decorations.len() <= 1 {
        let f = |c: &Computed| c.decorations.iter().map(|d| (d.line, d.color, d.style)).collect::<Vec<_>>();
        f(a) == f(b)
    } else {
        lines(a) == lines(b)
    };
    let ok = a.font_family == b.font_family
        && close(a.font_size, b.font_size)
        && a.font_weight == b.font_weight
        && a.font_style == b.font_style
        && a.font_stretch == b.font_stretch
        && a.color == b.color
        && lh
        && close(a.letter_spacing, b.letter_spacing)
        && deco_ok;
    if ok {
        Ok(())
    } else {
        Err(format!("{a:?}\n  differs from\n{b:?}"))
    }
}

/// Checks that `b` (rich text read back from a rich text area, say) looks as `a` does, byte by byte, as flattening
/// keeps the look (see the module), and that their links match: the same tag at each byte. For tests and fuzz
/// targets.
#[doc(hidden)]
pub fn check_same_look(a: &RichText, b: &RichText) -> Result<(), String> {
    if a.text() != b.text() {
        return Err(format!("text {:?} vs {:?}", a.text(), b.text()));
    }
    let per_byte = |r: &RichText| {
        let mut v = Vec::with_capacity(r.text().len());
        for run in r.style_runs() {
            v.extend(std::iter::repeat_n(run.style.clone(), run.range.len()));
        }
        v
    };
    let (x, y) = (per_byte(a), per_byte(b));
    for (i, ((p, q), c)) in x.iter().zip(&y).zip(a.text().bytes()).enumerate() {
        if c == b'\n' {
            continue; // a line break keeps no style in a text area
        }
        same_computed(p, q).map_err(|m| format!("byte {i}: {m}"))?;
        let (ta, tb) = (a.tagged_span_at(i).map(|t| t.tag), b.tagged_span_at(i).map(|t| t.tag));
        if ta != tb {
            return Err(format!("byte {i}: tag {ta:?} vs {tb:?}"));
        }
    }
    Ok(())
}

/// `rich` flattened (as a text area takes it under its root alone) and built again from its flat spans.
#[doc(hidden)]
pub fn flatten(rich: &RichText) -> RichText {
    let root = rich.root().compute(&Computed::default());
    let mut out = RichText::new(rich.text(), rich.root().clone());
    for s in flat_spans(rich, &root) {
        let _ = out.push_tagged_span(s.range, (*s.style).clone(), s.tag);
    }
    out
}

#[cfg(test)]
#[path = "flat_tests.rs"]
mod tests;
