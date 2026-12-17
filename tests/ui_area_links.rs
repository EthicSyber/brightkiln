//! Links in rich text areas and the clipboard (0.36 2b2b): tagged runs drawn in the theme's link colours, reported
//! by `hovered_link`, opened by Ctrl+click (Command on a Mac) or Ctrl+Enter with the caret in one, the hand cursor
//! only while the modifier is held; copy and paste carrying styles and links between rich areas.

use brightkiln::actions::Mods;
use brightkiln::cursor::CursorShape;
use brightkiln::keys::{BK_K_C, BK_K_RETURN, BK_K_V, BK_K_X};
use brightkiln::text::{Affinity, FontWeight, Layout, RichText, Style};
use brightkiln::ui::{Clipboard, DrawCmd, Platform, Size, Ui, UiEventKind, WidgetId};
use brightkiln::Color;
use std::sync::{Arc, Mutex};

/// "See the guide now" with a link on "guide" (tag 5) and "now" bold.
fn linked() -> RichText {
    let mut r = RichText::plain("See the guide now");
    r.push_tagged_span(8..13, Style::new(), 5).unwrap();
    r.push_span(14..17, Style::new().weight(FontWeight::bold())).unwrap();
    r
}

fn setup(platform: Platform) -> (Ui, WidgetId) {
    let mut ui = Ui::new(400, 200);
    ui.set_platform(platform);
    let a = ui.add_rich_text_area(ui.root(), &linked()).unwrap();
    ui.set_size(a, Size::Fixed(300.0), Size::Fixed(100.0)).unwrap();
    ui.draw_list();
    (ui, a)
}

/// The area's (first) line as drawn: its layout and where.
fn drawn(ui: &mut Ui) -> (i32, i32, Arc<Layout>) {
    ui.draw_list()
        .iter()
        .find_map(|c| match c {
            DrawCmd::Layout { x, y, layout, .. } => Some((*x, *y, layout.clone())),
            _ => None,
        })
        .expect("a laid-out line")
}

/// A window pixel inside the cluster at byte `at`.
fn point(ui: &mut Ui, at: usize) -> (i32, i32) {
    let (x, y, l) = drawn(ui);
    let c = l.caret(at, Affinity::Downstream);
    (x + c.x as i32 + 1, y + (c.y + c.h / 2.0) as i32)
}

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

/// Tell the UI which modifiers are held (a key going up with them).
fn hold(ui: &mut Ui, mods: Mods) {
    ui.key(brightkiln::keys::BK_K_LCTRL, mods != Mods::NONE, mods);
}

#[test]
fn area_links_show_hover_and_open_with_the_modifier() {
    for (platform, held) in [(Platform::Other, Mods::CTRL), (Platform::Mac, Mods::SUPER)] {
        let (mut ui, a) = setup(platform);
        let theme = *ui.theme();
        assert_eq!(glyph_color(&mut ui, 9), rgba(theme.link), "a link takes the theme's link colour");
        assert_ne!(glyph_color(&mut ui, 1), rgba(theme.link));
        let on = point(&mut ui, 9);
        ui.pointer_moved(on.0, on.1);
        // Reported, but no hand and no hover colour until the modifier is held.
        assert_eq!(ui.hovered_link(), Some((a, 5)));
        assert_eq!(ui.cursor(), CursorShape::Text);
        assert_eq!(glyph_color(&mut ui, 9), rgba(theme.link));
        hold(&mut ui, held);
        assert_eq!(ui.cursor(), CursorShape::Hand);
        assert_eq!(glyph_color(&mut ui, 9), rgba(theme.link_hover));
        // A click with it held opens the link and leaves the caret.
        let caret = ui.caret(a);
        click(&mut ui, on);
        assert_eq!(events(&mut ui), vec![UiEventKind::LinkActivated { tag: 5 }]);
        assert_eq!(ui.caret(a), caret);
        // Without it, a click places the caret there.
        hold(&mut ui, Mods::NONE);
        assert_eq!(ui.cursor(), CursorShape::Text);
        click(&mut ui, on);
        assert!(events(&mut ui).iter().all(|e| !matches!(e, UiEventKind::LinkActivated { .. })));
        assert!(matches!(ui.caret(a), Some(9 | 10)));
        // Off the link: none.
        let off = point(&mut ui, 1);
        ui.pointer_moved(off.0, off.1);
        assert_eq!(ui.hovered_link(), None);
        ui.check_text_field(a).unwrap();
    }
}

#[test]
fn ctrl_enter_opens_the_link_at_the_caret() {
    let (mut ui, a) = setup(Platform::Other);
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 10, 10).unwrap();
    ui.key(BK_K_RETURN, true, Mods::CTRL);
    assert_eq!(events(&mut ui), vec![UiEventKind::LinkActivated { tag: 5 }]);
    ui.set_text_selection(a, 8, 8).unwrap(); // at its start: inside
    ui.key(BK_K_RETURN, true, Mods::CTRL);
    assert_eq!(events(&mut ui), vec![UiEventKind::LinkActivated { tag: 5 }]);
    for (s, e) in [(13, 13), (2, 2), (9, 11)] {
        // At its end, outside it, or with a selection: the area's own Ctrl+Enter.
        ui.set_text_selection(a, s, e).unwrap();
        ui.key(BK_K_RETURN, true, Mods::CTRL);
        assert_eq!(events(&mut ui), vec![UiEventKind::Submitted], "{s}..{e}");
    }
    assert_eq!(ui.text(a), Some("See the guide now"));
}

struct Board(Arc<Mutex<String>>);

impl Clipboard for Board {
    fn get(&mut self) -> Option<String> {
        Some(self.0.lock().unwrap().clone())
    }
    fn set(&mut self, text: &str) {
        *self.0.lock().unwrap() = text.to_string();
    }
}

#[test]
fn copy_and_paste_carry_styles_and_links_between_rich_areas() {
    let (mut ui, a) = setup(Platform::Other);
    let board = Arc::new(Mutex::new(String::new()));
    ui.set_clipboard(Box::new(Board(board.clone())));
    let b = ui.add_rich_text_area(ui.root(), &RichText::plain("> ")).unwrap();
    let plain = ui.add_text_area(ui.root(), "> ").unwrap();
    // Copy "guide now" (a link, a space, bold).
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 8, 17).unwrap();
    ui.key(BK_K_C, true, Mods::CTRL);
    assert_eq!(*board.lock().unwrap(), "guide now");
    // Into another rich area: styles and the link come along.
    ui.focus(b).unwrap();
    ui.set_text_selection(b, 2, 2).unwrap();
    ui.key(BK_K_V, true, Mods::CTRL);
    let r = ui.rich_text(b).unwrap();
    assert_eq!(r.text(), "> guide now");
    assert_eq!(r.tagged_spans().iter().map(|t| (t.range.clone(), t.tag)).collect::<Vec<_>>(), vec![(2..7, 5)]);
    assert_eq!(ui.text_style_at(b, 8, 11).unwrap().font_weight, Some(FontWeight::Absolute(700.0)));
    // Ctrl+Shift+V: plain, styled as typed text there.
    ui.key(BK_K_V, true, Mods::CTRL | Mods::SHIFT);
    assert_eq!(ui.text(b), Some("> guide nowguide now"));
    assert_eq!(ui.text_style_at(b, 11, 20).unwrap().font_weight, Some(FontWeight::Absolute(700.0)), "after bold");
    assert_eq!(ui.rich_text(b).unwrap().tagged_spans().len(), 1, "no link");
    // Into a plain area: plain.
    ui.focus(plain).unwrap();
    ui.set_text_selection(plain, 2, 2).unwrap();
    ui.key(BK_K_V, true, Mods::CTRL);
    assert_eq!((ui.text(plain), ui.rich_text(plain).is_none()), (Some("> guide now"), true));
    // Something else on the clipboard (copied elsewhere): plain.
    *board.lock().unwrap() = "guide nox".to_string();
    ui.focus(b).unwrap();
    ui.set_text_selection(b, 0, 0).unwrap();
    ui.key(BK_K_V, true, Mods::CTRL);
    assert_eq!(ui.rich_text(b).unwrap().tagged_spans()[0].range, 11..16, "the old link moved, no new one");
    // Cut keeps the runs too; undoing the paste takes them back.
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 0, 4).unwrap();
    ui.key(BK_K_X, true, Mods::CTRL);
    ui.set_text_selection(a, 9, 9).unwrap();
    ui.key(BK_K_V, true, Mods::CTRL);
    assert_eq!(ui.text(a), Some("the guideSee  now"));
    assert_eq!(
        ui.text_style_at(a, 9, 13).unwrap().font_weight,
        Some(FontWeight::Absolute(400.0)),
        "\"See \" was plain"
    );
    ui.undo(a).unwrap();
    assert_eq!(ui.text(a), Some("the guide now"));
    // A plain area's copy pastes plain into a rich one.
    ui.focus(plain).unwrap();
    ui.set_text_selection(plain, 0, 2).unwrap();
    ui.key(BK_K_C, true, Mods::CTRL);
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 5, 5).unwrap(); // inside the link
    ui.key(BK_K_V, true, Mods::CTRL);
    assert_eq!(ui.rich_text(a).unwrap().tagged_spans()[0].range, 4..11, "typed inside a link: part of it");
    for w in [a, b, plain] {
        ui.check_text_field(w).unwrap();
    }
}
