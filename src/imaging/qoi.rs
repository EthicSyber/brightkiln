//! QOI files: 8-bit RGB or RGBA, lossless.
//!
//! [`decode`] reads every QOI file. Its colour-space byte gives the raster's [`ColorSpace`]: 0 is sRGB, 1 is
//! linear (the 8-bit values are kept as they are in both cases). [`encode`] writes RGB or RGBA: 8-bit RGB and RGBA
//! rasters are written exactly (an 8-bit linear raster is written with the linear flag); other formats are
//! converted first, to RGBA when they have alpha (or are indexed with a non-opaque palette) and to RGB otherwise,
//! with 16-bit and float values turned into 8-bit sRGB.
//!
//! ```
//! use brightkiln::imaging::{qoi, PixelFormat, Raster};
//!
//! let mut img = Raster::new(5, 4, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.4, 0.6, 1.0]);
//! img.set_pixel(1, 2, [1.0, 0.0, 0.0, 0.5]);
//! let bytes = qoi::encode(&img).unwrap();
//! assert!(bytes.starts_with(b"qoif"));
//! let back = qoi::decode(&bytes, &qoi::DecodeOptions::default()).unwrap();
//! assert_eq!(back.raster, img);
//! assert_eq!(back.header.channels, 4);
//! ```

use super::{ColorSpace, ConvertOptions, Depth, ImageMeta, ImagingError, Limits, Mode, PixelFormat, Raster, TILE};

const MAGIC: &[u8; 4] = b"qoif";
const HEADER: usize = 14;
const END: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];
const OP_RGB: u8 = 0xFE;
const OP_RGBA: u8 = 0xFF;

/// A QOI file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QoiHeader {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// 3 (RGB) or 4 (RGBA).
    pub channels: u8,
    /// The colour-space byte: 0 sRGB (with linear alpha), 1 all channels linear.
    pub colorspace: u8,
}

/// Options for reading QOI files.
///
/// ```
/// use brightkiln::imaging::qoi::DecodeOptions;
/// let o = DecodeOptions::default();
/// assert!(!o.strict && !o.allow_partial);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DecodeOptions {
    /// Size limits for untrusted files.
    pub limits: Limits,
    /// Treat damage after the pixels (a missing or wrong end marker, data after it) as errors instead of warnings
    /// (default false).
    pub strict: bool,
    /// Return an image whose data ends early with the missing pixels zero, plus a warning, instead of an error
    /// (default false).
    pub allow_partial: bool,
}

/// A decoded QOI file.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels: 8-bit RGB or RGBA.
    pub raster: Raster,
    /// The metadata (QOI files hold none, so this is always empty).
    pub meta: ImageMeta,
    /// The file's header.
    pub header: QoiHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the end marker, ignored.
    pub trailing_bytes: u64,
}

/// Reads a QOI file's header.
///
/// ```
/// use brightkiln::imaging::qoi;
/// let e = qoi::probe(b"qoif\0\0").unwrap_err();
/// assert_eq!(e.to_string(), "QOI header ends early at byte 6");
/// ```
pub fn probe(bytes: &[u8]) -> Result<QoiHeader, ImagingError> {
    if !bytes.starts_with(MAGIC) {
        return Err(ImagingError::format("not a QOI file").at(0));
    }
    if bytes.len() < HEADER {
        return Err(ImagingError::format("QOI header ends early").at(bytes.len() as u64));
    }
    let be = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let h = QoiHeader { width: be(4), height: be(8), channels: bytes[12], colorspace: bytes[13] };
    if h.width == 0 || h.height == 0 {
        return Err(ImagingError::format("QOI image has no pixels").at(4));
    }
    if h.channels != 3 && h.channels != 4 {
        return Err(ImagingError::format(format!("QOI channel count {} is not 3 or 4", h.channels)).at(12));
    }
    if h.colorspace > 1 {
        return Err(ImagingError::format(format!("QOI colour space {} is not 0 or 1", h.colorspace)).at(13));
    }
    Ok(h)
}

/// The format's colour hash (the reference for [`hash_fast`]).
#[cfg(test)]
fn hash(p: [u8; 4]) -> usize {
    (p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11) % 64
}

/// The format's colour hash, `(r * 3 + g * 5 + b * 7 + a * 11) % 64`, of a pixel held as a little-endian `u32`,
/// with one multiply: red and blue go to the even 16-bit lanes and green and alpha to the odd ones, so the four
/// products land in the top byte (the other products stay below it or fall off the top).
#[inline(always)]
fn hash32(v: u32) -> usize {
    let v = v as u64;
    // red at bit 0, blue at 16, green at 32, alpha at 48
    let x = (v & 0x00FF_00FF) | ((v & 0xFF00_FF00) << 24);
    const M: u64 = (3 << 56) | (7 << 40) | (5 << 24) | (11 << 8);
    (x.wrapping_mul(M) >> 56) as usize & 63
}

#[inline(always)]
fn hash_fast(p: [u8; 4]) -> usize {
    hash32(u32::from_le_bytes(p))
}

/// Adds the bytes of `a` and `b` each on its own (wrapping), as four lanes of one `u32`.
#[inline(always)]
fn add_bytes(a: u32, b: u32) -> u32 {
    ((a & 0x7F7F_7F7F) + (b & 0x7F7F_7F7F)) ^ ((a ^ b) & 0x8080_8080)
}

/// The colour change of each `QOI_OP_DIFF` op (by its low six bits), as bytes to add.
static DIFF: [u32; 64] = diff_table();

const fn diff_table() -> [u32; 64] {
    let mut t = [0u32; 64];
    let mut b = 0;
    while b < 64 {
        let dr = ((b >> 4) & 3) as u8;
        let dg = ((b >> 2) & 3) as u8;
        let db = (b & 3) as u8;
        t[b] = u32::from_le_bytes([dr.wrapping_sub(2), dg.wrapping_sub(2), db.wrapping_sub(2), 0]);
        b += 1;
    }
    t
}

/// Reads a whole QOI file.
///
/// ```
/// use brightkiln::imaging::{qoi, ErrorKind, PixelFormat, Raster};
///
/// let img = Raster::from_bytes(2, 1, PixelFormat::RGB8, &[1, 2, 3, 4, 5, 6]).unwrap();
/// let mut file = qoi::encode(&img).unwrap();
/// file.truncate(file.len() - 10); // cut into the pixels
/// let e = qoi::decode(&file, &qoi::DecodeOptions::default()).unwrap_err();
/// assert_eq!(e.kind, ErrorKind::Format);
/// assert_eq!(e.offset, Some(file.len() as u64));
/// ```
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let header = probe(bytes)?;
    opts.limits.check(header.width as u64, header.height as u64)?;
    let alpha = header.channels == 4;
    let space = if header.colorspace == 1 { ColorSpace::Linear } else { ColorSpace::Srgb };
    let fmt = PixelFormat { mode: if alpha { Mode::Rgba } else { Mode::Rgb }, depth: Depth::U8, space };
    let shell = Raster::shell(header.width, header.height, fmt)?;
    let mut warnings = Vec::new();
    let (raster, done) = pixels(bytes, header, shell);
    let (i, run) = match done {
        Ok(v) => v,
        Err(at) => {
            let e = ImagingError::format("QOI pixel data ends early").at(at as u64);
            if !opts.allow_partial {
                return Err(e);
            }
            warnings.push(e);
            return Ok(Decoded { raster, meta: ImageMeta::default(), header, warnings, trailing_bytes: 0 });
        }
    };
    if run > 0 {
        soft(opts, &mut warnings, "QOI run goes past the last pixel", i as u64)?;
    }
    let trailing;
    if bytes.len() >= i + END.len() && bytes[i..i + END.len()] == END {
        trailing = (bytes.len() - i - END.len()) as u64;
        if trailing > 0 {
            soft(opts, &mut warnings, "data after the QOI end marker", (i + END.len()) as u64)?;
        }
    } else {
        soft(opts, &mut warnings, "QOI end marker is missing", i as u64)?;
        trailing = (bytes.len() - i) as u64;
    }
    Ok(Decoded { raster, meta: ImageMeta::default(), header, warnings, trailing_bytes: trailing })
}

/// Decodes the pixels into the shell's tiles; with them, the byte after the last op and the run still left, or the byte where
/// the data ran out (the pixels before it are written; the rest stay zero).
fn pixels(bytes: &[u8], header: QoiHeader, shell: Raster) -> (Raster, Result<(usize, u32), usize>) {
    if header.channels == 4 {
        pixels_n::<4>(bytes, header, shell)
    } else {
        pixels_n::<3>(bytes, header, shell)
    }
}

/// The decoder's state between bands of rows (pixels as little-endian `u32`s: red in the low byte).
struct State {
    index: [u32; 64],
    px: u32,
    run: u32,
    i: usize,
}

impl State {
    /// Decodes `out.len() / CH` pixels into `out`; on running out of data, the byte where it did (the pixels from
    /// there on are zero).
    #[inline(always)]
    fn fill<const CH: usize>(&mut self, bytes: &[u8], out: &mut [u8]) -> Result<(), usize> {
        let n = bytes.len();
        let (mut px, mut run, mut i) = (self.px, self.run, self.i);
        let mut index = self.index;
        let mut result = Ok(());
        let (pxs, _) = out.as_chunks_mut::<CH>();
        let total = pxs.len();
        let mut k = 0;
        while k < total {
            if run > 0 {
                // a run: one span of the same pixel
                let m = (run as usize).min(total - k);
                let b = px.to_le_bytes();
                let v: [u8; CH] = std::array::from_fn(|c| b[c]);
                pxs[k..k + m].fill(v);
                k += m;
                run -= m as u32;
                continue;
            }
            // the op and the bytes after it as one little-endian word: one bounds check while eight bytes are
            // left; near the end, zeros past the data and the op's length checked
            let w: u64 = match bytes.get(i..i + 8) {
                Some(w) => u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]),
                None => {
                    let mut w = [0u8; 8];
                    let rest = bytes.get(i..).unwrap_or(&[]);
                    w[..rest.len()].copy_from_slice(rest);
                    let need = match w[0] {
                        OP_RGB => 4,
                        OP_RGBA => 5,
                        b if b >> 6 == 2 => 2,
                        _ => 1,
                    };
                    if i + need > n {
                        result = Err(n);
                        break;
                    }
                    u64::from_le_bytes(w)
                }
            };
            let b = w as u8;
            match b >> 6 {
                0 => {
                    px = index[b as usize];
                    i += 1;
                }
                1 => {
                    px = add_bytes(px, DIFF[(b & 63) as usize]);
                    i += 1;
                }
                2 => {
                    let dg = (b & 63).wrapping_sub(32);
                    let b2 = (w >> 8) as u8;
                    let dr = dg.wrapping_sub(8).wrapping_add(b2 >> 4);
                    let db = dg.wrapping_sub(8).wrapping_add(b2 & 15);
                    px = add_bytes(px, u32::from_le_bytes([dr, dg, db, 0]));
                    i += 2;
                }
                _ if b == OP_RGBA => {
                    px = (w >> 8) as u32;
                    i += 5;
                }
                _ if b == OP_RGB => {
                    px = (px & 0xFF00_0000) | ((w >> 8) as u32 & 0x00FF_FFFF);
                    i += 4;
                }
                _ => {
                    // this pixel and `b & 63` more
                    run = (b & 63) as u32 + 1;
                    index[hash32(px)] = px;
                    i += 1;
                    continue;
                }
            }
            index[hash32(px)] = px;
            let pb = px.to_le_bytes();
            pxs[k] = std::array::from_fn(|c| pb[c]);
            k += 1;
        }
        out[k * CH..].fill(0);
        (self.px, self.run, self.i, self.index) = (px, run, i, index);
        result
    }
}

fn pixels_n<const CH: usize>(bytes: &[u8], header: QoiHeader, shell: Raster) -> (Raster, Result<(usize, u32), usize>) {
    let (w, h) = (header.width as usize, header.height as usize);
    let tile = TILE as usize;
    let tiles_x = w.div_ceil(tile);
    let mut st = State { index: [0; 64], px: 0xFF00_0000, run: 0, i: HEADER };
    let mut tiles = Vec::with_capacity(tiles_x * h.div_ceil(tile));
    let mut failed = None;
    for y0 in (0..h).step_by(tile) {
        let bh = tile.min(h - y0);
        // straight into the band's tiles, row by row across them; after damage they stay zero
        let mut band: Vec<Vec<u8>> = (0..tiles_x).map(|tx| vec![0u8; tile.min(w - tx * tile) * bh * CH]).collect();
        if failed.is_none() {
            'rows: for r in 0..bh {
                for t in band.iter_mut() {
                    let rb = t.len() / bh;
                    if let Err(at) = st.fill::<CH>(bytes, &mut t[r * rb..(r + 1) * rb]) {
                        failed = Some(at);
                        break 'rows;
                    }
                }
            }
        }
        tiles.extend(band.into_iter().map(std::sync::Arc::new));
    }
    let result = match failed {
        Some(at) => Err(at),
        None => Ok((st.i, st.run)),
    };
    (shell.with_tiles(tiles), result)
}

fn soft(opts: &DecodeOptions, w: &mut Vec<ImagingError>, msg: &str, at: u64) -> Result<(), ImagingError> {
    let e = ImagingError::format(msg).at(at);
    if opts.strict {
        return Err(e);
    }
    w.push(e);
    Ok(())
}

/// Whether a raster is written with alpha.
fn wants_alpha(r: &Raster) -> bool {
    let fmt = r.format();
    match fmt.mode {
        Mode::Indexed => r.palette().iter().any(|p| p[3] != 255),
        m => m.has_alpha(),
    }
}

/// Writes a QOI file (see the [module docs](self) for how formats are written).
///
/// ```
/// use brightkiln::imaging::{qoi, PixelFormat, Raster};
/// let img = Raster::new(3, 3, PixelFormat::GREY16).unwrap();
/// let back = qoi::decode(&qoi::encode(&img).unwrap(), &Default::default()).unwrap();
/// assert_eq!(back.raster.format(), PixelFormat::RGB8);
/// ```
pub fn encode(r: &Raster) -> Result<Vec<u8>, ImagingError> {
    let fmt = r.format();
    let alpha = wants_alpha(r);
    let target =
        if fmt.depth == Depth::U8 && matches!(fmt.mode, Mode::Rgb | Mode::Rgba) && fmt.mode.has_alpha() == alpha {
            fmt
        } else {
            PixelFormat::new(if alpha { Mode::Rgba } else { Mode::Rgb }, Depth::U8)
        };
    let src = if target == fmt { r.clone() } else { r.convert(target, &ConvertOptions::default())? };
    let (w, h) = (src.width(), src.height());
    let ch: usize = if alpha { 4 } else { 3 };
    let mut out = Vec::with_capacity(HEADER + (w as usize * h as usize * (ch + 1)) / 2 + END.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&w.to_be_bytes());
    out.extend_from_slice(&h.to_be_bytes());
    out.push(ch as u8);
    out.push(u8::from(target.space == ColorSpace::Linear));
    let mut index = [[0u8; 4]; 64];
    let mut prev = [0u8, 0, 0, 255];
    let mut run = 0u8;
    let mut row = vec![0u8; w as usize * ch];
    for y in 0..h {
        src.raw_row(0, y, &mut row);
        for p in row.chunks(ch) {
            let px = [p[0], p[1], p[2], if alpha { p[3] } else { 255 }];
            if px == prev {
                run += 1;
                if run == 62 {
                    out.push(0xC0 | (run - 1));
                    run = 0;
                }
                continue;
            }
            if run > 0 {
                out.push(0xC0 | (run - 1));
                run = 0;
            }
            let hpos = hash_fast(px);
            if index[hpos] == px {
                out.push(hpos as u8);
            } else {
                index[hpos] = px;
                if px[3] == prev[3] {
                    let dr = px[0].wrapping_sub(prev[0]) as i8;
                    let dg = px[1].wrapping_sub(prev[1]) as i8;
                    let db = px[2].wrapping_sub(prev[2]) as i8;
                    let (dr_dg, db_dg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
                    if (-2..=1).contains(&dr) && (-2..=1).contains(&dg) && (-2..=1).contains(&db) {
                        out.push(0x40 | (((dr + 2) as u8) << 4) | (((dg + 2) as u8) << 2) | (db + 2) as u8);
                    } else if (-32..=31).contains(&dg) && (-8..=7).contains(&dr_dg) && (-8..=7).contains(&db_dg) {
                        out.push(0x80 | (dg + 32) as u8);
                        out.push((((dr_dg + 8) as u8) << 4) | (db_dg + 8) as u8);
                    } else {
                        out.extend_from_slice(&[OP_RGB, px[0], px[1], px[2]]);
                    }
                } else {
                    out.extend_from_slice(&[OP_RGBA, px[0], px[1], px[2], px[3]]);
                }
            }
            prev = px;
        }
    }
    if run > 0 {
        out.push(0xC0 | (run - 1));
    }
    out.extend_from_slice(&END);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_lanes_add_on_their_own() {
        let mut s = 9u32;
        for _ in 0..100_000 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            let (a, b) = (s.rotate_left(7), s.wrapping_mul(2654435761));
            let want: Vec<u8> = a.to_le_bytes().iter().zip(b.to_le_bytes()).map(|(x, y)| x.wrapping_add(y)).collect();
            assert_eq!(add_bytes(a, b).to_le_bytes().to_vec(), want);
        }
    }

    #[test]
    fn fast_hash_is_the_hash() {
        let mut s = 1u32;
        for _ in 0..200_000 {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            let p = s.to_le_bytes();
            assert_eq!(hash_fast(p), hash(p), "{p:?}");
        }
        for p in [[0u8; 4], [255; 4], [255, 0, 255, 0], [0, 255, 0, 255], [255, 255, 255, 0]] {
            assert_eq!(hash_fast(p), hash(p));
        }
    }
}
