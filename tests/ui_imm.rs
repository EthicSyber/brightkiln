//! The immediate-style helper: reuse, removal, events, ids and random frame sequences.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::{Size, Ui, UiError, WidgetId, WidgetKind};
use brightkiln::Surface;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn click(ui: &mut Ui, id: WidgetId) {
    ui.layout();
    let r = ui.rect(id).unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn end_frame(ui: &mut Ui) {
    let mut s = Surface::new(320, 240);
    ui.draw(&mut s);
}

#[test]
fn widgets_are_reused_and_removed() {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let frame = |ui: &mut Ui, extra: bool| {
        ui.imm_begin(panel).unwrap();
        ui.imm_label("a").unwrap();
        if extra {
            ui.imm_button("extra").unwrap();
        }
        ui.imm_begin_row().unwrap();
        ui.imm_label("b").unwrap();
        ui.imm_end_scope().unwrap();
        assert!(!ui.imm_button("ok").unwrap());
        ui.imm_end().unwrap();
        ui.children(panel).unwrap().to_vec()
    };
    let f1 = frame(&mut ui, true);
    assert_eq!(f1.len(), 4);
    assert_eq!(frame(&mut ui, true), f1, "ids are stable");
    let f3 = frame(&mut ui, false);
    // Per-kind positions: "ok" is now the first button, so it takes the "extra" button's widget; the second goes.
    assert_eq!(f3, vec![f1[0], f1[2], f1[1]]);
    assert!(!ui.contains(f1[3]));
    assert_eq!(ui.text(f3[2]), Some("ok"));
    // A row's children are reused too.
    let row = f1[2];
    let b = ui.children(row).unwrap()[0];
    frame(&mut ui, false);
    assert_eq!(ui.children(row).unwrap(), &[b]);
    // Nothing called: everything goes.
    ui.imm_begin(panel).unwrap();
    ui.imm_end().unwrap();
    assert!(ui.children(panel).unwrap().is_empty());
    assert!(!ui.contains(row) && !ui.contains(b));
}

#[test]
fn ids_follow_items_through_a_list() {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let frame = |ui: &mut Ui, items: &[&str]| {
        ui.imm_begin(panel).unwrap();
        let mut ids = BTreeMap::new();
        for it in items {
            ui.imm_id(it).unwrap();
            ui.imm_button(it).unwrap();
            ids.insert(it.to_string(), ui.imm_last().unwrap());
        }
        ui.imm_end().unwrap();
        ids
    };
    let a = frame(&mut ui, &["x", "y", "z"]);
    let b = frame(&mut ui, &["z", "x"]);
    assert_eq!((a["x"], a["z"]), (b["x"], b["z"]));
    assert!(!ui.contains(a["y"]));
    assert_eq!(ui.children(panel).unwrap(), &[b["z"], b["x"]], "call order");
    // A used id is refused the second time in one scope, but fine for another kind or scope.
    ui.imm_begin(panel).unwrap();
    ui.imm_id("k").unwrap();
    ui.imm_button("1").unwrap();
    ui.imm_id("k").unwrap();
    assert!(matches!(ui.imm_button("2"), Err(UiError::Immediate(_))));
    ui.imm_id("k").unwrap();
    ui.imm_label("3").unwrap();
    ui.imm_begin_row().unwrap();
    ui.imm_id("k").unwrap();
    ui.imm_button("4").unwrap();
    ui.imm_end().unwrap(); // also closes the row
    assert_eq!(ui.children(panel).unwrap().len(), 3);
}

#[test]
fn events_come_back_on_the_next_call() {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let (mut on, mut v, mut name) = (false, 2.0_f32, String::from("ab"));
    let frame = |ui: &mut Ui, on: &mut bool, v: &mut f32, name: &mut String| {
        ui.imm_begin(panel).unwrap();
        let clicked = ui.imm_button("go").unwrap();
        let c = ui.imm_checkbox("on", on).unwrap();
        let s = ui.imm_slider(0.0, 10.0, v).unwrap();
        let t = ui.imm_text_input(name).unwrap();
        let sub = ui.submitted(ui.imm_last().unwrap());
        ui.imm_end().unwrap();
        (clicked, c, s, t, sub)
    };
    assert_eq!(frame(&mut ui, &mut on, &mut v, &mut name), (false, false, false, false, false));
    let ids = ui.children(panel).unwrap().to_vec();
    end_frame(&mut ui);

    click(&mut ui, ids[0]);
    click(&mut ui, ids[1]);
    assert_eq!(frame(&mut ui, &mut on, &mut v, &mut name), (true, true, false, false, false));
    assert!(on);
    end_frame(&mut ui);
    assert_eq!(frame(&mut ui, &mut on, &mut v, &mut name), (false, false, false, false, false), "answered once");

    // The app changes its values: the widgets follow, and no change is reported.
    on = false;
    v = 7.0;
    name = "app".into();
    assert_eq!(frame(&mut ui, &mut on, &mut v, &mut name), (false, false, false, false, false));
    assert_eq!((ui.checked(ids[1]), ui.value(ids[2]), ui.text(ids[3])), (Some(false), Some(7.0), Some("app")));

    // The user edits the slider and the text and presses Enter.
    ui.set_value(ids[2], 3.0).unwrap(); // stands in for a drag (no event needed by the helper)
    ui.focus(ids[3]).unwrap();
    ui.type_text("!");
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(frame(&mut ui, &mut on, &mut v, &mut name), (false, false, true, true, true));
    assert_eq!((v, name.as_str()), (3.0, "app!"));
    end_frame(&mut ui);
    assert!(!frame(&mut ui, &mut on, &mut v, &mut name).4);

    // Out of range: shown clamped, the app's value left alone and nothing reported.
    v = 50.0;
    assert!(!frame(&mut ui, &mut on, &mut v, &mut name).2);
    assert_eq!((v, ui.value(ids[2])), (50.0, Some(10.0)));
    assert!(!frame(&mut ui, &mut on, &mut v, &mut name).2);
}

#[test]
fn slider_range_and_grid_columns_change_in_place() {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let mut v = 5.0;
    for (max, cols) in [(10.0, 2), (4.0, 3)] {
        ui.imm_begin(panel).unwrap();
        let g = ui.imm_begin_grid(&vec![Size::Fit; cols]).unwrap();
        assert_eq!(ui.imm_created(), cols == 2);
        assert!(!ui.imm_slider(0.0, max, &mut v).unwrap());
        let s = ui.imm_last().unwrap();
        ui.imm_end_scope().unwrap();
        ui.imm_end().unwrap();
        assert_eq!(ui.slider_range(s), Some((0.0, max)));
        assert_eq!(ui.value(s), Some(5.0_f32.min(max)));
        assert_eq!(ui.kind(g), Some(WidgetKind::Grid));
    }
    assert_eq!(v, 5.0);
}

#[test]
fn misuse_is_refused() {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let label = ui.add_label(panel, "kept").unwrap();
    let imm = |r: Result<(), UiError>| matches!(r, Err(UiError::Immediate(_)));
    assert!(matches!(ui.imm_label("x"), Err(UiError::Immediate(_))));
    assert!(imm(ui.imm_end()));
    assert!(imm(ui.imm_id("x")));
    assert_eq!(ui.imm_begin(label), Err(UiError::NotAContainer));
    assert_eq!(ui.imm_begin(WidgetId(99)), Err(UiError::NoSuchWidget));
    ui.imm_begin(panel).unwrap();
    assert!(ui.imm_active());
    assert!(imm(ui.imm_begin(panel)));
    assert!(imm(ui.imm_end_scope()));
    let mut v = f32::NAN;
    assert!(matches!(ui.imm_slider(0.0, 1.0, &mut v), Err(UiError::InvalidValue(_))));
    assert!(ui.imm_begin_grid(&[]).is_err());
    let b = ui.imm_label("mine").unwrap();
    ui.imm_end().unwrap();
    assert!(!ui.imm_active());
    assert_eq!(ui.children(panel).unwrap(), &[b, label], "other children are kept after the helper's");
    // A widget removed behind the helper's back is made again.
    ui.remove(b).unwrap();
    ui.imm_begin(panel).unwrap();
    let c = ui.imm_label("mine").unwrap();
    assert!(c != b && ui.imm_created());
    ui.imm_end().unwrap();
    // Two panels keep their own state.
    let other = ui.add_row(ui.root()).unwrap();
    ui.imm_begin(other).unwrap();
    let d = ui.imm_label("o").unwrap();
    ui.imm_end().unwrap();
    ui.imm_begin(panel).unwrap();
    assert_eq!(ui.imm_label("mine"), Ok(c));
    ui.imm_end().unwrap();
    assert!(ui.contains(d));
}

// ---- random frame sequences

/// One call: (op, key) where op picks label/button/checkbox/slider/text/row/column/end and key 0 means none.
type Op = (u8, u8);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum K {
    Label,
    Button,
    Checkbox,
    Slider,
    Text,
    Row,
    Column,
}

/// A widget's place: the (kind, key) of each scope from the panel down, with its own last.
type Path = Vec<(K, String)>;

/// The model's view of one open scope: its path, auto counters, keys used, expected children and widget.
type ModelScope = (Path, BTreeMap<K, u32>, Vec<(K, String)>, Vec<WidgetId>, WidgetId);

/// Run frames on a Ui, returning each frame's (path, id, kind) list in call order, and checking the tree.
fn run(frames: &[Vec<Op>]) -> Vec<Vec<(Path, WidgetId)>> {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    let mut out = Vec::new();
    for ops in frames {
        ui.imm_begin(panel).unwrap();
        // Model: a stack of (path prefix, auto counters, used keys, expected children).
        let mut stack: Vec<ModelScope> = vec![(Vec::new(), BTreeMap::new(), Vec::new(), Vec::new(), panel)];
        let mut got = Vec::new();
        let (mut b, mut f, mut t) = (false, 0.5_f32, String::new());
        for &(op, key) in ops {
            let kind = match op % 8 {
                0 => K::Label,
                1 => K::Button,
                2 => K::Checkbox,
                3 => K::Slider,
                4 => K::Text,
                5 => K::Row,
                6 => K::Column,
                _ => {
                    let r = ui.imm_end_scope();
                    if stack.len() > 1 {
                        r.unwrap();
                        let (_, _, _, kids, id) = stack.pop().unwrap();
                        assert_eq!(ui.children(id).unwrap(), &kids[..]);
                    } else {
                        assert!(r.is_err());
                    }
                    continue;
                }
            };
            if key > 0 {
                ui.imm_id(&format!("k{}", key % 3)).unwrap();
            }
            let top = stack.last_mut().unwrap();
            let k = if key > 0 {
                format!("n{}", key % 3)
            } else {
                let n = top.1.entry(kind).or_insert(0);
                *n += 1;
                format!("a{}", *n - 1)
            };
            let dup = top.2.contains(&(kind, k.clone()));
            let r = match kind {
                K::Label => ui.imm_label("l"),
                K::Button => ui.imm_button("b").map(|_| WidgetId(0)),
                K::Checkbox => ui.imm_checkbox("c", &mut b).map(|_| WidgetId(0)),
                K::Slider => ui.imm_slider(0.0, 1.0, &mut f).map(|_| WidgetId(0)),
                K::Text => ui.imm_text_input(&mut t).map(|_| WidgetId(0)),
                K::Row => ui.imm_begin_row(),
                K::Column => ui.imm_begin_column(),
            };
            if dup {
                assert!(matches!(r, Err(UiError::Immediate(_))));
                continue;
            }
            r.unwrap();
            let id = ui.imm_last().unwrap();
            top.2.push((kind, k.clone()));
            top.3.push(id);
            let mut path = top.0.clone();
            path.push((kind, k));
            got.push((path.clone(), id));
            if matches!(kind, K::Row | K::Column) {
                stack.push((path, BTreeMap::new(), Vec::new(), Vec::new(), id));
            }
        }
        ui.imm_end().unwrap();
        while let Some((_, _, _, kids, id)) = stack.pop() {
            assert_eq!(ui.children(id).unwrap(), &kids[..], "children follow the calls");
        }
        out.push(got);
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn random_frames_reconcile(flat in prop::collection::vec((0u8..24, 0u8..6), 0..120), cuts in prop::collection::vec(0usize..120, 1..6)) {
        // Split the flat list into frames at the cut points.
        let mut cuts = cuts;
        cuts.push(flat.len());
        cuts.sort_unstable();
        let mut frames = Vec::new();
        let mut at = 0;
        for c in cuts {
            let c = c.min(flat.len());
            frames.push(flat[at..c.max(at)].to_vec());
            at = c.max(at);
        }
        frames.push(frames[0].clone()); // and the first frame again at the end
        let a = run(&frames);
        prop_assert_eq!(&a, &run(&frames), "deterministic");
        // Ids: a path called in two consecutive frames keeps its id; anything else gets a new one.
        let mut seen = std::collections::BTreeSet::new();
        for w in 0..a.len() {
            let prev: BTreeMap<&Path, WidgetId> = if w > 0 { a[w - 1].iter().map(|(p, i)| (p, *i)).collect() } else { BTreeMap::new() };
            for (p, id) in &a[w] {
                match prev.get(p) {
                    Some(old) => prop_assert_eq!(old, id),
                    None => prop_assert!(seen.insert(*id), "a fresh id"),
                }
                seen.insert(*id);
            }
        }
    }
}

// ---- panels: splits, tabs, scroll boxes and dock panels

use brightkiln::ui::{DockTarget, Orientation, UiEventKind};

/// One frame of a tabs panel with these pages (by id), each holding a label; returns the tabs and which pages show.
fn tabs_frame(ui: &mut Ui, panel: WidgetId, pages: &[&str]) -> (WidgetId, Vec<bool>) {
    ui.imm_begin(panel).unwrap();
    let tabs = ui.imm_begin_tabs().unwrap();
    if ui.imm_created() {
        ui.set_size(tabs, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    }
    let mut shown = Vec::new();
    for name in pages {
        ui.imm_id(name).unwrap();
        shown.push(ui.imm_begin_tab(&format!("Page {name}")).unwrap());
        ui.imm_label(name).unwrap();
        ui.imm_end_scope().unwrap();
    }
    ui.imm_end_scope().unwrap();
    ui.imm_end().unwrap();
    (tabs, shown)
}

fn panel_ui() -> (Ui, WidgetId) {
    let mut ui = Ui::new(480, 240);
    let panel = ui.add_column(ui.root()).unwrap();
    ui.set_size(panel, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    (ui, panel)
}

fn page_names(ui: &Ui, tabs: WidgetId) -> Vec<String> {
    let pages = ui.children(tabs).unwrap();
    pages.iter().map(|&p| ui.text(ui.children(p).unwrap()[0]).unwrap().to_string()).collect()
}

#[test]
fn a_tab_drag_survives_later_frames() {
    let (mut ui, panel) = panel_ui();
    let (tabs, shown) = tabs_frame(&mut ui, panel, &["a", "b", "c"]);
    assert_eq!(shown, [true, false, false]);
    let pages = ui.children(tabs).unwrap().to_vec();
    assert_eq!(ui.tab_title(pages[2]), Some("Page c"));
    // Drag the first tab past the last.
    ui.layout();
    let h0 = ui.tab_rect(pages[0]).unwrap();
    let h2 = ui.tab_rect(pages[2]).unwrap();
    ui.pointer_button(1, true, h0.x + 4, h0.y + 4);
    ui.pointer_moved(h2.x, h0.y + 4);
    ui.pointer_moved(h2.x + h2.w - 2, h0.y + 4);
    ui.pointer_button(1, false, h2.x + h2.w - 2, h0.y + 4);
    assert_eq!(ui.children(tabs).unwrap(), [pages[1], pages[2], pages[0]]);
    assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Reordered));
    for _ in 0..3 {
        let (t, shown) = tabs_frame(&mut ui, panel, &["a", "b", "c"]);
        assert_eq!(t, tabs);
        assert_eq!(ui.children(tabs).unwrap(), [pages[1], pages[2], pages[0]], "the user's order persists");
        assert_eq!(shown, [true, false, false], "results follow the call order; the selection stays with a");
        end_frame(&mut ui);
    }
    // A new page goes at the end, a page not called goes, and the selection stays with its widget.
    ui.select_tab(pages[2]).unwrap();
    let (_, shown) = tabs_frame(&mut ui, panel, &["c", "d", "a"]);
    assert_eq!(shown, [true, false, false]);
    let now = ui.children(tabs).unwrap().to_vec();
    assert_eq!(&now[..2], [pages[2], pages[0]]);
    assert!(!ui.contains(pages[1]));
    assert_eq!(page_names(&ui, tabs), ["c", "a", "d"]);
    assert_eq!(ui.selected_tab(tabs), Some(pages[2]));
    // A changed title applies; removing the selected page shows the first one left.
    ui.imm_begin(panel).unwrap();
    ui.imm_begin_tabs().unwrap();
    ui.imm_id("a").unwrap();
    // The result is as of the call: c is still there (and shown) until the scope closes.
    assert!(!ui.imm_begin_tab("Renamed").unwrap());
    assert_eq!(ui.imm_last(), Some(pages[0]));
    ui.imm_end().unwrap();
    assert_eq!(ui.tab_title(pages[0]), Some("Renamed"));
    assert_eq!(ui.children(tabs).unwrap(), [pages[0]]);
    assert_eq!(tabs_frame(&mut ui, panel, &["a"]).1, [true]);
}

#[test]
fn tab_pages_need_tabs() {
    let (mut ui, panel) = panel_ui();
    ui.imm_begin(panel).unwrap();
    assert!(matches!(ui.imm_begin_tab("x"), Err(UiError::Immediate(_))));
    ui.imm_begin_row().unwrap();
    assert!(matches!(ui.imm_begin_tab("x"), Err(UiError::Immediate(_))));
    ui.imm_end().unwrap();
    assert!(matches!(ui.imm_begin_tab("x"), Err(UiError::Immediate(_))));
    // A retained tabs widget can be the panel: its pages keep the user's order too.
    let tabs = ui.add_tabs(panel).unwrap();
    let frame = |ui: &mut Ui, names: &[&str]| {
        ui.imm_begin(tabs).unwrap();
        let shown: Vec<bool> = names
            .iter()
            .map(|n| {
                let s = ui.imm_begin_tab(n).unwrap();
                ui.imm_end_scope().unwrap();
                s
            })
            .collect();
        ui.imm_end().unwrap();
        shown
    };
    assert_eq!(frame(&mut ui, &["x", "y"]), [true, false]);
    let pages = ui.children(tabs).unwrap().to_vec();
    ui.select_tab(pages[1]).unwrap();
    assert_eq!(frame(&mut ui, &["x", "y"]), [false, true]);
}

#[test]
fn splits_and_scroll_boxes_keep_their_state() {
    let (mut ui, panel) = panel_ui();
    let frame = |ui: &mut Ui, o: Orientation, lines: usize| {
        ui.imm_begin(panel).unwrap();
        let split = ui.imm_begin_split(o).unwrap();
        if ui.imm_created() {
            ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        }
        ui.imm_begin_column().unwrap();
        ui.imm_pane_weight(1.0).unwrap();
        ui.imm_label("left").unwrap();
        ui.imm_end_scope().unwrap();
        let scroll = ui.imm_begin_scroll().unwrap();
        ui.imm_label("first").unwrap();
        ui.imm_pane_weight(2.0).unwrap(); // from inside the pane: the innermost open scope that is one
        for i in 0..lines {
            ui.imm_label(&format!("line {i}")).unwrap();
        }
        ui.imm_end_scope().unwrap();
        ui.imm_end().unwrap();
        (split, scroll)
    };
    let (split, scroll) = frame(&mut ui, Orientation::Horizontal, 40);
    let left = ui.children(split).unwrap()[0];
    assert_eq!(ui.pane_weight(left), Some(1.0));
    assert_eq!(ui.pane_weight(scroll), Some(2.0));
    ui.layout();
    assert!(ui.rect(scroll).unwrap().w > ui.rect(left).unwrap().w * 3 / 2);
    // The user's changes (a bar drag gives new weights, a wheel scrolls) persist.
    let h = ui.rect(split).unwrap().h;
    ui.pointer_moved(400, h / 2);
    assert!(ui.pointer_wheel(0.0, -2.0, 400, h / 2));
    let off = ui.scroll_offset(scroll).unwrap();
    assert!(off.1 > 0.0);
    ui.set_pane_weight(scroll, 0.5).unwrap();
    assert_eq!(frame(&mut ui, Orientation::Horizontal, 40), (split, scroll));
    assert_eq!(ui.pane_weight(scroll), Some(0.5));
    ui.layout();
    assert_eq!(ui.scroll_offset(scroll), Some(off));
    // A changed orientation applies at once.
    frame(&mut ui, Orientation::Vertical, 40);
    assert_eq!(ui.split_orientation(split), Some(Orientation::Vertical));
    // Errors: no pane, a bad weight, no frame.
    ui.imm_begin(panel).unwrap();
    ui.imm_label("x").unwrap();
    assert!(matches!(ui.imm_pane_weight(1.0), Err(UiError::Immediate(_))));
    ui.imm_begin_split(Orientation::Horizontal).unwrap();
    ui.imm_label("pane").unwrap();
    assert!(matches!(ui.imm_pane_weight(0.0), Err(UiError::InvalidValue(_))));
    assert!(matches!(ui.imm_pane_weight(f32::NAN), Err(UiError::InvalidValue(_))));
    ui.imm_pane_weight(4.0).unwrap();
    let pane = ui.imm_last().unwrap();
    assert_eq!(ui.pane_weight(pane), Some(4.0));
    ui.imm_end().unwrap();
    assert!(matches!(ui.imm_pane_weight(1.0), Err(UiError::Immediate(_))));
    assert!(matches!(ui.imm_begin_split(Orientation::Vertical), Err(UiError::Immediate(_))));
    assert!(matches!(ui.imm_begin_scroll(), Err(UiError::Immediate(_))));
    assert!(matches!(ui.imm_begin_tabs(), Err(UiError::Immediate(_))));
}

#[test]
fn dock_panels_take_immediate_frames() {
    let mut ui = Ui::new(480, 320);
    let dock = ui.add_dock(ui.root()).unwrap();
    ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let a = ui.add_dock_panel(dock, "a", "A").unwrap();
    let b = ui.add_dock_panel(dock, "b", "B").unwrap();
    // The dock and its stacks are arranged by the dock.
    assert!(matches!(ui.imm_begin(dock), Err(UiError::Dock(_))));
    let stack = ui.parent(a).unwrap();
    assert!(matches!(ui.imm_begin(stack), Err(UiError::Dock(_))));
    assert!(!ui.imm_active());
    let mut count = 0;
    let mut frame = |ui: &mut Ui| {
        ui.imm_begin(a).unwrap();
        ui.imm_label("in a").unwrap();
        ui.imm_end().unwrap();
        ui.imm_begin(b).unwrap();
        if ui.imm_button("in b").unwrap() {
            count += 1;
        }
        ui.imm_end().unwrap();
        (ui.children(a).unwrap().to_vec(), ui.children(b).unwrap().to_vec(), count)
    };
    let (ca, cb, _) = frame(&mut ui);
    assert_eq!((ca.len(), cb.len()), (1, 1));
    // Moving b into a floating window keeps its widgets, and its button still answers.
    ui.dock_move(b, DockTarget::Float { rect: (40.0, 40.0, 200.0, 120.0) }).unwrap();
    assert_eq!(frame(&mut ui), (ca.clone(), cb.clone(), 0));
    click(&mut ui, cb[0]);
    assert_eq!(frame(&mut ui), (ca, cb, 1));
}

#[derive(Clone, Debug)]
enum TabOp {
    Frame(Vec<u8>),
    Select(usize),
}

fn tab_op() -> impl Strategy<Value = TabOp> {
    prop_oneof![
        3 => proptest::sample::subsequence((0u8..6).collect::<Vec<_>>(), 0..=6)
            .prop_shuffle()
            .prop_map(TabOp::Frame),
        1 => (0usize..6).prop_map(TabOp::Select),
    ]
}

proptest! {
    #[test]
    fn tabs_keep_their_order_and_selection(ops in proptest::collection::vec(tab_op(), 1..24)) {
        let (mut ui, panel) = panel_ui();
        // The model: page names in widget order, and the page the tabs hold as selected (None when none or
        // removed: then the first page shows).
        let mut order: Vec<String> = Vec::new();
        let mut explicit: Option<String> = None;
        let mut tabs = None;
        for op in ops {
            match op {
                TabOp::Frame(names) => {
                    let names: Vec<String> = names.iter().map(|n| format!("p{n}")).collect();
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    let (t, shown) = tabs_frame(&mut ui, panel, &refs);
                    tabs = Some(t);
                    // At each call the pages are last frame's plus the new ones so far.
                    let mut now = order.clone();
                    let mut want = Vec::new();
                    for n in &names {
                        if !now.contains(n) {
                            now.push(n.clone());
                        }
                        let sel = match &explicit {
                            Some(e) if now.contains(e) => e.clone(),
                            _ => now[0].clone(),
                        };
                        want.push(*n == sel);
                    }
                    order.retain(|n| names.contains(n));
                    order.extend(names.iter().filter(|n| !order.contains(n)).cloned().collect::<Vec<_>>());
                    if explicit.as_ref().is_some_and(|e| !order.contains(e)) {
                        explicit = None;
                    }
                    prop_assert_eq!(page_names(&ui, t), order.clone());
                    prop_assert_eq!(shown, want);
                    let shows = ui.selected_tab(t).map(|p| ui.text(ui.children(p).unwrap()[0]).unwrap().to_string());
                    prop_assert_eq!(shows, explicit.clone().or_else(|| order.first().cloned()));
                }
                TabOp::Select(i) => {
                    if let (Some(t), Some(name)) = (tabs, order.get(i)) {
                        let page = ui.children(t).unwrap()[i];
                        ui.select_tab(page).unwrap();
                        explicit = Some(name.clone());
                    }
                }
            }
        }
    }
}
