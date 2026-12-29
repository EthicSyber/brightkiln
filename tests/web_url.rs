//! URLs and international host names: web-platform-tests' data, Unicode's IdnaTestV2.txt, Punycode against RFC 3492's own steps,
//! what the standard says by example, errors and their places, and the time hostile input takes.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, Node, ReadOptions};
use brightkiln::web::encoding::Encoding;
use brightkiln::web::idna::*;
use brightkiln::web::url::*;
use std::time::{Duration, Instant};

fn suites() -> Document {
    let gz = include_bytes!("assets/web/urls.json.gz");
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

fn suite<'a>(doc: &'a Document, name: &str) -> Vec<Node<'a>> {
    doc.node(doc.root()).unwrap().get(name).unwrap().items().collect()
}

/// A member that is a string.
fn text<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    n.get(name)?.as_str()
}

const PARTS: [(&str, UrlPart); 11] = [
    ("href", UrlPart::Href),
    ("origin", UrlPart::Origin),
    ("protocol", UrlPart::Protocol),
    ("username", UrlPart::Username),
    ("password", UrlPart::Password),
    ("host", UrlPart::Host),
    ("hostname", UrlPart::Hostname),
    ("port", UrlPart::Port),
    ("pathname", UrlPart::Pathname),
    ("search", UrlPart::Search),
    ("hash", UrlPart::Hash),
];

fn part(name: &str) -> UrlPart {
    PARTS.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("{name}")).1
}

/// What must be true of every URL.
fn check(url: &Url) {
    let written = url.to_string();
    assert!(written.is_ascii(), "{written}");
    let again = Url::parse(&written).unwrap_or_else(|e| panic!("{written}: {e}"));
    assert_eq!(again, *url, "{written}");
    assert_eq!(again.to_string(), written);
}

#[test]
fn urls_of_web_platform_tests() {
    let doc = suites();
    let (mut good, mut bad) = (0, 0);
    for test in suite(&doc, "urltestdata") {
        let (input, base) = (text(test, "input").unwrap(), text(test, "base"));
        let name = format!("{input:?} against {base:?}");
        let base = base.map(Url::parse);
        // (a base that is none makes the whole a failure)
        let url = match &base {
            Some(Err(e)) => Err(*e),
            base => {
                let base = base.as_ref().and_then(|b| b.as_ref().ok());
                Url::parse_with(input, &UrlOptions { base, ..Default::default() })
            }
        };
        if test.get("failure").is_some() {
            assert!(url.is_err(), "{name}: {url:?}");
            bad += 1;
            continue;
        }
        let url = url.unwrap_or_else(|e| panic!("{name}: {e}"));
        for (key, part) in PARTS {
            if let Some(want) = text(test, key) {
                assert_eq!(url.get(part), want, "{name}, {key}");
            }
        }
        if let Some(want) = text(test, "searchParams") {
            assert_eq!(url.params().to_string(), want, "{name}");
        }
        check(&url);
        good += 1;
    }
    assert_eq!((good, bad), (682, 305));
}

#[test]
fn changes_of_web_platform_tests() {
    let doc = suites();
    let mut count = 0;
    for (name, tests) in doc.node(doc.root()).unwrap().get("setters_tests").unwrap().entries() {
        for test in tests.items() {
            let (href, value) = (text(test, "href").unwrap(), text(test, "new_value").unwrap());
            let mut url = Url::parse(href).unwrap();
            let before = url.clone();
            let done = url.set(part(name), value);
            for (key, want) in test.get("expected").unwrap().entries() {
                assert_eq!(url.get(part(key)), want.as_str().unwrap(), "{href}: {name} = {value:?} ({done:?}), {key}");
            }
            if done.is_err() && name != "host" {
                assert_eq!(url, before, "{href}: {name} = {value:?}");
            }
            check(&url);
            count += 1;
        }
    }
    assert_eq!(count, 284);
}

#[test]
fn host_names_of_web_platform_tests() {
    let doc = suites();
    let mut newer = 0;
    for (name, count) in [("IdnaTestV2", 2674), ("IdnaTestV2-removed", 20), ("toascii", 87)] {
        let tests = suite(&doc, name);
        assert_eq!(tests.len(), count);
        for test in tests {
            let input = text(test, "input").unwrap();
            if input.is_empty() {
                continue;
            }
            let url = Url::parse(&format!("https://{input}/x"));
            let host = url.as_ref().ok().map(|u| u.get(UrlPart::Host));
            // Unicode 18 has these two characters, 17 does not.
            if input.contains(['\u{3F8CD}', '\u{3E8AC}']) && text(test, "output").is_some() {
                assert_eq!(host, None, "{input:?}");
                newer += 1;
                continue;
            }
            assert_eq!(host.as_deref(), text(test, "output"), "{input:?}: {url:?}");
            // As in the change of a host
            let mut url = Url::parse("https://x/x").unwrap();
            let done = url.set(UrlPart::Hostname, input);
            assert_eq!(url.get(UrlPart::Host), text(test, "output").unwrap_or("x"), "{input:?}: {done:?}");
        }
    }
    assert_eq!(newer, 7);
}

#[test]
fn queries_in_a_pages_encoding() {
    let doc = suites();
    for test in suite(&doc, "percent-encoding") {
        let input = text(test, "input").unwrap();
        let output = test.get("output").unwrap();
        for (encoding, want) in output.entries() {
            let encoding = Encoding::from_label(encoding).unwrap();
            let opts = UrlOptions { encoding, ..Default::default() };
            let url = Url::parse_with(&format!("https://x/?{input}#{input}"), &opts).unwrap();
            assert_eq!(url.query(), want.as_str(), "{input:?} in {encoding}");
            assert_eq!(url.fragment(), text(output, "utf-8"), "{input:?}");
            // Only what goes to a web server is in that encoding.
            for scheme in ["ws", "wss", "x"] {
                let url = Url::parse_with(&format!("{scheme}://x/?{input}"), &opts).unwrap();
                assert_eq!(url.query(), text(output, "utf-8"), "{input:?} in {encoding}");
            }
        }
    }
    let params: UrlParams = [("1+1 ≡ 2%20‽", "")].into_iter().collect();
    assert_eq!(params.to_string_in(Encoding::ShiftJis), "1%2B1+%81%DF+2%2520%26%238253%3B=");
}

/// A field of IdnaTestV2.txt.
fn unescape(field: &str) -> Option<String> {
    let mut units: Vec<u16> = Vec::new();
    let mut rest = if field == "\"\"" { "" } else { field };
    while let Some(c) = rest.chars().next() {
        let (code, len) = match rest.strip_prefix("\\u") {
            Some(hex) => (u32::from_str_radix(&hex[..4], 16).unwrap(), 6),
            None => match rest.strip_prefix("\\x{") {
                Some(hex) => {
                    let end = hex.find('}').unwrap();
                    (u32::from_str_radix(&hex[..end], 16).unwrap(), end + 4)
                }
                None => (c as u32, c.len_utf8()),
            },
        };
        rest = &rest[len..];
        match char::from_u32(code) {
            Some(c) => units.extend(c.encode_utf16(&mut [0; 2]).iter()),
            None => units.push(code as u16),
        }
    }
    String::from_utf16(&units).ok()
}

#[test]
fn host_names_of_unicode() {
    let file = inflate(include_bytes!("assets/unicode/IdnaTestV2.txt.gz"), Format::Gzip).unwrap();
    let file = String::from_utf8(file).unwrap();
    let (mut count, mut surrogates) = (0, 0);
    for line in file.lines() {
        let line = line.split('#').next().unwrap();
        let fields: Vec<&str> = line.split(';').map(str::trim).collect();
        let [source, unicode, unicode_errors, ascii, ascii_errors, ..] = fields[..] else { continue };
        let unicode = if unicode.is_empty() { source } else { unicode };
        let ascii = if ascii.is_empty() { unicode } else { ascii };
        let ascii_errors = if ascii_errors.is_empty() { unicode_errors } else { ascii_errors };
        let (Some(source), Some(unicode), Some(ascii)) = (unescape(source), unescape(unicode), unescape(ascii)) else {
            surrogates += 1;
            continue;
        };
        let strict = IdnaOptions::strict();
        let (got, error) = to_unicode(&source, &strict);
        assert_eq!(got, unicode, "{line}");
        // (X4_2: an empty label, which is an error of `to_ascii` alone)
        let is_error = |errors: &str| {
            let list = errors.trim_matches(['[', ']']);
            list.split(',').map(str::trim).any(|e| !e.is_empty() && e != "X4_2")
        };
        assert_eq!(error.is_some(), is_error(unicode_errors), "{line}: {error:?}");
        let got = to_ascii(&source, &strict);
        assert_eq!(got.is_err(), is_error(ascii_errors), "{line}: {got:?}");
        if let Ok(got) = got {
            assert_eq!(got, ascii, "{line}");
        }
        // Each check left out by itself
        let without = |codes: &[&str], opts: IdnaOptions| {
            let list = ascii_errors.trim_matches(['[', ']']);
            let left = list.split(',').map(str::trim).any(|e| !e.is_empty() && !codes.iter().any(|c| e.starts_with(c)));
            let got = to_ascii(&source, &opts);
            assert_eq!(got.is_err(), left, "{line} without {codes:?}: {got:?}");
        };
        without(&["A4"], IdnaOptions { check_length: false, ..strict });
        without(&["B"], IdnaOptions { check_bidi: false, ..strict });
        without(&["C"], IdnaOptions { check_joiners: false, ..strict });
        without(&["U1"], IdnaOptions { std3: false, ..strict });
        count += 1;
    }
    assert_eq!((count, surrogates), (6389, 2));
}

// ---- Punycode

/// RFC 3492's own steps, but for its test of numbers that are too large.
fn plain_encode(text: &str) -> String {
    let chars: Vec<u32> = text.chars().map(u32::from).collect();
    let mut out: String = text.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    let (mut n, mut delta, mut bias, mut done) = (128, 0, 72, basic);
    if basic > 0 {
        out.push('-');
    }
    while (done as usize) < chars.len() {
        let m = *chars.iter().filter(|c| **c >= n).min().unwrap();
        delta += (m - n) * (done + 1);
        n = m;
        for &c in &chars {
            if c < n {
                delta += 1;
            }
            if c == n {
                let (mut q, mut k) = (delta, 36);
                loop {
                    let t = if k <= bias { 1 } else { (k - bias).min(26) };
                    let digit = if q < t { q } else { t + (q - t) % (36 - t) };
                    out.push(char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[digit as usize]));
                    if q < t {
                        break;
                    }
                    q = (q - t) / (36 - t);
                    k += 36;
                }
                let mut d = if done == basic { delta / 700 } else { delta / 2 };
                d += d / (done + 1);
                let mut k = 0;
                while d > 455 {
                    d /= 35;
                    k += 36;
                }
                bias = k + 36 * d / (d + 38);
                delta = 0;
                done += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    out
}

/// A small generator of numbers, the same ones on each run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

#[test]
fn punycode_is_that_of_the_rfc() {
    // Some of the RFC's samples (section 7.1)
    for (text, code) in [
        ("ليهمابتكلموشعربي؟", "egbpdaj6bu4bxfgehfvwxn"),
        ("他们为什么不说中文", "ihqwcrb4cv8a8dqg056pqjye"),
        ("3年B組金八先生", "3B-ww4c5e180e575a65lsy2b"),
        ("MajiでKoiする5秒前", "MajiKoi5-783gue6qz075azm5e"),
        ("そのスピードで", "d9juau41awczczp"),
        ("-> $1.00 <-", "-> $1.00 <--"),
        ("", ""),
    ] {
        assert_eq!(punycode_encode(text).as_deref(), Some(code));
        assert_eq!(punycode_decode(code).as_deref(), Some(text));
    }
    let mut r = Rng(5);
    for _ in 0..3000 {
        let range = [0x100, 0x250, 0x3000, 0x20000][r.below(4)];
        let len = r.below(40);
        let text: String = (0..len).filter_map(|_| char::from_u32(r.below(range) as u32 + 0x20)).collect();
        let code = plain_encode(&text);
        assert_eq!(punycode_encode(&text).as_deref(), Some(code.as_str()), "{text:?}");
        assert_eq!(punycode_decode(&code).as_deref(), Some(text.as_str()), "{code:?}");
    }
    for bad in ["-", "a-b-é", "é", "a-!", "9", "99999999", "a-9999999b"] {
        assert_eq!(punycode_decode(bad), None, "{bad}");
    }
    // Too long for its numbers
    let far = format!("{}\u{10FFFF}", "a".repeat(5000));
    assert_eq!(punycode_encode(&far), None);
}

#[test]
fn what_is_wrong_with_a_host_name() {
    let strict = IdnaOptions::strict();
    for (name, want) in [
        ("a.xn--0", "part 2 of the host name starts with 'xn--' and is not good Punycode"),
        ("xn--u-ccb.com", "part 1 of the host name stands for text that is not in normal form NFC"),
        ("ab--c", "part 1 of the host name has hyphens at its third and fourth place"),
        ("-a", "part 1 of the host name starts or ends with a hyphen"),
        ("a.\u{301}b", "part 2 of the host name starts with a combining mark"),
        ("a_b", "part 1 of the host name has a character that is not allowed, U+005F ('_')"),
        ("a\u{202E}b", "part 1 of the host name has a character that is not allowed, U+202E"),
        ("a\u{200D}b", "part 1 of the host name has an invisible joiner between letters that it does not join"),
        ("a.\u{5D0}b", "part 2 of the host name mixes writing from the left and from the right"),
        ("a..b", "part 2 of the host name is empty"),
        ("a.b.", "part 3 of the host name is empty"),
    ] {
        assert_eq!(to_ascii(name, &strict).unwrap_err().to_string(), want, "{name}");
    }
    let long = "a".repeat(64);
    let e = to_ascii(&long, &strict).unwrap_err().to_string();
    assert_eq!(e, "part 1 of the host name is longer than 63 characters");
    let e = to_ascii(&"abc.".repeat(64)[..255], &strict).unwrap_err().to_string();
    assert_eq!(e, "the host name is longer than 253 characters");
    assert_eq!(to_ascii(&long, &IdnaOptions::default()).unwrap(), long);
}

// ---- What the standard says by example

#[test]
fn hosts() {
    for (text, want) in [
        ("EXAMPLE.COM", "example.com"),
        ("example%2Ecom", "example.com"),
        ("faß.example", "xn--fa-hia.example"),
        ("0", "0.0.0.0"),
        ("%30", "0.0.0.0"),
        ("0x", "0.0.0.0"),
        ("0xffffffff", "255.255.255.255"),
        ("[0:0::1]", "[::1]"),
        ("[0:f:0:0:f:f:0:0]", "[0:f::f:f:0:0]"),
        ("[1:0:2:0:3:0:4:0]", "[1:0:2:0:3:0:4:0]"),
        ("[::]", "[::]"),
        ("[1::]", "[1::]"),
        ("[::ffff:1.2.3.4]", "[::ffff:102:304]"),
        ("[1:2:3:4:5:6:7::]", "[1:2:3:4:5:6:7:0]"),
    ] {
        assert_eq!(Host::parse(text).unwrap().to_string(), want, "{text}");
    }
    for (text, code) in [
        ("", "host-missing"),
        ("[0:0::1%5D", "IPv6-unclosed"),
        ("[0:0::%31]", "IPv6-invalid-code-point"),
        ("09", "IPv4-non-numeric-part"),
        ("example.255", "IPv4-non-numeric-part"),
        ("example^example", "domain-invalid-code-point"),
        ("%ff", "domain-to-ASCII"),
        ("1.2.3.4.5", "IPv4-too-many-parts"),
        ("256.0.0.1", "IPv4-out-of-range-part"),
        ("1.2.65536", "IPv4-out-of-range-part"),
        ("99999999999999999999999999999", "IPv4-out-of-range-part"),
        ("[:1]", "IPv6-invalid-compression"),
        ("[1:2:3:4:5:6:7:8:9]", "IPv6-too-many-pieces"),
        ("[1::2::3]", "IPv6-multiple-compression"),
        ("[1:]", "IPv6-invalid-code-point"),
        ("[1:2]", "IPv6-too-few-pieces"),
        ("[12345::]", "IPv6-invalid-code-point"),
        ("[::.1.2.3]", "IPv4-in-IPv6-invalid-code-point"),
        ("[1:1:1:1:1:1:1:127.0.0.1]", "IPv4-in-IPv6-too-many-pieces"),
        ("[ffff::127.0.0.256]", "IPv4-in-IPv6-out-of-range-part"),
        ("[ffff::127.0.0]", "IPv4-in-IPv6-too-few-parts"),
        ("[ffff::127.0.0.01]", "IPv4-in-IPv6-invalid-code-point"),
        ("[ffff::1.2.3.4.]", "IPv4-in-IPv6-invalid-code-point"),
    ] {
        assert_eq!(Host::parse(text).unwrap_err().code, code, "{text}");
    }
}

#[test]
fn errors_say_where() {
    let base = Url::parse("https://example.org/a/b").unwrap();
    let opts = UrlOptions { base: Some(&base), max_errors: 100, ..Default::default() };
    let report = |text: &str| {
        let list: Vec<String> = match Url::parse_report(text, &opts) {
            Ok((_, errors)) => errors.iter().map(|e| format!("{} {}", e.offset, e.code)).collect(),
            Err(e) => vec![format!("{} {}!", e.offset, e.code)],
        };
        list.join(", ")
    };
    for (text, want) in [
        ("https://example.org/a%20b?c=d&e#f", ""),
        ("é/ü?ö#日", ""),
        ("  a b\tc ", "0 invalid-URL-unit, 3 invalid-URL-unit, 5 invalid-URL-unit, 7 invalid-URL-unit"),
        ("\ta\n^\r%zz", "0 invalid-URL-unit, 2 invalid-URL-unit, 3 invalid-URL-unit, 5 invalid-URL-unit"),
        ("https:x", "6 special-scheme-missing-following-solidus"),
        ("https:///x.org", "8 special-scheme-missing-following-solidus"),
        ("//a:b@x.org", "5 invalid-credentials"),
        ("//a..b/", "2 domain-to-ASCII"),
        ("//1.2.0x3.", "2 domain-to-ASCII, 2 IPv4-empty-part, 2 IPv4-too-few-parts, 2 IPv4-non-decimal-part"),
        ("//[1:02::]", "5 IPv6-piece-leading-zero"),
        ("\\a", "0 invalid-reverse-solidus"),
        ("https://x\n.org:99999/", "20 port-out-of-range!"),
        ("https://x.org:a", "14 port-invalid!"),
        ("https://a@/", "10 host-missing!"),
        ("https://a@b c/", "10 domain-invalid-code-point!"),
        ("file:c|/a", "5 special-scheme-missing-following-solidus, 6 invalid-URL-unit"),
        ("file://c|/a", "7 file-invalid-Windows-drive-letter-host"),
        ("x://a b/", "4 host-invalid-code-point!"),
        ("x://a\"b/", "5 invalid-URL-unit"),
        ("mailto:a b", "8 invalid-URL-unit"),
    ] {
        assert_eq!(report(text), want, "{text:?}");
    }
    let e = Url::parse("a/b").unwrap_err();
    assert_eq!(
        e.to_string(),
        "byte 0: expected a scheme such as 'https:', as there is no base to resolve this against"
    );
    let few = UrlOptions { max_errors: 2, ..Default::default() };
    assert_eq!(Url::parse_report("x:/ | | | |", &few).unwrap().1.len(), 2);
    assert!(Url::parse_report("x:/ | | | |", &UrlOptions::default()).unwrap().1.is_empty());
}

#[test]
fn parts_are_changed_or_say_why_not() {
    let mut url = Url::parse("http://example.org/a/b?c#d").unwrap();
    url.set_username("me@x").unwrap();
    url.set_password("p:w").unwrap();
    url.set_host("bücher.example:8080").unwrap();
    url.set_path("/x/../y?z").unwrap();
    url.set_query(Some("q=1 #"));
    url.set_fragment(Some(""));
    assert_eq!(url.to_string(), "http://me%40x:p%3Aw@xn--bcher-kva.example:8080/y%3Fz?q=1%20%23#");
    assert_eq!(url.to_display(), "http://bücher.example:8080/y%3Fz?q=1%20%23#");
    assert_eq!(url.segments().collect::<Vec<_>>(), ["y?z"]);
    assert_eq!(url.set_scheme("file").unwrap_err().code, "scheme-does-not-fit");
    url.set_scheme("wss").unwrap();
    url.set_port(Some(443)).unwrap();
    assert_eq!((url.port(), url.port_or_default()), (None, Some(443)));
    url.set_port(Some(80)).unwrap();
    url.set_query(None);
    url.set_fragment(None);
    assert_eq!(url.origin().unwrap(), "wss://xn--bcher-kva.example:80");
    // A good host with a bad port, as in browsers
    assert_eq!(url.set_host("x.org:99999").unwrap_err().code, "port-out-of-range");
    assert_eq!(url.get(UrlPart::Host), "x.org:80");
    assert_eq!(url.set_host("").unwrap_err().code, "host-missing");
    assert_eq!(url.set_scheme("1a").unwrap_err().code, "invalid-scheme");
    assert!(url.set(UrlPart::Origin, "https://a").is_err() && url.set(UrlPart::Href, "b").is_err());
    url.set(UrlPart::Port, "").unwrap();
    assert_eq!(url.to_string(), "wss://me%40x:p%3Aw@x.org/y%3Fz");

    let mut mail = Url::parse("mailto:me@example.org").unwrap();
    assert!(mail.is_opaque() && !mail.is_special() && mail.host().is_none() && mail.segments().next().is_none());
    for done in [
        mail.set_host("a"),
        mail.set_path("a"),
        mail.set_port(Some(1)),
        mail.set_username("a"),
        mail.set_password("a"),
        mail.set(UrlPart::Hostname, "a"),
    ] {
        assert_eq!(done.unwrap_err().code, "cannot-have-this-part");
    }
    assert!(mail.join("a").is_err());
    assert_eq!(mail.join("#a").unwrap().to_string(), "mailto:me@example.org#a");
    let file: Url = "file:///C:/a/../../../b%2Fc/".parse().unwrap();
    assert_eq!((file.path(), file.host(), file.origin()), ("/C:/b%2Fc/", Some(&Host::Empty), None));
    assert_eq!(file.segments().collect::<Vec<_>>(), ["C:", "b/c", ""]);
    let blob = Url::parse("blob:https://a.org:8/x").unwrap();
    assert_eq!(blob.origin().as_deref(), Some("https://a.org:8"));
    assert_eq!(Url::parse("blob:blob:https://a.org/x").unwrap().origin(), None);
}

#[test]
fn control_characters_in_changed_parts() {
    // web-platform-tests' url-setters-stripping.any.js
    for scheme in ["https", "wpt++"] {
        let special = scheme == "https";
        for c in ['\0', '\t', '\n', '\r', '\x1F'] {
            let stripped = matches!(c, '\t' | '\n' | '\r');
            let coded = format!("%{:02X}", c as u32);
            let get = |part: UrlPart, value: &str| {
                let whole = format!("{scheme}://username:password@host:8000/path?query#fragment");
                let mut url = Url::parse(&whole).unwrap();
                _ = url.set(part, value);
                check(&url);
                url.get(part)
            };
            let other = if special { "http" } else { "wpt--" };
            let want = if stripped { format!("{other}:") } else { format!("{scheme}:") };
            assert_eq!(get(UrlPart::Protocol, &format!("{c}{other}")), want);
            assert_eq!(get(UrlPart::Protocol, &format!("{other}{c}")), want);
            for value in [format!("{c}test"), format!("te{c}st"), format!("test{c}")] {
                let all = value.replace(c, &coded);
                assert_eq!(get(UrlPart::Username, &value), all);
                assert_eq!(get(UrlPart::Password, &value), all);
                let kept = if stripped { "test" } else { &all };
                let host = if c == '\0' || special && c == '\x1F' { "host" } else { kept };
                assert_eq!(get(UrlPart::Hostname, &value), host);
                assert_eq!(get(UrlPart::Host, &value), format!("{host}:8000"));
                assert_eq!(get(UrlPart::Pathname, &value), format!("/{kept}"));
                assert_eq!(get(UrlPart::Search, &value), format!("?{kept}"));
                assert_eq!(get(UrlPart::Hash, &value), format!("#{kept}"));
            }
            assert_eq!(get(UrlPart::Port, &format!("{c}9000")), if stripped { "9000" } else { "8000" });
            assert_eq!(get(UrlPart::Port, &format!("90{c}00")), if stripped { "9000" } else { "90" });
            assert_eq!(get(UrlPart::Port, &format!("9000{c}")), "9000");
        }
    }
}

// ---- Queries

#[test]
fn names_and_values() {
    // web-platform-tests' urlencoded-parser.any.js
    let cases: &[(&str, &[(&str, &str)])] = &[
        ("test", &[("test", "")]),
        ("\u{FEFF}test=\u{FEFF}", &[("\u{FEFF}test", "\u{FEFF}")]),
        ("%EF%BB%BFtest=%EF%BB%BF", &[("\u{FEFF}test", "\u{FEFF}")]),
        ("%EF%BF%BF=%EF%BF%BF", &[("\u{FFFF}", "\u{FFFF}")]),
        ("%FE%FF", &[("\u{FFFD}\u{FFFD}", "")]),
        ("†&†=x", &[("†", ""), ("†", "x")]),
        ("%C2", &[("\u{FFFD}", "")]),
        ("%C2x", &[("\u{FFFD}x", "")]),
        ("_charset_=windows-1252&test=%C2x", &[("_charset_", "windows-1252"), ("test", "\u{FFFD}x")]),
        ("", &[]),
        ("=b", &[("", "b")]),
        ("&", &[]),
        ("a&", &[("a", "")]),
        ("&&&a=b&&&&c=d&", &[("a", "b"), ("c", "d")]),
        ("a==a", &[("a", "=a")]),
        ("a=a+b+c+d", &[("a", "a b c d")]),
        ("%=a", &[("%", "a")]),
        ("%a_=a", &[("%a_", "a")]),
        ("%61+%4d%4D=", &[("a MM", "")]),
        ("id=0&value=%", &[("id", "0"), ("value", "%")]),
        ("b=%2sf%2a", &[("b", "%2sf*")]),
        ("b=%2%2af%2a", &[("b", "%2*f*")]),
        ("b=%%2a", &[("b", "%*")]),
    ];
    for (query, want) in cases {
        let params = UrlParams::parse(query);
        assert_eq!(params, want.iter().copied().collect(), "{query}");
        assert_eq!(UrlParams::parse(&params.to_string()), params);
    }
    // and of urlsearchparams-sort.any.js
    for (query, want) in [
        ("z=b&a=b&z=a&a=a", "a=b&a=a&z=b&z=a"),
        ("ﬃ&🌈", "🌈=&ﬃ="),
        ("é&e\u{FFFD}&e\u{301}", "e\u{301}=&e\u{FFFD}=&é="),
        ("bbb&bb&aaa&aa=x&aa=y", "aa=x&aa=y&aaa=&bb=&bbb="),
        ("z=z&=f&=t&=x", "=f&=t&=x&z=z"),
    ] {
        let mut params = UrlParams::parse(query);
        params.sort();
        assert_eq!(params, UrlParams::parse(want), "{query}");
    }
    let mut params = UrlParams::parse("a=1&b=2&a=3");
    assert_eq!((params.len(), params.has("b"), params.get("c")), (3, true, None));
    assert_eq!(params.get_all("a").collect::<Vec<_>>(), ["1", "3"]);
    params.set("a", "4");
    params.set("c", "");
    assert_eq!(params.to_string(), "a=4&b=2&c=");
    assert_eq!((params.remove("a"), params.remove("a")), (1, 0));
    params.append("*-._ +%&=~é", "\0'");
    assert_eq!(params.to_string(), "b=2&c=&*-._+%2B%25%26%3D%7E%C3%A9=%00%27");
    let mut url = Url::parse("http://example.com/?").unwrap();
    url.set_params(&url.params());
    assert_eq!(url.to_string(), "http://example.com/");
    let mut url = Url::parse("data:space    ?test#test").unwrap();
    url.set_params(&UrlParams::new());
    assert_eq!(url.to_string(), "data:space   %20#test");
}

// ---- Time

type Make = fn(usize) -> String;

#[test]
fn hostile_urls_take_time_in_step_with_their_length() {
    let cases: [(&str, Make); 14] = [
        ("dots", |n| format!("http://a/{}{}", "a/".repeat(n), "../".repeat(n))),
        ("coded dots", |n| format!("http://a/{}", "%2e%2E/a/".repeat(n))),
        ("ats", |n| format!("http://{}b", "a:@".repeat(n))),
        ("slashes", |n| format!("http:{}b", "/\\".repeat(n))),
        ("tabs", |n| format!("http://a/{}", "x \t".repeat(n))),
        ("parts", |n| format!("http://{}1", "1.".repeat(n))),
        ("digits", |n| format!("http://{}", "9".repeat(n))),
        ("labels", |n| format!("http://{}", "é.".repeat(n))),
        ("one label", |n| {
            let mixed = (0..n).filter_map(|i| char::from_u32(0x4E00 + (i * 7919 % 20000) as u32));
            format!("http://{}", mixed.collect::<String>())
        }),
        ("Punycode", |n| format!("http://é.xn--{}", "ab0".repeat(n))),
        ("small steps", |n| format!("http://é.xn--{}-{}", "a".repeat(n), "a".repeat(n))),
        ("joiners", |n| format!("http://{}", "\u{628}\u{200C}\u{64B}".repeat(n))),
        ("marks", |n| format!("http://a{}", "\u{301}\u{316}".repeat(n))),
        ("opaque", |n| format!("x:{}?", " ".repeat(n))),
    ];
    for (name, make) in cases {
        let time = |n: usize| {
            let text = make(n);
            let run = || {
                let start = Instant::now();
                let opts = UrlOptions { max_errors: usize::MAX, ..Default::default() };
                _ = std::hint::black_box(Url::parse_report(&text, &opts).map(|u| u.0.to_display()));
                start.elapsed()
            };
            (0..3).map(|_| run()).min().unwrap()
        };
        let mut times = (Duration::ZERO, Duration::ZERO);
        // (a busy machine can be slow at one of them)
        let good = (0..4).any(|_| {
            times = (time(5_000), time(20_000));
            times.1 < times.0 * 10 + Duration::from_millis(20)
        });
        assert!(good, "{name}: {:?}, and {:?} for four times as much", times.0, times.1);
    }
}

#[test]
fn a_drive_that_the_standard_leaves() {
    // The one URL that does not read back as itself: only reading makes a drive's `|` a `:`, not a change of the scheme.
    let mut url = Url::parse("http://a/c|/").unwrap();
    url.set_scheme("file").unwrap();
    assert_eq!(url.to_string(), "file://a/c|/");
    assert_eq!(Url::parse("file://a/c|/").unwrap().to_string(), "file://a/c:/");
}
