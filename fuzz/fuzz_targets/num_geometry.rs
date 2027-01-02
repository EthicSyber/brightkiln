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
    let small = |p: [f64; 2]| p.map(|x| (x.clamp(-1e3, 1e3) * 8.0).round() / 8.0);
    match which % 10 {
        0 => all.chunks_exact(12).for_each(|p| checks::questions(std::array::from_fn(|i| p[i]))),
        1 => checks::flat(&two),
        2 => checks::space(&three),
        3 => checks::triangles(&two, [f64::from(which / 10) - 12.0, 0.5]),
        4 => {
            // the first bytes say which points the edges join
            let pick = |b: u8| usize::from(b) % two.len();
            let edges: Vec<[usize; 2]> = if two.is_empty() {
                Vec::new()
            } else {
                bytes.chunks_exact(2).take(usize::from(which / 30)).map(|b| [pick(b[0]), pick(b[1])]).collect()
            };
            checks::edges(&two, &edges);
        }
        5 => {
            let whole: Vec<[f64; 2]> =
                bytes.iter().map(|b| [f64::from(b % 8), f64::from(b / 8 % 8)]).take(30).collect();
            let parts: Vec<Vec<[f64; 2]>> = whole.chunks(usize::from(which / 10) % 8 + 3).map(<[_]>::to_vec).collect();
            checks::outlines(&parts);
        }
        6 => checks::cells(
            &two.iter().map(|p| small(*p)).collect::<Vec<_>>(),
            [-4.0, -3.0],
            [4.0, 5.0],
            &[[0.1, 0.2], [2.3, -1.7], [-3.1, 3.9]],
        ),
        7 => {
            let values: Vec<f64> =
                bytes.iter().take(60).map(|b| if *b > 250 { f64::NAN } else { f64::from(b % 6) }).collect();
            checks::levels(&values, usize::from(which / 10) % 9 + 1, f64::from(which / 10 % 5) + 0.3);
        }
        _ => {
            let tame = |x: f64| if x != 0.0 && !(1e-100..1e100).contains(&x.abs()) { 1.0 } else { x };
            let three: Vec<[f64; 3]> = three.into_iter().map(|p| p.map(tame)).collect();
            let far = f64::from(which / 10) / 3.0;
            checks::neighbours(&three, [far, 1.0, -0.5], usize::from(which / 16), far, usize::from(*which));
        }
    }
});
