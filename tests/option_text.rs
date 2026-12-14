//! The game layer's option structs as text (0.36 1c2b): blit, tile body and window options read and written from
//! Rust and C the same way, and the mode enums against C's numbers.

use brightkiln::cursor::CursorShape;
use brightkiln::window_size::{CursorGrab, SurfaceMode, VsyncMode, WindowMode, WindowOptions};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

fn last() -> String {
    let n = unsafe { bk_last_error_message(null_mut(), 0) };
    let mut b = vec![0u8; n];
    unsafe { bk_last_error_message(b.as_mut_ptr(), n) };
    String::from_utf8_lossy(&b).into_owned()
}

/// Text from a `*_to_text` call: asks the length first, then reads.
fn text_of(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    assert_eq!(f(null_mut(), 0, &mut n), BK_OK);
    let mut buf = vec![0u8; n];
    assert_eq!(f(buf.as_mut_ptr(), n, &mut n), BK_OK);
    String::from_utf8(buf).unwrap()
}

#[test]
fn blit_options_from_c_text_match_rust() {
    let text = r#"{"area": [1, 2, 3, 4], "pivot": [0.5, 1], "scale": [2, -3], "angle": 45, "flip_y": true, "alpha": 9,
        "tint": [255, 0, 128, 255], "blend": "add"}"#;
    let rust = BlitOptions::from_text(text).unwrap();
    unsafe {
        let mut c = CBlitOptions::default();
        assert_eq!(bk_blit_options_from_text(text.as_ptr() as *const c_char, text.len(), &mut c), BK_OK);
        let mut want = CBlitOptions::default();
        assert_eq!(bk_blit_options_init(&mut want), BK_OK);
        want = CBlitOptions {
            area_x: 1,
            area_y: 2,
            area_w: 3,
            area_h: 4,
            pivot_x: 0.5,
            pivot_y: 1.0,
            scale_x: 2.0,
            scale_y: -3.0,
            angle: 45.0,
            flags: BK_BLIT_AREA | BK_BLIT_FLIP_Y | BK_BLIT_TINT,
            alpha: 9,
            tint: 0xFF00_80FF,
            blend: BK_BLEND_ADD,
        };
        assert_eq!(c, want);
        let t = text_of(|b, cap, n| bk_blit_options_to_text(&c, b, cap, n));
        assert_eq!(t, rust.to_text().unwrap());
        assert_eq!(BlitOptions::from_text(&t).unwrap(), rust);
        // the defaults are "{}" both ways
        let mut d = CBlitOptions::default();
        assert_eq!(bk_blit_options_init(&mut d), BK_OK);
        assert_eq!(text_of(|b, cap, n| bk_blit_options_to_text(&d, b, cap, n)), "{}");
        // errors leave the struct as it was
        let before = c;
        for bad in [r#"{"alpha": 256}"#, r#"{"blend": "mix"}"#, r#"{"flip": true}"#, "[", "\u{0}"] {
            assert_eq!(bk_blit_options_from_text(bad.as_ptr() as *const c_char, bad.len(), &mut c), BK_ERR_INVALID);
            assert_eq!(c, before);
        }
        let x = [0xffu8, 0xfe];
        assert_eq!(bk_blit_options_from_text(x.as_ptr() as *const c_char, 2, &mut c), BK_ERR_INVALID);
        assert_eq!(bk_blit_options_from_text(null(), 0, &mut c), BK_ERR_INVALID); // "" is not an object
        assert_eq!(bk_blit_options_from_text(null(), 3, &mut c), BK_ERR_NULL);
        assert_eq!(bk_blit_options_from_text("{}".as_ptr() as *const c_char, 2, null_mut()), BK_ERR_NULL);
        let mut n = 0;
        assert_eq!(bk_blit_options_to_text(null(), null_mut(), 0, &mut n), BK_ERR_NULL);
        assert_eq!(bk_blit_options_to_text(&c, null_mut(), 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_blit_options_to_text(&c, null_mut(), 4, &mut n), BK_ERR_NULL);
        let nan = CBlitOptions { angle: f32::NAN, ..c };
        assert_eq!(bk_blit_options_to_text(&nan, null_mut(), 0, &mut n), BK_ERR_INVALID);
        let flags = CBlitOptions { flags: 64, ..c };
        assert_eq!(bk_blit_options_to_text(&flags, null_mut(), 0, &mut n), BK_ERR_INVALID);
        // a buffer too small gets what fits and the full length
        let mut small = [0u8; 4];
        assert_eq!(bk_blit_options_to_text(&c, small.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!((&small, n), (b"{\"ar", t.len()));
    }
}

#[test]
fn tile_body_options_from_c_text_match_rust() {
    let text = r#"{"layer": 4, "mask": 6, "friction": 0.25, "restitution": 1, "user_data": 18446744073709551615}"#;
    unsafe {
        let mut c = BkTileBodyOptions::default();
        assert_eq!(bk_tile_body_options_from_text(text.as_ptr() as *const c_char, text.len(), &mut c), BK_OK);
        assert_eq!((c.layer, c.mask, c.friction, c.restitution, c.user_data), (4, 6, 0.25, 1.0, u64::MAX));
        let t = text_of(|b, cap, n| bk_tile_body_options_to_text(&c, b, cap, n));
        assert_eq!(t, TileBodyOptions::from_text(text).unwrap().to_text().unwrap());
        let mut d = BkTileBodyOptions::default();
        assert_eq!(bk_tile_body_options_default(&mut d), BK_OK);
        assert_eq!(text_of(|b, cap, n| bk_tile_body_options_to_text(&d, b, cap, n)), "{}");
        let before = c;
        for bad in [r#"{"friction": -1}"#, r#"{"layer": -1}"#, r#"{"user_data": 1.5}"#] {
            assert_eq!(
                bk_tile_body_options_from_text(bad.as_ptr() as *const c_char, bad.len(), &mut c),
                BK_ERR_INVALID,
                "{bad}"
            );
            assert_eq!(c, before);
        }
        let neg = BkTileBodyOptions { restitution: -0.5, ..c };
        let mut n = 0;
        assert_eq!(bk_tile_body_options_to_text(&neg, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_tile_body_options_to_text(null(), null_mut(), 0, &mut n), BK_ERR_NULL);
    }
}

#[test]
fn window_options_from_c_text_match_rust() {
    let text = r#"{"width": 640, "height": 360, "surface": "follow", "high_dpi": false, "min_width": 320,
        "min_height": 180, "window_mode": "maximized", "vsync": "immediate"}"#;
    unsafe {
        let mut c = bk_window_options(1, 1);
        assert_eq!(bk_window_options_from_text(text.as_ptr() as *const c_char, text.len(), &mut c), BK_OK);
        let want = WindowOptions {
            surface: BK_SURFACE_FOLLOW,
            high_dpi: 0,
            min_width: 320,
            min_height: 180,
            window_mode: BK_WINDOW_MAXIMIZED,
            vsync: BK_VSYNC_IMMEDIATE,
            ..bk_window_options(640, 360)
        };
        assert_eq!(c, want);
        assert_eq!(bk_window_options_check(&c), BK_OK);
        let t = text_of(|b, cap, n| bk_window_options_to_text(&c, b, cap, n));
        assert_eq!(WindowOptions::from_text(&t).unwrap(), want);
        let d = bk_window_options(5, 6);
        assert_eq!(text_of(|b, cap, n| bk_window_options_to_text(&d, b, cap, n)), r#"{"width": 5, "height": 6}"#);
        let before = c;
        for (bad, why) in [
            (r#"{"width": 5}"#, "missing key \"height\""),
            (r#"{"width": 5, "height": 5, "window_mode": "exclusive"}"#, "exclusive"),
            (r#"{"width": 5, "height": 5, "max_width": 4, "min_width": 5}"#, "larger than the maximum"),
            (r#"{"width": 5, "height": 5, "surface": "stretch"}"#, "stretch"),
            (r#"{"width": 5, "height": 5, "resizable": 1}"#, "true or false"),
        ] {
            assert_eq!(bk_window_options_from_text(bad.as_ptr() as *const c_char, bad.len(), &mut c), BK_ERR_INVALID);
            assert!(last().contains(why), "{bad}: {}", last());
            assert_eq!(c, before);
        }
        let mut n = 0;
        let bad = WindowOptions { vsync: 9, ..c };
        assert_eq!(bk_window_options_to_text(&bad, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_window_options_to_text(null(), null_mut(), 0, &mut n), BK_ERR_NULL);
    }
}

#[test]
fn mode_enums_are_c_numbers() {
    let pairs: [(u32, u32); 4] = [
        (SurfaceMode::Fixed.into(), BK_SURFACE_FIXED),
        (SurfaceMode::Follow.into(), BK_SURFACE_FOLLOW),
        (WindowMode::Borderless.into(), BK_WINDOW_BORDERLESS),
        (VsyncMode::Mailbox.into(), BK_VSYNC_MAILBOX),
    ];
    for (a, b) in pairs {
        assert_eq!(a, b);
    }
    for v in 0..13 {
        let s = CursorShape::try_from(v).unwrap();
        assert_eq!(u32::from(s), v);
        assert_eq!(Some(s.name()), cursor::cursor_name(v));
    }
    assert!(CursorShape::try_from(BK_CURSOR_AUTO).is_err());
    assert_eq!(CursorGrab::try_from(2), Ok(CursorGrab::Locked));
    assert_eq!(WindowOptions::new(3, 4).surface, u32::from(SurfaceMode::default()));
}
