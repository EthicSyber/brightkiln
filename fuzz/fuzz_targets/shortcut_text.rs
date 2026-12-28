#![no_main]
//! Shortcuts text and chord text (0.34): reading never panics; a chord that reads writes back to the same chord;
//! shortcuts text that reads writes back text that reads the same into another UI with the same commands and scopes;
//! and a refused text changes nothing. The first byte picks the kind (even: shortcuts text, odd: one chord, whose
//! keys are then pressed on a UI holding it).
use brightkiln::actions::Mods;
use brightkiln::ui::{Chord, Platform, Scope, Ui};
use libfuzzer_sys::fuzz_target;

fn ui() -> Ui {
    let mut ui = Ui::new(200, 100);
    let a = ui.add_column(ui.root()).unwrap();
    let b = ui.add_column(a).unwrap();
    ui.set_scope_name(a, Some("canvas")).unwrap();
    ui.set_scope_name(b, Some("inner")).unwrap();
    for n in ["file.save", "edit.undo", "edit.redo", "tool.brush", "view.grid"] {
        ui.add_command(Some(n)).unwrap();
    }
    let c = ui.add_command(None).unwrap();
    ui.bind_shortcut(c, Chord::parse("f9").unwrap(), Scope::Widget(b)).unwrap();
    ui
}

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let Ok(text) = std::str::from_utf8(data) else { return };
    if first % 2 == 1 {
        let Ok(c) = Chord::parse(text) else { return };
        assert_eq!(Chord::parse(&c.to_string()), Ok(c));
        for p in [Platform::Mac, Platform::Other] {
            let _ = c.label(p);
        }
        let mut u = ui();
        u.set_platform(if first & 2 == 0 { Platform::Mac } else { Platform::Other });
        let id = u.command("view.grid").unwrap();
        u.bind_shortcut(id, c, Scope::Global).unwrap();
        let mods = Mods::from_bits(u32::from(first >> 4)).unwrap_or(Mods::NONE);
        u.key(c.key, true, mods);
        u.key(c.key, false, mods);
        return;
    }
    let mut u = ui();
    let before = u.shortcuts_text();
    match u.set_shortcuts_text(text) {
        Err(_) => assert_eq!(u.shortcuts_text(), before, "a refused text changed nothing"),
        Ok(()) => {
            let written = u.shortcuts_text();
            let mut v = ui();
            v.set_shortcuts_text(&written).expect("written text reads");
            assert_eq!(v.shortcuts_text(), written);
        }
    }
});
