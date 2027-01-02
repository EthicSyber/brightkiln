//! The C API of `num::autodiff`, fitting, limits and differential equations, driven by bytes as in `num_calls.rs`: every call with functions of a few shapes, which can give NaN after some calls, and with
//! numbers from the next bytes. Nothing may panic, a call that fails must leave its outputs alone, and nothing may be left alive. `tests/ffi_num.rs` and the fuzz target `num_ffi_calls` share it.

use super::calls::{status, Bytes};
use brightkiln::*;
use std::os::raw::c_void;
use std::ptr::{null, null_mut};

/// A number, sometimes an odd one.
fn number(b: &mut Bytes) -> f64 {
    const ODD: [f64; 8] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, 5e-324, -0.0, 1e300, 1e-300];
    match b.get() {
        i @ 0..=3 => ODD[usize::from(i) * 2 + usize::from(b.get() % 2)],
        i => f64::from(i) / 32.0 - 3.0,
    }
}

fn numbers(b: &mut Bytes, n: usize) -> Vec<f64> {
    (0..n).map(|_| number(b)).collect()
}

/// A pointer to numbers, or null.
fn maybe(b: &mut Bytes, v: &[f64]) -> *const f64 {
    if b.get() < 128 {
        null()
    } else {
        v.as_ptr()
    }
}

/// What the functions do: a shape, and after some calls NaN. They look at all they are given.
struct Shape {
    kind: u8,
    by: f64,
    left: usize,
}

impl Shape {
    fn new(b: &mut Bytes) -> Shape {
        let left = if b.get() < 30 { usize::from(b.get()) } else { usize::MAX };
        Shape { kind: b.get(), by: f64::from(b.get()) / 64.0 - 1.0, left }
    }

    /// The value and the slope.
    fn y(&mut self, x: f64) -> (f64, f64) {
        if self.left == 0 {
            return (f64::NAN, f64::NAN);
        }
        self.left -= 1;
        let d = x * self.by;
        match self.kind % 8 {
            0 => (d, self.by),
            1 => (d * d - 1.0, 2.0 * d * self.by),
            2 => (d * d * d - x, 3.0 * d * d * self.by - 1.0),
            3 => (d.abs(), self.by * d.signum()),
            4 => (1.0 / d, -self.by / d / d),
            5 => (d.sin(), self.by * d.cos()),
            6 => (-1000.0 * x, -1000.0),
            _ => (d.exp(), self.by * d.exp()),
        }
    }
}

unsafe fn shape<'a>(user: *mut c_void) -> &'a mut Shape {
    &mut *user.cast::<Shape>()
}

unsafe extern "C" fn many(x: *const f64, n: usize, slope: *mut f64, user: *mut c_void) -> f64 {
    let all: Vec<_> = std::slice::from_raw_parts(x, n).iter().map(|x| shape(user).y(*x)).collect();
    if !slope.is_null() {
        all.iter().enumerate().for_each(|(i, y)| *slope.add(i) = y.1);
    }
    all.iter().map(|y| y.0).sum()
}

unsafe extern "C" fn curve(x: f64, p: *const f64, n: usize, slope: *mut f64, user: *mut c_void) -> f64 {
    let p = std::slice::from_raw_parts(p, n);
    let mut sum = 0.0;
    for (i, p) in p.iter().enumerate() {
        let (y, s) = shape(user).y(*p);
        sum += y * x.powi(i as i32);
        if !slope.is_null() && shape(user).kind < 250 {
            *slope.add(i) = s * x.powi(i as i32);
        }
    }
    sum
}

unsafe extern "C" fn table(x: *const f64, n: usize, out: *mut f64, m: usize, slopes: *mut f64, user: *mut c_void) {
    let x = std::slice::from_raw_parts(x, n);
    for i in 0..m {
        let (y, s) = shape(user).y(x[i % n]);
        *out.add(i) = y + i as f64 - x[(i + 1) % n];
        if !slopes.is_null() {
            (0..n).for_each(|j| *slopes.add(i * n + j) = 0.0);
            *slopes.add(i * n + i % n) += s;
            *slopes.add(i * n + (i + 1) % n) -= 1.0;
        }
    }
}

unsafe extern "C" fn change(t: f64, y: *const f64, n: usize, out: *mut f64, user: *mut c_void) {
    let y = std::slice::from_raw_parts(y, n);
    (0..n).for_each(|i| *out.add(i) = shape(user).y(y[i]).0 + y[(i + 1) % n] * 0.1 + t);
}

unsafe extern "C" fn change_slopes(_: f64, y: *const f64, n: usize, out: *mut f64, user: *mut c_void) {
    let y = std::slice::from_raw_parts(y, n);
    for (i, y) in y.iter().enumerate() {
        *out.add(i * n + i) += shape(user).y(*y).1;
        *out.add(i * n + (i + 1) % n) += 0.1;
    }
}

unsafe extern "C" fn watch(t: f64, y: *const f64, _: usize, user: *mut c_void) -> f64 {
    shape(user).y(*y).0 - t
}

/// Runs the program that `data` describes.
pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
    unsafe {
        for _ in 0..4 {
            if b.0.is_empty() {
                break;
            }
            match b.get() % 6 {
                0 | 1 => tape(&mut b),
                2 => fit(&mut b),
                3 => within(&mut b),
                4 => equations(&mut b),
                _ => moving(&mut b),
            }
        }
    }
}

unsafe fn tape(b: &mut Bytes) {
    let mut t = null_mut();
    assert_eq!(status(bk_tape_new(&mut t)), BK_OK);
    let mut all: Vec<BkVar> = vec![BkVar { value: number(b), at: BK_VAR_CONSTANT }];
    let mut good = true;
    for _ in 0..40 {
        if b.0.is_empty() {
            break;
        }
        let pick = |b: &mut Bytes| all[usize::from(b.get()) % all.len()];
        let mut o = BkVar { value: 7.0, at: 0 };
        let code = match b.get() {
            0 => {
                good = true;
                all.truncate(1);
                assert_eq!(status(bk_tape_clear(t)), BK_OK);
                continue;
            }
            1..=60 => bk_tape_variable(t, number(b), &mut o),
            61..=150 => bk_tape_binary(t, u32::from(b.get() % 24), pick(b), pick(b), &mut o),
            151..=235 => bk_tape_unary(t, 100 + u32::from(b.get() % 42), pick(b), &mut o),
            236..=250 => bk_tape_known(t, pick(b), number(b), number(b), &mut o),
            251 => bk_tape_unary(t, BK_ARRAY_EXP, BkVar { value: 1.0, at: 1000 }, &mut o),
            252 => {
                assert_ne!(status(bk_tape_variable(t, 1.0, null_mut())), BK_OK);
                continue;
            }
            _ => {
                assert_ne!(status(bk_tape_variable(null_mut(), 1.0, &mut o)), BK_OK);
                assert!(o.value.is_nan());
                continue;
            }
        };
        if status(code) != BK_OK {
            assert!(o.value.is_nan() && o.at == BK_VAR_CONSTANT);
            good = false;
        }
        all.push(o);
    }
    let mut slopes = vec![7.0; all.len()];
    let y = all[all.len() - 1];
    assert_eq!(status(bk_tape_slopes(t, y, all.as_ptr(), all.len(), slopes.as_mut_ptr())) == BK_OK, good);
    if good && y.at != BK_VAR_CONSTANT {
        assert_eq!(slopes[all.len() - 1], 1.0);
    }
    assert!(good || slopes.iter().all(|s| *s == 7.0));
    assert_eq!(status(bk_tape_free(t)), BK_OK);
    assert_ne!(status(bk_tape_clear(t)), BK_OK);
}

unsafe fn fit(b: &mut Bytes) {
    let (n, m) = (usize::from(b.get() % 4), usize::from(b.get() % 9));
    let (low, high, noise) = (numbers(b, n), numbers(b, n), numbers(b, m));
    let how = BkFitting {
        low: maybe(b, &low),
        high: maybe(b, &high),
        noise: maybe(b, &noise),
        noise_is_known: i32::from(b.get() % 2),
        outliers: u32::from(b.get() % 20 / 6),
        outlier_size: if b.get() < 100 { number(b) } else { 0.0 },
        tolerance: if b.get() < 20 { number(b) } else { 0.0 },
        most_calls: 200,
    };
    let (places, values, mut x) = (numbers(b, m), numbers(b, m), numbers(b, n));
    let (before, mut s) = (x.clone(), Shape::new(b));
    let (user, exact) = ((&raw mut s).cast(), i32::from(b.get() % 2));
    let mut f = BkFit {
        errors: null_mut(),
        covariance: null_mut(),
        residuals: null_mut(),
        weights: null_mut(),
        squares: 7.0,
        deviation: 7.0,
        calls: 7,
    };
    let o = if b.get() < 20 { null_mut() } else { &raw mut f };
    let code = status(match b.get() % 8 {
        0..=3 => bk_fit(Some(curve), user, exact, places.as_ptr(), values.as_ptr(), m, x.as_mut_ptr(), n, &how, o),
        4..=5 => bk_least_squares(Some(table), user, exact, m, x.as_mut_ptr(), n, &how, o),
        6 => {
            let mut calls = 0;
            bk_root_system_slopes(Some(table), user, x.as_mut_ptr(), n, null_mut(), &mut calls)
        }
        _ => bk_fit(None, user, exact, places.as_ptr(), values.as_ptr(), m, x.as_mut_ptr(), n, null(), o),
    });
    if code != BK_OK {
        assert!(f.errors.is_null() && f.calls == 7);
        assert!(x.iter().zip(&before).all(|(a, b)| a.to_bits() == b.to_bits()));
    } else if !f.errors.is_null() {
        let mut i = BkArrayInfo { dtype: 0, ndim: 0, shape: [0; 64], len: 0, element_size: 0 };
        assert_eq!(bk_array_info(f.covariance, &mut i), BK_OK);
        assert_eq!(i.len, n * n);
    }
    assert_eq!(status(bk_fit_free(&mut f)), BK_OK);
    assert!(f.weights.is_null());
}

unsafe fn within(b: &mut Bytes) {
    let n = usize::from(b.get() % 4);
    let (low, high, by) = (numbers(b, n), numbers(b, n), numbers(b, n));
    let (mut s, mut c) = (Shape::new(b), Shape::new(b));
    let linear = [BkLinearCondition { by: by.as_ptr(), low: number(b), high: number(b) }; 2];
    let condition = BkCondition {
        f: if b.get() < 10 { None } else { Some(many) },
        user: (&raw mut c).cast(),
        with_slope: i32::from(b.get() % 2),
        low: number(b),
        high: number(b),
    };
    let limits = BkLimits {
        low: maybe(b, &low),
        high: maybe(b, &high),
        linear: linear.as_ptr(),
        n_linear: usize::from(b.get() % 3),
        conditions: &condition,
        n_conditions: usize::from(b.get() % 2),
    };
    let search = BkSearch { how: u32::from(b.get() % 9 / 4), tolerance: 0.0, most_calls: 300 };
    let (mut x, mut value, mut calls) = (numbers(b, n), 7.0, 7);
    let all = if b.get() < 30 { null() } else { &raw const limits };
    let (f, user, slope) = (Some(many as _), (&raw mut s).cast(), i32::from(b.get() % 2));
    let code = bk_minimize_within(f, user, slope, x.as_mut_ptr(), n, all, &search, &mut value, &mut calls);
    if status(code) != BK_OK {
        assert!(value == 7.0 && calls == 7);
    } else if !all.is_null() {
        assert!(limits.low.is_null() || x.iter().zip(&low).all(|(x, l)| x >= l));
        assert!(limits.high.is_null() || x.iter().zip(&high).all(|(x, h)| x <= h));
    }
}

unsafe fn equations(b: &mut Bytes) {
    let n = usize::from(b.get() % 5);
    let (mut s, mut e) = (Shape::new(b), Shape::new(b));
    let stops = i32::from(b.get() % 2);
    let event = BkEvent { of: Some(watch), user: (&raw mut e).cast(), way: u32::from(b.get() % 10 / 3), stops };
    let how = BkSolving {
        method: u32::from(b.get() % 10 / 3),
        within: if b.get() < 20 { number(b) } else { 1e-5 },
        least: 1e-7,
        longest: if b.get() < 60 { number(b).abs() } else { 0.0 },
        most_steps: 100,
        events: &event,
        n_events: usize::from(b.get() % 2),
        slopes: if b.get() < 128 { None } else { Some(change_slopes) },
    };
    let (start, from, to) = (numbers(b, n), number(b), number(b));
    let mut o = null_mut();
    let how = if b.get() < 30 { null() } else { &raw const how };
    if how.is_null() && n > 0 && s.kind % 8 > 1 {
        return; // (100,000 steps take a while)
    }
    let code = bk_ode_solve(Some(change), (&raw mut s).cast(), from, to, start.as_ptr(), n, how, &mut o);
    assert_eq!(status(code) == BK_OK, !o.is_null());
    let mut i = BkSolutionInfo { values: 0, times: 0, events: 0, stopped: 0, stiff: 0, calls: 0, end: 0.0 };
    let (mut times, mut values) = (null_mut(), null_mut());
    if o.is_null() {
        assert_ne!(status(bk_solution_info(o, &mut i)), BK_OK);
        assert_ne!(status(bk_solution_steps(o, &mut times, &mut values)), BK_OK);
        assert!(times.is_null() && values.is_null());
        return;
    }
    assert_eq!(bk_solution_info(o, &mut i), BK_OK);
    assert!(i.values == n && (i.stopped != 0 || i.end == to));
    assert_eq!(bk_solution_steps(o, &mut times, &mut values), BK_OK);
    assert_eq!(bk_array_free(times) + bk_array_free(values), BK_OK);
    let mut y = vec![7.0; n];
    assert_eq!(bk_solution_at(o, i.end, y.as_mut_ptr()), BK_OK);
    status(bk_solution_at(o, number(b), y.as_mut_ptr()));
    assert_ne!(status(bk_solution_at(o, f64::NAN, y.as_mut_ptr())), BK_OK);
    assert_eq!(bk_solution_at_all(o, [from, i.end].as_ptr(), 2, &mut values), BK_OK);
    bk_array_free(values);
    let (mut which, mut when) = (9, 0.0);
    for k in 0..i.events {
        assert_eq!(bk_solution_event(o, k, &mut which, &mut when, y.as_mut_ptr()), BK_OK);
        assert!(which == 0 && (from.min(i.end)..=from.max(i.end)).contains(&when));
    }
    assert_ne!(status(bk_solution_event(o, i.events, null_mut(), null_mut(), null_mut())), BK_OK);
    assert_eq!(bk_solution_free(o), BK_OK);
    assert_ne!(status(bk_solution_free(o)), BK_OK);
}

unsafe fn moving(b: &mut Bytes) {
    let n = usize::from(b.get() % 4);
    let (x, v, mut s) = (numbers(b, n), numbers(b, n), Shape::new(b));
    let odd = |b: &mut Bytes| if b.get() == 255 { usize::MAX } else { usize::from(b.get() % 60) };
    let (from, to, steps, keep) = (number(b), number(b), odd(b), odd(b));
    if steps == usize::MAX && keep > 1 << 20 {
        return; // (two rows, but steps without end)
    }
    let mut all = [null_mut(); 3];
    let [t, p, q] = all.each_mut().map(|a| &raw mut *a);
    let steps = if steps == usize::MAX && s.left == usize::MAX { 0 } else { steps };
    let (user, p0, v0) = ((&raw mut s).cast(), x.as_ptr(), v.as_ptr());
    let code = bk_motion(Some(change), user, from, to, p0, v0, n, steps, keep, t, p, q);
    for a in all {
        assert_eq!(status(code) == BK_OK, !a.is_null());
        bk_array_free(a);
    }
}
