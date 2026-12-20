//! Focus, keys and navigation: Tab order, directional moves, the keyboard and the actions layer.

use super::panels::PartKind;
use super::{Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, ROOT};
use crate::actions::{ActionId, Actions, Mods};
use crate::keys::{
    BK_K_DOWN, BK_K_END, BK_K_ESCAPE, BK_K_HOME, BK_K_KP_ENTER, BK_K_LEFT, BK_K_PAGEDOWN, BK_K_PAGEUP, BK_K_RETURN,
    BK_K_RIGHT, BK_K_SPACE, BK_K_TAB, BK_K_UP,
};

/// The app's own actions [`Ui::handle_actions`] navigates with: bind them to pad buttons, sticks, keys or anything
/// else the actions layer reads. Each is read as pressed this frame ([`Actions::pressed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiNav {
    /// Moves focus up.
    pub up: ActionId,
    /// Moves focus down.
    pub down: ActionId,
    /// Moves focus left (or lowers a slider).
    pub left: ActionId,
    /// Moves focus right (or raises a slider).
    pub right: ActionId,
    /// Clicks the focused button, toggles a checkbox or submits a text input.
    pub accept: ActionId,
    /// Queues [`UiEventKind::Back`].
    pub back: ActionId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    fn axis(self) -> usize {
        match self {
            Dir::Left | Dir::Right => 0,
            Dir::Up | Dir::Down => 1,
        }
    }
}

impl Ui {
    /// Whether a widget can take focus: a shown, enabled button, checkbox, slider, text input or viewport, a split
    /// with a bar showing, or tabs with a header showing.
    pub(super) fn focusable(&self, id: WidgetId) -> bool {
        self.node(id).is_ok_and(|n| {
            n.shown
                && n.enabled
                && match n.content.kind() {
                    WidgetKind::Button
                    | WidgetKind::Checkbox
                    | WidgetKind::Slider
                    | WidgetKind::TextInput
                    | WidgetKind::TextArea
                    | WidgetKind::Viewport
                    | WidgetKind::List
                    | WidgetKind::Tree
                    | WidgetKind::Table
                    | WidgetKind::Thumbnails => true,
                    WidgetKind::Split => n.parts.iter().any(|p| matches!(p.kind, PartKind::Bar(_))),
                    WidgetKind::Image => self.picker_focus_part(id),
                    WidgetKind::Label => self.has_links(id),
                    WidgetKind::Tabs => n.parts.iter().any(|p| matches!(p.kind, PartKind::Tab(_))),
                    _ => false,
                }
        })
    }

    /// Give `id` the keyboard and gamepad focus. Only shown, enabled buttons, checkboxes, sliders, text inputs,
    /// viewports, splits (with a bar showing), tabs (with a page showing) and labels with links (0.36: its first
    /// link takes it; Tab walks its links before moving on) take it ([`UiError::WrongKind`]
    /// otherwise, or [`UiError::InvalidValue`] for a hidden or disabled one). Scroll boxes around it scroll to show
    /// it.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::{BK_K_DOWN, BK_K_RETURN, BK_K_TAB};
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(300, 200);
    /// let menu = ui.add_column(ui.root()).unwrap();
    /// let play = ui.add_button(menu, "Play").unwrap();
    /// let sound = ui.add_checkbox(menu, "Sound", true).unwrap();
    /// let quit = ui.add_button(menu, "Quit").unwrap();
    /// ui.focus(play).unwrap();
    /// assert!(ui.key(BK_K_DOWN, true, Mods::NONE)); // consumed: the game should skip it
    /// assert_eq!(ui.focused(), Some(sound));
    /// ui.key(BK_K_TAB, true, Mods::NONE);
    /// ui.key(BK_K_RETURN, true, Mods::NONE);
    /// assert!(ui.clicked(quit));
    /// ui.key(BK_K_TAB, true, Mods::SHIFT);
    /// assert_eq!(ui.focused(), Some(sound));
    /// ```
    pub fn focus(&mut self, id: WidgetId) -> Result<(), UiError> {
        self.layout();
        let n = self.node(id)?;
        if !matches!(
            n.content.kind(),
            WidgetKind::Button
                | WidgetKind::Checkbox
                | WidgetKind::Slider
                | WidgetKind::TextInput
                | WidgetKind::TextArea
                | WidgetKind::Viewport
                | WidgetKind::Split
                | WidgetKind::Tabs
                | WidgetKind::List
                | WidgetKind::Tree
                | WidgetKind::Table
                | WidgetKind::Thumbnails
        ) && !self.picker_focus_part(id)
            && !self.has_links(id)
        {
            return Err(UiError::WrongKind);
        }
        if !self.focusable(id) {
            return Err(UiError::InvalidValue("hidden and disabled widgets cannot take focus"));
        }
        if !self.in_modal(id) {
            return Err(UiError::InvalidValue("only widgets inside the open dialog can take focus"));
        }
        self.set_focus(Some(id));
        if self.kind(id) == Some(WidgetKind::Label) {
            self.link_enter(id, false, None);
        }
        Ok(())
    }

    /// The widget with focus, if any.
    pub fn focused(&self) -> Option<WidgetId> {
        self.focus
    }

    /// Take the focus away (nothing has it).
    pub fn clear_focus(&mut self) {
        self.set_focus(None);
    }

    pub(super) fn set_focus(&mut self, f: Option<WidgetId>) {
        if self.focus != f {
            self.focus_changing();
            self.focus = f;
            self.focus_changing();
            self.draw_dirty = true;
            if f.is_some() {
                self.reveal = true;
                self.layout_dirty = true;
            }
        }
    }

    /// Whether keys move the focus and press widgets (on by default). Turn it off when the app's [`UiNav`] actions
    /// are bound to the same keys it passes to [`Ui::key`], so each press moves once; text inputs still take their
    /// editing keys (and Escape still queues `Back`).
    pub fn set_key_nav(&mut self, on: bool) {
        self.key_nav = on;
    }

    /// Whether keys move the focus.
    pub fn key_nav(&self) -> bool {
        self.key_nav
    }

    /// The focusable widgets, in tree order.
    pub(super) fn focus_order(&self) -> Vec<WidgetId> {
        self.live_order().iter().copied().filter(|&id| self.focusable(id)).collect()
    }

    /// Move the focus to the next (or previous) focusable widget in tree order, wrapping around; from nothing, to
    /// the first (or last). Whether there is one.
    fn focus_step(&mut self, back: bool) -> bool {
        let list = self.focus_order();
        let len = list.len();
        if len == 0 {
            return false;
        }
        let next = match (self.focus.and_then(|f| list.iter().position(|&x| x == f)), back) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        self.set_focus(Some(list[next]));
        if self.kind(list[next]) == Some(WidgetKind::Label) {
            self.link_enter(list[next], back, None);
        }
        true
    }

    /// Move the focus to the nearest focusable widget in a direction, by rectangle centres: only widgets whose centre
    /// lies that way count, sideways distance counts double, and ties go to the lower id. Whether it moved.
    fn focus_dir(&mut self, dir: Dir) -> bool {
        let Some(from) = self.focus.and_then(|f| self.focus_rect(f)) else { return false };
        // Doubled centres, so they are whole numbers.
        let centre = |r: crate::Rect| (2 * r.x as i128 + r.w as i128, 2 * r.y as i128 + r.h as i128);
        let (fx, fy) = centre(from);
        let best = self
            .focus_order()
            .into_iter()
            .filter(|&id| Some(id) != self.focus)
            .filter_map(|id| {
                let (x, y) = centre(self.rect(id)?);
                let (ahead, side) = match dir {
                    Dir::Right => (x - fx, y - fy),
                    Dir::Left => (fx - x, y - fy),
                    Dir::Down => (y - fy, x - fx),
                    Dir::Up => (fy - y, x - fx),
                };
                (ahead > 0).then_some((ahead * ahead + 4 * side * side, id))
            })
            .min();
        match best {
            Some((_, id)) => {
                self.set_focus(Some(id));
                true
            }
            None => false,
        }
    }

    fn focused_kind(&self) -> Option<WidgetKind> {
        self.focus.and_then(|f| self.kind(f))
    }

    fn back(&mut self) {
        if self.dialog_back() {
            return;
        }
        let widget = self.focus.unwrap_or(ROOT);
        self.push_event(UiEvent { widget, kind: UiEventKind::Back });
    }

    /// A key went down or up (`BK_K_*` codes from [`crate::keys`]; `mods` are the modifiers held). Returns whether the
    /// UI consumed it, so the game should skip it; a release is consumed when its press was.
    ///
    /// Tab and Shift+Tab move the focus through the focusable widgets in tree order (wrapping). When a widget other
    /// than a viewport has focus: the arrow keys move it to the nearest focusable widget that way (Left and Right step
    /// a slider instead), Enter or Space clicks a button or toggles a checkbox, and Escape queues
    /// [`UiEventKind::Back`]. A focused text input takes every key: its editing keys, Enter (`Submitted`), Up, Down,
    /// Tab and Escape as above, and the rest so that typing does not reach the game. With nothing focused, or a
    /// viewport, only Tab is used.
    ///
    /// Panels: a focused split's arrow keys along its axis move its active bar (the last one pressed) by 8 logical
    /// pixels, Home and End move it as far as it goes, and Enter or Space makes the next bar the active one. Focused
    /// tabs take Left and Right to select the previous or next page, and Shift+Left / Shift+Right to move the
    /// selected page. Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+Page Down and Ctrl+Page Up switch the pages of the tabs that
    /// have focus or hold the focused widget; Page Up and Page Down scroll the scroll box around the focused widget
    /// by its height.
    pub fn key(&mut self, code: i32, down: bool, mods: Mods) -> bool {
        if mods != self.mods && self.hot_link.is_some_and(|h| self.kind(h.0) == Some(WidgetKind::TextArea)) {
            self.draw_dirty = true; // a text area's link under the pointer shows it opens while Ctrl is held
        }
        self.mods = mods;
        if !down {
            let tapped = self.menu_key_up(code);
            let held = self.keys_held.iter().position(|&k| k == code);
            return held.map(|i| self.keys_held.swap_remove(i)).is_some() || tapped;
        }
        if code == BK_K_ESCAPE && (self.cancel_dock_drag() || self.cancel_view_drag()) {
            if !self.keys_held.contains(&code) {
                self.keys_held.push(code);
            }
            return true;
        }
        self.layout();
        let menus = self.menu_key_down(code, mods);
        let used = match menus {
            Some(used) => used,
            None => {
                self.find_bar_key(code, mods)
                    || self.shortcut_key(code, mods)
                    || self.dialog_key(code, mods)
                    || self.menu_mnemonic(code, mods)
                    || self.key_down(code, mods)
            }
        };
        if used && !self.keys_held.contains(&code) {
            self.keys_held.push(code);
        }
        used
    }

    fn key_down(&mut self, code: i32, mods: Mods) -> bool {
        let kind = self.focused_kind();
        let nav = self.key_nav;
        let ctrl = mods.contains(Mods::CTRL);
        if ctrl && matches!(code, BK_K_TAB | BK_K_PAGEUP | BK_K_PAGEDOWN) {
            if let Some(t) = self.tabs_for_focus() {
                let back = (code == BK_K_TAB && mods.contains(Mods::SHIFT)) || code == BK_K_PAGEUP;
                self.step_tab(t, if back { -1 } else { 1 });
                // The focused widget may be on the page that just went away: the tabs take the focus.
                self.set_focus(Some(t));
                return true;
            }
        }
        if let Some(f) = self.focus.filter(|_| kind.is_some_and(WidgetKind::is_view)) {
            if self.view_key(f, code, mods) {
                return true;
            }
        }
        if let Some(f) = self.focus.filter(|_| kind == Some(WidgetKind::TextArea)) {
            match code {
                BK_K_RETURN | BK_K_KP_ENTER if ctrl || mods.contains(Mods::SUPER) => match self.area_link_at_caret(f) {
                    // With the caret in a link (0.36 2b2b): open it.
                    Some(tag) => self.push_event(UiEvent { widget: f, kind: UiEventKind::LinkActivated { tag } }),
                    None => self.activate(f),
                },
                BK_K_ESCAPE => self.back(),
                BK_K_TAB if nav => {
                    self.focus_step(mods.contains(Mods::SHIFT));
                }
                _ => {
                    self.text_key(f, code, mods);
                }
            }
            return true;
        }
        if !ctrl
            && matches!(code, BK_K_PAGEUP | BK_K_PAGEDOWN)
            && self.page_scroll(if code == BK_K_PAGEUP { -1.0 } else { 1.0 })
        {
            return true;
        }
        if kind == Some(WidgetKind::TextInput) {
            let f = self.focus.expect("focused");
            match code {
                BK_K_RETURN | BK_K_KP_ENTER => self.activate(f),
                BK_K_ESCAPE => self.back(),
                BK_K_TAB if !mods.contains(Mods::SHIFT) && self.tab_completes(f) => {
                    self.push_event(UiEvent { widget: f, kind: UiEventKind::Complete });
                }
                BK_K_TAB if nav => {
                    self.focus_step(mods.contains(Mods::SHIFT));
                }
                // Alt+Up and Alt+Down (Ctrl elsewhere) go to the text's start and end.
                BK_K_UP | BK_K_DOWN if mods.contains(Mods::ALT) || ctrl => {
                    self.text_key(f, code, mods);
                }
                BK_K_UP if nav => {
                    self.focus_dir(Dir::Up);
                }
                BK_K_DOWN if nav => {
                    self.focus_dir(Dir::Down);
                }
                _ => {
                    self.text_key(f, code, mods);
                }
            }
            return true;
        }
        if code == BK_K_ESCAPE && kind.is_some_and(|k| k != WidgetKind::Viewport) {
            self.back();
            return true;
        }
        if !nav {
            return false;
        }
        if code == BK_K_TAB {
            let back = mods.contains(Mods::SHIFT);
            // Tab walks a focused label's links before leaving it.
            if let Some(f) = self.focus.filter(|_| kind == Some(WidgetKind::Label)) {
                if self.link_step(f, back) {
                    return true;
                }
            }
            return self.focus_step(back);
        }
        let Some(f) = self.focus.filter(|_| kind != Some(WidgetKind::Viewport)) else { return false };
        if kind == Some(WidgetKind::Image) && self.picker_key(f, code, mods.contains(Mods::SHIFT)) {
            return true;
        }
        let slider = kind == Some(WidgetKind::Slider);
        let shift = mods.contains(Mods::SHIFT);
        if kind == Some(WidgetKind::Split) {
            let along = self.split_orientation(f).map(|o| o.axis());
            let by = match (code, along) {
                (BK_K_LEFT, Some(0)) | (BK_K_UP, Some(1)) => Some(-1.0),
                (BK_K_RIGHT, Some(0)) | (BK_K_DOWN, Some(1)) => Some(1.0),
                (BK_K_HOME, _) => Some(f32::NEG_INFINITY),
                (BK_K_END, _) => Some(f32::INFINITY),
                _ => None,
            };
            if let Some(by) = by {
                self.nudge_bar(f, by);
                return true;
            }
        }
        if kind == Some(WidgetKind::Tabs) && matches!(code, BK_K_LEFT | BK_K_RIGHT) {
            let by = if code == BK_K_LEFT { -1 } else { 1 };
            if shift {
                self.shift_tab(f, by);
            } else {
                self.step_tab(f, by);
            }
            return true;
        }
        if matches!(code, BK_K_LEFT | BK_K_RIGHT) && self.insp_arrow(f, code == BK_K_RIGHT) {
            return true;
        }
        match code {
            BK_K_UP => self.focus_dir(Dir::Up),
            BK_K_DOWN => self.focus_dir(Dir::Down),
            BK_K_LEFT if slider => {
                self.nudge_slider(f, -1.0);
                true
            }
            BK_K_RIGHT if slider => {
                self.nudge_slider(f, 1.0);
                true
            }
            BK_K_LEFT => self.focus_dir(Dir::Left),
            BK_K_RIGHT => self.focus_dir(Dir::Right),
            BK_K_RETURN | BK_K_KP_ENTER | BK_K_SPACE => {
                self.activate(f);
                true
            }
            _ => return false,
        };
        true
    }

    /// Navigate with the app's own actions (call after [`Actions::update`], each frame): up, down, left and right move
    /// the focus to the nearest focusable widget that way (from nothing, to the first one in tree order; left and
    /// right step a focused slider or select the previous or next page of focused tabs, and the two along a focused
    /// split's axis move its bar), accept clicks a button, toggles a checkbox, submits a text input or picks a
    /// split's next bar, and back
    /// queues [`UiEventKind::Back`]. Returns whether any of them was pressed this frame.
    ///
    /// ```
    /// use brightkiln::actions::{Actions, Binding, RawInput};
    /// use brightkiln::keys::{BK_K_DOWN, BK_K_ESCAPE, BK_K_LEFT, BK_K_RETURN, BK_K_RIGHT, BK_K_UP};
    /// use brightkiln::ui::{Ui, UiNav};
    ///
    /// let mut actions = Actions::new();
    /// let mut action = |name: &str, key: i32| {
    ///     let id = actions.add_button(name).unwrap();
    ///     actions.bind(id, Binding::Key(key)).unwrap(); // a pad button would do the same
    ///     id
    /// };
    /// let nav = UiNav {
    ///     up: action("ui_up", BK_K_UP),
    ///     down: action("ui_down", BK_K_DOWN),
    ///     left: action("ui_left", BK_K_LEFT),
    ///     right: action("ui_right", BK_K_RIGHT),
    ///     accept: action("ui_accept", BK_K_RETURN),
    ///     back: action("ui_back", BK_K_ESCAPE),
    /// };
    /// let mut ui = Ui::new(300, 200);
    /// let menu = ui.add_column(ui.root()).unwrap();
    /// let play = ui.add_button(menu, "Play").unwrap();
    ///
    /// actions.handle(RawInput::Key { key: BK_K_DOWN, down: true });
    /// actions.update();
    /// assert!(ui.handle_actions(&actions, &nav));
    /// assert_eq!(ui.focused(), Some(play)); // from nothing to the first widget
    /// actions.handle(RawInput::Key { key: BK_K_DOWN, down: false });
    /// actions.handle(RawInput::Key { key: BK_K_RETURN, down: true });
    /// actions.update();
    /// ui.handle_actions(&actions, &nav);
    /// assert!(ui.clicked(play));
    /// ```
    pub fn handle_actions(&mut self, actions: &Actions, nav: &UiNav) -> bool {
        self.layout();
        let mut used = false;
        for (id, dir) in [(nav.up, Dir::Up), (nav.down, Dir::Down), (nav.left, Dir::Left), (nav.right, Dir::Right)] {
            if actions.pressed(id) {
                used = true;
                self.nav_dir(dir);
            }
        }
        if actions.pressed(nav.accept) {
            used = true;
            // Inside a dialog, accept presses its default button unless the focused widget keeps Enter.
            if !self.dialog_enter() {
                if let Some(f) = self.focus {
                    self.activate(f);
                }
            }
        }
        if actions.pressed(nav.back) {
            used = true;
            self.back();
        }
        used
    }

    fn nav_dir(&mut self, dir: Dir) {
        let view = self.focus.filter(|&f| self.kind(f).is_some_and(WidgetKind::is_view));
        if let Some(f) = view {
            let (dy, dx) = match dir {
                Dir::Up => (-1, 0),
                Dir::Down => (1, 0),
                Dir::Left => (0, -1),
                Dir::Right => (0, 1),
            };
            if self.view_nav(f, dy, dx) {
                return;
            }
        }
        if let Some(f) = self.focus.filter(|_| matches!(dir, Dir::Left | Dir::Right)) {
            if self.insp_arrow(f, dir == Dir::Right) {
                return;
            }
        }
        match self.focus {
            None => {
                let first = self.focus_order().first().copied();
                self.set_focus(first);
            }
            Some(f) if self.kind(f) == Some(WidgetKind::Slider) && matches!(dir, Dir::Left | Dir::Right) => {
                self.nudge_slider(f, if dir == Dir::Left { -1.0 } else { 1.0 });
            }
            Some(f) if self.kind(f) == Some(WidgetKind::Tabs) && matches!(dir, Dir::Left | Dir::Right) => {
                self.step_tab(f, if dir == Dir::Left { -1 } else { 1 });
            }
            Some(f) if self.split_orientation(f).is_some_and(|o| o.axis() == dir.axis()) => {
                self.nudge_bar(f, if matches!(dir, Dir::Left | Dir::Up) { -1.0 } else { 1.0 });
            }
            Some(_) => {
                self.focus_dir(dir);
            }
        }
    }
}
