#![no_main]
//! Programs made from bytes, whose slopes have to agree however they are worked out (`tests/support/autodiff_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/autodiff_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| checks::run(bytes));
