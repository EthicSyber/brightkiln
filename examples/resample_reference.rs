//! Writes brightkiln's resampling results for fixed small cases, for python/tests/test_resample_reference.py to
//! compare with numpy and scipy. Usage: `cargo run --example resample_reference -- OUT_DIR` (writes
//! OUT_DIR/resample.json with resizes and OUT_DIR/affine.json with affine transforms).

use brightkiln::imaging::filter::Light;
use brightkiln::imaging::resample::{resize, transform, Affine, Frame, Resize, Sampler, Transform};
use brightkiln::imaging::{ColorSpace, Depth, Edge, Mode, PixelFormat, Raster};
use std::fmt::Write as _;

/// A deterministic test image: smooth gradients plus a hard-edged square and some per-pixel noise.
fn image(w: u32, h: u32, fmt: PixelFormat, alpha: bool) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            let n = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 24) as f32 / 255.0;
            let sq = if (w / 4..w / 2).contains(&x) && (h / 4..3 * h / 4).contains(&y) { 1.0 } else { 0.0 };
            let r = x as f32 / w as f32;
            let g = 0.5 * sq + 0.3 * n;
            let b = y as f32 / h as f32 * (1.0 - sq);
            let a = if alpha { ((x + 2 * y) % 5) as f32 / 4.0 } else { 1.0 };
            img.set_pixel(x, y, [r, g, b, a]);
        }
    }
    img
}

struct Case {
    name: String,
    img: Raster,
    out: (u32, u32),
    o: Resize,
}

fn floats(img: &Raster, s: &mut String) {
    s.push('[');
    for y in 0..img.height() {
        for x in 0..img.width() {
            let p = img.get_pixel(x, y).unwrap();
            if x + y > 0 {
                s.push(',');
            }
            write!(s, "{:?},{:?},{:?},{:?}", p[0], p[1], p[2], p[3]).unwrap();
        }
    }
    s.push(']');
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: resample_reference OUT_DIR");
    let lin = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear };
    let srgb8 = PixelFormat::RGBA8;
    let samplers = [
        ("nearest", Sampler::Nearest),
        ("bilinear", Sampler::Bilinear),
        ("catmull_rom", Sampler::CatmullRom),
        ("mitchell", Sampler::Mitchell),
        ("lanczos3", Sampler::Lanczos3),
        ("box", Sampler::Box),
    ];
    let edges = [
        ("clamp", Edge::Clamp),
        ("wrap", Edge::Wrap),
        ("mirror", Edge::Mirror),
        ("reflect", Edge::Reflect),
        ("transparent", Edge::Transparent),
        ("constant", Edge::Constant([0.9, 0.1, 0.3, 0.6])),
    ];
    let mut cases = Vec::new();
    let opts = |s: Sampler, e: Edge, src: Option<[f64; 4]>, light: Light| {
        let mut o = Resize { sampler: s, src, ..Default::default() };
        o.base.edge = e;
        o.base.light = light;
        o
    };
    for (sn, s) in samplers {
        for (what, w, h, ow, oh) in
            [("up", 11, 7, 29, 17), ("down", 23, 19, 6, 5), ("down37", 37, 26, 10, 7), ("mixed", 9, 31, 25, 8)]
        {
            for alpha in [false, true] {
                let name = format!("{sn}_{what}{}", if alpha { "_alpha" } else { "" });
                let img = image(w, h, lin, alpha);
                cases.push(Case { name, img, out: (ow, oh), o: opts(s, Edge::Clamp, None, Light::Auto) });
            }
        }
        for (en, e) in edges {
            let img = image(12, 9, lin, true);
            let src = Some([-2.5, -1.25, 16.75, 11.5]);
            let name = format!("{sn}_window_{en}");
            cases.push(Case { name, img, out: (21, 7), o: opts(s, e, src, Light::Auto) });
        }
        let img = image(14, 10, lin, false);
        let src = Some([1.25, 0.75, 6.5, 4.0]);
        cases.push(Case {
            name: format!("{sn}_subcrop"),
            img,
            out: (13, 8),
            o: opts(s, Edge::Clamp, src, Light::Auto),
        });
        for (ln, light) in [("linear", Light::Auto), ("stored", Light::Stored)] {
            let img = image(23, 17, srgb8, true);
            let name = format!("{sn}_srgb8_{ln}");
            cases.push(Case { name, img: img.clone(), out: (9, 6), o: opts(s, Edge::Clamp, None, light) });
            let name = format!("{sn}_srgb8_{ln}_up");
            cases.push(Case { name, img, out: (41, 30), o: opts(s, Edge::Reflect, None, light) });
        }
    }
    let mut s = String::from("[\n");
    for (i, c) in cases.iter().enumerate() {
        let r = resize(&c.img, c.out.0, c.out.1, &c.o).unwrap();
        let f = c.img.format();
        let edge = edge_json(c.o.base.edge);
        let src = c.o.src.unwrap_or([0.0, 0.0, c.img.width() as f64, c.img.height() as f64]);
        let sampler = samplers.iter().find(|p| p.1 == c.o.sampler).unwrap().0;
        write!(
            s,
            "{{\"name\":\"{}\",\"sampler\":\"{sampler}\",\"edge\":{edge},\"src\":{src:?},\"w\":{},\"h\":{},\
             \"out_w\":{},\"out_h\":{},\"depth\":\"{}\",\"srgb\":{},\"stored\":{},\"input\":",
            c.name,
            c.img.width(),
            c.img.height(),
            c.out.0,
            c.out.1,
            if f.depth == Depth::U8 { "u8" } else { "f32" },
            f.space == ColorSpace::Srgb,
            c.o.base.light == Light::Stored,
        )
        .unwrap();
        floats(&c.img, &mut s);
        s.push_str(",\"output\":");
        floats(&r, &mut s);
        s.push('}');
        s.push_str(if i + 1 < cases.len() { ",\n" } else { "\n" });
    }
    s.push_str("]\n");
    std::fs::write(std::path::Path::new(&dir).join("resample.json"), s).unwrap();
    affine(&dir, &samplers, &edges);
}

fn edge_json(e: Edge) -> String {
    match e {
        Edge::Clamp => "\"clamp\"".to_string(),
        Edge::Wrap => "\"wrap\"".to_string(),
        Edge::Mirror => "\"mirror\"".to_string(),
        Edge::Reflect => "\"reflect\"".to_string(),
        Edge::Transparent => "\"transparent\"".to_string(),
        Edge::Constant(c) => format!("{:?}", c),
    }
}

struct AffineCase {
    name: String,
    img: Raster,
    m: Affine,
    frame: Option<brightkiln::Rect>,
    t: Transform,
}

/// Affine cases: turns at odd angles, shears, growing, shrinking and one-axis squashes (the general footprint),
/// every kernel, with and without alpha; every edge with frames reaching past the image; 8-bit sRGB in linear
/// and stored light.
fn affine(dir: &str, samplers: &[(&str, Sampler)], edges: &[(&str, Edge)]) {
    let lin = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear };
    let maps = [
        ("rot17", Affine::rotate_about(17.0, 6.0, 4.5)),
        ("rotm40", Affine::rotate(-40.0)),
        ("shear", Affine::shear(0.3, -0.15)),
        ("grow", Affine::rotate(23.0).then(&Affine::scale(1.8, 1.4))),
        ("shrink", Affine::rotate(31.0).then(&Affine::scale(0.4, 0.4))),
        ("squash", Affine::rotate(20.0).then(&Affine::scale(0.3, 1.2))),
        ("diag", Affine::shear(-0.6, -0.6).then(&Affine::translate(0.3, 0.2))),
    ];
    let mut cases = Vec::new();
    let opts = |s: Sampler, e: Edge, frame: Option<brightkiln::Rect>, light: Light| {
        let mut t = Transform { sampler: s, ..Default::default() };
        t.base.edge = e;
        t.base.light = light;
        if let Some(f) = frame {
            t.frame = Frame::Rect(f);
        }
        t
    };
    for &(sn, s) in samplers {
        for (mn, m) in maps {
            for alpha in [false, true] {
                let name = format!("{sn}_{mn}{}", if alpha { "_alpha" } else { "" });
                let img = image(12, 9, lin, alpha);
                cases.push(AffineCase { name, img, m, frame: None, t: opts(s, Edge::Transparent, None, Light::Auto) });
            }
        }
        for (mn, m) in [maps[0], maps[3], maps[4]] {
            for &(en, e) in edges {
                let img = image(12, 9, lin, true);
                let b = m.bounds(12, 9).unwrap();
                let f = brightkiln::Rect { x: b.x - 5, y: b.y - 4, w: b.w + 9, h: b.h + 7 };
                let name = format!("{sn}_{mn}_{en}");
                cases.push(AffineCase { name, img, m, frame: Some(f), t: opts(s, e, Some(f), Light::Auto) });
            }
        }
        for (ln, light) in [("linear", Light::Auto), ("stored", Light::Stored)] {
            for (mn, m) in [maps[0], maps[4]] {
                let img = image(13, 10, PixelFormat::RGBA8, true);
                let name = format!("{sn}_srgb8_{mn}_{ln}");
                cases.push(AffineCase { name, img, m, frame: None, t: opts(s, Edge::Transparent, None, light) });
            }
        }
    }
    let mut s = String::from("[\n");
    for (i, c) in cases.iter().enumerate() {
        let r = transform(&c.img, &c.m, &c.t).unwrap();
        let fr = c.frame.unwrap_or_else(|| c.m.bounds(c.img.width(), c.img.height()).unwrap());
        assert_eq!((r.width(), r.height()), (fr.w as u32, fr.h as u32));
        let f = c.img.format();
        let sampler = samplers.iter().find(|p| p.1 == c.t.sampler).unwrap().0;
        let m = [c.m.a, c.m.b, c.m.c, c.m.d, c.m.e, c.m.f];
        write!(
            s,
            "{{\"name\":\"{}\",\"sampler\":\"{sampler}\",\"edge\":{},\"m\":{m:?},\"frame\":[{},{},{},{}],\
             \"w\":{},\"h\":{},\"depth\":\"{}\",\"srgb\":{},\"stored\":{},\"input\":",
            c.name,
            edge_json(c.t.base.edge),
            fr.x,
            fr.y,
            fr.w,
            fr.h,
            c.img.width(),
            c.img.height(),
            if f.depth == Depth::U8 { "u8" } else { "f32" },
            f.space == ColorSpace::Srgb,
            c.t.base.light == Light::Stored,
        )
        .unwrap();
        floats(&c.img, &mut s);
        s.push_str(",\"output\":");
        floats(&r, &mut s);
        s.push('}');
        s.push_str(if i + 1 < cases.len() { ",\n" } else { "\n" });
    }
    s.push_str("]\n");
    std::fs::write(std::path::Path::new(dir).join("affine.json"), s).unwrap();
}
