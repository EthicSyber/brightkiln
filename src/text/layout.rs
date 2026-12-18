//! Lines: shaped rich text broken into lines, aligned, with line boxes, decorations' geometry and hit testing
//! (see the [module](super)'s "Lines").

use super::runs::Shaped;
use super::set::{FaceId, FontSet, Synthesis};
use super::style::{
    innermost_tagged, Computed, ComputedLineHeight, ComputedThickness, Decoration, DecorationStyle, Rgba, RichText,
    TaggedSpan,
};
use crate::font::{Face, GlyphId, Kerner};
use crate::unicode::{general_category, grapheme_indices, line_breaks, BreakKind, GeneralCategory, LineBreak};
use std::ops::Range;
use std::sync::Arc;

/// How lines sit in the layout's width (CSS's `text-align`; without bidi, start is left and end is right).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// Against the start (left) edge.
    #[default]
    Start,
    /// Against the end (right) edge.
    End,
    /// Centred.
    Center,
    /// Stretched to both edges at word separators (else between grapheme clusters); the last line and lines ending
    /// in a mandatory break stay at the start (`text-align-last: auto`).
    Justify,
}

/// Which side of a wrap point an offset belongs to: at the offset where a line wraps,
/// [`Downstream`](Affinity::Downstream) is the start of the next line and [`Upstream`](Affinity::Upstream) the end of the
/// line before. Anywhere else both name the same place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Affinity {
    /// With the text after the offset.
    #[default]
    Downstream,
    /// With the text before the offset.
    Upstream,
}

/// How rich text is laid out in lines ([`FontSet::layout`]).
///
/// ```
/// use brightkiln::text::{Align, LayoutOptions};
///
/// let o = LayoutOptions::new().width(200.0).align(Align::Center);
/// assert_eq!((o.width, o.align, o.tab_size), (Some(200.0), Align::Center, 8.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LayoutOptions {
    /// The width lines wrap at, in pixels; `None` for no wrapping (only mandatory breaks end lines). Values that
    /// are not numbers mean `None`; negative ones 0.
    pub width: Option<f32>,
    /// The alignment.
    pub align: Align,
    /// Tab stops every this many spaces (CSS's `tab-size`, 8 by default; values that are not numbers or negative
    /// mean 8, past 1000 are 1000).
    pub tab_size: f32,
}

impl Default for LayoutOptions {
    fn default() -> LayoutOptions {
        LayoutOptions { width: None, align: Align::Start, tab_size: 8.0 }
    }
}

impl LayoutOptions {
    /// No wrapping, start alignment, tab stops every 8 spaces.
    pub fn new() -> LayoutOptions {
        LayoutOptions::default()
    }

    /// Sets the width lines wrap at.
    pub fn width(mut self, px: f32) -> LayoutOptions {
        self.width = Some(px);
        self
    }

    /// Sets no width (no wrapping).
    pub fn no_width(mut self) -> LayoutOptions {
        self.width = None;
        self
    }

    /// Sets the alignment.
    pub fn align(mut self, a: Align) -> LayoutOptions {
        self.align = a;
        self
    }

    /// Sets the tab size, in spaces.
    pub fn tab_size(mut self, spaces: f32) -> LayoutOptions {
        self.tab_size = spaces;
        self
    }

    /// The options with their values brought into range.
    fn clean(self) -> LayoutOptions {
        let width = self.width.filter(|w| !w.is_nan()).map(|w| w.max(0.0)).filter(|w| w.is_finite());
        let tab_size = if self.tab_size.is_finite() && self.tab_size >= 0.0 { self.tab_size.min(1000.0) } else { 8.0 };
        LayoutOptions { width, align: self.align, tab_size }
    }
}

/// A rectangle in a layout's pixels (y down).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

/// How a line ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineEnd {
    /// It wraps: at a line break opportunity, or inside a word too long for a line.
    Wrap,
    /// At a mandatory break (`\n` and the others; the break is the line's last grapheme cluster).
    Break,
    /// At the end of the text.
    End,
}

/// One line of a [`Layout`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Line {
    /// The bytes it holds: its hanging white space and its mandatory break included.
    pub range: Range<usize>,
    /// The top of its line box.
    pub top: f32,
    /// Its baseline.
    pub baseline: f32,
    /// The height of its line box.
    pub height: f32,
    /// Where its first grapheme cluster starts (its alignment).
    pub x: f32,
    /// Its width, without the white space hanging at its end and the letter spacing after its last cluster, with
    /// justification.
    pub width: f32,
    /// The width of the white space hanging after `width`.
    pub hanging: f32,
    /// How it ends.
    pub end: LineEnd,
}

/// One glyph of a [`Layout`], placed.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PositionedGlyph {
    /// The face (in the set that laid it out).
    pub face_id: FaceId,
    /// What is synthesized on the face.
    pub synthesis: Synthesis,
    /// The font size in pixels.
    pub size: f32,
    /// The glyph.
    pub glyph: GlyphId,
    /// Where its grapheme cluster starts in the text (a byte offset).
    pub cluster: usize,
    /// Its pen position along x.
    pub x: f32,
    /// Its baseline.
    pub baseline: f32,
    /// The line it is on.
    pub line: usize,
    /// Its colour.
    pub color: Rgba,
}

/// Which line a [`DecorationRect`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecorationKind {
    /// Below the baseline.
    Underline,
    /// At the ascent.
    Overline,
    /// Through the middle.
    LineThrough,
}

/// One decoration line across a piece of one line of a [`Layout`]: where the font puts it, its thickness, style
/// and colour (see the [module](super)'s "Lines" for how styles other than solid are drawn around it).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DecorationRect {
    /// The line of the layout.
    pub line: usize,
    /// Underline, overline or line-through.
    pub kind: DecorationKind,
    /// The style.
    pub style: DecorationStyle,
    /// The colour.
    pub color: Rgba,
    /// Where it starts along x.
    pub x0: f32,
    /// Where it ends along x.
    pub x1: f32,
    /// The top edge of the (first) stroke.
    pub top: f32,
    /// The thickness of a stroke.
    pub thickness: f32,
}

/// The characters justification stretches (CSS Text 3's word separators).
fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039F}' | '\u{1091F}')
}

/// White space that hangs at a line's end: spaces, tabs and the other space separators but the no-break ones.
fn is_hanging_white(c: char) -> bool {
    match c {
        ' ' | '\t' => true,
        '\u{A0}' | '\u{2007}' | '\u{202F}' => false,
        _ => general_category(c) == GeneralCategory::SpaceSeparator,
    }
}

/// A mandatory break character.
fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// One grapheme cluster of the text.
#[derive(Clone, Debug)]
struct Cl {
    start: usize,
    /// The shaping run holding it (`usize::MAX` for none).
    run: usize,
    /// Its glyphs in the run.
    glyphs: Range<usize>,
    /// The sum of its glyphs' advances, as shaped (kerning and letter spacing included).
    raw: f32,
    /// The letter spacing after it (0 when it has no glyph).
    ls: f32,
    white: bool,
    tab: bool,
    brk: bool,
    sep: bool,
    /// Set by each layout: x from its line's start, its width, and what is taken off its first glyph's offset
    /// and advance at a line's start (kerning with the cluster before it on the line before).
    x: f32,
    w: f32,
    lead_offset: f32,
    lead_advance: f32,
}

impl Cl {
    fn has_glyphs(&self) -> bool {
        !self.glyphs.is_empty()
    }
}

/// Rich text laid out in lines ([`FontSet::layout`]): lines with their boxes, glyphs placed, decorations' geometry,
/// and hit testing by grapheme cluster. Positions are pixels from the top-left corner of the first line box;
/// renderers round pens to quarter pixels and baselines to whole pixels.
///
/// ```
/// use brightkiln::text::{Affinity, FontSet, LayoutOptions, RichText, Style};
///
/// let set = FontSet::new();
/// let text = RichText::new("ab cd", Style::new().size_px(10.0));
/// // bk_sans at 10 px: 'a' 5.75, 'b' 5.8, ' ' 2.6, 'c' 5.4, 'd' 5.75; ascent 9, descent 2.5.
/// let l = set.layout(&text, &LayoutOptions::new().width(14.0));
/// assert_eq!(l.lines().len(), 2); // "ab " (its space hanging) and "cd"
/// let first = &l.lines()[0];
/// assert_eq!(first.range, 0..3);
/// assert!((first.width - 11.55).abs() < 1e-4 && (first.hanging - 2.6).abs() < 1e-4);
/// assert_eq!((l.first_baseline(), l.lines()[1].top), (9.0, 11.5));
/// assert_eq!(l.offset_at(100.0, 5.0), (3, Affinity::Upstream)); // past the end of the first line
/// assert_eq!(l.caret(3, Affinity::Downstream).y, 11.5); // the start of the second
/// ```
#[derive(Clone, Debug)]
pub struct Layout {
    text: String,
    shaped: Shaped,
    root: Arc<Computed>,
    options: LayoutOptions,
    clusters: Vec<Cl>,
    /// The break opportunity before each cluster (and at the end), as `line_breaks` gives them.
    opportunities: Vec<Option<BreakKind>>,
    lines: Vec<Line>,
    /// Each line's clusters.
    line_clusters: Vec<Range<usize>>,
    glyphs: Vec<PositionedGlyph>,
    decorations: Vec<DecorationRect>,
    size: (f32, f32),
    /// What a selected mandatory break adds to its line's selection rectangle.
    break_width: f32,
    /// The rich text's tagged spans, in the order pushed ([`Layout::span_at`]).
    tags: Vec<TaggedSpan>,
    /// Where the pen starts on the first line (0.36 2b3: a piece of a longer line that does not wrap, so its tabs
    /// stop where the whole line's would).
    indent: f32,
    /// The pen after the last line's clusters, before the letter spacing and kerning taken off its end.
    end_pen: f32,
}

/// Widths within this of the line's width fit.
const FIT_EPSILON: f32 = 1.0 / 1024.0;

/// A face's ascent, descent and line gap at a size, in pixels.
fn face_metrics(face: &Face, size: f32) -> (f32, f32, f32) {
    let m = face.line_metrics();
    let s = size / f32::from(face.units_per_em().max(1));
    (m.ascent as f32 * s, m.descent as f32 * s, m.line_gap as f32 * s)
}

/// A glyph's advance at a size, synthesized bold included, in pixels.
fn char_advance(face: &Face, syn: Synthesis, c: char, size: f32) -> Option<f32> {
    let g = face.glyph(c)?;
    let upem = face.units_per_em().max(1);
    Some((f32::from(face.advance(g)) + syn.extra_advance(upem)) * size / f32::from(upem))
}

impl FontSet {
    /// Lays rich text out in lines (see the [module](super)'s "Lines"): shapes it ([`FontSet::shape`]), wraps it
    /// at `options.width`, aligns the lines and builds their boxes.
    pub fn layout(&self, text: &RichText, options: &LayoutOptions) -> Layout {
        Layout::new(self, text, options)
    }

    /// The primary face of a style: the first its families match.
    fn primary(&self, style: &Computed) -> Option<(FaceId, Synthesis)> {
        self.candidates(style).first().copied()
    }
}

impl Layout {
    fn new(set: &FontSet, text: &RichText, options: &LayoutOptions) -> Layout {
        Layout::new_part(set, text, options, None, 0.0)
    }

    /// A layout of a piece of a longer text (0.36 2b3): with the break opportunities the whole text has there
    /// (`breaks`, offsets in this text, the end left out; `None`: this text's own), the first line's pen starting
    /// at `indent`.
    pub(crate) fn new_part(
        set: &FontSet,
        text: &RichText,
        options: &LayoutOptions,
        breaks: Option<&[LineBreak]>,
        indent: f32,
    ) -> Layout {
        Layout::new_shaped(set, text, set.shape(text), options, breaks, indent)
    }

    /// [`Self::new_part`] with `text` already shaped (by `set`): its text and styles, `shaped` cut from shaping a
    /// longer text (0.36 2b3).
    pub(crate) fn new_shaped(
        set: &FontSet,
        text: &RichText,
        shaped: Shaped,
        options: &LayoutOptions,
        breaks: Option<&[LineBreak]>,
        indent: f32,
    ) -> Layout {
        let root = Arc::new(text.root().compute(&Computed::default()));
        let t = text.text();
        let mut clusters = Vec::new();
        let mut ri = 0usize;
        let mut gi = 0usize;
        for (start, s) in grapheme_indices(t) {
            while ri < shaped.runs.len() && shaped.runs[ri].range.end <= start {
                ri += 1;
                gi = 0;
            }
            let (run, glyphs, raw, ls) = match shaped.runs.get(ri).filter(|r| r.range.start <= start) {
                Some(r) => {
                    let g0 = gi;
                    while gi < r.glyphs.len() && r.glyphs[gi].cluster == start {
                        gi += 1;
                    }
                    let raw: f32 = r.glyphs[g0..gi].iter().map(|g| g.advance).sum();
                    let ls = if gi > g0 { r.letter_spacing } else { 0.0 };
                    (ri, g0..gi, raw, ls)
                }
                None => (usize::MAX, 0..0, 0.0, 0.0),
            };
            let first = s.chars().next().unwrap_or(' ');
            clusters.push(Cl {
                start,
                run,
                glyphs,
                raw,
                ls,
                white: s.chars().all(is_hanging_white),
                tab: s == "\t",
                brk: s.chars().any(is_break),
                sep: is_separator(first),
                x: 0.0,
                w: 0.0,
                lead_offset: 0.0,
                lead_advance: 0.0,
            });
        }
        let n = clusters.len();
        let mut opportunities = vec![None; n + 1];
        let own: Vec<LineBreak>;
        let breaks = match breaks {
            Some(b) => b,
            None => {
                own = line_breaks(t).collect();
                &own
            }
        };
        for &b in breaks.iter().filter(|b| b.offset <= t.len()) {
            let i = if b.offset >= t.len() { n } else { clusters.partition_point(|c| c.start < b.offset) };
            if i == n && b.offset < t.len() {
                continue;
            }
            if i < n && clusters[i].start != b.offset {
                continue; // not a grapheme cluster boundary
            }
            if i > 0 {
                opportunities[i] = Some(b.kind);
            }
        }
        opportunities[n] = Some(BreakKind::Mandatory);
        let mut layout = Layout {
            text: t.to_string(),
            shaped,
            root,
            options: options.clean(),
            clusters,
            opportunities,
            lines: Vec::new(),
            line_clusters: Vec::new(),
            glyphs: Vec::new(),
            decorations: Vec::new(),
            size: (0.0, 0.0),
            break_width: 0.0,
            tags: text.tagged_spans(),
            indent: if indent.is_finite() { indent.max(0.0) } else { 0.0 },
            end_pen: 0.0,
        };
        layout.run(set);
        layout
    }

    /// Lays the same text out again with other options (a new width or alignment), without shaping it again.
    /// `set` must be the set that laid it out.
    pub fn relayout(&mut self, set: &FontSet, options: &LayoutOptions) {
        self.options = options.clean();
        self.run(set);
    }

    /// [`Self::relayout`] with the first line's pen starting at `indent` (0.36 2b3).
    pub(crate) fn relayout_part(&mut self, set: &FontSet, options: &LayoutOptions, indent: f32) {
        self.indent = if indent.is_finite() { indent.max(0.0) } else { 0.0 };
        self.relayout(set, options);
    }

    /// Each grapheme cluster's advance before its line's pen takes it (tabs aside, whose advance depends on the pen):
    /// the pen after a piece of a line that does not wrap is its start plus these, added one by one as laying out
    /// adds them (0.36 2b3).
    pub(crate) fn advances(&self) -> Vec<f32> {
        self.clusters.iter().map(|c| if c.raw.is_finite() { c.raw.max(0.0) } else { 0.0 }).collect()
    }

    /// Where the first line's pen starts (0.36 2b3).
    pub(crate) fn indent(&self) -> f32 {
        self.indent
    }

    /// The pen after the last line's clusters, before the letter spacing and kerning taken off its end (0.36 2b3:
    /// where the next piece of a line that does not wrap starts).
    pub(crate) fn end_pen(&self) -> f32 {
        self.end_pen
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The shaped text the lines are cut from.
    pub fn shaped(&self) -> &Shaped {
        &self.shaped
    }

    /// The options it was laid out with (in range).
    pub fn options(&self) -> LayoutOptions {
        self.options
    }

    /// The lines, top to bottom (at least one).
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The width (the options' width, else the widest line's) and the height (the line boxes').
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// The first line's baseline.
    pub fn first_baseline(&self) -> f32 {
        self.lines.first().map_or(0.0, |l| l.baseline)
    }

    /// The glyphs, line by line in text order (hanging spaces included; line breaks and other characters that
    /// show nothing have none).
    pub fn glyphs(&self) -> &[PositionedGlyph] {
        &self.glyphs
    }

    /// The decorations' lines, line by line; underlines and overlines are painted before the glyphs,
    /// line-throughs after.
    pub fn decorations(&self) -> &[DecorationRect] {
        &self.decorations
    }

    // ---- laying out ----

    fn run(&mut self, set: &FontSet) {
        let n = self.clusters.len();
        let mut kerners: Vec<Option<Kerner>> = vec![None; self.shaped.runs.len()];
        // The root's primary face: tab stops, the strut, a selected break's width.
        let root_face = set.primary(&self.root);
        let (space, ch) = match root_face {
            Some((id, syn)) => {
                let f = set.face_at(id);
                let size = self.root.font_size;
                let space = char_advance(f, syn, ' ', size).unwrap_or(size * 0.25);
                (space, char_advance(f, syn, '0', size).unwrap_or(size * 0.5))
            }
            None => (self.root.font_size * 0.25, self.root.font_size * 0.5),
        };
        self.break_width = space;
        let tab_interval = self.options.tab_size * (space + self.root.letter_spacing);
        let tab = TabStops { interval: tab_interval, min: ch * 0.5 };
        self.end_pen = self.indent;
        for c in &mut self.clusters {
            c.lead_offset = 0.0;
            c.lead_advance = 0.0;
        }
        self.lines.clear();
        self.line_clusters.clear();
        let width = self.options.width;
        let mut s = 0usize;
        while s < n {
            let lead = self.pair(set, &mut kerners, s);
            let (b, end) = self.find_end(set, &mut kerners, s, lead, tab);
            let tail = if end == LineEnd::Wrap { self.pair(set, &mut kerners, b).map_or(0.0, |k| k.0) } else { 0.0 };
            self.place(s, b, lead, tail, end, tab);
            s = b;
        }
        if n == 0 || self.clusters[n - 1].brk {
            // Empty text, or text ending in a mandatory break: an empty last line.
            self.lines.push(Line {
                range: self.text.len()..self.text.len(),
                top: 0.0,
                baseline: 0.0,
                height: 0.0,
                x: 0.0,
                width: 0.0,
                hanging: 0.0,
                end: LineEnd::End,
            });
            self.line_clusters.push(n..n);
        }
        // Alignment.
        let box_w = width.unwrap_or_else(|| self.lines.iter().map(|l| l.width).fold(0.0, f32::max));
        for (k, line) in self.lines.iter_mut().enumerate() {
            let justify_extra = match (self.options.align, line.end, width) {
                (Align::Justify, LineEnd::Wrap, Some(w)) if w > line.width => w - line.width,
                _ => 0.0,
            };
            if justify_extra > 0.0 {
                let r = self.line_clusters[k].clone();
                line.width += justify(&mut self.clusters[r], justify_extra);
            }
            line.x = match self.options.align {
                Align::Start | Align::Justify => 0.0,
                Align::End => (box_w - line.width).max(0.0),
                Align::Center => ((box_w - line.width) * 0.5).max(0.0),
            };
        }
        self.line_boxes(set, root_face);
        let height = self.lines.last().map_or(0.0, |l| l.top + l.height);
        self.size = (box_w, height);
        self.place_glyphs();
        self.place_decorations(set);
    }

    /// The kerning taken back where a line starts at cluster `i` (between clusters `i − 1` and `i`): the first
    /// glyph's advance, the second's offset and advance, in pixels.
    fn pair(&self, set: &FontSet, kerners: &mut [Option<Kerner>], i: usize) -> Option<(f32, f32, f32)> {
        let (a, b) = (self.clusters.get(i.checked_sub(1)?)?, self.clusters.get(i)?);
        if a.run != b.run || !a.has_glyphs() || !b.has_glyphs() || a.glyphs.end != b.glyphs.start {
            return None;
        }
        let run = self.shaped.runs.get(a.run)?;
        let face = set.face_at(run.face_id);
        let kerner = kerners.get_mut(a.run)?.get_or_insert_with(|| face.kerner(run.script));
        let k = kerner.kerning(run.glyphs[a.glyphs.end - 1].glyph, run.glyphs[b.glyphs.start].glyph);
        if k.left_advance == 0 && k.right_offset == 0 && k.right_advance == 0 {
            return None;
        }
        let scale = run.size / f32::from(face.units_per_em().max(1));
        Some((k.left_advance as f32 * scale, k.right_offset as f32 * scale, k.right_advance as f32 * scale))
    }

    /// Cluster `i`'s width at pen `pen` (`lead`: the kerning taken off when it starts a line).
    fn width_at(&self, i: usize, pen: f32, lead: Option<(f32, f32, f32)>, tab: TabStops) -> f32 {
        let c = &self.clusters[i];
        if c.tab {
            return tab.width(pen);
        }
        let w = c.raw - lead.map_or(0.0, |k| k.2);
        if w.is_finite() {
            w.max(0.0)
        } else {
            0.0
        }
    }

    /// Where the line starting at cluster `s` ends: the cluster it ends before, and how.
    fn find_end(
        &self,
        set: &FontSet,
        kerners: &mut [Option<Kerner>],
        s: usize,
        lead: Option<(f32, f32, f32)>,
        tab: TabStops,
    ) -> (usize, LineEnd) {
        let n = self.clusters.len();
        let width = self.options.width;
        let mut pen = if s == 0 { self.indent } else { 0.0 };
        // The last cluster that does not hang: index, start and end.
        let mut content: Option<(usize, f32, f32)> = None;
        let mut last_ok: Option<usize> = None;
        // The width up to each cluster boundary, for cutting a word too long for the line.
        let mut cuts: Vec<(usize, f32)> = Vec::new();
        for i in s..n {
            let w = self.width_at(i, pen, if i == s { lead } else { None }, tab);
            let c = &self.clusters[i];
            if !c.white && !c.brk {
                content = Some((i, pen, pen + w));
            }
            pen += w;
            let j = i + 1;
            // Letter spacing comes off the last cluster that does not hang, and so does the kerning with the next
            // line's first cluster (looked up only where the line could end there).
            let fit = content.map_or(0.0, |(ci, x0, x1)| (x1 - self.clusters[ci].ls).max(x0));
            if width.is_none() {
                cuts.clear();
            } else {
                cuts.push((j, fit));
            }
            let Some(kind) = self.opportunities[j] else { continue };
            let fit = match content {
                Some((ci, x0, _)) if ci == i && width.is_some() && j < n => {
                    (fit - self.pair(set, kerners, j).map_or(0.0, |k| k.0)).max(x0)
                }
                _ => fit,
            };
            let fits = width.is_none_or(|w| fit <= w + FIT_EPSILON);
            if fits {
                last_ok = Some(j);
                if kind == BreakKind::Mandatory {
                    let end = if j == n && !self.clusters[n - 1].brk { LineEnd::End } else { LineEnd::Break };
                    return (j, end);
                }
            } else if let Some(b) = last_ok {
                return (b, LineEnd::Wrap);
            } else {
                // Not even the first piece fits: cut it at the last grapheme cluster that fits, one at least.
                let w = width.unwrap_or(f32::INFINITY);
                let b = cuts.iter().rev().find(|&&(_, f)| f <= w + FIT_EPSILON).map_or(s + 1, |&(b, _)| b);
                return (b.max(s + 1), LineEnd::Wrap);
            }
        }
        (n, LineEnd::End)
    }

    /// Places the clusters `s..b` of a new line: their x and widths, its visible and hanging widths.
    fn place(&mut self, s: usize, b: usize, lead: Option<(f32, f32, f32)>, tail: f32, end: LineEnd, tab: TabStops) {
        let start = if s == 0 { self.indent } else { 0.0 };
        let mut pen = start;
        for i in s..b {
            let w = self.width_at(i, pen, if i == s { lead } else { None }, tab);
            let c = &mut self.clusters[i];
            c.x = pen;
            c.w = w;
            pen += w;
        }
        self.end_pen = pen;
        if let Some((_, ro, ra)) = lead {
            self.clusters[s].lead_offset = ro;
            self.clusters[s].lead_advance = ra;
        }
        // The kerning with the next line's first cluster comes off the last cluster.
        if tail != 0.0 && b > s {
            let c = &mut self.clusters[b - 1];
            c.w = (c.w - tail).max(0.0);
        }
        let content = (s..b).rev().find(|&i| !self.clusters[i].white && !self.clusters[i].brk);
        // Letter spacing comes off the last cluster that does not hang: for a wrapped line its last non-white
        // cluster; else its last cluster but the break, whose white space hangs only where it does not fit.
        let trim = match end {
            LineEnd::Wrap => content,
            _ => (s..b).rev().find(|&i| !self.clusters[i].brk),
        };
        if let Some(t) = trim {
            let c = &mut self.clusters[t];
            c.w = (c.w - c.ls).max(0.0);
        }
        let mut pen = start;
        for c in &mut self.clusters[s..b] {
            c.x = pen;
            pen += c.w;
        }
        let end_of = |i: Option<usize>| i.map_or(0.0, |i| self.clusters[i].x + self.clusters[i].w);
        let content_end = end_of(content);
        let full = end_of((s..b).rev().find(|&i| !self.clusters[i].brk));
        let visible = match (end, self.options.width) {
            (LineEnd::Wrap, _) => content_end,
            (_, Some(w)) => full.min(w.max(content_end)),
            (_, None) => full,
        };
        let range_end = self.clusters.get(b).map_or(self.text.len(), |c| c.start);
        self.lines.push(Line {
            range: self.clusters[s].start..range_end,
            top: 0.0,
            baseline: 0.0,
            height: 0.0,
            x: 0.0,
            width: visible,
            hanging: (full - visible).max(0.0),
            end,
        });
        self.line_clusters.push(s..b);
    }

    /// Each line's box (CSS's inline model): each style piece's ascent and descent with half its leading above and
    /// below, and the root's strut; `normal` line heights count every face used, others the primary face only.
    fn line_boxes(&mut self, set: &FontSet, root_face: Option<(FaceId, Synthesis)>) {
        let mut primaries: Vec<(Arc<Computed>, Option<FaceId>)> = Vec::new();
        let mut primary_of = |style: &Arc<Computed>| -> Option<FaceId> {
            if let Some((_, f)) = primaries.iter().find(|(s, _)| Arc::ptr_eq(s, style)) {
                return *f;
            }
            let f = set.primary(style).map(|p| p.0);
            primaries.push((style.clone(), f));
            f
        };
        let strut = edges(set, &self.root, root_face.map(|p| p.0), std::iter::empty());
        let mut top = 0.0f32;
        for line in &mut self.lines {
            let (mut above, mut below) = strut;
            let r = line.range.clone();
            let si = self.shaped.styles.partition_point(|s| s.range.end <= r.start);
            for st in self.shaped.styles[si..].iter().take_while(|s| s.range.start < r.end) {
                let (a, b) = (st.range.start.max(r.start), st.range.end.min(r.end));
                if a >= b {
                    continue;
                }
                let primary = primary_of(&st.style);
                let ri = self.shaped.runs.partition_point(|x| x.range.end <= a);
                let used = self.shaped.runs[ri..]
                    .iter()
                    .take_while(|x| x.range.start < b)
                    .filter(|x| !x.glyphs.is_empty())
                    .map(|x| (x.face_id, x.size));
                let (up, down) = edges(set, &st.style, primary, used);
                above = above.max(up);
                below = below.max(down);
            }
            line.top = top;
            line.baseline = top + above;
            line.height = (above + below).max(0.0);
            top += line.height;
        }
    }

    fn place_glyphs(&mut self) {
        self.glyphs.clear();
        for (k, line) in self.lines.iter().enumerate() {
            let mut si = self.shaped.styles.partition_point(|s| s.range.end <= line.range.start);
            for c in &self.clusters[self.line_clusters[k].clone()] {
                let Some(run) = self.shaped.runs.get(c.run) else { continue };
                while si + 1 < self.shaped.styles.len() && self.shaped.styles[si].range.end <= c.start {
                    si += 1;
                }
                let color = self.shaped.styles.get(si).map_or([0.0, 0.0, 0.0, 1.0], |s| s.style.color);
                let mut pen = line.x + c.x;
                for (n, g) in run.glyphs[c.glyphs.clone()].iter().enumerate() {
                    let (off, adv) = if n == 0 { (c.lead_offset, c.lead_advance) } else { (0.0, 0.0) };
                    self.glyphs.push(PositionedGlyph {
                        face_id: run.face_id,
                        synthesis: run.synthesis,
                        size: run.size,
                        glyph: g.glyph,
                        cluster: c.start,
                        x: pen + g.offset - off,
                        baseline: line.baseline,
                        line: k,
                        color,
                    });
                    pen += g.advance - adv;
                }
            }
        }
    }

    fn place_decorations(&mut self, set: &FontSet) {
        self.decorations.clear();
        let mut faces: Vec<(Decoration, Option<(FaceId, Synthesis)>)> = Vec::new();
        for (k, line) in self.lines.iter().enumerate() {
            let r = line.range.clone();
            let visible_end = line.x + line.width;
            let si = self.shaped.styles.partition_point(|s| s.range.end <= r.start);
            // Open decorations: (index in the decoration lists, decoration, start, end) in bytes.
            let mut open: Vec<(usize, Decoration, usize, usize)> = Vec::new();
            let mut done: Vec<(Decoration, usize, usize)> = Vec::new();
            for st in self.shaped.styles[si..].iter().take_while(|s| s.range.start < r.end) {
                let (a, b) = (st.range.start.max(r.start), st.range.end.min(r.end));
                if a >= b {
                    continue;
                }
                let list = &st.style.decorations;
                // Close what this piece does not continue.
                open.retain(|(i, d, s0, e0)| {
                    let goes_on = *e0 == a && list.get(*i) == Some(d);
                    if !goes_on {
                        done.push((d.clone(), *s0, *e0));
                    }
                    goes_on
                });
                for (i, d) in list.iter().enumerate() {
                    match open.iter_mut().find(|o| o.0 == i) {
                        Some(o) => o.3 = b,
                        None => open.push((i, d.clone(), a, b)),
                    }
                }
            }
            done.extend(open.into_iter().map(|(_, d, s0, e0)| (d, s0, e0)));
            done.sort_by_key(|d| d.1);
            let cl = &self.clusters[self.line_clusters[k].clone()];
            for (d, a, b) in done {
                let i0 = cl.partition_point(|c| c.start < a);
                let i1 = cl.partition_point(|c| c.start < b);
                if i0 >= i1 {
                    continue;
                }
                let x0 = line.x + cl[i0].x;
                let x1 = (line.x + cl[i1 - 1].x + cl[i1 - 1].w).min(visible_end);
                if x1 <= x0 {
                    continue;
                }
                let face = match faces.iter().find(|f| f.0 == d) {
                    Some(f) => f.1,
                    None => {
                        let style = Computed {
                            font_family: d.font_family.clone(),
                            font_size: d.font_size,
                            font_weight: d.font_weight,
                            font_style: d.font_style,
                            font_stretch: d.font_stretch,
                            ..Computed::default()
                        };
                        let f = set.primary(&style);
                        faces.push((d.clone(), f));
                        f
                    }
                };
                let m = DecorationMetrics::of(face.map(|(id, _)| set.face_at(id)), d.font_size);
                let kinds = [
                    (d.line.underline, DecorationKind::Underline),
                    (d.line.overline, DecorationKind::Overline),
                    (d.line.line_through, DecorationKind::LineThrough),
                ];
                for (on, kind) in kinds {
                    if !on {
                        continue;
                    }
                    let (top, thickness) = m.place(kind, d.thickness, d.font_size, line.baseline);
                    self.decorations.push(DecorationRect {
                        line: k,
                        kind,
                        style: d.style,
                        color: d.color,
                        x0,
                        x1,
                        top,
                        thickness,
                    });
                }
            }
        }
    }

    // ---- hit testing ----

    /// `offset` on a grapheme cluster boundary: clamped to the text, moved back to the start of its cluster.
    fn snap_down(&self, offset: usize) -> usize {
        if offset >= self.text.len() {
            return self.text.len();
        }
        let i = self.clusters.partition_point(|c| c.start <= offset);
        self.clusters.get(i.wrapping_sub(1)).map_or(0, |c| c.start)
    }

    /// `offset` on a grapheme cluster boundary: clamped to the text, moved on to the end of its cluster.
    fn snap_up(&self, offset: usize) -> usize {
        let i = self.clusters.partition_point(|c| c.start < offset.min(self.text.len()));
        self.clusters.get(i).map_or(self.text.len(), |c| c.start)
    }

    /// The cluster starting at a snapped offset (the cluster count at the end).
    fn cluster_at(&self, offset: usize) -> usize {
        self.clusters.partition_point(|c| c.start < offset)
    }

    /// The offset where cluster `i` starts (the text's length past the last).
    fn offset_of(&self, i: usize) -> usize {
        self.clusters.get(i).map_or(self.text.len(), |c| c.start)
    }

    /// The x of the boundary before cluster `i` on line `k` (its end past its last cluster).
    fn boundary_x(&self, k: usize, i: usize) -> f32 {
        let (line, r) = (&self.lines[k], &self.line_clusters[k]);
        if i < r.end {
            line.x + self.clusters[i].x
        } else if r.is_empty() {
            line.x
        } else {
            let c = &self.clusters[r.end - 1];
            line.x + c.x + c.w
        }
    }

    /// The line an offset is on (`affinity` deciding at wrap points), and its cluster.
    fn line_of(&self, offset: usize, affinity: Affinity) -> (usize, usize) {
        let i = self.cluster_at(self.snap_down(offset));
        let mut k = self.line_clusters.partition_point(|r| r.end <= i).min(self.lines.len() - 1);
        if affinity == Affinity::Upstream
            && k > 0
            && self.line_clusters[k].start == i
            && self.lines[k - 1].end == LineEnd::Wrap
        {
            k -= 1;
        }
        (k, i)
    }

    /// Whether two layouts draw the same: the same text, lines, glyphs and decorations.
    pub(crate) fn draws_as(&self, other: &Layout) -> bool {
        self.text == other.text
            && self.lines == other.lines
            && self.glyphs == other.glyphs
            && self.decorations == other.decorations
    }

    /// The root's computed style.
    pub(crate) fn root_style(&self) -> &Computed {
        &self.root
    }

    /// How far a glyph bitmap of `line` can reach from its pen: four of its largest size's pixels (rasterizing
    /// keeps no more of a glyph's outline around its pen).
    pub(crate) fn line_glyph_reach(&self, line: &Line) -> f32 {
        let runs = &self.shaped.runs;
        let a = runs.partition_point(|r| r.range.end <= line.range.start);
        let size = runs[a..].iter().take_while(|r| r.range.start < line.range.end).map(|r| r.size).fold(0.0, f32::max);
        4.0 * size.ceil()
    }

    /// The text offset (a grapheme cluster boundary) nearest a point, and its affinity: the line by y (each line
    /// box from its top, included, to its bottom, not; above the first line, the first; below the last, the
    /// last), then the nearest boundary by x on that line. Past the end of a wrapped line, that line's end
    /// ([`Affinity::Upstream`]).
    pub fn offset_at(&self, x: f32, y: f32) -> (usize, Affinity) {
        let k = self.lines.partition_point(|l| l.top + l.height <= y).min(self.lines.len() - 1);
        let (line, r) = (&self.lines[k], self.line_clusters[k].clone());
        for c in &self.clusters[r.clone()] {
            if c.brk || x < line.x + c.x + c.w * 0.5 {
                return (c.start, Affinity::Downstream);
            }
        }
        match line.end {
            LineEnd::Wrap => (self.offset_of(r.end), Affinity::Upstream),
            _ => (self.offset_of(r.end), Affinity::Downstream),
        }
    }

    /// The innermost tagged span ([`RichText::push_tagged_span`]) under a point (0.36): the grapheme cluster whose
    /// box (its line box's height, from its left edge to its right) holds the point, and of the tagged spans that
    /// hold it the innermost. `None` between lines' ends and the box's edge, above the first line, below the last,
    /// over a line break, or where no tagged span lies.
    pub fn span_at(&self, x: f32, y: f32) -> Option<TaggedSpan> {
        if self.tags.is_empty() || x.is_nan() || y.is_nan() {
            return None;
        }
        let k = self.lines.iter().position(|l| l.top <= y && y < l.top + l.height)?;
        let line = &self.lines[k];
        let c = self.clusters[self.line_clusters[k].clone()]
            .iter()
            .find(|c| !c.brk && line.x + c.x <= x && x < line.x + c.x + c.w)?;
        innermost_tagged(self.tags.iter(), c.start)
    }

    /// The tagged spans of the rich text laid out (not empty), in the order pushed (0.36).
    pub fn tagged_spans(&self) -> &[TaggedSpan] {
        &self.tags
    }

    /// The caret at a text offset (moved back to a grapheme cluster boundary, clamped to the text): a rectangle of
    /// no width spanning its line box. At a wrap point, `affinity` decides between the end of the line before
    /// ([`Affinity::Upstream`]) and the start of the next.
    pub fn caret(&self, offset: usize, affinity: Affinity) -> TextRect {
        let (k, i) = self.line_of(offset, affinity);
        let line = &self.lines[k];
        TextRect { x: self.boundary_x(k, i), y: line.top, w: 0.0, h: line.height }
    }

    /// The rectangles that show a selection of text (its ends moved out to grapheme cluster boundaries), one per
    /// line it touches, each spanning the line box. A selection going on past a line covers the white space
    /// hanging at its end, and its mandatory break shows as a space's width (so selected empty lines show).
    pub fn selection_rects(&self, range: Range<usize>) -> Vec<TextRect> {
        let (a, b) = (self.snap_down(range.start), self.snap_up(range.end));
        let mut out = Vec::new();
        if a >= b {
            return out;
        }
        let (ia, ib) = (self.cluster_at(a), self.cluster_at(b));
        let k0 = self.line_clusters.partition_point(|r| r.end <= ia);
        for k in k0..self.lines.len() {
            let r = &self.line_clusters[k];
            if r.start >= ib {
                break;
            }
            let (lo, hi) = (ia.max(r.start), ib.min(r.end));
            if lo >= hi {
                continue;
            }
            let line = &self.lines[k];
            let x0 = self.boundary_x(k, lo);
            let mut x1 = self.boundary_x(k, hi);
            if hi == r.end && line.end == LineEnd::Break {
                x1 += self.break_width;
            }
            out.push(TextRect { x: x0, y: line.top, w: (x1 - x0).max(0.0), h: line.height });
        }
        out
    }
}

/// Where tabs stop.
#[derive(Clone, Copy, Debug)]
struct TabStops {
    /// The distance between stops (0: tabs take no room).
    interval: f32,
    /// A stop nearer than this is passed for the next.
    min: f32,
}

impl TabStops {
    fn width(self, pen: f32) -> f32 {
        if self.interval.is_nan() || self.interval <= 0.0 || !pen.is_finite() {
            return 0.0;
        }
        let mut stop = ((pen / self.interval).floor() + 1.0) * self.interval;
        if stop - pen < self.min {
            stop += self.interval;
        }
        (stop - pen).max(0.0)
    }
}

/// Justifies a line's clusters by `extra`: added to its word separators, else between its clusters, never after
/// its last cluster that does not hang. Gives what was added.
fn justify(cl: &mut [Cl], extra: f32) -> f32 {
    let Some(last) = cl.iter().rposition(|c| !c.white && !c.brk) else { return 0.0 };
    let seps = cl[..last].iter().filter(|c| c.sep).count();
    let gaps = cl[..last].iter().filter(|c| c.has_glyphs() || c.tab).count();
    let (count, pick): (usize, fn(&Cl) -> bool) =
        if seps > 0 { (seps, |c| c.sep) } else { (gaps, |c| c.has_glyphs() || c.tab) };
    if count == 0 {
        return 0.0;
    }
    let each = extra / count as f32;
    let mut pen = 0.0f32;
    for (i, c) in cl.iter_mut().enumerate() {
        c.x = pen;
        if i < last && pick(c) {
            c.w += each;
        }
        pen += c.w;
    }
    extra
}

/// The space a style needs above and below the baseline: its ascent and descent with half its leading on each
/// side. `normal` takes the largest of its primary face and the faces `used` (each with its own line gap as
/// leading); other line heights the primary face's ascent and descent alone.
fn edges(
    set: &FontSet,
    style: &Computed,
    primary: Option<FaceId>,
    used: impl Iterator<Item = (FaceId, f32)>,
) -> (f32, f32) {
    let size = style.font_size;
    let (a, d, gap) = primary.map_or((size * 0.8, size * 0.2, 0.0), |id| face_metrics(set.face_at(id), size));
    let lh = match style.line_height {
        ComputedLineHeight::Normal => {
            let mut up = a + gap * 0.5;
            let mut down = d + gap * 0.5;
            for (id, s) in used {
                let (a, d, gap) = face_metrics(set.face_at(id), s);
                up = up.max(a + gap * 0.5);
                down = down.max(d + gap * 0.5);
            }
            return (up, down);
        }
        ComputedLineHeight::Number(f) => f * size,
        ComputedLineHeight::Px(p) => p,
    };
    let half = (lh - (a + d)) * 0.5;
    (a + half, d + half)
}

/// What a decorating span's primary face says about its lines, in pixels at the span's font size.
struct DecorationMetrics {
    /// Underline top below the baseline, and thickness.
    underline: (f32, Option<f32>),
    /// Ascent.
    ascent: f32,
    /// Line-through top above the baseline and thickness, if the face gives them.
    strikeout: Option<(f32, Option<f32>)>,
    /// Half the x-height.
    half_x: f32,
}

impl DecorationMetrics {
    fn of(face: Option<&Face>, size: f32) -> DecorationMetrics {
        let Some(face) = face else {
            return DecorationMetrics {
                underline: (size * 0.1, None),
                ascent: size * 0.8,
                strikeout: None,
                half_x: size * 0.25,
            };
        };
        let upem = f32::from(face.units_per_em().max(1));
        let s = size / upem;
        let info = face.info();
        let thick = |t: i32| (t > 0).then_some(t as f32 * s);
        let underline = match info.underline {
            Some((pos, t)) => (-pos as f32 * s, thick(t)),
            None => (size * 0.1, None),
        };
        let x_height = info.x_height.filter(|&x| x > 0).map(|x| x as f32).or_else(|| {
            let g = face.glyph('x')?;
            let b = face.outline(g).ok()?.control_bounds()?;
            (b[3] > 0.0).then_some(b[3])
        });
        DecorationMetrics {
            underline,
            ascent: face_metrics(face, size).0,
            strikeout: info.strikeout.map(|(pos, t)| (pos as f32 * s, thick(t))),
            half_x: x_height.map_or(size * 0.25, |x| x * s * 0.5),
        }
    }

    /// The top edge and thickness of a line of `kind` on a baseline.
    fn place(&self, kind: DecorationKind, thickness: ComputedThickness, size: f32, baseline: f32) -> (f32, f32) {
        let font = match kind {
            DecorationKind::LineThrough => self.strikeout.and_then(|s| s.1).or(self.underline.1),
            _ => self.underline.1,
        };
        let t = match thickness {
            ComputedThickness::Px(p) => p,
            ComputedThickness::Auto | ComputedThickness::FromFont => font.unwrap_or(size / 16.0),
        };
        let top = match kind {
            DecorationKind::Underline => baseline + self.underline.0,
            DecorationKind::Overline => baseline - self.ascent,
            DecorationKind::LineThrough => match self.strikeout {
                Some((pos, _)) => baseline - pos,
                None => baseline - self.half_x - t * 0.5,
            },
        };
        (top, t)
    }
}
