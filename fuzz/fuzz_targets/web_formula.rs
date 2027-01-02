#![no_main]
//! Formulas: any text and any row of TeX's parts gives whole MathML or an error with its place, and a sanitizer leaves it as it is.
#[path = "../../tests/support/formula_checks.rs"]
mod formula_checks;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    formula_checks::check(&formula_checks::formula(data));
});
