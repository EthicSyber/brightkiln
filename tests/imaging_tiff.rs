//! TIFF reading: every layout, sample type, compression and predictor; pages; metadata; cross-checks with
//! `image`; damage and limits. The files are built here (`Fix`), with small encoders of our own.

#[path = "support/tiff_fix.rs"]
mod tiff_fix;

use brightkiln::imaging::tiff::{self, Compression, DecodeOptions, Layout, Photometric, Predictor};
use brightkiln::imaging::{
    self, ColorSpace, Density, DensityUnit, Depth, ErrorKind, Format, Limits, Mode, OpenOptions, Orientation,
    PixelFormat,
};
use tiff_fix::*;

/// Sets the inline value of `tag` in the first directory of a little-endian classic file.
fn patch_tag(f: &mut [u8], tag: u16, v: u32) {
    let at = u32::from_le_bytes(f[4..8].try_into().unwrap()) as usize;
    let n = u16::from_le_bytes([f[at], f[at + 1]]) as usize;
    let e = (0..n).map(|i| at + 2 + i * 12).find(|&e| u16::from_le_bytes([f[e], f[e + 1]]) == tag).unwrap();
    f[e + 8..e + 12].copy_from_slice(&v.to_le_bytes());
}

fn dec(f: &[u8]) -> tiff::Decoded {
    tiff::decode(f, &DecodeOptions::default()).unwrap()
}

fn dec_err(f: &[u8]) -> brightkiln::imaging::ImagingError {
    tiff::decode(f, &DecodeOptions::default()).unwrap_err()
}

fn u16s_ne(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

fn f32s_ne(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

// ---- tests ----

#[test]
fn grey_depths_and_both_ways_up() {
    let (w, h) = (13u32, 5u32);
    let mut rng = Rng(1);
    for bits in [1u32, 2, 4, 8, 16] {
        let max = (1u64 << bits) - 1;
        let s: Vec<u32> = (0..w * h).map(|_| (rng.next() as u64 % (max + 1)) as u32).collect();
        for fx in [LE, BE, BIG_LE, BIG_BE] {
            for white_is_zero in [false, true] {
                let data = fx.pack(&s, w as usize, bits);
                let mut p = page(w, h, bits as u16, 1, !white_is_zero as u16).short(259, 1).long(278, 2);
                let rb = (w * bits).div_ceil(8) as usize;
                p.units = strips(&data, rb, 2);
                let f = fx.build(&[p]);
                let d = dec(&f);
                // `image` reads the 8 and 16-bit ones
                if bits >= 8 {
                    assert_eq!(theirs(&f).unwrap(), d.raster.to_bytes(), "image disagrees: {bits}-bit");
                }
                let v = |x: u32| if white_is_zero { max as u32 - x } else { x };
                let want: Vec<u8> = if bits == 16 {
                    u16s_ne(&s.iter().map(|&x| v(x) as u16).collect::<Vec<_>>())
                } else {
                    s.iter().map(|&x| (v(x) * (255 / max as u32)) as u8).collect()
                };
                let depth = if bits == 16 { Depth::U16 } else { Depth::U8 };
                assert_eq!(d.raster.format(), PixelFormat { mode: Mode::Grey, depth, space: ColorSpace::Srgb });
                assert_eq!(d.raster.to_bytes(), want, "bits {bits}, wiz {white_is_zero}, be {}", fx.be);
                assert_eq!(d.header.big_tiff, fx.big);
                assert_eq!(d.header.layout, Layout::Strips { rows_per_strip: 2 });
                assert!(d.warnings.is_empty());
            }
        }
    }
}

/// What `image` reads from a TIFF file, as native-order sample bytes (`None` when it cannot read it).
fn theirs(f: &[u8]) -> Option<Vec<u8>> {
    use image::DynamicImage;
    let i = image::load_from_memory_with_format(f, image::ImageFormat::Tiff).ok()?;
    Some(match &i {
        DynamicImage::ImageLuma16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageLumaA16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageRgb16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageRgba16(i) => u16s_ne(i.as_raw()),
        DynamicImage::ImageRgb32F(i) => f32s_ne(i.as_raw()),
        DynamicImage::ImageRgba32F(i) => f32s_ne(i.as_raw()),
        other => other.as_bytes().to_vec(),
    })
}

#[test]
fn every_compression_and_predictor_against_image() {
    let (w, h) = (37u32, 29u32);
    let mut rng = Rng(7);
    // smooth data so the predictors matter
    let mut cases = Vec::new();
    for (spp, bits) in [(1u16, 8u32), (1, 16), (3, 8), (3, 16), (4, 8), (4, 16)] {
        let n = (w * h) as usize * spp as usize;
        let s: Vec<u32> = (0..n)
            .map(|i| {
                let x = (i / spp as usize) as u32 % w;
                let base = (x * 7 + (i as u32 % spp as u32) * 50) % (1 << bits.min(16));
                (base + rng.next() % 3) % (1 << bits)
            })
            .collect();
        cases.push((spp, bits, s));
    }
    let mut checked = 0;
    for (spp, bits, s) in &cases {
        for fx in [LE, BE, BIG_LE] {
            for (comp, pred) in [(1u16, 1u16), (5, 1), (5, 2), (8, 2), (32946, 1), (32773, 1)] {
                let raw = fx.pack(s, (w * *spp as u32) as usize, *bits);
                let rb = (w * *spp as u32 * bits / 8) as usize;
                let rps = 4;
                let units: Vec<Vec<u8>> = strips(&raw, rb, rps)
                    .into_iter()
                    .map(|u| {
                        let u = if pred == 2 { hpredict(fx, &u, rb, *spp as usize, *bits) } else { u };
                        match comp {
                            5 => lzw(&u),
                            8 | 32946 => deflate(&u),
                            32773 => packbits(&u),
                            _ => u,
                        }
                    })
                    .collect();
                let photometric = if *spp == 1 { 1 } else { 2 };
                let mut p =
                    page(w, h, *bits as u16, *spp, photometric).short(259, comp).short(317, pred).long(278, rps as u32);
                if *spp == 4 {
                    p = p.short(338, 2);
                }
                p.units = units;
                let f = fx.build(&[p]);
                let d = dec(&f);
                assert!(d.warnings.is_empty(), "{:?}", d.warnings);
                let want: Vec<u8> = if *bits == 16 {
                    u16s_ne(&s.iter().map(|&v| v as u16).collect::<Vec<_>>())
                } else {
                    s.iter().map(|&v| v as u8).collect()
                };
                assert_eq!(d.raster.to_bytes(), want, "spp {spp} bits {bits} comp {comp} pred {pred} be {}", fx.be);
                // `image` (the tiff crate) reads these too
                if let Some(tb) = theirs(&f) {
                    assert_eq!(tb, want, "image disagrees: spp {spp} bits {bits} comp {comp} pred {pred}");
                    checked += 1;
                }
            }
        }
    }
    // every one of them was cross-checked
    assert_eq!(checked, 6 * 3 * 6);
}

#[test]
fn old_style_lzw_is_read() {
    let (w, h) = (40u32, 6u32);
    let data: Vec<u8> = (0..w * h).map(|i| (i % 40 / 3) as u8).collect();
    let enc = lzw_with(&data, false);
    // what makes it old style
    assert!(enc[0] == 0 && enc[1] & 1 == 1);
    let mut p = page(w, h, 8, 1, 1).short(259, 5);
    p.units = vec![enc];
    assert_eq!(dec(&LE.build(&[p])).raster.to_bytes(), data);
}

#[test]
fn tiles_planar_and_fill_order() {
    let (w, h) = (45u32, 21u32);
    let mut rng = Rng(3);
    let rgb: Vec<u8> = (0..w * h * 3).map(|_| rng.next() as u8).collect();
    for fx in [LE, BE, BIG_BE] {
        // tiles, chunky, LZW + predictor
        let (tw, th) = (16usize, 16usize);
        let mut p = page(w, h, 8, 3, 2).short(259, 5).short(317, 2).long(322, tw as u32).long(323, th as u32);
        p.tiled = true;
        p.units = tiles(&rgb, w as usize, h as usize, 3, tw, th)
            .into_iter()
            .map(|t| lzw(&hpredict(fx, &t, tw * 3, 3, 8)))
            .collect();
        let f = fx.build(&[p]);
        let d = dec(&f);
        assert_eq!(d.header.layout, Layout::Tiles { width: 16, height: 16 });
        assert_eq!(d.raster.to_bytes(), rgb);
        assert_eq!(theirs(&f).unwrap(), rgb, "image disagrees on tiles");
        // planar strips: each sample in its own plane, Deflate
        let mut p = page(w, h, 8, 3, 2).short(259, 8).short(284, 2).long(278, 8);
        let mut units = Vec::new();
        for c in 0..3 {
            let plane: Vec<u8> = rgb.iter().skip(c).step_by(3).copied().collect();
            units.extend(strips(&plane, w as usize, 8).into_iter().map(|s| deflate(&s)));
        }
        p.units = units;
        let f = fx.build(&[p]);
        let d = dec(&f);
        assert!(d.header.planar);
        assert_eq!(d.raster.to_bytes(), rgb);
        // (`image` does not read planar files)
        // planar tiles with the predictor
        let mut p = page(w, h, 8, 3, 2).short(259, 5).short(284, 2).short(317, 2).long(322, 32).long(323, 16);
        p.tiled = true;
        let mut units = Vec::new();
        for c in 0..3 {
            let plane: Vec<u8> = rgb.iter().skip(c).step_by(3).copied().collect();
            units.extend(
                tiles(&plane, w as usize, h as usize, 1, 32, 16).into_iter().map(|t| lzw(&hpredict(fx, &t, 32, 1, 8))),
            );
        }
        p.units = units;
        assert_eq!(dec(&fx.build(&[p])).raster.to_bytes(), rgb);
    }
    // FillOrder 2 on 1-bit data
    let bits: Vec<u32> = (0..w * h).map(|_| rng.next() & 1).collect();
    let data = LE.pack(&bits, w as usize, 1);
    let mut p = page(w, h, 1, 1, 1).short(266, 2);
    p.units = vec![data.iter().map(|b| b.reverse_bits()).collect()];
    let d = dec(&LE.build(&[p]));
    assert!(d.header.fill_order_reversed);
    assert_eq!(d.raster.to_bytes(), bits.iter().map(|&b| b as u8 * 255).collect::<Vec<_>>());
}

#[test]
fn floats_with_both_predictors() {
    let (w, h) = (19u32, 7u32);
    let vals: Vec<f32> = (0..w * h * 3).map(|i| (i as f32 * 0.37).sin() * 4.0 + 0.5).collect();
    for fx in [LE, BE] {
        let raw: Vec<u8> = vals.iter().flat_map(|v| fx.u32b(v.to_bits())).collect();
        let rb = (w * 12) as usize;
        for pred in [1u16, 2, 3] {
            let mut p = page(w, h, 32, 3, 2).short(259, 8).short(317, pred).tag(339, V::Short(vec![3; 3])).long(278, 3);
            let units: Vec<Vec<u8>> = (0..h as usize)
                .collect::<Vec<_>>()
                .chunks(3)
                .map(|rows| {
                    let (a, b) = (rows[0], rows[rows.len() - 1] + 1);
                    let u = match pred {
                        2 => hpredict(fx, &raw[a * rb..b * rb], rb, 3, 32),
                        3 => fpredict(&vals[a * w as usize * 3..b * w as usize * 3], w as usize * 3, 3),
                        _ => raw[a * rb..b * rb].to_vec(),
                    };
                    deflate(&u)
                })
                .collect();
            p.units = units;
            let f = fx.build(&[p]);
            let d = dec(&f);
            assert_eq!(
                d.raster.format(),
                PixelFormat { mode: Mode::Rgb, depth: Depth::F32, space: ColorSpace::Linear }
            );
            assert_eq!(d.header.predictor, Predictor::from_code(pred));
            assert_eq!(d.raster.to_bytes(), f32s_ne(&vals), "pred {pred} be {}", fx.be);
        }
    }
    // planar floats with the float predictor (a stride of one sample)
    let grey: Vec<f32> = (0..w * h * 2).map(|i| i as f32 / 7.0).collect();
    let mut p =
        page(w, h, 32, 2, 1).short(259, 5).short(317, 3).short(284, 2).short(338, 2).tag(339, V::Short(vec![3; 2]));
    let mut units = Vec::new();
    for c in 0..2 {
        let plane: Vec<f32> = grey.iter().skip(c).step_by(2).copied().collect();
        units.push(lzw(&fpredict(&plane, w as usize, 1)));
    }
    p.units = units;
    let d = dec(&BE.build(&[p]));
    assert_eq!(d.raster.format().mode, Mode::GreyAlpha);
    assert_eq!(d.raster.to_bytes(), f32s_ne(&grey));
}

#[test]
fn palettes_alpha_and_cmyk() {
    let (w, h) = (9u32, 4u32);
    // 4-bit palette, 16-bit colour map
    let idx: Vec<u32> = (0..w * h).map(|i| i % 16).collect();
    let map: Vec<u16> = (0..48u16).map(|i| i * 1000 + 7).collect();
    let mut p = page(w, h, 4, 1, 3).tag(320, V::Short(map.clone()));
    p.units = vec![LE.pack(&idx, w as usize, 4)];
    let f = LE.build(&[p.clone()]);
    let d = dec(&f);
    assert_eq!(d.raster.format().mode, Mode::Indexed);
    assert_eq!(d.raster.to_bytes(), idx.iter().map(|&i| i as u8).collect::<Vec<_>>());
    let to8 = |v: u16| ((v as u32 * 255 + 32767) / 65535) as u8;
    assert_eq!(d.raster.palette()[5], [to8(map[5]), to8(map[21]), to8(map[37]), 255]);
    let o = DecodeOptions { expand_palette: true, ..DecodeOptions::default() };
    let e = tiff::decode(&f, &o).unwrap();
    assert_eq!(e.raster.format(), PixelFormat::RGBA8);
    // a map whose values are all below 256 is 8-bit already
    let small: Vec<u16> = (0..48u16).map(|i| i * 5).collect();
    let d = dec(&LE.build(&[p.clone().tag(320, V::Short(small.clone()))]));
    assert_eq!(d.raster.palette()[5], [small[5] as u8, small[21] as u8, small[37] as u8, 255]);
    // a colour map of the wrong size
    let e = dec_err(&LE.build(&[p.tag(320, V::Short(vec![0; 47]))]));
    assert!(e.message.contains("ColorMap"), "{e}");

    // associated alpha is un-premultiplied
    let rgba: Vec<u8> = vec![100, 50, 0, 200, 10, 20, 30, 0, 255, 255, 255, 255, 64, 32, 16, 128];
    let mut p = page(4, 1, 8, 4, 2).short(338, 1);
    p.units = vec![rgba.clone()];
    let d = dec(&LE.build(&[p.clone()]));
    let un = |c: u8, a: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
    let want: Vec<u8> =
        rgba.chunks(4).flat_map(|px| [un(px[0], px[3]), un(px[1], px[3]), un(px[2], px[3]), px[3]]).collect();
    assert_ne!(want, rgba);
    assert_eq!(d.raster.to_bytes(), want);
    // unassociated kept as it is
    assert_eq!(dec(&LE.build(&[p.clone().short(338, 2)])).raster.to_bytes(), rgba);
    // unspecified: kept, with a warning (an error when strict)
    let mut q = p.clone();
    q.tags.retain(|(t, _)| *t != 338);
    let f = LE.build(&[q]);
    let d = dec(&f);
    assert_eq!(d.raster.to_bytes(), rgba);
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].message.contains("unassociated"));
    assert!(tiff::decode(&f, &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    // a second extra sample is dropped with a warning
    let five: Vec<u8> = (0..10).collect();
    let mut q = page(2, 1, 8, 5, 2).tag(338, V::Short(vec![2, 0]));
    q.units = vec![five];
    let d = dec(&LE.build(&[q]));
    assert_eq!(d.raster.to_bytes(), [0, 1, 2, 3, 5, 6, 7, 8]);
    assert!(d.warnings[0].message.contains("1 TIFF extra sample dropped"));
    // 16-bit associated alpha
    let s16 = [30000u16, 20000, 10000, 40000];
    let mut q = page(1, 1, 16, 4, 2).short(338, 1);
    q.units = vec![BE.pack(&s16.map(|v| v as u32), 4, 16)];
    let d = dec(&BE.build(&[q]));
    let un16 = |c: u16| ((c as u32 * 65535 + 20000) / 40000).min(65535) as u16;
    assert_eq!(d.raster.to_bytes(), u16s_ne(&[un16(30000), un16(20000), un16(10000), 40000]));

    // CMYK, 8 and 16-bit
    let ink: Vec<u8> = (0..w * h * 4).map(|i| (i * 3) as u8).collect();
    let mut p = page(w, h, 8, 4, 5).short(332, 1);
    p.units = vec![ink.clone()];
    let d = dec(&BE.build(&[p.clone()]));
    assert_eq!(d.raster.format(), PixelFormat { mode: Mode::Cmyk, depth: Depth::U8, space: ColorSpace::Srgb });
    assert_eq!(d.raster.to_bytes(), ink);
    let e = dec_err(&BE.build(&[p.clone().short(332, 2)]));
    assert!(e.message.contains("InkSet 2"), "{e}");
    let ink16: Vec<u32> = (0..w * h * 4).map(|i| i * 700).collect();
    let mut q = page(w, h, 16, 4, 5);
    q.units = vec![LE.pack(&ink16, (w * 4) as usize, 16)];
    let d = dec(&LE.build(&[q]));
    assert_eq!(d.raster.format().depth, Depth::U16);
    assert_eq!(d.raster.to_bytes(), u16s_ne(&ink16.iter().map(|&v| v as u16).collect::<Vec<_>>()));
}

#[test]
fn pages_and_open_options() {
    let mk = |v: u8, w: u32| {
        let mut p = page(w, 2, 8, 1, 1).tag(297, V::Short(vec![v as u16, 3])).long(254, 2);
        p.units = vec![vec![v; (w * 2) as usize]];
        p
    };
    for fx in [LE, BIG_BE] {
        let f = fx.build(&[mk(0, 3), mk(1, 4), mk(2, 5)]);
        let ps = tiff::pages(&f).unwrap();
        assert_eq!(ps.len(), 3);
        assert_eq!(ps.iter().map(|p| p.width).collect::<Vec<_>>(), [3, 4, 5]);
        assert_eq!(ps[1].page_number, Some((1, 3)));
        assert_eq!(ps[2].subfile_type, 2);
        assert_eq!(tiff::probe(&f).unwrap(), ps[0]);
        let d = tiff::decode_page(&f, 2, &DecodeOptions::default()).unwrap();
        assert_eq!(d.raster.to_bytes(), vec![2; 10]);
        assert_eq!(d.header, ps[2]);
        assert_eq!(d.trailing_bytes, 0);
        let e = tiff::decode_page(&f, 3, &DecodeOptions::default()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid);
        assert_eq!(e.message, "page 3 asked for, but the TIFF file has 3 pages");
        let o = imaging::decode(&f, &OpenOptions { page: 1, ..OpenOptions::default() }).unwrap();
        assert_eq!((o.format, o.raster.width()), (Format::Tiff, 4));
    }
    assert!(Format::Tiff.can_decode() && !Format::Tiff.can_encode());
    // other formats have one page
    let one = brightkiln::imaging::Raster::new(1, 1, PixelFormat::GREY8).unwrap();
    let png = imaging::png::encode(&one, &Default::default()).unwrap();
    let e = imaging::decode(&png, &OpenOptions { page: 1, ..OpenOptions::default() }).unwrap_err();
    assert_eq!(e.message, "page 1 asked for, but PNG files have one page");

    // a chain that loops back: the pages before it are kept, with a warning
    let mut f = LE.build(&[mk(0, 3), mk(1, 4)]);
    let first = u32::from_le_bytes(f[4..8].try_into().unwrap()) as usize;
    let n = f.len();
    f[n - 4..].copy_from_slice(&(first as u32).to_le_bytes());
    assert_eq!(tiff::pages(&f).unwrap().len(), 2);
    let d = dec(&f);
    assert!(d.warnings.iter().any(|w| w.message.contains("loops")), "{:?}", d.warnings);
    assert!(tiff::decode(&f, &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    // a damaged second directory ends the list
    let mut f = LE.build(&[mk(0, 3)]);
    let n = f.len();
    f[n - 4..].copy_from_slice(&(n as u32 + 100).to_le_bytes());
    assert_eq!(tiff::pages(&f).unwrap().len(), 1);
    assert_eq!(dec(&f).warnings.len(), 1);
}

#[test]
fn metadata() {
    let icc = vec![7u8; 300];
    let xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>".to_vec();
    // EXIF and GPS directories in the same file, little-endian
    let mut p = page(3, 2, 8, 1, 1)
        .tag(270, V::Ascii(b"a kiln\0".to_vec()))
        .tag(315, V::Ascii(b"me\0".to_vec()))
        .tag(305, V::Ascii(b"brightkiln\0".to_vec()))
        .tag(33432, V::Ascii(b"photo\0edit\0".to_vec()))
        .tag(306, V::Ascii(b"2026:11:15 02:30:00\0".to_vec()))
        .tag(271, V::Ascii(b"Kiln Co\0".to_vec()))
        .tag(282, V::Rational(vec![(600, 2)]))
        .tag(283, V::Rational(vec![(300, 1)]))
        .short(296, 2)
        .short(274, 6)
        .tag(34675, V::Undef(icc.clone()))
        .tag(700, V::Byte(xmp.clone()));
    p.units = vec![vec![1, 2, 3, 4, 5, 6]];
    // EXIF and GPS pointers patched once the directories are placed after everything else
    let p = p.long(34665, 0).long(34853, 0);
    let mut f2 = LE.build(&[p]);
    let exif_at = f2.len() as u32;
    // EXIF IFD: one entry, ExposureTime (33434) RATIONAL at an out-of-line place
    f2.extend(1u16.to_le_bytes());
    f2.extend(33434u16.to_le_bytes());
    f2.extend(5u16.to_le_bytes());
    f2.extend(1u32.to_le_bytes());
    f2.extend((exif_at + 18).to_le_bytes());
    f2.extend(0u32.to_le_bytes());
    f2.extend(1u32.to_le_bytes());
    f2.extend(250u32.to_le_bytes());
    let gps_at = f2.len() as u32;
    f2.extend(1u16.to_le_bytes());
    f2.extend(0u16.to_le_bytes()); // GPSVersionID
    f2.extend(1u16.to_le_bytes());
    f2.extend(4u32.to_le_bytes());
    f2.extend([2u8, 3, 0, 0]);
    f2.extend(0u32.to_le_bytes());
    patch_tag(&mut f2, 34665, exif_at);
    patch_tag(&mut f2, 34853, gps_at);
    let d = dec(&f2);
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let m = &d.meta;
    assert_eq!(m.icc.as_ref().unwrap().data, icc);
    assert_eq!(m.text_value("XML:com.adobe.xmp"), Some(std::str::from_utf8(&xmp).unwrap()));
    assert_eq!(m.text_value("Description"), Some("a kiln"));
    assert_eq!(m.text_value("Author"), Some("me"));
    assert_eq!(m.text_value("Software"), Some("brightkiln"));
    assert_eq!(m.text_value("Copyright"), Some("photo\nedit"));
    assert_eq!(m.modified.unwrap().second, 0);
    assert_eq!(m.modified.unwrap().hour, 2);
    assert_eq!(m.density, Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }));
    // orientation 6 applied: 3 x 2 becomes 2 x 3
    assert_eq!((d.raster.width(), d.raster.height()), (2, 3));
    assert_eq!(m.orientation, Orientation::Normal);
    // the EXIF block is a TIFF of its own: read its directories back
    let exif = m.exif.as_ref().unwrap();
    assert_eq!(&exif[0..4], b"II*\0");
    let rd16 = |a: usize| u16::from_le_bytes([exif[a], exif[a + 1]]);
    let rd32 = |a: usize| u32::from_le_bytes(exif[a..a + 4].try_into().unwrap());
    let ifd0 = rd32(4) as usize;
    let n = rd16(ifd0) as usize;
    let ent = |i: usize| (rd16(ifd0 + 2 + i * 12), rd32(ifd0 + 2 + i * 12 + 8));
    let tags: Vec<u16> = (0..n).map(|i| ent(i).0).collect();
    assert_eq!(tags, [271, 274, 34665, 34853]);
    assert_eq!(ent(1).1 & 0xFFFF, 1); // orientation reset once applied
    let ei = ent(2).1 as usize;
    assert_eq!(rd16(ei), 1);
    assert_eq!(rd16(ei + 2), 33434);
    let vo = rd32(ei + 10) as usize;
    assert_eq!((rd32(vo), rd32(vo + 4)), (1, 250));
    let gi = ent(3).1 as usize;
    assert_eq!((rd16(gi), rd16(gi + 2)), (1, 0));
    assert_eq!(&exif[gi + 10..gi + 14], [2, 3, 0, 0]);
    // not applied: the orientation stays, in the EXIF block too
    let o = DecodeOptions { apply_orientation: false, ..DecodeOptions::default() };
    let d = tiff::decode(&f2, &o).unwrap();
    assert_eq!(d.meta.orientation, Orientation::Rotate90);
    assert_eq!((d.raster.width(), d.raster.height()), (3, 2));
    // without metadata: only the small things
    let o = DecodeOptions { keep_metadata: false, ..DecodeOptions::default() };
    let d = tiff::decode(&f2, &o).unwrap();
    assert!(d.meta.icc.is_none() && d.meta.text.is_empty() && d.meta.exif.is_none());
    assert!(d.meta.density.is_some());
    // the metadata limit
    let o = DecodeOptions { limits: Limits { max_metadata: 100, ..Limits::default() }, ..DecodeOptions::default() };
    assert_eq!(tiff::decode(&f2, &o).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn unsupported_variants_name_their_value() {
    let mk = |p: Page| {
        let mut p = p;
        p.units = vec![vec![0; 64]];
        LE.build(&[p])
    };
    let base = page(4, 4, 8, 1, 1);
    for (c, words) in [
        (4u16, "compression 4 (CCITT Group 4) is not supported yet"),
        (6, "compression 6 (old-style JPEG)"),
        (7, "compression 7 (JPEG) is not supported yet"),
        (34712, "compression 34712 is not supported"),
    ] {
        let f = mk(base.clone().short(259, c));
        let e = dec_err(&f);
        assert_eq!(e.kind, ErrorKind::Format);
        assert!(e.message.contains(words), "{e}");
        // at the compression tag's entry
        let at = e.offset.unwrap() as usize;
        assert_eq!(u16::from_le_bytes([f[at], f[at + 1]]), 259);
    }
    let e = dec_err(&mk(page(4, 4, 8, 3, 6)));
    assert!(e.message.contains("YCbCr"), "{e}");
    let e = dec_err(&mk(base.clone().short(339, 2)));
    assert!(e.message.contains("signed integer"), "{e}");
    let e = dec_err(&mk(page(4, 4, 12, 1, 1)));
    assert!(e.message.contains("12-bit grey"), "{e}");
    let e = dec_err(&mk(page(4, 4, 8, 3, 8)));
    assert!(e.message.contains("PhotometricInterpretation 8"), "{e}");
    let e = dec_err(&mk(page(4, 4, 4, 1, 1).short(259, 5).short(317, 2)));
    assert!(e.message.contains("horizontal predictor on 4-bit"), "{e}");
    let e = dec_err(&mk(base.clone().short(259, 5).short(317, 3)));
    assert!(e.message.contains("floating-point predictor"), "{e}");
}

#[test]
fn damage_and_limits() {
    let (w, h) = (16u32, 8u32);
    let data: Vec<u8> = (0..w * h).map(|i| (i * 5) as u8).collect();
    let good = || {
        let mut p = page(w, h, 8, 1, 1).short(259, 5).long(278, 2);
        p.units = strips(&data, w as usize, 2).into_iter().map(|s| lzw(&s)).collect();
        p
    };
    // a damaged LZW strip: an error at its offset, or zero rows with allow_partial
    let mut p = good();
    p.units[2] = vec![0x80, 0x7F, 0xFF, 0xFF, 0xFF];
    let f = LE.build(&[p]);
    let e = dec_err(&f);
    assert!(e.message.starts_with("TIFF strip 2:"), "{e}");
    let strip2 = f.windows(5).position(|x| x == [0x80, 0x7F, 0xFF, 0xFF, 0xFF]).unwrap() as u64;
    assert!(e.offset.unwrap() >= strip2 && e.offset.unwrap() < strip2 + 5);
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    let d = tiff::decode(&f, &o).unwrap();
    assert_eq!(d.warnings.len(), 1);
    let mut want = data.clone();
    want[4 * w as usize..6 * w as usize].fill(0);
    assert_eq!(d.raster.to_bytes(), want);
    // a strip cut short keeps its rows that decoded
    let mut p = page(w, h, 8, 1, 1).long(278, 4);
    p.units = strips(&data, w as usize, 4);
    p.units[1].truncate(w as usize + 3);
    let d = tiff::decode(&LE.build(&[p.clone()]), &o).unwrap();
    let mut want = data.clone();
    want[5 * w as usize..].fill(0);
    assert_eq!(d.raster.to_bytes(), want);
    assert!(d.warnings[0].message.contains("holds only 1 of its 4 rows"), "{:?}", d.warnings);
    // a strip running past the end of the file: a warning, an error when strict
    let mut p = page(w, h, 8, 1, 1);
    p.units = vec![data.clone()];
    let mut f = LE.build(&[p]);
    let counts_at = f.windows(4).position(|x| x == (w * h).to_le_bytes()).unwrap();
    f[counts_at..counts_at + 4].copy_from_slice(&(w * h + 1000).to_le_bytes());
    let d = dec(&f);
    assert_eq!(d.raster.to_bytes(), data);
    assert!(d.warnings[0].message.contains("runs past the end"));
    assert!(tiff::decode(&f, &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    // too few strips
    let mut p = good();
    p.units.pop();
    let e = dec_err(&LE.build(&[p]));
    assert_eq!(e.message, "TIFF page has 3 strips; it needs 4");
    // more strips than needed: a warning
    let mut p = good();
    p.units.push(vec![1, 2, 3]);
    assert!(dec(&LE.build(&[p])).warnings[0].message.contains("needs only 4"));
    // no byte counts: computed for uncompressed data, an error otherwise
    let mut p = page(w, h, 8, 1, 1);
    p.units = vec![data.clone()];
    p.no_counts = true;
    assert_eq!(dec(&LE.build(&[p.clone()])).raster.to_bytes(), data);
    let e = dec_err(&LE.build(&[p.short(259, 5)]));
    assert!(e.message.contains("no strip byte counts"));
    // limits come before allocation
    let mut p = page(1 << 20, 1 << 20, 8, 1, 1);
    p.units = vec![vec![0; 16]];
    assert_eq!(dec_err(&LE.build(&[p])).kind, ErrorKind::Limit);
    let mut p = page(16, 16, 8, 1, 1).long(322, 1 << 16).long(323, 1 << 16);
    p.tiled = true;
    p.units = vec![vec![0; 16]];
    assert!(dec_err(&LE.build(&[p])).message.contains("too large for the image"));
    let o = DecodeOptions { limits: Limits { max_chunk: 10, ..Limits::default() }, ..DecodeOptions::default() };
    assert_eq!(tiff::decode(&LE.build(&[good()]), &o).unwrap_err().kind, ErrorKind::Limit);
    // cut files never panic
    let f = LE.build(&[good()]);
    for n in 0..f.len() {
        let _ = tiff::decode(&f[..n], &o);
        let _ = tiff::pages(&f[..n]);
    }
    // bytes after everything the file refers to
    let mut f = LE.build(&[good()]);
    f.extend([0; 9]);
    assert_eq!(dec(&f).trailing_bytes, 9);
}

#[test]
fn threads_do_not_change_the_result() {
    let (w, h) = (300u32, 270u32);
    let mut rng = Rng(9);
    let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i / 3 % 251) as u8 ^ (rng.next() as u8 & 3)).collect();
    let mut p = page(w, h, 8, 3, 2).short(259, 8).short(317, 2).long(322, 64).long(323, 48);
    p.tiled = true;
    p.units = tiles(&rgb, w as usize, h as usize, 3, 64, 48)
        .into_iter()
        .map(|t| deflate(&hpredict(LE, &t, 64 * 3, 3, 8)))
        .collect();
    let f = LE.build(&[p]);
    let one = tiff::decode(&f, &DecodeOptions { threads: 1, ..DecodeOptions::default() }).unwrap();
    let four = tiff::decode(&f, &DecodeOptions { threads: 4, ..DecodeOptions::default() }).unwrap();
    assert_eq!(one.raster, four.raster);
    assert_eq!(one.raster.to_bytes(), rgb);
    // several of the raster's tiles each take pieces of several TIFF tiles
    assert!(one.raster.tile_count() > 1);
}

#[test]
fn page_info_fields() {
    let mut p = page(5, 3, 16, 4, 2).short(259, 32773).short(338, 1).short(266, 2);
    p.units = vec![vec![0; 120]];
    let f = BE.build(&[p]);
    let i = tiff::probe(&f).unwrap();
    assert!(i.big_endian && !i.big_tiff);
    assert_eq!(i.compression, Compression::PackBits);
    assert_eq!(i.photometric, Photometric::Rgb);
    assert_eq!(i.extra_samples, [1]);
    assert_eq!(i.samples_per_pixel, 4);
    assert_eq!(i.layout, Layout::Strips { rows_per_strip: 3 });
    assert!(i.fill_order_reversed);
    // no photometric tag: RGB for three samples, with a warning on decode
    let mut p = page(2, 1, 8, 3, 2);
    p.tags.retain(|(t, _)| *t != 262);
    p.units = vec![vec![1, 2, 3, 4, 5, 6]];
    let f = LE.build(&[p]);
    assert_eq!(tiff::probe(&f).unwrap().photometric, Photometric::Rgb);
    let d = dec(&f);
    assert_eq!(d.raster.to_bytes(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(d.warnings.len(), 1);
}
