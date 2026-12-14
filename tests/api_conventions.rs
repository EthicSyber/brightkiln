//! The C API keeps to the conventions 0.36 set (0.36 1c2b): `scripts/audit_api.py --check` reads the header,
//! `src/ffi_*.rs` and the Python bindings and names every call that breaks them (a call that can fail without a
//! status, a `_new` without a `_free`, a `_free` without a status, a handle out-parameter not named `out_*`, a C call
//! the Python bindings never name). Needs `python3` on the PATH, as the Python tests do.

use std::path::Path;
use std::process::Command;

#[test]
fn the_c_api_keeps_to_its_conventions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("python3")
        .arg("-I")
        .arg(root.join("scripts/audit_api.py"))
        .arg("--check")
        .arg(root)
        .output()
        .expect("python3 runs scripts/audit_api.py --check (install Python 3)");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "scripts/audit_api.py --check:\n{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(text.contains("0 problem(s)"), "{text}");
}
