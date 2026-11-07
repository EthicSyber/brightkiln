//! Virtualized views: lists, trees and tables (rows from a source, only those that show made; selection, keys,
//! expanding, columns) and the software golden image. Regenerate the image with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_views

use brightkiln::actions::{Actions, Binding, Mods, RawInput};
use brightkiln::keys::{
    BK_K_A, BK_K_DOWN, BK_K_END, BK_K_ESCAPE, BK_K_HOME, BK_K_LEFT, BK_K_PAGEDOWN, BK_K_RETURN, BK_K_RIGHT, BK_K_SPACE,
    BK_K_UP,
};
use brightkiln::ui::{
    DrawCmd, RowSource, SelectionMode, Size, Ui, UiError, UiEvent, UiEventKind, UiNav, ViewRow, WidgetId, WidgetKind,
};
use brightkiln::{imageio, Color, Surface};
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const FILL: Size = Size::Fill(1.0);

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

/// A tree of rows by key: children of each parent in order. Row text is "Row KEY"; `calls` counts `row` calls.
#[derive(Clone, Default)]
struct Tree {
    kids: BTreeMap<Option<u64>, Vec<u64>>,
    parent: BTreeMap<u64, Option<u64>>,
    checks: BTreeMap<u64, bool>,
    calls: Arc<AtomicUsize>,
    flat: Option<usize>, // a flat list of this many rows, keys = indices (no maps)
}

impl Tree {
    fn flat(n: usize) -> Self {
        Tree { flat: Some(n), ..Tree::default() }
    }

    fn add(&mut self, parent: Option<u64>, key: u64) {
        self.kids.entry(parent).or_default().push(key);
        self.parent.insert(key, parent);
    }

    /// Keys 0..n at the top, each with `per` children keyed 1000 * (k + 1) + i.
    fn two_level(n: u64, per: u64) -> Self {
        let mut t = Tree::default();
        for k in 0..n {
            t.add(None, k);
            for i in 0..per {
                t.add(Some(k), 1000 * (k + 1) + i);
            }
        }
        t
    }
}

impl RowSource for Tree {
    fn count(&mut self, parent: Option<u64>) -> usize {
        match self.flat {
            Some(n) => parent.map_or(n, |_| 0),
            None => self.kids.get(&parent).map_or(0, Vec::len),
        }
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let key = self.key(parent, index);
        row.key = key;
        row.cell(&format!("Row {key}")).cell(&format!("{}", key * 3));
        row.has_children = self.kids.get(&Some(key)).is_some_and(|k| !k.is_empty());
        row.check = self.checks.get(&key).copied();
    }

    fn key(&mut self, parent: Option<u64>, index: usize) -> u64 {
        match self.flat {
            Some(_) => index as u64,
            None => self.kids[&parent][index],
        }
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        self.parent.get(&key).copied().flatten()
    }

    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        match self.flat {
            Some(n) => (parent.is_none() && key < n as u64).then_some(key as usize),
            None => self.kids.get(&parent)?.iter().position(|&k| k == key),
        }
    }
}

fn view_ui(kind: WidgetKind, src: Tree) -> (Ui, WidgetId) {
    let mut ui = Ui::new(300, 200);
    let root = ui.root();
    let v = match kind {
        WidgetKind::List => ui.add_list(root),
        WidgetKind::Tree => ui.add_tree(root),
        _ => ui.add_table(root),
    }
    .unwrap();
    ui.set_size(v, FILL, FILL).unwrap();
    ui.set_view_source(v, Box::new(src)).unwrap();
    ui.layout();
    (ui, v)
}

/// The centre of shown row `i` (rows are 23 px with the default theme, under the 1 px view padding).
fn row_point(ui: &Ui, v: WidgetId, i: usize) -> (i32, i32) {
    let r = ui.rect(v).unwrap();
    (r.x + 60, r.y + 1 + 23 * i as i32 + 11)
}

fn click(ui: &mut Ui, (x, y): (i32, i32)) {
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn click_row(ui: &mut Ui, v: WidgetId, i: usize) {
    let p = row_point(ui, v, i);
    click(ui, p);
}

fn key(ui: &mut Ui, code: i32, mods: Mods) -> bool {
    let used = ui.key(code, true, mods);
    ui.key(code, false, mods);
    used
}

#[test]
fn only_rows_that_show_are_made_and_scrolling_reuses_them() {
    let src = Tree::flat(1_000_000);
    let calls = src.calls.clone();
    let (mut ui, v) = view_ui(WidgetKind::List, src);
    assert_eq!(ui.view_row_count(v), Some(1_000_000));
    let made = calls.load(Ordering::Relaxed);
    assert!((8..=10).contains(&made), "{made} rows made for a 198 px view of 23 px rows");
    // One wheel line (40 px) brings in two new rows; the rest are kept.
    let (x, y) = row_point(&ui, v, 2);
    assert!(ui.pointer_wheel(0.0, -1.0, x, y));
    ui.layout();
    assert_eq!(ui.scroll_offset(v), Some((0.0, 40.0)));
    assert!(calls.load(Ordering::Relaxed) - made <= 2);
    assert!(events(&mut ui).iter().any(|e| e.kind == UiEventKind::Scrolled));
    // Far down: still only what shows.
    let before = calls.load(Ordering::Relaxed);
    ui.key(BK_K_END, true, Mods::NONE); // nothing focused: not taken
    ui.focus(v).unwrap();
    assert!(key(&mut ui, BK_K_END, Mods::NONE));
    ui.layout();
    assert!(calls.load(Ordering::Relaxed) - before <= 12);
    assert_eq!(ui.view_cursor(v), Some(999_999));
    assert_eq!(ui.selection(v), Some(vec![999_999]));
    let (_, oy) = ui.scroll_offset(v).unwrap();
    assert!((oy - (23_000_000.0 - 198.0)).abs() < 4.0, "{oy}");
    let cmds = ui.draw_list().to_vec();
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == "Row 999999")));
    assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == "Row 0")));
}

#[test]
fn clicks_select_with_ctrl_and_shift_in_multiple_mode() {
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(20));
    click_row(&mut ui, v, 1);
    assert_eq!(ui.selection(v), Some(vec![1]));
    assert_eq!(ui.focused(), Some(v));
    assert_eq!(events(&mut ui), vec![UiEvent { widget: v, kind: UiEventKind::Changed }]);
    click_row(&mut ui, v, 1); // same row: no change
    assert!(events(&mut ui).is_empty());
    // Single mode ignores Ctrl and Shift for the selection (one row).
    ui.set_modifiers(Mods::SHIFT);
    click_row(&mut ui, v, 3);
    assert_eq!(ui.selection(v), Some(vec![3]));
    ui.set_selection_mode(v, SelectionMode::Multi).unwrap();
    ui.set_modifiers(Mods::NONE);
    click_row(&mut ui, v, 2);
    ui.set_modifiers(Mods::SHIFT);
    click_row(&mut ui, v, 5);
    assert_eq!(ui.selection(v), Some(vec![2, 3, 4, 5]));
    ui.set_modifiers(Mods::CTRL);
    click_row(&mut ui, v, 3);
    assert_eq!(ui.selection(v), Some(vec![2, 4, 5]));
    ui.set_modifiers(Mods::SUPER); // Cmd on a Mac
    click_row(&mut ui, v, 7);
    assert_eq!(ui.selection(v), Some(vec![2, 4, 5, 7]));
    // Shift extends from the last Ctrl-clicked row.
    ui.set_modifiers(Mods::SHIFT);
    click_row(&mut ui, v, 6);
    assert_eq!(ui.selection(v), Some(vec![6, 7]));
    // Keys keep the modifiers up to date too.
    ui.key(BK_K_ESCAPE, false, Mods::NONE);
    click_row(&mut ui, v, 0);
    assert_eq!(ui.selection(v), Some(vec![0]));
    // Mode None: the cursor moves, nothing is selected.
    ui.set_selection_mode(v, SelectionMode::None).unwrap();
    assert_eq!(ui.selection(v), Some(vec![]));
    events(&mut ui);
    click_row(&mut ui, v, 4);
    assert_eq!((ui.selection(v), ui.view_cursor(v)), (Some(vec![]), Some(4)));
    assert!(events(&mut ui).is_empty());
    // Below the last row: nothing.
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(2));
    click_row(&mut ui, v, 5);
    assert_eq!(ui.selection(v), Some(vec![]));
}

#[test]
fn keys_move_the_cursor_select_and_submit() {
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(50));
    ui.focus(v).unwrap();
    assert!(key(&mut ui, BK_K_DOWN, Mods::NONE)); // from nothing: the first row
    assert_eq!((ui.view_cursor(v), ui.selection(v)), (Some(0), Some(vec![0])));
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    key(&mut ui, BK_K_DOWN, Mods::CTRL); // the cursor only
    assert_eq!((ui.view_cursor(v), ui.selection(v)), (Some(2), Some(vec![1])));
    assert!(key(&mut ui, BK_K_UP, Mods::NONE));
    key(&mut ui, BK_K_UP, Mods::NONE);
    key(&mut ui, BK_K_UP, Mods::NONE); // stays at the top, still taken
    assert_eq!(ui.view_cursor(v), Some(0));
    key(&mut ui, BK_K_PAGEDOWN, Mods::NONE); // 198 / 23: 8 rows
    assert_eq!(ui.view_cursor(v), Some(8));
    key(&mut ui, BK_K_PAGEDOWN, Mods::NONE);
    ui.layout();
    let r = ui.rect(v).unwrap();
    assert_eq!(ui.view_row_at_point(v, r.x + 10, r.y + r.h - 12), Some(16)); // scrolled so it shows
    key(&mut ui, BK_K_END, Mods::NONE);
    key(&mut ui, BK_K_HOME, Mods::NONE);
    assert_eq!(ui.view_cursor(v), Some(0));
    events(&mut ui);
    assert!(key(&mut ui, BK_K_RETURN, Mods::NONE));
    assert!(ui.submitted(v));
    assert_eq!(events(&mut ui), vec![UiEvent { widget: v, kind: UiEventKind::Submitted }]);
    // Multiple mode: Shift+arrows, Space, Ctrl+A.
    ui.set_selection_mode(v, SelectionMode::Multi).unwrap();
    key(&mut ui, BK_K_DOWN, Mods::SHIFT);
    key(&mut ui, BK_K_DOWN, Mods::SHIFT);
    assert_eq!(ui.selection(v), Some(vec![0, 1, 2]));
    key(&mut ui, BK_K_DOWN, Mods::CTRL);
    key(&mut ui, BK_K_SPACE, Mods::NONE);
    assert_eq!(ui.selection(v), Some(vec![0, 1, 2, 3]));
    key(&mut ui, BK_K_SPACE, Mods::NONE);
    assert_eq!(ui.selection(v), Some(vec![0, 1, 2]));
    assert!(key(&mut ui, BK_K_A, Mods::CTRL));
    assert_eq!(ui.selection(v).unwrap().len(), 50);
    // A plain A is not the view's.
    assert!(!key(&mut ui, BK_K_A, Mods::NONE));
    // Escape still goes back.
    events(&mut ui);
    assert!(key(&mut ui, BK_K_ESCAPE, Mods::NONE));
    assert_eq!(events(&mut ui), vec![UiEvent { widget: v, kind: UiEventKind::Back }]);
    // Left and Right on a list move the focus (nowhere to go here: still taken, as for other widgets).
    assert!(key(&mut ui, BK_K_LEFT, Mods::NONE));
    assert_eq!(ui.focused(), Some(v));
    // An empty list takes the keys and does nothing.
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(0));
    ui.focus(v).unwrap();
    assert!(key(&mut ui, BK_K_DOWN, Mods::NONE));
    assert!(key(&mut ui, BK_K_RETURN, Mods::NONE));
    assert_eq!((ui.view_cursor(v), events(&mut ui)), (None, vec![]));
}

#[test]
fn double_clicks_submit_on_the_step_clock() {
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(5));
    let p = row_point(&ui, v, 2);
    click(&mut ui, p);
    click(&mut ui, p);
    assert!(!ui.submitted(v)); // never stepped: no double clicks
    ui.step(1.0 / 60.0).unwrap();
    click(&mut ui, p);
    ui.step(0.3).unwrap();
    click(&mut ui, p);
    assert!(ui.submitted(v));
    ui.draw_list();
    ui.step(0.1).unwrap();
    click(&mut ui, p); // a third press starts again
    assert!(!ui.submitted(v));
    ui.step(0.6).unwrap();
    click(&mut ui, p);
    assert!(!ui.submitted(v)); // too slow
    assert!((ui.time() - (1.0 / 60.0 + 1.0)).abs() < 1e-6);
    assert_eq!(ui.step(-1.0), Err(UiError::InvalidValue("a step is 0 or more seconds")));
    assert!(ui.step(f32::NAN).is_err());
}

#[test]
fn trees_expand_collapse_and_walk_with_keys() {
    let (mut ui, v) = view_ui(WidgetKind::Tree, Tree::two_level(5, 3));
    assert_eq!(ui.view_row_count(v), Some(5));
    ui.focus(v).unwrap();
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    key(&mut ui, BK_K_DOWN, Mods::NONE); // row 1
    assert!(key(&mut ui, BK_K_RIGHT, Mods::NONE));
    assert!(ui.is_expanded(v, 1));
    assert_eq!(ui.view_row_count(v), Some(8));
    assert!(events(&mut ui).contains(&UiEvent { widget: v, kind: UiEventKind::Expanded { key: 1 } }));
    let order: Vec<u64> = (0..8).map(|i| ui.view_row_at(v, i).unwrap()).collect();
    assert_eq!(order, vec![0, 1, 2000, 2001, 2002, 2, 3, 4]);
    key(&mut ui, BK_K_RIGHT, Mods::NONE); // into the first child
    assert_eq!(ui.view_cursor(v), Some(2000));
    key(&mut ui, BK_K_RIGHT, Mods::NONE); // a leaf: nothing
    assert_eq!(ui.view_cursor(v), Some(2000));
    key(&mut ui, BK_K_DOWN, Mods::NONE);
    key(&mut ui, BK_K_LEFT, Mods::NONE); // to the parent
    assert_eq!(ui.view_cursor(v), Some(1));
    key(&mut ui, BK_K_LEFT, Mods::NONE); // collapse
    assert!(!ui.is_expanded(v, 1));
    assert!(events(&mut ui).contains(&UiEvent { widget: v, kind: UiEventKind::Collapsed { key: 1 } }));
    // Collapsing a row with the cursor inside moves the cursor to it.
    ui.set_expanded(v, 3, true).unwrap();
    ui.set_view_cursor(v, 4002).unwrap();
    ui.set_expanded(v, 3, false).unwrap();
    assert_eq!(ui.view_cursor(v), Some(3));
    assert!(events(&mut ui).iter().all(|e| !matches!(e.kind, UiEventKind::Expanded { .. })));
    assert_eq!(
        ui.set_view_cursor(v, 4002),
        Err(UiError::InvalidValue("the row must show (it is gone or inside a collapsed row)"))
    );
    // The expander box toggles with a click.
    ui.layout();
    let r = ui.rect(v).unwrap();
    let (ex, ey) = (r.x + 1 + 6 + 8, r.y + 1 + 23 * 4 + 11); // row 4's box: padding left 6, half the 16 px text
    click(&mut ui, (ex, ey));
    assert!(ui.is_expanded(v, 4));
    assert_eq!(ui.view_cursor(v), Some(4));
    click(&mut ui, (ex, ey));
    assert!(!ui.is_expanded(v, 4));
    // Expanded rows stay expanded under a collapsed parent, by key.
    let mut deep = Tree::two_level(2, 2);
    deep.add(Some(1000), 77);
    let (mut ui, v) = view_ui(WidgetKind::Tree, deep);
    ui.set_expanded(v, 1000, true).unwrap();
    assert_eq!(ui.view_row_count(v), Some(2));
    ui.set_expanded(v, 0, true).unwrap();
    assert_eq!(ui.view_row_index(v, 77), Some(2));
    assert_eq!(ui.view_row_count(v), Some(5));
    assert_eq!(ui.set_expanded(ui.root(), 1, true), Err(UiError::WrongKind));
}

#[test]
fn check_boxes_toggle_by_click_and_space() {
    let mut t = Tree::flat(4);
    t.flat = None;
    for k in 0..4 {
        t.add(None, k);
        t.checks.insert(k, k % 2 == 0);
    }
    let (mut ui, v) = view_ui(WidgetKind::List, t);
    let r = ui.rect(v).unwrap();
    click(&mut ui, (r.x + 1 + 6 + 8, r.y + 1 + 23 + 11)); // row 1's box
    assert_eq!(events(&mut ui), vec![UiEvent { widget: v, kind: UiEventKind::Toggled { key: 1 } }]);
    assert_eq!(ui.selection(v), Some(vec![])); // the box does not select
    assert!(key(&mut ui, BK_K_SPACE, Mods::NONE));
    assert_eq!(events(&mut ui), vec![UiEvent { widget: v, kind: UiEventKind::Toggled { key: 1 } }]);
}

#[test]
fn tables_lay_out_resize_and_sort_columns() {
    let (mut ui, t) = view_ui(WidgetKind::Table, Tree::flat(30));
    assert_eq!(ui.add_table_column(t, "Name", FILL), Ok(0));
    assert_eq!(ui.add_table_column(t, "Value", Size::Fixed(80.0)), Ok(1));
    ui.layout();
    // 298 inside, less the 10 px scrollbar: 208 + 80.
    assert_eq!((ui.column_width(t, 0), ui.column_width(t, 1)), (Some(208.0), Some(80.0)));
    assert_eq!((ui.table_column_count(t), ui.column_title(t, 1)), (Some(2), Some("Value")));
    let cmds = ui.draw_list().to_vec();
    for want in ["Name", "Value", "Row 0", "6"] {
        assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == want)), "{want}");
    }
    // Header clicks sort; again flips the direction.
    let r = ui.rect(t).unwrap();
    let head = (r.x + 250, r.y + 1 + 10);
    click(&mut ui, head);
    click(&mut ui, head);
    let sorted: Vec<UiEventKind> = events(&mut ui).into_iter().map(|e| e.kind).collect();
    assert_eq!(
        sorted,
        vec![UiEventKind::Sorted { column: 1, ascending: true }, UiEventKind::Sorted { column: 1, ascending: false }]
    );
    assert_eq!(ui.sort_indicator(t), Some((1, false)));
    assert!(ui.selection(t).unwrap().is_empty()); // header clicks select nothing
                                                  // Rows sit under the header (22 px: 16 + 3 + 3).
    assert_eq!(ui.view_row_at_point(t, r.x + 20, r.y + 1 + 22 + 5), Some(0));
    // Dragging the edge between the columns resizes the first.
    let edge = r.x + 1 + 208;
    ui.pointer_button(1, true, edge, r.y + 10);
    ui.pointer_moved(edge - 50, r.y + 10);
    ui.pointer_button(1, false, edge - 50, r.y + 10);
    ui.layout();
    assert_eq!(ui.column_size(t, 0), Some(Size::Fixed(158.0)));
    assert_eq!(ui.column_width(t, 0), Some(158.0));
    assert!(events(&mut ui).contains(&UiEvent { widget: t, kind: UiEventKind::ColumnResized { column: 0 } }));
    // Not below 16.
    ui.pointer_button(1, true, r.x + 1 + 158, r.y + 10);
    ui.pointer_moved(r.x - 100, r.y + 10);
    ui.pointer_button(1, false, r.x - 100, r.y + 10);
    ui.layout();
    assert_eq!(ui.column_width(t, 0), Some(16.0));
    // Wider than the table: it scrolls sideways, also with Left and Right.
    ui.set_column_width(t, 0, Size::Fixed(400.0)).unwrap();
    ui.layout();
    let (cw, _) = ui.scroll_content_size(t).unwrap();
    assert_eq!(cw, 480.0);
    ui.focus(t).unwrap();
    assert!(key(&mut ui, BK_K_RIGHT, Mods::NONE));
    ui.layout();
    assert_eq!(ui.scroll_offset(t).map(|o| o.0), Some(40.0));
    // Removing a sorted column drops the arrow; titles change.
    ui.set_column_title(t, 0, "Who").unwrap();
    assert_eq!(ui.column_title(t, 0), Some("Who"));
    ui.remove_table_column(t, 1).unwrap();
    assert_eq!((ui.table_column_count(t), ui.sort_indicator(t)), (Some(1), None));
    assert_eq!(ui.set_sort_indicator(t, Some((3, true))), Err(UiError::InvalidValue("no such column")));
    assert_eq!(ui.set_column_width(t, 5, FILL), Err(UiError::InvalidValue("no such column")));
    assert!(matches!(ui.add_table_column(t, "x", Size::Fill(0.0)), Err(UiError::InvalidValue(_))));
}

#[test]
fn reloading_keeps_selection_and_cursor_by_key() {
    let mut t = Tree::default();
    for k in 0..10 {
        t.add(None, k);
    }
    let (mut ui, v) = view_ui(WidgetKind::List, t.clone());
    ui.set_selection_mode(v, SelectionMode::Multi).unwrap();
    ui.set_selection(v, &[2, 3]).unwrap();
    ui.set_view_cursor(v, 3).unwrap();
    // Sorted the other way: keys keep their rows.
    let mut rev = Tree::default();
    for k in (0..10).rev() {
        rev.add(None, k);
    }
    ui.set_view_source(v, Box::new(rev)).unwrap();
    assert_eq!(ui.view_row_index(v, 3), Some(6));
    assert_eq!((ui.view_cursor(v), ui.selection(v)), (Some(3), Some(vec![2, 3])));
    // The cursor's row gone: the same position.
    let mut fewer = Tree::default();
    for k in [9, 8, 7, 6, 5, 4, 2, 1, 0] {
        fewer.add(None, k);
    }
    ui.set_view_source(v, Box::new(fewer)).unwrap();
    assert_eq!(ui.view_cursor(v), Some(2));
    assert!(ui.take_view_source(v).unwrap().is_some());
    assert_eq!((ui.view_row_count(v), ui.view_cursor(v)), (Some(0), None));
    assert_eq!(ui.scroll_to_row(v, 2), Ok(false));
    // Selection limits by mode.
    ui.set_selection_mode(v, SelectionMode::Single).unwrap();
    assert_eq!(ui.selection(v), Some(vec![])); // the cursor's row was not kept: there is none
    assert_eq!(ui.set_selection(v, &[1, 2]), Err(UiError::InvalidValue("more rows than the selection mode allows")));
    ui.set_selection(v, &[7]).unwrap();
    assert!(ui.is_selected(v, 7));
}

#[test]
fn the_gamepad_moves_through_and_out_of_views() {
    let mut actions = Actions::new();
    let mut action = |name: &str, key: i32| {
        let id = actions.add_button(name).unwrap();
        actions.bind(id, Binding::Key(key)).unwrap();
        id
    };
    let nav = UiNav {
        up: action("up", BK_K_UP),
        down: action("down", BK_K_DOWN),
        left: action("left", BK_K_LEFT),
        right: action("right", BK_K_RIGHT),
        accept: action("accept", BK_K_RETURN),
        back: action("back", BK_K_ESCAPE),
    };
    let mut ui = Ui::new(300, 300);
    let col = ui.add_column(ui.root()).unwrap();
    let tree = ui.add_tree(col).unwrap();
    ui.set_size(tree, Size::Fixed(200.0), Size::Fixed(120.0)).unwrap();
    ui.set_view_source(tree, Box::new(Tree::two_level(2, 2))).unwrap();
    let ok = ui.add_button(col, "OK").unwrap();
    ui.focus(tree).unwrap();
    let mut press = |ui: &mut Ui, key: i32| {
        actions.handle(RawInput::Key { key, down: true });
        actions.update();
        ui.handle_actions(&actions, &nav);
        actions.handle(RawInput::Key { key, down: false });
        actions.update();
    };
    press(&mut ui, BK_K_DOWN);
    assert_eq!(ui.view_cursor(tree), Some(0));
    press(&mut ui, BK_K_RIGHT);
    assert!(ui.is_expanded(tree, 0));
    press(&mut ui, BK_K_DOWN);
    press(&mut ui, BK_K_DOWN);
    press(&mut ui, BK_K_DOWN);
    assert_eq!((ui.view_cursor(tree), ui.focused()), (Some(1), Some(tree)));
    press(&mut ui, BK_K_RETURN);
    assert!(ui.submitted(tree));
    press(&mut ui, BK_K_DOWN); // past the last row: out to the button
    assert_eq!(ui.focused(), Some(ok));
}

#[test]
fn views_are_widgets_like_the_others() {
    let mut ui = Ui::new(200, 200);
    let root = ui.root();
    let list = ui.add_list(root).unwrap();
    assert_eq!(ui.kind(list), Some(WidgetKind::List));
    assert!(!WidgetKind::List.is_container());
    assert_eq!(ui.add_label(list, "x"), Err(UiError::NotAContainer));
    assert_eq!(ui.set_scroll_axes(list, true, true), Err(UiError::WrongKind));
    assert_eq!(ui.add_table_column(list, "x", FILL), Err(UiError::WrongKind));
    assert_eq!(ui.set_view_source(root, Box::new(Tree::flat(1))), Err(UiError::WrongKind));
    assert_eq!(ui.selection(root), None);
    // Fit: 200 across, at most ten rows down (plus the padding).
    ui.set_view_source(list, Box::new(Tree::flat(3))).unwrap();
    ui.layout();
    let r = ui.rect(list).unwrap();
    assert_eq!((r.w, r.h), (202, 71));
    ui.set_view_source(list, Box::new(Tree::flat(30))).unwrap();
    ui.layout();
    assert_eq!(ui.rect(list).unwrap().h, 232);
    // Removing a view drops its source.
    struct Drops(Arc<AtomicUsize>);
    impl RowSource for Drops {
        fn count(&mut self, _: Option<u64>) -> usize {
            1
        }
        fn row(&mut self, _: Option<u64>, _: usize, _: &mut ViewRow) {}
    }
    impl Drop for Drops {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let dropped = Arc::new(AtomicUsize::new(0));
    ui.set_view_source(list, Box::new(Drops(dropped.clone()))).unwrap();
    ui.remove(list).unwrap();
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
    // Disabled: drawn but not changed by clicks.
    let (mut ui, v) = view_ui(WidgetKind::List, Tree::flat(5));
    ui.set_enabled(v, false).unwrap();
    click_row(&mut ui, v, 1);
    assert_eq!(ui.selection(v), Some(vec![]));
}

fn golden_scene() -> Ui {
    let mut ui = Ui::new(320, 200);
    let root = ui.root();
    let row = ui.add_row(root).unwrap();
    ui.set_size(row, FILL, FILL).unwrap();
    let tree = ui.add_tree(row).unwrap();
    ui.set_size(tree, Size::Fixed(120.0), FILL).unwrap();
    let mut t = Tree::two_level(6, 2);
    t.checks.insert(1, true);
    t.checks.insert(2000, false);
    ui.set_view_source(tree, Box::new(t)).unwrap();
    ui.set_expanded(tree, 1, true).unwrap();
    ui.set_selection(tree, &[2001]).unwrap();
    let table = ui.add_table(row).unwrap();
    ui.set_size(table, FILL, FILL).unwrap();
    ui.add_table_column(table, "Name", FILL).unwrap();
    ui.add_table_column(table, "Value", Size::Fixed(70.0)).unwrap();
    ui.set_view_source(table, Box::new(Tree::flat(40))).unwrap();
    ui.set_sort_indicator(table, Some((1, true))).unwrap();
    ui.set_selection_mode(table, SelectionMode::Multi).unwrap();
    ui.set_selection(table, &[2, 3]).unwrap();
    ui.focus(table).unwrap();
    ui.set_view_cursor(table, 3).unwrap();
    ui.layout();
    let r = ui.rect(table).unwrap();
    ui.pointer_moved(r.x + 30, r.y + 1 + 22 + 23 * 5 + 10); // hover a row
    ui
}

#[test]
fn golden_image() {
    let mut ui = golden_scene();
    let mut s = Surface::new(320, 200);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_views.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_views.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_views.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_views: {other:?}; actual saved to target/golden-failures");
        }
    }
}

/// The rows a tree shows, by brute force: depth first, into expanded rows.
fn shown(t: &Tree, expanded: &[u64]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut stack: Vec<u64> = t.kids.get(&None).map_or(Vec::new(), |k| k.iter().rev().copied().collect());
    while let Some(k) = stack.pop() {
        out.push(k);
        if expanded.contains(&k) {
            stack.extend(t.kids.get(&Some(k)).into_iter().flatten().rev());
        }
    }
    out
}

/// A random tree from flat inputs: node i (key 10 + i) hangs under an earlier node or the top.
fn random_tree(parents: &[u8]) -> Tree {
    let mut t = Tree::default();
    for (i, &p) in parents.iter().enumerate() {
        let parent = if (p as usize).is_multiple_of(i + 1) { None } else { Some(10 + (p as usize % i) as u64) };
        t.add(parent, 10 + i as u64);
    }
    t
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn trees_show_rows_depth_first(parents in prop::collection::vec(any::<u8>(), 0..40),
                                   open in prop::collection::vec(any::<u8>(), 0..20)) {
        let t = random_tree(&parents);
        let expanded: Vec<u64> = open.iter().map(|&o| 10 + o as u64 % parents.len().max(1) as u64).collect();
        let (mut ui, v) = view_ui(WidgetKind::Tree, t.clone());
        for &k in &expanded {
            ui.set_expanded(v, k, true).unwrap();
        }
        let want = shown(&t, &expanded);
        prop_assert_eq!(ui.view_row_count(v), Some(want.len()));
        for (i, &k) in want.iter().enumerate() {
            prop_assert_eq!(ui.view_row_at(v, i), Some(k));
            prop_assert_eq!(ui.view_row_index(v, k), Some(i));
        }
    }

    #[test]
    fn random_input_keeps_views_consistent(parents in prop::collection::vec(any::<u8>(), 0..30),
                                           ops in prop::collection::vec((0u8..12, any::<u8>(), 0u8..4), 0..40)) {
        let t = random_tree(&parents);
        let (mut ui, v) = view_ui(WidgetKind::Table, t);
        ui.add_table_column(v, "A", FILL).unwrap();
        ui.add_table_column(v, "B", Size::Fixed(90.0)).unwrap();
        ui.set_selection_mode(v, SelectionMode::Multi).unwrap();
        ui.focus(v).unwrap();
        let keys = [BK_K_UP, BK_K_DOWN, BK_K_LEFT, BK_K_RIGHT, BK_K_HOME, BK_K_END, BK_K_PAGEDOWN, BK_K_SPACE];
        let mods = [Mods::NONE, Mods::SHIFT, Mods::CTRL, Mods::SUPER];
        for (op, a, m) in ops {
            ui.set_modifiers(mods[m as usize]);
            match op {
                0..=7 => {
                    key(&mut ui, keys[op as usize], mods[m as usize]);
                }
                8 => click(&mut ui, (a as i32 + 1, a as i32 % 200)),
                9 => {
                    ui.pointer_wheel(0.0, (a as f32 - 128.0) / 32.0, 100, 100);
                }
                10 => {
                    ui.view_invalidate(v).unwrap();
                }
                _ => {
                    ui.pointer_button(1, true, a as i32 + 1, 10);
                    ui.pointer_moved(a as i32 / 2, 10);
                    ui.pointer_button(1, false, a as i32 / 2, 10);
                }
            }
            ui.draw_list();
            let n = ui.view_row_count(v).unwrap();
            if let Some(c) = ui.view_cursor(v) {
                let at = ui.view_row_index(v, c);
                prop_assert!(at.is_some_and(|i| i < n));
            }
            for c in 0..2 {
                prop_assert!(ui.column_width(v, c).unwrap() >= 16.0);
            }
            let (_, oy) = ui.scroll_offset(v).unwrap();
            prop_assert!(oy >= 0.0);
        }
    }
}

#[test]
fn table_column_edges_show_a_resize_arrow() {
    use brightkiln::cursor::{BK_CURSOR_ARROW, BK_CURSOR_RESIZE_EW};
    let (mut ui, t) = view_ui(WidgetKind::Table, Tree::flat(30));
    ui.add_table_column(t, "Name", FILL).unwrap();
    ui.add_table_column(t, "Value", Size::Fixed(80.0)).unwrap();
    ui.layout();
    let r = ui.rect(t).unwrap();
    let edge = r.x + 1 + 208;
    ui.pointer_moved(edge, r.y + 10);
    assert_eq!(ui.cursor(), BK_CURSOR_RESIZE_EW);
    ui.pointer_moved(r.x + 20, r.y + 10);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "over a header");
    ui.pointer_button(1, true, edge, r.y + 10);
    ui.pointer_moved(edge - 50, r.y + 60);
    assert_eq!(ui.cursor(), BK_CURSOR_RESIZE_EW, "while dragged, wherever the pointer is");
    ui.pointer_button(1, false, edge - 50, r.y + 60);
}
