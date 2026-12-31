//! The C API of `num`: random calls (`support/num_calls.rs`), and wrong handles, pointers and files.

use brightkiln::num::{math, special};
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

#[path = "support/num_calls.rs"]
mod calls;

/// (the handles are counted, so one test at a time)
static ONE: Mutex<()> = Mutex::new(());

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn random_calls(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = (bk_array_live_handles(), bk_buffer_live_handles());
        calls::run(&bytes);
        prop_assert_eq!((bk_array_live_handles(), bk_buffer_live_handles()), before);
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
