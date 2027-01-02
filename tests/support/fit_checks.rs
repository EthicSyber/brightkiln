//! Checks of `num::optimize`'s fitting and of its search within limits, on problems made from bytes. `tests/num_fit.rs` and the fuzz target `num_fit` share it.

use brightkiln::num::autodiff::{jacobian, Scalar};
use brightkiln::num::optimize::*;

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn next(&mut self) -> u8 {
        let Some((&b, rest)) = self.0.split_first() else { return 0 };
        self.0 = rest;
        b
    }

    fn below(&mut self, n: u8) -> usize {
        usize::from(self.next() % n)
    }

    /// A small number, or (if it may) one that is wild.
    fn number(&mut self, wild: bool) -> f64 {
        let b = self.next();
        match b {
            120 if wild => f64::INFINITY,
            121 if wild => f64::NAN,
            122 if wild => 1e300,
            123 if wild => -1e-300,
            124 if wild => 5e-324,
            125 if wild => 1e18,
            b => f64::from(b as i8) / 8.0,
        }
    }

    fn limits(&mut self, n: usize, wild: bool) -> (Vec<f64>, Vec<f64>) {
        let mut ends = (Vec::new(), Vec::new());
        for _ in 0..n {
            let (a, b) = (self.number(wild), self.number(wild));
            let (low, high) = match self.below(6) {
                0 | 1 => (f64::NEG_INFINITY, f64::INFINITY),
                2 => (a, f64::INFINITY),
                3 => (f64::NEG_INFINITY, b),
                4 => (a, a),
                _ if wild => (a, b),
                _ => (a.min(b), a.max(b)),
            };
            ends.0.push(low);
            ends.1.push(high);
        }
        ends
    }
}

fn inside(x: &[f64], low: &[f64], high: &[f64]) -> bool {
    x.iter().zip(low.iter().zip(high)).all(|(x, (l, h))| l <= x && x <= h)
}

fn bent<T: Scalar>(kind: u8, x: T) -> T {
    match kind % 8 {
        0..=2 => x,
        3 => x * x,
        4 => x.exp(),
        5 => x.sin(),
        6 => x.sqrt(),
        _ => T::constant(1.0) / x,
    }
}

/// Any fit, sensible or not: it ends, within its limits, no worse than it began.
pub fn any_fit(bytes: &[u8]) {
    let mut b = Bytes(bytes);
    let (n, many) = (1 + b.below(5), 1 + b.below(12));
    let wild = b.below(4) == 0;
    let kinds: Vec<u8> = (0..n).map(|_| b.next()).collect();
    let start: Vec<f64> = (0..n).map(|_| b.number(wild)).collect();
    let (low, high) = b.limits(n, wild);
    let size = b.number(wild);
    let outliers = match b.below(6) {
        0 => Outliers::Soften(size),
        1 => Outliers::Ignore(size),
        2 => Outliers::Soften(0.0),
        3 => Outliers::Ignore(0.0),
        _ => Outliers::Count,
    };
    let noise = if b.below(3) == 0 { (0..many).map(|_| b.number(wild).abs()).collect() } else { Vec::new() };
    let how = Fitting {
        low: low.clone(),
        high: high.clone(),
        outliers,
        noise,
        noise_is_known: b.below(2) == 0,
        ..Fitting::default()
    };
    let rows: Vec<f64> = (0..many * (n + 1)).map(|_| b.number(wild)).collect();
    fn off<T: Scalar>(x: &[T], out: &mut [T], kinds: &[u8], rows: &[f64]) {
        for (out, row) in out.iter_mut().zip(rows.chunks_exact(x.len() + 1)) {
            *out = T::constant(-row[x.len()]);
            for ((x, k), r) in x.iter().zip(kinds).zip(row) {
                *out += bent(*k, *x) * *r;
            }
        }
    }
    let plain = least_squares(
        |x, out| {
            assert!(inside(x, &low, &high), "asked outside the limits, at {x:?}");
            off(x, out, &kinds, &rows);
        },
        many,
        &start,
        &how,
    );
    let exact = least_squares_exact(|x, out| off(x, out, &kinds, &rows), many, &start, &how);
    for f in [&plain, &exact].into_iter().flatten() {
        assert!(inside(&f.x, &low, &high), "{f:?}");
        assert!(f.errors.iter().all(|e| *e >= 0.0), "{f:?}");
        assert!(f.weights.iter().all(|w| (0.0..=1.0).contains(w)), "{f:?}");
        if outliers == Outliers::Count {
            let begin: Vec<f64> = (0..n).map(|j| start[j].clamp(low[j], high[j])).collect();
            let mut y = vec![0.0; many];
            off(&begin, &mut y, &kinds, &rows);
            let was: f64 = y.iter().enumerate().map(|(i, y)| y / how.noise.get(i).unwrap_or(&1.0)).map(|y| y * y).sum();
            assert!(f.squares <= was * 1.005, "{} is more than {was} at the start: {f:?}", f.squares);
        }
    }
    // a straight one has one least sum, however it is looked for
    if kinds.iter().all(|k| k % 8 < 3) && outliers == Outliers::Count && !wild {
        if let (Ok(a), Ok(b)) = (&plain, &exact) {
            let all: f64 = rows.iter().map(|r| r * r).sum::<f64>();
            let all = how.noise.iter().fold(all, |all, s| all.max(all / (s * s)));
            assert!((a.squares - b.squares).abs() <= 1e-9 * all, "{a:?}\n{b:?}");
        }
        let given = low.iter().zip(&high).all(|(l, h)| l <= h) && how.noise.iter().all(|s| *s > 0.0);
        if given && many >= n {
            exact.unwrap_or_else(|e| panic!("{e}: {start:?} {how:?} {rows:?}"));
        }
    }
}

/// The lowest place of a bowl under linear conditions and limits that do leave a place: nowhere else that they allow is lower.
pub fn bowl(bytes: &[u8]) {
    let mut b = Bytes(bytes);
    let n = 1 + b.below(5);
    let (low, high) = b.limits(n, false);
    // a place that is allowed, and conditions around it
    let middle: Vec<f64> = (0..n).map(|j| b.number(false).clamp(low[j], high[j])).collect();
    let mut limits = Limits::new().between(&low, &high);
    let mut rows = Vec::new();
    for _ in 0..b.below(6) {
        let row: Vec<f64> = (0..n).map(|_| b.number(false)).collect();
        let at: f64 = row.iter().zip(&middle).map(|(a, x)| a * x).sum();
        let (l, h) = match b.below(4) {
            0 if rows.len() < 2 => (at, at),
            1 => (at, f64::INFINITY),
            2 => (at - b.number(false).abs(), at + b.number(false).abs()),
            _ => (f64::NEG_INFINITY, at + b.number(false).abs()),
        };
        limits = limits.linear(&row, l, h);
        rows.push((row, l, h));
    }
    let to: Vec<f64> = (0..n).map(|_| b.number(false)).collect();
    let steep: Vec<f64> = (0..n).map(|_| f64::from(b.next()) / 32.0 + 0.1).collect();
    let tilt = b.number(false) / 32.0;
    let start: Vec<f64> = (0..n).map(|_| b.number(false)).collect();
    fn value<T: Scalar>(x: &[T], to: &[f64], steep: &[f64], tilt: f64) -> T {
        let sum = x.iter().fold(T::constant(0.0), |s, x| s + *x);
        let each = x.iter().zip(to).zip(steep).map(|((x, t), s)| (*x - *t) * (*x - *t) * *s);
        each.fold(sum * sum * tilt.abs() + 1.0, |s, x| s + x)
    }
    let plain = |x: &[f64]| {
        assert!(inside(x, &low, &high), "asked outside the limits, at {x:?}");
        value(x, &to, &steep, tilt)
    };
    let given = || format!("{limits:?} to {to:?} by {steep:?} and {tilt} from {start:?}, {middle:?} is allowed");
    let found = [
        minimize_within(plain, &start, &limits, &Search::default()),
        minimize_within_exact(|x| value(x, &to, &steep, tilt), &start, &limits, &Search::default()),
    ];
    for m in found {
        let m = m.unwrap_or_else(|e| panic!("{e}: {}", given()));
        assert!(inside(&m.x, &low, &high), "{m:?}: {}", given());
        for (row, l, h) in &rows {
            let (at, size) = row.iter().zip(&m.x).fold((0.0, 0.0), |(s, t), (a, x)| (s + a * x, t + (a * x).abs()));
            let play = 1e-9 * (size + 1.0);
            assert!(at >= l - play && at <= h + play, "{row:?} is {at}, {l} to {h}: {m:?}: {}", given());
        }
        // Towards any allowed place it goes up. Those are found by going from the middle one until something is in the way.
        let y = value(&m.x, &to, &steep, tilt);
        let slopes: Vec<f64> = {
            let sum: f64 = m.x.iter().sum();
            (0..n).map(|j| 2.0 * steep[j] * (m.x[j] - to[j]) + 2.0 * tilt.abs() * sum).collect()
        };
        for way in 0..4 * n + 1 {
            let d: Vec<f64> = (0..n)
                .map(|j| match way {
                    0 => 0.0,
                    w if w <= 2 * n => f64::from(u8::from((w - 1) / 2 == j)) * if w % 2 == 0 { 1.0 } else { -1.0 },
                    w => f64::from(((w * 7 + j * 5) % 11) as u8) - 5.0,
                })
                .collect();
            let mut t = 8.0f64;
            for j in 0..n {
                let end = if d[j] > 0.0 { high[j] } else { low[j] };
                if d[j] != 0.0 {
                    t = t.min((end - middle[j]) / d[j]);
                }
            }
            for (row, l, h) in &rows {
                let by: f64 = row.iter().zip(&d).map(|(a, d)| a * d).sum();
                let at: f64 = row.iter().zip(&middle).map(|(a, x)| a * x).sum();
                if by != 0.0 {
                    t = t.min(((if by > 0.0 { *h } else { *l }) - at) / by);
                }
            }
            let t = t.max(0.0);
            let up: f64 = (0..n).map(|j| slopes[j] * (middle[j] + t * d[j] - m.x[j])).sum();
            assert!(up >= -1e-4 * (y + 1.0), "{m:?} goes down by {up} towards {d:?} {t}: {}", given());
        }
    }
}

/// Any search within limits, sensible or not: it ends, and what it finds is allowed.
pub fn any_search(bytes: &[u8]) {
    let mut b = Bytes(bytes);
    let n = 1 + b.below(4);
    let wild = b.below(4) == 0;
    let (low, high) = b.limits(n, wild);
    let start: Vec<f64> = (0..n).map(|_| b.number(wild)).collect();
    let mut all = Vec::new();
    fn mixed<T: Scalar>(x: &[T], kinds: &[u8], by: &[f64]) -> T {
        let n = x.len();
        let each = (0..n).map(|j| bent(kinds[j], x[j]) * x[(j + usize::from(kinds[j] / 64)) % n] * by[j]);
        each.fold(T::constant(by[n]), |s, x| s + x)
    }
    for _ in 0..b.below(4) {
        let kinds: Vec<u8> = (0..n).map(|_| b.next()).collect();
        let by: Vec<f64> = (0..=n).map(|_| b.number(wild)).collect();
        let (l, h) = match b.below(4) {
            0 => (0.0, 0.0),
            1 => (f64::NEG_INFINITY, b.number(wild)),
            2 => (b.number(wild), f64::INFINITY),
            _ => (b.number(wild), b.number(wild)),
        };
        all.push((kinds, by, l, h));
    }
    let mut limits = Limits::new().between(&low, &high);
    for (i, (kinds, by, l, h)) in all.iter().enumerate() {
        limits = match i % 3 {
            0 => limits.condition(move |x| mixed(x, kinds, by), *l, *h),
            1 => limits.condition_exact(move |x| mixed(x, kinds, by), *l, *h),
            _ => limits.linear(&by[..n], *l, *h),
        };
    }
    let kinds: Vec<u8> = (0..n).map(|_| b.next()).collect();
    let by: Vec<f64> = (0..=n).map(|_| b.number(wild)).collect();
    let simplex = b.below(8) == 0;
    let search =
        Search { how: if simplex { How::Simplex } else { How::Slopes }, most_calls: 2000, ..Search::default() };
    let plain = |x: &[f64]| {
        assert!(inside(x, &low, &high), "asked outside the limits, at {x:?}");
        mixed(x, &kinds, &by)
    };
    let found = [
        minimize_within(plain, &start, &limits, &search),
        minimize_within_exact(|x| mixed(x, &kinds, &by), &start, &limits, &search),
    ];
    let value = (kinds, by);
    for (exact, m) in found.into_iter().enumerate().filter_map(|(i, m)| Some((i == 1, m.ok()?))) {
        assert!(inside(&m.x, &low, &high), "{m:?}");
        // (from a start that far away, a condition may be off by more)
        let near = m.x.iter().all(|x| x.abs() < 1e9);
        for (i, (kinds, by, l, h)) in all.iter().enumerate().filter(|_| near) {
            let sizes: Vec<f64> = by.iter().map(|b| b.abs()).collect();
            let (at, size): (f64, f64) = if i % 3 == 2 {
                m.x.iter().zip(by).fold((0.0, 0.0), |(s, t), (x, b)| (s + x * b, t + (x * b).abs()))
            } else {
                (
                    mixed(&m.x, kinds, by),
                    sizes[n]
                        + (0..n)
                            .map(|j| (bent(kinds[j], m.x[j]) * m.x[(j + usize::from(kinds[j] / 64)) % n] * by[j]).abs())
                            .sum::<f64>(),
                )
            };
            let first = (0..n).map(|j| start[j].clamp(low[j], high[j])).collect::<Vec<_>>();
            // (the search may have begun elsewhere, where the linear ones hold)
            let usual = mixed(&first, kinds, by).abs();
            let steep = jacobian(|x, out| out[0] = mixed(x, kinds, by), &m.x, 1).unwrap().1;
            let size = size + steep.iter().zip(&m.x).map(|(s, x)| (s * x).abs() + 1e-4 * s.abs()).sum::<f64>();
            let play = 1e-7 * (size + 1.0 + if usual.is_finite() { usual } else { 0.0 });
            assert!(!(at < l - play || at > h + play), "{at} for {l} to {h}: {m:?} {limits:?} from {start:?}, condition {i} {kinds:?} {by:?}, {play:e}; exact {exact}, of {value:?}");
        }
    }
}
