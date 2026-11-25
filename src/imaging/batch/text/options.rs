//! Option sets on their own in the text form, for the C and Python APIs: [`OpenOptions`], [`EncodeOptions`] and
//! [`ConvertOptions`] read from and written as one JSON object, with the same keys, ranges and messages as inside
//! a batch or pipeline document.

use super::io::{text_names, Ctx, Dir, Obj, ReadEnv, Text, WriteEnv};
use super::{inline, Sources};
use crate::data::{self, DataError, Document, ReadOptions, Value};
use crate::imaging::{ComposeBackground, ComposeOptions, ConvertOptions, EncodeOptions, OpenOptions, OverMath};
use std::path::{Path, PathBuf};

/// Option text names no files: a visitor asking for one gets this error.
fn no_files(p: &Path) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("option text cannot name files ({})", p.display()),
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
fn read_obj<T>(text: &str, v: T, visit: fn(&mut Obj<'_, '_, '_>, &mut T)) -> Result<T, DataError> {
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
