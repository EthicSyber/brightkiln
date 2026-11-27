//! PNG encoding: depth and space conversion, lossless reduction, row filters, compression and chunk writing.

use super::encode_meta::{self, BgCtx, Fixed};
use super::filter::paeth;
use super::{ColorType, PNG_SIGNATURE};
use crate::compress::{crc32_update, DeflateOptions, Deflater, Flush, Format, Status, Strategy};
use crate::imaging::{
    ColorSpace, ConvertOptions, Depth, Dither, ErrorKind, FrameLayout, ImageMeta, ImagingError, Mode, Raster,
};
use std::collections::HashMap;
use std::io::Write;

/// The sample depth a PNG file is written at.
///
/// ```
/// use brightkiln::imaging::png::OutputDepth;
/// assert_eq!(OutputDepth::default(), OutputDepth::Auto);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutputDepth {
    /// 8- and 16-bit rasters keep their depth; 32-bit float rasters are written at 16 bits.
    #[default]
    Auto,
    /// 8 bits per sample (16-bit and float rasters are rounded, with [`EncodeOptions::dither`] if set).
    Eight,
    /// 16 bits per sample, kept even when every sample would fit in 8 bits (reduction then only removes
    /// channels). Indexed rasters are expanded to colour.
    Sixteen,
}

/// The filter applied to each row before compression.
///
/// ```
/// use brightkiln::imaging::png::Filter;
/// assert_eq!(Filter::default(), Filter::Adaptive);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Bytes as they are (filter type 0).
    None,
    /// Difference from the byte one pixel to the left (type 1).
    Sub,
    /// Difference from the byte above (type 2).
    Up,
    /// Difference from the mean of left and above (type 3).
    Average,
    /// Difference from the Paeth predictor of left, above and upper-left (type 4).
    Paeth,
    /// Per row, the filter whose output has the smallest sum of absolute signed bytes (ties go to the lowest type
    /// number). Interlaced images and images below 8 bits per pixel use [`Filter::None`] instead.
    #[default]
    Adaptive,
}

/// How hard to compress the image data.
///
/// ```
/// use brightkiln::compress::Strategy;
/// use brightkiln::imaging::png::Compression;
///
/// assert_eq!(Compression::default(), Compression::Default);
/// let custom = Compression::Custom { level: 9, strategy: Strategy::Default };
/// assert_ne!(custom, Compression::Small);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Compression {
    /// Huffman coding only: the fastest on photos, but much larger than [`Compression::Default`] on flat art.
    Fast,
    /// DEFLATE level 3: fast, and much smaller than run-length matching on flat art, screens and sprite sheets.
    #[default]
    Default,
    /// Tries the adaptive, none and Paeth filters with level-3, run-length and level-9 matching, plus a palette and a
    /// non-palette form where both are possible, and keeps the smallest file. Slow on purpose; the whole file is
    /// made before any of it is written.
    Small,
    /// A DEFLATE level (0 to 9) and strategy of your choice.
    Custom {
        /// The level, 0 (stored) to 9 (smallest).
        level: u8,
        /// The matching strategy.
        strategy: Strategy,
    },
}

/// The image an animated PNG shows in readers that do not animate (its default image), for
/// [`encode_animated`](super::encode_animated).
///
/// ```
/// use brightkiln::imaging::png::{DefaultImage, EncodeOptions};
/// assert_eq!(EncodeOptions::default().default_image, DefaultImage::Auto);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DefaultImage {
    /// [`AnimatedRaster::still`](crate::imaging::AnimatedRaster::still) when it is set (an image that is not part
    /// of the animation), otherwise frame 0 (the default).
    #[default]
    Auto,
    /// Frame 0, even when there is a still image (which is then not written).
    FirstFrame,
}

/// Options for writing PNG files.
///
/// Float rasters are converted to 16 bits and, unless [`EncodeOptions::space`] says otherwise, to sRGB: a linear
/// float raster therefore comes back from [`decode`](super::decode) as a 16-bit sRGB raster, values outside 0..=1
/// are clipped, and images holding data rather than colours (normal maps, heights, masks) should be written with
/// `space: Some(ColorSpace::Linear)` so their values are kept as they are. 8-bit linear output is lossy (8 bits
/// cannot hold every sRGB code in linear light).
///
/// ```
/// use brightkiln::imaging::png::{Compression, EncodeOptions, Filter, OutputDepth};
///
/// let o = EncodeOptions::default();
/// assert_eq!(o.depth, OutputDepth::Auto);
/// assert!(o.reduce && o.write_color_tag && !o.interlace && !o.keep_unsafe_chunks);
/// assert_eq!((o.filter, o.compression, o.idat_size), (Filter::Adaptive, Compression::Default, 65536));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct EncodeOptions {
    /// The sample depth to write (default [`OutputDepth::Auto`]).
    pub depth: OutputDepth,
    /// The colour space to write: `None` (the default) keeps an 8- or 16-bit raster's space and writes floats as
    /// sRGB; `Some(space)` converts first. Indexed rasters are always written as sRGB.
    pub space: Option<ColorSpace>,
    /// Dithering when the conversion loses precision (default none).
    pub dither: Dither,
    /// Write the smallest lossless form (default true): 16-bit samples that all fit in 8 bits as 8 bits, colour
    /// with equal channels as grey, alpha as a transparent colour key or not at all where that keeps every pixel,
    /// grey at 1, 2 or 4 bits where every value allows it, and up to 256 colours as a palette, whichever has the
    /// fewest raw bytes (ties go to the form without a palette; an indexed raster keeps its palette unless another
    /// form is strictly smaller). Decoding gives back the same sample values (or, for an indexed raster, the same
    /// colours), though possibly in another mode.
    pub reduce: bool,
    /// The row filter (default [`Filter::Adaptive`]).
    pub filter: Filter,
    /// The compression (default [`Compression::Default`]).
    pub compression: Compression,
    /// Write the image interlaced (Adam7), so it can be shown coarse first while loading (default false).
    pub interlace: bool,
    /// The largest image data chunk in bytes (default 65 536; 1 to 2 147 483 647).
    pub idat_size: u32,
    /// Also write unknown chunks that are not marked safe to copy (default false).
    pub keep_unsafe_chunks: bool,
    /// Say how the colours are encoded (default true): an sRGB chunk for sRGB, a gamma of 1.0 for linear light.
    /// Without it, a linear raster decodes as sRGB.
    pub write_color_tag: bool,
    /// For animations: the image readers that do not animate show (default [`DefaultImage::Auto`]).
    pub default_image: DefaultImage,
    /// For animations: how the frames are laid out (default [`FrameLayout::Optimized`]: rebuilt from the
    /// composed canvases for a smaller file; [`FrameLayout::AsGiven`] writes them as they are).
    pub frame_layout: FrameLayout,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            depth: OutputDepth::Auto,
            space: None,
            dither: Dither::None,
            reduce: true,
            filter: Filter::Adaptive,
            compression: Compression::Default,
            interlace: false,
            idat_size: 65536,
            keep_unsafe_chunks: false,
            write_color_tag: true,
            default_image: DefaultImage::Auto,
            frame_layout: FrameLayout::Optimized,
        }
    }
}

#[path = "apng_enc.rs"]
mod apng;
pub(crate) use apng::encode_animated;

/// How the output is laid out.
#[derive(Clone, Debug)]
struct Plan {
    ct: ColorType,
    bits: u8,
    /// 16-bit source samples written at 8 bits (every one is b * 257).
    shift: bool,
    /// The output palette (PLTE plus tRNS).
    palette: Vec<[u8; 4]>,
    /// RGBA (8-bit) to output index, for a palette made from a non-indexed raster.
    map: Option<HashMap<u32, u8>>,
    /// The transparent colour key in output samples.
    key: Option<[u16; 3]>,
    /// An indexed raster written with its own indices.
    pass_index: bool,
}

impl Plan {
    fn channels(&self) -> usize {
        self.ct.channels()
    }

    fn pixel_bits(&self) -> usize {
        self.bits as usize * self.channels()
    }

    /// Raw image bytes, without interlacing.
    fn rows_size(&self, w: u32, h: u32) -> u64 {
        let row = (w as u64 * self.pixel_bits() as u64).div_ceil(8) + 1;
        h as u64 * row
    }

    /// Raw bytes of several images written with this plan, plus the palette and key chunks once.
    fn raw_total(&self, srcs: &[&Raster]) -> u64 {
        let first = srcs.first().map_or(0, |r| self.raw_size(r.width(), r.height()));
        first + srcs.iter().skip(1).map(|r| self.rows_size(r.width(), r.height())).sum::<u64>()
    }

    /// Raw image bytes, without interlacing, plus the palette and key chunks.
    fn raw_size(&self, w: u32, h: u32) -> u64 {
        let mut n = self.rows_size(w, h);
        if self.ct == ColorType::Indexed {
            n += 12 + 3 * self.palette.len() as u64;
            let t = trns_len(&self.palette);
            if t > 0 {
                n += 12 + t as u64;
            }
        }
        if self.key.is_some() {
            n += 12 + if self.ct == ColorType::Grey { 2 } else { 6 };
        }
        n
    }
}

/// Length of a palette's tRNS chunk: alpha values up to the last non-opaque entry.
fn trns_len(palette: &[[u8; 4]]) -> usize {
    palette.iter().rposition(|p| p[3] != 255).map_or(0, |i| i + 1)
}

fn index_bits(n: usize) -> u8 {
    match n {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    }
}

fn pack(c: [u16; 4]) -> u32 {
    u32::from_be_bytes([c[0] as u8, c[1] as u8, c[2] as u8, c[3] as u8])
}

/// Reads pixel `x` of a raw row as RGBA in the raster's sample scale (grey repeated, missing alpha at its maximum;
/// indexed pixels as their 8-bit palette colour).
fn read_px(mode: Mode, wide: bool, pal: &[[u8; 4]], row: &[u8], x: usize) -> [u16; 4] {
    let ch = mode.channels();
    let sz = if wide { 2 } else { 1 };
    let p = &row[x * ch * sz..(x + 1) * ch * sz];
    let s = |i: usize| if wide { u16::from_ne_bytes([p[2 * i], p[2 * i + 1]]) } else { p[i] as u16 };
    let max = if wide { 65535 } else { 255 };
    match mode {
        Mode::Grey => [s(0), s(0), s(0), max],
        Mode::GreyAlpha => [s(0), s(0), s(0), s(1)],
        // ink never gets here: prepare converts it to RGB
        Mode::Rgb | Mode::Cmyk => [s(0), s(1), s(2), max],
        Mode::Rgba => [s(0), s(1), s(2), s(3)],
        Mode::Indexed => {
            let c = pal[p[0] as usize];
            [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16]
        }
    }
}

/// What one pass over the pixels found, for choosing the smallest form.
struct Stats {
    /// Every sample is b * 257 (16-bit rasters).
    can8: bool,
    grey: bool,
    transparent: bool,
    partial: bool,
    key: Option<[u16; 3]>,
    key_ok: bool,
    /// Grey values (at 8 bits) allow 1, 2 and 4 bits (bits 0, 1, 2).
    low: u8,
    /// Distinct colours in order of first appearance (only while there are at most 256).
    colors: Vec<[u16; 4]>,
    many: bool,
}

impl Stats {
    fn new() -> Stats {
        Stats {
            can8: true,
            grey: true,
            transparent: false,
            partial: false,
            key: None,
            key_ok: true,
            low: 7,
            colors: Vec::new(),
            many: false,
        }
    }

    fn add(&mut self, c: [u16; 4], wide: bool, seen: &mut HashMap<u64, ()>) {
        let max = if wide { 65535 } else { 255 };
        if wide && c.iter().any(|&v| v >> 8 != v & 255) {
            self.can8 = false;
        }
        if c[0] != c[1] || c[1] != c[2] {
            self.grey = false;
        }
        let g = if wide { c[0] >> 8 } else { c[0] };
        if !g.is_multiple_of(255) {
            self.low &= !1;
        }
        if !g.is_multiple_of(85) {
            self.low &= !2;
        }
        if !g.is_multiple_of(17) {
            self.low &= !4;
        }
        if c[3] == 0 {
            self.transparent = true;
            let rgb = [c[0], c[1], c[2]];
            match self.key {
                None => self.key = Some(rgb),
                Some(k) if k != rgb => self.key_ok = false,
                _ => {}
            }
        } else if c[3] != max {
            self.partial = true;
        }
        if !self.many {
            let k = u64::from_be_bytes([
                (c[0] >> 8) as u8,
                c[0] as u8,
                (c[1] >> 8) as u8,
                c[1] as u8,
                (c[2] >> 8) as u8,
                c[2] as u8,
                (c[3] >> 8) as u8,
                c[3] as u8,
            ]);
            if seen.insert(k, ()).is_none() {
                if self.colors.len() == 256 {
                    self.many = true;
                    self.colors.clear();
                    seen.clear();
                } else {
                    self.colors.push(c);
                }
            }
        }
    }
}

/// Converts the raster to the depth and space to write.
fn prepare(r: &Raster, o: &EncodeOptions) -> Result<Raster, ImagingError> {
    let f = r.format();
    if f.mode == Mode::Indexed {
        if f.space == ColorSpace::Linear || o.space == Some(ColorSpace::Linear) {
            return Err(ImagingError::invalid("an Indexed raster cannot be written in linear space"));
        }
        if r.palette().is_empty() {
            return Err(ImagingError::invalid("an Indexed raster needs a palette"));
        }
        check_indices(r)?;
        if o.depth != OutputDepth::Sixteen {
            return Ok(r.clone());
        }
    }
    let depth = match (o.depth, f.depth) {
        (OutputDepth::Auto, Depth::U8) | (OutputDepth::Eight, _) => Depth::U8,
        _ => Depth::U16,
    };
    let mode = match f.mode {
        Mode::Indexed => Mode::Rgba,
        Mode::Cmyk => Mode::Rgb,
        m => m,
    };
    let space = match (o.space, f.depth) {
        (Some(s), _) => s,
        (None, Depth::F32) => ColorSpace::Srgb,
        (None, _) => f.space,
    };
    let to = crate::imaging::PixelFormat::new(mode, depth).with_space(space);
    if to == f {
        return Ok(r.clone());
    }
    r.convert(to, &ConvertOptions { dither: o.dither, ..ConvertOptions::default() })
}

fn check_indices(r: &Raster) -> Result<(), ImagingError> {
    let n = r.palette().len();
    let mut row = vec![0u8; r.width() as usize];
    for y in 0..r.height() {
        r.raw_row(0, y, &mut row);
        if let Some(&i) = row.iter().find(|&&i| i as usize >= n) {
            return Err(ImagingError::invalid(format!("palette index {i} is past the end of the palette")));
        }
    }
    Ok(())
}

/// The plan for writing `src` as it is, with no reduction.
fn direct_plan(src: &Raster) -> Plan {
    let f = src.format();
    let ct = match f.mode {
        Mode::Grey => ColorType::Grey,
        Mode::GreyAlpha => ColorType::GreyAlpha,
        Mode::Rgb | Mode::Cmyk => ColorType::Rgb,
        Mode::Rgba => ColorType::Rgba,
        Mode::Indexed => ColorType::Indexed,
    };
    let (bits, palette) = if f.mode == Mode::Indexed {
        (index_bits(src.palette().len()), src.palette().to_vec())
    } else {
        (if f.depth == Depth::U16 { 16 } else { 8 }, Vec::new())
    };
    Plan { ct, bits, shift: false, palette, map: None, key: None, pass_index: f.mode == Mode::Indexed }
}

/// The non-palette plan the statistics allow.
fn plain_plan(st: &Stats, wide: bool, keep16: bool) -> Plan {
    let at8 = !wide || (st.can8 && !keep16);
    let shift = wide && at8;
    let general = st.partial || (st.transparent && !st.key_ok);
    let ct = match (st.grey, general) {
        (true, false) => ColorType::Grey,
        (true, true) => ColorType::GreyAlpha,
        (false, false) => ColorType::Rgb,
        (false, true) => ColorType::Rgba,
    };
    let mut bits = if at8 { 8 } else { 16 };
    if ct == ColorType::Grey && at8 {
        for (b, m) in [(1, 1), (2, 2), (4, 4)] {
            if st.low & m != 0 {
                bits = b;
                break;
            }
        }
    }
    let key = if st.transparent && !general {
        st.key.map(|k| {
            let v = |c: u16| if shift { c >> 8 } else { c };
            let g = if bits < 8 { v(k[0]) / (255 / ((1u16 << bits) - 1)) } else { v(k[0]) };
            if ct == ColorType::Grey {
                [g, 0, 0]
            } else {
                [v(k[0]), v(k[1]), v(k[2])]
            }
        })
    } else {
        None
    };
    Plan { ct, bits, shift, palette: Vec::new(), map: None, key, pass_index: false }
}

/// A palette plan from the distinct colours (at 8 bits), non-opaque entries first, each by first appearance.
fn palette_plan(st: &Stats, wide: bool) -> Plan {
    let c8: Vec<[u8; 4]> = st
        .colors
        .iter()
        .map(|c| {
            let v = |x: u16| if wide { (x >> 8) as u8 } else { x as u8 };
            [v(c[0]), v(c[1]), v(c[2]), v(c[3])]
        })
        .collect();
    let mut palette: Vec<[u8; 4]> = c8.iter().filter(|c| c[3] != 255).copied().collect();
    palette.extend(c8.iter().filter(|c| c[3] == 255));
    let map = palette.iter().enumerate().map(|(i, c)| (u32::from_be_bytes(*c), i as u8)).collect();
    Plan {
        ct: ColorType::Indexed,
        bits: index_bits(palette.len()),
        shift: wide,
        palette,
        map: Some(map),
        key: None,
        pass_index: false,
    }
}

/// Chooses the plan (and, for [`Compression::Small`], the other form worth trying) for the rasters in `srcs`,
/// written together (all in one format, with one palette). An indexed raster's palette keeps entry `keep`.
fn choose(srcs: &[&Raster], o: &EncodeOptions, keep: Option<u8>) -> (Plan, Option<Plan>) {
    let src = srcs[0];
    let f = src.format();
    if !o.reduce {
        return (direct_plan(src), None);
    }
    let wide = f.depth == Depth::U16;
    let mut st = Stats::new();
    let mut seen = HashMap::new();
    if f.mode == Mode::Indexed {
        let mut used = [false; 256];
        for r in srcs {
            let mut row = vec![0u8; r.width() as usize];
            for y in 0..r.height() {
                r.raw_row(0, y, &mut row);
                for &i in &row {
                    used[i as usize] = true;
                }
            }
        }
        let mut last = used.iter().rposition(|&u| u).unwrap_or(0);
        // the background's entry stays, so the bKGD chunk can keep pointing at it
        if let Some(k) = keep.filter(|&k| (k as usize) < src.palette().len()) {
            last = last.max(k as usize);
        }
        let pal = &src.palette()[..=last];
        for (i, c) in pal.iter().enumerate() {
            if used[i] {
                st.add([c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16], false, &mut seen);
            }
        }
        check_key(&mut st, pal.iter().enumerate().filter(|(i, _)| used[*i]).map(|(_, c)| c.map(|v| v as u16)));
        let own = Plan {
            ct: ColorType::Indexed,
            bits: index_bits(pal.len()),
            shift: false,
            palette: pal.to_vec(),
            map: None,
            key: None,
            pass_index: true,
        };
        let plain = plain_plan(&st, false, false);
        if plain.raw_total(srcs) < own.raw_total(srcs) {
            return (plain, Some(own));
        }
        return (own, Some(plain));
    }
    let mut last: Option<[u16; 4]> = None;
    for r in srcs {
        let w = r.width();
        let mut row = vec![0u8; w as usize * f.bytes_per_pixel()];
        for y in 0..r.height() {
            r.raw_row(0, y, &mut row);
            for x in 0..w as usize {
                let c = read_px(f.mode, wide, &[], &row, x);
                if last != Some(c) {
                    st.add(c, wide, &mut seen);
                    last = Some(c);
                }
            }
        }
    }
    if st.transparent && st.key_ok && !st.partial {
        // no opaque pixel may have the key's colour
        let mut all = Vec::new();
        'frames: for r in srcs {
            let w = r.width();
            let mut row = vec![0u8; w as usize * f.bytes_per_pixel()];
            for y in 0..r.height() {
                r.raw_row(0, y, &mut row);
                all.extend((0..w as usize).map(|x| read_px(f.mode, wide, &[], &row, x)));
                check_key(&mut st, all.drain(..));
                if !st.key_ok {
                    break 'frames;
                }
            }
        }
    }
    let keep16 = o.depth == OutputDepth::Sixteen;
    let plain = plain_plan(&st, wide, keep16);
    let at8 = !wide || (st.can8 && !keep16);
    if st.many || !at8 || f.space == ColorSpace::Linear {
        return (plain, None);
    }
    let pal = palette_plan(&st, wide);
    if pal.raw_total(srcs) < plain.raw_total(srcs) {
        (pal, Some(plain))
    } else {
        (plain, Some(pal))
    }
}

/// Clears `key_ok` when an opaque colour among `px` equals the key.
fn check_key(st: &mut Stats, px: impl Iterator<Item = [u16; 4]>) {
    if let Some(k) = st.key {
        for c in px {
            if c[3] != 0 && [c[0], c[1], c[2]] == k {
                st.key_ok = false;
                return;
            }
        }
    }
}

/// Packs samples of 1 to 16 bits into bytes, most significant first.
struct Packer<'a> {
    out: &'a mut Vec<u8>,
    acc: u32,
    n: u8,
}

impl Packer<'_> {
    fn push(&mut self, v: u16, bits: u8) {
        match bits {
            16 => self.out.extend_from_slice(&v.to_be_bytes()),
            8 => self.out.push(v as u8),
            _ => {
                self.acc = (self.acc << bits) | v as u32;
                self.n += bits;
                if self.n == 8 {
                    self.out.push(self.acc as u8);
                    self.acc = 0;
                    self.n = 0;
                }
            }
        }
    }

    fn finish(self) {
        if self.n > 0 {
            self.out.push((self.acc << (8 - self.n)) as u8);
        }
    }
}

/// Makes the unfiltered bytes of row `y` for the pixels x0, x0 + dx, ...
fn make_row(src: &Raster, plan: &Plan, y: u32, x0: u32, dx: u32, raw: &mut [u8], out: &mut Vec<u8>) {
    let f = src.format();
    let wide = f.depth == Depth::U16;
    src.raw_row(0, y, raw);
    out.clear();
    let mut p = Packer { out, acc: 0, n: 0 };
    let bits = plan.bits;
    let v = |c: u16| if plan.shift { c >> 8 } else { c };
    let mut last: Option<(u32, u8)> = None;
    for x in (x0..src.width()).step_by(dx as usize) {
        let x = x as usize;
        if plan.pass_index {
            p.push(raw[x] as u16, bits);
            continue;
        }
        let c = read_px(f.mode, wide, src.palette(), raw, x);
        match plan.ct {
            ColorType::Grey => {
                let g = if bits < 8 { v(c[0]) / (255 / ((1u16 << bits) - 1)) } else { v(c[0]) };
                p.push(g, bits);
            }
            ColorType::GreyAlpha => {
                p.push(v(c[0]), bits);
                p.push(v(c[3]), bits);
            }
            ColorType::Rgb => {
                for &s in &c[..3] {
                    p.push(v(s), bits);
                }
            }
            ColorType::Rgba => {
                for s in c {
                    p.push(v(s), bits);
                }
            }
            ColorType::Indexed => {
                let k = pack([v(c[0]), v(c[1]), v(c[2]), v(c[3])]);
                let i = match last {
                    Some((lk, li)) if lk == k => li,
                    _ => plan.map.as_ref().and_then(|m| m.get(&k).copied()).unwrap_or(0),
                };
                last = Some((k, i));
                p.push(i as u16, bits);
            }
        }
    }
    p.finish();
}

/// Applies filter type `ft` to `row` (given the previous row of the pass, zeros for the first) into `out`.
pub(crate) fn filter_row(ft: u8, bpp: usize, row: &[u8], prev: &[u8], out: &mut [u8]) {
    for i in 0..row.len() {
        let a = if i >= bpp { row[i - bpp] } else { 0 };
        let c = if i >= bpp { prev[i - bpp] } else { 0 };
        let b = prev[i];
        out[i] = row[i].wrapping_sub(match ft {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((a as u16 + b as u16) / 2) as u8,
            _ => paeth(a, b, c),
        });
    }
}

/// Counts bytes written and turns I/O errors into imaging errors.
struct Out<W: Write> {
    w: W,
    n: u64,
}

impl<W: Write> Out<W> {
    fn bytes(&mut self, b: &[u8]) -> Result<(), ImagingError> {
        self.w.write_all(b).map_err(|e| ImagingError::new(ErrorKind::Io, e.to_string()))?;
        self.n += b.len() as u64;
        Ok(())
    }

    fn chunk(&mut self, name: &[u8; 4], data: &[u8]) -> Result<(), ImagingError> {
        self.bytes(&(data.len() as u32).to_be_bytes())?;
        self.bytes(name)?;
        self.bytes(data)?;
        let crc = crc32_update(crc32_update(0, name), data);
        self.bytes(&crc.to_be_bytes())
    }
}

/// Collects compressed bytes into image data chunks of a fixed size.
struct Idat {
    buf: Vec<u8>,
    size: usize,
}

impl Idat {
    fn push<W: Write>(&mut self, out: &mut Out<W>, data: &[u8]) -> Result<(), ImagingError> {
        self.buf.extend_from_slice(data);
        while self.buf.len() >= self.size {
            out.chunk(b"IDAT", &self.buf[..self.size])?;
            self.buf.drain(..self.size);
        }
        Ok(())
    }
}

const ADAM7: [(u32, u32, u32, u32); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

fn deflate_opts(c: Compression) -> DeflateOptions {
    let mut d = DeflateOptions::new(Format::Zlib);
    match c {
        Compression::Fast => d.strategy = Strategy::HuffmanOnly,
        Compression::Default => d.level = 3,
        Compression::Small => d.strategy = Strategy::Rle,
        Compression::Custom { level, strategy } => {
            d.level = level;
            d.strategy = strategy;
        }
    }
    d
}

fn compress_err(e: crate::compress::CompressError) -> ImagingError {
    ImagingError::invalid(e.message)
}

/// Writes one whole file with a fixed plan, filter and compression.
fn write_file<W: Write>(
    out: &mut Out<W>,
    job: &Job,
    plan: &Plan,
    filter: Filter,
    dopts: &DeflateOptions,
) -> Result<(), ImagingError> {
    let deflater = Deflater::new(dopts).map_err(compress_err)?;
    write_head(out, job, plan, None)?;
    let mut idat = Idat { buf: Vec::new(), size: job.o.idat_size as usize };
    let mut sink = |b: &[u8]| idat.push(out, b);
    rows_into(deflater, job.src, plan, filter, job.o.interlace, &mut sink)?;
    if !idat.buf.is_empty() {
        out.chunk(b"IDAT", &idat.buf)?;
    }
    for (n, d) in &job.fixed.after_idat {
        out.chunk(n, d)?;
    }
    out.chunk(b"IEND", &[])
}

/// Writes the signature and every chunk before the image data (`extra`, an animation control chunk, right after
/// IHDR).
fn write_head<W: Write>(
    out: &mut Out<W>,
    job: &Job,
    plan: &Plan,
    extra: Option<(&[u8; 4], &[u8])>,
) -> Result<(), ImagingError> {
    let (src, o, meta) = (job.src, job.o, job.meta);
    let (w, h) = (src.width(), src.height());
    out.bytes(&PNG_SIGNATURE)?;
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[plan.bits, plan.ct.code(), 0, 0, o.interlace as u8]);
    out.chunk(b"IHDR", &ihdr)?;
    if let Some((n, d)) = extra {
        out.chunk(n, d)?;
    }
    for (n, d) in &job.fixed.color {
        out.chunk(n, d)?;
    }
    if let Some(v) = meta.significant_bits.and_then(|sb| encode_meta::sbit(sb, plan.ct, plan.bits)) {
        out.chunk(b"sBIT", &v)?;
    }
    for (n, d) in &job.fixed.before_plte {
        out.chunk(n, d)?;
    }
    if plan.ct == ColorType::Indexed {
        let plte: Vec<u8> = plan.palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
        out.chunk(b"PLTE", &plte)?;
        let t = trns_len(&plan.palette);
        if t > 0 {
            let trns: Vec<u8> = plan.palette[..t].iter().map(|c| c[3]).collect();
            out.chunk(b"tRNS", &trns)?;
        }
    }
    if let Some(k) = plan.key {
        let n = if plan.ct == ColorType::Grey { 1 } else { 3 };
        let trns: Vec<u8> = k[..n].iter().flat_map(|v| v.to_be_bytes()).collect();
        out.chunk(b"tRNS", &trns)?;
    }
    let ctx = BgCtx {
        scale16: job.scale16,
        rounded: job.rounded,
        src_palette: job.orig_palette,
        ct: plan.ct,
        bits: plan.bits,
        palette: &plan.palette,
        pass_index: plan.pass_index,
    };
    if let Some(v) = meta.background.and_then(|bg| encode_meta::bkgd(bg, &ctx)) {
        out.chunk(b"bKGD", &v)?;
    }
    for (n, d) in job.fixed.mid.iter().chain(&job.fixed.before_idat) {
        out.chunk(n, d)?;
    }
    Ok(())
}

/// The compressed image data of `src` with a fixed plan and filter, given to `sink` piece by piece.
fn rows_into(
    mut deflater: Deflater,
    src: &Raster,
    plan: &Plan,
    filter: Filter,
    interlace: bool,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ImagingError>,
) -> Result<(), ImagingError> {
    let (w, h) = (src.width(), src.height());
    let bpp = plan.pixel_bits().div_ceil(8).max(1);
    let fixed = match filter {
        Filter::None => Some(0u8),
        Filter::Sub => Some(1),
        Filter::Up => Some(2),
        Filter::Average => Some(3),
        Filter::Paeth => Some(4),
        Filter::Adaptive if interlace || plan.pixel_bits() < 8 => Some(0),
        Filter::Adaptive => None,
    };
    let mut zbuf = vec![0u8; 64 << 10];
    let mut raw = vec![0u8; w as usize * src.format().bytes_per_pixel()];
    let (mut row, mut prev) = (Vec::new(), Vec::new());
    let mut cand: Vec<Vec<u8>> = vec![Vec::new(); 5];
    let passes: &[(u32, u32, u32, u32)] = if interlace { &ADAM7 } else { &[(0, 0, 1, 1)] };
    for &(x0, y0, dx, dy) in passes {
        if x0 >= w || y0 >= h {
            continue;
        }
        prev.clear();
        for y in (y0..h).step_by(dy as usize) {
            make_row(src, plan, y, x0, dx, &mut raw, &mut row);
            prev.resize(row.len(), 0);
            let ft = match fixed {
                Some(ft) => {
                    cand[0].resize(row.len() + 1, 0);
                    filter_row(ft, bpp, &row, &prev, &mut cand[0][1..]);
                    cand[0][0] = ft;
                    0
                }
                None => {
                    let mut best = (u64::MAX, 0);
                    for (ft, c) in cand.iter_mut().enumerate() {
                        c.resize(row.len() + 1, 0);
                        filter_row(ft as u8, bpp, &row, &prev, &mut c[1..]);
                        c[0] = ft as u8;
                        let s: u64 = c[1..].iter().map(|&b| (b as i8).unsigned_abs() as u64).sum();
                        if s < best.0 {
                            best = (s, ft);
                        }
                    }
                    best.1
                }
            };
            feed(&mut deflater, &cand[ft], Flush::None, &mut zbuf, sink)?;
            std::mem::swap(&mut row, &mut prev);
        }
    }
    feed(&mut deflater, &[], Flush::Finish, &mut zbuf, sink)
}

fn feed(
    d: &mut Deflater,
    input: &[u8],
    flush: Flush,
    zbuf: &mut [u8],
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ImagingError>,
) -> Result<(), ImagingError> {
    let mut pos = 0;
    loop {
        let p = d.compress(&input[pos..], zbuf, flush).map_err(compress_err)?;
        pos += p.consumed;
        sink(&zbuf[..p.written])?;
        match p.status {
            Status::Done => return Ok(()),
            Status::NeedInput if pos == input.len() && flush == Flush::None => return Ok(()),
            _ => {}
        }
    }
}

/// Everything a file is written from, apart from the plan, filter and compression.
struct Job<'a> {
    src: &'a Raster,
    o: &'a EncodeOptions,
    meta: &'a ImageMeta,
    fixed: Fixed,
    scale16: bool,
    rounded: bool,
    orig_palette: &'a [[u8; 4]],
}

/// Encodes `r` with `meta` into `w`, returning the number of bytes written.
pub(crate) fn encode_into<W: Write>(
    w: W,
    r: &Raster,
    meta: &ImageMeta,
    o: &EncodeOptions,
) -> Result<u64, ImagingError> {
    if r.width() == 0 || r.height() == 0 {
        return Err(ImagingError::invalid("a PNG image must be at least 1 x 1 pixels"));
    }
    if r.width() > i32::MAX as u32 || r.height() > i32::MAX as u32 {
        return Err(ImagingError::invalid("a PNG image is at most 2147483647 pixels wide and high"));
    }
    if o.idat_size == 0 || o.idat_size > i32::MAX as u32 {
        return Err(ImagingError::invalid("idat_size must be 1 to 2147483647"));
    }
    if let Compression::Custom { level, .. } = o.compression {
        if level > 9 {
            return Err(ImagingError::invalid("the level must be 0 to 9"));
        }
    }
    let src = prepare(r, o)?;
    let keep = match meta.background {
        Some(crate::imaging::Background::Index(i)) => Some(i),
        _ => None,
    };
    let (plan, other) = choose(&[&src], o, keep);
    let job = Job {
        src: &src,
        o,
        meta,
        fixed: encode_meta::fixed(meta, src.format().space, o)?,
        scale16: r.format().depth != Depth::U8,
        rounded: r.format().depth != Depth::U8 && src.format().depth == Depth::U8,
        orig_palette: r.palette(),
    };
    let mut out = Out { w, n: 0 };
    if o.compression != Compression::Small {
        write_file(&mut out, &job, &plan, o.filter, &deflate_opts(o.compression))?;
        return Ok(out.n);
    }
    let mut level9 = DeflateOptions::new(Format::Zlib);
    level9.level = 9;
    let mut best: Option<Vec<u8>> = None;
    for p in std::iter::once(&plan).chain(other.as_ref()) {
        let mut filters = vec![Filter::Adaptive];
        if !o.interlace && p.pixel_bits() >= 8 {
            filters.extend([Filter::None, Filter::Paeth]);
        } else {
            filters.push(Filter::Paeth);
        }
        for f in filters {
            for d in [deflate_opts(Compression::Default), deflate_opts(Compression::Small), level9.clone()] {
                let mut t = Out { w: Vec::new(), n: 0 };
                write_file(&mut t, &job, p, f, &d)?;
                if best.as_ref().is_none_or(|b| t.w.len() < b.len()) {
                    best = Some(t.w);
                }
            }
        }
    }
    let best = best.unwrap_or_default();
    out.bytes(&best)?;
    Ok(out.n)
}
