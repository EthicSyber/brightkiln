//! The formats a document is saved in, each with its options: what a save dialog offers and gives back (0.34).

use super::{Document, ExportOptions, OraOptions, PsdOptions, SaveOptions};
use crate::imaging::{EncodeOptions, Format, ImagingError};
use std::path::Path;

/// A format to save a document in, with its options: brightkiln's own `.bkimage` (every layer kept), OpenRaster
/// and PSD (layers, with what they cannot hold baked or warned of), or a flattened image in any codec's format.
///
/// ```
/// use brightkiln::imaging::doc::{Document, SaveFormat};
/// use brightkiln::imaging::Depth;
///
/// let all = SaveFormat::all();
/// assert_eq!(all[0].name(), "brightkiln image");
/// let jpeg = SaveFormat::for_extension(&all, "JPEG").unwrap();
/// assert_eq!((jpeg.name(), jpeg.extension()), ("JPEG", "jpg"));
/// assert!(SaveFormat::for_extension(&all, "heic").is_none());
///
/// let path = std::env::temp_dir().join(format!("bk_save_format_doc_{}.ora", std::process::id()));
/// let doc = Document::new(8, 8, Depth::U8).unwrap();
/// let warnings = SaveFormat::for_extension(&all, "ora").unwrap().write(&doc, &path).unwrap();
/// assert!(warnings.is_empty());
/// std::fs::remove_file(&path).unwrap();
/// ```
#[non_exhaustive]
#[derive(Clone, Debug)]
// the option sets kept inline, as the save functions take them
#[allow(clippy::large_enum_variant)]
pub enum SaveFormat {
    /// brightkiln's own file ([`Document::save`]).
    BkImage(SaveOptions),
    /// OpenRaster ([`Document::save_ora`]).
    OpenRaster(OraOptions),
    /// PSD ([`Document::save_psd`]).
    Psd(PsdOptions),
    /// The flattened document as an image ([`Document::export_to`]); the encoder's options pick the format.
    Image(ExportOptions),
}

/// The extensions of each image format a document can be exported to, the usual one first.
fn image_extensions(f: Format) -> &'static [&'static str] {
    match f {
        Format::Pnm => &["pnm", "ppm", "pgm", "pam"],
        Format::Png => &["png"],
        Format::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
        Format::Bmp => &["bmp", "dib"],
        Format::Tiff => &["tif", "tiff"],
        Format::Qoi => &["qoi"],
        Format::WebP => &["webp"],
        Format::Gif => &["gif"],
        _ => &[],
    }
}

impl SaveFormat {
    /// Every format with its default options: `.bkimage`, OpenRaster, PSD, then PNG, JPEG, WebP, TIFF, GIF, BMP,
    /// QOI and PNM.
    pub fn all() -> Vec<SaveFormat> {
        let mut v = vec![
            SaveFormat::BkImage(Default::default()),
            SaveFormat::OpenRaster(Default::default()),
            SaveFormat::Psd(Default::default()),
        ];
        for f in
            [Format::Png, Format::Jpeg, Format::WebP, Format::Tiff, Format::Gif, Format::Bmp, Format::Qoi, Format::Pnm]
        {
            if let Ok(encode) = EncodeOptions::for_format(f) {
                v.push(SaveFormat::Image(ExportOptions { encode, ..Default::default() }));
            }
        }
        v
    }

    /// The format's name (`brightkiln image`, `OpenRaster`, `PSD`, or the codec's: `PNG`, `JPEG`, ...).
    pub fn name(&self) -> &'static str {
        match self {
            SaveFormat::BkImage(_) => "brightkiln image",
            SaveFormat::OpenRaster(_) => "OpenRaster",
            SaveFormat::Psd(_) => "PSD",
            SaveFormat::Image(o) if matches!(o.encode, EncodeOptions::Pfm) => "PFM",
            SaveFormat::Image(o) => o.encode.format().name(),
        }
    }

    /// The format's usual extension (lowercase, without the dot).
    pub fn extension(&self) -> &'static str {
        self.extensions()[0]
    }

    /// Every extension the format is known by, the usual one first.
    pub fn extensions(&self) -> &'static [&'static str] {
        match self {
            SaveFormat::BkImage(_) => &["bkimage"],
            SaveFormat::OpenRaster(_) => &["ora"],
            SaveFormat::Psd(_) => &["psd"],
            SaveFormat::Image(o) if matches!(o.encode, EncodeOptions::Pfm) => &["pfm"],
            SaveFormat::Image(o) => match image_extensions(o.encode.format()) {
                [] => &["img"],
                e => e,
            },
        }
    }

    /// Whether a name's extension (any case) is one of this format's.
    pub fn has_extension(&self, ext: &str) -> bool {
        let ext = ext.to_ascii_lowercase();
        self.extensions().contains(&ext.as_str())
    }

    /// The first of `formats` with this extension (any case), if any.
    pub fn for_extension<'a>(formats: &'a [SaveFormat], ext: &str) -> Option<&'a SaveFormat> {
        formats.iter().find(|f| f.has_extension(ext))
    }

    /// The format a path's extension names (any case), with its default options; an error of kind `Invalid` when no
    /// format has it.
    ///
    /// ```
    /// use brightkiln::imaging::doc::SaveFormat;
    /// assert_eq!(SaveFormat::for_path("scenes/cat.ORA").unwrap().name(), "OpenRaster");
    /// assert_eq!(SaveFormat::for_path("cat.jpg").unwrap().name(), "JPEG");
    /// assert!(SaveFormat::for_path("cat").is_err());
    /// ```
    pub fn for_path(path: impl AsRef<Path>) -> Result<SaveFormat, ImagingError> {
        let path = path.as_ref();
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        Ok(match ext.as_str() {
            "bkimage" => SaveFormat::BkImage(Default::default()),
            "ora" => SaveFormat::OpenRaster(Default::default()),
            "psd" => SaveFormat::Psd(Default::default()),
            _ => SaveFormat::Image(ExportOptions { encode: EncodeOptions::for_path(path)?, ..Default::default() }),
        })
    }

    /// Whether two are the same format, whatever their options.
    pub fn same_format(&self, other: &SaveFormat) -> bool {
        self.name() == other.name()
    }

    /// Whether the format keeps layers (`.bkimage`, OpenRaster and PSD; an image is flattened).
    pub fn keeps_layers(&self) -> bool {
        !matches!(self, SaveFormat::Image(_))
    }

    /// Writes `doc` to `path` in this format, beside its final name and then renamed onto it. Gives the warnings
    /// (OpenRaster's and PSD's: what they could not hold; none for the others).
    pub fn write(&self, doc: &Document, path: impl AsRef<Path>) -> Result<Vec<ImagingError>, ImagingError> {
        let path = path.as_ref();
        match self {
            SaveFormat::BkImage(o) => doc.save(path, o).map(|_| Vec::new()),
            SaveFormat::OpenRaster(o) => doc.save_ora(path, o),
            SaveFormat::Psd(o) => doc.save_psd(path, o),
            SaveFormat::Image(o) => doc.export_to(path, o).map(|_| Vec::new()),
        }
    }
}
