//! The editor app's Text dialog (0.36): a text layer's styled text shown, styled by its controls and keys, and given
//! back; fonts, colours, the find bar, undo, and what it leaves behind.

use brightkiln::actions::Mods;
use brightkiln::editor::{App, AppOptions, DocId};
use brightkiln::imaging::doc::{Content, Document, Layer, LayerId, TextFont, TextLayer, TextLayerFont};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::*;
use brightkiln::text::{Family, FontSize, FontStyle, FontWeight, RichText, Style};
use brightkiln::ui::{Platform, WidgetId};

struct Rig {
    a: App,
    id: DocId,
    t: f64,
}

fn css(s: &str) -> Style {
    Style::from_css(s).unwrap()
}

fn dejavu() -> TextFont {
    let p = format!("{}/tests/assets/DejaVuSans.ttf", env!("CARGO_MANIFEST_DIR"));
    TextFont::from_bytes(&std::fs::read(p).unwrap(), 0).unwrap()
}

impl Rig {
    /// A white 300 x 200 document with the text layers given at (10, 10), (10, 80), ..., the text tool in hand.
    fn new(texts: Vec<TextLayer>) -> Rig {
        Rig::with(texts, 1.0, Depth::U8)
    }

    fn with(texts: Vec<TextLayer>, scale: f32, depth: Depth) -> Rig {
        let mut a = App::new(AppOptions {
            width: (1280.0 * scale) as u32,
            height: (800.0 * scale) as u32,
            scale,
            platform: Platform::Other,
            threads: 2,
            system_places: Some(Vec::new()),
            ..Default::default()
        })
        .unwrap();
        let mut d = Document::new(300, 200, depth).unwrap();
        let mut paper = Raster::new(300, 200, PixelFormat::RGBA8).unwrap();
        paper.fill([1.0; 4]);
        d.push(Layer::pixels("paper", paper)).unwrap();
        for (i, mut t) in texts.into_iter().enumerate() {
            t.placement = Affine::translate(10.0, 10.0 + 70.0 * i as f64);
            d.push(Layer::text(&format!("text {i}"), t)).unwrap();
        }
        if depth == Depth::U16 {
            d.set_depth(depth).unwrap();
        }
        let id = a.add_document(d, "doc").unwrap();
        let mut r = Rig { a, id, t: 0.0 };
        r.frames(3);
        assert!(r.a.run_command("tool.text").unwrap());
        r.frames(1);
        r
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.t += 0.5;
            self.a.frame(self.t);
        }
    }

    fn click_at(&mut self, x: i32, y: i32) {
        self.a.pointer_moved(x, y);
        self.a.pointer_button(1, true, x, y);
        self.a.pointer_button(1, false, x, y);
        self.frames(1);
    }

    /// Clicks a canvas point with the text tool.
    fn ask(&mut self, x: f64, y: f64) {
        let (x, y) = self.a.canvas_to_window(self.id, x, y).unwrap();
        self.click_at(x, y);
        self.frames(1);
    }

    fn w(&self, name: &str) -> WidgetId {
        self.a.widget_named(name).unwrap_or_else(|| panic!("no widget {name}"))
    }

    fn click(&mut self, name: &str) {
        let r = self.a.ui().rect(self.w(name)).unwrap_or_else(|| panic!("{name} not laid out"));
        self.click_at(r.x + r.w / 2, r.y + r.h / 2);
    }

    fn select(&mut self, a: usize, b: usize) {
        let t = self.w("dialog.text");
        self.a.ui_mut().set_text_selection(t, a, b).unwrap();
        self.frames(1);
    }

    fn key(&mut self, k: i32, m: Mods) {
        self.a.key(k, true, false, m);
        self.a.key(k, false, false, m);
        self.frames(1);
    }

    fn answer(&mut self, result: u32) {
        let d = self.w("dialog.dialog");
        self.a.ui_mut().close_dialog(d, result).unwrap();
        self.frames(2);
    }

    fn size(&mut self, v: &str) {
        self.click("dialog.size");
        self.key(BK_K_A, Mods::CTRL);
        self.a.type_text(v);
        self.frames(1);
    }

    fn text_of(&self, name: &str) -> String {
        self.a.ui().text(self.w(name)).unwrap().to_string()
    }

    /// The controls: family, size, and which of B, I, U, S show on.
    fn shows(&self) -> (String, String, String) {
        let on = |n: &str| {
            let ui = self.a.ui();
            ui.style(self.w(n)).unwrap().normal == ui.theme().button.pressed
        };
        let names = [("bold", 'B'), ("italic", 'I'), ("underline", 'U'), ("strikethrough", 'S')];
        let lit = names.iter().filter(|(n, _)| on(&format!("dialog.{n}"))).map(|n| n.1).collect();
        (self.text_of("dialog.family"), self.text_of("dialog.size"), lit)
    }

    fn steps(&self) -> Vec<String> {
        self.a.history(self.id).unwrap().steps().into_iter().map(|s| s.name).collect()
    }

    fn layer(&self, i: usize) -> TextLayer {
        let d = self.a.history(self.id).unwrap().document();
        let texts: Vec<LayerId> =
            d.ids().into_iter().filter(|&l| matches!(d.layer(l).unwrap().content, Content::Text(_))).collect();
        match &d.layer(texts[i]).unwrap().content {
            Content::Text(t) => t.clone(),
            _ => unreachable!(),
        }
    }
}

fn layer(rich: RichText) -> TextLayer {
    let mut t = TextLayer::new("");
    t.text = rich;
    t
}

fn styled() -> RichText {
    let mut t = RichText::new("Kiln fired clay", css("font-size: 32px; color: #202020"));
    t.push_span(0..10, css("font-size: 37.3px")).unwrap();
    t.push_span(5..10, css("font-weight: bold; letter-spacing: 1.5px; text-decoration: underline wavy #c03020 2px"))
        .unwrap();
    t.push_tagged_span(11..15, css("font-size: 0.1em"), 4).unwrap();
    t
}

#[test]
fn text_not_changed_makes_no_step() {
    let mut r = Rig::new(vec![layer(styled())]);
    r.ask(14.0, 20.0);
    assert_eq!(r.text_of("dialog.text"), "Kiln fired clay");
    assert_eq!(r.a.text_dialog_text().unwrap(), styled());
    // all of it is selected: what differs shows blank
    assert_eq!(r.shows(), ("bk_sans".into(), "".into(), "".into()));
    r.select(5, 10);
    assert_eq!(r.shows(), ("bk_sans".into(), "37.3".into(), "BU".into()));
    r.select(11, 15);
    assert_eq!(r.shows(), ("bk_sans".into(), "3.2".into(), "".into()));
    // typed and deleted again, and bold on and off
    r.a.type_text("x");
    r.key(BK_K_Z, Mods::CTRL);
    r.select(0, 4);
    r.key(BK_K_B, Mods::CTRL);
    assert_eq!(r.shows().2, "B");
    r.key(BK_K_B, Mods::CTRL);
    r.answer(1);
    assert_eq!(r.steps(), Vec::<String>::new());
    assert_eq!(r.layer(0).text, styled());
    assert!(r.a.ui().dialogs().is_empty() && r.a.text_dialog_text().is_none());
}

#[test]
fn a_selection_is_styled_by_keys_and_controls() {
    let mut r = Rig::new(vec![layer(styled())]);
    r.ask(14.0, 20.0);
    r.select(0, 4);
    r.key(BK_K_B, Mods::CTRL);
    r.key(BK_K_I, Mods::CTRL);
    r.click("dialog.strikethrough");
    assert_eq!(r.a.ui().focused(), Some(r.w("dialog.text")), "back in the text");
    assert_eq!(r.shows(), ("bk_sans".into(), "37.3".into(), "BIS".into()));
    r.size("48");
    r.key(BK_K_RETURN, Mods::NONE);
    assert_eq!(r.shows().1, "48");
    // a size typed and left is taken too, for the text selected then
    r.select(11, 15);
    r.size("64px");
    let area = r.a.ui().rect(r.w("dialog.text")).unwrap();
    r.click_at(area.x + 12, area.y + 14);
    r.select(11, 15);
    assert_eq!(r.shows().1, "64");
    // nothing that is a size: put back, with a note
    let _ = r.a.take_notes();
    r.size("big");
    r.key(BK_K_RETURN, Mods::NONE);
    assert_eq!(r.shows().1, "64");
    assert!(r.a.take_notes().iter().any(|n| n.contains("not a size")));
    r.answer(1);
    assert_eq!(r.steps(), ["edit text"]);
    let t = r.layer(0).text;
    let at = |i: usize| t.style_runs().into_iter().find(|s| s.range.contains(&i)).unwrap().style;
    let (first, mid, last) = (at(0), at(6), at(12));
    assert_eq!((first.font_size, first.font_weight, first.font_style), (48.0, 700.0, FontStyle::Italic));
    assert!(first.decorations.iter().any(|d| d.line.line_through));
    // what was not touched, as it was
    let was = styled().style_runs().into_iter().find(|s| s.range.contains(&6)).unwrap().style;
    assert_eq!(mid, was);
    assert_eq!((last.font_size, t.tagged_span_at(12).map(|s| s.tag)), (64.0, Some(4)));
    // undone as one step
    assert!(r.a.run_command("edit.undo").unwrap());
    assert_eq!(r.layer(0).text, styled());
}

#[test]
fn a_new_layer_starts_with_the_options_style() {
    let mut r = Rig::new(Vec::new());
    r.ask(100.0, 100.0);
    assert_eq!(r.shows(), ("bk_sans".into(), "32".into(), "".into()));
    r.a.type_text("Hot ");
    r.key(BK_K_U, Mods::CTRL); // for what is typed next
    assert_eq!(r.shows().2, "U");
    r.a.type_text("kiln");
    r.frames(1);
    r.size("20"); // with nothing selected: the next text's, taken by OK too
    r.key(BK_K_RETURN, Mods::NONE);
    r.a.type_text("!");
    r.frames(1);
    r.answer(1);
    assert_eq!(r.steps(), ["add text"]);
    let t = r.layer(0).text;
    assert_eq!((t.text(), t.root().font_size), ("Hot kiln!", Some(FontSize::Px(32.0))));
    let runs = t.style_runs();
    assert!(runs[0].range == (0..4) && runs[0].style.decorations.is_empty());
    assert!(runs[1].range == (4..8) && runs[1].style.decorations[0].line.underline);
    assert!(runs[2].range == (8..9) && runs[2].style.font_size == 20.0);
    // nothing typed, or Cancel: no layer
    r.ask(200.0, 150.0);
    r.answer(1);
    r.ask(200.0, 150.0);
    r.a.type_text("no");
    r.key(BK_K_ESCAPE, Mods::NONE);
    r.frames(1);
    assert!(r.a.ui().dialogs().is_empty());
    assert_eq!(r.steps(), ["add text"]);
}

/// The text options' underline is the root's: it can be taken off a piece, and typing anew keeps it.
#[test]
fn the_roots_underline_can_be_taken_off() {
    let root = css("font-size: 32px; text-decoration: underline #ff0000 2px");
    let mut r = Rig::new(vec![layer(RichText::new("under the line", root.clone()))]);
    r.ask(14.0, 20.0);
    assert_eq!(r.shows().2, "U");
    r.select(6, 9);
    r.key(BK_K_U, Mods::CTRL);
    assert_eq!(r.shows().2, "");
    r.select(0, 14);
    assert_eq!(r.shows().2, "", "mixed");
    r.answer(1);
    let t = r.layer(0).text;
    assert_eq!(t.root(), &css("font-size: 32px"));
    let lines: Vec<bool> = t.style_runs().iter().map(|s| !s.style.decorations.is_empty()).collect();
    assert_eq!(lines, [true, false, true]);
    assert_eq!(t.spans()[0].style, css("text-decoration: underline #ff0000 2px"));
    assert!(r.a.run_command("edit.undo").unwrap());
    r.ask(14.0, 20.0);
    r.a.type_text("new"); // over all of it
    r.frames(1);
    assert_eq!(r.shows().2, "U");
    r.answer(1);
    assert_eq!(r.layer(0).text, RichText::new("new", root));
}

#[test]
fn families_come_from_the_documents_text() {
    let mut other = layer(RichText::new("other", css("font-size: 30px")));
    other.fonts = vec![TextLayerFont::new("Deja & Vu", dejavu())];
    let mut r = Rig::new(vec![layer(styled()), other]);
    let fonts = |r: &Rig| r.a.ui().font_set().families().len();
    let had = fonts(&r);
    r.ask(14.0, 20.0);
    assert!(fonts(&r) > had);
    r.select(0, 4);
    r.click("dialog.family");
    let menu = *r.a.ui().open_menus().last().expect("the menu is open");
    let items: Vec<WidgetId> =
        r.a.ui().children(menu).unwrap().iter().copied().filter(|&w| r.a.ui().is_visible(w)).collect();
    let texts: Vec<&str> = items.iter().map(|&w| r.a.ui().text(w).unwrap()).collect();
    assert_eq!(texts, ["bk_sans", "Deja && Vu"]);
    let row = r.a.ui().menu_row_rect(items[1]).unwrap();
    r.click_at(row.x + row.w / 2, row.y + row.h / 2);
    assert_eq!(r.shows().0, "Deja & Vu");
    assert_eq!(r.a.ui().focused(), Some(r.w("dialog.text")));
    // it shows in the family's own font
    let t = r.w("dialog.text");
    let shown = r.a.ui_mut().text_style_at(t, 0, 4).unwrap().font_family.unwrap();
    assert!(matches!(&shown[0], Family::Named(n) if r.a.ui().font_set().families().contains(&n.as_str())));
    r.select(0, 15);
    assert_eq!(r.shows().0, "");
    r.answer(1);
    assert_eq!(fonts(&r), had, "the fonts lent are taken back");
    let t = r.layer(0);
    assert_eq!(t.fonts, r.layer(1).fonts);
    assert_eq!(t.text.style_runs()[0].style.font_family[..], [Family::Named("Deja & Vu".into())]);
    // back to bk_sans, which is the root's: no family is left behind
    r.ask(14.0, 20.0);
    r.select(0, 4);
    r.click("dialog.family");
    let row = r.a.ui().menu_row_rect(items[0]).unwrap();
    r.click_at(row.x + row.w / 2, row.y + row.h / 2);
    r.answer(1);
    assert!(r.layer(0).text.spans().iter().all(|s| s.style.font_family.is_none()));
}

#[test]
fn a_colour_is_picked_for_the_selection() {
    for depth in [Depth::U8, Depth::U16] {
        let mut r = Rig::with(vec![layer(styled())], 1.0, depth);
        r.ask(14.0, 20.0);
        r.select(0, 4);
        r.click("dialog.color");
        let p = r.w("dialog.picker");
        let was = r.a.ui().color_picker_value(p).unwrap();
        r.answer(1); // the colour it has: nothing changes
        assert_eq!(r.a.ui().focused(), Some(r.w("dialog.text")));
        assert_eq!(r.a.text_dialog_text().unwrap(), styled());
        r.click("dialog.color");
        let p = r.w("dialog.picker");
        r.a.ui_mut().set_color_picker_value(p, [was[0], 0, 0, was[3]]).unwrap();
        r.answer(2); // Cancel
        assert_eq!(r.a.text_dialog_text().unwrap(), styled());
        r.click("dialog.color");
        let p = r.w("dialog.picker");
        let top = if depth == Depth::U16 { 65535 } else { 255 };
        r.a.ui_mut().set_color_picker_value(p, [top, 0, 0, top]).unwrap();
        r.answer(1);
        r.answer(1);
        assert_eq!(r.layer(0).text.style_runs()[0].style.color, [1.0, 0.0, 0.0, 1.0]);
    }
}

#[test]
fn clear_takes_every_style_off_but_links() {
    let mut r = Rig::new(vec![layer(styled())]);
    r.ask(14.0, 20.0);
    r.click("dialog.clear");
    assert_eq!(r.shows(), ("bk_sans".into(), "32".into(), "".into()));
    r.answer(1);
    let t = r.layer(0).text;
    assert_eq!(t.root(), styled().root());
    assert!(t.style_runs().iter().all(|s| s.style.font_size == 32.0 && s.style.decorations.is_empty()));
    assert_eq!(t.tagged_span_at(12).map(|s| s.tag), Some(4));
}

#[test]
fn the_find_bar_replaces_in_styled_text() {
    let mut t = RichText::new("red and red", css("font-size: 30px"));
    t.push_span(8..11, css("color: #ff0000")).unwrap();
    let mut r = Rig::new(vec![layer(t)]);
    r.ask(14.0, 20.0);
    r.select(0, 3);
    r.key(BK_K_H, Mods::CTRL);
    assert!(r.a.ui().is_find_bar_open(r.w("dialog.find")));
    assert_eq!(r.text_of("dialog.find.query"), "red");
    assert_eq!(r.text_of("dialog.find.count"), "1 / 2");
    let with = r.w("dialog.find.replacement");
    r.a.ui_mut().focus(with).unwrap();
    r.a.type_text("blue");
    r.frames(1);
    r.click("dialog.find.replace_all");
    r.answer(1);
    let t = r.layer(0).text;
    assert_eq!((t.text(), t.spans()[0].range.clone()), ("blue and blue", 9..13));
    // opened again, the bar is closed and empty
    r.ask(14.0, 20.0);
    assert!(!r.a.ui().is_find_bar_open(r.w("dialog.find")));
    assert_eq!(r.text_of("dialog.find.query") + &r.text_of("dialog.find.replacement"), "");
}

/// Sizes show in proportion to the root's, at any scale; light text on a dark ground, dark text on a light one.
#[test]
fn the_area_shows_proportions_on_a_ground_it_reads_on() {
    for (scale, color, light) in [(1.0, "#101010", true), (2.0, "#f0f0f0", false), (1.5, "#ffff00", false)] {
        let mut t = RichText::new("a bb c", css(&format!("font-size: 80px; color: {color}")));
        t.push_span(2..4, css("font-size: 120px")).unwrap();
        t.push_span(5..6, css("font-size: 2px")).unwrap();
        let mut r = Rig::with(vec![layer(t)], scale, Depth::U8);
        r.ask(60.0, 100.0);
        let w = r.w("dialog.text");
        let ui_px = r.a.ui().style(w).unwrap().text_px;
        let ui = r.a.ui_mut();
        let mut px = |a, b| match ui.text_style_at(w, a, b).unwrap().font_size {
            Some(FontSize::Px(v)) => v / scale,
            s => panic!("{s:?}"),
        };
        assert!((px(0, 1) - ui_px).abs() < 1e-3 && (px(2, 4) - ui_px * 1.5).abs() < 1e-3);
        assert!((px(5, 6) - 9.0).abs() < 1e-3, "none under 9 pixels");
        assert_eq!(r.a.ui().style(w).unwrap().normal.background.r > 128, light);
    }
}

/// What a dialog copied pastes plain into the next one: its sizes meant something in its own proportions.
#[test]
fn styles_are_copied_inside_one_dialog_only() {
    let mut r = Rig::new(vec![layer(styled()), layer(RichText::new("b", css("font-size: 60px")))]);
    r.ask(14.0, 20.0);
    r.select(5, 10);
    r.key(BK_K_C, Mods::CTRL);
    r.select(15, 15);
    r.key(BK_K_V, Mods::CTRL);
    let t = r.a.text_dialog_text().unwrap();
    assert_eq!(t.text(), "Kiln fired clayfired");
    let runs = t.style_runs();
    let last = runs.last().unwrap();
    assert_eq!((last.style.font_weight, last.style.font_size), (700.0, 37.3));
    r.answer(2);
    r.ask(20.0, 110.0);
    assert_eq!(r.text_of("dialog.text"), "b");
    r.select(1, 1);
    r.key(BK_K_V, Mods::CTRL);
    r.answer(1);
    assert_eq!(r.layer(1).text, RichText::new("bfired", css("font-size: 60px")));
}

#[test]
fn the_dialog_can_be_opened_again_and_again() {
    let mut r = Rig::new(vec![layer(styled())]);
    let mut commands = 0;
    for i in 0..5 {
        r.ask(14.0, 20.0);
        r.select(0, 1);
        r.key(BK_K_B, Mods::CTRL);
        let area = r.w("dialog.text");
        assert!(!r.a.ui_mut().redo(area).unwrap());
        assert!(r.a.ui_mut().undo(area).unwrap() && !r.a.ui_mut().undo(area).unwrap(), "only its own steps");
        r.answer(1 + i % 2);
        if i == 0 {
            commands = r.a.ui().command_count();
        }
        assert_eq!(r.a.ui().command_count(), commands);
    }
    assert_eq!(r.steps(), Vec::<String>::new());
    // with the dialog closed its commands do nothing
    assert!(!r.a.run_command("text.bold").unwrap());
    // a refused text is said: too much of it
    r.ask(14.0, 20.0);
    r.a.type_text(&"line\n".repeat(5000));
    r.frames(1);
    r.answer(1);
    let d = *r.a.ui().dialogs().last().expect("a message");
    assert_eq!(r.a.ui().text(d), Some("Text"));
    assert_eq!(r.layer(0).text.root(), styled().root());
    assert_eq!(FontWeight::bold(), FontWeight::Absolute(700.0));
}
