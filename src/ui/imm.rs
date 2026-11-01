//! The immediate-style helper: per-frame calls that reconcile into retained widgets.
//!
//! Each scope (the panel, or a row, column or grid opened by the helper) remembers last frame's calls as entries keyed
//! by kind plus either the call's position among same-kind calls without an id in that scope, or its explicit id.
//! A call this frame takes the entry with the same key (reusing its widget), or makes a new widget; closing a scope
//! removes the widgets whose entries were not taken and puts the container's children in call order.

use super::{Content, ImageId, Size, Ui, UiError, WidgetId, WidgetKind};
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
}

const KINDS: usize = 9;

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
}

impl Scope {
    fn new(container: WidgetId, old: Vec<Entry>, entry: Option<Entry>) -> Self {
        let index = old.iter().enumerate().map(|(i, e)| ((e.kind, e.key.clone()), i)).collect();
        Self {
            container,
            old: old.into_iter().map(Some).collect(),
            index,
            used: BTreeSet::new(),
            new: Vec::new(),
            auto: [0; KINDS],
            entry,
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
    /// usually one made for it). Then call [`Ui::imm_label`], [`Ui::imm_button`], [`Ui::imm_checkbox`],
    /// [`Ui::imm_slider`], [`Ui::imm_text_input`], [`Ui::imm_image`] and the nested [`Ui::imm_begin_row`] /
    /// [`Ui::imm_begin_column`] / [`Ui::imm_begin_grid`] scopes (each closed by [`Ui::imm_end_scope`]), and finish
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
        if !self.node(panel)?.content.kind().is_container() {
            return Err(UiError::NotAContainer);
        }
        // Forget panels whose container was removed.
        let mut panels = std::mem::take(&mut self.imm.panels);
        panels.retain(|(p, _)| self.contains(*p));
        let old = match panels.iter().position(|(p, _)| *p == panel) {
            Some(i) => panels.remove(i).1,
            None => Vec::new(),
        };
        self.imm.panels = panels;
        self.imm.stack.push(Scope::new(panel, old, None));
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
        self.imm_open(Kind::Row, None)
    }

    /// Open a column scope.
    pub fn imm_begin_column(&mut self) -> Result<WidgetId, UiError> {
        self.imm_open(Kind::Column, None)
    }

    /// Open a grid scope with these column tracks (1 to 1024 of them; changed tracks apply at once).
    pub fn imm_begin_grid(&mut self, columns: &[Size]) -> Result<WidgetId, UiError> {
        Self::check_columns(columns)?;
        self.imm_open(Kind::Grid, Some(columns))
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

    fn imm_open(&mut self, kind: Kind, columns: Option<&[Size]>) -> Result<WidgetId, UiError> {
        let (old, key, parent) = self.imm_take(kind)?;
        let (id, created, sub) = match old {
            Some(e) => {
                if let Some(c) = columns {
                    if let Ok(n) = self.node_mut(e.id) {
                        if matches!(&n.content, Content::Grid(g) if g != c) {
                            n.content = Content::Grid(c.to_vec());
                            self.layout_dirty = true;
                        }
                    }
                }
                (e.id, false, e.sub)
            }
            None => {
                let id = match (kind, columns) {
                    (Kind::Grid, Some(c)) => self.add_grid(parent, c)?,
                    (Kind::Row, _) => self.add_row(parent)?,
                    _ => self.add_column(parent)?,
                };
                (id, true, Vec::new())
            }
        };
        self.imm.last = Some(id);
        self.imm.created = created;
        let entry = Entry { kind, key, id, synced: Synced::None, sub: Vec::new() };
        self.imm.stack.push(Scope::new(id, sub, Some(entry)));
        Ok(id)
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
        if let Ok(n) = self.node_mut(scope.container) {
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
