//! The C API of the colour picker, recent colours, the colour dialog and the images the UI owns (0.34) against
//! the Rust one: the picker scene built through C draws the same pixels and gives the same events and colours for
//! random input, owned images read back through C as Rust gives them, and every call checks its handle, ids,
//! pointers and values.
#[path = "support/ui_picker_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{ImageId, PickerPart, Ui, UiEvent, UiEventKind, WidgetId};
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

/// The picker scene of `support/ui_picker_scene.rs`, built through C (ids come out the same).
unsafe fn c_scene(w: u32, h: u32, scale: f32) -> *mut BkUi {
    let mut ui = null_mut();
    assert_eq!(bk_ui_new(w, h, &mut ui), BK_OK);
    assert_eq!(bk_ui_set_scale(ui, scale), BK_OK);
    assert_eq!(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER), BK_OK);
    let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
    let row = id(|o| bk_ui_add_row(ui, BK_UI_ROOT, o));
    assert_eq!(bk_ui_set_size(ui, row, fill, fill), BK_OK);
    assert_eq!(bk_ui_set_gap(ui, row, 12.0), BK_OK);
    assert_eq!(bk_ui_set_align(ui, row, BK_UI_ALIGN_START), BK_OK);
    let c = [65535u16, 32768, 0, 49152];
    let p = id(|o| bk_ui_add_color_picker(ui, row, c.as_ptr(), 16, o));
    let presets: Vec<u32> = scene::PRESETS.iter().map(|c| c.to_u32()).collect();
    assert_eq!(bk_ui_set_color_picker_swatches(ui, p, presets.as_ptr(), presets.len()), BK_OK);
    let (t, n) = s("Pick...");
    id(|o| bk_ui_add_button(ui, row, t, n, o));
    let recent: Vec<u16> = scene::RECENT.iter().flatten().copied().collect();
    assert_eq!(bk_ui_set_recent_colors(ui, recent.as_ptr(), scene::RECENT.len()), BK_OK);
    ui
}

fn c_event(e: UiEvent) -> BkUiEvent {
    let (kind, data) = match e.kind {
        UiEventKind::Clicked => (BK_UI_EVENT_CLICKED, 0),
        UiEventKind::Changed => (BK_UI_EVENT_CHANGED, 0),
        UiEventKind::Submitted => (BK_UI_EVENT_SUBMITTED, 0),
        UiEventKind::Back => (BK_UI_EVENT_BACK, 0),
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
    Button(bool, i32, i32),
    Key(i32, bool, u8),
    Text(&'static str),
    Dialog(u8),
    Depth(bool),
    Value([u16; 4]),
}

fn op() -> impl Strategy<Value = Op> {
    let keys = prop::sample::select(vec![
        BK_K_TAB,
        BK_K_RETURN,
        BK_K_ESCAPE,
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_UP,
        BK_K_DOWN,
        BK_K_A,
        BK_K_BACKSPACE,
        BK_K_END,
    ]);
    prop_oneof![
        3 => (0i32..520, 0i32..420).prop_map(|(x, y)| Op::Move(x, y)),
        4 => (any::<bool>(), 0i32..520, 0i32..420).prop_map(|(d, x, y)| Op::Button(d, x, y)),
        4 => (keys, any::<bool>(), 0u8..4).prop_map(|(k, d, m)| Op::Key(k, d, m)),
        2 => prop::sample::select(vec!["7", "#18f", "#1188ff", "50%", "200", "x", "ffff00007fff"]).prop_map(Op::Text),
        1 => (0u8..3).prop_map(Op::Dialog),
        1 => any::<bool>().prop_map(Op::Depth),
        1 => any::<[u16; 4]>().prop_map(Op::Value),
    ]
}

fn run_both(r: &mut Ui, c: *mut BkUi, picker: WidgetId, op: &Op) {
    unsafe {
        let (a, b) = match *op {
            Op::Move(x, y) => (i32::from(r.pointer_moved(x, y)), bk_ui_pointer_moved(c, x, y)),
            Op::Button(d, x, y) => {
                (i32::from(r.pointer_button(1, d, x, y)), bk_ui_pointer_button(c, 1, i32::from(d), x, y))
            }
            Op::Key(k, d, m) => {
                let mods = [Mods::NONE, Mods::SHIFT, Mods::CTRL, Mods::CTRL | Mods::SHIFT][m as usize];
                (i32::from(r.key(k, d, mods)), bk_ui_key(c, k, i32::from(d), u32::from(mods.bits())))
            }
            Op::Text(t) => {
                let (p, n) = s(t);
                (i32::from(r.type_text(t)), bk_ui_type_text(c, p, n))
            }
            Op::Dialog(k) => {
                let colour = [10u16, 200, 30, 255];
                if k == 0 {
                    let rid = r.color_dialog("Colour", colour, 8).unwrap();
                    let (p, n) = s("Colour");
                    let cid = id(|o| bk_ui_color_dialog(c, p, n, colour.as_ptr(), 8, o));
                    (rid.0 as i32, cid as i32)
                } else if let Some(&top) = r.dialogs().last() {
                    let result = u32::from(k);
                    (
                        i32::from(r.close_dialog(top, result).is_ok()),
                        i32::from(bk_ui_close_dialog(c, top.0, result) == BK_OK),
                    )
                } else {
                    (0, 0)
                }
            }
            Op::Depth(sixteen) => {
                let bits = if sixteen { 16 } else { 8 };
                r.set_color_picker_depth(picker, bits).unwrap();
                (BK_OK, bk_ui_set_color_picker_depth(c, picker.0, u32::from(bits)))
            }
            Op::Value(v) => {
                let max = if r.color_picker_depth(picker) == Some(8) { 255 } else { 65535 };
                let v = v.map(|x| (x as u32 % (max + 1)) as u16);
                (
                    i32::from(r.set_color_picker_value(picker, v).is_ok()),
                    i32::from(bk_ui_set_color_picker_value(c, picker.0, v.as_ptr()) == BK_OK),
                )
            }
        };
        assert_eq!(a, b, "{op:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn c_pickers_match_rust(ops in prop::collection::vec(op(), 1..32)) {
        let _one = one();
        let mut m = scene::picker_scene(520, 420, 1.5);
        let c = unsafe { c_scene(520, 420, 1.5) };
        for o in &ops {
            run_both(&mut m.ui, c, m.picker, o);
            let mut rgba = [0u16; 4];
            let mut bits = 0u32;
            unsafe { bk_ui_color_picker_value(c, m.picker.0, rgba.as_mut_ptr(), &mut bits) };
            prop_assert_eq!(m.ui.color_picker_value(m.picker), Some(rgba));
            prop_assert_eq!(m.ui.color_picker_depth(m.picker).map(u32::from), Some(bits));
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
        let mut b = Surface::new(520, 420);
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
        let ui = c_scene(600, 480, 1.0);
        let mut m = scene::picker_scene(600, 480, 1.0);
        let p = m.picker.0;
        let mut k = 0u32;
        assert_eq!(bk_ui_kind(ui, p, &mut k), BK_OK);
        assert_eq!(k, BK_UI_KIND_COLOR_PICKER);
        for (i, part) in [
            PickerPart::Square,
            PickerPart::Hue,
            PickerPart::Alpha,
            PickerPart::Old,
            PickerPart::New,
            PickerPart::Red,
            PickerPart::Green,
            PickerPart::Blue,
            PickerPart::Opacity,
            PickerPart::HueField,
            PickerPart::Saturation,
            PickerPart::Value,
            PickerPart::Hex,
        ]
        .iter()
        .enumerate()
        {
            let w = id(|o| bk_ui_color_picker_part(ui, p, i as u32, o));
            assert_eq!(Some(WidgetId(w)), m.ui.color_picker_part(m.picker, *part));
        }
        let mut f = [0f32; 4];
        assert_eq!(bk_ui_color_picker_float(ui, p, f.as_mut_ptr()), BK_OK);
        assert_eq!(Some(f), m.ui.color_picker_f32(m.picker));
        let mut hsv = [0f64; 3];
        assert_eq!(bk_ui_color_picker_hsv(ui, p, hsv.as_mut_ptr()), BK_OK);
        assert_eq!(Some(hsv), m.ui.color_picker_hsv(m.picker));
        let half = [0.5f32, 0.25, 1.0, 0.0];
        assert_eq!(bk_ui_set_color_picker_float(ui, p, half.as_ptr()), BK_OK);
        m.ui.set_color_picker_f32(m.picker, half).unwrap();
        let mut c = [0u16; 4];
        assert_eq!(bk_ui_color_picker_value(ui, p, c.as_mut_ptr(), null_mut()), BK_OK);
        assert_eq!(Some(c), m.ui.color_picker_value(m.picker));
        // Colour text.
        let (t, n) = s("#ff8000");
        assert_eq!(bk_ui_parse_color(t, n, 16, c.as_mut_ptr()), BK_OK);
        assert_eq!(c, [65535, 32896, 0, 65535]);
        let (t, n) = s("#ff80");
        assert_eq!(bk_ui_parse_color(t, n, 8, c.as_mut_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_ui_parse_color(t, n, 7, c.as_mut_ptr()), BK_ERR_INVALID);
        // Recent colours, through lists and text.
        let mut arr = [0u16; 64];
        let mut count = 0usize;
        assert_eq!(bk_ui_recent_colors(ui, arr.as_mut_ptr(), 16, &mut count), BK_OK);
        assert_eq!(count, 3);
        let flat: Vec<u16> = m.ui.recent_colors().iter().flatten().copied().collect();
        assert_eq!(&arr[..12], &flat[..]);
        assert_eq!(bk_ui_add_recent_color(ui, [1u16, 2, 3, 4].as_ptr()), BK_OK);
        m.ui.add_recent_color([1, 2, 3, 4]);
        let mut n = 0usize;
        assert_eq!(bk_ui_recent_colors_text(ui, null_mut(), 0, &mut n), BK_OK);
        let mut buf = vec![0u8; n];
        assert_eq!(bk_ui_recent_colors_text(ui, buf.as_mut_ptr(), n, &mut n), BK_OK);
        assert_eq!(String::from_utf8(buf).unwrap(), m.ui.recent_colors_text());
        let (t, n) = s("#123456\n");
        assert_eq!(bk_ui_set_recent_colors_text(ui, t, n), BK_OK);
        assert_eq!(bk_ui_recent_colors(ui, arr.as_mut_ptr(), 1, &mut count), BK_OK);
        assert_eq!((count, &arr[..4]), (1, &[0x1212u16, 0x3434, 0x5656, 65535][..]));
        // The colour dialog.
        let (t, n) = s("Fill");
        let d = id(|o| bk_ui_color_dialog(ui, t, n, [1u16, 2, 3, 255].as_ptr(), 8, o));
        let dp = id(|o| bk_ui_dialog_color_picker(ui, d, o));
        assert_ne!(dp, 0);
        assert_eq!(bk_ui_color_picker_value(ui, dp, c.as_mut_ptr(), &mut k), BK_OK);
        assert_eq!((c, k), ([1, 2, 3, 255], 8));
        assert_eq!(bk_ui_key(ui, BK_K_RETURN, 1, 0), 1);
        let mut e = BkUiEvent::default();
        while bk_ui_poll(ui, &mut e) == 1 && e.kind != BK_UI_EVENT_DIALOG_CLOSED {}
        assert_eq!((e.widget, e.data), (d, 1));
        assert_eq!(bk_ui_recent_colors(ui, arr.as_mut_ptr(), 16, &mut count), BK_OK);
        assert_eq!(&arr[..4], &[257, 514, 771, 65535]);
        assert_eq!(bk_ui_dialog_color_picker(ui, BK_UI_ROOT, &mut k), BK_OK);
        assert_eq!(k, 0);
        // Owned images: the same ids, sizes, owners and pixels as Rust's.
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut out = Surface::new(600, 480);
        assert_eq!(via_handle(&mut out, |h__| bk_ui_draw(ui, h__)), BK_OK);
        m.ui.draw(&mut out);
        let mut owned = 0usize;
        assert_eq!(bk_ui_owned_image_count(ui, &mut owned), BK_OK);
        assert!(owned >= 5, "{owned}");
        let first = 0x8000_0000u32;
        let (mut w, mut h) = (0u32, 0u32);
        assert_eq!(bk_ui_image_size(ui, first, &mut w, &mut h), BK_OK);
        assert_eq!((w, h), (160, 160), "the square at scale 1");
        let mut px = Surface::new(1, 1);
        assert_eq!(via_handle(&mut px, |h__| bk_ui_image_read(ui, first, h__)), BK_OK);
        assert!(px.as_bytes() == m.ui.image_pixels(ImageId(first)).unwrap().as_bytes());
        let mut owner = 0u32;
        assert_eq!(bk_ui_image_owner(ui, first, &mut owner), 1);
        assert_eq!(owner, p);
        assert_eq!(bk_ui_image_owner(ui, 1, &mut owner), 0, "registered images have no owner");
        assert_eq!(via_handle_ref(&px, |h__| bk_ui_update_image(ui, first, h__)), BK_ERR_INVALID);
        assert_eq!(bk_ui_remove(ui, p), BK_OK);
        assert_eq!(bk_ui_image_owner(ui, first, &mut owner), 0, "freed with its widget");
        assert_eq!(via_handle(&mut px, |h__| bk_ui_image_read(ui, first, h__)), BK_ERR_INVALID);
        assert_eq!(bk_ui_free(ui), BK_OK);
    }
}

#[test]
fn bad_calls_fail_cleanly() {
    let _one = one();
    unsafe {
        let before = bk_ui_live_handles();
        let ui = c_scene(300, 200, 1.0);
        let p = scene::picker_scene(300, 200, 1.0).picker.0;
        let mut c = [0u16; 4];
        let mut o = 0u32;
        let good = [1u16, 2, 3, 4];
        assert_eq!(bk_ui_add_color_picker(null_mut(), BK_UI_ROOT, good.as_ptr(), 8, &mut o), BK_ERR_NULL);
        assert_eq!(bk_ui_add_color_picker(ui, BK_UI_ROOT, null(), 8, &mut o), BK_ERR_NULL);
        assert_eq!(bk_ui_add_color_picker(ui, BK_UI_ROOT, good.as_ptr(), 9, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_color_picker(ui, BK_UI_ROOT, [256u16, 0, 0, 0].as_ptr(), 8, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_color_picker_value(ui, BK_UI_ROOT, c.as_mut_ptr(), null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_ui_color_picker_value(ui, p, null_mut(), null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_set_color_picker_float(ui, p, [f32::NAN, 0.0, 0.0, 0.0].as_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_color_picker_depth(ui, p, 32), BK_ERR_INVALID);
        assert_eq!(bk_ui_color_picker_part(ui, p, 13, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_color_picker_swatches(ui, p, null(), 3), BK_ERR_NULL);
        assert_eq!(bk_ui_set_color_picker_swatches(ui, p, [0u32; 17].as_ptr(), 17), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_color_picker_swatches(ui, p, null(), 0), BK_OK);
        assert_eq!(bk_ui_set_recent_colors(ui, null(), 2), BK_ERR_NULL);
        assert_eq!(bk_ui_set_recent_colors(ui, [0u16; 68].as_ptr(), 17), BK_ERR_INVALID);
        let (t, n) = s("#ff0000\nbad");
        assert_eq!(bk_ui_set_recent_colors_text(ui, t, n), BK_ERR_INVALID);
        assert_eq!(bk_ui_recent_colors(ui, null_mut(), 0, null_mut()), BK_ERR_NULL);
        let mut count = 0usize;
        assert_eq!(bk_ui_recent_colors(ui, null_mut(), 0, &mut count), BK_OK, "asks for the count");
        assert_eq!(count, 3);
        assert_eq!(bk_ui_parse_color(null(), 3, 8, c.as_mut_ptr()), BK_ERR_NULL);
        let bad = [0xffu8, 0xfe];
        assert_eq!(bk_ui_parse_color(bad.as_ptr() as *const c_char, 2, 8, c.as_mut_ptr()), BK_ERR_INVALID);
        let (t, n) = s("C");
        assert_eq!(bk_ui_color_dialog(ui, t, n, good.as_ptr(), 4, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_image_size(ui, 0x8fff_ffff, &mut o, &mut o), BK_ERR_INVALID);
        assert_eq!(bk_ui_image_read(ui, 0x8000_0000, null_mut()), BK_ERR_NULL);
        // Removing a part is refused; a huge scale and a tiny viewport draw.
        let square = id(|w| bk_ui_color_picker_part(ui, p, BK_UI_PICKER_SQUARE, w));
        assert_eq!(bk_ui_remove(ui, square), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_scale(ui, 16.0), BK_OK);
        bk_ui_set_viewport(ui, 3, 2);
        let mut out = Surface::new(3, 2);
        assert_eq!(via_handle(&mut out, |h__| bk_ui_draw(ui, h__)), BK_OK);
        assert_eq!(bk_ui_free(ui), BK_OK);
        assert_eq!(bk_ui_color_picker_value(ui, p, c.as_mut_ptr(), null_mut()), BK_ERR_HANDLE);
        assert_eq!(bk_ui_live_handles(), before);
    }
}
