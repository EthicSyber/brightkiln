//! The Image, Layer and Filter menus' commands (0.34): image size, canvas size, rotating and flipping, crop
//! to selection, depth, linear light and profiles; the adjustment and filter dialogs (`adjust.rs`).

use super::adjust::{ADJUST_SPECS, FILTER_SPECS};
use super::App;
use crate::imaging::batch::Anchor;
use crate::imaging::color::Profile;
use crate::imaging::doc::Resampling;
use crate::imaging::resample::Sampler;
use crate::imaging::{Depth, ImagingError, Orientation};
use crate::ui::{Size, UiError, UiEventKind, WidgetId};

/// The app's image commands and their default shortcuts (`primary` is Cmd on the Mac, Ctrl elsewhere).
pub(super) const IMAGE_COMMANDS: &[(&str, &str)] = &[
    ("image.size", "primary+alt+i"),
    ("image.canvas_size", "primary+alt+c"),
    ("image.rotate_cw", ""),
    ("image.rotate_ccw", ""),
    ("image.rotate_180", ""),
    ("image.rotate", ""),
    ("image.flip_horizontal", ""),
    ("image.flip_vertical", ""),
    ("image.crop_to_selection", ""),
    ("image.depth_8", ""),
    ("image.depth_16", ""),
    ("image.linear_light", ""),
    ("image.assign_none", ""),
    ("image.assign_srgb", ""),
    ("image.assign_display_p3", ""),
    ("image.assign_linear_srgb", ""),
    ("image.convert_srgb", ""),
    ("image.convert_display_p3", ""),
    ("image.convert_linear_srgb", ""),
];

/// Shortcuts of some adjustments (`adjust.<name>`).
pub(super) const ADJUST_SHORTCUTS: &[(&str, &str)] = &[
    ("adjust.levels", "primary+l"),
    ("adjust.curves", "primary+m"),
    ("adjust.hsl", "primary+u"),
    ("adjust.invert", "primary+i"),
];

/// The resampling methods the Image Size and Rotate dialogs offer.
const SAMPLERS: [(Sampler, &str); 6] = [
    (Sampler::Lanczos3, "Lanczos (sharpest)"),
    (Sampler::Mitchell, "Mitchell"),
    (Sampler::CatmullRom, "Catmull-Rom"),
    (Sampler::Bilinear, "Bilinear"),
    (Sampler::Box, "Box (shrinking)"),
    (Sampler::Nearest, "Nearest"),
];

/// The anchors the Canvas Size dialog offers.
const ANCHORS: [(Anchor, &str); 9] = [
    (Anchor::Centre, "Centre"),
    (Anchor::TopLeft, "Top left"),
    (Anchor::Top, "Top"),
    (Anchor::TopRight, "Top right"),
    (Anchor::Left, "Left"),
    (Anchor::Right, "Right"),
    (Anchor::BottomLeft, "Bottom left"),
    (Anchor::Bottom, "Bottom"),
    (Anchor::BottomRight, "Bottom right"),
];

/// Which geometry dialog is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GeomKind {
    ImageSize,
    CanvasSize,
    Rotate,
}

/// An open geometry dialog: its fields (width, height or the angle), the keep-proportions check box, the choice
/// button (sampler or anchor) and its choice.
pub(super) struct GeomDialog {
    pub kind: GeomKind,
    pub dialog: WidgetId,
    pub fields: Vec<WidgetId>,
    pub keep: Option<WidgetId>,
    pub choice: WidgetId,
    pub chosen: usize,
    /// The canvas size when it opened (for keeping proportions).
    size: (u32, u32),
}

impl App {
    /// Runs an `image.*`, `adjust.*` or `filter.*` command; false for a name it does not know.
    pub(super) fn image_command(&mut self, name: &str) -> Result<bool, ImagingError> {
        if let Some(n) = name.strip_prefix("adjust.").or_else(|| name.strip_prefix("filter.")) {
            let known = if name.starts_with("adjust.") { ADJUST_SPECS } else { FILTER_SPECS };
            if !known.iter().any(|s| s.name == n) {
                return Ok(false);
            }
            if self.active.is_some() {
                self.ask_filter(n)?;
            }
            return Ok(true);
        }
        if !IMAGE_COMMANDS.iter().any(|c| c.0 == name) {
            return Ok(false);
        }
        let Some(id) = self.active else { return Ok(true) };
        let profile = |n: &str| match n {
            "srgb" => Profile::srgb(),
            "display_p3" => Profile::display_p3(),
            _ => Profile::linear_srgb(),
        };
        match name {
            "image.size" => return self.ask_geometry(GeomKind::ImageSize).map(|_| true),
            "image.canvas_size" => return self.ask_geometry(GeomKind::CanvasSize).map(|_| true),
            "image.rotate" => return self.ask_geometry(GeomKind::Rotate).map(|_| true),
            _ => {}
        }
        let Some(d) = self.doc_mut(id) else { return Ok(true) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let hist = &mut d.hist;
        match name {
            "image.rotate_cw" => hist.orient(Orientation::Rotate90)?,
            "image.rotate_ccw" => hist.orient(Orientation::Rotate270)?,
            "image.rotate_180" => hist.orient(Orientation::Rotate180)?,
            "image.flip_horizontal" => hist.orient(Orientation::MirrorHorizontal)?,
            "image.flip_vertical" => hist.orient(Orientation::MirrorVertical)?,
            "image.crop_to_selection" => {
                if hist.document().selection().is_none() {
                    return Err(ImagingError::invalid("nothing is selected"));
                }
                hist.crop_to_selection(false)?
            }
            "image.depth_8" => hist.set_depth(Depth::U8)?,
            "image.depth_16" => hist.set_depth(Depth::U16)?,
            "image.linear_light" => {
                let on = !hist.document().linear_light();
                hist.set_linear_light(on)?
            }
            "image.assign_none" => hist.assign_profile(None)?,
            n if n.starts_with("image.assign_") => hist.assign_profile(Some(&profile(&n["image.assign_".len()..])))?,
            n if n.starts_with("image.convert_") => hist.convert_profile(&profile(&n["image.convert_".len()..]))?,
            _ => {}
        }
        d.dirty = true;
        d.fit = name.starts_with("image.rotate") || name == "image.crop_to_selection";
        Ok(true)
    }

    /// Keeps the Mode menu's marks: the depth and linear light of the active document.
    pub(super) fn refresh_image_marks(&mut self) {
        let (deep, linear) = match self.active.and_then(|a| self.doc(a)) {
            Some(d) => (d.hist.document().depth() == Depth::U16, d.hist.document().linear_light()),
            None => (false, false),
        };
        for (n, on) in [("image.depth_8", !deep), ("image.depth_16", deep), ("image.linear_light", linear)] {
            if let Some(c) = self.ui.command(n) {
                if self.ui.command_checked(c).ok() != Some(on) {
                    let _ = self.ui.set_command_checked(c, on);
                }
            }
        }
    }

    // ------------------------------------------------------------------ the geometry dialogs

    fn ask_geometry(&mut self, kind: GeomKind) -> Result<(), ImagingError> {
        let Some(id) = self.active else { return Ok(()) };
        let size = match self.doc_mut(id) {
            Some(d) => {
                let (h, v) = (&mut d.hist, &mut d.view);
                d.tools.finish(h, v);
                (d.hist.document().width(), d.hist.document().height())
            }
            None => return Ok(()),
        };
        if let Some(g) = self.geom_dialog.take() {
            let _ = self.ui.remove(g.dialog);
        }
        let g = self.make_geometry(kind, size).map_err(super::ui_err)?;
        self.modal_opening();
        self.ui.open_dialog(g.dialog).map_err(super::ui_err)?;
        let first = g.fields[0];
        self.geom_dialog = Some(g);
        let _ = self.ui.focus(first);
        let _ = self.ui.set_text_selection(first, 0, self.ui.text_len(first).unwrap_or(0));
        Ok(())
    }

    fn make_geometry(&mut self, kind: GeomKind, size: (u32, u32)) -> Result<GeomDialog, UiError> {
        let ui = &mut self.ui;
        let title = match kind {
            GeomKind::ImageSize => "Image Size",
            GeomKind::CanvasSize => "Canvas Size",
            GeomKind::Rotate => "Rotate Canvas",
        };
        let d = ui.add_dialog(title)?;
        let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
        let grid = ui.add_grid(body, &[Size::Fit, Size::Fixed(160.0)])?;
        ui.set_gap(grid, 6.0)?;
        let field = |ui: &mut crate::ui::Ui, label: &str, value: &str| -> Result<WidgetId, UiError> {
            ui.add_label(grid, label)?;
            let t = ui.add_text_input(grid, value)?;
            ui.set_max_chars(t, Some(12))?;
            Ok(t)
        };
        let (fields, keep, choice) = match kind {
            GeomKind::ImageSize | GeomKind::CanvasSize => {
                let w = field(ui, "Width (pixels)", &size.0.to_string())?;
                let h = field(ui, "Height (pixels)", &size.1.to_string())?;
                let keep = if kind == GeomKind::ImageSize {
                    Some(ui.add_checkbox(body, "Keep proportions", true)?)
                } else {
                    None
                };
                ui.add_label(grid, if kind == GeomKind::ImageSize { "Resampling" } else { "Anchor" })?;
                let first = if kind == GeomKind::ImageSize { SAMPLERS[0].1 } else { ANCHORS[0].1 };
                let c = ui.add_button(grid, first)?;
                (vec![w, h], keep, c)
            }
            GeomKind::Rotate => {
                let a = field(ui, "Angle (degrees, clockwise)", "0")?;
                ui.add_label(grid, "Resampling")?;
                let c = ui.add_button(grid, SAMPLERS[0].1)?;
                (vec![a], None, c)
            }
        };
        let ok = ui.add_dialog_button(d, "OK", 1)?;
        ui.add_dialog_button(d, "Cancel", 2)?;
        ui.set_dialog_default(d, Some(ok))?;
        ui.set_dialog_cancel(d, Some(2))?;
        Ok(GeomDialog { kind, dialog: d, fields, keep, choice, chosen: 0, size })
    }

    /// An event for the geometry dialog: whether it was one of its widgets'.
    pub(super) fn geometry_event(&mut self, e: &crate::ui::UiEvent) -> bool {
        let Some(g) = &self.geom_dialog else { return false };
        if e.widget == g.dialog {
            if let UiEventKind::DialogClosed { result } = e.kind {
                self.geometry_closed(result);
                return true;
            }
            return false;
        }
        if e.widget == g.choice && e.kind == UiEventKind::Clicked {
            let (choice, kind) = (g.choice, g.kind);
            let n = if kind == GeomKind::CanvasSize { ANCHORS.len() } else { SAMPLERS.len() };
            if let Some(g) = &mut self.geom_dialog {
                g.chosen = (g.chosen + 1) % n;
                let label = if kind == GeomKind::CanvasSize { ANCHORS[g.chosen].1 } else { SAMPLERS[g.chosen].1 };
                let _ = self.ui.set_text(choice, label);
            }
            return true;
        }
        // keeping proportions: a width typed sets the height, and the other way round
        if g.kind == GeomKind::ImageSize && e.kind == UiEventKind::Changed && g.fields.contains(&e.widget) {
            let keep = g.keep.and_then(|k| self.ui.checked(k)).unwrap_or(false);
            if keep {
                let (w0, h0) = (g.size.0 as f64, g.size.1 as f64);
                let i = usize::from(e.widget == g.fields[1]);
                let other = g.fields[1 - i];
                if let Ok(v) = self.ui.text(e.widget).unwrap_or("").trim().parse::<f64>() {
                    let o = if i == 0 { v * h0 / w0 } else { v * w0 / h0 };
                    let t = format!("{}", o.round().max(1.0) as u64);
                    if self.ui.text(other) != Some(t.as_str()) {
                        let _ = self.ui.set_text(other, &t);
                    }
                }
            }
            return true;
        }
        false
    }

    fn geometry_closed(&mut self, result: u32) {
        let Some(g) = self.geom_dialog.take() else { return };
        let texts: Vec<String> = g.fields.iter().map(|&f| self.ui.text(f).unwrap_or("").trim().to_string()).collect();
        let _ = self.ui.remove(g.dialog);
        if result != 1 {
            return;
        }
        let title = match g.kind {
            GeomKind::ImageSize => "Image Size",
            GeomKind::CanvasSize => "Canvas Size",
            GeomKind::Rotate => "Rotate Canvas",
        };
        let r = (|| -> Result<(), ImagingError> {
            let Some(id) = self.active else { return Ok(()) };
            let Some(d) = self.doc_mut(id) else { return Ok(()) };
            let whole = |t: &str| -> Result<u32, ImagingError> {
                match t.parse::<u32>() {
                    Ok(v) if (1..=65535).contains(&v) => Ok(v),
                    _ => Err(ImagingError::invalid("The width and height are whole numbers from 1 to 65535.")),
                }
            };
            match g.kind {
                GeomKind::ImageSize => {
                    let (w, h) = (whole(&texts[0])?, whole(&texts[1])?);
                    d.hist.image_size(w, h, &Resampling::with(SAMPLERS[g.chosen].0))?;
                }
                GeomKind::CanvasSize => {
                    let (w, h) = (whole(&texts[0])?, whole(&texts[1])?);
                    d.hist.canvas_size(w, h, ANCHORS[g.chosen].0, false)?;
                }
                GeomKind::Rotate => {
                    let a = texts[0]
                        .trim_end_matches('°')
                        .parse::<f64>()
                        .ok()
                        .filter(|a| a.is_finite())
                        .ok_or_else(|| ImagingError::invalid("The angle is a number of degrees."))?;
                    d.hist.rotate(a, &Resampling::with(SAMPLERS[g.chosen].0))?;
                }
            }
            d.dirty = true;
            d.fit = true;
            Ok(())
        })();
        self.refresh_commands();
        if let Err(e) = r {
            self.error(title, &e.message);
        }
    }

    /// A widget of the open dialog by name (see [`App::widget_named`]).
    pub(super) fn dialog_widget(&self, name: &str) -> Option<WidgetId> {
        if let Some((d, area, _)) = self.text_dialog {
            match name {
                "dialog" => return Some(d),
                "text" => return Some(area),
                _ => {}
            }
        }
        if let Some(g) = &self.geom_dialog {
            let i = match (g.kind, name) {
                (GeomKind::Rotate, "angle") => Some(0),
                (GeomKind::ImageSize | GeomKind::CanvasSize, "width") => Some(0),
                (GeomKind::ImageSize | GeomKind::CanvasSize, "height") => Some(1),
                _ => None,
            };
            match (i, name) {
                (Some(i), _) => return g.fields.get(i).copied(),
                (None, "keep") => return g.keep,
                (None, "choice") => return Some(g.choice),
                (None, "dialog") => return Some(g.dialog),
                _ => {}
            }
        }
        if let Some((d, widgets, preview, status)) = self.step_dialog_parts() {
            match name {
                "dialog" => return Some(d),
                "preview" => return preview,
                "status" => return Some(status),
                "graph" | "channel" => return self.step_graph_widget(name == "channel"),
                _ => {}
            }
            let (key, text) = match name.strip_suffix(".text") {
                Some(k) => (k, true),
                None => (name, false),
            };
            let i = self.step_dialog_fields().iter().position(|k| *k == key)?;
            let (main, field) = widgets.get(i).copied()?;
            return if text { field } else { Some(main) };
        }
        if let Some((d, _)) = self.panels.picking {
            if self.ui.dialogs().contains(&d) {
                return match name {
                    "dialog" => Some(d),
                    "picker" => self.ui.dialog_color_picker(d),
                    _ => None,
                };
            }
        }
        if let Some((d, field, _, _)) = self.panels.rename {
            if self.ui.dialogs().contains(&d) {
                return match name {
                    "dialog" => Some(d),
                    "name" => Some(field),
                    _ => None,
                };
            }
        }
        if let Some((d, f)) = self.new_dialog {
            if self.ui.dialogs().contains(&d) {
                let i = ["width", "height", "resolution", "16_bits", "transparent"].iter().position(|n| *n == name);
                return match (i, name) {
                    (Some(i), _) => Some(f[i]),
                    (None, "dialog") => Some(d),
                    _ => None,
                };
            }
        }
        None
    }
}
