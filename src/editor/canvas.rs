//! Around the canvas (0.34 5a2b): the rulers, guides dragged out of them, the toolbox and the options bar.

use super::{App, Doc, DocId};
use crate::imaging::doc::tools::{Tool, ToolSettings, TransformNumbers};
use crate::imaging::doc::RulerUnits;
use crate::imaging::ImagingError;
use crate::ui::{ImageId, Size, Ui, UiError, WidgetId, WidgetStyle};
use crate::{Color, Font, Rect, Surface};

/// The rulers' thickness in logical pixels.
pub(super) const RULER: f32 = 18.0;

const RULER_BACK: Color = Color { r: 38, g: 40, b: 48, a: 255 };
const RULER_EDGE: Color = Color { r: 70, g: 74, b: 88, a: 255 };
const RULER_MARK: Color = Color { r: 168, g: 172, b: 186, a: 255 };
/// The size of the rulers' numbers in logical pixels.
const RULER_TEXT: f32 = 9.0;

/// A document's rulers: the row along the top (the units button in its corner, then the top ruler) and the left
/// ruler beside the viewport.
pub(super) struct Rulers {
    pub top: WidgetId,
    pub corner: WidgetId,
    pub h: (WidgetId, ImageId),
    pub v: (WidgetId, ImageId),
    /// What the rulers were last drawn for (size, zoom, origin, turn, flip, units, density), to draw only changes.
    pub drawn: Option<String>,
}

/// The tools in the toolbox, in order.
pub(super) const TOOLBOX: [(Tool, &str); 14] = [
    (Tool::Move, "Move"),
    (Tool::Marquee, "Marquee"),
    (Tool::Lasso, "Lasso"),
    (Tool::Wand, "Wand"),
    (Tool::Crop, "Crop"),
    (Tool::Eyedropper, "Picker"),
    (Tool::Brush, "Brush"),
    (Tool::Eraser, "Eraser"),
    (Tool::Fill, "Fill"),
    (Tool::Gradient, "Gradient"),
    (Tool::Text, "Text"),
    (Tool::Pan, "Hand"),
    (Tool::Zoom, "Zoom"),
    (Tool::RotateView, "Rotate"),
];

/// The units' short names, for the rulers' corner button.
pub(super) fn units_label(u: RulerUnits) -> &'static str {
    match u {
        RulerUnits::Pixels => "px",
        RulerUnits::Inches => "in",
        RulerUnits::Centimeters => "cm",
        RulerUnits::Millimeters => "mm",
    }
}

/// The unit after `u` (the corner button cycles through them).
pub(super) fn next_units(u: RulerUnits) -> RulerUnits {
    let all = RulerUnits::ALL;
    let i = all.iter().position(|&x| x == u).unwrap_or(0);
    all[(i + 1) % all.len()]
}

/// A document's panel: the rulers' row, then the left ruler beside the viewport.
pub(super) fn build_panel(
    ui: &mut Ui,
    panel: WidgetId,
    images: [ImageId; 3],
    units: RulerUnits,
) -> Result<(WidgetId, Rulers), UiError> {
    let top = ui.add_row(panel)?;
    ui.set_size(top, Size::Fill(1.0), Size::Fixed(RULER))?;
    let corner = ui.add_button(top, units_label(units))?;
    ui.set_size(corner, Size::Fixed(RULER), Size::Fixed(RULER))?;
    let style = ui.theme().button;
    ui.set_style(corner, Some(WidgetStyle { text_px: RULER_TEXT, padding: Default::default(), ..style }))?;
    let h = ui.add_image(top, images[0])?;
    ui.set_size(h, Size::Fill(1.0), Size::Fixed(RULER))?;
    let row = ui.add_row(panel)?;
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0))?;
    let v = ui.add_image(row, images[1])?;
    ui.set_size(v, Size::Fixed(RULER), Size::Fill(1.0))?;
    let viewport = ui.add_viewport(row, images[2])?;
    ui.set_size(viewport, Size::Fill(1.0), Size::Fill(1.0))?;
    Ok((viewport, Rulers { top, corner, h: (h, images[0]), v: (v, images[1]), drawn: None }))
}

/// Draws a ruler `w` x `h` physical pixels at `scale`: its marks at their places, majors with their numbers
/// (along the top ruler beside the mark; down the left ruler, one character under another).
fn draw_ruler(marks: &[crate::imaging::doc::RulerMark], vertical: bool, w: u32, h: u32, scale: f32) -> Surface {
    let mut s = Surface::new(w.max(1), h.max(1));
    s.fill(RULER_BACK);
    let (w, h) = (w as i32, h as i32);
    let thick = if vertical { w } else { h };
    let px = (RULER_TEXT * scale).max(4.0);
    let mut font = Font::builtin();
    for m in marks {
        let at = (m.at * scale as f64).round() as i32;
        let len = if m.major { thick } else { (thick / 4).max(2) };
        if vertical {
            s.rect(Rect { x: w - len, y: at, w: len, h: 1 }, RULER_MARK);
        } else {
            s.rect(Rect { x: at, y: h - len, w: 1, h: len }, RULER_MARK);
        }
        let Some(label) = m.label.as_deref().filter(|_| m.major) else { continue };
        let pad = (2.0 * scale).round() as i32;
        if vertical {
            let step = font.measure("0", px).1.max(1);
            for (i, c) in label.chars().enumerate() {
                let t = c.to_string();
                let cw = font.measure(&t, px).0;
                font.draw(&mut s, &t, (w - cw) / 2 - pad / 2, at + pad + i as i32 * step, px, RULER_MARK);
            }
        } else {
            font.draw(&mut s, label, at + pad, pad / 2, px, RULER_MARK);
        }
    }
    if vertical {
        s.rect(Rect { x: w - 1, y: 0, w: 1, h }, RULER_EDGE);
    } else {
        s.rect(Rect { x: 0, y: h - 1, w, h: 1 }, RULER_EDGE);
    }
    s
}

impl Doc {
    /// Draws the rulers when what they show changed.
    pub(super) fn draw_rulers(&mut self, ui: &mut Ui, units: RulerUnits) {
        let (Some(hr), Some(vr)) = (ui.rect(self.rulers.h.0), ui.rect(self.rulers.v.0)) else { return };
        let doc = self.hist.document();
        let v = &self.view;
        let key = format!(
            "{:?} {:?} {} {:?} {} {} {} {:?}",
            (hr.w, hr.h, vr.w, vr.h),
            v.size(),
            v.zoom(),
            v.origin(),
            v.rotation(),
            v.flipped(),
            units.name(),
            doc.meta().density
        );
        if self.rulers.drawn.as_deref() == Some(key.as_str()) {
            return;
        }
        let scale = ui.scale();
        let top = draw_ruler(&v.ruler_marks(doc, false, units), false, hr.w.max(0) as u32, hr.h.max(0) as u32, scale);
        let left = draw_ruler(&v.ruler_marks(doc, true, units), true, vr.w.max(0) as u32, vr.h.max(0) as u32, scale);
        let _ = ui.update_image(self.rulers.h.1, &top);
        let _ = ui.update_image(self.rulers.v.1, &left);
        self.rulers.drawn = Some(key);
    }
}

/// What a field of the options bar sets.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Field {
    /// A tool option by its text key (`brush.size`); `check`: a check box (`true` / `false`).
    Option { key: String, check: bool },
    /// One of the free transform's numbers (x, y, width, height, angle).
    Transform(usize),
    /// One of the crop box's numbers (x, y, width, height, angle).
    Crop(usize),
}

/// What the options bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BarKind {
    Empty,
    Tool(Tool),
    Transform,
    Crop,
}

/// The options bar's state: what it shows and its fields.
pub(super) struct Bar {
    pub kind: BarKind,
    pub fields: Vec<(WidgetId, Field)>,
    /// The snapping check box at its end.
    pub snap: Option<WidgetId>,
}

/// A key's label: `"auto_select"` becomes `"Auto select"`.
fn label_of(key: &str) -> String {
    let words = key.replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The options of a tool's group as their text: `(key, value)` from `ToolSettings::to_text`.
fn tool_lines(s: &ToolSettings, group: &str) -> Vec<(String, String)> {
    let prefix = format!("{group}.");
    s.to_text()
        .lines()
        .filter(|l| l.starts_with(&prefix))
        .filter_map(|l| l.split_once(" = ").map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

/// A number as a field shows it: at most two decimals, no trailing zeros.
fn num_text(v: f64) -> String {
    let t = format!("{v:.2}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" {
        "0".into()
    } else {
        t.to_string()
    }
}

const NUMBER_NAMES: [&str; 5] = ["X", "Y", "W", "H", "Angle"];

impl App {
    /// Makes the toolbox: a button per tool, the active tool's drawn pressed.
    pub(super) fn build_toolbox(&mut self) -> Result<(), UiError> {
        let ui = &mut self.ui;
        let col = ui.add_column(self.parts.toolbox)?;
        ui.set_size(col, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(col, 2.0)?;
        for (tool, label) in TOOLBOX {
            let b = ui.add_button(col, label)?;
            ui.set_size(b, Size::Fill(1.0), Size::Fit)?;
            self.toolbox.push((tool, b));
        }
        Ok(())
    }

    /// The tool the toolbox and options bar show: the active document's chosen tool, or the one kept.
    fn current_tool(&self) -> Tool {
        match self.active.and_then(|a| self.doc(a)) {
            Some(d) => d.tools.tool(),
            None => Tool::from_name(&self.settings.tool).unwrap_or(Tool::Brush),
        }
    }

    /// Shows the current tool pressed in the toolbox and checked among the tool commands.
    pub(super) fn refresh_toolbox(&mut self) {
        let tool = self.current_tool();
        if self.shown_tool == Some(tool) {
            return;
        }
        self.shown_tool = Some(tool);
        let base = self.ui.theme().button;
        let on = WidgetStyle { normal: base.pressed, hovered: base.pressed, ..base };
        for &(t, b) in &self.toolbox {
            let _ = self.ui.set_style(b, (t == tool).then_some(on));
        }
        for (t, _) in TOOLBOX {
            if let Some(c) = self.ui.command(&format!("tool.{}", t.name())) {
                let _ = self.ui.set_command_checked(c, t == tool);
            }
        }
    }

    /// A toolbox button was clicked: its tool.
    pub(super) fn toolbox_clicked(&mut self, w: WidgetId) -> bool {
        let Some(&(tool, _)) = self.toolbox.iter().find(|&&(_, b)| b == w) else { return false };
        let name = format!("tool.{}", tool.name());
        if self.active.is_some() {
            let _ = self.run_command(&name);
        } else {
            self.settings.tool = tool.name().to_string();
        }
        if let Some(v) = self.active.and_then(|a| self.doc(a)).map(|d| d.viewport) {
            let _ = self.ui.focus(v);
        }
        true
    }

    // ------------------------------------------------------------------ the options bar

    fn bar_kind(&self) -> BarKind {
        let Some(d) = self.active.and_then(|a| self.doc(a)) else { return BarKind::Empty };
        if d.tools.transform_numbers().is_some() {
            BarKind::Transform
        } else if d.tools.crop_box().is_some() {
            BarKind::Crop
        } else {
            BarKind::Tool(d.tools.tool())
        }
    }

    /// Rebuilds the options bar when what it shows changed, and keeps its fields' values (but the focused one's).
    pub(super) fn refresh_bar(&mut self) {
        let kind = self.bar_kind();
        if kind != self.bar.kind {
            if let Err(e) = self.build_bar(kind) {
                self.notes.push(format!("the options bar: {e}"));
            }
        }
        self.fill_bar();
    }

    fn build_bar(&mut self, kind: BarKind) -> Result<(), UiError> {
        let row = self.parts.options_bar;
        for c in self.ui.children(row).map(<[WidgetId]>::to_vec).unwrap_or_default() {
            self.ui.remove(c)?;
        }
        self.bar = super::canvas::Bar { kind, fields: Vec::new(), snap: None };
        let ui = &mut self.ui;
        let mut fields = Vec::new();
        if kind != BarKind::Empty {
            let snap = ui.add_checkbox(row, "Snap", false)?;
            self.bar.snap = Some(snap);
        }
        let number = |ui: &mut Ui, name: &str| -> Result<WidgetId, UiError> {
            ui.add_label(row, name)?;
            let t = ui.add_text_input(row, "")?;
            ui.set_size(t, Size::Fixed(56.0), Size::Fit)?;
            ui.set_max_chars(t, Some(12))?;
            Ok(t)
        };
        match kind {
            BarKind::Empty => {}
            BarKind::Tool(tool) => {
                ui.add_label(row, &label_of(tool.name()))?;
                let settings = match self.active.and_then(|a| self.docs.iter().find(|d| d.id == a)) {
                    Some(d) => d.tools.settings().clone(),
                    None => self.tool_settings.clone(),
                };
                for (key, value) in tool_lines(&settings, tool.name()) {
                    let name = label_of(key.split_once('.').map_or(key.as_str(), |k| k.1));
                    let check = value == "true" || value == "false";
                    let w = if check {
                        ui.add_checkbox(row, &name, value == "true")?
                    } else {
                        ui.add_label(row, &name)?;
                        let t = ui.add_text_input(row, &value)?;
                        ui.set_size(t, Size::Fixed(56.0), Size::Fit)?;
                        t
                    };
                    fields.push((w, Field::Option { key, check }));
                }
            }
            BarKind::Transform | BarKind::Crop => {
                ui.add_label(row, if kind == BarKind::Crop { "Crop" } else { "Transform" })?;
                for (i, n) in NUMBER_NAMES.iter().enumerate() {
                    let t = number(ui, n)?;
                    fields.push((t, if kind == BarKind::Crop { Field::Crop(i) } else { Field::Transform(i) }));
                }
            }
        }
        self.bar.fields = fields;
        Ok(())
    }

    /// The values the fields show now.
    fn bar_values(&self) -> Vec<String> {
        let Some(d) = self.active.and_then(|a| self.doc(a)) else { return Vec::new() };
        let lines = match self.bar.kind {
            BarKind::Tool(t) => tool_lines(d.tools.settings(), t.name()),
            _ => Vec::new(),
        };
        let tn = d.tools.transform_numbers().map(|n| [n.x, n.y, n.width, n.height, n.angle]);
        let cb = d.tools.crop_box().map(|(c, w, h, a)| [c.0, c.1, w as f64, h as f64, a]);
        self.bar
            .fields
            .iter()
            .map(|(_, f)| match f {
                Field::Option { key, .. } => {
                    lines.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
                }
                Field::Transform(i) => tn.map(|n| num_text(n[*i])).unwrap_or_default(),
                Field::Crop(i) => cb.map(|n| num_text(n[*i])).unwrap_or_default(),
            })
            .collect()
    }

    fn fill_bar(&mut self) {
        let values = self.bar_values();
        let focused = self.ui.focused();
        for ((w, f), v) in self.bar.fields.clone().iter().zip(values) {
            if Some(*w) == focused {
                continue;
            }
            match f {
                Field::Option { check: true, .. } => {
                    if self.ui.checked(*w) != Some(v == "true") {
                        let _ = self.ui.set_checked(*w, v == "true");
                    }
                }
                _ => {
                    if self.ui.text(*w) != Some(v.as_str()) {
                        let _ = self.ui.set_text(*w, &v);
                    }
                }
            }
        }
        if let Some(s) = self.bar.snap {
            let on = self.snapping();
            if self.ui.checked(s) != Some(on) {
                let _ = self.ui.set_checked(s, on);
            }
        }
    }

    /// Whether snapping is on (the active document's tools, or the settings kept).
    pub(super) fn snapping(&self) -> bool {
        match self.active.and_then(|a| self.doc(a)) {
            Some(d) => d.tools.settings().options.general.snap,
            None => self.tool_settings.options.general.snap,
        }
    }

    /// Turns snapping on or off for every document.
    pub(super) fn set_snapping(&mut self, on: bool) {
        self.tool_settings.options.general.snap = on;
        for d in &mut self.docs {
            let mut s = d.tools.settings().clone();
            s.options.general.snap = on;
            let _ = d.tools.set_settings(s);
        }
        if let Some(c) = self.ui.command("view.snap") {
            let _ = self.ui.set_command_checked(c, on);
        }
    }

    /// A field of the options bar was changed (a check box) or submitted (a text field): its value is applied, or
    /// the field shows the value again with a note when it is refused. False when the widget is not the bar's.
    pub(super) fn bar_edited(&mut self, w: WidgetId) -> bool {
        if Some(w) == self.bar.snap {
            let on = self.ui.checked(w).unwrap_or(false);
            self.set_snapping(on);
            return true;
        }
        let Some(f) = self.bar.fields.iter().find(|(b, _)| *b == w).map(|(_, f)| f.clone()) else { return false };
        let r = match &f {
            Field::Option { key, check } => {
                let value = if *check {
                    if self.ui.checked(w).unwrap_or(false) { "true" } else { "false" }.to_string()
                } else {
                    self.ui.text(w).unwrap_or("").trim().to_string()
                };
                self.set_option(key, &value)
            }
            Field::Transform(_) | Field::Crop(_) => self.set_numbers(&f),
        };
        if let Err(e) = r {
            self.notes.push(format!("{}: {e}", label_of(&format!("{f:?}"))));
        }
        self.fill_bar_force(w);
        if let Some(v) = self.active.and_then(|a| self.doc(a)).map(|d| d.viewport) {
            let _ = self.ui.focus(v);
        }
        true
    }

    /// Fills the bar including the field just edited.
    fn fill_bar_force(&mut self, w: WidgetId) {
        if self.ui.focused() == Some(w) {
            self.ui.clear_focus();
        }
        self.fill_bar();
    }

    /// Sets one tool option from its text (`brush.size`, `"12"`) on the active document's tools (and the settings
    /// kept for new documents).
    fn set_option(&mut self, key: &str, value: &str) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let mut text = String::new();
        for l in d.tools.settings().to_text().lines() {
            match l.split_once(" = ") {
                Some((k, _)) if k == key => text += &format!("{k} = {value}\n"),
                _ => {
                    text += l;
                    text.push('\n');
                }
            }
        }
        let s = ToolSettings::from_text(&text)?;
        d.tools.set_settings(s.clone())?;
        d.dirty = true;
        self.tool_settings = s;
        Ok(())
    }

    /// Sets the free transform's or the crop box's numbers from the bar's five fields.
    fn set_numbers(&mut self, f: &Field) -> Result<(), ImagingError> {
        let crop = matches!(f, Field::Crop(_));
        let mut n = [0.0f64; 5];
        let mut k = 0;
        for (w, g) in &self.bar.fields {
            if matches!(g, Field::Transform(_) | Field::Crop(_)) && k < 5 {
                let t = self.ui.text(*w).unwrap_or("").trim().to_string();
                n[k] = t.parse::<f64>().map_err(|_| ImagingError::invalid(format!("\"{t}\" is not a number")))?;
                k += 1;
            }
        }
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        if crop {
            d.tools.set_crop_box(h, v, (n[0], n[1]), n[2], n[3], n[4])?;
        } else {
            d.tools.set_transform_numbers(h, v, TransformNumbers::new(n[0], n[1], n[2], n[3], n[4]))?;
        }
        d.dirty = true;
        Ok(())
    }

    // ------------------------------------------------------------------ rulers and guides

    /// Shows or hides every document's rulers.
    pub(super) fn set_rulers(&mut self, on: bool) {
        self.settings.rulers = on;
        for d in &mut self.docs {
            let _ = self.ui.set_visible(d.rulers.top, on);
            let _ = self.ui.set_visible(d.rulers.v.0, on);
            d.rulers.drawn = None;
        }
        if let Some(c) = self.ui.command("view.rulers") {
            let _ = self.ui.set_command_checked(c, on);
        }
    }

    /// Changes the rulers' units.
    pub(super) fn set_units(&mut self, u: RulerUnits) {
        self.settings.ruler_units = u;
        for d in &mut self.docs {
            let _ = self.ui.set_text(d.rulers.corner, units_label(u));
            d.rulers.drawn = None;
        }
        if let Some(c) = self.ui.command(&format!("view.units_{}", u.name())) {
            let _ = self.ui.set_command_checked(c, true);
        }
    }

    /// A rulers' corner button was clicked: the next units. False when the widget is no corner.
    pub(super) fn corner_clicked(&mut self, w: WidgetId) -> bool {
        if !self.docs.iter().any(|d| d.rulers.corner == w) {
            return false;
        }
        self.set_units(next_units(self.settings.ruler_units));
        true
    }

    /// The document and the ruler (vertical: the left one) at (x, y), if the pointer is over one.
    pub(super) fn ruler_at(&self, x: i32, y: i32) -> Option<(DocId, bool)> {
        if !self.settings.rulers {
            return None;
        }
        let inside = |w: WidgetId| {
            self.ui.is_visible(w)
                && self.ui.rect(w).is_some_and(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h)
        };
        self.docs.iter().find_map(|d| {
            let shown = self.ui.parent(d.panel).and_then(|s| self.ui.selected_tab(s)) == Some(d.panel);
            if !shown {
                None
            } else if inside(d.rulers.h.0) {
                Some((d.id, false))
            } else if inside(d.rulers.v.0) {
                Some((d.id, true))
            } else {
                None
            }
        })
    }

    /// A press on a ruler: a new guide follows the pointer from it (a horizontal one from the top ruler, a vertical
    /// one from the left).
    pub(super) fn ruler_pressed(&mut self, id: DocId, vertical: bool, x: i32, y: i32) {
        if self.active != Some(id) {
            self.set_active(id);
        }
        let at = self.canvas_xy(id, x, y);
        let Some(d) = self.doc_mut(id) else { return };
        let (h, v) = (&mut d.hist, &mut d.view);
        if let Err(e) = d.tools.guide_from_ruler(h, v, 0, vertical, at) {
            self.notes.push(format!("guide: {e}"));
            return;
        }
        d.dirty = true;
        let viewport = d.viewport;
        self.held = Some((id, crate::imaging::doc::tools::Button::Primary.bit()));
        let _ = self.ui.focus(viewport);
    }

    /// Clears the active document's guides (a step).
    pub(super) fn clear_guides(&mut self) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        if !d.hist.document().guides().is_empty() {
            d.hist.set_guides(Vec::new())?;
        }
        d.dirty = true;
        Ok(())
    }
}
