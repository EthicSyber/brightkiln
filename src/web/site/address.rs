//! Addresses in a site: `guides/audio/`, `404.html`, `images/kiln.png`. They are plain text, without `%20` and the like.

use crate::data::DataError;
use crate::web::url::percent_encode;

/// Names that Windows keeps for devices.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Checks that an address can be a file on every system, and stays in the site.
pub(super) fn check(address: &str, page: bool) -> Result<(), DataError> {
    let fail = |why: &str| Err(DataError::plain(format!("the address {address:?} {why}")));
    if page {
        if address.is_empty() {
            return Ok(());
        }
        if address == "index.html" || address.ends_with("/index.html") {
            return fail("has 'index.html' at its end: leave that out");
        }
        if ![".html", ".htm", "/"].iter().any(|e| address.ends_with(e)) {
            return fail("is a page's, so it has to end with '/' or '.html'");
        }
    }
    if address.len() > 1000 || address.matches('/').count() > 100 {
        return fail("is too long: 1,000 bytes and 100 folders are the most");
    }
    let parts = if page { address.strip_suffix('/').unwrap_or(address) } else { address };
    for part in parts.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let port = stem.strip_prefix("com").or(stem.strip_prefix("lpt"));
        if part.is_empty() {
            return fail("has an empty part: it starts from the site's own, as in 'images/kiln.png'");
        } else if part == "." || part == ".." {
            return fail("has '.' or '..' in it");
        } else if let Some(c) = part.chars().find(|c| c.is_control() || "\\:*?\"<>|".contains(*c)) {
            return fail(&format!("has {c:?} in it, which not every system lets a file have"));
        } else if part.ends_with([' ', '.']) || part.starts_with(' ') {
            return fail("has a part that starts or ends with a space, or ends with a dot");
        } else if DEVICES.contains(&&*stem) || port.is_some_and(|p| p.len() == 1 && p != "0" && p.parse::<u8>().is_ok())
        {
            return fail(&format!("has the name {part:?} in it, which Windows keeps for a device"));
        } else if part.len() > 200 {
            return fail("has a part longer than 200 bytes");
        }
    }
    Ok(())
}

/// The file that is at an address.
pub(super) fn file(address: &str) -> String {
    match address.is_empty() || address.ends_with('/') {
        true => format!("{address}index.html"),
        false => address.to_string(),
    }
}

/// An address as it is in a URL.
pub(super) fn encoded(address: &str) -> String {
    address.split('/').map(percent_encode).collect::<Vec<_>>().join("/")
}

/// The shortest way from one address to another.
pub(super) fn relative(from: &str, to: &str) -> String {
    let folder = |a: &str| a.rfind('/').map_or(0, |i| i + 1);
    let (here, there) = (&from[..folder(from)], &to[..folder(to)]);
    let mut same = 0;
    for part in here.split_inclusive('/') {
        if !there[same..].starts_with(part) {
            break;
        }
        same += part.len();
    }
    let up = here[same..].matches('/').count();
    let way = format!("{}{}", "../".repeat(up), encoded(&to[same..]));
    if way.is_empty() {
        "./".to_string()
    } else {
        way
    }
}

/// A path that a link in a file names, from the folder that all of them are in; `None` if it leads out of that.
pub(super) fn beside(file: &str, link: &str) -> Option<String> {
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways() {
        for (from, to, way) in [
            ("", "", "./"),
            ("", "a/b/", "a/b/"),
            ("a/", "a/", "./"),
            ("a/b/", "", "../../"),
            ("a/b/", "a/c/", "../c/"),
            ("a/b/", "ab/c/", "../../ab/c/"),
            ("a/b/", "a/", "../"),
            ("a/b.html", "a/b.html", "b.html"),
            ("a/b.html", "a/", "./"),
            ("a/", "a/100% é.png", "100%25%20%C3%A9.png"),
        ] {
            assert_eq!(relative(from, to), way, "{from:?} to {to:?}");
        }
        assert_eq!(beside("docs/a.md", "../demos/./b.md").as_deref(), Some("demos/b.md"));
        assert_eq!(beside("a.md", "../b.md"), None);
    }

    #[test]
    fn which_addresses_can_be() {
        for good in ["", "a/", "a/b/", "404.html", "über uns/", "a.b/", "com/", "com0/", "x/console/"] {
            assert!(check(good, true).is_ok(), "{good}");
        }
        for bad in [
            "/",
            "/a/",
            "a",
            "a//b/",
            "../",
            "a/../b/",
            "./",
            "a?/",
            "a:b/",
            "a\\b/",
            "con/",
            "a/NUL.html",
            "lpt1/",
            "a. /",
            "index.html",
        ] {
            assert!(check(bad, true).is_err(), "{bad}");
        }
        assert!(check("a", false).is_ok() && check("", false).is_err() && check("a/", false).is_err());
        assert!(check(&"a".repeat(201), false).is_err());
    }
}
