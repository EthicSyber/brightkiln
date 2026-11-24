//! Huffman coding of JPEG scans for the encoder: optimal tables from symbol counts (the standard's annex K.2,
//! limited to 16 bits as in K.3), the bit writer with byte stuffing and restart markers, and the four kinds of
//! scan (sequential, DC first and refinement, AC first and refinement with end-of-band runs, annex G).
//!
//! Each scan is walked by the same code twice when tables are optimized: once into a [`Counter`] that only counts
//! symbols, then into a [`Writer`] with the tables built from those counts.

use super::huffman::standard_table;

/// Where a scan's symbols go: four tables (DC 0 and 1, then AC 0 and 1, as `2 + id`).
pub(crate) trait Sink {
    /// One Huffman-coded symbol of table `t`.
    fn sym(&mut self, t: usize, s: u8);
    /// `n` (0 to 16) raw bits, the low bits of `v`.
    fn bits(&mut self, v: u32, n: u32);
    /// The end of a restart interval: pad to a byte and write RST`m`.
    fn restart(&mut self, m: u8);
}

/// Counts symbols per table.
pub(crate) struct Counter {
    pub(crate) freq: [[u64; 256]; 4],
}

impl Counter {
    pub(crate) fn new() -> Counter {
        Counter { freq: [[0; 256]; 4] }
    }
}

impl Sink for Counter {
    fn sym(&mut self, t: usize, s: u8) {
        self.freq[t][s as usize] += 1;
    }
    fn bits(&mut self, _v: u32, _n: u32) {}
    fn restart(&mut self, _m: u8) {}
}

/// A table for a DHT segment (code counts per length 1 to 16, symbols in code order) and its codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    pub(crate) counts: [u8; 16],
    pub(crate) vals: Vec<u8>,
    /// (code, length) by symbol; length 0 for symbols without a code.
    codes: Vec<(u16, u8)>,
}

impl Table {
    pub(crate) fn new(counts: [u8; 16], vals: Vec<u8>) -> Table {
        let mut codes = vec![(0u16, 0u8); 256];
        let (mut code, mut k) = (0u32, 0usize);
        for len in 1..=16u8 {
            for _ in 0..counts[len as usize - 1] {
                if let Some(&v) = vals.get(k) {
                    codes[v as usize] = (code as u16, len);
                }
                code += 1;
                k += 1;
            }
            code <<= 1;
        }
        Table { counts, vals, codes }
    }

    /// The standard's suggested table (annex K.3): DC or AC, table 0 (luma) or 1 (chroma).
    pub(crate) fn standard(ac: bool, id: usize) -> Table {
        let (c, v) = standard_table(ac, id);
        Table::new(c, v)
    }

    /// The optimal table for these counts, codes at most 16 bits long and none made of all ones (annex K.2 with
    /// its reserved symbol, then K.3's length adjustment). Symbols never counted get no code; a table with no
    /// counts at all gets one code, for symbol 0.
    pub(crate) fn optimal(freq: &[u64; 256]) -> Table {
        let mut f = [0u64; 257];
        f[..256].copy_from_slice(freq);
        if f.iter().all(|&v| v == 0) {
            f[0] = 1;
        }
        f[256] = 1; // the reserved symbol: no real code is all ones
        let mut size = [0usize; 257];
        let mut next = [usize::MAX; 257];
        loop {
            // the two smallest counts above zero; on a tie the larger symbol first, as annex K.2 does
            let mut c1 = usize::MAX;
            let mut c2 = usize::MAX;
            for i in 0..257 {
                if f[i] == 0 {
                    continue;
                }
                if c1 == usize::MAX || f[i] <= f[c1] {
                    c2 = c1;
                    c1 = i;
                } else if c2 == usize::MAX || f[i] <= f[c2] {
                    c2 = i;
                }
            }
            if c2 == usize::MAX {
                break;
            }
            f[c1] += f[c2];
            f[c2] = 0;
            let mut i = c1;
            loop {
                size[i] += 1;
                if next[i] == usize::MAX {
                    break;
                }
                i = next[i];
            }
            next[i] = c2;
            let mut i = c2;
            loop {
                size[i] += 1;
                if next[i] == usize::MAX {
                    break;
                }
                i = next[i];
            }
        }
        let mut bits = [0usize; 258];
        for &s in &size {
            if s > 0 {
                bits[s] += 1;
            }
        }
        // K.3: move codes longer than 16 bits up the tree
        let mut i = 257;
        while i > 16 {
            while bits[i] > 0 {
                let mut j = i - 2;
                while bits[j] == 0 {
                    j -= 1;
                }
                bits[i] -= 2;
                bits[i - 1] += 1;
                bits[j + 1] += 2;
                bits[j] -= 1;
            }
            i -= 1;
        }
        let mut i = 16;
        while bits[i] == 0 {
            i -= 1;
        }
        bits[i] -= 1; // drop the reserved symbol (the longest code)
        let mut counts = [0u8; 16];
        for (c, b) in counts.iter_mut().zip(&bits[1..17]) {
            *c = *b as u8;
        }
        // symbols by code length (the original lengths order them), then by value
        let mut order: Vec<(usize, u8)> = (0..256).filter(|&s| size[s] > 0).map(|s| (size[s], s as u8)).collect();
        order.sort_unstable();
        let vals: Vec<u8> = order.into_iter().map(|(_, s)| s).collect();
        Table::new(counts, vals)
    }

    /// The DHT body for this table as class `class` (0 DC, 1 AC) and id `id`.
    pub(crate) fn dht(&self, class: u8, id: u8, out: &mut Vec<u8>) {
        out.push((class << 4) | id);
        out.extend_from_slice(&self.counts);
        out.extend_from_slice(&self.vals);
    }
}

/// Writes entropy-coded data with the given tables.
pub(crate) struct Writer<'a> {
    pub(crate) out: &'a mut Vec<u8>,
    tables: [Option<&'a Table>; 4],
    acc: u64,
    n: u32,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(out: &'a mut Vec<u8>, tables: [Option<&'a Table>; 4]) -> Writer<'a> {
        Writer { out, tables, acc: 0, n: 0 }
    }

    fn put(&mut self, v: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.acc = (self.acc << len) | (v as u64 & ((1u64 << len) - 1));
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            let b = (self.acc >> self.n) as u8;
            self.out.push(b);
            if b == 0xFF {
                self.out.push(0);
            }
        }
        self.acc &= (1u64 << self.n) - 1;
    }

    /// Pads the last byte with one bits.
    pub(crate) fn flush(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put((1 << pad) - 1, pad);
        }
    }
}

impl Sink for Writer<'_> {
    fn sym(&mut self, t: usize, s: u8) {
        // every symbol a scan writes was counted for its table, or is in the standard tables
        let (code, len) = self.tables[t].map_or((0, 0), |tb| tb.codes[s as usize]);
        debug_assert!(len > 0, "symbol {s:#x} of table {t} has no code");
        self.put(code as u32, len as u32);
    }
    fn bits(&mut self, v: u32, n: u32) {
        self.put(v, n);
    }
    fn restart(&mut self, m: u8) {
        self.flush();
        self.out.extend_from_slice(&[0xFF, 0xD0 + (m & 7)]);
    }
}

/// The number of bits of `v`'s magnitude (its size category).
pub(crate) fn category(v: u32) -> u32 {
    32 - v.leading_zeros()
}

/// A coefficient's extra bits: the value for positive ones, its ones' complement for negative ones.
pub(crate) fn extra(v: i32, size: u32) -> u32 {
    if v >= 0 {
        v as u32
    } else {
        (v - 1) as u32 & ((1u32 << size) - 1)
    }
}

/// What a scan codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Sequential: every coefficient of each block at once.
    Sequential,
    /// The first DC scan of a progressive file (point transform `al`).
    DcFirst(u8),
    /// A DC refinement scan (one bit at `al`).
    DcRefine(u8),
    /// A first AC scan of coefficients `ss..=se` (point transform `al`).
    AcFirst(u8, u8, u8),
    /// An AC refinement scan of coefficients `ss..=se` (one bit at `al`).
    AcRefine(u8, u8, u8),
}

/// The running state of one scan: DC predictions per component in the scan, the end-of-band run and the
/// correction bits waiting for it.
pub(crate) struct State {
    pred: [i32; 4],
    eobrun: u32,
    pending: Vec<u8>,
    block_bits: Vec<u8>,
}

/// The most correction bits waited on before an end-of-band run is written out (as libjpeg allows).
const MAX_PENDING: usize = 1000 - 64 + 1;

impl State {
    pub(crate) fn new() -> State {
        State { pred: [0; 4], eobrun: 0, pending: Vec::new(), block_bits: Vec::new() }
    }

    /// Writes the end-of-band run and its correction bits, if any (`ac` is the scan's AC table).
    fn flush_eobrun<S: Sink>(&mut self, ac: usize, s: &mut S) {
        if self.eobrun > 0 {
            let nb = category(self.eobrun) - 1;
            s.sym(ac, (nb << 4) as u8);
            if nb > 0 {
                s.bits(self.eobrun & ((1 << nb) - 1), nb);
            }
            self.eobrun = 0;
            for &b in &self.pending {
                s.bits(b as u32, 1);
            }
            self.pending.clear();
        }
    }

    /// The end of a scan or of a restart interval: the run is written and the predictions reset.
    pub(crate) fn end_interval<S: Sink>(&mut self, ac: usize, s: &mut S) {
        self.flush_eobrun(ac, s);
        self.pred = [0; 4];
    }

    /// Codes one block (`coef` in zigzag order, already quantized) of the scan's component `slot`.
    pub(crate) fn block<S: Sink>(
        &mut self,
        kind: Kind,
        coef: &[i16; 64],
        slot: usize,
        dc: usize,
        ac: usize,
        s: &mut S,
    ) {
        match kind {
            Kind::Sequential => {
                self.dc(coef[0] as i32, slot, dc, s);
                let mut run = 0u32;
                for &c in &coef[1..] {
                    if c == 0 {
                        run += 1;
                        continue;
                    }
                    while run > 15 {
                        s.sym(ac, 0xF0);
                        run -= 16;
                    }
                    let v = c as i32;
                    let size = category(v.unsigned_abs());
                    s.sym(ac, ((run << 4) | size) as u8);
                    s.bits(extra(v, size), size);
                    run = 0;
                }
                if run > 0 {
                    s.sym(ac, 0x00);
                }
            }
            Kind::DcFirst(al) => self.dc((coef[0] as i32) >> al, slot, dc, s),
            Kind::DcRefine(al) => s.bits(((coef[0] as i32) >> al) as u32 & 1, 1),
            Kind::AcFirst(ss, se, al) => {
                let mut run = 0u32;
                for &c in &coef[ss as usize..=se as usize] {
                    let mag = c.unsigned_abs() as u32 >> al;
                    if mag == 0 {
                        run += 1;
                        continue;
                    }
                    self.flush_eobrun(ac, s);
                    while run > 15 {
                        s.sym(ac, 0xF0);
                        run -= 16;
                    }
                    let size = category(mag);
                    s.sym(ac, ((run << 4) | size) as u8);
                    let v = if c < 0 { !mag & ((1 << size) - 1) } else { mag };
                    s.bits(v, size);
                    run = 0;
                }
                if run > 0 {
                    self.eobrun += 1;
                    if self.eobrun == 0x7FFF {
                        self.flush_eobrun(ac, s);
                    }
                }
            }
            Kind::AcRefine(ss, se, al) => {
                let band = &coef[ss as usize..=se as usize];
                let mag = |c: i16| c.unsigned_abs() as u32 >> al;
                // the last coefficient that becomes nonzero in this scan
                let eob = band.iter().rposition(|&c| mag(c) == 1);
                let mut run = 0u32;
                self.block_bits.clear();
                for (k, &c) in band.iter().enumerate() {
                    let m = mag(c);
                    if m == 0 {
                        run += 1;
                        continue;
                    }
                    while run > 15 && eob.is_some_and(|e| k <= e) {
                        self.flush_eobrun(ac, s);
                        s.sym(ac, 0xF0);
                        run -= 16;
                        for &b in &self.block_bits {
                            s.bits(b as u32, 1);
                        }
                        self.block_bits.clear();
                    }
                    if m > 1 {
                        // already nonzero: a correction bit
                        self.block_bits.push((m & 1) as u8);
                        continue;
                    }
                    self.flush_eobrun(ac, s);
                    s.sym(ac, ((run << 4) | 1) as u8);
                    s.bits(if c < 0 { 0 } else { 1 }, 1);
                    for &b in &self.block_bits {
                        s.bits(b as u32, 1);
                    }
                    self.block_bits.clear();
                    run = 0;
                }
                if run > 0 || !self.block_bits.is_empty() {
                    self.eobrun += 1;
                    self.pending.extend_from_slice(&self.block_bits);
                    self.block_bits.clear();
                    if self.eobrun == 0x7FFF || self.pending.len() > MAX_PENDING {
                        self.flush_eobrun(ac, s);
                    }
                }
            }
        }
    }

    fn dc<S: Sink>(&mut self, v: i32, slot: usize, dc: usize, s: &mut S) {
        let diff = v - self.pred[slot];
        self.pred[slot] = v;
        let size = category(diff.unsigned_abs());
        s.sym(dc, size as u8);
        s.bits(extra(diff, size), size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::jpeg::huffman::HuffTable;

    #[test]
    fn optimal_tables_are_valid_and_limited() {
        // Fibonacci counts force lengths far past 16 before the adjustment
        let mut f = [0u64; 256];
        let (mut a, mut b) = (1u64, 1u64);
        for v in f.iter_mut().take(40) {
            *v = a;
            (a, b) = (b, a + b);
        }
        for freq in [f, [0; 256], [5; 256]] {
            let t = Table::optimal(&freq);
            assert!(HuffTable::new(&t.counts, &t.vals).is_ok());
            let n: usize = t.counts.iter().map(|&c| c as usize).sum();
            assert_eq!(n, t.vals.len());
            // the Kraft sum leaves room: no code is all ones
            let kraft: u64 = t.counts.iter().enumerate().map(|(i, &c)| (c as u64) << (15 - i)).sum();
            assert!(kraft < 1 << 16);
            for s in 0..256 {
                assert_eq!(t.codes[s].1 > 0, freq[s] > 0 || (s == 0 && freq.iter().all(|&v| v == 0)));
            }
        }
        // a single symbol gets a one-bit code
        let mut one = [0u64; 256];
        one[7] = 9;
        assert_eq!(Table::optimal(&one).codes[7], (0, 1));
    }

    #[test]
    fn standard_tables_code_every_symbol() {
        let t = Table::standard(true, 1);
        assert!(t.codes[0x00].1 > 0 && t.codes[0xF0].1 > 0 && t.codes[0xFA].1 > 0);
    }

    #[test]
    fn writer_stuffs_and_pads() {
        let t = Table::new([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], vec![0]);
        let mut out = Vec::new();
        let mut w = Writer::new(&mut out, [Some(&t), None, None, None]);
        w.bits(0xFF, 8);
        w.sym(0, 0);
        w.restart(9);
        assert_eq!(out, vec![0xFF, 0x00, 0x7F, 0xFF, 0xD1]);
    }
}
