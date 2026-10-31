//! Transformed blits (`Surface::blit_ex`) and the clip rectangle: exact laws checked against
//! simple per-pixel models, properties on arbitrary input, and golden images.
// Newer clippy (1.88+) suggests `as_chunks` here, which does not exist on older toolchains (as in lib.rs).
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
use brightkiln::{imageio, BlitOptions, Color, Rect, Surface};
use proptest::prelude::*;

const W: u32 = 48;
const H: u32 = 40;

fn base() -> Surface {
    let mut s = Surface::new(W, H);
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            s.set(x, y, Color::new((x * 5) as u8, (y * 6) as u8, 90, 255));
        }
    }
    s
}

/// A small image with every pixel different and some translucent and transparent ones.
fn sprite(w: u32, h: u32) -> Surface {
    let mut s = Surface::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let a = match (x + 2 * y) % 5 {
                0 => 0,
                1 => 128,
                _ => 255,
            };
            s.set(x, y, Color::new((x * 37 + 11) as u8, (y * 53 + 7) as u8, (x * y * 13) as u8, a));
        }
    }
    s
}

/// Compare without printing whole surfaces on failure.
fn same(a: &Surface, b: &Surface) -> bool {
    match a.diff(b) {
        Some((0, 0)) => true,
        d => {
            eprintln!("surfaces differ (largest difference, pixels): {d:?}");
            false
        }
    }
}

macro_rules! assert_same {
    ($a:expr, $b:expr $(, $($m:tt)*)?) => { assert!(same(&$a, &$b) $(, $($m)*)?) };
}

fn o() -> BlitOptions {
    BlitOptions::default()
}

/// Draws `src` pixel by pixel with `pick(dx, dy) -> Some(source pixel)`; the model for exact cases.
fn model(
    dst: &Surface,
    src: &Surface,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    pick: impl Fn(i32, i32) -> (i32, i32),
) -> Surface {
    let mut out = dst.clone();
    for dy in 0..h {
        for dx in 0..w {
            let (sx, sy) = pick(dx, dy);
            out.set(x0 + dx, y0 + dy, src.get(sx, sy).unwrap());
        }
    }
    out
}

#[test]
fn default_options_equal_plain_blit() {
    let src = sprite(7, 5);
    for &(x, y) in &[(3.0f32, 4.0f32), (3.7, 4.2), (-2.5, -1.0), (45.9, 38.0), (-6.99, 0.0), (100.0, 0.0)] {
        let (mut a, mut b) = (base(), base());
        a.blit_ex(&src, x, y, &o());
        b.blit(&src, (x - 0.5).ceil() as i32, (y - 0.5).ceil() as i32); // nearest pixel, halves down
        assert_same!(a, b, "at {x},{y}");
    }
}

#[test]
fn area_equals_blit_of_a_copy() {
    let src = sprite(9, 8);
    for r in [Rect { x: 2, y: 1, w: 4, h: 5 }, Rect { x: -3, y: -3, w: 6, h: 6 }, Rect { x: 6, y: 6, w: 10, h: 10 }] {
        let (x0, y0) = (r.x.max(0), r.y.max(0));
        let (x1, y1) = ((r.x + r.w).min(9), (r.y + r.h).min(8));
        let mut bytes = Vec::new();
        for y in y0..y1 {
            let row = (y as usize * 9 + x0 as usize) * 4;
            bytes.extend_from_slice(&src.as_bytes()[row..row + (x1 - x0) as usize * 4]);
        }
        let part = Surface::from_rgba((x1 - x0) as u32, (y1 - y0) as u32, bytes).unwrap();
        let (mut a, mut b) = (base(), base());
        a.blit_ex(&src, 10.0, 12.0, &BlitOptions { area: Some(r), ..o() });
        b.blit(&part, 10, 12);
        assert_same!(a, b, "{r:?}");
    }
}

#[test]
fn quarter_turns_flips_and_integer_scales_are_exact() {
    let src = sprite(7, 5);
    let (w, h) = (7, 5);
    let at = |angle: f32, fx: bool, fy: bool, sx: f32, sy: f32| {
        let mut s = base();
        s.blit_ex(&src, 20.0, 15.0, &BlitOptions { angle, flip_x: fx, flip_y: fy, scale: (sx, sy), ..o() });
        s
    };
    // The image turns about its top-left corner, which stays at (20, 15).
    let d = base();
    assert_same!(at(90.0, false, false, 1.0, 1.0), model(&d, &src, 20 - h, 15, h, w, |dx, dy| (dy, h - 1 - dx)));
    assert_same!(
        at(180.0, false, false, 1.0, 1.0),
        model(&d, &src, 20 - w, 15 - h, w, h, |dx, dy| (w - 1 - dx, h - 1 - dy))
    );
    assert_same!(at(-90.0, false, false, 1.0, 1.0), model(&d, &src, 20, 15 - w, h, w, |dx, dy| (w - 1 - dy, dx)));
    assert_same!(at(450.0, false, false, 1.0, 1.0), at(90.0, false, false, 1.0, 1.0));
    assert_same!(at(0.0, true, false, 1.0, 1.0), model(&d, &src, 20, 15, w, h, |dx, dy| (w - 1 - dx, dy)));
    assert_same!(at(0.0, false, true, 1.0, 1.0), model(&d, &src, 20, 15, w, h, |dx, dy| (dx, h - 1 - dy)));
    assert_same!(at(0.0, true, true, 1.0, 1.0), model(&d, &src, 20, 15, w, h, |dx, dy| (w - 1 - dx, h - 1 - dy)));
    assert_same!(at(0.0, false, false, 3.0, 2.0), model(&d, &src, 20, 15, 3 * w, 2 * h, |dx, dy| (dx / 3, dy / 2)));
    assert_same!(
        at(0.0, true, false, 2.0, 2.0),
        model(&d, &src, 20, 15, 2 * w, 2 * h, |dx, dy| (w - 1 - dx / 2, dy / 2))
    );
}

#[test]
fn centred_pivot_turns_in_place() {
    let src = sprite(6, 6);
    let mut a = base();
    let mut b = base();
    a.blit_ex(&src, 24.0, 20.0, &BlitOptions { pivot: (3.0, 3.0), angle: 180.0, ..o() });
    b.blit_ex(&src, 21.0, 17.0, &BlitOptions { flip_x: true, flip_y: true, ..o() });
    assert_same!(a, b);
}

#[test]
fn fade_scales_alpha_exactly() {
    let src = sprite(5, 4);
    for fade in [0u8, 1, 77, 128, 254, 255] {
        let mut a = base();
        a.blit_ex(&src, 3.0, 3.0, &BlitOptions { alpha: fade, ..o() });
        let mut faded = src.clone();
        let mut bytes = faded.as_bytes().to_vec();
        for p in bytes.chunks_exact_mut(4) {
            p[3] = ((p[3] as u32 * fade as u32 + 127) / 255) as u8; // blends round to nearest
        }
        faded = Surface::from_rgba(5, 4, bytes).unwrap();
        let mut b = base();
        b.blit(&faded, 3, 3);
        assert_same!(a, b, "fade {fade}");
    }
}

#[test]
fn whole_pixel_moves_shift_the_result_exactly() {
    let src = sprite(9, 7);
    let opts = BlitOptions { angle: 37.0, scale: (1.6, 0.8), pivot: (4.5, 3.5), flip_x: true, ..o() };
    let mut a = Surface::new(80, 80);
    let mut b = Surface::new(80, 80);
    a.blit_ex(&src, 30.25, 31.75, &opts);
    b.blit_ex(&src, 37.25, 26.75, &opts);
    let clear = Color::new(0, 0, 0, 0);
    let mut drawn = 0;
    for y in 0..80 {
        for x in 0..80 {
            let shifted = b.get(x + 7, y - 5).unwrap_or(clear);
            assert_eq!(a.get(x, y).unwrap(), shifted, "{x},{y}");
            drawn += (shifted != clear) as usize;
        }
    }
    assert!(drawn > 40);
}

#[test]
fn clip_limits_every_operation() {
    let src = sprite(9, 7);
    let font = std::cell::RefCell::new(
        brightkiln::Font::from_bytes(&std::fs::read("tests/assets/DejaVuSans.ttf").unwrap()).unwrap(),
    );
    type Op = Box<dyn Fn(&mut Surface)>;
    let ops: Vec<Op> = vec![
        Box::new(|s| s.fill(Color::new(1, 2, 3, 255))),
        Box::new(|s| s.rect(Rect { x: -5, y: 3, w: 60, h: 30 }, Color::new(200, 10, 10, 128))),
        Box::new(|s| s.rect_outline(Rect { x: 2, y: 2, w: 40, h: 30 }, 3, Color::new(9, 200, 10, 255))),
        Box::new(|s| s.line(-10, -4, 60, 50, Color::new(255, 255, 0, 255))),
        Box::new(|s| s.line_thick(0, 39, 47, 0, 5.0, Color::new(0, 255, 255, 200))),
        Box::new(|s| s.circle(20, 20, 14, Color::new(10, 20, 250, 255))),
        Box::new(|s| s.circle_outline(20, 20, 18, Color::new(250, 20, 250, 255))),
        Box::new(|s| s.polygon(&[(0, 0), (47, 10), (10, 39)], Color::new(100, 100, 100, 99))),
        Box::new(|s| s.set(17, 17, Color::new(1, 1, 1, 255))),
    ];
    let clips =
        [Rect { x: 10, y: 8, w: 20, h: 15 }, Rect { x: -5, y: 30, w: 100, h: 100 }, Rect { x: 3, y: 3, w: 0, h: 9 }];
    for clip in clips {
        let check = |draw: &dyn Fn(&mut Surface)| {
            let mut full = base();
            draw(&mut full);
            let mut cut = base();
            cut.set_clip(Some(clip));
            draw(&mut cut);
            let want = cut.clip();
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let inside = x >= want.x && x < want.x + want.w && y >= want.y && y < want.y + want.h;
                    let expect = if inside { full.get(x, y) } else { base().get(x, y) };
                    assert_eq!(cut.get(x, y), expect, "{clip:?} at {x},{y}");
                }
            }
        };
        for op in &ops {
            check(op.as_ref());
        }
        check(&|s: &mut Surface| s.blit(&src, 5, 6));
        check(&|s: &mut Surface| {
            s.blit_ex(&src, 22.5, 19.0, &BlitOptions { angle: 30.0, scale: (2.5, 2.0), pivot: (4.5, 3.5), ..o() })
        });
        check(&|s: &mut Surface| font.borrow_mut().draw(s, "clip", 2, 2, 30.0, Color::new(255, 255, 255, 255)));
    }
    let mut s = base();
    s.set_clip(Some(Rect { x: 40, y: 35, w: 100, h: 100 }));
    assert_eq!(s.clip(), Rect { x: 40, y: 35, w: 8, h: 5 });
    s.set_clip(Some(Rect { x: i32::MIN, y: i32::MAX, w: i32::MAX, h: -4 }));
    assert_eq!(s.clip().w * s.clip().h, 0);
    s.set_clip(None);
    assert_eq!(s.clip(), Rect { x: 0, y: 0, w: W as i32, h: H as i32 });
}

/// Golden image of rotated, scaled, flipped, faded and partial sprites.
#[test]
fn golden_transforms() {
    let src = sprite(12, 9);
    let mut s = Surface::new(160, 120);
    s.fill(Color::new(24, 26, 36, 255));
    let mut x = 20.0;
    for angle in [0.0, 15.0, 45.0, 90.0, 133.3, -30.0] {
        s.blit_ex(&src, x, 25.0, &BlitOptions { angle, scale: (1.5, 1.5), pivot: (6.0, 4.5), ..o() });
        x += 24.0;
    }
    s.blit_ex(&src, 20.5, 70.25, &BlitOptions { scale: (0.6, 2.7), flip_x: true, pivot: (6.0, 4.5), ..o() });
    s.blit_ex(&src, 50.0, 70.0, &BlitOptions { scale: (3.3, 3.3), angle: 200.0, alpha: 140, pivot: (6.0, 4.5), ..o() });
    s.blit_ex(&src, 95.0, 60.0, &BlitOptions { area: Some(Rect { x: 3, y: 2, w: 5, h: 5 }), scale: (4.0, 4.0), ..o() });
    s.blit_ex(&src, 150.0, 100.0, &BlitOptions { scale: (0.25, 0.4), angle: 77.0, flip_y: true, ..o() });
    s.set_clip(Some(Rect { x: 120, y: 60, w: 30, h: 25 }));
    s.blit_ex(&src, 135.0, 72.0, &BlitOptions { scale: (4.0, 4.0), angle: 10.0, pivot: (6.0, 4.5), ..o() });
    let path = "tests/golden/blit_ex.png";
    if std::env::var_os("BRIGHTKILN_UPDATE_GOLDEN").is_some() {
        std::fs::write(path, imageio::encode_png(&s).unwrap()).unwrap();
    }
    let want =
        imageio::decode(&std::fs::read(path).expect("golden missing; run with BRIGHTKILN_UPDATE_GOLDEN=1")).unwrap();
    assert_eq!(s.diff(&want), Some((0, 0)));
}

fn opts() -> impl Strategy<Value = BlitOptions> {
    (
        proptest::option::of((any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>())),
        (any::<f32>(), any::<f32>()),
        prop_oneof![(any::<f32>(), any::<f32>()), (0.01f32..20.0, 0.01f32..20.0)],
        prop_oneof![any::<f32>(), -720f32..720.0],
        any::<(bool, bool, u8)>(),
    )
        .prop_map(|(area, pivot, scale, angle, (flip_x, flip_y, alpha))| BlitOptions {
            area: area.map(|(x, y, w, h)| Rect { x, y, w, h }),
            pivot,
            scale,
            angle,
            flip_x,
            flip_y,
            alpha,
            ..Default::default()
        })
}

proptest! {
    #[test]
    fn blit_ex_never_panics_and_stays_in_the_clip(
        x in prop_oneof![any::<f32>(), -100f32..100.0], y in prop_oneof![any::<f32>(), -100f32..100.0],
        o in opts(), cx in -10i32..50, cy in -10i32..50, cw in -5i32..60, ch in -5i32..60,
    ) {
        let src = sprite(6, 5);
        let before = base();
        let mut s = before.clone();
        s.set_clip(Some(Rect { x: cx, y: cy, w: cw, h: ch }));
        s.blit_ex(&src, x, y, &o);
        let c = s.clip();
        for py in 0..H as i32 {
            for px in 0..W as i32 {
                if !(px >= c.x && px < c.x + c.w && py >= c.y && py < c.y + c.h) {
                    prop_assert_eq!(s.get(px, py), before.get(px, py));
                }
            }
        }
    }

    /// The clip never changes which source pixel a destination pixel shows.
    #[test]
    fn clip_does_not_move_pixels(x in -20f32..60.0, y in -20f32..60.0, angle in -400f32..400.0,
        sx in 0.2f32..4.0, sy in 0.2f32..4.0, cx in 0i32..40, cy in 0i32..30) {
        let src = sprite(8, 6);
        let o = BlitOptions { angle, scale: (sx, sy), pivot: (4.0, 3.0), ..BlitOptions::default() };
        let mut full = base();
        full.blit_ex(&src, x, y, &o);
        let mut cut = base();
        cut.set_clip(Some(Rect { x: cx, y: cy, w: 9, h: 7 }));
        cut.blit_ex(&src, x, y, &o);
        for py in cy..(cy + 7).min(H as i32) {
            for px in cx..(cx + 9).min(W as i32) {
                prop_assert_eq!(cut.get(px, py), full.get(px, py));
            }
        }
    }
}
