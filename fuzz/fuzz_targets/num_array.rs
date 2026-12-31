#![no_main]
//! Programs on arrays: slices, changes in place, shapes, arithmetic, sorting and sums, each step against a slow and plain model
//! (`tests/support/num_model.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/num_model.rs"]
mod model;

fuzz_target!(|bytes: &[u8]| model::run(bytes));
