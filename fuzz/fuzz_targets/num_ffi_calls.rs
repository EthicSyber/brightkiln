#![no_main]
//! The C API of `num`, driven by bytes (`tests/support/num_calls.rs`, `num_method_calls.rs`, `num_point_calls.rs`, `num_solve_calls.rs` and `num_sparse_calls.rs` there).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/num_calls.rs"]
mod calls;
#[path = "../../tests/support/num_method_calls.rs"]
mod method_calls;
#[path = "../../tests/support/num_point_calls.rs"]
mod point_calls;
#[path = "../../tests/support/num_solve_calls.rs"]
mod solve_calls;
#[path = "../../tests/support/num_sparse_calls.rs"]
mod sparse_calls;

fuzz_target!(|bytes: &[u8]| match bytes.split_first() {
    Some((0..=99, rest)) => calls::run(rest),
    Some((100..=169, rest)) => sparse_calls::run(rest),
    Some((170..=199, rest)) => solve_calls::run(rest),
    Some((200..=234, rest)) => point_calls::run(rest),
    Some((_, rest)) => method_calls::run(rest),
    None => {}
});
