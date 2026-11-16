//! A page's pixels: strips or tiles decompressed (each on its own, in parallel), the predictor undone, the
//! samples turned into the raster's format, then cut into the raster's tiles.

use super::super::lzw::{self, BitRead, LsbBits, MsbBits};
use super::super::runner::Runner;
use super::super::{ColorSpace, ConvertOptions, Depth, ImagingError, Mode, PixelFormat, Raster};
use super::ccitt::{self, Coding};
use super::ifd::{tag, Bytes, Ifd};
use super::jpeg_strip::{self, JpegPlan};
use super::{soft, Compression, DecodeOptions, Layout, PageInfo, Photometric, Predictor, SampleFormat};
use crate::compress::{self, InflateOptions, Inflater, Status};

/// How to read one page.
pub(super) struct Plan {
    w: u32,
    h: u32,
    bits: u32,
    /// Samples per pixel in the file.
    spp: usize,
    float: bool,
    planar: bool,
    compression: Compression,
    /// CCITT data: how it is coded.
    fax: Option<Coding>,
    /// JPEG data: the tables and colours.
    pub(super) jpeg: Option<JpegPlan>,
    predictor: Predictor,
    fill_reversed: bool,
    /// Whether 16 and 32-bit samples are big-endian once the predictor is undone.
    sample_be: bool,
    /// The file sample each output channel takes.
    sel: Vec<usize>,
    /// Which output channel is associated (premultiplied) alpha.
    premultiplied: Option<usize>,
    /// Grey with 0 as white.
    invert: bool,
    /// Scale 1, 2 and 4-bit samples to 8-bit (not for palette indices).
    scale: bool,
    pub(super) out: PixelFormat,
    palette: Option<Vec<[u8; 4]>>,
    /// Stored unit size: strips are the image width by rows per strip; tiles the tile size.
    pub(super) unit_w: u32,
    pub(super) unit_h: u32,
    across: u32,
    down: u32,
    pub(super) tiled: bool,
    offsets: Vec<u64>,
    counts: Vec<u64>,
    /// Where the offsets tag is (for errors about the data as a whole).
    offsets_at: u64,
}

fn unsupported(what: String, at: u64) -> ImagingError {
    ImagingError::format(what).at(at)
}

/// Where a tag is, or the directory when it is missing (for errors about a default value).
fn tag_at(d: &Ifd, t: u16) -> u64 {
    d.get(t).map_or(d.offset, |e| e.at)
}

/// A T4Options or T6Options value (0 when missing); uncompressed mode (bit 1) is not read.
fn fax_options(r: &Bytes, d: &Ifd, t: u16, name: &str) -> Result<u64, ImagingError> {
    let Some(e) = d.get(t) else { return Ok(0) };
    let v = r.uint(e)?;
    if v & 2 != 0 {
        return Err(unsupported(format!("TIFF {name} asks for CCITT uncompressed mode, which is not supported"), e.at));
    }
    Ok(v)
}

fn plan(
    r: &Bytes,
    d: &Ifd,
    p: &PageInfo,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Plan, ImagingError> {
    opts.limits.check(p.width as u64, p.height as u64)?;
    let ct = tag_at(d, tag::COMPRESSION);
    match p.compression {
        Compression::None
        | Compression::Lzw
        | Compression::Deflate
        | Compression::PackBits
        | Compression::Ccitt1D
        | Compression::Group3
        | Compression::Group4
        | Compression::Jpeg => {}
        Compression::OldJpeg => {
            return Err(unsupported("TIFF compression 6 (old-style JPEG) is not supported".into(), ct))
        }
        c => return Err(unsupported(format!("TIFF compression {} is not supported", c.code()), ct)),
    }
    // every sample the same size and format
    let bits = p.bits_per_sample as u32;
    let bt = tag_at(d, tag::BITS);
    if let Some(e) = d.get(tag::BITS) {
        if r.uints(e)?.iter().any(|&b| b != bits as u64) {
            return Err(unsupported("TIFF samples of different sizes are not supported".into(), bt));
        }
    }
    let st = tag_at(d, tag::SAMPLE_FORMAT);
    if let Some(e) = d.get(tag::SAMPLE_FORMAT) {
        let v = r.uints(e)?;
        if v.iter().any(|&f| SampleFormat::from_code(f.min(u16::MAX as u64) as u16) != p.sample_format) {
            return Err(unsupported("TIFF samples of different formats are not supported".into(), st));
        }
    }
    let float = match p.sample_format {
        SampleFormat::Uint => false,
        SampleFormat::Float => true,
        SampleFormat::Int => {
            return Err(unsupported("TIFF signed integer samples (SampleFormat 2) are not supported".into(), st))
        }
        SampleFormat::Other(v) => return Err(unsupported(format!("TIFF SampleFormat {v} is not supported"), st)),
    };
    let spp = p.samples_per_pixel as usize;
    let pt = tag_at(d, tag::PHOTOMETRIC);
    if d.get(tag::PHOTOMETRIC).is_none() {
        soft(
            opts.strict,
            warnings,
            ImagingError::format(format!(
                "TIFF page has no PhotometricInterpretation tag; taken as {}",
                p.photometric.code()
            ))
            .at(d.offset),
        )?;
    }
    let (base, kind) = match p.photometric {
        Photometric::WhiteIsZero | Photometric::BlackIsZero => (1, "grey"),
        Photometric::Palette => (1, "palette"),
        Photometric::Rgb => (3, "RGB"),
        Photometric::Separated => (4, "CMYK"),
        Photometric::YCbCr if p.compression == Compression::Jpeg => (3, "YCbCr"),
        Photometric::YCbCr => {
            return Err(unsupported(
                "TIFF YCbCr (PhotometricInterpretation 6) without JPEG compression is not supported".into(),
                pt,
            ))
        }
        ph => return Err(unsupported(format!("TIFF PhotometricInterpretation {} is not supported", ph.code()), pt)),
    };
    if p.photometric == Photometric::Separated {
        let ink = match d.get(tag::INK_SET) {
            Some(e) => r.uint(e)?,
            None => 1,
        };
        if ink != 1 {
            return Err(unsupported(
                format!("TIFF InkSet {ink} is not supported (only CMYK)"),
                tag_at(d, tag::INK_SET),
            ));
        }
        if let Some(e) = d.get(tag::NUMBER_OF_INKS) {
            let n = r.uint(e)?;
            if n != 4 {
                return Err(unsupported(format!("TIFF CMYK with {n} inks is not supported"), e.at));
            }
        }
    }
    if spp < base {
        return Err(unsupported(format!("TIFF {kind} page has only {spp} samples per pixel"), tag_at(d, tag::SAMPLES)));
    }
    let ok_bits = match (p.photometric, float) {
        (_, true) => bits == 32 && base != 4 && p.photometric != Photometric::Palette,
        (Photometric::Palette, false) => matches!(bits, 1 | 2 | 4 | 8),
        (Photometric::WhiteIsZero | Photometric::BlackIsZero, false) => matches!(bits, 1 | 2 | 4 | 8 | 16),
        _ => matches!(bits, 8 | 16),
    };
    if !ok_bits {
        let f = if float { " floating-point" } else { "" };
        return Err(unsupported(format!("TIFF {bits}-bit{f} {kind} samples are not supported"), bt));
    }
    let prt = tag_at(d, tag::PREDICTOR);
    let mut predictor = p.predictor;
    match predictor {
        Predictor::None => {}
        Predictor::Horizontal if bits < 8 => {
            return Err(unsupported(format!("TIFF horizontal predictor on {bits}-bit samples is not supported"), prt))
        }
        Predictor::Float if !float => {
            return Err(unsupported("TIFF floating-point predictor on integer samples is not supported".into(), prt))
        }
        Predictor::Horizontal | Predictor::Float => {}
        Predictor::Other(v) => return Err(unsupported(format!("TIFF Predictor {v} is not supported"), prt)),
    }
    if predictor != Predictor::None && !matches!(p.compression, Compression::Lzw | Compression::Deflate) {
        soft(
            opts.strict,
            warnings,
            ImagingError::format("TIFF predictor on data without LZW or Deflate compression is ignored").at(prt),
        )?;
        predictor = Predictor::None;
    }

    // CCITT: 1-bit grey only
    let fax = match p.compression {
        Compression::Ccitt1D => Some(Coding::ModifiedHuffman),
        Compression::Group3 => {
            Some(Coding::Group3 { two_d: fax_options(r, d, tag::T4_OPTIONS, "T4Options")? & 1 == 1 })
        }
        Compression::Group4 => {
            fax_options(r, d, tag::T6_OPTIONS, "T6Options")?;
            Some(Coding::Group4)
        }
        _ => None,
    };
    if fax.is_some() {
        if !matches!(p.photometric, Photometric::WhiteIsZero | Photometric::BlackIsZero) {
            return Err(unsupported(
                format!("TIFF CCITT data with {kind} samples is not supported (only 1-bit grey)"),
                pt,
            ));
        }
        if bits != 1 || spp != 1 || float {
            let at = if spp != 1 { tag_at(d, tag::SAMPLES) } else { bt };
            return Err(unsupported(
                format!(
                    "TIFF CCITT data must be 1-bit grey, not {bits}-bit with {spp} sample{}",
                    if spp == 1 { "" } else { "s" }
                ),
                at,
            ));
        }
    }
    let jpeg =
        if p.compression == Compression::Jpeg { Some(jpeg_strip::plan(r, d, p, base, opts, warnings)?) } else { None };

    // channels: colour, then alpha
    let extras = spp - base;
    let es = &p.extra_samples;
    let et = tag_at(d, tag::EXTRA_SAMPLES);
    let mut sel: Vec<usize> = (0..base).collect();
    let mut premultiplied = None;
    let has_alpha = extras > 0 && matches!(base, 1 | 3) && p.photometric != Photometric::Palette;
    if has_alpha {
        let kind = es.first().copied().unwrap_or(0);
        if kind == 0 {
            soft(
                opts.strict,
                warnings,
                ImagingError::format("TIFF extra sample of unspecified meaning taken as unassociated alpha").at(et),
            )?;
        }
        if kind == 1 {
            premultiplied = Some(base);
        }
        sel.push(base);
    }
    let dropped = extras - has_alpha as usize;
    if dropped > 0 {
        soft(
            opts.strict,
            warnings,
            ImagingError::format(format!("{dropped} TIFF extra sample{} dropped", if dropped == 1 { "" } else { "s" }))
                .at(et),
        )?;
    }
    let mode = match (base, has_alpha, p.photometric) {
        (_, _, Photometric::Palette) => Mode::Indexed,
        (1, false, _) => Mode::Grey,
        (1, true, _) => Mode::GreyAlpha,
        (3, false, _) => Mode::Rgb,
        (3, true, _) => Mode::Rgba,
        _ => Mode::Cmyk,
    };
    let depth = match (float, bits) {
        (true, _) => Depth::F32,
        (false, 16) => Depth::U16,
        _ => Depth::U8,
    };
    let space = if float { ColorSpace::Linear } else { ColorSpace::Srgb };
    let out = PixelFormat { mode, depth, space };

    let palette = if p.photometric == Photometric::Palette {
        let e = d
            .get(tag::COLOR_MAP)
            .ok_or_else(|| ImagingError::format("TIFF palette page has no ColorMap tag").at(d.offset))?;
        let n = 1usize << bits;
        if e.count != 3 * n as u64 {
            return Err(unsupported(format!("TIFF ColorMap has {} values, not {}", e.count, 3 * n), e.at));
        }
        let v = r.uints(e)?;
        let eight = v.iter().all(|&c| c < 256);
        let to8 = |c: u64| if eight { c as u8 } else { ((c * 255 + 32767) / 65535) as u8 };
        Some((0..n).map(|i| [to8(v[i]), to8(v[n + i]), to8(v[2 * n + i]), 255]).collect())
    } else {
        None
    };

    // the data's layout
    let (unit_w, unit_h, tiled) = match p.layout {
        Layout::Strips { rows_per_strip } => {
            if rows_per_strip == 0 && p.height > 0 {
                return Err(ImagingError::format("TIFF RowsPerStrip is 0").at(tag_at(d, tag::ROWS_PER_STRIP)));
            }
            (p.width, rows_per_strip.max(1), false)
        }
        Layout::Tiles { width, height } => {
            let at = tag_at(d, tag::TILE_WIDTH);
            if width == 0 || height == 0 {
                return Err(ImagingError::format("TIFF tile size is 0").at(at));
            }
            // tiles may be larger than the image, but not without bound
            let max_w = p.width.max(1024).next_multiple_of(16) as u64;
            let max_h = p.height.max(1024).next_multiple_of(16) as u64;
            if width as u64 > max_w || height as u64 > max_h {
                return Err(ImagingError::format(format!(
                    "TIFF tile size {width} x {height} is too large for the image"
                ))
                .at(at));
            }
            opts.limits.check(width as u64, height as u64)?;
            (width, height, true)
        }
    };
    let across = p.width.div_ceil(unit_w.max(1));
    let down = p.height.div_ceil(unit_h);
    let planar = p.planar && spp > 1;
    let planes = if planar { spp } else { 1 };
    let units = across as u64 * down as u64 * planes as u64;
    let (ot, ct_tag) =
        if tiled { (tag::TILE_OFFSETS, tag::TILE_COUNTS) } else { (tag::STRIP_OFFSETS, tag::STRIP_COUNTS) };
    let what = if tiled { "tile" } else { "strip" };
    let oe = d.get(ot).ok_or_else(|| ImagingError::format(format!("TIFF page has no {what} offsets")).at(d.offset))?;
    if oe.count < units {
        return Err(ImagingError::format(format!("TIFF page has {} {what}s; it needs {units}", oe.count)).at(oe.at));
    }
    if oe.count > units {
        soft(
            opts.strict,
            warnings,
            ImagingError::format(format!("TIFF page has {} {what}s; it needs only {units}", oe.count)).at(oe.at),
        )?;
    }
    let mut offsets = r.uints(oe)?;
    offsets.truncate(units as usize);
    let counts = match d.get(ct_tag) {
        Some(e) => {
            if e.count < units {
                return Err(ImagingError::format(format!(
                    "TIFF page has {} {what} byte counts; it needs {units}",
                    e.count
                ))
                .at(e.at));
            }
            let mut c = r.uints(e)?;
            c.truncate(units as usize);
            c
        }
        None if p.compression == Compression::None => {
            let sp = if planar { 1 } else { spp } as u64;
            let rb = (unit_w as u64 * sp * bits as u64).div_ceil(8);
            vec![rb * unit_h as u64; units as usize]
        }
        None => return Err(ImagingError::format(format!("TIFF page has no {what} byte counts")).at(d.offset)),
    };
    let sample_be = if predictor == Predictor::Float { true } else { r.big_endian };
    Ok(Plan {
        w: p.width,
        h: p.height,
        bits,
        spp,
        float,
        planar,
        compression: p.compression,
        fax,
        jpeg,
        predictor,
        fill_reversed: p.fill_order_reversed,
        sample_be,
        sel,
        premultiplied,
        invert: p.photometric == Photometric::WhiteIsZero,
        scale: bits < 8 && p.photometric != Photometric::Palette,
        out,
        palette,
        unit_w,
        unit_h,
        across,
        down,
        tiled,
        offsets,
        counts,
        offsets_at: oe.at,
    })
}

/// One strip or tile in the raster's format (`w` x `h`, its part inside the image), with its warnings.
pub(super) struct Unit {
    pub(super) px: Vec<u8>,
    pub(super) warnings: Vec<ImagingError>,
    /// JPEG data whose subsampling differs from the YCbCrSubsampling tag (one warning for the page).
    pub(super) subsampling_differs: bool,
    /// JPEG data whose JFIF or APP14 segment disagrees with PhotometricInterpretation (one warning for the page).
    pub(super) color_differs: bool,
}

/// Decodes a page's pixels.
pub(super) fn pixels(
    r: &Bytes,
    d: &Ifd,
    p: &PageInfo,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Raster, ImagingError> {
    let plan = plan(r, d, p, opts, warnings)?;
    let n = plan.across as usize * plan.down as usize;
    let runner = Runner::new(opts.threads);
    let units = runner.items(n, |u| unit(r, &plan, u, opts))?;
    for u in &units {
        warnings.extend(u.warnings.iter().cloned());
    }
    if let Some(j) = &plan.jpeg {
        if units.iter().any(|u| u.color_differs) {
            soft(opts.strict, warnings, j.color_warning(tag_at(d, tag::PHOTOMETRIC)))?;
        }
        if units.iter().any(|u| u.subsampling_differs) {
            soft(opts.strict, warnings, j.subsampling_warning())?;
        }
    }
    let bpp = plan.out.bytes_per_pixel();
    let mut raster = runner.map_tiles(plan.w, plan.h, plan.out, |rect, px| {
        let (x0, y0) = (rect.x as u32, rect.y as u32);
        let (x1, y1) = (x0 + rect.w as u32, y0 + rect.h as u32);
        let row = rect.w as usize * bpp;
        for uy in y0 / plan.unit_h..y1.div_ceil(plan.unit_h) {
            for ux in x0 / plan.unit_w..x1.div_ceil(plan.unit_w) {
                let u = &units[(uy * plan.across + ux) as usize];
                let (ux0, uy0) = (ux * plan.unit_w, uy * plan.unit_h);
                let uw = plan.unit_w.min(plan.w - ux0);
                let (cx0, cx1) = (x0.max(ux0), x1.min(ux0 + uw));
                let (cy0, cy1) = (y0.max(uy0), y1.min(uy0 + plan.unit_h).min(plan.h));
                let n = (cx1 - cx0) as usize * bpp;
                for y in cy0..cy1 {
                    let src = ((y - uy0) as usize * uw as usize + (cx0 - ux0) as usize) * bpp;
                    let dst = (y - y0) as usize * row + (cx0 - x0) as usize * bpp;
                    px[dst..dst + n].copy_from_slice(&u.px[src..src + n]);
                }
            }
        }
        Ok(())
    })?;
    if let Some(pal) = plan.palette {
        raster.set_palette(pal)?;
        if opts.expand_palette {
            raster = raster.convert(PixelFormat::RGBA8, &ConvertOptions::default())?;
        }
    }
    Ok(raster)
}

/// Decodes strip or tile `u` (all its planes).
fn unit(r: &Bytes, plan: &Plan, u: usize, opts: &DecodeOptions) -> Result<Unit, ImagingError> {
    let (ux, uy) = (u as u32 % plan.across, u as u32 / plan.across);
    let (x0, y0) = (ux * plan.unit_w, uy * plan.unit_h);
    let uw = plan.unit_w.min(plan.w - x0) as usize;
    let uh = plan.unit_h.min(plan.h - y0) as usize;
    // stored size: tiles at full size, strips cut at the image's bottom
    let dw = plan.unit_w as usize;
    let dh = if plan.tiled { plan.unit_h as usize } else { uh };
    let planes = if plan.planar { plan.spp } else { 1 };
    let sp = if plan.planar { 1 } else { plan.spp };
    let rb = (dw * sp * plan.bits as usize).div_ceil(8);
    let what = if plan.tiled { "tile" } else { "strip" };
    let mut warnings = Vec::new();
    if plan.jpeg.is_some() {
        let (data, at) = unit_data(r, plan, u, opts, &mut warnings)?;
        return jpeg_strip::unit(plan, &data, at, u, (uw, uh), opts, warnings);
    }
    let mut good_rows = dh;
    let mut bufs = Vec::with_capacity(planes);
    let n_units = plan.across as usize * plan.down as usize;
    for pl in 0..planes {
        let k = pl * n_units + u;
        let (data, at) = unit_data(r, plan, k, opts, &mut warnings)?;
        let expected = rb * dh;
        let mut buf = super::super::raster::alloc_zeroed(expected)?;
        let (written, err) = decompress(plan, &data, &mut buf, rb);
        let rows = written / rb.max(1);
        if rows < dh {
            let e = match err {
                Some((m, inner)) => {
                    ImagingError::format(format!("TIFF {what} {k}: {m}")).at(at.saturating_add(inner as u64))
                }
                None => ImagingError::format(format!("TIFF {what} {k} holds only {rows} of its {dh} rows")).at(at),
            };
            // rows of the image the unit was meant to hold
            if rows < uh {
                if !opts.allow_partial {
                    return Err(e);
                }
                warnings.push(e);
            }
            good_rows = good_rows.min(rows);
        }
        unpredict(plan, &mut buf[..good_rows.min(rows) * rb], rb, sp, r.big_endian);
        bufs.push(buf);
    }
    let bpp = plan.out.bytes_per_pixel();
    let rows = good_rows.min(uh);
    let mut px = super::super::raster::alloc_zeroed(uw * uh * bpp)?;
    let mut planes_rows: Vec<&[u8]> = Vec::with_capacity(planes);
    for y in 0..rows {
        planes_rows.clear();
        planes_rows.extend(bufs.iter().map(|b| &b[y * rb..(y + 1) * rb]));
        convert_row(plan, &planes_rows, &mut px[y * uw * bpp..(y + 1) * uw * bpp], uw);
    }
    Ok(Unit { px, warnings, subsampling_differs: false, color_differs: false })
}

/// The stored bytes of strip or tile `k` (bit-reversed for FillOrder 2), and where they are in the file (the
/// offsets tag when they are not).
fn unit_data<'a>(
    r: &Bytes<'a>,
    plan: &Plan,
    k: usize,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<(std::borrow::Cow<'a, [u8]>, u64), ImagingError> {
    let what = if plan.tiled { "tile" } else { "strip" };
    let (off, cnt) = (plan.offsets[k], plan.counts[k]);
    let len = r.len();
    let at = if off < len { off } else { plan.offsets_at };
    if cnt > opts.limits.max_chunk as u64 {
        return Err(ImagingError::limit(format!("TIFF {what} {k} is larger than the limits allow")).at(at));
    }
    let end = off.saturating_add(cnt);
    if end > len {
        soft(
            opts.strict,
            warnings,
            ImagingError::format(format!("TIFF {what} {k} runs past the end of the file")).at(at),
        )?;
    }
    let data = if off < len { &r.b[off as usize..end.min(len) as usize] } else { &[][..] };
    Ok(if plan.fill_reversed {
        (std::borrow::Cow::Owned(data.iter().map(|b| b.reverse_bits()).collect()), at)
    } else {
        (std::borrow::Cow::Borrowed(data), at)
    })
}

/// Decompresses into `out` (rows of `rb` bytes): how much was written and, when the data is damaged, what and
/// where in the data.
fn decompress(plan: &Plan, data: &[u8], out: &mut [u8], rb: usize) -> (usize, Option<(String, usize)>) {
    if let Some(coding) = plan.fax {
        return ccitt::decompress(coding, plan.unit_w, data, out, rb);
    }
    match plan.compression {
        Compression::PackBits => packbits(data, out),
        Compression::Lzw => {
            let old = data.len() >= 2 && data[0] == 0 && data[1] & 1 == 1;
            let mut pos = 0;
            let res = if old {
                lzw_into(lzw::Variant::TiffOld, &mut LsbBits::new(data), out, &mut pos)
            } else {
                lzw_into(lzw::Variant::Tiff, &mut MsbBits::new(data), out, &mut pos)
            };
            (pos, res.err().map(|e| (e.message.to_string(), e.offset)))
        }
        Compression::Deflate => {
            let opts = InflateOptions::new(compress::Format::Zlib);
            let mut z = Inflater::new(&opts);
            let (mut at, mut written) = (0, 0);
            loop {
                match z.decompress(&data[at..], &mut out[written..]) {
                    Ok(p) => {
                        at += p.consumed;
                        written += p.written;
                        if p.status != Status::OutputFull || written == out.len() {
                            if p.status == Status::NeedInput && written < out.len() {
                                return (written, Some(("Deflate data ends early".into(), data.len())));
                            }
                            return (written, None);
                        }
                    }
                    Err(e) => return (written, Some((e.message, e.offset as usize))),
                }
            }
        }
        _ => {
            let n = data.len().min(out.len());
            out[..n].copy_from_slice(&data[..n]);
            (n, None)
        }
    }
}

fn lzw_into<R: BitRead>(
    v: lzw::Variant,
    bits: &mut R,
    out: &mut [u8],
    pos: &mut usize,
) -> Result<lzw::Status, lzw::LzwError> {
    lzw::Decoder::new(v).decode(bits, out, pos)
}

/// PackBits run lengths.
pub(super) fn packbits(data: &[u8], out: &mut [u8]) -> (usize, Option<(String, usize)>) {
    let (mut i, mut o) = (0, 0);
    while o < out.len() && i < data.len() {
        let n = data[i] as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let avail = (data.len() - i).min(k).min(out.len() - o);
            out[o..o + avail].copy_from_slice(&data[i..i + avail]);
            o += avail;
            if avail < k && o < out.len() {
                return (o, Some(("PackBits literal run is cut short".into(), i - 1)));
            }
            i += k;
        } else if n != -128 {
            let Some(&b) = data.get(i) else {
                return (o, Some(("PackBits repeat has no byte".into(), i - 1)));
            };
            i += 1;
            let k = (1 - n as isize) as usize;
            let k = k.min(out.len() - o);
            out[o..o + k].fill(b);
            o += k;
        }
    }
    (o, None)
}

/// Undoes the predictor on whole rows of one plane (`sp` samples per pixel).
fn unpredict(plan: &Plan, buf: &mut [u8], rb: usize, sp: usize, big_endian: bool) {
    if rb == 0 {
        return;
    }
    match plan.predictor {
        Predictor::Horizontal => {
            for row in buf.chunks_mut(rb) {
                match plan.bits {
                    8 => {
                        for i in sp..row.len() {
                            row[i] = row[i].wrapping_add(row[i - sp]);
                        }
                    }
                    16 => {
                        let get = |s: &[u8], i: usize| {
                            let a = [s[2 * i], s[2 * i + 1]];
                            if big_endian {
                                u16::from_be_bytes(a)
                            } else {
                                u16::from_le_bytes(a)
                            }
                        };
                        let n = row.len() / 2;
                        for i in sp..n {
                            let v = get(row, i).wrapping_add(get(row, i - sp));
                            let b = if big_endian { v.to_be_bytes() } else { v.to_le_bytes() };
                            row[2 * i..2 * i + 2].copy_from_slice(&b);
                        }
                    }
                    _ => {
                        let get = |s: &[u8], i: usize| {
                            let a = [s[4 * i], s[4 * i + 1], s[4 * i + 2], s[4 * i + 3]];
                            if big_endian {
                                u32::from_be_bytes(a)
                            } else {
                                u32::from_le_bytes(a)
                            }
                        };
                        let n = row.len() / 4;
                        for i in sp..n {
                            let v = get(row, i).wrapping_add(get(row, i - sp));
                            let b = if big_endian { v.to_be_bytes() } else { v.to_le_bytes() };
                            row[4 * i..4 * i + 4].copy_from_slice(&b);
                        }
                    }
                }
            }
        }
        Predictor::Float => {
            // bytes differenced with a stride of one pixel, then split into planes of most to least significant
            // byte; the result is big-endian
            let mut tmp = vec![0u8; rb];
            let wc = rb / 4;
            for row in buf.chunks_mut(rb) {
                for i in sp..row.len() {
                    row[i] = row[i].wrapping_add(row[i - sp]);
                }
                tmp.copy_from_slice(row);
                for k in 0..wc {
                    for b in 0..4 {
                        row[4 * k + b] = tmp[b * wc + k];
                    }
                }
            }
        }
        _ => {}
    }
}

/// Each byte of 1-bit samples as eight 8-bit grey pixels: as stored (0 black), and turned (WhiteIsZero).
static BITS_TO_GREY: [[[u8; 8]; 256]; 2] = bits_to_grey();

const fn bits_to_grey() -> [[[u8; 8]; 256]; 2] {
    let mut t = [[[0u8; 8]; 256]; 2];
    let mut b = 0;
    while b < 256 {
        let mut i = 0;
        while i < 8 {
            let set = (b >> (7 - i)) & 1 == 1;
            t[0][b][i] = if set { 255 } else { 0 };
            t[1][b][i] = if set { 0 } else { 255 };
            i += 1;
        }
        b += 1;
    }
    t
}

/// One row of a strip or tile in the raster's format.
fn convert_row(plan: &Plan, planes: &[&[u8]], out: &mut [u8], w: usize) {
    let nc = plan.sel.len();
    let spp = plan.spp;
    // sample `s` of pixel `x`: its plane and index in that plane
    let place = |x: usize, s: usize| if plan.planar { (s, x) } else { (0, x * spp + s) };
    match (plan.bits, plan.float) {
        (1, false) if nc == 1 && spp == 1 && plan.scale && plan.premultiplied.is_none() => {
            // bilevel grey: eight pixels per byte
            let t = if plan.invert { &BITS_TO_GREY[1] } else { &BITS_TO_GREY[0] };
            let (whole, rest) = out[..w].as_chunks_mut::<8>();
            for (o, &b) in whole.iter_mut().zip(planes[0]) {
                *o = t[b as usize];
            }
            if !rest.is_empty() {
                let b = planes[0][whole.len()];
                let n = rest.len();
                rest.copy_from_slice(&t[b as usize][..n]);
            }
        }
        (8, false) => {
            let identity = !plan.planar && nc == spp && !plan.invert;
            if identity {
                out.copy_from_slice(&planes[0][..w * spp]);
            } else {
                for x in 0..w {
                    for (c, &s) in plan.sel.iter().enumerate() {
                        let (pl, i) = place(x, s);
                        out[x * nc + c] = planes[pl][i];
                    }
                }
                if plan.invert {
                    for px in out.chunks_mut(nc) {
                        px[0] = 255 - px[0];
                    }
                }
            }
            if let Some(a) = plan.premultiplied {
                unpremultiply8(out, nc, a);
            }
        }
        (16, false) => {
            let be = plan.sample_be;
            for x in 0..w {
                for (c, &s) in plan.sel.iter().enumerate() {
                    let (pl, i) = place(x, s);
                    let b = [planes[pl][2 * i], planes[pl][2 * i + 1]];
                    let mut v = if be { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) };
                    if plan.invert && c == 0 {
                        v = 65535 - v;
                    }
                    out[(x * nc + c) * 2..(x * nc + c) * 2 + 2].copy_from_slice(&v.to_ne_bytes());
                }
            }
            if let Some(a) = plan.premultiplied {
                for px in out.chunks_mut(nc * 2) {
                    let al = u16::from_ne_bytes([px[2 * a], px[2 * a + 1]]) as u32;
                    for c in 0..a {
                        let v = u16::from_ne_bytes([px[2 * c], px[2 * c + 1]]) as u32;
                        let v = (v * 65535 + al / 2).checked_div(al).map_or(0, |q| q.min(65535)) as u16;
                        px[2 * c..2 * c + 2].copy_from_slice(&v.to_ne_bytes());
                    }
                }
            }
        }
        (_, true) => {
            let be = plan.sample_be;
            for x in 0..w {
                for (c, &s) in plan.sel.iter().enumerate() {
                    let (pl, i) = place(x, s);
                    let b = [planes[pl][4 * i], planes[pl][4 * i + 1], planes[pl][4 * i + 2], planes[pl][4 * i + 3]];
                    let mut v = f32::from_bits(if be { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) });
                    if plan.invert && c == 0 {
                        v = 1.0 - v;
                    }
                    out[(x * nc + c) * 4..(x * nc + c) * 4 + 4].copy_from_slice(&v.to_ne_bytes());
                }
            }
            if let Some(a) = plan.premultiplied {
                for px in out.chunks_mut(nc * 4) {
                    let al = f32::from_ne_bytes([px[4 * a], px[4 * a + 1], px[4 * a + 2], px[4 * a + 3]]);
                    for c in 0..a {
                        let v = f32::from_ne_bytes([px[4 * c], px[4 * c + 1], px[4 * c + 2], px[4 * c + 3]]);
                        let v = if al > 0.0 { v / al } else { 0.0 };
                        px[4 * c..4 * c + 4].copy_from_slice(&v.to_ne_bytes());
                    }
                }
            }
        }
        (bits, false) => {
            // 1, 2 and 4-bit samples, packed from the high bit of each byte; rows start on a byte
            let mask = (1u32 << bits) - 1;
            let mul = if plan.scale { 255 / mask } else { 1 };
            for x in 0..w {
                for (c, &s) in plan.sel.iter().enumerate() {
                    let (pl, i) = place(x, s);
                    let bit = i * bits as usize;
                    let byte = planes[pl][bit / 8] as u32;
                    let mut v = (byte >> (8 - bits as usize - bit % 8)) & mask;
                    if plan.invert && c == 0 {
                        v = mask - v;
                    }
                    out[x * nc + c] = (v * mul) as u8;
                }
            }
            if let Some(a) = plan.premultiplied {
                unpremultiply8(out, nc, a);
            }
        }
    }
}

/// Un-premultiplies 8-bit pixels of `nc` channels whose alpha is channel `a` (after the colour channels).
fn unpremultiply8(out: &mut [u8], nc: usize, a: usize) {
    for px in out.chunks_mut(nc) {
        let al = px[a] as u32;
        for v in &mut px[..a] {
            *v = (*v as u32 * 255 + al / 2).checked_div(al).map_or(0, |q| q.min(255)) as u8;
        }
    }
}

/// The end of the furthest byte a directory refers to: itself, its values, its strips and tiles.
pub(super) fn extent(r: &Bytes, d: &Ifd) -> u64 {
    let len = r.len();
    let mut end = d.end.min(len);
    let mut seen = |a: u64, n: u64| {
        let e = a.saturating_add(n);
        if e <= len {
            end = end.max(e);
        }
    };
    for e in &d.entries {
        if let Some((a, n)) = e.value {
            seen(a, n);
        }
    }
    for (o, c) in [(tag::STRIP_OFFSETS, tag::STRIP_COUNTS), (tag::TILE_OFFSETS, tag::TILE_COUNTS)] {
        let (Some(oe), Some(ce)) = (d.get(o), d.get(c)) else { continue };
        if let (Ok(os), Ok(cs)) = (r.uints(oe), r.uints(ce)) {
            for (&a, &n) in os.iter().zip(cs.iter()) {
                seen(a, n);
            }
        }
    }
    end
}
