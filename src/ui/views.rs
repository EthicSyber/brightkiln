//! Virtualized views: lists, trees and tables. Rows come from the app's [`RowSource`]; only the rows that show are
//! asked for and kept (in a cache that recycles their buffers as the view scrolls), so a view of a million rows costs
//! no more than one of fifty. Layout is in `arrange` here (called from `layout.rs`), drawing in `draw` here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::panels::{Drag, Part, PartKind, ScrollState};
use super::{check, Content, ImageId, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::actions::Mods;
use crate::keys::{
    BK_K_A, BK_K_DOWN, BK_K_END, BK_K_HOME, BK_K_KP_ENTER, BK_K_LEFT, BK_K_PAGEDOWN, BK_K_PAGEUP, BK_K_RETURN,
    BK_K_RIGHT, BK_K_SPACE, BK_K_UP,
};
use crate::surface::Rect;

mod gesture;
mod thumbs;
pub(crate) use thumbs::shrink_rgba;

/// The deepest a tree goes (deeper rows are not shown), so a source that loops cannot hang the view.
const MAX_DEPTH: usize = 256;
/// The most rows a view shows.
const MAX_ROWS: usize = 1 << 26;
/// The narrowest a table column gets, in logical pixels.
const MIN_COLUMN: f32 = 16.0;
/// A list's or tree's `Fit` width, and how many rows a `Fit` height shows at most.
const FIT_WIDTH: f32 = 200.0;
const FIT_ROWS: usize = 10;
/// The longest time between two presses on one row that makes a double click, in seconds of [`Ui::step`].
const DOUBLE_CLICK: f64 = 0.5;
/// How far Left and Right scroll a table sideways, in logical pixels.
const SIDE_STEP: f32 = 40.0;
/// Half the width of the band around a column's right edge that resizes it, in logical pixels.
const EDGE_GRAB: f32 = 3.0;

/// How a view's rows are selected ([`Ui::set_selection_mode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    /// Nothing is selected; the cursor still moves and Enter or a double click still submits.
    None,
    /// One row at most: the one clicked or moved to.
    Single,
    /// Any rows: Ctrl+click (or Cmd+click) toggles one, Shift+click and Shift+arrows select a range, Space toggles
    /// the cursor's row, Ctrl+A selects all.
    Multi,
}

/// One row of a view, as a [`RowSource`] fills it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewRow {
    /// What names the row: unique in the view and stable while the data does not change. Selection, the cursor
    /// and expanded rows are kept by key. It comes set to the row's index among its siblings.
    pub key: u64,
    /// The text of each column (a list or tree shows the first).
    pub cells: Vec<String>,
    /// An image drawn before the first cell, as tall as the text.
    pub icon: Option<ImageId>,
    /// A check box drawn before the first cell (and the icon), checked or not; a click on it (or Space) queues
    /// [`UiEventKind::Toggled`].
    pub check: Option<bool>,
    /// Whether the row has children it can be expanded to show (trees and tables).
    pub has_children: bool,
    /// Whether the user may drag the row to another place among its siblings (0.34): the view queues
    /// [`UiEventKind::RowMoved`] and the app moves it in its data.
    pub movable: bool,
    /// Whether other rows may be dropped into this one (a folder or a group; 0.34), in a tree whose rows may
    /// move anywhere ([`Ui::set_rows_move_anywhere`]).
    pub holds_rows: bool,
    /// Whether the row's text is drawn dimmed, as a disabled row's (steps undone in a history list, say; 0.34
    /// 5a3). It is still selected and clicked as any row.
    pub dim: bool,
}

impl ViewRow {
    /// Add a cell's text (the next column).
    pub fn cell(&mut self, text: &str) -> &mut Self {
        self.cells.push(text.to_string());
        self
    }

    fn reset(&mut self, index: usize) {
        self.key = index as u64;
        self.cells.clear();
        self.icon = None;
        self.check = None;
        self.has_children = false;
        self.movable = false;
        self.holds_rows = false;
        self.dim = false;
    }
}

/// Where a view's rows come from: the app's data, asked for only as far as it shows. `parent` is `None` for the top
/// level and a row's key for its children (a list asks only for the top level). The view asks again after
/// [`Ui::view_invalidate`]; between those calls the answers must not change.
///
/// The calls run during [`Ui::layout`] (and the input calls that need a row), with the `Ui` busy: they cannot use
/// it.
pub trait RowSource: Send {
    /// How many rows `parent` has.
    fn count(&mut self, parent: Option<u64>) -> usize;

    /// Fill row `index` of `parent` (it comes cleared, its key set to `index`).
    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow);

    /// The key of row `index` of `parent` (the one [`RowSource::row`] gives). By default it fills the row and reads
    /// its key; give a quicker one when making rows is slow.
    fn key(&mut self, parent: Option<u64>, index: usize) -> u64 {
        let mut row = ViewRow::default();
        row.reset(index);
        self.row(parent, index, &mut row);
        row.key
    }

    /// The parent of the row with this key (`None` at the top level). Trees and tables with children must give it;
    /// by default every row is at the top level.
    fn parent(&mut self, key: u64) -> Option<u64> {
        let _ = key;
        None
    }

    /// The index among its siblings (the children of `parent`) of the row with this key, if there is one. By
    /// default it looks at index `key` first and then at every row in turn.
    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        let n = self.count(parent);
        if key < n as u64 && self.key(parent, key as usize) == key {
            return Some(key as usize);
        }
        (0..n).find(|&i| self.key(parent, i) == key)
    }

    /// Type-ahead find (0.34): the index of the first top-level row from `from` on, wrapping round to the
    /// start, whose first cell begins with `prefix`, case ignored (`prefix` comes lowercased by
    /// [`char::to_lowercase`]; compare with [`starts_with_folded`], which since 0.36 also takes accents typed
    /// differently as the same). By default it fills each row in turn; give a
    /// quicker one for large sources. Only asked while the view shows the top level alone, in order (lists, grids,
    /// tables and trees with nothing expanded).
    fn find_prefix(&mut self, prefix: &str, from: usize) -> Option<usize> {
        let n = self.count(None);
        let mut row = ViewRow::default();
        (from.min(n)..n).chain(0..from.min(n)).find(|&i| {
            row.reset(i);
            self.row(None, i, &mut row);
            row.cells.first().is_some_and(|c| starts_with_folded(c, prefix))
        })
    }
}

/// Whether `text` begins with `prefix`, whatever the case and however accents were typed: the rule of type-ahead find
/// in views ([`RowSource::find_prefix`]), as [`unicode::find`](crate::unicode::find) matches (since 0.36; before, by
/// [`char::to_lowercase`] alone, with `prefix` given lowercased).
///
/// ```
/// use brightkiln::ui::starts_with_folded;
/// assert!(starts_with_folded("Éclair.PNG", "écl"));
/// assert!(starts_with_folded("E\u{301}clair.PNG", "ÉCL")); // as macOS's file names may have it
/// assert!(starts_with_folded("Straße", "strass") && !starts_with_folded("Éclair.PNG", "e"));
/// assert!(starts_with_folded("anything", ""));
/// ```
pub fn starts_with_folded(text: &str, prefix: &str) -> bool {
    crate::unicode::match_prefix(text, prefix).is_some()
}

/// The source of a view that has none: no rows.
struct Empty;

impl RowSource for Empty {
    fn count(&mut self, _: Option<u64>) -> usize {
        0
    }
    fn row(&mut self, _: Option<u64>, _: usize, _: &mut ViewRow) {}
}

/// A run of shown rows: `len` siblings of `parent` from index `first`, at shown position `start`.
#[derive(Clone, Copy, Debug)]
struct Seg {
    start: usize,
    parent: Option<u64>,
    first: usize,
    len: usize,
    depth: usize,
}

/// A table column.
#[derive(Clone, Debug)]
pub(super) struct Column {
    pub title: String,
    pub size: Size,
    /// As of the last layout (logical): its start in the content and its width.
    pub x: f32,
    pub width: f32,
}

/// A cached row: its shown position, data and place in the tree.
#[derive(Clone, Debug)]
struct Shown {
    row: ViewRow,
    parent: Option<u64>,
    depth: usize,
}

/// How a cursor move changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    /// Select just the cursor's row (in single and multiple modes).
    Select,
    /// Select from the anchor to the cursor (multiple mode; single mode selects the row).
    Extend,
    /// Toggle the cursor's row (multiple mode; single mode selects it).
    Toggle,
    /// Move the cursor only.
    Only,
}

#[derive(Clone, Debug)]
pub(super) struct ViewState {
    pub kind: WidgetKind,
    pub mode: SelectionMode,
    pub scroll: ScrollState,
    pub columns: Vec<Column>,
    pub sort: Option<(usize, bool)>,
    expanded: BTreeSet<u64>,
    selection: BTreeSet<u64>,
    /// The cursor's and anchor's keys, with their last known shown positions.
    cursor: Option<(u64, usize)>,
    anchor: Option<(u64, usize)>,
    segs: Vec<Seg>,
    total: usize,
    flat_dirty: bool,
    /// Cached rows: consecutive shown positions from `base`.
    rows: VecDeque<Shown>,
    base: usize,
    rows_dirty: bool,
    spare: Vec<ViewRow>,
    /// As of the last layout (logical): row height, header box (x0, y0, x1, y1), text height of rows.
    pub row_h: f32,
    pub header: [f32; 4],
    pub text_h: f32,
    /// Whether rows keep room for an expander before their first cell (trees; tables with rows with children).
    pub slot: bool,
    last_press: Option<(f64, u64)>,
    /// Items per row (1 but in thumbnail grids) and the distance from one row's top to the next (logical).
    cols: usize,
    pitch: f32,
    /// A thumbnail grid's settings, copies and layout.
    grid: Option<Box<thumbs::Grid>>,
    /// Type-ahead find: the text typed so far and when it was last typed to ([`Ui::time`]).
    typed: String,
    typed_at: f64,
    /// A press that may become a drag (a rubber band, a row moved), or the drag under way.
    gesture: Option<Box<gesture::Gesture>>,
    /// Whether movable rows may be dropped under another parent (0.34).
    anywhere: bool,
    /// Rows may be dragged out of the view (0.36).
    pub(super) out: bool,
}

impl ViewState {
    fn new(kind: WidgetKind) -> Self {
        Self {
            kind,
            mode: if kind == WidgetKind::Thumbnails { SelectionMode::Multi } else { SelectionMode::Single },
            scroll: ScrollState { axes: [kind == WidgetKind::Table, true], ..ScrollState::default() },
            columns: Vec::new(),
            sort: None,
            expanded: BTreeSet::new(),
            selection: BTreeSet::new(),
            cursor: None,
            anchor: None,
            segs: Vec::new(),
            total: 0,
            flat_dirty: true,
            rows: VecDeque::new(),
            base: 0,
            rows_dirty: true,
            spare: Vec::new(),
            row_h: 1.0,
            header: [0.0; 4],
            text_h: 0.0,
            slot: false,
            last_press: None,
            cols: 1,
            pitch: 1.0,
            grid: (kind == WidgetKind::Thumbnails).then(|| Box::new(thumbs::Grid::new())),
            typed: String::new(),
            typed_at: 0.0,
            gesture: None,
            anywhere: false,
            out: false,
        }
    }

    fn tree(&self) -> bool {
        matches!(self.kind, WidgetKind::Tree | WidgetKind::Table)
    }

    fn parent_of(&self, src: &mut dyn RowSource, key: u64) -> Option<u64> {
        if self.tree() {
            src.parent(key)
        } else {
            None
        }
    }

    /// Work out which rows show, in order, from the source and the expanded rows; then find the cursor again.
    fn flatten(&mut self, src: &mut dyn RowSource) {
        self.segs.clear();
        self.total = 0;
        self.flat_dirty = false;
        self.rows_dirty = true;
        let mut groups: BTreeMap<Option<u64>, Vec<u64>> = BTreeMap::new();
        if self.tree() {
            for &k in &self.expanded {
                let p = src.parent(k);
                if p != Some(k) {
                    groups.entry(p).or_default().push(k);
                }
            }
        }
        struct Frame {
            parent: Option<u64>,
            depth: usize,
            n: usize,
            pos: usize,
            open: Vec<(usize, u64)>, // expanded children: (index, key), by index
            next: usize,
        }
        let frame = |src: &mut dyn RowSource, parent: Option<u64>, depth: usize| {
            let n = src.count(parent).min(MAX_ROWS);
            let mut open: Vec<(usize, u64)> = groups
                .get(&parent)
                .map(|ks| ks.iter().filter_map(|&k| src.find(parent, k).filter(|&i| i < n).map(|i| (i, k))).collect())
                .unwrap_or_default();
            open.sort_unstable();
            open.dedup_by_key(|e| e.0);
            Frame { parent, depth, n, pos: 0, open, next: 0 }
        };
        let mut stack = vec![frame(src, None, 0)];
        while self.total < MAX_ROWS {
            let Some(f) = stack.last_mut() else { break };
            let (parent, depth) = (f.parent, f.depth);
            if f.next < f.open.len() {
                let (idx, key) = f.open[f.next];
                f.next += 1;
                let from = f.pos;
                f.pos = idx + 1;
                self.emit(parent, from, idx + 1 - from, depth);
                let looped = stack.iter().any(|g| g.parent == Some(key));
                if depth + 1 < MAX_DEPTH && !looped {
                    let child = frame(src, Some(key), depth + 1);
                    stack.push(child);
                }
            } else {
                let (from, n) = (f.pos, f.n);
                self.emit(parent, from, n - from, depth);
                stack.pop();
            }
        }
        // The cursor: where its row is now, else its nearest shown ancestor, else the same position.
        if let Some((key, hint)) = self.cursor {
            self.cursor = self.refind(src, key, hint);
        }
        if let Some((key, hint)) = self.anchor {
            self.anchor = self.flat_of(src, key).map(|f| (key, f)).or(self.cursor).or(Some((key, hint)));
        }
    }

    fn emit(&mut self, parent: Option<u64>, first: usize, len: usize, depth: usize) {
        let len = len.min(MAX_ROWS - self.total);
        if len > 0 {
            self.segs.push(Seg { start: self.total, parent, first, len, depth });
            self.total += len;
        }
    }

    fn refind(&mut self, src: &mut dyn RowSource, key: u64, hint: usize) -> Option<(u64, usize)> {
        if let Some(f) = self.flat_of(src, key) {
            return Some((key, f));
        }
        let mut k = key;
        for _ in 0..MAX_DEPTH {
            let Some(p) = self.parent_of(src, k) else { break };
            if let Some(f) = self.flat_of(src, p) {
                return Some((p, f));
            }
            k = p;
        }
        let f = hint.min(self.total.checked_sub(1)?);
        Some((self.key_at(src, f)?, f))
    }

    /// The parent, index among siblings and depth of the row at a shown position.
    fn pos_of(&self, flat: usize) -> Option<(Option<u64>, usize, usize)> {
        if flat >= self.total {
            return None;
        }
        let s = self.segs[self.segs.partition_point(|s| s.start <= flat) - 1];
        Some((s.parent, s.first + flat - s.start, s.depth))
    }

    /// The shown position of the row with this key (`None` if it is gone or inside a collapsed row).
    fn flat_of(&self, src: &mut dyn RowSource, key: u64) -> Option<usize> {
        let p = self.parent_of(src, key);
        let idx = src.find(p, key)?;
        self.segs
            .iter()
            .find(|s| s.parent == p && (s.first..s.first + s.len).contains(&idx))
            .map(|s| s.start + idx - s.first)
    }

    fn cached(&self, flat: usize) -> Option<&Shown> {
        if self.rows_dirty || flat < self.base {
            return None;
        }
        self.rows.get(flat - self.base)
    }

    fn key_at(&self, src: &mut dyn RowSource, flat: usize) -> Option<u64> {
        if let Some(s) = self.cached(flat) {
            return Some(s.row.key);
        }
        let (p, i, _) = self.pos_of(flat)?;
        Some(src.key(p, i))
    }

    fn fetch(&self, src: &mut dyn RowSource, flat: usize, mut row: ViewRow) -> Option<Shown> {
        let (parent, i, depth) = self.pos_of(flat)?;
        row.reset(i);
        src.row(parent, i, &mut row);
        if !self.tree() {
            row.has_children = false;
        }
        Some(Shown { row, parent, depth })
    }

    fn row_at(&self, src: &mut dyn RowSource, flat: usize) -> Option<Shown> {
        match self.cached(flat) {
            Some(s) => Some(s.clone()),
            None => self.fetch(src, flat, ViewRow::default()),
        }
    }

    /// Keep the rows at shown positions `a..b` cached, asking the source only for those not cached yet.
    fn fill(&mut self, src: &mut dyn RowSource, a: usize, b: usize) {
        let (a, b) = (a.min(self.total), b.min(self.total));
        let end = self.base + self.rows.len();
        if self.rows_dirty || b <= self.base || a >= end || a >= b {
            self.spare.extend(self.rows.drain(..).map(|s| s.row));
            self.base = a;
            self.rows_dirty = false;
        }
        while self.base < a && !self.rows.is_empty() {
            self.spare.extend(self.rows.pop_front().map(|s| s.row));
            self.base += 1;
        }
        while self.base + self.rows.len() > b {
            self.spare.extend(self.rows.pop_back().map(|s| s.row));
        }
        if self.rows.is_empty() {
            self.base = a;
        }
        while self.base > a {
            let row = self.spare.pop().unwrap_or_default();
            let Some(s) = self.fetch(src, self.base - 1, row) else { break };
            self.rows.push_front(s);
            self.base -= 1;
        }
        while self.base + self.rows.len() < b {
            let row = self.spare.pop().unwrap_or_default();
            let Some(s) = self.fetch(src, self.base + self.rows.len(), row) else { break };
            self.rows.push_back(s);
        }
        self.spare.truncate(64);
    }

    fn keys_in(&self, src: &mut dyn RowSource, a: usize, b: usize) -> BTreeSet<u64> {
        (a.min(b)..=a.max(b)).filter_map(|f| self.key_at(src, f)).collect()
    }

    /// Move the cursor to a shown position, changing the selection as `pick` says. Whether the selection changed.
    fn move_to(&mut self, src: &mut dyn RowSource, flat: usize, pick: Pick) -> bool {
        let Some(last) = self.total.checked_sub(1) else { return false };
        let flat = flat.min(last);
        let Some(key) = self.key_at(src, flat) else { return false };
        let old = self.cursor;
        self.cursor = Some((key, flat));
        let before = self.selection.clone();
        match (self.mode, pick) {
            (SelectionMode::None, _) | (_, Pick::Only) => {}
            (SelectionMode::Single, _) => self.selection = BTreeSet::from([key]),
            (SelectionMode::Multi, Pick::Select) => {
                self.selection = BTreeSet::from([key]);
                self.anchor = self.cursor;
            }
            (SelectionMode::Multi, Pick::Toggle) => {
                if !self.selection.remove(&key) {
                    self.selection.insert(key);
                }
                self.anchor = self.cursor;
            }
            (SelectionMode::Multi, Pick::Extend) => {
                if self.anchor.is_none() {
                    self.anchor = old.or(self.cursor);
                }
                let from = self.anchor.map_or(flat, |a| a.1.min(last));
                self.selection = self.keys_in(src, from, flat);
            }
        }
        if pick == Pick::Only && self.mode == SelectionMode::Multi && self.anchor.is_none() {
            self.anchor = self.cursor;
        }
        // Scroll the row into view.
        let row = (flat / self.cols.max(1)) as f64;
        let (top, h) = (row * self.pitch as f64, self.row_h as f64);
        let view = (self.scroll.view[3] - self.scroll.view[1]) as f64;
        let off = self.scroll.offset[1] as f64;
        if top < off {
            self.scroll.offset[1] = top as f32;
        } else if top + h > off + view {
            self.scroll.offset[1] = (top + h - view).max(0.0) as f32;
        }
        self.selection != before
    }
}

impl Ui {
    fn add_view(&mut self, parent: WidgetId, kind: WidgetKind) -> Result<WidgetId, UiError> {
        self.add(parent, Content::View(Box::new(ViewState::new(kind))))
    }

    /// Add a list: rows of text from a [`RowSource`] ([`Ui::set_view_source`]), of which only those that show are
    /// asked for and drawn, so it may hold millions. It scrolls itself (the wheel, its scrollbar, dragging with the
    /// middle button) and takes focus. The user picks rows ([`SelectionMode`]; the selection, kept by key, is
    /// [`Ui::selection`]): a click selects one, the arrow keys, Home, End, Page Up and Page Down move the cursor (with
    /// Shift they select a range, with Ctrl they move only the cursor), and Enter or a double click (timed by
    /// [`Ui::step`]) submits the cursor's row. Changes come as [`UiEventKind::Changed`] (the selection),
    /// [`UiEventKind::Submitted`] (read [`Ui::view_cursor`]) and [`UiEventKind::Scrolled`].
    ///
    /// Typing while it has focus finds a row (type-ahead): the cursor goes to the first row from it whose first cell
    /// begins with what was typed, case ignored (the same letter again steps on through the rows starting with it);
    /// a pause of a second ([`Ui::step`]) starts again. In views that select several, dragging from empty space, or
    /// from a row past its text, draws a rubber band selecting what it meets (Shift adds to the selection, Ctrl
    /// toggles; Escape puts it back; the view scrolls while the pointer is past its top or bottom), and rows marked
    /// [`ViewRow::movable`] can be dragged among their siblings ([`UiEventKind::RowMoved`]). All rows are as tall as
    /// the `row` style's text plus its padding; with `Fit` sizes a view asks for 200 logical pixels across and up to
    /// ten rows down. Rows are drawn in the theme's `row` style (selected rows pressed, the row under the pointer
    /// hovered, the cursor's row outlined in its state's border colour while the view has focus), inside the `view`
    /// style.
    ///
    /// ```
    /// use brightkiln::ui::{RowSource, Size, Ui, UiEventKind, ViewRow};
    /// struct Names(Vec<String>);
    /// impl RowSource for Names {
    ///     fn count(&mut self, _parent: Option<u64>) -> usize {
    ///         self.0.len()
    ///     }
    ///     fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
    ///         row.cell(&self.0[index]); // the key stays the index
    ///     }
    /// }
    /// let mut ui = Ui::new(320, 240);
    /// let list = ui.add_list(ui.root()).unwrap();
    /// ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// ui.set_view_source(list, Box::new(Names((0..100_000).map(|i| format!("Item {i}")).collect()))).unwrap();
    /// ui.layout();
    /// assert_eq!(ui.view_row_count(list), Some(100_000));
    /// let r = ui.rect(list).unwrap();
    /// ui.pointer_button(1, true, r.x + 20, r.y + 30); // the second row
    /// ui.pointer_button(1, false, r.x + 20, r.y + 30);
    /// assert_eq!(ui.selection(list), Some(vec![1]));
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Changed));
    /// ```
    pub fn add_list(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add_view(parent, WidgetKind::List)
    }

    /// Add a tree: a list ([`Ui::add_list`]) whose rows may have children ([`ViewRow::has_children`], with
    /// [`RowSource::parent`]), shown indented under them (by the theme's `tree_indent`) while they are expanded.
    /// A row with children has a box before it that expands or collapses it when clicked; Right expands the
    /// cursor's row (or moves into it), Left collapses it (or moves to its parent). Expanded rows are kept by key
    /// ([`Ui::set_expanded`]); each change the user makes queues [`UiEventKind::Expanded`] or
    /// [`UiEventKind::Collapsed`] (so children can be loaded when first needed). Only the expanded rows' children
    /// are counted, and only the rows that show are made.
    ///
    /// ```
    /// use brightkiln::ui::{RowSource, Size, Ui, ViewRow};
    /// // Folders 0..10 with ten files each: a folder's key is its number, a file's is 100 + 10 * folder + file.
    /// struct Files;
    /// impl RowSource for Files {
    ///     fn count(&mut self, parent: Option<u64>) -> usize {
    ///         match parent {
    ///             None => 10,
    ///             Some(k) if k < 10 => 10,
    ///             Some(_) => 0,
    ///         }
    ///     }
    ///     fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
    ///         match parent {
    ///             None => {
    ///                 row.cell(&format!("Folder {index}")).has_children = true;
    ///             }
    ///             Some(f) => {
    ///                 row.key = 100 + 10 * f + index as u64;
    ///                 row.cell(&format!("File {index}"));
    ///             }
    ///         }
    ///     }
    ///     fn parent(&mut self, key: u64) -> Option<u64> {
    ///         (key >= 100).then(|| (key - 100) / 10)
    ///     }
    ///     fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
    ///         match parent {
    ///             None => (key < 10).then_some(key as usize),
    ///             Some(f) => (key >= 100 + 10 * f && key < 110 + 10 * f).then(|| (key - 100 - 10 * f) as usize),
    ///         }
    ///     }
    /// }
    /// let mut ui = Ui::new(320, 240);
    /// let tree = ui.add_tree(ui.root()).unwrap();
    /// ui.set_size(tree, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// ui.set_view_source(tree, Box::new(Files)).unwrap();
    /// ui.set_expanded(tree, 3, true).unwrap();
    /// assert_eq!(ui.view_row_count(tree), Some(20));
    /// assert_eq!(ui.view_row_at(tree, 4), Some(130)); // folder 3's first file, under it
    /// ```
    pub fn add_tree(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add_view(parent, WidgetKind::Tree)
    }

    /// Add a table: a tree ([`Ui::add_tree`]; a source with no children makes it flat) whose rows show their cells
    /// in columns ([`Ui::add_table_column`]) under a header (the first column keeps room for expander boxes only
    /// while rows with children show). Dragging the edge between two headers resizes a column
    /// (queuing [`UiEventKind::ColumnResized`]); clicking a header queues [`UiEventKind::Sorted`] and shows an arrow
    /// in it: sort your data and call [`Ui::view_invalidate`] (the view does not hold the data, so it cannot sort it).
    /// Columns wider than the table scroll sideways (also with Left and Right). The header is drawn in the theme's
    /// `column_header` style (the sorted column pressed).
    ///
    /// ```
    /// use brightkiln::ui::{RowSource, Size, Ui, UiEventKind, ViewRow};
    /// struct Scores(Vec<(String, u32)>);
    /// impl RowSource for Scores {
    ///     fn count(&mut self, _parent: Option<u64>) -> usize {
    ///         self.0.len()
    ///     }
    ///     fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
    ///         let (name, score) = &self.0[index];
    ///         row.cell(name).cell(&score.to_string());
    ///     }
    /// }
    /// let mut ui = Ui::new(400, 200);
    /// let table = ui.add_table(ui.root()).unwrap();
    /// ui.set_size(table, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// ui.add_table_column(table, "Name", Size::Fill(1.0)).unwrap();
    /// ui.add_table_column(table, "Score", Size::Fixed(80.0)).unwrap();
    /// ui.set_view_source(table, Box::new(Scores(vec![("Ada".into(), 7), ("Bo".into(), 9)]))).unwrap();
    /// ui.layout();
    /// let r = ui.rect(table).unwrap();
    /// ui.pointer_button(1, true, r.x + r.w - 40, r.y + 8); // the "Score" header
    /// ui.pointer_button(1, false, r.x + r.w - 40, r.y + 8);
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Sorted { column: 1, ascending: true }));
    /// assert_eq!(ui.sort_indicator(table), Some((1, true)));
    /// ```
    pub fn add_table(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add_view(parent, WidgetKind::Table)
    }

    fn view(&self, id: WidgetId) -> Result<&ViewState, UiError> {
        match &self.node(id)?.content {
            Content::View(v) => Ok(v),
            _ => Err(UiError::WrongKind),
        }
    }

    fn table(&self, id: WidgetId) -> Result<&ViewState, UiError> {
        self.view(id).and_then(|v| if v.kind == WidgetKind::Table { Ok(v) } else { Err(UiError::WrongKind) })
    }

    /// Run `f` on a view's state and its source (rows worked out first, if they need to be).
    fn with_view<R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(&mut ViewState, &mut dyn RowSource) -> R,
    ) -> Result<R, UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        let n = self.nodes.get_mut(i).and_then(|n| n.as_mut()).ok_or(UiError::NoSuchWidget)?;
        let Content::View(st) = &mut n.content else { return Err(UiError::WrongKind) };
        let mut empty = Empty;
        let src: &mut dyn RowSource = match self.view_sources.get_mut(&id) {
            Some(b) => &mut **b,
            None => &mut empty,
        };
        if st.flat_dirty {
            st.flatten(src);
        }
        Ok(f(st, src))
    }

    /// Give a list, tree or table its rows (replacing any source it had). The view asks it again for everything.
    pub fn set_view_source(&mut self, id: WidgetId, source: Box<dyn RowSource>) -> Result<(), UiError> {
        self.view(id)?;
        self.view_sources.insert(id, source);
        self.view_invalidate(id)
    }

    /// Take a view's source back (it then shows no rows until it gets one).
    pub fn take_view_source(&mut self, id: WidgetId) -> Result<Option<Box<dyn RowSource>>, UiError> {
        self.view(id)?;
        let src = self.view_sources.remove(&id);
        self.view_invalidate(id)?;
        Ok(src)
    }

    /// The data changed: the view asks its source again for the counts and the rows that show. The selection,
    /// cursor and expanded rows stay (by key); a cursor whose row is gone moves to its nearest shown ancestor or the
    /// same position.
    pub fn view_invalidate(&mut self, id: WidgetId) -> Result<(), UiError> {
        let i = (id.0 as usize).wrapping_sub(1);
        match self.nodes.get_mut(i).and_then(|n| n.as_mut()).map(|n| &mut n.content) {
            Some(Content::View(v)) => {
                v.flat_dirty = true;
                v.rows_dirty = true;
            }
            Some(_) => return Err(UiError::WrongKind),
            None => return Err(UiError::NoSuchWidget),
        }
        self.layout_dirty = true;
        Ok(())
    }

    /// How many rows a view shows (expanded rows' children included), asking its source if it changed.
    pub fn view_row_count(&mut self, id: WidgetId) -> Option<usize> {
        self.with_view(id, |v, _| v.total).ok()
    }

    /// The key of the row shown at position `index` (from 0, top to bottom), if there is one.
    pub fn view_row_at(&mut self, id: WidgetId, index: usize) -> Option<u64> {
        self.with_view(id, |v, src| v.key_at(src, index)).ok().flatten()
    }

    /// Where the row with this key shows (its position from 0), if it does (`None` inside a collapsed row).
    pub fn view_row_index(&mut self, id: WidgetId, key: u64) -> Option<usize> {
        self.with_view(id, |v, src| v.flat_of(src, key)).ok().flatten()
    }

    /// The key of the row at (x, y) in physical pixels, as of the last layout (for context menus and drops).
    pub fn view_row_at_point(&self, id: WidgetId, x: i32, y: i32) -> Option<u64> {
        match self.part_at(id, x, y)? {
            PartKind::Row(f) | PartKind::Expander(f) | PartKind::RowCheck(f) => self.view(id).ok()?.cached(f),
            _ => None,
        }
        .map(|s| s.row.key)
    }

    /// How rows are selected ([`SelectionMode::Single`] at first). Changing it keeps at most what the new mode
    /// allows (none, or the cursor's row); no event is queued.
    pub fn set_selection_mode(&mut self, id: WidgetId, mode: SelectionMode) -> Result<(), UiError> {
        self.with_view(id, |v, _| {
            v.mode = mode;
            match mode {
                SelectionMode::None => v.selection.clear(),
                SelectionMode::Single if v.selection.len() > 1 => {
                    let keep = v.cursor.map(|c| c.0).filter(|k| v.selection.contains(k));
                    v.selection = keep.into_iter().collect();
                }
                _ => {}
            }
        })?;
        self.draw_dirty = true;
        Ok(())
    }

    /// Whether a tree's movable rows may be dragged anywhere (0.34): between any two rows, or into a row that
    /// holds rows ([`ViewRow::holds_rows`]), but never into themselves or a row under them. A move under another
    /// parent queues [`UiEventKind::RowMovedTo`]; one among its siblings still queues [`UiEventKind::RowMoved`].
    /// Off at first (rows move among their siblings only). Only trees and tables take it.
    pub fn set_rows_move_anywhere(&mut self, id: WidgetId, on: bool) -> Result<(), UiError> {
        if !matches!(self.kind(id), Some(WidgetKind::Tree | WidgetKind::Table)) {
            return Err(UiError::WrongKind);
        }
        self.with_view(id, |v, _| v.anywhere = on)
    }

    /// Whether a tree's rows may move anywhere ([`Ui::set_rows_move_anywhere`]).
    pub fn rows_move_anywhere(&self, id: WidgetId) -> bool {
        self.view(id).is_ok_and(|v| v.anywhere)
    }

    /// Whether a view's rows (a grid's items) may be dragged out of it (0.36): a press on one that becomes a drag
    /// queues [`UiEventKind::DragOut`], the selection being what is dragged (a press on a row not selected selects it
    /// as ever; one on a row of several selected keeps them until the button is released). Movable rows
    /// ([`ViewRow::movable`]) move instead; a drag from a row past its text, or from empty space, is still a rubber
    /// band. Off at first.
    pub fn set_rows_drag_out(&mut self, id: WidgetId, on: bool) -> Result<(), UiError> {
        self.with_view(id, |v, _| v.out = on)
    }

    /// Whether a view's rows may be dragged out of it ([`Ui::set_rows_drag_out`]).
    pub fn rows_drag_out(&self, id: WidgetId) -> bool {
        self.view(id).is_ok_and(|v| v.out)
    }

    /// A view's selection mode.
    pub fn selection_mode(&self, id: WidgetId) -> Option<SelectionMode> {
        self.view(id).ok().map(|v| v.mode)
    }

    /// The keys of the selected rows, in key order (rows inside collapsed rows included).
    pub fn selection(&self, id: WidgetId) -> Option<Vec<u64>> {
        self.view(id).ok().map(|v| v.selection.iter().copied().collect())
    }

    /// Whether the row with this key is selected.
    pub fn is_selected(&self, id: WidgetId, key: u64) -> bool {
        self.view(id).is_ok_and(|v| v.selection.contains(&key))
    }

    /// Select these rows (by key) and nothing else; more than one only in multiple mode, none in mode `None`.
    /// Keys need not show (or exist). No event is queued.
    pub fn set_selection(&mut self, id: WidgetId, keys: &[u64]) -> Result<(), UiError> {
        let mode = self.view(id)?.mode;
        let ok = match mode {
            SelectionMode::None => keys.is_empty(),
            SelectionMode::Single => keys.len() <= 1,
            SelectionMode::Multi => true,
        };
        check(ok, "more rows than the selection mode allows")?;
        self.with_view(id, |v, _| v.selection = keys.iter().copied().collect())?;
        self.draw_dirty = true;
        Ok(())
    }

    /// The key of the cursor's row (where keys act, and what Enter submits), if there is one.
    pub fn view_cursor(&mut self, id: WidgetId) -> Option<u64> {
        self.with_view(id, |v, _| v.cursor.map(|c| c.0)).ok().flatten()
    }

    /// Put the cursor on the row with this key (it must show) and scroll it into view, leaving the selection as it
    /// is. Queues nothing.
    pub fn set_view_cursor(&mut self, id: WidgetId, key: u64) -> Result<(), UiError> {
        let shown = self.with_view(id, |v, src| v.flat_of(src, key).map(|f| v.move_to(src, f, Pick::Only)))?;
        check(shown.is_some(), "the row must show (it is gone or inside a collapsed row)")?;
        self.layout_dirty = true;
        Ok(())
    }

    /// Scroll so the row with this key shows; whether it does (it may be inside a collapsed row, or gone).
    pub fn scroll_to_row(&mut self, id: WidgetId, key: u64) -> Result<bool, UiError> {
        let found = self.with_view(id, |v, src| {
            let Some(f) = v.flat_of(src, key) else { return false };
            let (cursor, anchor) = (v.cursor, v.anchor);
            v.move_to(src, f, Pick::Only);
            (v.cursor, v.anchor) = (cursor, anchor);
            true
        })?;
        self.layout_dirty = true;
        Ok(found)
    }

    /// Expand or collapse the row with this key (trees and tables; the key need not show yet, so a row and its
    /// ancestors can be expanded together). Queues nothing.
    pub fn set_expanded(&mut self, id: WidgetId, key: u64, expanded: bool) -> Result<(), UiError> {
        if !self.view(id)?.tree() {
            return Err(UiError::WrongKind);
        }
        self.expand(id, key, expanded, false);
        Ok(())
    }

    /// Whether the row with this key is expanded.
    pub fn is_expanded(&self, id: WidgetId, key: u64) -> bool {
        self.view(id).is_ok_and(|v| v.expanded.contains(&key))
    }

    fn expand(&mut self, id: WidgetId, key: u64, on: bool, user: bool) {
        let Ok(Content::View(v)) = self.node_mut(id).map(|n| &mut n.content) else { return };
        let changed = if on { v.expanded.insert(key) } else { v.expanded.remove(&key) };
        if changed {
            v.flat_dirty = true;
            self.layout_dirty = true;
            if user {
                let kind = if on { UiEventKind::Expanded { key } } else { UiEventKind::Collapsed { key } };
                self.push_event(UiEvent { widget: id, kind });
            }
        }
    }

    // ---- table columns

    /// Add a column to a table, after the others; returns its index (from 0). `Fixed` widths are logical pixels,
    /// `Fit` is the header's width and `Fill` columns share what is left by weight; none is narrower than 16.
    pub fn add_table_column(&mut self, table: WidgetId, title: &str, width: Size) -> Result<usize, UiError> {
        self.table(table)?;
        check(super::size_ok(width), "Fixed widths from 0 to 1e6, Fill weights above 0")?;
        let col = Column { title: title.to_string(), size: width, x: 0.0, width: 0.0 };
        let n = self.with_view(table, |v, _| {
            v.columns.push(col);
            v.columns.len() - 1
        })?;
        self.layout_dirty = true;
        Ok(n)
    }

    fn column_mut(&mut self, table: WidgetId, column: usize) -> Result<&mut Column, UiError> {
        self.table(table)?;
        let Ok(Content::View(v)) = self.node_mut(table).map(|n| &mut n.content) else { unreachable!() };
        v.columns.get_mut(column).ok_or(UiError::InvalidValue("no such column"))
    }

    /// Remove a table's column (later ones move down one index; a sort indicator on it goes).
    pub fn remove_table_column(&mut self, table: WidgetId, column: usize) -> Result<(), UiError> {
        self.column_mut(table, column)?;
        self.with_view(table, |v, _| {
            v.columns.remove(column);
            v.sort = match v.sort {
                Some((c, _)) if c == column => None,
                Some((c, up)) if c > column => Some((c - 1, up)),
                s => s,
            };
        })?;
        self.layout_dirty = true;
        Ok(())
    }

    /// How many columns a table has.
    pub fn table_column_count(&self, table: WidgetId) -> Option<usize> {
        self.table(table).ok().map(|v| v.columns.len())
    }

    /// Change a column's width rule (as in [`Ui::add_table_column`]).
    pub fn set_column_width(&mut self, table: WidgetId, column: usize, width: Size) -> Result<(), UiError> {
        check(super::size_ok(width), "Fixed widths from 0 to 1e6, Fill weights above 0")?;
        self.column_mut(table, column)?.size = width;
        self.layout_dirty = true;
        Ok(())
    }

    /// A column's width rule (a column the user resized is `Fixed`).
    pub fn column_size(&self, table: WidgetId, column: usize) -> Option<Size> {
        self.table(table).ok()?.columns.get(column).map(|c| c.size)
    }

    /// A column's width in logical pixels, as of the last layout.
    pub fn column_width(&self, table: WidgetId, column: usize) -> Option<f32> {
        self.table(table).ok()?.columns.get(column).map(|c| c.width)
    }

    /// Change a column's header title.
    pub fn set_column_title(&mut self, table: WidgetId, column: usize, title: &str) -> Result<(), UiError> {
        let c = self.column_mut(table, column)?;
        if c.title != title {
            c.title = title.to_string();
            self.layout_dirty = true;
        }
        Ok(())
    }

    /// A column's header title.
    pub fn column_title(&self, table: WidgetId, column: usize) -> Option<&str> {
        self.table(table).ok()?.columns.get(column).map(|c| c.title.as_str())
    }

    /// Show a sort arrow in a column's header (`Some((column, ascending))`), or none. Queues nothing.
    pub fn set_sort_indicator(&mut self, table: WidgetId, sort: Option<(usize, bool)>) -> Result<(), UiError> {
        let n = self.table(table)?.columns.len();
        check(sort.is_none_or(|(c, _)| c < n), "no such column")?;
        self.with_view(table, |v, _| v.sort = sort)?;
        self.draw_dirty = true;
        Ok(())
    }

    /// The column and direction a table shows as sorted, if any.
    pub fn sort_indicator(&self, table: WidgetId) -> Option<(usize, bool)> {
        self.table(table).ok()?.sort
    }

    // ---- layout

    /// Row and header metrics: (text height of rows, row height, header height, each column's `Fit` width).
    fn view_metrics(&mut self, id: WidgetId) -> (f32, f32, f32, Vec<f32>) {
        let n = self.node(id).expect("a live view");
        let (font, s) = (n.font.0 as usize - 1, self.scale);
        let titles: Vec<String> = match &n.content {
            Content::View(v) if v.kind == WidgetKind::Table => v.columns.iter().map(|c| c.title.clone()).collect(),
            _ => Vec::new(),
        };
        let (row, head) = (self.theme.row, self.theme.column_header);
        let f = &mut self.fonts[font];
        let text_h = f.measure("", row.text_px * s).1 as f32 / s;
        let row_h = (text_h + row.padding.top + row.padding.bottom).max(1.0);
        let head_text = f.measure("", head.text_px * s).1 as f32 / s;
        let header_h = if titles.is_empty() { 0.0 } else { head_text + head.padding.top + head.padding.bottom };
        let fits = titles
            .iter()
            .map(|t| f.measure(t, head.text_px * s).0 as f32 / s + head.padding.left + head.padding.right + head_text)
            .collect();
        (text_h, row_h, header_h, fits)
    }

    /// A view's content size for layout's measure pass (`fill`: whether each axis is `Fill`).
    pub(super) fn view_measure(&mut self, id: WidgetId, fill: [bool; 2]) -> [f32; 2] {
        if self.kind(id) == Some(WidgetKind::Thumbnails) {
            return self.grid_measure(id, fill);
        }
        let (_, row_h, header_h, fits) = self.view_metrics(id);
        self.with_view(id, |v, _| {
            let w = match v.kind {
                WidgetKind::Table if !fill[0] => v
                    .columns
                    .iter()
                    .zip(&fits)
                    .map(|(c, &fit)| match c.size {
                        Size::Fixed(w) => w.max(MIN_COLUMN),
                        _ => fit.max(MIN_COLUMN),
                    })
                    .sum(),
                _ if fill[0] => 0.0,
                _ => FIT_WIDTH,
            };
            let rows = if fill[1] { 1 } else { v.total.min(FIT_ROWS) };
            [w, header_h + rows as f32 * row_h]
        })
        .unwrap_or([0.0; 2])
    }

    /// Lay a view out in its rectangle: columns, scrollbars, the rows that show (asking the source for new ones)
    /// and the parts the pointer uses.
    pub(super) fn view_arrange(&mut self, id: WidgetId) {
        if self.kind(id) == Some(WidgetKind::Thumbnails) {
            return self.grid_arrange(id);
        }
        let (text_h, row_h, header_h, fits) = self.view_metrics(id);
        let n = self.node(id).expect("a live view");
        let pad = super::layout::padding(self, n);
        let r = n.lrect;
        let lo = [r[0] + pad.left, r[1] + pad.top];
        let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
        let (bw, s, indent) = (self.theme.scrollbar_width, self.scale, self.theme.tree_indent);
        let row_pad = self.theme.row.padding;
        let mut parts = Vec::new();
        let _ = self.with_view(id, |v, src| {
            v.row_h = row_h;
            v.pitch = row_h;
            v.text_h = text_h;
            let table = v.kind == WidgetKind::Table;
            let content_h = v.total as f32 * row_h;
            let avail = [hi[0] - lo[0], (hi[1] - lo[1] - header_h).max(0.0)];
            let mut need = [false, content_h > avail[1]];
            let mut cols_w = 0.0;
            for _ in 0..2 {
                let width = (avail[0] - if need[1] { bw } else { 0.0 }).max(0.0);
                cols_w = layout_columns(&mut v.columns, &fits, width);
                need[0] = table && cols_w > width + 0.001;
                need[1] = content_h > avail[1] - if need[0] { bw } else { 0.0 };
            }
            let y0 = lo[1] + header_h;
            let view = [
                lo[0],
                y0.min(hi[1]),
                (hi[0] - if need[1] { bw } else { 0.0 }).max(lo[0]),
                (hi[1] - if need[0] { bw } else { 0.0 }).max(y0.min(hi[1])),
            ];
            let vlen = [view[2] - view[0], view[3] - view[1]];
            let st = &mut v.scroll;
            st.axes = [table, true];
            st.content = [cols_w.max(vlen[0]), content_h.max(vlen[1])];
            for a in 0..2 {
                st.offset[a] = st.offset[a].min(st.max_offset(a)).max(0.0);
            }
            st.view = view;
            st.bars = need;
            st.track = [(view[0], view[2]), (view[1], view[3])];
            v.header = [lo[0], lo[1], view[2], (lo[1] + header_h).min(hi[1])];
            let (off_x, off_y) = (v.scroll.offset[0], v.scroll.offset[1] as f64);
            // The rows that show.
            let first = (off_y / row_h as f64).floor().max(0.0) as usize;
            let last = ((off_y + vlen[1] as f64) / row_h as f64).ceil().max(0.0) as usize;
            v.fill(src, first, last);
            v.slot = match v.kind {
                WidgetKind::Tree => true,
                WidgetKind::Table => !v.expanded.is_empty() || v.rows.iter().any(|r| r.row.has_children),
                _ => false,
            };
            let pview = super::layout::prect(s, view);
            let row_y = |f: usize| (view[1] as f64 + f as f64 * row_h as f64 - off_y) as f32;
            let x0 = view[0] - off_x;
            let mut boxes = Vec::new();
            for (i, sh) in v.rows.iter().enumerate() {
                let f = v.base + i;
                let y = row_y(f);
                let rect = super::layout::prect(s, [view[0], y, view[2], y + row_h]);
                parts.push(Part { kind: PartKind::Row(f), rect: super::intersect(rect, pview) });
                // The expander and check box, in the first column.
                let mut x = x0 + row_pad.left + if v.kind == WidgetKind::List { 0.0 } else { sh.depth as f32 * indent };
                let ty = y + row_pad.top;
                if v.slot {
                    if sh.row.has_children {
                        let r = super::layout::prect(s, [x, ty, x + text_h, ty + text_h]);
                        boxes.push(Part { kind: PartKind::Expander(f), rect: super::intersect(r, pview) });
                    }
                    x += text_h;
                }
                if sh.row.check.is_some() {
                    let r = super::layout::prect(s, [x, ty, x + text_h, ty + text_h]);
                    boxes.push(Part { kind: PartKind::RowCheck(f), rect: super::intersect(r, pview) });
                }
            }
            parts.extend(boxes);
            if header_h > 0.0 {
                let ph = super::layout::prect(s, v.header);
                for (c, col) in v.columns.iter().enumerate() {
                    let r = super::layout::prect(s, [x0 + col.x, v.header[1], x0 + col.x + col.width, v.header[3]]);
                    parts.push(Part { kind: PartKind::Header(c), rect: super::intersect(r, ph) });
                }
                for (c, col) in v.columns.iter().enumerate() {
                    let e = x0 + col.x + col.width;
                    let r = super::layout::prect(s, [e - EDGE_GRAB, v.header[1], e + EDGE_GRAB, v.header[3]]);
                    parts.push(Part { kind: PartKind::ColumnEdge(c), rect: super::intersect(r, ph) });
                }
            }
            for a in 0..2 {
                if !need[a] {
                    continue;
                }
                let st = &v.scroll;
                let mut track = [0.0f32; 4];
                (track[a], track[a + 2]) = st.track[a];
                (track[1 - a], track[3 - a]) = (view[3 - a], view[3 - a] + bw);
                let (t, len) = st.thumb(a, bw);
                let mut thumb = track;
                (thumb[a], thumb[a + 2]) = (t, t + len);
                parts.push(Part { kind: PartKind::Track(a), rect: super::layout::prect(s, track) });
                parts.push(Part { kind: PartKind::Thumb(a), rect: super::layout::prect(s, thumb) });
            }
        });
        if let Ok(n) = self.node_mut(id) {
            n.parts = parts;
        }
    }

    // ---- input

    /// The modifier keys held, for clicks (Ctrl, Shift). [`Ui::key`] and `Ui::handle_event` keep them up to date;
    /// call this when pointer input comes through the plain calls and keys do not.
    pub fn set_modifiers(&mut self, mods: Mods) {
        self.mods = mods;
    }

    /// A left press on a view (not on a scrollbar) at (`lx`, `ly`), logical. A drag it starts, if any: a press
    /// on empty space of a view that selects several may become a rubber band, as may one on a row past its text
    /// (lists, trees and tables: the press selects as before, and a drag then bands); one on a movable row may move
    /// it.
    pub(super) fn view_press(&mut self, id: WidgetId, part: Option<PartKind>, lx: f32, ly: f32) -> Option<Drag> {
        let mods = self.mods;
        let (now, stepped) = (self.time, self.stepped);
        let before = self
            .with_view(id, |v, _| {
                v.typed.clear();
                v.gesture = None;
                v.selection.clone()
            })
            .ok()?;
        let Some(part) = part else { return self.begin_band(id, [lx, ly], before, true) };
        match part {
            PartKind::Header(c) => {
                let ascending = self.view(id).ok()?.sort != Some((c, true));
                self.with_view(id, |v, _| v.sort = Some((c, ascending))).ok()?;
                self.push_event(UiEvent { widget: id, kind: UiEventKind::Sorted { column: c as u32, ascending } });
                self.draw_dirty = true;
                None
            }
            PartKind::ColumnEdge(c) => {
                let v = self.view(id).ok()?;
                let col = v.columns.get(c)?;
                let right = v.scroll.view[0] - v.scroll.offset[0] + col.x + col.width;
                Some(Drag::Column { table: id, column: c, grab: lx - right })
            }
            PartKind::Expander(f) => {
                let key = self.with_view(id, |v, src| {
                    v.move_to(src, f, Pick::Only);
                    v.key_at(src, f)
                });
                if let Ok(Some(key)) = key {
                    let on = !self.is_expanded(id, key);
                    self.expand(id, key, on, true);
                }
                self.layout_dirty = true;
                None
            }
            PartKind::RowCheck(f) => {
                let key = self.with_view(id, |v, src| {
                    v.move_to(src, f, Pick::Only);
                    v.key_at(src, f)
                });
                if let Ok(Some(key)) = key {
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::Toggled { key } });
                }
                self.layout_dirty = true;
                None
            }
            PartKind::Row(f) => {
                let ctrl = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
                let pick = if mods.contains(Mods::SHIFT) {
                    Pick::Extend
                } else if ctrl {
                    Pick::Toggle
                } else {
                    Pick::Select
                };
                let grid = self.kind(id) == Some(WidgetKind::Thumbnails);
                let past = !grid && self.row_text_end(id, f).is_some_and(|e| lx > e);
                let (changed, double, held) = self
                    .with_view(id, |v, src| {
                        // several rows about to be dragged out stay selected until the press proves a click
                        let held = v.out
                            && !past
                            && pick == Pick::Select
                            && v.selection.len() > 1
                            && v.key_at(src, f).is_some_and(|k| v.selection.contains(&k));
                        let changed = v.move_to(src, f, if held { Pick::Only } else { pick });
                        let key = v.cursor.map(|c| c.0);
                        let double = stepped
                            && pick == Pick::Select
                            && matches!((v.last_press, key), (Some((t, k)), Some(key)) if k == key && now - t <= DOUBLE_CLICK);
                        v.last_press = if double || !stepped { None } else { key.map(|k| (now, k)) };
                        (changed, double, held)
                    })
                    .ok()?;
                if changed {
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
                }
                if double {
                    self.activate(id);
                }
                self.layout_dirty = true;
                let movable = self.with_view(id, |v, src| v.row_at(src, f).is_some_and(|sh| sh.row.movable));
                if movable == Ok(true) {
                    return self.begin_move(id, f, [lx, ly]);
                }
                if past {
                    return self.begin_band(id, [lx, ly], before, false);
                }
                if self.rows_drag_out(id) && !double {
                    return self.begin_out(id, f, held, [lx, ly], before);
                }
                None
            }
            _ => None,
        }
    }

    /// Where (logical x) the first cell's text of the row at shown position `f` ends, as laid out now.
    fn row_text_end(&mut self, id: WidgetId, f: usize) -> Option<f32> {
        let s = self.scale;
        let n = self.node(id).ok()?;
        let font = n.font.0 as usize - 1;
        let (row_pad, indent, px) = (self.theme.row.padding, self.theme.tree_indent, self.theme.row.text_px * s);
        let (sh, x0, text_h, slot, kind) = self
            .with_view(id, |v, src| {
                let sh = v.row_at(src, f)?;
                Some((sh, v.scroll.view[0] - v.scroll.offset[0], v.text_h, v.slot, v.kind))
            })
            .ok()??;
        let mut x = x0 + row_pad.left + if kind == WidgetKind::List { 0.0 } else { sh.depth as f32 * indent };
        if slot {
            x += text_h;
        }
        if sh.row.check.is_some() {
            x += text_h * 1.2;
        }
        if sh.row.icon.is_some() {
            x += text_h * 1.2;
        }
        let text = sh.row.cells.first().map_or("", |c| c.as_str());
        Some(x + self.fonts[font].measure(text, px).0 as f32 / s)
    }

    /// A right press that opens a context menu, on a view: an item or row under it gets the cursor first, and the
    /// selection becomes just it unless it is selected already.
    pub(super) fn view_context_press(&mut self, id: WidgetId, x: i32, y: i32) {
        if !self.kind(id).is_some_and(WidgetKind::is_view) || !self.is_enabled(id) {
            return;
        }
        let Some(PartKind::Row(f) | PartKind::Expander(f) | PartKind::RowCheck(f)) = self.part_at(id, x, y) else {
            return;
        };
        let changed = self.with_view(id, |v, src| {
            let selected = v.key_at(src, f).is_some_and(|k| v.selection.contains(&k));
            v.move_to(src, f, if selected { Pick::Only } else { Pick::Select })
        });
        if changed == Ok(true) {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
        self.layout_dirty = true;
    }

    /// The rectangle of a view's cursor row or item, as of the last layout, if it shows (where the Menu key opens a
    /// context menu).
    pub(super) fn view_cursor_rect(&self, id: WidgetId) -> Option<Rect> {
        let n = self.node(id).ok().filter(|n| n.shown)?;
        let Content::View(v) = &n.content else { return None };
        let c = v.cursor?.1;
        n.parts.iter().find(|p| p.kind == PartKind::Row(c)).map(|p| p.rect)
    }

    /// A column edge dragged to `lx` (logical).
    pub(super) fn column_drag_to(&mut self, table: WidgetId, column: usize, grab: f32, lx: f32) {
        let resized = self.with_view(table, |v, _| {
            let left = v.scroll.view[0] - v.scroll.offset[0];
            let Some(col) = v.columns.get_mut(column) else { return false };
            let w = (lx - grab - left - col.x).clamp(MIN_COLUMN, super::MAX_LEN);
            if col.size == Size::Fixed(w) && col.width == w {
                return false;
            }
            col.size = Size::Fixed(w);
            true
        });
        if resized == Ok(true) {
            self.layout_dirty = true;
            self.push_event(UiEvent { widget: table, kind: UiEventKind::ColumnResized { column: column as u32 } });
        }
    }

    /// Move a view's cursor (and selection, by `pick`), queuing `Changed` if the selection changed.
    fn view_move(&mut self, id: WidgetId, to: impl FnOnce(&ViewState) -> usize, pick: Pick) {
        let changed = self.with_view(id, |v, src| {
            let f = to(v);
            v.move_to(src, f, pick)
        });
        if changed == Ok(true) {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
        self.layout_dirty = true;
    }

    /// Right (`expand`) or Left on a tree: expand or step into the cursor's row, or collapse it or step to its
    /// parent. Whether there was a row.
    fn view_side(&mut self, id: WidgetId, expand: bool) -> bool {
        let Ok(Some((f, sh))) = self.with_view(id, |v, src| {
            let f = v.cursor.map(|c| c.1)?;
            Some((f, v.row_at(src, f)?))
        }) else {
            return false;
        };
        let (key, open) = (sh.row.key, self.is_expanded(id, sh.row.key));
        match (expand, open) {
            (true, false) if sh.row.has_children => self.expand(id, key, true, true),
            (true, true) => self.view_move(
                id,
                |v| if v.pos_of(f + 1).is_some_and(|p| p.2 > sh.depth) { f + 1 } else { f },
                Pick::Select,
            ),
            (false, true) => self.expand(id, key, false, true),
            (false, false) => {
                if let Some(p) = sh.parent {
                    let pf = self.with_view(id, |v, src| v.flat_of(src, p)).ok().flatten();
                    if let Some(pf) = pf {
                        self.view_move(id, |_| pf, Pick::Select);
                    }
                }
            }
            _ => {}
        }
        self.draw_dirty = true;
        true
    }

    /// Space: toggle the cursor row's check box, or its selection.
    fn view_space(&mut self, id: WidgetId) {
        let Ok(Some((f, sh))) = self.with_view(id, |v, src| {
            let f = v.cursor.map(|c| c.1).or((v.total > 0).then_some(0))?;
            Some((f, v.row_at(src, f)?))
        }) else {
            return;
        };
        if sh.row.check.is_some() {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Toggled { key: sh.row.key } });
        } else {
            self.view_move(id, |_| f, Pick::Toggle);
        }
    }

    /// A key on a focused view. Whether it used it.
    pub(super) fn view_key(&mut self, id: WidgetId, code: i32, mods: Mods) -> bool {
        let Ok(v) = self.view(id) else { return false };
        let (kind, mode) = (v.kind, v.mode);
        let ctrl = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
        if code == BK_K_SPACE && !ctrl && self.view_typing(id) {
            return true; // a space inside type-ahead find: its text comes through `type_text`
        }
        let used = self.view_key_used(id, kind, mode, code, mods);
        if used {
            let _ = self.with_view(id, |v, _| v.typed.clear());
        }
        used
    }

    fn view_key_used(&mut self, id: WidgetId, kind: WidgetKind, mode: SelectionMode, code: i32, mods: Mods) -> bool {
        let ctrl = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
        let pick = if ctrl {
            Pick::Only
        } else if mods.contains(Mods::SHIFT) {
            Pick::Extend
        } else {
            Pick::Select
        };
        if kind == WidgetKind::Thumbnails {
            if let Some(used) = self.grid_key(id, code, pick) {
                return used;
            }
        }
        let page = |v: &ViewState| ((v.scroll.view[3] - v.scroll.view[1]) / v.row_h).floor().max(1.0) as usize;
        let cur = |v: &ViewState| v.cursor.map(|c| c.1);
        match code {
            BK_K_UP => self.view_move(id, |v| cur(v).map_or(0, |c| c.saturating_sub(1)), pick),
            BK_K_DOWN => self.view_move(id, |v| cur(v).map_or(0, |c| c + 1), pick),
            BK_K_PAGEUP => self.view_move(id, |v| cur(v).map_or(0, |c| c.saturating_sub(page(v))), pick),
            BK_K_PAGEDOWN => self.view_move(id, |v| cur(v).map_or(0, |c| c.saturating_add(page(v))), pick),
            BK_K_HOME => self.view_move(id, |_| 0, pick),
            BK_K_END => self.view_move(id, |v| v.total.saturating_sub(1), pick),
            BK_K_LEFT | BK_K_RIGHT if kind == WidgetKind::Table && self.view(id).is_ok_and(|v| v.scroll.bars[0]) => {
                let v = self.view(id).expect("a view");
                let by = if code == BK_K_LEFT { -SIDE_STEP } else { SIDE_STEP };
                let to = v.scroll.offset[0] + by;
                self.user_scroll(id, 0, to);
            }
            BK_K_LEFT | BK_K_RIGHT if kind != WidgetKind::List => {
                self.view_side(id, code == BK_K_RIGHT);
            }
            BK_K_SPACE => self.view_space(id),
            BK_K_RETURN | BK_K_KP_ENTER => self.activate(id),
            BK_K_A if ctrl && mode == SelectionMode::Multi => {
                let changed = self.with_view(id, |v, src| {
                    let all = if v.total == 0 { BTreeSet::new() } else { v.keys_in(src, 0, v.total - 1) };
                    let changed = all != v.selection;
                    v.selection = all;
                    changed
                });
                if changed == Ok(true) {
                    self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
                }
                self.draw_dirty = true;
            }
            _ => return false,
        }
        true
    }

    /// A gamepad (action) direction on a focused view: up and down move the cursor (out of the view past its ends),
    /// left and right expand and collapse tree rows. Whether it used it.
    pub(super) fn view_nav(&mut self, id: WidgetId, dy: i32, dx: i32) -> bool {
        if self.kind(id) == Some(WidgetKind::Thumbnails) {
            return self.grid_nav(id, dy, dx);
        }
        let Ok(Some((f, total))) = self.with_view(id, |v, _| Some((v.cursor.map(|c| c.1), v.total))) else {
            return false;
        };
        if dy != 0 {
            let to = match f {
                None if total > 0 => 0,
                None => return false,
                Some(0) if dy < 0 => return false,
                Some(c) if dy > 0 && c + 1 >= total => return false,
                Some(c) => (c as i64 + dy as i64) as usize,
            };
            self.view_move(id, |_| to, Pick::Select);
            return true;
        }
        self.view(id).is_ok_and(|v| v.kind != WidgetKind::List) && self.view_side(id, dx > 0)
    }

    /// Enter, accept or a double click on a view: submit the cursor's row. Whether there is one.
    pub(super) fn view_submit(&mut self, id: WidgetId) -> bool {
        self.with_view(id, |v, _| v.cursor.is_some()).unwrap_or(false)
    }

    // ---- time

    /// Advance the UI's clock by `dt` seconds (0 or more, finite): call it on the fixed step. It times double
    /// clicks (two presses on one row within half a second; without it no press counts as a double click),
    /// advances animations ([`Ui::animate`]) and the theme's transitions, and blinks the caret
    /// ([`Theme::caret_blink`](super::Theme::caret_blink); a step that shows or hides it asks for a redraw).
    pub fn step(&mut self, dt: f32) -> Result<(), UiError> {
        check(dt.is_finite() && dt >= 0.0, "a step is 0 or more seconds")?;
        let before = self.time;
        let caret = self.caret_shown();
        self.time += dt as f64;
        if self.caret_shown() != caret {
            self.draw_dirty = true;
        }
        self.stepped = true;
        self.text_step();
        self.anim_step(before);
        self.view_autoscroll(dt);
        Ok(())
    }

    /// Seconds stepped so far ([`Ui::step`]).
    pub fn time(&self) -> f64 {
        self.time
    }
}

/// Lay columns out across `width`: their starts and widths. Returns their total width.
fn layout_columns(cols: &mut [Column], fits: &[f32], width: f32) -> f32 {
    let base: Vec<f32> = cols
        .iter()
        .zip(fits)
        .map(|(c, &fit)| match c.size {
            Size::Fixed(w) => w.max(MIN_COLUMN),
            Size::Fit => fit.max(MIN_COLUMN),
            Size::Fill(_) => MIN_COLUMN,
        })
        .collect();
    let weights: f32 = cols.iter().map(|c| if let Size::Fill(w) = c.size { w } else { 0.0 }).sum();
    let free = (width - base.iter().sum::<f32>()).max(0.0);
    let mut x = 0.0;
    for (c, b) in cols.iter_mut().zip(base) {
        let extra = match c.size {
            Size::Fill(w) if weights > 0.0 => free * w / weights,
            _ => 0.0,
        };
        c.x = x;
        c.width = b + extra;
        x += c.width;
    }
    x
}

// ---- drawing

use super::draw::DrawCmd;

fn px_rect(s: f32, r: [f32; 4]) -> Rect {
    super::layout::prect(s, r)
}

/// Draw a view's rows and header (its background and border are drawn as for any widget, its scrollbars after).
pub(super) fn draw(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let s = ui.scale;
    let n = ui.node(id).expect("drawn widgets are live");
    let Content::View(v) = &n.content else { return };
    if v.kind == WidgetKind::Thumbnails {
        return thumbs::draw(ui, cmds, id);
    }
    let (enabled, font) = (n.enabled, n.font);
    let (rows, base, kind, slot) = (v.rows.clone(), v.base, v.kind, v.slot);
    let (view, header, row_h, text_h) = (v.scroll.view, v.header, v.row_h, v.text_h);
    let (off_x, off_y) = (v.scroll.offset[0], v.scroll.offset[1] as f64);
    let columns = v.columns.clone();
    let (sort, selection) = (v.sort, v.selection.clone());
    let cursor = v.cursor.filter(|_| ui.focus == Some(id)).map(|c| c.1);
    let (row_style, head_style, indent) = (ui.theme.row, ui.theme.column_header, ui.theme.tree_indent);
    let drag_col = match ui.drag {
        Some(Drag::Column { table, column, .. }) if table == id => Some(column),
        _ => None,
    };
    let hover = ui.hover_part.filter(|h| h.0 == id).map(|h| h.1);
    let x0 = view[0] - off_x;
    let px = row_style.text_px * s;
    let line = (s.round() as i32).max(1);
    let pview = px_rect(s, view);
    cmds.push(DrawCmd::PushClip(pview));
    for (i, sh) in rows.iter().enumerate() {
        let f = base + i;
        let y = (view[1] as f64 + f as f64 * row_h as f64 - off_y) as f32;
        let selected = selection.contains(&sh.row.key);
        let hovered = matches!(hover, Some(PartKind::Row(h) | PartKind::Expander(h) | PartKind::RowCheck(h)) if h == f);
        let colors = *row_style.colors(enabled, selected, hovered);
        let rr = px_rect(s, [view[0], y, view[2], y + row_h]);
        if colors.background.a > 0 {
            cmds.push(DrawCmd::Rect { rect: rr, color: colors.background });
        }
        if cursor == Some(f) && colors.border.a > 0 && row_style.border_width > 0.0 {
            let thickness = ((row_style.border_width * s).round() as i32).max(1);
            cmds.push(DrawCmd::RectOutline { rect: rr, thickness, color: colors.border });
        }
        let ty = y + row_style.padding.top;
        let mut x = x0 + row_style.padding.left + if kind == WidgetKind::List { 0.0 } else { sh.depth as f32 * indent };
        let tc = if sh.row.dim && !selected { row_style.disabled.text } else { colors.text };
        if slot {
            if sh.row.has_children && tc.a > 0 {
                let open = v_expanded(ui, id, sh.row.key);
                let b = px_rect(s, [x + text_h * 0.2, ty + text_h * 0.2, x + text_h * 0.8, ty + text_h * 0.8]);
                cmds.push(DrawCmd::RectOutline { rect: b, thickness: line, color: tc });
                let inset = (b.w / 4).max(line);
                let mid_y = b.y + (b.h - line).div_euclid(2);
                cmds.push(DrawCmd::Rect {
                    rect: Rect { x: b.x + inset, y: mid_y, w: b.w - 2 * inset, h: line },
                    color: tc,
                });
                if !open {
                    let mid_x = b.x + (b.w - line).div_euclid(2);
                    let r = Rect { x: mid_x, y: b.y + inset, w: line, h: b.h - 2 * inset };
                    cmds.push(DrawCmd::Rect { rect: r, color: tc });
                }
            }
            x += text_h;
        }
        if let Some(checked) = sh.row.check {
            if tc.a > 0 {
                let b = px_rect(s, [x + text_h * 0.1, ty + text_h * 0.1, x + text_h * 0.9, ty + text_h * 0.9]);
                cmds.push(DrawCmd::RectOutline { rect: b, thickness: line, color: tc });
                let inset = (b.w / 4).max(line + 1);
                if checked && b.w > 2 * inset {
                    let m = Rect { x: b.x + inset, y: b.y + inset, w: b.w - 2 * inset, h: b.h - 2 * inset };
                    cmds.push(DrawCmd::Rect { rect: m, color: tc });
                }
            }
            x += text_h * 1.2;
        }
        if let Some(icon) = sh.row.icon {
            if let Ok(img) = ui.image(icon) {
                let src = Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 };
                let r = px_rect(s, [x, ty, x + text_h, ty + text_h]);
                if src.w > 0 && src.h > 0 && r.w > 0 && r.h > 0 {
                    cmds.push(DrawCmd::Image { rect: r, image: icon, src, tint: crate::sprite::WHITE });
                }
            }
            x += text_h * 1.2;
        }
        if tc.a == 0 {
            continue;
        }
        // Cells: a list or tree shows the first across the row; a table one per column, each within its column.
        let cells: Vec<(f32, f32, f32)> = if kind == WidgetKind::Table {
            columns
                .iter()
                .enumerate()
                .map(|(c, col)| {
                    let start = if c == 0 { x } else { x0 + col.x + row_style.padding.left };
                    (start, x0 + col.x, x0 + col.x + col.width)
                })
                .collect()
        } else {
            vec![(x, view[0], view[2])]
        };
        for ((tx, c0, c1), text) in cells.into_iter().zip(&sh.row.cells) {
            if text.is_empty() {
                continue;
            }
            let (tw, th) = ui.fonts[font.0 as usize - 1].measure(text, px);
            let (txp, typ) = ((tx * s).round() as i32, (ty * s).round() as i32);
            let cell = px_rect(s, [c0, y, c1, y + row_h]);
            let overflow = txp as i64 + tw as i64 > cell.x as i64 + cell.w as i64 || typ + th > cell.y + cell.h;
            let cmd = DrawCmd::Text { x: txp, y: typ, text: text.clone(), px, color: tc, font };
            if overflow {
                cmds.push(DrawCmd::PushClip(cell));
                cmds.push(cmd);
                cmds.push(DrawCmd::PopClip);
            } else {
                cmds.push(cmd);
            }
        }
    }
    gesture::overlay(ui, cmds, id);
    cmds.push(DrawCmd::PopClip);
    // The header.
    if kind == WidgetKind::Table && header[3] > header[1] && !columns.is_empty() {
        let ph = px_rect(s, header);
        cmds.push(DrawCmd::PushClip(ph));
        let hpx = head_style.text_px * s;
        for (c, col) in columns.iter().enumerate() {
            let hovered = matches!(hover, Some(PartKind::Header(h) | PartKind::ColumnEdge(h)) if h == c);
            let colors =
                *head_style.colors(enabled, sort.is_some_and(|(sc, _)| sc == c), hovered || drag_col == Some(c));
            let r = px_rect(s, [x0 + col.x, header[1], x0 + col.x + col.width, header[3]]);
            if colors.background.a > 0 && r.w > 0 && r.h > 0 {
                cmds.push(DrawCmd::Rect { rect: r, color: colors.background });
            }
            if head_style.border_width > 0.0 && colors.border.a > 0 && r.w > 0 && r.h > 0 {
                let thickness = ((head_style.border_width * s).round() as i32).max(1);
                cmds.push(DrawCmd::RectOutline { rect: r, thickness, color: colors.border });
            }
            if colors.text.a == 0 {
                continue;
            }
            let hx = ((x0 + col.x + head_style.padding.left) * s).round() as i32;
            let hy = ((header[1] + head_style.padding.top) * s).round() as i32;
            let (tw, th) = ui.fonts[font.0 as usize - 1].measure(&col.title, hpx);
            // The sort arrow at the right, as tall as half the text.
            let arrow = sort.filter(|&(sc, _)| sc == c).map(|(_, up)| up);
            let room = if arrow.is_some() { th } else { 0 };
            if !col.title.is_empty() {
                let overflow = hx as i64 + tw as i64 + room as i64 > r.x as i64 + r.w as i64 || th > r.h;
                let cmd = DrawCmd::Text { x: hx, y: hy, text: col.title.clone(), px: hpx, color: colors.text, font };
                let clip = Rect { w: (r.w - room).max(0), ..r };
                if overflow {
                    cmds.push(DrawCmd::PushClip(clip));
                    cmds.push(cmd);
                    cmds.push(DrawCmd::PopClip);
                } else {
                    cmds.push(cmd);
                }
            }
            if let Some(up) = arrow {
                let h = (th / 4).max(2);
                let pad_r = (head_style.padding.right * s).round() as i32;
                let cx = r.x + r.w - pad_r - h;
                let top = hy + (th - h).div_euclid(2);
                for i in 0..h {
                    let w = if up { 2 * i + 1 } else { 2 * (h - i) - 1 };
                    cmds.push(DrawCmd::Rect { rect: Rect { x: cx - w / 2, y: top + i, w, h: 1 }, color: colors.text });
                }
            }
        }
        cmds.push(DrawCmd::PopClip);
    }
}

fn v_expanded(ui: &Ui, id: WidgetId, key: u64) -> bool {
    ui.is_expanded(id, key)
}
