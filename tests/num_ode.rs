//! `num::ode`: the usual test problems for stiff equations with their published results, 30-digit results (mpmath's), known answers, events, motion that keeps its energy, random equations, and the same
//! bits on every system.

use brightkiln::num::autodiff::Scalar;
use brightkiln::num::ode::*;
use brightkiln::num::{math, NumError};
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/ode_checks.rs"]
mod checks;

/// Van der Pol's equation, with a stiffness of a million.
fn vdp<T: Scalar>(_: f64, y: &[T], c: &mut [T]) {
    c[0] = y[1];
    c[1] = ((-y[0] * y[0] + 1.0) * y[1] - y[0]) * 1e6;
}
/// Robertson's reaction.
fn robertson<T: Scalar>(_: f64, y: &[T], c: &mut [T]) {
    let (slow, back, fast) = (y[0] * 0.04, y[1] * y[2] * 1e4, y[1] * y[1] * 3e7);
    (c[0], c[1], c[2]) = (back - slow, slow - back - fast, fast);
}
/// How light makes plants grow (Schäfer's reaction).
fn hires<T: Scalar>(_: f64, y: &[T], c: &mut [T]) {
    c[0] = y[0] * -1.71 + y[1] * 0.43 + y[2] * 8.32 + 0.0007;
    c[1] = y[0] * 1.71 - y[1] * 8.75;
    c[2] = y[2] * -10.03 + y[3] * 0.43 + y[4] * 0.035;
    c[3] = y[1] * 8.32 + y[2] * 1.71 - y[3] * 1.12;
    c[4] = y[4] * -1.745 + y[5] * 0.43 + y[6] * 0.43;
    c[5] = y[5] * y[7] * -280.0 + y[3] * 0.69 + y[4] * 1.71 - y[5] * 0.43 + y[6] * 0.69;
    c[6] = y[5] * y[7] * 280.0 - y[6] * 1.81;
    c[7] = -c[6];
}
/// The Oregonator, a reaction that swings.
fn orego<T: Scalar>(_: f64, y: &[T], c: &mut [T]) {
    c[0] = (y[1] + y[0] * (-y[0] * 8.375e-6 - y[1] + 1.0)) * 77.27;
    c[1] = (y[2] - (y[0] + 1.0) * y[1]) / 77.27;
    c[2] = (y[0] - y[2]) * 0.161;
}
/// A spacecraft between the earth and the moon.
fn arenstorf(_: f64, y: &[f64], c: &mut [f64]) {
    let (m, k) = (0.012277471, 1.0 - 0.012277471);
    let a = (y[0] + m) * (y[0] + m) + y[1] * y[1];
    let b = (y[0] - k) * (y[0] - k) + y[1] * y[1];
    let (a, b) = (a * a.sqrt(), b * b.sqrt());
    (c[0], c[1]) = (y[2], y[3]);
    c[2] = y[0] + 2.0 * y[3] - k * (y[0] + m) / a - m * (y[0] - k) / b;
    c[3] = y[1] - 2.0 * y[2] - k * y[1] / a - m * y[1] / b;
}

fn off(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| ((a - b) / b).abs()).fold(0.0, f64::max)
}

type Equations = fn(f64, &[f64], &mut [f64]);
/// A name, the equations, where they end, the start and the published end.
type Known = (&'static str, Equations, f64, &'static [f64], &'static [f64]);

/// From the test set for initial value problems of Bari and Amsterdam.
#[test]
fn stiff_problems() -> Result<(), NumError> {
    #[rustfmt::skip]
    let known: [Known; 4] = [
        ("robertson", robertson, 1e11, &[1.0, 0.0, 0.0], &[0.2083340149701255e-7, 0.8333360770334713e-13, 0.999999979166505]),
        ("van der pol", vdp, 2.0, &[2.0, 0.0], &[1.706167732170483, -0.8928097010247975]),
        ("hires", hires, 321.8122, &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0057], &[0.7371312573325668e-3, 0.1442485726316185e-3, 0.5888729740967575e-4, 0.1175651343283149e-2, 0.2386356198831331e-2, 0.6238968252742796e-2, 0.2849998395185769e-2, 0.2850001604814231e-2]),
        ("oregonator", orego, 360.0, &[1.0, 2.0, 3.0], &[1.000814870318523, 1228.178521549917, 132.0554942846706]),
    ];
    for (name, f, to, start, want) in known {
        for (method, within, steps) in
            [(Method::Choose, 1e-6, 1200), (Method::Stiff, 1e-6, 1200), (Method::Choose, 1e-9, 7000)]
        {
            let how = || Solving { method, within, least: within * 1e-8, ..Solving::default() };
            let s = solve(f, 0.0, to, start, &how())?;
            let what = format!("{name} {method:?} within {within}: {:?} in {} steps", s.end(), s.times.len());
            assert!(off(&s.end(), want) < 10.0 * within && s.times.len() < steps && s.stiff, "{what}");
            let exact = match name {
                "robertson" => solve_exact(robertson, 0.0, to, start, &how()),
                "hires" => solve_exact(hires, 0.0, to, start, &how()),
                "oregonator" => solve_exact(orego, 0.0, to, start, &how()),
                _ => solve_exact(vdp, 0.0, to, start, &how()),
            }?;
            assert!(off(&exact.end(), want) < 10.0 * within, "{what}, exact {:?}", exact.end());
        }
    }
    // without a method for it, that is the reason it gives
    let steps = Solving { method: Method::Steps, most_steps: 1000, ..Solving::default() };
    let e = solve(robertson, 0.0, 1e11, &[1.0, 0.0, 0.0], &steps).unwrap_err();
    assert!(e.kind == ErrorKind::Limit && e.to_string().contains("Method::Stiff"), "{e}");
    Ok(())
}

#[test]
fn as_exact_as_asked() -> Result<(), NumError> {
    // Lorenz's equations, in which small mistakes grow: 30 digits by mpmath
    let lorenz = |_: f64, y: &[f64], c: &mut [f64]| {
        c[0] = 10.0 * (y[1] - y[0]);
        c[1] = y[0] * (28.0 - y[2]) - y[1];
        c[2] = y[0] * y[1] - 8.0 / 3.0 * y[2];
    };
    let want = [
        (1.0, [-9.378_570_010_925_062, -8.357_033_788_426_645, 29.362_325_337_363_428]),
        (3.3, [-9.012_937_342_561_37, -10.626_597_083_994_4, 25.439_082_080_459_17]),
        (5.0, [-6.512_113_699_419_599, -6.974_042_788_417_076, 23.924_129_572_103_37]),
    ];
    for (method, within, far) in
        [(Method::Choose, 1e-7, 1e-4), (Method::Choose, 1e-12, 1e-9), (Method::Stiff, 1e-9, 1e-6)]
    {
        let how = Solving { method, within, least: within, ..Solving::default() };
        let s = solve(lorenz, 0.0, 5.0, &[1.0; 3], &how)?;
        for (t, want) in want {
            assert!(off(&s.at(t)?, &want) < far, "{method:?} {within} at {t}: {:?}", s.at(t));
        }
        assert!(!s.stiff || method == Method::Stiff);
    }
    // a path around the earth and the moon that ends where it began
    let start = [0.994, 0.0, 0.0, -2.001_585_106_379_082_5];
    let s = solve(
        arenstorf,
        0.0,
        17.065_216_560_157_964,
        &start,
        &Solving { within: 1e-12, least: 1e-13, ..Solving::default() },
    )?;
    assert!(s.end().iter().zip(start).all(|(a, b)| (a - b).abs() < 1e-5) && s.times.len() < 600, "{:?}", s.end());
    // the values between steps are as good as those at them, also backward in time
    for method in [Method::Steps, Method::Stiff] {
        for (from, to) in [(0.0, 12.0), (12.0, 0.0)] {
            let how = Solving { method, ..Solving::default() };
            let start = [math::sin(from), math::cos(from)];
            let s = solve(|_, y, c| (c[0], c[1]) = (y[1], -y[0]), from, to, &start, &how)?;
            let times: Vec<f64> = (0..=1000).map(|i| f64::from(i) * 0.012).collect();
            let all = s.at_all(&times)?.to_vec();
            for (t, y) in times.iter().zip(all.chunks(2)) {
                assert!((y[0] - math::sin(*t)).abs() < 2e-7, "{method:?} {t}: {y:?}");
            }
            assert!(s.at(12.1).is_err() && s.at(-0.1).is_err() && s.at(f64::NAN).is_err());
            assert_eq!(s.at(from)?, start);
            assert_eq!(s.at(to)?, s.end());
        }
    }
    Ok(())
}

#[test]
fn what_happens_on_the_way() -> Result<(), NumError> {
    let swing = |_: f64, y: &[f64], c: &mut [f64]| (c[0], c[1]) = (y[1], -y[0]);
    let all = || vec![Event::new(|_, y| y[0]), Event::new(|_, y| y[0]).rising(), Event::new(|_, y| y[0]).falling()];
    for method in [Method::Steps, Method::Stiff] {
        for way in [1.0, -1.0] {
            let how = Solving { method, within: 1e-10, least: 1e-10, events: all(), ..Solving::default() };
            let s = solve(swing, 0.0, 20.0 * way, &[0.0, 1.0], &how)?;
            let of =
                |i: usize| -> Vec<f64> { s.events.iter().filter(|e| e.event == i).map(|e| e.time * way).collect() };
            // the start, where it is 0, is no event
            let times = of(0);
            assert_eq!(times.len(), 6);
            assert!(
                times.iter().zip(1..).all(|(t, k)| (t - std::f64::consts::PI * f64::from(k)).abs() < 1e-7),
                "{times:?}"
            );
            // (backward, the sine goes below 0 first)
            let (up, down) = if way > 0.0 { (of(1), of(2)) } else { (of(2), of(1)) };
            assert!(down == [times[0], times[2], times[4]] && up == [times[1], times[3], times[5]]);
        }
    }
    // a ball that bounces: every time up to 0.8 of the speed before
    let fall = |_: f64, y: &[f64], c: &mut [f64]| (c[0], c[1]) = (y[1], -10.0);
    let (mut t, mut y) = (0.0, vec![0.0, 10.0]);
    for bounce in 0..12 {
        let how = Solving { events: vec![Event::new(|_, y| y[0]).falling().stops()], ..Solving::default() };
        let s = solve(fall, t, 100.0, &y, &how)?;
        assert!(s.stopped && s.events.len() == 1);
        let speed = 10.0 * 0.8f64.powi(bounce);
        assert!((s.end()[1] + speed).abs() < 1e-7, "{bounce}: {:?}", s.end());
        assert_eq!((s.end(), s.times[s.times.len() - 1]), (s.events[0].values.clone(), s.events[0].time));
        (t, y) = (s.events[0].time, vec![0.0, -0.8 * s.end()[1]]);
    }
    // 2 (1 + 0.8 + 0.8² ...) seconds
    assert!((t - 10.0 * (1.0 - 0.8f64.powi(12))).abs() < 1e-6);
    // two dips between far steps are both there
    let dips = Event::new(|t, _| (t - 1.0) * (t - 1.2) * (t - 1.9));
    let s = solve(|_, _, c| c[0] = 0.0, 0.0, 2.0, &[1.0], &Solving { events: vec![dips], ..Solving::default() })?;
    let times: Vec<f64> = s.events.iter().map(|e| e.time).collect();
    assert!(off(&times, &[1.0, 1.2, 1.9]) < 1e-12, "{times:?}");
    Ok(())
}

#[test]
fn what_has_no_solution() {
    let grow = |_: f64, y: &[f64], c: &mut [f64]| c[0] = y[0] * y[0];
    for method in [Method::Choose, Method::Steps, Method::Stiff] {
        let e = solve(grow, 0.0, 2.0, &[1.0], &Solving { method, ..Solving::default() }).unwrap_err();
        let at: f64 = e.to_string().split_once("too short at ").unwrap().1.split_once(',').unwrap().0.parse().unwrap();
        assert!(e.kind == ErrorKind::Limit && (at - 1.0).abs() < 1e-6, "{method:?} {e}");
    }
    let how = Solving::default;
    let say =
        |from: f64, to: f64, start: &[f64], how: Solving| solve(grow, from, to, start, &how).unwrap_err().to_string();
    assert!(say(0.0, f64::INFINITY, &[1.0], how()).contains("from 0 to inf"));
    assert!(say(0.0, 1.0, &[], how()).contains("begins with []"));
    assert!(say(0.0, 1.0, &[f64::NAN], how()).contains("begins with [NaN]"));
    assert!(say(0.0, 1.0, &[1e200], how()).contains("change by [inf] at the start"));
    assert!(say(0.0, 1.0, &[1.0], Solving { within: 0.0, ..how() }).contains("within 0"));
    assert!(say(0.0, 1.0, &[1.0], Solving { longest: -1.0, ..how() }).contains("at most -1"));
    assert!(say(0.0, 0.5, &[1.0], Solving { most_steps: 2, ..how() }).contains("2 steps came only to"));
    let nan = Solving { events: vec![Event::new(|t, _| (t - 0.1).sqrt() - 9.0)], ..how() };
    assert!(say(0.0, 0.5, &[1.0], nan).contains("event 0 is NaN at 0"));
    // no time at all is a solution
    let s = solve(grow, 1.0, 1.0, &[3.0], &how()).unwrap();
    assert!(s.end() == [3.0] && s.at(1.0).unwrap() == [3.0] && s.times == [1.0]);
}

/// With no least size at all, values that are 0 at first are as exact as the others.
#[test]
fn from_nothing() -> Result<(), NumError> {
    for method in [Method::Choose, Method::Steps, Method::Stiff] {
        let how = Solving { method, within: 1e-6, least: 0.0, ..Solving::default() };
        let s = solve(|_, y, c| (c[0], c[1]) = (1.0 - y[0], y[0] - y[1]), 0.0, 1.0, &[0.0, 0.0], &how)?;
        let e = math::exp(-1.0);
        assert!(
            off(&s.end(), &[1.0 - e, 1.0 - 2.0 * e]) < 1e-5 && s.times.len() < 2000,
            "{method:?} {} {:?}",
            s.times.len(),
            s.end()
        );
    }
    Ok(())
}

/// A part that a long step could miss.
#[test]
fn longest_step() -> Result<(), NumError> {
    let kick = |t: f64, _: &[f64], c: &mut [f64]| c[0] = if (50.0..50.5).contains(&t) { 2.0 } else { 0.0 };
    let s = solve(kick, 0.0, 100.0, &[0.0], &Solving { longest: 0.25, ..Solving::default() })?;
    assert!((s.end()[0] - 1.0).abs() < 1e-6, "{:?}", s.end());
    assert!(s.times.windows(2).all(|w| w[1] - w[0] < 0.25 + 1e-12));
    Ok(())
}

#[test]
fn motion_keeps_its_energy() -> Result<(), NumError> {
    // a pendulum for one swing (from 30 digits), with steps half as long each time: 64 times less off
    let pendulum = |_: f64, p: &[f64], a: &mut [f64]| a[0] = -math::sin(p[0]);
    let mut before = f64::NAN;
    for steps in [40, 80, 160] {
        let m = motion(pendulum, 0.0, 16.155_539_372_393_375, &[3.0], &[0.0], steps, steps)?;
        // (the place is where it turns, so the speed shows the time)
        let off = m.speeds.to_vec()[1].abs();
        assert!(before.is_nan() || (30.0..130.0).contains(&(before / off)), "{steps}: {off} after {before}");
        before = off;
    }
    assert!(before < 1e-6);
    // a comet: after 2,000 rounds the energy is off by no more than in the first ones
    let pull = |_: f64, p: &[f64], a: &mut [f64]| {
        let far = (p[0] * p[0] + p[1] * p[1]).sqrt();
        (a[0], a[1]) = (-p[0] / (far * far * far), -p[1] / (far * far * far));
    };
    let m = motion(pull, 0.0, 2000.0 * std::f64::consts::TAU, &[0.4, 0.0], &[0.0, 2.0], 400_000, 7)?;
    let (p, v) = (m.places.to_vec(), m.speeds.to_vec());
    let energy = |i: usize| {
        (v[2 * i].powi(2) + v[2 * i + 1].powi(2)) / 2.0 - 1.0 / (p[2 * i].powi(2) + p[2 * i + 1].powi(2)).sqrt() + 0.5
    };
    let worst = |range: std::ops::Range<usize>| range.map(|i| energy(i).abs()).fold(0.0, f64::max);
    let many = m.times.len();
    assert!(many == 400_000_usize.div_ceil(7) + 1 && worst(0..many) < 1e-7, "{}", worst(0..many));
    assert!(
        worst(many * 9 / 10..many) < 1.01 * worst(0..many / 10),
        "{} {}",
        worst(many * 9 / 10..many),
        worst(0..many / 10)
    );
    // the way back leads to where it began
    let back = motion(pull, 50.0, 0.0, &p[2 * 100..202], &v[2 * 100..202], 1000, 1000)?;
    let again = motion(pull, 0.0, 50.0, &back.places.to_vec()[2..], &back.speeds.to_vec()[2..], 1000, 1000)?;
    let far = again.places.to_vec()[2..].iter().zip(&p[200..202]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(far < 1e-11, "{far}");
    // a push that depends on the time: x'' = cos t
    let m = motion(|t, _, a| a[0] = math::cos(t), 1.0, 9.0, &[0.0], &[0.0], 100, 30)?;
    assert_eq!(m.times.len(), 5);
    for (t, x) in m.times.iter().zip(m.places.iter()) {
        let want = math::cos(1.0) - math::cos(*t) - math::sin(1.0) * (t - 1.0);
        assert!((x - want).abs() < 1e-9, "{t}: {x}, not {want}");
    }
    assert!(motion(pendulum, 0.0, 1.0, &[1.0], &[], 10, 1).is_err());
    assert!(motion(pendulum, 0.0, 1.0, &[1.0], &[0.0], 0, 1).is_err());
    assert!(motion(pendulum, 0.0, 1.0, &[1.0], &[0.0], usize::MAX, 1).is_err());
    assert!(motion(|_, p, a| a[0] = p[0] * 1e300, 0.0, 1.0, &[1.0], &[0.0], 10, 1).is_err());
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn any_equations(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
        checks::any(&bytes);
    }

    #[test]
    fn straight_equations(bytes in proptest::collection::vec(any::<u8>(), 37..60)) {
        checks::straight(&bytes);
    }
}

#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |x: f64| h = (h ^ x.to_bits()).wrapping_mul(0x100_0000_01b3);
    let how = || Solving { events: vec![Event::new(|_, y| y[0] - 0.5)], ..Solving::default() };
    for s in [
        solve(hires, 0.0, 321.8122, &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0057], &how())?,
        solve(arenstorf, 0.0, 10.0, &[0.994, 0.0, 0.0, -2.001_585_106_379_082_5], &how())?,
    ] {
        s.times.iter().for_each(|t| put(*t));
        s.values.iter().for_each(&mut put);
        s.events.iter().for_each(|e| put(e.time));
        s.at(7.7)?.into_iter().for_each(&mut put);
    }
    let m = motion(|_, p, a| a[0] = -math::sin(p[0]), 0.0, 16.0, &[3.0], &[0.0], 99, 9)?;
    m.places.iter().chain(m.speeds.iter()).for_each(&mut put);
    assert_eq!(h, 0x335f_0239_ef72_e824, "{h:#x}");
    Ok(())
}
