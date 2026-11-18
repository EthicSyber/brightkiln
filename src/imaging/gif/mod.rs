//! GIF files: reading and writing still and animated GIF87a and GIF89a images.
//!
//! [`decode`] reads the first image, [`decode_animated`] every frame as an [`AnimatedRaster`]: frames stay indexed,
//! each with its colour table (the local one, else the global one; a file with neither is read as greys, as other
//! readers do), padded with opaque black when the frame uses indices past the table, and its transparent index
//! as a clear entry. Interlaced frames are put in row order. Each frame's graphic control extension gives its delay (in
//! hundredths of a second), disposal (0 and 1 are [`Dispose::None`], 2 [`Dispose::Background`], 3
//! [`Dispose::Previous`], others none) and transparency; every frame is drawn with [`Blend::Over`]. The
//! `NETSCAPE2.0` (or `ANIMEXTS1.0`) loop count gives [`AnimatedRaster::plays`] (a loop count of `n` plays `n + 1`
//! times; none plays once), the global table's background entry [`AnimatedRaster::background`]. Comments become
//! `Comment` text entries, the `ICCRGBG1` extension the ICC profile, the `XMP DataXMP` extension the
//! `XML:com.adobe.xmp` text entry, and the pixel aspect ratio a [`Density`] without a unit.
//!
//! [`decode`]'s first image is indexed when it covers the logical screen, or when the screen around it can be
//! filled with a clear entry (its transparent index, or one added to a palette shorter than 256 entries);
//! otherwise it is 8-bit RGBA on a transparent screen. Frames that reach past the logical screen are cut to fit
//! (a screen of size 0 takes the first frame's extent).
//!
//! Damage is read as far as the data goes: a frame whose data ends early or is damaged is kept with its missing
//! pixels set to its transparent index (or 0) when [`DecodeOptions::allow_partial`] is set; otherwise it is an
//! error in the first frame and, in later frames, ends the animation there with a warning. A missing trailer,
//! data after it, unknown blocks and colours past a frame's table are warnings ([`DecodeOptions::strict`] makes
//! them errors).
//!
//! [`encode`] and [`encode_animated`] write GIF89a; see [`EncodeOptions`] for how colours, transparency and
//! timing are mapped onto what GIF holds.
//!
//! ```
//! use brightkiln::imaging::{gif, Mode, PixelFormat, Raster};
//!
//! let mut img = Raster::new(3, 2, PixelFormat::new(Mode::Indexed, brightkiln::imaging::Depth::U8)).unwrap();
//! img.set_palette(vec![[0, 0, 0, 255], [255, 0, 0, 255], [0, 0, 0, 0]]).unwrap();
//! img.set_pixel(1, 0, [1.0, 0.0, 0.0, 1.0]);
//! let file = gif::encode(&img, &Default::default(), &gif::EncodeOptions::default()).unwrap();
//! assert!(file.starts_with(b"GIF89a"));
//! let back = gif::decode(&file, &gif::DecodeOptions::default()).unwrap();
//! assert_eq!(back.raster.to_bytes(), img.to_bytes()); // the same indices
//! assert_eq!(&back.raster.palette()[..3], img.palette()); // padded to 4 entries
//! ```

mod encode;

pub use encode::{encode, encode_animated, EncodeOptions, Tables};

use super::lzw::{self, BitRead};
use super::{
    AnimFrame, AnimatedRaster, Blend, ConvertOptions, Delay, Density, DensityUnit, Depth, Dispose, IccProfile,
    ImageMeta, ImagingError, Limits, Mode, PixelFormat, Raster, TextEntry,
};

/// The text key XMP is kept under (as for PNG, JPEG, TIFF and WebP).
const XMP_KEY: &str = "XML:com.adobe.xmp";
/// The text key comments are kept under.
const COMMENT_KEY: &str = "Comment";

/// A GIF file's logical screen and what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifHeader {
    /// The logical screen width.
    pub width: u32,
    /// The logical screen height.
    pub height: u32,
    /// Whether the file says GIF89a (rather than GIF87a).
    pub gif89a: bool,
    /// Entries in the global colour table (0: none).
    pub global_colors: u16,
    /// The background colour's index in the global table.
    pub background_index: u8,
    /// The pixel aspect ratio byte (0: none given; else the ratio is `(n + 15) / 64`).
    pub aspect: u8,
    /// The images in the file (counted up to the first damage).
    pub frames: u32,
}

/// Options for reading GIF files.
///
/// ```
/// use brightkiln::imaging::gif::DecodeOptions;
/// let o = DecodeOptions::default();
/// assert!(o.keep_metadata && !o.expand_palette && !o.strict && !o.allow_partial);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files.
    pub limits: Limits,
    /// Give frames as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// Keep comments, the ICC profile and XMP (default true).
    pub keep_metadata: bool,
    /// Treat recoverable damage as errors instead of warnings (default false).
    pub strict: bool,
    /// Keep a frame whose data ends early or is damaged, with its missing pixels filled, plus a warning (default
    /// false).
    pub allow_partial: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            expand_palette: false,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
        }
    }
}

/// A decoded GIF image (the first one in the file).
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels: indexed, or 8-bit RGBA (see the [module docs](self)).
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The file's header.
    pub header: GifHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// A decoded GIF animation.
#[derive(Clone, Debug)]
pub struct DecodedAnimation {
    /// The frames, as stored (indexed unless [`DecodeOptions::expand_palette`]).
    pub animation: AnimatedRaster,
    /// The file's header.
    pub header: GifHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// The fixed part of the file: the signature and the logical screen descriptor.
struct Screen {
    width: u32,
    height: u32,
    gif89a: bool,
    global: Option<(usize, usize)>,
    background: u8,
    aspect: u8,
    /// Where the blocks start.
    at: usize,
}

fn screen(b: &[u8]) -> Result<Screen, ImagingError> {
    if !(b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        return Err(ImagingError::format("not a GIF file").at(0));
    }
    if b.len() < 13 {
        return Err(ImagingError::format("GIF header ends early").at(b.len() as u64));
    }
    let width = u16::from_le_bytes([b[6], b[7]]) as u32;
    let height = u16::from_le_bytes([b[8], b[9]]) as u32;
    let packed = b[10];
    let mut at = 13;
    let global = if packed & 0x80 != 0 {
        let n = 2usize << (packed & 7);
        if b.len() < at + 3 * n {
            return Err(ImagingError::format("GIF global colour table ends early").at(b.len() as u64));
        }
        at += 3 * n;
        Some((13, n))
    } else {
        None
    };
    Ok(Screen { width, height, gif89a: b[4] == b'9', global, background: b[11], aspect: b[12], at })
}

/// The end of the sub-block chain starting at `i` (the byte after its terminator), or `Err` with the end of the
/// file when the chain is cut off.
fn chain_end(b: &[u8], mut i: usize) -> Result<usize, usize> {
    loop {
        let Some(&n) = b.get(i) else { return Err(b.len()) };
        i += 1;
        if n == 0 {
            return Ok(i);
        }
        i += n as usize;
        if i > b.len() {
            return Err(b.len());
        }
    }
}

/// The data of the sub-block chain starting at `i`, joined, with the end of the chain (or `Err` when cut off).
fn chain_data(b: &[u8], mut i: usize, cap: usize) -> (Vec<u8>, Result<usize, usize>) {
    let mut out = Vec::new();
    loop {
        let Some(&n) = b.get(i) else { return (out, Err(b.len())) };
        i += 1;
        if n == 0 {
            return (out, Ok(i));
        }
        let end = i + n as usize;
        if end > b.len() {
            return (out, Err(b.len()));
        }
        if out.len() < cap {
            out.extend_from_slice(&b[i..end.min(i + cap - out.len())]);
        }
        i = end;
    }
}

/// LZW codes read least significant bit first across a chain of sub-blocks.
struct Blocks<'a> {
    b: &'a [u8],
    i: usize,
    left: usize,
    acc: u64,
    n: u32,
    /// The terminator was read.
    ended: bool,
}

impl<'a> Blocks<'a> {
    fn new(b: &'a [u8], i: usize) -> Self {
        Blocks { b, i, left: 0, acc: 0, n: 0, ended: false }
    }

    /// Skips the rest of the chain: the byte after its terminator, or `Err` when it is cut off.
    fn finish(&mut self) -> Result<usize, usize> {
        if self.ended {
            return Ok(self.i);
        }
        let i = self.i + self.left;
        if i > self.b.len() {
            return Err(self.b.len());
        }
        chain_end(self.b, i)
    }
}

impl BitRead for Blocks<'_> {
    #[inline]
    fn bits(&mut self, k: u32) -> Option<u32> {
        while self.n < k {
            if self.left == 0 {
                if self.ended {
                    return None;
                }
                let &l = self.b.get(self.i)?;
                self.i += 1;
                if l == 0 {
                    self.ended = true;
                    return None;
                }
                self.left = l as usize;
            }
            let &v = self.b.get(self.i)?;
            self.i += 1;
            self.left -= 1;
            self.acc |= (v as u64) << self.n;
            self.n += 8;
        }
        let v = (self.acc & ((1u64 << k) - 1)) as u32;
        self.acc >>= k;
        self.n -= k;
        Some(v)
    }

    fn byte_pos(&self) -> usize {
        self.i.saturating_sub((self.n / 8) as usize)
    }
}

/// One image read from the file, before it is placed.
struct Image {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    palette: Vec<[u8; 4]>,
    idx: Vec<u8>,
    gce: Gce,
}

#[derive(Clone, Copy, Default)]
struct Gce {
    dispose: u8,
    delay: u16,
    transparent: Option<u8>,
}

/// What a pass over the file found.
struct Parsed {
    screen: Screen,
    images: Vec<Image>,
    plays: u32,
    meta: ImageMeta,
    warnings: Vec<ImagingError>,
    frames: u32,
}

/// How far a pass reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Count the images, decode none (and skip metadata).
    Count,
    /// Decode the first image, count the others.
    First,
    /// Decode every image.
    All,
}

struct State<'o> {
    opts: &'o DecodeOptions,
    warnings: Vec<ImagingError>,
    meta_bytes: u64,
}

impl State<'_> {
    fn soft(&mut self, msg: impl Into<String>, at: usize) -> Result<(), ImagingError> {
        let e = ImagingError::format(msg).at(at as u64);
        if self.opts.strict {
            return Err(e);
        }
        self.warnings.push(e);
        Ok(())
    }

    /// Counts `n` bytes of metadata against the limit.
    fn metadata(&mut self, n: usize, at: usize) -> Result<(), ImagingError> {
        self.meta_bytes += n as u64;
        if self.meta_bytes > self.opts.limits.max_metadata {
            return Err(ImagingError::limit("GIF metadata is larger than the limits allow").at(at as u64));
        }
        Ok(())
    }
}

/// The greys a frame without any colour table is read as.
fn greys() -> Vec<[u8; 4]> {
    (0..=255u8).map(|v| [v, v, v, 255]).collect()
}

fn parse(b: &[u8], opts: &DecodeOptions, pass: Pass) -> Result<Parsed, ImagingError> {
    let mut sc = screen(b)?;
    let mut st = State { opts, warnings: Vec::new(), meta_bytes: 0 };
    let mut meta = ImageMeta::default();
    if sc.aspect != 0 {
        meta.density = Some(Density { x: 64, y: sc.aspect as u32 + 15, unit: DensityUnit::Unknown });
    }
    let global: Option<Vec<[u8; 4]>> =
        sc.global.map(|(at, n)| b[at..at + 3 * n].as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect());
    let mut images: Vec<Image> = Vec::new();
    let mut frames = 0u32;
    let mut plays = 1u32;
    let mut gce: Option<Gce> = None;
    let mut total = 0u64;
    let mut i = sc.at;
    loop {
        let Some(&intro) = b.get(i) else {
            if frames == 0 {
                return Err(ImagingError::format("GIF file has no image").at(i as u64));
            }
            st.soft("GIF file ends before its trailer", i)?;
            break;
        };
        match intro {
            0x3B => {
                if frames == 0 {
                    return Err(ImagingError::format("GIF file has no image").at(i as u64));
                }
                if b.len() > i + 1 && pass != Pass::Count {
                    st.soft("data after the GIF trailer", i + 1)?;
                }
                break;
            }
            0x21 => {
                let Some(&label) = b.get(i + 1) else {
                    st.soft("GIF extension ends early", b.len())?;
                    break;
                };
                let start = i + 2;
                let end = match label {
                    0xF9 => {
                        let (d, end) = chain_data(b, start, 8);
                        if d.len() < 4 {
                            st.soft("GIF graphic control extension is too short", start)?;
                        } else {
                            let p = d[0];
                            gce = Some(Gce {
                                dispose: (p >> 2) & 7,
                                delay: u16::from_le_bytes([d[1], d[2]]),
                                transparent: (p & 1 != 0).then_some(d[3]),
                            });
                        }
                        end
                    }
                    0xFE if opts.keep_metadata && pass != Pass::Count => {
                        let cap = opts.limits.max_metadata.min(usize::MAX as u64) as usize;
                        let (d, end) = chain_data(b, start, cap.saturating_add(1));
                        st.metadata(d.len(), start)?;
                        let text = match String::from_utf8(d) {
                            Ok(s) => s,
                            Err(e) => e.into_bytes().iter().map(|&c| c as char).collect(),
                        };
                        meta.text.push(TextEntry::new(COMMENT_KEY, text));
                        end
                    }
                    0xFF => {
                        let id = if b.get(start) == Some(&11) && b.len() >= start + 12 {
                            &b[start + 1..start + 12]
                        } else {
                            &[][..]
                        };
                        let data = start + 12;
                        if id == b"NETSCAPE2.0" || id == b"ANIMEXTS1.0" {
                            let (d, end) = chain_data(b, data, 8);
                            if d.len() >= 3 && d[0] == 1 {
                                let n = u16::from_le_bytes([d[1], d[2]]) as u32;
                                plays = if n == 0 { 0 } else { n + 1 };
                            }
                            end
                        } else if id == b"ICCRGBG1012" && opts.keep_metadata && pass != Pass::Count {
                            let cap = opts.limits.max_metadata.min(usize::MAX as u64) as usize;
                            let (d, end) = chain_data(b, data, cap.saturating_add(1));
                            st.metadata(d.len(), data)?;
                            meta.icc = Some(IccProfile { name: String::new(), data: d });
                            end
                        } else if id == b"XMP DataXMP" && opts.keep_metadata && pass != Pass::Count {
                            let end = chain_end(b, data);
                            let stop = match end {
                                Ok(e) => e - 1,
                                Err(e) => e,
                            };
                            let mut raw = &b[data.min(stop)..stop];
                            // the "magic trailer" (0x01, 0xFF down to 0x00) lets readers walk the raw XMP as blocks
                            if raw.len() >= 257
                                && raw[raw.len() - 257..].iter().enumerate().all(|(k, &v)| {
                                    if k == 0 {
                                        v == 1
                                    } else {
                                        v == (256 - k) as u8
                                    }
                                })
                            {
                                raw = &raw[..raw.len() - 257];
                            }
                            st.metadata(raw.len(), data)?;
                            meta.text.push(TextEntry::new(XMP_KEY, String::from_utf8_lossy(raw).into_owned()));
                            end
                        } else {
                            chain_end(b, start)
                        }
                    }
                    0x01 => {
                        // plain text: not drawn (no other reader draws it either), but it takes the control block
                        gce = None;
                        chain_end(b, start)
                    }
                    _ => chain_end(b, start),
                };
                match end {
                    Ok(e) => i = e,
                    Err(e) => {
                        st.soft("GIF extension ends early", e)?;
                        break;
                    }
                }
            }
            0x2C => {
                if b.len() < i + 10 {
                    if frames == 0 {
                        return Err(ImagingError::format("GIF image descriptor ends early").at(b.len() as u64));
                    }
                    st.soft("GIF image descriptor ends early", b.len())?;
                    break;
                }
                let d = &b[i + 1..i + 10];
                let u = |k: usize| u16::from_le_bytes([d[k], d[k + 1]]) as u32;
                let (x, y, w, h) = (u(0), u(2), u(4), u(6));
                let packed = d[8];
                let desc_at = i;
                i += 10;
                let local = if packed & 0x80 != 0 {
                    let n = 2usize << (packed & 7);
                    if b.len() < i + 3 * n {
                        if frames == 0 {
                            return Err(ImagingError::format("GIF local colour table ends early").at(b.len() as u64));
                        }
                        st.soft("GIF local colour table ends early", b.len())?;
                        break;
                    }
                    let t: Vec<[u8; 4]> =
                        b[i..i + 3 * n].as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect();
                    i += 3 * n;
                    Some(t)
                } else {
                    None
                };
                let g = gce.take().unwrap_or_default();
                let Some(&mcs) = b.get(i) else {
                    if frames == 0 {
                        return Err(ImagingError::format("GIF image data ends early").at(b.len() as u64));
                    }
                    st.soft("GIF image data ends early", b.len())?;
                    break;
                };
                i += 1;
                if pass == Pass::Count || (pass == Pass::First && frames >= 1) {
                    frames += 1;
                    match chain_end(b, i) {
                        Ok(e) => i = e,
                        Err(_) => break,
                    }
                    continue;
                }
                if frames == 0 && (sc.width == 0 || sc.height == 0) {
                    sc.width = sc.width.max(x + w);
                    sc.height = sc.height.max(y + h);
                }
                if frames == 0 {
                    opts.limits.check(sc.width as u64, sc.height as u64)?;
                    if sc.width == 0 || sc.height == 0 {
                        return Err(ImagingError::format("GIF image has no pixels").at(desc_at as u64));
                    }
                }
                opts.limits.check(w as u64, h as u64)?;
                let bytes = w as u64 * h as u64 * if opts.expand_palette { 4 } else { 1 };
                opts.limits.check_frame(images.len(), total, bytes).map_err(|e| e.at(desc_at as u64))?;
                total += bytes;
                let mut palette = match (local, &global) {
                    (Some(t), _) => t,
                    (None, Some(t)) => t.clone(),
                    (None, None) => {
                        st.soft("GIF frame has no colour table; read as greys", desc_at)?;
                        greys()
                    }
                };
                let table = palette.len();
                if mcs > 8 {
                    // codes this wide cannot be indices
                    let e = ImagingError::format(format!("GIF LZW code size {mcs} is above 8")).at(i as u64 - 1);
                    if frames == 0 {
                        return Err(e);
                    }
                    if opts.strict {
                        return Err(e);
                    }
                    st.warnings.push(e);
                    break;
                }
                let fill = match g.transparent {
                    Some(t) if (t as usize) < palette.len() => t,
                    _ => 0,
                };
                let n = w as usize * h as usize;
                let mut idx = super::raster::alloc_zeroed(n)?;
                if fill != 0 {
                    idx.fill(fill);
                }
                let mut bits = Blocks::new(b, i);
                let mut dec = lzw::Decoder::new(lzw::Variant::Gif { min_code_size: mcs });
                let mut pos = 0;
                let res = dec.decode(&mut bits, &mut idx, &mut pos);
                let end = bits.finish();
                let damage = match (&res, end) {
                    (Err(e), _) => Some((e.message.to_string(), e.offset)),
                    (Ok(_), Err(e)) if pos < n => Some(("GIF image data ends early".to_string(), e)),
                    (Ok(_), Ok(_)) if pos < n => {
                        Some(("GIF image has fewer pixels than its size".to_string(), bits.byte_pos()))
                    }
                    _ => None,
                };
                if let Some((msg, at)) = damage {
                    let e = ImagingError::format(msg).at(at as u64);
                    if !opts.allow_partial {
                        if frames == 0 || opts.strict {
                            return Err(e);
                        }
                        st.warnings.push(e);
                        break;
                    }
                    st.warnings.push(e);
                }
                let top = idx[..pos].iter().copied().max().unwrap_or(0) as usize;
                if top >= table {
                    st.soft("GIF frame uses colours past its colour table", i)?;
                    palette.resize(top + 1, [0, 0, 0, 255]);
                }
                if let Some(t) = g.transparent {
                    if let Some(c) = palette.get_mut(t as usize) {
                        c[3] = 0;
                    }
                }
                if packed & 0x40 != 0 {
                    idx = deinterlace(&idx, w as usize, h as usize)?;
                }
                images.push(Image { x, y, w, h, palette, idx, gce: g });
                frames += 1;
                match end {
                    Ok(e) => i = e,
                    Err(e) => {
                        st.soft("GIF file ends early", e)?;
                        break;
                    }
                }
            }
            _ => {
                if frames == 0 {
                    return Err(ImagingError::format(format!("unknown GIF block 0x{intro:02X}")).at(i as u64));
                }
                st.soft(format!("unknown GIF block 0x{intro:02X}; the rest of the file is skipped"), i)?;
                break;
            }
        }
    }
    Ok(Parsed { screen: sc, images, plays, meta, warnings: st.warnings, frames })
}

/// Puts interlaced rows (every 8th from 0, every 8th from 4, every 4th from 2, every 2nd from 1) in row order.
fn deinterlace(src: &[u8], w: usize, h: usize) -> Result<Vec<u8>, ImagingError> {
    let mut out = super::raster::alloc_zeroed(src.len())?;
    let mut k = 0;
    for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
        for y in (start..h).step_by(step) {
            out[y * w..(y + 1) * w].copy_from_slice(&src[k * w..(k + 1) * w]);
            k += 1;
        }
    }
    Ok(out)
}

fn header_of(p: &Parsed) -> GifHeader {
    let s = &p.screen;
    GifHeader {
        width: s.width,
        height: s.height,
        gif89a: s.gif89a,
        global_colors: s.global.map_or(0, |(_, n)| n as u16),
        background_index: s.background,
        aspect: s.aspect,
        frames: p.frames,
    }
}

/// Reads a GIF file's header and counts its images (without decoding them).
///
/// ```
/// use brightkiln::imaging::gif;
/// let e = gif::header(b"GIF89a\x01\0").unwrap_err();
/// assert_eq!(e.to_string(), "GIF header ends early at byte 8");
/// ```
pub fn header(bytes: &[u8]) -> Result<GifHeader, ImagingError> {
    let mut p = parse(bytes, &DecodeOptions { strict: false, ..DecodeOptions::default() }, Pass::Count)?;
    if p.screen.width == 0 || p.screen.height == 0 {
        // the size the first frame gives it
        let partial = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
        if let Ok(f) = parse(bytes, &partial, Pass::First) {
            p.screen.width = f.screen.width;
            p.screen.height = f.screen.height;
        }
    }
    Ok(header_of(&p))
}

/// An image cut to the screen, as a frame (`None` when nothing of it is on the screen).
fn place(img: Image, sw: u32, sh: u32, opts: &DecodeOptions) -> Result<Option<AnimFrame>, ImagingError> {
    let (w, h) = (img.w.min(sw.saturating_sub(img.x)), img.h.min(sh.saturating_sub(img.y)));
    if w == 0 || h == 0 {
        return Ok(None);
    }
    let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
    let mut r = if w == img.w && h == img.h {
        Raster::from_bytes(w, h, fmt, &img.idx)?
    } else {
        let rows: Vec<u8> =
            (0..h as usize).flat_map(|y| img.idx[y * img.w as usize..][..w as usize].iter().copied()).collect();
        Raster::from_bytes(w, h, fmt, &rows)?
    };
    r.set_palette(img.palette)?;
    if opts.expand_palette {
        r = r.convert(PixelFormat::RGBA8, &ConvertOptions::default())?;
    }
    let dispose = match img.gce.dispose {
        2 => Dispose::Background,
        3 => Dispose::Previous,
        _ => Dispose::None,
    };
    Ok(Some(AnimFrame {
        raster: r,
        x: img.x,
        y: img.y,
        delay: Delay::from_centis(img.gce.delay as u32),
        dispose,
        blend: Blend::Over,
    }))
}

fn warn_cut(p: &mut Parsed, opts: &DecodeOptions) -> Result<(), ImagingError> {
    let (sw, sh) = (p.screen.width, p.screen.height);
    if p.images.iter().any(|m| m.x as u64 + m.w as u64 > sw as u64 || m.y as u64 + m.h as u64 > sh as u64) {
        let e = ImagingError::format("GIF frame reaches past the logical screen; cut to fit").at(p.screen.at as u64);
        if opts.strict {
            return Err(e);
        }
        p.warnings.push(e);
    }
    Ok(())
}

/// Reads every frame of a GIF file.
///
/// ```
/// use brightkiln::imaging::{gif, AnimFrame, AnimatedRaster, ComposeOptions, Delay, PixelFormat, Raster};
///
/// let mut anim = AnimatedRaster::new(4, 4);
/// for v in [0.0, 1.0] {
///     let mut f = Raster::new(4, 4, PixelFormat::RGB8).unwrap();
///     f.fill([v, v, v, 1.0]);
///     anim.frames.push(AnimFrame::new(f, Delay::from_ms(120)));
/// }
/// let file = gif::encode_animated(&anim, &gif::EncodeOptions::default()).unwrap();
/// let back = gif::decode_animated(&file, &gif::DecodeOptions::default()).unwrap();
/// assert_eq!(back.header.frames, 2);
/// assert_eq!(back.animation.frames[1].delay, Delay::from_centis(12));
/// let last = back.animation.compose_frame(1, &ComposeOptions::default()).unwrap();
/// assert_eq!(last.get_pixel(2, 2), Some([1.0; 4]));
/// ```
pub fn decode_animated(bytes: &[u8], opts: &DecodeOptions) -> Result<DecodedAnimation, ImagingError> {
    let mut p = parse(bytes, opts, Pass::All)?;
    warn_cut(&mut p, opts)?;
    let header = header_of(&p);
    let (sw, sh) = (p.screen.width, p.screen.height);
    let mut anim = AnimatedRaster::new(sw, sh);
    anim.plays = p.plays;
    anim.background = p.screen.global.and_then(|(at, n)| {
        let k = p.screen.background as usize;
        (k < n).then(|| [bytes[at + 3 * k], bytes[at + 3 * k + 1], bytes[at + 3 * k + 2], 255])
    });
    anim.meta = std::mem::take(&mut p.meta);
    for img in p.images.drain(..) {
        if let Some(f) = place(img, sw, sh, opts)? {
            anim.frames.push(f);
        }
    }
    if anim.frames.is_empty() {
        return Err(ImagingError::format("GIF file has no image on its logical screen").at(p.screen.at as u64));
    }
    Ok(DecodedAnimation { animation: anim, header, warnings: p.warnings })
}

/// Reads the first image of a GIF file (see the [module docs](self) for how it is placed on the screen).
///
/// ```
/// use brightkiln::imaging::{gif, ErrorKind};
/// let e = gif::decode(b"GIF89a\x02\0\x02\0\0\0\0\x3B", &gif::DecodeOptions::default()).unwrap_err();
/// assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Format, "GIF file has no image"));
/// ```
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut p = parse(bytes, opts, Pass::First)?;
    let header = header_of(&p);
    warn_cut(&mut p, opts)?;
    let (sw, sh) = (p.screen.width, p.screen.height);
    let meta = std::mem::take(&mut p.meta);
    let warnings = std::mem::take(&mut p.warnings);
    let Some(img) = p.images.pop() else {
        return Err(ImagingError::format("GIF file has no image").at(p.screen.at as u64));
    };
    let plain = DecodeOptions { expand_palette: false, ..*opts };
    let Some(f) = place(img, sw, sh, &plain)? else {
        return Err(ImagingError::format("GIF file has no image on its logical screen").at(p.screen.at as u64));
    };
    let raster = first_on_screen(f, sw, sh)?;
    let raster = if opts.expand_palette && raster.format().mode == Mode::Indexed {
        raster.convert(PixelFormat::RGBA8, &ConvertOptions::default())?
    } else {
        raster
    };
    Ok(Decoded { raster, meta, header, warnings })
}

/// The first frame on its screen: indexed when it covers it or the rest can be filled with a clear entry, else
/// 8-bit RGBA.
fn first_on_screen(f: AnimFrame, sw: u32, sh: u32) -> Result<Raster, ImagingError> {
    if f.x == 0 && f.y == 0 && f.raster.width() == sw && f.raster.height() == sh {
        return Ok(f.raster);
    }
    let mut pal = f.raster.palette().to_vec();
    let clear = match pal.iter().position(|c| c[3] == 0) {
        Some(k) => Some(k),
        None if pal.len() < 256 => {
            pal.push([0, 0, 0, 0]);
            Some(pal.len() - 1)
        }
        None => None,
    };
    if let Some(k) = clear {
        let (w, h) = (f.raster.width() as usize, f.raster.height() as usize);
        let mut out = vec![k as u8; sw as usize * sh as usize];
        let mut row = vec![0u8; w];
        for y in 0..h {
            f.raster.raw_row(0, y as u32, &mut row);
            let o = (f.y as usize + y) * sw as usize + f.x as usize;
            out[o..o + w].copy_from_slice(&row);
        }
        let mut r = Raster::from_bytes(sw, sh, PixelFormat::new(Mode::Indexed, Depth::U8), &out)?;
        r.set_palette(pal)?;
        return Ok(r);
    }
    let mut anim = AnimatedRaster::new(sw, sh);
    anim.frames.push(f);
    anim.compose_frame(0, &Default::default())
}
