#![no_main]
//! The C API of `num`, driven by bytes (`tests/support/num_calls.rs`, `tests/support/num_method_calls.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/num_calls.rs"]
mod calls;
#[path = "../../tests/support/num_method_calls.rs"]
mod method_calls;

fuzz_target!(|bytes: &[u8]| match bytes.split_first() {
    Some((0..=99, rest)) => calls::run(rest),
    Some((_, rest)) => method_calls::run(rest),
    None => {}
});
