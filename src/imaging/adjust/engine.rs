//! How a point operation runs: through the palette, through exact per-code tables, or on working floats.

use super::AdjustOptions;
use crate::imaging::filter::work::{Src, Work};
use crate::imaging::filter::{FilterOptions, Light};
use crate::imaging::{Depth, Dither, ImagingError, Mode, PixelFormat, Raster};

/// Which channel a value belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ch {
    /// The value of a grey image.
    Grey,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Blue.
    Blue,
    /// Alpha.
    Alpha,
}

const RGB: [Ch; 3] = [Ch::Red, Ch::Green, Ch::Blue];

/// Rec. 709 luma weights.
pub(crate) const W709: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Rec. 709 luma of red, green and blue.
pub(crate) fn luma3(c: &[f32]) -> f32 {
    W709[0] * c[0] + W709[1] * c[1] + W709[2] * c[2]
}

/// An operation on each pixel alone, on straight (not premultiplied) working floats.
pub(crate) trait PointOp: Sync {
    /// Whether each channel's result depends only on that channel's value ([`PointOp::chan`] then defines the
    /// operation, and 8/16-bit images go through exact per-code tables).
    fn channelwise(&self) -> bool {
        false
    }

    /// One channel's value (for channelwise operations).
    fn chan(&self, _ch: Ch, v: f32) -> f32 {
        v
    }

    /// A pixel: `colour` colour channels (1 or 3), then alpha when `alpha`.
    fn pixel(&self, px: &mut [f32], colour: usize, alpha: bool) {
        if colour == 1 {
            px[0] = self.chan(Ch::Grey, px[0]);
        } else {
            for (c, ch) in RGB.iter().enumerate() {
                px[c] = self.chan(*ch, px[c]);
            }
        }
        if alpha {
            px[colour] = self.chan(Ch::Alpha, px[colour]);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Which path the last [`run`] on this thread took (for tests).
    pub(crate) static LAST_PATH: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

fn note(_path: &'static str) {
    #[cfg(test)]
    LAST_PATH.with(|c| c.set(_path));
}

/// Whether an operation whose own default is linear light (`linear_default`) works in linear light.
pub(crate) fn linear(base: &AdjustOptions, linear_default: bool) -> bool {
    match base.light {
        Light::Auto => linear_default,
        Light::Linear => true,
        Light::Stored => false,
    }
}

/// Runs a point operation over `img`. Indexed images map their palette (and stay indexed) unless a dither is
/// asked; channelwise operations on 8- and 16-bit images use per-code tables made by the float path itself, so
/// both give the same bytes; everything else runs on working floats through [`Work`].
pub(crate) fn run(
    img: &Raster,
    base: &AdjustOptions,
    linear_default: bool,
    op: &dyn PointOp,
) -> Result<Raster, ImagingError> {
    let lin = linear(base, linear_default);
    let fo = base.filter();
    let f = img.format();
    let plain = matches!(base.dither, Dither::None);
    if f.mode == Mode::Indexed && plain {
        note("palette");
        return palette(img, &fo, lin, op);
    }
    if op.channelwise() && plain && f.depth != Depth::F32 && f.mode != Mode::Indexed && f.mode != Mode::Cmyk {
        note("table");
        return table(img, &fo, lin, op);
    }
    note("float");
    float(img, &fo, lin, op)
}

/// The float path: each tile read as straight working floats, changed pixel by pixel and written back.
pub(crate) fn float(img: &Raster, fo: &FilterOptions, lin: bool, op: &dyn PointOp) -> Result<Raster, ImagingError> {
    let wk = Work::new(img, fo, lin)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let (nc, alpha) = (wk.nc, wk.alpha);
    let colour = nc - alpha as usize;
    wk.output(|r| {
        let mut v = wk.read_straight(Src::Image(img), r)?;
        for px in v.chunks_exact_mut(nc) {
            op.pixel(px, colour, alpha);
        }
        Ok(v)
    })
}

/// The palette entries changed as RGBA pixels of an 8-bit image in the image's colour space.
fn palette(img: &Raster, fo: &FilterOptions, lin: bool, op: &dyn PointOp) -> Result<Raster, ImagingError> {
    let pal = img.palette();
    if pal.is_empty() {
        return Ok(img.clone());
    }
    let fmt = PixelFormat { mode: Mode::Rgba, depth: Depth::U8, space: img.format().space };
    let bytes: Vec<u8> = pal.iter().flatten().copied().collect();
    let pr = Raster::from_bytes(pal.len() as u32, 1, fmt, &bytes)?;
    let one = FilterOptions { threads: 1, cancel: fo.cancel.clone(), ..FilterOptions::default() };
    let out = float(&pr, &one, lin, op)?.to_bytes();
    Ok(img.clone().with_palette(out.as_chunks::<4>().0.to_vec()))
}

/// Per-code tables for every channel: the float path run over an image whose pixel `k` holds code `k` in every
/// channel, so entry `k` of a channel's table is exactly what the float path writes for that code.
fn tables(img: &Raster, fo: &FilterOptions, lin: bool, op: &dyn PointOp) -> Result<Vec<Vec<u16>>, ImagingError> {
    let f = img.format();
    let nc = f.mode.channels();
    let n: usize = if f.depth == Depth::U8 { 256 } else { 65536 };
    let mut bytes = Vec::with_capacity(n * nc * f.depth.bytes());
    for k in 0..n {
        for _ in 0..nc {
            match f.depth {
                Depth::U8 => bytes.push(k as u8),
                _ => bytes.extend_from_slice(&(k as u16).to_ne_bytes()),
            }
        }
    }
    let codes = Raster::from_bytes(n as u32, 1, f, &bytes)?;
    let out = float(&codes, fo, lin, op)?.to_bytes();
    let mut t = vec![vec![0u16; n]; nc];
    for k in 0..n {
        for (c, tc) in t.iter_mut().enumerate() {
            let i = k * nc + c;
            tc[k] = match f.depth {
                Depth::U8 => out[i] as u16,
                _ => u16::from_ne_bytes([out[2 * i], out[2 * i + 1]]),
            };
        }
    }
    Ok(t)
}

/// The table path: every stored code mapped through its channel's table.
fn table(img: &Raster, fo: &FilterOptions, lin: bool, op: &dyn PointOp) -> Result<Raster, ImagingError> {
    let t = tables(img, fo, lin, op)?;
    map_codes(img, fo, &t)
}

/// Maps every stored code of an 8- or 16-bit image (grey, grey + alpha, RGB or RGBA) through `t` (one table per
/// channel).
pub(crate) fn map_codes(img: &Raster, fo: &FilterOptions, t: &[Vec<u16>]) -> Result<Raster, ImagingError> {
    let f = img.format();
    let nc = f.mode.channels();
    let bpp = f.bytes_per_pixel();
    let mut runner = crate::imaging::Runner::new(fo.threads);
    if let Some(c) = &fo.cancel {
        runner = runner.with_cancel(c.clone());
    }
    let t8: Vec<Vec<u8>> = if f.depth == Depth::U8 {
        t.iter().map(|c| c.iter().map(|&v| v as u8).collect()).collect()
    } else {
        Vec::new()
    };
    runner.map_tiles(img.width(), img.height(), f, |r, px| {
        let row = r.w as usize * bpp;
        for (j, out) in px.chunks_exact_mut(row.max(1)).enumerate() {
            img.raw_row(r.x as u32, r.y as u32 + j as u32, out);
            if f.depth == Depth::U8 {
                for p in out.chunks_exact_mut(nc) {
                    for (b, tc) in p.iter_mut().zip(&t8) {
                        *b = tc[*b as usize];
                    }
                }
            } else {
                for p in out.as_chunks_mut::<2>().0.chunks_exact_mut(nc) {
                    for (b, tc) in p.iter_mut().zip(t) {
                        *b = tc[u16::from_ne_bytes(*b) as usize].to_ne_bytes();
                    }
                }
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::{ColorSpace, Dither};

    struct Same;
    impl PointOp for Same {
        fn channelwise(&self) -> bool {
            true
        }
    }

    struct Half;
    impl PointOp for Half {
        fn channelwise(&self) -> bool {
            true
        }
        fn chan(&self, ch: Ch, v: f32) -> f32 {
            if ch == Ch::Alpha {
                v
            } else {
                v * 0.5 + 0.1
            }
        }
    }

    fn img(fmt: PixelFormat) -> Raster {
        let mut r = Raster::new(300, 270, fmt).unwrap();
        for y in 0..270 {
            for x in 0..300 {
                let n = ((x * 7 + y * 13) % 101) as f32 / 100.0;
                r.set_pixel(x, y, [n, 1.0 - n, (x % 17) as f32 / 16.0, ((x + y) % 5) as f32 / 4.0]);
            }
        }
        r
    }

    #[test]
    fn identity_table_gives_input_bytes() {
        for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba] {
            for depth in [Depth::U8, Depth::U16] {
                for space in [ColorSpace::Srgb, ColorSpace::Linear] {
                    let i = img(PixelFormat { mode, depth, space });
                    for light in [Light::Stored, Light::Linear] {
                        let base = AdjustOptions { light, ..Default::default() };
                        let out = run(&i, &base, false, &Same).unwrap();
                        assert_eq!(LAST_PATH.with(|c| c.get()), "table");
                        assert_eq!(out.to_bytes(), i.to_bytes(), "{mode:?} {depth:?} {space:?} {light:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn tables_match_the_float_path() {
        for mode in [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba] {
            for depth in [Depth::U8, Depth::U16] {
                let i = img(PixelFormat { mode, depth, space: ColorSpace::Srgb });
                for lin in [false, true] {
                    let base =
                        AdjustOptions { light: if lin { Light::Linear } else { Light::Stored }, ..Default::default() };
                    let a = run(&i, &base, false, &Half).unwrap();
                    assert_eq!(LAST_PATH.with(|c| c.get()), "table");
                    let b = float(&i, &base.filter(), lin, &Half).unwrap();
                    assert_eq!(a.to_bytes(), b.to_bytes(), "{mode:?} {depth:?} {lin}");
                    assert_ne!(a.to_bytes(), i.to_bytes());
                }
            }
        }
    }

    #[test]
    fn indexed_maps_the_palette_unless_dithered() {
        let mut i = Raster::new(40, 30, PixelFormat { mode: Mode::Indexed, depth: Depth::U8, space: ColorSpace::Srgb })
            .unwrap();
        i.set_palette(vec![[10, 20, 30, 255], [200, 100, 50, 128], [0, 0, 0, 0]]).unwrap();
        for y in 0..30 {
            for x in 0..40 {
                i.put_pixel_raw(x, y, &[((x + y) % 3) as u8]);
            }
        }
        let out = run(&i, &AdjustOptions::default(), false, &Half).unwrap();
        assert_eq!(LAST_PATH.with(|c| c.get()), "palette");
        assert_eq!(out.format(), i.format());
        assert_eq!(out.shared_tiles(&i), i.tile_count());
        // the same as converting first
        let rgba = i.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
        let direct = run(&rgba, &AdjustOptions::default(), false, &Half).unwrap();
        let back = out.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
        assert_eq!(back.to_bytes(), direct.to_bytes());
        let d = AdjustOptions { dither: Dither::Ordered { size: 4, amount: None }, ..Default::default() };
        let out = run(&i, &d, false, &Half).unwrap();
        assert_eq!(LAST_PATH.with(|c| c.get()), "float");
        assert_eq!(out.format(), PixelFormat::RGBA8);
    }
}
