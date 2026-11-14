//! Resampling: resizing with a choice of kernels, sub-pixel crops, and whole-pixel crops and padding.
//!
//! **Coordinates.** Source pixel `k` covers `k..k + 1` along each axis, with its centre at `k + 0.5`. A resize maps
//! a source window (the whole image unless [`Resize::src`] says otherwise) onto the output, so output pixel `i` of
//! `n` has its centre at `x0 + (i + 0.5) · span / n` in the source.
//!
//! **Kernels.** [`Sampler`] picks the kernel: [`Nearest`](Sampler::Nearest) takes the source pixel under each
//! output centre unchanged (an exact pick, in every format); the others weigh the source pixels around it. When an
//! axis shrinks by a factor, the kernel is widened by that factor, so every source pixel counts and fine detail does
//! not alias; when it grows, the kernel is used as it is. [`Box`](Sampler::Box) weighs source pixels by how much of
//! each the output pixel's footprint covers (area averaging). Weights are normalized to sum to 1 for each output
//! pixel. Where a kernel reaches past the source, [`FilterOptions::edge`] decides what it reads (default
//! [`Edge::Clamp`](crate::imaging::Edge::Clamp)).
//!
//! **How a resize runs.** Exactly as the filters of [`filter`](super::filter) do: linear light by default
//! ([`Light`](super::filter::Light)), colour premultiplied by alpha, two separable passes (the axis that shrinks
//! more first) through a float intermediate, then the result rounded back to the input's depth with the dither
//! asked for. Indexed and CMYK images come back as RGB (RGBA when the palette has transparency), except with
//! [`Sampler::Nearest`], which keeps the format and palette (an indexed image with a
//! [`Transparent`](crate::imaging::Edge::Transparent) or [`Constant`](crate::imaging::Edge::Constant) edge is
//! converted first, as there is no index for the edge colour). Float results keep values outside 0..1 (kernels with
//! negative lobes overshoot at sharp edges); 8- and 16-bit results are clamped.
//!
//! A resize at scale 1 with a whole-pixel offset is an exact copy with every kernel (Mitchell, which is not
//! interpolating, would otherwise soften the image). Results are bit-identical for every thread count.
//!
//! ```
//! use brightkiln::imaging::resample::{resize, Resize, Sampler};
//! use brightkiln::imaging::{PixelFormat, Raster};
//!
//! let mut img = Raster::new(640, 480, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.5, 0.8, 1.0]);
//! let thumb = resize(&img, 160, 120, &Resize::default()).unwrap(); // Lanczos 3, linear light
//! assert_eq!((thumb.width(), thumb.height()), (160, 120));
//! assert_eq!(thumb.get_pixel(80, 60), img.get_pixel(0, 0)); // a flat image stays flat
//! let blocky = resize(&img, 1280, 960, &Resize { sampler: Sampler::Nearest, ..Default::default() }).unwrap();
//! assert_eq!(blocky.format(), img.format());
//! ```

mod crop;
mod kernel;
mod resize;

pub use resize::{crop_subpixel, resize, resize_by};

use super::filter::FilterOptions;
use super::{Depth, Mode, PixelFormat, Raster};

/// The kernel a resample weighs source pixels with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sampler {
    /// The source pixel under the output centre, unchanged.
    Nearest,
    /// Linear interpolation (the triangle kernel, radius 1).
    Bilinear,
    /// The Catmull–Rom cubic (B = 0, C = 0.5, radius 2): sharp, interpolating, slight overshoot.
    CatmullRom,
    /// The Mitchell–Netravali cubic (B = C = 1/3, radius 2): a balance of blur and ringing; not interpolating.
    Mitchell,
    /// The Lanczos window with 3 lobes (radius 3): the sharpest here, with some ringing at hard edges (the
    /// default).
    #[default]
    Lanczos3,
    /// Area averaging: each output pixel is the mean of the source area it covers (for downscaling; growing
    /// gives sharp blocks with blended seams).
    Box,
}

/// Options for [`resize`], [`resize_by`] and [`crop_subpixel`].
#[derive(Clone, Debug, Default)]
pub struct Resize {
    /// The kernel (default [`Sampler::Lanczos3`]).
    pub sampler: Sampler,
    /// The source window `[x, y, w, h]` mapped onto the output, in source pixels, which may be fractional and may
    /// reach outside the image (default: the whole image).
    pub src: Option<[f64; 4]>,
    /// The edge, the light (linear by default, as for blurs), dither, threads and cancel flag.
    pub base: FilterOptions,
}

/// The format a resampled (not picked) image comes back in: indexed images as 8-bit RGB, or RGBA when the
/// palette has transparency; CMYK as RGB; everything else as it is.
pub(crate) fn result_format(img: &Raster) -> PixelFormat {
    let f = img.format();
    match f.mode {
        Mode::Indexed => {
            let mode = if img.palette().iter().any(|c| c[3] != 255) { Mode::Rgba } else { Mode::Rgb };
            PixelFormat { mode, depth: Depth::U8, space: f.space }
        }
        Mode::Cmyk => PixelFormat { mode: Mode::Rgb, ..f },
        _ => f,
    }
}
