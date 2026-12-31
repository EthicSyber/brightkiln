//! Transforms of one line of complex numbers of any length.
//!
//! A length is split into factors: 4s first, then primes, a pass over the numbers for each (Stockham's way, which needs no reordering at the
//! end). Where 4 divides it, the four lines that every fourth number makes are transformed at once, a lane of [`Few`] each, and joined
//! by a last pass; that is what the compiler turns into vector instructions (those that every processor has: compiled for AVX2 this is no quicker). A length with a large prime in it becomes a
//! convolution, of a length without (Bluestein's way). Every step is fixed by the length alone, so the bits are the same everywhere.

use super::super::array::room;
use super::super::element::Complex;
use super::super::math::Turns;
use super::super::NumError;
use std::array::from_fn;

type C = Complex<f64>;

/// The largest prime that is a pass of its own.
const LARGEST: usize = 61;

/// `L` complex numbers.
#[derive(Clone, Copy)]
pub(super) struct Few<const L: usize> {
    re: [f64; L],
    im: [f64; L],
}

/// Works out each lane; written as a loop over the lanes, which the compiler makes one instruction of.
macro_rules! lanes {
    ($l:ident: $re:expr, $im:expr) => {{
        let mut out = Few::<L>::ZERO;
        for $l in 0..L {
            out.re[$l] = $re;
        }
        for $l in 0..L {
            out.im[$l] = $im;
        }
        out
    }};
}

impl<const L: usize> Few<L> {
    const ZERO: Few<L> = Few { re: [0.0; L], im: [0.0; L] };

    #[inline(always)]
    fn plus(self, o: Few<L>) -> Few<L> {
        lanes!(l: self.re[l] + o.re[l], self.im[l] + o.im[l])
    }

    #[inline(always)]
    fn minus(self, o: Few<L>) -> Few<L> {
        lanes!(l: self.re[l] - o.re[l], self.im[l] - o.im[l])
    }

    /// `self + o * by`
    #[inline(always)]
    fn plus_times(self, o: Few<L>, by: f64) -> Few<L> {
        lanes!(l: self.re[l] + o.re[l] * by, self.im[l] + o.im[l] * by)
    }

    /// Times `-i`.
    #[inline(always)]
    fn turned(self) -> Few<L> {
        lanes!(l: self.im[l], -self.re[l])
    }

    #[inline(always)]
    fn times(self, w: C) -> Few<L> {
        lanes!(l: self.re[l] * w.re - self.im[l] * w.im, self.re[l] * w.im + self.im[l] * w.re)
    }

    #[inline(always)]
    fn each_times(self, w: &Few<L>) -> Few<L> {
        lanes!(l: self.re[l] * w.re[l] - self.im[l] * w.im[l], self.re[l] * w.im[l] + self.im[l] * w.re[l])
    }
}

/// The transform of four numbers.
#[inline(always)]
fn four<const L: usize>([a, b, c, d]: [Few<L>; 4]) -> [Few<L>; 4] {
    let (s, t, u, v) = (a.plus(c), a.minus(c), b.plus(d), b.minus(d).turned());
    [s.plus(u), t.plus(v), s.minus(u), t.minus(v)]
}

/// The transform of a few numbers.
#[inline(always)]
fn small<const L: usize, const P: usize>(t: &mut [Few<L>; P], roots: &[C]) {
    match P {
        2 => (t[0], t[1]) = (t[0].plus(t[1]), t[0].minus(t[1])),
        4 => {
            let u = four([t[0], t[1], t[2], t[3]]);
            (t[0], t[1], t[2], t[3]) = (u[0], u[1], u[2], u[3]);
        }
        _ => odd(t, &roots[..P]),
    }
}

/// The transform of `t.len()` numbers, an odd count; `roots` are the powers of its root of 1.
#[inline(always)]
fn odd<const L: usize>(t: &mut [Few<L>], roots: &[C]) {
    let p = t.len();
    let half = p / 2;
    let first = t[0];
    let (mut sums, mut differences) = ([Few::<L>::ZERO; LARGEST / 2 + 1], [Few::<L>::ZERO; LARGEST / 2 + 1]);
    for j in 1..=half {
        (sums[j], differences[j]) = (t[j].plus(t[p - j]), t[j].minus(t[p - j]));
        t[0] = t[0].plus(sums[j]);
    }
    for k in 1..=half {
        let (mut even, mut rest) = (first, Few::ZERO);
        let mut at = 0;
        for j in 1..=half {
            at += k;
            if at >= p {
                at -= p;
            }
            even = even.plus_times(sums[j], roots[at].re);
            rest = rest.plus_times(differences[j], roots[at].im);
        }
        // (`rest` times i)
        let rest = rest.turned();
        (t[k], t[p - k]) = (even.minus(rest), even.plus(rest));
    }
}

/// A pass: transforms of `p` numbers, `s` times `m` of them.
struct Pass {
    p: usize,
    m: usize,
    s: usize,
    /// `p - 1` for each of `m`.
    twiddles: Vec<C>,
    roots: Vec<C>,
}

impl Pass {
    #[inline(always)]
    fn few<const L: usize, const P: usize>(&self, x: &[Few<L>], y: &mut [Few<L>]) {
        let (m, s) = (self.m, self.s);
        for (i, y) in y.chunks_exact_mut(s * P).enumerate() {
            let from: [&[Few<L>]; P] = from_fn(|j| &x[s * (i + m * j)..][..s]);
            let mut parts = y.chunks_exact_mut(s);
            let to: [&mut [Few<L>]; P] = from_fn(|_| &mut parts.next().expect("p parts")[..s]);
            if i == 0 {
                for q in 0..s {
                    let mut u = [Few::ZERO; P];
                    for j in 0..P {
                        u[j] = from[j][q];
                    }
                    small(&mut u, &self.roots);
                    for j in 0..P {
                        to[j][q] = u[j];
                    }
                }
                continue;
            }
            let w = &self.twiddles[i * (P - 1)..][..P - 1];
            for q in 0..s {
                let mut u = [Few::ZERO; P];
                for j in 0..P {
                    u[j] = from[j][q];
                }
                small(&mut u, &self.roots);
                to[0][q] = u[0];
                for j in 1..P {
                    to[j][q] = u[j].times(w[j - 1]);
                }
            }
        }
    }

    #[inline(always)]
    fn large<const L: usize>(&self, x: &[Few<L>], y: &mut [Few<L>]) {
        let (p, m, s) = (self.p, self.m, self.s);
        let mut t = [Few::ZERO; LARGEST];
        let t = &mut t[..p];
        for (i, y) in y.chunks_exact_mut(s * p).enumerate() {
            let w = &self.twiddles[i * (p - 1)..][..p - 1];
            for q in 0..s {
                t.iter_mut().enumerate().for_each(|(j, t)| *t = x[s * (i + m * j) + q]);
                odd(t, &self.roots);
                y[q] = t[0];
                for j in 1..p {
                    y[q + s * j] = if i == 0 { t[j] } else { t[j].times(w[j - 1]) };
                }
            }
        }
    }

    #[inline(always)]
    fn run<const L: usize>(&self, x: &[Few<L>], y: &mut [Few<L>]) {
        match self.p {
            2 => self.few::<L, 2>(x, y),
            3 => self.few::<L, 3>(x, y),
            4 => self.few::<L, 4>(x, y),
            5 => self.few::<L, 5>(x, y),
            7 => self.few::<L, 7>(x, y),
            _ => self.large(x, y),
        }
    }
}

/// The `n`th roots of 1. Only the first eighth of the circle is worked out where 4 divides `n`, and the first half elsewhere: the rest mirrors that.
struct Roots {
    n: usize,
    first: Vec<C>,
}

impl Roots {
    fn new(n: usize) -> Result<Roots, NumError> {
        let last = if n.is_multiple_of(4) { n / 8 } else { n / 2 };
        let turns = Turns::new(n, last)?;
        let mut first = room(last + 1)?;
        first.extend((0..=last).map(|k| turns.at(k)));
        Ok(Roots { n, first })
    }

    /// `exp(-2 pi i k / n)`, for `k` below `n`.
    #[inline(always)]
    fn at(&self, k: usize) -> C {
        let quarter = self.n / 4;
        if !self.n.is_multiple_of(4) {
            return if k > self.n / 2 { self.first[self.n - k].conj() } else { self.first[k] };
        }
        let (q, r) = (k / quarter, k % quarter);
        let w = if r > quarter / 2 {
            let w = self.first[quarter - r];
            C::new(-w.im, -w.re)
        } else {
            self.first[r]
        };
        match q {
            0 => w,
            1 => C::new(w.im, -w.re),
            2 => C::new(-w.re, -w.im),
            _ => C::new(-w.im, w.re),
        }
    }
}

/// The factors of `n` that passes are made of, or `None` if there is a larger prime.
fn factors(mut n: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for p in [4].into_iter().chain(2..=LARGEST) {
        while n.is_multiple_of(p) {
            out.push(p);
            n /= p;
        }
    }
    (n == 1).then_some(out)
}

/// The passes for a line of `n` numbers; `turns` are the roots for that length or a multiple of it.
fn passes(n: usize, factors: &[usize], turns: &Roots) -> Result<Vec<Pass>, NumError> {
    let every = turns.n / n;
    let (mut len, mut s) = (n, 1);
    factors
        .iter()
        .map(|&p| {
            let m = len / p;
            let mut twiddles = room(m * (p - 1))?;
            twiddles.extend((0..m).flat_map(|i| (1..p).map(move |j| (i, j))).map(|(i, j)| turns.at(i * j * s * every)));
            let roots = (0..p).map(|j| turns.at(j * (n / p) * every)).collect();
            let pass = Pass { p, m, s, twiddles, roots };
            (len, s) = (m, s * p);
            Ok(pass)
        })
        .collect()
}

enum Kind {
    /// One number, which is its own transform.
    One,
    /// A length that 4 does not divide.
    Plain(Vec<Pass>),
    /// A length that 4 divides: the passes for a fourth of it, and what joins the four lines, for four places at a time.
    Lanes(Vec<Pass>, Vec<[Few<4>; 3]>),
    /// As a convolution: the turns by which the numbers are multiplied, the transform of the other side, and the plan for the longer line.
    Long(Vec<C>, Vec<C>, Box<Plan>),
}

/// All that depends only on the length.
pub(crate) struct Plan {
    n: usize,
    kind: Kind,
}

/// Memory to work in, for one line at a time.
#[derive(Default)]
pub(crate) struct Work {
    one: [Vec<Few<1>>; 2],
    four: [Vec<Few<4>>; 2],
    long: Vec<C>,
}

fn sized<T: Clone>(v: &mut Vec<T>, n: usize, value: T) -> Result<&mut [T], NumError> {
    if v.len() < n {
        *v = room(n)?;
        v.resize(n, value);
    }
    Ok(&mut v[..n])
}

/// The numbers of 2, 3 and 5 alone, and of 4 from 16 on, are quick: the first of them from `n` on.
pub(super) fn quick(n: usize) -> usize {
    let step = if n <= 6 { 1 } else { 4 };
    let need = n.div_ceil(step);
    let mut best = need.checked_next_power_of_two().unwrap_or(need);
    let mut five = 1usize;
    while five < best {
        let mut three = five;
        while three < best {
            // times the power of 2 that is needed
            let Some(v) = need.div_ceil(three).checked_next_power_of_two().and_then(|t| t.checked_mul(three)) else {
                break;
            };
            best = best.min(v);
            three = three.saturating_mul(3);
        }
        five = five.saturating_mul(5);
    }
    best.saturating_mul(step)
}

impl Plan {
    pub(crate) fn new(n: usize) -> Result<Plan, NumError> {
        debug_assert!(n > 0);
        if n == 1 {
            return Ok(Plan { n, kind: Kind::One });
        }
        let Some(all) = factors(n) else {
            return Plan::long(n);
        };
        if !n.is_multiple_of(4) {
            return Ok(Plan { n, kind: Kind::Plain(passes(n, &all, &Roots::new(n)?)?) });
        }
        let m = n / 4;
        let turns = Roots::new(n)?;
        let mut join = room(m.div_ceil(4))?;
        for at in (0..m).step_by(4) {
            join.push(from_fn(|j| {
                let w: [C; 4] = from_fn(|l| if at + l < m { turns.at((at + l) * (j + 1)) } else { C::new(1.0, 0.0) });
                Few { re: w.map(|w| w.re), im: w.map(|w| w.im) }
            }));
        }
        Ok(Plan { n, kind: Kind::Lanes(passes(m, &factors(m).unwrap_or_default(), &turns)?, join) })
    }

    fn long(n: usize) -> Result<Plan, NumError> {
        let too_long = || NumError::new(crate::ErrorKind::Limit, format!("a transform cannot be {n} long"));
        let twice = n.checked_mul(2).ok_or_else(too_long)?;
        let turns = Roots::new(twice)?;
        let mut chirp = room(n)?;
        // (the turn of place k is k * k half steps; from one square to the next it is 2 k + 1)
        let mut square = 0;
        for k in 0..n {
            chirp.push(turns.at(square));
            square = (square + 2 * k + 1) % twice;
        }
        let m = quick(twice - 1);
        let inner = Plan::new(m)?;
        let mut other: Vec<C> = room(m)?;
        other.resize(m, C::default());
        for (k, w) in chirp.iter().enumerate() {
            let w = C::new(w.re, -w.im);
            other[k] = w;
            other[(m - k) % m] = w;
        }
        inner.run(&mut other, false, &mut Work::default())?;
        Ok(Plan { n, kind: Kind::Long(chirp, other, Box::new(inner)) })
    }

    /// Transforms a line of the plan's length in place; the other way, and divided by the length, if `back`.
    pub(crate) fn run(&self, line: &mut [C], back: bool, work: &mut Work) -> Result<(), NumError> {
        debug_assert_eq!(line.len(), self.n);
        match &self.kind {
            Kind::One => {}
            Kind::Plain(passes) => {
                let [x, y] = &mut work.one;
                let (x, y) = (sized(x, self.n, Few::ZERO)?, sized(y, self.n, Few::ZERO)?);
                ones(passes, line, back, x, y);
            }
            Kind::Lanes(passes, join) => {
                let [x, y] = &mut work.four;
                let (x, y) = (sized(x, self.n / 4, Few::ZERO)?, sized(y, self.n / 4, Few::ZERO)?);
                lanes(passes, join, line, back, x, y);
            }
            Kind::Long(chirp, other, inner) => {
                let mut long = std::mem::take(&mut work.long);
                let m = other.len();
                let l = sized(&mut long, m, C::default())?;
                l[self.n..].fill(C::default());
                for ((l, x), w) in l.iter_mut().zip(line.iter()).zip(chirp) {
                    *l = turned(*x, back) * *w;
                }
                inner.run(l, false, work)?;
                l.iter_mut().zip(other).for_each(|(l, o)| *l = *l * *o);
                inner.run(l, true, work)?;
                let by = if back { self.n as f64 } else { 1.0 };
                for ((x, l), w) in line.iter_mut().zip(l.iter()).zip(chirp) {
                    let v = turned(*l * *w, back);
                    *x = C::new(v.re / by, v.im / by);
                }
                work.long = long;
            }
        }
        Ok(())
    }
}

/// The parts exchanged if `back`: with that before and after, a transform is the inverse one.
#[inline(always)]
fn turned(x: C, back: bool) -> C {
    if back {
        C::new(x.im, x.re)
    } else {
        x
    }
}

fn ones(passes: &[Pass], line: &mut [C], back: bool, x: &mut [Few<1>], y: &mut [Few<1>]) {
    for (x, v) in x.iter_mut().zip(line.iter()) {
        let v = turned(*v, back);
        *x = Few { re: [v.re], im: [v.im] };
    }
    let (mut x, mut y) = (x, y);
    for p in passes {
        p.run(x, y);
        (x, y) = (y, x);
    }
    let by = if back { line.len() as f64 } else { 1.0 };
    for (v, x) in line.iter_mut().zip(x.iter()) {
        *v = turned(C::new(x.re[0] / by, x.im[0] / by), back);
    }
}

fn lanes(passes: &[Pass], join: &[[Few<4>; 3]], line: &mut [C], back: bool, x: &mut [Few<4>], y: &mut [Few<4>]) {
    for (x, v) in x.iter_mut().zip(line.as_chunks::<4>().0) {
        let v = v.map(|v| turned(v, back));
        *x = Few { re: v.map(|v| v.re), im: v.map(|v| v.im) };
    }
    let (mut x, mut y) = (x, y);
    for p in passes {
        p.run(x, y);
        (x, y) = (y, x);
    }
    let m = x.len();
    let by = if back { line.len() as f64 } else { 1.0 };
    let (a, rest) = line.split_at_mut(m);
    let (b, rest) = rest.split_at_mut(m);
    let (c, d) = rest.split_at_mut(m);
    let mut to = [a, b, c, d];
    for (i, w) in join.iter().enumerate() {
        let at = i * 4;
        let n = 4.min(m - at);
        let mut from = [Few::ZERO; 4];
        from[..n].copy_from_slice(&x[at..at + n]);
        // lane j of the four becomes line j
        let v: [Few<4>; 4] = from_fn(|j| Few { re: from.map(|f| f.re[j]), im: from.map(|f| f.im[j]) });
        let u = four([v[0], v[1].each_times(&w[0]), v[2].each_times(&w[1]), v[3].each_times(&w[2])]);
        for (to, u) in to.iter_mut().zip(u) {
            let out: [C; 4] = from_fn(|l| turned(C::new(u.re[l] / by, u.im[l] / by), back));
            to[at..at + n].copy_from_slice(&out[..n]);
        }
    }
}
