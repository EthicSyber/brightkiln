#![no_main]
//! Roots, least values, integrals, splines and curves of functions and points made from bytes (`tests/support/methods_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/methods_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| checks::run(bytes));
