//! Vector kernels of the lossy encoder (4j2b): the forward and inverse 4x4 transforms on four lanes (a block's
//! rows or columns, with 4 x 4 transposes between the passes), quantization and dequantization on sixteen lanes
//! (a block's raster positions, with the zigzag order applied after or before), and squared errors. Each is a
//! plain loop over fixed-size arrays, so the compiler turns it into vector code (NEON, SSE2); each value's
//! arithmetic is exactly the scalar code's (`fdct`, `Matrix::quantize`, `dequant` and the decoder's `transform`,
//! all checked against it in the tests).

use super::vp8::{BPS, ZIGZAG};

/// Four lanes.
type V = [i32; 4];

#[inline(always)]
fn v(f: impl Fn(usize) -> i32) -> V {
    [f(0), f(1), f(2), f(3)]
}

#[inline(always)]
fn transpose(m: &[V; 4]) -> [V; 4] {
    [
        [m[0][0], m[1][0], m[2][0], m[3][0]],
        [m[0][1], m[1][1], m[2][1], m[3][1]],
        [m[0][2], m[1][2], m[2][2], m[3][2]],
        [m[0][3], m[1][3], m[2][3], m[3][3]],
    ]
}

/// The four lane groups as one raster block.
#[inline(always)]
fn flat(m: &[V; 4]) -> [i32; 16] {
    let [a, b, c, d] = *m;
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1], d[2], d[3]]
}

/// Four 16-bit lanes (the forward transform's values fit: residuals are at most 255, sums at most 16 320).
type W = [i16; 4];

#[inline(always)]
fn w(f: impl Fn(usize) -> i16) -> W {
    [f(0), f(1), f(2), f(3)]
}

#[inline(always)]
fn transpose16(m: &[W; 4]) -> [W; 4] {
    [
        [m[0][0], m[1][0], m[2][0], m[3][0]],
        [m[0][1], m[1][1], m[2][1], m[3][1]],
        [m[0][2], m[1][2], m[2][2], m[3][2]],
        [m[0][3], m[1][3], m[2][3], m[3][3]],
    ]
}

/// `a * ka + b * kb` of 16-bit lanes in 32 bits (a widening multiply-add).
#[inline(always)]
fn madd(a: W, ka: i32, b: W, kb: i32) -> V {
    v(|i| a[i] as i32 * ka + b[i] as i32 * kb)
}

/// libwebp's forward 4x4 transform of `src - pred` (both 4 x 4, `ss` and `ps` bytes per row), raster order. The
/// passes keep their values in 16 bits (each fits) and multiply into 32.
#[inline(always)]
pub(crate) fn fdct(src: &[u8], ss: usize, pred: &[u8], ps: usize) -> [i32; 16] {
    // the first pass runs along each row; lanes are the rows, so it reads the residual's columns
    let d = |k: usize| w(|i| src[i * ss + k] as i16 - pred[i * ps + k] as i16);
    let c = [d(0), d(1), d(2), d(3)];
    let a0 = w(|i| c[0][i] + c[3][i]);
    let a1 = w(|i| c[1][i] + c[2][i]);
    let a2 = w(|i| c[1][i] - c[2][i]);
    let a3 = w(|i| c[0][i] - c[3][i]);
    let t1 = madd(a2, 2217, a3, 5352);
    let t3 = madd(a3, 2217, a2, -5352);
    let t = [
        w(|i| (a0[i] + a1[i]) * 8),
        w(|i| ((t1[i] + 1812) >> 9) as i16),
        w(|i| (a0[i] - a1[i]) * 8),
        w(|i| ((t3[i] + 937) >> 9) as i16),
    ];
    // the second runs down each column: lanes are the columns
    let r = transpose16(&t);
    let b0 = w(|i| r[0][i] + r[3][i]);
    let b1 = w(|i| r[1][i] + r[2][i]);
    let b2 = w(|i| r[1][i] - r[2][i]);
    let b3 = w(|i| r[0][i] - r[3][i]);
    let o1 = madd(b2, 2217, b3, 5352);
    let o3 = madd(b3, 2217, b2, -5352);
    let o = [
        v(|i| (b0[i] as i32 + b1[i] as i32 + 7) >> 4),
        v(|i| ((o1[i] + 12000) >> 16) + (b3[i] != 0) as i32),
        v(|i| (b0[i] as i32 - b1[i] as i32 + 7) >> 4),
        v(|i| (o3[i] + 51000) >> 16),
    ];
    flat(&o)
}

#[inline(always)]
fn mul1(a: i32) -> i32 {
    (a.wrapping_mul(20091) >> 16).wrapping_add(a)
}

#[inline(always)]
fn mul2(a: i32) -> i32 {
    a.wrapping_mul(35468) >> 16
}

/// The decoder's inverse 4x4 transform of raster coefficients `c` (with its 32-bit wrapping) added to the 4 x 4
/// prediction at `pred` (`ps` bytes per row) and clamped: the reconstruction, 4 bytes per row. Whatever the
/// block's transform code, this is what the decoder's `transform` gives (a code below 3 only means the
/// coefficients it skips are zero).
#[inline(always)]
pub(crate) fn idct_add(c: &[i16; 16], pred: &[u8], ps: usize) -> [u8; 16] {
    // the first pass runs down each column: lanes are the columns
    let row = |k: usize| v(|i| c[4 * k + i] as i32);
    let r = [row(0), row(1), row(2), row(3)];
    let a = v(|i| r[0][i].wrapping_add(r[2][i]));
    let b = v(|i| r[0][i].wrapping_sub(r[2][i]));
    let cc = v(|i| mul2(r[1][i]).wrapping_sub(mul1(r[3][i])));
    let d = v(|i| mul1(r[1][i]).wrapping_add(mul2(r[3][i])));
    // t[4 i + k] is lane i of the k-th
    let t = [
        v(|i| a[i].wrapping_add(d[i])),
        v(|i| b[i].wrapping_add(cc[i])),
        v(|i| b[i].wrapping_sub(cc[i])),
        v(|i| a[i].wrapping_sub(d[i])),
    ];
    // the second along each row: lanes are the rows
    let q = transpose(&t);
    let dc = v(|i| q[0][i].wrapping_add(4));
    let a = v(|i| dc[i].wrapping_add(q[2][i]));
    let b = v(|i| dc[i].wrapping_sub(q[2][i]));
    let cc = v(|i| mul2(q[1][i]).wrapping_sub(mul1(q[3][i])));
    let d = v(|i| mul1(q[1][i]).wrapping_add(mul2(q[3][i])));
    // column k of the residual, lanes the rows
    let x = [
        v(|i| a[i].wrapping_add(d[i]) >> 3),
        v(|i| b[i].wrapping_add(cc[i]) >> 3),
        v(|i| b[i].wrapping_sub(cc[i]) >> 3),
        v(|i| a[i].wrapping_sub(d[i]) >> 3),
    ];
    let res = flat(&transpose(&x));
    let mut out = [0u8; 16];
    for j in 0..4 {
        let p: &[u8; 4] = pred[j * ps..j * ps + 4].try_into().expect("a whole row");
        for ((o, &pv), &r) in out[4 * j..4 * j + 4].iter_mut().zip(p).zip(&res[4 * j..4 * j + 4]) {
            *o = (pv as i32).wrapping_add(r).clamp(0, 255) as u8;
        }
    }
    out
}

/// The reconstruction of a block of transform `code` (as the decoder's `transform` takes it): the prediction
/// as it is (0), plus its DC alone (1), or plus the inverse transform.
#[inline(always)]
pub(crate) fn recon(code: u32, c: &[i16; 16], pred: &[u8], ps: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    match code {
        0 => {
            for j in 0..4 {
                out[4 * j..4 * j + 4].copy_from_slice(&pred[j * ps..j * ps + 4]);
            }
        }
        1 => {
            let dc = (c[0] as i32 + 4) >> 3;
            for j in 0..4 {
                for (o, &p) in out[4 * j..4 * j + 4].iter_mut().zip(&pred[j * ps..j * ps + 4]) {
                    *o = (p as i32 + dc).clamp(0, 255) as u8;
                }
            }
        }
        _ => out = idct_add(c, pred, ps),
    }
    out
}

/// A quantizer's per-position values (raster order), as `Matrix` holds them.
pub(crate) struct Quant<'a> {
    pub(crate) iq: &'a [u32; 16],
    pub(crate) bias: &'a [u32; 16],
    pub(crate) zthresh: &'a [u32; 16],
    pub(crate) sharpen: &'a [u32; 16],
}

/// The coding position of each raster position (the inverse of the zigzag order).
const UNZIGZAG: [usize; 16] = {
    let mut u = [0; 16];
    let mut n = 0;
    while n < 16 {
        u[ZIGZAG[n]] = n;
        n += 1;
    }
    u
};

/// Quantizes raster coefficients from coding position `first` into levels in coding order (0 before `first`), as
/// `Matrix::quantize`, with the level limit `max`.
#[inline(always)]
pub(crate) fn quantize(c: &[i32; 16], q: &Quant, first: usize, max: u32) -> [i16; 16] {
    let mut raster = [0i32; 16];
    for (j, o) in raster.iter_mut().enumerate() {
        let x = c[j];
        let coeff = x.unsigned_abs().wrapping_add(q.sharpen[j]);
        let level = (coeff.wrapping_mul(q.iq[j]).wrapping_add(q.bias[j]) >> 17).min(max) as i32;
        let level = if coeff > q.zthresh[j] && UNZIGZAG[j] >= first { level } else { 0 };
        *o = if x < 0 { -level } else { level };
    }
    let mut out = [0i16; 16];
    for (o, &j) in out.iter_mut().zip(&ZIGZAG) {
        *o = raster[j] as i16;
    }
    out
}

/// Dequantizes levels (coding order) from `first` into raster coefficients as the decoder does (wrapping to 16
/// bits); positions before `first` keep what `c` holds.
#[inline(always)]
pub(crate) fn dequant(lv: &[i16; 16], dq: [i32; 2], first: usize, c: &mut [i16; 16]) {
    for (j, o) in c.iter_mut().enumerate() {
        let n = UNZIGZAG[j];
        if n >= first {
            *o = (lv[n] as i32).wrapping_mul(dq[(n > 0) as usize]) as i16;
        }
    }
}

/// Sum of squared differences of `W` x `H` pixels (`sa`, `sb` bytes per row); a `u32` holds it up to 16 x 16.
#[inline(always)]
pub(crate) fn sse<const W: usize, const H: usize>(a: &[u8], sa: usize, b: &[u8], sb: usize) -> i64 {
    let mut s = 0u32;
    for j in 0..H {
        let ra: &[u8; W] = a[j * sa..j * sa + W].try_into().expect("a whole row");
        let rb: &[u8; W] = b[j * sb..j * sb + W].try_into().expect("a whole row");
        s += ra.iter().zip(rb).map(|(&x, &y)| ((x as i32 - y as i32) * (x as i32 - y as i32)) as u32).sum::<u32>();
    }
    s as i64
}

/// The offset of block `b` (of 16) in a work buffer whose 16 x 16 interior starts at `org`.
#[inline(always)]
pub(crate) fn at16(org: usize, b: usize) -> usize {
    org + (b >> 2) * 4 * BPS + (b & 3) * 4
}
