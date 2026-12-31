#![no_main]
//! The C API of `num`, driven by bytes (`tests/support/num_calls.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/num_calls.rs"]
mod calls;

fuzz_target!(|bytes: &[u8]| calls::run(bytes));
