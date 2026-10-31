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
