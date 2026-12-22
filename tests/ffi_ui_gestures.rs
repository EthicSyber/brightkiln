//! The C API of 0.34's view features against the Rust one: rows marked movable through `bk_ui_row_set_movable`
//! dragged in a C list give `BK_UI_EVENT_ROW_MOVED` with the key in `data` and the index in `ascending`, as Rust's
//! `RowMoved`; type-ahead find through `bk_ui_type_text` moves the cursor as Rust's does; a thumbnail grid's display
//! transform (`bk_ui_set_thumbnail_display`) maps its copies and checks its handles.
#[path = "support/ui_thumb_scene.rs"]
mod scene;

use brightkiln::ui::{Platform, RowSource, Size, Ui, UiEventKind, ViewRow};
use brightkiln::*;
use scene::{key_of, picture};
use std::ffi::c_void;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{via_handle, via_handle_ref};

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

const NAMES: [&str; 6] = ["Apple", "apricot", "Banana", "blueberry", "Cherry", "Date"];

fn ok(rc: i32) {
    assert_eq!(rc, BK_OK);
}

unsafe extern "C" fn c_count(_user: *mut c_void, _h: i32, _p: u64) -> usize {
    NAMES.len()
}

unsafe extern "C" fn c_row(_user: *mut c_void, _h: i32, _p: u64, index: usize, row: *mut BkUiRow) {
    bk_ui_row_set_key(row, 100 + index as u64);
    let l = NAMES[index];
    bk_ui_row_add_cell(row, l.as_ptr() as *const c_char, l.len());
    bk_ui_row_set_movable(row, 1);
}

struct Rows;

impl RowSource for Rows {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        NAMES.len()
    }
    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        row.key = 100 + index as u64;
        row.cell(NAMES[index]);
        row.movable = true;
    }
}

unsafe fn c_list() -> (*mut BkUi, u32) {
    let mut ui = null_mut();
    ok(bk_ui_new(320, 240, &mut ui));
    ok(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER));
    let mut list = 0;
    ok(bk_ui_add_list(ui, BK_UI_ROOT, &mut list));
    let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
    ok(bk_ui_set_size(ui, list, fill, fill));
    let src = BkUiRowSource {
        user: null_mut(),
        count: Some(c_count),
        row: Some(c_row),
        key: None,
        parent: None,
        find: None,
        release: None,
    };
    ok(bk_ui_set_view_source(ui, list, &src));
    ok(bk_ui_focus(ui, list));
    ok(bk_ui_layout(ui));
    (ui, list)
}

fn rust_list() -> (Ui, ui::WidgetId) {
    let mut ui = Ui::new(320, 240);
    ui.set_platform(Platform::Other);
    let list = ui.add_list(ui.root()).unwrap();
    ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_view_source(list, Box::new(Rows)).unwrap();
    ui.focus(list).unwrap();
    ui.layout();
    (ui, list)
}

#[test]
fn rows_moved_and_type_ahead_through_c() {
    unsafe {
        let (c, cl) = c_list();
        let (mut r, rl) = rust_list();
        let mut e = BkUiEvent::default();
        while bk_ui_poll(c, &mut e) == 1 {}
        while r.poll().is_some() {}
        // The first row's top and height, from the Rust list.
        let lr = r.rect(rl).unwrap();
        let at = |y: i32| r.view_row_at_point(rl, lr.x + 2, y);
        let y0 = (lr.y..lr.y + lr.h).find(|&y| at(y) == Some(100)).unwrap();
        let h = (y0..lr.y + lr.h).find(|&y| at(y) != Some(100)).unwrap() - y0;
        let (x, from, to) = (lr.x + 20, y0 + h + h / 2, y0 + 4 * h + 1);
        bk_ui_pointer_button(c, 1, 1, x, from);
        r.pointer_button(1, true, x, from);
        for y in [from + h, to] {
            bk_ui_pointer_moved(c, x, y);
            r.pointer_moved(x, y);
        }
        bk_ui_pointer_button(c, 1, 0, x, to);
        r.pointer_button(1, false, x, to);
        let mut got = Vec::new();
        while bk_ui_poll(c, &mut e) == 1 {
            got.push(e);
        }
        let want: Vec<UiEventKind> = std::iter::from_fn(|| r.poll()).map(|e| e.kind).collect();
        assert!(want.contains(&UiEventKind::RowMoved { key: 101, index: 3 }), "{want:?}");
        let moved: Vec<(u64, u32)> =
            got.iter().filter(|e| e.kind == BK_UI_EVENT_ROW_MOVED).map(|e| (e.data, e.ascending)).collect();
        assert_eq!(moved, [(101, 3)]);
        assert!(got.iter().all(|e| e.widget == cl));
        // Type-ahead.
        for t in ["b", "b", "c"] {
            assert_eq!(bk_ui_type_text(c, t.as_ptr() as *const c_char, t.len()), 1, "taken");
            r.type_text(t);
            let mut k = 0u64;
            assert_eq!(bk_ui_view_cursor(c, cl, &mut k), 1);
            assert_eq!(Some(k), r.view_cursor(rl), "after {t}");
        }
        // A shortcut on a plain letter does not fire while the list has focus.
        let (mut cmd, name, chord) = (0u32, "go", "d");
        ok(bk_ui_command_add(c, name.as_ptr() as *const c_char, name.len(), &mut cmd));
        ok(bk_ui_shortcut_bind(c, cmd, chord.as_ptr() as *const c_char, chord.len(), 0));
        while bk_ui_poll(c, &mut e) == 1 {}
        bk_ui_key(c, brightkiln::keys::BK_K_D, 1, 0);
        assert_eq!(bk_ui_poll(c, &mut e), 0);
        // Tab completing in a text input.
        let mut input = 0u32;
        ok(bk_ui_add_text_input(c, BK_UI_ROOT, null(), 0, &mut input));
        assert_eq!(bk_ui_tab_completes(c, input), 0);
        ok(bk_ui_set_tab_completes(c, input, 1));
        assert_eq!(bk_ui_tab_completes(c, input), 1);
        assert!(bk_ui_set_tab_completes(c, cl, 1) < 0, "not a text input");
        ok(bk_ui_focus(c, input));
        while bk_ui_poll(c, &mut e) == 1 {}
        bk_ui_key(c, brightkiln::keys::BK_K_TAB, 1, 0);
        assert_eq!(bk_ui_poll(c, &mut e), 1);
        assert_eq!((e.widget, e.kind), (input, BK_UI_EVENT_COMPLETE));
        // A null row is refused.
        assert!(bk_ui_row_set_movable(null_mut(), 1) < 0);
        ok(bk_ui_free(c));
    }
}

#[test]
fn a_grid_draws_its_copies_through_a_transform() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(480, 320, &mut ui));
        let mut g = 0;
        ok(bk_ui_add_thumbnail_grid(ui, BK_UI_ROOT, &mut g));
        let p = picture(1);
        let read = |ui: *mut BkUi| -> Vec<u8> {
            ok(via_handle_ref(&p, |h__| bk_ui_set_thumbnail(ui, g, key_of(1), h__)));
            let mut img = 0u32;
            assert_eq!(bk_ui_thumbnail_image(ui, g, key_of(1), &mut img), 1);
            let mut px = Surface::new(1, 1);
            ok(via_handle(&mut px, |h__| bk_ui_image_read(ui, img, h__)));
            px.as_bytes().to_vec()
        };
        let plain = read(ui);
        let (n1, n2) = ("srgb", "display_p3");
        let (mut a, mut b, mut t) = (null_mut(), null_mut(), null_mut());
        ok(bk_img_profile_builtin(n1.as_ptr() as *const _, n1.len(), &mut a));
        ok(bk_img_profile_builtin(n2.as_ptr() as *const _, n2.len(), &mut b));
        ok(bk_img_transform_new(a, b, &mut t));
        ok(bk_ui_set_thumbnail_display(ui, g, t));
        let mut count = 0usize;
        ok(bk_ui_thumbnail_usage(ui, g, &mut count, null_mut()));
        assert_eq!(count, 0, "a new map drops the copies");
        let mapped = read(ui);
        assert_ne!(mapped, plain);
        // The same mapping in Rust.
        let mut r = Ui::new(480, 320);
        let rg = r.add_thumbnail_grid(r.root()).unwrap();
        let tr =
            imaging::color::Transform::new(&imaging::color::Profile::srgb(), &imaging::color::Profile::display_p3())
                .unwrap();
        r.set_thumbnail_display(rg, Some(std::sync::Arc::new(tr))).unwrap();
        r.set_thumbnail(rg, key_of(1), &p).unwrap();
        assert_eq!(r.image_pixels(r.thumbnail_image(rg, key_of(1)).unwrap()).unwrap().as_bytes(), &mapped[..]);
        ok(bk_ui_set_thumbnail_display(ui, g, null()));
        assert_eq!(read(ui), plain);
        assert!(bk_ui_set_thumbnail_display(ui, 999, t) < 0);
        assert!(bk_ui_set_thumbnail_display(ui, g, DEAD_HANDLE as *const BkImgTransform) < 0);
        ok(bk_img_transform_free(t));
        ok(bk_img_profile_free(a));
        ok(bk_img_profile_free(b));
        ok(bk_ui_free(ui));
    }
}

/// A C tree: folders 1 and 2 holding 10, 11 and 20; every row movable, the folders holding rows (0.34).
unsafe extern "C" fn t_count(_user: *mut c_void, has: i32, p: u64) -> usize {
    match (has, p) {
        (0, _) => 2,
        (_, 1) => 2,
        (_, 2) => 1,
        _ => 0,
    }
}

unsafe extern "C" fn t_row(_user: *mut c_void, has: i32, p: u64, index: usize, row: *mut BkUiRow) {
    let key = if has == 0 { 1 + index as u64 } else { p * 10 + index as u64 };
    bk_ui_row_set_key(row, key);
    let l = "row";
    bk_ui_row_add_cell(row, l.as_ptr() as *const c_char, l.len());
    bk_ui_row_set_movable(row, 1);
    bk_ui_row_set_has_children(row, i32::from(key < 10));
    ok(bk_ui_row_set_holds_rows(row, i32::from(key < 10)));
    ok(bk_ui_row_set_dim(row, i32::from(key == 11)));
}

unsafe extern "C" fn t_parent(_user: *mut c_void, key: u64, parent: *mut u64) -> i32 {
    *parent = key / 10;
    i32::from(key >= 10)
}

#[test]
fn rows_move_anywhere_through_c() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(320, 240, &mut ui));
        ok(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER));
        let mut tree = 0;
        ok(bk_ui_add_tree(ui, BK_UI_ROOT, &mut tree));
        let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
        ok(bk_ui_set_size(ui, tree, fill, fill));
        let src = BkUiRowSource {
            user: null_mut(),
            count: Some(t_count),
            row: Some(t_row),
            key: None,
            parent: Some(t_parent),
            find: None,
            release: None,
        };
        ok(bk_ui_set_view_source(ui, tree, &src));
        assert!(bk_ui_set_expanded(ui, tree, 1, 1) >= 0);
        ok(bk_ui_set_rows_move_anywhere(ui, tree, 1));
        ok(bk_ui_layout(ui));
        let mut e = BkUiEvent::default();
        while bk_ui_poll(ui, &mut e) == 1 {}
        // shown: 1, 10, 11, 2; find the rows' height from the points
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, tree, &mut r), 1);
        let key_at = |y: i32| {
            let mut k = 0u64;
            (bk_ui_view_row_at_point(ui, tree, r.x + 60, y, &mut k) == 1).then_some(k)
        };
        let y0 = (r.y..r.y + r.h).find(|&y| key_at(y) == Some(1)).unwrap();
        let h = (y0..r.y + r.h).find(|&y| key_at(y) != Some(1)).unwrap() - y0;
        let x = r.x + 60;
        let (from, to) = (y0 + h + h / 2, y0 + 3 * h + h / 2);
        bk_ui_pointer_button(ui, 1, 1, x, from);
        bk_ui_pointer_moved(ui, x, from + h);
        bk_ui_pointer_moved(ui, x, to);
        bk_ui_pointer_button(ui, 1, 0, x, to);
        let mut got = Vec::new();
        while bk_ui_poll(ui, &mut e) == 1 {
            got.push(e);
        }
        let moved: Vec<(u64, u32, u64, u32)> = got
            .iter()
            .filter(|e| e.kind == BK_UI_EVENT_ROW_MOVED_TO)
            .map(|e| (e.data, e.ascending, e.parent, e.has_parent))
            .collect();
        assert_eq!(moved, [(10, 0, 2, 1)]);
        // only trees and tables, and no null rows
        let mut list = 0;
        ok(bk_ui_add_list(ui, BK_UI_ROOT, &mut list));
        assert!(bk_ui_set_rows_move_anywhere(ui, list, 1) < 0);
        assert!(bk_ui_row_set_holds_rows(null_mut(), 1) < 0);
        assert!(bk_ui_row_set_dim(null_mut(), 1) < 0);
        ok(bk_ui_free(ui));
    }
}

unsafe extern "C" fn fixed_row(_user: *mut c_void, _h: i32, _p: u64, index: usize, row: *mut BkUiRow) {
    bk_ui_row_set_key(row, 100 + index as u64);
    let l = NAMES[index];
    bk_ui_row_add_cell(row, l.as_ptr() as *const c_char, l.len());
}

/// 0.36 4c2: rows dragged out of a view.
#[test]
fn rows_are_dragged_out_through_c() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(320, 240, &mut ui));
        let mut list = 0;
        ok(bk_ui_add_list(ui, BK_UI_ROOT, &mut list));
        let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
        ok(bk_ui_set_size(ui, list, fill, fill));
        let src = BkUiRowSource {
            user: null_mut(),
            count: Some(c_count),
            row: Some(fixed_row),
            key: None,
            parent: None,
            find: None,
            release: None,
        };
        ok(bk_ui_set_view_source(ui, list, &src));
        ok(bk_ui_set_rows_drag_out(ui, list, 1));
        assert_eq!(bk_ui_set_rows_drag_out(ui, BK_UI_ROOT, 1), BK_ERR_INVALID);
        ok(bk_ui_layout(ui));
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, list, &mut r), 1);
        let at = |y: i32| {
            let mut k = 0u64;
            (bk_ui_view_row_at_point(ui, list, r.x + 8, y, &mut k) == 1).then_some(k)
        };
        let y = (r.y..r.y + r.h).find(|&y| at(y) == Some(101)).unwrap() + 4;
        for on in [1, 0] {
            ok(bk_ui_set_rows_drag_out(ui, list, on));
            bk_ui_pointer_button(ui, 1, 1, r.x + 8, y);
            bk_ui_pointer_moved(ui, r.x + 40, y + 20);
            bk_ui_pointer_button(ui, 1, 0, r.x + 40, y + 20);
            let mut e = BkUiEvent::default();
            let mut out = Vec::new();
            while bk_ui_poll(ui, &mut e) == 1 {
                if e.kind == BK_UI_EVENT_DRAG_OUT {
                    out.push((e.widget, e.data));
                }
            }
            assert_eq!(out, if on == 1 { vec![(list, 101)] } else { Vec::new() });
        }
        ok(bk_ui_free(ui));
    }
}
