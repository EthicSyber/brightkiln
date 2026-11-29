//! Filters: convolution, blurs, sharpening, edge detection, noise, the median and morphology.
//!
//! Every filter takes a [`Raster`](super::Raster) and an options struct and returns a new raster in the input's
//! format (indexed and CMYK input come back as RGB, or RGBA when the palette has transparency, never
//! re-quantized). The options hold the operation's own settings plus a [`FilterOptions`]: how pixels beyond the
//! edges read ([`Edge`]), which values are filtered ([`Light`]), dithering when results are rounded back to 8 or
//! 16 bits, the thread count and a cancel flag.
//!
//! **How a filter runs.** The result is made tile by tile. Each tile's input, with the margin the filter reaches,
//! is read as 32-bit floats in the working space: linear light for blurs and sharpening (unless
//! [`Light::Stored`] is asked), or the stored values for edges, noise, the median and morphology. Colour is
//! premultiplied by alpha, so the colour of transparent pixels never bleeds into their neighbours (the median and
//! morphology instead leave transparent neighbours out of colour). After filtering, colour is divided by alpha
//! again (fully transparent results get colour 0), converted back to the input's colour space and depth and
//! rounded.
//! Float images keep values outside 0..1. Separable filters run as a row pass into a float buffer covering the
//! image (16 bytes per pixel for RGBA) and a column pass.
//!
//! **Determinism.** Sums run in a fixed order in f32 (box running sums in f64), with no maths library calls, so
//! a result is bit-identical for every thread count and on every machine.
//!
//! ```
//! use brightkiln::imaging::filter::{gaussian_blur, unsharp_mask, GaussianBlur, UnsharpMask};
//! use brightkiln::imaging::{Edge, PixelFormat, Raster};
//!
//! let mut img = Raster::new(64, 48, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.6, 0.9, 1.0]);
//! let mut o = GaussianBlur::new(3.0);
//! o.base.edge = Edge::Reflect;
//! let soft = gaussian_blur(&img, &o).unwrap();
//! assert_eq!(soft.format(), img.format());
//! assert_eq!(soft.to_bytes(), img.to_bytes()); // a flat image stays flat
//! let crisp = unsharp_mask(&soft, &UnsharpMask { amount: 0.8, ..Default::default() }).unwrap();
//! assert_eq!(crisp.width(), 64);
//! ```

mod blur;
mod edges;
mod kernel;
mod line;
mod morph;
mod noise;
mod rank;
mod shape;
mod sharpen;
pub(crate) mod work;

pub use blur::{box_blur, gaussian_blur, BlurMethod, BoxBlur, GaussianBlur, GAUSSIAN_EXACT_MAX_SIGMA};
pub use edges::{detect_edges, EdgeDetect, EdgeOperator, Edges};
pub use kernel::{convolve, Convolve, Kernel};
pub use morph::{morphology, Channels, MorphOp, Morphology, MORPHOLOGY_MAX_RADIUS};
pub use noise::{add_noise, AddNoise, NoiseKind};
pub use rank::{median, Median, MEDIAN_MAX_RADIUS, MEDIAN_MAX_RADIUS_F32};
pub use shape::Shape;

/// The checks a median or morphology window makes on its shape and radius (for the batch text form).
pub(crate) fn window_check(shape: &Shape, radius: u32, max_radius: u32) -> Result<(), crate::imaging::ImagingError> {
    shape::Window::check(shape, radius, max_radius)
}
pub(crate) use noise::add_noise_at;
pub use sharpen::{sharpen, unsharp_mask, Sharpen, UnsharpMask};

/// How far a Gaussian blur's result reaches on one side of a pixel (none for settings it refuses).
pub(crate) fn gaussian_reach(sigma: f32, method: BlurMethod) -> Option<usize> {
    blur::gaussian_line(sigma, method).ok().map(|l| {
        let (a, b) = l.reach();
        a.max(b)
    })
}

/// How far a median or morphology window reaches on one side of a pixel (none for settings it refuses).
pub(crate) fn window_reach(shape: &Shape, radius: u32, max_radius: u32) -> Option<usize> {
    shape::Window::new(shape, radius, max_radius).ok().map(|w| w.left.max(w.right).max(w.up).max(w.down))
}

use super::{Dither, Edge};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Which values a filter works on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Light {
    /// The operation's own choice (the default): linear light for blurs, sharpening and smoothing kernels, the
    /// stored values for other kernels; each operation's documentation says which.
    #[default]
    Auto,
    /// Linear light: sRGB-encoded values are decoded first and encoded again afterwards. Physically right for
    /// blurring (a blurred light edge keeps its brightness).
    Linear,
    /// The values as stored (sRGB-encoded for sRGB images), as most older software filters.
    Stored,
}

/// Settings shared by every filter.
#[derive(Clone, Debug, Default)]
pub struct FilterOptions {
    /// What pixels beyond the image read as (default [`Edge::Clamp`]). An [`Edge::Constant`] colour is given in
    /// the image's own colour space.
    pub edge: Edge,
    /// Linear light or stored values (default [`Light::Auto`]).
    pub light: Light,
    /// Dithering when results are rounded to 8 or 16 bits (default none). [`Dither::Diffusion`] makes the
    /// result as floats first and diffuses on one thread.
    pub dither: Dither,
    /// Threads (0, the default: one per core). Results never depend on it.
    pub threads: usize,
    /// Checked before each tile: once set, the filter stops with
    /// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled).
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Equal when every option is, the cancel flags being the same flag (or both absent).
impl PartialEq for FilterOptions {
    fn eq(&self, o: &FilterOptions) -> bool {
        let same_flag = match (&self.cancel, &o.cancel) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.edge == o.edge
            && self.light == o.light
            && self.dither == o.dither
            && self.threads == o.threads
            && same_flag
    }
}
