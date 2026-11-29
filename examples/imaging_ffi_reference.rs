//! Writes the Rust imaging results for python/tests/test_imaging_rust.py to compare with the same calls made from
//! Python (through the C API): source rasters, files encoded with a list of option texts, those files decoded with
//! a list of decoding option texts, conversions and probes; animations encoded, decoded and composed, TIFF pages,
//! and metadata entries written to files; every step applied to every source (5c); the golden batch document run
//! and a memory batch (5d). Usage: `cargo run --example imaging_ffi_reference --
//! OUT_DIR` (writes OUT_DIR/cases.json and one raw file per raster or encoded file). Each case holds the option
//! text exactly as written here; Python builds its keyword arguments from it.

use brightkiln::imaging::batch::{LoadOptions, Pipeline, Sources, Step};
use brightkiln::imaging::{
    self, tiff, AnimFrame, AnimatedRaster, Blend, ChunkPlace, ColorSpace, ComposeOptions, ConvertOptions, Delay, Depth,
    Dispose, EncodeOptions, ErrorKind, ImageMeta, ImagingError, Mode, OpenOptions, PixelFormat, Raster, RawChunk,
    RawSegment, TextEntry, TextKind,
};
use std::fmt::Write as _;

#[path = "../tests/support/doc_fix.rs"]
mod doc_fix;
use std::path::Path;

/// Encoding option texts, tried on every source.
const ENCODE: &[&str] = &[
    r#""qoi""#,
    r#""pnm""#,
    r#""pfm""#,
    r#"{"png": {}}"#,
    r#"{"png": {"reduce": false, "filter": "paeth", "compression": "fast"}}"#,
    r#"{"png": {"interlace": true, "compression": "small"}}"#,
    r#"{"jpeg": {}}"#,
    r#"{"jpeg": {"quality": 90, "subsampling": "4:4:4", "progressive": true}}"#,
    r#"{"jpeg": {"quality": 40, "optimize": false, "restart": {"rows": 1}}}"#,
    r#"{"jpeg": {"precision": 12}}"#,
    r#"{"bmp": {}}"#,
    r#"{"bmp": {"bits": "rgba"}}"#,
    r#"{"tiff": {}}"#,
    r#"{"tiff": {"compression": "lzw", "big_endian": true}}"#,
    r#"{"tiff": {"compression": "jpeg", "jpeg": {"quality": 70}}}"#,
    r#"{"webp": {}}"#,
    r#"{"webp": {"effort": 0, "exact": true}}"#,
    r#"{"webp": {"lossy": {"quality": 60}}}"#,
    r#"{"webp": {"lossy": {"quality": 82.5, "effort": 6, "alpha": {"quality": 40}}}}"#,
    r#"{"gif": {}}"#,
    r#"{"gif": {"interlace": true}}"#,
];

/// Decoding option texts, tried on every file.
const OPEN: &[&str] = &[
    "{}",
    r#"{"expand_palette": true}"#,
    r#"{"apply_orientation": false}"#,
    r#"{"keep_metadata": false}"#,
    r#"{"limits": {"max_pixels": 500}}"#,
];

/// Conversion targets and option texts, tried on every source.
const CONVERT: &[&str] = &["{}", r#"{"luma_linear": true}"#, r#"{"dither": {"ordered": {"size": 4}}}"#];

fn targets() -> Vec<PixelFormat> {
    vec![
        PixelFormat::GREY8,
        PixelFormat::GREY16,
        PixelFormat::RGB8,
        PixelFormat::RGBA8,
        PixelFormat::RGBA_F32,
        PixelFormat::new(Mode::GreyAlpha, Depth::U8),
        PixelFormat::new(Mode::Cmyk, Depth::U8),
    ]
}

fn sources() -> Vec<(&'static str, Raster)> {
    let mut px = Vec::new();
    for y in 0..23u32 {
        for x in 0..37u32 {
            px.extend_from_slice(&[(x * 7 + y) as u8, (y * 11) as u8, (x * y) as u8, (255 - x * 3) as u8]);
        }
    }
    let photo = Raster::from_bytes(37, 23, PixelFormat::RGBA8, &px).unwrap();
    let mut g = Vec::new();
    for i in 0..(19 * 13u32) {
        g.extend_from_slice(&((i * 257) as u16).to_ne_bytes());
    }
    let grey16 = Raster::from_bytes(19, 13, PixelFormat::GREY16, &g).unwrap();
    let idx: Vec<u8> = (0..(16 * 9u32)).map(|i| (i % 5) as u8).collect();
    let mut indexed = Raster::from_bytes(16, 9, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    indexed
        .set_palette(vec![[0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 255, 0], [9, 9, 9, 255]])
        .unwrap();
    let d = ConvertOptions::default();
    vec![
        ("photo", photo.clone()),
        ("grey16", grey16),
        ("indexed", indexed),
        ("rgb8", photo.convert(PixelFormat::RGB8, &d).unwrap()),
        ("rgba_f32", photo.convert(PixelFormat::RGBA_F32, &d).unwrap()),
        ("cmyk", photo.convert(PixelFormat::new(Mode::Cmyk, Depth::U8), &d).unwrap()),
    ]
}

fn q(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn fmt_json(f: PixelFormat) -> String {
    let mode = ["grey", "grey_alpha", "rgb", "rgba", "indexed", "cmyk"][[
        Mode::Grey,
        Mode::GreyAlpha,
        Mode::Rgb,
        Mode::Rgba,
        Mode::Indexed,
        Mode::Cmyk,
    ]
    .iter()
    .position(|&m| m == f.mode)
    .unwrap()];
    let depth = match f.depth {
        Depth::U8 => "u8",
        Depth::U16 => "u16",
        Depth::F32 => "f32",
    };
    let space = if f.space == ColorSpace::Srgb { "srgb" } else { "linear" };
    format!("[{}, {}, {}]", q(mode), q(depth), q(space))
}

fn raster_json(r: &Raster, file: &str) -> String {
    let pal: Vec<String> = r.palette().iter().map(|c| format!("[{}, {}, {}, {}]", c[0], c[1], c[2], c[3])).collect();
    format!(
        "{{\"width\": {}, \"height\": {}, \"format\": {}, \"palette\": [{}], \"file\": {}}}",
        r.width(),
        r.height(),
        fmt_json(r.format()),
        pal.join(", "),
        q(file)
    )
}

fn error_json(e: &ImagingError) -> String {
    let kind = match e.kind {
        ErrorKind::Limit => "limit",
        ErrorKind::Format => "format",
        ErrorKind::Io => "io",
        ErrorKind::Invalid => "invalid",
        ErrorKind::Cancelled => "cancelled",
    };
    let off = e.offset.map_or("null".to_string(), |o| o.to_string());
    format!("{{\"kind\": {}, \"message\": {}, \"offset\": {}}}", q(kind), q(&e.to_string()), off)
}

fn opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("null".to_string(), |x| x.to_string())
}

fn meta_json(m: &ImageMeta) -> String {
    format!(
        "{{\"orientation\": {}, \"gamma\": {}, \"density\": {}, \"icc\": {}, \"exif\": {}}}",
        m.orientation.exif(),
        opt(m.gamma),
        opt(m.density.map(|d| {
            let unit = match d.unit {
                imaging::DensityUnit::Unknown => "unknown",
                imaging::DensityUnit::Meter => "meter",
                imaging::DensityUnit::Inch => "inch",
            };
            format!("[{}, {}, {}]", d.x, d.y, q(unit))
        })),
        opt(m.icc.as_ref().map(|p| p.data.len())),
        opt(m.exif.as_ref().map(|e| e.len()))
    )
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: imaging_ffi_reference OUT_DIR");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let mut j = String::from("{\n\"sources\": [\n");
    let srcs = sources();
    for (i, (name, r)) in srcs.iter().enumerate() {
        let file = format!("src_{name}.raw");
        std::fs::write(out.join(&file), r.to_bytes()).unwrap();
        let _ = writeln!(
            j,
            "{{\"name\": {}, \"raster\": {}}}{}",
            q(name),
            raster_json(r, &file),
            if i + 1 < srcs.len() { "," } else { "" }
        );
    }
    let mut meta = ImageMeta { gamma: Some(45455), ..ImageMeta::default() };
    meta.density = Some(imaging::Density { x: 300, y: 300, unit: imaging::DensityUnit::Inch });
    j.push_str("],\n\"encode\": [\n");
    let mut files = Vec::new();
    let mut first = true;
    for (name, r) in &srcs {
        for (k, text) in ENCODE.iter().enumerate() {
            let opts = EncodeOptions::from_text(text).unwrap();
            for with_meta in [false, true] {
                let m = if with_meta { meta.clone() } else { ImageMeta::default() };
                let res = match imaging::encode(r, &m, &opts) {
                    Ok(b) => {
                        let file = format!("enc_{name}_{k}_{}.bin", with_meta as u8);
                        std::fs::write(out.join(&file), &b).unwrap();
                        files.push(file.clone());
                        format!("\"file\": {}", q(&file))
                    }
                    Err(e) => format!("\"error\": {}", error_json(&e)),
                };
                let _ = write!(
                    j,
                    "{}{{\"source\": {}, \"options\": {}, \"meta\": {}, {res}}}",
                    if first { "" } else { ",\n" },
                    q(name),
                    q(text),
                    with_meta
                );
                first = false;
            }
        }
    }
    // damaged and cut files
    let png = std::fs::read(out.join(files.iter().find(|f| f.starts_with("enc_photo_3_0")).unwrap())).unwrap();
    let mut bad = png.clone();
    bad[40] ^= 0xff;
    let cut = png[..png.len() * 2 / 3].to_vec();
    for (f, b) in [("damaged.png", bad), ("cut.png", cut), ("junk.bin", b"not an image at all".to_vec())] {
        std::fs::write(out.join(f), b).unwrap();
        files.push(f.to_string());
    }
    j.push_str("\n],\n\"decode\": [\n");
    let mut first = true;
    for f in &files {
        let b = std::fs::read(out.join(f)).unwrap();
        for text in OPEN {
            let o = OpenOptions::from_text(text).unwrap();
            let res = match imaging::decode(&b, &o) {
                Ok(d) => {
                    let file = format!(
                        "dec_{}_{}.raw",
                        f.trim_end_matches(".bin"),
                        OPEN.iter().position(|t| t == text).unwrap()
                    );
                    std::fs::write(out.join(&file), d.raster.to_bytes()).unwrap();
                    format!(
                        "\"raster\": {}, \"format\": {}, \"meta\": {}, \"warnings\": {}",
                        raster_json(&d.raster, &file),
                        q(&d.format.name().to_ascii_lowercase()),
                        meta_json(&d.meta),
                        d.warnings.len()
                    )
                }
                Err(e) => format!("\"error\": {}", error_json(&e)),
            };
            let probe = match imaging::probe(&b) {
                Ok(p) => format!(
                    "[{}, {}, {}, {}, {}, {}]",
                    q(&p.format.name().to_ascii_lowercase()),
                    p.width,
                    p.height,
                    p.bytes_per_pixel,
                    p.animated,
                    opt(p.frames)
                ),
                Err(_) => "null".to_string(),
            };
            let _ = write!(
                j,
                "{}{{\"file\": {}, \"options\": {}, \"probe\": {probe}, {res}}}",
                if first { "" } else { ",\n" },
                q(f),
                q(text)
            );
            first = false;
        }
    }
    j.push_str("\n],\n\"convert\": [\n");
    let mut first = true;
    for (name, r) in &srcs {
        for (t, to) in targets().into_iter().enumerate() {
            for (k, text) in CONVERT.iter().enumerate() {
                let res = match r.convert(to, &ConvertOptions::from_text(text).unwrap()) {
                    Ok(c) => {
                        let file = format!("conv_{name}_{t}_{k}.raw");
                        std::fs::write(out.join(&file), c.to_bytes()).unwrap();
                        format!("\"raster\": {}", raster_json(&c, &file))
                    }
                    Err(e) => format!("\"error\": {}", error_json(&e)),
                };
                let _ = write!(
                    j,
                    "{}{{\"source\": {}, \"to\": {}, \"options\": {}, {res}}}",
                    if first { "" } else { ",\n" },
                    q(name),
                    fmt_json(to),
                    q(text)
                );
                first = false;
            }
        }
    }
    j.push_str("\n],\n");
    animations(out, &mut j);
    pages_and_entries(out, &mut j);
    j.push_str(",\n");
    operations(out, &srcs, &mut j);
    j.push_str(",\n");
    batches(out, &mut j);
    j.push_str(",\n");
    views(out, &mut j);
    j.push_str("}\n");
    std::fs::write(out.join("cases.json"), j).unwrap();
}

/// Animation encoding option texts.
const ANIM_ENCODE: &[&str] = &[
    r#"{"gif": {}}"#,
    r#"{"gif": {"interlace": true}}"#,
    r#"{"png": {}}"#,
    r#"{"png": {"frame_layout": "as_given"}}"#,
    r#"{"webp": {}}"#,
    r#"{"webp": {"frame_layout": "as_given", "effort": 1}}"#,
    r#"{"webp": {"lossy": {"quality": 70}}}"#,
    r#""qoi""#,
];

/// Canvas option texts.
const COMPOSE: &[&str] =
    &["{}", r#"{"format": {"mode": "rgba", "depth": "u16"}}"#, r#"{"background": "file_colour", "over": "libwebp"}"#];

fn tile(w: u32, h: u32, k: u32) -> Raster {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if (x + y + k).is_multiple_of(7) { 0 } else { 255 };
            v.extend_from_slice(&[(x * 9 + k * 40) as u8, (y * 13 + k) as u8, (k * 70) as u8, a]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v).unwrap()
}

fn sample_animations() -> Vec<(&'static str, AnimatedRaster)> {
    let mut a = AnimatedRaster::new(24, 18);
    a.plays = 3;
    a.background = Some([10, 20, 30, 255]);
    a.frames.push(AnimFrame::new(tile(24, 18, 0), Delay::from_ms(100)));
    a.frames.push(AnimFrame {
        x: 4,
        y: 3,
        dispose: Dispose::Background,
        blend: Blend::Over,
        ..AnimFrame::new(tile(10, 9, 1), Delay::from_ms(40))
    });
    a.frames.push(AnimFrame {
        x: 9,
        y: 5,
        dispose: Dispose::Previous,
        blend: Blend::Over,
        ..AnimFrame::new(tile(12, 11, 2), Delay { num: 7, den: 0 })
    });
    let b = AnimatedRaster::from_canvases((0..4).map(|k| (tile(16, 12, k / 2), Delay::from_ms(50 + k * 10))), true)
        .unwrap();
    vec![("moving", a), ("cropped", b)]
}

fn anim_json(out: &Path, name: &str, a: &AnimatedRaster) -> String {
    let mut frames = Vec::new();
    for (i, f) in a.frames.iter().enumerate() {
        let file = format!("{name}_f{i}.raw");
        std::fs::write(out.join(&file), f.raster.to_bytes()).unwrap();
        let dispose = ["none", "background", "previous"]
            [[Dispose::None, Dispose::Background, Dispose::Previous].iter().position(|&d| d == f.dispose).unwrap()];
        let blend = if f.blend == Blend::Over { "over" } else { "source" };
        frames.push(format!(
            "{{\"raster\": {}, \"x\": {}, \"y\": {}, \"delay\": [{}, {}], \"dispose\": {}, \"blend\": {}}}",
            raster_json(&f.raster, &file),
            f.x,
            f.y,
            f.delay.num,
            f.delay.den,
            q(dispose),
            q(blend)
        ));
    }
    let bg = a.background.map_or("null".to_string(), |c| format!("[{}, {}, {}, {}]", c[0], c[1], c[2], c[3]));
    format!(
        "{{\"width\": {}, \"height\": {}, \"plays\": {}, \"background\": {bg}, \"frames\": [{}]}}",
        a.width,
        a.height,
        a.plays,
        frames.join(", ")
    )
}

fn animations(out: &Path, j: &mut String) {
    j.push_str("\"animations\": [\n");
    let anims = sample_animations();
    let mut files = Vec::new();
    for (i, (name, a)) in anims.iter().enumerate() {
        let mut enc = Vec::new();
        for (k, text) in ANIM_ENCODE.iter().enumerate() {
            let res = match imaging::encode_animated(a, &EncodeOptions::from_text(text).unwrap()) {
                Ok(b) => {
                    let file = format!("anim_{name}_{k}.bin");
                    std::fs::write(out.join(&file), &b).unwrap();
                    files.push(file.clone());
                    format!("\"file\": {}", q(&file))
                }
                Err(e) => format!("\"error\": {}", error_json(&e)),
            };
            enc.push(format!("{{\"options\": {}, {res}}}", q(text)));
        }
        let mut canv = Vec::new();
        for (k, text) in COMPOSE.iter().enumerate() {
            let o = ComposeOptions::from_text(text).unwrap();
            let mut list = Vec::new();
            for (f, c) in a.canvases(&o).unwrap().enumerate() {
                let c = c.unwrap();
                let file = format!("canvas_{name}_{k}_{f}.raw");
                std::fs::write(out.join(&file), c.to_bytes()).unwrap();
                list.push(raster_json(&c, &file));
            }
            canv.push(format!("{{\"options\": {}, \"canvases\": [{}]}}", q(text), list.join(", ")));
        }
        let _ = writeln!(
            j,
            "{{\"name\": {}, \"animation\": {}, \"encode\": [{}], \"compose\": [{}]}}{}",
            q(name),
            anim_json(out, name, a),
            enc.join(", "),
            canv.join(", "),
            if i + 1 < anims.len() { "," } else { "" }
        );
    }
    j.push_str("],\n\"anim_decode\": [\n");
    let mut first = true;
    for f in &files {
        let b = std::fs::read(out.join(f)).unwrap();
        for (k, text) in ["{}", r#"{"limits": {"max_frames": 2}}"#].iter().enumerate() {
            let res = match imaging::decode_animated(&b, &OpenOptions::from_text(text).unwrap()) {
                Ok(d) => format!(
                    "\"animation\": {}, \"format\": {}, \"warnings\": {}",
                    anim_json(out, &format!("dec_{}_{k}", f.trim_end_matches(".bin")), &d.animation),
                    q(&d.format.name().to_ascii_lowercase()),
                    d.warnings.len()
                ),
                Err(e) => format!("\"error\": {}", error_json(&e)),
            };
            let _ =
                write!(j, "{}{{\"file\": {}, \"options\": {}, {res}}}", if first { "" } else { ",\n" }, q(f), q(text));
            first = false;
        }
    }
    j.push_str("\n],\n");
}

fn entries_meta() -> ImageMeta {
    let mut m = ImageMeta::default();
    m.text.push(TextEntry::new("Title", "A test"));
    m.text.push(TextEntry { compressed: true, ..TextEntry::new("Description", "long words ".repeat(20).as_str()) });
    m.text.push(TextEntry {
        language: "fr".into(),
        translated_key: "Auteur".into(),
        kind: TextKind::Utf8,
        ..TextEntry::new("Author", "Élodie")
    });
    m.png_chunks.push(RawChunk { name: *b"teSt", data: vec![1, 2, 3], place: ChunkPlace::BeforeIdat });
    m.jpeg_segments.push(RawSegment { marker: 0xE5, data: b"app five".to_vec() });
    m
}

fn pages_and_entries(out: &Path, j: &mut String) {
    let pics = [
        tile(9, 7, 0),
        tile(5, 4, 1).convert(PixelFormat::GREY16, &ConvertOptions::default()).unwrap(),
        tile(12, 3, 2),
    ];
    let mut list = Vec::new();
    for (i, p) in pics.iter().enumerate() {
        let file = format!("page_{i}.raw");
        std::fs::write(out.join(&file), p.to_bytes()).unwrap();
        list.push(raster_json(p, &file));
    }
    let meta = ImageMeta::default();
    let mut enc = Vec::new();
    for (k, text) in [r#"{"tiff": {}}"#, r#"{"tiff": {"compression": "lzw", "big_endian": true}}"#].iter().enumerate() {
        let EncodeOptions::Tiff(o) = EncodeOptions::from_text(text).unwrap() else { unreachable!() };
        let refs: Vec<_> = pics.iter().map(|p| (p, &meta)).collect();
        let b = tiff::encode_pages(&refs, &o).unwrap();
        let file = format!("pages_{k}.tif");
        std::fs::write(out.join(&file), &b).unwrap();
        let info: Vec<String> = tiff::pages(&b)
            .unwrap()
            .iter()
            .map(|p| {
                format!(
                    "[{}, {}, {}, {}, {}]",
                    p.width,
                    p.height,
                    p.bits_per_sample,
                    p.compression.code(),
                    p.ifd_offset
                )
            })
            .collect();
        enc.push(format!("{{\"options\": {}, \"file\": {}, \"pages\": [{}]}}", q(text), q(&file), info.join(", ")));
    }
    let _ = writeln!(j, "\"pages\": {{\"sources\": [{}], \"encode\": [{}]}},", list.join(", "), enc.join(", "));
    let m = entries_meta();
    let r = tile(11, 7, 0);
    std::fs::write(out.join("entries_src.raw"), r.to_bytes()).unwrap();
    let mut enc = Vec::new();
    for (k, text) in [r#"{"png": {}}"#, r#"{"jpeg": {}}"#, r#"{"webp": {}}"#].iter().enumerate() {
        let b = imaging::encode(&r, &m, &EncodeOptions::from_text(text).unwrap()).unwrap();
        let file = format!("entries_{k}.bin");
        std::fs::write(out.join(&file), &b).unwrap();
        enc.push(format!("{{\"options\": {}, \"file\": {}}}", q(text), q(&file)));
    }
    let _ = writeln!(
        j,
        "\"entries\": {{\"source\": {}, \"encode\": [{}]}}",
        raster_json(&r, "entries_src.raw"),
        enc.join(", ")
    );
}

/// One text for every step (two for `meta`), naming the pictures `logo`, `mask`, `grey` (the source's size) and the
/// bytes `icc`; tests/ffi_imaging_ops.rs runs the same list through C.
const STEPS: &[&str] = &[
    r#"{"auto_orient": {}}"#,
    r#"{"orient": {"orientation": "rotate90"}}"#,
    r#"{"rotate": {"degrees": 17.5, "sampler": "bilinear"}}"#,
    r#"{"crop": {"rect": [2, 3, 10, 8]}}"#,
    r#"{"pad": {"left": 1, "top": 2, "right": 3, "bottom": 4, "edge": {"constant": [1, 0, 0, 1]}}}"#,
    r#"{"pad_to": {"width": 40, "height": 30, "anchor": "top_left", "edge": "mirror"}}"#,
    r#"{"resize": {"long_edge": 20, "sampler": "mitchell"}}"#,
    r#"{"gaussian_blur": {"sigma_x": 1.5, "sigma_y": 0.5}}"#,
    r#"{"box_blur": {"radius_x": 2}}"#,
    r#"{"sharpen": {"amount": 0.7}}"#,
    r#"{"unsharp_mask": {"amount": 1.2, "sigma": 1.5, "threshold": 0.01}}"#,
    r#"{"convolve": {"kernel": {"width": 3, "height": 1, "weights": [0.25, 0.5, 0.25]}}}"#,
    r#"{"median": {"radius": 1, "shape": "disk"}}"#,
    r#"{"morphology": {"op": "erode", "radius": 2}}"#,
    r#"{"add_noise": {"kind": {"gaussian": {"sigma": 0.1}}, "seed": 7}}"#,
    r#"{"detect_edges": {"operator": "scharr"}}"#,
    r#"{"brightness_contrast": {"brightness": 0.1, "contrast": 1.3}}"#,
    r#"{"exposure": {"stops": 0.5}}"#,
    r#"{"gamma": {"gamma": 2.2}}"#,
    r#"{"levels": {"master": {"in_black": 0.1, "in_white": 0.9, "gamma": 1.2}}}"#,
    r#"{"curves": {"red": [[0, 0], [0.5, 0.6], [1, 1]]}}"#,
    r#"{"invert": {}}"#,
    r#"{"posterize": {"levels": 3}}"#,
    r#"{"threshold": {"level": 0.4}}"#,
    r#"{"hsl": {"hue": 30, "saturation": 1.2}}"#,
    r#"{"vibrance": {"amount": 0.5}}"#,
    r#"{"color_balance": {"midtones": [0.1, 0, -0.1]}}"#,
    r#"{"white_balance": {"temperature": 4500}}"#,
    r#"{"greyscale": {}}"#,
    r#"{"channel_mixer": {"matrix": [[0, 1, 0, 0, 0], [1, 0, 0, 0, 0], [0, 0, 1, 0, 0], [0, 0, 0, 1, 0]]}}"#,
    r#"{"auto_levels": {"clip": 0.01}}"#,
    r#"{"auto_contrast": {}}"#,
    r#"{"equalize": {"by": "luma"}}"#,
    r#"{"set_alpha": {"value": 0.5}}"#,
    r#"{"multiply_alpha": {"factor": 0.5}}"#,
    r#"{"overlay": {"image": "logo", "anchor": "bottom_right", "margin": [1, 1], "opacity": 0.7, "mask": {"image": "mask"}}}"#,
    r#"{"convert": {"format": {"mode": "grey", "depth": "u16"}}}"#,
    r#"{"quantize": {"colors": 8, "dither": {"diffusion": {"kernel": "atkinson", "serpentine": true}}}}"#,
    r#"{"transform": {"moves": [{"rotate": 15}, {"scale": [1.2, 0.8]}], "sampler": "catmull_rom"}}"#,
    r#"{"resize_by": {"sx": 0.6, "sy": 1.4}}"#,
    r#"{"crop_subpixel": {"x": 1.25, "y": 0.5, "width": 12, "height": 9}}"#,
    r#"{"alpha_to_grey": {}}"#,
    r#"{"alpha_from_grey": {"grey": "grey"}}"#,
    r#"{"meta": {"set_text": {"key": "Title", "value": "x"}}}"#,
    r#"{"meta": {"set_icc": {"file": "icc", "name": "mine"}}}"#,
    r#"{"resize_by": {"sx": 0, "sy": 1}}"#,
    r#"{"crop": {"rect": [500, 0, 5, 5]}}"#,
];

/// The pictures the steps name: a logo, a mask, a grey image of `w` x `h` and ICC bytes.
fn step_pictures(w: u32, h: u32) -> (Raster, Raster, Raster, Vec<u8>) {
    let mut logo = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
    logo.fill([0.2, 0.4, 0.6, 0.8]);
    let mut mask = Raster::new(5, 3, PixelFormat::GREY8).unwrap();
    mask.set_pixel(1, 1, [1.0; 4]);
    let mut grey = Raster::new(w, h, PixelFormat::GREY8).unwrap();
    for y in 0..h {
        for x in 0..w {
            grey.set_pixel(x, y, [((x + y) % 4) as f32 / 3.0; 4]);
        }
    }
    let icc = (0..300u32).map(|v| (v * 13 % 256) as u8).collect();
    (logo, mask, grey, icc)
}

/// Every step on every source, with metadata holding an orientation and a title: the result's raster (or error),
/// and its metadata fields and text entries.
fn operations(out: &Path, srcs: &[(&str, Raster)], j: &mut String) {
    let mut meta = ImageMeta { orientation: imaging::Orientation::Rotate90, ..ImageMeta::default() };
    meta.text.push(TextEntry::new("Title", "old"));
    j.push_str("\"operations\": [\n");
    let mut first = true;
    for (name, r) in srcs {
        let (logo, mask, grey, icc) = step_pictures(r.width(), r.height());
        let mut sources = Sources::default();
        sources.image("logo", &logo);
        sources.image("mask", &mask);
        sources.image("grey", &grey);
        sources.bytes("icc", &icc);
        let pics = [("logo", &logo), ("mask", &mask), ("grey", &grey)];
        for (k, p) in pics {
            std::fs::write(out.join(format!("pic_{name}_{k}.raw")), p.to_bytes()).unwrap();
        }
        let pic_json: Vec<String> =
            pics.iter().map(|(k, p)| format!("{}: {}", q(k), raster_json(p, &format!("pic_{name}_{k}.raw")))).collect();
        for (i, text) in STEPS.iter().enumerate() {
            let mut src = sources.clone();
            let st = match Step::from_text(text, &LoadOptions::default(), &mut src) {
                Ok(st) => st,
                Err(e) => {
                    let _ = write!(
                        j,
                        "{}{{\"source\": {}, \"step\": {}, \"text_error\": {}}}",
                        if first { "" } else { ",\n" },
                        q(name),
                        q(text),
                        q(&e.to_string())
                    );
                    first = false;
                    continue;
                }
            };
            let sname = st.name().to_string();
            let res = match Pipeline::new().then(st).apply(r, &meta, &Default::default()) {
                Ok(a) => {
                    let file = format!("op_{name}_{i}.raw");
                    std::fs::write(out.join(&file), a.raster.to_bytes()).unwrap();
                    let text: Vec<String> =
                        a.meta.text.iter().map(|t| format!("[{}, {}]", q(&t.key), q(&t.value))).collect();
                    format!(
                        "\"raster\": {}, \"meta\": {}, \"text\": [{}]",
                        raster_json(&a.raster, &file),
                        meta_json(&a.meta),
                        text.join(", ")
                    )
                }
                Err(e) => {
                    let prefix = format!("step 0 ({sname}): ");
                    let e = ImagingError { message: e.message.strip_prefix(&prefix).unwrap_or(&e.message).into(), ..e };
                    format!("\"error\": {}", error_json(&e))
                }
            };
            let _ = write!(
                j,
                "{}{{\"source\": {}, \"step\": {}, \"pictures\": {{{}}}, \"icc\": [{}], {res}}}",
                if first { "" } else { ",\n" },
                q(name),
                q(text),
                pic_json.join(", "),
                icc.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ")
            );
            first = false;
        }
    }
    j.push_str("\n]\n");
}

/// The golden batch document's job folder (tests/batch_text/full.json and the files it names) written twice,
/// `rust_job` and `py_job`; the Rust run in `rust_job` (2 threads, 2 in flight) gives the report text and each
/// output's bytes, which python/tests/test_imaging_rust.py compares with its run in `py_job`. A memory batch of
/// three rasters through the same steps gives the memory outputs' bytes.
fn batches(out: &Path, j: &mut String) {
    use brightkiln::imaging::batch::{Batch, Input, Output, Pipeline, RunOptions};
    let picture = |w: u32, h: u32, seed: u32| {
        let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
        for y in 0..h {
            for x in 0..w {
                let v = |k: u32| ((x * 37 + y * 11 + seed * k) % 255) as f32 / 255.0;
                r.set_pixel(x, y, [v(3), v(5), v(7), 1.0]);
            }
        }
        r
    };
    let enc = |r: &Raster, o: &EncodeOptions| imaging::encode(r, &ImageMeta::default(), o).unwrap();
    let png = || EncodeOptions::from_text(r#"{"png": {}}"#).unwrap();
    let mut files: Vec<(&str, Vec<u8>)> = vec![
        ("job.json", include_bytes!("../tests/batch_text/full.json").to_vec()),
        ("single.bmp", enc(&picture(40, 30, 1), &EncodeOptions::from_text(r#"{"bmp": {}}"#).unwrap())),
        ("loose/one.png", enc(&picture(20, 50, 2), &png())),
        ("loose/two.qoi", enc(&picture(16, 16, 3), &EncodeOptions::Qoi)),
        ("photos/a.png", enc(&picture(64, 48, 4), &png())),
        ("photos/skipped.qoi", enc(&picture(8, 8, 5), &EncodeOptions::Qoi)),
        ("art/logo.png", enc(&picture(12, 6, 20), &png())),
    ];
    let mut anim = AnimatedRaster::new(30, 20);
    for k in 0..3 {
        anim.frames.push(AnimFrame::new(picture(30, 20, 10 + k), Delay::from_ms(100)));
    }
    files.push((
        "photos/deep/moving.gif",
        imaging::encode_animated(&anim, &EncodeOptions::from_text(r#"{"gif": {}}"#).unwrap()).unwrap(),
    ));
    let mut mask = Raster::new(12, 6, PixelFormat::GREY8).unwrap();
    mask.fill([0.5, 0.5, 0.5, 1.0]);
    files.push(("art/mask.png", enc(&mask, &png())));
    files.push(("art/profile.icc", (0..300u32).map(|v| (v % 253) as u8).collect()));
    for job in ["rust_job", "py_job"] {
        for (name, b) in &files {
            let p = out.join(job).join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
    }
    let root = out.join("rust_job");
    let batch = Batch::load(root.join("job.json"), &Default::default()).unwrap();
    let report = batch.run(&RunOptions { threads: 2, in_flight: 2, ..RunOptions::default() });
    std::fs::write(out.join("batch_report.json"), report.to_text(&root)).unwrap();
    let outs: Vec<String> = report
        .items
        .iter()
        .flat_map(|i| i.outputs.iter())
        .map(|o| q(o.path.as_ref().unwrap().strip_prefix(&root).unwrap().to_str().unwrap()))
        .collect();
    // memory: three rasters through the golden steps but the overlay (its picture would be a file)
    let mut mem = Batch::new(Pipeline::new(), Output::Memory);
    mem.pipeline.steps = batch.pipeline.steps.iter().filter(|s| s.name() != "overlay").cloned().collect();
    mem.pipeline.sources = batch.pipeline.sources.clone();
    for k in 0..3u32 {
        mem.inputs.push(Input::Image {
            name: format!("m{k}.png"),
            raster: picture(30 + k, 20, k),
            meta: ImageMeta::default(),
        });
    }
    let mr = mem.run(&Default::default());
    let mut mfiles = Vec::new();
    for (k, it) in mr.items.iter().enumerate() {
        let f = format!("mem_{k}.bin");
        std::fs::write(out.join(&f), it.outputs[0].bytes.as_ref().unwrap()).unwrap();
        mfiles.push(q(&f));
    }
    let _ = writeln!(
        j,
        "\"batches\": {{\"report\": \"batch_report.json\", \"outputs\": [{}], \"memory\": [{}], \"memory_summary\": {}}}",
        outs.join(", "),
        mfiles.join(", "),
        q(&mr.summary())
    );
}

/// Canvas views (0.34 3a3): `doc_fix` documents saved as `.bkimage` (a selection in some), and what views of them
/// show at several zooms, pans, scales and settings.
fn views(out: &Path, j: &mut String) {
    use brightkiln::imaging::doc::{Combine, Grid, Guide, Outline, SelectOp, View, ViewSettings};
    j.push_str("\"views\": [\n");
    let mut first = true;
    for seed in 0..4u64 {
        let depth = if seed % 2 == 1 { imaging::Depth::U16 } else { imaging::Depth::U8 };
        let mut doc = doc_fix::random_doc(seed + 40, 260 + seed as u32 * 20, 180, depth, 4);
        if seed < 2 {
            let op = SelectOp::Ellipse { x: 30.0, y: 20.0, w: 150.0, h: 110.0, antialias: true };
            doc.select(op, Combine::Replace).unwrap();
        }
        let file = format!("view_doc_{seed}.bkimage");
        std::fs::write(out.join(&file), doc.to_bkimage(&Default::default()).unwrap()).unwrap();
        let scale = [1.0, 2.0, 1.5, 1.0][seed as usize];
        let mut s = ViewSettings::default();
        let mut guides = Vec::new();
        let text = match seed {
            0 => {
                s.grid = Some(Grid::new(40.0, 4));
                r#"{"grid": {"spacing": 40, "subdivisions": 4}}"#.to_string()
            }
            1 => {
                s.outline = Outline::Static([250, 20, 20]);
                s.edge = None;
                guides = vec![Guide::Vertical(50.5), Guide::Horizontal(-4.0)];
                r#"{"outline": {"static": [250, 20, 20]}, "edge": null, "guides": [{"vertical": 50.5}, {"horizontal": -4}]}"#
                    .to_string()
            }
            2 => {
                s.bounds = doc.ids().first().copied();
                s.checker_size = 5.0;
                s.pixel_grid = Some(3.0);
                format!(r#"{{"bounds": {}, "checker_size": 5, "pixel_grid": 3}}"#, s.bounds.unwrap().get())
            }
            _ => String::from("{}"),
        };
        for (k, (zoom, pan)) in
            [(0.3, (5.0, -7.0)), (0.5, (0.0, 0.0)), (1.0, (-60.0, 20.0)), (2.0, (33.0, 9.0)), (8.0, (-400.0, -300.0))]
                .into_iter()
                .enumerate()
        {
            let mut v = View::new(150, 100, scale).unwrap();
            v.set_settings(s.clone()).unwrap();
            v.set_guides(guides.clone()).unwrap();
            let phase = (seed as u8 + k as u8) * 3;
            v.set_ants_phase(phase);
            let anchor = (20.0 + k as f64 * 9.0, 30.0);
            v.set_zoom(zoom, Some(anchor)).unwrap();
            v.update(&doc);
            v.pan_by(pan.0, pan.1).unwrap();
            let r = v.render(&doc).unwrap();
            let shown = format!("view_{seed}_{k}.raw");
            std::fs::write(out.join(&shown), r.to_bytes()).unwrap();
            if !first {
                j.push_str(",\n");
            }
            first = false;
            let _ = write!(
                j,
                "{{\"doc\": {}, \"size\": [150, 100], \"scale\": {scale}, \"settings\": {}, \"phase\": {phase}, \
                 \"zoom\": {zoom}, \"anchor\": [{}, {}], \"pan\": [{}, {}], \"origin\": [{}, {}], \"pixels\": {}}}",
                q(&file),
                q(&text),
                anchor.0,
                anchor.1,
                pan.0,
                pan.1,
                v.origin().0,
                v.origin().1,
                q(&shown)
            );
        }
    }
    j.push_str("\n]");
}
