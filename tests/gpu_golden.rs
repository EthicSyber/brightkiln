//! The GPU renderer must agree with the software renderer. Runs on any adapter, including the
//! software Vulkan driver (llvmpipe) used in CI. Set BRIGHTKILN_REQUIRE_GPU=1 to fail, instead of
//! skip, when no adapter exists.
#![cfg(feature = "gpu")]

use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::sync::{Arc, OnceLock};

fn ctx() -> Option<Arc<GpuContext>> {
    static CTX: OnceLock<Option<Arc<GpuContext>>> = OnceLock::new();
    CTX.get_or_init(|| match GpuContext::new_headless() {
        Ok(c) => {
            eprintln!("GPU adapter: {}", c.adapter_name());
            Some(c)
        }
        Err(e) => {
            assert!(std::env::var("BRIGHTKILN_REQUIRE_GPU").is_err(), "GPU required but unavailable: {e}");
            eprintln!("SKIP: no GPU adapter ({e})");
            None
        }
    })
    .clone()
}

macro_rules! gpu {
    () => {
        match ctx() {
            Some(c) => c,
            None => return,
        }
    };
}

fn assert_close(name: &str, gpu: &Surface, sw: &Surface, tol: u8) {
    match gpu.diff(sw) {
        Some((max, _)) if max <= tol => {}
        other => {
            let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&dir).ok();
            std::fs::write(dir.join(format!("{name}-gpu.png")), imageio::encode_png(gpu).unwrap()).ok();
            std::fs::write(dir.join(format!("{name}-software.png")), imageio::encode_png(sw).unwrap()).ok();
            panic!("{name}: GPU and software differ: {other:?} (tolerance {tol}); images in target/golden-failures");
        }
    }
}

const fn c(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::new(r, g, b, a)
}

fn sprite() -> Surface {
    let mut s = Surface::new(24, 20);
    s.circle(12, 10, 9, c(255, 220, 80, 200));
    s.rect(Rect { x: 0, y: 0, w: 6, h: 6 }, c(10, 200, 90, 255));
    s.rect(Rect { x: 18, y: 14, w: 6, h: 6 }, c(200, 30, 30, 90));
    s
}

#[test]
fn a_new_canvas_is_transparent_like_a_new_surface() {
    let ctx = gpu!();
    let got = Canvas::new(&ctx, 19, 11).unwrap().read_pixels().unwrap();
    assert_eq!(got, Surface::new(19, 11));
}

#[test]
fn clear_matches_software_for_awkward_widths() {
    // Widths whose rows are not a multiple of 256 bytes exercise the readback padding.
    let ctx = gpu!();
    for (w, h) in [(1, 1), (37, 23), (64, 8), (65, 3), (300, 5)] {
        let mut canvas = Canvas::new(&ctx, w, h).unwrap();
        canvas.clear(c(10, 128, 250, 255));
        let mut sw = Surface::new(w, h);
        sw.fill(c(10, 128, 250, 255));
        assert_eq!(canvas.read_pixels().unwrap(), sw, "{w}x{h}");
    }
}

#[test]
fn opaque_rects_match_software_exactly() {
    let ctx = gpu!();
    let rects = [
        (Rect { x: 2, y: 3, w: 20, h: 10 }, c(220, 40, 40, 255)),
        (Rect { x: -5, y: -5, w: 12, h: 12 }, c(40, 220, 40, 255)), // partly off the top-left
        (Rect { x: 40, y: 20, w: 30, h: 30 }, c(40, 40, 220, 255)), // partly off the bottom-right
        (Rect { x: 10, y: 10, w: 0, h: 5 }, c(1, 2, 3, 255)),       // empty
        (Rect { x: 10, y: 10, w: -4, h: 5 }, c(1, 2, 3, 255)),      // negative size
        (Rect { x: 100, y: 100, w: 5, h: 5 }, c(1, 2, 3, 255)),     // fully off-canvas
    ];
    let mut canvas = Canvas::new(&ctx, 50, 30).unwrap();
    let mut sw = Surface::new(50, 30);
    canvas.clear(c(18, 20, 32, 255));
    sw.fill(c(18, 20, 32, 255));
    for (r, col) in rects {
        canvas.fill_rect(r, col);
        sw.rect(r, col);
    }
    assert_close("opaque_rects", &canvas.read_pixels().unwrap(), &sw, 0);
}

#[test]
fn translucent_rects_match_software_within_rounding() {
    let ctx = gpu!();
    let mut canvas = Canvas::new(&ctx, 64, 48).unwrap();
    let mut sw = Surface::new(64, 48);
    canvas.clear(c(30, 60, 90, 255));
    sw.fill(c(30, 60, 90, 255));
    for (i, col) in [c(255, 0, 0, 128), c(0, 255, 0, 64), c(0, 0, 255, 200), c(255, 255, 255, 1), c(9, 9, 9, 254)]
        .into_iter()
        .enumerate()
    {
        let r = Rect { x: 5 + i as i32 * 9, y: 4 + i as i32 * 6, w: 30, h: 25 };
        canvas.fill_rect(r, col);
        sw.rect(r, col);
    }
    assert_close("translucent_rects", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn translucent_over_transparent_matches_software() {
    // Blending onto alpha 0 is where straight-alpha formulas most easily disagree.
    let ctx = gpu!();
    let mut canvas = Canvas::new(&ctx, 20, 20).unwrap();
    let mut sw = Surface::new(20, 20);
    let r = Rect { x: 2, y: 2, w: 10, h: 10 };
    canvas.fill_rect(r, c(200, 100, 50, 100));
    sw.rect(r, c(200, 100, 50, 100));
    assert_close("translucent_over_transparent", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn sprites_match_software_including_clipping_and_order() {
    let ctx = gpu!();
    let sw_sprite = sprite();
    let img = GpuImage::from_surface(&ctx, &sw_sprite).unwrap();
    let mut canvas = Canvas::new(&ctx, 70, 50).unwrap();
    let mut sw = Surface::new(70, 50);
    canvas.clear(c(40, 40, 60, 255));
    sw.fill(c(40, 40, 60, 255));
    for (x, y) in [(10, 10), (30, 20), (-12, -10), (60, 40), (55, -8), (200, 200)] {
        canvas.blit(&img, x, y);
        sw.blit(&sw_sprite, x, y);
        // interleave flat quads so batching and draw order are exercised
        let r = Rect { x: x + 3, y: y + 3, w: 6, h: 6 };
        canvas.fill_rect(r, c(255, 0, 255, 160));
        sw.rect(r, c(255, 0, 255, 160));
    }
    assert_close("sprites", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn clear_discards_earlier_drawing_but_not_later_drawing() {
    let ctx = gpu!();
    let mut canvas = Canvas::new(&ctx, 16, 16).unwrap();
    let mut sw = Surface::new(16, 16);
    canvas.fill_rect(Rect { x: 0, y: 0, w: 16, h: 16 }, c(255, 0, 0, 255));
    canvas.clear(c(0, 0, 255, 255));
    canvas.fill_rect(Rect { x: 4, y: 4, w: 4, h: 4 }, c(0, 255, 0, 255));
    sw.fill(c(0, 0, 255, 255));
    sw.rect(Rect { x: 4, y: 4, w: 4, h: 4 }, c(0, 255, 0, 255));
    assert_close("clear_semantics", &canvas.read_pixels().unwrap(), &sw, 0);
}

#[test]
fn drawing_survives_a_flush_in_the_middle() {
    let ctx = gpu!();
    let mut canvas = Canvas::new(&ctx, 16, 16).unwrap();
    let mut sw = Surface::new(16, 16);
    canvas.clear(c(5, 5, 5, 255));
    sw.fill(c(5, 5, 5, 255));
    canvas.fill_rect(Rect { x: 1, y: 1, w: 8, h: 8 }, c(200, 0, 0, 255));
    sw.rect(Rect { x: 1, y: 1, w: 8, h: 8 }, c(200, 0, 0, 255));
    canvas.flush().unwrap();
    canvas.fill_rect(Rect { x: 5, y: 5, w: 8, h: 8 }, c(0, 0, 200, 128));
    sw.rect(Rect { x: 5, y: 5, w: 8, h: 8 }, c(0, 0, 200, 128));
    assert_close("flush_in_middle", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn extreme_coordinates_are_safe_and_still_correct() {
    let ctx = gpu!();
    let img = GpuImage::from_surface(&ctx, &sprite()).unwrap();
    let mut canvas = Canvas::new(&ctx, 24, 24).unwrap();
    let mut sw = Surface::new(24, 24);
    let s = sprite();
    for (x, y) in [(i32::MIN, i32::MIN), (i32::MAX, i32::MAX), (i32::MIN, 0), (0, i32::MAX)] {
        canvas.blit(&img, x, y);
        sw.blit(&s, x, y);
    }
    let huge = Rect { x: i32::MIN, y: i32::MIN, w: i32::MAX, h: i32::MAX };
    canvas.fill_rect(huge, c(1, 2, 3, 255));
    sw.rect(huge, c(1, 2, 3, 255));
    let edge = Rect { x: 10, y: -5, w: i32::MAX, h: 15 };
    canvas.fill_rect(edge, c(100, 100, 100, 255));
    sw.rect(edge, c(100, 100, 100, 255));
    assert_close("extreme", &canvas.read_pixels().unwrap(), &sw, 0);
}

#[test]
fn invalid_sizes_are_errors_not_panics() {
    let ctx = gpu!();
    assert!(Canvas::new(&ctx, 0, 10).is_err());
    assert!(Canvas::new(&ctx, 10, 0).is_err());
    assert!(Canvas::new(&ctx, u32::MAX, 1).is_err());
    // an empty image is legal and draws nothing
    let empty = GpuImage::from_surface(&ctx, &Surface::new(0, 5)).unwrap();
    let mut canvas = Canvas::new(&ctx, 8, 8).unwrap();
    canvas.blit(&empty, 0, 0);
    assert_eq!(canvas.read_pixels().unwrap(), Surface::new(8, 8));
}

#[derive(Debug, Clone)]
enum Op {
    Clear(u32),
    Rect(i32, i32, i32, i32, u32),
    Blit(i32, i32),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        1 => any::<u32>().prop_map(Op::Clear),
        6 => (-30i32..80, -30i32..70, -5i32..60, -5i32..60, any::<u32>()).prop_map(|(x, y, w, h, c)| Op::Rect(x, y, w, h, c)),
        3 => (-30i32..80, -30i32..70).prop_map(|(x, y)| Op::Blit(x, y)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn random_scenes_match_software(ops in proptest::collection::vec(op(), 1..25)) {
        let Some(ctx) = ctx() else { return Ok(()) };
        let s = sprite();
        let img = GpuImage::from_surface(&ctx, &s).unwrap();
        let mut canvas = Canvas::new(&ctx, 61, 47).unwrap();
        let mut sw = Surface::new(61, 47);
        for o in &ops {
            match o {
                Op::Clear(v) => { canvas.clear(Color::from_u32(*v)); sw.fill(Color::from_u32(*v)); }
                Op::Rect(x, y, w, h, v) => {
                    let r = Rect { x: *x, y: *y, w: *w, h: *h };
                    canvas.fill_rect(r, Color::from_u32(*v)); sw.rect(r, Color::from_u32(*v));
                }
                Op::Blit(x, y) => { canvas.blit(&img, *x, *y); sw.blit(&s, *x, *y); }
            }
        }
        let got = canvas.read_pixels().unwrap();
        let (max, _) = got.diff(&sw).unwrap();
        prop_assert!(max <= 2, "max channel difference {max}");
    }
}
