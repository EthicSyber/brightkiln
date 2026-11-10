//! Docking: a dock ([`Ui::add_dock`]) arranges named panels in a tree of splits and tabs that it manages, with
//! floating windows over it. This file has the dock's calls, its tree edits (always followed by normalizing),
//! dragging with drop targets, and the layout text format. Layout is in `layout.rs` and drawing in `draw.rs`.

use super::panels::{Drag, Orientation, PartKind, SplitState, TabsState};
use super::theme_text::{num, parse_num};
use super::{check, Content, Node, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, MAX_LEN};
use std::fmt;
use std::path::Path;

const HEADER: &str = "brightkiln dock 1";
const NAME_RULE: &str = "dock panel names are 1 to 64 letters, digits, '_', '-' or '.'";
const RECT_RULE: &str = "a floating window's x and y within 1e6, width and height from 0 to 1e6";
const NOT_OURS: &str = "the target is not a stack, split or floating window of this dock";

// The edges a floating window's resize part moves.
const LEFT: u8 = 1;
const TOP: u8 = 2;
const RIGHT: u8 = 4;
const BOTTOM: u8 = 8;

#[derive(Clone, Debug, Default)]
pub(super) struct DockState {
    /// Panels by name, in the order they were added (removed ones are dropped when the dock is normalized).
    pub panels: Vec<(String, WidgetId)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FloatState {
    /// Logical x, y, width and height, relative to the dock's content box, as set (layout keeps it inside the dock).
    pub rect: [f32; 4],
}

/// A side, for [`DockTarget::Split`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    /// The left side.
    Left,
    /// The right side.
    Right,
    /// The top side.
    Top,
    /// The bottom side.
    Bottom,
}

impl DockSide {
    fn orientation(self) -> Orientation {
        match self {
            DockSide::Left | DockSide::Right => Orientation::Horizontal,
            DockSide::Top | DockSide::Bottom => Orientation::Vertical,
        }
    }

    fn before(self) -> bool {
        matches!(self, DockSide::Left | DockSide::Top)
    }
}

/// Where [`Ui::dock_move`] puts a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockTarget {
    /// Into a stack (tabs of the dock) as a page, at `index` among its pages (an index past the end appends). The
    /// panel becomes the stack's selected page.
    Tab {
        /// The stack.
        stack: WidgetId,
        /// The page index.
        index: usize,
    },
    /// Into a new stack beside `node`, which is a stack or split of the dock (the new stack takes half of its
    /// space), a floating window (beside its whole tree, half each) or the dock itself (along that edge of the
    /// main tree, taking a quarter of the dock).
    Split {
        /// The node it goes beside.
        node: WidgetId,
        /// Which side.
        side: DockSide,
    },
    /// Into a new floating window at (x, y), `w` x `h` logical pixels, relative to the dock's content box. It goes
    /// on top of the other floating windows.
    Float {
        /// x, y, width and height.
        rect: (f32, f32, f32, f32),
    },
}

/// Why a dock layout could not be read or written ([`Ui::set_dock_layout_text`], [`Ui::load_dock_layout`]).
///
/// ```
/// use brightkiln::ui::{DockLayoutError, Ui};
/// let mut ui = Ui::new(200, 100);
/// let dock = ui.add_dock(ui.root()).unwrap();
/// let text = "brightkiln dock 1\nsplit horizontal\n  1 tabs a\n  0 tabs b\n";
/// match ui.set_dock_layout_text(dock, text) {
///     Err(DockLayoutError::Parse { line, message }) => {
///         assert_eq!(line, 4);
///         assert!(message.contains("weight"));
///     }
///     other => panic!("{other:?}"),
/// }
/// assert!(matches!(ui.load_dock_layout(dock, "/no/such/dir/layout.txt"), Err(DockLayoutError::Io(_))));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockLayoutError {
    /// Text that is not a valid layout: the line (from 1) and what is wrong.
    Parse {
        /// The line, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// A file could not be read or written.
    Io(String),
    /// The widget is not a dock (or no widget ids are left).
    Widget(UiError),
}

impl fmt::Display for DockLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DockLayoutError::Parse { line, message } => write!(f, "dock layout line {line}: {message}"),
            DockLayoutError::Io(e) => write!(f, "dock layout file: {e}"),
            DockLayoutError::Widget(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DockLayoutError {}

impl From<UiError> for DockLayoutError {
    fn from(e: UiError) -> Self {
        DockLayoutError::Widget(e)
    }
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

fn rect_ok(r: (f32, f32, f32, f32)) -> bool {
    r.0.abs() <= MAX_LEN && r.1.abs() <= MAX_LEN && (0.0..=MAX_LEN).contains(&r.2) && (0.0..=MAX_LEN).contains(&r.3)
}

/// Whether the logical point `p` is inside the logical rectangle `r` (x0, y0, x1, y1).
pub(super) fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] < r[2] && p[1] >= r[1] && p[1] < r[3]
}

/// The `frac` of `r` along a side.
fn side_part(r: [f32; 4], side: DockSide, frac: f32) -> [f32; 4] {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    match side {
        DockSide::Left => [r[0], r[1], r[0] + w * frac, r[3]],
        DockSide::Right => [r[2] - w * frac, r[1], r[2], r[3]],
        DockSide::Top => [r[0], r[1], r[2], r[1] + h * frac],
        DockSide::Bottom => [r[0], r[3] - h * frac, r[2], r[3]],
    }
}

/// A floating window's resize parts for its logical rectangle `r` and border `b`: edges, then corners (later parts
/// win where they overlap).
pub(super) fn float_edges(r: [f32; 4], b: f32) -> Vec<([f32; 4], u8)> {
    let c = 2.0 * b;
    vec![
        ([r[0], r[1], r[0] + b, r[3]], LEFT),
        ([r[0], r[1], r[2], r[1] + b], TOP),
        ([r[2] - b, r[1], r[2], r[3]], RIGHT),
        ([r[0], r[3] - b, r[2], r[3]], BOTTOM),
        ([r[0], r[1], r[0] + c, r[1] + c], LEFT | TOP),
        ([r[2] - c, r[1], r[2], r[1] + c], RIGHT | TOP),
        ([r[0], r[3] - c, r[0] + c, r[3]], LEFT | BOTTOM),
        ([r[2] - c, r[3] - c, r[2], r[3]], RIGHT | BOTTOM),
    ]
}

impl Ui {
    // ---- making and finding

    /// Add a dock: a place for named panels ([`Ui::add_dock_panel`]) that the user arranges by dragging their tab
    /// headers. The dock manages a tree of splits and tabs (stacks of panels) that fills it, plus floating windows
    /// over that tree ([`WidgetKind::Float`], each with its own tree). Drag a header out of its strip (by the
    /// theme's `dock_tear`) to move its panel: drop targets show around the stack under the pointer (join it, or
    /// split it on a side) and along the dock's edges (a quarter of the dock), the preview shows where the panel
    /// will go, and dropping anywhere else floats the panel there (as big as its stack, up to half the dock). Drag
    /// a floating window by its title bar to move it (onto a drop target to dock its whole tree), by its edges to
    /// resize it; a press raises it. Escape cancels a drag. Each change the user makes queues
    /// [`UiEventKind::Docked`] for the dock. The arrangement is saved and restored as text by panel name
    /// ([`Ui::dock_layout_text`], [`Ui::set_dock_layout_text`]).
    ///
    /// The dock's splits, stacks and floating windows are its own: adding children to them, or to the dock, is
    /// [`UiError::Dock`]; change them with [`Ui::dock_move`] and the layout text (they keep the usual calls, such as
    /// [`Ui::set_pane_weight`] and [`Ui::select_tab`]). After every change the tree is normalized: empty stacks go,
    /// a split left with one pane is replaced by it, a split inside a split of the same orientation is merged into
    /// it, and an empty floating window closes; so stack and split ids come and go, while panel ids stay. Stacks
    /// use the `tabs` and `tab` styles, splits `split`, floating windows `float` (the topmost in its `pressed`
    /// colours; the title bar is filled in the border colour), drop targets and the preview `dock_preview`.
    ///
    /// ```
    /// use brightkiln::ui::{DockSide, DockTarget, Size, Ui, WidgetKind};
    /// let mut ui = Ui::new(600, 400);
    /// let dock = ui.add_dock(ui.root()).unwrap();
    /// ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let scene = ui.add_dock_panel(dock, "scene", "Scene").unwrap();
    /// let props = ui.add_dock_panel(dock, "props", "Properties").unwrap();
    /// ui.add_label(props, "Nothing selected").unwrap();
    /// assert_eq!(ui.parent(scene), ui.parent(props)); // both in one stack
    ///
    /// // Put the properties on the right of the scene.
    /// let stack = ui.parent(scene).unwrap();
    /// ui.dock_move(props, DockTarget::Split { node: stack, side: DockSide::Right }).unwrap();
    /// let root = ui.dock_root(dock).unwrap();
    /// assert_eq!(ui.kind(root), Some(WidgetKind::Split));
    /// ui.layout();
    /// assert!(ui.rect(props).unwrap().x > ui.rect(scene).unwrap().x);
    /// assert!(ui.dock_layout_text(dock).unwrap().contains("split horizontal\n  1 tabs *scene\n  1 tabs *props\n"));
    /// ```
    pub fn add_dock(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        let dock = self.add(parent, Content::Dock(DockState::default()))?;
        match self.dock_node(dock, Content::Tabs(TabsState::default())) {
            Ok(root) => {
                self.node_mut(dock)?.children.push(root);
                Ok(dock)
            }
            Err(e) => {
                self.remove_raw(dock)?;
                Err(e)
            }
        }
    }

    /// A node the dock arranges: filling both ways, its parent set, but not yet among the parent's children.
    fn dock_node(&mut self, parent: WidgetId, content: Content) -> Result<WidgetId, UiError> {
        let id = self.new_node(parent, content)?;
        self.node_mut(id)?.props.size = [Size::Fill(1.0); 2];
        Ok(id)
    }

    fn dock_state(&self, dock: WidgetId) -> Result<&DockState, UiError> {
        match &self.node(dock)?.content {
            Content::Dock(d) => Ok(d),
            _ => Err(UiError::WrongKind),
        }
    }

    /// The dock that arranges a split, tabs or floating window (`None` for anything else, such as tabs a panel
    /// holds).
    pub(super) fn tree_dock(&self, id: WidgetId) -> Option<WidgetId> {
        let mut cur = id;
        let mut steps = 0;
        while matches!(self.kind(cur)?, WidgetKind::Split | WidgetKind::Tabs | WidgetKind::Float) {
            cur = self.parent(cur)?;
            steps += 1;
        }
        (steps > 0 && self.kind(cur) == Some(WidgetKind::Dock)).then_some(cur)
    }

    /// Whether a dock arranges this widget's children (a dock, its floating windows, splits and stacks).
    pub(super) fn arranged_by_dock(&self, id: WidgetId) -> bool {
        matches!(self.kind(id), Some(WidgetKind::Dock | WidgetKind::Float)) || self.tree_dock(id).is_some()
    }

    /// The dock a panel is in (a page of one of its stacks).
    fn panel_dock(&self, id: WidgetId) -> Option<WidgetId> {
        let p = self.parent(id)?;
        if self.kind(p) == Some(WidgetKind::Tabs) {
            self.tree_dock(p)
        } else {
            None
        }
    }

    fn prune_panels(&mut self, dock: WidgetId) {
        let live: Vec<bool> = match self.dock_state(dock) {
            Ok(d) => d.panels.iter().map(|&(_, p)| self.panel_dock(p) == Some(dock)).collect(),
            Err(_) => return,
        };
        if let Ok(Content::Dock(d)) = self.node_mut(dock).map(|n| &mut n.content) {
            let mut keep = live.into_iter();
            d.panels.retain(|_| keep.next().unwrap_or(false));
        }
    }

    /// The first stack of the dock's main tree (its leftmost, topmost one).
    fn first_stack(&self, dock: WidgetId) -> Result<WidgetId, UiError> {
        let mut cur = self.dock_root(dock).ok_or(UiError::WrongKind)?;
        while self.kind(cur) == Some(WidgetKind::Split) {
            cur = *self.children(cur).and_then(|c| c.first()).ok_or(UiError::WrongKind)?;
        }
        Ok(cur)
    }

    /// Add a panel to a dock: a column (filling its stack) that you fill with widgets, shown in the first stack of
    /// the dock's main tree with `title` on its tab header ([`Ui::set_tab_title`] changes it). `name` is what the
    /// layout text stores: unique within the dock, 1 to 64 ASCII letters, digits, `_`, `-` or `.`
    /// ([`UiError::InvalidValue`] otherwise). Remove a panel with [`Ui::remove`].
    pub fn add_dock_panel(&mut self, dock: WidgetId, name: &str, title: &str) -> Result<WidgetId, UiError> {
        self.dock_state(dock)?;
        check(name_ok(name), NAME_RULE)?;
        self.prune_panels(dock);
        check(self.dock_panel(dock, name).is_none(), "a panel of this dock already has that name")?;
        let stack = self.first_stack(dock)?;
        let panel = self.dock_node(stack, Content::Column)?;
        let n = self.node_mut(stack)?;
        n.children.push(panel);
        if let Content::Tabs(t) = &mut n.content {
            t.selected.get_or_insert(panel);
        }
        self.node_mut(panel)?.title = title.to_string();
        if let Ok(Content::Dock(d)) = self.node_mut(dock).map(|n| &mut n.content) {
            d.panels.push((name.to_string(), panel));
        }
        Ok(panel)
    }

    /// The dock's panel with this name.
    pub fn dock_panel(&self, dock: WidgetId, name: &str) -> Option<WidgetId> {
        let d = self.dock_state(dock).ok()?;
        d.panels.iter().find(|(n, p)| n == name && self.panel_dock(*p) == Some(dock)).map(|&(_, p)| p)
    }

    /// A dock panel's name.
    pub fn dock_panel_name(&self, panel: WidgetId) -> Option<&str> {
        let dock = self.panel_dock(panel)?;
        let d = self.dock_state(dock).ok()?;
        d.panels.iter().find(|&&(_, p)| p == panel).map(|(n, _)| n.as_str())
    }

    /// A dock's panels, in the order they were added.
    pub fn dock_panels(&self, dock: WidgetId) -> Vec<WidgetId> {
        let Ok(d) = self.dock_state(dock) else { return Vec::new() };
        d.panels.iter().map(|&(_, p)| p).filter(|&p| self.panel_dock(p) == Some(dock)).collect()
    }

    /// The root of a dock's main tree: a split or a stack (tabs). It changes as the tree does.
    pub fn dock_root(&self, dock: WidgetId) -> Option<WidgetId> {
        self.dock_state(dock).ok()?;
        self.children(dock)?.first().copied()
    }

    /// A dock's floating windows, bottom to top.
    pub fn dock_floats(&self, dock: WidgetId) -> Vec<WidgetId> {
        if self.dock_state(dock).is_err() {
            return Vec::new();
        }
        self.children(dock).unwrap_or(&[]).iter().skip(1).copied().collect()
    }

    /// The dock that holds a panel, stack, split or floating window.
    pub fn dock_of(&self, id: WidgetId) -> Option<WidgetId> {
        self.tree_dock(id).or_else(|| self.panel_dock(id))
    }

    /// Put a floating window on top of the others in its dock. Queues nothing.
    pub fn raise_float(&mut self, float: WidgetId) -> Result<(), UiError> {
        match self.node(float)?.content {
            Content::Float(_) => {
                self.raise(float);
                Ok(())
            }
            _ => Err(UiError::WrongKind),
        }
    }

    /// Raise a floating window; whether it moved.
    fn raise(&mut self, float: WidgetId) -> bool {
        let Some(dock) = self.parent(float) else { return false };
        let Ok(n) = self.node_mut(dock) else { return false };
        if n.children.last() == Some(&float) {
            return false;
        }
        n.children.retain(|&c| c != float);
        n.children.push(float);
        self.layout_dirty = true;
        true
    }

    /// Raise the floating windows around a pressed widget; queue `Docked` for each that moved.
    pub(super) fn raise_around(&mut self, hit: Option<WidgetId>) {
        let Some(h) = hit else { return };
        let floats: Vec<WidgetId> = self.up_from(h).filter(|&w| self.kind(w) == Some(WidgetKind::Float)).collect();
        for f in floats.into_iter().rev() {
            if self.raise(f) {
                if let Some(dock) = self.parent(f) {
                    self.push_event(UiEvent { widget: dock, kind: UiEventKind::Docked });
                }
            }
        }
    }

    /// Whether a floating window is the topmost of its dock.
    pub(super) fn is_top_float(&self, id: WidgetId) -> bool {
        self.kind(id) == Some(WidgetKind::Float)
            && self.parent(id).and_then(|d| self.children(d)).and_then(|c| c.last()) == Some(&id)
    }

    /// Set a floating window's place and size: (x, y, width, height) in logical pixels, relative to its dock's
    /// content box. Layout keeps it inside the dock and no smaller than its content's minimum size.
    pub fn set_float_rect(&mut self, float: WidgetId, rect: (f32, f32, f32, f32)) -> Result<(), UiError> {
        if !matches!(self.node(float)?.content, Content::Float(_)) {
            return Err(UiError::WrongKind);
        }
        check(rect_ok(rect), RECT_RULE)?;
        self.set_float_state(float, [rect.0, rect.1, rect.2, rect.3]);
        Ok(())
    }

    /// A floating window's place and size as set (see [`Ui::set_float_rect`]).
    pub fn float_rect(&self, float: WidgetId) -> Option<(f32, f32, f32, f32)> {
        self.float_state(float).map(|r| (r[0], r[1], r[2], r[3]))
    }

    fn float_state(&self, float: WidgetId) -> Option<[f32; 4]> {
        match &self.node(float).ok()?.content {
            Content::Float(f) => Some(f.rect),
            _ => None,
        }
    }

    fn set_float_state(&mut self, float: WidgetId, r: [f32; 4]) {
        let r = [
            r[0].clamp(-MAX_LEN, MAX_LEN),
            r[1].clamp(-MAX_LEN, MAX_LEN),
            r[2].clamp(0.0, MAX_LEN),
            r[3].clamp(0.0, MAX_LEN),
        ];
        if let Ok(Content::Float(f)) = self.node_mut(float).map(|n| &mut n.content) {
            f.rect = r;
            self.layout_dirty = true;
        }
    }

    /// The panels of a floating window, in tree order.
    fn float_panels(&self, float: WidgetId) -> Vec<WidgetId> {
        let mut out = Vec::new();
        let mut stack: Vec<WidgetId> = self.children(float).unwrap_or(&[]).to_vec();
        while let Some(w) = stack.pop() {
            match self.kind(w) {
                Some(WidgetKind::Split) => stack.extend(self.children(w).unwrap_or(&[]).iter().rev()),
                Some(WidgetKind::Tabs) => out.extend_from_slice(self.children(w).unwrap_or(&[])),
                _ => {}
            }
        }
        out
    }

    /// The first stack of a floating window's tree.
    fn float_stack(&self, float: WidgetId) -> Option<WidgetId> {
        let mut cur = *self.children(float)?.first()?;
        while self.kind(cur) == Some(WidgetKind::Split) {
            cur = *self.children(cur)?.first()?;
        }
        Some(cur)
    }

    /// The title a floating window shows: its first stack's selected panel's.
    pub(super) fn float_title_text(&self, float: WidgetId) -> String {
        self.float_stack(float)
            .and_then(|s| self.selected_tab(s))
            .and_then(|p| self.tab_title(p))
            .unwrap_or("")
            .to_string()
    }

    /// The height of a floating window's title bar (logical), in the font of `id`.
    pub(super) fn float_title_h(&mut self, id: WidgetId) -> f32 {
        let font = self.node(id).map_or(0, |n| n.font.0 as usize - 1);
        let (st, s) = (self.theme.float, self.scale);
        let (_, h) = self.fonts[font].measure("", st.text_px * s);
        h as f32 / s + st.padding.top + st.padding.bottom
    }

    /// The dock's content box (logical x0, y0, x1, y1) as of the last layout.
    fn dock_box(&self, dock: WidgetId) -> [f32; 4] {
        let Ok(n) = self.node(dock) else { return [0.0; 4] };
        let pad = super::layout::padding(self, n);
        let r = n.lrect;
        [
            r[0] + pad.left,
            r[1] + pad.top,
            (r[2] - pad.right).max(r[0] + pad.left),
            (r[3] - pad.bottom).max(r[1] + pad.top),
        ]
    }

    fn lrect(&self, id: WidgetId) -> [f32; 4] {
        self.node(id).map_or([0.0; 4], |n| n.lrect)
    }

    // ---- moving panels

    /// Move a dock panel to a stack, beside a stack, split, floating window or the dock's edge, or into a new
    /// floating window ([`DockTarget`]), then normalize the dock's tree (see [`Ui::add_dock`]). The target must
    /// belong to the panel's dock ([`UiError::Dock`] otherwise). Queues nothing.
    pub fn dock_move(&mut self, panel: WidgetId, target: DockTarget) -> Result<(), UiError> {
        self.node(panel)?;
        let dock = self.panel_dock(panel).ok_or(UiError::Dock("not a panel of a dock"))?;
        self.place(dock, panel, target)
    }

    fn target_ok(&self, dock: WidgetId, piece: WidgetId, target: DockTarget) -> Result<(), UiError> {
        let ours = |w: WidgetId| {
            matches!(self.kind(w), Some(WidgetKind::Split | WidgetKind::Tabs)) && self.tree_dock(w) == Some(dock)
        };
        let in_piece = |w: WidgetId| self.up_from(w).any(|a| a == piece);
        let ok = match target {
            DockTarget::Tab { stack, .. } => self.kind(stack) == Some(WidgetKind::Tabs) && ours(stack),
            DockTarget::Split { node, .. } => {
                node == dock
                    || (self.kind(node) == Some(WidgetKind::Float) && self.parent(node) == Some(dock))
                    || ours(node)
            }
            DockTarget::Float { rect } => return check(rect_ok(rect), RECT_RULE),
        };
        let node = match target {
            DockTarget::Tab { stack, .. } => stack,
            DockTarget::Split { node, .. } => node,
            DockTarget::Float { .. } => dock,
        };
        if ok && !in_piece(node) {
            Ok(())
        } else {
            Err(UiError::Dock(NOT_OURS))
        }
    }

    /// Take a widget out of its parent's children (it keeps its parent link until it is put somewhere).
    fn detach(&mut self, id: WidgetId) {
        if let Some(p) = self.parent(id) {
            if let Ok(n) = self.node_mut(p) {
                n.children.retain(|&c| c != id);
            }
        }
    }

    fn set_parent(&mut self, id: WidgetId, parent: WidgetId) {
        if let Ok(n) = self.node_mut(id) {
            n.parent = Some(parent);
        }
    }

    /// Move a panel or a floating window's whole tree (`piece`) to a target, then normalize.
    fn place(&mut self, dock: WidgetId, piece: WidgetId, target: DockTarget) -> Result<(), UiError> {
        self.target_ok(dock, piece, target)?;
        let float_piece = self.kind(piece) == Some(WidgetKind::Float);
        match target {
            DockTarget::Tab { stack, index } => {
                let panels = if float_piece { self.float_panels(piece) } else { vec![piece] };
                let pick =
                    if float_piece { self.float_stack(piece).and_then(|s| self.selected_tab(s)) } else { Some(piece) };
                for &p in &panels {
                    self.detach(p);
                    self.set_parent(p, stack);
                }
                let n = self.node_mut(stack)?;
                let at = index.min(n.children.len());
                n.children.splice(at..at, panels.iter().copied());
                if let (Content::Tabs(t), Some(pick)) = (&mut n.content, pick) {
                    t.selected = Some(pick);
                }
                if float_piece {
                    self.remove_raw(piece)?;
                }
            }
            DockTarget::Split { node, side } => {
                let pane = if float_piece {
                    *self.children(piece).and_then(|c| c.first()).ok_or(UiError::Dock(NOT_OURS))?
                } else {
                    let selected = Some(piece);
                    self.dock_node(dock, Content::Tabs(TabsState { selected, ..TabsState::default() }))?
                };
                if let Err(e) = self.insert_beside(dock, node, side, pane) {
                    if !float_piece {
                        self.remove_raw(pane).ok();
                    }
                    return Err(e);
                }
                if float_piece {
                    self.node_mut(piece)?.children.clear();
                    self.remove_raw(piece)?;
                } else {
                    self.detach(piece);
                    self.node_mut(pane)?.children.push(piece);
                    self.set_parent(piece, pane);
                }
            }
            DockTarget::Float { rect } => {
                let r = [rect.0, rect.1, rect.2, rect.3];
                if float_piece {
                    self.set_float_state(piece, r);
                    self.raise(piece);
                } else {
                    let f = self.dock_node(dock, Content::Float(FloatState { rect: r }))?;
                    let selected = Some(piece);
                    let t = match self.dock_node(f, Content::Tabs(TabsState { selected, ..TabsState::default() })) {
                        Ok(t) => t,
                        Err(e) => {
                            self.remove_raw(f).ok();
                            return Err(e);
                        }
                    };
                    self.detach(piece);
                    self.set_parent(piece, t);
                    self.node_mut(t)?.children.push(piece);
                    self.node_mut(f)?.children.push(t);
                    self.node_mut(dock)?.children.push(f);
                }
            }
        }
        self.dock_normalize(dock);
        Ok(())
    }

    /// Put `pane` (a stack or split not among any children) beside `node` on `side`: in its split if that runs the
    /// same way (taking half of `node`'s share), else in a new split in `node`'s place.
    fn insert_beside(&mut self, dock: WidgetId, node: WidgetId, side: DockSide, pane: WidgetId) -> Result<(), UiError> {
        let (target, quarter) = if node == dock {
            (self.dock_root(dock).ok_or(UiError::Dock(NOT_OURS))?, true)
        } else if self.kind(node) == Some(WidgetKind::Float) {
            (*self.children(node).and_then(|c| c.first()).ok_or(UiError::Dock(NOT_OURS))?, false)
        } else {
            (node, false)
        };
        let parent = self.parent(target).ok_or(UiError::Dock(NOT_OURS))?;
        let dir = side.orientation();
        let same = !quarter && matches!(&self.node(parent)?.content, Content::Split(s) if s.dir == dir);
        let w = self.node(target)?.weight;
        if same {
            let half = (w * 0.5).max(1e-6);
            self.node_mut(target)?.weight = half;
            let p = self.node_mut(parent)?;
            let i = p.children.iter().position(|&c| c == target).unwrap_or(0);
            p.children.insert(if side.before() { i } else { i + 1 }, pane);
            let pn = self.node_mut(pane)?;
            pn.weight = half;
            pn.parent = Some(parent);
        } else {
            let state = SplitState { dir, active: 0, panes: Vec::new(), slots: Vec::new() };
            let sp = self.dock_node(parent, Content::Split(state))?;
            for c in self.node_mut(parent)?.children.iter_mut().filter(|c| **c == target) {
                *c = sp;
            }
            let (pw, tw) = if quarter { (1.0, 3.0) } else { (1.0, 1.0) };
            let n = self.node_mut(sp)?;
            n.weight = w;
            n.children = if side.before() { vec![pane, target] } else { vec![target, pane] };
            for (id, weight) in [(pane, pw), (target, tw)] {
                let c = self.node_mut(id)?;
                c.weight = weight;
                c.parent = Some(sp);
            }
        }
        Ok(())
    }

    /// Tidy a dock after a change: it has a main tree; empty stacks go; splits with one pane are replaced by it;
    /// splits inside a split of the same orientation merge into it; empty floating windows close.
    pub(super) fn dock_normalize(&mut self, dock: WidgetId) {
        if self.dock_state(dock).is_err() {
            return;
        }
        let first = self.children(dock).and_then(|c| c.first().copied());
        if !first.is_some_and(|c| matches!(self.kind(c), Some(WidgetKind::Split | WidgetKind::Tabs))) {
            if let Ok(t) = self.dock_node(dock, Content::Tabs(TabsState::default())) {
                if let Ok(n) = self.node_mut(dock) {
                    n.children.insert(0, t);
                }
            }
        }
        let kids = self.children(dock).map(<[_]>::to_vec).unwrap_or_default();
        for (i, &c) in kids.iter().enumerate() {
            let root = if i == 0 { Some(c) } else { self.children(c).and_then(|k| k.first().copied()) };
            if let Some(r) = root {
                self.normalize_tree(r);
            }
        }
        let kids = self.children(dock).map(<[_]>::to_vec).unwrap_or_default();
        if let Some(&main) = kids.first() {
            if self.kind(main) == Some(WidgetKind::Split) && self.children(main).is_some_and(|c| c.is_empty()) {
                if let Ok(t) = self.dock_node(dock, Content::Tabs(TabsState::default())) {
                    if let Ok(n) = self.node_mut(dock) {
                        n.children[0] = t;
                    }
                    self.remove_raw(main).ok();
                }
            }
        }
        for &f in kids.iter().skip(1) {
            let empty = match self.children(f).and_then(|k| k.first().copied()) {
                None => true,
                Some(r) => self.children(r).is_none_or(|c| c.is_empty()),
            };
            if empty {
                self.remove_raw(f).ok();
            }
        }
        self.prune_panels(dock);
        self.layout_dirty = true;
    }

    fn normalize_tree(&mut self, root: WidgetId) {
        let mut order = Vec::new();
        let mut stack = vec![root];
        while let Some(w) = stack.pop() {
            order.push(w);
            if self.kind(w) == Some(WidgetKind::Split) {
                stack.extend(self.children(w).unwrap_or(&[]).iter().copied());
            }
        }
        for &s in order.iter().rev() {
            let Ok(Node { content: Content::Split(sp), children, weight, parent, .. }) = self.node(s) else { continue };
            let (dir, kids, sw, parent) = (sp.dir, children.clone(), *weight, *parent);
            let mut out = Vec::with_capacity(kids.len());
            for k in kids {
                let Ok(kn) = self.node(k) else { continue };
                let empty = kn.children.is_empty() && matches!(kn.content, Content::Split(_) | Content::Tabs(_));
                let same = matches!(&kn.content, Content::Split(ks) if ks.dir == dir);
                if empty {
                    self.remove_raw(k).ok();
                } else if same {
                    let (wk, grand) = (kn.weight, kn.children.clone());
                    let total: f32 = grand.iter().map(|&g| self.node(g).map_or(0.0, |n| n.weight)).sum();
                    for g in grand {
                        if let Ok(gn) = self.node_mut(g) {
                            gn.weight = if total > 0.0 { (wk * gn.weight / total).clamp(1e-6, MAX_LEN) } else { wk };
                            gn.parent = Some(s);
                        }
                        out.push(g);
                    }
                    if let Ok(kn) = self.node_mut(k) {
                        kn.children.clear();
                    }
                    self.remove_raw(k).ok();
                } else {
                    out.push(k);
                }
            }
            match (out.len(), parent) {
                (1, Some(p)) => {
                    let c = out[0];
                    if let Ok(cn) = self.node_mut(c) {
                        cn.weight = sw;
                        cn.parent = Some(p);
                    }
                    if let Ok(pn) = self.node_mut(p) {
                        for slot in pn.children.iter_mut().filter(|w| **w == s) {
                            *slot = c;
                        }
                    }
                    if let Ok(n) = self.node_mut(s) {
                        n.children.clear();
                    }
                    self.remove_raw(s).ok();
                }
                _ => {
                    if let Ok(n) = self.node_mut(s) {
                        n.children = out;
                    }
                }
            }
        }
    }

    // ---- dragging

    /// While a dock stack's header is dragged: once the pointer (logical `p`) is the theme's `dock_tear` outside the
    /// tab strip, the drag becomes a dock drag. Whether it did.
    pub(super) fn tear_tab(&mut self, tabs: WidgetId, page: WidgetId, p: [f32; 2]) -> bool {
        let Some(dock) = self.tree_dock(tabs) else { return false };
        let Some(strip) = self.strip_rect(tabs) else { return false };
        let t = self.theme.dock_tear;
        if p[0] >= strip[0] - t && p[0] <= strip[2] + t && p[1] >= strip[1] - t && p[1] <= strip[3] + t {
            return false;
        }
        let r = self.lrect(tabs);
        let pad = self.theme.float.padding;
        let title = self.float_title_h(dock);
        // The stack's size with the window's frame, but at most half the dock each way.
        let b = self.dock_box(dock);
        let size = [
            (r[2] - r[0] + pad.left + pad.right).min((b[2] - b[0]) * 0.5),
            (r[3] - r[1] + title + pad.bottom).min((b[3] - b[1]) * 0.5),
        ];
        let grab = ((size[0] * 0.25).min(40.0), title * 0.5);
        self.drag = Some(Drag::Dock { dock, piece: page, at: (p[0], p[1]), grab, start: [0.0, 0.0, size[0], size[1]] });
        self.capture = Some(dock);
        self.draw_dirty = true;
        true
    }

    /// A press on a floating window's title bar (moves it) or edge (resizes it).
    pub(super) fn float_press(&self, float: WidgetId, part: PartKind, lx: f32, ly: f32) -> Option<Drag> {
        let dock = self.parent(float)?;
        let o = self.dock_box(dock);
        let n = self.node(float).ok()?;
        let Content::Float(st) = &n.content else { return None };
        let r = n.lrect;
        match part {
            PartKind::Title => {
                Some(Drag::Dock { dock, piece: float, at: (lx, ly), grab: (lx - r[0], ly - r[1]), start: st.rect })
            }
            PartKind::Edge(edges) => Some(Drag::FloatSize {
                float,
                edges,
                start: st.rect,
                shown: [r[0] - o[0], r[1] - o[1], r[2] - r[0], r[3] - r[1]],
                from: (lx, ly),
            }),
            _ => None,
        }
    }

    /// The pointer moved to logical `p` during a dock drag or a floating window resize.
    pub(super) fn dock_drag_to(&mut self, d: Drag, p: [f32; 2]) {
        match d {
            Drag::Dock { dock, piece, grab, start, .. } => {
                if !self.contains(piece) || !self.contains(dock) {
                    self.drag = None;
                    self.capture = None;
                    return;
                }
                self.drag = Some(Drag::Dock { dock, piece, at: (p[0], p[1]), grab, start });
                if self.kind(piece) == Some(WidgetKind::Float) {
                    let o = self.dock_box(dock);
                    self.set_float_state(piece, [p[0] - grab.0 - o[0], p[1] - grab.1 - o[1], start[2], start[3]]);
                }
                self.draw_dirty = true;
            }
            Drag::FloatSize { float, edges, shown, from, .. } => {
                let Ok(n) = self.node(float) else { return };
                let min = n.fit;
                let (dx, dy) = (p[0] - from.0, p[1] - from.1);
                let [mut x, mut y, mut w, mut h] = shown;
                if edges & RIGHT != 0 {
                    w = (shown[2] + dx).max(min[0]);
                }
                if edges & LEFT != 0 {
                    w = (shown[2] - dx).max(min[0]);
                    x = shown[0] + shown[2] - w;
                }
                if edges & BOTTOM != 0 {
                    h = (shown[3] + dy).max(min[1]);
                }
                if edges & TOP != 0 {
                    h = (shown[3] - dy).max(min[1]);
                    y = shown[1] + shown[3] - h;
                }
                self.set_float_state(float, [x, y, w, h]);
            }
            _ => {}
        }
    }

    /// A dock drag or resize ended with a release at (x, y): drop, float or keep, and queue `Docked` if anything
    /// changed.
    pub(super) fn finish_dock_drag(&mut self, d: Drag, x: i32, y: i32) {
        let p = [x as f32 / self.scale, y as f32 / self.scale];
        match d {
            Drag::Dock { dock, piece, grab, start, .. } => {
                if !self.contains(dock) || !self.contains(piece) {
                    return;
                }
                let float_piece = self.kind(piece) == Some(WidgetKind::Float);
                let changed = match self.drop_target(dock, piece, p) {
                    Some((t, _)) => self.place(dock, piece, t).is_ok(),
                    None if float_piece => self.float_state(piece).is_some_and(|r| r != start),
                    None => {
                        let o = self.dock_box(dock);
                        let c = |v: f32| v.clamp(-MAX_LEN, MAX_LEN);
                        let rect = (
                            c(p[0] - grab.0 - o[0]),
                            c(p[1] - grab.1 - o[1]),
                            start[2].min(MAX_LEN),
                            start[3].min(MAX_LEN),
                        );
                        self.place(dock, piece, DockTarget::Float { rect }).is_ok()
                    }
                };
                if changed {
                    self.push_event(UiEvent { widget: dock, kind: UiEventKind::Docked });
                }
            }
            Drag::FloatSize { float, start, .. } => self.resized(float, start),
            _ => {}
        }
        self.layout_dirty = true;
    }

    /// A floating window resize ended: queue `Docked` if its rectangle changed from `start`.
    fn resized(&mut self, float: WidgetId, start: [f32; 4]) {
        let dock = self.parent(float).filter(|_| self.float_state(float).is_some_and(|r| r != start));
        if let Some(dock) = dock {
            self.push_event(UiEvent { widget: dock, kind: UiEventKind::Docked });
        }
    }

    /// Escape during a dock drag or resize: put a moved floating window back and end the drag. Whether there was
    /// one.
    pub(super) fn cancel_dock_drag(&mut self) -> bool {
        let (w, r) = match self.drag {
            Some(Drag::Dock { piece, start, .. }) => (piece, start),
            Some(Drag::FloatSize { float, start, .. }) => (float, start),
            _ => return false,
        };
        if self.kind(w) == Some(WidgetKind::Float) {
            self.set_float_state(w, r);
        }
        self.drag = None;
        self.capture = None;
        self.draw_dirty = true;
        true
    }

    /// A stack's tab strip (logical), as of the last layout.
    fn strip_rect(&self, tabs: WidgetId) -> Option<[f32; 4]> {
        let n = self.node(tabs).ok()?;
        let r = n.parts.iter().find(|q| q.kind == PartKind::TabStrip)?.rect;
        let s = self.scale;
        Some([r.x as f32 / s, r.y as f32 / s, (r.x + r.w) as f32 / s, (r.y + r.h) as f32 / s])
    }

    /// The stack under logical point `p` in the topmost layer there (a floating window other than `piece`, else the
    /// main tree), unless it holds only `piece`.
    fn stack_at(&self, dock: WidgetId, piece: WidgetId, p: [f32; 2]) -> Option<WidgetId> {
        let kids = self.children(dock)?;
        let shown_at = |w: WidgetId| self.node(w).is_ok_and(|n| n.shown && inside(n.lrect, p));
        let float = kids.iter().skip(1).rev().copied().find(|&f| f != piece && shown_at(f));
        let root = match float {
            Some(f) => *self.children(f)?.first()?,
            None => *kids.first()?,
        };
        let mut stack = vec![root];
        while let Some(w) = stack.pop() {
            if !shown_at(w) {
                continue;
            }
            match self.kind(w) {
                Some(WidgetKind::Split) => stack.extend(self.children(w).unwrap_or(&[]).iter().copied()),
                Some(WidgetKind::Tabs) => {
                    let pages = self.children(w).unwrap_or(&[]);
                    let lone = pages.contains(&piece) && pages.iter().filter(|&&c| self.is_visible(c)).count() == 1;
                    return (!lone).then_some(w);
                }
                _ => {}
            }
        }
        None
    }

    /// The drop targets for a drag of `piece` at logical `p`, drawn in this order: the dock's four edges, then the
    /// five around the stack under the pointer (join it, then its sides). Each with its square (logical).
    pub(super) fn compass(&self, dock: WidgetId, piece: WidgetId, p: [f32; 2]) -> Vec<(DockTarget, [f32; 4])> {
        let t = self.theme.dock_target;
        let (g, h) = (t * 0.25, t * 0.5);
        let sq = |cx: f32, cy: f32| [cx - h, cy - h, cx + h, cy + h];
        let b = self.dock_box(dock);
        let (mx, my) = ((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5);
        let edge = |side| DockTarget::Split { node: dock, side };
        let mut out = vec![
            (edge(DockSide::Left), sq(b[0] + g + h, my)),
            (edge(DockSide::Right), sq(b[2] - g - h, my)),
            (edge(DockSide::Top), sq(mx, b[1] + g + h)),
            (edge(DockSide::Bottom), sq(mx, b[3] - g - h)),
        ];
        if let Some(stack) = self.stack_at(dock, piece, p) {
            let r = self.lrect(stack);
            let (cx, cy, d) = ((r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5, t + g);
            out.push((DockTarget::Tab { stack, index: usize::MAX }, sq(cx, cy)));
            for (side, dx, dy) in [
                (DockSide::Left, -d, 0.0),
                (DockSide::Right, d, 0.0),
                (DockSide::Top, 0.0, -d),
                (DockSide::Bottom, 0.0, d),
            ] {
                out.push((DockTarget::Split { node: stack, side }, sq(cx + dx, cy + dy)));
            }
        }
        out
    }

    /// Where a drag of `piece` would drop at logical `p` (a drop target square, or a stack's tab strip), and the
    /// preview rectangle (logical).
    pub(super) fn drop_target(&self, dock: WidgetId, piece: WidgetId, p: [f32; 2]) -> Option<(DockTarget, [f32; 4])> {
        if let Some((t, _)) = self.compass(dock, piece, p).into_iter().rev().find(|(_, sq)| inside(*sq, p)) {
            return Some((t, self.preview_rect(dock, t)));
        }
        let stack = self.stack_at(dock, piece, p)?;
        if !inside(self.strip_rect(stack)?, p) {
            return None;
        }
        let Ok(Content::Tabs(t)) = self.node(stack).map(|n| &n.content) else { return None };
        let pages: Vec<WidgetId> = self.children(stack)?.iter().copied().filter(|&c| c != piece).collect();
        let index = t
            .headers
            .iter()
            .find(|&&(page, x0, x1)| page != piece && p[0] < (x0 + x1) * 0.5)
            .and_then(|&(page, _, _)| pages.iter().position(|&c| c == page))
            .unwrap_or(pages.len());
        Some((DockTarget::Tab { stack, index }, self.lrect(stack)))
    }

    /// Where a target puts a panel (logical), for the preview.
    fn preview_rect(&self, dock: WidgetId, t: DockTarget) -> [f32; 4] {
        match t {
            DockTarget::Tab { stack, .. } => self.lrect(stack),
            DockTarget::Split { node, side } if node == dock => side_part(self.dock_box(dock), side, 0.25),
            DockTarget::Split { node, side } => side_part(self.lrect(node), side, 0.5),
            DockTarget::Float { rect } => {
                let o = self.dock_box(dock);
                [o[0] + rect.0, o[1] + rect.1, o[0] + rect.0 + rect.2, o[1] + rect.1 + rect.3]
            }
        }
    }

    // ---- layout text

    /// The dock's arrangement as text: the header `brightkiln dock 1`, then the main tree, then each floating
    /// window (bottom to top) as `float x y w h` (logical, as set) with its tree under it. A tree is one line per
    /// split (`split horizontal` or `split vertical`) or stack (`tabs` and its panels' names in order, the selected
    /// one marked `*`), children indented two spaces under their split, each with its weight first. Panels are
    /// stored by name, so the text restores an arrangement in a later run that adds the same panels.
    ///
    /// ```
    /// use brightkiln::ui::{DockTarget, Ui};
    /// let mut ui = Ui::new(400, 300);
    /// let dock = ui.add_dock(ui.root()).unwrap();
    /// ui.add_dock_panel(dock, "scene", "Scene").unwrap();
    /// let color = ui.add_dock_panel(dock, "color", "Colour").unwrap();
    /// ui.dock_move(color, DockTarget::Float { rect: (200.0, 40.0, 160.0, 120.0) }).unwrap();
    /// assert_eq!(
    ///     ui.dock_layout_text(dock).unwrap(),
    ///     "brightkiln dock 1\ntabs *scene\nfloat 200 40 160 120\n  tabs *color\n"
    /// );
    /// ```
    pub fn dock_layout_text(&self, dock: WidgetId) -> Result<String, UiError> {
        self.dock_state(dock)?;
        let kids = self.children(dock).unwrap_or(&[]);
        let mut out = format!("{HEADER}\n");
        if let Some(&root) = kids.first() {
            self.write_tree(&mut out, dock, root, 0);
        }
        for &f in kids.iter().skip(1) {
            let Some(r) = self.float_state(f) else { continue };
            out += &format!("float {} {} {} {}\n", num(r[0]), num(r[1]), num(r[2]), num(r[3]));
            if let Some(&root) = self.children(f).and_then(|c| c.first()) {
                self.write_tree(&mut out, dock, root, 1);
            }
        }
        Ok(out)
    }

    fn write_tree(&self, out: &mut String, dock: WidgetId, root: WidgetId, depth: usize) {
        let names = match self.dock_state(dock) {
            Ok(d) => d.panels.clone(),
            Err(_) => return,
        };
        let mut stack = vec![(root, depth, None::<f32>)];
        while let Some((id, depth, weight)) = stack.pop() {
            let Ok(n) = self.node(id) else { continue };
            let mut line = "  ".repeat(depth);
            if let Some(w) = weight {
                line += &num(w);
                line.push(' ');
            }
            match &n.content {
                Content::Split(sp) => {
                    line += match sp.dir {
                        Orientation::Horizontal => "split horizontal",
                        Orientation::Vertical => "split vertical",
                    };
                    let kids = n.children.iter().rev();
                    stack.extend(kids.map(|&c| (c, depth + 1, Some(self.node(c).map_or(1.0, |c| c.weight)))));
                }
                Content::Tabs(t) => {
                    line += "tabs";
                    let selected = self.selected_tab(id).or(t.selected.filter(|s| n.children.contains(s)));
                    for &c in &n.children {
                        if let Some((name, _)) = names.iter().find(|&&(_, p)| p == c) {
                            line.push(' ');
                            if selected == Some(c) {
                                line.push('*');
                            }
                            line += name;
                        }
                    }
                }
                _ => continue,
            }
            *out += &line;
            out.push('\n');
        }
    }

    /// Arrange the dock as the text says (the format is at [`Ui::dock_layout_text`]; blank lines and `#` comments
    /// are skipped). All or nothing: a wrong line is an error naming it, and nothing changes. Names of panels the
    /// dock does not have are skipped, and panels the text leaves out go into the first stack of the main tree, so
    /// a layout saved by an older version of an app still loads. Then the tree is normalized. Queues nothing.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui, WidgetKind};
    /// let mut ui = Ui::new(600, 400);
    /// let dock = ui.add_dock(ui.root()).unwrap();
    /// ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// for name in ["outliner", "properties", "viewport", "console", "log", "new_panel"] {
    ///     ui.add_dock_panel(dock, name, name).unwrap();
    /// }
    /// let text = "brightkiln dock 1
    /// split horizontal
    ///   0.25 tabs outliner *properties
    ///   0.75 split vertical   # the right side
    ///     0.7 tabs *viewport
    ///     0.3 tabs console *log old_panel
    /// ";
    /// ui.set_dock_layout_text(dock, text).unwrap();
    /// ui.layout();
    /// let viewport = ui.dock_panel(dock, "viewport").unwrap();
    /// assert_eq!(ui.rect(viewport).unwrap().x, 155); // after a quarter of 594 and the 6-pixel bar
    /// // "old_panel" is skipped and "new_panel" joins the first stack.
    /// let first = ui.parent(ui.dock_panel(dock, "outliner").unwrap()).unwrap();
    /// assert_eq!(ui.parent(ui.dock_panel(dock, "new_panel").unwrap()), Some(first));
    /// ```
    pub fn set_dock_layout_text(&mut self, dock: WidgetId, text: &str) -> Result<(), DockLayoutError> {
        self.dock_state(dock)?;
        let parsed = parse_layout(text)?;
        let need = parsed.nodes.len() + parsed.floats.len() + 2;
        if (u32::MAX - self.next_id) as usize <= need {
            return Err(UiError::TooManyWidgets.into());
        }
        if self.drag.is_some_and(|d| d.widget() == dock) {
            self.drag = None;
            self.capture = None;
        }
        self.prune_panels(dock);
        let panels = self.dock_state(dock)?.panels.clone();
        for &(_, w) in &panels {
            self.detach(w);
        }
        for c in self.children(dock).map(<[_]>::to_vec).unwrap_or_default() {
            self.remove_raw(c)?;
        }
        let mut ids = Vec::with_capacity(parsed.nodes.len());
        for nd in &parsed.nodes {
            let content = match nd {
                PNode::Split { dir, .. } => {
                    Content::Split(SplitState { dir: *dir, active: 0, panes: Vec::new(), slots: Vec::new() })
                }
                PNode::Tabs { .. } => Content::Tabs(TabsState::default()),
            };
            ids.push(self.dock_node(dock, content)?);
        }
        let mut placed = Vec::new();
        for (i, nd) in parsed.nodes.iter().enumerate() {
            match nd {
                PNode::Split { kids, .. } => {
                    for &(w, k) in kids {
                        let c = self.node_mut(ids[k])?;
                        c.parent = Some(ids[i]);
                        c.weight = w;
                    }
                    self.node_mut(ids[i])?.children = kids.iter().map(|k| ids[k.1]).collect();
                }
                PNode::Tabs { names, selected } => {
                    let (mut pages, mut sel) = (Vec::new(), None);
                    for (j, name) in names.iter().enumerate() {
                        if let Some(&(_, w)) = panels.iter().find(|(n, _)| n == name) {
                            pages.push(w);
                            if *selected == Some(j) {
                                sel = Some(w);
                            }
                        }
                    }
                    for &w in &pages {
                        self.set_parent(w, ids[i]);
                        placed.push(w);
                    }
                    let first = pages.first().copied();
                    let n = self.node_mut(ids[i])?;
                    n.children = pages;
                    if let Content::Tabs(t) = &mut n.content {
                        t.selected = sel.or(first);
                    }
                }
            }
        }
        let mut kids = vec![ids[parsed.main]];
        for &(r, root) in &parsed.floats {
            let f = self.dock_node(dock, Content::Float(FloatState { rect: r }))?;
            self.set_parent(ids[root], f);
            self.node_mut(f)?.children = vec![ids[root]];
            kids.push(f);
        }
        self.node_mut(dock)?.children = kids;
        let stack = self.first_stack(dock)?;
        for &(_, w) in panels.iter().filter(|p| !placed.contains(&p.1)) {
            self.set_parent(w, stack);
            let n = self.node_mut(stack)?;
            n.children.push(w);
            if let Content::Tabs(t) = &mut n.content {
                t.selected.get_or_insert(w);
            }
        }
        self.dock_normalize(dock);
        Ok(())
    }

    /// Write the dock's layout text ([`Ui::dock_layout_text`]) to a file.
    pub fn save_dock_layout(&self, dock: WidgetId, path: impl AsRef<Path>) -> Result<(), DockLayoutError> {
        let text = self.dock_layout_text(dock)?;
        std::fs::write(path, text).map_err(|e| DockLayoutError::Io(e.to_string()))
    }

    /// Arrange the dock from a layout text file ([`Ui::set_dock_layout_text`]).
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_dock_{}.txt", std::process::id()));
    /// let mut ui = Ui::new(400, 300);
    /// let dock = ui.add_dock(ui.root()).unwrap();
    /// ui.add_dock_panel(dock, "a", "A").unwrap();
    /// ui.add_dock_panel(dock, "b", "B").unwrap();
    /// std::fs::write(&path, "brightkiln dock 1\nsplit vertical\n  1 tabs b\n  2 tabs a\n").unwrap();
    /// ui.load_dock_layout(dock, &path).unwrap();
    /// ui.save_dock_layout(dock, &path).unwrap();
    /// let saved = std::fs::read_to_string(&path).unwrap();
    /// assert_eq!(saved, "brightkiln dock 1\nsplit vertical\n  1 tabs *b\n  2 tabs *a\n");
    /// std::fs::remove_file(&path).unwrap();
    /// ```
    pub fn load_dock_layout(&mut self, dock: WidgetId, path: impl AsRef<Path>) -> Result<(), DockLayoutError> {
        self.dock_state(dock)?;
        let text = std::fs::read_to_string(path).map_err(|e| DockLayoutError::Io(e.to_string()))?;
        self.set_dock_layout_text(dock, &text)
    }
}

/// A parsed tree node.
enum PNode {
    Split { dir: Orientation, line: usize, kids: Vec<(f32, usize)> },
    Tabs { names: Vec<String>, selected: Option<usize> },
}

struct Parsed {
    nodes: Vec<PNode>,
    main: usize,
    floats: Vec<([f32; 4], usize)>,
}

#[derive(Clone, Copy)]
enum Open {
    Split(usize),
    Float(usize),
}

fn parse_layout(text: &str) -> Result<Parsed, DockLayoutError> {
    let err = |line: usize, message: &str| DockLayoutError::Parse { line, message: message.to_string() };
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").trim_end()))
        .filter(|(_, l)| !l.trim().is_empty());
    match lines.next() {
        Some((_, l)) if l.split_whitespace().eq(HEADER.split_whitespace()) => {}
        Some((n, l)) => {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.len() == 3 && w[..2] == ["brightkiln", "dock"] {
                let m = format!("version {} is not supported (expected \"{HEADER}\")", w[2]);
                return Err(err(n, &m));
            }
            return Err(err(n, &format!("expected \"{HEADER}\"")));
        }
        None => return Err(err(1, &format!("empty text (expected \"{HEADER}\")"))),
    }
    let mut nodes: Vec<PNode> = Vec::new();
    let mut main = None;
    let mut floats: Vec<([f32; 4], Option<usize>, usize)> = Vec::new();
    let mut open: Vec<(usize, Open)> = Vec::new();
    let mut seen: Vec<(String, usize)> = Vec::new();
    let mut last = 1;
    for (n, raw) in lines {
        last = n;
        let body = raw.trim_start_matches(' ');
        let indent = raw.len() - body.len();
        if body.starts_with(char::is_whitespace) || indent % 2 != 0 {
            return Err(err(n, "indent with two spaces per level"));
        }
        let depth = indent / 2;
        while open.last().is_some_and(|o| o.0 >= depth) {
            open.pop();
        }
        if depth > 0 && open.last().map(|o| o.0 + 1) != Some(depth) {
            return Err(err(n, "indented too far (only splits and floating windows have lines under them)"));
        }
        let parent = open.last().map(|o| o.1);
        let all: Vec<&str> = body.split_whitespace().collect();
        let mut words = &all[..];
        let mut weight = 1.0;
        if let Some(Open::Split(_)) = parent {
            let (w, rest) = words.split_first().ok_or_else(|| err(n, "expected a weight"))?;
            weight = parse_num(w).map_err(|m| err(n, &m))?;
            if weight.is_nan() || weight <= 0.0 || weight > MAX_LEN {
                return Err(err(n, "a pane's weight is above 0 and at most 1e6"));
            }
            words = rest;
        }
        if depth == 0 && words.first() == Some(&"float") {
            if main.is_none() {
                return Err(err(n, "the main tree comes before floating windows"));
            }
            let v = words[1..]
                .iter()
                .map(|w| parse_num(w))
                .collect::<Result<Vec<f32>, String>>()
                .map_err(|m| err(n, &m))?;
            let [x, y, w, h] = v[..] else { return Err(err(n, "float takes x, y, width and height")) };
            if !rect_ok((x, y, w, h)) {
                return Err(err(n, RECT_RULE));
            }
            floats.push(([x, y, w, h], None, n));
            open.push((0, Open::Float(floats.len() - 1)));
            continue;
        }
        let idx = nodes.len();
        let node = match words.first() {
            Some(&"split") => {
                let dir = match words[1..] {
                    ["horizontal"] => Orientation::Horizontal,
                    ["vertical"] => Orientation::Vertical,
                    _ => return Err(err(n, "split takes \"horizontal\" or \"vertical\"")),
                };
                PNode::Split { dir, line: n, kids: Vec::new() }
            }
            Some(&"tabs") => {
                let (mut names, mut selected) = (Vec::new(), None);
                for w in &words[1..] {
                    let (sel, name) = match w.strip_prefix('*') {
                        Some(rest) => (true, rest),
                        None => (false, *w),
                    };
                    if !name_ok(name) {
                        return Err(err(n, &format!("\"{name}\" is not a panel name ({NAME_RULE})")));
                    }
                    if let Some((_, first)) = seen.iter().find(|(s, _)| s == name) {
                        return Err(err(n, &format!("panel \"{name}\" is listed twice (first on line {first})")));
                    }
                    if sel {
                        if selected.is_some() {
                            return Err(err(n, "only one panel of a stack is marked selected"));
                        }
                        selected = Some(names.len());
                    }
                    names.push(name.to_string());
                    seen.push((name.to_string(), n));
                }
                PNode::Tabs { names, selected }
            }
            Some(&"float") => return Err(err(n, "floating windows are not indented")),
            _ => return Err(err(n, "expected \"split\", \"tabs\" or \"float\"")),
        };
        let is_split = matches!(node, PNode::Split { .. });
        nodes.push(node);
        match parent {
            None => {
                if main.is_some() {
                    return Err(err(n, "there is one main tree (floating windows start with \"float\")"));
                }
                main = Some(idx);
            }
            Some(Open::Split(s)) => {
                if let PNode::Split { kids, .. } = &mut nodes[s] {
                    kids.push((weight, idx));
                }
            }
            Some(Open::Float(f)) => {
                if floats[f].1.is_some() {
                    return Err(err(n, "a floating window holds one tree (put a split at its top)"));
                }
                floats[f].1 = Some(idx);
            }
        }
        if is_split {
            open.push((depth, Open::Split(idx)));
        }
    }
    let main = main.ok_or_else(|| err(last, "no main tree"))?;
    for nd in &nodes {
        if let PNode::Split { kids, line, .. } = nd {
            if kids.is_empty() {
                return Err(err(*line, "a split needs at least one pane"));
            }
        }
    }
    let floats = floats
        .into_iter()
        .map(|(r, root, line)| {
            root.map(|root| (r, root)).ok_or_else(|| err(line, "a floating window needs a tree under it"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Parsed { nodes, main, floats })
}
