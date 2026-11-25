//! VP8 key frames, as RFC 6386 describes them and libwebp decodes them: the frame header, the boolean decoder,
//! intra modes, tokens, dequantization, the inverse transforms and intra prediction, into Y, U and V planes. Each
//! macroblock row goes into its own [`MbRow`] and is filtered ([`vp8_filter`](super::vp8_filter)) once it is
//! reconstructed, with the row above it; prediction only ever reads the unfiltered samples kept aside, so the
//! filter can run behind the reconstruction on another thread ([`lossy_dec`](super::lossy_dec)).

use super::vp8_filter::{self, FInfo};
use crate::imaging::tiff::soft;
use crate::imaging::{ImagingError, Limits};

/// The decoded planes of a frame, padded to whole macroblocks (the lib tests compare them with the encoder's
/// reconstruction).
#[cfg(test)]
pub(crate) struct Planes {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Luma, `ys` bytes per row (the macroblock rows decoded).
    pub(crate) y: Vec<u8>,
    pub(crate) u: Vec<u8>,
    pub(crate) v: Vec<u8>,
    /// The damage that stopped decoding, if any.
    pub(crate) damage: Option<ImagingError>,
}

impl MbRow {
    /// A row of `mbw` macroblocks, all zeros (an allocation failure reported at byte `at`).
    pub(crate) fn alloc(mbw: usize, at: u64) -> Result<MbRow, ImagingError> {
        Ok(MbRow {
            y: alloc(16 * 16 * mbw, at)?,
            u: alloc(8 * 8 * mbw, at)?,
            v: alloc(8 * 8 * mbw, at)?,
            finfo: vec![FInfo::default(); mbw],
        })
    }
}

/// One macroblock row of the planes: 16 rows of luma (`ys` bytes each), 8 of each chroma plane (`uvs`), and the
/// row's filter parameters, one per macroblock.
pub(crate) struct MbRow {
    pub(crate) y: Vec<u8>,
    pub(crate) u: Vec<u8>,
    pub(crate) v: Vec<u8>,
    pub(crate) finfo: Vec<FInfo>,
}

/// The planes being decoded, with their strides (luma `ys`, chroma `uvs`).
pub(crate) struct Yuv {
    pub(crate) y: Vec<u8>,
    pub(crate) u: Vec<u8>,
    pub(crate) v: Vec<u8>,
    pub(crate) ys: usize,
    pub(crate) uvs: usize,
}

/// The boolean decoder, as libwebp runs it (`range` holds the range minus one; reading past the end gives one
/// zero byte and sets `eof`).
#[derive(Clone)]
pub(crate) struct Bool<'a> {
    data: &'a [u8],
    pos: usize,
    value: u64,
    range: u32,
    bits: i32,
    eof: bool,
    at: u64,
}

impl<'a> Bool<'a> {
    pub(crate) fn new(data: &'a [u8], at: u64) -> Bool<'a> {
        let mut b = Bool { data, pos: 0, value: 0, range: 254, bits: -8, eof: false, at };
        b.load();
        b
    }

    #[inline(always)]
    fn load(&mut self) {
        if let Some(c) = self.data.get(self.pos..self.pos + 8) {
            let v = u64::from_be_bytes(c.try_into().unwrap()) >> 8;
            self.pos += 7;
            self.value = (self.value << 56) | v;
            self.bits += 56;
        } else {
            self.load_final();
        }
    }

    #[cold]
    fn load_final(&mut self) {
        if self.pos < self.data.len() {
            self.bits += 8;
            self.value = (self.value << 8) | self.data[self.pos] as u64;
            self.pos += 1;
        } else if !self.eof {
            self.value <<= 8;
            self.bits += 8;
            self.eof = true;
        } else {
            self.bits = 0;
        }
    }

    #[inline(always)]
    pub(crate) fn bit(&mut self, prob: u8) -> bool {
        let mut range = self.range;
        if self.bits < 0 {
            self.load();
        }
        let pos = self.bits as u32;
        let split = (range * prob as u32) >> 8;
        let value = (self.value >> pos) as u32;
        let bit = value > split;
        if bit {
            range -= split;
            self.value -= ((split + 1) as u64) << pos;
        } else {
            range = split + 1;
        }
        let shift = 7 ^ (31 - range.leading_zeros());
        range <<= shift;
        self.bits -= shift as i32;
        self.range = range - 1;
        bit
    }

    /// `v` with a sign read at probability one half (libwebp's shortcut, the same as `bit(128)` everywhere but
    /// at the very start of a partition, where no sign is read).
    #[inline(always)]
    fn signed(&mut self, v: i32) -> i32 {
        if self.bits < 0 {
            self.load();
        }
        let pos = self.bits as u32;
        let split = self.range >> 1;
        let value = (self.value >> pos) as u32;
        let mask = (split.wrapping_sub(value) as i32) >> 31;
        self.bits -= 1;
        self.range = self.range.wrapping_add(mask as u32) | 1;
        self.value -= (((split + 1) & mask as u32) as u64) << pos;
        (v ^ mask) - mask
    }

    pub(crate) fn lit(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for i in (0..n).rev() {
            v |= (self.bit(0x80) as u32) << i;
        }
        v
    }

    fn signed_lit(&mut self, n: u32) -> i32 {
        let v = self.lit(n) as i32;
        if self.bit(0x80) {
            -v
        } else {
            v
        }
    }

    fn flag(&mut self) -> bool {
        self.bit(0x80)
    }

    /// The byte being read.
    pub(crate) fn offset(&self) -> u64 {
        self.at + self.pos.min(self.data.len()) as u64
    }
}

/// The 16x16 and chroma modes (shared numbering with the 4x4 modes: DC, TM, VE, HE).
pub(crate) const DC_PRED: u8 = 0;
pub(crate) const TM_PRED: u8 = 1;
pub(crate) const V_PRED: u8 = 2;
pub(crate) const H_PRED: u8 = 3;

/// The coefficient band of each position (with a sentinel).
pub(crate) const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
pub(crate) const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const CAT3: &[u8] = &[173, 148, 140];
const CAT4: &[u8] = &[176, 155, 140, 135];
const CAT5: &[u8] = &[180, 157, 141, 134, 130];
const CAT6: &[u8] = &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129];
pub(crate) const CATS: [&[u8]; 4] = [CAT3, CAT4, CAT5, CAT6];

pub(crate) type Probs = [[[[u8; 11]; 3]; 8]; 4];

/// Dequantization factors (DC, AC) of one segment.
#[derive(Clone, Copy, Default)]
struct Dq {
    y1: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

/// One macroblock's modes.
#[derive(Clone, Copy, Default)]
struct Mb {
    seg: u8,
    skip: bool,
    i4: bool,
    /// The 4x4 modes in raster order, or the 16x16 mode in the first.
    modes: [u8; 16],
    uv: u8,
}

/// The non-zero contexts above or left of a macroblock.
#[derive(Clone, Copy, Default)]
struct Nz {
    y: [bool; 4],
    u: [bool; 2],
    v: [bool; 2],
    dc: bool,
}

/// What the frame header says.
struct Header {
    width: u32,
    height: u32,
    /// The segment map is coded per macroblock, with these tree probabilities.
    map: Option<[u8; 3]>,
    dq: [Dq; 4],
    /// Filter strengths per segment, for 16x16 and for 4x4 macroblocks.
    filter: [[FInfo; 2]; 4],
    /// 0 none, 1 simple, 2 normal.
    filter_type: u8,
    probs: Probs,
    skip_prob: Option<u8>,
}

fn clip(v: i32, max: i32) -> usize {
    v.clamp(0, max) as usize
}

/// Reads the frame's headers; returns them with partition 0 (positioned after the header) and the token
/// partitions.
fn headers<'a>(
    d: &'a [u8],
    at: u64,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<(Header, Bool<'a>, Vec<Bool<'a>>), ImagingError> {
    if d.len() < 10 {
        return Err(ImagingError::format("VP8 frame header ends early").at(at + d.len() as u64));
    }
    let tag = d[0] as u32 | (d[1] as u32) << 8 | (d[2] as u32) << 16;
    if tag & 1 != 0 {
        return Err(ImagingError::format("VP8 frame is not a key frame").at(at));
    }
    if (tag >> 1) & 7 > 3 {
        return Err(ImagingError::format("VP8 frame has an unknown version").at(at));
    }
    if (tag >> 4) & 1 == 0 {
        return Err(ImagingError::format("VP8 frame is marked as not shown").at(at));
    }
    let first = (tag >> 5) as usize;
    if d[3..6] != [0x9D, 0x01, 0x2A] {
        return Err(ImagingError::format("VP8 start code is missing").at(at + 3));
    }
    let width = u16::from_le_bytes([d[6], d[7]]) as u32 & 0x3FFF;
    let height = u16::from_le_bytes([d[8], d[9]]) as u32 & 0x3FFF;
    let rest = &d[10..];
    if first > rest.len() {
        return Err(ImagingError::format("VP8 first partition runs past the chunk").at(at));
    }
    let mut br = Bool::new(&rest[..first], at + 10);
    br.flag(); // colour space (reserved)
    br.flag(); // clamping type (we always clamp)
               // segments (absolute values by default, all zero, as libwebp starts)
    let mut use_seg = false;
    let mut map = None;
    let mut absolute = true;
    let mut seg_q = [0i32; 4];
    let mut seg_f = [0i32; 4];
    if br.flag() {
        use_seg = true;
        let update_map = br.flag();
        if br.flag() {
            absolute = br.flag();
            for q in &mut seg_q {
                *q = if br.flag() { br.signed_lit(7) } else { 0 };
            }
            for f in &mut seg_f {
                *f = if br.flag() { br.signed_lit(6) } else { 0 };
            }
        }
        if update_map {
            let mut p = [255u8; 3];
            for v in &mut p {
                if br.flag() {
                    *v = br.lit(8) as u8;
                }
            }
            map = Some(p);
        }
    }
    if br.eof {
        return Err(ImagingError::format("VP8 segment header ends early").at(br.offset()));
    }
    // loop filter
    let simple = br.flag();
    let level = br.lit(6) as i32;
    let sharpness = br.lit(3) as i32;
    let mut ref_delta = [0i32; 4];
    let mut mode_delta = [0i32; 4];
    let use_deltas = br.flag();
    if use_deltas && br.flag() {
        for r in ref_delta.iter_mut().chain(mode_delta.iter_mut()) {
            if br.flag() {
                *r = br.signed_lit(6);
            }
        }
    }
    let filter_type = if level == 0 {
        0
    } else if simple {
        1
    } else {
        2
    };
    if br.eof {
        return Err(ImagingError::format("VP8 filter header ends early").at(br.offset()));
    }
    // token partitions
    let n = 1usize << br.lit(2);
    let data = &rest[first..];
    let data_at = at + 10 + first as u64;
    if data.len() < 3 * (n - 1) {
        return Err(ImagingError::format("VP8 partition sizes run past the chunk").at(data_at));
    }
    let mut parts = Vec::with_capacity(n);
    let mut start = 3 * (n - 1);
    for p in 0..n - 1 {
        let s = &data[3 * p..];
        let mut size = s[0] as usize | (s[1] as usize) << 8 | (s[2] as usize) << 16;
        let left = data.len() - start;
        if size > left {
            let e = ImagingError::format(format!("VP8 partition {} runs past the chunk", p + 1));
            soft(strict, warnings, e.at(data_at + 3 * p as u64))?;
            size = left;
        }
        parts.push(Bool::new(&data[start..start + size], data_at + start as u64));
        start += size;
    }
    if start >= data.len() {
        return Err(ImagingError::format("VP8 last partition is empty or missing").at(data_at + start as u64));
    }
    parts.push(Bool::new(&data[start..], data_at + start as u64));
    // quantizers
    let base = br.lit(7) as i32;
    let mut delta = [0i32; 5];
    for v in &mut delta {
        *v = if br.flag() { br.signed_lit(4) } else { 0 };
    }
    let [dy1_dc, dy2_dc, dy2_ac, duv_dc, duv_ac] = delta;
    let mut dq = [Dq::default(); 4];
    for (s, m) in dq.iter_mut().enumerate() {
        let q = if use_seg { seg_q[s] + if absolute { 0 } else { base } } else { base };
        m.y1 = [DC_TABLE[clip(q + dy1_dc, 127)] as i32, AC_TABLE[clip(q, 127)] as i32];
        let y2ac = (AC_TABLE[clip(q + dy2_ac, 127)] as i32 * 101581) >> 16;
        m.y2 = [DC_TABLE[clip(q + dy2_dc, 127)] as i32 * 2, y2ac.max(8)];
        m.uv = [DC_TABLE[clip(q + duv_dc, 117)] as i32, AC_TABLE[clip(q + duv_ac, 127)] as i32];
    }
    br.flag(); // refresh entropy probabilities (ignored, one frame only)
    let mut probs = COEF_PROBS;
    for (t, pt) in probs.iter_mut().enumerate() {
        for (b, pb) in pt.iter_mut().enumerate() {
            for (c, pc) in pb.iter_mut().enumerate() {
                for (i, p) in pc.iter_mut().enumerate() {
                    if br.bit(COEF_UPDATE[t][b][c][i]) {
                        *p = br.lit(8) as u8;
                    }
                }
            }
        }
    }
    let skip_prob = if br.flag() { Some(br.lit(8) as u8) } else { None };
    // filter strengths (libwebp's: no filtering at all when the frame level is 0)
    let mut filter = [[FInfo::default(); 2]; 4];
    if filter_type > 0 {
        for (s, fs) in filter.iter_mut().enumerate() {
            let base_level = if use_seg { seg_f[s] + if absolute { 0 } else { level } } else { level };
            for (i4, info) in fs.iter_mut().enumerate() {
                let mut l = base_level;
                if use_deltas {
                    l += ref_delta[0];
                    if i4 == 1 {
                        l += mode_delta[0];
                    }
                }
                *info = filter_info(l.clamp(0, 63), sharpness, i4 == 1);
            }
        }
    }
    let h = Header { width, height, map, dq, filter, filter_type, probs, skip_prob };
    Ok((h, br, parts))
}

/// A macroblock's filter parameters at level `l` (0 to 63; 0 is not filtered) and `sharpness`, for a 4x4 (`i4`,
/// inner edges always filtered) or 16x16 macroblock.
pub(crate) fn filter_info(l: i32, sharpness: i32, i4: bool) -> FInfo {
    if l <= 0 {
        return FInfo::default();
    }
    let mut il = l;
    if sharpness > 0 {
        il >>= if sharpness > 4 { 2 } else { 1 };
        il = il.min(9 - sharpness);
    }
    let il = il.max(1);
    FInfo {
        limit: (2 * l + il) as u8,
        ilevel: il as u8,
        hev: if l >= 40 {
            2
        } else if l >= 15 {
            1
        } else {
            0
        },
        inner: i4,
    }
}

/// Allocates `n` zero bytes.
pub(crate) fn alloc(n: usize, at: u64) -> Result<Vec<u8>, ImagingError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the image").at(at))?;
    v.resize(n, 0);
    Ok(v)
}

/// A VP8 key frame being decoded macroblock row by macroblock row (the payload of a `VP8 ` chunk, starting at
/// byte `at` of the file).
pub(crate) struct Frame<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) mbw: usize,
    pub(crate) mbh: usize,
    /// The luma and chroma strides.
    pub(crate) ys: usize,
    pub(crate) uvs: usize,
    /// 0 no loop filter, 1 simple, 2 normal.
    pub(crate) filter_type: u8,
    at: u64,
    br: Bool<'a>,
    parts: Vec<Bool<'a>>,
    dec: Dec,
    /// The reconstruction's state, when the frame reconstructs its own rows ([`Frame::row`]).
    rec: Recon,
}

impl<'a> Frame<'a> {
    /// Reads the frame's headers and checks its size against `limits`.
    pub(crate) fn open(
        d: &'a [u8],
        at: u64,
        limits: &Limits,
        strict: bool,
        warnings: &mut Vec<ImagingError>,
    ) -> Result<Frame<'a>, ImagingError> {
        let (hd, br, parts) = headers(d, at, strict, warnings)?;
        let (width, height) = (hd.width, hd.height);
        if width == 0 || height == 0 {
            return Err(ImagingError::format("VP8 image has no pixels").at(at + 6));
        }
        limits.check(width as u64, height as u64).map_err(|e| e.at(at + 6))?;
        let mbw = width.div_ceil(16) as usize;
        let mbh = height.div_ceil(16) as usize;
        let (ys, uvs) = (mbw * 16, mbw * 8);
        let filter_type = hd.filter_type;
        let dec = Dec { hd, intra_t: vec![DC_PRED; 4 * mbw], nz_t: vec![Nz::default(); mbw] };
        let rec = Recon::new(mbw);
        Ok(Frame { width, height, mbw, mbh, ys, uvs, filter_type, at, br, parts, dec, rec })
    }

    /// The reconstruction's state for a frame whose rows are reconstructed elsewhere ([`Recon::row`]).
    pub(crate) fn recon(&self) -> Recon {
        Recon::new(self.mbw)
    }

    /// A buffer for one row's modes and coefficients ([`Frame::read`]).
    pub(crate) fn new_tokens(&self) -> Result<Tokens, ImagingError> {
        let mut coeffs = Vec::new();
        coeffs
            .try_reserve_exact(self.mbw)
            .map_err(|_| ImagingError::limit("not enough memory for the image").at(self.at))?;
        coeffs.resize(self.mbw, [0i16; 384]);
        Ok(Tokens {
            mbs: vec![Mb::default(); self.mbw],
            codes: vec![(0, 0); self.mbw],
            coeffs,
            finfo: vec![FInfo::default(); self.mbw],
        })
    }

    /// Reads the modes and tokens of macroblock row `mby` (rows are read in order) into `t`, whose coefficients
    /// must be all zero ([`Recon::row`] leaves them so). On damage it returns the error that stopped it; the rows
    /// before are whole.
    pub(crate) fn read(&mut self, mby: usize, t: &mut Tokens) -> Result<(), ImagingError> {
        self.dec.modes_row(&mut self.br, &mut t.mbs);
        if self.br.eof {
            return Err(ImagingError::format("VP8 first partition ends early").at(self.br.offset()));
        }
        let n = self.parts.len();
        let tb = &mut self.parts[mby & (n - 1)];
        if !self.dec.tokens_row(tb, t) {
            return Err(ImagingError::format("VP8 token partition ends early").at(tb.offset()));
        }
        Ok(())
    }

    /// A row buffer for [`Frame::row`] (all zeros).
    pub(crate) fn new_row(&self) -> Result<MbRow, ImagingError> {
        MbRow::alloc(self.mbw, self.at)
    }

    /// Reads and reconstructs macroblock row `mby` (rows in order) into `out`, not filtered, with `t` as the
    /// tokens' buffer ([`Frame::read`], then [`Recon::row`]).
    pub(crate) fn row(&mut self, mby: usize, t: &mut Tokens, out: &mut MbRow) -> Result<(), ImagingError> {
        self.read(mby, t)?;
        self.rec.row(mby, t, out);
        Ok(())
    }
}

/// One macroblock row's modes, coefficients (dequantized, with the transform codes of its blocks) and filter
/// parameters, read ahead of its reconstruction.
pub(crate) struct Tokens {
    mbs: Vec<Mb>,
    /// The luma and chroma transform codes ([`Dec::residuals`]).
    codes: Vec<(u32, u32)>,
    coeffs: Vec<[i16; 384]>,
    finfo: Vec<FInfo>,
}

/// Loop-filters a reconstructed macroblock row `cur` of a frame with filter type `filter_type`, together with the
/// bottom of `prev`, the row above it (none for the first row). Rows are filtered in order: the row above must be
/// filtered already, and its bottom rows are final only once `cur` is.
pub(crate) fn filter(filter_type: u8, (ys, uvs): (usize, usize), prev: Option<&mut MbRow>, cur: &mut MbRow) {
    if filter_type > 0 {
        vp8_filter::mb_row(filter_type, (ys, uvs), prev, cur);
    }
}

/// Decodes a VP8 key frame into whole planes, one thread. Damage in the macroblock data is returned in
/// [`Planes::damage`] with the rows before it.
#[cfg(test)]
pub(crate) fn decode(
    d: &[u8],
    at: u64,
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<Planes, ImagingError> {
    let mut f = Frame::open(d, at, limits, strict, warnings)?;
    let (mut y, mut u, mut v) = (Vec::new(), Vec::new(), Vec::new());
    let mut prev: Option<MbRow> = None;
    let mut damage = None;
    let mut t = f.new_tokens()?;
    for mby in 0..f.mbh {
        let mut r = f.new_row()?;
        if let Err(e) = f.row(mby, &mut t, &mut r) {
            damage = Some(e);
            break;
        }
        filter(f.filter_type, (f.ys, f.uvs), prev.as_mut(), &mut r);
        if let Some(p) = prev.replace(r) {
            y.extend_from_slice(&p.y);
            u.extend_from_slice(&p.u);
            v.extend_from_slice(&p.v);
        }
    }
    if let Some(p) = prev {
        y.extend_from_slice(&p.y);
        u.extend_from_slice(&p.u);
        v.extend_from_slice(&p.v);
    }
    Ok(Planes { width: f.width, height: f.height, y, u, v, damage })
}

/// The work buffers' stride.
pub(crate) const BPS: usize = 32;
/// Where the work buffers' (0, 0) is: one row and eight columns in.
pub(crate) const ORG: usize = BPS + 8;

/// The reader's state between macroblocks: the headers and the contexts along the row above.
struct Dec {
    hd: Header,
    /// The 4x4 modes along the bottom of the row above (16x16 modes count as their 4x4 twins).
    intra_t: Vec<u8>,
    nz_t: Vec<Nz>,
}

/// The reconstruction's state between macroblocks.
pub(crate) struct Recon {
    mbw: usize,
    /// The unfiltered bottom rows of the macroblock row above.
    top_y: Vec<u8>,
    top_u: Vec<u8>,
    top_v: Vec<u8>,
    /// Work buffers: a macroblock with the row above and four columns left of it.
    wy: [u8; BPS * 17],
    wu: [u8; BPS * 9],
    wv: [u8; BPS * 9],
}

impl Dec {
    /// Reads the modes of one macroblock row from partition 0.
    fn modes_row(&mut self, br: &mut Bool, mbs: &mut [Mb]) {
        let mut left = [DC_PRED; 4];
        for (x, mb) in mbs.iter_mut().enumerate() {
            let top = &mut self.intra_t[4 * x..4 * x + 4];
            mb.seg = match self.hd.map {
                Some(p) => {
                    if !br.bit(p[0]) {
                        br.bit(p[1]) as u8
                    } else {
                        br.bit(p[2]) as u8 + 2
                    }
                }
                None => 0,
            };
            mb.skip = match self.hd.skip_prob {
                Some(p) => br.bit(p),
                None => false,
            };
            mb.i4 = !br.bit(145);
            if !mb.i4 {
                let m = if br.bit(156) {
                    if br.bit(128) {
                        TM_PRED
                    } else {
                        H_PRED
                    }
                } else if br.bit(163) {
                    V_PRED
                } else {
                    DC_PRED
                };
                mb.modes[0] = m;
                top.fill(m);
                left.fill(m);
            } else {
                for (r, l) in left.iter_mut().enumerate() {
                    let mut m = *l;
                    for (c, t) in top.iter_mut().enumerate() {
                        let p = &BMODE_PROBS[*t as usize][m as usize];
                        m = if !br.bit(p[0]) {
                            0
                        } else if !br.bit(p[1]) {
                            1
                        } else if !br.bit(p[2]) {
                            2
                        } else if !br.bit(p[3]) {
                            if !br.bit(p[4]) {
                                3
                            } else if !br.bit(p[5]) {
                                4
                            } else {
                                5
                            }
                        } else if !br.bit(p[6]) {
                            6
                        } else if !br.bit(p[7]) {
                            7
                        } else if !br.bit(p[8]) {
                            8
                        } else {
                            9
                        };
                        *t = m;
                        mb.modes[4 * r + c] = m;
                    }
                    *l = m;
                }
            }
            mb.uv = if !br.bit(142) {
                DC_PRED
            } else if !br.bit(114) {
                V_PRED
            } else if br.bit(183) {
                TM_PRED
            } else {
                H_PRED
            };
        }
    }

    /// Reads the tokens of one macroblock row into `t` (its modes read already); false when the partition ran out.
    fn tokens_row(&mut self, tb: &mut Bool, t: &mut Tokens) -> bool {
        let mut nz_l = Nz::default();
        let Tokens { mbs, codes, coeffs, finfo } = t;
        for (mbx, ((mb, code), (c, fi))) in
            mbs.iter().zip(codes.iter_mut()).zip(coeffs.iter_mut().zip(finfo)).enumerate()
        {
            let skip = match self.hd.skip_prob {
                Some(_) => mb.skip,
                None => false,
            };
            let (nzy, nzuv) = if !skip {
                self.residuals(tb, mb, mbx, &mut nz_l, c)
            } else {
                nz_l.y = [false; 4];
                nz_l.u = [false; 2];
                nz_l.v = [false; 2];
                let t = &mut self.nz_t[mbx];
                t.y = [false; 4];
                t.u = [false; 2];
                t.v = [false; 2];
                if !mb.i4 {
                    nz_l.dc = false;
                    t.dc = false;
                }
                (0, 0)
            };
            if tb.eof {
                return false;
            }
            *code = (nzy, nzuv);
            if self.hd.filter_type > 0 {
                let mut f = self.hd.filter[mb.seg as usize][mb.i4 as usize];
                f.inner |= (nzy | nzuv) != 0;
                *fi = f;
            }
        }
        true
    }

    /// Reads one macroblock's coefficients (dequantized, the WHT undone into the luma DCs); returns the
    /// transform codes of the 16 luma and the 8 chroma blocks, two bits each (3 full, 2 three coefficients, 1 DC
    /// only, 0 nothing), the first block in the top bits.
    fn residuals(&mut self, tb: &mut Bool, mb: &Mb, mbx: usize, nz_l: &mut Nz, out: &mut [i16; 384]) -> (u32, u32) {
        let probs = &self.hd.probs;
        let q = &self.hd.dq[mb.seg as usize];
        let t = &mut self.nz_t[mbx];
        // `out` is all zeros here: the caller clears the blocks it used (4j2a)
        debug_assert!(out.iter().all(|&v| v == 0));
        let (first, ac) = if !mb.i4 {
            let mut dc = [0i16; 16];
            let ctx = t.dc as usize + nz_l.dc as usize;
            let nz = coeffs(tb, &probs[1], ctx, q.y2, 0, &mut dc);
            t.dc = nz > 0;
            nz_l.dc = nz > 0;
            if nz > 1 {
                wht(&dc, out);
            } else {
                let dc0 = ((dc[0] as i32 + 3) >> 3) as i16;
                for b in 0..16 {
                    out[16 * b] = dc0;
                }
            }
            (1, &probs[0])
        } else {
            (0, &probs[3])
        };
        let mut nzy = 0u32;
        for r in 0..4 {
            let mut l = nz_l.y[r];
            for c in 0..4 {
                let ctx = l as usize + t.y[c] as usize;
                let blk: &mut [i16; 16] = (&mut out[(4 * r + c) * 16..(4 * r + c + 1) * 16]).try_into().unwrap();
                let nz = coeffs(tb, ac, ctx, q.y1, first, blk);
                l = nz > first;
                t.y[c] = l;
                nzy = (nzy << 2) | code(nz, blk[0] != 0);
            }
            nz_l.y[r] = l;
        }
        let mut nzuv = 0u32;
        for (ch, (tc, lc)) in [(&mut t.u, &mut nz_l.u), (&mut t.v, &mut nz_l.v)].into_iter().enumerate() {
            for (r, lr) in lc.iter_mut().enumerate() {
                let mut l = *lr;
                for (c, tcc) in tc.iter_mut().enumerate() {
                    let ctx = l as usize + *tcc as usize;
                    let i = 16 + 4 * ch + 2 * r + c;
                    let blk: &mut [i16; 16] = (&mut out[i * 16..(i + 1) * 16]).try_into().unwrap();
                    let nz = coeffs(tb, &probs[2], ctx, q.uv, 0, blk);
                    l = nz > 0;
                    *tcc = l;
                    nzuv = (nzuv << 2) | code(nz, blk[0] != 0);
                }
                *lr = l;
            }
        }
        (nzy, nzuv)
    }
}

impl Recon {
    fn new(mbw: usize) -> Recon {
        Recon {
            mbw,
            top_y: vec![0; mbw * 16],
            top_u: vec![0; mbw * 8],
            top_v: vec![0; mbw * 8],
            wy: [0; BPS * 17],
            wu: [0; BPS * 9],
            wv: [0; BPS * 9],
        }
    }

    /// Reconstructs macroblock row `mby` (rows in order) from its tokens `t` into `out` (not filtered), and leaves
    /// `t`'s coefficients all zero again.
    pub(crate) fn row(&mut self, mby: usize, t: &mut Tokens, out: &mut MbRow) {
        let (ys, uvs) = (16 * self.mbw, 8 * self.mbw);
        // the left edge of the row
        for j in 0..16 {
            self.wy[ORG + j * BPS - 1] = 129;
        }
        for j in 0..8 {
            self.wu[ORG + j * BPS - 1] = 129;
            self.wv[ORG + j * BPS - 1] = 129;
        }
        if mby > 0 {
            self.wy[ORG - BPS - 1] = 129;
            self.wu[ORG - BPS - 1] = 129;
            self.wv[ORG - BPS - 1] = 129;
        } else {
            self.wy[ORG - BPS - 1..ORG - BPS + 20].fill(127);
            self.wu[ORG - BPS - 1..ORG - BPS + 8].fill(127);
            self.wv[ORG - BPS - 1..ORG - BPS + 8].fill(127);
        }
        out.finfo.copy_from_slice(&t.finfo);
        for (mbx, (mb, (&(nzy, nzuv), coeffs))) in t.mbs.iter().zip(t.codes.iter().zip(t.coeffs.iter_mut())).enumerate()
        {
            self.reconstruct(mb, mbx, mby, nzy, nzuv, coeffs);
            // back to all zeros for the next row: only blocks with a code hold anything
            for n in 0..16 {
                if code_at(nzy, n) != 0 {
                    coeffs[n * 16..n * 16 + 16].fill(0);
                }
            }
            for n in 0..8 {
                if code_at(nzuv << 16, n) != 0 {
                    coeffs[(16 + n) * 16..(17 + n) * 16].fill(0);
                }
            }
            // out to the planes
            for j in 0..16 {
                let o = j * ys + mbx * 16;
                out.y[o..o + 16].copy_from_slice(&self.wy[ORG + j * BPS..ORG + j * BPS + 16]);
            }
            for j in 0..8 {
                let o = j * uvs + mbx * 8;
                out.u[o..o + 8].copy_from_slice(&self.wu[ORG + j * BPS..ORG + j * BPS + 8]);
                out.v[o..o + 8].copy_from_slice(&self.wv[ORG + j * BPS..ORG + j * BPS + 8]);
            }
        }
    }

    /// Predicts and reconstructs one macroblock into the work buffers, then keeps its bottom rows for the row
    /// below.
    fn reconstruct(&mut self, mb: &Mb, mbx: usize, mby: usize, nzy: u32, nzuv: u32, coeffs: &[i16; 384]) {
        let (wy, wu, wv) = (&mut self.wy, &mut self.wu, &mut self.wv);
        if mbx > 0 {
            for j in 0..17 {
                let o = ORG + j * BPS - BPS;
                wy.copy_within(o + 12..o + 16, o - 4);
            }
            for j in 0..9 {
                let o = ORG + j * BPS - BPS;
                wu.copy_within(o + 4..o + 8, o - 4);
                wv.copy_within(o + 4..o + 8, o - 4);
            }
        }
        if mby > 0 {
            wy[ORG - BPS..ORG - BPS + 16].copy_from_slice(&self.top_y[mbx * 16..mbx * 16 + 16]);
            wu[ORG - BPS..ORG - BPS + 8].copy_from_slice(&self.top_u[mbx * 8..mbx * 8 + 8]);
            wv[ORG - BPS..ORG - BPS + 8].copy_from_slice(&self.top_v[mbx * 8..mbx * 8 + 8]);
        }
        if mb.i4 {
            let tr = ORG - BPS + 16;
            if mby > 0 {
                if mbx + 1 >= self.mbw {
                    let p = self.top_y[mbx * 16 + 15];
                    wy[tr..tr + 4].fill(p);
                } else {
                    wy[tr..tr + 4].copy_from_slice(&self.top_y[mbx * 16 + 16..mbx * 16 + 20]);
                }
            }
            for k in 1..4 {
                wy.copy_within(tr..tr + 4, tr + 4 * k * BPS);
            }
            for n in 0..16 {
                let o = ORG + (n >> 2) * 4 * BPS + (n & 3) * 4;
                pred4(wy, o, mb.modes[n]);
                transform(code_at(nzy, n), &coeffs[n * 16..n * 16 + 16], wy, o);
            }
        } else {
            pred16(wy, ORG, edge_mode(mbx, mby, mb.modes[0]));
            if nzy != 0 {
                for n in 0..16 {
                    let o = ORG + (n >> 2) * 4 * BPS + (n & 3) * 4;
                    transform(code_at(nzy, n), &coeffs[n * 16..n * 16 + 16], wy, o);
                }
            }
        }
        let m = edge_mode(mbx, mby, mb.uv);
        pred8(wu, ORG, m);
        pred8(wv, ORG, m);
        for n in 0..8 {
            let w: &mut [u8; BPS * 9] = if n < 4 { &mut *wu } else { &mut *wv };
            let o = ORG + ((n >> 1) & 1) * 4 * BPS + (n & 1) * 4;
            transform(code_at(nzuv << 16, n), &coeffs[(16 + n) * 16..(17 + n) * 16], w, o);
        }
        self.top_y[mbx * 16..mbx * 16 + 16].copy_from_slice(&wy[ORG + 15 * BPS..ORG + 15 * BPS + 16]);
        self.top_u[mbx * 8..mbx * 8 + 8].copy_from_slice(&wu[ORG + 7 * BPS..ORG + 7 * BPS + 8]);
        self.top_v[mbx * 8..mbx * 8 + 8].copy_from_slice(&wv[ORG + 7 * BPS..ORG + 7 * BPS + 8]);
    }
}

/// A block's transform code from the count of coefficients read and whether its DC is non-zero.
pub(crate) fn code(nz: usize, dc: bool) -> u32 {
    if nz > 3 {
        3
    } else if nz > 1 {
        2
    } else {
        dc as u32
    }
}

/// The code of block `n` (of 16) in `bits`.
fn code_at(bits: u32, n: usize) -> u32 {
    (bits >> (30 - 2 * n)) & 3
}

/// The DC mode's variant at the image's top and left edges.
pub(crate) fn edge_mode(mbx: usize, mby: usize, m: u8) -> u8 {
    if m != DC_PRED {
        m
    } else {
        match (mbx == 0, mby == 0) {
            (false, false) => DC_PRED,
            (false, true) => 4, // no top
            (true, false) => 5, // no left
            (true, true) => 6,  // neither
        }
    }
}

/// Reads one block's tokens from position `n` (dequantized, in raster order); returns the position after the
/// last one read.
#[inline]
fn coeffs(br: &mut Bool, prob: &[[[u8; 11]; 3]; 8], ctx: usize, dq: [i32; 2], n: usize, out: &mut [i16; 16]) -> usize {
    // the reader in a local, so its state stays in registers through the block (4j2a)
    let mut b = br.clone();
    let n = coeffs_in(&mut b, prob, ctx, dq, n, out);
    *br = b;
    n
}

#[inline(always)]
fn coeffs_in(
    br: &mut Bool,
    prob: &[[[u8; 11]; 3]; 8],
    ctx: usize,
    dq: [i32; 2],
    mut n: usize,
    out: &mut [i16; 16],
) -> usize {
    let mut p = &prob[BANDS[n]][ctx];
    while n < 16 {
        if !br.bit(p[0]) {
            return n;
        }
        while !br.bit(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &prob[BANDS[n]][0];
        }
        let next = &prob[BANDS[n + 1]];
        let v = if !br.bit(p[2]) {
            p = &next[1];
            1
        } else {
            let v = large(br, p);
            p = &next[2];
            v
        };
        out[ZIGZAG[n]] = br.signed(v).wrapping_mul(dq[(n > 0) as usize]) as i16;
        n += 1;
    }
    16
}

/// A token's value of 2 or more.
#[inline(always)]
fn large(br: &mut Bool, p: &[u8; 11]) -> i32 {
    if !br.bit(p[3]) {
        if !br.bit(p[4]) {
            2
        } else {
            3 + br.bit(p[5]) as i32
        }
    } else if !br.bit(p[6]) {
        if !br.bit(p[7]) {
            5 + br.bit(159) as i32
        } else {
            7 + 2 * br.bit(165) as i32 + br.bit(145) as i32
        }
    } else {
        let b1 = br.bit(p[8]) as usize;
        let b0 = br.bit(p[9 + b1]) as usize;
        let cat = 2 * b1 + b0;
        let mut v = 0i32;
        for &q in CATS[cat] {
            v = 2 * v + br.bit(q) as i32;
        }
        v + 3 + (8 << cat)
    }
}

/// The inverse Walsh-Hadamard transform of the luma DCs into the first coefficient of each block.
pub(crate) fn wht(inp: &[i16; 16], out: &mut [i16; 384]) {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let a0 = inp[i] as i32 + inp[12 + i] as i32;
        let a1 = inp[4 + i] as i32 + inp[8 + i] as i32;
        let a2 = inp[4 + i] as i32 - inp[8 + i] as i32;
        let a3 = inp[i] as i32 - inp[12 + i] as i32;
        t[i] = a0 + a1;
        t[8 + i] = a0 - a1;
        t[4 + i] = a3 + a2;
        t[12 + i] = a3 - a2;
    }
    for i in 0..4 {
        let dc = t[4 * i] + 3;
        let a0 = dc + t[3 + 4 * i];
        let a1 = t[1 + 4 * i] + t[2 + 4 * i];
        let a2 = t[1 + 4 * i] - t[2 + 4 * i];
        let a3 = dc - t[3 + 4 * i];
        let o = 64 * i;
        out[o] = ((a0 + a1) >> 3) as i16;
        out[o + 16] = ((a3 + a2) >> 3) as i16;
        out[o + 32] = ((a0 - a1) >> 3) as i16;
        out[o + 48] = ((a3 - a2) >> 3) as i16;
    }
}

#[inline(always)]
fn clip8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

// The transform's arithmetic wraps as 32-bit C does: coefficients that wrapped to 16 bits can overflow it.

fn mul1(a: i32) -> i32 {
    (a.wrapping_mul(20091) >> 16).wrapping_add(a)
}

fn mul2(a: i32) -> i32 {
    a.wrapping_mul(35468) >> 16
}

/// Adds the inverse DCT of `c` to the 4x4 block at `o` (`code` from [`code`]).
pub(crate) fn transform(code: u32, c: &[i16], w: &mut [u8], o: usize) {
    match code {
        0 => {}
        1 => {
            let dc = (c[0] as i32 + 4) >> 3;
            for j in 0..4 {
                let row: &mut [u8; 4] = (&mut w[o + j * BPS..o + j * BPS + 4]).try_into().unwrap();
                for p in row {
                    *p = clip8(*p as i32 + dc);
                }
            }
        }
        2 => idct::<true>(c, w, o),
        _ => idct::<false>(c, w, o),
    }
}

/// The inverse DCT added to the prediction; `AC3`: only coefficients 0, 1 and 4 can be nonzero (libwebp's
/// `TransformAC3`), the others read as the zeros they are (4j2a).
#[inline(always)]
fn idct<const AC3: bool>(c: &[i16], w: &mut [u8], o: usize) {
    let get = |k: usize| if AC3 && !matches!(k, 0 | 1 | 4) { 0 } else { c[k] as i32 };
    let mut t = [0i32; 16];
    for i in 0..4 {
        let (c0, c4, c8, c12) = (get(i), get(4 + i), get(8 + i), get(12 + i));
        let a = c0 + c8;
        let b = c0 - c8;
        let cc = mul2(c4).wrapping_sub(mul1(c12));
        let d = mul1(c4).wrapping_add(mul2(c12));
        t[4 * i] = a.wrapping_add(d);
        t[4 * i + 1] = b.wrapping_add(cc);
        t[4 * i + 2] = b.wrapping_sub(cc);
        t[4 * i + 3] = a.wrapping_sub(d);
    }
    for i in 0..4 {
        let dc = t[i].wrapping_add(4);
        let a = dc.wrapping_add(t[8 + i]);
        let b = dc.wrapping_sub(t[8 + i]);
        let cc = mul2(t[4 + i]).wrapping_sub(mul1(t[12 + i]));
        let d = mul1(t[4 + i]).wrapping_add(mul2(t[12 + i]));
        let r = o + i * BPS;
        let row: &mut [u8; 4] = (&mut w[r..r + 4]).try_into().unwrap();
        let xs = [a.wrapping_add(d), b.wrapping_add(cc), b.wrapping_sub(cc), a.wrapping_sub(d)];
        for (p, x) in row.iter_mut().zip(xs) {
            *p = clip8((*p as i32).wrapping_add(x >> 3));
        }
    }
}

fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((a as u32 + 2 * b as u32 + c as u32 + 2) >> 2) as u8
}

fn avg2(a: u8, b: u8) -> u8 {
    ((a as u32 + b as u32 + 1) >> 1) as u8
}

/// True motion over a `size` block at `o`.
fn true_motion(w: &mut [u8], o: usize, size: usize) {
    let tl = w[o - BPS - 1] as i32;
    for j in 0..size {
        let l = w[o + j * BPS - 1] as i32 - tl;
        for i in 0..size {
            w[o + j * BPS + i] = clip8(w[o - BPS + i] as i32 + l);
        }
    }
}

fn fill(w: &mut [u8], o: usize, size: usize, v: u8) {
    for j in 0..size {
        w[o + j * BPS..o + j * BPS + size].fill(v);
    }
}

/// Predicts a 16x16 luma block (DC variants: 4 no top, 5 no left, 6 neither).
pub(crate) fn pred16(w: &mut [u8], o: usize, m: u8) {
    pred_n(w, o, m, 16, 5);
}

/// Predicts an 8x8 chroma block.
pub(crate) fn pred8(w: &mut [u8], o: usize, m: u8) {
    pred_n(w, o, m, 8, 4);
}

fn pred_n(w: &mut [u8], o: usize, m: u8, n: usize, log: u32) {
    let top = |w: &[u8]| (0..n).map(|i| w[o - BPS + i] as u32).sum::<u32>();
    let left = |w: &[u8]| (0..n).map(|j| w[o + j * BPS - 1] as u32).sum::<u32>();
    match m {
        DC_PRED => {
            let dc = (top(w) + left(w) + (1 << (log - 1))) >> log;
            fill(w, o, n, dc as u8);
        }
        TM_PRED => true_motion(w, o, n),
        V_PRED => {
            for j in 0..n {
                w.copy_within(o - BPS..o - BPS + n, o + j * BPS);
            }
        }
        H_PRED => {
            for j in 0..n {
                let l = w[o + j * BPS - 1];
                w[o + j * BPS..o + j * BPS + n].fill(l);
            }
        }
        4 => {
            let dc = (left(w) + (1 << (log - 2))) >> (log - 1);
            fill(w, o, n, dc as u8);
        }
        5 => {
            let dc = (top(w) + (1 << (log - 2))) >> (log - 1);
            fill(w, o, n, dc as u8);
        }
        _ => fill(w, o, n, 0x80),
    }
}

/// Predicts a 4x4 luma block with sub-block mode `m`.
fn pred4(w: &mut [u8], o: usize, m: u8) {
    if m == 1 {
        return true_motion(w, o, 4);
    }
    let px = pred4_px(w, o, m);
    for (yy, row) in px.iter().enumerate() {
        w[o + yy * BPS..o + yy * BPS + 4].copy_from_slice(row);
    }
}

/// The 4x4 prediction of sub-block mode `m` at `o`, as rows.
pub(crate) fn pred4_px(w: &[u8], o: usize, m: u8) -> [[u8; 4]; 4] {
    let t = |i: isize| w[(o as isize - BPS as isize + i) as usize];
    let l = |j: usize| w[o + j * BPS - 1];
    let (x, a, b, c, d) = (t(-1), t(0), t(1), t(2), t(3));
    let (e, f, g, h) = (t(4), t(5), t(6), t(7));
    let (i, j, k, ll) = (l(0), l(1), l(2), l(3));
    let mut px = [[0u8; 4]; 4]; // [y][x]
    match m {
        0 => {
            let mut dc = 4u32;
            for n in 0..4 {
                dc += t(n) as u32 + l(n as usize) as u32;
            }
            px = [[(dc >> 3) as u8; 4]; 4];
        }
        1 => {
            let tl = x as i32;
            for (yy, row) in px.iter_mut().enumerate() {
                let d = l(yy) as i32 - tl;
                for (xx, p) in row.iter_mut().enumerate() {
                    *p = clip8(t(xx as isize) as i32 + d);
                }
            }
        }
        2 => {
            let r = [avg3(x, a, b), avg3(a, b, c), avg3(b, c, d), avg3(c, d, e)];
            px = [r; 4];
        }
        3 => {
            let r = [avg3(x, i, j), avg3(i, j, k), avg3(j, k, ll), avg3(k, ll, ll)];
            for (row, v) in px.iter_mut().zip(r) {
                *row = [v; 4];
            }
        }
        4 => {
            // down-right: along the diagonals x - y
            let s = [
                avg3(j, k, ll),
                avg3(i, j, k),
                avg3(x, i, j),
                avg3(a, x, i),
                avg3(b, a, x),
                avg3(c, b, a),
                avg3(d, c, b),
            ];
            for (yy, row) in px.iter_mut().enumerate() {
                for (xx, p) in row.iter_mut().enumerate() {
                    *p = s[3 + xx - yy];
                }
            }
        }
        5 => {
            // vertical-right
            px[0] = [avg2(x, a), avg2(a, b), avg2(b, c), avg2(c, d)];
            px[2][1] = px[0][0];
            px[2][2] = px[0][1];
            px[2][3] = px[0][2];
            px[3][0] = avg3(k, j, i);
            px[2][0] = avg3(j, i, x);
            px[1][0] = avg3(i, x, a);
            px[3][1] = px[1][0];
            px[1][1] = avg3(x, a, b);
            px[3][2] = px[1][1];
            px[1][2] = avg3(a, b, c);
            px[3][3] = px[1][2];
            px[1][3] = avg3(b, c, d);
        }
        6 => {
            // down-left: along the anti-diagonals x + y
            let s = [
                avg3(a, b, c),
                avg3(b, c, d),
                avg3(c, d, e),
                avg3(d, e, f),
                avg3(e, f, g),
                avg3(f, g, h),
                avg3(g, h, h),
            ];
            for (yy, row) in px.iter_mut().enumerate() {
                for (xx, p) in row.iter_mut().enumerate() {
                    *p = s[xx + yy];
                }
            }
        }
        7 => {
            // vertical-left
            px[0] = [avg2(a, b), avg2(b, c), avg2(c, d), avg2(d, e)];
            px[2] = [avg2(b, c), avg2(c, d), avg2(d, e), avg3(e, f, g)];
            px[1] = [avg3(a, b, c), avg3(b, c, d), avg3(c, d, e), avg3(d, e, f)];
            px[3] = [avg3(b, c, d), avg3(c, d, e), avg3(d, e, f), avg3(f, g, h)];
        }
        8 => {
            // horizontal-down
            px[0][0] = avg2(i, x);
            px[1][2] = px[0][0];
            px[1][0] = avg2(j, i);
            px[2][2] = px[1][0];
            px[2][0] = avg2(k, j);
            px[3][2] = px[2][0];
            px[3][0] = avg2(ll, k);
            px[0][3] = avg3(a, b, c);
            px[0][2] = avg3(x, a, b);
            px[0][1] = avg3(i, x, a);
            px[1][3] = px[0][1];
            px[1][1] = avg3(j, i, x);
            px[2][3] = px[1][1];
            px[2][1] = avg3(k, j, i);
            px[3][3] = px[2][1];
            px[3][1] = avg3(ll, k, j);
        }
        _ => {
            // horizontal-up
            px[0][0] = avg2(i, j);
            px[0][2] = avg2(j, k);
            px[1][0] = px[0][2];
            px[1][2] = avg2(k, ll);
            px[2][0] = px[1][2];
            px[0][1] = avg3(i, j, k);
            px[0][3] = avg3(j, k, ll);
            px[1][1] = px[0][3];
            px[1][3] = avg3(k, ll, ll);
            px[2][1] = px[1][3];
            px[2][2] = ll;
            px[2][3] = ll;
            px[3] = [ll; 4];
        }
    }
    px
}

// Tables from RFC 6386 (as libwebp holds them).

#[rustfmt::skip]
pub(crate) static COEF_PROBS: [[[[u8; 11]; 3]; 8]; 4] = [[[[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]], [[253, 136, 254, 255, 228, 219, 128, 128, 128, 128, 128], [189, 129, 242, 255, 227, 213, 255, 219, 128, 128, 128], [106, 126, 227, 252, 214, 209, 255, 255, 128, 128, 128]], [[1, 98, 248, 255, 236, 226, 255, 255, 128, 128, 128], [181, 133, 238, 254, 221, 234, 255, 154, 128, 128, 128], [78, 134, 202, 247, 198, 180, 255, 219, 128, 128, 128]], [[1, 185, 249, 255, 243, 255, 128, 128, 128, 128, 128], [184, 150, 247, 255, 236, 224, 128, 128, 128, 128, 128], [77, 110, 216, 255, 236, 230, 128, 128, 128, 128, 128]], [[1, 101, 251, 255, 241, 255, 128, 128, 128, 128, 128], [170, 139, 241, 252, 236, 209, 255, 255, 128, 128, 128], [37, 116, 196, 243, 228, 255, 255, 255, 128, 128, 128]], [[1, 204, 254, 255, 245, 255, 128, 128, 128, 128, 128], [207, 160, 250, 255, 238, 128, 128, 128, 128, 128, 128], [102, 103, 231, 255, 211, 171, 128, 128, 128, 128, 128]], [[1, 152, 252, 255, 240, 255, 128, 128, 128, 128, 128], [177, 135, 243, 255, 234, 225, 128, 128, 128, 128, 128], [80, 129, 211, 255, 194, 224, 128, 128, 128, 128, 128]], [[1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [246, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [255, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]]], [[[198, 35, 237, 223, 193, 187, 162, 160, 145, 155, 62], [131, 45, 198, 221, 172, 176, 220, 157, 252, 221, 1], [68, 47, 146, 208, 149, 167, 221, 162, 255, 223, 128]], [[1, 149, 241, 255, 221, 224, 255, 255, 128, 128, 128], [184, 141, 234, 253, 222, 220, 255, 199, 128, 128, 128], [81, 99, 181, 242, 176, 190, 249, 202, 255, 255, 128]], [[1, 129, 232, 253, 214, 197, 242, 196, 255, 255, 128], [99, 121, 210, 250, 201, 198, 255, 202, 128, 128, 128], [23, 91, 163, 242, 170, 187, 247, 210, 255, 255, 128]], [[1, 200, 246, 255, 234, 255, 128, 128, 128, 128, 128], [109, 178, 241, 255, 231, 245, 255, 255, 128, 128, 128], [44, 130, 201, 253, 205, 192, 255, 255, 128, 128, 128]], [[1, 132, 239, 251, 219, 209, 255, 165, 128, 128, 128], [94, 136, 225, 251, 218, 190, 255, 255, 128, 128, 128], [22, 100, 174, 245, 186, 161, 255, 199, 128, 128, 128]], [[1, 182, 249, 255, 232, 235, 128, 128, 128, 128, 128], [124, 143, 241, 255, 227, 234, 128, 128, 128, 128, 128], [35, 77, 181, 251, 193, 211, 255, 205, 128, 128, 128]], [[1, 157, 247, 255, 236, 231, 255, 255, 128, 128, 128], [121, 141, 235, 255, 225, 227, 255, 255, 128, 128, 128], [45, 99, 188, 251, 195, 217, 255, 224, 128, 128, 128]], [[1, 1, 251, 255, 213, 255, 128, 128, 128, 128, 128], [203, 1, 248, 255, 255, 128, 128, 128, 128, 128, 128], [137, 1, 177, 255, 224, 255, 128, 128, 128, 128, 128]]], [[[253, 9, 248, 251, 207, 208, 255, 192, 128, 128, 128], [175, 13, 224, 243, 193, 185, 249, 198, 255, 255, 128], [73, 17, 171, 221, 161, 179, 236, 167, 255, 234, 128]], [[1, 95, 247, 253, 212, 183, 255, 255, 128, 128, 128], [239, 90, 244, 250, 211, 209, 255, 255, 128, 128, 128], [155, 77, 195, 248, 188, 195, 255, 255, 128, 128, 128]], [[1, 24, 239, 251, 218, 219, 255, 205, 128, 128, 128], [201, 51, 219, 255, 196, 186, 128, 128, 128, 128, 128], [69, 46, 190, 239, 201, 218, 255, 228, 128, 128, 128]], [[1, 191, 251, 255, 255, 128, 128, 128, 128, 128, 128], [223, 165, 249, 255, 213, 255, 128, 128, 128, 128, 128], [141, 124, 248, 255, 255, 128, 128, 128, 128, 128, 128]], [[1, 16, 248, 255, 255, 128, 128, 128, 128, 128, 128], [190, 36, 230, 255, 236, 255, 128, 128, 128, 128, 128], [149, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[1, 226, 255, 128, 128, 128, 128, 128, 128, 128, 128], [247, 192, 255, 128, 128, 128, 128, 128, 128, 128, 128], [240, 128, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[1, 134, 252, 255, 255, 128, 128, 128, 128, 128, 128], [213, 62, 250, 255, 255, 128, 128, 128, 128, 128, 128], [55, 93, 255, 128, 128, 128, 128, 128, 128, 128, 128]], [[128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128], [128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128]]], [[[202, 24, 213, 235, 186, 191, 220, 160, 240, 175, 255], [126, 38, 182, 232, 169, 184, 228, 174, 255, 187, 128], [61, 46, 138, 219, 151, 178, 240, 170, 255, 216, 128]], [[1, 112, 230, 250, 199, 191, 247, 159, 255, 255, 128], [166, 109, 228, 252, 211, 215, 255, 174, 128, 128, 128], [39, 77, 162, 232, 172, 180, 245, 178, 255, 255, 128]], [[1, 52, 220, 246, 198, 199, 249, 220, 255, 255, 128], [124, 74, 191, 243, 183, 193, 250, 221, 255, 255, 128], [24, 71, 130, 219, 154, 170, 243, 182, 255, 255, 128]], [[1, 182, 225, 249, 219, 240, 255, 224, 128, 128, 128], [149, 150, 226, 252, 216, 205, 255, 171, 128, 128, 128], [28, 108, 170, 242, 183, 194, 254, 223, 255, 255, 128]], [[1, 81, 230, 252, 204, 203, 255, 192, 128, 128, 128], [123, 102, 209, 247, 188, 196, 255, 233, 128, 128, 128], [20, 95, 153, 243, 164, 173, 255, 203, 128, 128, 128]], [[1, 222, 248, 255, 216, 213, 128, 128, 128, 128, 128], [168, 175, 246, 252, 235, 205, 255, 255, 128, 128, 128], [47, 116, 215, 255, 211, 212, 255, 255, 128, 128, 128]], [[1, 121, 236, 253, 212, 214, 255, 255, 128, 128, 128], [141, 84, 213, 252, 201, 202, 255, 219, 128, 128, 128], [42, 80, 160, 240, 162, 185, 255, 205, 128, 128, 128]], [[1, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [244, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128], [238, 1, 255, 128, 128, 128, 128, 128, 128, 128, 128]]]];
#[rustfmt::skip]
pub(crate) static COEF_UPDATE: [[[[u8; 11]; 3]; 8]; 4] = [[[[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[176, 246, 255, 255, 255, 255, 255, 255, 255, 255, 255], [223, 241, 252, 255, 255, 255, 255, 255, 255, 255, 255], [249, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 244, 252, 255, 255, 255, 255, 255, 255, 255, 255], [234, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 246, 254, 255, 255, 255, 255, 255, 255, 255, 255], [239, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 253, 255, 254, 255, 255, 255, 255, 255, 255], [250, 255, 254, 255, 254, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[217, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [225, 252, 241, 253, 255, 255, 254, 255, 255, 255, 255], [234, 250, 241, 250, 253, 255, 253, 254, 255, 255, 255]], [[255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [223, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [238, 253, 254, 254, 255, 255, 255, 255, 255, 255, 255]], [[255, 248, 254, 255, 255, 255, 255, 255, 255, 255, 255], [249, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 255, 255, 255, 255, 255, 255, 255, 255, 255], [247, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [252, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255], [250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[186, 251, 250, 255, 255, 255, 255, 255, 255, 255, 255], [234, 251, 244, 254, 255, 255, 255, 255, 255, 255, 255], [251, 251, 243, 253, 254, 255, 254, 255, 255, 255, 255]], [[255, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [236, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [251, 253, 253, 254, 254, 255, 255, 255, 255, 255, 255]], [[255, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [254, 254, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]], [[[248, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [250, 254, 252, 254, 255, 255, 255, 255, 255, 255, 255], [248, 254, 249, 253, 255, 255, 255, 255, 255, 255, 255]], [[255, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255], [246, 253, 253, 255, 255, 255, 255, 255, 255, 255, 255], [252, 254, 251, 254, 254, 255, 255, 255, 255, 255, 255]], [[255, 254, 252, 255, 255, 255, 255, 255, 255, 255, 255], [248, 254, 253, 255, 255, 255, 255, 255, 255, 255, 255], [253, 255, 254, 254, 255, 255, 255, 255, 255, 255, 255]], [[255, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255], [245, 251, 254, 255, 255, 255, 255, 255, 255, 255, 255], [253, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 251, 253, 255, 255, 255, 255, 255, 255, 255, 255], [252, 253, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 252, 255, 255, 255, 255, 255, 255, 255, 255, 255], [249, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 254, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 253, 255, 255, 255, 255, 255, 255, 255, 255], [250, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]], [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]]]];
#[rustfmt::skip]
pub(crate) static BMODE_PROBS: [[[u8; 9]; 10]; 10] = [[[231, 120, 48, 89, 115, 113, 120, 152, 112], [152, 179, 64, 126, 170, 118, 46, 70, 95], [175, 69, 143, 80, 85, 82, 72, 155, 103], [56, 58, 10, 171, 218, 189, 17, 13, 152], [114, 26, 17, 163, 44, 195, 21, 10, 173], [121, 24, 80, 195, 26, 62, 44, 64, 85], [144, 71, 10, 38, 171, 213, 144, 34, 26], [170, 46, 55, 19, 136, 160, 33, 206, 71], [63, 20, 8, 114, 114, 208, 12, 9, 226], [81, 40, 11, 96, 182, 84, 29, 16, 36]], [[134, 183, 89, 137, 98, 101, 106, 165, 148], [72, 187, 100, 130, 157, 111, 32, 75, 80], [66, 102, 167, 99, 74, 62, 40, 234, 128], [41, 53, 9, 178, 241, 141, 26, 8, 107], [74, 43, 26, 146, 73, 166, 49, 23, 157], [65, 38, 105, 160, 51, 52, 31, 115, 128], [104, 79, 12, 27, 217, 255, 87, 17, 7], [87, 68, 71, 44, 114, 51, 15, 186, 23], [47, 41, 14, 110, 182, 183, 21, 17, 194], [66, 45, 25, 102, 197, 189, 23, 18, 22]], [[88, 88, 147, 150, 42, 46, 45, 196, 205], [43, 97, 183, 117, 85, 38, 35, 179, 61], [39, 53, 200, 87, 26, 21, 43, 232, 171], [56, 34, 51, 104, 114, 102, 29, 93, 77], [39, 28, 85, 171, 58, 165, 90, 98, 64], [34, 22, 116, 206, 23, 34, 43, 166, 73], [107, 54, 32, 26, 51, 1, 81, 43, 31], [68, 25, 106, 22, 64, 171, 36, 225, 114], [34, 19, 21, 102, 132, 188, 16, 76, 124], [62, 18, 78, 95, 85, 57, 50, 48, 51]], [[193, 101, 35, 159, 215, 111, 89, 46, 111], [60, 148, 31, 172, 219, 228, 21, 18, 111], [112, 113, 77, 85, 179, 255, 38, 120, 114], [40, 42, 1, 196, 245, 209, 10, 25, 109], [88, 43, 29, 140, 166, 213, 37, 43, 154], [61, 63, 30, 155, 67, 45, 68, 1, 209], [100, 80, 8, 43, 154, 1, 51, 26, 71], [142, 78, 78, 16, 255, 128, 34, 197, 171], [41, 40, 5, 102, 211, 183, 4, 1, 221], [51, 50, 17, 168, 209, 192, 23, 25, 82]], [[138, 31, 36, 171, 27, 166, 38, 44, 229], [67, 87, 58, 169, 82, 115, 26, 59, 179], [63, 59, 90, 180, 59, 166, 93, 73, 154], [40, 40, 21, 116, 143, 209, 34, 39, 175], [47, 15, 16, 183, 34, 223, 49, 45, 183], [46, 17, 33, 183, 6, 98, 15, 32, 183], [57, 46, 22, 24, 128, 1, 54, 17, 37], [65, 32, 73, 115, 28, 128, 23, 128, 205], [40, 3, 9, 115, 51, 192, 18, 6, 223], [87, 37, 9, 115, 59, 77, 64, 21, 47]], [[104, 55, 44, 218, 9, 54, 53, 130, 226], [64, 90, 70, 205, 40, 41, 23, 26, 57], [54, 57, 112, 184, 5, 41, 38, 166, 213], [30, 34, 26, 133, 152, 116, 10, 32, 134], [39, 19, 53, 221, 26, 114, 32, 73, 255], [31, 9, 65, 234, 2, 15, 1, 118, 73], [75, 32, 12, 51, 192, 255, 160, 43, 51], [88, 31, 35, 67, 102, 85, 55, 186, 85], [56, 21, 23, 111, 59, 205, 45, 37, 192], [55, 38, 70, 124, 73, 102, 1, 34, 98]], [[125, 98, 42, 88, 104, 85, 117, 175, 82], [95, 84, 53, 89, 128, 100, 113, 101, 45], [75, 79, 123, 47, 51, 128, 81, 171, 1], [57, 17, 5, 71, 102, 57, 53, 41, 49], [38, 33, 13, 121, 57, 73, 26, 1, 85], [41, 10, 67, 138, 77, 110, 90, 47, 114], [115, 21, 2, 10, 102, 255, 166, 23, 6], [101, 29, 16, 10, 85, 128, 101, 196, 26], [57, 18, 10, 102, 102, 213, 34, 20, 43], [117, 20, 15, 36, 163, 128, 68, 1, 26]], [[102, 61, 71, 37, 34, 53, 31, 243, 192], [69, 60, 71, 38, 73, 119, 28, 222, 37], [68, 45, 128, 34, 1, 47, 11, 245, 171], [62, 17, 19, 70, 146, 85, 55, 62, 70], [37, 43, 37, 154, 100, 163, 85, 160, 1], [63, 9, 92, 136, 28, 64, 32, 201, 85], [75, 15, 9, 9, 64, 255, 184, 119, 16], [86, 6, 28, 5, 64, 255, 25, 248, 1], [56, 8, 17, 132, 137, 255, 55, 116, 128], [58, 15, 20, 82, 135, 57, 26, 121, 40]], [[164, 50, 31, 137, 154, 133, 25, 35, 218], [51, 103, 44, 131, 131, 123, 31, 6, 158], [86, 40, 64, 135, 148, 224, 45, 183, 128], [22, 26, 17, 131, 240, 154, 14, 1, 209], [45, 16, 21, 91, 64, 222, 7, 1, 197], [56, 21, 39, 155, 60, 138, 23, 102, 213], [83, 12, 13, 54, 192, 255, 68, 47, 28], [85, 26, 85, 85, 128, 128, 32, 146, 171], [18, 11, 7, 63, 144, 171, 4, 4, 246], [35, 27, 10, 146, 174, 171, 12, 26, 128]], [[190, 80, 35, 99, 180, 80, 126, 54, 45], [85, 126, 47, 87, 176, 51, 41, 20, 32], [101, 75, 128, 139, 118, 146, 116, 128, 85], [56, 41, 15, 176, 236, 85, 37, 9, 62], [71, 30, 17, 119, 118, 255, 17, 18, 138], [101, 38, 60, 138, 55, 70, 43, 26, 142], [146, 36, 19, 30, 171, 255, 97, 27, 20], [138, 45, 61, 62, 219, 1, 81, 188, 64], [32, 41, 20, 117, 151, 142, 20, 21, 163], [112, 19, 12, 61, 195, 128, 48, 4, 24]]];
#[rustfmt::skip]
pub(crate) static DC_TABLE: [u8; 128] = [4, 5, 6, 7, 8, 9, 10, 10, 11, 12, 13, 14, 15, 16, 17, 17, 18, 19, 20, 20, 21, 21, 22, 22, 23, 23, 24, 25, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91, 93, 95, 96, 98, 100, 101, 102, 104, 106, 108, 110, 112, 114, 116, 118, 122, 124, 126, 128, 130, 132, 134, 136, 138, 140, 143, 145, 148, 151, 154, 157];
#[rustfmt::skip]
pub(crate) static AC_TABLE: [u16; 128] = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 78, 80, 82, 84, 86, 88, 90, 92, 94, 96, 98, 100, 102, 104, 106, 108, 110, 112, 114, 116, 119, 122, 125, 128, 131, 134, 137, 140, 143, 146, 149, 152, 155, 158, 161, 164, 167, 170, 173, 177, 181, 185, 189, 193, 197, 201, 205, 209, 213, 217, 221, 225, 229, 234, 239, 245, 249, 254, 259, 264, 269, 274, 279, 284];
