//! Questions of sides, answered without a mistake: first with `f64`s and a bound on their rounding, and when that leaves it open, with whole numbers of any length.

use std::cmp::Ordering;

/// Half the distance from 1 to the next `f64`.
const HALF: f64 = f64::EPSILON / 2.0;

/// Which way the path from `a` over `b` to `c` turns: [`Greater`](Ordering::Greater) to the left (counterclockwise, with y going up), [`Less`](Ordering::Less) to the right, and
/// [`Equal`](Ordering::Equal) if the three lie on a line.
///
/// It is exact for all finite numbers, however near to a line the points are. For numbers that are not finite it is `Equal`.
///
/// ```
/// use brightkiln::num::geometry::turn;
/// use std::cmp::Ordering;
/// assert_eq!(turn([0.0, 0.0], [1.0, 0.0], [1.0, 1.0]), Ordering::Greater);
/// // these are not on a line, by a hair that the plain formula does not see
/// let (a, b, c) = ([12.0, 12.0], [24.0, 24.0], [0.5, 0.5 + f64::EPSILON / 2.0]);
/// assert_eq!((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]), 0.0);
/// assert_eq!(turn(a, b, c), Ordering::Greater);
/// ```
pub fn turn(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Ordering {
    let (l, r) = ((b[0] - a[0]) * (c[1] - a[1]), (b[1] - a[1]) * (c[0] - a[0]));
    sure(l - r, (l.abs() + r.abs()) * (3.0 + 16.0 * HALF) * HALF, 0.0).unwrap_or_else(|| {
        whole([a, b, c], 61, |[a, b, c]| {
            let cross = |a: &Small, b: &Small| a.0 * b.0;
            sign(cross(&b[0].less(&a[0]), &c[1].less(&a[1])) - cross(&b[1].less(&a[1]), &c[0].less(&a[0])))
        })
        .unwrap_or_else(|[a, b, c]| turned(&a, &b, &c).order())
    })
}

/// On which side of the plane through `a`, `b` and `c` the point `d` lies: [`Greater`](Ordering::Greater) on the side from which the three are seen counterclockwise, [`Less`](Ordering::Less) on the
/// other, and [`Equal`](Ordering::Equal) in the plane, or if the three lie on a line.
///
/// It is exact for all finite numbers. For numbers that are not finite it is `Equal`.
///
/// ```
/// use brightkiln::num::geometry::side;
/// let floor = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
/// assert!(side(floor[0], floor[1], floor[2], [0.3, 0.3, 1e-300]).is_gt()); // above it
/// assert!(side(floor[0], floor[1], floor[2], [9.0, 9.0, 0.0]).is_eq());
/// ```
pub fn side(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Ordering {
    let less = |p: [f64; 3]| [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let (u, v, w) = (less(b), less(c), less(d));
    let (mut sum, mut size) = (0.0, 0.0);
    for (i, j, k) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
        let (l, r) = (u[i] * v[j], u[j] * v[i]);
        sum += (l - r) * w[k];
        size += (l.abs() + r.abs()) * w[k].abs();
    }
    sure(sum, size * (7.0 + 56.0 * HALF) * HALF, w[0].abs() + w[1].abs() + w[2].abs()).unwrap_or_else(|| {
        whole([a, b, c, d], 40, |[a, b, c, d]| {
            let less = |p: &[Small; 3]| [0, 1, 2].map(|i| p[i].0 - a[i].0);
            let (u, v, w) = (less(b), less(c), less(d));
            sign(
                (u[0] * v[1] - u[1] * v[0]) * w[2]
                    + (u[1] * v[2] - u[2] * v[1]) * w[0]
                    + (u[2] * v[0] - u[0] * v[2]) * w[1],
            )
        })
        .unwrap_or_else(|[a, b, c, d]| {
            let less = |p: &[Big; 3]| [0, 1, 2].map(|i| p[i].less(&a[i]));
            let (u, v, w) = (less(&b), less(&c), less(&d));
            let part = |i: usize, j: usize, k: usize| u[i].times(&v[j]).less(&u[j].times(&v[i])).times(&w[k]);
            part(0, 1, 2).plus(&part(1, 2, 0)).plus(&part(2, 0, 1)).order()
        })
    })
}

/// Where `d` lies to the circle through `a`, `b` and `c`: [`Greater`](Ordering::Greater) inside, [`Less`](Ordering::Less) outside, and [`Equal`](Ordering::Equal) on it. Three points on a line have no
/// circle: that is `Equal` too.
///
/// It is exact for all finite numbers. For numbers that are not finite it is `Equal`.
///
/// ```
/// use brightkiln::num::geometry::in_circle;
/// let (a, b, c) = ([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]);
/// assert!(in_circle(a, b, c, [0.0, -1.0]).is_eq());
/// assert!(in_circle(a, b, c, [0.0, -1.0 + 1e-16]).is_gt());
/// assert!(in_circle(c, b, a, [0.0, -2.0]).is_lt()); // (in any order)
/// ```
pub fn in_circle(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> Ordering {
    match turn(a, b, c) {
        Ordering::Greater => in_circle_of(a, b, c, d),
        Ordering::Less => in_circle_of(a, c, b, d),
        Ordering::Equal => Ordering::Equal,
    }
}

/// [`in_circle`] for three points that are known to turn left.
pub(super) fn in_circle_of(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> Ordering {
    let less = |p: [f64; 2]| [p[0] - d[0], p[1] - d[1]];
    let p = [less(a), less(b), less(c)];
    let (mut sum, mut size, mut factors) = (0.0, 0.0, 0.0);
    for (i, j, k) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
        let (l, r) = (p[i][0] * p[j][1], p[i][1] * p[j][0]);
        let far = p[k][0] * p[k][0] + p[k][1] * p[k][1];
        sum += (l - r) * far;
        size += (l.abs() + r.abs()) * far;
        factors += l.abs() + r.abs() + far;
    }
    sure(sum, size * (10.0 + 96.0 * HALF) * HALF, factors).unwrap_or_else(|| {
        whole([a, b, c, d], 29, |[a, b, c, d]| {
            let less = |p: &[Small; 2]| [p[0].0 - d[0].0, p[1].0 - d[1].0];
            let p = [less(a), less(b), less(c)];
            let part = |i: usize, j: usize, k: usize| {
                (p[i][0] * p[j][1] - p[i][1] * p[j][0]) * (p[k][0] * p[k][0] + p[k][1] * p[k][1])
            };
            sign(part(0, 1, 2) + part(1, 2, 0) + part(2, 0, 1))
        })
        .unwrap_or_else(|[a, b, c, d]| {
            let less = |p: &[Big; 2]| [p[0].less(&d[0]), p[1].less(&d[1])];
            let p = [less(&a), less(&b), less(&c)];
            let part = |i: usize, j: usize, k: usize| {
                let far = p[k][0].times(&p[k][0]).plus(&p[k][1].times(&p[k][1]));
                p[i][0].times(&p[j][1]).less(&p[i][1].times(&p[j][0])).times(&far)
            };
            part(0, 1, 2).plus(&part(1, 2, 0)).plus(&part(2, 0, 1)).order()
        })
    })
}

/// The sign of a sum that is off by at most `off`, if that settles it. `factors` is the sum of what products were multiplied with again: a product
/// that fell below the smallest `f64` is off by that much times this.
#[inline(always)]
fn sure(sum: f64, off: f64, factors: f64) -> Option<Ordering> {
    (sum.abs() > off + f64::MIN_POSITIVE * (1.0 + factors)).then(|| sign(sum))
}

#[inline(always)]
fn sign<T: PartialOrd + Default>(x: T) -> Ordering {
    x.partial_cmp(&T::default()).unwrap_or(Ordering::Equal)
}

fn turned(a: &[Big; 2], b: &[Big; 2], c: &[Big; 2]) -> Big {
    let (l, r) = (b[0].less(&a[0]).times(&c[1].less(&a[1])), b[1].less(&a[1]).times(&c[0].less(&a[0])));
    l.less(&r)
}

/// A whole number that is short enough for everything that is done with it.
#[derive(Clone, Copy, Default)]
struct Small(i128);

impl Small {
    fn less(self, o: &Small) -> Small {
        Small(self.0 - o.0)
    }
}

/// An `f64` as a whole number times a power of two; 0 has no power.
fn parts(x: f64) -> (i64, Option<i32>) {
    let bits = x.to_bits();
    let (power, rest) = (((bits >> 52) & 0x7ff) as i32, (bits & ((1 << 52) - 1)) as i64);
    let m = if power == 0 { rest } else { rest | 1 << 52 };
    if m == 0 {
        return (0, None);
    }
    let even = m.trailing_zeros();
    let m = m >> even;
    (if x < 0.0 { -m } else { m }, Some(power.max(1) - 1075 + even as i32))
}

/// Points as whole numbers, all times the same power of two: gives what `f` says of them if they have at most `most` digits (in base 2), or else the numbers.
fn whole<const N: usize, const P: usize>(
    points: [[f64; N]; P],
    most: i32,
    f: impl FnOnce(&[[Small; N]; P]) -> Ordering,
) -> Result<Ordering, [[Big; N]; P]> {
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return Ok(Ordering::Equal);
    }
    let all = points.map(|p| p.map(parts));
    let (mut low, mut high) = (i32::MAX, i32::MIN);
    for (m, power) in all.iter().flatten() {
        if let Some(e) = power {
            low = low.min(*e);
            high = high.max(e + 64 - m.unsigned_abs().leading_zeros() as i32);
        }
    }
    let up = |e: Option<i32>| e.map_or(0, |e| (e - low) as u32);
    if low == i32::MAX || high - low <= most {
        return Ok(f(&all.map(|p| p.map(|(m, e)| Small(i128::from(m) << up(e))))));
    }
    Err(all.map(|p| p.map(|(m, e)| Big::new(m, up(e)))))
}

/// A whole number of any length.
struct Big {
    negative: bool,
    /// The lowest first, and none of them 0 at the end.
    digits: Vec<u64>,
}

impl Big {
    /// `m` times 2 to the power `up`.
    fn new(m: i64, up: u32) -> Big {
        let (skip, by) = ((up / 64) as usize, up % 64);
        let wide = u128::from(m.unsigned_abs()) << by;
        let mut digits = vec![0; skip];
        digits.extend([wide as u64, (wide >> 64) as u64]);
        Big { negative: m < 0, digits }.trimmed()
    }

    fn trimmed(mut self) -> Big {
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        self
    }

    fn order(&self) -> Ordering {
        match (self.digits.is_empty(), self.negative) {
            (true, _) => Ordering::Equal,
            (false, true) => Ordering::Less,
            (false, false) => Ordering::Greater,
        }
    }

    fn plus(&self, o: &Big) -> Big {
        self.with(o, o.negative)
    }

    fn less(&self, o: &Big) -> Big {
        self.with(o, !o.negative)
    }

    /// The sum with `o`, taken with another sign.
    fn with(&self, o: &Big, negative: bool) -> Big {
        let (a, b) = (&self.digits, &o.digits);
        if self.negative == negative {
            let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
            let mut digits = Vec::with_capacity(a.len() + 1);
            let mut more = false;
            for (i, x) in a.iter().enumerate() {
                let (s, over) = x.overflowing_add(b.get(i).copied().unwrap_or(0));
                let (s, again) = s.overflowing_add(u64::from(more));
                more = over || again;
                digits.push(s);
            }
            digits.push(u64::from(more));
            return Big { negative, digits }.trimmed();
        }
        let larger = a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev())).is_ge();
        let (a, b, negative) = if larger { (a, b, self.negative) } else { (b, a, negative) };
        let mut digits = Vec::with_capacity(a.len());
        let mut more = false;
        for (i, x) in a.iter().enumerate() {
            let (s, under) = x.overflowing_sub(b.get(i).copied().unwrap_or(0));
            let (s, again) = s.overflowing_sub(u64::from(more));
            more = under || again;
            digits.push(s);
        }
        Big { negative, digits }.trimmed()
    }

    fn times(&self, o: &Big) -> Big {
        let mut digits = vec![0u64; self.digits.len() + o.digits.len()];
        for (i, &a) in self.digits.iter().enumerate() {
            let mut more = 0u128;
            for (j, &b) in o.digits.iter().enumerate() {
                let s = u128::from(a) * u128::from(b) + u128::from(digits[i + j]) + more;
                digits[i + j] = s as u64;
                more = s >> 64;
            }
            digits[i + o.digits.len()] = more as u64;
        }
        Big { negative: self.negative != o.negative, digits }.trimmed()
    }
}
