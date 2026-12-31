//! The C API of `num`'s linear algebra, transforms, random numbers, statistics and numerical methods, driven by bytes as in `num_calls.rs`: a few arrays, some wrong handles, and every
//! call with numbers from the next bytes. Nothing may panic, a call that fails must leave its outputs alone, and nothing may be left alive.
//! `tests/ffi_num.rs` and the fuzz target `num_ffi_calls` share it.

use super::calls::{size, status, Bytes, MOST};
use brightkiln::*;
use std::os::raw::c_void;
use std::ptr::{null, null_mut};

impl Bytes<'_> {
    /// Mostly plain numbers.
    fn number(&mut self) -> f64 {
        const ODD: [f64; 8] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, 5e-324, -0.0, 1e300, 1e-300];
        match self.get() {
            b @ 0..=7 => ODD[b as usize],
            b @ 8..=99 => f64::from(b) - 53.0,
            b => (f64::from(b) - 178.0) / 37.0 + f64::from(self.get()) / 9999.0,
        }
    }
    fn numbers(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.number()).collect()
    }
    /// A small count, or one that there can be no memory for.
    fn count(&mut self) -> usize {
        match self.get() {
            255 => usize::MAX,
            254 => usize::MAX / 8,
            253 => isize::MAX as usize,
            b => usize::from(b % 17),
        }
    }
}

/// What the functions passed to searches and integrals do: a shape, and after some calls NaN.
struct Shape {
    kind: u8,
    at: f64,
    scale: f64,
    calls: usize,
    nan_after: usize,
}

impl Shape {
    fn new(b: &mut Bytes) -> Shape {
        let nan_after = if b.get() < 20 { usize::from(b.get()) } else { usize::MAX };
        Shape { kind: b.get() % 8, at: b.number(), scale: b.number(), calls: 0, nan_after }
    }
    fn y(&mut self, x: f64) -> f64 {
        self.calls += 1;
        if self.calls > self.nan_after {
            return f64::NAN;
        }
        let d = (x - self.at) * self.scale;
        match self.kind {
            0 => d,
            1 => d * d - 1.0,
            2 => d * d * d,
            3 => d.abs() - 0.5,
            4 => 1.0 / d,
            5 => d.floor() + 0.5,
            6 => 1.0 / (1.0 + d * d),
            _ => d.sin(),
        }
    }
}

unsafe extern "C" fn one(x: f64, user: *mut c_void) -> f64 {
    (*user.cast::<Shape>()).y(x)
}
unsafe extern "C" fn one_slope(x: f64, slope: *mut f64, user: *mut c_void) -> f64 {
    let s = &mut *user.cast::<Shape>();
    *slope = (s.y(x + 1e-5) - s.y(x - 1e-5)) / 2e-5;
    s.y(x)
}
unsafe extern "C" fn two(x: f64, y: f64, user: *mut c_void) -> f64 {
    (*user.cast::<Shape>()).y(x + y)
}
unsafe extern "C" fn sides(x: f64, low: *mut f64, high: *mut f64, user: *mut c_void) {
    if (*user.cast::<Shape>()).kind != 6 {
        // (else they stay as they were)
        (*low, *high) = (-x, 2.0);
    }
}
unsafe extern "C" fn many(x: *const f64, n: usize, slope: *mut f64, user: *mut c_void) -> f64 {
    let (x, s) = (std::slice::from_raw_parts(x, n), &mut *user.cast::<Shape>());
    if !slope.is_null() {
        (0..n).for_each(|i| *slope.add(i) = (s.y(x[i] + 1e-5) - s.y(x[i] - 1e-5)) / 2e-5);
    }
    x.iter().map(|&x| s.y(x)).sum()
}
unsafe extern "C" fn system(x: *const f64, n: usize, values: *mut f64, user: *mut c_void) {
    let (x, s) = (std::slice::from_raw_parts(x, n), &mut *user.cast::<Shape>());
    (0..n).for_each(|i| *values.add(i) = s.y(x[i]) + x[(i + 1) % n]);
}

/// Runs the program that `data` describes.
pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    let mut pool: Vec<*mut BkArray> = vec![null_mut()];
    // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
    unsafe {
        // a square, a table, lists of two lengths, one that grows, and one of any type
        for shape in [&[3, 3][..], &[5, 3], &[5], &[9], &[5], &[2, 2]] {
            let n = shape.iter().product::<usize>();
            let mut v = b.numbers(n);
            if pool.len() == 5 {
                v = (0..n)
                    .scan(0.0, |x, _| {
                        *x += 0.1 + f64::from(b.get()) / 50.0;
                        Some(*x)
                    })
                    .collect();
            }
            let mut a = null_mut();
            assert_eq!(bk_array_new(BK_DTYPE_F64, shape.as_ptr(), shape.len(), v.as_ptr().cast(), &mut a), BK_OK);
            if pool.len() == 6 || b.get() < 40 {
                let mut other = null_mut();
                if status(bk_array_cast(a, u32::from(b.get() % 14), 1, &mut other)) == BK_OK {
                    status(bk_array_free(a));
                    a = other;
                }
            }
            pool.push(a);
        }
        let (mut g, mut s, mut p) = (null_mut(), null_mut(), null_mut());
        let (mut r, mut q) = (null_mut(), null_mut());
        assert_eq!(status(bk_random_stream(u64::from(b.get()), 0, &mut g)), BK_OK);
        assert_eq!(status(bk_running_new(&mut r)), BK_OK);
        assert_eq!(
            status(bk_running_quantiles_new(b.count().saturating_mul(5), &mut q)),
            if q.is_null() { BK_ERR_INVALID } else { BK_OK }
        );
        for _ in 0..30 {
            if b.0.is_empty() {
                break;
            }
            let h = Handles { g, s, p, r, q };
            step(&mut b, &mut pool, h, &mut s, &mut p);
        }
        for a in pool {
            status(bk_array_free(a));
        }
        for code in
            [bk_random_free(g), bk_running_free(r), bk_running_quantiles_free(q), bk_spline_free(s), bk_bezier_free(p)]
        {
            assert_eq!(status(code), BK_OK); // (null is nothing to free)
        }
    }
}

#[derive(Clone, Copy)]
struct Handles {
    g: *mut BkGenerator,
    s: *mut BkSpline,
    p: *mut BkBezierPath,
    r: *mut BkRunning,
    q: *mut BkRunningQuantiles,
}

unsafe fn step(
    b: &mut Bytes,
    pool: &mut Vec<*mut BkArray>,
    h: Handles,
    spline: &mut *mut BkSpline,
    path: &mut *mut BkBezierPath,
) {
    let (what, which) = (b.get(), b.get() as usize);
    let a = pool[which % pool.len()];
    let c = pool[(which / 16) % pool.len()];
    let mut new: [*mut BkArray; 5] = [null_mut(); 5];
    let [o, o2, o3, o4, _] = new.each_mut().map(|p| p as *mut *mut BkArray);
    // (outputs that are not wanted can be null)
    let maybe = |o: *mut *mut BkArray, k: usize| if which & k != 0 { null_mut() } else { o };
    let mut f = [0.125f64; 12];
    let v = f.as_mut_ptr();
    let mut n = 77usize;
    let cut = b.number();
    let cut = if which % 4 == 0 { &cut } else { null() };
    let kind = which as u32;
    let dist = BkDistribution { kind: u32::from(b.get() % 11), a: b.number(), b: b.number() };
    let mut test = BkTest { statistic: 0.125, p: 0.125, df: 0.125 };
    let mut shape = Shape::new(b);
    let user = (&mut shape as *mut Shape).cast::<c_void>();
    let code = match what % 90 {
        0 => bk_array_matmul(a, c, o),
        1 => bk_array_outer(a, c, o),
        2 => bk_array_trace(a, o),
        3 => bk_array_matrix_power(a, u32::from(b.get() % 9), o),
        4 => bk_linalg_solve(a, c, o),
        5 => bk_linalg_inv(a, o),
        6 => bk_linalg_det(a, o),
        7 => bk_linalg_ln_det(a, maybe(o, 8), v),
        8 => bk_linalg_lu(a, maybe(o, 1), maybe(o2, 2), maybe(o3, 4)),
        9 => bk_linalg_cholesky(a, o),
        10 => bk_linalg_qr(a, i32::from(b.get() % 2), maybe(o, 32), maybe(o2, 64)),
        11 => bk_linalg_svd(a, i32::from(b.get() % 2), maybe(o, 32), maybe(o2, 64), maybe(o3, 128)),
        12 => bk_linalg_svdvals(a, o),
        13 => bk_linalg_rank(a, cut, &mut n),
        14 => bk_linalg_cond(a, v),
        15 => bk_linalg_lstsq(a, c, cut, maybe(o, 1), maybe(o2, 2), maybe(o3, 8), &mut n),
        16 => bk_linalg_pinv(a, cut, o),
        17 => bk_linalg_eigh(a, maybe(o, 8), maybe(o2, 32)),
        18 => bk_linalg_eigvalsh(a, o),
        19 => bk_linalg_eig(a, maybe(o, 8), maybe(o2, 32)),
        20 => bk_linalg_eigvals(a, o),
        21 => bk_linalg_norm(a, u32::from(b.get() % 6), v),
        22..=24 => bk_fft_axis(u32::from(b.get() % 5), a, b.count(), b.place(), o),
        25..=27 => {
            let axes = b.places();
            let to: Vec<usize> = axes.iter().map(|_| b.count()).collect();
            let list = if which & 64 == 0 && !axes.is_empty() { axes.as_ptr() } else { null() };
            let to = if which & 128 == 0 && !axes.is_empty() { to.as_ptr() } else { null() };
            let all: usize = if to.is_null() { 1 } else { size(std::slice::from_raw_parts(to, axes.len())) };
            if all > MOST * 300 && all <= isize::MAX as usize {
                return;
            }
            bk_fft_axes(u32::from(b.get() % 5), a, to, list, axes.len(), o)
        }
        28 => bk_fft_freq(b.count(), b.number(), i32::from(b.get() % 2), o),
        29 => {
            let axes = b.places();
            bk_fft_shift(a, if axes.is_empty() { null() } else { axes.as_ptr() }, axes.len(), i32::from(b.get() % 2), o)
        }
        30 => {
            let n = b.count();
            let m = bk_fft_fast_length(n);
            assert!(m >= n || n > usize::MAX / 4, "{n} {m}");
            BK_OK
        }
        31 => bk_array_convolve(a, c, u32::from(b.get() % 4), o),
        32 => bk_array_correlate(a, c, u32::from(b.get() % 4), o),
        33..=35 => {
            let to: Vec<usize> = (0..b.get() % 4).map(|_| b.count()).collect();
            let all = size(&to);
            if all > MOST * 300 && all <= isize::MAX as usize {
                return;
            }
            match what % 90 {
                33 => bk_random_array(h.g, to.as_ptr(), to.len(), &dist, o),
                34 => bk_random_integers(h.g, to.as_ptr(), to.len(), b.place(), b.place(), o),
                _ => {
                    let from = b.numbers(4);
                    let noise =
                        BkNoise { seed: 7, layers: u32::from(b.get() % 40), finer: b.number(), weaker: b.number() };
                    bk_noise_grid(
                        if which < 9 { null() } else { &noise },
                        to.as_ptr(),
                        to.len(),
                        if which % 2 == 0 { null() } else { from.as_ptr() },
                        b.number(),
                        o,
                    )
                }
            }
        }
        36 => {
            let mut state = [0u64; 4];
            let mut again = null_mut();
            let (mut x, mut y) = (0, 0);
            assert_eq!(status(bk_random_state(h.g, state.as_mut_ptr())), BK_OK);
            if status(bk_random_from_state(state.as_ptr(), &mut again)) == BK_OK {
                assert_eq!((bk_random_bits(again, &mut x), bk_random_bits(h.g, &mut y), x), (BK_OK, BK_OK, y));
                assert_eq!(bk_random_free(again), BK_OK);
            }
            status(bk_random_fraction(h.g, v))
        }
        37 => bk_random_below(h.g, b.place() as u64, &mut 0),
        38 => bk_random_draw(h.g, &dist, v),
        39 => bk_random_sample(h.g, b.count(), b.count() % 16, o),
        40 => bk_random_weighted(h.g, a, b.count() % 99, o),
        41 => {
            let (noise, at) = (
                BkNoise { seed: 7, layers: u32::from(b.get() % 40), finer: b.number(), weaker: b.number() },
                b.numbers(5),
            );
            bk_noise_at(&noise, at.as_ptr(), usize::from(b.get() % 6), v)
        }
        42 | 43 => bk_dist_at(&dist, u32::from(b.get() % 6), b.number(), v),
        44 | 45 => bk_dist_array(&dist, u32::from(b.get() % 6), a, o),
        46 => {
            let mut i = std::mem::MaybeUninit::<BkDistributionInfo>::uninit();
            bk_dist_info(&dist, i.as_mut_ptr())
        }
        47 => {
            let axis = b.place();
            bk_stats_quantile(a, f64::from(b.get()) / 250.0, if which % 2 == 0 { null() } else { &axis }, o)
        }
        48 => {
            let mut i = std::mem::MaybeUninit::<BkSummary>::uninit();
            bk_stats_describe(a, i.as_mut_ptr())
        }
        49 | 50 => {
            let range = b.numbers(2);
            let edges = if b.get().is_multiple_of(2) { null() } else { c };
            bk_stats_histogram(
                a,
                edges,
                b.count(),
                if which % 3 == 0 { null() } else { range.as_ptr() },
                maybe(o, 128),
                maybe(o2, 64),
            )
        }
        51 => bk_stats_covariance(a, b.count(), o),
        52 => bk_stats_correlations(a, o),
        53 | 54 => {
            let mut r = BkCorrelation { r: 0.5, p: 0.5 };
            if what % 90 == 53 {
                bk_stats_pearson(a, c, &mut r)
            } else {
                bk_stats_spearman(a, c, &mut r)
            }
        }
        55 => {
            let mut i = std::mem::MaybeUninit::<BkLinearFit>::uninit();
            bk_stats_linear_fit(a, c, i.as_mut_ptr())
        }
        56 => {
            let mut i = std::mem::MaybeUninit::<BkRegression>::zeroed();
            let code = bk_stats_regression(a, c, i32::from(b.get() % 2), i.as_mut_ptr());
            let i = i.assume_init();
            new = [i.coefficients, i.errors, i.t, i.p, i.residuals];
            code
        }
        57 => bk_stats_t_test(a, b.number(), kind % 4, &mut test),
        58 => bk_stats_t_test_two(a, c, i32::from(b.get() % 2), kind % 4, &mut test),
        59 => bk_stats_t_test_pairs(a, c, kind % 4, &mut test),
        60 => bk_stats_mean_interval(a, f64::from(b.get()) / 200.0, v, v.add(1)),
        61 => bk_stats_chi_squared_test(a, if which % 2 == 0 { null() } else { c }, &mut test),
        62 => bk_stats_chi_squared_table(a, i32::from(b.get() % 2), &mut test, maybe(o, 64)),
        63 => {
            let list = [a, c, pool[which % 5], a].map(|p| p as *const BkArray);
            bk_stats_anova(list.as_ptr(), usize::from(b.get() % 5), &mut test)
        }
        64 => bk_stats_mann_whitney(a, c, kind % 4, &mut test),
        65 => bk_stats_wilcoxon(a, kind % 4, &mut test),
        66 => bk_stats_ks_test(a, &dist, &mut test),
        67 => bk_stats_ks_test_two(a, c, &mut test),
        68 => {
            let numbers = b.numbers(which % 9);
            status(bk_running_push(h.r, numbers.as_ptr(), numbers.len()));
            status(bk_running_merge(h.r, h.r));
            let mut i = std::mem::MaybeUninit::<BkRunningInfo>::uninit();
            assert_eq!(status(bk_running_info(h.r, b.count() as u64, i.as_mut_ptr())), BK_OK);
            status(bk_running_quantiles_push(h.q, numbers.as_ptr(), numbers.len()));
            status(bk_running_quantiles_merge(h.q, h.q));
            status(bk_running_quantiles_part_under(h.q, b.number(), v));
            bk_running_quantiles_at(
                h.q,
                f64::from(b.get()) / 250.0,
                v,
                if which % 2 == 0 { null_mut() } else { &mut 0 },
            )
        }
        69 | 70 => {
            let (low, high) = (b.number(), b.number());
            let mut r = BkFound { x: 0.125, value: 0.0, calls: 0 };
            let f: BkFunction = if which == 99 { None } else { Some(one) };
            let code = match which % 5 {
                0 => bk_root(f, user, low, high, &mut r),
                1 => bk_root_near(f, user, low, &mut r),
                2 => bk_root_newton(Some(one_slope), user, low, &mut r),
                3 => bk_minimize_between(f, user, low, high, &mut r),
                _ => bk_minimize_near(f, user, low, &mut r),
            };
            assert!(if code == BK_OK { r.calls > 0 && r.x.is_finite() } else { r.x == 0.125 }, "{r:?}");
            code
        }
        71 => {
            let k = usize::from(b.get() % 4);
            let mut x = b.numbers(k);
            let before = x.clone();
            let mut values = vec![0.125; k];
            let code = bk_root_system(
                Some(system),
                user,
                x.as_mut_ptr(),
                k,
                if which % 2 == 0 { null_mut() } else { values.as_mut_ptr() },
                &mut n,
            );
            assert!(code == BK_OK || x.iter().zip(&before).all(|(a, b)| a.to_bits() == b.to_bits()));
            code
        }
        72 => bk_root_polynomial(a, o),
        73 => {
            let k = usize::from(b.get() % 4);
            let mut x = b.numbers(k);
            let before = x.clone();
            let search = BkSearch {
                how: u32::from(b.get() % 3),
                tolerance: if which % 3 == 0 { 0.0 } else { b.number() },
                most_calls: 1500,
            };
            let code = bk_minimize(
                Some(many),
                user,
                i32::from(b.get() % 2),
                x.as_mut_ptr(),
                k,
                if which % 8 == 0 { null() } else { &search },
                v,
                &mut n,
            );
            assert!(code == BK_OK || x.iter().zip(&before).all(|(a, b)| a.to_bits() == b.to_bits()));
            code
        }
        74 | 75 => {
            let (low, high) = (b.number(), b.number());
            let mut i = BkIntegral { value: 0.125, error: 0.0, calls: 0 };
            let within = [0.0, 1e-3, 1e-9, 2.0, f64::NAN][which % 5];
            if what % 90 == 74 {
                bk_quad(Some(one), user, low, high, within, &mut i)
            } else if shape.kind.is_multiple_of(2) {
                bk_quad_2(Some(two), Some(sides), user, low, high, &mut i)
            } else {
                BK_OK
            }
        }
        76 => bk_integrate_trapezoid(a, c, b.place(), o),
        77 => bk_integrate_simpson(a, c, b.place(), o),
        78 => bk_integrate_running(a, c, o),
        79 => bk_interp(a, pool[5.min(pool.len() - 1)], c, o),
        80 | 81 => {
            let mut made = null_mut();
            let x = if which % 8 == 0 { a } else { pool[5.min(pool.len() - 1)] };
            let code = if what % 90 == 80 {
                bk_spline_cubic(x, c, u32::from(b.get() % 5), b.number(), b.number(), &mut made)
            } else {
                bk_spline_monotone(x, c, &mut made)
            };
            if code == BK_OK {
                assert_eq!(bk_spline_free(std::mem::replace(spline, made)), BK_OK);
            }
            code
        }
        82 => {
            status(bk_spline_at(h.s, u32::from(b.get() % 4), b.number(), v));
            status(bk_spline_area(h.s, b.number(), b.number(), v));
            bk_spline_array(h.s, u32::from(b.get() % 4), a, o)
        }
        83 => {
            let four = b.numbers(12);
            let dims = usize::from(b.get() % 5);
            status(bk_bezier_part(four.as_ptr(), dims, b.number(), b.number(), v));
            bk_bezier_curve(four.as_ptr(), dims, b.number(), v, null_mut(), v.add(6))
        }
        84 | 85 => {
            let k = usize::from(b.get() % 4);
            let mut points = b.numbers(k * 12);
            if which % 4 != 0 {
                // each curve begins where the last one ends
                for i in 1..k {
                    points.copy_within(i * 8 - 2..i * 8, i * 8);
                }
            }
            let (dims, mut made) = (2 + (which / 32) % 2, null_mut());
            let code = if what % 90 == 84 {
                bk_bezier_new(points.as_ptr(), k, dims, &mut made)
            } else {
                bk_bezier_through(points.as_ptr(), k * 4, dims, i32::from(b.get() % 2), &mut made)
            };
            if code == BK_OK {
                assert_eq!(bk_bezier_free(std::mem::replace(path, made)), BK_OK);
            }
            code
        }
        86..=88 => {
            let mut near = std::mem::MaybeUninit::<BkNearest>::uninit();
            let to = b.numbers(3);
            status(bk_bezier_at(h.p, b.number(), v, if which % 2 == 0 { null_mut() } else { v.add(3) }));
            status(bk_bezier_length(h.p, v));
            status(bk_bezier_t_at(h.p, b.number(), v));
            status(bk_bezier_bounds(h.p, v, v.add(3)));
            status(bk_bezier_nearest(h.p, to.as_ptr(), near.as_mut_ptr()));
            match what % 90 {
                86 => bk_bezier_even(h.p, b.count(), o),
                87 => bk_bezier_flat(h.p, b.number(), o),
                _ => bk_bezier_curves(h.p, o),
            }
        }
        _ => {
            if which % 5 == 0 {
                status(bk_array_free(a));
            }
            return;
        }
    };
    let _ = o4;
    if status(code) < 0 {
        assert!(new.iter().all(|a| a.is_null()) && bk_last_error_message(null_mut(), 0) > 0, "{}", what % 90);
        assert!(n == 77 && test.statistic == 0.125, "{}", what % 90);
        return;
    }
    for h in new.into_iter().filter(|h| !h.is_null()) {
        let mut i = std::mem::MaybeUninit::<BkArrayInfo>::uninit();
        assert_eq!(bk_array_info(h, i.as_mut_ptr()), BK_OK);
        let i = i.assume_init();
        if size(&i.shape[..i.ndim as usize]) > MOST {
            assert_eq!(bk_array_free(h), BK_OK);
        } else if pool.len() < 12 {
            pool.push(h);
        } else {
            // (the grown list stays)
            status(bk_array_free(std::mem::replace(&mut pool[6 + which % 6], h)));
        }
    }
}
