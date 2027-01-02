//! The C API of `num::geometry` and `num::signal`, driven by bytes as in `num_calls.rs`: a pool of arrays in the shapes that the calls want, or not, and everything that is made from them. Nothing may panic, a call that fails
//! must leave its outputs alone, and nothing may be left alive. `tests/ffi_num.rs` and the fuzz target `num_ffi_calls` share it.

use super::calls::{status, Bytes};
use brightkiln::*;
use std::ptr::{null, null_mut};

/// A number, now and then a strange one.
fn number(b: &mut Bytes) -> f64 {
    match b.get() {
        255 => f64::NAN,
        254 => f64::INFINITY,
        253 => 1e300,
        252 => 5e-324,
        251 => 0.0,
        b => f64::from(b as i8) / 16.0,
    }
}

fn many(b: &mut Bytes) -> usize {
    match b.get() {
        255 => usize::MAX,
        254 => 1 << 45,
        b => usize::from(b % 40),
    }
}

unsafe fn array(b: &mut Bytes) -> *mut BkArray {
    let n = usize::from(b.get() % 24);
    let (shape, dims): ([usize; 2], usize) = match b.get() % 8 {
        0 => ([n, 0], 1),
        1 | 2 | 7 => ([n, 2], 2),
        3 => ([n, 3], 2),
        4 => ([2, 2], 2),
        5 => ([1, 1], 2),
        _ => ([n / 4, 5], 2),
    };
    let len = shape[..dims].iter().product::<usize>();
    let (small, whole) = (b.get().is_multiple_of(2), b.get().is_multiple_of(4));
    let v: Vec<f64> = (0..len)
        .map(|_| {
            if whole {
                f64::from(b.get() % 8)
            } else if small {
                f64::from(b.get() % 9) * 0.5
            } else {
                number(b)
            }
        })
        .collect();
    let (mut a, mut c) = (null_mut(), null_mut());
    assert_eq!(bk_array_new(BK_DTYPE_F64, shape.as_ptr(), dims, v.as_ptr().cast(), &mut a), BK_OK);
    if !whole && b.get() > 20 {
        return a;
    }
    let to = if whole { BK_DTYPE_I64 } else { u32::from(b.get() % 14) };
    if status(bk_array_cast(a, to, 1, &mut c)) != BK_OK {
        return a;
    }
    bk_array_free(a);
    c
}

/// Runs a call that gives `N` arrays, all of them or none, which are then looked at no further.
fn all<const N: usize>(f: impl FnOnce([*mut *mut BkArray; N]) -> i32) -> bool {
    let mut made = [null_mut(); N];
    let good = status(f(made.each_mut().map(|a| &raw mut *a))) == BK_OK;
    for a in made {
        assert_eq!(good, !a.is_null());
        // SAFETY: a call made it, or it is null.
        unsafe { bk_array_free(a) };
    }
    good
}

pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
    unsafe {
        let mut pool: Vec<*mut BkArray> = vec![null_mut()];
        for _ in 0..6 {
            let a = array(&mut b);
            pool.push(a);
        }
        for _ in 0..12 {
            if b.0.is_empty() {
                break;
            }
            if b.get().is_multiple_of(2) {
                points(&mut b, &pool);
            } else {
                signals(&mut b, &pool);
            }
        }
        for a in pool {
            bk_array_free(a);
        }
    }
}

unsafe fn points(b: &mut Bytes, pool: &[*mut BkArray]) {
    let any = |b: &mut Bytes| pool[usize::from(b.get()) % pool.len()].cast_const();
    let (a, c, d, e) = (any(b), any(b), any(b), any(b));
    let spot: Vec<f64> = (0..12).map(|_| number(b)).collect();
    let p = spot.as_ptr();
    match b.get() % 14 {
        0 => {
            let mut r = 7;
            let good = status(match b.get() % 4 {
                0 => bk_geometry_turn(p, p.add(2), p.add(4), &mut r),
                1 => bk_geometry_side(p, p.add(3), p.add(6), p.add(9), &mut r),
                2 => bk_geometry_in_circle(p, p.add(2), p.add(4), p.add(6), &mut r),
                _ => bk_geometry_turn(p, null(), p, &mut r),
            }) == BK_OK;
            assert!(if good { (-1..=1).contains(&r) } else { r == 7 });
        }
        1 => drop(all(|[o]| bk_geometry_hull(a, o))),
        2 => {
            let (mut volume, mut area) = (-1.0, -1.0);
            let good = all(|[o, f, n, t]| bk_geometry_hull_3(a, o, f, n, t, &mut volume, &mut area));
            assert!(good || volume == -1.0 && area == -1.0);
        }
        3 => {
            let mut g = null_mut();
            bk_random_new(3, &mut g);
            let dims = usize::from(b.get() % 5);
            let (low, high) = ([0.0; 4], [f64::from(b.get() % 8); 4]);
            let apart = if b.get() < 20 { -number(b).abs() } else { 0.5 + f64::from(b.get()) / 64.0 };
            all(|[o]| bk_geometry_scatter(g, low.as_ptr(), high.as_ptr(), dims, apart, o));
            bk_random_free(g);
        }
        4 | 5 => {
            let mut n = null_mut();
            let good = status(bk_neighbours_new(a, &mut n)) == BK_OK;
            assert_eq!(good, !n.is_null());
            let k = many(b);
            all(|[w, f]| bk_neighbours_nearest(n, c, k, w, f));
            all(|[k, w, f]| bk_neighbours_within(n, c, p.read(), k, w, f));
            all(|[o]| bk_neighbours_pairs(n, p.add(1).read(), o));
            assert_eq!(status(bk_neighbours_free(n)), BK_OK);
            assert!(!good || status(bk_neighbours_free(n)) != BK_OK);
        }
        6 | 7 => {
            let mut t = null_mut();
            let good = status(bk_triangulation_new(a, if b.get() < 160 { null() } else { c }, &mut t)) == BK_OK;
            assert_eq!(good, !t.is_null());
            assert_eq!(all(|[t3, o, e]| bk_triangulation_arrays(t, t3, o, e)), good);
            all(|[w, s]| bk_triangulation_find(t, d, w, s));
            assert_eq!(status(bk_triangulation_free(t)), BK_OK);
        }
        8 => drop(all(|[o, n]| bk_geometry_voronoi(a, p, p.add(2), o, n))),
        9 => drop(all(|[o, n, k]| bk_geometry_contours(a, c, d, p.read(), o, n, k))),
        10 | 11 => {
            // outlines of a, whole ones mostly: the counts are made to fit
            let mut i = BkArrayInfo { dtype: 0, ndim: 0, shape: [0; 64], len: 0, element_size: 0 };
            if bk_array_info(a, &mut i) != BK_OK {
                return;
            }
            let rows = i.shape[0] as i64;
            let first = i64::from(b.get() % 9).min(rows);
            let (counts, two, mut n) = ([first, rows - first], 2, null_mut());
            assert_eq!(bk_array_new(BK_DTYPE_I64, &two, 1, counts.as_ptr().cast(), &mut n), BK_OK);
            let k = u32::from(b.get() % 5);
            all(|[o, m]| bk_geometry_combine(a, n, c, d, k, o, m));
            all(|[o, m]| bk_geometry_combine(a, n, a, n, k, o, m));
            all(|[o, m]| bk_geometry_untangle(a, n, k, o, m));
            all(|[o, m]| bk_geometry_grow(a, n, p.read(), k, o, m));
            all(|[o]| bk_geometry_triangulate_outlines(a, n, o));
            all(|[o]| bk_geometry_inside(a, n, e, o));
            let mut area = 0.0;
            status(bk_geometry_area(a, n, &mut area));
            bk_array_free(n);
        }
        _ => {
            let mut s = null_mut();
            let good = status(bk_scattered_new(a, c, i32::from(b.get() % 2), &mut s)) == BK_OK;
            assert_eq!(good, !s.is_null());
            all(|[o]| bk_scattered_at(s, d, o));
            all(|[o]| bk_scattered_grid(s, d, e, o));
            assert_eq!(status(bk_scattered_free(s)), BK_OK);
        }
    }
}

unsafe fn signals(b: &mut Bytes, pool: &[*mut BkArray]) {
    let any = |b: &mut Bytes| pool[usize::from(b.get()) % pool.len()].cast_const();
    let (a, c, d, e) = (any(b), any(b), any(b), any(b));
    let (x, y, z) = (number(b), number(b), number(b));
    let taper = BkTaper { kind: u32::from(b.get() % 11), number: x };
    let p = BkPieces { length: many(b), step: many(b), taper };
    match b.get() % 8 {
        0 | 1 => filters(b, a, c),
        2 => drop(all(|[o]| bk_signal_taper(taper.kind, x, p.length, i32::from(b.get() % 2), o))),
        3 => {
            all(|[f, o]| bk_signal_power_spectrum(a, 10.0, &p, f, o));
            all(|[f, t, o]| bk_signal_spectrogram(a, y, &p, f, t, o));
        }
        4 => {
            let mut s = null_mut();
            let good = status(bk_signal_stft(a, &p, &mut s)) == BK_OK;
            assert_eq!(good, !s.is_null());
            all(|[o]| bk_signal_istft(if b.get() < 20 { c } else { s }, &p, many(b), o));
            bk_array_free(s);
        }
        5 => drop(all(|[w, r]| bk_signal_peaks(a, x, y, z, many(b), w, r))),
        6 => drop(all(|[o]| bk_signal_smooth(a, many(b), usize::from(b.get() % 6), usize::from(b.get() % 4), x, o))),
        _ => {
            let (mut k, mut again) = (null_mut(), null_mut());
            let dims = if b.get() > 250 { many(b) } else { usize::from(b.get() % 3) };
            let good = status(match b.get() % 3 {
                0 => bk_kalman_new(a, c, d, e, &mut k),
                _ => bk_kalman_motion(dims, 0.5 + x.abs(), y.abs(), z.abs(), &mut k),
            }) == BK_OK;
            assert_eq!(good, !k.is_null());
            let seen = [x, y, z];
            status(bk_kalman_predict(k));
            status(bk_kalman_update(k, seen.as_ptr(), usize::from(b.get() % 4)));
            status(bk_kalman_start(k, seen.as_ptr(), usize::from(b.get() % 4), c));
            assert_eq!(status(bk_kalman_clone(k, &mut again)) == BK_OK, good);
            let mut likely = 7.0;
            assert_eq!(all(|[s, p]| bk_kalman_state(again, s, p, &mut likely)), good);
            all(|[s, p]| bk_kalman_follow(k, a, i32::from(b.get() % 2), s, p, null_mut()));
            assert_eq!(bk_kalman_free(k) | bk_kalman_free(again), BK_OK);
        }
    }
}

unsafe fn filters(b: &mut Bytes, a: *const BkArray, c: *const BkArray) {
    let (mut f, mut r) = (null_mut(), null_mut());
    let edge = |b: &mut Bytes| if b.get() < 20 { number(b) } else { f64::from(b.get()) / 512.0 };
    let (low, high, band, db) = (edge(b), edge(b), u32::from(b.get() % 5), number(b));
    let v: Vec<f64> = (0..12).map(|_| number(b)).collect();
    let taper = BkTaper { kind: u32::from(b.get() % 11), number: number(b) };
    let good = status(match b.get() % 8 {
        0 => bk_filter_notch(low, db, 1.0, &mut f),
        1 | 2 => bk_filter_weights(many(b), band, low, high, 1.0, if b.get() < 99 { null() } else { &taper }, &mut f),
        3 => bk_filter_ratio(v.as_ptr(), usize::from(b.get() % 7), v.as_ptr().add(6), usize::from(b.get() % 7), &mut f),
        4 => bk_filter_from_sections(v.as_ptr(), usize::from(b.get() % 3), &mut f),
        _ => bk_filter_new(u32::from(b.get() % 4), usize::from(b.get() % 9), db.abs(), band, low, high, 1.0, &mut f),
    }) == BK_OK;
    assert_eq!(good, !f.is_null());
    let mut stable = 7;
    assert_eq!(all(|[s, b, a]| bk_filter_parts(f, s, b, a, &mut stable)), good);
    all(|[o]| bk_filter_response(f, a, 1.0, o));
    all(|[o]| bk_filter_apply(f, a, 0, o));
    all(|[o]| bk_filter_apply(f, c, 1, o));
    assert_eq!(status(bk_running_filter_new(f, &mut r)) == BK_OK, good);
    let mut x = [1.0, 2.0, 3.0];
    status(bk_running_filter_settle(r, number(b)));
    let at = x.as_mut_ptr();
    assert_eq!(status(bk_running_filter_push(r, at, 3, at)) == BK_OK, good);
    assert_eq!(bk_filter_free(f) | bk_running_filter_free(r), BK_OK);
}
