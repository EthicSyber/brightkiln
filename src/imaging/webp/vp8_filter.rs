//! The VP8 loop filters (RFC 6386 section 15), as libwebp runs them: the simple filter on luma only, the normal
//! filter on luma and chroma, each macroblock's left edge, inner vertical edges, top edge and inner horizontal
//! edges in that order, macroblock by macroblock.

use super::vp8::Yuv;

/// A macroblock's filter parameters.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FInfo {
    /// The edge limit (0: not filtered).
    pub(crate) limit: u8,
    /// The interior limit.
    pub(crate) ilevel: u8,
    /// The high edge variance threshold.
    pub(crate) hev: u8,
    /// Whether the inner edges are filtered.
    pub(crate) inner: bool,
}

/// The pixels across an edge, gathered: `r[k][j]` is line `j` along the edge, `k` across it (p3, p2, p1, p0, q0,
/// q1, q2, q3). Kernels run over all 16 lanes without branches, so they vectorize.
type Lines = [[u8; 16]; 8];

/// Lanes as 16-bit values (every intermediate fits), so the kernels below are element-wise loops that vectorize.
type L = [i16; 16];

#[inline(always)]
fn lane(r: &Lines, k: usize) -> L {
    std::array::from_fn(|j| r[k][j] as i16)
}

#[inline(always)]
fn map(f: impl Fn(usize) -> i16) -> L {
    std::array::from_fn(f)
}

/// Whether any lane of the mask `m` is set.
#[inline(always)]
fn any(m: &L) -> bool {
    m.iter().fold(0, |a, &v| a | v) != 0
}

#[inline(always)]
fn put(r: &mut Lines, k: usize, v: &L, orig: &L, m: &L) {
    for j in 0..16 {
        r[k][j] = ((v[j] & m[j]) | (orig[j] & !m[j])).clamp(0, 255) as u8;
    }
}

/// -1 where `4 |p0 - q0| + |p1 - q1| <= t2`, else 0.
#[inline(always)]
fn edge_mask(p1: &L, p0: &L, q0: &L, q1: &L, t2: i16) -> L {
    map(|j| -((4 * (p0[j] - q0[j]).abs() + (p1[j] - q1[j]).abs() <= t2) as i16))
}

/// libwebp's 2-tap adjustment: p0 and q0 where `m` is set.
#[inline(always)]
fn two_tap(r: &mut Lines, p1: &L, p0: &L, q0: &L, q1: &L, m: &L) {
    let a = map(|j| 3 * (q0[j] - p0[j]) + (p1[j] - q1[j]).clamp(-128, 127));
    let np0 = map(|j| p0[j] + ((a[j] + 3) >> 3).clamp(-16, 15));
    let nq0 = map(|j| q0[j] - ((a[j] + 4) >> 3).clamp(-16, 15));
    put(r, 3, &np0, p0, m);
    put(r, 4, &nq0, q0, m);
}

/// libwebp's simple filter: the two pixels next to the edge where `4 |p0 - q0| + |p1 - q1| <= t2`. Returns false
/// when no pixel can have changed.
#[inline(always)]
fn simple_k(r: &mut Lines, t2: i32) -> bool {
    let (p1, p0, q0, q1) = (lane(r, 2), lane(r, 3), lane(r, 4), lane(r, 5));
    let m = edge_mask(&p1, &p0, &q0, &q1, t2 as i16);
    if !any(&m) {
        return false;
    }
    two_tap(r, &p1, &p0, &q0, &q1, &m);
    true
}

/// libwebp's normal filter: where the edge and interior limits allow, the 2-tap adjustment across a high edge
/// variance, else the 6-tap one on macroblock edges (`mb`) or the 4-tap one on inner edges. Returns false when no
/// pixel can have changed.
#[inline(always)]
fn normal_k(r: &mut Lines, t2: i32, it: i32, hev: i32, mb: bool) -> bool {
    let x: [L; 8] = std::array::from_fn(|k| lane(r, k));
    let [p3, p2, p1, p0, q0, q1, q2, q3] = &x;
    let (it, hev) = (it as i16, hev as i16);
    let e = edge_mask(p1, p0, q0, q1, t2 as i16);
    let ok = map(|j| {
        let d = |a: &L, b: &L| (a[j] - b[j]).abs();
        let inner = (d(p3, p2) <= it)
            & (d(p2, p1) <= it)
            & (d(p1, p0) <= it)
            & (d(q3, q2) <= it)
            & (d(q2, q1) <= it)
            & (d(q1, q0) <= it);
        e[j] & -(inner as i16)
    });
    if !any(&ok) {
        // nothing to filter: every put below would write the pixels back unchanged
        return false;
    }
    let hv = map(|j| -((((p1[j] - p0[j]).abs() > hev) | ((q1[j] - q0[j]).abs() > hev)) as i16));
    let m_hev = map(|j| ok[j] & hv[j]);
    let m_rest = map(|j| ok[j] & !hv[j]);
    if !any(&m_rest) {
        // no 6- or 4-tap lanes
    } else if mb {
        let a = map(|j| (3 * (q0[j] - p0[j]) + (p1[j] - q1[j]).clamp(-128, 127)).clamp(-128, 127));
        let a1 = map(|j| (27 * a[j] + 63) >> 7);
        let a2 = map(|j| (18 * a[j] + 63) >> 7);
        let a3 = map(|j| (9 * a[j] + 63) >> 7);
        put(r, 1, &map(|j| p2[j] + a3[j]), p2, &m_rest);
        put(r, 2, &map(|j| p1[j] + a2[j]), p1, &m_rest);
        put(r, 5, &map(|j| q1[j] - a2[j]), q1, &m_rest);
        put(r, 6, &map(|j| q2[j] - a3[j]), q2, &m_rest);
        let np0 = map(|j| p0[j] + a1[j]);
        let nq0 = map(|j| q0[j] - a1[j]);
        put(r, 3, &np0, p0, &m_rest);
        put(r, 4, &nq0, q0, &m_rest);
    } else {
        let a = map(|j| 3 * (q0[j] - p0[j]));
        let a1 = map(|j| ((a[j] + 4) >> 3).clamp(-16, 15));
        let a2 = map(|j| ((a[j] + 3) >> 3).clamp(-16, 15));
        let a3 = map(|j| (a1[j] + 1) >> 1);
        put(r, 2, &map(|j| p1[j] + a3[j]), p1, &m_rest);
        put(r, 5, &map(|j| q1[j] - a3[j]), q1, &m_rest);
        put(r, 3, &map(|j| p0[j] + a2[j]), p0, &m_rest);
        put(r, 4, &map(|j| q0[j] - a1[j]), q0, &m_rest);
    }
    if !any(&m_hev) {
        return true;
    }
    // the 2-tap lanes read the original pixels, which the lanes above left alone
    let (np0, nq0) = (lane(r, 3), lane(r, 4));
    let a = map(|j| 3 * (q0[j] - p0[j]) + (p1[j] - q1[j]).clamp(-128, 127));
    let h0 = map(|j| p0[j] + ((a[j] + 3) >> 3).clamp(-16, 15));
    let h1 = map(|j| q0[j] - ((a[j] + 4) >> 3).clamp(-16, 15));
    put(r, 3, &h0, &np0, &m_hev);
    put(r, 4, &h1, &nq0, &m_hev);
    true
}

/// Gathers the `n` (at most 16) lines across the edge whose first q0 pixel is `i`: a vertical edge (between
/// columns, lines `s` apart) or a horizontal one (between rows `s` apart); runs `f` and puts them back unless it
/// says nothing changed.
#[inline(always)]
fn edge(p: &mut [u8], i: usize, s: usize, vertical: bool, n: usize, f: impl FnOnce(&mut Lines) -> bool) {
    let mut r: Lines = [[0; 16]; 8];
    if vertical {
        // each line's 8 bytes as a word, two 8 x 8 byte transposes, then the rows of `r` (lines past `n` zero)
        let line = |j: usize| i + j * s - 4;
        let mut w = [[0u64; 8]; 2];
        for (j, ln) in (0..n).map(|j| (j, line(j))) {
            let v: &[u8; 8] = (&p[ln..ln + 8]).try_into().unwrap();
            w[j >> 3][j & 7] = u64::from_le_bytes(*v);
        }
        transpose8(&mut w[0]);
        transpose8(&mut w[1]);
        for (k, row) in r.iter_mut().enumerate() {
            row[..8].copy_from_slice(&w[0][k].to_le_bytes());
            row[8..].copy_from_slice(&w[1][k].to_le_bytes());
        }
        if !f(&mut r) {
            return;
        }
        for (k, row) in r.iter().enumerate() {
            w[0][k] = u64::from_le_bytes(row[..8].try_into().unwrap());
            w[1][k] = u64::from_le_bytes(row[8..].try_into().unwrap());
        }
        transpose8(&mut w[0]);
        transpose8(&mut w[1]);
        // p3 and q3 (the first and last bytes) are never changed, so whole lines go back
        for (j, ln) in (0..n).map(|j| (j, line(j))) {
            p[ln..ln + 8].copy_from_slice(&w[j >> 3][j & 7].to_le_bytes());
        }
    } else {
        let base = i - 4 * s;
        for (k, row) in r.iter_mut().enumerate() {
            row[..n].copy_from_slice(&p[base + k * s..base + k * s + n]);
        }
        if !f(&mut r) {
            return;
        }
        for (k, row) in r.iter().enumerate().take(7).skip(1) {
            p[base + k * s..base + k * s + n].copy_from_slice(&row[..n]);
        }
    }
}

/// Transposes the 8 x 8 bytes of `w` (byte `k` of word `j`, from the low byte, with byte `j` of word `k`):
/// 4-byte blocks across words 4 apart, then 2-byte blocks 2 apart, then bytes 1 apart.
#[inline(always)]
fn transpose8(w: &mut [u64; 8]) {
    for (d, m) in [(4, 0x0000_0000_FFFF_FFFFu64), (2, 0x0000_FFFF_0000_FFFF), (1, 0x00FF_00FF_00FF_00FF)] {
        let shift = 8 * d as u32;
        for j in (0..8).filter(|j| j & d == 0) {
            let (a, b) = (w[j], w[j + d]);
            let t = ((a >> shift) ^ b) & m;
            w[j + d] = b ^ t;
            w[j] = a ^ (t << shift);
        }
    }
}

/// The simple filter along one edge of `n` pixels at `i`: `vertical` for an edge between columns.
fn simple(p: &mut [u8], i: usize, stride: usize, vertical: bool, n: usize, thresh: i32) {
    edge(p, i, stride, vertical, n, |r| simple_k(r, 2 * thresh + 1));
}

/// The normal filter along one edge (`mb`: a macroblock edge, else an inner one).
fn normal(p: &mut [u8], i: usize, stride: usize, vertical: bool, n: usize, f: &Params, mb: bool) {
    let thresh = if mb { f.limit + 4 } else { f.limit };
    edge(p, i, stride, vertical, n, |r| normal_k(r, 2 * thresh + 1, f.ilevel, f.hev, mb));
}

struct Params {
    limit: i32,
    ilevel: i32,
    hev: i32,
}

/// Filters macroblock row `mby` (already reconstructed) of the planes, `filter_type` 1 (simple) or 2 (normal).
pub(crate) fn row(filter_type: u8, finfo: &[FInfo], mby: usize, out: &mut Yuv) {
    let Yuv { y, u, v, ys, uvs } = out;
    let (ys, uvs) = (*ys, *uvs);
    for (mbx, f) in finfo.iter().enumerate() {
        if f.limit == 0 {
            continue;
        }
        let yo = mby * 16 * ys + mbx * 16;
        let limit = f.limit as i32;
        if filter_type == 1 {
            if mbx > 0 {
                simple(y, yo, ys, true, 16, limit + 4);
            }
            if f.inner {
                for k in 1..4 {
                    simple(y, yo + 4 * k, ys, true, 16, limit);
                }
            }
            if mby > 0 {
                simple(y, yo, ys, false, 16, limit + 4);
            }
            if f.inner {
                for k in 1..4 {
                    simple(y, yo + 4 * k * ys, ys, false, 16, limit);
                }
            }
        } else {
            let pr = Params { limit, ilevel: f.ilevel as i32, hev: f.hev as i32 };
            let uo = mby * 8 * uvs + mbx * 8;
            if mbx > 0 {
                normal(y, yo, ys, true, 16, &pr, true);
                normal(u, uo, uvs, true, 8, &pr, true);
                normal(v, uo, uvs, true, 8, &pr, true);
            }
            if f.inner {
                for k in 1..4 {
                    normal(y, yo + 4 * k, ys, true, 16, &pr, false);
                }
                normal(u, uo + 4, uvs, true, 8, &pr, false);
                normal(v, uo + 4, uvs, true, 8, &pr, false);
            }
            if mby > 0 {
                normal(y, yo, ys, false, 16, &pr, true);
                normal(u, uo, uvs, false, 8, &pr, true);
                normal(v, uo, uvs, false, 8, &pr, true);
            }
            if f.inner {
                for k in 1..4 {
                    normal(y, yo + 4 * k * ys, ys, false, 16, &pr, false);
                }
                normal(u, uo + 4 * uvs, uvs, false, 8, &pr, false);
                normal(v, uo + 4 * uvs, uvs, false, 8, &pr, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_swaps_bytes_across_words() {
        let mut w: [u64; 8] = std::array::from_fn(|j| u64::from_le_bytes(std::array::from_fn(|k| (j * 8 + k) as u8)));
        transpose8(&mut w);
        for (j, &v) in w.iter().enumerate() {
            assert_eq!(v.to_le_bytes(), std::array::from_fn::<u8, 8, _>(|k| (k * 8 + j) as u8));
        }
    }

    /// The gather and scatter of a vertical edge match byte-by-byte ones, for 16 and 8 lines.
    #[test]
    fn vertical_edges_gather_and_scatter_each_line() {
        for n in [16usize, 8] {
            let s = 40;
            let p: Vec<u8> = (0..s * 20).map(|i| (i * 37 % 251) as u8).collect();
            let i = 2 * s + 12;
            let mut seen = None;
            let mut q = p.clone();
            edge(&mut q, i, s, true, n, |r| {
                seen = Some(*r);
                for row in r.iter_mut().take(7).skip(1) {
                    for b in row.iter_mut() {
                        *b = b.wrapping_add(1);
                    }
                }
                true
            });
            let seen = seen.unwrap();
            let mut want = p.clone();
            for j in 0..16 {
                for k in 0..8 {
                    let v = if j < n { p[i + j * s - 4 + k] } else { 0 };
                    assert_eq!(seen[k][j], v, "{n} lines: line {j} byte {k}");
                    if j < n && (1..7).contains(&k) {
                        want[i + j * s - 4 + k] = v.wrapping_add(1);
                    }
                }
            }
            assert_eq!(q, want);
        }
    }
}
