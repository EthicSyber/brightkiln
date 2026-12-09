use super::*;

fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

/// A fixed-size button, so tests do not depend on text sizes.
fn fixed_button(ui: &mut Ui, parent: WidgetId, w: f32, h: f32) -> WidgetId {
    let b = ui.add_button(parent, "").unwrap();
    ui.set_size(b, Size::Fixed(w), Size::Fixed(h)).unwrap();
    ui.set_padding(b, Some(Edges::ZERO)).unwrap();
    b
}

#[test]
fn ids_count_from_one_and_are_never_reused() {
    let mut ui = Ui::new(100, 100);
    assert_eq!(ui.root(), WidgetId(1));
    let row = ui.add_row(ui.root()).unwrap();
    let a = ui.add_label(row, "a").unwrap();
    assert_eq!((row, a), (WidgetId(2), WidgetId(3)));
    ui.remove(row).unwrap();
    assert!(!ui.contains(row) && !ui.contains(a), "the subtree goes too");
    assert_eq!(ui.set_text(a, "x"), Err(UiError::NoSuchWidget));
    assert_eq!(ui.rect(a), None);
    assert_eq!(ui.add_label(ui.root(), "b"), Ok(WidgetId(4)));
    assert_eq!(ui.children(ui.root()), Some(&[WidgetId(4)][..]));
    assert_eq!(ui.remove(ui.root()), Err(UiError::Root));
    assert!(!ui.contains(WidgetId(0)) && !ui.contains(WidgetId(u32::MAX)));
}

#[test]
fn only_containers_hold_children_and_values_are_checked() {
    let mut ui = Ui::new(100, 100);
    let l = ui.add_label(ui.root(), "a").unwrap();
    assert_eq!(ui.add_label(l, "b"), Err(UiError::NotAContainer));
    assert_eq!(ui.set_gap(l, 1.0), Err(UiError::NotAContainer));
    assert!(ui.set_size(l, Size::Fixed(-1.0), Size::Fit).is_err());
    assert!(ui.set_size(l, Size::Fill(0.0), Size::Fit).is_err());
    assert!(ui.set_size(l, Size::Fixed(f32::NAN), Size::Fit).is_err());
    assert!(ui.set_margin(l, Edges::all(f32::INFINITY)).is_err());
    assert!(ui.set_min_max(l, (0.0, 0.0), (f32::INFINITY, 5.0)).is_ok());
    assert!(ui.set_anchor(l, Anchor::Center, (f32::NAN, 0.0)).is_err());
    assert!(ui.add_grid(ui.root(), &[]).is_err());
    assert_eq!(ui.set_columns(l, &[Size::Fit]), Err(UiError::WrongKind));
    assert_eq!(ui.set_font(l, FontId(2)), Err(UiError::NoSuchFont));
    assert_eq!(ui.add_image(ui.root(), ImageId(1)), Err(UiError::NoSuchImage));
    assert_eq!(ui.set_size(ui.root(), Size::Fit, Size::Fit), Err(UiError::Root));
    let mut theme = Theme::default();
    theme.button.text_px = 0.0;
    assert!(ui.set_theme(theme).is_err());
}

#[test]
fn rows_place_children_with_gaps_margins_and_fill_weights() {
    let mut ui = Ui::new(200, 50);
    let row = ui.add_row(ui.root()).unwrap();
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_padding(row, Some(Edges::all(5.0))).unwrap();
    ui.set_gap(row, 10.0).unwrap();
    let a = fixed_button(&mut ui, row, 30.0, 20.0);
    let b = fixed_button(&mut ui, row, 0.0, 20.0);
    ui.set_size(b, Size::Fill(1.0), Size::Fixed(20.0)).unwrap();
    let c = fixed_button(&mut ui, row, 0.0, 20.0);
    ui.set_size(c, Size::Fill(3.0), Size::Fit).unwrap();
    ui.set_margin(c, Edges::new(2.0, 0.0, 2.0, 0.0)).unwrap();
    ui.layout();
    // 190 inside, minus 20 of gaps, 30 fixed and 4 of margins: 136 left, shared 1 : 3.
    assert_eq!(ui.rect(a), Some(r(5, 5, 30, 20)));
    assert_eq!(ui.rect(b), Some(r(45, 5, 34, 20)));
    assert_eq!(ui.rect(c), Some(r(91, 5, 102, 40)), "Fit height stretches across");
}

#[test]
fn fill_never_shrinks_below_its_content_and_max_is_kept() {
    let mut ui = Ui::new(100, 20);
    let row = ui.add_row(ui.root()).unwrap();
    ui.set_size(row, Size::Fill(1.0), Size::Fit).unwrap();
    let big = fixed_button(&mut ui, row, 0.0, 10.0);
    ui.set_size(big, Size::Fill(1.0), Size::Fixed(10.0)).unwrap();
    ui.set_min_max(big, (70.0, 0.0), (f32::INFINITY, f32::INFINITY)).unwrap();
    let small = fixed_button(&mut ui, row, 0.0, 10.0);
    ui.set_size(small, Size::Fill(1.0), Size::Fixed(10.0)).unwrap();
    let capped = fixed_button(&mut ui, row, 0.0, 10.0);
    ui.set_size(capped, Size::Fill(1.0), Size::Fixed(10.0)).unwrap();
    ui.set_min_max(capped, (0.0, 0.0), (10.0, f32::INFINITY)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(big).unwrap().w, 70);
    assert_eq!(ui.rect(small).unwrap().w, 20);
    assert_eq!(ui.rect(capped).unwrap().w, 10);
}

#[test]
fn columns_align_children_across() {
    let mut ui = Ui::new(100, 100);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fixed(100.0), Size::Fit).unwrap();
    for (align, x) in [(Align::Start, 0), (Align::Center, 40), (Align::End, 80)] {
        ui.set_align(col, align).unwrap();
        let b = fixed_button(&mut ui, col, 20.0, 10.0);
        ui.layout();
        assert_eq!(ui.rect(b).unwrap().x, x, "{align:?}");
        ui.remove(b).unwrap();
    }
    ui.set_align(col, Align::Stretch).unwrap();
    let l = ui.add_label(col, "wide").unwrap();
    ui.layout();
    assert_eq!(ui.rect(l).unwrap().w, 100);
    assert_eq!(ui.rect(col).unwrap().h, ui.rect(l).unwrap().h, "the column fits its content");
}

#[test]
fn scaled_neighbours_share_edges_exactly() {
    let mut ui = Ui::new(100, 30);
    ui.set_scale(1.5).unwrap();
    let row = ui.add_row(ui.root()).unwrap();
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let ids: Vec<_> = (0..7)
        .map(|_| {
            let b = fixed_button(&mut ui, row, 0.0, 0.0);
            ui.set_size(b, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
            b
        })
        .collect();
    ui.layout();
    let rects: Vec<_> = ids.iter().map(|&b| ui.rect(b).unwrap()).collect();
    assert_eq!(rects[0].x, 0);
    for w in rects.windows(2) {
        assert_eq!(w[0].x + w[0].w, w[1].x, "no gap, no overlap");
    }
    assert_eq!(rects[6].x + rects[6].w, 100);
    assert_eq!(rects[0].h, 30);
}

#[test]
fn anchors_pin_children_to_nine_points() {
    let mut ui = Ui::new(100, 80);
    let cases = [
        (Anchor::TopLeft, (0, 0)),
        (Anchor::Top, (45, 0)),
        (Anchor::TopRight, (90, 0)),
        (Anchor::Left, (0, 35)),
        (Anchor::Center, (45, 35)),
        (Anchor::Right, (90, 35)),
        (Anchor::BottomLeft, (0, 70)),
        (Anchor::Bottom, (45, 70)),
        (Anchor::BottomRight, (90, 70)),
    ];
    for (anchor, (x, y)) in cases {
        let b = fixed_button(&mut ui, ROOT, 10.0, 10.0);
        ui.set_anchor(b, anchor, (2.0, -3.0)).unwrap();
        ui.layout();
        assert_eq!(ui.rect(b), Some(r(x + 2, y - 3, 10, 10)), "{anchor:?}");
    }
    let hud = ui.add_anchor_box(ui.root()).unwrap();
    ui.set_size(hud, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(hud), Some(r(0, 0, 100, 80)));
}

#[test]
fn grids_size_tracks_and_rows() {
    let mut ui = Ui::new(200, 100);
    let g = ui.add_grid(ui.root(), &[Size::Fixed(50.0), Size::Fit, Size::Fill(1.0)]).unwrap();
    ui.set_size(g, Size::Fill(1.0), Size::Fit).unwrap();
    ui.set_gap(g, 5.0).unwrap();
    let cells: Vec<_> = [(10.0, 10.0), (30.0, 12.0), (5.0, 5.0), (8.0, 20.0)]
        .iter()
        .map(|&(w, h)| fixed_button(&mut ui, g, w, h))
        .collect();
    ui.set_align(g, Align::Start).unwrap();
    ui.layout();
    assert_eq!(ui.rect(cells[0]), Some(r(0, 0, 10, 10)));
    assert_eq!(ui.rect(cells[1]), Some(r(55, 0, 30, 12)));
    assert_eq!(ui.rect(cells[2]), Some(r(90, 0, 5, 5)));
    assert_eq!(ui.rect(cells[3]), Some(r(0, 17, 8, 20)), "row 2 starts below the tallest of row 1, plus the gap");
    assert_eq!(ui.rect(g).unwrap().h, 37);
}

#[test]
fn hidden_widgets_take_no_space_and_get_no_input() {
    let mut ui = Ui::new(100, 20);
    let row = ui.add_row(ui.root()).unwrap();
    let a = fixed_button(&mut ui, row, 10.0, 10.0);
    let b = fixed_button(&mut ui, row, 10.0, 10.0);
    ui.set_visible(a, false).unwrap();
    ui.layout();
    assert_eq!(ui.rect(a), None);
    assert_eq!(ui.rect(b).unwrap().x, 0);
    assert!(ui.pointer_button(1, true, 5, 5));
    assert!(ui.pointer_button(1, false, 5, 5));
    assert_eq!(ui.poll().map(|e| e.widget), Some(b));
}

#[test]
fn clicks_need_press_and_release_inside() {
    let mut ui = Ui::new(100, 100);
    let b = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    // Release outside: no click, but the release is still consumed (the button held it).
    assert!(ui.pointer_button(1, true, 5, 5));
    assert!(ui.is_pressed(b));
    assert!(ui.pointer_moved(50, 50), "a held button keeps the pointer");
    assert!(!ui.is_pressed(b) && !ui.is_hovered(b));
    assert!(ui.pointer_button(1, false, 50, 50));
    assert_eq!(ui.poll(), None);
    // Dragging out and back in still clicks.
    ui.pointer_button(1, true, 5, 5);
    ui.pointer_moved(60, 60);
    ui.pointer_moved(6, 6);
    ui.pointer_button(1, false, 6, 6);
    assert_eq!(ui.poll(), Some(UiEvent { widget: b, kind: UiEventKind::Clicked }));
    assert!(ui.clicked(b));
    ui.draw_list();
    assert!(!ui.clicked(b), "a frame ends when the UI is drawn");
    // Other buttons and empty space are not clicks; empty space is not consumed.
    assert!(ui.pointer_button(3, true, 5, 5));
    assert!(ui.pointer_button(3, false, 5, 5));
    assert!(!ui.pointer_button(1, true, 90, 90));
    assert!(!ui.pointer_button(1, false, 90, 90));
    assert_eq!(ui.poll(), None);
}

#[test]
fn disabled_buttons_block_but_do_not_click() {
    let mut ui = Ui::new(100, 100);
    let b = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    ui.set_enabled(b, false).unwrap();
    assert!(ui.pointer_button(1, true, 5, 5));
    assert!(ui.pointer_button(1, false, 5, 5));
    assert_eq!(ui.poll(), None);
    // Disabling while held drops the press.
    ui.set_enabled(b, true).unwrap();
    ui.pointer_button(1, true, 5, 5);
    ui.set_enabled(b, false).unwrap();
    ui.set_enabled(b, true).unwrap();
    ui.pointer_button(1, false, 5, 5);
    assert_eq!(ui.poll(), None);
    // So does leaving the window.
    ui.pointer_button(1, true, 5, 5);
    ui.pointer_left();
    ui.pointer_button(1, false, 5, 5);
    assert_eq!(ui.poll(), None);
}

#[test]
fn the_topmost_widget_gets_the_pointer() {
    let mut ui = Ui::new(100, 100);
    let under = fixed_button(&mut ui, ROOT, 50.0, 50.0);
    let over = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    ui.pointer_moved(10, 10);
    assert!(ui.is_hovered(over) && !ui.is_hovered(under));
    ui.pointer_moved(30, 30);
    assert!(ui.is_hovered(under));
    // A panel with a background takes the pointer (and hides what is under it); without one it lets it through.
    let panel = ui.add_column(ui.root()).unwrap();
    ui.set_size(panel, Size::Fixed(100.0), Size::Fixed(100.0)).unwrap();
    assert!(ui.pointer_moved(30, 30));
    assert!(ui.is_hovered(under), "a panel without a background lets the pointer through");
    let mut style = ui.style(panel).unwrap();
    style.normal.background = Color::new(0, 0, 0, 128);
    ui.set_style(panel, Some(style)).unwrap();
    assert!(ui.pointer_moved(30, 30));
    assert!(!ui.is_hovered(under));
    assert!(ui.pointer_button(1, true, 30, 30));
    ui.pointer_button(1, false, 30, 30);
    assert_eq!(ui.poll(), None);
}

#[test]
fn children_outside_their_container_are_clipped_for_input() {
    let mut ui = Ui::new(100, 100);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fixed(20.0), Size::Fixed(20.0)).unwrap();
    let b = fixed_button(&mut ui, col, 50.0, 50.0);
    assert!(ui.pointer_moved(10, 10));
    assert!(ui.is_hovered(b));
    assert!(!ui.pointer_moved(40, 40), "the part outside the column is cut off");
    // The draw list clips it too.
    let cmds = ui.draw_list().to_vec();
    assert!(cmds.contains(&DrawCmd::PushClip(r(0, 0, 20, 20))));
}

#[test]
fn removing_a_held_button_drops_the_press() {
    let mut ui = Ui::new(100, 100);
    let b = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    ui.pointer_button(1, true, 5, 5);
    ui.remove(b).unwrap();
    let c = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    assert!(!ui.pointer_button(1, false, 5, 5) || ui.poll().is_none());
    assert!(!ui.clicked(c));
}

#[test]
fn draw_lists_balance_clips_and_follow_state() {
    let mut ui = Ui::new(200, 100);
    let col = ui.add_column(ui.root()).unwrap();
    let l = ui.add_label(col, "Hi").unwrap();
    let b = ui.add_button(col, "Go").unwrap();
    let cmds = ui.draw_list().to_vec();
    let pushes = cmds.iter().filter(|c| matches!(c, DrawCmd::PushClip(_))).count();
    let pops = cmds.iter().filter(|c| matches!(c, DrawCmd::PopClip)).count();
    assert_eq!(pushes, pops);
    let lr = ui.rect(l).unwrap();
    let theme = Theme::default();
    let pad = theme.label.padding.left as i32;
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text { text, x, .. } if text == "Hi" && *x == lr.x + pad)));
    let normal = theme.button.normal.background;
    assert!(cmds.contains(&DrawCmd::Rect { rect: ui.rect(b).unwrap(), color: normal }));
    let br = ui.rect(b).unwrap();
    ui.pointer_moved(br.x + 1, br.y + 1);
    let hovered = theme.button.hovered.background;
    assert!(ui.draw_list().contains(&DrawCmd::Rect { rect: br, color: hovered }));
}

#[test]
fn images_are_stretched_over_their_content_box() {
    let mut ui = Ui::new(100, 100);
    let mut img = Surface::new(2, 2);
    img.fill(Color::new(255, 0, 0, 255));
    let id = ui.register_image(&img).unwrap();
    let w = ui.add_image(ui.root(), id).unwrap();
    ui.layout();
    assert_eq!(ui.rect(w), Some(r(0, 0, 2, 2)), "natural size: its pixels as logical pixels");
    ui.set_size(w, Size::Fixed(10.0), Size::Fixed(6.0)).unwrap();
    ui.set_tint(w, Color::new(0, 0, 255, 255)).unwrap();
    let mut s = Surface::new(20, 20);
    ui.draw(&mut s);
    assert_eq!(s.get(9, 5), Some(Color::new(0, 0, 0, 255)), "red tinted blue is black");
    assert_eq!(s.get(10, 5), Some(Color::new(0, 0, 0, 0)));
    assert_eq!(s.clip(), r(0, 0, 20, 20), "the clip is left as it was");
}

#[test]
fn layout_reruns_only_after_changes() {
    let mut ui = Ui::new(100, 100);
    let b = fixed_button(&mut ui, ROOT, 10.0, 10.0);
    ui.layout();
    assert!(!ui.layout_dirty);
    ui.set_viewport(100, 100);
    assert!(!ui.layout_dirty);
    ui.set_viewport(50, 50);
    ui.set_anchor(b, Anchor::BottomRight, (0.0, 0.0)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(b), Some(r(40, 40, 10, 10)));
}

#[test]
fn very_deep_trees_are_fine() {
    let mut ui = Ui::new(100, 100);
    let mut parent = ui.root();
    for _ in 0..20_000 {
        parent = ui.add_column(parent).unwrap();
    }
    let l = ui.add_label(parent, "deep").unwrap();
    assert!(!ui.draw_list().is_empty());
    assert!(ui.rect(l).is_some());
    ui.remove(WidgetId(2)).unwrap();
    assert!(!ui.contains(l));
}

#[test]
fn events_queue_in_order() {
    let mut ui = Ui::new(100, 100);
    let row = ui.add_row(ui.root()).unwrap();
    let a = fixed_button(&mut ui, row, 10.0, 10.0);
    let b = fixed_button(&mut ui, row, 10.0, 10.0);
    for x in [15, 5, 15] {
        ui.pointer_button(1, true, x, 5);
        ui.pointer_button(1, false, x, 5);
    }
    let got: Vec<_> = std::iter::from_fn(|| ui.poll()).map(|e| e.widget).collect();
    assert_eq!(got, [b, a, b]);
}

// ---- piece 2: controls, focus and navigation ----

use crate::actions::{Actions, Binding, Mods, RawInput};
use crate::keys::*;

fn press(ui: &mut Ui, code: i32) -> bool {
    ui.key(code, true, Mods::NONE)
}

fn events(ui: &mut Ui) -> Vec<(WidgetId, UiEventKind)> {
    std::iter::from_fn(|| ui.poll()).map(|e| (e.widget, e.kind)).collect()
}

fn click(ui: &mut Ui, x: i32, y: i32) {
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

#[test]
fn checkboxes_toggle_on_click_and_accept() {
    let mut ui = Ui::new(200, 100);
    let c = ui.add_checkbox(ui.root(), "Sound", false).unwrap();
    assert_eq!((ui.kind(c), ui.checked(c), ui.text(c)), (Some(WidgetKind::Checkbox), Some(false), Some("Sound")));
    ui.layout();
    let rc = ui.rect(c).unwrap();
    assert!(rc.w > 16 && rc.h >= 16, "box plus label: {rc:?}");
    assert!(ui.pointer_button(1, true, rc.x + 2, rc.y + 2));
    assert!(ui.is_pressed(c) && ui.checked(c) == Some(false), "toggles on release");
    ui.pointer_button(1, false, rc.x + 2, rc.y + 2);
    assert_eq!(ui.checked(c), Some(true));
    assert_eq!(ui.focused(), Some(c), "a click focuses");
    assert_eq!(events(&mut ui), vec![(c, UiEventKind::Changed)]);
    assert!(!ui.clicked(c), "checkboxes change, they do not click");
    for k in [BK_K_SPACE, BK_K_RETURN] {
        assert!(press(&mut ui, k));
    }
    assert_eq!(ui.checked(c), Some(true));
    assert_eq!(events(&mut ui).len(), 2);
    ui.set_checked(c, false).unwrap();
    assert!(ui.poll().is_none(), "the app's own changes queue nothing");
    assert_eq!(ui.set_checked(ROOT, true), Err(UiError::WrongKind));
    ui.set_enabled(c, false).unwrap();
    assert_eq!(ui.focused(), None, "disabling drops focus");
    click(&mut ui, rc.x + 2, rc.y + 2);
    assert_eq!(ui.checked(c), Some(false));
    // The box and mark draw in the checkbox style.
    ui.set_enabled(c, true).unwrap();
    ui.set_checked(c, true).unwrap();
    ui.pointer_left();
    let style = ui.theme().checkbox;
    let cmds = ui.draw_list().to_vec();
    assert!(cmds.contains(&DrawCmd::Rect {
        rect: r(rc.x + 2, rc.y + 2 + (rc.h - 4 - 16) / 2, 16, 16),
        color: style.normal.background
    }));
    assert!(cmds
        .iter()
        .any(|c| matches!(c, DrawCmd::Rect { color, rect } if *color == style.normal.text && rect.w == 8)));
}

#[test]
fn sliders_jump_drag_step_and_stay_in_range() {
    let mut ui = Ui::new(300, 100);
    let s = ui.add_slider(ui.root(), 0.0, 100.0, 150.0).unwrap();
    assert_eq!(ui.value(s), Some(100.0), "clamped");
    assert!(ui.add_slider(ROOT, 1.0, 0.0, 0.0).is_err());
    assert!(ui.add_slider(ROOT, f32::MIN, f32::MAX, 0.0).is_err());
    assert!(ui.add_slider(ROOT, 0.0, 1.0, f32::INFINITY).is_err());
    assert!(ui.set_value(s, f32::NAN).is_err());
    assert!(ui.set_slider_step(s, Some(0.0)).is_err());
    ui.set_size(s, Size::Fixed(110.0), Size::Fixed(20.0)).unwrap();
    ui.set_padding(s, Some(Edges::ZERO)).unwrap();
    ui.layout();
    // Thumb 10 wide, travel 100: x = 5 + value.
    assert_eq!(ui.rect(s), Some(r(0, 0, 110, 20)));
    assert!(ui.pointer_button(1, true, 30, 10));
    assert_eq!(ui.value(s), Some(25.0));
    assert!(ui.is_pressed(s));
    ui.pointer_moved(200, 90);
    assert_eq!(ui.value(s), Some(100.0), "dragging follows outside the slider too");
    ui.pointer_moved(200, 90);
    ui.pointer_button(1, false, 200, 90);
    ui.pointer_moved(5, 10);
    assert_eq!(ui.value(s), Some(100.0), "the drag ended");
    assert_eq!(events(&mut ui), vec![(s, UiEventKind::Changed); 2], "one event per change");
    // Steps snap pointer, keys and calls.
    ui.set_slider_step(s, Some(30.0)).unwrap();
    assert_eq!((ui.value(s), ui.slider_step(s), ui.slider_range(s)), (Some(90.0), Some(30.0), Some((0.0, 100.0))));
    assert_eq!(ui.focused(), Some(s));
    assert!(press(&mut ui, BK_K_RIGHT));
    assert_eq!(ui.value(s), Some(90.0), "100 is not on a step");
    press(&mut ui, BK_K_LEFT);
    assert_eq!(ui.value(s), Some(60.0));
    ui.set_value(s, 44.0).unwrap();
    assert_eq!(ui.value(s), Some(30.0));
    ui.set_slider_step(s, None).unwrap();
    press(&mut ui, BK_K_RIGHT);
    assert_eq!(ui.value(s), Some(35.0), "without a step, a twentieth of the range");
    // A disabled slider ignores the pointer.
    ui.set_enabled(s, false).unwrap();
    click(&mut ui, 105, 10);
    assert_eq!(ui.value(s), Some(35.0));
    let empty = ui.add_slider(ROOT, 3.0, 3.0, 9.0).unwrap();
    assert_eq!(ui.value(empty), Some(3.0));
}

#[test]
fn text_inputs_type_edit_and_submit() {
    let mut ui = Ui::new(300, 100);
    let t = ui.add_text_input(ui.root(), "a\nb").unwrap();
    assert_eq!((ui.text(t), ui.caret(t)), (Some("ab"), Some(2)), "control characters dropped, caret at the end");
    assert!(!ui.type_text("x"), "not focused");
    ui.focus(t).unwrap();
    assert!(ui.type_text("é€"));
    assert_eq!(ui.text(t), Some("abé€"));
    for k in [BK_K_LEFT, BK_K_BACKSPACE] {
        assert!(press(&mut ui, k));
    }
    assert_eq!((ui.text(t), ui.caret(t)), (Some("ab€"), Some(2)));
    press(&mut ui, BK_K_DELETE);
    press(&mut ui, BK_K_HOME);
    press(&mut ui, BK_K_DELETE);
    assert_eq!((ui.text(t), ui.caret(t)), (Some("b"), Some(0)));
    press(&mut ui, BK_K_BACKSPACE); // nothing before the caret
    press(&mut ui, BK_K_END);
    assert_eq!(ui.caret(t), Some(1));
    assert!(press(&mut ui, BK_K_A), "typing keys do not reach the game");
    assert!(ui.key(BK_K_A, false, Mods::NONE), "nor do their releases");
    assert!(!ui.key(BK_K_B, false, Mods::NONE));
    press(&mut ui, BK_K_RETURN);
    let ev = events(&mut ui);
    assert_eq!(ev.iter().filter(|e| e.1 == UiEventKind::Changed).count(), 4);
    assert_eq!(ev.last(), Some(&(t, UiEventKind::Submitted)));
    // Limits.
    ui.set_text(t, "hello").unwrap();
    ui.set_max_chars(t, Some(3)).unwrap();
    assert_eq!((ui.text(t), ui.caret(t), ui.max_chars(t)), (Some("hel"), Some(3), Some(3)));
    assert!(ui.type_text("p"));
    assert_eq!(ui.text(t), Some("hel"));
    assert!(ui.poll().is_none(), "nothing changed");
    assert_eq!(ui.set_max_chars(ROOT, None), Err(UiError::WrongKind));
}

#[test]
fn text_inputs_place_the_caret_and_scroll_to_it() {
    let mut ui = Ui::new(400, 100);
    let t = ui.add_text_input(ui.root(), "abcdefghijklmnopqrstuvwxyz").unwrap();
    ui.set_size(t, Size::Fixed(60.0), Size::Fit).unwrap();
    ui.focus(t).unwrap();
    let cmds = ui.draw_list().to_vec();
    let (clip, text_x, caret) = text_parts(&cmds);
    assert!(text_x < clip.x, "scrolled so the caret at the end shows");
    assert!(caret.x >= clip.x && caret.x + caret.w <= clip.x + clip.w, "{caret:?} in {clip:?}");
    assert_eq!(caret.x + caret.w, clip.x + clip.w, "scrolled no further than needed");
    press(&mut ui, BK_K_HOME);
    let (clip, text_x, caret) = text_parts(ui.draw_list());
    assert_eq!((text_x, caret.x), (clip.x, clip.x));
    // A click puts the caret at the nearest boundary.
    let w = Font::builtin().measure("abc", 16.0).0;
    click(&mut ui, clip.x + w + 1, clip.y + 2);
    assert_eq!(ui.caret(t), Some(3));
    click(&mut ui, clip.x + 1000, clip.y + 2); // outside: focus goes, the caret stays
    assert_eq!((ui.focused(), ui.caret(t)), (None, Some(3)));
    let (_, _, none) = text_parts_opt(ui.draw_list());
    assert!(none.is_none(), "no caret without focus");
}

fn text_parts_opt(cmds: &[DrawCmd]) -> (Rect, i32, Option<Rect>) {
    let i = cmds.iter().rposition(|c| matches!(c, DrawCmd::PushClip(_))).unwrap();
    let DrawCmd::PushClip(clip) = cmds[i] else { unreachable!() };
    // Text fields draw through the text engine since 0.35 4c2b1.
    let x = match &cmds[i + 1] {
        DrawCmd::Text { x, .. } | DrawCmd::Layout { x, .. } => *x,
        _ => panic!("{cmds:?}"),
    };
    let caret = match cmds[i + 2] {
        DrawCmd::Rect { rect, .. } => Some(rect),
        _ => None,
    };
    (clip, x, caret)
}

fn text_parts(cmds: &[DrawCmd]) -> (Rect, i32, Rect) {
    let (clip, x, caret) = text_parts_opt(cmds);
    (clip, x, caret.expect("a caret"))
}

#[test]
fn viewports_pass_input_through_and_map_points() {
    let mut ui = Ui::new(200, 200);
    let img = ui.register_image(&Surface::new(40, 20)).unwrap();
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_anchor(col, Anchor::TopLeft, (10.0, 10.0)).unwrap();
    let v = ui.add_viewport(col, img).unwrap();
    let b = fixed_button(&mut ui, col, 10.0, 10.0);
    ui.set_scale(2.0).unwrap();
    ui.layout();
    assert_eq!(ui.rect(v), Some(r(20, 20, 80, 40)));
    assert_eq!(ui.viewport_point(v, 20, 20), Some((0.0, 0.0)));
    assert_eq!(ui.viewport_point(v, 99, 59), Some((39.5, 19.5)));
    assert_eq!((ui.viewport_point(v, 100, 20), ui.viewport_point(b, 30, 70)), (None, None));
    assert!(!ui.pointer_moved(30, 30) && !ui.pointer_button(1, true, 30, 30), "not consumed");
    assert!(!ui.pointer_button(1, false, 30, 30));
    assert_eq!(ui.focused(), Some(v), "but a click focuses it");
    assert!(!press(&mut ui, BK_K_SPACE) && !press(&mut ui, BK_K_LEFT) && !press(&mut ui, BK_K_ESCAPE));
    assert!(press(&mut ui, BK_K_TAB), "Tab leaves it");
    assert_eq!(ui.focused(), Some(b));
    // The draw list shows the image over the content box; a new image of another size relays out.
    assert!(ui.draw_list().contains(&DrawCmd::Image {
        rect: r(20, 20, 80, 40),
        image: img,
        src: r(0, 0, 40, 20),
        tint: crate::sprite::WHITE
    }));
    ui.update_image(img, &Surface::new(10, 10)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(v), Some(r(20, 20, 20, 20)));
    assert_eq!(ui.update_image(ImageId(9), &Surface::new(1, 1)), Err(UiError::NoSuchImage));
    let img2 = ui.register_image(&Surface::new(5, 5)).unwrap();
    ui.set_image(v, img2).unwrap();
}

#[test]
fn tab_order_follows_the_tree_and_skips_what_cannot_focus() {
    let mut ui = Ui::new(400, 400);
    let col = ui.add_column(ui.root()).unwrap();
    let a = ui.add_button(col, "a").unwrap();
    ui.add_label(col, "label").unwrap();
    let row = ui.add_row(col).unwrap();
    let b = ui.add_checkbox(row, "b", false).unwrap();
    let off = ui.add_slider(row, 0.0, 1.0, 0.0).unwrap();
    let hid = ui.add_text_input(row, "").unwrap();
    let c = ui.add_text_input(col, "").unwrap();
    ui.set_enabled(off, false).unwrap();
    ui.set_visible(hid, false).unwrap();
    assert!(press(&mut ui, BK_K_TAB));
    assert_eq!(ui.focused(), Some(a));
    let mut seen = vec![];
    for _ in 0..4 {
        press(&mut ui, BK_K_TAB);
        seen.push(ui.focused().unwrap());
    }
    assert_eq!(seen, vec![b, c, a, b]);
    ui.key(BK_K_TAB, true, Mods::SHIFT);
    ui.key(BK_K_TAB, true, Mods::SHIFT);
    assert_eq!(ui.focused(), Some(c), "Shift+Tab wraps backwards (also out of a text input)");
    assert_eq!(ui.focus(off), Err(UiError::InvalidValue("hidden and disabled widgets cannot take focus")));
    assert_eq!(ui.focus(row), Err(UiError::WrongKind));
    // Hiding or removing the focused widget drops the focus.
    ui.set_visible(c, false).unwrap();
    ui.layout();
    assert_eq!(ui.focused(), None);
    ui.focus(b).unwrap();
    ui.remove(row).unwrap();
    assert_eq!(ui.focused(), None);
    let mut empty = Ui::new(10, 10);
    assert!(!press(&mut empty, BK_K_TAB), "nothing to focus: Tab goes to the game");
}

/// Buttons at grid positions (col, row), 20 x 20 with 10 between.
fn grid_buttons(ui: &mut Ui, cells: &[(i32, i32)]) -> Vec<WidgetId> {
    cells
        .iter()
        .map(|&(c, r)| {
            let b = fixed_button(ui, ROOT, 20.0, 20.0);
            ui.set_anchor(b, Anchor::TopLeft, (c as f32 * 30.0, r as f32 * 30.0)).unwrap();
            b
        })
        .collect()
}

#[test]
fn arrows_move_to_the_nearest_widget_that_way() {
    let mut ui = Ui::new(300, 300);
    // . a .
    // b x c
    // . d e
    let ids = grid_buttons(&mut ui, &[(1, 0), (0, 1), (1, 1), (2, 1), (1, 2), (2, 2)]);
    let [a, b, x, c, d, e] = ids[..] else { unreachable!() };
    for (key, want) in [(BK_K_UP, a), (BK_K_LEFT, b), (BK_K_RIGHT, c), (BK_K_DOWN, d)] {
        ui.focus(x).unwrap();
        assert!(press(&mut ui, key));
        assert_eq!(ui.focused(), Some(want));
    }
    // Straight ahead beats diagonal; nothing that way leaves the focus.
    ui.focus(c).unwrap();
    press(&mut ui, BK_K_DOWN);
    assert_eq!(ui.focused(), Some(e));
    assert!(press(&mut ui, BK_K_DOWN), "consumed even without a move");
    assert_eq!(ui.focused(), Some(e));
    press(&mut ui, BK_K_LEFT);
    assert_eq!(ui.focused(), Some(d));
    // Ties go to the lower id.
    let mut ui = Ui::new(300, 300);
    let ids = grid_buttons(&mut ui, &[(1, 1), (2, 0), (2, 2), (0, 0), (0, 2)]);
    for (key, want) in [(BK_K_RIGHT, ids[1]), (BK_K_LEFT, ids[3])] {
        ui.focus(ids[0]).unwrap();
        press(&mut ui, key);
        assert_eq!(ui.focused(), Some(want));
    }
    // With nothing focused, arrows are the game's.
    ui.clear_focus();
    assert!(!press(&mut ui, BK_K_DOWN));
}

#[test]
fn keys_press_widgets_and_queue_back() {
    let mut ui = Ui::new(300, 300);
    let b = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    assert!(!press(&mut ui, BK_K_ESCAPE), "nothing focused: Escape is the game's");
    ui.focus(b).unwrap();
    for k in [BK_K_RETURN, BK_K_KP_ENTER, BK_K_SPACE, BK_K_ESCAPE] {
        assert!(press(&mut ui, k));
    }
    assert!(!press(&mut ui, BK_K_A), "other keys pass through");
    use UiEventKind::{Back, Clicked};
    assert_eq!(events(&mut ui), vec![(b, Clicked), (b, Clicked), (b, Clicked), (b, Back)]);
    assert!(ui.clicked(b));
    // Without key navigation, keys pass through, but text inputs still edit.
    ui.set_key_nav(false);
    assert!(!ui.key_nav());
    assert!(!press(&mut ui, BK_K_RETURN) && !press(&mut ui, BK_K_TAB));
    assert!(press(&mut ui, BK_K_ESCAPE));
    let t = ui.add_text_input(ROOT, "ab").unwrap();
    ui.focus(t).unwrap();
    assert!(press(&mut ui, BK_K_BACKSPACE) && press(&mut ui, BK_K_TAB));
    assert_eq!((ui.text(t), ui.focused()), (Some("a"), Some(t)));
}

#[test]
fn actions_navigate_like_a_gamepad() {
    let mut actions = Actions::new();
    let keys = [BK_K_UP, BK_K_DOWN, BK_K_LEFT, BK_K_RIGHT, BK_K_RETURN, BK_K_ESCAPE];
    let ids: Vec<_> = ["up", "down", "left", "right", "accept", "back"]
        .iter()
        .zip(keys)
        .map(|(n, k)| {
            let id = actions.add_button(n).unwrap();
            actions.bind(id, Binding::Key(k)).unwrap();
            id
        })
        .collect();
    let nav = UiNav { up: ids[0], down: ids[1], left: ids[2], right: ids[3], accept: ids[4], back: ids[5] };
    let mut tap = |ui: &mut Ui, key: i32| {
        actions.handle(RawInput::Key { key, down: true });
        actions.update();
        let used = ui.handle_actions(&actions, &nav);
        actions.handle(RawInput::Key { key, down: false });
        actions.update();
        assert!(!ui.handle_actions(&actions, &nav), "pressed this frame only");
        used
    };
    let mut ui = Ui::new(300, 300);
    let col = ui.add_column(ui.root()).unwrap();
    let c = ui.add_checkbox(col, "c", false).unwrap();
    let s = ui.add_slider(col, 0.0, 10.0, 5.0).unwrap();
    ui.set_slider_step(s, Some(1.0)).unwrap();
    assert!(tap(&mut ui, BK_K_ESCAPE));
    assert_eq!(events(&mut ui), vec![(ROOT, UiEventKind::Back)], "back with nothing focused names the root");
    assert!(tap(&mut ui, BK_K_UP));
    assert_eq!(ui.focused(), Some(c), "from nothing to the first");
    tap(&mut ui, BK_K_RETURN);
    assert_eq!(ui.checked(c), Some(true));
    tap(&mut ui, BK_K_DOWN);
    tap(&mut ui, BK_K_RIGHT);
    tap(&mut ui, BK_K_RIGHT);
    tap(&mut ui, BK_K_LEFT);
    assert_eq!((ui.focused(), ui.value(s)), (Some(s), Some(6.0)));
    assert_eq!(events(&mut ui).len(), 4);
}

#[test]
fn the_focused_widget_is_outlined() {
    let mut ui = Ui::new(100, 100);
    ui.set_scale(1.5).unwrap();
    let b = fixed_button(&mut ui, ROOT, 20.0, 20.0);
    let ring = |ui: &mut Ui| {
        let focus = ui.theme().focus;
        ui.draw_list().iter().any(|c| matches!(c, DrawCmd::RectOutline { color, thickness: 3, .. } if *color == focus))
    };
    assert!(!ring(&mut ui));
    ui.focus(b).unwrap();
    assert!(ring(&mut ui));
    let mut theme = *ui.theme();
    theme.focus = Color::new(0, 0, 0, 0);
    ui.set_theme(theme).unwrap();
    assert!(!ring(&mut ui));
    theme.slider_length = -1.0;
    assert!(ui.set_theme(theme).is_err());
}

#[test]
fn a_fill_viewport_follows_its_rectangle_when_its_target_does() {
    // The usual set-up: a render target kept the size of the viewport's rectangle. Along Fill axes the image must not
    // hold the layout at an old size, at any scale, growing or shrinking.
    let mut ui = Ui::new(400, 200);
    let row = ui.add_row(ROOT).unwrap();
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let target = ui.register_image(&Surface::new(1, 1)).unwrap();
    let view = ui.add_viewport(row, target).unwrap();
    ui.set_size(view, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let side = ui.add_column(row).unwrap();
    ui.set_size(side, Size::Fixed(100.0), Size::Fill(1.0)).unwrap();
    let follow = |ui: &mut Ui| {
        for _ in 0..3 {
            ui.layout();
            let r = ui.rect(view).unwrap();
            ui.update_image(target, &Surface::new(r.w as u32, r.h as u32)).unwrap();
        }
        ui.layout();
        (ui.rect(view).unwrap(), ui.rect(side).unwrap())
    };
    let (v, s) = follow(&mut ui);
    assert_eq!((v.w, v.h, s.x), (300, 200, 300));
    ui.set_scale(1.25).unwrap();
    let (v, s) = follow(&mut ui);
    assert_eq!((v.w, v.h, s.x, s.w), (275, 200, 275, 125));
    ui.set_scale(1.0).unwrap();
    let (v, _) = follow(&mut ui);
    assert_eq!((v.w, v.h), (300, 200));
    // A Fit viewport is its image's size.
    ui.set_size(view, Size::Fit, Size::Fit).unwrap();
    ui.update_image(target, &Surface::new(40, 30)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(view).unwrap().w, 40);
}

#[test]
fn a_fill_image_drawn_at_its_rectangle_does_not_grow_the_layout() {
    // Found by fuzzing the editor app: a ruler image redrawn at its rectangle's size, in a column that fits its
    // children, grew by the scale on every layout (until a surface was too large). Along a Fill axis an image asks
    // for nothing, as a viewport does; along a Fit axis it is its image's size.
    let mut ui = Ui::new(400, 200);
    ui.set_scale(2.0).unwrap();
    let col = ui.add_column(ROOT).unwrap();
    ui.set_size(col, Size::Fit, Size::Fit).unwrap();
    let image = ui.register_image(&Surface::new(1, 1)).unwrap();
    let w = ui.add_image(col, image).unwrap();
    ui.set_size(w, Size::Fill(1.0), Size::Fixed(10.0)).unwrap();
    let fixed = ui.add_label(col, "ruler").unwrap();
    for _ in 0..8 {
        ui.layout();
        let r = ui.rect(w).unwrap();
        ui.update_image(image, &Surface::new(r.w.max(1) as u32, r.h.max(1) as u32)).unwrap();
    }
    ui.layout();
    assert_eq!(ui.rect(w).unwrap().w, ui.rect(fixed).unwrap().w);
    ui.set_size(w, Size::Fit, Size::Fixed(10.0)).unwrap();
    ui.update_image(image, &Surface::new(300, 20)).unwrap();
    ui.layout();
    assert_eq!(ui.rect(w).unwrap().w, 600);
}
