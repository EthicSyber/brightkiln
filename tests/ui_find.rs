//! Find and replace in text inputs and text areas (0.36 3a2): the matches of a query followed through edits,
//! underlaid, stepped through, counted and replaced, against `unicode::find` on the whole text; rich areas keep
//! the style of what is replaced; one undo step; the character limit.

use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_Z;
use brightkiln::text::{FontWeight, RichText, Style};
use brightkiln::ui::{DrawCmd, FindOptions, FindStatus, Size, Ui, UiError, UiEventKind, WidgetId};
use brightkiln::unicode;
use brightkiln::{Color, Rect};

const ANY: FindOptions = FindOptions { match_case: false, whole_word: false };

fn area(text: &str) -> (Ui, WidgetId) {
    let mut ui = Ui::new(400, 300);
    let a = ui.add_text_area(ui.root(), text).unwrap();
    ui.set_size(a, Size::Fixed(300.0), Size::Fixed(200.0)).unwrap();
    ui.set_text_selection(a, 0, 0).unwrap();
    (ui, a)
}

fn rects(ui: &mut Ui, color: Color) -> Vec<Rect> {
    ui.draw_list()
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Rect { rect, color: c } if *c == color => Some(*rect),
            _ => None,
        })
        .collect()
}

fn status(ui: &mut Ui, id: WidgetId) -> (usize, usize) {
    let FindStatus { current, count } = ui.find_status(id).unwrap();
    (current, count)
}

#[test]
fn steps_go_round_and_count() {
    let (mut ui, a) = area("One one\nnone\ndone, ONE");
    assert!(ui.find_query(a).is_none() && status(&mut ui, a) == (0, 0));
    assert!(!ui.find_next(a, true).unwrap(), "nothing to look for");
    ui.set_find(a, "one", ANY).unwrap();
    assert_eq!(ui.find_query(a), Some(("one", ANY)));
    assert_eq!(status(&mut ui, a), (0, 5));
    let mut seen = Vec::new();
    for _ in 0..6 {
        assert!(ui.find_next(a, true).unwrap());
        seen.push((ui.text_selection(a).unwrap(), status(&mut ui, a).0));
    }
    assert_eq!(seen[..5], [((0, 3), 1), ((4, 7), 2), ((9, 12), 3), ((14, 17), 4), ((19, 22), 5)]);
    assert_eq!(seen[5], seen[0], "round the end");
    assert!(ui.find_next(a, false).unwrap());
    assert_eq!(ui.text_selection(a), Some((19, 22)), "and round the start");
    ui.find_next(a, false).unwrap();
    assert_eq!(ui.text_selection(a), Some((14, 17)));
    // From a caret between matches, either way.
    ui.set_text_selection(a, 8, 8).unwrap();
    assert_eq!(status(&mut ui, a), (0, 5));
    ui.find_next(a, false).unwrap();
    assert_eq!(ui.text_selection(a), Some((4, 7)));
    ui.set_text_selection(a, 8, 8).unwrap();
    ui.find_next(a, true).unwrap();
    assert_eq!(ui.text_selection(a), Some((9, 12)));
    // A longer query goes on from the match it has.
    ui.set_find(a, "o", ANY).unwrap();
    ui.set_text_selection(a, 12, 12).unwrap();
    ui.find_next(a, true).unwrap();
    assert_eq!(ui.text_selection(a), Some((14, 15)));
    ui.set_find(a, "one", ANY).unwrap();
    ui.find_next(a, true).unwrap();
    assert_eq!(ui.text_selection(a), Some((14, 17)));
    // Case and words; a selection made backwards is the same match.
    ui.set_find(a, "ONE", FindOptions { match_case: true, whole_word: false }).unwrap();
    assert_eq!(status(&mut ui, a), (0, 1));
    ui.set_find(a, "one", FindOptions { match_case: false, whole_word: true }).unwrap();
    ui.set_text_selection(a, 7, 4).unwrap();
    assert_eq!(status(&mut ui, a), (2, 3));
    ui.set_find(a, "nowhere", ANY).unwrap();
    assert!(!ui.find_next(a, true).unwrap() && !ui.find_next(a, false).unwrap());
    assert_eq!(ui.text_selection(a), Some((7, 4)), "no match: the selection stays");
    ui.set_find(a, "", ANY).unwrap();
    assert_eq!(ui.find_query(a), None);
    assert!(ui.poll().is_none(), "nothing queued");
}

#[test]
fn matches_follow_the_text() {
    let (mut ui, a) = area("red blue red");
    ui.set_find(a, "red", ANY).unwrap();
    assert_eq!(status(&mut ui, a).1, 2);
    ui.replace_range(a, 4, 8, "red\nred").unwrap();
    assert_eq!(status(&mut ui, a).1, 4);
    ui.undo(a).unwrap();
    assert_eq!(status(&mut ui, a).1, 2);
    ui.set_text(a, "Re\u{301}d\nbored, RED").unwrap();
    assert_eq!(status(&mut ui, a).1, 2);
    ui.focus(a).unwrap();
    ui.type_text(" red");
    assert_eq!(status(&mut ui, a).1, 3);
    // Across lines.
    ui.set_text(a, "a b\r\nc a b\nc").unwrap();
    ui.set_find(a, "B\r\nC", ANY).unwrap();
    assert_eq!(ui.find_query(a), Some(("B\nC", ANY)), "as typed text is taken");
    ui.set_text_selection(a, 0, 0).unwrap();
    ui.find_next(a, true).unwrap();
    assert_eq!((ui.text_selection(a), status(&mut ui, a)), (Some((2, 5)), (1, 2)));
    ui.find_next(a, false).unwrap();
    assert_eq!((ui.text_selection(a), status(&mut ui, a)), (Some((8, 11)), (2, 2)));
    ui.replace_range(a, 3, 4, " ").unwrap();
    assert_eq!(status(&mut ui, a).1, 1);
    // Text inputs too.
    let i = ui.add_text_input(ui.root(), "Stra\u{df}e strasse").unwrap();
    ui.set_find(i, "STRASSE", ANY).unwrap();
    assert_eq!(status(&mut ui, i), (0, 2));
    let l = ui.add_label(ui.root(), "x").unwrap();
    assert_eq!(ui.set_find(l, "x", ANY), Err(UiError::WrongKind));
    assert_eq!(ui.find_next(l, true), Err(UiError::WrongKind));
    assert_eq!(ui.replace_match(l, "x"), Err(UiError::WrongKind));
    assert_eq!(ui.replace_all(l, "x", false), Err(UiError::WrongKind));
    assert_eq!((ui.find_status(l), ui.find_query(l)), (None, None));
    ui.remove(l).unwrap();
    assert_eq!(ui.set_find(l, "x", ANY), Err(UiError::NoSuchWidget));
}

#[test]
fn matches_are_underlaid() {
    let (mut ui, a) = area("tea, coffee, TEA\nsteam\nnothing\ntea");
    let (m, c, s) = (ui.theme().find_match, ui.theme().find_current, ui.theme().selection);
    assert_eq!(rects(&mut ui, m), []);
    ui.set_find(a, "tea", ANY).unwrap();
    let all = rects(&mut ui, m);
    assert_eq!(all.len(), 4, "shown without the focus");
    assert!(all[0].y == all[1].y && all[0].x < all[1].x && all[2].y > all[1].y && all[3].y > all[2].y);
    assert_eq!(all[0].x, ui.rect(a).unwrap().x + ui.theme().text_input.padding.left as i32);
    ui.focus(a).unwrap();
    ui.find_next(a, true).unwrap();
    assert_eq!(rects(&mut ui, c), all[..1], "the one selected");
    assert_eq!((rects(&mut ui, m).len(), rects(&mut ui, s).len()), (3, 0), "in place of the selection's colour");
    ui.set_text_selection(a, 0, 4).unwrap();
    assert_eq!((rects(&mut ui, m).len(), rects(&mut ui, c).len(), rects(&mut ui, s).len()), (4, 0, 1));
    // Wrapped: one rectangle a row; scrolled: only what shows.
    ui.set_text(a, &"tea and biscuits ".repeat(400)).unwrap();
    ui.set_wrap(a, true).unwrap();
    ui.set_text_selection(a, 0, 0).unwrap();
    let n = rects(&mut ui, m).len();
    assert!((20..120).contains(&n), "{n}");
    ui.set_text_selection(a, 17 * 300, 17 * 300).unwrap();
    let view = ui.rect(a).unwrap();
    assert!(rects(&mut ui, m).iter().all(|r| r.y + r.h > view.y && r.y < view.y + view.h));
    assert_eq!(status(&mut ui, a), (0, 400));
    ui.find_next(a, true).unwrap();
    assert_eq!(status(&mut ui, a), (301, 400));
    assert_eq!(rects(&mut ui, c).len(), 1, "scrolled to");
    ui.set_find(a, "", ANY).unwrap();
    assert_eq!(rects(&mut ui, m), []);
}

#[test]
fn long_lines_in_chunks_show_the_same_matches() {
    let text = format!("{}\nend e", "some words, e\u{301} and 日本語 text; ".repeat(60));
    for wrap in [false, true] {
        let mut shown = Vec::new();
        for chunks in [(usize::MAX, 0), (64, 24)] {
            brightkiln::ui::set_text_chunks(chunks.0, chunks.1);
            let (mut ui, a) = area(&text);
            brightkiln::ui::set_text_chunks(0, 0);
            ui.set_wrap(a, wrap).unwrap();
            for q in ["e", "words, é", "本語 t"] {
                ui.set_find(a, q, ANY).unwrap();
                for at in [0, text.len() / 2] {
                    let at = text.floor_char_boundary(at);
                    ui.set_text_selection(a, at, at).unwrap();
                    ui.find_next(a, true).unwrap();
                    ui.layout();
                    let view = ui.rect(a).unwrap();
                    // Each match's parts joined, well inside the view.
                    let mut v: Vec<Rect> = Vec::new();
                    let color = ui.theme().find_match;
                    for r in rects(&mut ui, color) {
                        match v.last_mut() {
                            Some(p) if p.y == r.y && (p.x + p.w - r.x).abs() <= 1 => p.w = r.x + r.w - p.x,
                            _ => v.push(r),
                        }
                    }
                    v.retain(|r| r.x > view.x + 12 && r.x + r.w < view.x + view.w - 12);
                    shown.push((v, status(&mut ui, a)));
                }
            }
            ui.check_text_field(a).unwrap();
        }
        let (whole, parts) = shown.split_at(shown.len() / 2);
        for ((w, n), (p, k)) in whole.iter().zip(parts) {
            assert_eq!((w.len(), n), (p.len(), k));
            assert!(w.iter().zip(p).all(|(w, p)| (w.x - p.x).abs() <= 1 && w.y == p.y && (w.w - p.w).abs() <= 1));
        }
        assert!(whole.iter().any(|w| w.0.len() > 1));
    }
}

/// Fixed after 3a3: while composing, a line break's mark looked for the end of the line without the composition, so a
/// line laid out whole had none (and one in chunks took it from whichever chunk ended there).
#[test]
fn a_line_break_found_stays_marked_while_composing() {
    let text = format!("{}\nend", "some words ".repeat(9));
    for chunks in [(usize::MAX, 0), (64, 24)] {
        for wrap in [true, false] {
            brightkiln::ui::set_text_chunks(chunks.0, chunks.1);
            let (mut ui, a) = area(&text);
            brightkiln::ui::set_text_chunks(0, 0);
            ui.set_size(a, Size::Fixed(if wrap { 200.0 } else { 900.0 }), Size::Fixed(200.0)).unwrap();
            ui.set_wrap(a, wrap).unwrap();
            ui.set_find(a, "\n", ANY).unwrap();
            ui.focus(a).unwrap();
            let m = ui.theme().find_match;
            for at in [0, 93, 99] {
                ui.set_text_selection(a, at, at).unwrap();
                let before = rects(&mut ui, m);
                ui.ime_preedit("ab", None);
                let composing = rects(&mut ui, m);
                assert_eq!((before.len(), composing.len()), (1, 1), "chunks {chunks:?}, wrap {wrap}, at {at}");
                // After the composed text, which is in the line now.
                let moved = (composing[0].y, composing[0].x) > (before[0].y, before[0].x);
                assert!(moved, "{before:?} {composing:?}");
                ui.ime_cancel();
                assert_eq!(rects(&mut ui, m), before);
            }
        }
    }
}

#[test]
fn replacing_one_at_a_time() {
    let (mut ui, a) = area("cat, Cat, catalogue");
    ui.set_find(a, "cat", ANY).unwrap();
    assert!(!ui.replace_match(a, "dog").unwrap(), "no match selected: goes to the first");
    assert_eq!(ui.text_selection(a), Some((0, 3)));
    assert!(ui.replace_match(a, "concat").unwrap());
    assert_eq!(
        (ui.text(a), ui.text_selection(a)),
        (Some("concat, Cat, catalogue"), Some((8, 11))),
        "not in the new text"
    );
    assert!(ui.replace_match(a, "").unwrap());
    assert_eq!(ui.selected_text(a).as_deref(), Some("cat"));
    assert!(ui.replace_match(a, "DOG").unwrap());
    assert_eq!(ui.text(a), Some("concat, , DOGalogue"));
    assert_eq!(ui.text_selection(a), Some((3, 6)), "round the end");
    for want in ["concat, , catalogue", "concat, Cat, catalogue", "cat, Cat, catalogue"] {
        assert!(ui.undo(a).unwrap());
        assert_eq!(ui.text(a), Some(want));
    }
    assert!(!ui.undo(a).unwrap());
    // The same text: counted as replaced, but no undo step.
    ui.set_text_selection(a, 0, 3).unwrap();
    assert!(ui.replace_match(a, "cat").unwrap() && !ui.can_undo(a));
    assert_eq!(ui.text_selection(a), Some((5, 8)));
    // Past the character limit: nothing, not even part of it.
    ui.set_max_chars(a, Some(20)).unwrap();
    assert!(!ui.replace_match(a, "tiger").unwrap());
    assert_eq!((ui.text(a), ui.text_selection(a)), (Some("cat, Cat, catalogue"), Some((5, 8))));
    assert!(ui.replace_match(a, "lion").unwrap());
    assert!(ui.poll().is_none(), "nothing queued");
}

#[test]
fn replacing_all_is_one_step() {
    let (mut ui, a) = area("a1 a2\na3 b a4");
    ui.set_find(a, "A", ANY).unwrap();
    ui.set_text_selection(a, 4, 9).unwrap(); // "2", to just before "b"
    assert_eq!(ui.replace_all(a, "long\n", false).unwrap(), 4);
    assert_eq!(ui.text(a), Some("long\n1 long\n2\nlong\n3 b long\n4"));
    assert_eq!(ui.selected_text(a).as_deref(), Some("2\nlong\n3 "), "the selection on the same text");
    assert!(ui.undo(a).unwrap());
    assert_eq!((ui.text(a), ui.text_selection(a), ui.can_undo(a)), (Some("a1 a2\na3 b a4"), Some((4, 9)), false));
    assert!(ui.redo(a).unwrap());
    assert_eq!(ui.selected_text(a).as_deref(), Some("2\nlong\n3 "));
    ui.undo(a).unwrap();
    assert_eq!(ui.replace_all(a, "x", true).unwrap(), 1, "in the selection only");
    assert_eq!((ui.text(a), ui.selected_text(a).as_deref()), (Some("a1 a2\nx3 b a4"), Some("2\nx3 ")));
    assert_eq!(ui.replace_all(a, "x", true).unwrap(), 0);
    // A selection's end inside a match goes to the new text's end.
    ui.set_text(a, "abcd abcd").unwrap();
    ui.set_find(a, "abcd", ANY).unwrap();
    ui.set_text_selection(a, 2, 7).unwrap();
    assert_eq!(ui.replace_all(a, "xy", true).unwrap(), 0, "none wholly inside");
    assert_eq!(ui.replace_all(a, "xy", false).unwrap(), 2);
    assert_eq!((ui.text(a), ui.text_selection(a)), (Some("xy xy"), Some((2, 5))));
    // Replaced by itself: no step.
    ui.set_text(a, "xy xy").unwrap();
    ui.set_find(a, "xy", ANY).unwrap();
    assert_eq!((ui.replace_all(a, "xy", false).unwrap(), ui.can_undo(a)), (2, false));
    // As many as fit, whole.
    ui.set_max_chars(a, Some(8)).unwrap();
    assert_eq!(ui.replace_all(a, "four", false).unwrap(), 1);
    assert_eq!(ui.text(a), Some("four xy"));
    // Line breaks in an input are dropped, as typed ones are.
    let i = ui.add_text_input(ui.root(), "a-a").unwrap();
    ui.set_find(i, "-", ANY).unwrap();
    assert_eq!((ui.replace_all(i, "\n+\n", false).unwrap(), ui.text(i)), (1, Some("a+a")));
    // While composing, and Ctrl+Z after.
    ui.set_max_chars(a, None).unwrap();
    ui.focus(a).unwrap();
    ui.ime_preedit("か", None);
    assert_eq!(ui.replace_all(a, "five", false).unwrap(), 1);
    ui.draw_list();
    ui.check_text_field(a).unwrap();
    ui.ime_cancel();
    ui.key(BK_K_Z, true, Mods::CTRL);
    assert_eq!(ui.text(a), Some("four xy"));
    assert!(std::iter::from_fn(|| ui.poll()).all(|e| e.kind == UiEventKind::Changed && e.widget == a));
}

#[test]
fn a_rich_area_keeps_the_style_replaced() {
    let mut ui = Ui::new(400, 300);
    let mut r = RichText::plain("one bold, plain one link\none");
    r.push_span(4..8, Style::new().weight(FontWeight::bold())).unwrap();
    r.push_span(0..3, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    r.push_tagged_span(20..24, Style::new(), 7).unwrap();
    let a = ui.add_rich_text_area(ui.root(), &r).unwrap();
    let given = ui.rich_text(a).unwrap().clone();
    let look = |ui: &mut Ui, at: usize| {
        let s = ui.text_style_at(a, at, at + 1).unwrap();
        (s.font_weight == Some(FontWeight::Absolute(700.0)), s.color == Some([1.0, 0.0, 0.0, 1.0]))
    };
    ui.set_find(a, "one", ANY).unwrap();
    assert_eq!(ui.replace_all(a, "eleven", false).unwrap(), 3);
    assert_eq!(ui.text(a), Some("eleven bold, plain eleven link\neleven"));
    assert_eq!(
        [0, 5, 6, 7, 10, 19, 31].map(|i| look(&mut ui, i)),
        [(false, true), (false, true), (false, false), (true, false), (true, false), (false, false), (false, false)]
    );
    let tag = |ui: &Ui| ui.rich_text(a).unwrap().spans().iter().find(|s| s.tag == 7).map(|s| s.range.clone());
    assert_eq!(tag(&ui), Some(26..30));
    let done = ui.rich_text(a).unwrap().clone();
    ui.undo(a).unwrap();
    assert_eq!(ui.rich_text(a), Some(&given));
    ui.redo(a).unwrap();
    assert_eq!(ui.rich_text(a), Some(&done));
    ui.undo(a).unwrap();
    // Across a style's edge and a link's: the first character's of each, one at a time.
    ui.set_find(a, "ld, p", ANY).unwrap();
    ui.find_next(a, true).unwrap();
    assert!(ui.replace_match(a, "XY").unwrap());
    assert_eq!((look(&mut ui, 6).0, look(&mut ui, 7).0, look(&mut ui, 8).0), (true, true, false));
    ui.set_find(a, "link", ANY).unwrap();
    ui.find_next(a, true).unwrap();
    assert!(ui.replace_match(a, "page").unwrap());
    assert!(tag(&ui).is_some_and(|r| ui.text(a).unwrap()[r] == *"page"), "a link stays one");
    ui.check_text_field(a).unwrap();
}

/// Random texts, queries and steps against `unicode::find` and plain strings.
#[test]
fn random_steps_match_plain_text() {
    let words = ["a", "A", "ab", "b\n", "\n", "é", "e\u{301}", "e", "ß", "ss", " ", "'", "日", "aa", ""];
    let mut x = 0x2468_1357u32;
    let mut rnd = |n: usize| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as usize % n
    };
    let mut replaced = 0;
    for round in 0..400 {
        let rich = round % 2 == 1;
        let mut make = |n: usize| (0..n).map(|_| words[rnd(words.len())]).collect::<String>();
        let (text, mut query) = (make(16), make(2));
        let (mut ui, a) = area(&text);
        if rich {
            let mut r = RichText::plain(&text);
            let m = text.floor_char_boundary(text.len() / 2);
            r.push_tagged_span(0..m, Style::new().weight(FontWeight::bold()), 3).unwrap();
            ui.set_rich_text(a, &r).unwrap();
        }
        let mut o = ANY;
        ui.set_find(a, &query, o).unwrap();
        for _ in 0..12 {
            let t = ui.text(a).unwrap().to_string();
            let hits: Vec<_> = unicode::find(&t, &query, o).map(|r| (r.start, r.end)).collect();
            let (p, q) = (t.floor_char_boundary(rnd(t.len() + 1)), t.floor_char_boundary(rnd(t.len() + 1)));
            match rnd(6) {
                0 => {
                    query = (0..1 + rnd(2)).map(|_| words[rnd(words.len())]).collect();
                    o = FindOptions { match_case: rnd(2) == 0, whole_word: rnd(3) == 0 };
                    ui.set_find(a, &query, o).unwrap();
                }
                1 => ui.replace_range(a, p.min(q), p.max(q), words[rnd(words.len())]).unwrap(),
                2 => {
                    ui.undo(a).unwrap();
                }
                3 => {
                    ui.set_text_selection(a, p, q).unwrap();
                    let (s, e) = (p.min(q), p.max(q));
                    let on = hits.contains(&(s, e));
                    let next = hits.iter().find(|h| h.0 >= if on { e } else { s }).or(hits.first()).copied();
                    let want = next.unwrap_or((p, q));
                    assert_eq!(ui.find_next(a, true).unwrap(), next.is_some());
                    assert_eq!(ui.text_selection(a), Some(want), "{query:?} from {p},{q} in {t:?}");
                }
                4 => {
                    let with = words[rnd(words.len())];
                    ui.set_text_selection(a, p, q).unwrap();
                    let inside = rnd(2) == 0;
                    let mut want = t.clone();
                    let some: Vec<_> =
                        hits.iter().filter(|h| !inside || (h.0 >= p.min(q) && h.1 <= p.max(q))).collect();
                    for h in some.iter().rev() {
                        want.replace_range(h.0..h.1, with);
                    }
                    assert_eq!(ui.replace_all(a, with, inside).unwrap(), some.len());
                    assert_eq!(ui.text(a), Some(want.as_str()));
                    replaced += some.len();
                }
                _ => {
                    let with = words[rnd(words.len())];
                    ui.find_next(a, rnd(2) == 0).unwrap();
                    let sel = ui.text_selection(a).unwrap();
                    let mut want = t.clone();
                    if !hits.is_empty() {
                        want.replace_range(sel.0..sel.1, with);
                    }
                    assert_eq!(ui.replace_match(a, with).unwrap(), !hits.is_empty());
                    assert_eq!(ui.text(a), Some(want.as_str()));
                }
            }
            let t = ui.text(a).unwrap().to_string();
            let hits: Vec<_> = unicode::find(&t, &query, o).map(|r| (r.start, r.end)).collect();
            let (s, e) = ui.text_selection(a).unwrap();
            let current = hits.iter().position(|h| *h == (s.min(e), s.max(e))).map_or(0, |i| i + 1);
            assert_eq!(status(&mut ui, a), (current, hits.len()), "{query:?} in {t:?}");
            ui.draw_list();
            ui.check_text_field(a).unwrap();
        }
        let last = (ui.text(a).unwrap().to_string(), ui.rich_text(a).cloned());
        let steps = std::iter::from_fn(|| ui.undo(a).unwrap().then_some(())).count();
        (0..steps).for_each(|_| assert!(ui.redo(a).unwrap()));
        assert_eq!((ui.text(a).unwrap().to_string(), ui.rich_text(a).cloned()), last);
    }
    assert!(replaced > 100, "{replaced}");
}

#[test]
fn replacing_many_takes_linear_time() {
    let mut ui = Ui::new(400, 300);
    let text = "one two\n".repeat(100_000);
    let a = ui.add_text_area(ui.root(), &text).unwrap();
    ui.set_find(a, "o", ANY).unwrap();
    assert_eq!(status(&mut ui, a).1, 200_000);
    assert_eq!(ui.replace_all(a, "00", false).unwrap(), 200_000);
    assert_eq!(ui.text(a).map(|t| &t[..20]), Some("00ne tw00\n00ne tw00\n"));
}
