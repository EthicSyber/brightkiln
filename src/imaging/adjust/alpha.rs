//! Alpha operations: set, multiply, extract as grey, take from grey.

use super::engine::{run, Ch, PointOp};
use super::AdjustOptions;
use crate::imaging::filter::work::{to_f32, Src, Work};
use crate::imaging::filter::Light;
use crate::imaging::{ConvertOptions, Depth, ImagingError, Mode, PixelFormat, Raster};

/// The image with an alpha channel: grey as grey + alpha, RGB and CMYK as RGBA (`indexed` also as RGBA when
/// set), others as they are.
fn with_alpha(img: &Raster, indexed: bool) -> Result<Raster, ImagingError> {
    let f = img.format();
    let mode = match f.mode {
        Mode::Grey => Mode::GreyAlpha,
        Mode::Rgb | Mode::Cmyk => Mode::Rgba,
        Mode::Indexed if indexed => Mode::Rgba,
        _ => return Ok(img.clone()),
    };
    let depth = if f.mode == Mode::Indexed { Depth::U8 } else { f.depth };
    img.convert(PixelFormat { mode, depth, space: f.space }, &ConvertOptions::default())
}

struct AlphaOp<F: Fn(f32) -> f32 + Sync>(F);

impl<F: Fn(f32) -> f32 + Sync> PointOp for AlphaOp<F> {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            (self.0)(v)
        } else {
            v
        }
    }
}

fn stored(base: &AdjustOptions) -> AdjustOptions {
    AdjustOptions { light: Light::Stored, ..base.clone() }
}

/// Sets alpha to `value` everywhere. Images without alpha gain it (grey → grey + alpha, RGB and CMYK → RGBA);
/// indexed images set it in their palette. Colour is kept exactly (the light setting is unused).
///
/// ```
/// use brightkiln::imaging::adjust::{set_alpha, AdjustOptions};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[10, 20, 30]).unwrap();
/// let out = set_alpha(&img, 0.5, &AdjustOptions::default()).unwrap();
/// assert_eq!(out.format(), PixelFormat::RGBA8);
/// assert_eq!(out.to_bytes(), vec![10, 20, 30, 128]);
/// ```
pub fn set_alpha(img: &Raster, value: f32, base: &AdjustOptions) -> Result<Raster, ImagingError> {
    if !value.is_finite() {
        return Err(ImagingError::invalid("alpha is finite"));
    }
    run(&with_alpha(img, false)?, &stored(base), false, &AlphaOp(|_| value))
}

/// Multiplies alpha by `factor` (images without alpha gain it, as in [`set_alpha`]). Colour is kept exactly.
/// Factor 1 on an image with alpha gives an exact copy.
pub fn multiply_alpha(img: &Raster, factor: f32, base: &AdjustOptions) -> Result<Raster, ImagingError> {
    if !factor.is_finite() {
        return Err(ImagingError::invalid("the alpha factor is finite"));
    }
    if factor == 1.0 && (img.format().mode.has_alpha() || img.format().mode == Mode::Indexed) {
        return Ok(img.clone());
    }
    run(&with_alpha(img, false)?, &stored(base), false, &AlphaOp(|a| a * factor))
}

/// Alpha as a grey image of the same depth (indexed: 8 bits) and colour space, code for code (an image without
/// alpha gives all 1).
pub fn alpha_to_grey(img: &Raster) -> Result<Raster, ImagingError> {
    let f = img.format();
    let depth = if f.mode == Mode::Indexed { Depth::U8 } else { f.depth };
    let out = PixelFormat { mode: Mode::Grey, depth, space: f.space };
    if !f.mode.has_alpha() && f.mode != Mode::Indexed {
        let mut g = Raster::new(img.width(), img.height(), out)?;
        g.fill([1.0; 4]);
        return Ok(g);
    }
    let bpp = f.bytes_per_pixel();
    let db = depth.bytes();
    let pal = img.palette();
    crate::imaging::Runner::new(0).map_tiles(img.width(), img.height(), out, |r, px| {
        let mut row = vec![0u8; r.w as usize * bpp];
        for (j, o) in px.chunks_exact_mut((r.w as usize * db).max(1)).enumerate() {
            img.raw_row(r.x as u32, r.y as u32 + j as u32, &mut row);
            if f.mode == Mode::Indexed {
                for (d, &i) in o.iter_mut().zip(&row) {
                    *d = pal.get(i as usize).map_or(0, |c| c[3]);
                }
            } else {
                for (d, s) in o.chunks_exact_mut(db).zip(row.chunks_exact(bpp)) {
                    d.copy_from_slice(&s[bpp - db..]);
                }
            }
        }
        Ok(())
    })
}

/// Takes alpha from `grey` (the same size; a colour image gives its luma on the stored values), value for value
/// as stored, so a grey image of the same depth gives its codes exactly. Images without alpha gain it, and indexed
/// images become RGBA; colour is kept exactly.
pub fn alpha_from_grey(img: &Raster, grey: &Raster, base: &AdjustOptions) -> Result<Raster, ImagingError> {
    if (grey.width(), grey.height()) != (img.width(), img.height()) {
        return Err(ImagingError::invalid("the grey image has the image's size"));
    }
    let src = with_alpha(img, true)?;
    let gf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: grey.format().space };
    let wk = Work::new(&src, &stored(base).filter(), false)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let nc = wk.nc;
    wk.output(|r| {
        let mut v = wk.read_straight(Src::Image(&src), r)?;
        let mut b = vec![0u8; r.w as usize * r.h as usize * 4];
        grey.read_rect(r, gf, &mut b, r.w as usize * 4)?;
        for (px, g) in v.chunks_exact_mut(nc).zip(to_f32(&b)) {
            px[nc - 1] = g;
        }
        Ok(v)
    })
}
