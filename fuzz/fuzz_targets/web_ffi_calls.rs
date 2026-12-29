#![no_main]
//! The C API of web documents driven by bytes (0.37): each byte picks a call on a small pool of documents, selectors, URLs and
//! encoding streams, some of them freed, with texts and numbers from the next bytes. Nothing may panic, every status must be one
//! the header knows, what a call says it gave must fit, and freed handles must be refused.
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn get(&mut self) -> u8 {
        let (&b, rest) = self.0.split_first().unwrap_or((&0, &[]));
        self.0 = rest;
        b
    }
    /// A length byte, then that many bytes.
    fn chunk(&mut self) -> &'a [u8] {
        let n = (self.get() as usize).min(self.0.len());
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    /// A small number, now and then one that is none of anything.
    fn number(&mut self, below: u32) -> u32 {
        match self.get() {
            255 => u32::MAX,
            b => u32::from(b) % (below + 1),
        }
    }
}

fn status(code: i32) -> i32 {
    assert!((BK_ERR_CANCELLED..=2).contains(&code) && code != BK_ERR_PANIC, "{code}");
    code
}

/// Takes the bytes that a call gives, in too little room first.
fn grab(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Vec<u8> {
    let (mut small, mut n) = ([0; 3], 0);
    if status(f(small.as_mut_ptr(), 3, &mut n)) < 0 {
        return Vec::new();
    }
    let (mut buf, mut again) = (vec![0; n], 0);
    status(f(buf.as_mut_ptr(), n, &mut again));
    assert_eq!(n, again);
    assert_eq!(buf[..n.min(3)], small[..n.min(3)]);
    buf
}

fn is_text(bytes: Vec<u8>) {
    std::str::from_utf8(&bytes).unwrap();
}

fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data);
    // The last slot of each kind stays null; the others may hold freed handles.
    let mut docs = [null_mut::<BkDataDoc>(); 4];
    let mut selectors = [null_mut::<BkCssSelector>(); 3];
    let mut urls = [null_mut::<BkUrl>(); 4];
    let mut streams = [null_mut::<BkEncodingStream>(); 3];
    unsafe {
        let mut html = std::mem::zeroed::<BkHtmlOptions>();
        let mut css = std::mem::zeroed::<BkCssOptions>();
        bk_html_options_default(&mut html);
        bk_css_options_default(&mut css);
        for _ in 0..40 {
            if b.0.is_empty() {
                break;
            }
            let (op, at) = (b.get() % 26, b.get() as usize);
            let (d, sel, u, st) = (at % 3, at % 2, at % 3, at % 2);
            let (doc, selector, url, stream) = (docs[at % 4], selectors[at % 3], urls[at % 4], streams[at % 3]);
            let t = b.chunk();
            let (p, c, len) = (t.as_ptr(), t.as_ptr() as *const c_char, t.len());
            let mut id = 0;
            // A new object in a slot; what was there is freed, sometimes twice.
            macro_rules! put {
                ($pool:ident[$i:expr], $free:ident, |$out:ident| $new:expr) => {{
                    let mut made = null_mut();
                    let $out = &mut made;
                    if status($new) >= 0 {
                        $free($pool[$i]);
                        assert!($pool[$i].is_null() || $free($pool[$i]) == BK_ERR_HANDLE);
                        $pool[$i] = made;
                    } else {
                        assert!(made.is_null());
                    }
                }};
            }
            match op {
                0 => {
                    html.encoding = b.number(41);
                    html.fallback = b.number(41);
                    html.scripting = b.number(2);
                    html.max_errors = b.number(9) as _;
                    css.encoding = html.encoding;
                    css.max_errors = html.max_errors;
                }
                1 => {
                    let mut report = null_mut();
                    put!(docs[d], bk_data_doc_free, |o| bk_html_parse(p, len, null(), &html, null(), o, &mut report));
                    bk_data_doc_free(report);
                }
                2 => {
                    let context = b.chunk();
                    let ctx = context.as_ptr() as *const c_char;
                    put!(docs[d], bk_data_doc_free, |o| bk_html_parse_fragment(
                        c,
                        len,
                        ctx,
                        context.len(),
                        null(),
                        &html,
                        o
                    ));
                }
                3 => put!(docs[d], bk_data_doc_free, |o| bk_css_parse(p, len, null(), &css, o)),
                4 => put!(docs[d], bk_data_doc_free, |o| bk_css_parse_declarations(c, len, null(), &css, o)),
                5 => put!(docs[d], bk_data_doc_free, |o| bk_css_parse_components(c, len, null(), o)),
                6 => {
                    let (q, base) = (b.number(41), urls[at / 4 % 4]);
                    put!(docs[d], bk_data_doc_free, |o| bk_url_check(c, len, base, q, 5, o));
                }
                7 => {
                    status(bk_html_set_inner(doc, b.number(20), c, len, null(), &html));
                }
                8 => {
                    let node = b.number(20);
                    is_text(grab(|b, c, n| bk_html_inner(doc, node, b, c, n)));
                    is_text(grab(|b, c, n| bk_html_write(doc, node, null(), &html, b, c, n)));
                    status(bk_html_quirks(doc, &mut id));
                }
                9 => {
                    let prefix = BkDataAttr { name: c, name_len: len.min(1), value: c, value_len: len.min(3) };
                    let (rest, count) = (len.saturating_sub(1), b.number(1).min(1) as usize);
                    let s = t.get(1..).unwrap_or(&[]).as_ptr() as *const c_char;
                    let depth = b.number(4) as usize;
                    put!(selectors[sel], bk_css_selector_free, |o| bk_css_selector_new(
                        s, rest, &prefix, count, 0, depth, o
                    ));
                }
                10 => {
                    is_text(grab(|b, c, n| bk_css_selector_text(selector, b, c, n)));
                    let mut n = 0;
                    status(bk_css_selector_specificities(selector, null_mut(), 0, &mut n));
                }
                11 | 12 => {
                    let node = b.number(20);
                    let (mut arr, mut n, mut near) = ([0; 4], 0, 0);
                    let q = |id: &mut u32| match op {
                        11 => bk_data_query(doc, node, c, len, id),
                        _ => bk_css_selector_query(selector, doc, node, id),
                    };
                    let found = status(q(&mut id));
                    let all = match op {
                        11 => bk_data_query_all(doc, node, c, len, arr.as_mut_ptr(), 4, &mut n),
                        _ => bk_css_selector_query_all(selector, doc, node, arr.as_mut_ptr(), 4, &mut n),
                    };
                    assert_eq!(status(all) >= 0, found >= 0);
                    if found >= 0 {
                        assert_eq!((found == 1, arr[0]), (n > 0, id));
                    }
                    if found == 1 {
                        let (matches, closest) = match op {
                            11 => (bk_data_matches(doc, id, c, len), bk_data_closest(doc, id, c, len, &mut near)),
                            _ => {
                                let m = bk_css_selector_matches(selector, doc, id);
                                (m, bk_css_selector_closest(selector, doc, id, &mut near))
                            }
                        };
                        status(matches);
                        assert_eq!((matches, matches == 1), (closest.min(matches), near == id));
                    }
                }
                13 => {
                    is_text(grab(|b, n, l| bk_css_quote_ident(c, len, b, n, l)));
                    is_text(grab(|b, n, l| bk_css_quote_string(c, len, b, n, l)));
                }
                14 => {
                    let (q, base) = (b.number(41), urls[at / 4 % 4]);
                    put!(urls[u], bk_url_free, |o| bk_url_parse(c, len, base, q, o));
                }
                15 => put!(urls[u], bk_url_free, |o| bk_url_clone(urls[at / 4 % 4], o)),
                16 => {
                    status(bk_url_set(url, b.number(11), c, len));
                    is_text(grab(|b, c, n| bk_url_error_code(b, c, n)));
                }
                17 => {
                    let part = b.number(11);
                    is_text(grab(|b, c, n| bk_url_get(url, part, b, c, n)));
                    is_text(grab(|b, c, n| bk_url_display(url, b, c, n)));
                    status(bk_url_info(url, &mut BkUrlInfo::default()));
                    put!(docs[d], bk_data_doc_free, |o| bk_url_segments(url, o));
                }
                18 => {
                    let pair = [BkDataAttr { name: c, name_len: len, value: c, value_len: len / 2 }; 2];
                    let e = b.number(41);
                    is_text(grab(|b, c, n| bk_url_params_write(pair.as_ptr(), 2, e, b, c, n)));
                    put!(docs[d], bk_data_doc_free, |o| bk_url_params_parse(c, len, o));
                }
                19 => {
                    is_text(grab(|b, n, l| bk_url_percent_encode(c, len, b, n, l)));
                    grab(|b, n, l| bk_url_percent_decode(c, len, b, n, l));
                    is_text(grab(|b, n, l| bk_idna_punycode_encode(c, len, b, n, l)));
                    is_text(grab(|b, n, l| bk_idna_punycode_decode(c, len, b, n, l)));
                }
                20 => {
                    let flags = b.number(32);
                    is_text(grab(|b, n, l| bk_idna_to_ascii(c, len, flags, b, n, l)));
                    is_text(grab(|b, n, l| bk_idna_to_unicode(c, len, flags, b, n, l)));
                }
                21 => {
                    let e = b.number(41);
                    is_text(grab(|b, n, l| bk_encoding_decode(e, p, len, b, n, l, null_mut())));
                    is_text(grab(|b, n, l| bk_encoding_decode_strict(e, p, len, b, n, l)));
                    grab(|b, n, l| bk_encoding_encode(e, c, len, b, n, l, null_mut()));
                    grab(|b, n, l| bk_encoding_encode_strict(e, c, len, b, n, l));
                    status(bk_encoding_from_label(c, len, &mut id));
                    status(bk_encoding_from_html(p, len, &mut id));
                }
                22 => {
                    let (e, way) = (b.number(41), b.number(2));
                    put!(streams[st], bk_encoding_stream_free, |o| bk_encoding_stream_new(e, way, o));
                }
                23 => {
                    let (mut buf, mut n) = ([0; 9], 0);
                    status(bk_encoding_stream_feed(stream, p, len));
                    if at > 128 {
                        status(bk_encoding_stream_finish(stream));
                    }
                    if status(bk_encoding_stream_take(stream, buf.as_mut_ptr(), 9, &mut n)) >= 0 {
                        assert!(n <= 9);
                    }
                }
                24 => {
                    // Freed, and still in the pool.
                    bk_data_doc_free(doc);
                    bk_css_selector_free(selector);
                    bk_url_free(url);
                    bk_encoding_stream_free(stream);
                    assert!(url.is_null() || bk_url_info(url, &mut BkUrlInfo::default()) == BK_ERR_HANDLE);
                }
                _ => {
                    let mut r = null_mut();
                    if status(bk_data_reader_new_html(null(), &html, &mut r)) >= 0 {
                        let mut pieces = t.chunks(1 + at % 7);
                        loop {
                            let mut e = std::mem::MaybeUninit::<BkDataEvent>::uninit();
                            match status(bk_data_reader_next(r, e.as_mut_ptr())) {
                                BK_DATA_NEED_MORE => match pieces.next() {
                                    Some(p) => status(bk_data_reader_feed(r, p.as_ptr(), p.len())),
                                    None => status(bk_data_reader_finish(r)),
                                },
                                BK_DATA_EVENT => continue,
                                _ => break,
                            };
                        }
                        let mut report = null_mut();
                        status(bk_data_reader_html_report(r, &mut report));
                        assert_eq!((bk_data_doc_free(report), bk_data_reader_free(r)), (BK_OK, BK_OK));
                    }
                }
            }
        }
        docs.map(|h| bk_data_doc_free(h));
        selectors.map(|h| bk_css_selector_free(h));
        urls.map(|h| bk_url_free(h));
        streams.map(|h| bk_encoding_stream_free(h));
        let live = (bk_data_doc_live_handles(), bk_url_live_handles(), bk_css_selector_live_handles());
        assert_eq!((live, bk_encoding_stream_live_handles()), ((0, 0, 0), 0));
    }
});
