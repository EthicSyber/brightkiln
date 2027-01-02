//! What a chart is made of at a size: shapes, lines and texts at places in it, the same for every way to draw it.

use super::axis::{ends, ticks, Along, Label, Tick};
use super::{look, Axis, Chart, Kind, Marker, Scale, Series};
use crate::surface::Color;
use crate::text::{FontSet, FontWeight, LayoutOptions, RichText, Style};

pub(super) type P = [f64; 2];
/// Left, top, right and bottom.
pub(super) type Box4 = [f64; 4];

/// Sizes of text.
const TITLE: f64 = 16.0;
const NAME: f64 = 12.0;
const SMALL: f64 = 11.0;
/// The room at the edges.
const PAD: f64 = 12.0;
/// How far marks stand out of an axis.
const OUT: f64 = 4.0;

/// Which end of a bar is rounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Round {
    None,
    Top,
    Bottom,
    Left,
    Right,
}

/// Where a text's place is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Anchor {
    Start,
    Middle,
    End,
}

/// A text; its place is on its baseline.
#[derive(Clone, Debug)]
pub(super) struct Words {
    pub at: P,
    pub label: Label,
    pub px: f64,
    pub bold: bool,
    pub color: Color,
    pub anchor: Anchor,
    /// Read from the bottom up.
    pub up: bool,
}

/// One thing to draw, in the chart's own pixels.
#[derive(Clone, Debug)]
pub(super) enum Mark {
    /// A box with its edges on whole pixels, at least one pixel wide and high.
    Box {
        r: Box4,
        color: Color,
    },
    Bar {
        r: Box4,
        round: Round,
        color: Color,
    },
    Lines {
        runs: Vec<Vec<P>>,
        width: f64,
        color: Color,
        dashed: bool,
    },
    Dots {
        shape: Marker,
        size: f64,
        at: Vec<P>,
        color: Color,
        ring: Color,
    },
    Words(Words),
    /// The cells of a series.
    Cells {
        r: Box4,
        series: usize,
    },
    /// The colours of the cells, from the bottom to the top.
    Ramp {
        r: Box4,
    },
    /// What follows, up to `Free`, only shows inside.
    Within(Box4),
    Free,
}

/// A chart's shapes and where its numbers lie.
#[derive(Debug)]
pub(super) struct Plan {
    pub marks: Vec<Mark>,
    pub frame: Frame,
    pub colors: Colors,
}

/// Where numbers lie in a chart.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    /// The box that the data is drawn in.
    pub plot: Box4,
    /// The axes, of x and y.
    pub axes: [Along; 2],
    /// The x axis goes down the side, the y axis along the bottom.
    pub flipped: bool,
    /// The axis at the side goes down instead of up.
    pub down: bool,
}

impl Frame {
    /// The place of a number along an axis.
    pub fn along(&self, axis: usize, v: f64) -> f64 {
        self.spot(axis, self.axes[axis].place(v))
    }

    fn spot(&self, axis: usize, t: f64) -> f64 {
        let [x0, y0, x1, y1] = self.plot;
        match ((axis == 0) != self.flipped, self.down) {
            (true, _) => x0 + t * (x1 - x0),
            (false, true) => y0 + t * (y1 - y0),
            (false, false) => y1 - t * (y1 - y0),
        }
    }

    pub fn at(&self, x: f64, y: f64) -> P {
        let (a, b) = (self.along(0, x), self.along(1, y));
        if self.flipped {
            [b, a]
        } else {
            [a, b]
        }
    }

    /// The number of an axis at a place.
    pub fn number(&self, axis: usize, p: P) -> f64 {
        let [x0, y0, x1, y1] = self.plot;
        let t = match ((axis == 0) != self.flipped, self.down) {
            (true, _) => (p[0] - x0) / (x1 - x0),
            (false, true) => (p[1] - y0) / (y1 - y0),
            (false, false) => (y1 - p[1]) / (y1 - y0),
        };
        self.axes[axis].number(t)
    }
}

/// The colours of the cells of heat maps.
#[derive(Clone, Copy, Debug)]
pub(super) struct Colors {
    pub along: Along,
    pub middle: Option<f64>,
    pub dark: bool,
}

impl Colors {
    /// The colour of a number; none for NaN and what a logarithmic scale has no place for.
    pub fn of(&self, v: f64) -> Option<Color> {
        // infinities get the colours at the ends
        let v = if v == f64::INFINITY {
            self.along.hi
        } else if v == f64::NEG_INFINITY {
            self.along.lo
        } else {
            v
        };
        let t = self.along.place(v).clamp(0.0, 1.0);
        (!t.is_nan()).then(|| self.at(t))
    }

    /// The colour at a place of the scale.
    pub fn at(&self, t: f64) -> Color {
        match self.middle.map(|m| self.along.place(m).clamp(0.0, 1.0)) {
            Some(m) if t < m => look::two_sided(0.5 * t / m, self.dark),
            Some(m) if t > m => look::two_sided(0.5 + 0.5 * (t - m) / (1.0 - m), self.dark),
            Some(_) => look::two_sided(0.5, self.dark),
            None => look::ramp(t, self.dark),
        }
    }
}

/// Lays text out in a set of fonts.
pub(super) struct Texts<'a> {
    pub set: &'a FontSet,
}

impl Texts<'_> {
    pub fn style(px: f64, bold: bool, color: Color) -> Style {
        let c = [color.r, color.g, color.b, color.a].map(|v| f32::from(v) / 255.0);
        let s = Style::new().size_px(px as f32).color(c);
        if bold {
            s.weight(FontWeight::Absolute(700.0))
        } else {
            s
        }
    }

    fn width(&self, text: &str, px: f64, bold: bool) -> f64 {
        if text.is_empty() {
            return 0.0;
        }
        let rich = RichText::new(text, Self::style(px, bold, Color::new(0, 0, 0, 255)));
        f64::from(self.set.layout(&rich, &LayoutOptions::new()).size().0)
    }

    pub fn label(&self, l: &Label, px: f64, bold: bool) -> f64 {
        self.width(&l.text, px, bold) + self.width(&l.raised, px * RAISED, bold)
    }

    /// As much of a text as `room` has place for, with an ellipsis if that is not all.
    fn cut(&self, text: &str, px: f64, bold: bool, room: f64) -> String {
        if self.width(text, px, bold) <= room {
            return text.to_string();
        }
        let ends: Vec<usize> = text.char_indices().map(|c| c.0).collect();
        let with = |n: usize| format!("{}…", text[..ends[n]].trim_end());
        // the most characters that fit
        let (mut fits, mut not) = (0, ends.len());
        while fits + 1 < not {
            let half = (fits + not) / 2;
            if self.width(&with(half), px, bold) <= room {
                fits = half;
            } else {
                not = half;
            }
        }
        if fits == 0 {
            String::new()
        } else {
            with(fits)
        }
    }
}

/// How large a raised exponent is next to its number, and how far it is raised.
pub(super) const RAISED: f64 = 0.75;
pub(super) const RAISED_BY: f64 = 0.4;

/// The smallest and largest of numbers, those that an axis has no place for left out.
fn spread(v: impl Iterator<Item = f64>, scale: Scale) -> [f64; 2] {
    v.filter(|v| v.is_finite() && (scale == Scale::Linear || *v > 0.0))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| [a.min(v), b.max(v)])
}

fn both(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0].min(b[0]), a[1].max(b[1])]
}

impl Series {
    /// What the series has along an axis.
    fn reach(&self, axis: usize, scale: Scale) -> [f64; 2] {
        if let Kind::Cells { extent, rows, cols, .. } | Kind::Contours { extent, rows, cols, .. } = &self.kind {
            let e = extent.unwrap_or([-0.5, *cols as f64 - 0.5, -0.5, *rows as f64 - 0.5]);
            return spread([e[2 * axis], e[2 * axis + 1]].into_iter(), scale);
        }
        let v = if axis == 0 { &self.x } else { &self.y };
        let mut r = spread(v.iter().copied(), scale);
        if let Some([below, above]) = &self.errors[axis] {
            r = both(r, spread(v.iter().zip(below).map(|(v, e)| v - e), scale));
            r = both(r, spread(v.iter().zip(above).map(|(v, e)| v + e), scale));
        }
        r
    }

    fn is_bars(&self) -> bool {
        matches!(self.kind, Kind::Bars | Kind::Histogram)
    }
}

/// The least distance between two different numbers of a sorted list, on the axis' own scale.
fn least_gap(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|v| !v.is_nan());
    v.sort_by(f64::total_cmp);
    v.windows(2).map(|w| w[1] - w[0]).filter(|&d| d > 0.0).min_by(f64::total_cmp)
}

/// The ends of the axis of x or y.
fn range(chart: &Chart, axis: usize) -> Along {
    let a = &chart.axes[axis];
    let mut r = [f64::INFINITY, f64::NEG_INFINITY];
    for s in &chart.series {
        r = both(r, s.reach(axis, a.scale));
    }
    let bars: Vec<&Series> = chart.series.iter().filter(|s| matches!(s.kind, Kind::Bars)).map(|s| &**s).collect();
    let mut room = 0.04;
    if axis == 0 {
        if !bars.is_empty() && r[0] <= r[1] {
            // half a bar's place on both sides
            let place = |v: f64| if a.scale == Scale::Log { crate::num::math::log10(v) } else { v };
            let gap = least_gap(bars.iter().flat_map(|s| &s.x).map(|&v| place(v)).collect());
            match a.scale {
                Scale::Linear => {
                    let half = gap.unwrap_or(1.0) * 0.5;
                    r = [(r[0] - half).max(f64::MIN), (r[1] + half).min(f64::MAX)];
                }
                Scale::Log => {
                    let by = crate::num::math::exp10(gap.unwrap_or(1.0) * 0.5);
                    r = [(r[0] / by).max(5e-324), (r[1] * by).min(f64::MAX)];
                }
            }
            room = 0.0;
        } else if chart.series.iter().all(|s| s.kind == Kind::Histogram || s.kind.is_grid()) {
            room = 0.0;
        }
    } else if chart.series.iter().all(|s| s.kind.is_grid()) {
        room = 0.0;
    }
    if !a.names.is_empty() {
        // (the name at 0 has no place on a logarithmic axis)
        let first = if a.scale == Scale::Log { 0.5 } else { -0.5 };
        r = both(r, [first, (a.names.len() as f64 - 0.5).max(first)]);
        room = 0.0;
    }
    let zero = axis == 1 && chart.series.iter().any(|s| s.is_bars());
    let [lo, hi] = ends(r[0], r[1], a.range, a.scale, room, zero);
    Along { lo, hi, scale: a.scale }
}

/// Whether the colours of a series' lines say at which level they are: for contours without a colour of their own, and with no heat map below.
fn by_level(chart: &Chart, s: &Series) -> bool {
    let filled = chart.series.iter().any(|s| matches!(s.kind, Kind::Cells { .. }));
    !filled && s.color.is_none() && matches!(s.kind, Kind::Contours { .. })
}

fn colors(chart: &Chart) -> Colors {
    let a = &chart.axes[Axis::Color as usize];
    let mut r = [f64::INFINITY, f64::NEG_INFINITY];
    for s in &chart.series {
        match &s.kind {
            // (contours whose lines do not show their levels by colour may be of other numbers than the heat map)
            Kind::Contours { .. } if !by_level(chart, s) => {}
            Kind::Cells { values, .. } => r = both(r, spread(values.iter().copied(), a.scale)),
            Kind::Contours { span, .. } => r = both(r, spread(span.iter().copied(), a.scale)),
            _ => {}
        }
    }
    if let (Some(m), Scale::Linear, true) = (chart.middle, a.scale, r[0] <= r[1]) {
        // both sides reach as far, so that colours as strong mean numbers as far from the middle
        let by = (r[1] * 0.5 - m * 0.5).max(m * 0.5 - r[0] * 0.5).max(0.0);
        r = [(m - by - by).max(f64::MIN), (m + by + by).min(f64::MAX)];
    }
    let [lo, hi] = ends(r[0], r[1], a.range, a.scale, 0.0, false);
    Colors { along: Along { lo, hi, scale: a.scale }, middle: chart.middle, dark: chart.theme.is_dark() }
}

/// What stands along an axis: the marks, small marks, and the room it takes beside the plot.
struct Side {
    ticks: Vec<Tick>,
    small: Vec<f64>,
    /// The names go up instead of across.
    up: bool,
    room: f64,
}

fn side(chart: &Chart, texts: &Texts, axis: usize, along: &Along, len: f64, across: bool, limit: f64) -> Side {
    let names = &chart.axes[axis].names;
    if !names.is_empty() {
        let slot = len / (along.hi - along.lo).max(1.0);
        let mut ticks: Vec<Tick> = names
            .iter()
            .enumerate()
            .filter(|(i, _)| (along.lo..=along.hi).contains(&(*i as f64)))
            .map(|(i, n)| Tick { at: i as f64, label: Label::plain(n.clone()) })
            .collect();
        let widest = |t: &[Tick]| t.iter().map(|t| texts.label(&t.label, SMALL, false)).fold(0.0, f64::max);
        let up = across && widest(&ticks) > slot - 6.0;
        if !across || up {
            // one line each: where there is no room for that, only some of them
            let every = ((SMALL * 1.3 / slot).ceil().clamp(1.0, 1e9) as usize).max(1);
            ticks = ticks.into_iter().step_by(every).collect();
            for t in &mut ticks {
                t.label.text = texts.cut(&t.label.text, SMALL, false, limit);
            }
        }
        let room = if across && !up { SMALL * 1.3 } else { widest(&ticks) };
        return Side { ticks, small: Vec::new(), up, room: room + OUT + 4.0 };
    }
    let mut most = (len / if across { 56.0 } else { 34.0 }).clamp(2.0, 10.0) as usize;
    loop {
        let (t, small) = ticks(along, most);
        let sizes: Vec<f64> = t.iter().map(|t| texts.label(&t.label, SMALL, false)).collect();
        let fits = !across
            || t.windows(2)
                .zip(sizes.windows(2))
                .all(|(t, s)| (along.place(t[1].at) - along.place(t[0].at)) * len >= (s[0] + s[1]) * 0.5 + 10.0);
        if fits || most == 2 {
            let widest = sizes.iter().copied().fold(0.0, f64::max);
            let t = if fits { t } else { t.into_iter().take(1).collect() };
            return Side { ticks: t, small, up: false, room: if across { SMALL * 1.3 } else { widest } + OUT + 4.0 };
        }
        most -= 1;
    }
}

/// Lays a chart out `w` by `h` pixels large.
pub(super) fn plan(chart: &Chart, w: f64, h: f64, set: &FontSet) -> Plan {
    let texts = Texts { set };
    let look = chart.look();
    let mut marks = Vec::new();
    let axes = [range(chart, 0), range(chart, 1)];
    let colors = colors(chart);
    let filled = chart.series.iter().any(|s| matches!(s.kind, Kind::Cells { .. }));
    let by_level = |s: &Series| by_level(chart, s);
    // is there something whose colours mean numbers?
    let cells = filled || chart.series.iter().any(|s| by_level(s));
    let flipped = chart.sideways;
    // the axis at the bottom and the one at the side
    let (hor, ver) = if flipped { (1, 0) } else { (0, 1) };
    let down = if flipped {
        !chart.axes[0].names.is_empty()
    } else {
        let plain =
            |s: &Series| matches!(s.kind, Kind::Cells { extent: None, .. } | Kind::Contours { extent: None, .. });
        !chart.series.is_empty() && chart.series.iter().all(|s| plain(s))
    };
    if look.background.a > 0 {
        marks.push(Mark::Box { r: [0.0, 0.0, w, h], color: look.background });
    }
    let words = |at: P, label: Label, px: f64, color: Color, anchor: Anchor| Words {
        at,
        label,
        px,
        bold: false,
        color,
        anchor,
        up: false,
    };

    // What goes over the plot.
    let mut top = PAD;
    if !chart.title.is_empty() {
        let text = texts.cut(&chart.title, TITLE, true, w - 2.0 * PAD);
        let label = Label::plain(text);
        marks.push(Mark::Words(Words {
            bold: true,
            ..words([PAD, top + TITLE * 0.9], label, TITLE, look.text, Anchor::Start)
        }));
        top += TITLE * 1.3 + 6.0;
    }
    let named: Vec<usize> = (0..chart.series.len())
        .filter(|&i| !chart.series[i].label.is_empty() && !matches!(chart.series[i].kind, Kind::Cells { .. }))
        .collect();
    if chart.legend.unwrap_or(named.len() > 1) && !named.is_empty() {
        let (mut x, line) = (PAD, NAME * 1.5);
        let first = top;
        for &i in &named {
            let s = &chart.series[i];
            let text = texts.cut(&s.label, NAME, false, w - 2.0 * PAD - 22.0);
            let wide = 22.0 + texts.width(&text, NAME, false);
            if x > PAD && x + wide > w - PAD {
                (x, top) = (PAD, top + line);
                if top - first > h / 4.0 {
                    top -= line; // no room for the rest
                    break;
                }
            }
            key(chart, i, [x, top + line * 0.45], &mut marks);
            let at = [x + 22.0, top + line * 0.45 + NAME * 0.33];
            marks.push(Mark::Words(words(at, Label::plain(text), NAME, look.text, Anchor::Start)));
            x += wide + 16.0;
        }
        top += line + 4.0;
    }
    let top = top + 4.0;

    // What goes beside it; how much room that takes depends on the marks, and those on the room that is left.
    let name = |a: usize| if chart.axes[a].label.is_empty() { 0.0 } else { NAME * 1.3 + 4.0 };
    let (mut left, mut right, mut bottom) = (60.0, PAD, 40.0);
    let bar_height = (h - top - bottom).max(1.0);
    let scale_side =
        cells.then(|| side(chart, &texts, Axis::Color as usize, &colors.along, bar_height, false, w * 0.3));
    let scale_room = scale_side.as_ref().map_or(0.0, |s| 16.0 + 12.0 + s.room + name(Axis::Color as usize));
    let mut sides = None;
    for _ in 0..3 {
        let (pw, ph) = ((w - left - right).max(1.0), (h - top - bottom).max(1.0));
        let b = side(chart, &texts, hor, &axes[hor], pw, true, h * 0.3);
        let l = side(chart, &texts, ver, &axes[ver], ph, false, w * 0.35);
        left = PAD + name(ver) + l.room;
        bottom = PAD + name(hor) + b.room;
        // half of the last number at the bottom may stand out
        let over = if b.up { None } else { b.ticks.last() };
        let over = over.map_or(0.0, |t| texts.label(&t.label, SMALL, false) * 0.5 - (1.0 - axes[hor].place(t.at)) * pw);
        right = PAD + scale_room.max(over);
        sides = Some((b, l));
    }
    let mut plot = [left, top, w - right, h - bottom];
    let bare = plot[2] - plot[0] < 24.0 || plot[3] - plot[1] < 24.0;
    if bare {
        // too small for numbers: only the data
        marks.truncate(usize::from(look.background.a > 0));
        let edge = PAD.min(w * 0.1).min(h * 0.1);
        plot = [edge, edge, w - edge, h - edge];
    }
    // whole pixels, so that a grid is as sharp as it can be
    let plot = [
        plot[0].round(),
        plot[1].round(),
        plot[2].round().max(plot[0].round() + 1.0),
        plot[3].round().max(plot[1].round() + 1.0),
    ];
    let frame = Frame { plot, axes, flipped, down };
    let [x0, y0, x1, y1] = plot;
    let sides = if bare { None } else { sides };

    // The grid, under the data.
    let bars = chart.series.iter().any(|s| s.is_bars());
    if let (Some((b, l)), false, true) = (&sides, filled, chart.grid) {
        if chart.axes[ver].names.is_empty() && !(bars && ver == 0) {
            for t in &l.ticks {
                let y = frame.along(ver, t.at);
                marks.push(Mark::Box { r: [x0, y - 0.5, x1, y + 0.5], color: look.grid });
            }
        }
        if chart.axes[hor].names.is_empty() && !(bars && hor == 0) {
            for t in &b.ticks {
                let x = frame.along(hor, t.at);
                marks.push(Mark::Box { r: [x - 0.5, y0, x + 0.5, y1], color: look.grid });
            }
        }
    }

    marks.push(Mark::Within(plot));
    for (i, s) in chart.series.iter().enumerate() {
        if let Kind::Cells { extent, rows, cols, .. } = &s.kind {
            let e = extent.unwrap_or([-0.5, *cols as f64 - 0.5, -0.5, *rows as f64 - 0.5]);
            let (a, b) = (frame.at(e[0], e[2]), frame.at(e[1], e[3]));
            // an end that a logarithmic axis has no place for is past its low end
            let or = |v: f64, axis: usize| if v.is_nan() { frame.spot(axis, 0.0) } else { v };
            let (a, b) = ([or(a[0], hor), or(a[1], ver)], [or(b[0], hor), or(b[1], ver)]);
            let r = [a[0].min(b[0]).max(x0), a[1].min(b[1]).max(y0), a[0].max(b[0]).min(x1), a[1].max(b[1]).min(y1)];
            if r[2] > r[0] && r[3] > r[1] {
                marks.push(Mark::Cells { r, series: i });
            }
        }
    }
    for s in &chart.series {
        let Kind::Contours { lines, extent, rows, cols, .. } = &s.kind else { continue };
        let place = |v: f64, axis: usize, count: usize| match extent {
            Some(e) => {
                let t = (v + 0.5) / count as f64;
                e[2 * axis] * (1.0 - t) + e[2 * axis + 1] * t
            }
            None => v,
        };
        let width = s.width.unwrap_or(1.5);
        for same in lines.chunk_by(|a, b| a.0 == b.0) {
            let color = if by_level(s) { colors.of(same[0].0) } else { Some(s.color.unwrap_or(look.text)) };
            let Some(color) = color else { continue };
            let points = |l: &(f64, Vec<P>)| {
                visible(l.1.iter().map(|p| [place(p[0], 0, *cols), place(p[1], 1, *rows)]), &frame, width + 4.0)
            };
            let runs: Vec<Vec<P>> = same.iter().flat_map(points).collect();
            if !runs.is_empty() {
                marks.push(Mark::Lines { runs, width, color, dashed: s.dashed });
            }
        }
    }
    bar_marks(chart, &frame, &mut marks);
    for i in 0..chart.series.len() {
        point_marks(chart, i, &frame, &mut marks);
    }
    marks.push(Mark::Free);

    // The axes with their numbers, over the data.
    let Some((b, l)) = sides else { return Plan { marks, frame, colors } };
    let base = |axis: usize| {
        // bars stand on 0 where it shows
        let v = axes[axis].place(0.0);
        if bars && axis == 1 && (0.0..=1.0).contains(&v) {
            frame.spot(axis, v)
        } else {
            f64::NAN
        }
    };
    let line = |r: Box4| Mark::Box { r, color: look.axis };
    let (bx, by) = (base(hor), base(ver));
    let by = if by.is_nan() { y1 } else { by };
    marks.push(line([x0, by - 0.5, x1, by + 0.5]));
    if !bx.is_nan() {
        marks.push(line([bx - 0.5, y0, bx + 0.5, y1]));
    } else if cells || flipped || !l.small.is_empty() {
        marks.push(line([x0 - 0.5, y0, x0 + 0.5, y1]));
    }
    let names_down = !chart.axes[hor].names.is_empty();
    for t in &b.ticks {
        let x = frame.along(hor, t.at);
        if !names_down {
            marks.push(line([x - 0.5, y1, x + 0.5, y1 + OUT]));
        }
        let y = y1 + OUT + 4.0;
        let w = if b.up {
            Words { up: true, ..words([x + SMALL * 0.35, y], t.label.clone(), SMALL, look.muted, Anchor::End) }
        } else {
            words([x, y + SMALL * 0.8], t.label.clone(), SMALL, look.muted, Anchor::Middle)
        };
        marks.push(Mark::Words(w));
    }
    for &v in &b.small {
        let x = frame.along(hor, v);
        marks.push(line([x - 0.5, y1, x + 0.5, y1 + OUT * 0.6]));
    }
    for t in &l.ticks {
        let y = frame.along(ver, t.at);
        let at = [x0 - OUT - 4.0, y + SMALL * 0.35];
        marks.push(Mark::Words(words(at, t.label.clone(), SMALL, look.muted, Anchor::End)));
    }
    for &v in &l.small {
        let y = frame.along(ver, v);
        marks.push(line([x0 - OUT * 0.6, y - 0.5, x0, y + 0.5]));
    }
    let title = |axis: usize, room: f64| {
        let text = &chart.axes[axis].label;
        (!text.is_empty()).then(|| Label::plain(texts.cut(text, NAME, false, room)))
    };
    if let Some(label) = title(hor, x1 - x0) {
        let at = [(x0 + x1) * 0.5, h - PAD - NAME * 0.25];
        marks.push(Mark::Words(words(at, label, NAME, look.text, Anchor::Middle)));
    }
    if let Some(label) = title(ver, y1 - y0) {
        let at = [PAD + NAME * 0.85, (y0 + y1) * 0.5];
        marks.push(Mark::Words(Words { up: true, ..words(at, label, NAME, look.text, Anchor::Middle) }));
    }
    if let Some(s) = scale_side {
        let x = x1 + 16.0;
        marks.push(Mark::Ramp { r: [x, y0, x + 12.0, y1] });
        for t in &s.ticks {
            let y = y1 - colors.along.place(t.at) * (y1 - y0);
            marks.push(line([x + 12.0, y - 0.5, x + 12.0 + OUT, y + 0.5]));
            let at = [x + 12.0 + OUT + 4.0, y + SMALL * 0.35];
            marks.push(Mark::Words(words(at, t.label.clone(), SMALL, look.muted, Anchor::Start)));
        }
        if let Some(label) = title(Axis::Color as usize, y1 - y0) {
            let at = [w - PAD - NAME * 0.25, (y0 + y1) * 0.5];
            marks.push(Mark::Words(Words { up: true, ..words(at, label, NAME, look.text, Anchor::Middle) }));
        }
    }
    Plan { marks, frame, colors }
}

/// What a series looks like, beside its name; `at` is the middle of its left edge.
fn key(chart: &Chart, i: usize, at: P, marks: &mut Vec<Mark>) {
    let (s, color) = (&chart.series[i], chart.color_of(i));
    match s.kind {
        Kind::Contours { .. } => {
            let runs = vec![vec![at, [at[0] + 16.0, at[1]]]];
            let color = s.color.unwrap_or(chart.look().text);
            marks.push(Mark::Lines { runs, width: s.width.unwrap_or(1.5).min(8.0), color, dashed: s.dashed });
        }
        Kind::Bars | Kind::Histogram | Kind::Cells { .. } => {
            marks.push(Mark::Bar {
                r: [at[0] + 3.0, at[1] - 5.0, at[0] + 13.0, at[1] + 5.0],
                round: Round::None,
                color,
            });
        }
        Kind::Line | Kind::Scatter => {
            if s.kind == Kind::Line {
                let runs = vec![vec![at, [at[0] + 16.0, at[1]]]];
                marks.push(Mark::Lines { runs, width: s.width.unwrap_or(2.0).min(8.0), color, dashed: s.dashed });
            }
            if let Some(shape) = s.shape(i) {
                let size = if s.kind == Kind::Scatter { s.width.unwrap_or(8.0).clamp(4.0, 12.0) } else { 8.0 };
                marks.push(Mark::Dots {
                    shape,
                    size,
                    at: vec![[at[0] + 8.0, at[1]]],
                    color,
                    ring: Color::new(0, 0, 0, 0),
                });
            }
        }
    }
}

/// The bars of every series, side by side where several have one at the same number, and histograms.
fn bar_marks(chart: &Chart, frame: &Frame, marks: &mut Vec<Mark>) {
    let foot = {
        let v = frame.along(1, 0.0);
        if v.is_nan() {
            frame.spot(1, 0.0)
        } else {
            v
        }
    };
    let (cross, value) = if frame.flipped { (1, 0) } else { (0, 1) };
    // a bar from `a` to `b` across, up to `top`
    let bar = |a: f64, b: f64, top: f64, round: bool, color: Color| {
        let mut r = [0.0; 4];
        (r[cross], r[cross + 2]) = (a.min(b), a.max(b));
        (r[value], r[value + 2]) = (top.min(foot), top.max(foot));
        let round = match (round, frame.flipped, top > foot) {
            (false, ..) => Round::None,
            (_, false, true) => Round::Bottom,
            (_, false, false) => Round::Top,
            (_, true, true) => Round::Right,
            (_, true, false) => Round::Left,
        };
        Mark::Bar { r: near(r, frame.plot), round, color }
    };
    // an infinite bar goes past the end of the axis
    let end = |v: f64| match v {
        f64::INFINITY => frame.spot(1, 2.0),
        f64::NEG_INFINITY => frame.spot(1, -1.0),
        v => frame.along(1, v),
    };
    let ink = chart.look().text;
    for (i, s) in chart.series.iter().enumerate().filter(|(_, s)| s.kind == Kind::Histogram) {
        for (e, &v) in s.x.windows(2).zip(&s.y) {
            let (a, b, top) = (frame.along(0, e[0]), frame.along(0, e[1]), end(v));
            let a = if a.is_nan() { frame.spot(0, 0.0) } else { a };
            if b.is_nan() || top.is_nan() {
                continue;
            }
            let inset = if (b - a).abs() > 4.0 { 0.5 } else { 0.0 };
            marks.push(bar(a.min(b) + inset, a.max(b) - inset, top, false, chart.color_of(i)));
        }
    }
    let group: Vec<usize> = (0..chart.series.len()).filter(|&i| chart.series[i].kind == Kind::Bars).collect();
    if group.is_empty() {
        return;
    }
    let all = group.iter().flat_map(|&i| &chart.series[i].x).map(|&v| frame.along(0, v)).collect();
    let across = (frame.plot[cross + 2] - frame.plot[cross]).max(1.0);
    let slot = least_gap(all).unwrap_or(across).min(across);
    let n = group.len() as f64;
    let space = if slot / n > 6.0 { 2.0 } else { 0.0 };
    let wide = ((slot * 0.8 - space * (n - 1.0)) / n).clamp(0.5, 32.0);
    for (j, &i) in group.iter().enumerate() {
        let s = &chart.series[i];
        let own = s.width.unwrap_or(wide);
        let shift = (j as f64 - (n - 1.0) * 0.5) * (wide + space);
        let mut runs = Vec::new();
        for (k, (&x, &y)) in s.x.iter().zip(&s.y).enumerate() {
            let (mid, top) = (frame.along(0, x) + shift, end(y));
            if mid.is_nan() || top.is_nan() {
                continue;
            }
            if top != foot {
                marks.push(bar(mid - own * 0.5, mid + own * 0.5, top, true, chart.color_of(i)));
            }
            whisker(s, k, 1, mid, frame, &mut runs);
        }
        if !runs.is_empty() {
            marks.push(Mark::Lines { runs, width: 1.5, color: ink, dashed: false });
        }
    }
}

/// The error bar of a series' point `k` along `axis`, with short lines across its ends; `mid` is its place on the other axis.
fn whisker(s: &Series, k: usize, axis: usize, mid: f64, frame: &Frame, runs: &mut Vec<Vec<P>>) {
    let Some([below, above]) = &s.errors[axis] else { return };
    let v = if axis == 0 { s.x[k] } else { s.y[k] };
    if !v.is_finite() || !(below[k] > 0.0 || above[k] > 0.0) || mid.is_nan() {
        return;
    }
    // past the end of a logarithmic axis, or of numbers: to the end of the plot and on, without a line across
    let place = |v: f64, past: f64| {
        let p = frame.along(axis, v);
        if p.is_nan() {
            (frame.spot(axis, past), false)
        } else {
            (p, true)
        }
    };
    let or0 = |e: f64| if e.is_nan() { 0.0 } else { e };
    let (a, b) = (place(v - or0(below[k]), -1.0), place(v + or0(above[k]), 2.0));
    let upright = (axis == 0) == frame.flipped;
    let at = |along: f64, across: f64| if upright { [across, along] } else { [along, across] };
    let mut line = |p: P, q: P| {
        let [x0, y0, x1, y1] = near([p[0], p[1], q[0], q[1]], frame.plot);
        runs.push(vec![[x0, y0], [x1, y1]]);
    };
    line(at(a.0, mid), at(b.0, mid));
    for (p, _) in [a, b].into_iter().filter(|e| e.1) {
        line(at(p, mid - 3.0), at(p, mid + 3.0));
    }
}

/// A box, or a line along an axis, without what lies far outside the plot, where no drawing could count that far.
fn near(r: Box4, plot: Box4) -> Box4 {
    let (x, y) = (|v: f64| v.clamp(plot[0] - 50.0, plot[2] + 50.0), |v: f64| v.clamp(plot[1] - 50.0, plot[3] + 50.0));
    [x(r[0]), y(r[1]), x(r[2]), y(r[3])]
}

/// Lines and markers, with their error bars.
fn point_marks(chart: &Chart, i: usize, frame: &Frame, marks: &mut Vec<Mark>) {
    let (s, color) = (&chart.series[i], chart.color_of(i));
    if !matches!(s.kind, Kind::Line | Kind::Scatter) {
        return;
    }
    let mut runs = Vec::new();
    for k in 0..s.x.len() {
        let [h, v] = frame.at(s.x[k], s.y[k]);
        let (x, y) = if frame.flipped { (v, h) } else { (h, v) };
        whisker(s, k, 1, x, frame, &mut runs);
        whisker(s, k, 0, y, frame, &mut runs);
    }
    if !runs.is_empty() {
        marks.push(Mark::Lines { runs, width: 1.5, color, dashed: false });
    }
    if s.kind == Kind::Line {
        let width = s.width.unwrap_or(2.0);
        let runs = visible(s.x.iter().zip(&s.y).map(|(x, y)| [*x, *y]), frame, width + 4.0);
        if !runs.is_empty() {
            marks.push(Mark::Lines { runs, width, color, dashed: s.dashed });
        }
    }
    if let Some(shape) = s.shape(i) {
        let size = match (s.kind == Kind::Scatter, s.width) {
            (true, w) => w.unwrap_or(8.0),
            (false, w) => 6.0 + w.unwrap_or(2.0),
        };
        let [x0, y0, x1, y1] = frame.plot;
        // markers at the same eighth of a pixel hide each other
        let mut seen = std::collections::HashSet::new();
        let at: Vec<P> = (s.x.iter().zip(&s.y))
            .map(|(&x, &y)| frame.at(x, y))
            .filter(|p| p[0] >= x0 - size && p[0] <= x1 + size && p[1] >= y0 - size && p[1] <= y1 + size)
            .filter(|p| color.a < 255 || seen.insert(p.map(|v| (v * 8.0).round() as i64)))
            .collect();
        if !at.is_empty() {
            marks.push(Mark::Dots { shape, size, at, color, ring: chart.look().background });
        }
    }
}

/// The parts of a line that show, with `more` around the plot: cut where it leaves, broken at numbers without a place, and without the points
/// that make no difference to what is drawn.
fn visible(points: impl Iterator<Item = P>, frame: &Frame, more: f64) -> Vec<Vec<P>> {
    let [x0, y0, x1, y1] = frame.plot;
    let bounds = [x0 - more, y0 - more, x1 + more, y1 + more];
    let mut runs: Vec<Vec<P>> = Vec::new();
    let mut run: Vec<P> = Vec::new();
    let mut last: Option<P> = None;
    for [x, y] in points {
        let p = frame.at(x, y);
        if p[0].is_nan() || p[1].is_nan() {
            runs.push(std::mem::take(&mut run));
            last = None;
            continue;
        }
        match last {
            None => {
                // a point by itself is a dot
                if p[0] >= bounds[0] && p[0] <= bounds[2] && p[1] >= bounds[1] && p[1] <= bounds[3] {
                    run.push(p);
                }
            }
            Some(q) => match cut(q, p, bounds) {
                Some((a, b)) => {
                    if run.last() != Some(&a) {
                        runs.push(std::mem::take(&mut run));
                        run.push(a);
                    }
                    run.push(b);
                }
                None => runs.push(std::mem::take(&mut run)),
            },
        }
        last = Some(p);
    }
    runs.push(run);
    runs.retain(|r| !r.is_empty());
    runs.into_iter().map(thin).collect()
}

/// The part of the line from `a` to `b` inside a box.
fn cut(a: P, b: P, r: Box4) -> Option<(P, P)> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (i, edge, sign) in [(0, r[0], -1.0), (0, r[2], 1.0), (1, r[1], -1.0), (1, r[3], 1.0)] {
        let (den, num) = (d[i] * sign, (edge - a[i]) * sign);
        if den == 0.0 {
            if num < 0.0 {
                return None;
            }
        } else if den > 0.0 {
            t1 = t1.min(num / den);
        } else {
            t0 = t0.max(num / den);
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| [a[0] + d[0] * t, a[1] + d[1] * t];
    Some((if t0 > 0.0 { at(t0) } else { a }, if t1 < 1.0 { at(t1) } else { b }))
}

/// Of the points that follow each other in the same quarter of a pixel across, only the first, the last, and those that reach furthest up and
/// down.
fn thin(run: Vec<P>) -> Vec<P> {
    if run.len() < 1000 {
        return run;
    }
    let mut out = Vec::new();
    for part in run.chunk_by(|a, b| (a[0] * 4.0).floor() == (b[0] * 4.0).floor()) {
        if part.len() <= 4 {
            out.extend_from_slice(part);
            continue;
        }
        let (mut low, mut high) = (0, 0);
        for (i, p) in part.iter().enumerate() {
            if p[1] < part[low][1] {
                low = i;
            }
            if p[1] > part[high][1] {
                high = i;
            }
        }
        let mut keep = [0, low.min(high), low.max(high), part.len() - 1].to_vec();
        keep.dedup();
        out.extend(keep.into_iter().map(|i| part[i]));
    }
    out
}
