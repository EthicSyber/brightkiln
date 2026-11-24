//! Writing JPEG files: the options, the raster to component samples (colour conversion, alpha, chroma
//! reduction), the forward DCT and quantization (integers only), the scans and the metadata segments.

use super::arith::{ac_base, dc_base};
use super::arith_enc::ArithWriter;
use super::decode::ZIGZAG;
use super::entropy::{Counter, Kind, Sink, State, Table, Writer};
use super::meta::{extended_guid, XMP_EXT_HEAD, XMP_EXT_ID, XMP_EXT_KEY};
use super::{Coding, JpegColor};
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::{
    ConvertOptions, DensityUnit, Depth, ImageMeta, ImagingError, Mode, Orientation, PixelFormat, Raster, Runner,
};
use std::borrow::Cow;

/// The XMP namespace that starts an APP1 XMP segment.
const XMP_ID: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The text key XMP is kept under.
const XMP_KEY: &str = "XML:com.adobe.xmp";
/// The most data one marker segment holds (its length field counts itself).
const SEGMENT: usize = 65533;

/// How [`encode`](super::encode) writes a JPEG file.
///
/// The defaults give a baseline file at quality 75 with 4:2:0 chroma and optimized Huffman tables, with every
/// kind of metadata the raster's [`ImageMeta`] holds:
///
/// ```
/// use brightkiln::imaging::jpeg::{self, AlphaFill, EncodeOptions, Restart, Subsampling};
/// let o = EncodeOptions::default();
/// assert_eq!((o.quality, o.chroma_quality, o.tables), (75, None, None));
/// assert_eq!((o.subsampling, o.color, o.restart), (Subsampling::S420, None, Restart::None));
/// assert!(!o.progressive && o.optimize && o.alpha == AlphaFill::Flatten([255, 255, 255]));
/// assert!(o.write_jfif && o.write_icc && o.write_exif && o.write_xmp && o.write_comments && o.write_segments);
/// assert_eq!((o.threads, o.precision, o.lossless), (0, 0, None));
/// assert_eq!((o.coding, o.scans), (jpeg::Coding::Huffman, None));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodeOptions {
    /// Quality, 1 (smallest) to 100 (best), default 75: the standard's example tables (its annex K) scaled the
    /// usual way (by `5000 / quality` percent below 50, by `200 - 2 * quality` percent from 50), each value kept to
    /// 1..=255. Outside 1 to 100 is an error.
    pub quality: u8,
    /// The quality of the chroma table, when it should differ from [`quality`](Self::quality) (default `None`).
    pub chroma_quality: Option<u8>,
    /// Quantization tables to use as they are, in place of the quality's (default `None`): every value 1 to 255
    /// (0 is an error).
    pub tables: Option<QuantTables>,
    /// How much the chroma of YCbCr and YCCK files is reduced (default [`Subsampling::S420`]); other colours are
    /// stored at full size.
    pub subsampling: Subsampling,
    /// How the colour is stored (default `None`: grey rasters as [`JpegColor::Grey`], CMYK rasters as
    /// [`JpegColor::Ycck`], all others as [`JpegColor::YCbCr`]). Grey stores the luma of a colour raster (YCbCr's,
    /// with Rec. 601 weights); [`JpegColor::Cmyk`] and [`JpegColor::Ycck`] convert other rasters to ink by the
    /// plain formula, and the others convert CMYK rasters to RGB by it.
    pub color: Option<JpegColor>,
    /// Write a progressive file (default false): the coefficients are sent in ten scans for YCbCr (DC first, the
    /// low and then the high AC coefficients in their top bits, then the last bits), six for the other colours,
    /// each component's AC coefficients in their own scans. It decodes to exactly the pixels of the baseline file
    /// with the same tables. Progressive files always have optimized Huffman tables.
    pub progressive: bool,
    /// Build Huffman tables for this image (default true: two passes over the coefficients, a smaller file with
    /// the same pixels); false uses the standard's example tables.
    pub optimize: bool,
    /// Restart markers (default [`Restart::None`]).
    pub restart: Restart,
    /// What happens to alpha, which JPEG cannot hold (default flattened over white).
    pub alpha: AlphaFill,
    /// Write a JFIF segment with the density for grey and YCbCr files (default true; the other colours always get
    /// an Adobe segment instead, which says how they are stored).
    pub write_jfif: bool,
    /// Write [`ImageMeta::icc`] in APP2 segments, split as needed (default true; more than 255 segments is an
    /// error).
    pub write_icc: bool,
    /// Write [`ImageMeta::exif`] in an APP1 segment, with [`ImageMeta::orientation`] set in it as the PNG and WebP
    /// encoders do (default true; EXIF data over 65 527 bytes is an error).
    pub write_exif: bool,
    /// Write the `XML:com.adobe.xmp` text entry in an APP1 segment, and the `XML:com.adobe.xmp.extended` entry
    /// (what [`decode`](super::decode) gives for extended XMP) as extended XMP chunks (default true). A packet over
    /// 65 504 bytes with no extended entry goes whole (without its `<?xpacket ...?>` wrapper) into extended XMP,
    /// with a minimal main packet whose `xmpNote:HasExtendedXMP` gives its GUID (the MD5 of the extended data, as
    /// XMP part 3 asks); with an extended entry, the main packet's GUID is set to the entry's (a main packet without
    /// the note is then an error).
    pub write_xmp: bool,
    /// Write every `Comment` text entry as a COM segment, long ones split (default true).
    pub write_comments: bool,
    /// Write the application segments kept in [`ImageMeta::jpeg_segments`] (default true), except those this
    /// encoder writes itself (JFIF, EXIF, XMP when written, ICC, Adobe).
    pub write_segments: bool,
    /// Threads for the colour conversion and the DCT (0, the default, for one per core). The file is the same for
    /// any count.
    pub threads: usize,
    /// Bits per sample: 0 (the default) or 8 for 8-bit files, 12 for 12-bit ones (the extended process, SOF1, or
    /// progressive, SOF2). 12-bit samples come from the raster's 16-bit form, rounded; [`decode`](super::decode)
    /// gives 12-bit files back as 16-bit rasters. Quality-scaled tables keep values up to 32 767 at 12 bits (as
    /// libjpeg does when baseline is not forced), stored as 16-bit tables where any is over 255, and Huffman tables
    /// are always optimized (the standard's example tables do not cover 12-bit values). Other values are errors.
    ///
    /// Lossless files take 2 to 16, or 0 (the default) for the raster's depth: 8 for 8-bit and indexed rasters, 16
    /// for the others.
    pub precision: u8,
    /// Write a lossless file (process 14, SOF3) with these settings instead of a DCT-based one (default `None`).
    /// The samples are coded exactly: grey, RGB or CMYK ink as stored (the colour, when `None`: grey for grey
    /// rasters, CMYK for CMYK rasters, RGB for the others; YCbCr and YCCK are errors, since their conversion would
    /// lose detail), every component at full size in one scan, at [`precision`](Self::precision) bits from the
    /// raster's 8 or 16-bit form, rounded. [`decode`](super::decode) gives back the raster exactly when the
    /// precision is its depth and the point transform 0 (alpha still flattened, dropped or refused as
    /// [`alpha`](Self::alpha) says). The quality, tables, subsampling and `optimize` are not used (the Huffman
    /// tables are always built for the image, one per component); progressive is an error; [`Restart::Rows`]
    /// counts rows of samples, and [`Restart::Mcus`] must be a whole number of rows (as the standard asks).
    pub lossless: Option<Lossless>,
    /// The entropy coding (default [`Coding::Huffman`]). [`Coding::Arithmetic`] codes every process (sequential,
    /// progressive and lossless, at any precision) with the standard's adaptive binary arithmetic coder and its
    /// default conditioning (no DAC segment): a smaller file with the same pixels; `optimize` is not used. Fewer
    /// programs read arithmetic-coded files: libjpeg-turbo does (but not lossless ones in every build), while
    /// Pillow cannot read any over about 64 KB, and many viewers none at all.
    pub coding: Coding,
    /// A progressive file's scans, in order, in place of the built-in progression (default `None`; with
    /// `progressive` only, an error otherwise). The script must be one the standard allows (its G.1.1.1), and
    /// complete. DC scans (`start` and `end` 0) code up to four components, at most ten blocks per MCU; AC scans
    /// (`start` 1 to `end` 63) code one component, after that component's first DC scan. A band's first scan
    /// (`high` 0) codes coefficients not yet sent, from bit `low` up; a refinement, with `high` equal to `low` plus
    /// one, adds one bit to coefficients sent down to bit `high`; `low` is at most 13. At the end every bit of
    /// every coefficient has been sent once. An error names the scan at fault. The file decodes to the pixels of
    /// the sequential file.
    pub scans: Option<ScanScript>,
}

/// One scan of a progressive script, for [`ScanScript`] (the fields of the standard's SOS header: the components,
/// Ss, Se, Ah, Al).
///
/// ```
/// use brightkiln::imaging::jpeg::Scan;
/// // the DC coefficients of components 0, 1 and 2, all but the lowest bit
/// let s = Scan { components: 0b111, start: 0, end: 0, high: 0, low: 1 };
/// assert_eq!(s.components.count_ones(), 3);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Scan {
    /// The components coded: bit `i` for the frame's component `i` (0 for luma, grey or the first colour), coded in
    /// that order.
    pub components: u8,
    /// The first coefficient of the band (in zigzag order, 0 for DC).
    pub start: u8,
    /// The last coefficient of the band (0 for DC scans, else `start` to 63).
    pub end: u8,
    /// The bit position sent down to by the scans before (0 for a band's first scan).
    pub high: u8,
    /// The lowest bit position this scan sends.
    pub low: u8,
}

/// A progressive file's scans in order, up to 32, for [`EncodeOptions::scans`] (a plain value, so the options stay
/// cheap to copy into others).
///
/// ```
/// use brightkiln::imaging::jpeg::{Scan, ScanScript};
/// let dc = Scan { components: 0b1, ..Scan::default() };
/// let ac = Scan { components: 0b1, start: 1, end: 63, ..Scan::default() };
/// let s = ScanScript::new(&[dc, ac]).unwrap();
/// assert_eq!(s.scans(), &[dc, ac]);
/// assert!(ScanScript::new(&[dc; 33]).is_err());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScanScript {
    scans: [Scan; 32],
    len: u8,
}

impl ScanScript {
    /// The script of these scans: up to 32 ([`Invalid`](crate::imaging::ErrorKind::Invalid) past that). Whether the
    /// scans make a valid script for a given image is checked when it is written.
    pub fn new(scans: &[Scan]) -> Result<ScanScript, ImagingError> {
        if scans.len() > 32 {
            return Err(ImagingError::invalid(format!("a JPEG scan script of {} scans (32 at most)", scans.len())));
        }
        let mut s = ScanScript { scans: [Scan::default(); 32], len: scans.len() as u8 };
        s.scans[..scans.len()].copy_from_slice(scans);
        Ok(s)
    }

    /// The scans, in order.
    pub fn scans(&self) -> &[Scan] {
        &self.scans[..self.len as usize]
    }
}

/// The settings of a lossless file, for [`EncodeOptions::lossless`].
///
/// ```
/// use brightkiln::imaging::jpeg::Lossless;
/// let l = Lossless::default();
/// assert_eq!((l.predictor, l.point_transform), (1, 0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lossless {
    /// The predictor, 1 to 7 (default 1), from the sample to the left (a), above (b) and above left (c): 1 a, 2 b,
    /// 3 c, 4 a + b - c, 5 a + (b - c) / 2, 6 b + (a - c) / 2, 7 (a + b) / 2. The first row of the image and of
    /// each restart interval is predicted from the left, the first column from above.
    pub predictor: u8,
    /// The point transform: each sample is shifted right by this many bits before coding (default 0; less than
    /// the precision), so the file holds only the top bits, decoded shifted back left.
    pub point_transform: u8,
}

impl Default for Lossless {
    fn default() -> Self {
        Lossless { predictor: 1, point_transform: 0 }
    }
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            quality: 75,
            chroma_quality: None,
            tables: None,
            subsampling: Subsampling::S420,
            color: None,
            progressive: false,
            optimize: true,
            restart: Restart::None,
            alpha: AlphaFill::default(),
            write_jfif: true,
            write_icc: true,
            write_exif: true,
            write_xmp: true,
            write_comments: true,
            write_segments: true,
            threads: 0,
            precision: 0,
            lossless: None,
            coding: Coding::Huffman,
            scans: None,
        }
    }
}

/// Quantization tables given as they are, in row order (not zigzag), for [`EncodeOptions::tables`].
///
/// ```
/// use brightkiln::imaging::jpeg::QuantTables;
/// let flat = QuantTables { luma: [2; 64], chroma: [4; 64] };
/// assert_eq!(flat.luma[63], 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct QuantTables {
    /// The table for luma, grey, RGB, CMYK and YCCK's black.
    pub luma: [u8; 64],
    /// The table for the chroma of YCbCr and YCCK.
    pub chroma: [u8; 64],
}

/// How much the chroma is reduced: the luma's sampling factors, the chroma always 1 x 1.
///
/// ```
/// use brightkiln::imaging::jpeg::Subsampling;
/// assert_eq!(Subsampling::S420.factors(), (2, 2));
/// assert_eq!(Subsampling::S411.factors(), (4, 1));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Subsampling {
    /// Full-size chroma.
    S444,
    /// Half the width.
    S422,
    /// Half the width and half the height.
    #[default]
    S420,
    /// Half the height.
    S440,
    /// A quarter of the width.
    S411,
}

impl Subsampling {
    /// The luma's horizontal and vertical sampling factors.
    pub fn factors(self) -> (u8, u8) {
        match self {
            Subsampling::S444 => (1, 1),
            Subsampling::S422 => (2, 1),
            Subsampling::S420 => (2, 2),
            Subsampling::S440 => (1, 2),
            Subsampling::S411 => (4, 1),
        }
    }
}

/// Restart markers, which let a damaged file be read past the damage (and readers work in parallel).
///
/// ```
/// use brightkiln::imaging::jpeg::Restart;
/// assert_eq!(Restart::default(), Restart::None);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Restart {
    /// No restart markers.
    #[default]
    None,
    /// A marker after every this many rows of MCUs (of blocks, in scans of one component); 1 or more.
    Rows(u16),
    /// A marker after every this many MCUs (blocks, in scans of one component); 1 or more.
    Mcus(u16),
}

/// What happens to transparent pixels, which JPEG cannot hold.
///
/// ```
/// use brightkiln::imaging::jpeg::AlphaFill;
/// assert_eq!(AlphaFill::default(), AlphaFill::Flatten([255, 255, 255]));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlphaFill {
    /// Drawn over this 8-bit sRGB colour (its luma for grey files).
    Flatten([u8; 3]),
    /// Dropped: the colour under the alpha is kept, even where the alpha is 0.
    Ignore,
    /// An error when any pixel is not opaque.
    Error,
}

impl Default for AlphaFill {
    fn default() -> Self {
        AlphaFill::Flatten([255, 255, 255])
    }
}

/// The standard's example luma table (annex K.1), row order.
const LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51,
    87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

/// The standard's example chroma table (annex K.1), row order.
const CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99,
];

/// A base table scaled for a quality of 1 to 100, each value kept to 1..=`max`.
fn scaled(base: &[u16; 64], quality: u8, max: u32) -> [u16; 64] {
    let q = quality.clamp(1, 100) as u32;
    let s = if q < 50 { 5000 / q } else { 200 - 2 * q };
    base.map(|b| ((b as u32 * s + 50) / 100).clamp(1, max) as u16)
}

/// The quantization tables (row order) the options give: luma, then chroma.
pub(crate) fn tables(o: &EncodeOptions) -> [[u16; 64]; 2] {
    let max = if o.precision == 12 { 32767 } else { 255 };
    match &o.tables {
        Some(t) => [t.luma.map(u16::from), t.chroma.map(u16::from)],
        None => [scaled(&LUMA, o.quality, max), scaled(&CHROMA, o.chroma_quality.unwrap_or(o.quality), max)],
    }
}

/// Checks the options that do not depend on the image.
pub(crate) fn check_options(o: &EncodeOptions) -> Result<(), ImagingError> {
    for (name, q) in [("quality", Some(o.quality)), ("chroma quality", o.chroma_quality)] {
        if let Some(q) = q {
            if !(1..=100).contains(&q) {
                return Err(ImagingError::invalid(format!("JPEG {name} {q} is not 1 to 100")));
            }
        }
    }
    if let Some(t) = &o.tables {
        for (which, tab) in [("luma", &t.luma), ("chroma", &t.chroma)] {
            if let Some(i) = tab.iter().position(|&v| v == 0) {
                return Err(ImagingError::invalid(format!("JPEG {which} quantization value {i} is 0 (1 to 255)")));
            }
        }
    }
    if matches!(o.restart, Restart::Rows(0) | Restart::Mcus(0)) {
        return Err(ImagingError::invalid("a JPEG restart interval of 0 is not allowed (Restart::None has none)"));
    }
    if let Some(l) = o.lossless {
        if !(1..=7).contains(&l.predictor) {
            return Err(ImagingError::invalid(format!("JPEG lossless predictor {} is not 1 to 7", l.predictor)));
        }
        if o.precision == 1 || o.precision > 16 {
            return Err(ImagingError::invalid(format!(
                "JPEG lossless precision {} is not 2 to 16 bits (0 for the raster's depth)",
                o.precision
            )));
        }
        if o.precision != 0 && l.point_transform >= o.precision {
            return Err(ImagingError::invalid(format!(
                "JPEG lossless point transform {} is not less than the precision ({})",
                l.point_transform, o.precision
            )));
        }
        if o.progressive || o.scans.is_some() {
            return Err(ImagingError::invalid("a lossless JPEG file cannot be progressive"));
        }
        if matches!(o.color, Some(JpegColor::YCbCr | JpegColor::Ycck)) {
            return Err(ImagingError::invalid(
                "a lossless JPEG file is stored as grey, RGB or CMYK (YCbCr and YCCK lose detail)",
            ));
        }
    } else if !matches!(o.precision, 0 | 8 | 12) {
        return Err(ImagingError::invalid(format!("JPEG precision {} is not 8 or 12 bits (0 for 8)", o.precision)));
    }
    if o.scans.is_some() && !o.progressive {
        return Err(ImagingError::invalid("a JPEG scan script needs progressive: true"));
    }
    Ok(())
}

/// One component of the frame being written.
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    /// Quantization table and Huffman table id (0 luma, 1 chroma).
    tab: usize,
    /// Blocks per row and rows of blocks as stored (whole MCUs).
    bw: usize,
    bh: usize,
    /// Blocks per row and rows of blocks a scan of this component alone covers.
    cw: usize,
    ch: usize,
    /// Quantized coefficients, zigzag order, `bw * bh` blocks in rows.
    coef: Vec<[i16; 64]>,
}

struct Frame {
    /// Bits per sample (8 or 12).
    precision: u8,
    width: usize,
    height: usize,
    hmax: usize,
    vmax: usize,
    mcux: usize,
    mcuy: usize,
    comps: Vec<Comp>,
}

/// One scan: the components it covers (indices into the frame) and what it codes.
struct ScanJob {
    comps: Vec<usize>,
    kind: Kind,
}

/// The colour actually stored for a raster.
fn color_for(r: &Raster, o: &EncodeOptions) -> JpegColor {
    o.color.unwrap_or(match r.format().mode {
        Mode::Grey | Mode::GreyAlpha => JpegColor::Grey,
        Mode::Cmyk => JpegColor::Ycck,
        _ => JpegColor::YCbCr,
    })
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    luma_w(r as u32, g as u32, b as u32) as u8
}

#[cfg(test)]
fn cb(r: u8, g: u8, b: u8) -> u8 {
    cb_w(r as u32, g as u32, b as u32, 128) as u8
}

#[cfg(test)]
fn cr(r: u8, g: u8, b: u8) -> u8 {
    cr_w(r as u32, g as u32, b as u32, 128) as u8
}

/// Luma of samples of any precision up to 16 bits.
pub(super) fn luma_w(r: u32, g: u32, b: u32) -> u32 {
    ((19595 * r as u64 + 38470 * g as u64 + 7471 * b as u64 + 32768) >> 16) as u32
}

/// Cb of samples of any precision up to 12 bits, `half` the precision's mid value.
fn cb_w(r: u32, g: u32, b: u32, half: i32) -> u32 {
    ((-11059 * r as i32 - 21709 * g as i32 + 32768 * b as i32 + (half << 16) + 32767) >> 16) as u32
}

/// Cr of samples of any precision up to 12 bits.
fn cr_w(r: u32, g: u32, b: u32, half: i32) -> u32 {
    ((32768 * r as i32 - 27439 * g as i32 - 5329 * b as i32 + (half << 16) + 32767) >> 16) as u32
}

/// `c` drawn over `bg` with alpha `a` (8-bit, rounded).
fn over(c: u8, bg: u8, a: u8) -> u8 {
    ((c as u32 * a as u32 + bg as u32 * (255 - a as u32) + 127) / 255) as u8
}

/// `c` drawn over `bg` with alpha `a` (16-bit, rounded).
fn over16(c: u16, bg: u16, a: u16) -> u16 {
    ((c as u32 * a as u32 + bg as u32 * (65535 - a as u32) + 32767) / 65535) as u16
}

/// The raster as grey, RGB or CMYK samples for `color`, 8-bit or (`wide`) 16-bit, alpha handled as the options say.
pub(super) fn source(r: &Raster, color: JpegColor, fill: AlphaFill, wide: bool) -> Result<Raster, ImagingError> {
    if wide {
        return source16(r, color, fill);
    }
    let fmt = r.format();
    let (w, h) = (r.width(), r.height());
    let grey_in = matches!(fmt.mode, Mode::Grey | Mode::GreyAlpha);
    let alpha = match fmt.mode {
        Mode::GreyAlpha | Mode::Rgba => true,
        Mode::Indexed => r.palette().iter().any(|p| p[3] != 255),
        _ => false,
    };
    let opaque;
    let base = if alpha {
        let (with, ch) =
            if grey_in { (PixelFormat::new(Mode::GreyAlpha, Depth::U8), 2) } else { (PixelFormat::RGBA8, 4) };
        let src = if fmt == with { r.clone() } else { r.convert(with, &ConvertOptions::default())? };
        let n = ch - 1;
        let mut out = Vec::new();
        out.try_reserve_exact(w as usize * h as usize * n)
            .map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        let mut row = vec![0u8; w as usize * ch];
        let bg = match fill {
            AlphaFill::Flatten(c) if grey_in => [luma(c[0], c[1], c[2]); 3],
            AlphaFill::Flatten(c) => c,
            _ => [0; 3],
        };
        for y in 0..h {
            src.raw_row(0, y, &mut row);
            for px in row.chunks(ch) {
                let a = px[n];
                match fill {
                    AlphaFill::Error if a != 255 => {
                        return Err(ImagingError::invalid(format!(
                            "pixel ({}, {y}) is not opaque, and JPEG cannot hold alpha (AlphaFill::Error)",
                            out.len() / n % w as usize
                        )))
                    }
                    AlphaFill::Flatten(_) => out.extend(px[..n].iter().zip(&bg).map(|(&c, &b)| over(c, b, a))),
                    _ => out.extend_from_slice(&px[..n]),
                }
            }
        }
        let f = if grey_in { PixelFormat::GREY8 } else { PixelFormat::RGB8 };
        opaque = Raster::from_bytes(w, h, f, &out)?;
        &opaque
    } else {
        r
    };
    let want = match color {
        JpegColor::Grey if matches!(base.format().mode, Mode::Grey | Mode::GreyAlpha) => PixelFormat::GREY8,
        JpegColor::Cmyk | JpegColor::Ycck => PixelFormat::new(Mode::Cmyk, Depth::U8),
        _ => PixelFormat::RGB8,
    };
    if base.format() == want {
        Ok(base.clone())
    } else {
        base.convert(want, &ConvertOptions::default())
    }
}

/// [`source`] at 16 bits.
fn source16(r: &Raster, color: JpegColor, fill: AlphaFill) -> Result<Raster, ImagingError> {
    let fmt = r.format();
    let (w, h) = (r.width(), r.height());
    let grey_in = matches!(fmt.mode, Mode::Grey | Mode::GreyAlpha);
    let alpha = match fmt.mode {
        Mode::GreyAlpha | Mode::Rgba => true,
        Mode::Indexed => r.palette().iter().any(|p| p[3] != 255),
        _ => false,
    };
    let opaque;
    let base = if alpha {
        let (with, ch) = if grey_in {
            (PixelFormat::new(Mode::GreyAlpha, Depth::U16), 2)
        } else {
            (PixelFormat::new(Mode::Rgba, Depth::U16), 4)
        };
        let src = if fmt == with { r.clone() } else { r.convert(with, &ConvertOptions::default())? };
        let n = ch - 1;
        let mut out = Vec::new();
        out.try_reserve_exact(w as usize * h as usize * n * 2)
            .map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        let mut row = vec![0u8; w as usize * ch * 2];
        let bg: [u16; 3] = match fill {
            AlphaFill::Flatten(c) if grey_in => [luma(c[0], c[1], c[2]) as u16 * 257; 3],
            AlphaFill::Flatten(c) => c.map(|v| v as u16 * 257),
            _ => [0; 3],
        };
        for y in 0..h {
            src.raw_row(0, y, &mut row);
            for (x, px) in row.as_chunks::<2>().0.chunks(ch).enumerate() {
                let v = |i: usize| u16::from_ne_bytes(px[i]);
                let a = v(n);
                match fill {
                    AlphaFill::Error if a != 65535 => {
                        return Err(ImagingError::invalid(format!(
                            "pixel ({x}, {y}) is not opaque, and JPEG cannot hold alpha (AlphaFill::Error)"
                        )))
                    }
                    AlphaFill::Flatten(_) => {
                        for (i, &b) in bg.iter().enumerate().take(n) {
                            out.extend_from_slice(&over16(v(i), b, a).to_ne_bytes());
                        }
                    }
                    _ => {
                        for c in &px[..n] {
                            out.extend_from_slice(c);
                        }
                    }
                }
            }
        }
        let m = if grey_in { Mode::Grey } else { Mode::Rgb };
        opaque = Raster::from_bytes(w, h, PixelFormat::new(m, Depth::U16), &out)?;
        &opaque
    } else {
        r
    };
    let want = match color {
        JpegColor::Grey if matches!(base.format().mode, Mode::Grey | Mode::GreyAlpha) => Mode::Grey,
        JpegColor::Cmyk | JpegColor::Ycck => Mode::Cmyk,
        _ => Mode::Rgb,
    };
    let want = PixelFormat::new(want, Depth::U16);
    if base.format() == want {
        Ok(base.clone())
    } else {
        base.convert(want, &ConvertOptions::default())
    }
}

/// The frame's components for a colour and subsampling (coefficients still empty).
fn layout(width: usize, height: usize, color: JpegColor, sub: Subsampling) -> Frame {
    let (sh, sv) = match color {
        JpegColor::YCbCr | JpegColor::Ycck => {
            let (a, b) = sub.factors();
            (a as usize, b as usize)
        }
        _ => (1, 1),
    };
    // (id, h, v, table)
    let spec: Vec<(u8, usize, usize, usize)> = match color {
        JpegColor::Grey => vec![(1, 1, 1, 0)],
        JpegColor::YCbCr => vec![(1, sh, sv, 0), (2, 1, 1, 1), (3, 1, 1, 1)],
        JpegColor::Rgb => vec![(b'R', 1, 1, 0), (b'G', 1, 1, 0), (b'B', 1, 1, 0)],
        JpegColor::Cmyk => vec![(1, 1, 1, 0), (2, 1, 1, 0), (3, 1, 1, 0), (4, 1, 1, 0)],
        JpegColor::Ycck => vec![(1, sh, sv, 0), (2, 1, 1, 1), (3, 1, 1, 1), (4, sh, sv, 0)],
    };
    let (hmax, vmax) = (sh, sv);
    let mcux = width.div_ceil(8 * hmax);
    let mcuy = height.div_ceil(8 * vmax);
    let comps = spec
        .into_iter()
        .map(|(id, h, v, tab)| Comp {
            id,
            h,
            v,
            tab,
            bw: mcux * h,
            bh: mcuy * v,
            cw: (width * h).div_ceil(hmax).div_ceil(8),
            ch: (height * v).div_ceil(vmax).div_ceil(8),
            coef: Vec::new(),
        })
        .collect();
    Frame { precision: 8, width, height, hmax, vmax, mcux, mcuy, comps }
}

/// `round(c(u) / 2 * cos((2x + 1) u pi / 16) * 8192)`: the DCT's basis, by frequency then position.
const BASIS: [[i32; 8]; 8] = [
    [2896, 2896, 2896, 2896, 2896, 2896, 2896, 2896],
    [4017, 3406, 2276, 799, -799, -2276, -3406, -4017],
    [3784, 1567, -1567, -3784, -3784, -1567, 1567, 3784],
    [3406, -799, -4017, -2276, 2276, 4017, 799, -3406],
    [2896, -2896, -2896, 2896, 2896, -2896, -2896, 2896],
    [2276, -4017, 799, 3406, -3406, -799, 4017, -2276],
    [1567, -3784, 3784, -1567, -1567, 3784, -3784, 1567],
    [799, -2276, 3406, -4017, 4017, -3406, 2276, -799],
];

/// The forward DCT of a block of level-shifted samples (row order), as coefficients times 2^17 (row order).
pub(crate) fn fdct(px: &[i32; 64]) -> [i32; 64] {
    let mut t = [0i32; 64];
    for (prow, trow) in px.as_chunks::<8>().0.iter().zip(t.as_chunks_mut::<8>().0.iter_mut()) {
        for (tu, basis) in trow.iter_mut().zip(&BASIS) {
            let s: i32 = prow.iter().zip(basis).map(|(&p, &c)| p * c).sum();
            *tu = (s + (1 << 8)) >> 9;
        }
    }
    let mut out = [0i32; 64];
    for (v, basis) in BASIS.iter().enumerate() {
        for u in 0..8 {
            let mut s = 0i32;
            for (y, &c) in basis.iter().enumerate() {
                s += t[y * 8 + u] * c;
            }
            out[v * 8 + u] = s;
        }
    }
    out
}

/// [`fdct`] for 12-bit samples: the same rows, the columns in 64 bits.
fn fdct_wide(px: &[i32; 64]) -> [i64; 64] {
    let mut t = [0i64; 64];
    for (prow, trow) in px.as_chunks::<8>().0.iter().zip(t.as_chunks_mut::<8>().0.iter_mut()) {
        for (tu, basis) in trow.iter_mut().zip(&BASIS) {
            let s: i32 = prow.iter().zip(basis).map(|(&p, &c)| p * c).sum();
            *tu = ((s + (1 << 8)) >> 9) as i64;
        }
    }
    let mut out = [0i64; 64];
    for (v, basis) in BASIS.iter().enumerate() {
        for u in 0..8 {
            let mut s = 0i64;
            for (y, &c) in basis.iter().enumerate() {
                s += t[y * 8 + u] * c as i64;
            }
            out[v * 8 + u] = s;
        }
    }
    out
}

/// [`quantize`] for 12-bit files: AC coefficients kept to 16 383 (size category 14), DC to 16 384.
fn quantize_wide(f: &[i64; 64], div: &[i64; 64]) -> [i16; 64] {
    let mut q = [0i16; 64];
    for (k, out) in q.iter_mut().enumerate() {
        let n = ZIGZAG[k] as usize;
        let d = div[n];
        let a = f[n].unsigned_abs() as i64;
        let m = ((a + d / 2) / d).min(if k == 0 { 16384 } else { 16383 });
        *out = if f[n] < 0 { -m as i16 } else { m as i16 };
    }
    q
}

/// A component sample as the frame stores it: 8-bit in a `u8`, or 12-bit in a `u16` (from a 16-bit raster).
trait Sample: Copy + Default + Send + Sync {
    /// Bytes per channel of the source raster.
    const BYTES: usize;
    /// Bits per sample in the frame.
    const BITS: u32;
    /// The source channel at `b`, at the frame's precision.
    fn read(b: &[u8]) -> u32;
    fn of(v: u32) -> Self;
    fn get(self) -> u32;
}

impl Sample for u8 {
    const BYTES: usize = 1;
    const BITS: u32 = 8;
    fn read(b: &[u8]) -> u32 {
        b[0] as u32
    }
    fn of(v: u32) -> u8 {
        v as u8
    }
    fn get(self) -> u32 {
        self as u32
    }
}

impl Sample for u16 {
    const BYTES: usize = 2;
    const BITS: u32 = 12;
    fn read(b: &[u8]) -> u32 {
        (u16::from_ne_bytes([b[0], b[1]]) as u32 * 4095 + 32767) / 65535
    }
    fn of(v: u32) -> u16 {
        v as u16
    }
    fn get(self) -> u32 {
        self as u32
    }
}

/// Quantizes DCT output (times 2^17, row order) into zigzag order: rounded to nearest, kept within what baseline
/// files can code.
fn quantize(f: &[i32; 64], div: &[i32; 64]) -> [i16; 64] {
    let mut q = [0i16; 64];
    for (k, out) in q.iter_mut().enumerate() {
        let n = ZIGZAG[k] as usize;
        let d = div[n];
        let a = f[n].unsigned_abs() as i32;
        let m = ((a + d / 2) / d).min(1023);
        *out = if f[n] < 0 { -m as i16 } else { m as i16 };
    }
    q
}

/// Where a frame's samples come from: a rectangle of a source raster (repeated past its right and bottom edges to
/// fill the frame), and how CMYK is stored.
#[derive(Clone, Copy)]
struct Region<'a> {
    raster: &'a Raster,
    x0: u32,
    y0: u32,
    w: usize,
    h: usize,
    /// CMYK ink stored inverted, as files with an Adobe segment hold it (TIFF stores it as it is).
    inverted: bool,
}

impl<'a> Region<'a> {
    fn whole(raster: &'a Raster) -> Region<'a> {
        Region { raster, x0: 0, y0: 0, w: raster.width() as usize, h: raster.height() as usize, inverted: true }
    }
}

/// The quantized coefficients of every component, band by band of MCU rows (the bands depend only on the
/// image's size, so the result is the same for any number of threads), from samples of type `T`.
fn coefficients<T: Sample>(
    reg: Region,
    color: JpegColor,
    frame: &mut Frame,
    q: &[[u16; 64]; 2],
    runner: &Runner,
) -> Result<(), ImagingError> {
    let src = reg.raster;
    let (w, h) = (reg.w, reg.h);
    let (hmax, vmax, mcux, mcuy) = (frame.hmax, frame.vmax, frame.mcux, frame.mcuy);
    let nc = frame.comps.len();
    let px_w = mcux * 8 * hmax;
    let band_mcus = (64 / (8 * vmax)).max(1);
    let bands = mcuy.div_ceil(band_mcus);
    let div: [[i32; 64]; 2] = [q[0].map(|v| (v as i32) << 17), q[1].map(|v| (v as i32) << 17)];
    let divw: [[i64; 64]; 2] = [q[0].map(|v| (v as i64) << 17), q[1].map(|v| (v as i64) << 17)];
    let src_ch = src.format().bytes_per_pixel();
    let chans = src_ch / T::BYTES;
    let half = 1i32 << (T::BITS - 1);
    let maxv = (1u32 << T::BITS) - 1;
    let geo: Vec<(usize, usize, usize, usize)> = frame.comps.iter().map(|c| (c.h, c.v, c.tab, c.bw)).collect();
    let parts = runner.items(bands, |b| {
        let my0 = b * band_mcus;
        let nm = band_mcus.min(mcuy - my0);
        let band_h = nm * 8 * vmax;
        let mut full: Vec<Vec<T>> = vec![vec![T::default(); px_w * band_h]; nc];
        let mut row = vec![0u8; w * src_ch];
        for yy in 0..band_h {
            let y = (my0 * 8 * vmax + yy).min(h - 1);
            src.raw_row(reg.x0, reg.y0 + y as u32, &mut row);
            for x in 0..px_w {
                let p = &row[x.min(w - 1) * src_ch..][..src_ch];
                let c = |i: usize| T::read(&p[i * T::BYTES..]);
                let at = yy * px_w + x;
                match (color, chans) {
                    (JpegColor::Grey, 1) => full[0][at] = T::of(c(0)),
                    (JpegColor::Grey, _) => full[0][at] = T::of(luma_w(c(0), c(1), c(2))),
                    (JpegColor::YCbCr, _) => {
                        let (r, g, b) = (c(0), c(1), c(2));
                        full[0][at] = T::of(luma_w(r, g, b));
                        full[1][at] = T::of(cb_w(r, g, b, half));
                        full[2][at] = T::of(cr_w(r, g, b, half));
                    }
                    (JpegColor::Rgb, _) => {
                        for (i, plane) in full.iter_mut().enumerate() {
                            plane[at] = T::of(c(i));
                        }
                    }
                    (JpegColor::Cmyk, _) if reg.inverted => {
                        // stored inverted, as files with an Adobe segment store ink
                        for (i, plane) in full.iter_mut().enumerate() {
                            plane[at] = T::of(maxv - c(i));
                        }
                    }
                    (JpegColor::Cmyk, _) => {
                        for (i, plane) in full.iter_mut().enumerate() {
                            plane[at] = T::of(c(i));
                        }
                    }
                    (JpegColor::Ycck, _) => {
                        // the complement of the stored (inverted) samples, which is the ink, as RGB
                        let (r, g, b) = (c(0), c(1), c(2));
                        full[0][at] = T::of(luma_w(r, g, b));
                        full[1][at] = T::of(cb_w(r, g, b, half));
                        full[2][at] = T::of(cr_w(r, g, b, half));
                        full[3][at] = T::of(maxv - c(3));
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(nc);
        for (plane, &(ch, cv, tab, bw)) in full.iter().zip(&geo) {
            let (fx, fy) = (hmax / ch, vmax / cv);
            let (pw, ph) = (px_w / fx, band_h / fy);
            let reduced;
            let samples: &[T] = if fx == 1 && fy == 1 {
                plane
            } else {
                let n = (fx * fy) as u32;
                let mut s = vec![T::default(); pw * ph];
                for (y, srow) in s.chunks_mut(pw).enumerate() {
                    for (x, v) in srow.iter_mut().enumerate() {
                        let mut sum = 0u32;
                        for dy in 0..fy {
                            let base = (y * fy + dy) * px_w + x * fx;
                            sum += plane[base..base + fx].iter().map(|b| b.get()).sum::<u32>();
                        }
                        *v = T::of((sum + n / 2) / n);
                    }
                }
                reduced = s;
                &reduced
            };
            let rows = nm * cv;
            let mut blocks = Vec::new();
            blocks.try_reserve_exact(rows * bw).map_err(|_| ImagingError::limit("not enough memory to encode"))?;
            let mut px = [0i32; 64];
            for by in 0..rows {
                for bx in 0..bw {
                    for (i, p) in px.iter_mut().enumerate() {
                        *p = samples[(by * 8 + i / 8) * pw + bx * 8 + i % 8].get() as i32 - half;
                    }
                    blocks.push(if T::BITS == 8 {
                        quantize(&fdct(&px), &div[tab])
                    } else {
                        quantize_wide(&fdct_wide(&px), &divw[tab])
                    });
                }
            }
            out.push(blocks);
        }
        Ok(out)
    })?;
    for c in frame.comps.iter_mut() {
        c.coef.try_reserve_exact(c.bw * c.bh).map_err(|_| ImagingError::limit("not enough memory to encode"))?;
    }
    for part in parts {
        for (c, blocks) in frame.comps.iter_mut().zip(part) {
            c.coef.extend(blocks);
        }
    }
    Ok(())
}

/// A script's scans, checked against the frame (G.1.1.1) and for completeness.
fn script(frame: &Frame, given: &[Scan]) -> Result<Vec<ScanJob>, ImagingError> {
    let nc = frame.comps.len();
    let bad = |i: usize, why: String| ImagingError::invalid(format!("JPEG scan script, scan {i}: {why}"));
    // per component and coefficient: the lowest bit sent so far (None before its first scan)
    let mut sent = vec![[None::<u8>; 64]; nc];
    let mut out = Vec::with_capacity(given.len());
    if given.is_empty() {
        return Err(ImagingError::invalid("a JPEG scan script needs at least one scan"));
    }
    for (i, s) in given.iter().enumerate() {
        let (ss, se, ah, al) = (s.start, s.end, s.high, s.low);
        if s.components == 0 {
            return Err(bad(i, "no components".into()));
        }
        if let Some(c) = (0..8).find(|&c| s.components & (1 << c) != 0 && c >= nc) {
            return Err(bad(i, format!("component {c} is not in the frame ({nc} components)")));
        }
        let comps: Vec<usize> = (0..nc).filter(|&c| s.components & (1 << c) != 0).collect();
        if se > 63 || ss > se || (ss == 0 && se != 0) {
            return Err(bad(i, format!("the band {ss} to {se} is not 0 to 0 or within 1 to 63")));
        }
        if ss > 0 && comps.len() != 1 {
            return Err(bad(i, "an AC scan codes one component".into()));
        }
        let blocks: usize = comps.iter().map(|&c| frame.comps[c].h * frame.comps[c].v).sum();
        if comps.len() > 1 && blocks > 10 {
            return Err(bad(i, format!("{blocks} blocks per MCU (10 at most)")));
        }
        if al > 13 || ah > 13 {
            return Err(bad(i, format!("bit positions {ah} and {al} (13 at most)")));
        }
        if ah != 0 && al + 1 != ah {
            return Err(bad(i, format!("a refinement sends one bit: low must be high - 1 ({ah} - 1), not {al}")));
        }
        for &c in &comps {
            let st = &mut sent[c];
            if ss > 0 && st[0].is_none() {
                return Err(bad(i, format!("component {c}'s AC scan comes before its first DC scan")));
            }
            for (k, v) in st.iter_mut().enumerate().take(se as usize + 1).skip(ss as usize) {
                match (ah, *v) {
                    (0, None) => *v = Some(al),
                    (0, Some(_)) => {
                        return Err(bad(i, format!("component {c}'s coefficient {k} was already sent")));
                    }
                    (_, Some(l)) if l == ah => *v = Some(al),
                    (_, prev) => {
                        let had = prev.map_or("nothing was".to_string(), |l| format!("bits down to {l} were"));
                        return Err(bad(
                            i,
                            format!("component {c}'s coefficient {k} refines bit {al}, but {had} sent"),
                        ));
                    }
                }
            }
        }
        let kind = match (ss, ah) {
            (0, 0) => Kind::DcFirst(al),
            (0, _) => Kind::DcRefine(al),
            (_, 0) => Kind::AcFirst(ss, se, al),
            _ => Kind::AcRefine(ss, se, al),
        };
        out.push(ScanJob { comps, kind });
    }
    for (c, st) in sent.iter().enumerate() {
        if let Some(k) = st.iter().position(|v| *v != Some(0)) {
            return Err(ImagingError::invalid(format!(
                "JPEG scan script: component {c}'s coefficient {k} is not sent down to bit 0"
            )));
        }
    }
    Ok(out)
}

/// The scans of the file.
fn scans(frame: &Frame, color: JpegColor, progressive: bool) -> Vec<ScanJob> {
    let all: Vec<usize> = (0..frame.comps.len()).collect();
    if !progressive {
        return vec![ScanJob { comps: all, kind: Kind::Sequential }];
    }
    let one = |c: usize, kind: Kind| ScanJob { comps: vec![c], kind };
    let mut s = vec![ScanJob { comps: all.clone(), kind: Kind::DcFirst(1) }];
    if color == JpegColor::YCbCr {
        s.push(one(0, Kind::AcFirst(1, 5, 2)));
        s.push(one(2, Kind::AcFirst(1, 63, 1)));
        s.push(one(1, Kind::AcFirst(1, 63, 1)));
        s.push(one(0, Kind::AcFirst(6, 63, 2)));
        s.push(one(0, Kind::AcRefine(1, 63, 1)));
        s.push(ScanJob { comps: all, kind: Kind::DcRefine(0) });
        s.push(one(2, Kind::AcRefine(1, 63, 0)));
        s.push(one(1, Kind::AcRefine(1, 63, 0)));
        s.push(one(0, Kind::AcRefine(1, 63, 0)));
    } else {
        for &c in &all {
            s.push(one(c, Kind::AcFirst(1, 5, 2)));
        }
        for &c in &all {
            s.push(one(c, Kind::AcFirst(6, 63, 2)));
        }
        for &c in &all {
            s.push(one(c, Kind::AcRefine(1, 63, 1)));
        }
        s.push(ScanJob { comps: all.clone(), kind: Kind::DcRefine(0) });
        for &c in &all {
            s.push(one(c, Kind::AcRefine(1, 63, 0)));
        }
    }
    s
}

/// The scan's restart interval in its units (MCUs, or blocks for a scan of one component).
fn interval(frame: &Frame, scan: &ScanJob, r: Restart) -> Result<u32, ImagingError> {
    let per_row = if scan.comps.len() == 1 { frame.comps[scan.comps[0]].cw } else { frame.mcux };
    let ri = match r {
        Restart::None => 0,
        Restart::Mcus(n) => n as u64,
        Restart::Rows(n) => n as u64 * per_row as u64,
    };
    if ri > 0xFFFF {
        return Err(ImagingError::invalid(format!(
            "a restart interval of {ri} MCUs is over the 65 535 a JPEG file can say (use fewer rows)"
        )));
    }
    Ok(ri as u32)
}

/// Which of the four table slots (DC 0, DC 1, AC 0, AC 1) a scan uses.
fn slots(frame: &Frame, scan: &ScanJob) -> [bool; 4] {
    let mut u = [false; 4];
    for &ci in &scan.comps {
        let t = frame.comps[ci].tab;
        match scan.kind {
            Kind::Sequential => {
                u[t] = true;
                u[2 + t] = true;
            }
            Kind::DcFirst(_) => u[t] = true,
            Kind::DcRefine(_) => {}
            Kind::AcFirst(..) | Kind::AcRefine(..) => u[2 + t] = true,
        }
    }
    u
}

/// Walks a scan's blocks in order into `s`, with restart markers every `ri` units.
fn walk<S: Sink>(frame: &Frame, scan: &ScanJob, ri: u32, s: &mut S) {
    let mut st = State::new();
    let ac = 2 + frame.comps[scan.comps[0]].tab;
    let ri = ri as usize;
    let mut unit = 0usize;
    let mut marker = 0u8;
    let mut next = |st: &mut State, s: &mut S| {
        if ri > 0 && unit > 0 && unit.is_multiple_of(ri) {
            st.end_interval(ac, s);
            s.restart(marker);
            marker = marker.wrapping_add(1);
        }
        unit += 1;
    };
    if let [ci] = scan.comps[..] {
        let c = &frame.comps[ci];
        for by in 0..c.ch {
            for bx in 0..c.cw {
                next(&mut st, s);
                st.block(scan.kind, &c.coef[by * c.bw + bx], 0, c.tab, 2 + c.tab, s);
            }
        }
    } else {
        for my in 0..frame.mcuy {
            for mx in 0..frame.mcux {
                next(&mut st, s);
                for (slot, &ci) in scan.comps.iter().enumerate() {
                    let c = &frame.comps[ci];
                    for yy in 0..c.v {
                        for xx in 0..c.h {
                            let b = &c.coef[(my * c.v + yy) * c.bw + mx * c.h + xx];
                            st.block(scan.kind, b, slot, c.tab, 2 + c.tab, s);
                        }
                    }
                }
            }
        }
    }
    st.end_interval(ac, s);
}

pub(super) fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(body);
}

/// A packet without its `<?xpacket ...?>` wrapper (as extended XMP holds it), or the packet as it is.
fn unwrapped(x: &str) -> &str {
    let t = x.trim();
    let Some(rest) = t.strip_prefix("<?xpacket") else { return x };
    let Some(open) = rest.find("?>") else { return x };
    let body = &rest[open + 2..];
    let Some(close) = body.rfind("<?xpacket") else { return x };
    body[..close].trim()
}

/// A main XMP packet holding only the note that points to extended XMP with this GUID.
fn minimal_xmp(guid: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" \
         xmlns:xmpNote=\"http://ns.adobe.com/xmp/note/\" xmpNote:HasExtendedXMP=\"{guid}\"/></rdf:RDF>\
         </x:xmpmeta><?xpacket end=\"w\"?>"
    )
}

/// EXIF data holding only an orientation tag.
fn minimal_exif(o: Orientation) -> Vec<u8> {
    let mut b = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    b.extend_from_slice(&o.exif().to_be_bytes());
    b.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    b
}

/// The metadata segments, in file order, after SOI.
pub(super) fn metadata(
    meta: &ImageMeta,
    color: JpegColor,
    o: &EncodeOptions,
    out: &mut Vec<u8>,
) -> Result<(), ImagingError> {
    let too_long = |what: &str, n: usize, max: usize| {
        ImagingError::invalid(format!("{what} of {n} bytes does not fit in a JPEG segment ({max} at most)"))
    };
    if o.write_jfif && matches!(color, JpegColor::Grey | JpegColor::YCbCr) {
        let fit = |v: u32| v.clamp(1, 0xFFFF) as u16;
        let (unit, x, y) = match &meta.density {
            None => (0, 1, 1),
            Some(d) => match d.unit {
                DensityUnit::Unknown => (0, fit(d.x), fit(d.y)),
                DensityUnit::Inch => (1, fit(d.x), fit(d.y)),
                DensityUnit::Meter => (2, fit((d.x + 50) / 100), fit((d.y + 50) / 100)),
            },
        };
        let mut b = b"JFIF\0\x01\x01".to_vec();
        b.push(unit);
        b.extend_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&y.to_be_bytes());
        b.extend_from_slice(&[0, 0]);
        segment(out, 0xE0, &b);
    }
    if o.write_exif {
        let mut exif = meta.exif.clone();
        if meta.orientation != Orientation::Normal {
            match &mut exif {
                Some(e) => {
                    if let Some((_, pos, big)) = exif_orientation(e) {
                        exif_set_orientation(e, pos, big, meta.orientation);
                    }
                }
                None => exif = Some(minimal_exif(meta.orientation)),
            }
        }
        if let Some(e) = exif {
            if e.len() > SEGMENT - 6 {
                return Err(too_long("EXIF data", e.len(), SEGMENT - 6));
            }
            segment(out, 0xE1, &[b"Exif\0\0".as_slice(), &e].concat());
        }
    }
    let xmp = meta.text.iter().find(|t| t.key == XMP_KEY).filter(|_| o.write_xmp);
    let ext_entry = meta.text.iter().find(|t| t.key == XMP_EXT_KEY).filter(|_| o.write_xmp);
    let max = SEGMENT - XMP_ID.len();
    // the main packet and the extended XMP, when there is any
    let (main, ext): (Option<Cow<str>>, Option<Cow<str>>) = match (xmp, ext_entry) {
        (Some(t), None) if t.value.len() <= max => (Some(Cow::Borrowed(t.value.as_str())), None),
        // too long for one segment: the packet goes into extended XMP, a minimal main packet points to it
        (Some(t), None) => {
            let ext = unwrapped(&t.value);
            (Some(Cow::Owned(minimal_xmp(&super::super::md5::hex_upper(ext.as_bytes())))), Some(Cow::Borrowed(ext)))
        }
        (m, Some(e)) => {
            let guid = super::super::md5::hex_upper(e.value.as_bytes());
            let main = match m {
                None => minimal_xmp(&guid),
                Some(t) => match extended_guid(&t.value) {
                    Some((at, _)) => format!("{}{guid}{}", &t.value[..at], &t.value[at + 32..]),
                    None => {
                        return Err(ImagingError::invalid(
                            "extended XMP needs the main XMP packet's xmpNote:HasExtendedXMP (or no main packet)",
                        ))
                    }
                },
            };
            (Some(Cow::Owned(main)), Some(Cow::Borrowed(e.value.as_str())))
        }
        (None, None) => (None, None),
    };
    if let Some(m) = &main {
        if m.len() > max {
            return Err(too_long("the main XMP packet", m.len(), max));
        }
        segment(out, 0xE1, &[XMP_ID, m.as_bytes()].concat());
    }
    if let Some(e) = &ext {
        let guid = super::super::md5::hex_upper(e.as_bytes());
        let full = u32::try_from(e.len())
            .map_err(|_| ImagingError::invalid(format!("extended XMP of {} bytes is over 4 GiB", e.len())))?;
        for (i, part) in e.as_bytes().chunks(SEGMENT - XMP_EXT_HEAD).enumerate() {
            let mut b = Vec::with_capacity(XMP_EXT_HEAD + part.len());
            b.extend_from_slice(XMP_EXT_ID);
            b.extend_from_slice(guid.as_bytes());
            b.extend_from_slice(&full.to_be_bytes());
            b.extend_from_slice(&((i * (SEGMENT - XMP_EXT_HEAD)) as u32).to_be_bytes());
            b.extend_from_slice(part);
            segment(out, 0xE1, &b);
        }
    }
    if let Some(p) = meta.icc.as_ref().filter(|p| o.write_icc && !p.data.is_empty()) {
        let max = SEGMENT - 14;
        let n = p.data.len().div_ceil(max);
        if n > 255 {
            return Err(ImagingError::invalid(format!(
                "an ICC profile of {} bytes needs {n} JPEG segments (255 at most)",
                p.data.len()
            )));
        }
        for (i, part) in p.data.chunks(max).enumerate() {
            let mut b = b"ICC_PROFILE\0".to_vec();
            b.extend_from_slice(&[i as u8 + 1, n as u8]);
            b.extend_from_slice(part);
            segment(out, 0xE2, &b);
        }
    }
    let transform = match color {
        JpegColor::Rgb | JpegColor::Cmyk => Some(0),
        JpegColor::Ycck => Some(2),
        _ => None,
    };
    if let Some(t) = transform {
        segment(out, 0xEE, &[b'A', b'd', b'o', b'b', b'e', 0, 100, 0, 0, 0, 0, t]);
    }
    if o.write_segments {
        for s in &meta.jpeg_segments {
            let d = &s.data;
            let ours = match s.marker {
                0xE0 => d.starts_with(b"JFIF\0") || d.starts_with(b"JFXX\0"),
                0xE1 => {
                    d.starts_with(b"Exif\0")
                        || (main.is_some() && d.starts_with(XMP_ID))
                        || (ext.is_some() && d.starts_with(XMP_EXT_ID))
                }
                0xE2 => d.starts_with(b"ICC_PROFILE\0"),
                0xEE => d.starts_with(b"Adobe"),
                0xE3..=0xED | 0xEF => false,
                _ => true, // not an application segment: never written
            };
            if ours {
                continue;
            }
            if d.len() > SEGMENT {
                return Err(too_long(&format!("an APP{} segment", s.marker - 0xE0), d.len(), SEGMENT));
            }
            segment(out, s.marker, d);
        }
    }
    if o.write_comments {
        for t in meta.text.iter().filter(|t| t.key == "Comment") {
            let mut rest = t.value.as_str();
            loop {
                let mut cut = rest.len().min(SEGMENT);
                while !rest.is_char_boundary(cut) {
                    cut -= 1;
                }
                segment(out, 0xFE, &rest.as_bytes()[..cut]);
                rest = &rest[cut..];
                if rest.is_empty() {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Writes a JPEG file (see [`super::encode`]).
pub(crate) fn encode(r: &Raster, meta: &ImageMeta, o: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    check_options(o)?;
    let (w, h) = (r.width(), r.height());
    if w == 0 || h == 0 {
        return Err(ImagingError::invalid(format!("a JPEG image cannot be empty ({w} x {h})")));
    }
    if w > 0xFFFF || h > 0xFFFF {
        return Err(ImagingError::invalid(format!(
            "a JPEG image is at most 65 535 x 65 535 pixels; this one is {w} x {h}"
        )));
    }
    if let Some(l) = o.lossless {
        return super::encode_ll::encode(r, meta, o, l);
    }
    let color = color_for(r, o);
    let twelve = o.precision == 12;
    let src = source(r, color, o.alpha, twelve)?;
    let mut frame = layout(w as usize, h as usize, color, o.subsampling);
    let q = tables(o);
    let runner = Runner::new(o.threads);
    if twelve {
        frame.precision = 12;
        coefficients::<u16>(Region::whole(&src), color, &mut frame, &q, &runner)?;
    } else {
        coefficients::<u8>(Region::whole(&src), color, &mut frame, &q, &runner)?;
    }
    drop(src);
    let scans = match &o.scans {
        Some(given) => script(&frame, given.scans())?,
        None => scans(&frame, color, o.progressive),
    };
    let optimize = o.optimize || o.progressive || twelve;

    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]);
    metadata(meta, color, o, &mut out)?;
    dqt(&frame, &q, &mut out);
    let arith = o.coding == Coding::Arithmetic;
    let marker = match (arith, o.progressive, twelve) {
        (true, true, _) => 0xCA,
        (true, false, _) => 0xC9,
        (false, true, _) => 0xC2,
        (false, false, true) => 0xC1,
        (false, false, false) => 0xC0,
    };
    sof(&frame, marker, &mut out);
    if arith {
        let mut last_ri = 0u32;
        for scan in &scans {
            let ri = interval(&frame, scan, o.restart)?;
            if ri != last_ri {
                segment(&mut out, 0xDD, &(ri as u16).to_be_bytes());
                last_ri = ri;
            }
            sos(&frame, scan, &mut out);
            walk_arith(&frame, scan, ri, &mut out);
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        return Ok(out);
    }

    let standard =
        [Table::standard(false, 0), Table::standard(false, 1), Table::standard(true, 0), Table::standard(true, 1)];
    let mut last_ri = 0u32;
    for scan in &scans {
        let ri = interval(&frame, scan, o.restart)?;
        let used = slots(&frame, scan);
        let built: [Option<Table>; 4] = if optimize {
            let mut c = Counter::new();
            walk(&frame, scan, ri, &mut c);
            let f = &c.freq;
            [0, 1, 2, 3].map(|t| used[t].then(|| Table::optimal(&f[t])))
        } else {
            [None, None, None, None]
        };
        let tabs: [Option<&Table>; 4] =
            [0, 1, 2, 3].map(|t| if !used[t] { None } else { built[t].as_ref().or(Some(&standard[t])) });
        dht(&tabs, &mut out);
        if ri != last_ri {
            segment(&mut out, 0xDD, &(ri as u16).to_be_bytes());
            last_ri = ri;
        }
        sos(&frame, scan, &mut out);
        let mut wr = Writer::new(&mut out, tabs);
        walk(&frame, scan, ri, &mut wr);
        wr.flush();
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

/// Arithmetic-codes a scan's blocks in order into `out`, with restart markers every `ri` units (the coder flushed
/// and its statistics reset before each, as the decoder expects).
fn walk_arith(frame: &Frame, scan: &ScanJob, ri: u32, out: &mut Vec<u8>) {
    let mut w = ArithWriter::new(out);
    let mut pred = [0i32; 4];
    let mut ctx = [0u8; 4];
    let ri = ri as usize;
    let mut unit = 0usize;
    let mut marker = 0u8;
    let mut next = |w: &mut ArithWriter, pred: &mut [i32; 4], ctx: &mut [u8; 4]| {
        if ri > 0 && unit > 0 && unit.is_multiple_of(ri) {
            w.finish();
            w.out().extend_from_slice(&[0xFF, 0xD0 + (marker & 7)]);
            marker = marker.wrapping_add(1);
            *pred = [0; 4];
            *ctx = [0; 4];
        }
        unit += 1;
    };
    let block =
        |w: &mut ArithWriter, b: &[i16; 64], slot: usize, tab: usize, pred: &mut [i32; 4], ctx: &mut [u8; 4]| {
            let (dcb, acb) = (dc_base(tab), ac_base(tab));
            let shifted = |c: i16, al: u8| {
                let m = (c.unsigned_abs() >> al) as i32;
                if c < 0 {
                    -m
                } else {
                    m
                }
            };
            match scan.kind {
                Kind::Sequential => {
                    let v = b[0] as i32;
                    w.dc_diff(dcb, &mut ctx[slot], v - pred[slot]);
                    pred[slot] = v;
                    w.ac_first(acb, (1, 63), |k| b[k] as i32);
                }
                Kind::DcFirst(al) => {
                    let v = (b[0] as i32) >> al;
                    w.dc_diff(dcb, &mut ctx[slot], v - pred[slot]);
                    pred[slot] = v;
                }
                Kind::DcRefine(al) => w.fixed(((b[0] as i32) >> al) & 1 == 1),
                Kind::AcFirst(ss, se, al) => w.ac_first(acb, (ss, se), |k| shifted(b[k], al)),
                Kind::AcRefine(ss, se, al) => w.ac_refine(acb, b, (ss, se, al)),
            }
        };
    if let [ci] = scan.comps[..] {
        let c = &frame.comps[ci];
        for by in 0..c.ch {
            for bx in 0..c.cw {
                next(&mut w, &mut pred, &mut ctx);
                block(&mut w, &c.coef[by * c.bw + bx], 0, c.tab, &mut pred, &mut ctx);
            }
        }
    } else {
        for my in 0..frame.mcuy {
            for mx in 0..frame.mcux {
                next(&mut w, &mut pred, &mut ctx);
                for (slot, &ci) in scan.comps.iter().enumerate() {
                    let c = &frame.comps[ci];
                    for yy in 0..c.v {
                        for xx in 0..c.h {
                            let b = &c.coef[(my * c.v + yy) * c.bw + mx * c.h + xx];
                            block(&mut w, b, slot, c.tab, &mut pred, &mut ctx);
                        }
                    }
                }
            }
        }
    }
    w.finish();
}

/// The DQT segment: table 0, and table 1 when a component uses it; a table with a value over 255 in 16 bits.
fn dqt(frame: &Frame, q: &[[u16; 64]; 2], out: &mut Vec<u8>) {
    let chroma = frame.comps.iter().any(|c| c.tab == 1);
    let mut b = Vec::new();
    for (i, t) in q.iter().enumerate().take(if chroma { 2 } else { 1 }) {
        if t.iter().any(|&v| v > 255) {
            b.push(0x10 | i as u8);
            b.extend(ZIGZAG.iter().flat_map(|&n| t[n as usize].to_be_bytes()));
        } else {
            b.push(i as u8);
            b.extend(ZIGZAG.iter().map(|&n| t[n as usize] as u8));
        }
    }
    segment(out, 0xDB, &b);
}

/// The frame header with marker `marker` (SOF0, SOF2, ...).
fn sof(frame: &Frame, marker: u8, out: &mut Vec<u8>) {
    let mut b = vec![frame.precision];
    b.extend_from_slice(&(frame.height as u16).to_be_bytes());
    b.extend_from_slice(&(frame.width as u16).to_be_bytes());
    b.push(frame.comps.len() as u8);
    for c in &frame.comps {
        b.extend_from_slice(&[c.id, ((c.h as u8) << 4) | c.v as u8, c.tab as u8]);
    }
    segment(out, marker, &b);
}

/// One DHT segment with the tables given (DC 0, DC 1, AC 0, AC 1), or nothing when there are none.
fn dht(tabs: &[Option<&Table>; 4], out: &mut Vec<u8>) {
    if tabs.iter().any(Option::is_some) {
        let mut b = Vec::new();
        for (t, tb) in tabs.iter().enumerate() {
            if let Some(tb) = tb {
                tb.dht((t / 2) as u8, (t % 2) as u8, &mut b);
            }
        }
        segment(out, 0xC4, &b);
    }
}

/// The scan header.
fn sos(frame: &Frame, scan: &ScanJob, out: &mut Vec<u8>) {
    let (ss, se, ah, al) = match scan.kind {
        Kind::Sequential => (0, 63, 0, 0),
        Kind::DcFirst(al) => (0, 0, 0, al),
        Kind::DcRefine(al) => (0, 0, al + 1, al),
        Kind::AcFirst(ss, se, al) => (ss, se, 0, al),
        Kind::AcRefine(ss, se, al) => (ss, se, al + 1, al),
    };
    let mut sos = vec![scan.comps.len() as u8];
    for &ci in &scan.comps {
        let c = &frame.comps[ci];
        let (td, ta) = match scan.kind {
            Kind::Sequential => (c.tab, c.tab),
            Kind::DcFirst(_) | Kind::DcRefine(_) => (c.tab, 0),
            _ => (0, c.tab),
        };
        sos.extend_from_slice(&[c.id, ((td as u8) << 4) | ta as u8]);
    }
    sos.extend_from_slice(&[ss, se, (ah << 4) | al]);
    segment(out, 0xDA, &sos);
}

/// A page of JPEG data cut into units with shared tables, as TIFF stores it (compression 7): each strip or tile is
/// an abbreviated stream (no tables), the tables go in one stream of their own (the JPEGTables tag). Baseline,
/// one interleaved scan, no restarts, no metadata; CMYK ink stored as it is (no Adobe segment).
pub(crate) struct Page {
    src: Raster,
    color: JpegColor,
    q: [[u16; 64]; 2],
    sub: Subsampling,
    optimize: bool,
    /// A frame of the page's components (for the tables and the scan header).
    shape: Frame,
}

/// One unit's quantized coefficients.
pub(crate) struct Unit(Frame);

/// Symbol counts for the four Huffman table slots (DC 0, DC 1, AC 0, AC 1).
pub(crate) struct Counts(Counter);

impl Page {
    /// The page's samples for `color` (never YCCK), with the options' tables, subsampling, alpha and `optimize`
    /// (the other options are not used).
    pub(crate) fn new(r: &Raster, color: JpegColor, o: &EncodeOptions) -> Result<Page, ImagingError> {
        check_options(o)?;
        let src = source(r, color, o.alpha, false)?;
        let shape = layout(1, 1, color, o.subsampling);
        Ok(Page { src, color, q: tables(o), sub: o.subsampling, optimize: o.optimize || o.progressive, shape })
    }

    /// The width and height of an MCU in pixels.
    pub(crate) fn mcu(&self) -> (u32, u32) {
        (8 * self.shape.hmax as u32, 8 * self.shape.vmax as u32)
    }

    /// Whether the tables are built from the units' counts.
    pub(crate) fn optimizes(&self) -> bool {
        self.optimize
    }

    /// The number of components.
    pub(crate) fn components(&self) -> usize {
        self.shape.comps.len()
    }

    /// The coefficients of a unit whose frame is `fw` x `fh` pixels from (`x0`, `y0`); pixels past the page's
    /// right and bottom edges repeat its last column and row.
    pub(crate) fn unit(&self, x0: u32, y0: u32, fw: u32, fh: u32) -> Result<Unit, ImagingError> {
        let (w, h) = (self.src.width(), self.src.height());
        let reg = Region {
            raster: &self.src,
            x0,
            y0,
            w: fw.min(w - x0) as usize,
            h: fh.min(h - y0) as usize,
            inverted: false,
        };
        let mut frame = layout(fw as usize, fh as usize, self.color, self.sub);
        coefficients::<u8>(reg, self.color, &mut frame, &self.q, &Runner::new(1))?;
        Ok(Unit(frame))
    }

    /// The unit's symbol counts.
    pub(crate) fn count(&self, u: &Unit) -> Counts {
        let mut c = Counter::new();
        walk(&u.0, &self.scan(), 0, &mut c);
        Counts(c)
    }

    fn scan(&self) -> ScanJob {
        ScanJob { comps: (0..self.shape.comps.len()).collect(), kind: Kind::Sequential }
    }

    /// The Huffman tables of every unit: built from the summed counts when optimizing, else the standard's.
    pub(crate) fn tables<'c>(&self, counts: impl Iterator<Item = &'c Counts>) -> [Option<Table>; 4] {
        let used = slots(&self.shape, &self.scan());
        if self.optimize {
            let mut f = [[0u64; 256]; 4];
            for c in counts {
                for (a, b) in f.iter_mut().zip(&c.0.freq) {
                    for (x, y) in a.iter_mut().zip(b) {
                        *x += y;
                    }
                }
            }
            [0, 1, 2, 3].map(|t| used[t].then(|| Table::optimal(&f[t])))
        } else {
            [0, 1, 2, 3].map(|t| used[t].then(|| Table::standard(t >= 2, t % 2)))
        }
    }

    /// The tables stream: SOI, DQT, DHT, EOI.
    pub(crate) fn tables_stream(&self, tabs: &[Option<Table>; 4]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        dqt(&self.shape, &self.q, &mut out);
        dht(&[0, 1, 2, 3].map(|t| tabs[t].as_ref()), &mut out);
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    /// A unit's abbreviated stream: SOI, SOF0, SOS, the coded data, EOI.
    pub(crate) fn stream(&self, u: &Unit, tabs: &[Option<Table>; 4]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        sof(&u.0, 0xC0, &mut out);
        let scan = self.scan();
        sos(&u.0, &scan, &mut out);
        let mut wr = Writer::new(&mut out, [0, 1, 2, 3].map(|t| tabs[t].as_ref()));
        walk(&u.0, &scan, 0, &mut wr);
        wr.flush();
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The float DCT of the same block, times 2^17.
    fn float_dct(px: &[i32; 64]) -> [f64; 64] {
        let mut out = [0.0; 64];
        for v in 0..8 {
            for u in 0..8 {
                let cu = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                let cv = if v == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                let mut s = 0.0;
                for y in 0..8 {
                    for x in 0..8 {
                        s += px[y * 8 + x] as f64
                            * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()
                            * ((2 * y + 1) as f64 * v as f64 * std::f64::consts::PI / 16.0).cos();
                    }
                }
                out[v * 8 + u] = cu * cv / 4.0 * s * 131072.0;
            }
        }
        out
    }

    #[test]
    fn fdct_is_close_to_the_float_dct() {
        let mut seed = 12345u32;
        let mut worst = 0.0f64;
        for round in 0..400 {
            let mut px = [0i32; 64];
            for (i, p) in px.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                *p = match round % 4 {
                    0 => (seed >> 24) as i32 - 128,
                    1 => {
                        if (i + i / 8).is_multiple_of(2) {
                            127
                        } else {
                            -128
                        }
                    }
                    2 => (i as i32 * 4) - 128,
                    _ => {
                        if round % 8 == 3 {
                            -128
                        } else {
                            127
                        }
                    }
                };
            }
            let a = fdct(&px);
            let b = float_dct(&px);
            for (x, y) in a.iter().zip(&b) {
                worst = worst.max((*x as f64 - y).abs() / 131072.0);
            }
        }
        assert!(worst < 0.25, "worst coefficient error {worst}");
    }

    #[test]
    fn colour_conversion_keeps_grey_neutral() {
        for g in 0..=255u8 {
            assert_eq!((luma(g, g, g), cb(g, g, g), cr(g, g, g)), (g, 128, 128));
        }
        assert_eq!((cb(0, 0, 255), cr(255, 0, 0), cb(255, 255, 0), cr(0, 255, 255)), (255, 255, 0, 0));
    }

    #[test]
    fn quality_scaling() {
        assert_eq!(scaled(&LUMA, 50, 255), LUMA);
        assert_eq!(scaled(&LUMA, 100, 255), [1; 64]);
        assert!(scaled(&CHROMA, 1, 255).iter().all(|&v| v == 255));
        assert_eq!(scaled(&LUMA, 75, 255)[0], 8);
        // 12-bit files keep the larger values, as libjpeg does without forced baseline
        assert_eq!(scaled(&CHROMA, 1, 32767)[63], 4950);
    }
}
