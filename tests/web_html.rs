//! [`HtmlReader`]: what it adds to the tokenizer, whose own tests are in `src/data/html/tests.rs`: the page's encoding,
//! text elements, SVG and MathML, limits, and input in pieces.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{
    DataError, Document, HtmlAttr, HtmlEvent, HtmlOptions, HtmlReader, Limits, Pos, ReadOptions, Step,
};
use brightkiln::web::encoding::Encoding;

fn with(html: HtmlOptions) -> ReadOptions {
    ReadOptions { html, ..ReadOptions::default() }
}

struct Read {
    events: Vec<(HtmlEvent, Pos)>,
    errors: Vec<String>,
    encoding: Option<Encoding>,
    decode_errors: usize,
    end: Result<(), DataError>,
}

/// Reads `input`, fed `size` bytes at a time.
fn read(input: &[u8], opts: &ReadOptions, size: usize) -> Read {
    let mut r = HtmlReader::new(opts);
    let (mut events, mut pieces) = (Vec::new(), input.chunks(size));
    let end = loop {
        match r.next() {
            Ok(Step::Event(e, pos)) => events.push((e, pos)),
            Ok(Step::NeedMore) => match pieces.next() {
                Some(p) => {
                    if let Err(e) = r.feed(p) {
                        break Err(e);
                    }
                }
                None => r.finish(),
            },
            Ok(Step::End) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    assert_eq!(r.next().is_err(), end.is_err(), "an error stays");
    let errors = r.errors().iter().map(|e| e.to_string()).collect();
    Read { events, errors, encoding: r.encoding(), decode_errors: r.decode_errors(), end }
}

/// The events, written short: `<p a="1">`, `</p>`, `<br/>`, `text`, `<!--comment-->`, `<?target data?>`, `<!html>`.
fn short(events: &[(HtmlEvent, Pos)]) -> Vec<String> {
    let attrs = |a: &[HtmlAttr]| a.iter().map(|a| format!(" {}={:?}", a.name, a.value)).collect::<String>();
    events
        .iter()
        .map(|(e, _)| match e {
            HtmlEvent::Start { name, attrs: a, self_closing } => {
                format!("<{name}{}{}>", attrs(a), if *self_closing { "/" } else { "" })
            }
            HtmlEvent::End { name } => format!("</{name}>"),
            HtmlEvent::Text(t) => t.clone(),
            HtmlEvent::Comment(t) => format!("<!--{t}-->"),
            HtmlEvent::Instruction { target, data } => format!("<?{target} {data}?>"),
            HtmlEvent::Doctype { name, .. } => format!("<!{}>", name.as_deref().unwrap_or("")),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[track_caller]
fn check(html: &str, want: &[&str]) {
    check_with(html, &ReadOptions::default(), want);
}

#[track_caller]
fn check_with(html: &str, opts: &ReadOptions, want: &[&str]) {
    let whole = read(html.as_bytes(), opts, usize::MAX);
    assert_eq!(whole.end, Ok(()));
    assert_eq!(short(&whole.events), want, "{html}");
    for size in 1..8 {
        assert_eq!(read(html.as_bytes(), opts, size).events, whole.events, "{html} {size} bytes at a time");
    }
}

#[test]
fn elements_that_hold_text_hold_it() {
    check("<title>a&amp;<b></TITLE >x", &["<title>", "a&<b>", "</title>", "x"]);
    check("<textarea></textare></textarea>", &["<textarea>", "</textare>", "</textarea>"]);
    check("<style>a>b{}&lt;</style>", &["<style>", "a>b{}&lt;", "</style>"]);
    check(
        "<script/>if (a<b) '<!--<script></script>-->'</script>",
        &["<script/>", "if (a<b) '<!--<script></script>-->'", "</script>"],
    );
    check("<plaintext></plaintext>&amp;", &["<plaintext>", "</plaintext>&amp;"]);
    for name in ["xmp", "iframe", "noembed", "noframes"] {
        let (start, end) = (format!("<{name}>"), format!("</{name}>"));
        check(&format!("{start}<i>{end}"), &[&start, "<i>", &end]);
    }
    check("<noscript><i></noscript>", &["<noscript>", "<i>", "</noscript>"]);
    let html = "<noscript><i></i></noscript>";
    check_with(
        html,
        &with(HtmlOptions { scripting: true, ..HtmlOptions::default() }),
        &["<noscript>", "<i></i>", "</noscript>"],
    );
}

#[test]
fn svg_and_mathml_are_read_their_own_way() {
    check(
        "<svg><title><b>x</b></title><style><i/></style></svg><title><b></title>",
        &[
            "<svg>", "<title>", "<b>", "x", "</b>", "</title>", "<style>", "<i/>", "</style>", "</svg>", "<title>",
            "<b>", "</title>",
        ],
    );
    check("<svg><![CDATA[a<b>]]]>c</svg><![CDATA[d]]>", &["<svg>", "a<b>]c", "</svg>", "<!--[CDATA[d]]-->"]);
    check("<svg/><![CDATA[d]]>", &["<svg/>", "<!--[CDATA[d]]-->"]);
    // HTML inside, and SVG inside that
    check(
        "<svg><foreignObject><title><i></title><svg><![CDATA[<]]></svg></foreignObject><![CDATA[<]]></svg>",
        &[
            "<svg>",
            "<foreignobject>",
            "<title>",
            "<i>",
            "</title>",
            "<svg>",
            "<",
            "</svg>",
            "</foreignobject>",
            "<",
            "</svg>",
        ],
    );
    check(
        "<math><mi><![CDATA[a]]></mi><![CDATA[<]]></math>",
        &["<math>", "<mi>", "<!--[CDATA[a]]-->", "</mi>", "<", "</math>"],
    );
    check(
        "<math><annotation-xml encoding='text/HTML'><style><i></style></annotation-xml></math>",
        &[
            "<math>",
            "<annotation-xml encoding=\"text/HTML\">",
            "<style>",
            "<i>",
            "</style>",
            "</annotation-xml>",
            "</math>",
        ],
    );
    check(
        "<math><annotation-xml><svg><title></title><![CDATA[<]]></svg><![CDATA[<]]></annotation-xml>",
        &["<math>", "<annotation-xml>", "<svg>", "<title>", "</title>", "<", "</svg>", "<", "</annotation-xml>"],
    );
    // tags that end SVG wherever they are
    check("<svg><g><p><style><i></style>", &["<svg>", "<g>", "<p>", "<style>", "<i>", "</style>"]);
    check(
        "<svg><font><![CDATA[a]]><font color=red><![CDATA[a]]>",
        &["<svg>", "<font>", "a", "<font color=\"red\">", "<!--[CDATA[a]]-->"],
    );
    check("<svg><foreignObject></svg><![CDATA[a]]>", &["<svg>", "<foreignobject>", "</svg>", "<!--[CDATA[a]]-->"]);
}

/// web-platform-tests, `html/syntax/parsing/processing-instruction-parsing.html`.
#[test]
fn processing_instructions_read_as_web_platform_tests_have_them() {
    for (html, target, data) in [
        ("<?foo bar?>", "foo", "bar"),
        ("<?foo  bar ?>", "foo", "bar "),
        ("<?foo?>", "foo", ""),
        ("<?foo bar>", "foo", "bar"),
        ("<?foo>", "foo", ""),
        ("<?foo??>", "foo", "?"),
        ("<?foo a??>", "foo", "a?"),
        ("<?FOO?>", "FOO", ""),
        ("<?_foo?>", "_foo", ""),
        ("<?foo-2_x y?>", "foo-2_x", "y"),
        ("<?foo\nbar?>", "foo", "bar"),
        ("<?foo bar\nbaz?>", "foo", "bar\nbaz"),
        ("<?foo a\0b?>", "foo", "a\u{FFFD}b"),
        ("<?xmlfoo?>", "xmlfoo", ""),
        ("<?foo\rbar?>", "foo", "bar"),
        ("<?foo\r\nbar?>", "foo", "bar"),
        ("<?foo bar\rbaz?>", "foo", "bar\nbaz"),
        ("<?foo bar\r\nbaz?>", "foo", "bar\nbaz"),
        ("<?foo ?\rbar?>", "foo", "?\nbar"),
    ] {
        for size in [1, 2, 3, usize::MAX] {
            let events = read(html.as_bytes(), &ReadOptions::default(), size).events;
            let want = HtmlEvent::Instruction { target: target.into(), data: data.into() };
            assert_eq!(events, [(want, Pos::start())], "{html}");
        }
    }
    for (html, comment) in [
        ("<?xml version=\"1.0\"?>", "?xml version=\"1.0\"?"),
        ("<?XML?>", "?XML?"),
        ("<?xml-stylesheet x?>", "?xml-stylesheet x?"),
        ("<?Xml-StyleSheet?>", "?Xml-StyleSheet?"),
        ("<? foo?>", "? foo?"),
        ("<?-foo?>", "?-foo?"),
        ("<?f=oo?>", "?f=oo?"),
        ("<??>", "??"),
    ] {
        check(html, &[&format!("<!--{comment}-->")]);
    }
    for html in ["x<?", "x<?f", "x<?foo", "x<?foo ", "x<?foo bar", "x<?foo bar?"] {
        check(html, &["x"]);
    }
}

#[test]
fn places_count_characters_and_the_bytes_of_the_text() {
    let html = "é\r\n<p\r title=\"日\">x\ry<!-- -->";
    let want: Vec<(u32, u32, u64)> = vec![(1, 1, 0), (2, 1, 4), (3, 12, 20), (4, 2, 23)];
    for size in [1, 2, 3, 100] {
        let r = read(html.as_bytes(), &ReadOptions::default(), size);
        assert_eq!(r.events.iter().map(|(_, p)| (p.line, p.column, p.offset)).collect::<Vec<_>>(), want);
        let HtmlEvent::Start { attrs, .. } = &r.events[1].0 else { panic!() };
        assert_eq!((attrs[0].pos.line, attrs[0].pos.column, attrs[0].pos.offset), (3, 2, 8));
        assert_eq!(r.events[2].0, HtmlEvent::Text("x\ny".into()));
    }
    // a mark is part of the input, not of the first line
    let r = read(b"\xEF\xBB\xBF<b>", &ReadOptions::default(), 1);
    assert_eq!(r.events[0].1, Pos { line: 1, column: 1, offset: 3 });
}

#[test]
fn errors_are_kept_when_asked_for() {
    let html = b"<a b=1 b=2>\x01<!-- x --!>&bogus; &#x80;</a c>";
    assert!(read(html, &ReadOptions::default(), 7).errors.is_empty());
    let want = [
        "line 1, column 9: duplicate-attribute",
        "line 1, column 12: control-character-in-input-stream",
        "line 1, column 23: incorrectly-closed-comment",
        "line 1, column 30: unknown-named-character-reference",
        "line 1, column 38: control-character-reference",
        "line 1, column 43: end-tag-with-attributes",
    ];
    for size in 1..9 {
        assert_eq!(read(html, &with(HtmlOptions { max_errors: 99, ..HtmlOptions::default() }), size).errors, want);
        let some = read(html, &with(HtmlOptions { max_errors: 2, ..HtmlOptions::default() }), size).errors;
        assert_eq!(some, want[..2]);
    }
}

#[test]
fn html5lib_encoding_tests_pass() {
    let gz = include_bytes!("assets/web/html_encoding.json.gz");
    let doc = Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap();
    let opts = with(HtmlOptions { fallback: Encoding::Windows1252, ..HtmlOptions::default() });
    let (mut run, mut late) = (0, 0);
    for (file, cases) in doc.node(doc.root()).unwrap().entries() {
        for case in cases.items() {
            let [hex, label] = [0, 1].map(|i| case.at(i).unwrap().as_str().unwrap().to_string());
            let bytes: Vec<u8> =
                (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
            let want = Encoding::from_label(&label).unwrap();
            let shown = String::from_utf8_lossy(&bytes);
            for size in [1, 1000, usize::MAX] {
                let got = read(&bytes, &opts, size).encoding.unwrap();
                if got != want {
                    // The declaration comes after the first 1024 bytes, where a browser finds it while it builds the tree
                    // and starts again. A stream cannot.
                    assert!(bytes.len() > 1024, "{file}: {shown} is {want}, not {got}");
                    assert_eq!(Encoding::from_html(&bytes), Some(want), "{file}: {shown}");
                    late += usize::from(size == 1);
                }
            }
            run += 1;
        }
    }
    println!("{run} run, {late} late");
    assert_eq!((run, late), (82, 7));
}

#[test]
fn the_encoding_comes_from_the_strongest_word_on_it() {
    let page = |declared: &str| format!("<meta charset={declared}>é").into_bytes();
    let given = |e| with(HtmlOptions { encoding: Some(e), ..HtmlOptions::default() });
    let of = |bytes: &[u8], opts: &ReadOptions| read(bytes, opts, 1).encoding.unwrap();
    assert_eq!(of(&page("euc-kr"), &ReadOptions::default()), Encoding::EucKr);
    assert_eq!(of(&page("utf-16"), &ReadOptions::default()), Encoding::Utf8);
    assert_eq!(of(&page("x-user-defined"), &ReadOptions::default()), Encoding::Windows1252);
    assert_eq!(of(&page("nonsense"), &ReadOptions::default()), Encoding::Utf8);
    assert_eq!(of(&page("euc-kr"), &given(Encoding::Big5)), Encoding::Big5);
    let marked = [b"\xEF\xBB\xBF", &page("euc-kr")[..]].concat();
    assert_eq!(of(&marked, &given(Encoding::Big5)), Encoding::Utf8);
    // web-platform-tests, quotes-in-meta.html
    let html = b"<!doctype html>\n<meta http-equiv=\"Content-Type\" content='charset=\"windows-1251'>\n<meta charset=windows-1250>";
    assert_eq!(of(html, &ReadOptions::default()), Encoding::Windows1250);
    for (html, want) in [
        ("<?xml version='1.0' encoding='Shift_JIS'?>", Some(Encoding::ShiftJis)),
        ("<?xml version='1.0' encoding = \"utf-16le\" ?>", Some(Encoding::Utf8)),
        ("<?xml version='1.0' encoding='Shift JIS'?>", None),
        (" <?xml version='1.0' encoding='Shift_JIS'?>", None),
        ("<\0?\0x\0", Some(Encoding::Utf16Le)),
        ("\0<\0?\0x", Some(Encoding::Utf16Be)),
        ("<!--><meta charset=big5>", Some(Encoding::Big5)),
        ("<a title='<meta charset=big5>'>", None),
        ("<meta content='text/html; charset=big5'>", None),
        ("<meta http-equiv=content-type content='charsets; CHARSET = big5;x'>", Some(Encoding::Big5)),
        ("<meta charset=big5", None),
    ] {
        assert_eq!(Encoding::from_html(html.as_bytes()), want, "{html}");
    }

    let sjis = Encoding::ShiftJis.encode("<meta charset=shift_jis><p title=表>日本").bytes.into_owned();
    let sjis = [&sjis[..], b"\xFF"].concat();
    for size in [1, 5, 100] {
        let r = read(&sjis, &ReadOptions::default(), size);
        assert_eq!(short(&r.events[1..]), ["<p title=\"表\">", "日本\u{FFFD}"]);
        assert_eq!(r.decode_errors, 1);
    }
}

#[test]
fn nothing_waits_once_the_encoding_is_known() {
    let mut r = HtmlReader::new(&with(HtmlOptions { encoding: Some(Encoding::Utf8), ..HtmlOptions::default() }));
    r.feed(b"<p>one</p>two").unwrap();
    assert!(matches!(r.next(), Ok(Step::Event(HtmlEvent::Start { .. }, _))));
    let mut r = HtmlReader::new(&ReadOptions::default());
    r.feed(b"<p>one</p>").unwrap();
    assert_eq!((r.next(), r.encoding()), (Ok(Step::NeedMore), None));
    r.feed(&[b' '; 1024]).unwrap();
    assert!(matches!(r.next(), Ok(Step::Event(HtmlEvent::Start { .. }, _))));
    r.finish();
    r.finish();
    assert!(r.feed(b"x").is_err());
    assert_eq!(read(b"", &ReadOptions::default(), 1).events, []);
}

#[test]
fn only_the_limits_fail() {
    let limits = |max_string, max_input| ReadOptions {
        limits: Limits { max_string, max_input, ..Limits::default() },
        ..ReadOptions::default()
    };
    let long = "x".repeat(100);
    for html in [
        format!("<b>{long}"),
        format!("<b><{long}>"),
        format!("<b></{long}"),
        format!("<b><a {long}>"),
        format!("<b><a b='{long}"),
        format!("<b><!--{long}-->"),
        format!("<b><!{long}"),
        format!("<b><?{long}"),
        format!("<b><!doctype {long}"),
        format!("<b><!doctype a b{long}"),
        format!("<b><!doctype a public '{long}"),
        format!("<title></{long}"),
        format!("<script><!--{long}"),
        format!("<svg><![CDATA[{long}"),
    ] {
        let want = read(html.as_bytes(), &limits(50, u64::MAX), usize::MAX);
        let error = want.end.clone().unwrap_err();
        assert!(error.message.contains("longer than the limit of 50 bytes"), "{html}: {error}");
        for size in [1, 7, 60] {
            let r = read(html.as_bytes(), &limits(50, u64::MAX), size);
            assert_eq!((&r.events, &r.end), (&want.events, &want.end), "{html} {size} at a time");
        }
        assert_eq!(read(html.as_bytes(), &limits(200, u64::MAX), 9).end, Ok(()), "{html}");
        assert!(read(html.as_bytes(), &limits(200, 20), 9).end.is_err());
    }
}

/// Twice the input takes about twice the time, whatever it is.
#[test]
fn hostile_input_takes_time_in_step_with_its_size() {
    type Make = fn(usize) -> String;
    let shapes: [(&str, Make); 9] = [
        ("attributes", |n| format!("<a {}>", (0..n).map(|i| format!("a{i} ")).collect::<String>())),
        ("the same attribute", |n| format!("<a {}>", "b=1 ".repeat(n))),
        ("references", |n| "&a".repeat(n)),
        ("references in a value", |n| format!("<a b='{}", "&notit;".repeat(n))),
        ("less-than signs", |n| "<".repeat(n)),
        ("half comments", |n| format!("<!--{}", "<!--".repeat(n))),
        ("half end tags", |n| format!("<script>{}", "</scrip".repeat(n))),
        ("svg", |n| "<svg><title>".repeat(n)),
        ("brackets", |n| format!("<svg><![CDATA[{}", "]".repeat(n))),
    ];
    for (name, make) in shapes {
        let time = |n| {
            let html = make(n);
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let r = read(html.as_bytes(), &ReadOptions::default(), 1000);
                    assert_eq!(r.end, Ok(()));
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(4000), time(32_000));
        assert!(large < small * 8 * 4 + std::time::Duration::from_millis(20), "{name}: {small:?}, then {large:?}");
    }
}
