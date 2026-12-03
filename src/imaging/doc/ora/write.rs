//! Writing an OpenRaster archive: the baked layers to `stack.xml` and PNG files.

use super::bake::Baker;
use super::{about, zerr, OraFile, OraOptions, MIMETYPE};
use crate::compress::zip::{EntryOptions, ZipWriter};
use crate::compress::Strategy;
use crate::data::{self, Value};
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{bkimage, Content, Document, Layer, RenderOptions};
use crate::imaging::png::{self, Compression, OutputDepth};
use crate::imaging::{Depth, ErrorKind, ImageMeta, ImagingError, PixelFormat, Raster, Runner};

/// The spec version written.
const VERSION: &str = "0.0.6";
/// The thumbnail's longest side.
const THUMB: u32 = 256;

/// The `svg:` operation of a blend mode, if OpenRaster has one.
pub(super) fn op_name(b: BlendMode) -> Option<&'static str> {
    use BlendMode::*;
    Some(match b {
        Normal => "svg:src-over",
        Multiply => "svg:multiply",
        Screen => "svg:screen",
        Overlay => "svg:overlay",
        Darken => "svg:darken",
        Lighten => "svg:lighten",
        ColorDodge => "svg:color-dodge",
        ColorBurn => "svg:color-burn",
        HardLight => "svg:hard-light",
        SoftLight => "svg:soft-light",
        Difference => "svg:difference",
        Add => "svg:plus",
        Hue => "svg:hue",
        Saturation => "svg:saturation",
        Color => "svg:color",
        Luminosity => "svg:luminosity",
        Exclusion | Subtract | Divide => return None,
    })
}

/// Whether a character may appear in XML 1.0.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

struct Out {
    /// Raster, file name, in file order.
    files: Vec<(Raster, String)>,
    warnings: Vec<ImagingError>,
}

impl Out {
    fn name(&mut self, n: &str) -> String {
        if n.chars().all(xml_char) {
            return n.to_string();
        }
        let fixed: String = n.chars().map(|c| if xml_char(c) { c } else { '\u{FFFD}' }).collect();
        self.warnings.push(about(&fixed, "its name held characters XML cannot: written as U+FFFD"));
        fixed
    }

    fn op(&mut self, l: &Layer) -> &'static str {
        match op_name(l.blend) {
            Some(n) => n,
            None => {
                // only hidden layers keep a mode OpenRaster lacks after baking (and pass-through groups,
                // which do not use theirs)
                self.warnings.push(about(&l.name, "a blend mode OpenRaster lacks: written as normal"));
                "svg:src-over"
            }
        }
    }

    fn element(&mut self, l: &Layer, depth: Depth) -> Option<Value> {
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut a = |k: &str, v: String| attrs.push((k.to_string(), v));
        let name = self.name(&l.name);
        let op = self.op(l);
        if l.mask.is_some() {
            self.warnings.push(about(&l.name, "a mask on a hidden pass-through group: left out"));
        }
        match &l.content {
            Content::Pixels { raster, x, y } => {
                let src = format!("data/{:03}.png", self.files.len() + 1);
                let r = if raster.width() == 0 || raster.height() == 0 {
                    self.warnings.push(about(&l.name, "an empty layer: written as one transparent pixel"));
                    Raster::new(1, 1, if depth == Depth::U16 { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 })
                        .ok()?
                } else {
                    raster.clone()
                };
                self.files.push((r, src.clone()));
                a("composite-op", op.to_string());
                if l.locked {
                    a("edit-locked", "true".into());
                }
                a("name", name);
                a("opacity", l.opacity.to_string());
                a("src", src);
                a("visibility", vis(l.visible));
                a("x", x.to_string());
                a("y", y.to_string());
                Some(Value::Element { name: "layer".into(), attrs, children: Vec::new() })
            }
            Content::Group { children, pass_through } => {
                a("composite-op", op.to_string());
                if l.locked {
                    a("edit-locked", "true".into());
                }
                a("isolation", if *pass_through { "auto" } else { "isolate" }.into());
                a("name", name);
                a("opacity", l.opacity.to_string());
                a("visibility", vis(l.visible));
                let kids = self.stack(children, depth);
                Some(Value::Element { name: "stack".into(), attrs, children: kids })
            }
            Content::Adjustment(_) | Content::Text(_) => {
                // baked or left out by now (text layers are baked first)
                self.warnings.push(about(&l.name, "an adjustment layer: left out"));
                None
            }
        }
    }

    /// A stack's elements, the top layer first.
    fn stack(&mut self, s: &[Layer], depth: Depth) -> Vec<Value> {
        s.iter().rev().filter_map(|l| self.element(l, depth)).collect()
    }
}

fn vis(v: bool) -> String {
    if v { "visible" } else { "hidden" }.to_string()
}

fn png_options(depth: Depth, level: u8) -> png::EncodeOptions {
    png::EncodeOptions {
        depth: if depth == Depth::U16 { OutputDepth::Sixteen } else { OutputDepth::Auto },
        compression: Compression::Custom { level, strategy: Strategy::default() },
        ..png::EncodeOptions::default()
    }
}

/// The flattened document with its metadata; what of the metadata PNG cannot hold is changed or left out, each
/// with a warning: an ICC profile name it cannot hold is renamed, then text, then unknown chunks, then all of it.
fn merged(
    flat: &Raster,
    meta: &ImageMeta,
    po: &png::EncodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Vec<u8>, ImagingError> {
    let mut m = meta.clone();
    let mut warn = |what: String| warnings.push(ImagingError::new(ErrorKind::Format, what));
    if !m.jpeg_segments.is_empty() {
        m.jpeg_segments.clear();
        warn("the metadata's JPEG application segments: left out (mergedimage.png cannot hold them)".into());
    }
    loop {
        let e = match png::encode_with(flat, &m, po) {
            Ok(b) => return Ok(b),
            Err(e) if matches!(e.kind, ErrorKind::Format | ErrorKind::Invalid) => e,
            Err(e) => return Err(e),
        };
        let why = e.message;
        if let Some(icc) = m.icc.as_mut().filter(|i| why.contains("ICC profile name") && i.name != "ICC profile") {
            icc.name = "ICC profile".into();
            warn(format!("the metadata's ICC profile renamed \"ICC profile\" ({why})"));
        } else if !m.text.is_empty() {
            m.text.clear();
            warn(format!("the metadata's text: left out ({why})"));
        } else if !m.png_chunks.is_empty() {
            m.png_chunks.clear();
            warn(format!("the metadata's unknown PNG chunks: left out ({why})"));
        } else if !m.is_empty() {
            m = ImageMeta::default();
            warn(format!("the metadata: left out ({why})"));
        } else {
            return Err(ImagingError::new(ErrorKind::Format, why));
        }
    }
}

pub(super) fn write(doc: &Document, o: &OraOptions) -> Result<OraFile, ImagingError> {
    let ro = RenderOptions { threads: o.threads, cancel: o.cancel.clone() };
    let mut baker = Baker::new(doc, ro.clone());
    let layers = baker.bake()?;
    let mut out = Out { files: Vec::new(), warnings: baker.warnings };
    if doc.linear_light() {
        let w = "linear light: not kept (other apps blend the layers on stored values; mergedimage.png is drawn in it)";
        out.warnings.insert(0, ImagingError::new(ErrorKind::Format, w));
    }
    if !doc.guides().is_empty() {
        let w = "guides: not kept (OpenRaster has no place for them)";
        out.warnings.push(ImagingError::new(ErrorKind::Format, w));
    }
    let depth = doc.depth();
    let kids = out.stack(&layers, depth);

    let mut attrs = vec![
        ("version".to_string(), VERSION.to_string()),
        ("w".to_string(), doc.width().to_string()),
        ("h".to_string(), doc.height().to_string()),
    ];
    if let Some((x, y)) = doc.meta().density.and_then(|d| d.dpi()) {
        let r = |v: f64| (v.round() as i64).clamp(1, i32::MAX as i64).to_string();
        attrs.push(("xres".to_string(), r(x)));
        attrs.push(("yres".to_string(), r(y)));
    }
    let root = Value::Element {
        name: "image".into(),
        attrs,
        children: vec![Value::Element { name: "stack".into(), attrs: Vec::new(), children: kids }],
    };
    let xml = data::Document::from_value(&root)
        .and_then(|d| {
            let wo = data::WriteOptions { indent: 2, xml_declaration: true, ..data::WriteOptions::default() };
            d.to_xml(d.root(), &wo)
        })
        .map_err(|e| ImagingError::invalid(format!("stack.xml: {e}")))?;

    let po = png_options(depth, o.level);
    let runner = match &o.cancel {
        Some(c) => Runner::new(o.threads).with_cancel(c.clone()),
        None => Runner::new(o.threads),
    };
    let pngs = runner.items(out.files.len(), |k| png::encode(&out.files[k].0, &po))?;
    let flat = doc.flatten(&ro)?;
    let thumb = bkimage::shrink(flat.clone(), Some(THUMB), o.threads)?;
    let thumb = png::encode(&thumb, &png_options(Depth::U8, o.level))?;
    // RGBA as it is (so significant bits and the background colour keep their form), with the metadata's own
    // colour tags only: an sRGB chunk the document's metadata lacks would read back into it
    let mo = png::EncodeOptions { write_color_tag: false, reduce: false, ..po.clone() };
    let merged = merged(&flat, doc.meta(), &mo, &mut out.warnings)?;

    let mut z = ZipWriter::new(Vec::new());
    let stored = EntryOptions::stored();
    let deflated = EntryOptions { level: o.level, ..EntryOptions::default() };
    z.add("mimetype", MIMETYPE, &stored).map_err(zerr)?;
    z.add("stack.xml", xml.as_bytes(), &deflated).map_err(zerr)?;
    for ((_, name), bytes) in out.files.iter().zip(&pngs) {
        z.add(name, bytes, &stored).map_err(zerr)?;
    }
    z.add("Thumbnails/thumbnail.png", &thumb, &stored).map_err(zerr)?;
    z.add("mergedimage.png", &merged, &stored).map_err(zerr)?;
    let data = z.finish().map_err(zerr)?;
    Ok(OraFile { data, warnings: out.warnings })
}
