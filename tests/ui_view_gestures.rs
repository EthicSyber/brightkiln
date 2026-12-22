//! What views do besides clicks and keys (0.34): type-ahead find (lists, trees, grids, a source's own
//! `find_prefix`, Space inside a search, printable keys kept from shortcuts), rubber-band selection (from empty
//! space and from rows past their text, Shift and Ctrl, Escape, a plain click clearing, scrolling while past the
//! edge), rows dragged among their siblings (lists, trees, grids, Escape), a thumbnail grid's display map, dialogs
//! of a fixed size, Tab completing in a text input (4b2c), and the golden images of a band and of a moved row's line. Regenerate the images with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_view_gestures

#[path = "support/ui_thumb_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_B, BK_K_ESCAPE, BK_K_SPACE};
use brightkiln::ui::{
    Chord, ColorMap, Platform, RowSource, Scope, SelectionMode, Size, Ui, UiEvent, UiEventKind, ViewRow, WidgetId,
};
use brightkiln::{imageio, Rect, Surface};
use scene::{key_of, picture, shot, thumb_scene, wanted};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const NAMES: [&str; 8] = ["Apple", "apricot", "Banana", "blueberry", "Cherry", "banana split", "Date", "Éclair"];

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn kinds(ui: &mut Ui) -> Vec<UiEventKind> {
    events(ui).into_iter().map(|e| e.kind).collect()
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// Rows named `names`, keys `100 + index`, optionally movable; counts `row` and `find_prefix` calls; `own_find`
/// answers `find_prefix` itself (by the same rule) so the test can see it was asked.
struct Names {
    names: Vec<String>,
    movable: bool,
    rows: Arc<AtomicUsize>,
    finds: Arc<AtomicUsize>,
    own_find: bool,
}

impl RowSource for Names {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        self.names.len()
    }
    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        self.rows.fetch_add(1, Ordering::Relaxed);
        row.key = 100 + index as u64;
        row.cell(&self.names[index]);
        row.movable = self.movable;
    }
    fn key(&mut self, _parent: Option<u64>, index: usize) -> u64 {
        100 + index as u64
    }
    fn find(&mut self, _parent: Option<u64>, key: u64) -> Option<usize> {
        let i = key.checked_sub(100)? as usize;
        (i < self.names.len()).then_some(i)
    }
    fn find_prefix(&mut self, prefix: &str, from: usize) -> Option<usize> {
        if !self.own_find {
            // The trait's own walk, through `row`.
            let n = self.names.len();
            return (from..n).chain(0..from).find(|&i| {
                let mut r = ViewRow::default();
                self.row(None, i, &mut r);
                brightkiln::ui::starts_with_folded(&r.cells[0], prefix)
            });
        }
        self.finds.fetch_add(1, Ordering::Relaxed);
        let n = self.names.len();
        (from..n).chain(0..from).find(|&i| brightkiln::ui::starts_with_folded(&self.names[i], prefix))
    }
}

struct ListScene {
    ui: Ui,
    list: WidgetId,
    rows: Arc<AtomicUsize>,
    finds: Arc<AtomicUsize>,
}

fn list_scene(mode: SelectionMode, movable: bool, own_find: bool) -> ListScene {
    let mut ui = Ui::new(320, 240);
    ui.set_platform(Platform::Other);
    let list = ui.add_list(ui.root()).unwrap();
    ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_selection_mode(list, mode).unwrap();
    let (rows, finds) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let names = NAMES.iter().map(|s| s.to_string()).collect();
    let src = Names { names, movable, rows: rows.clone(), finds: finds.clone(), own_find };
    ui.set_view_source(list, Box::new(src)).unwrap();
    ui.focus(list).unwrap();
    ui.layout();
    events(&mut ui);
    ListScene { ui, list, rows, finds }
}

fn cursor(ui: &mut Ui, view: WidgetId) -> Option<u64> {
    ui.view_cursor(view)
}

/// The physical rectangle of a list row by index (as of the last layout).
fn row_rect(ui: &Ui, list: WidgetId, index: usize) -> Rect {
    let (y0, h) = first_row(ui, list, 100);
    let r = ui.rect(list).unwrap();
    Rect { x: r.x, y: y0 + h * index as i32, w: r.w, h }
}

/// Where the first row (key `first`) of a view starts and how tall rows are, physical pixels.
fn first_row(ui: &Ui, view: WidgetId, first: u64) -> (i32, i32) {
    let r = ui.rect(view).unwrap();
    let at = |y: i32| ui.view_row_at_point(view, r.x + 2, y);
    let y0 = (r.y..r.y + r.h).find(|&y| at(y) == Some(first)).unwrap();
    let h = (y0..r.y + r.h).find(|&y| at(y) != Some(first)).unwrap() - y0;
    (y0, h)
}

#[test]
fn type_ahead_finds_rows_in_a_list() {
    let mut s = list_scene(SelectionMode::Single, false, false);
    let ui = &mut s.ui;
    assert!(ui.type_text("b"));
    assert_eq!(cursor(ui, s.list), Some(102)); // Banana
    assert_eq!(ui.selection(s.list), Some(vec![102]));
    assert_eq!(kinds(ui), [UiEventKind::Changed]);
    // The same letter again steps on through the rows starting with it, wrapping round.
    ui.type_text("b");
    assert_eq!(cursor(ui, s.list), Some(103)); // blueberry
    ui.type_text("B");
    assert_eq!(cursor(ui, s.list), Some(105)); // banana split
    ui.type_text("b");
    assert_eq!(cursor(ui, s.list), Some(102));
    // A pause starts again; more letters narrow from the cursor (which already matches).
    ui.step(1.1).unwrap();
    ui.type_text("c");
    assert_eq!(cursor(ui, s.list), Some(104));
    ui.type_text("H");
    assert_eq!(cursor(ui, s.list), Some(104));
    ui.step(1.1).unwrap();
    ui.type_text("ap");
    assert_eq!(cursor(ui, s.list), Some(100)); // "ap" from Cherry, wrapping: Apple
    ui.type_text("r");
    assert_eq!(cursor(ui, s.list), Some(101), "apricot");
    // No match leaves the cursor where it was (and still takes the text).
    assert!(ui.type_text("z"));
    assert_eq!(cursor(ui, s.list), Some(101));
    // Case is folded beyond ASCII.
    ui.step(2.0).unwrap();
    ui.type_text("é");
    assert_eq!(cursor(ui, s.list), Some(107));
    // A key the view uses ends the search: "a" then Down then "p" looks for "p", not "ap".
    ui.step(2.0).unwrap();
    ui.type_text("a");
    ui.key(brightkiln::keys::BK_K_DOWN, true, Mods::NONE);
    ui.type_text("p");
    assert_eq!(cursor(ui, s.list), Some(101), "no row starts with p: stays on apricot");
    // Without a focused view, typed text goes nowhere.
    ui.clear_focus();
    assert!(!ui.type_text("c"));
}

#[test]
fn type_ahead_asks_the_sources_own_find() {
    let mut s = list_scene(SelectionMode::Single, false, true);
    s.rows.store(0, Ordering::Relaxed);
    s.ui.type_text("d");
    assert_eq!(cursor(&mut s.ui, s.list), Some(106));
    assert_eq!(s.finds.load(Ordering::Relaxed), 1);
    // The default walk fills rows instead.
    let mut t = list_scene(SelectionMode::Single, false, false);
    t.rows.store(0, Ordering::Relaxed);
    t.ui.type_text("d");
    assert_eq!(cursor(&mut t.ui, t.list), Some(106));
    assert_eq!(t.finds.load(Ordering::Relaxed), 0);
    assert!(t.rows.load(Ordering::Relaxed) >= 7);
}

#[test]
fn space_inside_a_search_is_text_and_toggles_otherwise() {
    let mut s = list_scene(SelectionMode::Multi, false, false);
    let ui = &mut s.ui;
    ui.type_text("b");
    events(ui);
    assert!(ui.key(BK_K_SPACE, true, Mods::NONE));
    ui.key(BK_K_SPACE, false, Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![102]), "Space did not toggle");
    ui.type_text(" ");
    ui.type_text("s");
    assert_eq!(cursor(ui, s.list), Some(102), "\"b s\" matches nothing");
    ui.step(2.0).unwrap();
    ui.type_text("banana ");
    assert_eq!(cursor(ui, s.list), Some(105));
    // After the pause Space toggles again.
    ui.step(2.0).unwrap();
    events(ui);
    ui.key(BK_K_SPACE, true, Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![]));
}

#[test]
fn a_focused_view_keeps_printable_keys_from_shortcuts() {
    let mut s = list_scene(SelectionMode::Single, false, false);
    let ui = &mut s.ui;
    let cmd = ui.add_command(Some("bold")).unwrap();
    ui.bind_shortcut(cmd, Chord::new(BK_K_B, Mods::NONE), Scope::Global).unwrap();
    let ctrl = ui.add_command(Some("bookmark")).unwrap();
    ui.bind_shortcut(ctrl, Chord::new(BK_K_B, Mods::CTRL), Scope::Global).unwrap();
    assert!(!ui.key(BK_K_B, true, Mods::NONE));
    ui.key(BK_K_B, false, Mods::NONE);
    assert!(events(ui).is_empty());
    // With Ctrl it is a shortcut still; without a focused view, so is the plain key.
    ui.key(BK_K_B, true, Mods::CTRL);
    ui.key(BK_K_B, false, Mods::CTRL);
    assert_eq!(kinds(ui), [UiEventKind::Command { command: ctrl }]);
    ui.clear_focus();
    ui.key(BK_K_B, true, Mods::NONE);
    assert_eq!(kinds(ui), [UiEventKind::Command { command: cmd }]);
}

/// A tree: "Fruit" (expanded) holding three rows, then "Veg" holding two (collapsed); children movable.
struct Tree;

const FRUIT: [&str; 3] = ["Kiwi", "Lime", "Mango"];

impl RowSource for Tree {
    fn count(&mut self, parent: Option<u64>) -> usize {
        match parent {
            None => 2,
            Some(1) => 3,
            Some(2) => 2,
            _ => 0,
        }
    }
    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        match parent {
            None => {
                row.key = 1 + index as u64;
                row.cell(["Fruit", "Veg"][index]);
                row.has_children = true;
            }
            Some(p) => {
                row.key = p * 10 + index as u64;
                row.cell(if p == 1 { FRUIT[index] } else { ["Leek", "Onion"][index] });
                row.movable = true;
            }
        }
    }
    fn parent(&mut self, key: u64) -> Option<u64> {
        (key >= 10).then_some(key / 10)
    }
    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        match parent {
            None => (1..=2).contains(&key).then(|| key as usize - 1),
            Some(p) => (key / 10 == p).then_some((key % 10) as usize).filter(|&i| i < self.count(parent)),
        }
    }
}

fn tree_scene() -> (Ui, WidgetId) {
    let mut ui = Ui::new(320, 240);
    ui.set_platform(Platform::Other);
    let tree = ui.add_tree(ui.root()).unwrap();
    ui.set_size(tree, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_view_source(tree, Box::new(Tree)).unwrap();
    ui.set_expanded(tree, 1, true).unwrap();
    ui.focus(tree).unwrap();
    ui.layout();
    events(&mut ui);
    (ui, tree)
}

#[test]
fn type_ahead_in_a_tree_walks_the_shown_rows() {
    let (mut ui, tree) = tree_scene();
    ui.type_text("m");
    assert_eq!(ui.view_cursor(tree), Some(12)); // Mango, inside Fruit
    ui.step(2.0).unwrap();
    ui.type_text("o");
    assert_eq!(ui.view_cursor(tree), Some(12), "Onion is inside the collapsed Veg");
    ui.type_text("v"); // "ov": nothing
    ui.step(2.0).unwrap();
    ui.type_text("v");
    assert_eq!(ui.view_cursor(tree), Some(2));
}

// ---- rubber bands ----

/// The grid scene with `n` items, focused, laid out, its events dropped.
fn grid(n: usize) -> scene::ThumbScene {
    let mut s = thumb_scene(480, 320, 1.0, n);
    s.ui.focus(s.grid).unwrap();
    s.ui.layout();
    events(&mut s.ui);
    s
}

fn drag(ui: &mut Ui, from: (i32, i32), to: (i32, i32), mods: Mods) {
    ui.set_modifiers(mods);
    ui.pointer_button(1, true, from.0, from.1);
    ui.pointer_moved((from.0 + to.0) / 2, (from.1 + to.1) / 2);
    ui.pointer_moved(to.0, to.1);
    ui.pointer_button(1, false, to.0, to.1);
    ui.set_modifiers(Mods::NONE);
}

fn sel(ui: &Ui, view: WidgetId) -> Vec<usize> {
    ui.selection(view).unwrap().into_iter().map(|k| ((k - 1) / 7) as usize).collect()
}

#[test]
fn a_band_from_empty_space_selects_what_it_meets() {
    let mut s = grid(6); // two rows: four, then two
    let g = s.ui.rect(s.grid).unwrap();
    let empty = (g.x + 5, g.y + g.h - 5);
    assert_eq!(s.ui.view_row_at_point(s.grid, empty.0, empty.1), None);
    let c0 = centre(s.ui.thumbnail_rect(s.grid, key_of(0)).unwrap());
    drag(&mut s.ui, empty, c0, Mods::NONE);
    assert_eq!(sel(&s.ui, s.grid), [0, 4]);
    assert!(kinds(&mut s.ui).contains(&UiEventKind::Changed));
    assert_eq!(s.ui.view_cursor(s.grid), Some(key_of(0)), "the cursor goes to the item under the moving corner");
    // Shift adds to what was selected; Ctrl toggles.
    s.ui.set_selection(s.grid, &[key_of(3)]).unwrap();
    let c1 = centre(s.ui.thumbnail_rect(s.grid, key_of(1)).unwrap());
    drag(&mut s.ui, empty, c1, Mods::SHIFT);
    assert_eq!(sel(&s.ui, s.grid), [0, 1, 3, 4, 5]);
    drag(&mut s.ui, empty, c0, Mods::CTRL);
    assert_eq!(sel(&s.ui, s.grid), [1, 3, 5]);
    // A plain click on empty space clears; with Ctrl it does not.
    events(&mut s.ui);
    s.ui.set_modifiers(Mods::CTRL);
    s.ui.pointer_button(1, true, empty.0, empty.1);
    s.ui.pointer_button(1, false, empty.0, empty.1);
    s.ui.set_modifiers(Mods::NONE);
    assert_eq!(sel(&s.ui, s.grid), [1, 3, 5]);
    s.ui.pointer_button(1, true, empty.0, empty.1);
    s.ui.pointer_button(1, false, empty.0, empty.1);
    assert_eq!(sel(&s.ui, s.grid), Vec::<usize>::new());
    assert_eq!(kinds(&mut s.ui), [UiEventKind::Changed]);
    // Moving less than three pixels is still a click.
    s.ui.set_selection(s.grid, &[key_of(2)]).unwrap();
    s.ui.pointer_button(1, true, empty.0, empty.1);
    s.ui.pointer_moved(empty.0 + 2, empty.1 - 1);
    s.ui.pointer_button(1, false, empty.0 + 2, empty.1 - 1);
    assert_eq!(sel(&s.ui, s.grid), Vec::<usize>::new());
}

#[test]
fn escape_puts_the_selection_back() {
    let mut s = grid(6);
    let g = s.ui.rect(s.grid).unwrap();
    let empty = (g.x + 5, g.y + g.h - 5);
    s.ui.set_selection(s.grid, &[key_of(2)]).unwrap();
    let c1 = centre(s.ui.thumbnail_rect(s.grid, key_of(1)).unwrap());
    s.ui.pointer_button(1, true, empty.0, empty.1);
    s.ui.pointer_moved(c1.0, c1.1);
    assert_eq!(sel(&s.ui, s.grid), [0, 1, 4, 5]);
    events(&mut s.ui);
    assert!(s.ui.key(BK_K_ESCAPE, true, Mods::NONE));
    assert_eq!(sel(&s.ui, s.grid), [2]);
    assert_eq!(kinds(&mut s.ui), [UiEventKind::Changed]);
    // The press is over: moving and letting go change nothing.
    s.ui.pointer_moved(c1.0 + 30, c1.1);
    s.ui.pointer_button(1, false, c1.0 + 30, c1.1);
    assert_eq!(sel(&s.ui, s.grid), [2]);
    // A band in a view that selects one row at most does not start.
    s.ui.set_selection_mode(s.grid, SelectionMode::Single).unwrap();
    drag(&mut s.ui, empty, c1, Mods::NONE);
    assert_eq!(sel(&s.ui, s.grid), [2]);
}

#[test]
fn a_band_past_the_edge_scrolls_on_each_step() {
    let mut s = grid(400);
    let r0 = s.ui.thumbnail_rect(s.grid, key_of(0)).unwrap();
    let r1 = s.ui.thumbnail_rect(s.grid, key_of(1)).unwrap();
    // The gap between the first two items' cells (each cell is the box and its padding).
    let gap = (r1.x - (r1.x - r0.x - r0.w) / 2 - 1, r0.y + 10);
    assert_eq!(s.ui.view_row_at_point(s.grid, gap.0, gap.1), None);
    let g = s.ui.rect(s.grid).unwrap();
    s.ui.pointer_button(1, true, gap.0, gap.1);
    s.ui.pointer_moved(gap.0 + 20, g.y + g.h + 50);
    let n0 = s.ui.selection(s.grid).unwrap().len();
    assert_eq!(s.ui.scroll_offset(s.grid), Some((0.0, 0.0)));
    for _ in 0..10 {
        s.ui.step(0.1).unwrap();
    }
    let off = s.ui.scroll_offset(s.grid).unwrap().1;
    // 50 px past the grid (51 past its rows' edge, inside its border): 10 px a second for each, for a second.
    assert!((off - 510.0).abs() < 1.0, "{off}");
    let n1 = s.ui.selection(s.grid).unwrap().len();
    assert!(n1 > n0, "{n0} -> {n1}");
    // Inside the view again, the scrolling stops.
    s.ui.pointer_moved(gap.0 + 20, g.y + 100);
    s.ui.step(0.5).unwrap();
    assert_eq!(s.ui.scroll_offset(s.grid).unwrap().1, off);
    s.ui.pointer_button(1, false, gap.0 + 20, g.y + 100);
    // Without a band, stepping scrolls nothing.
    s.ui.pointer_moved(gap.0, g.y + g.h + 50);
    s.ui.step(0.5).unwrap();
    assert_eq!(s.ui.scroll_offset(s.grid).unwrap().1, off);
}

#[test]
fn a_band_from_a_row_past_its_text() {
    let mut s = list_scene(SelectionMode::Multi, false, false);
    let ui = &mut s.ui;
    let (r1, r3) = (row_rect(ui, s.list, 1), row_rect(ui, s.list, 3));
    let past = (r1.x + r1.w - 10, r1.y + r1.h / 2);
    // A click there selects the row as before.
    ui.pointer_button(1, true, past.0, past.1);
    ui.pointer_button(1, false, past.0, past.1);
    assert_eq!(ui.selection(s.list), Some(vec![101]));
    // A drag from there bands.
    drag(ui, past, (past.0 - 30, r3.y + 2), Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![101, 102, 103]));
    assert_eq!(cursor(ui, s.list), Some(103));
    // A drag from the text itself does not.
    let on_text = (r1.x + 8, r1.y + r1.h / 2);
    drag(ui, on_text, (on_text.0, r3.y + 2), Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![101]));
    // Below the last row is empty space.
    let r = ui.rect(s.list).unwrap();
    drag(ui, (r.x + 10, r.y + r.h - 4), (r.x + 10, row_rect(ui, s.list, 6).y + 1), Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![106, 107]));
}

// ---- rows moved ----

fn moved(ui: &mut Ui) -> Vec<(u64, u32)> {
    events(ui)
        .into_iter()
        .filter_map(|e| match e.kind {
            UiEventKind::RowMoved { key, index } => Some((key, index)),
            _ => None,
        })
        .collect()
}

#[test]
fn movable_rows_are_dragged_among_their_siblings() {
    let mut s = list_scene(SelectionMode::Single, true, false);
    let ui = &mut s.ui;
    let at = |ui: &Ui, i: usize| {
        let r = row_rect(ui, s.list, i);
        (r.x + 20, r.y + r.h / 2)
    };
    let top = |ui: &Ui, i: usize| {
        let r = row_rect(ui, s.list, i);
        (r.x + 20, r.y + 1)
    };
    // Row 1 dropped just above row 4: it becomes index 3 (counted with it taken out).
    drag(ui, at(ui, 1), top(ui, 4), Mods::NONE);
    assert_eq!(moved(ui), [(101, 3)]);
    // Row 4 dropped at the top.
    drag(ui, at(ui, 4), top(ui, 0), Mods::NONE);
    assert_eq!(moved(ui), [(104, 0)]);
    // Past the last row: the end.
    let r = ui.rect(s.list).unwrap();
    drag(ui, at(ui, 2), (r.x + 20, r.y + r.h - 3), Mods::NONE);
    assert_eq!(moved(ui), [(102, 7)]);
    // Where it was, or just below itself: nothing.
    drag(ui, at(ui, 2), top(ui, 3), Mods::NONE);
    drag(ui, at(ui, 2), (at(ui, 2).0, at(ui, 2).1 + 4), Mods::NONE);
    assert!(moved(ui).is_empty());
    // Escape cancels.
    let (a, b) = (at(ui, 1), top(ui, 5));
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_moved(b.0, b.1);
    assert!(ui.key(BK_K_ESCAPE, true, Mods::NONE));
    ui.pointer_button(1, false, b.0, b.1);
    assert!(moved(ui).is_empty());
    // Rows that are not movable are not dragged.
    let mut t = list_scene(SelectionMode::Single, false, false);
    let (a, b) = {
        let (r1, r4) = (row_rect(&t.ui, t.list, 1), row_rect(&t.ui, t.list, 4));
        ((r1.x + 20, r1.y + 5), (r4.x + 20, r4.y + 1))
    };
    drag(&mut t.ui, a, b, Mods::NONE);
    assert!(moved(&mut t.ui).is_empty());
}

#[test]
fn tree_rows_move_among_their_own_siblings() {
    let (mut ui, tree) = tree_scene();
    // Shown: Fruit, Kiwi, Lime, Mango, Veg.
    let r = ui.rect(tree).unwrap();
    let (y0, h) = first_row(&ui, tree, 1);
    let row = |i: i32| (r.x + 60, y0 + h * i + h / 2);
    // Kiwi to just above Mango: index 1.
    drag(&mut ui, row(1), (r.x + 60, y0 + h * 3 + 1), Mods::NONE);
    assert_eq!(moved(&mut ui), [(10, 1)]);
    // Kiwi onto Veg's row (past its siblings): the end.
    drag(&mut ui, row(1), row(4), Mods::NONE);
    assert_eq!(moved(&mut ui), [(10, 2)]);
    // Mango above Fruit: the start of its own siblings.
    drag(&mut ui, row(3), (r.x + 60, y0 + 1), Mods::NONE);
    assert_eq!(moved(&mut ui), [(12, 0)]);
}

/// A grid source of `n` movable items keyed `key_of`.
struct MovableItems(usize);

impl RowSource for MovableItems {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        self.0
    }
    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        row.key = key_of(index);
        row.cell(&format!("Item {index}"));
        row.movable = true;
    }
}

#[test]
fn grid_items_move_by_the_gap_nearest_the_pointer() {
    let mut s = grid(8);
    s.ui.set_view_source(s.grid, Box::new(MovableItems(8))).unwrap();
    s.ui.layout();
    events(&mut s.ui);
    let rect = |ui: &Ui, i: usize| ui.thumbnail_rect(s.grid, key_of(i)).unwrap();
    let (r5, r6) = (rect(&s.ui, 5), rect(&s.ui, 6));
    let between = ((r5.x + r5.w + r6.x) / 2, r5.y + r5.h / 2);
    let c0 = centre(rect(&s.ui, 0));
    drag(&mut s.ui, c0, between, Mods::NONE);
    assert_eq!(moved(&mut s.ui), [(key_of(0), 5)]);
    // Item 7 to the left of item 4 (the second row's start).
    let (r4, c7) = (rect(&s.ui, 4), centre(rect(&s.ui, 7)));
    drag(&mut s.ui, c7, (r4.x - 4, r4.y + 10), Mods::NONE);
    assert_eq!(moved(&mut s.ui), [(key_of(7), 4)]);
}

// ---- a grid's display map ----

/// Inverts red, green and blue; `key` names it.
struct Invert(u64);

impl ColorMap for Invert {
    fn map_rgba8(&self, px: &mut [u8]) {
        for p in px.as_chunks_mut::<4>().0 {
            for c in &mut p[..3] {
                *c = 255 - *c;
            }
        }
    }
    fn key(&self) -> u64 {
        self.0
    }
}

#[test]
fn a_grid_shows_thumbnails_through_its_display_map() {
    let mut plain = grid(6);
    let mut mapped = grid(6);
    assert!(!mapped.ui.thumbnail_has_display(mapped.grid));
    mapped.ui.set_thumbnail_display(mapped.grid, Some(Arc::new(Invert(1)))).unwrap();
    assert!(mapped.ui.thumbnail_has_display(mapped.grid));
    for s in [&mut plain, &mut mapped] {
        s.ui.set_thumbnail(s.grid, key_of(1), &picture(1)).unwrap();
    }
    let a = plain.ui.image_pixels(plain.ui.thumbnail_image(plain.grid, key_of(1)).unwrap()).unwrap();
    let b = mapped.ui.image_pixels(mapped.ui.thumbnail_image(mapped.grid, key_of(1)).unwrap()).unwrap();
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let mut inverted = a.as_bytes().to_vec();
    Invert(1).map_rgba8(&mut inverted);
    assert_eq!(b.as_bytes(), &inverted[..]);
    // An equal key keeps the copies; another drops them and asks again.
    let s = &mut mapped;
    wanted(&mut s.ui);
    s.ui.set_thumbnail_display(s.grid, Some(Arc::new(Invert(1)))).unwrap();
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(1));
    s.ui.set_thumbnail_display(s.grid, Some(Arc::new(Invert(2)))).unwrap();
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(0));
    assert_eq!(wanted(&mut s.ui).len(), 6);
    s.ui.set_thumbnail(s.grid, key_of(1), &picture(1)).unwrap();
    s.ui.set_thumbnail_display(s.grid, None).unwrap();
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(0));
    assert!(!s.ui.thumbnail_has_display(s.grid));
}

#[test]
fn a_dialog_of_a_fixed_size_keeps_it_within_the_viewport() {
    for (vw, vh, want) in [(800u32, 600u32, (500, 350)), (400, 300, (400 - 2 * 16, 300 - 2 * 16))] {
        let mut ui = Ui::new(vw, vh);
        let d = ui.add_dialog("Open").unwrap();
        ui.set_size(d, Size::Fixed(500.0), Size::Fixed(350.0)).unwrap();
        let body = ui.dialog_body(d).unwrap();
        ui.set_scroll_axes(body, false, false).unwrap();
        let list = ui.add_list(body).unwrap();
        ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        ui.open_dialog(d).unwrap();
        ui.layout();
        let r = ui.rect(d).unwrap();
        assert_eq!((r.w, r.h), want, "{vw}x{vh}");
        // The body's list fills it (no scrolling of the body).
        let l = ui.rect(list).unwrap();
        assert!(l.h > want.1 / 2, "{l:?}");
    }
}

#[test]
fn tab_in_a_completing_text_input_queues_complete() {
    use brightkiln::keys::BK_K_TAB;
    let mut ui = Ui::new(320, 120);
    let col = ui.add_column(ui.root()).unwrap();
    let a = ui.add_text_input(col, "/ho").unwrap();
    let b = ui.add_text_input(col, "").unwrap();
    assert!(!ui.tab_completes(a));
    ui.set_tab_completes(a, true).unwrap();
    assert!(ui.tab_completes(a));
    assert!(ui.set_tab_completes(col, true).is_err());
    ui.layout();
    ui.focus(a).unwrap();
    events(&mut ui);
    assert!(ui.key(BK_K_TAB, true, Mods::NONE));
    assert_eq!(events(&mut ui), [UiEvent { widget: a, kind: UiEventKind::Complete }]);
    assert_eq!(ui.focused(), Some(a));
    // Shift+Tab still moves the focus; a plain input moves it on.
    ui.focus(b).unwrap();
    ui.key(BK_K_TAB, true, Mods::SHIFT);
    assert_eq!(ui.focused(), Some(a));
    ui.set_tab_completes(a, false).unwrap();
    ui.key(BK_K_TAB, true, Mods::NONE);
    assert_eq!(ui.focused(), Some(b));
}

// ---- goldens ----

fn compare_golden(name: &str, s: &Surface) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(s).unwrap()).unwrap();
        return;
    }
    let expected =
        imageio::decode(&std::fs::read(&path).unwrap_or_else(|_| panic!("missing {}", path.display()))).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(s).unwrap()).ok();
            panic!("golden mismatch for {name}: {other:?}; actual saved to target/golden-failures");
        }
    }
}

#[test]
fn golden_gestures() {
    for (scale, tag) in [(1.0f32, "1"), (2.0, "2")] {
        // A band held over a grid of thumbnails, from a gap down and to the right.
        let (w, h) = ((420.0 * scale) as u32, (300.0 * scale) as u32);
        let mut s = thumb_scene(w, h, scale, 6);
        s.ui.set_thumbnail_size(s.grid, 72.0).unwrap();
        s.ui.focus(s.grid).unwrap();
        for k in wanted(&mut s.ui) {
            s.ui.set_thumbnail(s.grid, k, &picture(((k - 1) / 7) as usize)).unwrap();
        }
        s.ui.layout();
        let g = s.ui.rect(s.grid).unwrap();
        let c5 = centre(s.ui.thumbnail_rect(s.grid, key_of(5)).unwrap());
        let empty = (g.x + (3.0 * scale) as i32, g.y + g.h - (6.0 * scale) as i32);
        assert_eq!(s.ui.view_row_at_point(s.grid, empty.0, empty.1), None);
        s.ui.pointer_button(1, true, empty.0, empty.1);
        s.ui.pointer_moved(c5.0, c5.1);
        compare_golden(&format!("ui_gestures_band_{tag}"), &shot(&mut s.ui));
        // A row held between two others in a list.
        let mut ui = Ui::new((260.0 * scale) as u32, (200.0 * scale) as u32);
        ui.set_scale(scale).unwrap();
        ui.set_platform(Platform::Other);
        let list = ui.add_list(ui.root()).unwrap();
        ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        let names = NAMES[..7].iter().map(|s| s.to_string()).collect(); // bk_sans has no É
        let zero = Arc::new(AtomicUsize::new(0));
        let src = Names { names, movable: true, rows: zero.clone(), finds: zero, own_find: false };
        ui.set_view_source(list, Box::new(src)).unwrap();
        ui.focus(list).unwrap();
        ui.layout();
        let (r1, r4) = (row_rect(&ui, list, 1), row_rect(&ui, list, 4));
        ui.pointer_button(1, true, r1.x + 30, r1.y + r1.h / 2);
        ui.pointer_moved(r4.x + 40, r4.y + (2.0 * scale) as i32);
        compare_golden(&format!("ui_gestures_move_{tag}"), &shot(&mut ui));
    }
}

/// The fruit tree with every row movable and the top rows holding rows (0.34).
struct Folders;

impl RowSource for Folders {
    fn count(&mut self, parent: Option<u64>) -> usize {
        Tree.count(parent)
    }
    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        Tree.row(parent, index, row);
        row.movable = true;
        row.holds_rows = parent.is_none();
    }
    fn parent(&mut self, key: u64) -> Option<u64> {
        Tree.parent(key)
    }
    fn find(&mut self, parent: Option<u64>, key: u64) -> Option<usize> {
        Tree.find(parent, key)
    }
}

fn moved_to(ui: &mut Ui) -> Vec<UiEventKind> {
    events(ui)
        .into_iter()
        .filter(|e| matches!(e.kind, UiEventKind::RowMoved { .. } | UiEventKind::RowMovedTo { .. }))
        .map(|e| e.kind)
        .collect()
}

#[test]
fn tree_rows_move_anywhere_when_asked() {
    let (mut ui, tree) = tree_scene();
    assert!(!ui.rows_move_anywhere(tree));
    ui.set_view_source(tree, Box::new(Folders)).unwrap();
    ui.set_rows_move_anywhere(tree, true).unwrap();
    assert!(ui.rows_move_anywhere(tree));
    ui.layout();
    // Shown: Fruit, Kiwi, Lime, Mango, Veg.
    let r = ui.rect(tree).unwrap();
    let (y0, h) = first_row(&ui, tree, 1);
    let row = |i: i32| (r.x + 60, y0 + h * i + h / 2);
    let at = |i: i32, part: f32| (r.x + 60, y0 + h * i + (h as f32 * part) as i32);
    // Kiwi into the middle of Veg: into it, first.
    drag(&mut ui, row(1), row(4), Mods::NONE);
    assert_eq!(moved_to(&mut ui), [UiEventKind::RowMovedTo { key: 10, parent: Some(2), index: 0 }]);
    // Kiwi above Veg: the top level, where Veg is.
    drag(&mut ui, row(1), at(4, 0.1), Mods::NONE);
    assert_eq!(moved_to(&mut ui), [UiEventKind::RowMovedTo { key: 10, parent: None, index: 1 }]);
    // Among its own siblings it is still RowMoved.
    drag(&mut ui, row(1), at(3, 0.05), Mods::NONE);
    assert_eq!(moved_to(&mut ui), [UiEventKind::RowMoved { key: 10, index: 1 }]);
    // Below an expanded row is its first child: Kiwi there stays where it is.
    drag(&mut ui, row(1), at(0, 0.9), Mods::NONE);
    assert!(moved_to(&mut ui).is_empty());
    // Fruit never goes into itself or a row under it.
    drag(&mut ui, row(0), at(2, 0.9), Mods::NONE);
    assert!(moved_to(&mut ui).is_empty());
    // Fruit into Veg.
    drag(&mut ui, row(0), row(4), Mods::NONE);
    assert_eq!(moved_to(&mut ui), [UiEventKind::RowMovedTo { key: 1, parent: Some(2), index: 0 }]);
    // Only trees and tables take it.
    let list = ui.add_list(ui.root()).unwrap();
    assert!(ui.set_rows_move_anywhere(list, true).is_err());
}

// ---- rows dragged out (0.36 4c) ----

#[test]
fn rows_are_dragged_out_of_a_view() {
    let mut s = list_scene(SelectionMode::Multi, false, false);
    let ui = &mut s.ui;
    let on = |ui: &Ui, i: usize| {
        let r = row_rect(ui, s.list, i);
        (r.x + 8, r.y + r.h / 2)
    };
    // off at first
    drag(ui, on(ui, 1), on(ui, 3), Mods::NONE);
    assert!(!kinds(ui).iter().any(|k| matches!(k, UiEventKind::DragOut { .. })));
    ui.set_rows_drag_out(s.list, true).unwrap();
    assert!(ui.rows_drag_out(s.list));
    // a press on another row selects it, and it is what is dragged; the press is over then
    let (a, b) = (on(ui, 2), on(ui, 5));
    ui.pointer_moved(a.0, a.1);
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_moved(a.0 + 1, a.1 + 1);
    assert_eq!(kinds(ui), [UiEventKind::Changed], "not far enough yet");
    ui.pointer_moved(b.0, b.1);
    ui.pointer_moved(b.0 + 9, b.1);
    assert_eq!(kinds(ui), [UiEventKind::DragOut { key: 102 }]);
    ui.pointer_button(1, false, b.0, b.1);
    assert!(kinds(ui).is_empty());
    assert_eq!(ui.selection(s.list), Some(vec![102]));
    // several stay while one of them is pressed; let go without a drag, it is a click
    ui.set_selection(s.list, &[101, 102, 104]).unwrap();
    events(ui);
    drag(ui, on(ui, 1), on(ui, 6), Mods::NONE);
    assert_eq!(kinds(ui), [UiEventKind::DragOut { key: 101 }]);
    assert_eq!(ui.selection(s.list), Some(vec![101, 102, 104]));
    let a = on(ui, 4);
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_button(1, false, a.0, a.1);
    assert_eq!((kinds(ui), ui.selection(s.list)), (vec![UiEventKind::Changed], Some(vec![104])));
    // Ctrl takes a row off: nothing to drag
    ui.set_modifiers(Mods::CTRL);
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_moved(a.0 + 40, a.1);
    ui.pointer_button(1, false, a.0 + 40, a.1);
    ui.set_modifiers(Mods::NONE);
    assert_eq!((kinds(ui), ui.selection(s.list)), (vec![UiEventKind::Changed], Some(vec![])));
    // past the text it is a band still
    let r1 = row_rect(ui, s.list, 1);
    drag(ui, (r1.x + r1.w - 10, r1.y + 4), (r1.x + r1.w - 40, row_rect(ui, s.list, 3).y + 2), Mods::NONE);
    assert_eq!(ui.selection(s.list), Some(vec![101, 102, 103]));
    assert!(!kinds(ui).iter().any(|k| matches!(k, UiEventKind::DragOut { .. })));
    assert!(ui.set_rows_drag_out(ui.root(), true).is_err());
}
