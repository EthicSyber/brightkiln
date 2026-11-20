//! Colour adjustments, histograms and the automatic tools built on them.
//!
//! Every adjustment is a point operation: each pixel's result depends only on that pixel. Each takes a
//! [`Raster`](super::Raster) and an options struct holding its own settings and an [`AdjustOptions`] (light,
//! dither, threads, cancel), and returns a new raster.
//!
//! **Light.** Under [`Light::Auto`] each adjustment works in the light it is
//! defined in: [`exposure`] and [`white_balance`] (physical: light adds and scales linearly) in linear light;
//! everything else, which is defined on what the eye sees, on the stored values. Every adjustment takes
//! [`Light::Linear`] or [`Light::Stored`] per call.
//!
//! **Colour and alpha.** Adjustments work on straight (not premultiplied) colour: there is no mixing between
//! pixels, so alpha passes through bit for bit (only the alpha operations and the alpha level and curve change
//! it), and transparent pixels keep their (adjusted) colour.
//!
//! **Formats.** The result keeps the input's format, except that CMYK comes back as RGB. Indexed images change
//! their palette and stay indexed (the same result as converting to RGBA first, adjusting and rounding), unless a
//! dither is asked: then they come back as 8-bit RGB, or RGBA when the palette has transparency. Float images keep
//! values outside 0..1 unless an adjustment says it clamps.
//!
//! **Exactness.** Neutral settings (exposure 0, gamma 1, identity levels and curves, saturation 1, …) return a
//! copy of the input (sharing its tiles). Adjustments where each channel's result depends only on its own value
//! (brightness/contrast, exposure, gamma, levels, curves, invert, posterize, per-channel threshold, white
//! balance, the alpha operations, auto levels/contrast and per-channel equalization) run on 8- and 16-bit images
//! through per-code tables. The tables are made by running the float definition over every code, so they give
//! exactly the bytes the float path would. Without dithering, results are rounded to the nearest code (sRGB colour
//! through exact code tables in linear light, as filters do).
//!
//! **Determinism.** No maths library calls (powers and exponentials use the crate's own); counts are exact
//! integers; results are bit-identical for every thread count and on every machine.
//!
//! ```
//! use brightkiln::imaging::adjust::{curves, levels, Curve, Curves, Level, Levels};
//! use brightkiln::imaging::{PixelFormat, Raster};
//!
//! let mut img = Raster::new(64, 48, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.5, 0.8, 1.0]);
//! let same = levels(&img, &Levels::default()).unwrap();
//! assert_eq!(same.to_bytes(), img.to_bytes());
//! let o = Curves { master: Curve::new(vec![[0.0, 0.1], [1.0, 0.9]]), ..Default::default() };
//! let flat = curves(&img, &o).unwrap();
//! assert_eq!(flat.format(), img.format());
//! let l = Levels { master: Level { gamma: 1.5, ..Default::default() }, ..Default::default() };
//! let bright = levels(&img, &l).unwrap();
//! assert!(bright.get_pixel(0, 0).unwrap()[0] > 0.2);
//! ```

mod alpha;
mod color;
pub(crate) mod engine;
pub(crate) mod histogram;
mod tone;

pub use alpha::{alpha_from_grey, alpha_to_grey, multiply_alpha, set_alpha};
pub use color::{
    channel_mixer, color_balance, greyscale, hsl, planckian_xy, vibrance, white_balance, ChannelMixer, ColorBalance,
    Greyscale, Hsl, Vibrance, WhiteBalance,
};
pub use histogram::{
    auto_contrast, auto_contrast_settings, auto_levels, auto_levels_settings, equalize, histogram, AutoLevels,
    ChannelCounts, Equalize, EqualizeBy, Histogram, HistogramOptions,
};
pub use tone::{
    brightness_contrast, curves, exposure, gamma, invert, levels, posterize, threshold, BrightnessContrast, Curve,
    Curves, Exposure, Gamma, Level, Levels, Posterize, Threshold,
};

use super::filter::{FilterOptions, Light};
use super::Dither;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Settings shared by every adjustment.
#[derive(Clone, Debug, Default)]
pub struct AdjustOptions {
    /// Linear light or stored values (default [`Light::Auto`]: the adjustment's own choice).
    pub light: Light,
    /// Dithering when results are rounded to 8 or 16 bits (default none). A dither makes an indexed image come back
    /// as RGB(A); [`Dither::Diffusion`] makes the result as floats first and diffuses on one thread.
    pub dither: Dither,
    /// Threads (0, the default: one per core). Results never depend on it.
    pub threads: usize,
    /// Checked before each tile: once set, the adjustment stops with
    /// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled).
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Equal when every option is, the cancel flags being the same flag (or both absent).
impl PartialEq for AdjustOptions {
    fn eq(&self, o: &AdjustOptions) -> bool {
        let same_flag = match (&self.cancel, &o.cancel) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.light == o.light && self.dither == o.dither && self.threads == o.threads && same_flag
    }
}

impl AdjustOptions {
    /// The same settings as filter options (clamped edges, which point operations never read).
    pub(crate) fn filter(&self) -> FilterOptions {
        FilterOptions {
            light: self.light,
            dither: self.dither,
            threads: self.threads,
            cancel: self.cancel.clone(),
            ..FilterOptions::default()
        }
    }
}

/// Whether every value is finite.
pub(crate) fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}
