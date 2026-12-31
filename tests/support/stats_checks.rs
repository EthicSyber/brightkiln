//! Checks of `num::stats`, `num::random` and `num::noise` on any numbers at all: that chances are chances, that what belongs together agrees, and that nothing
//! panics or hangs. `tests/num_stats.rs` and the fuzz target `num_stats` share it.

use brightkiln::num::noise::Noise;
use brightkiln::num::random::Generator;
use brightkiln::num::stats::{self, *};
use brightkiln::num::Array;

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
        (0..8).fold(0, |b, _| b << 8 | u64::from(self.byte()))
    }

    /// From 0 to 1.
    fn part(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Any number: small whole ones, plain ones, of every size, and any bits.
    fn number(&mut self) -> f64 {
        const ODD: [f64; 8] = [0.0, 1.0, -1.0, 0.5, f64::MAX, f64::MIN_POSITIVE, f64::INFINITY, f64::NAN];
        match self.byte() % 16 {
            0..=4 => f64::from(self.byte() as i8),
            5..=9 => self.part() * 10.0 - 5.0,
            10..=12 => (self.part() * 40.0 - 20.0).exp(),
            13 => (self.part() - 0.5) * 1e6,
            14 => ODD[self.byte() as usize % 8],
            _ => f64::from_bits(self.bits()),
        }
    }

    /// As many as said: mostly all plain.
    fn numbers(&mut self, n: usize) -> Array<f64> {
        let any = self.byte().is_multiple_of(8);
        let whole = self.byte().is_multiple_of(3);
        Array::from_fn(&[n], |_| {
            if any {
                self.number()
            } else if whole {
                f64::from(self.byte() % 16)
            } else {
                self.part() * 8.0 - 3.0
            }
        })
        .unwrap()
    }

    fn distribution(&mut self) -> Option<Distribution> {
        let kind = self.byte() % 10;
        let (a, b) = (self.number(), self.number());
        match kind {
            0 => Distribution::normal(a, b),
            1 => Distribution::uniform(a, b),
            2 => Distribution::exponential(a),
            3 => Distribution::gamma(a, b),
            4 => Distribution::beta(a, b),
            5 => Distribution::student_t(a),
            6 => Distribution::chi_squared(a),
            7 => Distribution::f(a, b),
            8 => Distribution::binomial(a.abs() as u64, self.part()),
            _ => Distribution::poisson(a),
        }
        .ok()
    }
}

pub fn chance(what: &str, p: f64) {
    assert!((0.0..=1.0).contains(&p), "{what}: a chance of {p}");
}

/// That a distribution's functions agree with one another at `x` and at the chance `p`.
pub fn distribution(d: &Distribution, x: f64, p: f64) {
    let what = format!("{d:?} at {x:e}");
    let (low, high) = d.support();
    let (under, over, f) = (d.cdf(x), d.sf(x), d.pdf(x));
    if x.is_nan() {
        assert!(under.is_nan() && over.is_nan() && f.is_nan(), "{what}");
    } else {
        chance(&what, under);
        chance(&what, over);
        assert!((under + over - 1.0).abs() < 1e-12, "{what}: {under} and {over}");
        assert!(f >= 0.0, "{what}: a density of {f}");
        let next = if x.is_finite() { x + x.abs() * 1e-3 + 1e-3 } else { x };
        assert!(d.cdf(next) >= under * (1.0 - 1e-12), "{what}: the chance falls to {} at {next:e}", d.cdf(next));
    }
    for above in [false, true] {
        let q = if above { d.quantile_above(p) } else { d.quantile(p) };
        let what = format!("{d:?}: the quantile {q:e} for {p:e}, above: {above}");
        assert!((low..=high).contains(&q), "{what}");
        let at = |x: f64| if above { d.sf(x) } else { d.cdf(x) };
        if d.is_discrete() {
            if q < 1e15 {
                let ok = |k: f64| if above { at(k) <= p + 1e-12 * p } else { at(k) >= p - 1e-12 * p };
                assert!(ok(q) || p == 1.0 || p == 0.0, "{what}");
                let far = |k: f64| if above { at(k) >= p - 1e-12 } else { at(k) <= p + 1e-12 };
                assert!(q == 0.0 || far(q - 1.0), "{what}: one less has it too");
            }
        } else if p > 1e-290 && p < 1.0 && q.is_finite() && q.abs() > 1e-290 {
            // between what its neighbours give
            let by = q.abs() * 4e-15;
            let (a, b) = (at(q - by), at(q + by));
            let (a, b) = (a.min(b), a.max(b));
            assert!(a * (1.0 - 1e-11) <= p && p <= b * (1.0 + 1e-11) + 1e-300, "{what}: from {a:e} to {b:e}");
        }
    }
}

fn same(what: &str, a: f64, b: f64, by: f64) {
    assert!(a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() <= by, "{what}: {a:e} and {b:e}");
}

fn tested(what: &str, t: Test) {
    if !t.p.is_nan() {
        chance(what, t.p);
    }
}

pub fn run(bytes: &[u8]) {
    let mut s = Source { bytes: bytes.iter(), place: 1 };
    match s.byte() % 6 {
        0 | 1 => {
            let Some(d) = s.distribution() else {
                return;
            };
            let p = match s.byte() % 4 {
                0 => (-s.part() * 600.0).exp(),
                1 => 1.0 - s.part() * 1e-9,
                _ => s.part(),
            };
            let near = d.quantile(s.part());
            let x = if s.byte().is_multiple_of(4) { s.number() } else { near };
            distribution(&d, x, p);
            let (low, high) = d.support();
            let mut g = Generator::new(s.bits());
            for _ in 0..8 {
                let x = g.draw(&d);
                assert!((low..=high).contains(&x), "{d:?} gave {x:e}");
            }
        }
        2 => {
            let n = 1 + s.byte() as usize % 60;
            let (m, side) =
                (1 + s.byte() as usize % 60, [Side::Both, Side::Less, Side::Greater][s.byte() as usize % 3]);
            let (a, b, c) = (s.numbers(n), s.numbers(m), s.numbers(n));
            for (what, t) in [
                ("t", t_test(&a, 1.0, side)),
                ("t, two", t_test_two(&a, &b, false, side)),
                ("t, two of the same variance", t_test_two(&a, &b, true, side)),
                ("t, pairs", t_test_pairs(&a, &c, side)),
                ("Mann-Whitney", mann_whitney(&a, &b, side)),
                ("Wilcoxon", wilcoxon(&a, side)),
                ("analysis of variance", anova(&[&a, &b, &c])),
                ("Kolmogorov-Smirnov, two", ks_test_two(&a, &b)),
                ("chi-squared", chi_squared_test(&a, None)),
                ("chi-squared, expected", chi_squared_test(&a, Some(&a))),
            ] {
                if let Ok(t) = t {
                    tested(what, t);
                }
            }
            if let Some(d) = s.distribution() {
                if let Ok(t) = ks_test(&a, &d) {
                    tested("Kolmogorov-Smirnov", t);
                }
            }
            for c in [pearson(&a, &c), spearman(&a, &c)].into_iter().flatten() {
                assert!(c.r.is_nan() || (-1.0..=1.0).contains(&c.r), "{c:?}");
                assert!(c.p.is_nan() || (0.0..=1.0).contains(&c.p), "{c:?}");
            }
            let _ = linear_fit(&a, &c);
            let _ = mean_interval(&a, 0.9);
            for wide in 1..=n.min(4) {
                let rows = n / wide;
                let x = a
                    .slice(&[(0..(rows * wide) as isize).into()])
                    .unwrap()
                    .reshape(&[rows as isize, wide as isize])
                    .unwrap();
                let y = c.slice(&[(0..rows as isize).into()]).unwrap();
                let _ = (covariance(&x, 1), correlations(&x), chi_squared_table(&x, true));
                if let Ok(r) = regression(&x, &y, side == Side::Both) {
                    assert_eq!(r.coefficients.len(), wide + usize::from(side == Side::Both));
                }
            }
        }
        3 => {
            let n = 1 + s.byte() as usize;
            let a = s.numbers(n);
            let d = describe(&a).unwrap();
            let r: Running = a.iter().collect();
            let mut halves: Running = a.iter().take(n / 2).collect();
            halves.merge(&a.iter().skip(n / 2).collect());
            let plain = d.max.abs().max(d.min.abs()) < 1e10;
            for r in [r, halves] {
                assert_eq!(r.count() as usize, d.count);
                same("the smallest", r.min(), if d.min.is_nan() { f64::NAN } else { d.min }, 0.0);
                same("the largest", r.max(), d.max, 0.0);
                if plain {
                    let size = d.max.abs().max(d.min.abs());
                    same("the mean", r.mean(), d.mean, 1e-13 * size);
                    same("the variance", r.var(0), a.var(0).unwrap(), 1e-12 * size * size);
                }
            }
            let q = s.part();
            let mut running = RunningQuantiles::with_size(20 + s.byte() as usize).unwrap();
            let mut other = running.clone();
            for (i, x) in a.iter().enumerate() {
                if i % 3 == 0 { &mut other } else { &mut running }.push(x);
            }
            running.merge(&other);
            assert_eq!(running.count() as usize, n);
            let (low, high) = (running.quantile(0.0), running.quantile(1.0));
            same("the smallest", low, d.min, 0.0);
            same("the largest", high, d.max, 0.0);
            let at = running.quantile(q);
            assert!(at.is_nan() == d.min.is_nan() && (at.is_nan() || (low..=high).contains(&at)), "{at}");
            assert!(at.is_nan() || at <= running.quantile((q + 0.1).min(1.0)), "{q} of {a}");
            let x = s.number();
            if !x.is_nan() && !at.is_nan() {
                chance("the part under", running.part_under(x));
            }
            let bins = match s.byte() % 4 {
                0 => Bins::Auto,
                1 => Bins::Count(1 + s.byte() as usize),
                2 => Bins::Range(1 + s.byte() as usize, s.number(), s.number()),
                _ => Bins::Edges((0..s.byte() % 12).map(|_| s.number()).collect()),
            };
            if let Ok(h) = histogram(&a, &bins) {
                let e = h.edges.to_vec();
                assert_eq!(e.len(), h.counts.len() + 1);
                for (i, c) in h.counts.iter().enumerate() {
                    let last = i + 2 == e.len();
                    let inside = a.iter().filter(|&x| e[i] <= x && (x < e[i + 1] || (last && x == e[i + 1]))).count();
                    assert_eq!(c as usize, inside, "bin {i} of {bins:?} for {a}");
                }
            }
        }
        4 => {
            let mut g = Generator::new(s.bits());
            let n = s.byte() as usize;
            let k = s.byte() as usize % (n + 1);
            let mut picked = g.sample(n, k).unwrap();
            assert_eq!(picked.len(), k);
            picked.sort_unstable();
            picked.dedup();
            assert!(picked.len() == k && picked.iter().all(|&i| (0..n as i64).contains(&i)));
            let (low, high) = (s.bits() as i64, s.bits() as i64);
            if let Ok(a) = g.integers(&[9], low, high) {
                assert!(a.iter().all(|x| (low..high).contains(&x)), "{low} to {high}: {a}");
            }
            let weights = s.numbers(n);
            let weights = weights.to_vec();
            if let Ok(a) = g.weighted(&weights, 9) {
                assert!(a.iter().all(|&i| weights[i as usize] > 0.0), "{a:?} by {weights:?}");
            }
            let mut order: Vec<usize> = (0..n).collect();
            g.shuffle(&mut order);
            order.sort_unstable();
            assert!(order.iter().enumerate().all(|(i, &x)| i == x));
        }
        _ => {
            let one = Noise::new(s.bits());
            let many = one.layered_by(1 + u32::from(s.byte() % 9), 1.0 + s.part() * 3.0, s.part()).unwrap();
            let (x, y, z) = (s.number(), s.number(), s.number());
            for n in [one, many] {
                for (v, known) in [
                    (n.at(x), x.is_finite()),
                    (n.at_2(x, y), x.is_finite() && y.is_finite()),
                    (n.at_3(x, y, z), x.is_finite() && y.is_finite() && z.is_finite()),
                ] {
                    assert!(if known { (-1.0..=1.0).contains(&v) } else { v.is_nan() }, "{v} at {x:e}, {y:e}, {z:e}");
                }
            }
            if x.abs().max(y.abs()).max(z.abs()) < 1e6 {
                // no jumps
                let d = 1e-6;
                same("a step", one.at(x + d), one.at(x), 2e-5);
                same("a step", one.at_2(x + d, y), one.at_2(x, y), 2e-5);
                same("a step", one.at_3(x, y, z + d), one.at_3(x, y, z), 2e-5);
            }
        }
    }
    let _ = stats::describe(&Array::<f64>::zeros(&[0]).unwrap()).unwrap_err();
}
