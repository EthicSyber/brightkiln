//! The `brightkiln_batch` document: inputs, output, formats and reading options around a pipeline.

use super::io::{one, payload, put_one, same_by_value, text_names, variant, Ctx, Obj, Text};
use super::steps::{quantize, s, sub};
use super::{read_with, write_with, LoadOptions, Sources};
use crate::compress::Strategy;
use crate::data::{DataError, Document, Kind, Node, NodeId, Value};
use crate::imaging::batch::{
    AnimationIn, AnimationOut, Batch, Existing, FolderInput, Input, Output, OutputFolder, OutputFormat, Pipeline,
    Select, Template,
};
use crate::imaging::{
    bmp, gif, jpeg, png, tiff, webp, ColorSpace, EncodeOptions, Format, FrameLayout, Limits, OpenOptions,
};
use std::path::Path;

text_names!(Existing, "existing-file rule", {
    Existing::Error => "error",
    Existing::Skip => "skip",
    Existing::Replace => "replace",
    Existing::SkipUpToDate => "skip_up_to_date",
});
text_names!(AnimationIn, "animation input rule", { AnimationIn::Keep => "keep", AnimationIn::FirstFrame => "first_frame" });
text_names!(AnimationOut, "animation output rule", {
    AnimationOut::FirstFrame => "first_frame",
    AnimationOut::Error => "error",
    AnimationOut::Frames => "frames",
});
text_names!(png::OutputDepth, "PNG depth", {
    png::OutputDepth::Auto => "auto",
    png::OutputDepth::Eight => "eight",
    png::OutputDepth::Sixteen => "sixteen",
});
text_names!(png::Filter, "PNG filter", {
    png::Filter::None => "none",
    png::Filter::Sub => "sub",
    png::Filter::Up => "up",
    png::Filter::Average => "average",
    png::Filter::Paeth => "paeth",
    png::Filter::Adaptive => "adaptive",
});
text_names!(png::DefaultImage, "PNG default image", {
    png::DefaultImage::Auto => "auto",
    png::DefaultImage::FirstFrame => "first_frame",
});
text_names!(FrameLayout, "frame layout", {
    FrameLayout::Optimized => "optimized",
    FrameLayout::AsGiven => "as_given",
});
text_names!(Strategy, "DEFLATE strategy", {
    Strategy::Default => "default",
    Strategy::HuffmanOnly => "huffman_only",
    Strategy::Rle => "rle",
});
text_names!(bmp::BmpBits, "BMP bits", {
    bmp::BmpBits::Auto => "auto",
    bmp::BmpBits::Palette => "palette",
    bmp::BmpBits::Rgb => "rgb",
    bmp::BmpBits::Rgba => "rgba",
});
text_names!(tiff::BigTiff, "BigTIFF rule", {
    tiff::BigTiff::Auto => "auto",
    tiff::BigTiff::Always => "always",
    tiff::BigTiff::Never => "never",
});
text_names!(gif::Tables, "GIF colour tables", {
    gif::Tables::Auto => "auto",
    gif::Tables::Global => "global",
    gif::Tables::Local => "local",
});

/// Format names, as `{"by_input": {"map": {...}}}` keys.
const FORMATS: &[(&str, Format)] = &[
    ("pnm", Format::Pnm),
    ("png", Format::Png),
    ("jpeg", Format::Jpeg),
    ("bmp", Format::Bmp),
    ("tiff", Format::Tiff),
    ("qoi", Format::Qoi),
    ("webp", Format::WebP),
    ("gif", Format::Gif),
    ("psd", Format::Psd),
];

fn format_name(f: Format) -> &'static str {
    FORMATS.iter().find(|(_, g)| *g == f).map_or("unknown", |(n, _)| n)
}

// ---- inputs ----

impl Text for Select {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Select> {
        let (k, p) = variant(c, n, "selection", &["detected", "all"], &["extensions"])?;
        Some(match k {
            "detected" => Select::Detected,
            "all" => Select::All,
            _ => Select::Extensions(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Select::Detected => s("detected"),
            Select::All => s("all"),
            Select::Extensions(v) => put_one(c, "extensions", v)?,
        })
    }
    fn same(&self, o: &Select) -> bool {
        self == o
    }
}

fn folder_input(o: &mut Obj<'_, '_, '_>, v: &mut FolderInput) {
    let d = FolderInput::new("");
    o.req("path", &mut v.path);
    o.opt("recursive", &mut v.recursive, &d.recursive);
    o.opt("select", &mut v.select, &d.select);
    o.opt("hidden", &mut v.hidden, &d.hidden);
    o.opt("links", &mut v.links, &d.links);
}

impl Text for Input {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Input> {
        let (k, p) = variant(c, n, "input", &[], &["file", "files", "folder"])?;
        Some(match k {
            "file" => Input::File(payload(c, k, p)?),
            "files" => Input::Files(payload(c, k, p)?),
            _ => {
                let mut f = FolderInput::new("");
                sub(c, k, p, |o| folder_input(o, &mut f))?;
                Input::Folder(f)
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Input::File(p) => put_one(c, "file", p)?,
            Input::Files(v) => put_one(c, "files", v)?,
            Input::Folder(f) => {
                let mut f = f.clone();
                one("folder", sub(c, "folder", None, |o| folder_input(o, &mut f))?)
            }
            Input::Bytes { name, .. } => return no_text(c, "an input of bytes", name),
            Input::Image { name, .. } => return no_text(c, "an image in memory", name),
            Input::Animation { name, .. } => return no_text(c, "an animation in memory", name),
        })
    }
    fn same(&self, o: &Input) -> bool {
        self == o
    }
}

fn no_text(c: &mut Ctx<'_>, what: &str, name: &str) -> Option<Value> {
    c.fail_plain(format!("{what} ({}) has no text form", crate::data::json::quote_json(name)));
    None
}

// ---- output ----

impl Text for Template {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Template> {
        let t = String::get(c, n)?;
        match Template::parse(&t) {
            Ok(t) => Some(t),
            Err(e) => {
                c.fail(n, format!("column {} of the template: {}", e.column, e.message));
                None
            }
        }
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::String(self.text().to_string()))
    }
    fn same(&self, o: &Template) -> bool {
        self == o
    }
}

fn output_folder(o: &mut Obj<'_, '_, '_>, v: &mut OutputFolder) {
    let d = OutputFolder::new("");
    o.req("path", &mut v.path);
    o.opt("template", &mut v.template, &d.template);
    o.opt("keep_structure", &mut v.keep_structure, &d.keep_structure);
}

impl Text for Output {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Output> {
        let (k, p) = variant(c, n, "output", &["memory"], &["folder"])?;
        Some(match k {
            "memory" => Output::Memory,
            _ => {
                let mut f = OutputFolder::new("");
                sub(c, k, p, |o| output_folder(o, &mut f))?;
                Output::Folder(f)
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Output::Memory => s("memory"),
            Output::Folder(f) => {
                let mut f = f.clone();
                one("folder", sub(c, "folder", None, |o| output_folder(o, &mut f))?)
            }
            Output::Sink(_) => {
                c.fail_plain("a sink output has no text form");
                return None;
            }
        })
    }
    fn same(&self, o: &Output) -> bool {
        self == o
    }
}

// ---- encoders ----

impl Text for png::Compression {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<png::Compression> {
        let (k, p) = variant(c, n, "PNG compression", &["fast", "default", "small"], &["custom"])?;
        Some(match k {
            "fast" => png::Compression::Fast,
            "default" => png::Compression::Default,
            "small" => png::Compression::Small,
            _ => {
                let (mut level, mut strategy) = (0u8, Strategy::Default);
                sub(c, k, p, |o| png_custom(o, &mut level, &mut strategy))?;
                png::Compression::Custom { level, strategy }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match *self {
            png::Compression::Fast => s("fast"),
            png::Compression::Default => s("default"),
            png::Compression::Small => s("small"),
            png::Compression::Custom { mut level, mut strategy } => {
                one("custom", sub(c, "custom", None, |o| png_custom(o, &mut level, &mut strategy))?)
            }
        })
    }
    fn same(&self, o: &png::Compression) -> bool {
        self == o
    }
}

fn png_custom(o: &mut Obj<'_, '_, '_>, level: &mut u8, strategy: &mut Strategy) {
    o.req("level", level);
    o.check("level", *level <= 9, "the level must be 0 to 9");
    o.req("strategy", strategy);
}

fn png_options(o: &mut Obj<'_, '_, '_>, v: &mut png::EncodeOptions) {
    let d = png::EncodeOptions::default();
    o.opt("depth", &mut v.depth, &d.depth);
    o.some::<ColorSpace>("space", &mut v.space);
    o.opt("dither", &mut v.dither, &d.dither);
    o.opt("reduce", &mut v.reduce, &d.reduce);
    o.opt("filter", &mut v.filter, &d.filter);
    o.opt("compression", &mut v.compression, &d.compression);
    o.opt("interlace", &mut v.interlace, &d.interlace);
    o.opt("idat_size", &mut v.idat_size, &d.idat_size);
    o.check("idat_size", (1..=i32::MAX as u32).contains(&v.idat_size), "idat_size must be 1 to 2147483647");
    o.opt("keep_unsafe_chunks", &mut v.keep_unsafe_chunks, &d.keep_unsafe_chunks);
    o.opt("write_color_tag", &mut v.write_color_tag, &d.write_color_tag);
    o.opt("default_image", &mut v.default_image, &d.default_image);
    o.opt("frame_layout", &mut v.frame_layout, &d.frame_layout);
}

fn bmp_options(o: &mut Obj<'_, '_, '_>, v: &mut bmp::EncodeOptions) {
    o.opt("bits", &mut v.bits, &bmp::EncodeOptions::default().bits);
}

text_names!(jpeg::JpegColor, "JPEG colour", {
    jpeg::JpegColor::Grey => "grey",
    jpeg::JpegColor::YCbCr => "ycbcr",
    jpeg::JpegColor::Rgb => "rgb",
    jpeg::JpegColor::Cmyk => "cmyk",
    jpeg::JpegColor::Ycck => "ycck",
});
text_names!(jpeg::Coding, "JPEG coding", {
    jpeg::Coding::Huffman => "huffman",
    jpeg::Coding::Arithmetic => "arithmetic",
});
text_names!(jpeg::Subsampling, "JPEG chroma subsampling", {
    jpeg::Subsampling::S444 => "4:4:4",
    jpeg::Subsampling::S422 => "4:2:2",
    jpeg::Subsampling::S420 => "4:2:0",
    jpeg::Subsampling::S440 => "4:4:0",
    jpeg::Subsampling::S411 => "4:1:1",
});

impl Text for jpeg::Restart {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<jpeg::Restart> {
        let (k, p) = variant(c, n, "JPEG restart interval", &["none"], &["rows", "mcus"])?;
        Some(match k {
            "none" => jpeg::Restart::None,
            "rows" => jpeg::Restart::Rows(payload(c, k, p)?),
            _ => jpeg::Restart::Mcus(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            jpeg::Restart::None => Some(s("none")),
            jpeg::Restart::Rows(r) => put_one(c, "rows", r),
            jpeg::Restart::Mcus(m) => put_one(c, "mcus", m),
        }
    }
    fn same(&self, o: &jpeg::Restart) -> bool {
        self == o
    }
}

impl Text for jpeg::AlphaFill {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<jpeg::AlphaFill> {
        let (k, p) = variant(c, n, "JPEG alpha rule", &["ignore", "error"], &["flatten"])?;
        Some(match k {
            "ignore" => jpeg::AlphaFill::Ignore,
            "error" => jpeg::AlphaFill::Error,
            _ => jpeg::AlphaFill::Flatten(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            jpeg::AlphaFill::Ignore => Some(s("ignore")),
            jpeg::AlphaFill::Error => Some(s("error")),
            jpeg::AlphaFill::Flatten(rgb) => put_one(c, "flatten", rgb),
        }
    }
    fn same(&self, o: &jpeg::AlphaFill) -> bool {
        self == o
    }
}

fn quant_tables(o: &mut Obj<'_, '_, '_>, v: &mut jpeg::QuantTables) {
    o.req("luma", &mut v.luma);
    o.req("chroma", &mut v.chroma);
}

impl Text for jpeg::QuantTables {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<jpeg::QuantTables> {
        let mut v = jpeg::QuantTables { luma: [0; 64], chroma: [0; 64] };
        let mut o = Obj::new(c, Some(n))?;
        quant_tables(&mut o, &mut v);
        o.finish()?;
        Some(v)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut v = *self;
        let mut o = Obj::new(c, None)?;
        quant_tables(&mut o, &mut v);
        o.finish()
    }
    fn same(&self, o: &jpeg::QuantTables) -> bool {
        self == o
    }
}

fn jpeg_lossless(o: &mut Obj<'_, '_, '_>, v: &mut jpeg::Lossless) {
    let d = jpeg::Lossless::default();
    o.opt("predictor", &mut v.predictor, &d.predictor);
    o.opt("point_transform", &mut v.point_transform, &d.point_transform);
}
super::io::text_struct!(jpeg::Lossless, jpeg_lossless);

fn jpeg_scan(o: &mut Obj<'_, '_, '_>, v: &mut jpeg::Scan) {
    // the components as a list of indices
    let mut comps: Vec<u8> = (0..8).filter(|&c| v.components & (1 << c) != 0).collect();
    o.req("components", &mut comps);
    o.check("components", comps.iter().all(|&c| c < 4), "JPEG scan components are 0 to 3");
    v.components = comps.iter().filter(|&&c| c < 8).fold(0, |m, &c| m | (1 << c));
    o.opt("start", &mut v.start, &0);
    o.opt("end", &mut v.end, &0);
    o.opt("high", &mut v.high, &0);
    o.opt("low", &mut v.low, &0);
}
super::io::text_struct!(jpeg::Scan, jpeg_scan);

impl Text for jpeg::ScanScript {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<jpeg::ScanScript> {
        let v: Vec<jpeg::Scan> = Text::get(c, n)?;
        match jpeg::ScanScript::new(&v) {
            Ok(s) => Some(s),
            Err(e) => {
                c.fail(n, e.message);
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        self.scans().to_vec().put(c)
    }
    fn same(&self, o: &jpeg::ScanScript) -> bool {
        self == o
    }
}

fn jpeg_options(o: &mut Obj<'_, '_, '_>, v: &mut jpeg::EncodeOptions) {
    let d = jpeg::EncodeOptions::default();
    o.opt("quality", &mut v.quality, &d.quality);
    o.some("chroma_quality", &mut v.chroma_quality);
    o.some("tables", &mut v.tables);
    o.opt("subsampling", &mut v.subsampling, &d.subsampling);
    o.some("color", &mut v.color);
    o.opt("progressive", &mut v.progressive, &d.progressive);
    o.opt("optimize", &mut v.optimize, &d.optimize);
    o.opt("restart", &mut v.restart, &d.restart);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    o.opt("write_jfif", &mut v.write_jfif, &d.write_jfif);
    o.opt("write_icc", &mut v.write_icc, &d.write_icc);
    o.opt("write_exif", &mut v.write_exif, &d.write_exif);
    o.opt("write_xmp", &mut v.write_xmp, &d.write_xmp);
    o.opt("write_comments", &mut v.write_comments, &d.write_comments);
    o.opt("write_segments", &mut v.write_segments, &d.write_segments);
    o.opt("precision", &mut v.precision, &d.precision);
    o.some("lossless", &mut v.lossless);
    o.opt("coding", &mut v.coding, &d.coding);
    o.some("scans", &mut v.scans);
    if let Err(e) = jpeg::check_options(v) {
        o.check_all(false, &e.message);
    }
}

fn tiff_jpeg(o: &mut Obj<'_, '_, '_>, v: &mut tiff::JpegOptions) {
    let d = tiff::JpegOptions::default();
    o.opt("quality", &mut v.quality, &d.quality);
    o.some("chroma_quality", &mut v.chroma_quality);
    o.some("tables", &mut v.tables);
    o.opt("subsampling", &mut v.subsampling, &d.subsampling);
    o.some("color", &mut v.color);
    o.opt("optimize", &mut v.optimize, &d.optimize);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    if let Err(e) = jpeg::check_options(&v.jpeg()) {
        o.check_all(false, &e.message);
    }
}
super::io::text_struct!(tiff::JpegOptions, tiff_jpeg);

const TIFF_COMPRESSIONS: &[(&str, tiff::Compression)] = &[
    ("none", tiff::Compression::None),
    ("ccitt1d", tiff::Compression::Ccitt1D),
    ("group3", tiff::Compression::Group3),
    ("group4", tiff::Compression::Group4),
    ("lzw", tiff::Compression::Lzw),
    ("old_jpeg", tiff::Compression::OldJpeg),
    ("jpeg", tiff::Compression::Jpeg),
    ("deflate", tiff::Compression::Deflate),
    ("pack_bits", tiff::Compression::PackBits),
];

impl Text for tiff::Compression {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<tiff::Compression> {
        let units: Vec<&str> = TIFF_COMPRESSIONS.iter().map(|(n, _)| *n).collect();
        let (k, p) = variant(c, n, "TIFF compression", &units, &["other"])?;
        match TIFF_COMPRESSIONS.iter().find(|(n, _)| *n == k) {
            Some((_, v)) => Some(*v),
            None => Some(tiff::Compression::Other(payload(c, k, p)?)),
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match TIFF_COMPRESSIONS.iter().find(|(_, v)| v == self) {
            Some((n, _)) => Some(s(n)),
            None => put_one(c, "other", &self.code()),
        }
    }
    fn same(&self, o: &tiff::Compression) -> bool {
        self == o
    }
}

impl Text for tiff::Predictor {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<tiff::Predictor> {
        let (k, p) = variant(c, n, "TIFF predictor", &["none", "horizontal", "float"], &["other"])?;
        Some(match k {
            "none" => tiff::Predictor::None,
            "horizontal" => tiff::Predictor::Horizontal,
            "float" => tiff::Predictor::Float,
            _ => tiff::Predictor::Other(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            tiff::Predictor::None => s("none"),
            tiff::Predictor::Horizontal => s("horizontal"),
            tiff::Predictor::Float => s("float"),
            tiff::Predictor::Other(v) => put_one(c, "other", v)?,
        })
    }
    fn same(&self, o: &tiff::Predictor) -> bool {
        self == o
    }
}

fn tiles(o: &mut Obj<'_, '_, '_>, w: &mut u32, h: &mut u32) {
    o.req("width", w);
    o.req("height", h);
}

impl Text for tiff::EncodeLayout {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<tiff::EncodeLayout> {
        let (k, p) = variant(c, n, "TIFF layout", &["strips"], &["strip_rows", "tiles"])?;
        Some(match k {
            "strips" => tiff::EncodeLayout::Strips,
            "strip_rows" => tiff::EncodeLayout::StripRows(payload(c, k, p)?),
            _ => {
                let (mut width, mut height) = (0, 0);
                sub(c, k, p, |o| tiles(o, &mut width, &mut height))?;
                tiff::EncodeLayout::Tiles { width, height }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match *self {
            tiff::EncodeLayout::Strips => s("strips"),
            tiff::EncodeLayout::StripRows(r) => put_one(c, "strip_rows", &r)?,
            tiff::EncodeLayout::Tiles { mut width, mut height } => {
                one("tiles", sub(c, "tiles", None, |o| tiles(o, &mut width, &mut height))?)
            }
        })
    }
    fn same(&self, o: &tiff::EncodeLayout) -> bool {
        self == o
    }
}

fn tiff_options(o: &mut Obj<'_, '_, '_>, v: &mut tiff::EncodeOptions) {
    let d = tiff::EncodeOptions::default();
    o.opt("compression", &mut v.compression, &d.compression);
    o.opt("deflate_level", &mut v.deflate_level, &d.deflate_level);
    o.some("predictor", &mut v.predictor);
    o.opt("layout", &mut v.layout, &d.layout);
    o.opt("big_endian", &mut v.big_endian, &d.big_endian);
    o.opt("big_tiff", &mut v.big_tiff, &d.big_tiff);
    o.opt("reduce", &mut v.reduce, &d.reduce);
    o.opt("jpeg", &mut v.jpeg, &d.jpeg);
    if let Err(e) = tiff::check_options(v) {
        o.check_all(false, &e.message);
    }
}

fn webp_options(o: &mut Obj<'_, '_, '_>, v: &mut webp::EncodeOptions) {
    let d = webp::EncodeOptions::default();
    o.opt("effort", &mut v.effort, &d.effort);
    o.check("effort", v.effort <= 9, &format!("WebP effort {} is not 0 to 9", v.effort));
    o.opt("exact", &mut v.exact, &d.exact);
    o.opt("reduce", &mut v.reduce, &d.reduce);
    o.opt("write_icc", &mut v.write_icc, &d.write_icc);
    o.opt("write_exif", &mut v.write_exif, &d.write_exif);
    o.opt("write_xmp", &mut v.write_xmp, &d.write_xmp);
    o.some("lossy", &mut v.lossy);
    o.opt("frames", &mut v.frames, &d.frames);
    o.opt("frame_layout", &mut v.frame_layout, &d.frame_layout);
}

text_names!(webp::FrameKind, "WebP frame kind", {
    webp::FrameKind::Lossless => "lossless",
    webp::FrameKind::Lossy => "lossy",
});

impl Text for webp::FrameCoding {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<webp::FrameCoding> {
        let (k, p) = variant(c, n, "WebP frame coding", &["as_still", "smaller"], &["each"])?;
        Some(match k {
            "as_still" => webp::FrameCoding::AsStill,
            "smaller" => webp::FrameCoding::Smaller,
            _ => webp::FrameCoding::Each(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            webp::FrameCoding::AsStill => Some(s("as_still")),
            webp::FrameCoding::Smaller => Some(s("smaller")),
            webp::FrameCoding::Each(v) => put_one(c, "each", v),
        }
    }
    fn same(&self, o: &webp::FrameCoding) -> bool {
        self == o
    }
}

impl Text for webp::Target {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<webp::Target> {
        let (k, p) = variant(c, n, "WebP target", &["none"], &["size", "psnr"])?;
        Some(match k {
            "none" => webp::Target::None,
            "size" => webp::Target::Size(payload(c, k, p)?),
            _ => webp::Target::Psnr(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            webp::Target::None => Some(s("none")),
            webp::Target::Size(n) => put_one(c, "size", n),
            webp::Target::Psnr(p) => put_one(c, "psnr", p),
        }
    }
    fn same(&self, o: &webp::Target) -> bool {
        match (self, o) {
            (webp::Target::Psnr(a), webp::Target::Psnr(b)) => a.to_bits() == b.to_bits(),
            _ => self == o,
        }
    }
}

text_names!(webp::AlphaFilter, "WebP alpha filter", {
    webp::AlphaFilter::None => "none",
    webp::AlphaFilter::Fast => "fast",
    webp::AlphaFilter::Best => "best",
});

fn webp_alpha(o: &mut Obj<'_, '_, '_>, v: &mut webp::AlphaOptions) {
    let d = webp::AlphaOptions::default();
    o.opt("quality", &mut v.quality, &d.quality);
    o.check("quality", v.quality <= 100, &format!("lossy WebP alpha quality {} is not 0 to 100", v.quality));
    o.opt("filter", &mut v.filter, &d.filter);
    o.opt("effort", &mut v.effort, &d.effort);
    o.check("effort", v.effort <= 1, &format!("lossy WebP alpha effort {} is not 0 or 1", v.effort));
}
super::io::text_struct!(webp::AlphaOptions, webp_alpha);

fn webp_lossy(o: &mut Obj<'_, '_, '_>, v: &mut webp::LossyOptions) {
    let d = webp::LossyOptions::default();
    o.opt("quality", &mut v.quality, &d.quality);
    o.check(
        "quality",
        (0.0..=100.0).contains(&v.quality),
        &format!("lossy WebP quality {} is not 0 to 100", v.quality),
    );
    o.opt("effort", &mut v.effort, &d.effort);
    o.check("effort", v.effort <= 6, &format!("lossy WebP effort {} is not 0 to 6", v.effort));
    o.opt("filter_strength", &mut v.filter_strength, &d.filter_strength);
    o.check(
        "filter_strength",
        v.filter_strength <= 100,
        &format!("lossy WebP filter strength {} is not 0 to 100", v.filter_strength),
    );
    o.opt("strong_filter", &mut v.strong_filter, &d.strong_filter);
    o.opt("sharpness", &mut v.sharpness, &d.sharpness);
    o.check("sharpness", v.sharpness <= 7, &format!("lossy WebP sharpness {} is not 0 to 7", v.sharpness));
    o.opt("auto_filter", &mut v.auto_filter, &d.auto_filter);
    o.opt("segments", &mut v.segments, &d.segments);
    o.check(
        "segments",
        (1..=4).contains(&v.segments),
        &format!("lossy WebP segment count {} is not 1 to 4", v.segments),
    );
    o.opt("sns", &mut v.sns, &d.sns);
    o.check("sns", v.sns <= 100, &format!("lossy WebP SNS {} is not 0 to 100", v.sns));
    o.opt("partitions", &mut v.partitions, &d.partitions);
    o.check("partitions", v.partitions <= 3, &format!("lossy WebP partitions {} is not 0 to 3", v.partitions));
    o.opt("alpha", &mut v.alpha, &d.alpha);
    o.opt("target", &mut v.target, &d.target);
    let bad = match v.target {
        webp::Target::Size(0) => Some("lossy WebP target size 0 is not at least 1 byte".to_string()),
        webp::Target::Psnr(p) if !(1.0..=99.0).contains(&p) => {
            Some(format!("lossy WebP target PSNR {p} is not 1 to 99 dB"))
        }
        _ => None,
    };
    o.check("target", bad.is_none(), &bad.unwrap_or_default());
    o.opt("passes", &mut v.passes, &d.passes);
    o.check("passes", (1..=10).contains(&v.passes), &format!("lossy WebP passes {} is not 1 to 10", v.passes));
}
super::io::text_struct!(webp::LossyOptions, webp_lossy);

fn gif_options(o: &mut Obj<'_, '_, '_>, v: &mut gif::EncodeOptions) {
    let d = gif::EncodeOptions::default();
    let mut q = v.quantize.clone();
    let def = d.quantize.clone();
    // the quantizer's options sit in their own object, with the GIF encoder's defaults
    if o.reading() {
        if let Some(n) = o.node_of("quantize") {
            sub(o.c, "quantize", Some(n), |o| quantize(o, &mut q, &def));
        }
        o.know(&["quantize"]);
    } else {
        o.know(&["quantize"]);
        let same = same_by_value(&q, &def);
        if !same {
            if let Some(x) = sub(o.c, "quantize", None, |o| quantize(o, &mut q, &def)) {
                o.put_value("quantize", x);
            }
        }
    }
    v.quantize = q;
    o.opt("tables", &mut v.tables, &d.tables);
    o.opt("interlace", &mut v.interlace, &d.interlace);
}

impl Text for EncodeOptions {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<EncodeOptions> {
        let (k, p) =
            variant(c, n, "output format", &["pnm", "pfm", "qoi"], &["png", "jpeg", "bmp", "tiff", "webp", "gif"])?;
        Some(match k {
            "pnm" => EncodeOptions::Pnm,
            "pfm" => EncodeOptions::Pfm,
            "qoi" => EncodeOptions::Qoi,
            "png" => {
                let mut v = png::EncodeOptions::default();
                sub(c, k, p, |o| png_options(o, &mut v))?;
                EncodeOptions::Png(v)
            }
            "jpeg" => {
                let mut v = jpeg::EncodeOptions::default();
                sub(c, k, p, |o| jpeg_options(o, &mut v))?;
                EncodeOptions::Jpeg(v)
            }
            "bmp" => {
                let mut v = bmp::EncodeOptions::default();
                sub(c, k, p, |o| bmp_options(o, &mut v))?;
                EncodeOptions::Bmp(v)
            }
            "tiff" => {
                let mut v = tiff::EncodeOptions::default();
                sub(c, k, p, |o| tiff_options(o, &mut v))?;
                EncodeOptions::Tiff(v)
            }
            "webp" => {
                let mut v = webp::EncodeOptions::default();
                sub(c, k, p, |o| webp_options(o, &mut v))?;
                EncodeOptions::WebP(v)
            }
            _ => {
                let mut v = gif::EncodeOptions::default();
                sub(c, k, p, |o| gif_options(o, &mut v))?;
                EncodeOptions::Gif(v)
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            EncodeOptions::Pnm => s("pnm"),
            EncodeOptions::Pfm => s("pfm"),
            EncodeOptions::Qoi => s("qoi"),
            EncodeOptions::Png(v) => {
                let mut v = v.clone();
                one("png", sub(c, "png", None, |o| png_options(o, &mut v))?)
            }
            EncodeOptions::Jpeg(v) => {
                let mut v = v.clone();
                one("jpeg", sub(c, "jpeg", None, |o| jpeg_options(o, &mut v))?)
            }
            EncodeOptions::Bmp(v) => {
                let mut v = *v;
                one("bmp", sub(c, "bmp", None, |o| bmp_options(o, &mut v))?)
            }
            EncodeOptions::Tiff(v) => {
                let mut v = *v;
                one("tiff", sub(c, "tiff", None, |o| tiff_options(o, &mut v))?)
            }
            EncodeOptions::WebP(v) => {
                let mut v = v.clone();
                one("webp", sub(c, "webp", None, |o| webp_options(o, &mut v))?)
            }
            EncodeOptions::Gif(v) => {
                let mut v = v.clone();
                one("gif", sub(c, "gif", None, |o| gif_options(o, &mut v))?)
            }
        })
    }
    fn same(&self, o: &EncodeOptions) -> bool {
        same_by_value(self, o)
    }
}

/// `{"by_input": {"map": ...}}`: an object keyed by input format name, in order.
#[derive(Clone)]
struct FormatMap(Vec<(Format, EncodeOptions)>);

impl Text for FormatMap {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<FormatMap> {
        if n.kind() != Kind::Object {
            c.expected(n, "an object keyed by format name");
            return None;
        }
        let names: Vec<&str> = FORMATS.iter().map(|(n, _)| *n).collect();
        let mut v: Vec<(Format, EncodeOptions)> = Vec::new();
        for (k, x) in n.entries() {
            let Some((_, f)) = FORMATS.iter().find(|(n, _)| *n == k) else {
                c.fail(x, format!("unknown format \"{k}\" (expected {})", super::io::list(&names)));
                return None;
            };
            if v.iter().any(|(g, _)| g == f) {
                c.fail(x, format!("the format \"{k}\" is given twice"));
                return None;
            }
            let e = c.key(k, |c| EncodeOptions::get(c, x))?;
            v.push((*f, e));
        }
        Some(FormatMap(v))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut out: Vec<(String, Value)> = Vec::new();
        for (f, e) in &self.0 {
            let k = format_name(*f);
            if out.iter().any(|(g, _)| g == k) {
                c.fail_plain(format!("the format \"{k}\" is given twice"));
                return None;
            }
            out.push((k.to_string(), c.key(k, |c| e.put(c))?));
        }
        Some(Value::Object(out))
    }
    fn same(&self, o: &FormatMap) -> bool {
        self.0 == o.0
    }
}

fn default_fallback() -> EncodeOptions {
    EncodeOptions::Png(Default::default())
}

fn same_as_input(o: &mut Obj<'_, '_, '_>, options: &mut Vec<EncodeOptions>, fallback: &mut EncodeOptions) {
    o.opt("options", options, &Vec::new());
    o.opt("fallback", fallback, &default_fallback());
}

fn by_input(o: &mut Obj<'_, '_, '_>, map: &mut Vec<(Format, EncodeOptions)>, fallback: &mut EncodeOptions) {
    let mut m = FormatMap(std::mem::take(map));
    o.opt("map", &mut m, &FormatMap(Vec::new()));
    *map = m.0;
    o.opt("fallback", fallback, &default_fallback());
}

impl Text for OutputFormat {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<OutputFormat> {
        let (k, p) = variant(c, n, "output format rule", &[], &["fixed", "same_as_input", "by_input"])?;
        let mut fallback = default_fallback();
        Some(match k {
            "fixed" => OutputFormat::Fixed(payload(c, k, p)?),
            "same_as_input" => {
                let mut options = Vec::new();
                sub(c, k, p, |o| same_as_input(o, &mut options, &mut fallback))?;
                OutputFormat::SameAsInput { options, fallback }
            }
            _ => {
                let mut map = Vec::new();
                sub(c, k, p, |o| by_input(o, &mut map, &mut fallback))?;
                OutputFormat::ByInput { map, fallback }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            OutputFormat::Fixed(e) => put_one(c, "fixed", e)?,
            OutputFormat::SameAsInput { options, fallback } => {
                let (mut options, mut fallback) = (options.clone(), fallback.clone());
                one("same_as_input", sub(c, "same_as_input", None, |o| same_as_input(o, &mut options, &mut fallback))?)
            }
            OutputFormat::ByInput { map, fallback } => {
                let (mut map, mut fallback) = (map.clone(), fallback.clone());
                one("by_input", sub(c, "by_input", None, |o| by_input(o, &mut map, &mut fallback))?)
            }
        })
    }
    fn same(&self, o: &OutputFormat) -> bool {
        same_by_value(self, o)
    }
}

// ---- reading options ----

fn limits(o: &mut Obj<'_, '_, '_>, v: &mut Limits) {
    let d = Limits::default();
    o.opt("max_width", &mut v.max_width, &d.max_width);
    o.opt("max_height", &mut v.max_height, &d.max_height);
    o.opt("max_pixels", &mut v.max_pixels, &d.max_pixels);
    o.opt("max_chunk", &mut v.max_chunk, &d.max_chunk);
    o.opt("max_metadata", &mut v.max_metadata, &d.max_metadata);
    o.opt("max_frames", &mut v.max_frames, &d.max_frames);
    o.opt("max_animation_bytes", &mut v.max_animation_bytes, &d.max_animation_bytes);
}
super::io::text_struct!(Limits, limits);

/// [`OpenOptions`] without `apply_orientation` and `threads` (the run sets them).
pub(super) fn open_options(o: &mut Obj<'_, '_, '_>, v: &mut OpenOptions) {
    let d = OpenOptions::default();
    o.opt("limits", &mut v.limits, &d.limits);
    o.opt("keep_metadata", &mut v.keep_metadata, &d.keep_metadata);
    o.opt("strict", &mut v.strict, &d.strict);
    o.opt("allow_partial", &mut v.allow_partial, &d.allow_partial);
    o.opt("expand_palette", &mut v.expand_palette, &d.expand_palette);
    o.opt("max_file_bytes", &mut v.max_file_bytes, &d.max_file_bytes);
    o.opt("page", &mut v.page, &d.page);
}
super::io::text_struct!(OpenOptions, open_options);

// ---- the document ----

/// The batch document's keys, in order.
fn batch_doc(o: &mut Obj<'_, '_, '_>, b: &mut Batch) {
    let write = super::steps_version(&b.pipeline.steps);
    super::header_up_to(o, "brightkiln_batch", super::PIPELINE_VERSION, write);
    if o.c.failed() {
        return;
    }
    // the open options first: the pictures the steps name are decoded with them
    if o.reading() {
        if let Some(n) = o.node_of("open") {
            if let Some(open) = o.c.key("open", |c| OpenOptions::get(c, n)) {
                if let Some(env) = o.c.read_env() {
                    // a picture is one image: the page is for the inputs
                    env.open = OpenOptions { page: 0, ..open };
                }
            }
        }
    }
    let d = Batch::new(Pipeline::new(), Output::Memory);
    o.opt("inputs", &mut b.inputs, &d.inputs);
    o.req("steps", &mut b.pipeline.steps);
    o.req("output", &mut b.output);
    o.opt("output_format", &mut b.format, &d.format);
    o.opt("existing", &mut b.existing, &d.existing);
    o.opt("animation_in", &mut b.animation_in, &d.animation_in);
    o.opt("animation_out", &mut b.animation_out, &d.animation_out);
    o.opt("open", &mut b.open, &d.open);
}

/// Reads a batch document.
pub(super) fn read(doc: &Document, node: NodeId, o: &LoadOptions, sources: Sources) -> Result<Batch, DataError> {
    let blank = Batch::new(Pipeline::new(), Output::Memory);
    let (mut b, sources) = read_with(doc, node, o, (OpenOptions::default(), sources), blank, batch_doc)?;
    b.pipeline.sources = sources;
    Ok(b)
}

/// Writes a batch document.
pub(super) fn write(b: &Batch, base: &Path) -> Result<Value, DataError> {
    write_with(b, base, &b.pipeline.sources, batch_doc)
}

// ---- a batch's settings (C and Python) ----

/// The settings a batch document gives besides its inputs, steps and output.
#[derive(Clone)]
struct Settings {
    format: OutputFormat,
    existing: Existing,
    animation_in: AnimationIn,
    animation_out: AnimationOut,
    open: OpenOptions,
}

impl Settings {
    fn of(b: &Batch) -> Settings {
        Settings {
            format: b.format.clone(),
            existing: b.existing,
            animation_in: b.animation_in,
            animation_out: b.animation_out,
            open: b.open,
        }
    }
}

/// The settings' keys, as the batch document writes them.
fn settings(o: &mut Obj<'_, '_, '_>, v: &mut Settings) {
    let d = Settings::of(&Batch::new(Pipeline::new(), Output::Memory));
    o.opt("output_format", &mut v.format, &d.format);
    o.opt("existing", &mut v.existing, &d.existing);
    o.opt("animation_in", &mut v.animation_in, &d.animation_in);
    o.opt("animation_out", &mut v.animation_out, &d.animation_out);
    o.opt("open", &mut v.open, &d.open);
}

/// Sets the keys `text` gives of `output_format`, `existing`, `animation_in`, `animation_out` and `open` (as the
/// batch document writes them); keys left out keep their values, and nothing changes when the text is refused.
pub(crate) fn settings_from_text(b: &mut Batch, text: &str) -> Result<(), DataError> {
    let s = super::doc::read_obj(text, Settings::of(b), settings)?;
    (b.format, b.existing, b.animation_in, b.animation_out, b.open) =
        (s.format, s.existing, s.animation_in, s.animation_out, s.open);
    Ok(())
}

/// Every key of the settings, defaults included (for writing).
fn all_settings(o: &mut Obj<'_, '_, '_>, v: &mut Settings) {
    o.req("output_format", &mut v.format);
    o.req("existing", &mut v.existing);
    o.req("animation_in", &mut v.animation_in);
    o.req("animation_out", &mut v.animation_out);
    o.req("open", &mut v.open);
}

/// The batch's settings as text, every key written (defaults too).
pub(crate) fn settings_to_text(b: &Batch) -> Result<String, DataError> {
    super::doc::write_obj(&Settings::of(b), all_settings)
}
