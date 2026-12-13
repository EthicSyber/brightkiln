//! Abuse the C ABI directly: null handles, bad lengths, absurd sizes, random call sequences.
// Newer clippy suggests `as_chunks`, which older toolchains lack (see lib.rs).
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{
    bk_animation_frame, bk_animation_new, bk_animation_step, bk_animation_time, bk_font_builtin, bk_font_load,
    bk_surface_from_rgba, bk_surface_load, bk_surface_new, surface_copy, surface_handle,
};

#[test]
fn null_handles_are_rejected_not_dereferenced() {
    unsafe {
        let mut out = 0u32;
        assert_eq!(bk_surface_fill(null_mut(), 0), BK_ERR_NULL);
        assert_eq!(bk_surface_set_pixel(null_mut(), 0, 0, 0), BK_ERR_NULL);
        assert_eq!(bk_surface_get_pixel(null(), 0, 0, &mut out), BK_ERR_NULL);
        assert_eq!(bk_draw_rect(null_mut(), 0, 0, 1, 1, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_rect_outline(null_mut(), 0, 0, 1, 1, 1, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_line(null_mut(), 0, 0, 1, 1, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_line_thick(null_mut(), 0, 0, 1, 1, 2.0, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_circle(null_mut(), 0, 0, 1, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_circle_outline(null_mut(), 0, 0, 1, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_polygon(null_mut(), null(), 0, 0), BK_ERR_NULL);
        assert_eq!(bk_blit(null_mut(), null(), 0, 0), BK_ERR_NULL);
        assert_eq!(bk_surface_width(null()), 0);
        assert_eq!(bk_surface_height(null()), 0);
        assert!(bk_surface_pixels(null()).is_null());
        bk_surface_free(null_mut());
        bk_font_free(null_mut());
        bk_buffer_free(null_mut(), 0);
        let s = bk_surface_new(4, 4);
        assert_eq!(bk_blit(s, null(), 0, 0), BK_ERR_NULL);
        assert_eq!(bk_blit(s, s, 0, 0), BK_ERR_INVALID); // self-blit
        assert_eq!(bk_surface_get_pixel(s, 99, 0, &mut out), BK_ERR_INVALID);
        assert_eq!(bk_surface_get_pixel(s, 0, 0, null_mut()), BK_ERR_NULL);
        bk_surface_free(s);
    }
}

#[test]
fn absurd_sizes_and_lengths_fail_cleanly() {
    unsafe {
        assert!(bk_surface_new(u32::MAX, u32::MAX).is_null());
        assert!(bk_surface_new(1 << 20, 1 << 20).is_null());
        let zero = bk_surface_new(0, 0); // empty surfaces are legal and inert
        assert!(!zero.is_null());
        assert_eq!(bk_draw_rect(zero, 0, 0, 5, 5, 0xffff_ffff), BK_OK);
        bk_surface_free(zero);
        assert!(bk_surface_from_rgba(2, 2, null(), 16).is_null());
        assert!(bk_surface_from_rgba(2, 2, [0u8; 15].as_ptr(), 15).is_null());
        assert!(bk_surface_load(null(), 10).is_null());
        assert!(bk_surface_load(null(), 0).is_null()); // empty input is a decode error
        let s = bk_surface_new(2, 2);
        assert_eq!(bk_draw_polygon(s, null(), usize::MAX, 0), BK_ERR_INVALID);
        assert_eq!(bk_draw_polygon(s, null(), 3, 0), BK_ERR_NULL);
        assert_eq!(bk_draw_polygon(s, null(), 0, 0), BK_OK);
        bk_surface_free(s);
    }
}

#[test]
fn encode_and_free_roundtrip() {
    unsafe {
        let s = bk_surface_new(5, 3);
        bk_surface_fill(s, 0x11223344);
        let (mut p, mut n) = (null_mut(), 0usize);
        assert_eq!(bk_surface_encode_png(s, &mut p, &mut n), BK_OK);
        assert!(!p.is_null() && n > 8);
        let back = bk_surface_load(p, n);
        assert!(!back.is_null());
        let mut px = 0u32;
        assert_eq!(bk_surface_get_pixel(back, 4, 2, &mut px), BK_OK);
        assert_eq!(px, 0x11223344);
        bk_buffer_free(p, n);
        bk_surface_free(back);
        bk_surface_free(s);
    }
}

#[test]
fn the_builtin_font_from_c() {
    unsafe {
        assert!(bk_font_builtin_data(null_mut()).is_null());
        let mut n = 0usize;
        let p = bk_font_builtin_data(&mut n);
        assert!(!p.is_null());
        assert_eq!(std::slice::from_raw_parts(p, n), brightkiln::Font::builtin_bytes());
        assert_eq!(bk_font_builtin_data(&mut n), p, "the same bytes every time");
        let (a, b) = (bk_font_builtin(), bk_font_load(p, n));
        assert!(!a.is_null() && !b.is_null() && a != b, "each call is a fresh font");
        let (mut w, mut h) = (0, 0);
        assert_eq!(bk_font_measure(a, b"".as_ptr() as _, 0, 16.0, &mut w, &mut h), BK_OK);
        assert_eq!((w, h), (0, 19), "the empty text is one line high");
        let text = "Move: \u{2190} \u{2192}  \u{2212}1";
        let (sa, sb) = (bk_surface_new(160, 40), bk_surface_new(160, 40));
        assert_eq!(bk_font_draw(a, sa, text.as_ptr() as _, text.len(), 2, 2, 20.0, 0xffff_ffff), BK_OK);
        assert_eq!(bk_font_draw(b, sb, text.as_ptr() as _, text.len(), 2, 2, 20.0, 0xffff_ffff), BK_OK);
        let px = |s: *mut Surface| std::slice::from_raw_parts(bk_surface_pixels(s), 160 * 40 * 4).to_vec();
        let ink = px(sa);
        assert_eq!(ink, px(sb), "the built-in font and its bytes loaded draw the same");
        assert!(ink.chunks(4).any(|p| p[3] > 0));
        bk_surface_free(sa);
        bk_surface_free(sb);
        bk_font_free(a);
        bk_font_free(b);
    }
}

#[test]
fn fonts_reject_garbage_and_bad_utf8() {
    unsafe {
        assert!(bk_font_load(null(), 5).is_null());
        assert!(bk_font_load([1u8, 2, 3].as_ptr(), 3).is_null());
        let ttf = include_bytes!("assets/DejaVuSans.ttf");
        let f = bk_font_load(ttf.as_ptr(), ttf.len());
        assert!(!f.is_null());
        let s = bk_surface_new(64, 32);
        let bad = [0xffu8, 0xfe, 0x41];
        assert_eq!(bk_font_draw(f, s, bad.as_ptr() as _, 3, 0, 0, 16.0, 0xffff_ffff), BK_ERR_INVALID);
        assert_eq!(bk_font_draw(f, s, null(), 3, 0, 0, 16.0, 0xffff_ffff), BK_ERR_INVALID);
        for px in [f32::NAN, f32::INFINITY, -5.0, 0.0, 1e30] {
            assert_eq!(bk_font_draw(f, s, b"Hi".as_ptr() as _, 2, 0, 0, px, 0xffff_ffff), BK_OK);
        }
        let (mut w, mut h) = (0, 0);
        assert_eq!(bk_font_measure(f, b"Hi".as_ptr() as _, 2, 16.0, &mut w, &mut h), BK_OK);
        assert!(w > 0 && h > 0);
        bk_surface_free(s);
        bk_font_free(f);
    }
}

#[derive(Debug, Clone)]
enum Op {
    Fill(u32),
    Rect(i32, i32, i32, i32, u32),
    RectOutline(i32, i32, i32, i32, i32, u32),
    Line(i32, i32, i32, i32, u32),
    Thick(i32, i32, i32, i32, f32, u32),
    Circle(i32, i32, i32, u32),
    CircleOutline(i32, i32, i32, u32),
    Poly(Vec<(i32, i32)>, u32),
    Pixel(i32, i32, u32),
    BlitOther(i32, i32),
    BlitEx(f32, f32, CBlitOptions),
    Clip(Option<(i32, i32, i32, i32)>),
}

fn op() -> impl Strategy<Value = Op> {
    let c = any::<u32>();
    prop_oneof![
        c.prop_map(Op::Fill),
        (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>(), c).prop_map(|(a, b, w, h, c)| Op::Rect(a, b, w, h, c)),
        (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>(), c)
            .prop_map(|(a, b, w, h, t, c)| Op::RectOutline(a, b, w, h, t, c)),
        (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>(), c).prop_map(|(a, b, x, y, c)| Op::Line(a, b, x, y, c)),
        (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>(), any::<f32>(), c)
            .prop_map(|(a, b, x, y, w, c)| Op::Thick(a, b, x, y, w, c)),
        (any::<i32>(), any::<i32>(), any::<i32>(), c).prop_map(|(x, y, r, c)| Op::Circle(x, y, r, c)),
        (any::<i32>(), any::<i32>(), any::<i32>(), c).prop_map(|(x, y, r, c)| Op::CircleOutline(x, y, r, c)),
        (proptest::collection::vec((any::<i32>(), any::<i32>()), 0..10), c).prop_map(|(p, c)| Op::Poly(p, c)),
        (any::<i32>(), any::<i32>(), c).prop_map(|(x, y, c)| Op::Pixel(x, y, c)),
        (any::<i32>(), any::<i32>()).prop_map(|(x, y)| Op::BlitOther(x, y)),
        (coord(), coord(), blit_options()).prop_map(|(x, y, o)| Op::BlitEx(x, y, o)),
        proptest::option::of((any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>())).prop_map(Op::Clip),
    ]
}

/// Mostly sensible numbers, sometimes anything at all (huge, infinite, NaN).
fn coord() -> impl Strategy<Value = f32> {
    prop_oneof![3 => -40.0f32..40.0, 1 => any::<f32>()]
}

fn blit_options() -> impl Strategy<Value = CBlitOptions> {
    let scale = prop_oneof![3 => 0.05f32..6.0, 1 => any::<f32>()];
    (
        (any::<i32>(), any::<i32>(), -2i32..12, -2i32..12),
        (coord(), coord(), scale.clone(), scale),
        (coord(), 0u32..16, any::<u8>(), any::<u32>(), 0u32..2),
    )
        .prop_map(|((ax, ay, aw, ah), (px, py, sx, sy), (angle, flags, alpha, tint, blend))| CBlitOptions {
            area_x: ax % 10,
            area_y: ay % 10,
            area_w: aw,
            area_h: ah,
            pivot_x: px,
            pivot_y: py,
            scale_x: sx,
            scale_y: sy,
            angle: angle * 10.0,
            flags,
            alpha,
            tint,
            blend,
        })
}

proptest! {
    #[test]
    fn random_call_sequences_never_crash_or_corrupt(ops in proptest::collection::vec(op(), 1..40)) {
        unsafe {
            let (s, other) = (bk_surface_new(33, 21), bk_surface_new(7, 9));
            for o in &ops {
                let code = match o {
                    Op::Fill(c) => bk_surface_fill(s, *c),
                    Op::Rect(a, b, w, h, c) => bk_draw_rect(s, *a, *b, *w, *h, *c),
                    Op::RectOutline(a, b, w, h, t, c) => bk_draw_rect_outline(s, *a, *b, *w, *h, *t, *c),
                    Op::Line(a, b, x, y, c) => bk_draw_line(s, *a, *b, *x, *y, *c),
                    Op::Thick(a, b, x, y, w, c) => bk_draw_line_thick(s, *a, *b, *x, *y, *w, *c),
                    Op::Circle(x, y, r, c) => bk_draw_circle(s, *x, *y, *r, *c),
                    Op::CircleOutline(x, y, r, c) => bk_draw_circle_outline(s, *x, *y, *r, *c),
                    Op::Poly(p, c) => {
                        let flat: Vec<i32> = p.iter().flat_map(|&(x, y)| [x, y]).collect();
                        bk_draw_polygon(s, flat.as_ptr(), p.len(), *c)
                    }
                    Op::Pixel(x, y, c) => bk_surface_set_pixel(s, *x, *y, *c),
                    Op::BlitOther(x, y) => bk_blit(s, other, *x, *y),
                    Op::BlitEx(x, y, o) => bk_surface_blit_ex(s, other, *x, *y, o),
                    Op::Clip(Some((x, y, w, h))) => bk_surface_set_clip(s, *x, *y, *w, *h),
                    Op::Clip(None) => bk_surface_reset_clip(s),
                };
                prop_assert_eq!(code, BK_OK);
                prop_assert_eq!((bk_surface_width(s), bk_surface_height(s)), (33, 21));
                let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
                prop_assert_eq!(bk_surface_clip(s, &mut x, &mut y, &mut w, &mut h), BK_OK);
                prop_assert!(x >= 0 && y >= 0 && w >= 0 && h >= 0 && x + w <= 33 && y + h <= 21);
            }
            bk_surface_free(s);
            bk_surface_free(other);
        }
    }
}

#[test]
fn native_version_matches_cargo_version() {
    let v = bk_version();
    let native = format!("{}.{}.{}", v >> 16, (v >> 8) & 0xff, v & 0xff);
    assert_eq!(native, env!("CARGO_PKG_VERSION"), "bk_version() is out of sync with Cargo.toml");
}

#[test]
fn blit_ex_options_reach_the_core_field_by_field() {
    // Every field set to something distinctive: a swapped or dropped field changes the picture.
    let mut src = Surface::new(7, 5);
    for i in 0..35u32 {
        src.set((i % 7) as i32, (i / 7) as i32, Color::from_u32(0x1020_30ff ^ i.wrapping_mul(0x0915_2a00)));
    }
    let c = CBlitOptions {
        area_x: 1,
        area_y: 1,
        area_w: 5,
        area_h: 3,
        pivot_x: 1.5,
        pivot_y: 0.5,
        scale_x: 2.5,
        scale_y: 1.75,
        angle: -20.0,
        flags: BK_BLIT_AREA | BK_BLIT_FLIP_X | BK_BLIT_TINT,
        alpha: 200,
        tint: 0xC0A0_80F0,
        blend: BK_BLEND_ADD,
    };
    let rust = BlitOptions {
        area: Some(Rect { x: 1, y: 1, w: 5, h: 3 }),
        pivot: (1.5, 0.5),
        scale: (2.5, 1.75),
        angle: -20.0,
        flip_x: true,
        flip_y: false,
        alpha: 200,
        tint: Color::from_u32(0xC0A0_80F0),
        blend: BlendMode::Add,
    };
    let mut want = Surface::new(24, 24);
    want.blit_ex(&src, 11.3, 9.8, &rust);
    unsafe {
        let mut def = CBlitOptions { flags: 9, ..c };
        assert_eq!(bk_blit_options_init(&mut def), BK_OK);
        assert_eq!(def, CBlitOptions::default());
        let (d, s) = (bk_surface_new(24, 24), surface_handle(&src));
        assert_eq!(bk_surface_blit_ex(d, s, 11.3, 9.8, &c), BK_OK);
        assert_eq!(surface_copy(d), want);
        assert!(want.as_bytes().chunks_exact(4).filter(|p| p[3] != 0).count() > 30);
        assert_eq!(bk_surface_blit_ex(d, s, 0.0, 0.0, &CBlitOptions { flags: 16, ..c }), BK_ERR_INVALID);
        assert_eq!(bk_surface_blit_ex(d, s, 0.0, 0.0, &CBlitOptions { blend: 2, ..c }), BK_ERR_INVALID);
        assert_eq!(bk_surface_blit_ex(d, d, 0.0, 0.0, null()), BK_ERR_INVALID);
        assert_eq!(bk_surface_blit_ex(null_mut(), s, 0.0, 0.0, null()), BK_ERR_NULL);
        assert_eq!(bk_surface_blit_ex(d, null(), 0.0, 0.0, null()), BK_ERR_NULL);
        // A null options pointer is the defaults: a plain blit.
        let (e, f) = (bk_surface_new(24, 24), bk_surface_new(24, 24));
        assert_eq!(bk_surface_blit_ex(e, s, 3.0, 4.0, null()), BK_OK);
        assert_eq!(bk_blit(f, s, 3, 4), BK_OK);
        assert_eq!(surface_copy(e), surface_copy(f));
        for p in [d, e, f, s] {
            bk_surface_free(p);
        }
    }
}

#[test]
fn sprite_sheets_and_animations_over_the_c_abi() {
    unsafe {
        let mut sh = SpriteSheet::default();
        assert_eq!(bk_sprite_sheet_init(&mut sh, 100, 70, 32, 32, 0, 0), BK_OK);
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        assert_eq!(bk_sprite_sheet_frame(&sh, 5, &mut x, &mut y, &mut w, &mut h), BK_OK);
        assert_eq!((x, y, w, h), (64, 32, 32, 32));
        assert_eq!(bk_sprite_sheet_frame(&sh, 6, null_mut(), null_mut(), null_mut(), null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_sprite_sheet_frame(null(), 0, null_mut(), null_mut(), null_mut(), null_mut()), BK_ERR_NULL);
        // A sheet filled in by hand that would overflow i32 is refused, not wrapped.
        let huge = SpriteSheet { frame_w: u32::MAX, frame_h: 1, margin: 0, spacing: 0, columns: 2, rows: 1 };
        assert_eq!(bk_sprite_sheet_frame(&huge, 1, &mut x, null_mut(), null_mut(), null_mut()), BK_ERR_INVALID);

        let frames = [3u32, 4];
        let times = [0.25f64, 0.5];
        let a = bk_animation_new(frames.as_ptr(), times.as_ptr(), 2, BK_ANIM_LOOP);
        assert!(!a.is_null());
        assert_eq!(bk_animation_update(a, 0.3), BK_OK);
        assert_eq!((bk_animation_frame(a), bk_animation_step(a)), (4, 1));
        assert_eq!(bk_animation_update(a, 0.45), BK_OK); // 0.75 s: the start again
        assert_eq!(bk_animation_frame(a), 3);
        bk_animation_free(a);
        assert!(bk_animation_new(null(), times.as_ptr(), 2, BK_ANIM_LOOP).is_null());
        assert!(bk_animation_new(frames.as_ptr(), times.as_ptr(), usize::MAX, BK_ANIM_LOOP).is_null());
        assert!(bk_animation_new(frames.as_ptr(), [0.1, f64::NAN].as_ptr(), 2, BK_ANIM_ONCE).is_null());
        assert!(bk_animation_new(frames.as_ptr(), times.as_ptr(), 2, 3).is_null());
        assert_eq!(bk_animation_set_time(null_mut(), 1.0), BK_ERR_NULL);
        assert_eq!((bk_animation_time(null()), bk_animation_step(null()), bk_animation_finished(null())), (0.0, 0, 0));
    }
}

#[test]
fn window_options_are_checked_and_surfaces_resize() {
    use brightkiln::window_size::WindowOptions;
    unsafe {
        let o = bk_window_options(320, 200);
        assert_eq!((o.width, o.height, o.surface, o.high_dpi, o.resizable), (320, 200, BK_SURFACE_FIXED, 1, 1));
        assert_eq!((o.min_width, o.min_height, o.max_width, o.max_height), (0, 0, 0, 0));
        assert_eq!((o.window_mode, o.vsync), (BK_WINDOW_WINDOWED, BK_VSYNC_FIFO));
        assert_eq!(bk_window_options_check(&o), BK_OK);
        assert_eq!(bk_window_options_check(null()), BK_ERR_NULL);
        for bad in [
            WindowOptions { surface: 7, ..o },
            WindowOptions { width: 0, ..o },
            WindowOptions { high_dpi: 3, ..o },
            WindowOptions { min_width: 400, max_width: 300, ..o },
            WindowOptions { window_mode: 9, ..o },
            WindowOptions { window_mode: BK_WINDOW_EXCLUSIVE, ..o },
            WindowOptions { vsync: 3, ..o },
        ] {
            assert_eq!(bk_window_options_check(&bad), BK_ERR_INVALID, "{bad:?}");
        }
        let modes = WindowOptions { window_mode: BK_WINDOW_MAXIMIZED, vsync: BK_VSYNC_IMMEDIATE, ..o };
        assert_eq!(bk_window_options_check(&modes), BK_OK);
        let s = bk_surface_new(4, 4);
        assert_eq!(bk_surface_resize(s, 8, 2), BK_OK);
        assert_eq!((bk_surface_width(s), bk_surface_height(s)), (8, 2));
        assert_eq!(bk_surface_resize(s, u32::MAX, u32::MAX), BK_ERR_INVALID);
        assert_eq!((bk_surface_width(s), bk_surface_height(s)), (8, 2));
        assert_eq!(bk_surface_resize(null_mut(), 1, 1), BK_ERR_NULL);
        bk_surface_free(s);
    }
}
