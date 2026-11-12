//! The 8 x 8 inverse DCT in integers only: two separable passes of the even/odd split of the 8-point transform,
//! with 20-bit constants, 10 extra fraction bits kept between the passes and one rounding at the end. The result is
//! within the IEEE 1180 accuracy limits (tested below) and the same on every machine.

/// `K[x][u]` = round(2^20 * c(u) / 2 * cos((2x + 1) u pi / 16)) with c(0) = 1 / sqrt(2), c(u) = 1 otherwise, for
/// x = 0..4; rows 7 - x are the same with odd columns negated.
const K: [[i64; 8]; 4] = [
    [370728, 514214, 484379, 435930, 370728, 291279, 200636, 102284],
    [370728, 435930, 200636, -102284, -370728, -514214, -484379, -291279],
    [370728, 291279, -200636, -514214, -370728, 102284, 484379, 435930],
    [370728, 102284, -484379, -291279, 370728, 435930, -200636, -514214],
];

/// The 4-point and 2-point versions of `K` for reduced output (`cos((2x + 1) u pi / 2N)`), all rows written out.
const K4: [[i64; 4]; 4] = [
    [370728, 484379, 370728, 200636],
    [370728, 200636, -370728, -484379],
    [370728, -200636, -370728, 484379],
    [370728, -484379, 370728, -200636],
];
const K2: [[i64; 2]; 2] = [[370728, 370728], [370728, -370728]];

/// Fraction bits of `K`.
const KB: u32 = 20;
/// Extra fraction bits kept between the passes.
const MID: u32 = 10;

/// The 8-point inverse transform of `f` (stride `step` from `at`), scaled by 2^`KB`.
#[inline]
fn pass(f: &[i64; 8], out: &mut [i64; 8]) {
    for x in 0..4 {
        let k = &K[x];
        let e = k[0] * f[0] + k[2] * f[2] + k[4] * f[4] + k[6] * f[6];
        let o = k[1] * f[1] + k[3] * f[3] + k[5] * f[5] + k[7] * f[7];
        out[x] = e + o;
        out[7 - x] = e - o;
    }
}

/// Inverse-transforms one block of dequantized coefficients in natural (row-major) order into rounded sample
/// differences (before the level shift). Coefficients should be within +-65536; they are clamped to that.
pub(crate) fn idct8x8(coef: &[i32; 64], out: &mut [i32; 64]) {
    let mut mid = [[0i64; 8]; 8];
    let half = 1i64 << (KB - MID - 1);
    for u in 0..8 {
        let mut f = [0i64; 8];
        let mut any = false;
        for (v, fv) in f.iter_mut().enumerate() {
            *fv = coef[v * 8 + u].clamp(-65536, 65535) as i64;
            any |= *fv != 0;
        }
        if !any {
            continue;
        }
        let mut col = [0i64; 8];
        pass(&f, &mut col);
        for y in 0..8 {
            mid[y][u] = (col[y] + half) >> (KB - MID);
        }
    }
    let half = 1i64 << (KB + MID - 1);
    for y in 0..8 {
        let mut row = [0i64; 8];
        pass(&mid[y], &mut row);
        for x in 0..8 {
            out[y * 8 + x] = ((row[x] + half) >> (KB + MID)) as i32;
        }
    }
}

fn k_small(n: usize, x: usize, u: usize) -> i64 {
    if n == 4 {
        K4[x][u]
    } else {
        K2[x][u]
    }
}

/// Inverse-transforms the top-left `n` x `n` dequantized coefficients (natural order, stride 8) into an `n` x `n`
/// block of rounded sample differences (row-major, in the first `n * n` entries of `out`), for output reduced by
/// 8 / `n`. `n` is 8, 4, 2 or 1; the block keeps the 8 x 8 block's mean, and 1 x 1 is exactly `(DC + 4) >> 3`.
pub(crate) fn idct_scaled(coef: &[i32; 64], n: usize, out: &mut [i32; 64]) {
    match n {
        8 => idct8x8(coef, out),
        1 => out[0] = (coef[0].clamp(-65536, 65535) + 4) >> 3,
        _ => {
            let mut mid = [[0i64; 4]; 4];
            let half = 1i64 << (KB - MID - 1);
            for u in 0..n {
                for (y, row) in mid.iter_mut().enumerate().take(n) {
                    let mut s = 0i64;
                    for v in 0..n {
                        s += k_small(n, y, v) * coef[v * 8 + u].clamp(-65536, 65535) as i64;
                    }
                    row[u] = (s + half) >> (KB - MID);
                }
            }
            let half = 1i64 << (KB + MID - 1);
            for y in 0..n {
                for x in 0..n {
                    let mut s = 0i64;
                    for (u, m) in mid[y].iter().enumerate().take(n) {
                        s += k_small(n, x, u) * m;
                    }
                    out[y * n + x] = ((s + half) >> (KB + MID)) as i32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cosine(x: usize, u: usize) -> f64 {
        let c = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
        c / 2.0 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()
    }

    #[test]
    fn constants_match_their_definition() {
        for (x, row) in K.iter().enumerate() {
            for (u, &k) in row.iter().enumerate() {
                assert_eq!(k, (cosine(x, u) * (1u64 << KB) as f64).round() as i64);
            }
        }
    }

    /// The IEEE 1180 test: random blocks in [-l, h], forward-transformed exactly and rounded, inverse-transformed
    /// by us and by a float reference, compared over 10 000 blocks per range and sign.
    #[test]
    fn meets_ieee_1180_accuracy() {
        let mut c = [[0f64; 8]; 8];
        for (x, row) in c.iter_mut().enumerate() {
            for (u, v) in row.iter_mut().enumerate() {
                *v = cosine(x, u);
            }
        }
        // separable 2-D transforms: `fwd` from samples to coefficients, else back
        let two_d = |inp: &[f64; 64], fwd: bool| {
            let k = |a: usize, b: usize| if fwd { c[b][a] } else { c[a][b] };
            let mut tmp = [0f64; 64];
            for r in 0..8 {
                for o in 0..8 {
                    tmp[r * 8 + o] = (0..8).map(|i| inp[r * 8 + i] * k(o, i)).sum();
                }
            }
            let mut out = [0f64; 64];
            for o in 0..8 {
                for col in 0..8 {
                    out[o * 8 + col] = (0..8).map(|i| tmp[i * 8 + col] * k(o, i)).sum();
                }
            }
            out
        };
        let mut seed = 1u64;
        let mut rnd = |l: i64, h: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            l + ((seed >> 33) % (h - l + 1) as u64) as i64
        };
        for &(l, h) in &[(256, 255), (5, 5), (300, 300)] {
            for sign in [1i64, -1] {
                let mut err_sum = [0i64; 64];
                let mut sq_sum = [0i64; 64];
                for _ in 0..10_000 {
                    let mut px = [0f64; 64];
                    for p in px.iter_mut() {
                        *p = (rnd(-l, h) * sign) as f64;
                    }
                    let f = two_d(&px, true);
                    let coef: [i32; 64] = std::array::from_fn(|i| (f[i].round() as i32).clamp(-2048, 2047));
                    let mut ours = [0i32; 64];
                    idct8x8(&coef, &mut ours);
                    let back = two_d(&coef.map(|v| v as f64), false);
                    for i in 0..64 {
                        let r = (back[i].round() as i64).clamp(-256, 255);
                        let d = (ours[i] as i64).clamp(-256, 255) - r;
                        assert!(d.abs() <= 1, "peak error {d}");
                        err_sum[i] += d;
                        sq_sum[i] += d * d;
                    }
                }
                let n = 10_000.0;
                for i in 0..64 {
                    assert!(sq_sum[i] as f64 / n <= 0.06);
                    assert!((err_sum[i] as f64 / n).abs() <= 0.015);
                }
                assert!(sq_sum.iter().sum::<i64>() as f64 / (64.0 * n) <= 0.02);
                assert!((err_sum.iter().sum::<i64>() as f64 / (64.0 * n)).abs() <= 0.0015);
            }
        }
    }

    /// The reduced transform's definition: `cos((2x + 1) u pi / 2N)` with the 8 x 8 transform's c(u) / 2.
    fn cosine_n(n: usize, x: usize, u: usize) -> f64 {
        let c = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
        c / 2.0 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / (2 * n) as f64).cos()
    }

    #[test]
    fn reduced_constants_match_their_definition() {
        for n in [4, 2] {
            for x in 0..n {
                for u in 0..n {
                    assert_eq!(k_small(n, x, u), (cosine_n(n, x, u) * (1u64 << KB) as f64).round() as i64);
                }
            }
        }
    }

    /// Reduced transforms against a float reference over the top-left coefficients: within 1 everywhere, and 1 x 1
    /// exactly the DC divided by 8 rounded half up.
    #[test]
    fn reduced_transforms_match_the_float_reference() {
        let mut seed = 7u64;
        let mut rnd = |l: i64, h: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            l + ((seed >> 33) % (h - l + 1) as u64) as i64
        };
        for round in 0..20_000 {
            let range = [64, 1024, 16384, 65536][round % 4];
            let coef: [i32; 64] = std::array::from_fn(|_| rnd(-range, range - 1) as i32);
            for n in [8usize, 4, 2, 1] {
                let mut ours = [0i32; 64];
                idct_scaled(&coef, n, &mut ours);
                for y in 0..n {
                    for x in 0..n {
                        let mut f = 0.0;
                        for v in 0..n {
                            for u in 0..n {
                                f += cosine_n(n, x, u) * cosine_n(n, y, v) * coef[v * 8 + u] as f64;
                            }
                        }
                        // 1 x 1 exactly, without float rounding at the halves
                        let want = if n == 1 { (coef[0] as i64 + 4).div_euclid(8) } else { (f + 0.5).floor() as i64 };
                        let d = ours[y * n + x] as i64 - want;
                        if n == 1 {
                            assert_eq!(d, 0, "1 x 1 of {}", coef[0]);
                        } else {
                            assert!(d.abs() <= 1, "{n} x {n}: error {d}");
                        }
                    }
                }
            }
        }
    }
}
