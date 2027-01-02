#![no_main]
//! Points made from bytes (`tests/support/geometry_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/geometry_checks.rs"]
mod checks;

/// Numbers that make it hard: any at all, small whole ones, and neighbours of them.
fn numbers(mut bytes: &[u8]) -> Vec<f64> {
    let mut all = Vec::new();
    while let [which, x, rest @ ..] = bytes {
        bytes = rest;
        let whole = f64::from(*x as i8 / 16);
        all.push(match (which % 8, rest) {
            (0, [a, b, c, d, e, f, g, h, rest @ ..]) => {
                bytes = rest;
                f64::from_bits(u64::from_le_bytes([*a, *b, *c, *d, *e, *f, *g, *h]))
            }
            (1, _) => f64::from(*x as i8) * 0.1,
            (2, _) if whole != 0.0 => f64::from_bits(whole.to_bits() + u64::from(x % 16) - 8),
            (3, _) => whole * f64::from_bits((u64::from(which / 8) * 64 + 1) << 52),
            _ => whole,
        });
    }
    all
}

fuzz_target!(|bytes: &[u8]| {
    let Some((which, bytes)) = bytes.split_first() else { return };
    let all: Vec<f64> = numbers(bytes).into_iter().map(|x| if x.is_finite() { x } else { 0.0 }).collect();
    let two: Vec<[f64; 2]> = all.chunks_exact(2).map(|p| [p[0], p[1]]).take(40).collect();
    let three: Vec<[f64; 3]> = all.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).take(40).collect();
    match which % 4 {
        0 => all.chunks_exact(12).for_each(|p| checks::questions(std::array::from_fn(|i| p[i]))),
        1 => checks::flat(&two),
        2 => checks::space(&three),
        _ => {
            let tame = |x: f64| if x != 0.0 && !(1e-100..1e100).contains(&x.abs()) { 1.0 } else { x };
            let three: Vec<[f64; 3]> = three.into_iter().map(|p| p.map(tame)).collect();
            let far = f64::from(which / 4) / 7.0;
            checks::neighbours(&three, [far, 1.0, -0.5], usize::from(which / 16), far, usize::from(*which));
        }
    }
});
