//! Canonical Huffman decoding tables (two levels: a primary table indexed by the next bits, with subtables for
//! longer codes).

/// Longest code DEFLATE allows.
pub(crate) const MAX_BITS: usize = 15;

/// A decoding table for one alphabet.
pub(crate) struct Table {
    /// Entries: 0 invalid; leaf `sym << 16 | len << 8 | 1`; subtable `offset << 16 | bits << 8 | 2`.
    t: Vec<u32>,
    pbits: u32,
    /// The longest code (0 when the alphabet has no codes).
    pub(crate) max_len: u32,
    sub: Vec<u8>,
}

/// What a lookup found.
pub(crate) enum Dec {
    /// A symbol and its code length.
    Hit(u32, u32),
    /// More bits are needed to tell.
    More,
    /// The bits are not a code of this table.
    Bad,
}

fn reverse(code: u32, len: u32) -> u32 {
    code.reverse_bits() >> (32 - len)
}

impl Table {
    /// An empty table for up to `syms` symbols with a `pbits`-bit primary table; all memory is reserved here.
    pub(crate) fn new(pbits: u32, syms: usize) -> Table {
        let cap = (1usize << pbits) + syms * (1usize << (MAX_BITS as u32 - pbits));
        Table { t: Vec::with_capacity(cap), pbits, max_len: 0, sub: vec![0; 1 << pbits] }
    }

    /// Builds the canonical code for `lens`. Incomplete codes are accepted only when `incomplete_ok` and the code
    /// is a single one-bit code (or empty).
    pub(crate) fn build(&mut self, lens: &[u8], incomplete_ok: bool) -> Result<(), &'static str> {
        let mut count = [0u32; MAX_BITS + 1];
        for &l in lens {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut left: i64 = 1;
        let mut max_len = 0;
        for (len, &c) in count.iter().enumerate().skip(1) {
            left = (left << 1) - c as i64;
            if left < 0 {
                return Err("over-subscribed code");
            }
            if c > 0 {
                max_len = len as u32;
            }
        }
        if left > 0 && (max_len > 1 || !incomplete_ok) {
            return Err("incomplete code");
        }
        let mut next = [0u32; MAX_BITS + 1];
        let mut code = 0;
        for bits in 1..=MAX_BITS {
            code = (code + count[bits - 1]) << 1;
            next[bits] = code;
        }
        let pbits = self.pbits;
        let pmask = (1u32 << pbits) - 1;
        self.max_len = max_len;
        self.t.clear();
        self.t.resize(1 << pbits, 0);
        self.sub.iter_mut().for_each(|s| *s = 0);
        // first pass: how deep each long-code prefix's subtable must be
        let mut codes = next;
        for &l in lens {
            let l = l as u32;
            if l > pbits {
                let rev = reverse(codes[l as usize], l);
                let p = (rev & pmask) as usize;
                self.sub[p] = self.sub[p].max((l - pbits) as u8);
            }
            if l > 0 {
                codes[l as usize] += 1;
            }
        }
        for p in 0..self.sub.len() {
            let sb = self.sub[p] as u32;
            if sb > 0 {
                let off = self.t.len() as u32;
                self.t[p] = (off << 16) | (sb << 8) | 2;
                self.t.resize(off as usize + (1 << sb), 0);
            }
        }
        let mut codes = next;
        for (sym, &l) in lens.iter().enumerate() {
            let l = l as u32;
            if l == 0 {
                continue;
            }
            let rev = reverse(codes[l as usize], l);
            codes[l as usize] += 1;
            let leaf = ((sym as u32) << 16) | (l << 8) | 1;
            if l <= pbits {
                let mut i = rev as usize;
                while i < 1 << pbits {
                    self.t[i] = leaf;
                    i += 1 << l;
                }
            } else {
                let e = self.t[(rev & pmask) as usize];
                let (off, sb) = ((e >> 16) as usize, (e >> 8) & 0xFF);
                let mut j = (rev >> pbits) as usize;
                while j < 1 << sb {
                    self.t[off + j] = leaf;
                    j += 1 << (l - pbits);
                }
            }
        }
        Ok(())
    }

    /// Looks up the code at the low end of `bits`, of which `have` are real.
    #[inline]
    pub(crate) fn decode(&self, bits: u64, have: u32) -> Dec {
        let mut e = self.t[(bits & ((1 << self.pbits) - 1)) as usize];
        if e & 3 == 2 {
            let sb = (e >> 8) & 0xFF;
            e = self.t[(e >> 16) as usize + ((bits >> self.pbits) & ((1 << sb) - 1)) as usize];
        }
        if e & 3 == 1 {
            let len = (e >> 8) & 0xFF;
            if len <= have {
                Dec::Hit(e >> 16, len)
            } else {
                Dec::More
            }
        } else if have >= self.max_len {
            Dec::Bad
        } else {
            Dec::More
        }
    }
}
