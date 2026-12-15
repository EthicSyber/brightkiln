//! Option sets on their own in the text form, for the C and Python APIs: [`OpenOptions`], [`EncodeOptions`] and
//! [`ConvertOptions`] read from and written as one JSON object, with the same keys, ranges and messages as inside
//! a batch or pipeline document.

use super::io::{text_names, Ctx, Dir, Obj, ReadEnv, Text, WriteEnv};
use super::{inline, Sources};
use crate::data::{self, DataError, Document, ReadOptions, Value};
use crate::imaging::adjust::{AdjustOptions, AutoLevels, HistogramOptions};
use crate::imaging::batch::{ApplyOptions, DryRun, Input, Output, RunOptions};
use crate::imaging::composite::{BlendMode, Composite};
use crate::imaging::filter::EdgeDetect;
use crate::imaging::{
    ComposeBackground, ComposeOptions, ConvertOptions, EncodeOptions, Limits, OpenOptions, OverMath, QuantizeOptions,
};
use std::path::{Path, PathBuf};

pub(crate) use super::batch::{settings_from_text, settings_to_text};

/// Option text names no files: a visitor asking for a picture not in the sources gets this error.
fn no_files(p: &Path) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("no picture or data named \"{}\" was given (bk_img_sources_add_image)", p.display()),
    ))
}

/// Reads option text with `f` given the root node.
fn read<T>(text: &str, f: impl FnOnce(&mut Ctx<'_>, data::Node<'_>) -> Option<T>) -> Result<T, DataError> {
    let doc = Document::read_json(text.as_bytes(), &ReadOptions::default())?;
    let root =
        doc.node(doc.root()).ok_or_else(|| DataError::new(data::Pos::default(), "the option text holds no value"))?;
    let env =
        ReadEnv { base: PathBuf::new(), files: &no_files, open: OpenOptions::default(), sources: Sources::default() };
    let mut c = Ctx::new(Dir::Read(env));
    let out = f(&mut c, root);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the option text could not be read")),
    }
}

/// Writes options with `f` into one line of JSON.
fn write(f: impl FnOnce(&mut Ctx<'_>) -> Option<Value>) -> Result<String, DataError> {
    let mut c = Ctx::new(Dir::Write(WriteEnv { base: PathBuf::new(), sources: None }));
    let out = f(&mut c);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(inline(&v)),
        (None, None) => Err(DataError::new(data::Pos::default(), "the options could not be written")),
    }
}

/// Reads an object with a field visitor.
pub(super) fn read_obj<T>(text: &str, v: T, visit: fn(&mut Obj<'_, '_, '_>, &mut T)) -> Result<T, DataError> {
    read(text, |c, n| {
        let mut v = v;
        let mut o = Obj::new(c, Some(n))?;
        visit(&mut o, &mut v);
        o.finish()?;
        Some(v)
    })
}

/// Writes an object with a field visitor.
fn write_obj<T: Clone>(v: &T, visit: fn(&mut Obj<'_, '_, '_>, &mut T)) -> Result<String, DataError> {
    let mut w = v.clone();
    write(|c| {
        let mut o = Obj::new(c, None)?;
        visit(&mut o, &mut w);
        o.finish()
    })
}

/// The keys of a batch's `open` options, then `apply_orientation` (a batch run sets that itself).
fn open_all(o: &mut Obj<'_, '_, '_>, v: &mut OpenOptions) {
    super::batch::open_options(o, v);
    let d = OpenOptions::default();
    o.opt("apply_orientation", &mut v.apply_orientation, &d.apply_orientation);
}

impl OpenOptions {
    /// Reads decoding options from JSON text: an object with the keys of a batch document's `open` options
    /// (`limits`, `keep_metadata`, `strict`, `allow_partial`, `expand_palette`, `max_file_bytes`, `page`) and
    /// `apply_orientation`. Keys left out keep their defaults; unknown keys and values out of range are errors
    /// with their line, column and key. `threads` is not part of the text (the caller sets it, as a batch run
    /// does).
    ///
    /// ```
    /// use brightkiln::imaging::OpenOptions;
    /// let o = OpenOptions::from_text(r#"{"page": 2, "limits": {"max_width": 4096}, "apply_orientation": false}"#)
    ///     .unwrap();
    /// assert_eq!((o.page, o.limits.max_width, o.apply_orientation), (2, 4096, false));
    /// assert_eq!(o.to_text().unwrap(), r#"{"limits": {"max_width": 4096}, "page": 2, "apply_orientation": false}"#);
    /// let e = OpenOptions::from_text(r#"{"threads": 4}"#).unwrap_err();
    /// assert!(e.to_string().starts_with("line 1, column 13: unknown key \"threads\""), "{e}");
    /// ```
    pub fn from_text(text: &str) -> Result<OpenOptions, DataError> {
        read_obj(text, OpenOptions::default(), open_all)
    }

    /// The options as one line of JSON, values equal to their defaults left out (`{}` for the defaults);
    /// `threads` is not written.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, open_all)
    }
}

impl EncodeOptions {
    /// Reads encoding options from JSON text, written as a batch document's `output_format` value: a format name
    /// (`"qoi"`, `"pnm"`, `"pfm"`) or an object with one key, the format, holding its options (`{"jpeg":
    /// {"quality": 90}}`, `{"png": {}}`). The encoders' `threads` are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::{jpeg, EncodeOptions};
    /// let o = EncodeOptions::from_text(r#"{"jpeg": {"quality": 90}}"#).unwrap();
    /// assert!(matches!(o, EncodeOptions::Jpeg(jpeg::EncodeOptions { quality: 90, .. })));
    /// assert_eq!(o.to_text().unwrap(), r#"{"jpeg": {"quality": 90}}"#);
    /// assert_eq!(EncodeOptions::from_text(r#""qoi""#).unwrap().to_text().unwrap(), r#""qoi""#);
    /// assert!(EncodeOptions::from_text(r#"{"jpeg": {"quality": 101}}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<EncodeOptions, DataError> {
        read(text, EncodeOptions::get)
    }

    /// The options as one line of JSON (see [`EncodeOptions::from_text`]); values equal to their defaults are
    /// left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write(|c| self.put(c))
    }
}

impl ConvertOptions {
    /// Reads conversion options from JSON text: an object with a convert step's keys besides `format`
    /// (`background`, `luma_weights`, `luma_linear`, `palette`, `dither`). `threads` is not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::{ConvertOptions, Dither};
    /// let o = ConvertOptions::from_text(r#"{"luma_linear": true, "dither": {"ordered": {"size": 4}}}"#).unwrap();
    /// assert!(o.luma_linear && o.dither == Dither::Ordered { size: 4, amount: None });
    /// assert_eq!(o.to_text().unwrap(), r#"{"luma_linear": true, "dither": {"ordered": {"size": 4}}}"#);
    /// assert_eq!(ConvertOptions::default().to_text().unwrap(), "{}");
    /// ```
    pub fn from_text(text: &str) -> Result<ConvertOptions, DataError> {
        read_obj(text, ConvertOptions::default(), super::steps::convert_options)
    }

    /// The options as one line of JSON, values equal to their defaults left out; `threads` is not written.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, super::steps::convert_options)
    }
}

text_names!(ComposeBackground, "compose background", {
    ComposeBackground::Transparent => "transparent",
    ComposeBackground::FileColour => "file_colour",
});
text_names!(OverMath, "over arithmetic", {
    OverMath::Exact => "exact",
    OverMath::Libwebp => "libwebp",
});

fn compose_fields(o: &mut Obj<'_, '_, '_>, v: &mut ComposeOptions) {
    let d = ComposeOptions::default();
    o.opt("format", &mut v.format, &d.format);
    o.opt("background", &mut v.background, &d.background);
    o.opt("over", &mut v.over, &d.over);
}

super::io::text_struct!(ComposeOptions, compose_fields);

impl ComposeOptions {
    /// Reads canvas options ([`AnimatedRaster::canvases`](crate::imaging::AnimatedRaster::canvases)) from JSON
    /// text: `format` (a pixel format object, `{"mode": "rgba", "depth": "u8"}` or `"u16"`), `background`
    /// (`"transparent"` or `"file_colour"`) and `over` (`"exact"` or `"libwebp"`).
    ///
    /// ```
    /// use brightkiln::imaging::{ComposeBackground, ComposeOptions, OverMath, PixelFormat};
    /// let o = ComposeOptions::from_text(r#"{"format": {"mode": "rgba", "depth": "u16"}, "over": "libwebp"}"#)
    ///     .unwrap();
    /// assert_eq!((o.format, o.background, o.over), (PixelFormat::RGBA16, ComposeBackground::Transparent, OverMath::Libwebp));
    /// assert_eq!(o.to_text().unwrap(), r#"{"format": {"mode": "rgba", "depth": "u16"}, "over": "libwebp"}"#);
    /// assert!(ComposeOptions::from_text(r#"{"background": "white"}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<ComposeOptions, DataError> {
        read_obj(text, ComposeOptions::default(), compose_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, compose_fields)
    }
}

// ---- option sets of the C and Python operations (5c2) ----

/// Reads option text whose visitor may name pictures: they are taken from `sources` (a name not there is an
/// error naming it); files are never read.
fn read_in<T>(
    text: &str,
    sources: &mut Sources,
    f: impl FnOnce(&mut Ctx<'_>, data::Node<'_>) -> Option<T>,
) -> Result<T, DataError> {
    let doc = Document::read_json(text.as_bytes(), &ReadOptions::default())?;
    let root =
        doc.node(doc.root()).ok_or_else(|| DataError::new(data::Pos::default(), "the option text holds no value"))?;
    let env = ReadEnv {
        base: PathBuf::new(),
        files: &no_files,
        open: OpenOptions::default(),
        sources: std::mem::take(sources),
    };
    let mut c = Ctx::new(Dir::Read(env));
    let out = f(&mut c, root);
    if let Dir::Read(r) = &mut c.dir {
        *sources = std::mem::take(&mut r.sources);
    }
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the option text could not be read")),
    }
}

/// Writes options whose visitor may hold pictures, written as their names in `sources`.
fn write_in(sources: &Sources, f: impl FnOnce(&mut Ctx<'_>) -> Option<Value>) -> Result<String, DataError> {
    let mut c = Ctx::new(Dir::Write(WriteEnv { base: PathBuf::new(), sources: Some(sources) }));
    let out = f(&mut c);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(inline(&v)),
        (None, None) => Err(DataError::new(data::Pos::default(), "the options could not be written")),
    }
}

/// [`blend`](crate::imaging::composite::blend)'s settings as text: `mode` (`"normal"`), `light`, `dither`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BlendText {
    pub(crate) mode: BlendMode,
    pub(crate) base: AdjustOptions,
}

fn blend_fields(o: &mut Obj<'_, '_, '_>, v: &mut BlendText) {
    o.opt("mode", &mut v.mode, &BlendMode::Normal);
    super::steps::adjust_base(o, &mut v.base);
}

pub(crate) fn blend_from_text(text: &str) -> Result<BlendText, DataError> {
    read_obj(text, BlendText::default(), blend_fields)
}

pub(crate) fn blend_to_text(v: &BlendText) -> Result<String, DataError> {
    write_obj(v, blend_fields)
}

/// [`composite`](crate::imaging::composite::composite)'s settings as text: the overlay step's compositing keys
/// (`x`, `y`, `op`, `blend`, `opacity`, `mask`, `luma_weights`, `light`, `dither`), the mask's image from `sources`.
pub(crate) fn composite_from_text(text: &str, sources: &mut Sources) -> Result<Composite, DataError> {
    read_in(text, sources, |c, n| {
        let mut v = Composite::default();
        let mut o = Obj::new(c, Some(n))?;
        super::steps::composite(&mut o, &mut v);
        o.finish()?;
        Some(v)
    })
}

pub(crate) fn composite_to_text(v: &Composite, sources: &Sources) -> Result<String, DataError> {
    let mut w = v.clone();
    write_in(sources, |c| {
        let mut o = Obj::new(c, None)?;
        super::steps::composite(&mut o, &mut w);
        o.finish()
    })
}

fn histogram_fields(o: &mut Obj<'_, '_, '_>, v: &mut HistogramOptions) {
    const MSG: &str = "a histogram has 1..=16777216 bins over a finite range";
    let d = HistogramOptions::default();
    o.opt("bins", &mut v.bins, &d.bins);
    o.check("bins", (1..=1 << 24).contains(&v.bins), MSG);
    o.opt("range", &mut v.range, &d.range);
    o.check("range", v.range[0].is_finite() && v.range[1].is_finite() && v.range[0] < v.range[1], MSG);
    o.opt("skip_transparent", &mut v.skip_transparent, &d.skip_transparent);
    o.opt("luma", &mut v.luma, &d.luma);
}

/// [`histogram`](crate::imaging::adjust::histogram)'s options as text: `bins` (4096), `range` (`[0, 1]`),
/// `skip_transparent`, `luma` (false); threads and the cancel flag are the caller's.
pub(crate) fn histogram_from_text(text: &str) -> Result<HistogramOptions, DataError> {
    read_obj(text, HistogramOptions::default(), histogram_fields)
}

pub(crate) fn histogram_to_text(v: &HistogramOptions) -> Result<String, DataError> {
    write_obj(v, histogram_fields)
}

/// The detect_edges step's keys (`operator`, `scale`, `direction`, `edge`, `light`, `dither`).
pub(crate) fn edges_from_text(text: &str) -> Result<EdgeDetect, DataError> {
    read_obj(text, EdgeDetect::default(), super::steps::detect_edges)
}

pub(crate) fn edges_to_text(v: &EdgeDetect) -> Result<String, DataError> {
    write_obj(v, super::steps::detect_edges)
}

/// The auto_levels step's keys (`clip`, `light`, `dither`).
pub(crate) fn auto_levels_from_text(text: &str) -> Result<AutoLevels, DataError> {
    read_obj(text, AutoLevels::default(), super::steps::auto_levels)
}

pub(crate) fn auto_levels_to_text(v: &AutoLevels) -> Result<String, DataError> {
    write_obj(v, super::steps::auto_levels)
}

/// The quantize step's keys (`colors`, `refine`, `reserve`, `dither`).
pub(crate) fn quantize_from_text(text: &str) -> Result<QuantizeOptions, DataError> {
    read_obj(text, QuantizeOptions::default(), super::steps::quantize_step)
}

pub(crate) fn quantize_to_text(v: &QuantizeOptions) -> Result<String, DataError> {
    write_obj(v, super::steps::quantize_step)
}

// ---- run and apply options, inputs and outputs (5d) ----

text_names!(DryRun, "dry run", { DryRun::Off => "off", DryRun::Plan => "plan", DryRun::Process => "process" });

fn run_fields(o: &mut Obj<'_, '_, '_>, v: &mut RunOptions) {
    let d = RunOptions::default();
    o.opt("in_flight", &mut v.in_flight, &d.in_flight);
    o.opt("max_in_flight_bytes", &mut v.max_in_flight_bytes, &d.max_in_flight_bytes);
    o.opt("stop_on_error", &mut v.stop_on_error, &d.stop_on_error);
    o.opt("dry_run", &mut v.dry_run, &d.dry_run);
}

impl RunOptions {
    /// Reads run options from JSON text: `in_flight` (0), `max_in_flight_bytes` (2 GiB), `stop_on_error` (false)
    /// and `dry_run` (`"off"`, `"plan"` or `"process"`). The threads, cancel flag, progress counters and item
    /// callback are not part of the text (the caller sets them; from C and Python, the control handle).
    ///
    /// ```
    /// use brightkiln::imaging::batch::{DryRun, RunOptions};
    /// let o = RunOptions::from_text(r#"{"in_flight": 2, "dry_run": "plan"}"#).unwrap();
    /// assert_eq!((o.in_flight, o.dry_run, o.stop_on_error), (2, DryRun::Plan, false));
    /// assert_eq!(o.to_text().unwrap(), r#"{"in_flight": 2, "dry_run": "plan"}"#);
    /// assert!(RunOptions::from_text(r#"{"threads": 4}"#).is_err());
    /// ```
    pub fn from_text(text: &str) -> Result<RunOptions, DataError> {
        read_obj(text, RunOptions::default(), run_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, run_fields)
    }
}

fn apply_fields(o: &mut Obj<'_, '_, '_>, v: &mut ApplyOptions) {
    o.opt("limits", &mut v.limits, &Limits::default());
    o.some("compose", &mut v.compose);
}

impl ApplyOptions {
    /// Reads apply options from JSON text: `limits` (the keys of a batch document's `open.limits`) and `compose`
    /// (canvas options for animations, as [`ComposeOptions::from_text`]; none: RGBA8, or RGBA16 when a frame is
    /// deeper). The threads and cancel flag are not part of the text.
    ///
    /// ```
    /// use brightkiln::imaging::batch::ApplyOptions;
    /// let o = ApplyOptions::from_text(r#"{"limits": {"max_animation_bytes": 1000}}"#).unwrap();
    /// assert_eq!(o.limits.max_animation_bytes, 1000);
    /// assert_eq!(o.to_text().unwrap(), r#"{"limits": {"max_animation_bytes": 1000}}"#);
    /// ```
    pub fn from_text(text: &str) -> Result<ApplyOptions, DataError> {
        read_obj(text, ApplyOptions::default(), apply_fields)
    }

    /// The options as one line of JSON, values equal to their defaults left out.
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, apply_fields)
    }
}

/// Reads text with relative paths joined to `base`, files never read.
fn read_based<T>(
    text: &str,
    base: &Path,
    f: impl FnOnce(&mut Ctx<'_>, data::Node<'_>) -> Option<T>,
) -> Result<T, DataError> {
    let doc = Document::read_json(text.as_bytes(), &ReadOptions::default())?;
    let root = doc.node(doc.root()).ok_or_else(|| DataError::new(data::Pos::default(), "the text holds no value"))?;
    let env = ReadEnv {
        base: base.to_path_buf(),
        files: &no_files,
        open: OpenOptions::default(),
        sources: Sources::default(),
    };
    let mut c = Ctx::new(Dir::Read(env));
    let out = f(&mut c, root);
    match (c.err, out) {
        (Some(e), _) => Err(e),
        (None, Some(v)) => Ok(v),
        (None, None) => Err(DataError::new(data::Pos::default(), "the text could not be read")),
    }
}

/// One input as a batch document's `inputs` holds it (`{"file": ...}`, `{"files": [...]}`, `{"folder": {...}}`).
pub(crate) fn input_from_text(text: &str, base: &Path) -> Result<Input, DataError> {
    read_based(text, base, Input::get)
}

/// An output as a batch document's `output` holds it (`"memory"` or `{"folder": {...}}`).
pub(crate) fn output_from_text(text: &str, base: &Path) -> Result<Output, DataError> {
    read_based(text, base, Output::get)
}
