//! JPEG data in TIFF files (compression 7, "new-style" JPEG): each strip or tile is an abbreviated JPEG stream,
//! with the tables shared through the JPEGTables tag (347) spliced in front, decoded by our JPEG decoder.
//!
//! The tags decide the colours: PhotometricInterpretation YCbCr or RGB for three components (forced in the
//! decoder whatever the stream's JFIF and APP14 segments and component ids say), grey for one, Separated (CMYK
//! ink) for four. Ink stored inverted (Adobe style, 0 = full ink) is turned back when the stream itself has an
//! APP14 segment, as for a standalone JPEG file, so a CMYK page is ink either way. The subsampling is the frame's;
//! a YCbCrSubsampling tag that disagrees gives one warning per page.

use super::super::jpeg::{self, CmykOutput, JpegColor, JpegDecoder, Scale, Upsampling};
use super::super::{ErrorKind, ImagingError};
use super::decode::{Plan, Unit};
use super::ifd::{tag, Bytes, Ifd};
use super::{soft, DecodeOptions, PageInfo, Photometric};
use crate::surface::Rect;

/// How a page's JPEG data is read.
pub(super) struct JpegPlan {
    /// The JPEGTables stream without its EOI marker, and where it is in the file.
    tables: Option<(Vec<u8>, u64)>,
    /// What three-component frames hold (from the tags).
    color: Option<JpegColor>,
    /// Components each frame must have.
    comps: usize,
    /// Grey with 0 as white.
    invert: bool,
    /// YCbCr pages: the YCbCrSubsampling tag's factors (2, 2 when missing) and where they are.
    subsampling: Option<((u8, u8), u64)>,
}

impl JpegPlan {
    pub(super) fn color_warning(&self, at: u64) -> ImagingError {
        let tag = if self.color == Some(JpegColor::Rgb) { "RGB" } else { "YCbCr" };
        ImagingError::format(format!(
            "TIFF JPEG data marks its colours differently from the PhotometricInterpretation tag; taken as {tag}"
        ))
        .at(at)
    }

    pub(super) fn subsampling_warning(&self) -> ImagingError {
        let ((h, v), at) = self.subsampling.unwrap_or(((2, 2), 0));
        ImagingError::format(format!(
            "TIFF JPEG data is subsampled differently from the YCbCrSubsampling tag ({h}, {v}); the JPEG frame's \
             subsampling is used"
        ))
        .at(at)
    }
}

fn tag_at(d: &Ifd, t: u16) -> u64 {
    d.get(t).map_or(d.offset, |e| e.at)
}

/// Checks a JPEG page and reads its tables.
pub(super) fn plan(
    r: &Bytes,
    d: &Ifd,
    p: &PageInfo,
    base: usize,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<JpegPlan, ImagingError> {
    let bits = p.bits_per_sample;
    if bits != 8 {
        return Err(ImagingError::format(format!("TIFF {bits}-bit JPEG data is not supported (only 8-bit)"))
            .at(tag_at(d, tag::BITS)));
    }
    if p.photometric == Photometric::Palette {
        return Err(ImagingError::format("TIFF palette images with JPEG compression are not supported")
            .at(tag_at(d, tag::PHOTOMETRIC)));
    }
    if p.samples_per_pixel as usize != base {
        return Err(ImagingError::format("TIFF JPEG data with extra samples (such as alpha) is not supported")
            .at(tag_at(d, tag::EXTRA_SAMPLES)));
    }
    if p.planar && base > 1 {
        return Err(ImagingError::format("TIFF planar JPEG data (PlanarConfiguration 2) is not supported")
            .at(tag_at(d, tag::PLANAR)));
    }
    let tables = match d.get(tag::JPEG_TABLES) {
        Some(e) => {
            let v = r.value(e)?;
            let at = e.value.map_or(e.at, |(at, _)| at);
            let n = if v.ends_with(&[0xFF, 0xD9]) { v.len() - 2 } else { v.len() };
            Some((v[..n].to_vec(), at))
        }
        None => None,
    };
    let color = match p.photometric {
        Photometric::YCbCr => Some(JpegColor::YCbCr),
        Photometric::Rgb => Some(JpegColor::Rgb),
        _ => None,
    };
    let subsampling = if p.photometric == Photometric::YCbCr {
        Some(match d.get(tag::YCBCR_SUBSAMPLING) {
            Some(e) => {
                let v = r.uints(e)?;
                if v.len() < 2 {
                    soft(
                        opts.strict,
                        warnings,
                        ImagingError::format("TIFF YCbCrSubsampling tag has fewer than 2 values").at(e.at),
                    )?;
                }
                let f = |i: usize| v.get(i).map_or(2, |&x| x.min(255) as u8);
                ((f(0), f(1)), e.at)
            }
            None => ((2, 2), d.offset),
        })
    } else {
        None
    };
    Ok(JpegPlan { tables, color, comps: base, invert: p.photometric == Photometric::WhiteIsZero, subsampling })
}

/// Damage inside one strip or tile: kept as a warning with `allow_partial` (the unit's missing part zero).
fn damage(opts: &DecodeOptions, warnings: &mut Vec<ImagingError>, e: ImagingError) -> Result<(), ImagingError> {
    if opts.allow_partial && e.kind == ErrorKind::Format {
        warnings.push(e);
        return Ok(());
    }
    Err(e)
}

/// Decodes strip or tile `k` (`data`, at byte `at` of the file) to its part of the image (`uw` x `uh`).
pub(super) fn unit(
    plan: &Plan,
    data: &[u8],
    at: u64,
    k: usize,
    (uw, uh): (usize, usize),
    opts: &DecodeOptions,
    mut warnings: Vec<ImagingError>,
) -> Result<Unit, ImagingError> {
    let j = plan.jpeg.as_ref().expect("a JPEG page");
    let what = if plan.tiled { "tile" } else { "strip" };
    let bpp = plan.out.bytes_per_pixel();
    let mut px = super::super::raster::alloc_zeroed(uw * uh * bpp)?;
    let mut out = Unit { px: Vec::new(), warnings: Vec::new(), subsampling_differs: false, color_differs: false };

    // the stream: the tables (without EOI), then the unit's data (without SOI)
    let (tables, tables_at) = match &j.tables {
        Some((t, a)) => (&t[..], *a),
        None => (&[][..], 0),
    };
    let skip = if !tables.is_empty() && data.starts_with(&[0xFF, 0xD8]) { 2 } else { 0 };
    let body = &data[skip..];
    let tlen = tables.len() as u64;
    let place = |off: Option<u64>| match off {
        Some(o) if o < tlen => tables_at + o,
        Some(o) => at + (o - tlen) + skip as u64,
        None => at,
    };
    let wrap = |e: ImagingError| {
        let o = place(e.offset);
        ImagingError::new(e.kind, format!("TIFF {what} {k}: {}", e.message)).at(o)
    };
    let start = |o: &jpeg::DecodeOptions| {
        let mut dec = JpegDecoder::new(o);
        if let Some(c) = j.color {
            dec.force_color(c);
        }
        dec
    };

    // the headers first: the frame's size is checked before anything is allocated
    let probe_opts = jpeg::DecodeOptions { keep_metadata: false, ..jpeg::DecodeOptions::default() };
    let mut pd = start(&probe_opts);
    pd.probe_only();
    let header = pd.feed(tables).and_then(|_| pd.feed(body)).and_then(|_| pd.probed_header());
    let header = match header {
        Ok(h) => h,
        Err(e) => {
            damage(opts, &mut warnings, wrap(e))?;
            out.px = px;
            out.warnings = warnings;
            return Ok(out);
        }
    };
    if header.precision != 8 {
        return Err(ImagingError::format(format!(
            "TIFF {what} {k} holds {}-bit JPEG data; only 8-bit is read",
            header.precision
        ))
        .at(at));
    }
    let n = header.components.len();
    let hmax = header.components.iter().map(|c| c.h as u32).max().unwrap_or(1);
    let vmax = header.components.iter().map(|c| c.v as u32).max().unwrap_or(1);
    let (fw, fh) = (header.width, header.height);
    let cap_w = plan.unit_w.next_multiple_of(8 * hmax);
    let cap_h = plan.unit_h.next_multiple_of(8 * vmax);
    let problem = if n != j.comps {
        Some(format!("TIFF {what} {k} holds JPEG data with {n} components; the page has {}", j.comps))
    } else if fw > cap_w || fh > cap_h {
        Some(format!(
            "TIFF {what} {k}'s JPEG frame ({fw} x {fh}) is larger than the {what} ({} x {})",
            plan.unit_w, plan.unit_h
        ))
    } else {
        None
    };
    if let Some(m) = problem {
        damage(opts, &mut warnings, ImagingError::format(m).at(at))?;
        out.px = px;
        out.warnings = warnings;
        return Ok(out);
    }
    if let (Some(_), 3) = (j.subsampling, n) {
        let c = &header.components;
        let ((th, tv), _) = j.subsampling.unwrap_or(((2, 2), 0));
        let same_chroma = c[1].h == c[2].h && c[1].v == c[2].v;
        let ratio = (c[0].h / c[1].h.max(1), c[0].v / c[1].v.max(1));
        let exact = c[0].h.is_multiple_of(c[1].h.max(1)) && c[0].v.is_multiple_of(c[1].v.max(1));
        out.subsampling_differs = !(same_chroma && exact && ratio == (th, tv));
    }
    if let (Some(forced), 3) = (j.color, n) {
        // what the stream itself says, when it says anything
        let own = match header.color_transform {
            Some(0) => Some(JpegColor::Rgb),
            Some(_) => Some(JpegColor::YCbCr),
            None if header.jfif => Some(JpegColor::YCbCr),
            None => None,
        };
        out.color_differs = own.is_some_and(|c| c != forced);
    }

    // the pixels
    let jopts = jpeg::DecodeOptions {
        limits: opts.limits,
        apply_orientation: false,
        keep_metadata: false,
        strict: opts.strict,
        allow_partial: opts.allow_partial,
        cmyk: CmykOutput::Keep,
        upsampling: Upsampling::Linear,
        max_scans: 1000,
        scale: Scale::Full,
        threads: 1,
    };
    let mut dec = start(&jopts);
    let decoded = dec.feed(tables).and_then(|_| dec.feed(body)).and_then(|_| dec.finish());
    let decoded = match decoded {
        Ok(d) => d,
        Err(e) => {
            damage(opts, &mut warnings, wrap(e))?;
            out.px = px;
            out.warnings = warnings;
            return Ok(out);
        }
    };
    warnings.extend(decoded.warnings.into_iter().map(wrap));
    let (cw, ch) = ((fw as usize).min(uw), (fh as usize).min(uh));
    let rect = Rect { x: 0, y: 0, w: cw as i32, h: ch as i32 };
    decoded.raster.read_rect(rect, plan.out, &mut px, uw * bpp)?;
    if j.invert {
        for row in px.chunks_mut(uw * bpp).take(ch) {
            for v in &mut row[..cw] {
                *v = 255 - *v;
            }
        }
    }
    if cw < uw {
        damage(
            opts,
            &mut warnings,
            ImagingError::format(format!("TIFF {what} {k}'s JPEG frame is only {fw} pixels wide, not {uw}")).at(at),
        )?;
    }
    if ch < uh {
        damage(
            opts,
            &mut warnings,
            ImagingError::format(format!("TIFF {what} {k} holds only {ch} of its {uh} rows")).at(at),
        )?;
    }
    out.px = px;
    out.warnings = warnings;
    Ok(out)
}
