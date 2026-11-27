//! Writing TIFF files: one or more pages, chunky samples, strips or tiles, classic TIFF or BigTIFF.

use std::borrow::Cow;

use super::super::jpeg::{self, JpegColor, Subsampling};
use super::super::{
    ColorSpace, ConvertOptions, Density, DensityUnit, Depth, ImageMeta, ImagingError, Mode, Orientation, PixelFormat,
    Raster, Runner,
};
use super::ifd::{self, tag};
use super::{ccitt, BigTiff, Compression, EncodeLayout, EncodeOptions, Photometric, Predictor};

/// The text key XMP is kept under.
const XMP_KEY: &str = "XML:com.adobe.xmp";
/// The uncompressed bytes [`EncodeLayout::Strips`] aims for per strip.
const STRIP_TARGET: usize = 64 * 1024;
/// The largest tile side accepted.
const MAX_TILE: u32 = 65536;
/// The largest JPEG frame side, and so of a JPEG strip or tile.
const MAX_JPEG: u32 = 65535;

/// How a page's samples are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Samples {
    /// 1, 2 or 4-bit grey from 8-bit values (scaled), or palette indices.
    Low(u32),
    /// 8-bit samples as stored.
    Eight,
    /// 16-bit samples.
    Sixteen,
    /// 32-bit floats.
    Float,
}

/// A page ready to cut into strips or tiles.
struct Prepared<'a> {
    raster: Cow<'a, Raster>,
    samples: Samples,
    /// Samples per pixel.
    spp: usize,
    bits: u16,
    photometric: Photometric,
    alpha: bool,
    /// The colour map (indexed pages): `1 << bits` entries.
    colormap: Option<Vec<[u8; 4]>>,
    predictor: Predictor,
    /// Pixels per stored row of one strip or tile, and rows per strip or tile.
    unit_w: u32,
    unit_h: u32,
    tiled: bool,
    /// JPEG pages: the coder, and the tables stream once the units are written.
    jpeg: Option<JpegPage>,
}

/// A JPEG page being written.
struct JpegPage {
    page: jpeg::Page,
    /// YCbCr pages: the YCbCrSubsampling tag's factors.
    ycbcr: Option<(u16, u16)>,
    /// The JPEGTables stream.
    tables: Vec<u8>,
}

impl Prepared<'_> {
    /// Bytes per stored row of one strip or tile.
    fn row_bytes(&self) -> usize {
        (self.unit_w as usize * self.spp * self.bits as usize).div_ceil(8)
    }
}

/// Checks the options that do not depend on the page.
pub(crate) fn check_options(o: &EncodeOptions) -> Result<(), ImagingError> {
    match o.compression {
        Compression::None | Compression::PackBits | Compression::Lzw | Compression::Deflate | Compression::Group4 => {}
        Compression::Jpeg => {
            jpeg::check_options(&o.jpeg.jpeg())?;
            if o.jpeg.color == Some(JpegColor::Ycck) {
                return Err(ImagingError::invalid("TIFF JPEG data cannot be stored as YCCK (use CMYK)"));
            }
            if o.jpeg.subsampling == Subsampling::S440 {
                return Err(ImagingError::invalid(
                    "TIFF JPEG data cannot have 4:4:0 chroma (TIFF's vertical subsampling is never above the \
                     horizontal)",
                ));
            }
        }
        c => {
            return Err(ImagingError::invalid(format!(
                "TIFF compression {} cannot be written (none, PackBits, LZW, Deflate, Group 4 and JPEG can)",
                c.code()
            )))
        }
    }
    if o.deflate_level > 9 {
        return Err(ImagingError::invalid(format!("TIFF Deflate level {} is not 0 to 9", o.deflate_level)));
    }
    if let Some(p) = o.predictor {
        match p {
            Predictor::None => {}
            Predictor::Horizontal | Predictor::Float => {
                if !matches!(o.compression, Compression::Lzw | Compression::Deflate) {
                    return Err(ImagingError::invalid("a TIFF predictor needs LZW or Deflate compression"));
                }
            }
            Predictor::Other(v) => return Err(ImagingError::invalid(format!("TIFF Predictor {v} cannot be written"))),
        }
    }
    match o.layout {
        EncodeLayout::Strips => {}
        EncodeLayout::StripRows(0) => return Err(ImagingError::invalid("TIFF rows per strip must be at least 1")),
        EncodeLayout::StripRows(_) => {}
        EncodeLayout::Tiles { width, height } => {
            for v in [width, height] {
                if v == 0 || !v.is_multiple_of(16) || v > MAX_TILE {
                    return Err(ImagingError::invalid(format!(
                        "TIFF tile size {width} x {height} must be multiples of 16 from 16 to {MAX_TILE}"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// The smallest of 1, 2, 4 or 8 bits holding `n` values.
fn bits_for(n: usize) -> u32 {
    match n {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    }
}

/// Decides how a page is written.
fn prepare<'a>(r: &'a Raster, o: &EncodeOptions) -> Result<Prepared<'a>, ImagingError> {
    let (w, h) = (r.width(), r.height());
    if w == 0 || h == 0 {
        return Err(ImagingError::invalid(format!("a TIFF page cannot be empty ({w} x {h})")));
    }
    if o.compression == Compression::Jpeg {
        return prepare_jpeg(r, o);
    }
    let fmt = r.format();
    let conv = |f: PixelFormat| -> Result<Cow<'a, Raster>, ImagingError> {
        Ok(Cow::Owned(r.convert(f, &ConvertOptions::default())?))
    };
    let explicit_horizontal = o.predictor == Some(Predictor::Horizontal);
    let mut colormap = None;
    let (raster, samples, photometric) = match (fmt.mode, fmt.depth) {
        (Mode::Indexed, _) => {
            if r.palette().iter().any(|c| c[3] != 255) {
                // TIFF palettes hold no alpha
                (conv(PixelFormat::RGBA8)?, Samples::Eight, Photometric::Rgb)
            } else {
                let mut max = 0u8;
                for y in 0..h {
                    r.row_runs(0, y, w as usize, |_, px| max = max.max(px.iter().copied().max().unwrap_or(0)));
                }
                let n = r.palette().len().max(max as usize + 1);
                let bits = if explicit_horizontal { 8 } else { bits_for(n) };
                let mut map = r.palette().to_vec();
                map.resize(1 << bits, [0, 0, 0, 255]);
                colormap = Some(map);
                let s = if bits == 8 { Samples::Eight } else { Samples::Low(bits) };
                (Cow::Borrowed(r), s, Photometric::Palette)
            }
        }
        (Mode::Cmyk, Depth::U8) => (Cow::Borrowed(r), Samples::Eight, Photometric::Separated),
        (Mode::Cmyk, Depth::U16) => (Cow::Borrowed(r), Samples::Sixteen, Photometric::Separated),
        (Mode::Cmyk, Depth::F32) => {
            (conv(PixelFormat { depth: Depth::U16, ..fmt })?, Samples::Sixteen, Photometric::Separated)
        }
        (mode, depth) => {
            let ph =
                if matches!(mode, Mode::Grey | Mode::GreyAlpha) { Photometric::BlackIsZero } else { Photometric::Rgb };
            let raster = match depth {
                Depth::F32 if fmt.space != ColorSpace::Linear => {
                    conv(PixelFormat { space: ColorSpace::Linear, ..fmt })?
                }
                Depth::U8 | Depth::U16 if fmt.space != ColorSpace::Srgb => {
                    conv(PixelFormat { space: ColorSpace::Srgb, ..fmt })?
                }
                _ => Cow::Borrowed(r),
            };
            let s = match depth {
                Depth::U8 => Samples::Eight,
                Depth::U16 => Samples::Sixteen,
                Depth::F32 => Samples::Float,
            };
            let s = if s == Samples::Eight && mode == Mode::Grey && o.reduce && !explicit_horizontal {
                grey_bits(&raster)
            } else {
                s
            };
            (raster, s, ph)
        }
    };
    let mode = raster.format().mode;
    let spp = mode.channels();
    let alpha = matches!(mode, Mode::GreyAlpha | Mode::Rgba);
    let bits: u16 = match samples {
        Samples::Low(b) => b as u16,
        Samples::Eight => 8,
        Samples::Sixteen => 16,
        Samples::Float => 32,
    };
    let photometric = if bits == 1 && o.compression == Compression::Group4 && photometric == Photometric::BlackIsZero {
        Photometric::WhiteIsZero
    } else {
        photometric
    };
    if o.compression == Compression::Group4 && (bits != 1 || photometric == Photometric::Palette) {
        return Err(ImagingError::invalid(
            "TIFF Group 4 needs a 1-bit grey page: an 8-bit grey raster of only 0 and 255, with reduce on",
        ));
    }
    let lzw_or_deflate = matches!(o.compression, Compression::Lzw | Compression::Deflate);
    let predictor = match o.predictor {
        None if lzw_or_deflate && samples == Samples::Float => Predictor::Float,
        None if lzw_or_deflate && bits >= 8 && photometric != Photometric::Palette => Predictor::Horizontal,
        None => Predictor::None,
        Some(Predictor::Float) if samples != Samples::Float => {
            return Err(ImagingError::invalid("the TIFF floating-point predictor needs 32-bit float samples"))
        }
        Some(Predictor::Horizontal) if bits < 8 => {
            return Err(ImagingError::invalid("the TIFF horizontal predictor needs 8, 16 or 32-bit samples"))
        }
        Some(p) => p,
    };
    let row_bytes = |pw: u32| (pw as usize * spp * bits as usize).div_ceil(8);
    let (unit_w, unit_h, tiled) = match o.layout {
        EncodeLayout::Strips => {
            let rps = (STRIP_TARGET / row_bytes(w).max(1)).clamp(1, h as usize) as u32;
            (w, rps, false)
        }
        EncodeLayout::StripRows(n) => (w, n.min(h), false),
        EncodeLayout::Tiles { width, height } => {
            (width.min(w.next_multiple_of(16)), height.min(h.next_multiple_of(16)), true)
        }
    };
    let p = Prepared {
        raster,
        samples,
        spp,
        bits,
        photometric,
        alpha,
        colormap,
        predictor,
        unit_w,
        unit_h,
        tiled,
        jpeg: None,
    };
    if tiled && (p.row_bytes() as u64) * unit_h as u64 > u32::MAX as u64 {
        return Err(ImagingError::limit("a TIFF tile of that size holds more than 4 GiB"));
    }
    Ok(p)
}

/// Decides how a JPEG page is written: its colour, its samples and its strips or tiles (whole MCUs).
fn prepare_jpeg<'a>(r: &'a Raster, o: &EncodeOptions) -> Result<Prepared<'a>, ImagingError> {
    let (w, h) = (r.width(), r.height());
    let color = o.jpeg.color.unwrap_or(match r.format().mode {
        Mode::Grey | Mode::GreyAlpha => JpegColor::Grey,
        Mode::Cmyk => JpegColor::Cmyk,
        _ => JpegColor::YCbCr,
    });
    let photometric = match color {
        JpegColor::Grey => Photometric::BlackIsZero,
        JpegColor::Rgb => Photometric::Rgb,
        JpegColor::Cmyk => Photometric::Separated,
        _ => Photometric::YCbCr,
    };
    let page = jpeg::Page::new(r, color, &o.jpeg.jpeg())?;
    let (mw, mh) = page.mcu();
    let (unit_w, unit_h, tiled) = match o.layout {
        EncodeLayout::Tiles { width, height } => {
            if !width.is_multiple_of(mw) {
                return Err(ImagingError::invalid(format!(
                    "TIFF JPEG tiles must be a whole number of MCUs wide ({mw} pixels with this chroma); {width} is not"
                )));
            }
            (width.min(w.next_multiple_of(mw.max(16))), height.min(h.next_multiple_of(16)), true)
        }
        layout => {
            let rows = match layout {
                EncodeLayout::StripRows(n) => n,
                _ => (STRIP_TARGET / (w as usize * page.components()).max(1)).max(1) as u32,
            };
            // whole MCU rows, at most one frame's height
            let rows = if rows >= h { h } else { rows.next_multiple_of(mh).min(h) };
            (w, rows.min(MAX_JPEG / mh * mh), false)
        }
    };
    if unit_w > MAX_JPEG || unit_h > MAX_JPEG {
        return Err(ImagingError::invalid(format!(
            "TIFF JPEG {} of {unit_w} x {unit_h} pixels is over JPEG's 65 535 a side",
            if tiled { "tiles" } else { "strips" }
        )));
    }
    let ycbcr = (color == JpegColor::YCbCr).then(|| {
        let (a, b) = o.jpeg.subsampling.factors();
        (a as u16, b as u16)
    });
    Ok(Prepared {
        raster: Cow::Borrowed(r),
        samples: Samples::Eight,
        spp: page.components(),
        bits: 8,
        photometric,
        alpha: false,
        colormap: None,
        predictor: Predictor::None,
        unit_w,
        unit_h,
        tiled,
        jpeg: Some(JpegPage { page, ycbcr, tables: Vec::new() }),
    })
}

/// A JPEG page's strips or tiles: the coefficients of every unit, then (when optimizing) the counts of every unit
/// summed into one set of tables, then each unit's stream. Each step runs on the runner; the bytes do not depend
/// on the thread count.
fn jpeg_units(p: &mut Prepared, n: usize, runner: &Runner) -> Result<Vec<Vec<u8>>, ImagingError> {
    let (w, h) = (p.raster.width(), p.raster.height());
    let (uw, uh, tiled) = (p.unit_w, p.unit_h, p.tiled);
    let Some(jp) = p.jpeg.as_mut() else { return Ok(Vec::new()) };
    let page = &jp.page;
    let across = w.div_ceil(uw) as usize;
    let units = runner.items(n, |u| {
        let (x0, y0) = ((u % across) as u32 * uw, (u / across) as u32 * uh);
        let fh = if tiled { uh } else { uh.min(h - y0) };
        page.unit(x0, y0, uw, fh)
    })?;
    let counts = if page.optimizes() { runner.items(n, |u| Ok(page.count(&units[u])))? } else { Vec::new() };
    let tabs = page.tables(counts.iter());
    let streams = runner.items(n, |u| Ok(page.stream(&units[u], &tabs)))?;
    jp.tables = page.tables_stream(&tabs);
    Ok(streams)
}

/// The fewest bits (1, 2, 4 or 8) an 8-bit grey raster's values allow.
fn grey_bits(r: &Raster) -> Samples {
    // bit 0: only 0 and 255; bit 1: multiples of 85; bit 2: multiples of 17
    let mut ok = 7u8;
    let fits: [u8; 256] = std::array::from_fn(|v| {
        u8::from(v == 0 || v == 255) | (u8::from(v.is_multiple_of(85)) << 1) | (u8::from(v.is_multiple_of(17)) << 2)
    });
    for y in 0..r.height() {
        r.row_runs(0, y, r.width() as usize, |_, px| {
            for &v in px {
                ok &= fits[v as usize];
            }
        });
        if ok == 0 {
            return Samples::Eight;
        }
    }
    if ok & 1 != 0 {
        Samples::Low(1)
    } else if ok & 2 != 0 {
        Samples::Low(2)
    } else {
        Samples::Low(4)
    }
}

/// The file's byte order and offset size.
#[derive(Clone, Copy)]
struct Order {
    be: bool,
    big: bool,
}

impl Order {
    fn u16(self, v: u16) -> [u8; 2] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    fn u32(self, v: u32) -> [u8; 4] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    fn u64(self, v: u64) -> [u8; 8] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    /// An offset value: LONG or LONG8.
    fn off(self, v: u64) -> Vec<u8> {
        if self.big {
            self.u64(v).to_vec()
        } else {
            self.u32(v as u32).to_vec()
        }
    }
    fn off_type(self) -> u16 {
        if self.big {
            16
        } else {
            4
        }
    }
    fn ifd_type(self) -> u16 {
        if self.big {
            18
        } else {
            4
        }
    }
    fn inline(self) -> usize {
        if self.big {
            8
        } else {
            4
        }
    }
    fn header_size(self) -> u64 {
        if self.big {
            16
        } else {
            8
        }
    }
}

/// One directory entry: tag, type, count and the value bytes in the file's byte order.
#[derive(Clone, Debug)]
struct Field {
    tag: u16,
    typ: u16,
    count: u64,
    data: Vec<u8>,
}

/// What a placeholder field is filled with once the layout is known.
#[derive(Clone, Copy, Debug)]
enum Fill {
    /// The page's strip or tile offsets.
    Offsets,
    /// The offset of the page's sub-directory with this index.
    Sub(usize),
}

/// A directory to write.
#[derive(Default)]
struct Dir {
    fields: Vec<Field>,
    fills: Vec<(usize, Fill)>,
}

impl Dir {
    fn add(&mut self, tag: u16, typ: u16, count: u64, data: Vec<u8>) -> usize {
        self.fields.push(Field { tag, typ, count, data });
        self.fields.len() - 1
    }

    fn size(&self, o: Order) -> u64 {
        let (cs, es, ns) = if o.big { (8, 20, 8) } else { (2, 12, 4) };
        let values: u64 = self
            .fields
            .iter()
            .filter(|f| f.data.len() > o.inline())
            .map(|f| f.data.len().next_multiple_of(2) as u64)
            .sum();
        cs + self.fields.len() as u64 * es + ns + values
    }

    /// Writes the directory (entries sorted by tag) and its out-of-line values, at `at`.
    fn write(&self, o: Order, at: u64, next: u64, out: &mut Vec<u8>) {
        debug_assert_eq!(out.len() as u64, at);
        let mut order: Vec<usize> = (0..self.fields.len()).collect();
        order.sort_by_key(|&i| self.fields[i].tag);
        let (cs, es, ns) = if o.big { (8u64, 20u64, 8u64) } else { (2, 12, 4) };
        let mut values_at = at + cs + self.fields.len() as u64 * es + ns;
        if o.big {
            out.extend_from_slice(&o.u64(self.fields.len() as u64));
        } else {
            out.extend_from_slice(&o.u16(self.fields.len() as u16));
        }
        let mut values = Vec::new();
        for &i in &order {
            let f = &self.fields[i];
            out.extend_from_slice(&o.u16(f.tag));
            out.extend_from_slice(&o.u16(f.typ));
            if o.big {
                out.extend_from_slice(&o.u64(f.count));
            } else {
                out.extend_from_slice(&o.u32(f.count as u32));
            }
            if f.data.len() <= o.inline() {
                let mut v = f.data.clone();
                v.resize(o.inline(), 0);
                out.extend_from_slice(&v);
            } else {
                out.extend_from_slice(&o.off(values_at));
                values.extend_from_slice(&f.data);
                if !f.data.len().is_multiple_of(2) {
                    values.push(0);
                }
                values_at += f.data.len().next_multiple_of(2) as u64;
            }
        }
        out.extend_from_slice(&o.off(next));
        out.extend_from_slice(&values);
    }
}

/// Values of a field type (1 to 12), re-encoded from one byte order to another.
fn reorder(typ: u16, v: &[u8], from_be: bool, to_be: bool) -> Vec<u8> {
    let size = match typ {
        3 | 8 => 2,
        4 | 9 | 11 | 5 | 10 => 4,
        12 => 8,
        _ => 1,
    };
    if from_be == to_be || size == 1 {
        return v.to_vec();
    }
    let mut out = v.to_vec();
    for c in out.chunks_exact_mut(size) {
        c.reverse();
    }
    out
}

/// The parts of an EXIF block written to a TIFF page: Make and Model, and the EXIF (with interoperability) and
/// GPS directories, their values in the file's byte order. `None` when the block cannot be read.
struct ExifOut {
    make_model: Vec<Field>,
    exif: Option<Vec<Field>>,
    interop: Option<Vec<Field>>,
    gps: Option<Vec<Field>>,
}

fn exif_parts(block: &[u8], o: Order) -> Option<ExifOut> {
    let block = block.strip_prefix(b"Exif\0\0").unwrap_or(block);
    let (r, first) = ifd::header(block).ok()?;
    if first == 0 {
        return None;
    }
    let mut budget = r.len() / 12 + 1;
    let d0 = ifd::read_ifd(&r, first, &mut budget).ok()?;
    let copy = |d: &ifd::Ifd, skip: &[u16]| -> Vec<Field> {
        d.entries
            .iter()
            .filter(|e| !skip.contains(&e.tag) && matches!(e.typ, 1..=12) && e.count <= u32::MAX as u64)
            .filter_map(|e| {
                let v = r.value(e).ok()?;
                Some(Field { tag: e.tag, typ: e.typ, count: e.count, data: reorder(e.typ, v, r.big_endian, o.be) })
            })
            .collect()
    };
    let make_model = d0
        .entries
        .iter()
        .filter(|e| matches!(e.tag, tag::MAKE | tag::MODEL) && e.typ == 2 && e.count <= u32::MAX as u64)
        .filter_map(|e| Some(Field { tag: e.tag, typ: 2, count: e.count, data: r.value(e).ok()?.to_vec() }))
        .collect();
    let sub = |d: &ifd::Ifd, t: u16, budget: &mut u64| -> Option<ifd::Ifd> {
        let e = d.get(t)?;
        let at = r.uint(e).ok()?;
        if at == 0 {
            return None;
        }
        ifd::read_ifd(&r, at, budget).ok()
    };
    let mut exif = None;
    let mut interop = None;
    if let Some(de) = sub(&d0, tag::EXIF_IFD, &mut budget) {
        exif = Some(copy(&de, &[tag::INTEROP_IFD]));
        interop = sub(&de, tag::INTEROP_IFD, &mut budget).map(|di| copy(&di, &[]));
    }
    let gps = sub(&d0, tag::GPS_IFD, &mut budget).map(|dg| copy(&dg, &[]));
    Some(ExifOut { make_model, exif, interop, gps })
}

/// The first non-empty text entry under `key`, with NULs turned into new lines.
fn text_of<'m>(meta: &'m ImageMeta, key: &str) -> Option<Cow<'m, str>> {
    let t = meta.text.iter().find(|t| t.key == key && !t.value.is_empty())?;
    Some(if t.value.contains('\0') { Cow::Owned(t.value.replace('\0', "\n")) } else { Cow::Borrowed(&t.value) })
}

/// A rational as two LONGs.
fn rational(o: Order, n: u32, d: u32) -> Vec<u8> {
    let mut v = o.u32(n).to_vec();
    v.extend_from_slice(&o.u32(d));
    v
}

/// The page's directory (offsets as placeholders) and its sub-directories (EXIF, interoperability, GPS; the
/// interoperability one pointed to from the EXIF one).
fn directory(
    p: &Prepared,
    meta: &ImageMeta,
    o: Order,
    compression: Compression,
    page: (usize, usize),
    counts: &[u64],
) -> (Dir, Vec<Dir>) {
    let mut d = Dir::default();
    let r = &p.raster;
    let short = |v: u16| o.u16(v).to_vec();
    let long = |v: u32| o.u32(v).to_vec();
    if page.1 > 1 {
        d.add(tag::NEW_SUBFILE_TYPE, 4, 1, long(2));
    }
    d.add(tag::WIDTH, 4, 1, long(r.width()));
    d.add(tag::HEIGHT, 4, 1, long(r.height()));
    let bits: Vec<u8> = (0..p.spp).flat_map(|_| o.u16(p.bits)).collect();
    d.add(tag::BITS, 3, p.spp as u64, bits);
    d.add(tag::COMPRESSION, 3, 1, short(compression.code()));
    d.add(tag::PHOTOMETRIC, 3, 1, short(p.photometric.code()));
    if meta.orientation != Orientation::Normal {
        d.add(tag::ORIENTATION, 3, 1, short(meta.orientation.exif()));
    }
    d.add(tag::SAMPLES, 3, 1, short(p.spp as u16));
    d.add(tag::PLANAR, 3, 1, short(1));
    if let Some(den) = meta.density.filter(|d| d.x > 0 && d.y > 0) {
        let Density { x, y, unit } = den;
        let (xr, yr, u) = match unit {
            DensityUnit::Inch => (rational(o, x, 1), rational(o, y, 1), 2),
            DensityUnit::Meter => (rational(o, x, 100), rational(o, y, 100), 3),
            DensityUnit::Unknown => (rational(o, x, 1), rational(o, y, 1), 1),
        };
        d.add(tag::X_RES, 5, 1, xr);
        d.add(tag::Y_RES, 5, 1, yr);
        d.add(tag::RES_UNIT, 3, 1, short(u));
    }
    if compression == Compression::Group4 {
        d.add(tag::T6_OPTIONS, 4, 1, long(0));
    }
    if page.1 > 1 {
        let mut v = short(page.0.min(65535) as u16);
        v.extend_from_slice(&o.u16(page.1.min(65535) as u16));
        d.add(tag::PAGE_NUMBER, 3, 2, v);
    }
    if p.predictor != Predictor::None {
        d.add(tag::PREDICTOR, 3, 1, short(p.predictor.code()));
    }
    if let Some(map) = &p.colormap {
        let mut v = Vec::with_capacity(map.len() * 6);
        for c in 0..3 {
            for e in map {
                v.extend_from_slice(&o.u16(e[c] as u16 * 257));
            }
        }
        d.add(tag::COLOR_MAP, 3, map.len() as u64 * 3, v);
    }
    let n = counts.len() as u64;
    let count_bytes: Vec<u8> = counts.iter().flat_map(|&c| o.off(c)).collect();
    let placeholder = vec![0u8; count_bytes.len()];
    if p.tiled {
        d.add(tag::TILE_WIDTH, 4, 1, long(p.unit_w));
        d.add(tag::TILE_HEIGHT, 4, 1, long(p.unit_h));
        let i = d.add(tag::TILE_OFFSETS, o.off_type(), n, placeholder);
        d.fills.push((i, Fill::Offsets));
        d.add(tag::TILE_COUNTS, o.off_type(), n, count_bytes);
    } else {
        d.add(tag::ROWS_PER_STRIP, 4, 1, long(p.unit_h));
        let i = d.add(tag::STRIP_OFFSETS, o.off_type(), n, placeholder);
        d.fills.push((i, Fill::Offsets));
        d.add(tag::STRIP_COUNTS, o.off_type(), n, count_bytes);
    }
    if p.photometric == Photometric::Separated {
        d.add(tag::INK_SET, 3, 1, short(1));
        d.add(tag::NUMBER_OF_INKS, 3, 1, short(4));
    }
    if p.alpha {
        d.add(tag::EXTRA_SAMPLES, 3, 1, short(2));
    }
    if p.samples == Samples::Float {
        let v: Vec<u8> = (0..p.spp).flat_map(|_| o.u16(3)).collect();
        d.add(tag::SAMPLE_FORMAT, 3, p.spp as u64, v);
    }
    if let Some(j) = &p.jpeg {
        d.add(tag::JPEG_TABLES, 7, j.tables.len() as u64, j.tables.clone());
        if let Some((a, b)) = j.ycbcr {
            let mut v = short(a);
            v.extend_from_slice(&o.u16(b));
            d.add(tag::YCBCR_SUBSAMPLING, 3, 2, v);
            d.add(tag::YCBCR_POSITIONING, 3, 1, short(1));
            let v: Vec<u8> = [0, 255, 128, 255, 128, 255].iter().flat_map(|&n| rational(o, n, 1)).collect();
            d.add(tag::REFERENCE_BLACK_WHITE, 5, 6, v);
        }
    }

    // metadata
    let ascii = |s: &str| {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    };
    for (t, key) in [
        (tag::DESCRIPTION, "Description"),
        (tag::ARTIST, "Author"),
        (tag::SOFTWARE, "Software"),
        (tag::COPYRIGHT, "Copyright"),
    ] {
        if let Some(s) = text_of(meta, key) {
            let v = ascii(&s);
            d.add(t, 2, v.len() as u64, v);
        }
    }
    if let Some(t) = meta.modified {
        let ok = t.year <= 9999
            && (1..=12).contains(&t.month)
            && (1..=31).contains(&t.day)
            && t.hour < 24
            && t.minute < 60
            && t.second <= 60;
        if ok {
            let s = format!("{:04}:{:02}:{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
            let v = ascii(&s);
            d.add(tag::DATE_TIME, 2, v.len() as u64, v);
        }
    }
    if let Some(x) = meta.text.iter().find(|t| t.key == XMP_KEY && !t.value.is_empty()) {
        let v = x.value.as_bytes().to_vec();
        d.add(tag::XMP, 1, v.len() as u64, v);
    }
    if let Some(icc) = meta.icc.as_ref().filter(|i| !i.data.is_empty()) {
        d.add(tag::ICC, 7, icc.data.len() as u64, icc.data.clone());
    }
    let mut subs = Vec::new();
    if let Some(e) = meta.exif.as_deref().and_then(|b| exif_parts(b, o)) {
        for f in e.make_model {
            d.add(f.tag, f.typ, f.count, f.data);
        }
        if let Some(fields) = e.exif {
            let mut de = Dir { fields, fills: Vec::new() };
            if let Some(fi) = e.interop {
                // the interoperability directory follows the EXIF one
                let i = de.add(tag::INTEROP_IFD, o.ifd_type(), 1, o.off(0));
                de.fills.push((i, Fill::Sub(subs.len() + 1)));
                let i = d.add(tag::EXIF_IFD, o.ifd_type(), 1, o.off(0));
                d.fills.push((i, Fill::Sub(subs.len())));
                subs.push(de);
                subs.push(Dir { fields: fi, fills: Vec::new() });
            } else {
                let i = d.add(tag::EXIF_IFD, o.ifd_type(), 1, o.off(0));
                d.fills.push((i, Fill::Sub(subs.len())));
                subs.push(de);
            }
        }
        if let Some(fields) = e.gps {
            let i = d.add(tag::GPS_IFD, o.ifd_type(), 1, o.off(0));
            d.fills.push((i, Fill::Sub(subs.len())));
            subs.push(Dir { fields, fills: Vec::new() });
        }
    }
    (d, subs)
}

/// The stored bytes of strip or tile `u` before compression: full-size rows (tiles padded by repeating the last
/// column and row), samples in the file's byte order (big-endian for the floating-point predictor), with the
/// predictor applied.
fn unit_raw(p: &Prepared, u: usize, be: bool) -> Result<Vec<u8>, ImagingError> {
    let r = &*p.raster;
    let (w, h) = (r.width(), r.height());
    let across = w.div_ceil(p.unit_w) as usize;
    let (x0, y0) = ((u % across) as u32 * p.unit_w, (u / across) as u32 * p.unit_h);
    let uw = p.unit_w as usize;
    let rows = if p.tiled { p.unit_h } else { p.unit_h.min(h - y0) } as usize;
    let have = (p.unit_w.min(w - x0)) as usize;
    let rb = p.row_bytes();
    let bpp = r.format().bytes_per_pixel();
    let mut out = super::super::raster::alloc_zeroed(rb * rows)?;
    let mut px = vec![0u8; uw * bpp];
    let sample_be = if p.predictor == Predictor::Float { true } else { be };
    for row in 0..rows {
        let y = (y0 + row as u32).min(h - 1);
        r.raw_row(x0, y, &mut px[..have * bpp]);
        for x in have..uw {
            px.copy_within((have - 1) * bpp..have * bpp, x * bpp);
        }
        let o = &mut out[row * rb..(row + 1) * rb];
        match p.samples {
            Samples::Eight => o.copy_from_slice(&px),
            Samples::Sixteen => {
                for (d, s) in o.as_chunks_mut::<2>().0.iter_mut().zip(px.as_chunks::<2>().0) {
                    let v = u16::from_ne_bytes(*s);
                    *d = if be { v.to_be_bytes() } else { v.to_le_bytes() };
                }
            }
            Samples::Float => {
                for (d, s) in o.as_chunks_mut::<4>().0.iter_mut().zip(px.as_chunks::<4>().0) {
                    let v = u32::from_ne_bytes(*s);
                    *d = if sample_be { v.to_be_bytes() } else { v.to_le_bytes() };
                }
            }
            Samples::Low(bits) => {
                let mask = (1u32 << bits) - 1;
                let indexed = p.photometric == Photometric::Palette;
                let div = if indexed { 1 } else { 255 / mask };
                let invert = p.photometric == Photometric::WhiteIsZero;
                for (x, &v) in px.iter().enumerate() {
                    let mut s = v as u32 / div;
                    if invert {
                        s = mask - s;
                    }
                    let bit = x * bits as usize;
                    o[bit / 8] |= (s << (8 - bits as usize - bit % 8)) as u8;
                }
            }
        }
        predict(p, o, be);
    }
    Ok(out)
}

/// Applies the predictor to one stored row.
fn predict(p: &Prepared, row: &mut [u8], be: bool) {
    let sp = p.spp;
    match p.predictor {
        Predictor::Horizontal => match p.bits {
            8 => {
                for i in (sp..row.len()).rev() {
                    row[i] = row[i].wrapping_sub(row[i - sp]);
                }
            }
            16 => {
                let get = |s: &[u8], i: usize| {
                    let a = [s[2 * i], s[2 * i + 1]];
                    if be {
                        u16::from_be_bytes(a)
                    } else {
                        u16::from_le_bytes(a)
                    }
                };
                for i in (sp..row.len() / 2).rev() {
                    let v = get(row, i).wrapping_sub(get(row, i - sp));
                    row[2 * i..2 * i + 2].copy_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
                }
            }
            _ => {
                let get = |s: &[u8], i: usize| {
                    let a = [s[4 * i], s[4 * i + 1], s[4 * i + 2], s[4 * i + 3]];
                    if be {
                        u32::from_be_bytes(a)
                    } else {
                        u32::from_le_bytes(a)
                    }
                };
                for i in (sp..row.len() / 4).rev() {
                    let v = get(row, i).wrapping_sub(get(row, i - sp));
                    row[4 * i..4 * i + 4].copy_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
                }
            }
        },
        Predictor::Float => {
            // split the big-endian words into planes of most to least significant byte, then difference the bytes
            // with a stride of one pixel
            let wc = row.len() / 4;
            let tmp = row.to_vec();
            for k in 0..wc {
                for b in 0..4 {
                    row[b * wc + k] = tmp[4 * k + b];
                }
            }
            for i in (sp..row.len()).rev() {
                row[i] = row[i].wrapping_sub(row[i - sp]);
            }
        }
        _ => {}
    }
}

/// PackBits, each row on its own.
pub(crate) fn packbits(data: &[u8], rb: usize, out: &mut Vec<u8>) {
    for row in data.chunks(rb.max(1)) {
        let n = row.len();
        let mut i = 0;
        while i < n {
            let mut run = 1;
            while i + run < n && run < 128 && row[i + run] == row[i] {
                run += 1;
            }
            if run >= 3 {
                out.push((257 - run) as u8);
                out.push(row[i]);
                i += run;
                continue;
            }
            // a literal, up to the next run of three or 128 bytes
            let start = i;
            while i < n && i - start < 128 {
                if i + 2 < n && row[i] == row[i + 1] && row[i] == row[i + 2] {
                    break;
                }
                i += 1;
            }
            out.push((i - start - 1) as u8);
            out.extend_from_slice(&row[start..i]);
        }
    }
}

/// Strip or tile `u`, compressed.
fn unit(p: &Prepared, u: usize, o: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    let raw = unit_raw(p, u, o.big_endian)?;
    let rb = p.row_bytes();
    Ok(match o.compression {
        Compression::PackBits => {
            let mut out = Vec::with_capacity(raw.len() / 2 + raw.len() / 64 + 16);
            packbits(&raw, rb, &mut out);
            out
        }
        Compression::Lzw => {
            let mut out = Vec::with_capacity(raw.len() / 2 + 16);
            super::super::lzw::Encoder::new().encode(&raw, &mut out);
            out
        }
        Compression::Deflate => crate::compress::deflate(&raw, crate::compress::Format::Zlib, o.deflate_level)
            .map_err(|e| ImagingError::invalid(e.message))?,
        Compression::Group4 => ccitt::encode_g4(&raw, p.unit_w, raw.len() / rb.max(1), rb),
        _ => raw,
    })
}

/// Writes the pages; `classic_max` is the largest file written as classic TIFF by [`BigTiff::Auto`].
pub(super) fn encode_pages_with(
    pages: &[(&Raster, &ImageMeta)],
    opts: &EncodeOptions,
    classic_max: u64,
) -> Result<Vec<u8>, ImagingError> {
    check_options(opts)?;
    if pages.is_empty() {
        return Err(ImagingError::invalid("a TIFF file needs at least one page"));
    }
    let runner = Runner::new(opts.threads);
    let mut prepared = Vec::with_capacity(pages.len());
    let mut chunks = Vec::with_capacity(pages.len());
    for (r, _) in pages {
        let mut p = prepare(r, opts)?;
        let n = (r.width().div_ceil(p.unit_w) as u64 * r.height().div_ceil(p.unit_h) as u64) as usize;
        let c =
            if p.jpeg.is_some() { jpeg_units(&mut p, n, &runner)? } else { runner.items(n, |u| unit(&p, u, opts))? };
        chunks.push(c);
        prepared.push(p);
    }
    let build = |o: Order| {
        let dirs: Vec<(Dir, Vec<Dir>)> = prepared
            .iter()
            .zip(pages)
            .zip(&chunks)
            .enumerate()
            .map(|(i, ((p, (_, m)), c))| {
                let counts: Vec<u64> = c.iter().map(|c| c.len() as u64).collect();
                directory(p, m, o, opts.compression, (i, pages.len()), &counts)
            })
            .collect();
        // where everything goes: each page's directory, its sub-directories, then its data
        let mut at = o.header_size();
        let mut places = Vec::with_capacity(dirs.len());
        for ((d, subs), c) in dirs.iter().zip(&chunks) {
            // directories start on a word
            at = at.next_multiple_of(2);
            let dir_at = at;
            at += d.size(o);
            let sub_at: Vec<u64> = subs
                .iter()
                .map(|s| {
                    let a = at;
                    at += s.size(o);
                    a
                })
                .collect();
            let data_at: Vec<u64> = c
                .iter()
                .map(|c| {
                    let a = at;
                    at += c.len() as u64;
                    a
                })
                .collect();
            places.push((dir_at, sub_at, data_at));
        }
        (dirs, places, at)
    };
    let classic = Order { be: opts.big_endian, big: false };
    let big = Order { be: opts.big_endian, big: true };
    let (o, (mut dirs, places, total)) = match opts.big_tiff {
        BigTiff::Always => (big, build(big)),
        BigTiff::Auto | BigTiff::Never => {
            let b = build(classic);
            if b.2 <= classic_max {
                (classic, b)
            } else if opts.big_tiff == BigTiff::Never {
                return Err(ImagingError::limit("the TIFF file would pass 4 GiB, which needs BigTIFF"));
            } else {
                (big, build(big))
            }
        }
    };
    let mut out = Vec::new();
    out.try_reserve_exact(total as usize).map_err(|_| ImagingError::limit("not enough memory for the TIFF file"))?;
    if o.big {
        out.extend_from_slice(if o.be { b"MM\0+" } else { b"II+\0" });
        out.extend_from_slice(&o.u16(8));
        out.extend_from_slice(&o.u16(0));
        out.extend_from_slice(&o.u64(places[0].0));
    } else {
        out.extend_from_slice(if o.be { b"MM\0*" } else { b"II*\0" });
        out.extend_from_slice(&o.u32(places[0].0 as u32));
    }
    for (i, ((d, subs), (dir_at, sub_at, data_at))) in dirs.iter_mut().zip(&places).enumerate() {
        let fill = |dir: &mut Dir| {
            for &(fi, f) in &dir.fills {
                dir.fields[fi].data = match f {
                    Fill::Offsets => data_at.iter().flat_map(|&a| o.off(a)).collect(),
                    Fill::Sub(k) => o.off(sub_at[k]),
                };
            }
        };
        fill(d);
        for s in subs.iter_mut() {
            fill(s);
        }
        let next = places.get(i + 1).map_or(0, |p| p.0);
        if !out.len().is_multiple_of(2) {
            out.push(0);
        }
        d.write(o, *dir_at, next, &mut out);
        for (s, &a) in subs.iter().zip(sub_at) {
            s.write(o, a, 0, &mut out);
        }
        for c in &chunks[i] {
            out.extend_from_slice(c);
        }
    }
    debug_assert_eq!(out.len() as u64, total);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_big_tiff_past_the_classic_limit() {
        let r = Raster::from_bytes(4, 4, PixelFormat::GREY8, &[9; 16]).unwrap();
        let m = ImageMeta::default();
        let o = EncodeOptions { compression: Compression::None, ..EncodeOptions::default() };
        let classic = encode_pages_with(&[(&r, &m)], &o, u32::MAX as u64).unwrap();
        assert_eq!(&classic[..4], b"II*\0");
        // a limit just below the file's size: the same pages as BigTIFF
        let big = encode_pages_with(&[(&r, &m)], &o, classic.len() as u64 - 1).unwrap();
        assert_eq!(&big[..4], b"II+\0");
        assert!(super::super::probe(&big).unwrap().big_tiff);
        let d = super::super::decode(&big, &Default::default()).unwrap();
        assert_eq!(d.raster, r);
        let never = EncodeOptions { big_tiff: BigTiff::Never, ..o };
        let e = encode_pages_with(&[(&r, &m)], &never, classic.len() as u64 - 1).unwrap_err();
        assert_eq!(e.kind, super::super::super::ErrorKind::Limit);
    }

    #[test]
    fn packbits_round_trips() {
        let mut s = 1u32;
        for n in [0usize, 1, 2, 3, 127, 128, 129, 300, 1000] {
            let row: Vec<u8> = (0..n)
                .map(|i| {
                    s = s.wrapping_mul(1103515245).wrapping_add(12345);
                    if (i / 9).is_multiple_of(2) {
                        5
                    } else {
                        (s >> 29) as u8
                    }
                })
                .collect();
            let mut enc = Vec::new();
            packbits(&row, n.max(1), &mut enc);
            let mut dec = vec![0u8; n];
            let (written, err) = super::super::decode::packbits(&enc, &mut dec);
            assert_eq!((written, err), (n, None));
            assert_eq!(dec, row);
        }
    }
}
