//! `num::math` and `num::special`: against 50-digit values (`scripts/gen_num_reference.py`), at their special values, on numbers of
//! every kind, and bit for bit against what they gave where they were written, which must hold on every system.

use brightkiln::num::math::*;
use brightkiln::num::special::*;
use std::collections::BTreeMap;
use std::f64::consts::PI;

const INF: f64 = f64::INFINITY;
const NAN: f64 = f64::NAN;

type One = (&'static str, fn(f64) -> f64);
type Two = (&'static str, fn(f64, f64) -> f64);

const ONE: [One; 27] = [
    ("exp", exp),
    ("exp2", exp2),
    ("exp10", exp10),
    ("exp_m1", exp_m1),
    ("ln", ln),
    ("log2", log2),
    ("log10", log10),
    ("ln_1p", ln_1p),
    ("cbrt", cbrt),
    ("sin", sin),
    ("cos", cos),
    ("tan", tan),
    ("sin_pi", sin_pi),
    ("cos_pi", cos_pi),
    ("asin", asin),
    ("acos", acos),
    ("atan", atan),
    ("sinh", sinh),
    ("cosh", cosh),
    ("tanh", tanh),
    ("asinh", asinh),
    ("acosh", acosh),
    ("atanh", atanh),
    ("erf", erf),
    ("erfc", erfc),
    ("gamma", gamma),
    ("ln_gamma", ln_gamma),
];
const TWO: [Two; 7] = [
    ("pow", pow),
    ("hypot", hypot),
    ("atan2", atan2),
    ("beta", beta),
    ("ln_beta", ln_beta),
    ("gamma_p", gamma_p),
    ("gamma_q", gamma_q),
];

/// Numbers from 0 to 1 in a fixed order.
struct Draw(u64);

impl Draw {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 ^ (self.0 >> 29)
    }

    fn part(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / 9_007_199_254_740_992.0
    }

    /// Any `f64` at all: every size, infinities, NaN, subnormal numbers.
    fn any(&mut self) -> f64 {
        const ODD: [f64; 12] =
            [0.0, -0.0, 1.0, -1.0, INF, -INF, NAN, 5e-324, -5e-324, f64::MAX, f64::MIN, f64::MIN_POSITIVE];
        match self.bits() >> 60 {
            0 => ODD[(self.bits() >> 32) as usize % ODD.len()],
            1..=8 => f64::from_bits(self.bits()),
            9 => (self.part() * 400.0 - 200.0).floor(),
            _ => self.part() * 60.0 - 30.0,
        }
    }
}

/// The distance from one `f64` to the next, at `y`.
fn ulp(y: f64) -> f64 {
    let up = f64::from_bits(y.abs().to_bits() + 1);
    up - y.abs()
}

/// Rust's own `sin`, `exp`, `powi` and the like are the system's, with other last digits on each (`powi` only on Windows, where it is `pow`):
/// nothing in `num` may use them. `mul_add` is exact everywhere.
#[test]
fn no_function_of_the_system_is_used() {
    fn look(dir: &std::path::Path, seen: &mut usize) {
        // (names that `num` has too are not looked for as methods: an array's `exp`, a generator's `gamma`. `powi` and `powf` are also
        // the names of `autodiff::Scalar`'s own, which has to be called as `T::powf(x, y)` here, as `T::atan2(y, x)` and `T::sin_cos(x)` have.)
        let methods = [".powi(", ".powf(", ".sin_cos()", ".exp_m1()", ".ln_1p()", ".log10()", ".atan2("];
        let paths = "sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh atanh powi powf exp exp2 exp_m1 ln ln_1p log log2 log10 cbrt hypot";
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                look(&path, seen);
                continue;
            }
            if path.ends_with("tests.rs") || path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            *seen += 1;
            for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap();
                let bad = methods.iter().any(|m| code.contains(m))
                    || paths
                        .split(' ')
                        .any(|f| code.contains(&format!("f64::{f}")) || code.contains(&format!("f32::{f}")));
                assert!(!bad, "{}:{}: {}", path.display(), n + 1, line.trim());
            }
        }
    }
    let mut seen = 0;
    look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/num"), &mut seen);
    assert!(seen > 30, "{seen} files");
}

#[test]
fn within_the_documented_error_of_exact_values() {
    let mut worst: BTreeMap<&str, (f64, String)> = BTreeMap::new();
    let text = include_str!("assets/num/functions.txt");
    for line in text.lines() {
        let w: Vec<&str> = line.split(' ').collect();
        let v: Vec<f64> =
            w[1..w.len() - 1].iter().map(|h| f64::from_bits(u64::from_str_radix(h, 16).unwrap())).collect();
        let off: f64 = w[w.len() - 1].parse().unwrap();
        let (got, want) = match v[..] {
            [a, y] => (ONE.iter().find(|f| f.0 == w[0]).unwrap().1(a), y),
            [a, b, y] => (TWO.iter().find(|f| f.0 == w[0]).unwrap().1(a, b), y),
            [a, b, x, y] => (beta_inc(a, b, x), y),
            _ => panic!("{line}"),
        };
        let err = ((got - want) / ulp(want) - off).abs();
        let e = worst.entry(w[0]).or_default();
        if err.is_nan() || err > e.0 {
            *e = (err, format!("{v:?} gave {got:e}"));
        }
    }
    assert_eq!(worst.len(), 35);
    for (name, (err, at)) in worst {
        // (the exact values are kept to 4 digits of a unit)
        let most = match name {
            "gamma_p" | "gamma_q" => 30.0,
            "beta_inc" => 100.0,
            "erf" | "erfc" | "gamma" | "sin_pi" => 0.8,
            _ => 0.502,
        };
        assert!(
            err <= most, //x
            "{name}: {err} units at {at}"
        );
    }
}

/// The same `f64`, zeros by their sign and any NaN as good as another.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn special_values() {
    let cases: &[(&str, f64, f64)] = &[
        ("exp", 0.0, 1.0),
        ("exp", -INF, 0.0),
        ("exp", INF, INF),
        ("exp", 710.0, INF),
        ("exp", -746.0, 0.0),
        ("exp", -745.1, 5e-324),
        ("exp2", -1074.0, 5e-324),
        ("exp2", 1024.0, INF),
        ("exp10", 22.0, 1e22),
        ("exp10", 308.0, 1e308),
        ("exp10", -323.0, 1e-323),
        ("exp_m1", -0.0, -0.0),
        ("exp_m1", -INF, -1.0),
        ("exp_m1", INF, INF),
        ("ln", 1.0, 0.0),
        ("ln", 0.0, -INF),
        ("ln", -0.0, -INF),
        ("ln", INF, INF),
        ("ln", -1.0, NAN),
        ("ln", -INF, NAN),
        ("log2", 5e-324, -1074.0),
        ("log10", 1e300, 300.0),
        ("ln_1p", -0.0, -0.0),
        ("ln_1p", -1.0, -INF),
        ("ln_1p", -1.5, NAN),
        ("ln_1p", INF, INF),
        ("cbrt", -0.0, -0.0),
        ("cbrt", -INF, -INF),
        ("cbrt", 1e-300, 1e-100),
        ("sin", -0.0, -0.0),
        ("sin", INF, NAN),
        ("cos", -0.0, 1.0),
        ("cos", -INF, NAN),
        ("tan", -0.0, -0.0),
        ("tan", INF, NAN),
        ("sin_pi", -0.0, -0.0),
        ("sin_pi", -2.0, -0.0),
        ("sin_pi", 1e300, 0.0),
        ("sin_pi", 4_503_599_627_370_495.5, -1.0),
        ("sin_pi", -0.5, -1.0),
        ("sin_pi", INF, NAN),
        ("cos_pi", 0.5, 0.0),
        ("cos_pi", 2.5, 0.0),
        ("cos_pi", 3.0, -1.0),
        ("cos_pi", 1e300, 1.0),
        ("asin", -0.0, -0.0),
        ("asin", -1.0, -PI / 2.0),
        ("asin", 1.0000000000000002, NAN),
        ("acos", 1.0, 0.0),
        ("acos", -1.0, PI),
        ("acos", 0.0, PI / 2.0),
        ("acos", -2.0, NAN),
        ("atan", -0.0, -0.0),
        ("atan", -INF, -PI / 2.0),
        ("sinh", -0.0, -0.0),
        ("sinh", -INF, -INF),
        ("sinh", 711.0, INF),
        ("cosh", -INF, INF),
        ("cosh", -711.0, INF),
        ("tanh", -0.0, -0.0),
        ("tanh", -INF, -1.0),
        ("asinh", -0.0, -0.0),
        ("asinh", -INF, -INF),
        ("acosh", 1.0, 0.0),
        ("acosh", 0.5, NAN),
        ("acosh", INF, INF),
        ("atanh", -0.0, -0.0),
        ("atanh", -1.0, -INF),
        ("atanh", 2.0, NAN),
        ("erf", -0.0, -0.0),
        ("erf", -INF, -1.0),
        ("erfc", -INF, 2.0),
        ("erfc", INF, 0.0),
        ("gamma", 0.0, INF),
        ("gamma", -0.0, -INF),
        ("gamma", -3.0, NAN),
        ("gamma", INF, INF),
        ("gamma", -INF, NAN),
        ("gamma", 171.7, INF),
        ("gamma", -200.5, -0.0),
        ("gamma", -201.5, 0.0),
        ("ln_gamma", 1.0, 0.0),
        ("ln_gamma", 2.0, 0.0),
        ("ln_gamma", 0.0, INF),
        ("ln_gamma", -7.0, INF),
        ("ln_gamma", INF, INF),
    ];
    for &(name, x, want) in cases {
        let got = ONE.iter().find(|f| f.0 == name).unwrap().1(x);
        assert!(same(got, want), "{name}({x:e}) gave {got:e}, not {want:e}");
    }
    for (name, f) in ONE {
        assert!(f(NAN).is_nan(), "{name}(NaN)");
    }
    let mut factorial = 1u128;
    for n in 1..=22u32 {
        factorial *= u128::from(n);
        assert_eq!(gamma(f64::from(n) + 1.0), factorial as f64);
    }
    for k in -1074..=1023 {
        let p = exp2(f64::from(k));
        assert_eq!((log2(p), pow(2.0, f64::from(k))), (f64::from(k), p));
    }
    for k in -307i32..=308 {
        assert_eq!(exp10(f64::from(k)), format!("1e{k}").parse::<f64>().unwrap());
        assert_eq!(log10(format!("1e{k}").parse().unwrap()), f64::from(k));
    }
}

#[test]
fn special_values_of_two() {
    let cases: &[(&str, f64, f64, f64)] = &[
        ("pow", NAN, 0.0, 1.0),
        ("pow", 1.0, NAN, 1.0),
        ("pow", NAN, 1.0, NAN),
        ("pow", 0.0, -3.0, INF),
        ("pow", -0.0, -3.0, -INF),
        ("pow", -0.0, 3.0, -0.0),
        ("pow", -0.0, 2.0, 0.0),
        ("pow", -0.0, -2.5, INF),
        ("pow", -1.0, INF, 1.0),
        ("pow", 0.5, INF, 0.0),
        ("pow", 0.5, -INF, INF),
        ("pow", -INF, 3.0, -INF),
        ("pow", -INF, -3.0, -0.0),
        ("pow", INF, -0.5, 0.0),
        ("pow", -8.0, 1.0 / 3.0, NAN),
        ("pow", -1.0, 9_007_199_254_740_991.0, -1.0),
        ("pow", -1.0, 1e300, 1.0),
        ("pow", 10.0, 309.0, INF),
        ("pow", -10.0, 309.0, -INF),
        ("pow", 10.0, -400.0, 0.0),
        ("pow", 5e-324, 1.0, 5e-324),
        ("pow", f64::MAX, 1.0, f64::MAX),
        ("pow", 3.0, 20.0, 3_486_784_401.0),
        ("hypot", INF, NAN, INF),
        ("hypot", NAN, 1.0, NAN),
        ("hypot", -3.0, 4.0, 5.0),
        ("hypot", -0.0, -0.0, 0.0),
        ("hypot", 5e-324, 0.0, 5e-324),
        ("hypot", f64::MAX, f64::MAX, INF),
        ("atan2", 0.0, 0.0, 0.0),
        ("atan2", -0.0, 0.0, -0.0),
        ("atan2", 0.0, -0.0, PI),
        ("atan2", -0.0, -1.0, -PI),
        ("atan2", 1.0, 0.0, PI / 2.0),
        ("atan2", INF, INF, PI / 4.0),
        ("atan2", -INF, -INF, -3.0 * PI / 4.0),
        ("atan2", 1.0, -INF, PI),
        ("atan2", -1.0, INF, -0.0),
        ("atan2", 5e-324, 5e-324, PI / 4.0),
        ("beta", 0.0, 1.0, NAN),
        ("beta", 1.0, INF, 0.0),
        ("ln_beta", 1.0, INF, -INF),
        ("gamma_p", 0.0, 1.0, 1.0),
        ("gamma_p", 1.0, 0.0, 0.0),
        ("gamma_p", 1.0, INF, 1.0),
        ("gamma_p", INF, 1.0, 0.0),
        ("gamma_p", 0.0, 0.0, NAN),
        ("gamma_p", -1.0, 1.0, NAN),
        ("gamma_q", 1.0, 0.0, 1.0),
        ("gamma_q", 1.0, 1000.0, 0.0),
        ("gamma_q", 1.0, -1.0, NAN),
    ];
    for &(name, a, b, want) in cases {
        let got = TWO.iter().find(|f| f.0 == name).unwrap().1(a, b);
        assert!(same(got, want), "{name}({a:e}, {b:e}) gave {got:e}, not {want:e}");
    }
    assert_eq!((beta_inc(2.0, 3.0, 0.0), beta_inc(2.0, 3.0, 1.0)), (0.0, 1.0));
    for (a, b, x) in
        [(0.0, 1.0, 0.5), (1.0, -1.0, 0.5), (1.0, 1.0, 1.5), (1.0, 1.0, -0.1), (NAN, 1.0, 0.5), (1.0, 1.0, NAN)]
    {
        assert!(beta_inc(a, b, x).is_nan(), "{a} {b} {x}");
    }
}

/// Every kind of number, in every place: no panic (overflow checks are on in tests), an answer in range, and one soon enough.
#[test]
fn numbers_of_every_kind() {
    let mut d = Draw(3);
    let part = |v: f64| (0.0..=1.0).contains(&v);
    for _ in 0..40_000 {
        let (a, b, x) = (d.any(), d.any(), d.any());
        for (name, f) in ONE {
            let y = f(a);
            let ok = match name {
                "sin" | "cos" | "sin_pi" | "cos_pi" => !a.is_finite() || y.abs() <= 1.0,
                "tanh" | "erf" => a.is_nan() || y.abs() <= 1.0,
                "exp" | "exp2" | "exp10" => a.is_nan() || y >= 0.0,
                "cosh" => a.is_nan() || y >= 1.0,
                "tan" => !a.is_finite() || y.is_finite(),
                "exp_m1" | "cbrt" | "sinh" | "asinh" | "atan" | "erfc" => a.is_nan() == y.is_nan(),
                "ln" | "log2" | "log10" => (a.is_nan() || a < 0.0) == y.is_nan(),
                _ => true,
            };
            assert!(ok, "{name}({a:e}) gave {y:e}");
        }
        for (name, f) in TWO {
            let y = f(a, b);
            let (p, q) = (a.abs(), b.abs());
            let z = f(p, q);
            let ok = match name {
                "hypot" => a.is_nan() || b.is_nan() || y >= p.max(q),
                "atan2" => a.is_nan() || b.is_nan() || y.abs() <= PI,
                "beta" => p.is_nan() || q.is_nan() || p == 0.0 || q == 0.0 || z >= 0.0,
                "ln_beta" => p.is_nan() || q.is_nan() || p == 0.0 || q == 0.0 || !z.is_nan(),
                "gamma_p" | "gamma_q" => {
                    p.is_nan() || q.is_nan() || (p == 0.0 && q == 0.0) || (p == INF && q == INF) || part(z)
                }
                "pow" => a.is_nan() || b.is_nan() || !z.is_nan(),
                _ => true,
            };
            assert!(ok, "{name}({a:e}, {b:e}) gave {y:e}, and without signs {z:e}");
        }
        let (p, q) = (a.abs(), b.abs());
        let x = if part(x.abs()) { x.abs() } else { d.part() };
        let y = beta_inc(p, q, x);
        assert!(
            p.is_nan() || q.is_nan() || p == 0.0 || q == 0.0 || (p == INF && q == INF) || part(y),
            "beta_inc({p:e}, {q:e}, {x:e}) gave {y:e}"
        );
    }
}

/// `sin_cos` is `sin` and `cos`, and the parts of the incomplete functions add up to 1.
#[test]
fn functions_agree_with_each_other() {
    let mut d = Draw(5);
    for _ in 0..20_000 {
        let x = d.any();
        let (s, c) = sin_cos(x);
        assert!(same(s, sin(x)) && same(c, cos(x)), "{x:e}");
        assert!(same(sin(-x), -sin(x)) && same(cos(-x), cos(x)), "{x:e}");
        let (a, b, x) = (d.part() * 50.0 + 0.01, d.part() * 50.0 + 0.01, d.part());
        assert!((gamma_p(a, x * 80.0) + gamma_q(a, x * 80.0) - 1.0).abs() < 3e-16);
        // (1 - x is not exact for every x: take one that is)
        let x = (x * 1024.0).round() / 1024.0;
        assert!((beta_inc(a, b, x) + beta_inc(b, a, 1.0 - x) - 1.0).abs() < 1e-14, "{a} {b} {x}");
    }
}

/// The incomplete functions where a series would take millions of steps: they answer at once, and rise as they should.
#[test]
fn large_parameters() {
    for k in 0..60 {
        let a = 10f64.powi(k / 4) * (1.0 + f64::from(k % 4) * 0.7);
        let mut last = 0.0;
        for z in -40..=40 {
            let x = a + a.sqrt() * f64::from(z) * 0.1;
            if x > 0.0 {
                let p = gamma_p(a, x);
                assert!(p >= last, "gamma_p({a:e}, {x:e}) gave {p:e} after {last:e}");
                last = p;
            }
        }
        for b in [0.3, 5.0, 1e3, 1e6, 1e9, 1e14] {
            let m = a / (a + b);
            let sd = (m * (b / (a + b)) / (a + b)).sqrt();
            let mut last = 0.0;
            for z in -40..=40 {
                let x = m + sd * f64::from(z) * 0.1;
                if x > 0.0 && x < 1.0 {
                    let p = beta_inc(a, b, x);
                    assert!(p >= last * (1.0 - 1e-13), "beta_inc({a:e}, {b:e}, {x:e}) gave {p:e} after {last:e}");
                    last = p;
                }
            }
        }
    }
}

fn fnv(h: u64, x: f64) -> u64 {
    // (which NaN it is differs between processors)
    let x = if x.is_nan() { NAN.to_bits() & !(1 << 63) } else { x.to_bits() };
    x.to_le_bytes().iter().fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// One checksum for each function of what it gives for 20,000 numbers: the same on macOS, Windows and Linux, on Intel and on Arm.
/// `BK_BLESS_NUM=1` prints them, for a change that is meant.
#[test]
fn the_same_bits_on_every_system() {
    let mut got: Vec<(String, u64)> = Vec::new();
    let mut d = Draw(11);
    let args: Vec<(f64, f64, f64)> = (0..20_000).map(|_| (d.any(), d.any(), d.part())).collect();
    for (name, f) in ONE {
        got.push((name.into(), args.iter().fold(0xcbf2_9ce4_8422_2325, |h, a| fnv(fnv(h, f(a.0)), f(a.2)))));
    }
    for (name, f) in TWO {
        got.push((
            name.into(),
            args.iter().fold(0xcbf2_9ce4_8422_2325, |h, a| fnv(fnv(h, f(a.0, a.1)), f(a.0.abs(), a.2 * 30.0))),
        ));
    }
    let h = args.iter().fold(0xcbf2_9ce4_8422_2325, |h, a| fnv(h, beta_inc(a.0.abs(), a.1.abs(), a.2)));
    got.push(("beta_inc".into(), h));
    let text: String = got.iter().map(|(n, h)| format!("{n} {h:016x}\n")).collect();
    if std::env::var_os("BK_BLESS_NUM").is_some() {
        println!("{text}");
    }
    assert_eq!(text, include_str!("assets/num/checksums.txt").replace('\r', ""));
}

/// Times beside the system's own functions: `cargo test --release --no-default-features --test num_functions -- --ignored --nocapture`.
#[test]
#[ignore = "a bench"]
fn speed() {
    let system: [One; 14] = [
        ("exp", f64::exp),
        ("exp_m1", f64::exp_m1),
        ("ln", f64::ln),
        ("log2", f64::log2),
        ("log10", f64::log10),
        ("ln_1p", f64::ln_1p),
        ("cbrt", f64::cbrt),
        ("sin", f64::sin),
        ("cos", f64::cos),
        ("tan", f64::tan),
        ("asin", f64::asin),
        ("atan", f64::atan),
        ("sinh", f64::sinh),
        ("tanh", f64::tanh),
    ];
    let mut d = Draw(1);
    let xs: Vec<(f64, f64)> = (0..4096).map(|_| (d.part() * 0.98 + 0.01, d.part() * 4.0)).collect();
    let time = |f: &dyn Fn(f64, f64) -> f64| {
        let mut best = f64::MAX;
        for _ in 0..7 {
            let t = std::time::Instant::now();
            for _ in 0..10 {
                std::hint::black_box(xs.iter().map(|v| f(v.0, v.1)).sum::<f64>());
            }
            best = best.min(t.elapsed().as_secs_f64() / 40_960.0 * 1e9);
        }
        best
    };
    for (name, f) in ONE {
        let other = system.iter().find(|s| s.0 == name).map(|s| format!("{:8.1} ns", time(&|x, _| s.1(x))));
        println!("{name:<10} {:8.1} ns   the system's {}", time(&|x, _| f(x)), other.unwrap_or_default());
    }
    println!("{:<10} {:8.1} ns   the system's {:8.1} ns", "pow", time(&pow), time(&f64::powf));
    for (name, f) in &TWO[1..] {
        println!("{name:<10} {:8.1} ns", time(f));
    }
}
