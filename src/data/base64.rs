//! Base64 (standard alphabet, with padding), used for bytes in the text formats.

use super::error::DataError;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a') as u32 + 26),
        b'0'..=b'9' => Some((c - b'0') as u32 + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Bytes as base64 text (standard alphabet, `=` padding), the form bytes take in JSON, XML and CSV.
///
/// ```
/// use brightkiln::data::{base64_decode, base64_encode};
///
/// assert_eq!(base64_encode(&[0xff, 0x00, 0x41]), "/wBB");
/// assert_eq!(base64_decode("/wBB").unwrap(), vec![0xff, 0x00, 0x41]);
/// ```
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b1 = c.get(1).copied().unwrap_or(0) as u32;
        let b2 = c.get(2).copied().unwrap_or(0) as u32;
        let n = ((c[0] as u32) << 16) | (b1 << 8) | b2;
        for k in 0..4 {
            if k <= c.len() {
                out.push(ALPHABET[((n >> (18 - 6 * k)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Base64 text back to bytes. Strict: the length must be a multiple of 4, `=` only as the last one or two
/// characters, no whitespace, and unused bits zero (so each byte string has exactly one text form).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, DataError> {
    let b = text.as_bytes();
    let bad = || DataError::plain("not valid base64");
    if !b.len().is_multiple_of(4) {
        return Err(bad());
    }
    let quads = b.len() / 4;
    let mut out = Vec::with_capacity(quads * 3);
    for (q, c) in b.chunks(4).enumerate() {
        let pad = c.iter().rev().take_while(|&&x| x == b'=').count();
        if pad > 2 || (pad > 0 && q + 1 != quads) {
            return Err(bad());
        }
        let mut n = 0u32;
        for &x in &c[..4 - pad] {
            n = (n << 6) | value(x).ok_or_else(bad)?;
        }
        n <<= 6 * pad as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        if (pad == 1 && bytes[2] != 0) || (pad == 2 && bytes[1] != 0) {
            return Err(bad());
        }
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Ok(out)
}
