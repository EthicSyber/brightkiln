//! The RIFF container of WebP files: the file header and the chunks, each with its offset in the file.

use crate::imaging::tiff::soft;
use crate::imaging::{ImagingError, Limits};

/// One chunk: its FourCC, where its header starts in the file, and its payload (cut at the end of the file or
/// of the RIFF data when the chunk runs past it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Chunk<'a> {
    /// The chunk's FourCC.
    pub(crate) id: [u8; 4],
    /// The byte where the chunk's header starts.
    pub(crate) at: u64,
    /// The payload (without the padding byte).
    pub(crate) data: &'a [u8],
    /// Whether the chunk's size runs past the end of the data, so `data` is cut short.
    pub(crate) cut: bool,
}

impl Chunk<'_> {
    /// The byte where the payload starts.
    pub(crate) fn data_at(&self) -> u64 {
        self.at + 8
    }

    /// The chunk's name for messages ("VP8 ", "VP8L", ... with the trailing space trimmed).
    pub(crate) fn name(&self) -> String {
        name(self.id)
    }
}

/// A FourCC as text for messages (non-printable bytes escaped, trailing spaces trimmed).
pub(crate) fn name(id: [u8; 4]) -> String {
    let s: String = id.iter().flat_map(|&b| std::ascii::escape_default(b)).map(char::from).collect();
    s.trim_end().to_string()
}

/// A parsed RIFF file: its chunks and the bytes after the RIFF data.
pub(crate) struct Riff<'a> {
    /// The top-level chunks in file order.
    pub(crate) chunks: Vec<Chunk<'a>>,
    /// Bytes after the RIFF data (and its padding byte).
    pub(crate) trailing: u64,
}

/// The length of the RIFF header ("RIFF", the size, "WEBP").
const HEADER: usize = 12;

/// Reads the RIFF header and the top-level chunks.
pub(crate) fn parse<'a>(
    bytes: &'a [u8],
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<Riff<'a>, ImagingError> {
    if bytes.len() < HEADER || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        if bytes.len() < HEADER && b"RIFF".starts_with(&bytes[..bytes.len().min(4)]) {
            return Err(ImagingError::format("WebP header ends early").at(bytes.len() as u64));
        }
        return Err(ImagingError::format("not a WebP file").at(0));
    }
    let size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as u64;
    if size < 12 {
        return Err(ImagingError::format(format!("RIFF size {size} is too small for a WebP file")).at(4));
    }
    let mut end = 8 + size;
    let mut trailing = 0;
    if end > bytes.len() as u64 {
        soft(strict, warnings, ImagingError::format("RIFF size runs past the end of the file").at(4))?;
        end = bytes.len() as u64;
    } else {
        // a padding byte after odd-sized RIFF data is not trailing data
        let pad = (size & 1 == 1 && end < bytes.len() as u64) as u64;
        trailing = bytes.len() as u64 - end - pad;
    }
    let chunks = chunks(&bytes[HEADER..end as usize], HEADER as u64, limits, strict, warnings)?;
    if chunks.is_empty() {
        return Err(ImagingError::format("WebP file has no chunks").at(HEADER as u64));
    }
    Ok(Riff { chunks, trailing })
}

/// Splits `data` (which starts at byte `base` of the file) into chunks. A chunk running past the end of `data` is
/// the last one, marked as cut; a few bytes too short for a chunk header at the end are a warning.
pub(crate) fn chunks<'a>(
    data: &'a [u8],
    base: u64,
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<Vec<Chunk<'a>>, ImagingError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let at = base + pos as u64;
        if data.len() - pos < 8 {
            soft(strict, warnings, ImagingError::format("WebP data ends inside a chunk header").at(at))?;
            break;
        }
        let id = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as u64;
        if size > limits.max_chunk as u64 {
            return Err(ImagingError::limit(format!("WebP chunk {} is larger than the limits allow", name(id))).at(at));
        }
        let start = pos + 8;
        let left = (data.len() - start) as u64;
        if size > left {
            out.push(Chunk { id, at, data: &data[start..], cut: true });
            break;
        }
        let stop = start + size as usize;
        out.push(Chunk { id, at, data: &data[start..stop], cut: false });
        pos = stop + (size as usize & 1);
    }
    Ok(out)
}
