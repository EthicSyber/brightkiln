//! URLs exactly as browsers read them ([the WHATWG's URL Standard](https://url.spec.whatwg.org/)): parsed, resolved against a
//! base, taken apart, changed and written.
//!
//! ```
//! use brightkiln::web::url::Url;
//!
//! let page = Url::parse("https://Example.org:443/docs/../guide/?lang=en#top").unwrap();
//! assert_eq!(page.to_string(), "https://example.org/guide/?lang=en#top");
//! assert_eq!((page.scheme(), page.path(), page.query()), ("https", "/guide/", Some("lang=en")));
//!
//! let link = page.join("img/kiln 1.png").unwrap();
//! assert_eq!(link.to_string(), "https://example.org/guide/img/kiln%201.png");
//! ```
//!
//! Most of what people type is a URL for a browser, as it repairs what it can; [`Url::parse_report`] lists what it did. What is
//! written reads as the same URL again, but for one oddity of the standard: `http://a/c|/` whose scheme is changed to `file` keeps
//! its `c|`, which is `c:` when it is read.

mod host;
mod params;
mod parse;
mod percent;

pub use host::Host;
pub use params::UrlParams;
pub use percent::{percent_decode, percent_encode};

use super::encoding::Encoding;
use crate::data::DataError;
use parse::{run, without_breaks, Issues, State};
use percent::{encode_into, Set};
use std::fmt::{self, Write};
use std::str::FromStr;

/// A URL, always a whole one: `images/a.png` alone is none, but [`Url::join`] makes one of it.
///
/// Its text (`to_string()`) is ASCII: host names are in Punycode and everything else in `%XX`. Two URLs are equal if they
/// have the same parts, and with that the same text.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Url {
    scheme: String,
    username: String,
    password: String,
    host: Option<Host>,
    port: Option<u16>,
    /// Every segment with a `/` before it, unless it is opaque.
    path: String,
    /// The path is one text and no list, as in `mailto:a@example.org`.
    opaque: bool,
    query: Option<String>,
    fragment: Option<String>,
}

/// How a URL is read.
#[derive(Clone, Copy, Debug, Default)]
pub struct UrlOptions<'a> {
    /// What a relative URL such as `../a` or `?page=2` is relative to.
    pub base: Option<&'a Url>,
    /// The encoding of the page that the URL is in, which its query is written in as browsers do (default UTF-8). Nothing
    /// else depends on it.
    pub encoding: Encoding,
    /// How many errors [`Url::parse_report`] lists (default 0).
    pub max_errors: usize,
}

/// Why a text is no URL, or something in one that is not as the standard wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UrlError {
    /// The error's name in the URL Standard, such as `host-missing` or `invalid-URL-unit`. For a part that cannot be changed
    /// there are more: `invalid-scheme`, `scheme-does-not-fit` and `cannot-have-this-part`.
    pub code: &'static str,
    /// Where it is, in bytes from the start of the text. What is wrong inside a host is said at the host's start.
    pub offset: usize,
}

impl UrlError {
    pub(crate) fn message(&self) -> &'static str {
        match self.code {
            "domain-to-ASCII" => "the host is no good international host name",
            "domain-invalid-code-point" | "host-invalid-code-point" => "the host has a character that no host can have",
            "domain-percent-encoded" => "the host has '%XX' in it",
            "IPv4-empty-part" => "the IPv4 address ends in a dot",
            "IPv4-too-few-parts" => "the IPv4 address has fewer than 4 parts",
            "IPv4-too-many-parts" => "the IPv4 address has more than 4 parts",
            "IPv4-non-numeric-part" => {
                "the host ends in a number, so it is an IPv4 address, but a part of it is no number"
            }
            "IPv4-non-decimal-part" => "the IPv4 address has a hexadecimal or octal number",
            "IPv4-out-of-range-part" => "the IPv4 address has a number that is too large",
            "IPv4-non-ASCII-input" => "the IPv4 address is not in ASCII",
            "IPv6-unclosed" => "the IPv6 address has no ']'",
            "IPv6-invalid-compression" => "the IPv6 address starts with a single ':'",
            "IPv6-too-many-pieces" | "IPv4-in-IPv6-too-many-pieces" => "the IPv6 address has more than 8 pieces",
            "IPv6-multiple-compression" => "the IPv6 address has '::' twice",
            "IPv6-invalid-code-point" => "the IPv6 address has a character that does not belong there",
            "IPv6-too-few-pieces" => "the IPv6 address has fewer than 8 pieces and no '::'",
            "IPv6-piece-leading-zero" => "the IPv6 address has a piece that starts with 0",
            "IPv4-in-IPv6-invalid-code-point" => {
                "the IPv4 address in the IPv6 one has a character that does not belong there"
            }
            "IPv4-in-IPv6-out-of-range-part" => "the IPv4 address in the IPv6 one has a number over 255",
            "IPv4-in-IPv6-too-few-parts" => "the IPv4 address in the IPv6 one has fewer than 4 parts",
            "invalid-URL-unit" => "this character has to be written as '%XX'",
            "special-scheme-missing-following-solidus" => "expected exactly '//' after the scheme",
            "missing-scheme-non-relative-URL" => {
                "expected a scheme such as 'https:', as there is no base to resolve this against"
            }
            "invalid-reverse-solidus" => "a '\\' where a '/' belongs",
            "invalid-credentials" => "a user name or a password in the URL",
            "host-missing" => "expected a host",
            "port-out-of-range" => "the port is over 65535",
            "port-invalid" => "the port is no number",
            "file-invalid-Windows-drive-letter" => "a Windows drive in a relative file URL",
            "file-invalid-Windows-drive-letter-host" => "a Windows drive where the host belongs",
            "invalid-scheme" => "a scheme is a letter and then letters, digits, '+', '-' and '.'",
            "scheme-does-not-fit" => "the URL has parts that this scheme does not go with",
            _ => "a URL of this kind cannot have this part",
        }
    }
}

/// Such as `byte 8: expected a host`.
impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "byte {}: {}", self.offset, self.message())
    }
}

impl std::error::Error for UrlError {}

/// The parts of a URL as scripts in a page see them (`url.pathname`), for [`Url::get`] and [`Url::set`]. Their numbers
/// (`u32::from`, and `UrlPart::try_from` back) are C's `BK_URL_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum UrlPart {
    /// All of it.
    Href,
    /// `https://example.org:8080`: what browsers go by to keep pages apart; `null` if there is nothing to go by. It cannot be
    /// set.
    Origin,
    /// `https:`, with the colon.
    Protocol,
    /// The user name, in `%XX`.
    Username,
    /// The password, in `%XX`.
    Password,
    /// `example.org:8080`.
    Host,
    /// `example.org`.
    Hostname,
    /// `8080`; empty if it is the scheme's own.
    Port,
    /// `/docs/`.
    Pathname,
    /// `?q=1`, with the question mark; empty if there is nothing after it.
    Search,
    /// `#top`; empty if there is nothing after the `#`.
    Hash,
}

impl From<UrlPart> for u32 {
    fn from(p: UrlPart) -> u32 {
        p as u32
    }
}

impl TryFrom<u32> for UrlPart {
    type Error = DataError;

    fn try_from(n: u32) -> Result<UrlPart, DataError> {
        use UrlPart::*;
        let all = [Href, Origin, Protocol, Username, Password, Host, Hostname, Port, Pathname, Search, Hash];
        all.get(n as usize).copied().ok_or_else(|| DataError::plain(format!("no part of a URL has the number {n}")))
    }
}

const NO_SUCH_PART: UrlError = UrlError { code: "cannot-have-this-part", offset: 0 };

fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "file" | "ws" | "wss" | "ftp")
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "ftp" => Some(21),
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    }
}

impl Url {
    fn empty() -> Url {
        Url {
            scheme: String::new(),
            username: String::new(),
            password: String::new(),
            host: None,
            port: None,
            path: String::new(),
            opaque: false,
            query: None,
            fragment: None,
        }
    }

    /// Reads a whole URL.
    ///
    /// ```
    /// use brightkiln::web::url::Url;
    ///
    /// assert_eq!(Url::parse(" HTTP://bücher.example ").unwrap().to_string(), "http://xn--bcher-kva.example/");
    /// let err = Url::parse("https://exa mple.org/").unwrap_err();
    /// assert_eq!(err.to_string(), "byte 8: the host has a character that no host can have");
    /// ```
    pub fn parse(text: &str) -> Result<Url, UrlError> {
        Url::parse_with(text, &UrlOptions::default())
    }

    /// Reads a URL as the options say: against a base, or in a page's encoding.
    ///
    /// ```
    /// use brightkiln::web::{encoding::Encoding, url::{Url, UrlOptions}};
    ///
    /// let base = Url::parse("https://example.org/a/").unwrap();
    /// let opts = UrlOptions { base: Some(&base), encoding: Encoding::Windows1252, ..Default::default() };
    /// assert_eq!(Url::parse_with("é?é", &opts).unwrap().to_string(), "https://example.org/a/%C3%A9?%E9");
    /// ```
    pub fn parse_with(text: &str, opts: &UrlOptions) -> Result<Url, UrlError> {
        Url::parse_report(text, &UrlOptions { max_errors: 0, ..*opts }).map(|(url, _)| url)
    }

    /// Reads a URL and lists what in it is not as the standard wants it, though browsers read it: as many as
    /// [`UrlOptions::max_errors`], in order.
    ///
    /// ```
    /// use brightkiln::web::url::{Url, UrlOptions};
    ///
    /// let opts = UrlOptions { max_errors: 10, ..Default::default() };
    /// let (url, errors) = Url::parse_report(r"https:\\example.org\a b", &opts).unwrap();
    /// assert_eq!(url.to_string(), "https://example.org/a%20b");
    /// assert_eq!(errors.last().unwrap().to_string(), "byte 21: this character has to be written as '%XX'");
    /// ```
    pub fn parse_report(text: &str, opts: &UrlOptions) -> Result<(Url, Vec<UrlError>), UrlError> {
        let ignored = |c: char| c <= ' ';
        let start = text.trim_start_matches(ignored);
        let lead = text.len() - start.len();
        let trimmed = start.trim_end_matches(ignored);
        let clean = without_breaks(trimmed);
        let is_break = |b: u8| matches!(b, b'\t' | b'\n' | b'\r');
        let mut issues = Issues::new(opts.max_errors);
        let mut url = Url::empty();
        let done = run(&mut url, &clean, opts.base, opts.encoding, None, &mut issues);
        let mut list = std::mem::take(&mut issues.list);
        if let Err(error) = done {
            list = vec![error];
        }
        list.sort_by_key(|(_, at)| *at);
        // Their places in `clean` as places in `text`.
        let mut kept = trimmed.bytes().enumerate().filter(|(_, b)| !is_break(*b)).map(|(i, _)| i);
        let (mut next, mut place) = (0, 0);
        let mut errors: Vec<UrlError> = Vec::with_capacity(list.len());
        for (code, at) in list {
            if clean.len() == trimmed.len() {
                place = at;
            } else if at >= next {
                place = kept.nth(at - next).unwrap_or(trimmed.len());
                next = at + 1;
            }
            errors.push(UrlError { code, offset: lead + place });
        }
        if done.is_err() {
            return Err(errors.remove(0));
        }
        if opts.max_errors > 0 {
            let mut outside = |offset| errors.push(UrlError { code: "invalid-URL-unit", offset });
            if lead > 0 {
                outside(0);
            }
            if trimmed.len() < start.len() {
                outside(lead + trimmed.len());
            }
            if let Some(at) = trimmed.bytes().position(is_break) {
                outside(lead + at);
            }
            errors.sort_by_key(|e| e.offset);
            errors.truncate(opts.max_errors);
        }
        Ok((url, errors))
    }

    /// Reads a URL that may be relative to this one, as a link in a page is to the page's.
    ///
    /// ```
    /// use brightkiln::web::url::Url;
    ///
    /// let page = Url::parse("https://example.org/a/b?c").unwrap();
    /// assert_eq!(page.join("../d").unwrap().to_string(), "https://example.org/d");
    /// assert_eq!(page.join("#e").unwrap().to_string(), "https://example.org/a/b?c#e");
    /// assert_eq!(page.join("//x.example").unwrap().to_string(), "https://x.example/");
    /// ```
    pub fn join(&self, text: &str) -> Result<Url, UrlError> {
        Url::parse_with(text, &UrlOptions { base: Some(self), ..UrlOptions::default() })
    }

    fn take_authority(&mut self, base: &Url) {
        self.username.clone_from(&base.username);
        self.password.clone_from(&base.password);
        self.host.clone_from(&base.host);
        self.port = base.port;
    }

    fn credential(&mut self, password: bool) -> &mut String {
        if password {
            &mut self.password
        } else {
            &mut self.username
        }
    }

    fn has_credentials(&self) -> bool {
        !self.username.is_empty() || !self.password.is_empty()
    }

    /// Whether it can have a user name, a password and a port.
    fn can_have_credentials(&self) -> bool {
        !matches!(self.host, None | Some(Host::Empty)) && self.scheme != "file"
    }

    /// The scheme, in small letters: `https`.
    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    /// Whether the scheme is `http`, `https`, `ws`, `wss`, `ftp` or `file`, whose URLs always have a host (`file` an empty one,
    /// mostly) and a path, and may have `\` for `/`.
    pub fn is_special(&self) -> bool {
        is_special(&self.scheme)
    }

    /// The user name, as it is in the URL (in `%XX`); empty if there is none.
    pub fn username(&self) -> &str {
        &self.username
    }

    /// The password, as it is in the URL (in `%XX`); empty if there is none.
    pub fn password(&self) -> &str {
        &self.password
    }

    /// The host. A URL such as `mailto:a@example.org` or `data:,a` has none.
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }

    /// The port, if it is not the scheme's own.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// The port to connect to: 443 for `https` if nothing else is said, and so on. `None` if the scheme has none of its own.
    pub fn port_or_default(&self) -> Option<u16> {
        self.port.or(default_port(&self.scheme))
    }

    /// The path, as it is in the URL (in `%XX`).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the path is one text with no segments, as in `mailto:a@example.org`. Nothing but a fragment is relative to such
    /// a URL, and its host and path cannot be changed.
    pub fn is_opaque(&self) -> bool {
        self.opaque
    }

    /// The path's segments, with their `%XX` read: of `/a%20b/c/` they are `a b`, `c` and an empty one. An opaque path has
    /// none. A segment can have a `/` in it, or be `..`, if it was written in `%XX`: be careful to make a file's name of them.
    pub fn segments(&self) -> impl Iterator<Item = String> + '_ {
        let list = if self.opaque { "" } else { &self.path };
        list.split('/').skip(1).map(|s| String::from_utf8_lossy(&percent_decode(s)).into_owned())
    }

    /// What is between `?` and `#`, as it is in the URL; `Some("")` if there is only the `?`.
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// The query's names and values.
    pub fn params(&self) -> UrlParams {
        UrlParams::parse(self.query().unwrap_or(""))
    }

    /// What is after the `#`, as it is in the URL; `Some("")` if there is only that.
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }

    /// `https://example.org:8080`: what browsers go by to keep pages apart. `None` (their `null`) for schemes that have no
    /// host to go by, `file` included; what is made from a page (`blob:https://example.org/...`) has the page's.
    pub fn origin(&self) -> Option<String> {
        match self.scheme.as_str() {
            "blob" => {
                let inner = Url::parse(&self.path).ok()?;
                matches!(inner.scheme(), "http" | "https").then(|| inner.origin())?
            }
            "http" | "https" | "ws" | "wss" | "ftp" => {
                let mut out = format!("{}://", self.scheme);
                self.host_to(&mut out);
                Some(out)
            }
            _ => None,
        }
    }

    /// The host and the port.
    fn host_to(&self, out: &mut String) {
        if let Some(host) = &self.host {
            _ = write!(out, "{host}");
        }
        if let Some(port) = self.port {
            _ = write!(out, ":{port}");
        }
    }

    fn write_to(&self, out: &mut String, host: &str) {
        out.push_str(&self.scheme);
        out.push(':');
        if self.host.is_some() {
            out.push_str("//");
            if self.has_credentials() {
                out.push_str(&self.username);
                if !self.password.is_empty() {
                    out.push(':');
                    out.push_str(&self.password);
                }
                out.push('@');
            }
            out.push_str(host);
            if let Some(port) = self.port {
                _ = write!(out, ":{port}");
            }
        } else if !self.opaque && self.path.starts_with("//") {
            // Or the path would be read as a host.
            out.push_str("/.");
        }
        out.push_str(&self.path);
        for (mark, part) in [('?', &self.query), ('#', &self.fragment)] {
            if let Some(part) = part {
                out.push(mark);
                out.push_str(part);
            }
        }
    }

    /// The URL for showing it to someone: with a domain in Unicode ([`Host::to_unicode`]) and without user name and password,
    /// which could be taken for the host. It is not for reading again.
    ///
    /// ```
    /// use brightkiln::web::url::Url;
    ///
    /// let url = Url::parse("https://example.com@xn--bcher-kva.example/a").unwrap();
    /// assert_eq!(url.to_display(), "https://bücher.example/a");
    /// ```
    pub fn to_display(&self) -> String {
        let shown = Url { username: String::new(), password: String::new(), ..self.clone() };
        let mut out = String::new();
        shown.write_to(&mut out, &self.host.as_ref().map(Host::to_unicode).unwrap_or_default());
        out
    }

    /// A part, as a script in a page gets it.
    ///
    /// ```
    /// use brightkiln::web::url::{Url, UrlPart};
    ///
    /// let url = Url::parse("https://example.org:8080/a?b#c").unwrap();
    /// assert_eq!(url.get(UrlPart::Host), "example.org:8080");
    /// assert_eq!(url.get(UrlPart::Search), "?b");
    /// ```
    pub fn get(&self, part: UrlPart) -> String {
        let marked = |mark: char, part: &Option<String>| match part.as_deref() {
            None | Some("") => String::new(),
            Some(p) => format!("{mark}{p}"),
        };
        match part {
            UrlPart::Href => self.to_string(),
            UrlPart::Origin => self.origin().unwrap_or_else(|| "null".into()),
            UrlPart::Protocol => format!("{}:", self.scheme),
            UrlPart::Username => self.username.clone(),
            UrlPart::Password => self.password.clone(),
            UrlPart::Host => {
                let mut out = String::new();
                self.host_to(&mut out);
                out
            }
            UrlPart::Hostname => self.host.as_ref().map(Host::to_string).unwrap_or_default(),
            UrlPart::Port => self.port.map(|p| p.to_string()).unwrap_or_default(),
            UrlPart::Pathname => self.path.clone(),
            UrlPart::Search => marked('?', &self.query),
            UrlPart::Hash => marked('#', &self.fragment),
        }
    }

    /// Changes a part exactly as a script in a page does (`url.host = "x:80"`), where what is wrong is passed over in silence:
    /// here it is told. What is after a good value is not looked at (`8080abc` is port 8080), and of `host:port` a good host
    /// is taken even if the port is wrong; otherwise an error leaves the URL as it was.
    ///
    /// ```
    /// use brightkiln::web::url::{Url, UrlPart};
    ///
    /// let mut url = Url::parse("https://example.org/a").unwrap();
    /// url.set(UrlPart::Search, "?q=a b").unwrap();
    /// url.set(UrlPart::Protocol, "http").unwrap();
    /// assert_eq!(url.to_string(), "http://example.org/a?q=a%20b");
    /// assert!(url.set(UrlPart::Hostname, "a b").is_err());
    /// ```
    pub fn set(&mut self, part: UrlPart, value: &str) -> Result<(), UrlError> {
        match part {
            UrlPart::Href => {
                *self = Url::parse(value)?;
                Ok(())
            }
            UrlPart::Origin => Err(NO_SUCH_PART),
            UrlPart::Protocol => self.change(&format!("{value}:"), State::SchemeStart),
            UrlPart::Username => self.set_username(value),
            UrlPart::Password => self.set_password(value),
            UrlPart::Host => self.set_host(value),
            UrlPart::Hostname if self.opaque => Err(NO_SUCH_PART),
            UrlPart::Hostname => self.change(value, State::Hostname),
            UrlPart::Port if !self.can_have_credentials() => Err(NO_SUCH_PART),
            UrlPart::Port if value.is_empty() => self.set_port(None),
            UrlPart::Port => self.change(value, State::Port),
            UrlPart::Pathname => self.set_path(value),
            UrlPart::Search | UrlPart::Hash => {
                let mark = if part == UrlPart::Search { '?' } else { '#' };
                let value = (!value.is_empty()).then(|| value.strip_prefix(mark).unwrap_or(value));
                if part == UrlPart::Search {
                    self.set_query(value);
                } else {
                    self.set_fragment(value);
                }
                Ok(())
            }
        }
    }

    fn change(&mut self, value: &str, state: State) -> Result<(), UrlError> {
        let clean = without_breaks(value);
        let done = run(self, &clean, None, Encoding::Utf8, Some(state), &mut Issues::new(0));
        done.map_err(|(code, offset)| UrlError { code, offset: offset.min(value.len()) })
    }

    /// Changes the scheme: `https`. Between those that are [special](Url::is_special) and others there is no change, nor to
    /// `file` with a port or a user name.
    pub fn set_scheme(&mut self, scheme: &str) -> Result<(), UrlError> {
        self.set(UrlPart::Protocol, scheme)
    }

    /// Changes the user name; an empty one takes it away. What cannot be in a URL becomes `%XX`, but a `%` stays.
    pub fn set_username(&mut self, name: &str) -> Result<(), UrlError> {
        if !self.can_have_credentials() {
            return Err(NO_SUCH_PART);
        }
        self.username.clear();
        encode_into(name, Set::UserInfo, &mut self.username);
        Ok(())
    }

    /// Changes the password; an empty one takes it away. What cannot be in a URL becomes `%XX`, but a `%` stays.
    pub fn set_password(&mut self, password: &str) -> Result<(), UrlError> {
        if !self.can_have_credentials() {
            return Err(NO_SUCH_PART);
        }
        self.password.clear();
        encode_into(password, Set::UserInfo, &mut self.password);
        Ok(())
    }

    /// Changes the host, and the port if there is one: `example.org`, `example.org:8080`, `[::1]`.
    pub fn set_host(&mut self, host: &str) -> Result<(), UrlError> {
        if self.opaque {
            return Err(NO_SUCH_PART);
        }
        self.change(host, State::Host)
    }

    /// Changes the port; `None` is the scheme's own.
    pub fn set_port(&mut self, port: Option<u16>) -> Result<(), UrlError> {
        if !self.can_have_credentials() {
            return Err(NO_SUCH_PART);
        }
        self.port = port.filter(|p| Some(*p) != default_port(&self.scheme));
        Ok(())
    }

    /// Changes the path. What cannot be in one becomes `%XX`, `?` and `#` included, but a `%` stays; `.` and `..` are worked
    /// out.
    pub fn set_path(&mut self, path: &str) -> Result<(), UrlError> {
        if self.opaque {
            return Err(NO_SUCH_PART);
        }
        self.path.clear();
        self.change(path, State::PathStart)
    }

    /// Changes the query, given without its `?`; `None` takes it away. What cannot be in one becomes `%XX`, but a `%` stays: for
    /// names and values with anything in them there is [`Url::set_params`].
    pub fn set_query(&mut self, query: Option<&str>) {
        self.query = None;
        if let Some(query) = query {
            // (which cannot fail)
            _ = self.change(query, State::Query);
        }
    }

    /// Changes the query to these names and values; none take it away.
    pub fn set_params(&mut self, params: &UrlParams) {
        self.query = Some(params.to_string()).filter(|q| !q.is_empty());
    }

    /// Changes the fragment, given without its `#`; `None` takes it away.
    pub fn set_fragment(&mut self, fragment: Option<&str>) {
        self.fragment = None;
        if let Some(fragment) = fragment {
            _ = self.change(fragment, State::Fragment);
        }
    }
}

/// The URL as text, in ASCII.
impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        self.write_to(&mut out, &self.host.as_ref().map(Host::to_string).unwrap_or_default());
        f.write_str(&out)
    }
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Url({:?})", self.to_string())
    }
}

/// [`Url::parse`].
impl FromStr for Url {
    type Err = UrlError;

    fn from_str(text: &str) -> Result<Url, UrlError> {
        Url::parse(text)
    }
}
