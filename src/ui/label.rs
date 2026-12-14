//! Labels on the text engine (0.35): wrapping at a fixed width or at the width the layout gives (height for
//! width), alignment, an ellipsis or a line limit, and rich labels. Labels that need none of it keep
//! [`DrawCmd::Text`](super::DrawCmd::Text), drawn by [`Font`](crate::text::Font) as before.

use super::{check, len_ok, Content, FontId, Ui, UiError, WidgetId};
use crate::text::{Align, Family, FontSet, Layout, LayoutOptions, Length, LineHeight, RichText, Style, INHERIT};
use std::ops::Range;
use std::sync::Arc;

/// What a label does with text that does not fit its box ([`Ui::set_text_overflow`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextOverflow {
    /// Clipped at the box's edges (the default).
    #[default]
    Clip,
    /// Cut at a grapheme cluster boundary with an ellipsis after it: a line wider than the box, and the last line
    /// shown when lines are left out (by [`Ui::set_max_lines`] or the box's height).
    Ellipsis,
}

/// The ellipsis drawn where text is cut: U+2026 where the label's font has it, else three full stops.
const ELLIPSIS: &str = "\u{2026}";
const DOTS: &str = "...";

/// A label's text settings beyond its plain text, and its last layouts.
#[derive(Clone, Debug, Default)]
pub(super) struct LabelText {
    pub wrap: bool,
    /// Wrap at this width (logical pixels) whatever the box's width.
    pub wrap_width: Option<f32>,
    pub align: Align,
    pub overflow: TextOverflow,
    pub max_lines: Option<usize>,
    pub rich: Option<RichText>,
    /// Height for width: the content width (physical pixels) the layout last gave it, measured at.
    pub given_w: Option<i32>,
    cache: Vec<(Key, Arc<Shown>)>,
}

/// What a laid-out label shows: the layout, the lines drawn, whether anything was left out or cut, its size in
/// physical pixels.
#[derive(Debug)]
pub(super) struct Shown {
    pub layout: Arc<Layout>,
    pub lines: Range<usize>,
    pub truncated: bool,
    pub size: (i32, i32),
}

/// What a laid-out label depends on beyond its text (which clears the cache when it changes).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    font: u32,
    px: u32,
    lh: i32,
    width: Option<i32>,
    /// The box (physical pixels) an ellipsis has to fit, if any.
    fit: Option<(i32, i32)>,
}

/// How far (whole pixels) to move a UI layout down so its baselines fall on the pixel rows `Font` draws them on:
/// the layout puts half the extra line height above the ascent (CSS's half-leading), which can round its
/// baseline onto the next pixel row.
pub(super) fn baseline_fix(font: &crate::text::Font, px: f32, layout: &Layout) -> i32 {
    let Some(l) = layout.lines().first() else { return 0 };
    font.ascent(px).round() as i32 - (l.baseline - l.top).round() as i32
}

/// The family name a registered font has in the UI's font set.
pub(super) fn family_name(font: FontId) -> String {
    if font.0 == 1 {
        "bk_sans".to_string()
    } else {
        format!("bk-ui-font-{}", font.0)
    }
}

/// The UI font a layout the UI made starts from (`None` if it names a family the UI did not register) and its
/// size in pixels: what a renderer drawing a [`DrawCmd::Layout`](super::DrawCmd::Layout)'s lines as plain text with
/// the UI's fonts uses (C's draw list gives the same).
///
/// ```
/// use brightkiln::text::Font;
/// use brightkiln::ui::{layout_font, DrawCmd, Ui};
/// let mut ui = Ui::new(200, 60);
/// let f = ui.register_font(Font::builtin()).unwrap();
/// let label = ui.add_label(ui.root(), "a label long enough to wrap onto more lines").unwrap();
/// ui.set_font(label, f).unwrap();
/// ui.set_wrap_width(label, Some(80.0)).unwrap();
/// let layout = ui.draw_list().iter().find_map(|c| match c {
///     DrawCmd::Layout { layout, .. } => Some(layout.clone()),
///     _ => None,
/// });
/// let (font, px) = layout_font(&layout.unwrap());
/// assert_eq!(font, Some(f));
/// assert!(px > 0.0);
/// ```
pub fn layout_font(layout: &Layout) -> (Option<FontId>, f32) {
    let (id, px) = layout_font_num(layout);
    ((id != 0).then_some(FontId(id)), px)
}

/// [`layout_font`] with the font as its number (0: none of the UI's), as C gives it.
pub(crate) fn layout_font_num(layout: &Layout) -> (u32, f32) {
    let root = layout.root_style();
    let id = match root.font_family.first() {
        Some(Family::Named(n)) if n == "bk_sans" => 1,
        Some(Family::Named(n)) => n.strip_prefix("bk-ui-font-").and_then(|v| v.parse().ok()).unwrap_or(0),
        _ => 0,
    };
    (id, root.font_size)
}

/// The root style of the UI's layouts: the widget's font, size and whole-pixel line height (so wrapped lines sit
/// as far apart as `Font` draws them), and [`INHERIT`] as the colour (a draw command's colour fills it).
pub(super) fn ui_root(font: FontId, px: f32, lh: i32) -> Style {
    Style::new()
        .families(vec![Family::Named(family_name(font))])
        .size_px(px)
        .line_height(LineHeight::Length(Length::Px(lh as f32)))
        .color(INHERIT)
}

/// `rich` with the UI's root under it: the UI's font, size, line height and colour, then what `rich`'s own root sets.
pub(super) fn with_ui_root(rich: &RichText, font: FontId, px: f32, lh: i32) -> RichText {
    let own = rich.root();
    let mut root = ui_root(font, px, lh);
    macro_rules! over {
        ($($f:ident),*) => {$( if own.$f.is_some() { root.$f = own.$f.clone(); } )*};
    }
    over!(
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
    let mut out = RichText::new(rich.text(), root);
    for s in rich.spans() {
        let _ = out.push_span(s.range.clone(), s.style.clone());
    }
    out
}

/// The text a label lays out: its rich text, else its plain text, over the UI's root.
fn rich_of(label: Option<&LabelText>, text: &str, font: FontId, px: f32, lh: i32) -> RichText {
    match label.and_then(|l| l.rich.as_ref()) {
        Some(r) => with_ui_root(r, font, px, lh),
        None => RichText::new(text, ui_root(font, px, lh)),
    }
}

impl LabelText {
    /// Whether this label must go through a layout (else it draws as `DrawCmd::Text`): rich, wrapping, or able to
    /// cut its text.
    pub fn needs_layout(&self) -> bool {
        self.rich.is_some()
            || self.wrap
            || self.wrap_width.is_some()
            || self.overflow == TextOverflow::Ellipsis
            || self.max_lines.is_some()
    }

    /// Whether the width it wraps at comes from the layout (height for width).
    pub fn height_for_width(&self) -> bool {
        self.wrap && self.wrap_width.is_none()
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

/// Lay a label out: at `width` (physical pixels) if it wraps, its lines limited by its line limit, and with an
/// ellipsis where it would not fit `fit` (its box, physical pixels) when it cuts with one.
#[allow(clippy::too_many_arguments)]
pub(super) fn shown(
    set: &FontSet,
    label: Option<&mut LabelText>,
    text: &str,
    font: FontId,
    px: f32,
    lh: i32,
    width: Option<i32>,
    fit: Option<(i32, i32)>,
) -> Arc<Shown> {
    let (align, overflow, max_lines) =
        label.as_deref().map_or((Align::Start, TextOverflow::Clip, None), |l| (l.align, l.overflow, l.max_lines));
    // The box matters only to an ellipsis, and to aligning lines that do not wrap.
    let fit = fit.filter(|_| overflow == TextOverflow::Ellipsis || (width.is_none() && align != Align::Start));
    let key = Key { font: font.0, px: px.to_bits(), lh, width, fit };
    if let Some(l) = &label {
        if let Some((_, s)) = l.cache.iter().find(|(k, _)| *k == key) {
            return s.clone();
        }
    }
    let rich = rich_of(label.as_deref(), text, font, px, lh);
    let s = Arc::new(lay_out(set, &rich, font, align, overflow, max_lines, width, fit));
    if let Some(l) = label {
        if l.cache.len() >= 4 {
            l.cache.remove(0);
        }
        l.cache.push((key, s.clone()));
    }
    s
}

/// Layout options: wrapping at `width`, else (aligned, not wrapping) at the widest line or `fit`'s width.
fn options(set: &FontSet, rich: &RichText, align: Align, width: Option<i32>, fit: Option<(i32, i32)>) -> LayoutOptions {
    match width {
        Some(w) => LayoutOptions::new().width(w.max(0) as f32).align(align),
        None if align == Align::Start => LayoutOptions::new(),
        None => {
            let natural = set.layout(rich, &LayoutOptions::new()).size().0;
            let w = fit.map_or(natural, |f| natural.max(f.0 as f32));
            LayoutOptions::new().width(w).align(align)
        }
    }
}

/// The lines of `layout` holding anything but white space after line `k`.
fn more_after(layout: &Layout, k: usize) -> bool {
    let text = layout.text();
    layout.lines().get(k).is_some_and(|l| !text[l.range.start..].trim().is_empty())
}

#[allow(clippy::too_many_arguments)]
fn lay_out(
    set: &FontSet,
    rich: &RichText,
    font: FontId,
    align: Align,
    overflow: TextOverflow,
    max_lines: Option<usize>,
    width: Option<i32>,
    fit: Option<(i32, i32)>,
) -> Shown {
    let opts = options(set, rich, align, width, fit);
    let layout = set.layout(rich, &opts);
    let n = layout.lines().len().max(1);
    let mut keep = max_lines.unwrap_or(n).clamp(1, n);
    let ellipsis = overflow == TextOverflow::Ellipsis;
    if let (true, Some((_, h))) = (ellipsis, fit) {
        // The lines that fit the box's height, at least one.
        let fits = layout.lines().iter().take_while(|l| l.top + l.height <= h as f32 + 1e-3).count();
        keep = keep.min(fits.max(1));
    }
    let left_out = more_after(&layout, keep);
    let avail = width.or(fit.map(|f| f.0)).map(|w| w as f32);
    let too_wide = |l: &crate::text::Line| avail.is_some_and(|w| l.x + l.width > w + 1e-3);
    let cut_lines: Vec<usize> = if ellipsis {
        (0..keep.min(layout.lines().len()))
            .filter(|&i| too_wide(&layout.lines()[i]) || (left_out && i + 1 == keep))
            .collect()
    } else {
        Vec::new()
    };
    if cut_lines.is_empty() {
        let size = size_of(&layout, 0..keep);
        return Shown { layout: Arc::new(layout), lines: 0..keep, truncated: left_out, size };
    }
    let mark = ellipsis_for(set, font, rich);
    let avail = avail.unwrap_or(f32::INFINITY);
    // Each kept line's text, cut where it must be: try the widest cut, and narrower ones while it does not fit.
    let mut cuts: Vec<Option<usize>> = vec![None; keep];
    for &i in &cut_lines {
        cuts[i] = Some(cut_point(&layout, i, avail, &mark, rich, set));
    }
    for _ in 0..8 {
        let (ex, ends) = excerpt(rich, &layout, keep, &cuts, &mark);
        let out = set.layout(&ex, &opts);
        // Each kept piece must come out as one line, ending where the piece does, no wider than the space.
        let bad = (0..keep).find(|&i| {
            out.lines().get(i).is_none_or(|l| {
                let t = &out.text()[l.range.clone()];
                let end = l.range.start + t.strip_suffix('\n').unwrap_or(t).len();
                end != ends[i] || l.x + l.width > avail + 1e-3
            })
        });
        let Some(bad) = bad else {
            let size = size_of(&out, 0..keep);
            return Shown { layout: Arc::new(out), lines: 0..keep, truncated: true, size };
        };
        // Step the offending cut (or the nearest one before it) back by a cluster.
        let Some(i) = (0..=bad).rev().find(|&i| cuts[i].is_some_and(|c| c > layout.lines()[i].range.start)) else {
            break;
        };
        let at = cuts[i].expect("found above");
        cuts[i] = Some(crate::unicode::prev_grapheme_boundary(layout.text(), at).max(layout.lines()[i].range.start));
    }
    // Not settled (a font that kerns the ellipsis oddly): what the cuts give, clipped when drawn.
    let (ex, _) = excerpt(rich, &layout, keep, &cuts, &mark);
    let out = set.layout(&ex, &opts);
    let lines = 0..keep.min(out.lines().len());
    let size = size_of(&out, lines.clone());
    Shown { layout: Arc::new(out), lines, truncated: true, size }
}

/// Where line `i`'s text ends, its hanging white space and line break left out.
fn content_end(layout: &Layout, i: usize) -> usize {
    let r = layout.lines()[i].range.clone();
    r.start + layout.text()[r].trim_end().len()
}

/// The widest cluster boundary of line `i` where its text, then the ellipsis, fits `avail`.
fn cut_point(layout: &Layout, i: usize, avail: f32, mark: &str, rich: &RichText, set: &FontSet) -> usize {
    let line = &layout.lines()[i];
    let text = layout.text();
    let start = line.range.start;
    let mark_w = set.layout(&RichText::new(mark, rich.root().clone()), &LayoutOptions::new()).size().0;
    let end = content_end(layout, i);
    let mut b = end;
    loop {
        let x = layout.caret(b, crate::text::Affinity::Upstream).x - line.x;
        if b <= start || x + mark_w <= avail + 1e-3 {
            break;
        }
        b = crate::unicode::prev_grapheme_boundary(text, b);
    }
    // No white space just before the ellipsis.
    start + text[start..b].trim_end().len()
}

/// The ellipsis the label's primary face can draw.
fn ellipsis_for(set: &FontSet, font: FontId, rich: &RichText) -> String {
    let style = rich.root().compute(&Default::default());
    let face = set.match_face(&family_name(font), &style).and_then(|(id, _)| set.face(id));
    if face.is_some_and(|f| f.glyph('\u{2026}').is_some()) {
        ELLIPSIS.to_string()
    } else {
        DOTS.to_string()
    }
}

/// The first `keep` lines of `layout` (one piece each, cut and given an ellipsis where `cuts` says) as rich text,
/// with `rich`'s spans over the pieces they cover (a span reaching a cut covers its ellipsis too), and where each
/// piece ends in it (its line break left out).
fn excerpt(
    rich: &RichText,
    layout: &Layout,
    keep: usize,
    cuts: &[Option<usize>],
    mark: &str,
) -> (RichText, Vec<usize>) {
    let text = layout.text();
    let mut out = String::new();
    // (start in rich, end in rich, start in out, cut)
    let mut pieces: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut ends = Vec::new();
    for (i, line) in layout.lines().iter().take(keep).enumerate() {
        let r = line.range.clone();
        match cuts.get(i).copied().flatten() {
            Some(c) => {
                let e = c.clamp(r.start, r.end);
                pieces.push((r.start, e, out.len(), true));
                out.push_str(&text[r.start..e]);
                out.push_str(mark);
                ends.push(out.len());
                if text[r].ends_with('\n') && i + 1 < keep {
                    out.push('\n');
                }
            }
            None => {
                pieces.push((r.start, r.end, out.len(), false));
                out.push_str(&text[r.clone()]);
                let t = &text[r];
                ends.push(out.len() - (t.len() - t.strip_suffix('\n').unwrap_or(t).len()));
            }
        }
    }
    let mut ex = RichText::new(&out, rich.root().clone());
    for span in rich.spans() {
        let (ss, se) = (span.range.start, span.range.end);
        for &(s, e, o, cut) in &pieces {
            let (a, b) = (ss.max(s), se.min(e));
            // The ellipsis takes the style of the text just before the cut (of the text there, if none is left).
            let mark_too = cut && se >= e && if e > s { ss < e } else { ss <= s && se > s };
            if a >= b && !mark_too {
                continue;
            }
            let begin = o + a.min(e) - s;
            let end = o + b.max(a.min(e)) - s + if mark_too { mark.len() } else { 0 };
            if begin < end {
                let _ = ex.push_span(begin..end, span.style.clone());
            }
        }
    }
    (ex, ends)
}

/// The size (physical pixels, rounded up) of `lines` of a layout: the widest line's right edge and the last line's
/// bottom.
fn size_of(layout: &Layout, lines: Range<usize>) -> (i32, i32) {
    let ls = &layout.lines()[lines.start.min(layout.lines().len())..lines.end.min(layout.lines().len())];
    let w = ls.iter().map(|l| l.x + l.width).fold(0.0f32, f32::max);
    let h = ls.last().map_or(0.0, |l| l.top + l.height);
    (w.ceil().clamp(0.0, 1e9) as i32, h.ceil().clamp(0.0, 1e9) as i32)
}

impl Ui {
    pub(super) fn label_wraps(&self, id: WidgetId) -> bool {
        self.label(id).is_some_and(|l| l.wrap || l.wrap_width.is_some())
    }

    pub(super) fn label_mut(&mut self, id: WidgetId) -> Result<&mut LabelText, UiError> {
        let n = self.node_mut(id)?;
        if !matches!(n.content, Content::Label(_)) {
            return Err(UiError::WrongKind);
        }
        let l = n.label.get_or_insert_with(Box::default);
        l.clear();
        self.layout_dirty = true;
        Ok(self.node_mut(id)?.label.as_mut().expect("just made"))
    }

    fn label(&self, id: WidgetId) -> Option<&LabelText> {
        self.node(id).ok().filter(|n| matches!(n.content, Content::Label(_))).and_then(|n| n.label.as_deref())
    }

    /// Add a label showing rich text ([`RichText`]): its spans' fonts, sizes, weights, styles, colours, letter
    /// spacing and decorations, over the label's font, the theme's text size and colour (spans without a colour of
    /// their own take the theme's) and its line height. A rich label always lays out through the text engine
    /// ([`DrawCmd::Layout`](super::DrawCmd::Layout)); [`Ui::text`] gives its plain text, and [`Ui::set_text`] makes
    /// it plain again.
    ///
    /// ```
    /// use brightkiln::text::{FontWeight, RichText, Style};
    /// use brightkiln::ui::Ui;
    ///
    /// let mut ui = Ui::new(200, 60);
    /// let mut rich = RichText::plain("Save changes?");
    /// rich.push_span(0..4, Style::new().weight(FontWeight::bold())).unwrap();
    /// let label = ui.add_rich_label(ui.root(), &rich).unwrap();
    /// assert_eq!(ui.text(label), Some("Save changes?"));
    /// ```
    pub fn add_rich_label(&mut self, parent: WidgetId, rich: &RichText) -> Result<WidgetId, UiError> {
        let id = self.add(parent, Content::Label(rich.text().to_string()))?;
        self.label_mut(id)?.rich = Some(rich.clone());
        Ok(id)
    }

    /// Show rich text in a label (see [`Ui::add_rich_label`]).
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] if `id` is not a label.
    pub fn set_rich_text(&mut self, id: WidgetId, rich: &RichText) -> Result<(), UiError> {
        self.label_mut(id)?.rich = Some(rich.clone());
        if let Content::Label(t) = &mut self.node_mut(id)?.content {
            *t = rich.text().to_string();
        }
        Ok(())
    }

    /// A rich label's rich text (`None` for a plain label, or not a label).
    pub fn rich_text(&self, id: WidgetId) -> Option<&RichText> {
        self.label(id).and_then(|l| l.rich.as_ref())
    }

    /// Wrap a label at a fixed width in logical pixels (its box asks for that width), or `None` to stop (it then
    /// wraps at its box's width if [`Ui::set_wrap`] is on). Lines break where Unicode's line breaking allows
    /// (UAX #14), a word too long for the width where a grapheme cluster ends.
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] if `id` is not a label; [`UiError::InvalidValue`] for
    /// a width outside 1 to 1e6.
    pub fn set_wrap_width(&mut self, id: WidgetId, width: Option<f32>) -> Result<(), UiError> {
        if let Some(w) = width {
            check(len_ok(w) && w >= 1.0, "a wrap width is 1 to 1e6 logical pixels")?;
        }
        self.label_mut(id)?.wrap_width = width;
        Ok(())
    }

    /// A label's fixed wrap width, if it has one.
    pub fn wrap_width(&self, id: WidgetId) -> Option<f32> {
        self.label(id).and_then(|l| l.wrap_width)
    }

    /// How a label's lines sit in its box (or in its wrap width), or a text area's or text input's lines in its
    /// text box: [`Align::Start`] (the default), `End`, `Center` or `Justify` (wrapped lines but the last
    /// stretched to both edges; lines that do not wrap stay at the start). A line wider than the box starts at
    /// its start.
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] if `id` is not a label, text input or text area.
    pub fn set_text_align(&mut self, id: WidgetId, align: Align) -> Result<(), UiError> {
        if let Content::Text(e) = &mut self.node_mut(id)?.content {
            if e.align != align {
                e.align = align;
                self.layout_dirty = true;
                self.draw_dirty = true;
            }
            return Ok(());
        }
        self.label_mut(id)?.align = align;
        Ok(())
    }

    /// A label's, text input's or text area's text alignment (`None` for other widgets).
    pub fn text_align(&self, id: WidgetId) -> Option<Align> {
        let n = self.node(id).ok()?;
        match &n.content {
            Content::Text(e) => Some(e.align),
            Content::Label(_) => Some(self.label(id).map_or(Align::Start, |l| l.align)),
            _ => None,
        }
    }

    /// What a label does with text that does not fit: clip it (the default) or cut it with an ellipsis
    /// ([`TextOverflow`]).
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] if `id` is not a label.
    pub fn set_text_overflow(&mut self, id: WidgetId, overflow: TextOverflow) -> Result<(), UiError> {
        self.label_mut(id)?.overflow = overflow;
        Ok(())
    }

    /// A label's overflow setting (`None` if `id` is not a label).
    pub fn text_overflow(&self, id: WidgetId) -> Option<TextOverflow> {
        self.node(id).ok().filter(|n| matches!(n.content, Content::Label(_)))?;
        Some(self.label(id).map_or(TextOverflow::Clip, |l| l.overflow))
    }

    /// Show at most `lines` lines of a label (its box asks for no more), or `None` for all. With
    /// [`TextOverflow::Ellipsis`] the last line shown ends in an ellipsis when lines are left out.
    ///
    /// Errors: [`UiError::NoSuchWidget`]; [`UiError::WrongKind`] if `id` is not a label; [`UiError::InvalidValue`] for
    /// `Some(0)`.
    pub fn set_max_lines(&mut self, id: WidgetId, lines: Option<usize>) -> Result<(), UiError> {
        check(lines != Some(0), "a label shows at least one line")?;
        self.label_mut(id)?.max_lines = lines;
        Ok(())
    }

    /// A label's line limit.
    pub fn max_lines(&self, id: WidgetId) -> Option<usize> {
        self.label(id).and_then(|l| l.max_lines)
    }

    /// Whether a label's text was not all shown at the last draw: cut with an ellipsis, lines left out, or clipped
    /// by its box. For showing the whole text another way (a tooltip).
    pub fn is_truncated(&self, id: WidgetId) -> bool {
        self.node(id).is_ok_and(|n| matches!(n.content, Content::Label(_)) && n.cut)
    }
}

/// What a label's measuring needs from its node: (text, font, px, label settings taken out of the node).
fn take(ui: &mut Ui, id: WidgetId) -> Option<(String, FontId, f32, Box<LabelText>)> {
    let n = ui.node(id).ok()?;
    let Content::Label(text) = &n.content else { return None };
    if !n.label.as_ref().is_some_and(|l| l.needs_layout()) {
        return None;
    }
    let style = n.style.unwrap_or(*ui.theme.for_kind(n.content.kind()));
    let (text, font, px) = (text.clone(), n.font, style.text_px * ui.scale);
    let label = ui.node_mut(id).ok()?.label.take()?;
    Some((text, font, px, label))
}

fn put_back(ui: &mut Ui, id: WidgetId, label: Box<LabelText>) {
    if let Ok(n) = ui.node_mut(id) {
        n.label = Some(label);
    }
}

/// The content size (logical pixels) a label that lays out through the text engine asks for: its unwrapped width
/// (or its wrap width), and its height at the width it wraps at (the width the layout last gave it, for height for
/// width), its line limit applied. `None` for labels drawn as plain text.
pub(super) fn content_size(ui: &mut Ui, id: WidgetId) -> Option<[f32; 2]> {
    let (text, font, px, mut l) = take(ui, id)?;
    let s = ui.scale;
    let lh = ui.fonts[font.0 as usize - 1].measure("", px).1;
    let set = &ui.set;
    let out = if let Some(w) = l.wrap_width {
        let width = (w * s).round() as i32;
        let shown = shown(set, Some(&mut l), &text, font, px, lh, Some(width), None);
        [w, shown.size.1 as f32 / s]
    } else if l.height_for_width() {
        let natural = shown(set, Some(&mut l), &text, font, px, lh, None, None);
        let h = match l.given_w {
            Some(w) => shown(set, Some(&mut l), &text, font, px, lh, Some(w), None).size.1,
            None => natural.size.1,
        };
        [natural.size.0 as f32 / s, h as f32 / s]
    } else {
        let shown = shown(set, Some(&mut l), &text, font, px, lh, None, None);
        [shown.size.0 as f32 / s, shown.size.1 as f32 / s]
    };
    put_back(ui, id, l);
    Some(out)
}

/// After arranging: each height-for-width label notes the content width it was given. Whether any of them now
/// needs another height (so the layout should measure and arrange again).
pub(super) fn given_widths(ui: &mut Ui, order: &[WidgetId]) -> bool {
    let mut again = false;
    for &id in order {
        let hfw = ui.node(id).is_ok_and(|n| {
            matches!(n.content, Content::Label(_)) && n.label.as_ref().is_some_and(|l| l.height_for_width())
        });
        if !hfw {
            continue;
        }
        let w = super::draw::content_box(ui, id).w.max(0);
        let Some((text, font, px, mut l)) = take(ui, id) else { continue };
        if l.given_w != Some(w) {
            let lh = ui.fonts[font.0 as usize - 1].measure("", px).1;
            let before = match l.given_w {
                Some(g) => shown(&ui.set, Some(&mut l), &text, font, px, lh, Some(g), None).size.1,
                None => shown(&ui.set, Some(&mut l), &text, font, px, lh, None, None).size.1,
            };
            let after = shown(&ui.set, Some(&mut l), &text, font, px, lh, Some(w), None).size.1;
            again |= before != after;
            l.given_w = Some(w);
        }
        put_back(ui, id, l);
    }
    again
}

/// Draw a label (`text` non-empty, `color` not transparent) in its content box: as `DrawCmd::Text` when it needs no
/// layout (aligned in its box when it fits), else as `DrawCmd::Layout`. Notes whether all of it showed.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui,
    cmds: &mut Vec<super::DrawCmd>,
    id: WidgetId,
    text: String,
    px: f32,
    font: FontId,
    color: crate::Color,
    rect: crate::Rect,
) {
    use super::DrawCmd;
    let cb = super::draw::content_box(ui, id);
    let s = ui.scale;
    let cut = match take(ui, id) {
        None => {
            let align = ui.node(id).ok().and_then(|n| n.label.as_ref()).map_or(Align::Start, |l| l.align);
            let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&text, px);
            let room = cb.w - tw;
            let x = match align {
                _ if room <= 0 => cb.x,
                Align::End => cb.x + room,
                Align::Center => cb.x + room / 2,
                _ => cb.x,
            };
            let overflow = tw > cb.w || th > cb.h;
            push_clipped(cmds, overflow.then_some(rect), DrawCmd::Text { x, y: cb.y, text, px, color, font });
            overflow
        }
        Some((text, font, px, mut l)) => {
            let lh = ui.fonts[font.0 as usize - 1].measure("", px).1;
            let width = match l.wrap_width {
                Some(w) => Some((w * s).round() as i32),
                None if l.wrap => Some(cb.w.max(0)),
                None => None,
            };
            let shown = shown(&ui.set, Some(&mut l), &text, font, px, lh, width, Some((cb.w.max(0), cb.h.max(0))));
            put_back(ui, id, l);
            let overflow = shown.size.0 > cb.w || shown.size.1 > cb.h;
            let fix = baseline_fix(&ui.fonts[font.0 as usize - 1], px, &shown.layout);
            let (layout, lines) = (shown.layout.clone(), shown.lines.clone());
            let cmd = DrawCmd::Layout { x: cb.x, y: cb.y + fix, layout, lines, color };
            push_clipped(cmds, overflow.then_some(rect), cmd);
            overflow || shown.truncated
        }
    };
    if let Ok(n) = ui.node_mut(id) {
        n.cut = cut;
    }
}

fn push_clipped(cmds: &mut Vec<super::DrawCmd>, clip: Option<crate::Rect>, cmd: super::DrawCmd) {
    if let Some(r) = clip {
        cmds.push(super::DrawCmd::PushClip(r));
    }
    cmds.push(cmd);
    if clip.is_some() {
        cmds.push(super::DrawCmd::PopClip);
    }
}
