//! `num::optimize`'s fitting and its search within limits: NIST's certified problems, SciPy's results, known problems of optimization (Hock and Schittkowski's), limits against each other, random
//! problems, and the same bits on every system.

use brightkiln::num::autodiff::Scalar;
use brightkiln::num::optimize::*;
use brightkiln::num::random::Generator;
use brightkiln::num::{math, NumError};
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/fit_checks.rs"]
mod checks;

/// NIST's models, by their names.
fn model<T: Scalar>(name: &str, [x, x2]: [f64; 2], b: &[T]) -> T {
    let c = T::constant;
    let bell = |h: T, at: T, wide: T| h * (-((-at + x) / wide).powi(2)).exp();
    let wave = |t: T, p: T, q: T| {
        let (s, c) = (c(std::f64::consts::TAU * x) / t).sin_cos();
        p * c + q * s
    };
    match name {
        "Bennett5" => b[0] * (b[1] + x).pow(-c(1.0) / b[2]),
        "BoxBOD" | "Misra1a" => b[0] * (-(-b[1] * x).exp() + 1.0),
        "Chwirut1" | "Chwirut2" => (-b[0] * x).exp() / (b[1] + b[2] * x),
        "DanWood" => b[0] * c(x).pow(b[1]),
        "ENSO" => b[0] + wave(c(12.0), b[1], b[2]) + wave(b[3], b[4], b[5]) + wave(b[6], b[7], b[8]),
        "Eckerle4" => b[0] / b[1] * (((-b[2] + x) / b[1]).powi(2) * -0.5).exp(),
        "Gauss1" | "Gauss2" | "Gauss3" => b[0] * (-b[1] * x).exp() + bell(b[2], b[3], b[4]) + bell(b[5], b[6], b[7]),
        "Hahn1" | "Thurber" => {
            (b[0] + b[1] * x + b[2] * (x * x) + b[3] * (x * x * x))
                / (b[4] * x + b[5] * (x * x) + b[6] * (x * x * x) + 1.0)
        }
        "Kirby2" => (b[0] + b[1] * x + b[2] * (x * x)) / (b[3] * x + b[4] * (x * x) + 1.0),
        "Lanczos1" | "Lanczos2" | "Lanczos3" => {
            b[0] * (-b[1] * x).exp() + b[2] * (-b[3] * x).exp() + b[4] * (-b[5] * x).exp()
        }
        "MGH09" => b[0] * (b[1] * x + x * x) / (b[2] * x + x * x + b[3]),
        "MGH10" => b[0] * (b[1] / (b[2] + x)).exp(),
        "MGH17" => b[0] + b[1] * (-b[3] * x).exp() + b[2] * (-b[4] * x).exp(),
        "Misra1b" => b[0] * (-(b[1] * x / 2.0 + 1.0).powi(-2) + 1.0),
        "Misra1c" => b[0] * (-(b[1] * x * 2.0 + 1.0).powf(-0.5) + 1.0),
        "Misra1d" => b[0] * b[1] * x / (b[1] * x + 1.0),
        "Nelson" => b[0] - b[1] * x * (-b[2] * x2).exp(),
        "Rat42" => b[0] / ((b[1] - b[2] * x).exp() + 1.0),
        "Rat43" => b[0] / ((b[1] - b[2] * x).exp() + 1.0).pow(c(1.0) / b[3]),
        "Roszman1" => b[0] - b[1] * x - (b[2] / (-b[3] + x)).atan() / std::f64::consts::PI,
        _ => unreachable!("{name}"),
    }
}

/// How to get the other numbers of a problem, by what they are.
type Get<'a> = &'a dyn Fn(&str) -> Vec<f64>;

/// Calls `f` with each problem's name, places and values.
fn nist(mut f: impl FnMut(&str, &[[f64; 2]], &[f64], Get)) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/num/nist-nonlinear.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let mut names: Vec<&str> =
        text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(' ').next()).collect();
    names.dedup();
    assert_eq!(names.len(), 27);
    for name in names {
        let get = |what: &str| -> Vec<f64> {
            let line = text.lines().find_map(|l| l.strip_prefix(&format!("{name} {what} ")));
            line.map_or(Vec::new(), |l| l.split(' ').map(|x| x.parse().unwrap()).collect())
        };
        let (mut y, x, x2) = (get("y"), get("x"), get("x2"));
        if name == "Nelson" {
            y.iter_mut().for_each(|y| *y = math::ln(*y));
        }
        let x: Vec<[f64; 2]> = x.iter().enumerate().map(|(i, &x)| [x, x2.get(i).copied().unwrap_or(0.0)]).collect();
        f(name, &x, &y, &get);
    }
}

fn off(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| ((a - b) / b).abs()).fold(0.0, f64::max)
}

#[test]
fn nists_problems() {
    nist(|name, x, y, get| {
        let (want, errors, squares) = (get("certified"), get("errors"), get("squares")[0]);
        for start in ["start-1", "start-2"] {
            for exact in [true, false] {
                let (s, how) = (get(start), Fitting::default());
                let f = if exact {
                    fit_exact(|x, p| model(name, x, p), x, y, &s, &how)
                } else {
                    fit(|x, p| model(name, x, p), x, y, &s, &how)
                };
                if name == "MGH10" && start == "start-1" {
                    // (the one that it does not find: the model is all but 0 from there on, and the parameters show that they are not settled)
                    assert!(f.is_err() || f.is_ok_and(|f| f.errors.contains(&f64::INFINITY)));
                    continue;
                }
                let mut f = f.unwrap_or_else(|e| panic!("{name} {start}: {e}"));
                if name == "MGH17" && f.x[3] > f.x[4] {
                    // (its two halves may change places)
                    for (a, b) in [(1, 2), (3, 4)] {
                        f.x.swap(a, b);
                        f.errors.swap(a, b);
                    }
                }
                // Lanczos1 has no noise but rounding, which is what its errors and sum are of
                let loose = if name == "Lanczos1" { 1e4 } else { 1.0 };
                let what = format!("{name} {start} exact {exact}: {f:?}");
                assert!(off(&f.x, &want) < 1e-7, "{what}");
                assert!(off(&f.errors, &errors) < 5e-7 * loose, "{what}");
                assert!((f.squares / squares - 1.0).abs() < 1e-9 * loose * 1e3f64.min(loose), "{what}");
                assert!((f.deviation / get("deviation")[0] - 1.0).abs() < 1e-9 * loose * 1e3f64.min(loose), "{what}");
            }
        }
    });
}

/// Limits that matter, and Huber's way with outliers, beside SciPy 1.18's `least_squares` (at its tightest, several times over).
#[test]
fn as_scipy() {
    const I: f64 = f64::INFINITY;
    let none: &[f64] = &[];
    type Known<'a> = (&'a str, &'a [f64], &'a [f64], f64, f64, &'a [f64]);
    #[rustfmt::skip]
    let known: &[Known] = &[
        ("Misra1a", &[0.0, 0.0], &[230.0, I], 0.0, 0.2476219699065168, &[230.0, 0.0005752257737328113]),
        ("Rat42", &[-I, 2.7, -I], &[70.0, I, I], 0.0, 11.444507782122688, &[70.0, 2.7, 0.07217191626404981]),
        ("Gauss1", &[0.0, 0.0, 0.0, 0.0, 24.0, 0.0, 0.0, 0.0], &[I, I, I, I, I, 70.0, I, I], 0.0, 1529.9510850680394, &[97.73360412029736, 0.010559217715133117, 99.63220206838957, 67.44821590546543, 24.0, 70.0, 178.9824442405654, 18.89818223682907]),
        ("Chwirut2", &[0.2, 0.0, 0.0], &[1.0, 1.0, 1.0], 0.0, 519.8197131746042, &[0.2, 0.005631292722101081, 0.010943947681396966]),
        ("DanWood", &[-I, 3.9], none, 0.0, 0.00495292183290836, &[0.7551147325634747, 3.9]),
        ("Misra1a", none, none, 0.05, 0.08950759896132436, &[233.97481798926447, 0.0005633521408976729]),
        ("Rat42", none, none, 0.5, 4.825374909928533, &[72.25106299109348, 2.677613028606043, 0.06852203233499249]),
        ("Chwirut2", none, none, 1.0, 166.74349485026673, &[0.14642555910165392, 0.00483876831960205, 0.013206823037837353]),
        ("Gauss1", none, none, 2.0, 1035.3431376124072, &[98.64415185606144, 0.010437920105341761, 100.39597654886542, 67.48663265313269, 23.151467748857176, 71.74426227378078, 178.99978419893876, 18.39646409664711]),
    ];
    nist(|name, x, y, get| {
        for (_, low, high, size, sum, want) in known.iter().filter(|k| k.0 == name) {
            let outliers = if *size > 0.0 { Outliers::Soften(*size) } else { Outliers::Count };
            let how = Fitting { low: low.to_vec(), high: high.to_vec(), outliers, ..Fitting::default() };
            for f in [
                fit_exact(|x, p| model(name, x, p), x, y, &get("start-2"), &how),
                fit(|x, p| model(name, x, p), x, y, &get("start-2"), &how),
            ] {
                let f = f.unwrap();
                assert!(off(&f.x, want) < 1e-6, "{name}: {f:?}");
                let all: f64 = f
                    .residuals
                    .iter()
                    .map(|r| if *size > 0.0 && r.abs() > *size { size * (2.0 * r.abs() - size) } else { r * r })
                    .sum();
                assert!((all / sum - 1.0).abs() < 1e-10, "{name}: {all}");
                for (j, x) in f.x.iter().enumerate() {
                    let held = low.get(j) == Some(x) || high.get(j) == Some(x);
                    assert_eq!(f.errors[j] == 0.0, held, "{name}: {f:?}");
                }
            }
        }
    });
}

/// The errors say how far off the parameters are, over many fits of values with known noise, also when some of the values are wild.
#[test]
fn errors_are_right() -> Result<(), NumError> {
    let (true_x, many) = ([5.0, 0.3, 1.0], 60);
    let times: Vec<f64> = (0..many).map(|i| f64::from(i) * 0.25).collect();
    let mut random = Generator::new(40);
    let start = [3.0, 0.5, 0.0];
    let rounds = 400;
    for (wild, outliers) in [
        (0, Outliers::Count),
        (0, Outliers::Soften(0.0)),
        (0, Outliers::Ignore(0.0)),
        (6, Outliers::Soften(0.0)),
        (6, Outliers::Ignore(0.0)),
    ] {
        let mut off = [0.0; 3];
        for _ in 0..rounds {
            let noise: Vec<f64> = times.iter().map(|_| 0.1 * random.normal()).collect();
            let mut y: Vec<f64> = times.iter().zip(noise).map(|(t, e)| 5.0 * math::exp(-0.3 * t) + 1.0 + e).collect();
            for _ in 0..wild {
                // (to both sides, as ones to one side alone would pull)
                let at = random.below(60) as usize;
                y[at] += if random.fraction() < 0.5 { -4.0 } else { 4.0 };
            }
            let how = Fitting { outliers, ..Fitting::default() };
            let f = fit_exact(|t, p| p[0] * (-p[1] * t).exp() + p[2], &times, &y, &start, &how)?;
            for j in 0..3 {
                off[j] += ((f.x[j] - true_x[j]) / f.errors[j]).powi(2) / f64::from(rounds);
            }
        }
        // (each would be 1)
        for o in off {
            assert!((0.75..1.45).contains(&o), "{wild} wild, {outliers:?}: {off:?}");
        }
    }
    Ok(())
}

#[test]
fn noise_and_weights() -> Result<(), NumError> {
    // a mean of values with unlike noise has a formula
    let (y, noise) = ([1.0, 2.0, 4.0], [0.5, 1.0, 2.0]);
    let w = [4.0, 1.0, 0.25];
    let mean = (4.0 + 2.0 + 1.0) / 5.25;
    let how = Fitting { noise: noise.to_vec(), noise_is_known: true, ..Fitting::default() };
    let f = fit(|_, p| p[0], &[0.0; 3], &y, &[0.0], &how)?;
    assert!((f.x[0] - mean).abs() < 1e-12 && (f.errors[0] - (1.0f64 / 5.25).sqrt()).abs() < 1e-12, "{f:?}");
    let sum: f64 = y.iter().zip(w).map(|(y, w)| w * (y - mean) * (y - mean)).sum();
    assert!((f.squares - sum).abs() < 1e-12 && (f.deviation - (sum / 2.0).sqrt()).abs() < 1e-12);
    let f = fit(|_, p| p[0], &[0.0; 3], &y, &[0.0], &Fitting { noise_is_known: false, ..how })?;
    assert!((f.errors[0] - (sum / 2.0 / 5.25).sqrt()).abs() < 1e-12);
    // two parameters that do the same are not settled, and the sum of them is right
    let f = fit_exact(
        |x, p| (p[0] + p[1]) * x + p[2],
        &[1.0, 2.0, 3.0, 4.0],
        &[3.1, 5.0, 6.9, 9.0],
        &[0.0; 3],
        &Fitting::default(),
    )?;
    assert!(f.errors[0] == f64::INFINITY && f.errors[1] == f64::INFINITY && f.errors[2] < 0.2, "{f:?}");
    assert!((f.x[0] + f.x[1] - 1.96).abs() < 1e-9);
    // as many values as parameters say nothing about the noise
    let f = fit(|x, p| p[0] + p[1] * x, &[1.0, 2.0], &[1.0, 3.0], &[0.0; 2], &Fitting::default())?;
    assert!(off(&f.x, &[-1.0, 2.0]) < 1e-12 && f.deviation.is_nan() && f.errors == [f64::INFINITY; 2], "{f:?}");
    Ok(())
}

#[test]
fn what_cannot_be_fitted() {
    let line = |x: f64, p: &[f64]| p[0] + p[1] * x;
    let (x, y) = ([1.0, 2.0, 3.0], [1.0, 2.0, 2.0]);
    let it = |y: &[f64], start: &[f64], how: Fitting| fit(line, &x, y, start, &how).unwrap_err().to_string();
    let new = Fitting::default;
    assert!(it(&y[..2], &[0.0; 2], new()).contains("3 places with 2 values"));
    assert!(it(&[1.0, f64::NAN, 2.0], &[0.0; 2], new()).contains("value 1 is NaN"));
    assert!(it(&y, &[0.0; 4], new()).contains("3 values cannot settle 4 unknowns"));
    assert!(it(&y, &[0.0, f64::NAN], new()).contains("a search from"));
    assert!(it(&y, &[], new()).contains("a search from"));
    assert!(it(&y, &[0.0; 2], Fitting { low: vec![1.0], ..new() }).contains("1 low limits for 2 unknowns"));
    let against = Fitting { low: vec![0.0, 2.0], high: vec![1.0, 1.0], ..new() };
    assert!(it(&y, &[0.0; 2], against).contains("unknown 1 is to be at least 2 and at most 1"));
    assert!(it(&y, &[0.0; 2], Fitting { noise: vec![1.0, 0.0, 1.0], ..new() }).contains("the noise of value 1 is 0"));
    assert!(it(&y, &[0.0; 2], Fitting { outliers: Outliers::Soften(-1.0), ..new() }).contains("a size of -1"));
    let few = Fitting { most_calls: 3, ..new() };
    let e = fit(|x, p| math::exp(p[0] * x) + p[1], &x, &y, &[3.0, 0.0], &few).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
}

fn least(name: &str, want: f64, f: impl Fn(&[f64]) -> f64, start: &[f64], limits: Limits) {
    let m = minimize_within(f, start, &limits, &Search::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!((m.value - want).abs() <= 1e-7 * want.abs().max(1.0), "{name}: {m:?}, not {want}");
}

/// Hock and Schittkowski's test problems for nonlinear programming, by their numbers, with their least values.
#[test]
#[rustfmt::skip]
fn known_problems() {
    const I: f64 = f64::INFINITY;
    let n = Limits::new;
    let p2 = |x: f64| x * x;
    let (sin, ln, exp) = (math::sin, math::ln, math::exp);
    let ros = |x: &[f64]| 100.0 * p2(x[1] - x[0] * x[0]) + p2(1.0 - x[0]);
    least("hs1", 0.0, ros, &[-2.0, 1.0], n().between(&[-I, -1.5], &[]));
    least("hs3", 0.0, |x| x[1] + 1e-5 * p2(x[1] - x[0]), &[10.0, 1.0], n().between(&[-I, 0.0], &[]));
    least("hs4", 8.0 / 3.0, |x| p2(x[0] + 1.0) * (x[0] + 1.0) / 3.0 + x[1], &[1.125, 0.125], n().between(&[1.0, 0.0], &[]));
    least("hs5", -1.9132229549810367, |x| sin(x[0] + x[1]) + p2(x[0] - x[1]) - 1.5 * x[0] + 2.5 * x[1] + 1.0, &[0.0, 0.0], n().between(&[-1.5, -3.0], &[4.0, 3.0]));
    least("hs6", 0.0, |x| p2(1.0 - x[0]), &[-1.2, 1.0], n().condition(|x| 10.0 * (x[1] - x[0] * x[0]), 0.0, 0.0));
    least("hs7", -(3f64.sqrt()), |x| ln(1.0 + x[0] * x[0]) - x[1], &[2.0, 2.0], n().condition(|x| p2(1.0 + x[0] * x[0]) + x[1] * x[1], 4.0, 4.0));
    least("hs10", -1.0, |x| x[0] - x[1], &[-10.0, 10.0], n().condition(|x| -3.0 * x[0] * x[0] + 2.0 * x[0] * x[1] - x[1] * x[1] + 1.0, 0.0, I));
    least("hs12", -30.0, |x| 0.5 * x[0] * x[0] + x[1] * x[1] - x[0] * x[1] - 7.0 * x[0] - 7.0 * x[1], &[0.0, 0.0], n().condition(|x| 4.0 * x[0] * x[0] + x[1] * x[1], -I, 25.0));
    least("hs15", 306.5, ros, &[-2.0, 1.0], n().between(&[], &[0.5, I]).condition(|x| x[0] * x[1], 1.0, I).condition(|x| x[0] + x[1] * x[1], 0.0, I));
    least("hs23", 2.0, |x| x[0] * x[0] + x[1] * x[1], &[3.0, 1.0], n().between(&[-50.0; 2], &[50.0; 2]).linear(&[1.0, 1.0], 1.0, I).condition(|x| x[0] * x[0] + x[1] * x[1], 1.0, I).condition(|x| 9.0 * x[0] * x[0] + x[1] * x[1], 9.0, I).condition(|x| x[0] * x[0] - x[1], 0.0, I).condition(|x| x[1] * x[1] - x[0], 0.0, I));
    least("hs26", 0.0, |x| p2(x[0] - x[1]) + p2(p2(x[1] - x[2])), &[-2.6, 2.0, 2.0], n().condition(|x| (1.0 + x[1] * x[1]) * x[0] + p2(p2(x[2])), 3.0, 3.0));
    least("hs28", 0.0, |x| p2(x[0] + x[1]) + p2(x[1] + x[2]), &[-4.0, 1.0, 1.0], n().linear(&[1.0, 2.0, 3.0], 1.0, 1.0));
    least("hs29", -22.627416997969522, |x| -x[0] * x[1] * x[2], &[1.0, 1.0, 1.0], n().condition(|x| x[0] * x[0] + 2.0 * x[1] * x[1] + 4.0 * x[2] * x[2], -I, 48.0));
    least("hs35", 1.0 / 9.0, |x| 9.0 - 8.0 * x[0] - 6.0 * x[1] - 4.0 * x[2] + 2.0 * x[0] * x[0] + 2.0 * x[1] * x[1] + x[2] * x[2] + 2.0 * x[0] * x[1] + 2.0 * x[0] * x[2], &[0.5; 3], n().between(&[0.0; 3], &[]).linear(&[1.0, 1.0, 2.0], -I, 3.0));
    least("hs37", -3456.0, |x| -x[0] * x[1] * x[2], &[10.0; 3], n().between(&[0.0; 3], &[42.0; 3]).linear(&[1.0, 2.0, 2.0], 0.0, 72.0));
    least("hs39", -1.0, |x| -x[0], &[2.0; 4], n().condition(|x| x[1] - x[0] * x[0] * x[0] - x[2] * x[2], 0.0, 0.0).condition(|x| x[0] * x[0] - x[1] - x[3] * x[3], 0.0, 0.0));
    least("hs40", -0.25, |x| -x[0] * x[1] * x[2] * x[3], &[0.8; 4], n().condition(|x| x[0] * x[0] * x[0] + x[1] * x[1], 1.0, 1.0).condition(|x| x[0] * x[0] * x[3] - x[2], 0.0, 0.0).condition(|x| x[3] * x[3] - x[1], 0.0, 0.0));
    least("hs43", -44.0, |x| x[0] * x[0] + x[1] * x[1] + 2.0 * x[2] * x[2] + x[3] * x[3] - 5.0 * x[0] - 5.0 * x[1] - 21.0 * x[2] + 7.0 * x[3], &[0.0; 4], n()
        .condition(|x| x[0] * x[0] + x[1] * x[1] + x[2] * x[2] + x[3] * x[3] + x[0] - x[1] + x[2] - x[3], -I, 8.0)
        .condition(|x| x[0] * x[0] + 2.0 * x[1] * x[1] + x[2] * x[2] + 2.0 * x[3] * x[3] - x[0] - x[3], -I, 10.0)
        .condition(|x| 2.0 * x[0] * x[0] + x[1] * x[1] + x[2] * x[2] + 2.0 * x[0] - x[1] - x[3], -I, 5.0));
    least("hs71", 17.014017289, |x| x[0] * x[3] * (x[0] + x[1] + x[2]) + x[2], &[1.0, 5.0, 5.0, 1.0], n().between(&[1.0; 4], &[5.0; 4]).condition(|x| x[0] * x[1] * x[2] * x[3], 25.0, I).condition(|x| x.iter().map(|x| x * x).sum(), 40.0, 40.0));
    least("hs76", -4.681818181818182, |x| x[0] * x[0] + 0.5 * x[1] * x[1] + x[2] * x[2] + 0.5 * x[3] * x[3] - x[0] * x[2] + x[2] * x[3] - x[0] - 3.0 * x[1] + x[2] - x[3], &[0.5; 4], n().between(&[0.0; 4], &[]).linear(&[1.0, 2.0, 1.0, 1.0], -I, 5.0).linear(&[3.0, 1.0, 2.0, -1.0], -I, 4.0).linear(&[0.0, 1.0, 4.0, 0.0], 1.5, I));
    least("hs78", -2.91970041, |x| x[0] * x[1] * x[2] * x[3] * x[4], &[-2.0, 1.5, 2.0, -1.0, -1.0], n().condition(|x| x.iter().map(|x| x * x).sum(), 10.0, 10.0).condition(|x| x[1] * x[2] - 5.0 * x[3] * x[4], 0.0, 0.0).condition(|x| x[0] * x[0] * x[0] + x[1] * x[1] * x[1], -1.0, -1.0));
    least("hs80", 0.0539498478, |x| exp(x[0] * x[1] * x[2] * x[3] * x[4]), &[-2.0, 2.0, 2.0, -1.0, -1.0], n().between(&[-2.3, -2.3, -3.2, -3.2, -3.2], &[2.3, 2.3, 3.2, 3.2, 3.2]).condition(|x| x.iter().map(|x| x * x).sum(), 10.0, 10.0).condition(|x| x[1] * x[2] - 5.0 * x[3] * x[4], 0.0, 0.0).condition(|x| x[0] * x[0] * x[0] + x[1] * x[1] * x[1], -1.0, -1.0));
    least("hs100", 680.6300573, |x| p2(x[0] - 10.0) + 5.0 * p2(x[1] - 12.0) + p2(p2(x[2])) + 3.0 * p2(x[3] - 11.0) + 10.0 * p2(x[4] * p2(x[4])) + 7.0 * x[5] * x[5] + p2(p2(x[6])) - 4.0 * x[5] * x[6] - 10.0 * x[5] - 8.0 * x[6], &[1.0, 2.0, 0.0, 4.0, 0.0, 1.0, 1.0], n()
        .condition(|x| 2.0 * x[0] * x[0] + 3.0 * p2(p2(x[1])) + x[2] + 4.0 * x[3] * x[3] + 5.0 * x[4], -I, 127.0)
        .condition(|x| 7.0 * x[0] + 3.0 * x[1] + 10.0 * x[2] * x[2] + x[3] - x[4], -I, 282.0)
        .condition(|x| 23.0 * x[0] + x[1] * x[1] + 6.0 * x[5] * x[5] - 8.0 * x[6], -I, 196.0)
        .condition(|x| 4.0 * x[0] * x[0] + x[1] * x[1] - 3.0 * x[0] * x[1] + 2.0 * x[2] * x[2] + 5.0 * x[5] - 11.0 * x[6], -I, 0.0));
    least("hs106", 7049.248, |x| x[0] + x[1] + x[2], &[5000.0, 5000.0, 5000.0, 200.0, 350.0, 150.0, 225.0, 425.0], n().between(&[100.0, 1000.0, 1000.0, 10.0, 10.0, 10.0, 10.0, 10.0], &[1e4, 1e4, 1e4, 1e3, 1e3, 1e3, 1e3, 1e3])
        .linear(&[0., 0., 0., 0.0025, 0., 0.0025, 0., 0.], -I, 1.0).linear(&[0., 0., 0., -0.0025, 0.0025, 0., 0.0025, 0.], -I, 1.0).linear(&[0., 0., 0., 0., -0.01, 0., 0., 0.01], -I, 1.0)
        .condition(|x| x[0] * x[5] - 833.33252 * x[3] - 100.0 * x[0] + 83333.333, 0.0, I).condition(|x| x[1] * x[6] - 1250.0 * x[4] - x[1] * x[3] + 1250.0 * x[3], 0.0, I).condition(|x| x[2] * x[7] - 1250000.0 - x[2] * x[4] + 2500.0 * x[4], 0.0, I));
    least("hs113", 24.3062091, |x| x[0] * x[0] + x[1] * x[1] + x[0] * x[1] - 14.0 * x[0] - 16.0 * x[1] + p2(x[2] - 10.0) + 4.0 * p2(x[3] - 5.0) + p2(x[4] - 3.0) + 2.0 * p2(x[5] - 1.0) + 5.0 * x[6] * x[6] + 7.0 * p2(x[7] - 11.0) + 2.0 * p2(x[8] - 10.0) + p2(x[9] - 7.0) + 45.0, &[2.0, 3.0, 5.0, 5.0, 1.0, 2.0, 7.0, 3.0, 6.0, 10.0], n()
        .linear(&[4., 5., 0., 0., 0., 0., -3., 9., 0., 0.], -I, 105.0).linear(&[10., -8., 0., 0., 0., 0., -17., 2., 0., 0.], -I, 0.0).linear(&[-8., 2., 0., 0., 0., 0., 0., 0., 5., -2.], -I, 12.0)
        .condition(|x| 3.0 * p2(x[0] - 2.0) + 4.0 * p2(x[1] - 3.0) + 2.0 * x[2] * x[2] - 7.0 * x[3], -I, 120.0)
        .condition(|x| 5.0 * x[0] * x[0] + 8.0 * x[1] + p2(x[2] - 6.0) - 2.0 * x[3], -I, 40.0)
        .condition(|x| 0.5 * p2(x[0] - 8.0) + 2.0 * p2(x[1] - 4.0) + 3.0 * x[4] * x[4] - x[5], -I, 30.0)
        .condition(|x| x[0] * x[0] + 2.0 * p2(x[1] - 2.0) - 2.0 * x[0] * x[1] + 14.0 * x[4] - 6.0 * x[5], -I, 0.0)
        .condition(|x| -3.0 * x[0] + 6.0 * x[1] + 12.0 * p2(x[8] - 8.0) - 7.0 * x[9], -I, 0.0));
}

#[test]
fn limits_against_each_other() -> Result<(), NumError> {
    let first = |x: &[f64]| x[0];
    let it = |limits: Limits, start: &[f64]| minimize_within(first, start, &limits, &Search::default());
    const I: f64 = f64::INFINITY;
    let say = |limits: Limits| {
        let e = it(limits, &[0.3, 0.2]).unwrap_err();
        (e.kind, e.to_string())
    };
    // three that go together in pairs, but not all at once
    let three = Limits::new()
        .between(&[0.0, 0.0], &[])
        .linear(&[5.0, 5.0], 0.0, 100.0)
        .linear(&[1.0, 1.0], 3.0, I)
        .linear(&[1.0, 2.0], -I, 3.0)
        .linear(&[1.0, -1.0], -I, -4.0);
    let (kind, text) = say(three);
    assert!(kind == ErrorKind::Invalid && !text.contains("linear condition 0"), "{text}");
    assert!(text.contains("no place keeps these limits together"), "{text}");
    assert!(text.contains("linear condition 2") && text.contains("linear condition 3"), "{text}");
    let (kind, text) = say(Limits::new().linear(&[1.0, 1.0], 1.0, 1.0).linear(&[2.0, 2.0], 3.0, 3.0));
    assert!(kind == ErrorKind::Invalid && text.contains("linear condition 0, linear condition 1"), "{text}");
    // the same condition twice is none the worse
    let twice = Limits::new().linear(&[1.0, 1.0], 1.0, 1.0).linear(&[3.0, 3.0], 3.0, 3.0).between(&[0.1, 0.0], &[]);
    assert!(off(&it(twice, &[0.0, 0.0])?.x, &[0.1, 0.9]) < 1e-12);
    let (kind, text) = say(Limits::new().linear(&[0.0, 0.0], 1.0, 2.0));
    assert!(kind == ErrorKind::Invalid && text.contains("linear condition 0 can never hold"), "{text}");
    // a circle of radius 1 and what is beyond 3
    let apart =
        Limits::new().condition(|x| x[0] * x[0] + x[1] * x[1], -I, 1.0).condition_exact(|x| x[0] + x[1] * x[1], 3.0, I);
    let (kind, text) = say(apart);
    assert!(kind == ErrorKind::Limit && text.contains("no place was found where condition"), "{text}");
    let (kind, text) = say(Limits::new().condition(|x| x[0], 2.0, 1.0));
    assert!(kind == ErrorKind::Invalid && text.contains("condition 0 is to be at least 2 and at most 1"), "{text}");
    let (_, text) = say(Limits::new().linear(&[1.0], 2.0, 3.0));
    assert!(text.contains("for 2 unknowns"), "{text}");
    let (kind, text) = say(Limits::new().linear(&[1.0, 1.0], 3.0, I));
    assert!(kind == ErrorKind::Limit && text.contains("without end"), "{text}");
    Ok(())
}

#[test]
fn ways_to_search() -> Result<(), NumError> {
    // edges, for which the simplex is; the lowest place is at a limit
    let limits = Limits::new().between(&[1.0, -5.0], &[9.0, 5.0]);
    let f = |x: &[f64]| x[0].abs() + (x[1] - 2.0).abs();
    let m = minimize_within(f, &[5.0, -3.0], &limits, &Search { how: How::Simplex, ..Search::default() })?;
    assert!(m.x[0] == 1.0 && (m.x[1] - 2.0).abs() < 1e-6, "{m:?}");
    let more = limits.linear(&[1.0, 1.0], 0.0, 1.0);
    let e = minimize_within(f, &[5.0, -3.0], &more, &Search { how: How::Simplex, ..Search::default() }).unwrap_err();
    assert!(e.to_string().contains("not with conditions"));
    // without limits it is a plain search
    let valley = |x: &[f64]| (1.0 - x[0]).powi(2) + 100.0 * (x[1] - x[0] * x[0]).powi(2);
    let m = minimize_within(valley, &[-1.2, 1.0], &Limits::new(), &Search::default())?;
    assert!((m.x[0] - 1.0).abs() < 1e-6 && (m.x[1] - 1.0).abs() < 1e-6, "{m:?}");
    // a logarithm is never asked below 0
    let limits = Limits::new().between(&[1e-12, 1e-12, 1e-12], &[]).linear(&[1.0, 1.0, 1.0], 1.0, 1.0);
    let m = minimize_within_exact(
        |x| x.iter().map(|x| *x * x.ln()).sum(),
        &[0.9, 0.05, 0.05],
        &limits,
        &Search::default(),
    )?;
    assert!(m.x.iter().all(|x| (x - 1.0 / 3.0).abs() < 1e-7), "{m:?}");
    // many unknowns: a chain of 60 links that hangs between two places (each link an angle)
    let (links, half) = (60, 20.0);
    let limits = Limits::new()
        .condition_exact(|a| a.iter().map(|a| a.cos()).sum(), 2.0 * half, 2.0 * half)
        .condition_exact(|a| a.iter().map(|a| a.sin()).sum(), 0.0, 0.0);
    let start: Vec<f64> = (0..links).map(|i| if i < links / 2 { -0.5 } else { 0.5 }).collect();
    let m = minimize_within_exact(
        |a| a.iter().enumerate().map(|(i, a)| a.sin() * (f64::from(links as u32) - i as f64 - 0.5)).sum(),
        &start,
        &limits,
        &Search::default(),
    )?;
    // (the slopes of the links go up evenly, as the weights do)
    let steep: Vec<f64> = m.x.iter().map(|a| math::tan(*a)).collect();
    let step = steep[1] - steep[0];
    assert!(step > 0.0 && steep.windows(2).all(|w| (w[1] - w[0] - step).abs() < 1e-3 * step), "{steep:?}");
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, ..ProptestConfig::default() })]

    #[test]
    fn any_fit(bytes in proptest::collection::vec(any::<u8>(), 0..160)) {
        checks::any_fit(&bytes);
    }

    #[test]
    fn any_bowl(bytes in proptest::collection::vec(any::<u8>(), 0..160)) {
        checks::bowl(&bytes);
    }

    #[test]
    fn any_search(bytes in proptest::collection::vec(any::<u8>(), 0..160)) {
        checks::any_search(&bytes);
    }
}

#[test]
fn the_same_bits_on_every_system() {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |x: f64| h = (h ^ x.to_bits()).wrapping_mul(0x100_0000_01b3);
    nist(|name, x, y, get| {
        for outliers in [Outliers::Count, Outliers::Ignore(0.0)] {
            let how = Fitting { outliers, ..Fitting::default() };
            let Ok(f) = fit_exact(|x, p| model(name, x, p), x, y, &get("start-2"), &how) else { continue };
            f.x.iter().chain(&f.errors).chain(&f.weights).for_each(|x| put(*x));
        }
    });
    let limits = Limits::new()
        .between(&[1.0; 4], &[5.0; 4])
        .linear(&[1.0, 1.0, 1.0, 1.0], 0.0, 11.2)
        .condition(|x| x.iter().product(), 25.0, f64::INFINITY)
        .condition_exact(|x| x.iter().map(|x| *x * *x).sum(), 40.0, 40.0);
    let f = |x: &[f64]| math::exp(x[0] * 0.1) * x[3] * (x[0] + x[1] + x[2]) + x[2];
    let m = minimize_within(f, &[1.0, 5.0, 5.0, 1.0], &limits, &Search::default()).unwrap();
    m.x.iter().for_each(|x| put(*x));
    assert_eq!(h, 0xabb3_02f3_3516_62f5, "{h:#x}");
}
