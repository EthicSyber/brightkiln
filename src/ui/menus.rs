//! Commands, menu bars, menus and context menus. A command is what a menu item and a shortcut run; its state
//! (enabled, checkable, checked, radio group) is shared by every item showing it. Menus are widgets (so their items
//! take `set_text`, `set_enabled`, `set_visible` and styles) that are never laid out in the tree: an open menu is a
//! popup over everything, laid out, drawn and given input here (`layout::run` calls [`Ui::layout_popups`],
//! `draw::build` calls [`Ui::draw_popups`], and the input calls ask the `menu_*` functions first).

use super::layout::prect;
use super::{check, Content, DrawCmd, ImageId, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, ROOT};
use crate::actions::Mods;
use crate::keys::{
    BK_K_DOWN, BK_K_END, BK_K_ESCAPE, BK_K_F10, BK_K_F2, BK_K_HOME, BK_K_KP_ENTER, BK_K_LALT, BK_K_LEFT, BK_K_MENU,
    BK_K_RALT, BK_K_RETURN, BK_K_RIGHT, BK_K_SPACE, BK_K_UP, KEYS,
};
use crate::surface::{Color, Rect};
use std::collections::BTreeMap;

/// The most commands a [`Ui`] holds.
const MAX_COMMANDS: usize = 1 << 20;
/// How deep submenus nest.
const MAX_DEPTH: usize = 32;
/// Logical pixels the wheel scrolls a long menu per line.
const WHEEL_LINE: f32 = 40.0;

/// A command: what a menu item or a shortcut runs, numbered from 1 by [`Ui::add_command`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u32);

/// Whether a command is checkable ([`Ui::set_command_check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandCheck {
    /// A plain command (the default).
    None,
    /// Checked or not: running it flips it, and its menu items show a check mark when checked.
    Check,
    /// One of a group (by number): running it checks it and unchecks the group's others; its items show a dot.
    Radio(u32),
}

/// Which keyboard conventions a [`Ui`] follows ([`Ui::set_platform`]): the shortcuts' primary modifier and labels,
/// and how the menu bar is reached from the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    /// macOS: primary is Cmd, labels say Cmd, Option, Control; F10 or Ctrl+F2 reach the menu bar (Alt, which types
    /// characters there, does not).
    Mac,
    /// Windows, Linux and the rest: primary is Ctrl; F10 or a tap of Alt reach the menu bar, Alt+letter opens a menu
    /// by its mnemonic.
    Other,
}

impl Platform {
    /// The platform brightkiln was built for.
    pub fn native() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Other
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Command {
    pub(super) name: Option<String>,
    enabled: bool,
    check: CommandCheck,
    checked: bool,
    pub(super) binds: Vec<(super::Chord, super::Scope)>,
}

/// A menu item's settings.
#[derive(Clone, Debug)]
pub(super) struct ItemState {
    pub(super) text: String,
    pub(super) command: CommandId,
    pub(super) icon: Option<ImageId>,
}

/// Where a popup goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Its corner at a point (a context menu), flipped to stay in the viewport.
    Point([f32; 2]),
    /// Under (or over) a menu bar title.
    Below([f32; 4]),
    /// Beside the parent popup, level with its row that opened it (the row's index there).
    Side(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    Item,
    Sub,
    Separator,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    item: WidgetId,
    top: f32,
    bottom: f32,
    kind: RowKind,
}

/// Column positions in a popup's rows, from the row's left edge (logical).
#[derive(Clone, Copy, Debug, Default)]
struct Cols {
    mark: f32,
    icon: f32,
    label: f32,
    shortcut_right: f32,
    arrow: f32,
}

/// An open menu.
#[derive(Clone, Debug)]
pub(super) struct Popup {
    pub(super) menu: WidgetId,
    target: Option<WidgetId>,
    place: Place,
    bar: Option<(WidgetId, usize)>,
    hot: Option<usize>,
    scroll: f32,
    rows: Vec<Row>,
    rect: [f32; 4],
    view: [f32; 4],
    content: f32,
    cols: Cols,
    strip: f32,
}

impl Popup {
    fn new(menu: WidgetId, place: Place) -> Popup {
        Popup {
            menu,
            target: None,
            place,
            bar: None,
            hot: None,
            scroll: 0.0,
            rows: Vec::new(),
            rect: [0.0; 4],
            view: [0.0; 4],
            content: 0.0,
            cols: Cols::default(),
            strip: 0.0,
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.content - (self.view[3] - self.view[1])).max(0.0)
    }

    /// The row under a logical point inside the view, if any.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let v = self.view;
        if x < v[0] || x >= v[2] || y < v[1] || y >= v[3] {
            return None;
        }
        let cy = y - v[1] + self.scroll;
        let i = self.rows.partition_point(|r| r.bottom <= cy);
        self.rows.get(i).filter(|r| r.top <= cy).map(|_| i)
    }
}

/// Menus and commands state of a [`Ui`].
#[derive(Debug)]
pub(super) struct MenuSys {
    pub(super) commands: Vec<Command>,
    pub(super) popups: Vec<Popup>,
    /// A menu bar reached from the keyboard with no menu open: its highlighted title.
    bar_kb: Option<(WidgetId, usize)>,
    bar_hover: Option<(WidgetId, usize)>,
    context: BTreeMap<WidgetId, WidgetId>,
    /// A press happened since the menus opened (so a release chooses).
    armed: bool,
    /// Pointer buttons whose press the menus took (their releases are taken too).
    held: Vec<i32>,
    alt_tap: bool,
    alt_down: bool,
    keyboard: bool,
    /// The focus before the menu bar was reached from the keyboard.
    saved_focus: Option<WidgetId>,
    pub(super) platform: Platform,
    pub(super) scope_names: BTreeMap<WidgetId, String>,
}

impl Default for MenuSys {
    fn default() -> Self {
        MenuSys {
            commands: Vec::new(),
            popups: Vec::new(),
            bar_kb: None,
            bar_hover: None,
            context: BTreeMap::new(),
            armed: false,
            held: Vec::new(),
            alt_tap: false,
            alt_down: false,
            keyboard: false,
            saved_focus: None,
            platform: Platform::native(),
            scope_names: BTreeMap::new(),
        }
    }
}

/// A label's text without its mnemonic marks, and the mnemonic (the character after a single `&`, by index, lower
/// case). `&&` is a literal `&`.
pub(super) fn mnemonic(text: &str) -> (String, Option<(usize, char)>) {
    let mut out = String::with_capacity(text.len());
    let mut mark = None;
    let mut chars = text.chars().peekable();
    let mut n = 0;
    while let Some(c) = chars.next() {
        if c == '&' {
            match chars.peek() {
                Some('&') => {
                    chars.next();
                }
                Some(&next) => {
                    if mark.is_none() && !next.is_whitespace() {
                        mark = Some((n, next.to_lowercase().next().unwrap_or(next)));
                    }
                    continue;
                }
                None => continue,
            }
        }
        out.push(c);
        n += 1;
    }
    (out, mark)
}

/// The letter a key types for mnemonics (a to z, 0 to 9), if any.
fn key_char(code: i32) -> Option<char> {
    let name = KEYS.iter().find(|k| k.code == code)?.name;
    let mut c = name.chars();
    match (c.next(), c.next()) {
        (Some(ch), None) if ch.is_ascii_alphanumeric() => Some(ch.to_ascii_lowercase()),
        _ => None,
    }
}

impl Ui {
    // ---- commands ----

    pub(super) fn command_ref(&self, id: CommandId) -> Result<&Command, UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        self.menus.commands.get(i).ok_or(UiError::InvalidValue("no such command"))
    }

    pub(super) fn command_mut(&mut self, id: CommandId) -> Result<&mut Command, UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        self.menus.commands.get_mut(i).ok_or(UiError::InvalidValue("no such command"))
    }

    /// Add a command, enabled and plain, optionally named (1 to 64 ASCII letters, digits, `.`, `_` or `-`, unique)
    /// so the shortcuts text can name it. Menu items and shortcuts run commands; each run queues
    /// [`UiEventKind::Command`].
    pub fn add_command(&mut self, name: Option<&str>) -> Result<CommandId, UiError> {
        if let Some(n) = name {
            check(super::shortcuts::name_ok(n), "a command name is 1 to 64 letters, digits, '.', '_' or '-'")?;
            check(self.command(n).is_none(), "that command name is taken")?;
        }
        check(self.menus.commands.len() < MAX_COMMANDS, "too many commands")?;
        self.menus.commands.push(Command {
            name: name.map(str::to_string),
            enabled: true,
            check: CommandCheck::None,
            checked: false,
            binds: Vec::new(),
        });
        Ok(CommandId(self.menus.commands.len() as u32))
    }

    /// The command with this name.
    pub fn command(&self, name: &str) -> Option<CommandId> {
        self.menus.commands.iter().position(|c| c.name.as_deref() == Some(name)).map(|i| CommandId(i as u32 + 1))
    }

    /// A command's name, if it has one (`None` too for no such command).
    pub fn command_name(&self, id: CommandId) -> Option<&str> {
        self.command_ref(id).ok()?.name.as_deref()
    }

    /// How many commands there are (their ids run from 1 to this).
    pub fn command_count(&self) -> usize {
        self.menus.commands.len()
    }

    /// Enable or disable a command: a disabled one greys out its menu items, and its shortcuts do nothing (the key
    /// goes on to the focused widget).
    pub fn set_command_enabled(&mut self, id: CommandId, on: bool) -> Result<(), UiError> {
        let c = self.command_mut(id)?;
        if c.enabled != on {
            c.enabled = on;
            self.draw_dirty = true;
        }
        Ok(())
    }

    /// Whether a command is enabled.
    pub fn command_enabled(&self, id: CommandId) -> Result<bool, UiError> {
        Ok(self.command_ref(id)?.enabled)
    }

    /// Make a command plain, checkable or one of a radio group (unchecked).
    pub fn set_command_check(&mut self, id: CommandId, kind: CommandCheck) -> Result<(), UiError> {
        let c = self.command_mut(id)?;
        c.check = kind;
        c.checked = false;
        self.draw_dirty = true;
        Ok(())
    }

    /// Whether a command is plain, checkable or in a radio group.
    pub fn command_check(&self, id: CommandId) -> Result<CommandCheck, UiError> {
        Ok(self.command_ref(id)?.check)
    }

    /// Check or uncheck a checkable command (checking a radio command unchecks its group's others). Queues nothing.
    pub fn set_command_checked(&mut self, id: CommandId, on: bool) -> Result<(), UiError> {
        let kind = self.command_ref(id)?.check;
        check(kind != CommandCheck::None, "the command is not checkable")?;
        if let (CommandCheck::Radio(g), true) = (kind, on) {
            for c in &mut self.menus.commands {
                if c.check == CommandCheck::Radio(g) {
                    c.checked = false;
                }
            }
        }
        self.command_mut(id)?.checked = on;
        self.draw_dirty = true;
        Ok(())
    }

    /// Whether a command is checked.
    pub fn command_checked(&self, id: CommandId) -> Result<bool, UiError> {
        Ok(self.command_ref(id)?.checked)
    }

    /// Run a command for the user: flip a checkable one, check a radio one.
    pub(super) fn invoke(&mut self, id: CommandId) {
        let Ok(kind) = self.command_ref(id).map(|c| c.check) else { return };
        match kind {
            CommandCheck::None => {}
            CommandCheck::Check => {
                let c = self.command_mut(id).expect("checked above");
                c.checked = !c.checked;
            }
            CommandCheck::Radio(_) => {
                let _ = self.set_command_checked(id, true);
            }
        }
        self.draw_dirty = true;
    }

    /// Which keyboard conventions to follow (by default the platform brightkiln was built for). Tests and demos that
    /// must draw the same everywhere set it.
    pub fn set_platform(&mut self, platform: Platform) {
        if self.menus.platform != platform {
            self.menus.platform = platform;
            self.layout_dirty = true;
        }
    }

    /// The keyboard conventions followed.
    pub fn platform(&self) -> Platform {
        self.menus.platform
    }

    // ---- building menus ----

    /// Add a menu bar (a row of menu titles; give it a `Fill` width to span its parent). Add its menus with
    /// [`Ui::add_menu`].
    pub fn add_menu_bar(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::MenuBar(Vec::new()))
    }

    /// Add a menu titled `title` (`&` marks the mnemonic: `"&File"`; `&&` is a plain `&`): to a menu bar, to a menu
    /// (a submenu, shown as a row with an arrow), or to any other container but tabs, docks and inspectors (a menu to
    /// open as a context menu: [`Ui::set_context_menu`], [`Ui::open_menu`]). Menus are never laid out in their
    /// parent; they show only while open.
    pub fn add_menu(&mut self, parent: WidgetId, title: &str) -> Result<WidgetId, UiError> {
        let p = self.node(parent)?;
        match p.content.kind() {
            WidgetKind::MenuBar => {}
            WidgetKind::Menu => {
                let depth = self.up_from(parent).take_while(|&w| self.kind(w) == Some(WidgetKind::Menu)).count();
                check(depth < MAX_DEPTH, "submenus nest at most 32 deep")?;
            }
            WidgetKind::Tabs | WidgetKind::Dock | WidgetKind::Float | WidgetKind::Inspector => {
                return Err(UiError::NotAContainer)
            }
            k if !k.is_container() => return Err(UiError::NotAContainer),
            _ => {
                if self.in_inspector(parent) || self.arranged_by_dock(parent) {
                    return Err(UiError::NotAContainer);
                }
            }
        }
        let id = self.new_node(parent, Content::Menu(title.to_string()))?;
        self.node_mut(parent)?.children.push(id);
        Ok(id)
    }

    /// Add an item to a menu: its text (`&` marks the mnemonic), and the command it runs (a new unnamed one if
    /// `None`; read it with [`Ui::menu_item_command`]). The item shows the command's check mark or dot and its first
    /// shortcut, and is greyed out while the command (or the item) is disabled.
    pub fn add_menu_item(
        &mut self,
        menu: WidgetId,
        text: &str,
        command: Option<CommandId>,
    ) -> Result<WidgetId, UiError> {
        check(self.kind(menu).ok_or(UiError::NoSuchWidget)? == WidgetKind::Menu, "items go into menus")
            .map_err(|_| UiError::WrongKind)?;
        let command = match command {
            Some(c) => {
                self.command_ref(c)?;
                c
            }
            None => self.add_command(None)?,
        };
        let id = self
            .new_node(menu, Content::MenuItem(Box::new(ItemState { text: text.to_string(), command, icon: None })))?;
        self.node_mut(menu)?.children.push(id);
        Ok(id)
    }

    /// Add a separator line to a menu.
    pub fn add_menu_separator(&mut self, menu: WidgetId) -> Result<WidgetId, UiError> {
        if self.kind(menu).ok_or(UiError::NoSuchWidget)? != WidgetKind::Menu {
            return Err(UiError::WrongKind);
        }
        let id = self.new_node(menu, Content::MenuSeparator)?;
        self.node_mut(menu)?.children.push(id);
        Ok(id)
    }

    /// The command a menu item runs.
    pub fn menu_item_command(&self, item: WidgetId) -> Option<CommandId> {
        match &self.node(item).ok()?.content {
            Content::MenuItem(s) => Some(s.command),
            _ => None,
        }
    }

    /// Show a registered image before a menu item's text (as tall as the text), or none.
    pub fn set_menu_icon(&mut self, item: WidgetId, icon: Option<ImageId>) -> Result<(), UiError> {
        if let Some(i) = icon {
            self.image(i)?;
        }
        match &mut self.node_mut(item)?.content {
            Content::MenuItem(s) => s.icon = icon,
            _ => return Err(UiError::WrongKind),
        }
        self.layout_dirty = true;
        Ok(())
    }

    /// A menu item's icon.
    pub fn menu_icon(&self, item: WidgetId) -> Option<ImageId> {
        match &self.node(item).ok()?.content {
            Content::MenuItem(s) => s.icon,
            _ => None,
        }
    }

    /// Open `menu` as the context menu of `widget` (and of everything inside it that has none of its own) on a right
    /// click, the Menu key or Shift+F10; `None` takes it away.
    pub fn set_context_menu(&mut self, widget: WidgetId, menu: Option<WidgetId>) -> Result<(), UiError> {
        self.node(widget)?;
        match menu {
            Some(m) => {
                if self.kind(m).ok_or(UiError::NoSuchWidget)? != WidgetKind::Menu {
                    return Err(UiError::WrongKind);
                }
                self.menus.context.insert(widget, m);
            }
            None => {
                self.menus.context.remove(&widget);
            }
        }
        Ok(())
    }

    /// The context menu set on `widget` itself.
    pub fn context_menu(&self, widget: WidgetId) -> Option<WidgetId> {
        self.menus.context.get(&widget).copied().filter(|&m| self.contains(m))
    }

    /// Open a menu at (x, y) in physical pixels (its corner there, moved to stay inside the viewport), closing any
    /// open one. Queues nothing (as other changes made by your own calls).
    pub fn open_menu(&mut self, menu: WidgetId, x: i32, y: i32) -> Result<(), UiError> {
        if self.kind(menu).ok_or(UiError::NoSuchWidget)? != WidgetKind::Menu {
            return Err(UiError::WrongKind);
        }
        self.close_all(false);
        let s = self.scale;
        self.menus.popups.push(Popup::new(menu, Place::Point([x as f32 / s, y as f32 / s])));
        self.menus.armed = false;
        self.layout();
        self.layout_popups();
        self.draw_dirty = true;
        Ok(())
    }

    /// Close every open menu. Queues nothing.
    pub fn close_menus(&mut self) {
        self.close_all(false);
    }

    /// The open menus, outermost first.
    pub fn open_menus(&self) -> Vec<WidgetId> {
        self.menus.popups.iter().map(|p| p.menu).collect()
    }

    /// The widget an open context menu was opened on (by a right click, the Menu key or Shift+F10).
    pub fn menu_target(&self, menu: WidgetId) -> Option<WidgetId> {
        self.menus.popups.iter().find(|p| p.menu == menu).and_then(|p| p.target)
    }

    /// The highlighted row of the innermost open menu: an item or submenu.
    pub fn menu_highlight(&self) -> Option<WidgetId> {
        let p = self.menus.popups.last()?;
        p.hot.and_then(|h| p.rows.get(h)).map(|r| r.item)
    }

    /// Where a menu bar's menu has its title, in physical pixels (as of the last layout).
    pub fn menu_title_rect(&self, menu: WidgetId) -> Option<Rect> {
        let bar = self.parent(menu).filter(|&b| self.kind(b) == Some(WidgetKind::MenuBar))?;
        self.node(bar).ok().filter(|n| n.shown)?;
        let span = self.bar_titles(bar).into_iter().find(|(m, _)| *m == menu)?.1;
        Some(prect(self.scale, span))
    }

    /// Where an open menu is, in physical pixels.
    pub fn menu_popup_rect(&self, menu: WidgetId) -> Option<Rect> {
        self.menus.popups.iter().find(|p| p.menu == menu).map(|p| prect(self.scale, p.rect))
    }

    /// Where a row (an item, separator or submenu) of an open menu is, in physical pixels, if it shows (scrolled
    /// into the menu's view).
    pub fn menu_row_rect(&self, row: WidgetId) -> Option<Rect> {
        let menu = self.parent(row)?;
        let p = self.menus.popups.iter().find(|p| p.menu == menu)?;
        let r = p.rows.iter().find(|r| r.item == row)?;
        let (top, bottom) = (p.view[1] + r.top - p.scroll, p.view[1] + r.bottom - p.scroll);
        let (top, bottom) = (top.max(p.view[1]), bottom.min(p.view[3]));
        (bottom > top).then(|| prect(self.scale, [p.view[0], top, p.view[2], bottom]))
    }

    /// Whether menus hold the keyboard: one is open, or a menu bar was reached from the keyboard.
    pub fn menus_active(&self) -> bool {
        !self.menus.popups.is_empty() || self.menus.bar_kb.is_some()
    }

    // ---- open and close ----

    fn push_menu_event(&mut self, menu: WidgetId, opened: bool) {
        let kind = if opened { UiEventKind::MenuOpened } else { UiEventKind::MenuClosed };
        self.push_event(UiEvent { widget: menu, kind });
    }

    /// Close popups from level `from` up (the user's doing when `user`).
    fn close_from(&mut self, from: usize, user: bool) {
        while self.menus.popups.len() > from {
            let p = self.menus.popups.pop().expect("not empty");
            if user && self.contains(p.menu) {
                self.push_menu_event(p.menu, false);
            }
        }
        self.draw_dirty = true;
    }

    fn close_all(&mut self, user: bool) {
        let had = !self.menus.popups.is_empty() || self.menus.bar_kb.is_some();
        self.close_from(0, user);
        self.menus.bar_kb = None;
        self.menus.keyboard = false;
        if had {
            if let Some(f) = self.menus.saved_focus.take() {
                if self.focusable(f) {
                    self.focus = Some(f);
                }
            }
        }
        self.menus.saved_focus = None;
        self.draw_dirty = true;
    }

    /// Open a popup for the user (queuing `MenuOpened`), with the first row highlighted when opened from keys.
    fn open_popup(&mut self, mut p: Popup, keyboard: bool) {
        let menu = p.menu;
        if keyboard {
            p.hot = None;
        }
        self.menus.popups.push(p);
        self.layout_popups();
        if keyboard {
            let level = self.menus.popups.len() - 1;
            self.move_hot(level, 1, true);
        }
        self.push_menu_event(menu, true);
        self.draw_dirty = true;
    }

    /// Open a menu bar's menu `index` (closing what is open).
    fn open_bar_menu(&mut self, bar: WidgetId, index: usize, keyboard: bool) {
        let Some((menu, span)) = self.bar_titles(bar).get(index).copied() else { return };
        if self.menus.popups.first().is_some_and(|p| p.bar == Some((bar, index))) {
            return;
        }
        let saved = self.menus.saved_focus;
        let kb = self.menus.keyboard || keyboard;
        self.close_from(0, true);
        self.menus.saved_focus = saved;
        self.menus.keyboard = kb;
        self.menus.bar_kb = None;
        let mut p = Popup::new(menu, Place::Below(span));
        p.bar = Some((bar, index));
        self.open_popup(p, keyboard);
    }

    /// Open the submenu of row `row` of level `level` (closing deeper ones).
    fn open_sub(&mut self, level: usize, row: usize, keyboard: bool) {
        let Some(p) = self.menus.popups.get(level) else { return };
        let Some(r) = p.rows.get(row).copied().filter(|r| r.kind == RowKind::Sub) else { return };
        if self.menus.popups.get(level + 1).is_some_and(|q| q.menu == r.item) {
            if keyboard {
                self.move_hot(level + 1, 1, true);
            }
            return;
        }
        self.close_from(level + 1, true);
        if !self.is_enabled(r.item) || self.menu_rows(r.item).is_empty() {
            return;
        }
        self.open_popup(Popup::new(r.item, Place::Side(row)), keyboard);
    }

    /// Choose a row: run an item's command, or open a submenu.
    fn choose(&mut self, level: usize, row: usize, keyboard: bool) {
        let Some(r) = self.menus.popups.get(level).and_then(|p| p.rows.get(row)).copied() else { return };
        match r.kind {
            RowKind::Separator => {}
            RowKind::Sub => self.open_sub(level, row, keyboard),
            RowKind::Item => {
                if !self.item_enabled(r.item) {
                    return;
                }
                let Some(cmd) = self.menu_item_command(r.item) else { return };
                self.close_all(true);
                self.invoke(cmd);
                self.push_event(UiEvent { widget: r.item, kind: UiEventKind::Command { command: cmd } });
            }
        }
    }

    fn item_enabled(&self, item: WidgetId) -> bool {
        self.is_enabled(item) && self.menu_item_command(item).is_none_or(|c| self.command_enabled(c).unwrap_or(false))
    }

    /// Whether a row can be highlighted (and chosen).
    fn row_live(&self, r: &Row) -> bool {
        match r.kind {
            RowKind::Separator => false,
            RowKind::Item => self.item_enabled(r.item),
            RowKind::Sub => self.is_enabled(r.item),
        }
    }

    /// Move the highlight of level `level` by `dir` rows (skipping separators and disabled rows), wrapping; from
    /// nothing (or with `restart`), to the first (or last).
    fn move_hot(&mut self, level: usize, dir: i32, restart: bool) {
        let Some(p) = self.menus.popups.get(level) else { return };
        let n = p.rows.len();
        if n == 0 {
            return;
        }
        let start = if restart { None } else { p.hot };
        let mut i = match (start, dir > 0) {
            (None, true) => n - 1,
            (None, false) => 0,
            (Some(h), _) => h,
        };
        for _ in 0..n {
            i = if dir > 0 { (i + 1) % n } else { (i + n - 1) % n };
            let r = self.menus.popups[level].rows[i];
            if self.row_live(&r) {
                self.set_hot(level, Some(i));
                self.reveal_row(level, i);
                return;
            }
        }
    }

    fn set_hot(&mut self, level: usize, hot: Option<usize>) {
        if let Some(p) = self.menus.popups.get_mut(level) {
            if p.hot != hot {
                p.hot = hot;
                self.draw_dirty = true;
            }
        }
    }

    /// Scroll a popup so row `i` shows.
    fn reveal_row(&mut self, level: usize, i: usize) {
        let Some(p) = self.menus.popups.get_mut(level) else { return };
        let Some(r) = p.rows.get(i).copied() else { return };
        let h = p.view[3] - p.view[1];
        let s = if r.top < p.scroll {
            r.top
        } else if r.bottom > p.scroll + h {
            r.bottom - h
        } else {
            p.scroll
        };
        let s = s.min(p.max_scroll()).max(0.0);
        if s != p.scroll {
            p.scroll = s;
            self.draw_dirty = true;
        }
    }

    // ---- layout ----

    /// A menu bar's menus that show, with their titles' logical rectangles (as of the last layout).
    fn bar_titles(&self, bar: WidgetId) -> Vec<(WidgetId, [f32; 4])> {
        match self.node(bar).map(|n| &n.content) {
            Ok(Content::MenuBar(spans)) => spans.clone(),
            _ => Vec::new(),
        }
    }

    /// The text and its size (logical) of a menu bar title or row, at the item style's size.
    fn measure_label(&mut self, id: WidgetId, text: &str) -> (f32, f32) {
        let n = self.node(id).expect("a live widget");
        let (style, font) = (n.style.unwrap_or(self.theme.menu_item), n.font);
        let s = self.scale;
        let (w, h) = self.fonts[font.0 as usize - 1].measure(text, style.text_px * s);
        (w as f32 / s, h as f32 / s)
    }

    /// The menus a bar shows, in order.
    fn bar_menus(&self, bar: WidgetId) -> Vec<WidgetId> {
        let Ok(n) = self.node(bar) else { return Vec::new() };
        n.children.iter().copied().filter(|&c| self.node(c).is_ok_and(|c| c.visible)).collect()
    }

    /// A menu bar's content size (logical): its titles side by side.
    pub(super) fn menu_bar_measure(&mut self, bar: WidgetId) -> [f32; 2] {
        let pad = self.theme.menu_item.padding;
        let (mut w, mut h) = (0.0f32, 0.0f32);
        for m in self.bar_menus(bar) {
            let (tw, th) = self.measure_label(m, &mnemonic(self.menu_title(m)).0);
            w += tw + pad.left + pad.right;
            h = h.max(th + pad.top + pad.bottom);
        }
        if h == 0.0 {
            let (_, th) = self.measure_label(bar, "");
            h = th + pad.top + pad.bottom;
        }
        [w, h]
    }

    /// Place a menu bar's titles in its content box.
    pub(super) fn menu_bar_arrange(&mut self, bar: WidgetId) {
        let n = self.node(bar).expect("a live widget");
        let p = super::layout::padding(self, n);
        let r = n.lrect;
        let (x0, y0, y1) = (r[0] + p.left, r[1] + p.top, (r[3] - p.bottom).max(r[1] + p.top));
        let pad = self.theme.menu_item.padding;
        let mut x = x0;
        let mut spans = Vec::new();
        for m in self.bar_menus(bar) {
            let (tw, _) = self.measure_label(m, &mnemonic(self.menu_title(m)).0);
            let w = tw + pad.left + pad.right;
            spans.push((m, [x, y0, x + w, y1]));
            x += w;
        }
        if let Ok(Content::MenuBar(s)) = self.node_mut(bar).map(|n| &mut n.content) {
            *s = spans;
        }
    }

    fn menu_title(&self, menu: WidgetId) -> &str {
        match self.node(menu).map(|n| &n.content) {
            Ok(Content::Menu(t)) => t,
            _ => "",
        }
    }

    /// A menu's rows that show: items, submenus and separators (separators at the ends or next to each other are
    /// left out).
    fn menu_rows(&self, menu: WidgetId) -> Vec<(WidgetId, RowKind)> {
        let Ok(n) = self.node(menu) else { return Vec::new() };
        let mut rows: Vec<(WidgetId, RowKind)> = Vec::new();
        for &c in &n.children {
            let Ok(cn) = self.node(c) else { continue };
            if !cn.visible {
                continue;
            }
            let kind = match cn.content {
                Content::MenuItem(_) => RowKind::Item,
                Content::Menu(_) => RowKind::Sub,
                Content::MenuSeparator => RowKind::Separator,
                _ => continue,
            };
            if kind == RowKind::Separator && rows.last().is_none_or(|r| r.1 == RowKind::Separator) {
                continue;
            }
            rows.push((c, kind));
        }
        while rows.last().is_some_and(|r| r.1 == RowKind::Separator) {
            rows.pop();
        }
        rows
    }

    /// A row's text: an item's, or a submenu's title.
    fn row_text(&self, item: WidgetId) -> &str {
        match self.node(item).map(|n| &n.content) {
            Ok(Content::MenuItem(s)) => &s.text,
            Ok(Content::Menu(t)) => t,
            _ => "",
        }
    }

    /// The shortcut a menu item shows: its command's first global one, else its first.
    fn item_shortcut(&self, item: WidgetId) -> Option<String> {
        let c = self.command_ref(self.menu_item_command(item)?).ok()?;
        let b = c.binds.iter().find(|b| b.1 == super::Scope::Global).or(c.binds.first())?;
        Some(b.0.label(self.menus.platform))
    }

    /// Drop popups whose menus went away or hid, then size and place the rest (called by every layout).
    pub(super) fn layout_popups(&mut self) {
        let valid = self.menus.popups.iter().position(|p| !self.node(p.menu).is_ok_and(|n| n.visible));
        if let Some(i) = valid {
            self.menus.popups.truncate(i);
        }
        if let Some((bar, _)) = self.menus.bar_kb {
            if !self.node(bar).is_ok_and(|n| n.shown) {
                self.menus.bar_kb = None;
            }
        }
        let s = self.scale;
        let (vw, vh) = (self.viewport.0 as f32 / s, self.viewport.1 as f32 / s);
        let mut parent: Option<([f32; 4], f32)> = None;
        for level in 0..self.menus.popups.len() {
            let menu = self.menus.popups[level].menu;
            let mstyle = self.node(menu).ok().and_then(|n| n.style).unwrap_or(self.theme.menu);
            let istyle = self.theme.menu_item;
            let ip = istyle.padding;
            let px = istyle.text_px;
            let rows = self.menu_rows(menu);
            let (_, th) = self.measure_label(menu, "");
            let row_h = th + ip.top + ip.bottom;
            let sep_h = (px * 0.5).max(1.0);
            let any_icon = rows.iter().any(|&(r, _)| self.menu_icon(r).is_some());
            let any_sub = rows.iter().any(|r| r.1 == RowKind::Sub);
            let (mut label_w, mut sc_w) = (0.0f32, 0.0f32);
            let mut out = Vec::with_capacity(rows.len());
            let mut y = 0.0f32;
            for &(item, kind) in &rows {
                let h = if kind == RowKind::Separator { sep_h } else { row_h };
                if kind != RowKind::Separator {
                    let (w, _) = self.measure_label(item, &mnemonic(self.row_text(item)).0);
                    label_w = label_w.max(w);
                    if let Some(sc) = self.item_shortcut(item) {
                        sc_w = sc_w.max(self.measure_label(item, &sc).0);
                    }
                }
                out.push(Row { item, top: y, bottom: y + h, kind });
                y += h;
            }
            let mark = ip.left;
            let icon = mark + px * 1.25;
            let label = icon + if any_icon { th + px * 0.25 } else { 0.0 };
            let shortcut_right = label + label_w + if sc_w > 0.0 { px + sc_w } else { 0.0 };
            let arrow = shortcut_right + if any_sub { px * 0.5 } else { 0.0 };
            let width = arrow + if any_sub { px } else { 0.0 } + ip.right;
            let cols = Cols { mark, icon, label, shortcut_right, arrow };
            let mp = mstyle.padding;
            let w = (width + mp.left + mp.right).min(vw.max(0.0));
            let want = y + mp.top + mp.bottom;
            let place = self.menus.popups[level].place;
            let side = match place {
                Place::Side(row) => {
                    let pp = &self.menus.popups[level - 1];
                    let top = pp.rows.get(row).map_or(pp.view[1], |r| pp.view[1] + r.top - pp.scroll);
                    parent.map(|(pr, _)| (pr, top))
                }
                _ => None,
            };
            let (x0, y0, h) = place_popup(place, side, w, want, vw, vh, mp.top);
            // Whatever the place, the popup ends inside the viewport.
            let h = h.min(vh.max(0.0));
            let y0 = y0.min(vh - h).max(0.0);
            let strip = if want > h + 0.01 { row_h.min(h / 4.0) } else { 0.0 };
            let p = &mut self.menus.popups[level];
            p.rows = out;
            p.cols = cols;
            p.rect = [x0, y0, x0 + w, y0 + h];
            p.strip = strip;
            p.view = [
                x0 + mp.left,
                y0 + mp.top + strip,
                x0 + w - mp.right,
                (y0 + h - mp.bottom - strip).max(y0 + mp.top + strip),
            ];
            p.content = y;
            p.scroll = p.scroll.min(p.max_scroll()).max(0.0);
            if p.hot.is_some_and(|h| h >= p.rows.len()) {
                p.hot = None;
            }
            parent = Some((p.rect, 0.0));
        }
    }

    // ---- drawing ----

    /// Draw a menu bar's titles (its background is drawn as any widget's).
    pub(super) fn draw_menu_bar(&mut self, cmds: &mut Vec<DrawCmd>, bar: WidgetId) {
        let style = self.node(bar).ok().and_then(|n| n.style).unwrap_or(self.theme.menu_bar);
        let istyle = self.theme.menu_item;
        let s = self.scale;
        let open = self.menus.popups.first().and_then(|p| p.bar);
        let underline = self.underlines();
        for (i, (m, span)) in self.bar_titles(bar).into_iter().enumerate() {
            let enabled = self.is_enabled(m) && self.is_enabled(bar);
            let pressed = open == Some((bar, i)) || self.menus.bar_kb == Some((bar, i));
            let hovered = self.menus.bar_hover == Some((bar, i));
            let colors = style.colors(enabled, pressed, hovered);
            let r = prect(s, span);
            if (pressed || hovered) && colors.background.a > 0 && r.w > 0 && r.h > 0 {
                cmds.push(DrawCmd::Rect { rect: r, color: colors.background });
            }
            let (text, mark) = mnemonic(self.menu_title(m));
            let x = span[0] + istyle.padding.left;
            let y = span[1] + istyle.padding.top;
            self.row_text_cmd(cmds, m, &text, [x, y], colors.text, mark.filter(|_| underline).map(|m| m.0));
        }
    }

    /// Whether mnemonics are underlined now: Alt held or the menus reached from keys (not on a Mac).
    fn underlines(&self) -> bool {
        self.menus.platform == Platform::Other
            && (self.menus.alt_down || self.menus.keyboard || self.menus.bar_kb.is_some())
    }

    /// Text at a logical point, with an optional underline under character `under`.
    fn row_text_cmd(
        &mut self,
        cmds: &mut Vec<DrawCmd>,
        id: WidgetId,
        text: &str,
        at: [f32; 2],
        color: Color,
        under: Option<usize>,
    ) {
        if text.is_empty() || color.a == 0 {
            return;
        }
        let n = self.node(id).expect("a live widget");
        let (style, fid) = (n.style.unwrap_or(self.theme.menu_item), n.font);
        let s = self.scale;
        let px = style.text_px * s;
        let x = (at[0] * s).round().clamp(-1e9, 1e9) as i32;
        let y = (at[1] * s).round().clamp(-1e9, 1e9) as i32;
        cmds.push(DrawCmd::Text { x, y, text: text.to_string(), px, color, font: fid });
        if let Some(k) = under {
            let font = &mut self.fonts[fid.0 as usize - 1];
            let before: String = text.chars().take(k).collect();
            let upto: String = text.chars().take(k + 1).collect();
            let (a, th) = font.measure(&before, px);
            let (b, _) = font.measure(&upto, px);
            let line = (s.round() as i32).max(1);
            if b > a {
                cmds.push(DrawCmd::Rect { rect: Rect { x: x + a, y: y + th - line, w: b - a, h: line }, color });
            }
        }
    }

    /// Draw the open menus over everything.
    pub(super) fn draw_popups(&mut self, cmds: &mut Vec<DrawCmd>) {
        let s = self.scale;
        let underline = self.underlines();
        let popups = self.menus.popups.clone();
        for p in &popups {
            let Ok(n) = self.node(p.menu) else { continue };
            let mstyle = n.style.unwrap_or(self.theme.menu);
            let istyle = self.theme.menu_item;
            let mc = mstyle.normal;
            let rect = prect(s, p.rect);
            if rect.w <= 0 || rect.h <= 0 {
                continue;
            }
            if mc.background.a > 0 {
                cmds.push(DrawCmd::Rect { rect, color: mc.background });
            }
            if mstyle.border_width > 0.0 && mc.border.a > 0 {
                let thickness = ((mstyle.border_width * s).round() as i32).max(1);
                cmds.push(DrawCmd::RectOutline { rect, thickness, color: mc.border });
            }
            let view = prect(s, p.view);
            if p.strip > 0.0 {
                let mut arrow = |up: bool, cmds: &mut Vec<DrawCmd>| {
                    let y = if up { p.rect[1] + mstyle.padding.top } else { p.view[3] };
                    let x = (p.rect[0] + p.rect[2]) * 0.5 - istyle.text_px * 0.3;
                    let c = if (up && p.scroll > 0.0) || (!up && p.scroll < p.max_scroll()) {
                        istyle.normal.text
                    } else {
                        istyle.disabled.text
                    };
                    self.row_text_cmd(cmds, p.menu, if up { "↑" } else { "↓" }, [x, y], c, None);
                };
                arrow(true, cmds);
                arrow(false, cmds);
            }
            cmds.push(DrawCmd::PushClip(view));
            let h = p.view[3] - p.view[1];
            let first = p.rows.partition_point(|r| r.bottom <= p.scroll);
            for (i, r) in p.rows.iter().enumerate().skip(first) {
                if r.top >= p.scroll + h {
                    break;
                }
                let top = p.view[1] + r.top - p.scroll;
                let bottom = p.view[1] + r.bottom - p.scroll;
                let row = [p.view[0], top, p.view[2], bottom];
                if r.kind == RowKind::Separator {
                    let line = (s.round() as i32).max(1);
                    let rr = prect(s, row);
                    let ip = istyle.padding;
                    let x0 = ((p.view[0] + ip.left) * s).round() as i32;
                    let x1 = ((p.view[2] - ip.right) * s).round() as i32;
                    if mc.border.a > 0 && x1 > x0 {
                        let y = rr.y + (rr.h - line).div_euclid(2);
                        cmds.push(DrawCmd::Rect { rect: Rect { x: x0, y, w: x1 - x0, h: line }, color: mc.border });
                    }
                    continue;
                }
                let live = self.row_live(r);
                let hot = p.hot == Some(i) || self.menus.popups.iter().any(|q| q.menu == r.item);
                let style = self.node(r.item).ok().and_then(|n| n.style).unwrap_or(istyle);
                let colors = style.colors(live, false, hot && live);
                let rr = prect(s, row);
                if hot && live && colors.background.a > 0 {
                    cmds.push(DrawCmd::Rect { rect: rr, color: colors.background });
                }
                let ip = style.padding;
                let ty = top + ip.top;
                let x = p.view[0];
                let px = style.text_px;
                // The check mark or radio dot, centred in the mark column.
                if let Some(cmd) = self.menu_item_command(r.item) {
                    let c = self.command_ref(cmd).expect("an item's command");
                    if c.checked && c.check != super::CommandCheck::None && colors.text.a > 0 {
                        let box_px = px * 0.5;
                        let cx = x + p.cols.mark + px * 0.5;
                        let cy = (top + bottom) * 0.5;
                        let b = prect(s, [cx - box_px * 0.5, cy - box_px * 0.5, cx + box_px * 0.5, cy + box_px * 0.5]);
                        match c.check {
                            super::CommandCheck::Radio(_) => {
                                // A dot: a square with its corners cut.
                                let cut = (b.w / 4).max(1).min(b.w / 2);
                                if b.w > 2 * cut && b.h > 2 * cut {
                                    cmds.push(DrawCmd::Rect {
                                        rect: Rect { x: b.x + cut, y: b.y, w: b.w - 2 * cut, h: b.h },
                                        color: colors.text,
                                    });
                                    cmds.push(DrawCmd::Rect {
                                        rect: Rect { x: b.x, y: b.y + cut, w: cut, h: b.h - 2 * cut },
                                        color: colors.text,
                                    });
                                    cmds.push(DrawCmd::Rect {
                                        rect: Rect { x: b.x + b.w - cut, y: b.y + cut, w: cut, h: b.h - 2 * cut },
                                        color: colors.text,
                                    });
                                }
                            }
                            _ => {
                                if b.w > 0 && b.h > 0 {
                                    cmds.push(DrawCmd::Rect { rect: b, color: colors.text });
                                }
                            }
                        }
                    }
                }
                if let Some(icon) = self.menu_icon(r.item) {
                    if let Ok(img) = self.image(icon) {
                        let side = bottom - top - ip.top - ip.bottom;
                        let ir = prect(s, [x + p.cols.icon, ty, x + p.cols.icon + side, ty + side]);
                        let src = Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 };
                        if ir.w > 0 && ir.h > 0 && src.w > 0 && src.h > 0 {
                            let tint = if live { crate::sprite::WHITE } else { Color::new(255, 255, 255, 128) };
                            cmds.push(DrawCmd::Image { rect: ir, image: icon, src, tint });
                        }
                    }
                }
                let (text, mark) = mnemonic(self.row_text(r.item));
                self.row_text_cmd(
                    cmds,
                    r.item,
                    &text,
                    [x + p.cols.label, ty],
                    colors.text,
                    mark.filter(|_| underline).map(|m| m.0),
                );
                if r.kind == RowKind::Item {
                    if let Some(sc) = self.item_shortcut(r.item) {
                        let (w, _) = self.measure_label(r.item, &sc);
                        self.row_text_cmd(cmds, r.item, &sc, [x + p.cols.shortcut_right - w, ty], colors.text, None);
                    }
                } else {
                    self.row_text_cmd(cmds, r.item, "→", [x + p.cols.arrow, ty], colors.text, None);
                }
            }
            cmds.push(DrawCmd::PopClip);
        }
    }

    // ---- input ----

    /// The logical point of a physical one.
    fn logical(&self, x: i32, y: i32) -> [f32; 2] {
        [x as f32 / self.scale, y as f32 / self.scale]
    }

    /// The innermost popup holding a logical point.
    fn popup_at(&self, pt: [f32; 2]) -> Option<usize> {
        self.menus
            .popups
            .iter()
            .rposition(|p| pt[0] >= p.rect[0] && pt[0] < p.rect[2] && pt[1] >= p.rect[1] && pt[1] < p.rect[3])
    }

    /// The menu bar title under a physical point: (bar, index).
    fn bar_title_at(&self, x: i32, y: i32) -> Option<(WidgetId, usize)> {
        let hit = self.hit(x, y)?;
        if self.kind(hit) != Some(WidgetKind::MenuBar) || !self.is_enabled(hit) {
            return None;
        }
        let pt = self.logical(x, y);
        self.bar_titles(hit)
            .iter()
            .position(|(_, r)| pt[0] >= r[0] && pt[0] < r[2] && pt[1] >= r[1] && pt[1] < r[3])
            .map(|i| (hit, i))
    }

    fn set_bar_hover(&mut self, h: Option<(WidgetId, usize)>) {
        if self.menus.bar_hover != h {
            self.menus.bar_hover = h;
            self.draw_dirty = true;
        }
    }

    /// The pointer moved: menus take it while open (highlighting rows, opening submenus, moving between a bar's
    /// menus). `None` when the menus do not take it.
    pub(super) fn menu_pointer_moved(&mut self, x: i32, y: i32) -> Option<bool> {
        let title = self.bar_title_at(x, y);
        if self.menus.popups.is_empty() {
            self.set_bar_hover(title);
            return None;
        }
        self.set_bar_hover(None);
        if self.hovered.take().is_some() {
            self.draw_dirty = true;
        }
        let pt = self.logical(x, y);
        match self.popup_at(pt) {
            Some(level) => {
                let row = self.menus.popups[level].row_at(pt[0], pt[1]);
                let live = row.filter(|&r| self.row_live(&self.menus.popups[level].rows[r]));
                if live.is_some() || self.menus.popups.len() == level + 1 {
                    self.set_hot(level, live);
                }
                if let Some(r) = live {
                    let kind = self.menus.popups[level].rows[r].kind;
                    if kind == RowKind::Sub {
                        self.open_sub(level, r, false);
                    } else {
                        self.close_from(level + 1, true);
                    }
                }
            }
            None => {
                // Sliding along the bar switches menus.
                if let (Some(t), Some(open)) = (title, self.menus.popups.first().and_then(|p| p.bar)) {
                    if t.0 == open.0 && t != open {
                        self.open_bar_menu(t.0, t.1, false);
                    }
                }
                let top = self.menus.popups.len() - 1;
                self.set_hot(top, None);
            }
        }
        Some(true)
    }

    /// A pointer button: menus take it while open (a press outside closes them and is taken), a press on a menu bar
    /// title opens its menu, and a right press opens a widget's context menu.
    pub(super) fn menu_pointer_button(&mut self, button: i32, down: bool, x: i32, y: i32) -> Option<bool> {
        self.menus.alt_tap = false;
        if !down {
            if let Some(i) = self.menus.held.iter().position(|&b| b == button) {
                self.menus.held.swap_remove(i);
                if self.menus.popups.is_empty() {
                    return Some(true);
                }
            }
        }
        let pt = self.logical(x, y);
        let title = self.bar_title_at(x, y);
        if self.menus.popups.is_empty() {
            if down && button == 1 {
                if let Some((bar, i)) = title {
                    self.menus.keyboard = false;
                    self.menus.armed = true;
                    self.menus.held.push(button);
                    self.open_bar_menu(bar, i, false);
                    return Some(true);
                }
            }
            if down && button == 3 {
                let target = self.deepest_at(x, y);
                if let Some((w, m)) = target.and_then(|t| self.context_for(t)) {
                    self.menus.held.push(button);
                    self.open_context(m, w, pt, false);
                    return Some(true);
                }
            }
            return None;
        }
        if down {
            if !self.menus.held.contains(&button) {
                self.menus.held.push(button);
            }
            match self.popup_at(pt) {
                Some(level) => {
                    self.menus.armed = true;
                    let p = &self.menus.popups[level];
                    // The scroll strips.
                    if p.strip > 0.0 && (pt[1] < p.view[1] || pt[1] >= p.view[3]) {
                        let by = if pt[1] < p.view[1] { -3.0 } else { 3.0 } * p.strip;
                        let p = &mut self.menus.popups[level];
                        p.scroll = (p.scroll + by).min(p.max_scroll()).max(0.0);
                        self.draw_dirty = true;
                        return Some(true);
                    }
                    if let Some(r) = p.row_at(pt[0], pt[1]) {
                        if p.rows[r].kind == RowKind::Sub {
                            self.open_sub(level, r, false);
                        }
                    }
                }
                None => {
                    let open_bar = self.menus.popups.first().and_then(|p| p.bar);
                    if title.is_some() && title == open_bar {
                        self.close_all(true); // a second press on the open title closes it
                    } else if let Some((bar, i)) = title {
                        self.menus.armed = true;
                        self.open_bar_menu(bar, i, false);
                    } else {
                        self.close_all(true);
                    }
                }
            }
            return Some(true);
        }
        // A release chooses the row under it (after a press since opening, or a drag from the bar).
        if button == 1 && self.menus.armed {
            if let Some(level) = self.popup_at(pt) {
                if let Some(r) = self.menus.popups[level].row_at(pt[0], pt[1]) {
                    if self.menus.popups[level].rows[r].kind == RowKind::Item {
                        self.choose(level, r, false);
                    }
                }
            }
        }
        Some(true)
    }

    /// The wheel over an open menu scrolls it (and is taken); elsewhere while menus are open it is taken too.
    pub(super) fn menu_wheel(&mut self, dy: f32, x: i32, y: i32) -> Option<bool> {
        if self.menus.popups.is_empty() {
            return None;
        }
        if let Some(level) = self.popup_at(self.logical(x, y)) {
            if dy.is_finite() {
                let p = &mut self.menus.popups[level];
                p.scroll = (p.scroll - dy * WHEEL_LINE).min(p.max_scroll()).max(0.0);
                self.draw_dirty = true;
            }
        }
        Some(true)
    }

    /// The deepest shown widget at a physical point (any kind), main tree only.
    fn deepest_at(&self, x: i32, y: i32) -> Option<WidgetId> {
        self.order
            .iter()
            .rev()
            .copied()
            .find(|&id| self.node(id).is_ok_and(|n| super::contains(super::intersect(n.rect, n.clip), x, y)))
    }

    /// The context menu for a widget: its own or the nearest ancestor's, with the widget that set it.
    fn context_for(&self, w: WidgetId) -> Option<(WidgetId, WidgetId)> {
        self.up_from(w).find_map(|a| self.context_menu(a).filter(|&m| self.is_visible(m)).map(|m| (a, m)))
    }

    fn open_context(&mut self, menu: WidgetId, target: WidgetId, at: [f32; 2], keyboard: bool) {
        if self.menu_rows(menu).is_empty() {
            return;
        }
        self.close_all(true);
        self.menus.armed = false;
        self.menus.keyboard = keyboard;
        let mut p = Popup::new(menu, Place::Point(at));
        p.target = Some(target);
        self.open_popup(p, keyboard);
    }

    /// The first menu bar that shows, in tree order.
    fn first_bar(&self) -> Option<WidgetId> {
        self.order.iter().copied().find(|&w| {
            self.kind(w) == Some(WidgetKind::MenuBar) && self.is_enabled(w) && !self.bar_titles(w).is_empty()
        })
    }

    /// Reach a menu bar from the keyboard (its first title highlighted, no menu open).
    fn bar_keyboard(&mut self, bar: WidgetId) {
        self.close_from(0, true);
        if self.menus.saved_focus.is_none() {
            self.menus.saved_focus = self.focus;
        }
        self.menus.keyboard = true;
        self.menus.bar_kb = Some((bar, 0));
        self.draw_dirty = true;
    }

    /// The bar title a mnemonic letter picks.
    fn bar_mnemonic(&self, bar: WidgetId, ch: char) -> Option<usize> {
        self.bar_titles(bar)
            .iter()
            .position(|&(m, _)| self.is_enabled(m) && mnemonic(self.menu_title(m)).1.is_some_and(|k| k.1 == ch))
    }

    /// A key went down: menus take it while open or while a bar is reached from the keyboard; F10, Shift+F10, the
    /// Menu key, Ctrl+F2 (Mac) and Alt+letter (not Mac) open them. `None` when the menus do not take it.
    pub(super) fn menu_key_down(&mut self, code: i32, mods: Mods) -> Option<bool> {
        let alt_key = matches!(code, BK_K_LALT | BK_K_RALT);
        if alt_key {
            self.menus.alt_tap = mods.is_empty() || mods == Mods::ALT;
            if !self.menus.alt_down {
                self.menus.alt_down = true;
                self.draw_dirty = true;
            }
        } else {
            self.menus.alt_tap = false;
        }
        if !self.menus.popups.is_empty() {
            if !alt_key {
                self.popup_key(code, mods);
            }
            return Some(true);
        }
        if let Some((bar, i)) = self.menus.bar_kb {
            if alt_key {
                return Some(true);
            }
            let n = self.bar_titles(bar).len().max(1);
            match code {
                BK_K_LEFT => self.menus.bar_kb = Some((bar, (i + n - 1) % n)),
                BK_K_RIGHT => self.menus.bar_kb = Some((bar, (i + 1) % n)),
                BK_K_DOWN | BK_K_UP | BK_K_RETURN | BK_K_KP_ENTER | BK_K_SPACE => self.open_bar_menu(bar, i, true),
                BK_K_ESCAPE | BK_K_F10 => self.close_all(true),
                _ => match key_char(code).and_then(|c| self.bar_mnemonic(bar, c)) {
                    Some(j) => self.open_bar_menu(bar, j, true),
                    None => {
                        self.close_all(true);
                        return None;
                    }
                },
            }
            self.draw_dirty = true;
            return Some(true);
        }
        let mac = self.menus.platform == Platform::Mac;
        let f10 = code == BK_K_F10 && mods.is_empty();
        let f2 = mac && code == BK_K_F2 && mods == Mods::CTRL;
        if f10 || f2 {
            if let Some(bar) = self.first_bar() {
                self.bar_keyboard(bar);
                return Some(true);
            }
            return None;
        }
        if (code == BK_K_F10 && mods == Mods::SHIFT) || (code == BK_K_MENU && mods.is_empty()) {
            let target = self.focus.unwrap_or(ROOT);
            if let Some((w, m)) = self.context_for(target) {
                let at = match self.focus.and_then(|f| self.focus_rect(f)) {
                    Some(r) => self.logical(r.x, r.y + r.h),
                    None => [0.0, 0.0],
                };
                self.open_context(m, w, at, true);
                return Some(!self.menus.popups.is_empty());
            }
            return None;
        }
        None
    }

    /// Alt+letter opens a bar's menu by mnemonic (not on a Mac); called after shortcuts had their chance.
    pub(super) fn menu_mnemonic(&mut self, code: i32, mods: Mods) -> bool {
        if self.menus.platform == Platform::Mac || mods != Mods::ALT {
            return false;
        }
        let Some(ch) = key_char(code) else { return false };
        let Some(bar) = self.first_bar() else { return false };
        let Some(i) = self.bar_mnemonic(bar, ch) else { return false };
        if self.menus.saved_focus.is_none() {
            self.menus.saved_focus = self.focus;
        }
        self.menus.keyboard = true;
        self.open_bar_menu(bar, i, true);
        true
    }

    /// A key went up: a tap of Alt alone reaches the menu bar or leaves it (not on a Mac). Whether it was taken.
    pub(super) fn menu_key_up(&mut self, code: i32) -> bool {
        if !matches!(code, BK_K_LALT | BK_K_RALT) {
            return false;
        }
        if self.menus.alt_down {
            self.menus.alt_down = false;
            self.draw_dirty = true;
        }
        let tap = std::mem::take(&mut self.menus.alt_tap);
        if !tap || self.menus.platform == Platform::Mac {
            return false;
        }
        if self.menus_active() {
            self.close_all(true);
            return true;
        }
        match self.first_bar() {
            Some(bar) => {
                self.bar_keyboard(bar);
                true
            }
            None => false,
        }
    }

    /// A key while a menu is open (the innermost one has the keyboard).
    fn popup_key(&mut self, code: i32, mods: Mods) {
        let level = self.menus.popups.len() - 1;
        let bar = self.menus.popups[0].bar;
        self.menus.keyboard = true;
        let hot = self.menus.popups[level].hot;
        match code {
            BK_K_DOWN => self.move_hot(level, 1, false),
            BK_K_UP => self.move_hot(level, -1, false),
            BK_K_HOME => self.move_hot(level, 1, true),
            BK_K_END => self.move_hot(level, -1, true),
            BK_K_RIGHT => {
                let sub = hot.filter(|&h| self.menus.popups[level].rows[h].kind == RowKind::Sub);
                match (sub, bar) {
                    (Some(h), _) => self.open_sub(level, h, true),
                    (None, Some((b, i))) => {
                        let n = self.bar_titles(b).len().max(1);
                        self.open_bar_menu(b, (i + 1) % n, true);
                    }
                    _ => {}
                }
            }
            BK_K_LEFT => match (level, bar) {
                (0, Some((b, i))) => {
                    let n = self.bar_titles(b).len().max(1);
                    self.open_bar_menu(b, (i + n - 1) % n, true);
                }
                (0, None) => {}
                _ => self.close_from(level, true),
            },
            BK_K_RETURN | BK_K_KP_ENTER | BK_K_SPACE => {
                if let Some(h) = hot {
                    self.choose(level, h, true);
                }
            }
            BK_K_ESCAPE => {
                if level == 0 {
                    match bar.filter(|_| self.menus.keyboard) {
                        Some((b, i)) => {
                            self.close_from(0, true);
                            self.menus.bar_kb = Some((b, i));
                        }
                        None => self.close_all(true),
                    }
                } else {
                    self.close_from(level, true);
                }
            }
            BK_K_F10 if mods.is_empty() => self.close_all(true),
            _ => {
                let Some(ch) = key_char(code).filter(|_| mods.is_empty() || mods == Mods::ALT || mods == Mods::SHIFT)
                else {
                    return;
                };
                let p = &self.menus.popups[level];
                let matches: Vec<usize> = (0..p.rows.len())
                    .filter(|&i| {
                        self.row_live(&p.rows[i])
                            && mnemonic(self.row_text(p.rows[i].item)).1.is_some_and(|m| m.1 == ch)
                    })
                    .collect();
                match matches.len() {
                    0 => {}
                    1 => {
                        self.set_hot(level, Some(matches[0]));
                        self.choose(level, matches[0], true);
                    }
                    _ => {
                        let next = matches.iter().copied().find(|&i| Some(i) > hot).unwrap_or(matches[0]);
                        self.set_hot(level, Some(next));
                        self.reveal_row(level, next);
                    }
                }
            }
        }
        self.draw_dirty = true;
    }

    /// Forget a removed widget (called by `remove_raw` for each).
    pub(super) fn menus_forget(&mut self, w: WidgetId) {
        self.menus.context.remove(&w);
        self.menus.context.retain(|_, m| *m != w);
        self.menus.scope_names.remove(&w);
        for c in &mut self.menus.commands {
            c.binds.retain(|b| b.1 != super::Scope::Widget(w));
        }
        if let Some(i) = self.menus.popups.iter().position(|p| p.menu == w) {
            self.menus.popups.truncate(i);
        }
        for p in &mut self.menus.popups {
            if p.target == Some(w) {
                p.target = None;
            }
        }
        if self.menus.bar_kb.is_some_and(|b| b.0 == w) {
            self.menus.bar_kb = None;
        }
        if self.menus.bar_hover.is_some_and(|b| b.0 == w) {
            self.menus.bar_hover = None;
        }
        if self.menus.saved_focus == Some(w) {
            self.menus.saved_focus = None;
        }
    }
}

/// A popup's corner and height (logical) for its place: flipped and moved to stay inside the viewport, and as tall
/// as it fits.
fn place_popup(
    place: Place,
    side: Option<([f32; 4], f32)>,
    w: f32,
    want: f32,
    vw: f32,
    vh: f32,
    pad_top: f32,
) -> (f32, f32, f32) {
    let vh = vh.max(0.0);
    let fit_x = |x: f32| x.min(vw - w).max(0.0);
    match place {
        Place::Point([x, y]) => {
            let h = want.min(vh);
            // Flipped to the other side of the point only while that keeps it inside: a point outside the viewport
            // (after a resize or a new scale) is moved in instead.
            let x0 = if x + w <= vw || x - w < 0.0 || x > vw { x } else { x - w };
            let y0 = if y + h <= vh || y - h < 0.0 || y > vh { y } else { y - h };
            (fit_x(x0), y0.min(vh - h).max(0.0), h)
        }
        Place::Below([x0, y0, _, y1]) => {
            let (below, above) = ((vh - y1).max(0.0), y0.min(vh).max(0.0));
            let (y, h) = if want <= below {
                (y1, want)
            } else if want <= above {
                (y0 - want, want)
            } else if below >= above {
                (y1, below)
            } else {
                (0.0, above)
            };
            (fit_x(x0), y.min(vh - h).max(0.0), h)
        }
        Place::Side(_) => {
            let (pr, top) = side.unwrap_or(([0.0; 4], 0.0));
            let h = want.min(vh);
            let x0 = if pr[2] + w <= vw {
                pr[2]
            } else if pr[0] - w >= 0.0 {
                pr[0] - w
            } else {
                fit_x(pr[2])
            };
            let y0 = (top - pad_top).min(vh - h).max(0.0);
            (fit_x(x0), y0, h)
        }
    }
}

impl Ui {
    /// The innermost open modal dialog, which holds the keyboard and the pointer (3b2 adds dialogs).
    pub(super) fn modal_top(&self) -> Option<WidgetId> {
        None
    }
}
