//! The GPU renderer must agree with the software renderer. Runs on any adapter, including the
//! software Vulkan driver (llvmpipe) used in CI. Set BRIGHTKILN_REQUIRE_GPU=1 to fail, instead of
//! skip, when no adapter exists.
#![cfg(feature = "gpu")]

#[path = "support/chart_scene.rs"]
mod chart_scene;

#[path = "support/ui_scene.rs"]
mod ui_scene;

#[path = "support/ui_anim_scene.rs"]
mod ui_anim_scene;

use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
use brightkiln::{imageio, BlitOptions, Color, Font, Rect, Surface};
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

/// Opaque-only scenes have no blending, so the two renderers must agree on every pixel.
fn opaque_sprite() -> Surface {
    let mut s = Surface::new(24, 20);
    s.fill(c(30, 60, 200, 255));
    s.circle(12, 10, 9, c(255, 220, 80, 255));
    s.rect(Rect { x: 0, y: 0, w: 6, h: 6 }, c(10, 200, 90, 255));
    s.rect(Rect { x: 18, y: 14, w: 6, h: 6 }, c(200, 30, 30, 255));
    s
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn random_opaque_scenes_match_software_exactly(ops in proptest::collection::vec(op(), 1..25)) {
        let Some(ctx) = ctx() else { return Ok(()) };
        let s = opaque_sprite();
        let img = GpuImage::from_surface(&ctx, &s).unwrap();
        let mut canvas = Canvas::new(&ctx, 61, 47).unwrap();
        let mut sw = Surface::new(61, 47);
        let opaque = |v: u32| Color::from_u32(v | 0xff);
        for o in &ops {
            match o {
                Op::Clear(v) => { canvas.clear(opaque(*v)); sw.fill(opaque(*v)); }
                Op::Rect(x, y, w, h, v) => {
                    let r = Rect { x: *x, y: *y, w: *w, h: *h };
                    canvas.fill_rect(r, opaque(*v)); sw.rect(r, opaque(*v));
                }
                Op::Blit(x, y) => { canvas.blit(&img, *x, *y); sw.blit(&s, *x, *y); }
            }
        }
        let got = canvas.read_pixels().unwrap();
        prop_assert_eq!(got.diff(&sw), Some((0, 0)));
    }
}

// ---------------------------------------------------------------------------------------------
// Shapes: lines, circles, polygons, outlines. The same scene is drawn by the software renderer and
// by the GPU renderer through one trait, so each test below is written once.
// ---------------------------------------------------------------------------------------------

struct Sprite {
    sw: Surface,
    gpu: GpuImage,
}

trait Painter {
    fn clear(&mut self, c: Color);
    fn rect(&mut self, r: Rect, c: Color);
    fn rect_outline(&mut self, r: Rect, t: i32, c: Color);
    fn line(&mut self, a: (i32, i32), b: (i32, i32), c: Color);
    fn line_thick(&mut self, a: (i32, i32), b: (i32, i32), w: f32, c: Color);
    fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color);
    fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color);
    fn polygon(&mut self, pts: &[(i32, i32)], c: Color);
    fn blit(&mut self, s: &Sprite, x: i32, y: i32);
    fn text(&mut self, font: &mut Font, s: &str, x: i32, y: i32, px: f32, c: Color);
    fn blit_ex(&mut self, s: &Sprite, x: f32, y: f32, o: &BlitOptions);
    fn set_clip(&mut self, r: Option<Rect>);
}

impl Painter for Surface {
    fn clear(&mut self, c: Color) {
        self.fill(c)
    }
    fn rect(&mut self, r: Rect, c: Color) {
        Surface::rect(self, r, c)
    }
    fn rect_outline(&mut self, r: Rect, t: i32, c: Color) {
        Surface::rect_outline(self, r, t, c)
    }
    fn line(&mut self, a: (i32, i32), b: (i32, i32), c: Color) {
        Surface::line(self, a.0, a.1, b.0, b.1, c)
    }
    fn line_thick(&mut self, a: (i32, i32), b: (i32, i32), w: f32, c: Color) {
        Surface::line_thick(self, a.0, a.1, b.0, b.1, w, c)
    }
    fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        Surface::circle(self, cx, cy, r, c)
    }
    fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        Surface::circle_outline(self, cx, cy, r, c)
    }
    fn polygon(&mut self, pts: &[(i32, i32)], c: Color) {
        Surface::polygon(self, pts, c)
    }
    fn blit(&mut self, s: &Sprite, x: i32, y: i32) {
        Surface::blit(self, &s.sw, x, y)
    }
    fn text(&mut self, font: &mut Font, s: &str, x: i32, y: i32, px: f32, c: Color) {
        font.draw(self, s, x, y, px, c)
    }
    fn blit_ex(&mut self, s: &Sprite, x: f32, y: f32, o: &BlitOptions) {
        Surface::blit_ex(self, &s.sw, x, y, o)
    }
    fn set_clip(&mut self, r: Option<Rect>) {
        Surface::set_clip(self, r)
    }
}

impl Painter for Canvas {
    fn clear(&mut self, c: Color) {
        Canvas::clear(self, c)
    }
    fn rect(&mut self, r: Rect, c: Color) {
        self.fill_rect(r, c)
    }
    fn rect_outline(&mut self, r: Rect, t: i32, c: Color) {
        Canvas::rect_outline(self, r, t, c)
    }
    fn line(&mut self, a: (i32, i32), b: (i32, i32), c: Color) {
        Canvas::line(self, a.0, a.1, b.0, b.1, c)
    }
    fn line_thick(&mut self, a: (i32, i32), b: (i32, i32), w: f32, c: Color) {
        Canvas::line_thick(self, a.0, a.1, b.0, b.1, w, c)
    }
    fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        self.fill_circle(cx, cy, r, c)
    }
    fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        Canvas::circle_outline(self, cx, cy, r, c)
    }
    fn polygon(&mut self, pts: &[(i32, i32)], c: Color) {
        self.fill_polygon(pts, c)
    }
    fn blit(&mut self, s: &Sprite, x: i32, y: i32) {
        Canvas::blit(self, &s.gpu, x, y)
    }
    fn text(&mut self, font: &mut Font, s: &str, x: i32, y: i32, px: f32, c: Color) {
        self.draw_text(font, s, x, y, px, c)
    }
    fn blit_ex(&mut self, s: &Sprite, x: f32, y: f32, o: &BlitOptions) {
        Canvas::blit_ex(self, &s.gpu, x, y, o)
    }
    fn set_clip(&mut self, r: Option<Rect>) {
        Canvas::set_clip(self, r)
    }
}

fn make_sprite(ctx: &Arc<GpuContext>) -> Sprite {
    let sw = sprite();
    let gpu = GpuImage::from_surface(ctx, &sw).unwrap();
    Sprite { sw, gpu }
}

const BG: Color = c(10, 12, 20, 255);
const FG: Color = c(240, 120, 60, 255);
const SEE_THROUGH: Color = c(240, 120, 60, 100);

/// Draw the same scene on a fresh GPU canvas and a fresh software surface, and compare.
fn compare(ctx: &Arc<GpuContext>, name: &str, size: (u32, u32), tol: u8, draw: impl Fn(&mut dyn Painter)) {
    let mut canvas = Canvas::new(ctx, size.0, size.1).unwrap();
    let mut sw = Surface::new(size.0, size.1);
    Painter::clear(&mut canvas, BG);
    Painter::clear(&mut sw, BG);
    draw(&mut canvas);
    draw(&mut sw);
    assert_close(name, &canvas.read_pixels().unwrap(), &sw, tol);
}

#[test]
fn circles_match_software_exactly() {
    let ctx = gpu!();
    let centres = [(20, 20), (0, 0), (63, 63), (-5, 30), (30, 70), (100, 100), (31, 32)];
    for r in 0..=40 {
        for (cx, cy) in centres {
            compare(&ctx, &format!("circle_r{r}_at_{cx}_{cy}"), (64, 64), 0, |p| p.circle(cx, cy, r, FG));
            compare(&ctx, &format!("ring_r{r}_at_{cx}_{cy}"), (64, 64), 0, |p| p.circle_outline(cx, cy, r, FG));
        }
    }
    for r in [1, 5, 17, 33] {
        compare(&ctx, &format!("circle_alpha_r{r}"), (64, 64), 2, |p| p.circle(30, 30, r, SEE_THROUGH));
        compare(&ctx, &format!("ring_alpha_r{r}"), (64, 64), 2, |p| p.circle_outline(30, 30, r, SEE_THROUGH));
    }
    compare(&ctx, "negative_radius", (16, 16), 0, |p| {
        p.circle(8, 8, -3, FG);
        p.circle_outline(8, 8, -1, FG);
    });
}

#[test]
fn large_circles_fall_back_to_exact_cpu_spans() {
    // Radii beyond what the shader can compute exactly in f32 must still match, bit for bit.
    let ctx = gpu!();
    let cases = [
        (20, 20, 2048),
        (20, 20, 2049),
        (20, 20, 3000),
        (-3000, 20, 3010),
        (20, 20, 100_000),
        (1 << 22, 5, 2048),
        ((1 << 22) + 1, 5, 40),
        (i32::MAX, i32::MIN, i32::MAX),
        (i32::MIN, i32::MAX, i32::MAX),
        (0, 0, i32::MAX),
    ];
    for (cx, cy, r) in cases {
        compare(&ctx, &format!("big_circle_{cx}_{cy}_{r}"), (40, 40), 0, |p| p.circle(cx, cy, r, FG));
        compare(&ctx, &format!("big_ring_{cx}_{cy}_{r}"), (40, 40), 0, |p| p.circle_outline(cx, cy, r, FG));
    }
}

#[test]
fn lines_match_software_exactly_in_every_direction() {
    let ctx = gpu!();
    // 64 directions around a centre covers every octant, plus axis-aligned and diagonal cases.
    for i in 0..64 {
        let a = i as f64 * std::f64::consts::TAU / 64.0;
        let end = (32 + (28.0 * a.cos()).round() as i32, 32 + (28.0 * a.sin()).round() as i32);
        compare(&ctx, &format!("line_dir{i}"), (64, 64), 0, |p| p.line((32, 32), end, FG));
    }
    let cases: [((i32, i32), (i32, i32)); 12] = [
        ((5, 5), (5, 5)),   // a single point
        ((0, 0), (63, 63)), // corner to corner
        ((63, 0), (0, 63)),
        ((-20, 5), (90, 40)),     // enters and leaves the canvas
        ((-50, -50), (-10, -10)), // entirely off-canvas
        ((10, -30), (12, 120)),   // steep, crosses top and bottom
        ((-30, 10), (120, 12)),   // shallow, crosses both sides
        ((3, 40), (60, 40)),      // horizontal
        ((40, 3), (40, 60)),      // vertical
        ((i32::MIN, i32::MIN), (i32::MAX, i32::MAX)),
        ((i32::MIN, 7), (i32::MAX, 7)),
        ((7, i32::MIN), (30, i32::MAX)),
    ];
    for (n, (a, b)) in cases.into_iter().enumerate() {
        compare(&ctx, &format!("line_case{n}"), (64, 64), 0, |p| p.line(a, b, FG));
        compare(&ctx, &format!("line_alpha_case{n}"), (64, 64), 2, |p| p.line(a, b, SEE_THROUGH));
    }
}

#[test]
fn thick_lines_match_software_exactly() {
    let ctx = gpu!();
    let widths = [0.5, 1.0, 1.5, 2.0, 3.0, 8.0, 21.5, 0.0, -2.0, f32::NAN, f32::INFINITY, 1e9];
    let segments: [((i32, i32), (i32, i32)); 6] = [
        ((8, 8), (55, 40)),
        ((8, 50), (55, 10)),
        ((10, 32), (54, 32)),
        ((32, 5), (32, 58)),
        ((20, 20), (20, 20)), // zero length
        ((-40, 10), (120, 50)),
    ];
    for (wi, w) in widths.into_iter().enumerate() {
        for (si, (a, b)) in segments.into_iter().enumerate() {
            compare(&ctx, &format!("thick_w{wi}_seg{si}"), (64, 64), 0, |p| p.line_thick(a, b, w, FG));
        }
    }
    compare(&ctx, "thick_alpha", (64, 64), 2, |p| p.line_thick((6, 6), (58, 40), 5.0, SEE_THROUGH));
}

#[test]
fn polygons_match_software_exactly() {
    let ctx = gpu!();
    let shapes: Vec<(&str, Vec<(i32, i32)>)> = vec![
        ("triangle", vec![(5, 5), (58, 12), (20, 55)]),
        ("hexagon", vec![(32, 4), (56, 18), (56, 44), (32, 58), (8, 44), (8, 18)]),
        ("concave_arrow", vec![(5, 30), (30, 5), (30, 20), (58, 20), (58, 40), (30, 40), (30, 58)]),
        ("pentagram_self_intersecting", vec![(32, 3), (50, 58), (4, 22), (60, 22), (14, 58)]),
        ("bowtie", vec![(5, 5), (58, 58), (58, 5), (5, 58)]),
        ("two_points", vec![(5, 5), (50, 50)]),
        ("one_point", vec![(5, 5)]),
        ("empty", vec![]),
        ("collinear", vec![(5, 5), (30, 30), (55, 55)]),
        ("partly_off_canvas", vec![(-20, -20), (80, 10), (30, 90)]),
        ("fully_off_canvas", vec![(100, 100), (150, 100), (120, 150)]),
        ("extreme", vec![(i32::MIN, i32::MIN), (i32::MAX, 0), (0, i32::MAX)]),
        ("extreme_2", vec![(i32::MIN, 10), (i32::MAX, 10), (i32::MAX, 40), (i32::MIN, 40)]),
        ("repeated_vertices", vec![(10, 10), (10, 10), (50, 10), (50, 10), (30, 50)]),
    ];
    for (name, pts) in &shapes {
        compare(&ctx, &format!("polygon_{name}"), (64, 64), 0, |p| p.polygon(pts, FG));
    }
    // overlapping translucent shapes: every pixel must be blended exactly once per shape
    compare(&ctx, "polygon_alpha", (64, 64), 2, |p| {
        p.polygon(&shapes[3].1, SEE_THROUGH);
        p.polygon(&shapes[0].1, c(20, 200, 90, 90));
    });
}

#[test]
fn rect_outlines_match_software_exactly() {
    let ctx = gpu!();
    let rects = [
        Rect { x: 5, y: 5, w: 40, h: 30 },
        Rect { x: -10, y: -10, w: 50, h: 40 },
        Rect { x: 40, y: 40, w: 60, h: 60 },
        Rect { x: 10, y: 10, w: 3, h: 3 },
        Rect { x: 10, y: 10, w: 1, h: 1 },
        Rect { x: 10, y: 10, w: 0, h: 9 },
        Rect { x: 10, y: 10, w: -5, h: 9 },
        Rect { x: i32::MAX - 1, y: 0, w: i32::MAX, h: 5 },
        Rect { x: i32::MIN, y: i32::MIN, w: i32::MAX, h: i32::MAX },
    ];
    for (ri, r) in rects.into_iter().enumerate() {
        for t in [i32::MIN, -1, 0, 1, 2, 3, 7, 25, i32::MAX] {
            compare(&ctx, &format!("outline_r{ri}_t{t}"), (64, 64), 0, |p| p.rect_outline(r, t, FG));
        }
    }
    compare(&ctx, "outline_alpha", (64, 64), 2, |p| p.rect_outline(rects[0], 4, SEE_THROUGH));
}

#[test]
fn mixed_scene_with_every_primitive_keeps_draw_order() {
    let ctx = gpu!();
    let sprite = make_sprite(&ctx);
    compare(&ctx, "mixed_scene", (96, 72), 2, |p| {
        p.rect(Rect { x: 4, y: 4, w: 88, h: 64 }, c(30, 40, 90, 255));
        p.circle(48, 36, 30, c(200, 60, 60, 180));
        p.polygon(&[(10, 60), (48, 8), (86, 60)], c(60, 200, 90, 140));
        p.line_thick((6, 6), (90, 66), 4.0, c(255, 255, 255, 200));
        p.circle_outline(48, 36, 20, c(0, 0, 0, 255));
        p.blit(&sprite, 30, 20);
        p.rect_outline(Rect { x: 2, y: 2, w: 92, h: 68 }, 2, c(255, 220, 0, 255));
        p.line((0, 71), (95, 0), c(0, 255, 255, 128));
    });
}

#[derive(Debug, Clone)]
enum ShapeOp {
    Clear(u32),
    Rect(i32, i32, i32, i32, u32),
    Outline(i32, i32, i32, i32, i32, u32),
    Line(i32, i32, i32, i32, u32),
    Thick(i32, i32, i32, i32, f32, u32),
    Circle(i32, i32, i32, u32),
    Ring(i32, i32, i32, u32),
    Poly(Vec<(i32, i32)>, u32),
    Blit(i32, i32),
}

fn shape_op() -> impl Strategy<Value = ShapeOp> {
    let x = -40i32..110;
    let y = -40i32..90;
    prop_oneof![
        1 => any::<u32>().prop_map(ShapeOp::Clear),
        3 => (x.clone(), y.clone(), -5i32..70, -5i32..70, any::<u32>()).prop_map(|(a, b, w, h, c)| ShapeOp::Rect(a, b, w, h, c)),
        2 => (x.clone(), y.clone(), -5i32..70, -5i32..70, -2i32..12, any::<u32>()).prop_map(|(a, b, w, h, t, c)| ShapeOp::Outline(a, b, w, h, t, c)),
        3 => (x.clone(), y.clone(), x.clone(), y.clone(), any::<u32>()).prop_map(|(a, b, p, q, c)| ShapeOp::Line(a, b, p, q, c)),
        2 => (x.clone(), y.clone(), x.clone(), y.clone(), 0.0f32..12.0, any::<u32>()).prop_map(|(a, b, p, q, w, c)| ShapeOp::Thick(a, b, p, q, w, c)),
        3 => (x.clone(), y.clone(), -2i32..50, any::<u32>()).prop_map(|(a, b, r, c)| ShapeOp::Circle(a, b, r, c)),
        2 => (x.clone(), y.clone(), -2i32..50, any::<u32>()).prop_map(|(a, b, r, c)| ShapeOp::Ring(a, b, r, c)),
        3 => (proptest::collection::vec((x.clone(), y.clone()), 0..8), any::<u32>()).prop_map(|(p, c)| ShapeOp::Poly(p, c)),
        2 => (x, y).prop_map(|(a, b)| ShapeOp::Blit(a, b)),
    ]
}

fn colour(v: u32, opaque: bool) -> Color {
    Color::from_u32(if opaque { v | 0xff } else { v })
}

fn apply(p: &mut dyn Painter, sprite: &Sprite, o: &ShapeOp, opaque: bool) {
    let k = |v: &u32| colour(*v, opaque);
    match o {
        ShapeOp::Clear(v) => p.clear(colour(*v, true)), // a translucent clear would be a no-op on alpha-less targets
        ShapeOp::Rect(a, b, w, h, v) => p.rect(Rect { x: *a, y: *b, w: *w, h: *h }, k(v)),
        ShapeOp::Outline(a, b, w, h, t, v) => p.rect_outline(Rect { x: *a, y: *b, w: *w, h: *h }, *t, k(v)),
        ShapeOp::Line(a, b, x, y, v) => p.line((*a, *b), (*x, *y), k(v)),
        ShapeOp::Thick(a, b, x, y, w, v) => p.line_thick((*a, *b), (*x, *y), *w, k(v)),
        ShapeOp::Circle(a, b, r, v) => p.circle(*a, *b, *r, k(v)),
        ShapeOp::Ring(a, b, r, v) => p.circle_outline(*a, *b, *r, k(v)),
        ShapeOp::Poly(pts, v) => p.polygon(pts, k(v)),
        ShapeOp::Blit(a, b) => p.blit(sprite, *a, *b),
    }
}

fn run_scene(ctx: &Arc<GpuContext>, ops: &[ShapeOp], sprite: &Sprite, opaque: bool) -> (Surface, Surface) {
    let mut canvas = Canvas::new(ctx, 67, 53).unwrap();
    let mut sw = Surface::new(67, 53);
    for o in ops {
        apply(&mut canvas, sprite, o, opaque);
        apply(&mut sw, sprite, o, opaque);
    }
    (canvas.read_pixels().unwrap(), sw)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    /// With opaque colours and an opaque sprite there is no blending, so geometry, clipping and
    /// draw order must agree on every single pixel, for every shape type at once.
    #[test]
    fn random_opaque_shape_scenes_match_software_exactly(ops in proptest::collection::vec(shape_op(), 1..30)) {
        let Some(ctx) = ctx() else { return Ok(()) };
        let sw_sprite = opaque_sprite();
        let sprite = Sprite { gpu: GpuImage::from_surface(&ctx, &sw_sprite).unwrap(), sw: sw_sprite };
        let (got, want) = run_scene(&ctx, &ops, &sprite, true);
        prop_assert_eq!(got.diff(&want), Some((0, 0)));
    }

    /// Translucent blending differs from software only by rounding, at most 1 per layer. Short
    /// scenes keep the layer count (and so the allowed error) small and meaningful.
    #[test]
    fn short_translucent_scenes_stay_within_rounding(ops in proptest::collection::vec(shape_op(), 1..4)) {
        let Some(ctx) = ctx() else { return Ok(()) };
        let sprite = make_sprite(&ctx);
        let (got, want) = run_scene(&ctx, &ops, &sprite, false);
        let (max, _) = got.diff(&want).unwrap();
        prop_assert!(max <= 4, "max channel difference {max} after {} ops", ops.len());
    }
}

/// At large radii f32 cannot tell d^2 = r^2 + 1 from d^2 = r^2, so a shader-only circle would get
/// these pixels wrong. Each case places pixel (10, 10) at an integer offset (dx, dy) from the centre
/// whose squared distance is a hair outside (or exactly on) the boundary, e.g. 28680^2 + 8801^2 =
/// 30000^2 + 1. Radii beyond the shader's exact range must take the exact CPU path and agree.
#[test]
fn huge_circle_boundary_near_ties_are_exact() {
    let ctx = gpu!();
    let cases = [
        (30_000, 28_680, 8_801),   // d^2 = r^2 + 1      (outside a filled circle)
        (30_000, 11_815, 27_576),  // d^2 = r^2 + r + 1  (just outside a ring)
        (30_000, 10_560, 28_080),  // d^2 = r^2          (exactly on the boundary: inside)
        (100_000, 48_320, 87_551), // d^2 = r^2 + 1
    ];
    for (r, dx, dy) in cases {
        for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (cx, cy) = (10 - sx * dx, 10 - sy * dy);
            compare(&ctx, &format!("tie_fill_r{r}_{dx}_{dy}_{sx}_{sy}"), (40, 40), 0, |p| p.circle(cx, cy, r, FG));
            compare(&ctx, &format!("tie_ring_r{r}_{dx}_{dy}_{sx}_{sy}"), (40, 40), 0, |p| {
                p.circle_outline(cx, cy, r, FG)
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Text: the GPU draws glyph bitmaps from an atlas. Glyph positions come from the same layout code as
// the software renderer, so the two must agree up to blending rounding.
// ---------------------------------------------------------------------------------------------

fn dejavu() -> Font {
    Font::from_bytes(include_bytes!("assets/DejaVuSans.ttf")).unwrap()
}

/// Like `compare`, for scenes that need a font.
fn compare_text(
    ctx: &Arc<GpuContext>,
    name: &str,
    size: (u32, u32),
    tol: u8,
    font: &mut Font,
    draw: impl Fn(&mut dyn Painter, &mut Font),
) {
    let mut canvas = Canvas::new(ctx, size.0, size.1).unwrap();
    let mut sw = Surface::new(size.0, size.1);
    Painter::clear(&mut canvas, BG);
    Painter::clear(&mut sw, BG);
    draw(&mut canvas, font);
    draw(&mut sw, font);
    assert_close(name, &canvas.read_pixels().unwrap(), &sw, tol);
}

#[test]
fn text_matches_software_across_strings_and_sizes() {
    let ctx = gpu!();
    let mut font = dejavu();
    let strings = [
        "Hello, brightkiln!",
        "Line one\nline two\n\nline four",
        "Wörld ✓ 日本語 ÀÉÎ", // includes glyphs this font lacks
        "iiiiWWWW",
        "  spaces  ",
        "",
        "\n",
        "0123456789 .,;:!?",
    ];
    for (si, s) in strings.iter().enumerate() {
        for px in [8.0, 12.5, 16.0, 24.0, 48.0] {
            compare_text(&ctx, &format!("text_s{si}_px{px}"), (300, 160), 2, &mut font, |p, f| {
                p.text(f, s, 6, 4, px, FG)
            });
        }
    }
}

#[test]
fn text_is_clipped_like_software_at_every_edge_and_extreme() {
    let ctx = gpu!();
    let mut font = dejavu();
    let positions = [
        (-30, -5),
        (-200, 10),
        (150, 100),
        (250, 130),
        (5000, 5000),
        (-5000, -5000),
        (i32::MIN, i32::MIN),
        (i32::MAX, i32::MAX),
        (i32::MIN, 20),
        (20, i32::MAX),
    ];
    for (i, (x, y)) in positions.into_iter().enumerate() {
        compare_text(&ctx, &format!("text_pos{i}"), (160, 120), 2, &mut font, |p, f| {
            p.text(f, "Clip me\nplease", x, y, 24.0, FG)
        });
    }
}

#[test]
fn text_with_bad_sizes_behaves_like_software() {
    let ctx = gpu!();
    let mut font = dejavu();
    for px in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 0.0, 0.5, 1e30, 512.0, 513.0] {
        compare_text(&ctx, &format!("text_px{px}"), (200, 120), 2, &mut font, |p, f| p.text(f, "Ag", 2, 2, px, FG));
    }
}

#[test]
fn translucent_and_overlapping_text_stays_within_rounding() {
    let ctx = gpu!();
    let mut font = dejavu();
    compare_text(&ctx, "text_alpha", (220, 90), 3, &mut font, |p, f| {
        p.text(f, "Overlap", 10, 10, 40.0, c(255, 255, 255, 128));
        p.text(f, "Overlap", 14, 18, 40.0, c(255, 80, 80, 160));
    });
}

#[test]
fn text_keeps_draw_order_with_shapes() {
    let ctx = gpu!();
    let mut font = dejavu();
    // Up to four translucent layers meet here (anti-aliased text, a translucent circle, more text), and each
    // can differ from software by 1 through blending rounding, so the allowed difference is the layer count.
    compare_text(&ctx, "text_order", (200, 100), 4, &mut font, |p, f| {
        p.rect(Rect { x: 10, y: 10, w: 120, h: 40 }, c(40, 90, 200, 255));
        p.text(f, "above", 14, 14, 28.0, c(255, 255, 0, 255));
        p.circle(60, 30, 24, c(200, 40, 40, 150));
        p.text(f, "over", 40, 20, 28.0, c(255, 255, 255, 255));
        p.line((0, 99), (199, 0), c(0, 255, 0, 255));
    });
}

#[test]
fn the_glyph_atlas_survives_growth_reuse_and_a_reset() {
    // ~1,350 large glyph bitmaps overflow the sixteen 1024x1024 pages, forcing the atlas to start over.
    // Drawing must stay correct before, across and after that, including glyphs it had to re-create.
    let ctx = gpu!();
    let mut font = dejavu();
    let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    for px in (150..=200).step_by(2) {
        let px = px as f32;
        compare_text(&ctx, &format!("atlas_px{px}"), (96, 96), 2, &mut font, |p, f| {
            p.text(f, alphabet, -40, -20, px, FG)
        });
    }
    for px in [8.0, 24.0, 150.0, 200.0] {
        compare_text(&ctx, &format!("atlas_again_px{px}"), (160, 100), 2, &mut font, |p, f| {
            p.text(f, "Hello again", 4, 4, px, FG)
        });
    }
}

#[test]
fn two_fonts_and_two_canvases_share_one_atlas_correctly() {
    let ctx = gpu!();
    let (mut a, mut b) = (dejavu(), dejavu());
    let (mut c1, mut c2) = (Canvas::new(&ctx, 120, 40).unwrap(), Canvas::new(&ctx, 120, 40).unwrap());
    let (mut s1, mut s2) = (Surface::new(120, 40), Surface::new(120, 40));
    for p in [&mut c1 as &mut dyn Painter, &mut s1, &mut c2, &mut s2] {
        p.clear(BG);
    }
    c1.draw_text(&mut a, "first", 2, 2, 24.0, FG);
    a.draw(&mut s1, "first", 2, 2, 24.0, FG);
    c2.draw_text(&mut b, "second", 2, 2, 24.0, c(120, 220, 255, 255));
    b.draw(&mut s2, "second", 2, 2, 24.0, c(120, 220, 255, 255));
    assert_close("two_canvases_1", &c1.read_pixels().unwrap(), &s1, 2);
    assert_close("two_canvases_2", &c2.read_pixels().unwrap(), &s2, 2);
}

// ---------------------------------------------------------------------------------------------
// Transformed blits and the clip rectangle (0.23.0).
// ---------------------------------------------------------------------------------------------

/// An opaque sprite whose every texel differs from its neighbours, so a texel off by one shows.
fn texel_sprite(w: u32, h: u32) -> Surface {
    let mut s = Surface::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let v = (x * 37 + y * 101) as u32;
            s.set(x, y, c((v * 7) as u8, (v * 13 + y as u32) as u8, (x * 29) as u8, 255));
        }
    }
    s
}

fn sprite_of(ctx: &Arc<GpuContext>, sw: Surface) -> Sprite {
    let gpu = GpuImage::from_surface(ctx, &sw).unwrap();
    Sprite { sw, gpu }
}

/// A spread of transforms: quarter turns, odd angles, flips, pivots, areas, fractional positions.
fn transforms() -> Vec<(f32, f32, BlitOptions)> {
    let mut out = Vec::new();
    let angles = [0.0, 90.0, 180.0, 270.0, -90.0, 33.0, -121.5, 45.0, 7.25, 359.9];
    let scales = [(1.0, 1.0), (2.0, 2.0), (0.5, 0.75), (3.0, 1.25), (0.3, 0.3), (-1.0, 1.0)];
    let places = [(30.0, 22.0), (30.4, 21.6), (-4.3, 40.7), (63.5, 0.5)];
    let mut i = 0usize;
    for &angle in &angles {
        for &scale in &scales {
            for &(x, y) in &places {
                i += 1;
                let o = BlitOptions {
                    angle,
                    scale,
                    flip_x: i.is_multiple_of(3),
                    flip_y: i.is_multiple_of(5),
                    pivot: if i.is_multiple_of(2) { (6.5, 4.0) } else { (0.0, 0.0) },
                    area: (i % 4 == 1).then_some(Rect { x: 2, y: 1, w: 9, h: 7 }),
                    ..Default::default()
                };
                out.push((x, y, o));
            }
        }
    }
    out
}

#[test]
fn blit_ex_matches_software_exactly() {
    let ctx = gpu!();
    let sp = sprite_of(&ctx, texel_sprite(13, 9));
    for (n, (x, y, o)) in transforms().into_iter().enumerate() {
        compare(&ctx, &format!("blit_ex_{n}"), (64, 48), 0, |p| p.blit_ex(&sp, x, y, &o));
    }
}

#[test]
fn blit_ex_with_default_options_is_a_plain_blit() {
    let ctx = gpu!();
    let sp = sprite_of(&ctx, texel_sprite(13, 9));
    for (x, y) in [(3.0f32, 4.0f32), (3.5, 4.5), (3.49, -2.51), (-20.0, -20.0)] {
        let mut a = Canvas::new(&ctx, 32, 24).unwrap();
        let mut b = Canvas::new(&ctx, 32, 24).unwrap();
        a.blit_ex(&sp.gpu, x, y, &BlitOptions::default());
        // nearest pixel, halves rounding down
        b.blit(&sp.gpu, (x - 0.5).ceil() as i32, (y - 0.5).ceil() as i32);
        assert_eq!(a.read_pixels().unwrap(), b.read_pixels().unwrap(), "{x},{y}");
    }
}

#[test]
fn faded_and_translucent_blit_ex_matches_software_within_rounding() {
    let ctx = gpu!();
    let sp = make_sprite(&ctx); // translucent texels
    for (n, alpha) in [255u8, 200, 128, 37, 1, 0].into_iter().enumerate() {
        for (m, (x, y, o)) in transforms().into_iter().step_by(17).enumerate() {
            let o = BlitOptions { alpha, ..o };
            compare(&ctx, &format!("blit_ex_fade_{n}_{m}"), (64, 48), 2, |p| p.blit_ex(&sp, x, y, &o));
        }
    }
    // over transparent pixels too
    let mut canvas = Canvas::new(&ctx, 40, 40).unwrap();
    let mut sw = Surface::new(40, 40);
    let o = BlitOptions { alpha: 150, angle: 20.0, scale: (1.5, 1.5), ..Default::default() };
    canvas.blit_ex(&sp.gpu, 5.0, 3.0, &o);
    sw.blit_ex(&sp.sw, 5.0, 3.0, &o);
    assert_close("blit_ex_over_transparent", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn blit_ex_handles_extremes_like_software() {
    let ctx = gpu!();
    let sp = sprite_of(&ctx, texel_sprite(13, 9));
    let wide = sprite_of(&ctx, texel_sprite(3000, 3));
    let cases: Vec<(f32, f32, BlitOptions)> = vec![
        (10.0, 10.0, BlitOptions { scale: (1024.0, 1024.0), pivot: (6.5, 4.5), ..Default::default() }),
        (10.0, 10.0, BlitOptions { scale: (1.0 / 1024.0, 1.0), ..Default::default() }),
        (1e9, -1e9, BlitOptions { angle: 1e7, ..Default::default() }),
        (20.0, 20.0, BlitOptions { angle: 12345.678, scale: (200.0, 0.01), pivot: (6.0, 4.0), ..Default::default() }),
        (
            20.0,
            20.0,
            BlitOptions { area: Some(Rect { x: i32::MIN, y: -5, w: i32::MAX, h: 100 }), ..Default::default() },
        ),
        (5.0, 5.0, BlitOptions { scale: (f32::NAN, 1.0), ..Default::default() }),
    ];
    for (n, (x, y, o)) in cases.into_iter().enumerate() {
        compare(&ctx, &format!("blit_ex_extreme_{n}"), (48, 40), 0, |p| p.blit_ex(&sp, x, y, &o));
    }
    // A wide image squeezed and turned: texels near 3000 << 16 exercise the shader's fixed point.
    for (n, angle) in [0.0f32, 3.0, 90.0, 181.0].into_iter().enumerate() {
        let o =
            BlitOptions { angle, scale: (0.02, 9.0), pivot: (1500.0, 1.5), flip_x: n % 2 == 1, ..Default::default() };
        compare(&ctx, &format!("blit_ex_wide_{n}"), (60, 60), 0, |p| p.blit_ex(&wide, 30.0, 30.0, &o));
        let o = BlitOptions { area: Some(Rect { x: 2950, y: 0, w: 50, h: 3 }), scale: (1.0, 5.0), angle, ..o };
        compare(&ctx, &format!("blit_ex_wide_area_{n}"), (60, 60), 0, |p| p.blit_ex(&wide, 30.0, 30.0, &o));
    }
}

#[test]
fn the_clip_limits_every_drawing_call_like_software() {
    let ctx = gpu!();
    let sp = make_sprite(&ctx);
    let tex = sprite_of(&ctx, texel_sprite(13, 9));
    let mut font = dejavu();
    let clips = [
        Rect { x: 10, y: 8, w: 30, h: 20 },
        Rect { x: -5, y: -5, w: 12, h: 70 },
        Rect { x: 50, y: 30, w: 100, h: 100 },
        Rect { x: 20, y: 20, w: 0, h: 5 },
        Rect { x: 200, y: 0, w: 10, h: 10 },
    ];
    for (n, r) in clips.into_iter().enumerate() {
        compare_text(&ctx, &format!("clip_{n}"), (64, 48), 2, &mut font, |p, f| {
            p.set_clip(Some(r));
            p.clear(c(90, 20, 20, 255));
            p.rect(Rect { x: -3, y: 2, w: 70, h: 6 }, FG);
            p.rect(Rect { x: 0, y: 40, w: 64, h: 8 }, SEE_THROUGH);
            p.rect_outline(Rect { x: 4, y: 4, w: 56, h: 40 }, 3, c(0, 200, 0, 255));
            p.line((0, 0), (63, 47), c(255, 255, 255, 255));
            p.line_thick((0, 47), (63, 0), 4.0, c(0, 0, 255, 255));
            p.circle(32, 24, 14, SEE_THROUGH);
            p.circle_outline(20, 20, 18, FG);
            p.polygon(&[(5, 30), (60, 10), (40, 46)], c(200, 200, 0, 180));
            p.blit(&sp, 15, 12);
            p.blit_ex(&tex, 30.5, 20.0, &BlitOptions { angle: 30.0, scale: (2.0, 2.0), ..Default::default() });
            p.text(f, "Clip", 2, 10, 20.0, FG);
        });
    }
    // Lifting the clip draws everywhere again; clip() reports what was kept.
    let mut canvas = Canvas::new(&ctx, 16, 16).unwrap();
    canvas.set_clip(Some(Rect { x: 4, y: -2, w: 30, h: 6 }));
    assert_eq!(canvas.clip(), Rect { x: 4, y: 0, w: 12, h: 4 });
    canvas.clear(c(255, 0, 0, 255));
    canvas.set_clip(None);
    assert_eq!(canvas.clip(), Rect { x: 0, y: 0, w: 16, h: 16 });
    canvas.fill_rect(Rect { x: 0, y: 8, w: 16, h: 8 }, c(0, 255, 0, 255));
    let mut sw = Surface::new(16, 16);
    sw.set_clip(Some(Rect { x: 4, y: -2, w: 30, h: 6 }));
    sw.fill(c(255, 0, 0, 255));
    sw.set_clip(None);
    sw.rect(Rect { x: 0, y: 8, w: 16, h: 8 }, c(0, 255, 0, 255));
    assert_close("clip_lifted", &canvas.read_pixels().unwrap(), &sw, 0);
}

#[derive(Debug, Clone)]
enum ExOp {
    Clear(u32),
    Rect(i32, i32, i32, i32, u32),
    Blit(f32, f32, f32, f32, f32, bool, bool, u8),
    Clip(Option<(i32, i32, i32, i32)>),
}

fn ex_op() -> impl Strategy<Value = ExOp> {
    prop_oneof![
        1 => any::<u32>().prop_map(ExOp::Clear),
        3 => (-30i32..80, -30i32..70, -5i32..60, -5i32..60, any::<u32>()).prop_map(|(x, y, w, h, c)| ExOp::Rect(x, y, w, h, c)),
        6 => (-30f32..80.0, -30f32..70.0, -720f32..720.0, 0.1f32..4.0, 0.1f32..4.0, any::<bool>(), any::<bool>(), 0u8..3)
            .prop_map(|(x, y, a, sx, sy, fx, fy, k)| ExOp::Blit(x, y, a, sx, sy, fx, fy, k)),
        2 => proptest::option::of((-10i32..60, -10i32..50, -5i32..60, -5i32..50)).prop_map(ExOp::Clip),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn random_transformed_opaque_scenes_match_software_exactly(ops in proptest::collection::vec(ex_op(), 1..25)) {
        let Some(ctx) = ctx() else { return Ok(()) };
        let s = texel_sprite(11, 7);
        let img = GpuImage::from_surface(&ctx, &s).unwrap();
        let mut canvas = Canvas::new(&ctx, 61, 47).unwrap();
        let mut sw = Surface::new(61, 47);
        let opaque = |v: u32| Color::from_u32(v | 0xff);
        for o in &ops {
            match *o {
                ExOp::Clear(v) => { canvas.clear(opaque(v)); sw.fill(opaque(v)); }
                ExOp::Rect(x, y, w, h, v) => {
                    let r = Rect { x, y, w, h };
                    canvas.fill_rect(r, opaque(v)); sw.rect(r, opaque(v));
                }
                ExOp::Blit(x, y, angle, sx, sy, flip_x, flip_y, k) => {
                    let o = BlitOptions {
                        angle, scale: (sx, sy), flip_x, flip_y,
                        pivot: [(0.0, 0.0), (5.5, 3.5), (11.0, 7.0)][k as usize],
                        area: (k == 2).then_some(Rect { x: 1, y: 2, w: 8, h: 4 }),
                        ..Default::default()
                    };
                    canvas.blit_ex(&img, x, y, &o); sw.blit_ex(&s, x, y, &o);
                }
                ExOp::Clip(r) => {
                    let r = r.map(|(x, y, w, h)| Rect { x, y, w, h });
                    canvas.set_clip(r); sw.set_clip(r);
                }
            }
        }
        let got = canvas.read_pixels().unwrap();
        prop_assert_eq!(got.diff(&sw), Some((0, 0)));
    }
}

// ------------------------------------------------------------------ render to texture

/// A canvas copied into an image draws exactly what its pixels read back would, and the copy is a snapshot.
#[test]
fn to_image_draws_like_its_read_back_pixels() {
    let ctx = gpu!();
    let mut src = Canvas::new(&ctx, 37, 23).unwrap();
    src.clear(c(0, 0, 0, 0));
    src.fill_circle(18, 11, 10, c(240, 120, 40, 180)); // translucent over transparent: partial alpha kept
    src.fill_rect(Rect { x: 2, y: 2, w: 9, h: 5 }, c(30, 200, 90, 255));
    src.blit_ex(
        &GpuImage::from_surface(&ctx, &sprite()).unwrap(),
        20.0,
        4.0,
        &BlitOptions { angle: 30.0, ..Default::default() },
    );
    let snap = src.to_image().unwrap();
    assert_eq!((snap.width(), snap.height()), (37, 23));
    let pixels = src.read_pixels().unwrap();
    let uploaded = GpuImage::from_surface(&ctx, &pixels).unwrap();

    // Drawing on the source afterwards does not change the copy.
    src.clear(c(255, 0, 255, 255));
    src.flush().unwrap();

    let opts = BlitOptions { angle: -17.0, scale: (2.5, 1.5), flip_x: true, alpha: 200, ..Default::default() };
    let scene = |img: &GpuImage| {
        let mut dst = Canvas::new(&ctx, 120, 90).unwrap();
        dst.clear(c(20, 30, 50, 255));
        dst.blit(img, 3, 4);
        dst.blit_ex(img, 60.5, 40.25, &opts);
        dst.read_pixels().unwrap()
    };
    let (a, b) = (scene(&snap), scene(&uploaded));
    assert_eq!(a.diff(&b), Some((0, 0)));
    let mut sw = Surface::new(120, 90);
    sw.fill(c(20, 30, 50, 255));
    sw.blit(&pixels, 3, 4);
    sw.blit_ex(&pixels, 60.5, 40.25, &opts);
    assert_close("to_image", &a, &sw, 2);
}

/// A canvas's copy can be drawn back onto the same canvas (feedback), like a software surface's copy.
#[test]
fn to_image_onto_its_own_canvas() {
    let ctx = gpu!();
    let mut canvas = Canvas::new(&ctx, 40, 30).unwrap();
    let mut sw = Surface::new(40, 30);
    for k in 0..3 {
        let r = Rect { x: 2 + k * 3, y: 2, w: 6, h: 4 };
        canvas.fill_rect(r, c(200, 60 * k as u8, 90, 255));
        sw.rect(r, c(200, 60 * k as u8, 90, 255));
        let img = canvas.to_image().unwrap();
        let copy = sw.clone();
        let o = BlitOptions { scale: (0.5, 0.5), ..Default::default() };
        canvas.blit_ex(&img, 20.0, 15.0, &o);
        sw.blit_ex(&copy, 20.0, 15.0, &o);
    }
    assert_eq!(canvas.read_pixels().unwrap().diff(&sw), Some((0, 0)));
}

/// Tile layers draw the same pixels on both renderers: every flip and turn, stretched at awkward zooms, faded,
/// clipped by the viewport and by the canvas clip, with and without pixel snapping.
#[test]
fn tile_layers_match_software() {
    use brightkiln::camera::Camera2D;
    use brightkiln::collide::Vec2;
    use brightkiln::tiles::{TileLayer, TileSet};
    use brightkiln::SpriteSheet;
    let ctx = gpu!();
    // Opaque pixels must match exactly; blended ones within the usual rounding tolerance.
    let mut opaque = Surface::new(24, 20);
    opaque.fill(c(30, 60, 120, 255));
    opaque.blit(&sprite(), 0, 0);
    let sheet = SpriteSheet::grid(24, 20, 6, 5).unwrap();
    let mut layer = TileLayer::new(30, 20, 6.0, 5.0).unwrap();
    layer.set_offset(Vec2::new(-7.25, 3.5)).unwrap();
    let mut seed = 12345u32;
    for t in layer.tiles_mut() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let frame = (seed >> 8) % 18; // 16 frames, plus some empty cells and frames past the sheet
        *t = if frame == 0 { 0 } else { frame | ((seed >> 29) << 29) };
    }
    let cams = [(1.0, true, 60.0, 40.0), (2.5, true, 77.3, 51.9), (0.7, false, 90.1, 40.4), (3.3, false, 13.37, 20.2)];
    for (image, opaque) in [(opaque, true), (sprite(), false)] {
        let sw_set = TileSet::new(image.clone(), sheet);
        let gpu_set = TileSet::new(GpuImage::from_surface(&ctx, &image).unwrap(), sheet);
        for (n, &(zoom, snap, cx, cy)) in cams.iter().enumerate() {
            for opacity in [255u8, 170] {
                let mut cam = Camera2D::new(Rect { x: 7, y: 5, w: 150, h: 100 }).unwrap();
                cam.set_zoom(zoom).unwrap();
                cam.set_pixel_snap(snap);
                cam.set_center(Vec2::new(cx, cy)).unwrap();
                layer.set_opacity(opacity);
                let clip = Some(Rect { x: 0, y: 12, w: 140, h: 120 });
                let mut canvas = Canvas::new(&ctx, 170, 130).unwrap();
                let mut sw = Surface::new(170, 130);
                canvas.fill_rect(Rect { x: 0, y: 0, w: 170, h: 130 }, BG);
                sw.fill(BG);
                canvas.set_clip(clip);
                sw.set_clip(clip);
                canvas.draw_tiles(&layer, &gpu_set, &cam);
                sw.draw_tiles(&layer, &sw_set, &cam);
                let tol = if opaque && opacity == 255 { 0 } else { 2 };
                assert_close(&format!("tiles-{n}-{opacity}-{opaque}"), &canvas.read_pixels().unwrap(), &sw, tol);
            }
        }
    }
}

/// The UI drawn on the GPU matches the software golden image (tests/golden/ui.png, made by tests/ui.rs) and the
/// software renderer within 2 per channel.
#[test]
fn ui_matches_the_software_golden() {
    let ctx = gpu!();
    let bg = c(40, 70, 60, 255);
    let mut ui = ui_scene::scene();
    let mut canvas = Canvas::new(&ctx, ui_scene::W, ui_scene::H).unwrap();
    canvas.clear(bg);
    ui.draw_canvas(&mut canvas);
    // Twice: the second frame reuses the uploaded image.
    canvas.clear(bg);
    ui.draw_canvas(&mut canvas);
    let gpu = canvas.read_pixels().unwrap();
    let mut sw = Surface::new(ui_scene::W, ui_scene::H);
    sw.fill(bg);
    ui.draw(&mut sw);
    assert_close("ui", &gpu, &sw, 2);
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui.png");
    let golden = imageio::decode(&std::fs::read(path).unwrap()).unwrap();
    assert_close("ui-golden", &gpu, &golden, 4);
}

/// A viewport on the GPU shows the render target given with `set_gpu_image` (redrawn each frame), and `update_image`
/// changes what `draw` shows; both renderers agree when they show the same pixels.
#[test]
fn ui_viewports_show_gpu_render_targets() {
    use brightkiln::ui::{Size, Ui};
    let ctx = gpu!();
    let mut ui = Ui::new(64, 48);
    let img = ui.register_image(&Surface::new(16, 12)).unwrap();
    let view = ui.add_viewport(ui.root(), img).unwrap();
    ui.set_size(view, Size::Fixed(32.0), Size::Fixed(24.0)).unwrap();
    let mut target = Canvas::new(&ctx, 16, 12).unwrap();
    let mut screen = Canvas::new(&ctx, 64, 48).unwrap();
    let mut sw = Surface::new(64, 48);
    for (frame, color) in [c(200, 40, 40, 255), c(40, 200, 90, 255)].into_iter().enumerate() {
        target.clear(color);
        let snap = target.to_image().unwrap();
        ui.set_gpu_image(img, snap).unwrap();
        screen.clear(c(0, 0, 0, 255));
        ui.draw_canvas(&mut screen);
        let px = screen.read_pixels().unwrap();
        assert_eq!(px.get(10, 10), Some(color), "frame {frame}");
        assert_eq!(px.get(40, 10), Some(c(0, 0, 0, 255)));
        // The software path shows the registered pixels.
        let mut s = Surface::new(16, 12);
        s.fill(color);
        ui.update_image(img, &s).unwrap();
        sw.fill(c(0, 0, 0, 255));
        ui.draw(&mut sw);
        assert_close("ui-viewport", &px, &sw, 0);
    }
    assert!(ui.set_gpu_image(img, Canvas::new(&ctx, 8, 8).unwrap().to_image().unwrap()).is_err(), "sizes must match");
}

/// Mid-animation offsets, opacity and tint draw the same on the GPU as in software, and match the golden image.
#[test]
fn ui_animation_matches_software_and_golden() {
    let Some(ctx) = ctx() else { return };
    let bg = Color::new(40, 60, 70, 255);
    let mut ui = ui_anim_scene::scene();
    let mut canvas = Canvas::new(&ctx, ui_anim_scene::W, ui_anim_scene::H).unwrap();
    canvas.clear(bg);
    ui.draw_canvas(&mut canvas);
    let gpu = canvas.read_pixels().unwrap();
    let mut sw = Surface::new(ui_anim_scene::W, ui_anim_scene::H);
    sw.fill(bg);
    ui.draw(&mut sw);
    assert_close("ui_anim", &gpu, &sw, 2);
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_anim.png");
    let golden = imageio::decode(&std::fs::read(path).unwrap()).unwrap();
    assert_close("ui_anim-golden", &gpu, &golden, 4);
}

#[test]
fn ecs_sprites_match_software() {
    use brightkiln::anim::SpriteSheet;
    use brightkiln::camera::Camera2D;
    use brightkiln::collide::Vec2;
    use brightkiln::ecs::{draw_sprites, draw_sprites_gpu, sprite_draws, Sprite, Transform2D, World};
    let ctx = gpu!();
    let sw_img = sprite();
    let img = GpuImage::from_surface(&ctx, &sw_img).unwrap();
    let sheet = SpriteSheet::grid(24, 20, 12, 10).unwrap();
    let mut w = World::new();
    for (i, &(x, y, a, z)) in
        [(20.0, 15.0, 0.0, 0), (40.0, 25.0, 30.0, 1), (35.0, 30.0, -45.0, -1), (60.0, 10.0, 90.0, 0)].iter().enumerate()
    {
        let e = w.spawn();
        w.insert(e, Transform2D { pos: Vec2::new(x, y), angle: a, scale: Vec2::new(1.5, 1.0) });
        let s = Sprite { frame: i as u32, pivot: Vec2::new(6.0, 5.0), flip_x: i % 2 == 1, z, ..Sprite::new(1) };
        w.insert(e, Sprite { tint: c(255, 200, 180, 220), ..s });
    }
    let draws = sprite_draws(&w);
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 70, h: 50 }).unwrap();
    cam.set_center(Vec2::new(40.0, 22.0)).unwrap();
    cam.set_zoom(1.25).unwrap();
    let mut canvas = Canvas::new(&ctx, 70, 50).unwrap();
    let mut sw = Surface::new(70, 50);
    canvas.clear(c(40, 40, 60, 255));
    sw.fill(c(40, 40, 60, 255));
    draw_sprites_gpu(&mut canvas, &draws, Some(&cam), &|i| (i == 1).then_some((&img, Some(&sheet))));
    draw_sprites(&mut sw, &draws, Some(&cam), &|i| (i == 1).then_some((&sw_img, Some(&sheet))));
    assert_close("ecs_sprites", &canvas.read_pixels().unwrap(), &sw, 2);
}

#[test]
fn a_resized_canvas_keeps_its_top_left_pixels_like_a_surface() {
    let ctx = gpu!();
    let draw = |w: u32, h: u32| {
        let mut s = Surface::new(w, h);
        let mut c = Canvas::new(&ctx, w, h).unwrap();
        for (i, r) in [Rect { x: 1, y: 1, w: 9, h: 5 }, Rect { x: 6, y: 3, w: 8, h: 8 }].into_iter().enumerate() {
            let col = Color::new(200, 40 + 100 * i as u8, 90, 180);
            s.rect(r, col);
            c.fill_rect(r, col);
        }
        s.set_clip(Some(Rect { x: 2, y: 2, w: 3, h: 3 }));
        c.set_clip(Some(Rect { x: 2, y: 2, w: 3, h: 3 }));
        (s, c)
    };
    for (w, h) in [(20, 6), (7, 13), (3, 3), (16, 12)] {
        let (mut s, mut c) = draw(16, 12);
        assert!(s.resize(w, h));
        c.resize(w, h).unwrap();
        assert_eq!(c.clip(), Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, "the clip is lifted");
        // Drawing after the resize lands on the new texture, unclipped.
        s.rect(Rect { x: 0, y: 0, w: 2, h: 2 }, Color::new(9, 9, 9, 255));
        c.fill_rect(Rect { x: 0, y: 0, w: 2, h: 2 }, Color::new(9, 9, 9, 255));
        let got = c.read_pixels().unwrap();
        assert_close(&format!("resized to {w} x {h}"), &got, &s, 2);
    }
    let (_, mut c) = draw(16, 12);
    assert!(c.resize(1 << 20, 1).is_err());
    assert_eq!((c.width(), c.height()), (16, 12), "unchanged after a failed resize");
}

/// Laid-out rich text (0.35): `Canvas::draw_layout` puts the same pixels as `Layout::draw`, through the
/// atlas (synthesized faces keyed apart), the decorations (rectangles and paths), and glyphs too large for the
/// atlas (drawn through a texture of their own).
#[test]
fn layouts_match_software() {
    use brightkiln::text::{
        Align, DecorationLine, DecorationStyle, FontSet, FontStyle, FontWeight, LayoutOptions, RichText, Style,
    };
    let ctx = gpu!();
    let set = FontSet::new();
    let mut t = RichText::new(
        "Rich text: bold, slanted, wavy and dotted lines, a long line that wraps.",
        Style::new().size_px(15.0).color([0.1, 0.1, 0.2, 1.0]),
    );
    t.push_span(11..15, Style::new().weight(FontWeight::bold())).unwrap();
    t.push_span(17..24, Style::new().style(FontStyle::Italic)).unwrap();
    t.push_span(26..30, Style::new().decoration(DecorationLine::underline()).decoration_style(DecorationStyle::Wavy))
        .unwrap();
    t.push_span(35..41, Style::new().decoration(DecorationLine::overline()).decoration_style(DecorationStyle::Dotted))
        .unwrap();
    t.push_span(50..54, Style::new().decoration(DecorationLine::line_through())).unwrap();
    let small = set.layout(&t, &LayoutOptions::new().width(150.0).align(Align::Justify));
    let big = set.layout(&RichText::new("Wy", Style::new().size_px(700.0)), &LayoutOptions::new());
    for (name, layout, x, y) in [("layout_small", &small, 3, 2), ("layout_big", &big, -40, -150)] {
        let mut canvas = Canvas::new(&ctx, 180, 120).unwrap();
        let mut sw = Surface::new(180, 120);
        canvas.clear(BG);
        sw.fill(BG);
        canvas.draw_layout(&set, layout, x, y);
        layout.draw(&set, &mut sw, x, y);
        assert_close(name, &canvas.read_pixels().unwrap(), &sw, 2);
    }
    // The UI's laid-out text (`DrawCmd::Layout`): several lines of a wrapping label, two drawn of more, in one
    // colour, clipped by its box (0.35).
    use brightkiln::ui::{DrawCmd, Size, Ui};
    let mut ui = Ui::new(180, 120);
    let label = ui
        .add_label(ui.root(), "A wrapping label in one colour, two of its lines drawn, clipped by a short box.")
        .unwrap();
    ui.set_wrap_width(label, Some(110.0)).unwrap();
    ui.set_max_lines(label, Some(2)).unwrap();
    ui.set_size(label, Size::Fit, Size::Fixed(30.0)).unwrap();
    let cmds = ui.draw_list().to_vec();
    assert!(cmds.iter().any(|c| matches!(c, DrawCmd::PushClip(_))));
    assert!(cmds
        .iter()
        .any(|c| matches!(c, DrawCmd::Layout { lines, layout, .. } if lines.len() == 2 && layout.lines().len() > 2)));
    let mut canvas = Canvas::new(&ctx, 180, 120).unwrap();
    let mut sw = Surface::new(180, 120);
    canvas.clear(BG);
    sw.fill(BG);
    ui.draw_canvas(&mut canvas);
    ui.draw(&mut sw);
    assert_close("layout_ui", &canvas.read_pixels().unwrap(), &sw, 2);
}

/// Smooth shapes (0.39): small ones go to the GPU as runs of pixels, busy ones as one image.
#[test]
fn smooth_paths_match_software() {
    use brightkiln::imaging::path::{Cap, LineStyle, Path};
    let ctx = gpu!();
    let mut disc = Path::new();
    disc.ellipse(20.3, 10.7, 60.0, 45.5);
    disc.ellipse(-30.0, 60.0, 80.0, 90.0); // over the edge
    let mut wave = Path::new();
    wave.move_to(5.0, 100.0);
    (1..40).for_each(|i| wave.line_to(5.0 + 4.0 * i as f32, if i % 2 == 0 { 100.0 } else { 20.0 }));
    let mut style = LineStyle::new(1.3);
    style.cap = Cap::Round;
    let wave = wave.stroked(&style);
    for color in [Color::new(220, 60, 40, 255), Color::new(20, 200, 90, 120), Color::new(1, 2, 3, 0)] {
        for clip in [None, Some(Rect { x: 30, y: 15, w: 70, h: 60 })] {
            let mut canvas = Canvas::new(&ctx, 180, 120).unwrap();
            let mut sw = Surface::new(180, 120);
            canvas.clear(BG);
            sw.fill(BG);
            canvas.set_clip(clip);
            sw.set_clip(clip);
            for path in [&disc, &wave, &Path::new()] {
                canvas.fill_path(path, color);
                sw.fill_path(path, color);
            }
            assert_close("smooth_paths", &canvas.read_pixels().unwrap(), &sw, 2);
        }
    }
}

#[test]
fn charts_match_software() {
    let ctx = gpu!();
    for (name, chart) in chart_scene::charts() {
        for r in [Rect { x: 0, y: 0, w: 360, h: 240 }, Rect { x: -50, y: 40, w: 300, h: 260 }] {
            let mut canvas = Canvas::new(&ctx, 360, 240).unwrap();
            let mut sw = Surface::new(360, 240);
            canvas.clear(BG);
            sw.fill(BG);
            chart.draw_gpu(&mut canvas, r, 1.0).unwrap();
            chart.draw(&mut sw, r, 1.0);
            assert_close(name, &canvas.read_pixels().unwrap(), &sw, 2);
        }
        // and in a UI
        let mut ui = brightkiln::ui::Ui::new(360, 240);
        ui.add_chart(ui.root(), &chart).unwrap();
        let mut canvas = Canvas::new(&ctx, 360, 240).unwrap();
        let mut sw = Surface::new(360, 240);
        ui.draw_canvas(&mut canvas);
        ui.draw(&mut sw);
        assert_close(name, &canvas.read_pixels().unwrap(), &sw, 2);
    }
}
