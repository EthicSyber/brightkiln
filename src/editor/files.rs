//! New, open, save, save as, export, close and quit, with the questions they ask (0.34).

use super::{settings, ui_err, App, Closing, DialogUse, DocId, MAX_RECENT};
use crate::imaging::browse::FileDialogResult;
use crate::imaging::doc::{self, DocFormat, Document, Layer, LoadOptions, SaveFormat};
use crate::imaging::{Density, DensityUnit, Depth, ImagingError, OpenOptions, PixelFormat, Raster};
use crate::ui::{Size, UiError, WidgetId};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The unsaved question's answers.
const SAVE: u32 = 1;
const DISCARD: u32 = 2;
const CANCEL: u32 = 3;
/// The New dialog's.
const CREATE: u32 = 1;
/// The Text dialog's OK.
const TEXT_OK: u32 = 1;

/// How many warnings a message lists before "and N more".
const SHOWN_WARNINGS: usize = 8;

/// The name a file is shown by.
fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The name without its extension.
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// Warnings as message text: one per line, at most [`SHOWN_WARNINGS`].
fn warning_lines(head: &str, w: &[ImagingError]) -> String {
    let mut t = head.to_string();
    for e in w.iter().take(SHOWN_WARNINGS) {
        t.push('\n');
        t.push_str(&e.message);
    }
    if w.len() > SHOWN_WARNINGS {
        t.push_str(&format!("\n... and {} more", w.len() - SHOWN_WARNINGS));
    }
    t
}

/// A new document: `w` x `h` at 8 or 16 bits, `ppi` pixels per inch, a background layer white or transparent.
pub(super) fn new_document(w: u32, h: u32, bits: u32, ppi: u32, white: bool) -> Result<Document, ImagingError> {
    let (depth, pf) = if bits == 16 { (Depth::U16, PixelFormat::RGBA16) } else { (Depth::U8, PixelFormat::RGBA8) };
    let mut d = Document::new(w, h, depth)?;
    let mut meta = d.meta().clone();
    meta.density = Some(Density { x: ppi, y: ppi, unit: DensityUnit::Inch });
    d.set_meta(meta);
    let mut r = Raster::new(w, h, pf)?;
    if white {
        r.fill([1.0, 1.0, 1.0, 1.0]);
    }
    d.push(Layer::pixels("Background", r))?;
    Ok(d)
}

/// The layered format a document read in this format saves back in (an imported image: none).
fn save_format_of(f: DocFormat) -> Option<SaveFormat> {
    match f {
        DocFormat::BkImage => Some(SaveFormat::BkImage(Default::default())),
        DocFormat::OpenRaster => Some(SaveFormat::OpenRaster(Default::default())),
        DocFormat::Psd => Some(SaveFormat::Psd(Default::default())),
        _ => None,
    }
}

impl App {
    // ------------------------------------------------------------------ new

    /// Opens the New dialog (made the first time), its fields as last used.
    pub(super) fn ask_new(&mut self) -> Result<(), ImagingError> {
        let (d, f) = match self.new_dialog {
            Some(n) => n,
            None => {
                let n = self.make_new_dialog().map_err(ui_err)?;
                self.new_dialog = Some(n);
                n
            }
        };
        let s = &self.settings;
        let ui = &mut self.ui;
        ui.set_text(f[0], &s.new_size[0].to_string()).map_err(ui_err)?;
        ui.set_text(f[1], &s.new_size[1].to_string()).map_err(ui_err)?;
        ui.set_text(f[2], &s.new_ppi.to_string()).map_err(ui_err)?;
        ui.set_checked(f[3], s.new_bits == 16).map_err(ui_err)?;
        ui.set_checked(f[4], s.new_background == settings::NewBackground::Transparent).map_err(ui_err)?;
        self.modal_opening();
        self.ui.open_dialog(d).map_err(ui_err)?;
        let _ = self.ui.focus(f[0]);
        let _ = self.ui.set_text_selection(f[0], 0, self.ui.text_len(f[0]).unwrap_or(0));
        Ok(())
    }

    fn make_new_dialog(&mut self) -> Result<(WidgetId, [WidgetId; 5]), UiError> {
        let ui = &mut self.ui;
        let d = ui.add_dialog("New Image")?;
        let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
        let grid = ui.add_grid(body, &[Size::Fit, Size::Fixed(120.0)])?;
        ui.set_gap(grid, 6.0)?;
        let field = |ui: &mut crate::ui::Ui, label: &str| -> Result<WidgetId, UiError> {
            ui.add_label(grid, label)?;
            let t = ui.add_text_input(grid, "")?;
            ui.set_max_chars(t, Some(6))?;
            Ok(t)
        };
        let w = field(ui, "Width (pixels)")?;
        let h = field(ui, "Height (pixels)")?;
        let ppi = field(ui, "Resolution (ppi)")?;
        let deep = ui.add_checkbox(body, "16 bits per channel", false)?;
        let clear = ui.add_checkbox(body, "Transparent background", false)?;
        let ok = ui.add_dialog_button(d, "Create", CREATE)?;
        ui.add_dialog_button(d, "Cancel", 2)?;
        ui.set_dialog_default(d, Some(ok))?;
        ui.set_dialog_cancel(d, Some(2))?;
        Ok((d, [w, h, ppi, deep, clear]))
    }

    /// The New dialog closed with Create: a document of its values (kept for next time), or a message saying
    /// which value is wrong.
    fn create_new(&mut self) {
        let Some((_, f)) = self.new_dialog else { return };
        let num = |ui: &crate::ui::Ui, w: WidgetId| ui.text(w).and_then(|t| t.trim().parse::<u32>().ok());
        let (w, h, ppi) = (num(&self.ui, f[0]), num(&self.ui, f[1]), num(&self.ui, f[2]));
        let deep = self.ui.checked(f[3]).unwrap_or(false);
        let clear = self.ui.checked(f[4]).unwrap_or(false);
        let (Some(w), Some(h), Some(ppi)) = (w, h, ppi) else {
            self.error("New Image", "The width, height and resolution are whole numbers.");
            return;
        };
        if !(1..=65535).contains(&w) || !(1..=65535).contains(&h) || !(1..=65535).contains(&ppi) {
            self.error("New Image", "The width, height and resolution are 1 to 65535.");
            return;
        }
        let bits = if deep { 16 } else { 8 };
        match new_document(w, h, bits, ppi, !clear) {
            Ok(doc) => {
                let s = &mut self.settings;
                s.new_size = [w, h];
                s.new_ppi = ppi;
                s.new_bits = bits;
                s.new_background =
                    if clear { settings::NewBackground::Transparent } else { settings::NewBackground::White };
                self.untitled += 1;
                let name = format!("Untitled-{}", self.untitled);
                if let Err(e) = self.add_doc(doc, &name, None, None) {
                    self.error("New Image", &e.to_string());
                }
            }
            Err(e) => self.error("New Image", &e.message),
        }
    }

    // ------------------------------------------------------------------ open

    pub(super) fn ask_open(&mut self) -> Result<(), ImagingError> {
        if self.dialog.is_some() {
            return Ok(());
        }
        self.modal_opening();
        self.open_dialog.open(&mut self.ui).map_err(ui_err)?;
        self.dialog = Some(DialogUse::Open);
        Ok(())
    }

    /// Opens files as documents, each in a tab of its own (one already open is made active instead). A file that
    /// fails is dropped from the recent files, with a message.
    pub fn open_files(&mut self, paths: &[PathBuf]) {
        let lo =
            LoadOptions { open: OpenOptions { threads: self.threads, ..Default::default() }, ..Default::default() };
        let mut failed = Vec::new();
        for p in paths {
            let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            if let Some(id) = self.docs.iter().find(|d| d.path.as_deref() == Some(&p)).map(|d| d.id) {
                self.set_active(id);
                continue;
            }
            match doc::open(&p, &lo) {
                Ok(l) => {
                    let name = file_name(&p);
                    for w in &l.warnings {
                        self.notes.push(format!("{name}: {}", w.message));
                    }
                    let format = save_format_of(l.format);
                    let imported = format.is_none();
                    let path = (!imported).then(|| p.clone());
                    match self.add_doc(l.document, &name, path, format) {
                        Ok(id) => {
                            if imported {
                                if let Some(d) = self.doc_mut(id) {
                                    d.export = Some((p.clone(), None));
                                }
                            }
                            self.add_recent(&p);
                        }
                        Err(e) => failed.push((p, e)),
                    }
                }
                Err(e) => failed.push((p, e)),
            }
        }
        if failed.is_empty() {
            return;
        }
        let before = self.settings.recent.len();
        self.settings.recent.retain(|r| !failed.iter().any(|(p, _)| p == r));
        if self.settings.recent.len() != before {
            let _ = self.menus.set_recent(&mut self.ui, &self.settings.recent);
        }
        let mut text = String::new();
        for (p, e) in &failed {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("{}: {}", p.display(), e.message));
        }
        self.error("Could not open", &text);
    }

    fn add_recent(&mut self, p: &Path) {
        let r = &mut self.settings.recent;
        r.retain(|q| q != p);
        r.insert(0, p.to_path_buf());
        r.truncate(MAX_RECENT);
        let _ = self.menus.set_recent(&mut self.ui, &self.settings.recent);
    }

    // ------------------------------------------------------------------ save

    /// Ends the gesture under way on a document (a save takes the document as the history holds it).
    fn settle(&mut self, id: DocId) {
        if let Some(d) = self.doc_mut(id) {
            let (h, v) = (&mut d.hist, &mut d.view);
            d.tools.finish(h, v);
            d.dirty = true;
        }
    }

    /// Saves a document to its file in its format, or asks where (Save As) when it has none. False when it was
    /// not saved now (Save As opened, or the write failed with a message).
    pub fn save(&mut self, id: DocId) -> bool {
        self.settle(id);
        let Some(d) = self.doc(id) else { return false };
        match (d.path.clone(), d.format.clone()) {
            (Some(p), Some(f)) => self.write(id, &p, &f),
            _ => {
                if let Err(e) = self.save_as(id) {
                    self.error("Save", &e.to_string());
                }
                false
            }
        }
    }

    /// Writes a document to `path` in `format` (a layered format: the document then belongs to that file; an image
    /// format: an export). Gives whether it was written; failures and warnings open a message.
    pub fn save_to(&mut self, id: DocId, path: &Path, format: &SaveFormat) -> bool {
        self.settle(id);
        self.write(id, path, format)
    }

    fn write(&mut self, id: DocId, path: &Path, format: &SaveFormat) -> bool {
        let Some(d) = self.doc(id) else { return false };
        match format.write(d.hist.document(), path) {
            Ok(warnings) => {
                let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
                let name = file_name(&path);
                if format.keeps_layers() {
                    if let Some(d) = self.doc_mut(id) {
                        d.saved = d.hist.state();
                        d.path = Some(path.clone());
                        d.format = Some(format.clone());
                        d.name = name.clone();
                    }
                    self.add_recent(&path);
                } else {
                    let i = self.export_dialog.formats().iter().position(|f| f.same_format(format));
                    if let Some(d) = self.doc_mut(id) {
                        d.export = Some((path.clone(), i));
                    }
                }
                if !warnings.is_empty() {
                    let head = format!("{name} was saved, with what {} could not keep:", format.name());
                    self.error("Saved with warnings", &warning_lines(&head, &warnings));
                }
                self.refresh_commands();
                true
            }
            Err(e) => {
                self.error("Could not save", &format!("{}: {}", path.display(), e.message));
                false
            }
        }
    }

    /// Opens the save dialog for a document: its name and folder offered, its format chosen.
    pub(super) fn save_as(&mut self, id: DocId) -> Result<(), ImagingError> {
        if self.dialog.is_some() {
            return Ok(());
        }
        self.settle(id);
        let Some(d) = self.doc(id) else { return Ok(()) };
        let folder =
            d.path.as_ref().or(d.export.as_ref().map(|e| &e.0)).and_then(|p| p.parent()).map(Path::to_path_buf);
        let index = d.format.as_ref().and_then(|f| self.save_dialog.formats().iter().position(|g| g.same_format(f)));
        let index = index.unwrap_or(0);
        let ext = self.save_dialog.formats()[index].extension();
        let name = format!("{}.{ext}", stem(&d.name));
        self.modal_opening();
        self.save_dialog.set_format(&mut self.ui, index).map_err(ui_err)?;
        if let Some(n) = self.save_dialog.parts().name {
            self.ui.set_text(n, &name).map_err(ui_err)?;
        }
        self.save_dialog.open(&mut self.ui).map_err(ui_err)?;
        if let Some(f) = folder {
            let _ = self.save_dialog.go(&mut self.ui, f);
        }
        self.dialog = Some(DialogUse::SaveAs(id));
        Ok(())
    }

    /// Opens the export dialog for a document: the last export's (or the imported file's) folder, name and format.
    pub(super) fn export(&mut self, id: DocId) -> Result<(), ImagingError> {
        if self.dialog.is_some() {
            return Ok(());
        }
        self.settle(id);
        let Some(d) = self.doc(id) else { return Ok(()) };
        let formats = self.export_dialog.formats();
        let (folder, name, index) = match &d.export {
            Some((p, i)) => {
                let ext = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let by_ext = SaveFormat::for_extension(formats, &ext)
                    .and_then(|f| formats.iter().position(|g| g.same_format(f)));
                (p.parent().map(Path::to_path_buf), file_name(p), i.or(by_ext).unwrap_or(0))
            }
            None => {
                let folder = d.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
                (folder, format!("{}.{}", stem(&d.name), formats[0].extension()), 0)
            }
        };
        self.modal_opening();
        self.export_dialog.set_format(&mut self.ui, index).map_err(ui_err)?;
        if let Some(n) = self.export_dialog.parts().name {
            self.ui.set_text(n, &name).map_err(ui_err)?;
        }
        self.export_dialog.open(&mut self.ui).map_err(ui_err)?;
        if let Some(f) = folder {
            let _ = self.export_dialog.go(&mut self.ui, f);
        }
        self.dialog = Some(DialogUse::Export(id));
        Ok(())
    }

    /// A file dialog gave its answer.
    /// Answers the open file dialog as if the user had chosen `path` (scripts and tests): Open opens it; Save As
    /// and Export write the document in the dialog's format whose extension `path` has. False when no file dialog
    /// is open; an error (the dialog left open) when no format of the dialog has that extension.
    pub fn answer_file_dialog(&mut self, path: &Path) -> Result<bool, ImagingError> {
        let Some(u) = self.dialog else { return Ok(false) };
        let dlg = match u {
            DialogUse::Open => &mut self.open_dialog,
            DialogUse::SaveAs(_) => &mut self.save_dialog,
            DialogUse::Export(_) => &mut self.export_dialog,
        };
        if !dlg.is_open(&self.ui) {
            return Ok(false);
        }
        let r = match u {
            DialogUse::Open => FileDialogResult::Opened(vec![path.to_path_buf()]),
            _ => {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                let f = SaveFormat::for_extension(dlg.formats(), &ext)
                    .cloned()
                    .ok_or_else(|| ImagingError::invalid(format!("the dialog writes no \".{ext}\" files")))?;
                FileDialogResult::Saved { path: path.to_path_buf(), format: f }
            }
        };
        dlg.close(&mut self.ui);
        let places = dlg.user_places().clone();
        self.share_places(places);
        self.dialog = None;
        self.file_dialog_done(u, r);
        Ok(true)
    }

    pub(super) fn file_dialog_done(&mut self, u: DialogUse, r: FileDialogResult) {
        match (u, r) {
            (DialogUse::Open, FileDialogResult::Opened(paths)) => self.open_files(&paths),
            (DialogUse::SaveAs(id), FileDialogResult::Saved { path, format }) => {
                let ok = self.write(id, &path, &format);
                if self.save_then_close.take() == Some(id) {
                    if ok {
                        self.answered(id);
                    } else {
                        self.closing = None;
                    }
                }
            }
            (DialogUse::Export(id), FileDialogResult::Saved { path, format }) => {
                self.write(id, &path, &format);
            }
            // the save was cancelled: so is the close or quit
            (DialogUse::SaveAs(id), _) if self.save_then_close == Some(id) => {
                self.save_then_close = None;
                self.closing = None;
            }
            _ => {}
        }
        if let Some(id) = self.active {
            if self.ui.dialogs().is_empty() {
                if let Some(v) = self.doc(id).map(|d| d.viewport) {
                    let _ = self.ui.focus(v);
                }
            }
        }
    }

    // ------------------------------------------------------------------ close and quit

    /// Closes a document, asking first (Save, Don't Save, Cancel) when it is unsaved.
    pub fn close(&mut self, id: DocId) {
        if self.closing.is_some() || self.doc(id).is_none() {
            return;
        }
        self.closing = Some(Closing { queue: VecDeque::from([id]), quit: false });
        self.advance();
    }

    /// Quits: asks about each unsaved document in the order they were opened (Cancel stops quitting and closes
    /// nothing), then closes every document, writes the settings and turns [`App::is_done`] true.
    pub fn quit(&mut self) {
        if self.done {
            return;
        }
        if let Some(c) = &mut self.closing {
            if c.quit {
                return;
            }
        }
        if self.asking.is_some() || self.dialog.is_some() {
            return; // a question or a dialog is open: it is answered first
        }
        self.closing = Some(Closing { queue: self.docs.iter().map(|d| d.id).collect(), quit: true });
        self.advance();
    }

    /// Goes on closing: documents with nothing unsaved close (or, quitting, wait for the end); the first unsaved
    /// one is asked about.
    fn advance(&mut self) {
        loop {
            let Some(c) = &self.closing else { return };
            let quit = c.quit;
            let Some(&id) = c.queue.front() else {
                self.closing = None;
                if quit {
                    let ids = self.documents();
                    for id in ids {
                        self.close_now(id);
                    }
                    if let Err(e) = self.save_settings() {
                        self.notes.push(format!("settings: {e}"));
                    }
                    self.done = true;
                }
                return;
            };
            if self.doc(id).is_some_and(|d| d.modified()) {
                self.ask_unsaved(id);
                return;
            }
            if let Some(c) = &mut self.closing {
                c.queue.pop_front();
            }
            if !quit {
                self.close_now(id);
            }
        }
    }

    /// The document at the front of the queue was answered for: closed now (or at the end when quitting).
    fn answered(&mut self, id: DocId) {
        let Some(c) = &mut self.closing else { return };
        c.queue.pop_front();
        if !c.quit {
            self.close_now(id);
        }
        self.advance();
    }

    fn ask_unsaved(&mut self, id: DocId) {
        let Some(name) = self.doc(id).map(|d| d.name.clone()) else { return };
        self.set_active(id);
        let made = (|| -> Result<WidgetId, UiError> {
            let ui = &mut self.ui;
            let d = ui.add_dialog("Save changes?")?;
            let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
            ui.add_label(body, &format!("Save the changes to \"{name}\" before closing?"))?;
            ui.add_label(body, "Changes not saved are lost.")?;
            let save = ui.add_dialog_button(d, "Save", SAVE)?;
            ui.add_dialog_button(d, "Don't Save", DISCARD)?;
            ui.add_dialog_button(d, "Cancel", CANCEL)?;
            ui.set_dialog_default(d, Some(save))?;
            ui.set_dialog_cancel(d, Some(CANCEL))?;
            Ok(d)
        })();
        match made {
            Ok(d) => {
                self.modal_opening();
                if self.ui.open_dialog(d).is_ok() {
                    self.asking = Some((d, id));
                    return;
                }
                let _ = self.ui.remove(d);
                self.closing = None;
            }
            Err(e) => {
                self.closing = None;
                self.notes.push(format!("the unsaved question: {e}"));
            }
        }
    }

    // ------------------------------------------------------------------ text

    /// Opens the Text dialog for the text tool of a document: a text area holding `text` (a text layer's, or
    /// empty for a new one), wrapping, with OK and Cancel. OK gives the text to the tool ([`Tools::set_text`]).
    pub(super) fn ask_text(&mut self, id: DocId, text: &str) -> Result<(), UiError> {
        if let Some((d, ..)) = self.text_dialog.take() {
            let _ = self.ui.remove(d);
        }
        let ui = &mut self.ui;
        let d = ui.add_dialog("Text")?;
        let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
        let area = ui.add_text_area(body, text)?;
        ui.set_wrap(area, true)?;
        ui.set_size(area, Size::Fixed(360.0), Size::Fixed(140.0))?;
        ui.set_placeholder(area, "Type the text")?;
        ui.add_dialog_button(d, "OK", TEXT_OK)?;
        ui.add_dialog_button(d, "Cancel", 2)?;
        ui.set_dialog_cancel(d, Some(2))?;
        self.modal_opening();
        self.ui.open_dialog(d)?;
        let _ = self.ui.focus(area);
        let n = self.ui.text_len(area).unwrap_or(0);
        let _ = self.ui.set_text_selection(area, 0, n);
        self.text_dialog = Some((d, area, id));
        Ok(())
    }

    /// The Text dialog's OK: the text to the document's text tool.
    fn text_given(&mut self, area: WidgetId, id: DocId) {
        let text = self.ui.text(area).unwrap_or("").to_string();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
        match d.tools.set_text(&mut d.hist, &mut d.view, &text) {
            Ok(()) => d.dirty = true,
            Err(e) => self.error("Text", &e.message),
        }
    }

    /// One of the app's own dialogs closed.
    pub(super) fn dialog_closed(&mut self, w: WidgetId, result: u32) {
        if let Some((d, area, id)) = self.text_dialog.filter(|&(d, ..)| d == w) {
            self.text_dialog = None;
            if result == TEXT_OK {
                self.text_given(area, id);
            }
            let _ = self.ui.remove(d);
            if let Some(v) = self.active.and_then(|id| self.doc(id)).map(|d| d.viewport) {
                let _ = self.ui.focus(v);
            }
            return;
        }
        if let Some((d, id)) = self.asking.filter(|&(d, _)| d == w) {
            self.asking = None;
            let _ = self.ui.remove(d);
            match result {
                SAVE => {
                    self.settle(id);
                    let direct = self.doc(id).is_some_and(|d| d.path.is_some() && d.format.is_some());
                    if direct {
                        if self.save(id) {
                            self.answered(id);
                        } else {
                            self.closing = None;
                        }
                    } else {
                        self.save_then_close = Some(id);
                        if self.save_as(id).is_err() || self.dialog.is_none() {
                            self.save_then_close = None;
                            self.closing = None;
                        }
                    }
                }
                DISCARD => self.answered(id),
                _ => self.closing = None,
            }
            return;
        }
        if self.new_dialog.is_some_and(|(d, _)| d == w) && result == CREATE {
            self.create_new();
        }
        if self.ui.dialogs().is_empty() {
            if let Some(v) = self.active.and_then(|id| self.doc(id)).map(|d| d.viewport) {
                let _ = self.ui.focus(v);
            }
        }
    }
}
