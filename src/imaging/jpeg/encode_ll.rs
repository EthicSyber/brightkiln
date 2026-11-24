//! Writing lossless JPEG files (process 14, SOF3): every component at full size in one interleaved scan, each
//! sample predicted from its neighbours as the decoder predicts it, the differences Huffman-coded with a table per
//! component built for the image.

use super::encode::{luma_w, metadata, segment, source, EncodeOptions, Lossless, Restart};
use super::entropy::{category, extra, Counter, Sink, Table, Writer};
use super::JpegColor;
use crate::imaging::{Depth, ImageMeta, ImagingError, Mode, Raster};

/// The samples of a lossless frame, already shifted right by the point transform.
struct Planes {
    w: usize,
    h: usize,
    /// One plane per component, `w * h` samples in rows.
    planes: Vec<Vec<u16>>,
    /// Bits per coded sample (the precision less the point transform).
    bits: u32,
}

/// `v`, out of `max_in`, at `bits` bits, rounded (this gives back exactly the samples the decoder widens).
fn reduce(v: u32, max_in: u32, bits: u32) -> u32 {
    let m = (1u32 << bits) - 1;
    if m == max_in {
        v
    } else {
        ((v as u64 * m as u64 + max_in as u64 / 2) / max_in as u64) as u32
    }
}

/// The colour stored for a raster.
fn color_for(r: &Raster, o: &EncodeOptions) -> JpegColor {
    o.color.unwrap_or(match r.format().mode {
        Mode::Grey | Mode::GreyAlpha => JpegColor::Grey,
        Mode::Cmyk => JpegColor::Cmyk,
        _ => JpegColor::Rgb,
    })
}

/// The raster's samples at `precision` bits, shifted right by `pt`.
fn planes(r: &Raster, color: JpegColor, o: &EncodeOptions, precision: u32, pt: u32) -> Result<Planes, ImagingError> {
    let wide = precision > 8;
    let src = source(r, color, o.alpha, wide)?;
    let (w, h) = (src.width() as usize, src.height() as usize);
    let bpp = src.format().bytes_per_pixel();
    let (bytes, max_in) = if wide { (2, 65535) } else { (1, 255) };
    let chans = bpp / bytes;
    let nc = match color {
        JpegColor::Grey => 1,
        JpegColor::Cmyk => 4,
        _ => 3,
    };
    let maxv = (1u32 << precision) - 1;
    let mut planes = Vec::with_capacity(nc);
    for _ in 0..nc {
        let mut p = Vec::new();
        p.try_reserve_exact(w * h).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        planes.push(p);
    }
    let mut row = vec![0u8; w * bpp];
    for y in 0..h {
        src.raw_row(0, y as u32, &mut row);
        for px in row.chunks_exact(bpp) {
            let c = |i: usize| {
                let b = &px[i * bytes..];
                if wide {
                    u16::from_ne_bytes([b[0], b[1]]) as u32
                } else {
                    b[0] as u32
                }
            };
            let at = |v: u32| (reduce(v, max_in, precision) >> pt) as u16;
            match (color, chans) {
                (JpegColor::Grey, 1) => planes[0].push(at(c(0))),
                (JpegColor::Grey, _) => planes[0].push(at(luma_w(c(0), c(1), c(2)))),
                (JpegColor::Cmyk, _) => {
                    // stored inverted, as files with an Adobe segment hold ink
                    for (i, p) in planes.iter_mut().enumerate() {
                        p.push(((maxv - reduce(c(i), max_in, precision)) >> pt) as u16);
                    }
                }
                _ => {
                    for (i, p) in planes.iter_mut().enumerate() {
                        p.push(at(c(i)));
                    }
                }
            }
        }
    }
    Ok(Planes { w, h, planes, bits: precision - pt })
}

/// Codes every sample of the scan into `s`, with restart markers every `ri` MCUs (one sample of each component),
/// predicting as the decoder does: the first sample of the scan and of each restart interval from half the range,
/// the rest of that interval's first row from the left, the first column from above, the rest by `predictor`.
fn walk<S: Sink>(p: &Planes, predictor: u8, ri: usize, s: &mut S) {
    let (w, n) = (p.w, p.w * p.h);
    let init = 1i32 << (p.bits - 1);
    let mut start = 0usize;
    let mut marker = 0u8;
    for idx in 0..n {
        if ri > 0 && idx > 0 && idx.is_multiple_of(ri) {
            s.restart(marker);
            marker = marker.wrapping_add(1);
            start = idx;
        }
        let (x, y) = (idx % w, idx / w);
        let y0 = start / w;
        for (ci, plane) in p.planes.iter().enumerate() {
            let at = |i: usize| plane[i] as i32;
            let px = if idx == start {
                init
            } else if y == y0 {
                at(idx - 1)
            } else if x == 0 {
                at(idx - w)
            } else {
                let (ra, rb, rc) = (at(idx - 1), at(idx - w), at(idx - w - 1));
                match predictor {
                    1 => ra,
                    2 => rb,
                    3 => rc,
                    4 => ra + rb - rc,
                    5 => ra + ((rb - rc) >> 1),
                    6 => rb + ((ra - rc) >> 1),
                    _ => (ra + rb) >> 1,
                }
            };
            // the difference modulo 2^16, from -32 768 to 32 767; -32 768 is size 16, with no extra bits
            let mut d = (at(idx) - px).rem_euclid(65536);
            if d >= 32768 {
                d -= 65536;
            }
            if d == -32768 {
                s.sym(ci, 16);
            } else {
                let size = category(d.unsigned_abs());
                s.sym(ci, size as u8);
                s.bits(extra(d, size), size);
            }
        }
    }
}

/// Writes a lossless JPEG file (see [`EncodeOptions::lossless`]); the options are already checked.
pub(super) fn encode(r: &Raster, meta: &ImageMeta, o: &EncodeOptions, l: Lossless) -> Result<Vec<u8>, ImagingError> {
    let color = color_for(r, o);
    let precision = match o.precision {
        0 if r.format().depth == Depth::U8 => 8,
        0 => 16,
        p => p as u32,
    };
    let pt = l.point_transform as u32;
    if pt >= precision {
        return Err(ImagingError::invalid(format!(
            "JPEG lossless point transform {pt} is not less than the precision ({precision})"
        )));
    }
    let p = planes(r, color, o, precision, pt)?;
    let nc = p.planes.len();
    let ri = match o.restart {
        Restart::None => 0,
        Restart::Mcus(n) => n as u64,
        Restart::Rows(n) => n as u64 * p.w as u64,
    };
    if ri > 0 && !ri.is_multiple_of(p.w as u64) {
        return Err(ImagingError::invalid(format!(
            "a lossless JPEG file's restart interval must be whole rows of {} samples; {ri} is not",
            p.w
        )));
    }
    if ri > 0xFFFF {
        return Err(ImagingError::invalid(format!(
            "a restart interval of {ri} MCUs is over the 65 535 a JPEG file can say (use fewer rows)"
        )));
    }

    let mut out = vec![0xFF, 0xD8];
    metadata(meta, color, o, &mut out)?;
    let ids: Vec<u8> = match color {
        JpegColor::Rgb => b"RGB".to_vec(),
        _ => (1..=nc as u8).collect(),
    };
    let mut sof = vec![precision as u8];
    sof.extend_from_slice(&(p.h as u16).to_be_bytes());
    sof.extend_from_slice(&(p.w as u16).to_be_bytes());
    sof.push(nc as u8);
    for &id in &ids {
        sof.extend_from_slice(&[id, 0x11, 0]);
    }
    segment(&mut out, 0xC3, &sof);
    // one table per component, built from its differences
    let mut c = Counter::new();
    walk(&p, l.predictor, ri as usize, &mut c);
    let tables: Vec<Table> = c.freq[..nc].iter().map(Table::optimal).collect();
    let mut dht = Vec::new();
    for (i, t) in tables.iter().enumerate() {
        t.dht(0, i as u8, &mut dht);
    }
    segment(&mut out, 0xC4, &dht);
    if ri > 0 {
        segment(&mut out, 0xDD, &(ri as u16).to_be_bytes());
    }
    let mut sos = vec![nc as u8];
    for (i, &id) in ids.iter().enumerate() {
        sos.extend_from_slice(&[id, (i as u8) << 4]);
    }
    sos.extend_from_slice(&[l.predictor, 0, l.point_transform]);
    segment(&mut out, 0xDA, &sos);
    let slots: [Option<&Table>; 4] = std::array::from_fn(|i| tables.get(i));
    let mut wr = Writer::new(&mut out, slots);
    walk(&p, l.predictor, ri as usize, &mut wr);
    wr.flush();
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The decoder's widening of a `p`-bit sample to `to` bits (bit replication).
    fn widen(v: u32, p: u32, to: u32) -> u32 {
        let (mut o, mut have) = (0u32, 0u32);
        while have < to {
            o = (o << p) | v;
            have += p;
        }
        o >> (have - to)
    }

    #[test]
    fn reduce_undoes_the_decoders_widening() {
        for p in 2..=16u32 {
            let to = if p <= 8 { 8 } else { 16 };
            for x in 0..1u32 << p {
                assert_eq!(reduce(widen(x, p, to), (1 << to) - 1, p), x, "{p} bits, {x}");
            }
        }
    }
}
