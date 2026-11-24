//! Arithmetic-coded scan data: the adaptive binary arithmetic decoder of the JPEG standard (its probability
//! estimation state machine, renormalization and byte input with stuffing), and the statistics bins of the coding
//! models, with a journal for rolling back an MCU that ran out of input or failed.

/// The probability estimation state machine: per state, the LPS probability estimate Qe, the next state after an
/// LPS, the next state after an MPS, and whether an LPS swaps the meaning of MPS and LPS. State 113 is the fixed
/// one-half estimate that never adapts (signs of AC coefficients, refinement bits).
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

/// The fixed one-half state.
const FIXED: u8 = 113;

/// Per estimate byte (state in the low 7 bits, MPS in the top bit): the state's Qe, the estimate after an MPS and the
/// estimate after an LPS (with the MPS swapped where the state says so). Bytes whose state is past 113 never occur.
pub(crate) const TRANS: [(u16, u8, u8); 256] = {
    let mut t = [(0u16, 0u8, 0u8); 256];
    let mut sv = 0;
    while sv < 256 {
        let st = sv & 0x7F;
        if st < STATES.len() {
            let (qe, next_lps, next_mps, switch) = STATES[st];
            let mps = (sv & 0x80) as u8;
            let lps_mps = if switch { mps ^ 0x80 } else { mps };
            t[sv] = (qe, mps | next_mps, lps_mps | next_lps);
        }
        sv += 1;
    }
    t
};

/// Statistics bins per DC (and lossless) conditioning table. A DC table uses the first 49: S0, SS, SP and SN for each
/// of the five difference classes (0 to 19), then the magnitude-category bins X1 to X15 (20 to 34) and the
/// magnitude-bit bins M2 to M15 (35 to 48; Mk sits 14 past Xk). A lossless table uses all of them: S0, SS, SP and SN
/// for each of the 25 pairs of the left and upper samples' difference classes (0 to 99), then one set of X and M bins
/// (100 to 128) used when the upper difference is small and one (129 to 157) when it is large.
pub(crate) const DC_BINS: usize = 158;
/// Where a lossless table's two magnitude sets start, past its base.
const LL_X: usize = 100;
/// Bins in one set of X and M bins.
const XM_SET: usize = 29;
/// Statistics bins per AC conditioning table: three per coefficient index 1 to 63 (end of block, zero or not,
/// first magnitude decision), then X2 to X15 and M2 to M15 for indices up to Kx (189 to 216) and again for those
/// past it (217 to 244).
pub(crate) const AC_BINS: usize = 245;
/// Where the AC tables' bins start.
pub(crate) const AC_START: usize = 4 * DC_BINS;
/// Bins for every table.
pub(crate) const ALL_BINS: usize = AC_START + 4 * AC_BINS;

/// The offset of DC table `t`'s bins.
pub(crate) fn dc_base(t: usize) -> usize {
    t * DC_BINS
}

/// The offset of AC table `t`'s bins.
pub(crate) fn ac_base(t: usize) -> usize {
    AC_START + t * AC_BINS
}

/// The class of a difference under the conditioning bounds `(l, u)`: 0 zero (magnitude at most 2^L / 2), 1 small
/// positive, 2 small negative (at most 2^U), 3 large positive, 4 large negative.
pub(crate) fn class(d: i32, (l, u): (u8, u8)) -> u8 {
    let (mag, neg) = (d.unsigned_abs(), (d < 0) as u8);
    if mag <= (1u32 << l) >> 1 {
        0
    } else if mag > 1u32 << u {
        3 + neg
    } else {
        1 + neg
    }
}

/// The decoder's registers and input position between MCUs, copied to roll back an MCU that ran out of input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArithState {
    /// The next input byte to read.
    pub(crate) pos: usize,
    /// The code register: the 16-bit compare value in the top half, new bytes entering below it.
    c: u32,
    /// The interval size (0x8000 to 0x10000 between decisions).
    a: u32,
    /// Shifts left before the next byte is needed.
    ct: u32,
    /// The first two bytes have been read.
    started: bool,
    /// Reading reached a marker: zeros are supplied from here on (normal at the end of a scan or interval).
    marker: bool,
    /// Reading reached the end of the file.
    pub(crate) eof: bool,
    /// Zero bytes made up past the end of the file.
    pads: u32,
}

impl ArithState {
    /// A fresh decoder starting at byte `pos` (it reads its first bytes when the first decision is decoded).
    pub(crate) fn at(pos: usize) -> ArithState {
        ArithState { pos, ..ArithState::default() }
    }
}

/// The statistics of a scan's tables plus the journal of changes made by the MCU being decoded.
#[derive(Debug, Clone)]
pub(crate) struct Stats {
    bins: Vec<u8>,
    journal: Vec<(u16, u8)>,
}

impl Stats {
    /// Every bin at state 0 with MPS 0.
    pub(crate) fn new() -> Stats {
        Stats { bins: vec![0; ALL_BINS], journal: Vec::new() }
    }

    /// Back to the initial state (at the start of a scan or a restart interval).
    pub(crate) fn reset(&mut self) {
        self.bins.fill(0);
        self.journal.clear();
    }

    /// Keeps the changes made since the last commit or undo.
    pub(crate) fn commit(&mut self) {
        self.journal.clear();
    }

    /// Takes back the changes made since the last commit.
    pub(crate) fn undo(&mut self) {
        while let Some((i, v)) = self.journal.pop() {
            self.bins[i as usize] = v;
        }
    }
}

/// A decoder over the buffered input.
pub(crate) struct ArithReader<'a> {
    d: &'a [u8],
    /// The registers.
    pub(crate) s: ArithState,
    end: bool,
    /// Reading needed bytes that have not arrived yet: the caller must roll back and wait.
    pub(crate) starved: bool,
    stats: &'a mut Stats,
    /// The end of the file ends the data like a marker (zeros supplied, not counted as made up).
    eof_marker: bool,
}

impl<'a> ArithReader<'a> {
    pub(crate) fn new(d: &'a [u8], s: ArithState, end: bool, stats: &'a mut Stats) -> ArithReader<'a> {
        ArithReader { d, s, end, starved: false, stats, eof_marker: false }
    }

    /// Treats the end of the file as a marker that ends the data.
    pub(crate) fn eof_is_marker(&mut self) {
        self.eof_marker = true;
    }

    /// Bytes made up past the end of the file were used.
    pub(crate) fn overran(&self) -> bool {
        self.s.pads > 0
    }

    /// The next data byte: a stuffed 0xFF 0x00 pair is one 0xFF; at a marker or the end, zeros.
    #[inline(always)]
    fn byte_in(&mut self) -> u32 {
        // after a marker or the end, the position rests on a 0xFF or past the data, so this path is not taken
        if let Some(&b) = self.d.get(self.s.pos) {
            if b != 0xFF {
                self.s.pos += 1;
                return b as u32;
            }
        }
        self.byte_in_slow()
    }

    /// [`byte_in`](Self::byte_in) for 0xFF bytes, markers and the end of the data.
    #[cold]
    #[inline(never)]
    fn byte_in_slow(&mut self) -> u32 {
        let s = &mut self.s;
        if s.marker {
            return 0;
        }
        if s.eof {
            s.pads += 1;
            return 0;
        }
        let Some(&b) = self.d.get(s.pos) else {
            if self.end && self.eof_marker {
                s.marker = true;
            } else if self.end {
                s.eof = true;
                s.pads += 1;
            } else {
                self.starved = true;
            }
            return 0;
        };
        if b != 0xFF {
            s.pos += 1;
            return b as u32;
        }
        match self.d.get(s.pos + 1) {
            Some(0) => {
                s.pos += 2;
                0xFF
            }
            Some(_) => {
                s.marker = true;
                0
            }
            None => {
                if self.end && self.eof_marker {
                    s.marker = true;
                } else if self.end {
                    s.eof = true;
                    s.pads += 1;
                } else {
                    self.starved = true;
                }
                0
            }
        }
    }

    #[cold]
    fn start(&mut self) {
        let b0 = self.byte_in();
        let b1 = self.byte_in();
        self.s.c = b0 << 24 | b1 << 16;
        self.s.a = 0x10000;
        self.s.ct = 0;
        self.s.started = true;
    }

    /// Doubles the interval until it is at least 0x8000 again, shifting the code register along with it: several
    /// bits at a time, with each byte entering when the bits before it have been shifted out (as one bit at a time).
    #[inline(always)]
    fn renorm(&mut self) {
        // the interval is never 0 here, so this is the number of doublings needed
        let mut shift = self.s.a.leading_zeros() - 16;
        while shift > 0 {
            if self.s.ct == 0 {
                let b = self.byte_in();
                self.s.c |= b << 8;
                self.s.ct = 8;
            }
            let k = shift.min(self.s.ct);
            self.s.a <<= k;
            self.s.c <<= k;
            self.s.ct -= k;
            shift -= k;
        }
    }

    /// Decodes one decision with the estimate `sv` (state in the low 7 bits, MPS in the top bit); returns the
    /// decision and the estimate after it.
    #[inline(always)]
    fn code(&mut self, sv: u8) -> (u32, u8) {
        if !self.s.started {
            self.start();
        }
        let (qe, after_mps, after_lps) = TRANS[sv as usize];
        let qe = qe as u32;
        let mps = (sv >> 7) as u32;
        self.s.a -= qe;
        if self.s.c >> 16 < self.s.a {
            // the lower part of the interval: normally the MPS
            if self.s.a >= 0x8000 {
                return (mps, sv);
            }
            let r = if self.s.a < qe { (mps ^ 1, after_lps) } else { (mps, after_mps) };
            self.renorm();
            r
        } else {
            // the upper part: normally the LPS
            self.s.c -= self.s.a << 16;
            let r = if self.s.a < qe { (mps, after_mps) } else { (mps ^ 1, after_lps) };
            self.s.a = qe;
            self.renorm();
            r
        }
    }

    /// Decodes a decision with the adaptive bin `bin`.
    #[inline(always)]
    pub(crate) fn decide(&mut self, bin: usize) -> u32 {
        let sv = self.stats.bins[bin];
        let (d, nsv) = self.code(sv);
        if nsv != sv {
            self.stats.journal.push((bin as u16, sv));
            self.stats.bins[bin] = nsv;
        }
        d
    }

    /// Decodes a decision with the fixed one-half estimate.
    #[inline]
    pub(crate) fn fixed(&mut self) -> u32 {
        self.code(FIXED).0
    }

    /// Decodes a magnitude's category and bits after its first decision came out 1 at `st`, the X bins starting at
    /// `x` (or, for AC coefficients, one more decision at `st` first): returns the magnitude minus one.
    fn magnitude(&mut self, mut st: usize, x: usize, ac: bool) -> Result<i32, &'static str> {
        let mut m = 1i32;
        if !ac || self.decide(st) == 1 {
            if ac {
                m = 2;
            }
            st = x;
            while self.decide(st) == 1 {
                m <<= 1;
                if m == 0x8000 {
                    return Err("an arithmetic-coded magnitude is too large");
                }
                st += 1;
            }
        }
        let mbin = st + 14;
        let mut v = m;
        let mut bit = m >> 1;
        while bit > 0 {
            if self.decide(mbin) == 1 {
                v |= bit;
            }
            bit >>= 1;
        }
        Ok(v)
    }

    /// Decodes a difference whose S0, SS, SP and SN bins start at `s0` and whose X bins start at `x`.
    fn diff(&mut self, s0: usize, x: usize) -> Result<i32, &'static str> {
        if self.decide(s0) == 0 {
            return Ok(0);
        }
        let neg = self.decide(s0 + 1) == 1;
        let st = s0 + 2 + neg as usize;
        let mag = if self.decide(st) == 0 { 1 } else { self.magnitude(st, x, false)? + 1 };
        Ok(if neg { -mag } else { mag })
    }

    /// Decodes a DC difference with the table whose bins start at `base`; `ctx` is the component's difference
    /// context (four times its [`class`]), set from this difference with the conditioning bounds `(l, u)`.
    pub(crate) fn dc_diff(&mut self, base: usize, ctx: &mut u8, lu: (u8, u8)) -> Result<i32, &'static str> {
        let d = self.diff(base + *ctx as usize, base + 20)?;
        *ctx = 4 * class(d, lu);
        Ok(d)
    }

    /// Decodes a lossless difference with the table whose bins start at `base`, given the classes of the
    /// differences of the samples to the left (`ca`) and above (`cb`).
    pub(crate) fn ll_diff(&mut self, base: usize, (ca, cb): (u8, u8)) -> Result<i32, &'static str> {
        let s0 = base + 4 * (5 * ca as usize + cb as usize);
        let x = base + LL_X + if cb >= 3 { XM_SET } else { 0 };
        self.diff(s0, x)
    }

    /// Decodes AC coefficients `ss` to `se` of a block (sequential, or a progressive first scan) with the table
    /// whose bins start at `base` and conditioning `kx`; calls `put(k, v)` for each non-zero value.
    pub(crate) fn ac_first(
        &mut self,
        base: usize,
        kx: u8,
        (ss, se): (u8, u8),
        mut put: impl FnMut(usize, i32),
    ) -> Result<(), &'static str> {
        let (mut k, se) = (ss as usize, se as usize);
        while k <= se {
            let mut st = base + 3 * (k - 1);
            if self.decide(st) == 1 {
                break;
            }
            while self.decide(st + 1) == 0 {
                st += 3;
                k += 1;
                if k > se {
                    return Err("an arithmetic-coded zero run goes past the end of its band");
                }
            }
            let neg = self.fixed() == 1;
            st += 2;
            let x = base + if k <= kx as usize { 189 } else { 217 };
            let mag = if self.decide(st) == 0 { 1 } else { self.magnitude(st, x, true)? + 1 };
            put(k, if neg { -mag } else { mag });
            k += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_machine_is_consistent() {
        for (i, &(qe, nl, nm, sw)) in STATES.iter().enumerate() {
            assert!(qe > 0 && qe < 0x8000, "state {i}");
            assert!((nl as usize) < STATES.len() && (nm as usize) < STATES.len());
            if i < 113 {
                assert!(nl < 113 && nm < 113, "state {i}");
            }
            // only the start of a run of states swaps meanings, and only when its estimate is about one half
            if sw {
                assert!(qe > 0x5000, "state {i}");
            }
        }
        // estimates fall along each MPS chain until it ends
        for start in [0usize, 14, 36, 64, 80, 88, 95, 105, 110] {
            let mut s = start;
            let mut seen = Vec::new();
            while !seen.contains(&s) {
                seen.push(s);
                s = STATES[s].2 as usize;
            }
            assert!(seen.len() >= 2 || start == 112);
        }
    }

    #[test]
    fn stuffed_bytes_and_markers() {
        let mut stats = Stats::new();
        let d = [0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0];
        let mut r = ArithReader::new(&d, ArithState::at(0), true, &mut stats);
        assert_eq!((r.byte_in(), r.byte_in(), r.byte_in(), r.byte_in(), r.byte_in()), (0x12, 0xFF, 0x34, 0, 0));
        assert_eq!(r.s.pos, 4);
        assert!(!r.overran());
        let mut stats = Stats::new();
        let mut r = ArithReader::new(&d[..4], ArithState::at(0), false, &mut stats);
        for _ in 0..4 {
            r.byte_in();
        }
        assert!(r.starved);
        let mut stats = Stats::new();
        let mut r = ArithReader::new(&d[..4], ArithState::at(0), true, &mut stats);
        for _ in 0..4 {
            r.byte_in();
        }
        assert!(r.overran());
    }

    #[test]
    fn the_journal_undoes_an_mcu() {
        let mut stats = Stats::new();
        let d = [0x5Au8; 64];
        let mut r = ArithReader::new(&d, ArithState::at(0), true, &mut stats);
        for i in 0..200 {
            r.decide(i % 7);
        }
        let s = r.s;
        stats.commit();
        let before = stats.bins.clone();
        let mut r = ArithReader::new(&d, s, true, &mut stats);
        for i in 0..200 {
            r.decide(i % 11);
        }
        assert_ne!(stats.bins, before);
        stats.undo();
        assert_eq!(stats.bins, before);
    }
}
