//! The C API of `num::sparse`, driven by bytes as in `num_calls.rs`: a few lists, a pool of matrices and factors, some of them freed or none, and every call with numbers from the next
//! bytes. Nothing may panic, a call that fails must leave its outputs alone, and nothing may be left alive. `tests/ffi_num.rs` and the fuzz target `num_ffi_calls` share it.

use super::calls::{status, Bytes};
use brightkiln::*;
use std::ptr::{null, null_mut};

/// The most rows, columns and stored numbers of a matrix that the program goes on with.
const MOST: usize = 60;

struct Pool {
    lists: Vec<*mut BkArray>,
    matrices: Vec<*mut BkSparse>,
    factors: Vec<*mut BkSparseFactors>,
}

fn pick<T>(b: &mut Bytes, from: &[*mut T]) -> *mut T {
    from[usize::from(b.get()) % from.len()]
}

/// A list or a table of numbers of any type; places mostly fit.
unsafe fn list(b: &mut Bytes, n: usize, whole: bool) -> *mut BkArray {
    let v: Vec<f64> = (0..n)
        .map(|_| match b.get() {
            255 if !whole => f64::NAN,
            254 if !whole => 1e300,
            253 => -1.0,
            b if whole => f64::from(b % 7),
            b => f64::from(b as i8) / 8.0,
        })
        .collect();
    let (mut a, mut c) = (null_mut(), null_mut());
    let (shape, dims) = if n == 12 { ([6, 2], 2) } else { ([n, 0], 1) };
    assert_eq!(bk_array_new(BK_DTYPE_F64, shape.as_ptr(), dims, v.as_ptr().cast(), &mut a), BK_OK);
    let to = if whole { BK_DTYPE_I64 } else { u32::from(b.get() % 14) };
    if status(bk_array_cast(a, to, 1, &mut c)) != BK_OK {
        return a;
    }
    status(bk_array_free(a));
    c
}

/// Takes what a call made, if it is not too large to go on with; a call that failed must not have made anything.
unsafe fn keep(code: i32, made: *mut BkSparse, pool: &mut Pool) {
    assert_eq!(status(code) == BK_OK, !made.is_null());
    if made.is_null() {
        return;
    }
    let mut i = BkSparseInfo { dtype: 0, rows: 0, columns: 0, stored: 0 };
    assert_eq!(bk_sparse_info(made, &mut i), BK_OK);
    if i.rows.max(i.columns).max(i.stored) > MOST {
        assert_eq!(bk_sparse_free(made), BK_OK);
    } else {
        pool.matrices.push(made);
    }
}

/// The same for an array, which is only looked at.
unsafe fn look(code: i32, made: *mut BkArray) {
    assert_eq!(status(code) == BK_OK, !made.is_null());
    status(bk_array_free(made));
}

pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    let mut pool = Pool { lists: vec![null_mut()], matrices: vec![null_mut()], factors: vec![null_mut()] };
    // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
    unsafe {
        // lists of places and numbers (one of each length that the matrices have, and a table)
        for (n, whole) in [(9, true), (9, true), (9, false), (6, false), (12, false), (1, false), (7, true)] {
            let a = list(&mut b, n, whole);
            pool.lists.push(a);
        }
        let l = pool.lists.clone();
        // a square, which is heavy on its diagonal, and one that is not
        let mut a = null_mut();
        let code = bk_sparse_from_triplets(6, 6, l[1], l[2], l[3], &mut a);
        keep(code, a, &mut pool);
        for _ in 0..30 {
            if b.0.is_empty() {
                break;
            }
            step(&mut b, &mut pool);
        }
        for a in pool.lists {
            status(bk_array_free(a));
        }
        for a in pool.matrices {
            status(bk_sparse_free(a));
        }
        for a in pool.factors {
            status(bk_sparse_factors_free(a));
        }
    }
}

unsafe fn step(b: &mut Bytes, pool: &mut Pool) {
    let (x, y) = (pick(b, &pool.matrices), pick(b, &pool.matrices));
    let (v, w) = (pick(b, &pool.lists), pick(b, &pool.lists));
    let (mut a, mut out) = (null_mut(), null_mut());
    let (m, n) = (usize::from(b.get() % 9), usize::from(b.get() % 9));
    let kind = b.get() % 40;
    match kind {
        0 | 1 => {
            let code = bk_sparse_from_triplets(m, n, v, w, pick(b, &pool.lists), &mut a);
            keep(code, a, pool);
        }
        2 => {
            let huge = if b.get() < 128 { usize::MAX } else { m };
            let code = bk_sparse_from_parts(huge, n, v, w, pick(b, &pool.lists), &mut a);
            keep(code, a, pool);
        }
        3 | 4 => {
            let which = [b.place(), b.place()];
            let lists = [v.cast_const(), w.cast_const()];
            let code = bk_sparse_from_diagonals(m, n, which.as_ptr(), lists.as_ptr(), usize::from(b.get() % 3), &mut a);
            keep(code, a, pool);
        }
        5 | 6 => {
            let blocks = [x.cast_const(), y, pick(b, &pool.matrices), pick(b, &pool.matrices)];
            let (high, wide) = [(2, 2), (1, 4), (4, 1), (1, 1), (0, 3)][usize::from(b.get() % 5)];
            let code = bk_sparse_from_blocks(blocks.as_ptr(), high, wide, &mut a);
            keep(code, a, pool);
        }
        7 => {
            let code = bk_sparse_from_array(v, &mut a);
            keep(code, a, pool);
        }
        8 => look(bk_sparse_to_array(x, &mut out), out),
        9 => {
            let code = bk_sparse_free(x);
            status(code);
        }
        10 => {
            let (mut starts, mut places, mut values) = (null_mut(), null_mut(), null_mut());
            let code = status(bk_sparse_parts(x, &mut starts, &mut places, &mut values));
            let mut i = BkSparseInfo { dtype: 0, rows: 0, columns: 0, stored: 0 };
            assert_eq!(status(bk_sparse_info(x, &mut i)), code);
            if code == BK_OK {
                // from its parts it is the same
                assert_eq!(bk_sparse_from_parts(i.rows, i.columns, starts, places, values, &mut a), BK_OK);
                let (mut p, mut q) = (null_mut(), null_mut());
                assert_eq!([bk_sparse_to_array(a, &mut p), bk_sparse_to_array(x, &mut q)], [BK_OK; 2]);
                let mut count = 0;
                assert_eq!(bk_sparse_info(a, &mut i), BK_OK);
                count += i.stored;
                assert!(count <= MOST);
                [p, q, starts, places, values].into_iter().for_each(|a| assert_eq!(bk_array_free(a), BK_OK));
                keep(BK_OK, a, pool);
            }
        }
        11 => {
            let (mut re, mut im) = (0.5, 0.5);
            let code = status(bk_sparse_get(x, m, n, &mut re, if kind < 20 { &mut im } else { null_mut() }));
            assert!(code == BK_OK || (re, im) == (0.5, 0.5));
        }
        12 => look(bk_sparse_diagonal(x, &mut out), out),
        13 => {
            let code = bk_sparse_cast(x, u32::from(b.get() % 14), &mut a);
            keep(code, a, pool);
        }
        14 => {
            let code = bk_sparse_prune(x, &mut a);
            keep(code, a, pool);
        }
        15 => {
            let code = bk_sparse_transpose(x, &mut a);
            keep(code, a, pool);
        }
        16..=21 => {
            let f = [
                bk_sparse_add,
                bk_sparse_sub,
                bk_sparse_mul,
                bk_sparse_matmul_sparse,
                bk_sparse_kronecker,
                bk_sparse_add,
            ];
            let code = f[usize::from(kind) - 16](x, y, &mut a);
            keep(code, a, pool);
        }
        22 => {
            let code = bk_sparse_scale(x, v, i32::from(b.get() % 2), &mut a);
            keep(code, a, pool);
        }
        23 => look(bk_sparse_matmul(x, v, &mut out), out),
        24 => {
            let code = bk_sparse_select(x, v, w, &mut a);
            keep(code, a, pool);
        }
        25 | 26 => {
            let (mut data, mut len) = (null_mut(), 0);
            if status(bk_sparse_write(x, i32::from(b.get() % 2), &mut data, &mut len)) == BK_OK {
                let mut bytes = std::slice::from_raw_parts(data, len).to_vec();
                assert_eq!(bk_buffer_free(data, len), BK_OK);
                let whole = b.get() < 128;
                if !whole {
                    let at = usize::from(b.get()) * 7 % bytes.len();
                    bytes[at] = b.get();
                }
                let most = if b.get() < 20 { 64 } else { 1 << 20 };
                let code = bk_sparse_read(bytes.as_ptr(), bytes.len(), most, &mut a);
                assert!(code == BK_OK || !whole || most == 64);
                keep(code, a, pool);
            }
        }
        27..=33 => {
            let how = BkSteps {
                tolerance: [0.0, 1e-4, 1e-12, -1.0, f64::NAN][usize::from(b.get() % 5)],
                most: usize::from(b.get() % 50),
                help: u32::from(b.get() % 4),
                restart: usize::from(b.get() % 8),
            };
            let how = if b.get() < 20 { null() } else { &raw const how };
            let mut s = BkSolved { steps: 77, residual: 0.5 };
            let f = [bk_sparse_conjugate_gradients, bk_sparse_gmres, bk_sparse_bicgstab];
            let code = if kind < 30 {
                f[usize::from(kind) - 27](x, v, w, how, &mut out, &mut s)
            } else {
                bk_sparse_least_squares(x, v, f64::from(b.get() % 3) - 1.0, w, how, &mut out, &mut s)
            };
            assert!(code == BK_OK || (s.steps, s.residual) == (77, 0.5));
            look(code, out);
        }
        34 => look(bk_sparse_solve(x, v, &mut out), out),
        35 | 36 => {
            let mut f = null_mut();
            let code = status(if kind == 35 { bk_sparse_lu(x, &mut f) } else { bk_sparse_cholesky(x, &mut f) });
            assert_eq!(code == BK_OK, !f.is_null());
            if code == BK_OK {
                pool.factors.push(f);
            }
        }
        37 => look(bk_sparse_factors_solve(pick(b, &pool.factors), v, &mut out), out),
        38 => {
            let f = pick(b, &pool.factors);
            let (mut lower, mut upper, mut rows, mut columns) = (null_mut(), null_mut(), null_mut(), null_mut());
            let code = bk_sparse_factors_parts(f, &mut lower, &mut upper, &mut rows, &mut columns);
            look(code, rows);
            look(code, columns);
            keep(code, lower, pool);
            keep(code, upper, pool);
            let (mut sign, mut ln, mut stored) = (null_mut(), 0.0, 0);
            look(bk_sparse_factors_ln_det(f, &mut sign, &mut ln, &mut stored), sign);
        }
        _ => {
            if !pool.factors.is_empty() {
                status(bk_sparse_factors_free(pick(b, &pool.factors)));
            }
            // without a place for the result there is an error, and nothing is made
            assert!(status(bk_sparse_transpose(x, null_mut())) < 0);
            assert!(status(bk_sparse_lu(x, null_mut())) < 0);
            assert!(status(bk_sparse_gmres(x, v, null(), null(), null_mut(), null_mut())) < 0);
        }
    }
}
