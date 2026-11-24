//! Animated PNG: hand-made files for every animation chunk and kind of damage, round trips through the encoder,
//! and the one way in and out.

use brightkiln::compress::{self, crc32_update};
use brightkiln::imaging::{
    self, png, AnimFrame, AnimatedRaster, Background, Blend, ComposeOptions, Delay, Depth, Dispose, EncodeOptions,
    ErrorKind, Format, ImageMeta, Limits, Mode, OpenOptions, PixelFormat, Raster, TextEntry,
};

const INDEXED: PixelFormat = PixelFormat::new(Mode::Indexed, Depth::U8);
const AS_GIVEN: imaging::FrameLayout = imaging::FrameLayout::AsGiven;
const OPTIMIZED: imaging::FrameLayout = imaging::FrameLayout::Optimized;

// ---- a PNG writer of its own, chunk by chunk ----

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32_update(crc32_update(0, name), data).to_be_bytes());
}

fn ihdr(w: u32, h: u32, depth: u8, ct: u8) -> Vec<u8> {
    let mut v = w.to_be_bytes().to_vec();
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[depth, ct, 0, 0, 0]);
    v
}

fn actl(n: u32, plays: u32) -> Vec<u8> {
    let mut v = n.to_be_bytes().to_vec();
    v.extend_from_slice(&plays.to_be_bytes());
    v
}

/// An fcTL chunk's payload: sequence number, size, place, delay, dispose and blend ops.
fn fctl(seq: u32, (w, h, x, y): (u32, u32, u32, u32), (num, den): (u16, u16), ops: (u8, u8)) -> Vec<u8> {
    let mut v = Vec::new();
    for n in [seq, w, h, x, y] {
        v.extend_from_slice(&n.to_be_bytes());
    }
    v.extend_from_slice(&num.to_be_bytes());
    v.extend_from_slice(&den.to_be_bytes());
    v.extend_from_slice(&[ops.0, ops.1]);
    v
}

/// zlib data of 8-bit RGBA rows (filter 0).
fn rgba_data(w: u32, px: &[[u8; 4]]) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in px.chunks(w as usize) {
        raw.push(0);
        for p in row {
            raw.extend_from_slice(p);
        }
    }
    compress::deflate(&raw, compress::Format::Zlib, 6).unwrap()
}

fn fdat(seq: u32, data: &[u8]) -> Vec<u8> {
    let mut v = seq.to_be_bytes().to_vec();
    v.extend_from_slice(data);
    v
}

fn file(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut f = vec![137, 80, 78, 71, 13, 10, 26, 10];
    for (n, d) in chunks {
        chunk(&mut f, n, d);
    }
    f
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const HALF: [u8; 4] = [0, 255, 0, 128];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A 4 x 4 animation of three frames: the default image (red) as frame 0, a 2 x 2 half-clear green frame at
/// (1, 1) drawn over, cleared afterwards, and a 1 x 1 blue frame at (3, 0) replacing what is there.
fn three() -> Vec<u8> {
    let f0 = rgba_data(4, &[RED; 16]);
    let f1 = rgba_data(2, &[HALF; 4]);
    let f2 = rgba_data(1, &[BLUE]);
    file(&[
        (b"IHDR", ihdr(4, 4, 8, 6)),
        (b"acTL", actl(3, 2)),
        (b"fcTL", fctl(0, (4, 4, 0, 0), (1, 10), (0, 0))),
        (b"IDAT", f0),
        (b"fcTL", fctl(1, (2, 2, 1, 1), (7, 0), (1, 1))),
        (b"fdAT", fdat(2, &f1)),
        (b"fcTL", fctl(3, (1, 1, 3, 0), (65535, 65535), (2, 0))),
        (b"fdAT", fdat(4, &f2)),
        (b"IEND", Vec::new()),
    ])
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let mut b = [0u8; 4];
    b.copy_from_slice(&r.read_rect_bytes(x, y));
    b
}

trait Pixel {
    fn read_rect_bytes(&self, x: u32, y: u32) -> Vec<u8>;
}

impl Pixel for Raster {
    fn read_rect_bytes(&self, x: u32, y: u32) -> Vec<u8> {
        let c = self.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
        let w = c.width() as usize;
        let b = c.to_bytes();
        let at = (y as usize * w + x as usize) * 4;
        b[at..at + 4].to_vec()
    }
}

fn canvases(a: &AnimatedRaster) -> Vec<Raster> {
    a.canvases(&ComposeOptions::default()).unwrap().map(|c| c.unwrap()).collect()
}

fn strict() -> png::DecodeOptions {
    png::DecodeOptions { strict: true, ..Default::default() }
}

fn messages(w: &[imaging::ImagingError]) -> Vec<String> {
    w.iter().map(|e| e.message.clone()).collect()
}

#[test]
fn frames_with_their_place_timing_and_ops() {
    let f = three();
    let d = png::decode_animated(&f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert!(d.header.animated);
    let a = &d.animation;
    assert_eq!((a.width, a.height, a.plays, a.background, a.still.is_none()), (4, 4, 2, None, true));
    assert_eq!(a.frames.len(), 3);
    let f1 = &a.frames[1];
    assert_eq!((f1.x, f1.y, f1.raster.width(), f1.raster.height()), (1, 1, 2, 2));
    assert_eq!((f1.dispose, f1.blend), (Dispose::Background, Blend::Over));
    assert_eq!(a.frames[0].delay, Delay { num: 1, den: 10 });
    assert_eq!(f1.delay, Delay { num: 7, den: 0 }); // kept as stored: 7/100 s
    assert_eq!(a.frames[2].delay, Delay { num: 65535, den: 65535 });
    assert_eq!((a.frames[2].dispose, a.frames[2].blend), (Dispose::Previous, Blend::Source));
    assert_eq!(f1.raster.format(), PixelFormat::RGBA8);
    let c = canvases(a);
    assert_eq!(px(&c[0], 0, 0), RED);
    assert_eq!(px(&c[1], 1, 1), [127, 128, 0, 255]); // half green over red
    assert_eq!(px(&c[2], 1, 1), [0, 0, 0, 0]); // cleared to the transparent background
    assert_eq!(px(&c[2], 3, 0), BLUE);
    assert_eq!(px(&c[2], 0, 0), RED);
    // the single-image read gives the default image, as before
    let s = png::decode(&f, &Default::default()).unwrap();
    assert_eq!(s.raster, a.frames[0].raster);
    assert_eq!(messages(&s.warnings), ["animated PNG: only the default image was read"]);
    let o = imaging::decode(&f, &OpenOptions::default()).unwrap();
    assert_eq!(o.raster, s.raster);
    let oa = imaging::decode_animated(&f, &OpenOptions::default()).unwrap();
    assert_eq!((oa.format, oa.animation.frames.len()), (Format::Png, 3));
}

#[test]
fn a_default_image_outside_the_animation_is_the_still() {
    let f = file(&[
        (b"IHDR", ihdr(2, 1, 8, 6)),
        (b"acTL", actl(1, 0)),
        (b"IDAT", rgba_data(2, &[BLUE, BLUE])),
        (b"fcTL", fctl(0, (1, 1, 1, 0), (1, 1), (2, 1))),
        (b"fdAT", fdat(1, &rgba_data(1, &[RED]))),
        (b"IEND", Vec::new()),
    ]);
    let d = png::decode_animated(&f, &strict()).unwrap();
    let a = &d.animation;
    assert_eq!(a.still.as_ref().map(|s| px(s, 0, 0)), Some(BLUE));
    assert_eq!(a.frames.len(), 1);
    // Previous on the first frame of the animation is read as Background
    assert_eq!((a.frames[0].x, a.frames[0].dispose), (1, Dispose::Background));
    assert_eq!(png::decode(&f, &Default::default()).unwrap().raster, *a.still.as_ref().unwrap());
    // a still image and no frames: the image, as one frame
    let f = file(&[
        (b"IHDR", ihdr(2, 1, 8, 6)),
        (b"acTL", actl(1, 0)),
        (b"IDAT", rgba_data(2, &[BLUE, BLUE])),
        (b"IEND", Vec::new()),
    ]);
    let d = png::decode_animated(&f, &Default::default()).unwrap();
    assert_eq!((d.animation.frames.len(), d.animation.plays), (1, 1));
    assert_eq!(
        messages(&d.warnings),
        [
            "acTL says the animation has 1 frames, but the file has 0",
            "the animated PNG has no frames; its image is read as one"
        ]
    );
    assert!(png::decode_animated(&f, &strict()).is_err());
    // a plain PNG gives its image as one frame, played once
    let plain = png::encode(&Raster::new(3, 2, PixelFormat::RGB8).unwrap(), &Default::default()).unwrap();
    let d = png::decode_animated(&plain, &strict()).unwrap();
    assert!(!d.header.animated);
    assert_eq!((d.animation.frames.len(), d.animation.plays, d.animation.width), (1, 1, 3));
}

/// [`three`] with chunk `i` (0 is IHDR) replaced.
fn three_with(i: usize, name: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
    let f0 = rgba_data(4, &[RED; 16]);
    let f1 = rgba_data(2, &[HALF; 4]);
    let f2 = rgba_data(1, &[BLUE]);
    let mut c: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"IHDR", ihdr(4, 4, 8, 6)),
        (b"acTL", actl(3, 2)),
        (b"fcTL", fctl(0, (4, 4, 0, 0), (1, 10), (0, 0))),
        (b"IDAT", f0),
        (b"fcTL", fctl(1, (2, 2, 1, 1), (7, 0), (1, 1))),
        (b"fdAT", fdat(2, &f1)),
        (b"fcTL", fctl(3, (1, 1, 3, 0), (65535, 65535), (2, 0))),
        (b"fdAT", fdat(4, &f2)),
        (b"IEND", Vec::new()),
    ];
    c[i] = (name, data);
    file(&c)
}

#[test]
fn problems_in_the_animation_chunks_are_soft() {
    let cases: Vec<(Vec<u8>, &str, usize)> = vec![
        (three_with(5, b"fdAT", fdat(9, &rgba_data(2, &[HALF; 4]))), "APNG sequence number 9 where 2 was expected", 3),
        (three_with(1, b"acTL", actl(5, 2)), "acTL says the animation has 5 frames, but the file has 3", 3),
        (
            three_with(2, b"fcTL", fctl(0, (3, 4, 0, 0), (1, 10), (0, 0))),
            "the first fcTL chunk does not match the image's size (the image's is used)",
            3,
        ),
        (
            three_with(4, b"fcTL", fctl(1, (2, 2, 1, 1), (7, 0), (3, 1))),
            "fcTL has an unknown dispose op 3 (read as none)",
            3,
        ),
        (
            three_with(6, b"fcTL", fctl(3, (1, 1, 3, 0), (1, 1), (0, 4))),
            "fcTL has an unknown blend op 4 (read as source)",
            3,
        ),
        (
            file(&[
                (b"IHDR", ihdr(1, 1, 8, 6)),
                (b"acTL", actl(1, 0)),
                (b"IDAT", rgba_data(1, &[RED])),
                (b"fdAT", fdat(0, &rgba_data(1, &[BLUE]))),
                (b"fcTL", fctl(0, (1, 1, 0, 0), (1, 1), (0, 0))),
                (b"fdAT", fdat(1, &rgba_data(1, &[BLUE]))),
                (b"IEND", Vec::new()),
            ]),
            "fdAT chunk without a frame control chunk before it (ignored)",
            1,
        ),
    ];
    for (f, msg, n) in cases {
        let d = png::decode_animated(&f, &Default::default()).unwrap();
        assert!(messages(&d.warnings).iter().any(|m| m == msg), "{msg}: {:?}", d.warnings);
        assert_eq!(d.animation.frames.len(), n, "{msg}");
        let e = png::decode_animated(&f, &strict()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Format);
    }
    // acTL with no frames: a still image
    let f = three_with(1, b"acTL", actl(0, 0));
    let d = png::decode_animated(&f, &Default::default()).unwrap();
    assert!(!d.header.animated);
    assert_eq!(d.animation.frames.len(), 1);
    assert_eq!(messages(&d.warnings), ["acTL says the animation has no frames (read as a still image)"]);
}

#[test]
fn frames_reaching_past_the_canvas_are_cut() {
    // frame 1 is 2 x 2 at (3, 3): one pixel fits; frame 2 is wholly outside
    let f = file(&[
        (b"IHDR", ihdr(4, 4, 8, 6)),
        (b"acTL", actl(3, 0)),
        (b"fcTL", fctl(0, (4, 4, 0, 0), (1, 10), (0, 0))),
        (b"IDAT", rgba_data(4, &[RED; 16])),
        (b"fcTL", fctl(1, (2, 2, 3, 3), (1, 10), (0, 0))),
        (b"fdAT", fdat(2, &rgba_data(2, &[BLUE; 4]))),
        (b"fcTL", fctl(3, (1, 1, 9, 9), (1, 10), (0, 0))),
        (b"fdAT", fdat(4, &rgba_data(1, &[BLUE]))),
        (b"IEND", Vec::new()),
    ]);
    let d = png::decode_animated(&f, &Default::default()).unwrap();
    let a = &d.animation;
    assert_eq!(a.frames.len(), 2); // the frame wholly outside is left out
    assert_eq!((a.frames[1].raster.width(), a.frames[1].raster.height()), (1, 1));
    assert_eq!(messages(&d.warnings), ["APNG frame reaches past the canvas; cut to fit"; 2]);
    a.validate().unwrap();
    assert!(png::decode_animated(&f, &strict()).is_err());
}

#[test]
fn damage_after_the_default_image_ends_the_animation() {
    // bad compressed data in frame 1
    let f = three_with(5, b"fdAT", fdat(2, &[0x78, 0x9c, 0xff, 0xff, 0xff]));
    let d = png::decode_animated(&f, &strict()).unwrap();
    assert_eq!(d.animation.frames.len(), 1);
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.starts_with("APNG frame 1: bad image data"), "{:?}", d.warnings);
    assert!(d.warnings[0].message.ends_with("; the animation ends there"));
    // a frame whose data ends early: left out, or kept with its missing rows zero when partial images are allowed
    let short = rgba_data(2, &[HALF; 2]);
    let f = three_with(5, b"fdAT", fdat(2, &short));
    let d = png::decode_animated(&f, &Default::default()).unwrap();
    assert_eq!(d.animation.frames.len(), 1);
    assert!(messages(&d.warnings).contains(&"APNG frame 1 ends early; the animation ends there".to_string()));
    let o = png::DecodeOptions { allow_partial: true, ..Default::default() };
    let d = png::decode_animated(&f, &o).unwrap();
    assert_eq!(d.animation.frames.len(), 3);
    assert_eq!(px(&d.animation.frames[1].raster, 0, 1), CLEAR);
    assert!(messages(&d.warnings).contains(&"APNG frame 1 ends early; the missing rows are zero".to_string()));
    // an fcTL of the wrong length, and a frame without pixels
    let d = png::decode_animated(&three_with(4, b"fcTL", vec![0; 25]), &strict()).unwrap();
    assert_eq!(d.animation.frames.len(), 1);
    let d = png::decode_animated(&three_with(4, b"fcTL", fctl(1, (0, 2, 1, 1), (1, 1), (0, 0))), &strict()).unwrap();
    assert_eq!(
        (d.animation.frames.len(), messages(&d.warnings)[0].as_str()),
        (1, "APNG frame has no pixels; the animation ends there")
    );
    // damage to the default image is an error, as for decode
    let f = three_with(3, b"IDAT", vec![0x78, 0x9c, 0xff]);
    assert!(png::decode_animated(&f, &Default::default()).is_err());
}

#[test]
fn limits_bound_the_frames() {
    let f = three();
    let o = png::DecodeOptions { limits: Limits { max_frames: 2, ..Default::default() }, ..Default::default() };
    assert_eq!(png::decode_animated(&f, &o).unwrap_err().kind, ErrorKind::Limit);
    let o =
        png::DecodeOptions { limits: Limits { max_animation_bytes: 70, ..Default::default() }, ..Default::default() };
    assert_eq!(png::decode_animated(&f, &o).unwrap_err().kind, ErrorKind::Limit);
    let o =
        png::DecodeOptions { limits: Limits { max_animation_bytes: 84, ..Default::default() }, ..Default::default() };
    assert_eq!(png::decode_animated(&f, &o).unwrap().animation.frames.len(), 3);
    // a frame larger than the limits allow is refused before it is allocated
    let f = three_with(4, b"fcTL", fctl(1, (100_000, 100_000, 0, 0), (1, 1), (0, 0)));
    assert_eq!(png::decode_animated(&f, &Default::default()).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn palette_and_colour_key_frames() {
    // an indexed animation with a transparent entry: frames stay indexed with the shared palette
    let plte = [255, 0, 0, 0, 0, 255].to_vec();
    let idx = |w: u32, v: &[u8]| {
        let mut raw = Vec::new();
        for r in v.chunks(w as usize) {
            raw.push(0);
            raw.extend_from_slice(r);
        }
        compress::deflate(&raw, compress::Format::Zlib, 6).unwrap()
    };
    let f = file(&[
        (b"IHDR", ihdr(2, 2, 8, 3)),
        (b"acTL", actl(2, 0)),
        (b"PLTE", plte),
        (b"tRNS", vec![0]),
        (b"fcTL", fctl(0, (2, 2, 0, 0), (1, 1), (0, 0))),
        (b"IDAT", idx(2, &[1, 1, 1, 1])),
        (b"fcTL", fctl(1, (1, 2, 1, 0), (1, 1), (0, 1))),
        (b"fdAT", fdat(2, &idx(1, &[0, 1]))),
        (b"IEND", Vec::new()),
    ]);
    let a = png::decode_animated(&f, &strict()).unwrap().animation;
    assert_eq!(a.frames[1].raster.format(), INDEXED);
    assert_eq!(a.frames[1].raster.palette(), [[255, 0, 0, 0], [0, 0, 255, 255]]);
    let c = canvases(&a);
    assert_eq!((px(&c[1], 1, 0), px(&c[1], 1, 1)), (BLUE, BLUE)); // the clear index drawn over leaves blue
    let o = png::DecodeOptions { expand_palette: true, ..strict() };
    let e = png::decode_animated(&f, &o).unwrap().animation;
    assert_eq!(e.frames[1].raster.format(), PixelFormat::RGBA8);
    assert_eq!(canvases(&e), c);
    // 16-bit grey with a colour key: grey + alpha at 16 bits
    let g = |v: &[u16]| {
        let mut raw = vec![0u8];
        for &s in v {
            raw.extend_from_slice(&s.to_be_bytes());
        }
        compress::deflate(&raw, compress::Format::Zlib, 6).unwrap()
    };
    let f = file(&[
        (b"IHDR", ihdr(2, 1, 16, 0)),
        (b"acTL", actl(1, 0)),
        (b"tRNS", vec![0x12, 0x34]),
        (b"IDAT", g(&[1000, 0x1234])),
        (b"fcTL", fctl(0, (2, 1, 0, 0), (1, 1), (0, 0))),
        (b"fdAT", fdat(1, &g(&[0x1234, 60000]))),
        (b"IEND", Vec::new()),
    ]);
    let d = png::decode_animated(&f, &Default::default()).unwrap();
    let a = &d.animation;
    assert!(a.still.is_some());
    assert_eq!(a.frames[0].raster.format(), PixelFormat::new(Mode::GreyAlpha, Depth::U16));
    assert_eq!(a.frames[0].raster.get_pixel(0, 0).unwrap()[3], 0.0);
}

// ---- writing ----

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
            if s.is_multiple_of(3) {
                c[3] = 1.0;
            }
            r.set_pixel(x, y, c);
        }
    }
    r
}

fn indexed(w: u32, h: u32, pal: &[[u8; 4]], seed: u32) -> Raster {
    let idx: Vec<u8> = (0..w * h).map(|i| ((i.wrapping_mul(7) ^ seed) % pal.len() as u32) as u8).collect();
    let mut r = Raster::from_bytes(w, h, INDEXED, &idx).unwrap();
    r.set_palette(pal.to_vec()).unwrap();
    r
}

/// Composed canvases as bytes, with clear pixels all zero.
fn pictures(a: &AnimatedRaster, fmt: PixelFormat) -> Vec<Vec<u8>> {
    let o = ComposeOptions { format: fmt, ..Default::default() };
    a.canvases(&o)
        .unwrap()
        .map(|c| {
            let mut b = c.unwrap().to_bytes();
            let n = if fmt == PixelFormat::RGBA8 { 4 } else { 8 };
            for p in b.chunks_mut(n) {
                if p[n - 2..].iter().all(|&v| v == 0) {
                    p.fill(0);
                }
            }
            b
        })
        .collect()
}

fn round_trip(a: &AnimatedRaster, o: &png::EncodeOptions) -> (AnimatedRaster, png::PngHeader) {
    let f = png::encode_animated(a, o).unwrap();
    let d = png::decode_animated(&f, &strict()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    (d.animation, d.header)
}

fn sample(frames: Vec<(Raster, u32, u32, Dispose, Blend)>, w: u32, h: u32) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(w, h);
    a.plays = 3;
    for (i, (r, x, y, dispose, blend)) in frames.into_iter().enumerate() {
        a.frames.push(AnimFrame { x, y, dispose, blend, ..AnimFrame::new(r, Delay { num: i as u32 + 1, den: 25 }) });
    }
    a
}

#[test]
fn every_kind_of_frame_round_trips() {
    let ops = [
        (Dispose::None, Blend::Source),
        (Dispose::Background, Blend::Over),
        (Dispose::Previous, Blend::Over),
        (Dispose::None, Blend::Over),
        (Dispose::Previous, Blend::Source),
    ];
    let pal_a = [[255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 0, 0]];
    let pal_b = [[0, 0, 255, 255], [255, 0, 0, 255], [9, 9, 9, 9]];
    let many: Vec<[u8; 4]> = (0..200u32).map(|i| [i as u8, 7, 255 - i as u8, 255]).collect();
    let many2: Vec<[u8; 4]> = (0..200u32).map(|i| [3, i as u8, 9, 255]).collect();
    let sets: Vec<(&str, Vec<Raster>, Option<Mode>)> = vec![
        (
            "rgba",
            vec![
                noise(12, 9, PixelFormat::RGBA8, 1),
                noise(5, 4, PixelFormat::RGBA8, 2),
                noise(7, 3, PixelFormat::RGBA8, 3),
            ],
            Some(Mode::Rgba),
        ),
        ("rgb", vec![noise(12, 9, PixelFormat::RGB8, 1), noise(5, 4, PixelFormat::RGB8, 2)], Some(Mode::Rgb)),
        ("grey16", vec![noise(12, 9, PixelFormat::GREY16, 4), noise(3, 3, PixelFormat::GREY16, 5)], Some(Mode::Grey)),
        (
            "mixed",
            vec![
                noise(12, 9, PixelFormat::GREY8, 6),
                noise(4, 4, PixelFormat::new(Mode::Rgb, Depth::U16), 7),
                indexed(3, 3, &pal_a, 1),
            ],
            Some(Mode::Indexed),
        ),
        (
            "palettes",
            vec![indexed(12, 9, &pal_a, 2), indexed(5, 5, &pal_b, 3), indexed(4, 2, &pal_a, 4)],
            Some(Mode::Indexed),
        ),
        ("too many colours", vec![indexed(12, 9, &many, 5), indexed(10, 9, &many2, 6)], Some(Mode::Rgb)),
        (
            "linear",
            vec![
                noise(12, 9, PixelFormat::RGBA16.with_space(imaging::ColorSpace::Linear), 8),
                noise(2, 2, PixelFormat::RGBA16.with_space(imaging::ColorSpace::Linear), 9),
            ],
            None,
        ),
    ];
    for (name, rasters, mode) in sets {
        for shift in 0..ops.len() {
            let n = rasters.len();
            let frames: Vec<_> = rasters
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let (d, b) = ops[(i + shift) % ops.len()];
                    let (x, y) = if i == 0 {
                        (0, 0)
                    } else {
                        ((i as u32 * 3) % (13 - r.width()), (i as u32) % (10 - r.height()))
                    };
                    (r.clone(), x, y, d, b)
                })
                .collect();
            let a = sample(frames, 12, 9);
            for (reduce, frame_layout) in [true, false].into_iter().flat_map(|r| [(r, AS_GIVEN), (r, OPTIMIZED)]) {
                let o = png::EncodeOptions { reduce, frame_layout, ..Default::default() };
                let (b, h) = round_trip(&a, &o);
                assert_eq!(b.frames.len(), n, "{name}");
                assert_eq!(b.plays, 3);
                for (p, q) in a.frames.iter().zip(&b.frames) {
                    assert_eq!(p.delay, q.delay, "{name}");
                    if frame_layout == AS_GIVEN {
                        assert_eq!((p.x, p.y, p.blend), (q.x, q.y, q.blend), "{name}");
                    }
                }
                let wide = name == "grey16" || name == "mixed" || name == "linear";
                let fmt = if wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
                assert_eq!(pictures(&b, fmt), pictures(&a, fmt), "{name} reduce {reduce} shift {shift}");
                if name == "linear" {
                    assert_eq!(b.frames[0].raster.format().space, imaging::ColorSpace::Linear);
                }
                if let (true, Some(m), AS_GIVEN) = (reduce, mode, frame_layout) {
                    let want = match m {
                        Mode::Indexed => png::ColorType::Indexed,
                        Mode::Rgb => png::ColorType::Rgb,
                        Mode::Grey => png::ColorType::Grey,
                        _ => png::ColorType::Rgba,
                    };
                    assert_eq!(h.color_type, want, "{name}");
                }
            }
        }
    }
}

#[test]
fn one_palette_shared_as_it_is() {
    let pal = [[1, 2, 3, 255], [4, 5, 6, 255], [7, 8, 9, 255]];
    let a = sample(
        vec![
            (indexed(6, 6, &pal, 1), 0, 0, Dispose::None, Blend::Source),
            (indexed(2, 2, &pal, 2), 1, 1, Dispose::None, Blend::Source),
        ],
        6,
        6,
    );
    let o = png::EncodeOptions { reduce: false, ..Default::default() };
    let (b, h) = round_trip(&a, &o);
    assert_eq!((h.color_type, h.bit_depth), (png::ColorType::Indexed, 2));
    assert_eq!(b.frames[1].raster, a.frames[1].raster); // the same indices and palette
}

#[test]
fn delays_are_fractions_of_16_bits() {
    // the nearest fraction with parts of at most 65 535 (ties to the smaller denominator), by trying them all
    let brute = |d: Delay| -> Delay {
        let (n, q) = (d.num as u128, d.denominator() as u128);
        let mut best = (0u128, 1u128);
        for b in 1..=65535u128 {
            let a = ((2 * n * b + q) / (2 * q)).min(65535);
            // nearer: |n b - a q| * best.1 < |n best.1 - best.0 q| * b
            if (n * b).abs_diff(a * q) * best.1 < (n * best.1).abs_diff(best.0 * q) * b {
                best = (a, b);
            }
        }
        Delay { num: best.0 as u32, den: best.1 as u32 }
    };
    let cases = [
        (Delay { num: 1, den: 30 }, Delay { num: 1, den: 30 }),
        (Delay { num: 7, den: 0 }, Delay { num: 7, den: 0 }),
        (Delay { num: 70_000, den: 1000 }, Delay { num: 70, den: 1 }),
        (Delay { num: 1, den: 100_000 }, brute(Delay { num: 1, den: 100_000 })),
        (Delay { num: 100_000, den: 1 }, Delay { num: 65535, den: 1 }),
        (Delay { num: 333_333, den: 1_000_000 }, brute(Delay { num: 333_333, den: 1_000_000 })),
        (Delay { num: 100_001, den: 0 }, brute(Delay { num: 100_001, den: 0 })),
        (Delay { num: 1_234_567, den: 9_876_543 }, brute(Delay { num: 1_234_567, den: 9_876_543 })),
        (Delay { num: 0, den: 70_000 }, Delay { num: 0, den: 1 }),
    ];
    assert_eq!(cases[3].1, Delay { num: 1, den: 65535 });
    assert_eq!(cases[5].1, Delay { num: 1, den: 3 });
    let mut a = AnimatedRaster::new(1, 1);
    for (d, _) in cases {
        a.frames.push(AnimFrame::new(solid(1, 1, PixelFormat::RGB8, [1.0; 4]), d));
    }
    let (b, _) = round_trip(&a, &Default::default());
    for (f, (d, want)) in b.frames.iter().zip(cases) {
        assert_eq!(f.delay, want, "{d:?}");
    }
}

#[test]
fn the_default_image() {
    let mut a = sample(
        vec![
            (solid(3, 2, PixelFormat::RGB8, [1.0, 0.0, 0.0, 1.0]), 1, 1, Dispose::Previous, Blend::Over),
            (solid(2, 2, PixelFormat::RGB8, [0.0, 0.0, 1.0, 1.0]), 0, 0, Dispose::None, Blend::Source),
        ],
        4,
        3,
    );
    // frame 0 does not cover the canvas: widened from its canvas, Previous written as Background
    let (b, _) = round_trip(&a, &Default::default());
    assert!(b.still.is_none());
    assert_eq!((b.frames[0].x, b.frames[0].raster.width(), b.frames[0].dispose), (0, 4, Dispose::Background));
    assert_eq!(pictures(&b, PixelFormat::RGBA8), pictures(&a, PixelFormat::RGBA8));
    // a still image
    a.still = Some(solid(4, 3, PixelFormat::GREY8, [0.5; 4]));
    let (b, h) = round_trip(&a, &Default::default());
    assert_eq!(b.still.as_ref().map(|s| s.get_pixel(0, 0)), Some(a.still.as_ref().unwrap().get_pixel(0, 0)));
    assert_eq!(b.frames.len(), 2);
    assert_eq!((b.frames[0].x, b.frames[0].raster.width()), (1, 3)); // kept as it is
    assert_eq!(pictures(&b, PixelFormat::RGBA8), pictures(&a, PixelFormat::RGBA8));
    assert_eq!(h.color_type, png::ColorType::Indexed); // three colours in all
    let file = png::encode_animated(&a, &Default::default()).unwrap();
    let s = png::decode(&file, &Default::default()).unwrap().raster;
    assert_eq!(s.get_pixel(2, 2), a.still.as_ref().unwrap().get_pixel(2, 2));
    // the first frame instead
    let o = png::EncodeOptions { default_image: png::DefaultImage::FirstFrame, ..Default::default() };
    let (b, _) = round_trip(&a, &o);
    assert!(b.still.is_none());
    assert_eq!(b.frames.len(), 2);
    // a still image of another size is refused
    a.still = Some(solid(5, 3, PixelFormat::GREY8, [0.5; 4]));
    let e = png::encode_animated(&a, &Default::default()).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Invalid, "the still image must be the canvas's size (4 x 3)"));
    // one frame is still an animation
    let one = AnimatedRaster::still_image(solid(2, 2, PixelFormat::RGB8, [0.2; 4]), ImageMeta::default());
    let f = png::encode_animated(&one, &Default::default()).unwrap();
    assert!(png::probe(&f).unwrap().animated);
    assert_eq!(png::decode_animated(&f, &strict()).unwrap().animation.plays, 1);
}

#[test]
fn options_compression_and_metadata() {
    let a = sample(
        vec![
            (noise(40, 30, PixelFormat::RGBA8, 1), 0, 0, Dispose::None, Blend::Source),
            (noise(9, 7, PixelFormat::RGBA8, 2), 5, 6, Dispose::Background, Blend::Over),
            (noise(30, 2, PixelFormat::RGBA8, 3), 3, 20, Dispose::Previous, Blend::Over),
        ],
        40,
        30,
    );
    let want = pictures(&a, PixelFormat::RGBA8);
    let mut sizes = Vec::new();
    for o in [
        png::EncodeOptions::default(),
        png::EncodeOptions { compression: png::Compression::Small, ..Default::default() },
        png::EncodeOptions { compression: png::Compression::Fast, filter: png::Filter::Paeth, ..Default::default() },
        png::EncodeOptions { interlace: true, idat_size: 37, ..Default::default() },
        png::EncodeOptions { depth: png::OutputDepth::Sixteen, ..Default::default() },
    ] {
        let f = png::encode_animated(&a, &o).unwrap();
        sizes.push(f.len());
        let d = png::decode_animated(&f, &strict()).unwrap();
        assert_eq!(pictures(&d.animation, PixelFormat::RGBA8), want, "{o:?}");
    }
    assert!(sizes[1] <= sizes[0], "{sizes:?}");
    // the same file every time
    assert_eq!(png::encode_animated(&a, &Default::default()).unwrap().len(), sizes[0]);
    // metadata; a palette index background follows the merged palette
    let mut m = sample(
        vec![
            (indexed(4, 4, &[[1, 1, 1, 255], [2, 2, 2, 255]], 1), 0, 0, Dispose::None, Blend::Source),
            (indexed(2, 2, &[[9, 9, 9, 255], [1, 1, 1, 255]], 2), 0, 0, Dispose::None, Blend::Source),
        ],
        4,
        4,
    );
    m.meta.text.push(TextEntry::new("Title", "spinning kiln"));
    m.meta.background = Some(Background::Index(1));
    let f = png::encode_animated(&m, &png::EncodeOptions { reduce: false, ..Default::default() }).unwrap();
    let d = png::decode_animated(&f, &strict()).unwrap();
    assert_eq!(d.animation.meta.text_value("Title"), Some("spinning kiln"));
    let pal = d.animation.frames[0].raster.palette().to_vec();
    match d.animation.meta.background {
        Some(Background::Index(i)) => assert_eq!(pal[i as usize], [2, 2, 2, 255]),
        other => panic!("{other:?}"),
    }
    // bad options
    let bad = png::EncodeOptions { idat_size: 0, ..Default::default() };
    assert_eq!(png::encode_animated(&a, &bad).unwrap_err().kind, ErrorKind::Invalid);
    assert!(png::encode_animated(&AnimatedRaster::new(2, 2), &Default::default()).is_err());
}

#[test]
fn through_the_one_way_in_and_out() {
    let a = sample(
        vec![
            (noise(8, 8, PixelFormat::RGBA8, 1), 0, 0, Dispose::None, Blend::Source),
            (noise(3, 3, PixelFormat::RGBA8, 2), 2, 2, Dispose::Background, Blend::Over),
        ],
        8,
        8,
    );
    let f = imaging::encode_animated(&a, &EncodeOptions::for_format(Format::Png).unwrap()).unwrap();
    let d = imaging::decode_animated(&f, &OpenOptions { strict: true, ..Default::default() }).unwrap();
    assert_eq!(d.format, Format::Png);
    assert_eq!(pictures(&d.animation, PixelFormat::RGBA8), pictures(&a, PixelFormat::RGBA8));
    let first = imaging::decode(&f, &OpenOptions::default()).unwrap();
    assert_eq!(first.raster, d.animation.frames[0].raster);
}

#[test]
fn damaged_files_never_panic() {
    let a = sample(
        vec![
            (noise(9, 7, PixelFormat::RGBA8, 1), 0, 0, Dispose::None, Blend::Source),
            (indexed(3, 3, &[[1, 2, 3, 255], [9, 9, 9, 0]], 2), 2, 2, Dispose::Previous, Blend::Over),
            (noise(4, 2, PixelFormat::RGBA8, 3), 1, 4, Dispose::Background, Blend::Over),
        ],
        9,
        7,
    );
    for f in [three(), png::encode_animated(&a, &png::EncodeOptions { interlace: true, ..Default::default() }).unwrap()]
    {
        let check = |b: &[u8]| {
            for o in [png::DecodeOptions::default(), png::DecodeOptions { allow_partial: true, ..strict() }] {
                if let Ok(d) = png::decode_animated(b, &o) {
                    d.animation.validate().unwrap();
                    for c in d.animation.canvases(&ComposeOptions::default()).unwrap() {
                        c.unwrap();
                    }
                }
            }
        };
        for n in 0..f.len() {
            check(&f[..n]);
        }
        let mut s = 12345u32;
        for _ in 0..2000 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            let mut b = f.clone();
            let at = (s >> 8) as usize % b.len();
            b[at] ^= 1 << (s % 8);
            check(&b);
        }
    }
}
