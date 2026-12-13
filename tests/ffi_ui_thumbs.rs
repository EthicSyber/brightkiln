//! The C API of thumbnail grids (0.34) against the Rust one: the grid scene built through C (a `BkUiRowSource`
//! of the same items) gives the same events and draws the same pixels for random input, thumbnails given as asked,
//! scale, size and budget changes; every call checks its handle, ids and pointers; live handles go back to where
//! they were.
#[path = "support/ui_thumb_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Ui, UiEvent, UiEventKind, WidgetId};
use brightkiln::*;
use proptest::prelude::*;
use scene::{key_of, label_of, picture};
use std::ffi::c_void;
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

fn id(f: impl FnOnce(*mut u32) -> i32) -> u32 {
    let mut o = 0u32;
    assert_eq!(f(&mut o), BK_OK);
    o
}

/// The items of `support/ui_thumb_scene.rs` through C: `user` points at (count, icon).
struct CItems {
    n: usize,
    icon: u32,
}

unsafe extern "C" fn c_count(user: *mut c_void, _h: i32, _p: u64) -> usize {
    (*(user as *const CItems)).n
}

unsafe extern "C" fn c_row(user: *mut c_void, _h: i32, _p: u64, index: usize, row: *mut BkUiRow) {
    let it = &*(user as *const CItems);
    bk_ui_row_set_key(row, key_of(index));
    let l = label_of(index);
    bk_ui_row_add_cell(row, l.as_ptr() as *const c_char, l.len());
    if index.is_multiple_of(9) {
        bk_ui_row_set_icon(row, it.icon);
    }
}

unsafe extern "C" fn c_key(_user: *mut c_void, _h: i32, _p: u64, index: usize) -> u64 {
    key_of(index)
}

unsafe extern "C" fn c_find(user: *mut c_void, _h: i32, _p: u64, key: u64, index: *mut usize) -> i32 {
    let n = (*(user as *const CItems)).n;
    match key.checked_sub(1) {
        Some(i) if i.is_multiple_of(7) && ((i / 7) as usize) < n => {
            *index = (i / 7) as usize;
            1
        }
        _ => 0,
    }
}

unsafe extern "C" fn c_release(user: *mut c_void) {
    drop(Box::from_raw(user as *mut CItems));
}

/// The scene of `support/ui_thumb_scene.rs`, built through C (ids come out the same).
unsafe fn c_scene(w: u32, h: u32, scale: f32, n: usize) -> (*mut BkUi, u32) {
    let mut ui = null_mut();
    assert_eq!(bk_ui_new(w, h, &mut ui), BK_OK);
    assert_eq!(bk_ui_set_scale(ui, scale), BK_OK);
    assert_eq!(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER), BK_OK);
    let grid = id(|o| bk_ui_add_thumbnail_grid(ui, BK_UI_ROOT, o));
    let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
    assert_eq!(bk_ui_set_size(ui, grid, fill, fill), BK_OK);
    let mut icon = Surface::new(8, 8);
    icon.fill(Color::new(240, 200, 60, 255));
    let icon = id(|o| via_handle_ref(&icon, |h__| bk_ui_register_image(ui, h__, o)));
    let src = BkUiRowSource {
        user: Box::into_raw(Box::new(CItems { n, icon })) as *mut c_void,
        count: Some(c_count),
        row: Some(c_row),
        key: Some(c_key),
        parent: None,
        find: Some(c_find),
        release: Some(c_release),
    };
    assert_eq!(bk_ui_set_view_source(ui, grid, &src), BK_OK);
    (ui, grid)
}

#[derive(Clone, Debug)]
enum Op {
    Move(i32, i32),
    Button(i32, bool, i32, i32),
    Key(i32, u8),
    Wheel(f32, i32, i32),
    Answer(u8),
    Scale(u8),
    Size(u8),
    Budget(u32),
    Forget(Option<u8>),
    Step,
}

fn op() -> impl Strategy<Value = Op> {
    let keys = prop::sample::select(vec![
        BK_K_DOWN,
        BK_K_UP,
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_PAGEUP,
        BK_K_PAGEDOWN,
        BK_K_HOME,
        BK_K_END,
        BK_K_RETURN,
        BK_K_SPACE,
        BK_K_A,
        BK_K_TAB,
    ]);
    prop_oneof![
        (0i32..400, 0i32..300).prop_map(|(x, y)| Op::Move(x, y)),
        (prop::sample::select(vec![1, 3]), any::<bool>(), 0i32..400, 0i32..300)
            .prop_map(|(b, d, x, y)| Op::Button(b, d, x, y)),
        (keys, 0u8..4).prop_map(|(k, m)| Op::Key(k, m)),
        (-3.0f32..3.0, 0i32..400, 0i32..300).prop_map(|(dy, x, y)| Op::Wheel(dy, x, y)),
        any::<u8>().prop_map(Op::Answer),
        (0u8..3).prop_map(Op::Scale),
        (0u8..3).prop_map(Op::Size),
        (0u32..400_000).prop_map(Op::Budget),
        prop::option::of(0u8..40).prop_map(Op::Forget),
        Just(Op::Step),
    ]
}

/// Run one op on both; `asked` is the wanted keys not answered yet (the same on both sides, as the events are).
fn run_both(r: &mut Ui, g: WidgetId, c: *mut BkUi, cg: u32, op: &Op, asked: &mut Vec<u64>) {
    unsafe {
        match *op {
            Op::Move(x, y) => assert_eq!(i32::from(r.pointer_moved(x, y)), bk_ui_pointer_moved(c, x, y)),
            Op::Button(b, d, x, y) => {
                assert_eq!(i32::from(r.pointer_button(b, d, x, y)), bk_ui_pointer_button(c, b, i32::from(d), x, y))
            }
            Op::Key(k, m) => {
                let mods = [0u32, BK_UI_MOD_SHIFT, BK_UI_MOD_CTRL, BK_UI_MOD_CTRL | BK_UI_MOD_SHIFT][m as usize];
                assert_eq!(bk_ui_set_modifiers(c, mods), BK_OK);
                r.set_modifiers(Mods::from_bits(mods as u8).unwrap());
                assert_eq!(i32::from(r.key(k, true, Mods::from_bits(mods as u8).unwrap())), bk_ui_key(c, k, 1, mods));
                assert_eq!(i32::from(r.key(k, false, Mods::from_bits(mods as u8).unwrap())), bk_ui_key(c, k, 0, mods));
            }
            Op::Wheel(dy, x, y) => {
                assert_eq!(i32::from(r.pointer_wheel(0.0, dy, x, y)), bk_ui_pointer_wheel(c, 0.0, dy, x, y))
            }
            Op::Answer(n) => {
                for _ in 0..(n % 8).min(asked.len() as u8) {
                    let k = asked.remove(n as usize % asked.len());
                    let p = picture(((k - 1) / 7) as usize);
                    r.set_thumbnail(g, k, &p).unwrap();
                    assert_eq!(via_handle_ref(&p, |h__| bk_ui_set_thumbnail(c, cg, k, h__)), BK_OK);
                }
            }
            Op::Scale(i) => {
                let s = [1.0, 1.5, 2.0][i as usize];
                r.set_scale(s).unwrap();
                assert_eq!(bk_ui_set_scale(c, s), BK_OK);
            }
            Op::Size(i) => {
                let s = [96.0, 48.0, 130.0][i as usize];
                r.set_thumbnail_size(g, s).unwrap();
                assert_eq!(bk_ui_set_thumbnail_size(c, cg, s), BK_OK);
            }
            Op::Budget(b) => {
                r.set_thumbnail_budget(g, b as usize).unwrap();
                assert_eq!(bk_ui_set_thumbnail_budget(c, cg, b as usize), BK_OK);
            }
            Op::Forget(k) => match k {
                Some(i) => {
                    r.forget_thumbnail(g, Some(key_of(i as usize))).unwrap();
                    assert_eq!(bk_ui_forget_thumbnail(c, cg, key_of(i as usize)), BK_OK);
                }
                None => {
                    r.forget_thumbnail(g, None).unwrap();
                    assert_eq!(bk_ui_forget_thumbnails(c, cg), BK_OK);
                }
            },
            Op::Step => {
                r.step(0.1).unwrap();
                assert_eq!(bk_ui_step(c, 0.1), BK_OK);
            }
        }
    }
}

fn c_event(e: UiEvent) -> BkUiEvent {
    let (kind, data) = match e.kind {
        UiEventKind::ThumbnailWanted { key } => (BK_UI_EVENT_THUMBNAIL_WANTED, key),
        UiEventKind::Changed => (BK_UI_EVENT_CHANGED, 0),
        UiEventKind::Submitted => (BK_UI_EVENT_SUBMITTED, 0),
        UiEventKind::Scrolled => (BK_UI_EVENT_SCROLLED, 0),
        UiEventKind::Back => (BK_UI_EVENT_BACK, 0),
        other => panic!("unexpected {other:?}"),
    };
    BkUiEvent { widget: e.widget.0, kind, data, ascending: 0, ..Default::default() }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn c_grids_match_rust(ops in prop::collection::vec(op(), 1..40)) {
        let _one = one();
        let mut m = scene::thumb_scene(400, 300, 1.0, 300);
        let (c, cg) = unsafe { c_scene(400, 300, 1.0, 300) };
        prop_assert_eq!(cg, m.grid.0);
        let mut asked = Vec::new();
        for o in &ops {
            run_both(&mut m.ui, m.grid, c, cg, o, &mut asked);
            m.ui.layout();
            prop_assert_eq!(unsafe { bk_ui_layout(c) }, BK_OK);
            loop {
                let mut e = BkUiEvent::default();
                let got = unsafe { bk_ui_poll(c, &mut e) };
                match m.ui.poll() {
                    Some(re) => {
                        prop_assert_eq!(got, 1);
                        if let UiEventKind::ThumbnailWanted { key } = re.kind {
                            asked.push(key);
                        }
                        prop_assert_eq!(c_event(re), e);
                    }
                    None => {
                        prop_assert_eq!(got, 0);
                        break;
                    }
                }
            }
            let (mut n, mut b) = (0usize, 0usize);
            unsafe { bk_ui_thumbnail_usage(c, cg, &mut n, &mut b) };
            prop_assert_eq!((n, b), (m.ui.thumbnail_count(m.grid).unwrap(), m.ui.thumbnail_bytes(m.grid).unwrap()));
        }
        let mut sel = [0u64; 400];
        let mut n = 0usize;
        unsafe { bk_ui_selection(c, cg, sel.as_mut_ptr(), sel.len(), &mut n) };
        prop_assert_eq!(&sel[..n], &m.ui.selection(m.grid).unwrap()[..]);
        let a = scene::shot(&mut m.ui);
        let mut b = Surface::new(400, 300);
        b.fill(Color::new(16, 18, 26, 255));
        prop_assert_eq!(unsafe { via_handle(&mut b, |h__| bk_ui_draw(c, h__)) }, BK_OK);
        prop_assert!(a.as_bytes() == b.as_bytes(), "pixels differ");
        prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    }
}

#[test]
fn c_calls_give_the_rust_answers() {
    let _one = one();
    let before = bk_ui_live_handles();
    unsafe {
        let (ui, g) = c_scene(480, 320, 1.0, 1000);
        let mut m = scene::thumb_scene(480, 320, 1.0, 1000);
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut kind = 0u32;
        assert_eq!(bk_ui_kind(ui, g, &mut kind), BK_OK);
        assert_eq!(kind, BK_UI_KIND_THUMBNAILS);
        let mut e = BkUiEvent::default();
        let mut wanted = Vec::new();
        while bk_ui_poll(ui, &mut e) == 1 {
            assert_eq!((e.widget, e.kind), (g, BK_UI_EVENT_THUMBNAIL_WANTED));
            wanted.push(e.data);
        }
        assert_eq!(wanted, scene::wanted(&mut m.ui));
        for &k in &wanted {
            let p = picture(((k - 1) / 7) as usize);
            assert_eq!(via_handle_ref(&p, |h__| bk_ui_set_thumbnail(ui, g, k, h__)), BK_OK);
            m.ui.set_thumbnail(m.grid, k, &p).unwrap();
        }
        let mut cols = 0usize;
        assert_eq!(bk_ui_grid_columns(ui, g, &mut cols), BK_OK);
        assert_eq!(Some(cols), m.ui.grid_columns(m.grid));
        let (mut n, mut bytes) = (0usize, 0usize);
        assert_eq!(bk_ui_thumbnail_usage(ui, g, &mut n, &mut bytes), BK_OK);
        assert_eq!((n, bytes), (12, m.ui.thumbnail_bytes(m.grid).unwrap()));
        assert_eq!(bk_ui_thumbnail_usage(ui, g, null_mut(), null_mut()), BK_OK);
        let mut img = 0u32;
        assert_eq!(bk_ui_thumbnail_image(ui, g, key_of(1), &mut img), 1);
        assert_eq!(Some(img), m.ui.thumbnail_image(m.grid, key_of(1)).map(|i| i.0));
        let mut px = Surface::new(1, 1);
        assert_eq!(via_handle(&mut px, |h__| bk_ui_image_read(ui, img, h__)), BK_OK);
        assert_eq!(
            px.as_bytes(),
            m.ui.image_pixels(m.ui.thumbnail_image(m.grid, key_of(1)).unwrap()).unwrap().as_bytes()
        );
        let mut owner = 0u32;
        assert_eq!(bk_ui_image_owner(ui, img, &mut owner), 1);
        assert_eq!(owner, g);
        assert_eq!(bk_ui_thumbnail_image(ui, g, 5, &mut img), 0);
        assert_eq!(img, 0);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_thumbnail_rect(ui, g, key_of(2), &mut r), 1);
        let rr = m.ui.thumbnail_rect(m.grid, key_of(2)).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (rr.x, rr.y, rr.w, rr.h));
        assert_eq!(bk_ui_thumbnail_rect(ui, g, key_of(900), &mut r), 0);
        let mut size = 0f32;
        assert_eq!(bk_ui_set_thumbnail_size(ui, g, 64.0), BK_OK);
        assert_eq!(bk_ui_thumbnail_size(ui, g, &mut size), BK_OK);
        assert_eq!(size, 64.0);
        let mut budget = 0usize;
        assert_eq!(bk_ui_thumbnail_budget(ui, g, &mut budget), BK_OK);
        assert_eq!(budget, 64 << 20);
        assert_eq!(bk_ui_set_thumbnail_budget(ui, g, 1000), BK_OK);
        assert_eq!(bk_ui_thumbnail_budget(ui, g, &mut budget), BK_OK);
        assert_eq!(budget, 1000);
        assert_eq!(bk_ui_forget_thumbnail(ui, g, key_of(1)), BK_OK);
        assert_eq!(bk_ui_forget_thumbnails(ui, g), BK_OK);
        assert_eq!(bk_ui_thumbnail_usage(ui, g, &mut n, &mut bytes), BK_OK);
        assert_eq!((n, bytes), (0, 0));
        // Wrong calls: bad sizes, empty pictures, null pointers, other kinds, removed widgets, freed handles.
        for bad in [f32::NAN, 0.0, 15.0, 2000.0] {
            assert_eq!(bk_ui_set_thumbnail_size(ui, g, bad), BK_ERR_INVALID);
        }
        assert_eq!(via_handle_ref(&Surface::new(0, 0), |h| bk_ui_set_thumbnail(ui, g, 1, h)), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_thumbnail(ui, g, 1, null()), BK_ERR_NULL);
        assert_eq!(bk_ui_thumbnail_size(ui, g, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_thumbnail_image(ui, g, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_thumbnail_rect(ui, g, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_grid_columns(ui, g, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_add_thumbnail_grid(ui, BK_UI_ROOT, null_mut()), BK_ERR_NULL);
        let list = id(|o| bk_ui_add_list(ui, BK_UI_ROOT, o));
        for w in [list, BK_UI_ROOT, 9999] {
            assert_eq!(bk_ui_set_thumbnail(ui, w, 1, &picture(0)), BK_ERR_INVALID);
            assert_eq!(bk_ui_forget_thumbnails(ui, w), BK_ERR_INVALID);
            assert_eq!(bk_ui_grid_columns(ui, w, &mut cols), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_add_thumbnail_grid(ui, 9999, &mut img), BK_ERR_INVALID);
        // The grid's views calls work on it.
        assert_eq!(bk_ui_set_selection(ui, g, [key_of(3), key_of(4)].as_ptr(), 2), BK_OK);
        let mut mode = 0u32;
        assert_eq!(bk_ui_selection_mode(ui, g, &mut mode), BK_OK);
        assert_eq!(mode, BK_UI_SELECT_MULTI);
        assert_eq!(bk_ui_remove(ui, g), BK_OK);
        let mut owned = 1usize;
        assert_eq!(bk_ui_owned_image_count(ui, &mut owned), BK_OK);
        assert_eq!(owned, 0);
        assert_eq!(bk_ui_grid_columns(ui, g, &mut cols), BK_ERR_INVALID);
        assert_eq!(bk_ui_free(ui), BK_OK);
        assert_eq!(bk_ui_grid_columns(ui, g, &mut cols), BK_ERR_HANDLE);
    }
    assert_eq!(bk_ui_live_handles(), before);
}
