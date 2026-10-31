//! Drawing particles and tinted / additive blits: exact pixels on the software renderer, the GPU within 2 per
//! channel of it, and determinism.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::collide::Vec2;
use brightkiln::particles::{
    BlendMode, Emitter, EmitterConfig, Particle, ParticleSet, ParticleShape, ParticleSprite, ParticleStyle, SpawnShape,
};
use brightkiln::{BlitOptions, Camera2D, Color, Rect, SpriteSheet, Surface};

const fn c(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::new(r, g, b, a)
}

fn part(x: f32, y: f32, size: f32, color: Color) -> Particle {
    Particle {
        pos: Vec2::new(x, y),
        vel: Vec2::ZERO,
        age: 0.0,
        life: 1.0,
        size,
        angle: 0.0,
        color,
        size_start: size,
        size_end: size,
        spin: 0.0,
    }
}

fn solid(shape: ParticleShape, blend: BlendMode) -> ParticleStyle<'static, Surface> {
    ParticleStyle::solid(shape).with_blend(blend)
}

/// The set pixels of `s` that differ from `bg`, as (x, y).
fn marked(s: &Surface, bg: Color) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for y in 0..s.height() as i32 {
        for x in 0..s.width() as i32 {
            if s.get(x, y) != Some(bg) {
                out.push((x, y));
            }
        }
    }
    out
}

fn one_pixel(col: Color) -> Surface {
    Surface::from_rgba(1, 1, vec![col.r, col.g, col.b, col.a]).unwrap()
}

#[test]
fn default_blit_options_are_white_tint_and_alpha_blend() {
    let o = BlitOptions::default();
    assert_eq!((o.tint, o.blend), (c(255, 255, 255, 255), BlendMode::Alpha));
}

#[test]
fn tint_multiplies_each_channel_then_blends_over() {
    let mut d = Surface::new(1, 1);
    d.fill(c(0, 0, 0, 255));
    let o = BlitOptions { tint: c(128, 255, 0, 255), ..Default::default() };
    d.blit_ex(&one_pixel(c(200, 100, 50, 200)), 0.0, 0.0, &o);
    // round(200 * 128 / 255) = 100, then round(100 * 200 / 255) over black = 78; alpha 200 over 255 = 255.
    assert_eq!(d.get(0, 0), Some(c(78, 78, 0, 255)));
    // The tint's alpha and the opacity multiply too: 255 * 128 / 255 = 128, then * 255 / 255.
    let mut d = Surface::new(1, 1);
    let o = BlitOptions { tint: c(255, 255, 255, 128), alpha: 255, ..Default::default() };
    d.blit_ex(&one_pixel(c(10, 20, 30, 255)), 0.0, 0.0, &o);
    assert_eq!(d.get(0, 0), Some(c(5, 10, 15, 128)));
    // A transparent tint draws nothing.
    let mut d = Surface::new(1, 1);
    d.blit_ex(&one_pixel(c(10, 20, 30, 255)), 0.0, 0.0, &BlitOptions { tint: c(255, 0, 0, 0), ..o });
    assert_eq!(d.get(0, 0), Some(c(0, 0, 0, 0)));
}

#[test]
fn additive_blend_adds_and_saturates() {
    let mut d = Surface::new(1, 1);
    d.fill(c(200, 10, 10, 255));
    let add = BlitOptions { blend: BlendMode::Add, ..Default::default() };
    d.blit_ex(&one_pixel(c(100, 50, 250, 255)), 0.0, 0.0, &add);
    assert_eq!(d.get(0, 0), Some(c(255, 60, 255, 255)));
    // Half opacity adds round(c * 128 / 255); alpha combines like "over".
    let mut d = Surface::new(1, 1);
    d.fill(c(0, 10, 10, 0));
    d.blit_ex(&one_pixel(c(100, 50, 250, 255)), 0.0, 0.0, &BlitOptions { alpha: 128, ..add });
    assert_eq!(d.get(0, 0), Some(c(50, 35, 135, 128)));
}

#[test]
fn squares_cover_round_size_pixels_around_the_position() {
    let bg = c(0, 0, 0, 255);
    for (x, size, want) in
        [(8.0, 4.0, 6..10), (8.0, 1.0, 8..9), (8.4, 3.0, 7..10), (8.0, 2.6, 7..10), (8.5, 2.0, 8..10)]
    {
        let mut s = Surface::new(16, 16);
        s.fill(bg);
        s.draw_particles(
            [&part(x, 8.0, size, c(255, 0, 0, 255))],
            &solid(ParticleShape::Square, BlendMode::Alpha),
            None,
        );
        let xs: Vec<i32> = marked(&s, bg).iter().filter(|p| p.1 == 8).map(|p| p.0).collect();
        assert_eq!(xs, want.collect::<Vec<_>>(), "x {x} size {size}");
    }
    let mut s = Surface::new(16, 16);
    s.draw_particles([&part(8.0, 8.0, 0.49, c(255, 0, 0, 255))], &solid(ParticleShape::Square, BlendMode::Alpha), None);
    assert!(marked(&s, c(0, 0, 0, 0)).is_empty());
}

#[test]
fn discs_are_circles_about_the_pixel_under_the_position() {
    let bg = c(0, 0, 0, 0);
    let red = c(255, 0, 0, 255);
    let draw = |size: f32| {
        let mut s = Surface::new(16, 16);
        s.draw_particles([&part(8.7, 8.2, size, red)], &solid(ParticleShape::Disc, BlendMode::Alpha), None);
        marked(&s, bg)
    };
    assert_eq!(draw(1.0), vec![(8, 8)]);
    assert_eq!(draw(3.0), vec![(8, 7), (7, 8), (8, 8), (9, 8), (8, 9)]);
    let mut want = Surface::new(16, 16);
    want.circle(8, 8, 3, red);
    assert_eq!(draw(7.0), marked(&want, bg));
    assert!(draw(0.4).is_empty());
}

#[test]
fn newer_particles_are_drawn_over_older_ones_and_additive_sums() {
    let (a, b) = (part(4.0, 4.0, 4.0, c(255, 0, 0, 255)), part(5.0, 4.0, 4.0, c(0, 0, 255, 255)));
    let mut s = Surface::new(8, 8);
    s.draw_particles([&a, &b], &solid(ParticleShape::Square, BlendMode::Alpha), None);
    assert_eq!((s.get(2, 4), s.get(4, 4)), (Some(c(255, 0, 0, 255)), Some(c(0, 0, 255, 255))));
    let mut s = Surface::new(8, 8);
    s.fill(c(0, 0, 0, 255));
    s.draw_particles([&a, &b], &solid(ParticleShape::Square, BlendMode::Add), None);
    assert_eq!(s.get(4, 4), Some(c(255, 0, 255, 255)));
}

#[test]
fn a_camera_maps_scales_culls_and_limits_to_its_viewport() {
    let bg = c(0, 0, 0, 0);
    let mut cam = Camera2D::new(Rect { x: 4, y: 4, w: 16, h: 16 }).unwrap();
    cam.set_center(Vec2::new(0.0, 0.0)).unwrap();
    cam.set_zoom(2.0).unwrap();
    let style = solid(ParticleShape::Square, BlendMode::Alpha);
    let mut s = Surface::new(32, 32);
    s.set_clip(Some(Rect { x: 0, y: 0, w: 30, h: 30 }));
    // World (0, 0) is screen (12, 12); size 2 becomes 4.
    s.draw_particles([&part(0.0, 0.0, 2.0, c(255, 255, 255, 255))], &style, Some(&cam));
    let px = marked(&s, bg);
    assert_eq!((px.len(), px[0], px[15]), (16, (10, 10), (13, 13)));
    assert_eq!(s.clip(), Rect { x: 0, y: 0, w: 30, h: 30 }, "the clip is restored");
    // Half outside the viewport: only the inside half shows; far outside: nothing.
    let mut s = Surface::new(32, 32);
    s.draw_particles([&part(-4.0, 0.0, 2.0, c(255, 255, 255, 255))], &style, Some(&cam));
    assert!(marked(&s, bg).iter().all(|p| p.0 >= 4) && marked(&s, bg).len() == 8);
    let mut s = Surface::new(32, 32);
    s.draw_particles([&part(100.0, 0.0, 2.0, c(255, 255, 255, 255))], &style, Some(&cam));
    assert!(marked(&s, bg).is_empty());
}

fn two_frames() -> (Surface, SpriteSheet) {
    let mut img = Surface::new(8, 4);
    img.rect(Rect { x: 0, y: 0, w: 4, h: 4 }, c(255, 0, 0, 255));
    img.rect(Rect { x: 4, y: 0, w: 4, h: 4 }, c(0, 0, 255, 255));
    (img, SpriteSheet::grid(8, 4, 4, 4).unwrap())
}

#[test]
fn sprites_scale_to_size_tint_and_animate_over_life() {
    let (img, sheet) = two_frames();
    let style = ParticleStyle::sprite(ParticleSprite::frames(&img, &sheet, 0, 2));
    let mut young = part(8.0, 8.0, 8.0, c(255, 255, 255, 255));
    young.age = 0.4;
    let mut old = young;
    old.age = 0.6;
    old.color = c(128, 255, 128, 255);
    let mut s = Surface::new(16, 16);
    s.draw_particles([&young], &style, None);
    assert_eq!(marked(&s, c(0, 0, 0, 0)).len(), 64, "4x4 frame scaled to 8 wide");
    assert_eq!((s.get(4, 4), s.get(11, 11)), (Some(c(255, 0, 0, 255)), Some(c(255, 0, 0, 255))));
    s.draw_particles([&old], &style, None);
    assert_eq!(s.get(8, 8), Some(c(0, 0, 128, 255)), "second frame, tinted");
    // Without a sheet the whole image shows; rotation by 90 swaps its sides.
    let mut turned = young;
    turned.angle = 90.0;
    let mut s = Surface::new(16, 16);
    s.draw_particles([&turned], &ParticleStyle::sprite(ParticleSprite::new(&img)), None);
    assert_eq!(marked(&s, c(0, 0, 0, 0)).len(), 32);
    assert_eq!((s.get(8, 5), s.get(8, 10)), (Some(c(255, 0, 0, 255)), Some(c(0, 0, 255, 255))));
}

fn fountain_cfg() -> EmitterConfig {
    let mut cfg = EmitterConfig {
        shape: SpawnShape::Circle { r: 6.0 },
        rate: 300.0,
        direction: 270.0,
        spread: 50.0,
        speed: (30.0, 90.0),
        size_start: (2.0, 7.0),
        size_end: (0.5, 3.0),
        spin: (-200.0, 200.0),
        rotation: (0.0, 360.0),
        life: (0.4, 1.2),
        gravity: Vec2::new(0.0, 60.0),
        ..EmitterConfig::default()
    };
    cfg.colors = [c(255, 220, 80, 255), c(255, 90, 20, 200), c(120, 20, 200, 120), c(30, 30, 30, 0)];
    cfg.color_count = 4;
    cfg
}

fn scene_set(seed: u32) -> ParticleSet {
    let mut set = ParticleSet::new(seed);
    let mut e = Emitter::new(fountain_cfg(), seed).unwrap();
    e.set_position(Vec2::new(40.0, 50.0)).unwrap();
    e.start();
    set.add(e).unwrap();
    let mut burst = fountain_cfg();
    burst.rate = 0.0;
    burst.burst = 80;
    burst.spread = 360.0;
    set.spawn(burst, Vec2::new(20.0, 20.0)).unwrap();
    for _ in 0..45 {
        set.update(1.0 / 60.0);
    }
    set
}

fn styles<'a, I>(img: &'a I, sheet: &'a SpriteSheet) -> Vec<ParticleStyle<'a, I>> {
    let mut out = Vec::new();
    for blend in [BlendMode::Alpha, BlendMode::Add] {
        out.push(ParticleStyle::solid(ParticleShape::Square).with_blend(blend));
        out.push(ParticleStyle::solid(ParticleShape::Disc).with_blend(blend));
        out.push(ParticleStyle::sprite(ParticleSprite::frames(img, sheet, 0, 2)).with_blend(blend));
    }
    out
}

fn camera() -> Camera2D {
    let mut cam = Camera2D::new(Rect { x: 3, y: 5, w: 58, h: 50 }).unwrap();
    cam.set_center(Vec2::new(34.0, 30.0)).unwrap();
    cam.set_zoom(1.5).unwrap();
    cam
}

#[test]
fn the_same_seed_draws_the_same_pixels() {
    let (img, sheet) = two_frames();
    let draw = || {
        let set = scene_set(99);
        let mut out = Vec::new();
        for style in styles(&img, &sheet) {
            for cam in [None, Some(camera())] {
                let mut s = Surface::new(64, 64);
                s.fill(c(10, 20, 40, 255));
                s.draw_particles(set.particles(), &style, cam.as_ref());
                out.push(s.as_bytes().to_vec());
            }
        }
        out
    };
    let (a, b) = (draw(), draw());
    assert_eq!(a, b);
    assert!(a.iter().all(|px| px.chunks_exact(4).any(|p| p != [10, 20, 40, 255])), "every scene draws something");
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
    use std::sync::{Arc, OnceLock};

    fn ctx() -> Option<Arc<GpuContext>> {
        static CTX: OnceLock<Option<Arc<GpuContext>>> = OnceLock::new();
        CTX.get_or_init(|| match GpuContext::new_headless() {
            Ok(c) => Some(c),
            Err(e) => {
                assert!(std::env::var("BRIGHTKILN_REQUIRE_GPU").is_err(), "GPU required but unavailable: {e}");
                eprintln!("SKIP: no GPU adapter ({e})");
                None
            }
        })
        .clone()
    }

    fn close(name: &str, gpu: &Surface, sw: &Surface) {
        let (max, n) = gpu.diff(sw).unwrap();
        assert!(max <= 2, "{name}: {n} pixels differ, by up to {max}");
    }

    #[test]
    fn tinted_and_additive_blits_match_software() {
        let Some(ctx) = ctx() else { return };
        let mut img = Surface::new(11, 7);
        for y in 0..7 {
            for x in 0..11 {
                img.set(x, y, c((x * 23) as u8, (y * 37) as u8, 200 - (x * y) as u8, (40 + x * 19) as u8));
            }
        }
        let gimg = GpuImage::from_surface(&ctx, &img).unwrap();
        let mut i = 0u32;
        for tint in [c(255, 255, 255, 255), c(128, 200, 30, 255), c(255, 90, 255, 77), c(3, 250, 129, 200)] {
            for blend in [BlendMode::Alpha, BlendMode::Add] {
                for alpha in [255u8, 140] {
                    i += 1;
                    let o = BlitOptions {
                        tint,
                        blend,
                        alpha,
                        angle: (i * 37) as f32,
                        scale: (1.0 + (i % 3) as f32 * 0.7, 1.3),
                        pivot: (5.5, 3.5),
                        flip_x: i.is_multiple_of(2),
                        ..Default::default()
                    };
                    let mut sw = Surface::new(40, 30);
                    sw.fill(c(30, 60, 90, if i.is_multiple_of(3) { 0 } else { 255 }));
                    let mut canvas = Canvas::new(&ctx, 40, 30).unwrap();
                    canvas.clear(sw.get(0, 0).unwrap());
                    for (x, y) in [(10.3, 12.0), (25.0, 14.6), (3.0, 3.0)] {
                        sw.blit_ex(&img, x, y, &o);
                        canvas.blit_ex(&gimg, x, y, &o);
                    }
                    close(&format!("{o:?}"), &canvas.read_pixels().unwrap(), &sw);
                }
            }
        }
    }

    #[test]
    fn particles_match_software_in_every_style() {
        let Some(ctx) = ctx() else { return };
        let (img, sheet) = two_frames();
        let gimg = GpuImage::from_surface(&ctx, &img).unwrap();
        let set = scene_set(5);
        assert!(set.particle_count() > 100);
        for (k, (ss, gs)) in styles(&img, &sheet).into_iter().zip(styles(&gimg, &sheet)).enumerate() {
            for cam in [None, Some(camera())] {
                let mut sw = Surface::new(64, 64);
                sw.fill(c(10, 20, 40, 255));
                sw.set_clip(Some(Rect { x: 1, y: 2, w: 60, h: 59 }));
                let mut canvas = Canvas::new(&ctx, 64, 64).unwrap();
                canvas.clear(c(10, 20, 40, 255));
                canvas.set_clip(Some(Rect { x: 1, y: 2, w: 60, h: 59 }));
                sw.draw_particles(set.particles(), &ss, cam.as_ref());
                canvas.draw_particles(set.particles(), &gs, cam.as_ref());
                assert_eq!(canvas.clip(), sw.clip());
                close(&format!("style {k} camera {}", cam.is_some()), &canvas.read_pixels().unwrap(), &sw);
            }
        }
    }
}
