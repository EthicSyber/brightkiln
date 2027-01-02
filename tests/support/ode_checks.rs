//! Checks of `num::ode` on equations made from bytes. `tests/num_ode.rs` and the fuzz target `num_ode` share it.

use brightkiln::num::autodiff::Scalar;
use brightkiln::num::ode::*;

fn number(b: u8, wild: bool) -> f64 {
    match b {
        120 if wild => f64::INFINITY,
        121 if wild => f64::NAN,
        122 if wild => 1e300,
        123 if wild => 5e-324,
        124 if wild => 1e9,
        b => f64::from(b as i8) / 16.0,
    }
}

/// How the values change, as the bytes have it: each by a few products of others, some of them bent.
fn change<T: Scalar>(t: f64, y: &[T], out: &mut [T], bytes: &[u8], wild: bool) {
    let n = y.len();
    for (i, out) in out.iter_mut().enumerate() {
        let mut sum = T::constant(0.0);
        for part in bytes.as_chunks::<4>().0.iter().skip(i).step_by(n) {
            let (a, b) = (y[usize::from(part[1]) % n], y[usize::from(part[2]) % n]);
            let x = match part[0] % 12 {
                0..=3 => a,
                4 => a * b,
                5 => a.sin(),
                6 => a.sqrt(),
                7 => T::constant(1.0) / a,
                8 => a.exp(),
                9 => a * t,
                10 => T::constant(1.0),
                _ => a * a * b,
            };
            sum += x * number(part[3], wild);
        }
        *out = sum;
    }
}

/// Any equations, sensible or not: it ends, and the solution is whole.
pub fn any(bytes: &[u8]) {
    let Some((head, rest)) = bytes.split_at_checked(8) else { return };
    let n = 1 + usize::from(head[0] % 4);
    let wild = head[1] % 4 == 0;
    let Some((start, rest)) = rest.split_at_checked(n) else { return };
    let start: Vec<f64> = start.iter().map(|b| number(*b, wild)).collect();
    let (from, to) = (number(head[2], wild), number(head[3], wild));
    let method = [Method::Choose, Method::Steps, Method::Stiff][usize::from(head[4] % 3)];
    let level = number(head[5], wild);
    let how = || {
        let mut events =
            vec![Event::new(|t, y: &[f64]| y[0] - t), Event::new(|_, y: &[f64]| y[n - 1] - level).falling()];
        if head[6] % 2 == 0 {
            events.push(Event::new(|_, y: &[f64]| y[0] - level).rising().stops());
        }
        let within = [1e-3, 1e-5, 1e-7, 1e-12][usize::from(head[7] % 4)];
        Solving { method, within, least: within * 0.01, most_steps: 200, events, ..Solving::default() }
    };
    let plain = solve(|t, y, out| change(t, y, out, rest, wild), from, to, &start, &how());
    let exact = solve_exact(|t, y, out| change(t, y, out, rest, wild), from, to, &start, &how());
    for s in [plain, exact].into_iter().flatten() {
        let up = to >= from;
        assert!(s.times[0] == from && (s.stopped || s.times[s.times.len() - 1] == to), "{s:?}");
        assert!(s.times.windows(2).all(|w| if up { w[0] <= w[1] } else { w[0] >= w[1] }), "{:?}", s.times);
        assert!(s.values.iter().all(|y| y.is_finite()), "{s:?}");
        let values = s.values.to_vec();
        for (w, t) in values.windows(2 * n).step_by(n).zip(s.times.windows(2)) {
            // just after one step and just before the next it is where they are
            for (near, row) in [(t[0] + (t[1] - t[0]) * 1e-9, &w[..n]), (t[1] - (t[1] - t[0]) * 1e-9, &w[n..])] {
                let there = s.at(near).unwrap();
                let most = there.iter().chain(w).fold(0.0f64, |m, y| m.max(y.abs()));
                // (a step can bend a lot, if the equations are wild)
                let play = 1e-4 * most + 1e-9;
                assert!(
                    wild || there.iter().zip(row).all(|(a, b)| (a - b).abs() <= play),
                    "{there:?} for {row:?} at {near}"
                );
            }
        }
        for h in &s.events {
            assert!(h.values.len() == n && (h.time - from) * (h.time - to) <= 0.0, "{h:?}");
        }
        assert!(s.events.windows(2).all(|w| if up { w[0].time <= w[1].time } else { w[0].time >= w[1].time }));
    }
}

/// Equations with straight lines only, which settle: all methods have the same result.
pub fn straight(bytes: &[u8]) {
    let n = 1 + usize::from(bytes.first().copied().unwrap_or(0) % 5);
    let Some((numbers, rest)) = bytes.get(1..).and_then(|b| b.split_at_checked(n * (n + 2))) else { return };
    let mut a: Vec<f64> = numbers.iter().map(|b| number(*b, false)).collect();
    let (start, push) = (a.split_off(n * (n + 1)), a.split_off(n * n));
    // (each is held back by more than all the others push it)
    for i in 0..n {
        let others: f64 = (0..n).map(|j| a[i * n + j].abs()).sum();
        a[i * n + i] = -others - 0.1;
    }
    let to = 1.0 + f64::from(rest.first().copied().unwrap_or(0)) / 64.0;
    fn f<T: Scalar>(y: &[T], out: &mut [T], a: &[f64], push: &[f64]) {
        for ((out, row), p) in out.iter_mut().zip(a.chunks_exact(y.len())).zip(push) {
            *out = row.iter().zip(y).fold(T::constant(*p), |s, (a, y)| s + *y * *a);
        }
    }
    let how = |method| Solving { method, within: 1e-8, ..Solving::default() };
    let best = Solving { method: Method::Steps, within: 1e-13, least: 1e-15, ..Solving::default() };
    let want = solve(|_, y, out| f(y, out, &a, &push), 0.0, to, &start, &best).unwrap();
    for method in [Method::Choose, Method::Steps, Method::Stiff] {
        let plain = solve(|_, y, out| f(y, out, &a, &push), 0.0, to, &start, &how(method)).unwrap();
        let exact = solve_exact(|_, y, out| f(y, out, &a, &push), 0.0, to, &start, &how(method)).unwrap();
        for s in [&plain, &exact] {
            for t in [0.1, 0.37, 0.5, 0.93, 1.0] {
                let (x, y) = (s.at(t * to).unwrap(), want.at(t * to).unwrap());
                let most = y.iter().chain(&start).fold(1.0f64, |m, y| m.max(y.abs()));
                assert!(
                    x.iter().zip(&y).all(|(x, y)| (x - y).abs() < 1e-5 * most),
                    "{method:?} at {t}: {x:?}, not {y:?}"
                );
            }
        }
    }
}
