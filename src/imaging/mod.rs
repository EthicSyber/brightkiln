//! Image processing: [`Raster`], an image in any of several colour modes and bit depths, stored in tiles.
//!
//! A [`Raster`] holds grey, grey + alpha, RGB, RGBA, indexed (palette) or CMYK ink pixels at 8 or 16 bits per sample or as
//! 32-bit floats, tagged with a [`ColorSpace`] (sRGB-encoded or linear light). Alpha is straight (not premultiplied).
//! Pixels live in square tiles of [`TILE`] pixels that are shared between clones and copied only when written
//! (copy on write), so keeping earlier versions of a large image costs only the tiles that changed.
//!
//! Pixels move in and out in bulk with [`Raster::read_rect`] / [`Raster::write_rect`] (any format, converted on
//! the way), one at a time with [`Raster::get_pixel`] / [`Raster::set_pixel`], and whole images change format with
//! [`Raster::convert`]. [`pnm`] reads and writes the PNM family (PBM, PGM, PPM, PAM and the float PFM);
//! [`png`] reads and writes PNG files, [`jpeg`] reads and writes JPEG files of every kind (baseline, extended,
//! progressive, lossless, arithmetic-coded), [`bmp`] reads and writes BMP files, [`qoi`] QOI files and [`tiff`] TIFF
//! files, [`webp`] reads and writes lossless and lossy WebP files, and [`gif`] reads and writes still and animated GIF
//! files, each with its metadata ([`ImageMeta`]).
//! [`decode`] / [`open`] read any of them, the format found from the content ([`Format::detect`]), and [`encode`] /
//! [`save`] write any of them by [`EncodeOptions`]. Animations are [`AnimatedRaster`]s: frames placed on a canvas
//! with their timing, disposal and blending, composed into full canvases by [`AnimatedRaster::canvases`], read by
//! [`decode_animated`] / [`open_animated`] and written by [`encode_animated`] / [`save_animated`].
//!
//! Operations live in [`filter`], [`resample`], [`adjust`] and [`composite`]; [`batch`] runs them as pipelines of
//! steps over one image or many files, and reads and writes them as documents. The same library is reached from C
//! (`bk_img_*`) and Python (`brightkiln.imaging`) with the same results; `docs/imaging.md` in the repository is the
//! guide to all of it, with examples in the three languages.
//!
//! Results are deterministic: the same inputs give bit-identical results on the same machine. Work that runs on
//! threads ([`Runner`], and the `threads` fields of the options) is always cut the same way, whatever the thread
//! count, so the count never changes a result.
//!
//! ```
//! use brightkiln::imaging::{ConvertOptions, Depth, Mode, PixelFormat, Raster};
//!
//! let mut img = Raster::new(300, 200, PixelFormat::RGB8).unwrap();
//! img.fill([1.0, 0.5, 0.0, 1.0]);
//! img.set_pixel(10, 20, [0.0, 0.0, 1.0, 1.0]);
//! assert_eq!(img.get_pixel(10, 20), Some([0.0, 0.0, 1.0, 1.0]));
//!
//! // 16-bit grey, converted with the default options (Rec. 709 weights on the stored values)
//! let grey = img.convert(PixelFormat::new(Mode::Grey, Depth::U16), &ConvertOptions::default()).unwrap();
//! let mut buf = vec![0u8; 2];
//! grey.read_rect(brightkiln::Rect { x: 0, y: 0, w: 1, h: 1 }, PixelFormat::GREY16, &mut buf, 2).unwrap();
//! assert_eq!(u16::from_ne_bytes([buf[0], buf[1]]), 37_460);
//!
//! // a clone shares every tile until one is written
//! let mut copy = img.clone();
//! copy.set_pixel(0, 0, [0.0; 4]);
//! assert_eq!(copy.shared_tiles(&img), 1);
//! ```

pub mod adjust;
mod anim;
pub mod batch;
pub mod bmp;
pub mod browse;
pub mod color;
pub mod composite;
mod convert;
mod dither;
pub mod doc;
mod edge;
pub(crate) mod file;
pub mod filter;
pub mod gif;
pub mod jpeg;
mod layout;
mod lzw;
mod math;
mod md5;
mod meta;
mod orient;
pub mod path;
pub mod png;
pub mod pnm;
mod probe;
pub(crate) mod psd;
pub mod qoi;
mod quantize;
mod raster;
pub mod resample;
mod runner;
pub mod tiff;
pub mod webp;

pub use anim::{
    AnimFrame, AnimatedRaster, Blend, Canvases, ComposeBackground, ComposeOptions, Delay, Dispose, OverMath,
};
pub use convert::ConvertOptions;
pub use dither::{DiffusionKernel, Dither};
pub use edge::{grow, Edge};
pub use file::{
    decode, decode_animated, encode, encode_animated, open, open_animated, save, save_animated, write_atomic,
    EncodeOptions, Format, OpenOptions, Opened, OpenedAnimation,
};
pub use layout::FrameLayout;
pub use math::{linear_to_srgb, srgb_to_linear};
pub use meta::{
    Background, Chromaticities, ChunkPlace, Density, DensityUnit, IccProfile, ImageMeta, Orientation, RawChunk,
    RawSegment, RenderingIntent, TextEntry, TextKind, Timestamp,
};
pub use orient::auto_orient;
pub use probe::{probe, Probe};
pub use quantize::{
    grey_palette, quantize, quantize_all, quantize_all_on, quantize_on, uniform_palette, QuantizeOptions,
};
pub use raster::{Raster, TILE};
pub use runner::Runner;

use std::fmt;

/// Which channels a pixel has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// One grey channel.
    Grey,
    /// Grey and alpha.
    GreyAlpha,
    /// Red, green and blue.
    Rgb,
    /// Red, green, blue and alpha.
    Rgba,
    /// One 8-bit index into the raster's palette of up to 256 RGBA colours.
    Indexed,
    /// Cyan, magenta, yellow and black ink amounts (0 = no ink, the maximum = full ink), for print data such as
    /// four-channel JPEG files. A storage mode: operations and formats without ink channels convert it to RGB with
    /// the plain ink formula R = (1 - C)(1 - K) (likewise G from M and B from Y), which is not colour-managed; the
    /// raster's colour space says how that RGB is encoded. Converting RGB to ink uses K = 1 - max(R, G, B).
    Cmyk,
}

impl Mode {
    /// The number of samples per pixel (1 for indexed).
    pub fn channels(self) -> usize {
        match self {
            Mode::Grey | Mode::Indexed => 1,
            Mode::GreyAlpha => 2,
            Mode::Rgb => 3,
            Mode::Rgba | Mode::Cmyk => 4,
        }
    }

    /// Whether the pixel holds its own alpha channel.
    pub fn has_alpha(self) -> bool {
        matches!(self, Mode::GreyAlpha | Mode::Rgba)
    }

    /// Whether the pixel holds colour (RGB, ink or a palette) rather than grey.
    pub fn has_color(self) -> bool {
        matches!(self, Mode::Rgb | Mode::Rgba | Mode::Indexed | Mode::Cmyk)
    }
}

/// How each sample is stored. 16-bit samples and floats are stored in the machine's native byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Depth {
    /// 8 bits, 0..=255.
    U8,
    /// 16 bits, 0..=65535.
    U16,
    /// 32-bit float, nominally 0.0..=1.0 (values outside that range are kept).
    F32,
}

impl Depth {
    /// Bytes per sample.
    pub fn bytes(self) -> usize {
        match self {
            Depth::U8 => 1,
            Depth::U16 => 2,
            Depth::F32 => 4,
        }
    }
}

/// How sample values relate to light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorSpace {
    /// Encoded with the sRGB transfer curve (what screens and most image files use).
    Srgb,
    /// Proportional to light (what blurring, resampling and exposure want).
    Linear,
}

/// A pixel layout: mode, depth and colour space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelFormat {
    /// The channels.
    pub mode: Mode,
    /// Bits per sample.
    pub depth: Depth,
    /// What the values mean.
    pub space: ColorSpace,
}

// The presets are not part of the C interface (cbindgen: ignore)
/// cbindgen:ignore
impl PixelFormat {
    /// 8-bit sRGB grey.
    pub const GREY8: PixelFormat = PixelFormat { mode: Mode::Grey, depth: Depth::U8, space: ColorSpace::Srgb };
    /// 16-bit sRGB grey.
    pub const GREY16: PixelFormat = PixelFormat { mode: Mode::Grey, depth: Depth::U16, space: ColorSpace::Srgb };
    /// 8-bit sRGB RGB.
    pub const RGB8: PixelFormat = PixelFormat { mode: Mode::Rgb, depth: Depth::U8, space: ColorSpace::Srgb };
    /// 8-bit sRGB RGBA (the layout of a [`Surface`](crate::Surface)).
    pub const RGBA8: PixelFormat = PixelFormat { mode: Mode::Rgba, depth: Depth::U8, space: ColorSpace::Srgb };
    /// 16-bit sRGB RGBA.
    pub const RGBA16: PixelFormat = PixelFormat { mode: Mode::Rgba, depth: Depth::U16, space: ColorSpace::Srgb };
    /// Linear float RGBA.
    pub const RGBA_F32: PixelFormat = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear };

    /// A format with the usual colour space for its depth: sRGB for 8 and 16 bits, linear for floats.
    pub const fn new(mode: Mode, depth: Depth) -> PixelFormat {
        let space = match depth {
            Depth::F32 => ColorSpace::Linear,
            _ => ColorSpace::Srgb,
        };
        PixelFormat { mode, depth, space }
    }

    /// The same mode and depth in another colour space.
    pub const fn with_space(self, space: ColorSpace) -> PixelFormat {
        PixelFormat { space, ..self }
    }

    /// Bytes per pixel.
    pub fn bytes_per_pixel(self) -> usize {
        self.mode.channels() * self.depth.bytes()
    }

    /// Checks the combination (indexed pixels are 8-bit).
    pub fn validate(self) -> Result<(), ImagingError> {
        if self.mode == Mode::Indexed && self.depth != Depth::U8 {
            return Err(ImagingError::invalid("indexed pixels use 8-bit depth"));
        }
        Ok(())
    }
}

/// What kind of problem an [`ImagingError`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// A size or memory limit was exceeded.
    Limit,
    /// A file is malformed or uses something not supported.
    Format,
    /// Reading or writing a file failed.
    Io,
    /// A call's arguments do not fit (a rectangle outside the image, a buffer too small, ...).
    Invalid,
    /// The work was cancelled (see [`Runner::with_cancel`]).
    Cancelled,
}

/// An error from the imaging module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImagingError {
    /// The kind of problem.
    pub kind: ErrorKind,
    /// What went wrong, in words.
    pub message: String,
    /// The byte in the file where the problem was found, when there is one.
    pub offset: Option<u64>,
}

impl ImagingError {
    /// An error of the given kind.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        ImagingError { kind, message: message.into(), offset: None }
    }

    /// The same error placed at byte `offset` of a file.
    ///
    /// ```
    /// use brightkiln::imaging::{ErrorKind, ImagingError};
    /// let e = ImagingError::new(ErrorKind::Format, "bad CRC in chunk IDAT").at(41);
    /// assert_eq!(e.to_string(), "bad CRC in chunk IDAT at byte 41");
    /// ```
    pub fn at(mut self, offset: u64) -> Self {
        self.offset = Some(offset);
        self
    }

    pub(crate) fn cancelled() -> Self {
        ImagingError::new(ErrorKind::Cancelled, "cancelled")
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, message)
    }

    pub(crate) fn limit(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Limit, message)
    }

    pub(crate) fn format(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Format, message)
    }
}

impl fmt::Display for ImagingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.offset {
            Some(o) => write!(f, "{} at byte {}", self.message, o),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ImagingError {}

/// Limits for decoding files from untrusted sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The widest image accepted.
    pub max_width: u32,
    /// The tallest image accepted.
    pub max_height: u32,
    /// The most pixels accepted (never more than [`BK_MAX_PIXELS`](crate::BK_MAX_PIXELS)).
    pub max_pixels: u64,
    /// The largest single chunk or segment of a file held in memory (default 256 MiB; streamed image data is not
    /// held, so it is not counted).
    pub max_chunk: u32,
    /// The most metadata kept from one file, after decompressing: text, ICC profile, EXIF and unknown chunks
    /// together (default 64 MiB).
    pub max_metadata: u64,
    /// The most frames read from one animated file (default 65 536).
    pub max_frames: u32,
    /// The most bytes of decoded frames held for one animated file, all frames together, as stored (default
    /// 1 GiB; composed canvases are made one at a time and not counted).
    pub max_animation_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_width: 1 << 20,
            max_height: 1 << 20,
            max_pixels: crate::surface::BK_MAX_PIXELS,
            max_chunk: 1 << 28,
            max_metadata: 64 << 20,
            max_frames: 1 << 16,
            max_animation_bytes: 1 << 30,
        }
    }
}

impl Limits {
    /// Checks that one more frame of `bytes` bytes fits, after `frames` frames of `total` bytes in all.
    pub(crate) fn check_frame(&self, frames: usize, total: u64, bytes: u64) -> Result<(), ImagingError> {
        if frames as u64 >= self.max_frames as u64 {
            return Err(ImagingError::limit("animation has more frames than the limits allow"));
        }
        if total.saturating_add(bytes) > self.max_animation_bytes {
            return Err(ImagingError::limit("animation frames take more memory than the limits allow"));
        }
        Ok(())
    }

    pub(crate) fn check(&self, w: u64, h: u64) -> Result<(), ImagingError> {
        if w > self.max_width as u64 || h > self.max_height as u64 {
            return Err(ImagingError::limit("image is wider or taller than the limits allow"));
        }
        if w * h > self.max_pixels.min(crate::BK_MAX_PIXELS) {
            return Err(ImagingError::limit("image has more pixels than the limits allow"));
        }
        Ok(())
    }
}
