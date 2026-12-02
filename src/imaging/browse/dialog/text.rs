//! How the browser's table shows sizes, kinds, dimensions and paths.

use crate::imaging::browse::{Entry, EntryKind};
use crate::imaging::Format;
use std::path::{Component, Path, PathBuf};

/// A size in bytes as shown: `"1 byte"`, `"999 bytes"`, then decimal units with one decimal (`"1.2 kB"`,
/// `"45.0 MB"`, up to `"TB"`).
pub(crate) fn format_size(bytes: u64) -> String {
    if bytes < 1000 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    let mut unit = 0;
    let mut scale = 1000u64;
    loop {
        // tenths of the unit, rounded half up, in integers
        let tenths = (bytes as u128 * 10 + scale as u128 / 2) / scale as u128;
        if tenths < 10_000 || unit == UNITS.len() - 1 {
            return format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit]);
        }
        unit += 1;
        scale = scale.saturating_mul(1000);
    }
}

/// The kind column: "Folder", the format's name by the extension (`"PNG"`, `"brightkiln image"`), or the
/// extension in capitals and " file" (`"TXT file"`; `"File"` without one).
pub(crate) fn kind_of(e: &Entry) -> String {
    match e.kind {
        EntryKind::Folder => "Folder".into(),
        EntryKind::Other => "Other".into(),
        EntryKind::File => match e.extension() {
            None => "File".into(),
            Some(x) => match x.as_str() {
                "bkimage" => "brightkiln image".into(),
                "ora" => "OpenRaster".into(),
                "psd" | "psb" => "PSD".into(),
                _ => match Format::from_extension(&x) {
                    Some(f) => f.name().into(),
                    None => format!("{} file", x.to_uppercase()),
                },
            },
        },
    }
}

/// A picture's size: `"1920 x 1080"`.
pub(crate) fn format_dims(d: (u32, u32)) -> String {
    format!("{} x {}", d.0, d.1)
}

/// `path` made absolute against `base` and cleaned without asking the system (`.` dropped, `..` taking off the
/// part before it, never past the root), so links are kept as named.
pub(crate) fn clean(base: &Path, path: &Path) -> PathBuf {
    let joined = if path.is_absolute() { path.to_path_buf() } else { base.join(path) };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A folder's parts from the root, each with the folder it names: `/home/ada` gives `("/", "/")`,
/// `("home", "/home")`, `("ada", "/home/ada")`; a Windows prefix and its root make one part (`C:\`).
pub(crate) fn crumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut at = PathBuf::new();
    for c in path.components() {
        at.push(c.as_os_str());
        match c {
            Component::Prefix(p) => out.push((p.as_os_str().to_string_lossy().into_owned(), at.clone())),
            Component::RootDir => match out.last_mut() {
                Some(last) => {
                    last.0.push(std::path::MAIN_SEPARATOR);
                    last.1 = at.clone();
                }
                None => out.push((std::path::MAIN_SEPARATOR.to_string(), at.clone())),
            },
            Component::Normal(n) => out.push((n.to_string_lossy().into_owned(), at.clone())),
            Component::CurDir | Component::ParentDir => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_in_decimal_units() {
        let cases = [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1000, "1.0 kB"),
            (1049, "1.0 kB"),
            (1050, "1.1 kB"),
            (999_949, "999.9 kB"),
            (999_950, "1.0 MB"),
            (1_234_567, "1.2 MB"),
            (45_000_000_000, "45.0 GB"),
            (u64::MAX, "18446744.1 TB"),
        ];
        for (b, s) in cases {
            assert_eq!(format_size(b), s, "{b}");
        }
    }

    #[test]
    fn paths_cleaned_and_cut_into_crumbs() {
        let base = Path::new("/home/ada");
        assert_eq!(clean(base, Path::new("pics/../docs/./a")), PathBuf::from("/home/ada/docs/a"));
        assert_eq!(clean(base, Path::new("/../../x")), PathBuf::from("/x"));
        if cfg!(unix) {
            let c = crumbs(Path::new("/home/ada"));
            let names: Vec<&str> = c.iter().map(|c| c.0.as_str()).collect();
            assert_eq!(names, ["/", "home", "ada"]);
            assert_eq!(c[1].1, PathBuf::from("/home"));
        }
    }
}
