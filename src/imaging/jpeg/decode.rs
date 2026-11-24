//! The streaming JPEG decoder: markers and segments, metadata, scans decoded one MCU at a time (an MCU that runs
//! out of input is rolled back and decoded again once more has arrived, so pieces of any size give the same
//! result), damage handling and the final output.

use super::arith::{self, ArithReader, ArithState, Stats};
use super::bits::{BitState, Reader};
use super::huffman::{standard_table, HuffTable};
use super::meta::{exif_density, exif_ok, text};
use super::render::{render, CompData, Job};
use super::{Coding, Component, DecodeOptions, Decoded, JpegColor, JpegHeader, Process};
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::Runner;
use crate::imaging::{
    Density, DensityUnit, IccProfile, ImageMeta, ImagingError, Orientation, Raster, RawSegment, TextEntry,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Natural (row-major) index of each zigzag position.
pub(crate) const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

/// The XMP packet's identifier in an APP1 segment.
const XMP_ID: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The text key XMP is kept under.
const XMP_KEY: &str = "XML:com.adobe.xmp";

/// Input bytes held before an MCU is tried without a marker or the end in sight (more than the largest MCU).
const READY: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Sig,
    Marker,
    Segment(u8),
    Scan,
    End,
}

/// One frame component with its coefficients.
#[derive(Debug)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: u8,
    /// The quantization table, latched at the component's first scan.
    q: Option<[u16; 64]>,
    bw: usize,
    bh: usize,
    cw: usize,
    ch: usize,
    coef: Vec<i16>,
    scanned: bool,
    /// Progressive files: the successive-approximation bit each coefficient has reached (NOT_CODED before its
    /// first scan).
    al: [u8; 64],
    /// Lossless files: the samples (`bw` by `bh`, already shifted left by the point transform), mid grey until
    /// decoded.
    samples: Vec<u16>,
    /// Lossless files: the point transform of the component's scan.
    pt: u8,
}

/// A coefficient no scan has coded yet.
const NOT_CODED: u8 = 255;

#[derive(Debug)]
struct Frame {
    comps: Vec<Comp>,
    hmax: usize,
    vmax: usize,
    mcux: usize,
    progressive: bool,
    lossless: bool,
    precision: u8,
    /// Arithmetic coding (SOF9 and later) rather than Huffman coding.
    arith: bool,
    /// The frame's height is zero and waits on a DNL marker after the first scan.
    wait: Option<Wait>,
}

/// While the height is not known: the first scan's components and the rows it has grown so far.
#[derive(Debug, Default)]
struct Wait {
    /// The first scan's components; with only one, its rows are that component's rows of blocks (or samples).
    first: Vec<usize>,
    single: bool,
    rows: usize,
}

impl Frame {
    /// Samples per block side: 1 for lossless files, else 8.
    fn unit(&self) -> usize {
        if self.lossless {
            1
        } else {
            8
        }
    }

    /// How many of the first scan's rows `unit * vmax` image rows hold: the component's vertical sampling factor
    /// for a one-component scan, else 1 (an MCU row).
    fn row_v(&self, w: &Wait) -> usize {
        if w.single {
            self.comps[w.first[0]].v
        } else {
            1
        }
    }

    /// How many of the first scan's rows an image of `hgt` rows needs.
    fn rows_for(&self, w: &Wait, hgt: usize) -> usize {
        let u = self.unit();
        if w.single {
            (hgt * self.row_v(w)).div_ceil(self.vmax).div_ceil(u)
        } else {
            hgt.div_ceil(u * self.vmax)
        }
    }

    /// The smallest and largest heights that need exactly `rows` of the first scan's rows.
    fn heights(&self, w: &Wait, rows: usize) -> (usize, usize) {
        let span = self.unit() * self.vmax;
        let v = self.row_v(w);
        let min = if rows == 0 { 0 } else { (rows - 1) * span / v + 1 };
        (min, rows * span / v)
    }

    /// The value of a sample nothing has written: mid grey.
    fn mid(&self) -> u16 {
        1u16 << (self.precision - 1)
    }
}

/// Sets how many rows of blocks (samples for lossless files) a component holds, keeping the rows it has; new rows
/// are zero coefficients or mid grey samples.
fn resize_rows(c: &mut Comp, bh: usize, lossless: bool, mid: u16) -> Result<(), ()> {
    if lossless {
        let n = c.bw * bh;
        c.samples.try_reserve(n.saturating_sub(c.samples.len())).map_err(|_| ())?;
        c.samples.resize(n, mid);
    } else {
        let n = c.bw * bh * 64;
        c.coef.try_reserve(n.saturating_sub(c.coef.len())).map_err(|_| ())?;
        c.coef.resize(n, 0);
    }
    c.bh = bh;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Mcu,
    Rst,
    Resync,
    Done,
}

#[derive(Debug)]
struct Scan {
    /// Frame component index and its DC and AC tables (only those the scan uses).
    comps: Vec<(usize, Option<HuffTable>, Option<HuffTable>)>,
    /// A progressive scan's Ss, Se, Ah and Al.
    prog: Option<(u8, u8, u8, u8)>,
    /// Blocks left in the current end-of-band run.
    eobrun: u32,
    /// A lossless scan's predictor and point transform.
    lossless: Option<(u8, u8)>,
    /// The MCU that began the current restart interval.
    start: u64,
    /// Lossless: out-of-range samples were already reported in this scan.
    clamped: bool,
    /// Blocks per row of a one-component scan.
    blocks_x: usize,
    /// MCUs per row (for growing rows while the height waits on a DNL marker).
    per_row: u64,
    total: u64,
    next: u64,
    /// MCUs per restart interval (0: none).
    ri: u64,
    /// The current restart interval.
    interval: u64,
    bits: BitState,
    preds: [i32; 4],
    phase: Phase,
    /// A marker known to lie ahead, and how far the search for one got.
    mark: Option<usize>,
    scanned_to: usize,
    /// Where the search for a restart marker resumes.
    search: usize,
    /// Arithmetic-coded scans: the decoder, its statistics and conditioning.
    ar: Option<Box<ArScan>>,
    /// An arithmetic-coded first scan waiting on its height: where the look for the marker after its data resumes,
    /// and where its data stops when that marker is not a DNL marker.
    look: usize,
    stop: Option<usize>,
}

/// What lies after an arithmetic-coded first scan whose height waits on a DNL marker.
enum Ahead {
    /// A DNL marker: the scan's MCU count (0 when the segment is malformed; the segment itself reports that).
    Total(u64),
    /// Another marker, or the end of the file: where the data stops.
    Stop(usize),
}

/// An arithmetic-coded scan's decoder state.
#[derive(Debug)]
struct ArScan {
    st: ArithState,
    stats: Stats,
    /// Per scan component: its DC difference class (the conditioning context for the next difference).
    dctx: [u8; 4],
    /// Per scan component: its DC and AC conditioning table numbers.
    tno: [(u8, u8); 4],
    /// The conditioning in force when the scan began: DC bounds (L, U) and AC Kx per table.
    cond: [(u8, u8); 4],
    kx: [u8; 4],
    /// Lossless scans, per scan component: the class of each sample's difference (see [`arith::class`]), by sample
    /// index; read only for neighbours in the current restart interval.
    cls: [Vec<u8>; 4],
}

/// Bytes an arithmetic coder may leave unread before the marker that ends its data (the end of its final flush):
/// not counted as junk.
const ARITH_TAIL: u64 = 4;

/// A JPEG decoder fed in pieces.
///
/// ```
/// use brightkiln::imaging::jpeg::{self, JpegDecoder};
/// # fn tiny(w: u16, h: u16) -> Vec<u8> {
/// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
/// #     f.extend([1u8; 64]);
/// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
/// #     for class in [0x00u8, 0x10] {
/// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
/// #         f.extend([0u8; 16]);
/// #     }
/// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
/// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
/// #     let mut data = vec![0u8; bits.div_ceil(8)];
/// #     if bits % 8 != 0 {
/// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
/// #     }
/// #     f.extend(data);
/// #     f.extend([0xFF, 0xD9]);
/// #     f
/// # }
/// let file = tiny(40, 30);
/// let mut d = JpegDecoder::new(&jpeg::DecodeOptions::default());
/// for piece in file.chunks(7) {
///     d.feed(piece).unwrap();
/// }
/// assert_eq!(d.header().unwrap().width, 40);
/// assert!(d.is_done());
/// let whole = jpeg::decode(&file, &jpeg::DecodeOptions::default()).unwrap();
/// assert_eq!(d.finish().unwrap().raster, whole.raster);
/// ```
#[derive(Debug)]
pub struct JpegDecoder {
    opts: DecodeOptions,
    buf: Vec<u8>,
    /// File offset of `buf[0]`.
    base: u64,
    /// Bytes fed so far.
    total: u64,
    pos: usize,
    state: State,
    failed: Option<ImagingError>,
    warnings: Vec<ImagingError>,
    qt: [Option<[u16; 64]>; 4],
    dc: [Option<HuffTable>; 4],
    ac: [Option<HuffTable>; 4],
    any_dht: bool,
    std_warned: bool,
    restart: u16,
    /// Arithmetic conditioning per table: DC bounds (L, U) and AC Kx (set by DAC segments).
    cond: [(u8, u8); 4],
    kx: [u8; 4],
    frame: Option<Frame>,
    header: Option<JpegHeader>,
    scan: Option<Scan>,
    scans: u32,
    done: u32,
    junk: u64,
    junk_at: u64,
    seg_at: u64,
    meta: ImageMeta,
    exif: Option<Vec<u8>>,
    icc: Vec<(u8, u8, Vec<u8>)>,
    icc_bad: bool,
    icc_at: u64,
    used: u64,
    jfif: bool,
    transform: Option<u8>,
    /// What three components hold, whatever the file says (set by TIFF, whose tags decide it).
    forced: Option<JpegColor>,
    trailing: u64,
    eoi_end: u64,
    truncated: bool,
    probe: bool,
    cancel: Option<Arc<AtomicBool>>,
}

fn be16(b: &[u8], i: usize) -> usize {
    (b[i] as usize) << 8 | b[i + 1] as usize
}

/// A table a scan has (sos fetched every table the scan's kind uses).
fn table(t: &Option<HuffTable>) -> &HuffTable {
    t.as_ref().expect("the scan has this table")
}

fn clamp16(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// Decodes one block of a sequential Huffman scan.
fn seq_block(
    r: &mut Reader,
    dc: &HuffTable,
    ac: &HuffTable,
    pred: &mut i32,
    blk: &mut [i16; 64],
) -> Result<(), &'static str> {
    *blk = [0; 64];
    let t = r.huff(dc)? as u32;
    if t > 16 {
        return Err("bad DC difference size in the scan data");
    }
    let diff = r.receive(t);
    *pred = pred.wrapping_add(diff);
    blk[0] = clamp16(*pred);
    let mut k = 1usize;
    while k < 64 {
        let rs = r.huff(ac)?;
        let (run, s) = ((rs >> 4) as usize, (rs & 15) as u32);
        if s == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += run;
        if k > 63 {
            return Err("a coefficient lies past the end of its block");
        }
        blk[ZIGZAG[k] as usize] = clamp16(r.receive(s));
        k += 1;
    }
    if k > 64 {
        return Err("a run of zeros goes past the end of its block");
    }
    Ok(())
}

/// Decodes one block of a progressive DC first scan.
fn dc_first(r: &mut Reader, dc: &HuffTable, pred: &mut i32, blk: &mut [i16; 64], al: u8) -> Result<(), &'static str> {
    let t = r.huff(dc)? as u32;
    if t > 16 {
        return Err("bad DC difference size in the scan data");
    }
    let diff = r.receive(t);
    *pred = pred.wrapping_add(diff);
    blk[0] = clamp16_wide((*pred as i64) << al);
    Ok(())
}

/// Decodes one block of a progressive DC refinement scan: one bit.
fn dc_refine(r: &mut Reader, blk: &mut [i16; 64], al: u8) {
    if r.bits(1) == 1 {
        blk[0] = clamp16(blk[0] as i32 | 1 << al);
    }
}

fn clamp16_wide(v: i64) -> i16 {
    v.clamp(i16::MIN as i64, i16::MAX as i64) as i16
}

/// Decodes one block of a progressive AC first scan (band `ss..=se`, point transform `al`).
fn ac_first(
    r: &mut Reader,
    ac: &HuffTable,
    blk: &mut [i16; 64],
    (ss, se, al): (u8, u8, u8),
    eobrun: &mut u32,
) -> Result<(), &'static str> {
    if *eobrun > 0 {
        *eobrun -= 1;
        return Ok(());
    }
    let (mut k, se) = (ss as usize, se as usize);
    while k <= se {
        let rs = r.huff(ac)?;
        let (run, s) = ((rs >> 4) as u32, (rs & 15) as u32);
        if s == 0 {
            if run < 15 {
                *eobrun = (1 << run) + r.bits(run) - 1;
                return Ok(());
            }
            k += 16;
            continue;
        }
        k += run as usize;
        if k > se {
            return Err("a coefficient lies past the end of its band");
        }
        blk[ZIGZAG[k] as usize] = clamp16_wide((r.receive(s) as i64) << al);
        k += 1;
    }
    if k > se + 1 {
        return Err("a run of zeros goes past the end of its band");
    }
    Ok(())
}

/// Reads a correction bit for a coefficient that is already nonzero.
fn correct(r: &mut Reader, c: &mut i16, p1: i32) {
    if r.bits(1) == 1 && (*c as i32 & p1) == 0 {
        let v = *c as i32;
        *c = clamp16(if v >= 0 { v + p1 } else { v - p1 });
    }
}

/// Decodes one block of an arithmetic-coded progressive AC refinement scan (band `ss..=se`, bit `al`): past the
/// last coefficient already non-zero an end-of-block decision comes first; a coefficient already non-zero gets a
/// correction bit, a zero one says whether it becomes non-zero (then its sign).
fn ar_ac_refine(
    rd: &mut ArithReader,
    base: usize,
    blk: &mut [i16; 64],
    (ss, se, al): (u8, u8, u8),
) -> Result<(), &'static str> {
    let p1 = 1i32 << al;
    let (mut k, se) = (ss as usize, se as usize);
    let kex = (1..=se).rev().find(|&k| blk[ZIGZAG[k] as usize] != 0).unwrap_or(0);
    while k <= se {
        let mut st = base + 3 * (k - 1);
        if k > kex && rd.decide(st) == 1 {
            break;
        }
        loop {
            let z = ZIGZAG[k] as usize;
            if blk[z] != 0 {
                if rd.decide(st + 2) == 1 && (blk[z] as i32 & p1) == 0 {
                    let v = blk[z] as i32;
                    blk[z] = clamp16(if v >= 0 { v + p1 } else { v - p1 });
                }
                break;
            }
            if rd.decide(st + 1) == 1 {
                blk[z] = (if rd.fixed() == 1 { -p1 } else { p1 }) as i16;
                break;
            }
            st += 3;
            k += 1;
            if k > se {
                return Err("an arithmetic-coded zero run goes past the end of its band");
            }
        }
        k += 1;
    }
    Ok(())
}

/// Decodes one block of a progressive AC refinement scan (band `ss..=se`, bit `al`).
fn ac_refine(
    r: &mut Reader,
    ac: &HuffTable,
    blk: &mut [i16; 64],
    (ss, se, al): (u8, u8, u8),
    eobrun: &mut u32,
) -> Result<(), &'static str> {
    let p1 = 1i32 << al;
    let (mut k, se) = (ss as usize, se as usize);
    if *eobrun == 0 {
        while k <= se {
            let rs = r.huff(ac)?;
            let (mut run, s) = ((rs >> 4) as u32, (rs & 15) as u32);
            let mut val = 0i32;
            if s != 0 {
                if s != 1 {
                    return Err("bad coefficient size in a refinement scan");
                }
                val = if r.bits(1) == 1 { p1 } else { -p1 };
            } else if run != 15 {
                *eobrun = (1 << run) + r.bits(run);
                break;
            }
            let mut stopped = false;
            while k <= se {
                let z = ZIGZAG[k] as usize;
                if blk[z] != 0 {
                    correct(r, &mut blk[z], p1);
                } else {
                    if run == 0 {
                        stopped = true;
                        break;
                    }
                    run -= 1;
                }
                k += 1;
            }
            if !stopped {
                return Err("a run of zeros goes past the end of its band");
            }
            if val != 0 {
                blk[ZIGZAG[k] as usize] = val as i16;
            }
            k += 1;
        }
    }
    if *eobrun > 0 {
        while k <= se {
            let z = ZIGZAG[k] as usize;
            if blk[z] != 0 {
                correct(r, &mut blk[z], p1);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Ok(())
}

/// Finds the next marker at or after `i`: (bytes skipped that were not fill bytes, position, code), or `None`
/// when more input is needed. Stuffed 0xFF 0x00 pairs are skipped as data.
/// One sample of a lossless MCU: (frame component, x, y, index in its samples).
type LlPos = (usize, usize, usize, usize);

/// The samples of lossless MCU `mcu` of the scan, in coding order; returns how many there are.
fn ll_positions(frame: &Frame, sc: &Scan, mcu: u64, out: &mut [LlPos; 10]) -> usize {
    if sc.comps.len() == 1 {
        let ci = sc.comps[0].0;
        let c = &frame.comps[ci];
        let (x, y) = ((mcu % c.cw as u64) as usize, (mcu / c.cw as u64) as usize);
        out[0] = (ci, x, y, y * c.bw + x);
        return 1;
    }
    let (mx, my) = ((mcu % frame.mcux as u64) as usize, (mcu / frame.mcux as u64) as usize);
    let mut n = 0;
    for &(ci, _, _) in &sc.comps {
        let c = &frame.comps[ci];
        for v in 0..c.v {
            for h in 0..c.h {
                let (x, y) = (mx * c.h + h, my * c.v + v);
                out[n] = (ci, x, y, y * c.bw + x);
                n += 1;
            }
        }
    }
    n
}

/// Decodes the samples of one lossless MCU straight into the frame, each difference from `diff(scan component,
/// position)`; also says whether any sample was out of range (and clamped).
///
/// The first sample of a restart interval is predicted as half the range, the rest of that line from the left and
/// the first column from above; everything else uses the scan's predictor. Differences are modulo 2^16.
fn ll_mcu(
    frame: &mut Frame,
    sc: &Scan,
    pos: &[LlPos],
    (pred, pt): (u8, u8),
    mut diff: impl FnMut(usize, LlPos) -> Result<i32, String>,
) -> (Result<(), String>, bool) {
    let mut first = [(0, 0, 0, 0); 10];
    let nf = ll_positions(frame, sc, sc.start, &mut first);
    let p = frame.precision;
    let (init, maxx) = (1i32 << (p - pt - 1), (1i32 << (p - pt)) - 1);
    let mut clamped = false;
    for &(ci, x, y, idx) in pos {
        let si = sc.comps.iter().position(|c| c.0 == ci).expect("the MCU's components are the scan's");
        let (_, x0, y0, _) = *first[..nf].iter().find(|e| e.0 == ci).expect("every component starts the interval");
        let c = &frame.comps[ci];
        let bw = c.bw;
        let at = |i: usize| (c.samples[i] >> pt) as i32;
        let px = if (x, y) == (x0, y0) {
            init
        } else if y == y0 {
            at(idx - 1)
        } else if x == 0 {
            at(idx - bw)
        } else {
            let (ra, rb, rc) = (at(idx - 1), at(idx - bw), at(idx - bw - 1));
            match pred {
                1 => ra,
                2 => rb,
                3 => rc,
                4 => ra + rb - rc,
                5 => ra + ((rb - rc) >> 1),
                6 => rb + ((ra - rc) >> 1),
                _ => (ra + rb) >> 1,
            }
        };
        let d = match diff(si, (ci, x, y, idx)) {
            Ok(d) => d,
            Err(m) => return (Err(m), clamped),
        };
        let c = &mut frame.comps[ci];
        let mut v = (px + d).rem_euclid(65536);
        if v > maxx {
            v = maxx;
            clamped = true;
        }
        c.samples[idx] = (v << pt) as u16;
    }
    (Ok(()), clamped)
}

/// Why a reader used made-up bits.
fn overrun_message(r: &Reader) -> &'static str {
    if r.s.eof {
        "the file ends inside the scan data"
    } else {
        "the scan data ends early"
    }
}

fn find_marker(buf: &[u8], mut i: usize) -> Option<(u64, usize, u8)> {
    let mut junk = 0u64;
    loop {
        let &b = buf.get(i)?;
        if b != 0xFF {
            junk += 1;
            i += 1;
            continue;
        }
        let &c = buf.get(i + 1)?;
        match c {
            0xFF => i += 1,
            0x00 => {
                junk += 2;
                i += 2;
            }
            _ => return Some((junk, i, c)),
        }
    }
}

impl JpegDecoder {
    /// A decoder with these options.
    pub fn new(opts: &DecodeOptions) -> JpegDecoder {
        JpegDecoder {
            opts: *opts,
            buf: Vec::new(),
            base: 0,
            total: 0,
            pos: 0,
            state: State::Sig,
            failed: None,
            warnings: Vec::new(),
            qt: [None; 4],
            dc: [None, None, None, None],
            ac: [None, None, None, None],
            any_dht: false,
            std_warned: false,
            restart: 0,
            cond: [(0, 1); 4],
            kx: [5; 4],
            frame: None,
            header: None,
            scan: None,
            scans: 0,
            done: 0,
            junk: 0,
            junk_at: 0,
            seg_at: 0,
            meta: ImageMeta::default(),
            exif: None,
            icc: Vec::new(),
            icc_bad: false,
            icc_at: 0,
            used: 0,
            jfif: false,
            transform: None,
            forced: None,
            trailing: 0,
            eoi_end: 0,
            truncated: false,
            probe: false,
            cancel: None,
        }
    }

    pub(crate) fn probe_only(&mut self) {
        self.probe = true;
    }

    /// Takes three-component frames as `c` (RGB or YCbCr) whatever their JFIF and APP14 segments and component
    /// ids say: for JPEG data inside TIFF files, whose PhotometricInterpretation decides. Must be set before the
    /// frame header is fed.
    pub(crate) fn force_color(&mut self, c: JpegColor) {
        self.forced = Some(c);
    }

    pub(crate) fn probed_header(&self) -> Result<JpegHeader, ImagingError> {
        match &self.header {
            Some(h) => Ok(h.clone()),
            None if self.state == State::Sig => Err(ImagingError::format("not a JPEG file").at(0)),
            None => Err(ImagingError::format("the file ends before the frame header").at(self.end())),
        }
    }

    /// The headers, once the frame header has been read.
    pub fn header(&self) -> Option<&JpegHeader> {
        self.header.as_ref()
    }

    /// Whether the end-of-image marker has been read.
    pub fn is_done(&self) -> bool {
        self.state == State::End
    }

    /// Feeds the next piece of the file. Errors are sticky: once one is returned, every later call returns it.
    pub fn feed(&mut self, data: &[u8]) -> Result<(), ImagingError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.is_cancelled() {
            let e = ImagingError::cancelled();
            self.failed = Some(e.clone());
            return Err(e);
        }
        self.total += data.len() as u64;
        if self.state == State::End {
            self.trailing += data.len() as u64;
            return Ok(());
        }
        self.buf.extend_from_slice(data);
        let r = self.run(false);
        if let Err(e) = &r {
            self.failed = Some(e.clone());
        }
        self.compact();
        r
    }

    /// Lets `flag` stop the work: once it is set, the next [`feed`](Self::feed) fails (and so does every call
    /// after it), and rendering in [`finish`](Self::finish) or [`snapshot`](Self::snapshot) stops between its
    /// bands and tiles; each fails with [`ErrorKind::Cancelled`](crate::imaging::ErrorKind::Cancelled). Setting the
    /// flag from another thread is how a viewer abandons a large file.
    ///
    /// ```
    /// use brightkiln::imaging::{jpeg, ErrorKind};
    /// use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    /// let stop = Arc::new(AtomicBool::new(false));
    /// let mut d = jpeg::JpegDecoder::new(&jpeg::DecodeOptions::default()).with_cancel(stop.clone());
    /// d.feed(&[0xFF, 0xD8]).unwrap();
    /// stop.store(true, Ordering::Relaxed);
    /// assert_eq!(d.feed(&[0xFF]).unwrap_err().kind, ErrorKind::Cancelled);
    /// assert_eq!(d.finish().unwrap_err().kind, ErrorKind::Cancelled);
    /// ```
    pub fn with_cancel(mut self, flag: Arc<AtomicBool>) -> JpegDecoder {
        self.cancel = Some(flag);
        self
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// The runner rendering uses: [`DecodeOptions::threads`] threads, with the cancel flag.
    fn runner(&self) -> Runner {
        let r = Runner::new(self.opts.threads);
        match &self.cancel {
            Some(c) => r.with_cancel(c.clone()),
            None => r,
        }
    }

    fn end(&self) -> u64 {
        self.total
    }

    fn off(&self, i: usize) -> u64 {
        self.base + i as u64
    }

    fn compact(&mut self) {
        let keep = match (&self.state, &self.scan) {
            (State::Scan, Some(sc)) => match sc.phase {
                Phase::Rst | Phase::Resync => sc.search.min(sc.bits.pos).saturating_sub(16),
                _ => sc.bits.pos.saturating_sub(16),
            },
            _ => self.pos,
        };
        if keep == 0 {
            return;
        }
        self.buf.drain(..keep);
        self.base += keep as u64;
        self.pos = self.pos.saturating_sub(keep);
        if let Some(sc) = &mut self.scan {
            sc.bits.pos -= keep;
            sc.search = sc.search.saturating_sub(keep);
            sc.scanned_to = sc.scanned_to.saturating_sub(keep);
            sc.mark = sc.mark.map(|m| m - keep);
            if let Some(ar) = sc.ar.as_mut() {
                ar.st.pos = ar.st.pos.saturating_sub(keep);
            }
            sc.look = sc.look.saturating_sub(keep);
            sc.stop = sc.stop.map(|p| p.saturating_sub(keep));
        }
    }

    /// A problem outside the image: a warning, or an error when strict.
    fn soft(&mut self, msg: impl Into<String>, at: u64) -> Result<(), ImagingError> {
        let e = ImagingError::format(msg).at(at);
        if self.opts.strict {
            return Err(e);
        }
        self.warnings.push(e);
        Ok(())
    }

    fn run(&mut self, end: bool) -> Result<(), ImagingError> {
        loop {
            if self.probe && self.scans > 0 {
                return Ok(());
            }
            match self.state {
                State::Sig => {
                    let avail = &self.buf[self.pos..];
                    if avail.first().is_some_and(|&b| b != 0xFF) || avail.get(1).is_some_and(|&b| b != 0xD8) {
                        return Err(ImagingError::format("not a JPEG file").at(0));
                    }
                    if avail.len() < 2 {
                        return Ok(());
                    }
                    self.pos += 2;
                    self.state = State::Marker;
                }
                State::Marker => {
                    let Some((junk, at, code)) = find_marker(&self.buf, self.pos) else {
                        // remember the junk so far: at the end it is reported once
                        let mut i = self.pos;
                        while i < self.buf.len() && self.buf[i] != 0xFF {
                            if self.junk == 0 {
                                self.junk_at = self.off(i);
                            }
                            self.junk += 1;
                            i += 1;
                        }
                        self.pos = i;
                        return Ok(());
                    };
                    if junk > 0 && self.junk == 0 {
                        self.junk_at = self.off(self.pos);
                    }
                    let junk = self.junk + junk;
                    self.junk = 0;
                    self.pos = at + 2;
                    if junk > 0 {
                        let ja = self.junk_at;
                        self.soft(format!("{junk} junk bytes before marker 0xFF{code:02X}"), ja)?;
                    }
                    self.on_marker(code, self.off(at))?;
                }
                State::Segment(code) => {
                    let avail = self.buf.len() - self.pos;
                    if avail < 2 {
                        return Ok(());
                    }
                    let len = be16(&self.buf, self.pos);
                    if len < 2 {
                        return Err(ImagingError::format(format!("marker segment 0xFF{code:02X} has a bad length"))
                            .at(self.off(self.pos)));
                    }
                    if avail < len {
                        return Ok(());
                    }
                    let body = self.buf[self.pos + 2..self.pos + len].to_vec();
                    self.pos += len;
                    self.state = State::Marker;
                    let at = self.seg_at;
                    self.segment(code, &body, at)?;
                }
                State::Scan => {
                    if !self.scan_step(end)? {
                        return Ok(());
                    }
                }
                State::End => {
                    self.trailing += (self.buf.len() - self.pos) as u64;
                    self.pos = self.buf.len();
                    return Ok(());
                }
            }
        }
    }

    fn on_marker(&mut self, code: u8, at: u64) -> Result<(), ImagingError> {
        if code != 0xDC && self.scans > 0 && self.waiting() {
            self.no_dnl(at)?;
        }
        match code {
            0xD9 => {
                self.state = State::End;
                self.eoi_end = at + 2;
            }
            0xD8 => self.soft("a second start-of-image marker", at)?,
            0xD0..=0xD7 => self.soft(format!("unexpected restart marker RST{}", code - 0xD0), at)?,
            0x01 => {}
            _ => {
                self.seg_at = at;
                self.state = State::Segment(code);
            }
        }
        Ok(())
    }

    fn budget(&mut self, n: usize, at: u64) -> Result<(), ImagingError> {
        self.used += n as u64;
        if self.used > self.opts.limits.max_metadata {
            return Err(ImagingError::limit("metadata is larger than the limits allow").at(at));
        }
        Ok(())
    }

    fn segment(&mut self, code: u8, body: &[u8], at: u64) -> Result<(), ImagingError> {
        let fail = |m: &str| Err(ImagingError::format(m).at(at));
        match code {
            0xC0..=0xC3 | 0xC9..=0xCB => self.frame(code, body, at),
            0xCC => self.dac(body, at),
            0xC5..=0xC7 | 0xCD..=0xCF | 0xDE | 0xDF => fail("hierarchical JPEG is not supported"),
            0xF7 => fail("JPEG-LS files are not supported"),
            0xC4 => self.dht(body, at),
            0xDB => self.dqt(body, at),
            0xDD => {
                if body.len() != 2 {
                    return fail("bad restart interval segment");
                }
                self.restart = be16(body, 0) as u16;
                Ok(())
            }
            0xDA => self.sos(body, at),
            0xDC => self.dnl(body, at),
            0xE0..=0xEF => self.app(code, body, at),
            0xFE => {
                if self.opts.keep_metadata {
                    self.budget(body.len(), at)?;
                    self.meta.text.push(TextEntry::new("Comment", text(body)));
                }
                Ok(())
            }
            0xC8 | 0xF0..=0xFD => Ok(()),
            _ => self.soft(format!("unknown marker 0xFF{code:02X}"), at),
        }
    }

    fn color(&self) -> JpegColor {
        let f = match &self.frame {
            Some(f) => f,
            None => return JpegColor::Grey,
        };
        if let (3, Some(c)) = (f.comps.len(), self.forced) {
            return c;
        }
        match f.comps.len() {
            1 => JpegColor::Grey,
            3 => match self.transform {
                Some(0) => JpegColor::Rgb,
                Some(_) => JpegColor::YCbCr,
                None if self.jfif => JpegColor::YCbCr,
                None if f.comps.iter().map(|c| c.id).eq(*b"RGB") => JpegColor::Rgb,
                None => JpegColor::YCbCr,
            },
            _ => match self.transform {
                Some(2) => JpegColor::Ycck,
                _ => JpegColor::Cmyk,
            },
        }
    }

    fn update_color(&mut self) {
        let c = self.color();
        let (t, j) = (self.transform, self.jfif);
        if let Some(h) = &mut self.header {
            if self.scans == 0 {
                h.color = c;
                h.color_transform = t;
                h.jfif = j;
            }
        }
    }

    fn frame(&mut self, code: u8, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let fail = |m: String| Err(ImagingError::format(m).at(at));
        if self.frame.is_some() {
            return fail("a second frame header".into());
        }
        if b.len() < 6 {
            return fail("the frame header is too short".into());
        }
        let (p, hgt, wid, nf) = (b[0], be16(b, 1), be16(b, 3), b[5] as usize);
        if b.len() != 6 + 3 * nf {
            return fail("the frame header's length does not match its component count".into());
        }
        let arith = code >= 0xC9;
        let lossless = code == 0xC3 || code == 0xCB;
        let progressive = code == 0xC2 || code == 0xCA;
        if lossless {
            if !(2..=16).contains(&p) {
                return fail(format!("{p}-bit precision is not supported for lossless JPEG (2 to 16 bits)"));
            }
        } else if p != 8 && p != 12 {
            return fail(format!("{p}-bit precision is not supported (8 or 12 bits)"));
        }
        if code == 0xC0 && p != 8 {
            return fail("a baseline JPEG must have 8-bit precision".into());
        }
        if nf == 0 {
            return fail("the frame has no components".into());
        }
        if nf == 2 || nf > 4 {
            return fail(format!("{nf} components are not supported (1, 3 or 4)"));
        }
        let mut comps = Vec::new();
        for i in 0..nf {
            let (id, hv, tq) = (b[6 + 3 * i], b[7 + 3 * i], b[8 + 3 * i]);
            let (h, v) = ((hv >> 4) as usize, (hv & 15) as usize);
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                return fail("sampling factors must be 1 to 4".into());
            }
            if tq > 3 {
                return fail(format!("quantization table number {tq} is past 3"));
            }
            if comps.iter().any(|c: &Comp| c.id == id) {
                return fail(format!("component id {id} appears twice"));
            }
            comps.push(Comp {
                id,
                h,
                v,
                tq,
                q: None,
                bw: 0,
                bh: 0,
                cw: 0,
                ch: 0,
                coef: Vec::new(),
                scanned: false,
                al: [NOT_CODED; 64],
                samples: Vec::new(),
                pt: 0,
            });
        }
        if wid == 0 {
            return fail("the image width is zero".into());
        }
        self.opts.limits.check(wid as u64, hgt.max(1) as u64).map_err(|e| e.at(at))?;
        let hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
        let vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
        // a lossless MCU is one sample per sampling unit, a DCT MCU one 8 x 8 block
        let unit = if lossless { 1 } else { 8 };
        let mcux = wid.div_ceil(unit * hmax);
        let mcuy = hgt.div_ceil(unit * vmax);
        let nomem = || ImagingError::limit("not enough memory for the image").at(at);
        for c in &mut comps {
            c.cw = (wid * c.h).div_ceil(hmax);
            c.ch = (hgt * c.v).div_ceil(vmax);
            c.bw = mcux * c.h;
            c.bh = mcuy * c.v;
            if hgt == 0 {
                // the first scan grows its components row by row; the rest are made once a DNL marker comes
            } else if lossless {
                let n = c.bw * c.bh;
                let mut v = Vec::new();
                v.try_reserve_exact(n).map_err(|_| nomem())?;
                v.resize(n, 1u16 << (p - 1));
                c.samples = v;
            } else {
                let n = c.bw * c.bh * 64;
                let mut v = Vec::new();
                v.try_reserve_exact(n).map_err(|_| nomem())?;
                v.resize(n, 0i16);
                c.coef = v;
            }
        }
        let process = match code {
            0xC0 => Process::Baseline,
            0xC2 | 0xCA => Process::Progressive,
            0xC3 | 0xCB => Process::Lossless,
            _ => Process::Extended,
        };
        let components =
            comps.iter().map(|c| Component { id: c.id, h: c.h as u8, v: c.v as u8, quant_table: c.tq }).collect();
        let wait = (hgt == 0).then(Wait::default);
        self.frame = Some(Frame { comps, hmax, vmax, mcux, progressive, lossless, precision: p, arith, wait });
        self.header = Some(JpegHeader {
            width: wid as u32,
            height: hgt as u32,
            precision: p,
            process,
            coding: if arith { Coding::Arithmetic } else { Coding::Huffman },
            color: JpegColor::Grey,
            components,
            restart_interval: 0,
            jfif: self.jfif,
            color_transform: self.transform,
        });
        self.update_color();
        Ok(())
    }

    /// A DAC segment: arithmetic conditioning for DC tables (bounds L and U) and AC tables (Kx).
    fn dac(&mut self, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let fail = |m: String| Err(ImagingError::format(m).at(at));
        if !b.len().is_multiple_of(2) {
            return fail("the DAC segment's length is not a multiple of 2".into());
        }
        for p in b.chunks(2) {
            let (tc, tb, cs) = (p[0] >> 4, (p[0] & 15) as usize, p[1]);
            if tc > 1 {
                return fail(format!("a DAC segment's table class {tc} is not 0 or 1"));
            }
            if tb > 3 {
                return fail(format!("arithmetic conditioning table {tb} is past 3"));
            }
            if tc == 0 {
                let (l, u) = (cs & 15, cs >> 4);
                if l > u {
                    return fail(format!("DC conditioning bounds L {l}, U {u} are not valid (0 <= L <= U <= 15)"));
                }
                self.cond[tb] = (l, u);
            } else {
                if cs == 0 || cs > 63 {
                    return fail(format!("AC conditioning Kx {cs} is not valid (1 to 63)"));
                }
                self.kx[tb] = cs;
            }
        }
        Ok(())
    }

    fn dqt(&mut self, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let mut i = 0;
        while i < b.len() {
            let (pq, tq) = (b[i] >> 4, (b[i] & 15) as usize);
            if pq > 1 || tq > 3 {
                return Err(ImagingError::format("bad quantization table segment").at(at));
            }
            let n = if pq == 1 { 128 } else { 64 };
            if i + 1 + n > b.len() {
                return Err(ImagingError::format("bad quantization table segment: too short").at(at));
            }
            let mut q = [0u16; 64];
            let mut zero = false;
            for (k, &z) in ZIGZAG.iter().enumerate() {
                let v = if pq == 1 { be16(b, i + 1 + 2 * k) as u16 } else { b[i + 1 + k] as u16 };
                zero |= v == 0;
                q[z as usize] = v.max(1);
            }
            if zero {
                self.soft(format!("quantization table {tq} holds a zero (read as 1)"), at)?;
            }
            self.qt[tq] = Some(q);
            i += 1 + n;
        }
        Ok(())
    }

    fn dht(&mut self, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let mut i = 0;
        while i < b.len() {
            let (tc, th) = (b[i] >> 4, (b[i] & 15) as usize);
            if tc > 1 || th > 3 || i + 17 > b.len() {
                return Err(ImagingError::format("bad Huffman table segment").at(at));
            }
            let mut counts = [0u8; 16];
            counts.copy_from_slice(&b[i + 1..i + 17]);
            let n: usize = counts.iter().map(|&c| c as usize).sum();
            if i + 17 + n > b.len() {
                return Err(ImagingError::format("bad Huffman table segment").at(at));
            }
            let t = HuffTable::new(&counts, &b[i + 17..i + 17 + n]).map_err(|m| ImagingError::format(m).at(at))?;
            if tc == 0 {
                self.dc[th] = Some(t);
            } else {
                self.ac[th] = Some(t);
            }
            self.any_dht = true;
            i += 17 + n;
        }
        Ok(())
    }

    fn table(&mut self, ac: bool, id: usize, at: u64) -> Result<HuffTable, ImagingError> {
        let have = if ac { &self.ac[id] } else { &self.dc[id] };
        if let Some(t) = have {
            return Ok(t.clone());
        }
        if !self.any_dht && id < 2 {
            if !self.std_warned {
                self.std_warned = true;
                self.soft("the file has no Huffman tables; the standard ones are used", at)?;
            }
            let (c, v) = standard_table(ac, id);
            return HuffTable::new(&c, &v).map_err(|m| ImagingError::format(m).at(at));
        }
        let kind = if ac { "AC" } else { "DC" };
        Err(ImagingError::format(format!("Huffman table {kind} {id} is not defined")).at(at))
    }

    fn sos(&mut self, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let fail = |m: String| Err(ImagingError::format(m).at(at));
        if self.frame.is_none() {
            return fail("a scan comes before the frame header".into());
        }
        if self.scans >= self.opts.max_scans {
            let n = self.opts.max_scans;
            return Err(ImagingError::limit(format!("the file has more than {n} scans")).at(at));
        }
        let ns = b.first().copied().unwrap_or(0) as usize;
        if ns == 0 || ns > 4 {
            return fail("a scan must have 1 to 4 components".into());
        }
        if b.len() != 1 + 2 * ns + 3 {
            return fail("the scan header's length does not match its component count".into());
        }
        let mut picks = Vec::new();
        for i in 0..ns {
            let (id, t) = (b[1 + 2 * i], b[2 + 2 * i]);
            let frame = self.frame.as_ref().expect("checked above");
            let Some(ci) = frame.comps.iter().position(|c| c.id == id) else {
                return fail(format!("the scan names component {id}, which the frame does not have"));
            };
            if picks.iter().any(|&(c, _, _)| c == ci) {
                return fail(format!("the scan names component {id} twice"));
            }
            let (td, ta) = ((t >> 4) as usize, (t & 15) as usize);
            if td > 3 || ta > 3 {
                return fail("a scan's Huffman table number is past 3".into());
            }
            picks.push((ci, td, ta));
        }
        let (ss, se, a) = (b[1 + 2 * ns], b[2 + 2 * ns], b[3 + 2 * ns]);
        let (ah, al) = (a >> 4, a & 15);
        let frame = self.frame.as_ref().expect("checked above");
        let (progressive, lossless, precision, arith) =
            (frame.progressive, frame.lossless, frame.precision, frame.arith);
        let mut ll = None;
        let prog = if progressive {
            if ss > se || se > 63 || (ss == 0) != (se == 0) {
                return fail(format!("spectral selection {ss} to {se} is not valid"));
            }
            if ss > 0 && ns > 1 {
                return fail("an AC scan must have exactly one component".into());
            }
            if al > 13 || (ah != 0 && ah != al + 1) {
                return fail(format!("successive approximation {ah}, {al} is not valid"));
            }
            self.order_checks(&picks, (ss, se, ah, al), at)?;
            Some((ss, se, ah, al))
        } else if lossless {
            if ss == 0 {
                return fail("predictor 0 is only for hierarchical files".into());
            }
            if ss > 7 {
                return fail(format!("predictor {ss} is not valid"));
            }
            if se != 0 {
                return fail("a lossless scan's Se must be 0".into());
            }
            if al >= precision {
                return fail(format!("point transform {al} is not valid for {precision}-bit precision"));
            }
            if ah != 0 {
                self.soft("a lossless scan's Ah is not 0 (ignored)", at)?;
            }
            ll = Some((ss, al));
            None
        } else {
            if (ss, se, a) != (0, 63, 0) {
                self.soft("a sequential scan's spectral selection or approximation is not 0, 63, 0, 0 (ignored)", at)?;
            }
            None
        };
        let (need_dc, need_ac) = match prog {
            _ if arith => (false, false),
            None => (true, !lossless),
            Some((ss, _, ah, _)) => (ss == 0 && ah == 0, ss > 0),
        };
        let frame = self.frame.as_ref().expect("checked above");
        if ns > 1 && picks.iter().map(|&(c, _, _)| frame.comps[c].h * frame.comps[c].v).sum::<usize>() > 10 {
            return fail("a scan's MCU has more than 10 blocks".into());
        }
        let mut comps = Vec::new();
        for &(ci, td, ta) in &picks {
            let dc = if need_dc { Some(self.table(false, td, at)?) } else { None };
            let ac = if need_ac { Some(self.table(true, ta, at)?) } else { None };
            let tq = self.frame.as_ref().expect("checked above").comps[ci].tq;
            let q = self.qt[tq as usize];
            let frame = self.frame.as_mut().expect("checked above");
            let c = &mut frame.comps[ci];
            if lossless {
                c.pt = al;
            } else if c.q.is_none() {
                match q {
                    Some(q) => c.q = Some(q),
                    None => return fail(format!("quantization table {tq} is not defined")),
                }
            }
            let (id, again) = (c.id, c.scanned);
            c.scanned = true;
            if again && !progressive {
                self.soft(format!("component {id} is in more than one scan"), at)?;
            }
            comps.push((ci, dc, ac));
        }
        let frame = self.frame.as_ref().expect("checked above");
        let (blocks_x, total) = if ns == 1 {
            let c = &frame.comps[comps[0].0];
            if lossless {
                (c.cw, (c.cw * c.ch) as u64)
            } else {
                let bx = c.cw.div_ceil(8);
                (bx, (bx * c.ch.div_ceil(8)) as u64)
            }
        } else {
            (0, (frame.mcux * frame.comps[0].bh / frame.comps[0].v) as u64)
        };
        let per_row = if ns == 1 { blocks_x } else { frame.mcux } as u64;
        let first: Vec<usize> = comps.iter().map(|c| c.0).collect();
        let first_scan = self.scans == 0;
        let frame = self.frame.as_mut().expect("checked above");
        let total = match &mut frame.wait {
            Some(w) => {
                if first_scan {
                    w.first = first;
                    w.single = ns == 1;
                }
                u64::MAX
            }
            None => total,
        };
        if self.scans == 0 {
            if let Some(h) = &mut self.header {
                h.restart_interval = self.restart;
            }
        }
        let ar = arith.then(|| {
            let mut tno = [(0, 0); 4];
            for (t, &(_, td, ta)) in tno.iter_mut().zip(&picks) {
                *t = (td as u8, ta as u8);
            }
            Box::new(ArScan {
                st: ArithState::at(self.pos),
                stats: Stats::new(),
                dctx: [0; 4],
                tno,
                cond: self.cond,
                kx: self.kx,
                cls: Default::default(),
            })
        });
        self.scans += 1;
        self.scan = Some(Scan {
            comps,
            prog,
            eobrun: 0,
            lossless: ll,
            start: 0,
            clamped: false,
            blocks_x,
            per_row,
            total,
            next: 0,
            ri: self.restart as u64,
            interval: 0,
            bits: BitState::at(self.pos),
            preds: [0; 4],
            phase: Phase::Mcu,
            mark: None,
            scanned_to: self.pos,
            search: self.pos,
            ar,
            look: self.pos,
            stop: None,
        });
        self.state = State::Scan;
        Ok(())
    }

    /// Checks a progressive scan against the scans before it (soft problems) and records the bits it codes.
    fn order_checks(
        &mut self,
        picks: &[(usize, usize, usize)],
        (ss, se, ah, al): (u8, u8, u8, u8),
        at: u64,
    ) -> Result<(), ImagingError> {
        for &(ci, _, _) in picks {
            let c = &self.frame.as_ref().expect("a scan has a frame").comps[ci];
            let id = c.id;
            let before_dc = ss > 0 && c.al[0] == NOT_CODED;
            let band = &c.al[ss as usize..=se as usize];
            let twice = ah == 0 && band.iter().any(|&v| v != NOT_CODED);
            let unfollowed = ah > 0 && band.iter().any(|&v| v != ah);
            if before_dc {
                self.soft(format!("an AC scan of component {id} comes before its DC scan"), at)?;
            }
            if twice {
                self.soft(format!("coefficients {ss} to {se} of component {id} are coded twice"), at)?;
            }
            if unfollowed {
                self.soft(format!("a refinement scan of component {id} does not follow the earlier scans"), at)?;
            }
            let c = &mut self.frame.as_mut().expect("a scan has a frame").comps[ci];
            for v in &mut c.al[ss as usize..=se as usize] {
                *v = al;
            }
        }
        Ok(())
    }

    fn app(&mut self, code: u8, b: &[u8], at: u64) -> Result<(), ImagingError> {
        let keep = self.opts.keep_metadata;
        if code == 0xE0 && b.starts_with(b"JFIF\0") {
            self.jfif = true;
            self.update_color();
            if b.len() < 14 {
                return self.soft("bad JFIF segment", at);
            }
            let (unit, x, y) = (b[7], be16(b, 8) as u32, be16(b, 10) as u32);
            if x == 0 || y == 0 || unit > 2 {
                return self.soft("bad JFIF segment", at);
            }
            self.meta.density = Some(match unit {
                0 => Density { x, y, unit: DensityUnit::Unknown },
                1 => Density { x, y, unit: DensityUnit::Inch },
                _ => Density { x: x * 100, y: y * 100, unit: DensityUnit::Meter },
            });
            return Ok(());
        }
        if code == 0xE1 && b.len() >= 6 && b.starts_with(b"Exif\0") {
            let data = &b[6..];
            if !exif_ok(data) {
                return self.soft("bad EXIF segment", at);
            }
            if self.exif.is_some() {
                return self.soft("more than one EXIF segment (the first is kept)", at);
            }
            self.budget(data.len(), at)?;
            self.exif = Some(data.to_vec());
            return Ok(());
        }
        if code == 0xE1 && b.starts_with(XMP_ID) {
            if keep {
                self.budget(b.len() - XMP_ID.len(), at)?;
                match std::str::from_utf8(&b[XMP_ID.len()..]) {
                    Ok(s) => {
                        let mut t = TextEntry::new(XMP_KEY, s);
                        t.kind = crate::imaging::TextKind::Utf8;
                        self.meta.text.push(t);
                    }
                    Err(_) => {
                        self.meta.jpeg_segments.push(RawSegment { marker: code, data: b.to_vec() });
                        self.soft("the XMP packet is not UTF-8 (kept as a raw segment)", at)?;
                    }
                }
            }
            return Ok(());
        }
        if code == 0xE2 && b.starts_with(b"ICC_PROFILE\0") {
            if self.icc.is_empty() && !self.icc_bad {
                self.icc_at = at;
            }
            if b.len() < 14 {
                self.icc_bad = true;
            } else if keep {
                self.budget(b.len() - 14, at)?;
                self.icc.push((b[12], b[13], b[14..].to_vec()));
            }
            return Ok(());
        }
        if code == 0xEE && b.starts_with(b"Adobe") {
            if b.len() < 12 || b[11] > 2 {
                return self.soft("bad APP14 segment", at);
            }
            if self.scans == 0 {
                self.transform = Some(b[11]);
                self.update_color();
            }
            return Ok(());
        }
        if keep {
            self.budget(b.len(), at)?;
            self.meta.jpeg_segments.push(RawSegment { marker: code, data: b.to_vec() });
        }
        Ok(())
    }

    /// Image-data damage: an error, or with `allow_partial` a warning, and the scan resumes at the next restart
    /// marker (searching from byte `from`).
    /// The frame's height is zero and no DNL marker has set it yet.
    fn waiting(&self) -> bool {
        self.frame.as_ref().is_some_and(|f| f.wait.is_some())
    }

    /// Sets the height once it is known: every component gets its exact size (the first scan's keep their rows).
    fn set_height(&mut self, hgt: usize, at: u64) -> Result<(), ImagingError> {
        let header = self.header.as_mut().expect("a frame has a header");
        self.opts.limits.check(header.width as u64, hgt as u64).map_err(|e| e.at(at))?;
        header.height = hgt as u32;
        let frame = self.frame.as_mut().expect("a header has a frame");
        frame.wait = None;
        let mcuy = hgt.div_ceil(frame.unit() * frame.vmax);
        let (vmax, lossless, mid) = (frame.vmax, frame.lossless, frame.mid());
        for c in &mut frame.comps {
            c.ch = (hgt * c.v).div_ceil(vmax);
            resize_rows(c, mcuy * c.v, lossless, mid)
                .map_err(|_| ImagingError::limit("not enough memory for the image").at(at))?;
        }
        Ok(())
    }

    /// Makes room for `rows` rows of the first scan while the height is unknown.
    fn grow(&mut self, rows: usize, at: u64) -> Result<(), ImagingError> {
        let width = self.header.as_ref().expect("a frame has a header").width as u64;
        let frame = self.frame.as_mut().expect("a scan has a frame");
        let w = frame.wait.take().expect("waiting on a DNL marker");
        let (min, _) = frame.heights(&w, rows);
        let r = if min > 65535 {
            Err(ImagingError::format("the image data goes past 65535 rows").at(at))
        } else {
            self.opts.limits.check(width, min as u64).map_err(|e| e.at(at))
        };
        let (lossless, mid) = (frame.lossless, frame.mid());
        let mut res = r;
        if res.is_ok() {
            for &ci in &w.first {
                let c = &mut frame.comps[ci];
                let bh = if w.single { rows } else { rows * c.v };
                if resize_rows(c, bh, lossless, mid).is_err() {
                    res = Err(ImagingError::limit("not enough memory for the image").at(at));
                    break;
                }
            }
        }
        frame.wait = Some(Wait { rows, ..w });
        res
    }

    /// The first scan ended without a DNL marker after it: an error, or with `allow_partial` the decoded rows.
    fn no_dnl(&mut self, at: u64) -> Result<(), ImagingError> {
        let msg = "the frame's height is zero and no DNL marker follows the first scan";
        let frame = self.frame.as_ref().expect("waiting has a frame");
        let w = frame.wait.as_ref().expect("waiting");
        if !self.opts.allow_partial || w.rows == 0 {
            return Err(ImagingError::format(msg).at(at));
        }
        let (_, max) = frame.heights(w, w.rows);
        self.warnings.push(ImagingError::format(format!("{msg}; the decoded rows were kept")).at(at));
        self.set_height(max.min(65535), at)
    }

    /// A DNL segment: sets the height when the frame's is zero and the first scan has just ended.
    fn dnl(&mut self, b: &[u8], at: u64) -> Result<(), ImagingError> {
        if !self.waiting() {
            return self.soft("unexpected DNL marker", at);
        }
        let fail = |m: &str| Err(ImagingError::format(m).at(at));
        if self.scans == 0 {
            return fail("the DNL marker must follow the first scan");
        }
        if b.len() != 2 {
            return fail("the DNL segment's length is not 4");
        }
        let nl = be16(b, 0);
        if nl == 0 {
            return fail("the DNL marker's height is zero");
        }
        let frame = self.frame.as_ref().expect("waiting has a frame");
        let w = frame.wait.as_ref().expect("waiting");
        let (need, rows) = (frame.rows_for(w, nl), w.rows);
        let (min, max) = frame.heights(w, rows);
        if need > rows {
            let msg = format!("the DNL marker's height {nl} needs more rows than the first scan decoded ({max})");
            if !self.opts.allow_partial {
                return Err(ImagingError::format(msg).at(at));
            }
            self.warnings.push(ImagingError::format(format!("{msg}; the missing rows are mid grey")).at(at));
        } else if need < rows {
            self.soft(
                format!(
                    "the DNL marker's height {nl} is short of the decoded rows ({min}); the extra rows were dropped"
                ),
                at,
            )?;
        }
        self.set_height(nl, at)
    }

    /// While the height is unknown: at a row start, the scan has ended when only padding (one bits to the end of
    /// the byte, then any fill bytes) comes before the next marker or the end of the file; returns where the scan
    /// ends.
    fn data_ended(&self, sc: &Scan, end: bool) -> Option<usize> {
        if !sc.bits.rest_is_padding() {
            return None;
        }
        let buf = &self.buf;
        let mut p = sc.bits.next_byte();
        while p + 1 < buf.len() && buf[p] == 0xFF && buf[p + 1] == 0xFF {
            p += 1;
        }
        if p >= buf.len() {
            return end.then_some(buf.len());
        }
        let marker = buf[p] == 0xFF && p + 1 < buf.len() && buf[p + 1] != 0 && !(0xD0..=0xD7).contains(&buf[p + 1]);
        marker.then_some(p)
    }

    fn damage(&mut self, sc: &mut Scan, msg: String, at: u64, from: usize) -> Result<(), ImagingError> {
        if !self.opts.allow_partial {
            return Err(ImagingError::format(msg).at(at));
        }
        self.warnings.push(ImagingError::format(format!("{msg}; the damaged blocks were skipped")).at(at));
        sc.phase = Phase::Resync;
        sc.search = from;
        Ok(())
    }

    /// Runs the scan; returns true when it is finished.
    fn scan_step(&mut self, end: bool) -> Result<bool, ImagingError> {
        let mut sc = self.scan.take().expect("in a scan");
        let r = self.scan_loop(&mut sc, end);
        match r {
            Ok(true) => {
                self.done += 1;
                self.pos = sc.bits.next_byte();
                self.state = State::Marker;
                Ok(true)
            }
            Ok(false) => {
                self.scan = Some(sc);
                Ok(false)
            }
            Err(e) => {
                self.scan = Some(sc);
                Err(e)
            }
        }
    }

    fn ready(&self, sc: &mut Scan, end: bool) -> bool {
        if end || self.buf.len() - sc.bits.pos >= READY || sc.mark.is_some() {
            return true;
        }
        let mut i = sc.scanned_to.max(sc.bits.pos);
        while i + 1 < self.buf.len() {
            if self.buf[i] == 0xFF && self.buf[i + 1] != 0 {
                sc.mark = Some(i);
                return true;
            }
            i += 1;
        }
        sc.scanned_to = i;
        false
    }

    /// Consumes a restart marker at `i`: a fresh reader after it, predictions reset.
    fn after_marker(sc: &mut Scan, i: usize) {
        sc.bits = BitState::at(i + 2);
        sc.preds = [0; 4];
        sc.eobrun = 0;
        sc.start = sc.next;
        sc.mark = None;
        sc.scanned_to = i + 2;
        sc.search = i + 2;
        if let Some(ar) = sc.ar.as_mut() {
            ar.st = ArithState::at(i + 2);
            ar.stats.reset();
            ar.dctx = [0; 4];
        }
    }

    /// Commits a decoded MCU: the reader moves on, and a restart marker is due at the end of an interval.
    fn advance(&mut self, sc: &mut Scan, state: BitState) -> Result<(), ImagingError> {
        sc.bits = state;
        sc.next += 1;
        if sc.ri > 0 && sc.next.is_multiple_of(sc.ri) && sc.next < sc.total {
            if sc.eobrun > 0 {
                let at = self.off(sc.bits.next_byte());
                self.soft("an end-of-band run goes past the end of its restart interval", at)?;
            }
            sc.bits = sc.bits.aligned();
            sc.search = sc.bits.pos;
            sc.phase = Phase::Rst;
        }
        Ok(())
    }

    /// An MCU could not be decoded: an error, or with `allow_partial` a warning and a search for the next restart
    /// marker.
    fn mcu_failed(&mut self, sc: &mut Scan, state: BitState, m: String) -> Result<(), ImagingError> {
        if state.eof {
            self.truncated = true;
        }
        let at = self.off(sc.bits.bit_byte());
        let from = sc.bits.next_byte();
        self.damage(sc, m, at, from)
    }

    fn scan_loop(&mut self, sc: &mut Scan, end: bool) -> Result<bool, ImagingError> {
        let mut tmp = [[0i16; 64]; 10];
        let mut dest = [(0usize, 0usize); 10];
        loop {
            match sc.phase {
                Phase::Done => return Ok(true),
                Phase::Mcu => {
                    if sc.next >= sc.total {
                        if sc.ar.is_some() {
                            match find_marker(&self.buf, sc.bits.pos) {
                                None if !end => return Ok(false),
                                Some((junk, i, _)) if junk <= ARITH_TAIL => sc.bits = BitState::at(i),
                                _ => {}
                            }
                        }
                        sc.bits = sc.bits.aligned();
                        sc.phase = Phase::Done;
                        if sc.eobrun > 0 {
                            let at = self.off(sc.bits.pos);
                            self.soft("an end-of-band run goes past the end of its scan", at)?;
                        }
                        continue;
                    }
                    if !self.ready(sc, end) {
                        return Ok(false);
                    }
                    if let Some(rows) = self.frame.as_ref().and_then(|f| f.wait.as_ref()).map(|w| w.rows) {
                        if let Some(ar) = &sc.ar {
                            // the bits cannot show where arithmetic-coded data ends: the marker after it decides
                            let st = ar.st;
                            if sc.total == u64::MAX && sc.stop.is_none() {
                                match self.look_ahead(sc, end) {
                                    None => return Ok(false),
                                    Some(Ahead::Total(t)) => {
                                        sc.total = t;
                                        continue;
                                    }
                                    Some(Ahead::Stop(p)) => sc.stop = Some(p),
                                }
                            }
                            if let Some(p) = sc.stop {
                                if sc.next.is_multiple_of(sc.per_row) && (st.pos >= p || st.eof) {
                                    sc.bits = BitState::at(p);
                                    sc.phase = Phase::Done;
                                    continue;
                                }
                            }
                        } else if sc.next.is_multiple_of(sc.per_row) && sc.eobrun == 0 {
                            if let Some(p) = self.data_ended(sc, end) {
                                sc.bits = BitState::at(p);
                                sc.phase = Phase::Done;
                                continue;
                            }
                        }
                        let row = (sc.next / sc.per_row) as usize + 1;
                        if row > rows {
                            let at = self.off(sc.bits.bit_byte());
                            self.grow(row, at)?;
                        }
                    }
                    if let Some(ll) = sc.lossless {
                        if let Some(mut ar) = sc.ar.take() {
                            let r = self.ll_arith(sc, &mut ar, end, ll);
                            sc.ar = Some(ar);
                            if !r? {
                                return Ok(false);
                            }
                            continue;
                        }
                        let frame = self.frame.as_mut().expect("a scan has a frame");
                        let mut pos = [(0, 0, 0, 0); 10];
                        let n = ll_positions(frame, sc, sc.next, &mut pos);
                        let mut rd = Reader::new(&self.buf, sc.bits, end);
                        let (mut res, clamped) = ll_mcu(frame, sc, &pos[..n], ll, |si, _| {
                            let t = rd.huff(table(&sc.comps[si].1)).map_err(|m| m.to_string())? as u32;
                            if t > 16 {
                                return Err(format!("bad lossless difference category {t}"));
                            }
                            Ok(if t == 16 { 32768 } else { rd.receive(t) })
                        });
                        if rd.starved {
                            return Ok(false);
                        }
                        if res.is_ok() && rd.overran() {
                            res = Err(overrun_message(&rd).to_string());
                        }
                        let state = rd.s;
                        match res {
                            Ok(()) => {
                                if clamped && !sc.clamped {
                                    sc.clamped = true;
                                    let at = self.off(sc.bits.bit_byte());
                                    self.soft("lossless samples out of range were clamped", at)?;
                                }
                                self.advance(sc, state)?;
                            }
                            Err(m) => {
                                let frame = self.frame.as_mut().expect("a scan has a frame");
                                let mid = 1u16 << (frame.precision - 1);
                                for &(ci, _, _, idx) in &pos[..n] {
                                    frame.comps[ci].samples[idx] = mid;
                                }
                                self.mcu_failed(sc, state, m)?;
                            }
                        }
                        continue;
                    }
                    let frame = self.frame.as_ref().expect("a scan has a frame");
                    let mut nb = 0;
                    if sc.comps.len() == 1 {
                        let ci = sc.comps[0].0;
                        let (bx, by) =
                            ((sc.next % sc.blocks_x as u64) as usize, (sc.next / sc.blocks_x as u64) as usize);
                        dest[0] = (ci, by * frame.comps[ci].bw + bx);
                        nb = 1;
                    } else {
                        let (mx, my) = ((sc.next % frame.mcux as u64) as usize, (sc.next / frame.mcux as u64) as usize);
                        for &(ci, _, _) in &sc.comps {
                            let c = &frame.comps[ci];
                            for v in 0..c.v {
                                for h in 0..c.h {
                                    dest[nb] = (ci, (my * c.v + v) * c.bw + mx * c.h + h);
                                    nb += 1;
                                }
                            }
                        }
                    }
                    if sc.prog.is_some() {
                        for (t, &(ci, idx)) in tmp.iter_mut().zip(&dest).take(nb) {
                            t.copy_from_slice(&frame.comps[ci].coef[idx * 64..idx * 64 + 64]);
                        }
                    }
                    if let Some(ar) = sc.ar.as_mut() {
                        let mut rd = ArithReader::new(&self.buf, ar.st, end, &mut ar.stats);
                        if end && sc.stop.is_some_and(|p| p >= self.buf.len()) {
                            rd.eof_is_marker();
                        }
                        let mut preds = sc.preds;
                        let mut dctx = ar.dctx;
                        let mut res = Ok(());
                        let mut k = 0;
                        for (si, &(ci, _, _)) in sc.comps.iter().enumerate() {
                            let n = if sc.comps.len() == 1 { 1 } else { frame.comps[ci].h * frame.comps[ci].v };
                            let (td, ta) = (ar.tno[si].0 as usize, ar.tno[si].1 as usize);
                            let (dcb, acb, lu, kx) = (arith::dc_base(td), arith::ac_base(ta), ar.cond[td], ar.kx[ta]);
                            for _ in 0..n {
                                if res.is_ok() {
                                    let (blk, pred, ctx) = (&mut tmp[k], &mut preds[si], &mut dctx[si]);
                                    res = match sc.prog {
                                        None => {
                                            *blk = [0; 64];
                                            rd.dc_diff(dcb, ctx, lu).and_then(|d| {
                                                *pred = pred.wrapping_add(d);
                                                blk[0] = clamp16(*pred);
                                                rd.ac_first(acb, kx, (1, 63), |k, v| {
                                                    blk[ZIGZAG[k] as usize] = clamp16(v)
                                                })
                                            })
                                        }
                                        Some((0, _, 0, al)) => rd.dc_diff(dcb, ctx, lu).map(|d| {
                                            *pred = pred.wrapping_add(d);
                                            blk[0] = clamp16_wide((*pred as i64) << al);
                                        }),
                                        Some((0, _, _, al)) => {
                                            if rd.fixed() == 1 {
                                                blk[0] = clamp16(blk[0] as i32 | 1 << al);
                                            }
                                            Ok(())
                                        }
                                        Some((ss, se, 0, al)) => rd.ac_first(acb, kx, (ss, se), |k, v| {
                                            blk[ZIGZAG[k] as usize] = clamp16_wide((v as i64) << al)
                                        }),
                                        Some((ss, se, _, al)) => ar_ac_refine(&mut rd, acb, blk, (ss, se, al)),
                                    };
                                }
                                k += 1;
                            }
                        }
                        let (starved, over, st) = (rd.starved, rd.overran(), rd.s);
                        if starved {
                            ar.stats.undo();
                            return Ok(false);
                        }
                        if res.is_ok() && over {
                            res = Err("the file ends inside the scan data");
                        }
                        match res {
                            Ok(()) => {
                                ar.stats.commit();
                                ar.st = st;
                                ar.dctx = dctx;
                                let frame = self.frame.as_mut().expect("a scan has a frame");
                                for (b, &(ci, idx)) in tmp.iter().zip(&dest).take(nb) {
                                    frame.comps[ci].coef[idx * 64..idx * 64 + 64].copy_from_slice(b);
                                }
                                sc.preds = preds;
                                self.advance(sc, BitState::at(st.pos))?;
                            }
                            Err(m) => {
                                ar.stats.undo();
                                let mut bs = BitState::at(st.pos);
                                bs.eof = st.eof;
                                self.mcu_failed(sc, bs, m.to_string())?;
                            }
                        }
                        continue;
                    }
                    let mut rd = Reader::new(&self.buf, sc.bits, end);
                    let mut preds = sc.preds;
                    let mut eobrun = sc.eobrun;
                    let mut res = Ok(());
                    let mut k = 0;
                    for (si, (ci, dc, ac)) in sc.comps.iter().enumerate() {
                        let n = if sc.comps.len() == 1 { 1 } else { frame.comps[*ci].h * frame.comps[*ci].v };
                        for _ in 0..n {
                            if res.is_ok() {
                                let (blk, pred) = (&mut tmp[k], &mut preds[si]);
                                res = match sc.prog {
                                    None => seq_block(&mut rd, table(dc), table(ac), pred, blk),
                                    Some((0, _, 0, al)) => dc_first(&mut rd, table(dc), pred, blk, al),
                                    Some((0, _, _, al)) => {
                                        dc_refine(&mut rd, blk, al);
                                        Ok(())
                                    }
                                    Some((ss, se, 0, al)) => {
                                        ac_first(&mut rd, table(ac), blk, (ss, se, al), &mut eobrun)
                                    }
                                    Some((ss, se, _, al)) => {
                                        ac_refine(&mut rd, table(ac), blk, (ss, se, al), &mut eobrun)
                                    }
                                };
                            }
                            k += 1;
                        }
                    }
                    if rd.starved {
                        return Ok(false);
                    }
                    if res.is_ok() && rd.overran() {
                        res = Err(overrun_message(&rd));
                    }
                    let state = rd.s;
                    match res {
                        Ok(()) => {
                            let frame = self.frame.as_mut().expect("a scan has a frame");
                            for (b, &(ci, idx)) in tmp.iter().zip(&dest).take(nb) {
                                frame.comps[ci].coef[idx * 64..idx * 64 + 64].copy_from_slice(b);
                            }
                            sc.preds = preds;
                            sc.eobrun = eobrun;
                            self.advance(sc, state)?;
                        }
                        Err(m) => self.mcu_failed(sc, state, m.to_string())?,
                    }
                }
                Phase::Rst => {
                    let p = sc.bits.pos;
                    let row_end = self.waiting() && sc.next.is_multiple_of(sc.per_row);
                    let Some((junk, i, c)) = find_marker(&self.buf, p) else {
                        if !end {
                            return Ok(false);
                        }
                        if row_end && self.buf[p..].iter().all(|&b| b == 0xFF) {
                            sc.bits = BitState::at(self.buf.len());
                            sc.phase = Phase::Done;
                            continue;
                        }
                        self.truncated = true;
                        let at = self.off(p);
                        let n = self.buf.len();
                        self.damage(sc, "the file ends inside the scan data".into(), at, n)?;
                        continue;
                    };
                    let junk = if sc.ar.is_some() && junk <= ARITH_TAIL { 0 } else { junk };
                    let expect = 0xD0 + (sc.interval % 8) as u8;
                    let rst = (0xD0..=0xD7).contains(&c);
                    if row_end && !rst {
                        if junk > 0 {
                            self.soft(format!("{junk} junk bytes before marker 0xFF{c:02X}"), self.off(p))?;
                        }
                        sc.bits = BitState::at(i);
                        sc.phase = Phase::Done;
                    } else if c == expect {
                        if junk > 0 {
                            self.soft(format!("{junk} junk bytes before marker 0xFF{c:02X}"), self.off(p))?;
                        }
                        Self::after_marker(sc, i);
                        sc.interval += 1;
                        sc.phase = Phase::Mcu;
                    } else {
                        let msg = if rst {
                            format!("restart marker RST{} where RST{} was expected", c - 0xD0, expect - 0xD0)
                        } else if self.waiting() {
                            "the scan data ends early".to_string()
                        } else {
                            format!("restart marker RST{} is missing", expect - 0xD0)
                        };
                        let at = self.off(i);
                        self.damage(sc, msg, at, i)?;
                    }
                }
                Phase::Resync => {
                    let Some((_, i, c)) = find_marker(&self.buf, sc.search) else {
                        if !end {
                            sc.search = self.buf.len().saturating_sub(1).max(sc.search);
                            return Ok(false);
                        }
                        self.truncated = true;
                        sc.next = sc.total;
                        sc.bits = BitState::at(self.buf.len());
                        sc.phase = Phase::Done;
                        continue;
                    };
                    if (0xD0..=0xD7).contains(&c) {
                        if sc.ri == 0 {
                            sc.search = i + 2;
                            continue;
                        }
                        let m = (c - 0xD0) as u64;
                        let ending = sc.interval + (m + 8 - sc.interval % 8) % 8;
                        sc.interval = ending + 1;
                        sc.next = (ending + 1).saturating_mul(sc.ri).min(sc.total);
                        Self::after_marker(sc, i);
                        sc.phase = Phase::Mcu;
                    } else {
                        sc.next = sc.total;
                        sc.bits = BitState::at(i);
                        sc.phase = Phase::Done;
                    }
                }
            }
        }
    }

    /// While an arithmetic-coded first scan waits on its height: looks for the first marker after its data that is
    /// not a restart marker (resuming where the last look stopped); `None` when more input is needed.
    fn look_ahead(&self, sc: &mut Scan, end: bool) -> Option<Ahead> {
        let buf = &self.buf;
        let mut i = sc.look;
        loop {
            let Some((_, p, c)) = find_marker(buf, i) else {
                if end {
                    return Some(Ahead::Stop(buf.len()));
                }
                sc.look = buf.len().saturating_sub(1).max(i);
                return None;
            };
            if (0xD0..=0xD7).contains(&c) {
                i = p + 2;
                continue;
            }
            if c != 0xDC {
                return Some(Ahead::Stop(p));
            }
            sc.look = p;
            let have = buf.len() - p;
            if have < 4 || (have < 6 && be16(buf, p + 2) == 4) {
                return if end { Some(Ahead::Stop(p)) } else { None };
            }
            let nl = if be16(buf, p + 2) == 4 { be16(buf, p + 4) } else { 0 };
            if nl == 0 {
                return Some(Ahead::Total(0));
            }
            let frame = self.frame.as_ref().expect("a scan has a frame");
            let w = frame.wait.as_ref().expect("waiting on a DNL marker");
            return Some(Ahead::Total(frame.rows_for(w, nl) as u64 * sc.per_row));
        }
    }

    /// Decodes the next MCU of an arithmetic-coded lossless scan (its decoder taken out of the scan); false when
    /// more input is needed.
    fn ll_arith(&mut self, sc: &mut Scan, ar: &mut ArScan, end: bool, ll: (u8, u8)) -> Result<bool, ImagingError> {
        let frame = self.frame.as_mut().expect("a scan has a frame");
        let mut pos = [(0, 0, 0, 0); 10];
        let n = ll_positions(frame, sc, sc.next, &mut pos);
        // per scan component: sampling factors, columns, row width
        let mut geo = [(1usize, 1usize, 0usize, 0usize); 4];
        for (g, &(ci, _, _)) in geo.iter_mut().zip(&sc.comps) {
            let c = &frame.comps[ci];
            *g = (c.h, c.v, c.cw, c.bw);
        }
        let (single, mcux, start) = (sc.comps.len() == 1, frame.mcux, sc.start);
        // whether the sample at (x, y) of scan component si was coded in the current restart interval
        let current = |si: usize, x: usize, y: usize| {
            let (h, v, cw, _) = geo[si];
            let mcu = if single { y * cw + x } else { (y / v) * mcux + x / h };
            mcu as u64 >= start
        };
        let ArScan { st, stats, tno, cond, cls, .. } = ar;
        let mut rd = ArithReader::new(&self.buf, *st, end, stats);
        if end && sc.stop.is_some_and(|p| p >= self.buf.len()) {
            rd.eof_is_marker();
        }
        let (mut res, clamped) = ll_mcu(frame, sc, &pos[..n], ll, |si, (_, x, y, idx)| {
            let bw = geo[si].3;
            let cl = &mut cls[si];
            let near = |cl: &Vec<u8>, i: usize| cl.get(i).copied().unwrap_or(0);
            let ca = if x > 0 && current(si, x - 1, y) { near(cl, idx - 1) } else { 0 };
            let cb = if y > 0 && current(si, x, y - 1) { near(cl, idx - bw) } else { 0 };
            let t = tno[si].0 as usize;
            let d = rd.ll_diff(arith::dc_base(t), (ca, cb)).map_err(|m| m.to_string())?;
            if cl.len() <= idx {
                cl.resize(idx + 1, 0);
            }
            cl[idx] = arith::class(d, cond[t]);
            Ok(d)
        });
        let (starved, over, state) = (rd.starved, rd.overran(), rd.s);
        if starved {
            stats.undo();
            return Ok(false);
        }
        if res.is_ok() && over {
            res = Err("the file ends inside the scan data".to_string());
        }
        match res {
            Ok(()) => {
                stats.commit();
                *st = state;
                if clamped && !sc.clamped {
                    sc.clamped = true;
                    let at = self.off(sc.bits.bit_byte());
                    self.soft("lossless samples out of range were clamped", at)?;
                }
                self.advance(sc, BitState::at(state.pos))?;
            }
            Err(m) => {
                stats.undo();
                let frame = self.frame.as_mut().expect("a scan has a frame");
                let mid = frame.mid();
                for &(ci, _, _, idx) in &pos[..n] {
                    frame.comps[ci].samples[idx] = mid;
                }
                let mut bs = BitState::at(state.pos);
                bs.eof = state.eof;
                self.mcu_failed(sc, bs, m)?;
            }
        }
        Ok(true)
    }

    fn job<'a>(&self, header: &JpegHeader, frame: &'a Frame) -> Job<'a> {
        let n = if frame.lossless { 8 } else { 8 / self.opts.scale.divisor() as usize };
        let red = |v: usize| (v * n).div_ceil(8);
        Job {
            w: red(header.width as usize) as u32,
            h: red(header.height as usize) as u32,
            precision: header.precision,
            hmax: frame.hmax,
            vmax: frame.vmax,
            comps: frame
                .comps
                .iter()
                .map(|c| CompData {
                    coef: &c.coef,
                    samples: if frame.lossless { Some(&c.samples) } else { None },
                    q: c.q.unwrap_or([1; 64]),
                    bw: c.bw,
                    bh: c.bh,
                    cw: if frame.lossless { c.cw } else { red(c.cw) },
                    ch: if frame.lossless { c.ch } else { red(c.ch) },
                    h: c.h,
                    v: c.v,
                })
                .collect(),
            color: header.color,
            inverted: header.color_transform.is_some(),
            cmyk: self.opts.cmyk,
            upsampling: self.opts.upsampling,
            n,
        }
    }

    /// How many scans have been read to their end.
    ///
    /// A sequential file usually has one scan (one per component when they are not interleaved); a progressive
    /// file refines the image over several, so a viewer can show [`snapshot`](Self::snapshot) after each.
    ///
    /// ```
    /// use brightkiln::imaging::jpeg::{self, JpegDecoder};
    /// # fn tiny(w: u16, h: u16) -> Vec<u8> {
    /// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    /// #     f.extend([1u8; 64]);
    /// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
    /// #     for class in [0x00u8, 0x10] {
    /// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
    /// #         f.extend([0u8; 16]);
    /// #     }
    /// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
    /// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
    /// #     let mut data = vec![0u8; bits.div_ceil(8)];
    /// #     if bits % 8 != 0 {
    /// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
    /// #     }
    /// #     f.extend(data);
    /// #     f.extend([0xFF, 0xD9]);
    /// #     f
    /// # }
    /// let file = tiny(16, 16);
    /// let mut d = JpegDecoder::new(&jpeg::DecodeOptions::default());
    /// d.feed(&file[..file.len() - 2]).unwrap();
    /// assert_eq!(d.scans_done(), 0); // the scan's end is known once the next marker arrives
    /// d.feed(&file[file.len() - 2..]).unwrap();
    /// assert_eq!(d.scans_done(), 1);
    /// ```
    pub fn scans_done(&self) -> u32 {
        self.done
    }

    /// The image as decoded so far, for previews while a file arrives: `None` before the frame header.
    ///
    /// Blocks no scan has reached yet are mid grey; in a progressive file, coefficients not yet coded are zero and
    /// those not yet fully refined lack their low bits, so early snapshots are blurry or blocky and then sharpen.
    /// The decoder is not changed, it still works after an error (to show what was read before the damage), and
    /// the EXIF orientation is applied as [`DecodeOptions::apply_orientation`] says. Each call renders the whole
    /// image, so call it now and then (after each scan, say), not after every piece.
    ///
    /// ```
    /// use brightkiln::imaging::jpeg::{self, JpegDecoder};
    /// # fn tiny(w: u16, h: u16) -> Vec<u8> {
    /// #     let mut f = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    /// #     f.extend([1u8; 64]);
    /// #     f.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
    /// #     for class in [0x00u8, 0x10] {
    /// #         f.extend([0xFF, 0xC4, 0, 20, class, 1]);
    /// #         f.extend([0u8; 16]);
    /// #     }
    /// #     f.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
    /// #     let bits = 2 * (w as usize).div_ceil(8) * (h as usize).div_ceil(8);
    /// #     let mut data = vec![0u8; bits.div_ceil(8)];
    /// #     if bits % 8 != 0 {
    /// #         *data.last_mut().unwrap() = (1u8 << (8 - bits % 8)) - 1;
    /// #     }
    /// #     f.extend(data);
    /// #     f.extend([0xFF, 0xD9]);
    /// #     f
    /// # }
    /// let file = tiny(24, 8);
    /// let mut d = JpegDecoder::new(&jpeg::DecodeOptions::default());
    /// d.feed(&file[..4]).unwrap();
    /// assert!(d.snapshot().unwrap().is_none());
    /// d.feed(&file[4..]).unwrap();
    /// let preview = d.snapshot().unwrap().unwrap();
    /// assert_eq!(d.finish().unwrap().raster, preview);
    /// ```
    pub fn snapshot(&self) -> Result<Option<Raster>, ImagingError> {
        let (Some(header), Some(frame)) = (&self.header, &self.frame) else {
            return Ok(None);
        };
        if frame.wait.is_some() {
            return Ok(None);
        }
        let mut raster = render(&self.job(header, frame), &self.runner())?;
        if self.opts.apply_orientation {
            if let Some((o, _, _)) = self.exif.as_ref().and_then(|e| exif_orientation(e)) {
                if o != Orientation::Normal {
                    raster = raster.orient(o)?;
                }
            }
        }
        Ok(Some(raster))
    }

    /// Ends the file: checks that it was complete and returns the image.
    pub fn finish(mut self) -> Result<Decoded, ImagingError> {
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        self.run(true)?;
        let end = self.end();
        if self.scans > 0 && self.waiting() {
            self.no_dnl(end)?;
        }
        let header = match self.header.take() {
            Some(h) => h,
            None if self.state == State::Sig => return Err(ImagingError::format("not a JPEG file").at(0)),
            None => return Err(ImagingError::format("the file ends before the frame header").at(end)),
        };
        if self.scans == 0 {
            return Err(ImagingError::format("the file has no image data (no scan)").at(end));
        }
        if !self.icc.is_empty() || self.icc_bad {
            let count = self.icc.first().map(|c| c.1).unwrap_or(0);
            let mut seqs: Vec<u8> = self.icc.iter().map(|c| c.0).collect();
            seqs.sort_unstable();
            let ok = !self.icc_bad
                && self.icc.iter().all(|c| c.1 == count)
                && seqs.iter().copied().eq(1..=count)
                && self.icc.len() == count as usize;
            if ok {
                let mut parts = std::mem::take(&mut self.icc);
                parts.sort_by_key(|c| c.0);
                let data = parts.into_iter().flat_map(|c| c.2).collect();
                self.meta.icc = Some(IccProfile { name: "icc".into(), data });
            } else {
                let at = self.icc_at;
                self.soft("the ICC profile's chunks are incomplete or inconsistent; the profile was dropped", at)?;
            }
        }
        // extended XMP that belongs to the main packet becomes a text entry of its own
        if let Some(main) = self.meta.text.iter().find(|t| t.key == XMP_KEY).map(|t| t.value.clone()) {
            if let Some((text, used)) = super::meta::assemble_extended(&main, &self.meta.jpeg_segments) {
                let segs = std::mem::take(&mut self.meta.jpeg_segments);
                self.meta.jpeg_segments =
                    segs.into_iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, s)| s).collect();
                let mut t = TextEntry::new(super::meta::XMP_EXT_KEY, text);
                t.kind = crate::imaging::TextKind::Utf8;
                self.meta.text.push(t);
            }
        }
        if self.junk > 0 {
            let (n, at) = (self.junk, self.junk_at);
            self.soft(format!("{n} junk bytes at the end of the file"), at)?;
        }
        if self.state != State::End && !self.truncated {
            let msg = match self.state {
                State::Segment(c) => format!("the file ends inside marker segment 0xFF{c:02X}"),
                _ => "the file ends without an EOI marker".to_string(),
            };
            self.soft(msg, end)?;
        }
        let frame = self.frame.take().expect("a header has a frame");
        for c in &frame.comps {
            if !c.scanned {
                let msg = format!("component {} has no image data", c.id);
                if !self.opts.allow_partial {
                    return Err(ImagingError::format(msg).at(end));
                }
                self.warnings.push(ImagingError::format(format!("{msg}; it is mid grey")).at(end));
            }
        }
        if self.trailing > 0 {
            self.soft("data after the EOI marker", self.eoi_end)?;
        }
        let mut raster = render(&self.job(&header, &frame), &self.runner())?;
        let mut meta = std::mem::take(&mut self.meta);
        let bits = header.precision - frame.comps.iter().map(|c| c.pt).max().unwrap_or(0);
        let full = if header.precision <= 8 { 8 } else { 16 };
        if bits != full && header.color != JpegColor::Cmyk && header.color != JpegColor::Ycck {
            meta.significant_bits = Some([bits, bits, bits, 0]);
        }
        if let Some(mut exif) = self.exif.take() {
            if meta.density.is_none() {
                meta.density = exif_density(&exif);
            }
            if let Some((o, at, big)) = exif_orientation(&exif) {
                if self.opts.apply_orientation && o != Orientation::Normal {
                    raster = raster.orient(o)?;
                    exif_set_orientation(&mut exif, at, big, Orientation::Normal);
                } else {
                    meta.orientation = o;
                }
            }
            if self.opts.keep_metadata {
                meta.exif = Some(exif);
            }
        }
        Ok(Decoded { raster, meta, header, warnings: self.warnings, trailing_bytes: self.trailing })
    }
}
