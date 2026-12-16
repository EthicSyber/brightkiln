//! Links in rich labels (0.36 2b1): tagged spans drawn in the theme's link colours, hovered with the hand cursor,
//! opened by a click or by Enter with the keyboard focus, which Tab walks link by link.

use brightkiln::actions::Mods;
use brightkiln::cursor::CursorShape;
use brightkiln::keys::{BK_K_RETURN, BK_K_SPACE, BK_K_TAB};
use brightkiln::text::{Affinity, Layout, RichText, Style};
use brightkiln::ui::{DrawCmd, Size, TextOverflow, Ui, UiEventKind, WidgetId};
use brightkiln::{Color, Rect};
use std::sync::Arc;

/// "Read the guide or the FAQ." with links on "guide" (tag 10) and "FAQ" (tag 20).
fn linked() -> RichText {
    let mut r = RichText::plain("Read the guide or the FAQ.");
    r.push_tagged_span(9..14, Style::new(), 10).unwrap();
    r.push_tagged_span(22..25, Style::new(), 20).unwrap();
    r
}

/// The label's layout and where it was drawn.
fn drawn(ui: &mut Ui) -> (i32, i32, Arc<Layout>) {
    ui.draw_list()
        .iter()
        .find_map(|c| match c {
            DrawCmd::Layout { x, y, layout, .. } => Some((*x, *y, layout.clone())),
            _ => None,
        })
        .expect("a laid-out label")
}

/// A window pixel inside the cluster at byte `at` of the drawn label.
fn point(ui: &mut Ui, at: usize) -> (i32, i32) {
    let (x, y, l) = drawn(ui);
    let c = l.caret(at, Affinity::Downstream);
    (x + c.x as i32 + 1, y + (c.y + c.h / 2.0) as i32)
}

/// The colour the glyph of the cluster at byte `at` is drawn in.
fn glyph_color(ui: &mut Ui, at: usize) -> [f32; 4] {
    let (_, _, l) = drawn(ui);
    l.glyphs().iter().find(|g| g.cluster == at).expect("a glyph").color
}

fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0)
}

fn click(ui: &mut Ui, (x, y): (i32, i32)) {
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn events(ui: &mut Ui) -> Vec<UiEventKind> {
    std::iter::from_fn(|| ui.poll()).map(|e| e.kind).collect()
}

fn setup() -> (Ui, WidgetId) {
    let mut ui = Ui::new(400, 100);
    let label = ui.add_rich_label(ui.root(), &linked()).unwrap();
    ui.draw_list();
    (ui, label)
}

#[test]
fn links_hover_and_open_with_a_click() {
    let (mut ui, label) = setup();
    let theme = *ui.theme();
    assert_eq!(glyph_color(&mut ui, 10), rgba(theme.link), "links take the theme's link colour");
    assert_ne!(glyph_color(&mut ui, 1), rgba(theme.link), "the rest keeps the label's");
    let on_guide = point(&mut ui, 10);
    ui.pointer_moved(on_guide.0, on_guide.1);
    assert_eq!(ui.hovered_link(), Some((label, 10)));
    assert_eq!(ui.cursor(), CursorShape::Hand);
    assert_eq!(glyph_color(&mut ui, 10), rgba(theme.link_hover), "the hovered link");
    assert_eq!(glyph_color(&mut ui, 23), rgba(theme.link), "the other link");
    let off = point(&mut ui, 1);
    ui.pointer_moved(off.0, off.1);
    assert_eq!((ui.hovered_link(), ui.cursor()), (None, CursorShape::Arrow));
    assert_eq!(glyph_color(&mut ui, 10), rgba(theme.link));

    let faq = point(&mut ui, 23);
    click(&mut ui, faq);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 20 }]);
    assert_eq!(ui.focused(), Some(label), "the click gave the label the focus");
    // Pressed on one link and released on another (or off the links): nothing opens.
    let (a, b) = (point(&mut ui, 10), point(&mut ui, 23));
    ui.pointer_moved(a.0, a.1);
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_moved(b.0, b.1);
    ui.pointer_button(1, false, b.0, b.1);
    ui.pointer_button(1, true, a.0, a.1);
    ui.pointer_moved(off.0, off.1);
    ui.pointer_button(1, false, off.0, off.1);
    assert_eq!(events(&mut ui), []);
    // A click on the label's plain text does nothing (the label does not catch the pointer there).
    click(&mut ui, off);
    assert_eq!(events(&mut ui), []);
}

#[test]
fn a_link_s_own_colour_wins() {
    let mut r = linked();
    r.push_tagged_span(0..4, Style::new().color([1.0, 0.0, 0.0, 1.0]), 30).unwrap();
    let mut ui = Ui::new(400, 100);
    ui.add_rich_label(ui.root(), &r).unwrap();
    assert_eq!(glyph_color(&mut ui, 1), [1.0, 0.0, 0.0, 1.0]);
    let p = point(&mut ui, 1);
    ui.pointer_moved(p.0, p.1);
    assert_eq!(glyph_color(&mut ui, 1), [1.0, 0.0, 0.0, 1.0], "hovered too");
}

#[test]
fn tab_walks_the_links_and_enter_opens_one() {
    let mut ui = Ui::new(400, 200);
    let before = ui.add_button(ui.root(), "Before").unwrap();
    let label = ui.add_rich_label(ui.root(), &linked()).unwrap();
    let after = ui.add_button(ui.root(), "After").unwrap();
    let plain = ui.add_label(ui.root(), "no links").unwrap();
    ui.draw_list();
    ui.focus(before).unwrap();
    let tab = |ui: &mut Ui, mods| {
        ui.key(BK_K_TAB, true, mods);
        ui.key(BK_K_TAB, false, mods);
    };
    tab(&mut ui, Mods::NONE);
    assert_eq!(ui.focused(), Some(label));
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 10 }]);
    // The focus ring goes around the focused link, not the whole label.
    let ring = |ui: &mut Ui| {
        let focus = ui.theme().focus;
        ui.draw_list().iter().find_map(|c| match c {
            DrawCmd::RectOutline { rect, color, .. } if *color == focus => Some(*rect),
            _ => None,
        })
    };
    let (x, _, l) = drawn(&mut ui);
    let r1: Rect = ring(&mut ui).unwrap();
    assert!((r1.x - (x + l.caret(9, Affinity::Downstream).x as i32)).abs() <= 2, "{r1:?}");
    assert!(r1.w < ui.rect(label).unwrap().w / 2);
    tab(&mut ui, Mods::NONE);
    assert_eq!(ui.focused(), Some(label), "the second link");
    let r2 = ring(&mut ui).unwrap();
    assert!(r2.x > r1.x);
    ui.key(BK_K_SPACE, true, Mods::NONE);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 20 }]);
    tab(&mut ui, Mods::NONE);
    assert_eq!(ui.focused(), Some(after));
    tab(&mut ui, Mods::SHIFT);
    assert_eq!(ui.focused(), Some(label));
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 20 }], "back in: the last link");
    tab(&mut ui, Mods::SHIFT);
    tab(&mut ui, Mods::SHIFT);
    assert_eq!(ui.focused(), Some(before));
    assert!(ui.focus(plain).is_err(), "a label without links takes no focus");
    ui.focus(label).unwrap();
    ui.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 10 }], "focus from code: the first link");
}

#[test]
fn disabled_and_plain_labels_have_no_links() {
    let (mut ui, label) = setup();
    ui.set_enabled(label, false).unwrap();
    ui.draw_list();
    let p = point(&mut ui, 10);
    ui.pointer_moved(p.0, p.1);
    assert_eq!(ui.hovered_link(), None);
    click(&mut ui, p);
    assert_eq!(events(&mut ui), []);
    assert!(ui.focus(label).is_err());
    ui.set_enabled(label, true).unwrap();
    ui.set_text(label, "plain now").unwrap();
    ui.draw_list();
    ui.pointer_moved(p.0, p.1);
    assert_eq!(ui.hovered_link(), None);
}

#[test]
fn links_survive_wrapping_and_an_ellipsis() {
    let mut ui = Ui::new(400, 200);
    let mut r = RichText::plain("first line\nsee the link here and more text that is cut off");
    r.push_tagged_span(19..23, Style::new(), 5).unwrap();
    r.push_tagged_span(45..48, Style::new(), 6).unwrap(); // "cut": past the ellipsis
    let label = ui.add_rich_label(ui.root(), &r).unwrap();
    ui.set_size(label, Size::Fixed(150.0), Size::Fit).unwrap();
    ui.set_text_overflow(label, TextOverflow::Ellipsis).unwrap();
    let next = ui.add_button(ui.root(), "Next").unwrap();
    ui.draw_list();
    let (x, y, l) = drawn(&mut ui);
    let at = l.text().find("link").unwrap();
    let c = l.caret(at + 1, Affinity::Downstream);
    let p = (x + c.x as i32 + 1, y + (c.y + c.h / 2.0) as i32);
    ui.pointer_moved(p.0, p.1);
    assert_eq!(ui.hovered_link(), Some((label, 5)), "{:?}", l.text());
    click(&mut ui, p);
    assert_eq!(events(&mut ui), [UiEventKind::LinkActivated { tag: 5 }]);
    // Only the link that shows takes the focus: Tab leaves after it.
    assert!(!l.text().contains("cut"), "{:?}", l.text());
    ui.key(BK_K_TAB, true, Mods::NONE);
    assert_eq!(ui.focused(), Some(next));
}
