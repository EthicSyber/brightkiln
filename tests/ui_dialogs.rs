//! Modal dialogs (0.34 3b2a): layout and the golden images at scales 1, 1.5 and 2 in the default theme and a custom
//! one, keyboard and mouse sequences (focus kept inside and given back, Enter and Escape, the pointer outside taken,
//! stacked dialogs, shortcuts and menus inside), the built-in dialogs, holding dialogs and hostile values.
//! Regenerate the images with `BRIGHTKILN_UPDATE_GOLDEN=1`.
#[path = "support/ui_dialog_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::imageio;
use brightkiln::keys::*;
use brightkiln::ui::{Answer, Buttons, DrawCmd, Size, Theme, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use brightkiln::{Color, Rect, Surface};
use scene::{dialog_scene, shot};
use std::path::PathBuf;

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn click(ui: &mut Ui, (x, y): (i32, i32)) -> bool {
    ui.pointer_moved(x, y);
    let a = ui.pointer_button(1, true, x, y);
    let b = ui.pointer_button(1, false, x, y);
    a && b
}

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn kinds(ui: &mut Ui) -> Vec<(WidgetId, UiEventKind)> {
    events(ui).into_iter().map(|e| (e.widget, e.kind)).collect()
}

fn press(ui: &mut Ui, key: i32, mods: Mods) -> bool {
    let used = ui.key(key, true, mods);
    ui.key(key, false, mods);
    used
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

#[test]
fn a_closed_dialog_is_not_laid_out_and_an_open_one_is_centred() {
    for scale in [1.0f32, 1.5, 2.0] {
        let (w, h) = ((640.0 * scale) as u32, (400.0 * scale) as u32);
        let mut s = dialog_scene(w, h, scale);
        s.ui.layout();
        assert_eq!(s.ui.rect(s.dialog), None);
        assert_eq!(s.ui.kind(s.dialog), Some(WidgetKind::Dialog));
        assert_eq!(s.ui.parent(s.dialog), Some(s.ui.root()));
        assert!(!s.ui.children(s.ui.root()).unwrap().contains(&s.dialog), "not among the root's children");
        s.ui.open_dialog(s.dialog).unwrap();
        let d = s.ui.rect(s.dialog).unwrap();
        // Centred to a logical pixel (the corner is floored in logical pixels, then rounded).
        let lx = ((w as f32 / scale - d.w as f32 / scale) * 0.5).floor();
        assert!((d.x as f32 - lx * scale).abs() <= 1.0 + scale, "x {} at scale {scale}", d.x);
        let ly = ((h as f32 / scale - d.h as f32 / scale) * 0.5).floor();
        assert!((d.y as f32 - ly * scale).abs() <= 1.0 + scale, "y {} at scale {scale}", d.y);
        // The minimum width.
        assert!(d.w as f32 >= 240.0 * scale - 1.0);
        let body = s.ui.rect(s.body).unwrap();
        let row = s.ui.rect(s.ui.dialog_button_row(s.dialog).unwrap()).unwrap();
        assert!(inside(body, d) && inside(row, d));
        assert!(body.y + body.h <= row.y, "the body is above the buttons");
        // The buttons end at the right padding (12 logical), OK before Cancel.
        let pad = (12.0 * scale).round() as i32;
        assert!((d.x + d.w - pad - (row.x + row.w)).abs() <= 1);
        let (ok, cancel) = (s.ui.rect(s.ok).unwrap(), s.ui.rect(s.cancel).unwrap());
        assert!(ok.x + ok.w <= cancel.x && ok.y == cancel.y);
        // The title bar sits above the body.
        assert!(body.y >= d.y + (20.0 * scale) as i32);
    }
}

#[test]
fn a_huge_dialog_stays_inside_the_viewport_and_its_body_scrolls() {
    let mut s = dialog_scene(500, 300, 1.0);
    for i in 0..200 {
        s.ui.add_label(s.body, &format!("Option number {i} with a long name to make it wide enough")).unwrap();
    }
    s.ui.open_dialog(s.dialog).unwrap();
    let d = s.ui.rect(s.dialog).unwrap();
    assert_eq!(d, Rect { x: 16, y: 16, w: 468, h: 268 });
    let body = s.ui.rect(s.body).unwrap();
    let row = s.ui.rect(s.ui.dialog_button_row(s.dialog).unwrap()).unwrap();
    assert!(inside(body, d) && inside(row, d));
    assert!(row.y + row.h <= d.y + d.h);
    // The wheel over the body scrolls it; over the main tree, nothing moves.
    let before = s.ui.scroll_offset(s.list).unwrap();
    assert!(s.ui.pointer_wheel(0.0, -3.0, body.x + 5, body.y + 5));
    assert!(s.ui.scroll_offset(s.body).unwrap().1 > 0.0);
    assert!(s.ui.pointer_wheel(0.0, -3.0, 2, 2), "the wheel outside is taken");
    assert_eq!(s.ui.scroll_offset(s.list).unwrap(), before);
    // The viewport shrinks to nothing and grows back: always inside.
    s.ui.set_viewport(0, 0);
    s.ui.layout();
    let d = s.ui.rect(s.dialog).unwrap();
    assert_eq!((d.w, d.h), (0, 0));
    s.ui.set_viewport(900, 700);
    s.ui.layout();
    let d = s.ui.rect(s.dialog).unwrap();
    assert!(d.x >= 16 && d.y >= 16 && d.x + d.w <= 884 && d.y + d.h <= 684);
}

#[test]
fn focus_goes_inside_tabs_round_inside_and_comes_back() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.focus(s.name).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    assert_eq!(s.ui.focused(), Some(s.field), "the first focusable widget");
    for want in [s.check, s.ok, s.cancel, s.field, s.check] {
        assert!(press(&mut s.ui, BK_K_TAB, Mods::NONE));
        assert_eq!(s.ui.focused(), Some(want));
    }
    press(&mut s.ui, BK_K_TAB, Mods::SHIFT);
    press(&mut s.ui, BK_K_TAB, Mods::SHIFT);
    assert_eq!(s.ui.focused(), Some(s.cancel), "Shift+Tab wraps backwards");
    // Arrows stay inside too.
    press(&mut s.ui, BK_K_UP, Mods::NONE);
    assert!(s.ui.focused().is_some_and(|f| [s.field, s.check, s.ok, s.cancel].contains(&f)));
    // Code cannot move the focus outside.
    assert!(matches!(s.ui.focus(s.save_button), Err(UiError::InvalidValue(_))));
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(s.ui.focused(), Some(s.name), "the focus came back");
    assert_eq!(kinds(&mut s.ui), vec![(s.dialog, UiEventKind::DialogClosed { result: 2 })]);
    assert!(s.ui.dialogs().is_empty());
    assert!(s.ui.contains(s.dialog), "your own dialogs stay");
    // Reopened: the same again.
    s.ui.open_dialog(s.dialog).unwrap();
    assert_eq!(s.ui.focused(), Some(s.field));
}

#[test]
fn a_dialog_with_nothing_focusable_focuses_its_default_or_nothing() {
    let mut ui = Ui::new(400, 300);
    let d = ui.add_dialog("Busy").unwrap();
    let body = ui.dialog_body(d).unwrap();
    ui.add_label(body, "Working...").unwrap();
    ui.open_dialog(d).unwrap();
    assert_eq!(ui.focused(), None);
    assert!(!press(&mut ui, BK_K_TAB, Mods::NONE), "nothing to move to");
    assert!(press(&mut ui, BK_K_RETURN, Mods::NONE) || ui.dialogs() == vec![d]);
    assert!(press(&mut ui, BK_K_ESCAPE, Mods::NONE), "Escape is taken even without a cancel result");
    assert_eq!(ui.dialogs(), vec![d]);
    assert!(events(&mut ui).is_empty());
    ui.close_dialog(d, 7).unwrap();
    assert_eq!(kinds(&mut ui), vec![(d, UiEventKind::DialogClosed { result: 7 })]);
    assert!(matches!(ui.close_dialog(d, 7), Err(UiError::InvalidValue(_))));
}

#[test]
fn enter_presses_the_default_unless_the_focus_keeps_it() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.open_dialog(s.dialog).unwrap();
    // In the text input: submitted, then OK.
    assert!(press(&mut s.ui, BK_K_RETURN, Mods::NONE));
    assert_eq!(
        kinds(&mut s.ui),
        vec![
            (s.field, UiEventKind::Submitted),
            (s.ok, UiEventKind::Clicked),
            (s.dialog, UiEventKind::DialogClosed { result: 1 }),
        ]
    );
    // On the checkbox: OK (the checkbox is not toggled).
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.check).unwrap();
    press(&mut s.ui, BK_K_KP_ENTER, Mods::NONE);
    assert_eq!(s.ui.checked(s.check), Some(true));
    assert_eq!(kinds(&mut s.ui).last().unwrap().1, UiEventKind::DialogClosed { result: 1 });
    // On Cancel: Cancel.
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.cancel).unwrap();
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    assert_eq!(
        kinds(&mut s.ui),
        vec![(s.cancel, UiEventKind::Clicked), (s.dialog, UiEventKind::DialogClosed { result: 2 })]
    );
    // Space on the checkbox toggles it and keeps the dialog open.
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.check).unwrap();
    press(&mut s.ui, BK_K_SPACE, Mods::NONE);
    assert_eq!(s.ui.checked(s.check), Some(false));
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    // A disabled default does nothing.
    s.ui.set_enabled(s.ok, false).unwrap();
    events(&mut s.ui);
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    // No default: Enter on the checkbox toggles it as anywhere.
    s.ui.set_enabled(s.ok, true).unwrap();
    s.ui.set_dialog_default(s.dialog, None).unwrap();
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    assert_eq!(s.ui.checked(s.check), Some(true));
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
}

#[test]
fn clicks_on_the_buttons_answer_and_the_pointer_outside_is_taken() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.layout();
    let save = centre(s.ui.rect(s.save_button).unwrap());
    let menu_title = centre(s.ui.menu_title_rect(s.file).unwrap());
    s.ui.open_dialog(s.dialog).unwrap();
    let focus = s.ui.focused();
    // A press outside: taken, nothing hears of it, the focus stays.
    assert!(click(&mut s.ui, save));
    assert!(!s.ui.clicked(s.save_button));
    assert!(!s.ui.is_hovered(s.save_button));
    assert!(click(&mut s.ui, menu_title));
    assert!(s.ui.open_menus().is_empty(), "the bar outside is out of reach");
    assert!(s.ui.pointer_button(3, true, save.0, save.1));
    assert!(s.ui.pointer_button(3, false, save.0, save.1));
    assert!(s.ui.pointer_moved(5, 5), "motion outside is taken too");
    assert_eq!(s.ui.focused(), focus);
    assert!(events(&mut s.ui).is_empty());
    // A press on the dialog's own background is taken and clears nothing outside it.
    let d = s.ui.rect(s.dialog).unwrap();
    assert!(click(&mut s.ui, (d.x + 3, d.y + d.h - 3)));
    // Cancel by the mouse.
    assert!({
        let p = centre(s.ui.rect(s.cancel).unwrap());
        click(&mut s.ui, p)
    });
    assert_eq!(
        kinds(&mut s.ui),
        vec![(s.cancel, UiEventKind::Clicked), (s.dialog, UiEventKind::DialogClosed { result: 2 })]
    );
    // Closed: the main tree hears clicks again.
    assert!(click(&mut s.ui, save));
    assert!(s.ui.clicked(s.save_button));
}

#[test]
fn a_press_inside_released_outside_does_not_click() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.open_dialog(s.dialog).unwrap();
    let ok = centre(s.ui.rect(s.ok).unwrap());
    s.ui.pointer_moved(ok.0, ok.1);
    assert!(s.ui.pointer_button(1, true, ok.0, ok.1));
    assert!(s.ui.is_pressed(s.ok));
    assert!(s.ui.pointer_button(1, false, 3, 3), "the release is the capture's");
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    assert!(events(&mut s.ui).is_empty());
}

#[test]
fn stacked_dialogs_take_turns_and_give_the_focus_back_in_order() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.focus(s.save_button).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.check).unwrap();
    let q = s.ui.question_dialog("Reset", "Reset every setting?\nThis cannot be undone.", Buttons::YesNo).unwrap();
    assert_eq!(s.ui.dialogs(), vec![s.dialog, q]);
    let yes = s.ui.dialog_default(q).unwrap();
    assert_eq!(s.ui.focused(), Some(yes), "a question focuses its default (nothing else takes focus)");
    assert_eq!(s.ui.text(yes), Some("Yes"));
    // The dialog under is out of reach while the question is open.
    let field = centre(s.ui.rect(s.field).unwrap());
    let qr = s.ui.rect(q).unwrap();
    let in_q = field.0 >= qr.x && field.0 < qr.x + qr.w && field.1 >= qr.y && field.1 < qr.y + qr.h;
    if !in_q {
        click(&mut s.ui, field);
        assert_eq!(s.ui.focused(), Some(yes));
    }
    assert!(matches!(s.ui.focus(s.field), Err(UiError::InvalidValue(_))));
    // One dim, under the top dialog.
    let cmds = s.ui.draw_list().to_vec();
    let dim = Theme::default().dim;
    let full = Rect { x: 0, y: 0, w: 640, h: 400 };
    let dims: Vec<usize> = cmds
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, DrawCmd::Rect { rect, color } if *rect == full && *color == dim))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(dims.len(), 1);
    let q_bg = cmds.iter().position(|c| matches!(c, DrawCmd::Rect { rect, .. } if *rect == qr)).unwrap();
    let d_bg = cmds
        .iter()
        .position(|c| matches!(c, DrawCmd::Rect { rect, .. } if Some(*rect) == s.ui.rect(s.dialog)))
        .unwrap();
    assert!(d_bg < dims[0] && dims[0] < q_bg, "the lower dialog under the dim, the top over it");
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(kinds(&mut s.ui), vec![(q, UiEventKind::DialogClosed { result: Answer::No.code() })]);
    assert!(!s.ui.contains(q));
    assert_eq!(s.ui.focused(), Some(s.check), "back to the dialog under");
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(s.ui.focused(), Some(s.save_button), "back to the main tree");
}

#[test]
fn closing_a_lower_dialog_hands_its_saved_focus_to_the_one_above() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.focus(s.name).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    let q = s.ui.message_dialog("Note", "Saved.").unwrap();
    s.ui.close_dialog(s.dialog, 9).unwrap();
    assert_eq!(s.ui.dialogs(), vec![q]);
    assert_eq!(kinds(&mut s.ui), vec![(s.dialog, UiEventKind::DialogClosed { result: 9 })]);
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    let ev = kinds(&mut s.ui);
    assert_eq!(ev.last().unwrap().1, UiEventKind::DialogClosed { result: Answer::Ok.code() });
    assert_eq!(s.ui.focused(), Some(s.name));
}

#[test]
fn built_in_dialogs_answer_their_codes() {
    for (buttons, labels, enter, escape) in [
        (Buttons::Ok, vec!["OK"], Answer::Ok, Answer::Ok),
        (Buttons::OkCancel, vec!["OK", "Cancel"], Answer::Ok, Answer::Cancel),
        (Buttons::YesNo, vec!["Yes", "No"], Answer::Yes, Answer::No),
        (Buttons::YesNoCancel, vec!["Yes", "No", "Cancel"], Answer::Yes, Answer::Cancel),
    ] {
        for (key, want) in [(BK_K_RETURN, enter), (BK_K_ESCAPE, escape)] {
            let mut ui = Ui::new(500, 300);
            let d = ui.question_dialog("Question", "Line one\nLine two", buttons).unwrap();
            let row = ui.dialog_button_row(d).unwrap();
            let texts: Vec<&str> = ui.children(row).unwrap().iter().map(|&b| ui.text(b).unwrap()).collect();
            assert_eq!(texts, labels);
            let body = ui.dialog_body(d).unwrap();
            assert_eq!(ui.children(body).unwrap().len(), 2, "one label per line");
            press(&mut ui, key, Mods::NONE);
            let e = kinds(&mut ui);
            assert_eq!(e.last().unwrap(), &(d, UiEventKind::DialogClosed { result: want.code() }));
            assert!(!ui.contains(d) && !ui.contains(body), "removed with everything inside");
            assert_eq!(Answer::from_code(want.code()), Some(want));
        }
    }
    assert_eq!(Answer::from_code(0), None);
    assert_eq!(Answer::from_code(5), None);
    let mut ui = Ui::new(500, 300);
    let d = ui.message_dialog("Done", "").unwrap();
    assert_eq!(ui.text(d), Some("Done"));
    assert_eq!(ui.children(ui.dialog_body(d).unwrap()).unwrap().len(), 1);
}

#[test]
fn a_holding_dialog_responds_and_stays_until_closed() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.set_dialog_hold(s.dialog, true).unwrap();
    assert!(s.ui.dialog_hold(s.dialog));
    s.ui.open_dialog(s.dialog).unwrap();
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    {
        let p = centre(s.ui.rect(s.cancel).unwrap());
        click(&mut s.ui, p)
    };
    assert_eq!(
        kinds(&mut s.ui),
        vec![
            (s.field, UiEventKind::Submitted),
            (s.ok, UiEventKind::Clicked),
            (s.dialog, UiEventKind::DialogResponse { result: 1 }),
            (s.dialog, UiEventKind::DialogResponse { result: 2 }),
            (s.cancel, UiEventKind::Clicked),
            (s.dialog, UiEventKind::DialogResponse { result: 2 }),
        ]
    );
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    s.ui.close_dialog(s.dialog, 1).unwrap();
    assert_eq!(kinds(&mut s.ui), vec![(s.dialog, UiEventKind::DialogClosed { result: 1 })]);
}

#[test]
fn shortcuts_inside_dialogs_are_the_dialogs_own() {
    let mut s = dialog_scene(640, 400, 1.0);
    // Outside the dialog, the global shortcut runs; the dialog's does not.
    s.ui.focus(s.save_button).unwrap();
    assert!(press(&mut s.ui, BK_K_S, Mods::CTRL));
    assert!(!press(&mut s.ui, BK_K_D, Mods::CTRL));
    assert_eq!(kinds(&mut s.ui), vec![(s.save_button, UiEventKind::Command { command: s.save })]);
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.check).unwrap();
    // Inside: the global one is out, the dialog's runs (from its checkbox).
    press(&mut s.ui, BK_K_S, Mods::CTRL);
    press(&mut s.ui, BK_K_D, Mods::CTRL);
    assert_eq!(kinds(&mut s.ui), vec![(s.check, UiEventKind::Command { command: s.defaults })]);
    // In its text input: Ctrl+A stays the editor's, Ctrl+D runs the dialog's command.
    s.ui.focus(s.field).unwrap();
    press(&mut s.ui, BK_K_A, Mods::CTRL);
    assert_eq!(s.ui.text_selection(s.field), Some((0, 7)));
    press(&mut s.ui, BK_K_D, Mods::CTRL);
    assert_eq!(kinds(&mut s.ui), vec![(s.field, UiEventKind::Command { command: s.defaults })]);
    // Typing goes to the field, not the main tree.
    s.ui.type_text("Top");
    assert_eq!(s.ui.text(s.field), Some("Top"));
    assert_eq!(s.ui.text(s.name), Some("untitled"));
    // F10 and Alt+F reach no menu bar from inside.
    assert!(press(&mut s.ui, BK_K_F10, Mods::NONE) || s.ui.open_menus().is_empty());
    press(&mut s.ui, BK_K_F, Mods::ALT);
    assert!(s.ui.open_menus().is_empty() && !s.ui.menus_active());
}

#[test]
fn context_menus_inside_a_dialog_open_over_it() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.open_dialog(s.dialog).unwrap();
    let f = centre(s.ui.rect(s.field).unwrap());
    assert!(s.ui.pointer_button(3, true, f.0, f.1));
    assert_eq!(s.ui.open_menus(), vec![s.field_menu]);
    assert_eq!(s.ui.menu_target(s.field_menu), Some(s.field));
    // The popup is drawn after the dialog.
    let cmds = s.ui.draw_list().to_vec();
    let pop = s.ui.menu_popup_rect(s.field_menu).unwrap();
    let d = s.ui.rect(s.dialog).unwrap();
    let pi = cmds.iter().position(|c| matches!(c, DrawCmd::Rect { rect, .. } if *rect == pop)).unwrap();
    let di = cmds.iter().position(|c| matches!(c, DrawCmd::Rect { rect, .. } if *rect == d)).unwrap();
    assert!(di < pi);
    // Escape closes the menu first, then the dialog.
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert!(s.ui.open_menus().is_empty());
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    // Shift+F10 opens it from the keyboard; choosing runs the command.
    s.ui.focus(s.field).unwrap();
    press(&mut s.ui, BK_K_F10, Mods::SHIFT);
    assert_eq!(s.ui.open_menus(), vec![s.field_menu]);
    events(&mut s.ui);
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    let ev = kinds(&mut s.ui);
    assert!(ev.iter().any(|e| e.1 == UiEventKind::Command { command: s.defaults }));
    assert!(!ev.iter().any(|e| matches!(e.1, UiEventKind::DialogClosed { .. })), "Enter chose the item");
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    // Opening a dialog closes open menus.
    s.ui.close_dialog(s.dialog, 0).unwrap();
    s.ui.open_menu(s.file, 10, 10).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    assert!(s.ui.open_menus().is_empty());
}

#[test]
fn the_gamepad_back_and_accept_actions_answer_too() {
    use brightkiln::actions::{Actions, Binding, RawInput};
    use brightkiln::ui::UiNav;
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
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.open_dialog(s.dialog).unwrap();
    s.ui.focus(s.check).unwrap();
    let tap = |actions: &mut Actions, ui: &mut Ui, key: i32| {
        actions.handle(RawInput::Key { key, down: true });
        actions.update();
        ui.handle_actions(actions, &nav);
        actions.handle(RawInput::Key { key, down: false });
        actions.update();
    };
    tap(&mut actions, &mut s.ui, BK_K_RETURN);
    assert_eq!(kinds(&mut s.ui).last().unwrap().1, UiEventKind::DialogClosed { result: 1 });
    s.ui.open_dialog(s.dialog).unwrap();
    tap(&mut actions, &mut s.ui, BK_K_ESCAPE);
    assert_eq!(kinds(&mut s.ui), vec![(s.dialog, UiEventKind::DialogClosed { result: 2 })]);
}

#[test]
fn removing_widgets_while_a_dialog_is_open() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.focus(s.name).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    // The focused widget inside goes: nothing is focused, Tab goes on inside.
    s.ui.remove(s.field).unwrap();
    assert_eq!(s.ui.focused(), None);
    press(&mut s.ui, BK_K_TAB, Mods::NONE);
    assert_eq!(s.ui.focused(), Some(s.check));
    // The widget whose focus was saved goes: none comes back.
    s.ui.remove(s.name).unwrap();
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(s.ui.focused(), None);
    events(&mut s.ui);
    // The dialog's own parts cannot go, nor can children be added to the dialog itself.
    assert_eq!(s.ui.remove(s.body), Err(UiError::WrongKind));
    assert_eq!(s.ui.remove(s.ui.dialog_button_row(s.dialog).unwrap()), Err(UiError::WrongKind));
    assert_eq!(s.ui.add_button(s.dialog, "x"), Err(UiError::NotAContainer));
    // An open dialog removed: it leaves the stack without an event, and the focus comes back.
    s.ui.focus(s.save_button).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    let body = s.body;
    s.ui.remove(s.dialog).unwrap();
    assert!(s.ui.dialogs().is_empty());
    assert!(!s.ui.contains(body));
    assert!(events(&mut s.ui).is_empty());
    assert_eq!(s.ui.focused(), Some(s.save_button));
    assert!({
        let p = centre(s.ui.rect(s.save_button).unwrap());
        click(&mut s.ui, p)
    });
    assert!(s.ui.clicked(s.save_button));
    // A removed dialog's calls fail.
    assert_eq!(s.ui.open_dialog(s.dialog), Err(UiError::NoSuchWidget));
    assert_eq!(s.ui.dialog_body(s.dialog), None);
}

#[test]
fn a_lower_dialog_removed_under_the_top_one() {
    let mut s = dialog_scene(640, 400, 1.0);
    s.ui.focus(s.name).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    let q = s.ui.question_dialog("Sure?", "Really?", Buttons::OkCancel).unwrap();
    s.ui.remove(s.dialog).unwrap();
    assert_eq!(s.ui.dialogs(), vec![q]);
    assert!(s.ui.focused().is_some_and(|f| s.ui.parent(f) == s.ui.dialog_button_row(q)));
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(s.ui.focused(), Some(s.name));
}

#[test]
fn wrong_calls_fail_cleanly() {
    let mut s = dialog_scene(640, 400, 1.0);
    assert_eq!(s.ui.open_dialog(s.body), Err(UiError::WrongKind));
    assert_eq!(s.ui.open_dialog(WidgetId(0)), Err(UiError::NoSuchWidget));
    assert_eq!(s.ui.open_dialog(WidgetId(u32::MAX)), Err(UiError::NoSuchWidget));
    assert_eq!(s.ui.add_dialog_button(s.body, "x", 1), Err(UiError::WrongKind));
    assert!(matches!(s.ui.set_dialog_default(s.dialog, Some(s.save_button)), Err(UiError::InvalidValue(_))));
    assert_eq!(s.ui.set_dialog_default(s.dialog, Some(WidgetId(77777))), Err(UiError::NoSuchWidget));
    assert_eq!(s.ui.set_dialog_cancel(s.save_button, Some(1)), Err(UiError::WrongKind));
    assert_eq!(s.ui.dialog_button_result(s.save_button), None);
    assert_eq!(s.ui.dialog_button_result(s.ok), Some(1));
    assert_eq!(s.ui.dialog_default(s.save_button), None);
    assert!(!s.ui.is_dialog_open(s.save_button));
    // A button added to the row by hand is a plain button.
    let row = s.ui.dialog_button_row(s.dialog).unwrap();
    let help = s.ui.add_button(row, "Help").unwrap();
    assert_eq!(s.ui.dialog_button_result(help), None);
    s.ui.open_dialog(s.dialog).unwrap();
    {
        let p = centre(s.ui.rect(help).unwrap());
        click(&mut s.ui, p)
    };
    assert_eq!(kinds(&mut s.ui), vec![(help, UiEventKind::Clicked)]);
    // Opening an open dialog does nothing; the title changes like a label's text.
    s.ui.open_dialog(s.dialog).unwrap();
    assert_eq!(s.ui.dialogs(), vec![s.dialog]);
    s.ui.set_text(s.dialog, "Layer settings").unwrap();
    assert_eq!(s.ui.text(s.dialog), Some("Layer settings"));
    // A huge title, many dialogs stacked, scale changes while open.
    let long = "W".repeat(5000);
    let big = s.ui.add_dialog(&long).unwrap();
    s.ui.open_dialog(big).unwrap();
    s.ui.set_scale(3.0).unwrap();
    let d = s.ui.rect(big).unwrap();
    assert!(d.x >= 0 && d.x + d.w <= 640 && d.y + d.h <= 400);
    let mut stack = vec![s.dialog, big];
    for i in 0..50 {
        stack.push(s.ui.message_dialog(&format!("{i}"), "x").unwrap());
    }
    assert_eq!(s.ui.dialogs(), stack);
    let mut out = Surface::new(640, 400);
    s.ui.draw(&mut out);
    for _ in 0..50 {
        press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    }
    assert_eq!(s.ui.dialogs(), vec![s.dialog, big]);
}

#[test]
fn dialogs_through_the_theme_text() {
    let t = Theme::default();
    let text = t.to_text();
    for key in ["dialog.normal.background = 28 31 46", "dialog_title.padding = 12 6", "dim = 0 0 0 102"] {
        assert!(text.contains(&format!("\n{key}\n")), "{key}");
    }
    assert_eq!(Theme::from_text(&text), Ok(t));
    let custom = custom_theme();
    assert_eq!(custom.dim, Color::new(250, 240, 220, 64));
    assert_eq!(custom.dialog.border_width, 3.0);
    assert!(Theme::from_text("brightkiln theme 1\ndim = 1 2\n").is_err());
}

#[test]
fn a_transparent_dim_draws_nothing_and_a_hidden_dialog_still_holds_input() {
    let mut s = dialog_scene(640, 400, 1.0);
    let t = Theme { dim: Color::new(0, 0, 0, 0), ..Theme::default() };
    s.ui.set_theme(t).unwrap();
    s.ui.open_dialog(s.dialog).unwrap();
    let full = Rect { x: 0, y: 0, w: 640, h: 400 };
    assert!(!s.ui.draw_list().iter().any(|c| matches!(c, DrawCmd::Rect { rect, .. } if *rect == full)));
    s.ui.set_visible(s.dialog, false).unwrap();
    s.ui.layout();
    assert_eq!(s.ui.rect(s.dialog), None);
    let save = centre(s.ui.rect(s.save_button).unwrap());
    assert!(click(&mut s.ui, save));
    assert!(!s.ui.clicked(s.save_button), "the hidden dialog still holds the pointer");
    s.ui.set_visible(s.dialog, true).unwrap();
    s.ui.layout();
    assert!(s.ui.rect(s.dialog).is_some());
}

// ---- goldens ----

fn custom_theme() -> Theme {
    Theme::from_text(
        "brightkiln theme 1\n\
         dialog.normal.background = 250 248 240\n\
         dialog.normal.border = 140 120 90\n\
         dialog.normal.text = 30 30 30\n\
         dialog.padding = 16 10\n\
         dialog.border_width = 3\n\
         dialog_title.normal.background = 160 120 60\n\
         dialog_title.normal.text = 255 255 255\n\
         dialog_title.padding = 8 4\n\
         dialog_title.text_px = 14\n\
         label.normal.text = 40 36 30\n\
         checkbox.normal.text = 40 36 30\n\
         checkbox.normal.background = 230 226 214\n\
         dim = 250 240 220 64\n",
    )
    .unwrap()
}

/// The settings dialog with a question stacked over it, and the dialog alone with its OK button focused.
fn golden_shot(scale: f32, theme: Option<&Theme>) -> Surface {
    let (w, h) = ((340.0 * scale) as u32, (270.0 * scale) as u32);
    let make = || {
        let mut s = dialog_scene(w, h, scale);
        if let Some(t) = theme {
            s.ui.set_theme(*t).unwrap();
        }
        s.ui.open_dialog(s.dialog).unwrap();
        s
    };
    let mut s = make();
    s.ui.question_dialog("Reset", "Reset everything?", Buttons::YesNo).unwrap();
    let a = shot(&mut s.ui);
    let mut s = make();
    s.ui.focus(s.ok).unwrap();
    let ok = centre(s.ui.rect(s.cancel).unwrap());
    s.ui.pointer_moved(ok.0, ok.1);
    let b = shot(&mut s.ui);
    let mut out = Surface::new(w * 2, h);
    out.blit(&a, 0, 0);
    out.blit(&b, w as i32, 0);
    out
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
fn golden_dialogs() {
    let custom = custom_theme();
    for (scale, tag) in [(1.0f32, "1"), (1.5, "1_5"), (2.0, "2")] {
        compare_golden(&format!("ui_dialogs_{tag}"), &golden_shot(scale, None));
        compare_golden(&format!("ui_dialogs_custom_{tag}"), &golden_shot(scale, Some(&custom)));
    }
}

#[test]
fn a_fixed_size_dialog_keeps_its_size() {
    let mut ui = Ui::new(800, 600);
    let d = ui.add_dialog("Fixed").unwrap();
    ui.set_size(d, Size::Fixed(400.0), Size::Fixed(300.0)).unwrap();
    ui.open_dialog(d).unwrap();
    assert_eq!(ui.rect(d), Some(Rect { x: 200, y: 150, w: 400, h: 300 }));
}
