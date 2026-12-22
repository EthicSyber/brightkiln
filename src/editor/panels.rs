//! The app's dock panels besides the toolbox and the documents (0.34): layers (`layers.rs`), history, colours,
//! navigator and info, built into the main dock and kept up to date each frame; and the names scripts and tests
//! find the app's widgets by ([`App::widget_named`]).

use super::layers::LayersPanel;
use super::{App, DocId};
use crate::imaging::color::Transform;
use crate::imaging::doc::{Renderer, RulerUnits};
use crate::imaging::{Depth, ImagingError, PixelFormat};
use crate::surface::Rect;
use crate::ui::ColorMap;
use crate::ui::{ImageId, RowSource, SelectionMode, Size, Ui, UiError, UiEvent, UiEventKind, ViewRow, WidgetId};
use crate::ui::{StateColors, WidgetStyle};
use crate::{Color, Surface};
use std::collections::BTreeMap;

/// The navigator picture's height in logical pixels.
const NAV_HEIGHT: f32 = 140.0;
/// The least time between two redraws of the navigator's picture while the document keeps changing (seconds).
const NAV_PAUSE: f64 = 0.3;
/// The navigator's zoom slider: log2 of the zoom, from 1/128 to 128.
const ZOOM_RANGE: f32 = 7.0;
/// The colour of the view's rectangle on the navigator.
const NAV_BOX: Color = Color { r: 230, g: 60, b: 60, a: 255 };

/// The history panel's rows: "Start", then the steps (those undone dimmed).
#[derive(Clone, Debug, Default)]
struct HistoryRows {
    names: Vec<String>,
    undo: usize,
}

impl RowSource for HistoryRows {
    fn count(&mut self, parent: Option<u64>) -> usize {
        if parent.is_some() {
            0
        } else {
            self.names.len() + 1
        }
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        row.key = index as u64;
        if index == 0 {
            row.cell("Start");
        } else {
            row.cell(self.names.get(index - 1).map_or("", String::as_str));
        }
        row.dim = index > self.undo;
    }
}

/// The panels' widgets and what they show.
pub(super) struct Panels {
    pub layers: LayersPanel,
    pub history: WidgetId,
    shown_history: Option<(DocId, u64, usize, usize)>,
    /// Foreground and background swatches, Swap, Default.
    pub fg: WidgetId,
    pub bg: WidgetId,
    pub swap: WidgetId,
    pub reset: WidgetId,
    pub sample: WidgetId,
    /// The colours shown, and the map they are shown through.
    shown_colors: Option<([f32; 4], [f32; 4], u64)>,
    /// The colour dialog open, for the background colour (`true`) or the foreground.
    pub picking: Option<(WidgetId, bool)>,
    pub nav_image: WidgetId,
    nav_img: ImageId,
    pub nav_zoom: WidgetId,
    pub nav_label: WidgetId,
    /// The navigator's picture (RGBA, physical pixels) and how canvas points map onto it (scale, offset).
    nav_pic: Option<(u32, u32, Vec<u8>, f64, f64, f64)>,
    nav_doc: Option<(DocId, u64, u32, u32)>,
    nav_time: f64,
    nav_shown: Option<String>,
    /// The pointer is dragging the navigator's box.
    pub nav_drag: bool,
    pub info_pos: WidgetId,
    pub info_color: WidgetId,
    pub info_sel: WidgetId,
    shown_info: Option<String>,
    /// The rename dialog and its name field, for which layer.
    pub rename: Option<(WidgetId, WidgetId, DocId, crate::imaging::doc::LayerId)>,
    /// The widgets by name.
    pub names: BTreeMap<String, WidgetId>,
}

/// The dock panels the app adds, with their titles.
pub(super) const PANELS: [(&str, &str); 5] =
    [("layers", "Layers"), ("history", "History"), ("colors", "Colours"), ("navigator", "Navigator"), ("info", "Info")];

/// A button in a document colour, shown through `map`.
pub(super) fn swatch_style(ui: &Ui, c: [f32; 4], map: Option<&Transform>) -> WidgetStyle {
    let base = ui.theme().button;
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut px = [to(c[0]), to(c[1]), to(c[2]), 255];
    if let Some(m) = map {
        m.map_rgba8(&mut px);
    }
    let col = Color::new(px[0], px[1], px[2], 255);
    let s = StateColors { background: col, ..base.normal };
    WidgetStyle { normal: s, hovered: StateColors { background: col, ..base.hovered }, pressed: s, ..base }
}

impl Panels {
    /// Everything drawn through the screen's profile is drawn again at the next frame.
    pub(super) fn recolor(&mut self) {
        self.shown_colors = None;
        self.nav_shown = None;
        self.layers.recolor();
    }

    /// Adds the panels to the main dock.
    pub(super) fn build(ui: &mut Ui, dock: WidgetId) -> Result<Panels, UiError> {
        let mut ids = Vec::new();
        for (name, title) in PANELS {
            ids.push(ui.add_dock_panel(dock, name, title)?);
        }
        let layers = LayersPanel::build(ui, ids[0])?;

        let history = ui.add_list(ids[1])?;
        ui.set_size(history, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_selection_mode(history, SelectionMode::Single)?;
        ui.set_view_source(history, Box::new(HistoryRows::default()))?;

        let col = ui.add_column(ids[2])?;
        ui.set_size(col, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(col, 4.0)?;
        let row = ui.add_row(col)?;
        ui.set_gap(row, 4.0)?;
        let fg = ui.add_button(row, "")?;
        ui.set_size(fg, Size::Fixed(32.0), Size::Fixed(32.0))?;
        let bg = ui.add_button(row, "")?;
        ui.set_size(bg, Size::Fixed(32.0), Size::Fixed(32.0))?;
        let row2 = ui.add_row(col)?;
        ui.set_gap(row2, 4.0)?;
        let swap = ui.add_button(row2, "Swap")?;
        let reset = ui.add_button(row2, "Default")?;
        let sample = ui.add_button(row2, "Pick")?;

        let col = ui.add_column(ids[3])?;
        ui.set_size(col, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(col, 4.0)?;
        let nav_img = ui.register_image(&Surface::new(1, 1))?;
        let nav_image = ui.add_image(col, nav_img)?;
        ui.set_size(nav_image, Size::Fill(1.0), Size::Fixed(NAV_HEIGHT))?;
        let row = ui.add_row(col)?;
        ui.set_size(row, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(row, 4.0)?;
        let nav_zoom = ui.add_slider(row, -ZOOM_RANGE, ZOOM_RANGE, 0.0)?;
        ui.set_size(nav_zoom, Size::Fill(1.0), Size::Fit)?;
        let nav_label = ui.add_label(row, "100%")?;
        ui.set_size(nav_label, Size::Fixed(56.0), Size::Fit)?;

        let col = ui.add_column(ids[4])?;
        ui.set_size(col, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(col, 4.0)?;
        let info_pos = ui.add_label(col, "")?;
        let info_color = ui.add_label(col, "")?;
        let info_sel = ui.add_label(col, "")?;

        let mut names = BTreeMap::new();
        for (i, (name, _)) in PANELS.iter().enumerate() {
            names.insert(format!("panel.{name}"), ids[i]);
        }
        let l = &layers;
        for (n, w) in [
            ("layers.tree", l.tree),
            ("layers.blend", l.blend),
            ("layers.opacity", l.opacity),
            ("layers.opacity_text", l.opacity_text),
            ("layers.lock", l.lock),
            ("layers.clip", l.clip),
            ("layers.pass_through", l.pass),
            ("layers.new", l.buttons[0]),
            ("layers.group", l.buttons[1]),
            ("layers.mask", l.buttons[2]),
            ("layers.adjust", l.buttons[3]),
            ("layers.delete", l.buttons[4]),
            ("history.list", history),
            ("colors.foreground", fg),
            ("colors.background", bg),
            ("colors.swap", swap),
            ("colors.default", reset),
            ("colors.pick", sample),
            ("navigator.picture", nav_image),
            ("navigator.zoom", nav_zoom),
            ("navigator.percent", nav_label),
            ("info.position", info_pos),
            ("info.color", info_color),
            ("info.selection", info_sel),
        ] {
            names.insert(n.to_string(), w);
        }
        Ok(Panels {
            layers,
            history,
            shown_history: None,
            fg,
            bg,
            swap,
            reset,
            sample,
            shown_colors: None,
            picking: None,
            nav_image,
            nav_img,
            nav_zoom,
            nav_label,
            nav_pic: None,
            nav_doc: None,
            nav_time: f64::NEG_INFINITY,
            nav_shown: None,
            nav_drag: false,
            info_pos,
            info_color,
            info_sel,
            shown_info: None,
            rename: None,
            names,
        })
    }
}

/// A number as the panels show it: at most `d` decimals, no trailing zeros.
fn num(v: f64, d: usize) -> String {
    let t = format!("{v:.d$}");
    let t = if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t };
    if t == "-0" {
        "0".into()
    } else {
        t
    }
}

/// Pixels per inch along an axis from a document's density (72 without one).
fn ppi_of(doc: &crate::imaging::doc::Document, vertical: bool) -> f64 {
    use crate::imaging::DensityUnit;
    doc.meta()
        .density
        .and_then(|d| {
            let v = if vertical { d.y } else { d.x } as f64;
            match d.unit {
                DensityUnit::Inch if v > 0.0 => Some(v),
                DensityUnit::Meter if v > 0.0 => Some(v * 0.0254),
                _ => None,
            }
        })
        .unwrap_or(72.0)
}

impl App {
    /// A widget of the app by its name: the panels (`panel.layers`, `panel.history`, `panel.colors`,
    /// `panel.navigator`, `panel.info`, `panel.tools`, `panel.documents`) and their parts (`layers.tree`,
    /// `layers.blend`, `layers.opacity`, `layers.opacity_text`, `layers.lock`, `layers.clip`, `layers.pass_through`,
    /// `layers.new`, `layers.group`, `layers.mask`, `layers.adjust`, `layers.delete`, `history.list`,
    /// `colors.foreground`, `colors.background`, `colors.swap`, `colors.default`, `colors.pick`,
    /// `navigator.picture`, `navigator.zoom`, `navigator.percent`, `info.position`, `info.color`,
    /// `info.selection`), the toolbox's buttons (`tools.<tool>`, `tools.move` ...), and the menu bar and options
    /// bar (`menu_bar`, `options_bar`). The dialog open has its parts as `dialog.<part>`: `dialog.dialog` itself;
    /// an adjustment's or filter's fields by their key (`dialog.gamma`, `dialog.master.in_black`; the slider,
    /// check box or choice button, and `.text` after the key for the number field), `dialog.preview`,
    /// `dialog.status`, `dialog.graph` and `dialog.channel`; Image Size's and Canvas Size's `dialog.width`,
    /// `dialog.height`, `dialog.keep` and `dialog.choice`, Rotate's `dialog.angle` and `dialog.choice`; the layer
    /// name's `dialog.name`; a colour dialog's `dialog.picker`; New's `dialog.width`, `dialog.height`, `dialog.resolution`, `dialog.16_bits` and
    /// `dialog.transparent`; the text tool's Text dialog's `dialog.text` (its text area), `dialog.family`,
    /// `dialog.size`, `dialog.bold`, `dialog.italic`, `dialog.underline`, `dialog.strikethrough`, `dialog.color` and
    /// `dialog.clear` (0.36), and its find bar `dialog.find` with the bar's parts (`dialog.find.query`,
    /// `dialog.find.replace_all`, ..., as [`FindBarPart`](crate::ui::FindBarPart)'s). Scripts name widgets this way.
    pub fn widget_named(&self, name: &str) -> Option<WidgetId> {
        if let Some(&w) = self.panels.names.get(name) {
            return Some(w);
        }
        if let Some(part) = name.strip_prefix("dialog.") {
            return self.dialog_widget(part);
        }
        match name {
            "panel.tools" => Some(self.parts.toolbox),
            "panel.documents" => Some(self.parts.documents),
            "menu_bar" => Some(self.parts.menu_bar),
            "options_bar" => Some(self.parts.options_bar),
            _ => {
                let t = name.strip_prefix("tools.")?;
                self.toolbox.iter().find(|(tool, _)| tool.name() == t).map(|&(_, w)| w)
            }
        }
    }

    /// The names [`App::widget_named`] knows, sorted.
    pub fn widget_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.panels.names.keys().cloned().collect();
        v.extend(["panel.tools", "panel.documents", "menu_bar", "options_bar"].map(String::from));
        v.extend(self.toolbox.iter().map(|(t, _)| format!("tools.{}", t.name())));
        v.sort();
        v
    }

    /// Keeps every panel up to date (once a frame).
    pub(super) fn refresh_panels(&mut self) {
        self.refresh_layers();
        self.refresh_history();
        self.refresh_colors();
        self.refresh_navigator();
        self.refresh_info();
    }

    /// Every panel up to date now, the throttled pictures (thumbnails, the navigator) drawn again if their
    /// document changed.
    pub(super) fn refresh_panels_now(&mut self) {
        self.panels.layers.unthrottle();
        self.panels.nav_time = f64::NEG_INFINITY;
        self.ui.layout();
        self.refresh_panels();
        self.ui.layout();
    }

    // ------------------------------------------------------------------ history

    fn refresh_history(&mut self) {
        let key = self.active.and_then(|a| self.doc(a)).map(|d| {
            let h = &d.hist;
            (d.id, h.state(), h.undo_count(), h.undo_count() + h.redo_count())
        });
        if key == self.panels.shown_history {
            return;
        }
        self.panels.shown_history = key;
        let rows = match self.active.and_then(|a| self.doc(a)) {
            Some(d) => {
                HistoryRows { names: d.hist.steps().into_iter().map(|s| s.name).collect(), undo: d.hist.undo_count() }
            }
            None => HistoryRows::default(),
        };
        let list = self.panels.history;
        let n = rows.undo as u64;
        let has = key.is_some();
        let _ = self.ui.set_view_source(list, Box::new(rows));
        if has {
            let _ = self.ui.set_selection(list, &[n]);
            let _ = self.ui.set_view_cursor(list, n);
        } else {
            let _ = self.ui.set_selection(list, &[]);
        }
    }

    /// Undoes or redoes the active document's steps until `n` are left to undo.
    pub(super) fn history_to(&mut self, n: usize) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let mut guard = 0;
        while d.hist.undo_count() > n && guard < 100_000 {
            if !d.hist.undo()? {
                break;
            }
            guard += 1;
        }
        while d.hist.undo_count() < n && guard < 100_000 {
            if !d.hist.redo()? {
                break;
            }
            guard += 1;
        }
        d.dirty = true;
        self.refresh_commands();
        Ok(())
    }

    // ------------------------------------------------------------------ colours

    fn colors_now(&self) -> ([f32; 4], [f32; 4]) {
        match self.active.and_then(|a| self.doc(a)) {
            Some(d) => (d.tools.foreground(), d.tools.background()),
            None => (self.settings.foreground, self.settings.background),
        }
    }

    fn refresh_colors(&mut self) {
        let c = self.colors_now();
        let map = self.color_map();
        let c = (c.0, c.1, map.as_ref().map_or(0, |m| m.key()));
        if Some(c) == self.panels.shown_colors {
            return;
        }
        let map = map.as_deref();
        let (fs, bs) = (swatch_style(&self.ui, c.0, map), swatch_style(&self.ui, c.1, map));
        let _ = self.ui.set_style(self.panels.fg, Some(fs));
        let _ = self.ui.set_style(self.panels.bg, Some(bs));
        self.panels.shown_colors = Some(c);
    }

    /// The document's depth in bits (8 without a document).
    fn depth_bits(&self) -> u8 {
        match self.active.and_then(|a| self.doc(a)).map(|d| d.hist.document().depth()) {
            Some(Depth::U16) => 16,
            _ => 8,
        }
    }

    /// Opens the colour dialog for the foreground (or background) colour.
    pub(super) fn pick_color(&mut self, background: bool) -> Result<(), ImagingError> {
        let bits = self.depth_bits();
        let top = if bits == 16 { 65535.0 } else { 255.0 };
        let (f, b) = self.colors_now();
        let c = if background { b } else { f };
        let codes = c.map(|v| (v.clamp(0.0, 1.0) * top).round() as u16);
        self.modal_opening();
        let title = if background { "Background Colour" } else { "Foreground Colour" };
        let d = self.ui.color_dialog(title, codes, bits).map_err(super::ui_err)?;
        self.panels.picking = Some((d, background));
        self.show_picker(d);
        Ok(())
    }

    /// The colour dialog closed: its colour taken on OK; the dialog removed.
    fn color_picked(&mut self, dialog: WidgetId, result: u32) {
        let Some((d, background)) = self.panels.picking.take() else { return };
        if d != dialog {
            self.panels.picking = Some((d, background));
            return;
        }
        if result == 1 {
            let bits = self.ui.dialog_color_picker(d).and_then(|p| self.ui.color_picker_depth(p)).unwrap_or(8);
            let codes = self.ui.dialog_color_picker(d).and_then(|p| self.ui.color_picker_value(p));
            if let Some(k) = codes {
                let top = if bits == 16 { 65535.0 } else { 255.0 };
                let c = k.map(|v| v as f32 / top);
                self.set_color(background, c);
            }
        }
        let _ = self.ui.remove(d);
    }

    /// Sets the foreground or background colour (every document's tools carry the active one's).
    pub(super) fn set_color(&mut self, background: bool, c: [f32; 4]) {
        match self.active.and_then(|a| self.doc_mut(a)) {
            Some(d) => {
                let _ = if background { d.tools.set_background(c) } else { d.tools.set_foreground(c) };
            }
            None => {
                if background {
                    self.settings.background = c;
                } else {
                    self.settings.foreground = c;
                }
            }
        }
    }

    // ------------------------------------------------------------------ navigator

    fn refresh_navigator(&mut self) {
        let Some(r) = self.ui.rect(self.panels.nav_image).filter(|r| r.w > 0 && r.h > 0) else { return };
        let (w, h) = (r.w as u32, r.h as u32);
        let key = self.active.and_then(|a| self.doc(a)).map(|d| (d.id, d.hist.document().stamp(), w, h));
        let due = key != self.panels.nav_doc
            && (self.time - self.panels.nav_time >= NAV_PAUSE
                || key.map(|k| (k.0, k.2, k.3)) != self.panels.nav_doc.map(|k| (k.0, k.2, k.3)));
        if due {
            self.panels.nav_pic = self.nav_picture(w, h);
            self.panels.nav_doc = key;
            self.panels.nav_time = self.time;
            self.panels.nav_shown = None;
        }
        // the view's box, the zoom
        let view = self.active.and_then(|a| self.doc(a)).map(|d| {
            let v = &d.view;
            let (vw, vh) = v.size();
            let s = v.scale();
            let corners = [(0.0, 0.0), (vw as f64 / s, 0.0), (vw as f64 / s, vh as f64 / s), (0.0, vh as f64 / s)]
                .map(|(x, y)| v.to_canvas(x, y));
            (corners, v.zoom())
        });
        let shown = format!("{:?} {:?} {:?}", key, view, (w, h));
        if self.panels.nav_shown.as_deref() == Some(shown.as_str()) {
            return;
        }
        self.panels.nav_shown = Some(shown);
        let map = self.color_map();
        let mut s = match &self.panels.nav_pic {
            Some((pw, ph, px, _, _, _)) => {
                let mut px = px.clone();
                if let Some(m) = &map {
                    m.map_rgba8(&mut px);
                }
                Surface::from_rgba(*pw, *ph, px).unwrap_or_else(|| Surface::new(w, h))
            }
            None => Surface::new(w, h),
        };
        if let (Some((corners, zoom)), Some((_, _, _, k, ox, oy))) = (view, &self.panels.nav_pic) {
            let p: Vec<(i32, i32)> =
                corners.iter().map(|&(x, y)| ((x * k + ox).round() as i32, (y * k + oy).round() as i32)).collect();
            let t = self.ui.scale().max(1.0);
            for i in 0..4 {
                let (a, b) = (p[i], p[(i + 1) % 4]);
                s.line_thick(a.0, a.1, b.0, b.1, t, NAV_BOX);
            }
            let z = zoom.log2() as f32;
            if self.ui.focused() != Some(self.panels.nav_zoom) || !self.panels.nav_drag {
                let _ = self.ui.set_value(self.panels.nav_zoom, z.clamp(-ZOOM_RANGE, ZOOM_RANGE));
            }
            let _ = self.ui.set_text(self.panels.nav_label, &format!("{}%", num(zoom * 100.0, 1)));
        } else {
            let _ = self.ui.set_text(self.panels.nav_label, "");
        }
        let _ = self.ui.update_image(self.panels.nav_img, &s);
    }

    /// The active document drawn small to fit `w` x `h` physical pixels (over the theme's background, the canvas
    /// on a checkerboard), with the map from canvas points to it.
    fn nav_picture(&mut self, w: u32, h: u32) -> Option<(u32, u32, Vec<u8>, f64, f64, f64)> {
        let threads = self.threads;
        let d = self.active.and_then(|a| self.docs.iter().find(|d| d.id == a))?;
        let doc = d.hist.document();
        let (cw, ch) = (doc.width() as f64, doc.height() as f64);
        let k = (w as f64 / cw).min(h as f64 / ch);
        let (bw, bh) = ((cw * k).round().max(1.0) as u32, (ch * k).round().max(1.0) as u32);
        let (ox, oy) = ((w as f64 - bw as f64) / 2.0, (h as f64 - bh as f64) / 2.0);
        // the smallest pyramid level still at least as large as the box
        let mut level = 0;
        while let Some((lw, lh)) = Renderer::level_size(doc, level + 1) {
            if lw < bw || lh < bh {
                break;
            }
            level += 1;
        }
        let (lw, lh) = Renderer::level_size(doc, level)?;
        let mut r = Renderer::with_cache(d.hist.render_cache().clone());
        let o = crate::imaging::doc::RenderOptions { threads, cancel: None };
        let pic = r.render_level(doc, level, Rect { x: 0, y: 0, w: lw as i32, h: lh as i32 }, &o).ok()?;
        let pic = pic.convert(PixelFormat::RGBA8, &Default::default()).ok()?;
        let src = pic.to_bytes();
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let back = self.ui.theme().dock.normal.background;
        for c in px.as_chunks_mut::<4>().0 {
            *c = [back.r, back.g, back.b, 255];
        }
        let cell = (8.0 * self.ui.scale()).round().max(1.0) as u32;
        let (x0, y0) = (ox.round() as u32, oy.round() as u32);
        for y in 0..bh.min(h) {
            let sy = ((y as f64 + 0.5) * lh as f64 / bh as f64) as usize;
            for x in 0..bw.min(w) {
                let sx = ((x as f64 + 0.5) * lw as f64 / bw as f64) as usize;
                let v = if (x / cell + y / cell).is_multiple_of(2) { 230u32 } else { 190 };
                let s = &src[(sy.min(lh as usize - 1) * lw as usize + sx.min(lw as usize - 1)) * 4..][..4];
                let a = s[3] as u32;
                let i = (((y0 + y) as usize) * w as usize + (x0 + x) as usize) * 4;
                if i + 4 > px.len() {
                    continue;
                }
                for c in 0..3 {
                    px[i + c] = ((s[c] as u32 * a + v * (255 - a) + 127) / 255) as u8;
                }
                px[i + 3] = 255;
            }
        }
        Some((w, h, px, k, ox, oy))
    }

    /// Whether (x, y) is on the navigator's picture.
    pub(super) fn on_navigator(&self, x: i32, y: i32) -> bool {
        let w = self.panels.nav_image;
        self.ui.is_visible(w) && self.ui.rect(w).is_some_and(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h)
    }

    /// Centres the active document's view on the canvas point under (x, y) of the navigator's picture.
    pub(super) fn navigate_to(&mut self, x: i32, y: i32) {
        let Some(r) = self.ui.rect(self.panels.nav_image) else { return };
        let Some((_, _, _, k, ox, oy)) = self.panels.nav_pic else { return };
        if k <= 0.0 {
            return;
        }
        let cx = ((x - r.x) as f64 - ox) / k;
        let cy = ((y - r.y) as f64 - oy) / k;
        let Some(id) = self.active else { return };
        let Some(d) = self.doc_mut(id) else { return };
        let (vw, vh) = d.view.size();
        let s = d.view.scale();
        let (sx, sy) = d.view.to_screen(cx, cy);
        let _ = d.view.pan_by(vw as f64 / s / 2.0 - sx, vh as f64 / s / 2.0 - sy);
        d.dirty = true;
    }

    // ------------------------------------------------------------------ info

    fn refresh_info(&mut self) {
        let units = self.settings.ruler_units;
        let p = &self.panels;
        let (wpos, wcol, wsel) = (p.info_pos, p.info_color, p.info_sel);
        let Some(d) = self.active.and_then(|a| self.doc(a)) else {
            if self.panels.shown_info.is_some() {
                for w in [wpos, wcol, wsel] {
                    let _ = self.ui.set_text(w, "");
                }
                self.panels.shown_info = None;
            }
            return;
        };
        let doc = d.hist.document();
        let unit = super::canvas::units_label(units);
        let conv = |v: f64, vertical: bool| v / units.pixels_per(ppi_of(doc, vertical));
        let decimals = if units == RulerUnits::Pixels { 1 } else { 2 };
        let at = self.pointer_canvas.filter(|(id, _)| *id == d.id).map(|(_, p)| p);
        let (pos, color) = match at {
            Some((x, y)) => {
                let pos = format!("X {} Y {} {unit}", num(conv(x, false), decimals), num(conv(y, true), decimals));
                let (px, py) = (x.floor(), y.floor());
                let inside = px >= 0.0 && py >= 0.0 && px < doc.width() as f64 && py < doc.height() as f64;
                let color = if inside {
                    match doc.pick(px as i32, py as i32, 0, crate::imaging::doc::Sample::Merged) {
                        Ok(c) => {
                            let top = if doc.depth() == Depth::U16 { 65535.0 } else { 255.0 };
                            let k = c.map(|v| (v.clamp(0.0, 1.0) * top).round() as u32);
                            format!("R {} G {} B {} A {}", k[0], k[1], k[2], k[3])
                        }
                        Err(_) => String::new(),
                    }
                } else {
                    String::new()
                };
                (pos, color)
            }
            None => (String::new(), String::new()),
        };
        let sel = match doc.selection_bounds() {
            Some(r) => format!(
                "Selection {} x {} {unit}",
                num(conv(r.w as f64, false), decimals),
                num(conv(r.h as f64, true), decimals)
            ),
            None => format!(
                "Canvas {} x {} {unit}",
                num(conv(doc.width() as f64, false), decimals),
                num(conv(doc.height() as f64, true), decimals)
            ),
        };
        let key = format!("{pos}\n{color}\n{sel}");
        if self.panels.shown_info.as_deref() == Some(key.as_str()) {
            return;
        }
        let _ = self.ui.set_text(wpos, &pos);
        let _ = self.ui.set_text(wcol, &color);
        let _ = self.ui.set_text(wsel, &sel);
        self.panels.shown_info = Some(key);
    }

    // ------------------------------------------------------------------ events

    /// An event for the panels: whether it was one of theirs.
    pub(super) fn panel_event(&mut self, e: &UiEvent) -> bool {
        if self.layers_event(e) {
            return true;
        }
        let p = &self.panels;
        let (hist, fg, bg, swap, reset, sample, zoom) = (p.history, p.fg, p.bg, p.swap, p.reset, p.sample, p.nav_zoom);
        let r = match e.kind {
            UiEventKind::Changed if e.widget == hist => {
                let n = self.ui.view_cursor(hist).unwrap_or(0) as usize;
                self.history_to(n)
            }
            UiEventKind::Clicked if e.widget == fg || e.widget == bg => self.pick_color(e.widget == bg),
            UiEventKind::Clicked if e.widget == swap => self.run_command("color.swap").map(|_| ()),
            UiEventKind::Clicked if e.widget == reset => self.run_command("color.reset").map(|_| ()),
            UiEventKind::Clicked if e.widget == sample => {
                if let Some(d) = self.active.and_then(|a| self.doc_mut(a)) {
                    let (h, v) = (&mut d.hist, &mut d.view);
                    d.tools.sample_once(h, v);
                    let vp = d.viewport;
                    let _ = self.ui.focus(vp);
                }
                Ok(())
            }
            UiEventKind::Changed if e.widget == zoom => {
                let z = self.ui.value(zoom).unwrap_or(0.0) as f64;
                if let Some(d) = self.active.and_then(|a| self.doc_mut(a)) {
                    let _ = d.view.set_zoom(z.exp2(), None);
                    d.dirty = true;
                }
                Ok(())
            }
            UiEventKind::DialogClosed { result } if self.panels.picking.is_some_and(|(d, _)| d == e.widget) => {
                self.color_picked(e.widget, result);
                Ok(())
            }
            UiEventKind::DialogClosed { result } if self.panels.rename.is_some_and(|r| r.0 == e.widget) => {
                self.renamed(result);
                Ok(())
            }
            _ => return false,
        };
        if let Err(err) = r {
            self.error("Error", &err.message);
        }
        true
    }

    // ------------------------------------------------------------------ the layer's properties

    /// Asks for the target layer's name (an adjustment layer opens its settings instead, unless `rename`).
    pub(super) fn ask_layer_properties(&mut self, rename: bool) -> Result<(), ImagingError> {
        let Some((id, l)) = self.target_layer() else { return Ok(()) };
        if !rename && self.open_adjustment_layer(id, l)? {
            return Ok(());
        }
        let name = self.doc(id).and_then(|d| d.hist.document().layer(l)).map(|l| l.name.clone()).unwrap_or_default();
        let (d, field) = match self.panels.rename {
            Some((d, f, _, _)) => (d, f),
            None => {
                let ui = &mut self.ui;
                let d = ui.add_dialog("Layer Name").map_err(super::ui_err)?;
                let body = ui.dialog_body(d).ok_or(UiError::WrongKind).map_err(super::ui_err)?;
                let f = ui.add_text_input(body, "").map_err(super::ui_err)?;
                ui.set_size(f, Size::Fixed(240.0), Size::Fit).map_err(super::ui_err)?;
                let ok = ui.add_dialog_button(d, "OK", 1).map_err(super::ui_err)?;
                ui.add_dialog_button(d, "Cancel", 2).map_err(super::ui_err)?;
                ui.set_dialog_default(d, Some(ok)).map_err(super::ui_err)?;
                ui.set_dialog_cancel(d, Some(2)).map_err(super::ui_err)?;
                (d, f)
            }
        };
        self.panels.rename = Some((d, field, id, l));
        self.ui.set_text(field, &name).map_err(super::ui_err)?;
        self.modal_opening();
        self.ui.open_dialog(d).map_err(super::ui_err)?;
        let _ = self.ui.focus(field);
        let _ = self.ui.set_text_selection(field, 0, self.ui.text_len(field).unwrap_or(0));
        Ok(())
    }

    fn renamed(&mut self, result: u32) {
        let Some((_, field, id, l)) = self.panels.rename else { return };
        if result != 1 {
            return;
        }
        let name = self.ui.text(field).unwrap_or("").to_string();
        if self.active != Some(id) {
            return;
        }
        if let Err(e) = self.edit_layer_named(l, name) {
            self.error("Layer Name", &e.message);
        }
    }

    fn edit_layer_named(&mut self, l: crate::imaging::doc::LayerId, name: String) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        if d.hist.document().layer(l).is_none_or(|x| x.name == name) {
            return Ok(());
        }
        let mut st = crate::imaging::doc::LayerSettings::of(d.hist.document().layer(l).expect("checked"));
        st.name = name;
        d.hist.apply_all("rename layer", vec![crate::imaging::doc::Command::SetSettings { id: l, settings: st }])?;
        d.dirty = true;
        Ok(())
    }
}
