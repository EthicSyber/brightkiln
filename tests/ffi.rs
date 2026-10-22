//! Abuse the C ABI directly: null handles, bad lengths, absurd sizes, random call sequences.
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};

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
    ]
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
                };
                prop_assert_eq!(code, BK_OK);
                prop_assert_eq!((bk_surface_width(s), bk_surface_height(s)), (33, 21));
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
