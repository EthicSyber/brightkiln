//! What only this module can ask for: a number of threads, and no AVX2.

use super::*;
use crate::rng::Rng;
use std::time::Instant;

#[test]
fn every_way_gives_the_same_bits() {
    let mut r = Rng::new(1);
    for (m, k, n) in [(3, 500, 9), (40, 60, 50), (193, 130, 121), (100, 700, 41)] {
        let mut make = |m, n| Array::from_fn(&[m, n], |_| f64::from(r.range(-1.0, 1.0)) / 3.0).unwrap();
        let (a, b) = (make(m, k), make(k, n));
        let bits = |how: How| {
            let c = a.matmul_how(&b, how).unwrap();
            let f = a.cast::<f32>().unwrap().matmul_how(&b.cast().unwrap(), how).unwrap();
            let z = Array::complex(&a, 0.5).unwrap().matmul_how(&Array::complex(&b, 0.1).unwrap(), how).unwrap();
            let z: Vec<u64> = z.iter().flat_map(|x| [x.re.to_bits(), x.im.to_bits()]).collect();
            let c: Vec<u64> = c.iter().map(f64::to_bits).collect();
            let f: Vec<u32> = f.iter().map(f32::to_bits).collect();
            (c, f, z)
        };
        let one = bits(How { threads: 1, plain: true });
        for threads in [0, 1, 2, 7] {
            for plain in [false, true] {
                assert!(bits(How { threads, plain }) == one, "{m} {k} {n}, {threads} threads, plain: {plain}");
            }
        }
    }
}

#[test]
#[ignore = "a bench"]
fn speed() {
    let mut r = Rng::new(1);
    for n in [100usize, 300, 1000] {
        let a = Array::from_fn(&[n, n], |_| f64::from(r.next_f32())).unwrap();
        for how in [How { threads: 1, plain: true }, How { threads: 1, plain: false }, How::default()] {
            let t = Instant::now();
            a.matmul_how(&a, how).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            println!("{n}: {ms:.2} ms, threads {}, plain: {}", how.threads, how.plain);
        }
    }
}
