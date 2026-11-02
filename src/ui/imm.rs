//! The immediate-style helper: per-frame calls that reconcile into retained widgets.
//!
//! Each scope (the panel, or a row, column or grid opened by the helper) remembers last frame's calls as entries keyed
//! by kind plus either the call's position among same-kind calls without an id in that scope, or its explicit id.
//! A call this frame takes the entry with the same key (reusing its widget), or makes a new widget; closing a scope
//! removes the widgets whose entries were not taken and puts the container's children in call order (except in tabs,
//! whose page order is the user's: tab drags persist).

use super::{Content, ImageId, Orientation, Size, Ui, UiError, WidgetId, WidgetKind};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Label,
    Button,
    Image,
    Checkbox,
    Slider,
    TextInput,
    Row,
    Column,
    Grid,
    Split,
    Tabs,
    Scroll,
    Page,
}

const KINDS: usize = 13;

impl Kind {
    fn widget_kind(self) -> WidgetKind {
        match self {
            Kind::Label => WidgetKind::Label,
            Kind::Button => WidgetKind::Button,
            Kind::Image => WidgetKind::Image,
            Kind::Checkbox => WidgetKind::Checkbox,
            Kind::Slider => WidgetKind::Slider,
            Kind::TextInput => WidgetKind::TextInput,
            Kind::Row => WidgetKind::Row,
            Kind::Column => WidgetKind::Column,
            Kind::Grid => WidgetKind::Grid,
            Kind::Split => WidgetKind::Split,
            Kind::Tabs => WidgetKind::Tabs,
            Kind::Scroll => WidgetKind::Scroll,
            Kind::Page => WidgetKind::Column,
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Key {
    Auto(u32),
    Named(String),
}

/// The value the app passed last frame and the value the widget held after that call, so a difference tells who
/// changed it since: the user (the widget's value moved) or the app (the passed value moved).
#[derive(Clone, Debug)]
enum Synced {
    None,
    Bool { app: bool, widget: bool },
    Value { app: u32, widget: u32 }, // f32 bits
    Text { app: String, widget: String },
}

#[derive(Clone, Debug)]
struct Entry {
    kind: Kind,
    key: Key,
    id: WidgetId,
    synced: Synced,
    sub: Vec<Entry>, // a container's children entries
}

struct Scope {
    container: WidgetId,
    old: Vec<Option<Entry>>,
    index: BTreeMap<(Kind, Key), usize>,
    used: BTreeSet<(Kind, Key)>,
    new: Vec<Entry>,
    auto: [u32; KINDS],
    entry: Option<Entry>, // the container's own entry; None for the panel
    created: bool,        // whether the scope's call made its container this frame
}

/// What a scope call opens.
enum Open<'a> {
    Row,
    Column,
    Grid(&'a [Size]),
    Split(Orientation),
    Tabs,
    Scroll,
    Page(&'a str),
}

impl Open<'_> {
    fn kind(&self) -> Kind {
        match self {
            Open::Row => Kind::Row,
            Open::Column => Kind::Column,
            Open::Grid(_) => Kind::Grid,
            Open::Split(_) => Kind::Split,
            Open::Tabs => Kind::Tabs,
            Open::Scroll => Kind::Scroll,
            Open::Page(_) => Kind::Page,
        }
    }
}

impl Scope {
    fn new(container: WidgetId, old: Vec<Entry>, entry: Option<Entry>, created: bool) -> Self {
        let index = old.iter().enumerate().map(|(i, e)| ((e.kind, e.key.clone()), i)).collect();
        Self {
            container,
            old: old.into_iter().map(Some).collect(),
            index,
            used: BTreeSet::new(),
            new: Vec::new(),
            auto: [0; KINDS],
            entry,
            created,
        }
    }
}

/// The helper's state inside a [`Ui`].
#[derive(Default)]
pub(super) struct ImmState {
    panels: Vec<(WidgetId, Vec<Entry>)>,
    stack: Vec<Scope>,
    next_key: Option<String>,
    last: Option<WidgetId>,
    created: bool,
}

const NOT_OPEN: UiError = UiError::Immediate("no immediate frame is open (call imm_begin first)");

impl Ui {
    /// Start an immediate-style frame that builds into the container `panel` (a row, column, grid or anchor box,
    /// usually one made for it, or a dock panel from [`Ui::add_dock_panel`]: one frame per panel, one after another,
    /// keeps the dock retained and each panel's content immediate). Then call [`Ui::imm_label`], [`Ui::imm_button`], [`Ui::imm_checkbox`],
    /// [`Ui::imm_slider`], [`Ui::imm_text_input`], [`Ui::imm_image`] and the nested [`Ui::imm_begin_row`] /
    /// [`Ui::imm_begin_column`] / [`Ui::imm_begin_grid`] scopes and the panel scopes [`Ui::imm_begin_split`],
    /// [`Ui::imm_begin_tabs`] / [`Ui::imm_begin_tab`] and [`Ui::imm_begin_scroll`] (each closed by
    /// [`Ui::imm_end_scope`]), and finish
    /// with [`Ui::imm_end`]. Do this once per frame for each panel, after feeding input and before drawing.
    ///
    /// The calls make retained widgets the first time and reuse them on later frames, so ids, focus, hover and a
    /// slider being dragged carry over; widgets not called in a frame are removed when their scope closes, and the
    /// panel's children follow the call order (with any children the helper did not make kept after them). A call is
    /// matched to last frame's by its kind and its place among the same-kind calls without an id in its scope; give
    /// it an id with [`Ui::imm_id`] instead when calls come and go in a list (such as one button per saved game).
    ///
    /// What the user did comes back from the call after it happened: [`Ui::imm_button`] is true in the frame after
    /// the click (until the next draw ends the frame), and the value calls write the user's change into your
    /// variable. Change your variable and the widget follows. [`Ui::imm_last`] is the widget of the last call (for
    /// styling, layout or [`Ui::submitted`]) and [`Ui::imm_created`] says whether that call made it.
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    ///
    /// let mut ui = Ui::new(320, 240);
    /// let panel = ui.add_column(ui.root()).unwrap();
    /// let (mut sound, mut volume, mut name) = (true, 0.5_f32, String::from("Ada"));
    ///
    /// let mut frame = |ui: &mut Ui| -> bool {
    ///     ui.imm_begin(panel).unwrap();
    ///     ui.imm_label("Settings").unwrap();
    ///     ui.imm_checkbox("Sound", &mut sound).unwrap();
    ///     ui.imm_begin_row().unwrap();
    ///     ui.imm_label("Volume").unwrap();
    ///     ui.imm_slider(0.0, 1.0, &mut volume).unwrap();
    ///     ui.imm_end_scope().unwrap();
    ///     ui.imm_text_input(&mut name).unwrap();
    ///     let play = ui.imm_button("Play").unwrap();
    ///     ui.imm_end().unwrap();
    ///     play
    /// };
    ///
    /// assert!(!frame(&mut ui));
    /// let ids = ui.children(panel).unwrap().to_vec();
    /// ui.layout();
    /// let play = ids[4];
    /// let r = ui.rect(play).unwrap();
    /// ui.pointer_button(1, true, r.x + 2, r.y + 2);
    /// ui.pointer_button(1, false, r.x + 2, r.y + 2);
    /// assert!(frame(&mut ui)); // the click is answered by the next frame's call
    /// assert_eq!(ui.children(panel).unwrap(), &ids[..]); // the same widgets
    /// ```
    pub fn imm_begin(&mut self, panel: WidgetId) -> Result<(), UiError> {
        if !self.imm.stack.is_empty() {
            return Err(UiError::Immediate("an immediate frame is already open (call imm_end first)"));
        }
        if !self.node(panel)?.content.kind().is_container() || self.in_inspector(panel) {
            return Err(UiError::NotAContainer);
        }
        if self.arranged_by_dock(panel) {
            return Err(UiError::Dock(
                "a dock arranges its splits, stacks and floating windows: build into a dock panel",
            ));
        }
        // Forget panels whose container was removed.
        let mut panels = std::mem::take(&mut self.imm.panels);
        panels.retain(|(p, _)| self.contains(*p));
        let old = match panels.iter().position(|(p, _)| *p == panel) {
            Some(i) => panels.remove(i).1,
            None => Vec::new(),
        };
        self.imm.panels = panels;
        self.imm.stack.push(Scope::new(panel, old, None, false));
        self.imm.next_key = None;
        self.imm.last = None;
        self.imm.created = false;
        Ok(())
    }

    /// Finish the immediate-style frame: close any scopes still open, remove the widgets not called this frame and
    /// put the rest in call order.
    pub fn imm_end(&mut self) -> Result<(), UiError> {
        if self.imm.stack.is_empty() {
            return Err(NOT_OPEN);
        }
        while !self.imm.stack.is_empty() {
            self.imm_close();
        }
        self.imm.next_key = None;
        Ok(())
    }

    /// Whether an immediate-style frame is open (between [`Ui::imm_begin`] and [`Ui::imm_end`]).
    pub fn imm_active(&self) -> bool {
        !self.imm.stack.is_empty()
    }

    /// Give the next immediate call (a widget or a scope) the id `id` instead of its place in the call order. Ids
    /// need only differ among same-kind calls in one scope; using one twice there in a frame is an error.
    pub fn imm_id(&mut self, id: &str) -> Result<(), UiError> {
        if self.imm.stack.is_empty() {
            return Err(NOT_OPEN);
        }
        self.imm.next_key = Some(id.to_string());
        Ok(())
    }

    /// The widget made or reused by the last immediate call this frame (`None` before the first).
    pub fn imm_last(&self) -> Option<WidgetId> {
        self.imm.last
    }

    /// Whether the last immediate call made its widget (this is its first frame): the time to style it once.
    pub fn imm_created(&self) -> bool {
        self.imm.created
    }

    /// A label showing `text`.
    pub fn imm_label(&mut self, text: &str) -> Result<WidgetId, UiError> {
        let (old, key, parent) = self.imm_take(Kind::Label)?;
        let (id, created) = match old {
            Some(e) => {
                let _ = self.set_text(e.id, text);
                (e.id, false)
            }
            None => (self.add_label(parent, text)?, true),
        };
        self.imm_put(Entry { kind: Kind::Label, key, id, synced: Synced::None, sub: Vec::new() }, created);
        Ok(id)
    }

    /// A button showing `text`; true when it was clicked this frame (since the last draw).
    pub fn imm_button(&mut self, text: &str) -> Result<bool, UiError> {
        let (old, key, parent) = self.imm_take(Kind::Button)?;
        let (id, created) = match old {
            Some(e) => {
                let _ = self.set_text(e.id, text);
                (e.id, false)
            }
            None => (self.add_button(parent, text)?, true),
        };
        self.imm_put(Entry { kind: Kind::Button, key, id, synced: Synced::None, sub: Vec::new() }, created);
        Ok(self.clicked(id))
    }

    /// An image widget showing registered image `image`.
    pub fn imm_image(&mut self, image: ImageId) -> Result<WidgetId, UiError> {
        self.image(image)?;
        let (old, key, parent) = self.imm_take(Kind::Image)?;
        let (id, created) = match old {
            Some(e) => {
                let _ = self.set_image(e.id, image);
                (e.id, false)
            }
            None => (self.add_image(parent, image)?, true),
        };
        self.imm_put(Entry { kind: Kind::Image, key, id, synced: Synced::None, sub: Vec::new() }, created);
        Ok(id)
    }

    /// A checkbox labelled `text` showing `*value`. When the user toggled it since the last call, `*value` takes
    /// the new state and the result is true; when your `*value` changed instead, the checkbox follows it (the
    /// user's change wins if both did).
    pub fn imm_checkbox(&mut self, text: &str, value: &mut bool) -> Result<bool, UiError> {
        let (old, key, parent) = self.imm_take(Kind::Checkbox)?;
        let (id, created, changed) = match old {
            Some(e) => {
                let _ = self.set_text(e.id, text);
                let now = self.checked(e.id).unwrap_or(*value);
                let changed = match e.synced {
                    Synced::Bool { widget, .. } if now != widget => {
                        *value = now;
                        true
                    }
                    Synced::Bool { app, .. } if *value == app => false,
                    _ => {
                        let _ = self.set_checked(e.id, *value);
                        false
                    }
                };
                (e.id, false, changed)
            }
            None => (self.add_checkbox(parent, text, *value)?, true, false),
        };
        let synced = Synced::Bool { app: *value, widget: self.checked(id).unwrap_or(*value) };
        self.imm_put(Entry { kind: Kind::Checkbox, key, id, synced, sub: Vec::new() }, created);
        Ok(changed)
    }

    /// A slider over `min..=max` (finite, `min` not above `max`) showing `*value` (finite; shown limited to the range
    /// and step). When the user moved it since the last call, `*value` takes the new value and the result is true;
    /// when your `*value` changed instead, the slider follows it. A changed range applies at once. Set a step on
    /// [`Ui::imm_last`] with [`Ui::set_slider_step`].
    pub fn imm_slider(&mut self, min: f32, max: f32, value: &mut f32) -> Result<bool, UiError> {
        super::check(min.is_finite() && max.is_finite() && min <= max && (max - min).is_finite(), "slider range")?;
        super::check(value.is_finite(), "slider value must be finite")?;
        let (old, key, parent) = self.imm_take(Kind::Slider)?;
        let (id, created, changed) = match old {
            Some(e) => {
                let now = self.value(e.id).unwrap_or(*value);
                let user = matches!(e.synced, Synced::Value { widget, .. } if now.to_bits() != widget);
                let app = !matches!(e.synced, Synced::Value { app, .. } if value.to_bits() == app);
                if user {
                    *value = now;
                }
                if let Ok(n) = self.node_mut(e.id) {
                    if let Content::Slider(s) = &mut n.content {
                        if (s.min, s.max) != (min, max) {
                            s.min = min;
                            s.max = max;
                            s.value = s.snap(s.value);
                            self.draw_dirty = true;
                        }
                    }
                }
                if app && !user {
                    let _ = self.set_value(e.id, *value);
                }
                (e.id, false, user)
            }
            None => (self.add_slider(parent, min, max, *value)?, true, false),
        };
        let widget = self.value(id).unwrap_or(*value).to_bits();
        let synced = Synced::Value { app: value.to_bits(), widget };
        self.imm_put(Entry { kind: Kind::Slider, key, id, synced, sub: Vec::new() }, created);
        Ok(changed)
    }

    /// A single-line text input showing `*text`. When the user edited it since the last call, `*text` takes the new
    /// text and the result is true; when your `*text` changed instead, the input follows it (caret at the end). For
    /// Enter, ask [`Ui::submitted`] about [`Ui::imm_last`].
    pub fn imm_text_input(&mut self, text: &mut String) -> Result<bool, UiError> {
        let (old, key, parent) = self.imm_take(Kind::TextInput)?;
        let (id, created, changed) = match old {
            Some(e) => {
                let now = self.text(e.id).unwrap_or_default().to_string();
                let (user, app) = match &e.synced {
                    Synced::Text { app, widget } => (now != *widget, text != app),
                    _ => (false, true),
                };
                if user {
                    text.clone_from(&now);
                } else if app {
                    let _ = self.set_text(e.id, text);
                }
                (e.id, false, user)
            }
            None => (self.add_text_input(parent, text)?, true, false),
        };
        let widget = self.text(id).unwrap_or_default().to_string();
        let synced = Synced::Text { app: text.clone(), widget };
        self.imm_put(Entry { kind: Kind::TextInput, key, id, synced, sub: Vec::new() }, created);
        Ok(changed)
    }

    /// Open a row scope: the following calls go into it until [`Ui::imm_end_scope`]. Returns the row.
    pub fn imm_begin_row(&mut self) -> Result<WidgetId, UiError> {
        self.imm_open(Open::Row)
    }

    /// Open a column scope.
    pub fn imm_begin_column(&mut self) -> Result<WidgetId, UiError> {
        self.imm_open(Open::Column)
    }

    /// Open a grid scope with these column tracks (1 to 1024 of them; changed tracks apply at once).
    pub fn imm_begin_grid(&mut self, columns: &[Size]) -> Result<WidgetId, UiError> {
        Self::check_columns(columns)?;
        self.imm_open(Open::Grid(columns))
    }

    /// Open a split scope ([`Ui::add_split`]): each call inside is a pane, in call order (a changed orientation
    /// applies at once). The pane weights live in the split, so the user's bar drags persist; give a pane its first
    /// weight with [`Ui::imm_pane_weight`].
    ///
    /// ```
    /// use brightkiln::ui::{Orientation, Size, Ui};
    ///
    /// let mut ui = Ui::new(400, 200);
    /// let panel = ui.add_column(ui.root()).unwrap();
    /// ui.set_size(panel, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let mut frame = |ui: &mut Ui| {
    ///     ui.imm_begin(panel).unwrap();
    ///     let split = ui.imm_begin_split(Orientation::Horizontal).unwrap();
    ///     ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ///     ui.imm_begin_column().unwrap();
    ///     ui.imm_pane_weight(1.0).unwrap();
    ///     ui.imm_label("Outliner").unwrap();
    ///     ui.imm_end_scope().unwrap();
    ///     ui.imm_begin_scroll().unwrap();
    ///     ui.imm_pane_weight(3.0).unwrap(); // only when the pane is made: the user's drags win later
    ///     ui.imm_label("Properties").unwrap();
    ///     ui.imm_end_scope().unwrap();
    ///     ui.imm_end_scope().unwrap();
    ///     ui.imm_end().unwrap();
    ///     split
    /// };
    /// let split = frame(&mut ui);
    /// let panes = ui.children(split).unwrap().to_vec();
    /// assert_eq!(ui.pane_weight(panes[1]), Some(3.0));
    /// ui.set_pane_weight(panes[1], 1.0).unwrap(); // as a bar drag would
    /// frame(&mut ui);
    /// assert_eq!(ui.pane_weight(panes[1]), Some(1.0));
    /// ```
    pub fn imm_begin_split(&mut self, orientation: Orientation) -> Result<WidgetId, UiError> {
        self.imm_open(Open::Split(orientation))
    }

    /// Open a tabs scope ([`Ui::add_tabs`]) for [`Ui::imm_begin_tab`] pages. Unlike other scopes, closing it keeps
    /// the pages in the order they have, so the user's tab drags persist: pages are matched as other calls are, a
    /// new page is added at the end, a page not called this frame is removed, and the selected page stays selected.
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    ///
    /// let mut ui = Ui::new(400, 200);
    /// let panel = ui.add_column(ui.root()).unwrap();
    /// let mut frame = |ui: &mut Ui| -> Vec<bool> {
    ///     ui.imm_begin(panel).unwrap();
    ///     ui.imm_begin_tabs().unwrap();
    ///     let mut shown = Vec::new();
    ///     for title in ["Scene", "Assets"] {
    ///         shown.push(ui.imm_begin_tab(title).unwrap());
    ///         ui.imm_label(title).unwrap(); // always called: a hidden page keeps its widgets
    ///         ui.imm_end_scope().unwrap();
    ///     }
    ///     ui.imm_end_scope().unwrap();
    ///     ui.imm_end().unwrap();
    ///     shown
    /// };
    /// assert_eq!(frame(&mut ui), [true, false]);
    /// let tabs = ui.children(panel).unwrap()[0];
    /// let assets = ui.children(tabs).unwrap()[1];
    /// ui.select_tab(assets).unwrap(); // as a click on its header would
    /// assert_eq!(frame(&mut ui), [false, true]);
    /// ```
    pub fn imm_begin_tabs(&mut self) -> Result<WidgetId, UiError> {
        self.imm_open(Open::Tabs)
    }

    /// Open a tab page scope (a column titled `title`) in a tabs scope (or a tabs panel); true when it is the page
    /// the tabs show as of this call (a selected page not called this frame still counts until the scope closes, so
    /// in that frame no page may be shown). Call the page's content either way (a page whose calls are skipped loses its widgets); the
    /// result is for skipping expensive updates of hidden pages. [`Ui::imm_last`] is the page.
    pub fn imm_begin_tab(&mut self, title: &str) -> Result<bool, UiError> {
        let tabs = self.imm.stack.last().ok_or(NOT_OPEN)?.container;
        if self.kind(tabs) != Some(WidgetKind::Tabs) {
            return Err(UiError::Immediate("imm_begin_tab needs a tabs scope (imm_begin_tabs)"));
        }
        let page = self.imm_open(Open::Page(title))?;
        Ok(self.selected_tab(tabs) == Some(page))
    }

    /// Open a scroll box scope ([`Ui::add_scroll`]); its offset lives in the widget, so the user's scrolling
    /// persists.
    pub fn imm_begin_scroll(&mut self) -> Result<WidgetId, UiError> {
        self.imm_open(Open::Scroll)
    }

    /// Give the current split pane its weight ([`Ui::set_pane_weight`]) if this frame made it, so later frames
    /// keep the user's bar drags. The current pane is the last call's widget when it is a split's child (call this
    /// right after the pane's call or scope), else the innermost open scope that is one ([`UiError::Immediate`]
    /// with neither).
    pub fn imm_pane_weight(&mut self, weight: f32) -> Result<(), UiError> {
        if self.imm.stack.is_empty() {
            return Err(NOT_OPEN);
        }
        super::check(weight.is_finite() && weight > 0.0 && weight <= 1e6, "a pane weight is above 0, up to 1e6")?;
        let in_split = |ui: &Ui, id: WidgetId| ui.parent(id).and_then(|p| ui.kind(p)) == Some(WidgetKind::Split);
        let pane = match self.imm.last {
            Some(last) if in_split(self, last) => Some((last, self.imm.created)),
            _ => self.imm.stack.iter().rev().find(|s| in_split(self, s.container)).map(|s| (s.container, s.created)),
        };
        let (pane, created) =
            pane.ok_or(UiError::Immediate("imm_pane_weight needs a pane: a call or open scope directly in a split"))?;
        if created {
            self.set_pane_weight(pane, weight)?;
        }
        Ok(())
    }

    /// Close the scope opened last (not the panel: that is [`Ui::imm_end`]).
    pub fn imm_end_scope(&mut self) -> Result<(), UiError> {
        match self.imm.stack.len() {
            0 => Err(NOT_OPEN),
            1 => Err(UiError::Immediate("no scope is open (imm_end finishes the panel)")),
            _ => {
                self.imm_close();
                Ok(())
            }
        }
    }

    // ---- reconciling

    /// The key of the next call in the innermost scope, last frame's entry for it (if its widget is still there)
    /// and the container to add a new widget to.
    fn imm_take(&mut self, kind: Kind) -> Result<(Option<Entry>, Key, WidgetId), UiError> {
        let named = self.imm.next_key.take();
        let top = self.imm.stack.last_mut().ok_or(NOT_OPEN)?;
        let key = match named {
            Some(k) => Key::Named(k),
            None => {
                let n = &mut top.auto[kind as usize];
                *n += 1;
                Key::Auto(*n - 1)
            }
        };
        if !top.used.insert((kind, key.clone())) {
            return Err(UiError::Immediate("an immediate id is used twice by same-kind calls in one scope"));
        }
        let old = top.index.get(&(kind, key.clone())).and_then(|&i| top.old[i].take());
        let container = top.container;
        let old = old.filter(|e| self.parent(e.id) == Some(container) && self.kind(e.id) == Some(kind.widget_kind()));
        Ok((old, key, container))
    }

    fn imm_put(&mut self, entry: Entry, created: bool) {
        self.imm.last = Some(entry.id);
        self.imm.created = created;
        if let Some(top) = self.imm.stack.last_mut() {
            top.new.push(entry);
        }
    }

    fn imm_open(&mut self, open: Open) -> Result<WidgetId, UiError> {
        let kind = open.kind();
        let (old, key, parent) = self.imm_take(kind)?;
        let (id, created, sub) = match old {
            Some(e) => {
                self.imm_update(e.id, &open);
                (e.id, false, e.sub)
            }
            None => {
                let id = match open {
                    Open::Row => self.add_row(parent)?,
                    Open::Column => self.add_column(parent)?,
                    Open::Grid(c) => self.add_grid(parent, c)?,
                    Open::Split(o) => self.add_split(parent, o)?,
                    Open::Tabs => self.add_tabs(parent)?,
                    Open::Scroll => self.add_scroll(parent)?,
                    Open::Page(title) => {
                        let id = self.add_column(parent)?;
                        self.set_tab_title(id, title)?;
                        id
                    }
                };
                (id, true, Vec::new())
            }
        };
        self.imm.last = Some(id);
        self.imm.created = created;
        let entry = Entry { kind, key, id, synced: Synced::None, sub: Vec::new() };
        self.imm.stack.push(Scope::new(id, sub, Some(entry), created));
        Ok(id)
    }

    /// Apply a reused scope call's arguments (grid tracks, split orientation, page title) to its widget.
    fn imm_update(&mut self, id: WidgetId, open: &Open) {
        match *open {
            Open::Grid(c) => self.imm_set_tracks(id, c),
            Open::Split(o) => self.imm_set_orientation(id, o),
            Open::Page(title) => self.imm_set_title(id, title),
            _ => {}
        }
    }

    fn imm_set_tracks(&mut self, id: WidgetId, columns: &[Size]) {
        if let Ok(n) = self.node_mut(id) {
            if matches!(&n.content, Content::Grid(g) if g != columns) {
                n.content = Content::Grid(columns.to_vec());
                self.layout_dirty = true;
            }
        }
    }

    fn imm_set_orientation(&mut self, id: WidgetId, o: Orientation) {
        if let Ok(Content::Split(s)) = self.node_mut(id).map(|n| &mut n.content) {
            if s.dir != o {
                s.dir = o;
                self.layout_dirty = true;
            }
        }
    }

    fn imm_set_title(&mut self, id: WidgetId, title: &str) {
        if self.tab_title(id) != Some(title) {
            let _ = self.set_tab_title(id, title);
        }
    }

    /// Close the innermost scope: remove what was not called, order the container's children by the calls and hand
    /// the entries to the enclosing scope (or keep them for the panel's next frame).
    fn imm_close(&mut self) {
        let Some(scope) = self.imm.stack.pop() else { return };
        for e in scope.old.into_iter().flatten() {
            let _ = self.remove(e.id);
        }
        let ids: Vec<WidgetId> = scope.new.iter().map(|e| e.id).collect();
        let set: BTreeSet<WidgetId> = ids.iter().copied().collect();
        let ordered = self.kind(scope.container) != Some(WidgetKind::Tabs); // tabs keep the user's page order
        if let Some(n) = self.node_mut(scope.container).ok().filter(|_| ordered) {
            let mut order = ids;
            order.extend(n.children.iter().copied().filter(|c| !set.contains(c)));
            if n.children != order {
                n.children = order;
                self.layout_dirty = true;
            }
        }
        match scope.entry {
            Some(mut e) => {
                e.sub = scope.new;
                if let Some(top) = self.imm.stack.last_mut() {
                    top.new.push(e);
                }
            }
            None => self.imm.panels.push((scope.container, scope.new)),
        }
    }
}
