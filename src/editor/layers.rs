//! The layers panel (0.34): the active document's layer tree (top layer first) with visibility, thumbnails and
//! markers, reordering and moving into groups by dragging, the controls of the target layer (blend mode, opacity,
//! lock, clipping, pass-through) and buttons for new layers, groups, masks, adjustment layers and deleting. The
//! tree's cursor row is the tools' target layer; several rows can be selected for grouping and merging.

use super::{App, DocId};
use crate::imaging::color::Transform;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{Command, Content, Document, Layer, LayerId, LayerMask, LayerSettings};
use crate::imaging::{Depth, ImagingError, PixelFormat, Raster};
use crate::surface::Rect;
use crate::ui::ColorMap;
use crate::ui::{
    CommandCheck, CommandId, ImageId, RowSource, SelectionMode, Size, Ui, UiError, UiEvent, UiEventKind, ViewRow,
    WidgetId,
};
use crate::Surface;
use std::collections::HashMap;

/// The blend modes as the panel names them.
pub(super) const BLEND_NAMES: [(BlendMode, &str); 19] = [
    (BlendMode::Normal, "Normal"),
    (BlendMode::Multiply, "Multiply"),
    (BlendMode::Screen, "Screen"),
    (BlendMode::Overlay, "Overlay"),
    (BlendMode::Darken, "Darken"),
    (BlendMode::Lighten, "Lighten"),
    (BlendMode::ColorDodge, "Color Dodge"),
    (BlendMode::ColorBurn, "Color Burn"),
    (BlendMode::HardLight, "Hard Light"),
    (BlendMode::SoftLight, "Soft Light"),
    (BlendMode::Difference, "Difference"),
    (BlendMode::Exclusion, "Exclusion"),
    (BlendMode::Add, "Add"),
    (BlendMode::Subtract, "Subtract"),
    (BlendMode::Divide, "Divide"),
    (BlendMode::Hue, "Hue"),
    (BlendMode::Saturation, "Saturation"),
    (BlendMode::Color, "Color"),
    (BlendMode::Luminosity, "Luminosity"),
];

/// The adjustment layers the panel and the Layer menu make: the step's name and the label.
pub(super) const ADJUSTMENTS: [(&str, &str); 14] = [
    ("brightness_contrast", "Brightness/Contrast"),
    ("levels", "Levels"),
    ("curves", "Curves"),
    ("exposure", "Exposure"),
    ("gamma", "Gamma"),
    ("hsl", "Hue/Saturation"),
    ("vibrance", "Vibrance"),
    ("color_balance", "Color Balance"),
    ("white_balance", "White Balance"),
    ("greyscale", "Black & White"),
    ("channel_mixer", "Channel Mixer"),
    ("invert", "Invert"),
    ("posterize", "Posterize"),
    ("threshold", "Threshold"),
];

/// The least time between two redraws of the thumbnails while the document keeps changing (seconds).
const THUMB_PAUSE: f64 = 0.3;

fn blend_label(b: BlendMode) -> &'static str {
    BLEND_NAMES.iter().find(|(m, _)| *m == b).map_or("Normal", |(_, n)| n)
}

/// One row of the tree as the source gives it.
#[derive(Clone, Debug)]
struct RowData {
    key: u64,
    text: String,
    visible: bool,
    group: bool,
    children: bool,
    icon: Option<ImageId>,
}

/// The tree's rows: each stack top first, as a snapshot of the document.
#[derive(Clone, Debug, Default)]
struct LayerRows {
    stacks: HashMap<Option<u64>, Vec<RowData>>,
    parents: HashMap<u64, Option<u64>>,
}

impl RowSource for LayerRows {
    fn count(&mut self, parent: Option<u64>) -> usize {
        self.stacks.get(&parent).map_or(0, Vec::len)
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let Some(r) = self.stacks.get(&parent).and_then(|s| s.get(index)) else { return };
        row.key = r.key;
        row.cell(&r.text);
        row.check = Some(r.visible);
        row.icon = r.icon;
        row.has_children = r.children;
        row.movable = true;
        row.holds_rows = r.group;
    }

    fn key(&mut self, parent: Option<u64>, index: usize) -> u64 {
        self.stacks.get(&parent).and_then(|s| s.get(index)).map_or(index as u64, |r| r.key)
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        self.parents.get(&key).copied().flatten()
    }

    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        self.stacks.get(&parent)?.iter().position(|r| r.key == key)
    }
}

/// A layer's name with markers for what the row does not show otherwise.
fn row_text(l: &Layer) -> String {
    let mut t = l.name.clone();
    let mut marks = Vec::new();
    match &l.content {
        Content::Adjustment(s) => marks.push(format!("adjustment: {}", s.name())),
        Content::Text(_) => marks.push("text".to_string()),
        Content::Group { pass_through: true, .. } => marks.push("pass through".to_string()),
        _ => {}
    }
    if l.clip {
        marks.push("clipped".into());
    }
    if let Some(m) = &l.mask {
        marks.push(if m.enabled { "mask" } else { "mask off" }.into());
    }
    if l.locked {
        marks.push("locked".into());
    }
    if l.blend != BlendMode::Normal {
        marks.push(blend_label(l.blend).to_lowercase());
    }
    if l.opacity < 1.0 {
        marks.push(format!("{}%", (l.opacity * 100.0).round()));
    }
    if !marks.is_empty() {
        t += &format!("  ({})", marks.join(", "));
    }
    t
}

/// The layers panel's widgets and what it shows.
pub(super) struct LayersPanel {
    pub tree: WidgetId,
    pub blend: WidgetId,
    pub blend_menu: WidgetId,
    blend_cmds: Vec<(CommandId, BlendMode)>,
    pub opacity: WidgetId,
    pub opacity_text: WidgetId,
    pub lock: WidgetId,
    pub clip: WidgetId,
    pub pass: WidgetId,
    /// New, Group, Mask, Adjustment, Delete.
    pub buttons: [WidgetId; 5],
    pub adjust_menu: WidgetId,
    /// Thumbnail images by layer, and spare ones (a `Ui` keeps its images).
    thumbs: HashMap<LayerId, ImageId>,
    spare: Vec<ImageId>,
    /// The document and its stamp the tree shows; the stamp the thumbnails were drawn at and when.
    shown: Option<(DocId, u64, u64)>,
    thumbs_at: Option<(DocId, u64, u64)>,
    thumbs_time: f64,
    /// The target layer last put in the tree's cursor, and the state of the controls shown.
    synced: Option<(DocId, Option<LayerId>)>,
    controls: Option<String>,
}

impl LayersPanel {
    /// The thumbnails are drawn again at the next frame.
    pub fn recolor(&mut self) {
        self.thumbs_at = None;
    }
}

/// The adjustment step a new adjustment layer starts with (its defaults).
pub(super) fn default_step(name: &str) -> Result<crate::imaging::batch::Step, ImagingError> {
    use crate::imaging::batch::{Sources, Step};
    let text = format!("{{\"{name}\": {{}}}}");
    Step::from_text(&text, &Default::default(), &mut Sources::default())
        .map_err(|e| ImagingError::invalid(format!("adjustment {name}: {e}")))
}

impl LayersPanel {
    /// Builds the panel inside its dock panel.
    pub(super) fn build(ui: &mut Ui, panel: WidgetId) -> Result<LayersPanel, UiError> {
        let col = ui.add_column(panel)?;
        ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_gap(col, 4.0)?;
        let row1 = ui.add_row(col)?;
        ui.set_size(row1, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(row1, 4.0)?;
        let blend = ui.add_button(row1, "Normal")?;
        ui.set_size(blend, Size::Fixed(96.0), Size::Fit)?;
        let opacity = ui.add_slider(row1, 0.0, 100.0, 100.0)?;
        ui.set_slider_step(opacity, Some(1.0))?;
        ui.set_size(opacity, Size::Fill(1.0), Size::Fit)?;
        let opacity_text = ui.add_text_input(row1, "100")?;
        ui.set_size(opacity_text, Size::Fixed(40.0), Size::Fit)?;
        ui.set_max_chars(opacity_text, Some(6))?;
        let row2 = ui.add_row(col)?;
        ui.set_size(row2, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(row2, 6.0)?;
        let lock = ui.add_checkbox(row2, "Lock", false)?;
        let clip = ui.add_checkbox(row2, "Clip", false)?;
        let pass = ui.add_checkbox(row2, "Pass through", false)?;
        let tree = ui.add_tree(col)?;
        ui.set_size(tree, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_selection_mode(tree, SelectionMode::Multi)?;
        ui.set_rows_move_anywhere(tree, true)?;
        ui.set_view_source(tree, Box::new(LayerRows::default()))?;
        let row3 = ui.add_row(col)?;
        ui.set_size(row3, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(row3, 2.0)?;
        let mut buttons = [WidgetId(0); 5];
        for (b, label) in buttons.iter_mut().zip(["New", "Group", "Mask", "Adjust", "Delete"]) {
            *b = ui.add_button(row3, label)?;
            ui.set_size(*b, Size::Fill(1.0), Size::Fit)?;
        }
        let blend_menu = ui.add_menu(col, "Blend Mode")?;
        let mut blend_cmds = Vec::new();
        for (m, label) in BLEND_NAMES {
            let item = ui.add_menu_item(blend_menu, label, None)?;
            let c = ui.menu_item_command(item).ok_or(UiError::WrongKind)?;
            ui.set_command_check(c, CommandCheck::Radio(3))?;
            blend_cmds.push((c, m));
        }
        let adjust_menu = ui.add_menu(col, "New Adjustment Layer")?;
        for (name, label) in ADJUSTMENTS {
            let c = match ui.command(&format!("layer.adjustment.{name}")) {
                Some(c) => c,
                None => ui.add_command(Some(&format!("layer.adjustment.{name}")))?,
            };
            ui.add_menu_item(adjust_menu, label, Some(c))?;
        }
        Ok(LayersPanel {
            tree,
            blend,
            blend_menu,
            blend_cmds,
            opacity,
            opacity_text,
            lock,
            clip,
            pass,
            buttons,
            adjust_menu,
            thumbs: HashMap::new(),
            spare: Vec::new(),
            shown: None,
            thumbs_at: None,
            thumbs_time: f64::NEG_INFINITY,
            synced: None,
            controls: None,
        })
    }

    /// Lets the next refresh draw the thumbnails whenever the document changed.
    pub(super) fn unthrottle(&mut self) {
        self.thumbs_time = f64::NEG_INFINITY;
    }

    /// The blend mode of one of the blend menu's commands.
    pub(super) fn blend_of(&self, c: CommandId) -> Option<BlendMode> {
        self.blend_cmds.iter().find(|(k, _)| *k == c).map(|(_, m)| *m)
    }

    fn owns(&self, w: WidgetId) -> bool {
        w == self.tree
            || w == self.blend
            || w == self.opacity
            || w == self.opacity_text
            || w == self.lock
            || w == self.clip
            || w == self.pass
            || self.buttons.contains(&w)
    }
}

/// A square thumbnail of `side` physical pixels of what a layer holds, placed as on the canvas (fitted in the
/// square), over a checkerboard where the canvas is: pixels and text as they are, a group as a folder, an
/// adjustment as a half-dark disc.
fn thumbnail(doc: &Document, l: &Layer, side: u32, map: Option<&Transform>) -> Surface {
    let n = side.max(4) as usize;
    let mut px = vec![0u8; n * n * 4];
    let (cw, ch) = (doc.width() as f64, doc.height() as f64);
    let k = (n as f64 / cw.max(ch)).min(f64::MAX);
    let (bw, bh) = ((cw * k).round().max(1.0) as usize, (ch * k).round().max(1.0) as usize);
    let (ox, oy) = ((n - bw.min(n)) / 2, (n - bh.min(n)) / 2);
    let put = |px: &mut [u8], x: usize, y: usize, c: [u8; 4]| {
        if x < n && y < n {
            px[(y * n + x) * 4..][..4].copy_from_slice(&c);
        }
    };
    match &l.content {
        Content::Group { .. } => {
            let (a, b) = (n / 8, n - n / 8);
            let tab = n / 3;
            for y in n / 4..b {
                for x in a..b {
                    let edge = y == n / 4 || y + 1 == b || x == a || x + 1 == b;
                    put(&mut px, x, y, if edge { [200, 170, 90, 255] } else { [150, 120, 60, 255] });
                }
            }
            for y in n / 6..n / 4 {
                for x in a..a + tab {
                    put(&mut px, x, y, [200, 170, 90, 255]);
                }
            }
        }
        Content::Adjustment(_) => {
            let r = n as f64 * 0.4;
            let c = n as f64 / 2.0;
            for y in 0..n {
                for x in 0..n {
                    let (dx, dy) = (x as f64 + 0.5 - c, y as f64 + 0.5 - c);
                    if dx * dx + dy * dy <= r * r {
                        let v = if dx < 0.0 { 30 } else { 225 };
                        put(&mut px, x, y, [v, v, v, 255]);
                    }
                }
            }
        }
        _ => {
            // the canvas's checkerboard
            let cell = (n / 4).max(1);
            for y in 0..bh.min(n) {
                for x in 0..bw.min(n) {
                    let v = if (x / cell + y / cell).is_multiple_of(2) { 230 } else { 190 };
                    put(&mut px, ox + x, oy + y, [v, v, v, 255]);
                }
            }
            if let Some((r, lx, ly)) = l.content.placed() {
                let (rw, rh) = (r.width() as i64, r.height() as i64);
                let mut line = vec![0u8; rw.max(1) as usize * 4];
                for y in 0..bh.min(n) {
                    let cy = ((y as f64 + 0.5) / k).floor() as i64 - ly as i64;
                    if cy < 0 || cy >= rh {
                        continue;
                    }
                    let rect = Rect { x: 0, y: cy as i32, w: rw as i32, h: 1 };
                    if r.read_rect(rect, PixelFormat::RGBA8, &mut line, rw as usize * 4).is_err() {
                        continue;
                    }
                    for x in 0..bw.min(n) {
                        let cx = ((x as f64 + 0.5) / k).floor() as i64 - lx as i64;
                        if cx < 0 || cx >= rw {
                            continue;
                        }
                        let s = &line[cx as usize * 4..][..4];
                        let a = s[3] as u32;
                        if a == 0 {
                            continue;
                        }
                        let i = ((oy + y) * n + ox + x) * 4;
                        for c in 0..3 {
                            let d = px[i + c] as u32;
                            px[i + c] = ((s[c] as u32 * a + d * (255 - a) + 127) / 255) as u8;
                        }
                    }
                }
            }
            if matches!(l.content, Content::Text(_)) {
                // a "T" in the corner
                let t = (n / 3).max(3);
                for x in 0..t {
                    put(&mut px, x, 0, [40, 90, 200, 255]);
                    put(&mut px, x, 1, [40, 90, 200, 255]);
                }
                for y in 0..t {
                    put(&mut px, t / 2, y, [40, 90, 200, 255]);
                    put(&mut px, t / 2 + 1, y, [40, 90, 200, 255]);
                }
            }
        }
    }
    if let Some(m) = map {
        m.map_rgba8(&mut px);
    }
    Surface::from_rgba(n as u32, n as u32, px).unwrap_or_else(|| Surface::new(1, 1))
}

impl App {
    /// Builds the tree's rows from the active document (top layers first), with their thumbnails.
    fn layer_rows(&self) -> LayerRows {
        let mut rows = LayerRows::default();
        let Some(d) = self.active.and_then(|a| self.doc(a)) else { return rows };
        fn walk(s: &[Layer], parent: Option<u64>, rows: &mut LayerRows, thumbs: &HashMap<LayerId, ImageId>) {
            let mut v = Vec::with_capacity(s.len());
            for l in s.iter().rev() {
                let key = l.id().get();
                rows.parents.insert(key, parent);
                let group = matches!(l.content, Content::Group { .. });
                v.push(RowData {
                    key,
                    text: row_text(l),
                    visible: l.visible,
                    group,
                    children: !l.children().is_empty(),
                    icon: thumbs.get(&l.id()).copied(),
                });
                if group {
                    walk(l.children(), Some(key), rows, thumbs);
                }
            }
            rows.stacks.insert(parent, v);
        }
        walk(d.hist.document().layers(), None, &mut rows, &self.panels.layers.thumbs);
        rows
    }

    /// Keeps the layers panel showing the active document: its rows when the document changed, its thumbnails
    /// (at most every [`THUMB_PAUSE`] while it keeps changing), the cursor on the tools' target layer and the
    /// controls showing that layer.
    pub(super) fn refresh_layers(&mut self) {
        // the history's state changes with every change (a layer added that draws nothing too), the stamp with
        // every change of pixels (made without the history too)
        let doc_stamp =
            self.active.and_then(|a| self.doc(a)).map(|d| (d.id, d.hist.state(), d.hist.document().stamp()));
        let thumbs_due = doc_stamp != self.panels.layers.thumbs_at
            && (self.time - self.panels.layers.thumbs_time >= THUMB_PAUSE
                || doc_stamp.map(|d| d.0) != self.panels.layers.thumbs_at.map(|d| d.0));
        if thumbs_due {
            self.draw_thumbnails();
            self.panels.layers.thumbs_at = doc_stamp;
            self.panels.layers.thumbs_time = self.time;
            self.panels.layers.shown = None;
        }
        if doc_stamp != self.panels.layers.shown {
            let rows = self.layer_rows();
            let tree = self.panels.layers.tree;
            let _ = self.ui.set_view_source(tree, Box::new(rows));
            self.panels.layers.shown = doc_stamp;
            self.panels.layers.controls = None;
            // keep the groups the target is in open
            if let Some(d) = self.active.and_then(|a| self.doc(a)) {
                if let Some(t) = d.tools.layer() {
                    let doc = d.hist.document();
                    let mut p = doc.location(t).and_then(|(g, _)| g);
                    let mut open = Vec::new();
                    while let Some(g) = p {
                        open.push(g);
                        p = doc.location(g).and_then(|(g, _)| g);
                    }
                    for g in open {
                        let _ = self.ui.set_expanded(tree, g.get(), true);
                    }
                }
            }
        }
        let target = self.active.and_then(|a| self.doc(a)).map(|d| (d.id, d.tools.layer()));
        if target != self.panels.layers.synced {
            let tree = self.panels.layers.tree;
            match target.and_then(|t| t.1) {
                Some(l) => {
                    let keep: Vec<u64> = self.ui.selection(tree).unwrap_or_default();
                    if !keep.contains(&l.get()) {
                        let _ = self.ui.set_selection(tree, &[l.get()]);
                    }
                    let _ = self.ui.set_view_cursor(tree, l.get());
                }
                None => {
                    let _ = self.ui.set_selection(tree, &[]);
                }
            }
            self.panels.layers.synced = target;
            self.panels.layers.controls = None;
        }
        self.refresh_layer_controls();
    }

    /// Draws the thumbnails of the active document's layers again (images reused).
    fn draw_thumbnails(&mut self) {
        let map = self.color_map();
        let side = (self.ui.theme().row.text_px * self.ui.scale()).round().max(8.0) as u32;
        let Some(d) = self.active.and_then(|a| self.docs.iter().find(|d| d.id == a)) else {
            let p = &mut self.panels.layers;
            p.spare.extend(p.thumbs.drain().map(|(_, i)| i));
            return;
        };
        let doc = d.hist.document();
        let ids = doc.ids();
        let p = &mut self.panels.layers;
        let gone: Vec<LayerId> = p.thumbs.keys().filter(|id| doc.layer(**id).is_none()).copied().collect();
        for id in gone {
            if let Some(i) = p.thumbs.remove(&id) {
                p.spare.push(i);
            }
        }
        for id in ids {
            let Some(l) = doc.layer(id) else { continue };
            let s = thumbnail(doc, l, side, map.as_deref());
            let img = match p.thumbs.get(&id) {
                Some(&i) => {
                    let _ = self.ui.update_image(i, &s);
                    i
                }
                None => match p.spare.pop() {
                    Some(i) => {
                        let _ = self.ui.update_image(i, &s);
                        i
                    }
                    None => match self.ui.register_image(&s) {
                        Ok(i) => i,
                        Err(_) => continue,
                    },
                },
            };
            p.thumbs.insert(id, img);
        }
    }

    /// The target layer of the active document.
    pub(super) fn target_layer(&self) -> Option<(DocId, LayerId)> {
        let d = self.active.and_then(|a| self.doc(a))?;
        let l = d.tools.layer()?;
        d.hist.document().layer(l).map(|_| (d.id, l))
    }

    /// The layers chosen in the panel (the selection, or the target layer alone), in drawing order.
    pub(super) fn chosen_layers(&mut self) -> Vec<LayerId> {
        let Some((id, target)) = self.target_layer() else { return Vec::new() };
        let sel: Vec<u64> = self.ui.selection(self.panels.layers.tree).unwrap_or_default();
        let Some(d) = self.doc(id) else { return Vec::new() };
        let doc = d.hist.document();
        let mut v: Vec<LayerId> = sel.into_iter().map(LayerId::from_u64).filter(|l| doc.layer(*l).is_some()).collect();
        if !v.contains(&target) {
            v = vec![target];
        }
        let order = doc.ids();
        v.sort_by_key(|l| order.iter().position(|o| o == l));
        v
    }

    /// Shows the target layer's blend mode, opacity, lock, clipping and pass-through, and enables what applies.
    fn refresh_layer_controls(&mut self) {
        let t = self.target_layer();
        let state = t.and_then(|(id, l)| self.doc(id)?.hist.document().layer(l)).map(|l| {
            let group = matches!(l.content, Content::Group { .. });
            let pass = matches!(l.content, Content::Group { pass_through: true, .. });
            (l.blend, l.opacity, l.locked, l.clip, group, pass)
        });
        let key = format!("{state:?}");
        if self.panels.layers.controls.as_deref() == Some(key.as_str()) {
            return;
        }
        let p = &self.panels.layers;
        let (blend, opacity, text, lock, clip, pass) = (p.blend, p.opacity, p.opacity_text, p.lock, p.clip, p.pass);
        let on = state.is_some();
        for w in [blend, opacity, text, lock, clip] {
            let _ = self.ui.set_enabled(w, on);
        }
        let _ = self.ui.set_enabled(pass, state.is_some_and(|s| s.4));
        let (b, o, l, c, _, pt) = state.unwrap_or((BlendMode::Normal, 1.0, false, false, false, false));
        let _ = self.ui.set_text(blend, blend_label(b));
        let _ = self.ui.set_value(opacity, (o * 100.0).round());
        if self.ui.focused() != Some(text) {
            let _ = self.ui.set_text(text, &format!("{}", (o * 100.0).round()));
        }
        let _ = self.ui.set_checked(lock, l);
        let _ = self.ui.set_checked(clip, c);
        let _ = self.ui.set_checked(pass, pt);
        for &(cmd, m) in &self.panels.layers.blend_cmds.clone() {
            let _ = self.ui.set_command_checked(cmd, m == b);
        }
        self.panels.layers.controls = Some(key);
    }

    /// An event for the layers panel's widgets: whether it was one.
    pub(super) fn layers_event(&mut self, e: &UiEvent) -> bool {
        if !self.panels.layers.owns(e.widget) {
            return false;
        }
        let p = &self.panels.layers;
        let (tree, blend, opacity, text) = (p.tree, p.blend, p.opacity, p.opacity_text);
        let (lock, clip, pass, buttons) = (p.lock, p.clip, p.pass, p.buttons);
        let r = match e.kind {
            UiEventKind::Changed if e.widget == tree => {
                if let Some(k) = self.ui.view_cursor(tree) {
                    let l = LayerId::from_u64(k);
                    if let Some(id) = self.active {
                        if let Some(d) = self.doc_mut(id) {
                            if d.tools.layer() != Some(l) && d.hist.document().layer(l).is_some() {
                                let (h, v) = (&mut d.hist, &mut d.view);
                                d.tools.finish(h, v);
                                d.tools.set_layer(Some(l));
                                self.panels.layers.synced = Some((id, Some(l)));
                                self.panels.layers.controls = None;
                            }
                        }
                    }
                }
                Ok(())
            }
            UiEventKind::Toggled { key } if e.widget == tree => {
                self.edit_layer(LayerId::from_u64(key), "layer visibility", |l| l.visible = !l.visible)
            }
            UiEventKind::Submitted if e.widget == tree => self.run_command("layer.properties").map(|_| ()),
            UiEventKind::RowMoved { key, index } if e.widget == tree => self.move_layer_row(key, None, index, false),
            UiEventKind::RowMovedTo { key, parent, index } if e.widget == tree => {
                self.move_layer_row(key, parent, index, true)
            }
            UiEventKind::Clicked if e.widget == blend => {
                let menu = self.panels.layers.blend_menu;
                self.open_menu_under(menu, blend);
                Ok(())
            }
            UiEventKind::Changed if e.widget == opacity => {
                let v = self.ui.value(opacity).unwrap_or(100.0);
                self.set_target_opacity(v / 100.0)
            }
            UiEventKind::Submitted if e.widget == text => {
                let t = self.ui.text(text).unwrap_or("").trim().trim_end_matches('%').to_string();
                self.panels.layers.controls = None;
                self.ui.clear_focus();
                match t.parse::<f32>() {
                    Ok(v) if v.is_finite() => self.set_target_opacity(v.clamp(0.0, 100.0) / 100.0),
                    _ => Err(ImagingError::invalid(format!("\"{t}\" is not a number"))),
                }
            }
            UiEventKind::Changed if e.widget == lock => {
                let on = self.ui.checked(lock).unwrap_or(false);
                self.edit_target("layer lock", move |l| l.locked = on)
            }
            UiEventKind::Changed if e.widget == clip => {
                let on = self.ui.checked(clip).unwrap_or(false);
                self.edit_target("clipping", move |l| l.clip = on)
            }
            UiEventKind::Changed if e.widget == pass => {
                let on = self.ui.checked(pass).unwrap_or(false);
                self.edit_target("pass through", move |l| l.pass_through = on)
            }
            UiEventKind::Clicked if buttons.contains(&e.widget) => {
                let i = buttons.iter().position(|&b| b == e.widget).unwrap_or(0);
                match i {
                    0 => self.run_command("layer.new").map(|_| ()),
                    1 => self.run_command("layer.group").map(|_| ()),
                    2 => self.run_command("layer.mask_add").map(|_| ()),
                    3 => {
                        let menu = self.panels.layers.adjust_menu;
                        self.open_menu_under(menu, buttons[3]);
                        Ok(())
                    }
                    _ => self.run_command("layer.delete").map(|_| ()),
                }
            }
            _ => Ok(()),
        };
        if let Err(err) = r {
            self.error("Layers", &err.message);
        }
        true
    }

    /// Opens a menu under a widget.
    pub(super) fn open_menu_under(&mut self, menu: WidgetId, under: WidgetId) {
        if let Some(r) = self.ui.rect(under) {
            let _ = self.ui.open_menu(menu, r.x, r.y + r.h);
        }
    }

    /// Changes a layer's settings of the active document through `f` as one step named `name` (nothing when
    /// they stay as they are).
    fn edit_layer(&mut self, l: LayerId, name: &str, f: impl FnOnce(&mut LayerSettings)) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let Some(layer) = d.hist.document().layer(l) else { return Ok(()) };
        let old = LayerSettings::of(layer);
        let mut s = old.clone();
        f(&mut s);
        if s != old {
            d.hist.apply_all(name, vec![Command::SetSettings { id: l, settings: s }])?;
        }
        d.dirty = true;
        Ok(())
    }

    /// Changes the target layer's settings through `f` as one step.
    pub(super) fn edit_target(&mut self, name: &str, f: impl FnOnce(&mut LayerSettings)) -> Result<(), ImagingError> {
        let Some((_, l)) = self.target_layer() else { return Ok(()) };
        self.edit_layer(l, name, f)
    }

    /// Replaces the target layer's mask (one step `name`).
    fn set_target_mask(
        &mut self,
        name: &str,
        f: impl FnOnce(Option<LayerMask>) -> Option<LayerMask>,
    ) -> Result<(), ImagingError> {
        let Some((id, l)) = self.target_layer() else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let old = d.hist.document().layer(l).and_then(|x| x.mask.clone());
        let new = f(old.clone());
        if new != old {
            d.hist.apply_all(name, vec![Command::SetMask { id: l, mask: new }])?;
        }
        d.dirty = true;
        Ok(())
    }

    /// Sets the target layer's opacity (0 to 1); changes in a row merge into one step.
    fn set_target_opacity(&mut self, v: f32) -> Result<(), ImagingError> {
        let Some((id, l)) = self.target_layer() else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, view) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, view);
        if d.hist.document().layer(l).is_some_and(|x| x.opacity == v) {
            return Ok(());
        }
        d.hist.begin_merging("layer opacity", &format!("opacity {}", l.get()));
        let mut st = LayerSettings::of(d.hist.document().layer(l).ok_or_else(|| ImagingError::invalid("no layer"))?);
        st.opacity = v;
        let r = d.hist.apply(Command::SetSettings { id: l, settings: st }).map(|_| ());
        let end = d.hist.end();
        d.dirty = true;
        r.and(end)
    }

    /// Sets the target layer's blend mode.
    pub(super) fn set_target_blend(&mut self, b: BlendMode) -> Result<(), ImagingError> {
        self.edit_target("blend mode", move |l| l.blend = b)
    }

    /// A row dragged in the tree: to `index` among its siblings (`to` false), or among the rows of `parent`.
    /// The tree counts top first; the document bottom first.
    fn move_layer_row(&mut self, key: u64, parent: Option<u64>, index: u32, to: bool) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let l = LayerId::from_u64(key);
        let doc = d.hist.document();
        let Some((p0, _)) = doc.location(l) else { return Ok(()) };
        let parent = if to { parent.map(LayerId::from_u64) } else { p0 };
        let count = match parent {
            None => doc.layers().len(),
            Some(g) => doc.layer(g).map_or(0, |g| g.children().len()),
        };
        // counted with the layer taken out (among its siblings), or among the other parent's rows
        let n = if to { count } else { count.saturating_sub(1) };
        let index = n.saturating_sub(index as usize);
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        d.hist.apply(Command::Move { id: l, parent, index })?;
        d.dirty = true;
        Ok(())
    }

    // ------------------------------------------------------------------ the layer commands

    /// Runs a `layer.*` command on the active document; false for a name it does not know.
    pub(super) fn layer_command(&mut self, name: &str) -> Result<bool, ImagingError> {
        if let Some(kind) = name.strip_prefix("layer.adjustment.") {
            if !ADJUSTMENTS.iter().any(|(n, _)| *n == kind) {
                return Ok(false);
            }
            let label = ADJUSTMENTS.iter().find(|(n, _)| *n == kind).map_or(kind, |(_, l)| l);
            self.new_adjustment_layer(kind, label)?;
            return Ok(true);
        }
        let Some(id) = self.active else { return Ok(LAYER_COMMANDS.iter().any(|c| c.0 == name)) };
        let target = self.target_layer().map(|t| t.1);
        match name {
            "layer.new" => {
                let depth = self.doc(id).map_or(Depth::U8, |d| d.hist.document().depth());
                let fmt = if depth == Depth::U16 { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
                let n = self.next_layer_name(id, "Layer");
                self.insert_above_target(Layer::pixels(&n, Raster::new(1, 1, fmt)?))?;
            }
            "layer.new_group" => {
                let n = self.next_layer_name(id, "Group");
                let mut g = Layer::group(&n);
                g.content = Content::Group { children: Vec::new(), pass_through: true };
                self.insert_above_target(g)?;
            }
            "layer.duplicate" => {
                let ls = self.chosen_layers();
                let Some(d) = self.doc_mut(id) else { return Ok(true) };
                let (h, v) = (&mut d.hist, &mut d.view);
                d.tools.finish(h, v);
                let cmds: Vec<Command> = ls.iter().map(|&l| Command::Duplicate(l)).collect();
                if !cmds.is_empty() {
                    let made = d.hist.apply_all("duplicate layer", cmds)?;
                    d.tools.set_layer(made.last().copied().flatten());
                }
                d.dirty = true;
            }
            "layer.delete" => {
                let ls = self.chosen_layers();
                let Some(d) = self.doc_mut(id) else { return Ok(true) };
                let (h, v) = (&mut d.hist, &mut d.view);
                d.tools.finish(h, v);
                let cmds: Vec<Command> = ls.iter().rev().map(|&l| Command::Remove(l)).collect();
                if !cmds.is_empty() {
                    d.hist.apply_all("remove layer", cmds)?;
                    d.tools.set_layer(None);
                }
                d.dirty = true;
            }
            "layer.group" => {
                let ls = self.chosen_layers();
                if ls.is_empty() {
                    return Ok(true);
                }
                let n = self.next_layer_name(id, "Group");
                self.with_history(id, |h| h.group_layers(&ls, &n).map(Some))?;
            }
            "layer.ungroup" => {
                let Some(t) = target else { return Ok(true) };
                let first = self.doc(id).and_then(|d| d.hist.document().layer(t)).and_then(|l| {
                    matches!(l.content, Content::Group { .. }).then(|| l.children().last().map(Layer::id))
                });
                let Some(first) = first else {
                    return Err(ImagingError::invalid("the target layer is not a group"));
                };
                self.with_history(id, |h| h.ungroup(t).map(|_| first))?;
            }
            "layer.merge_down" => {
                let Some(t) = target else { return Ok(true) };
                self.with_history(id, |h| h.merge_down(t).map(Some))?;
            }
            "layer.merge" => {
                let ls = self.chosen_layers();
                if ls.len() < 2 {
                    return Err(ImagingError::invalid("choose two layers or more to merge"));
                }
                let name = self.doc(id).and_then(|d| d.hist.document().layer(ls[ls.len() - 1])).map(|l| l.name.clone());
                let name = name.unwrap_or_else(|| "Merged".into());
                self.with_history(id, |h| h.merge(&ls, &name).map(Some))?;
            }
            "layer.merge_visible" => {
                self.with_history(id, |h| h.merge_visible().map(Some))?;
            }
            "layer.flatten" => {
                self.with_history(id, |h| h.flatten().map(Some))?;
            }
            "layer.lock" => {
                self.edit_target("layer lock", |l| l.locked = !l.locked)?;
            }
            "layer.clip" => {
                self.edit_target("clipping", |l| l.clip = !l.clip)?;
            }
            "layer.mask_add" => {
                let has_sel = self.doc(id).is_some_and(|d| d.hist.document().selection().is_some());
                self.add_mask(if has_sel { MaskFrom::Selection } else { MaskFrom::Reveal })?;
            }
            "layer.mask_reveal" => self.add_mask(MaskFrom::Reveal)?,
            "layer.mask_hide" => self.add_mask(MaskFrom::Hide)?,
            "layer.mask_selection" => self.add_mask(MaskFrom::Selection)?,
            "layer.mask_delete" => self.set_target_mask("delete mask", |_| None)?,
            "layer.mask_toggle" => self.set_target_mask("mask on or off", |m| {
                m.map(|mut m| {
                    m.enabled = !m.enabled;
                    m
                })
            })?,
            "layer.mask_apply" => self.apply_mask()?,
            "layer.rasterize" => {
                let Some(t) = target else { return Ok(true) };
                self.with_history(id, |h| h.rasterize(t).map(|_| Some(t)))?;
            }
            "layer.properties" | "layer.rename" => self.ask_layer_properties(name == "layer.rename")?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Runs a change on a document's history after finishing the tools' gesture; the layer it gives becomes the
    /// target.
    fn with_history(
        &mut self,
        id: DocId,
        f: impl FnOnce(&mut crate::imaging::doc::History) -> Result<Option<LayerId>, ImagingError>,
    ) -> Result<(), ImagingError> {
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let made = f(&mut d.hist)?;
        if made.is_some() {
            d.tools.set_layer(made);
        }
        d.dirty = true;
        Ok(())
    }

    /// "Layer N": the first number no layer of the document is named with.
    fn next_layer_name(&self, id: DocId, base: &str) -> String {
        let Some(d) = self.doc(id) else { return format!("{base} 1") };
        let doc = d.hist.document();
        let names: std::collections::HashSet<String> =
            doc.ids().into_iter().filter_map(|l| doc.layer(l).map(|l| l.name.clone())).collect();
        (1..).map(|n| format!("{base} {n}")).find(|n| !names.contains(n)).unwrap_or_else(|| base.into())
    }

    /// Adds a layer right above the target layer (in its group), or at the top; it becomes the target.
    fn insert_above_target(&mut self, layer: Layer) -> Result<Option<LayerId>, ImagingError> {
        let Some(id) = self.active else { return Ok(None) };
        let target = self.target_layer().map(|t| t.1);
        let Some(d) = self.doc_mut(id) else { return Ok(None) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let doc = d.hist.document();
        let (parent, index) = match target.and_then(|t| doc.location(t)) {
            Some((p, i)) => (p, i + 1),
            None => (None, doc.layers().len()),
        };
        let made = d.hist.apply(Command::Insert { parent, index, layer })?;
        d.tools.set_layer(made);
        d.dirty = true;
        Ok(made)
    }

    /// Gives the target layer a mask.
    fn add_mask(&mut self, from: MaskFrom) -> Result<(), ImagingError> {
        let Some((id, l)) = self.target_layer() else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        match from {
            MaskFrom::Selection => {
                if d.hist.document().selection().is_none() {
                    return Err(ImagingError::invalid("nothing is selected"));
                }
                d.hist.selection_to_mask(l)?;
            }
            MaskFrom::Reveal | MaskFrom::Hide => {
                let mut r = Raster::new(1, 1, d.hist.document().mask_format())?;
                let reveal = from == MaskFrom::Reveal;
                if reveal {
                    r.fill([1.0; 4]);
                }
                let mut m = LayerMask::new(r, 0, 0);
                m.reveal_outside = reveal;
                d.hist.apply_all("add mask", vec![Command::SetMask { id: l, mask: Some(m) }])?;
            }
        }
        d.dirty = true;
        Ok(())
    }

    /// Multiplies the target pixel layer's mask into its alpha and removes the mask (one step).
    fn apply_mask(&mut self) -> Result<(), ImagingError> {
        let Some((id, l)) = self.target_layer() else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let layer = d.hist.document().layer(l).ok_or_else(|| ImagingError::invalid("no target layer"))?;
        let Some(m) = layer.mask.clone() else { return Err(ImagingError::invalid("the layer has no mask")) };
        let Content::Pixels { raster, x, y } = &layer.content else {
            return Err(ImagingError::invalid("only a pixel layer's mask can be applied"));
        };
        let cmds = if m.enabled {
            let baked = crate::imaging::doc::bake_mask(raster, *x, *y, &m)?;
            vec![Command::SetPixels { id: l, raster: baked }, Command::SetMask { id: l, mask: None }]
        } else {
            vec![Command::SetMask { id: l, mask: None }]
        };
        d.hist.apply_all("apply mask", cmds)?;
        d.dirty = true;
        Ok(())
    }
}

/// Where a new mask comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskFrom {
    Reveal,
    Hide,
    Selection,
}

/// The app's layer commands and their default shortcuts (`primary` is Cmd on the Mac, Ctrl elsewhere).
pub(super) const LAYER_COMMANDS: &[(&str, &str)] = &[
    ("layer.new", "primary+shift+n"),
    ("layer.new_group", ""),
    ("layer.duplicate", "primary+j"),
    ("layer.delete", ""),
    ("layer.group", "primary+g"),
    ("layer.ungroup", "primary+shift+g"),
    ("layer.merge_down", "primary+e"),
    ("layer.merge", ""),
    ("layer.merge_visible", ""),
    ("layer.flatten", ""),
    ("layer.lock", ""),
    ("layer.clip", "primary+alt+g"),
    ("layer.mask_add", ""),
    ("layer.mask_reveal", ""),
    ("layer.mask_hide", ""),
    ("layer.mask_selection", ""),
    ("layer.mask_delete", ""),
    ("layer.mask_toggle", ""),
    ("layer.mask_apply", ""),
    ("layer.rasterize", ""),
    ("layer.rename", ""),
    ("layer.properties", ""),
];
