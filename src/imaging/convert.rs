//! Pixel conversion between formats.

use super::math::{linear_to_srgb_f64, srgb16_table, srgb8_table, srgb_to_linear_f64};
use super::{ColorSpace, Depth, ImagingError, Mode, PixelFormat};

/// Options for converting pixels between formats.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertOptions {
    /// When alpha is dropped (RGBA to RGB, say), composite onto this straight RGBA colour, given in the target's
    /// colour space and normalized (0.0..=1.0); `None` (the default) simply drops alpha.
    pub background: Option<[f32; 4]>,
    /// Weights of red, green and blue when colour becomes grey (default Rec. 709: 0.2126, 0.7152, 0.0722).
    pub luma_weights: [f32; 3],
    /// Compute grey in linear light (true luminance) rather than on the stored sRGB values (luma, the default).
    pub luma_linear: bool,
    /// The palette to map colours onto when converting to indexed pixels (nearest colour, first on a tie).
    pub palette: Option<Vec<[u8; 4]>>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        ConvertOptions { background: None, luma_weights: [0.2126, 0.7152, 0.0722], luma_linear: false, palette: None }
    }
}

fn rd(px: &[u8], i: usize, depth: Depth) -> f32 {
    match depth {
        Depth::U8 => px[i] as f32 / 255.0,
        Depth::U16 => u16::from_ne_bytes([px[2 * i], px[2 * i + 1]]) as f32 / 65535.0,
        Depth::F32 => f32::from_ne_bytes([px[4 * i], px[4 * i + 1], px[4 * i + 2], px[4 * i + 3]]),
    }
}

fn rd_lin(px: &[u8], i: usize, depth: Depth) -> f32 {
    match depth {
        Depth::U8 => srgb8_table()[px[i] as usize],
        Depth::U16 => srgb16_table()[u16::from_ne_bytes([px[2 * i], px[2 * i + 1]]) as usize],
        Depth::F32 => srgb_to_linear_f64(rd(px, i, depth) as f64) as f32,
    }
}

/// Loads one pixel as RGBA, normalized, in its own colour space.
pub(crate) fn load(px: &[u8], fmt: PixelFormat, pal: &[[u8; 4]]) -> [f32; 4] {
    load_with(px, fmt, pal, false)
}

fn load_with(px: &[u8], fmt: PixelFormat, pal: &[[u8; 4]], lin: bool) -> [f32; 4] {
    let r = |i: usize| if lin { rd_lin(px, i, fmt.depth) } else { rd(px, i, fmt.depth) };
    match fmt.mode {
        Mode::Grey => {
            let g = r(0);
            [g, g, g, 1.0]
        }
        Mode::GreyAlpha => {
            let g = r(0);
            [g, g, g, rd(px, 1, fmt.depth)]
        }
        Mode::Rgb => [r(0), r(1), r(2), 1.0],
        Mode::Rgba => [r(0), r(1), r(2), rd(px, 3, fmt.depth)],
        Mode::Indexed => match pal.get(px[0] as usize) {
            Some(c) => {
                let f = |v: u8| if lin { srgb8_table()[v as usize] } else { v as f32 / 255.0 };
                [f(c[0]), f(c[1]), f(c[2]), c[3] as f32 / 255.0]
            }
            None => [0.0; 4],
        },
    }
}

fn quant(v: f32, max: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        (v.clamp(0.0, 1.0) * max).round()
    }
}

fn wr(out: &mut [u8], i: usize, depth: Depth, v: f32) {
    match depth {
        Depth::U8 => out[i] = quant(v, 255.0) as u8,
        Depth::U16 => out[2 * i..2 * i + 2].copy_from_slice(&(quant(v, 65535.0) as u16).to_ne_bytes()),
        Depth::F32 => out[4 * i..4 * i + 4].copy_from_slice(&v.to_ne_bytes()),
    }
}

/// The index of the palette colour nearest to `c` (first on a tie; 0 for an empty palette).
pub(crate) fn nearest(pal: &[[u8; 4]], c: [u8; 4]) -> u8 {
    let mut best = (u32::MAX, 0usize);
    for (i, p) in pal.iter().enumerate() {
        let d: u32 = (0..4).map(|k| (p[k] as i32 - c[k] as i32).pow(2) as u32).sum();
        if d < best.0 {
            best = (d, i);
            if d == 0 {
                break;
            }
        }
    }
    best.1 as u8
}

/// A prepared conversion from one format to another.
pub(crate) struct Converter {
    s: PixelFormat,
    spal: Vec<[u8; 4]>,
    d: PixelFormat,
    dpal: Vec<[u8; 4]>,
    copy: bool,
    copy_index: bool,
    early_lin: bool,
    luma: bool,
    opts: ConvertOptions,
}

impl Converter {
    pub(crate) fn new(
        s: PixelFormat,
        spal: &[[u8; 4]],
        d: PixelFormat,
        opts: &ConvertOptions,
    ) -> Result<Converter, ImagingError> {
        if d.mode == Mode::Indexed && s.mode != Mode::Indexed && opts.palette.is_none() {
            return Err(ImagingError::invalid("converting to indexed pixels needs a palette"));
        }
        let remap =
            s.mode == Mode::Indexed && d.mode == Mode::Indexed && opts.palette.as_deref().is_some_and(|p| p != spal);
        let copy_index = s.mode == Mode::Indexed && d.mode == Mode::Indexed && !remap;
        let luma = s.mode.has_color() && !d.mode.has_color();
        let early_lin =
            s.space == ColorSpace::Srgb && if luma { opts.luma_linear } else { d.space == ColorSpace::Linear };
        Ok(Converter {
            s,
            spal: spal.to_vec(),
            d,
            dpal: opts.palette.clone().unwrap_or_default(),
            copy: s == d && s.mode != Mode::Indexed,
            copy_index,
            early_lin,
            luma,
            opts: opts.clone(),
        })
    }

    /// Converts pixels from `src` (format `s`) into `dst` (format `d`); both hold the same number of pixels.
    pub(crate) fn run(&self, src: &[u8], dst: &mut [u8]) {
        if self.copy || self.copy_index {
            dst.copy_from_slice(src);
            return;
        }
        let (sb, db) = (self.s.bytes_per_pixel(), self.d.bytes_per_pixel());
        for (sp, dp) in src.chunks_exact(sb).zip(dst.chunks_exact_mut(db)) {
            let v = self.pixel(sp);
            self.store(v, dp);
        }
    }

    fn pixel(&self, sp: &[u8]) -> [f32; 4] {
        let mut v = load_with(sp, self.s, &self.spal, self.early_lin);
        let mut space = if self.early_lin { ColorSpace::Linear } else { self.s.space };
        if self.luma {
            if self.opts.luma_linear && space == ColorSpace::Srgb {
                for c in v.iter_mut().take(3) {
                    *c = srgb_to_linear_f64(*c as f64) as f32;
                }
                space = ColorSpace::Linear;
            }
            let w = self.opts.luma_weights;
            let y = w[0] * v[0] + w[1] * v[1] + w[2] * v[2];
            v = [y, y, y, v[3]];
        }
        if space != self.d.space {
            for c in v.iter_mut().take(3) {
                *c = match self.d.space {
                    ColorSpace::Linear => srgb_to_linear_f64(*c as f64) as f32,
                    ColorSpace::Srgb => linear_to_srgb_f64(*c as f64) as f32,
                };
            }
        }
        if !self.d.mode.has_alpha() && self.d.mode != Mode::Indexed {
            if let Some(bg) = self.opts.background {
                let a = v[3];
                for (c, b) in v.iter_mut().zip(bg.iter()).take(3) {
                    *c = *c * a + *b * (1.0 - a);
                }
                v[3] = 1.0;
            }
        }
        v
    }

    fn store(&self, v: [f32; 4], dp: &mut [u8]) {
        let dd = self.d.depth;
        match self.d.mode {
            Mode::Grey => wr(dp, 0, dd, v[0]),
            Mode::GreyAlpha => {
                wr(dp, 0, dd, v[0]);
                wr(dp, 1, dd, v[3]);
            }
            Mode::Rgb => (0..3).for_each(|i| wr(dp, i, dd, v[i])),
            Mode::Rgba => (0..4).for_each(|i| wr(dp, i, dd, v[i])),
            Mode::Indexed => {
                let c = [0, 1, 2, 3].map(|i| quant(v[i], 255.0) as u8);
                dp[0] = nearest(&self.dpal, c);
            }
        }
    }
}
