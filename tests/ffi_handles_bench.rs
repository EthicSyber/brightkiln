//! The cost of C handles on hot drawing calls (0.36 1c1): many small calls, where a handle lookup weighs most.
//! `cargo test --release --no-default-features --test ffi_handles_bench -- --ignored --nocapture`
//! prints one row per call: nanoseconds per call, best of 5.
#![allow(clippy::missing_safety_doc)]

use brightkiln::*;
use std::time::Instant;

fn row(name: &str, calls: u32, mut f: impl FnMut()) {
    let mut best = f64::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        f();
        best = best.min(t.elapsed().as_secs_f64());
    }
    println!("{name:<40} {:>8.1} ns/call", best * 1e9 / calls as f64);
}

#[test]
#[ignore]
fn handle_costs() {
    unsafe {
        let mut dst = std::ptr::null_mut();
        let mut spr = std::ptr::null_mut();
        let mut font = std::ptr::null_mut();
        assert_eq!(bk_surface_new(1280, 720, &mut dst), BK_OK);
        assert_eq!(bk_surface_new(16, 16, &mut spr), BK_OK);
        assert_eq!(bk_surface_fill(spr, 0x80ff_8040), BK_OK);
        assert_eq!(bk_font_builtin(&mut font), BK_OK);
        let n = 100_000u32;
        row("bk_blit 16x16", n, || {
            for i in 0..n {
                bk_blit(dst, spr, (i % 1200) as i32, (i % 700) as i32);
            }
        });
        let mut o = std::mem::zeroed();
        assert_eq!(bk_blit_options_init(&mut o), BK_OK);
        row("bk_surface_blit_ex 16x16 (defaults)", n, || {
            for i in 0..n {
                bk_surface_blit_ex(dst, spr, (i % 1200) as f32, (i % 700) as f32, &o);
            }
        });
        row("bk_draw_rect 4x4", n, || {
            for i in 0..n {
                bk_draw_rect(dst, (i % 1200) as i32, (i % 700) as i32, 4, 4, 0xff00_00ff);
            }
        });
        let m = 1_000_000u32;
        row("bk_surface_set_pixel", m, || {
            for i in 0..m {
                bk_surface_set_pixel(dst, (i % 1280) as i32, (i / 1280 % 720) as i32, 0xffff_ffff);
            }
        });
        row("bk_surface_width", m, || {
            for _ in 0..m {
                std::hint::black_box(bk_surface_width(dst));
            }
        });
        let t = b"Score 12345";
        let k = 10_000u32;
        row("bk_font_draw 11 chars 16 px", k, || {
            for i in 0..k {
                bk_font_draw(
                    font,
                    dst,
                    t.as_ptr() as _,
                    t.len(),
                    (i % 1100) as i32,
                    (i % 700) as i32,
                    16.0,
                    0xffff_ffff,
                );
            }
        });
        assert_eq!(bk_font_free(font), BK_OK);
        assert_eq!(bk_surface_free(spr), BK_OK);
        assert_eq!(bk_surface_free(dst), BK_OK);
    }
}
