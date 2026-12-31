#![no_main]
//! Transforms and convolutions of small arrays made from bytes, against the sums that define them (`tests/support/fft_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/fft_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| checks::run(bytes));
