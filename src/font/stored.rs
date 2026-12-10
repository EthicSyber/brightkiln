//! Stored reference outputs (0.35, piece 2): what swash 0.2.10 read from the test fonts, written while swash was a
//! dependency (piece 2a, with `BK_BLESS_FONT_REFS=1`) and kept as small text files in `tests/assets/fonts/ref/`, so
//! that the font reader is still compared with it now that swash is gone. Nothing writes them any more: a stored file
//! changes only when its font does, and its header must then say it is the reader's reading (as `bk_sans_ttf.txt`'s
//! does since bk_sans grew in piece 5; `BK_BLESS_BK_SANS_REF=1` writes that one file).
//!
//! A file is comment lines (`#`) and then one record per line. Records are FNV-1a 64 hashes over blocks of glyphs,
//! characters or damaged copies, with full segment lists for a few sample glyphs (to see what changed).

use std::path::PathBuf;

/// FNV-1a 64 over the bytes fed to it.
pub(crate) struct Fnv(u64);

impl Fnv {
    pub(crate) fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= x as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub(crate) fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    pub(crate) fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    pub(crate) fn f64(&mut self, v: f64) {
        self.bytes(&v.to_bits().to_le_bytes());
    }

    pub(crate) fn finish(&self) -> u64 {
        self.0
    }
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/tests/assets/fonts/ref/{name}", env!("CARGO_MANIFEST_DIR")))
}

/// The records of a stored file (comments left out).
pub(crate) fn load(name: &str) -> Vec<String> {
    load_path(&path(name).to_string_lossy())
}

/// The records of a file at `path` (comments left out).
pub(crate) fn load_path(path: &str) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(str::to_string).collect()
}

/// Writes stored file `name`: its header lines (each written as a `#` comment) and records.
pub(crate) fn write(name: &str, header: &[&str], records: &[String]) {
    let mut out = String::new();
    for h in header {
        out.push_str(&format!("# {h}\n"));
    }
    for r in records {
        out.push_str(r);
        out.push('\n');
    }
    std::fs::write(path(name), out).unwrap_or_else(|e| panic!("{name}: {e}"));
}

/// Compares `records` with stored file `name`, listing the first records that differ.
pub(crate) fn check(name: &str, what: &str, records: &[String]) {
    let want = load(name);
    let mut diff = Vec::new();
    for i in 0..want.len().max(records.len()) {
        let (w, g) = (want.get(i), records.get(i));
        if w != g {
            diff.push(format!("  stored: {}\n  {what}: {}", w.map_or("(none)", |s| s), g.map_or("(none)", |s| s)));
        }
    }
    let n = diff.len();
    diff.truncate(6);
    assert!(n == 0, "{name}: {n} records differ from {what}'s reading\n{}", diff.join("\n"));
}
