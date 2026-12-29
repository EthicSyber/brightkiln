//! `a=1&b=2`: `application/x-www-form-urlencoded` (URL Standard, section 5) and `URLSearchParams` (6.2).

use super::super::encoding::Encoding;
use super::percent::{encode_in, percent_decode, Set};
use std::fmt;

/// The names and values of a query, in order, as a form sends them. A name can be there more than once.
///
/// ```
/// use brightkiln::web::url::{Url, UrlParams};
///
/// let mut url = Url::parse("https://example.org/search?q=clay+pots&page=2").unwrap();
/// let mut params = url.params();
/// assert_eq!(params.get("q"), Some("clay pots"));
/// params.set("page", "3");
/// params.append("sort", "größe");
/// url.set_params(&params);
/// assert_eq!(url.query(), Some("q=clay+pots&page=3&sort=gr%C3%B6%C3%9Fe"));
///
/// let made: UrlParams = [("a", "1"), ("b", "x&y")].into_iter().collect();
/// assert_eq!(made.to_string(), "a=1&b=x%26y");
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct UrlParams {
    /// The names and values.
    pub pairs: Vec<(String, String)>,
}

impl UrlParams {
    /// No names yet.
    pub fn new() -> UrlParams {
        UrlParams::default()
    }

    /// Reads a query, without its `?`. This never fails: a part with no `=` is a name with an empty value, and bytes that are
    /// not UTF-8 are read as U+FFFD.
    pub fn parse(query: &str) -> UrlParams {
        let text = |part: &str| {
            let bytes = percent_decode(&part.replace('+', " "));
            String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
        };
        let parts = query.split('&').filter(|part| !part.is_empty());
        let pairs = parts.map(|part| part.split_once('=').unwrap_or((part, ""))).map(|(n, v)| (text(n), text(v)));
        UrlParams { pairs: pairs.collect() }
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The first value of that name.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.pairs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Every value of that name, in order.
    pub fn get_all<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a str> {
        let name = name.to_string();
        self.pairs.iter().filter(move |(n, _)| *n == name).map(|(_, v)| v.as_str())
    }

    /// Whether the name is there.
    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Adds one at the end, beside others of the same name.
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.pairs.push((name.into(), value.into()));
    }

    /// Gives the first of that name the value and removes the others, or adds one.
    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let (name, mut value) = (name.into(), Some(value.into()));
        self.pairs.retain_mut(|(n, v)| *n != name || value.take().map(|new| *v = new).is_some());
        if let Some(value) = value {
            self.pairs.push((name, value));
        }
    }

    /// Removes all of that name, and says how many there were.
    pub fn remove(&mut self, name: &str) -> usize {
        let before = self.pairs.len();
        self.pairs.retain(|(n, _)| n != name);
        before - self.pairs.len()
    }

    /// Sorts them by name, in the order that pages' scripts have (that of UTF-16); those of the same name stay in order.
    pub fn sort(&mut self) {
        self.pairs.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    }

    /// Written as a form in a page of another encoding sends it: a character the encoding lacks becomes `&#9731;`, with
    /// `%XX` for what is special in that.
    pub fn to_string_in(&self, encoding: Encoding) -> String {
        let mut out = String::new();
        for (name, value) in &self.pairs {
            if !out.is_empty() {
                out.push('&');
            }
            encode_in(encoding, name, Set::Form, &mut out);
            out.push('=');
            encode_in(encoding, value, Set::Form, &mut out);
        }
        out
    }
}

/// As a query, without the `?`.
impl fmt::Display for UrlParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_in(Encoding::Utf8))
    }
}

impl<N: Into<String>, V: Into<String>> FromIterator<(N, V)> for UrlParams {
    fn from_iter<I: IntoIterator<Item = (N, V)>>(pairs: I) -> UrlParams {
        UrlParams { pairs: pairs.into_iter().map(|(n, v)| (n.into(), v.into())).collect() }
    }
}
