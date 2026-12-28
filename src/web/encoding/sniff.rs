//! Finding the encoding a page says it is in: the HTML Standard's prescan of the first bytes.

use super::Encoding;

fn space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// A place in the bytes; `None` from any of its methods is the end of them, which ends the prescan.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip(&mut self, what: impl Fn(u8) -> bool) -> Option<()> {
        while what(self.peek()?) {
            self.at += 1;
        }
        Some(())
    }

    /// Whether the bytes from here are `text`, in any case.
    fn starts(&self, text: &[u8]) -> bool {
        self.bytes[self.at..].get(..text.len()).is_some_and(|b| b.eq_ignore_ascii_case(text))
    }

    /// "Get an attribute": its name and value in lower case, or `Some(None)` at the tag's end.
    fn attribute(&mut self) -> Option<Option<(Vec<u8>, Vec<u8>)>> {
        self.skip(|b| space(b) || b == b'/')?;
        if self.peek()? == b'>' {
            return Some(None);
        }
        let (mut name, mut value) = (Vec::new(), Vec::new());
        loop {
            match self.peek()? {
                b'=' if !name.is_empty() => break,
                b if space(b) => {
                    self.skip(space)?;
                    break;
                }
                b'/' | b'>' => return Some(Some((name, value))),
                b => name.push(b.to_ascii_lowercase()),
            }
            self.at += 1;
        }
        if self.peek()? != b'=' {
            return Some(Some((name, value)));
        }
        self.at += 1;
        self.skip(space)?;
        match self.peek()? {
            quote @ (b'"' | b'\'') => loop {
                self.at += 1;
                match self.peek()? {
                    b if b == quote => {
                        self.at += 1;
                        break;
                    }
                    b => value.push(b.to_ascii_lowercase()),
                }
            },
            _ => loop {
                match self.peek()? {
                    b if space(b) || b == b'>' => break,
                    b => value.push(b.to_ascii_lowercase()),
                }
                self.at += 1;
            },
        }
        Some(Some((name, value)))
    }

    /// The encoding a `<meta` names, from just after its name.
    fn meta(&mut self) -> Option<Option<Encoding>> {
        let mut seen: [bool; 3] = [false; 3];
        let (mut pragma, mut need_pragma, mut charset) = (false, None, None);
        while let Some((name, value)) = self.attribute()? {
            // only the first attribute of a name counts, and only these three matter
            let Some(which) = [&b"http-equiv"[..], b"content", b"charset"].iter().position(|n| *n == name) else {
                continue;
            };
            if std::mem::replace(&mut seen[which], true) {
                continue;
            }
            match which {
                0 => pragma |= value == b"content-type",
                1 if charset.is_none() => {
                    if let Some(e) = from_content(&value) {
                        (charset, need_pragma) = (Some(Some(e)), Some(true));
                    }
                }
                1 => {}
                _ => (charset, need_pragma) = (Some(label(&value)), Some(false)),
            }
        }
        Some(match (need_pragma, charset) {
            (Some(need), Some(Some(e))) if pragma || !need => Some(match e {
                Encoding::Utf16Be | Encoding::Utf16Le => Encoding::Utf8,
                Encoding::XUserDefined => Encoding::Windows1252,
                e => e,
            }),
            _ => None,
        })
    }

    fn prescan(&mut self) -> Option<Encoding> {
        if self.bytes.starts_with(b"<\0?\0x\0") {
            return Some(Encoding::Utf16Le);
        }
        if self.bytes.starts_with(b"\0<\0?\0x") {
            return Some(Encoding::Utf16Be);
        }
        loop {
            self.skip(|b| b != b'<')?;
            let next = self.bytes.get(self.at + 1).copied()?;
            let after = self.bytes.get(self.at + 2).copied();
            if self.starts(b"<!--") {
                // the end's hyphens can be the start's
                self.at += 4;
                while !(self.peek()? == b'>' && self.bytes[..self.at].ends_with(b"--")) {
                    self.at += 1;
                }
            } else if self.starts(b"<meta") && self.bytes.get(self.at + 5).is_some_and(|&b| space(b) || b == b'/') {
                self.at += 5;
                if let Some(found) = self.meta()? {
                    return Some(found);
                }
            } else if next.is_ascii_alphabetic() || (next == b'/' && after.is_some_and(|b| b.is_ascii_alphabetic())) {
                self.skip(|b| !space(b) && b != b'>')?;
                while self.attribute()?.is_some() {}
            } else if matches!(next, b'!' | b'/' | b'?') {
                self.skip(|b| b != b'>')?;
            }
            self.at += 1;
        }
    }
}

fn label(bytes: &[u8]) -> Option<Encoding> {
    std::str::from_utf8(bytes).ok().and_then(Encoding::from_label)
}

/// "Extracting a character encoding from a `meta` element", of its `content`.
pub(crate) fn from_content(content: &[u8]) -> Option<Encoding> {
    let mut rest = content;
    loop {
        let at = rest.windows(7).position(|w| w.eq_ignore_ascii_case(b"charset"))?;
        rest = rest[at + 7..].trim_ascii_start();
        if let [b'=', after @ ..] = rest {
            rest = after.trim_ascii_start();
            break;
        }
    }
    match rest {
        [quote @ (b'"' | b'\''), rest @ ..] => label(&rest[..rest.iter().position(|b| b == quote)?]),
        _ => label(rest.split(|&b| space(b) || b == b';').next()?),
    }
}

/// "Get an XML encoding": of `<?xml version="1.0" encoding="..."?>`.
fn from_xml(bytes: &[u8]) -> Option<Encoding> {
    let rest = bytes.strip_prefix(b"<?xml")?;
    let rest = &rest[..rest.iter().position(|&b| b == b'>')?];
    let after = |rest: &'_ [u8]| rest.iter().take_while(|&&b| b <= b' ').count();
    let rest = &rest[rest.windows(8).position(|w| w == b"encoding")? + 8..];
    let rest = rest[after(rest)..].strip_prefix(b"=")?;
    let [quote @ (b'"' | b'\''), rest @ ..] = &rest[after(rest)..] else { return None };
    let name = &rest[..rest.iter().position(|b| b == quote)?];
    if name.iter().any(|&b| b <= b' ') {
        return None;
    }
    label(name).map(|e| if matches!(e, Encoding::Utf16Be | Encoding::Utf16Le) { Encoding::Utf8 } else { e })
}

impl Encoding {
    /// The encoding an HTML page declares in these bytes, with `<meta charset>`, `<meta http-equiv>` or an XML
    /// declaration, found as the HTML Standard's prescan does. Browsers give it the page's first 1024 bytes, and use what
    /// it finds only when there is no byte order mark ([`Encoding::from_bom`]) and the server named no encoding.
    ///
    /// A page that says it is UTF-16 in bytes this can read is not: that gives UTF-8, as the standard has it.
    ///
    /// ```
    /// use brightkiln::web::encoding::Encoding;
    /// assert_eq!(Encoding::from_html(b"<!doctype html><meta charset=Shift_JIS>"), Some(Encoding::ShiftJis));
    /// assert_eq!(Encoding::from_html(b"<!-- <meta charset=Shift_JIS> -->"), None);
    /// ```
    pub fn from_html(bytes: &[u8]) -> Option<Encoding> {
        Scan { bytes, at: 0 }.prescan().or_else(|| from_xml(bytes))
    }
}
