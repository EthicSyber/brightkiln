//! Speed and size of the second set of codecs (BMP, QOI, TIFF and WebP so far) on a 6-megapixel image:
//! `cargo test --release --no-default-features --test imaging_codecs_bench -- --ignored --nocapture`.
//! Each row gives decode and encode times (best of 3, ms) and the file size against the raw pixels (TIFF rows:
//! decode of a file made by the tests' own encoders, encode and size with `tiff::encode` in the same layout, and
//! the test-made file's size in brackets; the JPEG row is decode only; the first two WebP lossless rows decode
//! files made by the tests' own VP8L writer, the "enc" rows encode with `webp::encode` at its default effort and
//! decode that file; the lossy rows decode files made by the tests' own VP8 writer, the second with a
//! VP8L-compressed ALPH chunk, then our encoder's at quality 75, on all threads and on one, with the FNV-1a of
//! the decoded pixels). The GIF rows: one 6-megapixel frame, and animations on a 6-megapixel canvas of 8
//! frames (the whole picture, then 7 tiles of 1000 x 1000 from it moving across the canvas), decoded with
//! `gif::decode_animated` and written with `gif::encode_animated` (sizes against the frames' raw pixels); the
//! compose row makes all 8 canvases of the art animation. The APNG and animated WebP rows write and read the same
//! two animations with `png::encode_animated` / `decode_animated` and `webp::encode_animated` / `decode_animated`
//! (default options: PNG reduced and DEFLATE level 3, WebP lossless at effort 6, and WebP lossy at quality 75);
//! these rows (also run alone by `animation_layouts`) write each animation, and the photo one given as its 8 whole
//! canvases, with the frames as given and then optimized (`FrameLayout`), with the file's size in bytes, against
//! the as-given file, and its FNV-1a.
//!
//! `batch_speed` (its own test, run by the same command): a folder of 64 images of 2 to 4 MP (PNG, JPEG from the
//! tests' JPEG writer and lossless WebP in turn, made untimed) through AutoOrient, Resize LongEdge 1600 and
//! Sharpen, written as PNG for PNG and JPEG inputs and lossless WebP for WebP inputs (`OutputFormat::ByInput`):
//! the batch with 1 thread and with all threads, and the same steps called by hand in a loop (1 thread, and all
//! threads per operation). Every output file is checked to be the same as the hand loop's.

mod jpeg_writer;
#[path = "support/tiff_fix.rs"]
mod tiff_fix;
#[path = "support/webp_fix.rs"]
mod webp_fix;
#[path = "support/webp_vp8_fix.rs"]
mod webp_vp8_fix;

use brightkiln::imaging::{
    self, bmp, gif, jpeg, png, qoi, tiff, webp, AnimFrame, AnimatedRaster, ComposeOptions, Delay, Depth, FrameLayout,
    Mode, OpenOptions, PixelFormat, Raster,
};
use std::time::Instant;

use brightkiln::imaging::batch::{Batch, FolderInput, Input, Output, OutputFolder, OutputFormat, Pipeline, Size, Step};
use brightkiln::imaging::filter::{FilterOptions, Sharpen};
use brightkiln::imaging::resample::{self, Resize};
use brightkiln::imaging::{EncodeOptions, Format, ImageMeta};
use std::path::Path;

const W: u32 = 3000;
const H: u32 = 2000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Smooth gradients with a little noise, like a photo.
fn photo(alpha: bool) -> Raster {
    let mut rng = Rng(7);
    let ch = if alpha { 4 } else { 3 };
    let mut b = Vec::with_capacity((W * H) as usize * ch);
    for y in 0..H {
        for x in 0..W {
            let n = (rng.next() % 9) as i32 - 4;
            for c in [x * 255 / W, y * 255 / H, (x + y) * 127 / (W + H) + 64] {
                b.push((c as i32 + n).clamp(0, 255) as u8);
            }
            if alpha {
                b.push(if (x / 300 + y / 200).is_multiple_of(3) { 255 } else { (x % 256) as u8 });
            }
        }
    }
    Raster::from_bytes(W, H, if alpha { PixelFormat::RGBA8 } else { PixelFormat::RGB8 }, &b).unwrap()
}

/// 200 colours in blocks with dithered noise, like flat art with a palette.
fn art() -> Raster {
    let mut rng = Rng(9);
    let idx: Vec<u8> = (0..W * H)
        .map(|i| {
            let (x, y) = (i % W, i / W);
            ((x / 40 + y / 30 * 7 + (rng.next() % 3)) % 200) as u8
        })
        .collect();
    let mut r = Raster::from_bytes(W, H, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    r.set_palette((0..200u32).map(|i| [(i * 37) as u8, (i * 11) as u8, (255 - i) as u8, 255]).collect()).unwrap();
    r
}

/// An 8-frame animation on the whole picture: `r`, then 7 tiles of 1000 x 1000 cut from it, moving.
fn animation(r: &Raster) -> AnimatedRaster {
    let mut a = AnimatedRaster::new(W, H);
    a.frames.push(AnimFrame::new(r.clone(), Delay::from_ms(100)));
    let bpp = r.format().bytes_per_pixel();
    for k in 0..7u32 {
        let (sx, sy) = (k * 250, (k * 140) % 1000);
        let (x, y) = (2000 - k * 280, k * 150);
        let mut buf = vec![0u8; 1000 * 1000 * bpp];
        let rect = brightkiln::Rect { x: sx as i32, y: sy as i32, w: 1000, h: 1000 };
        r.read_rect(rect, r.format(), &mut buf, 1000 * bpp).unwrap();
        let mut t = Raster::from_bytes(1000, 1000, r.format(), &buf).unwrap();
        if r.format().mode == Mode::Indexed {
            t.set_palette(r.palette().to_vec()).unwrap();
        }
        a.frames.push(AnimFrame { x, y, ..AnimFrame::new(t, Delay::from_ms(100)) });
    }
    a
}

/// An animation row: decode and encode times, and the size against the frames' raw pixels.
fn arow(name: &str, a: &AnimatedRaster, o: &gif::EncodeOptions) {
    let file = gif::encode_animated(a, o).unwrap();
    let e = best(|| {
        gif::encode_animated(a, o).unwrap();
    });
    let d = best(|| {
        gif::decode_animated(&file, &gif::DecodeOptions::default()).unwrap();
    });
    let raw: u64 = a.frames.iter().map(|f| f.raster.byte_size()).sum();
    let pct = file.len() as f64 / raw as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  encode {e:8.1}  size {pct:6.1}%");
}

/// The same animation given as its 8 whole composed canvases.
fn whole(a: &AnimatedRaster) -> AnimatedRaster {
    let pics: Vec<(Raster, Delay)> =
        a.canvases(&ComposeOptions::default()).unwrap().map(|c| (c.unwrap(), Delay::from_ms(100))).collect();
    AnimatedRaster::from_canvases(pics, false).unwrap()
}

/// Rows for one animation written with each frame layout: as given (the bytes before 4j3), then optimized
/// (sizes in bytes too, against the as-given size, and each file's FNV-1a).
fn layout_rows(
    name: &str,
    a: &AnimatedRaster,
    enc: impl Fn(&AnimatedRaster, FrameLayout) -> Vec<u8>,
    dec: impl Fn(&[u8]),
) {
    let raw: u64 = a.frames.iter().map(|f| f.raster.byte_size()).sum();
    let mut given = 0;
    for (l, what) in [(FrameLayout::AsGiven, "as given"), (FrameLayout::Optimized, "optimized")] {
        let file = enc(a, l);
        let e = best(|| {
            enc(a, l);
        });
        let d = best(|| dec(&file));
        if l == FrameLayout::AsGiven {
            given = file.len();
        }
        let pct = file.len() as f64 / raw as f64 * 100.0;
        let vs = file.len() as f64 / given as f64 * 100.0;
        let h = file.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3));
        println!(
            "  {:38} decode {d:8.1}  encode {e:8.1}  size {pct:6.1}%  {:>9} bytes ({vs:5.1}%)  {h:016x}",
            format!("{name}, {what}"),
            file.len()
        );
    }
}

/// The APNG rows: each animation, and the photo one given as whole canvases, with both frame layouts.
fn apng_layouts(art_anim: &AnimatedRaster, photo_anim: &AnimatedRaster) {
    let pe = png::EncodeOptions::default();
    let pd = png::DecodeOptions::default();
    let pdec = |f: &[u8]| {
        png::decode_animated(f, &pd).unwrap();
    };
    let co = ComposeOptions::default();
    let last = |a: &AnimatedRaster| a.compose_frame(7, &co).unwrap();
    println!("APNG (frames as given, then optimized)");
    let pl = |a: &AnimatedRaster, frame_layout| {
        png::encode_animated(a, &png::EncodeOptions { frame_layout, ..pe.clone() }).unwrap()
    };
    let photo_whole = whole(photo_anim);
    for (name, a) in [("anim, palette art", art_anim), ("anim, photo", photo_anim), ("photo, 8 canvases", &photo_whole)]
    {
        layout_rows(&format!("apng, {name}"), a, pl, pdec);
        let f = pl(a, FrameLayout::Optimized);
        assert_eq!(last(&png::decode_animated(&f, &pd).unwrap().animation), last(a));
    }
}

/// The animated WebP rows: lossless (each animation, and the photo one as whole canvases) and lossy (quality 75:
/// the photo one, and as whole canvases), with both frame layouts.
fn webp_layouts(art_anim: &AnimatedRaster, photo_anim: &AnimatedRaster) {
    let wd = webp::DecodeOptions::default();
    let wdec = |f: &[u8]| {
        webp::decode_animated(f, &wd).unwrap();
    };
    let co = ComposeOptions { over: imaging::OverMath::Libwebp, ..ComposeOptions::default() };
    let last = |a: &AnimatedRaster| a.compose_frame(7, &co).unwrap();
    let photo_whole = whole(photo_anim);
    println!("WebP animated, lossless (frames as given, then optimized)");
    let wl = |a: &AnimatedRaster, frame_layout| {
        webp::encode_animated(a, &webp::EncodeOptions { frame_layout, ..Default::default() }).unwrap()
    };
    for (name, a) in [("anim, palette art", art_anim), ("anim, photo", photo_anim), ("photo, 8 canvases", &photo_whole)]
    {
        layout_rows(&format!("webp, {name}"), a, wl, wdec);
        let f = wl(a, FrameLayout::Optimized);
        assert_eq!(last(&webp::decode_animated(&f, &wd).unwrap().animation), last(a));
    }
    println!("WebP animated, lossy quality 75 (frames as given, then optimized)");
    let wy = |a: &AnimatedRaster, frame_layout| {
        let o = webp::EncodeOptions { lossy: Some(webp::LossyOptions::default()), frame_layout, ..Default::default() };
        webp::encode_animated(a, &o).unwrap()
    };
    for (name, a) in [("anim, photo", photo_anim), ("photo, 8 canvases", &photo_whole)] {
        layout_rows(&format!("lossy, {name}"), a, wy, wdec);
    }
}

/// The best of three runs, in milliseconds.
fn best(f: impl Fn()) -> f64 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn row(name: &str, r: &Raster, enc: impl Fn(&Raster) -> Vec<u8>, dec: impl Fn(&[u8])) {
    let file = enc(r);
    let e = best(|| {
        enc(r);
    });
    let d = best(|| dec(&file));
    let pct = file.len() as f64 / r.byte_size() as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  encode {e:8.1}  size {pct:6.1}%");
}

/// An 8-bit RGB TIFF of `r`: `comp` (1, 5, 8 or 32773), the horizontal predictor when `pred`, strips of 32
/// rows or 256 x 256 tiles.
fn tiff_file(r: &Raster, comp: u16, pred: bool, tiled: bool) -> Vec<u8> {
    use tiff_fix::*;
    let (w, h) = (r.width() as usize, r.height() as usize);
    let px = r.to_bytes();
    let (units, rb) = if tiled { (tiles(&px, w, h, 3, 256, 256), 256 * 3) } else { (strips(&px, w * 3, 32), w * 3) };
    let mut p = page(w as u32, h as u32, 8, 3, 2).short(259, comp).short(317, if pred { 2 } else { 1 });
    p = if tiled { p.long(322, 256).long(323, 256) } else { p.long(278, 32) };
    p.tiled = tiled;
    p.units = units
        .into_iter()
        .map(|u| {
            let u = if pred { hpredict(LE, &u, rb, 3, 8) } else { u };
            match comp {
                5 => lzw(&u),
                8 => deflate(&u),
                32773 => packbits(&u),
                _ => u,
            }
        })
        .collect();
    LE.build(&[p])
}

/// A 1-bit text-like page of `W` x `H` as Group 4, in strips of 128 rows, and the grey raster it reads as.
fn g4_file() -> (Vec<u8>, Raster) {
    use tiff_fix::*;
    let rows = text_rows(W as usize, H as usize, &mut tiff_fix::Rng(5));
    let mut p = page(W, H, 1, 1, 0).short(259, 4).long(278, 128);
    p.units = rows.chunks(128).map(|c| fax(c, FaxKind::G4 { eofb: true }).data).collect();
    let grey: Vec<u8> = rows.iter().flat_map(|r| r.iter().map(|&b| if b { 0 } else { 255 })).collect();
    let fmt = PixelFormat { mode: Mode::Grey, depth: Depth::U8, space: imaging::ColorSpace::Srgb };
    (LE.build(&[p]), Raster::from_bytes(W, H, fmt, &grey).unwrap())
}

/// A `W` x `H` YCbCr (2 x 2) JPEG page in strips of 64 rows with shared tables (the test-side JPEG writer's
/// smooth synthetic content).
fn jpeg_tiff_file() -> Vec<u8> {
    use jpeg_writer::{encode, Color, Spec};
    use tiff_fix::*;
    let mut tables = Vec::new();
    let mut p = page(W, H, 8, 3, 6).short(259, 7).long(278, 64).tag(530, V::Short(vec![2, 2]));
    for k in 0..H.div_ceil(64) {
        let mut s = Spec::new(W as usize, 64.min(H - k * 64) as usize, Color::Plain);
        s.hv = vec![(2, 2), (1, 1), (1, 1)];
        s.std_tables = true;
        s.quality = 25;
        s.seed = k as u64;
        let f = encode(&s).file;
        // tables (DQT, DHT) out to JPEGTables
        let (mut t, mut img) = (vec![0xFF, 0xD8], vec![0xFF, 0xD8]);
        let mut i = 2;
        while f[i + 1] != 0xDA {
            let n = u16::from_be_bytes([f[i + 2], f[i + 3]]) as usize + 2;
            if matches!(f[i + 1], 0xDB | 0xC4) { &mut t } else { &mut img }.extend(&f[i..i + n]);
            i += n;
        }
        img.extend(&f[i..]);
        t.extend([0xFF, 0xD9]);
        tables = t;
        p.units.push(img);
    }
    LE.build(&[p.tag(347, V::Undef(tables))])
}

/// A TIFF row: decode of the test-made `file`, encode with `enc` (whose result is `ours`), both sizes.
fn trow(name: &str, r: &Raster, file: &[u8], ours: &[u8], enc: impl Fn() -> Vec<u8>, dec: impl Fn(&[u8])) {
    let d = best(|| dec(file));
    let e = best(|| {
        enc();
    });
    let pct = |n: usize| n as f64 / r.byte_size() as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  encode {e:8.1}  size {:6.1}% ({:.1}%)", pct(ours.len()), pct(file.len()));
}

/// A decode-only row.
fn drow(name: &str, r: &Raster, file: &[u8], dec: impl Fn(&[u8])) {
    let d = best(|| dec(file));
    let pct = file.len() as f64 / r.byte_size() as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  {:15}  size {pct:6.1}%", "");
}

/// A lossy WebP decode row: all threads (the default), one thread, and the FNV-1a of the decoded pixels (the
/// same on every thread count, checked).
fn lrow(name: &str, r: &Raster, file: &[u8]) {
    let o1 = webp::DecodeOptions { threads: 1, ..Default::default() };
    let px = webp::decode(file, &o1).unwrap().raster.to_bytes();
    assert_eq!(webp::decode(file, &Default::default()).unwrap().raster.to_bytes(), px);
    let h = px.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3));
    let d = best(|| {
        webp::decode(file, &Default::default()).unwrap();
    });
    let d1 = best(|| {
        webp::decode(file, &o1).unwrap();
    });
    let pct = file.len() as f64 / r.byte_size() as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  1 thread {d1:7.1}  size {pct:6.1}%  {h:016x}");
}

/// The animation rows alone: `-- --ignored --nocapture animation_layouts`.
#[test]
#[ignore]
fn animation_layouts() {
    let (rgb, ix) = (photo(false), art());
    let (art_anim, photo_anim) = (animation(&ix), animation(&rgb));
    apng_layouts(&art_anim, &photo_anim);
    webp_layouts(&art_anim, &photo_anim);
}

#[test]
#[ignore]
fn codecs_speed_and_size() {
    println!("{W} x {H} ({:.1} MP); best of 3, ms", (W * H) as f64 / 1e6);
    let (rgb, rgba, ix) = (photo(false), photo(true), art());
    let bo = bmp::DecodeOptions::default();
    let be = bmp::EncodeOptions::default();
    println!("BMP");
    row(
        "24-bit (photo RGB)",
        &rgb,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    row(
        "32-bit (photo RGBA)",
        &rgba,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    row(
        "8-bit palette (art)",
        &ix,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    println!("QOI");
    let qo = qoi::DecodeOptions::default();
    row(
        "RGB (photo)",
        &rgb,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    row(
        "RGBA (photo)",
        &rgba,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    row(
        "RGB (art, expanded)",
        &ix,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    println!("TIFF (8-bit RGB photo)");
    let to = tiff::DecodeOptions::default();
    use tiff::{Compression, EncodeLayout, EncodeOptions};
    let strips = EncodeLayout::StripRows(32);
    let tiles = EncodeLayout::Tiles { width: 256, height: 256 };
    for (name, comp, pred, tiled, compression, layout) in [
        ("none, strips", 1, false, false, Compression::None, strips),
        ("LZW + predictor, strips", 5, true, false, Compression::Lzw, strips),
        ("Deflate + predictor, strips", 8, true, false, Compression::Deflate, strips),
        ("PackBits, strips", 32773, false, false, Compression::PackBits, strips),
        ("LZW + predictor, tiles", 5, true, true, Compression::Lzw, tiles),
    ] {
        let f = tiff_file(&rgb, comp, pred, tiled);
        assert_eq!(tiff::decode(&f, &to).unwrap().raster, rgb);
        let eo = EncodeOptions { compression, layout, ..EncodeOptions::default() };
        let ours = tiff::encode(&rgb, &Default::default(), &eo).unwrap();
        assert_eq!(tiff::decode(&ours, &to).unwrap().raster, rgb);
        trow(
            name,
            &rgb,
            &f,
            &ours,
            || tiff::encode(&rgb, &Default::default(), &eo).unwrap(),
            |f| {
                tiff::decode(f, &to).unwrap();
            },
        );
    }
    let (g4, bilevel) = g4_file();
    assert_eq!(tiff::decode(&g4, &to).unwrap().raster, bilevel);
    let eo = EncodeOptions {
        compression: Compression::Group4,
        layout: EncodeLayout::StripRows(128),
        ..EncodeOptions::default()
    };
    let ours = tiff::encode(&bilevel, &Default::default(), &eo).unwrap();
    assert_eq!(tiff::decode(&ours, &to).unwrap().raster, bilevel);
    trow(
        "CCITT G4, text (1-bit)",
        &bilevel,
        &g4,
        &ours,
        || tiff::encode(&bilevel, &Default::default(), &eo).unwrap(),
        |f| {
            tiff::decode(f, &to).unwrap();
        },
    );
    let jt = jpeg_tiff_file();
    assert_eq!(tiff::decode(&jt, &to).unwrap().raster.format().mode, Mode::Rgb);
    drow("JPEG YCbCr 2x2, strips", &rgb, &jt, |f| {
        tiff::decode(f, &to).unwrap();
    });
    // ours with JPEG compression (4k1): quality 75, 4:2:0, the tables shared by the page
    for (name, layout) in [("JPEG q75, strips (ours)", strips), ("JPEG q75, tiles (ours)", tiles)] {
        let eo = EncodeOptions { compression: Compression::Jpeg, layout, ..EncodeOptions::default() };
        let ours = tiff::encode(&rgb, &Default::default(), &eo).unwrap();
        assert_eq!(tiff::decode(&ours, &to).unwrap().raster.format(), rgb.format());
        trow(
            name,
            &rgb,
            &ours,
            &ours,
            || tiff::encode(&rgb, &Default::default(), &eo).unwrap(),
            |f| {
                tiff::decode(f, &to).unwrap();
            },
        );
    }
    println!("JPEG lossless (ours, 4k2b)");
    let jd = jpeg::DecodeOptions::default();
    let rows = [
        ("predictor 1 (left)", 1, jpeg::Coding::Huffman),
        ("predictor 4 (a + b - c)", 4, jpeg::Coding::Huffman),
        ("predictor 7 (mean)", 7, jpeg::Coding::Huffman),
        ("predictor 1, arithmetic", 1, jpeg::Coding::Arithmetic),
    ];
    for (name, predictor, coding) in rows {
        let o = jpeg::EncodeOptions {
            lossless: Some(jpeg::Lossless { predictor, point_transform: 0 }),
            coding,
            ..jpeg::EncodeOptions::default()
        };
        assert_eq!(jpeg::decode(&jpeg::encode(&rgb, &Default::default(), &o).unwrap(), &jd).unwrap().raster, rgb);
        row(
            name,
            &rgb,
            |r| jpeg::encode(r, &Default::default(), &o).unwrap(),
            |f| {
                jpeg::decode(f, &jd).unwrap();
            },
        );
    }
    println!("WebP lossless");
    let wo = webp::DecodeOptions::default();
    let lz = webp_fix::Lz::Greedy { window: 1 << 16, tries: 4, min: 3 };
    let photo_opts = webp_fix::Opts {
        transforms: vec![
            webp_fix::T::SubtractGreen,
            webp_fix::T::Predictor { bits: 4, modes: webp_fix::Modes::Cycle(vec![11, 1, 2, 12, 13, 7, 5]) },
            webp_fix::T::Color { bits: 5, k: (3, 250, 9) },
        ],
        main: webp_fix::Entropy { cache_bits: 10, lz, ..Default::default() },
        groups: Some(webp_fix::Groups { bits: 6, index: (0..12).collect() }),
        alpha: false,
        ..Default::default()
    };
    let px: Vec<u32> = rgb
        .to_bytes()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| 0xFF00_0000 | u32::from_be_bytes([0, p[0], p[1], p[2]]))
        .collect();
    let f = webp_fix::simple(&webp_fix::vp8l(&webp_fix::Img { w: W, h: H, px }, &photo_opts).0);
    assert_eq!(webp::decode(&f, &wo).unwrap().raster, rgb);
    drow("lossless, photo (RGB)", &rgb, &f, |f| {
        webp::decode(f, &wo).unwrap();
    });
    let art_opts = webp_fix::Opts {
        transforms: vec![webp_fix::T::Palette],
        main: webp_fix::Entropy { cache_bits: 0, lz, ..Default::default() },
        alpha: false,
        ..Default::default()
    };
    let rgba_art = ix.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    let px: Vec<u32> =
        rgba_art.to_bytes().as_chunks::<4>().0.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
    let f = webp_fix::simple(&webp_fix::vp8l(&webp_fix::Img { w: W, h: H, px }, &art_opts).0);
    let d = webp::decode(&f, &wo).unwrap();
    assert_eq!(d.raster.format().mode, Mode::Indexed);
    assert_eq!(d.raster.convert(PixelFormat::RGBA8, &Default::default()).unwrap(), rgba_art);
    drow("lossless, palette art", &ix, &f, |f| {
        webp::decode(f, &wo).unwrap();
    });
    // our own encoder at its default effort (the decode column reads its files)
    let we = webp::EncodeOptions::default();
    let wenc = |r: &Raster| webp::encode(r, &imaging::ImageMeta::default(), &we).unwrap();
    row("lossless enc, photo (RGB)", &rgb, wenc, |f| {
        webp::decode(f, &wo).unwrap();
    });
    row("lossless enc, palette art", &ix, wenc, |f| {
        webp::decode(f, &wo).unwrap();
    });
    println!("WebP lossy");
    let img = |r: &Raster| {
        let b = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
        let px = b.as_chunks::<4>().0.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
        webp_fix::Img { w: W, h: H, px }
    };
    let eo = webp_vp8_fix::EncOpts { q: 4, segments: true, ..Default::default() };
    let (payload, rec, _) = webp_vp8_fix::write(&webp_vp8_fix::encode(&img(&rgb), &eo));
    let want = webp_vp8_fix::rgb(&rec, true);
    let f = webp_vp8_fix::lossy(&payload);
    assert_eq!(webp::decode(&f, &wo).unwrap().raster.to_bytes(), want);
    lrow("lossy, photo (RGB)", &rgb, &f);
    let a: Vec<u8> = rgba.to_bytes().iter().skip(3).step_by(4).copied().collect();
    let al = webp_vp8_fix::alph(&a, W, H, 1, 1, 0, &webp_fix::Opts::default());
    let f = webp_vp8_fix::lossy_alpha(&payload, &al, W, H);
    assert_eq!(webp::decode(&f, &wo).unwrap().raster.to_bytes(), webp_vp8_fix::with_alpha(&want, &a));
    lrow("lossy + ALPH, photo (RGBA)", &rgba, &f);
    // our encoder's files (quality 75, effort 4), the profile's `lossy_decode_ours`
    let lo = webp::EncodeOptions { lossy: Some(webp::LossyOptions::default()), ..Default::default() };
    let f = webp::encode(&rgb, &ImageMeta::default(), &lo).unwrap();
    lrow("lossy, ours q75 (RGB)", &rgb, &f);
    let f = webp::encode(&rgba, &ImageMeta::default(), &lo).unwrap();
    lrow("lossy, ours q75 (RGBA)", &rgba, &f);
    println!("GIF");
    let go = gif::EncodeOptions::default();
    let gd = gif::DecodeOptions::default();
    let f = gif::encode(&ix, &Default::default(), &go).unwrap();
    assert_eq!(gif::decode(&f, &gd).unwrap().raster.to_bytes(), ix.to_bytes());
    row(
        "still, palette art",
        &ix,
        |r| gif::encode(r, &Default::default(), &go).unwrap(),
        |f| {
            gif::decode(f, &gd).unwrap();
        },
    );
    let art_anim = animation(&ix);
    let file = gif::encode_animated(&art_anim, &go).unwrap();
    let back = gif::decode_animated(&file, &gd).unwrap().animation;
    let co = ComposeOptions::default();
    let last = |a: &AnimatedRaster| a.compose_frame(7, &co).unwrap();
    assert_eq!(last(&back), last(&art_anim));
    arow("anim, palette art", &art_anim, &go);
    arow("anim, photo (quantized)", &animation(&rgb), &go);
    let c = best(|| {
        let mut n = 0;
        for c in art_anim.canvases(&co).unwrap() {
            c.unwrap();
            n += 1;
        }
        assert_eq!(n, 8);
    });
    println!("  {:28} {c:8.1}", "compose 8 canvases (art)");
    let photo_anim = animation(&rgb);
    apng_layouts(&art_anim, &photo_anim);
    webp_layouts(&art_anim, &photo_anim);
    println!("PNG default, for comparison");
    let pe = png::EncodeOptions::default();
    let po = png::DecodeOptions::default();
    row(
        "RGB (photo)",
        &rgb,
        |r| png::encode(r, &pe).unwrap(),
        |f| {
            png::decode(f, &po).unwrap();
        },
    );
    println!("imaging::decode (format detection + the codec)");
    let f = qoi::encode(&rgb).unwrap();
    let o = OpenOptions::default();
    let d = best(|| {
        imaging::decode(&f, &o).unwrap();
    });
    println!("  {:28} decode {d:8.1}", "QOI RGB (photo)");
}

/// A photo-like picture of `w` x `h` (gradients, noise and a few hard edges).
fn photo_sized(w: u32, h: u32, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let mut b = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = (rng.next() % 9) as i32 - 4;
            let edge = if (x / 97 + y / 61 + seed as u32).is_multiple_of(5) { 60 } else { 0 };
            for c in [x * 255 / w, y * 255 / h, (x + y) * 127 / (w + h) + 64] {
                b.push((c as i32 + n + edge).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGB8, &b).unwrap()
}

/// The bench folder: 64 files of 2 to 4 MP, PNG, JPEG and lossless WebP in turn.
fn batch_folder(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for k in 0..64u32 {
        let (w, h) = (1700 + (k * 53) % 700, 1200 + (k * 37) % 500);
        let file = match k % 3 {
            0 => png::encode(&photo_sized(w, h, k as u64 + 1), &png::EncodeOptions::default()).unwrap(),
            1 => {
                let mut s = jpeg_writer::Spec::new(w as usize, h as usize, jpeg_writer::Color::Plain);
                s.hv = vec![(2, 2), (1, 1), (1, 1)];
                s.quality = 80;
                s.seed = k as u64;
                jpeg_writer::encode(&s).file
            }
            _ => webp::encode(&photo_sized(w, h, k as u64 + 1), &ImageMeta::default(), &webp::EncodeOptions::default())
                .unwrap(),
        };
        let ext = ["png", "jpg", "webp"][(k % 3) as usize];
        std::fs::write(dir.join(format!("img{k:02}.{ext}")), file).unwrap();
    }
}

fn batch_steps() -> Pipeline {
    Pipeline::new()
        .then(Step::AutoOrient)
        .then(Step::Resize { size: Size::LongEdge(1600), only_shrink: false, options: Default::default() })
        .then(Step::Sharpen(Sharpen::default()))
}

fn batch_format() -> OutputFormat {
    // WebP writing is lossless (lossy comes in 4i).
    let lossless = EncodeOptions::WebP(webp::EncodeOptions::default());
    OutputFormat::ByInput { map: vec![(Format::WebP, lossless)], fallback: EncodeOptions::Png(Default::default()) }
}

/// The same work by hand: read, the three steps, encode, write.
fn by_hand(input: &Path, out: &Path, threads: usize) {
    let fo = FilterOptions { threads, ..FilterOptions::default() };
    let open = OpenOptions { apply_orientation: false, threads, ..OpenOptions::default() };
    let mut names: Vec<_> = std::fs::read_dir(input).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    for p in names {
        let d = imaging::decode(&std::fs::read(&p).unwrap(), &open).unwrap();
        let (r, meta): (Raster, ImageMeta) = imaging::auto_orient(&d.raster, &d.meta).unwrap();
        let (w, h) = Size::LongEdge(1600).resolve(r.width(), r.height()).unwrap();
        let r = resample::resize(&r, w, h, &Resize { base: fo.clone(), ..Resize::default() }).unwrap();
        let r = imaging::filter::sharpen(&r, &Sharpen { base: fo.clone(), ..Sharpen::default() }).unwrap();
        let webp = p.extension().is_some_and(|e| e == "webp");
        let enc = match webp {
            true => EncodeOptions::WebP(webp::EncodeOptions { threads, ..Default::default() }),
            false => EncodeOptions::Png(Default::default()),
        };
        let file = imaging::encode(&r, &meta, &enc).unwrap();
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        std::fs::write(out.join(format!("{stem}.{}", if webp { "webp" } else { "png" })), file).unwrap();
    }
}

#[test]
#[ignore]
fn batch_speed() {
    let tmp = std::env::temp_dir().join(format!("bk_batch_bench_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (input, out, hand) = (tmp.join("in"), tmp.join("out"), tmp.join("hand"));
    batch_folder(&input);
    let all = imaging::Runner::new(0).threads();
    println!(
        "Batch: 64 images of 2 to 4 MP (PNG, JPEG, lossless WebP), AutoOrient, LongEdge 1600, Sharpen; best of 3, ms"
    );
    let batch = |threads: usize| {
        let _ = std::fs::remove_dir_all(&out);
        let mut b =
            Batch { format: batch_format(), ..Batch::new(batch_steps(), Output::Folder(OutputFolder::new(&out))) };
        b.inputs.push(Input::Folder(FolderInput::new(&input)));
        let r = b.run(&imaging::batch::RunOptions { threads, ..Default::default() });
        assert_eq!(r.totals.done, 64, "{}", r.summary());
    };
    let hand_loop = |threads: usize| {
        let _ = std::fs::remove_dir_all(&hand);
        std::fs::create_dir_all(&hand).unwrap();
        by_hand(&input, &hand, threads);
    };
    for (name, f) in [
        ("batch, 1 thread".to_owned(), Box::new(|| batch(1)) as Box<dyn Fn()>),
        (format!("batch, all threads ({all})"), Box::new(|| batch(0))),
        ("by hand, 1 thread".to_owned(), Box::new(|| hand_loop(1))),
        ("by hand, all threads per op".to_owned(), Box::new(|| hand_loop(0))),
    ] {
        let t = best(&f);
        println!("  {name:28} {t:9.1}");
    }
    // The batch's files are the hand loop's, byte for byte.
    batch(0);
    let mut names: Vec<_> = std::fs::read_dir(&hand).unwrap().map(|e| e.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names.len(), 64);
    for n in names {
        assert!(std::fs::read(out.join(&n)).unwrap() == std::fs::read(hand.join(&n)).unwrap(), "{n:?}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
