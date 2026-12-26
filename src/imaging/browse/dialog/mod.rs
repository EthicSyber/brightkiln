//! The open and save dialogs and the browser panel (0.34), built on the `ui` toolkit's dialogs, views and
//! menus and on this module's folders, details and thumbnails. Headless like the rest of `ui`: the app gives events
//! and draws; nothing here opens a window or blocks.

mod browser;
mod panel;
mod rows;
mod save;
mod text;

pub use browser::{Browser, BrowserEvent};
pub use panel::BrowserParts;

use super::{Filter, Sort, Thumbnailer, UserPlaces};
use crate::imaging::doc::SaveFormat;
use crate::imaging::ImagingError;
use crate::ui::{Buttons, ColorMap, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId};
use panel::{Activation, Panel};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How a browser shows a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BrowserView {
    /// A table: name, size, kind, dimensions and date, sorted by a click on a header.
    #[default]
    List,
    /// Thumbnails in a grid.
    Grid,
}

/// How a browser (the dialogs' and the panel's) starts and works.
#[derive(Clone)]
pub struct BrowserOptions {
    /// The folder shown first (default: [`root`](BrowserOptions::root) when given, else the home folder, else the
    /// current one). A dialog opened again shows the folder it was left in.
    pub folder: Option<PathBuf>,
    /// A folder the browser keeps to (default none): it never shows a folder outside it (going up stops there; a
    /// place, a typed path or a state outside it is refused with a message), so new folders, renamed entries and
    /// the save dialog's files are all inside it. Folders are compared after links are followed. For an app that
    /// works in one folder, and for tests and fuzzing.
    pub root: Option<PathBuf>,
    /// List or grid (default list).
    pub view: BrowserView,
    /// The order (default by name, folders first).
    pub sort: Sort,
    /// Show hidden files (default false).
    pub hidden: bool,
    /// Which files are listed (default images and documents; the open dialog's filter button changes it).
    pub filter: Filter,
    /// Whether several files can be selected (default true; the save dialog always selects one).
    pub multiple: bool,
    /// Bookmarks and recent folders (read back with `user_places` to keep them).
    pub places: UserPlaces,
    /// The system's places to show (default `None`: [`places`](super::places) as the system has them; an app in a
    /// sandbox, or a test, gives its own).
    pub system_places: Option<Vec<super::Place>>,
    /// A thumbnailer to share with other parts of the app (default: one of its own, two threads, memory only).
    pub thumbnailer: Option<Arc<Thumbnailer>>,
    /// The map thumbnails are shown through (sRGB to the monitor's profile: an
    /// [`imaging::color::Transform`](crate::imaging::color::Transform)); default none.
    pub display: Option<Arc<dyn ColorMap>>,
    /// The offset from UTC of the dates shown, in seconds (default `None`: the system's
    /// [time zone](crate::platform::TimeZone::local), each date with the offset in force then; `Some(0)`: UTC).
    pub utc_offset: Option<i32>,
    /// The grid's thumbnail boxes, in logical pixels (default 96).
    pub thumbnail_size: f32,
    /// How often the folder is read again for changes where the system does not tell of them
    /// ([`Watcher`](super::Watcher); default 1 s; zero: only on F5 and `refresh`).
    pub watch_interval: Duration,
}

impl Default for BrowserOptions {
    fn default() -> BrowserOptions {
        BrowserOptions {
            folder: None,
            root: None,
            view: BrowserView::List,
            sort: Sort::default(),
            hidden: false,
            filter: Filter::default(),
            multiple: true,
            places: UserPlaces::default(),
            system_places: None,
            thumbnailer: None,
            display: None,
            utc_offset: None,
            thumbnail_size: 96.0,
            watch_interval: Duration::from_secs(1),
        }
    }
}

impl std::fmt::Debug for BrowserOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserOptions")
            .field("folder", &self.folder)
            .field("view", &self.view)
            .field("sort", &self.sort)
            .field("hidden", &self.hidden)
            .field("filter", &self.filter)
            .field("multiple", &self.multiple)
            .field("places", &self.places)
            .field("system_places", &self.system_places)
            .field("thumbnailer", &self.thumbnailer.is_some())
            .field("display", &self.display.as_ref().map(|d| d.key()))
            .field("utc_offset", &self.utc_offset)
            .field("thumbnail_size", &self.thumbnail_size)
            .field("watch_interval", &self.watch_interval)
            .finish()
    }
}

/// What a browser shows and how, to keep between runs (an app's saved layout): the folder, the view, the order,
/// hidden files, the panes' shares and the grid's box size. Read it with `state` and give it back with `set_state`
/// ([`FileDialog::state`], [`Browser::state`]); its text is [`BrowserState::to_text`].
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserState {
    /// The folder shown (none: leave the folder alone).
    pub folder: Option<PathBuf>,
    /// List or grid.
    pub view: BrowserView,
    /// The order.
    pub sort: Sort,
    /// Whether hidden files show.
    pub hidden: bool,
    /// The weights of the places, the folder and the preview pane (their shares of the width).
    pub panes: [f32; 3],
    /// The grid's thumbnail boxes, in logical pixels.
    pub thumbnail_size: f32,
}

impl Default for BrowserState {
    fn default() -> BrowserState {
        BrowserState {
            folder: None,
            view: BrowserView::List,
            sort: Sort::default(),
            hidden: false,
            panes: panel::PANES,
            thumbnail_size: 96.0,
        }
    }
}

/// Which dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileDialogMode {
    /// Pick files to open (one or several).
    Open,
    /// Pick a name, a folder and a format to save in.
    Save,
}

/// How a file dialog is made.
#[derive(Clone, Debug)]
pub struct FileDialogOptions {
    /// Open or save.
    pub mode: FileDialogMode,
    /// The title (default "Open" or "Save").
    pub title: Option<String>,
    /// The browser's options.
    pub browser: BrowserOptions,
    /// Open: the filter button's choices, the first shown first (default "Images and documents", "Images",
    /// "Documents" and "All files").
    pub filters: Vec<(String, Filter)>,
    /// Save: the formats offered, with their options, the first chosen first (default [`SaveFormat::all`]).
    pub formats: Vec<SaveFormat>,
    /// Save: the name offered first (its extension the format's unless it has one of another format offered).
    pub name: String,
    /// The dialog's size in logical pixels (default 920 x 580; never more than the window less a margin).
    pub size: (f32, f32),
}

impl FileDialogOptions {
    /// An open dialog with the default options.
    pub fn open() -> FileDialogOptions {
        FileDialogOptions {
            mode: FileDialogMode::Open,
            title: None,
            browser: BrowserOptions::default(),
            filters: vec![
                ("Images and documents".into(), Filter::Openable),
                ("Images".into(), Filter::Images),
                ("Documents".into(), Filter::Documents),
                ("All files".into(), Filter::All),
            ],
            formats: SaveFormat::all(),
            name: String::new(),
            size: (920.0, 580.0),
        }
    }

    /// A save dialog with the default options, offering `name`.
    pub fn save(name: &str) -> FileDialogOptions {
        let mut o = FileDialogOptions::open();
        o.mode = FileDialogMode::Save;
        o.name = name.to_string();
        o.browser.multiple = false;
        o
    }
}

/// What a file dialog gave.
#[derive(Clone, Debug)]
// a result is made once per dialog: the save format kept inline, not boxed
#[allow(clippy::large_enum_variant)]
pub enum FileDialogResult {
    /// Files to open, in the folder's order.
    Opened(Vec<PathBuf>),
    /// Where and how to save ([`SaveFormat::write`] writes a document so).
    Saved {
        /// The file (an existing one only once the user agreed to replace it).
        path: PathBuf,
        /// The format chosen, with its options.
        format: SaveFormat,
    },
    /// The user cancelled.
    Cancelled,
}

/// The dialog's own widgets besides the browser's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileDialogParts {
    /// The dialog.
    pub dialog: WidgetId,
    /// The browser's parts.
    pub browser: BrowserParts,
    /// Open or Save (the dialog's default button).
    pub accept: WidgetId,
    /// Cancel.
    pub cancel: WidgetId,
    /// Save: the name field.
    pub name: Option<WidgetId>,
    /// Save: the format button (its menu: `format_menu`); open: the filter button (`filter_menu`).
    pub chooser: WidgetId,
    /// The chooser's menu.
    pub chooser_menu: WidgetId,
    /// Save: Options... (opens the format's options above the dialog).
    pub options: Option<WidgetId>,
    /// Save: New folder (asks for a name above the dialog; Ctrl+Shift+N in either dialog).
    pub new_folder: Option<WidgetId>,
}

const ACCEPT: u32 = 1;
const CANCEL: u32 = 2;
const OPTIONS_OK: u32 = 1;
const OPTIONS_CANCEL: u32 = 2;

/// An open or save dialog: a [`ui`](crate::ui) dialog over the app, made once and opened as often as needed. Each
/// frame give it [`FileDialog::update`] (details, thumbnails and folder changes come in) and every event
/// ([`FileDialog::handle`]); it gives back a [`FileDialogResult`] when the user is done.
///
/// It holds the places (system places, bookmarks, recent folders: a tree), a path bar (one button per part of the
/// folder, Ctrl+L or a click on its empty space for a text field taking a path, `~` for home), the folder as a
/// sortable table or a grid of thumbnails (Ctrl+1, Ctrl+2), and a preview pane (a 256-pixel thumbnail and the
/// file's details; in the grid, folders show four of their pictures). Keys: Tab moves between the parts (in the
/// path field it completes the path); Backspace or Alt+Up goes up a folder, Alt+Left and Alt+Right back and forward,
/// Ctrl+H shows hidden files, F5 reads the folder again, Ctrl+Shift+N makes a folder, F2 renames, Enter opens (a
/// folder: goes into it), Escape cancels; typing finds a file by name. A save dialog adds a name field (a typed extension of a
/// format offered picks it; a name without one gets the chosen format's), a format button with a menu, and
/// Options... for the format's main options; replacing a file asks first.
///
/// ```
/// use brightkiln::imaging::browse::{FileDialog, FileDialogOptions, FileDialogResult};
/// use brightkiln::keys::BK_K_RETURN;
/// use brightkiln::actions::Mods;
/// use brightkiln::ui::Ui;
///
/// let dir = std::env::temp_dir().join(format!("bk_file_dialog_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// let mut ui = Ui::new(1000, 700);
/// let mut o = FileDialogOptions::save("picture");
/// o.browser.folder = Some(dir.clone());
/// let mut d = FileDialog::new(&mut ui, o).unwrap();
/// d.open(&mut ui).unwrap();
/// ui.key(BK_K_RETURN, true, Mods::NONE);                 // Save, with the name and format offered
/// let mut done = None;
/// while let Some(e) = ui.poll() {
///     done = done.or(d.handle(&mut ui, &e));
/// }
/// match done {
///     Some(FileDialogResult::Saved { path, format }) => {
///         assert_eq!(path, dir.join("picture.bkimage"));
///         assert_eq!(format.name(), "brightkiln image");
///     }
///     other => panic!("{other:?}"),
/// }
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub struct FileDialog {
    /// Dragged out and not taken yet.
    dragged: Vec<PathBuf>,
    parts: FileDialogParts,
    panel: Panel,
    mode: FileDialogMode,
    start: Option<PathBuf>,
    filters: Vec<(String, Filter)>,
    filter: usize,
    formats: Vec<SaveFormat>,
    format: usize,
    choices: Vec<crate::ui::CommandId>,
    confirm: Option<(WidgetId, PathBuf)>,
    options: Option<(WidgetId, Arc<Mutex<SaveFormat>>)>,
    name: String,
    /// The name field's extension, as the dialog put it there.
    offered: save::OfferedExt,
    opened_once: bool,
}

impl FileDialog {
    /// Makes the dialog (closed) in `ui`. It adds about twenty unnamed commands to the `Ui` (for its menus and
    /// shortcuts), so make one of each kind and open it again rather than making new ones.
    pub fn new(ui: &mut Ui, o: FileDialogOptions) -> Result<FileDialog, UiError> {
        let title = o.title.clone().unwrap_or_else(|| match o.mode {
            FileDialogMode::Open => "Open".into(),
            FileDialogMode::Save => "Save".into(),
        });
        if !(o.size.0.is_finite() && o.size.1.is_finite() && o.size.0 > 0.0 && o.size.1 > 0.0) {
            return Err(UiError::InvalidValue("a dialog's size is above 0"));
        }
        let d = ui.add_dialog(&title)?;
        ui.set_size(d, Size::Fixed(o.size.0), Size::Fixed(o.size.1))?;
        let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
        ui.set_scroll_axes(body, false, false)?;
        let mut bo = o.browser.clone();
        if o.mode == FileDialogMode::Save {
            bo.multiple = false;
        }
        let mut filters = o.filters.clone();
        if o.mode == FileDialogMode::Open {
            if filters.is_empty() {
                filters.push(("All files".into(), Filter::All));
            }
            bo.filter = filters[0].1.clone();
        }
        let column = ui.add_column(body)?;
        ui.set_size(column, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_gap(column, 6.0)?;
        let panel = Panel::new(ui, column, Some(d), &bo)?;
        let bottom = ui.add_row(column)?;
        ui.set_size(bottom, Size::Fill(1.0), Size::Fit)?;
        ui.set_align(bottom, crate::ui::Align::Center)?;
        ui.set_gap(bottom, 6.0)?;
        let formats = if o.formats.is_empty() { SaveFormat::all() } else { o.formats.clone() };
        let (name_field, options) = match o.mode {
            FileDialogMode::Save => {
                ui.add_label(bottom, "Name:")?;
                let n = ui.add_text_input(bottom, &o.name)?;
                ui.set_size(n, Size::Fill(1.0), Size::Fit)?;
                ui.set_placeholder(n, "File name")?;
                (Some(n), None)
            }
            FileDialogMode::Open => (None, None),
        };
        let menu = ui.add_menu(column, "Choose")?;
        let group = panel.parts.root.0 | 0x8000_0000;
        let names: Vec<String> = match o.mode {
            FileDialogMode::Open => filters.iter().map(|f| f.0.clone()).collect(),
            FileDialogMode::Save => formats.iter().map(|f| f.name().to_string()).collect(),
        };
        let mut choices = Vec::new();
        for n in &names {
            let c = ui.add_command(None)?;
            ui.set_command_check(c, crate::ui::CommandCheck::Radio(group))?;
            ui.add_menu_item(menu, &n.replace('&', "&&"), Some(c))?;
            choices.push(c);
        }
        if let Some(&c) = choices.first() {
            ui.set_command_checked(c, true)?;
        }
        if o.mode == FileDialogMode::Open {
            let spacer = ui.add_label(bottom, "")?;
            ui.set_size(spacer, Size::Fill(1.0), Size::Fit)?;
        }
        let new_folder = match o.mode {
            FileDialogMode::Save => Some(ui.add_button(bottom, "New folder")?),
            FileDialogMode::Open => None,
        };
        let chooser = ui.add_button(bottom, names.first().map_or("", |s| s.as_str()))?;
        let options = match o.mode {
            FileDialogMode::Save => Some(ui.add_button(bottom, "Options...")?),
            FileDialogMode::Open => options,
        };
        let cancel = ui.add_dialog_button(d, "Cancel", CANCEL)?;
        let accept = ui.add_dialog_button(
            d,
            match o.mode {
                FileDialogMode::Open => "Open",
                FileDialogMode::Save => "Save",
            },
            ACCEPT,
        )?;
        ui.set_dialog_default(d, Some(accept))?;
        ui.set_dialog_cancel(d, Some(CANCEL))?;
        ui.set_dialog_hold(d, true)?;
        let parts = FileDialogParts {
            dialog: d,
            browser: panel.parts,
            accept,
            cancel,
            name: name_field,
            chooser,
            chooser_menu: menu,
            options,
            new_folder,
        };
        let mut fd = FileDialog {
            parts,
            panel,
            mode: o.mode,
            start: o.browser.folder.clone(),
            filters,
            filter: 0,
            formats,
            format: 0,
            choices,
            confirm: None,
            dragged: Vec::new(),
            options: None,
            name: o.name.clone(),
            offered: Default::default(),
            opened_once: false,
        };
        if fd.mode == FileDialogMode::Save {
            // the name offered gets the format's extension (or picks the format its own names)
            let (n, i) = save::resolve_name(&fd.name, &fd.formats, 0);
            fd.name = n;
            fd.choose_format(ui, i)?;
            let n = name_field.expect("a save dialog's name");
            let name = fd.name.clone();
            fd.put_name(ui, n, &name)?;
        }
        Ok(fd)
    }

    /// Opens the dialog over the app: at the folder it was left in (the start folder the first time), with the
    /// focus on the folder (open) or the name's stem selected (save).
    pub fn open(&mut self, ui: &mut Ui) -> Result<(), UiError> {
        if !self.opened_once || self.panel.folder().as_os_str().is_empty() {
            self.opened_once = true;
            self.panel.start(ui, self.start.as_deref());
        } else {
            self.panel.reload(ui);
        }
        ui.open_dialog(self.parts.dialog)?;
        match self.parts.name {
            Some(n) => {
                ui.focus(n)?;
                let text = ui.text(n).unwrap_or("").to_string();
                let stem = match text.rfind('.') {
                    Some(i) if i > 0 => i,
                    _ => text.len(),
                };
                ui.set_text_selection(n, 0, stem)?;
            }
            None => ui.focus(self.panel.view_widget())?,
        }
        Ok(())
    }

    /// Whether the dialog is open.
    pub fn is_open(&self, ui: &Ui) -> bool {
        ui.is_dialog_open(self.parts.dialog)
    }

    /// Closes the dialog from code (as Cancel does, but nothing is given back).
    pub fn close(&mut self, ui: &mut Ui) {
        self.close_options(ui, false);
        if ui.is_dialog_open(self.parts.dialog) {
            let _ = ui.close_dialog(self.parts.dialog, CANCEL);
        }
        self.panel.rest();
    }

    /// Takes in what the workers and the folder's watcher found: call it each frame while the dialog is open.
    /// Whether anything changed.
    pub fn update(&mut self, ui: &mut Ui) -> bool {
        if !ui.is_dialog_open(self.parts.dialog) {
            return false;
        }
        self.panel.update(ui)
    }

    /// The files and folders the user has begun to drag out of the dialog since last asked (0.36; mostly none): ask
    /// after giving it the `Ui`'s events, and give them to the system while the button is held
    /// (`Display::drag_files`). The dialog stays open.
    pub fn take_drag(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.dragged)
    }

    /// Handles one of the `Ui`'s events (give it every event; others are left alone). `Some` when the user is
    /// done: the dialog is closed by then.
    pub fn handle(&mut self, ui: &mut Ui, e: &UiEvent) -> Option<FileDialogResult> {
        let p = self.parts;
        if let Some((q, path)) = self.confirm.clone() {
            if e.widget == q {
                if let UiEventKind::DialogClosed { result } = e.kind {
                    self.confirm = None;
                    if result == crate::ui::Answer::Yes.code() {
                        return Some(self.finish_save(ui, path));
                    }
                    if let Some(n) = p.name {
                        let _ = ui.focus(n);
                    }
                }
                return None;
            }
        }
        if let Some((od, _)) = &self.options {
            if e.widget == *od {
                if let UiEventKind::DialogClosed { result } = e.kind {
                    self.close_options(ui, result == OPTIONS_OK);
                }
                return None;
            }
        }
        match e.kind {
            UiEventKind::DialogResponse { result } if e.widget == p.dialog => {
                if self.panel.editing_path {
                    if result == ACCEPT {
                        return self.take_path(ui);
                    }
                    self.panel.stop_editing(ui);
                    return None;
                }
                if result == ACCEPT {
                    return self.accept(ui);
                }
                let _ = ui.close_dialog(p.dialog, CANCEL);
                self.panel.rest();
                return Some(FileDialogResult::Cancelled);
            }
            UiEventKind::Changed if Some(e.widget) == p.name => {
                self.offered.changed(ui.text(e.widget).unwrap_or(""), ui.caret(e.widget).unwrap_or(0));
                return None;
            }
            UiEventKind::Clicked if e.widget == p.chooser => {
                if let Some(r) = ui.rect(p.chooser) {
                    let _ = ui.open_menu(p.chooser_menu, r.x, r.y + r.h);
                }
                return None;
            }
            UiEventKind::Clicked if Some(e.widget) == p.new_folder => {
                self.panel.ask_new_folder(ui);
                return None;
            }
            UiEventKind::Clicked if Some(e.widget) == p.options => {
                self.open_options(ui);
                return None;
            }
            UiEventKind::Command { command } => {
                if let Some(i) = self.choices.iter().position(|&c| c == command) {
                    match self.mode {
                        FileDialogMode::Open => self.choose_filter(ui, i),
                        FileDialogMode::Save => {
                            let old = self.formats[self.format].clone();
                            let _ = self.choose_format(ui, i);
                            if let Some(n) = p.name {
                                let text = ui.text(n).unwrap_or("").to_string();
                                let renamed = save::rename_for(&text, &old, &self.formats[i]);
                                let _ = self.put_name(ui, n, &renamed);
                            }
                        }
                    }
                    return None;
                }
            }
            UiEventKind::Changed
                if self.mode == FileDialogMode::Save && (e.widget == p.browser.table || e.widget == p.browser.grid) =>
            {
                // a file clicked gives its name
                if let ([one], Some(n)) = (self.panel.selected(ui).as_slice(), p.name) {
                    if one.kind == super::EntryKind::File {
                        let _ = self.put_name(ui, n, &one.display_name());
                    }
                }
            }
            _ => {}
        }
        match self.panel.handle(ui, e)? {
            Activation::Files(paths) => match self.mode {
                FileDialogMode::Open => Some(self.finish_open(ui, paths)),
                FileDialogMode::Save => {
                    if let (Some(n), Some(name)) = (p.name, paths.first().and_then(|f| f.file_name())) {
                        let _ = self.put_name(ui, n, &name.to_string_lossy());
                    }
                    self.accept(ui)
                }
            },
            Activation::Dragged(paths) => {
                self.dragged = paths;
                None
            }
            Activation::Entered(_) | Activation::None => None,
        }
    }

    fn take_path(&mut self, ui: &mut Ui) -> Option<FileDialogResult> {
        match self.panel.take_path(ui) {
            Ok(Activation::Files(paths)) => match self.mode {
                FileDialogMode::Open => Some(self.finish_open(ui, paths)),
                FileDialogMode::Save => {
                    let name = paths.first()?.file_name()?.to_string_lossy().into_owned();
                    let _ = self.put_name(ui, self.parts.name?, &name);
                    self.accept(ui)
                }
            },
            Ok(_) => None,
            Err(m) => {
                let _ = ui.message_dialog("Cannot open", &m);
                None
            }
        }
    }

    /// Open or Save pressed (or Enter).
    fn accept(&mut self, ui: &mut Ui) -> Option<FileDialogResult> {
        match self.mode {
            FileDialogMode::Open => match self.panel.activate(ui) {
                Activation::Files(paths) => Some(self.finish_open(ui, paths)),
                _ => None,
            },
            FileDialogMode::Save => self.save(ui),
        }
    }

    fn finish_open(&mut self, ui: &mut Ui, paths: Vec<PathBuf>) -> FileDialogResult {
        self.panel.used(ui);
        let _ = ui.close_dialog(self.parts.dialog, ACCEPT);
        self.panel.rest();
        FileDialogResult::Opened(paths)
    }

    /// Puts a name in the name field.
    fn put_name(&mut self, ui: &mut Ui, field: WidgetId, name: &str) -> Result<(), UiError> {
        self.offered = save::OfferedExt::put(name, &self.formats);
        ui.set_text(field, name)
    }

    /// The name taken: a folder is gone into; a file that exists asks first; else done.
    fn save(&mut self, ui: &mut Ui) -> Option<FileDialogResult> {
        let n = self.parts.name?;
        let text = self.offered.name(ui.text(n).unwrap_or(""), &self.formats).trim().to_string();
        if let Some(why) = save::bad_name(&text) {
            let _ = ui.message_dialog("Cannot save", why);
            return None;
        }
        let typed = self.panel.resolve(Path::new(&text));
        if typed.is_dir() {
            let _ = self.panel.go(ui, &typed, true);
            let name = self.name.clone();
            let _ = self.put_name(ui, n, &name);
            let _ = ui.focus(n);
            return None;
        }
        let file_name = typed.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let (name, format) = save::resolve_name(&file_name, &self.formats, self.format);
        if format != self.format {
            let _ = self.choose_format(ui, format);
        }
        let folder = typed.parent().map(Path::to_path_buf).unwrap_or_default();
        if folder.is_dir() && !self.panel.allows(&folder) {
            let msg = format!("\"{}\" is outside the folder this dialog keeps to.", folder.display());
            let _ = ui.message_dialog("Cannot save", &msg);
            return None;
        }
        if !folder.is_dir() {
            let msg = format!("There is no folder \"{}\".", folder.display());
            let _ = ui.message_dialog("Cannot save", &msg);
            return None;
        }
        let path = folder.join(&name);
        let _ = self.put_name(ui, n, &name);
        if path.is_dir() {
            let _ = self.panel.go(ui, &path, true);
            return None;
        }
        if path.exists() {
            let text = format!("\"{name}\" exists already in \"{}\".\nReplace it?", folder.display());
            if let Ok(q) = ui.question_dialog("Replace file", &text, Buttons::YesNo) {
                self.confirm = Some((q, path));
            }
            return None;
        }
        Some(self.finish_save(ui, path))
    }

    fn finish_save(&mut self, ui: &mut Ui, path: PathBuf) -> FileDialogResult {
        if path.parent() == Some(self.panel.folder()) {
            self.panel.used(ui);
        } else if let Some(parent) = path.parent() {
            self.panel.user.add_recent(parent);
        }
        self.name = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = ui.close_dialog(self.parts.dialog, ACCEPT);
        self.panel.rest();
        FileDialogResult::Saved { path, format: self.formats[self.format].clone() }
    }

    fn choose_filter(&mut self, ui: &mut Ui, i: usize) {
        let Some((name, f)) = self.filters.get(i).cloned() else { return };
        self.filter = i;
        let _ = ui.set_text(self.parts.chooser, &name);
        let _ = ui.set_command_checked(self.choices[i], true);
        self.panel.set_filter(ui, f);
    }

    fn choose_format(&mut self, ui: &mut Ui, i: usize) -> Result<(), UiError> {
        let f = self.formats.get(i).ok_or(UiError::InvalidValue("no such format"))?;
        self.format = i;
        ui.set_text(self.parts.chooser, f.name())?;
        ui.set_command_checked(self.choices[i], true)?;
        if let Some(o) = self.parts.options {
            ui.set_enabled(o, save::has_options(f))?;
        }
        Ok(())
    }

    /// Options...: the format's main options in an inspector, in a dialog above this one (OK keeps them).
    fn open_options(&mut self, ui: &mut Ui) {
        if self.options.is_some() {
            return;
        }
        let f = self.formats[self.format].clone();
        let Ok(d) = ui.add_dialog(&format!("{} options", f.name())) else { return };
        let shared = Arc::new(Mutex::new(f));
        let made = (|| -> Result<(), UiError> {
            let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
            let insp = ui.add_inspector(body)?;
            ui.set_size(insp, Size::Fixed(360.0), Size::Fit)?;
            ui.set_inspector_source(insp, Some(Box::new(save::OptionProps(Arc::clone(&shared)))))?;
            ui.add_dialog_button(d, "Cancel", OPTIONS_CANCEL)?;
            let ok = ui.add_dialog_button(d, "OK", OPTIONS_OK)?;
            ui.set_dialog_default(d, Some(ok))?;
            ui.set_dialog_cancel(d, Some(OPTIONS_CANCEL))?;
            ui.open_dialog(d)?;
            Ok(())
        })();
        if made.is_err() {
            let _ = ui.remove(d);
            return;
        }
        self.options = Some((d, shared));
    }

    fn close_options(&mut self, ui: &mut Ui, keep: bool) {
        let Some((d, shared)) = self.options.take() else { return };
        if keep {
            self.formats[self.format] = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
        }
        if ui.is_dialog_open(d) {
            let _ = ui.close_dialog(d, OPTIONS_CANCEL);
        }
        let _ = ui.remove(d);
        if let Some(n) = self.parts.name.filter(|_| ui.is_dialog_open(self.parts.dialog)) {
            let _ = ui.focus(n);
        }
    }

    /// The dialog's widgets.
    pub fn parts(&self) -> FileDialogParts {
        self.parts
    }

    /// The folder shown.
    pub fn folder(&self) -> &Path {
        self.panel.folder()
    }

    /// Goes into a folder (as if the user had; a folder that cannot be read is an error and changes nothing).
    pub fn go(&mut self, ui: &mut Ui, folder: impl AsRef<Path>) -> Result<(), ImagingError> {
        self.opened_once = true;
        self.panel.go(ui, folder.as_ref(), true)
    }

    /// Reads the folder again now (as F5 does).
    pub fn refresh(&mut self, ui: &mut Ui) {
        self.panel.reload(ui);
    }

    /// The bookmarks and recent folders, as the user left them (keep them with
    /// [`UserPlaces::to_text`](super::UserPlaces::to_text)).
    pub fn user_places(&self) -> &UserPlaces {
        &self.panel.user
    }

    /// Replaces the bookmarks and recent folders (another dialog's, say, so an app's dialogs share them; 0.34).
    pub fn set_user_places(&mut self, ui: &mut Ui, places: UserPlaces) {
        self.panel.set_user(ui, places);
    }

    /// The formats offered, with the options chosen so far.
    pub fn formats(&self) -> &[SaveFormat] {
        &self.formats
    }

    /// The format chosen (an index into [`FileDialog::formats`]).
    pub fn format(&self) -> usize {
        self.format
    }

    /// Chooses a format (a save dialog's name keeps its text).
    pub fn set_format(&mut self, ui: &mut Ui, index: usize) -> Result<(), UiError> {
        self.choose_format(ui, index)
    }

    /// The open dialog's filter chosen (an index into the options' `filters`).
    pub fn filter(&self) -> usize {
        self.filter
    }

    /// Chooses a filter (the folder is read again).
    pub fn set_filter(&mut self, ui: &mut Ui, index: usize) -> Result<(), UiError> {
        if index >= self.filters.len() {
            return Err(UiError::InvalidValue("no such filter"));
        }
        self.choose_filter(ui, index);
        Ok(())
    }

    /// How the folder shows now.
    pub fn view(&self) -> BrowserView {
        self.panel.view
    }

    /// Shows the folder as a list or a grid.
    pub fn set_view(&mut self, ui: &mut Ui, view: BrowserView) -> Result<(), UiError> {
        self.panel.set_view(ui, view)
    }

    /// The order now.
    pub fn sort(&self) -> Sort {
        self.panel.sort()
    }

    /// Sorts the folder.
    pub fn set_sort(&mut self, ui: &mut Ui, sort: Sort) {
        self.panel.set_sort(ui, sort);
    }

    /// What the browser shows and how (keep it with [`BrowserState::to_text`]).
    pub fn state(&self, ui: &Ui) -> BrowserState {
        self.panel.state(ui)
    }

    /// Shows a state again (its folder when it can be read: an error, the rest kept, when it cannot).
    pub fn set_state(&mut self, ui: &mut Ui, state: &BrowserState) -> Result<(), ImagingError> {
        if state.folder.is_some() {
            self.opened_once = true;
        }
        self.panel.set_state(ui, state)
    }

    /// The dialog asking for a new folder's name or a new name, while it is open.
    pub fn name_dialog(&self) -> Option<WidgetId> {
        self.panel.name_dialog()
    }

    /// The path field's completions menu, once Tab has shown one.
    pub fn completion_menu(&self) -> Option<WidgetId> {
        self.panel.completion_menu()
    }

    /// The options dialog above this one, while it is open.
    pub fn options_dialog(&self) -> Option<WidgetId> {
        self.options.as_ref().map(|o| o.0)
    }

    /// The question asking to replace a file, while it is open.
    pub fn confirm_dialog(&self) -> Option<WidgetId> {
        self.confirm.as_ref().map(|c| c.0)
    }

    /// Whether file details or thumbnails asked for have not come yet (keep calling [`FileDialog::update`]).
    pub fn busy(&self) -> bool {
        self.panel.busy()
    }

    /// Shows thumbnails and the preview through another map from now on (`None`: as they are): when the window goes
    /// to a monitor with another profile (0.36; [`BrowserOptions::display`] is the first).
    pub fn set_display(&mut self, ui: &mut Ui, map: Option<Arc<dyn ColorMap>>) {
        self.panel.set_display(ui, map);
    }

    /// The thumbnailer the dialog uses (its own, or the one given).
    pub fn thumbnailer(&self) -> &Arc<Thumbnailer> {
        self.panel.thumbnailer()
    }
}
