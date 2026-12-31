//! Checks of `num::optimize`, `num::integrate` and `num::interpolate` on any functions and numbers at all: that what is found is what was asked for, that nothing
//! panics, and that every search ends. `tests/num_methods.rs` and the fuzz target `num_methods` share it.

use brightkiln::num::integrate::*;
use brightkiln::num::interpolate::*;
use brightkiln::num::optimize::*;
use brightkiln::num::{math, Array};

/// Numbers made from bytes, and from the place after the last one.
struct Source<'a> {
    bytes: std::slice::Iter<'a, u8>,
    place: u64,
}

impl Source<'_> {
    fn byte(&mut self) -> u8 {
        self.place = self.place.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        self.bytes.next().copied().unwrap_or((self.place >> 56) as u8)
    }

    fn bits(&mut self) -> u64 {
        (0..8).fold(0, |b, _| (b << 8) | u64::from(self.byte()))
    }

    /// From -1 to 1.
    fn part(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    /// Any number: small whole ones, plain ones, of every size, and any bits.
    fn number(&mut self) -> f64 {
        const ODD: [f64; 8] = [0.0, 1.0, -1.0, 0.5, f64::MAX, f64::MIN_POSITIVE, f64::INFINITY, f64::NAN];
        match self.byte() % 16 {
            0..=5 => f64::from(self.byte() as i8),
            6..=10 => self.part() * 5.0,
            11 | 12 => (self.part() * 20.0).exp() * self.part().signum(),
            13 => (self.part() * 600.0).exp(),
            14 => ODD[self.byte() as usize % 8],
            _ => f64::from_bits(self.bits()),
        }
    }

    /// Mostly plain numbers.
    fn plain(&mut self) -> f64 {
        if self.byte() < 8 {
            self.number()
        } else if self.byte().is_multiple_of(3) {
            f64::from(self.byte() % 9) - 4.0
        } else {
            self.part() * 4.0
        }
    }

    fn numbers(&mut self, n: usize) -> Vec<f64> {
        let any = self.byte().is_multiple_of(6);
        (0..n).map(|_| if any { self.number() } else { self.plain() }).collect()
    }

    /// A function of one number: smooth, with edges, with jumps, with places where it is infinite or NaN.
    fn function(&mut self) -> impl Fn(f64) -> f64 + Clone {
        let (kind, v) = (self.byte() % 12, self.numbers(4));
        move |x: f64| {
            let u = v[0] * x + v[1];
            match kind {
                0 => ((v[0] * x + v[1]) * x + v[2]) * x + v[3],
                1 => math::sin(u) + v[2],
                2 => math::exp(u) - v[2].abs(),
                3 => u.abs() - v[2],
                4 => v[2] / u + v[3],
                5 => u.floor() + v[2],
                6 => u.sqrt() - v[2],
                7 => math::ln(u) - v[2],
                8 => v[2] / (1.0 + u * u) + v[3],
                9 => math::exp(-u * u) * v[2],
                10 => u.abs().sqrt() + v[2] * x,
                _ => math::tanh(u) * v[2] + v[3],
            }
        }
    }

    fn points<const N: usize>(&mut self, n: usize) -> Vec<[f64; N]> {
        (0..n).map(|_| self.numbers(N).try_into().unwrap()).collect()
    }
}

pub fn run(bytes: &[u8]) {
    let mut s = Source { bytes: bytes.iter(), place: bytes.len() as u64 };
    match s.byte() % 7 {
        0 => roots(&mut s),
        1 => polynomials(&mut s),
        2 => minima(&mut s),
        3 => several(&mut s),
        4 => integrals(&mut s),
        5 => splines(&mut s),
        _ => curves(&mut s),
    }
}

fn roots(s: &mut Source) {
    let (f, a, b) = (s.function(), s.plain(), s.plain());
    if let Ok(r) = root(&f, a, b) {
        assert!(r.x >= a.min(b) && r.x <= a.max(b), "{r:?} between {a:e} and {b:e}");
        assert_eq!(f(r.x), r.value);
        assert!(r.calls < 300, "{r:?} between {a:e} and {b:e}");
        // it is 0, or the sign changes at the next number or the one after
        let changes = [r.x.next_up(), r.x.next_down()].into_iter().flat_map(|x| [x, x.next_up(), x.next_down()]);
        assert!(r.value == 0.0 || changes.into_iter().any(|x| f(x) == 0.0 || (f(x) < 0.0) != (r.value < 0.0)), "{r:?}");
    }
    if let Ok(r) = root_near(&f, a) {
        assert!(r.x.is_finite() && f(r.x) == r.value);
    }
    let slope = |x: f64| (f(x + 1e-5) - f(x - 1e-5)) / 2e-5;
    if let Ok(r) = root_newton(|x| (f(x), slope(x)), a) {
        assert!(r.x.is_finite() && f(r.x) == r.value);
    }
}

fn polynomials(s: &mut Source) {
    let n = s.byte() as usize % 12;
    let c = s.numbers(n);
    let Ok(roots) = polynomial_roots(&c.clone().into()) else { return };
    let first = c.iter().position(|&x| x != 0.0).unwrap();
    assert_eq!(roots.len(), n - 1 - first);
    // (a root under the smallest normal number has fewer digits)
    for z in roots.iter().filter(|z| z.re == 0.0 && z.im == 0.0 || z.re.hypot(z.im) > 1e-300) {
        // small next to what its terms add up to
        let (mut re, mut im, mut most) = (0.0, 0.0, 0.0);
        let far = z.re.hypot(z.im);
        for &c in &c {
            (re, im) = (re * z.re - im * z.im + c, re * z.im + im * z.re);
            most = most * far + c.abs();
        }
        assert!(
            !most.is_finite() || most < 1e-280 || re.hypot(im) <= 1e-9 * most,
            "{c:?}: {z:?} gives {re:e}, {im:e} of {most:e}"
        );
        assert!(z.im == 0.0 || roots.iter().any(|w| w.re == z.re && w.im == -z.im), "{c:?}: {z:?} alone");
    }
}

fn minima(s: &mut Source) {
    let (f, a, b) = (s.function(), s.plain(), s.plain());
    if let Ok(m) = minimize_between(&f, a, b) {
        assert!(m.x >= a && m.x <= b && f(m.x) == m.value, "{m:?} between {a:e} and {b:e}");
        assert!([a, b].iter().all(|&x| f(x).is_nan() || m.value <= f(x)), "{m:?}, less at the ends {a:e} or {b:e}");
    }
    if let Ok(m) = minimize_near(&f, a) {
        assert!(m.x.is_finite() && m.value <= f(a) && f(m.x) == m.value, "{m:?} near {a:e}");
    }
}

fn several(s: &mut Source) {
    let n = s.byte() as usize % 4;
    let start = s.numbers(n);
    let parts: Vec<_> = (0..n).map(|_| s.function()).collect();
    let mixed = s.numbers(n * n);
    let sums = |p: &[f64], i: usize| (0..n).map(|j| mixed[i * n + j] * p[j]).sum::<f64>();
    let f = |p: &[f64]| (0..n).map(|i| parts[i](sums(p, i))).sum::<f64>();
    for how in [How::Slopes, How::Simplex] {
        if let Ok(m) = minimize(f, &start, &Search { how, most_calls: 2000, ..Search::default() }) {
            assert!(m.value <= f(&start) && f(&m.x) == m.value, "{m:?} from {start:?}");
        }
    }
    let equations = |p: &[f64], out: &mut [f64]| (0..n).for_each(|i| out[i] = parts[i](sums(p, i)));
    if let Ok(r) = root_system(equations, &start) {
        let mut out = vec![0.0; n];
        equations(&r.x, &mut out);
        assert_eq!(out, r.values);
        assert!(out.iter().all(|v| v.is_finite()));
    }
}

fn integrals(s: &mut Source) {
    let (f, a, b) = (s.function(), s.plain(), s.plain());
    let within = [1e-11, 1e-6, 1e-3][s.byte() as usize % 3];
    let one = quad_within(&f, a, b, within);
    if let Ok(i) = one {
        assert!(i.value.is_finite() && i.error >= 0.0, "{i:?}");
        // the other way round it is the same with the other sign
        assert_eq!(quad_within(&f, b, a, within).unwrap().value, -i.value);
    }
    let n = s.byte() as usize % 9;
    let mut x = s.numbers(n);
    let y: Array<f64> = s.numbers(n).into();
    x.sort_by(f64::total_cmp);
    let x = Array::from(x);
    let all = trapezoid(&y, &x, 0).unwrap().item().unwrap();
    let steps = running_trapezoid(&y, &x).unwrap();
    assert!(n == 0 || steps.iter().last().unwrap().to_bits() == all.to_bits() || all.is_nan());
    let _ = simpson(&y, &x, -1);
}

fn splines(s: &mut Source) {
    let n = s.byte() as usize % 10;
    let mut x = s.numbers(n);
    let mut y = s.numbers(n);
    x.sort_by(f64::total_cmp);
    x.dedup();
    y.truncate(x.len());
    let (a, b) = (s.plain(), s.plain());
    let kind = s.byte() % 5;
    if kind == 3 && !y.is_empty() {
        *y.last_mut().unwrap() = y[0];
    }
    let (ax, ay) = (Array::from(x.clone()), Array::from(y.clone()));
    let at = s.numbers(5);
    if let Ok(v) = interp(&at.clone().into(), &ax, &ay) {
        let (low, high) = y.iter().fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(v.iter().zip(&at).all(|(v, a)| a.is_nan() && v.is_nan()
            || v >= low - low.abs() * 1e-15 && v <= high + high.abs() * 1e-15
            || !(high - low).is_finite()));
    }
    let spline = match kind {
        0 => Spline::cubic(&ax, &ay, Ends::Smooth),
        1 => Spline::cubic(&ax, &ay, Ends::Natural),
        2 => Spline::cubic(&ax, &ay, Ends::Slopes(a, b)),
        3 => Spline::cubic(&ax, &ay, Ends::Periodic),
        _ => Spline::monotone(&ax, &ay),
    };
    for &t in &at {
        if let Ok(s) = &spline {
            let _ = (s.at(t), s.slope(t), s.bend(t), s.area(t, a));
        }
    }
    let Ok(spline) = spline else { return };
    for (x, y) in x.iter().zip(&y) {
        assert_eq!(spline.at(*x), *y, "{spline:?} at {x:e}");
    }
    if kind == 4 {
        for i in 1..x.len() {
            let (low, high) = (y[i - 1].min(y[i]), y[i - 1].max(y[i]));
            let slack = 1e-14 * low.abs().max(high.abs());
            for k in 1..8 {
                let v = spline.at(x[i - 1] + (x[i] - x[i - 1]) * f64::from(k) / 8.0);
                assert!(
                    v >= low - slack && v <= high + slack || !v.is_finite(),
                    "{spline:?} gives {v:e} after point {}",
                    i - 1
                );
            }
        }
    }
}

fn curves(s: &mut Source) {
    let p = s.points::<2>(4);
    let c = Bezier::new([p[0], p[1], p[2], p[3]]);
    let far = p.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs()));
    let sound = p.iter().flatten().all(|x| x.is_finite()) && far < 1e300 && far > 1e-290;
    let to: [f64; 2] = s.numbers(2).try_into().unwrap();
    let t = (s.part() + 1.0) * 0.5;
    let (length, near, (low, high)) = (c.length(), c.nearest(to), c.bounds());
    let place = c.t_at(length * t);
    let _ = (c.part(t, s.number()), c.at(s.number()), c.flat(s.number()).len());
    if sound {
        let slack = far * 1e-13;
        let half = c.split(t);
        assert!((half.0.length() + half.1.length() - length).abs() <= slack * 100.0, "{c:?} at {t}");
        assert!((c.split(place).0.length() - length * t).abs() <= slack * 100.0, "{c:?} at {t}: {place}");
        let mut lines = 0.0;
        let mut last = c.at(0.0);
        for i in 0..=100 {
            let q = c.at(f64::from(i) / 100.0);
            assert!(
                (0..2).all(|k| q[k] >= low[k] - slack && q[k] <= high[k] + slack),
                "{c:?} at {i}/100, {low:?} {high:?}"
            );
            if to[0].is_finite() && to[1].is_finite() && to[0].abs().max(to[1].abs()) < 1e300 {
                let d = math::hypot(q[0] - to[0], q[1] - to[1]);
                assert!(near.distance <= d + slack + d * 1e-13, "{c:?} to {to:?}: {near:?}, {d:e} at {i}/100");
            }
            lines += math::hypot(q[0] - last[0], q[1] - last[1]);
            last = q;
        }
        assert!(length >= lines - slack * 100.0, "{c:?}: {length:e}, lines {lines:e}");
    }
    let n = s.byte() as usize % 7;
    let points = s.points::<3>(n);
    let closed = s.byte().is_multiple_of(2);
    if let Ok(path) = BezierPath::through(&points, closed) {
        let beads = path.even(9).unwrap();
        assert_eq!(beads.len(), 9);
        assert_eq!(path.at(0.0), points[0]);
        assert!(path.length().is_finite());
        let q = path.nearest(points[n - 1]);
        assert!(q.distance <= 1e-12 * points.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs())), "{path:?}: {q:?}");
        let _ = (path.bounds(), path.flat(0.1).len(), path.velocity(s.number()), path.t_at(s.number()));
    }
}
