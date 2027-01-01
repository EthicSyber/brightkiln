//! `num::autodiff`: the slopes of every function beside 50-digit ones (mpmath's), the two ways beside each other, problems with known answers, and the same bits on every system.

use brightkiln::num::autodiff::*;
use brightkiln::num::optimize::{self, minimize_exact, root_system_exact, Search};
use brightkiln::num::{math, NumError};
use brightkiln::ErrorKind;
use proptest::prelude::*;

#[path = "support/autodiff_checks.rs"]
mod checks;

/// A function, a place, and its first two slopes there.
#[rustfmt::skip]
const KNOWN: &[(&str, f64, f64, f64)] = &[
    ("sqrt", 0.001, 15.811388300841896, -7905.694150420948),
    ("sqrt", 0.7, 0.5976143046671969, -0.4268673604765692),
    ("sqrt", 40.0, 0.07905694150420949, -0.0009882117688026185),
    ("cbrt", -8.5, 0.08003245297877153, 0.006277055135589924),
    ("cbrt", 0.001, 33.333333333333336, -22222.222222222223),
    ("cbrt", 40.0, 0.028499599111278282, -0.0004749933185213047),
    ("exp", -2.5, 0.0820849986238988, 0.0820849986238988),
    ("exp", 0.001, 1.0010005001667084, 1.0010005001667084),
    ("exp", 3.25, 25.790339917193062, 25.790339917193062),
    ("exp2", -2.5, 0.1225322679335684, 0.08493289604576873),
    ("exp2", 0.001, 0.6936278001246687, 0.4807861540144114),
    ("exp2", 3.25, 6.594364470927702, 4.570865140608212),
    ("exp10", -2.5, 0.007281413400211801, 0.01676607395125478),
    ("exp10", 0.001, 2.3078930998280196, 5.314120247887817),
    ("exp10", 3.25, 4094.6396607338697, 9428.256243988006),
    ("exp_m1", -2.5, 0.0820849986238988, 0.0820849986238988),
    ("exp_m1", 0.001, 1.0010005001667084, 1.0010005001667084),
    ("exp_m1", 3.25, 25.790339917193062, 25.790339917193062),
    ("ln", 0.001, 1000.0, -1000000.0),
    ("ln", 0.7, 1.4285714285714286, -2.0408163265306123),
    ("ln", 40.0, 0.025, -0.000625),
    ("log2", 0.001, 1442.6950408889634, -1442695.0408889633),
    ("log2", 0.7, 2.060992915555662, -2.944275593650946),
    ("log2", 40.0, 0.03606737602222408, -0.0009016844005556022),
    ("log10", 0.001, 434.29448190325184, -434294.4819032518),
    ("log10", 0.7, 0.620420688433217, -0.88631526919031),
    ("log10", 40.0, 0.010857362047581295, -0.0002714340511895324),
    ("ln_1p", -0.5, 2.0, -4.0),
    ("ln_1p", 0.001, 0.999000999000999, -0.998002996004994),
    ("ln_1p", 40.0, 0.024390243902439025, -0.000594883997620464),
    ("sin", -2.5, -0.8011436155469337, 0.5984721441039565),
    ("sin", 0.001, 0.9999995000000417, -0.0009999998333333417),
    ("sin", 3.25, -0.9941296760805463, 0.10819513453010837),
    ("cos", -2.5, 0.5984721441039565, 0.8011436155469337),
    ("cos", 0.001, -0.0009999998333333417, -0.9999995000000417),
    ("cos", 3.25, 0.10819513453010837, 0.9941296760805463),
    ("tan", -2.5, 1.5580423125717253, 2.32778469506473),
    ("tan", 0.001, 1.0000010000006667, 0.0020000026666689335),
    ("tan", 3.25, 1.0118448451094362, 0.22024629537634305),
    ("sin_pi", -2.5, 0.0, 9.869604401089358),
    ("sin_pi", 0.001, 3.141577150464204, -0.031006225677044193),
    ("sin_pi", 3.25, -2.221441469079183, 6.978864199638879),
    ("cos_pi", -2.5, std::f64::consts::PI, 0.0),
    ("cos_pi", 0.001, -0.009869588166248864, -9.8695556965839),
    ("cos_pi", 3.25, 2.221441469079183, 6.978864199638879),
    ("asin", -0.9, 2.294157338705618, -10.867061078079246),
    ("asin", 0.001, 1.000000500000375, 0.0010000015000018751),
    ("asin", 0.4, 1.0910894511799618, 0.5195664053237914),
    ("acos", -0.9, -2.294157338705618, 10.867061078079246),
    ("acos", 0.001, -1.000000500000375, -0.0010000015000018751),
    ("acos", 0.4, -1.0910894511799618, -0.5195664053237914),
    ("atan", -2.5, 0.13793103448275862, 0.09512485136741974),
    ("atan", 0.001, 0.999999000001, -0.001999996000006),
    ("atan", 3.25, 0.08648648648648649, -0.048619430241051864),
    ("sinh", -2.5, 6.132289479663686, -6.0502044810397875),
    ("sinh", 0.001, 1.0000005000000416, 0.001000000166666675),
    ("sinh", 3.25, 12.914557062512392, 12.87578285468067),
    ("cosh", -2.5, -6.0502044810397875, 6.132289479663686),
    ("cosh", 0.001, 0.001000000166666675, 1.0000005000000416),
    ("cosh", 3.25, 12.87578285468067, 12.914557062512392),
    ("tanh", -8.0, 4.5014059756372915e-07, 9.00280992500878e-07),
    ("tanh", 0.001, 0.9999990000006667, -0.0019999973333356),
    ("tanh", 3.25, 0.0059957148342761986, -0.011955427025649716),
    ("asinh", -2.5, 0.3713906763541037, 0.12806575046693233),
    ("asinh", 0.001, 0.999999500000375, -0.000999998500001875),
    ("asinh", 3.25, 0.2940858488375231, -0.08266196832189839),
    ("acosh", 1.001, 22.355091700496025, -11183.1318301844),
    ("acosh", 2.0, 0.5773502691896257, -0.3849001794597505),
    ("acosh", 40.0, 0.025007816164017767, -0.0006255863955976928),
    ("atanh", -0.9, 5.263157894736843, -49.86149584487537),
    ("atanh", 0.001, 1.000001000001, 0.002000004000006),
    ("atanh", 0.4, 1.1904761904761905, 1.1337868480725624),
    ("erf", -2.5, 0.0021782842303527095, 0.010891421151763548),
    ("erf", 0.001, 1.1283780387169096, -0.0022567560774338193),
    ("erf", 3.25, 2.9189025383581702e-05, -0.00018972866499328105),
    ("erfc", -2.5, -0.0021782842303527095, -0.010891421151763548),
    ("erfc", 0.001, -1.1283780387169096, 0.0022567560774338193),
    ("erfc", 3.25, -2.9189025383581702e-05, 0.00018972866499328105),
];

fn function<T: Scalar>(name: &str, x: T) -> T {
    match name {
        "sqrt" => x.sqrt(),
        "cbrt" => x.cbrt(),
        "exp" => x.exp(),
        "exp2" => x.exp2(),
        "exp10" => x.exp10(),
        "exp_m1" => x.exp_m1(),
        "ln" => x.ln(),
        "log2" => x.log2(),
        "log10" => x.log10(),
        "ln_1p" => x.ln_1p(),
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "sin_pi" => x.sin_pi(),
        "cos_pi" => x.cos_pi(),
        "asin" => x.asin(),
        "acos" => x.acos(),
        "atan" => x.atan(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "asinh" => x.asinh(),
        "acosh" => x.acosh(),
        "atanh" => x.atanh(),
        "erf" => x.erf(),
        "erfc" => x.erfc(),
        _ => panic!("{name}"),
    }
}

fn near(got: f64, want: f64, by: f64) -> bool {
    (got - want).abs() <= by * want.abs() || got == want
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]
    #[test]
    fn any_program(bytes in proptest::collection::vec(any::<u8>(), 0..130)) {
        checks::run(&bytes);
    }

    #[test]
    fn beside_differences(a in 0.2f64..3.0, b in 0.2f64..3.0, c in -2.0f64..2.0) {
        fn f<T: Scalar>(p: &[T]) -> T {
            let t = (p[0] * p[1] + 1.0).ln() * p[2].sin() / (p[0] + 2.0) + p[0].pow(p[1]);
            t + p[2].atan2(p[0]) - p[1].hypot(p[2] * 3.0) + (T::constant(1.0) - p[0]).max(p[2]) * p[1].sqrt()
        }
        let x = [a, b, c];
        prop_assume!((1.0 - a - c).abs() > 1e-3);
        let (y, back) = gradient(|p| f(p), &x).unwrap();
        prop_assert_eq!(y, f(&x));
        let (_, forward) = jacobian(|p, out| out[0] = f(p), &x, 1).unwrap();
        for i in 0..3 {
            let at = |by: f64| {
                let mut p = x;
                p[i] += by;
                f(&p)
            };
            let h = 1e-4;
            // (to the fourth power of the step)
            let guess = (8.0 * (at(h) - at(-h)) - (at(2.0 * h) - at(-2.0 * h))) / (12.0 * h);
            prop_assert!((guess - back[i]).abs() < 1e-8 * (1.0 + back[i].abs()), "{} {}", guess, back[i]);
            prop_assert!((forward.get(&[0, i]).unwrap() - back[i]).abs() < 1e-13 * (1.0 + y.abs() + back[i].abs()));
        }
    }
}

#[test]
fn every_function_beside_fifty_digits() {
    for &(name, x, first, second) in KNOWN {
        let (y, s) = slope(|x| function(name, x), x);
        assert_eq!(y, function(name, x), "{name}");
        // (the sine's slope and the like lose digits where they cross 0; none of the places is next to one)
        assert!(near(s, first, 2e-15), "{name}({x}): {s:e}, not {first:e}");
        let (v, back) = gradient(|p| function(name, p[0]), &[x]).unwrap();
        assert_eq!((v, back[0]), (y, s), "{name}");
        let (_, _, bends) = hessian(|p| function(name, p[0]), &[x]).unwrap();
        let b = bends.get(&[0, 0]).unwrap();
        assert!(near(b, second, 2e-14), "{name}({x}): {b:e}, not {second:e}");
    }
}

#[test]
fn operators_on_every_side() {
    fn f<T: Scalar>(x: T, y: T) -> T {
        let mut t = x + y;
        t += x * 3.0;
        t -= y / 2.0;
        t *= x - 1.0;
        t /= y;
        t += 2.0;
        t -= 1.0;
        t *= 4.0;
        t /= 8.0;
        -t
    }
    // ((4 x + y / 2) (x - 1) / y + 1) / -2
    let (x, y) = (3.0, 5.0);
    let slopes = [-(4.0 * (x - 1.0) + 4.0 * x + 0.5 * y) / y / 2.0, 2.0 * x * (x - 1.0) / y / y];
    let (v, back) = gradient(|p| f(p[0], p[1]), &[x, y]).unwrap();
    assert_eq!(v, f(x, y));
    assert!(near(back[0], slopes[0], 1e-15) && near(back[1], slopes[1], 1e-15), "{back:?} {slopes:?}");
    let g = |x: Dual<1>| 1.0 + 2.0 * x - (3.0 - x) + 6.0 / x;
    assert_eq!(slope(g, 2.0), (1.0 + 4.0 - 1.0 + 3.0, 3.0 - 1.5));
    let (v, s) = gradient(|p| 1.0 + 2.0 * p[0] - (3.0 - p[0]) + 6.0 / p[0], &[2.0]).unwrap();
    assert_eq!((v, s[0]), slope(g, 2.0));
    assert!(Dual::<1>::variable(1.0, 0) < 2.0 && Dual::<1>::variable(1.0, 0) == Dual::from(1.0));
}

#[test]
fn places_where_a_slope_is_infinite_or_missing() -> Result<(), NumError> {
    // what does not depend on the unknown has the slope 0, also beside an infinite one
    assert_eq!(slope(|x| (x * 0.0).sqrt() + x, 4.0), (4.0, 1.0));
    assert_eq!(slope(|x| x.sqrt(), 0.0), (0.0, f64::INFINITY));
    assert_eq!(slope(|x| x * x.sqrt(), 0.0), (0.0, 0.0));
    assert_eq!(gradient(|p| p[0] * p[0].sqrt(), &[0.0])?, (0.0, vec![0.0]));
    assert_eq!(gradient(|p| p[0].hypot(p[1]), &[0.0, 0.0])?, (0.0, vec![0.0, 0.0]));
    let far = gradient(|p| p[0].hypot(p[1]), &[3e200, 4e200])?.1;
    assert!(near(far[0], 0.6, 1e-15) && near(far[1], 0.8, 1e-15), "{far:?}");
    assert_eq!(slope(|x| x.abs(), 0.0), (0.0, 0.0));
    assert_eq!(slope(|x| x.abs(), -3.0), (3.0, -1.0));
    // powers of 0 and of negative numbers
    assert_eq!(slope(|x| x.powi(3), -2.0), (-8.0, 12.0));
    assert_eq!(slope(|x| x.powi(1), 0.0), (0.0, 1.0));
    assert_eq!(slope(|x| x.powi(0), 0.0), (1.0, 0.0));
    assert_eq!(slope(|x| x.pow(Dual::from(2.0)), -3.0), (9.0, -6.0));
    assert_eq!(slope(|x| Dual::from(0.0).pow(x), 2.0), (0.0, 0.0));
    let (_, _, bends) = hessian(|p| p[0].powi(2), &[0.0])?;
    assert_eq!(bends.to_vec(), [2.0]);
    // a place very far away, and very near
    for k in [1e-160, 1e160] {
        let (_, s) = gradient(|p| p[0].atan2(p[1]), &[3.0 * k, 4.0 * k])?;
        assert!(near(s[0] * k, 0.16, 1e-14) && near(s[1] * k, -0.12, 1e-14), "{s:?}");
    }
    // NaN goes through, and a comparison with it is false
    assert!(slope(|x| x.ln(), -1.0).0.is_nan());
    assert_eq!(slope(|x| x.max(Dual::from(f64::NAN)), 2.0), (2.0, 1.0));
    assert_eq!(slope(|x| Dual::from(f64::NAN).min(x), 2.0), (2.0, 1.0));
    Ok(())
}

#[test]
fn many_unknowns_and_several_results() -> Result<(), NumError> {
    // more unknowns than one round has room for
    for n in [0, 1, 7, 8, 9, 20] {
        let x: Vec<f64> = (0..n).map(|i| i as f64 * 0.5 - 2.0).collect();
        let (y, s) = jacobian(
            |p, out| {
                for (k, out) in out.iter_mut().enumerate() {
                    *out = p.iter().enumerate().map(|(i, &p)| p * p * (i * k) as f64).sum();
                }
            },
            &x,
            3,
        )?;
        assert_eq!((y.len(), s.shape()), (3, &[3, n][..]));
        for (k, y) in y.iter().enumerate() {
            assert_eq!(*y, x.iter().enumerate().map(|(i, x)| x * x * (i * k) as f64).sum::<f64>());
            (0..n).for_each(|i| assert_eq!(s.get(&[k, i]), Some(2.0 * x[i] * (i * k) as f64)));
        }
        let (_, slopes, bends) =
            hessian(|p| p.iter().enumerate().fold(Twice::from(1.0), |s, (i, &p)| s * (p + i as f64 + 3.0)), &x)?;
        let each: Vec<f64> = x.iter().enumerate().map(|(i, x)| x + i as f64 + 3.0).collect();
        let all: f64 = each.iter().product();
        for i in 0..n {
            assert!(near(slopes[i], all / each[i], 1e-14));
            for j in 0..n {
                let want = if i == j { 0.0 } else { all / each[i] / each[j] };
                assert!(near(bends.get(&[i, j]).unwrap(), want, 1e-14), "{i} {j}");
            }
        }
    }
    assert_eq!(jacobian(|_, _| (), &[1.0, 2.0], 0)?.1.shape(), [0, 2]);
    Ok(())
}

#[test]
fn tapes() -> Result<(), NumError> {
    let (mut one, two) = (Tape::new(), Tape::new());
    let (x, y) = (one.variable(2.0), one.variable(3.0));
    let z = x * 2.0 + Var::from(5.0) * Var::from(2.0);
    assert_eq!(one.len(), 4); // (nothing for the product of two plain numbers)
    let s = one.slopes(z)?;
    assert_eq!((s.of(x), s.of(y), s.of(z), s.of(Var::from(1.0))), (2.0, 0.0, 1.0, 0.0));
    assert_eq!(s.of(z + y), 0.0); // made later
    assert_eq!(one.slopes(Var::from(7.0))?.of(x), 0.0);
    let other = two.variable(1.0);
    assert_eq!(two.slopes(x).unwrap_err().kind, ErrorKind::Invalid);
    let _ = other + x;
    assert!(one.slopes(z).unwrap_err().message.contains("two tapes") && two.slopes(other).is_err());
    one.clear();
    assert!(one.is_empty());
    let x = one.variable(1.0);
    assert_eq!(one.slopes(x.known(5.0, 7.0))?.of(x), 7.0);
    assert!(one.gradient(|p| p[0], &[1.0], &mut []).is_err());
    assert_eq!(gradient(|_| Var::from(3.0), &[1.0])?, (3.0, vec![0.0]));
    Ok(())
}

#[test]
fn searches_with_exact_slopes() -> Result<(), NumError> {
    fn valley<T: Scalar>(p: &[T]) -> T {
        p.windows(2).map(|w| (w[1] - w[0] * w[0]).powi(2) * 100.0 + (-w[0] + 1.0).powi(2)).sum()
    }
    let start = [-1.2, 1.0].repeat(5);
    let m = minimize_exact(|p| valley(p), &start, &Search::default())?;
    let guessed = optimize::minimize(valley, &start, &Search::default())?;
    assert!(m.x.iter().all(|x| (x - 1.0).abs() < 1e-9), "{m:?}");
    assert!(m.calls < 200 && guessed.calls > 5 * m.calls, "{} {}", m.calls, guessed.calls);
    // two hundred unknowns
    let m = minimize_exact(|p| valley(p), &[0.5; 200], &Search::default())?;
    assert!(m.x.iter().all(|x| (x - 1.0).abs() < 1e-7) && m.calls < 3000, "{}", m.calls);
    assert_eq!(minimize_exact(|p| p[0].ln(), &[-1.0], &Search::default()).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(minimize_exact(|p| p[0], &[1.0], &Search::default()).unwrap_err().kind, ErrorKind::Limit);

    // Powell's badly scaled pair, which needs all its digits
    fn pair<T: Scalar>(p: &[T], out: &mut [T]) {
        out[0] = p[0] * p[1] * 1e4 - 1.0;
        out[1] = (-p[0]).exp() + (-p[1]).exp() - 1.0001;
    }
    let r = root_system_exact(pair, &[0.0, 1.0])?;
    assert!(near(r.x[0], 1.098_159_329_699_76e-5, 1e-10) && near(r.x[1], 9.106_146_739_867_32, 1e-10), "{r:?}");
    let g = optimize::root_system(pair, &[0.0, 1.0])?;
    assert!(r.calls < g.calls, "{} {}", r.calls, g.calls);
    // ten unknowns take two calls a place
    let chain = |p: &[Dual<8>], out: &mut [Dual<8>]| {
        for i in 0..10 {
            let next = if i < 9 { p[i + 1] } else { Dual::from(1.0) };
            out[i] = p[i] * 3.0 + p[i].sin() - next;
        }
    };
    let r = root_system_exact(chain, &[0.5; 10])?;
    assert!(r.values.iter().all(|y| y.abs() < 1e-15) && r.calls < 30, "{r:?}");
    assert!(root_system_exact(|p, out| out[0] = p[0] * p[0] + 1.0, &[1.0]).is_err());
    assert!(root_system_exact(|p, out| out[0] = p[0].sqrt(), &[0.0]).is_ok());
    assert!(root_system_exact(|_, _| (), &[]).is_err());
    Ok(())
}

#[test]
fn the_same_bits_on_every_system() {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |x: f64| h = (h ^ x.to_bits()).wrapping_mul(0x100_0000_01b3);
    for &(name, x, ..) in KNOWN {
        put(slope(|x| function(name, x), x).1);
        put(hessian(|p| function(name, p[0]), &[x]).unwrap().2.get(&[0, 0]).unwrap());
    }
    let x: Vec<f64> = (1..30).map(|i| math::cbrt(f64::from(i))).collect();
    let (y, s) = gradient(|p| p.windows(3).map(|w| (w[0] * w[1]).sin() / w[2].pow(w[0])).sum(), &x).unwrap();
    put(y);
    s.into_iter().for_each(&mut put);
    assert_eq!(h, 0xc00d_f141_194d_eb45, "{h:#x}");
}

#[test]
#[ignore = "a bench"]
fn speed() {
    fn valley<T: Scalar>(p: &[T]) -> T {
        p.windows(2).map(|w| (w[1] - w[0] * w[0]).powi(2) * 100.0 + (-w[0] + 1.0).powi(2)).sum()
    }
    fn waves<T: Scalar>(p: &[T]) -> T {
        p.windows(2).map(|w| (w[1] * w[0]).sin() * w[0].exp()).sum()
    }
    for n in [5, 100, 10_000] {
        let x = vec![0.7; n];
        let rounds = 2_000_000 / n as u32;
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            (0..rounds).for_each(|_| f());
            t.elapsed() / rounds
        };
        let mut s = vec![0.0; n];
        let mut tape = Tape::new();
        for (name, plain, back) in [
            (
                "powers",
                time(&mut || _ = std::hint::black_box(valley(&x))),
                time(&mut || drop(tape.gradient(|p| valley(p), &x, &mut s))),
            ),
            (
                "waves",
                time(&mut || _ = std::hint::black_box(waves(&x))),
                time(&mut || drop(tape.gradient(|p| waves(p), &x, &mut s))),
            ),
        ] {
            println!("{n} {name}: the function {plain:?}, with all its slopes {back:?}");
        }
    }
    let t = std::time::Instant::now();
    (0..100_000).for_each(|_| drop(std::hint::black_box(jacobian(|p, out| out[0] = valley(p), &[0.7; 8], 1))));
    println!("8 unknowns forward: {:?}", t.elapsed() / 100_000);
}
