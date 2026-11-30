//! Shortcuts (0.34 3b1): chords and their text, scopes, conflicts, text inputs keeping their keys, menus showing
//! them, and the shortcuts text for user settings.
use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Chord, CommandId, Platform, Scope, ShortcutError, Ui, UiError, UiEvent, UiEventKind};

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn commands(ui: &mut Ui) -> Vec<CommandId> {
    events(ui)
        .into_iter()
        .filter_map(|e| match e.kind {
            UiEventKind::Command { command } => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn chords_read_and_write_every_key() {
    for k in KEYS {
        let c = Chord::new(k.code, Mods::NONE);
        if !Mods::of_key(k.code).is_empty() {
            assert!(Chord::parse(&c.to_string()).is_err());
            continue;
        }
        for (mods, primary) in
            [(Mods::NONE, false), (Mods::SHIFT, true), (Mods::ALL, true), (Mods::CTRL | Mods::ALT, false)]
        {
            let c = Chord { key: k.code, mods, primary };
            let t = c.to_string();
            assert_eq!(Chord::parse(&t), Ok(c), "{t}");
        }
    }
    assert_eq!(Chord::parse(" primary+s ").unwrap().to_string(), "primary+s");
    assert_eq!(Chord::parse("shift+ctrl+primary+z").unwrap().to_string(), "primary+ctrl+shift+z");
    for bad in ["", "+", "ctrl+", "ctrl+ctrl+s", "primary+primary+s", "hyper+s", "ctrl+nokey", "lctrl", "s+ctrl"] {
        assert!(Chord::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn labels_follow_the_platform() {
    let c = Chord::parse("primary+shift+alt+pageup").unwrap();
    assert_eq!(c.label(Platform::Other), "Ctrl+Shift+Alt+Page Up");
    assert_eq!(c.label(Platform::Mac), "Option+Shift+Cmd+Page Up");
    let c = Chord::parse("ctrl+f5").unwrap();
    assert_eq!(c.label(Platform::Mac), "Control+F5");
    let mut ui = Ui::new(10, 10);
    ui.set_platform(Platform::Mac);
    assert_eq!(ui.shortcut_label(Chord::parse("primary+s").unwrap()), "Cmd+S");
}

#[test]
fn primary_follows_the_platform_and_collides_with_both() {
    let mut ui = Ui::new(200, 100);
    let save = ui.add_command(Some("save")).unwrap();
    let other = ui.add_command(Some("other")).unwrap();
    ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).unwrap();
    // primary+s is ctrl+s elsewhere and super+s on a Mac: both refused, whatever the platform now.
    for c in ["ctrl+s", "super+s", "primary+s"] {
        match ui.bind_shortcut(other, Chord::parse(c).unwrap(), Scope::Global) {
            Err(UiError::Shortcut(msg)) => assert!(msg.contains("save"), "{msg}"),
            r => panic!("{c}: {r:?}"),
        }
    }
    ui.bind_shortcut(other, Chord::parse("ctrl+shift+s").unwrap(), Scope::Global).unwrap();
    ui.set_platform(Platform::Other);
    assert!(ui.key(BK_K_S, true, Mods::CTRL));
    assert!(!ui.key(BK_K_S, true, Mods::SUPER));
    ui.set_platform(Platform::Mac);
    assert!(ui.key(BK_K_S, true, Mods::SUPER));
    assert!(!ui.key(BK_K_S, true, Mods::CTRL));
    assert!(ui.key(BK_K_S, true, Mods::CTRL | Mods::SHIFT));
    assert_eq!(commands(&mut ui), vec![save, save, other]);
    // The modifiers must match exactly.
    assert!(!ui.key(BK_K_S, true, Mods::SUPER | Mods::ALT));
    // A bad key, a modifier key and a dead scope are refused; the same chord twice on one command too.
    assert!(ui.bind_shortcut(save, Chord::new(12345, Mods::NONE), Scope::Global).is_err());
    assert!(ui.bind_shortcut(save, Chord::new(BK_K_LSHIFT, Mods::NONE), Scope::Global).is_err());
    assert!(ui
        .bind_shortcut(save, Chord::new(BK_K_A, Mods::NONE), Scope::Widget(brightkiln::ui::WidgetId(99)))
        .is_err());
    assert!(ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).is_err());
    assert!(ui.bind_shortcut(CommandId(77), Chord::new(BK_K_A, Mods::NONE), Scope::Global).is_err());
}

#[test]
fn inner_scopes_win_and_shadow_outer_ones() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    let panel = ui.add_column(ui.root()).unwrap();
    let canvas_img = ui.register_image(&brightkiln::Surface::new(4, 4)).unwrap();
    let canvas = ui.add_viewport(panel, canvas_img).unwrap();
    let elsewhere = ui.add_button(ui.root(), "Elsewhere").unwrap();
    let global = ui.add_command(Some("delete.global")).unwrap();
    let in_panel = ui.add_command(Some("delete.panel")).unwrap();
    let brush = ui.add_command(Some("tool.brush")).unwrap();
    ui.bind_shortcut(global, Chord::new(BK_K_DELETE, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(in_panel, Chord::new(BK_K_DELETE, Mods::NONE), Scope::Widget(panel)).unwrap();
    ui.bind_shortcut(brush, Chord::new(BK_K_B, Mods::NONE), Scope::Widget(canvas)).unwrap();
    // Same scope again: refused.
    assert!(ui.bind_shortcut(global, Chord::new(BK_K_DELETE, Mods::NONE), Scope::Widget(panel)).is_err());
    ui.focus(canvas).unwrap();
    assert!(ui.key(BK_K_DELETE, true, Mods::NONE));
    assert!(ui.key(BK_K_B, true, Mods::NONE));
    ui.focus(elsewhere).unwrap();
    assert!(ui.key(BK_K_DELETE, true, Mods::NONE));
    assert!(!ui.key(BK_K_B, true, Mods::NONE), "the canvas's scope is not active");
    ui.clear_focus();
    assert!(ui.key(BK_K_DELETE, true, Mods::NONE));
    let ev = events(&mut ui);
    assert_eq!(ev[0], UiEvent { widget: canvas, kind: UiEventKind::Command { command: in_panel } });
    assert_eq!(ev[1], UiEvent { widget: canvas, kind: UiEventKind::Command { command: brush } });
    assert_eq!(ev[2], UiEvent { widget: elsewhere, kind: UiEventKind::Command { command: global } });
    assert_eq!(ev[3], UiEvent { widget: ui.root(), kind: UiEventKind::Command { command: global } });
    // Removing a scope's widget drops its shortcuts.
    ui.remove(panel).unwrap();
    assert_eq!(ui.shortcuts(in_panel), Ok(vec![]));
    assert_eq!(ui.shortcuts(brush), Ok(vec![]));
}

#[test]
fn text_inputs_keep_their_keys() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    let input = ui.add_text_input(ui.root(), "").unwrap();
    let brush = ui.add_command(Some("brush")).unwrap();
    let save = ui.add_command(Some("save")).unwrap();
    let copy = ui.add_command(Some("copy")).unwrap();
    let next = ui.add_command(Some("next")).unwrap();
    let prefs = ui.add_command(Some("prefs")).unwrap();
    ui.bind_shortcut(brush, Chord::parse("b").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(save, Chord::parse("primary+s").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(copy, Chord::parse("primary+c").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(next, Chord::parse("ctrl+right").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(prefs, Chord::parse("alt+p").unwrap(), Scope::Global).unwrap();
    ui.focus(input).unwrap();
    ui.key(BK_K_B, true, Mods::NONE);
    ui.type_text("b");
    ui.key(BK_K_S, true, Mods::CTRL);
    ui.key(BK_K_C, true, Mods::CTRL);
    ui.key(BK_K_RIGHT, true, Mods::CTRL);
    ui.key(BK_K_P, true, Mods::ALT);
    assert_eq!(ui.text(input), Some("b"));
    assert_eq!(commands(&mut ui), vec![save, prefs]);
    // On a Mac, Option types characters: alt+p stays the editor's.
    ui.set_platform(Platform::Mac);
    ui.key(BK_K_P, true, Mods::ALT);
    assert_eq!(commands(&mut ui), vec![]);
    // Out of the input, all of them run.
    ui.set_platform(Platform::Other);
    ui.clear_focus();
    for (k, m) in [(BK_K_B, Mods::NONE), (BK_K_C, Mods::CTRL), (BK_K_RIGHT, Mods::CTRL)] {
        assert!(ui.key(k, true, m));
    }
    assert_eq!(commands(&mut ui), vec![brush, copy, next]);
}

#[test]
fn disabled_commands_let_the_key_through() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    let b = ui.add_button(ui.root(), "B").unwrap();
    let c = ui.add_command(Some("c")).unwrap();
    ui.bind_shortcut(c, Chord::parse("return").unwrap(), Scope::Global).unwrap();
    ui.set_command_enabled(c, false).unwrap();
    ui.focus(b).unwrap();
    assert!(ui.key(BK_K_RETURN, true, Mods::NONE));
    assert!(ui.clicked(b), "Enter reached the button");
    ui.set_command_enabled(c, true).unwrap();
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(commands(&mut ui), vec![c]);
    // Unbinding and clearing.
    assert_eq!(ui.unbind_shortcut(c, Chord::parse("return").unwrap(), Scope::Global), Ok(true));
    assert_eq!(ui.unbind_shortcut(c, Chord::parse("return").unwrap(), Scope::Global), Ok(false));
    ui.bind_shortcut(c, Chord::parse("f1").unwrap(), Scope::Global).unwrap();
    ui.clear_shortcuts(c).unwrap();
    assert!(!ui.key(BK_K_F1, true, Mods::NONE));
}

#[test]
fn checkable_commands_flip_from_shortcuts_too() {
    let mut ui = Ui::new(100, 100);
    ui.set_platform(Platform::Other);
    let grid = ui.add_command(Some("grid")).unwrap();
    ui.set_command_check(grid, brightkiln::ui::CommandCheck::Check).unwrap();
    ui.bind_shortcut(grid, Chord::parse("primary+quote").unwrap(), Scope::Global).unwrap();
    ui.key(BK_K_QUOTE, true, Mods::CTRL);
    assert_eq!(ui.command_checked(grid), Ok(true));
    ui.key(BK_K_QUOTE, true, Mods::CTRL);
    assert_eq!(ui.command_checked(grid), Ok(false));
}

#[test]
fn at_most_32_shortcuts_per_command() {
    let mut ui = Ui::new(100, 100);
    let c = ui.add_command(Some("c")).unwrap();
    let keys: Vec<i32> = KEYS.iter().map(|k| k.code).filter(|&k| Mods::of_key(k).is_empty()).take(33).collect();
    for &k in &keys[..32] {
        ui.bind_shortcut(c, Chord::new(k, Mods::NONE), Scope::Global).unwrap();
    }
    assert!(ui.bind_shortcut(c, Chord::new(keys[32], Mods::NONE), Scope::Global).is_err());
    let mut text = String::from("brightkiln shortcuts 1\nc = ");
    text.push_str(&keys.iter().map(|&k| Chord::new(k, Mods::SHIFT).to_string()).collect::<Vec<_>>().join(", "));
    assert_eq!(ui.set_shortcuts_text(&text).map_err(|e| e.line), Err(2));
}

#[test]
fn shortcuts_text_round_trips() {
    let mut ui = Ui::new(400, 300);
    let canvas = ui.add_column(ui.root()).unwrap();
    let unnamed_scope = ui.add_column(ui.root()).unwrap();
    ui.set_scope_name(canvas, Some("canvas")).unwrap();
    let save = ui.add_command(Some("file.save")).unwrap();
    let redo = ui.add_command(Some("edit.redo")).unwrap();
    let brush = ui.add_command(Some("tool.brush")).unwrap();
    let grid = ui.add_command(Some("view.grid")).unwrap();
    let anon = ui.add_command(None).unwrap();
    ui.bind_shortcut(save, Chord::parse("primary+s").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(redo, Chord::parse("primary+shift+z").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(redo, Chord::parse("primary+y").unwrap(), Scope::Global).unwrap();
    ui.bind_shortcut(brush, Chord::parse("b").unwrap(), Scope::Widget(canvas)).unwrap();
    ui.bind_shortcut(brush, Chord::parse("f2").unwrap(), Scope::Widget(unnamed_scope)).unwrap();
    ui.bind_shortcut(anon, Chord::parse("f3").unwrap(), Scope::Global).unwrap();
    let text = ui.shortcuts_text();
    assert_eq!(
        text,
        "brightkiln shortcuts 1\nfile.save = primary+s\nedit.redo = primary+shift+z, primary+y\n\
         [canvas] tool.brush = b\nview.grid = none\n"
    );
    // Change them as a settings file would, then read it.
    let edited =
        "brightkiln shortcuts 1\n# mine\nfile.save = f12   # keys of my own\n\n[canvas] tool.brush = shift+b\n\
                  view.grid = primary+quote\n";
    ui.set_shortcuts_text(edited).unwrap();
    assert_eq!(ui.shortcuts(save).unwrap(), vec![(Chord::parse("f12").unwrap(), Scope::Global)]);
    assert_eq!(ui.shortcuts(redo).unwrap().len(), 2, "not listed: kept");
    assert_eq!(
        ui.shortcuts(brush).unwrap(),
        vec![
            (Chord::parse("f2").unwrap(), Scope::Widget(unnamed_scope)),
            (Chord::parse("shift+b").unwrap(), Scope::Widget(canvas))
        ],
        "the unnamed scope's shortcut is kept"
    );
    assert_eq!(ui.shortcuts(anon).unwrap().len(), 1);
    let again = ui.shortcuts_text();
    let mut other = Ui::new(1, 1);
    let c2 = other.add_column(other.root()).unwrap();
    other.set_scope_name(c2, Some("canvas")).unwrap();
    for n in ["file.save", "edit.redo", "tool.brush", "view.grid"] {
        other.add_command(Some(n)).unwrap();
    }
    other.set_shortcuts_text(&again).unwrap();
    assert_eq!(other.shortcuts_text(), again);
    // `none` clears.
    ui.set_shortcuts_text("brightkiln shortcuts 1\nview.grid = none\n").unwrap();
    assert_eq!(ui.shortcuts(grid), Ok(vec![]));
}

#[test]
fn shortcuts_text_errors_name_their_line_and_change_nothing() {
    let mut ui = Ui::new(400, 300);
    let w = ui.add_column(ui.root()).unwrap();
    ui.set_scope_name(w, Some("canvas")).unwrap();
    let a = ui.add_command(Some("a")).unwrap();
    let b = ui.add_command(Some("b")).unwrap();
    ui.bind_shortcut(a, Chord::parse("f1").unwrap(), Scope::Global).unwrap();
    let before = ui.shortcuts_text();
    let cases: &[(&str, usize, &str)] = &[
        ("", 0, "empty"),
        ("# only a comment\n", 0, "empty"),
        ("brightkiln shortcuts 2\n", 1, "first line"),
        ("brightkiln shortcuts 1\na f2\n", 2, "name = chords"),
        ("brightkiln shortcuts 1\nnope = f2\n", 2, "no command"),
        ("brightkiln shortcuts 1\n[other] a = f2\n", 2, "no scope"),
        ("brightkiln shortcuts 1\n[canvas a = f2\n", 2, "[name]"),
        ("brightkiln shortcuts 1\na = f2\na = f3\n", 3, "twice"),
        ("brightkiln shortcuts 1\na = f2, f2\n", 2, "twice"),
        ("brightkiln shortcuts 1\na = ctrl+\n", 2, "no key"),
        ("brightkiln shortcuts 1\na = f2\nb = f2\n", 3, "collides"),
        ("brightkiln shortcuts 1\nb = f1\n", 2, "collides"),
        ("brightkiln shortcuts 1\na = primary+s\nb = ctrl+s\n", 3, "collides"),
    ];
    for &(text, line, words) in cases {
        match ui.set_shortcuts_text(text) {
            Err(ShortcutError { line: l, message }) => {
                assert_eq!(l, line, "{text:?}: {message}");
                assert!(message.contains(words), "{text:?}: {message}");
            }
            Ok(()) => panic!("{text:?} was read"),
        }
        assert_eq!(ui.shortcuts_text(), before);
    }
    // Moving a's key to b in one text is fine (a gives it up first).
    ui.set_shortcuts_text("brightkiln shortcuts 1\na = f2\nb = f1\n").unwrap();
    assert_eq!(ui.shortcuts(b).unwrap()[0].0, Chord::parse("f1").unwrap());
    // Scope names: unique, valid, and gone with their widget.
    let w2 = ui.add_column(ui.root()).unwrap();
    assert!(ui.set_scope_name(w2, Some("canvas")).is_err());
    assert!(ui.set_scope_name(w2, Some("bad name")).is_err());
    ui.set_scope_name(w, None).unwrap();
    assert_eq!(ui.scope_name(w), None);
    ui.set_scope_name(w2, Some("canvas")).unwrap();
    ui.remove(w2).unwrap();
    assert_eq!(ui.scope_name(w2), None);
    // Hostile text: long, binary-looking, deep commas.
    let long = format!("brightkiln shortcuts 1\na = {}\n", vec!["f2"; 100_000].join(","));
    assert!(ui.set_shortcuts_text(&long).is_err());
    assert!(ui.set_shortcuts_text("brightkiln shortcuts 1\n\u{0}\u{1} = \u{2}\n").is_err());
}

#[test]
fn menus_show_the_first_global_shortcut() {
    let mut ui = Ui::new(500, 300);
    ui.set_platform(Platform::Other);
    let w = ui.add_column(ui.root()).unwrap();
    let menu = ui.add_menu(ui.root(), "M").unwrap();
    let c = ui.add_command(Some("c")).unwrap();
    ui.bind_shortcut(c, Chord::parse("f2").unwrap(), Scope::Widget(w)).unwrap();
    ui.bind_shortcut(c, Chord::parse("primary+shift+k").unwrap(), Scope::Global).unwrap();
    ui.add_menu_item(menu, "Item", Some(c)).unwrap();
    ui.open_menu(menu, 0, 0).unwrap();
    let has = |ui: &mut Ui, t: &str| {
        ui.draw_list().iter().any(|d| matches!(d, brightkiln::ui::DrawCmd::Text { text, .. } if text == t))
    };
    assert!(has(&mut ui, "Ctrl+Shift+K"));
    ui.clear_shortcuts(c).unwrap();
    ui.bind_shortcut(c, Chord::parse("f2").unwrap(), Scope::Widget(w)).unwrap();
    assert!(has(&mut ui, "F2"));
}
