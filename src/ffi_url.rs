//! The C API for URLs (`bk_url_*`) and international host names (`bk_idna_*`).
#![allow(clippy::missing_safety_doc)]

use crate::data::{DataError, Document, Value};
use crate::ffi_collide::{invalid, lock, out, yes};
use crate::ffi_data::*;
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_html::encoding_or_none;
use crate::ffi_tiles::text;
use crate::web::idna::{self, IdnaOptions};
use crate::web::url::{self, Host, Url, UrlError, UrlOptions, UrlParams, UrlPart};
use crate::{set_last_error, BK_OK};
use std::cell::Cell;
use std::os::raw::c_char;
use std::sync::Mutex;

/// The parts of a URL as scripts in a page see them (`bk_url_get`, `bk_url_set`): all of it.
pub const BK_URL_HREF: u32 = 0;
/// `https://example.org:8080`, which cannot be set; `null` if there is nothing to go by.
pub const BK_URL_ORIGIN: u32 = 1;
/// `https:`, with the colon.
pub const BK_URL_PROTOCOL: u32 = 2;
/// The user name, in `%XX`.
pub const BK_URL_USERNAME: u32 = 3;
/// The password, in `%XX`.
pub const BK_URL_PASSWORD: u32 = 4;
/// `example.org:8080`.
pub const BK_URL_HOST: u32 = 5;
/// `example.org`.
pub const BK_URL_HOSTNAME: u32 = 6;
/// `8080`; empty if it is the scheme's own.
pub const BK_URL_PORT: u32 = 7;
/// `/docs/`.
pub const BK_URL_PATHNAME: u32 = 8;
/// `?q=1`, with the question mark.
pub const BK_URL_SEARCH: u32 = 9;
/// `#top`.
pub const BK_URL_HASH: u32 = 10;

/// `BkUrlInfo.host_kind`: there is no host.
pub const BK_URL_HOST_NONE: u32 = 0;
/// A domain.
pub const BK_URL_HOST_DOMAIN: u32 = 1;
/// An IPv4 address.
pub const BK_URL_HOST_IPV4: u32 = 2;
/// An IPv6 address.
pub const BK_URL_HOST_IPV6: u32 = 3;
/// The host of a scheme that browsers do not know, as it was given.
pub const BK_URL_HOST_OPAQUE: u32 = 4;
/// No name where there could be one, as in `file:///etc/hosts`.
pub const BK_URL_HOST_EMPTY: u32 = 5;

/// Host names: no label may start or end with a hyphen or have two at its third and fourth place.
pub const BK_IDNA_CHECK_HYPHENS: u32 = 1;
/// Host names: labels with right-to-left letters keep the rules that let them be read in one way only.
pub const BK_IDNA_CHECK_BIDI: u32 = 2;
/// Host names: invisible joiners are only where they change how letters look.
pub const BK_IDNA_CHECK_JOINERS: u32 = 4;
/// Host names: of ASCII only letters, digits and hyphens are good.
pub const BK_IDNA_STD3: u32 = 8;
/// Host names, in `bk_idna_to_ascii`: labels have 1 to 63 characters, and the name at most 253.
pub const BK_IDNA_CHECK_LENGTH: u32 = 16;
/// What browsers ask of host names: `BK_IDNA_CHECK_BIDI` and `BK_IDNA_CHECK_JOINERS`.
pub const BK_IDNA_DEFAULT: u32 = 6;
/// All of the checks: names as the DNS has them.
pub const BK_IDNA_STRICT: u32 = 31;

/// A URL, always a whole one. Free with `bk_url_free`.
#[allow(dead_code)]
pub struct BkUrl {
    _private: [u8; 0],
}

/// What a URL is like, beside its parts.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkUrlInfo {
    /// A `BK_URL_HOST_*`.
    pub host_kind: u32,
    /// The host's address: 4 bytes for `BK_URL_HOST_IPV4`, 16 for `BK_URL_HOST_IPV6`, the first byte first.
    pub address: [u8; 16],
    /// The port that is written, or -1.
    pub port: i32,
    /// The port that is written, else the scheme's own (443 for `https`), or -1.
    pub port_or_default: i32,
    /// 1 if the scheme is one with rules of its own in browsers: `http`, `https`, `ws`, `wss`, `ftp` or `file`.
    pub is_special: u8,
    /// 1 if the path is one text and no list, as in `mailto:a@example.org`.
    pub is_opaque: u8,
    /// 1 if there is a `?`, even with nothing after it.
    pub has_query: u8,
    /// 1 if there is a `#`, even with nothing after it.
    pub has_fragment: u8,
}

static URLS: Mutex<Option<Table<Url>>> = Mutex::new(None);

thread_local! {
    /// The name of the error of the last call here on this thread, if it was one of a URL.
    static CODE: Cell<&'static str> = const { Cell::new("") };
}

fn urun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    CODE.set("");
    drun(f)
}

/// Keeps a URL's error, for text that is no URL (`decode`) or a part that cannot be so (`bad`).
fn url_error(e: UrlError, keep: fn(DataError) -> i32) -> i32 {
    let code = keep(DataError { offset: e.offset as u64, ..DataError::plain(e.message()) });
    set_last_error(e.to_string());
    CODE.set(e.code);
    code
}

fn with_url(u: *const BkUrl, f: impl FnOnce(&mut Url) -> Result<i32, i32>) -> i32 {
    urun(|| {
        let h = find(&URLS, u as usize, "URL")?;
        let mut g = lock(&h);
        f(&mut g)
    })
}

/// The URL that another is relative to, copied so that only one is locked at a time.
fn base_arg(base: *const BkUrl) -> Result<Option<Url>, i32> {
    if base.is_null() {
        return Ok(None);
    }
    let h = find(&URLS, base as usize, "URL")?;
    let u = lock(&h).clone();
    Ok(Some(u))
}

fn part_arg(part: u32) -> Result<UrlPart, i32> {
    UrlPart::try_from(part).map_err(|e| invalid(format!("{} (a BK_URL_*)", e.message)))
}

fn text_doc(items: impl Iterator<Item = Value>) -> Result<Document, i32> {
    let mut d = Document::new();
    let root = d.root();
    d.set(root, Value::Array(items.collect())).map_err(bad)?;
    Ok(d)
}

// ------------------------------------------------------------------ URLs

/// Reads a URL (UTF-8) exactly as browsers do, into a new handle. `base` (null: none) is what a relative URL such as `../a` is
/// relative to. `encoding` is that of the page the URL is in, which its query is written in (`BK_ENCODING_NONE`: UTF-8).
///
/// Text that is no URL gives `BK_ERR_DECODE`, with the byte offset in `bk_data_error_position` and the error's name in
/// `bk_url_error_code`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_parse(
    s: *const c_char,
    len: usize,
    base: *const BkUrl,
    encoding: u32,
    out_url: *mut *mut BkUrl,
) -> i32 {
    urun(|| {
        let o = out(out_url, "the new URL")?;
        let t = text(s, len, "URL")?;
        let base = base_arg(base)?;
        let encoding = encoding_or_none(encoding, "encoding")?.unwrap_or_default();
        let opts = UrlOptions { base: base.as_ref(), encoding, max_errors: 0 };
        let u = Url::parse_with(t, &opts).map_err(|e| url_error(e, decode))?;
        *o = add(&URLS, u) as *mut BkUrl;
        Ok(BK_OK)
    })
}

/// Lists what in a URL is not as the standard wants it, though most of it is repaired: 1 if it is a URL all the same, or 0. The
/// new document is an array of up to `max_errors` objects with `code` (the standard's name), `offset` (in bytes) and
/// `message`; when it is no URL, only the error that makes it none. The other arguments are as for `bk_url_parse`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_check(
    s: *const c_char,
    len: usize,
    base: *const BkUrl,
    encoding: u32,
    max_errors: usize,
    out_doc: *mut *mut BkDataDoc,
) -> i32 {
    urun(|| {
        let o = out(out_doc, "the new document")?;
        let t = text(s, len, "URL")?;
        let base = base_arg(base)?;
        let encoding = encoding_or_none(encoding, "encoding")?.unwrap_or_default();
        let found = Url::parse_report(t, &UrlOptions { base: base.as_ref(), encoding, max_errors });
        let good = found.is_ok();
        let errors = found.map_or_else(|e| vec![e], |f| f.1);
        *o = add_doc(text_doc(errors.into_iter().map(|e| {
            Value::Object(vec![
                ("code".into(), Value::String(e.code.into())),
                ("offset".into(), Value::Int(e.offset as i64)),
                ("message".into(), Value::String(e.message().into())),
            ])
        }))?);
        Ok(yes(good))
    })
}

/// The name of the last URL call's error on this thread, such as `host-missing` (the URL Standard's; for a part that cannot be
/// changed there are `invalid-scheme`, `scheme-does-not-fit` and `cannot-have-this-part` too), or empty. Writes up to `cap` bytes
/// and the full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_error_code(buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    bytes_out(CODE.get().as_bytes(), buf, cap, len);
    BK_OK
}

/// Makes a copy of a URL. Free it with `bk_url_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_clone(url: *const BkUrl, out_url: *mut *mut BkUrl) -> i32 {
    with_url(url, |u| {
        *out(out_url, "the new URL")? = add(&URLS, u.clone()) as *mut BkUrl;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_url_free(url: *mut BkUrl) -> i32 {
    if url.is_null() {
        return BK_OK;
    }
    crate::ffi_imaging::free_keep(&URLS, url as usize, "URL")
}

/// How many URLs are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_url_live_handles() -> usize {
    table(&URLS, |t| t.len())
}

/// Writes a part of the URL (a `BK_URL_*`), as a script in a page gets it: ASCII, up to `cap` bytes and the full length to
/// `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_get(url: *const BkUrl, part: u32, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_url(url, |u| {
        out(len, "the length")?;
        bytes_out(u.get(part_arg(part)?).as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Changes a part of the URL (UTF-8) exactly as a script in a page does: `BK_URL_SEARCH` with or without the `?`, and empty to
/// take a part away. Where a page's script would see nothing happen, it gives `BK_ERR_INVALID`, and why in
/// `bk_url_error_code`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_set(url: *mut BkUrl, part: u32, s: *const c_char, len: usize) -> i32 {
    with_url(url, |u| {
        let t = text(s, len, "value")?;
        u.set(part_arg(part)?, t).map_err(|e| url_error(e, bad))?;
        Ok(BK_OK)
    })
}

/// Fills `*info` with what kind of URL and host it is.
#[no_mangle]
pub unsafe extern "C" fn bk_url_info(url: *const BkUrl, info: *mut BkUrlInfo) -> i32 {
    with_url(url, |u| {
        let o = out(info, "the info")?;
        let port = |p: Option<u16>| p.map_or(-1, i32::from);
        let mut address = [0; 16];
        let host_kind = match u.host() {
            None => BK_URL_HOST_NONE,
            Some(Host::Domain(_)) => BK_URL_HOST_DOMAIN,
            Some(Host::Ipv4(a)) => {
                address[..4].copy_from_slice(&a.octets());
                BK_URL_HOST_IPV4
            }
            Some(Host::Ipv6(a)) => {
                address = a.octets();
                BK_URL_HOST_IPV6
            }
            Some(Host::Opaque(_)) => BK_URL_HOST_OPAQUE,
            Some(Host::Empty) => BK_URL_HOST_EMPTY,
        };
        *o = BkUrlInfo {
            host_kind,
            address,
            port: port(u.port()),
            port_or_default: port(u.port_or_default()),
            is_special: u8::from(u.is_special()),
            is_opaque: u8::from(u.is_opaque()),
            has_query: u8::from(u.query().is_some()),
            has_fragment: u8::from(u.fragment().is_some()),
        };
        Ok(BK_OK)
    })
}

/// Writes the URL for showing it to someone (UTF-8): with a domain in Unicode, and without user name and password, which could
/// be taken for the host. It is not for reading again.
#[no_mangle]
pub unsafe extern "C" fn bk_url_display(url: *const BkUrl, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    with_url(url, |u| {
        out(len, "the length")?;
        bytes_out(u.to_display().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// The path's segments with their `%XX` decoded, as a new document: an array of strings, empty for an opaque path.
#[no_mangle]
pub unsafe extern "C" fn bk_url_segments(url: *const BkUrl, out_doc: *mut *mut BkDataDoc) -> i32 {
    with_url(url, |u| {
        let o = out(out_doc, "the new document")?;
        *o = add_doc(text_doc(u.segments().map(Value::String))?);
        Ok(BK_OK)
    })
}

/// Reads a query (UTF-8, without its `?`) as names and values, as forms write them: a new document, an array of arrays of a
/// name and a value.
#[no_mangle]
pub unsafe extern "C" fn bk_url_params_parse(s: *const c_char, len: usize, out_doc: *mut *mut BkDataDoc) -> i32 {
    urun(|| {
        let o = out(out_doc, "the new document")?;
        let params = UrlParams::parse(text(s, len, "query")?);
        let pair = |(n, v)| Value::Array(vec![Value::String(n), Value::String(v)]);
        *o = add_doc(text_doc(params.pairs.into_iter().map(pair))?);
        Ok(BK_OK)
    })
}

/// Writes names and values (`count` of them) as a query, without a `?`, as forms do: `a=1&b=x+y`. `encoding` is a page's
/// (`BK_ENCODING_NONE`: UTF-8). Up to `cap` bytes go to `buf`, the full length to `*len`; with `bk_url_set` it becomes a URL's.
#[no_mangle]
pub unsafe extern "C" fn bk_url_params_write(
    pairs: *const BkDataAttr,
    count: usize,
    encoding: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    urun(|| {
        out(len, "the length")?;
        let mut params = UrlParams::new();
        for p in slice(pairs, count, "pair")? {
            params.append(text(p.name, p.name_len, "name")?, text(p.value, p.value_len, "value")?);
        }
        let encoding = encoding_or_none(encoding, "encoding")?.unwrap_or_default();
        bytes_out(params.to_string_in(encoding).as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Writes any text (UTF-8) so that it can be one value in any part of a URL, as JavaScript's `encodeURIComponent` does: all but
/// letters, digits and `-_.!~*'()` as `%XX`.
#[no_mangle]
pub unsafe extern "C" fn bk_url_percent_encode(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    encoded_len: *mut usize,
) -> i32 {
    urun(|| {
        out(encoded_len, "the length")?;
        bytes_out(url::percent_encode(text(s, len, "text")?).as_bytes(), buf, cap, encoded_len);
        Ok(BK_OK)
    })
}

/// Writes the bytes that a text with `%XX` in it stands for. A `%` with something else after it stays.
#[no_mangle]
pub unsafe extern "C" fn bk_url_percent_decode(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    decoded_len: *mut usize,
) -> i32 {
    urun(|| {
        out(decoded_len, "the length")?;
        bytes_out(&url::percent_decode(text(s, len, "text")?), buf, cap, decoded_len);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ host names

fn idna_options(flags: u32) -> Result<IdnaOptions, i32> {
    if flags & !BK_IDNA_STRICT != 0 {
        return Err(invalid(format!("flags must be BK_IDNA_* values, not {flags:#x}")));
    }
    let on = |f| flags & f != 0;
    Ok(IdnaOptions {
        check_hyphens: on(BK_IDNA_CHECK_HYPHENS),
        check_bidi: on(BK_IDNA_CHECK_BIDI),
        check_joiners: on(BK_IDNA_CHECK_JOINERS),
        std3: on(BK_IDNA_STD3),
        check_length: on(BK_IDNA_CHECK_LENGTH),
    })
}

/// Writes a host name (UTF-8) as ASCII, its parts in Punycode after `xn--` where they need it: up to `cap` bytes to `buf`, full
/// length to `*ascii_len`. `flags` are `BK_IDNA_*` values added together, `BK_IDNA_DEFAULT` being what browsers ask. A text
/// that is no host name gives `BK_ERR_DECODE`.
#[no_mangle]
pub unsafe extern "C" fn bk_idna_to_ascii(
    name: *const c_char,
    len: usize,
    flags: u32,
    buf: *mut u8,
    cap: usize,
    ascii_len: *mut usize,
) -> i32 {
    urun(|| {
        out(ascii_len, "the length")?;
        let opts = idna_options(flags)?;
        let name = idna::to_ascii(text(name, len, "host name")?, &opts);
        let name = name.map_err(|e| decode(DataError::plain(e.to_string())))?;
        bytes_out(name.as_bytes(), buf, cap, ascii_len);
        Ok(BK_OK)
    })
}

/// Writes a host name in Unicode (UTF-8), for showing it: 1, or 0 when something is wrong with it, which
/// `bk_last_error_message` tells. What cannot be read is then left as it was, and it is safer to show the name that was given.
#[no_mangle]
pub unsafe extern "C" fn bk_idna_to_unicode(
    name: *const c_char,
    len: usize,
    flags: u32,
    buf: *mut u8,
    cap: usize,
    unicode_len: *mut usize,
) -> i32 {
    urun(|| {
        out(unicode_len, "the length")?;
        let opts = idna_options(flags)?;
        let (shown, error) = idna::to_unicode(text(name, len, "host name")?, &opts);
        bytes_out(shown.as_bytes(), buf, cap, unicode_len);
        if let Some(e) = &error {
            _ = decode(DataError::plain(e.to_string()));
        }
        Ok(yes(error.is_none()))
    })
}

/// Writes text (UTF-8) in Punycode (RFC 3492), without `xn--`. Text too long for it gives `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_idna_punycode_encode(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    code_len: *mut usize,
) -> i32 {
    urun(|| {
        out(code_len, "the length")?;
        let code = idna::punycode_encode(text(s, len, "text")?);
        let code = code.ok_or_else(|| bad(DataError::plain("the text is too long for Punycode")))?;
        bytes_out(code.as_bytes(), buf, cap, code_len);
        Ok(BK_OK)
    })
}

/// Reads Punycode (without `xn--`) as text, in UTF-8. What is no Punycode gives `BK_ERR_DECODE`.
#[no_mangle]
pub unsafe extern "C" fn bk_idna_punycode_decode(
    s: *const c_char,
    len: usize,
    buf: *mut u8,
    cap: usize,
    text_len: *mut usize,
) -> i32 {
    urun(|| {
        out(text_len, "the length")?;
        let t = idna::punycode_decode(text(s, len, "Punycode")?);
        let t = t.ok_or_else(|| decode(DataError::plain("that is no Punycode")))?;
        bytes_out(t.as_bytes(), buf, cap, text_len);
        Ok(BK_OK)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_have_the_constants_numbers() {
        let all = [
            (UrlPart::Href, BK_URL_HREF),
            (UrlPart::Origin, BK_URL_ORIGIN),
            (UrlPart::Protocol, BK_URL_PROTOCOL),
            (UrlPart::Username, BK_URL_USERNAME),
            (UrlPart::Password, BK_URL_PASSWORD),
            (UrlPart::Host, BK_URL_HOST),
            (UrlPart::Hostname, BK_URL_HOSTNAME),
            (UrlPart::Port, BK_URL_PORT),
            (UrlPart::Pathname, BK_URL_PATHNAME),
            (UrlPart::Search, BK_URL_SEARCH),
            (UrlPart::Hash, BK_URL_HASH),
        ];
        for (part, number) in all {
            assert_eq!((u32::from(part), UrlPart::try_from(number)), (number, Ok(part)));
        }
        assert!(UrlPart::try_from(11).is_err());
        assert_eq!(idna_options(BK_IDNA_DEFAULT), Ok(IdnaOptions::default()));
        assert_eq!(idna_options(BK_IDNA_STRICT), Ok(IdnaOptions::strict()));
        assert!(idna_options(32).is_err());
    }
}
