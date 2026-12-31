#![no_main]
//! Distributions, draws, tests, summaries and noise from numbers made from bytes (`tests/support/stats_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/stats_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| checks::run(bytes));
