//! What only this module can ask for: a number of threads.

use super::*;
use crate::rng::Rng;

fn random(r: &mut Rng, m: usize, n: usize, each: usize) -> Sparse<f64> {
    let mut all = Vec::new();
    for i in 0..m {
        // (some rows with nothing, some with much more)
        let k = if i % 7 == 0 { 0 } else { each * if i % 50 == 1 { 20 } else { 1 } };
        all.extend((0..k).map(|_| (i, r.next_u32() as usize % n, f64::from(r.range(-1.0, 1.0)) / 3.0)));
    }
    Sparse::from_triplets([m, n], all).unwrap()
}

#[test]
fn any_number_of_threads_gives_the_same_bits() {
    let mut r = Rng::new(3);
    let (a, b) = (random(&mut r, 900, 700, 9), random(&mut r, 700, 800, 7));
    for k in [1, 3] {
        let x: Vec<f64> = (0..700 * k).map(|_| f64::from(r.range(-1.0, 1.0)) / 7.0).collect();
        let times = |threads| {
            let mut y = vec![1.0; 900 * k];
            a.multiply(&x, &mut y, k, threads);
            y.iter().map(|y| y.to_bits()).collect::<Vec<_>>()
        };
        let one = times(1);
        assert!([0, 2, 5, 16].into_iter().all(|t| times(t) == one));
    }
    let bits = |threads| {
        let c = a.multiply_sparse(&b, threads).unwrap();
        (c.values.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), c.columns, c.starts)
    };
    let one = bits(1);
    assert!([0, 2, 5, 16].into_iter().all(|t| bits(t) == one));
    // whole numbers that do not fit, found by whichever thread
    let big = a.map(|x| (x * 1e9) as i32).unwrap();
    for t in [1, 4] {
        assert!(big.multiply_sparse(&b.map(|_| i32::MAX).unwrap(), t).is_err());
        assert!(big.multiply(&[i32::MAX; 700], &mut [0; 900], 1, t).all()[0]);
    }
}
