//! Docking: the dock tree and its normalizing, floating windows, dragging with drop targets, the layout text and the
//! software golden image. Regenerate the image with BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_dock
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_ESCAPE;
use brightkiln::ui::{
    DockLayoutError, DockSide, DockTarget, DrawCmd, Orientation, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId,
    WidgetKind,
};
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::path::PathBuf;

const FILL: Size = Size::Fill(1.0);
const H: &str = "brightkiln dock 1\n";

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn docked(ui: &mut Ui, dock: WidgetId) -> usize {
    events(ui).iter().filter(|e| e.widget == dock && e.kind == UiEventKind::Docked).count()
}

/// A dock filling a `w` x `h` UI with one panel per name (title: the name in capitals).
fn dock_ui(w: u32, h: u32, names: &[&str]) -> (Ui, WidgetId, Vec<WidgetId>) {
    let mut ui = Ui::new(w, h);
    let root = ui.root();
    let dock = ui.add_dock(root).unwrap();
    ui.set_size(dock, FILL, FILL).unwrap();
    let panels = names.iter().map(|n| ui.add_dock_panel(dock, n, &n.to_uppercase()).unwrap()).collect();
    ui.layout();
    (ui, dock, panels)
}

fn text(ui: &Ui, dock: WidgetId) -> String {
    ui.dock_layout_text(dock).unwrap()
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// Press at `from`, move in steps to `to`, release there.
fn drag(ui: &mut Ui, from: (i32, i32), to: (i32, i32)) {
    ui.pointer_button(1, true, from.0, from.1);
    for i in 1..=4 {
        ui.pointer_moved(from.0 + (to.0 - from.0) * i / 4, from.1 + (to.1 - from.1) * i / 4);
    }
    ui.pointer_button(1, false, to.0, to.1);
    ui.layout();
}

/// Every stack, split and floating window of a dock, by walking its children.
fn tree(ui: &Ui, dock: WidgetId) -> (Vec<WidgetId>, Vec<WidgetId>, Vec<WidgetId>) {
    let (mut stacks, mut splits) = (Vec::new(), Vec::new());
    let floats = ui.dock_floats(dock);
    let mut todo: Vec<WidgetId> = vec![ui.dock_root(dock).unwrap()];
    for &f in &floats {
        todo.extend_from_slice(ui.children(f).unwrap());
    }
    while let Some(w) = todo.pop() {
        match ui.kind(w) {
            Some(WidgetKind::Split) => {
                splits.push(w);
                todo.extend_from_slice(ui.children(w).unwrap());
            }
            Some(WidgetKind::Tabs) => stacks.push(w),
            k => panic!("{w:?} is a {k:?} in the dock tree"),
        }
    }
    (stacks, splits, floats)
}

#[test]
fn panels_share_one_stack_and_the_dock_guards_its_tree() {
    let (mut ui, dock, p) = dock_ui(400, 300, &["scene", "props", "log"]);
    assert_eq!(ui.kind(dock), Some(WidgetKind::Dock));
    let stack = ui.dock_root(dock).unwrap();
    assert_eq!(ui.kind(stack), Some(WidgetKind::Tabs));
    assert!(p.iter().all(|&q| ui.parent(q) == Some(stack)));
    assert_eq!(ui.selected_tab(stack), Some(p[0]));
    assert_eq!(ui.dock_panels(dock), p);
    assert_eq!(ui.dock_panel(dock, "props"), Some(p[1]));
    assert_eq!(ui.dock_panel(dock, "nope"), None);
    assert_eq!(ui.dock_panel_name(p[2]), Some("log"));
    assert_eq!(ui.tab_title(p[2]), Some("LOG"));
    assert_eq!((ui.dock_of(p[0]), ui.dock_of(stack)), (Some(dock), Some(dock)));
    assert_eq!(ui.dock_of(dock), None);
    // The dock's own containers take no children from outside; panels do.
    for parent in [dock, stack] {
        match ui.add_column(parent) {
            Err(e @ UiError::Dock(_)) => assert!(e.to_string().contains("add_dock_panel")),
            other => panic!("{other:?}"),
        }
    }
    let label = ui.add_label(p[0], "inside").unwrap();
    assert_eq!(ui.dock_of(label), None);
    for bad in ["", "a b", "*x", "a#b", &"x".repeat(65)] {
        assert!(matches!(ui.add_dock_panel(dock, bad, "t"), Err(UiError::InvalidValue(_))), "{bad:?}");
    }
    assert!(matches!(ui.add_dock_panel(dock, "props", "t"), Err(UiError::InvalidValue(_))));
    assert_eq!(ui.add_dock_panel(stack, "x", "t"), Err(UiError::WrongKind));
    assert_eq!(
        ui.dock_move(label, DockTarget::Float { rect: (0.0, 0.0, 10.0, 10.0) }),
        Err(UiError::Dock("not a panel of a dock"))
    );
    // Removing a panel frees its name.
    ui.remove(p[1]).unwrap();
    assert_eq!(ui.dock_panels(dock), [p[0], p[2]]);
    let again = ui.add_dock_panel(dock, "props", "Props").unwrap();
    assert_eq!(ui.dock_panel(dock, "props"), Some(again));
    // An empty dock keeps an empty stack.
    for q in ui.dock_panels(dock) {
        ui.remove(q).unwrap();
    }
    assert_eq!(text(&ui, dock), format!("{H}tabs\n"));
}

#[test]
fn moves_build_and_normalize_the_tree() {
    let (mut ui, dock, p) = dock_ui(600, 400, &["a", "b", "c"]);
    let (a, b, c) = (p[0], p[1], p[2]);
    let stack = |ui: &Ui, q: WidgetId| ui.parent(q).unwrap();
    ui.dock_move(b, DockTarget::Split { node: stack(&ui, a), side: DockSide::Right }).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *a c\n  1 tabs *b\n"));
    assert_eq!(ui.split_orientation(ui.dock_root(dock).unwrap()), Some(Orientation::Horizontal));
    ui.dock_move(c, DockTarget::Split { node: stack(&ui, b), side: DockSide::Bottom }).unwrap();
    assert_eq!(
        text(&ui, dock),
        format!("{H}split horizontal\n  1 tabs *a\n  1 split vertical\n    1 tabs *b\n    1 tabs *c\n")
    );
    // Beside b again, but to the right: the vertical split collapses and merges into the root, sharing b's half.
    ui.dock_move(c, DockTarget::Split { node: stack(&ui, b), side: DockSide::Right }).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *a\n  0.5 tabs *b\n  0.5 tabs *c\n"));
    // The dock's left edge: a quarter of the dock.
    ui.dock_move(a, DockTarget::Split { node: dock, side: DockSide::Left }).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *a\n  1.5 tabs *b\n  1.5 tabs *c\n"));
    ui.layout();
    assert_eq!(ui.rect(a).unwrap().w, 147); // (600 - 2 bars of 6) / 4
                                            // Into a stack at an index.
    ui.dock_move(b, DockTarget::Tab { stack: stack(&ui, c), index: 0 }).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *a\n  1.5 tabs *b c\n"));
    ui.dock_move(b, DockTarget::Tab { stack: stack(&ui, c), index: 99 }).unwrap(); // its own stack: a reorder
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *a\n  1.5 tabs c *b\n"));
    // Floating windows have trees of their own.
    ui.dock_move(a, DockTarget::Float { rect: (10.0, 20.0, 200.0, 100.0) }).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}tabs c *b\nfloat 10 20 200 100\n  tabs *a\n"));
    let f = ui.dock_floats(dock)[0];
    assert_eq!(
        (ui.kind(f), ui.dock_of(f), ui.float_rect(f)),
        (Some(WidgetKind::Float), Some(dock), Some((10.0, 20.0, 200.0, 100.0)))
    );
    ui.dock_move(c, DockTarget::Split { node: f, side: DockSide::Bottom }).unwrap();
    assert_eq!(
        text(&ui, dock),
        format!("{H}tabs *b\nfloat 10 20 200 100\n  split vertical\n    1 tabs *a\n    1 tabs *c\n")
    );
    ui.remove(a).unwrap();
    assert_eq!(text(&ui, dock), format!("{H}tabs *b\nfloat 10 20 200 100\n  tabs *c\n"));
    ui.remove(c).unwrap(); // the floating window closes
    assert_eq!(text(&ui, dock), format!("{H}tabs *b\n"));
    assert!(!ui.contains(f));
    // Targets outside the dock, or inside the moved floating window, are refused.
    let other = ui.add_tabs(b).unwrap();
    let side = DockSide::Left;
    assert!(matches!(ui.dock_move(b, DockTarget::Tab { stack: other, index: 0 }), Err(UiError::Dock(_))));
    assert!(matches!(ui.dock_move(b, DockTarget::Split { node: ui.root(), side }), Err(UiError::Dock(_))));
    assert!(matches!(
        ui.dock_move(b, DockTarget::Float { rect: (0.0, 0.0, -1.0, 5.0) }),
        Err(UiError::InvalidValue(_))
    ));
    assert_eq!(text(&ui, dock), format!("{H}tabs *b\n"));
    // Events come only from the user.
    assert!(events(&mut ui).is_empty());
}

#[test]
fn floats_raise_and_stay_inside_the_dock() {
    let (mut ui, dock, p) = dock_ui(400, 300, &["main", "f1", "f2"]);
    ui.dock_move(p[1], DockTarget::Float { rect: (20.0, 20.0, 150.0, 100.0) }).unwrap();
    ui.dock_move(p[2], DockTarget::Float { rect: (60.0, 60.0, 150.0, 100.0) }).unwrap();
    let fl = ui.dock_floats(dock);
    assert_eq!(fl.len(), 2);
    ui.raise_float(fl[0]).unwrap();
    assert_eq!(ui.dock_floats(dock), [fl[1], fl[0]]);
    assert_eq!(ui.raise_float(p[0]), Err(UiError::WrongKind));
    assert_eq!(ui.set_float_rect(p[0], (0.0, 0.0, 1.0, 1.0)), Err(UiError::WrongKind));
    assert!(matches!(ui.set_float_rect(fl[0], (2e6, 0.0, 1.0, 1.0)), Err(UiError::InvalidValue(_))));
    // Past the dock's edge, or bigger than it: kept inside.
    ui.set_float_rect(fl[0], (380.0, -50.0, 150.0, 100.0)).unwrap();
    ui.set_float_rect(fl[1], (0.0, 0.0, 5000.0, 5000.0)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(fl[0]).unwrap(), Rect { x: 250, y: 0, w: 150, h: 100 });
    assert_eq!(ui.rect(fl[1]).unwrap(), Rect { x: 0, y: 0, w: 400, h: 300 });
    assert_eq!(ui.float_rect(fl[0]), Some((380.0, -50.0, 150.0, 100.0)));
    // A press inside the lower window raises it (fl[1] is below fl[0] now) and queues Docked.
    ui.set_float_rect(fl[1], (0.0, 150.0, 150.0, 100.0)).unwrap();
    ui.layout();
    let r = ui.rect(fl[1]).unwrap();
    ui.pointer_button(1, true, r.x + 50, r.y + 60);
    ui.pointer_button(1, false, r.x + 50, r.y + 60);
    assert_eq!(ui.dock_floats(dock), [fl[0], fl[1]]);
    assert_eq!(docked(&mut ui, dock), 1);
    // The topmost one is drawn in the float style's pressed colours.
    let cmds = ui.draw_list().to_vec();
    let frame = |f: WidgetId| {
        let r = ui.rect(f).unwrap();
        cmds.iter().find_map(|c| match c {
            DrawCmd::Rect { rect, color } if *rect == r => Some(*color),
            _ => None,
        })
    };
    assert_eq!(frame(fl[1]), Some(ui.theme().float.pressed.background));
    assert!(cmds
        .iter()
        .any(|c| matches!(c, DrawCmd::RectOutline { color, .. } if *color == ui.theme().float.pressed.border)));
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == "F1")));
}

#[test]
fn layout_text_round_trips_and_reports_errors() {
    let names = ["outliner", "properties", "viewport", "console", "log", "color"];
    let (mut ui, dock, _) = dock_ui(800, 600, &names);
    let layout = format!(
        "{H}split horizontal\n  0.25 tabs outliner *properties\n  0.75 split vertical\n    0.7 tabs *viewport\n    \
         0.3 tabs console *log\nfloat 600 80 320 240\n  tabs *color\n"
    );
    ui.set_dock_layout_text(dock, &layout).unwrap();
    assert_eq!(text(&ui, dock), layout);
    let (mut other, d2, _) = dock_ui(800, 600, &names);
    other.set_dock_layout_text(d2, &text(&ui, dock)).unwrap();
    assert_eq!(text(&other, d2), layout);
    // Comments, blank lines and splits the dock would merge are fine.
    let messy =
        format!("# saved\n{H}\nsplit vertical  # top\n  2 split vertical\n    1 tabs *log\n\n    3 tabs viewport\n");
    ui.set_dock_layout_text(dock, &messy).unwrap();
    assert_eq!(
        text(&ui, dock),
        format!("{H}split vertical\n  0.5 tabs *log outliner properties console color\n  1.5 tabs *viewport\n")
    );
    let before = text(&ui, dock);
    let bad: [(&str, usize, &str); 19] = [
        ("", 1, "empty"),
        ("brightkiln dock 2\n", 1, "version 2"),
        ("brightkiln theme 1\n", 1, "expected \"brightkiln dock 1\""),
        (H, 1, "no main tree"),
        ("tabs a\ntabs b\n", 3, "one main tree"),
        ("float 0 0 10 10\n", 2, "before floating"),
        ("tabs a\nfloat 0 0 10\n", 3, "width and height"),
        ("tabs a\nfloat 0 0 -1 10\n", 3, "width and height from 0"),
        ("tabs a\nfloat 0 0 10 10\n", 3, "needs a tree"),
        ("split diagonal\n", 2, "horizontal"),
        ("split vertical\n", 2, "at least one pane"),
        ("split vertical\n   1 tabs a\n", 3, "two spaces"),
        ("tabs a\n  tabs b\n", 3, "indented too far"),
        ("split vertical\n  tabs a\n", 3, "not a finite number"),
        ("split vertical\n  0 tabs a\n", 3, "weight"),
        ("split vertical\n  1 tabs a\n  1 tabs b a\n", 4, "listed twice (first on line 3)"),
        ("tabs *a *b\n", 2, "only one"),
        ("tabs a/b\n", 2, "not a panel name"),
        ("tabs a\nfloat 0 0 10 10\n  tabs b\n  tabs c\n", 5, "holds one tree"),
    ];
    for (body, line, message) in bad {
        let t = if body.starts_with("brightkiln") || body.is_empty() { body.to_string() } else { format!("{H}{body}") };
        match ui.set_dock_layout_text(dock, &t) {
            Err(DockLayoutError::Parse { line: l, message: m }) => {
                assert_eq!(l, line, "{t:?}: {m}");
                assert!(m.contains(message), "{t:?}: {m}");
            }
            other => panic!("{t:?}: {other:?}"),
        }
    }
    assert_eq!(text(&ui, dock), before);
    let e = ui.set_dock_layout_text(dock, &format!("{H}window\n")).unwrap_err();
    assert_eq!(e.to_string(), "dock layout line 2: expected \"split\", \"tabs\" or \"float\"");
    assert_eq!(ui.set_dock_layout_text(ui.root(), H), Err(DockLayoutError::Widget(UiError::WrongKind)));
    assert_eq!(ui.dock_layout_text(ui.root()), Err(UiError::WrongKind));
    // Files.
    let dir = std::env::temp_dir().join(format!("brightkiln_ui_dock_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("layout.txt");
    ui.set_dock_layout_text(dock, &layout).unwrap();
    ui.save_dock_layout(dock, &path).unwrap();
    other.set_dock_layout_text(d2, &format!("{H}tabs\n")).unwrap();
    other.load_dock_layout(d2, &path).unwrap();
    assert_eq!(text(&other, d2), layout);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(matches!(other.load_dock_layout(d2, &path), Err(DockLayoutError::Io(_))));
    assert!(matches!(ui.save_dock_layout(dock, dir.join("no/such.txt")), Err(DockLayoutError::Io(_))));
}

#[test]
fn tearing_tabs_off_floats_them_and_drop_targets_dock_them() {
    let (mut ui, dock, p) = dock_ui(600, 400, &["a", "b", "c"]);
    let (a, b, c) = (p[0], p[1], p[2]);
    // A short drag along the strip only reorders.
    let hc = centre(ui.tab_rect(c).unwrap());
    let hb = centre(ui.tab_rect(b).unwrap());
    drag(&mut ui, hc, (hb.0 - 10, hb.1 + 6));
    assert_eq!(text(&ui, dock), format!("{H}tabs a *c b\n"));
    assert!(events(&mut ui).iter().all(|e| e.kind != UiEventKind::Docked));
    // Far out, away from every drop target: a floating window there.
    let hc = centre(ui.tab_rect(c).unwrap());
    drag(&mut ui, hc, (50, 80));
    assert_eq!(docked(&mut ui, dock), 1);
    let f = ui.dock_floats(dock)[0];
    assert_eq!(ui.dock_of(c), Some(dock));
    assert_eq!(ui.float_rect(f).unwrap().0, 10.0); // the pointer 40 pixels into its title bar
    assert_eq!(ui.float_rect(f).unwrap().2, 300.0); // the stack's size, but at most half the dock
                                                    // The first page is selected when the selected one leaves.
    assert_eq!(text(&ui, dock).lines().nth(1), Some("tabs *a b"));
    // a onto the right-hand drop target of the main stack.
    let (cx, cy) = centre(ui.rect(ui.parent(b).unwrap()).unwrap());
    let ha = centre(ui.tab_rect(a).unwrap());
    drag(&mut ui, ha, (cx + 40, cy));
    assert_eq!(docked(&mut ui, dock), 1);
    assert!(text(&ui, dock).starts_with(&format!("{H}split horizontal\n  1 tabs *b\n  1 tabs *a\nfloat ")));
    // Move the floating window by its title bar.
    let fr = ui.rect(f).unwrap();
    let before = ui.float_rect(f).unwrap();
    drag(&mut ui, (fr.x + 60, fr.y + 8), (fr.x + 30, fr.y - 12));
    let after = ui.float_rect(f).unwrap();
    assert_eq!((after.0 - before.0, after.1 - before.1), (-30.0, -20.0));
    assert_eq!(docked(&mut ui, dock), 1);
    // Escape cancels a drag: nothing changes.
    let t0 = text(&ui, dock);
    let hb = centre(ui.tab_rect(b).unwrap());
    ui.pointer_button(1, true, hb.0, hb.1);
    ui.pointer_moved(hb.0, hb.1 + 100);
    ui.pointer_moved(hb.0, hb.1 + 150);
    assert!(ui.key(BK_K_ESCAPE, true, Mods::NONE));
    assert!(ui.key(BK_K_ESCAPE, false, Mods::NONE));
    ui.pointer_button(1, false, hb.0, hb.1 + 150);
    assert_eq!(text(&ui, dock), t0);
    assert!(events(&mut ui).iter().all(|e| e.kind != UiEventKind::Docked && e.kind != UiEventKind::Back));
    // Dragging the floating window onto the dock's left drop target docks its tree there.
    let fr = ui.rect(f).unwrap();
    let mid = ui.rect(dock).unwrap().h / 2;
    drag(&mut ui, (fr.x + 60, fr.y + 8), (24, mid));
    assert_eq!(docked(&mut ui, dock), 1);
    assert!(!ui.contains(f));
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *c\n  1.5 tabs *b\n  1.5 tabs *a\n"));
    // A tab dropped on another stack's strip joins it there.
    let ha = ui.tab_rect(a).unwrap();
    let hb = centre(ui.tab_rect(b).unwrap());
    drag(&mut ui, hb, (ha.x + 12, ha.y + ha.h / 2)); // past the tear distance, before the header's middle
    assert_eq!(text(&ui, dock), format!("{H}split horizontal\n  1 tabs *c\n  1.5 tabs *b a\n"));
}

#[test]
fn floats_resize_by_their_edges() {
    let (mut ui, dock, p) = dock_ui(600, 400, &["a", "b"]);
    ui.dock_move(p[1], DockTarget::Float { rect: (100.0, 100.0, 200.0, 150.0) }).unwrap();
    let f = ui.dock_floats(dock)[0];
    ui.layout();
    let r = ui.rect(f).unwrap();
    drag(&mut ui, (r.x + r.w - 1, r.y + r.h / 2), (r.x + r.w + 49, r.y + r.h / 2));
    assert_eq!(ui.float_rect(f), Some((100.0, 100.0, 250.0, 150.0)));
    assert_eq!(docked(&mut ui, dock), 1);
    // The top-left corner, far in: the window stops at its minimum size, its bottom-right corner kept.
    drag(&mut ui, (r.x + 1, r.y + 1), (r.x + 400, r.y + 400));
    let (x, y, w, h) = ui.float_rect(f).unwrap();
    assert_eq!((x + w, y + h), (350.0, 250.0));
    assert!(w < 100.0 && h < 100.0 && w > 0.0 && h > 0.0, "{w} {h}");
    let r = ui.rect(f).unwrap();
    assert_eq!((r.w as f32, r.h as f32), (w, h));
    assert_eq!(docked(&mut ui, dock), 1);
    // A press that does not move changes nothing.
    ui.pointer_button(1, true, r.x + r.w - 1, r.y + r.h / 2);
    ui.pointer_button(1, false, r.x + r.w - 1, r.y + r.h / 2);
    assert_eq!(docked(&mut ui, dock), 0);
}

/// A dock with a split, a floating window and a tab torn off over a drop target.
fn dock_scene() -> Ui {
    let (mut ui, dock, p) = dock_ui(320, 200, &["scene", "tree", "props", "color"]);
    ui.set_dock_layout_text(
        dock,
        &format!("{H}split horizontal\n  2 tabs *scene\n  1 tabs *tree props\nfloat 30 90 120 80\n  tabs *color\n"),
    )
    .unwrap();
    ui.add_button(p[0], "Play").unwrap();
    ui.add_label(p[1], "Cube").unwrap();
    ui.add_label(p[3], "Red").unwrap();
    ui.layout();
    let h = centre(ui.tab_rect(p[2]).unwrap());
    let (cx, cy) = centre(ui.rect(ui.parent(p[0]).unwrap()).unwrap());
    ui.pointer_button(1, true, h.0, h.1);
    ui.pointer_moved(h.0 - 40, h.1 + 60);
    ui.pointer_moved(cx, cy - 40); // the top drop target of the scene's stack
    ui
}

/// Where `dock_scene` holds the pointer.
fn scene_target(ui: &Ui) -> (i32, i32) {
    let dock = ui.children(ui.root()).unwrap()[0];
    let scene = ui.dock_panel(dock, "scene").unwrap();
    let (cx, cy) = centre(ui.rect(ui.parent(scene).unwrap()).unwrap());
    (cx, cy - 40)
}

#[test]
fn drawing_shows_floats_targets_and_the_preview() {
    let mut ui = dock_scene();
    let cmds = ui.draw_list().to_vec();
    let preview = ui.theme().dock_preview;
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == preview.pressed.background)));
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == preview.hovered.background)));
    let squares =
        cmds.iter().filter(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == preview.normal.background));
    assert_eq!(squares.count(), 8); // 4 dock edges + 5 around the stack, one of them hovered
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, .. } if text == "COLOR")));
    let mut s = Surface::new(320, 200);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_dock.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_dock.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_dock.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_dock: {other:?}; actual saved to target/golden-failures");
        }
    }
    // Releasing there splits the scene's stack, the props on top.
    let (x, y) = scene_target(&ui);
    ui.pointer_button(1, false, x, y);
    let dock = ui.children(ui.root()).unwrap()[0];
    assert_eq!(
        ui.dock_layout_text(dock).unwrap(),
        format!(
            "{H}split horizontal\n  2 split vertical\n    1 tabs *props\n    1 tabs *scene\n  1 tabs *tree\n\
             float 30 90 120 80\n  tabs *color\n"
        )
    );
}

/// Check the dock's tree is normalized, holds each panel once, lays out inside the dock, and round-trips as text.
fn check_dock(ui: &mut Ui, dock: WidgetId, names: &[String]) -> Result<(), TestCaseError> {
    let (stacks, splits, floats) = tree(ui, dock);
    let mut seen = Vec::new();
    for &s in &stacks {
        let kids = ui.children(s).unwrap().to_vec();
        prop_assert!(!kids.is_empty() || Some(s) == ui.dock_root(dock), "an empty stack");
        seen.extend(kids);
    }
    let mut panels = ui.dock_panels(dock);
    panels.sort();
    seen.sort();
    prop_assert_eq!(&seen, &panels);
    for &s in &splits {
        let kids = ui.children(s).unwrap();
        prop_assert!(kids.len() >= 2);
        let dir = ui.split_orientation(s);
        prop_assert!(kids.iter().all(|&k| ui.kind(k) == Some(WidgetKind::Tabs) || ui.split_orientation(k) != dir));
    }
    for &f in &floats {
        prop_assert_eq!(ui.children(f).unwrap().len(), 1);
    }
    ui.layout();
    let d = ui.rect(dock).unwrap();
    for &p in &panels {
        if let Some(r) = ui.rect(p) {
            prop_assert!(r.x >= d.x && r.y >= d.y && r.x + r.w <= d.x + d.w && r.y + r.h <= d.y + d.h, "{:?}", r);
        }
    }
    let t = ui.dock_layout_text(dock).unwrap();
    let mut other = Ui::new(500, 400);
    let root = other.root();
    let d2 = other.add_dock(root).unwrap();
    for n in names {
        other.add_dock_panel(d2, n, n).unwrap();
    }
    other.set_dock_layout_text(d2, &t).unwrap();
    prop_assert_eq!(other.dock_layout_text(d2).unwrap(), t);
    Ok(())
}

fn op() -> impl Strategy<Value = (u8, u8, u8, u8)> {
    (0u8..6, any::<u8>(), any::<u8>(), any::<u8>())
}

const TOKENS: [&str; 22] = [
    "brightkiln dock 1\n",
    "\n",
    "  ",
    " ",
    "#",
    "split horizontal",
    "split vertical",
    "split",
    "tabs",
    " a",
    " *b",
    " c",
    " d",
    " *",
    "float 1 2 30 40",
    "float",
    "1 ",
    "0.5 ",
    "-3 ",
    "1e9 ",
    "x",
    "\t",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_moves_keep_the_tree_tidy(ops in prop::collection::vec(op(), 0..40)) {
        let mut names: Vec<String> = (0..5).map(|i| format!("p{i}")).collect();
        let (mut ui, dock, _) = dock_ui(500, 400, &names.iter().map(String::as_str).collect::<Vec<_>>());
        for (op, a, b, c) in ops {
            let panels = ui.dock_panels(dock);
            let (stacks, splits, floats) = tree(&ui, dock);
            let panel = panels.get(a as usize % panels.len().max(1)).copied();
            let sides = [DockSide::Left, DockSide::Right, DockSide::Top, DockSide::Bottom];
            match (op, panel) {
                (0, Some(p)) => {
                    let stack = stacks[b as usize % stacks.len()];
                    ui.dock_move(p, DockTarget::Tab { stack, index: c as usize % 4 }).unwrap();
                }
                (1, Some(p)) => {
                    let mut nodes = vec![dock];
                    nodes.extend(stacks.iter().chain(&splits).chain(&floats));
                    let node = nodes[b as usize % nodes.len()];
                    ui.dock_move(p, DockTarget::Split { node, side: sides[c as usize % 4] }).unwrap();
                }
                (2, Some(p)) => {
                    let rect = (a as f32 * 3.0, b as f32 * 2.0 - 100.0, 50.0 + c as f32, 40.0 + c as f32);
                    ui.dock_move(p, DockTarget::Float { rect }).unwrap();
                }
                (3, Some(p)) if panels.len() > 1 => {
                    let name = ui.dock_panel_name(p).unwrap().to_string();
                    names.retain(|n| *n != name);
                    ui.remove(p).unwrap();
                }
                (4, _) => {
                    let name = format!("n{}", names.len() + a as usize);
                    if !names.contains(&name) {
                        ui.add_dock_panel(dock, &name, "N").unwrap();
                        names.push(name);
                    }
                }
                (5, _) if !floats.is_empty() => ui.raise_float(floats[b as usize % floats.len()]).unwrap(),
                _ => {}
            }
            check_dock(&mut ui, dock, &names)?;
        }
    }

    #[test]
    fn random_layout_text_never_panics(picks in prop::collection::vec(0usize..TOKENS.len(), 0..60)) {
        let body: String = picks.iter().map(|&i| TOKENS[i]).collect();
        let (mut ui, dock, _) = dock_ui(300, 200, &["a", "b", "c", "d"]);
        for t in [body.clone(), format!("{H}{body}")] {
            let before = ui.dock_layout_text(dock).unwrap();
            match ui.set_dock_layout_text(dock, &t) {
                Ok(()) => {
                    let names: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
                    check_dock(&mut ui, dock, &names)?;
                }
                Err(DockLayoutError::Parse { line, .. }) => {
                    prop_assert!(line >= 1 && line <= t.lines().count().max(1));
                    prop_assert_eq!(ui.dock_layout_text(dock).unwrap(), before);
                }
                Err(e) => prop_assert!(false, "{}", e),
            }
        }
    }
}

/// Closable panels (0.34 5a2): a close mark on the tab, clicked or the header middle-clicked, asks to close; the
/// panel stays until removed, and keeps its mark when it moves to another stack.
#[test]
fn closable_panels_ask_to_close() {
    let (mut ui, dock, p) = dock_ui(500, 300, &["a", "b"]);
    let wide = ui.tab_rect(p[0]).unwrap().w;
    ui.set_tab_closable(p[0], true).unwrap();
    assert!(ui.tab_closable(p[0]) && !ui.tab_closable(p[1]));
    ui.layout();
    assert!(ui.tab_rect(p[0]).unwrap().w > wide);
    assert!(ui.tab_close_rect(p[1]).is_none());
    let m = ui.tab_close_rect(p[0]).unwrap();
    let h = ui.tab_rect(p[0]).unwrap();
    assert!(m.x > h.x && m.x + m.w <= h.x + h.w);
    ui.pointer_moved(m.x + m.w / 2, m.y + m.h / 2);
    ui.pointer_button(1, true, m.x + m.w / 2, m.y + m.h / 2);
    ui.pointer_button(1, false, m.x + m.w / 2, m.y + m.h / 2);
    let ev = events(&mut ui);
    assert!(ev.contains(&UiEvent { widget: p[0], kind: UiEventKind::CloseRequested }), "{ev:?}");
    assert!(ui.contains(p[0]));
    // a middle click on the header of a closable panel; on another nothing
    let hb = ui.tab_rect(p[1]).unwrap();
    ui.pointer_button(2, true, hb.x + 4, hb.y + hb.h / 2);
    ui.pointer_button(2, false, hb.x + 4, hb.y + hb.h / 2);
    assert!(!events(&mut ui).iter().any(|e| e.kind == UiEventKind::CloseRequested));
    ui.pointer_button(2, true, h.x + 4, h.y + h.h / 2);
    ui.pointer_button(2, false, h.x + 4, h.y + h.h / 2);
    assert_eq!(events(&mut ui).iter().filter(|e| e.kind == UiEventKind::CloseRequested).count(), 1);
    // moved to a stack of its own, it keeps the mark
    ui.dock_move(p[0], DockTarget::Split { node: dock, side: DockSide::Right }).unwrap();
    ui.layout();
    assert!(ui.tab_closable(p[0]) && ui.tab_close_rect(p[0]).is_some());
    ui.set_tab_closable(p[0], false).unwrap();
    ui.layout();
    assert!(ui.tab_close_rect(p[0]).is_none());
    assert_eq!(ui.set_tab_closable(dock, true), Err(UiError::WrongKind));
}
