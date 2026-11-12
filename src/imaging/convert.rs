//! Pixel conversion between formats.

use super::dither::{self, Diffusion};
use super::math::{linear_to_srgb_f64, srgb16_table, srgb8_table, srgb_to_linear_f64};
use super::{ColorSpace, Depth, Dither, ImagingError, Mode, PixelFormat};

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
    /// Dithering when precision shrinks (default none); see [`Dither`].
    pub dither: Dither,
    /// Threads for whole-raster conversions (0, the default: one per core). Results never depend on it; error
    /// diffusion always runs on one thread.
    pub threads: usize,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        ConvertOptions {
            background: None,
            luma_weights: [0.2126, 0.7152, 0.0722],
            luma_linear: false,
            palette: None,
            dither: Dither::None,
            threads: 0,
        }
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
        Mode::Cmyk => {
            let k = 1.0 - rd(px, 3, fmt.depth);
            let ch = |i: usize| {
                let v = (1.0 - rd(px, i, fmt.depth)) * k;
                if lin {
                    srgb_to_linear_f64(v as f64) as f32
                } else {
                    v
                }
            };
            [ch(0), ch(1), ch(2), 1.0]
        }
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

/// Stores one channel and returns the value stored, normalized.
fn wr(out: &mut [u8], i: usize, depth: Depth, v: f32) -> f32 {
    match depth {
        Depth::U8 => {
            let q = quant(v, 255.0);
            out[i] = q as u8;
            q / 255.0
        }
        Depth::U16 => {
            let q = quant(v, 65535.0);
            out[2 * i..2 * i + 2].copy_from_slice(&(q as u16).to_ne_bytes());
            q / 65535.0
        }
        Depth::F32 => {
            out[4 * i..4 * i + 4].copy_from_slice(&v.to_ne_bytes());
            v
        }
    }
}

/// Squared distance between two colours with premultiplied alpha: red, green and blue times alpha, plus alpha
/// times 255, so a transparent pixel's colour does not count.
pub(crate) fn dist(a: [u8; 4], b: [u8; 4]) -> u64 {
    let mut d = 0u64;
    for (x, y) in a.iter().zip(b).take(3) {
        let e = *x as i64 * a[3] as i64 - y as i64 * b[3] as i64;
        d += (e * e) as u64;
    }
    let e = (a[3] as i64 - b[3] as i64) * 255;
    d + (e * e) as u64
}

/// The index of the palette colour nearest to `c` by [`dist`] (first on a tie; 0 for an empty palette).
pub(crate) fn nearest(pal: &[[u8; 4]], c: [u8; 4]) -> u8 {
    let mut best = (u64::MAX, 0usize);
    for (i, p) in pal.iter().enumerate() {
        let d = dist(*p, c);
        if d < best.0 {
            best = (d, i);
            if d == 0 {
                break;
            }
        }
    }
    best.1 as u8
}

/// A small direct-mapped cache of nearest-palette lookups (one per conversion run).
struct Cache(Vec<(u32, u16)>);

impl Cache {
    const SIZE: usize = 1024;

    fn new(on: bool) -> Cache {
        Cache(if on { vec![(0, u16::MAX); Cache::SIZE] } else { Vec::new() })
    }

    fn get(&mut self, pal: &[[u8; 4]], c: [u8; 4]) -> u8 {
        if self.0.is_empty() {
            return nearest(pal, c);
        }
        let key = u32::from_be_bytes(c);
        let slot = (key.wrapping_mul(0x9e37_79b1) >> 22) as usize;
        let (k, v) = self.0[slot];
        if k == key && v != u16::MAX {
            return v as u8;
        }
        let i = nearest(pal, c);
        self.0[slot] = (key, i as u16);
        i
    }
}

/// The median distance (normalized) from each palette entry to its nearest other entry.
fn palette_spacing(pal: &[[u8; 4]]) -> f32 {
    if pal.len() < 2 {
        return 0.0;
    }
    let mut d: Vec<u64> = pal
        .iter()
        .enumerate()
        .map(|(i, a)| pal.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| dist(*a, *b)).min().unwrap_or(0))
        .collect();
    d.sort_unstable();
    ((d[d.len() / 2] as f64).sqrt() / 65025.0) as f32
}

fn rank(d: Depth) -> u8 {
    match d {
        Depth::U8 => 0,
        Depth::U16 => 1,
        Depth::F32 => 2,
    }
}

/// Ordered dithering prepared for one conversion: matrix side, threshold offsets and amount.
type Ordered = (usize, Vec<f32>, f32);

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
    ordered: Option<Ordered>,
    diffusion: Option<(dither::DiffusionKernel, bool)>,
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
        let copy = s == d && s.mode != Mode::Indexed;
        let luma = s.mode.has_color() && !d.mode.has_color();
        let early_lin =
            s.space == ColorSpace::Srgb && if luma { opts.luma_linear } else { d.space == ColorSpace::Linear };
        let dpal = opts.palette.clone().unwrap_or_default();
        let s_rank = if s.mode == Mode::Indexed { 0 } else { rank(s.depth) };
        let shrink = !copy && !copy_index && if d.mode == Mode::Indexed { true } else { rank(d.depth) < s_rank };
        let (ordered, diffusion) = match opts.dither {
            Dither::None => (None, None),
            Dither::Ordered { size, amount } => {
                let offs = dither::bayer(size)
                    .ok_or_else(|| ImagingError::invalid("an ordered dither's size is 2, 4, 8 or 16"))?;
                if let Some(a) = amount {
                    if !(a.is_finite() && a >= 0.0) {
                        return Err(ImagingError::invalid("a dither amount is finite and not negative"));
                    }
                }
                let auto = || match (d.mode, d.depth) {
                    (Mode::Indexed, _) => palette_spacing(&dpal),
                    (_, Depth::U8) => 1.0 / 255.0,
                    (_, Depth::U16) => 1.0 / 65535.0,
                    (_, Depth::F32) => 0.0,
                };
                let amount = amount.unwrap_or_else(auto);
                (shrink.then_some((size as usize, offs, amount)), None)
            }
            Dither::Diffusion { kernel, serpentine } => (None, shrink.then_some((kernel, serpentine))),
        };
        Ok(Converter {
            s,
            spal: spal.to_vec(),
            d,
            dpal,
            copy,
            copy_index,
            early_lin,
            luma,
            ordered,
            diffusion,
            opts: opts.clone(),
        })
    }

    /// A fresh error-diffusion state for rows of `w` pixels, if this conversion diffuses error.
    pub(crate) fn diffusion(&self, w: usize) -> Option<Diffusion> {
        self.diffusion.map(|(k, serp)| Diffusion::new(k, serp, w))
    }

    /// Converts pixels from `src` (format `s`) into `dst` (format `d`); both hold the same number of pixels, the
    /// first at image position (`x`, `y`) in a row running right (where ordered dithering takes its threshold).
    pub(crate) fn run(&self, src: &[u8], dst: &mut [u8], x: u32, y: u32) {
        if self.copy || self.copy_index {
            dst.copy_from_slice(src);
            return;
        }
        let (sb, db) = (self.s.bytes_per_pixel(), self.d.bytes_per_pixel());
        let mut cache = Cache::new(self.d.mode == Mode::Indexed && src.len() / sb > 8);
        for (i, (sp, dp)) in src.chunks_exact(sb).zip(dst.chunks_exact_mut(db)).enumerate() {
            let mut v = self.pixel(sp);
            if let Some((n, offs, amount)) = &self.ordered {
                let off = offs[(y as usize % n) * n + (x as usize + i) % n] * amount;
                for (c, val) in v.iter_mut().enumerate() {
                    if c < 3 || (*val != 0.0 && *val != 1.0) {
                        *val += off;
                    }
                }
            }
            self.store(v, dp, &mut cache);
        }
    }

    /// Converts one row with error diffusion, in the state's direction for this row, then moves the state on.
    pub(crate) fn diffuse_row(&self, st: &mut Diffusion, src: &[u8], dst: &mut [u8]) {
        let (sb, db) = (self.s.bytes_per_pixel(), self.d.bytes_per_pixel());
        let n = src.len() / sb;
        let mut cache = Cache::new(self.d.mode == Mode::Indexed);
        let rev = st.reversed();
        for k in 0..n {
            let x = if rev { n - 1 - k } else { k };
            let mut v = self.pixel(&src[x * sb..(x + 1) * sb]);
            let keep_alpha = v[3] == 0.0 || v[3] == 1.0;
            let e = st.take(x);
            for (c, (val, e)) in v.iter_mut().zip(e).enumerate() {
                if c < 3 || !keep_alpha {
                    *val += e;
                }
                *val = if val.is_nan() { 0.0 } else { val.clamp(0.0, 1.0) };
            }
            let q = self.store(v, &mut dst[x * db..(x + 1) * db], &mut cache);
            let mut err = [0.0f32; 4];
            for (c, ((e, val), q)) in err.iter_mut().zip(v).zip(q).enumerate() {
                if c < 3 || !keep_alpha {
                    *e = val - q;
                }
            }
            st.spread(x, err);
        }
        st.next_row();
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

    /// Stores one pixel and returns what was stored, normalized (channels the target lacks keep `v`'s values).
    fn store(&self, v: [f32; 4], dp: &mut [u8], cache: &mut Cache) -> [f32; 4] {
        let dd = self.d.depth;
        let mut q = v;
        match self.d.mode {
            Mode::Grey => q[0] = wr(dp, 0, dd, v[0]),
            Mode::GreyAlpha => {
                q[0] = wr(dp, 0, dd, v[0]);
                q[3] = wr(dp, 1, dd, v[3]);
            }
            Mode::Rgb | Mode::Rgba => {
                let n = self.d.mode.channels();
                for (i, (qc, vc)) in q.iter_mut().zip(v).enumerate().take(n) {
                    *qc = wr(dp, i, dd, vc);
                }
            }
            Mode::Cmyk => {
                let rgb = [0, 1, 2].map(|i| if v[i].is_nan() { 0.0 } else { v[i].clamp(0.0, 1.0) });
                let k = 1.0 - rgb[0].max(rgb[1]).max(rgb[2]);
                let ink = |c: f32| if k >= 1.0 { 0.0 } else { (1.0 - c - k) / (1.0 - k) };
                let (c0, c1, c2) = (wr(dp, 0, dd, ink(rgb[0])), wr(dp, 1, dd, ink(rgb[1])), wr(dp, 2, dd, ink(rgb[2])));
                let kk = 1.0 - wr(dp, 3, dd, k);
                q[0] = (1.0 - c0) * kk;
                q[1] = (1.0 - c1) * kk;
                q[2] = (1.0 - c2) * kk;
            }
            Mode::Indexed => {
                let c = [0, 1, 2, 3].map(|i| quant(v[i], 255.0) as u8);
                let i = cache.get(&self.dpal, c);
                dp[0] = i;
                let p = self.dpal.get(i as usize).copied().unwrap_or([0; 4]);
                q = p.map(|b| b as f32 / 255.0);
            }
        }
        q
    }
}

/// One colour (straight, normalized RGBA in `fmt`'s colour space) encoded as a pixel of `fmt`.
pub(crate) fn encode_color(c: [f32; 4], fmt: PixelFormat, opts: &ConvertOptions) -> Result<Vec<u8>, ImagingError> {
    let src = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: fmt.space };
    let o = ConvertOptions { dither: Dither::None, palette: None, ..opts.clone() };
    let conv = Converter::new(src, &[], fmt, &o)?;
    let mut px = [0u8; 16];
    for (i, v) in c.iter().enumerate() {
        px[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
    }
    let mut out = vec![0u8; fmt.bytes_per_pixel()];
    conv.run(&px, &mut out, 0, 0);
    Ok(out)
}
