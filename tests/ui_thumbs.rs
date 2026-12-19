//! Thumbnail grids (0.34): layout at scales 1, 1.5 and 2, only what shows asked for and drawn (thousands and a
//! million items), selection and scrolling by the keys and the pointer, thumbnails asked for by event and given late,
//! the copies (shrunk exactly, made again at a new scale or size) and their byte budget, context menus moving the
//! cursor first, hostile values, and the golden images in the default theme and a custom one. Regenerate the images
//! with BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_thumbs

#[path = "support/ui_thumb_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::{
    BK_K_A, BK_K_DOWN, BK_K_END, BK_K_HOME, BK_K_LEFT, BK_K_MENU, BK_K_PAGEDOWN, BK_K_PAGEUP, BK_K_RETURN, BK_K_RIGHT,
    BK_K_SPACE, BK_K_UP,
};
use brightkiln::ui::{DrawCmd, SelectionMode, Size, Theme, Ui, UiError, UiEvent, UiEventKind, WidgetKind};
use brightkiln::{imageio, Color, Rect, Surface};
use scene::{answer, key_of, picture, shot, thumb_scene, wanted, ThumbScene};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn press(ui: &mut Ui, key: i32, mods: Mods) {
    ui.key(key, true, mods);
    ui.key(key, false, mods);
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn click(ui: &mut Ui, button: i32, (x, y): (i32, i32)) {
    ui.pointer_button(button, true, x, y);
    ui.pointer_button(button, false, x, y);
}

fn index_of(key: u64) -> usize {
    ((key - 1) / 7) as usize
}

/// The scene laid out with focus on the grid and its events dropped.
fn focused(w: u32, h: u32, n: usize) -> ThumbScene {
    let mut s = thumb_scene(w, h, 1.0, n);
    s.ui.focus(s.grid).unwrap();
    s.ui.layout();
    events(&mut s.ui);
    s
}

fn cursor(s: &mut ThumbScene) -> usize {
    index_of(s.ui.view_cursor(s.grid).unwrap())
}

#[test]
fn layout_at_every_scale() {
    for scale in [1.0f32, 1.5, 2.0] {
        let (w, h) = ((480.0 * scale) as u32, (320.0 * scale) as u32);
        let mut s = thumb_scene(w, h, scale, 10_000);
        assert_eq!(s.ui.kind(s.grid), Some(WidgetKind::Thumbnails));
        let keys = wanted(&mut s.ui);
        assert_eq!(s.ui.grid_columns(s.grid), Some(4), "scale {scale}");
        assert_eq!(keys, (0..12).map(key_of).collect::<Vec<_>>(), "scale {scale}");
        let side = (96.0 * scale).round() as i32;
        let r0 = s.ui.thumbnail_rect(s.grid, key_of(0)).unwrap();
        let r1 = s.ui.thumbnail_rect(s.grid, key_of(1)).unwrap();
        let r4 = s.ui.thumbnail_rect(s.grid, key_of(4)).unwrap();
        assert_eq!((r0.w, r0.h), (side, side));
        let g = s.ui.rect(s.grid).unwrap();
        assert_eq!((r0.x - g.x, r0.y - g.y), ((7.0 * scale).round() as i32, (7.0 * scale).round() as i32));
        assert_eq!(r1.x - r0.x, (112.0 * scale).round() as i32);
        assert_eq!(r4.x, r0.x);
        assert!(r4.y > r0.y + side);
        // Every copy fits the box at the physical size, keeping its shape.
        for k in &keys {
            s.ui.set_thumbnail(s.grid, *k, &picture(index_of(*k))).unwrap();
        }
        for i in 0..3 {
            let img = s.ui.thumbnail_image(s.grid, key_of(i)).unwrap();
            let p = s.ui.image_pixels(img).unwrap();
            let got = (p.width() as i32, p.height() as i32);
            let pic = picture(i);
            let (w, h) = (pic.width() as i32, pic.height() as i32);
            let want = if w <= side && h <= side {
                (w, h) // fits as it is: never enlarged
            } else {
                let m = w.max(h);
                ((w * side + m / 2) / m, (h * side + m / 2) / m)
            };
            assert_eq!(got, want, "scale {scale} item {i}");
        }
    }
}

#[test]
fn only_what_shows_is_asked_for_and_drawn() {
    for n in [5_000usize, 1_000_000] {
        let mut s = thumb_scene(480, 320, 1.0, n);
        let keys = wanted(&mut s.ui);
        assert_eq!(keys.len(), 12);
        let calls = s.calls.load(Ordering::Relaxed);
        assert!(calls <= 16, "{calls} rows asked for");
        for &k in &keys {
            s.ui.set_thumbnail(s.grid, k, &picture(index_of(k))).unwrap();
        }
        let images = s.ui.draw_list().iter().filter(|c| matches!(c, DrawCmd::Image { .. })).count();
        assert_eq!(images, 12);
        assert_eq!(s.ui.thumbnail_count(s.grid), Some(12));
        assert_eq!(s.ui.owned_image_count(), 12);
        // To the end: only the last rows are asked for.
        s.ui.focus(s.grid).unwrap();
        press(&mut s.ui, BK_K_END, Mods::NONE);
        let keys = wanted(&mut s.ui);
        assert!(keys.contains(&key_of(n - 1)) && keys.len() <= 12, "{}", keys.len());
        assert!(s.calls.load(Ordering::Relaxed) <= 40);
        assert_eq!(s.ui.view_row_count(s.grid), Some(n));
    }
}

#[test]
fn keys_move_by_item_row_and_page() {
    let mut s = focused(480, 320, 50);
    let none = Mods::NONE;
    press(&mut s.ui, BK_K_RIGHT, none);
    assert_eq!(cursor(&mut s), 0);
    for (key, at) in [
        (BK_K_RIGHT, 1),
        (BK_K_DOWN, 5),
        (BK_K_DOWN, 9),
        (BK_K_LEFT, 8),
        (BK_K_UP, 4),
        (BK_K_UP, 0),
        (BK_K_UP, 0),
        (BK_K_LEFT, 0),
        (BK_K_PAGEDOWN, 8), // two whole rows show
        (BK_K_PAGEDOWN, 16),
        (BK_K_END, 49),
        (BK_K_RIGHT, 49),
        (BK_K_UP, 45),
        (BK_K_DOWN, 49),
        (BK_K_DOWN, 49),
        (BK_K_PAGEUP, 41),
        (BK_K_HOME, 0),
    ] {
        press(&mut s.ui, key, none);
        assert_eq!(cursor(&mut s), at, "after key {key}");
    }
    // Down from a row above a shorter last row goes to the last item.
    press(&mut s.ui, BK_K_END, none);
    press(&mut s.ui, BK_K_UP, none);
    press(&mut s.ui, BK_K_RIGHT, none);
    press(&mut s.ui, BK_K_RIGHT, none);
    assert_eq!(cursor(&mut s), 47);
    press(&mut s.ui, BK_K_DOWN, none);
    assert_eq!(cursor(&mut s), 49);
    // Selection: plain keys select one, Shift extends from the anchor, Ctrl moves only the cursor, Space toggles.
    press(&mut s.ui, BK_K_HOME, none);
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(0)]));
    press(&mut s.ui, BK_K_DOWN, Mods::SHIFT);
    press(&mut s.ui, BK_K_RIGHT, Mods::SHIFT);
    assert_eq!(s.ui.selection(s.grid), Some((0..=5).map(key_of).collect()));
    press(&mut s.ui, BK_K_RIGHT, Mods::CTRL);
    press(&mut s.ui, BK_K_RIGHT, Mods::CTRL);
    assert_eq!(cursor(&mut s), 7);
    press(&mut s.ui, BK_K_SPACE, none);
    assert!(s.ui.is_selected(s.grid, key_of(7)));
    assert_eq!(s.ui.selection(s.grid).unwrap().len(), 7);
    press(&mut s.ui, BK_K_A, Mods::CTRL);
    assert_eq!(s.ui.selection(s.grid).unwrap().len(), 50);
    let ev = events(&mut s.ui);
    assert!(ev.iter().all(|e| e.widget == s.grid));
    assert!(ev.iter().any(|e| e.kind == UiEventKind::Changed));
    press(&mut s.ui, BK_K_RETURN, none);
    assert!(events(&mut s.ui).iter().any(|e| e.kind == UiEventKind::Submitted));
    assert_eq!(cursor(&mut s), 7);
}

#[test]
fn keys_scroll_the_cursor_into_view_and_new_items_are_asked_for() {
    let mut s = focused(480, 320, 1000);
    s.ui.forget_thumbnail(s.grid, None).unwrap(); // asked for again
    answer(&mut s.ui, s.grid, |_| true);
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(12));
    for _ in 0..10 {
        press(&mut s.ui, BK_K_DOWN, Mods::NONE);
    }
    assert_eq!(cursor(&mut s), 36); // the first Down puts the cursor on the first item
    let keys = wanted(&mut s.ui);
    assert!(keys.contains(&key_of(36)));
    let r = s.ui.thumbnail_rect(s.grid, key_of(36)).unwrap();
    let g = s.ui.rect(s.grid).unwrap();
    assert!(r.y >= g.y && r.y + r.h <= g.y + g.h);
    let (_, off) = s.ui.scroll_offset(s.grid).unwrap();
    assert!(off > 0.0);
    // The copies of the first rows stay (under the budget) and are not asked for again on the way back.
    press(&mut s.ui, BK_K_HOME, Mods::NONE);
    assert_eq!(wanted(&mut s.ui), Vec::<u64>::new());
    assert!(s.ui.thumbnail_image(s.grid, key_of(0)).is_some());
}

#[test]
fn the_pointer_selects_one_toggles_and_ranges() {
    let mut s = focused(480, 320, 50);
    let at = |s: &ThumbScene, i: usize| centre(s.ui.thumbnail_rect(s.grid, key_of(i)).unwrap());
    let p = at(&s, 1);
    click(&mut s.ui, 1, p);
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(1)]));
    s.ui.set_modifiers(Mods::CTRL);
    let p = at(&s, 6);
    click(&mut s.ui, 1, p);
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(1), key_of(6)]));
    click(&mut s.ui, 1, p);
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(1)]));
    s.ui.set_modifiers(Mods::SHIFT);
    let p = at(&s, 4);
    click(&mut s.ui, 1, p);
    assert_eq!(s.ui.selection(s.grid), Some((4..=6).map(key_of).collect()));
    s.ui.set_modifiers(Mods::NONE);
    // The label is part of the item.
    let r = s.ui.thumbnail_rect(s.grid, key_of(3)).unwrap();
    click(&mut s.ui, 1, (r.x + r.w / 2, r.y + r.h + 10));
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(3)]));
    assert_eq!(s.ui.view_row_at_point(s.grid, r.x + 4, r.y + 4), Some(key_of(3)));
    // A double click (timed by step) submits.
    events(&mut s.ui);
    s.ui.step(0.1).unwrap();
    let p = at(&s, 2);
    click(&mut s.ui, 1, p);
    s.ui.step(0.1).unwrap();
    click(&mut s.ui, 1, p);
    assert!(events(&mut s.ui).iter().any(|e| e.kind == UiEventKind::Submitted));
    // The wheel scrolls.
    let g = s.ui.rect(s.grid).unwrap();
    s.ui.pointer_wheel(0.0, -3.0, g.x + 10, g.y + 10);
    s.ui.layout();
    assert!(s.ui.scroll_offset(s.grid).unwrap().1 > 0.0);
}

#[test]
fn thumbnails_come_late_and_are_asked_for_once_while_they_show() {
    let mut s = thumb_scene(480, 320, 1.0, 100);
    let keys = wanted(&mut s.ui);
    assert_eq!(keys.len(), 12);
    // Nothing is asked again while they show without an answer.
    s.ui.view_invalidate(s.grid).unwrap();
    assert_eq!(wanted(&mut s.ui), Vec::<u64>::new());
    // A late answer is drawn (no layout needed); the placeholder until then.
    let before = shot(&mut s.ui);
    s.ui.set_thumbnail(s.grid, key_of(1), &picture(1)).unwrap();
    let after = shot(&mut s.ui);
    let r = s.ui.thumbnail_rect(s.grid, key_of(1)).unwrap();
    let (cx, cy) = centre(r);
    assert_eq!(before.get(cx, cy), Some(Theme::default().placeholder));
    assert_ne!(after.get(cx, cy), before.get(cx, cy));
    // Items with an icon show it until then (item 0 and 9 have one).
    let r0 = s.ui.thumbnail_rect(s.grid, key_of(0)).unwrap();
    assert_eq!(after.get(r0.x + r0.w / 2, r0.y + r0.h / 2), Some(Color::new(240, 200, 60, 255)));
    // Scrolled away and back: the ones without a copy are asked for again, the one with a copy is not.
    s.ui.set_scroll_offset(s.grid, (0.0, 2000.0)).unwrap();
    let far = wanted(&mut s.ui);
    assert!(!far.is_empty() && far.iter().all(|k| !keys.contains(k)));
    s.ui.set_scroll_offset(s.grid, (0.0, 0.0)).unwrap();
    let back = wanted(&mut s.ui);
    assert_eq!(back.len(), 11);
    assert!(!back.contains(&key_of(1)));
    // Forgetting one asks for it again; forgetting all asks for every shown item.
    s.ui.forget_thumbnail(s.grid, Some(key_of(1))).unwrap();
    assert_eq!(s.ui.thumbnail_image(s.grid, key_of(1)), None);
    assert_eq!(wanted(&mut s.ui), vec![key_of(1)]);
    answer(&mut s.ui, s.grid, |_| true);
    answer(&mut s.ui, s.grid, |_| true);
    for i in 0..12 {
        s.ui.set_thumbnail(s.grid, key_of(i), &picture(i)).unwrap();
    }
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(12));
    s.ui.forget_thumbnail(s.grid, None).unwrap();
    assert_eq!((s.ui.thumbnail_count(s.grid), s.ui.thumbnail_bytes(s.grid)), (Some(0), Some(0)));
    assert_eq!(wanted(&mut s.ui).len(), 12);
    assert_eq!(s.ui.owned_image_count(), 0);
}

#[test]
fn a_new_scale_or_size_drops_the_copies_and_asks_again() {
    let mut s = thumb_scene(480, 320, 1.0, 100);
    answer(&mut s.ui, s.grid, |_| true);
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(12));
    s.ui.set_scale(2.0).unwrap();
    let again = wanted(&mut s.ui);
    assert!(!again.is_empty());
    for &k in &again {
        s.ui.set_thumbnail(s.grid, k, &picture(index_of(k))).unwrap();
    }
    let img = s.ui.thumbnail_image(s.grid, key_of(0)).unwrap();
    assert_eq!(s.ui.image_pixels(img).unwrap().width(), 160); // 192 px boxes: the picture fits as it is
    s.ui.set_scale(1.0).unwrap();
    s.ui.set_thumbnail_size(s.grid, 48.0).unwrap();
    assert_eq!(s.ui.thumbnail_size(s.grid), Some(48.0));
    let again = wanted(&mut s.ui);
    assert!(again.len() > 12);
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(0));
    s.ui.set_thumbnail(s.grid, key_of(0), &picture(0)).unwrap();
    let img = s.ui.thumbnail_image(s.grid, key_of(0)).unwrap();
    assert_eq!(s.ui.image_pixels(img).map(|p| (p.width(), p.height())), Some((48, 30)));
    assert_eq!(s.ui.grid_columns(s.grid), Some(7));
}

#[test]
fn the_budget_drops_the_least_recently_shown_and_keeps_what_shows() {
    let mut s = thumb_scene(480, 320, 1.0, 1000);
    answer(&mut s.ui, s.grid, |_| true);
    let shown_bytes = s.ui.thumbnail_bytes(s.grid).unwrap();
    assert_eq!(s.ui.thumbnail_budget(s.grid), Some(64 << 20));
    // Copies for items far away (fetched ahead) are kept while they fit.
    for i in 500..510 {
        s.ui.set_thumbnail(s.grid, key_of(i), &picture(i)).unwrap();
    }
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(22));
    // A budget of what shows plus a little: the far ones go, oldest first.
    let one = s.ui.image_pixels(s.ui.thumbnail_image(s.grid, key_of(509)).unwrap()).unwrap().as_bytes().len();
    s.ui.set_thumbnail_budget(s.grid, shown_bytes + 2 * one).unwrap();
    assert!(s.ui.thumbnail_bytes(s.grid).unwrap() <= shown_bytes + 2 * one);
    assert!(s.ui.thumbnail_image(s.grid, key_of(500)).is_none());
    assert!(s.ui.thumbnail_image(s.grid, key_of(509)).is_some());
    for i in 0..12 {
        assert!(s.ui.thumbnail_image(s.grid, key_of(i)).is_some());
    }
    // Budget 0: only what shows is kept, past the budget.
    s.ui.set_thumbnail_budget(s.grid, 0).unwrap();
    assert_eq!(s.ui.thumbnail_count(s.grid), Some(12));
    assert_eq!(s.ui.thumbnail_bytes(s.grid), Some(shown_bytes));
    s.ui.set_thumbnail(s.grid, key_of(700), &picture(700)).unwrap();
    assert_eq!(s.ui.thumbnail_image(s.grid, key_of(700)), None);
    // Scrolled on: the old rows' copies go, the new ones are asked for.
    s.ui.set_scroll_offset(s.grid, (0.0, 135.0 * 3.0)).unwrap();
    answer(&mut s.ui, s.grid, |_| true);
    assert!(s.ui.thumbnail_image(s.grid, key_of(0)).is_none());
    assert!(s.ui.thumbnail_image(s.grid, key_of(12)).is_some());
    assert_eq!(s.ui.owned_image_count(), s.ui.thumbnail_count(s.grid).unwrap());
    // A middling budget keeps the most recently shown rows.
    s.ui.set_thumbnail_budget(s.grid, 64 << 20).unwrap();
    for row in 4..20 {
        s.ui.set_scroll_offset(s.grid, (0.0, 135.0 * row as f32)).unwrap();
        answer(&mut s.ui, s.grid, |_| true);
    }
    let all = s.ui.thumbnail_bytes(s.grid).unwrap();
    s.ui.set_thumbnail_budget(s.grid, all / 2).unwrap();
    assert!(s.ui.thumbnail_bytes(s.grid).unwrap() <= all / 2);
    assert!(s.ui.thumbnail_image(s.grid, key_of(4 * 19 + 1)).is_some());
    assert!(s.ui.thumbnail_image(s.grid, key_of(12)).is_none());
    // Removing the grid frees every copy.
    s.ui.remove(s.grid).unwrap();
    assert_eq!(s.ui.owned_image_count(), 0);
}

#[test]
fn copies_are_area_averages() {
    let mut s = thumb_scene(480, 320, 1.0, 10);
    // A 4 x 2 picture of two colours in 2 x 2 blocks, shrunk into a 16-px box... it fits, so it is kept as it is.
    let mut p = Surface::new(4, 2);
    p.fill(Color::new(10, 20, 30, 255));
    s.ui.set_thumbnail(s.grid, 5, &p).unwrap();
    let img = s.ui.thumbnail_image(s.grid, 5).unwrap();
    assert_eq!(s.ui.image_pixels(img).unwrap().as_bytes(), p.as_bytes());
    // 192 x 96 halves: 96 x 48, each pixel the average of 2 x 2 (premultiplied: a clear pixel adds no colour).
    let mut big = Surface::new(192, 96);
    for y in 0..96 {
        for x in 0..192 {
            let c = match (x % 2, y % 2) {
                (0, 0) => Color::new(200, 0, 0, 255),
                (1, 0) => Color::new(0, 100, 0, 255),
                (0, 1) => Color::new(0, 0, 0, 0),
                _ => Color::new(0, 0, 255, 255),
            };
            big.set(x, y, c);
        }
    }
    s.ui.set_thumbnail(s.grid, 6, &big).unwrap();
    let out = s.ui.image_pixels(s.ui.thumbnail_image(s.grid, 6).unwrap()).unwrap();
    assert_eq!((out.width(), out.height()), (96, 48));
    // Colour sums (premultiplied, alpha 255 each): r 200, g 100, b 255 over 3 opaque pixels; alpha 765 / 4.
    assert_eq!(out.get(10, 10), Some(Color::new(67, 33, 85, 191)));
}

#[test]
fn context_menus_move_the_cursor_first() {
    let mut s = focused(480, 320, 50);
    let menu = s.ui.add_menu(s.ui.root(), "Item").unwrap();
    s.ui.add_menu_item(menu, "Open", None).unwrap();
    s.ui.set_context_menu(s.grid, Some(menu)).unwrap();
    let p = centre(s.ui.thumbnail_rect(s.grid, key_of(5)).unwrap());
    s.ui.pointer_button(3, true, p.0, p.1);
    assert_eq!(s.ui.open_menus(), vec![menu]);
    assert_eq!(s.ui.menu_target(menu), Some(s.grid));
    assert_eq!(s.ui.view_cursor(s.grid), Some(key_of(5)));
    assert_eq!(s.ui.selection(s.grid), Some(vec![key_of(5)]));
    assert!(events(&mut s.ui).iter().any(|e| e.kind == UiEventKind::Changed && e.widget == s.grid));
    s.ui.pointer_button(3, false, p.0, p.1);
    s.ui.close_menus();
    // On an item already selected, the selection stays and only the cursor moves.
    s.ui.set_selection(s.grid, &[key_of(2), key_of(3), key_of(6)]).unwrap();
    let p = centre(s.ui.thumbnail_rect(s.grid, key_of(6)).unwrap());
    s.ui.pointer_button(3, true, p.0, p.1);
    s.ui.pointer_button(3, false, p.0, p.1);
    assert_eq!(s.ui.view_cursor(s.grid), Some(key_of(6)));
    assert_eq!(s.ui.selection(s.grid).unwrap().len(), 3);
    s.ui.close_menus();
    // The Menu key opens it at the cursor's item.
    press(&mut s.ui, BK_K_RIGHT, Mods::NONE);
    press(&mut s.ui, BK_K_MENU, Mods::NONE);
    let item = s.ui.thumbnail_rect(s.grid, key_of(7)).unwrap();
    let r = s.ui.menu_popup_rect(menu).unwrap();
    assert!(r.x >= item.x - 8 && r.x <= item.x + 8, "{r:?} {item:?}");
    assert!(r.y > item.y + item.h);
    s.ui.close_menus();
    // A list moves its cursor too.
    let list = s.ui.add_list(s.ui.root()).unwrap();
    s.ui.set_size(list, Size::Fixed(100.0), Size::Fixed(100.0)).unwrap();
    s.ui.set_view_source(list, Box::new(scene::Items { n: 20, calls: Default::default(), icon: None })).unwrap();
    s.ui.set_context_menu(list, Some(menu)).unwrap();
    s.ui.layout();
    let r = s.ui.rect(list).unwrap();
    let row = s.ui.view_row_at_point(list, r.x + 10, r.y + 45);
    assert!(row.is_some_and(|k| k != key_of(0)));
    s.ui.pointer_button(3, true, r.x + 10, r.y + 45);
    assert_eq!(s.ui.open_menus(), vec![menu]);
    assert_eq!(s.ui.view_cursor(list), row);
    assert_eq!(s.ui.selection(list), row.map(|k| vec![k]));
}

#[test]
fn hostile_values_fail_cleanly() {
    let mut s = thumb_scene(480, 320, 1.0, 100);
    let g = s.grid;
    assert!(matches!(s.ui.set_thumbnail(g, 1, &Surface::new(0, 0)), Err(UiError::InvalidValue(_))));
    assert!(matches!(s.ui.set_thumbnail(g, 1, &Surface::new(0, 5)), Err(UiError::InvalidValue(_))));
    for bad in [f32::NAN, f32::INFINITY, 0.0, 15.9, 1024.5, -96.0] {
        assert!(s.ui.set_thumbnail_size(g, bad).is_err(), "{bad}");
    }
    let label = s.ui.add_label(s.ui.root(), "x").unwrap();
    let list = s.ui.add_list(s.ui.root()).unwrap();
    for w in [label, list] {
        assert_eq!(s.ui.set_thumbnail(w, 1, &picture(0)), Err(UiError::WrongKind));
        assert_eq!(s.ui.set_thumbnail_size(w, 50.0), Err(UiError::WrongKind));
        assert_eq!(s.ui.forget_thumbnail(w, None), Err(UiError::WrongKind));
        assert_eq!(s.ui.set_thumbnail_budget(w, 5), Err(UiError::WrongKind));
        assert_eq!(s.ui.thumbnail_bytes(w), None);
        assert_eq!(s.ui.grid_columns(w), None);
    }
    s.ui.remove(label).unwrap();
    // Long thin pictures, keys not in the grid, u64::MAX: all fine.
    s.ui.set_thumbnail(g, u64::MAX, &Surface::new(1, 20_000)).unwrap();
    let p = s.ui.image_pixels(s.ui.thumbnail_image(g, u64::MAX).unwrap()).unwrap();
    assert_eq!((p.width(), p.height()), (1, 96));
    s.ui.set_thumbnail(g, 0, &Surface::new(30_000, 1)).unwrap();
    s.ui.set_thumbnail_budget(g, usize::MAX).unwrap();
    // A label of thousands of characters is cut; a box too small for "..." shows no label.
    s.ui.set_view_source(g, Box::new(Long)).unwrap();
    let cmds = s.ui.draw_list().to_vec();
    let texts: Vec<&String> =
        cmds.iter().filter_map(|c| if let DrawCmd::Text { text, .. } = c { Some(text) } else { None }).collect();
    assert!(!texts.is_empty() && texts.iter().all(|t| t.ends_with("...") && t.len() < 40), "{texts:?}");
    s.ui.set_selection_mode(g, SelectionMode::None).unwrap();
    press(&mut s.ui, BK_K_A, Mods::CTRL);
    assert_eq!(s.ui.selection(g), Some(vec![]));
    // A tiny grid and scale changes do not panic.
    s.ui.set_size(g, Size::Fixed(1.0), Size::Fixed(1.0)).unwrap();
    for sc in [0.25f32, 16.0, 1.0] {
        s.ui.set_scale(sc).unwrap();
        s.ui.draw_list();
    }
}

struct Long;
impl brightkiln::ui::RowSource for Long {
    fn count(&mut self, _: Option<u64>) -> usize {
        3
    }
    fn row(&mut self, _: Option<u64>, index: usize, row: &mut brightkiln::ui::ViewRow) {
        row.cell(&"Wide name ".repeat(500 + index));
    }
}

#[test]
fn the_thumbnail_style_through_the_theme_text() {
    let t = Theme::default();
    let text = t.to_text();
    assert!(text.contains("\nthumbnail.padding = 6\n"));
    assert!(text.contains("\nplaceholder = 44 48 68\n"));
    assert!(text.contains("\nthumbnail_gap = 4\n"));
    assert_eq!(Theme::from_text(&text), Ok(t));
    assert!(Theme::from_text("brightkiln theme 1\nthumbnail_gap = -1\n").is_err());
}

// ---- goldens ----

fn custom_theme() -> Theme {
    Theme::from_text(
        "brightkiln theme 1\n\
         view.normal.background = 238 234 224\n\
         thumbnail.normal.text = 40 36 30\n\
         thumbnail.hovered.background = 220 210 190\n\
         thumbnail.hovered.text = 40 36 30\n\
         thumbnail.pressed.background = 160 120 60\n\
         thumbnail.pressed.border = 90 60 20\n\
         thumbnail.normal.border = 90 60 20\n\
         thumbnail.border_width = 2\n\
         thumbnail.padding = 10\n\
         thumbnail.text_px = 12\n\
         placeholder = 200 190 170\n\
         thumbnail_gap = 0\n",
    )
    .unwrap()
}

/// 30 items, most with thumbnails (two left as placeholders, one icon), three selected, the cursor on one, the
/// pointer over another, scrolled down a little.
fn golden_shot(scale: f32, theme: Option<&Theme>) -> Surface {
    let (w, h) = ((420.0 * scale) as u32, (300.0 * scale) as u32);
    let mut s = thumb_scene(w, h, scale, 30);
    if let Some(t) = theme {
        s.ui.set_theme(*t).unwrap();
    }
    s.ui.set_thumbnail_size(s.grid, 72.0).unwrap();
    s.ui.focus(s.grid).unwrap();
    s.ui.set_scroll_offset(s.grid, (0.0, 30.0)).unwrap();
    answer(&mut s.ui, s.grid, |i| i != 6 && i != 9 && i != 13);
    s.ui.set_selection(s.grid, &[key_of(2), key_of(3), key_of(7)]).unwrap();
    s.ui.set_view_cursor(s.grid, key_of(7)).unwrap();
    s.ui.layout();
    let hover = centre(s.ui.thumbnail_rect(s.grid, key_of(5)).unwrap());
    s.ui.pointer_moved(hover.0, hover.1);
    shot(&mut s.ui)
}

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
fn golden_thumbs() {
    let custom = custom_theme();
    for (scale, tag) in [(1.0f32, "1"), (1.5, "1_5"), (2.0, "2")] {
        compare_golden(&format!("ui_thumbs_{tag}"), &golden_shot(scale, None));
        compare_golden(&format!("ui_thumbs_custom_{tag}"), &golden_shot(scale, Some(&custom)));
    }
}

#[test]
fn a_hidden_grid_drops_its_copies_on_a_new_scale_or_size() {
    // 0.36 2x (found by ui_events): a grid that is not laid out kept copies made for a larger side.
    let mut s = thumb_scene(480, 320, 1.0, 100);
    let keys = wanted(&mut s.ui);
    let big = Surface::new(400, 40);
    s.ui.set_thumbnail(s.grid, keys[0], &big).unwrap();
    assert!(s.ui.thumbnail_image(s.grid, keys[0]).is_some());
    s.ui.set_visible(s.grid, false).unwrap();
    s.ui.layout();
    s.ui.set_scale(0.25).unwrap();
    s.ui.layout();
    assert_eq!(s.ui.thumbnail_image(s.grid, keys[0]), None, "dropped on a new scale");
    s.ui.set_thumbnail(s.grid, keys[0], &big).unwrap();
    let side = |ui: &Ui, g| ((ui.thumbnail_size(g).unwrap() * ui.scale()).round() as u32).max(1);
    let p = s.ui.image_pixels(s.ui.thumbnail_image(s.grid, keys[0]).unwrap()).unwrap();
    assert!(p.width() <= side(&s.ui, s.grid));
    s.ui.set_thumbnail_size(s.grid, 16.0).unwrap();
    assert_eq!(s.ui.thumbnail_image(s.grid, keys[0]), None, "dropped on a new size");
}
