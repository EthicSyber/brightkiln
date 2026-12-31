#![no_main]
//! The C API of charts and smooth shapes, driven by bytes (`tests/support/chart_calls.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/chart_calls.rs"]
mod chart_calls;

fuzz_target!(|bytes: &[u8]| chart_calls::run(bytes));
