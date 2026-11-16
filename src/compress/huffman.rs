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

pub(crate) fn reverse(code: u32, len: u32) -> u32 {
    code.reverse_bits() >> (32 - len)
}

/// The canonical code of a list of code lengths (shared by DEFLATE and WebP's VP8L, which number codes the same
/// way).
pub(crate) struct Canon {
    /// How many codes have each length (`count[0]` is 0).
    pub(crate) count: [u32; MAX_BITS + 1],
    /// The code space left unused, in units of one `MAX_BITS`-long code shifted down to the longest length; 0 for
    /// a complete code, negative when over-subscribed.
    pub(crate) left: i64,
    /// The longest code (0 when there are none).
    pub(crate) max_len: u32,
    /// The first code of each length.
    pub(crate) next: [u32; MAX_BITS + 1],
}

/// Counts `lens` (each at most `MAX_BITS`) and finds the first canonical code of each length.
pub(crate) fn canon(lens: &[u8]) -> Canon {
    let mut count = [0u32; MAX_BITS + 1];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut left: i64 = 1;
    let mut max_len = 0;
    for (len, &c) in count.iter().enumerate().skip(1) {
        // once negative it stays negative, so the final value tells over-subscription
        left = (left << 1) - c as i64;
        if c > 0 {
            max_len = len as u32;
        }
    }
    let mut next = [0u32; MAX_BITS + 1];
    let mut code = 0;
    for bits in 1..=MAX_BITS {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    Canon { count, left, max_len, next }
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
        let Canon { left, max_len, next, .. } = canon(lens);
        if left < 0 {
            return Err("over-subscribed code");
        }
        if left > 0 && (max_len > 1 || !incomplete_ok) {
            return Err("incomplete code");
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

/// Canonical codes for `lens`, bit-reversed so they can be written least significant bit first.
pub(crate) fn rev_codes(lens: &[u8], codes: &mut [u16]) {
    let mut count = [0u32; MAX_BITS + 1];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; MAX_BITS + 1];
    let mut code = 0;
    for b in 1..=MAX_BITS {
        code = (code + count[b - 1]) << 1;
        next[b] = code;
    }
    for (c, &l) in codes.iter_mut().zip(lens) {
        *c = 0;
        if l > 0 {
            *c = reverse(next[l as usize], l as u32) as u16;
            next[l as usize] += 1;
        }
    }
}

#[derive(Clone, Copy)]
struct Node {
    w: u64,
    a: u32,
    b: u32,
}

/// Marks a leaf node (`a` is then the symbol).
const LEAF: u32 = u32::MAX;

/// Builds length-limited Huffman code lengths by package-merge, with all memory reserved up front.
pub(crate) struct LenBuilder {
    order: Vec<u16>,
    nodes: Vec<Node>,
    cur: Vec<u32>,
    next: Vec<u32>,
    stack: Vec<u32>,
}

impl LenBuilder {
    /// A builder for alphabets of up to `max_syms` symbols.
    pub(crate) fn new(max_syms: usize) -> LenBuilder {
        LenBuilder {
            order: Vec::with_capacity(max_syms),
            nodes: Vec::with_capacity(max_syms * (MAX_BITS + 1)),
            cur: Vec::with_capacity(2 * max_syms),
            next: Vec::with_capacity(2 * max_syms),
            stack: Vec::with_capacity(2 * max_syms * (MAX_BITS + 2)),
        }
    }

    /// Optimal code lengths of at most `limit` bits for `freq` into `lens` (0 for unused symbols). The code is
    /// always complete: with fewer than two used symbols the lowest unused symbols are added at length 1. Ties are
    /// broken by symbol number, so the result depends only on `freq` and `limit`.
    pub(crate) fn build(&mut self, freq: &[u32], limit: u32, lens: &mut [u8]) {
        debug_assert!(lens.len() == freq.len() && freq.len() >= 2 && freq.len() <= 1 << limit);
        lens.fill(0);
        self.order.clear();
        for (s, &f) in freq.iter().enumerate() {
            if f > 0 {
                self.order.push(s as u16);
            }
        }
        let n = self.order.len();
        if n < 2 {
            if n == 1 {
                lens[self.order[0] as usize] = 1;
            }
            let mut need = 2 - n;
            for l in lens.iter_mut() {
                if need == 0 {
                    break;
                }
                if *l == 0 {
                    *l = 1;
                    need -= 1;
                }
            }
            return;
        }
        self.order.sort_unstable_by_key(|&s| (freq[s as usize], s));
        self.nodes.clear();
        for &s in &self.order {
            self.nodes.push(Node { w: freq[s as usize] as u64, a: s as u32, b: LEAF });
        }
        self.cur.clear();
        self.cur.extend(0..n as u32);
        for _ in 1..limit {
            self.next.clear();
            let packs = self.cur.len() / 2;
            let (mut i, mut j) = (0, 0);
            while i < n || j < packs {
                let pw = if j < packs {
                    self.nodes[self.cur[2 * j] as usize].w + self.nodes[self.cur[2 * j + 1] as usize].w
                } else {
                    u64::MAX
                };
                if i < n && self.nodes[i].w <= pw {
                    self.next.push(i as u32);
                    i += 1;
                } else {
                    let (a, b) = (self.cur[2 * j], self.cur[2 * j + 1]);
                    self.nodes.push(Node { w: pw, a, b });
                    self.next.push(self.nodes.len() as u32 - 1);
                    j += 1;
                }
            }
            std::mem::swap(&mut self.cur, &mut self.next);
        }
        self.stack.clear();
        self.stack.extend_from_slice(&self.cur[..2 * n - 2]);
        while let Some(x) = self.stack.pop() {
            let node = self.nodes[x as usize];
            if node.b == LEAF {
                lens[node.a as usize] += 1;
            } else {
                self.stack.push(node.a);
                self.stack.push(node.b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(freq: &[u32], lens: &[u8]) -> u64 {
        freq.iter().zip(lens).map(|(&f, &l)| f as u64 * l as u64).sum()
    }

    fn kraft_complete(lens: &[u8]) -> bool {
        let s: u64 = lens.iter().filter(|&&l| l > 0).map(|&l| 1u64 << (MAX_BITS as u32 - l as u32)).sum();
        s == 1 << MAX_BITS
    }

    /// Best cost by trying every length vector (tiny alphabets only).
    fn brute(freq: &[u32], limit: u32) -> u64 {
        let used: Vec<u32> = freq.iter().copied().filter(|&f| f > 0).collect();
        let mut best = u64::MAX;
        let mut lens = vec![1u32; used.len()];
        loop {
            let k: u64 = lens.iter().map(|&l| 1u64 << (limit - l)).sum();
            if k <= 1 << limit {
                best = best.min(used.iter().zip(&lens).map(|(&f, &l)| f as u64 * l as u64).sum());
            }
            let mut i = 0;
            while i < lens.len() && lens[i] == limit {
                lens[i] = 1;
                i += 1;
            }
            if i == lens.len() {
                return best;
            }
            lens[i] += 1;
        }
    }

    /// Plain (unlimited) Huffman cost.
    fn huffman_cost(freq: &[u32]) -> u64 {
        let mut w: Vec<u64> = freq.iter().filter(|&&f| f > 0).map(|&f| f as u64).collect();
        let mut total = 0;
        while w.len() > 1 {
            w.sort_unstable_by_key(|&x| std::cmp::Reverse(x));
            let (a, b) = (w.pop().unwrap(), w.pop().unwrap());
            total += a + b;
            w.push(a + b);
        }
        total
    }

    #[test]
    fn package_merge_is_optimal() {
        let mut b = LenBuilder::new(300);
        let mut seed = 12345u64;
        let mut rnd = |m: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..3000 {
            let n = 2 + rnd(5) as usize;
            let limit = 3 + rnd(3) as u32;
            let freq: Vec<u32> = (0..n).map(|_| if rnd(4) == 0 { 0 } else { 1 + rnd(1000) as u32 }).collect();
            let mut lens = vec![0u8; n];
            b.build(&freq, limit, &mut lens);
            assert!(kraft_complete(&lens), "{freq:?} {lens:?}");
            assert!(lens.iter().all(|&l| l as u32 <= limit));
            if freq.iter().filter(|&&f| f > 0).count() >= 2 {
                assert_eq!(cost(&freq, &lens), brute(&freq, limit), "{freq:?} limit {limit}");
                assert!(freq.iter().zip(&lens).all(|(&f, &l)| (f > 0) == (l > 0)));
            }
        }
        for round in 0..300 {
            let n = 2 + rnd(286) as usize;
            let freq: Vec<u32> =
                (0..n).map(|_| if rnd(3) == 0 { 0 } else { 1 + rnd(1 << (1 + round % 20)) as u32 }).collect();
            let mut lens = vec![0u8; n];
            b.build(&freq, 15, &mut lens);
            assert!(kraft_complete(&lens));
            assert!(lens.iter().all(|&l| l <= 15));
            // the limit is never reached by these frequencies, so the result is plain Huffman's cost
            if freq.iter().filter(|&&f| f > 0).count() >= 2 && lens.iter().all(|&l| l < 15) {
                assert_eq!(cost(&freq, &lens), huffman_cost(&freq));
            }
        }
        // a Fibonacci-like spread is forced under the limit
        let fib: Vec<u32> = (0..30)
            .scan((1u32, 1u32), |s, _| {
                let v = s.0;
                *s = (s.1, s.0 + s.1);
                Some(v)
            })
            .collect();
        let mut lens = vec![0u8; 30];
        b.build(&fib, 15, &mut lens);
        assert!(kraft_complete(&lens) && lens.iter().all(|&l| l <= 15));
        assert_eq!(lens.iter().max(), Some(&15));
        b.build(&fib[..19], 7, &mut lens[..19]);
        assert!(lens[..19].iter().all(|&l| l <= 7));
    }

    #[test]
    fn tiny_alphabets_are_complete() {
        let mut b = LenBuilder::new(30);
        let mut lens = [9u8; 30];
        b.build(&[0; 30], 15, &mut lens);
        assert_eq!(&lens[..3], &[1, 1, 0]);
        let mut f = [0u32; 30];
        f[0] = 5;
        b.build(&f, 15, &mut lens);
        assert_eq!(&lens[..3], &[1, 1, 0]);
        f = [0; 30];
        f[7] = 5;
        b.build(&f, 15, &mut lens);
        assert_eq!((lens[0], lens[7], lens.iter().filter(|&&l| l > 0).count()), (1, 1, 2));
    }
}
