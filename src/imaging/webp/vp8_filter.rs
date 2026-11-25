//! The VP8 loop filters (RFC 6386 section 15), as libwebp runs them: the simple filter on luma only, the normal
//! filter on luma and chroma, each macroblock's left edge, inner vertical edges, top edge and inner horizontal
//! edges in that order, macroblock by macroblock.

use super::vp8::{MbRow, Yuv};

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
    let mut o = [0i16; 16];
    for (o, &v) in o.iter_mut().zip(&r[k]) {
        *o = v as i16;
    }
    o
}

/// `f` over the 16 lanes, as a plain loop (`array::from_fn` was left as a call: 4j2b1).
#[inline(always)]
fn map(f: impl Fn(usize) -> i16) -> L {
    let mut o = [0i16; 16];
    for (j, v) in o.iter_mut().enumerate() {
        *v = f(j);
    }
    o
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
    let x: [L; 8] = [lane(r, 0), lane(r, 1), lane(r, 2), lane(r, 3), lane(r, 4), lane(r, 5), lane(r, 6), lane(r, 7)];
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

/// A filter kernel over gathered lines; true when a pixel may have changed. The two kernels are plain structs
/// with an always-inlined `run`, so they inline into the gathering code (closures there were left as calls).
trait Kernel: Copy {
    fn run(self, r: &mut Lines) -> bool;
}

/// The simple filter at twice-the-limit-plus-one `t2`.
#[derive(Clone, Copy)]
struct Simple(i32);

impl Kernel for Simple {
    #[inline(always)]
    fn run(self, r: &mut Lines) -> bool {
        simple_k(r, self.0)
    }
}

/// The normal filter: `t2`, the interior limit, the high edge variance threshold, and whether it is a macroblock
/// edge.
#[derive(Clone, Copy)]
struct Normal(i32, i32, i32, bool);

impl Kernel for Normal {
    #[inline(always)]
    fn run(self, r: &mut Lines) -> bool {
        normal_k(r, self.0, self.1, self.2, self.3)
    }
}

#[cfg(test)]
impl<F: Fn(&mut Lines) -> bool + Copy> Kernel for F {
    fn run(self, r: &mut Lines) -> bool {
        self(r)
    }
}

/// Gathers the `n` (at most 16) lines across the edge whose first q0 pixel is `i`: a vertical edge (between
/// columns, lines `s` apart) or a horizontal one (between rows `s` apart); runs `f` and puts them back unless it
/// says nothing changed.
#[inline(always)]
fn edge(p: &mut [u8], i: usize, s: usize, vertical: bool, n: usize, f: impl Kernel) {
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
        if !f.run(&mut r) {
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
        if !f.run(&mut r) {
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
    edge(p, i, stride, vertical, n, Simple(2 * thresh + 1));
}

/// The normal filter along one edge (`mb`: a macroblock edge, else an inner one).
fn normal(p: &mut [u8], i: usize, stride: usize, vertical: bool, n: usize, f: &Params, mb: bool) {
    let thresh = if mb { f.limit + 4 } else { f.limit };
    edge(p, i, stride, vertical, n, Normal(2 * thresh + 1, f.ilevel, f.hev, mb));
}

struct Params {
    limit: i32,
    ilevel: i32,
    hev: i32,
}

/// Filters macroblock row `mby` (already reconstructed, the rows above filtered) of whole planes, `filter_type`
/// 1 (simple) or 2 (normal); the encoder's auto filter uses it (chroma planes may be empty for the simple filter).
pub(crate) fn row(filter_type: u8, finfo: &[FInfo], mby: usize, out: &mut Yuv) {
    let Yuv { y, u, v, ys, uvs } = out;
    let (ys, uvs) = (*ys, *uvs);
    fn split(p: &mut [u8], mby: usize, rows: usize, s: usize) -> (Option<&mut [u8]>, &mut [u8]) {
        let n = p.len();
        let (head, tail) = p.split_at_mut((mby * rows * s).min(n));
        let m = tail.len();
        let cur = &mut tail[..(rows * s).min(m)];
        if mby == 0 {
            (None, cur)
        } else {
            let at = head.len().saturating_sub(4 * s);
            (Some(&mut head[at..]), cur)
        }
    }
    let (ty, cy) = split(y, mby, 16, ys);
    let (tu, cu) = split(u, mby, 8, uvs);
    let (tv, cv) = split(v, mby, 8, uvs);
    let top = ty.map(|ty| [ty, tu.unwrap_or_default(), tv.unwrap_or_default()]);
    filter_mbs(filter_type, finfo, top, [cy, cu, cv], (ys, uvs));
}

/// Filters one decoded macroblock row with the bottom of the row above it (see [`super::vp8::filter`]).
pub(crate) fn mb_row(filter_type: u8, strides: (usize, usize), prev: Option<&mut MbRow>, cur: &mut MbRow) {
    let (ys, uvs) = strides;
    let top = prev.map(|p| {
        let (ly, lu, lv) = (p.y.len(), p.u.len(), p.v.len());
        [&mut p.y[ly - 4 * ys..], &mut p.u[lu - 4 * uvs..], &mut p.v[lv - 4 * uvs..]]
    });
    let MbRow { y, u, v, finfo } = cur;
    filter_mbs(filter_type, finfo, top, [y, u, v], strides);
}

/// The filter over one macroblock row: `top` holds the 4 rows just above it (luma, U, V), `cur` the row itself
/// (16 luma rows, 8 chroma rows).
fn filter_mbs(
    filter_type: u8,
    finfo: &[FInfo],
    mut top: Option<[&mut [u8]; 3]>,
    cur: [&mut [u8]; 3],
    strides: (usize, usize),
) {
    let (ys, uvs) = strides;
    let [y, u, v] = cur;
    for (mbx, f) in finfo.iter().enumerate() {
        if f.limit == 0 {
            continue;
        }
        let yo = mbx * 16;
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
            if let Some([ty, _, _]) = top.as_mut() {
                let t2 = 2 * (limit + 4) + 1;
                top_edge(ty, y, yo, ys, 16, Simple(t2));
            }
            if f.inner {
                for k in 1..4 {
                    simple(y, yo + 4 * k * ys, ys, false, 16, limit);
                }
            }
        } else {
            let pr = Params { limit, ilevel: f.ilevel as i32, hev: f.hev as i32 };
            let uo = mbx * 8;
            // U and V share the parameters: their 8 lines go through one 16-lane kernel
            if mbx > 0 {
                normal(y, yo, ys, true, 16, &pr, true);
                normal_uv((u, v), uo, uvs, true, &pr, true);
            }
            if f.inner {
                for k in 1..4 {
                    normal(y, yo + 4 * k, ys, true, 16, &pr, false);
                }
                normal_uv((u, v), uo + 4, uvs, true, &pr, false);
            }
            if let Some([ty, tu, tv]) = top.as_mut() {
                let t2 = 2 * (pr.limit + 4) + 1;
                let k = Normal(t2, pr.ilevel, pr.hev, true);
                top_edge(ty, y, yo, ys, 16, k);
                top_edge_uv((tu, tv), (u, v), uo, uvs, k);
            }
            if f.inner {
                for k in 1..4 {
                    normal(y, yo + 4 * k * ys, ys, false, 16, &pr, false);
                }
                normal_uv((u, v), uo + 4 * uvs, uvs, false, &pr, false);
            }
        }
    }
}

/// The normal filter along one edge of 8 pixels at `i` in both chroma planes, U in lanes 0 to 7 and V in 8 to 15
/// (the same pixels as two 8-lane calls: the planes are independent).
fn normal_uv((u, v): (&mut [u8], &mut [u8]), i: usize, s: usize, vertical: bool, f: &Params, mb: bool) {
    let thresh = if mb { f.limit + 4 } else { f.limit };
    let k = Normal(2 * thresh + 1, f.ilevel, f.hev, mb);
    let mut r: Lines = [[0; 16]; 8];
    if vertical {
        let line = |j: usize| i + j * s - 4;
        let mut w = [[0u64; 8]; 2];
        let [w0, w1] = &mut w;
        for (j, (a, b)) in w0.iter_mut().zip(w1.iter_mut()).enumerate() {
            let at = line(j);
            *a = u64::from_le_bytes(u[at..at + 8].try_into().unwrap());
            *b = u64::from_le_bytes(v[at..at + 8].try_into().unwrap());
        }
        transpose8(&mut w[0]);
        transpose8(&mut w[1]);
        for (k, row) in r.iter_mut().enumerate() {
            row[..8].copy_from_slice(&w[0][k].to_le_bytes());
            row[8..].copy_from_slice(&w[1][k].to_le_bytes());
        }
        if !k.run(&mut r) {
            return;
        }
        for (k, row) in r.iter().enumerate() {
            w[0][k] = u64::from_le_bytes(row[..8].try_into().unwrap());
            w[1][k] = u64::from_le_bytes(row[8..].try_into().unwrap());
        }
        transpose8(&mut w[0]);
        transpose8(&mut w[1]);
        for (j, (a, b)) in w[0].iter().zip(&w[1]).enumerate() {
            let at = line(j);
            u[at..at + 8].copy_from_slice(&a.to_le_bytes());
            v[at..at + 8].copy_from_slice(&b.to_le_bytes());
        }
    } else {
        let base = i - 4 * s;
        for (k, row) in r.iter_mut().enumerate() {
            row[..8].copy_from_slice(&u[base + k * s..base + k * s + 8]);
            row[8..].copy_from_slice(&v[base + k * s..base + k * s + 8]);
        }
        if !k.run(&mut r) {
            return;
        }
        for (k, row) in r.iter().enumerate().take(7).skip(1) {
            u[base + k * s..base + k * s + 8].copy_from_slice(&row[..8]);
            v[base + k * s..base + k * s + 8].copy_from_slice(&row[8..]);
        }
    }
}

/// The chroma planes' top edge at column `x` in one 16-lane kernel (see [`top_edge`] and [`normal_uv`]).
#[inline(always)]
fn top_edge_uv((tu, tv): (&mut [u8], &mut [u8]), (u, v): (&mut [u8], &mut [u8]), x: usize, s: usize, f: impl Kernel) {
    let mut r: Lines = [[0; 16]; 8];
    for (k, row) in r.iter_mut().enumerate() {
        let (a, b) =
            if k < 4 { (&tu[k * s + x..], &tv[k * s + x..]) } else { (&u[(k - 4) * s + x..], &v[(k - 4) * s + x..]) };
        row[..8].copy_from_slice(&a[..8]);
        row[8..].copy_from_slice(&b[..8]);
    }
    if !f.run(&mut r) {
        return;
    }
    for (k, row) in r.iter().enumerate().take(7).skip(1) {
        let (a, b) = if k < 4 {
            (&mut tu[k * s + x..], &mut tv[k * s + x..])
        } else {
            (&mut u[(k - 4) * s + x..], &mut v[(k - 4) * s + x..])
        };
        a[..8].copy_from_slice(&row[..8]);
        b[..8].copy_from_slice(&row[8..]);
    }
}

/// A macroblock's top edge, `n` pixels from column `x`: p3 to p0 are the 4 rows of `top` (the bottom of the row
/// above), q0 to q3 the first 4 rows of `cur`; runs `f` on the gathered lines and puts them back unless it says
/// nothing changed (as [`edge`] does for a horizontal edge inside one buffer).
#[inline(always)]
fn top_edge(top: &mut [u8], cur: &mut [u8], x: usize, s: usize, n: usize, f: impl Kernel) {
    let mut r: Lines = [[0; 16]; 8];
    for (k, row) in r.iter_mut().enumerate() {
        let src = if k < 4 { &top[k * s + x..] } else { &cur[(k - 4) * s + x..] };
        row[..n].copy_from_slice(&src[..n]);
    }
    if !f.run(&mut r) {
        return;
    }
    for (k, row) in r.iter().enumerate().take(7).skip(1) {
        let dst = if k < 4 { &mut top[k * s + x..] } else { &mut cur[(k - 4) * s + x..] };
        dst[..n].copy_from_slice(&row[..n]);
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

    /// U and V filtered together in 16 lanes give what two 8-line calls give, on every edge kind and at levels
    /// from light to strong, inside a plane and across the top edge.
    #[test]
    fn chroma_in_one_kernel_matches_each_plane_alone() {
        let s = 24;
        let mut seed = 99u32;
        let mut plane = |smooth: bool| -> Vec<u8> {
            (0..s * 12)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let base = if smooth { 100 + (i % s) as u32 * 3 } else { 0 };
                    (base + (seed >> 27)) as u8
                })
                .collect()
        };
        let mut changed = 0;
        for (limit, ilevel, hev) in [(5, 2, 0), (30, 6, 1), (90, 9, 2), (127, 63, 2)] {
            let pr = Params { limit, ilevel, hev };
            for smooth in [true, false] {
                for (vertical, mb) in [(true, true), (true, false), (false, true), (false, false)] {
                    let (u0, v0) = (plane(smooth), plane(!smooth));
                    let i = 4 * s + 8;
                    let (mut u1, mut v1) = (u0.clone(), v0.clone());
                    normal(&mut u1, i, s, vertical, 8, &pr, mb);
                    normal(&mut v1, i, s, vertical, 8, &pr, mb);
                    let (mut u2, mut v2) = (u0.clone(), v0.clone());
                    normal_uv((&mut u2, &mut v2), i, s, vertical, &pr, mb);
                    assert_eq!((&u2, &v2), (&u1, &v1), "{limit} {vertical} {mb} {smooth}");
                    changed += (u1 != u0) as usize;
                }
                // the top edge: 4 rows above in their own buffers
                let (tu0, tv0, u0, v0) = (plane(smooth), plane(smooth), plane(smooth), plane(!smooth));
                let t2 = 2 * (pr.limit + 4) + 1;
                let k = Normal(t2, pr.ilevel, pr.hev, true);
                let (mut tu1, mut tv1, mut u1, mut v1) = (tu0.clone(), tv0.clone(), u0.clone(), v0.clone());
                top_edge(&mut tu1[8 * s..], &mut u1, 8, s, 8, k);
                top_edge(&mut tv1[8 * s..], &mut v1, 8, s, 8, k);
                let (mut tu2, mut tv2, mut u2, mut v2) = (tu0.clone(), tv0.clone(), u0.clone(), v0.clone());
                top_edge_uv((&mut tu2[8 * s..], &mut tv2[8 * s..]), (&mut u2, &mut v2), 8, s, k);
                assert_eq!((tu2, tv2, u2, v2), (tu1, tv1, u1, v1));
            }
        }
        assert!(changed > 4, "the filters changed pixels");
    }

    /// The gather and scatter of a vertical edge match byte-by-byte ones, for 16 and 8 lines.
    #[test]
    fn vertical_edges_gather_and_scatter_each_line() {
        for n in [16usize, 8] {
            let s = 40;
            let p: Vec<u8> = (0..s * 20).map(|i| (i * 37 % 251) as u8).collect();
            let i = 2 * s + 12;
            let seen = std::cell::Cell::new(None);
            let mut q = p.clone();
            edge(&mut q, i, s, true, n, |r: &mut Lines| {
                seen.set(Some(*r));
                for row in r.iter_mut().take(7).skip(1) {
                    for b in row.iter_mut() {
                        *b = b.wrapping_add(1);
                    }
                }
                true
            });
            let seen = seen.get().unwrap();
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
