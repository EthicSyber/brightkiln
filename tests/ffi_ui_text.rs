//! The UI's text through C (0.35): `BK_UI_DRAW_LAYOUT` lines' glyphs and decorations are those of the Rust
//! draw list, drawn from their bitmaps they give the pixels `bk_ui_draw_layout_to` gives; label settings, rich
//! labels, placeholders and the window's focus act as in Rust; every call checks its handle, ids and values.

use brightkiln::text::{Align, DecorationLine, RichText, Style};
use brightkiln::ui::{DrawCmd, TextOverflow, Ui, WidgetId};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{bk_font_load, via_handle};

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

const LONG: &str = "A label long enough to wrap onto several lines\nand a hard break";
const RICH: &str = "Rich text: red, underlined and plain";

fn rich_rust() -> RichText {
    let mut r = RichText::plain(RICH);
    r.push_span(11..14, Style::new().color([0.9, 0.1, 0.1, 0.8])).unwrap();
    r.push_span(16..26, Style::new().decoration(DecorationLine::underline())).unwrap();
    r
}

fn rich_c() -> *mut BkRichText {
    let mut h = null_mut();
    let (t, tl) = s(RICH);
    unsafe {
        ok(bk_rich_text_new(t, tl, null(), 0, &mut h));
        for sp in rich_rust().spans() {
            let css = sp.style.to_css();
            let (c, cl) = s(&css);
            ok(bk_rich_text_push_span(h, sp.range.start, sp.range.end, c, cl));
        }
    }
    h
}

/// The same UI built in Rust and through C: a wrapping label, a rich label, a cut label.
fn build() -> (Ui, *mut BkUi, [u32; 3]) {
    let mut ui = Ui::new(240, 200);
    let col = ui.add_column(ui.root()).unwrap();
    let a = ui.add_label(col, LONG).unwrap();
    ui.set_wrap_width(a, Some(110.0)).unwrap();
    ui.set_text_align(a, Align::Center).unwrap();
    let b = ui.add_rich_label(col, &rich_rust()).unwrap();
    ui.set_wrap_width(b, Some(120.0)).unwrap();
    let c = ui.add_label(col, "A cut label that is far too long").unwrap();
    ui.set_wrap_width(c, Some(60.0)).unwrap();
    ui.set_max_lines(c, Some(1)).unwrap();
    ui.set_text_overflow(c, TextOverflow::Ellipsis).unwrap();

    let mut h = null_mut();
    let mut ids = [0u32; 3];
    unsafe {
        ok(bk_ui_new(240, 200, &mut h));
        let mut ccol = 0;
        ok(bk_ui_add_column(h, BK_UI_ROOT, &mut ccol));
        let (t, tl) = s(LONG);
        ok(bk_ui_add_label(h, ccol, t, tl, &mut ids[0]));
        ok(bk_ui_set_wrap_width(h, ids[0], 110.0));
        ok(bk_ui_set_text_align(h, ids[0], BK_TEXT_ALIGN_CENTER));
        let r = rich_c();
        ok(bk_ui_add_rich_label(h, ccol, r, &mut ids[1]));
        bk_rich_text_free(r); // the label keeps a copy
        ok(bk_ui_set_wrap_width(h, ids[1], 120.0));
        let (t, tl) = s("A cut label that is far too long");
        ok(bk_ui_add_label(h, ccol, t, tl, &mut ids[2]));
        ok(bk_ui_set_wrap_width(h, ids[2], 60.0));
        ok(bk_ui_set_max_lines(h, ids[2], 1));
        ok(bk_ui_set_text_overflow(h, ids[2], BK_UI_TEXT_OVERFLOW_ELLIPSIS));
    }
    assert_eq!([a.0, b.0, c.0], ids);
    (ui, h, ids)
}

/// The C draw list's indices of laid-out lines.
fn layout_lines(h: *mut BkUi) -> Vec<usize> {
    let mut n = 0;
    unsafe { ok(bk_ui_draw_list(h, null_mut(), 0, &mut n)) };
    let mut v = vec![BkUiDrawCmd::default(); n];
    unsafe { ok(bk_ui_last_draw_list(h, v.as_mut_ptr(), n, &mut n)) };
    v.iter().enumerate().filter(|(_, c)| c.kind == BK_UI_DRAW_LAYOUT).map(|(i, _)| i).collect()
}

fn glyphs(h: *mut BkUi, index: usize) -> Vec<BkTextGlyph> {
    let mut n = 0;
    unsafe { ok(bk_ui_draw_layout_glyphs(h, index, null_mut(), 0, &mut n)) };
    let mut v = vec![BkTextGlyph::default(); n];
    unsafe { ok(bk_ui_draw_layout_glyphs(h, index, v.as_mut_ptr(), n, &mut n)) };
    v
}

fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

#[test]
fn layout_lines_give_the_rust_glyphs_and_decorations() {
    let (mut ui, h, _) = build();
    let lines = layout_lines(h);
    // The Rust lines in order, with what C should give for each.
    let mut want = Vec::new();
    let mut want_decos = Vec::new();
    for c in ui.draw_list().to_vec() {
        if let DrawCmd::Layout { x, y, layout, lines, color } = &c {
            for li in lines.clone().take_while(|&l| l < layout.lines().len()) {
                let g: Vec<(u32, u32, f32, f32, [f32; 4])> = layout
                    .glyphs()
                    .iter()
                    .filter(|g| g.line == li)
                    .map(|g| {
                        let col = if g.color[3] == 0.0 {
                            [color.r, color.g, color.b, color.a]
                        } else {
                            let b = g.color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                            [b[0], b[1], b[2], mul255(u32::from(b[3]), u32::from(color.a)) as u8]
                        };
                        (
                            g.face_id.0,
                            u32::from(g.glyph.0),
                            *x as f32 + g.x,
                            *y as f32 + g.baseline,
                            col.map(|v| f32::from(v) / 255.0),
                        )
                    })
                    .collect();
                want.push(g);
                want_decos.push(
                    layout
                        .decorations()
                        .iter()
                        .filter(|d| d.line == li)
                        .map(|d| (*x as f32 + d.x0, *x as f32 + d.x1, *y as f32 + d.top, d.thickness))
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
    assert_eq!(lines.len(), want.len());
    assert!(lines.len() >= 5);
    for (k, &i) in lines.iter().enumerate() {
        let got: Vec<(u32, u32, f32, f32, [f32; 4])> =
            glyphs(h, i).iter().map(|g| (g.face, g.glyph, g.x, g.baseline, g.color)).collect();
        assert_eq!(got, want[k], "line {k}");
        let mut n = 0;
        unsafe { ok(bk_ui_draw_layout_decorations(h, i, null_mut(), 0, &mut n)) };
        let mut d = vec![BkTextDecoration::default(); n];
        unsafe { ok(bk_ui_draw_layout_decorations(h, i, d.as_mut_ptr(), n, &mut n)) };
        let got: Vec<(f32, f32, f32, f32)> = d.iter().map(|d| (d.x0, d.x1, d.top, d.thickness)).collect();
        assert_eq!(got, want_decos[k], "line {k}");
    }
    assert!(want_decos.iter().any(|d| !d.is_empty()), "the rich label is underlined");
    // The red span keeps its colour, its alpha scaled by the label's.
    let all: Vec<BkTextGlyph> = lines.iter().flat_map(|&i| glyphs(h, i)).collect();
    assert!(all.iter().any(|g| g.color[0] > 0.85 && g.color[1] < 0.15));
    unsafe { bk_ui_free(h) };
}

#[test]
fn glyph_bitmaps_draw_what_the_ui_draws() {
    let (_, h, _) = build();
    for i in layout_lines(h) {
        let gs = glyphs(h, i);
        let (mut a, mut b) = (Surface::new(240, 200), Surface::new(240, 200));
        a.fill(Color::new(30, 30, 40, 255));
        b.fill(Color::new(30, 30, 40, 255));
        let mut n = 0;
        unsafe { ok(bk_ui_draw_layout_decorations(h, i, null_mut(), 0, &mut n)) };
        unsafe { ok(via_handle(&mut a, |h__| bk_ui_draw_layout_to(h, i, h__))) };
        for g in &gs {
            let mut info = BkTextGlyphBitmap::default();
            unsafe { ok(bk_ui_glyph_bitmap(h, g, null_mut(), 0, &mut info)) };
            let mut cov = vec![0u8; (info.width * info.height) as usize];
            unsafe { ok(bk_ui_glyph_bitmap(h, g, cov.as_mut_ptr(), cov.len(), &mut info)) };
            let c = g.color.map(|v| (v * 255.0).round() as u8);
            for row in 0..info.height as i32 {
                for col in 0..info.width as i32 {
                    let v = u32::from(cov[(row * info.width as i32 + col) as usize]);
                    if v > 0 {
                        let al = mul255(v, u32::from(c[3])) as u8;
                        b.set(g.pen_x + info.left + col, g.pen_y - info.top + row, Color::new(c[0], c[1], c[2], al));
                    }
                }
            }
        }
        if n == 0 {
            assert_eq!(a.as_bytes(), b.as_bytes(), "line {i}");
        }
        assert!(a.as_bytes().chunks(4).any(|p| p[0] > 100), "line {i} draws");
    }
    unsafe { bk_ui_free(h) };
}

#[test]
fn label_settings_and_rich_labels() {
    let (mut ui, h, [a, b, c]) = build();
    unsafe {
        let mut n = 0;
        ok(bk_ui_draw_list(h, null_mut(), 0, &mut n));
        ui.draw_list();
        assert_eq!(bk_ui_is_truncated(h, c), 1);
        assert!(ui.is_truncated(WidgetId(c)));
        assert_eq!(bk_ui_is_truncated(h, a), 0);
        assert_eq!(bk_ui_is_truncated(h, 999), 0);
        let mut w = 0.0;
        ok(bk_ui_wrap_width(h, a, &mut w));
        assert_eq!(w, 110.0);
        ok(bk_ui_set_wrap_width(h, a, 0.0));
        ok(bk_ui_wrap_width(h, a, &mut w));
        assert_eq!(w, 0.0);
        assert_eq!(bk_ui_set_wrap_width(h, a, 0.5), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_wrap_width(h, a, f32::NAN), BK_ERR_INVALID);
        let mut al = 9;
        ok(bk_ui_text_align(h, a, &mut al));
        assert_eq!(al, BK_TEXT_ALIGN_CENTER);
        assert_eq!(bk_ui_set_text_align(h, a, 4), BK_ERR_INVALID);
        let mut ov = 9;
        ok(bk_ui_text_overflow(h, c, &mut ov));
        assert_eq!(ov, BK_UI_TEXT_OVERFLOW_ELLIPSIS);
        ok(bk_ui_text_overflow(h, a, &mut ov));
        assert_eq!(ov, BK_UI_TEXT_OVERFLOW_CLIP);
        assert_eq!(bk_ui_set_text_overflow(h, c, 2), BK_ERR_INVALID);
        let mut ml = 9;
        ok(bk_ui_max_lines(h, c, &mut ml));
        assert_eq!(ml, 1);
        ok(bk_ui_set_max_lines(h, c, 0));
        ok(bk_ui_max_lines(h, c, &mut ml));
        assert_eq!(ml, 0);

        // Rich text reads back; a plain label gives null.
        let mut r = null_mut();
        ok(bk_ui_rich_text(h, b, &mut r));
        assert!(!r.is_null());
        let mut len = 0;
        ok(bk_rich_text_text(r, null_mut(), 0, &mut len));
        assert_eq!(len, RICH.len());
        ok(bk_rich_text_span_count(r, &mut len));
        assert_eq!(len, 2);
        let mut p = r;
        ok(bk_ui_rich_text(h, a, &mut p));
        assert!(p.is_null());
        ok(bk_ui_set_rich_text(h, a, r));
        ok(bk_ui_rich_text(h, a, &mut p));
        assert!(!p.is_null());
        bk_rich_text_free(p);
        let mut buf = [0u8; 64];
        let mut tl = 0;
        ok(bk_ui_text(h, a, buf.as_mut_ptr(), buf.len(), &mut tl));
        assert_eq!(&buf[..tl], RICH.as_bytes());

        // Wrong kinds, ids, handles and pointers.
        let mut btn = 0;
        let (t, l) = s("Go");
        ok(bk_ui_add_button(h, BK_UI_ROOT, t, l, &mut btn));
        assert_eq!(bk_ui_set_wrap_width(h, btn, 50.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_wrap_width(h, btn, &mut w), BK_ERR_INVALID);
        assert_eq!(bk_ui_max_lines(h, 999, &mut ml), BK_ERR_INVALID);
        assert_eq!(bk_ui_text_align(h, btn, &mut al), BK_ERR_INVALID);
        assert_eq!(bk_ui_text_overflow(h, btn, &mut ov), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_max_lines(h, btn, 2), BK_ERR_INVALID);
        assert_eq!(bk_ui_rich_text(h, btn, &mut p), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_rich_text(h, btn, r), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_rich_text(h, a, h as *const BkRichText), BK_ERR_HANDLE);
        let mut id = 0;
        assert_eq!(bk_ui_add_rich_label(h, BK_UI_ROOT, null(), &mut id), BK_ERR_NULL);
        assert_eq!(bk_ui_add_rich_label(h, BK_UI_ROOT, r, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_add_rich_label(r as *mut BkUi, BK_UI_ROOT, r, &mut id), BK_ERR_HANDLE);
        assert_eq!(bk_ui_wrap_width(h, a, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_is_truncated(null(), a), BK_ERR_NULL);
        bk_rich_text_free(r);
        bk_ui_free(h);
    }
}

#[test]
fn draw_list_indices_font_sets_placeholders_and_focus() {
    let (_, h, _) = build();
    unsafe {
        let lines = layout_lines(h);
        let mut n = 0;
        ok(bk_ui_draw_list(h, null_mut(), 0, &mut n));
        let other = (0..n).find(|i| !lines.contains(i)).unwrap();
        let mut c = 0;
        assert_eq!(bk_ui_draw_layout_glyphs(h, other, null_mut(), 0, &mut c), BK_ERR_INVALID);
        assert!(message().contains("not a BK_UI_DRAW_LAYOUT"));
        assert_eq!(bk_ui_draw_layout_glyphs(h, n, null_mut(), 0, &mut c), BK_ERR_INVALID);
        assert!(message().contains("no command"));
        assert_eq!(bk_ui_draw_layout_decorations(h, n, null_mut(), 0, &mut c), BK_ERR_INVALID);
        let mut s0 = Surface::new(4, 4);
        assert_eq!(via_handle(&mut s0, |h__| bk_ui_draw_layout_to(h, other, h__)), BK_ERR_INVALID);
        assert_eq!(bk_ui_draw_layout_to(h, lines[0], null_mut()), BK_ERR_NULL);
        let g = BkTextGlyph { face: 77, size: 10.0, ..Default::default() };
        let mut info = BkTextGlyphBitmap::default();
        assert_eq!(bk_ui_glyph_bitmap(h, &g, null_mut(), 0, &mut info), BK_ERR_INVALID);

        // The UI's font set: bk_sans and the registered fonts.
        let dejavu = include_bytes!("assets/DejaVuSans.ttf");
        let f = bk_font_load(dejavu.as_ptr(), dejavu.len());
        let mut fid = 0;
        ok(bk_ui_register_font(h, f, &mut fid));
        bk_font_free(f);
        let mut set = null_mut();
        ok(bk_ui_font_set(h, &mut set));
        let mut fams = 0;
        ok(bk_font_set_family_count(set, &mut fams));
        assert_eq!(fams, 2);
        bk_font_set_free(set);
        assert_eq!(bk_ui_font_set(h, null_mut()), BK_ERR_NULL);

        // Placeholders.
        let mut input = 0;
        let (t, l) = s("");
        ok(bk_ui_add_text_input(h, BK_UI_ROOT, t, l, &mut input));
        let (p, pl) = s("Type here");
        ok(bk_ui_set_placeholder(h, input, p, pl));
        let mut buf = [0u8; 32];
        let mut len = 0;
        ok(bk_ui_placeholder(h, input, buf.as_mut_ptr(), buf.len(), &mut len));
        assert_eq!(&buf[..len], b"Type here");
        let mut lab = 0;
        ok(bk_ui_add_label(h, BK_UI_ROOT, t, l, &mut lab));
        assert_eq!(bk_ui_set_placeholder(h, lab, p, pl), BK_ERR_INVALID);
        assert_eq!(bk_ui_placeholder(h, lab, buf.as_mut_ptr(), buf.len(), &mut len), BK_ERR_INVALID);
        assert_eq!(bk_ui_placeholder(h, input, buf.as_mut_ptr(), buf.len(), null_mut()), BK_ERR_NULL);
        let bad = [0xffu8];
        assert_eq!(bk_ui_set_placeholder(h, input, bad.as_ptr() as *const c_char, 1), BK_ERR_INVALID);

        // The window's focus hides the focused field's caret.
        ok(bk_ui_focus(h, input));
        let caret_shown = |h: *mut BkUi| {
            let mut n = 0;
            ok(bk_ui_draw_list(h, null_mut(), 0, &mut n));
            n
        };
        let focused = caret_shown(h);
        ok(bk_ui_set_window_focus(h, 0));
        let unfocused = caret_shown(h);
        ok(bk_ui_set_window_focus(h, 1));
        assert_eq!(unfocused + 1, focused, "the caret's rectangle goes");
        assert_eq!(caret_shown(h), focused);
        assert_eq!(bk_ui_set_window_focus(null_mut(), 1), BK_ERR_NULL);
        bk_ui_free(h);
    }
}

#[test]
fn links_through_c() {
    // 0.36 2b1: a rich label's tagged spans are links; hovering, clicking and the event as in Rust.
    let mut rust = Ui::new(300, 60);
    let mut r = RichText::plain("Read the guide");
    r.push_tagged_span(9..14, Style::new(), 42).unwrap();
    let rl = rust.add_rich_label(rust.root(), &r).unwrap();
    let (x, y, l) = rust
        .draw_list()
        .iter()
        .find_map(|c| match c {
            DrawCmd::Layout { x, y, layout, .. } => Some((*x, *y, layout.clone())),
            _ => None,
        })
        .unwrap();
    let c = l.caret(11, text::Affinity::Downstream);
    let (px, py) = (x + c.x as i32 + 1, y + (c.y + c.h / 2.0) as i32);
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(300, 60, &mut ui));
        let mut rich = null_mut();
        let (t, tl) = s("Read the guide");
        ok(bk_rich_text_new(t, tl, null(), 0, &mut rich));
        ok(bk_rich_text_push_span_tagged(rich, 9, 14, null(), 0, 42));
        let mut label = 0;
        ok(bk_ui_add_rich_label(ui, BK_UI_ROOT, rich, &mut label));
        assert_eq!(label, rl.0);
        let mut n = 0;
        ok(bk_ui_draw_list(ui, null_mut(), 0, &mut n));
        let (mut w, mut tag) = (0u32, 0u64);
        assert_eq!(bk_ui_hovered_link(ui, &mut w, &mut tag), 0);
        assert_eq!(bk_ui_pointer_moved(ui, px, py), 1, "the link takes the pointer");
        assert_eq!(bk_ui_hovered_link(ui, &mut w, &mut tag), 1);
        assert_eq!((w, tag), (label, 42));
        assert_eq!(bk_ui_hovered_link(ui, null_mut(), null_mut()), 1);
        let mut shape = 0;
        ok(bk_ui_cursor(ui, &mut shape));
        assert_eq!(shape, cursor::BK_CURSOR_HAND);
        bk_ui_pointer_button(ui, 1, 1, px, py);
        bk_ui_pointer_button(ui, 1, 0, px, py);
        let mut e = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!((e.widget, e.kind, e.data), (label, BK_UI_EVENT_LINK, 42));
        assert_eq!(bk_ui_hovered_link(null(), &mut w, &mut tag), BK_ERR_NULL);
        // The theme's link colours.
        let mut th = BkUiTheme::default();
        ok(bk_ui_theme(ui, &mut th));
        let d = ui::Theme::default();
        assert_eq!((th.link, th.link_hover), (d.link.to_u32(), d.link_hover.to_u32()));
        assert_eq!((th.find_match, th.find_current), (d.find_match.to_u32(), d.find_current.to_u32()));
        ok(bk_rich_text_free(rich));
        ok(bk_ui_free(ui));
    }
}

fn read_text(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut v = vec![0u8; n];
    ok(f(v.as_mut_ptr(), n, &mut n));
    String::from_utf8(v).unwrap()
}

#[test]
fn find_and_replace_match_rust() {
    let given = "One one\nStone, e\u{301} one";
    let mut r = Ui::new(300, 200);
    let ra = r.add_text_area(r.root(), given).unwrap();
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(300, 200, &mut ui));
        let (mut a, mut label) = (0, 0);
        let (t, tl) = s(given);
        ok(bk_ui_add_text_area(ui, BK_UI_ROOT, t, tl, &mut a));
        ok(bk_ui_add_label(ui, BK_UI_ROOT, t, tl, &mut label));
        let both = |r: &mut Ui| {
            let (mut p, mut q, mut c, mut n) = (0, 0, 9, 9);
            ok(bk_ui_text_selection(ui, a, &mut p, &mut q));
            ok(bk_ui_find_status(ui, a, &mut c, &mut n));
            assert_eq!(Some((p, q)), r.text_selection(ra));
            assert_eq!(Some(ui::FindStatus { current: c, count: n }), r.find_status(ra));
            assert_eq!(read_text(|b, c, n| bk_ui_text(ui, a, b, c, n)), r.text(ra).unwrap());
        };
        for (q, flags) in [("one", 0), ("One", BK_FIND_MATCH_CASE), ("ONE", BK_FIND_WHOLE_WORD), ("É", 0), ("", 0)] {
            let (qp, ql) = s(q);
            ok(bk_ui_set_find(ui, a, qp, ql, flags));
            let o = ui::FindOptions { match_case: flags & 1 != 0, whole_word: flags & 2 != 0 };
            r.set_find(ra, q, o).unwrap();
            let mut flag = 9;
            let f: *mut u32 = &mut flag;
            assert_eq!(read_text(|b, c, n| bk_ui_find_query(ui, a, b, c, n, f)), q);
            assert_eq!(flag, if q.is_empty() { 0 } else { flags });
            both(&mut r);
            for forward in [1, 1, 0] {
                let mut found = 9;
                ok(bk_ui_find_next(ui, a, forward, &mut found));
                assert_eq!(found != 0, r.find_next(ra, forward != 0).unwrap());
                both(&mut r);
            }
            let (wp, wl) = s("two");
            let mut done = 9;
            ok(bk_ui_replace_match(ui, a, wp, wl, &mut done));
            assert_eq!(done != 0, r.replace_match(ra, "two").unwrap());
            both(&mut r);
            let mut n = 9;
            ok(bk_ui_replace_all(ui, a, qp, ql, 0, &mut n));
            assert_eq!(n, r.replace_all(ra, q, false).unwrap());
            both(&mut r);
        }
        let mut n = 0;
        ok(bk_ui_find_next(ui, a, 1, null_mut()));
        ok(bk_ui_find_status(ui, a, null_mut(), null_mut()));
        ok(bk_ui_replace_match(ui, a, t, 1, null_mut()));
        ok(bk_ui_replace_all(ui, a, t, 1, 1, null_mut()));
        ok(bk_ui_find_query(ui, a, null_mut(), 0, &mut n, null_mut()));
        assert_eq!(bk_ui_set_find(ui, a, t, 1, 8), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_find(ui, a, null(), 1, 0), BK_ERR_NULL);
        assert_eq!(bk_ui_find_query(ui, a, null_mut(), 0, null_mut(), null_mut()), BK_ERR_NULL);
        for id in [label, 99] {
            assert_eq!(bk_ui_set_find(ui, id, t, 1, 0), BK_ERR_INVALID);
            assert_eq!(bk_ui_find_query(ui, id, null_mut(), 0, &mut n, null_mut()), BK_ERR_INVALID);
            assert_eq!(bk_ui_find_next(ui, id, 1, null_mut()), BK_ERR_INVALID);
            assert_eq!(bk_ui_find_status(ui, id, null_mut(), null_mut()), BK_ERR_INVALID);
            assert_eq!(bk_ui_replace_match(ui, id, t, 1, null_mut()), BK_ERR_INVALID);
            assert_eq!(bk_ui_replace_all(ui, id, t, 1, 0, null_mut()), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_find_next(null_mut(), a, 1, null_mut()), BK_ERR_NULL);
        ok(bk_ui_free(ui));
    }
}

#[test]
fn find_bar_from_c() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(400, 300, &mut ui));
        let (mut a, mut bar, mut kind) = (0, 0, 0);
        let (t, tl) = s("one two one");
        ok(bk_ui_add_text_area(ui, BK_UI_ROOT, t, tl, &mut a));
        ok(bk_ui_add_find_bar(ui, BK_UI_ROOT, a, &mut bar));
        ok(bk_ui_kind(ui, bar, &mut kind));
        assert_eq!((kind, bk_ui_is_find_bar_open(ui, bar)), (BK_UI_KIND_FIND_BAR, 0));
        ok(bk_ui_set_text_selection(ui, a, 0, 3));
        ok(bk_ui_open_find_bar(ui, bar, 1));
        assert_eq!(bk_ui_is_find_bar_open(ui, bar), 1);
        let mut parts = Vec::new();
        for p in BK_UI_FIND_QUERY..=BK_UI_FIND_REPLACE_ALL {
            let mut w = 0;
            ok(bk_ui_find_bar_part(ui, bar, p, &mut w));
            assert!(w > bar && !parts.contains(&w));
            parts.push(w);
        }
        let texts: Vec<String> = parts.iter().map(|&w| read_text(|b, c, n| bk_ui_text(ui, w, b, c, n))).collect();
        assert_eq!(
            texts,
            ["one", "1 / 2", "<", ">", "×", "Match case", "Whole word", "In selection", "", "Replace", "Replace all"]
        );
        // Enter replaces with the new text (none): what the bar does queues Changed on the area alone.
        ok(bk_ui_focus(ui, parts[BK_UI_FIND_REPLACEMENT as usize]));
        assert_eq!(bk_ui_key(ui, keys::BK_K_RETURN, 1, 0), 1);
        let mut e = BkUiEvent::default();
        assert_eq!((bk_ui_poll(ui, &mut e), e.widget, e.kind), (1, a, BK_UI_EVENT_CHANGED));
        assert_eq!(bk_ui_poll(ui, &mut e), 0);
        assert_eq!(read_text(|b, c, n| bk_ui_text(ui, a, b, c, n)), " two one");
        ok(bk_ui_close_find_bar(ui, bar));
        assert_eq!(bk_ui_is_find_bar_open(ui, bar), 0);
        let mut w = 0;
        assert_eq!(bk_ui_add_find_bar(ui, BK_UI_ROOT, a, &mut w), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_find_bar(ui, BK_UI_ROOT, bar, &mut w), BK_ERR_INVALID);
        assert_eq!(bk_ui_open_find_bar(ui, a, 0), BK_ERR_INVALID);
        assert_eq!(bk_ui_close_find_bar(ui, 99), BK_ERR_INVALID);
        assert_eq!(bk_ui_is_find_bar_open(ui, a), BK_ERR_INVALID);
        assert_eq!(bk_ui_find_bar_part(ui, bar, 11, &mut w), BK_ERR_INVALID);
        assert_eq!(bk_ui_find_bar_part(ui, a, 0, &mut w), BK_ERR_INVALID);
        assert_eq!(bk_ui_find_bar_part(ui, bar, 0, null_mut()), BK_ERR_NULL);
        ok(bk_ui_free(ui));
    }
}
