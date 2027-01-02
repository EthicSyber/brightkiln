#![no_main]
//! Fits and searches within limits made from bytes (`tests/support/fit_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/fit_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| {
    let Some((which, bytes)) = bytes.split_first() else { return };
    match which % 3 {
        0 => checks::any_fit(bytes),
        1 => checks::bowl(bytes),
        _ => checks::any_search(bytes),
    }
});
