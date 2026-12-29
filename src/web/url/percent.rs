//! `%20` and the like (URL Standard, section 1.3).

use super::super::encoding::Encoding;

/// What is written as `%XX`; always all that is not ASCII, and control characters.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Set {
    Control,
    Fragment,
    Query,
    SpecialQuery,
    Path,
    UserInfo,
    Component,
    /// `application/x-www-form-urlencoded`, where a space is a `+`.
    Form,
}

impl Set {
    fn has(self, b: u8) -> bool {
        if !matches!(b, b' '..=b'~') {
            return true;
        }
        let query = || matches!(b, b' ' | b'"' | b'#' | b'<' | b'>');
        let path = || query() || matches!(b, b'?' | b'^' | b'`' | b'{' | b'}');
        let user = || path() || matches!(b, b'/' | b':' | b';' | b'=' | b'@' | b'['..=b']' | b'|');
        let component = || user() || matches!(b, b'$'..=b'&' | b'+' | b',');
        match self {
            Set::Control => false,
            Set::Fragment => matches!(b, b' ' | b'"' | b'<' | b'>' | b'`'),
            Set::Query => query(),
            Set::SpecialQuery => query() || b == b'\'',
            Set::Path => path(),
            Set::UserInfo => user(),
            Set::Component => component(),
            Set::Form => component() || matches!(b, b'!' | b'\''..=b')' | b'~'),
        }
    }
}

fn bytes_into(bytes: &[u8], set: Set, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in bytes {
        if b == b' ' && set == Set::Form {
            out.push('+');
        } else if set.has(b) {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 15)]));
        } else {
            out.push(char::from(b));
        }
    }
}

pub(super) fn encode_into(text: &str, set: Set, out: &mut String) {
    bytes_into(text.as_bytes(), set, out);
}

/// "Percent-encode after encoding": a character that the encoding lacks becomes `%26%23233%3B`, which is `&#233;`.
pub(super) fn encode_in(encoding: Encoding, text: &str, set: Set, out: &mut String) {
    if encoding.output() == Encoding::Utf8 {
        return encode_into(text, set, out);
    }
    let (mut encoder, mut bytes, mut at) = (encoding.encoder(), Vec::new(), 0);
    while let Some((c, n)) = encoder.encode(&text[at..], &mut bytes) {
        bytes_into(&bytes, set, out);
        bytes.clear();
        out.push_str(&format!("%26%23{}%3B", u32::from(c)));
        at += n;
    }
    encoder.finish(&mut bytes);
    bytes_into(&bytes, set, out);
}

/// Whether two hexadecimal digits are at the start.
pub(super) fn starts_with_hex(bytes: &[u8]) -> bool {
    matches!(bytes, [a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit())
}

/// The bytes that a text with `%XX` in it stands for. A `%` with something else after it stays. A `+` stays too: only
/// [`UrlParams`](super::UrlParams) are written with that for a space.
///
/// ```
/// use brightkiln::web::url::percent_decode;
///
/// assert_eq!(percent_decode("caf%C3%A9 100%"), "café 100%".as_bytes());
/// ```
pub fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        i += 1;
        if b == b'%' && starts_with_hex(&bytes[i..]) {
            let digit = |c: u8| char::from(c).to_digit(16).unwrap_or(0) as u8;
            out.push(digit(bytes[i]) << 4 | digit(bytes[i + 1]));
            i += 2;
        } else {
            out.push(b);
        }
    }
    out
}

/// A text as one piece of a URL that nothing in it can end or change: a path segment, a name, a value. All but ASCII letters,
/// digits and `!'()*-._~` becomes `%XX`, as `encodeURIComponent` does in a page.
///
/// ```
/// use brightkiln::web::url::percent_encode;
///
/// assert_eq!(percent_encode("a/b c&d=é"), "a%2Fb%20c%26d%3D%C3%A9");
/// ```
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    encode_into(text, Set::Component, &mut out);
    out
}
