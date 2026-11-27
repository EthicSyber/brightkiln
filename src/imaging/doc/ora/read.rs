//! Reading an OpenRaster archive into a document.

use super::write::op_name;
use super::{zerr, MIMETYPE};
use crate::compress::zip::{Method, ZipReader};
use crate::data::{self, Kind, Node};
use crate::imaging::composite::BlendMode;
use crate::imaging::convert::ConvertOptions;
use crate::imaging::doc::{Content, DocFormat, Document, Layer, LoadOptions, Loaded, MAX_DEPTH};
use crate::imaging::{
    self, Density, DensityUnit, Depth, ErrorKind, Format, ImageMeta, ImagingError, OpenOptions, Raster,
};
use std::collections::HashMap;
use std::io::Cursor;

/// A layer as `stack.xml` gives it, before its pixels are known.
enum Item {
    Layer { attrs: Attrs, src: Option<String> },
    Stack { attrs: Attrs, isolate: bool, children: Vec<Item> },
}

/// The attributes both share.
struct Attrs {
    name: String,
    visible: bool,
    locked: bool,
    opacity: f32,
    blend: BlendMode,
    x: i32,
    y: i32,
}

struct Reader<'a, 'o> {
    zip: ZipReader<Cursor<&'a [u8]>>,
    o: &'o LoadOptions,
    warnings: Vec<ImagingError>,
    /// Each layer file read so far, by name: its pixels, or `None` when it is skipped.
    files: HashMap<String, Option<Raster>>,
    count: usize,
}

/// Where in `stack.xml` a node is, for messages.
fn place(n: &Node<'_>) -> String {
    let p = n.pos();
    format!("stack.xml line {}", p.line)
}

fn warn(w: &mut Vec<ImagingError>, msg: String) {
    w.push(ImagingError::new(ErrorKind::Format, msg));
}

/// The blend mode of an `svg:` operation (`None`: not one we draw; the Porter-Duff ones included).
fn blend_of(op: &str) -> Option<BlendMode> {
    BlendMode::ALL.iter().copied().find(|&b| op_name(b) == Some(op))
}

impl Reader<'_, '_> {
    fn check_cancel(&self) -> Result<(), ImagingError> {
        if self.o.cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(ImagingError::cancelled());
        }
        Ok(())
    }

    fn attrs(&mut self, n: &Node<'_>, stack: bool) -> Attrs {
        let mut a = Attrs {
            name: n.attr("name").unwrap_or("").to_string(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            x: 0,
            y: 0,
        };
        let w = &mut self.warnings;
        let at = place(n);
        if let Some(v) = n.attr("visibility") {
            match v {
                "visible" => {}
                "hidden" => a.visible = false,
                _ => warn(w, format!("{at}: visibility \"{v}\" is not visible or hidden: taken as visible")),
            }
        }
        if let Some(v) = n.attr("edit-locked") {
            match v {
                "true" => a.locked = true,
                "false" => {}
                _ => warn(w, format!("{at}: edit-locked \"{v}\" is not true or false: taken as false")),
            }
        }
        if let Some(v) = n.attr("opacity") {
            match v.trim().parse::<f32>() {
                Ok(f) if (0.0..=1.0).contains(&f) => a.opacity = f,
                Ok(f) if f.is_finite() => {
                    a.opacity = f.clamp(0.0, 1.0);
                    warn(w, format!("{at}: opacity {v} is outside 0 to 1: taken as {}", a.opacity));
                }
                _ => warn(w, format!("{at}: opacity \"{v}\" is not a number: taken as 1")),
            }
        }
        if let Some(v) = n.attr("composite-op") {
            match blend_of(v) {
                Some(BlendMode::Add) => {
                    a.blend = BlendMode::Add;
                    warn(w, format!("{at}: svg:plus read as Add (partly transparent pixels may differ from svg:plus)"));
                }
                Some(b) => a.blend = b,
                None => warn(w, format!("{at}: composite-op \"{v}\" is not one brightkiln draws: taken as normal")),
            }
        }
        if !stack {
            for (k, slot) in [("x", &mut a.x), ("y", &mut a.y)] {
                if let Some(v) = n.attr(k) {
                    match v.trim().parse::<i32>() {
                        Ok(i) => *slot = i,
                        Err(_) => warn(w, format!("{at}: {k} \"{v}\" is not a whole number: taken as 0")),
                    }
                }
            }
        }
        a
    }

    /// The children of a `stack` element, top first as in the file.
    fn stack(&mut self, n: &Node<'_>, depth: usize) -> Result<Vec<Item>, ImagingError> {
        if depth > MAX_DEPTH {
            return Err(ImagingError::limit(format!("{}: stacks nest more than {MAX_DEPTH} deep", place(n))));
        }
        let mut out = Vec::new();
        for c in n.items() {
            if c.kind() != Kind::Element {
                continue;
            }
            let name = c.name().unwrap_or("");
            match name {
                "layer" | "stack" => {
                    self.count += 1;
                    if self.count > self.o.max_layers {
                        return Err(ImagingError::limit("the file holds more layers than the limits allow"));
                    }
                }
                _ => {}
            }
            match name {
                "layer" => {
                    let attrs = self.attrs(&c, false);
                    let src = c.attr("src").map(str::to_string);
                    if src.is_none() {
                        let msg = format!("{}: a layer without src", place(&c));
                        if !self.o.open.allow_partial {
                            return Err(ImagingError::format(msg));
                        }
                        warn(&mut self.warnings, format!("{msg}: read as an empty layer"));
                    }
                    out.push(Item::Layer { attrs, src });
                }
                "stack" => {
                    let attrs = self.attrs(&c, true);
                    let isolate = match c.attr("isolation") {
                        None | Some("isolate") => true,
                        Some("auto") => false,
                        Some(v) => {
                            warn(
                                &mut self.warnings,
                                format!("{}: isolation \"{v}\" is not isolate or auto: taken as isolate", place(&c)),
                            );
                            true
                        }
                    };
                    let children = self.stack(&c, depth + 1)?;
                    out.push(Item::Stack { attrs, isolate, children });
                }
                "text" => warn(&mut self.warnings, format!("{}: a text element: skipped", place(&c))),
                other => warn(&mut self.warnings, format!("{}: an unknown element <{other}>: skipped", place(&c))),
            }
        }
        Ok(out)
    }

    /// A layer file decoded (cached by name), `None` when it is skipped with a warning.
    fn file(&mut self, src: &str) -> Result<Option<Raster>, ImagingError> {
        if let Some(r) = self.files.get(src) {
            return Ok(r.clone());
        }
        self.check_cancel()?;
        let r = self.decode(src)?;
        self.files.insert(src.to_string(), r.clone());
        Ok(r)
    }

    fn decode(&mut self, src: &str) -> Result<Option<Raster>, ImagingError> {
        let partial = self.o.open.allow_partial;
        let fail = |w: &mut Vec<ImagingError>, msg: String| -> Result<Option<Raster>, ImagingError> {
            if partial {
                warn(w, format!("{msg}: read as an empty layer"));
                Ok(Some(empty()))
            } else {
                Err(ImagingError::format(msg))
            }
        };
        let Some(i) = self.zip.index_of(src) else {
            return fail(&mut self.warnings, format!("the layer file \"{src}\" is not in the archive"));
        };
        let bytes = match self.zip.read(i) {
            Ok(b) => b,
            Err(e) if e.kind == crate::compress::ErrorKind::Limit => return Err(zerr(e)),
            Err(e) => return fail(&mut self.warnings, format!("the layer file \"{src}\": {}", zerr(e).message)),
        };
        if Format::detect(&bytes).is_none() {
            let svg = src.to_ascii_lowercase().ends_with(".svg") || bytes.trim_ascii_start().starts_with(b"<");
            let what = if svg { "an SVG file" } else { "not an image file of a known format" };
            warn(&mut self.warnings, format!("the layer file \"{src}\" is {what}: the layer is skipped"));
            return Ok(None);
        }
        match imaging::decode(&bytes, &self.o.open) {
            Ok(p) => {
                for w in p.warnings {
                    self.warnings
                        .push(ImagingError { message: format!("the layer file \"{src}\": {}", w.message), ..w });
                }
                Ok(Some(p.raster))
            }
            Err(e) if matches!(e.kind, ErrorKind::Limit | ErrorKind::Cancelled) => Err(e),
            Err(e) => fail(&mut self.warnings, format!("the layer file \"{src}\": {}", e.message)),
        }
    }

    /// Every layer file the items name, decoded.
    fn decode_all(&mut self, items: &[Item]) -> Result<(), ImagingError> {
        for it in items {
            match it {
                Item::Layer { src: Some(s), .. } => {
                    self.file(s)?;
                }
                Item::Layer { .. } => {}
                Item::Stack { children, .. } => self.decode_all(children)?,
            }
        }
        Ok(())
    }
}

/// An empty pixel layer's raster (converted to the document's format when placed).
fn empty() -> Raster {
    Raster::new(0, 0, imaging::PixelFormat::RGBA8).expect("a raster of no pixels")
}

fn wide(r: &Raster) -> bool {
    r.format().depth != Depth::U8
}

struct Build<'d> {
    doc: &'d Document,
    files: &'d HashMap<String, Option<Raster>>,
    bytes: u64,
    max: u64,
    warnings: Vec<ImagingError>,
}

impl Build<'_> {
    /// The items of a stack as layers, bottom first; `scale` is an `auto` stack's opacity carried into them.
    fn layers(&mut self, items: Vec<Item>, scale: f32) -> Result<Vec<Layer>, ImagingError> {
        let mut out = Vec::with_capacity(items.len());
        for it in items.into_iter().rev() {
            if let Some(l) = self.layer(it, scale)? {
                out.push(l);
            }
        }
        Ok(out)
    }

    fn layer(&mut self, it: Item, scale: f32) -> Result<Option<Layer>, ImagingError> {
        Ok(Some(match it {
            Item::Layer { attrs, src } => {
                let raster = match &src {
                    Some(s) => match self.files.get(s).cloned().flatten() {
                        Some(r) => r,
                        None => return Ok(None),
                    },
                    None => empty(),
                };
                let raster = self.fit(raster)?;
                let mut l = Layer::pixels_at(&attrs.name, raster, attrs.x, attrs.y);
                set(&mut l, &attrs, scale);
                l
            }
            Item::Stack { attrs, isolate, children } => {
                let mut l = Layer::group(&attrs.name);
                let inner = if isolate { 1.0 } else { attrs.opacity * scale };
                let kids = self.layers(children, inner)?;
                l.content = Content::Group { children: kids, pass_through: !isolate };
                set(&mut l, &attrs, scale);
                if !isolate {
                    // an auto stack's opacity is in its children
                    l.opacity = 1.0;
                }
                l
            }
        }))
    }

    /// A layer's raster in the document's format, counted against the limit.
    fn fit(&mut self, r: Raster) -> Result<Raster, ImagingError> {
        let fmt = self.doc.format();
        self.bytes = self.bytes.saturating_add(r.width() as u64 * r.height() as u64 * fmt.bytes_per_pixel() as u64);
        if self.bytes > self.max {
            return Err(ImagingError::limit("the document's pixels are more than the limits allow"));
        }
        if r.format() == fmt {
            return Ok(r);
        }
        if r.width() == 0 || r.height() == 0 {
            return Raster::new(r.width(), r.height(), fmt);
        }
        if r.format().depth == Depth::F32 && !self.warnings.iter().any(|w| w.message.starts_with("float samples")) {
            warn(&mut self.warnings, "float samples were clamped to 0..1 and stored in 16 bits".into());
        }
        r.convert(fmt, &ConvertOptions::default())
    }
}

fn set(l: &mut Layer, a: &Attrs, scale: f32) {
    l.visible = a.visible;
    l.locked = a.locked;
    l.opacity = a.opacity * scale;
    l.blend = a.blend;
}

/// The density from `mergedimage.png`, unless `stack.xml`'s `xres` and `yres` say otherwise.
fn density(meta: &mut ImageMeta, res: Option<(u32, u32)>) {
    let Some((x, y)) = res else { return };
    let agrees = meta.density.and_then(|d| d.dpi()).is_some_and(|(dx, dy)| {
        let r = |v: f64| (v.round() as i64).clamp(1, i32::MAX as i64) as u32;
        (r(dx), r(dy)) == (x, y)
    });
    if !agrees {
        meta.density = Some(Density { x, y, unit: DensityUnit::Inch });
    }
}

pub(super) fn read(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
    let zip = ZipReader::from_bytes(bytes, &o.zip).map_err(zerr)?;
    let mut r = Reader { zip, o, warnings: Vec::new(), files: HashMap::new(), count: 0 };

    // mimetype
    match r.zip.index_of("mimetype") {
        Some(i) => {
            let e = &r.zip.entries()[i];
            if i != 0 || e.method != Method::Stored {
                warn(&mut r.warnings, "the mimetype entry is not the first entry, stored, as the spec asks".into());
            }
            let m = r.zip.read(i).map_err(zerr)?;
            if m.trim_ascii() != MIMETYPE {
                return Err(ImagingError::format("the mimetype entry is not image/openraster"));
            }
        }
        None => return Err(ImagingError::format("not an OpenRaster file: no mimetype entry")),
    }

    // stack.xml
    let Some(si) = r.zip.index_of("stack.xml") else {
        return Err(ImagingError::format("the OpenRaster file has no stack.xml"));
    };
    let max_xml = o.open.limits.max_metadata;
    if r.zip.entries()[si].size > max_xml {
        return Err(ImagingError::limit("stack.xml is larger than the limits allow"));
    }
    let text = r.zip.read(si).map_err(zerr)?;
    let mut ro = data::ReadOptions::default();
    ro.limits.max_input = max_xml;
    ro.limits.max_nodes = o.max_layers.saturating_mul(8).saturating_add(1024);
    let xml = data::Document::read_xml(&text, &ro).map_err(|e| ImagingError::format(format!("stack.xml: {e}")))?;
    let root = xml.xml_element().and_then(|id| xml.node(id));
    let Some(image) = root.filter(|n| n.name() == Some("image")) else {
        return Err(ImagingError::format("stack.xml: the root element is not <image>"));
    };
    let dim = |k: &str| -> Result<u32, ImagingError> {
        match image.attr(k).map(|v| v.trim().parse::<u32>()) {
            Some(Ok(v)) if v > 0 => Ok(v),
            _ => Err(ImagingError::format(format!("stack.xml: <image> needs {k}, a whole number above 0"))),
        }
    };
    let (w, h) = (dim("w")?, dim("h")?);
    let lim = &o.open.limits;
    if w > lim.max_width || h > lim.max_height || w as u64 * h as u64 > lim.max_pixels {
        return Err(ImagingError::limit("the canvas is larger than the limits allow"));
    }
    let res = match (image.attr("xres"), image.attr("yres")) {
        (None, None) => None,
        (Some(x), Some(y)) => match (x.trim().parse::<u32>(), y.trim().parse::<u32>()) {
            (Ok(x), Ok(y)) if x > 0 && y > 0 => Some((x, y)),
            _ => {
                warn(&mut r.warnings, "stack.xml: xres and yres are not whole numbers above 0: left out".into());
                None
            }
        },
        _ => {
            warn(&mut r.warnings, "stack.xml: only one of xres and yres: left out".into());
            None
        }
    };
    let mut items = Vec::new();
    let mut stacks = 0;
    for c in image.items() {
        if c.kind() != Kind::Element {
            continue;
        }
        match c.name() {
            Some("stack") if stacks == 0 => {
                stacks += 1;
                items = r.stack(&c, 1)?;
            }
            Some(n) => warn(&mut r.warnings, format!("{}: <{n}> in <image>: skipped", place(&c))),
            None => {}
        }
    }
    if stacks == 0 {
        return Err(ImagingError::format("stack.xml: <image> holds no <stack>"));
    }

    r.decode_all(&items)?;

    // the metadata and the depth from mergedimage.png
    let mut meta = ImageMeta::default();
    let mut deep = r.files.values().flatten().any(wide);
    match r.zip.index_of("mergedimage.png") {
        Some(i) => {
            let m = r.zip.read(i).map_err(zerr);
            let mo = OpenOptions { apply_orientation: false, ..o.open };
            match m.and_then(|b| imaging::decode(&b, &mo)) {
                Ok(p) => {
                    deep |= wide(&p.raster);
                    meta = p.meta;
                }
                Err(e) if matches!(e.kind, ErrorKind::Limit | ErrorKind::Cancelled) => return Err(e),
                Err(e) => warn(&mut r.warnings, format!("mergedimage.png: {} (no metadata read)", e.message)),
            }
        }
        None => warn(&mut r.warnings, "the file has no mergedimage.png (no metadata read)".into()),
    }
    density(&mut meta, res);

    let mut doc = Document::new(w, h, if deep { Depth::U16 } else { Depth::U8 })?;
    doc.set_meta(meta);
    let mut b = Build { doc: &doc, files: &r.files, bytes: 0, max: o.max_document_bytes, warnings: Vec::new() };
    let layers = b.layers(items, 1.0)?;
    let mut warnings = r.warnings;
    warnings.extend(b.warnings);
    for l in layers {
        doc.push(l)?;
    }
    Ok(Loaded { document: doc, format: DocFormat::OpenRaster, warnings })
}
