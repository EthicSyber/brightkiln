//! JPEG reading into a [`Raster`] plus its [`ImageMeta`], and writing baseline and progressive files, written
//! in-house.
//!
//! Every process of the standard except the hierarchical one is read, each Huffman- or arithmetic-coded
//! ([`Process`], [`Coding`]): sequential (baseline and extended, 8 or 12 bits), progressive (8 or 12 bits) and
//! lossless (2 to 16 bits). Files have 1 (grey), 3 (YCbCr or RGB) or 4 (CMYK or YCCK) components with any sampling
//! factors from 1 to 4, ratios that are not whole numbers included ([`JpegColor`] says how the colour is decided).
//! Decoding uses integer arithmetic only, so every machine gives the same pixels, and so does every way of
//! running it: the whole file at once or in pieces of any size, on one thread or many.
//!
//! # Reading
//!
//! [`decode`] reads a whole file and [`decode_reader`] reads from an [`io::Read`](std::io::Read); both give a
//! [`Decoded`] with the raster, its metadata, the [`JpegHeader`], warnings and the count of bytes after the end.
//! [`JpegDecoder`] takes the file a piece at a time ([`feed`](JpegDecoder::feed), then
//! [`finish`](JpegDecoder::finish)): the entropy-coded data is read as it arrives, and
//! [`snapshot`](JpegDecoder::snapshot) renders the image decoded so far, for previews. [`probe`] reads only the
//! headers. [`DecodeOptions`] holds every choice, with [`Limits`] for untrusted files.
//!
//! ```
//! use brightkiln::imaging::{jpeg, Mode};
//! # fn tiny(w: u16, h: u16) -> Vec<u8> {
//! #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
//! #     f.extend([1u8; 64]);
//! #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
//! #     for class in [0x00u8, 0x10] {
//! #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
//! #         f.extend([0u8; 16]);
//! #     }
//! #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
//! #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
//! #     let mut data = vec![0u8; bits.div_ceil(8)];
//! #     if bits % 8 != 0 {
//! #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
//! #     }
//! #     f.extend(data);
//! #     f.extend([0xFF, 0xD9]);
//! #     f
//! # }
//! // `tiny` builds a small mid-grey file
//! let file = tiny(20, 10);
//! let d = jpeg::decode(&file, &jpeg::DecodeOptions::default()).unwrap();
//! assert_eq!((d.raster.width(), d.raster.height()), (20, 10));
//! assert_eq!(d.raster.format().mode, Mode::Grey);
//! assert_eq!(d.raster.to_bytes()[0], 128);
//! assert!(d.warnings.is_empty());
//! ```
//!
//! # Output
//!
//! Output is grey or RGB, or ink for four-component files ([`CmykOutput`]), 8-bit for files of up to 8 bits per
//! sample and 16-bit for deeper ones, each sample widened by repeating its bits (a 12-bit value `v` becomes
//! `v << 4 | v >> 8`); [`ImageMeta::significant_bits`] says how many bits are real when that is not the whole
//! depth. Colour components stored at lower resolution are brought to full size by linear interpolation with exact
//! integer weights, or by repeating samples ([`Upsampling`]); YCbCr becomes RGB with 16-bit fractions.
//! [`DecodeOptions::scale`] decodes at a half, a quarter or an eighth of the size for a fraction of the work
//! ([`Scale`]); lossless files always come out at full size. The EXIF orientation is applied unless
//! [`DecodeOptions::apply_orientation`] is off.
//!
//! The metadata kept: JFIF or EXIF density, EXIF, an ICC profile reassembled from its chunks, XMP as text, extended
//! XMP (XMP part 3: the chunks whose GUID the main packet's `xmpNote:HasExtendedXMP` gives, complete and with that
//! MD5) as the text entry `XML:com.adobe.xmp.extended`, comments, and other application segments (extended XMP
//! that does not check out included) in [`ImageMeta::jpeg_segments`].
//!
//! # Processes
//!
//! A progressive file's scans may come in any order the standard allows, and it decodes to exactly the pixels of
//! its sequential twin (the same coefficients coded in one scan). [`JpegDecoder::scans_done`] says how many scans
//! have been read, so a viewer can show a snapshot after each; [`DecodeOptions::max_scans`] guards against files
//! made of a great many tiny scans. At [`Scale::Eighth`] a progressive file's first scan already gives the final
//! image, a nearly free preview.
//!
//! Lossless files (prediction coding) with any of the seven predictors and any point transform decode exactly:
//! each sample comes out as coded, shifted left by the point transform.
//!
//! ```
//! use brightkiln::imaging::jpeg::{self, Process};
//! // a 4 x 2 lossless grey file: 8-bit samples, predictor 1, point transform 1, every difference zero
//! let mut f = vec![0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 8, 0, 2, 0, 4, 1, 1, 0x11, 0];
//! f.extend([0xFF, 0xC4, 0, 20, 0x00, 1]);
//! f.extend([0u8; 15]);
//! f.push(0); // the one symbol: difference category 0, coded as a single 0 bit
//! f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0x00, 1, 0, 1, 0x00, 0xFF, 0xD9]);
//! let d = jpeg::decode(&f, &jpeg::DecodeOptions::default()).unwrap();
//! assert_eq!(d.header.process, Process::Lossless);
//! assert_eq!(d.raster.to_bytes(), vec![128; 8]); // the first sample is predicted as 64, then shifted left by 1
//! assert_eq!(d.meta.significant_bits, Some([7, 7, 7, 0]));
//! ```
//!
//! Arithmetic-coded files of every process decode to exactly the pixels of their Huffman-coded twins (the same
//! coefficients or samples). DAC segments set the coding models' conditioning (the bounds L and U for DC
//! differences, Kx for AC coefficients, per table); a file that gives none gets the defaults 0, 1 and 5.
//! Arithmetic coding supplies zeros once its data reaches a marker, so data that is simply missing before a marker
//! cannot be told from data an encoder left out on purpose: lost bytes inside an interval show only as wrong
//! pixels, while a restart marker out of order or a file that ends inside the data is damage (below).
//!
//! ```
//! use brightkiln::imaging::jpeg::{self, Coding};
//! // an 8 x 8 arithmetic-coded grey file: every quantizer 1, one block whose DC coefficient is 16
//! let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
//! f.extend([1u8; 64]);
//! f.extend([0xFF, 0xC9, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0]);
//! f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0x00, 0, 63, 0]);
//! f.extend([0xD1, 0x20, 0xFF, 0xD9]); // the coded difference +16 and an end of block, then the end of the image
//! let d = jpeg::decode(&f, &jpeg::DecodeOptions::default()).unwrap();
//! assert_eq!(d.header.coding, Coding::Arithmetic);
//! assert_eq!(d.raster.to_bytes(), vec![130; 64]); // 128 + 16 / 8
//! ```
//!
//! A frame header may give a height of zero and leave it to a DNL marker after the first scan; such files are
//! read as they arrive (the first scan's rows grow as they come, within the limits), and the header and
//! [`JpegDecoder::snapshot`] wait for the height: the header says 0 and the snapshot is `None` until then. A
//! missing or wrong DNL marker is damage: an error, or with [`DecodeOptions::allow_partial`] a warning, keeping the
//! rows that were decoded (rows the marker adds beyond them are mid grey). Arithmetic-coded data cannot show where
//! its rows end, so an arithmetic-coded first scan is buffered until the marker after it arrives: a DNL marker
//! decides how many rows the data holds (bytes left unread before it are junk; rows past the data come from the
//! zeros the coder supplies), and with any other marker the scan ends at the first row start where the data has
//! reached it.
//!
//! # Damage
//!
//! Damage inside the image data (bad Huffman codes, missing or out-of-order restart markers, data that ends early)
//! is an error, unless [`DecodeOptions::allow_partial`] is set: then decoding skips to the next restart marker
//! (blocks it could not read are left mid grey, as are lossless samples) and records a warning. Damage outside the
//! image (junk between segments, a missing end marker, bad metadata segments, data after the end) is a warning, or
//! an error with [`DecodeOptions::strict`]. Every error and warning gives the byte where it was found.
//!
//! # Writing
//!
//! [`encode`] writes sequential or progressive files ([`EncodeOptions`]), 8 bits per sample (baseline) or 12
//! ([`EncodeOptions::precision`], the extended process), and lossless files of 2 to 16 bits
//! ([`EncodeOptions::lossless`], [`Lossless`]: any of the seven predictors and a point transform, grey, RGB or CMYK
//! coded exactly), each with Huffman or arithmetic coding ([`EncodeOptions::coding`]); progressive files follow a
//! built-in script or one of the caller's ([`ScanScript`]). DCT-based files are grey, YCbCr (with [`Subsampling`] of the chroma), RGB, CMYK or YCCK
//! ([`JpegColor`]), the quantization from a quality or from [`QuantTables`], optimized or standard Huffman tables,
//! and [`Restart`] markers. Rasters of other depths, float samples or linear light are converted to 8-bit sRGB
//! first (16-bit for 12-bit files and lossless files over 8 bits); palettes are expanded; alpha is flattened,
//! dropped or refused ([`AlphaFill`]). The colour conversion, chroma reduction, forward DCT and quantization use
//! integers only and are cut into fixed bands, so the file is the same on every machine and for any number of
//! threads. The metadata written: JFIF density, EXIF (with the orientation), XMP, the
//! ICC profile (split over APP2 segments), comments, and the other application segments kept from a JPEG file.
//!
//! ```
//! use brightkiln::imaging::{jpeg, ImageMeta, PixelFormat, Raster};
//! let mut img = Raster::new(32, 16, PixelFormat::RGB8).unwrap();
//! img.fill([0.2, 0.4, 0.6, 1.0]);
//! let file = jpeg::encode(&img, &ImageMeta::default(), &jpeg::EncodeOptions::default()).unwrap();
//! let back = jpeg::decode(&file, &jpeg::DecodeOptions::default()).unwrap();
//! assert_eq!(back.header.process, jpeg::Process::Baseline);
//! let px = back.raster.get_pixel(5, 5).unwrap();
//! assert!((px[2] - 0.6).abs() < 0.02); // a flat colour comes back within a level or two
//! let prog = jpeg::EncodeOptions { progressive: true, ..Default::default() };
//! let p = jpeg::decode(&jpeg::encode(&img, &ImageMeta::default(), &prog).unwrap(), &Default::default()).unwrap();
//! assert_eq!(p.raster, back.raster); // the same coefficients, the same pixels
//! ```
//!
//! # Threads
//!
//! Rendering (the inverse transforms, upsampling, colour conversion and writing the raster, at any scale, and
//! lossless output) runs on [`DecodeOptions::threads`] threads, one per core by default, in both
//! [`finish`](JpegDecoder::finish) and [`snapshot`](JpegDecoder::snapshot). The work is cut into fixed bands of
//! block rows and the raster's tiles, never by thread count, so the pixels are the same for every count; small
//! images use one thread. Reading the entropy-coded data stays on the caller's thread, as the data arrives.
//! [`JpegDecoder::with_cancel`] lets another thread stop a decode
//! ([`ErrorKind::Cancelled`](super::ErrorKind::Cancelled)).
//!
//! ```
//! use brightkiln::imaging::jpeg::{self, DecodeOptions, JpegDecoder};
//! # fn tiny(w: u16, h: u16) -> Vec<u8> {
//! #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
//! #     f.extend([1u8; 64]);
//! #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
//! #     for class in [0x00u8, 0x10] {
//! #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
//! #         f.extend([0u8; 16]);
//! #     }
//! #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
//! #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
//! #     let mut data = vec![0u8; bits.div_ceil(8)];
//! #     if bits % 8 != 0 {
//! #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
//! #     }
//! #     f.extend(data);
//! #     f.extend([0xFF, 0xD9]);
//! #     f
//! # }
//! let file = tiny(640, 480);
//! // one thread or one per core (the default): the same pixels
//! let one = jpeg::decode(&file, &DecodeOptions { threads: 1, ..DecodeOptions::default() }).unwrap();
//! let all = jpeg::decode(&file, &DecodeOptions::default()).unwrap();
//! assert_eq!(one.raster, all.raster);
//! // the same file in pieces, as it arrives over a network, with a preview half way
//! let mut d = JpegDecoder::new(&DecodeOptions::default());
//! for (i, piece) in file.chunks(100).enumerate() {
//!     d.feed(piece).unwrap();
//!     if i == file.len() / 200 {
//!         assert!(d.snapshot().unwrap().is_some());
//!     }
//! }
//! assert_eq!(d.finish().unwrap().raster, all.raster);
//! ```

mod arith;
mod arith_enc;
mod bits;
mod decode;
mod encode;
mod encode_ll;
mod entropy;
mod huffman;
mod idct;
pub(crate) mod meta;
mod render;

pub use decode::JpegDecoder;
pub(crate) use encode::{check_options, Page};
pub use encode::{AlphaFill, EncodeOptions, Lossless, QuantTables, Restart, Scan, ScanScript, Subsampling};

use super::{ImageMeta, ImagingError, Limits, Raster};
use std::io::Read;

/// How the image data is organised (from the frame header's marker).
///
/// ```
/// use brightkiln::imaging::jpeg::Process;
/// assert_ne!(Process::Baseline, Process::Progressive);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Process {
    /// Sequential DCT, 8-bit, at most two tables of each kind (the most common kind of file).
    Baseline,
    /// Sequential DCT, 8 or 12-bit.
    Extended,
    /// Progressive DCT: the image is refined over several scans.
    Progressive,
    /// Lossless prediction coding.
    Lossless,
}

/// How the image data is entropy-coded.
///
/// ```
/// use brightkiln::imaging::jpeg::Coding;
/// assert_ne!(Coding::Huffman, Coding::Arithmetic);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Coding {
    /// Huffman coding.
    #[default]
    Huffman,
    /// Arithmetic coding.
    Arithmetic,
}

/// What the file's components hold.
///
/// One component is grey. Three are YCbCr unless an APP14 colour-transform segment says 0 (RGB), or there is no
/// JFIF or APP14 segment and the component ids are 'R', 'G' and 'B'. Four are CMYK, or YCCK when the APP14
/// segment's transform is 2.
///
/// ```
/// use brightkiln::imaging::jpeg::JpegColor;
/// assert_ne!(JpegColor::Cmyk, JpegColor::Ycck);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JpegColor {
    /// One grey component.
    Grey,
    /// Luma and two colour differences.
    YCbCr,
    /// Red, green and blue.
    Rgb,
    /// Cyan, magenta, yellow and black ink.
    Cmyk,
    /// Luma, two colour differences and black ink.
    Ycck,
}

/// One component of the frame.
///
/// ```
/// use brightkiln::imaging::jpeg::Component;
/// let c = Component { id: 1, h: 2, v: 2, quant_table: 0 };
/// assert_eq!(c.h * c.v, 4);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Component {
    /// The component's id.
    pub id: u8,
    /// Horizontal sampling factor (1 to 4).
    pub h: u8,
    /// Vertical sampling factor (1 to 4).
    pub v: u8,
    /// The quantization table it uses (0 to 3).
    pub quant_table: u8,
}

/// What a JPEG file's headers say.
///
/// ```
/// use brightkiln::imaging::jpeg::{self, Coding, JpegColor, Process};
/// # fn tiny(w: u16, h: u16) -> Vec<u8> {
/// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
/// #     f.extend([1u8; 64]);
/// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
/// #     for class in [0x00u8, 0x10] {
/// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
/// #         f.extend([0u8; 16]);
/// #     }
/// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
/// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
/// #     let mut data = vec![0u8; bits.div_ceil(8)];
/// #     if bits % 8 != 0 {
/// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
/// #     }
/// #     f.extend(data);
/// #     f.extend([0xFF, 0xD9]);
/// #     f
/// # }
/// let h = jpeg::probe(&tiny(64, 48)).unwrap();
/// assert_eq!((h.width, h.height, h.precision), (64, 48, 8));
/// assert_eq!((h.process, h.coding, h.color), (Process::Baseline, Coding::Huffman, JpegColor::Grey));
/// assert_eq!(h.components.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JpegHeader {
    /// Width in pixels, as stored (before any orientation).
    pub width: u32,
    /// Height in pixels, as stored.
    pub height: u32,
    /// Bits per sample: 8 or 12 for DCT-based files, 2 to 16 for lossless ones.
    pub precision: u8,
    /// How the image data is organised.
    pub process: Process,
    /// How it is entropy-coded.
    pub coding: Coding,
    /// What the components hold.
    pub color: JpegColor,
    /// The components in frame order.
    pub components: Vec<Component>,
    /// MCUs between restart markers in the first scan (0 when there are none).
    pub restart_interval: u16,
    /// Whether the file has a JFIF segment.
    pub jfif: bool,
    /// The transform of an APP14 colour-transform segment (0 none, 1 YCbCr, 2 YCCK), when there is one.
    pub color_transform: Option<u8>,
}

/// What to give for four-component (CMYK and YCCK) files.
///
/// ```
/// use brightkiln::imaging::jpeg::CmykOutput;
/// assert_eq!(CmykOutput::default(), CmykOutput::Rgb);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CmykOutput {
    /// RGB by the plain ink formula R = (1 - C)(1 - K) (not colour-managed).
    #[default]
    Rgb,
    /// A [`Mode::Cmyk`](super::Mode::Cmyk) raster of ink amounts (0 = no ink).
    Keep,
}

/// How colour components stored at lower resolution are brought to full size.
///
/// ```
/// use brightkiln::imaging::jpeg::Upsampling;
/// assert_eq!(Upsampling::default(), Upsampling::Linear);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Upsampling {
    /// Linear interpolation between sample centres (centred siting), exact integer weights, edges repeated.
    #[default]
    Linear,
    /// Each sample repeated.
    Nearest,
}

/// The size to decode at ([`DecodeOptions::scale`]).
///
/// Reduced sizes use smaller inverse transforms on each block's lowest frequencies, so they cost a fraction of a
/// full decode and look like a well-filtered smaller image. The output is `ceil(width / d)` by
/// `ceil(height / d)` for the divisor `d`; the header keeps the full size, and the orientation is applied after
/// scaling. At [`Scale::Eighth`] every block becomes one pixel, its mean, so a progressive file's first scan
/// already gives the final eighth-size image: a nearly free preview through [`JpegDecoder::snapshot`].
///
/// ```
/// use brightkiln::imaging::jpeg::{self, DecodeOptions, Scale};
/// # fn tiny(w: u16, h: u16) -> Vec<u8> {
/// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
/// #     f.extend([1u8; 64]);
/// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
/// #     for class in [0x00u8, 0x10] {
/// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
/// #         f.extend([0u8; 16]);
/// #     }
/// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
/// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
/// #     let mut data = vec![0u8; bits.div_ceil(8)];
/// #     if bits % 8 != 0 {
/// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
/// #     }
/// #     f.extend(data);
/// #     f.extend([0xFF, 0xD9]);
/// #     f
/// # }
/// // `tiny` builds a small mid-grey file
/// let f = tiny(100, 30);
/// let o = DecodeOptions { scale: Scale::Quarter, ..DecodeOptions::default() };
/// let d = jpeg::decode(&f, &o).unwrap();
/// assert_eq!((d.raster.width(), d.raster.height()), (25, 8));
/// assert_eq!((d.header.width, d.header.height), (100, 30));
/// assert_eq!(Scale::Quarter.divisor(), 4);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scale {
    /// Full size.
    #[default]
    Full,
    /// Half the width and height (rounded up).
    Half,
    /// A quarter of the width and height (rounded up).
    Quarter,
    /// An eighth of the width and height (rounded up): one pixel per block.
    Eighth,
}

impl Scale {
    /// What the width and height are divided by: 1, 2, 4 or 8.
    ///
    /// ```
    /// use brightkiln::imaging::jpeg::Scale;
    /// let (w, h) = (1001u32, 600u32);
    /// let d = Scale::Eighth.divisor();
    /// assert_eq!((w.div_ceil(d), h.div_ceil(d)), (126, 75));
    /// ```
    pub fn divisor(self) -> u32 {
        match self {
            Scale::Full => 1,
            Scale::Half => 2,
            Scale::Quarter => 4,
            Scale::Eighth => 8,
        }
    }
}

/// Options for reading JPEG files.
///
/// ```
/// use brightkiln::imaging::jpeg::{CmykOutput, DecodeOptions, Scale, Upsampling};
/// let o = DecodeOptions::default();
/// assert!(o.apply_orientation && o.keep_metadata && !o.strict && !o.allow_partial);
/// assert_eq!((o.cmyk, o.upsampling), (CmykOutput::Rgb, Upsampling::Linear));
/// assert_eq!((o.max_scans, o.scale, o.threads), (1000, Scale::Full, 0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files ([`Limits::max_metadata`] covers the metadata kept, plus EXIF always).
    pub limits: Limits,
    /// Turn the image as its EXIF orientation says (default true).
    pub apply_orientation: bool,
    /// Keep text, the ICC profile, EXIF and unknown segments (default true). Density is small and always kept;
    /// EXIF is always read for the orientation.
    pub keep_metadata: bool,
    /// Treat damage outside the image (junk between segments, a missing end marker, bad metadata segments, data
    /// after the end) as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose data is damaged or ends early, with the blocks that could not be read mid grey, plus
    /// a warning per damaged place, instead of an error (default false).
    pub allow_partial: bool,
    /// What to give for four-component files (default RGB).
    pub cmyk: CmykOutput,
    /// How to bring subsampled components to full size (default linear).
    pub upsampling: Upsampling,
    /// The most scans a file may have (default 1000): a guard against files made of a great many tiny scans, each
    /// of which costs a pass over the image. Real progressive files have about 10.
    pub max_scans: u32,
    /// Decode at full size (the default) or reduced by 2, 4 or 8, which is much cheaper: see [`Scale`]. Lossless
    /// files ignore it and always come out at full size.
    pub scale: Scale,
    /// Threads for rendering (the inverse transforms, upsampling, colour conversion and writing the raster) in
    /// [`JpegDecoder::finish`] and [`JpegDecoder::snapshot`]: 0 (the default) means one per core. The work is cut
    /// into fixed bands and tiles, never by thread count, so the pixels are the same for every value; small images
    /// use one thread. Reading the entropy-coded data is always one thread, as the data arrives.
    pub threads: usize,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            apply_orientation: true,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
            cmyk: CmykOutput::Rgb,
            upsampling: Upsampling::Linear,
            max_scans: 1000,
            scale: Scale::Full,
            threads: 0,
        }
    }
}

/// A decoded JPEG file.
///
/// ```
/// use brightkiln::imaging::jpeg;
/// # fn tiny(w: u16, h: u16) -> Vec<u8> {
/// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
/// #     f.extend([1u8; 64]);
/// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
/// #     for class in [0x00u8, 0x10] {
/// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
/// #         f.extend([0u8; 16]);
/// #     }
/// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
/// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
/// #     let mut data = vec![0u8; bits.div_ceil(8)];
/// #     if bits % 8 != 0 {
/// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
/// #     }
/// #     f.extend(data);
/// #     f.extend([0xFF, 0xD9]);
/// #     f
/// # }
/// let mut file = tiny(8, 8);
/// file.extend_from_slice(b"junk");
/// let d = jpeg::decode(&file, &jpeg::DecodeOptions::default()).unwrap();
/// assert_eq!(d.trailing_bytes, 4);
/// assert_eq!(d.warnings[0].message, "data after the EOI marker");
/// ```
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels (turned by the EXIF orientation unless that was turned off).
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The file's headers (width and height as stored, before any orientation).
    pub header: JpegHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the end of the file (after EOI), ignored.
    pub trailing_bytes: u64,
}

/// Reads a whole JPEG file.
///
/// ```
/// use brightkiln::imaging::{jpeg, ErrorKind};
/// let e = jpeg::decode(b"not a jpeg", &jpeg::DecodeOptions::default()).unwrap_err();
/// assert_eq!(e.kind, ErrorKind::Format);
/// assert_eq!(e.to_string(), "not a JPEG file at byte 0");
/// ```
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut d = JpegDecoder::new(opts);
    d.feed(bytes)?;
    d.finish()
}

/// Reads a JPEG file from `r` (in pieces of 64 KiB) up to its end.
///
/// ```
/// use brightkiln::imaging::jpeg;
/// # fn tiny(w: u16, h: u16) -> Vec<u8> {
/// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
/// #     f.extend([1u8; 64]);
/// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
/// #     for class in [0x00u8, 0x10] {
/// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
/// #         f.extend([0u8; 16]);
/// #     }
/// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
/// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
/// #     let mut data = vec![0u8; bits.div_ceil(8)];
/// #     if bits % 8 != 0 {
/// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
/// #     }
/// #     f.extend(data);
/// #     f.extend([0xFF, 0xD9]);
/// #     f
/// # }
/// let d = jpeg::decode_reader(std::io::Cursor::new(tiny(5, 5)), &jpeg::DecodeOptions::default()).unwrap();
/// assert_eq!(d.raster.width(), 5);
/// ```
pub fn decode_reader(mut r: impl Read, opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut d = JpegDecoder::new(opts);
    let mut buf = vec![0u8; 64 << 10];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => d.feed(&buf[..n])?,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ImagingError::new(super::ErrorKind::Io, e.to_string())),
        }
    }
    d.finish()
}

/// Reads only the headers of a JPEG file, up to its first scan (so an APP14 colour-transform segment after the
/// frame header still counts).
///
/// ```
/// use brightkiln::imaging::jpeg;
/// let e = jpeg::probe(&[0xFF, 0xD8, 0xFF, 0xFE, 0, 4, b'h', b'i']).unwrap_err();
/// assert_eq!(e.to_string(), "the file ends before the frame header at byte 8");
/// ```
pub fn probe(bytes: &[u8]) -> Result<JpegHeader, ImagingError> {
    let opts = DecodeOptions { keep_metadata: false, ..DecodeOptions::default() };
    let mut d = JpegDecoder::new(&opts);
    d.probe_only();
    d.feed(bytes)?;
    d.probed_header()
}

/// Writes a JPEG file in memory (see [`EncodeOptions`] for what can be chosen, and the module's "Writing" section
/// for how rasters and metadata are written).
///
/// Errors: an empty image or one over 65 535 pixels on a side, options out of range, a restart interval over
/// 65 535 MCUs, metadata too long for its segments, and with [`AlphaFill::Error`] a pixel that is not opaque.
///
/// ```
/// use brightkiln::imaging::{jpeg, ImageMeta, Mode, PixelFormat, Raster};
/// let img = Raster::new(8, 8, PixelFormat::GREY8).unwrap();
/// let file = jpeg::encode(&img, &ImageMeta::default(), &Default::default()).unwrap();
/// assert_eq!(&file[..4], &[0xFF, 0xD8, 0xFF, 0xE0]); // SOI, then the JFIF segment
/// let d = jpeg::decode(&file, &Default::default()).unwrap();
/// assert_eq!((d.raster.format().mode, d.raster.to_bytes()), (Mode::Grey, vec![0; 64]));
/// let e = jpeg::encode(&img, &ImageMeta::default(), &jpeg::EncodeOptions { quality: 0, ..Default::default() });
/// assert_eq!(e.unwrap_err().message, "JPEG quality 0 is not 1 to 100");
/// ```
pub fn encode(r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode::encode(r, meta, opts)
}
