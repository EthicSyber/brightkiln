//! Surfaces from image files (`imageio`, `bk_surface_load`, `bk.image.load`) through the in-house codecs: every
//! file the codecs read ends as the 8-bit sRGB RGBA they convert to, orientation applied; size limits; PNG writing.

mod jpeg_writer;

use brightkiln::imaging::{jpeg, png, ColorSpace, ConvertOptions, Depth, Mode, PixelFormat, Raster};
use brightkiln::{imageio, Color as Px, Surface};
use jpeg_writer::*;

/// What the JPEG decoder's default output converts to.
fn jpeg_surface(f: &[u8]) -> Surface {
    jpeg::decode(f, &jpeg::DecodeOptions::default()).unwrap().raster.to_surface(&ConvertOptions::default()).unwrap()
}

/// An EXIF segment body saying orientation `o`.
fn exif(o: u16) -> Vec<u8> {
    let mut v = b"Exif\0\0II*\0".to_vec();
    v.extend(8u32.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(0x0112u16.to_le_bytes());
    v.extend(3u16.to_le_bytes());
    v.extend(1u32.to_le_bytes());
    v.extend(o.to_le_bytes());
    v.extend([0, 0, 0, 0, 0, 0]);
    v
}

#[test]
fn every_jpeg_process_loads() {
    let ar = ArOpts { dac: Dac::None, strip: false };
    let mut files = Vec::new();
    let colors = [Color::Jfif, Color::Grey, Color::CmykApp14, Color::Ycck, Color::RgbApp14];
    for (k, color) in colors.into_iter().enumerate() {
        let mut s = Spec { seed: k as u64, kind: 2, ..Spec::new(23 + k, 17, color) };
        if color.comps() > 1 {
            s.hv = (0..color.comps()).map(|c| if c == 0 { (2, 2) } else { (1, 1) }).collect();
        }
        let e = encode(&s);
        files.push((format!("{color:?} baseline"), e.file.clone()));
        files.push((format!("{color:?} arithmetic"), arith_seq(&s, &e, ar).0));
        let script = std_script(&s);
        files.push((format!("{color:?} arithmetic progressive"), arith_prog(&s, &e, &script, ar).0));
        files.push((format!("{color:?} progressive"), prog_file(&s, &e, &script, 0).file));
        let s12 = Spec { precision: 12, ..s.clone() };
        files.push((format!("{color:?} 12-bit"), encode(&s12).file));
        for precision in [8u8, 12, 16] {
            let sl = Spec { precision, ..s.clone() };
            let le = encode_lossless(&sl, 1 + k as u8, 0);
            files.push((format!("{color:?} lossless {precision}-bit arithmetic"), arith_lossless(&sl, &le, ar).file));
            files.push((format!("{color:?} lossless {precision}-bit"), le.file));
        }
    }
    for (what, f) in files {
        let s = imageio::decode(&f).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(s, jpeg_surface(&f), "{what}");
    }
}

#[test]
fn orientation_is_applied() {
    let mut s = Spec { kind: 2, ..Spec::new(24, 16, Color::Jfif) };
    s.pre = vec![jfif(1, 72, 72), (0xE1, exif(6))];
    let f = encode(&s).file;
    let got = imageio::decode(&f).unwrap();
    assert_eq!((got.width(), got.height()), (16, 24));
    let plain = jpeg::decode(&f, &jpeg::DecodeOptions { apply_orientation: false, ..Default::default() }).unwrap();
    let plain = plain.raster.to_surface(&ConvertOptions::default()).unwrap();
    // orientation 6: turned a quarter clockwise, so the left column becomes the top row
    for y in 0..16 {
        assert_eq!(got.get(15 - y, 0), plain.get(0, y));
    }
}

#[test]
fn deep_and_tagged_pngs_load() {
    let (w, h) = (9u32, 7u32);
    for (mode, depth) in [(Mode::Rgba, Depth::U16), (Mode::Grey, Depth::U16), (Mode::GreyAlpha, Depth::U8)] {
        let fmt = PixelFormat::new(mode, depth);
        let n = (w * h) as usize * fmt.bytes_per_pixel();
        let data: Vec<u8> = (0..n).map(|i| (i * 37 % 251) as u8).collect();
        let r = Raster::from_bytes(w, h, fmt, &data).unwrap();
        let f = png::encode(&r, &png::EncodeOptions::default()).unwrap();
        assert_eq!(imageio::decode(&f).unwrap(), r.to_surface(&ConvertOptions::default()).unwrap(), "{fmt:?}");
    }
    // a PNG tagged as linear keeps its stored values, as surfaces always loaded it
    let data: Vec<u8> = (0..w * h * 4).map(|i| (i * 13 % 256) as u8).collect();
    let lin = Raster::from_bytes(w, h, PixelFormat::RGBA8.with_space(ColorSpace::Linear), &data).unwrap();
    let f = png::encode(&lin, &png::EncodeOptions::default()).unwrap();
    assert_eq!(png::decode(&f, &Default::default()).unwrap().raster.format().space, ColorSpace::Linear);
    assert_eq!(imageio::decode(&f).unwrap().as_bytes(), &data[..]);
}

#[test]
fn saved_pngs_read_back_the_same() {
    let mut s = Surface::new(31, 9);
    for y in 0..9 {
        for x in 0..31 {
            s.set(x, y, Px::new((x * 8) as u8, (y * 28) as u8, 77, if x % 3 == 0 { 255 } else { (x * y) as u8 }));
        }
    }
    let f = imageio::encode_png(&s).unwrap();
    let back = png::decode(&f, &Default::default()).unwrap().raster;
    assert_eq!(back.to_surface(&ConvertOptions::default()).unwrap(), s);
    assert_eq!(imageio::decode(&f).unwrap(), s);
    // a surface of few colours is written in a smaller form, and still reads back the same
    let mut flat = Surface::new(40, 40);
    flat.fill(Px::new(1, 2, 3, 255));
    let f = imageio::encode_png(&flat).unwrap();
    assert_ne!(png::decode(&f, &Default::default()).unwrap().raster.format(), PixelFormat::RGBA8);
    assert_eq!(imageio::decode(&f).unwrap(), flat);
}

#[test]
fn limits_and_messages() {
    assert_eq!(imageio::decode(b"GIF89a").unwrap_err().message, "not a PNG or JPEG file");
    // a JPEG wider than 16384 pixels: refused from its header
    let f = encode(&Spec::new(8, 8, Color::Grey)).file;
    let sof = (0..f.len() - 1).find(|&i| f[i] == 0xFF && f[i + 1] == 0xC0).unwrap();
    let mut g = f.clone();
    g[sof + 7..sof + 9].copy_from_slice(&16385u16.to_be_bytes());
    let e = imageio::decode(&g).unwrap_err();
    assert!(e.message.starts_with("JPEG: ") && e.message.contains("limits"), "{e}");
    // and one within each side's limit but over 2^27 pixels in all
    let mut g = f.clone();
    g[sof + 5..sof + 7].copy_from_slice(&16384u16.to_be_bytes());
    g[sof + 7..sof + 9].copy_from_slice(&8193u16.to_be_bytes());
    let e = imageio::decode(&g).unwrap_err();
    assert!(e.message.starts_with("JPEG: "), "{e}");
    // a damaged file says what went wrong
    let e = imageio::decode(&f[..f.len() / 2]).unwrap_err();
    assert!(e.message.starts_with("JPEG: ") && e.message.len() > 10, "{e}");
}
