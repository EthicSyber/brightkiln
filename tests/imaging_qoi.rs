//! QOI reading and writing: every op, round trips, cross-checks with `image`, damage.

use brightkiln::imaging::qoi::{self, DecodeOptions};
use brightkiln::imaging::{ColorSpace, Depth, ErrorKind, Limits, Mode, PixelFormat, Raster};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// An image that uses every QOI op: runs (some longer than 62), index hits, small and luma differences, full
/// RGB and RGBA pixels.
fn mixed(w: u32, h: u32, alpha: bool, seed: u64) -> Raster {
    let mut rng = Rng(seed);
    let ch = if alpha { 4 } else { 3 };
    let mut b = Vec::new();
    let mut p = [100u8, 120, 140, 255];
    let palette = [[1u8, 2, 3, 255], [250, 10, 20, 255], [5, 200, 99, 255]];
    for i in 0..w * h {
        match (i / 97) % 6 {
            0 => {} // runs
            1 => {
                for c in &mut p[..3] {
                    *c = c.wrapping_add((rng.next() % 3) as u8).wrapping_sub(1);
                }
            }
            2 => {
                let dg = (rng.next() % 40) as u8;
                p[0] = p[0].wrapping_add(dg).wrapping_sub(3);
                p[1] = p[1].wrapping_add(dg);
                p[2] = p[2].wrapping_add(dg).wrapping_add(2);
            }
            3 => p = palette[(rng.next() % 3) as usize],
            4 => {
                p = [rng.next() as u8, rng.next() as u8, rng.next() as u8, p[3]];
            }
            _ => {
                if alpha {
                    p[3] = rng.next() as u8;
                } else {
                    p = [rng.next() as u8, rng.next() as u8, rng.next() as u8, 255];
                }
            }
        }
        b.extend_from_slice(&p[..ch]);
    }
    let fmt = if alpha { PixelFormat::RGBA8 } else { PixelFormat::RGB8 };
    Raster::from_bytes(w, h, fmt, &b).unwrap()
}

/// How many times each op appears in a file: index, diff, luma, run, RGB, RGBA.
fn op_counts(f: &[u8]) -> [usize; 6] {
    let mut c = [0; 6];
    let mut i = 14;
    while i < f.len() - 8 {
        let b = f[i];
        let (k, n) = match b {
            0xFE => (4, 4),
            0xFF => (5, 5),
            _ => match b >> 6 {
                0 => (0, 1),
                1 => (1, 1),
                2 => (2, 2),
                _ => (3, 1),
            },
        };
        c[k] += 1;
        i += n;
    }
    c
}

#[test]
fn round_trips_use_every_op() {
    for alpha in [false, true] {
        let img = mixed(301, 97, alpha, 7);
        let file = qoi::encode(&img).unwrap();
        let counts = op_counts(&file);
        assert!(counts[..4].iter().all(|&n| n > 0), "{counts:?}");
        assert!(counts[4] > 0);
        assert_eq!(counts[5] > 0, alpha, "RGBA ops only with changing alpha");
        // a run of 62 is the longest: one op of each run length up to the cap
        let d = qoi::decode(&file, &DecodeOptions::default()).unwrap();
        assert_eq!(d.raster, img);
        assert!(d.warnings.is_empty());
        assert_eq!(d.header.channels, if alpha { 4 } else { 3 });
    }
    // a solid image: runs of exactly 62 and a remainder, and runs crossing rows
    let mut solid = Raster::new(50, 10, PixelFormat::RGB8).unwrap();
    solid.fill([0.0, 0.0, 0.0, 1.0]);
    let f = qoi::encode(&solid).unwrap();
    // 500 pixels like the start pixel: 8 runs of 62 and one of 4
    assert_eq!(&f[14..f.len() - 8], &[0xFD, 0xFD, 0xFD, 0xFD, 0xFD, 0xFD, 0xFD, 0xFD, 0xC3]);
    assert_eq!(qoi::decode(&f, &DecodeOptions::default()).unwrap().raster, solid);
}

#[test]
fn colour_space_flag_and_conversions() {
    let img = mixed(20, 5, true, 3);
    let lin = Raster::from_bytes(20, 5, PixelFormat::RGBA8.with_space(ColorSpace::Linear), &img.to_bytes()).unwrap();
    let f = qoi::encode(&lin).unwrap();
    assert_eq!(f[13], 1);
    let d = qoi::decode(&f, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster, lin);
    assert_eq!(d.header.colorspace, 1);
    // grey becomes RGB, grey + alpha RGBA, translucent indexed RGBA, opaque indexed RGB
    let g = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[0, 128, 255]).unwrap();
    let d = qoi::decode(&qoi::encode(&g).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.to_bytes(), vec![0, 0, 0, 128, 128, 128, 255, 255, 255]);
    let ga = Raster::new(2, 2, PixelFormat::new(Mode::GreyAlpha, Depth::U16)).unwrap();
    assert_eq!(qoi::decode(&qoi::encode(&ga).unwrap(), &DecodeOptions::default()).unwrap().header.channels, 4);
    let mut ix = Raster::from_bytes(2, 1, PixelFormat::new(Mode::Indexed, Depth::U8), &[0, 1]).unwrap();
    ix.set_palette(vec![[1, 2, 3, 255], [4, 5, 6, 255]]).unwrap();
    let d = qoi::decode(&qoi::encode(&ix).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.to_bytes(), vec![1, 2, 3, 4, 5, 6]);
    ix.set_palette(vec![[1, 2, 3, 255], [4, 5, 6, 7]]).unwrap();
    let d = qoi::decode(&qoi::encode(&ix).unwrap(), &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster.to_bytes(), vec![1, 2, 3, 255, 4, 5, 6, 7]);
}

#[test]
fn cross_check_with_image_both_ways() {
    for alpha in [false, true] {
        let img = mixed(129, 33, alpha, 11);
        let ours = qoi::encode(&img).unwrap();
        let theirs = image::load_from_memory_with_format(&ours, image::ImageFormat::Qoi).unwrap();
        let theirs_bytes = if alpha { theirs.to_rgba8().into_raw() } else { theirs.to_rgb8().into_raw() };
        assert_eq!(theirs_bytes, img.to_bytes());
        // their encoder, our decoder
        let mut file = Vec::new();
        let color = if alpha { image::ExtendedColorType::Rgba8 } else { image::ExtendedColorType::Rgb8 };
        image::ImageEncoder::write_image(
            image::codecs::qoi::QoiEncoder::new(&mut file),
            &img.to_bytes(),
            129,
            33,
            color,
        )
        .unwrap();
        let d = qoi::decode(&file, &DecodeOptions::default()).unwrap();
        assert_eq!(d.raster, img);
    }
}

#[test]
fn damage_and_limits() {
    let img = mixed(40, 30, true, 5);
    let file = qoi::encode(&img).unwrap();
    for (bad, msg, at) in [
        (b"qoix".to_vec(), "not a QOI file", 0),
        (file[..10].to_vec(), "QOI header ends early", 10),
        ([&file[..12], &[5, 0]].concat(), "QOI channel count 5 is not 3 or 4", 12),
        ([&file[..13], &[2]].concat(), "QOI colour space 2 is not 0 or 1", 13),
    ] {
        let e = qoi::decode(&bad, &DecodeOptions::default()).unwrap_err();
        assert_eq!((e.message.as_str(), e.offset), (msg, Some(at)));
    }
    let mut zero = file.clone();
    zero[4..8].fill(0);
    assert_eq!(qoi::decode(&zero, &DecodeOptions::default()).unwrap_err().message, "QOI image has no pixels");
    // cut into the pixels
    let cut = &file[..file.len() / 2];
    let e = qoi::decode(cut, &DecodeOptions::default()).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::Format, Some(cut.len() as u64)));
    let d = qoi::decode(cut, &DecodeOptions { allow_partial: true, ..DecodeOptions::default() }).unwrap();
    assert_eq!(d.warnings.len(), 1);
    assert_eq!(d.raster.get_pixel(0, 0), img.get_pixel(0, 0));
    assert_eq!(d.raster.get_pixel(39, 29), Some([0.0; 4]));
    // no end marker, data after it
    let no_end = &file[..file.len() - 8];
    let d = qoi::decode(no_end, &DecodeOptions::default()).unwrap();
    assert_eq!(d.raster, img);
    assert_eq!(d.warnings[0].message, "QOI end marker is missing");
    assert!(qoi::decode(no_end, &DecodeOptions { strict: true, ..DecodeOptions::default() }).is_err());
    let extra = [&file[..], b"xyz"].concat();
    let d = qoi::decode(&extra, &DecodeOptions::default()).unwrap();
    assert_eq!((d.trailing_bytes, d.warnings[0].message.as_str()), (3, "data after the QOI end marker"));
    // limits come before any allocation
    let mut huge = file.clone();
    huge[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
    huge[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(qoi::decode(&huge, &DecodeOptions::default()).unwrap_err().kind, ErrorKind::Limit);
    let small = DecodeOptions { limits: Limits { max_pixels: 100, ..Limits::default() }, ..DecodeOptions::default() };
    assert_eq!(qoi::decode(&file, &small).unwrap_err().kind, ErrorKind::Limit);
    for n in 0..file.len() {
        let _ = qoi::decode(&file[..n], &DecodeOptions { allow_partial: true, ..DecodeOptions::default() });
    }
}
