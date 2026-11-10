//! Property inspectors ([`Ui::add_inspector`]): the named values of a [`PropertySource`] in two columns, each edited
//! by a widget made for its type, rebuilt only when asked ([`Ui::inspector_refresh`]).

use super::text_edit::TextEditor;
use super::widgets::SliderState;
use super::{check, len_ok, Content, Edges, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::Color;
use std::collections::{BTreeMap, BTreeSet};

/// The most properties an inspector reads; later ones are left out.
const MAX_PROPERTIES: usize = 1 << 20;
/// The name column's width until [`Ui::set_inspector_name_width`], in logical pixels.
const NAME_WIDTH: f32 = 120.0;
/// The gap between an inspector's cells, and between the parts of a vector or colour editor.
const GAP: f32 = 4.0;
/// The width of a colour editor's swatch, in logical pixels.
const SWATCH: f32 = 20.0;

/// Where an inspector's properties come from: your data, read on [`Ui::inspector_refresh`] and written back as the
/// user edits it. Like [`RowSource`](super::RowSource), it is asked only for what it holds now; nothing is copied
/// out of it ahead of time.
pub trait PropertySource: Send {
    /// How many properties there are (at most about a million are read).
    fn count(&self) -> usize;

    /// Fill `out` with the property at `index` (from 0 to `count() - 1`), in display order. `out` may hold another
    /// property: set every field. Keys must be unique; a property whose key came earlier is left out.
    fn property(&self, index: usize, out: &mut Property);

    /// The user edited the property with this key: store `value` and return true, or return false to refuse it.
    /// Either way the row then shows what [`PropertySource::property`] gives for it again.
    fn set(&mut self, key: u64, value: &PropValue) -> bool;
}

/// One row of an inspector.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Property {
    /// Names the property in edits and events; stable while the property exists, unique in the inspector.
    pub key: u64,
    /// Shown in the name column.
    pub name: String,
    /// Its value, and how it is edited.
    pub value: PropValue,
    /// How far the row is indented: rows deeper than a [`PropValue::Group`] just before them belong to it and hide
    /// while it is collapsed.
    pub depth: u8,
    /// Shown but not editable (its editor is disabled).
    pub read_only: bool,
}

impl Property {
    /// A property at depth 0 that can be edited.
    pub fn new(key: u64, name: &str, value: PropValue) -> Self {
        Self { key, name: name.to_string(), value, depth: 0, read_only: false }
    }
}

/// A property's value, which picks its editor. Values out of their range are limited to it when read.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum PropValue {
    /// A header that folds the deeper rows after it (an expander box: `Expanded` / `Collapsed` events).
    #[default]
    Group,
    /// A checkbox.
    Bool(bool),
    /// A slider when both bounds are finite, else a text input that takes a number (Enter or leaving it commits;
    /// text that is not a finite number goes back to the value). Infinite bounds mean unbounded; a `step` above 0
    /// moves values onto `min + k * step` (from 0 when `min` is infinite), 0 allows any value.
    Number {
        /// The value.
        value: f32,
        /// The lower bound.
        min: f32,
        /// The upper bound.
        max: f32,
        /// The step (0: any value).
        step: f32,
    },
    /// A text input (Enter or leaving it commits).
    Text(String),
    /// A button showing the option picked; a click, Enter or Right picks the next one, Left the one before (wrapping).
    Choice {
        /// The option picked.
        index: usize,
        /// The options' names.
        options: Vec<String>,
    },
    /// A swatch and a text input taking `#rrggbbaa` or `#rrggbb` (the `#` is optional).
    Color(Color),
    /// `len` (2 to 4) number inputs side by side for the first `len` values, all within `min` to `max` on `step` as
    /// for [`PropValue::Number`].
    Vector {
        /// The values (the first `len` are used).
        values: [f32; 4],
        /// How many values, 2 to 4.
        len: u8,
        /// The lower bound.
        min: f32,
        /// The upper bound.
        max: f32,
        /// The step (0: any value).
        step: f32,
    },
}

impl PropValue {
    /// A number from `min` to `max` (infinite for no bound), on `step` (0 for any value).
    pub fn number(value: f32, min: f32, max: f32, step: f32) -> Self {
        PropValue::Number { value, min, max, step }
    }

    /// A choice of `options`, `index` picked.
    pub fn choice(index: usize, options: &[&str]) -> Self {
        PropValue::Choice { index, options: options.iter().map(|s| s.to_string()).collect() }
    }

    /// A vector of 2 to 4 values (more are left out, missing ones are 0), unbounded with any value.
    pub fn vector(values: &[f32]) -> Self {
        let mut v = [0.0; 4];
        for (d, s) in v.iter_mut().zip(values) {
            *d = *s;
        }
        let len = values.len().clamp(2, 4) as u8;
        PropValue::Vector { values: v, len, min: f32::NEG_INFINITY, max: f32::INFINITY, step: 0.0 }
    }
}

/// Which editor a value gets: a row is rebuilt only when this changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Group,
    Bool,
    Slider,
    Number,
    Text,
    Choice,
    Color,
    Vector(u8),
}

fn shape(v: &PropValue) -> Shape {
    match v {
        PropValue::Group => Shape::Group,
        PropValue::Bool(_) => Shape::Bool,
        PropValue::Number { min, max, .. } if (max - min).is_finite() => Shape::Slider,
        PropValue::Number { .. } => Shape::Number,
        PropValue::Text(_) => Shape::Text,
        PropValue::Choice { .. } => Shape::Choice,
        PropValue::Color(_) => Shape::Color,
        PropValue::Vector { len, .. } => Shape::Vector(*len),
    }
}

/// Bounds with NaN and backwards infinities made unbounded, and `max` at least `min`.
fn bounds(min: f32, max: f32) -> (f32, f32) {
    let min = if min.is_nan() || min == f32::INFINITY { f32::NEG_INFINITY } else { min };
    let max = if max.is_nan() || max == f32::NEG_INFINITY { f32::INFINITY } else { max };
    (min, max.max(min))
}

fn clean_step(step: f32) -> f32 {
    if step.is_finite() && step > 0.0 {
        step
    } else {
        0.0
    }
}

/// `v` (0 if not finite) within `min..=max` and on the step (a value exactly between two steps goes up).
fn fix(v: f32, min: f32, max: f32, step: f32) -> f32 {
    let mut v = if v.is_finite() { v.clamp(min, max) } else { 0.0f32.clamp(min, max) };
    if step > 0.0 {
        let base = if min.is_finite() { min } else { 0.0 };
        let s = base + ((v - base) / step + 0.5).floor() * step;
        v = if s > max { s - step } else { s };
        v = v.clamp(min, max);
    }
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

fn sanitize(p: &mut Property) {
    match &mut p.value {
        PropValue::Number { value, min, max, step } => {
            (*min, *max) = bounds(*min, *max);
            *step = clean_step(*step);
            *value = fix(*value, *min, *max, *step);
        }
        PropValue::Choice { index, options } => *index = (*index).min(options.len().saturating_sub(1)),
        PropValue::Vector { values, len, min, max, step } => {
            *len = (*len).clamp(2, 4);
            (*min, *max) = bounds(*min, *max);
            *step = clean_step(*step);
            for v in values.iter_mut() {
                *v = fix(*v, *min, *max, *step);
            }
        }
        _ => {}
    }
}

fn fmt_num(v: f32) -> String {
    format!("{v}")
}

fn parse_num(s: &str) -> Option<f32> {
    s.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

fn fmt_color(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
}

fn parse_color(s: &str) -> Option<Color> {
    let t = s.trim();
    let t = t.strip_prefix('#').unwrap_or(t);
    if !(t.len() == 6 || t.len() == 8) || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).ok();
    let a = if t.len() == 8 { byte(6)? } else { 255 };
    Some(Color::new(byte(0)?, byte(2)?, byte(4)?, a))
}

/// The widgets of one shown row.
#[derive(Clone, Debug)]
struct Row {
    key: u64,
    shape: Shape,
    /// The value the editor shows (written only when the source's value changes, so an edit in progress stays).
    shown: Option<PropValue>,
    /// The name label (a group's header checkbox).
    name: WidgetId,
    /// The editor cell (a row holding the inputs for colours and vectors; an empty label for groups).
    editor: WidgetId,
    /// The widgets the user edits (for a colour: the swatch, then the text input).
    inputs: Vec<WidgetId>,
}

/// An inspector's data, kept by the [`Ui`] beside its node.
#[derive(Default)]
pub(super) struct Inspector {
    source: Option<Box<dyn PropertySource>>,
    /// The properties as last read, cleaned up, without repeated keys.
    props: Vec<Property>,
    /// Each property's index in the source.
    src_index: Vec<usize>,
    /// Each key's index in `props`.
    at: BTreeMap<u64, usize>,
    /// The shown rows, in order.
    rows: Vec<Row>,
    /// The groups that are collapsed.
    folded: BTreeSet<u64>,
}

/// What a widget is in its inspector's row.
#[derive(Clone, Copy, Debug)]
enum Part {
    Name,
    Input(usize),
}

impl Ui {
    /// Add a property inspector: the properties of a [`PropertySource`] ([`Ui::set_inspector_source`]) in two
    /// columns, names on the left (a fixed width, [`Ui::set_inspector_name_width`]) and an editor for each value on
    /// the right ([`PropValue`] lists them), indented by depth under foldable groups. It reads the source only on
    /// [`Ui::inspector_refresh`] (call it after your data changes); rows are matched by key, so their widgets, focus
    /// and hover stay. Each user edit calls [`PropertySource::set`]: accepted, it queues
    /// [`UiEventKind::Edited`] with the key (the widget is the inspector); either way the row is read again. Give
    /// it a `Fill` width (and put it in a scroll box for long lists). Its rows are its own: adding children to it
    /// or removing them fails; style or focus them through [`Ui::inspector_widget`].
    ///
    /// ```
    /// use brightkiln::ui::{PropValue, Property, PropertySource, Size, Ui, UiEventKind};
    ///
    /// struct Player { name: String, speed: f32, visible: bool }
    ///
    /// impl PropertySource for Player {
    ///     fn count(&self) -> usize { 4 }
    ///     fn property(&self, index: usize, out: &mut Property) {
    ///         let deep = |key, name: &str, value| Property { depth: 1, ..Property::new(key, name, value) };
    ///         *out = match index {
    ///             0 => Property::new(1, "Player", PropValue::Group),
    ///             1 => deep(2, "Name", PropValue::Text(self.name.clone())),
    ///             2 => deep(3, "Speed", PropValue::number(self.speed, 0.0, 10.0, 0.5)),
    ///             _ => deep(4, "Visible", PropValue::Bool(self.visible)),
    ///         };
    ///     }
    ///     fn set(&mut self, key: u64, value: &PropValue) -> bool {
    ///         match (key, value) {
    ///             (2, PropValue::Text(t)) if !t.is_empty() => self.name = t.clone(),
    ///             (3, PropValue::Number { value, .. }) => self.speed = *value,
    ///             (4, PropValue::Bool(b)) => self.visible = *b,
    ///             _ => return false, // refused: the row shows the old value again
    ///         }
    ///         true
    ///     }
    /// }
    ///
    /// let mut ui = Ui::new(400, 200);
    /// let inspector = ui.add_inspector(ui.root()).unwrap();
    /// ui.set_size(inspector, Size::Fill(1.0), Size::Fit).unwrap();
    /// let player = Player { name: "Ada".into(), speed: 2.0, visible: true };
    /// ui.set_inspector_source(inspector, Some(Box::new(player))).unwrap();
    ///
    /// // The user types a name and presses Enter.
    /// let name = ui.inspector_widget(inspector, 2).unwrap();
    /// ui.focus(name).unwrap();
    /// ui.set_text(name, "Grace").unwrap();
    /// ui.key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE);
    /// let e = ui.poll().unwrap();
    /// assert_eq!((e.widget, e.kind), (inspector, UiEventKind::Edited { key: 2 }));
    ///
    /// // An empty name is refused, and the old one comes back.
    /// ui.set_text(name, "").unwrap();
    /// ui.key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE);
    /// assert_eq!(ui.poll(), None);
    /// assert_eq!(ui.text(name), Some("Grace"));
    /// ```
    pub fn add_inspector(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        let id = self.add(parent, Content::Inspector(vec![Size::Fixed(NAME_WIDTH), Size::Fill(1.0)]))?;
        self.node_mut(id)?.props.gap = GAP;
        self.inspectors.insert(id, Inspector::default());
        Ok(id)
    }

    fn inspector(&self, id: WidgetId) -> Result<&Inspector, UiError> {
        self.node(id)?;
        self.inspectors.get(&id).ok_or(UiError::WrongKind)
    }

    fn inspector_mut(&mut self, id: WidgetId) -> Result<&mut Inspector, UiError> {
        self.node(id)?;
        self.inspectors.get_mut(&id).ok_or(UiError::WrongKind)
    }

    /// Give an inspector its source (`None` empties it) and read it ([`Ui::inspector_refresh`]). The old source is
    /// dropped; removing the inspector drops the source too.
    pub fn set_inspector_source(
        &mut self,
        id: WidgetId,
        source: Option<Box<dyn PropertySource>>,
    ) -> Result<(), UiError> {
        self.inspector_mut(id)?.source = source;
        self.inspector_refresh(id)
    }

    /// Take an inspector's source back, leaving it empty.
    pub fn take_inspector_source(&mut self, id: WidgetId) -> Result<Option<Box<dyn PropertySource>>, UiError> {
        let source = self.inspector_mut(id)?.source.take();
        self.inspector_refresh(id)?;
        Ok(source)
    }

    /// Read every property from the source again and update the rows: kept rows (by key, with the same kind of
    /// editor) keep their widgets, and an editor is rewritten only when its value changed, so text being typed stays
    /// while the data under it does not change. Call it after your data changes; nothing is polled per frame.
    pub fn inspector_refresh(&mut self, id: WidgetId) -> Result<(), UiError> {
        let ins = self.inspector_mut(id)?;
        let (mut props, mut src_index, mut at) = (Vec::new(), Vec::new(), BTreeMap::new());
        if let Some(src) = &ins.source {
            let mut p = Property::default();
            for i in 0..src.count().min(MAX_PROPERTIES) {
                src.property(i, &mut p);
                sanitize(&mut p);
                if let std::collections::btree_map::Entry::Vacant(e) = at.entry(p.key) {
                    e.insert(props.len());
                    props.push(p.clone());
                    src_index.push(i);
                }
            }
        }
        ins.folded.retain(|k| at.contains_key(k));
        (ins.props, ins.src_index, ins.at) = (props, src_index, at);
        self.insp_rebuild(id)
    }

    /// The widget editing the shown property `key` (for a group, its header checkbox; for a colour or a vector, the
    /// row holding its inputs): `None` while the property is folded away or not there.
    pub fn inspector_widget(&self, id: WidgetId, key: u64) -> Option<WidgetId> {
        let row = self.inspector(id).ok()?.rows.iter().find(|r| r.key == key)?;
        Some(if row.shape == Shape::Group { row.name } else { row.editor })
    }

    /// The width of the name column in logical pixels (0 to 1e6; 120 at first).
    pub fn set_inspector_name_width(&mut self, id: WidgetId, width: f32) -> Result<(), UiError> {
        self.inspector(id)?;
        check(len_ok(width), "name width from 0 to 1e6")?;
        if let Content::Inspector(tracks) = &mut self.node_mut(id)?.content {
            tracks[0] = Size::Fixed(width);
        }
        self.layout_dirty = true;
        Ok(())
    }

    /// The width of the name column.
    pub fn inspector_name_width(&self, id: WidgetId) -> Option<f32> {
        match self.node(id).ok()?.content {
            Content::Inspector(ref tracks) => match tracks[0] {
                Size::Fixed(w) => Some(w),
                _ => None,
            },
            _ => None,
        }
    }

    /// Expand or collapse the group `key` (groups start expanded); no event is queued. The rows under a collapsed
    /// group are not built.
    pub fn set_inspector_expanded(&mut self, id: WidgetId, key: u64, expanded: bool) -> Result<(), UiError> {
        check(self.inspector_expanded(id, key).is_some(), "no group with that key")?;
        self.insp_fold(id, key, expanded, false);
        Ok(())
    }

    /// Whether the group `key` is expanded (`None` if there is no such group).
    pub fn inspector_expanded(&self, id: WidgetId, key: u64) -> Option<bool> {
        let ins = self.inspector(id).ok()?;
        let p = &ins.props[*ins.at.get(&key)?];
        (p.value == PropValue::Group).then(|| !ins.folded.contains(&key))
    }

    // ---- building ----

    /// A new widget at the end of `parent`'s children, past the guards that keep users out of inspectors.
    fn insp_attach(&mut self, parent: WidgetId, content: Content) -> Result<WidgetId, UiError> {
        let w = self.new_node(parent, content)?;
        self.node_mut(parent)?.children.push(w);
        Ok(w)
    }

    fn insp_input(&mut self, parent: WidgetId, fit_scale: f32) -> Result<WidgetId, UiError> {
        let w = self.insp_attach(parent, Content::Text(Box::new(TextEditor::new(false, ""))))?;
        self.node_mut(w)?.fit_scale = fit_scale;
        Ok(w)
    }

    /// Build the shown rows from the properties as read, reusing the widgets of rows that stay.
    fn insp_rebuild(&mut self, id: WidgetId) -> Result<(), UiError> {
        let mut ins = self.inspectors.remove(&id).ok_or(UiError::WrongKind)?;
        let mut visible = Vec::new();
        let mut hide: Option<u8> = None;
        for (i, p) in ins.props.iter().enumerate() {
            match hide {
                Some(d) if p.depth > d => continue,
                _ => hide = None,
            }
            visible.push(i);
            if p.value == PropValue::Group && ins.folded.contains(&p.key) {
                hide = Some(p.depth);
            }
        }
        let mut old: BTreeMap<u64, Row> = std::mem::take(&mut ins.rows).into_iter().map(|r| (r.key, r)).collect();
        let mut children = Vec::with_capacity(visible.len() * 2);
        let mut result = Ok(());
        for i in visible {
            let p = ins.props[i].clone();
            let sh = shape(&p.value);
            let mut row = match old.remove(&p.key) {
                Some(r) if r.shape == sh => r,
                other => {
                    if let Some(r) = other {
                        self.insp_drop(&r);
                    }
                    match self.insp_new_row(id, p.key, sh) {
                        Ok(r) => r,
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                }
            };
            self.insp_show(&row, &p, !ins.folded.contains(&p.key), false);
            row.shown = Some(p.value);
            children.extend([row.name, row.editor]);
            ins.rows.push(row);
        }
        for r in old.into_values() {
            self.insp_drop(&r);
        }
        self.inspectors.insert(id, ins);
        // Rows can be rebuilt in the middle of input handling (a group folded by a click): keep the hit order live.
        let nodes = &self.nodes;
        self.order.retain(|w| nodes.get(w.0 as usize - 1).is_some_and(|n| n.is_some()));
        self.node_mut(id)?.children = children;
        self.layout_dirty = true;
        result
    }

    fn insp_drop(&mut self, r: &Row) {
        let _ = self.remove_raw(r.name);
        let _ = self.remove_raw(r.editor);
    }

    fn insp_new_row(&mut self, id: WidgetId, key: u64, sh: Shape) -> Result<Row, UiError> {
        let name = match sh {
            Shape::Group => Content::Checkbox(String::new(), true),
            _ => Content::Label(String::new()),
        };
        let name = self.insp_attach(id, name)?;
        let (editor, inputs) = match sh {
            Shape::Group => (self.insp_attach(id, Content::Label(String::new()))?, Vec::new()),
            Shape::Bool => self.insp_single(id, Content::Checkbox(String::new(), false))?,
            Shape::Slider => {
                let s = SliderState { min: 0.0, max: 0.0, value: 0.0, step: None };
                self.insp_single(id, Content::Slider(s))?
            }
            Shape::Number | Shape::Text => {
                let w = self.insp_input(id, 1.0)?;
                (w, vec![w])
            }
            Shape::Choice => self.insp_single(id, Content::Button(String::new()))?,
            Shape::Color => {
                let row = self.insp_attach(id, Content::Row)?;
                let swatch = self.insp_attach(row, Content::Label(String::new()))?;
                self.set_size(swatch, Size::Fixed(SWATCH), Size::Fill(1.0))?;
                let input = self.insp_input(row, 1.0)?;
                (row, vec![swatch, input])
            }
            Shape::Vector(n) => {
                let row = self.insp_attach(id, Content::Row)?;
                let mut inputs = Vec::new();
                for _ in 0..n {
                    inputs.push(self.insp_input(row, 1.0 / n as f32)?);
                }
                (row, inputs)
            }
        };
        if matches!(sh, Shape::Color | Shape::Vector(_)) {
            self.node_mut(editor)?.props.gap = GAP;
            for &w in &inputs[usize::from(sh == Shape::Color)..] {
                self.set_size(w, Size::Fill(1.0), Size::Fit)?;
            }
        }
        if sh != Shape::Bool {
            self.set_size(editor, Size::Fill(1.0), Size::Fit)?;
        }
        Ok(Row { key, shape: sh, shown: None, name, editor, inputs })
    }

    fn insp_single(&mut self, id: WidgetId, content: Content) -> Result<(WidgetId, Vec<WidgetId>), UiError> {
        let w = self.insp_attach(id, content)?;
        Ok((w, vec![w]))
    }

    /// Show a property on its row: the name, indent and enabled state always, the value when it changed (or
    /// `force`).
    fn insp_show(&mut self, row: &Row, p: &Property, open: bool, force: bool) {
        let base = if row.shape == Shape::Group { self.theme.checkbox.padding } else { self.theme.label.padding };
        let indent = f32::from(p.depth) * self.theme.tree_indent;
        // Names as far down as a text input's text, so they line up with their editors.
        let input = self.theme.text_input.padding;
        let (top, bottom) = (base.top.max(input.top), base.bottom.max(input.bottom));
        let _ = self.set_padding(row.name, Some(Edges { left: base.left + indent, top, bottom, ..base }));
        let _ = self.set_text(row.name, &p.name);
        if row.shape == Shape::Group {
            let _ = self.set_checked(row.name, open);
        }
        if force || row.shown.as_ref() != Some(&p.value) {
            self.insp_write(row, &p.value);
        }
        for &w in &row.inputs {
            let _ = self.set_enabled(w, !p.read_only);
        }
    }

    fn insp_write(&mut self, row: &Row, v: &PropValue) {
        let first = row.inputs.first().copied().unwrap_or(row.editor);
        match v {
            PropValue::Group => {}
            PropValue::Bool(b) => {
                let _ = self.set_checked(first, *b);
            }
            PropValue::Number { value, min, max, step } if row.shape == Shape::Slider => {
                if let Ok(Content::Slider(s)) = self.node_mut(first).map(|n| &mut n.content) {
                    (s.min, s.max, s.step) = (*min, *max, (*step > 0.0).then_some(*step));
                    s.value = s.snap(*value);
                }
                self.draw_dirty = true;
            }
            PropValue::Number { value, .. } => {
                let _ = self.set_text(first, &fmt_num(*value));
            }
            PropValue::Text(t) => {
                let _ = self.set_text(first, t);
            }
            PropValue::Choice { index, options } => {
                let _ = self.set_text(first, options.get(*index).map_or("", |s| s.as_str()));
            }
            PropValue::Color(c) => self.insp_write_color(row, *c),
            PropValue::Vector { values, .. } => {
                for (&w, &v) in row.inputs.iter().zip(values) {
                    let _ = self.set_text(w, &fmt_num(v));
                }
            }
        }
    }

    fn insp_write_color(&mut self, row: &Row, c: Color) {
        let (Some(&swatch), Some(&input)) = (row.inputs.first(), row.inputs.get(1)) else { return };
        let mut style = self.theme.label;
        let border = self.theme.text_input.normal.border;
        for s in [&mut style.normal, &mut style.hovered, &mut style.pressed, &mut style.disabled] {
            (s.background, s.border) = (c, border);
        }
        style.border_width = 1.0;
        let _ = self.set_style(swatch, Some(style));
        let _ = self.set_text(input, &fmt_color(c));
    }

    // ---- edits ----

    /// The inspector, key and part of a widget in an inspector's row.
    fn insp_owner(&self, w: WidgetId) -> Option<(WidgetId, u64, Part)> {
        let input = |ins: &Inspector, at: WidgetId| {
            ins.rows.iter().find_map(|r| r.inputs.iter().position(|&i| i == w).map(|i| (at, r.key, Part::Input(i))))
        };
        let p1 = self.parent(w)?;
        if let Some(ins) = self.inspectors.get(&p1) {
            return match ins.rows.iter().find(|r| r.name == w) {
                Some(r) => Some((p1, r.key, Part::Name)),
                None => input(ins, p1),
            };
        }
        let p2 = self.parent(p1)?;
        input(self.inspectors.get(&p2)?, p2)
    }

    fn insp_shape(&self, insp: WidgetId, key: u64) -> Option<Shape> {
        self.inspectors.get(&insp)?.rows.iter().find(|r| r.key == key).map(|r| r.shape)
    }

    fn insp_value(&self, insp: WidgetId, key: u64) -> Option<PropValue> {
        let ins = self.inspectors.get(&insp)?;
        Some(ins.props[*ins.at.get(&key)?].value.clone())
    }

    /// Whether a widget is an inspector group's header (drawn with an expander box).
    pub(super) fn insp_is_header(&self, w: WidgetId) -> bool {
        let ins = self.parent(w).and_then(|p| self.inspectors.get(&p));
        ins.is_some_and(|i| i.rows.iter().any(|r| r.name == w && r.shape == Shape::Group))
    }

    /// Handle an event from a widget in an inspector's row (instead of queueing it). Whether it was one.
    pub(super) fn insp_event(&mut self, e: UiEvent) -> bool {
        let Some((insp, key, part)) = self.insp_owner(e.widget) else { return false };
        let Some(sh) = self.insp_shape(insp, key) else { return false };
        match e.kind {
            UiEventKind::Changed => self.insp_changed(insp, key, sh, part, e.widget),
            UiEventKind::Submitted => self.insp_commit_text(insp, key, part, e.widget),
            UiEventKind::Clicked => self.insp_cycle(insp, key, true),
            _ => return false,
        }
        true
    }

    fn insp_changed(&mut self, insp: WidgetId, key: u64, sh: Shape, part: Part, w: WidgetId) {
        match (sh, part) {
            (Shape::Group, Part::Name) => {
                let open = self.checked(w).unwrap_or(true);
                self.insp_fold(insp, key, open, true);
            }
            (Shape::Bool, _) => {
                let b = self.checked(w).unwrap_or(false);
                self.insp_commit(insp, key, PropValue::Bool(b));
            }
            (Shape::Slider, _) => self.insp_commit_slider(insp, key, w),
            // Typing in a text input: committed on Enter or when it loses focus.
            _ => {}
        }
    }

    fn insp_commit_slider(&mut self, insp: WidgetId, key: u64, w: WidgetId) {
        let (Some(value), Some(PropValue::Number { min, max, step, .. })) = (self.value(w), self.insp_value(insp, key))
        else {
            return;
        };
        self.insp_commit(insp, key, PropValue::Number { value, min, max, step });
    }

    /// Commit a text input's text (bad text goes back to the value).
    fn insp_commit_text(&mut self, insp: WidgetId, key: u64, part: Part, w: WidgetId) {
        let (Some(text), Some(cur)) = (self.text(w).map(str::to_string), self.insp_value(insp, key)) else { return };
        let new = match (cur, part) {
            (PropValue::Text(_), _) => Some(PropValue::Text(text)),
            (PropValue::Number { min, max, step, .. }, _) => {
                parse_num(&text).map(|v| PropValue::Number { value: fix(v, min, max, step), min, max, step })
            }
            (PropValue::Color(_), _) => parse_color(&text).map(PropValue::Color),
            (PropValue::Vector { mut values, len, min, max, step }, Part::Input(i)) => parse_num(&text).map(|v| {
                values[i] = fix(v, min, max, step);
                PropValue::Vector { values, len, min, max, step }
            }),
            _ => None,
        };
        match new {
            Some(v) => self.insp_commit(insp, key, v),
            None => self.insp_resync(insp, key),
        }
    }

    /// Pick the next (or previous) option of a choice.
    fn insp_cycle(&mut self, insp: WidgetId, key: u64, next: bool) {
        let Some(PropValue::Choice { index, options }) = self.insp_value(insp, key) else { return };
        let n = options.len();
        if n > 0 {
            let index = if next { (index + 1) % n } else { (index + n - 1) % n };
            self.insp_commit(insp, key, PropValue::Choice { index, options });
        }
    }

    /// Hand a user's edit to the source, queue `Edited` if it took it, and show the property as read again.
    fn insp_commit(&mut self, insp: WidgetId, key: u64, value: PropValue) {
        let Some(cur) = self.insp_value(insp, key) else { return };
        if cur == value {
            self.insp_resync(insp, key);
            return;
        }
        let source = self.inspectors.get_mut(&insp).and_then(|i| i.source.as_mut());
        let ok = source.is_some_and(|s| s.set(key, &value));
        self.insp_reread(insp, key);
        if ok {
            self.push_event(UiEvent { widget: insp, kind: UiEventKind::Edited { key } });
        }
    }

    /// Read one property again (all of them if it moved or changed its kind of editor, depth or key).
    fn insp_reread(&mut self, insp: WidgetId, key: u64) {
        let Some(ins) = self.inspectors.get_mut(&insp) else { return };
        let Some(&i) = ins.at.get(&key) else { return };
        let mut p = ins.props[i].clone();
        let fresh = match &ins.source {
            Some(s) if ins.src_index[i] < s.count() => {
                s.property(ins.src_index[i], &mut p);
                sanitize(&mut p);
                true
            }
            _ => false,
        };
        let old = &ins.props[i];
        if !fresh || p.key != key || p.depth != old.depth || shape(&p.value) != shape(&old.value) {
            let _ = self.inspector_refresh(insp);
            return;
        }
        ins.props[i] = p;
        self.insp_resync(insp, key);
    }

    /// Show a property's value on its row again, over whatever the user typed.
    fn insp_resync(&mut self, insp: WidgetId, key: u64) {
        let Some(ins) = self.inspectors.get(&insp) else { return };
        let (Some(&i), Some(r)) = (ins.at.get(&key), ins.rows.iter().position(|r| r.key == key)) else { return };
        let (p, row, open) = (ins.props[i].clone(), ins.rows[r].clone(), !ins.folded.contains(&key));
        self.insp_show(&row, &p, open, true);
        if let Some(ins) = self.inspectors.get_mut(&insp) {
            ins.rows[r].shown = Some(p.value);
        }
    }

    /// Expand or collapse a group, queueing `Expanded` / `Collapsed` for the user's changes.
    fn insp_fold(&mut self, insp: WidgetId, key: u64, open: bool, user: bool) {
        let Some(ins) = self.inspectors.get_mut(&insp) else { return };
        let changed = if open { ins.folded.remove(&key) } else { ins.folded.insert(key) };
        let _ = self.insp_rebuild(insp);
        if changed && user {
            let kind = if open { UiEventKind::Expanded { key } } else { UiEventKind::Collapsed { key } };
            self.push_event(UiEvent { widget: insp, kind });
        }
    }

    /// Left or Right on a focused choice (the option before or after) or group header (collapse or expand).
    /// Whether it was one.
    pub(super) fn insp_arrow(&mut self, f: WidgetId, right: bool) -> bool {
        let Some((insp, key, part)) = self.insp_owner(f) else { return false };
        match (self.insp_shape(insp, key), part) {
            (Some(Shape::Choice), Part::Input(_)) => {
                self.insp_cycle(insp, key, right);
                true
            }
            (Some(Shape::Group), Part::Name) => {
                self.insp_fold(insp, key, right, true);
                true
            }
            _ => false,
        }
    }

    /// Commit the text of an inspector's text input that lost focus, and note the one that has it now.
    pub(super) fn insp_focus_check(&mut self) {
        if self.insp_focus == self.focus {
            return;
        }
        if let Some((w, (insp, key, part))) = self.insp_focus.take().and_then(|w| Some((w, self.insp_owner(w)?))) {
            self.insp_commit_text(insp, key, part, w);
        }
        let text = |ui: &Ui, f: WidgetId| ui.kind(f) == Some(WidgetKind::TextInput) && ui.insp_owner(f).is_some();
        self.insp_focus = self.focus.filter(|&f| text(self, f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_cleaned_up() {
        assert_eq!(bounds(f32::NAN, f32::NEG_INFINITY), (f32::NEG_INFINITY, f32::INFINITY));
        assert_eq!(bounds(5.0, 1.0), (5.0, 5.0));
        assert_eq!(fix(0.25, 0.0, 1.0, 0.5), 0.5); // exactly between goes up
        assert_eq!(fix(0.99, 0.0, 1.0, 0.75), 0.75);
        assert_eq!(fix(f32::NAN, 2.0, 3.0, 0.0), 2.0);
        assert_eq!(fix(-0.0, f32::NEG_INFINITY, f32::INFINITY, 0.0).to_bits(), 0);
        assert_eq!(fix(7.0, f32::NEG_INFINITY, f32::INFINITY, 2.0), 8.0);
        let mut p = Property::new(1, "c", PropValue::Choice { index: 9, options: vec!["a".into()] });
        sanitize(&mut p);
        assert_eq!(p.value, PropValue::choice(0, &["a"]));
        let mut v =
            Property::new(1, "v", PropValue::Vector { values: [9.0; 4], len: 7, min: 0.0, max: 1.0, step: -1.0 });
        sanitize(&mut v);
        assert_eq!(v.value, PropValue::Vector { values: [1.0; 4], len: 4, min: 0.0, max: 1.0, step: 0.0 });
    }

    #[test]
    fn colours_and_numbers_parse() {
        assert_eq!(parse_color("#ff8000"), Some(Color::new(255, 128, 0, 255)));
        assert_eq!(parse_color(" 01020304 "), Some(Color::new(1, 2, 3, 4)));
        assert_eq!(parse_color("#+f0000"), None);
        assert_eq!(parse_color("#ff80"), None);
        assert_eq!(parse_color("#éééé"), None);
        assert_eq!(fmt_color(Color::new(1, 2, 255, 16)), "#0102ff10");
        assert_eq!(parse_num(" 1.5 "), Some(1.5));
        assert_eq!(parse_num("inf"), None);
        assert_eq!(parse_num("x"), None);
        assert_eq!(fmt_num(0.1), "0.1");
        assert_eq!(fmt_num(3.0), "3");
    }
}
