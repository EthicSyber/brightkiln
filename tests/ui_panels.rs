//! Splits, tabs and scroll boxes: behaviour, properties and the software golden image. Regenerate the image with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_panels
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_DOWN, BK_K_END, BK_K_HOME, BK_K_LEFT, BK_K_PAGEDOWN, BK_K_RETURN, BK_K_RIGHT, BK_K_TAB};
use brightkiln::ui::{DrawCmd, Orientation, Size, Ui, UiEvent, UiEventKind, WidgetId, WidgetKind};
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::path::PathBuf;

const FILL: Size = Size::Fill(1.0);

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn click(ui: &mut Ui, x: i32, y: i32) {
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn drag(ui: &mut Ui, button: i32, from: (i32, i32), to: (i32, i32)) {
    ui.pointer_button(button, true, from.0, from.1);
    ui.pointer_moved((from.0 + to.0) / 2, (from.1 + to.1) / 2);
    ui.pointer_moved(to.0, to.1);
    ui.pointer_button(button, false, to.0, to.1);
}

fn right(r: Rect) -> i32 {
    r.x + r.w
}

fn bottom(r: Rect) -> i32 {
    r.y + r.h
}

/// A split filling a `w` x `h` UI with `n` column panes.
fn split_ui(w: u32, h: u32, dir: Orientation, n: usize) -> (Ui, WidgetId, Vec<WidgetId>) {
    let mut ui = Ui::new(w, h);
    let split = ui.add_split(ui.root(), dir).unwrap();
    ui.set_size(split, FILL, FILL).unwrap();
    let panes = (0..n).map(|_| ui.add_column(split).unwrap()).collect();
    ui.layout();
    (ui, split, panes)
}

#[test]
fn split_shares_by_weight_and_bars_keep_minimums() {
    let (mut ui, split, p) = split_ui(612, 100, Orientation::Horizontal, 3);
    assert_eq!(ui.kind(split), Some(WidgetKind::Split));
    assert_eq!(ui.split_orientation(split), Some(Orientation::Horizontal));
    ui.set_pane_weight(p[1], 2.0).unwrap();
    ui.set_min_max(p[0], (50.0, 0.0), (f32::INFINITY, f32::INFINITY)).unwrap();
    ui.layout();
    let w: Vec<i32> = p.iter().map(|&q| ui.rect(q).unwrap().w).collect();
    assert_eq!(w, [150, 300, 150]); // 612 - 2 bars of 6, shared 1 : 2 : 1
    assert_eq!(ui.rect(p[1]).unwrap().x, 156);
    // Drag the first bar far left: the first pane stops at its minimum.
    let bar = right(ui.rect(p[0]).unwrap()) + 3;
    drag(&mut ui, 1, (bar, 50), (-500, 50));
    ui.layout();
    assert_eq!(ui.rect(p[0]).unwrap().w, 50);
    assert_eq!(ui.rect(p[1]).unwrap().w, 400);
    assert_eq!(right(ui.rect(p[2]).unwrap()), 612);
    assert!(events(&mut ui).iter().all(|e| e.widget == split && e.kind == UiEventKind::Changed));
    // Weights follow the sizes (over the average pane), so a wider split keeps the proportions.
    let ws: Vec<f32> = p.iter().map(|&q| ui.pane_weight(q).unwrap()).collect();
    assert!((ws[0] - 0.25).abs() < 1e-4 && (ws[1] - 2.0).abs() < 1e-4 && (ws[2] - 0.75).abs() < 1e-4, "{ws:?}");
    ui.set_viewport(1212, 100);
    ui.layout();
    assert_eq!(ui.rect(p[1]).unwrap().w, 800);
    // Errors.
    let lone = ui.add_column(ui.root()).unwrap();
    assert!(ui.set_pane_weight(lone, 1.0).is_err());
    assert!(ui.set_pane_weight(p[0], 0.0).is_err());
    assert!(ui.set_pane_weight(p[0], f32::NAN).is_err());
    assert_eq!(ui.pane_weight(lone), None);
}

#[test]
fn split_keys_move_the_active_bar() {
    let (mut ui, split, p) = split_ui(300, 406, Orientation::Vertical, 3);
    ui.focus(split).unwrap();
    assert!(ui.key(BK_K_DOWN, true, Mods::NONE));
    ui.layout();
    let h0 = ui.rect(p[0]).unwrap().h;
    assert_eq!(h0, (406 - 12) / 3 + 8);
    assert!(ui.key(BK_K_HOME, true, Mods::NONE));
    ui.layout();
    assert_eq!(ui.rect(p[0]).unwrap().h, 0);
    // Enter picks the next bar; End moves it as far as it goes.
    assert!(ui.key(BK_K_RETURN, true, Mods::NONE));
    assert!(ui.key(BK_K_END, true, Mods::NONE));
    ui.layout();
    assert_eq!(ui.rect(p[2]).unwrap().h, 0);
    assert_eq!(bottom(ui.rect(p[1]).unwrap()), 400);
    // Across the axis the arrows still move the focus (there is nowhere to go).
    ui.key(BK_K_LEFT, true, Mods::NONE);
    assert_eq!(ui.focused(), Some(split));
    assert!(events(&mut ui).iter().all(|e| e.kind == UiEventKind::Changed));
}

#[test]
fn split_at_scale_two_drags_in_physical_pixels() {
    let mut ui = Ui::new(812, 200);
    ui.set_scale(2.0).unwrap();
    let split = ui.add_split(ui.root(), Orientation::Horizontal).unwrap();
    ui.set_size(split, FILL, FILL).unwrap();
    let a = ui.add_button(split, "A").unwrap();
    let b = ui.add_button(split, "B").unwrap();
    ui.layout();
    assert_eq!(ui.rect(a).unwrap().w, 400);
    assert_eq!(ui.rect(b).unwrap().x, 412);
    drag(&mut ui, 1, (405, 100), (205, 100));
    ui.layout();
    assert_eq!(ui.rect(a).unwrap().w, 200);
    // A click on a pane's button still clicks it.
    click(&mut ui, 600, 100);
    assert!(ui.clicked(b));
}

/// Tabs filling a UI with pages "Scene", "Assets" and "Log", each holding a button.
fn tabs_ui() -> (Ui, WidgetId, Vec<WidgetId>, Vec<WidgetId>) {
    let mut ui = Ui::new(400, 300);
    let tabs = ui.add_tabs(ui.root()).unwrap();
    ui.set_size(tabs, FILL, FILL).unwrap();
    let mut pages = Vec::new();
    let mut buttons = Vec::new();
    for title in ["Scene", "Assets", "Log"] {
        let page = ui.add_column(tabs).unwrap();
        ui.set_tab_title(page, title).unwrap();
        buttons.push(ui.add_button(page, title).unwrap());
        pages.push(page);
    }
    ui.layout();
    (ui, tabs, pages, buttons)
}

#[test]
fn tabs_show_one_page_and_follow_removal_and_hiding() {
    let (mut ui, tabs, p, b) = tabs_ui();
    assert_eq!(ui.kind(tabs), Some(WidgetKind::Tabs));
    assert_eq!(ui.selected_tab(tabs), Some(p[0]));
    assert!(ui.rect(b[0]).is_some() && ui.rect(b[1]).is_none() && ui.rect(p[2]).is_none());
    assert_eq!(ui.tab_title(p[1]), Some("Assets"));
    let h = ui.tab_rect(p[0]).unwrap();
    let page = ui.rect(p[0]).unwrap();
    assert_eq!((page.x, page.y, page.w, bottom(page)), (0, bottom(h), 400, 300));
    // Headers sit in order along the top.
    assert!(right(h) < ui.tab_rect(p[1]).unwrap().x);
    ui.select_tab(p[2]).unwrap();
    ui.layout();
    assert!(ui.rect(b[2]).is_some() && ui.rect(b[0]).is_none());
    assert!(events(&mut ui).is_empty());
    ui.remove(p[2]).unwrap();
    ui.layout();
    assert_eq!(ui.selected_tab(tabs), Some(p[0]));
    ui.set_visible(p[0], false).unwrap();
    ui.layout();
    assert_eq!(ui.selected_tab(tabs), Some(p[1]));
    assert!(ui.tab_rect(p[0]).is_none());
    assert!(ui.select_tab(p[0]).is_err());
    let lone = ui.add_column(ui.root()).unwrap();
    assert!(ui.set_tab_title(lone, "x").is_err());
    assert_eq!(ui.tab_title(lone), None);
    // A disabled page's header does not select it.
    ui.set_visible(p[0], true).unwrap();
    ui.set_enabled(p[0], false).unwrap();
    ui.layout();
    let h = ui.tab_rect(p[0]).unwrap();
    click(&mut ui, h.x + 3, h.y + 3);
    assert_eq!(ui.selected_tab(tabs), Some(p[1]));
}

#[test]
fn dragging_a_tab_reorders_the_pages() {
    let (mut ui, tabs, p, _) = tabs_ui();
    let h0 = ui.tab_rect(p[0]).unwrap();
    let h2 = ui.tab_rect(p[2]).unwrap();
    drag(&mut ui, 1, (h0.x + 4, h0.y + 4), (right(h2) - 2, h0.y + 4));
    assert_eq!(ui.children(tabs).unwrap(), [p[1], p[2], p[0]]);
    assert_eq!(ui.selected_tab(tabs), Some(p[0]));
    let kinds: Vec<UiEventKind> = events(&mut ui).iter().map(|e| e.kind).collect();
    assert_eq!(kinds.first(), Some(&UiEventKind::Reordered));
    assert!(kinds.iter().all(|&k| k == UiEventKind::Reordered));
    // Back to the start, one header at a time; a click elsewhere selects without moving.
    let h = ui.tab_rect(p[0]).unwrap();
    drag(&mut ui, 1, (h.x + 4, h.y + 4), (0, h.y + 4));
    assert_eq!(ui.children(tabs).unwrap(), [p[0], p[1], p[2]]);
    let h1 = ui.tab_rect(p[1]).unwrap();
    click(&mut ui, h1.x + 4, h1.y + 4);
    assert_eq!(ui.children(tabs).unwrap(), [p[0], p[1], p[2]]);
    assert_eq!(ui.selected_tab(tabs), Some(p[1]));
}

#[test]
fn tabs_keys_select_move_and_switch_from_inside() {
    let (mut ui, tabs, p, b) = tabs_ui();
    ui.focus(tabs).unwrap();
    assert!(ui.key(BK_K_RIGHT, true, Mods::NONE));
    assert_eq!(ui.selected_tab(tabs), Some(p[1]));
    assert!(ui.key(BK_K_RIGHT, true, Mods::SHIFT));
    assert_eq!(ui.children(tabs).unwrap(), [p[0], p[2], p[1]]);
    assert!(ui.key(BK_K_LEFT, true, Mods::NONE));
    assert_eq!(ui.selected_tab(tabs), Some(p[2]));
    // Down goes into the page; Ctrl+Tab switches pages from there (wrapping).
    ui.layout();
    assert!(ui.key(BK_K_DOWN, true, Mods::NONE));
    assert_eq!(ui.focused(), Some(b[2]));
    assert!(ui.key(BK_K_TAB, true, Mods::CTRL));
    assert_eq!(ui.selected_tab(tabs), Some(p[1]));
    assert_eq!(ui.focused(), Some(tabs)); // the button's page went away
    assert!(ui.key(BK_K_TAB, true, Mods::CTRL | Mods::SHIFT));
    assert_eq!(ui.selected_tab(tabs), Some(p[2]));
    let kinds: Vec<UiEventKind> = events(&mut ui).iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&UiEventKind::Reordered) && kinds.contains(&UiEventKind::Changed));
}

/// A 200 x 100 scroll box with `n` buttons in it, at the top-left of a 300 x 200 UI.
fn scroll_ui(n: usize) -> (Ui, WidgetId, Vec<WidgetId>) {
    let mut ui = Ui::new(300, 200);
    let list = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(list, Size::Fixed(200.0), Size::Fixed(100.0)).unwrap();
    let rows = (0..n).map(|i| ui.add_button(list, &format!("Row {i}")).unwrap()).collect();
    ui.layout();
    (ui, list, rows)
}

#[test]
fn scroll_by_wheel_thumb_track_and_drag() {
    let (mut ui, list, rows) = scroll_ui(30);
    assert_eq!(ui.kind(list), Some(WidgetKind::Scroll));
    assert_eq!(ui.scroll_axes(list), Some((false, true)));
    let (_, ch) = ui.scroll_content_size(list).unwrap();
    let max = ch - 100.0;
    assert!(max > 300.0);
    // Children are as wide as the box less the scrollbar.
    assert_eq!(ui.rect(rows[0]).unwrap().w, 190);
    // Wheel: down two lines, then up past the top.
    assert!(ui.pointer_wheel(0.0, -2.0, 50, 50));
    assert_eq!(ui.scroll_offset(list), Some((0.0, 80.0)));
    assert!(ui.pointer_wheel(0.0, 5.0, 50, 50));
    assert_eq!(ui.scroll_offset(list), Some((0.0, 0.0)));
    assert!(!ui.pointer_wheel(0.0, -1.0, 250, 150)); // outside: the game's
                                                     // The thumb, dragged to the bottom.
    drag(&mut ui, 1, (195, 5), (195, 400));
    assert_eq!(ui.scroll_offset(list), Some((0.0, max)));
    // The track above the thumb pages up by the box's height.
    click(&mut ui, 195, 5);
    assert_eq!(ui.scroll_offset(list), Some((0.0, max - 100.0)));
    // Middle-dragging over a button pans and does not click it.
    drag(&mut ui, 2, (50, 80), (50, 30));
    assert_eq!(ui.scroll_offset(list), Some((0.0, max - 50.0)));
    assert!(rows.iter().all(|&r| !ui.clicked(r)));
    let ev = events(&mut ui);
    assert!(!ev.is_empty() && ev.iter().all(|e| e.widget == list && e.kind == UiEventKind::Scrolled));
    // Our own calls queue nothing and are limited at the next layout.
    ui.set_scroll_offset(list, (0.0, 1e6)).unwrap();
    ui.layout();
    assert_eq!(ui.scroll_offset(list), Some((0.0, max)));
    assert!(ui.set_scroll_offset(list, (0.0, -1.0)).is_err());
    assert!(events(&mut ui).is_empty());
    // A button scrolled out of the box takes no clicks.
    let top = ui.rect(rows[0]).unwrap();
    assert!(bottom(top) <= 0);
    click(&mut ui, 50, top.y + 2);
    assert!(!ui.clicked(rows[0]));
}

#[test]
fn left_drag_on_an_empty_part_pans() {
    let mut ui = Ui::new(300, 200);
    let list = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(list, Size::Fixed(200.0), Size::Fixed(100.0)).unwrap();
    for i in 0..30 {
        ui.add_label(list, &format!("Line {i}")).unwrap();
    }
    ui.layout();
    drag(&mut ui, 1, (50, 90), (50, 10));
    assert_eq!(ui.scroll_offset(list), Some((0.0, 80.0)));
    assert!(ui.focused().is_none());
}

#[test]
fn wheel_goes_to_the_outer_box_when_the_inner_one_is_at_its_end() {
    let mut ui = Ui::new(300, 200);
    let outer = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(outer, Size::Fixed(200.0), Size::Fixed(100.0)).unwrap();
    let inner = ui.add_scroll(outer).unwrap();
    ui.set_size(inner, Size::Fill(1.0), Size::Fixed(60.0)).unwrap();
    for i in 0..10 {
        ui.add_label(inner, &format!("Inner {i}")).unwrap();
        ui.add_label(outer, &format!("Outer {i}")).unwrap();
    }
    ui.layout();
    let max = ui.scroll_content_size(inner).unwrap().1 - 60.0;
    ui.set_scroll_offset(inner, (0.0, max)).unwrap();
    ui.layout();
    assert!(ui.pointer_wheel(0.0, -1.0, 20, 20));
    assert_eq!(ui.scroll_offset(inner), Some((0.0, max)));
    assert_eq!(ui.scroll_offset(outer), Some((0.0, 40.0)));
    assert!(ui.pointer_wheel(0.0, 1.0, 20, 10)); // the inner box moved up 40
    assert_eq!(ui.scroll_offset(inner), Some((0.0, max - 40.0)));
}

#[test]
fn keys_scroll_the_focused_widget_into_view() {
    let (mut ui, list, rows) = scroll_ui(30);
    let view = Rect { x: 0, y: 0, w: 190, h: 100 };
    for _ in 0..30 {
        assert!(ui.key(BK_K_TAB, true, Mods::NONE));
        ui.layout();
        let r = ui.rect(ui.focused().unwrap()).unwrap();
        assert!(r.y >= view.y && bottom(r) <= bottom(view), "{r:?}");
    }
    assert_eq!(ui.focused(), Some(rows[29]));
    let (_, ch) = ui.scroll_content_size(list).unwrap();
    let near = |ui: &Ui, y: f32| ui.scroll_offset(list).is_some_and(|o| o.0 == 0.0 && (o.1 - y).abs() < 0.01);
    assert!(near(&ui, ch - 100.0));
    // Wrap to the top; Page Down moves a page.
    ui.key(BK_K_TAB, true, Mods::NONE);
    ui.layout();
    assert!(near(&ui, 0.0));
    assert!(ui.key(BK_K_PAGEDOWN, true, Mods::NONE));
    ui.layout();
    assert!(near(&ui, 100.0));
    let at = ui.scroll_offset(list);
    // A click does not scroll (the pressed widget would move under the pointer).
    let r = ui.rect(rows[6]).unwrap();
    let partly = (r.y < 0 || bottom(r) > 100).then_some(r);
    if let Some(r) = partly {
        click(&mut ui, 50, r.y.max(0) + 1);
        ui.layout();
        assert_eq!(ui.scroll_offset(list), at);
    }
}

#[test]
fn sideways_scrolling_and_the_draw_list() {
    let mut ui = Ui::new(300, 200);
    let list = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(list, Size::Fixed(100.0), Size::Fixed(100.0)).unwrap();
    ui.set_scroll_axes(list, true, true).unwrap();
    let wide = ui.add_button(list, "A long, long, long button").unwrap();
    for i in 0..10 {
        ui.add_button(list, &format!("{i}")).unwrap();
    }
    ui.layout();
    let (cw, _) = ui.scroll_content_size(list).unwrap();
    assert!(cw > 100.0);
    assert!(ui.pointer_wheel(1.0, 0.0, 20, 20));
    ui.layout();
    assert_eq!(ui.rect(wide).unwrap().x, -40);
    // Children draw inside a clip of the part that shows (less both scrollbars); the bars come after.
    let cmds = ui.draw_list().to_vec();
    let clip = Rect { x: 0, y: 0, w: 90, h: 90 };
    let at = cmds.iter().position(|c| *c == DrawCmd::PushClip(clip)).expect("the view clip");
    let text = cmds.iter().position(|c| matches!(c, DrawCmd::Text { .. })).unwrap();
    let thumb = ui.theme().scrollbar.normal.text;
    let bar = cmds.iter().rposition(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == thumb)).unwrap();
    assert!(at < text && text < bar);
}

#[test]
fn theme_text_has_the_panel_styles_and_old_files_load() {
    let t = brightkiln::ui::Theme::default();
    let text = t.to_text();
    for name in ["split.hovered.background", "tab.padding", "scrollbar.text_px", "split_width", "scrollbar_width"] {
        assert!(text.contains(&format!("\n{name} = ")), "{name}");
    }
    let old = "brightkiln theme 1\nbutton.text_px = 18\n";
    let back = brightkiln::ui::Theme::from_text(old).unwrap();
    assert_eq!((back.split, back.scrollbar_width), (t.split, t.scrollbar_width));
    let wide = brightkiln::ui::Theme::from_text("brightkiln theme 1\nsplit_width = 2\ntab.text_px = 12\n").unwrap();
    assert_eq!((wide.split_width, wide.tab.text_px), (2.0, 12.0));
    assert!(brightkiln::ui::Theme::from_text("brightkiln theme 1\nscrollbar_width = -1\n").is_err());
}

/// An editor-like layout: a split with a scrolling list on the left and tabs on the right.
fn panels_scene() -> Ui {
    let mut ui = Ui::new(320, 200);
    let split = ui.add_split(ui.root(), Orientation::Horizontal).unwrap();
    ui.set_size(split, FILL, FILL).unwrap();
    let list = ui.add_scroll(split).unwrap();
    ui.set_size(list, FILL, FILL).unwrap();
    for i in 0..12 {
        ui.add_button(list, &format!("Item {i}")).unwrap();
    }
    let tabs = ui.add_tabs(split).unwrap();
    ui.set_pane_weight(tabs, 1.5).unwrap();
    for title in ["Scene", "Props"] {
        let page = ui.add_column(tabs).unwrap();
        ui.set_tab_title(page, title).unwrap();
        ui.add_label(page, title).unwrap();
        let more = ui.add_checkbox(page, "Grid", true).unwrap();
        ui.focus(more).ok();
    }
    ui.layout();
    ui.pointer_wheel(0.0, -1.0, 20, 20);
    ui.pointer_moved(126, 100); // over the bar
    ui
}

#[test]
fn golden_panels() {
    let mut ui = panels_scene();
    let mut s = Surface::new(320, 200);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_panels.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_panels.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_panels.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_panels: {other:?}; actual saved to target/golden-failures");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the weights, minimums, drags and sizes, panes stay in order without overlapping, keep their
    /// minimums when they all fit, and with the bars fill the split exactly.
    #[test]
    fn split_panes_tile_the_split(
        horizontal in any::<bool>(),
        panes in prop::collection::vec((1u8..8, 0u8..60), 2..5),
        drags in prop::collection::vec((0usize..4, -200i32..800), 0..6),
        size in (200u32..800, 200u32..800),
        scale in prop::sample::select(vec![1.0f32, 1.25, 2.0]),
    ) {
        let dir = if horizontal { Orientation::Horizontal } else { Orientation::Vertical };
        let a = if horizontal { 0 } else { 1 };
        let mut ui = Ui::new(size.0, size.1);
        ui.set_scale(scale).unwrap();
        let split = ui.add_split(ui.root(), dir).unwrap();
        ui.set_size(split, FILL, FILL).unwrap();
        let ids: Vec<WidgetId> = panes.iter().map(|_| ui.add_column(split).unwrap()).collect();
        for (&id, &(w, min)) in ids.iter().zip(&panes) {
            ui.set_pane_weight(id, w as f32).unwrap();
            let m = [min as f32, 0.0];
            ui.set_min_max(id, (m[a], m[1 - a]), (f32::INFINITY, f32::INFINITY)).unwrap();
        }
        ui.layout();
        for &(bar, pos) in &drags {
            let bar = bar % (ids.len() - 1);
            let r = ui.rect(ids[bar]).unwrap();
            let edge = if horizontal { right(r) } else { bottom(r) };
            let at = |v: i32| if horizontal { (v, 5) } else { (5, v) };
            drag(&mut ui, 1, at(edge + 1), at(pos));
            ui.layout();
        }
        let len = [size.0, size.1][a] as f32 / scale;
        let mins: f32 = panes.iter().map(|p| p.1 as f32).sum::<f32>() + 6.0 * (ids.len() - 1) as f32;
        let span = |r: Rect| if horizontal { (r.x, right(r)) } else { (r.y, bottom(r)) };
        let mut prev = 0;
        for (i, &id) in ids.iter().enumerate() {
            let (s0, s1) = span(ui.rect(id).unwrap());
            prop_assert!(s0 >= prev && s1 >= s0);
            if mins <= len {
                prop_assert!((s1 - s0) as f32 >= panes[i].1 as f32 * scale - 1.0);
            }
            prev = s1;
        }
        if mins <= len {
            prop_assert_eq!(prev, [size.0, size.1][a] as i32);
        }
        prop_assert!(ids.iter().all(|&id| ui.pane_weight(id).is_some_and(|w| w > 0.0)));
    }

    /// Scrolling by any means keeps the offset within the content, and children clip to the part that shows.
    #[test]
    fn scroll_offsets_stay_in_range(
        rows in 0usize..40,
        ops in prop::collection::vec((0u8..5, -300i32..300), 0..12),
        both in any::<bool>(),
    ) {
        let mut ui = Ui::new(300, 200);
        let list = ui.add_scroll(ui.root()).unwrap();
        ui.set_size(list, Size::Fixed(150.0), Size::Fixed(120.0)).unwrap();
        ui.set_scroll_axes(list, both, true).unwrap();
        let mut ids: Vec<WidgetId> = (0..rows).map(|i| ui.add_button(list, &"wide ".repeat(i % 7 + 1)).unwrap()).collect();
        ui.layout();
        for &(op, v) in &ops {
            match op {
                0 => { ui.pointer_wheel(0.0, v as f32 / 50.0, 20, 20); }
                1 => drag(&mut ui, 1, (145, 5), (145, v)),
                2 => drag(&mut ui, 2, (20, 60), (20 + v / 3, 60 + v)),
                3 => { ui.set_scroll_offset(list, (v.unsigned_abs() as f32, v.unsigned_abs() as f32 * 3.0)).unwrap(); }
                _ => {
                    if let Some(id) = ids.pop() {
                        ui.remove(id).unwrap();
                    }
                }
            }
            ui.layout();
            let (ox, oy) = ui.scroll_offset(list).unwrap();
            let (cw, ch) = ui.scroll_content_size(list).unwrap();
            prop_assert!(ox >= 0.0 && oy >= 0.0);
            prop_assert!(ox <= (cw - 1.0).max(0.0) && oy <= (ch - 1.0).max(0.0));
            if !both {
                prop_assert_eq!(ox, 0.0);
            }
        }
        let cmds = ui.draw_list().to_vec();
        let mut depth = 0i32;
        for c in &cmds {
            match c {
                DrawCmd::PushClip(_) => depth += 1,
                DrawCmd::PopClip => depth -= 1,
                _ => {}
            }
            prop_assert!(depth >= 0);
        }
        prop_assert_eq!(depth, 0);
    }

    /// Any mix of adding, removing, hiding, selecting and dragging pages leaves one shown page (the selected one)
    /// when any page is shown, and never loses or duplicates a page.
    #[test]
    fn tabs_keep_one_selected_page(ops in prop::collection::vec((0u8..6, 0usize..8, 0i32..400), 0..24)) {
        let mut ui = Ui::new(400, 200);
        let tabs = ui.add_tabs(ui.root()).unwrap();
        ui.set_size(tabs, FILL, FILL).unwrap();
        let mut pages: Vec<WidgetId> = Vec::new();
        for &(op, i, x) in &ops {
            let pick = (!pages.is_empty()).then(|| pages[i % pages.len()]);
            match (op, pick) {
                (0, _) | (_, None) => {
                    let p = ui.add_column(tabs).unwrap();
                    ui.set_tab_title(p, &"T".repeat(i + 1)).unwrap();
                    pages.push(p);
                }
                (1, Some(p)) => {
                    ui.remove(p).unwrap();
                    pages.retain(|&q| q != p);
                }
                (2, Some(p)) => ui.set_visible(p, !ui.is_visible(p)).unwrap(),
                (3, Some(p)) => { ui.select_tab(p).ok(); }
                (4, Some(p)) => {
                    ui.layout();
                    if let Some(h) = ui.tab_rect(p) {
                        drag(&mut ui, 1, (h.x + 2, h.y + 2), (x, h.y + 2));
                    }
                }
                (_, Some(_)) => {
                    ui.focus(tabs).ok();
                    ui.key(BK_K_RIGHT, true, if x % 2 == 0 { Mods::SHIFT } else { Mods::NONE });
                }
            }
            ui.layout();
            let mut kids = ui.children(tabs).unwrap().to_vec();
            kids.sort();
            let mut want = pages.clone();
            want.sort();
            prop_assert_eq!(kids, want);
            let shown: Vec<WidgetId> = pages.iter().copied().filter(|&p| ui.rect(p).is_some()).collect();
            let any_visible = pages.iter().any(|&p| ui.is_visible(p));
            prop_assert_eq!(shown.len(), usize::from(any_visible));
            prop_assert_eq!(shown.first().copied(), ui.selected_tab(tabs));
        }
    }
}
