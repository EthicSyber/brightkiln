//! The C API of `num`: random calls (`support/num_calls.rs`, `num_method_calls.rs`, `num_point_calls.rs`, `num_solve_calls.rs` and `num_sparse_calls.rs` there), and wrong handles, pointers and files.

use brightkiln::num::{math, special};
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

#[path = "support/num_calls.rs"]
mod calls;
#[path = "support/num_method_calls.rs"]
mod method_calls;
#[path = "support/num_point_calls.rs"]
mod point_calls;
#[path = "support/num_solve_calls.rs"]
mod solve_calls;
#[path = "support/num_sparse_calls.rs"]
mod sparse_calls;

/// (the handles are counted, so one test at a time)
static ONE: Mutex<()> = Mutex::new(());

fn alive() -> [usize; 9] {
    [
        bk_array_live_handles(),
        bk_buffer_live_handles(),
        bk_geometry_live_handles(),
        bk_random_live_handles(),
        bk_signal_live_handles(),
        bk_solution_live_handles(),
        bk_spline_live_handles(),
        bk_sparse_live_handles(),
        bk_tape_live_handles(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn random_calls(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = (bk_array_live_handles(), bk_buffer_live_handles());
        calls::run(&bytes);
        prop_assert_eq!((bk_array_live_handles(), bk_buffer_live_handles()), before);
    }

    #[test]
    fn random_calls_of_the_methods(bytes in prop::collection::vec(any::<u8>(), 0..700)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = alive();
        method_calls::run(&bytes);
        prop_assert_eq!(alive(), before);
    }

    #[test]
    fn random_calls_of_fits_and_equations(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = alive();
        solve_calls::run(&bytes);
        prop_assert_eq!(alive(), before);
    }

    #[test]
    fn random_calls_of_points_and_signals(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = alive();
        point_calls::run(&bytes);
        prop_assert_eq!(alive(), before);
    }

    #[test]
    fn random_calls_of_sparse_matrices(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = alive();
        sparse_calls::run(&bytes);
        prop_assert_eq!(alive(), before);
    }
}

#[test]
fn the_functions_are_the_librarys() {
    assert_eq!(bk_num_sin(1.0).to_bits(), math::sin(1.0).to_bits());
    assert_eq!(bk_num_ln_1p(0.1).to_bits(), math::ln_1p(0.1).to_bits());
    assert_eq!(bk_num_atan2(1.0, -2.0).to_bits(), math::atan2(1.0, -2.0).to_bits());
    assert_eq!(bk_num_gamma_q(3.0, 2.0).to_bits(), special::gamma_q(3.0, 2.0).to_bits());
    assert_eq!(bk_num_beta_inc(2.0, 3.0, 0.4).to_bits(), special::beta_inc(2.0, 3.0, 0.4).to_bits());
}

/// Each number of an operation does what its name says: `f(2, 3)` or `f(0.5)` in `f64`.
#[test]
fn the_numbers_of_operations() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let one = |v: f64| {
            let mut a = null_mut();
            assert_eq!(bk_array_full(BK_DTYPE_F64, null(), 0, (&raw const v).cast(), &mut a), BK_OK);
            a
        };
        let value = |a: *mut BkArray| {
            let (mut f, mut v) = (null_mut(), 0.0f64);
            assert_eq!(bk_array_cast(a, BK_DTYPE_F64, 0, &mut f), BK_OK);
            assert_eq!(bk_array_read(f, (&raw mut v).cast(), 8), BK_OK);
            assert_eq!((bk_array_free(a), bk_array_free(f)), (BK_OK, BK_OK));
            v
        };
        let (a, b, half) = (one(2.0), one(3.0), one(0.5));
        type Two = extern "C" fn(f64, f64) -> f64;
        let two: [(u32, Two); 7] = [
            (BK_ARRAY_POW, bk_num_pow),
            (BK_ARRAY_HYPOT, bk_num_hypot),
            (BK_ARRAY_ATAN2, bk_num_atan2),
            (BK_ARRAY_BETA, bk_num_beta),
            (BK_ARRAY_LN_BETA, bk_num_ln_beta),
            (BK_ARRAY_GAMMA_P, bk_num_gamma_p),
            (BK_ARRAY_GAMMA_Q, bk_num_gamma_q),
        ];
        for (op, f) in two {
            let mut out = null_mut();
            assert_eq!(bk_array_binary(op, a, b, &mut out), BK_OK);
            assert_eq!(value(out), f(2.0, 3.0), "{op}");
        }
        type One = extern "C" fn(f64) -> f64;
        let ones: [(u32, One); 28] = [
            (BK_ARRAY_EXP, bk_num_exp),
            (BK_ARRAY_EXP2, bk_num_exp2),
            (BK_ARRAY_EXP10, bk_num_exp10),
            (BK_ARRAY_EXP_M1, bk_num_exp_m1),
            (BK_ARRAY_LN, bk_num_ln),
            (BK_ARRAY_LOG2, bk_num_log2),
            (BK_ARRAY_LOG10, bk_num_log10),
            (BK_ARRAY_LN_1P, bk_num_ln_1p),
            (BK_ARRAY_CBRT, bk_num_cbrt),
            (BK_ARRAY_SIN, bk_num_sin),
            (BK_ARRAY_COS, bk_num_cos),
            (BK_ARRAY_TAN, bk_num_tan),
            (BK_ARRAY_SIN_PI, bk_num_sin_pi),
            (BK_ARRAY_COS_PI, bk_num_cos_pi),
            (BK_ARRAY_ATAN, bk_num_atan),
            (BK_ARRAY_ASIN, bk_num_asin),
            (BK_ARRAY_ACOS, bk_num_acos),
            (BK_ARRAY_SINH, bk_num_sinh),
            (BK_ARRAY_COSH, bk_num_cosh),
            (BK_ARRAY_TANH, bk_num_tanh),
            (BK_ARRAY_ASINH, bk_num_asinh),
            (BK_ARRAY_ATANH, bk_num_atanh),
            (BK_ARRAY_ERF, bk_num_erf),
            (BK_ARRAY_ERFC, bk_num_erfc),
            (BK_ARRAY_GAMMA, bk_num_gamma),
            (BK_ARRAY_LN_GAMMA, bk_num_ln_gamma),
            (BK_ARRAY_SQRT, root),
            (BK_ARRAY_FLOOR, zero),
        ];
        extern "C" fn root(x: f64) -> f64 {
            x.sqrt()
        }
        extern "C" fn zero(_: f64) -> f64 {
            0.0
        }
        for (op, f) in ones {
            let mut out = null_mut();
            assert_eq!(bk_array_unary(op, half, &mut out), BK_OK);
            assert_eq!(value(out), f(0.5), "{op}");
        }
        for a in [a, b, half] {
            assert_eq!(bk_array_free(a), BK_OK);
        }
    }
}

#[test]
fn wrong_handles_and_pointers() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let mut a = null_mut();
        assert_eq!(bk_array_eye(BK_DTYPE_I32, 2, &mut a), BK_OK);
        let mut b = null_mut();
        assert_eq!(bk_array_clone(null(), &mut b), BK_ERR_NULL);
        assert_eq!(bk_array_clone(12345 as *const BkArray, &mut b), BK_ERR_HANDLE);
        assert_eq!(bk_array_clone(a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_array_info(a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_array_read(a, null_mut(), 16), BK_ERR_NULL);
        assert_eq!(bk_array_new(BK_DTYPE_F64, null(), 2, null(), &mut b), BK_ERR_NULL);
        assert_eq!(bk_array_new(13, null(), 0, null(), &mut b), BK_ERR_INVALID);
        assert_eq!(bk_array_full(BK_DTYPE_F64, null(), 0, null(), &mut b), BK_ERR_NULL);
        let huge = [usize::MAX / 4, 3];
        assert_eq!(bk_array_new(BK_DTYPE_U8, huge.as_ptr(), 2, null(), &mut b), BK_ERR_LIMIT);
        assert_eq!(bk_array_binary(99, a, a, &mut b), BK_ERR_INVALID);
        assert_eq!(bk_array_unary(0, a, &mut b), BK_ERR_INVALID);
        assert_eq!(bk_array_reduce(212, a, null(), 0, &mut b), BK_ERR_INVALID);
        assert_eq!(bk_array_concat(null(), 1, 0, &mut b), BK_ERR_NULL);
        assert_eq!(bk_array_concat([null()].as_ptr(), 1, 0, &mut b), BK_ERR_NULL);
        // (the same array on both sides of a change)
        assert_eq!(bk_array_assign(a, null(), 0, a), BK_OK);
        let mut npz = null_mut();
        assert_eq!(bk_npz_from_bytes(b"PK".as_ptr(), 2, 0, &mut npz), BK_ERR_DECODE);
        assert_eq!(bk_npz_open(b"/none.npz".as_ptr().cast(), 9, 0, &mut npz), BK_ERR_IO);
        assert_eq!(bk_npy_load(b"/none.npy".as_ptr().cast(), 9, &mut b), BK_ERR_IO);
        let (mut p, mut n) = (null_mut(), 0);
        let list = [a.cast_const(), a];
        let names = [c"a".as_ptr(), c"a".as_ptr()];
        assert_eq!(bk_npz_write(names.as_ptr(), list.as_ptr(), 2, 0, &mut p, &mut n), BK_ERR_INVALID);
        let names = [c"\xFF".as_ptr(), null()];
        assert_eq!(bk_npz_write(names.as_ptr(), list.as_ptr(), 1, 0, &mut p, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_npz_write(names[1..].as_ptr(), list.as_ptr(), 1, 0, &mut p, &mut n), BK_ERR_NULL);
        assert!(b.is_null() && npz.is_null() && p.is_null());
        assert_eq!((bk_array_free(a), bk_array_free(a), bk_array_free(null_mut())), (BK_OK, BK_ERR_HANDLE, BK_OK));
        assert_eq!((bk_npz_free(null_mut()), bk_npz_free(a.cast())), (BK_OK, BK_ERR_HANDLE));
    }
}

/// The same for linear algebra and what else came with it: null for each pointer that is needed, and handles of another kind.
#[test]
fn wrong_handles_and_pointers_of_the_methods() {
    unsafe extern "C" fn f(x: f64, _: *mut std::os::raw::c_void) -> f64 {
        x - 0.5
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = alive();
    unsafe {
        let (mut a, mut b, mut n) = (null_mut(), null_mut(), 0.0);
        assert_eq!(bk_array_eye(BK_DTYPE_F64, 2, &mut a), BK_OK);
        assert_eq!(bk_linalg_solve(a, null(), &mut b), BK_ERR_NULL);
        assert_eq!(bk_linalg_solve(a, a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_linalg_det(a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_linalg_svd(a, 0, null_mut(), null_mut(), null_mut()), BK_OK); // (nothing wanted)
        assert_eq!(bk_linalg_norm(a, 99, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_fft_axis(9, a, 0, 0, &mut b), BK_ERR_INVALID);
        assert_eq!(bk_fft_axes(BK_FFT_FORWARD, a, [2usize; 3].as_ptr(), null(), 3, &mut b), BK_ERR_INVALID);
        assert_eq!(bk_stats_anova(null(), 2, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_stats_describe(a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_stats_regression(a, a, 1, null_mut()), BK_ERR_NULL);

        let normal = BkDistribution { kind: BK_DIST_NORMAL, a: 0.0, b: 1.0 };
        assert_eq!(bk_dist_at(null(), BK_DIST_CDF, 0.0, &mut n), BK_ERR_NULL);
        assert_eq!(bk_dist_at(&normal, 5, 0.0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_dist_at(&BkDistribution { kind: 10, ..normal }, 0, 0.0, &mut n), BK_ERR_INVALID);
        let mut g = null_mut();
        assert_eq!(bk_random_new(1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_random_new(1, &mut g), BK_OK);
        assert_eq!(bk_random_fraction(null_mut(), &mut n), BK_ERR_NULL);
        assert_eq!(bk_random_fraction(a.cast(), &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_random_draw(g, null(), &mut n), BK_ERR_NULL);
        assert_eq!(bk_random_from_state(null(), &mut g), BK_ERR_NULL);
        assert_eq!((bk_random_free(g), bk_random_free(g)), (BK_OK, BK_ERR_HANDLE));

        let mut found = BkFound { x: 0.0, value: 0.0, calls: 0 };
        assert_eq!(bk_root(None, null_mut(), 0.0, 1.0, &mut found), BK_ERR_NULL);
        assert_eq!(bk_root(Some(f), null_mut(), 0.0, 1.0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_root(Some(f), null_mut(), 0.0, 1.0, &mut found), BK_OK);
        assert_eq!(found.x, 0.5);
        assert_eq!(bk_quad(Some(f), null_mut(), 0.0, 1.0, 0.0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_minimize(None, null_mut(), 0, &mut n, 1, null(), null_mut(), null_mut()), BK_ERR_NULL);

        let (mut s, mut p) = (null_mut(), null_mut());
        assert_eq!(bk_spline_monotone(a, a, &mut s), BK_ERR_INVALID);
        assert_eq!(bk_spline_at(null(), 0, 0.0, &mut n), BK_ERR_NULL);
        assert_eq!(bk_spline_at(a.cast(), 0, 0.0, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_bezier_new(null(), 1, 2, &mut p), BK_ERR_NULL);
        assert_eq!(bk_bezier_new([0.0; 8].as_ptr(), usize::MAX / 4, 2, &mut p), BK_ERR_INVALID);
        assert_eq!(bk_bezier_new([0.0; 8].as_ptr(), 1, 4, &mut p), BK_ERR_INVALID);
        assert_eq!(bk_bezier_length(a.cast(), &mut n), BK_ERR_HANDLE);
        assert!(b.is_null() && s.is_null() && p.is_null());
        assert_eq!(bk_array_free(a), BK_OK);
    }
    assert_eq!(alive(), before);
}
