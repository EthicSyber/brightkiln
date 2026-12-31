//! The error function, the gamma and beta functions, and the incomplete ones, which the distributions of statistics are made of:
//! the same bits on every system.
//!
//! Measured against 50-digit values, in units in the last place (0.5 is the nearest `f64`): [`erf`], [`erfc`], [`gamma`], [`beta`],
//! [`ln_gamma`] and [`ln_beta`] are within 0.6 (0.8 where the result is under 2.3e-308, the smallest normal `f64`, and [`ln_gamma`] of
//! negative numbers loses digits where it crosses 0). The incomplete functions add up a series: [`gamma_p`] and [`gamma_q`] are within 30, and
//! [`beta_inc`] within 100, so 14 digits.
//!
//! Nothing panics. Outside a function's range the result is not a number (NaN), and NaN gives NaN.

use super::dd::{fast_two_sum, finish, frexp1, pow2, scalb, two_prod, two_sum, Dd};
use super::math::{exp_dd, exp_m1_dd, ln_1p_dd, ln_dd, sin_pi_dd};
use super::tables as t;

// ---- the error function ----

/// `erfc(x)` for `x` from 0.5 to 28, as `2^m` times a number near 1.
#[inline(always)]
fn erfc_dd(x: f64) -> (Dd, i32) {
    // e^(x^2) erfc(x) hardly bends, so a short polynomial for each piece does, times e^(-x^2)
    let b = x.to_bits();
    let (e, _) = frexp1(x);
    let i = ((e + 1) * 8) as usize + (b >> 49 & 7) as usize;
    let half = pow2(e) * 0.0625;
    let c = f64::from_bits(b & !0x1_FFFF_FFFF_FFFF) + half;
    let u = (x - c) / half; // exact
    let (c0, p) = &t::ERFCX[i.min(47)];
    let rest = p.iter().rev().fold(0.0, |s, &c| s * u + c) * u;
    let y = fast_two_sum(c0.hi, rest + c0.lo);
    let (g, m) = exp_dd(-two_prod(x, x));
    (y.mul(g), m)
}

/// The error function: `2 / sqrt(pi)` times the integral of `e^(-t²)` from 0 to `x`. The part of a normal distribution within `x`
/// standard deviations of its mean is `erf(x / sqrt(2))`.
///
/// ```
/// use brightkiln::num::special::erf;
/// assert_eq!(erf(0.0), 0.0);
/// assert_eq!(erf(0.5), 0.5204998778130465);
/// ```
pub fn erf(x: f64) -> f64 {
    let a = x.abs();
    if a < 0.5 {
        if a < 1e-150 {
            // (up, so that a subnormal number keeps its digits)
            return if a == 0.0 { x } else { t::ERF0.mul_f(x * pow2(200)).f() * pow2(-200) };
        }
        let z = a * a;
        let rest = t::ERF.iter().rev().fold(0.0, |s, &c| s * z + c) * z;
        return fast_two_sum(t::ERF0.hi, t::ERF0.lo + rest).mul_f(x).f();
    }
    if a > 6.0 {
        return 1.0f64.copysign(x);
    }
    if a.is_nan() {
        return x;
    }
    let (y, m) = erfc_dd(a);
    Dd::ONE.sub(y.scale(pow2(m))).f().copysign(x)
}

/// `1 - erf(x)`, with all its digits for large `x` too, where it is small.
///
/// ```
/// use brightkiln::num::special::erfc;
/// assert_eq!(erfc(0.0), 1.0);
/// assert_eq!(erfc(10.0), 2.088487583762545e-45);
/// ```
pub fn erfc(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.abs() < 0.5 {
        let z = x * x;
        let rest = t::ERF.iter().rev().fold(0.0, |s, &c| s * z + c) * z;
        return Dd::ONE.sub(fast_two_sum(t::ERF0.hi, t::ERF0.lo + rest).mul_f(x)).f();
    }
    if x > 27.5 {
        return 0.0;
    }
    if x < -6.0 {
        return 2.0;
    }
    let (y, m) = erfc_dd(x.abs());
    if x > 0.0 {
        finish(y, m)
    } else {
        y.scale(-pow2(m)).add_f(2.0).f()
    }
}

// ---- the gamma function ----

/// The rest of Stirling's formula: `ln gamma(x) - ((x - 1/2) ln x - x + ln(2 pi) / 2)`, for `x` from 12.
#[inline(always)]
fn stirling(x: Dd) -> Dd {
    let r = 1.0 / x.hi;
    let r2 = r * r;
    let rest = t::STIRLING[1..].iter().rev().fold(0.0, |s, &c| s * r2 + c) * r2 * r;
    t::THIRD.scale(0.25).div_near(x).add_f(rest)
}

/// `(ln gamma(y), p)` with `gamma(x) = gamma(y) / p`: `x` moved up to 12 or more.
#[inline(always)]
fn ln_gamma_up(mut x: Dd) -> (Dd, Dd) {
    let mut p = Dd::ONE;
    while x.hi < 12.0 {
        p = p.mul(x);
        x = x.add_f(1.0);
    }
    let l = x.add_f(-0.5).mul(ln_dd(x)).sub(x).add(t::HALF_LN_2PI);
    (l.add(stirling(x)), p)
}

/// `ln gamma(1 + t)` for |t| at most 2^-8.
#[inline(always)]
fn ln_gamma_1p_small(t: Dd) -> Dd {
    let h = t.hi;
    let s = t::LN_GAMMA1.iter().rev().fold(0.0, |s, &c| s * h + c);
    t.mul(-t::EULER).add(two_prod(h * s, h))
}

/// `ln gamma(x)` for `x` over 0.
fn ln_gamma_dd(x: Dd) -> Dd {
    if x.hi < 1e-40 {
        // gamma(x) is 1/x to more digits than are kept
        return if x.hi < f64::MIN_POSITIVE { -(ln_dd(x.scale(pow2(54))).add(t::LN2.mul_f(-54.0))) } else { -ln_dd(x) };
    }
    let near = x.add_f(-1.0);
    if near.hi.abs() < 0.0039 {
        return ln_gamma_1p_small(near);
    }
    let near = x.add_f(-2.0);
    if near.hi.abs() < 0.0039 {
        return ln_gamma_1p_small(near).add(ln_1p_dd(near));
    }
    if x.hi > 1e17 {
        // (x - 1/2 and x are one number by now)
        return ln_dd(x).add_f(-1.0).mul(x.scale(pow2(-60))).scale(pow2(60));
    }
    let (l, p) = ln_gamma_up(x);
    if p.hi == 1.0 {
        l
    } else {
        l.sub(ln_dd(p))
    }
}

/// The gamma function, the factorial for all numbers: `gamma(n + 1)` is `n!`, exactly as far as an `f64` can hold it (to 22!), and the nearest
/// `f64` after that. NaN for negative whole numbers, infinite over 171.6.
///
/// ```
/// use brightkiln::num::special::gamma;
/// assert_eq!(gamma(23.0), 1_124_000_727_777_607_680_000.0); // 22!
/// assert_eq!(gamma(0.5), 1.772453850905516); // the square root of pi
/// ```
pub fn gamma(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return f64::NAN;
    }
    if x.abs() < 1e-17 {
        return 1.0 / x; // (infinite, with its sign, at 0 and -0)
    }
    if x > 172.0 {
        return f64::INFINITY;
    }
    if x > 0.0 {
        let (l, p) = ln_gamma_up(Dd::new(x));
        let (y, m) = exp_dd(l);
        return scalb(y.div(p).f(), m);
    }
    if x == x.trunc() {
        return f64::NAN;
    }
    let odd = (x.floor() * 0.5).fract() != 0.0; // then gamma is negative
    if x < -190.0 {
        return if odd { -0.0 } else { 0.0 };
    }
    // gamma(x) gamma(1 - x) = pi / sin(pi x)
    let (l, p) = ln_gamma_up(two_sum(1.0, -x));
    let (y, m) = exp_dd(-l);
    let s = sin_pi_dd(x);
    scalb(t::PI.div(s).mul(p).mul(y).f(), m)
}

/// The natural logarithm of `|gamma(x)|`, which stays a number where [`gamma`] is too large. Infinite at 0 and at negative whole numbers.
///
/// ```
/// use brightkiln::num::special::ln_gamma;
/// assert_eq!(ln_gamma(1.0), 0.0);
/// assert_eq!(ln_gamma(1000.0), 5905.220423209181);
/// ```
pub fn ln_gamma(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() || x == 0.0 {
        return f64::INFINITY;
    }
    if x > 0.0 {
        return if x > 3e305 { f64::INFINITY } else { ln_gamma_dd(Dd::new(x)).f() };
    }
    if x == x.trunc() {
        return f64::INFINITY;
    }
    if x > -1e-40 {
        return ln_gamma_dd(Dd::new(-x)).f();
    }
    let s = sin_pi_dd(x);
    let s = if s.hi < 0.0 { -s } else { s };
    ln_dd(t::PI.div(s)).sub(ln_gamma_dd(two_sum(1.0, -x))).f()
}

/// `ln(1 + d) - d` for `d` over -1, with its digits for small `d` too (it is about `-d²/2`).
fn ln_1p_less(d: Dd) -> Dd {
    let h = d.hi;
    if h.abs() > 0.0035 {
        return ln_1p_dd(d).sub(d);
    }
    let d2 = d.mul(d);
    let h2 = d2.hi;
    let tail = -h2
        * h2
        * ((0.25 - h * 0.2) + h2 * ((1.0 / 6.0 - h * (1.0 / 7.0)) + h2 * ((0.125 - h * (1.0 / 9.0)) + h2 * 0.1)));
    d2.scale(-0.5).add(d2.mul(d).mul(t::THIRD)).add_f(tail)
}

/// `ln beta(a, b)` for `a <= b`, both over 0 and under 1e300.
pub(super) fn ln_beta_dd(a: f64, b: f64) -> Dd {
    let (da, db) = (Dd::new(a), Dd::new(b));
    let s = two_sum(a, b);
    if b < 12.0 {
        return ln_gamma_dd(da).add(ln_gamma_dd(db)).sub(ln_gamma_dd(s));
    }
    // large parts of the three logarithms cancel: they are left out from the start
    let rest = stirling(db).sub(stirling(s));
    if a < 12.0 {
        // ln gamma(b) - ln gamma(a + b) = -a ln(a + b) - (b - 1/2) ln(1 + a/b) + a + rest
        let l = ln_1p_dd(da.div(db)).mul(db.add_f(-0.5));
        return ln_gamma_dd(da).sub(ln_dd(s).mul_f(a)).sub(l).add_f(a).add(rest);
    }
    let l = ln_dd(da.div(s)).mul(da.add_f(-0.5)).add(ln_1p_dd(-da.div(s)).mul_f(b));
    l.sub(ln_dd(db).scale(0.5)).add(t::HALF_LN_2PI).add(rest).add(stirling(da))
}

/// The beta function, `gamma(a) gamma(b) / gamma(a + b)`, for `a` and `b` over 0 (NaN for others).
///
/// ```
/// assert_eq!(brightkiln::num::special::beta(2.0, 3.0), 1.0 / 12.0);
/// ```
pub fn beta(a: f64, b: f64) -> f64 {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if !(a > 0.0 && b > 0.0) {
        return f64::NAN;
    }
    if a < 1e-300 {
        return if b < 1e-300 { 1.0 / a + 1.0 / b } else { 1.0 / a };
    }
    if b > 1e300 {
        return if b == f64::INFINITY || a > 3.0 { 0.0 } else { exp_clamped(ln_beta_far(a, b)) };
    }
    exp_clamped(ln_beta_dd(a, b))
}

/// `ln beta(a, b)` for `b` over 1e300 and `a` under 1e280.
fn ln_beta_far(a: f64, b: f64) -> Dd {
    ln_gamma_dd(Dd::new(a)).sub(ln_dd(Dd::new(b)).mul_f(a))
}

/// The natural logarithm of [`beta`], which stays a number where that is too small.
///
/// ```
/// assert_eq!(brightkiln::num::special::ln_beta(1.0, 1.0), 0.0);
/// ```
pub fn ln_beta(a: f64, b: f64) -> f64 {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if !(a > 0.0 && b > 0.0) {
        return f64::NAN;
    }
    if b == f64::INFINITY {
        return f64::NEG_INFINITY;
    }
    if b > 1e300 {
        // (scaling both scales the logarithm, at such sizes)
        let s = pow2(-60);
        return if a < 1e280 { ln_beta_far(a, b).f() } else { ln_beta_dd(a * s, b * s).f() * pow2(60) };
    }
    if a < 1e-300 {
        return if b < 1e-290 {
            ln_dd(Dd::new(1.0 / (a * pow2(300)) + 1.0 / (b * pow2(300)))).add(t::LN2.mul_f(300.0)).f()
        } else {
            ln_gamma_dd(Dd::new(a)).f()
        };
    }
    ln_beta_dd(a, b).f()
}

/// `e^l` for any `l`.
pub(super) fn exp_clamped(l: Dd) -> f64 {
    if l.hi > 710.0 {
        return f64::INFINITY;
    }
    if l.hi < -746.0 {
        return 0.0;
    }
    let (y, m) = exp_dd(l);
    finish(y, m)
}

// ---- the incomplete gamma functions ----

/// `ln(x^a e^-x / gamma(a + 1))`.
pub(super) fn ln_gamma_front(a: f64, x: f64) -> Dd {
    let (da, dx) = (Dd::new(a), Dd::new(x));
    if a < 12.0 {
        return ln_dd(dx).mul_f(a).sub(dx).sub(ln_gamma_dd(two_sum(a, 1.0)));
    }
    ln_gamma_peak(da, dx).sub(ln_dd(t::PI.mul_f(2.0 * a)).scale(0.5)).sub(stirling(da))
}

/// `a (ln(x / a) - x / a + 1)`: 0 at `x = a`, negative elsewhere.
fn ln_gamma_peak(a: Dd, x: Dd) -> Dd {
    let d = two_sum(x.hi, -a.hi).div(a);
    if d.hi.abs() < 0.5 {
        ln_1p_less(d).mul(a)
    } else {
        ln_dd(x.div(a)).sub(d).mul(a)
    }
}

/// `(p, q)`: the lower and the upper part, which add up to 1, each with its digits when it is small.
fn gamma_parts(a: f64, x: f64) -> (f64, f64) {
    if a.is_nan() || x.is_nan() || a < 0.0 || x < 0.0 || (a.is_infinite() && x.is_infinite()) {
        return (f64::NAN, f64::NAN);
    }
    if a == 0.0 {
        return if x == 0.0 { (f64::NAN, f64::NAN) } else { (1.0, 0.0) };
    }
    if x == 0.0 || a.is_infinite() {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    if a > 1e290 || x * 1e-10 > a.max(1.0) * 1e10 {
        // all of it is at a, or far under x
        return if x < a {
            (0.0, 1.0)
        } else if x > a {
            (1.0, 0.0)
        } else {
            (0.5, 0.5)
        };
    }
    if a >= 1000.0 && (x - a).abs() < 0.3 * a {
        return gamma_temme(a, x);
    }
    if x < f64::MIN_POSITIVE || a < 1e-290 {
        return gamma_tiny(a, x);
    }
    if a < 1.0 && x < 1.5 {
        // q is what is left of 1, and small when a is: x^a / gamma(a + 1) - 1 is worked out as such
        let front = ln_dd(Dd::new(x)).mul_f(a).sub(ln_gamma_dd(two_sum(a, 1.0)));
        let (mut term, mut sum) = (1.0, 0.0);
        for n in 1..60 {
            let n = f64::from(n);
            term *= -x / n;
            let add = term / (a + n);
            sum += add;
            if add.abs() < 1e-18 * sum.abs() {
                break;
            }
        }
        let sum = two_prod(a, sum);
        if front.hi < -40.0 {
            let p = exp_clamped(front) * (1.0 + sum.hi);
            return (p, 1.0 - p);
        }
        let e = exp_m1_dd(front);
        let q = -(e.add(sum.mul(Dd::ONE.add(e))));
        return (Dd::ONE.sub(q).f(), q.f());
    }
    if x < a + 1.0 {
        let (mut term, mut sum, mut n) = (1.0, 0.0, a);
        for _ in 0..10_000 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term < 1e-17 * sum {
                break;
            }
        }
        let p = times_exp(fast_two_sum(1.0, sum), ln_gamma_front(a, x));
        if p > 0.5 {
            gamma_series(a, x)
        } else {
            (p, 1.0 - p)
        }
    } else if a > 0.1 && x < 30.0 && x < a + 5.0 + 2.0 * a.sqrt() {
        gamma_series(a, x)
    } else {
        // Legendre's continued fraction, by Lentz's method
        let mut b = x + 1.0 - a;
        let (mut c, mut d) = (f64::MAX, 1.0 / b);
        let mut h = d;
        for i in 1..10_000 {
            let i = f64::from(i);
            let an = -i * (i - a);
            b += 2.0;
            d = 1.0 / not_zero(an * d + b);
            c = not_zero(b + an / c);
            let step = c * d;
            h *= step;
            if (step - 1.0).abs() < 1e-16 {
                break;
            }
        }
        let q = times_exp(two_prod(h, a), ln_gamma_front(a, x));
        (1.0 - q, q)
    }
}

/// The series for `p` with more digits, so that `1 - p` keeps enough of them.
fn gamma_series(a: f64, x: f64) -> (f64, f64) {
    let (mut term, mut sum, mut n) = (Dd::ONE, Dd::ONE, Dd::new(a));
    for _ in 0..10_000 {
        n = n.add_f(1.0);
        term = term.mul_f(x).div_near(n);
        sum = sum.add(term);
        if term.hi < 1e-25 * sum.hi {
            break;
        }
    }
    let (y, m) = exp_dd(ln_gamma_front(a, x));
    let p = y.mul(sum).scale(pow2(m));
    (p.f(), Dd::ONE.sub(p).f())
}

/// `v * e^l`.
pub(super) fn times_exp(v: Dd, l: Dd) -> f64 {
    if l.hi < -1400.0 {
        return 0.0;
    }
    let (y, m) = exp_dd(l);
    let w = y.mul(v);
    // (v can be large or small, so the power of two goes on in two steps)
    let (e, _) = frexp1(w.hi);
    if e.abs() > 900 {
        return w.f() * scalb(1.0, m);
    }
    scalb(w.scale(pow2(-e)).f(), m + e)
}

fn not_zero(x: f64) -> f64 {
    if x.abs() < 1e-300 {
        1e-300
    } else {
        x
    }
}

/// `x` under every normal number, or `a` next to nothing.
fn gamma_tiny(a: f64, x: f64) -> (f64, f64) {
    let ln_x =
        if x < f64::MIN_POSITIVE { ln_dd(Dd::new(x * pow2(54))).add(t::LN2.mul_f(-54.0)) } else { ln_dd(Dd::new(x)) };
    if a < 1e-290 {
        // q is a E1(x), at most 750 a
        return (1.0, if x < 700.0 { a * exp_integral(x, ln_x) } else { 0.0 });
    }
    let front = ln_x.mul_f(a).sub(ln_gamma_dd(two_sum(a, 1.0)));
    let p = exp_clamped(front);
    (p, if front.hi < -40.0 { 1.0 - p } else { -exp_m1_dd(front).f() })
}

/// The exponential integral `E1(x)`.
fn exp_integral(x: f64, ln_x: Dd) -> f64 {
    if x < 1.5 {
        let (mut term, mut sum) = (1.0, 0.0);
        for n in 1..60 {
            let n = f64::from(n);
            term *= -x / n;
            sum -= term / n;
        }
        return (-ln_x).sub(t::EULER).add_f(sum).f();
    }
    let mut b = x + 1.0;
    let (mut c, mut d) = (f64::MAX, 1.0 / b);
    let mut h = d;
    for i in 1..200 {
        let i = f64::from(i);
        let an = -i * i;
        b += 2.0;
        d = 1.0 / not_zero(an * d + b);
        c = not_zero(b + an / c);
        h *= c * d;
    }
    times_exp(Dd::new(h), Dd::new(-x))
}

/// Temme's expansion, for large `a` with `x` near it, where the series would need a great many terms.
fn gamma_temme(a: f64, x: f64) -> (f64, f64) {
    let da = Dd::new(a);
    let peak = ln_gamma_peak(da, Dd::new(x)); // -a eta^2 / 2
    let root = (-peak).sqrt(); // sqrt(a / 2) |eta|
    let up = x > a;
    let eta = root.f() * (2.0 / a).sqrt() * if up { 1.0 } else { -1.0 };
    let r = 1.0 / a;
    let s = t::TEMME.iter().rev().fold(0.0, |s, c| s * r + c.iter().rev().fold(0.0, |s, &c| s * eta + c));
    // the smaller part: erfc / 2, with r added on the upper side and taken away on the lower
    let front = Dd::ONE.div(t::PI.mul_f(2.0 * a).sqrt()).mul_f(if up { s } else { -s });
    let half = half_erfcx(root);
    let v = times_exp(half.add(front), peak);
    if up {
        (1.0 - v, v)
    } else {
        (v, 1.0 - v)
    }
}

/// `e^(x²) erfc(x) / 2` for `x` not negative.
pub(super) fn half_erfcx(x: Dd) -> Dd {
    let h = x.hi;
    if h < 0.5 {
        let z = h * h;
        let rest = t::ERF.iter().rev().fold(0.0, |s, &c| s * z + c) * z;
        let e = Dd::ONE.sub(fast_two_sum(t::ERF0.hi, t::ERF0.lo + rest).mul(x));
        let (g, m) = exp_dd(x.mul(x));
        return e.mul(g).scale(0.5 * pow2(m));
    }
    if h >= 32.0 {
        let r = 1.0 / (2.0 * h * h);
        let s = 1.0 - r * (1.0 - 3.0 * r * (1.0 - 5.0 * r * (1.0 - 7.0 * r * (1.0 - 9.0 * r))));
        return t::ERF0.scale(0.25).div(x).mul_f(s);
    }
    let b = h.to_bits();
    let (e, _) = frexp1(h);
    let half = pow2(e) * 0.0625;
    let c = f64::from_bits(b & !0x1_FFFF_FFFF_FFFF) + half;
    let u = ((h - c) + x.lo) / half;
    let (c0, p) = &t::ERFCX[(((e + 1) * 8) as usize + (b >> 49 & 7) as usize).min(47)];
    fast_two_sum(c0.hi, p.iter().rev().fold(0.0, |s, &c| s * u + c) * u + c0.lo).scale(0.5)
}

/// The lower incomplete gamma function, as a part of the whole: the integral of `t^(a-1) e^-t` from 0 to `x`, over `gamma(a)`. It goes
/// from 0 to 1, and is the chance that a chi-squared number with `2a` degrees of freedom is under `2x`. NaN if `a` or `x` is negative.
///
/// ```
/// use brightkiln::num::{math::exp, special::gamma_p};
/// assert_eq!(gamma_p(1.0, 2.0), 1.0 - exp(-2.0));
/// ```
pub fn gamma_p(a: f64, x: f64) -> f64 {
    gamma_parts(a, x).0
}

/// `1 - gamma_p(a, x)`, with its digits when it is small.
///
/// ```
/// use brightkiln::num::{math::exp, special::gamma_q};
/// assert_eq!(gamma_q(1.0, 100.0), exp(-100.0));
/// ```
pub fn gamma_q(a: f64, x: f64) -> f64 {
    gamma_parts(a, x).1
}

// ---- the incomplete beta function ----

/// `ln(x^a y^b / beta(a, b))` with `y = 1 - x`.
pub(super) fn ln_beta_front(a: f64, b: f64, x: Dd, y: Dd) -> Dd {
    if a.min(b) < 12.0 {
        let l = ln_one_less(y, x).mul_f(a).add(ln_one_less(x, y).mul_f(b));
        return l.sub(if a < b { ln_beta_dd(a, b) } else { ln_beta_dd(b, a) });
    }
    let s = two_sum(a, b);
    // sqrt(a b / (2 pi s))
    let root = ln_dd(Dd::new(a).div(s).mul_f(b)).scale(0.5).sub(t::HALF_LN_2PI);
    ln_beta_peak(a, b, x, y).add(root).add(stirling(s)).sub(stirling(Dd::new(a))).sub(stirling(Dd::new(b)))
}

/// `ln(y)`, by whichever of `x` and `y = 1 - x` has the digits.
fn ln_one_less(x: Dd, y: Dd) -> Dd {
    if x.hi < 0.5 {
        ln_1p_dd(-x)
    } else {
        ln_dd(y)
    }
}

/// `a ln(x / x0) + b ln(y / y0)` with `x0 = a / (a + b)`: 0 at `x0`, negative elsewhere.
fn ln_beta_peak(a: f64, b: f64, x: Dd, y: Dd) -> Dd {
    let s = two_sum(a, b);
    let off = x.mul_f(b).sub(y.mul_f(a)); // (x - x0) s
    let (da, db) = (off.div(Dd::new(a)), -off.div(Dd::new(b)));
    if da.hi.abs() < 0.5 && db.hi.abs() < 0.5 {
        return ln_1p_less(da).mul_f(a).add(ln_1p_less(db).mul_f(b));
    }
    let l = if da.hi.abs() < 0.5 { ln_1p_dd(da) } else { ln_dd(x.mul(s).div(Dd::new(a))) };
    let m = if db.hi.abs() < 0.5 { ln_1p_dd(db) } else { ln_dd(y.mul(s).div(Dd::new(b))) };
    l.mul_f(a).add(m.mul_f(b))
}

/// The incomplete beta function, as a part of the whole: the integral of `t^(a-1) (1-t)^(b-1)` from 0 to `x`, over `beta(a, b)`. It goes from
/// 0 to 1 as `x` does. Student's t, F and the binomial distribution are made of it. NaN if `a` or `b` is not over 0, or `x` not from 0 to 1.
///
/// For the other end, `1 - beta_inc(a, b, x)` with its digits, use `beta_inc(b, a, 1.0 - x)`.
///
/// ```
/// use brightkiln::num::special::beta_inc;
/// assert_eq!(beta_inc(1.0, 1.0, 0.25), 0.25);
/// assert_eq!(beta_inc(2.0, 2.0, 0.5), 0.5);
/// ```
pub fn beta_inc(a: f64, b: f64, x: f64) -> f64 {
    if !(a > 0.0 && b > 0.0 && (0.0..=1.0).contains(&x)) {
        return f64::NAN;
    }
    if x == 0.0 || x == 1.0 {
        return x;
    }
    if a > 1e290 || b > 1e290 || a < 1e-290 || b < 1e-290 || x < 1e-290 {
        return beta_inc_edge(a, b, x);
    }
    beta_inc_dd(a, b, Dd::new(x), two_sum(1.0, -x))
}

/// [`beta_inc`] at `dx = 1 - dy`, for numbers that are not at the ends of the range.
pub(super) fn beta_inc_dd(a: f64, b: f64, dx: Dd, dy: Dd) -> f64 {
    if a.min(b) > 1e8 {
        return beta_uniform(a, b, dx, dy);
    }
    let front = ln_beta_front(a, b, dx, dy);
    // over the middle, the other end's part is worked out and taken from 1
    let over = dx.mul_f(b).sub(dy.mul_f(a)); // (x - a / (a + b)) (a + b)
    if over.hi <= 0.0 {
        return times_exp(Dd::new(beta_fraction(a, b, dx, dy, -over)), front);
    }
    let v = times_exp(Dd::new(beta_fraction(b, a, dy, dx, over)), front);
    if v < 0.5 {
        return 1.0 - v;
    }
    // little is left of 1: again with more digits
    let (y, m) = exp_dd(front);
    let v = beta_fraction_dd(b, a, dy, dx, over).mul(y).scale(pow2(m));
    Dd::ONE.sub(v).f().max(0.0)
}

/// The incomplete beta function over `x^a y^b / beta(a, b)`: the continued fraction of DiDonato and Morris (1992), by Lentz's
/// method. `less` is `a y - b x`, not negative: `x` is at most in the middle.
fn beta_fraction(a: f64, b: f64, x: Dd, y: Dd, less: Dd) -> f64 {
    let (x, y, less) = (x.hi, y.hi, less.hi);
    let mut h = a / (a + 1.0) * (less + 1.0);
    let (mut c, mut d) = (h, 0.0);
    for n in 1..200_000 {
        let n = f64::from(n);
        let a2 = a + 2.0 * n;
        let k = n * (b - n) * x / (a2 - 1.0);
        let up = (a + n - 1.0) / (a2 - 1.0) * (a + b + n - 1.0) * x * k;
        let down = n + k + (a + n) / (a2 + 1.0) * (less + 1.0 + n * (1.0 + y));
        d = 1.0 / not_zero(down + up * d);
        c = not_zero(down + up / c);
        let step = c * d;
        h *= step;
        if (step - 1.0).abs() < 2e-16 {
            break;
        }
    }
    1.0 / h
}

/// [`beta_fraction`] with more digits.
fn beta_fraction_dd(a: f64, b: f64, x: Dd, y: Dd, less: Dd) -> Dd {
    let whole = |v: Dd| if v.hi.abs() < 1e-280 { Dd::new(1e-280) } else { v };
    let s = two_sum(a, b);
    let mut h = Dd::new(a).div(two_sum(a, 1.0)).mul(less.add_f(1.0));
    let (mut c, mut d) = (h, Dd::new(0.0));
    for n in 1..200_000 {
        let n = f64::from(n);
        let a2 = two_sum(a, 2.0 * n);
        let k = two_sum(b, -n).mul_f(n).mul(x).div(a2.add_f(-1.0));
        let up = two_sum(a, n - 1.0).div(a2.add_f(-1.0)).mul(s.add_f(n - 1.0)).mul(x).mul(k);
        let last = two_sum(a, n).div(a2.add_f(1.0)).mul(less.add_f(1.0).add(y.add_f(1.0).mul_f(n)));
        let down = k.add_f(n).add(last);
        d = Dd::ONE.div(whole(down.add(up.mul(d))));
        c = whole(down.add(up.div(c)));
        let step = c.mul(d);
        h = h.mul(step);
        if step.add_f(-1.0).hi.abs() < 1e-24 {
            break;
        }
    }
    Dd::ONE.div(h)
}

/// For large `a` and `b`: the error function and its first correction (the next is 1 / (a + b) times as large).
fn beta_uniform(a: f64, b: f64, x: Dd, y: Dd) -> f64 {
    let s = two_sum(a, b);
    let peak = ln_beta_peak(a, b, x, y); // -s eta^2 / 2
    let root = (-peak).sqrt();
    let off = x.mul_f(b).sub(y.mul_f(a)).div(s); // x - x0
    let under = off.hi <= 0.0;
    let (x0, y0) = (Dd::new(a).div(s), Dd::new(b).div(s));
    let width = x0.mul(y0).sqrt();
    let eta = root.mul(Dd::new(2.0).div(s).sqrt());
    let eta = if under { -eta } else { eta };
    let c0 = if off.hi.abs() < 1e-13 * width.hi {
        y0.sub(x0).f() / (3.0 * width.hi)
    } else {
        Dd::ONE.div(eta).sub(width.div(off)).f()
    };
    let front = Dd::ONE.div(t::PI.mul(s).scale(2.0).sqrt()).mul_f(if under { c0 } else { -c0 });
    let v = times_exp(half_erfcx(root).add(front), peak);
    if under {
        v
    } else {
        1.0 - v
    }
}

/// Numbers at the ends of what an `f64` holds.
fn beta_inc_edge(a: f64, b: f64, x: f64) -> f64 {
    if a > 1e290 || b > 1e290 {
        let x0 = if a.is_infinite() {
            if b.is_infinite() {
                return f64::NAN;
            }
            1.0
        } else {
            1.0 / (1.0 + b / a)
        };
        // all of it is at x0 (or, for a small a, next to 0)
        return if x < x0 {
            0.0
        } else if x > x0 {
            1.0
        } else {
            0.5
        };
    }
    if a < 1e-290 || b < 1e-290 {
        // two points, at 0 and at 1
        return if b < 1e-290 { a_over(b, a) } else { 1.0 };
    }
    // x^a / (a beta(a, b)), as (1 - t)^(b - 1) is 1 so near 0
    let l =
        if x < f64::MIN_POSITIVE { ln_dd(Dd::new(x * pow2(54))).add(t::LN2.mul_f(-54.0)) } else { ln_dd(Dd::new(x)) };
    let l = l.mul_f(a).sub(if a < b { ln_beta_dd(a, b) } else { ln_beta_dd(b, a) }).sub(ln_dd(Dd::new(a)));
    exp_clamped(l).min(1.0)
}

/// `b / (a + b)`.
fn a_over(b: f64, a: f64) -> f64 {
    b / (a + b)
}
