//! Widget animation: easing, fixed-step sequences, cancel/finish/replace, draw-time offset, opacity and tint, size
//! relayout, scroll and slider values, AnimDone order, the theme's transitions, immediate style, a proptest of
//! random interleavings against a model, and the software golden image (mid-animation).
//! Regenerate the image with `BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_anim -- golden`.
#![allow(clippy::field_reassign_with_default)]

#[path = "support/ui_anim_scene.rs"]
mod ui_anim_scene;

use brightkiln::ui::{Anim, AnimId, AnimProp, DrawCmd, Ease, Size, Theme, Ui, UiError, UiEvent, UiEventKind, WidgetId};
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

const EASES: [Ease; 6] = [Ease::Linear, Ease::InQuad, Ease::OutQuad, Ease::InOutQuad, Ease::OutBack, Ease::Step];

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn done(widget: WidgetId, anim: AnimId) -> UiEvent {
    UiEvent { widget, kind: UiEventKind::AnimDone { anim } }
}

fn rects(cmds: &[DrawCmd], color: Color) -> Vec<Rect> {
    cmds.iter()
        .filter_map(|c| match c {
            DrawCmd::Rect { rect, color: c } if *c == color => Some(*rect),
            _ => None,
        })
        .collect()
}

#[test]
fn easing_endpoints_and_monotonicity() {
    for e in EASES {
        assert_eq!((e.apply(0.0), e.apply(1.0)), (0.0, 1.0), "{e:?}");
        assert_eq!((e.apply(-1.0), e.apply(2.0), e.apply(f32::NAN)), (0.0, 1.0, 0.0), "{e:?}");
        let vals: Vec<f32> = (0..=1000).map(|i| e.apply(i as f32 / 1000.0)).collect();
        if e != Ease::OutBack {
            assert!(vals.windows(2).all(|w| w[0] <= w[1]), "{e:?} is monotonic");
            assert!(vals.iter().all(|v| (0.0..=1.0).contains(v)), "{e:?} stays in 0..=1");
        }
    }
    assert!((0..1000).any(|i| Ease::OutBack.apply(i as f32 / 1000.0) > 1.05));
    assert_eq!(Ease::InOutQuad.apply(0.5), 0.5);
    assert_eq!(Ease::default(), Ease::OutQuad);
}

#[test]
fn steps_advance_a_closed_form_and_split_steps_agree() {
    let mut ui = Ui::new(200, 100);
    let b = ui.add_button(ui.root(), "B").unwrap();
    let a = ui.animate(b, Anim::opacity(0.0, 1.0).ease(Ease::Linear)).unwrap();
    assert_eq!(a, AnimId(1));
    assert!(ui.animating(b));
    for (i, want) in [0.75f32, 0.5, 0.25].into_iter().enumerate() {
        ui.step(0.25).unwrap();
        assert_eq!(ui.anim_value(b, AnimProp::Opacity).unwrap()[0], want, "step {i}");
        assert!(events(&mut ui).is_empty());
    }
    ui.step(0.25).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Opacity).unwrap()[0], 0.0);
    assert_eq!(events(&mut ui), vec![done(b, a)]);
    assert!(!ui.animating(b));

    // One step of 2 dt gives exactly what two steps of dt give, for every easing.
    for e in EASES {
        let run = |halves: bool| {
            let mut ui = Ui::new(200, 100);
            let b = ui.add_button(ui.root(), "B").unwrap();
            ui.step(0.37).unwrap();
            ui.animate(b, Anim::offset(13.0, -7.5, 0.9).ease(e).delay(0.1)).unwrap();
            let mut out = Vec::new();
            for _ in 0..40 {
                let dt = 1.0f32 / 60.0;
                if halves {
                    ui.step(dt).unwrap();
                    ui.step(dt).unwrap();
                } else {
                    ui.step(2.0 * dt).unwrap();
                }
                out.push(ui.anim_value(b, AnimProp::Offset).unwrap().map(f32::to_bits));
            }
            out
        };
        assert_eq!(run(true), run(false), "{e:?}");
    }
}

#[test]
fn delay_waits_and_zero_duration_jumps() {
    let mut ui = Ui::new(200, 100);
    let b = ui.add_button(ui.root(), "B").unwrap();
    let a = ui.animate(b, Anim::offset(10.0, 0.0, 0.0).delay(0.5)).unwrap();
    ui.step(0.25).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset), Some([0.0; 4]));
    assert!(ui.animating(b));
    ui.step(0.25).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset), Some([10.0, 0.0, 0.0, 0.0]));
    assert_eq!(events(&mut ui), vec![done(b, a)]);
    let c = ui.animate(b, Anim::opacity(0.5, 0.0)).unwrap();
    ui.step(0.0).unwrap(); // even a step of 0 ends it
    assert_eq!(ui.anim_value(b, AnimProp::Opacity).unwrap()[0], 0.5);
    assert_eq!(events(&mut ui), vec![done(b, c)]);
}

#[test]
fn cancel_finish_and_replace() {
    let mut ui = Ui::new(200, 100);
    let b = ui.add_button(ui.root(), "B").unwrap();
    ui.animate(b, Anim::offset(100.0, 0.0, 1.0).ease(Ease::Linear)).unwrap();
    ui.step(0.5).unwrap();
    ui.cancel_anim(b, AnimProp::Offset).unwrap();
    ui.step(0.5).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset).unwrap()[0], 50.0); // stays where it was
    assert!(events(&mut ui).is_empty() && !ui.animating(b));
    ui.cancel_anim(b, AnimProp::Tint).unwrap(); // nothing to cancel is fine

    // Replacing starts from the current value; the replaced one ends with no event.
    let first = ui.animate(b, Anim::offset(0.0, 0.0, 1.0).ease(Ease::Linear)).unwrap();
    ui.step(0.5).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset).unwrap()[0], 25.0);
    let second = ui.animate(b, Anim::offset(125.0, 10.0, 1.0).ease(Ease::Linear)).unwrap();
    assert!(second > first);
    ui.step(0.5).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset).unwrap()[..2], [75.0, 5.0]);

    // Finishing jumps every animation of the widget to its end, with events in the order they started.
    let fade = ui.animate(b, Anim::opacity(0.25, 5.0)).unwrap();
    ui.finish_anims(b).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Offset).unwrap()[..2], [125.0, 10.0]);
    assert_eq!(ui.anim_value(b, AnimProp::Opacity).unwrap()[0], 0.25);
    assert_eq!(events(&mut ui), vec![done(b, second), done(b, fade)]);
    assert!(!ui.animating(b));
    ui.step(1.0).unwrap();
    assert!(events(&mut ui).is_empty());
}

#[test]
fn anim_done_order_is_start_order_across_widgets() {
    let mut ui = Ui::new(200, 100);
    let (x, y) = (ui.add_button(ui.root(), "X").unwrap(), ui.add_button(ui.root(), "Y").unwrap());
    let a = ui.animate(y, Anim::opacity(0.5, 0.3)).unwrap();
    let b = ui.animate(x, Anim::offset(1.0, 1.0, 0.1)).unwrap();
    let c = ui.animate(x, Anim::tint(Color::new(1, 2, 3, 4), 0.2)).unwrap();
    let d = ui.animate(y, Anim::offset(5.0, 0.0, 2.0)).unwrap();
    ui.step(1.0).unwrap();
    assert_eq!(events(&mut ui), vec![done(y, a), done(x, b), done(x, c)]);
    ui.step(1.0).unwrap();
    assert_eq!(events(&mut ui), vec![done(y, d)]);
}

#[test]
fn errors_and_removed_widgets() {
    let mut ui = Ui::new(200, 100);
    let b = ui.add_button(ui.root(), "B").unwrap();
    let iv = |w| Err(UiError::InvalidValue(w));
    assert_eq!(ui.animate(b, Anim::opacity(1.5, 1.0)), iv("opacity from 0 to 1"));
    assert_eq!(ui.animate(b, Anim::opacity(0.5, -1.0)), iv("an animation's duration and delay are 0 to 1e6 seconds"));
    assert!(ui.animate(b, Anim::opacity(0.5, 1.0).delay(f32::NAN)).is_err());
    assert_eq!(ui.animate(b, Anim::offset(f32::INFINITY, 0.0, 1.0)), iv("an offset is within 1e6"));
    assert_eq!(
        ui.animate(b, Anim::new(AnimProp::Tint, [0.0, 0.0, 0.0, 256.0], 1.0)),
        iv("tint channels from 0 to 255")
    );
    assert_eq!(ui.animate(b, Anim::size(-1.0, 5.0, 1.0)), iv("sizes from 0 to 1e6"));
    assert_eq!(ui.animate(b, Anim::value(1.0, 1.0)), Err(UiError::WrongKind));
    assert_eq!(ui.animate(b, Anim::scroll(1.0, 1.0, 1.0)), Err(UiError::WrongKind));
    let root = ui.root();
    assert_eq!(ui.animate(root, Anim::size(10.0, 10.0, 1.0)), Err(UiError::Root));
    assert!(ui.animate(root, Anim::opacity(0.5, 1.0)).is_ok());
    let s = ui.add_scroll(ui.root()).unwrap();
    assert_eq!(ui.animate(s, Anim::scroll(-1.0, 0.0, 1.0)), iv("a scroll offset is 0 or more"));
    // Nothing started by a failed call: ids keep counting from the last good one.
    assert_eq!(ui.animate(b, Anim::opacity(0.5, 1.0)), Ok(AnimId(2)));
    ui.remove(b).unwrap();
    assert!(!ui.animating(b));
    assert_eq!(ui.animate(b, Anim::opacity(0.5, 1.0)), Err(UiError::NoSuchWidget));
    assert_eq!(ui.cancel_anim(b, AnimProp::Opacity), Err(UiError::NoSuchWidget));
    assert_eq!(ui.finish_anims(b), Err(UiError::NoSuchWidget));
    assert_eq!(ui.anim_value(b, AnimProp::Opacity), None);
    ui.step(2.0).unwrap();
    assert_eq!(events(&mut ui), vec![done(root, AnimId(1))]); // the removed widget's animation ended silently
}

#[test]
fn offset_and_opacity_apply_to_the_widget_and_its_children_when_drawn() {
    let mut ui = Ui::new(300, 200);
    ui.set_scale(2.0).unwrap();
    let col = ui.add_column(ui.root()).unwrap();
    let b = ui.add_button(col, "B").unwrap();
    let bg = ui.theme().button.normal.background;
    let before = rects(ui.draw_list(), bg);
    assert_eq!(before.len(), 1);
    ui.animate(col, Anim::offset(10.0, 5.0, 0.0)).unwrap();
    ui.animate(b, Anim::offset(-1.0, 0.0, 0.0)).unwrap();
    ui.step(0.0).unwrap();
    let after = rects(ui.draw_list(), bg);
    assert_eq!(after, vec![Rect { x: before[0].x + 18, y: before[0].y + 10, ..before[0] }]);
    // Hit tests stay with the layout: a press where the button is laid out still clicks it.
    let r = ui.rect(b).unwrap();
    ui.pointer_button(1, true, r.x + 1, r.y + 1);
    ui.pointer_button(1, false, r.x + 1, r.y + 1);
    assert!(ui.clicked(b));
    ui.pointer_moved(-100, -100);

    ui.animate(col, Anim::opacity(0.5, 0.0)).unwrap();
    ui.animate(b, Anim::opacity(0.5, 0.0)).unwrap();
    ui.step(0.0).unwrap();
    let cmds = ui.draw_list().to_vec();
    let a = |v: u8| ((v as u32 * 128) as f64 / 255.0).round() as u8; // alpha times 128 / 255, rounded
    let faded = Color { a: a(a(bg.a)), ..bg };
    assert_eq!(rects(&cmds, faded).len(), 1);
    let text = cmds.iter().find_map(|c| match c {
        DrawCmd::Text { color, .. } => Some(*color),
        _ => None,
    });
    let t = ui.theme().button.normal.text;
    assert_eq!(text, Some(Color { a: a(a(t.a)), ..t }));
}

#[test]
fn tint_mixes_the_background_in_every_state() {
    let mut ui = Ui::new(200, 100);
    let b = ui.add_button(ui.root(), "B").unwrap();
    ui.animate(b, Anim::tint(Color::new(255, 0, 0, 255), 1.0).ease(Ease::Linear)).unwrap();
    ui.step(1.0).unwrap();
    assert_eq!(rects(ui.draw_list(), Color::new(255, 0, 0, 255)).len(), 1);
    let r = ui.rect(b).unwrap();
    ui.pointer_moved(r.x + 1, r.y + 1);
    assert_eq!(rects(ui.draw_list(), Color::new(255, 0, 0, 255)).len(), 1);
    // Back to no tint: only the strength moves.
    ui.animate(b, Anim::tint(Color::new(0, 0, 0, 0), 1.0).ease(Ease::Linear)).unwrap();
    ui.step(0.5).unwrap();
    assert_eq!(ui.anim_value(b, AnimProp::Tint), Some([255.0, 0.0, 0.0, 127.5]));
    ui.step(0.5).unwrap();
    let hovered = ui.theme().button.hovered.background;
    assert_eq!(rects(ui.draw_list(), hovered).len(), 1);
}

#[test]
fn size_relayouts_each_step() {
    let mut ui = Ui::new(400, 200);
    let b = ui.add_button(ui.root(), "Grow").unwrap();
    ui.layout();
    let r0 = ui.rect(b).unwrap();
    ui.animate(b, Anim::size(200.0, 40.0, 1.0).ease(Ease::Linear)).unwrap();
    ui.step(0.5).unwrap();
    ui.layout();
    let mid = ui.rect(b).unwrap();
    assert_eq!(mid.w, ((r0.w as f32 + 200.0) / 2.0).round() as i32);
    assert_eq!(mid.h, ((r0.h as f32 + 40.0) / 2.0).round() as i32);
    ui.step(0.5).unwrap();
    ui.layout();
    assert_eq!((ui.rect(b).unwrap().w, ui.rect(b).unwrap().h), (200, 40));
    assert_eq!(ui.size(b), Some((Size::Fixed(200.0), Size::Fixed(40.0))));
}

#[test]
fn scroll_and_slider_values_and_the_user_takes_over() {
    let mut ui = Ui::new(200, 100);
    let s = ui.add_slider(ui.root(), 0.0, 10.0, 0.0).unwrap();
    ui.set_slider_step(s, Some(3.0)).unwrap();
    let a = ui.animate(s, Anim::value(8.0, 1.0).ease(Ease::Linear)).unwrap(); // snapped to 9
    ui.step(0.5).unwrap();
    assert_eq!(ui.value(s), Some(4.5)); // between steps while moving
    ui.step(0.5).unwrap();
    assert_eq!(ui.value(s), Some(9.0));
    assert_eq!(events(&mut ui), vec![done(s, a)]); // and no Changed
    ui.animate(s, Anim::value(0.0, 1.0)).unwrap();
    ui.step(0.25).unwrap();
    ui.layout();
    let r = ui.rect(s).unwrap();
    ui.pointer_button(1, true, r.x + r.w - 2, r.y + r.h / 2); // the user drags: the animation stops
    ui.pointer_button(1, false, r.x + r.w - 2, r.y + r.h / 2);
    assert!(!ui.animating(s));

    let mut ui = Ui::new(200, 100);
    let sc = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(sc, Size::Fixed(100.0), Size::Fixed(50.0)).unwrap();
    let inner = ui.add_column(sc).unwrap();
    ui.set_size(inner, Size::Fixed(100.0), Size::Fixed(500.0)).unwrap();
    ui.layout();
    ui.animate(sc, Anim::scroll(0.0, 200.0, 1.0).ease(Ease::Linear)).unwrap();
    ui.step(0.5).unwrap();
    assert_eq!(ui.scroll_offset(sc), Some((0.0, 100.0)));
    ui.layout();
    let r = ui.rect(sc).unwrap();
    ui.pointer_wheel(0.0, -1.0, r.x + 5, r.y + 5);
    assert!(!ui.animating(sc));
}

#[test]
fn theme_transitions_are_off_by_default_and_run_on_step_when_on() {
    let mut ui = Ui::new(300, 200);
    let b = ui.add_button(ui.root(), "B").unwrap();
    ui.layout();
    let r = ui.rect(b).unwrap();
    let style = ui.theme().button;
    ui.pointer_moved(r.x + 1, r.y + 1);
    assert_eq!(rects(ui.draw_list(), style.hovered.background).len(), 1); // at once by default

    let theme = Theme { hover_fade: 1.0, ..Theme::default() };
    ui.set_theme(theme).unwrap();
    ui.draw_list(); // seen hovered
    ui.pointer_moved(-50, -50);
    ui.draw_list();
    assert!(rects(ui.draw_list(), style.normal.background).is_empty()); // still the hovered colour
    for _ in 0..10 {
        ui.step(0.1).unwrap();
    }
    assert_eq!(rects(ui.draw_list(), style.normal.background).len(), 1);

    // Tab slide: the newly shown page starts a page's width to the side and slides back.
    let mut ui = Ui::new(300, 200);
    ui.set_theme(Theme { tab_slide: 0.5, ..Theme::default() }).unwrap();
    let tabs = ui.add_tabs(ui.root()).unwrap();
    ui.set_size(tabs, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let p1 = ui.add_column(tabs).unwrap();
    let p2 = ui.add_column(tabs).unwrap();
    ui.draw_list();
    ui.select_tab(p2).unwrap();
    ui.draw_list();
    let w = ui.rect(p2).unwrap().w as f32;
    assert!((ui.anim_value(p2, AnimProp::Offset).unwrap()[0] - w).abs() <= 1.0 && w > 100.0);
    assert!(ui.animating(p2));
    ui.step(0.5).unwrap();
    assert_eq!(ui.anim_value(p2, AnimProp::Offset), Some([0.0; 4]));
    ui.select_tab(p1).unwrap();
    ui.draw_list();
    assert!(ui.anim_value(p1, AnimProp::Offset).unwrap()[0] < 0.0); // earlier pages come from the left
    assert!(events(&mut ui).is_empty()); // built-in transitions queue nothing

    // Floating window fade.
    use brightkiln::ui::DockTarget;
    let mut ui = Ui::new(400, 300);
    let dock = ui.add_dock(ui.root()).unwrap();
    ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.add_dock_panel(dock, "a", "A").unwrap();
    let pb = ui.add_dock_panel(dock, "b", "B").unwrap();
    ui.set_theme(Theme { float_fade: 0.25, ..Theme::default() }).unwrap();
    ui.draw_list();
    ui.dock_move(pb, DockTarget::Float { rect: (20.0, 20.0, 120.0, 80.0) }).unwrap();
    ui.draw_list();
    let f = ui.dock_floats(dock)[0];
    assert_eq!(ui.anim_value(f, AnimProp::Opacity).unwrap()[0], 0.0);
    ui.step(0.25).unwrap();
    assert_eq!(ui.anim_value(f, AnimProp::Opacity).unwrap()[0], 1.0);
    assert!(events(&mut ui).iter().all(|e| !matches!(e.kind, UiEventKind::AnimDone { .. })));
}

#[test]
fn theme_text_holds_the_transitions() {
    let t = Theme { hover_fade: 0.15, tab_slide: 0.25, float_fade: 0.5, ..Theme::default() };
    let text = t.to_text();
    assert!(
        text.ends_with("hover_fade = 0.15\ntab_slide = 0.25\nfloat_fade = 0.5\ncaret_blink = 0.5\ncaret_width = 1\n")
    );
    assert_eq!(Theme::from_text(&text), Ok(t));
    let mut ui = Ui::new(10, 10);
    let bad = Theme { tab_slide: -1.0, ..Theme::default() };
    assert_eq!(ui.set_theme(bad), Err(UiError::InvalidValue("transition durations from 0 to 1e6 seconds")));
}

#[test]
fn immediate_animations_start_once_per_target() {
    let mut ui = Ui::new(200, 100);
    let panel = ui.add_column(ui.root()).unwrap();
    assert!(matches!(ui.imm_animate(Anim::opacity(0.5, 1.0)), Err(UiError::Immediate(_))));
    let mut ids = Vec::new();
    let frame = |ui: &mut Ui, to: f32| {
        ui.imm_begin(panel).unwrap();
        assert!(matches!(ui.imm_animate(Anim::opacity(0.5, 1.0)), Err(UiError::Immediate(_))));
        ui.imm_label("hi").unwrap();
        ui.imm_animate(Anim::opacity(to, 0.5)).unwrap();
        ui.imm_end().unwrap();
        ui.draw_list();
        ui.step(0.1).unwrap();
        events(ui)
    };
    for _ in 0..8 {
        ids.extend(frame(&mut ui, 0.5));
    }
    let label = ui.children(panel).unwrap()[0];
    assert_eq!(ids, vec![done(label, AnimId(1))]);
    assert_eq!(ui.anim_value(label, AnimProp::Opacity).unwrap()[0], 0.5);
    frame(&mut ui, 1.0);
    assert!(ui.animating(label));
}

#[test]
fn same_steps_give_the_same_draw_lists() {
    let run = || {
        let mut ui = ui_anim_scene::scene();
        let mut lists = vec![ui.draw_list().to_vec()];
        for _ in 0..5 {
            ui.step(0.1).unwrap();
            lists.push(ui.draw_list().to_vec());
        }
        lists
    };
    assert_eq!(run(), run());
}

#[test]
fn golden_image() {
    let mut ui = ui_anim_scene::scene();
    let mut s = Surface::new(ui_anim_scene::W, ui_anim_scene::H);
    s.fill(Color::new(40, 60, 70, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_anim.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_anim.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_anim.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_anim: {other:?}; actual saved to target/golden-failures");
        }
    }
}

// ---- a proptest of random interleavings against a model

#[derive(Clone, Debug)]
enum Op {
    Animate { w: usize, prop: usize, to: f32, duration: f32, delay: f32, ease: usize },
    Step(f32),
    Cancel { w: usize, prop: usize },
    Finish(usize),
}

const PROPS: [AnimProp; 3] = [AnimProp::Offset, AnimProp::Opacity, AnimProp::Value];
const TIMES: [f32; 5] = [0.0, 1.0 / 60.0, 0.05, 0.1, 0.25];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0..3usize, 0..3usize, 0.0f32..=1.0, 0..5usize, 0..3usize, 0..6usize).prop_map(
            |(w, prop, to, d, delay, ease)| Op::Animate { w, prop, to, duration: TIMES[d], delay: TIMES[delay], ease }
        ),
        4 => (0..5usize).prop_map(|i| Op::Step(TIMES[i])),
        1 => (0..3usize, 0..3usize).prop_map(|(w, prop)| Op::Cancel { w, prop }),
        1 => (0..3usize).prop_map(Op::Finish),
    ]
}

/// A running animation in the model.
struct Run {
    id: u32,
    start: f64,
    delay: f32,
    duration: f32,
    to: f32,
}

fn check_model(ops: &[Op]) -> Result<(), TestCaseError> {
    let make = || {
        let mut ui = Ui::new(300, 200);
        let ws: Vec<WidgetId> = (0..3).map(|_| ui.add_slider(ui.root(), 0.0, 1.0, 0.5).unwrap()).collect();
        (ui, ws)
    };
    let (mut ui, ws) = make();
    let (mut split, _) = make(); // the same, with every step taken as two halves
    let mut runs: BTreeMap<(usize, usize), Run> = BTreeMap::new();
    let mut known: BTreeMap<(usize, usize), f32> = BTreeMap::new(); // values set by an animation's end
    let (mut time, mut next) = (0.0f64, 0u32);
    for op in ops {
        let mut want = Vec::new();
        match *op {
            Op::Animate { w, prop, to, duration, delay, ease } => {
                let a = Anim::new(PROPS[prop], [to, to, 0.0, 0.0], duration).delay(delay).ease(EASES[ease]);
                let id = ui.animate(ws[w], a).unwrap();
                prop_assert_eq!(split.animate(ws[w], a).unwrap(), id);
                next += 1;
                prop_assert_eq!(id, AnimId(next));
                runs.insert((w, prop), Run { id: next, start: time, delay, duration, to });
                known.remove(&(w, prop));
            }
            Op::Step(dt) => {
                ui.step(dt).unwrap();
                split.step(dt / 2.0).unwrap();
                split.step(dt / 2.0).unwrap();
                time += dt as f64;
                let ended: Vec<(usize, usize)> = runs
                    .iter()
                    .filter(|(_, r)| (time - r.start) - r.delay as f64 >= r.duration as f64)
                    .map(|(&k, _)| k)
                    .collect();
                let mut ended: Vec<(u32, usize, usize, f32)> = ended
                    .into_iter()
                    .map(|k| {
                        let r = runs.remove(&k).unwrap();
                        (r.id, k.0, k.1, r.to)
                    })
                    .collect();
                ended.sort_by_key(|e| e.0);
                for (id, w, p, to) in ended {
                    want.push(done(ws[w], AnimId(id)));
                    known.insert((w, p), to);
                }
            }
            Op::Cancel { w, prop } => {
                ui.cancel_anim(ws[w], PROPS[prop]).unwrap();
                split.cancel_anim(ws[w], PROPS[prop]).unwrap();
                runs.remove(&(w, prop));
            }
            Op::Finish(w) => {
                ui.finish_anims(ws[w]).unwrap();
                split.finish_anims(ws[w]).unwrap();
                let mut mine: Vec<(u32, usize, f32)> =
                    (0..3).filter_map(|p| runs.remove(&(w, p)).map(|r| (r.id, p, r.to))).collect();
                mine.sort_by_key(|e| e.0);
                for (id, p, to) in mine {
                    want.push(done(ws[w], AnimId(id)));
                    known.insert((w, p), to);
                }
            }
        }
        prop_assert_eq!(events(&mut ui), want.clone());
        let mut got_split = events(&mut split);
        got_split.sort_by_key(|e| match e.kind {
            UiEventKind::AnimDone { anim } => anim,
            _ => AnimId(0),
        });
        let mut want_sorted = want;
        want_sorted.sort_by_key(|e| match e.kind {
            UiEventKind::AnimDone { anim } => anim,
            _ => AnimId(0),
        });
        prop_assert_eq!(got_split, want_sorted);
        for (w, &id) in ws.iter().enumerate() {
            prop_assert_eq!(ui.animating(id), (0..3).any(|p| runs.contains_key(&(w, p))));
            for (p, &prop) in PROPS.iter().enumerate() {
                let v = ui.anim_value(id, prop).unwrap();
                prop_assert_eq!(v.map(f32::to_bits), split.anim_value(id, prop).unwrap().map(f32::to_bits));
                if let Some(&to) = known.get(&(w, p)) {
                    prop_assert_eq!(v[0], to);
                }
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn random_interleavings_match_the_model(ops in prop::collection::vec(op(), 1..60)) {
        check_model(&ops)?;
    }
}
