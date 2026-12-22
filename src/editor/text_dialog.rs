//! The Text dialog (0.36): the text tool's text in a rich text area with a row of controls styling what is selected
//! (family, size, bold, italic, underline, strikethrough, colour, clear), Ctrl+B, Ctrl+I and Ctrl+U (Command on a
//! Mac), and a find bar.
//!
//! The area shows the text in its own styles at the size of the app's text: sizes in proportion to the root's,
//! which shows at the theme's, kept from 9 to 72 logical pixels, lengths with them ([`Shown`]). Each value shown
//! stands for the one it was made from, so what the user does not touch goes back exactly. The document's fonts are
//! lent to the `Ui` while the dialog is open, under names of their own ([`PREFIX`]).

use super::{App, DocId};
use crate::imaging::doc::tools::doc_fonts;
use crate::imaging::doc::{Content, Document, Layer, TextFont, TextLayerFont};
use crate::surface::Color;
use crate::text::flat;
use crate::text::{
    Computed, DecorationLine, DecorationThickness, Family, FontSize, FontStyle, FontWeight, Generic, Length,
    LineHeight, RichText, Style,
};
use crate::ui::{
    Chord, CommandId, FindBarPart, Scope, Size, StateColors, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetStyle,
};
use std::ops::Range;
use std::sync::Arc;

/// The dialog's OK.
const TEXT_OK: u32 = 1;
/// What the names of the document's fonts start with while the `Ui` has them (a family a style names is shown under
/// this and its name, so it cannot meet the `Ui`'s own).
const PREFIX: &str = "bk-text-dialog:";
/// The least and the most size text shows at, in logical pixels.
const SHOWN: [f32; 2] = [9.0, 72.0];
/// The largest size the size field takes (the most text is laid out at).
const MAX_PX: f32 = 4096.0;
/// The commands the dialog's keys run.
const COMMANDS: [(&str, &str); 3] = [("text.bold", "b"), ("text.italic", "i"), ("text.underline", "u")];

// ------------------------------------------------------------------ what shows for what

/// Values shown and the ones they stand for, each shown value standing for one.
#[derive(Debug)]
struct Pairs<T>(Vec<(T, T)>);

impl<T: Clone + PartialEq> Pairs<T> {
    /// What shows for `real`: what did before, else `want`, moved on with `next` while it stands for another.
    fn show(&mut self, real: T, mut want: T, next: impl Fn(T) -> T) -> T {
        if let Some((s, _)) = self.0.iter().find(|(_, r)| *r == real) {
            return s.clone();
        }
        while self.0.iter().any(|(s, _)| *s == want) {
            want = next(want);
        }
        self.0.push((want.clone(), real));
        want
    }

    /// What a shown value stands for (itself, if it was not made here).
    fn real(&self, shown: &T) -> T {
        self.0.iter().find(|(s, _)| s == shown).map_or_else(|| shown.clone(), |(_, r)| r.clone())
    }
}

/// How a layer's text shows in the dialog's area: its root, and the values its styles show with.
#[derive(Debug)]
struct Shown {
    /// The layer's root style, and its computed values.
    root: Style,
    base: Computed,
    /// The area's text size in logical pixels: what the root's size shows at.
    ui_px: f32,
    sizes: Pairs<FontSize>,
    heights: Pairs<LineHeight>,
    spacings: Pairs<Length>,
    thick: Pairs<DecorationThickness>,
    /// Decorations as they show, all their lines with the root's, and the lines the layer's text sets itself.
    lines: Vec<(Style, DecorationLine)>,
}

fn next_size(s: FontSize) -> FontSize {
    match s {
        FontSize::Em(e) => FontSize::Em(e.next_up()),
        FontSize::Px(v) => FontSize::Px(v.next_up()),
    }
}

fn next_length(l: Length) -> Length {
    match l {
        Length::Em(e) => Length::Em(e.next_up()),
        Length::Px(v) => Length::Px(v.next_up()),
    }
}

fn next_height(h: LineHeight) -> LineHeight {
    match h {
        LineHeight::Number(n) => LineHeight::Number(n.next_up()),
        LineHeight::Length(l) => LineHeight::Length(next_length(l)),
        LineHeight::Normal => LineHeight::Number(1.2),
    }
}

/// A length of text `px` in size, in `em` of it (at most `most` either way).
fn in_em(l: Length, px: f32, most: f32) -> f32 {
    let e = match l {
        Length::Em(e) => e,
        Length::Px(v) if px > 0.0 => v / px,
        Length::Px(_) => 0.0,
    };
    if e.is_finite() {
        e.clamp(-most, most)
    } else {
        0.0
    }
}

fn under(n: &str) -> String {
    format!("{PREFIX}{n}")
}

/// A family list as it shows: every name under [`PREFIX`].
fn family_shown(list: &[Family]) -> Vec<Family> {
    list.iter()
        .map(|f| match f {
            Family::Named(n) => Family::Named(under(n)),
            g => g.clone(),
        })
        .collect()
}

fn family_real(list: &[Family]) -> Vec<Family> {
    list.iter()
        .map(|f| match f {
            Family::Named(n) => Family::Named(n.strip_prefix(PREFIX).unwrap_or(n).to_string()),
            g => g.clone(),
        })
        .collect()
}

/// The lines a flat style draws under the root's `root`: its own, or the root's where it sets none.
fn lines_of(s: &Style, root: DecorationLine) -> DecorationLine {
    s.text_decoration_line.unwrap_or(root)
}

fn both(a: DecorationLine, b: DecorationLine) -> DecorationLine {
    DecorationLine {
        underline: a.underline || b.underline,
        overline: a.overline || b.overline,
        line_through: a.line_through || b.line_through,
    }
}

/// The lines of `a` that `b` does not have.
fn less(a: DecorationLine, b: DecorationLine) -> DecorationLine {
    DecorationLine {
        underline: a.underline && !b.underline,
        overline: a.overline && !b.overline,
        line_through: a.line_through && !b.line_through,
    }
}

impl Shown {
    fn new(root: &Style, ui_px: f32) -> Shown {
        Shown {
            root: root.clone(),
            base: root.compute(&Computed::default()),
            ui_px,
            sizes: Pairs(Vec::new()),
            heights: Pairs(Vec::new()),
            spacings: Pairs(Vec::new()),
            thick: Pairs(Vec::new()),
            lines: Vec::new(),
        }
    }

    /// The root's lines.
    fn root_lines(&self) -> DecorationLine {
        self.root.text_decoration_line.unwrap_or_default()
    }

    /// The size text set to `real` shows with, in `em` of the root's.
    fn size(&mut self, real: FontSize) -> FontSize {
        let px = Style { font_size: Some(real), ..Style::new() }.compute(&self.base).font_size;
        let [least, most] = SHOWN.map(|v| v / self.ui_px);
        let e = px / self.base.font_size;
        // (a root of no size: everything shows at the most)
        let e = if e.is_finite() { e.clamp(least.min(1.0), most.max(1.0)) } else { most };
        self.sizes.show(real, FontSize::Em(e), next_size)
    }

    fn height(&mut self, real: LineHeight, px: f32) -> LineHeight {
        let want = match real {
            LineHeight::Normal => LineHeight::Normal,
            LineHeight::Number(n) => LineHeight::Number(n.clamp(0.0, 8.0)),
            LineHeight::Length(l) => LineHeight::Length(Length::Em(in_em(l, px, 8.0))),
        };
        self.heights.show(real, want, next_height)
    }

    fn thickness(&mut self, real: DecorationThickness, px: f32) -> DecorationThickness {
        let want = match real {
            DecorationThickness::Length(l) => DecorationThickness::Length(Length::Em(in_em(l, px, 1.0))),
            t => t,
        };
        self.thick.show(real, want, |t| match t {
            DecorationThickness::Length(l) => DecorationThickness::Length(next_length(l)),
            _ => DecorationThickness::Length(Length::Em(0.06)),
        })
    }

    /// What shows for a flat style under the root.
    fn style(&mut self, s: &Style) -> Style {
        let px = s.compute(&self.base).font_size;
        let mut out = s.clone();
        out.font_family = s.font_family.as_deref().map(family_shown);
        out.font_size = s.font_size.map(|v| self.size(v));
        out.line_height = s.line_height.map(|h| self.height(h, px));
        out.letter_spacing =
            s.letter_spacing.map(|l| self.spacings.show(l, Length::Em(in_em(l, px, 4.0)), next_length));
        if let Some(own) = s.text_decoration_line {
            out.text_decoration_line = Some(both(own, self.root_lines()));
            out.text_decoration_thickness = s.text_decoration_thickness.map(|t| self.thickness(t, px));
            // (two that show alike look alike: the first stands for both)
            let d = decoration(&out);
            if !self.lines.iter().any(|(s, _)| *s == d) {
                self.lines.push((d, own));
            }
        }
        out
    }

    /// The area's root style: the layer's at the area's size, every value that would come from the `Ui` set.
    fn area_root(&mut self) -> Style {
        let px = self.base.font_size;
        let r = self.root.clone();
        let mut out = self.style(&Style { font_size: None, text_decoration_line: None, ..r.clone() });
        out.font_family = Some(out.font_family.unwrap_or_else(|| vec![Family::Generic(Generic::SansSerif)]));
        out.font_weight = Some(FontWeight::Absolute(self.base.font_weight));
        out.color = Some(self.base.color);
        out.text_decoration_line = r.text_decoration_line;
        out.text_decoration_thickness = r.text_decoration_thickness.map(|t| self.thickness(t, px));
        out
    }

    /// The layer's text as it shows.
    fn text(&mut self, real: &RichText) -> RichText {
        let root = self.area_root();
        let mut out = RichText::new(real.text(), root);
        for s in flat::flat_spans(real, &self.base) {
            let _ = out.push_tagged_span(s.range, self.style(&s.style), s.tag);
        }
        out
    }

    /// The style a shown one stands for, its lines left as they show.
    fn real(&self, s: &Style) -> Style {
        let mut out = s.clone();
        out.font_family = s.font_family.as_deref().map(family_real);
        out.font_size = s.font_size.as_ref().map(|v| self.sizes.real(v));
        out.line_height = s.line_height.as_ref().map(|v| self.heights.real(v));
        out.letter_spacing = s.letter_spacing.as_ref().map(|v| self.spacings.real(v));
        out.text_decoration_thickness = s.text_decoration_thickness.as_ref().map(|v| self.thick.real(v));
        out
    }

    /// The layer's text the area's stands for: flat, one span per run, links as tagged spans around them. The root
    /// stays, but for its decoration when some text is without one of its lines: that moves to the text that has it
    /// (a span cannot take a line off text inside the root's).
    fn layer_text(&self, area: &RichText) -> RichText {
        let lines = self.root_lines();
        let runs = runs_of(area);
        let blank = |r: &Range<usize>| area.text()[r.clone()].bytes().all(|b| b == b'\n');
        let kept = runs.iter().all(|(r, s)| blank(r) || less(lines, lines_of(s, lines)).is_none());
        let moved = flat::own_lines(&self.root).filter(|_| !kept);
        let root = if moved.is_some() { flat::clear(&self.root, flat::DECORATION) } else { self.root.clone() };
        let mut out = RichText::new(area.text(), root);
        for t in area.spans().iter().filter(|s| s.tag != 0) {
            let _ = out.push_tagged_span(t.range.clone(), Style::new(), t.tag);
        }
        for (range, shown) in runs {
            let mut s = self.real(&shown);
            match (shown.text_decoration_line, &moved) {
                (None, Some(own)) => s = flat::with_lines(&s, own, self.base.font_size),
                (None, None) => {}
                (Some(all), _) => {
                    let d = decoration(&shown);
                    let made = self.lines.iter().find(|(s, _)| *s == d).map(|m| m.1);
                    let own = if kept { made.unwrap_or(less(all, lines)) } else { all };
                    if own.is_none() {
                        s = flat::clear(&s, flat::DECORATION);
                    } else {
                        s.text_decoration_line = Some(own);
                    }
                }
            }
            if s != Style::new() {
                let _ = out.push_span(range, s);
            }
        }
        out
    }
}

/// A style's decoration alone.
fn decoration(s: &Style) -> Style {
    Style {
        text_decoration_line: s.text_decoration_line,
        text_decoration_color: s.text_decoration_color,
        text_decoration_style: s.text_decoration_style,
        text_decoration_thickness: s.text_decoration_thickness,
        ..Style::new()
    }
}

/// The runs of a text read back from an area, the unstyled ones between its spans too, each in or out of a link
/// whole (kept as they are: folding them would drop a decoration set to none).
fn runs_of(area: &RichText) -> Vec<(Range<usize>, Style)> {
    let mut out = Vec::new();
    let mut ends: Vec<usize> = Vec::new(); // the links' edges, in order
    for l in area.spans().iter().filter(|s| s.tag != 0) {
        ends.extend([l.range.start, l.range.end]);
    }
    let plain = |out: &mut Vec<(Range<usize>, Style)>, start: usize, end: usize| {
        let mut at = start;
        for &e in ends.iter().filter(|&&e| start < e && e < end).chain([&end]) {
            if at < e {
                out.push((at..e, Style::new()));
                at = e;
            }
        }
    };
    let mut at = 0;
    for s in area.spans().iter().filter(|s| s.tag == 0) {
        plain(&mut out, at, s.range.start);
        out.push((s.range.clone(), s.style.clone()));
        at = s.range.end;
    }
    plain(&mut out, at, area.text().len());
    out
}

// ------------------------------------------------------------------ the controls

/// What a control does to the selected text.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change<'a> {
    Family(&'a str),
    Size(f32),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    Color([f32; 4]),
    Clear,
}

/// The selected text's look, for the controls: `None` where it differs.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    family: Option<String>,
    size: Option<f32>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<[f32; 4]>,
}

impl Shown {
    /// The family of `names` a list gives (as its layer's fonts resolve it).
    fn family_name(list: &[Family], names: &[String]) -> String {
        for f in list {
            match f {
                Family::Named(n) => {
                    if let Some(n) = names.iter().find(|k| k.eq_ignore_ascii_case(n)) {
                        return n.clone();
                    }
                }
                Family::Generic(_) => break,
            }
        }
        "bk_sans".to_string()
    }

    /// The look of a shown style.
    fn look(&self, s: &Style, names: &[String]) -> Look {
        let c = self.real(s).compute(&self.base);
        let lines = lines_of(s, self.root_lines());
        Look {
            family: Some(Shown::family_name(&c.font_family, names)),
            size: Some(c.font_size),
            bold: Some(c.font_weight >= 600.0),
            italic: Some(c.font_style != FontStyle::Normal),
            underline: Some(lines.underline),
            strike: Some(lines.line_through),
            color: Some(c.color),
        }
    }

    /// The shown style `s` changed. A value the root gives anyway is left unset, so undoing a change by hand
    /// leaves nothing behind.
    fn change(&mut self, s: &Style, c: Change, names: &[String]) -> Style {
        let mut s = s.clone();
        let root = self.base.clone();
        match c {
            Change::Family(n) => {
                let same = Shown::family_name(&root.font_family, names) == n;
                s.font_family = (!same).then(|| family_shown(&[Family::Named(n.to_string())]));
            }
            Change::Size(v) => s.font_size = (v != root.font_size).then(|| self.size(FontSize::Px(v))),
            Change::Bold(on) => {
                let w = if on { 700.0 } else { 400.0 };
                s.font_weight = (w != root.font_weight).then_some(FontWeight::Absolute(w));
            }
            Change::Italic(on) => {
                let v = if on { FontStyle::Italic } else { FontStyle::Normal };
                s.font_style = (v != root.font_style).then_some(v);
            }
            Change::Underline(on) | Change::Strike(on) => {
                let under = matches!(c, Change::Underline(_));
                let lines = self.root_lines();
                let had = lines_of(&s, lines);
                let now = if under {
                    DecorationLine { underline: on, ..had }
                } else {
                    DecorationLine { line_through: on, ..had }
                };
                if now == had {
                    return s;
                }
                if s.text_decoration_line.is_none() {
                    // the root's, as this text's own
                    let px = self.real(&s).compute(&root).font_size;
                    if let Some(own) = flat::own_lines(&self.root) {
                        s = flat::with_lines(&s, &own, root.font_size);
                        s.text_decoration_thickness = s.text_decoration_thickness.map(|t| self.thickness(t, px));
                    }
                }
                s.text_decoration_line = Some(now);
                if now.is_none() {
                    s = flat::clear(&s, flat::DECORATION);
                    s.text_decoration_line = (!lines.is_none()).then_some(now);
                }
            }
            Change::Color(v) => s.color = (v != root.color).then_some(v),
            Change::Clear => s = Style::new(),
        }
        s
    }
}

fn look_of(shown: &Shown, styles: &[Arc<Style>], names: &[String]) -> Look {
    let mut it = styles.iter().map(|s| shown.look(s, names));
    let mut out = it.next().unwrap_or_else(|| shown.look(&Style::new(), names));
    fn meet<T: PartialEq>(a: &mut Option<T>, b: Option<T>) {
        if *a != b {
            *a = None;
        }
    }
    for l in it {
        meet(&mut out.family, l.family);
        meet(&mut out.size, l.size);
        meet(&mut out.bold, l.bold);
        meet(&mut out.italic, l.italic);
        meet(&mut out.underline, l.underline);
        meet(&mut out.strike, l.strike);
        meet(&mut out.color, l.color);
    }
    out
}

/// A size as its field shows it: at most two decimals.
fn size_text(v: f32) -> String {
    let t = format!("{v:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The fonts a layer's text can use in the dialog: its own, and for the families it lacks, the document's other
/// text layers'.
fn fonts_for(doc: &Document, layer: Option<&Layer>) -> Vec<TextLayerFont> {
    let mut out = match layer.map(|l| &l.content) {
        Some(Content::Text(t)) => t.fonts.clone(),
        _ => Vec::new(),
    };
    let own = out.len();
    let mut names: Vec<String> = Vec::new();
    let mut todo: Vec<&Layer> = doc.layers().iter().rev().collect();
    while let Some(l) = todo.pop() {
        if let Content::Text(t) = &l.content {
            names.extend(t.fonts.iter().map(|f| f.family.clone()));
        }
        todo.extend(l.children().iter().rev());
    }
    for (i, n) in names.iter().enumerate() {
        let had = out[..own].iter().any(|f| f.family.eq_ignore_ascii_case(n))
            || names[..i].iter().any(|m| m.eq_ignore_ascii_case(n));
        if !had {
            out.extend(doc_fonts(doc, n));
        }
    }
    out
}

/// The dialog's widgets, made at its first opening and kept.
#[derive(Clone, Debug)]
pub(super) struct TextDialog {
    pub dialog: WidgetId,
    pub area: WidgetId,
    family: WidgetId,
    menu: WidgetId,
    /// The family menu's items and their commands, as many as were needed at once.
    items: Vec<(WidgetId, CommandId)>,
    size: WidgetId,
    /// Bold, italic, underline, strikethrough.
    toggles: [WidgetId; 4],
    color: WidgetId,
    clear: WidgetId,
    find: WidgetId,
}

/// The dialog open: for which document, and what its area shows.
pub(super) struct Session {
    doc: DocId,
    /// The text the tool gave, and the area's read back before anything changed.
    given: RichText,
    first: Option<RichText>,
    shown: Shown,
    /// The families to choose from.
    names: Vec<String>,
    /// What the controls show, and for which text and selection.
    look: Option<Look>,
    seen: Option<(u64, (usize, usize))>,
    /// The size field's text as last set, and the text selected when the user began to change it.
    size_text: String,
    size_for: Option<(usize, usize)>,
    /// The colour dialog open over this one, and the codes it opened with (none for text of several colours).
    picking: Option<(WidgetId, Option<[u16; 4]>)>,
}

fn toggle(ui: &mut Ui, row: WidgetId, t: &str) -> Result<WidgetId, UiError> {
    let b = ui.add_button(row, t)?;
    ui.set_size(b, Size::Fixed(28.0), Size::Fit)?;
    Ok(b)
}

impl TextDialog {
    fn build(ui: &mut Ui) -> Result<TextDialog, UiError> {
        let dialog = ui.add_dialog("Text")?;
        let body = ui.dialog_body(dialog).ok_or(UiError::WrongKind)?;
        let row = ui.add_row(body)?;
        ui.set_gap(row, 4.0)?;
        let family = ui.add_button(row, "")?;
        ui.set_size(family, Size::Fixed(150.0), Size::Fit)?;
        let menu = ui.add_menu(body, "Font")?;
        let size = ui.add_text_input(row, "")?;
        ui.set_size(size, Size::Fixed(56.0), Size::Fit)?;
        ui.set_max_chars(size, Some(12))?;
        let toggles = [toggle(ui, row, "B")?, toggle(ui, row, "I")?, toggle(ui, row, "U")?, toggle(ui, row, "S")?];
        let color = ui.add_button(row, "")?;
        ui.set_size(color, Size::Fixed(28.0), Size::Fixed(28.0))?;
        let clear = ui.add_button(row, "Clear")?;
        let area = ui.add_text_area(body, "")?;
        ui.set_wrap(area, true)?;
        ui.set_size(area, Size::Fixed(440.0), Size::Fixed(180.0))?;
        ui.set_placeholder(area, "Type the text")?;
        let find = ui.add_find_bar(body, area)?;
        ui.set_size(find, Size::Fixed(440.0), Size::Fit)?;
        ui.add_dialog_button(dialog, "OK", TEXT_OK)?;
        ui.add_dialog_button(dialog, "Cancel", 2)?;
        ui.set_dialog_cancel(dialog, Some(2))?;
        for (name, key) in COMMANDS {
            let c = match ui.command(name) {
                Some(c) => c,
                None => ui.add_command(Some(name))?,
            };
            ui.bind_shortcut(c, Chord::parse(&format!("primary+{key}"))?, Scope::Widget(dialog))?;
        }
        Ok(TextDialog { dialog, area, family, menu, items: Vec::new(), size, toggles, color, clear, find })
    }

    /// The family menu's items, one for each name.
    fn fill_menu(&mut self, ui: &mut Ui, names: &[String]) -> Result<(), UiError> {
        while self.items.len() < names.len() {
            let c = ui.add_command(None)?;
            let item = ui.add_menu_item(self.menu, "", Some(c))?;
            self.items.push((item, c));
        }
        for (i, &(item, _)) in self.items.iter().enumerate() {
            if let Some(n) = names.get(i) {
                ui.set_text(item, &n.replace('&', "&&"))?;
            }
            ui.set_visible(item, i < names.len())?;
        }
        Ok(())
    }

    /// A part by name (see [`App::widget_named`]).
    fn part(&self, ui: &Ui, name: &str) -> Option<WidgetId> {
        Some(match name {
            "dialog" => self.dialog,
            "text" => self.area,
            "family" => self.family,
            "size" => self.size,
            "bold" => self.toggles[0],
            "italic" => self.toggles[1],
            "underline" => self.toggles[2],
            "strikethrough" => self.toggles[3],
            "color" => self.color,
            "clear" => self.clear,
            "find" => self.find,
            _ => {
                let part = match name.strip_prefix("find.")? {
                    "query" => FindBarPart::Query,
                    "count" => FindBarPart::Count,
                    "previous" => FindBarPart::Previous,
                    "next" => FindBarPart::Next,
                    "close" => FindBarPart::Close,
                    "match_case" => FindBarPart::MatchCase,
                    "whole_word" => FindBarPart::WholeWord,
                    "in_selection" => FindBarPart::InSelection,
                    "replacement" => FindBarPart::Replacement,
                    "replace" => FindBarPart::Replace,
                    "replace_all" => FindBarPart::ReplaceAll,
                    _ => return None,
                };
                ui.find_bar_part(self.find, part)?
            }
        })
    }
}

/// The area's colours: a light or a dark ground, whichever the text's root colour stands out on, the caret and the
/// placeholder readable on it.
fn ground(ui: &Ui, text: [f32; 4]) -> WidgetStyle {
    let base = ui.theme().text_input;
    let lum = 0.2126 * text[0] + 0.7152 * text[1] + 0.0722 * text[2];
    // (0.45: mid greys show on the dark ground)
    let (back, ink) = if lum > 0.45 { (32, 230) } else { (246, 20) };
    let of = |s: StateColors| StateColors {
        background: Color::new(back, back, back, 255),
        text: Color::new(ink, ink, ink, 255),
        ..s
    };
    WidgetStyle { normal: of(base.normal), hovered: of(base.hovered), pressed: of(base.pressed), ..base }
}

impl App {
    /// Opens the Text dialog for the text tool of a document: a text layer's text in its styles, or no text in what
    /// the text options give a new one. OK gives it to the tool
    /// ([`Tools::set_rich_text`](crate::imaging::doc::tools::Tools::set_rich_text)).
    pub(super) fn ask_text(&mut self, id: DocId) -> Result<(), UiError> {
        self.end_text();
        let Some(d) = self.docs.iter().find(|d| d.id == id) else { return Ok(()) };
        let Some(given) = d.tools.wanted_rich_text(&d.hist) else { return Ok(()) };
        let doc = d.hist.document();
        let layer = d.tools.wanted_layer().and_then(|l| doc.layer(l));
        let fonts = fonts_for(doc, layer);
        let mut t = match self.text_dialog.take() {
            Some(t) => t,
            None => TextDialog::build(&mut self.ui)?,
        };
        let mut names = vec!["bk_sans".to_string()];
        for f in &fonts {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&f.family)) {
                names.push(f.family.clone());
            }
        }
        let filled = t.fill_menu(&mut self.ui, &names);
        self.text_dialog = Some(t.clone());
        filled?;
        // bk_sans first: a layer's set has it under this name, with any font of the layer's called the same
        let lent = std::iter::once((TextFont::builtin().reader(), "bk_sans".to_string()))
            .chain(fonts.iter().map(|f| (f.font.reader(), f.family.clone())));
        self.ui.lend_fonts(PREFIX, lent);
        let mut shown = Shown::new(given.root(), self.ui.theme().text_input.text_px);
        let style = ground(&self.ui, shown.base.color);
        let text = shown.text(&given);
        self.text_session = Some(Session {
            doc: id,
            given,
            first: None,
            shown,
            names,
            look: None,
            seen: None,
            size_text: String::new(),
            size_for: None,
            picking: None,
        });
        let opened = (|| {
            self.ui.set_style(t.area, Some(style))?;
            self.ui.set_area_own_lines(t.area, &text)?;
            self.ui.set_text(t.size, "")?; // the last dialog's, until the first look
            self.modal_opening();
            self.ui.open_dialog(t.dialog)?;
            self.ui.focus(t.area)?;
            let n = self.ui.text_len(t.area).unwrap_or(0);
            self.ui.set_text_selection(t.area, 0, n)
        })();
        if let Err(e) = opened {
            self.end_text();
            return Err(e);
        }
        let first = self.ui.rich_text(t.area).cloned();
        if let Some(s) = &mut self.text_session {
            s.first = first;
        }
        self.refresh_text_dialog();
        Ok(())
    }

    /// Puts the dialog away: closed, its area emptied, and what it lent the `Ui` taken back.
    fn end_text(&mut self) {
        let Some(s) = self.text_session.take() else { return };
        if let Some((d, _)) = s.picking {
            let _ = self.ui.remove(d);
        }
        if let Some(t) = self.text_dialog.clone() {
            if self.ui.is_dialog_open(t.dialog) {
                let _ = self.ui.close_dialog(t.dialog, 2);
            }
            let query = self.ui.find_bar_part(t.find, FindBarPart::Query);
            let _ = self.ui.close_find_bar(t.find);
            for w in query.into_iter().chain(self.ui.find_bar_part(t.find, FindBarPart::Replacement)) {
                let _ = self.ui.set_text(w, "");
            }
            let _ = self.ui.set_rich_text(t.area, &RichText::plain(""));
        }
        self.ui.drop_rich_clip(); // its sizes and families mean something in this dialog only
        self.ui.drop_fonts(PREFIX);
    }

    /// The dialog closed: on OK its text goes to the document's text tool.
    pub(super) fn text_closed(&mut self, dialog: WidgetId, result: u32) -> bool {
        let Some(t) = self.text_dialog.clone().filter(|t| t.dialog == dialog) else { return false };
        let Some(s) = &self.text_session else { return true };
        if self.ui.is_dialog_open(dialog) {
            return true; // closed before it was opened again
        }
        if result == TEXT_OK {
            let id = s.doc;
            self.size_given(); // a size typed and not entered
            let text = self.text_of_dialog(&t);
            if let (Some(text), Some(d)) = (text, self.docs.iter_mut().find(|d| d.id == id)) {
                match d.tools.set_rich_text(&mut d.hist, &mut d.view, &text) {
                    Ok(()) => d.dirty = true,
                    Err(e) => self.error("Text", &e.message),
                }
            }
        }
        self.end_text();
        if self.ui.dialogs().is_empty() {
            if let Some(v) = self.active.and_then(|id| self.doc(id)).map(|d| d.viewport) {
                let _ = self.ui.focus(v);
            }
        }
        true
    }

    /// The dialog's text for the layer: what the tool gave while nothing changed, else the area's.
    fn text_of_dialog(&self, t: &TextDialog) -> Option<RichText> {
        let s = self.text_session.as_ref()?;
        let now = self.ui.rich_text(t.area)?;
        Some(if s.first.as_ref() == Some(now) { s.given.clone() } else { s.shown.layer_text(now) })
    }

    /// The text the Text dialog open would give its layer, if one is open.
    pub fn text_dialog_text(&self) -> Option<RichText> {
        self.text_of_dialog(self.text_dialog.as_ref()?)
    }

    /// A widget of the dialog open by name (see [`App::widget_named`]).
    pub(super) fn text_widget(&self, name: &str) -> Option<WidgetId> {
        let s = self.text_session.as_ref()?;
        if let Some((d, _)) = s.picking {
            match name {
                "dialog" => return Some(d),
                "picker" => return self.ui.dialog_color_picker(d),
                _ => {}
            }
        }
        self.text_dialog.as_ref()?.part(&self.ui, name)
    }

    // ---- styling

    /// Changes the style of bytes `range` of the dialog's text (the selection's by default), and goes back to it.
    fn change_text(&mut self, range: Option<(usize, usize)>, c: Change) {
        let (Some(t), Some(s)) = (&self.text_dialog, &mut self.text_session) else { return };
        let Some((a, b)) = range.or_else(|| self.ui.text_selection(t.area)) else { return };
        let r = self.ui.area_restyle(t.area, a.min(b), a.max(b), &mut |st| s.shown.change(st, c, &s.names));
        s.seen = None;
        if let Err(e) = r {
            self.notes.push(format!("the Text dialog: {e}"));
        }
    }

    /// The selected text's look.
    fn text_look(&mut self) -> Option<Look> {
        let (t, s) = (self.text_dialog.as_ref()?, self.text_session.as_ref()?);
        let (a, b) = self.ui.text_selection(t.area)?;
        let styles = self.ui.area_styles(t.area, a.min(b), a.max(b))?;
        Some(look_of(&s.shown, &styles, &s.names))
    }

    /// Bold, italic, underline or strikethrough turned on, or off when all of the selected text has it.
    fn toggle_text(&mut self, i: usize) {
        let Some(l) = self.text_look() else { return };
        let on = [l.bold, l.italic, l.underline, l.strike][i] != Some(true);
        let c = [Change::Bold(on), Change::Italic(on), Change::Underline(on), Change::Strike(on)][i];
        self.change_text(None, c);
    }

    /// Runs one of the dialog's commands (`text.bold`, `text.italic`, `text.underline`). False for other names, or
    /// with no Text dialog open.
    pub(super) fn text_command(&mut self, name: &str) -> bool {
        let Some(i) = COMMANDS.iter().position(|c| c.0 == name) else { return false };
        if self.text_session.is_none() {
            return false;
        }
        self.toggle_text(i);
        true
    }

    /// Takes the size field's text if the user changed it: the size of what was selected then. Text that is no size
    /// is put back.
    fn size_given(&mut self) {
        let (Some(t), Some(s)) = (&self.text_dialog, &mut self.text_session) else { return };
        let text = self.ui.text(t.size).unwrap_or("").to_string();
        let range = s.size_for.take();
        if text == s.size_text {
            return;
        }
        s.look = None; // the field shows the size again, whatever became of it
        s.seen = None;
        let v = text.trim().trim_end_matches("px").trim_end().parse::<f32>().ok();
        match v.filter(|v| *v > 0.0 && *v <= MAX_PX) {
            Some(v) => self.change_text(range, Change::Size(v)),
            None if text.trim().is_empty() => {}
            None => self.notes.push(format!("Text: \"{}\" is not a size", text.trim())),
        }
    }

    /// Opens the colour dialog for the selected text.
    fn pick_text_color(&mut self) -> Result<(), UiError> {
        let Some(l) = self.text_look() else { return Ok(()) };
        let Some(s) = &self.text_session else { return Ok(()) };
        let deep = self.doc(s.doc).is_some_and(|d| d.hist.document().depth() == crate::imaging::Depth::U16);
        let (bits, top) = if deep { (16, 65535.0) } else { (8, 255.0) };
        let codes = |c: [f32; 4]| c.map(|v| (v.clamp(0.0, 1.0) * top).round() as u16);
        let start = codes(l.color.unwrap_or(s.shown.base.color));
        let d = self.ui.color_dialog("Text Colour", start, bits)?;
        if let Some(s) = &mut self.text_session {
            s.picking = Some((d, l.color.map(codes)));
        }
        self.show_picker(d);
        Ok(())
    }

    /// The colour dialog open for the text.
    pub(super) fn text_picking(&self) -> Option<WidgetId> {
        self.text_session.as_ref()?.picking.map(|p| p.0)
    }

    /// The colour dialog closed: its colour taken on OK, unless it is the one the text has.
    fn text_color_picked(&mut self, d: WidgetId, was: Option<[u16; 4]>, result: u32) {
        let picker = self.ui.dialog_color_picker(d);
        let got = picker.and_then(|p| Some((self.ui.color_picker_value(p)?, self.ui.color_picker_depth(p)?)));
        if let Some(s) = &mut self.text_session {
            s.picking = None;
        }
        if let Some((k, bits)) = got.filter(|(k, _)| result == 1 && Some(*k) != was) {
            let top = if bits == 16 { 65535.0 } else { 255.0 };
            self.change_text(None, Change::Color(k.map(|v| f32::from(v) / top)));
        }
        let _ = self.ui.remove(d);
        self.focus_text();
    }

    fn focus_text(&mut self) {
        if let Some(t) = self.text_dialog.as_ref().filter(|t| self.ui.is_dialog_open(t.dialog)) {
            let _ = self.ui.focus(t.area);
        }
    }

    /// An event for the dialog: whether it was one of its.
    pub(super) fn text_event(&mut self, e: &UiEvent) -> bool {
        let Some(t) = self.text_dialog.clone() else { return false };
        if let UiEventKind::DialogClosed { result } = e.kind {
            let picked = self.text_session.as_ref().and_then(|s| s.picking).filter(|p| p.0 == e.widget);
            if let Some((d, was)) = picked {
                self.text_color_picked(d, was, result);
                return true;
            }
            return self.text_closed(e.widget, result);
        }
        if self.text_session.is_none() {
            return false;
        }
        match e.kind {
            UiEventKind::Command { command } => {
                let i = t.items.iter().position(|&(_, c)| c == command);
                let name = i.and_then(|i| self.text_session.as_ref()?.names.get(i).cloned());
                let Some(name) = name else { return false }; // the keys' come to `text_command` by name
                self.change_text(None, Change::Family(&name));
                self.focus_text();
            }
            UiEventKind::Clicked if e.widget == t.family => {
                self.size_given();
                self.open_menu_under(t.menu, t.family);
            }
            UiEventKind::Clicked if e.widget == t.color => {
                self.size_given();
                if let Err(e) = self.pick_text_color() {
                    self.notes.push(format!("the Text dialog: {e}"));
                }
            }
            UiEventKind::Clicked if e.widget == t.clear => {
                self.size_given();
                self.change_text(None, Change::Clear);
                self.focus_text();
            }
            UiEventKind::Clicked => {
                let Some(i) = t.toggles.iter().position(|&b| b == e.widget) else { return false };
                self.size_given();
                self.toggle_text(i);
                self.focus_text();
            }
            UiEventKind::Changed if e.widget == t.size => self.size_typed(&t),
            UiEventKind::Submitted if e.widget == t.size => {
                self.size_given();
                self.focus_text();
            }
            UiEventKind::Changed | UiEventKind::Submitted if e.widget == t.area => {}
            _ => return false,
        }
        true
    }

    /// The size field changed: it is for the text selected now.
    fn size_typed(&mut self, t: &TextDialog) {
        if let Some(s) = self.text_session.as_mut().filter(|s| s.size_for.is_none()) {
            s.size_for = self.ui.text_selection(t.area);
        }
    }

    /// Keeps the controls showing the selected text's look (once a frame), and takes a size typed once its field
    /// loses the focus.
    pub(super) fn refresh_text_dialog(&mut self) {
        if self.text_session.is_none() {
            return;
        }
        let Some(t) = self.text_dialog.clone() else { return };
        let in_size = self.ui.focused() == Some(t.size);
        if !in_size {
            self.size_given();
        }
        let Some(now) = self.ui.text_state(t.area).map(|s| (s.0, s.1)) else { return };
        if self.text_session.as_ref().is_none_or(|s| s.seen == Some(now)) {
            return;
        }
        let Some(look) = self.text_look() else { return };
        let map = self.color_map();
        let Some(s) = &mut self.text_session else { return };
        s.seen = Some(now);
        if s.look.as_ref() == Some(&look) {
            return;
        }
        let ui = &mut self.ui;
        let _ = ui.set_text(t.family, look.family.as_deref().unwrap_or(""));
        if !in_size || s.look.is_none() {
            s.size_text = look.size.map(size_text).unwrap_or_default();
            let _ = ui.set_text(t.size, &s.size_text);
        }
        let base = ui.theme().button;
        let on = WidgetStyle { normal: base.pressed, hovered: base.pressed, ..base };
        for (b, v) in t.toggles.iter().zip([look.bold, look.italic, look.underline, look.strike]) {
            let _ = ui.set_style(*b, (v == Some(true)).then_some(on));
        }
        let swatch = look.color.map(|c| super::panels::swatch_style(ui, c, map.as_deref()));
        let _ = ui.set_style(t.color, swatch);
        s.look = Some(look);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::check_same_look;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            ((self.0 >> 33) as usize) % n
        }
        fn of<T: Clone>(&mut self, v: &[T]) -> T {
            v[self.next(v.len())].clone()
        }
    }

    const CSS: [&str; 18] = [
        "font-size: 37.3px",
        "font-size: 1.7em",
        "font-size: 2px",
        "font-size: 2.5px",
        "font-size: 900px",
        "font-size: 800px",
        "font-weight: bolder",
        "font-style: oblique 20deg",
        "font-family: Arial, \"Two Words\", serif",
        "color: #20408080",
        "letter-spacing: 3px",
        "letter-spacing: 0.1em",
        "line-height: 40px",
        "line-height: 1.5",
        "text-decoration: underline wavy #ff0000 3px",
        "text-decoration: line-through 0.2em",
        "text-decoration-line: overline underline",
        "font-stretch: 75%",
    ];

    fn style(r: &mut Rng, most: usize) -> Style {
        let css: Vec<&str> = (0..r.next(most + 1)).map(|_| r.of(&CSS)).collect();
        Style::from_css(&css.join("; ")).unwrap()
    }

    fn rich(r: &mut Rng) -> RichText {
        let text = r.of(&["", "a", "Kiln and fire", "one\n\ntwo\nthree", "äöü\tß ẞ\n"]);
        let mut t = RichText::new(text, style(r, 4));
        let at: Vec<usize> = (0..=text.len()).filter(|&i| text.is_char_boundary(i)).collect();
        for _ in 0..r.next(6) {
            let (a, b) = (r.of(&at), r.of(&at));
            let s = style(r, 3);
            let tag = [0, 0, 0, 7][r.next(4)];
            let _ = t.push_tagged_span(a.min(b)..a.max(b), s, tag); // (one crossing another is left out)
        }
        t
    }

    /// `t` in an area as the dialog shows it.
    fn area(t: &RichText, scale: f32) -> (Ui, WidgetId, Shown) {
        let mut ui = Ui::new(400, 300);
        ui.set_scale(scale).unwrap();
        let a = ui.add_text_area(ui.root(), "").unwrap();
        ui.set_wrap(a, true).unwrap();
        let mut shown = Shown::new(t.root(), ui.theme().text_input.text_px);
        let s = shown.text(t);
        ui.set_area_own_lines(a, &s).unwrap();
        (ui, a, shown)
    }

    /// What the dialog gives back for text shown and changed looks as it did where it was not touched; every size
    /// shows between the limits, at any scale; a control used and used back leaves nothing.
    #[test]
    fn text_goes_into_the_dialog_and_back() {
        let mut r = Rng(5);
        for i in 0..3000 {
            let t = rich(&mut r);
            let scale = r.of(&[1.0f32, 1.5, 2.0]);
            let (mut ui, a, mut shown) = area(&t, scale);
            let first = ui.rich_text(a).unwrap().clone();
            let back = shown.layer_text(&first);
            let flat = crate::text::flatten(&t);
            check_same_look(&flat, &back).unwrap_or_else(|e| panic!("{i}: {t:?}\n{back:?}\n{e}"));
            assert_eq!(back.root(), t.root());
            let look_at = |runs: &[crate::text::StyleRun], i: usize| {
                runs.iter().find(|r| r.range.contains(&i)).map(|r| r.style.clone()).unwrap()
            };
            let (before, shows) = (flat.style_runs(), back.style_runs());
            for (j, _) in t.text().char_indices().filter(|c| c.1 != '\n') {
                let (b, f) = (look_at(&shows, j), look_at(&before, j));
                let of = |c: &Computed| {
                    let thick: Vec<_> = c.decorations.iter().map(|d| d.thickness).collect();
                    (thick, c.font_size, c.line_height, c.letter_spacing)
                };
                assert_eq!(of(&b), of(&f), "{i}: {t:?}");
            }
            for s in first.spans() {
                if let Some(FontSize::Em(e)) = s.style.font_size {
                    let px = e * shown.ui_px;
                    assert!((8.99..=72.01).contains(&px), "{i}: shows at {px}");
                }
            }
            ui.layout();
            ui.check_text_field(a).unwrap();
            // every change, to a piece, is there when read back, and the rest looks as it did
            let text = t.text().to_string();
            let at: Vec<usize> = (0..=text.len()).filter(|&i| text.is_char_boundary(i)).collect();
            let (p, q) = (r.of(&at), r.of(&at));
            let (p, q) = (p.min(q), p.max(q));
            if p == q || text[p..q].bytes().all(|b| b == b'\n') {
                continue;
            }
            let names = vec!["bk_sans".to_string(), "Arial".to_string()];
            let on = r.next(2) == 0;
            let c = r.of(&[
                Change::Family("Arial"),
                Change::Family("bk_sans"),
                Change::Size(55.5),
                Change::Bold(on),
                Change::Italic(on),
                Change::Underline(on),
                Change::Strike(on),
                Change::Color([0.0, 1.0, 0.0, 1.0]),
                Change::Clear,
            ]);
            ui.area_restyle(a, p, q, &mut |s| shown.change(s, c, &names)).unwrap();
            let now = ui.rich_text(a).unwrap().clone();
            let out = shown.layer_text(&now);
            assert_eq!(out.text(), text);
            let after = out.style_runs();
            let lines = |c: &Computed| c.decorations.iter().fold(DecorationLine::none(), |l, d| both(l, d.line));
            for (j, ch) in text.char_indices().filter(|c| c.1 != '\n') {
                let (b, n) = (look_at(&before, j), look_at(&after, j));
                let mut want = lines(&b);
                let inside = (p..q).contains(&j);
                let root = lines(&shown.base);
                if inside {
                    match c {
                        Change::Family(f) => assert_eq!(Shown::family_name(&n.font_family, &names), f),
                        Change::Size(v) => assert_eq!(n.font_size, v),
                        Change::Bold(on) => assert_eq!(n.font_weight, if on { 700.0 } else { 400.0 }),
                        Change::Italic(on) => assert_eq!(n.font_style != FontStyle::Normal, on),
                        Change::Underline(on) => want.underline = on,
                        Change::Strike(on) => want.line_through = on,
                        Change::Color(k) => assert_eq!(n.color, k),
                        Change::Clear => {
                            assert_eq!((n.font_size, n.font_weight), (shown.base.font_size, shown.base.font_weight));
                            want = root;
                        }
                    }
                } else {
                    assert_eq!((b.font_size, b.font_weight, b.color), (n.font_size, n.font_weight, n.color));
                    assert_eq!((&b.font_family, b.letter_spacing), (&n.font_family, n.letter_spacing));
                }
                assert_eq!(lines(&n), want, "{i}: {c:?} at {j} {ch:?} in {p}..{q}\n{t:?}\n{out:?}");
            }
            // undone, nothing is left of it
            while ui.undo(a).unwrap() {}
            assert_eq!(ui.rich_text(a), Some(&first));
        }
    }

    /// A toggle used twice over text that all had it, or all lacked it, leaves the styles as they were.
    #[test]
    fn toggles_come_back() {
        let root = Style::from_css("font-size: 40px; text-decoration: underline 3px").unwrap();
        let mut t = RichText::new("plain struck big", root);
        t.push_span(6..12, Style::from_css("text-decoration: line-through").unwrap()).unwrap();
        t.push_span(13..16, Style::from_css("font-size: 80px").unwrap()).unwrap();
        let (mut ui, a, mut shown) = area(&t, 1.0);
        let names = vec!["bk_sans".to_string()];
        let first = ui.rich_text(a).unwrap().clone();
        for (p, q, c, d) in [
            (0, 16, Change::Bold(true), Change::Bold(false)),
            (0, 16, Change::Italic(true), Change::Italic(false)),
            (0, 5, Change::Strike(true), Change::Strike(false)),
        ] {
            for c in [c, d] {
                ui.area_restyle(a, p, q, &mut |s| shown.change(s, c, &names)).unwrap();
            }
            check_same_look(&crate::text::flatten(&t), &shown.layer_text(ui.rich_text(a).unwrap())).unwrap();
        }
        assert_eq!(ui.rich_text(a).map(|r| r.text()), Some(first.text()));
        // the root's underline off one word: it moves to the others, at the root's thickness
        ui.area_restyle(a, 0, 5, &mut |s| shown.change(s, Change::Underline(false), &names)).unwrap();
        let out = shown.layer_text(ui.rich_text(a).unwrap());
        assert_eq!(out.root().text_decoration_line, None);
        let runs = out.style_runs();
        assert!(runs[0].style.decorations.is_empty(), "{out:?}");
        let last = runs.last().unwrap();
        assert_eq!(last.style.decorations[0].thickness, crate::text::ComputedThickness::Px(3.0));
        // and back on again
        ui.area_restyle(a, 0, 5, &mut |s| shown.change(s, Change::Underline(true), &names)).unwrap();
        let out = shown.layer_text(ui.rich_text(a).unwrap());
        assert_eq!(out.root(), t.root());
    }

    #[test]
    fn families_show_under_names_of_their_own() {
        let list = Family::parse_list("Arial, bk-ui-font-2, sans-serif");
        let shown = family_shown(&list);
        assert_eq!(shown[1], Family::Named(format!("{PREFIX}bk-ui-font-2")));
        assert_eq!(family_real(&shown), list);
    }

    /// Fonts lent and taken back leave the set as it was; one registered in between keeps its id.
    #[test]
    fn fonts_are_lent_and_taken_back() {
        let mut ui = Ui::new(100, 100);
        let faces = || [(TextFont::builtin().reader(), "A".to_string()), (TextFont::builtin().reader(), "B".into())];
        for _ in 0..3 {
            ui.lend_fonts(PREFIX, faces());
            assert_eq!(ui.font_set().families().len(), 3);
            ui.drop_fonts(PREFIX);
            assert_eq!(ui.font_set().families(), ["bk_sans"]);
        }
        ui.lend_fonts(PREFIX, faces());
        let f = ui.register_font(crate::text::Font::builtin()).unwrap();
        let l = ui.add_label(ui.root(), "a label in it").unwrap();
        ui.set_font(l, f).unwrap();
        ui.layout();
        ui.drop_fonts(PREFIX);
        assert!(ui.font_set().families().contains(&"bk-ui-font-2"));
        assert!(!ui.font_set().families().iter().any(|n| n.starts_with(PREFIX)));
        let mut s = crate::Surface::new(100, 100);
        ui.draw(&mut s);
        ui.lend_fonts(PREFIX, faces());
        ui.drop_fonts(PREFIX);
        ui.draw(&mut s);
    }
}
