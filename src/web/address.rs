//! Addresses and scripts in attributes: what templates and the sanitizer both have to know.

use super::url::{Url, UrlOptions};
use crate::data::DataError;

fn fail<T>(message: impl Into<String>) -> Result<T, DataError> {
    Err(DataError::plain(message))
}

/// Whether what is in an attribute is run: by browsers, or by Vue, Alpine, Angular or htmx in a page that has one of them.
pub(super) fn runs(name: &str) -> bool {
    const FRAMEWORKS: [&str; 7] = ["@", ":", "v-", "x-", "ng-", "hx-on", "hx-vals"];
    name.starts_with("on") || FRAMEWORKS.iter().any(|p| name.starts_with(p))
}

/// Whether an attribute has an address, on the elements that give it a meaning. (`srcset` has several.)
pub(super) fn is_address(name: &str) -> bool {
    matches!(
        name,
        "href"
            | "xlink:href"
            | "src"
            | "action"
            | "formaction"
            | "cite"
            | "poster"
            | "data"
            | "background"
            | "longdesc"
            | "manifest"
            | "codebase"
            | "classid"
            | "archive"
            | "icon"
            | "profile"
            | "lowsrc"
            | "dynsrc"
    )
}

/// Where a page could be. An address that means the same place in both is not one of its own site. (`https:a` is one in a page
/// that came over HTTPS, and another site in one that did not.)
pub(super) const BASES: [&str; 2] = ["https://page.invalid/a/", "http://page.invalid/a/"];

pub(super) fn place(text: &str, base: &str) -> Option<Url> {
    let base = Url::parse(base).ok()?;
    Url::parse_with(text, &UrlOptions { base: Some(&base), ..Default::default() }).ok()
}

/// Checks an address that is all a value's: on the page's own site, or with a scheme of the list.
pub(super) fn check_address(text: &str, code: bool, schemes: &[String]) -> Result<(), DataError> {
    for base in BASES {
        let Some(url) = place(text, base) else { return fail(format!("{text:?} is not an address")) };
        let own = base.starts_with(&format!("{}:", url.scheme()))
            && url.host().is_some_and(|h| h.to_string() == "page.invalid")
            && url.port().is_none();
        if own {
            continue;
        }
        if code {
            return fail(format!(
                "the address {text:?} is of another site, and what is there would be run: write the site in the template"
            ));
        }
        if !schemes.iter().any(|s| s.eq_ignore_ascii_case(url.scheme())) {
            return fail(format!(
                "the address {text:?} has the scheme '{}', which is not one of those allowed",
                url.scheme()
            ));
        }
    }
    Ok(())
}

/// The addresses in a `srcset`, as browsers find them.
pub(super) fn addresses(set: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = set;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let url = &rest[..end];
        rest = &rest[end..];
        let bare = url.trim_end_matches(',');
        out.push(bare);
        if bare.len() == url.len() {
            // (a comma in brackets is no end)
            let mut depth = false;
            let end = rest.find(|c: char| {
                depth = (depth || c == '(') && c != ')';
                c == ',' && !depth
            });
            rest = &rest[end.unwrap_or(rest.len())..];
        }
    }
}
