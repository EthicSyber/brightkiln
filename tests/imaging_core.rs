//! Raster core: formats, tiles, rect access, conversions and the PNM family.
#![allow(clippy::needless_range_loop)]

use brightkiln::imaging::{pnm, ColorSpace, ConvertOptions, Depth, ErrorKind, Limits, Mode, PixelFormat, Raster, TILE};
use brightkiln::Rect;
use proptest::prelude::*;

const MODES: [Mode; 4] = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba];
const DEPTHS: [Depth; 3] = [Depth::U8, Depth::U16, Depth::F32];

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

fn all_formats() -> Vec<PixelFormat> {
    let mut v = Vec::new();
    for m in MODES {
        for d in DEPTHS {
            for s in [ColorSpace::Srgb, ColorSpace::Linear] {
                v.push(PixelFormat { mode: m, depth: d, space: s });
            }
        }
    }
    v
}

/// Random pixel bytes that are valid for the format (floats kept finite and in 0..1).
fn pixel_bytes(fmt: PixelFormat, n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let samples = n * fmt.mode.channels();
    let mut out = Vec::with_capacity(samples * fmt.depth.bytes());
    for _ in 0..samples {
        match fmt.depth {
            Depth::U8 => out.push(next() as u8),
            Depth::U16 => out.extend_from_slice(&(next() as u16).to_ne_bytes()),
            Depth::F32 => out.extend_from_slice(&((next() % 1_000_001) as f32 / 1e6).to_ne_bytes()),
        }
    }
    out
}

#[test]
fn new_rasters_are_zero_and_tiled() {
    let r = Raster::new(600, 300, PixelFormat::RGBA16).unwrap();
    assert_eq!(r.tile_count(), 3 * 2);
    assert_eq!(r.byte_size(), 600 * 300 * 8);
    assert!(r.to_bytes().iter().all(|&b| b == 0));
    assert_eq!(r.get_pixel(599, 299), Some([0.0; 4]));
    assert_eq!(r.get_pixel(600, 0), None);
    let e = Raster::new(1 << 15, 1 << 14, PixelFormat::GREY8).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let e = Raster::new(1, 1, PixelFormat::new(Mode::Indexed, Depth::U16)).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Invalid, "indexed pixels use 8-bit depth"));
    let empty = Raster::new(0, 5, PixelFormat::RGB8).unwrap();
    assert_eq!((empty.tile_count(), empty.to_bytes().len()), (0, 0));
    assert_eq!(TILE, 256);
}

fn check_bytes_roundtrip(fi: usize, w: u32, h: u32, seed: u64) {
    let fmt = all_formats()[fi];
    let data = pixel_bytes(fmt, (w * h) as usize, seed);
    let r = Raster::from_bytes(w, h, fmt, &data).unwrap();
    assert_eq!(r.to_bytes(), data);
    assert_eq!(Raster::from_bytes(w, h, fmt, &data).unwrap(), r);
}

fn check_rects(fi: usize, w: u32, h: u32, rx: (u32, u32), ry: (u32, u32), seed: u64) {
    let fmt = all_formats()[fi];
    let bpp = fmt.bytes_per_pixel();
    let data = pixel_bytes(fmt, (w * h) as usize, seed);
    let mut r = Raster::from_bytes(w, h, fmt, &data).unwrap();
    let (x0, x1) = (rx.0 % (w + 1), rx.1 % (w + 1));
    let (y0, y1) = (ry.0 % (h + 1), ry.1 % (h + 1));
    let (x0, x1, y0, y1) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
    let rc = rect(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32);
    // read with padding in the stride
    let stride = (x1 - x0) as usize * bpp + 3;
    let mut out = vec![0xAB; stride * (y1 - y0) as usize];
    r.read_rect(rc, fmt, &mut out, stride).unwrap();
    for y in y0..y1 {
        let want = &data[(y * w + x0) as usize * bpp..(y * w + x1) as usize * bpp];
        let got = &out[(y - y0) as usize * stride..(y - y0) as usize * stride + want.len()];
        assert_eq!(got, want);
    }
    // write fresh pixels into the same rectangle
    let fresh = pixel_bytes(fmt, ((x1 - x0) * (y1 - y0)) as usize, seed ^ 0x55);
    let before = r.clone();
    r.write_rect(rc, fmt, &fresh, (x1 - x0) as usize * bpp).unwrap();
    let mut want = data.clone();
    for y in y0..y1 {
        let row = (x1 - x0) as usize * bpp;
        let d0 = (y * w + x0) as usize * bpp;
        want[d0..d0 + row].copy_from_slice(&fresh[(y - y0) as usize * row..(y - y0 + 1) as usize * row]);
    }
    assert_eq!(r.to_bytes(), want);
    assert_eq!(before.to_bytes(), data, "the clone keeps its pixels");
    // tiles outside the rectangle are still shared
    let mut touched = 0;
    for ty in 0..h.div_ceil(TILE) {
        for tx in 0..w.div_ceil(TILE) {
            let (tx0, ty0) = (tx * TILE, ty * TILE);
            let (tx1, ty1) = ((tx0 + TILE).min(w), (ty0 + TILE).min(h));
            if x0 < x1 && y0 < y1 && x0 < tx1 && tx0 < x1 && y0 < ty1 && ty0 < y1 {
                touched += 1;
            }
        }
    }
    assert_eq!(r.shared_tiles(&before), r.tile_count() - touched);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn bytes_roundtrip(fi in 0usize..24, w in 0u32..600, h in 0u32..4, seed in any::<u64>()) {
        check_bytes_roundtrip(fi, w, h, seed);
    }

    #[test]
    fn rects_read_and_write(fi in 0usize..24, w in 1u32..560, h in 1u32..300, rx in any::<(u32, u32)>(),
                            ry in any::<(u32, u32)>(), seed in any::<u64>()) {
        check_rects(fi, w, h, rx, ry, seed);
    }

    #[test]
    fn widening_and_back_is_lossless(fi in 0usize..24, w in 1u32..40, seed in any::<u64>()) {
        check_widening(fi, w, seed);
    }

    #[test]
    fn pnm_roundtrip(fi in 0usize..24, w in 1u32..300, h in 1u32..4, seed in any::<u64>()) {
        check_pnm(fi, w, h, seed);
    }

    #[test]
    fn pnm_decode_never_panics(data in proptest::collection::vec(any::<u8>(), 0..200), cut in any::<usize>(),
                               flip in any::<(usize, u8)>()) {
        check_hostile_pnm(&data, cut, flip);
    }
}

/// Adding channels, bits or alpha and coming back gives the original bytes.
fn check_widening(fi: usize, w: u32, seed: u64) {
    let fmt = all_formats()[fi];
    if fmt.depth == Depth::F32 {
        return;
    }
    let data = pixel_bytes(fmt, w as usize, seed);
    let r = Raster::from_bytes(w, 1, fmt, &data).unwrap();
    let o = ConvertOptions::default();
    let wider = [
        PixelFormat { depth: Depth::U16, ..fmt },
        PixelFormat { depth: Depth::F32, ..fmt },
        PixelFormat { mode: Mode::Rgba, ..fmt },
        PixelFormat { mode: Mode::Rgba, depth: Depth::F32, ..fmt },
        PixelFormat { depth: Depth::F32, space: other(fmt.space), ..fmt },
    ];
    for wf in wider {
        if fmt.depth == Depth::U16 && wf.depth == Depth::U8 {
            continue;
        }
        let back = r.convert(wf, &o).unwrap().convert(fmt, &o).unwrap();
        assert_eq!(back.to_bytes(), data, "{fmt:?} via {wf:?}");
    }
}

fn other(s: ColorSpace) -> ColorSpace {
    match s {
        ColorSpace::Srgb => ColorSpace::Linear,
        ColorSpace::Linear => ColorSpace::Srgb,
    }
}

fn check_pnm(fi: usize, w: u32, h: u32, seed: u64) {
    let fmt = all_formats()[fi];
    let r = Raster::from_bytes(w, h, fmt, &pixel_bytes(fmt, (w * h) as usize, seed)).unwrap();
    let bytes = pnm::encode(&r).unwrap();
    let back = pnm::decode(&bytes, &Limits::default()).unwrap();
    let depth = if fmt.depth == Depth::U8 { Depth::U8 } else { Depth::U16 };
    let want = r.convert(PixelFormat::new(fmt.mode, depth), &ConvertOptions::default()).unwrap();
    assert_eq!(back, want);
    let pfm = pnm::decode(&pnm::encode_pfm(&r).unwrap(), &Limits::default()).unwrap();
    let mode = if fmt.mode.has_color() { Mode::Rgb } else { Mode::Grey };
    assert_eq!(pfm, r.convert(PixelFormat::new(mode, Depth::F32), &ConvertOptions::default()).unwrap());
}

fn check_hostile_pnm(data: &[u8], cut: usize, flip: (usize, u8)) {
    let _ = pnm::decode(data, &Limits::default());
    let mut prefixed = b"P6\n3 2\n255\n".to_vec();
    prefixed.extend_from_slice(data);
    let _ = pnm::decode(&prefixed, &Limits::default());
    let good = pnm::encode(&Raster::new(5, 3, PixelFormat::new(Mode::Rgba, Depth::U16)).unwrap()).unwrap();
    let _ = pnm::decode(&good[..cut % (good.len() + 1)], &Limits::default());
    let mut bad = good.clone();
    let i = flip.0 % bad.len();
    bad[i] ^= flip.1;
    let _ = pnm::decode(&bad, &Limits::default());
}

#[test]
fn every_8_and_16_bit_code_survives_srgb_linear_and_back() {
    for (fmt, n) in [(PixelFormat::GREY8, 256u32), (PixelFormat::GREY16, 65536)] {
        let data: Vec<u8> =
            (0..n).flat_map(|i| if n == 256 { vec![i as u8] } else { (i as u16).to_ne_bytes().to_vec() }).collect();
        let r = Raster::from_bytes(n, 1, fmt, &data).unwrap();
        let o = ConvertOptions::default();
        // 16-bit linear holds every 8-bit sRGB code; 16-bit sRGB needs floats
        let wide = PixelFormat::new(Mode::Grey, Depth::U16).with_space(ColorSpace::Linear);
        let lins = if n == 256 {
            vec![wide, PixelFormat::new(Mode::Grey, Depth::F32)]
        } else {
            vec![PixelFormat::new(Mode::Grey, Depth::F32)]
        };
        for lin in lins {
            let back = r.convert(lin, &o).unwrap().convert(fmt, &o).unwrap();
            assert_eq!(back.to_bytes(), data, "{lin:?}");
        }
    }
}

#[test]
fn conversions_follow_the_documented_rules() {
    let o = ConvertOptions::default();
    let mut r = Raster::new(2, 1, PixelFormat::RGBA8).unwrap();
    r.set_pixel(0, 0, [1.0, 0.0, 0.0, 0.5]);
    r.set_pixel(1, 0, [0.0, 0.0, 1.0, 1.0]);
    // grey takes Rec. 709 luma of the stored values; alpha is kept
    let g = r.convert(PixelFormat::new(Mode::GreyAlpha, Depth::U8), &o).unwrap();
    assert_eq!(g.to_bytes(), vec![54, 128, 18, 255]);
    // linear luminance differs
    let lo = ConvertOptions { luma_linear: true, ..ConvertOptions::default() };
    let gl = r.convert(PixelFormat::GREY8, &lo).unwrap();
    assert_eq!(gl.to_bytes(), vec![127, 76]);
    // dropping alpha: plain, or onto a background
    assert_eq!(r.convert(PixelFormat::RGB8, &o).unwrap().to_bytes(), vec![255, 0, 0, 0, 0, 255]);
    let bo = ConvertOptions { background: Some([1.0, 1.0, 1.0, 1.0]), ..ConvertOptions::default() };
    assert_eq!(r.convert(PixelFormat::RGB8, &bo).unwrap().to_bytes(), vec![255, 127, 127, 0, 0, 255]);
    // to linear floats
    let f = r.convert(PixelFormat::RGBA_F32, &o).unwrap();
    assert_eq!(f.get_pixel(0, 0), Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
    assert_eq!(f.format().space, ColorSpace::Linear);
    let mid = Raster::from_bytes(1, 1, PixelFormat::GREY8, &[128]).unwrap();
    let lin = mid.convert(PixelFormat::new(Mode::Grey, Depth::F32), &o).unwrap().get_pixel(0, 0).unwrap()[0];
    assert!((lin - 0.215_860_5).abs() < 1e-6, "{lin}");
}

#[test]
fn indexed_rasters_use_their_palette() {
    let pal = vec![[0, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 128]];
    let mut r = Raster::new(3, 1, PixelFormat::new(Mode::Indexed, Depth::U8)).unwrap();
    r.set_palette(pal.clone()).unwrap();
    r.write_rect(rect(0, 0, 3, 1), r.format(), &[2, 1, 7], 3).unwrap();
    assert_eq!(r.get_pixel(0, 0), Some([0.0, 0.0, 1.0, 128.0 / 255.0]));
    assert_eq!(r.get_pixel(2, 0), Some([0.0; 4]), "past the palette reads transparent black");
    let rgba = r.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap();
    assert_eq!(rgba.to_bytes(), vec![0, 0, 255, 128, 255, 0, 0, 255, 0, 0, 0, 0]);
    // colours written into an indexed raster take the nearest entry
    r.set_pixel(2, 0, [0.9, 0.1, 0.0, 1.0]);
    let mut idx = [0u8; 3];
    r.read_rect(r.bounds(), r.format(), &mut idx, 3).unwrap();
    assert_eq!(idx, [2, 1, 1]);
    // and back to indexed through a palette
    let o = ConvertOptions { palette: Some(pal.clone()), ..ConvertOptions::default() };
    let again = rgba.convert(r.format(), &o).unwrap();
    assert_eq!(again.palette(), &pal[..]);
    let e = rgba.convert(r.format(), &ConvertOptions::default()).unwrap_err();
    assert_eq!(e.message, "converting to indexed pixels needs a palette");
    let e = Raster::new(1, 1, PixelFormat::RGB8).unwrap().set_palette(pal).unwrap_err();
    assert_eq!(e.message, "only indexed images have a palette");
    assert!(r.set_palette(vec![[0; 4]; 257]).is_err());
}

#[test]
fn bad_rects_and_buffers_are_errors() {
    let mut r = Raster::new(10, 10, PixelFormat::RGB8).unwrap();
    let mut buf = vec![0u8; 300];
    for bad in [rect(-1, 0, 2, 2), rect(9, 0, 2, 1), rect(0, 0, -1, 1), rect(0, 5, 1, 6)] {
        let e = r.read_rect(bad, PixelFormat::RGB8, &mut buf, 30).unwrap_err();
        assert_eq!(e.message, "rectangle is outside the image");
    }
    let e = r.read_rect(rect(0, 0, 10, 10), PixelFormat::RGB8, &mut buf[..299], 30).unwrap_err();
    assert_eq!(e.message, "buffer is too small for the rectangle");
    let e = r.read_rect(rect(0, 0, 10, 1), PixelFormat::RGB8, &mut buf, 29).unwrap_err();
    assert_eq!(e.message, "stride is smaller than a row of the rectangle");
    let e = r.write_rect(rect(0, 0, 1, 1), PixelFormat::new(Mode::Indexed, Depth::U8), &[0], 1).unwrap_err();
    assert_eq!(e.message, "only indexed images take indices");
    assert!(r.read_rect(rect(10, 10, 0, 0), PixelFormat::RGB8, &mut [], 0).is_ok());
    assert!(Raster::from_bytes(2, 2, PixelFormat::RGB8, &[0; 11]).is_err());
    assert!(!r.set_pixel(10, 0, [1.0; 4]));
}

#[test]
fn pnm_reads_every_variant() {
    let l = Limits::default();
    let pbm_plain = pnm::decode(b"P1\n# c\n3 2\n1 0 1\n0 1 0", &l).unwrap();
    let pbm_raw = pnm::decode(b"P4 3 2\n\xa0\x40", &l).unwrap();
    assert_eq!(pbm_plain.to_bytes(), vec![0, 255, 0, 255, 0, 255]);
    assert_eq!(pbm_raw, pbm_plain);
    let pgm = pnm::decode(b"P2 2 1 15 0 15", &l).unwrap();
    assert_eq!((pgm.format(), pgm.to_bytes()), (PixelFormat::GREY8, vec![0, 255]));
    let ppm = pnm::decode(b"P3 1 1 1000 1000 0 500", &l).unwrap();
    assert_eq!(ppm.format(), PixelFormat::new(Mode::Rgb, Depth::U16));
    assert_eq!(ppm.get_pixel(0, 0), Some([1.0, 0.0, 32768.0 / 65535.0, 1.0]));
    let pam =
        pnm::decode(b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 2\nMAXVAL 255\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\x10\x20", &l)
            .unwrap();
    assert_eq!((pam.format().mode, pam.to_bytes()), (Mode::GreyAlpha, vec![0x10, 0x20]));
    let mut pfm = b"Pf\n1 2\n1.0\n".to_vec();
    pfm.extend_from_slice(&0.25f32.to_be_bytes());
    pfm.extend_from_slice(&2.0f32.to_be_bytes());
    let f = pnm::decode(&pfm, &l).unwrap();
    assert_eq!(f.format(), PixelFormat::new(Mode::Grey, Depth::F32));
    assert_eq!((f.get_pixel(0, 0).unwrap()[0], f.get_pixel(0, 1).unwrap()[0]), (2.0, 0.25), "bottom row first");
    for (bad, msg) in [
        (&b"P5 2 2 255\n\x00"[..], "PNM file is cut short"),
        (b"P2 1 1 10 11", "PNM sample is larger than the maximum value"),
        (b"P5 1 1 70000\n\x00\x00", "PNM maximum value must be 1 to 65535"),
        (b"P6 1 1", "PNM header ends early"),
        (b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 5\nMAXVAL 1\nENDHDR\n\x00", "unsupported PAM depth"),
        (b"Q6", "not a PNM file"),
    ] {
        assert_eq!(pnm::decode(bad, &l).unwrap_err().message, msg);
    }
    let small = Limits { max_width: 2, ..Limits::default() };
    assert_eq!(pnm::decode(b"P5 3 1 255\n\x00\x00\x00", &small).unwrap_err().kind, ErrorKind::Limit);
    // a huge header with no data is refused before any allocation
    assert_eq!(pnm::decode(b"P5 16000 16000 255\n", &l).unwrap_err().message, "PNM file is cut short");
}

#[test]
fn clones_share_tiles_until_written() {
    let mut a = Raster::new(1000, 600, PixelFormat::RGBA8).unwrap();
    a.fill([0.5, 0.5, 0.5, 1.0]);
    let b = a.clone();
    assert_eq!(b.shared_tiles(&a), a.tile_count());
    a.set_pixel(700, 300, [1.0; 4]);
    assert_eq!(b.shared_tiles(&a), a.tile_count() - 1);
    assert_ne!(a, b);
    assert_eq!(b.get_pixel(700, 300), Some([128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0]));
}
