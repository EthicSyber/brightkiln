//! TIFF JPEG reading (compression 7): strips and tiles of abbreviated JPEG streams with shared JPEGTables, every
//! photometric interpretation, cut and short frames, warnings, refused variants and files made by libtiff. The
//! pixels are checked against our own JPEG decoder reading each strip or tile made standalone (bit-identical).

mod jpeg_writer;
#[path = "support/tiff_fix.rs"]
mod tiff_fix;

use brightkiln::imaging::jpeg::{self, CmykOutput, JpegColor};
use brightkiln::imaging::tiff::{self, DecodeOptions};
use brightkiln::imaging::ErrorKind;
use jpeg_writer::{app14, encode, jfif, Color, Spec};
use tiff_fix::{page, Page, LE, V};

/// Splits a JPEG file into its tables (SOI, DQT and DHT segments, EOI) and the rest (an abbreviated stream).
fn abbreviate(f: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (mut tables, mut image) = (vec![0xFF, 0xD8], vec![0xFF, 0xD8]);
    let mut i = 2;
    loop {
        let m = f[i + 1];
        if m == 0xDA {
            image.extend(&f[i..]);
            break;
        }
        let n = u16::from_be_bytes([f[i + 2], f[i + 3]]) as usize + 2;
        if m == 0xDB || m == 0xC4 {
            tables.extend(&f[i..i + n]);
        } else {
            image.extend(&f[i..i + n]);
        }
        i += n;
    }
    tables.extend([0xFF, 0xD9]);
    (tables, image)
}

/// A strip or tile made a standalone JPEG file: the tables spliced in front, plus an APP14 transform-0 segment
/// for RGB pages (so the standalone file means RGB too).
fn standalone(tables: Option<&[u8]>, unit: &[u8], rgb: bool) -> Vec<u8> {
    let mut f = vec![0xFF, 0xD8];
    if rgb {
        let (m, b) = app14(0);
        jpeg_writer::seg(&mut f, m, &b);
    }
    if let Some(t) = tables {
        let end = if t.ends_with(&[0xFF, 0xD9]) { t.len() - 2 } else { t.len() };
        f.extend(&t[2..end]);
    }
    f.extend(&unit[2..]);
    f
}

fn jopts() -> jpeg::DecodeOptions {
    jpeg::DecodeOptions { cmyk: CmykOutput::Keep, apply_orientation: false, ..jpeg::DecodeOptions::default() }
}

/// The page our JPEG decoder gives, unit by unit made standalone: (bytes, units whose frame was cut).
fn expected(
    tables: Option<&[u8]>,
    units: &[Vec<u8>],
    (w, h): (usize, usize),
    (uw, uh): (usize, usize),
    photometric: u16,
) -> (Vec<u8>, usize) {
    let across = w.div_ceil(uw);
    let mut out = Vec::new();
    let mut cut = 0;
    for (k, u) in units.iter().enumerate() {
        let d = jpeg::decode(&standalone(tables, u, photometric == 2), &jopts()).unwrap();
        let r = &d.raster;
        let bpp = r.format().bytes_per_pixel();
        if out.is_empty() {
            out = vec![0u8; w * h * bpp];
        }
        let (x0, y0) = ((k % across) * uw, (k / across) * uh);
        let (cw, ch) = (uw.min(w - x0), uh.min(h - y0));
        assert!(r.width() as usize >= cw && r.height() as usize >= ch);
        if r.width() as usize > cw || r.height() as usize > ch {
            cut += 1;
        }
        let px = r.to_bytes();
        for y in 0..ch {
            let src = y * r.width() as usize * bpp;
            let dst = ((y0 + y) * w + x0) * bpp;
            out[dst..dst + cw * bpp].copy_from_slice(&px[src..src + cw * bpp]);
        }
    }
    if photometric == 0 {
        out.iter_mut().for_each(|v| *v = 255 - *v);
    }
    (out, cut)
}

/// One case: how the page is stored.
#[derive(Clone)]
struct Case {
    color: Color,
    photometric: u16,
    hv: Vec<(usize, usize)>,
}

fn spp(c: Color) -> u16 {
    c.comps() as u16
}

/// Units of a `w` x `h` page (strips of `uh` rows, or `uw` x `uh` tiles), each a frame of `fw(k)` x `fh(k)`.
struct Made {
    page: Page,
    tables: Option<Vec<u8>>,
    units: Vec<Vec<u8>>,
}

fn make(
    c: &Case,
    (w, h): (usize, usize),
    (uw, uh): (usize, usize),
    tiled: bool,
    shared: bool,
    full_last: bool,
) -> Made {
    let across = w.div_ceil(uw);
    let down = h.div_ceil(uh);
    let mut units = Vec::new();
    let mut tables = None;
    for k in 0..across * down {
        let y0 = (k / across) * uh;
        // tiles are coded at full size; strips at their rows (or the full rows per strip when `full_last`)
        let fh = if tiled || full_last { uh } else { uh.min(h - y0) };
        let fw = if tiled { uw } else { w };
        let mut s = Spec::new(fw, fh, c.color);
        s.hv = c.hv.clone();
        s.std_tables = true;
        s.seed = 11 + k as u64;
        s.kind = k as u32;
        let f = encode(&s).file;
        if shared {
            let (t, image) = abbreviate(&f);
            tables = Some(t);
            units.push(image);
        } else {
            units.push(f);
        }
    }
    let mut p = page(w as u32, h as u32, 8, spp(c.color), c.photometric).short(259, 7);
    p = if tiled { p.long(322, uw as u32).long(323, uh as u32) } else { p.long(278, uh as u32) };
    p.tiled = tiled;
    if c.photometric == 6 {
        let (ch, cv) = (c.hv[0].0 / c.hv[1].0, c.hv[0].1 / c.hv[1].1);
        p = p.tag(530, V::Short(vec![ch as u16, cv as u16]));
    }
    if let Some(t) = &tables {
        p = p.tag(347, V::Undef(t.clone()));
    }
    p.units = units.clone();
    Made { page: p, tables, units }
}

fn cases() -> Vec<Case> {
    let one = |n| vec![(1, 1); n];
    vec![
        Case { color: Color::Plain, photometric: 6, hv: vec![(2, 2), (1, 1), (1, 1)] },
        Case { color: Color::Plain, photometric: 6, hv: vec![(2, 1), (1, 1), (1, 1)] },
        Case { color: Color::Plain, photometric: 6, hv: one(3) },
        // RGB pages: the stream says nothing (or RGB by ids); the tag decides
        Case { color: Color::Plain, photometric: 2, hv: one(3) },
        Case { color: Color::RgbIds, photometric: 2, hv: one(3) },
        Case { color: Color::Grey, photometric: 1, hv: one(1) },
        Case { color: Color::Grey, photometric: 0, hv: one(1) },
        Case { color: Color::CmykPlain, photometric: 5, hv: one(4) },
        Case { color: Color::CmykApp14, photometric: 5, hv: one(4) },
        Case { color: Color::Ycck, photometric: 5, hv: vec![(2, 2), (1, 1), (1, 1), (2, 2)] },
    ]
}

#[test]
fn strips_and_tiles_match_standalone_decodes() {
    let (w, h) = (37usize, 29usize);
    let mut cut = 0;
    for c in cases() {
        for (unit, tiled) in [((w, 16), false), ((w, 8), false), ((16, 16), true), ((32, 16), true)] {
            for shared in [true, false] {
                for full_last in [false, true] {
                    let m = make(&c, (w, h), unit, tiled, shared, full_last);
                    if shared {
                        // abbreviated streams: the tables are only in JPEGTables
                        assert!(!m.units[0].windows(2).any(|x| x == [0xFF, 0xDB]));
                    }
                    let f = LE.build(&[m.page]);
                    let d = tiff::decode(&f, &DecodeOptions::default())
                        .unwrap_or_else(|e| panic!("{:?} {} {unit:?}: {e}", c.color, c.photometric));
                    assert!(d.warnings.is_empty(), "{:?}: {:?}", c.color, d.warnings);
                    let (want, n) = expected(m.tables.as_deref(), &m.units, (w, h), unit, c.photometric);
                    cut += n;
                    assert_eq!(d.raster.to_bytes(), want, "{:?} {} {unit:?} shared {shared}", c.color, c.photometric);
                    let mode = d.raster.format().mode;
                    let want_mode = match c.photometric {
                        0 | 1 => brightkiln::imaging::Mode::Grey,
                        5 => brightkiln::imaging::Mode::Cmyk,
                        _ => brightkiln::imaging::Mode::Rgb,
                    };
                    assert_eq!(mode, want_mode);
                }
            }
        }
    }
    assert!(cut > 0, "no frame was cut");
}

#[test]
fn the_tags_decide_the_colours() {
    // a stream with ids 1, 2, 3 and no marking means YCbCr on its own; on an RGB page it is RGB
    let c = Case { color: Color::Plain, photometric: 2, hv: vec![(1, 1); 3] };
    let m = make(&c, (24, 16), (24, 16), false, true, false);
    let tables = m.tables.clone().unwrap();
    let f = LE.build(&[m.page]);
    let d = tiff::decode(&f, &DecodeOptions::default()).unwrap();
    let alone = jpeg::decode(&standalone(Some(&tables), &m.units[0], false), &jopts()).unwrap();
    assert_eq!(alone.header.color, JpegColor::YCbCr);
    assert_ne!(d.raster.to_bytes(), alone.raster.to_bytes());
    let as_rgb = jpeg::decode(&standalone(Some(&tables), &m.units[0], true), &jopts()).unwrap();
    assert_eq!(as_rgb.header.color, JpegColor::Rgb);
    assert_eq!(d.raster.to_bytes(), as_rgb.raster.to_bytes());

    // CMYK pages are ink: inverted (Adobe) data is turned back, plain data kept (checked against the writer's
    // float reference, as ink)
    for (color, transform) in [(Color::CmykPlain, None), (Color::CmykApp14, Some(0))] {
        let c = Case { color, photometric: 5, hv: vec![(1, 1); 4] };
        let m = make(&c, (16, 8), (16, 8), false, true, false);
        let alone = jpeg::decode(&standalone(m.tables.as_deref(), &m.units[0], false), &jopts()).unwrap();
        assert_eq!(alone.header.color_transform, transform);
        let d = tiff::decode(&LE.build(&[m.page]), &DecodeOptions::default()).unwrap();
        let mut s = Spec::new(16, 8, color);
        (s.std_tables, s.seed) = (true, 11);
        let (ink, _) = jpeg_writer::reference(&s, &encode(&s), false);
        let worst = d.raster.to_bytes().iter().zip(&ink).map(|(&a, &b)| (a as i32 - b).abs()).max().unwrap();
        assert!(worst <= 1, "{color:?}: {worst}");
    }
}

#[test]
fn colour_and_subsampling_warnings() {
    // a JFIF stream on an RGB page: one warning for the page, at the PhotometricInterpretation tag
    let c = Case { color: Color::Plain, photometric: 2, hv: vec![(1, 1); 3] };
    let mut m = make(&c, (24, 32), (24, 8), false, true, false);
    for u in &mut m.page.units {
        let (mk, b) = jfif(0, 1, 1);
        let mut v = vec![0xFF, 0xD8];
        jpeg_writer::seg(&mut v, mk, &b);
        v.extend(&u[2..]);
        *u = v;
    }
    let units = m.page.units.clone();
    let f = LE.build(&[m.page]);
    let d = tiff::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert!(d.warnings[0].message.contains("taken as RGB"), "{}", d.warnings[0]);
    let at = d.warnings[0].offset.unwrap() as usize;
    assert_eq!(u16::from_le_bytes([f[at], f[at + 1]]), 262);
    let (want, _) = expected(m.tables.as_deref(), &units, (24, 32), (24, 8), 2);
    assert_eq!(d.raster.to_bytes(), want);
    assert_eq!(
        tiff::decode(&f, &DecodeOptions { strict: true, ..DecodeOptions::default() }).unwrap_err(),
        d.warnings[0]
    );

    // 2 x 2 frames on a page tagged (1, 1)
    let c = Case { color: Color::Plain, photometric: 6, hv: vec![(2, 2), (1, 1), (1, 1)] };
    let mut m = make(&c, (24, 32), (24, 16), false, true, false);
    m.page = m.page.tag(530, V::Short(vec![1, 1]));
    let f = LE.build(&[m.page]);
    let d = tiff::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.warnings.len(), 1, "{:?}", d.warnings);
    assert!(d.warnings[0].message.contains("YCbCrSubsampling tag (1, 1)"), "{}", d.warnings[0]);
    let at = d.warnings[0].offset.unwrap() as usize;
    assert_eq!(u16::from_le_bytes([f[at], f[at + 1]]), 530);
    let (want, _) = expected(m.tables.as_deref(), &m.units, (24, 32), (24, 16), 6);
    assert_eq!(d.raster.to_bytes(), want);
}

#[test]
fn frame_sizes_and_damage() {
    let build = |frames: &[(usize, usize)], rps: usize| {
        let mut s0 = Spec::new(8, 8, Color::Grey);
        s0.std_tables = true;
        let (tables, _) = abbreviate(&encode(&s0).file);
        let units: Vec<Vec<u8>> = frames
            .iter()
            .enumerate()
            .map(|(k, &(fw, fh))| {
                let mut s = Spec::new(fw, fh, Color::Grey);
                s.std_tables = true;
                s.seed = k as u64 + 3;
                abbreviate(&encode(&s).file).1
            })
            .collect();
        let mut p = page(13, (rps * frames.len()) as u32, 8, 1, 1).short(259, 7).long(278, rps as u32);
        p = p.tag(347, V::Undef(tables.clone()));
        p.units = units.clone();
        (LE.build(&[p]), tables, units)
    };
    let partial = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    // a frame larger than the strip, up to its size rounded up to whole MCUs, is cut; more is refused
    let (f, t, u) = build(&[(13, 8), (16, 8)], 8);
    let d = tiff::decode(&f, &DecodeOptions::default()).unwrap();
    let (want, cut) = expected(Some(&t), &u, (13, 16), (13, 8), 1);
    assert_eq!((d.raster.to_bytes(), cut), (want, 1));
    let (f, _, _) = build(&[(13, 8), (17, 8)], 8);
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "TIFF strip 1's JPEG frame (17 x 8) is larger than the strip (13 x 8)");
    let (f, _, _) = build(&[(13, 8), (13, 9)], 8);
    assert!(tiff::decode(&f, &DecodeOptions::default()).unwrap_err().message.contains("(13 x 9) is larger"));
    // a short frame keeps its rows; a narrow one its columns
    let (f, t, u) = build(&[(13, 8), (13, 5)], 8);
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "TIFF strip 1 holds only 5 of its 8 rows");
    let d = tiff::decode(&f, &partial).unwrap();
    assert_eq!(d.warnings, vec![e]);
    let one = jpeg::decode(&standalone(Some(&t), &u[1], false), &jopts()).unwrap().raster.to_bytes();
    let px = d.raster.to_bytes();
    assert_eq!(&px[8 * 13..13 * 13], &one[..]);
    assert!(px[13 * 13..].iter().all(|&v| v == 0));
    let (f, t, u) = build(&[(13, 8), (10, 8)], 8);
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "TIFF strip 1's JPEG frame is only 10 pixels wide, not 13");
    let d = tiff::decode(&f, &partial).unwrap();
    assert_eq!(d.warnings, vec![e]);
    let one = jpeg::decode(&standalone(Some(&t), &u[1], false), &jopts()).unwrap().raster.to_bytes();
    let px = d.raster.to_bytes();
    for y in 0..8 {
        assert_eq!(&px[(8 + y) * 13..(8 + y) * 13 + 10], &one[y * 10..y * 10 + 10]);
        assert!(px[(8 + y) * 13 + 10..(9 + y) * 13].iter().all(|&v| v == 0));
    }

    // damaged entropy-coded data: the error is at a byte inside the strip
    let (mut f, _, u) = build(&[(13, 8), (13, 8)], 8);
    let at = find(&f, &u[1]);
    let sos = at + find(&u[1], &[0xFF, 0xDA]);
    for b in &mut f[sos + 14..at + u[1].len()] {
        *b = 0xFF;
    }
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert!(e.message.starts_with("TIFF strip 1: "), "{e}");
    let o = e.offset.unwrap() as usize;
    assert!(o >= at && o <= at + u[1].len(), "{e}, strip at {at}");
    let d = tiff::decode(&f, &partial).unwrap();
    assert!(!d.warnings.is_empty());
    assert!(d.warnings.iter().all(|w| w.message.starts_with("TIFF strip 1: ")), "{:?}", d.warnings);

    // damaged tables: the error is inside the JPEGTables value
    let (mut f, t, _) = build(&[(13, 8)], 8);
    let ta = find(&f, &t);
    let dqt = ta + find(&t, &[0xFF, 0xDB]);
    f[dqt + 4] = 0x50; // table precision 5
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    let o = e.offset.unwrap() as usize;
    assert!(e.message.starts_with("TIFF strip 0: "), "{e}");
    assert!(o >= ta && o < ta + t.len(), "{e}, tables at {ta}");

    // a strip that is not JPEG at all
    let mut p = page(16, 8, 8, 1, 1).short(259, 7).long(278, 8);
    p.units = vec![b"not a jpeg".to_vec()];
    let f = LE.build(&[p]);
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Format);
    assert!(e.message.starts_with("TIFF strip 0: not a JPEG file"), "{e}");
    assert!(tiff::decode(&f, &partial).unwrap().raster.to_bytes().iter().all(|&v| v == 0));
}

fn find(h: &[u8], n: &[u8]) -> usize {
    h.windows(n.len()).position(|w| w == n).unwrap()
}

#[test]
fn refused_variants_name_their_tag() {
    let tag_of = |f: &[u8]| {
        let e = tiff::decode(f, &DecodeOptions::default()).unwrap_err();
        let o = e.offset.unwrap() as usize;
        (e.clone(), u16::from_le_bytes([f[o], f[o + 1]]))
    };
    let unit = |color: Color| {
        let mut s = Spec::new(8, 8, color);
        s.std_tables = true;
        encode(&s).file
    };
    // 12-bit
    let mut s = Spec::new(8, 8, Color::Grey);
    s.precision = 12;
    let mut p = page(8, 8, 8, 1, 1).short(259, 7).long(278, 8);
    p.units = vec![encode(&s).file];
    let f = LE.build(&[p]);
    let e = tiff::decode(&f, &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "TIFF strip 0 holds 12-bit JPEG data; only 8-bit is read");
    let mut p = page(8, 8, 12, 1, 1).short(259, 7);
    p.units = vec![encode(&s).file];
    let (e, t) = tag_of(&LE.build(&[p]));
    assert!(e.message.contains("12-bit") && t == 258, "{e}");
    // extra samples, planar, palette
    let mut p = page(8, 8, 8, 4, 2).short(259, 7).short(338, 2);
    p.units = vec![unit(Color::Plain)];
    let (e, t) = tag_of(&LE.build(&[p]));
    assert!(e.message.contains("extra samples") && t == 338, "{e}");
    let mut p = page(8, 8, 8, 3, 6).short(259, 7).short(284, 2);
    p.units = vec![unit(Color::Grey); 3];
    let (e, t) = tag_of(&LE.build(&[p]));
    assert!(e.message.contains("planar JPEG") && t == 284, "{e}");
    let mut p = page(8, 8, 8, 1, 3).short(259, 7).tag(320, V::Short(vec![0; 768]));
    p.units = vec![unit(Color::Grey)];
    let (e, t) = tag_of(&LE.build(&[p]));
    assert!(e.message.contains("palette") && t == 262, "{e}");
    // a frame with the wrong number of components
    let mut p = page(8, 8, 8, 3, 2).short(259, 7);
    p.units = vec![unit(Color::Grey)];
    let e = tiff::decode(&LE.build(&[p]), &DecodeOptions::default()).unwrap_err();
    assert_eq!(e.message, "TIFF strip 0 holds JPEG data with 1 components; the page has 3");
}

// ---- files made by libtiff (Pillow and tiffcp, libjpeg's encoder) ----

type MadeJpeg = (&'static str, &'static [u8], u16, (usize, usize), (usize, usize), bool, &'static [(usize, usize)]);

include!("support/tiff_libtiff_jpeg.rs");

#[test]
fn files_made_by_libtiff() {
    for &(name, file, photometric, (to, tn), unit, _tiled, units) in LIBTIFF_JPEG {
        let d = tiff::decode(file, &DecodeOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(d.warnings.is_empty(), "{name}: {:?}", d.warnings);
        let tables = &file[to..to + tn];
        let units: Vec<Vec<u8>> = units.iter().map(|&(o, n)| file[o..o + n].to_vec()).collect();
        let (w, h) = (d.raster.width() as usize, d.raster.height() as usize);
        let (want, _) = expected(Some(tables), &units, (w, h), unit, photometric);
        assert_eq!(d.raster.to_bytes(), want, "{name}");
    }
}

/// `image` (tiff 0.9, with another JPEG decoder) reads grey and RGB JPEG pages, though not YCbCr, CMYK or
/// CCITT ones: its pixels are within 1 of ours (another inverse DCT).
#[test]
fn image_reads_grey_and_rgb_pages_alike() {
    let mut n = 0;
    for &(name, file, photometric, ..) in LIBTIFF_JPEG {
        if !matches!(photometric, 1 | 2) {
            continue;
        }
        let theirs = image::load_from_memory_with_format(file, image::ImageFormat::Tiff).unwrap();
        let ours = tiff::decode(file, &DecodeOptions::default()).unwrap().raster.to_bytes();
        assert_eq!(theirs.as_bytes().len(), ours.len(), "{name}");
        let worst = ours.iter().zip(theirs.as_bytes()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "{name}: {worst}");
        n += 1;
    }
    assert_eq!(n, 3);
}
