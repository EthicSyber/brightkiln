//! The text form of session scripts (`brightkiln_session`, 0.34): a script's canvas, limits and entries (steps
//! of commands, undos, redos), read and written with the field visitors of the other text forms, so every error
//! carries a line, a column and a key path. Pixels are PNG files, inline as base64 or beside the script.

use super::edit::{
    fill_fields, gradient_fields, shape_fields, stroke_fields, text_settings_fields, ShapeSet, StrokeSet,
};
use super::io::{one, payload, put_one, text_struct, variant, Ctx, FileBytes, Obj, Picture, Text};
use super::{folder_of, header, layout, read_bytes, read_with, save_file, write_with, LoadOptions, Sources};
use crate::data::{base64_decode, base64_encode, DataError, Document as DataDoc, Node, NodeId, Value};
use crate::imaging::batch::Anchor;
use crate::imaging::batch::{Pipeline, Step};
use crate::imaging::color::Profile;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{
    give_ids, meta_of, meta_rec, ColorRange, Combine, Command, Content, HistoryLimits, Layer, LayerId, LayerMask,
    LayerSettings, LayerSource, Recorded, Script, ScriptEntry as Entry, ScriptSaveOptions, SelectOp, Stroke,
    StrokePoint, TextFont, TextLayer, TextLayerFont, Tip, Wand,
};
use crate::imaging::doc::{Fill, Filter, Gradient, GradientKind, Guide, Parts, Resampling, Shape, ShapeKind};
use crate::imaging::resample::{Projective, Sampler};
use crate::imaging::{Depth, EncodeOptions, ImageMeta, Orientation, Raster};
use crate::surface::Rect;
use std::collections::HashMap;
use std::path::Path;

// ------------------------------------------------------------------ values

/// Bytes as a base64 string.
#[derive(Clone, Debug, Default)]
struct B64(Vec<u8>);

impl Text for B64 {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<B64> {
        let s = String::get(c, n)?;
        match base64_decode(&s) {
            Ok(b) => Some(B64(b)),
            Err(e) => {
                c.fail(n, e.message);
                None
            }
        }
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::String(base64_encode(&self.0)))
    }
    fn same(&self, o: &B64) -> bool {
        self.0 == o.0
    }
}

/// Pixels: `{"png": base64}` (a PNG file inline), `{"file": path}` (an image file beside the script, written
/// so when [`Sources`] holds the raster's path), or `{"empty": [width, height]}` for a raster without pixels.
#[derive(Clone, Debug)]
struct Pix(Raster);

impl Default for Pix {
    fn default() -> Pix {
        Pix(Raster::new(1, 1, crate::imaging::PixelFormat::RGBA8).expect("one pixel"))
    }
}

impl Text for Pix {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Pix> {
        let mut o = Obj::new(c, Some(n))?;
        let k = o.pick(&["png", "file", "empty"], "pixels");
        let raster = match k {
            Some("empty") => {
                // a raster without pixels, which PNG cannot hold: its width and height
                let mut size = [0u32; 2];
                o.req("empty", &mut size);
                o.check("empty", size[0] == 0 || size[1] == 0, "an empty picture is 0 pixels wide or high");
                if o.c.failed() {
                    return None;
                }
                Raster::new(size[0], size[1], crate::imaging::PixelFormat::RGBA8).ok()
            }
            Some("png") => {
                let mut b = B64::default();
                o.req("png", &mut b);
                let open = o.c.read_env().map(|e| e.open).unwrap_or_default();
                if o.c.failed() {
                    return None;
                }
                match crate::imaging::decode(&b.0, &open) {
                    Ok(d) => Some(d.raster),
                    Err(e) => {
                        let at = n.get("png").unwrap_or(n);
                        o.c.key("png", |c| c.fail(at, format!("the PNG data: {}", e.message)));
                        None
                    }
                }
            }
            Some(_) => {
                let at = n.get("file")?;
                o.know(&["file"]);
                o.c.key("file", |c| Picture::get(c, at)).map(|p| p.0)
            }
            None => None,
        };
        o.finish()?;
        raster.map(Pix)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if self.0.width() == 0 || self.0.height() == 0 {
            let v = c.key("empty", |c| [self.0.width(), self.0.height()].put(c))?;
            return Some(one("empty", v));
        }
        let path = c.write_env().and_then(|w| w.sources).and_then(|s| s.image_path(&self.0)).map(Path::to_path_buf);
        if let Some(p) = path {
            let v = c.key("file", |c| p.put(c))?;
            return Some(one("file", v));
        }
        match png_bytes(&self.0) {
            Ok(b) => Some(one("png", Value::String(base64_encode(&b)))),
            Err(e) => {
                c.fail_plain(format!("the pixels could not be written as PNG: {}", e.message));
                None
            }
        }
    }
    fn same(&self, o: &Pix) -> bool {
        self.0 == o.0
    }
}

/// A raster as a PNG file, every sample kept (no reduction, no colour tag).
fn png_bytes(r: &Raster) -> Result<Vec<u8>, crate::imaging::ImagingError> {
    let o = crate::imaging::png::EncodeOptions { reduce: false, write_color_tag: false, ..Default::default() };
    crate::imaging::encode(r, &ImageMeta::default(), &EncodeOptions::Png(o))
}

/// 8 or 16 bits.
#[derive(Clone, Copy, Debug)]
struct Bits(Depth);

impl Default for Bits {
    fn default() -> Bits {
        Bits(Depth::U8)
    }
}

impl Text for Bits {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Bits> {
        match u8::get(c, n)? {
            8 => Some(Bits(Depth::U8)),
            16 => Some(Bits(Depth::U16)),
            v => {
                c.fail(n, format!("a depth is 8 or 16, not {v}"));
                None
            }
        }
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        Some(Value::Int(if self.0 == Depth::U16 { 16 } else { 8 }))
    }
    fn same(&self, o: &Bits) -> bool {
        self.0 == o.0
    }
}

// ------------------------------------------------------------------ layers and masks

#[derive(Clone, Debug)]
struct MaskT {
    data: Pix,
    x: i32,
    y: i32,
    reveal_outside: bool,
    enabled: bool,
}

/// Read from this: the defaults the text leaves out.
impl Default for MaskT {
    fn default() -> MaskT {
        MaskT { data: Pix::default(), x: 0, y: 0, reveal_outside: false, enabled: true }
    }
}

fn mask_fields(o: &mut Obj<'_, '_, '_>, v: &mut MaskT) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    o.opt("reveal_outside", &mut v.reveal_outside, &false);
    o.opt("enabled", &mut v.enabled, &true);
    o.req("data", &mut v.data);
}

impl MaskT {
    fn of(m: &LayerMask) -> MaskT {
        MaskT { data: Pix(m.raster.clone()), x: m.x, y: m.y, reveal_outside: m.reveal_outside, enabled: m.enabled }
    }
    fn mask(self) -> LayerMask {
        LayerMask {
            raster: self.data.0,
            x: self.x,
            y: self.y,
            reveal_outside: self.reveal_outside,
            enabled: self.enabled,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PixelsT {
    x: i32,
    y: i32,
    data: Pix,
}

fn pixels_fields(o: &mut Obj<'_, '_, '_>, v: &mut PixelsT) {
    o.opt("x", &mut v.x, &0);
    o.opt("y", &mut v.y, &0);
    o.req("data", &mut v.data);
}

/// A text layer's font: `"bk_sans"` (the built-in one), `{"ttf": base64, "face": n}` (a font file inline) or
/// `{"file": path, "face": n}` (a font file beside the script, written so when [`Sources`] holds its bytes'
/// path); `face` is left out when 0.
#[derive(Clone, Debug)]
struct FontT(TextFont);

impl Text for FontT {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<FontT> {
        if let Some(s) = n.as_str() {
            if s == "bk_sans" {
                return Some(FontT(TextFont::builtin()));
            }
            c.fail(n, format!("no built-in font \"{s}\" (the built-in font is \"bk_sans\")"));
            return None;
        }
        let mut o = Obj::new(c, Some(n))?;
        let k = o.pick(&["ttf", "file"], "font");
        let mut face = 0u32;
        o.opt("face", &mut face, &0);
        let bytes = match k {
            Some("ttf") => {
                let mut b = B64::default();
                o.req("ttf", &mut b);
                Some(b.0)
            }
            Some(_) => {
                let at = n.get("file")?;
                o.know(&["file"]);
                o.c.key("file", |c| FileBytes::get(c, at)).map(|b| b.0)
            }
            None => None,
        };
        o.finish()?;
        let bytes = bytes?;
        match TextFont::from_bytes(&bytes, face) {
            Ok(f) => Some(FontT(f)),
            Err(e) => {
                c.fail(n, e.message);
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let f = &self.0;
        if f.is_builtin() {
            return Some(Value::String("bk_sans".into()));
        }
        let path = c.write_env().and_then(|w| w.sources).and_then(|s| s.bytes_path(f.data())).map(Path::to_path_buf);
        let mut fields = match path {
            Some(p) => vec![("file".to_string(), c.key("file", |c| p.put(c))?)],
            None => vec![("ttf".to_string(), Value::String(base64_encode(f.data())))],
        };
        if f.face() != 0 {
            fields.push(("face".to_string(), c.key("face", |c| f.face().put(c))?));
        }
        Some(Value::Object(fields))
    }
    fn same(&self, o: &FontT) -> bool {
        self.0 == o.0
    }
}

/// A text layer's text, fonts and settings: `text`, `fonts` (`[{"family", "font"}]`, each font as [`FontT`]
/// writes it) and the settings of [`text_settings_fields`]. 0.34's form (`font`, `size`, `color`, `line_spacing`,
/// no `fonts`, `style`, `spans` or `frame`) is read as 0.34 drew it ([`TextLayer::from_v4`]).
#[derive(Clone, Debug)]
struct TextT(TextLayer);

impl Default for TextT {
    fn default() -> TextT {
        TextT(TextLayer::new(""))
    }
}

/// A text layer's font under its family name.
#[derive(Clone, Debug)]
struct LayerFontT {
    family: String,
    font: FontT,
}

impl Default for LayerFontT {
    fn default() -> LayerFontT {
        LayerFontT { family: String::new(), font: FontT(TextFont::builtin()) }
    }
}

fn layer_font_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayerFontT) {
    o.req("family", &mut v.family);
    o.req("font", &mut v.font);
}

text_struct!(LayerFontT, layer_font_fields);

fn text_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextT) {
    let new_keys = ["fonts", "style", "spans", "frame"];
    let old_keys = ["font", "size", "color", "line_spacing"];
    let old = o.reading()
        && new_keys.iter().all(|k| o.node_of(k).is_none())
        && old_keys.iter().any(|k| o.node_of(k).is_some());
    if old {
        let mut text = String::new();
        o.req("text", &mut text);
        let mut font = FontT(TextFont::builtin());
        o.opt("font", &mut font, &FontT(TextFont::builtin()));
        let (mut size, mut color, mut spacing) = (32.0f64, [0.0f32, 0.0, 0.0, 1.0], 1.0f64);
        o.opt("size", &mut size, &32.0);
        o.check(
            "size",
            size.is_finite() && (0.5..=4096.0).contains(&size),
            "a text layer's size is 0.5 to 4096 pixels",
        );
        o.opt("color", &mut color, &[0.0, 0.0, 0.0, 1.0]);
        o.check("color", color.iter().all(|c| (0.0..=1.0).contains(c)), "a colour's samples are 0 to 1");
        o.opt("line_spacing", &mut spacing, &1.0);
        let ok = spacing.is_finite() && (0.0..=16.0).contains(&spacing);
        o.check("line_spacing", ok, "a text layer's line spacing is 0 to 16");
        let mut rest = TextLayer::new("");
        text_settings_fields(o, &mut rest);
        v.0 = TextLayer::from_v4(&text, font.0, size, color, spacing, rest.align, rest.placement, rest.antialias);
        return;
    }
    let mut text = v.0.text.text().to_string();
    o.req("text", &mut text);
    if o.reading() {
        v.0.text = crate::text::RichText::new(&text, v.0.text.root().clone());
    }
    let mut fonts: Vec<LayerFontT> =
        v.0.fonts.iter().map(|f| LayerFontT { family: f.family.clone(), font: FontT(f.font.clone()) }).collect();
    o.opt("fonts", &mut fonts, &Vec::new());
    v.0.fonts = fonts.into_iter().map(|f| TextLayerFont::new(&f.family, f.font.0)).collect();
    text_settings_fields(o, &mut v.0);
}

#[derive(Clone, Debug, Default)]
struct GroupT {
    pass_through: bool,
    layers: Vec<LayerT>,
}

fn group_fields(o: &mut Obj<'_, '_, '_>, v: &mut GroupT) {
    o.opt("pass_through", &mut v.pass_through, &false);
    o.opt("layers", &mut v.layers, &Vec::new());
}

/// A layer as a command gives it (no id: the document gives them).
#[derive(Clone, Debug)]
struct LayerT(Layer);

impl Default for LayerT {
    fn default() -> LayerT {
        LayerT(Layer::group(""))
    }
}

fn layer_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayerT) {
    let l = &mut v.0;
    o.opt("name", &mut l.name, &String::new());
    o.opt("visible", &mut l.visible, &true);
    o.opt("locked", &mut l.locked, &false);
    o.opt("opacity", &mut l.opacity, &1.0);
    o.opt("blend", &mut l.blend, &BlendMode::Normal);
    o.opt("clip", &mut l.clip, &false);
    let mut m = l.mask.as_ref().map(MaskT::of);
    o.some("mask", &mut m);
    if o.reading() {
        l.mask = m.map(MaskT::mask);
        match o.pick(&["pixels", "group", "adjustment", "text"], "layer kind") {
            Some("pixels") => {
                let mut p = PixelsT::default();
                o.req("pixels", &mut p);
                l.content = Content::Pixels { raster: p.data.0, x: p.x, y: p.y };
            }
            Some("group") => {
                let mut g = GroupT::default();
                o.req("group", &mut g);
                let children = g.layers.into_iter().map(|t| t.0).collect();
                l.content = Content::Group { children, pass_through: g.pass_through };
            }
            Some("text") => {
                let mut t = TextT::default();
                o.req("text", &mut t);
                l.content = Content::Text(t.0);
            }
            Some(_) => {
                let mut s = Step::Invert(Default::default());
                o.req("adjustment", &mut s);
                l.content = Content::Adjustment(s);
            }
            None => {}
        }
    } else {
        match &l.content {
            Content::Pixels { raster, x, y } => o.put("pixels", &PixelsT { x: *x, y: *y, data: Pix(raster.clone()) }),
            Content::Group { children, pass_through } => o.put(
                "group",
                &GroupT { pass_through: *pass_through, layers: children.iter().cloned().map(LayerT).collect() },
            ),
            Content::Adjustment(s) => o.put("adjustment", s),
            Content::Text(t) => o.put("text", &TextT(t.clone())),
        }
    }
}

text_struct!(MaskT, mask_fields);
text_struct!(PixelsT, pixels_fields);
text_struct!(GroupT, group_fields);
text_struct!(TextT, text_fields);
text_struct!(LayerT, layer_fields);

// ------------------------------------------------------------------ metadata

/// Metadata as the `.bkimage` manifest records it, its byte strings in `blobs`.
fn meta_parts(m: &ImageMeta) -> (super::doc::MetaRec, Vec<B64>) {
    let mut blobs = Vec::new();
    let fields = meta_rec(m, &mut blobs);
    (fields, blobs.into_iter().map(B64).collect())
}

fn meta_from(fields: &super::doc::MetaRec, blobs: &[B64]) -> Result<ImageMeta, String> {
    let blobs: HashMap<u32, &[u8]> = blobs.iter().enumerate().map(|(i, b)| (i as u32, &b.0[..])).collect();
    meta_of(fields, &blobs).map_err(|e| e.message)
}

// ------------------------------------------------------------------ commands

const CMDS: [&str; 41] = [
    "insert",
    "remove",
    "move",
    "duplicate",
    "settings",
    "offset",
    "pixels",
    "write_pixels",
    "mask",
    "write_mask",
    "adjustment",
    "replace",
    "meta",
    "depth",
    "select",
    "selection_to_mask",
    "selection_to_alpha",
    "stroke",
    "fill",
    "gradient",
    "shape",
    "crop",
    "canvas_size",
    "image_size",
    "orient",
    "rotate",
    "translate",
    "transform",
    "orient_layer",
    "move_selected",
    "transform_selected",
    "set_text",
    "rasterize",
    "filter",
    "merge",
    "group",
    "ungroup",
    "assign_profile",
    "convert_profile",
    "linear_light",
    "guides",
];

/// Every field a command may have; each command visits its own.
#[derive(Clone, Debug, Default)]
struct F {
    profile: Option<Profile>,
    on: bool,
    id: u64,
    parent: u64,
    index: usize,
    ids: Vec<u64>,
    x: i32,
    y: i32,
    data: Option<Pix>,
    layer: Option<LayerT>,
    mask: Option<MaskT>,
    step: Option<Step>,
    name: String,
    visible: bool,
    locked: bool,
    opacity: f32,
    blend: BlendMode,
    clip: bool,
    pass_through: bool,
    fields: super::doc::MetaRec,
    blobs: Vec<B64>,
    bits: Bits,
    skip: u64,
    op: Option<SelectOp>,
    combine: Combine,
    stroke: StrokeSet,
    tip: Option<Pix>,
    points: Vec<[f32; 3]>,
    fill: Option<Fill>,
    gradient: Option<Gradient>,
    shape: Option<Shape>,
    w: u32,
    h: u32,
    delete: bool,
    selection: bool,
    anchor: Anchor,
    sampler: Sampler,
    orientation: Orientation,
    degrees: f64,
    dx: i32,
    dy: i32,
    parts: Parts,
    matrix: [f64; 9],
    on_mask: bool,
    text: Option<TextT>,
    steps: Vec<Step>,
    guides: Vec<Guide>,
    layers: Vec<u64>,
}

fn visit(o: &mut Obj<'_, '_, '_>, k: &str, f: &mut F) {
    let id_ok = |id: u64| id != 0;
    match k {
        "insert" => {
            o.opt("parent", &mut f.parent, &0);
            o.req("index", &mut f.index);
            o.some("layer", &mut f.layer);
            if f.layer.is_none() && o.reading() {
                o.check_all(false, "missing key \"layer\"");
            }
            o.req("ids", &mut f.ids);
        }
        "move" => {
            o.req("id", &mut f.id);
            o.opt("parent", &mut f.parent, &0);
            o.req("index", &mut f.index);
        }
        "duplicate" => {
            o.req("id", &mut f.id);
            o.req("ids", &mut f.ids);
        }
        "replace" => {
            o.req("id", &mut f.id);
            o.some("layer", &mut f.layer);
            if f.layer.is_none() && o.reading() {
                o.check_all(false, "missing key \"layer\"");
            }
            o.req("ids", &mut f.ids);
        }
        "settings" => {
            o.req("id", &mut f.id);
            o.req("name", &mut f.name);
            o.req("visible", &mut f.visible);
            o.req("locked", &mut f.locked);
            o.req("opacity", &mut f.opacity);
            o.req("blend", &mut f.blend);
            o.req("clip", &mut f.clip);
            o.req("pass_through", &mut f.pass_through);
        }
        "offset" => {
            o.req("id", &mut f.id);
            o.req("x", &mut f.x);
            o.req("y", &mut f.y);
        }
        "pixels" => {
            o.req("id", &mut f.id);
            req_some(o, "data", &mut f.data);
        }
        "write_pixels" | "write_mask" => {
            o.req("id", &mut f.id);
            o.req("x", &mut f.x);
            o.req("y", &mut f.y);
            req_some(o, "data", &mut f.data);
        }
        "mask" => {
            o.req("id", &mut f.id);
            o.some("mask", &mut f.mask);
        }
        "adjustment" => {
            o.req("id", &mut f.id);
            req_some(o, "step", &mut f.step);
        }
        "remove" | "selection_to_mask" | "selection_to_alpha" | "rasterize" | "ungroup" => o.req("id", &mut f.id),
        "merge" | "group" => {
            o.req("layers", &mut f.layers);
            o.req("name", &mut f.name);
            o.req("ids", &mut f.ids);
            let ok = !f.layers.is_empty() && f.layers.iter().all(|&i| i != 0);
            o.check("layers", ok, "at least one layer, each id at least 1");
        }
        "set_text" => {
            o.req("id", &mut f.id);
            req_some(o, "text", &mut f.text);
        }
        "filter" => {
            o.req("id", &mut f.id);
            o.opt("mask", &mut f.on_mask, &false);
            o.req("steps", &mut f.steps);
        }
        "select" => {
            req_some(o, "op", &mut f.op);
            o.opt("combine", &mut f.combine, &Combine::Replace);
        }
        "fill" => {
            o.req("id", &mut f.id);
            o.req("x", &mut f.x);
            o.req("y", &mut f.y);
            let mut v = f.fill.take().unwrap_or_else(|| Fill::new(lid(1), 0, 0, [0.0, 0.0, 0.0, 1.0]));
            fill_fields(o, &mut v);
            f.fill = Some(v);
        }
        "gradient" => {
            o.req("id", &mut f.id);
            let mut v = f
                .gradient
                .take()
                .unwrap_or_else(|| Gradient::new(lid(1), GradientKind::Linear, [0.0; 2], [0.0; 2], Vec::new()));
            gradient_fields(o, &mut v);
            f.gradient = Some(v);
        }
        "shape" => {
            o.req("id", &mut f.id);
            let shape = f.shape.take().unwrap_or_else(|| Shape::new(lid(1), ShapeKind::Polygon(Vec::new())));
            let mut v = ShapeSet { shape, points_given: false };
            shape_fields(o, &mut v);
            f.shape = Some(v.shape);
        }
        "stroke" => {
            o.req("id", &mut f.id);
            stroke_fields(o, &mut f.stroke);
            o.some("tip", &mut f.tip);
            o.req("points", &mut f.points);
            let n = f.points.len();
            o.check("points", n > 0, "a stroke has at least one point");
        }
        "meta" => {
            o.opt("fields", &mut f.fields, &super::doc::MetaRec::default());
            o.opt("blobs", &mut f.blobs, &Vec::new());
        }
        "crop" => {
            o.opt("selection", &mut f.selection, &false);
            if !f.selection {
                o.req("x", &mut f.x);
                o.req("y", &mut f.y);
                o.req("w", &mut f.w);
                o.req("h", &mut f.h);
                let ok = f.w > 0 && f.h > 0 && f.w <= i32::MAX as u32 && f.h <= i32::MAX as u32;
                o.check_all(ok, "a crop keeps at least one pixel");
            }
            o.opt("delete", &mut f.delete, &false);
        }
        "canvas_size" => {
            o.req("w", &mut f.w);
            o.req("h", &mut f.h);
            o.opt("anchor", &mut f.anchor, &Anchor::Centre);
            o.opt("delete", &mut f.delete, &false);
        }
        "image_size" => {
            o.req("w", &mut f.w);
            o.req("h", &mut f.h);
            o.opt("sampler", &mut f.sampler, &Sampler::Lanczos3);
        }
        "orient" => o.req("orientation", &mut f.orientation),
        "rotate" => {
            o.req("degrees", &mut f.degrees);
            o.opt("sampler", &mut f.sampler, &Sampler::Lanczos3);
            let ok = f.degrees.is_finite();
            o.check("degrees", ok, "an angle is a finite number");
        }
        "translate" | "move_selected" => {
            o.req("id", &mut f.id);
            if k == "move_selected" {
                o.opt("mask", &mut f.on_mask, &false);
            }
            o.req("dx", &mut f.dx);
            o.req("dy", &mut f.dy);
            if k == "translate" {
                o.opt("parts", &mut f.parts, &Parts::Both);
            }
        }
        "transform" | "transform_selected" => {
            o.req("id", &mut f.id);
            if k == "transform_selected" {
                o.opt("mask", &mut f.on_mask, &false);
            }
            o.req("matrix", &mut f.matrix);
            let ok = f.matrix.iter().all(|v| v.is_finite());
            o.check("matrix", ok, "a map is finite");
            o.opt("sampler", &mut f.sampler, &Sampler::Lanczos3);
            if k == "transform" {
                o.opt("parts", &mut f.parts, &Parts::Both);
            }
        }
        "orient_layer" => {
            o.req("id", &mut f.id);
            o.req("orientation", &mut f.orientation);
            o.opt("parts", &mut f.parts, &Parts::Both);
        }
        "assign_profile" => o.some("profile", &mut f.profile),
        "convert_profile" => req_some(o, "to", &mut f.profile),
        "linear_light" => o.req("on", &mut f.on),
        "guides" => {
            o.opt("guides", &mut f.guides, &Vec::new());
            let ok = crate::imaging::doc::guides_ok(&f.guides);
            o.check("guides", ok, "at most 4096 guides, each a finite number within 1e9 of the origin");
        }
        _ => o.req("bits", &mut f.bits),
    }
    o.opt("skip_ids", &mut f.skip, &0);
    let canvas = matches!(k, "crop" | "canvas_size" | "image_size" | "orient" | "rotate");
    let whole = matches!(
        k,
        "insert"
            | "meta"
            | "depth"
            | "select"
            | "assign_profile"
            | "convert_profile"
            | "linear_light"
            | "guides"
            | "merge"
            | "group"
    );
    if !canvas && !whole {
        o.check("id", id_ok(f.id), "a layer id is at least 1");
    }
    let ids_ok = f.ids.iter().all(|&i| i != 0);
    o.check("ids", ids_ok, "a layer id is at least 1");
    if matches!(k, "insert" | "duplicate" | "replace" | "merge" | "group") {
        let n = f.ids.len();
        o.check("ids", n > 0, "the ids of the layers made: at least one");
    }
}

/// A field that must be there, kept in an `Option` (its type has no default worth writing).
fn req_some<T: Text>(o: &mut Obj<'_, '_, '_>, key: &'static str, v: &mut Option<T>) {
    o.some(key, v);
    if v.is_none() && o.reading() && !o.c.failed() {
        o.check_all(false, &format!("missing key \"{key}\""));
    }
}

fn lid(v: u64) -> LayerId {
    LayerId::from_u64(v)
}

fn parent(v: u64) -> Option<LayerId> {
    (v != 0).then(|| lid(v))
}

/// The command a command's fields make.
fn build(k: &str, f: F) -> Command {
    let id = lid(f.id);
    let px = || f.data.clone().unwrap_or_default().0;
    match k {
        "insert" => Command::Insert {
            parent: parent(f.parent),
            index: f.index,
            layer: f.layer.clone().map(|l| l.0).unwrap_or_else(|| Layer::group("")),
        },
        "remove" => Command::Remove(id),
        "move" => Command::Move { id, parent: parent(f.parent), index: f.index },
        "duplicate" => Command::Duplicate(id),
        "settings" => {
            let mut l = Layer::group(&f.name);
            (l.visible, l.locked, l.opacity, l.blend, l.clip) = (f.visible, f.locked, f.opacity, f.blend, f.clip);
            l.content = Content::Group { children: Vec::new(), pass_through: f.pass_through };
            Command::SetSettings { id, settings: LayerSettings::of(&l) }
        }
        "offset" => Command::SetOffset { id, x: f.x, y: f.y },
        "pixels" => Command::SetPixels { id, raster: px() },
        "write_pixels" => Command::WritePixels { id, x: f.x, y: f.y, pixels: px() },
        "write_mask" => Command::WriteMask { id, x: f.x, y: f.y, pixels: px() },
        "mask" => Command::SetMask { id, mask: f.mask.clone().map(MaskT::mask) },
        "depth" => Command::SetDepth(f.bits.0),
        "meta" => Command::SetMeta(ImageMeta::default()),
        "assign_profile" => Command::AssignProfile(f.profile.clone()),
        "convert_profile" => Command::ConvertProfile(f.profile.clone().unwrap_or_else(Profile::srgb)),
        "linear_light" => Command::SetLinearLight(f.on),
        "guides" => Command::SetGuides(f.guides.clone()),
        "adjustment" => Command::SetStep { id, step: f.step.clone().unwrap_or(Step::Invert(Default::default())) },
        "select" => Command::Select { op: f.op.clone().unwrap_or(SelectOp::None), combine: f.combine },
        "selection_to_mask" => Command::SelectionToMask(id),
        "selection_to_alpha" => Command::SelectionToAlpha(id),
        "fill" => {
            let mut v = f.fill.clone().unwrap_or_else(|| Fill::new(id, 0, 0, [0.0, 0.0, 0.0, 1.0]));
            (v.id, v.x, v.y) = (id, f.x, f.y);
            Command::Fill(v)
        }
        "gradient" => {
            let mut v = f
                .gradient
                .clone()
                .unwrap_or_else(|| Gradient::new(id, GradientKind::Linear, [0.0; 2], [0.0; 2], Vec::new()));
            v.id = id;
            Command::Gradient(v)
        }
        "shape" => {
            let mut v = f.shape.clone().unwrap_or_else(|| Shape::new(id, ShapeKind::Polygon(Vec::new())));
            v.id = id;
            Command::Shape(v)
        }
        "stroke" => {
            let StrokeSet { mask, tool, mut brush } = f.stroke.clone();
            if let Some(t) = &f.tip {
                brush.tip = Tip::Image(t.0.clone());
            }
            let points = f.points.iter().map(|p| StrokePoint::with_pressure(p[0], p[1], p[2])).collect();
            let mut s = Stroke::new(id, tool, brush, points);
            s.mask = mask;
            Command::Stroke(s)
        }
        "crop" => Command::Crop {
            rect: (!f.selection).then_some(Rect { x: f.x, y: f.y, w: f.w as i32, h: f.h as i32 }),
            delete: f.delete,
        },
        "canvas_size" => Command::CanvasSize { w: f.w, h: f.h, anchor: f.anchor, delete: f.delete },
        "image_size" => Command::ImageSize { w: f.w, h: f.h, how: Resampling::with(f.sampler) },
        "orient" => Command::Orient(f.orientation),
        "rotate" => Command::Rotate { degrees: f.degrees, how: Resampling::with(f.sampler) },
        "translate" => Command::Translate { id, dx: f.dx, dy: f.dy, parts: f.parts },
        "transform" => {
            Command::Transform { id, map: matrix(&f.matrix), how: Resampling::with(f.sampler), parts: f.parts }
        }
        "orient_layer" => Command::OrientLayer { id, orientation: f.orientation, parts: f.parts },
        "set_text" => Command::SetText { id, text: f.text.clone().unwrap_or_default().0 },
        "rasterize" => Command::Rasterize(id),
        "ungroup" => Command::Ungroup(id),
        "merge" => Command::Merge { layers: f.layers.iter().map(|&v| lid(v)).collect(), name: f.name.clone() },
        "group" => Command::Group { layers: f.layers.iter().map(|&v| lid(v)).collect(), name: f.name.clone() },
        "filter" => {
            let mut v = Filter::new(id, Pipeline { steps: f.steps.clone(), ..Pipeline::default() });
            v.mask = f.on_mask;
            Command::Filter(v)
        }
        "move_selected" => Command::MoveSelected { id, mask: f.on_mask, dx: f.dx, dy: f.dy },
        "transform_selected" => {
            Command::TransformSelected { id, mask: f.on_mask, map: matrix(&f.matrix), how: Resampling::with(f.sampler) }
        }
        _ => Command::Replace { id, layer: f.layer.clone().map(|l| l.0).unwrap_or_else(|| Layer::group("")) },
    }
}

/// A map from its nine numbers, row by row.
fn matrix(v: &[f64; 9]) -> Projective {
    let [a, b, c, d, e, f, g, h, i] = *v;
    Projective { a, b, c, d, e, f, g, h, i }
}

/// A map's nine numbers, row by row.
fn nine(m: &Projective) -> [f64; 9] {
    [m.a, m.b, m.c, m.d, m.e, m.f, m.g, m.h, m.i]
}

/// A command's name and fields.
fn split(r: &Recorded) -> (&'static str, F) {
    let mut f = F { ids: r.ids.clone(), ..Default::default() };
    let k = match &r.cmd {
        Command::Insert { parent, index, layer } => {
            (f.parent, f.index, f.layer) = (parent.map_or(0, LayerId::get), *index, Some(LayerT(layer.clone())));
            "insert"
        }
        Command::Remove(id) => {
            f.id = id.get();
            "remove"
        }
        Command::Move { id, parent, index } => {
            (f.id, f.parent, f.index) = (id.get(), parent.map_or(0, LayerId::get), *index);
            "move"
        }
        Command::Duplicate(id) => {
            f.id = id.get();
            "duplicate"
        }
        Command::SetSettings { id, settings: s } => {
            f.id = id.get();
            (f.name, f.visible, f.locked, f.opacity) = (s.name.clone(), s.visible, s.locked, s.opacity);
            (f.blend, f.clip, f.pass_through) = (s.blend, s.clip, s.pass_through);
            "settings"
        }
        Command::SetOffset { id, x, y } => {
            (f.id, f.x, f.y) = (id.get(), *x, *y);
            "offset"
        }
        Command::SetPixels { id, raster } => {
            (f.id, f.data) = (id.get(), Some(Pix(raster.clone())));
            "pixels"
        }
        Command::WritePixels { id, x, y, pixels } => {
            (f.id, f.x, f.y, f.data) = (id.get(), *x, *y, Some(Pix(pixels.clone())));
            "write_pixels"
        }
        Command::WriteMask { id, x, y, pixels } => {
            (f.id, f.x, f.y, f.data) = (id.get(), *x, *y, Some(Pix(pixels.clone())));
            "write_mask"
        }
        Command::SetMask { id, mask } => {
            (f.id, f.mask) = (id.get(), mask.as_ref().map(MaskT::of));
            "mask"
        }
        Command::SetStep { id, step } => {
            (f.id, f.step) = (id.get(), Some(step.clone()));
            "adjustment"
        }
        Command::Replace { id, layer } => {
            (f.id, f.layer) = (id.get(), Some(LayerT(layer.clone())));
            "replace"
        }
        Command::SetMeta(m) => {
            (f.fields, f.blobs) = meta_parts(m);
            "meta"
        }
        Command::AssignProfile(p) => {
            f.profile = p.clone();
            "assign_profile"
        }
        Command::ConvertProfile(p) => {
            f.profile = Some(p.clone());
            "convert_profile"
        }
        Command::SetDepth(d) => {
            f.bits = Bits(*d);
            "depth"
        }
        Command::SetLinearLight(on) => {
            f.on = *on;
            "linear_light"
        }
        Command::SetGuides(g) => {
            f.guides = g.clone();
            "guides"
        }
        Command::Select { op, combine } => {
            (f.op, f.combine) = (Some(op.clone()), *combine);
            "select"
        }
        Command::SelectionToMask(id) => {
            f.id = id.get();
            "selection_to_mask"
        }
        Command::SelectionToAlpha(id) => {
            f.id = id.get();
            "selection_to_alpha"
        }
        Command::Stroke(s) => {
            f.id = s.id.get();
            let mut brush = s.brush.clone();
            if let Tip::Image(r) = std::mem::take(&mut brush.tip) {
                f.tip = Some(Pix(r));
            }
            f.stroke = StrokeSet { mask: s.mask, tool: s.tool.clone(), brush };
            f.points = s.points.iter().map(|p| [p.x, p.y, p.pressure]).collect();
            "stroke"
        }
        Command::Fill(v) => {
            (f.id, f.x, f.y, f.fill) = (v.id.get(), v.x, v.y, Some(v.clone()));
            "fill"
        }
        Command::Gradient(v) => {
            (f.id, f.gradient) = (v.id.get(), Some(v.clone()));
            "gradient"
        }
        Command::Shape(v) => {
            (f.id, f.shape) = (v.id.get(), Some(v.clone()));
            "shape"
        }
        Command::Crop { rect, delete } => {
            match rect {
                Some(r) => (f.x, f.y, f.w, f.h) = (r.x, r.y, r.w.max(0) as u32, r.h.max(0) as u32),
                None => f.selection = true,
            }
            f.delete = *delete;
            "crop"
        }
        Command::CanvasSize { w, h, anchor, delete } => {
            (f.w, f.h, f.anchor, f.delete) = (*w, *h, *anchor, *delete);
            "canvas_size"
        }
        Command::ImageSize { w, h, how } => {
            (f.w, f.h, f.sampler) = (*w, *h, how.sampler);
            "image_size"
        }
        Command::Orient(o) => {
            f.orientation = *o;
            "orient"
        }
        Command::Rotate { degrees, how } => {
            (f.degrees, f.sampler) = (*degrees, how.sampler);
            "rotate"
        }
        Command::Translate { id, dx, dy, parts } => {
            (f.id, f.dx, f.dy, f.parts) = (id.get(), *dx, *dy, *parts);
            "translate"
        }
        Command::Transform { id, map, how, parts } => {
            (f.id, f.matrix, f.sampler, f.parts) = (id.get(), nine(map), how.sampler, *parts);
            "transform"
        }
        Command::OrientLayer { id, orientation, parts } => {
            (f.id, f.orientation, f.parts) = (id.get(), *orientation, *parts);
            "orient_layer"
        }
        Command::MoveSelected { id, mask, dx, dy } => {
            (f.id, f.on_mask, f.dx, f.dy) = (id.get(), *mask, *dx, *dy);
            "move_selected"
        }
        Command::TransformSelected { id, mask, map, how } => {
            (f.id, f.on_mask, f.matrix, f.sampler) = (id.get(), *mask, nine(map), how.sampler);
            "transform_selected"
        }
        Command::SetText { id, text } => {
            (f.id, f.text) = (id.get(), Some(TextT(text.clone())));
            "set_text"
        }
        Command::Rasterize(id) => {
            f.id = id.get();
            "rasterize"
        }
        Command::Ungroup(id) => {
            f.id = id.get();
            "ungroup"
        }
        Command::Merge { layers, name } => {
            (f.layers, f.name) = (layers.iter().map(|l| l.get()).collect(), name.clone());
            "merge"
        }
        Command::Group { layers, name } => {
            (f.layers, f.name) = (layers.iter().map(|l| l.get()).collect(), name.clone());
            "group"
        }
        Command::Filter(v) => {
            (f.id, f.on_mask, f.steps) = (v.id.get(), v.mask, v.steps.steps.clone());
            "filter"
        }
    };
    f.skip = r.skip;
    (k, f)
}

// ------------------------------------------------------------------ selections

/// A rectangle or an ellipse's box.
#[derive(Clone, Debug)]
struct BoxT {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    antialias: bool,
}

impl Default for BoxT {
    fn default() -> BoxT {
        BoxT { x: 0.0, y: 0.0, w: 0.0, h: 0.0, antialias: true }
    }
}

fn box_fields(o: &mut Obj<'_, '_, '_>, v: &mut BoxT) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    o.req("w", &mut v.w);
    o.req("h", &mut v.h);
    o.opt("antialias", &mut v.antialias, &true);
}
text_struct!(BoxT, box_fields);

/// A polygon's corners, `[x0, y0, x1, y1, ...]`.
#[derive(Clone, Debug)]
struct PointsT {
    points: Vec<f32>,
    antialias: bool,
}

impl Default for PointsT {
    fn default() -> PointsT {
        PointsT { points: Vec::new(), antialias: true }
    }
}

fn points_fields(o: &mut Obj<'_, '_, '_>, v: &mut PointsT) {
    o.req("points", &mut v.points);
    o.opt("antialias", &mut v.antialias, &true);
    let even = v.points.len().is_multiple_of(2);
    o.check("points", even, "points are pairs of numbers: x, y, x, y, ...");
}
text_struct!(PointsT, points_fields);

impl PointsT {
    fn of(p: &[[f32; 2]], antialias: bool) -> PointsT {
        PointsT { points: p.iter().flatten().copied().collect(), antialias }
    }
    fn pairs(&self) -> Vec<[f32; 2]> {
        self.points.as_chunks::<2>().0.to_vec()
    }
}

#[derive(Clone, Debug, Default)]
struct FromT {
    id: u64,
    source: LayerSource,
}

fn from_fields(o: &mut Obj<'_, '_, '_>, v: &mut FromT) {
    o.req("id", &mut v.id);
    o.opt("source", &mut v.source, &LayerSource::Alpha);
    o.check("id", v.id != 0, "a layer id is at least 1");
}
text_struct!(FromT, from_fields);

/// A selection's transform: the map's nine numbers and the sampler.
#[derive(Clone, Debug)]
struct SelXformT {
    matrix: [f64; 9],
    nearest: bool,
}

impl Default for SelXformT {
    fn default() -> SelXformT {
        SelXformT { matrix: nine(&Projective::IDENTITY), nearest: false }
    }
}

fn sel_xform_fields(o: &mut Obj<'_, '_, '_>, v: &mut SelXformT) {
    o.req("matrix", &mut v.matrix);
    let ok = v.matrix.iter().all(|x| x.is_finite());
    o.check("matrix", ok, "a map is finite");
    o.opt("nearest", &mut v.nearest, &false);
}
text_struct!(SelXformT, sel_xform_fields);

const SEL_UNITS: [&str; 3] = ["all", "none", "invert"];
const SEL_DATAS: [&str; 14] = [
    "rect",
    "ellipse",
    "polygon",
    "lasso",
    "wand",
    "color_range",
    "from_layer",
    "set",
    "grow",
    "shrink",
    "feather",
    "border",
    "translate",
    "transform",
];

impl Text for SelectOp {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<SelectOp> {
        let (k, v) = variant(c, n, "selection op", &SEL_UNITS, &SEL_DATAS)?;
        Some(match k {
            "all" => SelectOp::All,
            "none" => SelectOp::None,
            "invert" => SelectOp::Invert,
            "rect" | "ellipse" => {
                let b = payload::<BoxT>(c, k, v)?;
                let (x, y, w, h, antialias) = (b.x, b.y, b.w, b.h, b.antialias);
                if k == "rect" {
                    SelectOp::Rect { x, y, w, h, antialias }
                } else {
                    SelectOp::Ellipse { x, y, w, h, antialias }
                }
            }
            "polygon" | "lasso" => {
                let p = payload::<PointsT>(c, k, v)?;
                let (points, antialias) = (p.pairs(), p.antialias);
                if k == "polygon" {
                    SelectOp::Polygon { points, antialias }
                } else {
                    SelectOp::Lasso { points, antialias }
                }
            }
            "wand" => SelectOp::Wand(payload::<Wand>(c, k, v)?),
            "color_range" => SelectOp::ColorRange(payload::<ColorRange>(c, k, v)?),
            "from_layer" => {
                let f = payload::<FromT>(c, k, v)?;
                SelectOp::FromLayer { id: LayerId::from_u64(f.id), source: f.source }
            }
            "set" => SelectOp::Set(Some(payload::<Pix>(c, k, v)?.0)),
            "grow" => SelectOp::Grow(payload::<u32>(c, k, v)?),
            "shrink" => SelectOp::Shrink(payload::<u32>(c, k, v)?),
            "border" => SelectOp::Border(payload::<u32>(c, k, v)?),
            "translate" => {
                let [dx, dy] = payload::<[i32; 2]>(c, k, v)?;
                SelectOp::Translate { dx, dy }
            }
            "transform" => {
                let t = payload::<SelXformT>(c, k, v)?;
                SelectOp::Transform { map: matrix(&t.matrix), nearest: t.nearest }
            }
            _ => SelectOp::Feather(payload::<f32>(c, k, v)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let unit = |s: &str| Some(Value::String(s.to_string()));
        match self {
            SelectOp::All => unit("all"),
            SelectOp::None | SelectOp::Set(None) => unit("none"),
            SelectOp::Invert => unit("invert"),
            SelectOp::Rect { x, y, w, h, antialias } => {
                put_one(c, "rect", &BoxT { x: *x, y: *y, w: *w, h: *h, antialias: *antialias })
            }
            SelectOp::Ellipse { x, y, w, h, antialias } => {
                put_one(c, "ellipse", &BoxT { x: *x, y: *y, w: *w, h: *h, antialias: *antialias })
            }
            SelectOp::Polygon { points, antialias } => put_one(c, "polygon", &PointsT::of(points, *antialias)),
            SelectOp::Lasso { points, antialias } => put_one(c, "lasso", &PointsT::of(points, *antialias)),
            SelectOp::Wand(w) => put_one(c, "wand", w),
            SelectOp::ColorRange(r) => put_one(c, "color_range", r),
            SelectOp::FromLayer { id, source } => put_one(c, "from_layer", &FromT { id: id.get(), source: *source }),
            SelectOp::Set(Some(r)) => put_one(c, "set", &Pix(r.clone())),
            SelectOp::Grow(r) => put_one(c, "grow", r),
            SelectOp::Shrink(r) => put_one(c, "shrink", r),
            SelectOp::Border(r) => put_one(c, "border", r),
            SelectOp::Feather(r) => put_one(c, "feather", r),
            SelectOp::Translate { dx, dy } => put_one(c, "translate", &[*dx, *dy]),
            SelectOp::Transform { map, nearest } => {
                put_one(c, "transform", &SelXformT { matrix: nine(map), nearest: *nearest })
            }
        }
    }
    fn same(&self, _: &SelectOp) -> bool {
        false
    }
}

/// One command: an object with one key, the command's name, holding its fields.
#[derive(Clone, Debug)]
struct CmdT(Recorded);

impl Text for CmdT {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<CmdT> {
        let (k, v) = variant(c, n, "command", &[], &CMDS)?;
        let v = v?;
        let at = Some(n.pos());
        let mut f = F::default();
        c.key(k, |c| {
            let mut o = Obj::new(c, Some(v))?;
            visit(&mut o, k, &mut f);
            o.finish()
        })?;
        let (ids, skip) = (f.ids.clone(), f.skip);
        let cmd = if k == "meta" {
            match meta_from(&f.fields, &f.blobs) {
                Ok(m) => Command::SetMeta(m),
                Err(e) => {
                    c.key(k, |c| c.fail(v, e));
                    return None;
                }
            }
        } else {
            build(k, f)
        };
        let mut cmd = cmd;
        if let Command::Replace { layer, .. } = &mut cmd {
            // the ids the recording's replace held (the first is the layer replaced, kept by the replace anyway)
            give_ids(layer, &mut ids.iter());
        }
        Some(CmdT(Recorded { cmd, ids, skip, at }))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let (k, mut f) = split(&self.0);
        let x = c.key(k, |c| {
            let mut o = Obj::new(c, None)?;
            visit(&mut o, k, &mut f);
            o.finish()
        })?;
        Some(one(k, x))
    }
    fn same(&self, _: &CmdT) -> bool {
        false
    }
}

// ------------------------------------------------------------------ entries

#[derive(Clone, Debug, Default)]
struct StepT {
    name: String,
    merge: Option<String>,
    commands: Vec<CmdT>,
    hash: Option<String>,
}

fn step_fields(o: &mut Obj<'_, '_, '_>, v: &mut StepT) {
    o.req("name", &mut v.name);
    o.some("merge", &mut v.merge);
    o.opt("commands", &mut v.commands, &Vec::new());
    o.some("hash", &mut v.hash);
    let ok = v.hash.as_deref().is_none_or(|h| hash_of(h).is_some());
    o.check("hash", ok, "a step's hash is 16 hexadecimal digits");
}

/// A hash written as 16 hexadecimal digits.
fn hash_of(h: &str) -> Option<u64> {
    (h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u64::from_str_radix(h, 16).ok()).flatten()
}

#[derive(Clone, Debug, Default)]
struct LimitsT {
    max_bytes: u64,
    max_steps: u64,
}

fn limits_fields(o: &mut Obj<'_, '_, '_>, v: &mut LimitsT) {
    o.req("max_bytes", &mut v.max_bytes);
    o.req("max_steps", &mut v.max_steps);
}

impl LimitsT {
    fn of(l: HistoryLimits) -> LimitsT {
        LimitsT { max_bytes: l.max_bytes, max_steps: l.max_steps as u64 }
    }
    fn limits(&self) -> HistoryLimits {
        HistoryLimits { max_bytes: self.max_bytes, max_steps: usize::try_from(self.max_steps).unwrap_or(usize::MAX) }
    }
}

#[derive(Clone, Debug, Default)]
struct CanvasT {
    width: u32,
    height: u32,
    depth: Bits,
}

fn canvas_fields(o: &mut Obj<'_, '_, '_>, v: &mut CanvasT) {
    o.req("width", &mut v.width);
    o.req("height", &mut v.height);
    o.req("depth", &mut v.depth);
    let ok = v.width > 0 && v.height > 0 && v.width as u64 * v.height as u64 <= crate::BK_MAX_PIXELS;
    o.check_all(ok, "a canvas has at least one pixel and at most BK_MAX_PIXELS");
}

text_struct!(StepT, step_fields);
text_struct!(LimitsT, limits_fields);
text_struct!(CanvasT, canvas_fields);

/// One entry: `"undo"`, `"redo"`, `{"step": ...}` or `{"limits": ...}`.
#[derive(Clone, Debug)]
struct EntryT(Entry, Option<crate::data::Pos>);

impl Text for EntryT {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<EntryT> {
        let at = Some(n.pos());
        let (k, v) = variant(c, n, "entry", &["undo", "redo"], &["step", "limits"])?;
        let e = match k {
            "undo" => Entry::Undo,
            "redo" => Entry::Redo,
            "limits" => Entry::Limits(payload::<LimitsT>(c, k, v)?.limits()),
            _ => {
                let s = payload::<StepT>(c, k, v)?;
                Entry::Step {
                    name: s.name,
                    merge: s.merge,
                    commands: s.commands.into_iter().map(|t| t.0).collect(),
                    hash: s.hash.as_deref().and_then(hash_of),
                }
            }
        };
        Some(EntryT(e, at))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match &self.0 {
            Entry::Undo => Some(Value::String("undo".into())),
            Entry::Redo => Some(Value::String("redo".into())),
            Entry::Limits(l) => Some(one("limits", c.key("limits", |c| LimitsT::of(*l).put(c))?)),
            Entry::Step { name, merge, commands, hash } => {
                let s = StepT {
                    name: name.clone(),
                    merge: merge.clone(),
                    commands: commands.iter().cloned().map(CmdT).collect(),
                    hash: hash.map(|h| format!("{h:016x}")),
                };
                Some(one("step", c.key("step", |c| s.put(c))?))
            }
        }
    }
    fn same(&self, _: &EntryT) -> bool {
        false
    }
}

/// A session document's keys.
fn session_doc(o: &mut Obj<'_, '_, '_>, s: &mut Script) {
    header(o, "brightkiln_session");
    let (width, height, depth) = s.canvas;
    let mut canvas = CanvasT { width, height, depth: Bits(depth) };
    o.req("canvas", &mut canvas);
    let mut lim = LimitsT::of(s.limits);
    o.opt("limits", &mut lim, &LimitsT::of(HistoryLimits::default()));
    let mut entries: Vec<EntryT> = s.entries.iter().map(|(e, p)| EntryT(e.clone(), *p)).collect();
    o.opt("entries", &mut entries, &Vec::new());
    if o.reading() {
        s.canvas = (canvas.width, canvas.height, canvas.depth.0);
        s.limits = lim.limits();
        s.entries = entries.into_iter().map(|e| (e.0, e.1)).collect();
    }
}

// ------------------------------------------------------------------ the public calls

impl Script {
    /// Reads a `brightkiln_session` script from JSON text. Every problem is an error with its line, column and the
    /// path to the value; pixels given as files are read now, through [`LoadOptions::files`] (relative paths
    /// joined to [`LoadOptions::base`]), and every picture is decoded with [`LoadOptions::open`]'s limits.
    pub fn from_text(text: &str, o: &LoadOptions) -> Result<Script, DataError> {
        let doc = DataDoc::read_json(text.as_bytes(), &o.read)?;
        Script::from_data(&doc, doc.root(), o)
    }

    /// Reads a script from a node of a tree read from any data format that gives this shape (JSON, the binary
    /// form).
    pub fn from_data(doc: &DataDoc, node: NodeId, o: &LoadOptions) -> Result<Script, DataError> {
        read_with(doc, node, o, (o.open, Sources::default()), Script::default(), session_doc).map(|(s, _)| s)
    }

    /// Reads a script from a file: the binary form when it starts with `BKDT`, else JSON. With an empty
    /// [`LoadOptions::base`], pixel files are taken from the script's folder.
    pub fn load(path: impl AsRef<Path>, o: &LoadOptions) -> Result<Script, DataError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| {
            DataError::new(crate::data::Pos::default(), format!("could not read {}: {e}", path.display()))
        })?;
        let doc = read_bytes(&bytes, &o.read)?;
        let mut o = o.clone();
        if o.base.as_os_str().is_empty() {
            o.base = folder_of(path);
        }
        Script::from_data(&doc, doc.root(), &o)
    }

    /// The script as JSON text, every picture inline (a PNG file in base64), laid out as the other documents are.
    pub fn to_text(&self) -> Result<String, DataError> {
        Ok(layout(&write_with(self, "".as_ref(), &Sources::default(), session_doc)?))
    }

    /// The script as a document tree (pictures inline), to write in another data format.
    pub fn to_data(&self) -> Result<DataDoc, DataError> {
        DataDoc::from_value(&write_with(self, "".as_ref(), &Sources::default(), session_doc)?)
    }

    /// Writes the script to a file as JSON: pictures and fonts inline, or with [`ScriptSaveOptions::files`] each
    /// in `pixels/NNNN.png` (or `fonts/NNNN.ttf`) beside it (numbered from 1 in the order they come; the same raster
    /// or font once).
    pub fn save(&self, path: impl AsRef<Path>, o: &ScriptSaveOptions) -> Result<(), DataError> {
        let path = path.as_ref();
        let folder = folder_of(path);
        let mut sources = Sources::default();
        if o.files {
            let err = |m: String| DataError::new(crate::data::Pos::default(), m);
            let dir = folder.join("pixels");
            let mut n = 0usize;
            for r in self.rasters() {
                if sources.image_path(r).is_some() || r.width() == 0 || r.height() == 0 {
                    continue;
                }
                if n == 0 {
                    std::fs::create_dir_all(&dir).map_err(|e| err(format!("could not make {}: {e}", dir.display())))?;
                }
                n += 1;
                let p = dir.join(format!("{n:04}.png"));
                let b = png_bytes(r).map_err(|e| err(format!("{}: {}", p.display(), e.message)))?;
                crate::imaging::file::write_file(&p, &b).map_err(|e| err(format!("{}: {}", p.display(), e.message)))?;
                sources.image(p, r);
            }
            let dir = folder.join("fonts");
            let mut n = 0usize;
            for f in self.fonts() {
                if f.is_builtin() || sources.bytes_path(f.data()).is_some() {
                    continue;
                }
                if n == 0 {
                    std::fs::create_dir_all(&dir).map_err(|e| err(format!("could not make {}: {e}", dir.display())))?;
                }
                n += 1;
                let p = dir.join(format!("{n:04}.ttf"));
                crate::imaging::file::write_file(&p, f.data())
                    .map_err(|e| err(format!("{}: {}", p.display(), e.message)))?;
                sources.bytes(p, f.data());
            }
        }
        let v = write_with(self, &folder, &sources, session_doc)?;
        save_file(path, &layout(&v))
    }

    /// Every font the script's text layers use, in the order the text gives them.
    fn fonts(&self) -> Vec<&TextFont> {
        fn layer<'a>(l: &'a Layer, out: &mut Vec<&'a TextFont>) {
            match &l.content {
                Content::Text(t) => out.extend(t.fonts.iter().map(|f| &f.font)),
                Content::Group { children, .. } => children.iter().for_each(|c| layer(c, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for (e, _) in &self.entries {
            let Entry::Step { commands, .. } = e else { continue };
            for r in commands {
                match &r.cmd {
                    Command::Insert { layer: l, .. } | Command::Replace { layer: l, .. } => layer(l, &mut out),
                    Command::SetText { text, .. } => out.extend(text.fonts.iter().map(|f| &f.font)),
                    _ => {}
                }
            }
        }
        out
    }

    /// Every raster the script holds, in the order the text gives them.
    fn rasters(&self) -> Vec<&Raster> {
        fn layer<'a>(l: &'a Layer, out: &mut Vec<&'a Raster>) {
            if let Some(m) = &l.mask {
                out.push(&m.raster);
            }
            match &l.content {
                Content::Pixels { raster, .. } => out.push(raster),
                Content::Group { children, .. } => children.iter().for_each(|c| layer(c, out)),
                Content::Adjustment(_) | Content::Text(_) => {}
            }
        }
        let mut out = Vec::new();
        for (e, _) in &self.entries {
            let Entry::Step { commands, .. } = e else { continue };
            for r in commands {
                match &r.cmd {
                    Command::Insert { layer: l, .. } | Command::Replace { layer: l, .. } => layer(l, &mut out),
                    Command::SetPixels { raster, .. } => out.push(raster),
                    Command::WritePixels { pixels, .. } | Command::WriteMask { pixels, .. } => out.push(pixels),
                    Command::SetMask { mask: Some(m), .. } => out.push(&m.raster),
                    Command::Stroke(Stroke { brush, .. }) => {
                        if let Tip::Image(r) = &brush.tip {
                            out.push(r);
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }
}
