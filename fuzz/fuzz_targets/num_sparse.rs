#![no_main]
//! Sparse matrices made from bytes beside full ones (`tests/support/sparse_checks.rs`), or, after a first byte of 0, the bytes as a file of SciPy's.
use brightkiln::compress::zip::ZipLimits;
use brightkiln::num::sparse;
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/sparse_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| match bytes {
    [0, file @ ..] => {
        let limits = ZipLimits { max_entry_size: 1 << 20, max_total: 1 << 22, ..ZipLimits::default() };
        if let Ok(a) = sparse::read::<f64>(file.to_vec(), &limits) {
            // (what has more than that many columns costs memory to turn over)
            if a.shape()[1] < 1 << 20 && a.values().iter().all(|x| !x.is_nan()) {
                checks::tidy(&a);
            }
        }
    }
    _ => checks::run(bytes),
});
