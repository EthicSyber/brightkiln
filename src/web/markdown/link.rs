//! What links are made of, in definitions and in text: labels, destinations, titles; character references and escapes; tags.
//! Everything here takes a text and a place in it, and gives the place after what it found.

use crate::data::named_reference;
use crate::unicode::fold_case;

/// The longest label.
const MAX_LABEL: usize = 999;
/// How deep `(` may nest in a destination without `<>`, so that no text is read over and over.
const MAX_PARENS: usize = 32;

pub(super) fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

fn at(s: &str, i: usize) -> u8 {
    s.as_bytes().get(i).copied().unwrap_or(0)
}

/// After spaces, at most one line end among them.
pub(super) fn skip_space(s: &str, mut i: usize) -> usize {
    let mut lines = 0;
    while matches!(at(s, i), b' ' | b'\t' | b'\n') {
        if at(s, i) == b'\n' {
            lines += 1;
            if lines == 2 {
                break;
            }
        }
        i += 1;
    }
    i
}

/// `[label]`, brackets included.
pub(super) fn label(s: &str, start: usize) -> Option<usize> {
    if at(s, start) != b'[' {
        return None;
    }
    let (mut i, mut chars, mut blank) = (start + 1, 0, true);
    loop {
        match at(s, i) {
            0 | b'[' => return None,
            b']' if blank => return None,
            b']' => return Some(i + 1),
            b'\\' if at(s, i + 1).is_ascii_punctuation() => {
                i += 2;
                chars += 2;
                blank = false;
            }
            b => {
                // (bytes in the middle of a character do not count)
                chars += usize::from(b & 0xC0 != 0x80);
                blank &= is_space(b);
                i += 1;
            }
        }
        if chars > MAX_LABEL {
            return None;
        }
    }
}

/// How a label is compared: without its brackets, spaces as one, whatever the case.
pub(super) fn normalize(label: &str) -> String {
    let inner = label.strip_prefix('[').and_then(|l| l.strip_suffix(']')).unwrap_or(label);
    let mut out = String::with_capacity(inner.len());
    for word in inner.split([' ', '\t', '\n']).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    fold_case(&out).into_owned()
}

/// An address, with or without `<>`. May be empty.
pub(super) fn destination(s: &str, start: usize) -> Option<(String, usize)> {
    let mut i = start;
    if at(s, i) == b'<' {
        i += 1;
        loop {
            match at(s, i) {
                0 | b'\n' | b'<' => return None,
                b'>' => return Some((address(&unescape(&s[start + 1..i])), i + 1)),
                b'\\' if at(s, i + 1).is_ascii_punctuation() => i += 2,
                _ => i += 1,
            }
        }
    }
    let mut open = 0;
    loop {
        match at(s, i) {
            b'\\' if at(s, i + 1).is_ascii_punctuation() => i += 1,
            b'(' if open == MAX_PARENS => return None,
            b'(' => open += 1,
            b')' if open == 0 => break,
            b')' => open -= 1,
            0..=b' ' | 0x7F => break,
            _ => {}
        }
        i += 1;
    }
    (open == 0).then(|| (address(&unescape(&s[start..i])), i))
}

/// A title in quotes or parentheses.
pub(super) fn title(s: &str, start: usize) -> Option<(String, usize)> {
    let end = match at(s, start) {
        b'(' => b')',
        q @ (b'"' | b'\'') => q,
        _ => return None,
    };
    let mut i = start + 1;
    loop {
        match at(s, i) {
            0 => return None,
            b if b == end => return Some((unescape(&s[start + 1..i]), i + 1)),
            b'(' if end == b')' => return None,
            b'\\' if at(s, i + 1).is_ascii_punctuation() => i += 2,
            _ => i += 1,
        }
    }
}

/// A definition, `[label]: address "title"`: its label as it is compared, address and title, and where the next line starts.
pub(super) fn definition(s: &str, start: usize) -> Option<(String, String, String, usize)> {
    let after = label(s, start)?;
    if at(s, after) != b':' {
        return None;
    }
    let from = skip_space(s, after + 1);
    let (dest, end) = destination(s, from)?;
    if end == from {
        return None;
    }
    let line_end = |i: usize| {
        let i = i + s[i..].bytes().take_while(|b| matches!(b, b' ' | b'\t')).count();
        match at(s, i) {
            b'\n' => Some(i + 1),
            _ => (i == s.len()).then_some(i),
        }
    };
    let next = skip_space(s, end);
    let titled = if next > end { title(s, next) } else { None };
    let titled = titled.and_then(|(t, i)| Some((t, line_end(i)?)));
    let (title, i) = match titled {
        Some(t) => t,
        None => (String::new(), line_end(end)?),
    };
    Some((normalize(&s[start..after]), dest, title, i))
}

/// A character reference: what it stands for.
pub(super) fn reference(s: &str, start: usize) -> Option<(String, usize)> {
    let rest = &s.as_bytes()[start + 1..];
    if rest.first() == Some(&b'#') {
        let hex = matches!(rest.get(1), Some(b'x' | b'X'));
        let (from, most) = if hex { (2, 6) } else { (1, 7) };
        let is_digit = |b: &&u8| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() };
        let n = rest[from..].iter().take(most + 1).take_while(is_digit).count();
        if n == 0 || n > most || rest.get(from + n) != Some(&b';') {
            return None;
        }
        let digits = &s[start + 1 + from..start + 1 + from + n];
        let code = u32::from_str_radix(digits, if hex { 16 } else { 10 }).unwrap_or(0);
        let c = char::from_u32(code).filter(|c| *c != '\0').unwrap_or(char::REPLACEMENT_CHARACTER);
        return Some((c.to_string(), start + 1 + from + n + 1));
    }
    // (the longest name has 31 letters)
    let n = rest.iter().take(32).take_while(|b| b.is_ascii_alphanumeric()).count();
    if n == 0 || rest.get(n) != Some(&b';') {
        return None;
    }
    let end = start + 1 + n + 1;
    let (first, second) = named_reference(&s[start + 1..end])?;
    Some((std::iter::once(first).chain(second).collect(), end))
}

/// Without backslashes before punctuation, and with what its character references stand for.
pub(super) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let (mut i, mut from) = (0, 0);
    while i < s.len() {
        match at(s, i) {
            b'\\' if at(s, i + 1).is_ascii_punctuation() => {
                out.push_str(&s[from..i]);
                from = i + 1;
                i += 2;
            }
            b'&' => match reference(s, i) {
                Some((c, end)) => {
                    out.push_str(&s[from..i]);
                    out.push_str(&c);
                    (i, from) = (end, end);
                }
                None => i += 1,
            },
            _ => i += 1,
        }
    }
    out.push_str(&s[from..]);
    out
}

/// An address with what no address can hold as `%XX`. What is written so already stays.
pub(super) fn address(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, &b) in s.as_bytes().iter().enumerate() {
        // (a `%` that begins no `%20` or the like stands for itself)
        let whole = |rest: &[u8]| rest.iter().take(2).filter(|b| b.is_ascii_hexdigit()).count() == 2;
        let kept = b != b'%' || whole(&s.as_bytes()[i + 1..]);
        if kept && (b.is_ascii_alphanumeric() || b"-_.+!*'(),%#@?=;:/&$~".contains(&b)) {
            out.push(char::from(b));
        } else {
            out.push('%');
            for d in [b >> 4, b & 15] {
                out.push(char::from(b"0123456789ABCDEF"[usize::from(d)]));
            }
        }
    }
    out
}

/// `<https://a.org>` or `<me@a.org>`: the address, whether it is mail's, and the place after it.
pub(super) fn autolink(s: &str, start: usize) -> Option<(&str, bool, usize)> {
    let b = &s.as_bytes()[start + 1..];
    let scheme = b.iter().take(33).take_while(|b| b.is_ascii_alphanumeric() || b"+.-".contains(b)).count();
    if (2..=32).contains(&scheme) && b[0].is_ascii_alphabetic() && b.get(scheme) == Some(&b':') {
        let n = b.iter().take_while(|b| **b > b' ' && !b"<>\x7F".contains(b)).count();
        return (b.get(n) == Some(&b'>')).then(|| (&s[start + 1..start + 1 + n], false, start + n + 2));
    }
    let local = b.iter().take_while(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(b)).count();
    if local == 0 || b.get(local) != Some(&b'@') {
        return None;
    }
    let host = b[local + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || b".-".contains(b)).count();
    let n = local + 1 + host;
    let good = |part: &[u8]| (1..=63).contains(&part.len()) && part[0] != b'-' && part[part.len() - 1] != b'-';
    let ok = b.get(n) == Some(&b'>') && b[local + 1..n].split(|b| *b == b'.').all(good);
    ok.then(|| (&s[start + 1..start + 1 + n], true, start + n + 2))
}

/// An opening or closing tag, from its `<`.
pub(super) fn tag(s: &str, start: usize) -> Option<usize> {
    let spaces = |mut i: usize| {
        while is_space(at(s, i)) {
            i += 1;
        }
        i
    };
    let mut i = start + 1;
    let closing = at(s, i) == b'/';
    i += usize::from(closing);
    if !at(s, i).is_ascii_alphabetic() {
        return None;
    }
    while at(s, i).is_ascii_alphanumeric() || at(s, i) == b'-' {
        i += 1;
    }
    if closing {
        i = spaces(i);
        return (at(s, i) == b'>').then_some(i + 1);
    }
    loop {
        let next = spaces(i);
        let b = at(s, next);
        if next == i || !(b.is_ascii_alphabetic() || b == b'_' || b == b':') {
            i = next;
            break;
        }
        i = next;
        while at(s, i).is_ascii_alphanumeric() || (at(s, i) != 0 && b"_.:-".contains(&at(s, i))) {
            i += 1;
        }
        let equals = spaces(i);
        if at(s, equals) != b'=' {
            continue;
        }
        i = spaces(equals + 1);
        match at(s, i) {
            q @ (b'"' | b'\'') => i += s[i + 1..].bytes().position(|b| b == q)? + 2,
            _ => {
                let n = s[i..].bytes().take_while(|b| !is_space(*b) && !b"\"'=<>`".contains(b)).count();
                if n == 0 {
                    return None;
                }
                i += n;
            }
        }
    }
    i += usize::from(at(s, i) == b'/');
    (at(s, i) == b'>').then_some(i + 1)
}
