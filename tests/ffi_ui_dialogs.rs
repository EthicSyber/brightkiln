//! The C API of modal dialogs (0.34) against the Rust one: the dialog scene built through C draws the same
//! pixels and gives the same events for random input (dialogs opened, stacked and closed among the events), and every
//! call checks its handle, ids, pointers and text.
#[path = "support/ui_dialog_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Buttons, Ui, UiEvent, UiEventKind, WidgetId};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::via_handle;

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

/// The dialog scene of `support/ui_dialog_scene.rs`, built through C (ids come out the same).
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
    let cmd = |name: &str| {
        let (p, n) = s(name);
        id(|o| bk_ui_command_add(ui, p, n, o))
    };
    let (save, defaults) = (cmd("file.save"), cmd("dialog.defaults"));
    let (p, n) = s("&File");
    let file = id(|o| bk_ui_add_menu(ui, bar, p, n, o));
    let (p, n) = s("&Save");
    id(|o| bk_ui_add_menu_item(ui, file, p, n, save, o));
    let row = id(|o| bk_ui_add_row(ui, col, o));
    let (p, n) = s("Save");
    id(|o| bk_ui_add_button(ui, row, p, n, o));
    let (p, n) = s("untitled");
    id(|o| bk_ui_add_text_input(ui, row, p, n, o));
    let list = id(|o| bk_ui_add_scroll(ui, col, o));
    assert_eq!(bk_ui_set_size(ui, list, fill, fill), BK_OK);
    for i in 0..40 {
        let t = format!("Line {i}");
        let (p, n) = s(&t);
        id(|o| bk_ui_add_label(ui, list, p, n, o));
    }
    let (p, n) = s("Settings");
    let dialog = id(|o| bk_ui_add_dialog(ui, p, n, o));
    let body = id(|o| bk_ui_dialog_body(ui, dialog, o));
    let (p, n) = s("Name of the layer:");
    id(|o| bk_ui_add_label(ui, body, p, n, o));
    let (p, n) = s("Layer 1");
    let field = id(|o| bk_ui_add_text_input(ui, body, p, n, o));
    let (p, n) = s("Visible");
    id(|o| bk_ui_add_checkbox(ui, body, p, n, 1, o));
    let (p, n) = s("OK");
    let ok = id(|o| bk_ui_add_dialog_button(ui, dialog, p, n, 1, o));
    let (p, n) = s("Cancel");
    id(|o| bk_ui_add_dialog_button(ui, dialog, p, n, 2, o));
    assert_eq!(bk_ui_set_dialog_default(ui, dialog, ok), BK_OK);
    assert_eq!(bk_ui_set_dialog_cancel(ui, dialog, 1, 2), BK_OK);
    let (p, n) = s("Field");
    let field_menu = id(|o| bk_ui_add_menu(ui, body, p, n, o));
    let (p, n) = s("&Defaults");
    id(|o| bk_ui_add_menu_item(ui, field_menu, p, n, defaults, o));
    assert_eq!(bk_ui_set_context_menu(ui, field, field_menu), BK_OK);
    let (p, n) = s("primary+s");
    assert_eq!(bk_ui_shortcut_bind(ui, save, p, n, 0), BK_OK);
    let (p, n) = s("primary+d");
    assert_eq!(bk_ui_shortcut_bind(ui, defaults, p, n, dialog), BK_OK);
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
        UiEventKind::Scrolled => (BK_UI_EVENT_SCROLLED, 0),
        UiEventKind::DialogClosed { result } => (BK_UI_EVENT_DIALOG_CLOSED, result as u64),
        UiEventKind::DialogResponse { result } => (BK_UI_EVENT_DIALOG_RESPONSE, result as u64),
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
    Text(&'static str),
    Open,
    Question(u8),
    Close(u32),
    Hold(bool),
}

fn op() -> impl Strategy<Value = Op> {
    let keys = prop::sample::select(vec![
        BK_K_TAB,
        BK_K_RETURN,
        BK_K_KP_ENTER,
        BK_K_ESCAPE,
        BK_K_SPACE,
        BK_K_DOWN,
        BK_K_UP,
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_F10,
        BK_K_MENU,
        BK_K_F,
        BK_K_S,
        BK_K_D,
        BK_K_A,
        BK_K_LALT,
    ]);
    prop_oneof![
        3 => (0i32..420, 0i32..300).prop_map(|(x, y)| Op::Move(x, y)),
        3 => (prop::sample::select(vec![1, 3]), any::<bool>(), 0i32..420, 0i32..300)
            .prop_map(|(b, d, x, y)| Op::Button(b, d, x, y)),
        4 => (keys, any::<bool>(), 0u8..16).prop_map(|(k, d, m)| Op::Key(k, d, m)),
        1 => (-3.0f32..3.0, 0i32..420, 0i32..300).prop_map(|(d, x, y)| Op::Wheel(d, x, y)),
        1 => prop::sample::select(vec!["a", "Bé"]).prop_map(Op::Text),
        2 => Just(Op::Open),
        1 => (0u8..4).prop_map(Op::Question),
        1 => (0u32..5).prop_map(Op::Close),
        1 => any::<bool>().prop_map(Op::Hold),
    ]
}

const BUTTONS: [(Buttons, u32); 4] = [
    (Buttons::Ok, BK_UI_BUTTONS_OK),
    (Buttons::OkCancel, BK_UI_BUTTONS_OK_CANCEL),
    (Buttons::YesNo, BK_UI_BUTTONS_YES_NO),
    (Buttons::YesNoCancel, BK_UI_BUTTONS_YES_NO_CANCEL),
];

fn run_both(r: &mut Ui, c: *mut BkUi, dialog: WidgetId, op: &Op) {
    unsafe {
        let (a, b) = match *op {
            Op::Move(x, y) => (i32::from(r.pointer_moved(x, y)), bk_ui_pointer_moved(c, x, y)),
            Op::Button(bt, d, x, y) => {
                (i32::from(r.pointer_button(bt, d, x, y)), bk_ui_pointer_button(c, bt, i32::from(d), x, y))
            }
            Op::Key(k, d, m) => {
                (i32::from(r.key(k, d, Mods::from_bits(m).unwrap())), bk_ui_key(c, k, i32::from(d), u32::from(m)))
            }
            Op::Wheel(dy, x, y) => (i32::from(r.pointer_wheel(0.0, dy, x, y)), bk_ui_pointer_wheel(c, 0.0, dy, x, y)),
            Op::Text(t) => {
                let (p, n) = s(t);
                (i32::from(r.type_text(t)), bk_ui_type_text(c, p, n))
            }
            Op::Open => (i32::from(r.open_dialog(dialog).is_ok()), i32::from(bk_ui_open_dialog(c, dialog.0) == BK_OK)),
            Op::Question(k) => {
                let (rb, cb) = BUTTONS[k as usize];
                let rid = r.question_dialog("Sure?", "Really\ndo it?", rb).unwrap();
                let (tp, tn) = s("Sure?");
                let (qp, qn) = s("Really\ndo it?");
                let cid = id(|o| bk_ui_question_dialog(c, tp, tn, qp, qn, cb, o));
                (rid.0 as i32, cid as i32)
            }
            Op::Close(result) => {
                let top = r.dialogs().last().copied();
                match top {
                    Some(d) => (
                        i32::from(r.close_dialog(d, result).is_ok()),
                        i32::from(bk_ui_close_dialog(c, d.0, result) == BK_OK),
                    ),
                    None => (
                        i32::from(r.close_dialog(dialog, result).is_ok()),
                        i32::from(bk_ui_close_dialog(c, dialog.0, result) == BK_OK),
                    ),
                }
            }
            Op::Hold(on) => {
                r.set_dialog_hold(dialog, on).unwrap();
                (BK_OK, bk_ui_set_dialog_hold(c, dialog.0, u32::from(on)))
            }
        };
        assert_eq!(a, b, "{op:?}");
    }
}

fn c_dialogs(c: *mut BkUi) -> Vec<u32> {
    let mut arr = [0u32; 64];
    let mut n = 0usize;
    assert_eq!(unsafe { bk_ui_dialogs(c, arr.as_mut_ptr(), arr.len(), &mut n) }, BK_OK);
    arr[..n].to_vec()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn c_dialogs_match_rust(ops in prop::collection::vec(op(), 1..40)) {
        let _one = one();
        let mut m = scene::dialog_scene(420, 300, 1.5);
        let c = unsafe { c_scene(420, 300, 1.5) };
        for o in &ops {
            run_both(&mut m.ui, c, m.dialog, o);
            let open: Vec<u32> = m.ui.dialogs().iter().map(|w| w.0).collect();
            prop_assert_eq!(&open, &c_dialogs(c));
            let mut f = 0u32;
            unsafe { bk_ui_focused(c, &mut f) };
            prop_assert_eq!(m.ui.focused().map_or(0, |w| w.0), f);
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
        let a = scene::shot(&mut m.ui);
        let mut b = Surface::new(420, 300);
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
        let ui = c_scene(640, 400, 1.0);
        let m = scene::dialog_scene(640, 400, 1.0);
        let d = m.dialog.0;
        let mut w = 0u32;
        assert_eq!(bk_ui_dialog_body(ui, d, &mut w), BK_OK);
        assert_eq!(w, m.body.0);
        assert_eq!(bk_ui_dialog_button_row(ui, d, &mut w), BK_OK);
        assert_eq!(w, m.ui.dialog_button_row(m.dialog).unwrap().0);
        let mut r = 0u32;
        assert_eq!(bk_ui_dialog_button_result(ui, m.cancel.0, &mut r), 1);
        assert_eq!(r, 2);
        assert_eq!(bk_ui_dialog_button_result(ui, m.save_button.0, &mut r), 0);
        assert_eq!(bk_ui_dialog_default(ui, d, &mut w), BK_OK);
        assert_eq!(w, m.ok.0);
        assert_eq!(bk_ui_dialog_cancel(ui, d, &mut r), 1);
        assert_eq!(r, 2);
        assert_eq!(bk_ui_set_dialog_cancel(ui, d, 0, 0), BK_OK);
        assert_eq!(bk_ui_dialog_cancel(ui, d, &mut r), 0);
        assert_eq!(bk_ui_set_dialog_default(ui, d, 0), BK_OK);
        assert_eq!(bk_ui_dialog_default(ui, d, &mut w), BK_OK);
        assert_eq!(w, 0);
        assert_eq!(bk_ui_dialog_hold(ui, d), 0);
        assert_eq!(bk_ui_set_dialog_hold(ui, d, 1), BK_OK);
        assert_eq!(bk_ui_dialog_hold(ui, d), 1);
        let mut kind = 0u32;
        assert_eq!(bk_ui_kind(ui, d, &mut kind), BK_OK);
        assert_eq!(kind, BK_UI_KIND_DIALOG);
        assert_eq!(bk_ui_is_dialog_open(ui, d), 0);
        assert_eq!(bk_ui_open_dialog(ui, d), BK_OK);
        assert_eq!(bk_ui_is_dialog_open(ui, d), 1);
        assert_eq!(bk_ui_focused(ui, &mut w), 1);
        assert_eq!(w, m.field.0);
        // A holding dialog answers Escape with a response... once its cancel result is set again.
        assert_eq!(bk_ui_set_dialog_cancel(ui, d, 1, 7), BK_OK);
        assert_eq!(bk_ui_key(ui, BK_K_ESCAPE, 1, 0), 1);
        let mut e = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!((e.widget, e.kind, e.data), (d, BK_UI_EVENT_DIALOG_RESPONSE, 7));
        assert_eq!(bk_ui_close_dialog(ui, d, 0x1234_5678), BK_OK);
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!((e.widget, e.kind, e.data), (d, BK_UI_EVENT_DIALOG_CLOSED, 0x1234_5678));
        // Built-ins.
        let (tp, tn) = s("Note");
        let (mp, mn) = s("Saved.");
        let q = id(|o| bk_ui_message_dialog(ui, tp, tn, mp, mn, o));
        let mut arr = [0u32; 4];
        let mut n = 0usize;
        assert_eq!(bk_ui_dialogs(ui, arr.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!(&arr[..n], &[q]);
        assert_eq!(bk_ui_key(ui, BK_K_RETURN, 1, 0), 1);
        let mut clicked = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut clicked), 1);
        assert_eq!(clicked.kind, BK_UI_EVENT_CLICKED);
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!((e.widget, e.kind, e.data), (q, BK_UI_EVENT_DIALOG_CLOSED, u64::from(BK_UI_ANSWER_OK)));
        assert_eq!(bk_ui_open_dialog(ui, q), BK_ERR_INVALID, "a built-in dialog is gone once closed");
        let q = id(|o| bk_ui_question_dialog(ui, tp, tn, mp, mn, BK_UI_BUTTONS_YES_NO_CANCEL, o));
        assert_eq!(bk_ui_key(ui, BK_K_ESCAPE, 1, 0), 1);
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!((e.widget, e.data), (q, u64::from(BK_UI_ANSWER_CANCEL)));
        // The theme's new parts.
        let mut t = BkUiTheme::default();
        assert_eq!(bk_ui_theme(ui, &mut t), BK_OK);
        assert_eq!(t.dim, 0x0000_0066);
        assert_eq!(t.dialog.padding.left, 12.0);
        t.dim = 0xff00_0080;
        assert_eq!(bk_ui_set_theme(ui, &t), BK_OK);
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
        let d = scene::dialog_scene(300, 200, 1.0).dialog.0;
        assert_eq!(bk_ui_kind(ui, d, &mut o), BK_OK);
        assert_eq!(o, BK_UI_KIND_DIALOG);
        // Null handles and outputs, bad text.
        assert_eq!(bk_ui_add_dialog(null_mut(), p, l, &mut o), BK_ERR_NULL);
        assert_eq!(bk_ui_add_dialog(ui, p, l, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_add_dialog(ui, null(), 3, &mut o), BK_ERR_NULL);
        let bad = [0xffu8, 0xfe];
        assert_eq!(bk_ui_add_dialog(ui, bad.as_ptr() as *const c_char, 2, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_dialog_body(ui, d, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_dialogs(ui, null_mut(), 4, &mut 0usize), BK_ERR_NULL);
        assert_eq!(bk_ui_dialog_cancel(ui, d, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_message_dialog(ui, p, l, null(), 1, &mut o), BK_ERR_NULL);
        // Bad ids and values.
        assert_eq!(bk_ui_dialog_body(ui, BK_UI_ROOT, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_dialog_body(ui, 99_999, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_open_dialog(ui, BK_UI_ROOT), BK_ERR_INVALID);
        assert_eq!(bk_ui_close_dialog(ui, d, 1), BK_ERR_INVALID, "not open");
        assert_eq!(bk_ui_add_dialog_button(ui, BK_UI_ROOT, p, l, 1, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_dialog_default(ui, d, 2), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_dialog_default(ui, d, 99_999), BK_ERR_INVALID);
        assert_eq!(bk_ui_question_dialog(ui, p, l, p, l, 4, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_dialogs(ui, null_mut(), 0, &mut 0usize), BK_OK);
        assert_eq!(bk_ui_dialog_button_result(ui, 99_999, &mut o), BK_ERR_INVALID);
        // Removing the body is refused; removing the open dialog closes it quietly.
        let mut body = 0u32;
        assert_eq!(bk_ui_dialog_body(ui, d, &mut body), BK_OK);
        assert_eq!(bk_ui_remove(ui, body), BK_ERR_INVALID);
        assert_eq!(bk_ui_open_dialog(ui, d), BK_OK);
        assert_eq!(bk_ui_remove(ui, d), BK_OK);
        let mut n = 9usize;
        assert_eq!(bk_ui_dialogs(ui, null_mut(), 0, &mut n), BK_OK);
        assert_eq!(n, 0);
        assert_eq!(bk_ui_poll(ui, &mut BkUiEvent::default()), 0);
        // Huge text, then a freed handle.
        let long = "W".repeat(200_000);
        let (lp, ll) = s(&long);
        let q = id(|o| bk_ui_question_dialog(ui, lp, ll, lp, ll, BK_UI_BUTTONS_OK, o));
        let mut out = Surface::new(300, 200);
        assert_eq!(via_handle(&mut out, |h__| bk_ui_draw(ui, h__)), BK_OK);
        assert_eq!(bk_ui_close_dialog(ui, q, 0), BK_OK);
        assert_eq!(bk_ui_free(ui), BK_OK);
        assert_eq!(bk_ui_open_dialog(ui, d), BK_ERR_HANDLE);
        assert_eq!(bk_ui_add_dialog(ui, p, l, &mut o), BK_ERR_HANDLE);
        assert_eq!(bk_ui_live_handles(), before);
    }
}
