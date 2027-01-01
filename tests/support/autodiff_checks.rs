//! Checks of `num::autodiff`: programs made from bytes, whose slopes have to be the same in every way of working them out. `tests/num_autodiff.rs` and the fuzz target `num_autodiff` share it.

use brightkiln::num::autodiff::{gradient, hessian, jacobian, slope, Scalar};

/// A function of `x` written by the bytes: each step takes two of the numbers so far and makes another.
pub fn program<T: Scalar>(bytes: &[u8], x: &[T]) -> T {
    let mut all = x.to_vec();
    for step in bytes.as_chunks::<3>().0.iter().take(40) {
        let pick = |b: u8| all[usize::from(b) % all.len()];
        let (a, b) = (pick(step[1]), pick(step[2]));
        let k = f64::from(step[2] as i8) / 16.0;
        all.push(match step[0] % 44 {
            0 | 1 => a + b,
            2 | 3 => a - b,
            4..=6 => a * b,
            7 | 8 => a / b,
            9 => a + k,
            10 => a - k,
            11 => a * k,
            12 => a / k,
            13 => -a,
            14 => a.pow(b),
            15 => a.powf(k),
            16 => a.powi(i32::from(step[2] as i8 / 16)),
            17 => a.hypot(b),
            18 => a.atan2(b),
            19 => a.min(b),
            20 => a.max(b),
            21 => a.abs(),
            22 => a.sqrt(),
            23 => a.cbrt(),
            24 => a.exp(),
            25 => a.exp2(),
            26 => a.exp_m1(),
            27 => a.ln(),
            28 => a.log2(),
            29 => a.ln_1p(),
            30 => a.sin(),
            31 => a.cos(),
            32 => a.tan(),
            33 => a.sin_pi(),
            34 => a.asin(),
            35 => a.acos(),
            36 => a.atan(),
            37 => a.sinh(),
            38 => a.tanh(),
            39 => a.asinh(),
            40 => a.acosh(),
            41 => a.erf(),
            42 => {
                let (s, c) = a.sin_cos();
                s * c
            }
            _ => T::constant(k),
        });
    }
    all[all.len() - 1]
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || a == b || a.is_nan() && b.is_nan()
}

/// Forward and backward, and through second slopes.
pub fn run(bytes: &[u8]) {
    let (first, rest) = bytes.split_at(bytes.len().min(11));
    let n = 1 + usize::from(first.first().copied().unwrap_or(0) % 10);
    let x: Vec<f64> = (0..n).map(|i| f64::from(first.get(i + 1).copied().unwrap_or(7) as i8) / 8.0).collect();
    let y = program(rest, &x);
    let (v, back) = gradient(|p| program(rest, p), &x).unwrap();
    let (w, forward) = jacobian(|p, out| out[0] = program(rest, p), &x, 1).unwrap();
    let (u, slopes, bends) = hessian(|p| program(rest, p), &x).unwrap();
    assert!(same(y, v) && same(y, w[0]) && same(y, u), "{y:e} {v:e} {:e} {u:e}", w[0]);
    let forward = forward.to_vec();
    for i in 0..n {
        assert!(same(forward[i], slopes[i]), "{i}: {:e} {:e}", forward[i], slopes[i]);
        for j in 0..n {
            assert!(same(bends.get(&[i, j]).unwrap(), bends.get(&[j, i]).unwrap()));
        }
    }
    // (Backward multiplies and adds up in another order: infinite slopes can cancel in one and not in the other, and rounding differs. `chain` compares what can be.)
    assert_eq!(back.len(), n);
    chain(rest, x[0]);
}

/// Each step makes its number from the last alone: then the slope is one product, which loses next to nothing in any order. (Without sine times cosine, whose own slope is a difference.)
fn chain(bytes: &[u8], x: f64) {
    fn step<T: Scalar>(b: &[u8], a: T) -> T {
        let other = T::constant(f64::from(b[1] as i8) / 16.0);
        program(&[b[0], 0, 1 + (b[2] & 0xfe)], &[a, other])
    }
    let steps = || bytes.as_chunks::<3>().0.iter().take(12).filter(|b| b[0] % 44 != 42);
    let mut now = x;
    for b in steps() {
        let (y, s) = slope(|a| step(b, a), now);
        if !(y.abs() < 1e8 && s.abs() > 1e-8 && s.abs() < 1e8) {
            return;
        }
        now = y;
    }
    let (y, s) = slope(|x| steps().fold(x, |a, b| step(b, a)), x);
    let (v, back) = gradient(|p| steps().fold(p[0], |a, b| step(b, a)), &[x]).unwrap();
    assert!(same(y, v) && (s - back[0]).abs() <= 1e-14 * s.abs(), "{s:e} {:e}", back[0]);
}
