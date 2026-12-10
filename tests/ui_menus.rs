//! Menu bars, menus, context menus and commands (0.34): layout and the golden images at scales 1, 1.5 and 2 in
//! the default theme and a custom one, mouse and keyboard sequences, commands' check marks and radio groups, and
//! hostile values. Regenerate the images with `BRIGHTKILN_UPDATE_GOLDEN=1`.
#[path = "support/ui_menu_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::imageio;
use brightkiln::keys::*;
use brightkiln::ui::{
    CommandCheck, CommandId, Platform, Theme, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind,
};
use brightkiln::{Rect, Surface};
use scene::{menu_scene, shot};
use std::path::PathBuf;

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn click(ui: &mut Ui, (x, y): (i32, i32)) {
    ui.pointer_moved(x, y);
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn inside(r: Rect, (w, h): (u32, u32)) -> bool {
    r.x >= 0 && r.y >= 0 && r.x + r.w <= w as i32 && r.y + r.h <= h as i32
}

fn open_title(ui: &mut Ui, menu: WidgetId) {
    ui.layout();
    let r = ui.menu_title_rect(menu).unwrap();
    click(ui, centre(r));
    assert_eq!(ui.open_menus(), vec![menu]);
}

#[test]
fn bar_titles_sit_side_by_side_at_every_scale() {
    for scale in [1.0f32, 1.5, 2.0] {
        let mut m = menu_scene(600, 400, scale);
        m.ui.layout();
        let bar = m.ui.rect(m.bar).unwrap();
        assert_eq!((bar.x, bar.y, bar.w), (0, 0, 600));
        let rs: Vec<Rect> = [m.file, m.edit, m.view].iter().map(|&w| m.ui.menu_title_rect(w).unwrap()).collect();
        for (a, b) in rs.iter().zip(&rs[1..]) {
            assert_eq!(a.x + a.w, b.x, "titles share edges at scale {scale}");
            assert_eq!(a.y, b.y);
        }
        // Each title: its text plus the item style's padding (8 + 8 logical), inside the bar's padding (4).
        assert_eq!(rs[0].x, (4.0 * scale).round() as i32);
        assert!(rs.iter().all(|r| r.y >= bar.y && r.y + r.h <= bar.y + bar.h));
        // The menus are never laid out in the bar or the column: the viewport starts right under the bar.
        let canvas = m.ui.rect(m.canvas).unwrap();
        assert_eq!(canvas.y, bar.y + bar.h);
        assert!(m.ui.rect(m.file).is_none() && m.ui.rect(m.context).is_none());
    }
}

#[test]
fn a_menu_opens_under_its_title_and_rows_stack() {
    for scale in [1.0f32, 1.5, 2.0] {
        let mut m = menu_scene(600, 400, scale);
        open_title(&mut m.ui, m.file);
        let title = m.ui.menu_title_rect(m.file).unwrap();
        let pop = m.ui.menu_popup_rect(m.file).unwrap();
        assert_eq!((pop.x, pop.y), (title.x, title.y + title.h));
        let rows: Vec<Rect> =
            m.ui.children(m.file).unwrap().to_vec().iter().map(|&r| m.ui.menu_row_rect(r).unwrap()).collect();
        for (a, b) in rows.iter().zip(&rows[1..]) {
            assert_eq!(a.y + a.h, b.y, "rows touch at scale {scale}");
            assert_eq!((a.x, a.w), (b.x, b.w));
        }
        // The separator is half as tall as the item text.
        assert!(rows[3].h < rows[0].h);
        let pad = (4.0 * scale).round() as i32;
        assert_eq!(rows[0].y, pop.y + pad);
    }
}

#[test]
fn menus_stay_inside_the_window() {
    let mut m = menu_scene(300, 200, 1.0);
    let ui = &mut m.ui;
    ui.layout();
    // A right click near the bottom-right corner: the menu flips up and left.
    ui.pointer_button(3, true, 290, 190);
    ui.pointer_button(3, false, 290, 190);
    assert_eq!(ui.open_menus(), vec![m.context]);
    assert_eq!(ui.menu_target(m.context), Some(m.canvas));
    let r = ui.menu_popup_rect(m.context).unwrap();
    assert!(inside(r, (300, 200)), "{r:?}");
    assert_eq!((r.x + r.w, r.y + r.h), (290, 190));
    ui.close_menus();
    // A submenu with no room on either side stays inside, over its parent.
    let mut m = menu_scene(260, 300, 1.5);
    open_title(&mut m.ui, m.view);
    let zoom_row = m.ui.menu_row_rect(m.zoom).unwrap();
    m.ui.pointer_moved(zoom_row.x + 4, zoom_row.y + 4);
    assert_eq!(m.ui.open_menus(), vec![m.view, m.zoom]);
    let sub = m.ui.menu_popup_rect(m.zoom).unwrap();
    assert!(inside(sub, (260, 300)), "{sub:?}");
    // With room, a submenu sits right of its parent, level with its row.
    let mut m = menu_scene(800, 400, 1.0);
    open_title(&mut m.ui, m.view);
    let zoom_row = m.ui.menu_row_rect(m.zoom).unwrap();
    m.ui.pointer_moved(zoom_row.x + 4, zoom_row.y + 4);
    let parent = m.ui.menu_popup_rect(m.view).unwrap();
    let sub = m.ui.menu_popup_rect(m.zoom).unwrap();
    assert_eq!(sub.x, parent.x + parent.w);
    assert_eq!(sub.y, zoom_row.y - 4);
}

#[test]
fn an_open_menu_moves_in_when_the_viewport_shrinks_or_the_scale_grows() {
    // Found by fuzzing ui_events: a context menu opened far right at scale 0.25 was flipped left of its point,
    // outside the viewport, once the scale went back to 1.
    let mut m = menu_scene(276, 168, 0.25);
    m.ui.layout();
    m.ui.pointer_button(3, true, 142, 114);
    assert_eq!(m.ui.open_menus(), vec![m.context]);
    // And (also found by fuzzing) a bar's menu whose bar is taller than the viewport at scale 16.
    for (scale, w, h) in [(1.0f32, 276u32, 168u32), (2.0, 276, 168), (1.0, 120, 60), (1.5, 2000, 900), (16.0, 612, 14)]
    {
        m.ui.set_scale(scale).unwrap();
        m.ui.set_viewport(w, h);
        m.ui.layout();
        let r = m.ui.menu_popup_rect(m.context).unwrap();
        assert!(inside(r, (w, h)), "{r:?} in {w}x{h} at {scale}");
    }
    let mut m = menu_scene(612, 14, 1.0);
    m.ui.key(BK_K_V, true, Mods::ALT);
    assert_eq!(m.ui.open_menus(), vec![m.view]);
    m.ui.set_scale(16.0).unwrap();
    m.ui.layout();
    let r = m.ui.menu_popup_rect(m.view).unwrap();
    assert!(inside(r, (612, 14)), "{r:?}");
}

#[test]
fn clicking_an_item_runs_its_command_and_closes() {
    let mut m = menu_scene(600, 400, 1.0);
    open_title(&mut m.ui, m.file);
    assert_eq!(events(&mut m.ui), vec![UiEvent { widget: m.file, kind: UiEventKind::MenuOpened }]);
    let save_item = m.ui.children(m.file).unwrap()[2];
    let r = m.ui.menu_row_rect(save_item).unwrap();
    m.ui.pointer_moved(r.x + 5, r.y + 5);
    assert_eq!(m.ui.menu_highlight(), Some(save_item));
    assert!(m.ui.pointer_button(1, true, r.x + 5, r.y + 5));
    assert!(m.ui.pointer_button(1, false, r.x + 5, r.y + 5));
    assert!(m.ui.open_menus().is_empty());
    assert_eq!(
        events(&mut m.ui),
        vec![
            UiEvent { widget: m.file, kind: UiEventKind::MenuClosed },
            UiEvent { widget: save_item, kind: UiEventKind::Command { command: m.save } },
        ]
    );
    assert_eq!(m.ui.menu_item_command(save_item), Some(m.save));
}

#[test]
fn a_press_outside_closes_and_is_taken() {
    let mut m = menu_scene(600, 400, 1.0);
    let b = m.ui.add_button(m.ui.root(), "Behind").unwrap();
    m.ui.set_anchor(b, brightkiln::ui::Anchor::BottomRight, (0.0, 0.0)).unwrap();
    open_title(&mut m.ui, m.file);
    m.ui.layout();
    let br = centre(m.ui.rect(b).unwrap());
    assert!(m.ui.pointer_button(1, true, br.0, br.1));
    assert!(m.ui.pointer_button(1, false, br.0, br.1));
    assert!(m.ui.open_menus().is_empty());
    assert!(!m.ui.clicked(b), "the press closed the menu and went no further");
    events(&mut m.ui);
    click(&mut m.ui, br);
    assert!(m.ui.clicked(b));
}

#[test]
fn dragging_from_the_bar_chooses_on_release() {
    let mut m = menu_scene(600, 400, 1.0);
    m.ui.layout();
    let t = centre(m.ui.menu_title_rect(m.view).unwrap());
    m.ui.pointer_moved(t.0, t.1);
    m.ui.pointer_button(1, true, t.0, t.1);
    let grid_item = m.ui.children(m.view).unwrap()[0];
    let r = centre(m.ui.menu_row_rect(grid_item).unwrap());
    m.ui.pointer_moved(r.0, r.1);
    m.ui.pointer_button(1, false, r.0, r.1);
    assert!(m.ui.open_menus().is_empty());
    assert_eq!(m.ui.command_checked(m.grid), Ok(false), "the checkable command flipped");
    let ev = events(&mut m.ui);
    assert_eq!(ev.last(), Some(&UiEvent { widget: grid_item, kind: UiEventKind::Command { command: m.grid } }));
}

#[test]
fn sliding_along_the_bar_switches_menus_and_a_second_press_closes() {
    let mut m = menu_scene(600, 400, 1.0);
    open_title(&mut m.ui, m.file);
    let e = centre(m.ui.menu_title_rect(m.edit).unwrap());
    m.ui.pointer_moved(e.0, e.1);
    assert_eq!(m.ui.open_menus(), vec![m.edit]);
    m.ui.pointer_button(1, true, e.0, e.1);
    m.ui.pointer_button(1, false, e.0, e.1);
    assert!(m.ui.open_menus().is_empty());
}

#[test]
fn a_right_release_does_not_choose_and_context_menus_open_on_their_widget() {
    let mut m = menu_scene(600, 400, 1.0);
    m.ui.layout();
    let c = m.ui.rect(m.canvas).unwrap();
    let (x, y) = (c.x + 20, c.y + 20);
    assert!(m.ui.pointer_button(3, true, x, y));
    assert!(m.ui.pointer_button(3, false, x, y));
    assert_eq!(m.ui.open_menus(), vec![m.context]);
    let r = m.ui.menu_popup_rect(m.context).unwrap();
    assert_eq!((r.x, r.y), (x, y));
    // The menu's corner is under the pointer, yet the right release chose nothing.
    assert!(events(&mut m.ui).iter().all(|e| !matches!(e.kind, UiEventKind::Command { .. })));
    // A right click on the bar (no context menu there or above) is not the menus'.
    m.ui.close_menus();
    let t = centre(m.ui.rect(m.bar).unwrap());
    m.ui.pointer_button(3, true, t.0 + 250, t.1);
    assert!(m.ui.open_menus().is_empty());
}

#[test]
fn keyboard_reaches_the_bar_moves_and_chooses() {
    let mut m = menu_scene(600, 400, 1.0);
    let ui = &mut m.ui;
    let b = ui.add_button(ui.root(), "Focus me").unwrap();
    ui.focus(b).unwrap();
    // F10 reaches the bar: no menu open yet, the first title highlighted, the keyboard held.
    assert!(ui.key(BK_K_F10, true, Mods::NONE));
    assert!(ui.menus_active() && ui.open_menus().is_empty());
    assert!(ui.key(BK_K_RIGHT, true, Mods::NONE));
    assert!(ui.key(BK_K_DOWN, true, Mods::NONE));
    assert_eq!(ui.open_menus(), vec![m.edit]);
    let undo_item = ui.children(m.edit).unwrap()[0];
    assert_eq!(ui.menu_highlight(), Some(undo_item));
    // Redo's command is disabled: Down skips it and wraps to Undo.
    ui.key(BK_K_DOWN, true, Mods::NONE);
    assert_eq!(ui.menu_highlight(), Some(undo_item));
    // Right to View, Down to its submenu row, Right opens it, Enter on Fit... then Actual by its mnemonic.
    ui.key(BK_K_RIGHT, true, Mods::NONE);
    assert_eq!(ui.open_menus(), vec![m.view]);
    ui.key(BK_K_DOWN, true, Mods::NONE);
    assert_eq!(ui.menu_highlight(), Some(m.zoom));
    ui.key(BK_K_RIGHT, true, Mods::NONE);
    assert_eq!(ui.open_menus(), vec![m.view, m.zoom]);
    // Left closes the submenu, Right opens it again.
    ui.key(BK_K_LEFT, true, Mods::NONE);
    assert_eq!(ui.open_menus(), vec![m.view]);
    ui.key(BK_K_RIGHT, true, Mods::NONE);
    events(ui);
    ui.key(BK_K_A, true, Mods::NONE);
    assert!(ui.open_menus().is_empty());
    assert_eq!(ui.command_checked(m.actual), Ok(true));
    assert_eq!(ui.command_checked(m.fit), Ok(false), "the radio group's other one unchecked");
    assert_eq!(ui.focused(), Some(b), "the focus came back");
    assert!(!ui.menus_active());
    let ev = events(ui);
    assert_eq!(ev[0], UiEvent { widget: m.zoom, kind: UiEventKind::MenuClosed });
    assert_eq!(ev[1], UiEvent { widget: m.view, kind: UiEventKind::MenuClosed });
    assert!(matches!(ev[2].kind, UiEventKind::Command { command } if command == m.actual));
}

#[test]
fn escape_closes_one_level_at_a_time() {
    let mut m = menu_scene(600, 400, 1.0);
    let ui = &mut m.ui;
    ui.key(BK_K_V, true, Mods::ALT);
    assert_eq!(ui.open_menus(), vec![m.view]);
    ui.key(BK_K_Z, true, Mods::NONE); // the submenu's mnemonic opens it
    assert_eq!(ui.open_menus(), vec![m.view, m.zoom]);
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    assert_eq!(ui.open_menus(), vec![m.view]);
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    assert!(ui.open_menus().is_empty() && ui.menus_active(), "back to the bar's highlighted title");
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    assert!(!ui.menus_active());
    // Escape went no further: no Back event.
    assert!(events(ui).iter().all(|e| e.kind != UiEventKind::Back));
}

#[test]
fn alt_taps_reach_the_bar_but_not_on_a_mac() {
    let mut m = menu_scene(600, 400, 1.0);
    let ui = &mut m.ui;
    assert!(!ui.key(BK_K_LALT, true, Mods::ALT));
    assert!(ui.key(BK_K_LALT, false, Mods::NONE));
    assert!(ui.menus_active());
    ui.key(BK_K_LALT, true, Mods::ALT);
    ui.key(BK_K_LALT, false, Mods::NONE);
    assert!(!ui.menus_active());
    // Alt with another key between is no tap.
    ui.key(BK_K_LALT, true, Mods::ALT);
    ui.key(BK_K_Q, true, Mods::ALT);
    ui.key(BK_K_LALT, false, Mods::NONE);
    assert!(!ui.menus_active());
    ui.set_platform(Platform::Mac);
    ui.key(BK_K_LALT, true, Mods::ALT);
    ui.key(BK_K_LALT, false, Mods::NONE);
    assert!(!ui.menus_active());
    assert!(!ui.key(BK_K_F, true, Mods::ALT), "no Alt mnemonics on a Mac");
    assert!(ui.key(BK_K_F2, true, Mods::CTRL));
    assert!(ui.menus_active());
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(ui.open_menus(), vec![m.file]);
}

#[test]
fn the_menu_key_and_shift_f10_open_the_focused_widgets_context_menu() {
    let mut m = menu_scene(600, 400, 1.0);
    let ui = &mut m.ui;
    ui.focus(m.canvas).unwrap();
    assert!(ui.key(BK_K_MENU, true, Mods::NONE));
    assert_eq!(ui.open_menus(), vec![m.context]);
    assert_eq!(ui.menu_target(m.context), Some(m.canvas));
    let undo_item = ui.children(m.context).unwrap()[0];
    assert_eq!(ui.menu_highlight(), Some(undo_item), "opened from keys: its first row highlighted");
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    assert!(ui.open_menus().is_empty() && !ui.menus_active());
    assert_eq!(ui.focused(), Some(m.canvas));
    assert!(ui.key(BK_K_F10, true, Mods::SHIFT));
    assert_eq!(ui.open_menus(), vec![m.context]);
    ui.close_menus();
    ui.clear_focus();
    assert!(!ui.key(BK_K_MENU, true, Mods::NONE), "nothing focused and no menu on the root");
}

#[test]
fn keys_and_typing_while_a_menu_is_open_go_nowhere_else() {
    let mut m = menu_scene(600, 400, 1.0);
    let ui = &mut m.ui;
    let input = ui.add_text_input(ui.root(), "").unwrap();
    ui.focus(input).unwrap();
    ui.key(BK_K_F, true, Mods::ALT);
    assert_eq!(ui.open_menus(), vec![m.file]);
    assert!(ui.key(BK_K_X, true, Mods::NONE));
    assert!(ui.type_text("x"));
    assert!(ui.key(BK_K_S, true, Mods::CTRL), "a shortcut does not fire while a menu is open");
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    assert_eq!(ui.text(input), Some(""));
    assert_eq!(ui.focused(), Some(input));
    assert!(events(ui).iter().all(|e| !matches!(e.kind, UiEventKind::Command { .. })));
}

#[test]
fn disabled_items_and_commands_cannot_be_chosen() {
    let mut m = menu_scene(600, 400, 1.0);
    open_title(&mut m.ui, m.edit);
    let redo_item = m.ui.children(m.edit).unwrap()[1];
    let r = centre(m.ui.menu_row_rect(redo_item).unwrap());
    click(&mut m.ui, r);
    assert_eq!(m.ui.open_menus(), vec![m.edit], "a click on a disabled row does nothing");
    m.ui.set_command_enabled(m.redo, true).unwrap();
    click(&mut m.ui, r);
    assert!(m.ui.open_menus().is_empty());
    // A disabled submenu row does not open.
    m.ui.set_enabled(m.zoom, false).unwrap();
    open_title(&mut m.ui, m.view);
    let z = centre(m.ui.menu_row_rect(m.zoom).unwrap());
    m.ui.pointer_moved(z.0, z.1);
    assert_eq!(m.ui.open_menus(), vec![m.view]);
}

#[test]
fn commands_flip_and_radio_groups_hold_one() {
    let mut ui = Ui::new(100, 100);
    let a = ui.add_command(Some("a")).unwrap();
    let b = ui.add_command(Some("b")).unwrap();
    let c = ui.add_command(None).unwrap();
    assert_eq!((a, b, c), (CommandId(1), CommandId(2), CommandId(3)));
    assert_eq!(ui.command("b"), Some(b));
    assert_eq!(ui.command_name(c), None);
    assert_eq!(ui.command_count(), 3);
    assert!(ui.add_command(Some("a")).is_err(), "names are unique");
    assert!(ui.add_command(Some("has space")).is_err());
    assert!(ui.add_command(Some("")).is_err());
    assert!(ui.add_command(Some(&"x".repeat(65))).is_err());
    assert!(ui.set_command_checked(a, true).is_err(), "not checkable");
    ui.set_command_check(a, CommandCheck::Radio(7)).unwrap();
    ui.set_command_check(b, CommandCheck::Radio(7)).unwrap();
    ui.set_command_check(c, CommandCheck::Radio(8)).unwrap();
    ui.set_command_checked(a, true).unwrap();
    ui.set_command_checked(c, true).unwrap();
    ui.set_command_checked(b, true).unwrap();
    assert_eq!((ui.command_checked(a), ui.command_checked(b), ui.command_checked(c)), (Ok(false), Ok(true), Ok(true)));
    assert!(ui.command_enabled(CommandId(0)).is_err());
    assert!(ui.command_enabled(CommandId(4)).is_err());
    assert_eq!(ui.command_check(b), Ok(CommandCheck::Radio(7)));
}

#[test]
fn menus_refuse_what_they_cannot_hold() {
    let mut ui = Ui::new(300, 200);
    let root = ui.root();
    let bar = ui.add_menu_bar(root).unwrap();
    assert_eq!(ui.add_button(bar, "x"), Err(UiError::NotAContainer));
    let m = ui.add_menu(bar, "M").unwrap();
    assert_eq!(ui.kind(m), Some(WidgetKind::Menu));
    assert_eq!(ui.add_button(m, "x"), Err(UiError::NotAContainer));
    let label = ui.add_label(root, "l").unwrap();
    assert_eq!(ui.add_menu(label, "x"), Err(UiError::NotAContainer));
    let tabs = ui.add_tabs(root).unwrap();
    assert_eq!(ui.add_menu(tabs, "x"), Err(UiError::NotAContainer));
    assert_eq!(ui.add_menu_item(bar, "x", None), Err(UiError::WrongKind));
    assert_eq!(ui.add_menu_separator(label), Err(UiError::WrongKind));
    assert_eq!(ui.set_context_menu(label, Some(bar)), Err(UiError::WrongKind));
    assert!(ui.add_menu_item(m, "x", Some(CommandId(99))).is_err());
    assert_eq!(ui.open_menu(label, 0, 0), Err(UiError::WrongKind));
    assert_eq!(ui.set_menu_icon(label, None), Err(UiError::WrongKind));
    // Submenus nest at most 32 deep.
    let mut deepest = m;
    for _ in 0..31 {
        deepest = ui.add_menu(deepest, "deeper").unwrap();
    }
    assert!(ui.add_menu(deepest, "too deep").is_err());
    // Text and enabled work on items as on any widget.
    let it = ui.add_menu_item(m, "&Go", None).unwrap();
    assert_eq!(ui.text(it), Some("&Go"));
    ui.set_text(it, "&Stop").unwrap();
    assert_eq!(ui.text(it), Some("&Stop"));
    assert_eq!(ui.text(m), Some("M"));
    assert_eq!(ui.kind(it), Some(WidgetKind::MenuItem));
}

#[test]
fn removing_an_open_menu_or_its_parent_closes_it() {
    let mut m = menu_scene(600, 400, 1.0);
    m.ui.key(BK_K_V, true, Mods::ALT);
    m.ui.key(BK_K_Z, true, Mods::NONE);
    assert_eq!(m.ui.open_menus(), vec![m.view, m.zoom]);
    m.ui.remove(m.zoom).unwrap();
    assert_eq!(m.ui.open_menus(), vec![m.view]);
    m.ui.remove(m.bar).unwrap();
    assert!(m.ui.open_menus().is_empty());
    assert!(!m.ui.contains(m.view));
    shot(&mut m.ui);
    // Hiding an open context menu closes it; removing its target forgets the target.
    m.ui.focus(m.canvas).unwrap();
    m.ui.key(BK_K_MENU, true, Mods::NONE);
    m.ui.set_visible(m.context, false).unwrap();
    m.ui.layout();
    assert!(m.ui.open_menus().is_empty());
    m.ui.set_visible(m.context, true).unwrap();
    m.ui.key(BK_K_MENU, true, Mods::NONE);
    m.ui.remove(m.canvas).unwrap();
    assert_eq!(m.ui.menu_target(m.context), None);
    shot(&mut m.ui);
}

#[test]
fn a_huge_menu_scrolls_and_draws_only_what_shows() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    let menu = ui.add_menu(ui.root(), "Huge").unwrap();
    let mut items = Vec::new();
    for i in 0..20_000 {
        items.push(ui.add_menu_item(menu, &format!("Item {i}"), None).unwrap());
    }
    ui.open_menu(menu, 10, 10).unwrap();
    ui.layout();
    let r = ui.menu_popup_rect(menu).unwrap();
    assert!(inside(r, (400, 300)));
    let texts =
        |ui: &mut Ui| ui.draw_list().iter().filter(|c| matches!(c, brightkiln::ui::DrawCmd::Text { .. })).count();
    let shown = texts(&mut ui);
    assert!(shown < 40, "{shown} texts drawn");
    // End goes to the last item, scrolled into view.
    ui.key(BK_K_END, true, Mods::NONE);
    assert_eq!(ui.menu_highlight(), items.last().copied());
    assert!(ui.menu_row_rect(*items.last().unwrap()).is_some());
    assert!(ui.menu_row_rect(items[0]).is_none());
    assert!(texts(&mut ui) < 40);
    // The wheel scrolls back to the top.
    let (cx, cy) = centre(r);
    assert!(ui.pointer_wheel(0.0, 1e9, cx, cy));
    assert!(ui.menu_row_rect(items[0]).is_some());
    assert!(!ui.pointer_wheel(0.0, f32::NAN, cx, cy) || ui.menu_row_rect(items[0]).is_some());
    // An empty menu opened from code shows an empty box; a context menu with nothing in it does not open.
    let empty = ui.add_menu(ui.root(), "Empty").unwrap();
    ui.open_menu(empty, 50, 50).unwrap();
    shot(&mut ui);
    let target = ui.add_button(ui.root(), "B").unwrap();
    ui.set_context_menu(target, Some(empty)).unwrap();
    ui.focus(target).unwrap();
    ui.close_menus();
    ui.key(BK_K_MENU, true, Mods::NONE);
    assert!(ui.open_menus().is_empty());
    // A tiny viewport.
    ui.set_viewport(1, 1);
    ui.open_menu(menu, 0, 0).unwrap();
    shot(&mut ui);
    ui.set_viewport(0, 0);
    shot(&mut ui);
    ui.key(BK_K_DOWN, true, Mods::NONE);
    ui.pointer_moved(i32::MAX, i32::MIN);
    ui.pointer_button(1, true, i32::MIN, i32::MAX);
    ui.pointer_button(1, false, i32::MIN, i32::MAX);
}

#[test]
fn mnemonics_cycle_when_several_rows_share_a_letter() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    let menu = ui.add_menu(ui.root(), "M").unwrap();
    let a = ui.add_menu_item(menu, "&Save", None).unwrap();
    let b = ui.add_menu_item(menu, "&Select", None).unwrap();
    let amp = ui.add_menu_item(menu, "Fish && &Chips", None).unwrap();
    ui.open_menu(menu, 0, 0).unwrap();
    ui.key(BK_K_S, true, Mods::NONE);
    assert_eq!(ui.menu_highlight(), Some(a));
    ui.key(BK_K_S, true, Mods::NONE);
    assert_eq!(ui.menu_highlight(), Some(b));
    ui.key(BK_K_C, true, Mods::NONE);
    assert!(ui.open_menus().is_empty());
    let ev = events(&mut ui);
    assert_eq!(ev.last().map(|e| e.widget), Some(amp));
}

/// Draw two shots side by side: the File menu opened by a click with its third row hovered, and the View menu with
/// its Zoom submenu reached from the keyboard (mnemonics underlined).
fn golden_shot(scale: f32, theme: Option<&Theme>) -> Surface {
    let (w, h) = ((300.0 * scale) as u32, (190.0 * scale) as u32);
    let mut m = menu_scene(w, h, scale);
    if let Some(t) = theme {
        m.ui.set_theme(*t).unwrap();
    }
    open_title(&mut m.ui, m.file);
    let save_item = m.ui.children(m.file).unwrap()[2];
    let r = centre(m.ui.menu_row_rect(save_item).unwrap());
    m.ui.pointer_moved(r.0, r.1);
    let a = shot(&mut m.ui);
    let mut m = menu_scene(w, h, scale);
    if let Some(t) = theme {
        m.ui.set_theme(*t).unwrap();
    }
    m.ui.key(BK_K_V, true, Mods::ALT);
    m.ui.key(BK_K_DOWN, true, Mods::NONE);
    m.ui.key(BK_K_RIGHT, true, Mods::NONE);
    let b = shot(&mut m.ui);
    let mut out = Surface::new(w * 2, h);
    out.blit(&a, 0, 0);
    out.blit(&b, w as i32, 0);
    out
}

fn custom_theme() -> Theme {
    Theme::from_text(
        "brightkiln theme 1\n\
         menu_bar.normal.background = 230 226 214\n\
         menu_bar.normal.text = 40 36 30\n\
         menu_bar.hovered.background = 210 200 180\n\
         menu_bar.hovered.text = 40 36 30\n\
         menu_bar.pressed.background = 160 120 60\n\
         menu_bar.pressed.text = 255 255 255\n\
         menu_bar.padding = 2 1\n\
         menu.normal.background = 250 248 240\n\
         menu.normal.border = 140 120 90\n\
         menu.padding = 2\n\
         menu.border_width = 2\n\
         menu_item.normal.text = 30 30 30\n\
         menu_item.hovered.background = 160 120 60\n\
         menu_item.hovered.text = 255 255 255\n\
         menu_item.disabled.text = 170 165 150\n\
         menu_item.padding = 12 4\n\
         menu_item.text_px = 14\n",
    )
    .unwrap()
}

/// Compares with the stored image; a mismatch is saved to `target/golden-failures` and returned as a message.
fn compare_golden(name: &str, s: &Surface) -> Option<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(s).unwrap()).unwrap();
        return None;
    }
    let expected =
        imageio::decode(&std::fs::read(&path).unwrap_or_else(|_| panic!("missing {}", path.display()))).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => None,
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(s).unwrap()).ok();
            Some(format!("golden mismatch for {name}: {other:?}"))
        }
    }
}

#[test]
fn golden_menus() {
    let custom = custom_theme();
    let mut failed = Vec::new();
    for (scale, tag) in [(1.0f32, "1"), (1.5, "1_5"), (2.0, "2")] {
        failed.extend(compare_golden(&format!("ui_menus_{tag}"), &golden_shot(scale, None)));
        failed.extend(compare_golden(&format!("ui_menus_custom_{tag}"), &golden_shot(scale, Some(&custom))));
    }
    // Every image is compared (and each mismatch saved) before failing.
    assert!(failed.is_empty(), "{}; actual images saved to target/golden-failures", failed.join("; "));
}

#[test]
fn the_draw_list_shows_marks_shortcuts_and_arrows() {
    let mut m = menu_scene(600, 400, 1.0);
    m.ui.key(BK_K_V, true, Mods::ALT);
    let cmds = m.ui.draw_list().to_vec();
    let texts: Vec<&str> = cmds
        .iter()
        .filter_map(|c| match c {
            brightkiln::ui::DrawCmd::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // Titles, then rows with their marks stripped of '&', the submenu arrow.
    for t in ["File", "Edit", "View", "Show grid", "Zoom", "→", "Rulers"] {
        assert!(texts.contains(&t), "{t} in {texts:?}");
    }
    m.ui.close_menus();
    open_title(&mut m.ui, m.file);
    let cmds = m.ui.draw_list().to_vec();
    assert!(cmds.iter().any(|c| matches!(c, brightkiln::ui::DrawCmd::Text { text, .. } if text == "Ctrl+S")));
    assert!(cmds.iter().any(|c| matches!(c, brightkiln::ui::DrawCmd::Image { .. })), "the icon");
    m.ui.set_platform(Platform::Mac);
    let cmds = m.ui.draw_list().to_vec();
    assert!(cmds.iter().any(|c| matches!(c, brightkiln::ui::DrawCmd::Text { text, .. } if text == "Cmd+S")));
    // A menu with no items left (all hidden) opens nothing from a context key; hiding the bar's menu hides its title.
    m.ui.close_menus();
    m.ui.set_visible(m.edit, false).unwrap();
    m.ui.layout();
    assert!(m.ui.menu_title_rect(m.edit).is_none());
    let v = m.ui.menu_title_rect(m.view).unwrap();
    let f = m.ui.menu_title_rect(m.file).unwrap();
    assert_eq!(f.x + f.w, v.x);
}
