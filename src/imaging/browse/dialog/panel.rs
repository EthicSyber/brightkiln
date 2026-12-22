//! The browser's parts, shared by the open and save dialogs and the browser panel: the top row (back, forward, up,
//! the path bar or its text field, the View menu), the places tree, the folder as a table or a thumbnail grid, and
//! the preview pane; and the model behind them (the listing and its watcher, file details and thumbnails on worker
//! threads, the history of folders).

use super::rows::{lock, place_key, zone_of, FileRows, Files, Group, PlaceList, PlaceRows, Shared, GROUPS};
use super::text::{clean, crumbs, format_dims, format_size, kind_of};
use super::{BrowserOptions, BrowserView};
use crate::actions::Mods;
use crate::imaging::browse::{
    format_time_in, Entry, EntryKind, Filter, InfoOptions, Infos, ListOptions, Listing, Place, Priority, Sort, SortKey,
    Stamp, Thumbnail, Thumbnailer, ThumbnailerOptions, UserPlaces, Watcher,
};
use crate::imaging::{ImagingError, PixelFormat};
use crate::keys::{
    BK_K_1, BK_K_2, BK_K_BACKSPACE, BK_K_F2, BK_K_F5, BK_K_H, BK_K_L, BK_K_LEFT, BK_K_N, BK_K_RIGHT, BK_K_UP,
};
use crate::surface::{Color, Surface};
use crate::ui::{
    starts_with_folded, Chord, ColorMap, CommandCheck, CommandId, ImageId, Orientation, Scope, Size, StateColors, Ui,
    UiError, UiEvent, UiEventKind, WidgetId,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The table's columns: what each sorts by.
const COLUMNS: [(&str, SortKey); 5] = [
    ("Name", SortKey::Name),
    ("Size", SortKey::Size),
    ("Kind", SortKey::Kind),
    ("Dimensions", SortKey::Dimensions),
    ("Date", SortKey::Modified),
];
/// The empty space the path bar keeps after its parts, in logical pixels.
const MIN_EMPTY: f32 = 48.0;
/// The preview pane's picture side, in logical pixels.
pub(crate) const PREVIEW: f32 = 256.0;
/// Marks a thumbnail request as the preview's (the grid's are the entry keys, salted).
const PREVIEW_MARK: u64 = 0x5052_4556_4945_5721;
/// The most crumbs the path bar keeps commands for (deeper paths show their first parts under "...").
const MAX_CRUMBS: usize = 64;
/// The most completions a path's popup offers.
const MAX_COMPLETIONS: usize = 32;
/// The panes' weights at first: places, the folder, the preview.
pub(crate) const PANES: [f32; 3] = [1.0, 4.4, 1.5];
/// A name dialog's results.
const NAME_OK: u32 = 1;
const NAME_CANCEL: u32 = 2;

/// Each panel's salt: requests to a shared thumbnailer are keyed by entry key xor salt.
static SALTS: AtomicU64 = AtomicU64::new(0);

fn next_salt() -> u64 {
    // splitmix64 of a counter: well apart for each panel, never 0
    let mut z = SALTS.fetch_add(1, Ordering::Relaxed).wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) | 1
}

/// The widgets a browser is made of (to style, focus or test them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowserParts {
    /// The column holding everything.
    pub root: WidgetId,
    /// Back, forward and up one folder.
    pub back: WidgetId,
    /// Forward again.
    pub forward: WidgetId,
    /// Up to the parent folder.
    pub up: WidgetId,
    /// The path bar: a row of one button per part of the folder's path (after `more`), then `filler`.
    pub path_bar: WidgetId,
    /// "...": the parts that do not fit, as a menu.
    pub more: WidgetId,
    /// The bar's empty space: a click turns the bar into `path_field`.
    pub filler: WidgetId,
    /// The path as text (shown in place of the bar by Ctrl+L or a click on its empty space).
    pub path_field: WidgetId,
    /// Opens the View menu.
    pub view_button: WidgetId,
    /// The View menu (list or grid, hidden files, refresh, sorting).
    pub view_menu: WidgetId,
    /// The places tree.
    pub places: WidgetId,
    /// The folder as a table (list view).
    pub table: WidgetId,
    /// The folder as a thumbnail grid (grid view).
    pub grid: WidgetId,
    /// A message in place of the folder (it cannot be read, or is empty).
    pub message: WidgetId,
    /// The preview pane's picture.
    pub preview: WidgetId,
    /// The preview pane's lines: name, kind, dimensions, size, date.
    pub details: [WidgetId; 5],
    /// The context menu of the folder's entries (Open, Add to bookmarks).
    pub entry_menu: WidgetId,
    /// The context menu of the places (Remove bookmark).
    pub place_menu: WidgetId,
    /// The preview pane (a column).
    pub side: WidgetId,
    /// The column holding the folder's views.
    pub main: WidgetId,
}

/// The commands a panel runs (unnamed; bound to shortcuts in its scope).
struct Cmds {
    back: CommandId,
    forward: CommandId,
    up: CommandId,
    list: CommandId,
    grid: CommandId,
    hidden: CommandId,
    refresh: CommandId,
    location: CommandId,
    sort: [CommandId; 5],
    descending: CommandId,
    open: CommandId,
    bookmark: CommandId,
    unbookmark: CommandId,
    new_folder: CommandId,
    rename: CommandId,
    crumbs: Vec<CommandId>,
    completions: Vec<CommandId>,
}

/// What a name dialog asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Purpose {
    /// A new folder in the folder shown when it was asked for.
    NewFolder(PathBuf),
    /// The entry at this path renamed, in its own folder.
    Rename(PathBuf),
}

/// A name dialog open above the browser: the dialog, its field, what it is for.
#[derive(Clone, Debug)]
struct NameAsk {
    dialog: WidgetId,
    field: WidgetId,
    purpose: Purpose,
}

/// What a thumbnail request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Grid(u64),
    Preview(u64),
}

/// What activating entries asks of the panel's owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Activation {
    /// Nothing to do (no entry, or only folders that could not be entered).
    None,
    /// The panel went into this folder.
    Entered(PathBuf),
    /// These files were activated.
    Files(Vec<PathBuf>),
    /// These files and folders are dragged out.
    Dragged(Vec<PathBuf>),
}

pub(crate) struct Panel {
    pub parts: BrowserParts,
    cmds: Cmds,
    files: Shared,
    places: Arc<Mutex<PlaceList>>,
    pub user: UserPlaces,
    system: Vec<Place>,
    /// The folder the panel keeps to (`BrowserOptions::root`) as given (shown first), and with links followed
    /// (what folders are checked against).
    root: Option<(PathBuf, PathBuf)>,
    listing: Option<Listing>,
    watcher: Option<Watcher>,
    infos: Infos,
    info_asked: HashSet<u64>,
    thumbs: Arc<Thumbnailer>,
    salt: u64,
    pending: HashMap<u64, Want>,
    preview_key: Option<u64>,
    preview_image: ImageId,
    history: Vec<PathBuf>,
    at: usize,
    pub view: BrowserView,
    hidden: bool,
    sort: Sort,
    filter: Filter,
    utc_offset: Option<i32>,
    watch: std::time::Duration,
    display: Option<Arc<dyn ColorMap>>,
    crumb_row: WidgetId,
    crumb_buttons: Vec<(WidgetId, PathBuf)>,
    crumb_menu: Option<WidgetId>,
    crumb_items: Vec<WidgetId>,
    bar_dirty: bool,
    pub editing_path: bool,
    rows_dirty: bool,
    resort: bool,
    error: Option<String>,
    name_ask: Option<NameAsk>,
    complete_menu: Option<WidgetId>,
    complete_items: Vec<WidgetId>,
    completions: Vec<String>,
}

fn flat(ui: &Ui) -> crate::ui::WidgetStyle {
    let mut s = ui.theme().button;
    let clear = Color::new(0, 0, 0, 0);
    for st in [&mut s.normal, &mut s.hovered, &mut s.pressed, &mut s.disabled] {
        *st = StateColors { background: clear, border: clear, text: st.text };
    }
    s.border_width = 0.0;
    s
}

/// A small icon drawn in code: a folder (a tab and a body) or a page with a folded corner.
fn icon(folder: bool) -> Surface {
    let mut s = Surface::new(16, 16);
    let (body, line) = if folder {
        (Color::new(222, 180, 90, 255), Color::new(150, 110, 40, 255))
    } else {
        (Color::new(236, 238, 242, 255), Color::new(120, 126, 140, 255))
    };
    for y in 0..16 {
        for x in 0..16 {
            let inside = if folder {
                (2..14).contains(&y) && (1..15).contains(&x) && !(y < 4 && x > 7)
            } else {
                (1..15).contains(&y) && (3..13).contains(&x) && !(y < 5 && x > 8 + (y - 1))
            };
            let edge = inside
                && (if folder {
                    y == 2 || y == 13 || x == 1 || x == 14 || (y == 4 && x > 7)
                } else {
                    y == 1 || y == 14 || x == 3 || x == 12 || x == 8 + (y - 1) || (y == 4 && x >= 9)
                });
            if inside {
                s.set(x, y, if edge { line } else { body });
            }
        }
    }
    s
}

impl Panel {
    /// Builds the parts inside `parent`; shortcuts are bound in `scope` (the dialog, or the panel's root).
    pub fn new(ui: &mut Ui, parent: WidgetId, scope: Option<WidgetId>, o: &BrowserOptions) -> Result<Panel, UiError> {
        let root = ui.add_column(parent)?;
        ui.set_size(root, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_gap(root, 6.0)?;
        let top = ui.add_row(root)?;
        ui.set_size(top, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(top, 4.0)?;
        let back = ui.add_button(top, "<")?;
        let forward = ui.add_button(top, ">")?;
        let up = ui.add_button(top, "Up")?;
        let path_bar = ui.add_row(top)?;
        ui.set_size(path_bar, Size::Fill(1.0), Size::Fit)?;
        ui.set_gap(path_bar, 2.0)?;
        let more = ui.add_button(path_bar, "...")?;
        ui.set_visible(more, false)?;
        let crumb_row = ui.add_row(path_bar)?;
        ui.set_gap(crumb_row, 2.0)?;
        let filler = ui.add_button(path_bar, "")?;
        ui.set_size(filler, Size::Fill(1.0), Size::Fit)?;
        ui.set_style(filler, Some(flat(ui)))?;
        let path_field = ui.add_text_input(top, "")?;
        ui.set_size(path_field, Size::Fill(1.0), Size::Fit)?;
        ui.set_placeholder(path_field, "Folder path")?;
        ui.set_visible(path_field, false)?;
        let view_button = ui.add_button(top, "View")?;
        let split = ui.add_split(root, Orientation::Horizontal)?;
        ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0))?;
        let places = ui.add_tree(split)?;
        ui.set_size(places, Size::Fill(1.0), Size::Fill(1.0))?;
        let main = ui.add_column(split)?;
        ui.set_size(main, Size::Fill(1.0), Size::Fill(1.0))?;
        let table = ui.add_table(main)?;
        ui.set_size(table, Size::Fill(1.0), Size::Fill(1.0))?;
        for (i, (title, _)) in COLUMNS.iter().enumerate() {
            let w = [Size::Fill(1.0), Size::Fixed(80.0), Size::Fixed(96.0), Size::Fixed(96.0), Size::Fixed(146.0)][i];
            ui.add_table_column(table, title, w)?;
        }
        let grid = ui.add_thumbnail_grid(main)?;
        ui.set_size(grid, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_thumbnail_size(grid, o.thumbnail_size.clamp(16.0, 1024.0))?;
        let message = ui.add_label(main, "")?;
        ui.set_visible(message, false)?;
        let side = ui.add_column(split)?;
        ui.set_size(side, Size::Fill(1.0), Size::Fill(1.0))?;
        ui.set_gap(side, 4.0)?;
        let preview_image = ui.register_image(&Surface::new(1, 1))?;
        let preview = ui.add_image(side, preview_image)?;
        ui.set_visible(preview, false)?;
        let mut details = [preview; 5];
        for d in &mut details {
            *d = ui.add_label(side, "")?;
        }
        for (w, weight) in [places, main, side].into_iter().zip(PANES) {
            ui.set_pane_weight(w, weight)?;
        }
        let multi = if o.multiple { crate::ui::SelectionMode::Multi } else { crate::ui::SelectionMode::Single };
        ui.set_selection_mode(table, multi)?;
        ui.set_selection_mode(grid, multi)?;
        ui.set_rows_drag_out(table, true)?;
        ui.set_rows_drag_out(grid, true)?;
        ui.set_selection_mode(places, crate::ui::SelectionMode::Single)?;
        if let Some(d) = &o.display {
            ui.set_thumbnail_display(grid, Some(Arc::clone(d)))?;
        }

        // Commands and menus.
        let salt = next_salt();
        let group = (salt >> 32) as u32;
        let cmd = |ui: &mut Ui| ui.add_command(None);
        let cmds = Cmds {
            back: cmd(ui)?,
            forward: cmd(ui)?,
            up: cmd(ui)?,
            list: cmd(ui)?,
            grid: cmd(ui)?,
            hidden: cmd(ui)?,
            refresh: cmd(ui)?,
            location: cmd(ui)?,
            sort: [cmd(ui)?, cmd(ui)?, cmd(ui)?, cmd(ui)?, cmd(ui)?],
            descending: cmd(ui)?,
            open: cmd(ui)?,
            bookmark: cmd(ui)?,
            unbookmark: cmd(ui)?,
            new_folder: cmd(ui)?,
            rename: cmd(ui)?,
            crumbs: Vec::new(),
            completions: Vec::new(),
        };
        ui.set_command_check(cmds.list, CommandCheck::Radio(group))?;
        ui.set_command_check(cmds.grid, CommandCheck::Radio(group))?;
        ui.set_command_check(cmds.hidden, CommandCheck::Check)?;
        for c in cmds.sort {
            ui.set_command_check(c, CommandCheck::Radio(group ^ 1))?;
        }
        ui.set_command_check(cmds.descending, CommandCheck::Check)?;
        let view_menu = ui.add_menu(root, "View")?;
        ui.add_menu_item(view_menu, "&List", Some(cmds.list))?;
        ui.add_menu_item(view_menu, "&Grid", Some(cmds.grid))?;
        ui.add_menu_separator(view_menu)?;
        let sort_menu = ui.add_menu(view_menu, "&Sort by")?;
        for ((title, _), c) in COLUMNS.iter().zip(cmds.sort) {
            ui.add_menu_item(sort_menu, title, Some(c))?;
        }
        ui.add_menu_separator(sort_menu)?;
        ui.add_menu_item(sort_menu, "&Descending", Some(cmds.descending))?;
        ui.add_menu_separator(view_menu)?;
        ui.add_menu_item(view_menu, "Show &hidden files", Some(cmds.hidden))?;
        ui.add_menu_item(view_menu, "&Refresh", Some(cmds.refresh))?;
        ui.add_menu_item(view_menu, "Type a &location", Some(cmds.location))?;
        let entry_menu = ui.add_menu(root, "Entry")?;
        ui.add_menu_item(entry_menu, "&Open", Some(cmds.open))?;
        ui.add_menu_item(entry_menu, "Add to &bookmarks", Some(cmds.bookmark))?;
        ui.add_menu_separator(entry_menu)?;
        ui.add_menu_item(entry_menu, "&Rename...", Some(cmds.rename))?;
        ui.add_menu_item(entry_menu, "&New folder...", Some(cmds.new_folder))?;
        ui.set_context_menu(table, Some(entry_menu))?;
        ui.set_context_menu(grid, Some(entry_menu))?;
        let place_menu = ui.add_menu(root, "Place")?;
        ui.add_menu_item(place_menu, "&Remove bookmark", Some(cmds.unbookmark))?;
        ui.set_context_menu(places, Some(place_menu))?;
        let scope = Scope::Widget(scope.unwrap_or(root));
        let bind = |ui: &mut Ui, c: CommandId, ch: Chord| ui.bind_shortcut(c, ch, scope);
        bind(ui, cmds.back, Chord::new(BK_K_LEFT, Mods::ALT))?;
        bind(ui, cmds.forward, Chord::new(BK_K_RIGHT, Mods::ALT))?;
        bind(ui, cmds.up, Chord::new(BK_K_UP, Mods::ALT))?;
        bind(ui, cmds.up, Chord::new(BK_K_BACKSPACE, Mods::NONE))?;
        bind(ui, cmds.list, Chord::primary(BK_K_1, Mods::NONE))?;
        bind(ui, cmds.grid, Chord::primary(BK_K_2, Mods::NONE))?;
        bind(ui, cmds.hidden, Chord::primary(BK_K_H, Mods::NONE))?;
        bind(ui, cmds.refresh, Chord::new(BK_K_F5, Mods::NONE))?;
        bind(ui, cmds.location, Chord::primary(BK_K_L, Mods::NONE))?;
        bind(ui, cmds.new_folder, Chord::primary(BK_K_N, Mods::SHIFT))?;
        bind(ui, cmds.rename, Chord::new(BK_K_F2, Mods::NONE))?;
        ui.set_tab_completes(path_field, true)?;

        let files: Shared = Arc::new(Mutex::new(Files {
            zone: zone_of(o.utc_offset),
            folder_icon: Some(ui.register_image(&icon(true))?),
            file_icon: Some(ui.register_image(&icon(false))?),
            ..Files::default()
        }));
        ui.set_view_source(table, Box::new(FileRows(Arc::clone(&files))))?;
        ui.set_view_source(grid, Box::new(FileRows(Arc::clone(&files))))?;
        let place_list = Arc::new(Mutex::new(PlaceList::default()));
        ui.set_view_source(places, Box::new(PlaceRows(Arc::clone(&place_list))))?;
        let thumbs = match &o.thumbnailer {
            Some(t) => Arc::clone(t),
            None => {
                let t = Thumbnailer::new(ThumbnailerOptions { threads: 2, disk: None, ..Default::default() });
                Arc::new(t.map_err(|_| UiError::InvalidValue("worker threads could not be started"))?)
            }
        };
        let infos = Infos::new(2, InfoOptions::default())
            .map_err(|_| UiError::InvalidValue("worker threads could not be started"))?;
        let parts = BrowserParts {
            root,
            back,
            forward,
            up,
            path_bar,
            more,
            filler,
            path_field,
            view_button,
            view_menu,
            places,
            table,
            grid,
            message,
            preview,
            details,
            entry_menu,
            place_menu,
            side,
            main,
        };
        let mut p = Panel {
            parts,
            cmds,
            files,
            places: place_list,
            user: o.places.clone(),
            system: o.system_places.clone().unwrap_or_else(crate::imaging::browse::places),
            root: o.root.as_ref().map(|r| (r.clone(), std::fs::canonicalize(r).unwrap_or_else(|_| r.clone()))),
            listing: None,
            watcher: None,
            infos,
            info_asked: HashSet::new(),
            thumbs,
            salt,
            pending: HashMap::new(),
            preview_key: None,
            preview_image,
            history: Vec::new(),
            at: 0,
            view: o.view,
            hidden: o.hidden,
            sort: o.sort,
            filter: o.filter.clone(),
            utc_offset: o.utc_offset,
            watch: o.watch_interval,
            display: o.display.clone(),
            crumb_row,
            crumb_buttons: Vec::new(),
            crumb_menu: None,
            crumb_items: Vec::new(),
            bar_dirty: true,
            editing_path: false,
            rows_dirty: false,
            resort: false,
            error: None,
            name_ask: None,
            complete_menu: None,
            complete_items: Vec::new(),
            completions: Vec::new(),
        };
        p.set_view(ui, o.view)?;
        p.sort_checks(ui)?;
        ui.set_command_checked(p.cmds.hidden, p.hidden)?;
        p.rebuild_places(ui);
        Ok(p)
    }

    /// Shows thumbnails and the preview through another map (or none).
    pub fn set_display(&mut self, ui: &mut Ui, map: Option<Arc<dyn ColorMap>>) {
        let key = |m: &Option<Arc<dyn ColorMap>>| m.as_ref().map(|m| m.key());
        if key(&map) == key(&self.display) {
            return;
        }
        let _ = ui.set_thumbnail_display(self.parts.grid, map.clone());
        self.display = map;
        self.preview_key = None; // (asked for again: the thumbnailer keeps it)
        self.details(ui);
    }

    /// The folder shown (empty before the first).
    pub fn folder(&self) -> &Path {
        self.listing.as_ref().map_or(Path::new(""), |l| l.path())
    }

    /// The view that shows the folder now.
    pub fn view_widget(&self) -> WidgetId {
        match self.view {
            BrowserView::List => self.parts.table,
            BrowserView::Grid => self.parts.grid,
        }
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    pub fn thumbnailer(&self) -> &Arc<Thumbnailer> {
        &self.thumbs
    }

    fn list_options(&self) -> ListOptions {
        ListOptions { filter: self.filter.clone(), hidden: self.hidden, sort: self.sort, ..ListOptions::default() }
    }

    /// Changes which files are listed (the folder is read again).
    pub fn set_filter(&mut self, ui: &mut Ui, filter: Filter) {
        self.filter = filter;
        self.reload(ui);
    }

    /// Shows the first folder: `folder`, else the root, else the home folder, else the current one; the root (or
    /// the current folder) when that cannot be read.
    pub(crate) fn start(&mut self, ui: &mut Ui, folder: Option<&Path>) {
        let home = || {
            crate::imaging::browse::places()
                .into_iter()
                .find(|p| p.kind == crate::imaging::browse::PlaceKind::Home)
                .map(|p| p.path)
        };
        let cwd = std::env::current_dir().unwrap_or_default();
        let root = self.root.as_ref().map(|(given, _)| given.clone());
        let start = folder.map(Path::to_path_buf).or_else(|| root.clone()).or_else(home);
        let start = start.unwrap_or_else(|| cwd.clone());
        if self.go(ui, &start, true).is_err() {
            let fallback = root.unwrap_or(cwd);
            let _ = self.go(ui, &fallback, true);
        }
    }

    /// Whether the panel may show `folder` (always, without a root; else when it is the root or inside it, links
    /// followed).
    pub(crate) fn allows(&self, folder: &Path) -> bool {
        match &self.root {
            None => true,
            Some((_, r)) => std::fs::canonicalize(folder).is_ok_and(|f| f.starts_with(r)),
        }
    }

    /// Goes into `folder` (relative to the one shown, `~` for home); `history`: a new step of back and forward.
    /// A folder outside the root is an error.
    pub fn go(&mut self, ui: &mut Ui, folder: &Path, history: bool) -> Result<(), ImagingError> {
        let path = self.resolve(folder);
        if !self.allows(&path) {
            return Err(ImagingError::invalid(format!(
                "\"{}\" is outside the folder this browser keeps to",
                path.display()
            )));
        }
        let listing = Listing::read(&path, &self.list_options())?;
        if history {
            self.history.truncate(if self.history.is_empty() { 0 } else { self.at + 1 });
            if self.history.last() != Some(&path) {
                self.history.push(path.clone());
            }
            self.at = self.history.len() - 1;
        }
        self.show(ui, listing);
        Ok(())
    }

    /// A path typed or given, made absolute against the folder shown (`~` is the home folder).
    pub fn resolve(&self, p: &Path) -> PathBuf {
        let text = p.to_string_lossy();
        let home =
            self.system.iter().find(|p| p.kind == crate::imaging::browse::PlaceKind::Home).map(|p| p.path.clone());
        let p = match (text.strip_prefix('~'), home) {
            (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
                h.join(rest.trim_start_matches(['/', '\\']))
            }
            _ => p.to_path_buf(),
        };
        let base = match self.folder() {
            f if f.as_os_str().is_empty() => std::env::current_dir().unwrap_or_default(),
            f => f.to_path_buf(),
        };
        clean(&base, &p)
    }

    /// Reads the folder shown again (new options: hidden files, a filter).
    pub fn reload(&mut self, ui: &mut Ui) {
        let Some(path) = self.listing.as_ref().map(|l| l.path().to_path_buf()) else { return };
        match Listing::read(&path, &self.list_options()) {
            Ok(l) => self.show(ui, l),
            Err(e) => self.set_error(ui, Some(e.message)),
        }
    }

    /// Shows a new listing: drops what was asked for the old one, watches the new one, asks for its details.
    fn show(&mut self, ui: &mut Ui, mut listing: Listing) {
        for k in self.pending.keys() {
            self.thumbs.cancel(*k);
        }
        self.pending.clear();
        self.infos.cancel_all();
        self.info_asked.clear();
        self.preview_key = None;
        listing.set_sort(self.sort, |_| None);
        self.watcher = Some(Watcher::new(&listing, self.watch));
        {
            let mut f = lock(&self.files);
            f.zone = zone_of(self.utc_offset); // (asked again: the user may have changed it, or travelled)
            f.dims.clear();
            f.set_entries(listing.entries());
        }
        for e in listing.entries().iter().filter(|e| e.kind == EntryKind::File) {
            self.infos.request(e.key, listing.path().join(&e.name), Priority::Later);
            self.info_asked.insert(e.key);
        }
        self.listing = Some(listing);
        for v in [self.parts.table, self.parts.grid] {
            let _ = ui.set_selection(v, &[]);
            let _ = ui.view_invalidate(v);
            let _ = ui.forget_thumbnail(v, None);
        }
        let first = lock(&self.files).entries.first().map(|e| e.key);
        if let Some(k) = first {
            for v in [self.parts.table, self.parts.grid] {
                let _ = ui.set_view_cursor(v, k);
                let _ = ui.set_selection(v, &[]);
                let _ = ui.scroll_to_row(v, k);
            }
        }
        let error = self.listing.as_ref().and_then(|l| l.error().map(str::to_string));
        self.set_error(ui, error);
        self.editing_path = false;
        self.show_bar(ui);
        self.bar_dirty = true;
        self.update_buttons(ui);
        self.mark_place(ui);
        self.details(ui);
    }

    /// Shows a message in place of the folder (or the folder again with none; "Empty folder" when it is empty).
    fn set_error(&mut self, ui: &mut Ui, error: Option<String>) {
        self.error = error.clone();
        let empty = self.listing.as_ref().is_some_and(|l| l.is_empty());
        let text = error.or_else(|| empty.then(|| "Empty folder".to_string()));
        let _ = ui.set_text(self.parts.message, text.as_deref().unwrap_or(""));
        let _ = ui.set_visible(self.parts.message, text.is_some());
    }

    fn update_buttons(&mut self, ui: &mut Ui) {
        let can_back = self.at > 0;
        let can_forward = self.at + 1 < self.history.len();
        let can_up = self.folder().parent().is_some();
        let _ = ui.set_enabled(self.parts.back, can_back);
        let _ = ui.set_enabled(self.parts.forward, can_forward);
        let _ = ui.set_enabled(self.parts.up, can_up);
        let _ = ui.set_command_enabled(self.cmds.back, can_back);
        let _ = ui.set_command_enabled(self.cmds.forward, can_forward);
        let _ = ui.set_command_enabled(self.cmds.up, can_up);
    }

    /// Back (`-1`) or forward (`1`) in the history; a folder that cannot be read any more is skipped.
    pub fn step_history(&mut self, ui: &mut Ui, dir: i32) {
        let mut at = self.at as i64;
        loop {
            at += dir as i64;
            if at < 0 || at >= self.history.len() as i64 {
                return;
            }
            let path = self.history[at as usize].clone();
            if let Ok(l) = Listing::read(&path, &self.list_options()) {
                self.at = at as usize;
                self.show(ui, l);
                return;
            }
        }
    }

    /// Up to the parent folder, with the folder left selected.
    pub fn go_up(&mut self, ui: &mut Ui) {
        let here = self.folder().to_path_buf();
        let Some(parent) = here.parent().map(Path::to_path_buf) else { return };
        if self.go(ui, &parent, true).is_ok() {
            if let Some(name) = here.file_name() {
                let key = self.listing.as_ref().and_then(|l| l.key_of(name));
                if let Some(k) = key {
                    let v = self.view_widget();
                    let _ = ui.set_view_cursor(v, k);
                    let _ = ui.set_selection(v, &[k]);
                    let _ = ui.scroll_to_row(v, k);
                    self.details(ui);
                }
            }
        }
    }

    // ---- the path bar

    /// One button per part of the folder's path, all shown; the next update hides the first ones that do not fit.
    fn show_bar(&mut self, ui: &mut Ui) {
        for (b, _) in self.crumb_buttons.drain(..) {
            let _ = ui.remove(b);
        }
        let parts = crumbs(self.folder());
        for (name, path) in parts {
            let Ok(b) = ui.add_button(self.crumb_row, &name) else { break };
            self.crumb_buttons.push((b, path));
        }
        let _ = ui.set_visible(self.parts.more, false);
        let _ = ui.set_visible(self.parts.path_bar, !self.editing_path);
        let _ = ui.set_visible(self.parts.path_field, self.editing_path);
    }

    /// Hides the path bar's first parts while it does not fit, showing "..." for them.
    /// Fits the path bar: hides its first parts (behind "...") until the rest fits with at least `MIN_EMPTY` logical
    /// pixels of empty space after them, to click for the path as text.
    fn fit_bar(&mut self, ui: &mut Ui) {
        self.bar_dirty = false;
        if self.editing_path || self.crumb_buttons.is_empty() {
            return;
        }
        for (b, _) in &self.crumb_buttons {
            let _ = ui.set_visible(*b, true);
        }
        let _ = ui.set_visible(self.parts.more, false);
        ui.layout();
        let fits = |ui: &Ui, p: &Panel| {
            let (Some(bar), Some(last)) =
                (ui.rect(p.parts.path_bar), p.crumb_buttons.last().and_then(|(b, _)| ui.rect(*b)))
            else {
                return true;
            };
            last.x + last.w + (MIN_EMPTY * ui.scale()).round() as i32 <= bar.x + bar.w
        };
        if fits(ui, self) {
            return;
        }
        let _ = ui.set_visible(self.parts.more, true);
        // keep at least the last part
        for i in 0..self.crumb_buttons.len() - 1 {
            let _ = ui.set_visible(self.crumb_buttons[i].0, false);
            ui.layout();
            if fits(ui, self) {
                break;
            }
        }
    }

    /// The "..." menu: the parts hidden, each a command from the pool.
    fn open_more(&mut self, ui: &mut Ui) {
        let hidden: Vec<(String, usize)> = self
            .crumb_buttons
            .iter()
            .enumerate()
            .filter(|(_, (b, _))| !ui.is_visible(*b))
            .map(|(i, (b, _))| (ui.text(*b).unwrap_or("").to_string(), i))
            .take(MAX_CRUMBS)
            .collect();
        let menu = self.crumb_menu(ui);
        let Some(menu) = menu else { return };
        while self.cmds.crumbs.len() < hidden.len() {
            let Ok(c) = ui.add_command(None) else { return };
            self.cmds.crumbs.push(c);
        }
        for (k, (name, _)) in hidden.iter().enumerate() {
            match self.crumb_items.get(k) {
                Some(&item) => {
                    let _ = ui.set_text(item, name);
                    let _ = ui.set_visible(item, true);
                }
                None => {
                    if let Ok(item) = ui.add_menu_item(menu, name, Some(self.cmds.crumbs[k])) {
                        self.crumb_items.push(item);
                    }
                }
            }
        }
        for &item in self.crumb_items.iter().skip(hidden.len()) {
            let _ = ui.set_visible(item, false);
        }
        if let Some(r) = ui.rect(self.parts.more) {
            let _ = ui.open_menu(menu, r.x, r.y + r.h);
        }
    }

    fn crumb_menu(&mut self, ui: &mut Ui) -> Option<WidgetId> {
        if self.crumb_menu.is_none() {
            self.crumb_menu = ui.add_menu(self.parts.root, "Path").ok();
        }
        self.crumb_menu
    }

    /// Shows the path as text (Ctrl+L, a click on the bar's empty space), selected, with the focus.
    pub fn edit_path(&mut self, ui: &mut Ui) {
        self.editing_path = true;
        let text = self.folder().to_string_lossy().into_owned();
        let f = self.parts.path_field;
        let _ = ui.set_text(f, &text);
        let _ = ui.set_visible(self.parts.path_bar, false);
        let _ = ui.set_visible(f, true);
        let _ = ui.focus(f);
        let _ = ui.set_text_selection(f, 0, ui.text_len(f).unwrap_or(0));
    }

    /// Back to the path bar, the focus on the folder's view.
    pub fn stop_editing(&mut self, ui: &mut Ui) {
        self.editing_path = false;
        let _ = ui.set_visible(self.parts.path_bar, true);
        let _ = ui.set_visible(self.parts.path_field, false);
        let _ = ui.focus(self.view_widget());
        self.bar_dirty = true;
    }

    /// The path field's text taken: a folder is gone into; a file is given back to the owner.
    pub fn take_path(&mut self, ui: &mut Ui) -> Result<Activation, String> {
        let text = ui.text(self.parts.path_field).unwrap_or("").trim().to_string();
        if text.is_empty() {
            self.stop_editing(ui);
            return Ok(Activation::None);
        }
        let path = self.resolve(Path::new(&text));
        if path.is_dir() {
            self.go(ui, &path, true).map_err(|e| e.message)?;
            self.stop_editing(ui);
            return Ok(Activation::Entered(path));
        }
        if path.is_file() {
            if let Some(parent) = path.parent() {
                let parent = parent.to_path_buf();
                self.go(ui, &parent, true).map_err(|e| e.message)?;
            }
            self.stop_editing(ui);
            return Ok(Activation::Files(vec![path]));
        }
        Err(format!("There is no folder or file named \"{}\".", path.display()))
    }

    // ---- views

    /// Shows the folder as a table or a grid (the selection and cursor carried over).
    pub fn set_view(&mut self, ui: &mut Ui, view: BrowserView) -> Result<(), UiError> {
        let (from, to) = match view {
            BrowserView::List => (self.parts.grid, self.parts.table),
            BrowserView::Grid => (self.parts.table, self.parts.grid),
        };
        if view != self.view {
            let sel = ui.selection(from).unwrap_or_default();
            let cursor = ui.view_cursor(from);
            ui.set_selection(to, &sel)?;
            if let Some(c) = cursor {
                ui.set_view_cursor(to, c)?;
                let _ = ui.scroll_to_row(to, c);
            }
        }
        let focused = ui.focused() == Some(from);
        self.view = view;
        ui.set_visible(self.parts.table, view == BrowserView::List)?;
        ui.set_visible(self.parts.grid, view == BrowserView::Grid)?;
        ui.set_command_checked(self.cmds.list, view == BrowserView::List)?;
        ui.set_command_checked(self.cmds.grid, view == BrowserView::Grid)?;
        if focused {
            ui.focus(to)?;
        }
        Ok(())
    }

    fn sort_checks(&mut self, ui: &mut Ui) -> Result<(), UiError> {
        let col = COLUMNS.iter().position(|c| c.1 == self.sort.key).unwrap_or(0);
        ui.set_command_checked(self.cmds.sort[col], true)?;
        ui.set_command_checked(self.cmds.descending, self.sort.descending)?;
        ui.set_sort_indicator(self.parts.table, Some((col, !self.sort.descending)))
    }

    /// Sorts the folder again.
    pub fn set_sort(&mut self, ui: &mut Ui, sort: Sort) {
        self.sort = sort;
        let _ = self.sort_checks(ui);
        self.resort = true;
        self.apply_sort(ui);
    }

    fn apply_sort(&mut self, ui: &mut Ui) {
        self.resort = false;
        let Some(l) = self.listing.as_mut() else { return };
        let dims = lock(&self.files).dims.clone();
        l.set_sort(self.sort, |k| dims.get(&k).copied());
        lock(&self.files).set_entries(l.entries());
        for v in [self.parts.table, self.parts.grid] {
            let _ = ui.view_invalidate(v);
        }
    }

    /// The entries selected in the view shown, in the folder's order.
    pub fn selected(&self, ui: &Ui) -> Vec<Entry> {
        let sel: HashSet<u64> = ui.selection(self.view_widget()).unwrap_or_default().into_iter().collect();
        lock(&self.files).entries.iter().filter(|e| sel.contains(&e.key)).cloned().collect()
    }

    /// The entry under the view's cursor.
    pub fn cursor(&self, ui: &mut Ui) -> Option<Entry> {
        let k = ui.view_cursor(self.view_widget())?;
        let f = lock(&self.files);
        f.index.get(&k).map(|&i| f.entries[i].clone())
    }

    pub fn path_of(&self, e: &Entry) -> PathBuf {
        self.folder().join(&e.name)
    }

    /// Enter or a double click on the folder's view: a folder under the cursor (alone selected, or nothing
    /// selected) is gone into; else the selected files are activated.
    pub fn activate(&mut self, ui: &mut Ui) -> Activation {
        let sel = self.selected(ui);
        let cursor = self.cursor(ui);
        let only_folder = match (&cursor, sel.as_slice()) {
            (Some(c), []) if c.kind == EntryKind::Folder => Some(c.clone()),
            (_, [one]) if one.kind == EntryKind::Folder => Some(one.clone()),
            _ => None,
        };
        if let Some(f) = only_folder {
            let path = self.path_of(&f);
            return match self.go(ui, &path, true) {
                Ok(()) => Activation::Entered(path),
                Err(e) => {
                    let _ = ui.message_dialog("Cannot open folder", &e.message);
                    Activation::None
                }
            };
        }
        let files: Vec<PathBuf> = sel.iter().filter(|e| e.kind == EntryKind::File).map(|e| self.path_of(e)).collect();
        if files.is_empty() {
            Activation::None
        } else {
            Activation::Files(files)
        }
    }

    // ---- places

    fn rebuild_places(&mut self, ui: &mut Ui) {
        let mut groups = Vec::new();
        for g in GROUPS {
            let ps = match g {
                Group::System => self.system.clone(),
                Group::Bookmarks => self.user.bookmarks.clone(),
                Group::Recent => self.user.recent_places(),
            };
            if !ps.is_empty() {
                groups.push((g, ps));
            }
        }
        self.places.lock().unwrap_or_else(|p| p.into_inner()).groups = groups;
        let _ = ui.view_invalidate(self.parts.places);
        for g in GROUPS {
            let _ = ui.set_expanded(self.parts.places, g as u64, true);
        }
        self.mark_place(ui);
    }

    /// Selects the place that is the folder shown, if one is.
    fn mark_place(&mut self, ui: &mut Ui) {
        let here = self.folder().to_path_buf();
        let key = {
            let l = self.places.lock().unwrap_or_else(|p| p.into_inner());
            l.groups.iter().find_map(|(g, ps)| ps.iter().position(|p| p.path == here).map(|i| place_key(*g, i)))
        };
        let _ = ui.set_selection(self.parts.places, key.as_slice());
        if let Some(k) = key {
            let _ = ui.set_view_cursor(self.parts.places, k);
        }
    }

    /// Bookmarks a folder (the folder shown when none).
    pub fn bookmark(&mut self, ui: &mut Ui, path: &Path) {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        self.user.add_bookmark(&name, path);
        self.rebuild_places(ui);
    }

    /// Replaces the bookmarks and recent folders.
    pub fn set_user(&mut self, ui: &mut Ui, places: UserPlaces) {
        if self.user != places {
            self.user = places;
            self.rebuild_places(ui);
        }
    }

    /// A folder used: first among the recent ones.
    pub fn used(&mut self, ui: &mut Ui) {
        let here = self.folder().to_path_buf();
        if !here.as_os_str().is_empty() {
            self.user.add_recent(here);
            self.rebuild_places(ui);
        }
    }

    // ---- the preview pane

    /// The preview pane for the selection: one file's picture and details, or a count of what is selected.
    fn details(&mut self, ui: &mut Ui) {
        let sel = self.selected(ui);
        let lines: [String; 5] = match sel.as_slice() {
            [] => Default::default(),
            [e] => {
                let (dims, zone) = {
                    let f = lock(&self.files);
                    (f.dims.get(&e.key).copied(), f.zone.clone())
                };
                [
                    e.display_name(),
                    kind_of(e),
                    dims.map(format_dims).unwrap_or_default(),
                    if e.kind == EntryKind::Folder { String::new() } else { format_size(e.size) },
                    e.modified.map(|t| format_time_in(t, &zone)).unwrap_or_default(),
                ]
            }
            many => {
                let bytes: u64 = many.iter().filter(|e| e.kind == EntryKind::File).map(|e| e.size).sum();
                [format!("{} items", many.len()), format_size(bytes), String::new(), String::new(), String::new()]
            }
        };
        for (w, t) in self.parts.details.iter().zip(&lines) {
            let _ = ui.set_text(*w, t);
            let _ = ui.set_visible(*w, !t.is_empty());
        }
        let one = match sel.as_slice() {
            [e] if e.kind == EntryKind::File => Some(e.clone()),
            _ => None,
        };
        match one {
            Some(e) if self.preview_key == Some(e.key) => {}
            Some(e) => {
                self.preview_key = Some(e.key);
                let _ = ui.set_visible(self.parts.preview, false);
                let side = (PREVIEW * ui.scale()).round().max(1.0) as u32;
                let k = e.key ^ self.salt ^ PREVIEW_MARK;
                self.pending.insert(k, Want::Preview(e.key));
                self.thumbs.request(k, self.path_of(&e), Stamp::of(&e), side, Priority::Visible);
            }
            None => {
                self.preview_key = None;
                let _ = ui.set_visible(self.parts.preview, false);
            }
        }
    }

    fn show_preview(&mut self, ui: &mut Ui, t: &Thumbnail) {
        let Some(s) = self.surface(t) else { return };
        let scale = ui.scale();
        let (w, h) = (s.width() as f32 / scale, s.height() as f32 / scale);
        let _ = ui.update_image(self.preview_image, &s);
        let _ = ui.set_size(self.parts.preview, Size::Fixed(w), Size::Fixed(h));
        let _ = ui.set_visible(self.parts.preview, true);
    }

    /// A thumbnail as a surface for the UI, through the display map for the preview.
    fn surface(&self, t: &Thumbnail) -> Option<Surface> {
        let r = t.raster.convert(PixelFormat::RGBA8, &Default::default()).ok()?;
        let mut px = r.to_bytes();
        if let Some(d) = &self.display {
            d.map_rgba8(&mut px);
        }
        Surface::from_rgba(r.width(), r.height(), px)
    }

    // ---- each frame

    /// Takes in what the workers and the watcher found. Whether anything changed.
    pub fn update(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        // The watcher's changes.
        let changes = self.watcher.as_ref().map(Watcher::poll).unwrap_or_default();
        if !changes.is_empty() {
            changed = true;
            let dims = lock(&self.files).dims.clone();
            if let Some(l) = self.listing.as_mut() {
                let applied = l.apply(&changes, |k| dims.get(&k).copied());
                let folder = l.path().to_path_buf();
                for k in applied.changed.iter().chain(&applied.added) {
                    if let Some(e) = l.entry(*k).cloned() {
                        let p = folder.join(&e.name);
                        if applied.changed.contains(k) {
                            self.thumbs.forget(&p);
                            let _ = ui.forget_thumbnail(self.parts.grid, Some(*k));
                            lock(&self.files).dims.remove(k);
                            if self.preview_key == Some(*k) {
                                self.preview_key = None;
                            }
                        }
                        if e.kind == EntryKind::File {
                            self.infos.request(*k, p, Priority::Soon);
                            self.info_asked.insert(*k);
                        }
                    }
                }
                lock(&self.files).set_entries(l.entries());
            }
            let error = self.listing.as_ref().and_then(|l| l.error().map(str::to_string));
            self.set_error(ui, error);
            self.rows_dirty = true;
            self.details(ui);
        }
        // File details.
        let infos = self.infos.poll();
        if !infos.is_empty() {
            let mut f = lock(&self.files);
            for (k, r) in infos {
                if let Ok(i) = r {
                    f.dims.insert(k, i.size());
                    changed = true;
                }
            }
            drop(f);
            self.rows_dirty = true;
            if self.sort.key == SortKey::Dimensions {
                self.resort = true;
            }
        }
        // Thumbnails.
        let pending = &self.pending;
        let answers = self.thumbs.poll_where(|k| pending.contains_key(&k));
        for (k, r) in answers {
            let Some(want) = self.pending.remove(&k) else { continue };
            let Ok(t) = r else { continue };
            changed = true;
            match want {
                Want::Grid(key) => {
                    let Ok(r) = t.raster.convert(PixelFormat::RGBA8, &Default::default()) else { continue };
                    if let Some(s) = Surface::from_rgba(r.width(), r.height(), r.to_bytes()) {
                        let _ = ui.set_thumbnail(self.parts.grid, key, &s);
                    }
                }
                Want::Preview(key) if self.preview_key == Some(key) => self.show_preview(ui, &t),
                Want::Preview(_) => {}
            }
        }
        if self.resort {
            self.apply_sort(ui);
        }
        if self.rows_dirty {
            self.rows_dirty = false;
            for v in [self.parts.table, self.parts.grid] {
                let _ = ui.view_invalidate(v);
            }
            self.details(ui);
        }
        if self.bar_dirty {
            self.fit_bar(ui);
        }
        changed
    }

    /// Handles an event about the panel's own widgets. Gives what activating entries asks of the owner, or `None`
    /// for an event that is not the panel's.
    pub fn handle(&mut self, ui: &mut Ui, e: &UiEvent) -> Option<Activation> {
        let p = self.parts;
        if let Some(a) = self.name_ask.clone().filter(|a| a.dialog == e.widget) {
            if let UiEventKind::DialogResponse { result } = e.kind {
                self.name_answer(ui, &a, result);
            }
            return Some(Activation::None);
        }
        match e.kind {
            UiEventKind::Complete if e.widget == p.path_field => self.complete(ui),
            UiEventKind::Clicked if e.widget == p.back => self.step_history(ui, -1),
            UiEventKind::Clicked if e.widget == p.forward => self.step_history(ui, 1),
            UiEventKind::Clicked if e.widget == p.up => self.go_up(ui),
            UiEventKind::Clicked if e.widget == p.filler => self.edit_path(ui),
            UiEventKind::Clicked if e.widget == p.more => self.open_more(ui),
            UiEventKind::Clicked if e.widget == p.view_button => {
                if let Some(r) = ui.rect(p.view_button) {
                    let _ = ui.open_menu(p.view_menu, r.x, r.y + r.h);
                }
            }
            UiEventKind::Clicked => {
                let path = self.crumb_buttons.iter().find(|(b, _)| *b == e.widget).map(|(_, p)| p.clone())?;
                if path != self.folder() {
                    let _ = self.go(ui, &path, true);
                }
            }
            UiEventKind::Command { command } => return self.command(ui, command),
            UiEventKind::Submitted if e.widget == p.path_field => {
                return Some(match self.take_path(ui) {
                    Ok(a) => a,
                    Err(m) => {
                        let _ = ui.message_dialog("Cannot open", &m);
                        Activation::None
                    }
                });
            }
            UiEventKind::Back if e.widget == p.path_field => self.stop_editing(ui),
            UiEventKind::Submitted if e.widget == p.table || e.widget == p.grid => return Some(self.activate(ui)),
            UiEventKind::DragOut { .. } if e.widget == p.table || e.widget == p.grid => {
                let paths: Vec<PathBuf> = self.selected(ui).iter().map(|e| self.path_of(e)).collect();
                return (!paths.is_empty()).then_some(Activation::Dragged(paths));
            }
            UiEventKind::Changed if e.widget == p.table || e.widget == p.grid => self.details(ui),
            UiEventKind::Changed if e.widget == p.places => {
                let key = ui.selection(p.places).unwrap_or_default().first().copied()?;
                let path =
                    self.places.lock().unwrap_or_else(|x| x.into_inner()).place(key).map(|pl| pl.path.clone())?;
                if path != self.folder() {
                    if let Err(err) = self.go(ui, &path, true) {
                        let _ = ui.message_dialog("Cannot open folder", &err.message);
                        self.mark_place(ui);
                    }
                }
            }
            UiEventKind::RowMoved { key, index } if e.widget == p.places => {
                if Group::of_key(key) == Some(Group::Bookmarks) {
                    let i = (key & 0xffff_ffff) as usize;
                    if i < self.user.bookmarks.len() {
                        let b = self.user.bookmarks.remove(i);
                        let to = (index as usize).min(self.user.bookmarks.len());
                        self.user.bookmarks.insert(to, b);
                        self.rebuild_places(ui);
                    }
                }
            }
            UiEventKind::Sorted { column, ascending } if e.widget == p.table => {
                let key = COLUMNS.get(column as usize)?.1;
                self.set_sort(ui, Sort { key, descending: !ascending, folders_first: true });
            }
            UiEventKind::ThumbnailWanted { key } if e.widget == p.grid => {
                let entry = {
                    let f = lock(&self.files);
                    f.index.get(&key).map(|&i| f.entries[i].clone())
                }?;
                let side = (ui.thumbnail_size(p.grid).unwrap_or(96.0) * ui.scale()).round().max(1.0) as u32;
                let k = key ^ self.salt;
                let (path, stamp) = (self.path_of(&entry), Stamp::of(&entry));
                match entry.kind {
                    EntryKind::File => self.thumbs.request(k, path, stamp, side, Priority::Visible),
                    EntryKind::Folder => self.thumbs.request_folder(k, path, stamp, side, Priority::Visible),
                    EntryKind::Other => return Some(Activation::None),
                }
                self.pending.insert(k, Want::Grid(key));
            }
            _ => return None,
        }
        Some(Activation::None)
    }

    fn command(&mut self, ui: &mut Ui, c: CommandId) -> Option<Activation> {
        let k = &self.cmds;
        if c == k.back {
            self.step_history(ui, -1);
        } else if c == k.forward {
            self.step_history(ui, 1);
        } else if c == k.up {
            self.go_up(ui);
        } else if c == k.list {
            let _ = self.set_view(ui, BrowserView::List);
        } else if c == k.grid {
            let _ = self.set_view(ui, BrowserView::Grid);
        } else if c == k.hidden {
            self.hidden = ui.command_checked(c).unwrap_or(!self.hidden);
            self.reload(ui);
        } else if c == k.refresh {
            if let Some(w) = &self.watcher {
                let changes = w.poll_now();
                drop(changes); // read again whole: the simplest correct refresh
            }
            self.reload(ui);
        } else if c == k.location {
            self.edit_path(ui);
        } else if let Some(i) = k.sort.iter().position(|&s| s == c) {
            self.set_sort(ui, Sort { key: COLUMNS[i].1, ..self.sort });
        } else if c == k.descending {
            let d = ui.command_checked(c).unwrap_or(!self.sort.descending);
            self.set_sort(ui, Sort { descending: d, ..self.sort });
        } else if c == k.open {
            return Some(self.activate(ui));
        } else if c == k.bookmark {
            let target = match self.cursor(ui) {
                Some(e) if e.kind == EntryKind::Folder => self.path_of(&e),
                _ => self.folder().to_path_buf(),
            };
            self.bookmark(ui, &target);
        } else if c == k.unbookmark {
            let key = ui.view_cursor(self.parts.places)?;
            if Group::of_key(key) == Some(Group::Bookmarks) {
                let path = self.places.lock().unwrap_or_else(|x| x.into_inner()).place(key).map(|p| p.path.clone())?;
                self.user.remove_bookmark(&path);
                self.rebuild_places(ui);
            }
        } else if c == k.new_folder {
            self.ask_new_folder(ui);
        } else if c == k.rename {
            self.ask_rename(ui);
        } else if let Some(i) = k.completions.iter().position(|&x| x == c) {
            let text = self.completions.get(i)?.clone();
            let f = self.parts.path_field;
            let _ = ui.set_text(f, &text);
            let _ = ui.focus(f);
            let n = ui.text_len(f).unwrap_or(0);
            let _ = ui.set_text_selection(f, n, n);
        } else {
            let i = k.crumbs.iter().position(|&x| x == c)?;
            let hidden: Vec<PathBuf> =
                self.crumb_buttons.iter().filter(|(b, _)| !ui.is_visible(*b)).map(|(_, p)| p.clone()).collect();
            let path = hidden.get(i)?.clone();
            let _ = self.go(ui, &path, true);
        }
        Some(Activation::None)
    }

    // ---- new folders and renaming

    /// Opens a dialog asking for a name (`initial`, its stem selected) above everything.
    fn ask_name(&mut self, ui: &mut Ui, title: &str, initial: &str, purpose: Purpose) {
        if self.name_ask.is_some() {
            return;
        }
        let Ok(d) = ui.add_dialog(title) else { return };
        let made = (|| -> Result<WidgetId, UiError> {
            let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
            let field = ui.add_text_input(body, initial)?;
            ui.set_size(field, Size::Fixed(320.0), Size::Fit)?;
            ui.add_dialog_button(d, "Cancel", NAME_CANCEL)?;
            let ok = ui.add_dialog_button(d, "OK", NAME_OK)?;
            ui.set_dialog_default(d, Some(ok))?;
            ui.set_dialog_cancel(d, Some(NAME_CANCEL))?;
            ui.set_dialog_hold(d, true)?;
            ui.open_dialog(d)?;
            ui.focus(field)?;
            let stem = match initial.rfind('.') {
                Some(i) if i > 0 => i,
                _ => initial.len(),
            };
            ui.set_text_selection(field, 0, stem)?;
            Ok(field)
        })();
        match made {
            Ok(field) => self.name_ask = Some(NameAsk { dialog: d, field, purpose }),
            Err(_) => {
                let _ = ui.remove(d);
            }
        }
    }

    /// New folder (Ctrl+Shift+N, the entries' menu): asks for a name, "New folder" (or "New folder 2", ...) at first.
    pub fn ask_new_folder(&mut self, ui: &mut Ui) {
        let here = self.folder().to_path_buf();
        if here.as_os_str().is_empty() {
            return;
        }
        let name = (1..1000)
            .map(|i| if i == 1 { "New folder".to_string() } else { format!("New folder {i}") })
            .find(|n| !here.join(n).exists())
            .unwrap_or_else(|| "New folder".into());
        let here = self.folder().to_path_buf();
        self.ask_name(ui, "New folder", &name, Purpose::NewFolder(here));
    }

    /// Rename (F2, the entries' menu): asks for a new name for the entry under the cursor.
    pub fn ask_rename(&mut self, ui: &mut Ui) {
        let Some(e) = self.cursor(ui) else { return };
        let path = self.path_of(&e);
        self.ask_name(ui, "Rename", &e.display_name(), Purpose::Rename(path));
    }

    /// A name dialog answered: OK makes the folder or renames, keeping the dialog with a message when that fails.
    fn name_answer(&mut self, ui: &mut Ui, a: &NameAsk, result: u32) {
        if result != NAME_OK {
            self.close_name(ui);
            return;
        }
        let name = ui.text(a.field).unwrap_or("").trim().to_string();
        let bad = super::save::bad_name(&name).or_else(|| {
            (name.contains('/') || (cfg!(windows) && name.contains('\\'))).then_some("A name cannot hold a slash.")
        });
        if let Some(why) = bad {
            let _ = ui.message_dialog("Cannot use that name", why);
            return;
        }
        // The folder the name was asked in, not the one shown now: the browser may have moved since.
        let target = match &a.purpose {
            Purpose::NewFolder(dir) => dir.join(&name),
            Purpose::Rename(from) => from.parent().unwrap_or(Path::new("")).join(&name),
        };
        let done = match &a.purpose {
            Purpose::NewFolder(_) if target.exists() => Err(format!("\"{name}\" exists already.")),
            Purpose::NewFolder(_) => std::fs::create_dir(&target).map_err(|e| e.to_string()),
            Purpose::Rename(from) if *from == target => Ok(()),
            Purpose::Rename(_) if target.exists() => Err(format!("\"{name}\" exists already.")),
            Purpose::Rename(from) => {
                let r = std::fs::rename(from, &target).map_err(|e| e.to_string());
                if r.is_ok() {
                    self.thumbs.forget(from);
                }
                r
            }
        };
        if let Err(m) = done {
            let _ = ui.message_dialog("Cannot do that", &m);
            return;
        }
        self.close_name(ui);
        self.reload(ui);
        let key = self.listing.as_ref().and_then(|l| l.key_of(std::ffi::OsStr::new(&name)));
        if let Some(k) = key {
            let v = self.view_widget();
            let _ = ui.set_selection(v, &[k]);
            let _ = ui.set_view_cursor(v, k);
            let _ = ui.scroll_to_row(v, k);
            let _ = ui.focus(v);
            self.details(ui);
        }
    }

    fn close_name(&mut self, ui: &mut Ui) {
        if let Some(a) = self.name_ask.take() {
            if ui.is_dialog_open(a.dialog) {
                let _ = ui.close_dialog(a.dialog, NAME_CANCEL);
            }
            let _ = ui.remove(a.dialog);
        }
    }

    /// The name dialog open, if one is.
    pub fn name_dialog(&self) -> Option<WidgetId> {
        self.name_ask.as_ref().map(|a| a.dialog)
    }

    // ---- completing a typed path

    /// Tab in the path field: the part after the last slash completed from its folder's entries (case ignored):
    /// one match taken whole (a folder with a slash), several to what they share; Tab again with nothing more to
    /// add shows them in a menu.
    fn complete(&mut self, ui: &mut Ui) {
        let f = self.parts.path_field;
        let text = ui.text(f).unwrap_or("").to_string();
        let seps: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
        let (head, part) = match text.rfind(seps) {
            Some(i) => (text[..=i].to_string(), text[i + 1..].to_string()),
            None => (String::new(), text.clone()),
        };
        let dir = if head.is_empty() { self.folder().to_path_buf() } else { self.resolve(Path::new(&head)) };
        let show_hidden = self.hidden || part.starts_with('.');
        let mut matches: Vec<(String, bool)> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter_map(|e| {
                        let name = e.file_name().into_string().ok()?;
                        let dir = e.path().is_dir();
                        Some((name, dir))
                    })
                    .filter(|(n, _)| (show_hidden || !n.starts_with('.')) && starts_with_folded(n, &part))
                    .collect()
            })
            .unwrap_or_default();
        matches.sort_by(|a, b| crate::imaging::browse::natural_cmp(&a.0, &b.0));
        let sep = std::path::MAIN_SEPARATOR;
        let full = |(n, d): &(String, bool)| format!("{head}{n}{}", if *d { sep.to_string() } else { String::new() });
        let set = |ui: &mut Ui, t: &str| {
            let _ = ui.set_text(f, t);
            let n = ui.text_len(f).unwrap_or(0);
            let _ = ui.set_text_selection(f, n, n);
        };
        match matches.len() {
            0 => {}
            1 => set(ui, &full(&matches[0])),
            _ => {
                // What every match begins with (as type-ahead compares), spelled as the first one.
                let first = matches[0].0.as_str();
                let typed = crate::unicode::match_prefix(first, &part).unwrap_or(0);
                let mut common = first;
                for (m, _) in &matches[1..] {
                    while !starts_with_folded(m, common) {
                        common = &common[..crate::unicode::prev_grapheme_boundary(common, common.len())];
                    }
                }
                if common.len() > typed {
                    let prefix = common.to_string();
                    set(ui, &format!("{head}{prefix}"));
                } else {
                    self.completions = matches.iter().take(MAX_COMPLETIONS).map(full).collect();
                    let names: Vec<String> = matches.iter().take(MAX_COMPLETIONS).map(|m| m.0.clone()).collect();
                    self.open_completions(ui, &names);
                }
            }
        }
    }

    fn open_completions(&mut self, ui: &mut Ui, names: &[String]) {
        if self.complete_menu.is_none() {
            self.complete_menu = ui.add_menu(self.parts.root, "Complete").ok();
        }
        let Some(menu) = self.complete_menu else { return };
        while self.cmds.completions.len() < names.len() {
            let Ok(c) = ui.add_command(None) else { return };
            self.cmds.completions.push(c);
        }
        for (k, name) in names.iter().enumerate() {
            let text = name.replace('&', "&&");
            match self.complete_items.get(k) {
                Some(&item) => {
                    let _ = ui.set_text(item, &text);
                    let _ = ui.set_visible(item, true);
                }
                None => {
                    if let Ok(item) = ui.add_menu_item(menu, &text, Some(self.cmds.completions[k])) {
                        self.complete_items.push(item);
                    }
                }
            }
        }
        for &item in self.complete_items.iter().skip(names.len()) {
            let _ = ui.set_visible(item, false);
        }
        if let Some(r) = ui.rect(self.parts.path_field) {
            let _ = ui.open_menu(menu, r.x, r.y + r.h);
        }
    }

    /// The completions' menu, once made.
    pub fn completion_menu(&self) -> Option<WidgetId> {
        self.complete_menu
    }

    // ---- state

    /// What the browser shows and how.
    pub fn state(&self, ui: &Ui) -> super::BrowserState {
        let p = self.parts;
        let w = |id| ui.pane_weight(id).unwrap_or(1.0);
        super::BrowserState {
            folder: (!self.folder().as_os_str().is_empty()).then(|| self.folder().to_path_buf()),
            view: self.view,
            sort: self.sort,
            hidden: self.hidden,
            panes: [w(p.places), w(p.main), w(p.side)],
            thumbnail_size: ui.thumbnail_size(p.grid).unwrap_or(96.0),
        }
    }

    /// Shows a state again: the view, order, hidden files, panes and box size, then its folder when it can be read
    /// (an error, the rest kept, when it cannot).
    pub fn set_state(&mut self, ui: &mut Ui, s: &super::BrowserState) -> Result<(), ImagingError> {
        let p = self.parts;
        let ui_err = |e: UiError| ImagingError::new(crate::imaging::ErrorKind::Invalid, format!("{e:?}"));
        self.set_view(ui, s.view).map_err(ui_err)?;
        for (w, weight) in [p.places, p.main, p.side].into_iter().zip(s.panes) {
            ui.set_pane_weight(w, weight).map_err(ui_err)?;
        }
        ui.set_thumbnail_size(p.grid, s.thumbnail_size).map_err(ui_err)?;
        let hidden_changed = s.hidden != self.hidden;
        self.hidden = s.hidden;
        let _ = ui.set_command_checked(self.cmds.hidden, s.hidden);
        self.set_sort(ui, s.sort);
        match &s.folder {
            Some(f) if f != self.folder() => self.go(ui, f, true)?,
            _ if hidden_changed => self.reload(ui),
            _ => {}
        }
        Ok(())
    }

    /// Whether details or thumbnails asked for have not come yet.
    pub fn busy(&self) -> bool {
        self.infos.pending() > 0 || !self.pending.is_empty()
    }

    /// Lets go of what the panel asked the workers for (the dialog closed).
    pub fn rest(&mut self) {
        for k in self.pending.keys() {
            self.thumbs.cancel(*k);
        }
        self.pending.clear();
        self.preview_key = None;
        self.infos.cancel_all();
    }
}
