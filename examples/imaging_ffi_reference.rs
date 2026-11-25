//! Writes the Rust imaging results for python/tests/test_imaging_rust.py to compare with the same calls made from
//! Python (through the C API): source rasters, files encoded with a list of option texts, those files decoded with
//! a list of decoding option texts, conversions and probes. Usage: `cargo run --example imaging_ffi_reference --
//! OUT_DIR` (writes OUT_DIR/cases.json and one raw file per raster or encoded file). Each case holds the option
//! text exactly as written here; Python builds its keyword arguments from it.

use brightkiln::imaging::{
    self, ColorSpace, ConvertOptions, Depth, EncodeOptions, ErrorKind, ImageMeta, ImagingError, Mode, OpenOptions,
    PixelFormat, Raster,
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
    j.push_str("\n]\n}\n");
    std::fs::write(out.join("cases.json"), j).unwrap();
}
