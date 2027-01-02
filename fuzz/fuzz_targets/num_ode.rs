#![no_main]
//! Differential equations made from bytes (`tests/support/ode_checks.rs`).
use libfuzzer_sys::fuzz_target;

#[path = "../../tests/support/ode_checks.rs"]
mod checks;

fuzz_target!(|bytes: &[u8]| {
    let Some((which, bytes)) = bytes.split_first() else { return };
    if which % 4 == 0 {
        checks::straight(bytes);
    } else {
        checks::any(bytes);
    }
});
