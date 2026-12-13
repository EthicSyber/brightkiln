//! The C API of commands, menus, context menus and shortcuts (0.34) against the Rust one: the menu scene built
//! through C draws the same pixels and gives the same events for random input, and every call checks its handle,
//! ids, pointers and text.
#[path = "support/ui_menu_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Ui, UiEvent, UiEventKind};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{via_handle, via_handle_ref};

/// The tests of this file run one at a time, so live handle counts mean something.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn id(f: impl FnOnce(*mut u32) -> i32) -> u32 {
    let mut o = 0u32;
    assert_eq!(f(&mut o), BK_OK, "{}", last_error());
    o
}

fn last_error() -> String {
    let mut buf = [0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn text_of(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0usize;
    assert_eq!(f(null_mut(), 0, &mut n), BK_OK, "{}", last_error());
    let mut buf = vec![0u8; n];
    assert_eq!(f(buf.as_mut_ptr(), n, &mut n), BK_OK);
    String::from_utf8(buf).unwrap()
}

/// The menu scene of `support/ui_menu_scene.rs`, built through C (ids come out the same).
unsafe fn c_scene(w: u32, h: u32, scale: f32) -> *mut BkUi {
    let mut ui = null_mut();
    assert_eq!(bk_ui_new(w, h, &mut ui), BK_OK);
    assert_eq!(bk_ui_set_scale(ui, scale), BK_OK);
    assert_eq!(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER), BK_OK);
    let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
    let fit = BkUiSize { kind: BK_UI_SIZE_FIT, value: 0.0 };
    let col = id(|o| bk_ui_add_column(ui, BK_UI_ROOT, o));
    assert_eq!(bk_ui_set_size(ui, col, fill, fill), BK_OK);
    let bar = id(|o| bk_ui_add_menu_bar(ui, col, o));
    assert_eq!(bk_ui_set_size(ui, bar, fill, fit), BK_OK);
    let mut icon = Surface::new(8, 8);
    icon.fill(Color::new(250, 200, 60, 255));
    let icon = id(|o| via_handle_ref(&icon, |h__| bk_ui_register_image(ui, h__, o)));
    let mut cs = Surface::new(16, 16);
    cs.fill(Color::new(60, 90, 80, 255));
    let canvas_img = id(|o| via_handle_ref(&cs, |h__| bk_ui_register_image(ui, h__, o)));
    let canvas = id(|o| bk_ui_add_viewport(ui, col, canvas_img, o));
    assert_eq!(bk_ui_set_size(ui, canvas, fill, fill), BK_OK);
    let cmd = |name: &str| {
        let (p, n) = s(name);
        id(|o| bk_ui_command_add(ui, p, n, o))
    };
    let (new, open, save, quit, undo, redo, grid, fit_c, actual) = (
        cmd("file.new"),
        cmd("file.open"),
        cmd("file.save"),
        cmd("file.quit"),
        cmd("edit.undo"),
        cmd("edit.redo"),
        cmd("view.grid"),
        cmd("view.fit"),
        cmd("view.actual"),
    );
    assert_eq!(bk_ui_command_set_check(ui, grid, BK_UI_CHECK_CHECK, 0), BK_OK);
    assert_eq!(bk_ui_command_set_checked(ui, grid, 1), BK_OK);
    assert_eq!(bk_ui_command_set_check(ui, fit_c, BK_UI_CHECK_RADIO, 1), BK_OK);
    assert_eq!(bk_ui_command_set_check(ui, actual, BK_UI_CHECK_RADIO, 1), BK_OK);
    assert_eq!(bk_ui_command_set_checked(ui, fit_c, 1), BK_OK);
    assert_eq!(bk_ui_command_set_enabled(ui, redo, 0), BK_OK);
    for (c, k) in [
        (new, "primary+n"),
        (open, "primary+o"),
        (save, "primary+s"),
        (undo, "primary+z"),
        (redo, "primary+shift+z"),
        (redo, "primary+y"),
    ] {
        let (p, n) = s(k);
        assert_eq!(bk_ui_shortcut_bind(ui, c, p, n, 0), BK_OK);
    }
    let menu = |parent: u32, t: &str| {
        let (p, n) = s(t);
        id(|o| bk_ui_add_menu(ui, parent, p, n, o))
    };
    let item = |m: u32, t: &str, c: u32| {
        let (p, n) = s(t);
        id(|o| bk_ui_add_menu_item(ui, m, p, n, c, o))
    };
    let sep = |m: u32| id(|o| bk_ui_add_menu_separator(ui, m, o));
    let file = menu(bar, "&File");
    let it = item(file, "&New", new);
    assert_eq!(bk_ui_set_menu_icon(ui, it, icon), BK_OK);
    item(file, "&Open...", open);
    item(file, "&Save", save);
    sep(file);
    item(file, "&Quit", quit);
    let edit = menu(bar, "&Edit");
    item(edit, "&Undo", undo);
    item(edit, "&Redo", redo);
    let view = menu(bar, "&View");
    item(view, "Show &grid", grid);
    let zoom = menu(view, "&Zoom");
    item(zoom, "&Fit", fit_c);
    item(zoom, "&Actual size", actual);
    sep(view);
    let off = item(view, "Rulers", 0);
    assert_eq!(bk_ui_set_enabled(ui, off, 0), BK_OK);
    let context = menu(col, "Canvas");
    item(context, "&Undo", undo);
    sep(context);
    item(context, "Show &grid", grid);
    assert_eq!(bk_ui_set_context_menu(ui, canvas, context), BK_OK);
    ui
}

fn c_event(e: UiEvent) -> BkUiEvent {
    let (kind, data) = match e.kind {
        UiEventKind::Command { command } => (BK_UI_EVENT_COMMAND, command.0 as u64),
        UiEventKind::MenuOpened => (BK_UI_EVENT_MENU_OPENED, 0),
        UiEventKind::MenuClosed => (BK_UI_EVENT_MENU_CLOSED, 0),
        UiEventKind::Clicked => (BK_UI_EVENT_CLICKED, 0),
        UiEventKind::Back => (BK_UI_EVENT_BACK, 0),
        UiEventKind::Changed => (BK_UI_EVENT_CHANGED, 0),
        UiEventKind::Submitted => (BK_UI_EVENT_SUBMITTED, 0),
        other => panic!("unexpected {other:?}"),
    };
    BkUiEvent { widget: e.widget.0, kind, data, ascending: 0, ..Default::default() }
}

#[derive(Clone, Debug)]
enum Op {
    Move(i32, i32),
    Button(i32, bool, i32, i32),
    Key(i32, bool, u8),
    Wheel(f32, i32, i32),
}

fn op() -> impl Strategy<Value = Op> {
    let keys = prop::sample::select(vec![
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
        BK_K_G,
        BK_K_S,
        BK_K_Y,
        BK_K_MENU,
        BK_K_LALT,
        BK_K_TAB,
        BK_K_SPACE,
    ]);
    prop_oneof![
        (0i32..420, 0i32..260).prop_map(|(x, y)| Op::Move(x, y)),
        (prop::sample::select(vec![1, 3]), any::<bool>(), 0i32..420, 0i32..260)
            .prop_map(|(b, d, x, y)| Op::Button(b, d, x, y)),
        (keys, any::<bool>(), 0u8..16).prop_map(|(k, d, m)| Op::Key(k, d, m)),
        (-3.0f32..3.0, 0i32..420, 0i32..260).prop_map(|(d, x, y)| Op::Wheel(d, x, y)),
    ]
}

fn run_both(r: &mut Ui, c: *mut BkUi, op: &Op) {
    unsafe {
        let (a, b) = match *op {
            Op::Move(x, y) => (r.pointer_moved(x, y), bk_ui_pointer_moved(c, x, y)),
            Op::Button(bt, d, x, y) => (r.pointer_button(bt, d, x, y), bk_ui_pointer_button(c, bt, i32::from(d), x, y)),
            Op::Key(k, d, m) => (r.key(k, d, Mods::from_bits(m).unwrap()), bk_ui_key(c, k, i32::from(d), u32::from(m))),
            Op::Wheel(dy, x, y) => (r.pointer_wheel(0.0, dy, x, y), bk_ui_pointer_wheel(c, 0.0, dy, x, y)),
        };
        assert_eq!(i32::from(a), b, "{op:?}");
    }
}

fn c_open(c: *mut BkUi) -> Vec<u32> {
    let mut arr = [0u32; 64];
    let mut n = 0usize;
    assert_eq!(unsafe { bk_ui_open_menus(c, arr.as_mut_ptr(), arr.len(), &mut n) }, BK_OK);
    arr[..n].to_vec()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn c_menus_match_rust(ops in prop::collection::vec(op(), 1..40)) {
        let _one = one();
        let mut m = scene::menu_scene(420, 260, 1.5);
        let c = unsafe { c_scene(420, 260, 1.5) };
        for o in &ops {
            run_both(&mut m.ui, c, o);
            let open: Vec<u32> = m.ui.open_menus().iter().map(|w| w.0).collect();
            prop_assert_eq!(&open, &c_open(c));
            let mut hl = 0u32;
            unsafe { bk_ui_menu_highlight(c, &mut hl) };
            prop_assert_eq!(m.ui.menu_highlight().map_or(0, |w| w.0), hl);
            loop {
                let mut e = BkUiEvent::default();
                let got = unsafe { bk_ui_poll(c, &mut e) };
                match m.ui.poll() {
                    Some(re) => {
                        prop_assert_eq!(got, 1);
                        prop_assert_eq!(c_event(re), e);
                    }
                    None => {
                        prop_assert_eq!(got, 0);
                        break;
                    }
                }
            }
        }
        for cmd in 1..=9u32 {
            let rc = brightkiln::ui::CommandId(cmd);
            prop_assert_eq!(i32::from(m.ui.command_checked(rc).unwrap()), unsafe { bk_ui_command_checked(c, cmd) });
        }
        let a = scene::shot(&mut m.ui);
        let mut b = Surface::new(420, 260);
        b.fill(Color::new(16, 18, 26, 255));
        prop_assert_eq!(unsafe { via_handle(&mut b, |h__| bk_ui_draw(c, h__)) }, BK_OK);
        prop_assert!(a.as_bytes() == b.as_bytes(), "pixels differ");
        prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    }
}

#[test]
fn c_calls_give_the_rust_answers() {
    let _one = one();
    unsafe {
        let ui = c_scene(600, 400, 1.0);
        let m = scene::menu_scene(600, 400, 1.0);
        // Commands.
        let mut n = 0u32;
        assert_eq!(bk_ui_command_count(ui, &mut n), BK_OK);
        assert_eq!(n, 10, "nine named, and the Rulers item's own");
        let (p, l) = s("view.grid");
        let mut c = 0u32;
        assert_eq!(bk_ui_command_find(ui, p, l, &mut c), 1);
        assert_eq!(c, m.grid.0);
        let (p, l) = s("nope");
        assert_eq!(bk_ui_command_find(ui, p, l, &mut c), 0);
        assert_eq!(text_of(|b, cap, len| bk_ui_command_name(ui, 3, b, cap, len)), "file.save");
        let anon = id(|o| bk_ui_command_add(ui, null(), 0, o));
        assert_eq!(text_of(|b, cap, len| bk_ui_command_name(ui, anon, b, cap, len)), "");
        let (mut k, mut g) = (9u32, 9u32);
        assert_eq!(bk_ui_command_check(ui, m.fit.0, &mut k, &mut g), BK_OK);
        assert_eq!((k, g), (BK_UI_CHECK_RADIO, 1));
        assert_eq!(bk_ui_command_enabled(ui, m.redo.0), 0);
        assert_eq!(bk_ui_command_checked(ui, m.grid.0), 1);
        let mut pl = 9u32;
        assert_eq!(bk_ui_platform(ui, &mut pl), BK_OK);
        assert_eq!(pl, BK_UI_PLATFORM_OTHER);
        // Shortcuts.
        let mut sc = 0u32;
        assert_eq!(bk_ui_shortcut_count(ui, m.redo.0, &mut sc), BK_OK);
        assert_eq!(sc, 2);
        let mut scope = 9u32;
        let t = text_of(|b, cap, len| bk_ui_shortcut_get(ui, m.redo.0, 1, b, cap, len, &mut scope));
        assert_eq!((t.as_str(), scope), ("primary+y", 0));
        let (p, l) = s("primary+shift+z");
        assert_eq!(text_of(|b, cap, len| bk_ui_shortcut_label(ui, p, l, b, cap, len)), "Ctrl+Shift+Z");
        let rt = m.ui.shortcuts_text();
        assert_eq!(text_of(|b, cap, len| bk_ui_shortcuts_text(ui, b, cap, len)), rt);
        let (p, l) = s("brightkiln shortcuts 1\nfile.save = f2\nfile.new = f2\n");
        let mut line = 0u32;
        assert_eq!(bk_ui_set_shortcuts_text(ui, p, l, &mut line), BK_ERR_INVALID);
        assert_eq!(line, 3);
        assert!(last_error().contains("collides"), "{}", last_error());
        let (p, l) = s("brightkiln shortcuts 1\nfile.save = f2\n");
        assert_eq!(bk_ui_set_shortcuts_text(ui, p, l, null_mut()), BK_OK);
        let (p, l) = s("f2");
        assert_eq!(bk_ui_shortcut_bind(ui, m.new.0, p, l, 0), BK_ERR_INVALID);
        assert!(last_error().contains("file.save"), "{}", last_error());
        assert_eq!(bk_ui_shortcut_unbind(ui, m.save.0, p, l, 0), 1);
        assert_eq!(bk_ui_shortcut_unbind(ui, m.save.0, p, l, 0), 0);
        assert_eq!(bk_ui_shortcut_clear(ui, m.redo.0), BK_OK);
        let (p, l) = s("canvas");
        assert_eq!(bk_ui_set_scope_name(ui, m.canvas.0, p, l), BK_OK);
        assert_eq!(text_of(|b, cap, len| bk_ui_scope_name(ui, m.canvas.0, b, cap, len)), "canvas");
        let (p, l) = s("b");
        assert_eq!(bk_ui_shortcut_bind(ui, m.grid.0, p, l, m.canvas.0), BK_OK);
        // Menus.
        let mut w = 0u32;
        assert_eq!(bk_ui_menu_item_command(ui, m.file.0 + 3, &mut w), BK_OK);
        assert_eq!(w, m.save.0);
        assert_eq!(bk_ui_menu_icon(ui, m.file.0 + 1, &mut w), BK_OK);
        assert_eq!(w, 1);
        assert_eq!(bk_ui_context_menu(ui, m.canvas.0, &mut w), BK_OK);
        assert_eq!(w, m.context.0);
        let mut kind = 0u32;
        assert_eq!(bk_ui_kind(ui, m.bar.0, &mut kind), BK_OK);
        assert_eq!(kind, BK_UI_KIND_MENU_BAR);
        assert_eq!(bk_ui_kind(ui, m.file.0 + 4, &mut kind), BK_OK);
        assert_eq!(kind, BK_UI_KIND_MENU_SEPARATOR);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_layout(ui), BK_OK);
        assert_eq!(bk_ui_menu_title_rect(ui, m.file.0, &mut r), 1);
        assert_eq!(bk_ui_menu_popup_rect(ui, m.file.0, &mut r), 0);
        assert_eq!(bk_ui_open_menu(ui, m.context.0, 50, 60), BK_OK);
        assert_eq!(bk_ui_menu_popup_rect(ui, m.context.0, &mut r), 1);
        assert_eq!((r.x, r.y), (50, 60));
        assert_eq!(bk_ui_menu_row_rect(ui, m.context.0 + 1, &mut r), 1);
        assert_eq!(bk_ui_menus_active(ui), 1);
        assert_eq!(bk_ui_menu_target(ui, m.context.0, &mut w), BK_OK);
        assert_eq!(w, 0, "opened from code: no target");
        assert_eq!(bk_ui_close_menus(ui), BK_OK);
        assert_eq!(bk_ui_menus_active(ui), 0);
        assert_eq!(bk_ui_free(ui), BK_OK);
    }
}

#[test]
fn bad_calls_fail_cleanly() {
    let _one = one();
    unsafe {
        let before = bk_ui_live_handles();
        let ui = c_scene(300, 200, 1.0);
        let (p, l) = s("x");
        let mut o = 0u32;
        // Null and freed handles, null outputs.
        assert_eq!(bk_ui_command_add(null_mut(), p, l, &mut o), BK_ERR_NULL);
        assert_eq!(bk_ui_command_add(ui, p, l, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_menus_active(null()), BK_ERR_NULL);
        assert_eq!(bk_ui_open_menus(ui, null_mut(), 4, &mut 0usize), BK_ERR_NULL);
        // Bad ids and values.
        assert_eq!(bk_ui_command_set_enabled(ui, 0, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_command_set_enabled(ui, 999, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_command_set_check(ui, 1, 7, 0), BK_ERR_INVALID);
        assert_eq!(bk_ui_command_set_checked(ui, 1, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_platform(ui, 2), BK_ERR_INVALID);
        let (bp, bl) = s("ctrl+nokey");
        assert_eq!(bk_ui_shortcut_bind(ui, 1, bp, bl, 0), BK_ERR_INVALID);
        let (gp, gl) = s("f9");
        assert_eq!(bk_ui_shortcut_bind(ui, 1, gp, gl, 9999), BK_ERR_INVALID);
        assert_eq!(bk_ui_shortcut_bind(ui, 1, null(), 3, 0), BK_ERR_NULL);
        let bad = [0xffu8, 0xfe];
        assert_eq!(bk_ui_shortcut_bind(ui, 1, bad.as_ptr() as *const c_char, 2, 0), BK_ERR_INVALID);
        assert_eq!(bk_ui_shortcut_get(ui, 1, 99, null_mut(), 0, &mut 0usize, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_menu_item(ui, BK_UI_ROOT, p, l, 0, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_menu_item(ui, 5, p, l, 999, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_menu(ui, 999, p, l, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_open_menu(ui, BK_UI_ROOT, 0, 0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_context_menu(ui, BK_UI_ROOT, 2), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_menu_icon(ui, 6, 999), BK_ERR_INVALID);
        assert_eq!(bk_ui_menu_item_command(ui, BK_UI_ROOT, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_menu_title_rect(ui, 999, &mut BkUiRect::default()), BK_ERR_INVALID);
        let (sp, sl) = s("bad name");
        assert_eq!(bk_ui_set_scope_name(ui, 2, sp, sl), BK_ERR_INVALID);
        // A huge shortcuts text, then a freed handle.
        let long = format!("brightkiln shortcuts 1\n{}", "file.save = f2\n".repeat(50_000));
        let (lp, ll) = s(&long);
        assert_eq!(bk_ui_set_shortcuts_text(ui, lp, ll, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_ui_free(ui), BK_OK);
        assert_eq!(bk_ui_command_add(ui, p, l, &mut o), BK_ERR_HANDLE);
        assert_eq!(bk_ui_open_menu(ui, 1, 0, 0), BK_ERR_HANDLE);
        assert_eq!(bk_ui_live_handles(), before);
    }
}
