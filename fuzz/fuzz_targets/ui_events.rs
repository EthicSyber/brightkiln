#![no_main]
//! Event sequences on the UI's menus (0.34 3b1; dialogs, the colour picker and the thumbnail grid join in 3b2 and
//! 3b3): a menu bar with submenus, a context menu, commands and shortcuts, driven by fuzzed pointer moves, buttons,
//! the wheel, keys with modifiers, typed text, and changes from code (opening menus, removing, hiding and disabling
//! widgets and commands, the scale, the viewport, the platform). Nothing may panic, and after every step the open
//! menus are live menus inside the viewport, the highlight is a row of the innermost one, and the focus is a live
//! widget; the UI is drawn every few steps.
use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Chord, CommandCheck, CommandId, Platform, Scope, Size, Ui, WidgetId, WidgetKind};
use brightkiln::Surface;
use libfuzzer_sys::fuzz_target;

const KEYS: [i32; 20] = [
    BK_K_F10,
    BK_K_DOWN,
    BK_K_UP,
    BK_K_LEFT,
    BK_K_RIGHT,
    BK_K_RETURN,
    BK_K_ESCAPE,
    BK_K_HOME,
    BK_K_END,
    BK_K_F,
    BK_K_E,
    BK_K_V,
    BK_K_Z,
    BK_K_A,
    BK_K_S,
    BK_K_MENU,
    BK_K_LALT,
    BK_K_TAB,
    BK_K_SPACE,
    BK_K_F2,
];

fn build() -> (Ui, Vec<WidgetId>, Vec<CommandId>) {
    let mut ui = Ui::new(320, 240);
    ui.set_platform(Platform::Other);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let bar = ui.add_menu_bar(col).unwrap();
    let input = ui.add_text_input(col, "").unwrap();
    let img = ui.register_image(&Surface::new(4, 4)).unwrap();
    let port = ui.add_viewport(col, img).unwrap();
    ui.set_size(port, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let cmds: Vec<CommandId> = (0..6).map(|i| ui.add_command(Some(&format!("c{i}"))).unwrap()).collect();
    ui.set_command_check(cmds[1], CommandCheck::Check).unwrap();
    ui.set_command_check(cmds[2], CommandCheck::Radio(1)).unwrap();
    ui.set_command_check(cmds[3], CommandCheck::Radio(1)).unwrap();
    for (c, k) in [(0, "primary+s"), (1, "g"), (4, "primary+z"), (5, "f2")] {
        ui.bind_shortcut(cmds[c], Chord::parse(k).unwrap(), Scope::Global).unwrap();
    }
    ui.bind_shortcut(cmds[2], Chord::parse("a").unwrap(), Scope::Widget(port)).unwrap();
    let mut ws = vec![col, bar, input, port];
    let mut menu = |ui: &mut Ui, parent, title: &str, items: &[(&str, Option<usize>)]| {
        let m = ui.add_menu(parent, title).unwrap();
        ws.push(m);
        for &(t, c) in items {
            let w = if t == "-" { ui.add_menu_separator(m) } else { ui.add_menu_item(m, t, c.map(|i| cmds[i])) };
            ws.push(w.unwrap());
        }
        m
    };
    let file = menu(&mut ui, bar, "&File", &[("&Save", Some(0)), ("-", None), ("&Quit", None)]);
    let sub = menu(&mut ui, file, "&Sub", &[("&A one", Some(2)), ("&B two", Some(3))]);
    menu(&mut ui, sub, "&Deeper", &[("&Z", Some(5))]);
    menu(&mut ui, bar, "&Edit", &[("&Undo", Some(4)), ("&Grid", Some(1)), ("-", None), ("-", None)]);
    menu(&mut ui, bar, "&Empty", &[]);
    let long: Vec<(&str, Option<usize>)> = (0..60).map(|_| ("Row", None)).collect();
    menu(&mut ui, bar, "&Long", &long);
    let ctx = menu(&mut ui, col, "Context", &[("&Undo", Some(4)), ("&Grid", Some(1))]);
    ui.set_context_menu(port, Some(ctx)).unwrap();
    (ui, ws, cmds)
}

fn check(ui: &Ui) {
    let (vw, vh) = ui.viewport();
    let open = ui.open_menus();
    for &m in &open {
        assert_eq!(ui.kind(m), Some(WidgetKind::Menu));
        let r = ui.menu_popup_rect(m).expect("an open menu has a place");
        if vw > 0 && vh > 0 {
            assert!(r.x >= 0 && r.y >= 0, "{r:?}");
            assert!(
                r.x as i64 + r.w as i64 <= vw as i64 + 1 && r.y as i64 + r.h as i64 <= vh as i64 + 1,
                "{r:?} in {vw}x{vh}"
            );
        }
    }
    if let Some(h) = ui.menu_highlight() {
        assert_eq!(ui.parent(h), open.last().copied());
    }
    if let Some(f) = ui.focused() {
        assert!(ui.contains(f));
    }
}

fuzz_target!(|data: &[u8]| {
    let (mut ui, ws, cmds) = build();
    let mut surface = Surface::new(64, 48);
    for (n, op) in data.chunks(4).enumerate() {
        let b = |i: usize| op.get(i).copied().unwrap_or(0);
        let (x, y) = (b(1) as i32 * 2 - 40, b(2) as i32 * 2 - 40);
        match b(0) % 16 {
            0..=2 => {
                ui.pointer_moved(x, y);
            }
            3 | 4 => {
                ui.pointer_button(if b(3) & 1 == 0 { 1 } else { 3 }, b(0) & 16 == 0, x, y);
            }
            5..=8 => {
                let k = KEYS[b(1) as usize % KEYS.len()];
                ui.key(k, b(3) & 1 == 0, Mods::from_bits(b(2) & 15).unwrap());
            }
            9 => {
                ui.pointer_wheel(0.0, b(1) as f32 - 128.0, x, y);
            }
            10 => {
                ui.type_text("x");
            }
            11 => {
                let w = ws[b(1) as usize % ws.len()];
                let _ = match b(2) % 4 {
                    0 => ui.set_visible(w, b(3) & 1 == 0),
                    1 => ui.set_enabled(w, b(3) & 1 == 0),
                    2 if b(3) == 255 => ui.remove(w),
                    _ => ui.open_menu(w, x, y),
                };
            }
            12 => {
                let c = cmds[b(1) as usize % cmds.len()];
                let _ = ui.set_command_enabled(c, b(2) & 1 == 0);
            }
            13 => {
                let _ = ui.set_scale([1.0, 1.5, 2.0, 0.25, 16.0][b(1) as usize % 5]);
            }
            14 => {
                ui.set_viewport(b(1) as u32 * 3, b(2) as u32 * 2);
            }
            _ => {
                ui.set_platform(if b(1) & 1 == 0 { Platform::Mac } else { Platform::Other });
                if b(2) & 1 == 0 {
                    ui.close_menus();
                }
            }
        }
        ui.layout();
        check(&ui);
        while ui.poll().is_some() {}
        if n % 8 == 7 {
            ui.draw(&mut surface);
        }
    }
    ui.draw(&mut surface);
});
