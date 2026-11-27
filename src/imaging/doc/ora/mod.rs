//! OpenRaster (`.ora`, spec 0.0.6): layered documents in a zip archive, read and written on
//! [`compress::zip`](crate::compress::zip).
//!
//! Writing maps what OpenRaster holds (offsets, opacity, visibility, names, the edit lock, isolated and
//! pass-through stacks, the `svg:` blend modes that match, the density) and bakes the rest into pixels with a
//! warning, keeping the look ([`bake`]); `write` lays out the archive. `read` reads one back.

pub(crate) mod bake;
mod read;
mod write;

use super::{Document, LoadOptions, Loaded};
use crate::compress::{self, CompressError};
use crate::imaging::file::write_file;
use crate::imaging::{ErrorKind, ImagingError};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The `mimetype` entry's text.
pub(crate) const MIMETYPE: &[u8] = b"image/openraster";

/// How [`Document::to_ora`] and [`Document::save_ora`] write an OpenRaster file. The bytes do not depend on the
/// thread count.
#[derive(Clone, Debug)]
pub struct OraOptions {
    /// The DEFLATE level, 0 (stored) to 9 (smallest; default 6), for the PNG files and `stack.xml`.
    pub level: u8,
    /// Threads (0, the default: one per core).
    pub threads: usize,
    /// Checked between layers and while drawing: once set, writing stops with
    /// [`ErrorKind::Cancelled`](crate::imaging::ErrorKind).
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for OraOptions {
    fn default() -> Self {
        OraOptions { level: 6, threads: 0, cancel: None }
    }
}

/// An OpenRaster file made by [`Document::to_ora`].
#[derive(Clone, Debug)]
pub struct OraFile {
    /// The file's bytes.
    pub data: Vec<u8>,
    /// What OpenRaster could not hold and how it was kept: baked into pixels (the look kept), or left out where
    /// that changes nothing drawn (hidden adjustment layers, disabled masks), one warning each.
    pub warnings: Vec<ImagingError>,
}

impl Document {
    /// The document as an OpenRaster file (spec 0.0.6): `mimetype` stored first, `stack.xml`, each layer as a
    /// PNG in `data/` at the document's depth, `mergedimage.png` (the flattened document, with the metadata)
    /// and a thumbnail of at most 256 pixels (`Thumbnails/thumbnail.png`).
    ///
    /// OpenRaster holds pixel layers with their offsets, opacity, visibility, names and edit lock, groups
    /// (isolated, or passing through at opacity 1 without a mask), the blend modes with an `svg:` operation, and
    /// the density. What it cannot hold is baked into pixels with a warning, so the file draws as the document
    /// does: a mask is multiplied into its layer's alpha (a masked group drawn into one layer first); a clipped
    /// run is drawn into one layer; an adjustment layer, a pass-through group with a mask or an opacity below 1,
    /// and a layer whose blend mode OpenRaster lacks (exclusion, subtract, divide) are drawn together with
    /// everything below them in their isolated stack into one layer. Add is written as `svg:plus` where that is
    /// exact (the layer at opacity 1 and fully opaque, and what is below it fully opaque under it), else baked.
    /// Hidden layers caught in a baking are kept, hidden, above the baked layer; hidden adjustment layers and
    /// disabled masks are left out. See `docs/editor.md` ("OpenRaster").
    ///
    /// ```
    /// use brightkiln::imaging::doc::{self, DocFormat, Document, Layer};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(8, 8, Depth::U8).unwrap();
    /// let mut px = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
    /// px.fill([1.0, 0.5, 0.0, 1.0]);
    /// d.push(Layer::pixels_at("square", px, 2, 2)).unwrap();
    /// let ora = d.to_ora(&Default::default()).unwrap();
    /// assert!(ora.warnings.is_empty() && ora.data.starts_with(b"PK\x03\x04"));
    ///
    /// let back = doc::load(&ora.data, &Default::default()).unwrap();
    /// assert_eq!((back.format, back.document.layers()[0].name.as_str()), (DocFormat::OpenRaster, "square"));
    /// ```
    pub fn to_ora(&self, o: &OraOptions) -> Result<OraFile, ImagingError> {
        if o.level > 9 {
            return Err(ImagingError::invalid("the DEFLATE level is 0 to 9"));
        }
        write::write(self, o)
    }

    /// Writes the document to disk as an OpenRaster file ([`Document::to_ora`]), written beside its final name
    /// and then renamed onto it. Gives the warnings.
    pub fn save_ora(&self, path: impl AsRef<Path>, o: &OraOptions) -> Result<Vec<ImagingError>, ImagingError> {
        let f = self.to_ora(o)?;
        write_file(path.as_ref(), &f.data)?;
        Ok(f.warnings)
    }
}

/// Whether `bytes` are an OpenRaster file: a zip archive whose `mimetype` entry says `image/openraster`. The
/// usual layout (the entry first and stored) is found by its bytes; otherwise the archive is opened, and an
/// archive past the limits is that error (it cannot be told apart).
pub(crate) fn detect(bytes: &[u8], o: &LoadOptions) -> Result<bool, ImagingError> {
    if !bytes.starts_with(b"PK\x03\x04") {
        return Ok(false);
    }
    if quick(bytes) {
        return Ok(true);
    }
    match compress::zip::ZipReader::from_bytes(bytes, &o.zip) {
        Ok(mut z) => Ok(match z.index_of("mimetype") {
            Some(i) if z.entries()[i].size <= 64 => z.read(i).is_ok_and(|m| m.trim_ascii() == MIMETYPE),
            _ => false,
        }),
        Err(e) if e.kind == compress::ErrorKind::Limit => Err(zerr(e)),
        Err(_) => Ok(false),
    }
}

/// The spec's layout: the first local header names `mimetype`, stored, holding exactly the type.
fn quick(b: &[u8]) -> bool {
    let u16at = |i: usize| b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let (Some(method), Some(nlen), Some(xlen)) = (u16at(8), u16at(26), u16at(28)) else { return false };
    let at = 30 + nlen as usize + xlen as usize;
    method == 0
        && b.get(30..30 + nlen as usize) == Some(b"mimetype".as_slice())
        && b.get(at..at + MIMETYPE.len()) == Some(MIMETYPE)
}

/// Reads an OpenRaster file (see [`read`]).
pub(crate) fn load(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
    read::read(bytes, o)
}

/// A zip error as an imaging error about the archive.
fn zerr(e: CompressError) -> ImagingError {
    let kind = match e.kind {
        compress::ErrorKind::Limit => ErrorKind::Limit,
        compress::ErrorKind::Io => ErrorKind::Io,
        _ => ErrorKind::Format,
    };
    let mut out = ImagingError::new(kind, format!("the zip archive: {}", e.message));
    if e.offset > 0 {
        out = out.at(e.offset);
    }
    out
}

/// A warning about a layer, by name.
fn about(name: &str, what: &str) -> ImagingError {
    ImagingError::new(ErrorKind::Format, format!("layer \"{name}\": {what}"))
}
