//! The browser as a panel of its own (for an app's dock): the file dialogs' parts without their buttons.

use super::panel::{Activation, Panel};
use super::{BrowserOptions, BrowserParts, BrowserState, BrowserView};
use crate::imaging::browse::{Sort, Thumbnailer, UserPlaces};
use crate::imaging::ImagingError;
use crate::ui::ColorMap;
use crate::ui::{Ui, UiError, UiEvent, WidgetId};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What happened in a [`Browser`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserEvent {
    /// Files were opened (Enter, a double click, the entry menu's Open, a file's path typed).
    Activated(Vec<PathBuf>),
    /// The selection changed (the files and folders selected, in the folder's order).
    Selected(Vec<PathBuf>),
    /// The folder shown changed.
    FolderChanged(PathBuf),
    /// Files and folders are dragged out of the browser (0.36): give them to the system while the button is held
    /// (`Display::drag_files`).
    DragOut(Vec<PathBuf>),
}

/// The image browser as a panel inside the app's own layout (a dock panel, say): places, the path bar, the folder
/// as a table or thumbnails and the preview pane, with the file dialogs' keys and menus ([`FileDialog`](super::FileDialog)
/// is this in a dialog). Call [`Browser::update`] each frame and give it every event ([`Browser::handle`]).
///
/// ```
/// use brightkiln::imaging::browse::{Browser, BrowserOptions};
/// use brightkiln::ui::Ui;
///
/// let dir = std::env::temp_dir().join(format!("bk_browser_doc_{}", std::process::id()));
/// std::fs::create_dir_all(dir.join("Holiday")).unwrap();
/// let mut ui = Ui::new(900, 600);
/// let o = BrowserOptions { folder: Some(dir.clone()), ..Default::default() };
/// let root = ui.root();
/// let mut b = Browser::new(&mut ui, root, o).unwrap();
/// assert_eq!(b.folder(), dir);
/// b.go(&mut ui, "Holiday").unwrap();
/// assert_eq!(b.folder(), dir.join("Holiday"));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub struct Browser {
    panel: Panel,
    last: PathBuf,
}

impl Browser {
    /// Makes the browser inside `parent` (filling it) and shows the start folder. Like the dialogs, it adds about
    /// twenty unnamed commands to the `Ui`; its shortcuts work while the focus is inside it.
    pub fn new(ui: &mut Ui, parent: WidgetId, o: BrowserOptions) -> Result<Browser, UiError> {
        let mut panel = Panel::new(ui, parent, None, &o)?;
        panel.start(ui, o.folder.as_deref());
        let last = panel.folder().to_path_buf();
        Ok(Browser { panel, last })
    }

    /// Takes in what the workers and the folder's watcher found: call it each frame. Whether anything changed.
    pub fn update(&mut self, ui: &mut Ui) -> bool {
        self.panel.update(ui)
    }

    /// Handles one of the `Ui`'s events (give it every event; others are left alone).
    pub fn handle(&mut self, ui: &mut Ui, e: &UiEvent) -> Option<BrowserEvent> {
        let p = self.panel.parts;
        let selection =
            matches!(e.kind, crate::ui::UiEventKind::Changed) && (e.widget == p.table || e.widget == p.grid);
        let a = self.panel.handle(ui, e)?;
        if self.panel.folder() != self.last {
            self.last = self.panel.folder().to_path_buf();
            return Some(BrowserEvent::FolderChanged(self.last.clone()));
        }
        match a {
            Activation::Files(paths) => {
                self.panel.used(ui);
                Some(BrowserEvent::Activated(paths))
            }
            Activation::Dragged(paths) => Some(BrowserEvent::DragOut(paths)),
            _ if selection => Some(BrowserEvent::Selected(self.selection(ui))),
            _ => None,
        }
    }

    /// The browser's widgets.
    pub fn parts(&self) -> BrowserParts {
        self.panel.parts
    }

    /// The folder shown.
    pub fn folder(&self) -> &Path {
        self.panel.folder()
    }

    /// Goes into a folder (relative to the one shown; `~` for home).
    pub fn go(&mut self, ui: &mut Ui, folder: impl AsRef<Path>) -> Result<(), ImagingError> {
        self.panel.go(ui, folder.as_ref(), true)?;
        self.last = self.panel.folder().to_path_buf();
        Ok(())
    }

    /// Reads the folder again now (as F5 does).
    pub fn refresh(&mut self, ui: &mut Ui) {
        self.panel.reload(ui);
    }

    /// The files and folders selected, in the folder's order.
    pub fn selection(&self, ui: &Ui) -> Vec<PathBuf> {
        self.panel.selected(ui).iter().map(|e| self.panel.path_of(e)).collect()
    }

    /// The bookmarks and recent folders, as the user left them.
    pub fn user_places(&self) -> &UserPlaces {
        &self.panel.user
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

    /// Whether file details or thumbnails asked for have not come yet (keep calling [`Browser::update`]).
    pub fn busy(&self) -> bool {
        self.panel.busy()
    }

    /// What the browser shows and how (keep it with [`BrowserState::to_text`]).
    pub fn state(&self, ui: &Ui) -> BrowserState {
        self.panel.state(ui)
    }

    /// Shows a state again (its folder when it can be read: an error, the rest kept, when it cannot).
    pub fn set_state(&mut self, ui: &mut Ui, state: &BrowserState) -> Result<(), ImagingError> {
        self.panel.set_state(ui, state)?;
        self.last = self.panel.folder().to_path_buf();
        Ok(())
    }

    /// Asks for a new folder's name (as Ctrl+Shift+N does), then makes it in the folder shown.
    pub fn new_folder(&mut self, ui: &mut Ui) {
        self.panel.ask_new_folder(ui);
    }

    /// Asks for a new name for the entry under the cursor (as F2 does).
    pub fn rename(&mut self, ui: &mut Ui) {
        self.panel.ask_rename(ui);
    }

    /// The dialog asking for a name, while it is open.
    pub fn name_dialog(&self) -> Option<WidgetId> {
        self.panel.name_dialog()
    }

    /// Shows thumbnails and the preview through another map from now on (`None`: as they are): when the window goes
    /// to a monitor with another profile (0.36; [`BrowserOptions::display`](super::BrowserOptions::display) is the first`]).
    pub fn set_display(&mut self, ui: &mut Ui, map: Option<Arc<dyn ColorMap>>) {
        self.panel.set_display(ui, map);
    }

    /// The thumbnailer the browser uses.
    pub fn thumbnailer(&self) -> &Arc<Thumbnailer> {
        self.panel.thumbnailer()
    }
}
