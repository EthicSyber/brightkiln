//! Photoshop files (PSD and PSB) as documents: `read` builds a document from a file's layers (on the structure
//! and channel decoding of [`imaging::psd`](crate::imaging::psd)); `write` writes a document as a PSD file, the
//! adjustment layers PSD cannot hold exactly baked into pixels first (`ora::bake`'s [`Baker`] for PSD).

mod read;
mod write;

use super::ora::bake::Baker;
use super::{Document, LoadOptions, Loaded, RenderOptions};
use crate::imaging::composite::BlendMode;
use crate::imaging::file::write_file;
use crate::imaging::{ImagingError, OpenOptions, Raster};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// How a PSD file's layer channels are compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PsdCompression {
    /// Run-length rows (PackBits), as Photoshop writes 8-bit files (the default). A row that would not fit a
    /// run-length row's 2-byte count is written raw.
    #[default]
    Rle,
    /// No compression.
    Raw,
    /// ZIP with each row's differences, as Photoshop writes 16-bit files (smallest; the flattened image stays
    /// run-length, as Photoshop reads it).
    Zip,
}

/// Whether a PSD file is written in RGB or greyscale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PsdGrey {
    /// RGB (the default).
    #[default]
    Rgb,
    /// Greyscale when that changes nothing: every pixel grey (red = green = blue) and every adjustment acting on
    /// grey alike; else RGB.
    Auto,
    /// Greyscale: colour pixels made grey by Rec. 709 luma (with a warning), adjustments with parts per colour
    /// channel baked first.
    Grey,
}

/// How [`Document::to_psd`] and [`Document::save_psd`] write a PSD file. The bytes do not depend on the thread
/// count.
#[derive(Clone, Debug, Default)]
pub struct PsdOptions {
    /// How the layers' channels are compressed (default run-length).
    pub compression: PsdCompression,
    /// RGB, greyscale, or greyscale when exact (default RGB).
    pub grey: PsdGrey,
    /// Threads (0, the default: one per core).
    pub threads: usize,
    /// Checked between layers and while drawing: once set, writing stops with
    /// [`ErrorKind::Cancelled`](crate::imaging::ErrorKind).
    pub cancel: Option<Arc<AtomicBool>>,
}

/// A PSD file made by [`Document::to_psd`].
#[derive(Clone, Debug)]
pub struct PsdFile {
    /// The file's bytes.
    pub data: Vec<u8>,
    /// What PSD could not hold and how it was kept: baked into pixels (the look kept), rounded (opacity), or
    /// left out (metadata PSD has no place for), one warning each.
    pub warnings: Vec<ImagingError>,
}

impl Document {
    /// The document as a PSD file (version 1; see `docs/editor.md`, "PSD"): its layers at the document's depth,
    /// in RGB or greyscale ([`PsdOptions::grey`]), with names, offsets, opacity, visibility, locks, blend modes,
    /// masks, clipping, groups (isolated and pass-through) and the adjustment layers PSD holds exactly (invert,
    /// levels, curves, posterize, threshold, channel mixer, their values on PSD's grid); other adjustment layers
    /// are baked into pixels with what is below them, as OpenRaster bakes. The flattened document is written as
    /// the file's composite, with the ICC profile, resolution, EXIF and XMP as image resources.
    ///
    /// A document wider or taller than 30 000 pixels is refused ([`ErrorKind::Limit`]: PSD's limit; PSB is not
    /// written), as is one whose parts PSD's 4-byte lengths cannot hold.
    ///
    /// [`ErrorKind::Limit`]: crate::imaging::ErrorKind::Limit
    pub fn to_psd(&self, o: &PsdOptions) -> Result<PsdFile, ImagingError> {
        write::write(self, o)
    }

    /// Writes the document to disk as a PSD file ([`Document::to_psd`]), written beside its final name and then
    /// renamed onto it. Gives the warnings.
    pub fn save_psd(&self, path: impl AsRef<Path>, o: &PsdOptions) -> Result<Vec<ImagingError>, ImagingError> {
        let f = self.to_psd(o)?;
        write_file(path.as_ref(), &f.data)?;
        Ok(f.warnings)
    }
}

/// The blend mode keys, both ways ("pass", pass-through, is a group's and not a blend mode).
pub(crate) const BLEND_KEYS: [(BlendMode, &[u8; 4]); 19] = [
    (BlendMode::Normal, b"norm"),
    (BlendMode::Multiply, b"mul "),
    (BlendMode::Screen, b"scrn"),
    (BlendMode::Overlay, b"over"),
    (BlendMode::Darken, b"dark"),
    (BlendMode::Lighten, b"lite"),
    (BlendMode::ColorDodge, b"div "),
    (BlendMode::ColorBurn, b"idiv"),
    (BlendMode::HardLight, b"hLit"),
    (BlendMode::SoftLight, b"sLit"),
    (BlendMode::Difference, b"diff"),
    (BlendMode::Exclusion, b"smud"),
    (BlendMode::Add, b"lddg"),
    (BlendMode::Subtract, b"fsub"),
    (BlendMode::Divide, b"fdiv"),
    (BlendMode::Hue, b"hue "),
    (BlendMode::Saturation, b"sat "),
    (BlendMode::Color, b"colr"),
    (BlendMode::Luminosity, b"lum "),
];

/// Photoshop's blend modes brightkiln does not draw, by key, with their names.
pub(crate) const OTHER_BLEND_KEYS: [(&[u8; 4], &str); 8] = [
    (b"diss", "dissolve"),
    (b"lbrn", "linear burn"),
    (b"dkCl", "darker color"),
    (b"lgCl", "lighter color"),
    (b"vLit", "vivid light"),
    (b"lLit", "linear light"),
    (b"pLit", "pin light"),
    (b"hMix", "hard mix"),
];

/// Reads a PSD or PSB file's layers into a document (see `docs/editor.md`, "PSD").
pub(crate) fn load(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
    read::read(bytes, o)
}

/// A file's layers drawn by brightkiln's rules, for `imaging::decode` of a file saved without its flattened
/// image: the canvas at the file's depth, RGBA, and the warnings of reading the layers.
pub(crate) fn flatten(bytes: &[u8], o: &OpenOptions) -> Result<(Raster, Vec<ImagingError>), ImagingError> {
    let lo = LoadOptions { open: *o, ..Default::default() };
    let l = read::read(bytes, &lo)?;
    let r = l.document.flatten(&RenderOptions { threads: o.threads, ..Default::default() })?;
    Ok((r, l.warnings))
}
