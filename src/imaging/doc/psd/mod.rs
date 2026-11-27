//! Photoshop files (PSD and PSB) as documents: `read` builds a document from a file's layers (on the structure
//! and channel decoding of [`imaging::psd`](crate::imaging::psd)).

mod read;

use super::{LoadOptions, Loaded, RenderOptions};
use crate::imaging::composite::BlendMode;
use crate::imaging::{ImagingError, OpenOptions, Raster};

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
