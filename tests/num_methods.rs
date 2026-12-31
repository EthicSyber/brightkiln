//! `num::optimize`, `num::integrate` and `num::interpolate`: problems with known answers (many of them Moré, Garbow and Hillstrom's), SciPy's results, functions made
//! to fail, and any numbers at all (`tests/support/methods_checks.rs`).

use brightkiln::num::integrate::*;
use brightkiln::num::interpolate::*;
use brightkiln::num::optimize::*;
use brightkiln::num::random::Generator;
use brightkiln::num::{math, Array, NumError};
use brightkiln::ErrorKind;
use proptest::prelude::*;
use std::f64::consts::PI;

#[path = "support/methods_checks.rs"]
mod checks;

type F = fn(f64) -> f64;
type Several = fn(&[f64]) -> f64;
type System = fn(&[f64], &mut [f64]);
/// Equations, where to start, the answer, and how near to it.
type Problem = (&'static str, System, &'static [f64], &'static [f64], f64);
/// A function, where to start, and its least value.
type Valley = (&'static str, Several, &'static [f64], f64);

const INF: f64 = f64::INFINITY;

fn near(what: &str, got: f64, want: f64, by: f64) {
    assert!(got == want || (got - want).abs() <= by * want.abs().max(1.0), "{what}: {got:e}, not {want:e}");
}

fn array(v: &[f64]) -> Array<f64> {
    v.to_vec().into()
}

fn sq(x: f64) -> f64 {
    x * x
}

fn kind<T: std::fmt::Debug>(what: &str, r: Result<T, NumError>, want: ErrorKind) {
    match r {
        Err(e) => assert_eq!(e.kind, want, "{what}: {}", e.message),
        Ok(v) => panic!("{what}: {v:?}"),
    }
}

#[test]
fn roots_with_known_answers() -> Result<(), NumError> {
    let known: [(&str, F, f64, f64, f64); 9] = [
        ("cos x = x", |x| math::cos(x) - x, 0.0, 1.0, 0.7390851332151607),
        ("x^3", |x| x * x * x, -1.0, 2.0, 0.0),
        ("exp", |x| math::exp(x) - 1e-300, -1000.0, 1000.0, -690.7755278982137),
        ("tiny", |x| x - 1e-200, 0.0, 1.0, 1e-200),
        ("step", |x| if x < 0.3 { -1.0 } else { 1.0 }, 0.0, 1.0, 0.3),
        ("steep", |x| math::atan(1e6 * (x - 0.123)), -5.0, 7.0, 0.123),
        ("flat", |x| math::pow(x, 20.0) - 1.0, 0.0, 5.0, 1.0),
        ("widest", |x| x - 3.0, -1.7e308, 1.6e308, 3.0),
        ("backwards", |x| x * x - 2.0, 2.0, 0.0, std::f64::consts::SQRT_2),
    ];
    for (name, f, low, high, want) in known {
        let r = root(f, low, high)?;
        near(name, r.x, want, 3e-16);
        assert!(r.calls < 400, "{name} took {}", r.calls);
    }
    near("near", root_near(|x| x * x - 1e10, 1.0)?.x, 1e5, 1e-15);
    near("newton", root_newton(|x| (math::exp(x) - 5.0, math::exp(x)), 0.0)?.x, 1.6094379124341003, 1e-15);
    // Newton's own steps would lead away from here
    near("damped", root_newton(|x| (math::atan(x), 1.0 / (1.0 + x * x)), 10.0)?.x, 0.0, 1e-15);
    Ok(())
}

#[test]
fn polynomials_with_known_roots() -> Result<(), NumError> {
    let from = |roots: &[f64]| {
        let mut c = vec![1.0];
        for r in roots {
            c.push(0.0);
            for i in (1..c.len()).rev() {
                c[i] -= r * c[i - 1];
            }
        }
        c
    };
    let plain: Vec<f64> = (1..=8).map(f64::from).collect();
    for (roots, by) in
        [(&[-2.0, 0.0, 0.0, 0.5, 3.0][..], 1e-14), (&plain, 1e-9), (&[-1e30, 1e-30, 1.0, 1e10, 1e60], 1e-14)]
    {
        let mut want = roots.to_vec();
        want.sort_by(f64::total_cmp);
        let got = polynomial_roots(&array(&from(roots)))?.to_vec();
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            assert!(g.im == 0.0 && (g.re - w).abs() <= by * w.abs(), "{g:?}, not {w:e}, of {roots:?}");
        }
    }
    // the fifth roots of 1
    for z in polynomial_roots(&Array::from(vec![1, 0, 0, 0, 0, -1]))?.iter() {
        near("fifth root", math::hypot(z.re, z.im), 1.0, 1e-15);
        near(
            "its angle",
            (math::atan2(z.im, z.re) * 5.0 / (2.0 * PI)).round() * 2.0 * PI / 5.0,
            math::atan2(z.im, z.re),
            1e-15,
        );
    }
    assert!(polynomial_roots(&array(&[3.0]))?.is_empty());
    kind("all 0", polynomial_roots(&array(&[0.0, 0.0])), ErrorKind::Invalid);
    kind("nothing", polynomial_roots(&array(&[])), ErrorKind::Invalid);
    kind("NaN", polynomial_roots(&array(&[1.0, f64::NAN])), ErrorKind::Invalid);
    kind("too large a root", polynomial_roots(&array(&[1e-300, 1e300])), ErrorKind::Invalid);
    Ok(())
}

#[test]
fn systems_with_known_answers() -> Result<(), NumError> {
    let known: [Problem; 5] = [
        (
            "Rosenbrock",
            |p, o| {
                o[0] = 1.0 - p[0];
                o[1] = 10.0 * (p[1] - p[0] * p[0]);
            },
            &[-1.2, 1.0],
            &[1.0, 1.0],
            1e-15,
        ),
        (
            "badly scaled",
            |p, o| {
                o[0] = 1e4 * p[0] * p[1] - 1.0;
                o[1] = math::exp(-p[0]) + math::exp(-p[1]) - 1.0001;
            },
            &[0.0, 1.0],
            &[1.0981593296997149e-5, 9.106146739867318],
            1e-9,
        ),
        (
            "helix",
            |x, o| {
                o[0] = 10.0 * (x[2] - 10.0 * math::atan2(x[1], x[0]) / (2.0 * PI));
                o[1] = 10.0 * (math::hypot(x[0], x[1]) - 1.0);
                o[2] = x[2];
            },
            &[-1.0, 0.0, 0.0],
            &[1.0, 0.0, 0.0],
            1e-14,
        ),
        // (singular where they are 0, so only half of the digits can be had)
        ("only touches 0", |p, o| o[0] = sq(p[0] - 2.0), &[0.0], &[2.0], 1e-7),
        (
            "Powell's singular one",
            |x, o| {
                o[0] = x[0] + 10.0 * x[1];
                o[1] = 5f64.sqrt() * (x[2] - x[3]);
                o[2] = sq(x[1] - 2.0 * x[2]);
                o[3] = 10f64.sqrt() * sq(x[0] - x[3]);
            },
            &[3.0, -1.0, 0.0, 1.0],
            &[0.0; 4],
            1e-6,
        ),
    ];
    for (name, f, start, want, by) in known {
        let r = root_system(f, start)?;
        r.x.iter().zip(want).for_each(|(g, w)| near(name, *g, *w, by));
    }
    // a boundary value problem with 20 unknowns
    let r = root_system(
        |x, o| {
            let h = 1.0 / 21.0;
            for i in 0..20 {
                let (l, r) = (if i > 0 { x[i - 1] } else { 0.0 }, x.get(i + 1).copied().unwrap_or(0.0));
                o[i] = 2.0 * x[i] - l - r + h * h * (x[i] + (i + 1) as f64 * h + 1.0).powi(3) / 2.0;
            }
        },
        &[0.5; 20],
    )?;
    assert!(r.values.iter().all(|v| v.abs() < 1e-15), "{r:?}");
    Ok(())
}

/// Functions with their least values.
const VALLEYS: [Valley; 9] = [
    ("ball", |p| 1.0 + p.iter().map(|x| sq(x - 1.0)).sum::<f64>(), &[3.0; 8], 1.0),
    ("Rosenbrock", |p| sq(1.0 - p[0]) + 100.0 * sq(p[1] - p[0] * p[0]), &[-1.2, 1.0], 0.0),
    (
        "Powell",
        |x| sq(x[0] + 10.0 * x[1]) + 5.0 * sq(x[2] - x[3]) + sq(sq(x[1] - 2.0 * x[2])) + 10.0 * sq(sq(x[0] - x[3])),
        &[3.0, -1.0, 0.0, 1.0],
        0.0,
    ),
    (
        "Beale",
        |p| {
            let part = |a: f64, k: i32| sq(a - p[0] * (1.0 - p[1].powi(k)));
            part(1.5, 1) + part(2.25, 2) + part(2.625, 3)
        },
        &[1.0, 1.0],
        0.0,
    ),
    (
        "Powell, badly scaled",
        |p| sq(1e4 * p[0] * p[1] - 1.0) + sq(math::exp(-p[0]) + math::exp(-p[1]) - 1.0001),
        &[0.0, 1.0],
        0.0,
    ),
    ("Brown, badly scaled", |p| sq(p[0] - 1e6) + sq(p[1] - 2e-6) + sq(p[0] * p[1] - 2.0), &[1.0, 1.0], 0.0),
    (
        "Wood",
        |x| {
            let (u, v) = (x[1] - 1.0, x[3] - 1.0);
            100.0 * sq(x[1] - x[0] * x[0])
                + sq(1.0 - x[0])
                + 90.0 * sq(x[3] - x[2] * x[2])
                + sq(1.0 - x[2])
                + 10.1 * (u * u + v * v)
                + 19.8 * u * v
        },
        &[-3.0, -1.0, -3.0, -1.0],
        0.0,
    ),
    ("edges", |p| p[0].abs() + 2.0 * (p[1] - 1.0).abs(), &[3.0, -4.0], 0.0),
    ("below 0", |p| math::ln(math::cosh(p[0] - 2.0)) + p[1] * p[1] - 7.0, &[0.0, 5.0], -7.0),
];

#[test]
fn least_values_that_are_known() -> Result<(), NumError> {
    for (name, f, start, want) in VALLEYS {
        for how in [How::Slopes, How::Simplex] {
            let m = minimize(f, start, &Search { how, ..Search::default() })?;
            assert_eq!(f(&m.x), m.value);
            assert!(m.value - want < 1e-11 && m.calls < 4000, "{name} by {how:?}: {m:?}");
        }
    }
    // ten unknowns, with the slope
    let long = |p: &[f64], slope: &mut [f64]| {
        slope.fill(0.0);
        let mut sum = 0.0;
        for i in 0..9 {
            let (u, v) = (1.0 - p[i], p[i + 1] - p[i] * p[i]);
            sum += u * u + 100.0 * v * v;
            slope[i] -= 2.0 * u + 400.0 * v * p[i];
            slope[i + 1] += 200.0 * v;
        }
        sum
    };
    let m = minimize_with_slope(long, &[-1.2, 1.0, -1.2, 1.0, -1.2, 1.0, -1.2, 1.0, -1.2, 1.0], &Search::default())?;
    m.x.iter().for_each(|x| near("ten unknowns", *x, 1.0, 1e-7));
    // one unknown
    near("bottom", minimize_between(|x| sq(x - 2.0) + 1.0, 0.0, 5.0)?.x, 2.0, 1e-7);
    assert_eq!(minimize_between(|x| x, 1.0, 2.0)?.x, 1.0); // at an end
    near("near", minimize_near(math::cos, 1.0)?.x, PI, 1e-7);
    near("edge", minimize_near(|x| (x - 4.0).abs(), 1.0)?.x, 4.0, 1e-7);
    Ok(())
}

#[test]
fn searches_made_to_fail() {
    use ErrorKind::{Invalid, Limit};
    let nan = f64::NAN;
    kind("the same sign", root(|x| x * x + 1.0, -1.0, 1.0), Invalid);
    kind("an end that is infinite", root(|x| x, -INF, 1.0), Invalid);
    kind("NaN inside", root(|x| if x.abs() < 0.9 { nan } else { x }, -1.0, 1.5), Invalid);
    kind("a jump over 0", root(|x| 1.0 / x, -1.0, 2.0), Limit);
    kind("none near", root_near(|x| x * x + 1.0, 3.0), Limit);
    kind("NaN start", root_near(|x| x, nan), Invalid);
    kind("no root", root_newton(|x| (x * x + 1.0, 2.0 * x), 0.5), Limit);
    kind("NaN", root_newton(|_| (nan, 1.0), 0.5), Invalid);
    kind("no system", root_system(|p, o| o[0] = p[0] * p[0] + 1.0, &[3.0]), Limit);
    kind("NaN in one", root_system(|_, o| o[0] = nan, &[3.0]), Invalid);
    kind("down without end", minimize_near(|x| -x, 1.0), Limit);
    kind("turned round", minimize_between(|x| x, 2.0, 1.0), Invalid);
    for how in [How::Slopes, How::Simplex] {
        let search = Search { how, ..Search::default() };
        kind("down without end", minimize(|p| p[0], &[0.0], &search), Limit);
        kind("NaN", minimize(|_| nan, &[0.0], &search), Invalid);
        kind("NaN on the way", minimize(|p| if p[0] > 0.5 { nan } else { -p[0] }, &[0.0], &search), Invalid);
        let few = Search { most_calls: 20, ..search };
        kind("too few calls", minimize(|p| sq(1.0 - p[0]) + 100.0 * sq(p[1] - p[0] * p[0]), &[-1.2, 1.0], &few), Limit);
        kind("a bad tolerance", minimize(|p| p[0], &[0.0], &Search { tolerance: -1.0, ..search }), Invalid);
    }
    // each call a new number: whatever comes of it, it ends
    let mut g = Generator::new(1);
    let _ = root(|_| g.fraction() - 0.5, 0.0, 1.0);
    let _ = root_newton(|_| (g.fraction() - 0.5, g.fraction() - 0.5), 1.0);
    let _ = minimize_near(|_| g.fraction(), 1.0);
    let _ = minimize(|_| g.fraction(), &[1.0, 2.0], &Search::default());
    let _ = root_system(|_, o| o.iter_mut().for_each(|o| *o = g.fraction() - 0.5), &[1.0, 2.0]);
    let _ = quad(|_| g.fraction(), 0.0, 1.0);
}

/// The change of sign is at the root or at one of the two numbers next to it, however small it is, and is found soon. (The search once stopped a number early next to 0, took a thousand calls
/// to come near it, and stood still at jumps between two numbers that were next to each other but one.)
#[test]
fn jumps_of_every_size() -> Result<(), NumError> {
    let sizes = [
        0.0,
        5e-324,
        1e-323,
        1.5e-323,
        1e-310,
        f64::MIN_POSITIVE,
        3e-308,
        1e-200,
        1e-9,
        0.3,
        1.0,
        1.9734886477676372,
        7.0,
        1e45,
    ];
    let places: Vec<f64> = sizes.iter().flat_map(|&x| [-x, x]).collect();
    for &at in &places {
        for (low, high) in [(-1e50, 1e50), (-2.389580020851611e45, 0.0), (-1.0, 4.0), (0.0, 2e45), (-1e-322, 1e-300)] {
            if !(low < at && at <= high) {
                continue;
            }
            for (under, over) in [(-0.5, 0.7), (0.5, -1e-9), (-1e-300, 0.1)] {
                let r = root(|x| if x < at { under } else { over }, low, high)?;
                let near = [at.next_down().next_down(), at.next_down(), at, at.next_up()];
                assert!(near.contains(&r.x) && r.calls < 300, "{at:e} from {low:e} to {high:e}: {r:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn integrals_with_known_answers() -> Result<(), NumError> {
    let root_pi = 1.7724538509055159;
    let known: [(&str, F, f64, f64, f64); 20] = [
        ("x^2", |x| x * x, 0.0, 1.0, 1.0 / 3.0),
        ("sin", math::sin, 0.0, PI, 2.0),
        ("odd", |x| x * x * x, -1.0, 1.0, 0.0),
        ("infinite at one end", |x| 1.0 / x.sqrt(), 0.0, 1.0, 2.0),
        ("infinite at the other", |x| 1.0 / (1.0 - x).sqrt(), 0.0, 1.0, 2.0),
        ("nearly without end", |x| math::pow(x, -0.9), 0.0, 1.0, 10.0),
        ("ln", math::ln, 0.0, 1.0, -1.0),
        ("Runge", |x| 1.0 / (1.0 + 25.0 * x * x), -1.0, 1.0, 0.5493603067780064),
        ("bell", |x| math::exp(-x * x), -INF, INF, root_pi),
        ("narrow bell", |x| math::exp(-x * x * 1e8), -INF, INF, root_pi * 1e-4),
        ("exp", |x| math::exp(-x), 0.0, INF, 1.0),
        ("exp to 0", math::exp, -INF, 0.0, 1.0),
        ("1 / x^2", |x| 1.0 / (x * x), 1.0, INF, 1.0),
        ("Cauchy", |x| 1.0 / (1.0 + x * x), -INF, INF, PI),
        ("gamma of 1/2", |x| math::exp(-x) / x.sqrt(), 0.0, INF, root_pi),
        ("an edge", |x| (x - 0.3).abs(), 0.0, 1.0, 0.29),
        ("a jump", |x| if x < 1.0 / 3.0 { 0.0 } else { 1.0 }, 0.0, 1.0, 2.0 / 3.0),
        ("waves", |x| sq(math::sin(1000.0 * x)), 0.0, 1.0, 0.49976749012389565),
        ("half a circle", |x| (1.0 - x * x).sqrt(), -1.0, 1.0, PI / 2.0),
        ("backwards", |x| x, 1.0, 0.0, -0.5),
    ];
    for (name, f, low, high, want) in known {
        let i = quad(f, low, high)?;
        near(name, i.value, want, 3e-12);
        assert!((i.value - want).abs() <= i.error.max(1e-14) * 10.0, "{name}: {i:?}, not {want:e}");
    }
    for size in [1e-300, 1e300] {
        assert!((quad(|x| x * size, 0.0, 1.0)?.value / size - 0.5).abs() < 1e-15);
    }
    // with the weights in the other order
    near("triangle", quad_2(|x, y| x * y, 0.0, 1.0, |x| (0.0, x))?.value, 0.125, 1e-14);
    let plane = quad_2(|x, y| math::exp(-x * x - y * y), -INF, INF, |_| (-INF, INF))?;
    near("the plane", plane.value, PI, 1e-10);
    let (rough, exact) = (quad_within(math::ln, 0.0, 1.0, 1e-4)?, quad(math::ln, 0.0, 1.0)?);
    assert!(rough.calls < exact.calls && (rough.value + 1.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn integrals_made_to_fail() {
    use ErrorKind::{Invalid, Limit};
    kind(
        "1 / x",
        quad(|x| 1.0 / (x + 1e-300), 0.0, 1.0).map(|i| i.value > 1e9).and(quad(|x| 1.0 / x, 1.0, INF)),
        Limit,
    );
    assert!(quad(|x| 1.0 / x, 0.0, 1.0).is_err());
    kind("waves without end", quad(math::sin, 0.0, INF), Limit);
    kind("the same all the way", quad(|_| 1.0, 0.0, INF), Limit);
    kind("NaN", quad(|x| if x > 0.7 { f64::NAN } else { x }, 0.0, 1.0), Invalid);
    kind("NaN end", quad(|x| x, 0.0, f64::NAN), Invalid);
    kind("too exact", quad_within(|x| x, 0.0, 1.0, 1e-20), Invalid);
    kind("NaN inside of two", quad_2(|x, _| if x > 0.7 { f64::NAN } else { x }, 0.0, 1.0, |_| (0.0, 1.0)), Invalid);
}

const X: [f64; 7] = [0.0, 1.0, 2.5, 3.0, 4.7, 6.0, 6.5];
const Y: [f64; 7] = [0.0, 2.0, -1.0, -1.0, 3.0, 3.5, 0.0];
const AT: [f64; 7] = [-0.5, 0.25, 1.0, 2.7, 5.5, 6.4, 7.0];

#[test]
fn areas_under_measured_values_as_with_scipy() -> Result<(), NumError> {
    let want = [
        (2, 1.0, 1.0),
        (3, 2.916666666666667, 1.75),
        (4, 2.395833333333334, 1.25),
        (5, 3.2186274509803923, 2.95),
        (6, 7.683872549019608, 7.175),
        (7, 9.9063197586727, 8.05),
    ];
    for (n, parabolas, lines) in want {
        let (x, y) = (array(&X[..n]), array(&Y[..n]));
        near("simpson", simpson(&y, &x, 0)?.item().unwrap(), parabolas, 1e-15);
        near("trapezoid", trapezoid(&y, &x, 0)?.item().unwrap(), lines, 1e-15);
    }
    let sums = running_trapezoid(&array(&Y), &array(&X))?.to_vec();
    sums.iter().zip([0.0, 1.0, 1.75, 1.25, 2.95, 7.175, 8.05]).for_each(|(g, w)| near("running", *g, w, 1e-15));
    // along an axis: each column by itself
    let table = Array::from_fn(&[7, 2], |i| Y[i[0]] * (i[1] as f64 + 1.0))?;
    let both = trapezoid(&table, &array(&X), 0)?.to_vec();
    near("columns", both[1], 2.0 * both[0], 1e-15);
    kind("too few places", trapezoid(&array(&Y), &array(&X[..6]), 0), ErrorKind::Invalid);
    kind("no such axis", simpson(&array(&Y), &array(&X), 1), ErrorKind::Invalid);
    kind("places that turn round", simpson(&array(&Y[..3]), &array(&[0.0, 1.0, 0.5]), 0), ErrorKind::Invalid);
    assert_eq!(trapezoid(&array(&[]), &array(&[]), 0)?.item(), Some(0.0));
    Ok(())
}

/// The kind of curve, how many points it goes through, and at each place the curve, its slope, its bend, and its area from 0.3 on.
type Curve = (&'static str, usize, &'static [[f64; 4]]);

const CURVES: [Curve; 13] = [
    (
        "smooth",
        3,
        &[
            [-2.2, 5.2, -3.2, 0.3690666666666667],
            [0.8, 2.8, -3.2, -0.04343333333333334],
            [2.0, 0.3999999999999998, -3.2, 1.1190666666666667],
            [-1.9440000000000008, -5.04, -3.199999999999998, 2.4768],
            [-28.599999999999984, -13.999999999999988, -3.199999999999995, -34.430933333333314],
            [-42.49599999999998, -16.879999999999985, -3.199999999999994, -66.2297333333333],
            [-53.19999999999996, -18.799999999999983, -3.199999999999993, -94.88093333333327],
        ],
    ),
    (
        "natural",
        3,
        &[
            [-1.2999999999999998, 2.1999999999999993, 2.4000000000000017, 0.21311999999999998],
            [0.6875, 2.65, -1.1999999999999995, -0.03766125000000001],
            [2.0, 0.4, -4.799999999999999, 1.0756200000000002],
            [-1.6357333333333335, -3.1359999999999983, 0.6400000000000006, 2.236833333333335],
            [3.799999999999997, 11.199999999999996, 9.599999999999998, -4.099379999999989],
            [18.156800000000004, 21.135999999999996, 12.479999999999999, 5.11050000000003],
            [33.2, 29.199999999999992, 14.399999999999997, 20.27561999999999],
        ],
    ),
    (
        "slopes",
        3,
        &[
            [0.10625000000000007, -2.4125000000000005, 10.75, -0.030653333333333338],
            [0.49765624999999997, 2.359375, 1.975, -0.027870130208333344],
            [2.0, 0.55, -6.8, 0.9935654166666666],
            [-1.3229333333333342, -1.1839999999999975, 4.760000000000001, 1.9866770833333343],
            [38.89999999999999, 38.8, 23.799999999999997, 28.471690416666686],
            [84.28520000000003, 62.974000000000004, 29.919999999999998, 82.27328541666675],
            [127.69999999999999, 82.14999999999999, 34.0, 145.29356541666667],
        ],
    ),
    (
        "monotone",
        3,
        &[
            [-2.0500000000000003, 4.500000000000001, -1.2000000000000006, 0.34336],
            [0.81875, 2.925, -3.0, -0.044530625000000004],
            [2.0, 0.0, -2.133333333333333, 1.1496099999999998],
            [-1.9560888888888894, -5.168000000000001, -3.946666666666668, 2.431561111111111],
            [-35.80000000000001, -20.400000000000006, -6.933333333333337, -40.475390000000004],
            [-57.09760000000003, -27.07200000000001, -7.893333333333338, -81.82895000000005],
            [-74.80000000000003, -32.000000000000014, -8.533333333333339, -121.25039000000004],
        ],
    ),
    (
        "smooth",
        4,
        &[
            [-4.1499999999999995, 11.049999999999999, -11.866666666666664, 0.7078755555555555],
            [1.165625, 3.6125000000000003, -7.966666666666667, -0.06263225694444446],
            [2.0, -0.9000000000000001, -4.066666666666666, 1.3360005555555556],
            [-1.1483999999999999, -0.2993333333333324, 4.773333333333333, 1.9151999999999998],
            [35.749999999999986, 33.44999999999999, 19.333333333333325, 28.30787555555554],
            [74.3168, 52.955999999999996, 24.013333333333325, 76.52128055555556],
            [110.59999999999997, 68.29999999999997, 27.133333333333322, 131.53600055555552],
        ],
    ),
    (
        "natural",
        4,
        &[
            [-1.4014084507042253, 2.267605633802817, 3.2112676056338025, 0.23107605633802816],
            [0.7508802816901409, 2.869718309859155, -1.6056338028169013, -0.041096038732394355],
            [2.0, -0.14084507042253522, -6.422535211267606, 1.1316042253521128],
            [-1.0865352112676057, -0.03605633802816846, 3.245070422535209, 1.8126718309859151],
            [-28.042253521126767, -33.35211267605634, -27.042253521126767, -17.201142253521134],
            [-70.3255211267606, -62.07098591549298, -36.7774647887324, -59.5281169014085],
            [-114.57746478873241, -86.08450704225355, -43.26760563380282, -114.27860704225355],
        ],
    ),
    (
        "slopes",
        4,
        &[
            [0.2548076923076922, -3.10576923076923, 12.73076923076923, -0.05611282051282049],
            [0.5162259615384616, 2.4831730769230766, 2.173076923076923, -0.028956870993589748],
            [2.0, 0.15384615384615388, -8.384615384615385, 1.0238150641025638],
            [-0.9053846153846152, 0.6423076923076918, -1.5384615384615472, 1.6135233974358982],
            [-182.44230769230768, -193.63461538461542, -137.23076923076923, -128.14565608974357],
            [-418.1800000000001, -336.76923076923083, -180.84615384615387, -388.76410801282066],
            [-654.5384615384615, -454.0, -209.92307692307693, -707.0627233974359],
        ],
    ),
    (
        "monotone",
        4,
        &[
            [-2.0500000000000003, 4.500000000000001, -1.2000000000000006, 0.34336],
            [0.81875, 2.925, -3.0, -0.044530625000000004],
            [2.0, 0.0, -8.0, 1.1496099999999998],
            [-1.0, 0.0, 0.0, 1.6996099999999996],
            [-1.0, 0.0, 0.0, -1.1003900000000002],
            [-1.0, 0.0, 0.0, -2.0003900000000003],
            [-1.0, 0.0, 0.0, -2.60039],
        ],
    ),
    (
        "smooth",
        7,
        &[
            [-4.274108441568157, 11.422325324704472, -12.418259740302922, 0.7294391674475755],
            [1.1888953327940297, 3.6642118506533987, -8.270042857166606, -0.06385417924657835],
            [2.0, -0.9827389610454382, -4.121825974030291, 1.3498073898495657],
            [-1.108354342854008, -0.15647072726154299, 3.692210909006276, 1.8789272394776801],
            [4.458503431027219, 0.011721559804929615, -6.48937739321065, 5.906484535525895],
            [0.9474390321099854, -8.806771289055845, -13.107273382035528, 8.93440691123574],
            [-6.960648789642907, -17.994714516042137, -17.51920404125213, 7.406082280785453],
        ],
    ),
    (
        "natural",
        7,
        &[
            [-1.3943846470407042, 2.2629230980271364, 3.1550771763256344, 0.22983237483600738],
            [0.7464904044004402, 2.8545000685881927, -1.5775385881628172, -0.040858136649141175],
            [2.0, -0.10338478421708963, -6.310154352651269, 1.1277266174762715],
            [-1.1177770899629473, -0.1488117995065595, 4.084180833537191, 1.8423901686243764],
            [4.636337146485865, 0.015112755906891095, -7.583695694547801, 5.902543653189044],
            [0.7982884255795801, -7.900977234479511, -2.4572106394895705, 8.939089270637403],
            [-3.5000000000000027, -4.9523244670920334, 12.286053197447831, 8.040116215289654],
        ],
    ),
    (
        "slopes",
        7,
        &[
            [0.17396917456161376, -2.728522814620864, 11.652922327488184, -0.04225889498264812],
            [0.5061211468202018, 2.4158076454680115, 2.0652922327488183, -0.028365514781133368],
            [2.0, 0.36941553450236353, -7.522337861990546, 1.0073545454779569],
            [-1.1175048859503256, -0.1251193028284131, 4.152570110862394, 1.8173316719658057],
            [5.142991267941197, 0.01644367848360595, -10.688948572326776, 5.943360963701272],
            [0.37650243485547485, -5.338792609970838, 27.650243485547726, 9.005075229420514],
            [6.281402178467305, 31.907010892336523, 96.50243485547688, 9.885072508348127],
        ],
    ),
    (
        "monotone",
        7,
        &[
            [-2.0500000000000003, 4.500000000000001, -1.2000000000000006, 0.34336],
            [0.81875, 2.925, -3.0, -0.044530625000000004],
            [2.0, 0.0, -8.0, 1.1496099999999998],
            [-1.0, 0.0, 0.0, 1.6996099999999996],
            [3.4108227960226305, 0.33769293223954144, -0.5612905624594623, 5.525800692010485],
            [0.9432820512820479, -9.616410256410257, -0.2871794871794435, 8.277416874113015],
            [-0.6025641025641022, 11.589743589743591, 70.97435897435898, 7.743447643343783],
        ],
    ),
    (
        "periodic",
        7,
        &[
            [3.5, -6.37525556759011, -16.06921886224293, -0.7384618120381525],
            [-0.38313289743023343, 0.7865854624093964, 15.508652357780369, 0.017859829507064703],
            [2.0, 2.143616030734503, -11.88990417558008, 0.5605741850804878],
            [-1.143662929465037, -0.13587050522987815, 5.133990017318504, 1.750861023316014],
            [4.951543570116199, 0.02394499892229529, -9.527583403806702, 5.877932060940616],
            [0.532855696471135, -6.2892273688376585, 16.49935985600519, 8.929558728582869],
            [0.20302497750080617, 3.5221420296311363, 6.375800179993551, 8.843695093038432],
        ],
    ),
];

#[test]
fn splines_as_with_scipy() -> Result<(), NumError> {
    for (name, n, want) in CURVES {
        let (x, y) = (array(&X[..n]), array(&Y[..n]));
        let s = match name {
            "smooth" => Spline::cubic(&x, &y, Ends::Smooth)?,
            "natural" => Spline::cubic(&x, &y, Ends::Natural)?,
            "slopes" => Spline::cubic(&x, &y, Ends::Slopes(1.5, -2.0))?,
            "monotone" => Spline::monotone(&x, &y)?,
            _ => Spline::cubic(&x, &y, Ends::Periodic)?,
        };
        for (t, want) in AT.into_iter().zip(want) {
            for (got, want) in [s.at(t), s.slope(t), s.bend(t), s.area(0.3, t)].into_iter().zip(want) {
                near(&format!("{name} through {n} at {t}"), got, *want, 1e-13);
            }
        }
        assert_eq!(s.array(&array(&AT))?.to_vec(), AT.map(|t| s.at(t)));
    }
    let lines = interp(&array(&AT), &array(&X), &array(&Y))?.to_vec();
    lines
        .iter()
        .zip([0.0, 0.5, 2.0, -1.0, 3.3076923076923075, 0.7, 0.0])
        .for_each(|(g, w)| near("lines", *g, w, 3e-15));
    // far away, but with every digit
    let far = Spline::monotone(&array(&[0.0, 1e200, 3e200]), &array(&[0.0, 1.0, 4.0]))?;
    assert!((0.4..0.5).contains(&far.at(5e199)), "{}", far.at(5e199));
    Ok(())
}

#[test]
fn points_that_no_curve_goes_through() {
    let two = array(&[0.0, 1.0]);
    for (name, x, y) in [
        ("one point", array(&[0.0]), array(&[1.0])),
        ("too few values", array(&[0.0, 1.0, 2.0]), two.clone()),
        ("a place twice", array(&[1.0, 1.0]), two.clone()),
        ("places that fall", array(&[1.0, 0.0]), two.clone()),
        ("NaN", array(&[0.0, 1.0]), array(&[f64::NAN, 1.0])),
        ("infinity", array(&[0.0, INF]), two.clone()),
        ("too far apart", array(&[-1e308, 1e308]), two.clone()),
    ] {
        kind(name, Spline::cubic(&x, &y, Ends::Smooth), ErrorKind::Invalid);
        kind(name, Spline::monotone(&x, &y), ErrorKind::Invalid);
    }
    kind("a round with an edge", Spline::cubic(&two, &two, Ends::Periodic), ErrorKind::Invalid);
    kind("an infinite slope", Spline::cubic(&two, &two, Ends::Slopes(INF, 0.0)), ErrorKind::Invalid);
    kind("no path", BezierPath::<2>::through(&[[1.0, 1.0]; 5], false), ErrorKind::Invalid);
    kind("no ring", BezierPath::through(&[[0.0], [1.0]], true), ErrorKind::Invalid);
    kind("no curves", BezierPath::<2>::new(vec![]), ErrorKind::Invalid);
    let (a, b) = (Bezier::line([0.0], [1.0]), Bezier::line([1.5], [2.0]));
    kind("a gap", BezierPath::new(vec![a, b]), ErrorKind::Invalid);
    kind("NaN on the path", BezierPath::through(&[[0.0], [f64::NAN], [1.0]], false), ErrorKind::Invalid);
}

#[test]
fn bezier_curves_with_known_answers() -> Result<(), NumError> {
    // a parabola from (0, 0) over (1, 2) to (2, 0): its length is known
    let p = Bezier::quadratic([[0.0, 0.0], [1.0, 2.0], [2.0, 0.0]]);
    near("length", p.length(), 5f64.sqrt() + math::ln(2.0 + 5f64.sqrt()) / 2.0, 1e-13);
    assert_eq!(p.at(0.5), [1.0, 1.0]);
    let (low, high) = p.bounds();
    near("left", low[0] + low[1], 0.0, 1e-15);
    near("top", high[1], 1.0, 1e-15);
    let n = p.nearest([1.0, 5.0]);
    near("nearest", n.distance, 4.0, 1e-15);
    near("half of the way", p.t_at(p.length() / 2.0), 0.5, 1e-14);
    // a peak: it comes to a stop at the middle, and turns
    let peak = Bezier::new([[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]]);
    near("a peak", peak.velocity(0.5)[0] + peak.velocity(0.5)[1], 0.0, 1e-15);
    // there and back on a line: x = 6 t (1 - t)^2 - 3 t^2 (1 - t) + t^3 has its turns where 30 t^2 - 30 t + 6 = 0
    let there = Bezier::new([[0.0], [2.0], [-1.0], [1.0]]);
    let turn = there.at(0.5 - (0.05f64).sqrt())[0];
    near("there and back", there.length(), 1.0 + 2.0 * (2.0 * turn - 1.0), 1e-14);
    // a quarter of a circle, as drawing programs have it, is off by less than 0.03%
    let k = 0.5522847498307936;
    let quarter = Bezier::new([[1.0, 0.0], [1.0, k], [k, 1.0], [0.0, 1.0]]);
    near("quarter", quarter.length(), PI / 2.0, 3e-4);
    assert!(quarter.flat(1e-6).iter().all(|p| (math::hypot(p[0], p[1]) - 1.0).abs() < 3e-4));
    let (back, part) = (quarter.reversed(), quarter.part(0.75, 0.25));
    for i in 0..=8 {
        let t = f64::from(i) / 8.0;
        for k in 0..2 {
            near("reversed", back.at(t)[k], quarter.at(1.0 - t)[k], 1e-15);
            near("part", part.at(t)[k], quarter.at(0.75 - 0.5 * t)[k], 1e-15);
        }
    }
    // the acceleration is the slope of the velocity
    let (a, b) = (quarter.velocity(0.3 + 1e-6), quarter.velocity(0.3 - 1e-6));
    near("acceleration", quarter.acceleration(0.3)[0], (a[0] - b[0]) / 2e-6, 1e-8);
    // a path: through its points, without a corner, with beads equally far apart
    let points = [[0.0, 0.0], [3.0, 1.0], [3.0, 1.0], [4.0, 4.0], [0.0, 5.0], [-2.0, 1.0]];
    for closed in [false, true] {
        let path = BezierPath::through(&points, closed)?;
        for w in path.curves().windows(2) {
            let (u, v) = (w[0].velocity(1.0), w[1].velocity(0.0));
            near(
                "a corner",
                (u[0] * v[1] - u[1] * v[0]) / (math::hypot(u[0], u[1]) * math::hypot(v[0], v[1])),
                0.0,
                1e-14,
            );
        }
        let beads = path.even(200)?;
        let mut last = path.t_at(0.0);
        for b in &beads[1..] {
            let n = path.nearest(*b);
            assert!(n.distance < 1e-13 && n.t > last, "{n:?} after {last}");
            last = n.t;
        }
        assert_eq!(beads[199] == path.at(1.0), !closed);
        near("the sum", path.curves().iter().map(|c| c.length()).sum(), path.length(), 1e-14);
    }
    Ok(())
}

/// Everything here is made of additions, multiplications, divisions, square roots and `num::math`, so it has to be the same on every computer.
#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    let mut sums = [0u64; 3];
    let mix = |sum: &mut u64, values: &[f64]| {
        for v in values {
            *sum = (*sum ^ v.to_bits()).wrapping_mul(0x5851_F42D_4C95_7F2D).rotate_left(23);
        }
    };
    let [searches, areas, curves] = &mut sums;
    let mut g = Generator::new(7);
    for _ in 0..20 {
        let (a, b) = (g.fraction() + 0.5, g.fraction());
        let r = root(|x| math::cos(a * x) - b * x, 0.0, PI / a)?;
        mix(searches, &[r.x, r.value, root_near(|x| math::exp(a * x) - b - 1.0, -1.0)?.x]);
        let c = array(&std::array::from_fn::<f64, 7, _>(|_| g.fraction() - 0.5));
        polynomial_roots(&c)?.iter().for_each(|z| mix(searches, &[z.re, z.im]));
        mix(
            areas,
            &[
                quad(|x| math::exp(-a * x * x) * math::sin(b + x), -1.0, INF)?.value,
                quad(|x| math::pow(x, -b), 0.0, a)?.value,
            ],
        );
        let p: [[f64; 2]; 6] = std::array::from_fn(|_| [g.fraction(), g.fraction()]);
        let path = BezierPath::through(&p, true)?;
        let (near, bounds) = (path.nearest([0.5, 0.5]), path.bounds());
        mix(curves, &[path.length(), near.t, near.distance, bounds.0[0], bounds.1[1]]);
        path.even(10)?.iter().for_each(|p| mix(curves, p));
        let y = Array::from_fn(&[7], |_| g.fraction())?;
        for s in [Spline::cubic(&array(&X), &y, Ends::Smooth)?, Spline::monotone(&array(&X), &y)?] {
            AT.iter().for_each(|&t| mix(curves, &[s.at(t), s.slope(t), s.area(0.0, t)]));
        }
    }
    for (_, f, start, _) in VALLEYS {
        for how in [How::Slopes, How::Simplex] {
            mix(searches, &minimize(f, start, &Search { how, ..Search::default() })?.x);
        }
    }
    // searches, areas, curves
    let want = [0x93BF_7FA2_BE4C_3DC3, 0x0C32_0D8D_A265_AA92, 0xDD6B_8FA1_6AF6_87E7];
    assert_eq!(sums, want, "{}", sums.map(|s| format!("{s:#018X}")).join(", "));
    Ok(())
}

/// Bytes that `any_numbers` failed with.
#[test]
fn numbers_that_failed_once() {
    // a jump at -1.5e-323, which the search took for one between two numbers next to each other
    checks::run(&[
        7, 17, 1, 0, 176, 66, 8, 42, 247, 0, 118, 128, 68, 45, 151, 19, 78, 88, 0, 0, 32, 0, 0, 22, 128, 54, 20, 15,
        73, 23, 0, 0, 8, 67, 98, 54,
    ]);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4000, ..ProptestConfig::default() })]

    #[test]
    fn any_numbers(bytes in prop::collection::vec(any::<u8>(), 1..150)) {
        checks::run(&bytes);
    }
}
