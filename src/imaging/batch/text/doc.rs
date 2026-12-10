//! The text parts of layered documents: the `.bkimage` manifest (records read and written with the field visitors
//! of the other text forms, so its errors carry a line, a column and a key path) and the option sets of
//! [`imaging::doc`](crate::imaging::doc)'s files in JSON, for the C and Python APIs.

use super::inline;
use super::io::{text_names, text_struct, Ctx, Dir, Obj, ReadEnv, Text, WriteEnv};
use super::Sources;
use crate::data::{self, DataError, Document, Kind, Node, ReadOptions, Value};
use crate::imaging::batch::Step;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{
    ExportOptions, LayerExportOptions, LoadOptions, OraOptions, Preview, PsdCompression, PsdGrey, PsdOptions,
    SaveFormat, SaveOptions, TextLayer,
};
use crate::imaging::meta::{ChunkPlace, RenderingIntent, TextKind};
use crate::imaging::{DensityUnit, OpenOptions};
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ the manifest's records

/// The manifest of a `.bkimage` file (`MANI`): the layer tree, the metadata's fields and the rasters whose
/// tiles follow.
#[derive(Clone, Debug, Default)]
pub(crate) struct Manifest {
    pub(crate) format: String,
    pub(crate) version: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) depth: u8,
    pub(crate) next_id: u64,
    /// Linear light (version 3; left out when off).
    pub(crate) linear_light: bool,
    pub(crate) meta: MetaRec,
    /// Each raster's size, `[width, height]`; `TILE` chunks name them by index.
    pub(crate) rasters: Vec<[u32; 2]>,
    pub(crate) layers: Vec<LayerRec>,
}

/// One layer.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerRec {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
    pub(crate) opacity: f32,
    pub(crate) blend: BlendMode,
    pub(crate) clip: bool,
    pub(crate) mask: Option<MaskRec>,
    pub(crate) kind: KindRec,
}

/// What a layer holds.
#[derive(Clone, Debug)]
pub(crate) enum KindRec {
    Pixels(PixelsRec),
    Group(GroupRec),
    Adjustment(Step),
    Text(Box<TextKindRec>),
}

/// A text layer: its text and settings, and its fonts as records (version 5); or, from a file of versions 2 to 4,
/// 0.34's record (`v4`), turned into a layer once its font is read.
#[derive(Clone, Debug)]
pub(crate) struct TextKindRec {
    pub(crate) layer: TextLayer,
    pub(crate) fonts: Vec<FontRec>,
    pub(crate) v4: Option<V4Rec>,
}

impl Default for TextKindRec {
    fn default() -> Self {
        TextKindRec { layer: TextLayer::new(""), fonts: Vec::new(), v4: None }
    }
}

/// A text layer of 0.34 (`.bkimage` versions 2 to 4): its one font and its settings.
#[derive(Clone, Debug)]
pub(crate) struct V4Rec {
    pub(crate) font: FontRec,
    pub(crate) size: f64,
    pub(crate) color: [f32; 4],
    pub(crate) line_spacing: f64,
}

impl Default for V4Rec {
    fn default() -> Self {
        V4Rec { font: FontRec::default(), size: 32.0, color: [0.0, 0.0, 0.0, 1.0], line_spacing: 1.0 }
    }
}

/// A text layer's font: the built-in one by name, or a `BLOB` and the face in it; from version 5 with the family
/// name its styles call it by.
#[derive(Clone, Debug, Default)]
pub(crate) struct FontRec {
    pub(crate) family: Option<String>,
    pub(crate) builtin: Option<String>,
    pub(crate) blob: Option<u32>,
    pub(crate) face: u32,
}

impl Default for KindRec {
    fn default() -> Self {
        KindRec::Pixels(PixelsRec::default())
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PixelsRec {
    pub(crate) raster: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GroupRec {
    pub(crate) pass_through: bool,
    pub(crate) layers: Vec<LayerRec>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MaskRec {
    pub(crate) raster: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) reveal_outside: bool,
    pub(crate) enabled: bool,
}

/// The metadata: everything of an `ImageMeta`, its byte strings as indices of `BLOB` chunks.
#[derive(Clone, Debug, Default)]
pub(crate) struct MetaRec {
    pub(crate) gamma: Option<u32>,
    /// White, red, green and blue points, each `[x, y]` in 100 000ths.
    pub(crate) chromaticities: Option<[[u32; 2]; 4]>,
    pub(crate) srgb_intent: Option<RenderingIntent>,
    pub(crate) icc: Option<IccRec>,
    pub(crate) text: Vec<TextRec>,
    pub(crate) density: Option<DensityRec>,
    /// Year, month, day, hour, minute, second.
    pub(crate) modified: Option<[u16; 6]>,
    pub(crate) exif: Option<u32>,
    pub(crate) orientation: crate::imaging::Orientation,
    pub(crate) significant_bits: Option<[u8; 4]>,
    pub(crate) background: Option<BackgroundRec>,
    pub(crate) png_chunks: Vec<ChunkRec>,
    pub(crate) jpeg_segments: Vec<SegmentRec>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct IccRec {
    pub(crate) name: String,
    pub(crate) blob: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct TextRec {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) language: String,
    pub(crate) translated_key: String,
    pub(crate) kind: TextKind,
    pub(crate) compressed: bool,
}

impl Default for TextRec {
    fn default() -> Self {
        TextRec {
            key: String::new(),
            value: String::new(),
            language: String::new(),
            translated_key: String::new(),
            kind: TextKind::Utf8,
            compressed: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DensityRec {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) unit: DensityUnit,
}

impl Default for DensityRec {
    fn default() -> Self {
        DensityRec { x: 0, y: 0, unit: DensityUnit::Unknown }
    }
}

/// A background colour: exactly one of an index, a grey level or an RGB triple.
#[derive(Clone, Debug, Default)]
pub(crate) struct BackgroundRec {
    pub(crate) index: Option<u8>,
    pub(crate) grey: Option<u16>,
    pub(crate) rgb: Option<[u16; 3]>,
}

#[derive(Clone, Debug)]
pub(crate) struct ChunkRec {
    /// The chunk's four name bytes.
    pub(crate) name: [u8; 4],
    pub(crate) place: ChunkPlace,
    pub(crate) blob: u32,
}

impl Default for ChunkRec {
    fn default() -> Self {
        ChunkRec { name: [0; 4], place: ChunkPlace::BeforeIdat, blob: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SegmentRec {
    pub(crate) marker: u8,
    pub(crate) blob: u32,
}

text_names!(RenderingIntent, "rendering intent", {
    RenderingIntent::Perceptual => "perceptual",
    RenderingIntent::RelativeColorimetric => "relative_colorimetric",
    RenderingIntent::Saturation => "saturation",
    RenderingIntent::AbsoluteColorimetric => "absolute_colorimetric",
});
text_names!(TextKind, "text kind", { TextKind::Latin1 => "latin1", TextKind::Utf8 => "utf8" });
text_names!(ChunkPlace, "chunk place", {
    ChunkPlace::BeforePlte => "before_plte",
    ChunkPlace::BeforeIdat => "before_idat",
    ChunkPlace::AfterIdat => "after_idat",
});

fn manifest_fields(o: &mut Obj<'_, '_, '_>, v: &mut Manifest) {
    o.req("format", &mut v.format);
    o.req("version", &mut v.version);
    o.req("width", &mut v.width);
    o.req("height", &mut v.height);
    o.req("depth", &mut v.depth);
    o.req("next_id", &mut v.next_id);
    o.opt("linear_light", &mut v.linear_light, &false);
    o.opt("meta", &mut v.meta, &MetaRec::default());
    o.opt("rasters", &mut v.rasters, &Vec::new());
    o.opt("layers", &mut v.layers, &Vec::new());
}

fn layer_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayerRec) {
    o.req("id", &mut v.id);
    o.req("name", &mut v.name);
    o.req("visible", &mut v.visible);
    o.req("locked", &mut v.locked);
    o.req("opacity", &mut v.opacity);
    o.req("blend", &mut v.blend);
    o.req("clip", &mut v.clip);
    o.some("mask", &mut v.mask);
    if o.reading() {
        match o.pick(&["pixels", "group", "adjustment", "text"], "layer kind") {
            Some("pixels") => {
                let mut p = PixelsRec::default();
                o.req("pixels", &mut p);
                v.kind = KindRec::Pixels(p);
            }
            Some("group") => {
                let mut g = GroupRec::default();
                o.req("group", &mut g);
                v.kind = KindRec::Group(g);
            }
            Some("text") => {
                let mut t = TextKindRec::default();
                o.req("text", &mut t);
                v.kind = KindRec::Text(Box::new(t));
            }
            Some(_) => {
                let mut s = Step::Invert(Default::default());
                o.req("adjustment", &mut s);
                v.kind = KindRec::Adjustment(s);
            }
            None => {}
        }
    } else {
        match &v.kind {
            KindRec::Pixels(p) => o.put("pixels", p),
            KindRec::Group(g) => o.put("group", g),
            KindRec::Adjustment(s) => o.put("adjustment", s),
            KindRec::Text(t) => o.put("text", &**t),
        }
    }
}

fn pixels_fields(o: &mut Obj<'_, '_, '_>, v: &mut PixelsRec) {
    o.req("raster", &mut v.raster);
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
}

fn text_kind_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextKindRec) {
    let mut text = v.layer.text.text().to_string();
    o.req("text", &mut text);
    if o.reading() {
        v.layer.text = crate::text::RichText::new(&text, v.layer.text.root().clone());
        if o.node_of("font").is_some() {
            // 0.34's record (versions 2 to 4): bkimage.rs checks the version and builds the layer
            let mut r = V4Rec::default();
            o.req("font", &mut r.font);
            o.opt("size", &mut r.size, &32.0);
            o.opt("color", &mut r.color, &[0.0, 0.0, 0.0, 1.0]);
            o.opt("line_spacing", &mut r.line_spacing, &1.0);
            let d = TextLayer::new("");
            o.opt("align", &mut v.layer.align, &d.align);
            let p = v.layer.placement;
            let mut m = [p.a, p.b, p.c, p.d, p.e, p.f];
            o.opt("placement", &mut m, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            v.layer.placement =
                crate::imaging::resample::Affine { a: m[0], b: m[1], c: m[2], d: m[3], e: m[4], f: m[5] };
            o.opt("antialias", &mut v.layer.antialias, &d.antialias);
            v.v4 = Some(r);
            return;
        }
    }
    o.req("fonts", &mut v.fonts);
    super::edit::text_settings_fields(o, &mut v.layer);
}

fn font_fields(o: &mut Obj<'_, '_, '_>, v: &mut FontRec) {
    if o.reading() {
        o.pick(&["builtin", "blob"], "font");
    }
    o.some("family", &mut v.family);
    o.some("builtin", &mut v.builtin);
    o.some("blob", &mut v.blob);
    o.opt("face", &mut v.face, &0);
}

fn group_fields(o: &mut Obj<'_, '_, '_>, v: &mut GroupRec) {
    o.req("pass_through", &mut v.pass_through);
    o.req("layers", &mut v.layers);
}

fn mask_fields(o: &mut Obj<'_, '_, '_>, v: &mut MaskRec) {
    o.req("raster", &mut v.raster);
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    o.req("reveal_outside", &mut v.reveal_outside);
    o.req("enabled", &mut v.enabled);
}

fn meta_fields(o: &mut Obj<'_, '_, '_>, v: &mut MetaRec) {
    o.some("gamma", &mut v.gamma);
    o.some("chromaticities", &mut v.chromaticities);
    o.some("srgb_intent", &mut v.srgb_intent);
    o.some("icc", &mut v.icc);
    o.opt("text", &mut v.text, &Vec::new());
    o.some("density", &mut v.density);
    o.some("modified", &mut v.modified);
    o.some("exif", &mut v.exif);
    o.opt("orientation", &mut v.orientation, &crate::imaging::Orientation::Normal);
    o.some("significant_bits", &mut v.significant_bits);
    o.some("background", &mut v.background);
    o.opt("png_chunks", &mut v.png_chunks, &Vec::new());
    o.opt("jpeg_segments", &mut v.jpeg_segments, &Vec::new());
}

fn icc_fields(o: &mut Obj<'_, '_, '_>, v: &mut IccRec) {
    o.req("name", &mut v.name);
    o.req("blob", &mut v.blob);
}

fn text_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextRec) {
    let d = TextRec::default();
    o.req("key", &mut v.key);
    o.req("value", &mut v.value);
    o.opt("language", &mut v.language, &d.language);
    o.opt("translated_key", &mut v.translated_key, &d.translated_key);
    o.req("kind", &mut v.kind);
    o.opt("compressed", &mut v.compressed, &d.compressed);
}

fn density_fields(o: &mut Obj<'_, '_, '_>, v: &mut DensityRec) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    o.req("unit", &mut v.unit);
}

fn background_fields(o: &mut Obj<'_, '_, '_>, v: &mut BackgroundRec) {
    if o.reading() {
        o.pick(&["index", "grey", "rgb"], "background colour");
    }
    o.some("index", &mut v.index);
    o.some("grey", &mut v.grey);
    o.some("rgb", &mut v.rgb);
}

fn chunk_fields(o: &mut Obj<'_, '_, '_>, v: &mut ChunkRec) {
    o.req("name", &mut v.name);
    o.req("place", &mut v.place);
    o.req("blob", &mut v.blob);
}

fn segment_fields(o: &mut Obj<'_, '_, '_>, v: &mut SegmentRec) {
    o.req("marker", &mut v.marker);
    o.req("blob", &mut v.blob);
}

text_struct!(Manifest, manifest_fields);
text_struct!(LayerRec, layer_fields);
text_struct!(PixelsRec, pixels_fields);
text_struct!(GroupRec, group_fields);
text_struct!(TextKindRec, text_kind_fields);
text_struct!(FontRec, font_fields);
text_struct!(MaskRec, mask_fields);
text_struct!(MetaRec, meta_fields);
text_struct!(IccRec, icc_fields);
text_struct!(TextRec, text_fields);
text_struct!(DensityRec, density_fields);
text_struct!(BackgroundRec, background_fields);
text_struct!(ChunkRec, chunk_fields);
text_struct!(SegmentRec, segment_fields);

/// Option text and manifests name no files.
fn no_files(p: &Path) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no file \"{}\" can be read here", p.display())))
}

pub(super) fn read_root<T>(bytes: &[u8], f: impl FnOnce(&mut Ctx<'_>, Node<'_>) -> Option<T>) -> Result<T, DataError> {
    let doc = Document::read_json(bytes, &ReadOptions::default())?;
    let root = doc.node(doc.root()).ok_or_else(|| DataError::new(data::Pos::default(), "the text holds no value"))?;
    let env =
        ReadEnv { base: PathBuf::new(), files: &no_files, open: OpenOptions::default(), sources: Sources::default() };
    let mut c = Ctx::new(Dir::Read(env));
    let out = f(&mut c, root);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the text could not be read")),
    }
}

pub(super) fn write_root(f: impl FnOnce(&mut Ctx<'_>) -> Option<Value>) -> Result<Value, DataError> {
    let mut c = Ctx::new(Dir::Write(WriteEnv { base: PathBuf::new(), sources: None }));
    let out = f(&mut c);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the text could not be written")),
    }
}

/// Reads a manifest. The format name and version are checked by the caller (an unknown key in a newer file is
/// reported as a newer file, not as the key).
pub(crate) fn read_manifest(bytes: &[u8]) -> Result<Manifest, DataError> {
    read_root(bytes, Manifest::get)
}

/// The format name and version of a manifest, read on their own (before the rest is checked).
pub(crate) fn manifest_version(bytes: &[u8]) -> Option<(String, i64)> {
    let doc = Document::read_json(bytes, &ReadOptions::default()).ok()?;
    let root = doc.node(doc.root())?;
    if root.kind() != Kind::Object {
        return None;
    }
    let f = root.get("format")?.as_str()?.to_string();
    let v = root.get("version")?.as_i64()?;
    Some((f, v))
}

/// The manifest as JSON text, laid out as the other documents are (one value per line, short ones inline).
pub(crate) fn write_manifest(m: &Manifest) -> Result<String, DataError> {
    let v = write_root(|c| m.put(c))?;
    Ok(super::layout(&v))
}

// ------------------------------------------------------------------ option sets

impl Text for Preview {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Preview> {
        match n.kind() {
            Kind::String => match n.as_str() {
                Some("none") => Some(Preview::None),
                Some("full") => Some(Preview::Full),
                _ => {
                    c.fail(n, "a preview is \"none\", \"full\" or a thumbnail's longest side in pixels");
                    None
                }
            },
            _ => {
                let s = u32::get(c, n)?;
                if s == 0 {
                    c.fail(n, "a thumbnail is at least 1 pixel");
                    return None;
                }
                Some(Preview::Thumbnail(s))
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            Preview::None => Some(Value::String("none".into())),
            Preview::Full => Some(Value::String("full".into())),
            Preview::Thumbnail(0) => {
                c.fail_plain("a thumbnail is at least 1 pixel");
                None
            }
            Preview::Thumbnail(s) => Some(Value::Int(*s as i64)),
        }
    }
    fn same(&self, o: &Preview) -> bool {
        self == o
    }
}

/// The names of a small enum's variants, both ways.
fn named<T: Copy + PartialEq>(c: &mut Ctx<'_>, n: Node<'_>, what: &str, all: &[(&str, T)]) -> Option<T> {
    if let Some(v) = n.as_str().and_then(|k| all.iter().find(|(name, _)| *name == k)) {
        return Some(v.1);
    }
    let names: Vec<String> = all.iter().map(|(k, _)| format!("\"{k}\"")).collect();
    c.fail(n, format!("{what} is {}", names.join(", ")));
    None
}

const PSD_COMPRESSIONS: [(&str, PsdCompression); 3] =
    [("rle", PsdCompression::Rle), ("raw", PsdCompression::Raw), ("zip", PsdCompression::Zip)];
const PSD_GREYS: [(&str, PsdGrey); 3] = [("rgb", PsdGrey::Rgb), ("auto", PsdGrey::Auto), ("grey", PsdGrey::Grey)];

impl Text for PsdCompression {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<PsdCompression> {
        named(c, n, "a PSD compression", &PSD_COMPRESSIONS)
    }
    fn put(&self, _c: &mut Ctx<'_>) -> Option<Value> {
        PSD_COMPRESSIONS.iter().find(|(_, v)| v == self).map(|(k, _)| Value::String((*k).into()))
    }
    fn same(&self, o: &PsdCompression) -> bool {
        self == o
    }
}

impl Text for PsdGrey {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<PsdGrey> {
        named(c, n, "a PSD colour mode", &PSD_GREYS)
    }
    fn put(&self, _c: &mut Ctx<'_>) -> Option<Value> {
        PSD_GREYS.iter().find(|(_, v)| v == self).map(|(k, _)| Value::String((*k).into()))
    }
    fn same(&self, o: &PsdGrey) -> bool {
        self == o
    }
}

fn psd_fields(o: &mut Obj<'_, '_, '_>, v: &mut PsdOptions) {
    let d = PsdOptions::default();
    o.opt("compression", &mut v.compression, &d.compression);
    o.opt("grey", &mut v.grey, &d.grey);
}

fn save_fields(o: &mut Obj<'_, '_, '_>, v: &mut SaveOptions) {
    let d = SaveOptions::default();
    o.opt("preview", &mut v.preview, &d.preview);
    o.opt("level", &mut v.level, &d.level);
    o.check("level", v.level <= 9, "the DEFLATE level is 0 to 9");
}

fn load_fields(o: &mut Obj<'_, '_, '_>, v: &mut LoadOptions) {
    let d = LoadOptions::default();
    super::batch::open_options(o, &mut v.open);
    o.opt("apply_orientation", &mut v.open.apply_orientation, &d.open.apply_orientation);
    o.opt("max_layers", &mut v.max_layers, &d.max_layers);
    o.opt("max_document_bytes", &mut v.max_document_bytes, &d.max_document_bytes);
    o.opt("frames_as_layers", &mut v.frames_as_layers, &d.frames_as_layers);
    o.opt("zip", &mut v.zip, &d.zip);
    o.some("profile", &mut v.profile);
}

fn ora_fields(o: &mut Obj<'_, '_, '_>, v: &mut OraOptions) {
    let d = OraOptions::default();
    o.opt("level", &mut v.level, &d.level);
    o.check("level", v.level <= 9, "the DEFLATE level is 0 to 9");
}

fn export_fields(o: &mut Obj<'_, '_, '_>, v: &mut ExportOptions) {
    let d = ExportOptions::default();
    o.opt("format", &mut v.encode, &d.encode);
    o.some("background", &mut v.background);
    o.some("profile", &mut v.profile);
}

fn layer_export_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayerExportOptions) {
    let d = LayerExportOptions::default();
    o.opt("format", &mut v.encode, &d.encode);
    o.some("background", &mut v.background);
    o.opt("names", &mut v.names, &d.names);
    o.opt("trim", &mut v.trim, &d.trim);
    o.opt("groups", &mut v.groups, &d.groups);
    o.opt("hidden", &mut v.hidden, &d.hidden);
    o.some("profile", &mut v.profile);
    let ok = crate::imaging::doc::check_template(&v.names);
    o.check("names", ok.is_ok(), ok.as_ref().err().map_or("", String::as_str));
}

/// Reads an option object with a field visitor, over `v` as the defaults.
pub(crate) fn read_obj<T>(text: &str, v: T, visit: fn(&mut Obj<'_, '_, '_>, &mut T)) -> Result<T, DataError> {
    read_root(text.as_bytes(), |c, n| {
        let mut v = v;
        let mut o = Obj::new(c, Some(n))?;
        visit(&mut o, &mut v);
        o.finish()?;
        Some(v)
    })
}

/// Writes an option object on one line.
pub(crate) fn write_obj<T: Clone>(v: &T, visit: fn(&mut Obj<'_, '_, '_>, &mut T)) -> Result<String, DataError> {
    let mut w = v.clone();
    let v = write_root(|c| {
        let mut o = Obj::new(c, None)?;
        visit(&mut o, &mut w);
        o.finish()
    })?;
    Ok(inline(&v))
}

impl SaveOptions {
    /// Reads saving options from JSON text: `preview` (`"none"`, `"full"` or a thumbnail's longest side, default
    /// 256) and `level` (DEFLATE, 0 to 9, default 6). `threads` and `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Preview, SaveOptions};
    /// let o = SaveOptions::from_text(r#"{"preview": "full", "level": 9}"#).unwrap();
    /// assert_eq!((o.preview, o.level), (Preview::Full, 9));
    /// assert_eq!(o.to_text().unwrap(), r#"{"preview": "full", "level": 9}"#);
    /// assert_eq!(SaveOptions::from_text(r#"{"preview": 64}"#).unwrap().preview, Preview::Thumbnail(64));
    /// ```
    pub fn from_text(text: &str) -> Result<SaveOptions, DataError> {
        read_obj(text, SaveOptions::default(), save_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, save_fields)
    }
}

impl LoadOptions {
    /// Reads loading options from JSON text: [`OpenOptions::from_text`]'s keys (for the codecs, and the limits
    /// and `strict` / `allow_partial` rules of `.bkimage` files too), then `max_layers`, `max_document_bytes`,
    /// `frames_as_layers` and `zip` (an OpenRaster file's [`ZipLimits`](crate::compress::zip::ZipLimits), as
    /// [`ZipLimits::from_text`](crate::compress::zip::ZipLimits::from_text) reads them) and `profile` (a colour
    /// profile to convert to: `"srgb"`, `"linear_srgb"`, `"display_p3"` or `{"icc": base64}`). `threads` and
    /// `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::LoadOptions;
    /// let o = LoadOptions::from_text(r#"{"strict": true, "max_layers": 100, "frames_as_layers": false}"#).unwrap();
    /// assert!(o.open.strict && o.max_layers == 100 && !o.frames_as_layers);
    /// assert_eq!(o.to_text().unwrap(), r#"{"strict": true, "max_layers": 100, "frames_as_layers": false}"#);
    /// let z = LoadOptions::from_text(r#"{"zip": {"max_entries": 10}}"#).unwrap();
    /// assert_eq!((z.zip.max_entries, z.zip.max_total), (10, 4 << 30));
    /// ```
    pub fn from_text(text: &str) -> Result<LoadOptions, DataError> {
        read_obj(text, LoadOptions::default(), load_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, load_fields)
    }
}

impl OraOptions {
    /// Reads OpenRaster writing options from JSON text: `level` (DEFLATE, 0 to 9, default 6). `threads` and
    /// `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::OraOptions;
    /// assert_eq!(OraOptions::from_text(r#"{"level": 9}"#).unwrap().level, 9);
    /// assert!(OraOptions::from_text(r#"{"level": 10}"#).is_err());
    /// assert_eq!(OraOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<OraOptions, DataError> {
        read_obj(text, OraOptions::default(), ora_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, ora_fields)
    }
}

impl ExportOptions {
    /// Reads export options from JSON text: `format` (an [`EncodeOptions`](crate::imaging::EncodeOptions) text: `{"jpeg": {"quality": 90}}`,
    /// `"qoi"`; PNG by default), `background` (`[r, g, b]`, 8-bit sRGB) and `profile` (as in
    /// [`LoadOptions::from_text`]). `threads` and `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::ExportOptions;
    /// use brightkiln::imaging::Format;
    /// let o = ExportOptions::from_text(r#"{"format": "qoi", "background": [255, 255, 255]}"#).unwrap();
    /// assert_eq!((o.encode.format(), o.background), (Format::Qoi, Some([255, 255, 255])));
    /// assert_eq!(o.to_text().unwrap(), r#"{"format": "qoi", "background": [255, 255, 255]}"#);
    /// ```
    pub fn from_text(text: &str) -> Result<ExportOptions, DataError> {
        read_obj(text, ExportOptions::default(), export_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, export_fields)
    }
}

impl LayerExportOptions {
    /// Reads layer export options from JSON text: [`ExportOptions::from_text`]'s keys, then `names` (the file
    /// name template), `trim`, `groups` and `hidden`. `threads` and `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::LayerExportOptions;
    /// let o = LayerExportOptions::from_text(r#"{"names": "{name}", "trim": true}"#).unwrap();
    /// assert!(o.trim && o.names == "{name}");
    /// assert!(LayerExportOptions::from_text(r#"{"names": "{nmae}"}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<LayerExportOptions, DataError> {
        read_obj(text, LayerExportOptions::default(), layer_export_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, layer_export_fields)
    }
}

impl PsdOptions {
    /// Reads PSD writing options from JSON text: `compression` (`"rle"`, the default, `"raw"` or `"zip"`) and
    /// `grey` (`"rgb"`, the default, `"auto"` or `"grey"`). `threads` and `cancel` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{PsdCompression, PsdGrey, PsdOptions};
    /// let o = PsdOptions::from_text(r#"{"compression": "zip", "grey": "auto"}"#).unwrap();
    /// assert_eq!((o.compression, o.grey), (PsdCompression::Zip, PsdGrey::Auto));
    /// assert_eq!(o.to_text().unwrap(), r#"{"compression": "zip", "grey": "auto"}"#);
    /// assert!(PsdOptions::from_text(r#"{"compression": "lzw"}"#).is_err());
    /// assert_eq!(PsdOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<PsdOptions, DataError> {
        read_obj(text, PsdOptions::default(), psd_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, psd_fields)
    }
}

super::io::text_struct!(SaveOptions, save_fields);
super::io::text_struct!(OraOptions, ora_fields);
super::io::text_struct!(PsdOptions, psd_fields);
super::io::text_struct!(ExportOptions, export_fields);

/// A [`SaveFormat`] as read and written: exactly one of the four.
#[derive(Clone, Default, Debug)]
struct FormatRec {
    bkimage: Option<SaveOptions>,
    ora: Option<OraOptions>,
    psd: Option<PsdOptions>,
    image: Option<ImageRec>,
}

/// An image format's options in a save format's text: as [`ExportOptions`]' text, but `format` is always written
/// (the codec is what the format is).
#[derive(Clone, Default, Debug)]
struct ImageRec(ExportOptions);

fn image_rec_fields(o: &mut Obj<'_, '_, '_>, v: &mut ImageRec) {
    if o.reading() {
        export_fields(o, &mut v.0);
    } else {
        o.put("format", &v.0.encode);
        o.some("background", &mut v.0.background);
        o.some("profile", &mut v.0.profile);
    }
}

super::io::text_struct!(ImageRec, image_rec_fields);

fn format_fields(o: &mut Obj<'_, '_, '_>, v: &mut FormatRec) {
    o.some("bkimage", &mut v.bkimage);
    o.some("ora", &mut v.ora);
    o.some("psd", &mut v.psd);
    o.some("image", &mut v.image);
    let n = [v.bkimage.is_some(), v.ora.is_some(), v.psd.is_some(), v.image.is_some()].iter().filter(|b| **b).count();
    o.check("bkimage", n == 1, "a save format is one of bkimage, ora, psd or image");
}

impl SaveFormat {
    /// Reads a format and its options from JSON text: an object of one key, `bkimage` ([`SaveOptions`]' text),
    /// `ora` ([`OraOptions`]'), `psd` ([`PsdOptions`]') or `image` ([`ExportOptions`]', whose `format` picks the
    /// codec).
    ///
    /// ```
    /// use brightkiln::imaging::doc::SaveFormat;
    /// let f = SaveFormat::from_text(r#"{"image": {"format": {"jpeg": {"quality": 80}}}}"#).unwrap();
    /// assert_eq!((f.name(), f.extension()), ("JPEG", "jpg"));
    /// assert_eq!(f.to_text().unwrap(), r#"{"image": {"format": {"jpeg": {"quality": 80}}}}"#);
    /// assert_eq!(SaveFormat::from_text(r#"{"ora": {}}"#).unwrap().name(), "OpenRaster");
    /// // the codec is always written, even PNG's defaults
    /// let png = SaveFormat::from_text(r#"{"image": {}}"#).unwrap();
    /// assert_eq!(png.to_text().unwrap(), r#"{"image": {"format": {"png": {}}}}"#);
    /// assert!(SaveFormat::from_text(r#"{"ora": {}, "psd": {}}"#).is_err());
    /// assert!(SaveFormat::from_text("{}").is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<SaveFormat, DataError> {
        let r = read_obj(text, FormatRec::default(), format_fields)?;
        Ok(match r {
            FormatRec { bkimage: Some(o), .. } => SaveFormat::BkImage(o),
            FormatRec { ora: Some(o), .. } => SaveFormat::OpenRaster(o),
            FormatRec { psd: Some(o), .. } => SaveFormat::Psd(o),
            FormatRec { image: Some(o), .. } => SaveFormat::Image(o.0),
            _ => {
                return Err(DataError::new(data::Pos::default(), "a save format is one of bkimage, ora, psd or image"))
            }
        })
    }

    /// The format and its options as one line of JSON (options equal to their defaults left out).
    pub fn to_text(&self) -> Result<String, DataError> {
        let mut r = FormatRec::default();
        match self {
            SaveFormat::BkImage(o) => r.bkimage = Some(o.clone()),
            SaveFormat::OpenRaster(o) => r.ora = Some(o.clone()),
            SaveFormat::Psd(o) => r.psd = Some(o.clone()),
            SaveFormat::Image(o) => r.image = Some(ImageRec(o.clone())),
        }
        write_obj(&r, format_fields)
    }
}

super::io::text_struct!(FormatRec, format_fields);

impl FormatRec {
    fn of(f: &SaveFormat) -> FormatRec {
        let mut r = FormatRec::default();
        match f {
            SaveFormat::BkImage(o) => r.bkimage = Some(o.clone()),
            SaveFormat::OpenRaster(o) => r.ora = Some(o.clone()),
            SaveFormat::Psd(o) => r.psd = Some(o.clone()),
            SaveFormat::Image(o) => r.image = Some(ImageRec(o.clone())),
        }
        r
    }

    fn format(self) -> Option<SaveFormat> {
        Some(match self {
            FormatRec { bkimage: Some(o), .. } => SaveFormat::BkImage(o),
            FormatRec { ora: Some(o), .. } => SaveFormat::OpenRaster(o),
            FormatRec { psd: Some(o), .. } => SaveFormat::Psd(o),
            FormatRec { image: Some(o), .. } => SaveFormat::Image(o.0),
            _ => return None,
        })
    }
}

/// A save format inside other option text (the file dialog's `formats`).
impl super::io::Text for SaveFormat {
    fn get(c: &mut super::io::Ctx<'_>, n: Node<'_>) -> Option<Self> {
        <FormatRec as super::io::Text>::get(c, n)?.format()
    }
    fn put(&self, c: &mut super::io::Ctx<'_>) -> Option<Value> {
        FormatRec::of(self).put(c)
    }
    fn same(&self, o: &Self) -> bool {
        self.to_text().ok() == o.to_text().ok()
    }
}
