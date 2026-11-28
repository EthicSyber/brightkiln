//! Resampling: resizing with a choice of kernels, sub-pixel crops, whole-pixel crops and padding, and affine
//! transforms (rotation, shear, any 2 × 3 matrix) with lossless quarter turns and mirrors.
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
//! interpolating, would otherwise soften the image). A [`Sampler::Box`] resize by whole factors along both axes
//! from a whole-pixel window inside the image, on the stored values ([`Light::Stored`](super::filter::Light)) of
//! an 8- or 16-bit image without dither, is computed in integers: each result is the exact mean of its block
//! rounded to the nearest code (halves up; with alpha, colour is the alpha-weighted mean). Results are
//! bit-identical for every thread count.
//!
//! **Affine transforms.** [`transform`] maps an image through an [`Affine`] matrix (source to output, in the same
//! pixel-area coordinates) into a [`Frame`]: the fitted bounds by default, the source size, or any rectangle.
//! [`rotate`] turns about the centre. Each output pixel's centre is mapped back through the inverse matrix;
//! with [`Sampler::Nearest`] the stored pixel under it is picked (every format kept, as for resizing; an indexed
//! image is converted only when a pick may fall outside it and the edge is a colour). The other kernels weigh
//! the source pixels at offset `d` from the mapped centre by `k(e₁)·k(e₂)`, `e = B·d`, where `B = V·min(Σ, 1)·Vᵀ`
//! comes from the singular value decomposition of the matrix's linear part: the identity when nothing shrinks
//! (a rotation weighs a square window aligned with the source), and stretched along each direction that shrinks
//! by its factor (so detail does not alias). Kernel values come from a fixed table of 4096 steps per pixel
//! (bilinear and box are computed exactly); in 2D, box is the box kernel through `B`, not exact area overlap.
//! Weights are normalized for each pixel. The edge defaults to [`Edge::Transparent`](crate::imaging::Edge): the
//! format is kept, so an RGB image gets black corners (convert it to RGBA first for transparent ones), and a
//! pixel whose window lies wholly outside the image is the edge colour exactly.
//!
//! Some maps take a shorter road. Turns by multiples of 90°, mirrors and transposes (signed permutation
//! matrices) with whole-pixel offsets are byte moves ([`Raster::orient`] plus a crop or pad through the edge):
//! the format is kept, nothing is dithered, and the identity is an exact copy with every kernel. Maps that only
//! scale along the axes (after any such turn or mirror) run as a separable [`resize`] of the turned image.
//!
//! ```
//! use brightkiln::imaging::resample::{rotate, transform, Affine, Frame, Sampler, Transform};
//! use brightkiln::imaging::{PixelFormat, Raster};
//!
//! let mut img = Raster::new(64, 48, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.5, 0.8, 1.0]);
//! let turned = rotate(&img, 17.0, &Transform::default()).unwrap(); // Lanczos 3, transparent corners
//! assert_eq!(turned.get_pixel(0, 0).unwrap()[3], 0.0);
//! let m = Affine::shear(0.3, 0.0).then(&Affine::scale(0.5, 0.5));
//! let t = Transform { sampler: Sampler::Bilinear, frame: Frame::Same, ..Default::default() };
//! let sheared = transform(&img, &m, &t).unwrap();
//! assert_eq!((sheared.width(), sheared.height()), (64, 48));
//! ```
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

mod affine;
pub(crate) mod crop;
mod kernel;
mod project;
mod resize;
mod transform;

pub use affine::Affine;
pub use project::{project, Projective};
pub use resize::{crop_subpixel, resize, resize_by};
pub use transform::{rotate, transform, Frame, Transform};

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
#[derive(Clone, Debug, PartialEq, Default)]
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
