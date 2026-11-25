//! Writes the Rust imaging results for python/tests/test_imaging_rust.py to compare with the same calls made from
//! Python (through the C API): source rasters, files encoded with a list of option texts, those files decoded with
//! a list of decoding option texts, conversions and probes; animations encoded, decoded and composed, TIFF pages,
//! and metadata entries written to files. Usage: `cargo run --example imaging_ffi_reference --
//! OUT_DIR` (writes OUT_DIR/cases.json and one raw file per raster or encoded file). Each case holds the option
//! text exactly as written here; Python builds its keyword arguments from it.

use brightkiln::imaging::{
    self, tiff, AnimFrame, AnimatedRaster, Blend, ChunkPlace, ColorSpace, ComposeOptions, ConvertOptions, Delay, Depth,
    Dispose, EncodeOptions, ErrorKind, ImageMeta, ImagingError, Mode, OpenOptions, PixelFormat, Raster, RawChunk,
    RawSegment, TextEntry, TextKind,
};
use std::fmt::Write as _;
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
