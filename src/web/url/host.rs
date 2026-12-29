//! Hosts: domains, IP addresses and what other schemes put in their place (URL Standard, section 3).

use super::super::idna::{to_ascii, to_unicode, IdnaOptions};
use super::parse::Issues;
use super::percent::{encode_into, percent_decode, Set};
use std::fmt::{self, Write};
use std::net::{Ipv4Addr, Ipv6Addr};

/// What a [`Url`](super::Url) names between `//` and the path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Host {
    /// A domain, in ASCII and small letters.
    Domain(String),
    /// `127.0.0.1`, however it was written (`0x7F.1` too).
    Ipv4(Ipv4Addr),
    /// `[::1]`.
    Ipv6(Ipv6Addr),
    /// The host of a scheme that browsers do not know, as in `git://Host/`: ASCII, and otherwise as it was given.
    Opaque(String),
    /// No name where there could be one, as in `file:///etc/hosts`.
    Empty,
}

impl Host {
    /// Reads the host of a URL whose scheme is [special](super::Url::is_special), such as `https`: a domain, or an address.
    ///
    /// ```
    /// use brightkiln::web::url::Host;
    ///
    /// assert_eq!(Host::parse("BÜCHER.example").unwrap().to_string(), "xn--bcher-kva.example");
    /// assert_eq!(Host::parse("0x7f.1").unwrap(), Host::Ipv4([127, 0, 0, 1].into()));
    /// assert!(Host::parse("a b").is_err());
    /// ```
    pub fn parse(text: &str) -> Result<Host, super::UrlError> {
        let mut issues = Issues::new(0);
        let host = if text.is_empty() { Err("host-missing") } else { host(text, 0, false, &mut issues) };
        host.map_err(|code| super::UrlError { code, offset: 0 })
    }

    /// The host for showing it: a domain in Unicode, where that is a good name, and anything else as it is.
    ///
    /// Letters of one script can look like those of another (`а` in `аpple.example`), so be careful with a name that someone
    /// is to trust.
    pub fn to_unicode(&self) -> String {
        match self {
            Host::Domain(d) => match to_unicode(d, &IdnaOptions::default()) {
                (name, None) => name,
                _ => d.clone(),
            },
            other => other.to_string(),
        }
    }
}

/// The host as it is in a URL: an IPv6 address in square brackets.
impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Host::Domain(s) | Host::Opaque(s) => f.write_str(s),
            Host::Ipv4(a) => write!(f, "{a}"),
            Host::Ipv6(a) => {
                let mut out = String::from("[");
                ipv6_to(a.segments(), &mut out);
                out.push(']');
                f.write_str(&out)
            }
            Host::Empty => Ok(()),
        }
    }
}

/// (Not as `std` writes it, which has the last two pieces of some addresses as an IPv4 one.)
fn ipv6_to(pieces: [u16; 8], out: &mut String) {
    // The longest run of zeros, the first of such, if longer than one.
    let (mut from, mut len) = (8, 1);
    let mut start = 0;
    for (i, p) in pieces.iter().enumerate() {
        if *p != 0 {
            start = i + 1;
        } else if i + 1 - start > len {
            (from, len) = (start, i + 1 - start);
        }
    }
    let mut i = 0;
    while let Some(p) = pieces.get(i) {
        if i == from {
            out.push_str(if i == 0 { "::" } else { ":" });
            i += len;
            continue;
        }
        _ = write!(out, "{p:x}");
        if i < 7 {
            out.push(':');
        }
        i += 1;
    }
}

fn is_forbidden(c: char) -> bool {
    matches!(
        c,
        '\0' | '\t' | '\n' | '\r' | ' ' | '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
    )
}

fn is_forbidden_in_domain(c: char) -> bool {
    is_forbidden(c) || matches!(c, '\0'..='\x1F' | '%' | '\x7F')
}

/// The host parser, for text that is not empty. `at` is where it is in the text that `issues` are about.
pub(super) fn host(text: &str, at: usize, opaque: bool, issues: &mut Issues) -> Result<Host, &'static str> {
    if let Some(rest) = text.strip_prefix('[') {
        let inside = rest.strip_suffix(']').ok_or("IPv6-unclosed")?;
        return ipv6(inside.as_bytes(), at + 1, issues).map(|p| Host::Ipv6(p.into()));
    }
    if opaque {
        if text.contains(is_forbidden) {
            return Err("host-invalid-code-point");
        }
        issues.units(text, at);
        let mut out = String::with_capacity(text.len());
        encode_into(text, Set::Control, &mut out);
        return Ok(Host::Opaque(out));
    }
    let bytes = percent_decode(text);
    if bytes.len() != text.len() {
        issues.add("domain-percent-encoded", at);
    }
    let domain = String::from_utf8_lossy(&bytes);
    let ascii = domain_to_ascii(&domain, at, issues)?;
    if ends_in_a_number(&ascii) {
        if !domain.is_ascii() {
            issues.add("IPv4-non-ASCII-input", at);
        }
        return ipv4(&ascii, at, issues).map(|a| Host::Ipv4(a.into()));
    }
    Ok(Host::Domain(ascii))
}

fn domain_to_ascii(domain: &str, at: usize, issues: &mut Issues) -> Result<String, &'static str> {
    if issues.wanted() && to_ascii(domain, &IdnaOptions::strict()).is_err() {
        issues.add("domain-to-ASCII", at);
    }
    // ASCII is let through as it is, as some names on the web are no good Punycode.
    let out = if domain.is_ascii() {
        domain.to_ascii_lowercase()
    } else {
        to_ascii(domain, &IdnaOptions::default()).map_err(|_| "domain-to-ASCII")?
    };
    if out.is_empty() {
        return Err("domain-to-ASCII");
    }
    if out.contains(is_forbidden_in_domain) {
        return Err("domain-invalid-code-point");
    }
    Ok(out)
}

fn ends_in_a_number(domain: &str) -> bool {
    let domain = domain.strip_suffix('.').unwrap_or(domain);
    let last = domain.rsplit('.').next().unwrap_or("");
    !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) || ipv4_number(last).is_some()
}

/// A number and whether it is not decimal. What is over 32 bits is as good as the largest number.
fn ipv4_number(text: &str) -> Option<(u64, bool)> {
    let (digits, radix) = match text.as_bytes() {
        [] => return None,
        [b'0', b'x' | b'X', ..] => (&text[2..], 16),
        [b'0', _, ..] => (&text[1..], 8),
        _ => (text, 10),
    };
    let mut n = 0u64;
    for c in digits.chars() {
        n = (n * u64::from(radix) + u64::from(c.to_digit(radix)?)).min(1 << 40);
    }
    Some((n, radix != 10))
}

fn ipv4(text: &str, at: usize, issues: &mut Issues) -> Result<u32, &'static str> {
    let mut parts: Vec<&str> = text.splitn(6, '.').collect();
    if parts.last().is_some_and(|p| p.is_empty()) {
        issues.add("IPv4-empty-part", at);
        if parts.len() > 1 {
            parts.pop();
        }
    }
    if parts.len() > 4 {
        return Err("IPv4-too-many-parts");
    }
    if parts.len() < 4 {
        issues.add("IPv4-too-few-parts", at);
    }
    let mut numbers = Vec::with_capacity(4);
    for part in parts {
        let (n, odd) = ipv4_number(part).ok_or("IPv4-non-numeric-part")?;
        if odd {
            issues.add("IPv4-non-decimal-part", at);
        }
        numbers.push(n);
    }
    if numbers.iter().any(|n| *n > 255) {
        issues.add("IPv4-out-of-range-part", at);
    }
    let last = numbers.pop().unwrap_or(0);
    if numbers.iter().any(|n| *n > 255) || last >= 1 << (8 * (4 - numbers.len())) {
        return Err("IPv4-out-of-range-part");
    }
    let mut address = last;
    for (i, n) in numbers.iter().enumerate() {
        address += n << (8 * (3 - i));
    }
    Ok(address as u32)
}

fn ipv6(text: &[u8], at: usize, issues: &mut Issues) -> Result<[u16; 8], &'static str> {
    let mut address = [0u16; 8];
    let (mut piece, mut compress, mut i) = (0, None, 0);
    if text.first() == Some(&b':') {
        if text.get(1) != Some(&b':') {
            return Err("IPv6-invalid-compression");
        }
        i = 2;
        piece = 1;
        compress = Some(1);
    }
    while let Some(&c) = text.get(i) {
        if piece == 8 {
            return Err("IPv6-too-many-pieces");
        }
        if c == b':' {
            if compress.is_some() {
                return Err("IPv6-multiple-compression");
            }
            i += 1;
            piece += 1;
            compress = Some(piece);
            continue;
        }
        let from = i;
        let mut value = 0u16;
        while let Some(d) = text.get(i).filter(|_| i < from + 4).and_then(|c| char::from(*c).to_digit(16)) {
            value = value << 4 | d as u16;
            i += 1;
        }
        let len = i - from;
        match text.get(i) {
            Some(b'.') => {
                if len == 0 {
                    return Err("IPv4-in-IPv6-invalid-code-point");
                }
                if piece > 6 {
                    return Err("IPv4-in-IPv6-too-many-pieces");
                }
                let [a, b, c, d] = ipv4_in_ipv6(&text[from..])?;
                address[piece] = u16::from_be_bytes([a, b]);
                address[piece + 1] = u16::from_be_bytes([c, d]);
                piece += 2;
                break;
            }
            Some(b':') => {
                i += 1;
                if i == text.len() {
                    return Err("IPv6-invalid-code-point");
                }
            }
            Some(_) => return Err("IPv6-invalid-code-point"),
            None => {}
        }
        if len > 1 && u32::from(value) < 1 << (4 * (len - 1)) {
            issues.add("IPv6-piece-leading-zero", at + from);
        }
        address[piece] = value;
        piece += 1;
    }
    match compress {
        Some(from) => {
            // What is after the `::` goes to the end.
            address[from..].rotate_right(8 - piece);
        }
        None if piece != 8 => return Err("IPv6-too-few-pieces"),
        None => {}
    }
    Ok(address)
}

/// Four decimal numbers to the end of the text.
fn ipv4_in_ipv6(text: &[u8]) -> Result<[u8; 4], &'static str> {
    let mut out = [0; 4];
    let (mut seen, mut i) = (0, 0);
    while i < text.len() {
        if seen > 0 {
            if text[i] != b'.' || seen == 4 {
                return Err("IPv4-in-IPv6-invalid-code-point");
            }
            i += 1;
        }
        let mut value: Option<u16> = None;
        while let Some(d) = text.get(i).filter(|c| c.is_ascii_digit()) {
            let d = u16::from(d - b'0');
            value = match value {
                None => Some(d),
                Some(0) => return Err("IPv4-in-IPv6-invalid-code-point"),
                Some(v) => Some(v * 10 + d),
            };
            if value > Some(255) {
                return Err("IPv4-in-IPv6-out-of-range-part");
            }
            i += 1;
        }
        out[seen] = value.ok_or("IPv4-in-IPv6-invalid-code-point")? as u8;
        seen += 1;
    }
    if seen == 4 {
        Ok(out)
    } else {
        Err("IPv4-in-IPv6-too-few-parts")
    }
}
