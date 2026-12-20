#![no_main]
//! Rich text areas against a model (0.36 2b2a1): fuzzed rich text given to a text area (nested spans of any
//! style, links, a root with a size in pixels), then fuzzed calls on fuzzed ranges: styles applied property by
//! property, properties cleared, links set and taken off, and text replaced (taking the style of the character
//! before it, and a link's tag only inside the link). The model keeps one flat style and one tag per byte, and
//! after every step the area's text read back must look as the model does, byte by byte
//! (`text::check_same_look`), and pass its own checks (`Ui::check_text_field`: runs covering each line, none empty,
//! neighbours differing). Rich text given to the area must read back looking as given. At the end, undoing every
//! step gives back the rich text as given, and redoing every step the last one. 0.36 2b2a2: rows of their own
//! heights: the area wraps or not and changes size, and fuzzed keys and clicks move the caret through rows of mixed
//! sizes; after every step it is laid out and drawn, its line heights check themselves, and the caret shows inside
//! the area. 0.36 2b3: with the first byte's top bit, the area lays lines of more than a few bytes out in chunks,
//! each checked against the line laid out whole.

use brightkiln::text::{
    check_same_look, flatten, DecorationLine, DecorationStyle, DecorationThickness, FontSize, FontStyle, FontWeight,
    Length, LineHeight, RichText, Style,
};
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_DOWN, BK_K_END, BK_K_HOME, BK_K_PAGEDOWN, BK_K_PAGEUP, BK_K_UP};
use brightkiln::ui::{FindOptions, Size, Ui};
use brightkiln::unicode::find;
use libfuzzer_sys::fuzz_target;

const TEXTS: [&str; 4] = ["plain bold words\nsecond line", "e\u{301}👍🏽 ab\n\ncd ef", "x", ""];
const TOKENS: [&str; 6] = ["", "a", "é", "\n", "ab cd", "👍🏽\nz"];

/// A style from fuzzed bytes: relative values allowed when `relative` (for spans of given rich text).
fn style(b: &[u8], relative: bool) -> Style {
    let g = |i: usize| b.get(i).copied().unwrap_or(0);
    let f = |v: u8| f32::from(v) / 16.0;
    let mut s = Style::new();
    let bits = u16::from_le_bytes([g(0), g(1)]);
    if bits & 1 != 0 {
        s.font_size = Some(if relative && g(2) & 1 != 0 { FontSize::Em(0.5 + f(g(2)) / 8.0) } else { FontSize::Px(4.0 + f(g(2)) * 4.0) });
    }
    if bits & 2 != 0 {
        s.font_weight = Some(match g(3) % 4 {
            0 if relative => FontWeight::Bolder,
            1 if relative => FontWeight::Lighter,
            _ => FontWeight::Absolute(1.0 + f32::from(g(3)) * 4.0),
        });
    }
    if bits & 4 != 0 {
        s.font_style = Some([FontStyle::Normal, FontStyle::Italic, FontStyle::Oblique(12.0)][g(4) as usize % 3]);
    }
    if bits & 8 != 0 {
        s.color = Some([f(g(5)) / 16.0, 0.5, 0.25, 1.0]);
    }
    if bits & 16 != 0 {
        let len = if relative && g(6) & 1 != 0 { Length::Em(f(g(6)) / 8.0) } else { Length::Px(f(g(6))) };
        s.line_height = Some([LineHeight::Normal, LineHeight::Number(0.5 + f(g(6)) / 8.0), LineHeight::Length(len)][g(6) as usize % 3]);
    }
    if bits & 32 != 0 {
        s.letter_spacing = Some(if relative && g(7) & 1 != 0 { Length::Em(f(g(7)) / 16.0) } else { Length::Px(f(g(7)) / 4.0) });
    }
    if bits & 64 != 0 {
        s.font_family = Some(brightkiln::text::Family::parse_list(["serif", "bk_sans"][g(8) as usize % 2]));
    }
    if bits & 128 != 0 {
        s.text_decoration_line = Some(
            [DecorationLine::none(), DecorationLine::underline(), DecorationLine::line_through()][g(8) as usize % 3],
        );
    }
    if bits & 256 != 0 {
        s.text_decoration_color = Some([0.0, f(g(9)) / 16.0, 0.0, 1.0]);
    }
    if bits & 512 != 0 {
        s.text_decoration_style = Some([DecorationStyle::Solid, DecorationStyle::Wavy][g(9) as usize % 2]);
    }
    if bits & 1024 != 0 {
        s.text_decoration_thickness = Some(DecorationThickness::Length(Length::Px(f(g(10)) / 4.0)));
    }
    s
}

/// `base` with what `over` sets in its place (the area's "apply", for styles with absolute values only).
fn apply(base: &Style, over: &Style) -> Style {
    let mut s = base.clone();
    macro_rules! take {
        ($($f:ident),*) => {$( if over.$f.is_some() { s.$f = over.$f.clone(); } )*};
    }
    take!(font_family, font_size, font_weight, font_style, font_stretch, color, line_height, letter_spacing,
        text_decoration_line, text_decoration_color, text_decoration_style, text_decoration_thickness);
    s
}

const PROPS: [&str; 6] = ["font-weight", "color", "font", "text-decoration", "line-height", "letter-spacing"];

fn clear(base: &Style, prop: &str) -> Style {
    let mut s = base.clone();
    match prop {
        "font-weight" => s.font_weight = None,
        "color" => s.color = None,
        "font" => {
            s.font_family = None;
            s.font_size = None;
            s.font_weight = None;
            s.font_style = None;
            s.font_stretch = None;
        }
        "text-decoration" => {
            s.text_decoration_line = None;
            s.text_decoration_color = None;
            s.text_decoration_style = None;
            s.text_decoration_thickness = None;
        }
        "line-height" => s.line_height = None,
        _ => s.letter_spacing = None,
    }
    s
}

/// The model: the text, the root style, and each byte's flat style and tag (`None` for a line break).
struct Model {
    text: String,
    root: Style,
    bytes: Vec<Option<(Style, u64)>>,
}

impl Model {
    fn from_rich(r: &RichText) -> Model {
        let flat = flatten(r);
        let mut bytes: Vec<Option<(Style, u64)>> = r.text().bytes().map(|c| (c != b'\n').then(|| (Style::new(), 0))).collect();
        for s in flat.spans() {
            for b in &mut bytes[s.range.clone()] {
                if let Some(x) = b {
                    *x = (s.style.clone(), s.tag);
                }
            }
        }
        Model { text: r.text().to_string(), root: r.root().clone(), bytes }
    }

    /// The model as rich text: one span per piece of one style and tag.
    fn rich(&self) -> RichText {
        let mut out = RichText::new(&self.text, self.root.clone());
        let mut i = 0;
        while i < self.bytes.len() {
            let Some(cur) = &self.bytes[i] else {
                i += 1;
                continue;
            };
            let mut j = i + 1;
            while j < self.bytes.len() && self.bytes[j].as_ref() == Some(cur) {
                j += 1;
            }
            out.push_tagged_span(i..j, cur.0.clone(), cur.1).expect("pieces lie apart");
            i = j;
        }
        out
    }

    /// The style and tag text put in at `a..b` takes.
    fn inherit(&self, a: usize, b: usize) -> (Style, u64) {
        let before = (a > 0).then(|| self.bytes[a - 1].clone()).flatten();
        let after = self.bytes.get(b).cloned().flatten();
        let style = match (&before, &after) {
            (Some(x), _) => x.0.clone(),
            (None, Some(y)) => y.0.clone(),
            (None, None) => self.bytes[..a].iter().rev().find_map(|x| x.clone()).map_or_else(Style::new, |x| x.0),
        };
        let tag = match (&before, &after) {
            (Some(x), Some(y)) if x.1 != 0 && x.1 == y.1 => x.1,
            _ => 0,
        };
        (style, tag)
    }

    fn replace(&mut self, a: usize, b: usize, t: &str) {
        let (st, tag) = self.inherit(a, b);
        let new = t.bytes().map(|c| (c != b'\n').then(|| (st.clone(), tag)));
        self.bytes.splice(a..b, new);
        self.text.replace_range(a..b, t);
    }
}

fuzz_target!(|data: &[u8]| {
    let mut ui = Ui::new(320, 240);
    let mut model = Model::from_rich(&RichText::new(TEXTS[0], Style::new().size_px(14.0)));
    // 0.36 2b3: with the first byte's top bit, lines of more than a few bytes are laid out in chunks.
    if data.first().is_some_and(|b| b & 0x80 != 0) {
        brightkiln::ui::set_text_chunks(12 + usize::from(data[0] & 15), 3 + usize::from(data[0] >> 4 & 7));
    }
    let area = ui.add_rich_text_area(ui.root(), &model.rich()).unwrap();
    brightkiln::ui::set_text_chunks(0, 0);
    ui.set_size(area, Size::Fixed(120.0), Size::Fixed(80.0)).unwrap();
    ui.focus(area).unwrap();
    let mut given = ui.rich_text(area).unwrap().clone();
    for op in data.chunks(12) {
        let g = |i: usize| op.get(i).copied().unwrap_or(0);
        let len = model.text.len();
        let cut = |v: u8| (0..=usize::from(v) % (len + 1)).rev().find(|&i| model.text.is_char_boundary(i)).unwrap_or(0);
        let (p, q) = (cut(g(1)), cut(g(2)));
        let (s, e) = (p.min(q), p.max(q));
        let (sel_before, wrap_before) = (ui.text_selection(area), ui.wrap(area));
        match g(0) % 8 {
            0 => {
                // New rich text: nested spans of any style, a root with a size in pixels.
                let t = TEXTS[g(1) as usize % TEXTS.len()];
                let mut root = style(&op[op.len().min(3)..], true);
                root.font_size = Some(FontSize::Px(8.0 + f32::from(g(3) % 32)));
                let mut rich = RichText::new(t, root);
                let tl = t.len();
                let c2 = |v: u8| (0..=usize::from(v) % (tl + 1)).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0);
                let (mut a, mut b) = (c2(g(4)).min(c2(g(5))), c2(g(4)).max(c2(g(5))));
                for k in 0..usize::from(g(6) % 4) {
                    let tag = if g(7 + k) & 3 == 0 { u64::from(g(7 + k) >> 2) + 1 } else { 0 };
                    let _ = rich.push_tagged_span(a..b, style(&op[(6 + k).min(op.len())..], true), tag);
                    let (na, nb) = (c2(g(8 + k)).clamp(a, b), c2(g(9 + k)).clamp(a, b));
                    (a, b) = (na.min(nb), na.max(nb));
                }
                ui.set_rich_text(area, &rich).unwrap();
                let back = ui.rich_text(area).unwrap().clone();
                if let Err(m) = check_same_look(&rich, &back) {
                    panic!("rich text given and read back: {m}\n{rich:?}\n{back:?}");
                }
                model = Model::from_rich(&rich);
                given = back;
            }
            // Styling an empty range at the caret styles the next typed text, which the model leaves out.
            1 if s < e => {
                let st = style(&op[3.min(op.len())..], false);
                ui.apply_text_style(area, s, e, &st).unwrap();
                for b in model.bytes[s..e].iter_mut().flatten() {
                    b.0 = apply(&b.0, &st);
                }
            }
            2 if s < e => {
                let prop = PROPS[g(3) as usize % PROPS.len()];
                ui.clear_text_style(area, s, e, &[prop]).unwrap();
                for b in model.bytes[s..e].iter_mut().flatten() {
                    b.0 = clear(&b.0, prop);
                }
            }
            3 => {
                let tag = u64::from(g(3) % 4);
                ui.set_text_link(area, s, e, tag).unwrap();
                for b in model.bytes[s..e].iter_mut().flatten() {
                    b.1 = tag;
                }
            }
            4 | 1 | 2 => {
                let t = TOKENS[g(3) as usize % TOKENS.len()];
                ui.replace_range(area, s, e, t).unwrap();
                model.replace(s, e, t);
            }
            6 => {
                // Moves through the rows, wrapping, the area's size.
                match g(3) % 5 {
                    0 => {
                        let keys = [BK_K_UP, BK_K_DOWN, BK_K_PAGEUP, BK_K_PAGEDOWN, BK_K_HOME, BK_K_END];
                        let mods = if g(4) & 1 == 0 { Mods::NONE } else { Mods::CTRL };
                        ui.key(keys[g(5) as usize % keys.len()], true, mods);
                    }
                    1 => {
                        let _ = ui.set_wrap(area, g(4) & 1 == 0);
                    }
                    2 => {
                        let (w, h) = (8.0 + f32::from(g(4)), 8.0 + f32::from(g(5)) / 2.0);
                        ui.set_size(area, Size::Fixed(w), Size::Fixed(h)).unwrap();
                    }
                    3 => {
                        let _ = ui.set_scale([1.0, 1.5, 2.0][g(4) as usize % 3]);
                    }
                    _ => {
                        ui.pointer_wheel(0.0, f32::from(g(4)) - 128.0, 20, 20);
                    }
                }
            }
            7 => {
                let (x, y) = (i32::from(g(3)) - 10, i32::from(g(4)) - 10);
                ui.pointer_button(1, true, x, y);
                ui.pointer_button(1, false, x, y);
                ui.focus(area).unwrap();
            }
            5 if g(0) & 0x40 != 0 => {
                // Finding and replacing (0.36 3a2): the new text in the style and link of the match's first character.
                let q = [TOKENS[g(3) as usize % TOKENS.len()], "e", "SECOND", "d w", "b"][g(4) as usize % 5];
                let o = FindOptions { match_case: g(5) & 1 != 0, whole_word: g(5) & 2 != 0 };
                let with = TOKENS[g(6) as usize % TOKENS.len()];
                ui.set_find(area, q, o).unwrap();
                ui.set_text_selection(area, s, e).unwrap();
                let all: Vec<_> = find(&model.text, q, o).collect();
                let hits: Vec<_> = if g(5) & 4 != 0 {
                    // One: the selection if it is a match, after going to the next when it is not.
                    if !ui.replace_match(area, with).unwrap() && !all.is_empty() {
                        let (p, q) = ui.text_selection(area).unwrap();
                        assert!(all.contains(&(p..q)), "{p}..{q} is no match");
                        assert!(ui.replace_match(area, with).unwrap());
                        vec![p..q]
                    } else {
                        all.into_iter().filter(|h| *h == (s..e)).collect()
                    }
                } else {
                    let inside = g(5) & 8 != 0;
                    let v: Vec<_> = all.into_iter().filter(|h| !inside || (h.start >= s && h.end <= e)).collect();
                    assert_eq!(ui.replace_all(area, with, inside).unwrap(), v.len());
                    v
                };
                // Every match's style comes from the text as it was (one edit), not from what replaced later ones.
                let looks: Vec<_> = hits
                    .iter()
                    .map(|h| model.bytes[h.start].clone().unwrap_or_else(|| model.inherit(h.start, h.end)))
                    .collect();
                for (h, look) in hits.into_iter().zip(looks).rev() {
                    let new = with.bytes().map(|c| (c != b'\n').then(|| look.clone()));
                    model.bytes.splice(h.clone(), new);
                    model.text.replace_range(h, with);
                }
            }
            _ => {
                // The style of a range: each property agreed on, and none past the text.
                let at = ui.text_style_at(area, s, e).expect("a valid range");
                assert!(at.font_size.is_none() || matches!(at.font_size, Some(FontSize::Px(_))));
                assert_eq!(ui.text_style_at(area, s, len + 1), None);
            }
        }
        ui.layout();
        ui.draw_list();
        if let Err(m) = ui.check_text_field(area) {
            panic!("the area: {m}");
        }
        // After a step that moves the caret (or switches wrapping), it shows inside the area (when the area is
        // taller than its row); styling from code leaves the scrolling alone, even when the caret's row grows.
        let sel_moved = ui.text_selection(area) != sel_before;
        let moved = g(0) % 8 == 4 || ui.wrap(area) != wrap_before || (sel_moved && matches!(g(0) % 8, 6 | 7));
        if let (true, Some(c), Some(r)) = (moved, ui.ime_rect(), ui.rect(area)) {
            let (top, bottom) = (r.y, r.y + r.h);
            // A row taller than the view shows its top.
            assert!(c.y + 1 >= top && c.y < bottom, "caret {c:?} outside {top}..{bottom}");
            if c.h <= (bottom - top) / 2 {
                assert!(c.y + c.h <= bottom + 1, "caret {c:?} outside {top}..{bottom}");
            }
        }
        assert_eq!(ui.text(area), Some(model.text.as_str()));
        let back = ui.rich_text(area).unwrap().clone();
        if let Err(m) = check_same_look(&model.rich(), &back) {
            panic!("model and area differ: {m}\nmodel {:?}\narea {back:?}", model.rich());
        }
    }
    let last = ui.rich_text(area).unwrap().clone();
    while ui.undo(area).unwrap() {}
    assert_eq!(ui.rich_text(area), Some(&given), "undone to the rich text as given");
    while ui.redo(area).unwrap() {}
    assert_eq!(ui.rich_text(area), Some(&last), "redone to the last");
});
