//! Turning an entry's name into a path that stays inside the folder it is extracted to.

use crate::compress::{CompressError, ErrorKind};

/// An entry's name as a relative path that cannot leave the folder it is extracted to: its parts joined by `/`,
/// with empty and `.` parts dropped and a directory's trailing `/` removed. Refused (an
/// [`ErrorKind::Invalid`] error): an empty name or one with no parts left, a `..` part, an absolute path (a
/// leading `/`), a drive letter (`C:`), a backslash (a Windows separator, or a name made on Windows that other
/// tools would split), and a NUL or other control character.
///
/// Names that differ only in case (`A.txt`, `a.txt`) are not detected: on a file system that folds case they
/// land on the same file.
///
/// ```
/// use brightkiln::compress::zip::safe_path;
///
/// assert_eq!(safe_path("data/./layer1.png").unwrap(), "data/layer1.png");
/// assert_eq!(safe_path("Thumbnails/").unwrap(), "Thumbnails");
/// for bad in ["../etc/passwd", "/etc/passwd", "a/../../b", "C:/x", "a\\b", "", "./", "a\u{0}b"] {
///     assert!(safe_path(bad).is_err(), "{bad:?}");
/// }
/// ```
pub fn safe_path(name: &str) -> Result<String, CompressError> {
    let bad = |why: &str| Err(CompressError::new(ErrorKind::Invalid, 0, format!("unsafe entry name {name:?}: {why}")));
    if name.starts_with('/') {
        return bad("it is absolute");
    }
    if name.contains('\\') {
        return bad("it holds a backslash");
    }
    if name.chars().any(|c| c.is_control()) {
        return bad("it holds a control character");
    }
    let b = name.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return bad("it starts with a drive letter");
    }
    let mut parts = Vec::new();
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => return bad("it climbs out with \"..\""),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return bad("it names no file");
    }
    Ok(parts.join("/"))
}
