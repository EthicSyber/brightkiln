//! Products of matrices, and the one place where `num` asks which processor it runs on.
//!
//! The same Rust code is compiled twice, once for the processor every build is for and once for AVX2, which most Intel and AMD processors
//! have; [`fast`] picks at run time. Neither has fused multiplication, which rounds in another way, and each element of a product is
//! summed in the same order whatever the size of the tiles and the number of threads. So all of them give the same bits.

use super::super::array::room;
use super::super::element::{Complex, Element, Number, Trouble};
use super::super::NumError;
use crate::imaging::Runner;
use std::ops::{Add, Mul, Sub};

/// `C + A B` or `C - A B`: `m` rows times `n` columns, with `k` numbers summed for each. Row `i` of `A` begins at `i * lda` in `a`, and so on.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Job<'a, T> {
    pub(crate) m: usize,
    pub(crate) k: usize,
    pub(crate) n: usize,
    pub(crate) a: &'a [T],
    pub(crate) lda: usize,
    pub(crate) b: &'a [T],
    pub(crate) ldb: usize,
    pub(crate) ldc: usize,
    pub(crate) minus: bool,
    pub(crate) how: How,
}

/// How a product is worked out; the result does not depend on it.
#[derive(Clone, Copy, Default)]
pub(crate) struct How {
    /// 0 for as many as there are processors.
    pub threads: usize,
    /// Without AVX2.
    pub plain: bool,
}

/// How many of `k` are summed before they go into `C`. (This does change last digits: it is the same everywhere.)
const DEPTH: usize = 256;
/// How many rows of `A` are packed at a time.
const ROWS: usize = 96;
/// The rows of a tile.
const TILE: usize = 6;
/// Products of fewer multiplications than this are done by one thread: starting others takes longer.
const ALONE: usize = 2_000_000;

/// Calls `f` as it is compiled for AVX2 if the processor has that.
#[inline(always)]
pub(in super::super) fn fast<R>(plain: bool, f: impl FnOnce() -> R) -> R {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2")]
        unsafe fn avx2<R>(f: impl FnOnce() -> R) -> R {
            f()
        }
        if !plain && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has AVX2, and that is all the function asks for.
            return unsafe { avx2(f) };
        }
    }
    let _ = plain;
    f()
}

/// Products of any numbers, a row at a time.
#[inline(always)]
pub(crate) fn rows<T: Number>(j: &Job<T>, c: &mut [T], t: &mut Trouble) {
    let mut trouble = *t;
    for i in 0..j.m {
        let c = &mut c[i * j.ldc..][..j.n];
        for (p, &a) in j.a[i * j.lda..][..j.k].iter().enumerate() {
            let b = &j.b[p * j.ldb..][..j.n];
            if j.minus {
                c.iter_mut().zip(b).for_each(|(c, &b)| *c = c.sub_or(a.mul_or(b, &mut trouble), &mut trouble));
            } else {
                c.iter_mut().zip(b).for_each(|(c, &b)| *c = c.add_or(a.mul_or(b, &mut trouble), &mut trouble));
            }
        }
    }
    *t = trouble;
}

/// One tile: the sums of `TILE` rows of packed `a` with `N` columns of packed `b`.
#[inline(always)]
fn tile<T: Copy + Default + Add<Output = T> + Mul<Output = T>, const N: usize>(
    a: &[[T; TILE]],
    b: &[[T; N]],
) -> [[T; N]; TILE] {
    let mut sum = [[T::default(); N]; TILE];
    for (a, b) in a.iter().zip(b) {
        for (sum, &a) in sum.iter_mut().zip(a) {
            for (s, &b) in sum.iter_mut().zip(b) {
                *s = *s + a * b;
            }
        }
    }
    sum
}

/// Rows `from..from + ROWS` of a product, with `b` packed.
#[inline(always)]
fn band<T, const N: usize>(
    j: &Job<T>,
    from: usize,
    depth: (usize, usize),
    packed: &[[T; N]],
    c: &mut [T],
    pack: &mut Vec<[T; TILE]>,
) where
    T: Element + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
{
    let (at, k) = depth;
    let m = ROWS.min(j.m - from);
    pack.clear();
    for i in (0..m).step_by(TILE) {
        let row = |r: usize| (i + r < m).then(|| &j.a[(from + i + r) * j.lda + at..][..k]);
        let rows: [_; TILE] = std::array::from_fn(row);
        pack.extend((0..k).map(|p| rows.map(|r| r.map_or(T::default(), |r| r[p]))));
    }
    for (jj, b) in packed.chunks_exact(k).enumerate() {
        let left = jj * N;
        let n = N.min(j.n - left);
        for (ii, a) in pack.chunks_exact(k).enumerate() {
            let sum = tile(a, b);
            for (r, sum) in sum.iter().enumerate().take(m - ii * TILE) {
                let c = &mut c[(ii * TILE + r) * j.ldc + left..][..n];
                if j.minus {
                    c.iter_mut().zip(sum).for_each(|(c, &s)| *c = *c - s);
                } else {
                    c.iter_mut().zip(sum).for_each(|(c, &s)| *c = *c + s);
                }
            }
        }
    }
}

/// Products of floating-point numbers, in tiles `N` wide.
pub(crate) fn tiles<T, const N: usize>(j: &Job<T>, c: &mut [T]) -> Result<(), NumError>
where
    T: Number + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
{
    let work = j.m.saturating_mul(j.n).saturating_mul(j.k);
    if work == 0 {
        return Ok(());
    }
    if j.m < 2 || j.n < N || work < 4096 {
        fast(j.how.plain, || rows(j, c, &mut Trouble::default()));
        return Ok(());
    }
    let threads = if work < ALONE { 1 } else { Runner::new(j.how.threads).threads() };
    let mut packed: Vec<[T; N]> = room(j.n.div_ceil(N) * j.k.min(DEPTH))?;
    for at in (0..j.k).step_by(DEPTH) {
        let k = DEPTH.min(j.k - at);
        packed.clear();
        for left in (0..j.n).step_by(N) {
            let n = N.min(j.n - left);
            packed.extend((at..at + k).map(|p| {
                let mut b = [T::default(); N];
                b[..n].copy_from_slice(&j.b[p * j.ldb + left..][..n]);
                b
            }));
        }
        let bands: Vec<&mut [T]> = c.chunks_mut(ROWS * j.ldc).take(j.m.div_ceil(ROWS)).collect();
        let done = Runner::new(threads).each(bands, |i, c| {
            let mut pack = Vec::with_capacity(ROWS.min(j.m).div_ceil(TILE) * k);
            fast(j.how.plain, || band(j, i * ROWS, (at, k), &packed, c, &mut pack));
            Ok(())
        });
        // (nothing in there fails)
        debug_assert!(done.is_ok());
    }
    Ok(())
}

/// Products of complex numbers, as four of real ones.
pub(crate) fn complex<T, const N: usize>(j: &Job<Complex<T>>, c: &mut [Complex<T>]) -> Result<(), NumError>
where
    T: Number + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
    Complex<T>: Number,
{
    if j.m.saturating_mul(j.n).saturating_mul(j.k) < 4096 {
        fast(j.how.plain, || rows(j, c, &mut Trouble::default()));
        return Ok(());
    }
    // (tight copies of the real and the imaginary parts)
    let split = |v: &[Complex<T>], m: usize, n: usize, ld: usize| -> Result<[Vec<T>; 2], NumError> {
        let (mut re, mut im) = (room(m * n)?, room(m * n)?);
        for row in (0..m).map(|i| &v[i * ld..][..n]) {
            re.extend(row.iter().map(|z| z.re));
            im.extend(row.iter().map(|z| z.im));
        }
        Ok([re, im])
    };
    let [ar, ai] = split(j.a, j.m, j.k, j.lda)?;
    let [br, bi] = split(j.b, j.k, j.n, j.ldb)?;
    let [mut cr, mut ci] = split(c, j.m, j.n, j.ldc)?;
    let part = |a: &[T], b: &[T], c: &mut [T], minus: bool| {
        let minus = minus != j.minus;
        tiles::<T, N>(&Job { m: j.m, k: j.k, n: j.n, a, lda: j.k, b, ldb: j.n, ldc: j.n, minus, how: j.how }, c)
    };
    part(&ar, &br, &mut cr, false)?;
    part(&ai, &bi, &mut cr, true)?;
    part(&ar, &bi, &mut ci, false)?;
    part(&ai, &br, &mut ci, false)?;
    for (i, (re, im)) in cr.chunks_exact(j.n).zip(ci.chunks_exact(j.n)).enumerate() {
        for (c, (&re, &im)) in c[i * j.ldc..].iter_mut().zip(re.iter().zip(im)) {
            *c = Complex::new(re, im);
        }
    }
    Ok(())
}
