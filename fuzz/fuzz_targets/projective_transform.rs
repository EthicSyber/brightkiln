#![no_main]
//! Perspectives (0.34 2d2): any map made from the input (a rectangle onto four corners, or nine raw numbers: NaN,
//! huge, singular and folding ones included) applied with any sampler, edge and frame to a small image of any of a
//! few formats fails cleanly or gives the frame's size; an affine map gives exactly what `transform` gives; and
//! with a transparent edge every pixel behind the horizon is transparent.
use brightkiln::imaging::filter::FilterOptions;
use brightkiln::imaging::resample::{project, transform, Frame, Projective, Sampler, Transform};
use brightkiln::imaging::{ColorSpace, Depth, Edge, Mode, PixelFormat, Raster};
use brightkiln::Rect;
use libfuzzer_sys::fuzz_target;

fn num(b: &[u8]) -> f64 {
    match b[0] % 8 {
        0 => f64::from_le_bytes([b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[0]]),
        _ => i16::from_le_bytes([b[1], b[2]]) as f64 / 64.0,
    }
}

const SAMPLERS: [Sampler; 6] =
    [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];

fuzz_target!(|data: &[u8]| {
    if data.len() < 8 + 9 * 8 {
        return;
    }
    let (w, h) = (1 + data[0] as u32 % 24, 1 + data[1] as u32 % 24);
    let fmt = match data[2] % 4 {
        0 => PixelFormat::RGBA8,
        1 => PixelFormat::RGBA16,
        2 => PixelFormat::GREY8,
        _ => PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear },
    };
    let mut img = Raster::new(w, h, fmt).unwrap();
    for (i, y) in (0..h).enumerate() {
        for x in 0..w {
            let b = data[(i + x as usize) % data.len()];
            let _ = img.set_pixel(x, y, [b as f32 / 255.0, (b ^ 0x5a) as f32 / 255.0, 0.5, (b | 1) as f32 / 255.0]);
        }
    }
    let sampler = SAMPLERS[data[3] as usize % 6];
    let edge = match data[4] % 4 {
        0 => Edge::Transparent,
        1 => Edge::Constant([0.2, 0.4, 0.6, 0.8]),
        2 => Edge::Clamp,
        _ => Edge::Mirror,
    };
    let rest = &data[8..];
    let m = if data[5].is_multiple_of(3) {
        let v: Vec<f64> = (0..9).map(|k| num(&rest[k * 8..k * 8 + 8])).collect();
        Projective { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5], g: v[6], h: v[7], i: v[8] }
    } else {
        let c: Vec<f64> = (0..8).map(|k| (rest[k] as i8) as f64 / 4.0).collect();
        let (fw, fh) = (w as f64, h as f64);
        let to = [[c[0], c[1]], [fw + c[2], c[3]], [fw + c[4], fh + c[5]], [c[6], fh + c[7]]];
        match Projective::quad([0.0, 0.0, fw, fh], to) {
            Ok(m) => m,
            Err(_) => return,
        }
    };
    let frame = match data[6] % 3 {
        0 => Frame::Fit,
        1 => Frame::Same,
        _ => {
            let (x, y) = (rest[9] as i8 as i32, rest[10] as i8 as i32);
            Frame::Rect(Rect { x, y, w: rest[11] as i32 % 64, h: rest[12] as i32 % 64 })
        }
    };
    let size = match frame {
        Frame::Fit => match m.bounds(w, h) {
            Some(b) => (b.w as i64, b.h as i64),
            None => (0, 0),
        },
        Frame::Same => (w as i64, h as i64),
        Frame::Rect(r) => (r.w as i64, r.h as i64),
    };
    if size.0 * size.1 > 1 << 16 {
        return; // large outputs are legal and only slow
    }
    let t = Transform { sampler, frame, base: FilterOptions { edge, threads: 1, ..Default::default() } };
    let got = project(&img, &m, &t);
    if let Ok(r) = &got {
        assert_eq!((r.width() as i64, r.height() as i64), size);
    }
    if let Some(a) = m.to_affine() {
        if m.inverse().is_some() {
            let want = transform(&img, &a, &t);
            match (&got, &want) {
                (Ok(g), Ok(w)) => assert!(g == w, "affine {m:?}"),
                (Err(_), Err(_)) => {}
                _ => panic!("affine {m:?}: {:?} vs {:?}", got.is_ok(), want.is_ok()),
            }
        }
        return;
    }
    if let (Ok(r), Edge::Transparent, Frame::Rect(fr)) = (&got, edge, frame) {
        if fmt.mode == Mode::Rgba {
            let inv = m.inverse().unwrap();
            for y in 0..r.height() {
                for x in 0..r.width() {
                    let (ox, oy) = (fr.x as f64 + x as f64 + 0.5, fr.y as f64 + y as f64 + 0.5);
                    if inv.g * ox + inv.h * oy + inv.i <= 0.0 {
                        assert_eq!(r.get_pixel(x, y).unwrap()[3], 0.0, "behind the horizon at {x}, {y}");
                    }
                }
            }
        }
    }
});
