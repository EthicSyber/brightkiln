#![no_main]
//! The C API of what makes web documents, driven by bytes (0.38): each byte picks a call on a small pool of documents, templates,
//! sanitizers, Markdown readers and sites, some of them freed, with texts and numbers from the next bytes. Callbacks do as a byte says, and use
//! the library themselves. Nothing may panic or wait for itself, every status must be one the header knows, freed handles must be refused,
//! nothing may be left alive, and each callback is released once.
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn get(&mut self) -> u8 {
        let (&b, rest) = self.0.split_first().unwrap_or((&0, &[]));
        self.0 = rest;
        b
    }
    fn chunk(&mut self) -> &'a [u8] {
        let n = (self.get() as usize).min(self.0.len());
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
}

fn status(code: i32) -> i32 {
    assert!((BK_ERR_CANCELLED..=2).contains(&code) && code != BK_ERR_PANIC, "{code}");
    code
}

/// Takes the bytes that a call gives, in too little room first.
fn grab(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> Vec<u8> {
    let (mut small, mut n) = ([0; 3], 0);
    if status(f(small.as_mut_ptr(), 3, &mut n)) < 0 {
        return Vec::new();
    }
    let (mut buf, mut again) = (vec![0; n], 0);
    status(f(buf.as_mut_ptr(), n, &mut again));
    assert_eq!(n, again);
    std::str::from_utf8(&buf).unwrap();
    buf
}

/// How many callbacks the library has.
static HELD: AtomicI64 = AtomicI64::new(0);

/// What a callback works with: what it does, and a site that it may change.
struct User(u8, *mut BkSite);

unsafe extern "C" fn release(user: *mut c_void) {
    HELD.fetch_sub(1, Relaxed);
    drop(Box::from_raw(user as *mut User));
}

fn user(how: u8, site: *mut BkSite) -> *mut c_void {
    HELD.fetch_add(1, Relaxed);
    Box::into_raw(Box::new(User(how, site))) as *mut c_void
}

unsafe fn answer(user: *mut c_void, html: &[u8], out: *mut *mut BkDataDoc) -> i32 {
    let u = &*(user as *const User);
    if u.0 & 8 != 0 {
        status(bk_site_allow(u.1, c"/x/".as_ptr(), 3));
        status(bk_site_set_layout(u.1, null()));
    }
    let (html, len) = (html.as_ptr() as *const c_char, html.len());
    match u.0 % 8 {
        0 => 0,
        1 => -5,
        2 => 1, // (and no document)
        3 => {
            *out = 12345 as *mut BkDataDoc; // (no handle)
            1
        }
        4 => {
            bk_data_doc_new(out);
            0
        }
        5 => {
            bk_data_doc_new(out);
            status(bk_html_add_trusted(*out, 0, html, len, null_mut()));
            1
        }
        _ => {
            let mut body = 0;
            status(bk_html_page(html, len, null(), 0, out, null_mut(), &mut body));
            status(bk_html_add_text(*out, body, html, len, null_mut()));
            1
        }
    }
}

unsafe extern "C" fn code(
    user: *mut c_void,
    info: *const c_char,
    info_len: usize,
    code: *const c_char,
    code_len: usize,
    out: *mut *mut BkDataDoc,
) -> i32 {
    std::str::from_utf8(std::slice::from_raw_parts(info as *const u8, info_len)).unwrap();
    answer(user, std::slice::from_raw_parts(code as *const u8, code_len), out)
}

unsafe extern "C" fn layout(user: *mut c_void, view: *const BkDataDoc, out: *mut *mut BkDataDoc) -> i32 {
    let mut root = 0;
    assert_eq!(bk_data_root(view, &mut root), BK_OK);
    answer(user, b"<p id=a>x</p><a href=site:>y</a>", out)
}

unsafe extern "C" fn elsewhere(
    user: *mut c_void,
    file: *const c_char,
    file_len: usize,
    _: *const c_char,
    _: usize,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> i32 {
    let how = (*(user as *const User)).0;
    *len = usize::from(how) * 40;
    if *len <= cap {
        let from = std::slice::from_raw_parts(file as *const u8, file_len);
        (0..*len).for_each(|i| *buf.add(i) = from.get(i).map_or(b'x', |b| *b) as c_char);
    }
    i32::from(how % 4) - 1
}

fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data);
    // The last slot of each kind stays null; the others may hold freed handles.
    let mut docs = [null_mut::<BkDataDoc>(); 4];
    let mut sets = [null_mut::<BkTemplates>(); 3];
    let mut cleaners = [null_mut::<BkSanitizer>(); 3];
    let mut readers = [null_mut::<BkMarkdown>(); 3];
    let mut sites = [null_mut::<BkSite>(); 3];
    unsafe {
        for _ in 0..40 {
            if b.0.is_empty() {
                break;
            }
            let (op, at) = (b.get() % 24, b.get() as usize);
            let (doc, set) = (docs[at % 4], sets[at % 3]);
            let (cleaner, reader, site) = (cleaners[at % 3], readers[at % 3], sites[at % 3]);
            let (t, s, node) = (b.chunk(), b.chunk(), u32::from(b.get() % 20));
            let (c, len, c2, len2) = (t.as_ptr() as *const c_char, t.len(), s.as_ptr() as *const c_char, s.len());
            let pair = [BkDataAttr { name: c, name_len: len, value: c2, value_len: len2 }];
            let mut id = 0;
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
                0 => put!(docs[at % 3], bk_data_doc_free, |o| bk_html_page(c, len, c2, len2, o, null_mut(), &mut id)),
                1 => put!(docs[at % 3], bk_data_doc_free, |o| bk_data_doc_new(o)),
                2 => {
                    status(bk_html_add(doc, node, c, len, null(), 0, c2, len2, &mut id));
                    status(bk_html_add(doc, node, c"a".as_ptr(), 1, pair.as_ptr(), 1, c2, len2, null_mut()));
                }
                3 => {
                    status(bk_html_add_text(doc, node, c, len, &mut id));
                    status(bk_html_add_comment(doc, node, c2, len2, &mut id));
                }
                4 => {
                    status(bk_html_add_trusted(doc, node, c, len, &mut id));
                    status(bk_html_add_document(doc, node, docs[at / 4 % 4], &mut id));
                }
                5 => {
                    status(bk_html_add_class(doc, node, c, len));
                    status(bk_html_has_class(doc, node, c2, len2));
                    status(bk_html_remove_class(doc, node, c2, len2));
                }
                6 => {
                    if status(bk_html_set_style(doc, node, c, len, c2, len2)) == BK_OK {
                        grab(|b, n, l| bk_html_style(doc, node, c, len, b, n, l, &mut id).min(0));
                        let (none, mut n) = (null_mut(), 0);
                        assert_eq!(bk_html_style(doc, node, c, len, none, 0, &mut n, &mut id), 1);
                        assert_eq!(bk_html_remove_style(doc, node, c, len), 1);
                    }
                }
                7 => {
                    grab(|b, n, l| bk_html_check(doc, node, b, n, l));
                }
                8 => {
                    let rule = grab(|b, n, l| bk_css_rule(c, len, pair.as_ptr(), 1, null(), 0, b, n, l));
                    grab(|b, n, l| bk_css_rule(c"a".as_ptr(), 1, pair.as_ptr(), 1, c, len, b, n, l));
                    let r = rule.as_ptr() as *const c_char;
                    grab(|b, n, l| bk_css_at_rule(c, len, c2, len2, null(), 0, r, rule.len(), b, n, l));
                    grab(|b, n, l| bk_css_style_text(r, rule.len(), b, n, l));
                }
                9 => put!(sets[at % 2], bk_templates_free, |o| bk_templates_new(o)),
                10 => {
                    let place = if at > 128 { c"tbody".as_ptr() } else { null() };
                    let name = [c"a", c"b", c"page"][at % 3].to_bytes();
                    let name_c = name.as_ptr() as *const c_char;
                    status(bk_templates_add(set, name_c, name.len(), c, len, place, if at > 128 { 5 } else { 0 }));
                    status(bk_templates_set_options(set, c2, len2, u32::from(b.get() % 3), null()));
                }
                11 => {
                    grab(|b, n, l| bk_templates_names(set, b, n, l));
                    status(bk_templates_check(set));
                    let mut data = null_mut();
                    let json = br#"{"a": "<x>", "b": [1, {"a": "javascript:x"}], "c": true}"#;
                    bk_data_parse(BK_DATA_JSON, json.as_ptr(), json.len(), null(), &mut data);
                    put!(docs[at % 3], bk_data_doc_free, |o| bk_templates_render(set, c"a".as_ptr(), 1, data, o));
                    bk_data_doc_free(data);
                }
                12 => put!(cleaners[at % 2], bk_sanitizer_free, |o| bk_sanitizer_new(node % 3, o)),
                13 => {
                    status(bk_sanitizer_allow_element(cleaner, c, len, c2, len2));
                    status(bk_sanitizer_remove_element(cleaner, c2, len2, node % 3));
                    status(bk_sanitizer_allows(cleaner, c, len));
                }
                14 => {
                    status(bk_sanitizer_allow_attributes(cleaner, c, len));
                    status(bk_sanitizer_remove_attributes(cleaner, c2, len2));
                    status(bk_sanitizer_allow_styles(cleaner, c2, len2));
                    status(bk_sanitizer_allow_scheme(cleaner, c, len));
                    status(bk_sanitizer_remove_scheme(cleaner, c2, len2));
                    status(bk_sanitizer_link_rel(cleaner, c, len));
                    status(bk_sanitizer_set_flags(cleaner, node));
                    status(bk_sanitizer_set_limits(cleaner, null()));
                }
                15 => {
                    let clean = grab(|b, n, l| bk_sanitizer_clean(cleaner, c, len, null(), 0, b, n, l, null_mut()));
                    assert!(!String::from_utf8(clean).unwrap().to_ascii_lowercase().contains("<script"));
                    put!(docs[at % 3], bk_data_doc_free, |o| bk_sanitizer_clean(
                        cleaner,
                        c,
                        len,
                        c2,
                        len2,
                        null_mut(),
                        0,
                        &mut 0,
                        o
                    ));
                    status(bk_sanitizer_clean_node(cleaner, doc, node));
                }
                16 => put!(readers[at % 2], bk_markdown_free, |o| bk_markdown_new(node * 2, o)),
                17 => {
                    grab(|b, n, l| bk_markdown_to_html(reader, c, len, b, n, l));
                    put!(docs[at % 3], bk_data_doc_free, |o| bk_markdown_to_document(reader, c, len, o));
                }
                18 => {
                    let own = BkMarkdownCode { user: user(node as u8, site), make: Some(code), release: Some(release) };
                    if status(bk_markdown_set_code_blocks(reader, &own)) < 0 {
                        release(own.user);
                    }
                    status(bk_markdown_set_sanitizer(reader, cleaner));
                    status(bk_markdown_set_limits(reader, null()));
                }
                19 => put!(sites[at % 2], bk_site_free, |o| match node % 4 {
                    0 => bk_site_new(c, len, c2, len2, o),
                    _ => bk_site_new(c"https://a.example/b/".as_ptr(), 20, c2, len2, o),
                }),
                20 => {
                    let mut page = std::mem::zeroed::<BkSitePage>();
                    bk_site_page_default(&mut page);
                    (page.source, page.source_len) = (c2, len2);
                    (page.under_none, page.in_menu, page.starts_part) = (node % 2, node % 4, node / 4 % 2);
                    page.data = docs[at / 4 % 4];
                    status(bk_site_add_page(site, c, len, c"T".as_ptr(), 1, doc, &page));
                    status(bk_site_add_page(site, null(), 0, null(), 0, doc, null()));
                    status(bk_site_add_file(site, c2, len2, t.as_ptr(), len));
                }
                21 => {
                    status(bk_site_set_lang(site, c, len));
                    status(bk_site_allow(site, c, len));
                    status(bk_site_set_search_index(site, c, len));
                    status(bk_site_set_sitemap(site, null(), 0));
                    status(bk_site_stylesheet(site, c2, len2));
                    status(bk_site_add_head(site, doc));
                    let made =
                        BkSiteLayout { user: user(node as u8, site), make: Some(layout), release: Some(release) };
                    if status(bk_site_set_layout(site, &made)) < 0 {
                        release(made.user);
                    }
                    let find =
                        BkSiteElsewhere { user: user(at as u8, site), find: Some(elsewhere), release: Some(release) };
                    if status(bk_site_set_elsewhere(site, &find)) < 0 {
                        release(find.user);
                    }
                    if at > 200 {
                        status(bk_site_set_templates(site, set, c"page".as_ptr(), 4));
                    }
                }
                22 => {
                    // (its layout can have put itself out of use, so that a second call gives another page)
                    let (mut page, mut n) = ([0; 9999], 0);
                    if status(bk_site_page_html(site, null(), 0, page.as_mut_ptr(), 9999, &mut n)) == BK_OK {
                        std::str::from_utf8(page.get(..n).unwrap_or(&[])).unwrap();
                    }
                    put!(docs[at % 3], bk_data_doc_free, |o| bk_site_check(site, o));
                }
                _ => {
                    // Freed, and still in the pool.
                    bk_data_doc_free(doc);
                    bk_templates_free(set);
                    bk_sanitizer_free(cleaner);
                    bk_markdown_free(reader);
                    bk_site_free(site);
                    assert!(site.is_null() || bk_site_check(site, null_mut()) == BK_ERR_HANDLE);
                }
            }
        }
        docs.into_iter().for_each(|h| assert!(status(bk_data_doc_free(h)) <= 0));
        sets.into_iter().for_each(|h| assert!(status(bk_templates_free(h)) <= 0));
        cleaners.into_iter().for_each(|h| assert!(status(bk_sanitizer_free(h)) <= 0));
        readers.into_iter().for_each(|h| assert!(status(bk_markdown_free(h)) <= 0));
        sites.into_iter().for_each(|h| assert!(status(bk_site_free(h)) <= 0));
        assert_eq!((bk_data_doc_live_handles(), bk_templates_live_handles(), bk_sanitizer_live_handles()), (0, 0, 0));
        assert_eq!((bk_markdown_live_handles(), bk_site_live_handles(), HELD.load(Relaxed)), (0, 0, 0));
    }
});
