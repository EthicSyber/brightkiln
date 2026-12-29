//! The basic URL parser (URL Standard, section 4.4), one state after another as the standard has them, so that each can be
//! compared with it. "Decrease pointer by 1" is a `continue` here, which looks at the same character again.

use super::super::encoding::Encoding;
use super::host::{host, Host};
use super::percent::{encode_in, encode_into, starts_with_hex, Set};
use super::{default_port, is_special, Url};
use std::borrow::Cow;

/// What is not as the standard wants it, by name, and where in the text that is read.
pub(super) struct Issues {
    most: usize,
    pub(super) list: Vec<(&'static str, usize)>,
}

impl Issues {
    pub(super) fn new(most: usize) -> Issues {
        Issues { most, list: Vec::new() }
    }

    /// Whether another is of interest.
    pub(super) fn wanted(&self) -> bool {
        self.list.len() < self.most
    }

    pub(super) fn add(&mut self, code: &'static str, at: usize) {
        if self.wanted() {
            self.list.push((code, at));
        }
    }

    /// A character that a URL cannot have, `rest` being the text from there.
    fn unit(&mut self, c: char, rest: &str, at: usize) {
        if self.wanted() && !is_url_char(c) && !(c == '%' && starts_with_hex(&rest.as_bytes()[1..])) {
            self.add("invalid-URL-unit", at);
        }
    }

    pub(super) fn units(&mut self, text: &str, at: usize) {
        if self.wanted() {
            text.char_indices().for_each(|(i, c)| self.unit(c, &text[i..], at + i));
        }
    }
}

/// A URL code point.
fn is_url_char(c: char) -> bool {
    match c {
        '\0'..='\x7F' => c.is_ascii_alphanumeric() || "!$&'()*+,-./:;=?@_~".contains(c),
        '\u{80}'..='\u{9F}' | '\u{FDD0}'..='\u{FDEF}' => false,
        c => c as u32 & 0xFFFE != 0xFFFE,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    SchemeStart,
    Scheme,
    NoScheme,
    SpecialRelativeOrAuthority,
    PathOrAuthority,
    Relative,
    RelativeSlash,
    SpecialAuthoritySlashes,
    SpecialAuthorityIgnoreSlashes,
    Authority,
    Host,
    Hostname,
    Port,
    File,
    FileSlash,
    FileHost,
    PathStart,
    Path,
    OpaquePath,
    Query,
    Fragment,
}

/// The text without line ends and tabs, which browsers drop from a URL wherever they are.
pub(super) fn without_breaks(text: &str) -> Cow<'_, str> {
    if text.contains(['\t', '\n', '\r']) {
        Cow::Owned(text.replace(['\t', '\n', '\r'], ""))
    } else {
        Cow::Borrowed(text)
    }
}

/// Two characters, a letter and `:` or `|`.
fn is_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [a, b':' | b'|'] if a.is_ascii_alphabetic())
}

fn starts_with_drive(text: &str) -> bool {
    match text.as_bytes() {
        [a, b':' | b'|', rest @ ..] if a.is_ascii_alphabetic() => {
            matches!(rest.first(), None | Some(b'/' | b'\\' | b'?' | b'#'))
        }
        _ => false,
    }
}

/// The first segment of a file's path, with its `/`, if it is a drive such as `/C:`.
fn drive_of(path: &str) -> Option<&str> {
    let first = path.get(..3)?;
    let rest = &path[3..];
    let good = first.starts_with('/') && first.ends_with(':') && first.as_bytes()[1].is_ascii_alphabetic();
    (good && (rest.is_empty() || rest.starts_with('/'))).then_some(first)
}

/// Takes the last segment away, but not a file's drive.
fn shorten(url: &mut Url) {
    if url.scheme == "file" && url.path.len() == 3 && drive_of(&url.path).is_some() {
        return;
    }
    url.path.truncate(url.path.rfind('/').unwrap_or(0));
}

fn dots(segment: &str) -> usize {
    match segment.len() {
        1 | 3 if segment == "." || segment.eq_ignore_ascii_case("%2e") => 1,
        2 | 4 | 6 => {
            let first = if segment.starts_with('.') { 1 } else { 3 };
            match segment.split_at_checked(first) {
                Some((a, b)) if dots(a) == 1 && dots(b) == 1 => 2,
                _ => 0,
            }
        }
        _ => 0,
    }
}

/// Reads `text` into `url`, from the state given: the first, or that of the part to change (`change`). On an error in a
/// change, what is done until then stays, as the standard has it. The error comes with where it is.
pub(super) fn run(
    url: &mut Url,
    text: &str,
    base: Option<&Url>,
    encoding: Encoding,
    change: Option<State>,
    issues: &mut Issues,
) -> Result<(), (&'static str, usize)> {
    let changing = change.is_some();
    let mut state = change.unwrap_or(State::SchemeStart);
    let mut buffer = String::new();
    // Where the buffer's text started.
    let mut from = 0;
    let (mut seen_at, mut in_brackets, mut seen_password) = (false, false, false);
    let mut at = 0;
    loop {
        let rest = &text[at..];
        let c = rest.chars().next();
        let after = c.map_or("", |c| &rest[c.len_utf8()..]);
        let special = is_special(&url.scheme);
        // What ends a host or a port.
        let ends = matches!(c, None | Some('/' | '?' | '#')) || special && c == Some('\\');
        let fail = |code| Err((code, at));
        match state {
            State::SchemeStart => match c {
                Some(a) if a.is_ascii_alphabetic() => {
                    buffer.push(a.to_ascii_lowercase());
                    state = State::Scheme;
                }
                _ if changing => return fail("invalid-scheme"),
                _ => {
                    state = State::NoScheme;
                    continue;
                }
            },
            State::Scheme => match c {
                Some(a) if a.is_ascii_alphanumeric() || matches!(a, '+' | '-' | '.') => {
                    buffer.push(a.to_ascii_lowercase())
                }
                Some(':') => {
                    if changing {
                        let file = buffer == "file" && (url.has_credentials() || url.port.is_some());
                        if special != is_special(&buffer)
                            || file
                            || url.scheme == "file" && url.host == Some(Host::Empty)
                        {
                            return fail("scheme-does-not-fit");
                        }
                    }
                    url.scheme = std::mem::take(&mut buffer);
                    if changing {
                        if url.port == default_port(&url.scheme) {
                            url.port = None;
                        }
                        return Ok(());
                    }
                    let special = is_special(&url.scheme);
                    if url.scheme == "file" {
                        if !after.starts_with("//") {
                            issues.add("special-scheme-missing-following-solidus", at + 1);
                        }
                        state = State::File;
                    } else if special && base.is_some_and(|b| b.scheme == url.scheme) {
                        state = State::SpecialRelativeOrAuthority;
                    } else if special {
                        state = State::SpecialAuthoritySlashes;
                    } else if after.starts_with('/') {
                        state = State::PathOrAuthority;
                        at += 1;
                    } else {
                        url.opaque = true;
                        state = State::OpaquePath;
                    }
                }
                _ if changing => return fail("invalid-scheme"),
                _ => {
                    buffer.clear();
                    state = State::NoScheme;
                    at = 0;
                    continue;
                }
            },
            State::NoScheme => {
                let Some(base) = base.filter(|b| !b.opaque || c == Some('#')) else {
                    return fail("missing-scheme-non-relative-URL");
                };
                if base.opaque {
                    url.scheme.clone_from(&base.scheme);
                    url.path.clone_from(&base.path);
                    url.opaque = true;
                    url.query.clone_from(&base.query);
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                } else {
                    state = if base.scheme == "file" { State::File } else { State::Relative };
                    continue;
                }
            }
            State::SpecialRelativeOrAuthority => {
                if c == Some('/') && after.starts_with('/') {
                    state = State::SpecialAuthorityIgnoreSlashes;
                    at += 1;
                } else {
                    issues.add("special-scheme-missing-following-solidus", at);
                    state = State::Relative;
                    continue;
                }
            }
            State::PathOrAuthority => {
                if c == Some('/') {
                    state = State::Authority;
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::Relative => {
                // (there is a base in this state and the next)
                let Some(base) = base else { return fail("missing-scheme-non-relative-URL") };
                url.scheme.clone_from(&base.scheme);
                let special = is_special(&url.scheme);
                if c == Some('/') {
                    state = State::RelativeSlash;
                } else if special && c == Some('\\') {
                    issues.add("invalid-reverse-solidus", at);
                    state = State::RelativeSlash;
                } else {
                    url.take_authority(base);
                    url.path.clone_from(&base.path);
                    url.query.clone_from(&base.query);
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            shorten(url);
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                }
            }
            State::RelativeSlash => {
                if special && matches!(c, Some('/' | '\\')) {
                    if c == Some('\\') {
                        issues.add("invalid-reverse-solidus", at);
                    }
                    state = State::SpecialAuthorityIgnoreSlashes;
                } else if c == Some('/') {
                    state = State::Authority;
                } else {
                    let Some(base) = base else { return fail("missing-scheme-non-relative-URL") };
                    url.take_authority(base);
                    state = State::Path;
                    continue;
                }
            }
            State::SpecialAuthoritySlashes => {
                state = State::SpecialAuthorityIgnoreSlashes;
                if c == Some('/') && after.starts_with('/') {
                    at += 1;
                } else {
                    issues.add("special-scheme-missing-following-solidus", at);
                    continue;
                }
            }
            State::SpecialAuthorityIgnoreSlashes => {
                if !matches!(c, Some('/' | '\\')) {
                    state = State::Authority;
                    from = at;
                    continue;
                }
                issues.add("special-scheme-missing-following-solidus", at);
            }
            State::Authority => {
                if buffer.is_empty() {
                    from = at;
                }
                match c {
                    Some('@') => {
                        issues.add("invalid-credentials", at);
                        let mut text = buffer.as_str();
                        if seen_at {
                            // The `@` before was not the last.
                            url.credential(seen_password).push_str("%40");
                        }
                        seen_at = true;
                        if !seen_password {
                            if let Some((user, password)) = text.split_once(':') {
                                encode_into(user, Set::UserInfo, &mut url.username);
                                seen_password = true;
                                text = password;
                            }
                        }
                        encode_into(text, Set::UserInfo, url.credential(seen_password));
                        buffer.clear();
                    }
                    _ if ends => {
                        if seen_at && buffer.is_empty() {
                            return fail("host-missing");
                        }
                        at -= buffer.len();
                        buffer.clear();
                        state = State::Host;
                        continue;
                    }
                    Some(c) => buffer.push(c),
                    None => {}
                }
            }
            State::Host | State::Hostname => {
                if buffer.is_empty() {
                    from = at;
                }
                if changing && url.scheme == "file" {
                    state = State::FileHost;
                    continue;
                }
                match c {
                    Some(':') if !in_brackets => {
                        if buffer.is_empty() {
                            return fail("host-missing");
                        }
                        if change == Some(State::Hostname) {
                            return fail("host-invalid-code-point");
                        }
                        url.host = Some(host(&buffer, from, !special, issues).map_err(|code| (code, from))?);
                        buffer.clear();
                        state = State::Port;
                    }
                    _ if ends => {
                        let empty = buffer.is_empty();
                        if empty && (special || changing && (url.has_credentials() || url.port.is_some())) {
                            return fail("host-missing");
                        }
                        url.host = Some(if empty {
                            Host::Empty
                        } else {
                            host(&buffer, from, !special, issues).map_err(|code| (code, from))?
                        });
                        if changing {
                            return Ok(());
                        }
                        buffer.clear();
                        state = State::PathStart;
                        continue;
                    }
                    Some(c) => {
                        in_brackets = c == '[' || in_brackets && c != ']';
                        buffer.push(c);
                    }
                    None => {}
                }
            }
            State::Port => match c {
                Some(d) if d.is_ascii_digit() => buffer.push(d),
                _ if ends || changing => {
                    if !buffer.is_empty() {
                        let digits = buffer.trim_start_matches('0');
                        let port = if digits.is_empty() { Ok(0) } else { digits.parse::<u16>() };
                        let Ok(port) = port else { return fail("port-out-of-range") };
                        url.port = Some(port).filter(|p| Some(*p) != default_port(&url.scheme));
                        buffer.clear();
                        if changing {
                            return Ok(());
                        }
                    }
                    if changing {
                        return fail("port-invalid");
                    }
                    state = State::PathStart;
                    continue;
                }
                _ => return fail("port-invalid"),
            },
            State::File => {
                url.scheme.replace_range(.., "file");
                url.host = Some(Host::Empty);
                if matches!(c, Some('/' | '\\')) {
                    if c == Some('\\') {
                        issues.add("invalid-reverse-solidus", at);
                    }
                    state = State::FileSlash;
                } else if let Some(base) = base.filter(|b| b.scheme == "file") {
                    url.host.clone_from(&base.host);
                    url.path.clone_from(&base.path);
                    url.query.clone_from(&base.query);
                    match c {
                        Some('?') => {
                            url.query = Some(String::new());
                            state = State::Query;
                        }
                        Some('#') => {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                        Some(_) => {
                            url.query = None;
                            if starts_with_drive(rest) {
                                issues.add("file-invalid-Windows-drive-letter", at);
                                url.path.clear();
                            } else {
                                shorten(url);
                            }
                            state = State::Path;
                            continue;
                        }
                        None => {}
                    }
                } else {
                    state = State::Path;
                    continue;
                }
            }
            State::FileSlash => {
                if matches!(c, Some('/' | '\\')) {
                    if c == Some('\\') {
                        issues.add("invalid-reverse-solidus", at);
                    }
                    state = State::FileHost;
                } else {
                    if let Some(base) = base.filter(|b| b.scheme == "file") {
                        url.host.clone_from(&base.host);
                        if let Some(drive) = drive_of(&base.path).filter(|_| !starts_with_drive(rest)) {
                            url.path.push_str(drive);
                        }
                    }
                    state = State::Path;
                    continue;
                }
            }
            State::FileHost => {
                if buffer.is_empty() {
                    from = at;
                }
                match c {
                    None | Some('/' | '\\' | '?' | '#') => {
                        if !changing && is_drive(&buffer) {
                            // (which stays in the buffer: it is the path's first segment)
                            issues.add("file-invalid-Windows-drive-letter-host", from);
                            state = State::Path;
                            continue;
                        }
                        url.host = Some(if buffer.is_empty() {
                            Host::Empty
                        } else {
                            match host(&buffer, from, !special, issues).map_err(|code| (code, from))? {
                                Host::Domain(d) if d == "localhost" => Host::Empty,
                                h => h,
                            }
                        });
                        if changing {
                            return Ok(());
                        }
                        buffer.clear();
                        state = State::PathStart;
                        continue;
                    }
                    Some(c) => buffer.push(c),
                }
            }
            State::PathStart => {
                if special {
                    if c == Some('\\') {
                        issues.add("invalid-reverse-solidus", at);
                    }
                    state = State::Path;
                    if !matches!(c, Some('/' | '\\')) {
                        continue;
                    }
                } else if !changing && c == Some('?') {
                    url.query = Some(String::new());
                    state = State::Query;
                } else if !changing && c == Some('#') {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                } else if c.is_some() {
                    state = State::Path;
                    if c != Some('/') {
                        continue;
                    }
                } else if changing && url.host.is_none() {
                    url.path.push('/');
                }
            }
            State::Path => {
                let slash = c == Some('/') || special && c == Some('\\');
                match c {
                    Some(c) if !slash && (changing || !matches!(c, '?' | '#')) => {
                        issues.unit(c, rest, at);
                        encode_into(&rest[..c.len_utf8()], Set::Path, &mut buffer);
                    }
                    _ => {
                        if c == Some('\\') {
                            issues.add("invalid-reverse-solidus", at);
                        }
                        match dots(&buffer) {
                            0 => {
                                if url.scheme == "file" && url.path.is_empty() && is_drive(&buffer) {
                                    buffer.replace_range(1.., ":");
                                }
                                url.path.push('/');
                                url.path.push_str(&buffer);
                            }
                            n => {
                                if n == 2 {
                                    shorten(url);
                                }
                                if !slash {
                                    url.path.push('/');
                                }
                            }
                        }
                        buffer.clear();
                        if c == Some('?') {
                            url.query = Some(String::new());
                            state = State::Query;
                        } else if c == Some('#') {
                            url.fragment = Some(String::new());
                            state = State::Fragment;
                        }
                    }
                }
            }
            State::OpaquePath => match c {
                Some('?') => {
                    url.query = Some(String::new());
                    state = State::Query;
                }
                Some('#') => {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                }
                Some(' ') => {
                    issues.add("invalid-URL-unit", at);
                    url.path.push_str(if after.starts_with(['?', '#']) { "%20" } else { " " });
                }
                Some(c) => {
                    issues.unit(c, rest, at);
                    encode_into(&rest[..c.len_utf8()], Set::Control, &mut url.path);
                }
                None => {}
            },
            State::Query => {
                // All of it at once: an encoder may have to know what came before.
                let len = if changing { rest.len() } else { rest.find('#').unwrap_or(rest.len()) };
                let query = &rest[..len];
                issues.units(query, at);
                let encoding =
                    if special && !matches!(url.scheme.as_str(), "ws" | "wss") { encoding } else { Encoding::Utf8 };
                let set = if special { Set::SpecialQuery } else { Set::Query };
                encode_in(encoding, query, set, url.query.get_or_insert_default());
                if len < rest.len() {
                    url.fragment = Some(String::new());
                    state = State::Fragment;
                    at += len + 1;
                    continue;
                }
                return Ok(());
            }
            State::Fragment => {
                issues.units(rest, at);
                encode_into(rest, Set::Fragment, url.fragment.get_or_insert_default());
                return Ok(());
            }
        }
        match c {
            Some(c) => at += c.len_utf8(),
            None => return Ok(()),
        }
    }
}
