//! What only this module can ask for: a number of threads; and the benches.

use super::*;
use crate::num::Slice;
use crate::rng::Rng;
use std::time::Instant;

#[test]
fn the_number_of_threads_does_not_show() {
    let mut r = Rng::new(2);
    for shape in [&[300, 301][..], &[70_000, 2], &[2, 70_000], &[9, 100, 90], &[40, 3, 1000]] {
        let x = Array::from_fn(shape, |_| f64::from(r.range(-1.0, 1.0))).unwrap();
        let z = Array::complex(&x, 0.25).unwrap();
        for (axis, &n) in shape.iter().enumerate() {
            let all = |threads| {
                let full = along(&z, n, axis, Way::Full, threads, |x| x).unwrap();
                (full, along(&x, n + 1, axis, Way::Real, threads, |x| x).unwrap())
            };
            let one = all(1);
            assert!([0, 2, 7].iter().all(|&t| all(t) == one), "{shape:?}, axis {axis}");
            // a line gives the same alone
            let mut at = vec![Slice::At(1); shape.len()];
            at[axis] = Slice::All;
            assert!(fft(&z.slice(&at).unwrap(), None, 0).unwrap() == one.0.slice(&at).unwrap());
        }
    }
}

#[test]
#[ignore = "a bench"]
fn speed() {
    let mut r = Rng::new(1);
    for n in [64usize, 1000, 1024, 4096, 4099, 65536, 65537, 1 << 20, 1_000_000, 1_000_003, 999_999] {
        let x = Array::from_fn(&[n], |_| f64::from(r.next_f32())).unwrap();
        let z = Array::complex(&x, 0.5).unwrap();
        let times = (2_000_000 / n).clamp(1, 1000);
        let time = |f: &dyn Fn()| {
            f();
            let t = Instant::now();
            (0..times).for_each(|_| f());
            t.elapsed().as_secs_f64() * 1e6 / times as f64
        };
        let plan = time(&|| drop(Plan::new(n).unwrap()));
        let (p, mut v, mut w) = (Plan::new(n).unwrap(), z.to_vec(), Work::default());
        let t = Instant::now();
        (0..times).for_each(|_| p.run(&mut v, false, &mut w).unwrap());
        print!("{:.1} ", t.elapsed().as_secs_f64() * 1e6 / times as f64);
        let fast = time(&|| drop(fft(&z, None, 0).unwrap()));
        let real = time(&|| drop(rfft(&x, None, 0).unwrap()));
        println!("{n}: {fast:.1} us (the plan {plan:.1}), real {real:.1}");
    }
    for n in [512, 2048] {
        let x = Array::from_fn(&[n, n], |_| f64::from(r.next_f32())).unwrap();
        let z = Array::complex(&x, 0.5).unwrap();
        let t = Instant::now();
        fftn(&z, None, None).unwrap();
        println!("{n} x {n}: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    }
    // where the two ways to a convolution take the same time
    for (n, m) in
        [(64, 64), (128, 128), (300, 300), (1000, 1000), (1000, 100), (100_000, 50), (100_000, 300), (3000, 200)]
    {
        let (a, b) =
            ((0..n).map(|_| r.next_f32()).collect::<Vec<_>>(), (0..m).map(|_| r.next_f32()).collect::<Vec<_>>());
        let (a, b) = (Array::from(a).cast::<f64>().unwrap(), Array::from(b).cast::<f64>().unwrap());
        let [d, f] = [Method::Direct, Method::Fft].map(|method| {
            let t = Instant::now();
            (0..20).for_each(|_| drop(convolve_with(&a, &b, Mode::Full, method).unwrap()));
            t.elapsed().as_secs_f64() * 1e6 / 20.0
        });
        let all = (n + m) as f64;
        println!(
            "{n} and {m}: direct {d:.1} us, transforms {f:.1} us; the rule: {}",
            if n as f64 * m as f64 > 2000.0 + 40.0 * all * all.log2() { "transforms" } else { "direct" }
        );
    }
}
