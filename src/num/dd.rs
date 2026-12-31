//! Numbers as an unevaluated sum of two `f64`s (about 32 digits): what the basic functions work in, so that what they
//! give is within a hair of the nearest `f64`. Only additions, multiplications, divisions and square roots, which every
//! processor rounds the same way.

use std::ops::Neg;

/// `hi + lo`, with `lo` at most half a unit in the last place of `hi`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dd {
    pub hi: f64,
    pub lo: f64,
}

/// `a + b` and its rounding error, exactly.
#[inline(always)]
pub(super) fn two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let t = s - a;
    Dd { hi: s, lo: (a - (s - t)) + (b - t) }
}

/// The same, for `|a| >= |b|` (or `a` 0).
#[inline(always)]
pub(super) fn fast_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    Dd { hi: s, lo: b - (s - a) }
}

/// `a * b` and its rounding error, exactly, for products from about 2^-960 to 2^990 (each factor under 2^990).
/// Arm processors always have the fused multiply-add that does it in one step; both ways give the same two numbers.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(super) fn two_prod(a: f64, b: f64) -> Dd {
    let p = a * b;
    Dd { hi: p, lo: a.mul_add(b, -p) }
}

/// `a * b` and its rounding error, exactly, for products from about 2^-960 to 2^990 (each factor under 2^990).
#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
pub(super) fn two_prod(a: f64, b: f64) -> Dd {
    let split = |x: f64| {
        let t = 134_217_729.0 * x; // 2^27 + 1
        let h = t - (t - x);
        (h, x - h)
    };
    let p = a * b;
    let ((ah, al), (bh, bl)) = (split(a), split(b));
    Dd { hi: p, lo: ((ah * bh - p) + ah * bl + al * bh) + al * bl }
}

impl Dd {
    pub(super) const ONE: Dd = Dd { hi: 1.0, lo: 0.0 };

    #[inline(always)]
    pub const fn new(x: f64) -> Dd {
        Dd { hi: x, lo: 0.0 }
    }

    /// The nearest `f64`.
    #[inline(always)]
    pub fn f(self) -> f64 {
        self.hi + self.lo
    }

    #[inline(always)]
    pub fn add(self, o: Dd) -> Dd {
        let s = two_sum(self.hi, o.hi);
        let t = two_sum(self.lo, o.lo);
        let u = fast_two_sum(s.hi, s.lo + t.hi);
        fast_two_sum(u.hi, u.lo + t.lo)
    }

    #[inline(always)]
    pub fn add_f(self, o: f64) -> Dd {
        let s = two_sum(self.hi, o);
        fast_two_sum(s.hi, s.lo + self.lo)
    }

    #[inline(always)]
    pub fn sub(self, o: Dd) -> Dd {
        self.add(-o)
    }

    #[inline(always)]
    pub fn mul(self, o: Dd) -> Dd {
        let p = two_prod(self.hi, o.hi);
        fast_two_sum(p.hi, p.lo + (self.hi * o.lo + self.lo * o.hi))
    }

    #[inline(always)]
    pub fn mul_f(self, o: f64) -> Dd {
        let p = two_prod(self.hi, o);
        fast_two_sum(p.hi, p.lo + self.lo * o)
    }

    /// Times a power of two.
    #[inline(always)]
    pub fn scale(self, p: f64) -> Dd {
        Dd { hi: self.hi * p, lo: self.lo * p }
    }

    #[inline(always)]
    pub fn div(self, o: Dd) -> Dd {
        let q = self.hi / o.hi;
        let r = self.sub(o.mul_f(q));
        let q2 = r.hi / o.hi;
        let r = r.sub(o.mul_f(q2));
        fast_two_sum(q, q2).add_f(r.hi / o.hi)
    }

    /// The quotient to about 30 digits, one division less.
    #[inline(always)]
    pub fn div_near(self, o: Dd) -> Dd {
        let q = self.hi / o.hi;
        let p = two_prod(q, o.hi);
        // (self.hi - p.hi is exact, as q is near the quotient)
        fast_two_sum(q, ((self.hi - p.hi) - p.lo + self.lo - q * o.lo) / o.hi)
    }

    /// The nearest `f64`, if an error of up to `err` cannot change which one it is.
    #[inline(always)]
    pub fn sure(self, err: f64) -> Option<f64> {
        let y = self.hi + (self.lo + err);
        (y == self.hi + (self.lo - err)).then_some(y)
    }

    /// The square root of a number that is not negative.
    #[inline(always)]
    pub fn sqrt(self) -> Dd {
        if self.hi <= 0.0 {
            return Dd::new(0.0);
        }
        let s = self.hi.sqrt();
        let r = self.sub(two_prod(s, s));
        fast_two_sum(s, r.hi / (2.0 * s))
    }
}

impl Neg for Dd {
    type Output = Dd;
    #[inline(always)]
    fn neg(self) -> Dd {
        Dd { hi: -self.hi, lo: -self.lo }
    }
}

/// 2^k for `k` from -1074 to 1023.
#[inline(always)]
pub(super) fn pow2(k: i32) -> f64 {
    if k >= -1022 {
        f64::from_bits(((k + 1023) as u64) << 52)
    } else {
        f64::from_bits(1 << (k + 1074).max(0))
    }
}

/// `x` times 2^k, rounded once more only if that is under the smallest normal number.
#[inline(always)]
pub(super) fn scalb(x: f64, k: i32) -> f64 {
    if (-1000..=1000).contains(&k) {
        return x * pow2(k);
    }
    let k = k.clamp(-2200, 2046);
    if k > 0 {
        x * pow2(k / 2) * pow2(k - k / 2)
    } else {
        // the first step stays exact, so only the last one rounds
        let a = k.max(-1000);
        let b = (k - a).max(-1074);
        x * pow2(a) * pow2(b)
    }
}

/// The nearest `f64` to `y` times 2^k, for `y` from about 1/8 to 8.
#[inline(always)]
pub(super) fn finish(y: Dd, k: i32) -> f64 {
    if k >= -1018 {
        return scalb(y.hi + y.lo, k);
    }
    if k < -1080 {
        return 0.0f64.copysign(y.hi);
    }
    // under the normal numbers: next to `c`, the last digit is where the result's will be, so one rounding does it all
    let c = pow2(-1022 - k).copysign(y.hi);
    let t = fast_two_sum(c, y.hi);
    if t.hi.abs() >= 2.0 * c.abs() {
        return scalb(y.hi + y.lo, k);
    }
    ((t.hi + (t.lo + y.lo)) - c) * pow2(-1000) * pow2(k + 1000)
}

/// The exponent of a normal number and its value in [1, 2), without its sign.
#[inline(always)]
pub(super) fn frexp1(x: f64) -> (i32, f64) {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7FF) as i32 - 1023;
    (e, f64::from_bits((b & 0x000F_FFFF_FFFF_FFFF) | 0x3FF0_0000_0000_0000))
}
