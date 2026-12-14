//! Labels on the text engine (0.35).

use super::*;
use crate::text::{Align, FontWeight, RichText, Style};

const LONG: &str = "The quick brown fox jumps over the lazy dog and keeps running far away";

/// The draw list's laid-out text commands: (lines drawn, the text of those lines).
fn layouts(ui: &mut Ui) -> Vec<(std::ops::Range<usize>, Vec<String>)> {
    ui.draw_list()
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Layout { layout, lines, .. } => Some((
                lines.clone(),
                layout.lines()[lines.clone()].iter().map(|l| layout.text()[l.range.clone()].to_string()).collect(),
            )),
            _ => None,
        })
        .collect()
}

fn texts(ui: &mut Ui) -> Vec<DrawCmd> {
    ui.draw_list().iter().filter(|c| matches!(c, DrawCmd::Text { .. })).cloned().collect()
}

#[test]
fn plain_labels_still_draw_as_text() {
    let mut ui = Ui::new(300, 100);
    let a = ui.add_label(ui.root(), "Plain").unwrap();
    assert!(layouts(&mut ui).is_empty());
    assert_eq!(texts(&mut ui).len(), 1);
    // Alignment alone keeps it plain text, moved within its box.
    ui.set_size(a, Size::Fixed(200.0), Size::Fit).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    let left = match texts(&mut ui)[0] {
        DrawCmd::Text { x, .. } => x,
        _ => unreachable!(),
    };
    ui.set_text_align(a, Align::End).unwrap();
    let tw = ui.fonts[0].measure("Plain", ui.theme.label.text_px).0;
    match texts(&mut ui)[0] {
        DrawCmd::Text { x, .. } => assert_eq!(x, left + 200 - tw),
        _ => unreachable!(),
    }
    ui.set_text_align(a, Align::Center).unwrap();
    match texts(&mut ui)[0] {
        DrawCmd::Text { x, .. } => assert_eq!(x, left + (200 - tw) / 2),
        _ => unreachable!(),
    }
    assert!(layouts(&mut ui).is_empty() && !ui.is_truncated(a));
    assert_eq!(ui.text_align(a), Some(Align::Center));
}

#[test]
fn fixed_width_labels_wrap() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_label(ui.root(), LONG).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_wrap_width(a, Some(120.0)).unwrap();
    assert_eq!((ui.wrap(a), ui.wrap_width(a)), (Some(true), Some(120.0)));
    let l = layouts(&mut ui);
    assert_eq!(l.len(), 1);
    let (lines, text) = &l[0];
    assert!(lines.len() >= 3, "{text:?}");
    assert_eq!(text.concat(), LONG);
    // The box: the wrap width, and as many of `Font`'s whole-pixel lines as there are lines.
    let lh = ui.fonts[0].measure("", ui.theme.label.text_px).1;
    let r = ui.rect(a).unwrap();
    assert_eq!((r.w, r.h), (120, lh * lines.len() as i32));
    assert!(!ui.is_truncated(a));
    assert!(ui.set_wrap_width(a, Some(0.0)).is_err());
    ui.set_wrap_width(a, None).unwrap();
    assert!(layouts(&mut ui).is_empty(), "plain again");
    assert_eq!(ui.set_wrap_width(ui.root(), Some(10.0)), Err(UiError::WrongKind));
}

#[test]
fn height_for_width_follows_the_box() {
    let mut ui = Ui::new(600, 400);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fixed(300.0), Size::Fit).unwrap();
    ui.set_padding(col, Some(Edges::ZERO)).unwrap();
    let a = ui.add_label(col, LONG).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_wrap(a, true).unwrap();
    let below = ui.add_label(col, "below").unwrap();
    ui.layout();
    let lh = ui.fonts[0].measure("", ui.theme.label.text_px).1;
    let rows = |ui: &mut Ui| layouts(ui)[0].0.len() as i32;
    let n = rows(&mut ui);
    assert_eq!(ui.rect(a).unwrap().h, n * lh);
    assert_eq!(ui.rect(below).unwrap().y, n * lh, "the next widget sits under every line");
    ui.set_size(col, Size::Fixed(120.0), Size::Fit).unwrap();
    ui.layout();
    let m = rows(&mut ui);
    assert!(m > n);
    assert_eq!(ui.rect(a).unwrap().h, m * lh);
    assert_eq!(ui.rect(below).unwrap().y, m * lh);
    for (_, t) in layouts(&mut ui) {
        assert!(t.iter().all(|l| ui.fonts[0].measure(l.trim_end(), ui.theme.label.text_px).0 <= 120));
    }
}

#[test]
fn height_for_width_in_a_resizable_panel() {
    let mut ui = Ui::new(500, 300);
    let split = ui.add_split(ui.root(), Orientation::Horizontal).unwrap();
    ui.set_size(split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let left = ui.add_column(split).unwrap();
    let right = ui.add_column(split).unwrap();
    let a = ui.add_label(left, LONG).unwrap();
    ui.set_wrap(a, true).unwrap();
    let _ = ui.add_label(right, "other pane").unwrap();
    ui.layout();
    let h1 = ui.rect(a).unwrap().h;
    ui.set_pane_weight(left, 0.25).unwrap();
    ui.layout();
    let h2 = ui.rect(a).unwrap().h;
    assert!(h2 > h1, "{h1} {h2}");
    ui.set_pane_weight(left, 4.0).unwrap();
    ui.layout();
    assert!(ui.rect(a).unwrap().h <= h1);
    assert!(ui.rect(a).unwrap().w <= ui.rect(left).unwrap().w);
}

#[test]
fn ellipsis_cuts_at_a_cluster_boundary() {
    let mut ui = Ui::new(400, 100);
    let a = ui.add_label(ui.root(), "A long single line of label text").unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_size(a, Size::Fixed(100.0), Size::Fit).unwrap();
    ui.layout();
    ui.draw_list();
    assert!(ui.is_truncated(a), "clipped");
    ui.set_text_overflow(a, TextOverflow::Ellipsis).unwrap();
    let l = layouts(&mut ui);
    let t = &l[0].1[0];
    // bk_sans's U+2026 (three bytes of UTF-8, as three full stops were before bk_sans had it).
    assert!(t.ends_with('\u{2026}') && t.len() < 32, "{t}");
    assert!(!t[..t.len() - 3].ends_with(' '), "no space before the ellipsis");
    let w = ui.fonts[0].measure(t, ui.theme.label.text_px).0;
    assert!(w <= 100, "{w}");
    assert!(ui.is_truncated(a));
    // A label that fits needs no ellipsis, and stays plain text.
    ui.set_text(a, "Short").unwrap();
    assert!(layouts(&mut ui).is_empty() || layouts(&mut ui)[0].1[0] == "Short");
    assert!(!ui.is_truncated(a));
    // Combining marks stay with their letter.
    ui.set_text(
        a,
        "e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}",
    )
    .unwrap();
    ui.set_size(a, Size::Fixed(40.0), Size::Fit).unwrap();
    let l = layouts(&mut ui);
    let t = &l[0].1[0];
    let body = &t[..t.len() - 3];
    assert!(body.is_empty() || body.ends_with('\u{301}'), "{t:?}");
}

#[test]
fn line_limits() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_label(ui.root(), LONG).unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_wrap_width(a, Some(100.0)).unwrap();
    ui.set_max_lines(a, Some(2)).unwrap();
    assert_eq!(ui.max_lines(a), Some(2));
    let lh = ui.fonts[0].measure("", ui.theme.label.text_px).1;
    let l = layouts(&mut ui);
    assert_eq!(l[0].0, 0..2);
    assert_eq!(ui.rect(a).unwrap().h, 2 * lh);
    assert!(ui.is_truncated(a));
    ui.set_text_overflow(a, TextOverflow::Ellipsis).unwrap();
    let l = layouts(&mut ui);
    assert_eq!(l[0].0, 0..2);
    assert!(l[0].1[1].ends_with('\u{2026}'), "{:?}", l[0].1);
    assert!(l[0].1[0].starts_with("The quick"));
    assert!(ui.set_max_lines(a, Some(0)).is_err());
    // Enough lines: nothing cut.
    ui.set_max_lines(a, Some(50)).unwrap();
    let l = layouts(&mut ui);
    assert_eq!(l[0].1.concat(), LONG);
    assert!(!ui.is_truncated(a));
    // Hard line breaks count as lines too.
    let b = ui.add_label(ui.root(), "one\ntwo\nthree").unwrap();
    ui.set_max_lines(b, Some(2)).unwrap();
    ui.set_text_overflow(b, TextOverflow::Ellipsis).unwrap();
    ui.layout();
    let l = layouts(&mut ui);
    let last = l.last().unwrap();
    assert_eq!(last.1, vec!["one\n".to_string(), "two\u{2026}".to_string()]);
}

#[test]
fn rich_labels_keep_their_colours() {
    let mut ui = Ui::new(200, 60);
    let mut rich = RichText::plain("Red and plain");
    rich.push_span(0..3, Style::new().color([1.0, 0.0, 0.0, 1.0]).weight(FontWeight::bold())).unwrap();
    let a = ui.add_rich_label(ui.root(), &rich).unwrap();
    assert_eq!(ui.text(a), Some("Red and plain"));
    assert_eq!(ui.rich_text(a).map(|r| r.spans().len()), Some(1));
    let mut s = Surface::new(200, 60);
    s.fill(Color::new(255, 255, 255, 255));
    ui.draw(&mut s);
    let theme = ui.theme.label.normal.text;
    let px: Vec<Color> = (0..60).flat_map(|y| (0..200).map(move |x| (x, y))).filter_map(|(x, y)| s.get(x, y)).collect();
    assert!(px.iter().any(|c| c.r > 200 && c.g < 60 && c.b < 60), "the span's red");
    assert!(px.iter().any(|c| (c.r, c.g, c.b) == (theme.r, theme.g, theme.b)), "the theme's colour");
    ui.set_text(a, "plain").unwrap();
    assert_eq!(ui.rich_text(a), None);
    assert!(layouts(&mut ui).is_empty());
    ui.set_rich_text(a, &rich).unwrap();
    assert_eq!(ui.text(a), Some("Red and plain"));
    assert_eq!(layouts(&mut ui).len(), 1);
    assert_eq!(ui.set_rich_text(ui.root(), &rich), Err(UiError::WrongKind));
}

#[test]
fn registered_fonts_join_the_set() {
    let mut ui = Ui::new(200, 60);
    let f = ui.register_font(crate::text::Font::builtin()).unwrap();
    assert!(ui.font_set().families().contains(&"bk-ui-font-2"));
    let a = ui.add_label(ui.root(), LONG).unwrap();
    ui.set_font(a, f).unwrap();
    ui.set_wrap_width(a, Some(80.0)).unwrap();
    let cmds = ui.draw_list().to_vec();
    let layout = cmds
        .iter()
        .find_map(|c| match c {
            DrawCmd::Layout { layout, .. } => Some(layout.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(label::layout_font_num(&layout), (2, ui.theme.label.text_px));
    assert_eq!(label::layout_font(&layout), (Some(f), ui.theme.label.text_px));
    let fid = layout.glyphs()[0].face_id;
    assert_eq!(ui.font_set().family_of(fid), "bk-ui-font-2");
}

#[test]
fn layouts_are_kept_between_frames_and_animate() {
    let mut ui = Ui::new(300, 200);
    let a = ui.add_label(ui.root(), LONG).unwrap();
    ui.set_wrap_width(a, Some(90.0)).unwrap();
    let first = ui.draw_list().to_vec();
    ui.set_viewport(300, 200);
    let second = ui.draw_list().to_vec();
    assert_eq!(first, second, "the same Arc, so equal");
    let mut s1 = Surface::new(300, 200);
    let mut s2 = Surface::new(300, 200);
    ui.draw(&mut s1);
    for c in &second {
        c.draw_layout(ui.font_set(), &mut s2);
    }
    assert_eq!(s1.as_bytes(), s2.as_bytes(), "only the label draws");
    // A fade reaches laid-out text.
    ui.animate(a, Anim::opacity(0.0, 1.0).ease(Ease::Linear)).unwrap();
    let _ = ui.step(0.5);
    let faded = ui.draw_list().iter().find_map(|c| match c {
        DrawCmd::Layout { color, .. } => Some(color.a),
        _ => None,
    });
    assert!(faded.is_some_and(|a| a > 0 && a < 255), "{faded:?}");
}

#[test]
fn unwrapped_aligned_lines_sit_in_the_box() {
    let mut ui = Ui::new(400, 200);
    let a = ui.add_label(ui.root(), "short\na longer line").unwrap();
    ui.set_padding(a, Some(Edges::ZERO)).unwrap();
    ui.set_size(a, Size::Fixed(300.0), Size::Fit).unwrap();
    ui.set_text_align(a, Align::Center).unwrap();
    ui.set_max_lines(a, Some(5)).unwrap(); // a layout, not plain text
    let cmds = ui.draw_list().to_vec();
    let DrawCmd::Layout { layout, .. } = cmds.iter().find(|c| matches!(c, DrawCmd::Layout { .. })).unwrap() else {
        unreachable!()
    };
    for l in layout.lines() {
        let mid = l.x + l.width / 2.0;
        assert!((mid - 150.0).abs() < 1.0, "{mid}");
    }
}
