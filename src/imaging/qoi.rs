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

#[inline]
fn hash(p: [u8; 4]) -> usize {
    (p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11) % 64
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

/// The decoder's state between bands of rows.
struct State {
    index: [[u8; 4]; 64],
    px: [u8; 4],
    run: u32,
    i: usize,
}

impl State {
    /// Decodes `out.len() / CH` pixels into `out`; on running out of data, the byte where it did.
    #[inline(always)]
    fn fill<const CH: usize>(&mut self, bytes: &[u8], out: &mut [u8]) -> Result<(), usize> {
        let n = bytes.len();
        let (mut px, mut run, mut i) = (self.px, self.run, self.i);
        let mut index = self.index;
        let mut result = Ok(());
        let (pxs, _) = out.as_chunks_mut::<CH>();
        let mut stop = pxs.len();
        for (k, o) in pxs.iter_mut().enumerate() {
            if run > 0 {
                run -= 1;
            } else {
                let b = if i < n { bytes[i] } else { 0 };
                let need = match b {
                    OP_RGB => 4,
                    OP_RGBA => 5,
                    _ if b >> 6 == 2 => 2,
                    _ => 1,
                };
                if i + need > n {
                    result = Err(n);
                    stop = k;
                    break;
                }
                match b {
                    OP_RGB => px[..3].copy_from_slice(&bytes[i + 1..i + 4]),
                    OP_RGBA => px.copy_from_slice(&bytes[i + 1..i + 5]),
                    _ => match b >> 6 {
                        0 => px = index[(b & 63) as usize],
                        1 => {
                            px[0] = px[0].wrapping_add((b >> 4) & 3).wrapping_sub(2);
                            px[1] = px[1].wrapping_add((b >> 2) & 3).wrapping_sub(2);
                            px[2] = px[2].wrapping_add(b & 3).wrapping_sub(2);
                        }
                        2 => {
                            let dg = (b & 63).wrapping_sub(32);
                            let b2 = bytes[i + 1];
                            px[0] = px[0].wrapping_add(dg.wrapping_sub(8).wrapping_add(b2 >> 4));
                            px[1] = px[1].wrapping_add(dg);
                            px[2] = px[2].wrapping_add(dg.wrapping_sub(8).wrapping_add(b2 & 15));
                        }
                        _ => run = (b & 63) as u32,
                    },
                }
                i += need;
                index[hash(px)] = px;
            }
            o.copy_from_slice(&px[..CH]);
        }
        out[stop * CH..].fill(0);
        (self.px, self.run, self.i, self.index) = (px, run, i, index);
        result
    }
}

fn pixels_n<const CH: usize>(bytes: &[u8], header: QoiHeader, shell: Raster) -> (Raster, Result<(usize, u32), usize>) {
    let (w, h) = (header.width as usize, header.height as usize);
    let tile = TILE as usize;
    let tiles_x = w.div_ceil(tile);
    let mut st = State { index: [[0; 4]; 64], px: [0, 0, 0, 255], run: 0, i: HEADER };
    let mut band = vec![0u8; w * tile.min(h) * CH];
    let mut tiles = Vec::with_capacity(tiles_x * h.div_ceil(tile));
    let mut failed = None;
    for y0 in (0..h).step_by(tile) {
        let bh = tile.min(h - y0);
        let px = &mut band[..w * bh * CH];
        if failed.is_none() {
            if let Err(at) = st.fill::<CH>(bytes, px) {
                failed = Some(at);
            }
        } else {
            px.fill(0);
        }
        for tx in 0..tiles_x {
            let x0 = tx * tile;
            let tw = tile.min(w - x0);
            let mut t = Vec::with_capacity(tw * bh * CH);
            for r in 0..bh {
                let s = (r * w + x0) * CH;
                t.extend_from_slice(&px[s..s + tw * CH]);
            }
            tiles.push(std::sync::Arc::new(t));
        }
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
            let hpos = hash(px);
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
