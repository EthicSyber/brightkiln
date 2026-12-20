#![no_main]
//! The text engine's C API driven by bytes (0.35): each byte picks a call (rich text made, edited, cloned and
//! freed; layouts made with options text, laid out again, hit tested and drawn; glyph bitmaps with altered glyphs;
//! CSS normalized; Unicode calls; fonts added under fuzzed family names) on a small pool of handles, with arguments
//! from the next bytes. Nothing may panic; rich text must stay what the same edits give in Rust, CSS and Unicode
//! answers must be Rust's, layouts must cover their text, and calls on freed handles must say so. 0.36 2b1: spans
//! pushed with tags (kept as Rust keeps them), and hit testing by `bk_layout_span_at`, which must find one of the
//! rich text's tagged spans holding the byte it hit. 0.36 2b2a1: a UI's rich text area driven by its C calls (rich
//! text from the pool, styles and cleared properties as fuzzed CSS and names on fuzzed ranges, links, undo), a Rust
//! `Ui` taking the same calls beside it: the same answers, the same style of a range as CSS, and the same rich text
//! read back.
use brightkiln::text::{RichText, Style};
use brightkiln::unicode;
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::ptr::null_mut;

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn get(&mut self) -> u8 {
        match self.0.split_first() {
            Some((&b, rest)) => {
                self.0 = rest;
                b
            }
            None => 0,
        }
    }
    /// A length byte, then that many bytes.
    fn chunk(&mut self) -> &[u8] {
        let n = (self.get() as usize).min(self.0.len());
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn done(&self) -> bool {
        self.0.is_empty()
    }
}

const CSS: &[&str] = &[
    "",
    "font-size: 18px",
    "font-weight: bold; font-style: italic",
    "color: #c02020; text-decoration: underline wavy",
    "font-family: Fuzzed, serif; letter-spacing: 2px; line-height: 1.5",
    "font-size: 0.5em; text-decoration-line: line-through; text-decoration-thickness: 3px",
    "font-size: big",
];

const OPTIONS: &[&str] = &[
    "",
    r#"{"width": 40}"#,
    r#"{"width": 0, "align": "justify"}"#,
    r#"{"align": "center", "tab_size": 0}"#,
    r#"{"align": "right", "width": 1e9}"#,
    r#"{"width": -1}"#,
    r#"{"tab": 3}"#,
];

const TEXTS: &[&str] = &[
    "Hello, world",
    "AV To\tkern\nlines",
    "e\u{301} 👍🏽 🇫🇷 日本語 עברית",
    "long words wrapping across a narrow box over and over",
    "",
];

fn bytes_or<'a>(b: &mut Bytes<'a>, list: &[&'static str]) -> Vec<u8> {
    let k = b.get();
    if (k as usize) < list.len() * 4 {
        list[k as usize % list.len()].as_bytes().to_vec()
    } else {
        b.chunk().to_vec()
    }
}

fn ptr(v: &[u8]) -> (*const c_char, usize) {
    (v.as_ptr() as *const c_char, v.len())
}

/// The rich text a C handle holds as Rust's: text, root and spans (range, CSS, tag) read through the C calls.
unsafe fn read_rich(h: *mut BkRichText) -> (String, String, Vec<(usize, usize, String, u64)>) {
    let text = |f: &dyn Fn(*mut u8, usize, *mut usize) -> i32| {
        let mut n = 0;
        assert_eq!(f(null_mut(), 0, &mut n), BK_OK);
        let mut v = vec![0u8; n];
        assert_eq!(f(v.as_mut_ptr(), n, &mut n), BK_OK);
        String::from_utf8(v).expect("UTF-8")
    };
    let t = text(&|b, c, n| bk_rich_text_text(h, b, c, n));
    let root = text(&|b, c, n| bk_rich_text_root(h, b, c, n));
    let mut count = 0;
    assert_eq!(bk_rich_text_span_count(h, &mut count), BK_OK);
    let mut spans = Vec::new();
    for i in 0..count {
        let (mut a, mut e, mut tag) = (0, 0, 0);
        let (pa, pe): (*mut usize, *mut usize) = (&mut a, &mut e);
        let css = text(&|b, c, n| bk_rich_text_span(h, i, pa, pe, b, c, n));
        assert_eq!(bk_rich_text_span_tag(h, i, &mut tag), BK_OK);
        spans.push((a, e, css, tag));
    }
    (t, root, spans)
}

/// Checks a layout's lines: they cover the text in order, the last ends it.
unsafe fn check_layout(l: *mut BkLayout, text_len: usize) {
    let mut n = 0;
    assert_eq!(bk_layout_lines(l, null_mut(), 0, &mut n), BK_OK);
    assert!(n >= 1);
    let mut v = vec![BkTextLine::default(); n];
    assert_eq!(bk_layout_lines(l, v.as_mut_ptr(), n, &mut n), BK_OK);
    assert_eq!(v[0].start, 0);
    assert_eq!(v[n - 1].end, text_len);
    assert!(v.windows(2).all(|w| w[0].end == w[1].start));
}

fuzz_target!(|data: &[u8]| {
    let mut b = Bytes(data);
    let mut set = null_mut();
    unsafe { assert_eq!(bk_font_set_new(&mut set), BK_OK) };
    let mut rich: Vec<(*mut BkRichText, RichText)> = Vec::new();
    let mut layouts: Vec<(*mut BkLayout, String, Vec<brightkiln::text::TaggedSpan>)> = Vec::new();
    let mut freed: Vec<*mut BkRichText> = Vec::new();
    // A rich text area through C, and the same through Rust.
    let mut cui = null_mut();
    let mut area = 0u32;
    unsafe {
        assert_eq!(bk_ui_new(200, 100, &mut cui), BK_OK);
        assert_eq!(bk_ui_add_text_area(cui, BK_UI_ROOT, "one two\nthree".as_ptr() as *const c_char, 13, &mut area), BK_OK);
    }
    let mut rui = brightkiln::ui::Ui::new(200, 100);
    let rarea = rui.add_text_area(rui.root(), "one two\nthree").unwrap();
    let mut steps = 0;
    while !b.done() && steps < 64 {
        steps += 1;
        unsafe {
            match b.get() % 12 {
                0 => {
                    let t = if b.get() & 1 == 0 {
                        TEXTS[b.get() as usize % TEXTS.len()].as_bytes().to_vec()
                    } else {
                        b.chunk().to_vec()
                    };
                    let css = bytes_or(&mut b, CSS);
                    let (tp, tl) = ptr(&t);
                    let (cp, cl) = ptr(&css);
                    let mut h = null_mut();
                    let r = bk_rich_text_new(tp, tl, cp, cl, &mut h);
                    let rust = std::str::from_utf8(&t).ok().zip(std::str::from_utf8(&css).ok().map(Style::from_css));
                    match rust {
                        Some((t, Ok(s))) if rich.len() < 8 => {
                            assert_eq!(r, BK_OK);
                            rich.push((h, RichText::new(t, s)));
                        }
                        Some((_, Ok(_))) => assert_eq!(bk_rich_text_free(h), BK_OK),
                        _ => assert_eq!(r, BK_ERR_INVALID),
                    }
                }
                1 | 2 if !rich.is_empty() => {
                    let k = b.get() as usize % rich.len();
                    let (h, r) = &mut rich[k];
                    let n = r.text().len();
                    let (x, y) = (b.get() as usize * (n + 2) / 255, b.get() as usize * (n + 2) / 255);
                    let (lo, hi) = (x.min(y), x.max(y));
                    let ok_range = hi <= n && r.text().is_char_boundary(lo) && r.text().is_char_boundary(hi);
                    let push = b.get() & 1 == 0;
                    let tag = [0, 1, 2, u64::MAX][b.get() as usize % 4];
                    let arg = bytes_or(&mut b, CSS);
                    let (ap, al) = ptr(&arg);
                    let code = if push {
                        let c = bk_rich_text_push_span_tagged(*h, lo, hi, ap, al, tag);
                        let want = match std::str::from_utf8(&arg).ok().map(Style::from_css) {
                            Some(Ok(s)) if ok_range => r.push_tagged_span(lo..hi, s, tag).is_ok(),
                            _ => false,
                        };
                        assert_eq!(c == BK_OK, want);
                        c
                    } else {
                        let c = bk_rich_text_replace_range(*h, lo, hi, ap, al);
                        let want = match std::str::from_utf8(&arg) {
                            Ok(t) if ok_range => r.replace_range(lo..hi, t).is_ok(),
                            _ => false,
                        };
                        assert_eq!(c == BK_OK, want);
                        c
                    };
                    let _ = code;
                    let mut len = 0;
                    assert_eq!(bk_rich_text_text(*h, null_mut(), 0, &mut len), BK_OK);
                    assert_eq!(len, r.text().len());
                    assert_eq!(bk_rich_text_span_count(*h, &mut len), BK_OK);
                    assert_eq!(len, r.spans().len());
                    for (i, sp) in r.spans().iter().enumerate() {
                        let mut t = 7;
                        assert_eq!(bk_rich_text_span_tag(*h, i, &mut t), BK_OK);
                        assert_eq!(t, sp.tag);
                    }
                }
                3 if !rich.is_empty() => {
                    let k = b.get() as usize % rich.len();
                    let opts = bytes_or(&mut b, OPTIONS);
                    let (op, ol) = ptr(&opts);
                    let mut l = null_mut();
                    if bk_font_set_layout(set, rich[k].0, op, ol, &mut l) == BK_OK {
                        check_layout(l, rich[k].1.text().len());
                        if layouts.len() < 6 {
                            layouts.push((l, rich[k].1.text().to_string(), rich[k].1.tagged_spans()));
                        } else {
                            bk_layout_free(l);
                        }
                    } else {
                        assert!(l.is_null());
                    }
                }
                4 if !layouts.is_empty() => {
                    let k = b.get() as usize % layouts.len();
                    let (l, t, _) = &layouts[k];
                    if b.get() & 1 == 0 {
                        let opts = bytes_or(&mut b, OPTIONS);
                        let (op, ol) = ptr(&opts);
                        let _ = bk_layout_relayout(*l, op, ol);
                    } else {
                        let w = f32::from_bits(u32::from_le_bytes([b.get(), b.get(), b.get(), b.get()]));
                        let r = bk_layout_set_width(*l, w);
                        assert_eq!(r == BK_OK, !w.is_nan() && w <= 1e9);
                    }
                    check_layout(*l, t.len());
                }
                5 if !layouts.is_empty() => {
                    // hit testing and selections
                    let k = b.get() as usize % layouts.len();
                    let (l, t, tags) = &layouts[k];
                    let x = (b.get() as f32 - 20.0) * 1.7;
                    let y = (b.get() as f32 - 20.0) * 0.9;
                    let (mut tag, mut s0, mut s1) = (0, 0, 0);
                    match bk_layout_span_at(*l, x, y, &mut tag, &mut s0, &mut s1) {
                        1 => assert!(tags.iter().any(|s| s.tag == tag && s.range == (s0..s1)), "{tag} {s0}..{s1}"),
                        code => assert_eq!(code, 0),
                    }
                    let (mut at, mut aff) = (0, 0);
                    assert_eq!(bk_layout_offset_at(*l, x, y, &mut at, &mut aff), BK_OK);
                    assert!(at <= t.len() && t.is_char_boundary(at) && aff <= 1);
                    let mut r = BkTextRect::default();
                    let c = b.get() as usize * (t.len() + 1) / 256;
                    let code = bk_layout_caret(*l, c, u32::from(b.get() & 1), &mut r);
                    assert_eq!(code == BK_OK, t.is_char_boundary(c));
                    let mut n = 0;
                    let e = b.get() as usize * (t.len() + 1) / 256;
                    let code = bk_layout_selection_rects(*l, c.min(e), c.max(e), null_mut(), 0, &mut n);
                    assert_eq!(code == BK_OK, t.is_char_boundary(c) && t.is_char_boundary(e));
                }
                6 if !layouts.is_empty() => {
                    // glyph bitmaps of glyphs, some altered, and drawing
                    let k = b.get() as usize % layouts.len();
                    let l = layouts[k].0;
                    let mut n = 0;
                    assert_eq!(bk_layout_glyphs(l, null_mut(), 0, &mut n), BK_OK);
                    let mut g = vec![BkTextGlyph::default(); n.max(1)];
                    assert_eq!(bk_layout_glyphs(l, g.as_mut_ptr(), n, &mut n), BK_OK);
                    let mut x = g[b.get() as usize % g.len()];
                    match b.get() % 6 {
                        0 => x.face = u32::from(b.get()),
                        1 => x.glyph = u32::from(b.get()) * 300,
                        2 => x.size = f32::from(b.get()) * 2.5,
                        3 => x.oblique = f32::from(b.get()) - 128.0,
                        4 => x.quarter = u32::from(b.get() % 6),
                        _ => {}
                    }
                    let mut info = BkTextGlyphBitmap::default();
                    let mut buf = [0u8; 64];
                    let _ = bk_layout_glyph_bitmap(l, &x, buf.as_mut_ptr(), buf.len(), &mut info);
                    let mut s = null_mut();
                    assert_eq!(bk_surface_new(48, 32, &mut s), BK_OK);
                    assert_eq!(bk_layout_draw(l, s, i32::from(b.get()) - 64, i32::from(b.get()) - 64), BK_OK);
                    assert_eq!(bk_surface_free(s), BK_OK);
                }
                7 => {
                    let css = bytes_or(&mut b, CSS);
                    let (cp, cl) = ptr(&css);
                    let mut n = 0;
                    let code = bk_text_css_normalize(cp, cl, null_mut(), 0, &mut n);
                    match std::str::from_utf8(&css).ok().map(Style::from_css) {
                        Some(Ok(s)) => assert_eq!((code, n), (BK_OK, s.to_css().len())),
                        _ => assert_eq!(code, BK_ERR_INVALID),
                    }
                }
                8 => {
                    // Unicode text
                    let t = b.chunk().to_vec();
                    let (tp, tl) = ptr(&t);
                    let mut n = 0;
                    let g = bk_unicode_graphemes(tp, tl, null_mut(), 0, &mut n);
                    let w = bk_unicode_words(tp, tl, null_mut(), 0, &mut n);
                    let lb = bk_unicode_line_breaks(tp, tl, null_mut(), 0, &mut n);
                    let at = b.get() as usize % (t.len() + 2);
                    let mut o = 0;
                    let nx = bk_unicode_next_word(tp, tl, at, &mut o);
                    let mut form = vec![0u8; at.min(4096)];
                    let mut fl = 0;
                    let nf = bk_unicode_nfc(tp, tl, form.as_mut_ptr(), form.len(), &mut fl);
                    if let Ok(s) = std::str::from_utf8(&t) {
                        let want = unicode::nfc(s);
                        assert_eq!((nf, fl), (BK_OK, want.len()));
                        let n = fl.min(form.len());
                        assert_eq!(form[..n], want.as_bytes()[..n]);
                    } else {
                        assert_eq!(nf, BK_ERR_INVALID);
                    }
                    match std::str::from_utf8(&t) {
                        Ok(s) => {
                            assert_eq!((g, w, lb), (BK_OK, BK_OK, BK_OK));
                            assert_eq!(n, unicode::line_breaks(s).count());
                            if at <= s.len() && s.is_char_boundary(at) {
                                assert_eq!((nx, o), (BK_OK, unicode::next_word_boundary(s, at)));
                            } else {
                                assert_eq!(nx, BK_ERR_INVALID);
                            }
                        }
                        Err(_) => {
                            assert_eq!((g, w, lb, nx), (BK_ERR_INVALID, BK_ERR_INVALID, BK_ERR_INVALID, BK_ERR_INVALID))
                        }
                    }
                    let cp = u32::from_le_bytes([b.get(), b.get(), b.get() & 0x1f, 0]);
                    let mut cw = 0;
                    let r = bk_unicode_char_width(cp, 0, &mut cw);
                    assert_eq!(r == BK_OK, char::from_u32(cp).is_some());
                }
                9 => {
                    // a font under a fuzzed family name (bk_sans's bytes), or a clone of the set
                    if b.get() & 1 == 0 {
                        let fam = b.chunk().to_vec();
                        let (fp, fl) = ptr(&fam);
                        let font = text::Font::builtin_bytes();
                        let r = bk_font_set_add_bytes(set, font.as_ptr(), font.len(), fp, fl, null_mut(), null_mut());
                        assert_eq!(r == BK_OK, std::str::from_utf8(&fam).is_ok());
                    } else {
                        let mut c = null_mut();
                        assert_eq!(bk_font_set_clone(set, &mut c), BK_OK);
                        bk_font_set_free(set);
                        set = c;
                    }
                }
                10 if !rich.is_empty() || !layouts.is_empty() => {
                    if b.get() & 1 == 0 && !rich.is_empty() {
                        let k = b.get() as usize % rich.len();
                        let (h, _) = rich.swap_remove(k);
                        bk_rich_text_free(h);
                        freed.push(h);
                    } else if !layouts.is_empty() {
                        let k = b.get() as usize % layouts.len();
                        bk_layout_free(layouts.swap_remove(k).0);
                    }
                }
                11 => {
                    let n = rui.text_len(rarea).unwrap();
                    let (x, y) = (b.get() as usize * (n + 2) / 255, b.get() as usize * (n + 2) / 255);
                    let (lo, hi) = (x.min(y), x.max(y));
                    match b.get() % 6 {
                        0 if !rich.is_empty() => {
                            let k = b.get() as usize % rich.len();
                            let (h, r) = &rich[k];
                            assert_eq!(bk_ui_set_rich_text(cui, area, *h), BK_OK);
                            rui.set_rich_text(rarea, r).unwrap();
                        }
                        1 => {
                            let css = bytes_or(&mut b, CSS);
                            let (cp, cl) = ptr(&css);
                            let c = bk_ui_apply_text_style(cui, area, lo, hi, cp, cl);
                            let r = std::str::from_utf8(&css)
                                .ok()
                                .and_then(|t| Style::from_css(t).ok())
                                .map(|st| rui.apply_text_style(rarea, lo, hi, &st));
                            assert_eq!(c == BK_OK, matches!(r, Some(Ok(()))), "{:?} {lo}..{hi}", String::from_utf8_lossy(&css));
                        }
                        2 => {
                            let names = bytes_or(&mut b, &["", "font", "color, font-weight", "text-decoration", "colour"]);
                            let (np, nl) = ptr(&names);
                            let c = bk_ui_clear_text_style(cui, area, lo, hi, np, nl);
                            let r = std::str::from_utf8(&names).ok().map(|t| {
                                let v: Vec<&str> = t.split(',').map(str::trim).filter(|x| !x.is_empty()).collect();
                                rui.clear_text_style(rarea, lo, hi, &v)
                            });
                            assert_eq!(c == BK_OK, matches!(r, Some(Ok(()))));
                        }
                        3 => {
                            let tag = u64::from(b.get() % 3);
                            let c = bk_ui_set_text_link(cui, area, lo, hi, tag);
                            assert_eq!(c == BK_OK, rui.set_text_link(rarea, lo, hi, tag).is_ok());
                        }
                        4 => {
                            assert_eq!(bk_ui_undo(cui, area), i32::from(rui.undo(rarea).unwrap()));
                        }
                        _ => {
                            let mut len = 0;
                            let c = bk_ui_text_style_at(cui, area, lo, hi, null_mut(), 0, &mut len);
                            let r = rui.text_style_at(rarea, lo, hi);
                            assert_eq!(c == BK_OK, r.is_some());
                            if let Some(st) = r {
                                let mut v = vec![0u8; len];
                                assert_eq!(bk_ui_text_style_at(cui, area, lo, hi, v.as_mut_ptr(), len, &mut len), BK_OK);
                                assert_eq!(String::from_utf8(v).unwrap(), st.to_css());
                            }
                        }
                    }
                    // The same rich text read back (or none for both).
                    let mut h = null_mut();
                    assert_eq!(bk_ui_rich_text(cui, area, &mut h), BK_OK);
                    match rui.rich_text(rarea) {
                        None => assert!(h.is_null()),
                        Some(r) => {
                            let (t, root, spans) = read_rich(h);
                            assert_eq!((t.as_str(), root), (r.text(), r.root().to_css()));
                            let want: Vec<_> =
                                r.spans().iter().map(|s| (s.range.start, s.range.end, s.style.to_css(), s.tag)).collect();
                            assert_eq!(spans, want);
                            bk_rich_text_free(h);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    unsafe {
        bk_ui_free(cui);
        for h in freed {
            let mut n = 0;
            assert_eq!(bk_rich_text_span_count(h, &mut n), BK_ERR_HANDLE);
        }
        for (h, _) in rich {
            bk_rich_text_free(h);
        }
        for (l, _, _) in layouts {
            bk_layout_free(l);
        }
        bk_font_set_free(set);
    }
});
