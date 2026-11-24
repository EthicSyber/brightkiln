//! Animated WebP: hand-made files for every frame field and kind of damage, round trips through the encoder,
//! and the one way in and out.

#[path = "support/webp_fix.rs"]
mod webp_fix;
#[path = "support/webp_vp8_fix.rs"]
mod webp_vp8_fix;

use brightkiln::imaging::{
    self, webp, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Depth, Dispose, EncodeOptions, ErrorKind,
    Format, IccProfile, ImageMeta, Limits, Mode, OpenOptions, OverMath, PixelFormat, Raster, TextEntry,
};
use webp_fix::{riff, vp8x};

/// The `VP8L` stream of a raster, from the encoder (exact, its own form kept).
fn stream(r: &Raster) -> Vec<u8> {
    let o = webp::EncodeOptions { exact: true, reduce: false, effort: 2, ..Default::default() };
    let f = webp::encode(r, &ImageMeta::default(), &o).unwrap();
    let n = u32::from_le_bytes([f[16], f[17], f[18], f[19]]) as usize;
    f[20..20 + n].to_vec()
}

fn le24(v: u32) -> [u8; 3] {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// An ANMF chunk's payload: place, size, duration, flags (bit 1: no blending, bit 0: dispose), then the chunks.
fn anmf(x: u32, y: u32, (w, h): (u32, u32), ms: u32, flags: u8, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut v = Vec::new();
    for n in [x / 2, y / 2, w - 1, h - 1, ms] {
        v.extend_from_slice(&le24(n));
    }
    v.push(flags);
    v.extend_from_slice(&riff(chunks)[12..]);
    v
}

fn anim(bgra: [u8; 4], loops: u16) -> Vec<u8> {
    let mut v = bgra.to_vec();
    v.extend_from_slice(&loops.to_le_bytes());
    v
}

fn solid(w: u32, h: u32, fmt: PixelFormat, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, fmt).unwrap();
    r.fill(c);
    r
}

fn noise(w: u32, h: u32, fmt: PixelFormat, seed: u32) -> Raster {
    let mut r = Raster::new(w, h, fmt).unwrap();
    let mut s = seed.wrapping_mul(2654435761).wrapping_add(1);
    for y in 0..h {
        for x in 0..w {
            let mut c = [0f32; 4];
            for v in c.iter_mut() {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                *v = (s % 256) as f32 / 255.0;
            }
            match s % 5 {
                0 => c[3] = 0.0,
                1 | 2 => c[3] = 1.0,
                _ => {}
            }
            r.set_pixel(x, y, c);
        }
    }
    r
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let c = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
    let at = (y * r.width() + x) as usize * 4;
    [c[at], c[at + 1], c[at + 2], c[at + 3]]
}

/// Composed canvases as bytes, clear pixels all zero.
fn pictures(a: &AnimatedRaster, over: OverMath) -> Vec<Vec<u8>> {
    let o = ComposeOptions { over, ..Default::default() };
    a.canvases(&o)
        .unwrap()
        .map(|c| {
            let mut b = c.unwrap().to_bytes();
            for p in b.chunks_mut(4) {
                if p[3] == 0 {
                    p.fill(0);
                }
            }
            b
        })
        .collect()
}

fn strict() -> webp::DecodeOptions {
    webp::DecodeOptions { strict: true, ..Default::default() }
}

fn messages(w: &[imaging::ImagingError]) -> Vec<String> {
    w.iter().map(|e| e.message.clone()).collect()
}

/// A 6 x 4 animation: an opaque frame, a half-clear 2 x 2 frame at (2, 2) drawn over and cleared, a 2 x 2 frame
/// at (4, 0) replacing what is there.
fn sample_file(extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let f0 = stream(&solid(6, 4, PixelFormat::RGB8, [1.0, 0.0, 0.0, 1.0]));
    let f1 = stream(&solid(2, 2, PixelFormat::RGBA8, [0.0, 1.0, 0.0, 0.5]));
    let f2 = stream(&solid(2, 2, PixelFormat::RGBA8, [0.0, 0.0, 1.0, 0.25]));
    let mut c: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"VP8X", vp8x(webp_fix::ANIM | webp_fix::ALPHA, 6, 4)),
        (b"ANIM", anim([30, 20, 10, 40], 3)),
        (b"ANMF", anmf(0, 0, (6, 4), 70, 0, &[(b"VP8L", &f0)])),
        (b"ANMF", anmf(2, 2, (2, 2), 80, 1, &[(b"VP8L", &f1)])),
        (b"ANMF", anmf(4, 0, (2, 2), 90, 2, &[(b"VP8L", &f2)])),
    ];
    c.extend(extra.iter().cloned());
    let refs: Vec<(&[u8; 4], &[u8])> = c.iter().map(|(n, d)| (*n, d.as_slice())).collect();
    riff(&refs)
}

#[test]
fn frames_with_their_place_timing_and_flags() {
    let f = sample_file(&[]);
    let d = webp::decode_animated(&f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert!(d.header.animated);
    let a = &d.animation;
    assert_eq!((a.width, a.height, a.plays, a.background), (6, 4, 3, Some([10, 20, 30, 40])));
    assert_eq!(a.frames.len(), 3);
    let want = [
        (0, 0, 70, Dispose::None, Blend::Over),
        (2, 2, 80, Dispose::Background, Blend::Over),
        (4, 0, 90, Dispose::None, Blend::Source),
    ];
    for (f, w) in a.frames.iter().zip(want) {
        assert_eq!((f.x, f.y, f.delay, f.dispose, f.blend), (w.0, w.1, Delay::from_ms(w.2), w.3, w.4));
    }
    assert_eq!(a.frames[1].raster.format().mode, Mode::Rgba);
    let c = pictures(a, OverMath::Libwebp);
    assert_eq!(&c[1][(2 * 6 + 2) * 4..][..4], [126, 127, 0, 255]); // half green over red, libwebp's rounding
    assert_eq!(&c[2][(2 * 6 + 2) * 4..][..4], [0, 0, 0, 0]); // cleared
    assert_eq!(&c[2][4 * 4..][..4], [0, 0, 255, 64]); // replaced
                                                      // the single-image read is as before; the one way in gives every frame
    let s = webp::decode(&f, &Default::default()).unwrap();
    assert_eq!(messages(&s.warnings), ["animated WebP: only the first frame was read"]);
    let o = imaging::decode_animated(&f, &OpenOptions::default()).unwrap();
    assert_eq!((o.format, o.animation.frames.len()), (Format::WebP, 3));
    // a still file gives its image as one frame
    let still = webp::encode(&solid(3, 2, PixelFormat::RGB8, [0.5; 4]), &ImageMeta::default(), &Default::default());
    let d = webp::decode_animated(&still.unwrap(), &strict()).unwrap();
    assert!(!d.header.animated);
    assert_eq!((d.animation.frames.len(), d.animation.plays), (1, 1));
}

#[test]
fn lossy_frames_with_alpha() {
    let img = webp_fix::photo(16, 16, false, 3);
    let (payload, _, _) = webp_vp8_fix::write(&webp_vp8_fix::encode(&img, &webp_vp8_fix::EncOpts::default()));
    let a: Vec<u8> = (0..256u32).map(|i| (i * 7) as u8).collect();
    let al = webp_vp8_fix::alph(&a, 16, 16, 1, 1, 0, &webp_fix::Opts::default());
    let still = webp::decode(&webp_vp8_fix::lossy_alpha(&payload, &al, 16, 16), &Default::default()).unwrap().raster;
    let opaque = webp::decode(&webp_vp8_fix::lossy(&payload), &Default::default()).unwrap().raster;
    let f = riff(&[
        (b"VP8X", &vp8x(webp_fix::ANIM | webp_fix::ALPHA, 20, 16)),
        (b"ANIM", &anim([0; 4], 0)),
        (b"ANMF", &anmf(0, 0, (16, 16), 10, 0, &[(b"ALPH", &al), (b"VP8 ", &payload)])),
        (b"ANMF", &anmf(4, 0, (16, 16), 10, 0, &[(b"VP8 ", &payload)])),
    ]);
    let d = webp::decode_animated(&f, &strict()).unwrap();
    assert_eq!(d.animation.frames[0].raster, still);
    assert_eq!(d.animation.frames[1].raster, opaque);
    assert_eq!(d.animation.frames[1].raster.format(), PixelFormat::RGB8);
}

#[test]
fn problems_with_the_anim_chunk_are_soft() {
    let f0 = stream(&solid(2, 2, PixelFormat::RGB8, [1.0; 4]));
    let frame = anmf(0, 0, (2, 2), 10, 0, &[(b"VP8L", &f0)]);
    let x = vp8x(webp_fix::ANIM, 2, 2);
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (riff(&[(b"VP8X", &x), (b"ANMF", &frame)]), "WebP animation has no ANIM chunk"),
        (riff(&[(b"VP8X", &x), (b"ANIM", &[1, 2, 3]), (b"ANMF", &frame)]), "ANIM chunk is too short"),
        (
            riff(&[(b"VP8X", &x), (b"ANIM", &anim([0; 4], 2)), (b"ANIM", &anim([0; 4], 5)), (b"ANMF", &frame)]),
            "WebP file has a second ANIM chunk (ignored)",
        ),
    ];
    for (f, msg) in cases {
        let d = webp::decode_animated(&f, &Default::default()).unwrap();
        assert_eq!(messages(&d.warnings), [msg]);
        assert_eq!(d.animation.frames.len(), 1);
        assert_eq!(webp::decode_animated(&f, &strict()).unwrap_err().kind, ErrorKind::Format);
    }
    let d = webp::decode_animated(&riff(&[(b"VP8X", &x), (b"ANMF", &frame)]), &Default::default()).unwrap();
    assert_eq!((d.animation.plays, d.animation.background), (0, None));
}

#[test]
fn damage_after_the_first_frame_ends_the_animation() {
    let f0 = stream(&solid(4, 4, PixelFormat::RGB8, [1.0; 4]));
    let ok = anmf(0, 0, (4, 4), 10, 0, &[(b"VP8L", &f0)]);
    let x = vp8x(webp_fix::ANIM, 4, 4);
    let a = anim([0; 4], 0);
    let small = stream(&solid(2, 2, PixelFormat::RGB8, [1.0; 4]));
    let later: Vec<(Vec<u8>, &str)> = vec![
        (anmf(4, 0, (2, 2), 10, 0, &[(b"VP8L", &small)]), "WebP frame 1: ANMF frame does not fit on the canvas"),
        (anmf(0, 0, (2, 2), 10, 0, &[(b"ICCP", b"x")]), "WebP frame 1: ANMF frame has no image data"),
        (anmf(0, 0, (3, 2), 10, 0, &[(b"VP8L", &small)]), "WebP frame 1: ANMF frame is 3 x 2, but its image is 2 x 2"),
        (anmf(0, 0, (2, 2), 10, 0, &[(b"VP8L", &small[..small.len() - 2])]), "WebP frame 1: "),
        (vec![0; 9], "WebP frame 1: ANMF chunk is too short"),
    ];
    for (bad, msg) in later {
        let f = riff(&[(b"VP8X", &x), (b"ANIM", &a), (b"ANMF", &ok), (b"ANMF", &bad), (b"ANMF", &ok)]);
        let d = webp::decode_animated(&f, &strict()).unwrap();
        assert_eq!(d.animation.frames.len(), 1, "{msg}");
        let m = messages(&d.warnings);
        assert!(m.iter().any(|w| w.starts_with(msg) && w.ends_with("; the animation ends there")), "{msg}: {m:?}");
        // the same damage in the first frame is an error, as for decode
        let f = riff(&[(b"VP8X", &x), (b"ANIM", &a), (b"ANMF", &bad), (b"ANMF", &ok)]);
        assert!(webp::decode_animated(&f, &Default::default()).is_err(), "{msg}");
    }
}

#[test]
fn limits_bound_the_frames() {
    let f = sample_file(&[]);
    let o = webp::DecodeOptions { limits: Limits { max_frames: 2, ..Default::default() }, ..Default::default() };
    assert_eq!(webp::decode_animated(&f, &o).unwrap_err().kind, ErrorKind::Limit);
    // the frames' bytes as stored (6 x 4 RGBA, as the VP8X flags say there is alpha, and two 2 x 2 RGBA frames)
    let all = webp::decode_animated(&f, &Default::default()).unwrap().animation;
    let total: u64 = all.frames.iter().map(|f| f.raster.to_bytes().len() as u64).sum();
    assert_eq!(total, 96 + 16 + 16);
    let o = webp::DecodeOptions {
        limits: Limits { max_animation_bytes: total - 1, ..Default::default() },
        ..Default::default()
    };
    assert_eq!(webp::decode_animated(&f, &o).unwrap_err().kind, ErrorKind::Limit);
    let o = webp::DecodeOptions {
        limits: Limits { max_animation_bytes: total, ..Default::default() },
        ..Default::default()
    };
    assert_eq!(webp::decode_animated(&f, &o).unwrap().animation.frames.len(), 3);
}

#[test]
fn libwebp_does_not_blend_key_frames() {
    // a half-clear frame over the clear canvas: libwebp keeps it as it is on a key frame (the first, or after a
    // whole-canvas frame was cleared), and blends it (rounding down) elsewhere
    let half = |x, y, dispose| AnimFrame {
        x,
        y,
        dispose,
        blend: Blend::Over,
        ..AnimFrame::new(solid(2, 2, PixelFormat::RGBA8, [0.8, 0.2, 0.2, 0.55]), Delay::from_ms(10))
    };
    let mut a = AnimatedRaster::new(4, 2);
    a.frames.push(half(0, 0, Dispose::None));
    a.frames.push(half(2, 0, Dispose::None));
    let (e, l) = (pictures(&a, OverMath::Exact), pictures(&a, OverMath::Libwebp));
    assert_eq!(e[0], l[0]); // the first frame is a key frame
    assert_eq!(&l[0][..4], [204, 51, 51, 140]);
    assert_eq!(&l[1][8..12], [203, 50, 50, 140]); // blended over the clear canvas, libwebp's rounding
                                                  // after a cleared frame that was not a key frame, pixels inside its rectangle are not blended
    let mut b = AnimatedRaster::new(4, 2);
    b.frames.push(AnimFrame {
        x: 3,
        y: 1,
        ..AnimFrame::new(solid(1, 1, PixelFormat::RGB8, [1.0; 4]), Delay::from_ms(1))
    });
    b.frames.push(half(0, 0, Dispose::Background));
    b.frames.push(half(1, 0, Dispose::None));
    let l = pictures(&b, OverMath::Libwebp);
    assert_eq!(&l[1][..4], [203, 50, 50, 140]); // not a key frame: blended over the clear canvas
    assert_eq!(&l[2][4..8], [204, 51, 51, 140]); // inside the cleared rectangle
    assert_eq!(&l[2][8..12], [203, 50, 50, 140]); // outside it
                                                  // a whole-canvas frame cleared afterwards: the next frame is a key frame
    let mut c = AnimatedRaster::new(2, 2);
    c.frames.push(AnimFrame::new(solid(2, 2, PixelFormat::RGB8, [1.0; 4]), Delay::from_ms(10)));
    c.frames[0].dispose = Dispose::Background;
    c.frames.push(AnimFrame { x: 0, ..half(0, 0, Dispose::None) });
    assert_eq!(&pictures(&c, OverMath::Libwebp)[1][..4], [204, 51, 51, 140]);
}

// ---- writing ----

fn sample(frames: Vec<(Raster, u32, u32, Dispose, Blend)>, w: u32, h: u32) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(w, h);
    a.plays = 2;
    a.background = Some([1, 2, 3, 4]);
    for (i, (r, x, y, dispose, blend)) in frames.into_iter().enumerate() {
        a.frames.push(AnimFrame { x, y, dispose, blend, ..AnimFrame::new(r, Delay::from_ms(10 * i as u32 + 5)) });
    }
    a
}

const AS_GIVEN: imaging::FrameLayout = imaging::FrameLayout::AsGiven;
const OPTIMIZED: imaging::FrameLayout = imaging::FrameLayout::Optimized;

/// Options that write the frames as given (for tests of how frames are written).
fn as_given() -> webp::EncodeOptions {
    webp::EncodeOptions { frame_layout: AS_GIVEN, ..Default::default() }
}

fn round_trip(a: &AnimatedRaster, o: &webp::EncodeOptions) -> AnimatedRaster {
    let f = webp::encode_animated(a, o).unwrap();
    let d = webp::decode_animated(&f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.header.frames as usize, d.animation.frames.len());
    d.animation
}

#[test]
fn every_kind_of_frame_round_trips() {
    let ops = [
        (Dispose::None, Blend::Source),
        (Dispose::Background, Blend::Over),
        (Dispose::None, Blend::Over),
        (Dispose::Background, Blend::Source),
        (Dispose::Previous, Blend::Over),
    ];
    let pal = [[255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 0, 0]];
    let mut ix = Raster::from_bytes(
        5,
        3,
        PixelFormat::new(Mode::Indexed, Depth::U8),
        &[0, 1, 2, 1, 0, 2, 2, 1, 0, 0, 1, 2, 0, 1, 1],
    )
    .unwrap();
    ix.set_palette(pal.to_vec()).unwrap();
    let sets: Vec<Vec<Raster>> = vec![
        vec![
            noise(13, 9, PixelFormat::RGBA8, 1),
            noise(5, 4, PixelFormat::RGBA8, 2),
            noise(7, 3, PixelFormat::RGBA8, 3),
        ],
        vec![noise(13, 9, PixelFormat::RGB8, 4), noise(5, 4, PixelFormat::RGBA8, 5), ix.clone()],
        vec![noise(13, 9, PixelFormat::RGBA16, 6), noise(3, 3, PixelFormat::GREY16, 7), ix],
    ];
    for (k, rasters) in sets.iter().enumerate() {
        for shift in 0..ops.len() {
            for odd in [false, true] {
                let frames: Vec<_> = rasters
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let (d, b) = ops[(i + shift) % ops.len()];
                        let (x, y) = match (i, odd) {
                            (0, _) => (0, 0),
                            (_, false) => ((2 * i as u32 % (14 - r.width())) & !1, 2 * (i as u32 % 2)),
                            (_, true) => (1 + 2 * i as u32 % (13 - r.width()), 1 + 2 * (i as u32 % 2)),
                        };
                        (r.clone(), x, y, d, b)
                    })
                    .collect();
                let a = sample(frames, 13, 9);
                for (exact, frame_layout) in
                    [(false, AS_GIVEN), (true, AS_GIVEN), (false, OPTIMIZED), (true, OPTIMIZED)]
                {
                    let o = webp::EncodeOptions { exact, effort: 1, frame_layout, ..Default::default() };
                    let b = round_trip(&a, &o);
                    assert_eq!(b.frames.len(), a.frames.len());
                    assert_eq!((b.plays, b.background), (2, Some([1, 2, 3, 4])));
                    for (p, q) in a.frames.iter().zip(&b.frames) {
                        assert_eq!(p.delay, q.delay);
                    }
                    let a8 = AnimatedRaster {
                        frames: a
                            .frames
                            .iter()
                            .map(|f| AnimFrame {
                                raster: f.raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap(),
                                ..f.clone()
                            })
                            .collect(),
                        ..a.clone()
                    };
                    // the writer composes as libwebp does (4j1): the file plays as the animation does in libwebp
                    assert_eq!(
                        pictures(&b, OverMath::Libwebp),
                        pictures(&a8, OverMath::Libwebp),
                        "set {k} shift {shift} odd {odd}"
                    );
                    // and, where no frame was rebuilt from a composed canvas, with exact rounding too
                    let composed = b.frames.iter().all(|f| f.blend == Blend::Source && f.dispose == Dispose::None)
                        && a.frames.iter().any(|f| f.blend == Blend::Over || f.dispose != Dispose::None);
                    let filled = a.frames.iter().skip(1).any(|f| f.blend == Blend::Source && (f.x | f.y) & 1 == 1);
                    if !composed && !filled && frame_layout == AS_GIVEN {
                        assert_eq!(
                            pictures(&b, OverMath::Exact),
                            pictures(&a8, OverMath::Exact),
                            "set {k} shift {shift} odd {odd}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn odd_offsets_and_what_webp_cannot_say() {
    let bg = noise(8, 8, PixelFormat::RGB8, 1);
    let dot = solid(3, 3, PixelFormat::RGBA8, [1.0, 1.0, 0.0, 0.5]);
    // an odd offset drawn over: widened up and left, its added pixels clear, still drawn over
    let a = sample(
        vec![(bg.clone(), 0, 0, Dispose::None, Blend::Source), (dot.clone(), 3, 1, Dispose::None, Blend::Over)],
        8,
        8,
    );
    let b = round_trip(&a, &as_given());
    let f = &b.frames[1];
    assert_eq!((f.x, f.y, f.raster.width(), f.raster.height(), f.blend), (2, 0, 4, 4, Blend::Over));
    assert_eq!(px(&f.raster, 0, 0), [0, 0, 0, 0]);
    assert_eq!(pictures(&b, OverMath::Exact), pictures(&a, OverMath::Exact));
    assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&a, OverMath::Libwebp));
    // one replacing what is there: the added pixels come from the canvas
    let a = sample(
        vec![(bg.clone(), 0, 0, Dispose::None, Blend::Source), (dot.clone(), 3, 1, Dispose::None, Blend::Source)],
        8,
        8,
    );
    let b = round_trip(&a, &as_given());
    assert_eq!((b.frames[1].blend, px(&b.frames[1].raster, 0, 0)), (Blend::Source, px(&bg, 2, 0)));
    assert_eq!(pictures(&b, OverMath::Exact), pictures(&a, OverMath::Exact));
    // cleared afterwards over pixels that are not clear, and Previous: written from the composed canvases
    let cases = [
        vec![(bg.clone(), 0, 0, Dispose::None, Blend::Source), (dot.clone(), 3, 1, Dispose::Background, Blend::Over)],
        vec![
            (bg.clone(), 0, 0, Dispose::None, Blend::Source),
            (dot.clone(), 2, 2, Dispose::Previous, Blend::Over),
            (dot.clone(), 4, 4, Dispose::None, Blend::Over),
        ],
    ];
    for frames in cases {
        let mut a = sample(frames, 8, 8);
        a.frames.push(AnimFrame::new(solid(1, 1, PixelFormat::RGB8, [0.0; 4]), Delay::from_ms(7)));
        let b = round_trip(&a, &as_given());
        assert!(b.frames.iter().all(|f| f.blend == Blend::Source && f.dispose == Dispose::None));
        assert!(b.frames.iter().all(|f| (f.x | f.y) & 1 == 0));
        // composed as libwebp does (4j1)
        assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&a, OverMath::Libwebp));
    }
    // cleared afterwards with only clear pixels added (nothing drawn there yet): written as it is
    let a = sample(
        vec![
            (solid(2, 2, PixelFormat::RGB8, [1.0; 4]), 0, 0, Dispose::None, Blend::Source),
            (dot, 5, 5, Dispose::Background, Blend::Over),
        ],
        8,
        8,
    );
    let b = round_trip(&a, &as_given());
    assert_eq!((b.frames[1].x, b.frames[1].dispose), (4, Dispose::Background));
    assert_eq!(pictures(&b, OverMath::Exact), pictures(&a, OverMath::Exact));
    // Previous on the first frame is Background
    let mut a = sample(vec![(bg, 1, 1, Dispose::Previous, Blend::Over)], 9, 9);
    a.frames.push(AnimFrame::new(solid(1, 1, PixelFormat::RGB8, [0.0; 4]), Delay::from_ms(7)));
    let b = round_trip(&a, &as_given());
    assert_eq!((b.frames[0].x, b.frames[0].dispose), (0, Dispose::Background));
    assert_eq!(pictures(&b, OverMath::Exact), pictures(&a, OverMath::Exact));
}

#[test]
fn timing_container_and_errors() {
    let r = solid(2, 2, PixelFormat::RGB8, [0.3; 4]);
    let mut a = AnimatedRaster::new(2, 2);
    a.plays = 70_000;
    for d in [Delay { num: 1, den: 3 }, Delay { num: 20_000, den: 1 }, Delay { num: 7, den: 0 }] {
        a.frames.push(AnimFrame::new(r.clone(), d));
    }
    let f = webp::encode_animated(&a, &Default::default()).unwrap();
    let h = webp::probe(&f).unwrap();
    assert!(h.animated && h.extended && h.lossless && !h.alpha);
    assert_eq!(h.frames, 3);
    let b = webp::decode_animated(&f, &strict()).unwrap().animation;
    assert_eq!((b.plays, b.background), (65535, Some([0, 0, 0, 0])));
    let ms: Vec<Delay> = b.frames.iter().map(|f| f.delay).collect();
    assert_eq!(ms, [Delay::from_ms(333), Delay::from_ms(0xFF_FFFF), Delay::from_ms(70)]);
    // the first frame not covering the canvas makes it have alpha
    let mut c = AnimatedRaster::new(4, 4);
    c.frames.push(AnimFrame { x: 2, ..AnimFrame::new(r.clone(), Delay::from_ms(1)) });
    assert!(webp::probe(&webp::encode_animated(&c, &Default::default()).unwrap()).unwrap().alpha);
    // metadata
    let mut m = AnimatedRaster::still_image(r.clone(), ImageMeta::default());
    m.meta.icc = Some(IccProfile { name: String::new(), data: vec![1, 2, 3] });
    m.meta.text.push(TextEntry::new("XML:com.adobe.xmp", "<x/>"));
    let f = webp::encode_animated(&m, &Default::default()).unwrap();
    let back = webp::decode_animated(&f, &strict()).unwrap().animation.meta;
    assert_eq!(back.icc.as_ref().map(|p| p.data.clone()), Some(vec![1, 2, 3]));
    assert_eq!(back.text_value("XML:com.adobe.xmp"), Some("<x/>"));
    // what WebP cannot hold
    let big = AnimatedRaster::still_image(Raster::new(20_000, 1, PixelFormat::GREY8).unwrap(), ImageMeta::default());
    assert_eq!(webp::encode_animated(&big, &Default::default()).unwrap_err().kind, ErrorKind::Invalid);
    let mut wide = AnimatedRaster::new((1 << 24) + 1, 1);
    wide.frames.push(AnimFrame::new(r.clone(), Delay::from_ms(1)));
    assert_eq!(webp::encode_animated(&wide, &Default::default()).unwrap_err().kind, ErrorKind::Invalid);
    let o = webp::EncodeOptions { effort: 10, ..Default::default() };
    assert_eq!(webp::encode_animated(&a, &o).unwrap_err().kind, ErrorKind::Invalid);
    assert!(webp::encode_animated(&AnimatedRaster::new(2, 2), &Default::default()).is_err());
    // the one way out
    let f = imaging::encode_animated(&a, &EncodeOptions::for_format(Format::WebP).unwrap()).unwrap();
    assert_eq!(imaging::decode_animated(&f, &OpenOptions::default()).unwrap().animation.frames.len(), 3);
}

#[test]
fn damaged_files_never_panic() {
    let a = sample(
        vec![
            (noise(9, 7, PixelFormat::RGBA8, 1), 0, 0, Dispose::None, Blend::Source),
            (noise(3, 3, PixelFormat::RGBA8, 2), 3, 2, Dispose::Background, Blend::Over),
        ],
        9,
        7,
    );
    for f in [sample_file(&[]), webp::encode_animated(&a, &Default::default()).unwrap()] {
        let check = |b: &[u8]| {
            for o in [webp::DecodeOptions::default(), webp::DecodeOptions { allow_partial: true, ..strict() }] {
                if let Ok(d) = webp::decode_animated(b, &o) {
                    d.animation.validate().unwrap();
                    for over in [OverMath::Exact, OverMath::Libwebp] {
                        for c in d.animation.canvases(&ComposeOptions { over, ..Default::default() }).unwrap() {
                            c.unwrap();
                        }
                    }
                }
            }
        };
        for n in 0..f.len() {
            check(&f[..n]);
        }
        let mut s = 777u32;
        for _ in 0..2000 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            let mut b = f.clone();
            let at = (s >> 8) as usize % b.len();
            b[at] ^= 1 << (s % 8);
            check(&b);
        }
    }
}

#[test]
fn the_writer_composes_as_libwebp() {
    // where the writer builds frames from composed canvases, it composes as libwebp does: the file then plays
    // in libwebp as the animation does, whichever way it was written (before 4j1 these were off by a level or
    // more where partly clear pixels were drawn over others)
    let bg = noise(12, 10, PixelFormat::RGBA8, 1);
    let cases = [
        // Previous after the first frame: written from the composed canvases
        vec![
            (bg.clone(), 0, 0, Dispose::None, Blend::Source),
            (noise(5, 4, PixelFormat::RGBA8, 2), 2, 2, Dispose::Previous, Blend::Over),
            (noise(6, 5, PixelFormat::RGBA8, 3), 4, 4, Dispose::None, Blend::Over),
        ],
        // a Source frame at an odd offset after a blend: its added pixels come from the canvas
        vec![
            (bg.clone(), 0, 0, Dispose::None, Blend::Source),
            (noise(7, 6, PixelFormat::RGBA8, 4), 2, 2, Dispose::None, Blend::Over),
            (noise(4, 4, PixelFormat::RGBA8, 5), 3, 3, Dispose::None, Blend::Source),
        ],
    ];
    for frames in cases {
        let a = sample(frames, 12, 10);
        assert_ne!(pictures(&a, OverMath::Exact), pictures(&a, OverMath::Libwebp), "a case where it matters");
        let b = round_trip(&a, &as_given());
        assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&a, OverMath::Libwebp));
    }
    // a frame after the first widened to cover the canvas and cleared: libwebp would not blend the frame after
    // it, so the animation is written from its composed canvases
    let mut first = noise(9, 9, PixelFormat::RGBA8, 6).to_bytes();
    for (i, p) in first.chunks_mut(4).enumerate() {
        if i < 9 || i.is_multiple_of(9) {
            p.fill(0);
        } else {
            p[3] = 255;
        }
    }
    let first = Raster::from_bytes(9, 9, PixelFormat::RGBA8, &first).unwrap();
    let covering = sample(
        vec![
            (first, 0, 0, Dispose::None, Blend::Source),
            (noise(8, 8, PixelFormat::RGBA8, 7), 1, 1, Dispose::Background, Blend::Over),
            (noise(9, 9, PixelFormat::RGBA8, 8), 0, 0, Dispose::None, Blend::Over),
        ],
        9,
        9,
    );
    let b = round_trip(&covering, &as_given());
    assert!(b.frames.iter().all(|f| f.blend == Blend::Source && f.dispose == Dispose::None));
    assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&covering, OverMath::Libwebp));
    // Previous on the first frame is written as Background, after which libwebp draws the next frame without
    // blending: found by the animation_roundtrip fuzz target
    let a = sample(
        vec![
            (noise(8, 2, PixelFormat::RGBA8, 9), 0, 1, Dispose::Previous, Blend::Over),
            (noise(13, 3, PixelFormat::RGBA8, 10), 0, 0, Dispose::None, Blend::Over),
        ],
        14,
        4,
    );
    let b = round_trip(&a, &as_given());
    assert!(b.frames.iter().all(|f| f.blend == Blend::Source));
    assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&a, OverMath::Libwebp));
    // the same as the last frame: nothing follows the cleared frame, so the frames are kept
    let mut a2 = covering.clone();
    a2.frames.pop();
    let b = round_trip(&a2, &as_given());
    assert_eq!((b.frames[1].x, b.frames[1].raster.width(), b.frames[1].dispose), (0, 9, Dispose::Background));
    assert_eq!(pictures(&b, OverMath::Libwebp), pictures(&a2, OverMath::Libwebp));
}
