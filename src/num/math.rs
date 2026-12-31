//! Basic functions of `f64`: the same bits on every system, and within 0.51 units in the last place (ulp) of the exact
//! value (0.5 is the nearest `f64`), as measured against 50-digit values at tens of thousands of points each. ([`sin_pi`] is within 0.8 where
//! its result is under 2.3e-308, the smallest normal `f64`.) They take about three times as long as a system's own functions: some 15 to
//! 80 ns each.
//!
//! Angles are in radians, but for [`sin_pi`] and [`cos_pi`], which take half turns. Square roots are not here: `f64::sqrt`
//! gives the nearest `f64` on every system.
//!
//! Nothing panics. A result that is not defined, such as `ln(-1.0)`, is not a number (NaN), one that is too large is
//! infinite, and NaN gives NaN, except where the value does not matter: `pow(NaN, 0.0)` and `pow(1.0, NaN)` are 1, and
//! `hypot` of an infinity is infinite. Zeros keep their sign where the function passes through 0, as IEEE 754 has it.

use super::dd::{fast_two_sum, finish, frexp1, pow2, scalb, two_prod, two_sum, Dd};
use super::tables as t;

/// 1.5 * 2^52: added and taken away again, it rounds a number under 2^51 to a whole one (ties to even).
const ROUND: f64 = 6_755_399_441_055_744.0;

#[inline(always)]
fn round(x: f64) -> f64 {
    (x + ROUND) - ROUND
}

// ---- exp ----

/// `e^x` for |x| under 5000, as `2^m * (T + T * p)`: the table's `T` from 1 to 2, a small `p`, and `m`.
#[inline(always)]
fn exp_parts(x: Dd) -> (Dd, Dd, i32) {
    let k = round(x.hi * (128.0 * std::f64::consts::LOG2_E));
    let r = two_sum(x.hi - k * t::LN2_128[0], -k * t::LN2_128[1]);
    let r = fast_two_sum(r.hi, r.lo + (x.lo - k * t::LN2_128[2]));
    exp_tail(k as i32, r)
}

/// The same for `2^(k/128) * e^r`, with |r| at most about 0.0028.
#[inline(always)]
fn exp_tail(k: i32, r: Dd) -> (Dd, Dd, i32) {
    let h = r.hi;
    let h2 = h * h;
    let q = h2 * 0.5 + h2 * h * ((1.0 / 6.0 + h * (1.0 / 24.0)) + h2 * (1.0 / 120.0 + h * (1.0 / 720.0)));
    // the square's half once more with what r.lo adds to it
    let p = fast_two_sum(h, r.lo + h * r.lo + q);
    (t::EXP2[(k & 127) as usize], p, k >> 7)
}

/// `e^x` as `2^m` times a number from 1 to 2 or so, for |x| under 5000.
#[inline(always)]
pub(super) fn exp_dd(x: Dd) -> (Dd, i32) {
    let (tab, p, m) = exp_parts(x);
    let tp = tab.mul(p);
    let s = fast_two_sum(tab.hi, tp.hi);
    (fast_two_sum(s.hi, s.lo + (tab.lo + tp.lo)), m)
}

/// `e^x - 1`, for |x| under 60.
#[inline(always)]
pub(super) fn exp_m1_dd(x: Dd) -> Dd {
    let (tab, p, m) = exp_parts(x);
    if m == 0 && tab.hi == 1.0 {
        // (p has only the digits of r^2/2 that an f64 holds, enough here)
        return p;
    }
    let tab = tab.scale(pow2(m));
    two_sum(tab.hi, -1.0).add(tab.mul(p)).add_f(tab.lo)
}

/// `e` to the power `x`.
///
/// ```
/// use brightkiln::num::math::exp;
/// assert_eq!(exp(1.0), std::f64::consts::E);
/// assert_eq!(exp(f64::NEG_INFINITY), 0.0);
/// ```
pub fn exp(x: f64) -> f64 {
    if x.abs() < 1e-17 {
        return 1.0 + x;
    }
    if !(-746.0..=710.0).contains(&x) {
        return if x > 0.0 {
            f64::INFINITY
        } else if x < 0.0 {
            0.0
        } else {
            f64::NAN
        };
    }
    let (y, m) = exp_dd(Dd::new(x));
    finish(y, m)
}

/// 2 to the power `x`; exact for whole numbers.
///
/// ```
/// assert_eq!(brightkiln::num::math::exp2(10.0), 1024.0);
/// ```
pub fn exp2(x: f64) -> f64 {
    if !(-1076.0..=1024.0).contains(&x) {
        return if x > 0.0 {
            f64::INFINITY
        } else if x < 0.0 {
            0.0
        } else {
            f64::NAN
        };
    }
    let k = round(x * 128.0);
    let (tab, p, m) = exp_tail(k as i32, t::LN2.mul_f(x - k / 128.0));
    let tp = tab.mul(p);
    let s = fast_two_sum(tab.hi, tp.hi);
    finish(fast_two_sum(s.hi, s.lo + (tab.lo + tp.lo)), m)
}

/// 10 to the power `x`; exact for whole numbers from 0 to 22, and the nearest `f64` for others.
///
/// ```
/// assert_eq!(brightkiln::num::math::exp10(-3.0), 0.001);
/// ```
pub fn exp10(x: f64) -> f64 {
    if !(-324.0..=309.0).contains(&x) {
        return if x > 0.0 {
            f64::INFINITY
        } else if x < 0.0 {
            0.0
        } else {
            f64::NAN
        };
    }
    if x.abs() < 1e-18 {
        return 1.0;
    }
    if x == x.trunc() {
        // 5^|x| by squaring: 10^23 is so near the middle between two f64s that it takes this
        let (mut n, mut p, mut y) = (x.abs() as u32, Dd::new(5.0), Dd::ONE);
        while n > 0 {
            if n & 1 == 1 {
                y = y.mul(p);
            }
            n >>= 1;
            if n > 0 {
                p = p.mul(p);
            }
        }
        let y = if x < 0.0 { Dd::ONE.div(y) } else { y };
        let (e, _) = frexp1(y.hi);
        return finish(y.scale(pow2(-e)), e + x as i32);
    }
    let (y, m) = exp_dd(t::LN10.mul_f(x));
    finish(y, m)
}

/// `e^x - 1`, exact to the last digit for small `x` too, where `exp(x) - 1.0` loses digits.
///
/// ```
/// assert_eq!(brightkiln::num::math::exp_m1(1e-20), 1e-20);
/// ```
pub fn exp_m1(x: f64) -> f64 {
    if x.abs() < 1e-17 {
        return x; // (-0.0 stays)
    }
    if x > 60.0 {
        return exp(x);
    }
    if x < -60.0 {
        return -1.0;
    }
    if x.is_nan() {
        return x;
    }
    exp_m1_dd(Dd::new(x)).f()
}

// ---- ln ----

/// `ln(1 + r)` for |r| at most 2^-8.
#[inline(always)]
pub(super) fn ln_1p_small(r: Dd) -> Dd {
    let h = r.hi;
    let r2 = r.mul(r);
    let r3 = r2.mul(r).mul(t::THIRD);
    let h2 = r2.hi;
    let tail = -h2
        * h2
        * ((0.25 - h * 0.2) + h2 * ((1.0 / 6.0 - h * (1.0 / 7.0)) + h2 * ((0.125 - h * (1.0 / 9.0)) + h2 * 0.1)));
    r.add(r2.scale(-0.5)).add(fast_two_sum(r3.hi, r3.lo + tail))
}

/// `ln(x)` of a positive, normal number as `(m, l)`: `m * ln 2 + l`, `l` from -0.36 to 0.36.
#[inline(always)]
fn ln_parts(x: Dd) -> (i32, Dd) {
    let (mut m, mut z) = frexp1(x.hi);
    if z > std::f64::consts::SQRT_2 {
        z *= 0.5;
        m += 1;
    }
    let j = (((z - 0.703125) * 256.0 + 0.5) as usize).min(183);
    let (c, l) = t::LN[j];
    let p = two_prod(z, c);
    let mut lo = p.lo;
    if x.lo != 0.0 {
        lo += x.lo * pow2(-m) * c;
    }
    let s = ln_1p_small(two_sum(p.hi - 1.0, lo));
    (m, if j == 76 { s } else { l.add(s) })
}

/// `ln(x)` of a positive, normal number, quickly, and how far off it can be: some 2^-69.
#[inline(always)]
fn ln_quick(x: f64) -> (Dd, f64) {
    let (mut m, mut z) = frexp1(x);
    if z > std::f64::consts::SQRT_2 {
        z *= 0.5;
        m += 1;
    }
    let j = (((z - 0.703125) * 256.0 + 0.5) as usize).min(183);
    let (c, l) = t::LN[j];
    // c has 12 bits, so both products are exact
    let top = f64::from_bits(z.to_bits() & !0xFFF_FFFF);
    let r = two_sum(top * c - 1.0, (z - top) * c);
    let h = r.hi;
    let h2 = h * h;
    let tail = h2 * h * ((1.0 / 3.0 - h * 0.25) + h2 * ((0.2 - h * (1.0 / 6.0)) + h2 * (1.0 / 7.0 - h * 0.125)));
    let m = f64::from(m);
    let a = two_sum(m * t::LN2_PARTS[0], l.hi);
    let b = two_sum(a.hi, h);
    let lo = (tail - 0.5 * h2) + (a.lo + b.lo + (r.lo + l.lo + m * t::LN2_PARTS[1]));
    (fast_two_sum(b.hi, lo), h2 * pow2(-50) + b.hi.abs() * pow2(-85))
}

/// `ln(x)` of a positive, normal number, to about 23 digits.
#[inline(always)]
pub(super) fn ln_dd(x: Dd) -> Dd {
    let (m, l) = ln_parts(x);
    if m == 0 {
        return l;
    }
    let m = f64::from(m);
    two_sum(m * t::LN2_PARTS[0], m * t::LN2_PARTS[1]).add(l)
}

/// `ln(1 + x)` for `x` over -1.
#[inline(always)]
pub(super) fn ln_1p_dd(x: Dd) -> Dd {
    if x.hi.abs() < 0.0035 {
        return ln_1p_small(x);
    }
    ln_dd(Dd::ONE.add(x))
}

/// What the logarithms share: their special values, and a subnormal number made normal.
#[inline(always)]
fn ln_args(x: f64) -> Result<(f64, i32), f64> {
    if (f64::MIN_POSITIVE..f64::INFINITY).contains(&x) {
        Ok((x, 0))
    } else if x == 0.0 {
        Err(f64::NEG_INFINITY)
    } else if x > 0.0 && x < 1.0 {
        Ok((x * pow2(54), -54))
    } else if x < 0.0 {
        Err(f64::NAN)
    } else {
        Err(x)
    }
}

/// The natural logarithm (to base `e`).
///
/// ```
/// use brightkiln::num::math::ln;
/// assert_eq!(ln(std::f64::consts::E), 1.0);
/// assert_eq!(ln(0.0), f64::NEG_INFINITY);
/// assert!(ln(-1.0).is_nan());
/// ```
pub fn ln(x: f64) -> f64 {
    match ln_args(x) {
        Ok((x, 0)) => {
            let (l, err) = ln_quick(x);
            match l.sure(err) {
                Some(y) => y,
                None => ln_dd(Dd::new(x)).f(),
            }
        }
        Ok((x, e)) => ln_dd(Dd::new(x)).add(t::LN2.mul_f(f64::from(e))).f(),
        Err(v) => v,
    }
}

/// The logarithm to base 2; exact for powers of 2.
///
/// ```
/// assert_eq!(brightkiln::num::math::log2(0.125), -3.0);
/// ```
pub fn log2(x: f64) -> f64 {
    match ln_args(x) {
        Ok((x, e)) => {
            if e == 0 {
                let (l, err) = ln_quick(x);
                if let Some(y) = l.mul(t::LOG2_E).sure(2.0 * err + l.hi.abs() * pow2(-90)) {
                    return y;
                }
            }
            let (m, l) = ln_parts(Dd::new(x));
            l.mul(t::LOG2_E).add_f(f64::from(m + e)).f()
        }
        Err(v) => v,
    }
}

/// The logarithm to base 10; exact for powers of 10.
///
/// ```
/// assert_eq!(brightkiln::num::math::log10(1000.0), 3.0);
/// ```
pub fn log10(x: f64) -> f64 {
    match ln_args(x) {
        Ok((x, e)) => {
            if e == 0 {
                let (l, err) = ln_quick(x);
                if let Some(y) = l.mul(t::LOG10_E).sure(err + l.hi.abs() * pow2(-90)) {
                    return y;
                }
            }
            let l = ln_dd(Dd::new(x));
            let l = if e == 0 { l } else { l.add(t::LN2.mul_f(f64::from(e))) };
            l.mul(t::LOG10_E).f()
        }
        Err(v) => v,
    }
}

/// `ln(1 + x)`, exact to the last digit for small `x` too, where `ln(1.0 + x)` loses digits.
///
/// ```
/// assert_eq!(brightkiln::num::math::ln_1p(1e-20), 1e-20);
/// ```
pub fn ln_1p(x: f64) -> f64 {
    if x.abs() < 1e-17 {
        return x;
    }
    if x > -1.0 && x < f64::INFINITY {
        ln_1p_dd(Dd::new(x)).f()
    } else if x == -1.0 {
        f64::NEG_INFINITY
    } else if x < -1.0 {
        f64::NAN
    } else {
        x
    }
}

// ---- powers ----

/// `x` to the power `y`.
///
/// A negative `x` takes whole numbers for `y` only, and gives NaN for others. The special values are IEEE 754's: `pow(x, 0.0)` is 1
/// for every `x`, and `pow(0.0, y)` is infinite for negative `y`.
///
/// ```
/// use brightkiln::num::math::pow;
/// assert_eq!(pow(3.0, 4.0), 81.0);
/// assert_eq!(pow(-2.0, 3.0), -8.0);
/// assert!(pow(-2.0, 0.5).is_nan());
/// ```
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let whole = y.abs() >= pow2(53) || y as i64 as f64 == y;
    let odd = whole && y.abs() < pow2(53) && (y as i64) & 1 != 0;
    let ax = x.abs();
    let sign = if x.is_sign_negative() && odd { -1.0 } else { 1.0 };
    if y.is_infinite() {
        return if ax == 1.0 {
            1.0
        } else if (ax > 1.0) == (y > 0.0) {
            f64::INFINITY
        } else {
            0.0
        };
    }
    if ax == 0.0 || ax.is_infinite() {
        return sign * if (ax == 0.0) == (y > 0.0) { 0.0 } else { f64::INFINITY };
    }
    if x < 0.0 && !whole {
        return f64::NAN;
    }
    if ax == 1.0 {
        return sign;
    }
    let (ye, _) = frexp1(y);
    let (up, down) = (pow2(ye / 2), y * pow2(-(ye / 2))); // y itself can be huge or tiny: then ln x is the other
    if ax >= f64::MIN_POSITIVE {
        let (l, err) = ln_quick(ax);
        let l = l.scale(up).mul_f(down);
        if (1e-10..700.0).contains(&l.hi.abs()) {
            let (v, m) = exp_dd(l);
            // (2^-65: what exp_dd can be off)
            if let Some(v) = v.sure(v.hi * (err * y.abs() * 1.01 + pow2(-65))) {
                return sign * scalb(v, m);
            }
        }
    }
    let (ax, e) = if ax < f64::MIN_POSITIVE { (ax * pow2(54), -54.0) } else { (ax, 0.0) };
    let mut l = ln_dd(Dd::new(ax));
    if e != 0.0 {
        l = l.add(t::LN2.mul_f(e));
    }
    let rough = l.hi * y;
    if rough > 710.0 {
        return sign * f64::INFINITY;
    }
    if rough < -746.0 {
        return sign * 0.0;
    }
    if rough.abs() < 1e-17 {
        return sign * (1.0 + rough);
    }
    let (v, m) = exp_dd(l.scale(up).mul_f(down));
    sign * finish(v, m)
}

/// The cube root, of negative numbers too.
///
/// ```
/// assert_eq!(brightkiln::num::math::cbrt(-27.0), -3.0);
/// ```
pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let (ax, shift) = if x.abs() < f64::MIN_POSITIVE { (x.abs() * pow2(54), -18) } else { (x.abs(), 0) };
    let (e, z) = frexp1(ax);
    let third = e.div_euclid(3);
    let z = z * pow2(e.rem_euclid(3)); // from 1 to 8
                                       // a first guess (within 3 %), four steps of Newton's method, and one with exact products
    let mut y = 0.62 + z * (0.42 - z * (0.045 - z * 0.0022));
    for _ in 0..4 {
        y -= (y - z / (y * y)) * (1.0 / 3.0);
    }
    let r = two_prod(y, y).mul_f(y).add_f(-z);
    let y = fast_two_sum(y, -r.hi / (3.0 * y * y));
    (y.f() * pow2(third + shift)).copysign(x)
}

/// The square root of `x² + y²`: the length of (x, y), without overflowing on the way.
///
/// ```
/// use brightkiln::num::math::hypot;
/// assert_eq!(hypot(3.0, 4.0), 5.0);
/// assert!(hypot(1e200, 1e200) < 1.5e200); // (1e200 squared is too large for an f64)
/// ```
pub fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x == f64::INFINITY || y == f64::INFINITY {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (a, b) = if x > y { (x, y) } else { (y, x) };
    if b <= a * 1e-17 {
        return a + b;
    }
    let k = if a > 1e150 {
        600
    } else if b < 1e-140 {
        -600
    } else {
        0
    };
    let (a, b) = (a * pow2(-k), b * pow2(-k));
    let s = two_prod(a, a).add(two_prod(b, b)).sqrt();
    s.f() * pow2(k)
}

// ---- sine and cosine ----

/// The remainder of `x` by pi/2, from -pi/4 to pi/4, and which quarter turn it is in (from 0 to 3). `x` is finite.
#[inline(always)]
fn quarter(x: f64) -> (u32, Dd) {
    if x.abs() < 0.78 {
        return (0, Dd::new(x));
    }
    if x.abs() < 1e6 {
        let n = round(x * std::f64::consts::FRAC_2_PI);
        let p = t::PIO2_PARTS;
        let r = two_sum(x - n * p[0], -n * p[1]);
        let r = r.add_f(-n * p[2]).add(two_prod(-n, p[3]));
        return (n as i32 as u32 & 3, r);
    }
    let (q, r) = quarter_large(x.abs());
    if x < 0.0 {
        (q.wrapping_neg() & 3, -r)
    } else {
        (q, r)
    }
}

/// The same for a number over 1e6, with as many digits of 2/pi as it takes (in whole numbers).
#[inline(never)]
fn quarter_large(x: f64) -> (u32, Dd) {
    let (e, _) = frexp1(x);
    let m = (x.to_bits() & 0x000F_FFFF_FFFF_FFFF) | 0x0010_0000_0000_0000;
    let e = e - 52; // x = m * 2^e
                    // 256 bits of 2/pi from the one that is worth 2 in the product; those before are worth multiples of 4
    let from = e - 1 - 1; // (bit 0 is the first after the point, worth 1/2)
    let word = |i: i32| if (0..22).contains(&i) { t::TWO_OVER_PI[i as usize] } else { 0 };
    let bits = |at: i32| {
        let (i, s) = (at.div_euclid(64), at.rem_euclid(64) as u32);
        if s == 0 {
            word(i)
        } else {
            word(i) << s | word(i + 1) >> (64 - s)
        }
    };
    let w = [bits(from + 192), bits(from + 128), bits(from + 64), bits(from)]; // lowest first
    let mut p = [0u64; 4];
    let mut carry = 0u128;
    for (out, w) in p.iter_mut().zip(w) {
        let v = u128::from(w) * u128::from(m) + carry;
        *out = v as u64;
        carry = v >> 64;
    }
    // now p / 2^254 is x * 2/pi, without multiples of 4
    let q = (p[3] >> 62) + (p[3] >> 61 & 1);
    let mut neg = false;
    if p[3] >> 61 & 1 == 1 {
        // over a half: from the next quarter turn, backwards
        neg = true;
        let mut c = true;
        for v in &mut p {
            let (s, o) = (!*v).overflowing_add(u64::from(c));
            (*v, c) = (s, o);
        }
    }
    p[3] &= 0x3FFF_FFFF_FFFF_FFFF;
    let mut f = Dd::new(0.0);
    for (i, v) in p.iter().rev().enumerate() {
        let one = pow2(-62 - 64 * i as i32); // what the word's last bit is worth
        f = f.add_f((v >> 32) as f64 * 4_294_967_296.0 * one).add_f((v & 0xFFFF_FFFF) as f64 * one);
    }
    let r = f.mul(t::PIO2);
    (q as u32 & 3, if neg { -r } else { r })
}

/// An angle from -0.8 to 0.8 taken apart for the table: is it negative, the entry, what is left, and that part's sine and cosine less
/// the `s` and the 1 they start with.
#[inline(always)]
fn small_angle(r: Dd) -> (bool, usize, Dd, f64, f64) {
    let neg = r.hi < 0.0;
    let a = if neg { -r } else { r };
    let j = ((a.hi * 64.0 + 0.5) as usize).min(51);
    let s = two_sum(a.hi - j as f64 * (1.0 / 64.0), a.lo);
    let h = s.hi;
    let h2 = h * h;
    let sn = h * h2 * (-1.0 / 6.0 + h2 * (1.0 / 120.0 - h2 * (1.0 / 5040.0 - h2 * (1.0 / 362_880.0))));
    let cm = h2 * (-0.5 + h2 * (1.0 / 24.0 - h2 * (1.0 / 720.0 - h2 * (1.0 / 40_320.0)))) - h * s.lo;
    (neg, j, s, sn, cm)
}

/// The sine of an angle from -0.8 to 0.8.
#[inline(always)]
fn sin_small(r: Dd) -> Dd {
    let (neg, j, s, sn, cm) = small_angle(r);
    let y = if j == 0 {
        fast_two_sum(s.hi, s.lo + sn)
    } else {
        let (ts, tc) = t::SIN_COS[j];
        let a = tc.mul(s);
        let u = fast_two_sum(ts.hi, a.hi);
        fast_two_sum(u.hi, u.lo + (ts.lo + a.lo + (tc.hi * sn + ts.hi * cm)))
    };
    if neg {
        -y
    } else {
        y
    }
}

/// The cosine of an angle from -0.8 to 0.8.
#[inline(always)]
fn cos_small(r: Dd) -> Dd {
    let (_, j, s, sn, cm) = small_angle(r);
    if j == 0 {
        return fast_two_sum(1.0, cm);
    }
    let (ts, tc) = t::SIN_COS[j];
    let b = ts.mul(s);
    let v = fast_two_sum(tc.hi, -b.hi);
    fast_two_sum(v.hi, v.lo + (tc.lo - b.lo + (tc.hi * cm - ts.hi * sn)))
}

/// The sine of `q` quarter turns and `r`; the cosine is that of one quarter turn more.
#[inline(always)]
fn sin_turned(q: u32, r: Dd) -> Dd {
    let y = if q & 1 == 0 { sin_small(r) } else { cos_small(r) };
    if q & 2 == 0 {
        y
    } else {
        -y
    }
}

/// The sine and the cosine of an angle in radians, at once: the same numbers as [`sin`] and [`cos`], in little more time than
/// one of them.
///
/// ```
/// use brightkiln::num::math::{cos, sin, sin_cos};
/// assert_eq!(sin_cos(0.7), (sin(0.7), cos(0.7)));
/// ```
#[inline]
pub fn sin_cos(x: f64) -> (f64, f64) {
    if x.abs() < 1e-8 {
        return (x, 1.0 - 0.5 * x * x); // (what is left out is under half of the last digit)
    }
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    let (q, r) = quarter(x);
    (sin_turned(q, r).f(), sin_turned(q + 1, r).f())
}

/// The sine of an angle in radians. Exact to the last digit however large the angle is.
///
/// ```
/// use brightkiln::num::math::sin;
/// assert_eq!(sin(std::f64::consts::FRAC_PI_2), 1.0);
/// assert_eq!(sin(1e22), -0.8522008497671888);
/// ```
pub fn sin(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    let (q, r) = quarter(x);
    sin_turned(q, r).f()
}

/// The cosine of an angle in radians. Exact to the last digit however large the angle is.
///
/// ```
/// assert_eq!(brightkiln::num::math::cos(0.0), 1.0);
/// ```
pub fn cos(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        return 1.0 - 0.5 * x * x;
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    let (q, r) = quarter(x);
    sin_turned(q + 1, r).f()
}

/// The tangent of an angle in radians.
///
/// ```
/// assert_eq!(brightkiln::num::math::tan(0.0), 0.0);
/// ```
pub fn tan(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if !x.is_finite() {
        return f64::NAN;
    }
    let (q, r) = quarter(x);
    sin_turned(q, r).div_near(sin_turned(q + 1, r)).f()
}

/// The quarter turns and the rest, as [`quarter`] gives them, of `x` half turns; `x` is finite, and over 1e-300 in size.
#[inline(always)]
fn quarter_pi(x: f64) -> (u32, Dd) {
    let x = if x.abs() < 1e6 { x } else { x % 2.0 }; // (a remainder is exact)
    let q = round(x * 2.0);
    (q as i32 as u32 & 3, t::PI.mul_f(x - q * 0.5))
}

/// The sine of `x` half turns, for `x` as in [`quarter_pi`].
#[inline(always)]
pub(super) fn sin_pi_dd(x: f64) -> Dd {
    let (q, r) = quarter_pi(x);
    sin_turned(q, r)
}

/// The sine of `x` half turns, `sin(pi * x)`: exactly 0 at whole numbers, and exactly 1 or -1 halfway between.
///
/// ```
/// use brightkiln::num::math::sin_pi;
/// assert_eq!(sin_pi(0.5), 1.0);
/// assert_eq!(sin_pi(3.0), 0.0); // sin(3.0 * PI) is 3.7e-16
/// ```
pub fn sin_pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if x.abs() < 1e-150 {
        // (up, so that a subnormal number keeps its digits)
        return if x == 0.0 { x } else { t::PI.mul_f(x * pow2(200)).f() * pow2(-200) };
    }
    let s = sin_pi_dd(x).f();
    if s == 0.0 {
        0.0f64.copysign(x)
    } else {
        s
    }
}

/// The cosine of `x` half turns, `cos(pi * x)`: exactly 1 or -1 at whole numbers, and exactly 0 halfway between.
///
/// ```
/// assert_eq!(brightkiln::num::math::cos_pi(1.5), 0.0);
/// ```
pub fn cos_pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if x.abs() < 1e-150 {
        return 1.0;
    }
    let (q, r) = quarter_pi(x);
    sin_turned(q + 1, r).f() + 0.0 // (never -0.0)
}

/// The `n` parts of a full turn, clockwise as numbers on the unit circle: `exp(-2 pi i k / n)`, each correct to the last digit or nearly so.
/// Two short tables, in double precision, are multiplied for each.
pub(super) struct Turns {
    /// The bits of `k` that the first table is for.
    bits: u32,
    fine: Vec<(Dd, Dd)>,
    coarse: Vec<(Dd, Dd)>,
}

impl Turns {
    /// For `k` up to and with `last`, which is below `n`.
    pub(super) fn new(n: usize, last: usize) -> Result<Turns, super::NumError> {
        let bits = (usize::BITS - last.leading_zeros()).div_ceil(2);
        let angle = |k: usize| {
            // the nearest quarter turn, and what is left: (4 k - q n) / 4 n turns, which is 2 / 4 n of half a turn for each
            let q = (8 * k as u128 / n as u128).div_ceil(2);
            let rest = 4 * k as i128 - (q * n as u128) as i128;
            let r = t::PI.mul_f(rest as f64).div(Dd::new(2.0 * n as f64));
            let q = q as u32 & 3;
            (sin_turned(q + 1, r), -sin_turned(q, r))
        };
        let table = |len: usize, step: usize| {
            let mut v = super::array::room(len)?;
            v.extend((0..len).map(|k| angle(k * step)));
            Ok::<_, super::NumError>(v)
        };
        Ok(Turns { bits, fine: table(1 << bits, 1)?, coarse: table((last >> bits) + 1, 1 << bits)? })
    }

    /// `k` is not above `last`.
    #[inline]
    pub(super) fn at(&self, k: usize) -> super::Complex<f64> {
        let ((a, b), (c, d)) = (self.coarse[k >> self.bits], self.fine[k & ((1 << self.bits) - 1)]);
        // (an exact quarter turn comes out as 0 and a last digit of the double precision)
        let part = |x: Dd| if x.f().abs() < 1e-18 { 0.0 } else { x.f() };
        super::Complex::new(part(a.mul(c).sub(b.mul(d))), part(a.mul(d).add(b.mul(c))))
    }
}

// ---- the inverse functions ----

/// The angle whose tangent is `y / x`, for `0 <= y <= x`, with `x` from 0.9 to 4 or so.
#[inline(always)]
fn atan_ratio(y: Dd, x: Dd) -> Dd {
    let j = (y.hi / x.hi * 64.0 + 0.5) as usize;
    let c = j as f64 * (1.0 / 64.0);
    let q = if j == 0 { y.div_near(x) } else { y.sub(x.mul_f(c)).div_near(x.add(y.mul_f(c))) };
    let h = q.hi;
    let h2 = h * h;
    let tail = h * h2 * (-1.0 / 3.0 + h2 * (0.2 - h2 * (1.0 / 7.0 - h2 * (1.0 / 9.0 - h2 * (1.0 / 11.0)))));
    let a = fast_two_sum(h, q.lo + tail);
    if j == 0 {
        a
    } else {
        t::ATAN[j.min(64)].add(a)
    }
}

/// The angle of the point (x, y), both not negative and the larger from 0.9 to 4 or so: from 0 to pi/2.
#[inline(always)]
fn angle(y: Dd, x: Dd) -> Dd {
    if y.hi <= x.hi {
        atan_ratio(y, x)
    } else {
        t::PIO2.sub(atan_ratio(x, y))
    }
}

/// The angle of the point (x, y) from the positive x axis, from -pi to pi, whatever the signs.
///
/// ```
/// use brightkiln::num::math::atan2;
/// assert_eq!(atan2(1.0, -1.0), 3.0 * std::f64::consts::FRAC_PI_4);
/// assert_eq!(atan2(0.0, -1.0), std::f64::consts::PI);
/// ```
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (ay, ax) = (y.abs(), x.abs());
    let left = x.is_sign_negative();
    let a = if ay == 0.0 {
        Dd::new(0.0)
    } else if ax == 0.0 {
        t::PIO2
    } else if ay.is_infinite() || ax.is_infinite() {
        if ay == ax {
            t::PIO2.scale(0.5)
        } else if ay.is_infinite() {
            t::PIO2
        } else {
            Dd::new(0.0)
        }
    } else if ay < ax * 1e-18 {
        if !left {
            return y / ax;
        }
        Dd::new(ay / ax)
    } else if ax < ay * 1e-18 {
        t::PIO2.add_f(-ax / ay)
    } else {
        // both near 1, where products are exact
        let (big, _) = frexp1(ax.max(ay).max(f64::MIN_POSITIVE));
        let k = if big < -900 { 200 } else { 0 }; // (subnormal numbers up first)
        let (ay, ax) = (ay * pow2(k), ax * pow2(k));
        let (big, _) = frexp1(ax.max(ay));
        let (up, down) = (pow2(-(big / 2)), pow2(-(big - big / 2)));
        angle(Dd::new(ay * up * down), Dd::new(ax * up * down))
    };
    let a = if left { t::PI.sub(a) } else { a };
    a.f().copysign(y)
}

/// The angle whose tangent is `x`, from -pi/2 to pi/2.
///
/// ```
/// assert_eq!(brightkiln::num::math::atan(1.0), std::f64::consts::FRAC_PI_4);
/// ```
pub fn atan(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if a <= 1.0 {
        atan_ratio(Dd::new(a), Dd::ONE).f().copysign(x)
    } else {
        atan2(x, 1.0)
    }
}

/// `sqrt(1 - x²)` for |x| at most 1.
#[inline(always)]
fn other_side(x: f64) -> Dd {
    let p = two_prod(x, x);
    two_sum(1.0, -p.hi).add_f(-p.lo).sqrt()
}

/// The angle whose sine is `x`, from -pi/2 to pi/2; NaN if |x| is over 1.
///
/// ```
/// use brightkiln::num::math::asin;
/// assert_eq!(asin(1.0), std::f64::consts::FRAC_PI_2);
/// assert!(asin(1.1).is_nan());
/// ```
pub fn asin(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if a <= 1.0 {
        angle(Dd::new(a), other_side(a)).f().copysign(x)
    } else {
        f64::NAN
    }
}

/// The angle whose cosine is `x`, from 0 to pi; NaN if |x| is over 1.
///
/// ```
/// assert_eq!(brightkiln::num::math::acos(-1.0), std::f64::consts::PI);
/// ```
pub fn acos(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-18 {
        return t::PIO2.f();
    }
    if a <= 1.0 {
        let r = if a < 1e-8 { t::PIO2.add_f(-a) } else { angle(other_side(a), Dd::new(a)) };
        if x < 0.0 { t::PI.sub(r) } else { r }.f()
    } else {
        f64::NAN
    }
}

// ---- hyperbolic functions ----

/// `(e^|x| / 2, e^-|x| / 2)` and the power of two they are to be multiplied by, for |x| up to 711.
#[inline(always)]
fn half_exps(a: f64) -> (Dd, Dd, i32) {
    let (e, m) = exp_dd(Dd::new(a));
    let back = if m > 60 { Dd::new(0.0) } else { Dd::ONE.div_near(e).scale(pow2(-2 * m)) };
    (e, back, m - 1)
}

/// The hyperbolic sine.
///
/// ```
/// assert_eq!(brightkiln::num::math::sinh(0.0), 0.0);
/// ```
pub fn sinh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if a < 1.0 {
        let u = exp_m1_dd(Dd::new(a));
        return u.add(u.div_near(Dd::ONE.add(u))).scale(0.5).f().copysign(x);
    }
    if a > 711.0 || a.is_nan() {
        return x * f64::INFINITY;
    }
    let (e, back, m) = half_exps(a);
    finish(e.sub(back), m).copysign(x)
}

/// The hyperbolic cosine.
///
/// ```
/// assert_eq!(brightkiln::num::math::cosh(0.0), 1.0);
/// ```
pub fn cosh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-9 {
        return 1.0;
    }
    if a > 711.0 || a.is_nan() {
        return a * f64::INFINITY;
    }
    let (e, back, m) = half_exps(a);
    finish(e.add(back), m)
}

/// The hyperbolic tangent.
///
/// ```
/// assert_eq!(brightkiln::num::math::tanh(100.0), 1.0);
/// ```
pub fn tanh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if a > 22.0 {
        return 1.0f64.copysign(x);
    }
    if a.is_nan() {
        return x;
    }
    let u = exp_m1_dd(Dd::new(2.0 * a));
    u.div_near(u.add_f(2.0)).f().copysign(x)
}

/// The number whose hyperbolic sine is `x`.
///
/// ```
/// assert_eq!(brightkiln::num::math::asinh(0.0), 0.0);
/// ```
pub fn asinh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if !x.is_finite() {
        return x;
    }
    if a > 1e10 {
        return ln_dd(Dd::new(a)).add(t::LN2).f().copysign(x);
    }
    let sq = two_prod(a, a);
    let root = sq.add_f(1.0).sqrt();
    ln_1p_dd(sq.div_near(root.add_f(1.0)).add_f(a)).f().copysign(x)
}

/// The number, not negative, whose hyperbolic cosine is `x`; NaN if `x` is under 1.
///
/// ```
/// assert_eq!(brightkiln::num::math::acosh(1.0), 0.0);
/// ```
pub fn acosh(x: f64) -> f64 {
    if x == f64::INFINITY {
        return x;
    }
    if x > 1e10 {
        return ln_dd(Dd::new(x)).add(t::LN2).f();
    }
    if x >= 1.0 {
        let u = two_sum(x, -1.0);
        if u.hi == 0.0 {
            return 0.0;
        }
        return ln_1p_dd(u.mul(u).add(u.scale(2.0)).sqrt().add(u)).f();
    }
    f64::NAN
}

/// The number whose hyperbolic tangent is `x`; NaN if |x| is over 1.
///
/// ```
/// assert_eq!(brightkiln::num::math::atanh(1.0), f64::INFINITY);
/// ```
pub fn atanh(x: f64) -> f64 {
    let a = x.abs();
    if a < 1e-8 {
        return x; // (what is left out is under half of the last digit)
    }
    if a < 1.0 {
        return ln_1p_dd(Dd::new(2.0 * a).div_near(two_sum(1.0, -a))).scale(0.5).f().copysign(x);
    }
    if a == 1.0 {
        return f64::INFINITY.copysign(x);
    }
    f64::NAN
}
