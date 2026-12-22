//! The image editor app (0.34): documents in tabs over the canvas view, the tool controller, menus and
//! shortcuts, the file dialogs and the settings it keeps, all on a [`Ui`] with no window, so it builds in every
//! feature set and is driven the same way by a window, a script or a test.
//!
//! An [`App`] owns its [`Ui`]. Give it input with its pointer and key calls (the window's events, in the `Ui`'s
//! physical pixels), call [`App::frame`] once a frame (it handles the `Ui`'s events and the tools', and redraws the
//! views that changed), and draw it with [`App::draw`] (software) or read [`App::ui`] for another renderer. When
//! [`App::is_done`] turns true (Quit, once every unsaved document was answered for), its settings are written and
//! the program may end.
//!
//! The window is a menu bar, the options bar (the active tool's options) and the main dock: the toolbox
//! (`tools`) and the document area (`documents`). The document area is a dock of its own holding one panel per
//! document (`doc.1`, `doc.2`, ...), so documents are tabs that can be dragged into splits; each document has its
//! [`History`], [`View`] and [`Tools`].
//!
//! ```
//! use brightkiln::editor::{App, AppOptions};
//! use brightkiln::imaging::doc::Document;
//! use brightkiln::imaging::Depth;
//! use brightkiln::ui::Platform;
//!
//! let mut app = App::new(AppOptions { width: 800, height: 600, platform: Platform::Other, ..Default::default() })
//!     .unwrap();
//! let id = app.add_document(Document::new(64, 48, Depth::U8).unwrap(), "sketch").unwrap();
//! app.frame(0.0);
//! assert_eq!(app.active(), Some(id));
//! assert_eq!(app.title(id).as_deref(), Some("sketch"));
//! assert!(!app.is_modified(id));
//! app.run_command("file.close").unwrap(); // nothing to save: it closes at once
//! app.frame(0.1);
//! assert!(app.documents().is_empty());
//! ```

mod adjust;
mod canvas;
mod files;
mod image;
mod layers;
mod menus;
mod panels;
#[cfg(feature = "window")]
mod run;
mod script;
mod settings;
mod text_dialog;

#[cfg(feature = "window")]
pub use run::run;
pub use script::{run_script, ScriptOptions, ScriptReport, SCRIPT_HEADER};
use settings::MAX_RECENT;
pub use settings::{AppSettings, NewBackground};

use crate::actions::Mods;
use crate::imaging::browse::{
    BrowserOptions, FileDialog, FileDialogOptions, Place, Thumbnailer, ThumbnailerOptions, UserPlaces,
};
use crate::imaging::color::{Profile, Transform};
use crate::imaging::doc::tools::{Button, Device, Input, Sample, Tool, ToolEvent, ToolSettings, Tools};
use crate::imaging::doc::{Document, History, LayerId, RulerUnits, SaveFormat, View, ViewState};
use crate::imaging::{ErrorKind, ImagingError};
use crate::ui::{ColorMap, CommandId, ImageId, Platform, Scope, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId};
use crate::Surface;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How an [`App`] starts.
#[derive(Clone, Debug)]
pub struct AppOptions {
    /// The window's size in physical pixels (default 1280 x 800).
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// Physical pixels per logical pixel (default 1; 0.25 to 16).
    pub scale: f32,
    /// Whose conventions the shortcuts follow (default [`Platform::native`]: Cmd on the Mac, Ctrl elsewhere).
    pub platform: Platform,
    /// The settings folder: its four files are read now and written when the app quits (and the layout whenever
    /// the dock changes). `None` (the default): the defaults, and nothing is written.
    pub settings: Option<PathBuf>,
    /// Threads for the tools, views and files (0, the default: one per core). Results never depend on it.
    pub threads: usize,
    /// The places the file dialogs show (default `None`: the system's; a test or a sandboxed app gives its own).
    pub system_places: Option<Vec<Place>>,
    /// The thumbnails' disk cache folder (default `None`: thumbnails are kept in memory only).
    pub thumbnail_cache: Option<PathBuf>,
    /// The offset from UTC of the dialogs' dates, in seconds (default `None`: the system's time zone; a script run
    /// without one shows UTC, so that it draws the same everywhere).
    pub utc_offset: Option<i32>,
    /// A folder the file dialogs keep to and start in (default `None`: anywhere; see
    /// [`BrowserOptions::root`](crate::imaging::browse::BrowserOptions::root)): for an app working in one folder,
    /// and for tests and fuzzing, so that clicks never make or rename folders elsewhere.
    pub files_root: Option<PathBuf>,
}

impl Default for AppOptions {
    fn default() -> AppOptions {
        AppOptions {
            width: 1280,
            height: 800,
            scale: 1.0,
            platform: Platform::native(),
            settings: None,
            threads: 0,
            system_places: None,
            thumbnail_cache: None,
            utc_offset: None,
            files_root: None,
        }
    }
}

/// A document of an [`App`]: an id that is never reused while the app runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocId(u64);

impl DocId {
    /// The number (`doc.N` names its dock panel).
    pub fn get(self) -> u64 {
        self.0
    }
}

/// The app's own widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppParts {
    /// The menu bar.
    pub menu_bar: WidgetId,
    /// The options bar: the active tool's options.
    pub options_bar: WidgetId,
    /// The main dock (its arrangement is `layout.txt`).
    pub dock: WidgetId,
    /// The toolbox: the main dock's `tools` panel.
    pub toolbox: WidgetId,
    /// The document area: the main dock's `documents` panel.
    pub documents: WidgetId,
    /// The dock inside the document area holding a panel per document.
    pub document_dock: WidgetId,
}

/// One open document.
struct Doc {
    id: DocId,
    /// Its dock panel (a page of a stack of the document dock).
    panel: WidgetId,
    viewport: WidgetId,
    image: ImageId,
    hist: History,
    view: View,
    tools: Tools,
    /// The file it is saved to and its format (`None`: Save asks where; an imported image has none).
    path: Option<PathBuf>,
    format: Option<SaveFormat>,
    /// The file an imported image came from, or the last export (Export offers it).
    export: Option<(PathBuf, Option<usize>)>,
    /// The name shown (the file's name, or "Untitled-N").
    name: String,
    /// The history's state when last opened or saved.
    saved: u64,
    /// The title last given to the tab.
    shown_title: String,
    /// Its rulers.
    rulers: canvas::Rulers,
    /// A filter's preview shown instead of the document while its dialog is open (0.34).
    preview: Option<Document>,
    /// The view needs `update`, its picture needs showing, it has not been fitted yet.
    dirty: bool,
    show: bool,
    fit: bool,
}

impl Doc {
    fn modified(&self) -> bool {
        self.hist.state() != self.saved
    }

    fn title(&self) -> String {
        if self.modified() {
            format!("{} *", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// What the open file dialog is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogUse {
    Open,
    SaveAs(DocId),
    Export(DocId),
}

/// Closing documents, one question at a time.
struct Closing {
    /// The documents still to answer for, first first.
    queue: VecDeque<DocId>,
    /// Quitting: nothing closes until every unsaved document is answered for, then all close.
    quit: bool,
}

/// The image editor: see the [module documentation](self).
pub struct App {
    ui: Ui,
    parts: AppParts,
    threads: usize,
    settings_dir: Option<PathBuf>,
    settings: AppSettings,
    tool_settings: ToolSettings,
    display: Option<Profile>,
    /// `display` is the settings' own, which the monitor's does not replace.
    display_set: bool,
    /// Files dragged out of a file dialog, for the window to give to the system; whether that is going on.
    drag_out: Vec<PathBuf>,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    dragging_out: bool,
    /// The last map made from a document's profile to the screen's (their fingerprints, and it, none when the same).
    map_made: Option<(u64, u64, Option<Arc<Transform>>)>,
    docs: Vec<Doc>,
    active: Option<DocId>,
    next_doc: u64,
    untitled: u32,
    thumbs: Arc<Thumbnailer>,
    open_dialog: FileDialog,
    save_dialog: FileDialog,
    export_dialog: FileDialog,
    dialog: Option<DialogUse>,
    places: UserPlaces,
    /// The unsaved question open, for which document.
    asking: Option<(WidgetId, DocId)>,
    /// The New dialog and its fields (width, height, resolution, 16 bits, transparent).
    new_dialog: Option<(WidgetId, [WidgetId; 5])>,
    /// The text tool's Text dialog (made when first asked for), and what it is open for.
    text_dialog: Option<text_dialog::TextDialog>,
    text_session: Option<text_dialog::Session>,
    closing: Option<Closing>,
    /// A Save As opened to save a document being closed.
    save_then_close: Option<DocId>,
    done: bool,
    notes: Vec<String>,
    time: f64,
    last_frame: Option<f64>,
    /// The document the pointer is over and the buttons held on its canvas ([`Button::bit`]s).
    hover: Option<DocId>,
    held: Option<(DocId, u8)>,
    mods: Mods,
    menus: menus::Menus,
    /// Images of closed documents (viewport, rulers), for new ones (a `Ui` keeps its images).
    free_images: Vec<ImageId>,
    /// The toolbox's buttons and the tool they show pressed.
    toolbox: Vec<(Tool, WidgetId)>,
    shown_tool: Option<Tool>,
    /// The options bar.
    bar: canvas::Bar,
    /// The dock panels (0.34).
    panels: panels::Panels,
    /// The canvas point under the pointer (logical canvas pixels) and its document.
    pointer_canvas: Option<(DocId, (f64, f64))>,
    /// The adjustment or filter dialog open (0.34).
    step_dialog: Option<adjust::StepDialog>,
    /// The image size, canvas size or rotate dialog open.
    geom_dialog: Option<image::GeomDialog>,
}

fn ui_err(e: UiError) -> ImagingError {
    ImagingError::new(ErrorKind::Invalid, format!("the app's UI: {e}"))
}

fn button_of(b: i32) -> Option<Button> {
    match b {
        1 => Some(Button::Primary),
        2 => Some(Button::Middle),
        3 => Some(Button::Secondary),
        _ => None,
    }
}

/// The default arrangement: the toolbox along the left, the documents in the middle, the panels on the right.
const DEFAULT_LAYOUT: &str = "brightkiln dock 1
split horizontal
  1 tabs *tools
  9 tabs *documents
  4 split vertical
    1 tabs *navigator colors info
    2 tabs *layers history
";

impl App {
    /// Makes the app: its widgets, menus and shortcuts, the file dialogs (one thumbnailer shared by all), and the
    /// settings read from the settings folder (a missing or bad file gives the defaults, noted in
    /// [`App::take_notes`]).
    pub fn new(o: AppOptions) -> Result<App, ImagingError> {
        let mut ui = Ui::new(o.width, o.height);
        ui.set_scale(o.scale).map_err(ui_err)?;
        ui.set_platform(o.platform);
        let mut notes = Vec::new();
        let loaded = match &o.settings {
            Some(dir) => settings::load(dir),
            None => settings::Loaded::default(),
        };
        notes.extend(loaded.warnings);
        let settings = loaded.settings;

        let root = ui.root();
        let col = ui.add_column(root).map_err(ui_err)?;
        ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).map_err(ui_err)?;
        let menu_bar = ui.add_menu_bar(col).map_err(ui_err)?;
        ui.set_size(menu_bar, Size::Fill(1.0), Size::Fit).map_err(ui_err)?;
        let options_bar = ui.add_row(col).map_err(ui_err)?;
        ui.set_size(options_bar, Size::Fill(1.0), Size::Fit).map_err(ui_err)?;
        ui.set_gap(options_bar, 6.0).map_err(ui_err)?;
        let dock = ui.add_dock(col).map_err(ui_err)?;
        ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).map_err(ui_err)?;
        let toolbox = ui.add_dock_panel(dock, "tools", "Tools").map_err(ui_err)?;
        let documents = ui.add_dock_panel(dock, "documents", "Documents").map_err(ui_err)?;
        let document_dock = ui.add_dock(documents).map_err(ui_err)?;
        ui.set_size(document_dock, Size::Fill(1.0), Size::Fill(1.0)).map_err(ui_err)?;
        // the panels' commands first: their buttons and menus use them
        for &(name, _) in layers::LAYER_COMMANDS {
            if ui.command(name).is_none() {
                ui.add_command(Some(name)).map_err(ui_err)?;
            }
        }
        let panels = panels::Panels::build(&mut ui, dock).map_err(ui_err)?;
        ui.set_dock_layout_text(dock, DEFAULT_LAYOUT).map_err(|e| ImagingError::invalid(e.to_string()))?;
        if let Some(text) = &loaded.layout {
            let missing: Vec<&str> = panels::PANELS
                .iter()
                .map(|p| p.0)
                .chain(["tools", "documents"])
                .filter(|n| !text.split_whitespace().any(|w| w.trim_start_matches('*') == *n))
                .collect();
            if !missing.is_empty() {
                notes.push(format!(
                    "{}: no place for {}; the default layout is used",
                    settings::LAYOUT,
                    missing.join(", ")
                ));
            } else if let Err(e) = ui.set_dock_layout_text(dock, text) {
                notes.push(format!("{}: {e}; the default layout is used", settings::LAYOUT));
                let _ = ui.set_dock_layout_text(dock, DEFAULT_LAYOUT);
            }
        }
        let parts = AppParts { menu_bar, options_bar, dock, toolbox, documents, document_dock };

        // The tools' commands, their shortcuts while the focus is in the document area.
        Tools::install(&mut ui, Scope::Widget(documents)).map_err(ui_err)?;
        let menus = menus::Menus::new(&mut ui, menu_bar).map_err(ui_err)?;

        let mut tool_settings = ToolSettings::default();
        tool_settings.options.general.snap = true;
        if !settings.tools.is_empty() {
            match ToolSettings::from_text(&settings.tools) {
                Ok(t) => tool_settings = t,
                Err(e) => notes.push(format!("{}: tools: {e}; their defaults are used", settings::SETTINGS)),
            }
        }
        let display = match &settings.display_profile {
            None => None,
            Some(p) => match std::fs::read(p)
                .map_err(|e| e.to_string())
                .and_then(|b| Profile::parse(&b).map_err(|e| e.to_string()))
            {
                Ok(prof) => Some(prof),
                Err(e) => {
                    notes.push(format!("display profile {}: {e}; sRGB is shown", p.display()));
                    None
                }
            },
        };

        let thumbs = Arc::new(Thumbnailer::new(ThumbnailerOptions {
            threads: 2,
            disk: o.thumbnail_cache.clone(),
            ..Default::default()
        })?);
        let places = loaded.places.unwrap_or_default();
        let browser = BrowserOptions {
            places: places.clone(),
            system_places: o.system_places.clone(),
            thumbnailer: Some(thumbs.clone()),
            utc_offset: o.utc_offset,
            root: o.files_root.clone(),
            ..Default::default()
        };
        let all = SaveFormat::all();
        let open_dialog =
            FileDialog::new(&mut ui, FileDialogOptions { browser: browser.clone(), ..FileDialogOptions::open() })
                .map_err(ui_err)?;
        let mut so = FileDialogOptions::save("Untitled");
        so.title = Some("Save As".into());
        so.browser = browser.clone();
        so.formats = all.iter().filter(|f| f.keeps_layers()).cloned().collect();
        let save_dialog = FileDialog::new(&mut ui, so).map_err(ui_err)?;
        let mut eo = FileDialogOptions::save("Untitled");
        eo.title = Some("Export".into());
        eo.browser = browser;
        eo.formats = all.into_iter().filter(|f| !f.keeps_layers()).collect();
        let export_dialog = FileDialog::new(&mut ui, eo).map_err(ui_err)?;

        let mut app = App {
            ui,
            parts,
            threads: o.threads,
            settings_dir: o.settings,
            settings,
            tool_settings,
            display_set: display.is_some(),
            display,
            drag_out: Vec::new(),
            dragging_out: false,
            map_made: None,
            docs: Vec::new(),
            active: None,
            next_doc: 1,
            untitled: 0,
            thumbs,
            open_dialog,
            save_dialog,
            export_dialog,
            dialog: None,
            places,
            asking: None,
            new_dialog: None,
            text_dialog: None,
            text_session: None,
            closing: None,
            save_then_close: None,
            done: false,
            notes,
            time: 0.0,
            last_frame: None,
            hover: None,
            held: None,
            mods: Mods::NONE,
            menus,
            free_images: Vec::new(),
            toolbox: Vec::new(),
            shown_tool: None,
            bar: canvas::Bar { kind: canvas::BarKind::Empty, fields: Vec::new(), snap: None },
            panels,
            pointer_canvas: None,
            step_dialog: None,
            geom_dialog: None,
        };
        app.build_toolbox().map_err(ui_err)?;
        let (rulers, units, snap) =
            (app.settings.rulers, app.settings.ruler_units, app.tool_settings.options.general.snap);
        app.set_rulers(rulers);
        app.set_units(units);
        app.set_snapping(snap);
        if let Some(state) = &loaded.browser {
            for d in [&mut app.open_dialog, &mut app.save_dialog, &mut app.export_dialog] {
                if let Err(e) = d.set_state(&mut app.ui, state) {
                    app.notes.push(format!("{}: {e}", settings::BROWSER));
                    break;
                }
            }
        }
        app.menus.set_recent(&mut app.ui, &app.settings.recent).map_err(ui_err)?;
        app.refresh_commands();
        app.ui.layout();
        Ok(app)
    }

    // ------------------------------------------------------------------ reading

    /// The `Ui` (to draw it with another renderer, or to find widgets).
    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    /// The `Ui`, to change (a theme, say). Input given to it directly bypasses the canvas: use the app's calls.
    pub fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    /// The app's own widgets.
    pub fn parts(&self) -> AppParts {
        self.parts
    }

    /// The open documents, in the order they were opened.
    pub fn documents(&self) -> Vec<DocId> {
        self.docs.iter().map(|d| d.id).collect()
    }

    /// The active document: the one the tools, menus and shortcuts act on.
    pub fn active(&self) -> Option<DocId> {
        self.active
    }

    fn doc(&self, id: DocId) -> Option<&Doc> {
        self.docs.iter().find(|d| d.id == id)
    }

    fn doc_mut(&mut self, id: DocId) -> Option<&mut Doc> {
        self.docs.iter_mut().find(|d| d.id == id)
    }

    /// A document's history (its document is [`History::document`]).
    pub fn history(&self, id: DocId) -> Option<&History> {
        self.doc(id).map(|d| &d.hist)
    }

    /// A document's history, to change it from code (the view redraws at the next frame).
    pub fn history_mut(&mut self, id: DocId) -> Option<&mut History> {
        let d = self.doc_mut(id)?;
        d.dirty = true;
        Some(&mut d.hist)
    }

    /// A document's view.
    pub fn view(&self, id: DocId) -> Option<&View> {
        self.doc(id).map(|d| &d.view)
    }

    /// A document's tool controller.
    pub fn tools(&self, id: DocId) -> Option<&Tools> {
        self.doc(id).map(|d| &d.tools)
    }

    /// A document's dock panel and the viewport showing its canvas.
    pub fn document_widgets(&self, id: DocId) -> Option<(WidgetId, WidgetId)> {
        self.doc(id).map(|d| (d.panel, d.viewport))
    }

    /// The file a document is saved to (`None` for a new document or an imported image).
    pub fn path(&self, id: DocId) -> Option<&Path> {
        self.doc(id)?.path.as_deref()
    }

    /// The name shown on its tab (the file's name, or "Untitled-N"; " *" after it while it is unsaved).
    pub fn title(&self, id: DocId) -> Option<String> {
        self.doc(id).map(Doc::title)
    }

    /// Whether the document changed since it was opened or last saved (its history's
    /// [`state`](History::state) is not the saved one).
    pub fn is_modified(&self, id: DocId) -> bool {
        self.doc(id).is_some_and(Doc::modified)
    }

    /// The recent files, newest first (at most 10).
    pub fn recent_files(&self) -> &[PathBuf] {
        &self.settings.recent
    }

    /// The settings as they stand (what `settings.txt` gets).
    pub fn settings(&self) -> AppSettings {
        let mut s = self.settings.clone();
        if let Some(d) = self.active.and_then(|id| self.doc(id)) {
            s.tool = d.tools.tool().name().to_string();
            s.foreground = d.tools.foreground();
            s.background = d.tools.background();
            s.tools = d.tools.settings().to_text();
        } else {
            s.tools = self.tool_settings.to_text();
        }
        s
    }

    /// Takes the notes gathered since the last call: settings files missing or bad, warnings found while opening
    /// documents, settings that could not be written.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Whether the app has finished quitting (every unsaved document answered for, the settings written).
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// The window size to open with next time (logical pixels), from the settings.
    pub fn window_size(&self) -> [u32; 2] {
        self.settings.window
    }

    /// The profile the screen shows the window's pixels in (0.36): canvases, thumbnails, colour pickers and swatches
    /// are drawn through it from now on (`None`: as they are). A profile named in the settings (`display_profile`)
    /// stays in its place. `editor::run` gives the window's own
    /// (`Display::pixel_profile`) at the start and whenever it changes; an app with
    /// its own window does the same.
    pub fn set_monitor_profile(&mut self, p: Option<Profile>) {
        let print = |p: &Option<Profile>| p.as_ref().map(Profile::fingerprint);
        if self.display_set || print(&p) == print(&self.display) {
            return;
        }
        self.display = p;
        for d in &mut self.docs {
            d.view.set_display_profile(self.display.clone());
            d.dirty = true;
        }
        // thumbnails are sRGB
        let map = self.map_from(Some(Profile::srgb())).map(|t| t as Arc<dyn ColorMap>);
        for d in [&mut self.open_dialog, &mut self.save_dialog, &mut self.export_dialog] {
            d.set_display(&mut self.ui, map.clone());
        }
        let picker = self.picker_open();
        let map = self.color_map().map(|t| t as Arc<dyn ColorMap>);
        if let Some(p) = picker {
            let _ = self.ui.set_color_picker_display(p, map);
        }
        self.panels.recolor();
    }

    /// The map from a profile to the screen's: `None` when there is nothing to change, or no way to.
    fn map_from(&mut self, from: Option<Profile>) -> Option<Arc<Transform>> {
        let (from, to) = (from?, self.display.as_ref()?);
        let key = (from.fingerprint(), to.fingerprint());
        if let Some((a, b, t)) = &self.map_made {
            if (*a, *b) == key {
                return t.clone();
            }
        }
        let t = Transform::new(&from, to).ok().filter(|t| !t.is_identity()).map(Arc::new);
        self.map_made = Some((key.0, key.1, t.clone()));
        t
    }

    /// The map from the active document's colours (sRGB without one) to the screen's.
    fn color_map(&mut self) -> Option<Arc<Transform>> {
        self.display.as_ref()?;
        let from = match self.active.and_then(|a| self.doc(a)) {
            Some(d) => d.hist.document().profile().ok(),
            None => Some(Profile::srgb()),
        };
        self.map_from(from)
    }

    /// The colour picker of the dialog open, for a colour of the panel or of the text.
    fn picker_open(&self) -> Option<WidgetId> {
        let d = self.panels.picking.map(|p| p.0).or_else(|| self.text_picking())?;
        self.ui.dialog_color_picker(d)
    }

    /// Shows a colour dialog just opened through the screen's profile.
    fn show_picker(&mut self, dialog: WidgetId) {
        let map = self.color_map().map(|t| t as Arc<dyn ColorMap>);
        if let Some(p) = self.ui.dialog_color_picker(dialog) {
            let _ = self.ui.set_color_picker_display(p, map);
        }
    }

    /// A note for [`App::take_notes`].
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub(crate) fn note(&mut self, text: String) {
        self.notes.push(text);
    }

    /// The files and folders the user has begun to drag out of a file dialog since last asked (0.36; mostly none), for
    /// the window to give to the system while the button is held
    /// (`Display::drag_files`), as `editor::run` does.
    pub fn take_drag(&mut self) -> Vec<PathBuf> {
        self.dragging_out |= !self.drag_out.is_empty();
        std::mem::take(&mut self.drag_out)
    }

    /// The thumbnailer the file dialogs share.
    pub fn thumbnailer(&self) -> &Arc<Thumbnailer> {
        &self.thumbs
    }

    /// The file dialogs: open, save as (`.bkimage`, OpenRaster, PSD) and export (flattened images).
    pub fn file_dialogs(&self) -> [&FileDialog; 3] {
        [&self.open_dialog, &self.save_dialog, &self.export_dialog]
    }

    /// The unsaved question open, if any: its dialog and the document it asks about. Its buttons answer 1 (Save),
    /// 2 (Don't Save) and 3 (Cancel, also Escape).
    pub fn question(&self) -> Option<(WidgetId, DocId)> {
        self.asking
    }

    /// The New dialog, if it was made, with its fields: width, height, resolution, the 16-bit check box and the
    /// transparent check box. Its buttons answer 1 (Create) and 2 (Cancel).
    pub fn new_dialog(&self) -> Option<(WidgetId, [WidgetId; 5])> {
        self.new_dialog
    }

    // ------------------------------------------------------------------ documents

    /// Adds a document as a new tab, active, its view fitted at the next frame; `name` is shown on its tab. It has
    /// no file: Save asks where.
    pub fn add_document(&mut self, doc: Document, name: &str) -> Result<DocId, ImagingError> {
        self.add_doc(doc, name, None, None)
    }

    fn add_doc(
        &mut self,
        doc: Document,
        name: &str,
        path: Option<PathBuf>,
        format: Option<SaveFormat>,
    ) -> Result<DocId, ImagingError> {
        let id = DocId(self.next_doc);
        let ui = &mut self.ui;
        let free = &mut self.free_images;
        let panel = ui.add_dock_panel(self.parts.document_dock, &format!("doc.{}", id.0), name).map_err(ui_err)?;
        let units = self.settings.ruler_units;
        let made = (|| -> Result<(WidgetId, canvas::Rulers, ImageId), UiError> {
            ui.set_tab_closable(panel, true)?;
            let mut images = [ImageId(0); 3];
            for i in &mut images {
                *i = match free.pop() {
                    Some(i) => i,
                    None => ui.register_image(&Surface::new(1, 1))?,
                };
            }
            let (viewport, rulers) = canvas::build_panel(ui, panel, images, units)?;
            Ok((viewport, rulers, images[2]))
        })();
        let (viewport, rulers, image) = match made {
            Ok(v) => v,
            Err(e) => {
                let _ = ui.remove(panel);
                return Err(ui_err(e));
            }
        };
        if !self.settings.rulers {
            let _ = self.ui.set_visible(rulers.top, false);
            let _ = self.ui.set_visible(rulers.v.0, false);
        }
        self.next_doc += 1;
        let mut hist = History::new(doc, Default::default());
        hist.set_threads(self.threads);
        let mut view = View::new(0, 0, self.ui.scale() as f64)?;
        view.set_cache(hist.render_cache().clone());
        view.set_threads(self.threads);
        view.set_display_profile(self.display.clone());
        let mut tools = Tools::new();
        tools.set_platform(self.ui.platform());
        self.carry_tools(&mut tools);
        let saved = hist.state();
        self.docs.push(Doc {
            id,
            panel,
            viewport,
            image,
            hist,
            view,
            tools,
            path,
            format,
            export: None,
            name: name.to_string(),
            saved,
            shown_title: name.to_string(),
            rulers,
            preview: None,
            dirty: true,
            show: true,
            fit: true,
        });
        self.pick_layer(id);
        self.set_active(id);
        Ok(id)
    }

    /// Gives a new document's tools the active one's tool, settings and colours (or the settings read at start).
    fn carry_tools(&self, t: &mut Tools) {
        match self.active.and_then(|a| self.doc(a)) {
            Some(d) => {
                let _ = t.set_settings(d.tools.settings().clone());
                t.set_tool(d.tools.tool());
                let _ = t.set_foreground(d.tools.foreground());
                let _ = t.set_background(d.tools.background());
            }
            None => {
                let _ = t.set_settings(self.tool_settings.clone());
                t.set_tool(Tool::from_name(&self.settings.tool).unwrap_or(Tool::Brush));
                let _ = t.set_foreground(self.settings.foreground);
                let _ = t.set_background(self.settings.background);
            }
        }
    }

    /// Points the tools at the top layer when they have none (or theirs is gone).
    fn pick_layer(&mut self, id: DocId) {
        let Some(d) = self.doc_mut(id) else { return };
        let doc = d.hist.document();
        if d.tools.layer().is_some_and(|l| doc.layer(l).is_some()) {
            return;
        }
        let top: Option<LayerId> = doc.layers().last().map(|l| l.id());
        d.tools.set_layer(top);
    }

    /// Makes a document the active one: its tab chosen, its viewport focused, the tools' choices carried over
    /// from the document that was active.
    pub fn set_active(&mut self, id: DocId) {
        if self.doc(id).is_none() {
            return;
        }
        if self.active != Some(id) {
            if let Some(prev) = self.active.and_then(|a| self.doc_mut(a)) {
                let (tool, settings, fg, bg) = (
                    prev.tools.tool(),
                    prev.tools.settings().clone(),
                    prev.tools.foreground(),
                    prev.tools.background(),
                );
                let (h, v) = (&mut prev.hist, &mut prev.view);
                prev.tools.finish(h, v);
                if let Some(d) = self.doc_mut(id) {
                    let _ = d.tools.set_settings(settings);
                    d.tools.set_tool(tool);
                    let _ = d.tools.set_foreground(fg);
                    let _ = d.tools.set_background(bg);
                }
            }
            self.active = Some(id);
        }
        let (panel, viewport) = match self.doc(id) {
            Some(d) => (d.panel, d.viewport),
            None => return,
        };
        let _ = self.ui.select_tab(panel);
        if self.ui.dialogs().is_empty() {
            let _ = self.ui.focus(viewport);
        }
        self.refresh_commands();
    }

    /// Closes a document now, unsaved or not (no question).
    fn close_now(&mut self, id: DocId) {
        let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
        let mut d = self.docs.remove(i);
        d.view.cancel();
        let _ = self.ui.remove(d.panel);
        for i in [d.image, d.rulers.h.1, d.rulers.v.1] {
            let _ = self.ui.update_image(i, &Surface::new(1, 1));
            self.free_images.push(i);
        }
        if self.hover == Some(id) {
            self.hover = None;
        }
        if self.held.is_some_and(|(h, _)| h == id) {
            self.held = None;
        }
        if self.active == Some(id) {
            // keep the tools' choices for the next document
            self.tool_settings = d.tools.settings().clone();
            self.settings.tool = d.tools.tool().name().to_string();
            self.settings.foreground = d.tools.foreground();
            self.settings.background = d.tools.background();
            self.active = None;
            let next = self.shown_document().or_else(|| self.docs.last().map(|d| d.id));
            if let Some(n) = next {
                self.active = Some(n);
                let (panel, viewport) = (self.doc(n).map(|d| d.panel), self.doc(n).map(|d| d.viewport));
                if let (Some(p), Some(v)) = (panel, viewport) {
                    let _ = self.ui.select_tab(p);
                    if self.ui.dialogs().is_empty() {
                        let _ = self.ui.focus(v);
                    }
                }
            }
        }
        self.refresh_commands();
    }

    /// A document whose tab is chosen in a stack of the document dock (the first found).
    fn shown_document(&self) -> Option<DocId> {
        self.docs
            .iter()
            .find(|d| self.ui.parent(d.panel).and_then(|s| self.ui.selected_tab(s)) == Some(d.panel))
            .map(|d| d.id)
    }

    // ------------------------------------------------------------------ input

    /// The modifier keys held (for pointer input that comes without keys: key calls keep them up to date).
    pub fn set_modifiers(&mut self, mods: Mods) {
        self.mods = mods;
        self.ui.set_modifiers(mods);
    }

    /// The pointer moved to (x, y), physical pixels of the window. Returns whether the UI took it.
    pub fn pointer_moved(&mut self, x: i32, y: i32) -> bool {
        if self.step_graph_dragging() {
            self.ui.pointer_moved(x, y);
            self.step_graph_pointer(1, x, y);
            return true;
        }
        if self.panels.nav_drag {
            self.ui.pointer_moved(x, y);
            self.navigate_to(x, y);
            return true;
        }
        let taken = self.ui.pointer_moved(x, y);
        if let Some((id, held)) = self.held {
            self.track_pointer(Some(id), x, y);
            let at = self.canvas_point(id, x, y);
            self.send(
                id,
                Input::Move { pointer: 0, device: Device::Mouse, buttons: held, samples: vec![at], mods: self.mods },
            );
            return true;
        }
        let over = if self.blocked() { None } else { self.canvas_at(x, y) };
        if over != self.hover {
            if let Some(old) = self.hover {
                self.send(old, Input::Leave);
            }
            self.hover = over;
        }
        if let Some(id) = over {
            let at = self.canvas_point(id, x, y);
            self.send(
                id,
                Input::Move { pointer: 0, device: Device::Mouse, buttons: 0, samples: vec![at], mods: self.mods },
            );
        }
        self.track_pointer(over, x, y);
        taken
    }

    /// Keeps the canvas point under the pointer for the info panel.
    fn track_pointer(&mut self, over: Option<DocId>, x: i32, y: i32) {
        self.pointer_canvas = over.and_then(|id| {
            let (lx, ly) = self.canvas_xy(id, x, y);
            self.doc(id).map(|d| (id, d.view.to_canvas(lx, ly)))
        });
    }

    /// A pointer button (1 left, 2 middle, 3 right) went down or up at (x, y). Returns whether the UI or the canvas
    /// took it.
    pub fn pointer_button(&mut self, button: i32, down: bool, x: i32, y: i32) -> bool {
        let blocked = self.blocked();
        if button == 1 && !down && self.step_graph_dragging() {
            self.step_graph_pointer(2, x, y);
            self.ui.pointer_moved(x, y);
            return true;
        }
        if button == 1
            && down
            && self.on_step_graph(x, y)
            && self.ui.dialogs().last() == self.step_dialog_parts().map(|p| p.0).as_ref()
        {
            self.ui.pointer_moved(x, y);
            self.step_graph_pointer(0, x, y);
            return true;
        }
        if self.panels.nav_drag && button == 1 && !down {
            self.panels.nav_drag = false;
            self.ui.pointer_moved(x, y);
            return true;
        }
        if down && button == 1 && !blocked && self.held.is_none() && !self.ui.menus_active() {
            if let Some((id, vertical)) = self.ruler_at(x, y) {
                self.ui.pointer_moved(x, y);
                self.ruler_pressed(id, vertical, x, y);
                return true;
            }
            if self.active.is_some() && self.on_navigator(x, y) {
                self.ui.pointer_moved(x, y);
                self.panels.nav_drag = true;
                self.navigate_to(x, y);
                return true;
            }
        }
        let over = if blocked { None } else { self.canvas_at(x, y) };
        let taken = self.ui.pointer_button(button, down, x, y);
        let Some(b) = button_of(button) else { return taken };
        if down {
            if taken || blocked || self.ui.menus_active() {
                return taken;
            }
            let Some(id) = over else { return taken };
            if self.held.is_some_and(|(h, _)| h != id) {
                return true;
            }
            if self.active != Some(id) {
                self.set_active(id);
            }
            let held = self.held.map_or(0, |(_, h)| h) | b.bit();
            self.held = Some((id, held));
            let at = self.canvas_point(id, x, y);
            self.send(id, Input::Down { pointer: 0, device: Device::Mouse, button: b, at, mods: self.mods });
            true
        } else {
            let Some((id, held)) = self.held else { return taken };
            if held & b.bit() == 0 {
                return taken;
            }
            let rest = held & !b.bit();
            self.held = (rest != 0).then_some((id, rest));
            let at = self.canvas_point(id, x, y);
            self.send(id, Input::Up { pointer: 0, button: b, at, mods: self.mods });
            true
        }
    }

    /// The wheel turned at (x, y): by lines (a mouse) or by logical pixels (`lines` false: a trackpad). Over a
    /// canvas it zooms, pans or turns as the tools say; elsewhere it scrolls.
    pub fn pointer_wheel(&mut self, dx: f32, dy: f32, lines: bool, x: i32, y: i32) -> bool {
        let over = if self.blocked() { None } else { self.canvas_at(x, y) };
        if let Some(id) = over {
            let (cx, cy) = self.canvas_xy(id, x, y);
            self.send(id, Input::Wheel { dx: dx as f64, dy: dy as f64, lines, x: cx, y: cy, mods: self.mods });
            return true;
        }
        self.ui.pointer_wheel(dx, dy, x, y)
    }

    /// The pointer left the window.
    pub fn pointer_left(&mut self) {
        self.ui.pointer_left();
        self.pointer_canvas = None;
        if let Some(id) = self.hover.take() {
            self.send(id, Input::Leave);
        }
    }

    /// A key went down (`repeat`: held down) or up, with the modifiers held (`BK_K_*` codes). Shortcuts and the
    /// focused widget come first; keys the canvas uses (Space, Escape, Enter, the arrows, numbers) go to the active
    /// document's tools while its canvas has the focus.
    pub fn key(&mut self, code: i32, down: bool, repeat: bool, mods: Mods) -> bool {
        self.mods = mods;
        let taken = self.ui.key(code, down, mods);
        let Some(id) = self.active.filter(|_| !self.blocked()) else { return taken };
        let focused = self.doc(id).is_some_and(|d| self.ui.focused() == Some(d.viewport));
        if !taken && focused {
            self.send(id, Input::Key { key: code, down, repeat, time: self.time, mods });
            return true;
        }
        // releases always reach the tools (a held Space ends); elsewhere they hear only the modifiers
        if !down {
            self.send(id, Input::Key { key: code, down, repeat, time: self.time, mods });
        } else {
            self.send(id, Input::Mods(mods));
        }
        taken
    }

    /// Text typed (to the focused text field).
    pub fn type_text(&mut self, text: &str) -> bool {
        self.ui.type_text(text)
    }

    /// The window lost the keyboard focus: keys and buttons held are let go, gestures under way end, and the text
    /// caret hides ([`Ui::set_window_focus`](crate::ui::Ui::set_window_focus)).
    pub fn focus_lost(&mut self) {
        self.ui.pointer_left();
        self.ui.set_window_focus(false);
        self.held = None;
        self.panels.nav_drag = false;
        if let Some(id) = self.active {
            self.send(id, Input::FocusLost);
        }
    }

    /// The window has the keyboard focus again: the text caret shows.
    pub fn focus_gained(&mut self) {
        self.ui.set_window_focus(true);
    }

    /// A window event: pointer, keys, text, focus, a dropped file (opened) and the close button (Quit).
    #[cfg(feature = "window")]
    pub fn handle_event(&mut self, e: &crate::InputEvent) -> bool {
        use crate::{BK_MOD_ALT, BK_MOD_CTRL, BK_MOD_SHIFT, BK_MOD_SUPER};
        let mods = [
            (BK_MOD_SHIFT, Mods::SHIFT),
            (BK_MOD_CTRL, Mods::CTRL),
            (BK_MOD_ALT, Mods::ALT),
            (BK_MOD_SUPER, Mods::SUPER),
        ]
        .iter()
        .filter(|(bit, _)| e.mods & bit != 0)
        .fold(Mods::NONE, |m, &(_, k)| m | k);
        match e.kind {
            crate::BK_EV_MOUSEMOTION => {
                self.set_modifiers(mods);
                self.pointer_moved(e.a, e.b)
            }
            crate::BK_EV_MOUSEDOWN | crate::BK_EV_MOUSEUP => {
                // (a press: whatever drag there was is over)
                self.dragging_out &= e.kind != crate::BK_EV_MOUSEDOWN;
                self.set_modifiers(mods);
                self.pointer_button(e.a, e.kind == crate::BK_EV_MOUSEDOWN, e.b, e.c)
            }
            crate::BK_EV_MOUSEWHEEL => {
                self.set_modifiers(mods);
                let px = e.c == 1;
                let k = if px { crate::BK_WHEEL_PIXELS_PER_LINE } else { 1.0 };
                // the window's wheel is positive up and right; the canvas's is positive down
                self.pointer_wheel(e.fx * k, -e.fy * k, !px, e.a, e.b)
            }
            crate::BK_EV_KEYDOWN | crate::BK_EV_KEYUP => self.key(e.a, e.kind == crate::BK_EV_KEYDOWN, e.c == 1, mods),
            crate::BK_EV_TEXTINPUT => self.type_text(e.text_str()),
            crate::BK_EV_MOUSELEAVE => {
                self.pointer_left();
                false
            }
            crate::BK_EV_FOCUSLOST => {
                self.focus_lost();
                false
            }
            crate::BK_EV_FOCUSGAINED => {
                self.focus_gained();
                false
            }
            // (files let go over the window they came from are not meant for it)
            crate::BK_EV_DROPFILE if self.dragging_out => true,
            crate::BK_EV_DRAGEND => {
                self.dragging_out = false;
                true
            }
            crate::BK_EV_DROPFILE => {
                self.open_files(&[PathBuf::from(e.text_str())]);
                true
            }
            crate::BK_EV_QUIT => {
                self.quit();
                true
            }
            _ => false,
        }
    }

    /// Whether a dialog is open (the canvas hears nothing then).
    fn blocked(&self) -> bool {
        !self.ui.dialogs().is_empty()
    }

    /// The document whose canvas is at (x, y).
    fn canvas_at(&self, x: i32, y: i32) -> Option<DocId> {
        self.docs.iter().find(|d| self.ui.viewport_point(d.viewport, x, y).is_some()).map(|d| d.id)
    }

    /// (x, y) in a document view's logical pixels.
    fn canvas_xy(&self, id: DocId, x: i32, y: i32) -> (f64, f64) {
        let s = self.ui.scale() as f64;
        match self.doc(id).and_then(|d| self.ui.rect(d.viewport)) {
            Some(r) => ((x - r.x) as f64 / s, (y - r.y) as f64 / s),
            None => (x as f64 / s, y as f64 / s),
        }
    }

    fn canvas_point(&self, id: DocId, x: i32, y: i32) -> Sample {
        let (cx, cy) = self.canvas_xy(id, x, y);
        Sample::at(cx, cy, self.time)
    }

    /// Gives an event to a document's tools.
    fn send(&mut self, id: DocId, input: Input) {
        let Some(d) = self.doc_mut(id) else { return };
        if let Err(e) = d.tools.event(&mut d.hist, &mut d.view, &input) {
            self.notes.push(format!("tools: {e}"));
        }
        if let Some(d) = self.doc_mut(id) {
            d.dirty = true;
        }
    }

    // ------------------------------------------------------------------ the frame

    /// Changes the window's size (physical pixels) and scale.
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<(), ImagingError> {
        self.ui.set_viewport(width, height);
        self.ui.set_scale(scale).map_err(ui_err)?;
        let s = scale as f64;
        if s > 0.0 {
            let w = (width as f64 / s).round().clamp(200.0, 32768.0) as u32;
            let h = (height as f64 / s).round().clamp(200.0, 32768.0) as u32;
            self.settings.window = [w, h];
        }
        for d in &mut self.docs {
            d.dirty = true;
        }
        Ok(())
    }

    /// One frame at `time` (seconds on the caller's clock): the `Ui`'s events (commands, dialogs, tabs), the file
    /// dialogs' work, the tools' events, the views' sizes and drawing (started on their threads; what has finished
    /// is shown).
    pub fn frame(&mut self, time: f64) {
        if time.is_finite() {
            if let Some(last) = self.last_frame {
                let dt = (time - last).clamp(0.0, 1.0) as f32;
                let _ = self.ui.step(dt);
            }
            self.last_frame = Some(time);
            self.time = time;
        }
        for d in [&mut self.open_dialog, &mut self.save_dialog, &mut self.export_dialog] {
            if d.is_open(&self.ui) {
                d.update(&mut self.ui);
            }
        }
        let mut guard = 0;
        while let Some(e) = self.ui.poll() {
            self.ui_event(e);
            guard += 1;
            if guard > 100_000 {
                break;
            }
        }
        self.tool_events();
        self.refresh_toolbox();
        self.refresh_bar();
        self.ui.layout();
        self.update_views(false);
        self.refresh_panels();
        self.refresh_step_dialog();
        self.refresh_text_dialog();
        self.refresh_image_marks();
        self.refresh_commands();
    }

    /// Draws the app into `dst` (the window's size), after waiting for every view to finish drawing: exact, as a
    /// screenshot wants.
    pub fn draw(&mut self, dst: &mut Surface) {
        self.ui.layout();
        self.update_views(true);
        self.ui.draw(dst);
    }

    /// Lays the `Ui` out now (widget rectangles up to date without a frame).
    pub fn frame_layout(&mut self) {
        self.ui.layout();
    }

    /// Where canvas point `(x, y)` of a document falls in the window (physical pixels), if its canvas shows.
    pub fn canvas_to_window(&self, id: DocId, x: f64, y: f64) -> Option<(i32, i32)> {
        let d = self.doc(id)?;
        let r = self.ui.rect(d.viewport)?;
        let (sx, sy) = d.view.to_screen(x, y);
        let s = self.ui.scale() as f64;
        Some((r.x + (sx * s).round() as i32, r.y + (sy * s).round() as i32))
    }

    /// Whether something is still working: a view drawing, a filter preview computing, a file dialog reading a
    /// folder.
    pub fn busy(&mut self) -> bool {
        let views = self.docs.iter_mut().any(|d| d.view.state() == ViewState::Working);
        let dialogs =
            [&self.open_dialog, &self.save_dialog, &self.export_dialog].iter().any(|d| d.is_open(&self.ui) && d.busy());
        views || dialogs || self.step_previewing()
    }

    /// The pointer's shape: the tool's over a canvas (with no dialog open), else the `Ui`'s.
    pub fn cursor(&self) -> crate::cursor::CursorShape {
        if !self.blocked() {
            let over = self.held.map(|h| h.0).or(self.hover);
            if let Some(d) = over.and_then(|id| self.doc(id)) {
                return d.tools.cursor().shape();
            }
        }
        self.ui.cursor()
    }

    /// Draws a frame into a window's surface: the theme's background, then the app as it stands (views still
    /// drawing show what they have).
    pub fn draw_frame(&mut self, dst: &mut Surface) {
        dst.fill(crate::Color::new(16, 18, 26, 255));
        self.ui.layout();
        self.ui.draw(dst);
    }

    /// A screenshot: the app drawn on its theme's background at the window's size.
    pub fn screenshot(&mut self) -> Surface {
        // the panels' throttled pictures (thumbnails, the navigator) brought up to date, so a screenshot shows the
        // document as it is, whatever the frames before it
        self.refresh_panels_now();
        let (w, h) = self.ui.viewport();
        let mut s = Surface::new(w, h);
        s.fill(crate::Color::new(16, 18, 26, 255));
        self.draw(&mut s);
        s
    }

    fn tool_events(&mut self) {
        let mut notes = Vec::new();
        let mut sampled = None;
        let mut wanted = None;
        for d in &mut self.docs {
            while let Some(ev) = d.tools.poll() {
                match ev {
                    // the text tool asks for text: the Text dialog (once the events are read)
                    ToolEvent::TextWanted { .. } => wanted = Some(d.id),
                    ToolEvent::Refused(why) => notes.push(format!("{}: {why}", d.name)),
                    ToolEvent::StepMade(_) | ToolEvent::ViewChanged | ToolEvent::GuidesChanged => d.dirty = true,
                    // the colours panel's Pick: the colour sampled becomes the foreground
                    ToolEvent::Sampled(k) => {
                        let top = if d.hist.document().depth() == crate::imaging::Depth::U16 { 65535.0 } else { 255.0 };
                        sampled = Some(k.map(|v| f32::from(v) / top));
                    }
                    _ => {}
                }
            }
        }
        self.notes.extend(notes);
        if let Some(c) = sampled {
            self.set_color(false, c);
        }
        if let Some(id) = wanted {
            if let Err(e) = self.ask_text(id) {
                self.notes.push(format!("the Text dialog: {e}"));
            }
        }
        let ids: Vec<DocId> = self.docs.iter().map(|d| d.id).collect();
        for id in ids {
            self.pick_layer(id);
        }
    }

    /// Sizes each shown view to its viewport, starts drawing the ones that changed and shows what is drawn
    /// (`wait`: waits for the drawing first).
    fn update_views(&mut self, wait: bool) {
        let scale = self.ui.scale() as f64;
        for d in &mut self.docs {
            let shown = self.ui.is_visible(d.viewport)
                && self.ui.parent(d.panel).and_then(|s| self.ui.selected_tab(s)) == Some(d.panel);
            let Some(r) = self.ui.rect(d.viewport).filter(|_| shown) else { continue };
            let (w, h) = (r.w.max(0) as u32, r.h.max(0) as u32);
            if (d.view.size() != (w, h) || d.view.scale() != scale) && d.view.set_size(w, h, scale).is_ok() {
                d.dirty = true;
            }

            if d.fit && w > 0 && h > 0 {
                d.view.fit(d.hist.document());
                d.fit = false;
                d.dirty = true;
            }
            if d.dirty {
                let shown_doc = match &d.preview {
                    Some(p) => p.clone(),
                    None => d.tools.shown(&d.hist).clone(),
                };
                d.view.update(&shown_doc);
                d.dirty = false;
                d.show = true;
            }
            if self.settings.rulers {
                d.draw_rulers(&mut self.ui, self.settings.ruler_units);
            }
            let state = if wait { d.view.wait() } else { d.view.state() };
            if d.show || state == ViewState::Working {
                if state != ViewState::Working {
                    d.show = false;
                }
                let _ = d.view.show(&mut self.ui, d.image);
            }
        }
    }

    /// Enables the commands by what is open, and keeps the tabs' titles.
    fn refresh_commands(&mut self) {
        let active = self.active.and_then(|a| self.docs.iter().find(|d| d.id == a));
        let has = active.is_some();
        let (undo, redo) = active.map_or((false, false), |d| (d.hist.can_undo(), d.hist.can_redo()));
        self.menus.enable(&mut self.ui, has, undo, redo, self.docs.len() > 1);
        for d in &mut self.docs {
            let t = d.title();
            if t != d.shown_title {
                let _ = self.ui.set_tab_title(d.panel, &t);
                d.shown_title = t;
            }
        }
    }

    // ------------------------------------------------------------------ events

    fn ui_event(&mut self, e: UiEvent) {
        // the file dialogs see every event while open
        if let Some(u) = self.dialog {
            let dlg = match u {
                DialogUse::Open => &mut self.open_dialog,
                DialogUse::SaveAs(_) => &mut self.save_dialog,
                DialogUse::Export(_) => &mut self.export_dialog,
            };
            let done = dlg.handle(&mut self.ui, &e);
            self.drag_out.extend(dlg.take_drag());
            if let Some(r) = done {
                let places = dlg.user_places().clone();
                self.share_places(places);
                self.dialog = None;
                self.file_dialog_done(u, r);
                return;
            }
        }
        if self.text_event(&e) || self.step_dialog_event(&e) || self.geometry_event(&e) || self.panel_event(&e) {
            return;
        }
        match e.kind {
            UiEventKind::Command { command } => self.command_event(command),
            UiEventKind::CloseRequested => {
                if let Some(id) = self.docs.iter().find(|d| d.panel == e.widget).map(|d| d.id) {
                    self.close(id);
                }
            }
            UiEventKind::Changed if self.ui.kind(e.widget) == Some(crate::ui::WidgetKind::Checkbox) => {
                self.bar_edited(e.widget);
            }
            UiEventKind::Changed => {
                // a tab picked in a stack of the document dock
                if self.ui.dock_of(e.widget) == Some(self.parts.document_dock) {
                    if let Some(page) = self.ui.selected_tab(e.widget) {
                        if let Some(id) = self.docs.iter().find(|d| d.panel == page).map(|d| d.id) {
                            self.set_active(id);
                        }
                    }
                }
            }
            UiEventKind::Docked if e.widget == self.parts.dock => self.write_layout(),
            UiEventKind::Clicked => {
                let _ = self.toolbox_clicked(e.widget) || self.corner_clicked(e.widget);
            }
            UiEventKind::Submitted => {
                self.bar_edited(e.widget);
            }
            UiEventKind::DialogClosed { result } => self.dialog_closed(e.widget, result),
            _ => {}
        }
    }

    fn command_event(&mut self, command: CommandId) {
        if let Some(i) = self.menus.recent_index(command) {
            if let Some(p) = self.settings.recent.get(i).cloned() {
                self.open_files(&[p]);
            }
            return;
        }
        if let Some(b) = self.panels.layers.blend_of(command) {
            if let Err(e) = self.set_target_blend(b) {
                self.error("Layers", &e.message);
            }
            return;
        }
        let Some(name) = self.ui.command_name(command).map(str::to_string) else { return };
        if let Err(e) = self.run_command(&name) {
            self.error("Error", &e.to_string());
        }
    }

    /// Runs a command by name: the app's (`file.new`, `file.open`, `file.save`, `file.save_as`, `file.export`,
    /// `file.close`, `file.recent_clear`, `app.quit`, `window.next`, `window.previous`; in the Text dialog `text.bold`,
    /// `text.italic` and `text.underline`) or the active document's
    /// tools' ([`Tools::commands`]). False for a name neither knows.
    pub fn run_command(&mut self, name: &str) -> Result<bool, ImagingError> {
        match name {
            "file.new" => self.ask_new()?,
            "file.open" => self.ask_open()?,
            "file.save" => {
                if let Some(id) = self.active {
                    self.save(id);
                }
            }
            "file.save_as" => {
                if let Some(id) = self.active {
                    self.save_as(id)?;
                }
            }
            "file.export" => {
                if let Some(id) = self.active {
                    self.export(id)?;
                }
            }
            "file.close" => {
                if let Some(id) = self.active {
                    self.close(id);
                }
            }
            "file.recent_clear" => {
                self.settings.recent.clear();
                self.menus.set_recent(&mut self.ui, &[]).map_err(ui_err)?;
            }
            "app.quit" => self.quit(),
            "view.rulers" => self.set_rulers(!self.settings.rulers),
            "view.snap" => {
                let on = !self.snapping();
                self.set_snapping(on);
            }
            "view.clear_guides" => self.clear_guides()?,
            n if n.starts_with("view.units_") => match RulerUnits::from_name(&n["view.units_".len()..]) {
                Some(u) => self.set_units(u),
                None => return Ok(false),
            },
            n if n.starts_with("text.") => return Ok(self.text_command(n)),
            "window.next" | "window.previous" => self.cycle(name == "window.next"),
            n if n.starts_with("layer.") => {
                let ran = self.layer_command(n)?;
                self.refresh_commands();
                return Ok(ran);
            }
            n if n.starts_with("image.") || n.starts_with("adjust.") || n.starts_with("filter.") => {
                let ran = self.image_command(n)?;
                self.refresh_commands();
                return Ok(ran);
            }
            _ => {
                let Some(id) = self.active else { return Ok(Tools::commands().iter().any(|c| c.0 == name)) };
                let Some(d) = self.doc_mut(id) else { return Ok(false) };
                let ran = d.tools.run_command(&mut d.hist, &mut d.view, name)?;
                d.dirty = true;
                self.refresh_commands();
                return Ok(ran);
            }
        }
        self.refresh_commands();
        Ok(true)
    }

    fn cycle(&mut self, forward: bool) {
        let n = self.docs.len();
        if n < 2 {
            return;
        }
        let i = self.active.and_then(|a| self.docs.iter().position(|d| d.id == a)).unwrap_or(0);
        let j = if forward { (i + 1) % n } else { (i + n - 1) % n };
        let id = self.docs[j].id;
        self.set_active(id);
    }

    /// Opens a message over the app (gestures under way end first).
    fn error(&mut self, title: &str, text: &str) {
        self.modal_opening();
        let _ = self.ui.message_dialog(title, text);
    }

    /// A modal dialog is about to open: the active document's gesture is ended.
    fn modal_opening(&mut self) {
        self.held = None;
        if let Some(id) = self.active {
            self.send(id, Input::ModalOpened);
        }
    }

    fn share_places(&mut self, places: UserPlaces) {
        if places != self.places {
            self.places = places.clone();
            for d in [&mut self.open_dialog, &mut self.save_dialog, &mut self.export_dialog] {
                d.set_user_places(&mut self.ui, places.clone());
            }
        }
    }

    // ------------------------------------------------------------------ settings

    fn write_layout(&mut self) {
        let Some(dir) = self.settings_dir.clone() else { return };
        match self.ui.dock_layout_text(self.parts.dock) {
            Ok(t) => {
                if let Err(e) = settings::write(&dir, settings::LAYOUT, &t) {
                    self.notes.push(e.to_string());
                }
            }
            Err(e) => self.notes.push(format!("layout: {e}")),
        }
    }

    /// Writes the four settings files into the settings folder (nothing without one). Quitting does this too.
    pub fn save_settings(&mut self) -> Result<(), ImagingError> {
        let Some(dir) = self.settings_dir.clone() else { return Ok(()) };
        let s = self.settings();
        let data = |e: crate::data::DataError| ImagingError::invalid(e.to_string());
        let layout = self.ui.dock_layout_text(self.parts.dock).map_err(ui_err)?;
        let browser = self.open_dialog.state(&self.ui).to_text().map_err(data)?;
        let places = self.places.to_text().map_err(data)?;
        settings::write(&dir, settings::SETTINGS, &s.to_text().map_err(data)?)?;
        settings::write(&dir, settings::LAYOUT, &layout)?;
        settings::write(&dir, settings::BROWSER, &browser)?;
        settings::write(&dir, settings::PLACES, &places)?;
        Ok(())
    }
}
