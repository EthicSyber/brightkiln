#![no_main]
//! Signals made from bytes (`tests/support/signal_checks.rs`).
use brightkiln::num::signal::{Band, Filter, Pieces};
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/signal_checks.rs"]
mod checks;

fn any(b: &[u8]) -> f64 {
    f64::from_le_bytes(std::array::from_fn(|i| b.get(i).copied().unwrap_or(0)))
}

fuzz_target!(|bytes: &[u8]| {
    let [which, a, b, c, rest @ ..] = bytes else { return };
    let (a, b, c) = (usize::from(*a), usize::from(*b), usize::from(*c));
    let part = |x: usize| x as f64 / 256.0;
    // small numbers, or any at all
    let wild = which / 16 % 4 == 0;
    let x: Vec<f64> = if wild {
        rest.chunks_exact(8).map(any).take(40).collect()
    } else {
        rest.iter().map(|b| f64::from(*b as i8) / 16.0).take(100).collect()
    };
    let tame: Vec<f64> = x.iter().map(|x| if x.abs() < 1e100 { *x } else { 1.0 }).collect();
    match which % 8 {
        0 => checks::windows(checks::window(a, if wild { any(rest) } else { part(b) * 20.0 }), c),
        1 | 2 => {
            let (e, f) =
                if wild { (any(rest), any(rest.get(8..).unwrap_or(&[]))) } else { (part(b) * 0.5, part(c) * 0.5) };
            let band =
                [Band::Low(e), Band::High(e), Band::Pass(e.min(f), e.max(f)), Band::Stop(e.min(f), e.max(f))][a % 4];
            checks::designed(a / 4, a / 12 + 1, part(c) * 100.0, band, 1.0, &tame);
            let _ = Filter::weights(c, band, 1.0, checks::window(a, 3.0));
            let _ = Filter::notch(e, f, 1.0);
        }
        3 => {
            let (p, q) = x.split_at(a % (x.len() + 1));
            if let Ok(f) = Filter::ratio(p, q) {
                checks::used(&f, &tame);
            }
        }
        4 => checks::pieces(&tame, &Pieces::new(a % 80).step(b % 80).window(checks::window(c, 0.5))),
        5 => checks::peaks(&x, part(a) * 16.0 - 8.0, part(b) * 16.0, part(c) * 8.0, c % 12),
        6 => checks::smoothed(&x, a % 64, b % 52, c % 6, part(c) + 0.1),
        _ => {
            let (t, d, n) =
                if wild { (any(rest), part(b), part(c)) } else { (part(a) * 9.0, part(b) * 9.0, part(c) * 9.0) };
            checks::followed(&x, t, d, n);
        }
    }
});
