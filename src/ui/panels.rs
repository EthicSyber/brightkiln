//! Panels: splits (panes with draggable bars between them), tabs (a tab bar over pages) and scroll boxes. Their
//! layout is in `layout.rs` and their drawing in `draw.rs`; this file has their calls, pointer handling and keys.

use super::{Content, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, MAX_LEN};
use crate::surface::Rect;

/// How far one press of an arrow key moves a split's bar, in logical pixels.
const SPLIT_STEP: f32 = 8.0;
/// How far one line of mouse wheel scrolls, in logical pixels.
const WHEEL_LINE: f32 = 40.0;
/// The space between tab headers, in logical pixels.
pub(super) const TAB_GAP: f32 = 2.0;

/// Which way a split ([`Ui::add_split`]) lays out its panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Panes side by side, left to right, with upright bars between them.
    Horizontal,
    /// Panes one under another, with flat bars between them.
    Vertical,
}

impl Orientation {
    /// The axis panes follow: 0 (x) or 1 (y).
    pub(super) fn axis(self) -> usize {
        match self {
            Orientation::Horizontal => 0,
            Orientation::Vertical => 1,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct SplitState {
    pub dir: Orientation,
    /// The bar keys move (the last one pressed), counted among the bars that show.
    pub active: usize,
    /// As of the last layout: the shown panes and their slots (logical start and end along the axis, margins
    /// included).
    pub panes: Vec<WidgetId>,
    pub slots: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct TabsState {
    pub selected: Option<WidgetId>,
    /// As of the last layout: each shown page's header, logical start and end along x.
    pub headers: Vec<(WidgetId, f32, f32)>,
}

#[derive(Clone, Debug)]
pub(super) struct ScrollState {
    pub axes: [bool; 2],
    pub offset: [f32; 2],
    /// As of the last layout (logical): the content's size, the box it shows through (x0, y0, x1, y1), whether each
    /// scrollbar shows and each scrollbar's track (start, end along its axis).
    pub content: [f32; 2],
    pub view: [f32; 4],
    pub bars: [bool; 2],
    pub track: [(f32, f32); 2],
}

impl Default for ScrollState {
    fn default() -> Self {
        Self {
            axes: [false, true],
            offset: [0.0; 2],
            content: [0.0; 2],
            view: [0.0; 4],
            bars: [false; 2],
            track: [(0.0, 0.0); 2],
        }
    }
}

impl ScrollState {
    fn view_len(&self, a: usize) -> f32 {
        self.view[a + 2] - self.view[a]
    }

    /// The farthest the content can scroll along an axis.
    pub fn max_offset(&self, a: usize) -> f32 {
        if self.axes[a] {
            (self.content[a] - self.view_len(a)).max(0.0)
        } else {
            0.0
        }
    }

    /// A scrollbar thumb: (start, length) along its track, given the bar's thickness.
    pub fn thumb(&self, a: usize, bar: f32) -> (f32, f32) {
        let (t0, t1) = self.track[a];
        let len = (t1 - t0).max(0.0);
        let view = self.view_len(a);
        let whole = if self.content[a] > 0.0 { len * view / self.content[a] } else { len };
        let thumb = whole.max((2.0 * bar).min(len)).min(len);
        let max = self.max_offset(a);
        let t = if max > 0.0 { (self.offset[a] / max).clamp(0.0, 1.0) } else { 0.0 };
        (t0 + t * (len - thumb), thumb)
    }
}

/// A part of a split, tabs or scroll box that the pointer can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartKind {
    /// The bar after the n-th shown pane.
    Bar(usize),
    /// A page's header.
    Tab(WidgetId),
    /// The close mark on a closable page's header.
    TabClose(WidgetId),
    /// The strip behind the tab headers.
    TabStrip,
    /// A scrollbar's track and thumb, by axis (0: the bar along the bottom, 1: the bar along the right).
    Track(usize),
    Thumb(usize),
    /// A floating window's title bar.
    Title,
    /// A floating window's resize edge or corner (which edges it moves: left 1, top 2, right 4, bottom 8).
    Edge(u8),
    /// A view's row, by shown position, and the expander and check box on it.
    Row(usize),
    Expander(usize),
    RowCheck(usize),
    /// A table's column header, and the band around its right edge that resizes it.
    Header(usize),
    ColumnEdge(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub kind: PartKind,
    pub rect: Rect,
}

/// A press the pointer holds on a panel part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drag {
    /// `grab` is how far (logical) the pointer was from the bar's start along the split's axis.
    Bar {
        split: WidgetId,
        bar: usize,
        grab: f32,
    },
    Tab {
        tabs: WidgetId,
        page: WidgetId,
    },
    Thumb {
        scroll: WidgetId,
        axis: usize,
        grab: f32,
    },
    /// Dragging the content itself (left press on an empty part, or middle press anywhere).
    Pan {
        scroll: WidgetId,
        button: i32,
        last: (i32, i32),
    },
    /// Dragging a dock's panel (torn out of its stack) or a floating window (by its title bar): `piece` is the
    /// panel or floating window, `at` the pointer (logical), `grab` where the pointer is in the floating window
    /// (moved or to be made), `start` the floating window's rectangle as set when the drag began (for a panel,
    /// just the size a new floating window would get).
    Dock {
        dock: WidgetId,
        piece: WidgetId,
        at: (f32, f32),
        grab: (f32, f32),
        start: [f32; 4],
    },
    /// Resizing a floating window by `edges`: its rectangle as set and as shown (relative to the dock) when the
    /// drag began, and where the pointer was (logical).
    FloatSize {
        float: WidgetId,
        edges: u8,
        start: [f32; 4],
        shown: [f32; 4],
        from: (f32, f32),
    },
    /// Resizing a table's column: `grab` is how far (logical) the pointer was from its right edge.
    Column {
        table: WidgetId,
        column: usize,
        grab: f32,
    },
    /// Selecting text in a text input or text area.
    Text {
        widget: WidgetId,
    },
    /// A press on a list, tree, table or grid that may become a rubber band or a row moved (its state is the
    /// view's own).
    View {
        view: WidgetId,
    },
}

impl Drag {
    pub fn widget(&self) -> WidgetId {
        match *self {
            Drag::Bar { split, .. } => split,
            Drag::Tab { tabs, .. } => tabs,
            Drag::Thumb { scroll, .. } | Drag::Pan { scroll, .. } => scroll,
            Drag::Dock { dock, .. } => dock,
            Drag::FloatSize { float, .. } => float,
            Drag::Column { table, .. } => table,
            Drag::Text { widget } => widget,
            Drag::View { view } => view,
        }
    }

    pub fn button(&self) -> i32 {
        match *self {
            Drag::Pan { button, .. } => button,
            _ => 1,
        }
    }
}

fn inside(r: Rect, x: i32, y: i32) -> bool {
    super::contains(r, x, y)
}

impl Ui {
    // ---- splits

    /// Add a split: its children are panes laid side by side ([`Orientation::Horizontal`]) or one under another,
    /// with a bar between each two that the user drags to share the space differently (or moves with the arrow keys
    /// while the split has focus). Panes share the split's length by weight ([`Ui::set_pane_weight`], 1 by default),
    /// never going below their minimum size or above their maximum ([`Ui::set_min_max`]); their own `Size` along the
    /// split's axis is not used, and their content does not hold them open (it is clipped: put a scroll box in a
    /// pane that may get small). Across the axis panes are placed as in a row or column. Bars are the theme's
    /// `split_width` thick and coloured by the split's style (`split`: the background of each state; the split
    /// itself draws no background). Moving a bar queues [`UiEventKind::Changed`] for the split.
    ///
    /// ```
    /// use brightkiln::ui::{Orientation, Size, Ui};
    /// let mut ui = Ui::new(406, 100);
    /// let split = ui.add_split(ui.root(), Orientation::Horizontal).unwrap();
    /// ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let tree = ui.add_column(split).unwrap();
    /// let scene = ui.add_column(split).unwrap();
    /// ui.set_pane_weight(scene, 3.0).unwrap(); // the scene gets three quarters
    /// ui.layout();
    /// assert_eq!(ui.rect(tree).unwrap().w, 100); // 406 less the 6-pixel bar, shared 1 : 3
    /// assert_eq!(ui.rect(scene).unwrap().x, 106);
    ///
    /// // Drag the bar 50 pixels to the right.
    /// ui.pointer_button(1, true, 103, 50);
    /// ui.pointer_moved(153, 50);
    /// ui.pointer_button(1, false, 153, 50);
    /// ui.layout();
    /// assert_eq!(ui.rect(tree).unwrap().w, 150);
    /// ```
    pub fn add_split(&mut self, parent: WidgetId, orientation: Orientation) -> Result<WidgetId, UiError> {
        let state = SplitState { dir: orientation, active: 0, panes: Vec::new(), slots: Vec::new() };
        self.add(parent, Content::Split(state))
    }

    /// Which way a split lays out its panes (`None` for other widgets).
    pub fn split_orientation(&self, id: WidgetId) -> Option<Orientation> {
        match &self.node(id).ok()?.content {
            Content::Split(s) => Some(s.dir),
            _ => None,
        }
    }

    /// Set a pane's share of its split (more than 0, up to 1e6; [`UiError::WrongKind`] if the widget is not a child
    /// of a split). Shares are relative: panes of weight 1 and 3 get a quarter and three quarters of the space. When
    /// the user moves a bar, every pane of that split gets a new weight (its size over the average pane size).
    pub fn set_pane_weight(&mut self, pane: WidgetId, weight: f32) -> Result<(), UiError> {
        let parent = self.node(pane)?.parent;
        if self.kind(parent.unwrap_or(pane)) != Some(WidgetKind::Split) || parent.is_none() {
            return Err(UiError::WrongKind);
        }
        super::check(weight.is_finite() && weight > 0.0 && weight <= MAX_LEN, "a pane weight is above 0, up to 1e6")?;
        self.node_mut(pane)?.weight = weight;
        self.layout_dirty = true;
        Ok(())
    }

    /// A pane's share of its split (`None` if the widget is not a child of a split).
    pub fn pane_weight(&self, pane: WidgetId) -> Option<f32> {
        let n = self.node(pane).ok()?;
        (self.kind(n.parent?) == Some(WidgetKind::Split)).then_some(n.weight)
    }

    /// Move the `bar`-th shown bar of a split so it starts at `start` (logical, along the split's axis), within the
    /// limits of the panes on either side, and give its panes their new weights. Whether anything changed.
    fn move_bar(&mut self, split: WidgetId, bar: usize, start: f32) -> bool {
        let Ok(n) = self.node(split) else { return false };
        let Content::Split(s) = &n.content else { return false };
        if bar + 1 >= s.slots.len() {
            return false;
        }
        let a = s.dir.axis();
        let (panes, mut sizes): (Vec<WidgetId>, Vec<f32>) =
            s.panes.iter().zip(&s.slots).map(|(&p, &(x0, x1))| (p, x1 - x0)).unzip();
        let (s0, e) = (s.slots[bar].0, s.slots[bar + 1].1);
        let bw = self.theme.split_width;
        let limits = |p: WidgetId| {
            let c = self.node(p).expect("panes are live");
            let m = c.props.margin.sum(a);
            (c.props.min[a] + m, c.props.max[a] + m)
        };
        let ((lo_i, hi_i), (lo_j, hi_j)) = (limits(panes[bar]), limits(panes[bar + 1]));
        let lower = (s0 + lo_i).max(e - bw - hi_j);
        let upper = (s0 + hi_i).min(e - bw - lo_j);
        let b = start.min(upper).max(lower);
        sizes[bar] = (b - s0).max(0.0);
        sizes[bar + 1] = (e - bw - b).max(0.0);
        let total: f32 = sizes.iter().sum();
        if total <= 0.0 {
            return false;
        }
        let count = sizes.len() as f32;
        let mut changed = false;
        for (&p, &size) in panes.iter().zip(&sizes) {
            let w = (size / total * count).max(1e-6);
            let node = self.node_mut(p).expect("panes are live");
            if node.weight.to_bits() != w.to_bits() {
                node.weight = w;
                changed = true;
            }
        }
        if changed {
            self.layout_dirty = true;
            self.push_event(UiEvent { widget: split, kind: UiEventKind::Changed });
        }
        changed
    }

    /// A split's slots and bar index for keys: (bar start, number of bars).
    fn split_bar(&self, split: WidgetId) -> Option<(usize, f32)> {
        match &self.node(split).ok()?.content {
            Content::Split(s) if s.slots.len() >= 2 => {
                let bar = s.active.min(s.slots.len() - 2);
                Some((bar, s.slots[bar].1))
            }
            _ => None,
        }
    }

    /// Move a focused split's active bar by `dir` steps (or to an end, for infinities).
    pub(super) fn nudge_bar(&mut self, split: WidgetId, by: f32) {
        if let Some((bar, start)) = self.split_bar(split) {
            self.move_bar(split, bar, start + by * SPLIT_STEP);
        }
    }

    /// Make the next bar of a split the active one (wrapping).
    pub(super) fn next_bar(&mut self, split: WidgetId) {
        if let Ok(Content::Split(s)) = self.node_mut(split).map(|n| &mut n.content) {
            let bars = s.slots.len().saturating_sub(1).max(1);
            s.active = (s.active.min(bars - 1) + 1) % bars;
            self.draw_dirty = true;
        }
    }

    // ---- tabs

    /// Add tabs: each child is a page, and a bar of headers along the top (one per shown page, showing its title,
    /// [`Ui::set_tab_title`]) picks which page shows; the others are hidden. A click on a header selects its page
    /// (queuing [`UiEventKind::Changed`] for the tabs), and dragging a header along the bar reorders the pages
    /// (queuing [`UiEventKind::Reordered`]; read the order from [`Ui::children`]). With focus, Left and Right select
    /// the previous or next page and Shift+Left / Shift+Right move the selected one; Ctrl+Tab, Ctrl+Shift+Tab,
    /// Ctrl+Page Down and Ctrl+Page Up switch pages from anywhere inside them. The selected page fills the space
    /// under the bar. Headers use the theme's `tab` style (the selected one in its `pressed` colours) and the tabs
    /// widget the `tabs` style. The first page added is selected; when the selected page is removed or hidden, the
    /// first shown one is.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui, UiEventKind};
    /// let mut ui = Ui::new(300, 200);
    /// let tabs = ui.add_tabs(ui.root()).unwrap();
    /// ui.set_size(tabs, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let scene = ui.add_column(tabs).unwrap();
    /// ui.set_tab_title(scene, "Scene").unwrap();
    /// let assets = ui.add_column(tabs).unwrap();
    /// ui.set_tab_title(assets, "Assets").unwrap();
    /// ui.add_label(assets, "No assets yet").unwrap();
    /// assert_eq!(ui.selected_tab(tabs), Some(scene));
    /// ui.layout();
    /// assert!(ui.rect(assets).is_none()); // not the selected page
    ///
    /// let header = ui.tab_rect(assets).unwrap();
    /// ui.pointer_button(1, true, header.x + 4, header.y + 4);
    /// ui.pointer_button(1, false, header.x + 4, header.y + 4);
    /// assert_eq!(ui.selected_tab(tabs), Some(assets));
    /// assert_eq!(ui.poll().map(|e| (e.widget, e.kind)), Some((tabs, UiEventKind::Changed)));
    /// ```
    pub fn add_tabs(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Tabs(TabsState::default()))
    }

    /// Set the title a page shows on its tab header ([`UiError::WrongKind`] if the widget is not a child of tabs).
    /// Pages start with an empty title.
    pub fn set_tab_title(&mut self, page: WidgetId, title: &str) -> Result<(), UiError> {
        self.tabs_of(page)?;
        self.node_mut(page)?.title = title.to_string();
        self.layout_dirty = true;
        Ok(())
    }

    /// A page's tab title (`None` if the widget is not a child of tabs).
    pub fn tab_title(&self, page: WidgetId) -> Option<&str> {
        self.tabs_of(page).ok()?;
        Some(&self.node(page).ok()?.title)
    }

    /// Give a page a close mark on its tab header (`on`), or take it away (0.34). Clicking the mark, or
    /// middle-clicking the header, queues [`UiEventKind::CloseRequested`] for
    /// the page, which stays until it is removed. A dock's panels keep it as they move between stacks.
    /// [`UiError::WrongKind`] if the widget is not a child of tabs.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui, UiEventKind};
    /// let mut ui = Ui::new(400, 300);
    /// let tabs = ui.add_tabs(ui.root()).unwrap();
    /// ui.set_size(tabs, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let page = ui.add_column(tabs).unwrap();
    /// ui.set_tab_title(page, "picture.png").unwrap();
    /// ui.set_tab_closable(page, true).unwrap();
    /// ui.layout();
    /// let h = ui.tab_rect(page).unwrap();
    /// ui.pointer_button(2, true, h.x + 4, h.y + h.h / 2); // a middle click on its header
    /// ui.pointer_button(2, false, h.x + 4, h.y + h.h / 2);
    /// assert_eq!(ui.poll().map(|e| (e.widget, e.kind)), Some((page, UiEventKind::CloseRequested)));
    /// assert!(ui.contains(page));
    /// ```
    pub fn set_tab_closable(&mut self, page: WidgetId, on: bool) -> Result<(), UiError> {
        self.tabs_of(page)?;
        let n = self.node_mut(page)?;
        if n.closable != on {
            n.closable = on;
            self.layout_dirty = true;
        }
        Ok(())
    }

    /// Whether a page has a close mark ([`Ui::set_tab_closable`]; false if the widget is not a child of tabs).
    pub fn tab_closable(&self, page: WidgetId) -> bool {
        self.tabs_of(page).is_ok() && self.node(page).is_ok_and(|n| n.closable)
    }

    /// The rectangle of a closable page's close mark, as of the last layout (`None` for other widgets).
    pub fn tab_close_rect(&self, page: WidgetId) -> Option<Rect> {
        let tabs = self.tabs_of(page).ok()?;
        let n = self.node(tabs).ok()?;
        n.parts.iter().find(|p| p.kind == PartKind::TabClose(page)).map(|p| p.rect)
    }

    /// The tabs a page belongs to.
    fn tabs_of(&self, page: WidgetId) -> Result<WidgetId, UiError> {
        let parent = self.node(page)?.parent.ok_or(UiError::WrongKind)?;
        match self.kind(parent) {
            Some(WidgetKind::Tabs) => Ok(parent),
            _ => Err(UiError::WrongKind),
        }
    }

    /// Select a page of its tabs ([`UiError::InvalidValue`] for a hidden page). Queues nothing.
    pub fn select_tab(&mut self, page: WidgetId) -> Result<(), UiError> {
        let tabs = self.tabs_of(page)?;
        super::check(self.is_visible(page), "a hidden page cannot be selected")?;
        self.set_selected(tabs, page);
        Ok(())
    }

    fn set_selected(&mut self, tabs: WidgetId, page: WidgetId) -> bool {
        if let Ok(Content::Tabs(t)) = self.node_mut(tabs).map(|n| &mut n.content) {
            if t.selected != Some(page) {
                t.selected = Some(page);
                self.layout_dirty = true;
                return true;
            }
        }
        false
    }

    /// The page tabs show: the selected one if it is shown, else the first shown page (`None` with no shown pages,
    /// or for other widgets).
    pub fn selected_tab(&self, tabs: WidgetId) -> Option<WidgetId> {
        let n = self.node(tabs).ok()?;
        let Content::Tabs(t) = &n.content else { return None };
        let shown = |c: &WidgetId| self.is_visible(*c);
        t.selected.filter(|s| n.children.contains(s) && shown(s)).or_else(|| n.children.iter().copied().find(shown))
    }

    /// Where a page's tab header is, in physical pixels, as of the last layout (`None` if its tabs are hidden, or
    /// it is not a shown page).
    pub fn tab_rect(&self, page: WidgetId) -> Option<Rect> {
        let tabs = self.tabs_of(page).ok()?;
        let n = self.node(tabs).ok().filter(|n| n.shown)?;
        n.parts.iter().find(|p| p.kind == PartKind::Tab(page)).map(|p| p.rect)
    }

    /// The user picked a page: select it and queue `Changed` if it was not selected.
    fn user_select(&mut self, tabs: WidgetId, page: WidgetId) {
        if self.is_enabled(page) && self.set_selected(tabs, page) {
            self.push_event(UiEvent { widget: tabs, kind: UiEventKind::Changed });
        }
    }

    /// The shown pages of tabs, in order.
    fn shown_pages(&self, tabs: WidgetId) -> Vec<WidgetId> {
        self.children(tabs).unwrap_or(&[]).iter().copied().filter(|&c| self.is_visible(c)).collect()
    }

    /// Select the page `by` places from the selected one (wrapping).
    pub(super) fn step_tab(&mut self, tabs: WidgetId, by: i32) {
        let pages = self.shown_pages(tabs);
        let Some(cur) = self.selected_tab(tabs).and_then(|s| pages.iter().position(|&p| p == s)) else { return };
        let n = pages.len() as i64;
        let next = pages[(cur as i64 + by as i64).rem_euclid(n) as usize];
        self.user_select(tabs, next);
    }

    /// Put the shown pages of tabs in a new order, keeping hidden pages where they are; queue `Reordered`.
    fn reorder_pages(&mut self, tabs: WidgetId, order: Vec<WidgetId>) {
        let Ok(n) = self.node(tabs) else { return };
        let mut next = order.into_iter();
        let out: Vec<WidgetId> =
            n.children.iter().map(|&c| if self.is_visible(c) { next.next().unwrap_or(c) } else { c }).collect();
        let n = self.node_mut(tabs).expect("live tabs");
        if n.children != out {
            n.children = out;
            self.layout_dirty = true;
            self.push_event(UiEvent { widget: tabs, kind: UiEventKind::Reordered });
        }
    }

    /// Move the selected page one place left (`by` -1) or right (1) among the shown pages.
    pub(super) fn shift_tab(&mut self, tabs: WidgetId, by: i32) {
        let mut pages = self.shown_pages(tabs);
        let Some(i) = self.selected_tab(tabs).and_then(|s| pages.iter().position(|&p| p == s)) else { return };
        let j = i as i64 + by as i64;
        if (0..pages.len() as i64).contains(&j) {
            pages.swap(i, j as usize);
            self.reorder_pages(tabs, pages);
        }
    }

    /// A dragged header follows the pointer at logical x: it passes a neighbour once the pointer is past the
    /// neighbour's middle.
    fn drag_tab(&mut self, tabs: WidgetId, page: WidgetId, x: f32) {
        let Ok(Content::Tabs(t)) = self.node(tabs).map(|n| &n.content) else { return };
        let Some(&(_, start, _)) = t.headers.first() else { return };
        let mut order: Vec<(WidgetId, f32)> = t.headers.iter().map(|&(p, x0, x1)| (p, x1 - x0)).collect();
        let Some(mut k) = order.iter().position(|h| h.0 == page) else { return };
        let mid = |order: &[(WidgetId, f32)], i: usize| {
            start + order[..i].iter().map(|h| h.1 + TAB_GAP).sum::<f32>() + order[i].1 * 0.5
        };
        let mut moved = false;
        while k + 1 < order.len() && x > mid(&order, k + 1) {
            order.swap(k, k + 1);
            k += 1;
            moved = true;
        }
        while k > 0 && x < mid(&order, k - 1) {
            order.swap(k, k - 1);
            k -= 1;
            moved = true;
        }
        if moved {
            self.reorder_pages(tabs, order.into_iter().map(|h| h.0).collect());
            self.layout();
        }
    }

    /// A held header moved to logical `p`: in a dock it may tear off; otherwise it reorders along the bar.
    fn tab_drag_to(&mut self, tabs: WidgetId, page: WidgetId, p: [f32; 2]) {
        if !self.tear_tab(tabs, page, p) {
            self.drag_tab(tabs, page, p[0]);
        }
    }

    /// The tabs to switch with Ctrl+Tab: the focused tabs, or the nearest tabs around the focused widget.
    pub(super) fn tabs_for_focus(&self) -> Option<WidgetId> {
        let f = self.focus?;
        self.up_from(f).find(|&w| self.kind(w) == Some(WidgetKind::Tabs))
    }

    // ---- scroll boxes

    /// Add a scroll box: its children are laid out as in a column (with its gap and alignment) and may be taller
    /// (or, with [`Ui::set_scroll_axes`], wider) than the box, which shows part of them. The user scrolls with the
    /// mouse wheel ([`Ui::pointer_wheel`]), by dragging an empty part of the content (or anywhere with the middle
    /// button), with the scrollbars that show when the content does not fit (drag the thumb, or press the track to
    /// move a page), and with Page Up / Page Down while a widget inside has focus; each change queues
    /// [`UiEventKind::Scrolled`]. Moving the focus with keys or the gamepad (or [`Ui::focus`]) scrolls the focused
    /// widget into view. Scrollbars are the theme's `scrollbar_width` thick, in the `scrollbar` style (the track in
    /// the background colour, the thumb in the text colour, inset by the style's padding); the box itself uses the
    /// `scroll` style. Along a `Fill` axis the box asks only for its children's minimum sizes, so it shrinks with
    /// its parent rather than growing to its content.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui};
    /// let mut ui = Ui::new(200, 100);
    /// let list = ui.add_scroll(ui.root()).unwrap();
    /// ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// let rows: Vec<_> = (0..20).map(|i| ui.add_button(list, &format!("Item {i}")).unwrap()).collect();
    /// ui.layout();
    /// assert!(ui.scroll_content_size(list).unwrap().1 > 100.0);
    /// assert!(ui.pointer_wheel(0.0, -1.0, 50, 50)); // one line down
    /// ui.layout();
    /// assert_eq!(ui.scroll_offset(list), Some((0.0, 40.0)));
    ///
    /// ui.scroll_into_view(rows[19]).unwrap(); // the last row, at the bottom edge
    /// ui.layout();
    /// let r = ui.rect(rows[19]).unwrap();
    /// assert_eq!(r.y + r.h, 100);
    /// ```
    pub fn add_scroll(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Scroll(ScrollState::default()))
    }

    fn scroll_state(&self, id: WidgetId) -> Result<&ScrollState, UiError> {
        match &self.node(id)?.content {
            Content::Scroll(s) => Ok(s),
            Content::View(v) => Ok(&v.scroll),
            Content::Text(e) if e.multi => Ok(&e.scroll),
            _ => Err(UiError::WrongKind),
        }
    }

    fn scroll_state_mut(&mut self, id: WidgetId) -> Result<&mut ScrollState, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::Scroll(s) => Ok(s),
            Content::View(v) => Ok(&mut v.scroll),
            Content::Text(e) if e.multi => Ok(&mut e.scroll),
            _ => Err(UiError::WrongKind),
        }
    }

    /// Which axes a scroll box scrolls along (vertical only by default). Along an axis it does not scroll, its
    /// children get its width (or height) as in a column.
    pub fn set_scroll_axes(&mut self, id: WidgetId, x: bool, y: bool) -> Result<(), UiError> {
        if self.kind(id) != Some(WidgetKind::Scroll) {
            self.node(id)?;
            return Err(UiError::WrongKind);
        }
        self.scroll_state_mut(id)?.axes = [x, y];
        self.layout_dirty = true;
        Ok(())
    }

    /// Which axes a scroll box scrolls along, (x, y).
    pub fn scroll_axes(&self, id: WidgetId) -> Option<(bool, bool)> {
        self.scroll_state(id).ok().map(|s| (s.axes[0], s.axes[1]))
    }

    /// Scroll to an offset in logical pixels from the content's top-left corner (0 or more, finite); it is limited
    /// to what the content allows at the next layout. Queues nothing.
    pub fn set_scroll_offset(&mut self, id: WidgetId, offset: (f32, f32)) -> Result<(), UiError> {
        let ok = |v: f32| v.is_finite() && v >= 0.0;
        self.scroll_state(id)?;
        super::check(ok(offset.0) && ok(offset.1), "a scroll offset is 0 or more")?;
        self.scroll_state_mut(id)?.offset = [offset.0, offset.1];
        self.layout_dirty = true;
        Ok(())
    }

    /// How far a scroll box is scrolled, (x, y) in logical pixels.
    pub fn scroll_offset(&self, id: WidgetId) -> Option<(f32, f32)> {
        self.scroll_state(id).ok().map(|s| (s.offset[0], s.offset[1]))
    }

    /// The size of a scroll box's content in logical pixels as of the last layout (at least the size of the part
    /// that shows).
    pub fn scroll_content_size(&self, id: WidgetId) -> Option<(f32, f32)> {
        self.scroll_state(id).ok().map(|s| (s.content[0], s.content[1]))
    }

    /// Scroll every scroll box around `id` so that it shows (as much of it as fits, its top-left first), as the
    /// layout stands now. Queues nothing.
    pub fn scroll_into_view(&mut self, id: WidgetId) -> Result<(), UiError> {
        self.node(id)?;
        self.layout();
        if self.reveal_widget(id) {
            self.layout_dirty = true;
        }
        Ok(())
    }

    /// Widgets from `id` up to the root.
    pub(super) fn up_from(&self, id: WidgetId) -> impl Iterator<Item = WidgetId> + '_ {
        std::iter::successors(Some(id), move |&w| self.parent(w))
    }

    /// Change the offsets of the scroll boxes around `id` so it shows. Whether any changed.
    pub(super) fn reveal_widget(&mut self, id: WidgetId) -> bool {
        let Ok(n) = self.node(id) else { return false };
        if !n.shown {
            return false;
        }
        let mut r = n.lrect;
        let scrolls: Vec<WidgetId> =
            self.up_from(id).skip(1).filter(|&w| self.kind(w) == Some(WidgetKind::Scroll)).collect();
        let mut changed = false;
        for sc in scrolls {
            let s = self.scroll_state_mut(sc).expect("a scroll box");
            for a in 0..2 {
                if !s.axes[a] {
                    continue;
                }
                let (v0, v1) = (s.view[a], s.view[a + 2]);
                let delta = if r[a] < v0 {
                    r[a] - v0
                } else if r[a + 2] > v1 {
                    (r[a + 2] - v1).min(r[a] - v0)
                } else {
                    0.0
                };
                let max = s.max_offset(a);
                let new = (s.offset[a] + delta).min(max).max(0.0);
                let moved = new - s.offset[a];
                if moved != 0.0 {
                    s.offset[a] = new;
                    r[a] -= moved;
                    r[a + 2] -= moved;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Set a scroll offset for the user (limited to the content); queue `Scrolled` if it changed.
    pub(super) fn user_scroll(&mut self, id: WidgetId, a: usize, value: f32) -> bool {
        let Ok(s) = self.scroll_state_mut(id) else { return false };
        let v = value.min(s.max_offset(a)).max(0.0);
        if v.to_bits() == s.offset[a].to_bits() || !s.axes[a] {
            return false;
        }
        s.offset[a] = v;
        self.layout_dirty = true;
        self.push_event(UiEvent { widget: id, kind: UiEventKind::Scrolled });
        true
    }

    /// The mouse wheel turned by (dx, dy) lines (positive: right / up, as window events report it) with the
    /// pointer at (x, y). The innermost scroll box under the pointer that can still move that way scrolls 40
    /// logical pixels per line. Returns whether the UI consumed it (the pointer is over a widget that takes the
    /// pointer, other than a viewport). `handle_event` calls this for wheel events (Shift turns a vertical turn
    /// sideways).
    pub fn pointer_wheel(&mut self, dx: f32, dy: f32, x: i32, y: i32) -> bool {
        self.layout();
        if let Some(used) = self.menu_wheel(dy, x, y) {
            return used;
        }
        let hit = self.hit(x, y);
        if !(self.consumes(hit) && dx.is_finite() && dy.is_finite()) {
            return self.modal_top().is_some();
        }
        let Some(hit) = hit else { return true }; // over nothing while a dialog is open: taken
        let scrolls: Vec<WidgetId> = self.up_from(hit).filter(|&w| self.scrolls(w) && self.is_enabled(w)).collect();
        let delta = [dx * WHEEL_LINE, -dy * WHEEL_LINE];
        for (a, &d) in delta.iter().enumerate() {
            if d == 0.0 {
                continue;
            }
            for &sc in &scrolls {
                let cur = self.scroll_state(sc).expect("a scroll box").offset[a];
                if self.user_scroll(sc, a, cur + d) {
                    break;
                }
            }
        }
        true
    }

    /// Page Up (`dir` -1) or Page Down (1): scroll the nearest scroll box around the focused widget by its height.
    /// Whether there is one.
    pub(super) fn page_scroll(&mut self, dir: f32) -> bool {
        let Some(f) = self.focus else { return false };
        let sc = self.up_from(f).skip(1).find(|&w| self.scroll_state(w).is_ok_and(|s| s.axes[1]));
        let Some(sc) = sc else { return false };
        let s = self.scroll_state(sc).expect("a scroll box");
        let (cur, page) = (s.offset[1], s.view_len(1));
        self.user_scroll(sc, 1, cur + dir * page);
        true
    }

    // ---- the pointer on parts

    /// Whether a widget scrolls its content: a scroll box, list, tree or table.
    pub(super) fn scrolls(&self, id: WidgetId) -> bool {
        self.kind(id).is_some_and(|k| k.scrolls())
    }

    /// The part of a split, tabs or scroll box at (x, y), if any.
    pub(super) fn part_at(&self, id: WidgetId, x: i32, y: i32) -> Option<PartKind> {
        let n = self.node(id).ok()?;
        n.parts.iter().rev().find(|p| inside(super::intersect(p.rect, n.clip), x, y)).map(|p| p.kind)
    }

    /// A press of `button` at (x, y) on `hit` (or inside it): start dragging a bar, a header, a thumb or the content
    /// if that is what is there. Whether it started something.
    pub(super) fn press_panel(&mut self, button: i32, hit: Option<WidgetId>, x: i32, y: i32) -> bool {
        let Some(h) = hit else { return false };
        let s = self.scale;
        let (lx, ly) = (x as f32 / s, y as f32 / s);
        let drag = match (button, self.kind(h), self.part_at(h, x, y)) {
            (1, Some(WidgetKind::Split), Some(PartKind::Bar(bar))) if self.is_enabled(h) => {
                let Ok(Content::Split(st)) = self.node_mut(h).map(|n| &mut n.content) else { return false };
                st.active = bar;
                let a = st.dir.axis();
                let grab = [lx, ly][a] - st.slots[bar].1;
                Some(Drag::Bar { split: h, bar, grab })
            }
            (1, Some(WidgetKind::Tabs), Some(PartKind::TabClose(page))) if self.is_enabled(h) => {
                if self.is_enabled(page) {
                    self.push_event(super::UiEvent { widget: page, kind: super::UiEventKind::CloseRequested });
                }
                return true;
            }
            (2, Some(WidgetKind::Tabs), Some(PartKind::Tab(page) | PartKind::TabClose(page)))
                if self.is_enabled(h) && self.node(page).is_ok_and(|n| n.closable) =>
            {
                if self.is_enabled(page) {
                    self.push_event(super::UiEvent { widget: page, kind: super::UiEventKind::CloseRequested });
                }
                return true;
            }
            (1, Some(WidgetKind::Tabs), Some(PartKind::Tab(page))) if self.is_enabled(h) => {
                self.user_select(h, page);
                self.is_enabled(page).then_some(Drag::Tab { tabs: h, page })
            }
            (1, Some(WidgetKind::Float), Some(part @ (PartKind::Title | PartKind::Edge(_)))) if self.is_enabled(h) => {
                self.float_press(h, part, lx, ly)
            }
            (1, Some(k), part) if k.is_view() && !matches!(part, Some(PartKind::Thumb(_) | PartKind::Track(_))) => {
                if !self.is_enabled(h) {
                    return true;
                }
                self.view_press(h, part, lx, ly)
            }
            (1, Some(k), Some(PartKind::Thumb(a))) if k.scrolls() && self.is_enabled(h) => {
                let st = self.scroll_state(h).expect("a scroll box");
                let (t, _) = st.thumb(a, self.theme.scrollbar_width);
                Some(Drag::Thumb { scroll: h, axis: a, grab: [lx, ly][a] - t })
            }
            (1, Some(k), Some(PartKind::Track(a))) if k.scrolls() && self.is_enabled(h) => {
                let st = self.scroll_state(h).expect("a scroll box");
                let (t, _) = st.thumb(a, self.theme.scrollbar_width);
                let dir = if [lx, ly][a] < t { -1.0 } else { 1.0 };
                let (cur, page) = (st.offset[a], st.view_len(a));
                self.user_scroll(h, a, cur + dir * page);
                None
            }
            _ => {
                // Panning: a left press on something that is not a control, or a middle press anywhere.
                let pan = (button == 1 && !self.interactive(h) && self.part_at(h, x, y).is_none()) || button == 2;
                let sc = self
                    .up_from(h)
                    .find(|&w| self.scrolls(w) && self.is_enabled(w))
                    .filter(|&w| self.scroll_state(w).is_ok_and(|st| st.bars[0] || st.bars[1]));
                match sc {
                    Some(sc) if pan => Some(Drag::Pan { scroll: sc, button, last: (x, y) }),
                    _ => return matches!(self.part_at(h, x, y), Some(PartKind::Track(_))),
                }
            }
        };
        if let Some(d) = drag {
            self.drag = Some(d);
            self.capture = Some(d.widget());
            self.draw_dirty = true;
        }
        true
    }

    /// The pointer moved to (x, y) while a panel part is held.
    pub(super) fn drag_to(&mut self, x: i32, y: i32) {
        let Some(d) = self.drag else { return };
        let s = self.scale;
        let p = [x as f32 / s, y as f32 / s];
        match d {
            Drag::Bar { split, bar, grab } => {
                if let Some(a) = self.split_orientation(split).map(|o| o.axis()) {
                    self.move_bar(split, bar, p[a] - grab);
                }
            }
            Drag::Tab { tabs, page } => self.tab_drag_to(tabs, page, p),
            Drag::Column { table, column, grab } => self.column_drag_to(table, column, grab, p[0]),
            Drag::Text { widget } => self.text_drag(widget, x, y),
            Drag::View { view } => self.view_drag_to(view, p),
            Drag::Dock { .. } | Drag::FloatSize { .. } => self.dock_drag_to(d, p),
            Drag::Thumb { scroll, axis: a, grab } => {
                let Ok(st) = self.scroll_state(scroll) else { return };
                let (t0, t1) = st.track[a];
                let (_, len) = st.thumb(a, self.theme.scrollbar_width);
                let room = t1 - t0 - len;
                let frac = if room > 0.0 { ((p[a] - grab - t0) / room).clamp(0.0, 1.0) } else { 0.0 };
                let target = frac * st.max_offset(a);
                self.user_scroll(scroll, a, target);
            }
            Drag::Pan { scroll, button, last } => {
                let delta = [(x - last.0) as f32 / s, (y - last.1) as f32 / s];
                for (a, &dl) in delta.iter().enumerate() {
                    if let Ok(st) = self.scroll_state(scroll) {
                        let cur = st.offset[a];
                        self.user_scroll(scroll, a, cur - dl);
                    }
                }
                self.drag = Some(Drag::Pan { scroll, button, last: (x, y) });
            }
        }
    }

    /// Where a widget shows that it has focus: a split's active bar, the selected tab header, or the whole widget.
    pub(super) fn focus_rect(&self, id: WidgetId) -> Option<Rect> {
        let n = self.node(id).ok().filter(|n| n.shown)?;
        match &n.content {
            Content::Split(sp) => {
                let bars = n.parts.len();
                let active = PartKind::Bar(sp.active.min(bars.saturating_sub(1)));
                n.parts.iter().find(|p| p.kind == active).map(|p| p.rect)
            }
            Content::Tabs(_) => self.selected_tab(id).and_then(|p| self.tab_rect(p)),
            Content::Label(_) => self.link_focus_rect(id).or(Some(n.rect)),
            _ => Some(n.rect),
        }
    }

    /// Whether a part is hovered (under the pointer, nothing else held) or held.
    pub(super) fn part_state(&self, id: WidgetId, part: PartKind) -> (bool, bool) {
        let held = match self.drag {
            Some(Drag::Bar { split, bar, .. }) => split == id && part == PartKind::Bar(bar),
            Some(Drag::Tab { tabs, page }) => tabs == id && part == PartKind::Tab(page),
            Some(Drag::Thumb { scroll, axis, .. }) => scroll == id && part == PartKind::Thumb(axis),
            _ => false,
        };
        (self.hover_part == Some((id, part)), held)
    }
}
