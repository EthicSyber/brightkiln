//! The text engine's C API against the Rust one (0.35): font sets, rich text, layouts and Unicode text
//! through `bk_font_set_*`, `bk_rich_text_*`, `bk_layout_*` and `bk_unicode_*` give what Rust gives; glyphs drawn
//! from their bitmaps give the pixels `bk_layout_draw` gives; every call checks its handles, pointers, offsets and
//! values; and layouts outlive what they were made from.

use brightkiln::text::{
    Affinity, Align, DecorationLine, DecorationStyle, FontSet, FontWeight, LayoutOptions, LineEnd, RichText, Style,
};
use brightkiln::unicode::{self, AmbiguousWidth, BreakKind};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::via_handle;
#[cfg(feature = "gpu")]
use old_api::{canvas_copy, canvas_handle, context_handle};

const DEJAVU: &[u8] = include_bytes!("assets/DejaVuSans.ttf");
const PAIR: &[u8] = include_bytes!("assets/fonts/pair.ttc");

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn fails(code: i32, want: i32, has: &str) {
    assert_eq!(code, want, "{}", message());
    let m = message();
    assert!(m.contains(has), "{m:?} lacks {has:?}");
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

/// Text a C call writes, read with a first call for the length.
fn read_text(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut buf = vec![0u8; n];
    let mut m = 0;
    ok(f(buf.as_mut_ptr(), n, &mut m));
    assert_eq!(m, n);
    String::from_utf8(buf).unwrap()
}

/// An array a C call writes, read with a first call for the count.
fn read_list<T: Copy + Default>(f: impl Fn(*mut T, usize, *mut usize) -> i32) -> Vec<T> {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut v = vec![T::default(); n];
    let mut m = 0;
    ok(f(v.as_mut_ptr(), n, &mut m));
    assert_eq!(m, n);
    v
}

fn new_set() -> *mut BkFontSet {
    let mut h = null_mut();
    ok(unsafe { bk_font_set_new(&mut h) });
    assert!(!h.is_null());
    h
}

fn new_rich(text: &str, css: &str) -> *mut BkRichText {
    let (t, tl) = s(text);
    let (c, cl) = s(css);
    let mut h = null_mut();
    ok(unsafe { bk_rich_text_new(t, tl, c, cl, &mut h) });
    h
}

fn layout(set: *mut BkFontSet, rich: *mut BkRichText, options: &str) -> *mut BkLayout {
    let (o, ol) = s(options);
    let mut h = null_mut();
    ok(unsafe { bk_font_set_layout(set, rich, o, ol, &mut h) });
    h
}

fn families(set: *mut BkFontSet) -> Vec<String> {
    let mut n = 0;
    ok(unsafe { bk_font_set_family_count(set, &mut n) });
    (0..n).map(|i| read_text(|b, c, l| unsafe { bk_font_set_family(set, i, b, c, l) })).collect()
}

#[test]
fn css_is_normalized_as_rust_writes_it() {
    for css in ["", "font-size: 24px; color: #c00", "font: bold 12px serif", "text-decoration: underline wavy red"] {
        let rust = Style::from_css(css).map(|st| st.to_css());
        let (c, cl) = s(css);
        match rust {
            Ok(want) => {
                let got = read_text(|b, cap, l| unsafe { bk_text_css_normalize(c, cl, b, cap, l) });
                assert_eq!(got, want, "{css}");
            }
            Err(e) => {
                let mut n = 0;
                fails(unsafe { bk_text_css_normalize(c, cl, null_mut(), 0, &mut n) }, BK_ERR_INVALID, e.message());
            }
        }
    }
    // A short buffer gets the start, the length is the whole.
    let (c, cl) = s("font-weight: bold");
    let (mut buf, mut n) = ([0u8; 4], 0);
    ok(unsafe { bk_text_css_normalize(c, cl, buf.as_mut_ptr(), 4, &mut n) });
    assert_eq!((&buf, n), (b"font", "font-weight: 700".len()));
    unsafe {
        fails(bk_text_css_normalize(c, cl, null_mut(), 0, null_mut()), BK_ERR_NULL, "length");
        fails(bk_text_css_normalize(null(), 3, null_mut(), 0, &mut n), BK_ERR_NULL, "style");
        let bad = [0xffu8, 0xfe];
        fails(bk_text_css_normalize(bad.as_ptr() as *const c_char, 2, null_mut(), 0, &mut n), BK_ERR_INVALID, "UTF-8");
    }
}

#[test]
fn font_sets_add_name_and_copy_faces() {
    let set = new_set();
    assert_eq!(families(set), ["bk_sans"]);
    unsafe {
        let (mut first, mut count) = (99, 99);
        ok(bk_font_set_add_bytes(set, DEJAVU.as_ptr(), DEJAVU.len(), null(), 0, &mut first, &mut count));
        assert_eq!((first, count), (1, 1));
        let (f, fl) = s("Pair");
        ok(bk_font_set_add_bytes(set, PAIR.as_ptr(), PAIR.len(), f, fl, &mut first, &mut count));
        assert_eq!((first, count), (2, 2), "a collection's faces get consecutive ids");
        let mut rust = FontSet::new();
        rust.add_bytes(DEJAVU).unwrap();
        assert_eq!(families(set), ["bk_sans", rust.families()[1], "Pair"]);

        // A file that fails to read adds nothing.
        let junk = [0u8; 64];
        fails(bk_font_set_add_bytes(set, junk.as_ptr(), 64, null(), 0, null_mut(), null_mut()), BK_ERR_DECODE, "font");
        fails(bk_font_set_add_bytes(set, null(), 0, null(), 0, null_mut(), null_mut()), BK_ERR_DECODE, "font");
        fails(bk_font_set_add_bytes(set, null(), 4, null(), 0, null_mut(), null_mut()), BK_ERR_NULL, "font data");
        assert_eq!(families(set).len(), 3);

        // A copy is a set of its own.
        let mut copy = null_mut();
        ok(bk_font_set_clone(set, &mut copy));
        let (f, fl) = s("Other");
        ok(bk_font_set_add_bytes(copy, DEJAVU.as_ptr(), DEJAVU.len(), f, fl, null_mut(), null_mut()));
        assert_eq!((families(set).len(), families(copy).len()), (3, 4));

        // Generic families, the default and the fallback list name families the set has.
        let (g, gl) = s("serif");
        let (p, pl) = s("pair");
        ok(bk_font_set_set_generic(set, g, gl, p, pl));
        let (x, xl) = s("fancy");
        fails(bk_font_set_set_generic(set, x, xl, p, pl), BK_ERR_INVALID, "generic");
        let (n, nl) = s("Nope");
        fails(bk_font_set_set_generic(set, g, gl, n, nl), BK_ERR_INVALID, "no family \"Nope\"");
        fails(bk_font_set_set_generic(set, g, gl, null(), 0), BK_ERR_INVALID, "empty");
        ok(bk_font_set_set_default_family(set, p, pl));
        fails(bk_font_set_set_default_family(set, n, nl), BK_ERR_INVALID, "Nope");
        ok(bk_font_set_push_fallback(set, p, pl));
        fails(bk_font_set_push_fallback(set, n, nl), BK_ERR_INVALID, "Nope");

        let mut len = 0;
        fails(bk_font_set_family(set, 3, null_mut(), 0, &mut len), BK_ERR_INVALID, "3 families");
        fails(bk_font_set_family(set, 0, null_mut(), 0, null_mut()), BK_ERR_NULL, "length");
        fails(bk_font_set_family_count(set, null_mut()), BK_ERR_NULL, "count");
        fails(bk_font_set_new(null_mut()), BK_ERR_NULL, "new font set");
        fails(bk_font_set_clone(set, null_mut()), BK_ERR_NULL, "copy");
        bk_font_set_free(copy);
        bk_font_set_free(set);
        bk_font_set_free(null_mut());
    }
}

#[test]
fn handles_are_checked() {
    let set = new_set();
    let rich = new_rich("Hi", "");
    let l = layout(set, rich, "");
    unsafe {
        let mut n = 0;
        let mut w = 0.0;
        // Null, another kind, and freed.
        fails(bk_font_set_family_count(null(), &mut n), BK_ERR_NULL, "font set handle is null");
        fails(bk_font_set_family_count(rich as *const BkFontSet, &mut n), BK_ERR_HANDLE, "font set");
        fails(bk_rich_text_span_count(set as *const BkRichText, &mut n), BK_ERR_HANDLE, "rich text");
        fails(bk_layout_size(rich as *const BkLayout, &mut w, null_mut()), BK_ERR_HANDLE, "layout");
        fails(bk_layout_size(null(), &mut w, null_mut()), BK_ERR_NULL, "layout handle is null");
        let mut out = null_mut();
        fails(bk_font_set_layout(set, set as *const BkRichText, null(), 0, &mut out), BK_ERR_HANDLE, "rich text");
        fails(bk_font_set_layout(rich as *const BkFontSet, rich, null(), 0, &mut out), BK_ERR_HANDLE, "font set");
        assert!(out.is_null());

        // The layout keeps its own copies.
        bk_font_set_free(set);
        bk_rich_text_free(rich);
        fails(bk_font_set_family_count(set, &mut n), BK_ERR_HANDLE, "freed");
        fails(bk_rich_text_span_count(rich, &mut n), BK_ERR_HANDLE, "freed");
        ok(bk_layout_size(l, &mut w, null_mut()));
        assert!(w > 0.0);
        assert_eq!(read_text(|b, c, len| bk_layout_text(l, b, c, len)), "Hi");
        let mut surf = Surface::new(20, 20);
        ok(via_handle(&mut surf, |h__| bk_layout_draw(l, h__, 0, 0)));
        bk_layout_free(l);
        fails(bk_layout_size(l, &mut w, null_mut()), BK_ERR_HANDLE, "freed");
        bk_layout_free(l); // twice is harmless
        bk_rich_text_free(null_mut());
        bk_layout_free(null_mut());
    }
}

#[test]
fn rich_text_edits_as_rust_does() {
    let rich = new_rich("Hello, bold world", "font-size: 20px");
    let mut rust = RichText::new("Hello, bold world", Style::new().size_px(20.0));
    unsafe {
        let (b, bl) = s("font-weight: bold");
        ok(bk_rich_text_push_span(rich, 7, 17, b, bl));
        rust.push_span(7..17, Style::new().weight(FontWeight::bold())).unwrap();
        let (c, cl) = s("color: #cc1a1a");
        ok(bk_rich_text_push_span(rich, 12, 17, c, cl));
        rust.push_span(12..17, Style::from_css("color: #cc1a1a").unwrap()).unwrap();
        fails(bk_rich_text_push_span(rich, 3, 9, null(), 0), BK_ERR_INVALID, "nest");
        fails(bk_rich_text_push_span(rich, 9, 3, null(), 0), BK_ERR_INVALID, "after it ends");
        fails(bk_rich_text_push_span(rich, 0, 99, null(), 0), BK_ERR_INVALID, "past the text's end");
        let (x, xl) = s("font-size: big");
        fails(bk_rich_text_push_span(rich, 0, 1, x, xl), BK_ERR_INVALID, "span's style");

        ok(bk_rich_text_replace_range(rich, 11, 11, s("er").0, 2));
        rust.replace_range(11..11, "er").unwrap();
        ok(bk_rich_text_replace_range(rich, 0, 5, null(), 0));
        rust.replace_range(0..5, "").unwrap();
        let rich_snapshot = |r: *mut BkRichText| {
            let text = read_text(|b, c, l| bk_rich_text_text(r, b, c, l));
            let root = read_text(|b, c, l| bk_rich_text_root(r, b, c, l));
            let mut n = 0;
            ok(bk_rich_text_span_count(r, &mut n));
            let spans: Vec<(usize, usize, String)> = (0..n)
                .map(|i| {
                    let (mut a, mut z) = (0, 0);
                    let css = read_text(|b, c, l| bk_rich_text_span(r, i, &mut a, &mut z, b, c, l));
                    (a, z, css)
                })
                .collect();
            (text, root, spans)
        };
        let want = (
            rust.text().to_string(),
            rust.root().to_css(),
            rust.spans().iter().map(|sp| (sp.range.start, sp.range.end, sp.style.to_css())).collect::<Vec<_>>(),
        );
        assert_eq!(rich_snapshot(rich), want);

        // A copy is its own.
        let mut copy = null_mut();
        ok(bk_rich_text_clone(rich, &mut copy));
        ok(bk_rich_text_set_root(copy, s("font-size: 30px").0, 15));
        assert_eq!(rich_snapshot(rich), want);
        assert_eq!(rich_snapshot(copy).1, "font-size: 30px");
        fails(bk_rich_text_set_root(copy, x, xl), BK_ERR_INVALID, "root style");

        // Offsets inside a UTF-8 sequence, bad text and null pointers.
        let e = new_rich("é", "");
        fails(bk_rich_text_push_span(e, 1, 2, null(), 0), BK_ERR_INVALID, "UTF-8 sequence");
        fails(bk_rich_text_replace_range(e, 0, 1, null(), 0), BK_ERR_INVALID, "UTF-8 sequence");
        let bad = [0xc3u8];
        fails(bk_rich_text_replace_range(e, 0, 0, bad.as_ptr() as *const c_char, 1), BK_ERR_INVALID, "UTF-8");
        let mut h = null_mut();
        fails(bk_rich_text_new(bad.as_ptr() as *const c_char, 1, null(), 0, &mut h), BK_ERR_INVALID, "UTF-8");
        fails(bk_rich_text_new(null(), 0, null(), 0, null_mut()), BK_ERR_NULL, "new rich text");
        let mut n = 0;
        fails(bk_rich_text_span(rich, 9, null_mut(), null_mut(), null_mut(), 0, &mut n), BK_ERR_INVALID, "spans");
        bk_rich_text_free(e);
        bk_rich_text_free(copy);
        bk_rich_text_free(rich);
    }
}

#[test]
fn span_tags_as_rust_has_them() {
    unsafe {
        let rich = new_rich("ab ab\nab", "font-size: 10px");
        let (c, cl) = s("font-weight: bold");
        ok(bk_rich_text_push_span_tagged(rich, 0, 2, c, cl, 1));
        ok(bk_rich_text_push_span_tagged(rich, 3, 8, null(), 0, u64::MAX));
        ok(bk_rich_text_push_span(rich, 3, 5, null(), 0));
        fails(bk_rich_text_push_span_tagged(rich, 1, 4, null(), 0, 3), BK_ERR_INVALID, "nest");
        fails(bk_rich_text_push_span_tagged(rich, 0, 99, null(), 0, 3), BK_ERR_INVALID, "");
        let tags: Vec<u64> = (0..3)
            .map(|i| {
                let mut t = 7;
                ok(bk_rich_text_span_tag(rich, i, &mut t));
                t
            })
            .collect();
        assert_eq!(tags, [1, u64::MAX, 0]);
        let mut t = 0;
        fails(bk_rich_text_span_tag(rich, 3, &mut t), BK_ERR_INVALID, "spans");
        fails(bk_rich_text_span_tag(rich, 0, null_mut()), BK_ERR_NULL, "tag");
        // Hit testing as Rust's.
        let mut r = RichText::new("ab ab\nab", Style::from_css("font-size: 10px").unwrap());
        r.push_tagged_span(0..2, Style::from_css("font-weight: bold").unwrap(), 1).unwrap();
        r.push_tagged_span(3..8, Style::new(), u64::MAX).unwrap();
        r.push_span(3..5, Style::new()).unwrap();
        let (_set, rl) = rust_layout(&r, LayoutOptions::new());
        let set = new_set();
        let l = layout(set, rich, "");
        for y in [-1.0f32, 3.0, 12.0, 30.0] {
            for x in (0..60).map(|i| i as f32 * 0.5) {
                let (mut tag, mut a, mut b) = (0, 0, 0);
                let got = bk_layout_span_at(l, x, y, &mut tag, &mut a, &mut b);
                match rl.span_at(x, y) {
                    Some(sp) => assert_eq!((got, tag, a..b), (1, sp.tag, sp.range), "({x}, {y})"),
                    None => assert_eq!(got, 0, "({x}, {y})"),
                }
            }
        }
        assert_eq!(bk_layout_span_at(l, 1.0, 3.0, null_mut(), null_mut(), null_mut()), 1);
        fails(bk_layout_span_at(l, f32::NAN, 3.0, null_mut(), null_mut(), null_mut()), BK_ERR_INVALID, "number");
        fails(bk_layout_span_at(null(), 1.0, 3.0, null_mut(), null_mut(), null_mut()), BK_ERR_NULL, "");
        bk_layout_free(l);
        bk_font_set_free(set);
        bk_rich_text_free(rich);
    }
}

/// The Rust layout a C one should match.
fn rust_layout(text: &RichText, options: LayoutOptions) -> (FontSet, brightkiln::text::Layout) {
    let set = FontSet::new();
    let l = set.layout(text, &options);
    (set, l)
}

#[test]
fn layouts_match_rust() {
    // The Layout doc example's numbers, through C.
    let set = new_set();
    let rich = new_rich("ab cd", "font-size: 10px");
    let l = layout(set, rich, r#"{"width": 14}"#);
    unsafe {
        let lines = read_list(|a, c, n| bk_layout_lines(l, a, c, n));
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].start, lines[0].end, lines[0].end_kind), (0, 3, BK_TEXT_LINE_WRAP));
        assert!((lines[0].width - 11.55).abs() < 1e-4 && (lines[0].hanging - 2.6).abs() < 1e-4);
        assert_eq!((lines[1].top, lines[1].end_kind), (11.5, BK_TEXT_LINE_END));
        let mut b = 0.0;
        ok(bk_layout_first_baseline(l, &mut b));
        assert_eq!(b, 9.0);
        let (mut at, mut aff) = (0, 9);
        ok(bk_layout_offset_at(l, 100.0, 5.0, &mut at, &mut aff));
        assert_eq!((at, aff), (3, BK_TEXT_UPSTREAM));
        let mut r = BkTextRect::default();
        ok(bk_layout_caret(l, 3, BK_TEXT_DOWNSTREAM, &mut r));
        assert_eq!(r.y, 11.5);
        bk_layout_free(l);
    }

    // Rich text with decorations, wrapping and alignment, against Rust field by field.
    let text = "Wrap this text, centred and underlined.\nA second paragraph.";
    let mut rust = RichText::new(text, Style::new().size_px(18.0));
    rust.push_span(5..9, Style::new().decoration(DecorationLine::underline()).decoration_style(DecorationStyle::Wavy))
        .unwrap();
    rust.push_span(16..23, Style::new().weight(FontWeight::bold()).style(brightkiln::text::FontStyle::oblique()))
        .unwrap();
    let rich = new_rich(text, &rust.root().to_css());
    unsafe {
        for sp in rust.spans() {
            let css = sp.style.to_css();
            let (c, cl) = s(&css);
            ok(bk_rich_text_push_span(rich, sp.range.start, sp.range.end, c, cl));
        }
    }
    let opts = LayoutOptions::new().width(120.0).align(Align::Center).tab_size(4.0);
    let (rset, want) = rust_layout(&rust, opts);
    let l = layout(set, rich, r#"{"width": 120, "align": "center", "tab_size": 4}"#);
    unsafe {
        let mut wh = (0.0, 0.0);
        ok(bk_layout_size(l, &mut wh.0, &mut wh.1));
        assert_eq!(wh, want.size());
        let lines = read_list(|a, c, n| bk_layout_lines(l, a, c, n));
        assert_eq!(lines.len(), want.lines().len());
        for (c, r) in lines.iter().zip(want.lines()) {
            assert_eq!(
                (c.start..c.end, c.top, c.baseline, c.height, c.x, c.width),
                (r.range.clone(), r.top, r.baseline, r.height, r.x, r.width)
            );
            assert_eq!(c.hanging, r.hanging);
            let k = match r.end {
                LineEnd::Wrap => BK_TEXT_LINE_WRAP,
                LineEnd::Break => BK_TEXT_LINE_BREAK,
                LineEnd::End => BK_TEXT_LINE_END,
            };
            assert_eq!((c.end_kind, c.flags, c.reserved), (k, 0, [0, 0]));
        }
        let glyphs = read_list(|a, c, n| bk_layout_glyphs(l, a, c, n));
        assert_eq!(glyphs.len(), want.glyphs().len());
        for (c, r) in glyphs.iter().zip(want.glyphs()) {
            assert_eq!(
                (c.face, c.glyph, c.size, c.cluster, c.line),
                (r.face_id.0, u32::from(r.glyph.0), r.size, r.cluster, r.line)
            );
            assert_eq!((c.x, c.baseline, c.color), (r.x, r.baseline, r.color));
            assert_eq!((c.oblique, c.bold), (r.synthesis.oblique, u32::from(r.synthesis.bold)));
            let q = (f64::from(r.x) * 4.0).round() as i64;
            assert_eq!((i64::from(c.pen_x), i64::from(c.quarter)), (q.div_euclid(4), q.rem_euclid(4)));
            assert_eq!(f64::from(c.pen_y), f64::from(r.baseline).round());
            assert!(c.face_uid != 0);
        }
        assert!(glyphs.iter().any(|g| g.bold == 1 && g.oblique != 0.0), "bk_sans synthesizes bold oblique");
        let decos = read_list(|a, c, n| bk_layout_decorations(l, a, c, n));
        assert_eq!(decos.len(), want.decorations().len());
        assert!(!decos.is_empty());
        for (c, r) in decos.iter().zip(want.decorations()) {
            assert_eq!(
                (c.line, c.x0, c.x1, c.top, c.thickness, c.color),
                (r.line, r.x0, r.x1, r.top, r.thickness, r.color)
            );
            assert_eq!((c.kind, c.style), (BK_TEXT_UNDERLINE, BK_TEXT_DECORATION_WAVY));
        }

        // Hit testing at every grapheme boundary and across the box.
        for at in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
            for (a, ca) in [(Affinity::Downstream, BK_TEXT_DOWNSTREAM), (Affinity::Upstream, BK_TEXT_UPSTREAM)] {
                let mut r = BkTextRect::default();
                ok(bk_layout_caret(l, at, ca, &mut r));
                let w = want.caret(at, a);
                assert_eq!((r.x, r.y, r.w, r.h), (w.x, w.y, w.w, w.h), "caret {at}");
            }
        }
        for (x, y) in [(-5.0, -5.0), (3.0, 10.0), (60.0, 30.0), (119.0, 50.0), (500.0, 500.0)] {
            let (mut at, mut aff) = (0, 0);
            ok(bk_layout_offset_at(l, x, y, &mut at, &mut aff));
            let (wa, wf) = want.offset_at(x, y);
            assert_eq!((at, aff == BK_TEXT_UPSTREAM), (wa, wf == Affinity::Upstream));
        }
        let rects = read_list(|a, c, n| bk_layout_selection_rects(l, 3, 50, a, c, n));
        let wr: Vec<(f32, f32, f32, f32)> = want.selection_rects(3..50).iter().map(|r| (r.x, r.y, r.w, r.h)).collect();
        assert_eq!(rects.iter().map(|r| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>(), wr);

        // Drawing matches Rust's.
        let (mut a, mut b) = (Surface::new(160, 120), Surface::new(160, 120));
        a.fill(Color::new(255, 255, 255, 255));
        b.fill(Color::new(255, 255, 255, 255));
        ok(via_handle(&mut a, |h__| bk_layout_draw(l, h__, 7, 5)));
        want.draw(&rset, &mut b, 7, 5);
        assert_eq!(a.as_bytes(), b.as_bytes());

        // Values checked.
        let mut r = BkTextRect::default();
        let mut at = 0;
        fails(bk_layout_caret(l, 999, 0, &mut r), BK_ERR_INVALID, "past the text's end");
        fails(bk_layout_caret(l, 0, 2, &mut r), BK_ERR_INVALID, "affinity");
        fails(bk_layout_caret(l, 0, 0, null_mut()), BK_ERR_NULL, "rectangle");
        fails(bk_layout_offset_at(l, f32::NAN, 0.0, &mut at, null_mut()), BK_ERR_INVALID, "not a number");
        fails(bk_layout_offset_at(l, 0.0, 0.0, null_mut(), null_mut()), BK_ERR_NULL, "offset");
        fails(bk_layout_selection_rects(l, 5, 3, null_mut(), 0, &mut at), BK_ERR_INVALID, "after it ends");
        fails(bk_layout_lines(l, null_mut(), 3, &mut at), BK_ERR_NULL, "array");
        fails(bk_layout_draw(l, null_mut(), 0, 0), BK_ERR_NULL, "surface");
        bk_layout_free(l);
        bk_rich_text_free(rich);
        bk_font_set_free(set);
    }
}

#[test]
fn options_text_and_relayout() {
    let set = new_set();
    let rich = new_rich("one two three four five six", "font-size: 12px");
    let rust = RichText::new("one two three four five six", Style::new().size_px(12.0));
    let lines = |l: *mut BkLayout| read_list(|a, c, n| unsafe { bk_layout_lines(l, a, c, n) });
    let want = |o: LayoutOptions| {
        let (_, l) = rust_layout(&rust, o);
        l.lines().iter().map(|x| (x.range.clone(), x.x)).collect::<Vec<_>>()
    };
    let got = |v: Vec<BkTextLine>| v.iter().map(|x| (x.start..x.end, x.x)).collect::<Vec<_>>();
    let l = layout(set, rich, "");
    assert_eq!(got(lines(l)), want(LayoutOptions::new()));
    unsafe {
        ok(bk_layout_relayout(l, s(r#"{"width": 60}"#).0, 13));
        assert_eq!(got(lines(l)), want(LayoutOptions::new().width(60.0)));
        let (o, ol) = s(r#"{"align": "right"}"#);
        ok(bk_layout_relayout(l, o, ol));
        assert_eq!(got(lines(l)), want(LayoutOptions::new().width(60.0).align(Align::End)), "the width kept");
        ok(bk_layout_set_width(l, 100.0));
        assert_eq!(got(lines(l)), want(LayoutOptions::new().width(100.0).align(Align::End)));
        ok(bk_layout_set_width(l, -1.0));
        assert_eq!(got(lines(l)), want(LayoutOptions::new().align(Align::End)));
        fails(bk_layout_set_width(l, f32::NAN), BK_ERR_INVALID, "width");
        fails(bk_layout_set_width(l, 2e9), BK_ERR_INVALID, "width");
        for (o, has) in [
            (r#"{"align": "middle"}"#, "align"),
            (r#"{"width": -3}"#, "width"),
            (r#"{"tab_size": 2000}"#, "tab_size"),
            (r#"{"wdth": 3}"#, "wdth"),
            ("[1, 2", "layout options"),
        ] {
            let (p, pl) = s(o);
            fails(bk_layout_relayout(l, p, pl), BK_ERR_INVALID, has);
            let mut h = null_mut();
            fails(bk_font_set_layout(set, rich, p, pl, &mut h), BK_ERR_INVALID, has);
            assert!(h.is_null());
        }
        for (o, a) in [("left", Align::Start), ("start", Align::Start), ("end", Align::End), ("center", Align::Center)]
        {
            let t = format!(r#"{{"width": 70, "align": "{o}"}}"#);
            let l2 = layout(set, rich, &t);
            assert_eq!(got(lines(l2)), want(LayoutOptions::new().width(70.0).align(a)), "{o}");
            bk_layout_free(l2);
        }
        let l3 = layout(set, rich, r#"{"width": 70, "align": "justify"}"#);
        let (_, jw) = rust_layout(&rust, LayoutOptions::new().width(70.0).align(Align::Justify));
        let gl = read_list(|a, c, n| bk_layout_glyphs(l3, a, c, n));
        assert_eq!(gl.iter().map(|g| g.x).collect::<Vec<_>>(), jw.glyphs().iter().map(|g| g.x).collect::<Vec<_>>());
        bk_layout_free(l3);
        bk_layout_free(l);
    }
    unsafe {
        bk_rich_text_free(rich);
        bk_font_set_free(set);
    }
}

/// Draws a layout's glyphs from their bitmaps as renderers of one's own would.
pub fn draw_from_bitmaps(
    dst: &mut Surface,
    glyphs: &[BkTextGlyph],
    bitmap: impl Fn(&BkTextGlyph) -> (BkTextGlyphBitmap, Vec<u8>),
) {
    for g in glyphs {
        let (info, cov) = bitmap(g);
        let c = g.color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        for row in 0..info.height as i32 {
            for col in 0..info.width as i32 {
                let v = u32::from(cov[(row * info.width as i32 + col) as usize]);
                if v > 0 {
                    let t = v * u32::from(c[3]) + 128;
                    let a = ((t + (t >> 8)) >> 8) as u8;
                    dst.set(g.pen_x + info.left + col, g.pen_y - info.top + row, Color::new(c[0], c[1], c[2], a));
                }
            }
        }
    }
}

#[test]
fn glyph_bitmaps_draw_what_the_layout_draws() {
    let set = new_set();
    let (f, fl) = s("DejaVu");
    unsafe { ok(bk_font_set_add_bytes(set, DEJAVU.as_ptr(), DEJAVU.len(), f, fl, null_mut(), null_mut())) };
    let rich = new_rich("Glyphs ΑΒΓ Жж, at quarters.", "font-family: DejaVu; font-size: 17.3px; color: #2050a0");
    let (b, bl) = s("font-weight: bold; font-style: italic");
    unsafe { ok(bk_rich_text_push_span(rich, 0, 6, b, bl)) };
    let l = layout(set, rich, r#"{"width": 150}"#);
    let glyphs = read_list(|a, c, n| unsafe { bk_layout_glyphs(l, a, c, n) });
    assert!(glyphs.iter().any(|g| g.quarter != 0) && glyphs.iter().any(|g| g.bold == 1));
    let bitmap = |g: &BkTextGlyph| unsafe {
        let mut info = BkTextGlyphBitmap::default();
        ok(bk_layout_glyph_bitmap(l, g, null_mut(), 0, &mut info));
        let mut cov = vec![0u8; (info.width * info.height) as usize];
        let mut again = BkTextGlyphBitmap::default();
        ok(bk_layout_glyph_bitmap(l, g, cov.as_mut_ptr(), cov.len(), &mut again));
        assert_eq!(info, again);
        (info, cov)
    };
    let (mut a, mut b) = (Surface::new(170, 60), Surface::new(170, 60));
    a.fill(Color::new(250, 240, 230, 255));
    b.fill(Color::new(250, 240, 230, 255));
    unsafe { ok(via_handle(&mut a, |h__| bk_layout_draw(l, h__, 0, 0))) };
    draw_from_bitmaps(&mut b, &glyphs, bitmap);
    assert_eq!(a.as_bytes(), b.as_bytes());
    assert!(a.as_bytes().chunks(4).any(|p| p[0] < 100));

    unsafe {
        let mut info = BkTextGlyphBitmap::default();
        let g = glyphs[0];
        let bad = |f: &dyn Fn(&mut BkTextGlyph), has: &str| {
            let mut x = g;
            f(&mut x);
            let mut info = BkTextGlyphBitmap::default();
            fails(bk_layout_glyph_bitmap(l, &x, null_mut(), 0, &mut info), BK_ERR_INVALID, has);
        };
        bad(&|x| x.face = 99, "no face 99");
        bad(&|x| x.glyph = 70_000, "65535");
        bad(&|x| x.size = 0.0, "size");
        bad(&|x| x.size = 5000.0, "size");
        bad(&|x| x.size = f32::NAN, "size");
        bad(&|x| x.quarter = 4, "quarter");
        bad(&|x| x.oblique = 90.0, "oblique");
        bad(&|x| x.bold = 2, "bold");
        fails(bk_layout_glyph_bitmap(l, null(), null_mut(), 0, &mut info), BK_ERR_NULL, "glyph");
        fails(bk_layout_glyph_bitmap(l, &g, null_mut(), 0, null_mut()), BK_ERR_NULL, "size");
        fails(bk_layout_glyph_bitmap(l, &g, null_mut(), 4, &mut info), BK_ERR_NULL, "buffer");
        // A glyph id the face lacks, and a large size, draw (nothing, or within reach) without failing.
        let mut x = g;
        x.glyph = 65_000;
        ok(bk_layout_glyph_bitmap(l, &x, null_mut(), 0, &mut info));
        x = g;
        x.size = 3000.0;
        ok(bk_layout_glyph_bitmap(l, &x, null_mut(), 0, &mut info));
        assert!(info.width > 1000 && info.width <= 8192 && info.height <= 8192);
        bk_layout_free(l);
        bk_rich_text_free(rich);
        bk_font_set_free(set);
    }
}

#[test]
fn unicode_matches_rust() {
    let samples = [
        "",
        "Hello, world! (€2.50)\nNext",
        "e\u{301}x 👍🏽 🇫🇷 ok",
        "don't 3.14 e.g beta.gamma",
        "日本語のテキスト、です。",
        "\r\n\u{2028}tab\there",
    ];
    unsafe {
        for t in samples {
            let (p, l) = s(t);
            let g = read_list(|a, c, n| bk_unicode_graphemes(p, l, a, c, n));
            let mut want: Vec<usize> = unicode::grapheme_indices(t).map(|(i, _)| i).collect();
            want.push(t.len());
            want.dedup();
            assert_eq!(g, want, "{t:?}");
            let w = read_list(|a, c, n| bk_unicode_words(p, l, a, c, n));
            let ww: Vec<(usize, usize, u32)> = unicode::word_segment_indices(t)
                .map(|(i, x)| (i, i + x.len(), u32::from(unicode::is_word_like(x))))
                .collect();
            assert_eq!(w.iter().map(|x| (x.start, x.end, x.word_like)).collect::<Vec<_>>(), ww, "{t:?}");
            let b = read_list(|a, c, n| bk_unicode_line_breaks(p, l, a, c, n));
            let wb: Vec<(usize, u32)> =
                unicode::line_breaks(t).map(|x| (x.offset, u32::from(x.kind == BreakKind::Mandatory))).collect();
            assert_eq!(b.iter().map(|x| (x.offset, x.mandatory)).collect::<Vec<_>>(), wb, "{t:?}");
            for at in (0..=t.len()).filter(|&i| t.is_char_boundary(i)) {
                let mut o = 0;
                ok(bk_unicode_next_grapheme(p, l, at, &mut o));
                assert_eq!(o, unicode::next_grapheme_boundary(t, at));
                ok(bk_unicode_prev_grapheme(p, l, at, &mut o));
                assert_eq!(o, unicode::prev_grapheme_boundary(t, at));
                ok(bk_unicode_next_word(p, l, at, &mut o));
                assert_eq!(o, unicode::next_word_boundary(t, at));
                ok(bk_unicode_prev_word(p, l, at, &mut o));
                assert_eq!(o, unicode::prev_word_boundary(t, at));
            }
            for (form, want) in [(true, unicode::nfc(t)), (false, unicode::nfd(t))] {
                let got = read_text(
                    |b, c, n| {
                        if form {
                            bk_unicode_nfc(p, l, b, c, n)
                        } else {
                            bk_unicode_nfd(p, l, b, c, n)
                        }
                    },
                );
                assert_eq!(got, want);
                let mut yes = 9;
                ok(if form { bk_unicode_is_nfc(p, l, &mut yes) } else { bk_unicode_is_nfd(p, l, &mut yes) });
                assert_eq!(yes, u32::from(want == *t));
            }
            for (wide, a) in [(0, AmbiguousWidth::Narrow), (1, AmbiguousWidth::Wide)] {
                let mut n = 0;
                ok(bk_unicode_width(p, l, wide, &mut n));
                assert_eq!(n, unicode::str_width(t, a));
            }
            for ch in t.chars() {
                let cp = u32::from(ch);
                let mut w = 0;
                ok(bk_unicode_char_width(cp, 1, &mut w));
                assert_eq!(w, u32::from(unicode::char_width(ch, AmbiguousWidth::Wide)));
                ok(bk_unicode_combining_class(cp, &mut w));
                assert_eq!(w, u32::from(unicode::combining_class(ch)));
                let sc = read_text(|b, c, n| bk_unicode_script(cp, b, c, n));
                assert_eq!(sc, unicode::script(ch).code());
                let gc = read_text(|b, c, n| bk_unicode_general_category(cp, b, c, n));
                assert_eq!(gc, unicode::general_category(ch).abbr());
            }
        }
        assert_eq!(read_text(|b, c, n| bk_unicode_east_asian_width(0x65E5, b, c, n)), "W");
        assert_eq!(read_text(|b, c, n| bk_unicode_east_asian_width(0x41, b, c, n)), "Na");
        assert_eq!(read_text(|b, c, n| bk_unicode_east_asian_width(0xA1, b, c, n)), "A");
        assert_eq!(read_text(|b, c, n| bk_unicode_script(0x416, b, c, n)), "Cyrl");
        let (mut a, mut b, mut c) = (0, 0, 0);
        ok(bk_unicode_version(&mut a, &mut b, &mut c));
        assert_eq!((a, b, c), (17, 0, 0));

        // Invalid text, offsets, code points and pointers.
        let bad = [b'a', 0xe2, 0x82];
        let (bp, bl) = (bad.as_ptr() as *const c_char, bad.len());
        let mut n = 0;
        fails(bk_unicode_graphemes(bp, bl, null_mut(), 0, &mut n), BK_ERR_INVALID, "UTF-8");
        fails(bk_unicode_words(bp, bl, null_mut(), 0, &mut n), BK_ERR_INVALID, "UTF-8");
        fails(bk_unicode_line_breaks(bp, bl, null_mut(), 0, &mut n), BK_ERR_INVALID, "UTF-8");
        fails(bk_unicode_width(bp, bl, 0, &mut n), BK_ERR_INVALID, "UTF-8");
        fails(bk_unicode_next_grapheme(bp, bl, 0, &mut n), BK_ERR_INVALID, "UTF-8");
        let (p, l) = s("é!");
        fails(bk_unicode_nfc(bp, bl, null_mut(), 0, &mut n), BK_ERR_INVALID, "UTF-8");
        fails(bk_unicode_nfd(p, l, null_mut(), 0, null_mut()), BK_ERR_NULL, "length");
        let find = |t: &str, q: &str, flags: u32| {
            let ((p, l), (qp, ql)) = (s(t), s(q));
            let v = read_list(|a, c, n| bk_unicode_find(p, l, qp, ql, flags, a, c, n));
            v.into_iter().map(|m: BkFindMatch| m.start..m.end).collect::<Vec<_>>()
        };
        let t = "Straße STRASSE can't can e\u{301}";
        for q in ["strasse", "CAN", "É", "e", ""] {
            for flags in 0..4 {
                let o = unicode::FindOptions { match_case: flags & 1 != 0, whole_word: flags & 2 != 0 };
                assert_eq!(find(t, q, flags), unicode::find(t, q, o).collect::<Vec<_>>());
            }
        }
        let (tp, tl) = s(t);
        assert_eq!(read_text(|b, c, n| bk_unicode_fold_case(tp, tl, b, c, n)), unicode::fold_case(t));
        let nm = null_mut::<BkFindMatch>();
        fails(bk_unicode_find(p, l, p, l, 4, nm, 0, &mut n), BK_ERR_INVALID, "find flags");
        fails(bk_unicode_find(p, l, bp, bl, 0, nm, 0, &mut n), BK_ERR_INVALID, "query");
        fails(bk_unicode_find(p, l, null(), 1, 0, nm, 0, &mut n), BK_ERR_NULL, "query");
        fails(bk_unicode_find(p, l, p, l, 0, nm, 0, null_mut()), BK_ERR_NULL, "count");
        fails(bk_unicode_is_nfc(p, l, null_mut()), BK_ERR_NULL, "answer");
        fails(bk_unicode_is_nfd(null(), 2, &mut 0), BK_ERR_NULL, "text");
        fails(bk_unicode_combining_class(0xD800, &mut 0), BK_ERR_INVALID, "scalar");
        fails(bk_unicode_combining_class(0x41, null_mut()), BK_ERR_NULL, "combining class");
        fails(bk_unicode_next_word(p, l, 1, &mut n), BK_ERR_INVALID, "UTF-8 sequence");
        fails(bk_unicode_prev_word(p, l, 4, &mut n), BK_ERR_INVALID, "past the text's end");
        fails(bk_unicode_prev_grapheme(p, l, 0, null_mut()), BK_ERR_NULL, "boundary");
        fails(bk_unicode_graphemes(null(), 2, null_mut(), 0, &mut n), BK_ERR_NULL, "text");
        fails(bk_unicode_graphemes(p, l, null_mut(), 0, null_mut()), BK_ERR_NULL, "count");
        let mut w = 0;
        fails(bk_unicode_char_width(0xD800, 0, &mut w), BK_ERR_INVALID, "scalar");
        fails(bk_unicode_char_width(0x110000, 0, &mut w), BK_ERR_INVALID, "scalar");
        fails(bk_unicode_script(0xDFFF, null_mut(), 0, &mut n), BK_ERR_INVALID, "scalar");
        fails(bk_unicode_general_category(0x41, null_mut(), 0, null_mut()), BK_ERR_NULL, "length");
        fails(bk_unicode_char_width(0x41, 0, null_mut()), BK_ERR_NULL, "width");
        let mut g = [0usize; 1];
        ok(bk_unicode_graphemes(null(), 0, g.as_mut_ptr(), 1, &mut n));
        assert_eq!((n, g[0]), (1, 0), "empty text has the one boundary 0");
    }
}

#[test]
fn ffi_structs_have_stable_sizes() {
    // Fixed on 64-bit targets; tests/c/abi_smoke.c checks the same sizes from C.
    if std::mem::size_of::<usize>() == 8 {
        assert_eq!(std::mem::size_of::<BkTextRect>(), 16);
        assert_eq!(std::mem::size_of::<BkTextLine>(), 56);
        assert_eq!(std::mem::size_of::<BkTextGlyph>(), 96);
        assert_eq!(std::mem::size_of::<BkTextDecoration>(), 64);
        assert_eq!(std::mem::size_of::<BkTextGlyphBitmap>(), 16);
        assert_eq!(std::mem::size_of::<BkUnicodeSegment>(), 24);
        assert_eq!(std::mem::size_of::<BkUnicodeBreak>(), 16);
    }
}

#[cfg(feature = "gpu")]
#[test]
fn layouts_draw_on_gpu_canvases() {
    unsafe {
        let set = new_set();
        let rich = new_rich("GPU", "font-size: 20px");
        let l = layout(set, rich, "");
        assert_eq!(bk_gpu_draw_layout(null_mut(), l, 0, 0), BK_ERR_NULL);
        if let Some(ctx) = context_handle() {
            let c = canvas_handle(ctx, 64, 32);
            ok(bk_gpu_canvas_clear(c, 0xffff_ffff));
            ok(bk_gpu_draw_layout(c, l, 2, 2));
            fails(bk_gpu_draw_layout(c, null(), 0, 0), BK_ERR_NULL, "layout");
            let s = canvas_copy(c);
            assert!(s.as_bytes().chunks(4).any(|p| p[0] < 100), "the text shows");
            ok(bk_gpu_canvas_free(c));
            ok(bk_gpu_context_free(ctx));
        }
        bk_layout_free(l);
        bk_rich_text_free(rich);
        bk_font_set_free(set);
    }
}
