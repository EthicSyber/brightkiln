#![no_main]
//! Linear algebra on small matrices made from bytes, singular and badly scaled ones among them (`tests/support/linalg_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/linalg_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| checks::run(bytes));
