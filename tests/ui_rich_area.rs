//! Rich text areas (0.36 2b2a1): text areas holding rich text as flat runs, styling a range or the selection, what
//! typed text inherits, undo and redo of styling, and reading the style of a range back.

use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_BACKSPACE, BK_K_LEFT, BK_K_RETURN, BK_K_Z};
use brightkiln::text::{
    Computed, DecorationLine, FontSize, FontStyle, FontWeight, Length, LineHeight, RichText, Style,
};
use brightkiln::ui::{Ui, UiError, WidgetId};

fn bold() -> Style {
    Style::new().weight(FontWeight::bold())
}

fn red() -> Style {
    Style::new().color([1.0, 0.0, 0.0, 1.0])
}

/// The flat spans read back: (range, style, tag), tagged spans and styled spans as they come.
fn spans(ui: &Ui, id: WidgetId) -> Vec<(std::ops::Range<usize>, Style, u64)> {
    ui.rich_text(id)
        .map_or(Vec::new(), |r| r.spans().iter().map(|s| (s.range.clone(), s.style.clone(), s.tag)).collect())
}

/// Each byte's computed style (`None` at line breaks ignored by callers).
fn per_byte(r: &RichText) -> Vec<std::sync::Arc<Computed>> {
    let mut v = Vec::new();
    for run in r.style_runs() {
        for _ in run.range.clone() {
            v.push(run.style.clone());
        }
    }
    v
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}

/// Whether two computed styles look the same (sizes within rounding; decorations by lines, colour and style).
fn same_look(a: &Computed, b: &Computed) -> bool {
    let lh = match (a.line_height, b.line_height) {
        (brightkiln::text::ComputedLineHeight::Px(x), brightkiln::text::ComputedLineHeight::Px(y)) => close(x, y),
        (x, y) => x == y,
    };
    let deco = |c: &Computed| c.decorations.iter().map(|d| (d.line, d.color, d.style)).collect::<Vec<_>>();
    a.font_family == b.font_family
        && close(a.font_size, b.font_size)
        && a.font_weight == b.font_weight
        && a.font_style == b.font_style
        && a.font_stretch == b.font_stretch
        && a.color == b.color
        && lh
        && close(a.letter_spacing, b.letter_spacing)
        && deco(a) == deco(b)
}

#[test]
fn rich_text_goes_in_flat_and_comes_back_flat() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::new("one two three\nfour", Style::new().size_px(20.0));
    rich.push_span(4..13, bold()).unwrap();
    rich.push_span(8..13, red()).unwrap(); // inside the bold span
    rich.push_tagged_span(14..18, Style::new(), 7).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    assert_eq!(ui.text(a), Some("one two three\nfour"));
    let back = ui.rich_text(a).unwrap().clone();
    assert_eq!(back.root(), rich.root());
    // Flat: "two " bold, "three" bold and red, "four" a link; no span inside another but the link's.
    let s = spans(&ui, a);
    assert_eq!(s.len(), 3, "{s:?}");
    assert_eq!((s[0].0.clone(), s[0].2), (14..18, 7));
    assert_eq!((s[1].0.clone(), s[1].1.font_weight), (4..8, Some(FontWeight::Absolute(700.0))));
    assert_eq!(
        (s[2].0.clone(), s[2].1.font_weight, s[2].1.color),
        (8..13, Some(FontWeight::Absolute(700.0)), Some([1.0, 0.0, 0.0, 1.0]))
    );
    // The same look as given, byte by byte.
    let (x, y) = (per_byte(&rich), per_byte(&back));
    for (i, (p, q)) in x.iter().zip(&y).enumerate() {
        assert!(same_look(p, q), "byte {i}: {p:?} vs {q:?}");
    }
    assert_eq!(back.tagged_span_at(15).map(|t| t.range), Some(14..18));
    ui.check_text_field(a).unwrap();
    // Giving it back changes nothing.
    ui.set_rich_text(a, &back).unwrap();
    assert_eq!(ui.rich_text(a), Some(&back));
}

#[test]
fn relative_sizes_and_weights_fold_into_one_style() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::new("abcdefgh", Style::new().size_px(10.0));
    rich.push_span(0..8, Style::new().size_em(2.0).weight(FontWeight::Bolder)).unwrap();
    rich.push_span(2..6, Style::new().size_em(1.5).weight(FontWeight::Lighter)).unwrap();
    rich.push_span(3..5, Style::new().letter_spacing(Length::Em(0.5))).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    let s = spans(&ui, a);
    // Sizes stay relative to the root's (2 x 1.5 = 3 em), weights become numbers.
    let mid = s.iter().find(|x| x.0 == (3..5)).expect("the letter-spaced run");
    assert_eq!(mid.1.font_size, Some(FontSize::Em(3.0)));
    assert_eq!(mid.1.font_weight, Some(FontWeight::Absolute(400.0))); // lighter than bolder than 400
    assert_eq!(mid.1.letter_spacing, Some(Length::Em(0.5)));
    let back = ui.rich_text(a).unwrap().clone();
    for (p, q) in per_byte(&rich).iter().zip(&per_byte(&back)) {
        assert!(same_look(p, q), "{p:?} vs {q:?}");
    }
    // A length in em of an outer span's size moves to the inner span's.
    let mut r2 = RichText::new("abcd", Style::new());
    r2.push_span(0..4, Style::new().size_px(20.0).line_height(LineHeight::Length(Length::Em(1.5)))).unwrap();
    r2.push_span(1..3, Style::new().size_px(10.0)).unwrap();
    ui.set_rich_text(a, &r2).unwrap();
    let back = ui.rich_text(a).unwrap().clone();
    for (p, q) in per_byte(&r2).iter().zip(&per_byte(&back)) {
        assert!(same_look(p, q), "{p:?} vs {q:?}");
    }
}

#[test]
fn typed_text_inherits_the_character_before() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::plain("ab cd\nef");
    rich.push_span(0..2, bold()).unwrap();
    rich.push_span(6..8, red()).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    ui.focus(a).unwrap();
    // At the bold word's end: bold.
    ui.set_text_selection(a, 2, 2).unwrap();
    ui.type_text("X");
    assert_eq!(ui.text_style_at(a, 2, 3).unwrap().font_weight, Some(FontWeight::Absolute(700.0)));
    // After the space: plain.
    ui.set_text_selection(a, 4, 4).unwrap();
    ui.type_text("Y");
    assert_eq!(ui.text_style_at(a, 4, 5).unwrap().font_weight, Some(FontWeight::Absolute(400.0)));
    // At a line's start: the character after.
    let s = ui.text(a).unwrap().find('\n').unwrap() + 1;
    ui.set_text_selection(a, s, s).unwrap();
    ui.type_text("Z");
    assert_eq!(ui.text_style_at(a, s, s + 1).unwrap().color, Some([1.0, 0.0, 0.0, 1.0]));
    // An empty line: the end of the line before.
    let end = ui.text_len(a).unwrap();
    ui.set_text_selection(a, end, end).unwrap();
    ui.key(BK_K_RETURN, true, Mods::NONE);
    ui.type_text("W");
    assert_eq!(ui.text_style_at(a, end + 1, end + 2).unwrap().color, Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(ui.text(a), Some("abX Ycd\nZef\nW"));
    ui.check_text_field(a).unwrap();
}

#[test]
fn links_grow_only_from_inside() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::plain("see docs now");
    rich.push_tagged_span(4..8, Style::new(), 3).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 8, 8).unwrap(); // at the link's end
    ui.type_text("!");
    ui.set_text_selection(a, 4, 4).unwrap(); // at its start
    ui.type_text("<");
    ui.set_text_selection(a, 7, 7).unwrap(); // inside: "d|ocs" moved by one
    ui.type_text("-");
    assert_eq!(ui.text(a), Some("see <do-cs! now"));
    let r = ui.rich_text(a).unwrap();
    assert_eq!(r.tagged_spans().iter().map(|t| (t.range.clone(), t.tag)).collect::<Vec<_>>(), vec![(5..10, 3)]);
}

#[test]
fn styling_a_range_merges_and_undoes() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_text_area(ui.root(), "alpha beta gamma").unwrap();
    assert!(ui.rich_text(a).is_none());
    ui.apply_text_style(a, 0, 10, &bold()).unwrap();
    assert!(ui.rich_text(a).is_some(), "styling makes the area rich");
    ui.apply_text_style(a, 6, 16, &red()).unwrap();
    // Property by property: "beta" is bold and red.
    let st = ui.text_style_at(a, 6, 10).unwrap();
    assert_eq!((st.font_weight, st.color), (Some(FontWeight::Absolute(700.0)), Some([1.0, 0.0, 0.0, 1.0])));
    // A mixed range leaves the property unset; the others are resolved.
    let mixed = ui.text_style_at(a, 0, 16).unwrap();
    assert_eq!((mixed.font_weight, mixed.color), (None, None));
    assert_eq!(mixed.font_style, Some(FontStyle::Normal));
    assert!(matches!(mixed.font_size, Some(FontSize::Px(_))));
    assert_eq!(mixed.text_decoration_line, Some(DecorationLine::none()));
    // Clearing one property.
    ui.clear_text_style(a, 0, 16, &["font-weight"]).unwrap();
    assert_eq!(ui.text_style_at(a, 0, 16).unwrap().font_weight, Some(FontWeight::Absolute(400.0)));
    assert_eq!(ui.text_style_at(a, 6, 16).unwrap().color, Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(
        ui.clear_text_style(a, 0, 1, &["colour"]),
        Err(UiError::InvalidValue("a property to clear is one a style has, such as font-weight or color"))
    );
    // Three steps back: plain again; forward: as before.
    let styled = ui.rich_text(a).unwrap().clone();
    let sel = ui.text_selection(a);
    for _ in 0..3 {
        assert!(ui.undo(a).unwrap());
    }
    assert!(spans(&ui, a).is_empty());
    assert_eq!(ui.text_selection(a), sel, "styling keeps the selection");
    for _ in 0..3 {
        assert!(ui.redo(a).unwrap());
    }
    assert_eq!(ui.rich_text(a), Some(&styled));
    // Nothing to change adds no step.
    let n = (0..).take_while(|_| ui.undo(a).unwrap()).count();
    assert_eq!(n, 3);
    ui.apply_text_style(a, 0, 5, &Style::new()).unwrap();
    assert!(!ui.can_undo(a));
    ui.check_text_field(a).unwrap();
}

#[test]
fn deleting_styled_text_undoes_with_its_styles() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::plain("keep bold red keep");
    rich.push_span(5..9, bold()).unwrap();
    rich.push_span(10..13, red()).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    let before = ui.rich_text(a).unwrap().clone();
    ui.focus(a).unwrap();
    ui.set_text_selection(a, 3, 15).unwrap();
    ui.key(BK_K_BACKSPACE, true, Mods::NONE);
    assert_eq!(ui.text(a), Some("keeeep"));
    assert!(spans(&ui, a).is_empty());
    ui.key(BK_K_Z, true, Mods::CTRL);
    assert_eq!(ui.rich_text(a), Some(&before));
    // Typing joins one step with its runs.
    ui.set_text_selection(a, 9, 9).unwrap();
    ui.type_text("er");
    ui.type_text("s");
    ui.key(BK_K_Z, true, Mods::CTRL);
    assert_eq!(ui.rich_text(a), Some(&before));
    // Character by character backspacing over two styles, then one undo.
    ui.set_text_selection(a, 13, 13).unwrap();
    for _ in 0..6 {
        ui.key(BK_K_BACKSPACE, true, Mods::NONE);
    }
    ui.key(BK_K_Z, true, Mods::CTRL);
    assert_eq!(ui.rich_text(a), Some(&before));
    ui.check_text_field(a).unwrap();
}

#[test]
fn styling_nothing_selected_styles_what_is_typed_next() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_text_area(ui.root(), "plain ").unwrap();
    ui.focus(a).unwrap();
    ui.style_selection(a, &bold()).unwrap();
    assert!(!ui.can_undo(a), "no step for a style waiting at the caret");
    assert_eq!(ui.text_style_at(a, 6, 6).unwrap().font_weight, Some(FontWeight::Absolute(700.0)));
    ui.type_text("bold");
    assert_eq!(ui.text_style_at(a, 6, 10).unwrap().font_weight, Some(FontWeight::Absolute(700.0)));
    assert_eq!(ui.text_style_at(a, 0, 6).unwrap().font_weight, Some(FontWeight::Absolute(400.0)));
    // Moving the caret drops a waiting style.
    ui.clear_text_style(a, 10, 10, &["font"]).unwrap();
    ui.key(BK_K_LEFT, true, Mods::NONE);
    ui.key(brightkiln::keys::BK_K_RIGHT, true, Mods::NONE);
    ui.type_text("!");
    assert_eq!(ui.text_style_at(a, 10, 11).unwrap().font_weight, Some(FontWeight::Absolute(700.0)));
}

#[test]
fn links_set_and_cleared_by_calls() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_text_area(ui.root(), "one\ntwo three").unwrap();
    ui.set_text_link(a, 2, 7, 9).unwrap();
    // A link going on across a line break reads back as one.
    let r = ui.rich_text(a).unwrap();
    assert_eq!(r.tagged_spans().iter().map(|t| (t.range.clone(), t.tag)).collect::<Vec<_>>(), vec![(2..7, 9)]);
    ui.clear_text_style(a, 0, 13, &[]).unwrap(); // styles only
    assert_eq!(ui.rich_text(a).unwrap().tagged_spans().len(), 1);
    ui.set_text_link(a, 0, 13, 0).unwrap();
    assert!(ui.rich_text(a).unwrap().tagged_spans().is_empty());
    ui.undo(a).unwrap();
    assert_eq!(ui.rich_text(a).unwrap().tagged_spans().len(), 1);
}

#[test]
fn set_text_keeps_an_area_rich_and_text_inputs_refuse() {
    let mut ui = Ui::new(400, 300);
    let mut rich = RichText::new("x", Style::new().style(FontStyle::Italic));
    rich.push_span(0..1, bold()).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
    ui.set_text(a, "new text").unwrap();
    let r = ui.rich_text(a).unwrap();
    assert_eq!((r.text(), r.spans().len(), r.root()), ("new text", 0, rich.root()));
    let t = ui.add_text_input(ui.root(), "in").unwrap();
    assert_eq!(ui.set_rich_text(t, &rich), Err(UiError::WrongKind));
    assert_eq!(ui.apply_text_style(t, 0, 1, &bold()), Err(UiError::WrongKind));
    assert_eq!(ui.text_style_at(t, 0, 1), None);
    assert_eq!(
        ui.apply_text_style(a, 0, 99, &bold()),
        Err(UiError::InvalidValue("a text position is at most the text's length in bytes"))
    );
    let b = ui.add_text_area(ui.root(), "é").unwrap();
    assert!(ui.apply_text_style(b, 0, 1, &bold()).is_err(), "inside a character");
    assert!(ui.apply_text_style(b, 1, 0, &bold()).is_err());
}

#[test]
fn rich_input_is_cleaned_and_limited_as_typed_text_is() {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_text_area(ui.root(), "").unwrap();
    ui.set_max_chars(a, Some(6)).unwrap();
    let mut rich = RichText::plain("ab\r\ncd\u{7}ef\rgh");
    rich.push_span(2..6, bold()).unwrap(); // "\r\ncd"
    ui.set_rich_text(a, &rich).unwrap();
    assert_eq!(ui.text(a), Some("ab\ncde"));
    let s = spans(&ui, a);
    assert_eq!(s.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), vec![3..5]);
    ui.check_text_field(a).unwrap();
}

/// A small random generator (xorshift).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

#[test]
fn random_styling_and_editing_undo_to_the_start() {
    for seed in 1..40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut ui = Ui::new(400, 300);
        let mut rich = RichText::plain("Héllo wörld\nsecond line\n\nfour");
        rich.push_span(1..5, bold()).unwrap();
        let a = ui.add_rich_text_area(ui.root(), &rich).unwrap();
        ui.focus(a).unwrap();
        let start = ui.rich_text(a).unwrap().clone();
        let mut steps = Vec::new();
        for _ in 0..30 {
            let text = ui.text(a).unwrap().to_string();
            let mut pos = || {
                let mut p = rng.below(text.len() + 1);
                while !text.is_char_boundary(p) {
                    p -= 1;
                }
                p
            };
            let (x, y) = (pos(), pos());
            let (s, e) = (x.min(y), x.max(y));
            let styles = [bold(), red(), Style::new().size_em(1.5), Style::new().style(FontStyle::Italic)];
            match rng.below(6) {
                0 => ui.apply_text_style(a, s, e, &styles[rng.below(4)]).unwrap(),
                1 => ui.clear_text_style(a, s, e, &[["font-weight", "color", "font"][rng.below(3)]]).unwrap(),
                2 => ui.set_text_link(a, s, e, rng.below(3) as u64).unwrap(),
                3 => {
                    ui.set_text_selection(a, s, e).unwrap();
                    ui.type_text(["x", "yz\n", "é"][rng.below(3)]);
                }
                4 => {
                    ui.set_text_selection(a, s, e).unwrap();
                    ui.key(BK_K_BACKSPACE, true, Mods::NONE);
                }
                _ => ui.replace_range(a, s, e, "r").unwrap(),
            }
            ui.check_text_field(a).unwrap_or_else(|m| panic!("seed {seed}: {m}"));
            steps.push(ui.rich_text(a).unwrap().clone());
        }
        // Undo all the way, then redo all the way.
        while ui.undo(a).unwrap() {}
        assert_eq!(ui.rich_text(a), Some(&start), "seed {seed}");
        while ui.redo(a).unwrap() {}
        assert_eq!(ui.rich_text(a), steps.last(), "seed {seed}");
    }
}
