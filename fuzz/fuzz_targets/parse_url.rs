#![no_main]
//! URLs and host names: what is read is written as ASCII that reads as the same, against a base too; a change does as much or
//! leaves the URL as it was; and Punycode is read back. The input is a byte of options, then a URL, a base and a value to put in,
//! with a byte 1 between.
use brightkiln::web::encoding::Encoding;
use brightkiln::web::idna::{punycode_decode, punycode_encode, to_ascii, to_unicode, IdnaOptions};
use brightkiln::web::url::{Host, Url, UrlOptions, UrlParams, UrlPart};
use libfuzzer_sys::fuzz_target;

fn check(url: &Url) {
    let text = url.to_string();
    assert!(text.is_ascii());
    let again = Url::parse(&text).unwrap_or_else(|e| panic!("{text:?}: {e}"));
    assert_eq!(again, *url);
    assert_eq!(again.to_string(), text);
    assert_eq!(url.join("").map(|u| u.to_string()).ok(), {
        let mut plain = url.clone();
        plain.set_fragment(None);
        (!url.is_opaque()).then(|| plain.to_string())
    });
    url.to_display();
    url.origin();
    if let Some(host) = url.host().filter(|_| url.is_special() && url.scheme() != "file") {
        assert_eq!(Host::parse(&host.to_string()).as_ref(), Ok(host));
    }
    let params = url.params();
    assert_eq!(UrlParams::parse(&params.to_string()), params);
}

fuzz_target!(|input: &[u8]| {
    let &[first, ref data @ ..] = input else { return };
    let text = String::from_utf8_lossy(data);
    let mut lines = text.splitn(3, '\x01');
    let [input, base, value] = [(); 3].map(|_| lines.next().unwrap_or(""));
    let base = Url::parse(base).ok();
    let encoding =
        [Encoding::Utf8, Encoding::Iso2022Jp, Encoding::Gb18030, Encoding::Windows1252][usize::from(first & 3)];
    let opts = UrlOptions { base: base.as_ref(), encoding, max_errors: usize::from(first >> 4) };
    if let Ok((url, errors)) = Url::parse_report(input, &opts) {
        assert!(errors.len() <= opts.max_errors);
        assert!(errors.iter().all(|e| e.offset <= input.len()));
        assert_eq!(Url::parse_with(input, &opts).as_ref(), Ok(&url));
        check(&url);
        for part in [
            UrlPart::Protocol,
            UrlPart::Username,
            UrlPart::Password,
            UrlPart::Host,
            UrlPart::Hostname,
            UrlPart::Port,
            UrlPart::Pathname,
            UrlPart::Search,
            UrlPart::Hash,
        ] {
            let mut changed = url.clone();
            let done = changed.set(part, value);
            assert!(
                done.is_ok() || changed == url || part == UrlPart::Host,
                "{part:?} of {url:?} to {value:?}: {done:?}"
            );
            // (`/c|/` is a drive in a file's URL, but stays as it is when only the scheme changes, as the standard has it)
            if part != UrlPart::Protocol || changed.scheme() != "file" || !changed.path().contains('|') {
                check(&changed);
            }
        }
    }

    for opts in [IdnaOptions::default(), IdnaOptions::strict()] {
        if let Ok(ascii) = to_ascii(value, &opts) {
            assert!(ascii.is_ascii());
            let (unicode, error) = to_unicode(&ascii, &opts);
            assert_eq!(error, None, "{value:?} is {ascii:?}");
            assert_eq!(to_ascii(&unicode, &opts).as_ref(), Ok(&ascii), "{value:?} is {unicode:?}");
        }
    }
    if let Some(code) = punycode_encode(value) {
        assert_eq!(punycode_decode(&code).as_deref(), Some(value));
    }
    if let Some(text) = punycode_decode(value) {
        assert_eq!(punycode_encode(&text).unwrap().to_ascii_lowercase(), value.to_ascii_lowercase());
    }
});
