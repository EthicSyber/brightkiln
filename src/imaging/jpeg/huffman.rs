//! JPEG Huffman tables: canonical codes of 1 to 16 bits, decoded through a 9-bit lookup plus a per-length check.

/// Bits looked up at once.
const FAST: u32 = 9;

/// A decoding table built from a DHT segment's code counts and symbols.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HuffTable {
    /// By the next `FAST` bits: `length << 8 | symbol`, or 0 when the code is longer (or not a code).
    fast: Vec<u16>,
    /// The largest code of each length (index 1..=16), -1 when there is none.
    maxcode: [i32; 17],
    /// The smallest code of each length.
    mincode: [i32; 17],
    /// Where each length's symbols start in `vals`.
    valptr: [i32; 17],
    /// The symbols in code order.
    vals: Vec<u8>,
}

/// What looking up a code found.
pub(crate) enum Look {
    /// A symbol and its code length.
    Hit(u8, u32),
    /// The bits are not a code of this table.
    Bad,
}

impl HuffTable {
    /// Builds a table from the number of codes of each length 1..=16 and the symbols in code order.
    pub(crate) fn new(counts: &[u8; 16], vals: &[u8]) -> Result<HuffTable, &'static str> {
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        if total != vals.len() || total > 256 {
            return Err("bad Huffman table: the symbol count does not match the code counts");
        }
        let mut fast = vec![0u16; 1 << FAST];
        let mut maxcode = [-1i32; 17];
        let mut mincode = [0i32; 17];
        let mut valptr = [0i32; 17];
        let mut code: u32 = 0;
        let mut k = 0usize;
        for len in 1..=16u32 {
            let n = counts[len as usize - 1] as u32;
            if code + n > 1 << len {
                return Err("bad Huffman table: more codes than their lengths allow");
            }
            if n > 0 {
                valptr[len as usize] = k as i32;
                mincode[len as usize] = code as i32;
                for _ in 0..n {
                    if len <= FAST {
                        let shift = FAST - len;
                        let start = (code << shift) as usize;
                        let e = ((len as u16) << 8) | vals[k] as u16;
                        fast[start..start + (1 << shift)].fill(e);
                    }
                    code += 1;
                    k += 1;
                }
                maxcode[len as usize] = code as i32 - 1;
            }
            code <<= 1;
        }
        Ok(HuffTable { fast, maxcode, mincode, valptr, vals: vals.to_vec() })
    }

    /// Looks up the code at the top of `peek` (the next 16 bits, first bit highest).
    #[inline]
    pub(crate) fn look(&self, peek: u32) -> Look {
        let e = self.fast[(peek >> (16 - FAST)) as usize];
        if e != 0 {
            return Look::Hit(e as u8, (e >> 8) as u32);
        }
        for len in FAST + 1..=16 {
            let c = (peek >> (16 - len)) as i32;
            if c <= self.maxcode[len as usize] {
                let i = self.valptr[len as usize] + c - self.mincode[len as usize];
                return match self.vals.get(i as usize) {
                    Some(&s) => Look::Hit(s, len),
                    None => Look::Bad,
                };
            }
        }
        Look::Bad
    }
}

/// The JPEG standard's suggested tables (its annex K), used when a baseline file has no DHT segment (as many
/// motion-video frames do): (counts, symbols) for DC table 0, DC table 1, AC table 0, AC table 1.
pub(crate) fn standard_table(ac: bool, id: usize) -> ([u8; 16], Vec<u8>) {
    match (ac, id) {
        (false, 0) => ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], (0..12).collect()),
        (false, _) => ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], (0..12).collect()),
        (true, 0) => (
            [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D],
            ac_symbols(&[
                0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22,
                0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33,
                0x62, 0x72, 0x82,
            ]),
        ),
        (true, _) => (
            [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
            ac_symbols(&[
                0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13,
                0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62,
                0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1,
            ]),
        ),
    }
}

/// The suggested AC tables list their short codes' symbols first, then every other AC symbol (end of block, the
/// 16-zero run and run/size pairs with sizes 1 to 10) in increasing order.
fn ac_symbols(first: &[u8]) -> Vec<u8> {
    let mut v = first.to_vec();
    let all = std::iter::once(0x00u8)
        .chain(std::iter::once(0xF0))
        .chain((0..16u8).flat_map(|r| (1..=10u8).map(move |s| r << 4 | s)));
    let mut rest: Vec<u8> = all.filter(|s| !first.contains(s)).collect();
    rest.sort_unstable();
    v.extend(rest);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_tables_are_complete() {
        for ac in [false, true] {
            for id in 0..2 {
                let (c, v) = standard_table(ac, id);
                assert_eq!(c.iter().map(|&n| n as usize).sum::<usize>(), v.len());
                assert!(HuffTable::new(&c, &v).is_ok());
            }
        }
        let (_, v) = standard_table(true, 0);
        assert_eq!(&v[37..44], &[0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A]);
        assert_eq!(*v.last().unwrap(), 0xFA);
    }
}
