//! The C API of the cascade against the Rust one, on the test pages; what it says of wrong handles, options and texts; its callback.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, ReadOptions, Value};
use brightkiln::web::css::{Cascade, ComputedStyle, Media, StyleSheet};
use brightkiln::*;
use std::os::raw::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// (the handles are counted, so one test at a time)
static ONE: Mutex<()> = Mutex::new(());

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn text(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> (i32, String) {
    let mut n = 0;
    let code = f(null_mut(), 0, &mut n);
    let (mut buf, mut again) = (vec![0u8; n], 0);
    if code >= 0 {
        assert_eq!((f(buf.as_mut_ptr(), n, &mut again), again), (code, n));
    }
    (code, String::from_utf8(buf).unwrap())
}

fn new_doc(html: &str) -> *mut BkDataDoc {
    let mut doc = null_mut();
    let code = unsafe { bk_html_parse(html.as_ptr(), html.len(), null(), null(), null(), &mut doc, null_mut()) };
    assert_eq!(code, BK_OK);
    doc
}

/// A document's value, and frees it.
fn taken(doc: *mut BkDataDoc) -> Value {
    let mut root = 0;
    assert_eq!(unsafe { bk_data_root(doc, &mut root) }, BK_OK);
    let (code, json) = text(|b, c, n| unsafe { bk_data_write(doc, root, BK_DATA_JSON, null(), b, c, n) });
    assert_eq!((code, unsafe { bk_data_doc_free(doc) }), (BK_OK, BK_OK));
    Document::parse_json(&json).map(|d| d.to_value(d.root()).unwrap()).unwrap()
}

fn new(media: *const BkCssMedia) -> *mut BkCssCascade {
    let mut c = null_mut();
    assert_eq!(unsafe { bk_css_cascade_new(media, 1, &mut c) }, BK_OK);
    c
}

fn styles(c: *const BkCssCascade, doc: *const BkDataDoc) -> *mut BkCssStyles {
    let mut out = null_mut();
    assert_eq!(unsafe { bk_css_cascade_styles(c, doc, &mut out) }, BK_OK);
    out
}

fn none_left() {
    assert_eq!((bk_css_cascade_live_handles(), bk_css_styles_live_handles(), bk_rich_text_live_handles()), (0, 0, 0));
    assert_eq!(bk_data_doc_live_handles(), 0);
}

#[test]
fn styles_are_rusts() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gz = include_bytes!("assets/web/css_cascade.json.gz");
    let all = Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap();
    let files = all.node(all.root()).unwrap();
    let part = |v: &brightkiln::data::Node, k| v.get(k).and_then(|n| n.as_str().map(str::to_string)).unwrap();
    for file in files.items().filter(|f| part(f, "file") == "random") {
        for page in file.get("pages").unwrap().items().take(12) {
            let html = part(&file, "start") + page.at(0).unwrap().as_str().unwrap() + &part(&file, "end");
            let doc = Document::parse_html(&html).unwrap();
            let mut cascade = Cascade::new(Media::screen(800.0, 600.0));
            cascade.add_page(&doc, "", &mut |_| None);
            let want = cascade.styles(&doc);
            unsafe {
                let mut m = std::mem::MaybeUninit::uninit();
                assert_eq!(bk_css_media_default(m.as_mut_ptr()), BK_OK);
                let mut m = m.assume_init();
                (m.width, m.height) = (800.0, 600.0);
                let (c, d) = (new(&m), new_doc(&html));
                assert_eq!(bk_css_cascade_add_page(c, d, null(), 0, null()), BK_OK);
                let st = styles(c, d);
                let mut count = 0;
                assert_eq!((bk_css_styles_count(st, &mut count), count), (BK_OK, want.len()));
                for e in doc.query_all("*").unwrap() {
                    let id = e.id().get();
                    let Some(w) = want.get(e) else {
                        assert_eq!(bk_css_styles_has(st, id), 0);
                        continue;
                    };
                    assert_eq!(bk_css_styles_has(st, id), 1);
                    let mut values = null_mut();
                    assert_eq!(bk_css_styles_values(st, id, &mut values), BK_OK);
                    let own = ComputedStyle::properties().map(|p| (p.to_string(), w.get(p).unwrap()));
                    let custom = w.custom_properties().map(|(k, v)| (k.to_string(), v.to_string()));
                    let all = own.chain(custom).map(|(k, v)| (k, Value::String(v))).collect();
                    assert_eq!(taken(values), Value::Object(all));
                    for p in ["width", "margin-left", "opacity", "color", "line-height", "border", "--a", "cursor"] {
                        let (n, len) = s(p);
                        let got = text(|b, c, l| bk_css_styles_get(st, id, n, len, b, c, l));
                        assert_eq!(got, (w.get(p).is_some().into(), w.get(p).unwrap_or_default()));
                        let (mut v, mut rgba) = (0.0, [0f32; 4]);
                        let is = |code: i32, v: f64| (code == 1).then_some(v);
                        let code = bk_css_styles_px(st, id, n, len, null(), &mut v);
                        assert_eq!(is(code, v), w.px(p, None));
                        let code = bk_css_styles_px(st, id, n, len, &50.0, &mut v);
                        assert_eq!(is(code, v), w.px(p, Some(50.0)));
                        let code = bk_css_styles_number(st, id, n, len, &mut v);
                        assert_eq!(is(code, v), w.number(p));
                        let code = bk_css_styles_color(st, id, n, len, rgba.as_mut_ptr());
                        assert_eq!((code == 1).then_some(rgba), w.color(p));
                    }
                    let css = text(|b, c, l| bk_css_styles_text_style(st, id, b, c, l)).1;
                    assert_eq!(css, w.text_style().to_css());
                    let (n, len) = s("margin");
                    let mut made = null_mut();
                    assert_eq!(bk_css_styles_declarations(st, id, n, len, &mut made), BK_OK);
                    let Value::Array(got) = taken(made) else { panic!() };
                    let want = want.declarations(e, "margin");
                    assert_eq!(got.len(), want.len());
                    for (g, w) in got.iter().zip(want) {
                        let Value::Object(g) = g else { panic!() };
                        let of = |k| g.iter().find(|p| p.0 == k).map(|p| p.1.clone()).unwrap();
                        assert_eq!((of("name"), of("value")), (Value::String(w.name), Value::String(w.value)));
                        assert_eq!(of("selector"), w.selector.map_or(Value::Null, Value::String));
                        assert_eq!(of("layer"), w.layer.map_or(Value::Null, Value::String));
                        assert_eq!(
                            (of("origin"), of("line")),
                            (Value::Int(w.origin as i64), Value::Int(w.pos.line.into()))
                        );
                    }
                }
                let (mut rich, mut links) = (null_mut(), null_mut());
                assert_eq!(bk_css_styles_rich_text(st, d, 0, &mut rich, &mut links), BK_OK);
                let page = want.rich_text(doc.node(doc.root()).unwrap());
                assert_eq!(text(|b, c, l| bk_rich_text_text(rich, b, c, l)).1, page.text.text());
                let mut spans = 0;
                assert_eq!((bk_rich_text_span_count(rich, &mut spans), spans), (BK_OK, page.text.spans().len()));
                let Value::Array(got) = taken(links) else { panic!() };
                assert_eq!(got.len(), page.links.len());
                assert_eq!((bk_rich_text_free(rich), bk_data_doc_free(d)), (BK_OK, BK_OK));
                assert_eq!((bk_css_styles_free(st), bk_css_cascade_free(c)), (BK_OK, BK_OK));
            }
        }
    }
    none_left();
}

/// What the callback gives, by address, and what it was asked.
struct Shelf {
    sheets: Vec<(&'static str, &'static str)>,
    asked: Vec<String>,
    gives_up: bool,
    /// One to change from inside.
    other: *mut BkCssCascade,
}

unsafe extern "C" fn read(
    user: *mut c_void,
    address: *const c_char,
    len: usize,
    out_css: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    let shelf = &mut *(user as *mut Shelf);
    let address = std::str::from_utf8(std::slice::from_raw_parts(address.cast(), len)).unwrap();
    shelf.asked.push(address.to_string());
    if !shelf.other.is_null() {
        assert_eq!(add(shelf.other, "p { left: 8px }", "", null()), BK_OK);
    }
    match shelf.sheets.iter().find(|s| s.0 == address) {
        _ if shelf.gives_up => -7,
        Some((_, css)) => {
            (*out_css, *out_len) = (css.as_ptr(), css.len());
            1
        }
        None => 0,
    }
}

unsafe fn add(c: *mut BkCssCascade, css: &str, address: &str, files: *const BkCssFiles) -> i32 {
    let (a, n) = s(address);
    bk_css_cascade_add(c, css.as_ptr(), css.len(), BK_CSS_ORIGIN_AUTHOR, null(), 0, a, n, files)
}

#[test]
fn a_callback_finds_sheets() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let sheets = vec![("css/b.css", "@import url(c.css); p { top: 2px }"), ("css/c.css", "p { left: 3px; top: 3px }")];
    let mut shelf = Shelf { sheets, asked: Vec::new(), gives_up: false, other: null_mut() };
    let user = &mut shelf as *mut Shelf;
    let files = BkCssFiles { user: user.cast(), read: Some(read) };
    let doc = new_doc("<link rel=stylesheet href=css/b.css><p>");
    unsafe {
        let p = {
            let (q, n) = s("p");
            let mut p = 0;
            assert_eq!(bk_data_query(doc, 0, q, n, &mut p), 1);
            p
        };
        let of = |c: *mut BkCssCascade, name: &str| {
            let st = styles(c, doc);
            let (n, len) = s(name);
            let v = text(|b, c, l| bk_css_styles_get(st, p, n, len, b, c, l)).1;
            assert_eq!(bk_css_styles_free(st), BK_OK);
            v
        };
        let c = new(null());
        assert_eq!(add(c, "@import 'b.css';", "css/a.css", &files), BK_OK);
        assert_eq!((of(c, "top"), of(c, "left")), ("2px".into(), "3px".into()));
        assert_eq!(std::mem::take(&mut (*user).asked), ["css/b.css", "css/c.css"]);
        let c2 = new(null());
        assert_eq!(bk_css_cascade_add_page(c2, doc, null(), 0, &files), BK_OK);
        assert_eq!((of(c2, "top"), of(c2, "left")), ("2px".into(), "3px".into()));
        // One that gives up changes nothing.
        (*user).gives_up = true;
        assert_eq!(add(c, "@import 'b.css'; p { top: 9px }", "css/a.css", &files), BK_ERR_INVALID);
        assert_eq!(of(c, "top"), "2px");
        // It may use the library, but one change at a time.
        ((*user).gives_up, (*user).other) = (false, c2);
        assert_eq!(add(c, "@import 'no.css'; p { top: 4px }", "", &files), BK_OK);
        assert_eq!((of(c, "top"), of(c2, "left")), ("4px".into(), "8px".into()));
        assert_eq!(add(c2, "@import 'no.css'; p { top: 4px }", "", &files), BK_ERR_INVALID);
        assert_eq!(of(c2, "top"), "2px");
        assert_eq!(add(c, "", "", &BkCssFiles { user: null_mut(), read: None }), BK_ERR_INVALID);
        assert_eq!((bk_css_cascade_free(c), bk_css_cascade_free(c2), bk_data_doc_free(doc)), (BK_OK, BK_OK, BK_OK));
    }
    none_left();
}

#[test]
fn arguments_are_checked() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let doc = new_doc("<p>a<template><b>");
    unsafe {
        let mut m = std::mem::MaybeUninit::uninit();
        assert_eq!(bk_css_media_default(m.as_mut_ptr()), BK_OK);
        let m: BkCssMedia = m.assume_init();
        let (q, n) = s("(width: 1280px)");
        assert_eq!((bk_css_media_matches(&m, q, n), bk_css_media_matches(null(), q, n)), (1, 1));
        let feature = |name: &'static str, value: &'static str| BkDataAttr {
            name: s(name).0,
            name_len: name.len(),
            value: s(value).0,
            value_len: value.len(),
        };
        let dark = [feature("prefers-color-scheme", "dark")];
        let (q, n) = s("(prefers-color-scheme: dark)");
        let with = BkCssMedia { features: dark.as_ptr(), feature_count: 1, ..m };
        assert_eq!((bk_css_media_matches(&with, q, n), bk_css_media_matches(&m, q, n)), (1, 0));
        let bad = [feature("prefers-color-scheme", "green")];
        let mut c = null_mut();
        for wrong in [
            BkCssMedia { struct_size: 8, ..m },
            BkCssMedia { width: f64::NAN, ..m },
            BkCssMedia { height: -1.0, ..m },
            BkCssMedia { scale: f64::INFINITY, ..m },
            BkCssMedia { print: 2, ..m },
            BkCssMedia { features: bad.as_ptr(), feature_count: 1, ..m },
        ] {
            assert_eq!(bk_css_cascade_new(&wrong, 1, &mut c), BK_ERR_INVALID);
        }
        assert_eq!(bk_css_cascade_new(&BkCssMedia { feature_count: 1, ..m }, 1, &mut c), BK_ERR_NULL);
        assert_eq!(bk_css_cascade_new(null(), 2, &mut c), BK_ERR_INVALID);
        assert_eq!(bk_css_cascade_new(null(), 1, null_mut()), BK_ERR_NULL);
        assert!(c.is_null());
        c = new(null());
        assert_eq!(bk_css_cascade_add(c, null(), 0, 3, null(), 0, null(), 0, null()), BK_ERR_INVALID);
        assert_eq!(bk_css_cascade_add(c, null(), 5, 2, null(), 0, null(), 0, null()), BK_ERR_NULL);
        assert_eq!(bk_css_cascade_add(c, null(), 0, 2, null(), 0, null(), 0, null()), BK_OK);
        assert_eq!(bk_css_cascade_styles(c, doc, null_mut()), BK_ERR_NULL);
        let st = styles(c, doc);
        let (w, n) = s("width");
        let (mut len, mut f, mut d, mut rich) = (0, 0.0, null_mut(), null_mut());
        for node in [0, 1, 999] {
            assert_eq!(bk_css_styles_has(st, node), 0);
            assert_eq!(bk_css_styles_get(st, node, w, n, null_mut(), 0, &mut len), BK_ERR_INVALID);
            assert_eq!(bk_css_styles_px(st, node, w, n, null(), &mut f), BK_ERR_INVALID);
            assert_eq!(bk_css_styles_values(st, node, &mut d), BK_ERR_INVALID);
            assert_eq!(bk_css_styles_declarations(st, node, w, n, &mut d), BK_ERR_INVALID);
        }
        assert_eq!(bk_css_styles_rich_text(st, doc, 999, &mut rich, &mut d), BK_ERR_INVALID);
        assert_eq!(bk_css_styles_rich_text(st, doc, 0, null_mut(), &mut d), BK_ERR_NULL);
        assert!(d.is_null() && rich.is_null());
        assert_eq!(bk_css_styles_rich_text(st, doc, 0, &mut rich, null_mut()), BK_OK);
        assert_eq!(bk_rich_text_free(rich), BK_OK);
        let html = (1..20).find(|n| bk_css_styles_has(st, *n) == 1).unwrap();
        assert_eq!(bk_css_styles_px(st, html, w, n, &f64::NAN, &mut f), BK_ERR_INVALID);
        assert_eq!(bk_css_styles_color(st, html, w, n, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_css_styles_get(st, html, w, n, null_mut(), 0, null_mut()), BK_ERR_NULL);
        assert_eq!((bk_css_styles_free(st), bk_css_styles_free(null_mut())), (BK_OK, BK_OK));
        assert_eq!((bk_css_styles_free(st), bk_css_styles_has(st, html)), (BK_ERR_HANDLE, BK_ERR_HANDLE));
        assert_eq!((bk_css_cascade_free(c), bk_css_cascade_free(null_mut())), (BK_OK, BK_OK));
        assert_eq!((bk_css_cascade_free(c), add(c, "", "", null())), (BK_ERR_HANDLE, BK_ERR_HANDLE));
        assert_eq!(bk_data_doc_free(doc), BK_OK);
    }
    none_left();
    // (what `add` reads is what `StyleSheet` does)
    assert!(StyleSheet::parse("p {").is_ok());
}
