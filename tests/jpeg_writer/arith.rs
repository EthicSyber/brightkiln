//! The test side's arithmetic coder: the standard's encoder procedures (interval subdivision with conditional
//! exchange, renormalization, byte output with carries, the final flush) and the coding models of DC differences
//! and AC coefficients, plus a writer that turns a Huffman file into its arithmetic-coded twin.

use super::*;

#[rustfmt::skip]
const STATES: [(u16, u8, u8, bool); 114] = [
    (0x5A1D, 1, 1, true), (0x2586, 14, 2, false), (0x1114, 16, 3, false), (0x080B, 18, 4, false),
    (0x03D8, 20, 5, false), (0x01DA, 23, 6, false), (0x00E5, 25, 7, false), (0x006F, 28, 8, false),
    (0x0036, 30, 9, false), (0x001A, 33, 10, false), (0x000D, 35, 11, false), (0x0006, 9, 12, false),
    (0x0003, 10, 13, false), (0x0001, 12, 13, false), (0x5A7F, 15, 15, true), (0x3F25, 36, 16, false),
    (0x2CF2, 38, 17, false), (0x207C, 39, 18, false), (0x17B9, 40, 19, false), (0x1182, 42, 20, false),
    (0x0CEF, 43, 21, false), (0x09A1, 45, 22, false), (0x072F, 46, 23, false), (0x055C, 48, 24, false),
    (0x0406, 49, 25, false), (0x0303, 51, 26, false), (0x0240, 52, 27, false), (0x01B1, 54, 28, false),
    (0x0144, 56, 29, false), (0x00F5, 57, 30, false), (0x00B7, 59, 31, false), (0x008A, 60, 32, false),
    (0x0068, 62, 33, false), (0x004E, 63, 34, false), (0x003B, 32, 35, false), (0x002C, 33, 9, false),
    (0x5AE1, 37, 37, true), (0x484C, 64, 38, false), (0x3A0D, 65, 39, false), (0x2EF1, 67, 40, false),
    (0x261F, 68, 41, false), (0x1F33, 69, 42, false), (0x19A8, 70, 43, false), (0x1518, 72, 44, false),
    (0x1177, 73, 45, false), (0x0E74, 74, 46, false), (0x0BFB, 75, 47, false), (0x09F8, 77, 48, false),
    (0x0861, 78, 49, false), (0x0706, 79, 50, false), (0x05CD, 48, 51, false), (0x04DE, 50, 52, false),
    (0x040F, 50, 53, false), (0x0363, 51, 54, false), (0x02D4, 52, 55, false), (0x025C, 53, 56, false),
    (0x01F8, 54, 57, false), (0x01A4, 55, 58, false), (0x0160, 56, 59, false), (0x0125, 57, 60, false),
    (0x00F6, 58, 61, false), (0x00CB, 59, 62, false), (0x00AB, 61, 63, false), (0x008F, 61, 32, false),
    (0x5B12, 65, 65, true), (0x4D04, 80, 66, false), (0x412C, 81, 67, false), (0x37D8, 82, 68, false),
    (0x2FE8, 83, 69, false), (0x293C, 84, 70, false), (0x2379, 86, 71, false), (0x1EDF, 87, 72, false),
    (0x1AA9, 87, 73, false), (0x174E, 72, 74, false), (0x1424, 72, 75, false), (0x119C, 74, 76, false),
    (0x0F6B, 74, 77, false), (0x0D51, 75, 78, false), (0x0BB6, 77, 79, false), (0x0A40, 77, 48, false),
    (0x5832, 80, 81, true), (0x4D1C, 88, 82, false), (0x438E, 89, 83, false), (0x3BDD, 90, 84, false),
    (0x34EE, 91, 85, false), (0x2EAE, 92, 86, false), (0x299A, 93, 87, false), (0x2516, 86, 71, false),
    (0x5570, 88, 89, true), (0x4CA9, 95, 90, false), (0x44D9, 96, 91, false), (0x3E22, 97, 92, false),
    (0x3824, 99, 93, false), (0x32B4, 99, 94, false), (0x2E17, 93, 86, false), (0x56A8, 95, 96, true),
    (0x4F46, 101, 97, false), (0x47E5, 102, 98, false), (0x41CF, 103, 99, false), (0x3C3D, 104, 100, false),
    (0x375E, 99, 93, false), (0x5231, 105, 102, false), (0x4C0F, 106, 103, false), (0x4639, 107, 104, false),
    (0x415E, 103, 99, false), (0x5627, 105, 106, true), (0x50E7, 108, 107, false), (0x4B85, 109, 103, false),
    (0x5597, 110, 109, false), (0x504F, 111, 107, false), (0x5A10, 110, 111, true), (0x5522, 112, 109, false),
    (0x59EB, 112, 111, true), (0x5A1D, 113, 113, false),
];

pub const DC_BINS: usize = 49;
pub const AC_BINS: usize = 245;

pub fn dc_bins(t: usize) -> usize {
    t * DC_BINS
}

pub fn ac_bins(t: usize) -> usize {
    4 * DC_BINS + t * AC_BINS
}

/// The encoder: `raw` holds output bytes before stuffing (carries ripple back through it).
pub struct ArithW {
    pub raw: Vec<u8>,
    c: u32,
    a: u32,
    ct: u32,
    pub bins: Vec<u8>,
}

impl ArithW {
    pub fn new() -> ArithW {
        ArithW { raw: Vec::new(), c: 0, a: 0x10000, ct: 11, bins: vec![0; 4 * DC_BINS + 4 * AC_BINS] }
    }

    fn out(&mut self) {
        let t = self.c >> 19;
        if t > 0xFF {
            let mut i = self.raw.len();
            loop {
                i -= 1;
                if self.raw[i] == 0xFF {
                    self.raw[i] = 0;
                } else {
                    self.raw[i] += 1;
                    break;
                }
            }
        }
        self.raw.push(t as u8);
        self.c &= 0x7FFFF;
    }

    fn renorm(&mut self) {
        while self.a < 0x8000 {
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.ct == 0 {
                self.out();
                self.ct = 8;
            }
        }
    }

    fn code(&mut self, sv: u8, bit: u32) -> u8 {
        let (qe, nl, nm, sw) = STATES[(sv & 0x7F) as usize];
        let qe = qe as u32;
        let mps = (sv >> 7) as u32;
        self.a -= qe;
        if bit == mps {
            if self.a >= 0x8000 {
                return sv;
            }
            if self.a < qe {
                self.c += self.a;
                self.a = qe;
            }
            self.renorm();
            (sv & 0x80) | nm
        } else {
            if self.a >= qe {
                self.c += self.a;
                self.a = qe;
            }
            self.renorm();
            ((sv & 0x80) ^ if sw { 0x80 } else { 0 }) | nl
        }
    }

    pub fn put(&mut self, bin: usize, bit: bool) {
        self.bins[bin] = self.code(self.bins[bin], bit as u32);
    }

    pub fn fixed(&mut self, bit: bool) {
        self.code(113, bit as u32);
    }

    /// Ends the coder; with `strip`, trailing zero bytes are left out (a decoder supplies zeros at the marker).
    /// Returns the stuffed bytes.
    pub fn finish(mut self, strip: bool) -> Vec<u8> {
        let t = (self.c + self.a - 1) & 0xFFFF_0000;
        self.c = if t < self.c { t + 0x8000 } else { t };
        self.c <<= self.ct;
        self.out();
        self.c <<= 8;
        self.out();
        if strip {
            while self.raw.last() == Some(&0) {
                self.raw.pop();
            }
        }
        let mut f = Vec::new();
        for &b in &self.raw {
            f.push(b);
            if b == 0xFF {
                f.push(0);
            }
        }
        f
    }

    /// The bits of a magnitude minus one (`v >= 1`) after its first decision (1, at `st`): the category with the X
    /// bins from `x` (AC: one more decision at `st` first), then the bits below the top one at the M bin.
    fn magnitude(&mut self, st: usize, x: usize, ac: bool, v: i32) {
        self.put(st, true);
        let mut m = 1;
        if ac {
            if v == 1 {
                self.put(st, false);
                return;
            }
            self.put(st, true);
            m = 2;
        }
        let mut st = x;
        while m * 2 <= v {
            self.put(st, true);
            m *= 2;
            st += 1;
        }
        self.put(st, false);
        let mut bit = m >> 1;
        while bit > 0 {
            self.put(st + 14, v & bit != 0);
            bit >>= 1;
        }
    }

    /// A DC (or lossless) difference; `ctx` is the component's difference class, updated with bounds `(l, u)`.
    pub fn dc(&mut self, base: usize, ctx: &mut u8, (l, u): (u8, u8), diff: i32) {
        let s0 = base + *ctx as usize;
        if diff == 0 {
            self.put(s0, false);
            *ctx = 0;
            return;
        }
        self.put(s0, true);
        let neg = diff < 0;
        self.put(s0 + 1, neg);
        let st = s0 + 2 + neg as usize;
        let mag = diff.abs();
        if mag == 1 {
            self.put(st, false);
        } else {
            self.magnitude(st, base + 20, false, mag - 1);
        }
        *ctx = if mag <= (1 << l) >> 1 {
            0
        } else if mag > 1 << u {
            12 + 4 * neg as u8
        } else {
            4 + 4 * neg as u8
        };
    }

    /// AC coefficients `ss` to `se` given by zigzag index (`val(k)`, already shifted by any point transform).
    pub fn ac(&mut self, base: usize, kx: u8, (ss, se): (usize, usize), val: impl Fn(usize) -> i32) {
        let ke = (ss..=se).rev().find(|&k| val(k) != 0);
        let mut k = ss;
        if let Some(ke) = ke {
            while k <= ke {
                let mut st = base + 3 * (k - 1);
                self.put(st, false);
                while val(k) == 0 {
                    self.put(st + 1, false);
                    st += 3;
                    k += 1;
                }
                self.put(st + 1, true);
                let v = val(k);
                self.fixed(v < 0);
                st += 2;
                let x = base + if k <= kx as usize { 189 } else { 217 };
                if v.abs() == 1 {
                    self.put(st, false);
                } else {
                    self.magnitude(st, x, true, v.abs() - 1);
                }
                k += 1;
            }
        }
        if k <= se {
            self.put(base + 3 * (k - 1), true);
        }
    }
}

impl Default for ArithW {
    fn default() -> Self {
        Self::new()
    }
}

/// The conditioning a file states.
#[derive(Clone, Copy, Debug)]
pub enum Dac {
    /// No DAC segment: the default conditioning.
    None,
    /// A DAC segment with the default values for tables 0 and 1.
    Explicit,
    /// A DAC segment with random values for all four tables of each class.
    Random(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct ArOpts {
    pub dac: Dac,
    /// Leave out each interval's trailing zero bytes.
    pub strip: bool,
}

/// DC bounds and AC Kx per table, and the DAC segment body if any.
pub type Conditioning = ([(u8, u8); 4], [u8; 4], Option<Vec<u8>>);

/// The conditioning a file states.
pub fn conditioning(d: Dac) -> Conditioning {
    match d {
        Dac::None => ([(0, 1); 4], [5; 4], None),
        Dac::Explicit => ([(0, 1); 4], [5; 4], Some(vec![0x00, 0x10, 0x01, 0x10, 0x10, 5, 0x11, 5])),
        Dac::Random(seed) => {
            let mut r = Lcg(seed ^ 0xDAC);
            let mut cond = [(0u8, 0u8); 4];
            let mut kx = [0u8; 4];
            let mut b = Vec::new();
            for t in 0..4 {
                let u = r.below(16) as u8;
                let l = r.below(u as u32 + 1) as u8;
                cond[t] = (l, u);
                kx[t] = 1 + r.below(63) as u8;
                b.extend([t as u8, u << 4 | l, 0x10 | t as u8, kx[t]]);
            }
            (cond, kx, Some(b))
        }
    }
}

/// The MCUs of a scan of components `grp`: lists of (component, block index).
pub fn scan_mcus(s: &Spec, g: &Geo, grp: &[usize]) -> Vec<Vec<(usize, usize)>> {
    let mut mcus = Vec::new();
    if grp.len() == 1 {
        let ci = grp[0];
        let (cw, ch, bw, _) = g.c[ci];
        for by in 0..ch.div_ceil(8) {
            for bx in 0..cw.div_ceil(8) {
                mcus.push(vec![(ci, by * bw + bx)]);
            }
        }
    } else {
        for my in 0..g.mcuy {
            for mx in 0..g.mcux {
                let mut m = Vec::new();
                for &ci in grp {
                    let (h, v) = s.hv[ci];
                    for y in 0..v {
                        for x in 0..h {
                            m.push((ci, (my * v + y) * g.c[ci].2 + mx * h + x));
                        }
                    }
                }
                mcus.push(m);
            }
        }
    }
    mcus
}

/// Codes `mcus` in restart intervals of `ri` MCUs (0: one interval); `block(w, si, ci, bi, preds, ctx)` codes one
/// block. Returns the scan data, restart markers included.
pub fn arith_intervals(
    mcus: &[Vec<(usize, usize)>],
    ri: usize,
    strip: bool,
    mut block: impl FnMut(&mut ArithW, usize, usize, &mut [i32; 4], &mut [u8; 4]),
) -> Vec<u8> {
    let per = if ri == 0 { mcus.len().max(1) } else { ri };
    let mut out = Vec::new();
    for (n, chunk) in mcus.chunks(per).enumerate() {
        if n > 0 {
            out.extend([0xFF, 0xD0 + ((n - 1) % 8) as u8]);
        }
        let mut w = ArithW::new();
        let (mut preds, mut ctx) = ([0i32; 4], [0u8; 4]);
        for m in chunk {
            for &(ci, bi) in m {
                block(&mut w, ci, bi, &mut preds, &mut ctx);
            }
        }
        out.extend(w.finish(strip));
    }
    out
}

/// The end of the entropy-coded data starting at `i`: the first marker that is not a restart marker.
pub fn data_end(f: &[u8], mut i: usize) -> usize {
    loop {
        if f[i] == 0xFF && f[i + 1] != 0 && !(0xD0..=0xD7).contains(&f[i + 1]) && f[i + 1] != 0xFF {
            return i;
        }
        i += 1;
    }
}

/// The arithmetic-coded twin of a sequential Huffman file made by [`encode`]: SOF0/SOF1 become SOF9, the DHT
/// segments go, a DAC segment comes before the first scan (as `o.dac` says), and each scan's data is the same
/// coefficients arithmetic-coded. Returns the file and where each scan's data starts.
pub fn arith_seq(s: &Spec, e: &Enc, o: ArOpts) -> (Vec<u8>, Vec<usize>) {
    let f = &e.file;
    let g = geo(s);
    let (cond, kx, dac) = conditioning(o.dac);
    let ids: Vec<u8> = {
        let sof = seg_walk(f, |m| m == 0xC0 || m == 0xC1);
        let n = f[sof + 9] as usize;
        (0..n).map(|i| f[sof + 10 + 3 * i]).collect()
    };
    let mut out = vec![0xFF, 0xD8];
    let mut scans = Vec::new();
    let mut i = 2;
    let mut dac_done = false;
    loop {
        let m = f[i + 1];
        if m == 0xD9 {
            out.extend([0xFF, 0xD9]);
            break;
        }
        let len = (f[i + 2] as usize) << 8 | f[i + 3] as usize;
        let body = &f[i + 4..i + 2 + len];
        i += 2 + len;
        match m {
            0xC4 => {}
            0xC0 | 0xC1 => seg(&mut out, 0xC9, body),
            0xDA => {
                if let (Some(d), false) = (&dac, dac_done) {
                    seg(&mut out, 0xCC, d);
                    dac_done = true;
                }
                seg(&mut out, 0xDA, body);
                scans.push(out.len());
                let ns = body[0] as usize;
                let comps: Vec<(usize, usize, usize)> = (0..ns)
                    .map(|k| {
                        let ci = ids.iter().position(|&x| x == body[1 + 2 * k]).unwrap();
                        let t = body[2 + 2 * k];
                        (ci, (t >> 4) as usize, (t & 15) as usize)
                    })
                    .collect();
                let grp: Vec<usize> = comps.iter().map(|c| c.0).collect();
                let mcus = scan_mcus(s, &g, &grp);
                let data = arith_intervals(&mcus, s.restart as usize, o.strip, |w, ci, bi, preds, ctx| {
                    let si = grp.iter().position(|&c| c == ci).unwrap();
                    let (_, td, ta) = comps[si];
                    let b = &e.coef[ci][bi * 64..bi * 64 + 64];
                    w.dc(dc_bins(td), &mut ctx[si], cond[td], b[0] - preds[si]);
                    preds[si] = b[0];
                    w.ac(ac_bins(ta), kx[ta], (1, 63), |k| b[ZZ[k]]);
                });
                out.extend(data);
                i = data_end(f, i);
            }
            _ => seg(&mut out, m, body),
        }
    }
    (out, scans)
}
