//! The C API of `num`, driven by bytes: each picks a call on a small pool of arrays, some of them freed, with numbers from the next bytes.
//! Nothing may panic, every status must be one the header knows, a call that fails must leave its output alone, and nothing may be left alive.
//! `tests/ffi_num.rs` and the fuzz target `num_ffi_calls` share it.

use brightkiln::*;
use std::os::raw::c_void;
use std::ptr::{null, null_mut};

pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn get(&mut self) -> u8 {
        let (&b, rest) = self.0.split_first().unwrap_or((&0, &[]));
        self.0 = rest;
        b
    }
    pub fn chunk(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n.min(self.0.len()));
        self.0 = b;
        a
    }
    /// A small number, or now and then a hostile one.
    pub fn place(&mut self) -> i64 {
        match self.get() {
            255 => i64::MAX,
            254 => i64::MIN,
            253 => 1 << 40,
            b => i64::from(b % 11) - 5,
        }
    }
    pub fn places(&mut self) -> Vec<i64> {
        (0..self.get() % 5).map(|_| self.place()).collect()
    }
}

pub fn status(code: i32) -> i32 {
    assert!((BK_ERR_CANCELLED..=1).contains(&code) && code != BK_ERR_PANIC, "{code}");
    code
}

fn grab(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Vec<u8> {
    let (mut small, mut n) = ([0; 3], 0);
    if status(f(small.as_mut_ptr(), 3, &mut n)) < 0 {
        return Vec::new();
    }
    let (mut buf, mut again) = (vec![0; n], 0);
    status(f(buf.as_mut_ptr(), n, &mut again));
    assert_eq!(n, again);
    std::str::from_utf8(&buf).unwrap();
    buf
}

/// How large an array the program goes on with. (Three of these shapes matched can be its third power.)
pub const MOST: usize = 300;

/// The elements of a shape, each 0 in it taken as 1: the sums along that axis are as many.
pub fn size(shape: &[usize]) -> usize {
    shape.iter().fold(1, |n: usize, &d| n.saturating_mul(d.max(1)))
}

/// Runs the program that `data` describes.
pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    let mut pool: Vec<*mut BkArray> = vec![null_mut()];
    for _ in 0..40 {
        if b.0.is_empty() {
            break;
        }
        // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
        unsafe { step(&mut b, &mut pool) };
    }
    for a in pool {
        // (0, or an error for one that is freed)
        status(unsafe { bk_array_free(a) });
    }
}

unsafe fn step(b: &mut Bytes, pool: &mut Vec<*mut BkArray>) {
    let (what, which) = (b.get(), b.get() as usize);
    let a = pool[which % pool.len()];
    let c = pool[(which / 16) % pool.len()];
    let (mut new, mut second) = (null_mut(), null_mut());
    let o: *mut *mut BkArray = &mut new;
    let code = match what % 40 {
        0..=3 => {
            let shape: Vec<usize> = (0..b.get() % 4).map(|_| usize::from(b.get() % 5)).collect();
            let kind = u32::from(b.get() % 14);
            let bytes = shape.iter().product::<usize>() * 16;
            let mut data = b.chunk(bytes).to_vec();
            data.resize(bytes, 1);
            bk_array_new(kind, shape.as_ptr(), shape.len(), data.as_ptr().cast(), o)
        }
        4 => {
            let shape = b.places().iter().map(|&n| n as usize).collect::<Vec<_>>();
            // (few elements, or more than there can be: not a number that the system might really give memory for)
            let all = size(&shape);
            if all > MOST && all <= isize::MAX as usize {
                return;
            }
            bk_array_new(which as u32 % 14, shape.as_ptr(), shape.len(), null(), o)
        }
        5 => {
            let v: Vec<u8> = b.chunk(48).iter().copied().chain([0; 48]).collect();
            // (small types only, whose ranges are not long)
            let p = v.as_ptr();
            bk_array_arange(which as u32 % 3, p.cast(), p.add(16).cast(), p.add(32).cast(), o)
        }
        6 => bk_array_linspace(9 + which as u32 % 3, f64::from(b.get()), -3.0, usize::from(b.get()), o),
        7 => bk_array_cast(a, which as u32 % 14, i32::from(b.get() % 2), o),
        8..=11 => bk_array_binary(u32::from(b.get() % 28), a, c, o),
        12..=14 => bk_array_unary(100 + u32::from(b.get() % 43), a, o),
        15 | 16 => {
            let axis = b.place();
            let axis = if b.get().is_multiple_of(3) { null() } else { &axis };
            bk_array_reduce(200 + u32::from(b.get() % 13), a, axis, which % 3, o)
        }
        17 => bk_array_running(a, i32::from(b.get() % 2), b.place(), o),
        18 => bk_array_sort(a, b.place(), o),
        19 => bk_array_argsort(a, b.place(), o),
        20 => bk_array_unique(a, o, if which % 2 == 0 { null_mut() } else { &mut second }),
        21 => bk_array_search_sorted(a, c, i32::from(b.get() % 2), o),
        22 => bk_array_close(a, c, 0.1, f64::from(b.get()), o),
        23 => {
            let s = b.places();
            bk_array_reshape(a, s.as_ptr(), s.len(), o)
        }
        24 => {
            let s = b.places();
            bk_array_permute(a, if s.is_empty() { null() } else { s.as_ptr() }, s.len(), o)
        }
        25 => bk_array_swap_axes(a, b.place(), b.place(), o),
        26 => bk_array_flip(a, b.place(), o),
        27 => bk_array_roll(a, b.place(), b.place(), o),
        28 => bk_array_insert_axis(a, b.place(), o),
        29 => {
            let axis = b.place();
            bk_array_remove_axis(a, if which % 2 == 0 { null() } else { &axis }, o)
        }
        30 => bk_array_diagonal(a, b.place(), o),
        31 => {
            let list = [a, c, a].map(|p| p as *const BkArray);
            let (n, axis) = (which % 4, b.place());
            if which % 2 == 0 {
                bk_array_stack(list.as_ptr(), n, axis, o)
            } else {
                bk_array_concat(list.as_ptr(), n, axis, o)
            }
        }
        32..=34 => {
            let n = b.get() % 5;
            let slices: Vec<BkSlice> = (0..n)
                .map(|_| {
                    let kind = u32::from(b.get() % 6);
                    BkSlice { kind, from: b.place(), to: b.place(), step: b.place() }
                })
                .collect();
            if what % 40 == 34 {
                bk_array_assign(a, slices.as_ptr(), slices.len(), c)
            } else {
                bk_array_slice(a, slices.as_ptr(), slices.len(), o)
            }
        }
        35 => bk_array_take(a, c, b.place(), o),
        36 => bk_array_select(a, c, o),
        37 => match which % 3 {
            0 => bk_array_assign_where(a, c, pool[b.get() as usize % pool.len()]),
            1 => bk_array_choose(c, a, pool[b.get() as usize % pool.len()], o),
            _ => bk_array_places(a, o),
        },
        38 => {
            // through a file and back
            let (mut p, mut n) = (null_mut(), 0);
            if status(bk_npy_write(a, &mut p, &mut n)) == BK_OK {
                assert_eq!(status(bk_npy_read(p, n, o)), BK_OK);
                let whole = *o;
                if bk_array_same(whole, a) == 0 {
                    // (only NaN is not equal to itself)
                    let mut nan = null_mut();
                    assert_eq!(bk_array_unary(BK_ARRAY_IS_NAN, a, &mut nan), BK_OK);
                    let text = grab(|p, cap, n| bk_array_text(nan, p, cap, n));
                    assert!(text.windows(4).any(|w| w == b"true") || text.contains(&b'.'));
                    assert_eq!(bk_array_free(nan), BK_OK);
                }
                assert_eq!(bk_buffer_free(p, n), BK_OK);
            }
            BK_OK
        }
        _ => {
            let mut i = std::mem::MaybeUninit::<BkArrayInfo>::uninit();
            if status(bk_array_info(a, i.as_mut_ptr())) == BK_OK {
                let i = i.assume_init();
                let shape = &i.shape[..i.ndim as usize];
                // (beside a 0 there can be numbers whose product does not fit)
                assert_eq!(i.len, if shape.contains(&0) { 0 } else { shape.iter().product() });
                let mut data = vec![0u8; i.len * i.element_size];
                assert_eq!(bk_array_read(a, data.as_mut_ptr().cast::<c_void>(), data.len()), BK_OK);
                assert_eq!(bk_array_read(a, data.as_mut_ptr().cast(), data.len() + 1), BK_ERR_INVALID);
                grab(|p, cap, n| bk_array_text(a, p, cap, n));
            }
            if which.is_multiple_of(3) {
                status(bk_array_free(a));
            }
            return;
        }
    };
    if status(code) < 0 {
        assert!(new.is_null() && second.is_null() && bk_last_error_message(null_mut(), 0) > 0);
        return;
    }
    for h in [new, second].into_iter().filter(|h| !h.is_null()) {
        let mut i = std::mem::MaybeUninit::<BkArrayInfo>::uninit();
        assert_eq!(bk_array_info(h, i.as_mut_ptr()), BK_OK);
        let i = i.assume_init();
        if size(&i.shape[..i.ndim as usize]) > MOST {
            assert_eq!(bk_array_free(h), BK_OK);
        } else if pool.len() < 12 {
            pool.push(h);
        } else {
            status(bk_array_free(std::mem::replace(&mut pool[which % 12], h)));
        }
    }
}
