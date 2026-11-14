//! Deterministic elementary functions and the sRGB transfer curves.
//!
//! Everything here is built from `+ - * /`, `floor`/`round` and bit manipulation only, so results are the same on
//! every run on one machine and do not depend on the platform's maths library.

use std::sync::OnceLock;

const LN2_HI: f64 = 0.693_147_180_369_123_8;
const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
const LN2: f64 = std::f64::consts::LN_2;
const SQRT_HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// `2^k` for `k` in the normal exponent range.
fn pow2i(k: i64) -> f64 {
    f64::from_bits(((k + 1023) as u64) << 52)
}

/// Natural logarithm (NaN below zero, -inf at zero).
pub(crate) fn ln(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    let mut bits = x.to_bits();
    let mut e: i64 = 0;
    if (bits >> 52) & 0x7ff == 0 {
        // subnormal: scale into the normal range first
        bits = (x * pow2i(54)).to_bits();
        e -= 54;
    }
    e += ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023u64 << 52));
    // m is in [1, 2); bring it into [sqrt 0.5, sqrt 2)
    if m >= 2.0 * SQRT_HALF {
        m *= 0.5;
        e += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    // 2 * (s + s^3/3 + s^5/5 + ...), |s| < 0.1716
    let mut term = s;
    let mut sum = 0.0;
    let mut k = 1.0;
    for _ in 0..12 {
        sum += term / k;
        term *= s2;
        k += 2.0;
    }
    let ef = e as f64;
    ef * LN2_HI + (2.0 * sum + ef * LN2_LO)
}

/// e^x.
pub(crate) fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x > 709.78 {
        return f64::INFINITY;
    }
    if x < -745.2 {
        return 0.0;
    }
    let k = (x / LN2).round();
    let r = (x - k * LN2_HI) - k * LN2_LO;
    // Taylor series for |r| <= 0.35, Horner form
    let mut p = 1.0;
    let mut i = 16.0;
    while i >= 1.0 {
        p = 1.0 + r * p / i;
        i -= 1.0;
    }
    let k = k as i64;
    if k < -1022 {
        p * pow2i(k + 600) * pow2i(-600)
    } else if k > 1023 {
        p * pow2i(k - 1) * 2.0
    } else {
        p * pow2i(k)
    }
}

/// `x^y` for `x >= 0` (NaN for negative `x` unless `y` is zero).
pub(crate) fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 1.0;
    }
    if x == 0.0 {
        return if y > 0.0 { 0.0 } else { f64::INFINITY };
    }
    if x == 1.0 {
        return 1.0;
    }
    exp(y * ln(x))
}

/// cos(2πu): the angle is given in turns, which makes the reduction exact. (`sqrt`, used below, is IEEE
/// correctly rounded on every platform.)
pub(crate) fn cos_turns(u: f64) -> f64 {
    if !u.is_finite() {
        return f64::NAN;
    }
    let q = (4.0 * u).round();
    let r = (u - q * 0.25) * std::f64::consts::TAU;
    let z = r * r;
    // Taylor series on |r| <= pi/4, in Horner form
    let mut s = 0.0;
    let mut c = 0.0;
    for n in (1..=9).rev() {
        let n = n as f64;
        s = 1.0 - z * s / ((2.0 * n) * (2.0 * n + 1.0));
        c = 1.0 - z * c / ((2.0 * n - 1.0) * (2.0 * n));
    }
    let s = r * s;
    match ((q as i64) % 4 + 4) % 4 {
        0 => c,
        1 => -s,
        2 => -c,
        _ => s,
    }
}

/// atan(t) for t in 0..=1.
fn atan01(t: f64) -> f64 {
    // two argument halvings, atan(t) = 2 atan(t / (1 + sqrt(1 + t^2))), bring t below 0.2
    let mut t = t;
    for _ in 0..2 {
        t /= 1.0 + (1.0 + t * t).sqrt();
    }
    let z = t * t;
    // sum of (-1)^n z^n / (2n + 1), in Horner form
    let mut s = 0.0;
    for n in (0..16).rev() {
        let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
        s = sign / (2 * n + 1) as f64 + z * s;
    }
    4.0 * t * s
}

/// The angle of (`x`, `y`) in radians, in -pi..=pi (0 for the origin, NaN if either is NaN).
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, PI};
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (ax, ay) = (x.abs(), y.abs());
    if ax == 0.0 && ay == 0.0 {
        return 0.0;
    }
    let (t, swap) = if ax.is_infinite() && ay.is_infinite() {
        (1.0, false)
    } else if ay > ax {
        (ax / ay, true)
    } else {
        (ay / ax, false)
    };
    let mut a = atan01(t);
    if swap {
        a = FRAC_PI_2 - a;
    }
    if x < 0.0 {
        a = PI - a;
    }
    if y < 0.0 {
        -a
    } else {
        a
    }
}

/// Converts one sRGB-encoded value to linear light (exact sRGB curve; values outside 0..1 are mirrored about 0 and
/// continue the curve above 1).
pub fn srgb_to_linear(v: f32) -> f32 {
    srgb_to_linear_f64(v as f64) as f32
}

/// Converts one linear-light value to its sRGB encoding (the inverse of [`srgb_to_linear`]).
pub fn linear_to_srgb(v: f32) -> f32 {
    linear_to_srgb_f64(v as f64) as f32
}

pub(crate) fn srgb_to_linear_f64(v: f64) -> f64 {
    if v.is_nan() {
        return v;
    }
    let a = if v < 0.0 { -v } else { v };
    let r = if a <= 0.04045 { a / 12.92 } else { pow((a + 0.055) / 1.055, 2.4) };
    if v < 0.0 {
        -r
    } else {
        r
    }
}

pub(crate) fn linear_to_srgb_f64(v: f64) -> f64 {
    if v.is_nan() {
        return v;
    }
    let a = if v < 0.0 { -v } else { v };
    let r = if a <= 0.003_130_8 { a * 12.92 } else { 1.055 * pow(a, 1.0 / 2.4) - 0.055 };
    if v < 0.0 {
        -r
    } else {
        r
    }
}

/// Linear values of the 256 8-bit sRGB codes (the same as [`srgb_to_linear`] of `code / 255.0`).
pub(crate) fn srgb8_table() -> &'static [f32; 256] {
    static T: OnceLock<[f32; 256]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0.0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb_to_linear(i as f32 / 255.0);
        }
        t
    })
}

/// Linear values of the 65536 16-bit sRGB codes.
pub(crate) fn srgb16_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| (0..65536u32).map(|i| srgb_to_linear(i as f32 / 65535.0)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cos_and_atan2_match_std() {
        for i in 0..=10_000 {
            let u = i as f64 / 10_000.0;
            assert!((cos_turns(u) - (u * std::f64::consts::TAU).cos()).abs() < 1e-14, "cos {u}");
        }
        for i in -60..=60 {
            for j in -60..=60 {
                let (y, x) = (i as f64 * 0.37, j as f64 * 0.53);
                let want = if x == 0.0 && y == 0.0 { 0.0 } else { y.atan2(x) };
                assert!((atan2(y, x) - want).abs() < 1e-14, "atan2 {y} {x}");
            }
        }
        assert!((atan2(1e-300, 1.0)).abs() < 1e-299);
        assert!((atan2(f64::INFINITY, f64::INFINITY) - std::f64::consts::FRAC_PI_4).abs() < 1e-15);
        assert!(atan2(f64::NAN, 1.0).is_nan() && cos_turns(f64::NAN).is_nan());
    }

    fn rel(a: f64, b: f64) -> f64 {
        if a == b {
            0.0
        } else {
            ((a - b) / b).abs()
        }
    }

    #[test]
    fn ln_exp_pow_match_the_platform_closely() {
        let mut x = 1e-300f64;
        while x < 1e300 {
            assert!(rel(ln(x), x.ln()) < 1e-14 || (ln(x) - x.ln()).abs() < 1e-15, "ln {x}");
            x *= 1.37;
        }
        let mut y = -700.0f64;
        while y < 700.0 {
            assert!(rel(exp(y), y.exp()) < 1e-14, "exp {y}");
            y += 0.731;
        }
        for &(b, e) in &[(0.5, 2.4), (0.9, 1.0 / 2.4), (2.0, 10.0), (10.0, -3.0), (1e-5, 0.5)] {
            assert!(rel(pow(b, e), f64::powf(b, e)) < 1e-13, "pow {b} {e}");
        }
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(ln(1.0), 0.0);
        assert!(ln(-1.0).is_nan());
        assert_eq!(ln(0.0), f64::NEG_INFINITY);
        assert!(exp(-1000.0) == 0.0 && exp(1000.0).is_infinite());
        assert!(rel(exp(-740.0), (-740.0f64).exp()) < 1e-6);
        assert!(rel(ln(5e-320), (5e-320f64).ln()) < 1e-12);
    }

    #[test]
    fn srgb_curves_round_trip_every_8_and_16_bit_code() {
        for i in 0..65536u32 {
            let v = i as f32 / 65535.0;
            let back = (linear_to_srgb(srgb16_table()[i as usize]) * 65535.0).round() as u32;
            assert_eq!(back, i);
            assert_eq!(srgb_to_linear(v), srgb16_table()[i as usize]);
        }
        for i in 0..256u32 {
            let back = (linear_to_srgb(srgb8_table()[i as usize]) * 255.0).round() as u32;
            assert_eq!(back, i);
        }
        assert_eq!(srgb_to_linear(-0.5), -srgb_to_linear(0.5));
        assert!(linear_to_srgb(2.0) > 1.0);
        assert_eq!(linear_to_srgb(1.0), 1.0);
    }
}
