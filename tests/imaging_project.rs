//! Perspectives (`resample::project`, `Projective`, 0.34 2d2): equal to `transform` wherever the map is affine,
//! the same for every thread count, the edge behind the horizon, quads, and hostile values. The per-pixel
//! reference of the definition is in python/tests/test_resample_reference.py (project.json).

use brightkiln::imaging::filter::{FilterOptions, Light};
use brightkiln::imaging::resample::{project, transform, Affine, Frame, Projective, Sampler, Transform};
use brightkiln::imaging::{ColorSpace, Depth, Edge, Mode, PixelFormat, Raster};
use brightkiln::Rect;

fn image(w: u32, h: u32, fmt: PixelFormat, seed: u32) -> Raster {
    let mut s = seed.wrapping_mul(2_654_435_761) | 1;
    let mut r = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let v = s.to_le_bytes().map(|b| b as f32 / 255.0);
            assert!(r.set_pixel(x, y, [v[0], v[1], v[2], 0.2 + 0.8 * v[3]]));
        }
    }
    r
}

const SAMPLERS: [Sampler; 6] =
    [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];

fn formats() -> Vec<PixelFormat> {
    vec![
        PixelFormat::RGBA8,
        PixelFormat::RGBA16,
        PixelFormat::GREY8,
        PixelFormat::new(Mode::GreyAlpha, Depth::U16),
        PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear },
    ]
}

#[test]
fn affine_maps_are_transform_exactly() {
    let maps = [
        Affine::IDENTITY,
        Affine::translate(3.0, -2.0),
        Affine::rotate(90.0),
        Affine::rotate_about(17.0, 6.0, 4.0),
        Affine::scale(0.4, 1.7),
        Affine::shear(0.3, -0.2).then(&Affine::translate(0.25, 1.5)),
    ];
    for fmt in formats() {
        let img = image(19, 13, fmt, 7);
        for a in maps {
            for s in SAMPLERS {
                for (edge, frame) in [
                    (Edge::Transparent, Frame::Fit),
                    (Edge::Constant([0.1, 0.9, 0.3, 0.5]), Frame::Same),
                    (Edge::Clamp, Frame::Rect(Rect { x: -4, y: -3, w: 30, h: 25 })),
                ] {
                    let t = Transform { sampler: s, frame, base: FilterOptions { edge, ..Default::default() } };
                    let want = transform(&img, &a, &t).unwrap();
                    // the map as given, and scaled (a projective map is the same for any non-zero factor)
                    for k in [1.0, 2.0] {
                        let p = Projective {
                            a: a.a * k,
                            b: a.b * k,
                            c: a.c * k,
                            d: a.d * k,
                            e: a.e * k,
                            f: a.f * k,
                            i: k,
                            ..Projective::IDENTITY
                        };
                        let got = project(&img, &p, &t).unwrap();
                        if k == 1.0 {
                            assert!(got == want, "{fmt:?} {a:?} {s:?} {edge:?}");
                        } else {
                            assert_eq!((got.width(), got.height()), (want.width(), want.height()));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn results_do_not_depend_on_the_thread_count() {
    let img = image(300, 270, PixelFormat::RGBA8, 3);
    let q =
        Projective::quad([0.0, 0.0, 300.0, 270.0], [[60.0, 10.0], [250.0, 0.0], [300.0, 270.0], [0.0, 240.0]]).unwrap();
    for s in [Sampler::Lanczos3, Sampler::Nearest, Sampler::Box] {
        let run = |threads| {
            let base = FilterOptions { threads, light: Light::Stored, ..Default::default() };
            project(&img, &q, &Transform { sampler: s, base, ..Default::default() }).unwrap()
        };
        let one = run(1);
        for threads in [2, 5] {
            assert!(run(threads) == one, "{s:?}, {threads} threads");
        }
    }
}

#[test]
fn a_perspective_keeps_flat_images_flat_and_its_outside_transparent() {
    let mut img = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
    img.fill([0.2, 0.6, 0.9, 1.0]);
    let q = Projective::quad([0.0, 0.0, 40.0, 30.0], [[15.0, 0.0], [25.0, 0.0], [40.0, 30.0], [0.0, 30.0]]).unwrap();
    for s in SAMPLERS {
        let out = project(&img, &q, &Transform { sampler: s, ..Default::default() }).unwrap();
        assert_eq!((out.width(), out.height()), (40, 30));
        assert_eq!(out.get_pixel(1, 1).unwrap()[3], 0.0, "{s:?}");
        assert_eq!(out.get_pixel(20, 20), img.get_pixel(0, 0), "{s:?}");
    }
    // a frame reaching behind the horizon: those pixels are the edge colour exactly
    let edge = Edge::Constant([1.0, 0.0, 0.0, 1.0]);
    let t = Transform {
        frame: Frame::Rect(Rect { x: -10, y: -40, w: 60, h: 80 }),
        base: FilterOptions { edge, ..Default::default() },
        ..Default::default()
    };
    let out = project(&img, &q, &t).unwrap();
    assert_eq!(out.get_pixel(0, 0), Some([1.0, 0.0, 0.0, 1.0]));
    let inv = q.inverse().unwrap();
    assert!(inv.apply(-9.5, -39.5).is_none(), "the corner lies behind the horizon");
    // with a repeating edge that frame is refused
    let t = Transform { base: FilterOptions { edge: Edge::Clamp, ..Default::default() }, ..t };
    assert!(project(&img, &q, &t).is_err());
    let t = Transform { base: FilterOptions { edge: Edge::Clamp, ..Default::default() }, ..Default::default() };
    assert!(project(&img, &q, &t).is_ok());
}

#[test]
fn steep_perspectives_stay_bounded() {
    // the far side almost a point: windows near it are stretched to the bound, never past the cap
    let img = image(200, 150, PixelFormat::RGBA8, 9);
    let q =
        Projective::quad([0.0, 0.0, 200.0, 150.0], [[99.0, 0.0], [101.0, 0.0], [200.0, 150.0], [0.0, 150.0]]).unwrap();
    for s in [Sampler::Lanczos3, Sampler::Box] {
        let t =
            Transform { sampler: s, frame: Frame::Rect(Rect { x: -20, y: -60, w: 240, h: 230 }), ..Default::default() };
        let out = project(&img, &q, &t).unwrap();
        assert_eq!(out.get_pixel(0, 0).unwrap()[3], 0.0);
        assert!(out.get_pixel(120, 200).unwrap()[3] > 0.1, "inside the quad");
    }
    let q = Projective::quad([0.0, 0.0, 12.0, 9.0], [[0.0, 0.0], [7.0, 1.5], [6.0, 5.0], [0.5, 8.0]]).unwrap();
    let t = Transform { frame: Frame::Rect(Rect { x: -5, y: -4, w: 17, h: 16 }), ..Default::default() };
    assert!(project(&image(12, 9, PixelFormat::RGBA8, 1), &q, &t).is_ok());
}

#[test]
fn quads_bounds_and_composition() {
    let to = [[3.0, 1.0], [20.0, -2.0], [25.0, 18.0], [-1.0, 12.0]];
    let m = Projective::quad([2.0, 4.0, 10.0, 6.0], to).unwrap();
    assert!(m.bounds(12, 10).is_some());
    let unit = Projective::quad([0.0, 0.0, 1.0, 1.0], to).unwrap();
    let (x, y) = unit.apply(1.0, 1.0).unwrap();
    assert!((x - 25.0).abs() < 1e-9 && (y - 18.0).abs() < 1e-9);
    // then composes in order: first m, then the inverse of m gives the identity
    let id = m.then(&m.inverse().unwrap());
    for (px, py) in [(0.0, 0.0), (7.5, -3.0), (100.0, 2.0)] {
        let (u, v) = id.apply(px, py).unwrap();
        assert!((u - px).abs() < 1e-9 && (v - py).abs() < 1e-9);
    }
    // a parallelogram is affine exactly; its bounds are the affine bounds
    let p = Projective::quad([0.0, 0.0, 4.0, 3.0], [[0.0, 0.0], [3.0, 3.0], [3.0, 7.0], [0.0, 4.0]]).unwrap();
    let a = p.to_affine().unwrap();
    assert_eq!(p.bounds(4, 3), a.bounds(4, 3));
    // the default and From<Affine>
    assert_eq!(Projective::default(), Projective::IDENTITY);
    assert_eq!(Projective::from(Affine::rotate(30.0)).to_affine(), Some(Affine::rotate(30.0)));
}

#[test]
fn hostile_values_fail_cleanly() {
    let img = image(10, 8, PixelFormat::RGBA8, 2);
    let t = Transform::default();
    for m in [
        Projective { a: f64::NAN, ..Projective::IDENTITY },
        Projective { h: f64::INFINITY, ..Projective::IDENTITY },
        Projective { a: 0.0, b: 0.0, c: 0.0, ..Projective::IDENTITY },
        Projective { g: -0.2, ..Projective::IDENTITY },
        Projective { i: -1.0, ..Projective::IDENTITY },
        Projective { g: 1e-300, h: 0.0, a: 1e300, ..Projective::IDENTITY },
        Projective { g: 0.01, a: 1e9, e: 1e9, ..Projective::IDENTITY },
    ] {
        assert!(project(&img, &m, &t).is_err(), "{m:?}");
    }
    let q = Projective::quad([0.0, 0.0, 10.0, 8.0], [[1.0, 0.0], [9.0, 1.0], [10.0, 8.0], [0.0, 7.0]]).unwrap();
    assert!(
        project(&img, &q, &Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: -1, h: 4 }), ..t.clone() }).is_err()
    );
    assert!(project(
        &img,
        &q,
        &Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: 1 << 20, h: 1 << 20 }), ..t.clone() }
    )
    .is_err());
    // empty images and frames
    let empty = Raster::new(0, 0, PixelFormat::RGBA8).unwrap();
    assert_eq!(project(&empty, &q, &t).unwrap().width(), 0);
    let none =
        project(&img, &q, &Transform { frame: Frame::Rect(Rect { x: 0, y: 0, w: 0, h: 5 }), ..t.clone() }).unwrap();
    assert_eq!((none.width(), none.height()), (0, 5));
    // quads that cannot be: folded, crossed, on a line, without area, not finite
    for to in [
        [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]],
        [[0.0, 0.0], [4.0, 0.0], [1.0, 1.0], [0.0, 4.0]],
        [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, 1.0]],
        [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
        [[f64::INFINITY, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    ] {
        assert!(Projective::quad([0.0, 0.0, 1.0, 1.0], to).is_err(), "{to:?}");
    }
    assert!(Projective::quad([0.0, 0.0, -1.0, 1.0], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).is_err());
    assert!(Projective::quad([f64::NAN, 0.0, 1.0, 1.0], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).is_err());
    assert!(Projective { a: 0.0, e: 0.0, ..Projective::IDENTITY }.inverse().is_none());
    assert!(Projective { g: 1.0, ..Projective::IDENTITY }.apply(-1.0, 0.0).is_none());
}
