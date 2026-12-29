//! The C API for web documents against the Rust one, on the suites that Rust is held to: encodings, HTML pages, fragments and
//! streams, CSS as data, selectors, URLs and host names. And that every call checks its handles, options and texts.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, HtmlOptions, Node, ReadOptions, Value, WriteOptions};
use brightkiln::web::css::{
    self, components_to_string, Component, ComponentKind, CssError, CssOptions, Item, Rule, Selector, StyleSheet, Token,
};
use brightkiln::web::encoding::Encoding;
use brightkiln::web::idna::{self, IdnaOptions};
use brightkiln::web::url::{Url, UrlOptions, UrlPart};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

fn fixture(gz: &[u8]) -> Document {
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

fn top(doc: &Document) -> Node<'_> {
    doc.node(doc.root()).unwrap()
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

/// Calls a function that gives bytes twice: for their length, then for them. Gives its status too.
fn grab(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Result<(i32, Vec<u8>), i32> {
    let mut n = 0;
    let first = f(null_mut(), 0, &mut n);
    if first < 0 {
        return Err(first);
    }
    let (mut buf, mut m) = (vec![0u8; n], 0);
    assert_eq!((f(buf.as_mut_ptr(), n, &mut m), m), (first, n));
    Ok((first, buf))
}

fn grab_s(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Result<String, i32> {
    grab(f).map(|(_, b)| String::from_utf8(b).unwrap())
}

fn offset() -> u64 {
    let mut o = 0;
    unsafe { bk_data_error_position(null_mut(), null_mut(), &mut o) };
    o
}

/// A document, freed with this.
struct Doc(*mut BkDataDoc);

impl Drop for Doc {
    fn drop(&mut self) {
        assert_eq!(unsafe { bk_data_doc_free(self.0) }, BK_OK);
    }
}

impl Doc {
    /// The document that a call makes.
    fn from(f: impl FnOnce(*mut *mut BkDataDoc) -> i32) -> Result<Doc, i32> {
        let mut d = null_mut();
        match f(&mut d) {
            BK_OK => Ok(Doc(d)),
            e => {
                assert!(d.is_null());
                Err(e)
            }
        }
    }

    fn root(&self) -> u32 {
        let mut r = 0;
        assert_eq!(unsafe { bk_data_root(self.0, &mut r) }, BK_OK);
        r
    }

    fn write(&self, node: u32, format: u32, opts: Option<&BkDataOptions>) -> Vec<u8> {
        let o = opts.map_or(null(), |o| o as *const _);
        grab(|b, c, n| unsafe { bk_data_write(self.0, node, format, o, b, c, n) })
            .unwrap_or_else(|_| panic!("{}", message()))
            .1
    }

    /// The same document in Rust, by way of the binary form with its places.
    fn rust(&self) -> Document {
        let mut o = data_options();
        o.binary_positions = 1;
        Document::read_binary(&self.write(self.root(), BK_DATA_BINARY, Some(&o)), &ReadOptions::default()).unwrap()
    }
}

fn data_options() -> BkDataOptions {
    let mut o = std::mem::MaybeUninit::<BkDataOptions>::uninit();
    assert_eq!(unsafe { bk_data_options_default(o.as_mut_ptr()) }, BK_OK);
    unsafe { o.assume_init() }
}

fn html_options() -> BkHtmlOptions {
    let mut o = std::mem::MaybeUninit::<BkHtmlOptions>::uninit();
    assert_eq!(unsafe { bk_html_options_default(o.as_mut_ptr()) }, BK_OK);
    unsafe { o.assume_init() }
}

fn css_options() -> BkCssOptions {
    let mut o = std::mem::MaybeUninit::<BkCssOptions>::uninit();
    assert_eq!(unsafe { bk_css_options_default(o.as_mut_ptr()) }, BK_OK);
    unsafe { o.assume_init() }
}

fn page(html: &str) -> Doc {
    let b = html.as_bytes();
    let html = BkHtmlOptions { encoding: BK_ENCODING_UTF8, ..html_options() };
    Doc::from(|d| unsafe { bk_html_parse(b.as_ptr(), b.len(), null(), &html, null(), d, null_mut()) }).unwrap()
}

/// Both the trees and the places of their nodes.
fn assert_same(c: &Document, rust: &Document, what: &str) {
    assert!(c.same(c.root(), rust, rust.root()), "{what}");
    let (mut a, mut b) = (vec![top(c)], vec![top(rust)]);
    while let (Some(x), Some(y)) = (a.pop(), b.pop()) {
        assert_eq!(x.pos(), y.pos(), "{what}");
        a.extend(x.items());
        b.extend(y.items());
    }
}

// ------------------------------------------------------------------ encodings

#[test]
fn encodings_are_rusts() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut byte = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // Every other one from 0x80 on.
        ((seed >> 16) as u8) | ((seed >> 40) as u8 & 0x80)
    };
    let text = "Aé€Жא日本語한☃\u{1F600}\\~ﾊ";
    for (i, e) in Encoding::all().enumerate() {
        let n = i as u32 + 1;
        assert_eq!(grab_s(|b, c, l| unsafe { bk_encoding_name(n, b, c, l) }).unwrap(), e.name());
        let labels = grab_s(|b, c, l| unsafe { bk_encoding_labels(n, b, c, l) }).unwrap();
        assert_eq!(labels.lines().collect::<Vec<_>>(), e.labels());
        for label in e.labels() {
            let (l, len) = s(label);
            let mut found = 0;
            assert_eq!((unsafe { bk_encoding_from_label(l, len, &mut found) }, found), (1, n));
        }
        let mut output = 0;
        assert_eq!((unsafe { bk_encoding_output(n, &mut output) }, output), (BK_OK, e.output().into()));

        for size in [0, 1, 7, 60, 300] {
            let bytes: Vec<u8> = (0..size).map(|_| byte()).collect();
            let want = e.decode(&bytes);
            let mut r = BkEncodingResult::default();
            let p = &mut r as *mut _;
            let got = grab_s(|b, c, l| unsafe { bk_encoding_decode(n, bytes.as_ptr(), size, b, c, l, p) }).unwrap();
            assert_eq!((&*got, r.encoding, r.errors), (&*want.text, want.encoding.into(), want.errors as u64), "{e}");
            let strict = grab_s(|b, c, l| unsafe { bk_encoding_decode_strict(n, bytes.as_ptr(), size, b, c, l) });
            match e.decode_strict(&bytes) {
                Ok(t) => assert_eq!(strict.unwrap(), t),
                Err(w) => assert_eq!((strict, offset()), (Err(BK_ERR_DECODE), w.offset as u64), "{e}"),
            }
            assert_eq!(
                stream(n, BK_ENCODING_DECODE, bytes.chunks(3)),
                (want.text.as_bytes().to_vec(), want.errors),
                "{e}"
            );
        }

        let want = e.encode(text);
        let (t, len) = s(text);
        let mut r = BkEncodingResult::default();
        let p = &mut r as *mut _;
        let (_, got) = grab(|b, c, l| unsafe { bk_encoding_encode(n, t, len, b, c, l, p) }).unwrap();
        assert_eq!((&*got, r.encoding, r.errors), (&*want.bytes, want.encoding.into(), want.errors as u64), "{e}");
        let strict = grab(|b, c, l| unsafe { bk_encoding_encode_strict(n, t, len, b, c, l) });
        match e.encode_strict(text) {
            Ok(b) => assert_eq!(strict.unwrap().1, &*b),
            Err(w) => assert_eq!((strict, offset()), (Err(BK_ERR_INVALID), w.offset as u64), "{e}"),
        }
        let pieces: Vec<String> = text.chars().map(String::from).collect();
        let got = stream(n, BK_ENCODING_ENCODE, pieces.iter().map(|p| p.as_bytes()));
        assert_eq!(got, (want.bytes.to_vec(), want.errors), "{e}");
    }
    let (l, len) = s("utf-7");
    let mut found = 9;
    assert_eq!((unsafe { bk_encoding_from_label(l, len, &mut found) }, found), (0, BK_ENCODING_NONE));
}

/// What a stream makes of these pieces, taken five bytes at a time, and its errors.
fn stream<'a>(encoding: u32, direction: u32, pieces: impl Iterator<Item = &'a [u8]>) -> (Vec<u8>, usize) {
    let (mut h, mut out, mut errors) = (null_mut(), Vec::new(), 0);
    unsafe {
        assert_eq!(bk_encoding_stream_new(encoding, direction, &mut h), BK_OK);
        for p in pieces {
            assert_eq!(bk_encoding_stream_feed(h, p.as_ptr(), p.len()), BK_OK);
        }
        assert_eq!(bk_encoding_stream_finish(h), BK_OK);
        loop {
            let (mut pending, mut buf, mut n) = (0, [0; 5], 0);
            assert_eq!(bk_encoding_stream_info(h, &mut pending, &mut errors), BK_OK);
            assert_eq!(bk_encoding_stream_take(h, buf.as_mut_ptr(), 5, &mut n), BK_OK);
            assert_eq!(n, pending.min(5));
            out.extend_from_slice(&buf[..n]);
            if n == 0 {
                break;
            }
        }
        assert_eq!(bk_encoding_stream_free(h), BK_OK);
        assert_eq!(bk_encoding_stream_finish(h), BK_ERR_HANDLE);
    }
    (out, errors as usize)
}

#[test]
fn what_a_page_says_of_its_encoding() {
    let find = |b: &[u8]| {
        let (mut bom, mut mark, mut html) = (0, 0, 0);
        unsafe {
            let a = bk_encoding_from_bom(b.as_ptr(), b.len(), &mut bom, &mut mark);
            let c = bk_encoding_from_html(b.as_ptr(), b.len(), &mut html);
            assert_eq!((a == 1, c == 1), (bom != 0, html != 0));
        }
        (bom, mark, html)
    };
    assert_eq!(find(b"\xEF\xBB\xBF<p>"), (BK_ENCODING_UTF8, 3, 0));
    assert_eq!(find(b"\xFE\xFF"), (BK_ENCODING_UTF16BE, 2, 0));
    assert_eq!(find(b"<meta charset=latin1>"), (0, 0, BK_ENCODING_WINDOWS_1252));
}

// ------------------------------------------------------------------ HTML

#[test]
fn pages_and_fragments_are_rusts() {
    let suite = fixture(include_bytes!("assets/web/html_trees.json.gz"));
    let mut count = 0;
    for (file, cases) in top(&suite).entries() {
        for case in cases.items() {
            let text = |i| case.at(i).unwrap().as_str().unwrap();
            let (input, context) = (text(0), text(2));
            for scripting in [false, true] {
                let opts = ReadOptions {
                    html: HtmlOptions { scripting, max_errors: 50, ..HtmlOptions::default() },
                    ..ReadOptions::default()
                };
                let html = BkHtmlOptions { max_errors: 50, scripting: scripting.into(), ..html_options() };
                let ((t, len), (c, clen)) = (s(input), s(context));
                let (got, want) = if context.is_empty() {
                    let (want, told) = Document::read_html_report(input.as_bytes(), &opts).unwrap();
                    let mut r = null_mut();
                    let b = t as *const u8;
                    let got =
                        Doc::from(|d| unsafe { bk_html_parse(b, len, null(), &html, null(), d, &mut r) }).unwrap();
                    let r = Doc(r).rust();
                    let r = top(&r);
                    assert_eq!(r.get("encoding").unwrap().as_str(), Some(told.encoding.name()));
                    assert_eq!(r.get("decode_errors").unwrap().as_i64(), Some(told.decode_errors as i64));
                    let number = |e: Node, k: &str| e.get(k).unwrap().as_i64().unwrap();
                    let errors: Vec<_> = r.get("errors").unwrap().items().collect();
                    assert_eq!(errors.len(), told.errors.len());
                    for (e, w) in errors.into_iter().zip(&told.errors) {
                        assert_eq!(e.get("code").unwrap().as_str(), Some(w.code));
                        let at = (number(e, "line"), number(e, "column"), number(e, "offset"));
                        assert_eq!(at, (w.pos.line.into(), w.pos.column.into(), w.pos.offset as i64));
                    }
                    (got, want)
                } else {
                    let want = Document::read_html_fragment(input, context, &opts).unwrap();
                    let got =
                        Doc::from(|d| unsafe { bk_html_parse_fragment(t, len, c, clen, null(), &html, d) }).unwrap();
                    (got, want)
                };
                assert_same(&got.rust(), &want, &format!("{file} {input:?}"));
                let mut quirks = 9;
                assert_eq!(unsafe { bk_html_quirks(got.0, &mut quirks) }, BK_OK);
                assert_eq!(quirks, want.html_quirks() as u32);
                let w = WriteOptions { html_scripting: scripting, ..WriteOptions::default() };
                let root = got.root();
                let written = grab_s(|b, c, l| unsafe { bk_html_write(got.0, root, null(), &html, b, c, l) }).unwrap();
                assert_eq!(written, want.to_html(want.root(), &w).unwrap());
                if !scripting {
                    assert_eq!(got.write(root, BK_DATA_HTML, None), written.as_bytes());
                }
                count += 1;
            }
        }
    }
    assert!(count > 3000, "{count}");
}

#[test]
fn a_page_in_a_file() {
    let dir = std::env::temp_dir().join(format!("brightkiln-ffi-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.html");
    let (p, plen) = s(path.to_str().unwrap());
    let doc = page("<!DOCTYPE html><p>é<noscript>&amp;</noscript>");
    unsafe {
        for (saved, scripting) in [(0, "&amp;"), (1, "&amp;"), (2, "&")] {
            let html = BkHtmlOptions { scripting: u32::from(saved == 2), ..html_options() };
            let r = match saved {
                0 => bk_data_save(doc.0, doc.root(), BK_DATA_HTML, p, plen, null()),
                _ => bk_html_save(doc.0, doc.root(), p, plen, null(), &html),
            };
            assert_eq!(r, BK_OK, "{}", message());
            // It does not say that it is in UTF-8, so a byte order mark does.
            let want = format!("\u{FEFF}<!DOCTYPE html><html><head></head><body><p>é<noscript>{scripting}</noscript></p></body></html>");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), want);
        }
        assert_eq!(bk_html_save(doc.0, doc.root(), p, plen, null(), null()), BK_OK);
        let mut r = null_mut();
        let again = Doc::from(|d| bk_html_load(p, plen, null(), null(), null(), d, &mut r)).unwrap();
        let _r = Doc(r);
        assert_eq!(bk_data_same(doc.0, doc.root(), again.0, again.root()), 1);
        let again = Doc::from(|d| bk_data_load(BK_DATA_HTML, p, plen, null(), d)).unwrap();
        assert_eq!(bk_data_same(doc.0, doc.root(), again.0, again.root()), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Doc::from(|d| bk_html_load(p, plen, null(), null(), null(), d, null_mut())).err(), Some(BK_ERR_IO));

        let mut control = null_mut();
        assert_eq!(bk_control_new(&mut control), BK_OK);
        assert_eq!(bk_control_cancel(control), BK_OK);
        let (b, blen) = (b"<p>".as_ptr(), 3);
        let stopped = Doc::from(|d| bk_html_parse(b, blen, null(), null(), control, d, null_mut()));
        assert_eq!(stopped.err(), Some(BK_ERR_CANCELLED));
        assert_eq!(bk_control_free(control), BK_OK);
    }
}

fn query(doc: &Doc, from: u32, selector: &str) -> u32 {
    let (t, len) = s(selector);
    let mut found = 9;
    let r = unsafe { bk_data_query(doc.0, from, t, len, &mut found) };
    assert_eq!(r, i32::from(found != 0), "{}", message());
    found
}

fn value(kind: u32, name: &'static str, i: i64) -> BkDataValue {
    let (n, len) = s(name);
    BkDataValue { kind, b: 0, i, f: 0.0, text: null(), text_len: 0, name: n, name_len: len }
}

/// HTML's own usual depth, also in options that were filled in with the defaults.
#[test]
fn a_page_is_read_deeper_than_other_data() {
    let options = data_options();
    assert_eq!(options.max_depth, 256);
    let read = |n: usize, options: *const BkDataOptions| {
        let html = "<div>".repeat(n);
        Doc::from(|d| unsafe { bk_html_parse(html.as_ptr(), html.len(), options, null(), null_mut(), d, null_mut()) })
    };
    for o in [null(), &options as *const BkDataOptions] {
        let doc = read(4094, o).unwrap();
        let bytes = doc.write(doc.root(), BK_DATA_BINARY, None);
        assert!(Doc::from(|d| unsafe { bk_data_parse(BK_DATA_BINARY, bytes.as_ptr(), bytes.len(), o, d) }).is_ok());
        assert_eq!(read(4095, o).err(), Some(BK_ERR_DECODE));
    }
    assert!(read(10_000, &BkDataOptions { max_depth: 0, ..options }).is_ok());
    assert!(read(300, &BkDataOptions { max_depth: 200, ..options }).is_err());
}

#[test]
fn elements_of_a_page() {
    let doc = page("<!DOCTYPE html><div id=a><svg><g/></svg></div>");
    let div = query(&doc, 0, "#a");
    let inner = |n| grab_s(|b, c, l| unsafe { bk_html_inner(doc.0, n, b, c, l) });
    assert_eq!(inner(div).unwrap(), "<svg><g></g></svg>");
    assert_eq!(inner(doc.root()), Err(BK_ERR_INVALID));
    let space = |n| {
        let mut v = value(0, "", 0);
        assert_eq!(unsafe { bk_data_node_get(doc.0, n, &mut v) }, BK_OK);
        assert_eq!(v.kind, BK_DATA_K_ELEMENT);
        v.i as u32
    };
    assert_eq!((space(div), space(query(&doc, 0, "g"))), (BK_HTML_NS_HTML, BK_HTML_NS_SVG));
    let text = |n| grab_s(|b, c, l| unsafe { bk_data_node_text_content(doc.0, n, b, c, l) });
    let (t, len) = s("1<b>2<i>3</i><!--no--></b><template>4</template>5<br>");
    assert_eq!(unsafe { bk_html_set_inner(doc.0, div, t, len, null(), null()) }, BK_OK);
    assert_eq!((text(div).unwrap(), text(query(&doc, 0, "template")).unwrap()), ("1235".into(), "4".into()));
    assert_eq!((text(query(&doc, 0, "br")).unwrap(), text(999)), (String::new(), Err(BK_ERR_INVALID)));
    let (t, len) = s("<b>x</b><td>y");
    unsafe {
        assert_eq!(bk_html_set_inner(doc.0, div, t, len, null(), null()), BK_OK);
        assert_eq!(inner(div).unwrap(), "<b>x</b>y");
        let small = BkDataOptions { max_nodes: 1, ..data_options() };
        assert_eq!(bk_html_set_inner(doc.0, div, t, len, &small, null()), BK_ERR_INVALID);
        assert_eq!(inner(div).unwrap(), "<b>x</b>y");

        let (mut made, mut kept) = (0, 0);
        for (i, want) in
            [(BK_HTML_NS_HTML, BK_OK), (BK_HTML_NS_MATHML, BK_OK), (0, BK_ERR_INVALID), (4, BK_ERR_INVALID)]
        {
            let v = value(BK_DATA_K_HTML_ELEMENT, "p", i.into());
            assert_eq!(bk_data_add(doc.0, div, null(), 0, &v, &mut made), want, "{i}");
            if want == BK_OK {
                assert_eq!(space(made), i);
                kept = made;
            }
        }
        let v = value(BK_DATA_K_HTML_ELEMENT, "a b", 1);
        assert_eq!(bk_data_add(doc.0, div, null(), 0, &v, &mut made), BK_ERR_INVALID);
        assert_eq!(bk_data_set(doc.0, kept, &value(BK_DATA_K_HTML_ELEMENT, "i", 2)), BK_OK);
        assert_eq!(space(kept), BK_HTML_NS_SVG);
        // (a stray number in an XML element's value is nobody's business)
        assert_eq!(bk_data_add(doc.0, div, null(), 0, &value(BK_DATA_K_ELEMENT, "x", 77), &mut made), BK_OK);
        assert_eq!(space(made), BK_HTML_NS_NONE);
    }
}

/// Everything a reader gives: `kind name text b attributes`.
fn events(r: *mut BkDataReader, input: &[u8], size: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut pieces = input.chunks(size);
    loop {
        let mut e = std::mem::MaybeUninit::<BkDataEvent>::uninit();
        unsafe {
            match bk_data_reader_next(r, e.as_mut_ptr()) {
                BK_DATA_EVENT => {
                    let e = e.assume_init();
                    let text = grab_s(|b, c, l| bk_data_reader_text(r, b, c, l)).unwrap();
                    let name = grab_s(|b, c, l| bk_data_reader_name(r, b, c, l)).unwrap();
                    assert_eq!((e.text_len, e.name_len), (text.len(), name.len()));
                    let mut line = format!("{} {name}|{text}|{}|{}", e.kind, e.b, e.i);
                    for i in 0..e.attr_count {
                        let n = grab_s(|b, c, l| bk_data_reader_attr_name(r, i, b, c, l)).unwrap();
                        let v = grab_s(|b, c, l| bk_data_reader_attr_value(r, i, b, c, l)).unwrap();
                        line += &format!(" {n}={v}");
                    }
                    out.push(line);
                }
                BK_DATA_NEED_MORE => match pieces.next() {
                    Some(p) => assert_eq!(bk_data_reader_feed(r, p.as_ptr(), p.len()), BK_OK),
                    None => assert_eq!(bk_data_reader_finish(r), BK_OK),
                },
                BK_DATA_END => return out,
                e => panic!("{e}: {}", message()),
            }
        }
    }
}

#[test]
fn a_page_as_a_stream() {
    let input = b"<!DOCTYPE html PUBLIC 'x'><BR/>\xE9 &amp; b</p><!--c--><?t d?><a x=1 x=2>";
    let html = BkHtmlOptions { fallback: BK_ENCODING_WINDOWS_1252, max_errors: 9, ..html_options() };
    for size in [1, 5, 100] {
        let mut r = null_mut();
        assert_eq!(unsafe { bk_data_reader_new_html(null(), &html, &mut r) }, BK_OK);
        let before = Doc::from(|d| unsafe { bk_data_reader_html_report(r, d) }).unwrap().rust();
        assert!(top(&before).get("encoding").unwrap().is_null());
        let got = events(r, input, size);
        let want = [
            "18 |html PUBLIC \"x\"|0|0",
            "13 br||1|0",
            "11 |é & b|0|0",
            "14 p||0|0",
            "15 |c|0|0",
            "17 t|d|0|0",
            "13 a||0|0 x=1",
        ];
        assert_eq!(got, want);
        let told = Doc::from(|d| unsafe { bk_data_reader_html_report(r, d) }).unwrap().rust();
        assert_eq!(top(&told).get("encoding").unwrap().as_str(), Some("windows-1252"));
        assert_eq!(
            top(&told).get("errors").unwrap().at(0).unwrap().get("code").unwrap().as_str(),
            Some("duplicate-attribute")
        );
        let none = Doc::from(|d| unsafe { bk_data_reader_next_document(r, d) });
        assert_eq!(none.err(), Some(BK_ERR_INVALID));
        assert_eq!(unsafe { bk_data_reader_free(r) }, BK_OK);
    }
    unsafe {
        let (mut r, mut w) = (null_mut(), null_mut());
        assert_eq!(bk_data_reader_new(BK_DATA_HTML, null(), &mut r), BK_OK);
        assert_eq!(events(r, b"<p>x", 9), ["13 p||0|0", "11 |x|0|0"]);
        assert_eq!(bk_data_reader_free(r), BK_OK);
        assert_eq!(bk_data_reader_new(BK_DATA_XML, null(), &mut r), BK_OK);
        assert_eq!(Doc::from(|d| bk_data_reader_html_report(r, d)).err(), Some(BK_ERR_INVALID));
        assert_eq!(bk_data_reader_free(r), BK_OK);
        assert_eq!(bk_data_writer_new(BK_DATA_HTML, null(), &mut w), BK_ERR_INVALID);
    }
}

#[test]
fn a_pages_binary_form_goes_through_events() {
    let doc = page("<!DOCTYPE html><p id=a>x<svg><g/></svg><math><mi>y</mi></math>");
    let bytes = doc.write(doc.root(), BK_DATA_BINARY, None);
    unsafe {
        let (mut r, mut w) = (null_mut(), null_mut());
        assert_eq!(bk_data_reader_new(BK_DATA_BINARY, null(), &mut r), BK_OK);
        assert_eq!(bk_data_writer_new(BK_DATA_BINARY, null(), &mut w), BK_OK);
        assert_eq!(bk_data_reader_feed(r, bytes.as_ptr(), bytes.len()), BK_OK);
        assert_eq!(bk_data_reader_finish(r), BK_OK);
        let mut spaces = Vec::new();
        loop {
            let mut e = std::mem::MaybeUninit::<BkDataEvent>::uninit();
            if bk_data_reader_next(r, e.as_mut_ptr()) == BK_DATA_END {
                break;
            }
            let mut e = e.assume_init();
            let text = grab_s(|b, c, l| bk_data_reader_text(r, b, c, l)).unwrap();
            let name = grab_s(|b, c, l| bk_data_reader_name(r, b, c, l)).unwrap();
            let attr = |i, f: unsafe extern "C" fn(*const BkDataReader, usize, *mut u8, usize, *mut usize) -> i32| {
                grab_s(|b, c, l| f(r, i, b, c, l)).unwrap()
            };
            let kept: Vec<(String, String)> = (0..e.attr_count)
                .map(|i| (attr(i, bk_data_reader_attr_name), attr(i, bk_data_reader_attr_value)))
                .collect();
            let attrs: Vec<BkDataAttr> = kept
                .iter()
                .map(|(n, v)| BkDataAttr { name: s(n).0, name_len: n.len(), value: s(v).0, value_len: v.len() })
                .collect();
            (e.text, e.name, e.attrs) = (s(&text).0, s(&name).0, attrs.as_ptr());
            if e.kind == BK_DATA_EV_START_HTML_ELEMENT {
                spaces.push(e.i);
            }
            assert_eq!(bk_data_writer_write(w, &e), BK_OK, "{}", message());
        }
        assert_eq!(spaces, [1, 1, 1, 1, 2, 2, 3, 3]);
        assert_eq!(bk_data_writer_finish(w), BK_OK);
        let (mut n, mut got) = (0, vec![0; bytes.len() + 1]);
        assert_eq!(bk_data_writer_take(w, got.as_mut_ptr(), got.len(), &mut n), BK_OK);
        assert_eq!(got[..n], bytes[..]);
        assert_eq!((bk_data_reader_free(r), bk_data_writer_free(w)), (BK_OK, BK_OK));
    }
}

// ------------------------------------------------------------------ CSS

fn object(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// What the header says a component is.
fn component(c: &Component) -> Value {
    let number = |kind: &str, n: &css::Number| {
        let value = if n.is_integer() { Value::Int(n.value() as i64) } else { Value::Float(n.value()) };
        vec![("type", kind.into()), ("value", value), ("text", n.text().into())]
    };
    let one = |kind: &str, v: &str| object(vec![("type", kind.into()), ("value", v.into())]);
    let bare = |kind: &str| object(vec![("type", kind.into())]);
    match &c.kind {
        ComponentKind::Function { name, args } => {
            object(vec![("type", "function".into()), ("name", name.as_str().into()), ("args", components(args))])
        }
        ComponentKind::Block { bracket, items } => object(vec![
            ("type", "block".into()),
            ("bracket", bracket.open().to_string().into()),
            ("items", components(items)),
        ]),
        ComponentKind::Token(t) => match t {
            Token::Ident(v) => one("ident", v),
            Token::AtKeyword(v) => one("at-keyword", v),
            Token::String(v) => one("string", v),
            Token::Url(v) => one("url", v),
            Token::Delim(v) => one("delim", &v.to_string()),
            Token::Hash { name, id } => {
                object(vec![("type", "hash".into()), ("value", name.as_str().into()), ("id", (*id).into())])
            }
            Token::Number(n) => object(number("number", n)),
            Token::Percentage(n) => object(number("percentage", n)),
            Token::Dimension { number: n, unit } => {
                let mut v = number("dimension", n);
                v.push(("unit", unit.as_str().into()));
                object(v)
            }
            Token::UnicodeRange { start, end } => object(vec![
                ("type", "unicode-range".into()),
                ("start", Value::Int((*start).into())),
                ("end", Value::Int((*end).into())),
            ]),
            Token::Close(b) => object(vec![("type", "close".into()), ("bracket", b.close().to_string().into())]),
            Token::BadString => bare("bad-string"),
            Token::BadUrl => bare("bad-url"),
            Token::Whitespace => bare("whitespace"),
            Token::Cdo => bare("cdo"),
            Token::Cdc => bare("cdc"),
            Token::Colon => bare("colon"),
            Token::Semicolon => bare("semicolon"),
            Token::Comma => bare("comma"),
            t => panic!("{t:?}"),
        },
    }
}

fn components(list: &[Component]) -> Value {
    Value::Array(list.iter().map(component).collect())
}

fn rule(r: &Rule) -> Value {
    object(vec![
        ("type", "rule".into()),
        ("at", r.at.clone().into()),
        ("text", components_to_string(&r.prelude).into()),
        ("prelude", components(&r.prelude)),
        ("items", r.block.as_ref().map_or(Value::Null, |b| items(&b.items))),
    ])
}

fn items(list: &[Item]) -> Value {
    let one = |i: &Item| match i {
        Item::Rule(r) => rule(r),
        Item::Declaration(d) => object(vec![
            ("type", "declaration".into()),
            ("name", d.name.as_str().into()),
            ("text", d.text.clone().unwrap_or_else(|| components_to_string(&d.value)).into()),
            ("important", d.important.into()),
            ("value", components(&d.value)),
        ]),
    };
    Value::Array(list.iter().map(one).collect())
}

fn errors(list: &[CssError]) -> Value {
    let one = |e: &CssError| {
        object(vec![
            ("code", e.code.into()),
            ("line", Value::Int(e.pos.line.into())),
            ("column", Value::Int(e.pos.column.into())),
            ("offset", Value::Int(e.pos.offset as i64)),
        ])
    };
    Value::Array(list.iter().map(one).collect())
}

fn value_of(d: Result<Doc, i32>) -> Value {
    let d = d.unwrap_or_else(|_| panic!("{}", message())).rust();
    d.to_value(d.root()).unwrap()
}

#[test]
fn css_is_rusts() {
    let suite = fixture(include_bytes!("assets/web/css_syntax.json.gz"));
    let opts = CssOptions { max_errors: 20, ..CssOptions::default() };
    let copts = BkCssOptions { max_errors: 20, ..css_options() };
    let mut count = 0;
    let extra = ["@import 'a';a{unicode-range:U+26;b:c!important;--x: 1 /**/ 2 ;&:hover{d:e}}@media print{f{g:h}} )"];
    let inputs = top(&suite).entries().flat_map(|(_, cases)| cases.items());
    let inputs = inputs.map(|c| c.at(0).unwrap());
    let sources: Vec<Vec<u8>> = inputs
        .map(|i| match i.as_str() {
            Some(t) => t.as_bytes().to_vec(),
            None => i.get("css_bytes").unwrap().as_str().unwrap().chars().map(|c| c as u8).collect(),
        })
        .chain(extra.iter().map(|e| e.as_bytes().to_vec()))
        .collect();
    for source in &sources {
        let sheet = StyleSheet::read(source, &opts).unwrap();
        let got = Doc::from(|d| unsafe { bk_css_parse(source.as_ptr(), source.len(), null(), &copts, d) });
        let want = object(vec![
            ("encoding", StyleSheet::encoding(source, &opts).name().into()),
            ("rules", Value::Array(sheet.rules.iter().map(rule).collect())),
            ("errors", errors(&sheet.errors)),
        ]);
        assert_eq!(value_of(got), want, "{source:?}");
        count += 1;
        let Ok(text) = std::str::from_utf8(source) else { continue };
        let (t, len) = s(text);
        let (list, wrong) = css::read_declarations(text, &opts).unwrap();
        let got = Doc::from(|d| unsafe { bk_css_parse_declarations(t, len, null(), &copts, d) });
        assert_eq!(value_of(got), object(vec![("items", items(&list)), ("errors", errors(&wrong))]), "{text:?}");
        let got = Doc::from(|d| unsafe { bk_css_parse_components(t, len, null(), d) });
        assert_eq!(value_of(got), components(&css::parse_components(text).unwrap()), "{text:?}");
        let ident = grab_s(|b, c, l| unsafe { bk_css_quote_ident(t, len, b, c, l) }).unwrap();
        let string = grab_s(|b, c, l| unsafe { bk_css_quote_string(t, len, b, c, l) }).unwrap();
        assert_eq!((ident, string), (css::quote_ident(text), css::quote_string(text)));
    }
    assert!(count > 300, "{count}");
}

#[test]
fn css_keeps_its_places_and_limits() {
    let source = "a {\n  color: red;\n  @media print { b: f(1) }\n}";
    let b = source.as_bytes();
    let doc = Doc::from(|d| unsafe { bk_css_parse(b.as_ptr(), b.len(), null(), null(), d) }).unwrap().rust();
    let a = top(&doc).get("rules").unwrap().at(0).unwrap();
    let at = |n: Node| (n.pos().line, n.pos().column, n.pos().offset as usize);
    let item = |n: Node<'static>, i| n.get("items").unwrap().at(i).unwrap();
    // (for the closure's sake: the document lives to the end of the test)
    let a: Node<'static> = unsafe { std::mem::transmute(a) };
    assert_eq!((at(a), at(item(a, 0)), at(item(a, 1))), ((1, 1, 0), (2, 3, 6), (3, 3, 20)));
    let f = item(item(a, 1), 0).get("value").unwrap().at(0).unwrap();
    assert_eq!(at(f).2, source.find("f(").unwrap());

    // Deep nesting comes through, and more than the limit is an error with a place.
    let deep = "(".repeat(900);
    let opts = BkDataOptions { max_depth: 0, ..data_options() };
    let (t, len) = s(&deep);
    let doc = Doc::from(|d| unsafe { bk_css_parse_components(t, len, &opts, d) }).unwrap();
    assert_eq!(doc.write(doc.root(), BK_DATA_JSON, None).iter().filter(|&&b| b == b'(').count(), 900);
    assert_eq!(Doc::from(|d| unsafe { bk_css_parse_components(t, len, null(), d) }).err(), Some(BK_ERR_DECODE));
    assert_eq!(offset(), 256);
}

// ------------------------------------------------------------------ selectors

#[test]
fn selectors_find_what_rust_finds() {
    let suite = fixture(include_bytes!("assets/web/css_selectors.json.gz"));
    let mut count = 0;
    let text = |n: Node, i| n.at(i).unwrap().as_str().unwrap().to_string();
    let table = top(&suite).get("table").unwrap();
    let mut pages = vec![(
        table.get("html").unwrap().as_str().unwrap().to_string(),
        table.get("valid").unwrap().items().map(|c| text(c, 0)).collect::<Vec<_>>(),
    )];
    for page in top(&suite).get("pages").unwrap().items() {
        pages.push((text(page, 1), page.at(2).unwrap().items().map(|a| text(a, 2)).collect()));
    }
    for (html, selectors) in pages {
        let (doc, want) = (page(&html), Document::parse_html(&html).unwrap());
        let body = want.query("body").unwrap().unwrap();
        // The two trees are made alike, so the ids are the same.
        assert_eq!(query(&doc, 0, "body"), body.id().get());
        for selector in selectors {
            let (t, len) = s(&selector);
            let mut h = null_mut();
            let made = unsafe { bk_css_selector_new(t, len, null(), 0, 0, 0, &mut h) };
            let rust = match Selector::parse(&selector) {
                Ok(r) => r,
                Err(e) => {
                    let mut found = 0;
                    assert_eq!(made, BK_ERR_DECODE);
                    assert_eq!((message(), offset()), (e.to_string(), e.offset));
                    assert_eq!(unsafe { bk_data_query(doc.0, 0, t, len, &mut found) }, BK_ERR_DECODE);
                    assert_eq!(message(), e.to_string());
                    continue;
                }
            };
            assert_eq!(made, BK_OK);
            count += 1;
            let written = grab_s(|b, c, l| unsafe { bk_css_selector_text(h, b, c, l) }).unwrap();
            assert_eq!(written, rust.to_string());
            let mut spec = [BkCssSpecificity::default(); 40];
            let mut n = 0;
            assert_eq!(unsafe { bk_css_selector_specificities(h, spec.as_mut_ptr(), 40, &mut n) }, BK_OK);
            let spec: Vec<_> = spec[..n].iter().map(|s| (s.ids, s.classes, s.types)).collect();
            assert_eq!(spec, rust.specificities().iter().map(|s| (s.ids, s.classes, s.types)).collect::<Vec<_>>());

            for (from, all) in [(0, want.query_all(&selector).unwrap()), (body.id().get(), rust.query_all(body))] {
                let all: Vec<u32> = all.iter().map(|n| n.id().get()).collect();
                let ids = |f: &dyn Fn(*mut u32, usize, *mut usize) -> i32| {
                    let (mut n, mut arr) = (0, vec![0; all.len() + 1]);
                    assert_eq!(f(arr.as_mut_ptr(), arr.len(), &mut n), BK_OK);
                    arr.truncate(n);
                    arr
                };
                assert_eq!(ids(&|a, c, n| unsafe { bk_data_query_all(doc.0, from, t, len, a, c, n) }), all);
                assert_eq!(ids(&|a, c, n| unsafe { bk_css_selector_query_all(h, doc.0, from, a, c, n) }), all);
                let first = all.first().copied().unwrap_or(0);
                assert_eq!(query(&doc, from, &selector), first);
                let mut found = 9;
                assert_eq!(unsafe { bk_css_selector_query(h, doc.0, from, &mut found) }, i32::from(first != 0));
                assert_eq!(found, first);
            }
            let last = want.query_all("body *").unwrap().last().copied().unwrap_or(body);
            let id = last.id().get();
            let (yes, near) = (i32::from(rust.matches(last)), rust.closest(last).map_or(0, |n| n.id().get()));
            let mut found = [9; 2];
            unsafe {
                assert_eq!(bk_data_matches(doc.0, id, t, len), yes);
                assert_eq!(bk_css_selector_matches(h, doc.0, id), yes);
                assert_eq!(bk_data_closest(doc.0, id, t, len, &mut found[0]), i32::from(near != 0));
                assert_eq!(bk_css_selector_closest(h, doc.0, id, &mut found[1]), i32::from(near != 0));
                assert_eq!(found, [near; 2]);
                assert_eq!(bk_css_selector_free(h), BK_OK);
            }
        }
    }
    assert!(count > 400, "{count}");
}

#[test]
fn selectors_with_namespaces_and_limits() {
    let xml = b"<b xmlns:x='urn:x'><x:t/><t/></b>";
    let doc = Doc::from(|d| unsafe { bk_data_parse(BK_DATA_XML, xml.as_ptr(), xml.len(), null(), d) }).unwrap();
    let ((t, len), (n, nlen), (v, vlen)) = (s("y|t"), s("y"), s("urn:x"));
    let space = BkDataAttr { name: n, name_len: nlen, value: v, value_len: vlen };
    unsafe {
        let mut h = null_mut();
        assert_eq!(bk_css_selector_new(t, len, null(), 0, 0, 0, &mut h), BK_ERR_DECODE);
        assert_eq!(bk_css_selector_new(t, len, &space, 1, 2, 0, &mut h), BK_ERR_DECODE);
        assert_eq!(bk_css_selector_new(t, len, null(), 1, 0, 0, &mut h), BK_ERR_NULL);
        assert_eq!(bk_css_selector_new(t, len, &space, 1, 0, 0, &mut h), BK_OK);
        let (mut arr, mut count) = ([0; 4], 0);
        assert_eq!(bk_css_selector_query_all(h, doc.0, 0, arr.as_mut_ptr(), 4, &mut count), BK_OK);
        assert_eq!((count, arr[0]), (1, query(&doc, 0, "t:first-child")));
        assert_eq!(bk_css_selector_query(h, doc.0, 999, arr.as_mut_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_css_selector_query(h, null(), 0, arr.as_mut_ptr()), BK_ERR_NULL);
        assert_eq!(bk_css_selector_free(h), BK_OK);
        assert_eq!(bk_css_selector_free(h), BK_ERR_HANDLE);
        assert_eq!(bk_css_selector_query(h, doc.0, 0, arr.as_mut_ptr()), BK_ERR_HANDLE);
        assert_eq!((bk_css_selector_free(null_mut()), bk_url_free(null_mut())), (BK_OK, BK_OK));
    }
}

// ------------------------------------------------------------------ URLs

fn url(text: &str, base: *const BkUrl, encoding: u32) -> Result<*mut BkUrl, i32> {
    let (t, len) = s(text);
    let mut u = null_mut();
    match unsafe { bk_url_parse(t, len, base, encoding, &mut u) } {
        BK_OK => Ok(u),
        e => Err(e),
    }
}

fn get(u: *const BkUrl, part: u32) -> String {
    grab_s(|b, c, l| unsafe { bk_url_get(u, part, b, c, l) }).unwrap()
}

fn code() -> String {
    grab_s(|b, c, l| unsafe { bk_url_error_code(b, c, l) }).unwrap()
}

fn parts(u: &Url) -> Vec<String> {
    (0..11).map(|p| u.get(UrlPart::try_from(p).unwrap())).collect()
}

fn check(u: *mut BkUrl, want: &Url) {
    assert_eq!((0..11).map(|p| get(u, p)).collect::<Vec<_>>(), parts(want));
    assert_eq!(grab_s(|b, c, l| unsafe { bk_url_display(u, b, c, l) }).unwrap(), want.to_display());
    let segments: Vec<Value> = want.segments().map(Value::from).collect();
    assert_eq!(value_of(Doc::from(|d| unsafe { bk_url_segments(u, d) })), Value::Array(segments));
    let mut i = BkUrlInfo::default();
    assert_eq!(unsafe { bk_url_info(u, &mut i) }, BK_OK);
    let port = |p: Option<u16>| p.map_or(-1, i32::from);
    assert_eq!((i.port, i.port_or_default), (port(want.port()), port(want.port_or_default())));
    let flags = [i.is_special, i.is_opaque, i.has_query, i.has_fragment].map(|f| f == 1);
    assert_eq!(flags, [want.is_special(), want.is_opaque(), want.query().is_some(), want.fragment().is_some()]);
    use brightkiln::web::url::Host;
    let (kind, address) = match want.host() {
        None => (BK_URL_HOST_NONE, vec![]),
        Some(Host::Domain(_)) => (BK_URL_HOST_DOMAIN, vec![]),
        Some(Host::Ipv4(a)) => (BK_URL_HOST_IPV4, a.octets().to_vec()),
        Some(Host::Ipv6(a)) => (BK_URL_HOST_IPV6, a.octets().to_vec()),
        Some(Host::Opaque(_)) => (BK_URL_HOST_OPAQUE, vec![]),
        Some(Host::Empty) => (BK_URL_HOST_EMPTY, vec![]),
    };
    assert_eq!((i.host_kind, &i.address[..address.len()]), (kind, &address[..]));
    assert!(i.address[address.len()..].iter().all(|&b| b == 0));
}

#[test]
fn urls_are_rusts() {
    let suite = fixture(include_bytes!("assets/web/urls.json.gz"));
    let text = |n: Node, k: &str| n.get(k).and_then(|v| v.as_str().map(str::to_string));
    let (mut good, mut bad) = (0, 0);
    for test in top(&suite).get("urltestdata").unwrap().items() {
        let (input, base) = (text(test, "input").unwrap(), text(test, "base"));
        let rust_base = base.as_deref().map(Url::parse);
        let c_base = base.as_deref().map(|b| url(b, null(), 0));
        assert_eq!(rust_base.as_ref().map(Result::is_ok), c_base.map(|b| b.is_ok()));
        let (rust_base, c_base) = match (&rust_base, c_base) {
            (Some(Ok(r)), Some(Ok(c))) => (Some(r), c),
            (Some(Err(_)), _) => continue,
            _ => (None, null_mut()),
        };
        let opts = UrlOptions { base: rust_base, encoding: Encoding::ShiftJis, max_errors: 30 };
        let want = Url::parse_report(&input, &opts);
        let got = url(&input, c_base, BK_ENCODING_SHIFT_JIS);
        match (&want, got) {
            (Ok((want, _)), Ok(u)) => {
                check(u, want);
                assert_eq!(code(), "");
                assert_eq!(unsafe { bk_url_free(u) }, BK_OK);
                good += 1;
            }
            (Err(e), Err(BK_ERR_DECODE)) => {
                assert_eq!((code(), offset(), message()), (e.code.into(), e.offset as u64, e.to_string()));
                bad += 1;
            }
            (w, g) => panic!("{input:?}: {g:?}, not {w:?}"),
        }
        let ((t, len), mut d) = (s(&input), null_mut());
        let fine = unsafe { bk_url_check(t, len, c_base, BK_ENCODING_SHIFT_JIS, 30, &mut d) };
        assert_eq!(fine, i32::from(want.is_ok()));
        let listed = Doc(d).rust();
        let wrong = want.map_or_else(|e| vec![e], |w| w.1);
        let listed: Vec<_> = top(&listed)
            .items()
            .map(|e| {
                format!(
                    "byte {}: {} {}",
                    e.get("offset").unwrap().as_i64().unwrap(),
                    text(e, "message").unwrap(),
                    text(e, "code").unwrap()
                )
            })
            .collect();
        assert_eq!(listed, wrong.iter().map(|e| format!("{e} {}", e.code)).collect::<Vec<_>>());
        assert_eq!(unsafe { bk_url_free(c_base) }, BK_OK);
    }
    assert!(good > 500 && bad > 200, "{good} {bad}");
    let names = [
        "href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash",
    ];
    for (name, tests) in top(&suite).get("setters_tests").unwrap().entries() {
        let part = names.iter().position(|n| *n == name).unwrap() as u32;
        for test in tests.items() {
            let (href, value) = (text(test, "href").unwrap(), text(test, "new_value").unwrap());
            let (mut want, first) = (Url::parse(&href).unwrap(), url(&href, null(), 0).unwrap());
            let mut u = null_mut();
            assert_eq!(unsafe { bk_url_clone(first, &mut u) }, BK_OK);
            let (t, len) = s(&value);
            let done = unsafe { bk_url_set(u, part, t, len) };
            match want.set(UrlPart::try_from(part).unwrap(), &value) {
                Ok(()) => assert_eq!((done, code().as_str()), (BK_OK, "")),
                Err(e) => assert_eq!((done, code(), offset()), (BK_ERR_INVALID, e.code.into(), e.offset as u64)),
            }
            check(u, &want);
            check(first, &Url::parse(&href).unwrap());
            assert_eq!(unsafe { (bk_url_free(u), bk_url_free(first)) }, (BK_OK, BK_OK));
        }
    }
}

#[test]
fn queries_and_percent_signs() {
    let (t, len) = s("a=1&b=x+y%26&&c&a=%E9");
    let got = value_of(Doc::from(|d| unsafe { bk_url_params_parse(t, len, d) }));
    let want = [("a", "1"), ("b", "x y&"), ("c", ""), ("a", "\u{FFFD}")];
    assert_eq!(got, Value::Array(want.iter().map(|(n, v)| Value::Array(vec![(*n).into(), (*v).into()])).collect()));
    let pairs = [("a b", "é☃"), ("c", "")].map(|(n, v)| BkDataAttr {
        name: s(n).0,
        name_len: n.len(),
        value: s(v).0,
        value_len: v.len(),
    });
    let write = |e| grab_s(|b, c, l| unsafe { bk_url_params_write(pairs.as_ptr(), 2, e, b, c, l) }).unwrap();
    assert_eq!(write(BK_ENCODING_NONE), "a+b=%C3%A9%E2%98%83&c=");
    assert_eq!(write(BK_ENCODING_WINDOWS_1252), "a+b=%E9%26%239731%3B&c=");
    let (t, len) = s("a/é");
    assert_eq!(grab_s(|b, c, l| unsafe { bk_url_percent_encode(t, len, b, c, l) }).unwrap(), "a%2F%C3%A9");
    let (t, len) = s("%FF%2x");
    assert_eq!(grab(|b, c, l| unsafe { bk_url_percent_decode(t, len, b, c, l) }).unwrap().1, b"\xFF%2x");
}

#[test]
fn host_names_are_rusts() {
    let suite = fixture(include_bytes!("assets/web/urls.json.gz"));
    let sets = [(BK_IDNA_DEFAULT, IdnaOptions::default()), (BK_IDNA_STRICT, IdnaOptions::strict())];
    for test in top(&suite).get("IdnaTestV2").unwrap().items() {
        let name = test.get("input").unwrap().as_str().unwrap();
        let (t, len) = s(name);
        for (flags, opts) in &sets {
            let got = grab_s(|b, c, l| unsafe { bk_idna_to_ascii(t, len, *flags, b, c, l) });
            match idna::to_ascii(name, opts) {
                Ok(want) => assert_eq!(got.unwrap(), want),
                Err(e) => assert_eq!((got, message()), (Err(BK_ERR_DECODE), e.to_string())),
            }
            let (fine, shown) = grab(|b, c, l| unsafe { bk_idna_to_unicode(t, len, *flags, b, c, l) }).unwrap();
            let (want, wrong) = idna::to_unicode(name, opts);
            assert_eq!((fine, String::from_utf8(shown).unwrap()), (i32::from(wrong.is_none()), want));
            if let Some(e) = wrong {
                assert_eq!(message(), e.to_string());
            }
        }
        let code = grab_s(|b, c, l| unsafe { bk_idna_punycode_encode(t, len, b, c, l) }).unwrap();
        assert_eq!(Some(&code), idna::punycode_encode(name).as_ref());
        let (t, len) = s(&code);
        assert_eq!(grab_s(|b, c, l| unsafe { bk_idna_punycode_decode(t, len, b, c, l) }).unwrap(), name);
    }
    let (t, len) = s("a_");
    assert_eq!(grab_s(|b, c, l| unsafe { bk_idna_punycode_decode(t, len, b, c, l) }), Err(BK_ERR_DECODE));
}

// ------------------------------------------------------------------ what is not right

#[test]
fn options_and_arguments_are_checked() {
    let parse =
        |o: &BkHtmlOptions| Doc::from(|d| unsafe { bk_html_parse(null(), 0, null(), o, null(), d, null_mut()) }).err();
    let o = html_options();
    assert_eq!(parse(&o), None);
    let wrong = [
        BkHtmlOptions { struct_size: 0, ..o },
        BkHtmlOptions { struct_size: o.struct_size + 8, ..o },
        BkHtmlOptions { encoding: 41, ..o },
        BkHtmlOptions { fallback: u32::MAX, ..o },
        BkHtmlOptions { scripting: 2, ..o },
    ];
    for w in &wrong {
        assert_eq!(parse(w), Some(BK_ERR_INVALID), "{w:?}");
    }
    let sheet = |o: &BkCssOptions| Doc::from(|d| unsafe { bk_css_parse(null(), 0, null(), o, d) }).err();
    let c = css_options();
    assert_eq!(sheet(&c), None);
    assert_eq!(sheet(&BkCssOptions { struct_size: 4, ..c }), Some(BK_ERR_INVALID));
    assert_eq!(sheet(&BkCssOptions { encoding: 99, ..c }), Some(BK_ERR_INVALID));

    let bad = b"\xFF";
    let (t, mut n, mut id, mut h) = (bad.as_ptr() as *const c_char, 0, 0, null_mut());
    unsafe {
        assert_eq!(bk_encoding_name(0, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_encoding_name(1, null_mut(), 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_encoding_encode(1, t, 1, null_mut(), 0, &mut n, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_encoding_stream_new(1, 2, &mut h), BK_ERR_INVALID);
        assert_eq!(bk_encoding_stream_feed(null_mut(), null(), 0), BK_ERR_NULL);
        assert_eq!(url("https://x", null(), 41), Err(BK_ERR_INVALID));
        assert_eq!(bk_url_parse(t, 1, null(), 0, null_mut()), BK_ERR_NULL);
        let u = url("https://x", null(), 0).unwrap();
        assert_eq!(bk_url_get(u, 11, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_url_set(u, 5, t, 1), BK_ERR_INVALID);
        assert_eq!(bk_url_set(u, 5, null(), 1), BK_ERR_NULL);
        assert_eq!(bk_url_free(u), BK_OK);
        assert_eq!(url("a", u, 0), Err(BK_ERR_HANDLE));
        assert_eq!(bk_url_get(u, 0, null_mut(), 0, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_idna_to_ascii(t, 0, 32, null_mut(), 0, &mut n), BK_ERR_INVALID);
        let doc = page("<p>");
        assert_eq!(bk_data_query(doc.0, 0, t, 1, &mut id), BK_ERR_INVALID);
        assert_eq!(bk_data_query(doc.0, 0, s("p").0, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_data_matches(doc.0, 0, s("p").0, 1), BK_ERR_INVALID);
        assert_eq!(bk_html_quirks(null(), &mut id), BK_ERR_NULL);
        let limited = BkDataOptions { max_input: 2, ..data_options() };
        let got = Doc::from(|d| bk_html_parse(b"<p>".as_ptr(), 3, &limited, null(), null(), d, null_mut()));
        assert_eq!(got.err(), Some(BK_ERR_DECODE));
    }
}
