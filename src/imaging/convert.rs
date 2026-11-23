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

/// One cell of [`Nearest`]: its candidate entries, once made.
type Cell = std::sync::OnceLock<Box<[u8]>>;

/// An exact, faster [`nearest`] for one palette: colours fall into cells (32 levels of red, green and blue by five
/// bands of alpha), and each cell keeps, in palette order, the entries that can be nearest to some colour in it
/// (built the first time the cell is used). A lookup measures only those, so it finds the same entry as the full
/// scan, the first on a tie (4j2a).
pub(crate) struct Nearest {
    pal: Vec<[u8; 4]>,
    /// The answer for fully clear colours (all the same point by [`dist`]).
    clear: u8,
    /// Lookups so far by the full scan: the cells are made only for conversions past [`Nearest::WARM`] of them.
    scans: std::sync::atomic::AtomicUsize,
    cells: std::sync::OnceLock<Box<[Cell]>>,
}

impl Nearest {
    /// Palettes this small are measured whole.
    const LINEAR: usize = 12;
    /// Bits of red, green and blue that pick a cell.
    const BITS: usize = 5;
    const SIDE: usize = 1 << Nearest::BITS;
    const CELLS: usize = Nearest::SIDE * Nearest::SIDE * Nearest::SIDE;
    /// Lookups by the full scan before the cells are made (small images never make them).
    const WARM: usize = 1024;

    /// The search for `pal`, or `None` where the plain scan is as quick.
    pub(crate) fn new(pal: &[[u8; 4]]) -> Option<Nearest> {
        if pal.len() <= Nearest::LINEAR || pal.len() > 256 {
            return None;
        }
        let (scans, cells) = (std::sync::atomic::AtomicUsize::new(0), std::sync::OnceLock::new());
        Some(Nearest { pal: pal.to_vec(), clear: nearest(pal, [0; 4]), scans, cells })
    }

    /// The alpha band of `a` (not 0): 255 alone, then four bands of 1 to 254.
    fn band(a: u8) -> usize {
        if a == 255 {
            0
        } else {
            1 + (a as usize - 1) / 64
        }
    }

    pub(crate) fn find(&self, c: [u8; 4]) -> u8 {
        if c[3] == 0 {
            return self.clear;
        }
        let sh = 8 - Nearest::BITS;
        let rgb =
            ((c[0] as usize >> sh) * Nearest::SIDE + (c[1] as usize >> sh)) * Nearest::SIDE + (c[2] as usize >> sh);
        let cell = Nearest::band(c[3]) * Nearest::CELLS + rgb;
        let cells = match self.cells.get() {
            Some(cells) => cells,
            None if self.scans.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < Nearest::WARM => {
                return nearest(&self.pal, c);
            }
            None => self.cells.get_or_init(|| (0..5 * Nearest::CELLS).map(|_| std::sync::OnceLock::new()).collect()),
        };
        let cand = cells[cell].get_or_init(|| self.candidates(c));
        let mut best = (u64::MAX, 0u8);
        for &i in cand.iter() {
            let d = dist(self.pal[i as usize], c);
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }

    /// The entries that can be nearest to some colour of `c`'s cell: those whose least distance to the cell's box
    /// (in [`dist`]'s premultiplied space) is at most the smallest greatest distance of any entry.
    fn candidates(&self, c: [u8; 4]) -> Box<[u8]> {
        let (a0, a1) = match Nearest::band(c[3]) {
            0 => (255u64, 255u64),
            b => (1 + 64 * (b as u64 - 1), (64 * b as u64).min(254)),
        };
        // the box: each colour coordinate (value times alpha) and the alpha coordinate (times 255)
        let mut lo = [0u64; 4];
        let mut hi = [0u64; 4];
        let sh = 8 - Nearest::BITS;
        for k in 0..3 {
            let v0 = (c[k] as u64 >> sh) << sh;
            lo[k] = v0 * a0;
            hi[k] = (v0 + (1 << sh) - 1) * a1;
        }
        (lo[3], hi[3]) = (a0 * 255, a1 * 255);
        let point = |p: [u8; 4]| [0, 1, 2].map(|k| p[k] as u64 * p[3] as u64).into_iter().chain([p[3] as u64 * 255]);
        let bounds: Vec<(u64, u64)> = self
            .pal
            .iter()
            .map(|&p| {
                let (mut near, mut far) = (0u64, 0u64);
                for (k, v) in point(p).enumerate() {
                    let n = lo[k].saturating_sub(v).max(v.saturating_sub(hi[k]));
                    let f = v.abs_diff(lo[k]).max(v.abs_diff(hi[k]));
                    near += n * n;
                    far += f * f;
                }
                (near, far)
            })
            .collect();
        let limit = bounds.iter().map(|b| b.1).min().unwrap_or(0);
        bounds.iter().enumerate().filter(|(_, b)| b.0 <= limit).map(|(i, _)| i as u8).collect()
    }
}

/// A small direct-mapped cache of nearest-palette lookups (one per conversion run).
struct Cache(Vec<(u32, u16)>);

impl Cache {
    const SIZE: usize = 1024;

    fn new(on: bool) -> Cache {
        Cache(if on { vec![(0, u16::MAX); Cache::SIZE] } else { Vec::new() })
    }

    fn get(&mut self, pal: &[[u8; 4]], near: Option<&Nearest>, c: [u8; 4]) -> u8 {
        let find = |c| match near {
            Some(n) => n.find(c),
            None => nearest(pal, c),
        };
        if self.0.is_empty() {
            return find(c);
        }
        let key = u32::from_be_bytes(c);
        let slot = (key.wrapping_mul(0x9e37_79b1) >> 22) as usize;
        let (k, v) = self.0[slot];
        if k == key && v != u16::MAX {
            return v as u8;
        }
        let i = find(c);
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
    near: Option<Nearest>,
    copy: bool,
    copy_index: bool,
    /// 8-bit RGB to RGBA by copying bytes (see [`Converter::new`]).
    expand: bool,
    /// 8-bit RGB or RGBA to indexed without dithering: the bytes looked up as they are (see [`Converter::new`]).
    direct_index: bool,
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
        let near = if d.mode == Mode::Indexed { Nearest::new(&dpal) } else { None };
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
        let mut c = Converter {
            s,
            spal: spal.to_vec(),
            d,
            dpal,
            near,
            copy,
            copy_index,
            expand: false,
            direct_index: false,
            early_lin,
            luma,
            ordered,
            diffusion,
            opts: opts.clone(),
        };
        // 8-bit RGB to RGBA in one colour space: bytes copied and alpha 255 where the per-pixel path gives just
        // that (checked here on every value of every channel, so the shortcut is exact by construction; 4j2a)
        let rgb = PixelFormat { mode: Mode::Rgb, depth: Depth::U8, space: s.space };
        if s == rgb && d == (PixelFormat { mode: Mode::Rgba, ..rgb }) && c.ordered.is_none() && c.diffusion.is_none() {
            let src: Vec<u8> = (0..=255u8).flat_map(|v| [v, 255 - v, v.wrapping_mul(7)]).collect();
            let mut slow = vec![0u8; 256 * 4];
            c.run(&src, &mut slow, 0, 0);
            let fast: Vec<u8> = src.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            c.expand = slow == fast;
        }
        // 8-bit RGB or RGBA to indexed without dithering: the colour looked up is the pixel's own bytes where the
        // per-pixel path reads every value of every channel back unchanged (checked here, as above)
        let rgba = PixelFormat { mode: Mode::Rgba, ..rgb };
        if (s == rgb || s == rgba) && d.mode == Mode::Indexed && c.ordered.is_none() && c.diffusion.is_none() {
            let n = s.bytes_per_pixel();
            let px: Vec<u8> = (0..=255u8)
                .flat_map(|v| [v, 255 - v, v.wrapping_mul(7), v.wrapping_mul(13) | 1])
                .chain((0..=255u8).flat_map(|v| [v, v, v, 0]))
                .collect();
            c.direct_index = px.chunks_exact(4).all(|p| {
                let v = c.pixel(&p[..n]);
                let q = [0, 1, 2, 3].map(|i| quant(v[i], 255.0) as u8);
                q == if n == 3 { [p[0], p[1], p[2], 255] } else { [p[0], p[1], p[2], p[3]] }
            });
        }
        Ok(c)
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
        if self.expand {
            for (sp, dp) in src.as_chunks::<3>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
                *dp = [sp[0], sp[1], sp[2], 255];
            }
            return;
        }
        let (sb, db) = (self.s.bytes_per_pixel(), self.d.bytes_per_pixel());
        let mut cache = Cache::new(self.d.mode == Mode::Indexed && src.len() / sb > 8);
        if self.direct_index {
            for (sp, dp) in src.chunks_exact(sb).zip(dst.iter_mut()) {
                let c = if sb == 3 { [sp[0], sp[1], sp[2], 255] } else { [sp[0], sp[1], sp[2], sp[3]] };
                *dp = cache.get(&self.dpal, self.near.as_ref(), c);
            }
            return;
        }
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
                let i = cache.get(&self.dpal, self.near.as_ref(), c);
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

#[cfg(test)]
mod tests {
    use super::{nearest, ColorSpace, ConvertOptions, Converter, Depth, Mode, Nearest, PixelFormat};

    #[test]
    fn the_byte_shortcuts_give_what_the_per_pixel_path_gives() {
        // 8-bit RGB to RGBA, and 8-bit RGB or RGBA to indexed without dithering, with the shortcut and without
        let mut r = Rng(9);
        let pal: Vec<[u8; 4]> = (0..200).map(|_| r.colour(&[255, 1, 0])).collect();
        for space in [ColorSpace::Srgb, ColorSpace::Linear] {
            let rgb = PixelFormat { mode: Mode::Rgb, depth: Depth::U8, space };
            let rgba = PixelFormat { mode: Mode::Rgba, ..rgb };
            let idx = PixelFormat { mode: Mode::Indexed, ..rgb };
            let o = ConvertOptions { palette: Some(pal.clone()), ..Default::default() };
            for (s, d) in [(rgb, rgba), (rgb, idx), (rgba, idx)] {
                let fast = Converter::new(s, &[], d, &o).unwrap();
                assert!(fast.expand || fast.direct_index, "{s:?} to {d:?} takes a shortcut");
                let mut slow = Converter::new(s, &[], d, &o).unwrap();
                (slow.expand, slow.direct_index) = (false, false);
                let src: Vec<u8> = (0..20000 * s.bytes_per_pixel()).map(|_| r.byte()).collect();
                let n = d.bytes_per_pixel() * 20000;
                let (mut a, mut b) = (vec![0u8; n], vec![0u8; n]);
                fast.run(&src, &mut a, 0, 0);
                slow.run(&src, &mut b, 0, 0);
                assert_eq!(a, b, "{s:?} to {d:?}");
            }
        }
    }

    struct Rng(u64);
    impl Rng {
        fn byte(&mut self) -> u8 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 56) as u8
        }
        fn colour(&mut self, alphas: &[u8]) -> [u8; 4] {
            let a = alphas[self.byte() as usize % alphas.len()];
            [self.byte(), self.byte(), self.byte(), if a == 1 { self.byte() } else { a }]
        }
    }

    #[test]
    fn the_cell_search_finds_what_the_full_scan_finds() {
        // the same entry as the full scan, the first on a tie, for palettes of every kind (opaque, clear and
        // translucent entries, repeated entries, clustered and spread colours) and colours of every alpha band
        let mut r = Rng(1);
        for (k, size) in [13usize, 16, 40, 100, 255, 256].into_iter().cycle().take(24).enumerate() {
            let alphas: &[u8] = match k % 4 {
                0 => &[255],
                1 => &[255, 0],
                2 => &[1],
                _ => &[255, 128, 1, 0],
            };
            let mut pal: Vec<[u8; 4]> = (0..size).map(|_| r.colour(alphas)).collect();
            if k % 3 == 0 {
                // clustered: neighbours of a few colours, and repeats
                let base = pal[0];
                for (i, p) in pal.iter_mut().enumerate().skip(1) {
                    *p = if i % 5 == 0 {
                        base
                    } else {
                        [0, 1, 2]
                            .map(|c| base[c].wrapping_add(i as u8 % 7))
                            .into_iter()
                            .chain([base[3]])
                            .collect::<Vec<_>>()
                            .try_into()
                            .unwrap()
                    };
                }
            }
            let n = Nearest::new(&pal).unwrap();
            let mut queries: Vec<[u8; 4]> = (0..6000).map(|_| r.colour(&[255, 1, 0, 64, 191, 254])).collect();
            queries.extend(pal.iter().copied());
            // every corner of a few cells
            for v in [0u8, 7, 8, 15, 16, 247, 248, 255] {
                for a in [1u8, 63, 64, 65, 128, 192, 254, 255] {
                    queries.push([v, 255 - v, v, a]);
                }
            }
            for q in queries.iter().cycle().take(queries.len() + Nearest::WARM) {
                assert_eq!(n.find(*q), nearest(&pal, *q), "palette {k} ({size}), colour {q:?}");
            }
        }
    }
}
