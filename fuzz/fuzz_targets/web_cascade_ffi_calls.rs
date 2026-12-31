#![no_main]
//! The C API of the cascade, driven by bytes (0.38): each byte picks a call on a small pool of pages, cascades and styles, some of them
//! freed, with texts and numbers from the next bytes. The callback for sheets does as a byte says, and may change a cascade itself. Nothing may
//! panic or wait for itself, every status must be one the header knows, and nothing may be left alive.
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::{c_char, c_void};
use std::ptr::{null, null_mut};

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
    fn number(&mut self) -> f64 {
        match self.get() {
            b @ 0..=249 => f64::from(b) * 8.0,
            250 => f64::NAN,
            251 => -1.0,
            252 => f64::INFINITY,
            253 => 1e9,
            254 => 0.1,
            _ => 1e300,
        }
    }
}

fn status(code: i32) -> i32 {
    assert!((BK_ERR_CANCELLED..=1).contains(&code) && code != BK_ERR_PANIC, "{code}");
    code
}

fn grab(f: impl Fn(*mut u8, usize, *mut usize) -> i32) {
    let (mut small, mut n) = ([0; 3], 0);
    if status(f(small.as_mut_ptr(), 3, &mut n)) >= 0 {
        let (mut buf, mut again) = (vec![0; n], 0);
        status(f(buf.as_mut_ptr(), n, &mut again));
        assert_eq!(n, again);
        std::str::from_utf8(&buf).unwrap();
    }
}

struct User<'a>(u8, &'a [u8], *mut BkCssCascade, u32);

unsafe extern "C" fn read(
    user: *mut c_void,
    address: *const c_char,
    len: usize,
    out_css: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    let u = &mut *(user as *mut User);
    std::str::from_utf8(std::slice::from_raw_parts(address.cast(), len)).unwrap();
    u.3 += 1;
    if u.0 & 8 != 0 {
        status(bk_css_cascade_add(u.2, b"p{}".as_ptr(), 3, 2, null(), 0, null(), 0, null()));
    }
    match u.0 % 8 {
        0 => 0,
        1 => -5,
        2 => 1, // (and no sheet)
        _ if u.3 > 4 => 0,
        _ => {
            (*out_css, *out_len) = (u.1.as_ptr(), u.1.len());
            1
        }
    }
}

const PROPS: [&str; 12] = [
    "color",
    "width",
    "margin",
    "--a",
    "line-height",
    "border",
    "font",
    "opacity",
    "top",
    "background-color",
    "display",
    "background",
];

fuzz_target!(|data: &[u8]| unsafe {
    let mut b = Bytes(data);
    let mut docs: Vec<*mut BkDataDoc> = vec![null_mut()];
    let mut cascades: Vec<*mut BkCssCascade> = vec![null_mut()];
    let mut styles: Vec<*mut BkCssStyles> = vec![null_mut()];
    for _ in 0..24 {
        if b.0.is_empty() {
            break;
        }
        let (what, which) = (b.get(), b.get() as usize);
        let doc = docs[which % docs.len()];
        let c = cascades[(which / 4) % cascades.len()];
        let st = styles[(which / 4) % styles.len()];
        let node = (which % 32) as u32;
        let own = b.chunk();
        let name = PROPS.get(own.len()).map_or(own, |n| n.as_bytes());
        let (name, len) = (name.as_ptr() as *const c_char, name.len());
        let mut number = 0.0;
        match what % 20 {
            0 => {
                let mut out = null_mut();
                if status(bk_html_parse(own.as_ptr(), own.len(), null(), null(), null(), &mut out, null_mut())) == 0 {
                    docs.push(out);
                }
            }
            1 | 2 => {
                let mut m = std::mem::MaybeUninit::uninit();
                bk_css_media_default(m.as_mut_ptr());
                let mut m = m.assume_init();
                (m.width, m.height, m.scale, m.print) = (b.number(), b.number(), b.number(), (which % 3) as u32);
                let (k, v) = (b.chunk(), b.chunk());
                let (name, name_len, value, value_len) = (k.as_ptr().cast(), k.len(), v.as_ptr().cast(), v.len());
                let f = BkDataAttr { name, name_len, value, value_len };
                (m.features, m.feature_count) = (&f, which / 128);
                if what % 20 == 1 {
                    let mut out = null_mut();
                    if status(bk_css_cascade_new(
                        if which % 5 == 0 { null() } else { &m },
                        (which % 2) as u32,
                        &mut out,
                    )) == 0
                    {
                        cascades.push(out);
                    }
                } else {
                    status(bk_css_media_matches(&m, own.as_ptr().cast(), own.len()));
                }
            }
            3..=6 => {
                let (how, sheet) = (b.get(), b.chunk());
                let mut user = User(how, sheet, cascades[(how as usize / 16) % cascades.len()], 0);
                let files = BkCssFiles { user: (&mut user as *mut User).cast(), read: (how != 255).then_some(read) };
                let files = if how & 64 != 0 { null() } else { &files as *const _ };
                let (a, an) = (b.0.as_ptr().cast(), b.0.len().min(which % 8));
                if what % 20 == 3 {
                    status(bk_css_cascade_add_page(c, doc, a, an, files));
                } else {
                    let origin = (which % 4) as u32;
                    status(bk_css_cascade_add(c, own.as_ptr(), own.len(), origin, a, an / 4, a, an, files));
                }
            }
            7 | 8 => {
                let mut out = null_mut();
                if status(bk_css_cascade_styles(c, doc, &mut out)) == 0 {
                    styles.push(out);
                }
            }
            9 | 10 => grab(|p, cap, n| bk_css_styles_get(st, node, name, len, p, cap, n)),
            11 => {
                let whole = b.number();
                status(bk_css_styles_px(
                    st,
                    node,
                    name,
                    len,
                    if which & 1 != 0 { null() } else { &whole },
                    &mut number,
                ));
                assert!(number.is_finite());
            }
            12 => {
                status(bk_css_styles_number(st, node, name, len, &mut number));
                let mut rgba = [0.0; 4];
                status(bk_css_styles_color(st, node, name, len, rgba.as_mut_ptr()));
                assert!(number.is_finite() && rgba.iter().all(|v| (0.0..=1.0).contains(v)));
            }
            13 => grab(|p, cap, n| bk_css_styles_text_style(st, node, p, cap, n)),
            14 | 15 => {
                let mut out = null_mut();
                let code = if what % 20 == 14 {
                    bk_css_styles_values(st, node, &mut out)
                } else {
                    bk_css_styles_declarations(st, node, name, len, &mut out)
                };
                if status(code) == 0 {
                    assert_eq!(bk_data_doc_free(out), 0);
                }
            }
            16 => {
                let (mut rich, mut links) = (null_mut(), null_mut());
                let l = if which & 128 != 0 { null_mut() } else { &mut links as *mut _ };
                if status(bk_css_styles_rich_text(st, doc, node, &mut rich, l)) == 0 {
                    assert_eq!(bk_rich_text_free(rich), 0);
                    bk_data_doc_free(links);
                }
            }
            17 => {
                status(bk_css_styles_free(st));
            }
            18 => {
                status(bk_css_cascade_free(c));
            }
            _ => {
                let mut n = 0;
                status(bk_css_styles_count(st, &mut n));
                status(bk_data_remove(doc, node));
            }
        }
    }
    docs.iter().for_each(|h| drop(bk_data_doc_free(*h)));
    cascades.iter().for_each(|h| drop(bk_css_cascade_free(*h)));
    styles.iter().for_each(|h| drop(bk_css_styles_free(*h)));
    assert_eq!((bk_data_doc_live_handles(), bk_css_cascade_live_handles(), bk_css_styles_live_handles()), (0, 0, 0));
    assert_eq!(bk_rich_text_live_handles(), 0);
});
