//! PNG decoding: every colour type, depth, filter and interlace; metadata; orientation; damage; limits.
#![allow(clippy::needless_range_loop)]

use brightkiln::compress::{crc32_update, deflate, Format};
use brightkiln::imaging::png::{self, ColorType, DecodeOptions, PngDecoder};
use brightkiln::imaging::{
    Background, ChunkPlace, ColorSpace, DensityUnit, Depth, ErrorKind, Limits, Mode, Orientation, PixelFormat, Raster,
    RenderingIntent, TextKind,
};
use proptest::prelude::*;

const ADAM7: [(u32, u32, u32, u32); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// Every legal (colour type, bit depth).
const COMBOS: [(u8, u8); 15] = [
    (0, 1),
    (0, 2),
    (0, 4),
    (0, 8),
    (0, 16),
    (2, 8),
    (2, 16),
    (3, 1),
    (3, 2),
    (3, 4),
    (3, 8),
    (4, 8),
    (4, 16),
    (6, 8),
    (6, 16),
];

type Chunks = Vec<([u8; 4], Vec<u8>)>;

/// A test image: samples at the file's bit depth.
#[derive(Clone, Debug)]
struct Img {
    w: u32,
    h: u32,
    ct: u8,
    depth: u8,
    px: Vec<Vec<u16>>,
    palette: Vec<[u8; 3]>,
    trns: Option<Vec<u8>>,
}

fn channels(ct: u8) -> usize {
    match ct {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        _ => 4,
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

fn gen_img(w: u32, h: u32, ct: u8, depth: u8, seed: u64, with_trns: bool) -> Img {
    let mut r = Lcg(seed);
    let max = if depth == 16 { 65536 } else { 1u32 << depth };
    let mut palette = Vec::new();
    if ct == 3 {
        let n = 1 + r.next() % max.min(256);
        for _ in 0..n {
            palette.push([r.next() as u8, r.next() as u8, r.next() as u8]);
        }
    }
    let lim = if ct == 3 { palette.len() as u32 } else { max };
    let mut px: Vec<Vec<u16>> = Vec::new();
    for _ in 0..w * h {
        // runs of equal pixels, so filters and colour keys meet real repeats
        if !px.is_empty() && r.next().is_multiple_of(3) {
            px.push(px[px.len() - 1].clone());
            continue;
        }
        px.push((0..channels(ct)).map(|_| (r.next() % lim) as u16).collect::<Vec<u16>>());
    }
    let trns = match (with_trns, ct) {
        (true, 0) => Some(px[0][0].to_be_bytes().to_vec()),
        (true, 2) => Some(px[0].iter().flat_map(|v| v.to_be_bytes()).collect()),
        (true, 3) => Some([0u8, 128, 255, 7].iter().take(palette.len().min(3)).copied().collect()),
        _ => None,
    };
    Img { w, h, ct, depth, px, palette, trns }
}

fn pack(img: &Img, y: u32, xs: impl Iterator<Item = u32>) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::new();
    let (mut acc, mut n) = (0u32, 0u32);
    for x in xs {
        for &v in &img.px[(y * img.w + x) as usize] {
            if img.depth == 16 {
                bits.extend(v.to_be_bytes());
            } else {
                acc = (acc << img.depth) | v as u32;
                n += img.depth as u32;
                if n == 8 {
                    bits.push(acc as u8);
                    acc = 0;
                    n = 0;
                }
            }
        }
    }
    if n > 0 {
        bits.push((acc << (8 - n)) as u8);
    }
    bits
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn filter(ft: u8, bpp: usize, row: &[u8], prev: &[u8]) -> Vec<u8> {
    let mut out = vec![ft];
    for i in 0..row.len() {
        let a = if i >= bpp { row[i - bpp] } else { 0 };
        let c = if i >= bpp { prev[i - bpp] } else { 0 };
        let b = prev[i];
        let pred = match ft {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((a as u16 + b as u16) / 2) as u8,
            _ => paeth(a, b, c),
        };
        out.push(row[i].wrapping_sub(pred));
    }
    out
}

/// The filtered, uncompressed image data. `ft` < 0 picks a filter per row.
fn raw_data(img: &Img, interlace: bool, ft: i32) -> Vec<u8> {
    let bpp = (channels(img.ct) * img.depth as usize / 8).max(1);
    let passes: Vec<(u32, u32, u32, u32)> = if interlace { ADAM7.to_vec() } else { vec![(0, 0, 1, 1)] };
    let mut out = Vec::new();
    for (pi, &(x0, y0, dx, dy)) in passes.iter().enumerate() {
        if x0 >= img.w || y0 >= img.h {
            continue;
        }
        let mut prev: Option<Vec<u8>> = None;
        let mut y = y0;
        while y < img.h {
            let row = pack(img, y, (x0..img.w).step_by(dx as usize));
            let zero = vec![0u8; row.len()];
            let f = if ft < 0 { ((y * 7 + pi as u32) % 5) as u8 } else { ft as u8 };
            out.extend(filter(f, bpp, &row, prev.as_deref().unwrap_or(&zero)));
            prev = Some(row);
            y += dy;
        }
    }
    out
}

fn ihdr(w: u32, h: u32, depth: u8, ct: u8, interlace: bool) -> Vec<u8> {
    let mut v = w.to_be_bytes().to_vec();
    v.extend(h.to_be_bytes());
    v.extend([depth, ct, 0, 0, interlace as u8]);
    v
}

fn zlib(b: &[u8]) -> Vec<u8> {
    deflate(b, Format::Zlib, 6).unwrap()
}

/// The chunks of a file for `img`: IHDR, `pre`, PLTE, tRNS, `mid`, IDAT pieces of `split` bytes, `post`, IEND.
fn chunks(img: &Img, interlace: bool, ft: i32, split: usize, pre: Chunks, mid: Chunks, post: Chunks) -> Chunks {
    let mut c: Chunks = vec![(*b"IHDR", ihdr(img.w, img.h, img.depth, img.ct, interlace))];
    c.extend(pre);
    if img.ct == 3 {
        c.push((*b"PLTE", img.palette.iter().flatten().copied().collect()));
    }
    if let Some(t) = &img.trns {
        c.push((*b"tRNS", t.clone()));
    }
    c.extend(mid);
    let z = zlib(&raw_data(img, interlace, ft));
    for piece in z.chunks(split.max(1)) {
        c.push((*b"IDAT", piece.to_vec()));
    }
    c.extend(post);
    c.push((*b"IEND", Vec::new()));
    c
}

/// The file bytes and where each chunk starts.
fn assemble(c: &Chunks) -> (Vec<u8>, Vec<usize>) {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut at = Vec::new();
    for (name, data) in c {
        at.push(out.len());
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = name.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32_update(0, &body).to_be_bytes());
    }
    (out, at)
}

fn file(img: &Img, interlace: bool, ft: i32) -> Vec<u8> {
    assemble(&chunks(img, interlace, ft, 1 << 20, vec![], vec![], vec![])).0
}

/// What the decoder should give: format, pixel bytes and palette.
fn expected(img: &Img, expand: bool) -> (PixelFormat, Vec<u8>, Vec<[u8; 4]>) {
    let key: Option<Vec<u16>> = match img.ct {
        0 | 2 => img.trns.as_ref().map(|t| t.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()),
        _ => None,
    };
    let mut pal: Vec<[u8; 4]> = img.palette.iter().map(|c| [c[0], c[1], c[2], 255]).collect();
    if let (3, Some(t)) = (img.ct, &img.trns) {
        for (i, &a) in t.iter().enumerate() {
            pal[i][3] = a;
        }
    }
    let mode = match (img.ct, key.is_some()) {
        (0, false) => Mode::Grey,
        (0, true) | (4, _) => Mode::GreyAlpha,
        (2, false) => Mode::Rgb,
        (3, _) if !expand => Mode::Indexed,
        _ => Mode::Rgba,
    };
    let depth = if img.depth == 16 { Depth::U16 } else { Depth::U8 };
    let mut out = Vec::new();
    for p in &img.px {
        if img.ct == 3 {
            if expand {
                out.extend(pal[p[0] as usize]);
            } else {
                out.push(p[0] as u8);
            }
            continue;
        }
        let max = if img.depth == 16 { 65535u32 } else { (1u32 << img.depth) - 1 };
        let put = |out: &mut Vec<u8>, v: u32| {
            if img.depth == 16 {
                out.extend((v as u16).to_ne_bytes());
            } else {
                out.push((v * 255 / max) as u8);
            }
        };
        for &v in p {
            put(&mut out, v as u32);
        }
        if let Some(k) = &key {
            let a = if p[..] == k[..] { 0 } else { max };
            put(&mut out, a);
        }
    }
    let p = if mode == Mode::Indexed { pal } else { Vec::new() };
    (PixelFormat::new(mode, depth), out, p)
}

fn check(img: &Img, f: &[u8], opts: &DecodeOptions) {
    let d = png::decode(f, opts).unwrap_or_else(|e| panic!("{e} for {img:?}"));
    let (fmt, bytes, pal) = expected(img, opts.expand_palette);
    assert_eq!(d.raster.format(), fmt, "{img:?}");
    assert_eq!(d.raster.to_bytes(), bytes, "{img:?}");
    assert_eq!(d.raster.palette(), &pal[..]);
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
}

fn in_pieces(f: &[u8], size: usize, opts: &DecodeOptions) -> Result<png::Decoded, brightkiln::imaging::ImagingError> {
    let mut d = PngDecoder::new(opts);
    for p in f.chunks(size.max(1)) {
        d.feed(p)?;
    }
    d.finish()
}

#[test]
fn every_type_depth_filter_and_interlace() {
    let mut n = 0;
    for (ct, depth) in COMBOS {
        for (w, h) in [(1, 1), (3, 5), (9, 17), (33, 7)] {
            for interlace in [false, true] {
                for ft in -1..5 {
                    for trns in [false, true] {
                        if trns && (ct == 4 || ct == 6) {
                            continue;
                        }
                        let img = gen_img(w, h, ct, depth, n, trns);
                        n += 1;
                        let f = file(&img, interlace, ft);
                        for expand in [false, true] {
                            check(&img, &f, &DecodeOptions { expand_palette: expand, ..DecodeOptions::default() });
                        }
                        let whole = png::decode(&f, &DecodeOptions::default()).unwrap();
                        let piece = in_pieces(&f, 1 + n as usize % 9, &DecodeOptions::default()).unwrap();
                        assert_eq!(piece.raster, whole.raster);
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prop_case(ci: usize, w: u32, h: u32, interlace: bool, ft: i32, split: usize, piece: usize, seed: u64, trns: bool) {
    let (ct, depth) = COMBOS[ci];
    let img = gen_img(w, h, ct, depth, seed, trns && ct != 4 && ct != 6);
    let f = assemble(&chunks(&img, interlace, ft, split, vec![], vec![], vec![])).0;
    check(&img, &f, &DecodeOptions::default());
    let a = in_pieces(&f, piece, &DecodeOptions::default()).unwrap();
    assert_eq!(a.raster.to_bytes(), expected(&img, false).1);
}

proptest! {
    #[test]
    fn random_images_decode(ci in 0..15usize, w in 1..40u32, h in 1..40u32, interlace: bool, ft in -1..5i32,
                            split in 1..200usize, piece in 1..64usize, seed: u64, trns: bool) {
        prop_case(ci, w, h, interlace, ft, split, piece, seed, trns);
    }
}

#[test]
fn matches_files_from_the_image_crate() {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    let cases = [
        (ExtendedColorType::L8, PixelFormat::GREY8),
        (ExtendedColorType::La8, PixelFormat::new(Mode::GreyAlpha, Depth::U8)),
        (ExtendedColorType::Rgb8, PixelFormat::RGB8),
        (ExtendedColorType::Rgba8, PixelFormat::RGBA8),
        (ExtendedColorType::L16, PixelFormat::GREY16),
        (ExtendedColorType::La16, PixelFormat::new(Mode::GreyAlpha, Depth::U16)),
        (ExtendedColorType::Rgb16, PixelFormat::new(Mode::Rgb, Depth::U16)),
        (ExtendedColorType::Rgba16, PixelFormat::RGBA16),
    ];
    let mut r = Lcg(5);
    for (i, (ect, fmt)) in cases.into_iter().enumerate() {
        let (w, h) = (37u32, 23u32);
        let n = (w * h) as usize * fmt.bytes_per_pixel();
        let data: Vec<u8> = (0..n).map(|j| if j % 7 < 3 { 9 } else { r.next() as u8 }).collect();
        for ftype in [FilterType::NoFilter, FilterType::Paeth, FilterType::Adaptive] {
            let mut out = Vec::new();
            PngEncoder::new_with_quality(&mut out, CompressionType::Best, ftype).write_image(&data, w, h, ect).unwrap();
            let d = png::decode(&out, &DecodeOptions::default()).unwrap();
            assert_eq!(d.raster.format(), fmt, "case {i}");
            assert_eq!(d.raster.to_bytes(), data, "case {i}");
        }
    }
}

fn itxt(key: &str, compressed: bool, lang: &str, tkey: &str, text: &str) -> Vec<u8> {
    let mut v = key.as_bytes().to_vec();
    v.extend([0, compressed as u8, 0]);
    v.extend(lang.as_bytes());
    v.push(0);
    v.extend(tkey.as_bytes());
    v.push(0);
    v.extend(if compressed { zlib(text.as_bytes()) } else { text.as_bytes().to_vec() });
    v
}

fn named(key: &str, rest: &[u8]) -> Vec<u8> {
    let mut v = key.as_bytes().to_vec();
    v.push(0);
    v.extend(rest);
    v
}

fn meta_file(img: &Img) -> Vec<u8> {
    let profile: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
    let mut zt = vec![0u8];
    zt.extend(zlib("compressed latin1 \u{e9}".chars().map(|c| c as u8).collect::<Vec<u8>>().as_slice()));
    let mut iccp = vec![0u8];
    iccp.extend(zlib(&profile));
    let mut chrm = Vec::new();
    for v in [31270u32, 32900, 64000, 33000, 30000, 60000, 15000, 6000] {
        chrm.extend(v.to_be_bytes());
    }
    let mut phys = 2835u32.to_be_bytes().to_vec();
    phys.extend(2835u32.to_be_bytes());
    phys.push(1);
    let pre: Chunks = vec![
        (*b"gAMA", 45455u32.to_be_bytes().to_vec()),
        (*b"cHRM", chrm),
        (*b"sRGB", vec![1]),
        (*b"iCCP", named("test profile", &iccp)),
        (*b"sBIT", vec![5, 6, 5]),
        (*b"prVt", vec![1, 2, 3]),
    ];
    let mid: Chunks = vec![
        (*b"bKGD", vec![1]),
        (*b"pHYs", phys),
        (*b"abCD", vec![9]),
        (*b"tEXt", named("Title", b"Kiln")),
        (*b"zTXt", named("Comment", &zt)),
    ];
    let post: Chunks = vec![
        (*b"iTXt", itxt("Description", true, "fr", "Description fr", "Un four \u{2190}")),
        (*b"iTXt", itxt("Author", false, "", "", "me")),
        (*b"tIME", vec![0x07, 0xEA, 11, 12, 9, 30, 0]),
        (*b"zzzz", vec![4; 10]),
    ];
    assemble(&chunks(img, false, -1, 50, pre, mid, post)).0
}

#[test]
fn metadata_is_kept() {
    let mut img = gen_img(20, 10, 3, 8, 3, true);
    while img.palette.len() < 2 {
        img.palette.push([1, 2, 3]);
    }
    let f = meta_file(&img);
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let m = &d.meta;
    assert_eq!(m.gamma, Some(45455));
    assert_eq!(m.chromaticities.unwrap().blue, [15000, 6000]);
    assert_eq!(m.srgb_intent, Some(RenderingIntent::RelativeColorimetric));
    let icc = m.icc.as_ref().unwrap();
    assert_eq!(icc.name, "test profile");
    assert_eq!(icc.data.len(), 200);
    assert_eq!(icc.data[3], 21);
    assert_eq!(m.significant_bits, Some([5, 6, 5, 0]));
    assert_eq!(m.background, Some(Background::Index(1)));
    let dens = m.density.unwrap();
    assert_eq!((dens.x, dens.unit), (2835, DensityUnit::Meter));
    let t = m.modified.unwrap();
    assert_eq!((t.year, t.month, t.day, t.hour, t.minute), (2026, 11, 12, 9, 30));
    assert_eq!(m.text.len(), 4);
    assert_eq!(m.text_value("Title"), Some("Kiln"));
    assert_eq!(m.text[1].value, "compressed latin1 \u{e9}");
    assert!(m.text[1].compressed && m.text[1].kind == TextKind::Latin1);
    assert_eq!(m.text[2].value, "Un four \u{2190}");
    assert_eq!((m.text[2].language.as_str(), m.text[2].translated_key.as_str()), ("fr", "Description fr"));
    assert!(m.text[2].compressed && m.text[2].kind == TextKind::Utf8);
    assert_eq!(m.text_value("Author"), Some("me"));
    let places: Vec<(String, ChunkPlace)> = m.png_chunks.iter().map(|c| (c.name_str(), c.place)).collect();
    assert_eq!(
        places,
        vec![
            ("prVt".to_string(), ChunkPlace::BeforePlte),
            ("abCD".to_string(), ChunkPlace::BeforeIdat),
            ("zzzz".to_string(), ChunkPlace::AfterIdat)
        ]
    );
    assert!(!m.png_chunks[1].safe_to_copy());
    assert_eq!(d.raster.format().space, ColorSpace::Srgb);

    let lean = png::decode(&f, &DecodeOptions { keep_metadata: false, ..DecodeOptions::default() }).unwrap();
    assert!(lean.meta.text.is_empty() && lean.meta.icc.is_none() && lean.meta.png_chunks.is_empty());
    assert_eq!(lean.meta.gamma, Some(45455));
    assert_eq!(lean.raster, d.raster);
}

#[test]
fn linear_gamma_tags_the_raster_linear() {
    let img = gen_img(4, 4, 2, 16, 1, false);
    let g1 = (*b"gAMA", 100_000u32.to_be_bytes().to_vec());
    let f = assemble(&chunks(&img, false, 0, 99, vec![g1.clone()], vec![], vec![])).0;
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::new(Mode::Rgb, Depth::U16).with_space(ColorSpace::Linear));
    let f = assemble(&chunks(&img, false, 0, 99, vec![g1.clone(), (*b"sRGB", vec![0])], vec![], vec![])).0;
    assert_eq!(png::decode(&f, &DecodeOptions::default()).unwrap().raster.format().space, ColorSpace::Srgb);
    let pal = gen_img(4, 4, 3, 8, 1, false);
    let f = assemble(&chunks(&pal, false, 0, 99, vec![g1], vec![], vec![])).0;
    let o = DecodeOptions { expand_palette: true, ..DecodeOptions::default() };
    assert_eq!(png::decode(&f, &o).unwrap().raster.format().space, ColorSpace::Linear);
    assert_eq!(png::decode(&f, &DecodeOptions::default()).unwrap().raster.format().space, ColorSpace::Srgb);
}

// ---- orientation ----

type Grid = (usize, usize, Vec<Vec<u8>>);

fn grid_of(r: &Raster) -> Grid {
    let bpp = r.format().bytes_per_pixel();
    let b = r.to_bytes();
    (r.width() as usize, r.height() as usize, b.chunks(bpp).map(|c| c.to_vec()).collect())
}

fn transpose(g: &Grid) -> Grid {
    let (w, h, p) = g;
    let mut out = Vec::new();
    for y in 0..*w {
        for x in 0..*h {
            out.push(p[x * w + y].clone());
        }
    }
    (*h, *w, out)
}

fn mirror_h(g: &Grid) -> Grid {
    let (w, h, p) = g;
    (*w, *h, (0..w * h).map(|i| p[(i / w) * w + (w - 1 - i % w)].clone()).collect())
}

fn mirror_v(g: &Grid) -> Grid {
    let (w, h, p) = g;
    (*w, *h, (0..w * h).map(|i| p[(h - 1 - i / w) * w + i % w].clone()).collect())
}

/// The display image for each EXIF value, built from mirrors and a transpose.
fn reference(g: &Grid, o: u16) -> Grid {
    match o {
        1 => g.clone(),
        2 => mirror_h(g),
        3 => mirror_h(&mirror_v(g)),
        4 => mirror_v(g),
        5 => transpose(g),
        6 => mirror_h(&transpose(g)),
        7 => mirror_h(&transpose(&mirror_h(g))),
        _ => mirror_v(&transpose(g)),
    }
}

fn exif(o: u16, big: bool, prefix: bool) -> Vec<u8> {
    let mut v = Vec::new();
    if prefix {
        v.extend(b"Exif\0\0");
    }
    let w16 = |v: &mut Vec<u8>, x: u16| v.extend(if big { x.to_be_bytes() } else { x.to_le_bytes() });
    let w32 = |v: &mut Vec<u8>, x: u32| v.extend(if big { x.to_be_bytes() } else { x.to_le_bytes() });
    v.extend(if big { *b"MM\0*" } else { *b"II*\0" });
    w32(&mut v, 8);
    w16(&mut v, 2);
    // an unrelated tag first (ImageWidth), then Orientation
    w16(&mut v, 0x0100);
    w16(&mut v, 3);
    w32(&mut v, 1);
    w32(&mut v, 77);
    w16(&mut v, 0x0112);
    w16(&mut v, 3);
    w32(&mut v, 1);
    w16(&mut v, o);
    w16(&mut v, 0);
    w32(&mut v, 0);
    v
}

#[test]
fn exif_orientation_is_applied() {
    let img = gen_img(5, 3, 2, 8, 9, false);
    let plain = png::decode(&file(&img, false, 0), &DecodeOptions::default()).unwrap().raster;
    for o in 1..=8u16 {
        for (big, prefix) in [(false, false), (true, false), (false, true)] {
            let ex = exif(o, big, prefix);
            let f = assemble(&chunks(&img, false, 0, 99, vec![], vec![], vec![(*b"eXIf", ex.clone())])).0;
            let d = png::decode(&f, &DecodeOptions::default()).unwrap();
            assert_eq!(grid_of(&d.raster), reference(&grid_of(&plain), o), "orientation {o}");
            assert_eq!(d.meta.orientation, Orientation::Normal);
            let kept = d.meta.exif.unwrap();
            assert_eq!(kept, exif(1, big, prefix), "the tag is set to 1");
            let off = png::decode(&f, &DecodeOptions { apply_orientation: false, ..DecodeOptions::default() }).unwrap();
            assert_eq!(off.raster, plain);
            assert_eq!(off.meta.orientation, Orientation::from_exif(o).unwrap());
            assert_eq!(off.meta.exif, Some(ex));
        }
    }
}

#[test]
fn orient_moves_every_format_across_tiles() {
    for fmt in [PixelFormat::RGBA16, PixelFormat::new(Mode::Indexed, Depth::U8), PixelFormat::RGBA_F32] {
        let (w, h) = (300u32, 270u32);
        let n = (w * h) as usize * fmt.bytes_per_pixel();
        let mut r = Lcg(2);
        let data: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        let mut img = Raster::new(w, h, fmt).unwrap();
        if fmt.mode == Mode::Indexed {
            img.set_palette((0..=255u8).map(|i| [i, 0, 0, 255]).collect()).unwrap();
        }
        img.write_rect(img.bounds(), fmt, &data, w as usize * fmt.bytes_per_pixel()).unwrap();
        for o in 1..=8u16 {
            let out = img.orient(Orientation::from_exif(o).unwrap()).unwrap();
            assert_eq!(grid_of(&out), reference(&grid_of(&img), o), "{fmt:?} {o}");
            assert_eq!(out.palette(), img.palette());
        }
    }
}

// ---- damage ----

fn small() -> (Img, Chunks) {
    let img = gen_img(6, 5, 2, 8, 4, false);
    let c = chunks(&img, false, -1, 1 << 20, vec![], vec![], vec![]);
    (img, c)
}

fn err_of(f: &[u8], opts: &DecodeOptions) -> String {
    png::decode(f, opts).map(|_| ()).unwrap_err().to_string()
}

fn strict() -> DecodeOptions {
    DecodeOptions { strict: true, ..DecodeOptions::default() }
}

fn pos(c: &Chunks, name: &[u8; 4]) -> usize {
    let (_, at) = assemble(c);
    at[c.iter().position(|x| &x.0 == name).unwrap()]
}

#[test]
fn damage_to_the_image_is_an_error() {
    let (img, c) = small();
    let (f, at) = assemble(&c);
    let d = DecodeOptions::default();
    let mut bad = f.clone();
    bad[0] = 0;
    assert_eq!(err_of(&bad, &d), "not a PNG file at byte 0");
    let mut bad = f.clone();
    bad[8 + 8 + 13] ^= 1;
    assert_eq!(err_of(&bad, &d), "bad CRC in chunk IHDR at byte 8");
    let idat = at[1];
    let mut bad = f.clone();
    let crc_at = idat + 8 + c[1].1.len();
    bad[crc_at] ^= 1;
    assert_eq!(err_of(&bad, &d), format!("bad CRC in chunk IDAT at byte {idat}"));

    let mut c2 = c.clone();
    c2.insert(0, (*b"gAMA", vec![0, 1, 0, 0]));
    assert_eq!(err_of(&assemble(&c2).0, &d), "the first chunk is not IHDR at byte 8");
    let mut c2 = c.clone();
    c2[0].1 = ihdr(6, 5, 4, 2, false);
    assert_eq!(err_of(&assemble(&c2).0, &d), "bad bit depth for the colour type in IHDR at byte 8");
    let mut c2 = c.clone();
    c2.insert(1, (*b"ABCD", vec![]));
    assert_eq!(err_of(&assemble(&c2).0, &d), "unknown critical chunk 'ABCD' at byte 33");
    let mut c2 = chunks(&img, false, -1, 20, vec![], vec![], vec![]);
    c2.insert(2, (*b"tEXt", named("a", b"b")));
    let at3 = pos(&c2, b"tEXt") + 12 + 3;
    assert_eq!(err_of(&assemble(&c2).0, &d), format!("IDAT chunks are not consecutive at byte {at3}"));
    let mut c2 = c.clone();
    c2.insert(1, (*b"IHDR", ihdr(6, 5, 8, 2, false)));
    assert_eq!(err_of(&assemble(&c2).0, &d), "more than one IHDR chunk at byte 33");

    // palette problems
    let pimg = gen_img(4, 4, 3, 8, 1, false);
    let mut c2 = chunks(&pimg, false, 0, 99, vec![], vec![], vec![]);
    c2.retain(|x| &x.0 != b"PLTE");
    assert_eq!(err_of(&assemble(&c2).0, &d), "palette image has no PLTE chunk at byte 33");
    let mut over = pimg.clone();
    over.palette.truncate(1);
    over.px = vec![vec![0]; 16];
    over.px[5] = vec![3];
    assert!(err_of(&file(&over, false, 0), &d).starts_with("palette index 3 is past the end of the palette"));

    // a bad filter type, and broken compressed data
    let mut raw = raw_data(&img, false, 0);
    raw[0] = 7;
    let mut c2 = c.clone();
    c2[1].1 = zlib(&raw);
    assert_eq!(err_of(&assemble(&c2).0, &d), format!("bad filter type 7 in a row of image data at byte {idat}"));
    let mut c2 = c.clone();
    c2[1].1 = vec![0x78, 0x9c, 0xff, 0xff, 0xff, 0xff];
    let e = png::decode(&assemble(&c2).0, &d).unwrap_err();
    assert!(e.message.starts_with("bad image data:"), "{e}");
    let o = e.offset.unwrap() as usize;
    assert!(o >= idat + 8 && o < idat + 14, "{o}");

    // a chunk length past 2^31 - 1
    let mut bad = f.clone();
    bad[idat] = 0x80;
    assert_eq!(err_of(&bad, &d), format!("chunk IDAT is too long at byte {idat}"));
}

#[test]
fn short_image_data_and_partial_images() {
    let (img, c) = small();
    let raw = raw_data(&img, false, 0);
    let row = raw.len() / 5;
    let mut c2 = c.clone();
    c2[1].1 = zlib(&raw[..row * 2 + 3]);
    let f = assemble(&c2).0;
    assert!(err_of(&f, &DecodeOptions::default()).starts_with("image data ends early at byte"));
    let d = png::decode(&f, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
    assert!(d.warnings[0].message.ends_with("; the missing rows are zero"));
    let want = expected(&img, false).1;
    let got = d.raster.to_bytes();
    assert_eq!(got[..6 * 3 * 2], want[..6 * 3 * 2]);
    assert!(got[6 * 3 * 2..].iter().all(|&b| b == 0));

    // a missing IEND: a warning, or an error when strict
    let (full, _) = assemble(&c);
    let cut = &full[..full.len() - 12];
    let d = png::decode(cut, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings[0].to_string(), format!("file ends without an IEND chunk at byte {}", cut.len()));
    assert_eq!(err_of(cut, &strict()), format!("file ends without an IEND chunk at byte {}", cut.len()));

    // cut anywhere: never a panic; a cut inside the image data is an error unless partial images are allowed
    let iend = pos(&c, b"IEND");
    let rows_end = iend - 4 - 8;
    for i in 0..full.len() {
        let r = png::decode(&full[..i], &DecodeOptions::default());
        if i < rows_end || i >= iend {
            assert_eq!(r.is_ok(), i >= iend, "cut at {i}");
        }
        let p = png::decode(&full[..i], &DecodeOptions { allow_partial: true, ..DecodeOptions::default() });
        if let Ok(p) = p {
            assert_eq!(p.raster.width(), 6);
        }
    }
}

fn bad_utf8() -> Vec<u8> {
    let mut v = itxt("k", false, "", "", "");
    v.push(0xff);
    v
}

#[test]
fn damage_outside_the_image_is_a_warning() {
    let (img, _) = small();
    let text = || (*b"tEXt", named("Title", b"x"));
    // a bad CRC on a text chunk
    let c = chunks(&img, false, 0, 99, vec![], vec![], vec![text()]);
    let (mut f, _) = assemble(&c);
    let t = pos(&c, b"tEXt");
    f[t + 8] ^= 0x20;
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings[0].to_string(), format!("bad CRC in chunk tEXt at byte {t}"));
    assert!(d.meta.text.is_empty());
    assert_eq!(d.raster.to_bytes(), expected(&img, false).1);
    assert_eq!(err_of(&f, &strict()), format!("bad CRC in chunk tEXt at byte {t}"));

    let cases: Vec<(Chunks, Chunks, Chunks, &str)> = vec![
        (vec![], vec![], vec![(*b"gAMA", vec![0, 0, 177, 143])], "chunk gAMA is in the wrong place"),
        (
            vec![(*b"gAMA", vec![0, 0, 177, 143]), (*b"gAMA", vec![0, 1, 134, 160])],
            vec![],
            vec![],
            "more than one gAMA chunk",
        ),
        (vec![], vec![], vec![(*b"zTXt", named("k", &[0, 1, 2, 3]))], "bad compressed data in chunk zTXt"),
        (vec![], vec![(*b"tRNS", vec![0, 1])], vec![], "chunk tRNS has the wrong length"),
        (vec![], vec![], vec![(*b"tIME", vec![7, 234, 13, 1, 0, 0, 0])], "tIME has a date or time out of range"),
        (vec![], vec![], vec![(*b"iTXt", bad_utf8())], "iTXt is not UTF-8"),
    ];
    for (pre, mid, post, msg) in cases {
        let c = chunks(&img, false, 0, 99, pre, mid, post);
        let f = assemble(&c).0;
        let d = png::decode(&f, &DecodeOptions::default()).unwrap();
        assert!(d.warnings.len() == 1 && d.warnings[0].message.starts_with(msg), "{:?}", d.warnings);
        assert_eq!(d.raster.to_bytes(), expected(&img, false).1);
        assert!(err_of(&f, &strict()).starts_with(msg));
    }
    let gm = png::decode(
        &assemble(&chunks(
            &img,
            false,
            0,
            99,
            vec![(*b"gAMA", vec![0, 0, 177, 143]), (*b"gAMA", vec![0, 1, 134, 160])],
            vec![],
            vec![],
        ))
        .0,
        &DecodeOptions::default(),
    )
    .unwrap();
    assert_eq!(gm.meta.gamma, Some(45455), "the first one is kept");

    // data after IEND
    let (mut f, _) = assemble(&chunks(&img, false, 0, 99, vec![], vec![], vec![]));
    let end = f.len();
    f.extend([1, 2, 3]);
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.trailing_bytes, 3);
    assert_eq!(d.warnings[0].to_string(), format!("data after the IEND chunk at byte {end}"));
    assert_eq!(err_of(&f, &strict()), format!("data after the IEND chunk at byte {end}"));

    // more image data than the image needs, and empty IDAT chunks
    let mut raw = raw_data(&img, false, 0);
    raw.extend([0u8; 40]);
    let mut c = chunks(&img, false, 0, 99, vec![], vec![], vec![]);
    let i = c.iter().position(|x| &x.0 == b"IDAT").unwrap();
    c[i].1 = zlib(&raw);
    c.insert(i, (*b"IDAT", vec![]));
    c.insert(i + 2, (*b"IDAT", vec![]));
    let f = assemble(&c).0;
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.starts_with("too much image data in chunk IDAT"));
    assert_eq!(d.raster.to_bytes(), expected(&img, false).1);
    assert!(err_of(&f, &strict()).starts_with("too much image data"));
    // the same in pieces of any size, even when the stream past the image is also broken
    let mut broken = c.clone();
    let z = &mut broken[i + 1].1;
    let n = z.len();
    z[n - 1] ^= 1;
    let fb = assemble(&broken).0;
    for f in [&f, &fb] {
        let whole = png::decode(f, &DecodeOptions::default()).unwrap();
        for size in [1, 2, 3, 5, 8, 13, 34] {
            let p = in_pieces(f, size, &DecodeOptions::default()).unwrap();
            assert_eq!((&p.raster, &p.warnings), (&whole.raster, &whole.warnings), "pieces of {size}");
        }
    }
    let c = chunks(&img, false, 0, 7, vec![], vec![(*b"IDAT", vec![])], vec![]);
    let d = png::decode(&assemble(&c).0, &DecodeOptions::default()).unwrap();
    assert!(d.warnings.is_empty());
}

#[test]
fn limits_are_enforced() {
    let (img, c) = small();
    let lim = |l: Limits| DecodeOptions { limits: l, ..DecodeOptions::default() };
    let f = assemble(&c).0;
    let e = png::decode(&f, &lim(Limits { max_width: 5, ..Limits::default() })).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert_eq!(e.to_string(), "image is wider or taller than the limits allow at byte 8");
    let mut huge = c.clone();
    huge[0].1 = ihdr(1 << 20, 1 << 20, 8, 2, false);
    let e = png::decode(&assemble(&huge).0, &DecodeOptions::default()).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::Limit, Some(8)));

    let c = chunks(&img, false, 0, 99, vec![], vec![], vec![(*b"tEXt", named("Title", &[b'a'; 30]))]);
    let f = assemble(&c).0;
    let e = png::decode(&f, &lim(Limits { max_chunk: 20, ..Limits::default() })).unwrap_err();
    assert_eq!(e.to_string(), format!("chunk tEXt is larger than the limits allow at byte {}", pos(&c, b"tEXt")));
    let mut zt = vec![0u8];
    zt.extend(zlib(&[b'z'; 5000]));
    let c = chunks(&img, false, 0, 99, vec![], vec![], vec![(*b"zTXt", named("k", &zt))]);
    let e = png::decode(&assemble(&c).0, &lim(Limits { max_metadata: 1000, ..Limits::default() })).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    assert!(e.message.starts_with("metadata is larger than the limits allow"));
    let lean = DecodeOptions { keep_metadata: false, ..lim(Limits { max_metadata: 1000, ..Limits::default() }) };
    assert!(png::decode(&assemble(&c).0, &lean).is_ok(), "metadata not kept is not counted");
}

#[test]
fn animated_files_give_their_default_image() {
    let (img, _) = small();
    let mut actl = 2u32.to_be_bytes().to_vec();
    actl.extend(0u32.to_be_bytes());
    let fctl = vec![0u8; 26];
    let c = chunks(
        &img,
        false,
        0,
        99,
        vec![(*b"acTL", actl)],
        vec![(*b"fcTL", fctl.clone())],
        vec![(*b"fcTL", fctl), (*b"fdAT", vec![0, 0, 0, 2, 1, 2, 3])],
    );
    let f = assemble(&c).0;
    assert!(png::probe(&f).unwrap().animated);
    let d = png::decode(&f, &DecodeOptions::default()).unwrap();
    assert!(d.header.animated);
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.warnings[0].message, "animated PNG: only the default image was read");
    assert!(d.meta.png_chunks.is_empty());
    assert_eq!(d.raster.to_bytes(), expected(&img, false).1);
    assert!(png::decode(&f, &strict()).is_ok(), "not an error even when strict");
}

#[test]
fn probe_and_reader() {
    let img = gen_img(33, 7, 0, 4, 2, false);
    let f = file(&img, true, -1);
    let h = png::probe(&f).unwrap();
    assert_eq!(
        (h.width, h.height, h.color_type, h.bit_depth, h.interlaced, h.animated),
        (33, 7, ColorType::Grey, 4, true, false)
    );
    assert_eq!(png::probe(&f[..33]).unwrap(), h, "only the header is needed");
    assert_eq!(png::probe(&f[..20]).unwrap_err().to_string(), "file ends inside chunk IHDR at byte 20");
    let mut bad = f.clone();
    bad[20] ^= 1;
    assert_eq!(png::probe(&bad).unwrap_err().to_string(), "bad CRC in chunk IHDR at byte 8");
    assert_eq!(png::probe(b"GIF89a").unwrap_err().to_string(), "not a PNG file at byte 0");

    let a = png::decode(&f, &DecodeOptions::default()).unwrap();
    let b = png::decode_reader(std::io::Cursor::new(&f), &DecodeOptions::default()).unwrap();
    assert_eq!(a.raster, b.raster);
    assert_eq!(a.header, b.header);
    let mut dec = PngDecoder::new(&DecodeOptions::default());
    dec.feed(&f[..10]).unwrap();
    assert!(dec.header().is_none());
    dec.feed(&f[10..40]).unwrap();
    assert_eq!(dec.header().unwrap().width, 33);
    assert!(!dec.is_done());
    let mut bad = f.clone();
    bad[0] = 1;
    let mut dec = PngDecoder::new(&DecodeOptions::default());
    assert!(dec.feed(&bad).is_err());
    assert!(dec.feed(b"more").is_err(), "errors are sticky");
}

/// Bits written least significant first, as DEFLATE packs them.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code, most significant bit first.
    fn code(&mut self, v: u32, n: u32) {
        self.put(v.reverse_bits() >> (32 - n), n);
    }

    fn done(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// A zlib stream of `raw` in one stored block, followed by a fixed block copying from too far back.
fn zlib_then_far_copy(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01, 0x00];
    z.extend((raw.len() as u16).to_le_bytes());
    z.extend((!(raw.len() as u16)).to_le_bytes());
    z.extend(raw);
    let mut b = Bits::default();
    b.put(1, 1);
    b.put(1, 2);
    b.code(1, 7); // length 3
    b.code(20, 5); // distance 1025 ..
    b.put(0, 9);
    b.code(0, 7); // end of block
    z.extend(b.done());
    z.extend([0, 0, 0, 0]);
    z
}

#[test]
fn a_bad_row_before_a_later_stream_error_is_reported_however_the_data_is_fed() {
    // found by the decode_png fuzz target: fed whole, the inflater reported the stream error first and the
    // bytes of the last rows were lost, so the bad row was never seen
    let rgb = gen_img(6, 5, 2, 8, 4, false);
    let mut pal = gen_img(6, 5, 3, 8, 5, false);
    pal.palette.truncate(4);
    for (i, p) in pal.px.iter_mut().enumerate() {
        p[0] = if i == 29 { 9 } else { (i % 4) as u16 };
    }
    let d = DecodeOptions::default();
    for (img, row) in [(&rgb, "bad filter type 7"), (&pal, "palette index 9 is past the end of the palette")] {
        let mut raw = raw_data(img, false, 0);
        if img.ct == 2 {
            let last = raw.len() - (1 + 6 * 3);
            raw[last] = 7;
        }
        let mut bad_sum = zlib(&raw);
        *bad_sum.last_mut().unwrap() ^= 1;
        for z in [bad_sum, zlib_then_far_copy(&raw)] {
            let mut c = chunks(img, false, 0, 1 << 20, vec![], vec![], vec![]);
            let at = c.iter().position(|x| &x.0 == b"IDAT").unwrap();
            c[at].1 = z;
            let f = assemble(&c).0;
            let whole = err_of(&f, &d);
            assert!(whole.starts_with(row), "{whole}");
            for size in 1..=97 {
                let e = in_pieces(&f, size, &d).map(|_| ()).unwrap_err().to_string();
                assert_eq!(e, whole, "pieces of {size}");
            }
        }
    }
}

#[test]
fn a_stream_error_comes_before_a_later_bad_crc() {
    // found by the decode_png fuzz target after the inflater began returning bytes before an error: a bad zlib
    // checksum in an IDAT chunk whose own CRC is bad too gives the checksum error however the file is fed
    let f = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x10, 0x00, 0x00, 0x00, 0x03, 0x08, 0x00, 0x00, 0x00, 0x00, 0xbf, 0xda, 0xd0, 0x88, 0x00, 0x00, 0x00,
        0x3e, 0x49, 0x44, 0x41, 0x54, 0x78, 0x5e, 0x01, 0x33, 0x00, 0xcc, 0xff, 0x01, 0x10, 0x82, 0xe3, 0x22, 0x09,
        0xc5, 0x60, 0xbc, 0x16, 0xe0, 0xe9, 0x2f, 0xf5, 0x21, 0x00, 0x22, 0x02, 0xd4, 0x2a, 0xe0, 0xf4, 0x05, 0x4a,
        0x90, 0x01, 0xea, 0xfd, 0x13, 0x29, 0xe6, 0x0d, 0x1a, 0xce, 0x01, 0x95, 0xfd, 0x1c, 0x14, 0x88, 0x49, 0x44,
        0xf2, 0xf2, 0x8a, 0x14, 0x10, 0xe5, 0x08, 0x8c, 0xba, 0x2b, 0xa1, 0x16, 0x13, 0x8e, 0xc8, 0x32, 0x1b, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let d = DecodeOptions::default();
    let whole = err_of(&f, &d);
    assert!(whole.starts_with("bad image data: the zlib checksum does not match"), "{whole}");
    for size in 1..=f.len() {
        assert_eq!(in_pieces(&f, size, &d).map(|_| ()).unwrap_err().to_string(), whole, "pieces of {size}");
    }
}
