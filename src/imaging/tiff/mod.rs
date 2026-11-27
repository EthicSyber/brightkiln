//! TIFF files: reading the common baseline and extension variants, BigTIFF included, and writing them.
//!
//! [`decode`] reads:
//! - both byte orders, classic TIFF and BigTIFF, strips and tiles, chunky and planar (PlanarConfiguration 1 and
//!   2) samples;
//! - grey (1, 2, 4, 8 and 16-bit, WhiteIsZero and BlackIsZero), palette (1, 2, 4 and 8-bit), RGB and RGBA (8 and
//!   16-bit), 32-bit floating-point grey and RGB(A) (SampleFormat 3), and CMYK (InkSet 1, 8 and 16-bit);
//! - compression none, PackBits, LZW (also the old-style bit-reversed LZW of early writers) and Deflate (8 and
//!   32946), with the horizontal predictor (2, on 8, 16 and 32-bit samples) and the floating-point predictor (3);
//!   FillOrder 2;
//! - CCITT bilevel data (1-bit grey, WhiteIsZero or BlackIsZero): Modified Huffman (compression 2), Group 3
//!   one- and two-dimensional (3, with T4Options; EOLs optional before one-dimensional rows, fill bits, RTC) and
//!   Group 4 (4, EOFB optional), as 8-bit grey 0 and 255;
//! - JPEG (compression 7, "new-style"): each strip or tile an abbreviated JPEG stream with the JPEGTables tag (347)
//!   in front, 8-bit, chunky, YCbCr (any subsampling: the JPEG frame's), RGB, grey and CMYK. The
//!   PhotometricInterpretation tag decides what three components hold, whatever the stream says (a stream that
//!   says otherwise gives a warning); YCbCr comes out as RGB; CMYK as ink (data stored inverted, Adobe style, is
//!   turned back when the stream has an APP14 segment, as for a JPEG file). A frame larger than its strip or tile
//!   (up to whole MCUs) is cut to it; a YCbCrSubsampling tag that disagrees with the frame gives a warning;
//! - every page of a multi-page file ([`pages`], [`decode_page`]; [`decode`] reads the first), skipping SubIFDs;
//! - metadata into [`ImageMeta`]: the ICC profile (tag 34675), XMP (700, as the `XML:com.adobe.xmp` text entry,
//!   as for PNG and JPEG), the resolution (as [`Density`](super::Density)), the orientation (274, applied when
//!   [`DecodeOptions::apply_orientation`] is on), ImageDescription, Artist, Software and Copyright as the
//!   "Description", "Author", "Software" and "Copyright" text entries, DateTime as [`ImageMeta::modified`] (TIFF
//!   gives no time zone; the time is kept as written), and the EXIF and GPS directories (34665, 34853), rebuilt
//!   as a standalone [`ImageMeta::exif`] block (with Orientation, Make and Model in its first directory). Other
//!   tags are dropped.
//!
//! What comes out: grey is [`Mode::Grey`](super::Mode::Grey) (1, 2 and 4-bit samples scaled to 8-bit, WhiteIsZero
//! turned the other way up), with alpha [`Mode::GreyAlpha`](super::Mode::GreyAlpha); palette images are
//! [`Mode::Indexed`](super::Mode::Indexed) (a 16-bit colour map scaled to 8 bits; a map whose values are all below 256
//! is taken as 8-bit already, as libtiff does); RGB is [`Mode::Rgb`](super::Mode::Rgb) or
//! [`Mode::Rgba`](super::Mode::Rgba); CMYK is [`Mode::Cmyk`](super::Mode::Cmyk). 16-bit samples give 16-bit rasters;
//! floats give [`Depth::F32`](super::Depth::F32) in [`ColorSpace::Linear`](super::ColorSpace::Linear). Associated alpha
//! (ExtraSamples 1) is un-premultiplied; unassociated alpha (2) is kept; unspecified extra samples (0, or no
//! ExtraSamples tag) are taken as unassociated alpha, with a warning. Extra samples past the first alpha, and extra
//! samples of palette and CMYK images, are dropped with a warning.
//!
//! Not read, each a [`Format`](super::ErrorKind::Format) error naming the value at its tag's offset: old-style
//! JPEG (compression 6) and YCbCr without JPEG, CIE L\*a\*b\* and the other photometric interpretations not
//! listed, other compressions, signed integer samples, other sample sizes (such as 12-bit, 32-bit integer and
//! 16 or 64-bit floats), InkSet 2 or a number of inks other than 4, the horizontal predictor on samples below 8
//! bits and the floating-point predictor on anything but 32-bit floats; CCITT uncompressed mode (T4Options or
//! T6Options bit 1) and CCITT data that is not 1-bit grey; 12-bit JPEG, planar JPEG, JPEG with extra samples and
//! palette JPEG.
//!
//! Damaged files: every offset and count is checked against the file, sizes are checked against the
//! [`Limits`] before anything is allocated, and each error gives the byte where it was found. With
//! [`DecodeOptions::allow_partial`], a strip or tile that cannot be read whole leaves its missing rows zero, with
//! a warning, and the rest of the image is kept. In CCITT data a damaged row ends its strip or tile: the rows
//! before it are kept, and it and every later row of that strip or tile are left zero, since two-dimensional rows
//! are coded against the rows above them. JPEG damage inside a strip or tile keeps what the JPEG decoder could
//! read (see [`jpeg::DecodeOptions::allow_partial`](super::jpeg::DecodeOptions::allow_partial)), and errors in
//! the JPEG data name the strip or tile and the byte in the file (in the strip, or in the JPEGTables value).
//!
//! [`encode`] writes one page and [`encode_pages`] several, with [`EncodeOptions`]; everything written reads back
//! through [`decode`] as the same raster (see [`EncodeOptions`] for the few forms that are converted on the way):
//! - grey, grey with alpha, RGB and RGBA at 8 and 16 bits (alpha as unassociated, ExtraSamples 2), 32-bit floats
//!   (SampleFormat 3) of the same modes, CMYK at 8 and 16 bits (InkSet 1), and indexed rasters as palette pages
//!   at the fewest of 1, 2, 4 or 8 bits that hold the palette and every index;
//! - with [`EncodeOptions::reduce`] (the default), an 8-bit grey raster whose values all allow it at 1 bit (only 0
//!   and 255: bilevel), 2 bits (multiples of 85) or 4 bits (multiples of 17);
//! - compression none, PackBits, LZW (the default) and Deflate, with the horizontal or floating-point predictor,
//!   and CCITT Group 4 for bilevel pages;
//! - JPEG (compression 7, [`JpegOptions`]): baseline strips and tiles of whole MCUs sharing the tables in the
//!   JPEGTables tag, as YCbCr (with its subsampling), RGB, grey or CMYK ink; these read back near the raster, not
//!   as the same one;
//! - strips or tiles, chunky samples, either byte order, classic TIFF or BigTIFF (chosen when the file would pass
//!   4 GiB);
//! - the metadata [`decode`] reads: the ICC profile, XMP, the resolution, the orientation, the Description,
//!   Author, Software and Copyright text, the date, and the EXIF and GPS directories (from [`ImageMeta::exif`]).
//!   Everything else in [`ImageMeta`] is dropped: the gamma, chromaticities, sRGB intent, significant bits,
//!   background, raw PNG chunks and JPEG segments, the ICC profile's name, other text keys and later entries of
//!   the same key, and the EXIF block's first-directory tags other than Make and Model (its orientation is
//!   [`ImageMeta::orientation`]'s). An EXIF block that cannot be read is dropped.
//!
//! ```
//! use brightkiln::imaging::{tiff, Mode};
//!
//! // a 2 x 1 8-bit grey image, little-endian, one uncompressed strip
//! let mut f = b"II*\0\x08\0\0\0".to_vec();
//! let entries: [(u16, u16, u32, u32); 6] = [
//!     (256, 3, 1, 2), // width
//!     (257, 3, 1, 1), // height
//!     (258, 3, 1, 8), // bits per sample
//!     (262, 3, 1, 1), // BlackIsZero
//!     (273, 4, 1, 86), // strip offset
//!     (279, 4, 1, 2), // strip byte count
//! ];
//! f.extend((entries.len() as u16).to_le_bytes());
//! for (tag, typ, count, value) in entries {
//!     f.extend(tag.to_le_bytes());
//!     f.extend(typ.to_le_bytes());
//!     f.extend(count.to_le_bytes());
//!     f.extend(value.to_le_bytes());
//! }
//! f.extend(0u32.to_le_bytes()); // no next page
//! f.extend([10, 200]); // the pixels, at byte 86
//! let d = tiff::decode(&f, &tiff::DecodeOptions::default()).unwrap();
//! assert_eq!(d.raster.format().mode, Mode::Grey);
//! assert_eq!(d.raster.to_bytes(), [10, 200]);
//! assert_eq!(tiff::pages(&f).unwrap().len(), 1);
//! ```

mod ccitt;
mod decode;
pub(crate) use decode::packbits;
pub(crate) use encode::packbits as pack_rows;
mod encode;
pub(crate) use encode::check_options;
mod ifd;
mod jpeg_strip;
mod meta;

use super::{ImageMeta, ImagingError, Limits};
use ifd::{tag, Bytes, Ifd};

/// How a page's pixel data is compressed.
///
/// ```
/// use brightkiln::imaging::tiff::Compression;
/// assert_eq!(Compression::from_code(32946), Compression::Deflate);
/// assert_eq!(Compression::Lzw.code(), 5);
/// assert_eq!(Compression::from_code(50000), Compression::Other(50000));
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Compression {
    /// No compression (1).
    None,
    /// CCITT modified Huffman run lengths (2).
    Ccitt1D,
    /// CCITT Group 3 fax (3).
    Group3,
    /// CCITT Group 4 fax (4).
    Group4,
    /// LZW (5).
    Lzw,
    /// Old-style JPEG (6).
    OldJpeg,
    /// JPEG (7).
    Jpeg,
    /// Deflate (8, or the older code 32946).
    Deflate,
    /// PackBits run lengths (32773).
    PackBits,
    /// Any other code.
    Other(u16),
}

impl Compression {
    /// The compression for a tag value.
    pub fn from_code(v: u16) -> Compression {
        match v {
            1 => Compression::None,
            2 => Compression::Ccitt1D,
            3 => Compression::Group3,
            4 => Compression::Group4,
            5 => Compression::Lzw,
            6 => Compression::OldJpeg,
            7 => Compression::Jpeg,
            8 | 32946 => Compression::Deflate,
            32773 => Compression::PackBits,
            v => Compression::Other(v),
        }
    }

    /// The tag value (8 for Deflate).
    pub fn code(self) -> u16 {
        match self {
            Compression::None => 1,
            Compression::Ccitt1D => 2,
            Compression::Group3 => 3,
            Compression::Group4 => 4,
            Compression::Lzw => 5,
            Compression::OldJpeg => 6,
            Compression::Jpeg => 7,
            Compression::Deflate => 8,
            Compression::PackBits => 32773,
            Compression::Other(v) => v,
        }
    }
}

/// What a page's samples mean (PhotometricInterpretation).
///
/// ```
/// use brightkiln::imaging::tiff::Photometric;
/// assert_eq!(Photometric::from_code(2), Photometric::Rgb);
/// assert_eq!(Photometric::Separated.code(), 5);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Photometric {
    /// Grey, 0 is white (0).
    WhiteIsZero,
    /// Grey, 0 is black (1).
    BlackIsZero,
    /// Red, green and blue (2).
    Rgb,
    /// Indices into a colour map (3).
    Palette,
    /// A transparency mask (4).
    Mask,
    /// Inks, usually CMYK (5).
    Separated,
    /// Luma and colour differences (6).
    YCbCr,
    /// CIE L\*a\*b\* (8).
    CieLab,
    /// Any other code.
    Other(u16),
}

impl Photometric {
    /// The interpretation for a tag value.
    pub fn from_code(v: u16) -> Photometric {
        match v {
            0 => Photometric::WhiteIsZero,
            1 => Photometric::BlackIsZero,
            2 => Photometric::Rgb,
            3 => Photometric::Palette,
            4 => Photometric::Mask,
            5 => Photometric::Separated,
            6 => Photometric::YCbCr,
            8 => Photometric::CieLab,
            v => Photometric::Other(v),
        }
    }

    /// The tag value.
    pub fn code(self) -> u16 {
        match self {
            Photometric::WhiteIsZero => 0,
            Photometric::BlackIsZero => 1,
            Photometric::Rgb => 2,
            Photometric::Palette => 3,
            Photometric::Mask => 4,
            Photometric::Separated => 5,
            Photometric::YCbCr => 6,
            Photometric::CieLab => 8,
            Photometric::Other(v) => v,
        }
    }
}

/// How each sample's bits are read (SampleFormat).
///
/// ```
/// use brightkiln::imaging::tiff::SampleFormat;
/// assert_eq!(SampleFormat::from_code(3), SampleFormat::Float);
/// assert_eq!(SampleFormat::Uint.code(), 1);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    /// Unsigned integers (1; also 4, "undefined").
    Uint,
    /// Signed integers (2).
    Int,
    /// IEEE floating point (3).
    Float,
    /// Any other code.
    Other(u16),
}

impl SampleFormat {
    /// The sample format for a tag value.
    pub fn from_code(v: u16) -> SampleFormat {
        match v {
            1 | 4 => SampleFormat::Uint,
            2 => SampleFormat::Int,
            3 => SampleFormat::Float,
            v => SampleFormat::Other(v),
        }
    }

    /// The tag value.
    pub fn code(self) -> u16 {
        match self {
            SampleFormat::Uint => 1,
            SampleFormat::Int => 2,
            SampleFormat::Float => 3,
            SampleFormat::Other(v) => v,
        }
    }
}

/// The prediction applied before compression.
///
/// ```
/// use brightkiln::imaging::tiff::Predictor;
/// assert_eq!(Predictor::from_code(2), Predictor::Horizontal);
/// assert_eq!(Predictor::Float.code(), 3);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Predictor {
    /// None (1).
    None,
    /// Horizontal differencing (2).
    Horizontal,
    /// Floating-point horizontal differencing of byte planes (3).
    Float,
    /// Any other code.
    Other(u16),
}

impl Predictor {
    /// The predictor for a tag value.
    pub fn from_code(v: u16) -> Predictor {
        match v {
            1 => Predictor::None,
            2 => Predictor::Horizontal,
            3 => Predictor::Float,
            v => Predictor::Other(v),
        }
    }

    /// The tag value.
    pub fn code(self) -> u16 {
        match self {
            Predictor::None => 1,
            Predictor::Horizontal => 2,
            Predictor::Float => 3,
            Predictor::Other(v) => v,
        }
    }
}

/// How a page's pixel data is cut up.
///
/// ```
/// use brightkiln::imaging::tiff::Layout;
/// assert_ne!(Layout::Strips { rows_per_strip: 8 }, Layout::Tiles { width: 16, height: 16 });
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Bands of whole rows.
    Strips {
        /// Rows per strip (the last may have fewer), at most the image height.
        rows_per_strip: u32,
    },
    /// Rectangles (those on the right and bottom edges stored at full size).
    Tiles {
        /// Tile width in pixels.
        width: u32,
        /// Tile height in pixels.
        height: u32,
    },
}

/// One page (image file directory) of a TIFF file, as its tags describe it.
///
/// ```
/// # let mut f = b"II*\0\x08\0\0\0".to_vec();
/// # let entries: [(u16, u16, u32, u32); 6] =
/// #     [(256, 3, 1, 2), (257, 3, 1, 1), (258, 3, 1, 8), (262, 3, 1, 1), (273, 4, 1, 86), (279, 4, 1, 2)];
/// # f.extend((entries.len() as u16).to_le_bytes());
/// # for (tag, typ, count, value) in entries {
/// #     f.extend(tag.to_le_bytes());
/// #     f.extend(typ.to_le_bytes());
/// #     f.extend(count.to_le_bytes());
/// #     f.extend(value.to_le_bytes());
/// # }
/// # f.extend(0u32.to_le_bytes());
/// # f.extend([10, 200]);
/// use brightkiln::imaging::tiff::{self, Compression, Layout, Photometric};
/// // `f` is the 2 x 1 grey file of the module example
/// let p = tiff::probe(&f).unwrap();
/// assert_eq!((p.width, p.height, p.bits_per_sample, p.samples_per_pixel), (2, 1, 8, 1));
/// assert_eq!((p.photometric, p.compression), (Photometric::BlackIsZero, Compression::None));
/// assert_eq!(p.layout, Layout::Strips { rows_per_strip: 1 });
/// assert!(!p.big_tiff && !p.big_endian && !p.planar);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageInfo {
    /// Where the page's directory is in the file.
    pub ifd_offset: u64,
    /// Whether the file is big-endian ("MM").
    pub big_endian: bool,
    /// Whether the file is a BigTIFF.
    pub big_tiff: bool,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits per sample (the first sample's, when they differ).
    pub bits_per_sample: u16,
    /// Samples per pixel, extra samples included.
    pub samples_per_pixel: u16,
    /// How the samples are read.
    pub sample_format: SampleFormat,
    /// What the samples mean. When the tag is missing: WhiteIsZero for CCITT data, RGB for three or more
    /// samples, BlackIsZero otherwise.
    pub photometric: Photometric,
    /// How the pixel data is compressed.
    pub compression: Compression,
    /// The prediction applied before compression.
    pub predictor: Predictor,
    /// Whether each sample is stored in its own plane (PlanarConfiguration 2).
    pub planar: bool,
    /// Strips or tiles.
    pub layout: Layout,
    /// The ExtraSamples values (0 unspecified, 1 associated alpha, 2 unassociated alpha).
    pub extra_samples: Vec<u16>,
    /// Whether the bits of each byte are stored lowest first (FillOrder 2).
    pub fill_order_reversed: bool,
    /// The NewSubfileType flags (1 reduced resolution, 2 one page of many, 4 transparency mask).
    pub subfile_type: u32,
    /// The PageNumber tag: the page's number (from 0) and the number of pages (0 when unknown).
    pub page_number: Option<(u16, u16)>,
}

/// Options for reading TIFF files.
///
/// ```
/// use brightkiln::imaging::tiff::DecodeOptions;
/// let o = DecodeOptions::default();
/// assert!(o.apply_orientation && o.keep_metadata && !o.expand_palette && !o.strict && !o.allow_partial);
/// assert_eq!(o.threads, 0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files ([`Limits::max_chunk`] bounds one strip or tile's compressed bytes;
    /// [`Limits::max_metadata`] the metadata kept).
    pub limits: Limits,
    /// Turn the image as its Orientation tag says (default true).
    pub apply_orientation: bool,
    /// Give palette images as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// Keep the ICC profile, XMP, text, the date and EXIF (default true; the resolution and orientation are small
    /// and always kept).
    pub keep_metadata: bool,
    /// Treat recoverable damage (a strip or tile running past the end of the file, more strips than the image
    /// needs, a damaged later page, bad metadata) as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose strips or tiles are damaged or cut short, with the rows that could not be read
    /// zero, plus a warning per damaged strip or tile, instead of an error (default false).
    pub allow_partial: bool,
    /// Threads to decode strips and tiles on (0, the default, for one per core). The result is the same for
    /// every thread count.
    pub threads: usize,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            apply_orientation: true,
            expand_palette: false,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
            threads: 0,
        }
    }
}

/// A decoded TIFF page.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels.
    pub raster: super::Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The page's description.
    pub header: PageInfo,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the furthest byte any page's directory refers to (its entries, their values, its strips or
    /// tiles), ignored.
    pub trailing_bytes: u64,
}

/// How [`encode`] cuts a page's pixel data up.
///
/// ```
/// use brightkiln::imaging::tiff::EncodeLayout;
/// assert_eq!(EncodeLayout::default(), EncodeLayout::Strips);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EncodeLayout {
    /// Strips of about 64 KiB of uncompressed samples each (at least one row, at most the whole image).
    #[default]
    Strips,
    /// Strips of this many rows (at least 1; more than the image's height is one strip).
    StripRows(u32),
    /// Tiles of this size: multiples of 16 from 16 to 65 536. A side larger than the image (rounded up to 16) is
    /// cut to it. Tiles on the right and bottom edges are filled out by repeating the last column and row.
    Tiles {
        /// Tile width in pixels.
        width: u32,
        /// Tile height in pixels.
        height: u32,
    },
}

/// Whether [`encode`] writes a BigTIFF (8-byte offsets) instead of a classic TIFF.
///
/// ```
/// use brightkiln::imaging::tiff::BigTiff;
/// assert_eq!(BigTiff::default(), BigTiff::Auto);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BigTiff {
    /// Classic TIFF unless the file would pass 4 GiB.
    #[default]
    Auto,
    /// Always BigTIFF.
    Always,
    /// Never BigTIFF: a file that would pass 4 GiB is a [`Limit`](super::ErrorKind::Limit) error.
    Never,
}

/// How [`encode`] writes JPEG data ([`Compression::Jpeg`], TIFF's compression 7), the tables shared by every strip
/// or tile in the JPEGTables tag.
///
/// The fields mean what they mean in [`jpeg::EncodeOptions`](super::jpeg::EncodeOptions); the data is baseline
/// (one scan, no restart markers). The colour, when `None`: grey for grey rasters, CMYK ink (Separated, stored as it
/// is) for CMYK rasters, YCbCr for the others. [`JpegColor::Ycck`](super::jpeg::JpegColor::Ycck) and
/// [`Subsampling::S440`](super::jpeg::Subsampling::S440) cannot be stored in TIFF (errors). Samples are written at
/// 8 bits, as [`jpeg::encode`](super::jpeg::encode) stores them.
///
/// ```
/// use brightkiln::imaging::jpeg::{AlphaFill, Subsampling};
/// use brightkiln::imaging::tiff::JpegOptions;
/// let o = JpegOptions::default();
/// assert_eq!((o.quality, o.chroma_quality, o.tables, o.color), (75, None, None, None));
/// assert_eq!((o.subsampling, o.alpha), (Subsampling::S420, AlphaFill::Flatten([255, 255, 255])));
/// assert!(o.optimize);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpegOptions {
    /// Quality, 1 to 100 (default 75).
    pub quality: u8,
    /// The chroma table's quality, when it should differ (default `None`).
    pub chroma_quality: Option<u8>,
    /// Quantization tables to use as they are (default `None`).
    pub tables: Option<super::jpeg::QuantTables>,
    /// How much YCbCr chroma is reduced (default 4:2:0; written to the YCbCrSubsampling tag).
    pub subsampling: super::jpeg::Subsampling,
    /// How the colour is stored (default `None`, see above).
    pub color: Option<super::jpeg::JpegColor>,
    /// Build Huffman tables for the page (default true: one set for all its strips or tiles, from their
    /// symbols); false uses the standard's example tables.
    pub optimize: bool,
    /// What happens to alpha (default flattened over white).
    pub alpha: super::jpeg::AlphaFill,
}

impl Default for JpegOptions {
    fn default() -> Self {
        let d = super::jpeg::EncodeOptions::default();
        JpegOptions {
            quality: d.quality,
            chroma_quality: d.chroma_quality,
            tables: d.tables,
            subsampling: d.subsampling,
            color: d.color,
            optimize: d.optimize,
            alpha: d.alpha,
        }
    }
}

impl JpegOptions {
    /// The JPEG encoder's options these stand for.
    pub(crate) fn jpeg(&self) -> super::jpeg::EncodeOptions {
        super::jpeg::EncodeOptions {
            quality: self.quality,
            chroma_quality: self.chroma_quality,
            tables: self.tables,
            subsampling: self.subsampling,
            color: self.color,
            optimize: self.optimize,
            alpha: self.alpha,
            ..super::jpeg::EncodeOptions::default()
        }
    }
}

/// Options for writing TIFF files.
///
/// What is written for each raster (each reads back through [`decode`] as the same raster unless said
/// otherwise):
/// - 8 and 16-bit grey, grey with alpha, RGB and RGBA as they are. Their values are taken as sRGB, as [`decode`]
///   reads them: a raster in [`ColorSpace::Linear`](super::ColorSpace::Linear) is converted to sRGB at the same
///   depth first.
/// - 32-bit floats as floats, taken as linear light: a raster in [`ColorSpace::Srgb`](super::ColorSpace::Srgb) is
///   converted to linear first.
/// - CMYK at 8 and 16 bits as stored; 32-bit float CMYK is written as 16-bit. CMYK and indexed samples are
///   written as stored whatever the raster's colour space says, and read back as sRGB.
/// - Indexed rasters as palette pages at the fewest of 1, 2, 4 or 8 bits that hold the palette and the largest
///   index (8 bits when the horizontal predictor is asked for). The colour map holds `1 << bits` entries, so a
///   palette of another length comes back filled out with opaque black (the pixels are the same). A palette with
///   any colour that is not opaque cannot be a TIFF palette: such a raster is written as 8-bit RGBA, and reads
///   back as RGBA with the same pixels.
///
/// With [`Compression::Jpeg`], every raster is written as [`JpegOptions`] says (alpha flattened by default,
/// indexed rasters as colour, at 8 bits): it reads back as a near copy, not the same raster. Strips are a whole
/// number of MCU rows (8 rows, 16 with 4:2:0 chroma): rows per strip are rounded up to one, the last
/// strip excepted.
///
/// Errors ([`Invalid`](super::ErrorKind::Invalid) unless said otherwise): a compression other than none,
/// PackBits, LZW, Deflate, Group 4 and JPEG; JPEG options [`jpeg::encode`](super::jpeg::encode) refuses, YCCK,
/// 4:4:0 chroma, tiles not a whole number of MCUs wide (32 pixels with 4:1:1 chroma) and strips or tiles over
/// 65 535 pixels on a side; a Deflate level above 9; [`Predictor::Other`]; a horizontal or
/// floating-point predictor without LZW or Deflate, the floating-point predictor on samples other than 32-bit
/// floats, or the horizontal predictor on 1, 2 or 4-bit samples; Group 4 on a page that is not 1-bit grey;
/// [`EncodeLayout::StripRows`] of 0 or tiles of a size [`EncodeLayout::Tiles`] does not allow (a tile of more
/// than 4 GiB is a [`Limit`](super::ErrorKind::Limit) error); an empty page or no pages; and, with
/// [`BigTiff::Never`], a file past 4 GiB ([`Limit`](super::ErrorKind::Limit)).
///
/// ```
/// use brightkiln::imaging::tiff::{self, BigTiff, Compression, EncodeLayout, EncodeOptions};
/// let o = EncodeOptions::default();
/// assert_eq!((o.compression, o.deflate_level, o.predictor), (Compression::Lzw, 6, None));
/// assert_eq!((o.layout, o.big_tiff), (EncodeLayout::Strips, BigTiff::Auto));
/// assert!(o.reduce && !o.big_endian && o.threads == 0);
/// assert_eq!(o.jpeg, tiff::JpegOptions::default());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeOptions {
    /// The compression (default [`Compression::Lzw`]): [`Compression::None`], [`Compression::PackBits`],
    /// [`Compression::Lzw`], [`Compression::Deflate`], [`Compression::Jpeg`] or, for bilevel pages,
    /// [`Compression::Group4`].
    pub compression: Compression,
    /// The Deflate level, 0 to 9 (default 6).
    pub deflate_level: u8,
    /// The predictor, or `None` (the default) to choose: with LZW or Deflate, the floating-point predictor for
    /// 32-bit floats and the horizontal one for other samples of 8 bits or more (palette indices excepted); no
    /// predictor otherwise.
    pub predictor: Option<Predictor>,
    /// Strips or tiles (default [`EncodeLayout::Strips`]).
    pub layout: EncodeLayout,
    /// Write big-endian ("MM") instead of little-endian ("II", the default).
    pub big_endian: bool,
    /// Classic TIFF or BigTIFF (default [`BigTiff::Auto`]).
    pub big_tiff: BigTiff,
    /// Write 8-bit grey at 1, 2 or 4 bits when every value allows it (default true): only 0 and 255 at 1 bit,
    /// multiples of 85 at 2 bits, multiples of 17 at 4 bits. [`decode`] gives back the same 8-bit raster. Not
    /// done when the horizontal predictor is asked for. 1-bit pages are BlackIsZero, or WhiteIsZero with Group 4.
    pub reduce: bool,
    /// Threads to compress strips and tiles on (0, the default, for one per core). The file is the same for every
    /// thread count.
    pub threads: usize,
    /// How JPEG data is written (with [`Compression::Jpeg`] only).
    pub jpeg: JpegOptions,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            compression: Compression::Lzw,
            deflate_level: 6,
            predictor: None,
            layout: EncodeLayout::Strips,
            big_endian: false,
            big_tiff: BigTiff::Auto,
            reduce: true,
            threads: 0,
            jpeg: JpegOptions::default(),
        }
    }
}

/// Writes a one-page TIFF file (see [`EncodeOptions`] for what is written and the errors).
///
/// ```
/// use brightkiln::imaging::{tiff, ImageMeta, PixelFormat, Raster};
/// let img = Raster::from_bytes(3, 1, PixelFormat::RGB8, &[255, 0, 0, 0, 128, 0, 0, 0, 255]).unwrap();
/// let f = tiff::encode(&img, &ImageMeta::default(), &tiff::EncodeOptions::default()).unwrap();
/// assert_eq!(&f[..4], b"II*\0");
/// assert_eq!(tiff::decode(&f, &tiff::DecodeOptions::default()).unwrap().raster, img);
/// ```
pub fn encode(r: &super::Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode::encode_pages_with(&[(r, meta)], opts, u32::MAX as u64)
}

/// Writes a TIFF file of several pages, in order, all with the same options. With more than one page, each is
/// marked as one page of many (NewSubfileType 2) with its PageNumber.
///
/// ```
/// use brightkiln::imaging::{tiff, ImageMeta, PixelFormat, Raster};
/// let a = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[1, 2]).unwrap();
/// let b = Raster::from_bytes(1, 2, PixelFormat::GREY16, &[0, 1, 0, 2]).unwrap();
/// let m = ImageMeta::default();
/// let f = tiff::encode_pages(&[(&a, &m), (&b, &m)], &tiff::EncodeOptions::default()).unwrap();
/// let pages = tiff::pages(&f).unwrap();
/// assert_eq!(pages.len(), 2);
/// assert_eq!(pages[1].page_number, Some((1, 2)));
/// assert_eq!(tiff::decode_page(&f, 1, &tiff::DecodeOptions::default()).unwrap().raster, b);
/// ```
pub fn encode_pages(pages: &[(&super::Raster, &ImageMeta)], opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode::encode_pages_with(pages, opts, u32::MAX as u64)
}

/// Records a recoverable problem (an error when strict).
pub(crate) fn soft(strict: bool, warnings: &mut Vec<ImagingError>, e: ImagingError) -> Result<(), ImagingError> {
    if strict {
        return Err(e);
    }
    warnings.push(e);
    Ok(())
}

/// The chain of page directories: the pages read and, when the chain stopped at damage, what it was.
struct Chain<'a> {
    r: Bytes<'a>,
    ifds: Vec<Ifd>,
    damage: Option<ImagingError>,
}

/// Walks the IFD chain from the header. Damage at the first directory is an error; later damage ends the chain.
fn chain(bytes: &[u8]) -> Result<Chain<'_>, ImagingError> {
    let (r, first) = ifd::header(bytes)?;
    let mut budget = r.len() / if r.big_tiff { 20 } else { 12 } + 1;
    let mut seen = std::collections::HashSet::new();
    let mut ifds = Vec::new();
    let mut damage = None;
    let mut at = first;
    let mut from = if r.big_tiff { 8 } else { 4 };
    while at != 0 {
        if !seen.insert(at) {
            damage = Some(ImagingError::format("TIFF page chain loops back to an earlier page").at(from));
            break;
        }
        match ifd::read_ifd(&r, at, &mut budget) {
            Ok(d) => {
                from = d.end - if r.big_tiff { 8 } else { 4 };
                at = d.next;
                ifds.push(d);
            }
            Err(e) => {
                if ifds.is_empty() {
                    return Err(e);
                }
                damage = Some(e);
                break;
            }
        }
    }
    if ifds.is_empty() {
        return Err(ImagingError::format("TIFF file has no pages").at(if r.big_tiff { 8 } else { 4 }));
    }
    Ok(Chain { r, ifds, damage })
}

/// The first page's description, without reading pixel data.
pub fn probe(bytes: &[u8]) -> Result<PageInfo, ImagingError> {
    let (r, first) = ifd::header(bytes)?;
    let mut budget = r.len() / if r.big_tiff { 20 } else { 12 } + 1;
    if first == 0 {
        return Err(ImagingError::format("TIFF file has no pages").at(if r.big_tiff { 8 } else { 4 }));
    }
    let d = ifd::read_ifd(&r, first, &mut budget)?;
    page_info(&r, &d)
}

/// Every page of the main chain (SubIFDs are not listed). The list ends at the first page that cannot be read,
/// unless that is the first page, which is an error.
///
/// ```
/// use brightkiln::imaging::tiff;
/// assert!(tiff::pages(b"II*\0\0\0\0\0").is_err()); // no pages
/// ```
pub fn pages(bytes: &[u8]) -> Result<Vec<PageInfo>, ImagingError> {
    let c = chain(bytes)?;
    let mut out = Vec::new();
    for (i, d) in c.ifds.iter().enumerate() {
        match page_info(&c.r, d) {
            Ok(p) => out.push(p),
            Err(e) if i == 0 => return Err(e),
            Err(_) => break,
        }
    }
    Ok(out)
}

/// Reads the first page.
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    decode_page(bytes, 0, opts)
}

/// Reads page `index` (from 0) of the main chain.
pub fn decode_page(bytes: &[u8], index: usize, opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let c = chain(bytes)?;
    let mut warnings = Vec::new();
    if index >= c.ifds.len() {
        if let Some(e) = c.damage {
            return Err(e);
        }
        return Err(ImagingError::invalid(format!(
            "page {index} asked for, but the TIFF file has {} page{}",
            c.ifds.len(),
            if c.ifds.len() == 1 { "" } else { "s" }
        )));
    }
    if let Some(e) = c.damage.clone() {
        soft(opts.strict, &mut warnings, e)?;
    }
    let d = &c.ifds[index];
    let header = page_info(&c.r, d)?;
    let raster = decode::pixels(&c.r, d, &header, opts, &mut warnings)?;
    let (raster, meta) = meta::read(&c.r, d, raster, opts, &mut warnings)?;
    let end = c.ifds.iter().map(|d| decode::extent(&c.r, d)).max().unwrap_or(0);
    let trailing_bytes = c.r.len().saturating_sub(end);
    Ok(Decoded { raster, meta, header, warnings, trailing_bytes })
}

/// A page's description from its directory.
fn page_info(r: &Bytes, d: &Ifd) -> Result<PageInfo, ImagingError> {
    let need = |t: u16, name: &str| {
        d.get(t).ok_or_else(|| ImagingError::format(format!("TIFF page has no {name} tag")).at(d.offset))
    };
    let uint_or = |t: u16, def: u64| -> Result<u64, ImagingError> {
        match d.get(t) {
            Some(e) => r.uint(e),
            None => Ok(def),
        }
    };
    let small = |e: &ifd::Entry, v: u64, max: u64, name: &str| -> Result<u64, ImagingError> {
        if v > max {
            return Err(ImagingError::format(format!("TIFF {name} {v} is out of range")).at(e.at));
        }
        Ok(v)
    };
    let we = need(tag::WIDTH, "ImageWidth")?;
    let width = small(we, r.uint(we)?, u32::MAX as u64, "width")? as u32;
    let he = need(tag::HEIGHT, "ImageLength")?;
    let height = small(he, r.uint(he)?, u32::MAX as u64, "height")? as u32;
    let bits_per_sample = uint_or(tag::BITS, 1)?.min(u16::MAX as u64) as u16;
    let samples_per_pixel = uint_or(tag::SAMPLES, 1)?.min(u16::MAX as u64) as u16;
    let sample_format = SampleFormat::from_code(uint_or(tag::SAMPLE_FORMAT, 1)?.min(u16::MAX as u64) as u16);
    let compression = Compression::from_code(uint_or(tag::COMPRESSION, 1)?.min(u16::MAX as u64) as u16);
    let photometric = match d.get(tag::PHOTOMETRIC) {
        Some(e) => Photometric::from_code(r.uint(e)?.min(u16::MAX as u64) as u16),
        None => match compression {
            Compression::Ccitt1D | Compression::Group3 | Compression::Group4 => Photometric::WhiteIsZero,
            _ if samples_per_pixel >= 3 => Photometric::Rgb,
            _ => Photometric::BlackIsZero,
        },
    };
    let predictor = Predictor::from_code(uint_or(tag::PREDICTOR, 1)?.min(u16::MAX as u64) as u16);
    let planar = uint_or(tag::PLANAR, 1)? == 2;
    let layout = match (d.get(tag::TILE_WIDTH), d.get(tag::TILE_HEIGHT)) {
        (Some(tw), Some(th)) => {
            let w = small(tw, r.uint(tw)?, u32::MAX as u64, "tile width")? as u32;
            let h = small(th, r.uint(th)?, u32::MAX as u64, "tile height")? as u32;
            Layout::Tiles { width: w, height: h }
        }
        _ => {
            let rps = uint_or(tag::ROWS_PER_STRIP, u32::MAX as u64)?;
            Layout::Strips { rows_per_strip: rps.min(height as u64) as u32 }
        }
    };
    let extra_samples = match d.get(tag::EXTRA_SAMPLES) {
        Some(e) => r.uints(e)?.into_iter().map(|v| v.min(u16::MAX as u64) as u16).collect(),
        None => Vec::new(),
    };
    let fill_order_reversed = uint_or(tag::FILL_ORDER, 1)? == 2;
    let subfile_type = uint_or(tag::NEW_SUBFILE_TYPE, 0)?.min(u32::MAX as u64) as u32;
    let page_number = match d.get(tag::PAGE_NUMBER) {
        Some(e) if e.count >= 2 => {
            let v = r.uints(e)?;
            Some((v[0].min(u16::MAX as u64) as u16, v[1].min(u16::MAX as u64) as u16))
        }
        _ => None,
    };
    Ok(PageInfo {
        ifd_offset: d.offset,
        big_endian: r.big_endian,
        big_tiff: r.big_tiff,
        width,
        height,
        bits_per_sample,
        samples_per_pixel,
        sample_format,
        photometric,
        compression,
        predictor,
        planar,
        layout,
        extra_samples,
        fill_order_reversed,
        subfile_type,
        page_number,
    })
}
