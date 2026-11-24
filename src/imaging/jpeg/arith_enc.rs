//! Arithmetic-coded scan data, written: the adaptive binary arithmetic encoder of the JPEG standard (its annex D:
//! the interval and code registers, renormalization, byte output with carry propagation and 0xFF stuffing, and the
//! final flush with trailing zero bytes left out, which decoders supply), and the coding models of annex F, G and H
//! as our decoder reads them (`arith.rs`), with the default conditioning (L = 0, U = 1, Kx = 5).

use super::arith::{class, ALL_BINS, TRANS};

/// The fixed one-half estimate.
const FIXED: u8 = 113;

/// The default conditioning: the DC bounds (L, U).
const DEFAULT_LU: (u8, u8) = (0, 1);
/// The default conditioning: the AC Kx.
const DEFAULT_KX: u8 = 5;

/// The encoder: the code register `c` (a 28-bit window: the byte being formed above bit 19, its carry at bit 27),
/// the interval `a`, the shifts `ct` before the next byte leaves, and the output bytes held back for carries.
pub(crate) struct ArithWriter<'a> {
    out: &'a mut Vec<u8>,
    c: u32,
    a: u32,
    ct: u32,
    /// The last byte formed, not yet written (a later carry may still add one to it); `None` before the first.
    held: Option<u8>,
    /// 0xFF bytes formed after `held`, not yet written (a carry turns them into zeros).
    ffs: u32,
    /// Zero bytes formed and not yet written (dropped if nothing but zeros follows before a marker).
    zeros: u32,
    bins: Vec<u8>,
}

impl<'a> ArithWriter<'a> {
    pub(crate) fn new(out: &'a mut Vec<u8>) -> ArithWriter<'a> {
        ArithWriter { out, c: 0, a: 0x10000, ct: 11, held: None, ffs: 0, zeros: 0, bins: vec![0; ALL_BINS] }
    }

    /// Writes a data byte, stuffing a zero after 0xFF.
    fn emit(&mut self, b: u8) {
        self.out.push(b);
        if b == 0xFF {
            self.out.push(0);
        }
    }

    /// Writes the zero bytes held back (something other than zeros follows).
    fn emit_zeros(&mut self) {
        for _ in 0..self.zeros {
            self.out.push(0);
        }
        self.zeros = 0;
    }

    /// A byte `b` has left the register: above 0xFF, it carries one into the bytes before it.
    fn byte_out(&mut self, b: u32) {
        if b > 0xFF {
            // a carry: the held byte goes up by one, the 0xFF bytes after it become zeros
            if let Some(h) = self.held {
                self.emit_zeros();
                self.emit(h.wrapping_add(1));
            }
            self.zeros += self.ffs;
            self.ffs = 0;
            self.held = Some(b as u8);
        } else if b == 0xFF {
            // it may still be carried into: hold it
            self.ffs += 1;
        } else {
            match self.held {
                Some(0) => self.zeros += 1,
                Some(h) => {
                    self.emit_zeros();
                    self.emit(h);
                }
                None => {}
            }
            if self.ffs > 0 {
                self.emit_zeros();
                for _ in 0..self.ffs {
                    self.emit(0xFF);
                }
                self.ffs = 0;
            }
            self.held = Some(b as u8);
        }
    }

    /// Codes decision `d` with the estimate held in bin `bin` (or the fixed estimate for `None`).
    fn code(&mut self, bin: Option<usize>, d: u32) {
        let sv = bin.map_or(FIXED, |b| self.bins[b]);
        let (qe, after_mps, after_lps) = TRANS[sv as usize];
        let qe = qe as u32;
        let mps = (sv >> 7) as u32;
        self.a -= qe;
        let next = if d != mps {
            // the LPS takes the upper part (or the lower one, by conditional exchange, when it is the larger)
            if self.a >= qe {
                self.c += self.a;
                self.a = qe;
            }
            after_lps
        } else {
            if self.a >= 0x8000 {
                return;
            }
            if self.a < qe {
                self.c += self.a;
                self.a = qe;
            }
            after_mps
        };
        if let Some(b) = bin {
            self.bins[b] = next;
        }
        // renormalize: double until the interval is at least one half again; a byte leaves every eight doublings
        while self.a < 0x8000 {
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
            if self.ct == 0 {
                self.byte_out(self.c >> 19);
                self.c &= 0x7FFFF;
                self.ct = 8;
            }
        }
    }

    /// Codes `d` with the adaptive bin `bin`.
    pub(crate) fn decide(&mut self, bin: usize, d: bool) {
        self.code(Some(bin), d as u32);
    }

    /// Codes `d` with the fixed one-half estimate.
    pub(crate) fn fixed(&mut self, d: bool) {
        self.code(None, d as u32);
    }

    /// Ends the coded data (at the end of a scan or of a restart interval): the code register is set to a value
    /// inside the final interval with as many trailing zero bits as possible and written out; zero bytes at the end
    /// are left out. The coder then starts afresh, with every bin back at its initial state.
    pub(crate) fn finish(&mut self) {
        // the value in [c, c + a) with the most trailing zeros among the top 16 bits
        let t = (self.c + self.a - 1) & 0xFFFF_0000;
        self.c = if t < self.c { t + 0x8000 } else { t };
        self.c <<= self.ct;
        if self.c & 0xF800_0000 != 0 {
            // a last carry
            if let Some(h) = self.held {
                self.emit_zeros();
                self.emit(h.wrapping_add(1));
            }
            self.zeros += self.ffs;
            self.ffs = 0;
        } else {
            match self.held {
                Some(0) => self.zeros += 1,
                Some(h) => {
                    self.emit_zeros();
                    self.emit(h);
                }
                None => {}
            }
            if self.ffs > 0 {
                self.emit_zeros();
                for _ in 0..self.ffs {
                    self.emit(0xFF);
                }
                self.ffs = 0;
            }
        }
        // the register's remaining bytes, unless they are zeros
        if self.c & 0x07FF_F800 != 0 {
            self.emit_zeros();
            self.emit((self.c >> 19) as u8);
            if self.c & 0x0007_F800 != 0 {
                self.emit((self.c >> 11) as u8);
            }
        }
        self.zeros = 0;
        self.c = 0;
        self.a = 0x10000;
        self.ct = 11;
        self.held = None;
        self.bins.fill(0);
    }

    /// The output, for restart markers between intervals.
    pub(crate) fn out(&mut self) -> &mut Vec<u8> {
        self.out
    }

    /// Codes a magnitude less one, `m` (at least 1), after its first decision: the category in the X bins from
    /// `x`, then the bits below the top one in the M bins (14 past the last X bin coded).
    fn magnitude(&mut self, m: u32, x: usize) {
        let mut top = 1u32;
        let mut st = x;
        while top << 1 <= m {
            self.decide(st, true);
            top <<= 1;
            st += 1;
        }
        self.decide(st, false);
        let mbin = st + 14;
        let mut bit = top >> 1;
        while bit > 0 {
            self.decide(mbin, m & bit != 0);
            bit >>= 1;
        }
    }

    /// Codes a difference whose S0, SS, SP and SN bins start at `s0` and whose X bins start at `x`.
    fn diff(&mut self, s0: usize, x: usize, d: i32) {
        if d == 0 {
            self.decide(s0, false);
            return;
        }
        self.decide(s0, true);
        let neg = d < 0;
        self.decide(s0 + 1, neg);
        let st = s0 + 2 + neg as usize;
        let m = d.unsigned_abs() - 1;
        if m == 0 {
            self.decide(st, false);
        } else {
            self.decide(st, true);
            self.magnitude(m, x);
        }
    }

    /// Codes a DC difference with the table whose bins start at `base`; `ctx` is the component's difference
    /// context, set from this difference.
    pub(crate) fn dc_diff(&mut self, base: usize, ctx: &mut u8, d: i32) {
        self.diff(base + *ctx as usize, base + 20, d);
        *ctx = 4 * class(d, DEFAULT_LU);
    }

    /// Codes a lossless difference given the classes of the left and upper samples' differences; returns this
    /// difference's class.
    pub(crate) fn ll_diff(&mut self, base: usize, (ca, cb): (u8, u8), d: i32) -> u8 {
        let s0 = base + 4 * (5 * ca as usize + cb as usize);
        let x = base + 100 + if cb >= 3 { 29 } else { 0 };
        self.diff(s0, x, d);
        class(d, DEFAULT_LU)
    }

    /// Codes the AC values `v[k]` for `k` in `ss..=se` (sequential, or a progressive first scan: the values
    /// already shifted by the point transform) with the table whose bins start at `base`.
    pub(crate) fn ac_first(&mut self, base: usize, (ss, se): (u8, u8), v: impl Fn(usize) -> i32) {
        let (ss, se) = (ss as usize, se as usize);
        let eob = (ss..=se).rev().find(|&k| v(k) != 0);
        let mut k = ss;
        while k <= se {
            let mut st = base + 3 * (k - 1);
            if eob.is_none_or(|e| k > e) {
                self.decide(st, true);
                break;
            }
            self.decide(st, false);
            while v(k) == 0 {
                self.decide(st + 1, false);
                st += 3;
                k += 1;
            }
            self.decide(st + 1, true);
            let x = v(k);
            self.fixed(x < 0);
            st += 2;
            let xb = base + if k <= DEFAULT_KX as usize { 189 } else { 217 };
            let m = x.unsigned_abs() - 1;
            if m == 0 {
                self.decide(st, false);
            } else {
                self.decide(st, true);
                // AC magnitudes have one more decision at the same bin first: past 1 again
                if m == 1 {
                    self.decide(st, false);
                } else {
                    self.decide(st, true);
                    self.ac_magnitude(m, xb);
                }
            }
            k += 1;
        }
    }

    /// [`magnitude`](Self::magnitude) for AC values of at least 3 (`m` at least 2): the category from 2 up.
    fn ac_magnitude(&mut self, m: u32, x: usize) {
        let mut top = 2u32;
        let mut st = x;
        while top << 1 <= m {
            self.decide(st, true);
            top <<= 1;
            st += 1;
        }
        self.decide(st, false);
        let mbin = st + 14;
        let mut bit = top >> 1;
        while bit > 0 {
            self.decide(mbin, m & bit != 0);
            bit >>= 1;
        }
    }

    /// Codes one block of an AC refinement scan of band `ss..=se` at bit `al` (`coef` in zigzag order).
    pub(crate) fn ac_refine(&mut self, base: usize, coef: &[i16; 64], (ss, se, al): (u8, u8, u8)) {
        let (ss, se) = (ss as usize, se as usize);
        let mag = |k: usize| coef[k].unsigned_abs() as u32 >> al;
        // the last coefficient already non-zero before this scan (from 1, as the decoder looks), and the last
        // non-zero after it
        let kex = (1..=se).rev().find(|&k| mag(k) >> 1 != 0).unwrap_or(0);
        let eob = (ss..=se).rev().find(|&k| mag(k) != 0).unwrap_or(0);
        let mut k = ss;
        while k <= se {
            let mut st = base + 3 * (k - 1);
            if k > kex {
                let end = k > eob;
                self.decide(st, end);
                if end {
                    break;
                }
            }
            loop {
                let m = mag(k);
                if m >> 1 != 0 {
                    self.decide(st + 2, m & 1 != 0);
                    break;
                }
                if m == 1 {
                    self.decide(st + 1, true);
                    self.fixed(coef[k] < 0);
                    break;
                }
                self.decide(st + 1, false);
                st += 3;
                k += 1;
            }
            k += 1;
        }
    }
}
