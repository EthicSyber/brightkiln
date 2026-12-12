//! Paths through the C API: the system's own bytes, in and out.
//!
//! On Unix a path is any bytes but NUL (what the kernel takes; macOS's file systems then refuse names that are not
//! UTF-8, with `EILSEQ`); on Windows it is UTF-8, with WTF-8's three-byte
//! form for an unpaired surrogate (what `os.fsencode` gives in Python there), so every path the system can hold
//! goes through. Paths given back use the same bytes, so a path read from the library can be passed back to it.

use std::ffi::{c_char, OsString};
use std::path::{Path, PathBuf};

/// Why a path argument was refused; each area's C API makes its own error from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathArgError {
    /// A null pointer with a length.
    Null,
    /// No bytes.
    Empty,
    /// A NUL byte inside (no system takes one).
    Nul,
    /// On Windows: bytes that are not UTF-8 or WTF-8.
    #[cfg_attr(unix, allow(dead_code))]
    NotWtf8,
    /// A length no buffer can have.
    TooLong,
}

impl PathArgError {
    /// The message for the C API's last error, naming the argument (`"path"`, `"folder"`, ...).
    pub(crate) fn message(self, what: &str) -> String {
        match self {
            PathArgError::Null => format!("the {what} is null"),
            PathArgError::Empty => format!("the {what} is empty"),
            PathArgError::Nul => format!("the {what} holds a NUL byte"),
            PathArgError::NotWtf8 => format!("the {what} is not UTF-8 (or WTF-8)"),
            PathArgError::TooLong => format!("the {what} is longer than memory allows"),
        }
    }

    /// True for a null pointer, which the C API reports as `BK_ERR_NULL`; the rest are `BK_ERR_INVALID`.
    pub(crate) fn is_null(self) -> bool {
        self == PathArgError::Null
    }
}

/// The path in `len` bytes at `p`.
///
/// # Safety
///
/// `p` must point to `len` readable bytes when it is not null.
pub(crate) unsafe fn path_in(p: *const c_char, len: usize) -> Result<PathBuf, PathArgError> {
    if len == 0 {
        return Err(PathArgError::Empty);
    }
    if p.is_null() {
        return Err(PathArgError::Null);
    }
    if len > isize::MAX as usize {
        return Err(PathArgError::TooLong);
    }
    // SAFETY: the caller promises `len` readable bytes at a non-null `p`.
    let b = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
    path_from_bytes(b)
}

/// The path `b` holds, as `path_in` reads it.
pub(crate) fn path_from_bytes(b: &[u8]) -> Result<PathBuf, PathArgError> {
    if b.is_empty() {
        return Err(PathArgError::Empty);
    }
    if b.contains(&0) {
        return Err(PathArgError::Nul);
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(b)))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        wtf8_to_wide(b).map(|w| PathBuf::from(OsString::from_wide(&w))).ok_or(PathArgError::NotWtf8)
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::str::from_utf8(b).map(PathBuf::from).map_err(|_| PathArgError::NotWtf8)
    }
}

/// The bytes the C API gives for `p` (read back by `path_in` as the same path).
pub(crate) fn path_out(p: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        p.as_os_str().as_bytes().to_vec()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        wide_to_wtf8(&p.as_os_str().encode_wide().collect::<Vec<u16>>())
    }
    #[cfg(not(any(unix, windows)))]
    {
        p.to_string_lossy().into_owned().into_bytes()
    }
}

/// `path_out` of a name.
pub(crate) fn os_out(n: &OsString) -> Vec<u8> {
    path_out(Path::new(n))
}

/// WTF-8 (UTF-8 with unpaired surrogates in the three-byte form) as UTF-16 units; `None` for anything else:
/// overlong forms, values past U+10FFFF, cut sequences, and a surrogate pair written as two three-byte forms (WTF-8
/// writes a pair as one four-byte form).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wtf8_to_wide(b: &[u8]) -> Option<Vec<u16>> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut last_high = false;
    while i < b.len() {
        let c = b[i];
        let (cp, n) = if c < 0x80 {
            (c as u32, 1)
        } else if (0xC2..0xE0).contains(&c) {
            let c1 = cont(b, i + 1)?;
            (((c as u32 & 0x1F) << 6) | c1, 2)
        } else if (0xE0..0xF0).contains(&c) {
            let (c1, c2) = (cont(b, i + 1)?, cont(b, i + 2)?);
            let cp = ((c as u32 & 0x0F) << 12) | (c1 << 6) | c2;
            if cp < 0x800 {
                return None;
            }
            (cp, 3)
        } else if (0xF0..0xF5).contains(&c) {
            let (c1, c2, c3) = (cont(b, i + 1)?, cont(b, i + 2)?, cont(b, i + 3)?);
            let cp = ((c as u32 & 0x07) << 18) | (c1 << 12) | (c2 << 6) | c3;
            if !(0x10000..=0x10FFFF).contains(&cp) {
                return None;
            }
            (cp, 4)
        } else {
            return None;
        };
        let low = (0xDC00..0xE000).contains(&cp);
        if low && last_high {
            return None;
        }
        last_high = (0xD800..0xDC00).contains(&cp);
        if cp >= 0x10000 {
            let v = cp - 0x10000;
            out.push(0xD800 | (v >> 10) as u16);
            out.push(0xDC00 | (v & 0x3FF) as u16);
        } else {
            out.push(cp as u16);
        }
        i += n;
    }
    Some(out)
}

/// The continuation byte at `i` as its six bits.
fn cont(b: &[u8], i: usize) -> Option<u32> {
    b.get(i).filter(|&&x| x & 0xC0 == 0x80).map(|&x| (x & 0x3F) as u32)
}

/// UTF-16 units (paired or not) as WTF-8.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wide_to_wtf8(w: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(w.len());
    let mut i = 0;
    while i < w.len() {
        let u = w[i] as u32;
        let next = w.get(i + 1).map(|&x| x as u32);
        let cp = match next {
            Some(l) if (0xD800..0xDC00).contains(&u) && (0xDC00..0xE000).contains(&l) => {
                i += 1;
                0x10000 + ((u - 0xD800) << 10) + (l - 0xDC00)
            }
            _ => u,
        };
        i += 1;
        match cp {
            0..=0x7F => out.push(cp as u8),
            0x80..=0x7FF => out.extend([0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8]),
            0x800..=0xFFFF => {
                out.extend([0xE0 | (cp >> 12) as u8, 0x80 | ((cp >> 6) & 0x3F) as u8, 0x80 | (cp & 0x3F) as u8])
            }
            _ => out.extend([
                0xF0 | (cp >> 18) as u8,
                0x80 | ((cp >> 12) & 0x3F) as u8,
                0x80 | ((cp >> 6) & 0x3F) as u8,
                0x80 | (cp & 0x3F) as u8,
            ]),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wtf8_round_trips_every_kind_of_unit() {
        let cases: [&[u16]; 6] = [
            &[0x61, 0x2F, 0x62],
            &[0xE9, 0x4E2D, 0xFFFD],
            &[0xD83D, 0xDE00],
            &[0xD800],
            &[0xDC00, 0xD800],
            &[0x61, 0xDFFF, 0x62, 0xD83D],
        ];
        for w in cases {
            let b = wide_to_wtf8(w);
            assert_eq!(wtf8_to_wide(&b).as_deref(), Some(w), "{w:x?}");
        }
        assert_eq!(wide_to_wtf8(&[0xD800]), [0xED, 0xA0, 0x80]);
        assert_eq!(wide_to_wtf8(&[0xD83D, 0xDE00]), "😀".as_bytes());
    }

    #[test]
    fn wtf8_refuses_what_is_not_wtf8() {
        for b in [
            &[0xC0, 0x80][..],
            &[0xE0, 0x80, 0x80],
            &[0xF4, 0x90, 0x80, 0x80],
            &[0xED, 0xA0, 0x80, 0xED, 0xB0, 0x80],
            &[0xE4, 0xB8],
            &[0x80],
            &[0xFF],
        ] {
            assert_eq!(wtf8_to_wide(b), None, "{b:x?}");
        }
        assert_eq!(wtf8_to_wide("aé中😀".as_bytes()), Some("aé中😀".encode_utf16().collect()));
    }

    #[test]
    fn paths_in_and_out() {
        assert_eq!(path_from_bytes(b""), Err(PathArgError::Empty));
        assert_eq!(path_from_bytes(b"a\0b"), Err(PathArgError::Nul));
        let p = path_from_bytes("dir/é.png".as_bytes()).unwrap();
        assert_eq!(p, Path::new("dir/é.png"));
        assert_eq!(path_out(&p), "dir/é.png".as_bytes());
        // SAFETY: a null pointer is checked before it is read; the byte string is readable.
        unsafe {
            assert_eq!(path_in(std::ptr::null(), 3), Err(PathArgError::Null));
            assert_eq!(path_in(std::ptr::null(), 0), Err(PathArgError::Empty));
            assert_eq!(path_in(b"x.png".as_ptr() as *const c_char, 5).unwrap(), Path::new("x.png"));
        }
        #[cfg(unix)]
        {
            let b = b"caf\xe9.png";
            let p = path_from_bytes(b).unwrap();
            assert!(p.to_str().is_none());
            assert_eq!(path_out(&p), b);
        }
        assert!(PathArgError::Null.is_null() && !PathArgError::Nul.is_null());
        assert_eq!(PathArgError::Nul.message("folder"), "the folder holds a NUL byte");
    }
}
