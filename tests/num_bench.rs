//! Speed of the numerics (`brightkiln::num`): `cargo test --release --no-default-features --test num_bench -- --ignored --nocapture`.
//! Each row gives the best of 5 runs and an FNV-1a of what it gave, the same on every system. `scripts/report.py bench` makes charts of it.

use brightkiln::num::autodiff::Scalar;
use brightkiln::num::chart::{Chart, Series};
use brightkiln::num::fft::{self, Mode};
use brightkiln::num::geometry::{self, Combine, Corners, Neighbours};
use brightkiln::num::interpolate::{BezierPath, Spline, Surface};
use brightkiln::num::noise::Noise;
use brightkiln::num::ode::{self, Solving};
use brightkiln::num::random::Generator;
use brightkiln::num::signal::{self, Band, Filter, Kalman, Peaks, Pieces};
use brightkiln::num::sparse::{self, Sparse, Steps};
use brightkiln::num::stats::{self, Bins, Distribution, RunningQuantiles};
use brightkiln::num::{autodiff, integrate, linalg, math, npy, optimize, special, Array};
use std::hint::black_box;
use std::time::Instant;

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn hash(a: &Array<f64>) -> u64 {
    fnv(a.iter().flat_map(|x| x.to_bits().to_le_bytes()))
}

fn row(name: &str, mut f: impl FnMut() -> u64) {
    let (mut best, mut hash) = (f64::MAX, 0);
    for _ in 0..5 {
        let t = Instant::now();
        hash = black_box(f());
        best = best.min(t.elapsed().as_secs_f64());
    }
    println!("{name:<34} {:>10.3} ms  fnv {hash:016x}", best * 1e3);
}

/// Numbers from -1 to 1.
fn numbers(shape: &[usize]) -> Array<f64> {
    Generator::new(39).array(shape, &Distribution::uniform(-1.0, 1.0).unwrap()).unwrap()
}

#[test]
#[ignore = "a benchmark"]
fn functions() {
    println!("A million numbers");
    let x = numbers(&[1_000_000]);
    let each = |name: &str, f: fn(f64) -> f64| row(name, || hash(&x.map(f).unwrap()));
    each("copy", |v| v);
    each("sin", |v| math::sin(100.0 * v));
    each("exp", |v| math::exp(20.0 * v));
    each("ln", |v| math::ln(v.abs()));
    each("pow", |v| math::pow(v.abs(), 1.7));
    each("atan", |v| math::atan(5.0 * v));
    each("erf", |v| special::erf(3.0 * v));
    each("ln gamma", |v| special::ln_gamma(10.0 * v.abs() + 0.1));
}

#[test]
#[ignore = "a benchmark"]
fn arrays() {
    println!("A table of 1,000 by 1,000 numbers");
    let (a, b) = (numbers(&[1000, 1000]), numbers(&[1000]));
    row("add a row to each", || hash(&a.add(&b).unwrap()));
    row("add the transposed", || hash(&a.add(a.transpose()).unwrap()));
    row("sum", || a.sum().unwrap().to_bits());
    row("mean of each column", || hash(&a.mean_axis(0).unwrap()));
    row("mean of each row", || hash(&a.mean_axis(1).unwrap()));
    row("standard deviation", || a.std(0).unwrap().to_bits());
    row("choose by a mask", || hash(&a.less(0.0).unwrap().choose(0.0, &a).unwrap()));
    row("sort each row", || hash(&a.sort(1).unwrap()));
    row("sort all", || hash(&a.flatten().unwrap().sort(0).unwrap()));
    row("npy written and read", || hash(&npy::read(&npy::write(a.clone()).unwrap()).unwrap().cast().unwrap()));
}

#[test]
#[ignore = "a benchmark"]
fn matrices() {
    println!("Matrices");
    let (big, a) = (numbers(&[600, 600]), numbers(&[200, 200]));
    let b = numbers(&[200]);
    let own = a.matmul(&a.transpose()).unwrap();
    row("product, 600 by 600", || hash(&big.matmul(&big).unwrap()));
    row("solve, 600 by 600", || hash(&linalg::solve(&big, &numbers(&[600])).unwrap()));
    row("product, 200 by 200", || hash(&a.matmul(&a).unwrap()));
    row("solve, 200 by 200", || hash(&linalg::solve(&a, &b).unwrap()));
    row("inverse, 200 by 200", || hash(&linalg::inv(&a).unwrap()));
    row("Cholesky, 200 by 200", || hash(&linalg::cholesky(&own).unwrap()));
    row("QR, 200 by 200", || hash(&linalg::qr(&a, false).unwrap().1));
    row("singular values, 200 by 200", || hash(&linalg::svdvals(&a).unwrap()));
    row("SVD, 200 by 200", || hash(&linalg::svd(&a, false).unwrap().s));
    row("symmetric eigen, 200 by 200", || hash(&linalg::eigh(&own).unwrap().0));
    row("eigenvalues, 200 by 200", || hash(&linalg::eigvals(&a).unwrap().magnitude().unwrap()));
}

#[test]
#[ignore = "a benchmark"]
fn transforms() {
    println!("Transforms and convolutions");
    for (name, n) in [("real, 2^20", 1 << 20), ("real, 1,000,000", 1_000_000), ("real, 999,983 (a prime)", 999_983)] {
        let a = numbers(&[n]);
        row(name, || hash(&fft::rfft(&a, None, 0).unwrap().magnitude().unwrap()));
    }
    let picture = numbers(&[512, 512]);
    row("real, 512 by 512", || hash(&fft::rfftn(&picture, None, None).unwrap().magnitude().unwrap()));
    let (long, short) = (numbers(&[200_000]), numbers(&[5_000]));
    row("convolve 200,000 with 5,000", || hash(&fft::convolve(&long, &short, Mode::Same).unwrap()));
    let few = numbers(&[15]);
    row("convolve 200,000 with 15", || hash(&fft::convolve(&long, &few, Mode::Same).unwrap()));
}

#[test]
#[ignore = "a benchmark"]
fn random_and_statistics() {
    println!("Random numbers and statistics, of 100,000 each");
    let many = [100_000];
    for (name, d) in [
        ("draw uniform", Distribution::uniform(0.0, 1.0)),
        ("draw normal", Distribution::normal(0.0, 1.0)),
        ("draw gamma", Distribution::gamma(2.5, 1.0)),
        ("draw binomial", Distribution::binomial(100, 0.3)),
        ("draw poisson", Distribution::poisson(20.0)),
    ] {
        let d = d.unwrap();
        row(name, || hash(&Generator::new(7).array(&many, &d).unwrap()));
    }
    let hills = Noise::new(3).layered(4).unwrap();
    row("noise, 4 layers", || hash(&hills.grid(&[250, 400], &[0.0, 0.0], 0.05).unwrap()));
    let x = numbers(&many);
    let y = x.add(Generator::new(40).array(&many, &Distribution::normal(0.0, 1.0).unwrap()).unwrap()).unwrap();
    row("describe", || stats::describe(&x).unwrap().skew.to_bits());
    row("histogram", || hash(&stats::histogram(&x, &Bins::Auto).unwrap().density().unwrap()));
    row("linear fit", || stats::linear_fit(&x, &y).unwrap().intercept.to_bits());
    row("Spearman", || stats::spearman(&x, &y).unwrap().r.to_bits());
    row("Kolmogorov-Smirnov", || {
        stats::ks_test(&x, &Distribution::uniform(-1.0, 1.0).unwrap()).unwrap().statistic.to_bits()
    });
    row("running quantiles", || {
        let mut r = RunningQuantiles::new();
        x.iter().for_each(|v| r.push(v));
        r.quantile(0.5).to_bits()
    });
    let t = Distribution::student_t(7.0).unwrap();
    row("quantiles of Student's t, 1,000", || {
        hash(&Array::linspace(0.001, 0.999, 1000).unwrap().map(|p| t.quantile(p)).unwrap())
    });
}

#[test]
#[ignore = "a benchmark"]
fn methods_and_charts() {
    println!("Methods, curves and charts");
    row("1,000 roots", || {
        fnv((0..1000).flat_map(|i| {
            optimize::root(|x| math::cos(x) - x * f64::from(i) / 500.0, -1.0, 2.0).unwrap().x.to_le_bytes()
        }))
    });
    row("1,000 integrals", || {
        fnv((1..=1000)
            .flat_map(|i| integrate::quad(|x| math::exp(-x * x / f64::from(i)), 0.0, 9.0).unwrap().value.to_le_bytes()))
    });
    let banana = |p: &[f64]| (1.0 - p[0]) * (1.0 - p[0]) + 100.0 * (p[1] - p[0] * p[0]) * (p[1] - p[0] * p[0]);
    row("minimum of Rosenbrock's valley", || {
        fnv(optimize::minimize(banana, &[-1.2, 1.0], &optimize::Search::default()).unwrap().x[0].to_le_bytes())
    });
    let (x, y) = (Array::linspace(0.0, 1.0, 10_000).unwrap(), numbers(&[10_000]));
    let at = numbers(&[100_000]).abs().unwrap();
    row("spline through 10,000 points", || Spline::monotone(&x, &y).unwrap().at(0.3).to_bits());
    let s = Spline::monotone(&x, &y).unwrap();
    row("spline at 100,000 places", || hash(&s.array(&at).unwrap()));
    let points: Vec<[f64; 2]> = (0..100).map(|i| [f64::from(i), math::sin(f64::from(i))]).collect();
    row("1,000 places along a path", || {
        let path = BezierPath::through(&points, false).unwrap();
        fnv(path.even(1000).unwrap().iter().flat_map(|p| p[1].to_le_bytes()))
    });
    let (px, py) = (x.to_vec(), y.to_vec());
    let mut line = Chart::new();
    line.add(Series::line(&px, &py)).unwrap();
    let mut heat = Chart::new();
    heat.add(Series::heat_map(&numbers(&[200, 200]))).unwrap();
    row("line of 10,000 points as SVG", || fnv(line.to_svg().into_bytes()));
    row("line of 10,000 points, drawn", || fnv(line.to_surface(1.0).unwrap().as_bytes().iter().copied()));
    row("heat map of 200 by 200, drawn", || fnv(heat.to_surface(1.0).unwrap().as_bytes().iter().copied()));
}

/// The equations of a square grid of `n` by `n` places, each with its four neighbours.
fn grid(n: usize) -> Sparse<f64> {
    let at = |r: usize, c: usize| r * n + c;
    let mut t = Vec::new();
    for r in 0..n {
        for c in 0..n {
            t.push((at(r, c), at(r, c), 4.0));
            if c + 1 < n {
                t.extend([(at(r, c), at(r, c + 1), -1.0), (at(r, c + 1), at(r, c), -1.0)]);
            }
            if r + 1 < n {
                t.extend([(at(r, c), at(r + 1, c), -1.0), (at(r + 1, c), at(r, c), -1.0)]);
            }
        }
    }
    Sparse::from_triplets([n * n, n * n], t).unwrap()
}

/// Rosenbrock's valley in any number of dimensions.
fn valley<T: Scalar>(x: &[T]) -> T {
    x.windows(2).fold(T::from(0.0), |sum, w| {
        let (along, across) = (w[0] * -1.0 + 1.0, w[1] - w[0] * w[0]);
        sum + along * along + across * across * 100.0
    })
}

#[test]
#[ignore = "a benchmark"]
fn sparse_matrices_and_equations() {
    println!("Sparse matrices, and what changes");
    let (a, b) = (grid(200), numbers(&[40_000]));
    row("make one of 40,000 rows", || grid(200).stored() as u64);
    row("times a vector", || hash(&a.matmul(&b).unwrap()));
    row("solve, 40,000 equations", || hash(&sparse::solve(&a, &b).unwrap()));
    row("solve step by step", || hash(&sparse::conjugate_gradients(&a, &b, None, &Steps::default()).unwrap().x));
    let x = numbers(&[1000]).to_vec();
    row("valley of 1,000 unknowns", || valley(&x).to_bits());
    row("its 1,000 slopes", || hash(&Array::from(autodiff::gradient(|x| valley(x), &x).unwrap().1)));
    let times = Array::linspace(0.0, 30.0, 1000).unwrap();
    let model = |t: f64, p: &[f64]| p[0] * math::exp(-p[1] * t) + p[2];
    let heat = times.map(|t| model(t, &[900.0, 0.1, 20.0])).unwrap().add(numbers(&[1000])).unwrap().to_vec();
    let times = times.to_vec();
    row("fit a curve to 1,000 values", || {
        hash(&Array::from(optimize::fit(model, &times, &heat, &[500.0, 0.05, 0.0], &Default::default()).unwrap().x))
    });
    let planet = |_: f64, y: &[f64], change: &mut [f64]| {
        let r = math::hypot(y[0], y[1]);
        change.copy_from_slice(&[y[2], y[3], -y[0] / (r * r * r), -y[1] / (r * r * r)]);
    };
    row("a planet, 100 time units", || {
        hash(&Array::from(ode::solve(planet, 0.0, 100.0, &[1.0, 0.0, 0.0, 1.2], &Solving::default()).unwrap().end()))
    });
}

#[test]
#[ignore = "a benchmark"]
fn points_and_signals() {
    println!("Points, shapes and signals");
    let of = |points: &[[f64; 2]]| fnv(points.iter().flatten().flat_map(|x| x.to_bits().to_le_bytes()));
    let points: Vec<[f64; 2]> = numbers(&[100_000, 2]).to_vec().chunks(2).map(|p| [p[0], p[1]]).collect();
    row("hull of 100,000 points", || fnv(geometry::hull(&points).unwrap().iter().map(|&i| i as u8)));
    let near = Neighbours::new(&points).unwrap();
    row("sort them for neighbours", || Neighbours::new(&points).unwrap().nearest([0.0, 0.0]).unwrap().index as u64);
    row("nearest to 10,000 places", || {
        fnv(points[..10_000].iter().map(|p| near.nearest([p[1], p[0]]).unwrap().index as u8))
    });
    row("scatter some 7,000 points", || {
        of(&geometry::scatter(&mut Generator::new(4), [0.0, 0.0], [100.0, 100.0], 1.0).unwrap())
    });
    row("triangulate 100,000 points", || {
        fnv(geometry::triangulate(&points).unwrap().triangles.iter().flatten().map(|&i| i as u8))
    });
    let star = |n: u32, turned: f64| -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| (f64::from(2 * i) / f64::from(n) + turned, if i % 2 == 0 { 1.0 } else { 0.9 }))
            .map(|(t, r)| [r * math::cos_pi(t), r * math::sin_pi(t)])
            .collect()
    };
    let (a, b) = ([star(1000, 0.0)], [star(1000, 0.0005)]);
    row("overlap of two with 1,000 corners", || of(&geometry::combine(&a, &b, Combine::Overlap).unwrap().concat()));
    row("grow one of 1,000 corners", || of(&geometry::grow(&a, 0.05, Corners::Round).unwrap().concat()));
    let heights: Vec<f64> = points[..1000].iter().map(|p| p[0] * p[1]).collect();
    let side = Array::linspace(-0.9, 0.9, 200).unwrap().to_vec();
    row("smooth surface, 200 by 200 places", || {
        fnv(Surface::smooth(&points[..1000], &heights)
            .unwrap()
            .grid(&side, &side)
            .unwrap()
            .iter()
            .flat_map(|x| x.to_bits().to_le_bytes()))
    });

    let x = numbers(&[1_000_000]);
    let f = Filter::butterworth(4, Band::Low(1000.0), 48_000.0).unwrap();
    row("filter a million numbers", || hash(&f.apply(&x).unwrap()));
    row("filter them both ways", || hash(&f.apply_both(&x).unwrap()));
    row("their power spectrum", || hash(&signal::power_spectrum(&x, 48_000.0, &Pieces::new(1024)).unwrap().power));
    row("their peaks", || Peaks::new().prominence(1.0).find(&x).unwrap().len() as u64);
    row("smooth them", || hash(&signal::smooth(&x, 21, 3).unwrap()));
    let (k, seen) = (Kalman::motion(2, 1.0, 0.1, 0.5).unwrap(), numbers(&[10_000, 2]));
    row("track 10,000 places", || hash(&k.smooth(&seen).unwrap().states));
}
