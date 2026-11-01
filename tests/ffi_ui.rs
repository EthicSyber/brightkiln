//! The UI C API against the Rust one: random trees built through C lay out exactly as in Rust, random input gives
//! the same events, focus and values, the draw list and the drawn pixels match, and every call checks its handle,
//! ids, pointers and values.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

#[path = "support/ui_scene.rs"]
mod ui_scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{Align, Anchor, DrawCmd, Edges, Size, Ui, UiEventKind, WidgetId, WidgetKind};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn new_ui(w: u32, h: u32) -> *mut BkUi {
    let mut ui = null_mut();
    assert_eq!(unsafe { bk_ui_new(w, h, &mut ui) }, BK_OK);
    ui
}

fn csize(sz: Size) -> BkUiSize {
    match sz {
        Size::Fit => BkUiSize { kind: BK_UI_SIZE_FIT, value: 0.0 },
        Size::Fixed(v) => BkUiSize { kind: BK_UI_SIZE_FIXED, value: v },
        Size::Fill(v) => BkUiSize { kind: BK_UI_SIZE_FILL, value: v },
    }
}

fn cedges(e: Edges) -> BkUiEdges {
    BkUiEdges { left: e.left, top: e.top, right: e.right, bottom: e.bottom }
}

fn calign(a: Align) -> u32 {
    match a {
        Align::Start => BK_UI_ALIGN_START,
        Align::Center => BK_UI_ALIGN_CENTER,
        Align::End => BK_UI_ALIGN_END,
        Align::Stretch => BK_UI_ALIGN_STRETCH,
    }
}

const ANCHORS: [Anchor; 9] = [
    Anchor::TopLeft,
    Anchor::Top,
    Anchor::TopRight,
    Anchor::Left,
    Anchor::Center,
    Anchor::Right,
    Anchor::BottomLeft,
    Anchor::Bottom,
    Anchor::BottomRight,
];

fn canchor(a: Anchor) -> u32 {
    ANCHORS.iter().position(|&x| x == a).unwrap() as u32
}

fn ckind(k: WidgetKind) -> u32 {
    use WidgetKind::*;
    [Row, Column, Grid, AnchorBox, Label, Button, Image, Checkbox, Slider, TextInput, Viewport]
        .iter()
        .position(|&x| x == k)
        .unwrap() as u32
}

fn cevent(k: UiEventKind) -> u32 {
    match k {
        UiEventKind::Clicked => BK_UI_EVENT_CLICKED,
        UiEventKind::Changed => BK_UI_EVENT_CHANGED,
        UiEventKind::Submitted => BK_UI_EVENT_SUBMITTED,
        UiEventKind::Back => BK_UI_EVENT_BACK,
        _ => unreachable!(),
    }
}

/// A Rust draw command as the C struct the API should give, plus its text.
fn ccmd(c: &DrawCmd) -> (BkUiDrawCmd, String) {
    let r = |r: Rect| BkUiRect { x: r.x, y: r.y, w: r.w, h: r.h };
    let z = BkUiDrawCmd::default();
    match c {
        DrawCmd::Rect { rect, color } => {
            (BkUiDrawCmd { kind: BK_UI_DRAW_RECT, rect: r(*rect), color: color.to_u32(), ..z }, String::new())
        }
        DrawCmd::RectOutline { rect, thickness, color } => (
            BkUiDrawCmd {
                kind: BK_UI_DRAW_RECT_OUTLINE,
                rect: r(*rect),
                thickness: *thickness,
                color: color.to_u32(),
                ..z
            },
            String::new(),
        ),
        DrawCmd::Text { x, y, text, px, color, font } => (
            BkUiDrawCmd {
                kind: BK_UI_DRAW_TEXT,
                x: *x,
                y: *y,
                px: *px,
                color: color.to_u32(),
                font: font.0,
                text_len: text.len(),
                ..z
            },
            text.clone(),
        ),
        DrawCmd::Image { rect, image, src, tint } => (
            BkUiDrawCmd {
                kind: BK_UI_DRAW_IMAGE,
                rect: r(*rect),
                image: image.0,
                src: r(*src),
                color: tint.to_u32(),
                ..z
            },
            String::new(),
        ),
        DrawCmd::PushClip(rect) => (BkUiDrawCmd { kind: BK_UI_DRAW_PUSH_CLIP, rect: r(*rect), ..z }, String::new()),
        DrawCmd::PopClip => (BkUiDrawCmd { kind: BK_UI_DRAW_POP_CLIP, ..z }, String::new()),
    }
}

/// The C draw list (built now, ending the frame) with each command's text.
fn c_draw_list(ui: *mut BkUi) -> Vec<(BkUiDrawCmd, String)> {
    let mut n = 0usize;
    assert_eq!(unsafe { bk_ui_draw_list(ui, null_mut(), 0, &mut n) }, BK_OK);
    let mut cmds = vec![BkUiDrawCmd::default(); n];
    let mut m = 0usize;
    assert_eq!(unsafe { bk_ui_last_draw_list(ui, cmds.as_mut_ptr(), n, &mut m) }, BK_OK);
    assert_eq!(m, n);
    cmds.into_iter()
        .enumerate()
        .map(|(i, c)| {
            let t = if c.kind == BK_UI_DRAW_TEXT {
                let mut buf = vec![0u8; c.text_len];
                let mut len = 0usize;
                assert_eq!(unsafe { bk_ui_draw_text(ui, i, buf.as_mut_ptr(), buf.len(), &mut len) }, BK_OK);
                assert_eq!(len, c.text_len);
                String::from_utf8(buf).unwrap()
            } else {
                String::new()
            };
            (c, t)
        })
        .collect()
}

fn c_text(ui: *const BkUi, id: u32) -> Option<String> {
    let mut len = 0usize;
    if unsafe { bk_ui_text(ui, id, null_mut(), 0, &mut len) } != BK_OK {
        return None;
    }
    let mut buf = vec![0u8; len];
    assert_eq!(unsafe { bk_ui_text(ui, id, buf.as_mut_ptr(), len, &mut len) }, BK_OK);
    Some(String::from_utf8(buf).unwrap())
}

fn c_children(ui: *const BkUi, id: u32) -> Vec<u32> {
    let mut n = 0usize;
    assert_eq!(unsafe { bk_ui_children(ui, id, null_mut(), 0, &mut n) }, BK_OK);
    let mut v = vec![0u32; n];
    assert_eq!(unsafe { bk_ui_children(ui, id, v.as_mut_ptr(), n, &mut n) }, BK_OK);
    v
}

// ------------------------------------------------------------------ random trees, both ways

#[derive(Clone, Debug)]
enum Spec {
    Leaf {
        kind: u8,
        enabled: bool,
        text: String,
        w: Size,
        h: Size,
        margin: f32,
        visible: bool,
    },
    Box {
        kind: u8,
        cols: Vec<Size>,
        w: Size,
        h: Size,
        gap: f32,
        pad: f32,
        align: Align,
        anchor: Anchor,
        kids: Vec<Spec>,
    },
}

fn leaf_size() -> impl Strategy<Value = Size> {
    prop_oneof![(0.0f32..30.0).prop_map(Size::Fixed), Just(Size::Fit), (0.5f32..3.0).prop_map(Size::Fill)]
}

fn box_size() -> impl Strategy<Value = Size> {
    prop_oneof![Just(Size::Fit), (0.5f32..3.0).prop_map(Size::Fill)]
}

fn spec() -> impl Strategy<Value = Spec> {
    let leaf = (
        (0u8..5, proptest::bool::weighted(0.8)),
        "[a-zA-Z ]{0,5}",
        leaf_size(),
        leaf_size(),
        0.0f32..4.0,
        proptest::bool::weighted(0.9),
    )
        .prop_map(|((kind, enabled), text, w, h, margin, visible)| Spec::Leaf {
            kind,
            enabled,
            text,
            w,
            h,
            margin,
            visible,
        });
    leaf.prop_recursive(3, 30, 4, |inner| {
        (
            0u8..4,
            proptest::collection::vec(box_size(), 1..4),
            (box_size(), box_size()),
            (0.0f32..8.0, 0.0f32..8.0),
            (0usize..4, 0usize..9),
            proptest::collection::vec(inner, 0..4),
        )
            .prop_map(|(kind, cols, (w, h), (gap, pad), (al, an), kids)| Spec::Box {
                kind,
                cols,
                w,
                h,
                gap,
                pad,
                align: [Align::Start, Align::Center, Align::End, Align::Stretch][al],
                anchor: ANCHORS[an],
                kids,
            })
    })
}

/// Builds `spec` under `parent` in the Rust Ui and (as `cparent`) in the C one.
fn build(ui: &mut Ui, c: *mut BkUi, parent: WidgetId, spec: &Spec) {
    let mut id = 0u32;
    match spec {
        Spec::Leaf { kind, enabled, text, w, h, margin, visible } => {
            let (p, n) = s(text);
            let r = unsafe {
                match kind {
                    0 => bk_ui_add_label(c, parent.0, p, n, &mut id),
                    1 => bk_ui_add_button(c, parent.0, p, n, &mut id),
                    2 => bk_ui_add_checkbox(c, parent.0, p, n, i32::from(text.len() % 2 == 0), &mut id),
                    3 => bk_ui_add_slider(c, parent.0, 0.0, 1.0, 0.5, &mut id),
                    _ => bk_ui_add_text_input(c, parent.0, p, n, &mut id),
                }
            };
            assert_eq!(r, BK_OK);
            let rid = match kind {
                0 => ui.add_label(parent, text),
                1 => ui.add_button(parent, text),
                2 => ui.add_checkbox(parent, text, text.len() % 2 == 0),
                3 => ui.add_slider(parent, 0.0, 1.0, 0.5),
                _ => ui.add_text_input(parent, text),
            }
            .unwrap();
            assert_eq!(rid.0, id);
            ui.set_enabled(rid, *enabled).unwrap();
            ui.set_size(rid, *w, *h).unwrap();
            ui.set_margin(rid, Edges::all(*margin)).unwrap();
            ui.set_visible(rid, *visible).unwrap();
            unsafe {
                assert_eq!(bk_ui_set_enabled(c, id, i32::from(*enabled)), BK_OK);
                assert_eq!(bk_ui_set_size(c, id, csize(*w), csize(*h)), BK_OK);
                assert_eq!(bk_ui_set_margin(c, id, cedges(Edges::all(*margin))), BK_OK);
                assert_eq!(bk_ui_set_visible(c, id, i32::from(*visible)), BK_OK);
            }
        }
        Spec::Box { kind, cols, w, h, gap, pad, align, anchor, kids } => {
            let ccols: Vec<BkUiSize> = cols.iter().map(|&x| csize(x)).collect();
            let r = unsafe {
                match kind {
                    0 => bk_ui_add_row(c, parent.0, &mut id),
                    1 => bk_ui_add_column(c, parent.0, &mut id),
                    2 => bk_ui_add_grid(c, parent.0, ccols.as_ptr(), ccols.len(), &mut id),
                    _ => bk_ui_add_anchor_box(c, parent.0, &mut id),
                }
            };
            assert_eq!(r, BK_OK);
            let rid = match kind {
                0 => ui.add_row(parent),
                1 => ui.add_column(parent),
                2 => ui.add_grid(parent, cols),
                _ => ui.add_anchor_box(parent),
            }
            .unwrap();
            assert_eq!(rid.0, id);
            ui.set_size(rid, *w, *h).unwrap();
            ui.set_gap(rid, *gap).unwrap();
            ui.set_padding(rid, Some(Edges::all(*pad))).unwrap();
            ui.set_align(rid, *align).unwrap();
            unsafe {
                assert_eq!(bk_ui_set_size(c, id, csize(*w), csize(*h)), BK_OK);
                assert_eq!(bk_ui_set_gap(c, id, *gap), BK_OK);
                assert_eq!(bk_ui_set_padding(c, id, &cedges(Edges::all(*pad))), BK_OK);
                assert_eq!(bk_ui_set_align(c, id, calign(*align)), BK_OK);
            }
            for k in kids {
                build(ui, c, rid, k);
            }
            for &k in ui.children(rid).unwrap().to_vec().iter() {
                ui.set_anchor(k, *anchor, (1.0, -2.0)).unwrap();
                assert_eq!(unsafe { bk_ui_set_anchor(c, k.0, canchor(*anchor), 1.0, -2.0) }, BK_OK);
            }
        }
    }
}

/// Every live widget id, in tree order.
fn all(ui: &Ui) -> Vec<WidgetId> {
    let mut out = Vec::new();
    let mut stack = vec![ui.root()];
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend(ui.children(id).unwrap().iter().rev());
    }
    out
}

/// The C Ui shows exactly what the Rust one does.
fn same(ui: &mut Ui, c: *mut BkUi) -> Result<(), TestCaseError> {
    ui.layout();
    assert_eq!(unsafe { bk_ui_layout(c) }, BK_OK);
    for id in all(ui) {
        let mut r = BkUiRect::default();
        let shown = unsafe { bk_ui_rect(c, id.0, &mut r) };
        match ui.rect(id) {
            Some(x) => prop_assert_eq!((shown, r), (1, BkUiRect { x: x.x, y: x.y, w: x.w, h: x.h })),
            None => prop_assert_eq!(shown, 0),
        }
        let mut k = 99;
        prop_assert_eq!(unsafe { bk_ui_kind(c, id.0, &mut k) }, BK_OK);
        prop_assert_eq!(k, ckind(ui.kind(id).unwrap()));
        let kids: Vec<u32> = ui.children(id).unwrap().iter().map(|w| w.0).collect();
        prop_assert_eq!(c_children(c, id.0), kids);
        prop_assert_eq!(c_text(c, id.0), ui.text(id).map(str::to_string));
        prop_assert_eq!(unsafe { bk_ui_is_hovered(c, id.0) }, i32::from(ui.is_hovered(id)));
        prop_assert_eq!(unsafe { bk_ui_is_pressed(c, id.0) }, i32::from(ui.is_pressed(id)));
        let mut v = f32::NAN;
        let got = unsafe { bk_ui_value(c, id.0, &mut v) };
        match ui.value(id) {
            Some(x) => prop_assert_eq!((got, v.to_bits()), (BK_OK, x.to_bits())),
            None => prop_assert_eq!(got, BK_ERR_INVALID),
        }
        let checked = unsafe { bk_ui_checked(c, id.0) };
        match ui.checked(id) {
            Some(x) => prop_assert_eq!(checked, i32::from(x)),
            None => prop_assert_eq!(checked, BK_ERR_INVALID),
        }
        let mut caret = 0usize;
        let got = unsafe { bk_ui_caret(c, id.0, &mut caret) };
        if let Some(x) = ui.caret(id) {
            prop_assert_eq!((got, caret), (BK_OK, x));
        }
    }
    let mut f = 7u32;
    let has = unsafe { bk_ui_focused(c, &mut f) };
    prop_assert_eq!((has, f), (i32::from(ui.focused().is_some()), ui.focused().map_or(0, |w| w.0)));
    loop {
        let mut e = BkUiEvent::default();
        let got = unsafe { bk_ui_poll(c, &mut e) };
        let want = ui.poll();
        prop_assert_eq!(got, i32::from(want.is_some()));
        match want {
            Some(w) => prop_assert_eq!(e, BkUiEvent { widget: w.widget.0, kind: cevent(w.kind) }),
            None => break,
        }
    }
    let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().map(ccmd).collect();
    prop_assert_eq!(c_draw_list(c), want);
    Ok(())
}

#[derive(Clone, Debug)]
enum Input {
    Move(i32, i32),
    Button(i32, bool, i32, i32),
    Left,
    Key(i32, bool, u8),
    Type(String),
    Focus(u32),
}

fn input() -> impl Strategy<Value = Input> {
    let key = proptest::sample::select(vec![
        BK_K_TAB,
        BK_K_RETURN,
        BK_K_SPACE,
        BK_K_ESCAPE,
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_UP,
        BK_K_DOWN,
        BK_K_HOME,
        BK_K_END,
        BK_K_BACKSPACE,
        BK_K_DELETE,
        BK_K_A,
    ]);
    prop_oneof![
        (0i32..400, 0i32..400).prop_map(|(x, y)| Input::Move(x, y)),
        (1i32..4, any::<bool>(), 0i32..400, 0i32..400).prop_map(|(b, d, x, y)| Input::Button(b, d, x, y)),
        Just(Input::Left),
        (key, any::<bool>(), 0u8..16).prop_map(|(k, d, m)| Input::Key(k, d, m)),
        "[a-zé ]{0,3}".prop_map(Input::Type),
        (1u32..40).prop_map(Input::Focus),
    ]
}

fn apply(ui: &mut Ui, c: *mut BkUi, i: &Input) -> Result<(), TestCaseError> {
    let (want, got) = match i {
        Input::Move(x, y) => (i32::from(ui.pointer_moved(*x, *y)), unsafe { bk_ui_pointer_moved(c, *x, *y) }),
        Input::Button(b, d, x, y) => (i32::from(ui.pointer_button(*b, *d, *x, *y)), unsafe {
            bk_ui_pointer_button(c, *b, i32::from(*d), *x, *y)
        }),
        Input::Left => {
            ui.pointer_left();
            (BK_OK, unsafe { bk_ui_pointer_left(c) })
        }
        Input::Key(k, d, m) => (i32::from(ui.key(*k, *d, Mods::from_bits(*m).unwrap())), unsafe {
            bk_ui_key(c, *k, i32::from(*d), u32::from(*m))
        }),
        Input::Type(t) => {
            let (p, n) = s(t);
            (i32::from(ui.type_text(t)), unsafe { bk_ui_type_text(c, p, n) })
        }
        Input::Focus(id) => {
            (if ui.focus(WidgetId(*id)).is_ok() { BK_OK } else { BK_ERR_INVALID }, unsafe { bk_ui_focus(c, *id) })
        }
    };
    prop_assert_eq!(got, want, "{:?}", i);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn c_trees_and_input_match_rust(
        spec in spec(),
        scale in 0.5f32..3.0,
        inputs in proptest::collection::vec(input(), 0..40),
    ) {
        let mut ui = Ui::new(400, 400);
        ui.set_scale(scale).unwrap();
        let c = new_ui(400, 400);
        prop_assert_eq!(unsafe { bk_ui_set_scale(c, scale) }, BK_OK);
        build(&mut ui, c, WidgetId(BK_UI_ROOT), &spec);
        same(&mut ui, c)?;
        for (k, i) in inputs.iter().enumerate() {
            apply(&mut ui, c, i)?;
            if k % 8 == 7 {
                same(&mut ui, c)?;
            }
        }
        same(&mut ui, c)?;
        prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    }
}

// ------------------------------------------------------------------ the golden scene through C

fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    Color::new(r, g, b, a).to_u32()
}

/// `ui_scene::scene()` built through the C API.
fn c_scene() -> *mut BkUi {
    unsafe {
        let ui = new_ui(ui_scene::W, ui_scene::H);
        let mut id = 0u32;
        let add_label = |ui, parent, t: &str| {
            let mut id = 0;
            let (p, n) = s(t);
            assert_eq!(bk_ui_add_label(ui, parent, p, n, &mut id), BK_OK);
            id
        };
        let add_button = |ui, parent, t: &str| {
            let mut id = 0;
            let (p, n) = s(t);
            assert_eq!(bk_ui_add_button(ui, parent, p, n, &mut id), BK_OK);
            id
        };
        assert_eq!(bk_ui_set_scale(ui, 1.5), BK_OK);
        assert_eq!(bk_ui_set_padding(ui, BK_UI_ROOT, &cedges(Edges::all(4.0))), BK_OK);
        let score = add_label(ui, BK_UI_ROOT, "Score 1200");
        assert_eq!(bk_ui_set_anchor(ui, score, BK_UI_ANCHOR_TOP_RIGHT, 0.0, 0.0), BK_OK);
        let version = add_label(ui, BK_UI_ROOT, "v0.28 {ok}");
        assert_eq!(bk_ui_set_anchor(ui, version, BK_UI_ANCHOR_BOTTOM_LEFT, 0.0, 0.0), BK_OK);
        let mut panel = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut panel), BK_OK);
        assert_eq!(bk_ui_set_anchor(ui, panel, BK_UI_ANCHOR_CENTER, 0.0, 0.0), BK_OK);
        assert_eq!(bk_ui_set_padding(ui, panel, &cedges(Edges::all(6.0))), BK_OK);
        assert_eq!(bk_ui_set_gap(ui, panel, 4.0), BK_OK);
        let mut st = BkUiStyle::default();
        assert_eq!(bk_ui_style(ui, panel, &mut st), BK_OK);
        st.normal.background = rgba(24, 28, 44, 230);
        st.normal.border = rgba(120, 130, 180, 255);
        st.border_width = 1.0;
        assert_eq!(bk_ui_set_style(ui, panel, &st), BK_OK);
        let title = add_label(ui, panel, "brightkiln UI");
        assert_eq!(bk_ui_style(ui, title, &mut st), BK_OK);
        st.text_px = 20.0;
        assert_eq!(bk_ui_set_style(ui, title, &st), BK_OK);
        let mut buttons = 0;
        assert_eq!(bk_ui_add_row(ui, panel, &mut buttons), BK_OK);
        assert_eq!(bk_ui_set_gap(ui, buttons, 4.0), BK_OK);
        add_button(ui, buttons, "Play");
        let options = add_button(ui, buttons, "Options");
        let quit = add_button(ui, buttons, "Quit");
        assert_eq!(bk_ui_set_enabled(ui, quit, 0), BK_OK);
        let mut form = 0;
        let cols = [csize(Size::Fit), csize(Size::Fill(1.0))];
        assert_eq!(bk_ui_add_grid(ui, panel, cols.as_ptr(), 2, &mut form), BK_OK);
        assert_eq!(bk_ui_set_gap(ui, form, 4.0), BK_OK);
        assert_eq!(bk_ui_set_align(ui, form, BK_UI_ALIGN_CENTER), BK_OK);
        add_label(ui, form, "Volume");
        let mut px = Vec::new();
        for y in 0..4 {
            for x in 0..8 {
                let c = if (x + y) % 2 == 0 { [240, 180, 60, 255] } else { [60, 140, 220, 255] };
                px.extend_from_slice(&c);
            }
        }
        let checker = bk_surface_from_rgba(8, 4, px.as_ptr(), px.len());
        let mut img = 0;
        assert_eq!(bk_ui_register_image(ui, checker, &mut img), BK_OK);
        bk_surface_free(checker);
        let mut bar = 0;
        assert_eq!(bk_ui_add_image(ui, form, img, &mut bar), BK_OK);
        assert_eq!(bk_ui_set_size(ui, bar, csize(Size::Fixed(48.0)), csize(Size::Fixed(12.0))), BK_OK);
        add_label(ui, form, "Cut");
        let cut = add_button(ui, form, "Overflowing text");
        assert_eq!(bk_ui_set_size(ui, cut, csize(Size::Fixed(60.0)), csize(Size::Fit)), BK_OK);
        add_label(ui, form, "Music");
        let mut music = 0;
        assert_eq!(bk_ui_add_slider(ui, form, 0.0, 10.0, 6.0, &mut music), BK_OK);
        assert_eq!(bk_ui_set_slider_step(ui, music, &1.0), BK_OK);
        add_label(ui, form, "Speed");
        let mut speed = 0;
        assert_eq!(bk_ui_add_slider(ui, form, 0.0, 1.0, 0.25, &mut speed), BK_OK);
        assert_eq!(bk_ui_set_enabled(ui, speed, 0), BK_OK);
        add_label(ui, form, "Sound");
        let mut checks = 0;
        assert_eq!(bk_ui_add_row(ui, form, &mut checks), BK_OK);
        assert_eq!(bk_ui_set_gap(ui, checks, 8.0), BK_OK);
        for (t, on, enabled) in [("On", 1, true), ("Mono", 0, true), ("Lock", 1, false)] {
            let (p, n) = s(t);
            assert_eq!(bk_ui_add_checkbox(ui, checks, p, n, on, &mut id), BK_OK);
            if !enabled {
                assert_eq!(bk_ui_set_enabled(ui, id, 0), BK_OK);
            }
        }
        add_label(ui, form, "Name");
        let (p, n) = s("Ada Lovelace, Countess");
        let mut name = 0;
        assert_eq!(bk_ui_add_text_input(ui, form, p, n, &mut name), BK_OK);
        add_label(ui, form, "Seed");
        let (p, n) = s("1234");
        assert_eq!(bk_ui_add_text_input(ui, form, p, n, &mut id), BK_OK);
        assert_eq!(bk_ui_set_enabled(ui, id, 0), BK_OK);
        let mut px = Vec::new();
        for y in 0..12u8 {
            for x in 0..16u8 {
                px.extend_from_slice(&[20 + x * 14, 40 + y * 16, 120, 255]);
            }
        }
        let target = bk_surface_from_rgba(16, 12, px.as_ptr(), px.len());
        let mut timg = 0;
        assert_eq!(bk_ui_register_image(ui, target, &mut timg), BK_OK);
        bk_surface_free(target);
        let mut view = 0;
        assert_eq!(bk_ui_add_viewport(ui, BK_UI_ROOT, timg, &mut view), BK_OK);
        assert_eq!(bk_ui_set_size(ui, view, csize(Size::Fixed(64.0)), csize(Size::Fixed(48.0))), BK_OK);
        assert_eq!(bk_ui_set_anchor(ui, view, BK_UI_ANCHOR_BOTTOM_RIGHT, 0.0, 0.0), BK_OK);
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, options, &mut r), 1);
        assert_eq!(bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + 3), 1);
        assert_eq!(bk_ui_focus(ui, name), BK_OK);
        ui
    }
}

#[test]
fn the_golden_scene_through_c_draws_the_same_pixels_and_list() {
    let mut rust = ui_scene::scene();
    let c = c_scene();
    let mut a = Surface::new(ui_scene::W, ui_scene::H);
    a.fill(Color::new(40, 70, 60, 255));
    let mut b = a.clone();
    rust.draw(&mut a);
    assert_eq!(unsafe { bk_ui_draw(c, &mut b) }, BK_OK);
    assert_eq!(a.as_bytes(), b.as_bytes());
    let want: Vec<(BkUiDrawCmd, String)> = rust.draw_list().iter().map(ccmd).collect();
    assert_eq!(c_draw_list(c), want);
    assert!(
        want.iter().any(|(c, _)| c.kind == BK_UI_DRAW_IMAGE)
            && want.iter().any(|(c, _)| c.kind == BK_UI_DRAW_PUSH_CLIP)
    );
    assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
}

// ------------------------------------------------------------------ every call, by hand

#[test]
fn handles_are_checked() {
    // Other tests make and free Uis in parallel, so the live count can only be checked loosely here (the C smoke
    // test checks it exactly).
    let ui = new_ui(100, 50);
    assert!(bk_ui_live_handles() >= 1);
    unsafe {
        assert_eq!(bk_ui_new(1, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_layout(null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_layout(12345usize as *mut BkUi), BK_ERR_HANDLE);
        assert_eq!(bk_ui_free(null_mut()), BK_OK);
        assert_eq!(bk_ui_free(ui), BK_OK);
        assert_eq!(bk_ui_free(ui), BK_ERR_HANDLE);
        assert_eq!(bk_ui_contains(ui, 1), BK_ERR_HANDLE);
        assert_eq!(bk_ui_is_visible(ui, 1), BK_ERR_HANDLE);
        let mut id = 0;
        assert_eq!(bk_ui_add_row(ui, 1, &mut id), BK_ERR_HANDLE);
    }
    // A handle of another kind is not a ui.
    let mut a = null_mut();
    unsafe {
        assert_eq!(bk_actions_new(&mut a), BK_OK);
        assert_eq!(bk_ui_layout(a as *mut BkUi), BK_ERR_HANDLE);
        bk_actions_free(a);
    }
}

#[test]
fn viewport_scale_and_tree() {
    let ui = new_ui(200, 100);
    unsafe {
        let (mut w, mut h, mut sc) = (0, 0, 0.0);
        assert_eq!(bk_ui_viewport(ui, &mut w, &mut h), BK_OK);
        assert_eq!((w, h), (200, 100));
        assert_eq!(bk_ui_viewport(ui, null_mut(), null_mut()), BK_OK);
        assert_eq!(bk_ui_set_viewport(ui, 300, 120), BK_OK);
        assert_eq!(bk_ui_viewport(ui, &mut w, &mut h), BK_OK);
        assert_eq!((w, h), (300, 120));
        assert_eq!(bk_ui_set_scale(ui, 2.0), BK_OK);
        assert_eq!(bk_ui_scale(ui, &mut sc), BK_OK);
        assert_eq!(sc, 2.0);
        assert_eq!(bk_ui_scale(ui, null_mut()), BK_ERR_NULL);
        for bad in [0.0, 0.2, 17.0, f32::NAN, f32::INFINITY] {
            assert_eq!(bk_ui_set_scale(ui, bad), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_contains(ui, BK_UI_ROOT), 1);
        assert_eq!(bk_ui_contains(ui, 0), 0);
        assert_eq!(bk_ui_contains(ui, 2), 0);

        let mut col = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut col), BK_OK);
        assert_eq!(col, 2);
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, null_mut()), BK_ERR_NULL);
        let mut label = 0;
        let (p, n) = s("Hi");
        assert_eq!(bk_ui_add_label(ui, col, p, n, &mut label), BK_OK);
        let mut x = 0;
        assert_eq!(bk_ui_add_row(ui, label, &mut x), BK_ERR_INVALID); // not a container
        assert_eq!(bk_ui_add_row(ui, 99, &mut x), BK_ERR_INVALID); // no such widget
        assert_eq!(bk_ui_add_row(ui, 0, &mut x), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_label(ui, col, null(), 3, &mut x), BK_ERR_NULL);
        assert_eq!(bk_ui_add_label(ui, col, null(), 0, &mut x), BK_OK); // empty text
        let bad = [0xffu8, 0xfe];
        assert_eq!(bk_ui_add_label(ui, col, bad.as_ptr() as *const c_char, 2, &mut x), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_grid(ui, col, null(), 0, &mut x), BK_ERR_INVALID); // no columns
        assert_eq!(bk_ui_add_grid(ui, col, null(), 2, &mut x), BK_ERR_NULL);
        let bad_col = [BkUiSize { kind: 7, value: 0.0 }];
        assert_eq!(bk_ui_add_grid(ui, col, bad_col.as_ptr(), 1, &mut x), BK_ERR_INVALID);
        let bad_fill = [BkUiSize { kind: BK_UI_SIZE_FILL, value: 0.0 }];
        assert_eq!(bk_ui_add_grid(ui, col, bad_fill.as_ptr(), 1, &mut x), BK_ERR_INVALID);
        let mut grid = 0;
        let cols = [BkUiSize { kind: BK_UI_SIZE_FIXED, value: 40.0 }, BkUiSize::default()];
        assert_eq!(bk_ui_add_grid(ui, col, cols.as_ptr(), 2, &mut grid), BK_OK);
        assert_eq!(bk_ui_set_columns(ui, grid, cols.as_ptr(), 1), BK_OK);
        assert_eq!(bk_ui_set_columns(ui, col, cols.as_ptr(), 1), BK_ERR_INVALID); // not a grid
        let mut abox = 0;
        assert_eq!(bk_ui_add_anchor_box(ui, col, &mut abox), BK_OK);

        let mut parent = 9;
        assert_eq!(bk_ui_parent(ui, label, &mut parent), BK_OK);
        assert_eq!(parent, col);
        assert_eq!(bk_ui_parent(ui, BK_UI_ROOT, &mut parent), BK_OK);
        assert_eq!(parent, 0);
        assert_eq!(bk_ui_parent(ui, 77, &mut parent), BK_ERR_INVALID);
        assert_eq!(bk_ui_parent(ui, label, null_mut()), BK_ERR_NULL);
        assert_eq!(c_children(ui, col), vec![label, x, grid, abox]);
        assert_eq!(c_children(ui, label), Vec::<u32>::new());
        let mut kids = [0u32; 2];
        let mut count = 0;
        assert_eq!(bk_ui_children(ui, col, kids.as_mut_ptr(), 2, &mut count), BK_OK);
        assert_eq!((kids, count), ([label, x], 4));
        assert_eq!(bk_ui_children(ui, col, null_mut(), 2, &mut count), BK_ERR_NULL);
        assert_eq!(bk_ui_children(ui, col, kids.as_mut_ptr(), 2, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_children(ui, 77, null_mut(), 0, &mut count), BK_ERR_INVALID);
        let mut k = 0;
        assert_eq!(bk_ui_kind(ui, grid, &mut k), BK_OK);
        assert_eq!(k, BK_UI_KIND_GRID);
        assert_eq!(bk_ui_kind(ui, abox, &mut k), BK_OK);
        assert_eq!(k, BK_UI_KIND_ANCHOR_BOX);
        assert_eq!(bk_ui_kind(ui, 77, &mut k), BK_ERR_INVALID);
        assert_eq!(bk_ui_kind(ui, grid, null_mut()), BK_ERR_NULL);

        // Text: length first, then a cut copy.
        assert_eq!(c_text(ui, label).as_deref(), Some("Hi"));
        let (p, n) = s("Hello");
        assert_eq!(bk_ui_set_text(ui, label, p, n), BK_OK);
        let mut buf = [0u8; 3];
        let mut len = 0;
        assert_eq!(bk_ui_text(ui, label, buf.as_mut_ptr(), 3, &mut len), BK_OK);
        assert_eq!((&buf, len), (b"Hel", 5));
        assert_eq!(bk_ui_text(ui, label, null_mut(), 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_text(ui, col, null_mut(), 0, &mut len), BK_ERR_INVALID); // a column has no text
        assert_eq!(bk_ui_set_text(ui, col, p, n), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_text(ui, label, null(), 1), BK_ERR_NULL);

        // Removing a subtree: its ids are gone for good.
        assert_eq!(bk_ui_remove(ui, BK_UI_ROOT), BK_ERR_INVALID);
        assert_eq!(bk_ui_remove(ui, col), BK_OK);
        assert_eq!(bk_ui_contains(ui, label), 0);
        assert_eq!(bk_ui_remove(ui, col), BK_ERR_INVALID);
        assert_eq!(bk_ui_text(ui, label, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_row(ui, BK_UI_ROOT, &mut x), BK_OK);
        assert!(x > abox);
        bk_ui_free(ui);
    }
}

#[test]
fn layout_setters_and_getters() {
    let ui = new_ui(200, 100);
    unsafe {
        let mut row = 0;
        assert_eq!(bk_ui_add_row(ui, BK_UI_ROOT, &mut row), BK_OK);
        let mut b = 0;
        let (p, n) = s("OK");
        assert_eq!(bk_ui_add_button(ui, row, p, n, &mut b), BK_OK);
        let fixed = BkUiSize { kind: BK_UI_SIZE_FIXED, value: 50.0 };
        let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 2.0 };
        assert_eq!(bk_ui_set_size(ui, b, fixed, fill), BK_OK);
        let (mut w, mut h) = (BkUiSize::default(), BkUiSize::default());
        assert_eq!(bk_ui_size(ui, b, &mut w, &mut h), BK_OK);
        assert_eq!((w, h), (fixed, fill));
        assert_eq!(bk_ui_size(ui, b, null_mut(), null_mut()), BK_OK);
        assert_eq!(bk_ui_size(ui, 50, &mut w, &mut h), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_size(ui, b, BkUiSize { kind: BK_UI_SIZE_FIT, value: 9.0 }, BkUiSize::default()), BK_OK);
        assert_eq!(bk_ui_size(ui, b, &mut w, &mut h), BK_OK);
        assert_eq!(w, BkUiSize::default()); // Fit's value reads back as 0
        for bad in [
            BkUiSize { kind: BK_UI_SIZE_FIXED, value: -1.0 },
            BkUiSize { kind: BK_UI_SIZE_FIXED, value: f32::NAN },
            BkUiSize { kind: BK_UI_SIZE_FILL, value: 0.0 },
            BkUiSize { kind: 3, value: 1.0 },
        ] {
            assert_eq!(bk_ui_set_size(ui, b, bad, fixed), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_set_size(ui, BK_UI_ROOT, fixed, fixed), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_min_max(ui, b, 10.0, 10.0, f32::INFINITY, 40.0), BK_OK);
        assert_eq!(bk_ui_set_min_max(ui, b, -1.0, 0.0, 1.0, 1.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_min_max(ui, b, f32::INFINITY, 0.0, 1.0, 1.0), BK_ERR_INVALID);
        let e = BkUiEdges { left: 1.0, top: 2.0, right: 3.0, bottom: 4.0 };
        assert_eq!(bk_ui_set_padding(ui, b, &e), BK_OK);
        assert_eq!(bk_ui_set_padding(ui, b, null()), BK_OK); // back to the theme's
        assert_eq!(bk_ui_set_padding(ui, b, &BkUiEdges { left: -1.0, ..e }), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_margin(ui, b, e), BK_OK);
        assert_eq!(bk_ui_set_margin(ui, b, BkUiEdges { top: f32::NAN, ..e }), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_gap(ui, row, 3.0), BK_OK);
        assert_eq!(bk_ui_set_gap(ui, b, 3.0), BK_ERR_INVALID); // not a container
        assert_eq!(bk_ui_set_gap(ui, row, -3.0), BK_ERR_INVALID);
        for a in [BK_UI_ALIGN_START, BK_UI_ALIGN_CENTER, BK_UI_ALIGN_END, BK_UI_ALIGN_STRETCH] {
            assert_eq!(bk_ui_set_align(ui, row, a), BK_OK);
        }
        assert_eq!(bk_ui_set_align(ui, row, 4), BK_ERR_INVALID);
        for a in 0..9 {
            assert_eq!(bk_ui_set_anchor(ui, row, a, -5.0, 5.0), BK_OK);
        }
        assert_eq!(bk_ui_set_anchor(ui, row, 9, 0.0, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_anchor(ui, row, 0, 2e6, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_anchor(ui, row, 0, f32::NAN, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_anchor(ui, row, BK_UI_ANCHOR_BOTTOM_RIGHT, 0.0, 0.0), BK_OK);

        // Rectangles: 1 when shown, 0 when hidden.
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_layout(ui), BK_OK);
        assert_eq!(bk_ui_rect(ui, row, &mut r), 1);
        assert_eq!((r.x + r.w, r.y + r.h), (200, 100)); // bottom right
        assert_eq!(bk_ui_rect(ui, b, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_rect(ui, 99, &mut r), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_visible(ui, b, 0), BK_OK);
        assert_eq!(bk_ui_is_visible(ui, b), 0);
        assert_eq!(bk_ui_layout(ui), BK_OK);
        assert_eq!(bk_ui_rect(ui, b, &mut r), 0);
        assert_eq!(r, BkUiRect::default());
        assert_eq!(bk_ui_set_visible(ui, b, 5), BK_OK); // any non-zero is yes
        assert_eq!(bk_ui_is_visible(ui, b), 1);
        assert_eq!(bk_ui_is_visible(ui, 99), 0);
        assert_eq!(bk_ui_set_visible(ui, 99, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_enabled(ui, b, 0), BK_OK);
        assert_eq!(bk_ui_is_enabled(ui, b), 0);
        assert_eq!(bk_ui_set_enabled(ui, b, 1), BK_OK);
        assert_eq!(bk_ui_is_enabled(ui, b), 1);
        assert_eq!(bk_ui_set_enabled(ui, 99, 1), BK_ERR_INVALID);
        bk_ui_free(ui);
    }
}

#[test]
fn styles_themes_fonts_and_images() {
    let ui = new_ui(200, 100);
    let mut rust = Ui::new(200, 100);
    unsafe {
        let mut t = BkUiTheme::default();
        assert_eq!(bk_ui_theme_default(&mut t), BK_OK);
        assert_eq!(bk_ui_theme_default(null_mut()), BK_ERR_NULL);
        let mut t2 = BkUiTheme::default();
        assert_eq!(bk_ui_theme(ui, &mut t2), BK_OK);
        assert_eq!(t, t2);
        assert_eq!(t.focus, rust.theme().focus.to_u32());
        assert_eq!(t.button.normal.background, rust.theme().button.normal.background.to_u32());
        assert_eq!(t.slider_length, rust.theme().slider_length);
        t.button.normal.background = rgba(200, 10, 10, 255);
        t.focus = rgba(1, 2, 3, 4);
        t.text_input_length = 99.0;
        assert_eq!(bk_ui_set_theme(ui, &t), BK_OK);
        assert_eq!(bk_ui_theme(ui, &mut t2), BK_OK);
        assert_eq!(t, t2);
        assert_eq!(bk_ui_set_theme(ui, null()), BK_ERR_NULL);
        assert_eq!(bk_ui_theme(ui, null_mut()), BK_ERR_NULL);
        for bad in [
            BkUiTheme { slider_length: -1.0, ..t },
            BkUiTheme { button: BkUiStyle { text_px: 0.5, ..t.button }, ..t },
            BkUiTheme { viewport: BkUiStyle { border_width: 65.0, ..t.viewport }, ..t },
            BkUiTheme { label: BkUiStyle { padding: BkUiEdges { left: f32::NAN, ..t.label.padding }, ..t.label }, ..t },
        ] {
            assert_eq!(bk_ui_set_theme(ui, &bad), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_theme(ui, &mut t2), BK_OK);
        assert_eq!(t, t2); // unchanged

        let mut b = 0;
        let (p, n) = s("Go");
        assert_eq!(bk_ui_add_button(ui, BK_UI_ROOT, p, n, &mut b), BK_OK);
        let mut st = BkUiStyle::default();
        assert_eq!(bk_ui_style(ui, b, &mut st), BK_OK);
        assert_eq!(st, t.button);
        st.hovered.text = rgba(9, 9, 9, 255);
        st.text_px = 30.0;
        assert_eq!(bk_ui_set_style(ui, b, &st), BK_OK);
        let mut st2 = BkUiStyle::default();
        assert_eq!(bk_ui_style(ui, b, &mut st2), BK_OK);
        assert_eq!(st, st2);
        assert_eq!(bk_ui_set_style(ui, b, &BkUiStyle { text_px: 600.0, ..st }), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_style(ui, b, null()), BK_OK); // back to the theme
        assert_eq!(bk_ui_style(ui, b, &mut st2), BK_OK);
        assert_eq!(st2, t.button);
        assert_eq!(bk_ui_style(ui, 99, &mut st2), BK_ERR_INVALID);
        assert_eq!(bk_ui_style(ui, b, null_mut()), BK_ERR_NULL);

        // Fonts: the C font handle stays the caller's.
        let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/DejaVuSans.ttf")).unwrap();
        let f = bk_font_load(data.as_ptr(), data.len());
        assert!(!f.is_null());
        let mut fid = 0;
        assert_eq!(bk_ui_register_font(ui, f, &mut fid), BK_OK);
        assert_eq!(fid, 2);
        bk_font_free(f);
        assert_eq!(bk_ui_register_font(ui, null(), &mut fid), BK_ERR_NULL);
        assert_eq!(bk_ui_set_font(ui, b, 2), BK_OK);
        assert_eq!(bk_ui_set_font(ui, b, BK_UI_BUILTIN_FONT), BK_OK);
        assert_eq!(bk_ui_set_font(ui, b, 3), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_font(ui, b, 2), BK_OK);
        let list = c_draw_list(ui);
        assert!(list.iter().any(|(c, t)| c.kind == BK_UI_DRAW_TEXT && c.font == 2 && t == "Go"));

        // Images.
        let surf = bk_surface_new(4, 2);
        let mut img = 0;
        assert_eq!(bk_ui_register_image(ui, surf, &mut img), BK_OK);
        assert_eq!(img, 1);
        assert_eq!(bk_ui_register_image(ui, null(), &mut img), BK_ERR_NULL);
        let mut iw = 0;
        assert_eq!(bk_ui_add_image(ui, BK_UI_ROOT, 1, &mut iw), BK_OK);
        assert_eq!(bk_ui_add_image(ui, BK_UI_ROOT, 5, &mut iw), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_image(ui, BK_UI_ROOT, 1, &mut iw), BK_OK);
        assert_eq!(bk_ui_set_tint(ui, iw, rgba(255, 0, 0, 128)), BK_OK);
        assert_eq!(bk_ui_set_tint(ui, b, 0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_image(ui, iw, 1), BK_OK);
        assert_eq!(bk_ui_set_image(ui, iw, 2), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_image(ui, b, 1), BK_ERR_INVALID);
        let big = bk_surface_new(10, 6);
        assert_eq!(bk_ui_update_image(ui, 1, big), BK_OK);
        assert_eq!(bk_ui_update_image(ui, 2, big), BK_ERR_INVALID);
        assert_eq!(bk_ui_update_image(ui, 1, null()), BK_ERR_NULL);
        let list = c_draw_list(ui);
        assert!(list.iter().any(|(c, _)| c.kind == BK_UI_DRAW_IMAGE
            && c.color == rgba(255, 0, 0, 128)
            && c.src == BkUiRect { x: 0, y: 0, w: 10, h: 6 }));
        bk_surface_free(surf);
        bk_surface_free(big);
        rust.layout();
        bk_ui_free(ui);
    }
}

#[test]
fn controls() {
    let ui = new_ui(300, 200);
    unsafe {
        let mut col = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut col), BK_OK);
        let (p, n) = s("Sound");
        let mut cb = 0;
        assert_eq!(bk_ui_add_checkbox(ui, col, p, n, 7, &mut cb), BK_OK);
        assert_eq!(bk_ui_checked(ui, cb), 1);
        assert_eq!(bk_ui_set_checked(ui, cb, 0), BK_OK);
        assert_eq!(bk_ui_checked(ui, cb), 0);
        assert_eq!(bk_ui_checked(ui, col), BK_ERR_INVALID);
        assert_eq!(bk_ui_checked(ui, 99), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_checked(ui, col, 1), BK_ERR_INVALID);
        assert_eq!(c_text(ui, cb).as_deref(), Some("Sound"));

        let mut sl = 0;
        assert_eq!(bk_ui_add_slider(ui, col, 0.0, 10.0, 4.4, &mut sl), BK_OK);
        for (lo, hi, v) in [(1.0, 0.0, 0.5), (0.0, f32::INFINITY, 0.0), (f32::NAN, 1.0, 0.0), (0.0, 1.0, f32::NAN)] {
            let mut x = 0;
            assert_eq!(bk_ui_add_slider(ui, col, lo, hi, v, &mut x), BK_ERR_INVALID);
        }
        let mut x = 0;
        assert_eq!(bk_ui_add_slider(ui, col, -f32::MAX, f32::MAX, 0.0, &mut x), BK_ERR_INVALID); // range not finite
        let mut v = 0.0;
        assert_eq!(bk_ui_value(ui, sl, &mut v), BK_OK);
        assert_eq!(v, 4.4);
        assert_eq!(bk_ui_value(ui, sl, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_value(ui, cb, &mut v), BK_ERR_INVALID);
        let mut step = 5.0;
        assert_eq!(bk_ui_slider_step(ui, sl, &mut step), 0);
        assert_eq!(step, 0.0);
        assert_eq!(bk_ui_set_slider_step(ui, sl, &2.0), BK_OK);
        assert_eq!(bk_ui_slider_step(ui, sl, &mut step), 1);
        assert_eq!(step, 2.0);
        assert_eq!(bk_ui_value(ui, sl, &mut v), BK_OK);
        assert_eq!(v, 4.0); // snapped
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(bk_ui_set_slider_step(ui, sl, &bad), BK_ERR_INVALID);
        }
        assert_eq!(bk_ui_set_slider_step(ui, cb, &1.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_slider_step(ui, cb, &mut step), BK_ERR_INVALID);
        assert_eq!(bk_ui_slider_step(ui, sl, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_set_value(ui, sl, 99.0), BK_OK);
        assert_eq!(bk_ui_value(ui, sl, &mut v), BK_OK);
        assert_eq!(v, 10.0);
        assert_eq!(bk_ui_set_value(ui, sl, f32::NAN), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_value(ui, cb, 1.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_slider_step(ui, sl, null()), BK_OK);
        assert_eq!(bk_ui_slider_step(ui, sl, &mut step), 0);
        let (mut lo, mut hi) = (1.0, 1.0);
        assert_eq!(bk_ui_slider_range(ui, sl, &mut lo, &mut hi), BK_OK);
        assert_eq!((lo, hi), (0.0, 10.0));
        assert_eq!(bk_ui_slider_range(ui, sl, null_mut(), null_mut()), BK_OK);
        assert_eq!(bk_ui_slider_range(ui, cb, &mut lo, &mut hi), BK_ERR_INVALID);

        let (p, n) = s("héllo\n");
        let mut ti = 0;
        assert_eq!(bk_ui_add_text_input(ui, col, p, n, &mut ti), BK_OK);
        assert_eq!(c_text(ui, ti).as_deref(), Some("héllo"));
        let mut caret = 0;
        assert_eq!(bk_ui_caret(ui, ti, &mut caret), BK_OK);
        assert_eq!(caret, 5, "characters, not bytes");
        assert_eq!(bk_ui_caret(ui, sl, &mut caret), BK_ERR_INVALID);
        let mut max = 9;
        assert_eq!(bk_ui_max_chars(ui, ti, &mut max), 0);
        assert_eq!(max, 0);
        assert_eq!(bk_ui_set_max_chars(ui, ti, &3), BK_OK);
        assert_eq!(bk_ui_max_chars(ui, ti, &mut max), 1);
        assert_eq!(max, 3);
        assert_eq!(c_text(ui, ti).as_deref(), Some("hél"));
        assert_eq!(bk_ui_set_max_chars(ui, ti, null()), BK_OK);
        assert_eq!(bk_ui_max_chars(ui, ti, &mut max), 0);
        assert_eq!(bk_ui_set_max_chars(ui, sl, null()), BK_ERR_INVALID);
        assert_eq!(bk_ui_max_chars(ui, sl, &mut max), BK_ERR_INVALID);
        assert_eq!(bk_ui_max_chars(ui, ti, null_mut()), BK_ERR_NULL);

        // Typing goes to a focused text input only.
        let (p, n) = s("xy");
        assert_eq!(bk_ui_type_text(ui, p, n), 0);
        assert_eq!(bk_ui_focus(ui, ti), BK_OK);
        assert_eq!(bk_ui_type_text(ui, p, n), 1);
        assert_eq!(c_text(ui, ti).as_deref(), Some("hélxy"));
        assert_eq!(bk_ui_type_text(ui, null(), 1), BK_ERR_NULL);
        let mut e = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: ti, kind: BK_UI_EVENT_CHANGED });
        assert_eq!(bk_ui_key(ui, BK_K_RETURN, 1, 0), 1);
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: ti, kind: BK_UI_EVENT_SUBMITTED });
        assert_eq!(bk_ui_poll(ui, &mut e), 0);
        assert_eq!(bk_ui_poll(ui, null_mut()), BK_ERR_NULL);

        // Viewports.
        let surf = bk_surface_new(16, 8);
        let mut img = 0;
        assert_eq!(bk_ui_register_image(ui, surf, &mut img), BK_OK);
        bk_surface_free(surf);
        let mut vp = 0;
        assert_eq!(bk_ui_add_viewport(ui, BK_UI_ROOT, img, &mut vp), BK_OK);
        assert_eq!(bk_ui_add_viewport(ui, BK_UI_ROOT, 9, &mut x), BK_ERR_INVALID);
        assert_eq!(
            bk_ui_set_size(
                ui,
                vp,
                BkUiSize { kind: BK_UI_SIZE_FIXED, value: 32.0 },
                BkUiSize { kind: BK_UI_SIZE_FIXED, value: 16.0 }
            ),
            BK_OK
        );
        assert_eq!(bk_ui_set_padding(ui, vp, &BkUiEdges::default()), BK_OK);
        assert_eq!(bk_ui_set_anchor(ui, vp, BK_UI_ANCHOR_BOTTOM_RIGHT, 0.0, 0.0), BK_OK);
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, vp, &mut r), 1);
        let (mut ix, mut iy) = (-1.0, -1.0);
        assert_eq!(bk_ui_viewport_point(ui, vp, r.x + 2, r.y + 4, &mut ix, &mut iy), 1);
        assert_eq!((ix, iy), (1.0, 2.0));
        assert_eq!(bk_ui_viewport_point(ui, vp, 0, 0, &mut ix, &mut iy), 0);
        assert_eq!((ix, iy), (0.0, 0.0));
        assert_eq!(bk_ui_viewport_point(ui, vp, r.x, r.y, null_mut(), null_mut()), 1);
        assert_eq!(bk_ui_viewport_point(ui, ti, 0, 0, &mut ix, &mut iy), BK_ERR_INVALID);
        assert_eq!(bk_ui_viewport_point(ui, 99, 0, 0, &mut ix, &mut iy), BK_ERR_INVALID);
        // A pointer press over a viewport is not consumed, but focuses it.
        assert_eq!(bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2), 0);
        let mut f = 0;
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, vp);
        assert_eq!(bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2), 0);
        bk_ui_free(ui);
    }
}

#[test]
fn focus_keys_and_pointer() {
    let ui = new_ui(300, 200);
    unsafe {
        let mut col = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut col), BK_OK);
        let (mut a, mut b, mut l) = (0, 0, 0);
        let (p, n) = s("A");
        assert_eq!(bk_ui_add_button(ui, col, p, n, &mut a), BK_OK);
        assert_eq!(bk_ui_add_button(ui, col, p, n, &mut b), BK_OK);
        assert_eq!(bk_ui_add_label(ui, col, p, n, &mut l), BK_OK);
        let mut f = 5;
        assert_eq!(bk_ui_focused(ui, &mut f), 0);
        assert_eq!(f, 0);
        assert_eq!(bk_ui_focused(ui, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_focus(ui, l), BK_ERR_INVALID); // labels take no focus
        assert_eq!(bk_ui_focus(ui, 99), BK_ERR_INVALID);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 0), 1);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 0, 0), 1);
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, a);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, BK_UI_MOD_SHIFT), 1); // wraps backwards
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, b);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 16), BK_ERR_INVALID);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 0x101), BK_ERR_INVALID);
        assert_eq!(bk_ui_key(ui, BK_K_SPACE, 1, BK_UI_MOD_CTRL | BK_UI_MOD_ALT | BK_UI_MOD_SUPER), 1);
        assert_eq!(bk_ui_clicked(ui, b), 1);
        assert_eq!(bk_ui_clicked(ui, a), 0);
        assert_eq!(bk_ui_key(ui, BK_K_ESCAPE, 1, 0), 1);
        let mut e = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: b, kind: BK_UI_EVENT_CLICKED });
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: b, kind: BK_UI_EVENT_BACK });
        assert_eq!(bk_ui_clear_focus(ui), BK_OK);
        assert_eq!(bk_ui_focused(ui, &mut f), 0);
        assert_eq!(bk_ui_key_nav(ui), 1);
        assert_eq!(bk_ui_set_key_nav(ui, 0), BK_OK);
        assert_eq!(bk_ui_key_nav(ui), 0);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 0), 0);
        assert_eq!(bk_ui_set_key_nav(ui, 1), BK_OK);

        // The pointer: hover, press, click (cleared by drawing).
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, a, &mut r), 1);
        let (x, y) = (r.x + 2, r.y + 2);
        assert_eq!(bk_ui_pointer_moved(ui, x, y), 1);
        assert_eq!(bk_ui_is_hovered(ui, a), 1);
        assert_eq!(bk_ui_pointer_button(ui, 1, 1, x, y), 1);
        assert_eq!(bk_ui_is_pressed(ui, a), 1);
        assert_eq!(bk_ui_pointer_button(ui, 1, 0, x, y), 1);
        assert_eq!(bk_ui_clicked(ui, a), 1);
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, a);
        let surf = bk_surface_new(300, 200);
        assert_eq!(bk_ui_draw(ui, surf), BK_OK);
        assert_eq!(bk_ui_draw(ui, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_clicked(ui, a), 0);
        bk_surface_free(surf);
        assert_eq!(bk_ui_pointer_left(ui), BK_OK);
        assert_eq!(bk_ui_is_hovered(ui, a), 0);
        assert_eq!(bk_ui_pointer_moved(ui, 299, 199), 0); // nothing there
        bk_ui_free(ui);
    }
}

#[test]
fn actions_navigate() {
    let ui = new_ui(300, 200);
    unsafe {
        let mut col = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut col), BK_OK);
        let (mut a, mut b) = (0, 0);
        let (p, n) = s("A");
        assert_eq!(bk_ui_add_button(ui, col, p, n, &mut a), BK_OK);
        assert_eq!(bk_ui_add_button(ui, col, p, n, &mut b), BK_OK);
        let mut acts = null_mut();
        assert_eq!(bk_actions_new(&mut acts), BK_OK);
        let mut ids = [0u32; 6];
        for (k, (name, key)) in [
            ("up", "key up"),
            ("down", "key down"),
            ("left", "key left"),
            ("right", "key right"),
            ("ok", "key return"),
            ("back", "key escape"),
        ]
        .iter()
        .enumerate()
        {
            let (p, n) = s(name);
            assert_eq!(bk_actions_add_button(acts, p, n, &mut ids[k]), BK_OK);
            let (p, n) = s(key);
            assert_eq!(bk_actions_bind(acts, ids[k], p, n), BK_OK);
        }
        let nav = BkUiNav { up: ids[0], down: ids[1], left: ids[2], right: ids[3], accept: ids[4], back: ids[5] };
        assert_eq!(bk_actions_update(acts), BK_OK);
        assert_eq!(bk_ui_handle_actions(ui, acts, &nav), 0);
        assert_eq!(bk_actions_handle_input(acts, BK_ACTION_INPUT_KEY, 0, BK_K_DOWN, 1.0), BK_OK);
        assert_eq!(bk_actions_update(acts), BK_OK);
        assert_eq!(bk_ui_handle_actions(ui, acts, &nav), 1);
        let mut f = 0;
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, a);
        assert_eq!(bk_actions_handle_input(acts, BK_ACTION_INPUT_KEY, 0, BK_K_DOWN, 0.0), BK_OK);
        assert_eq!(bk_actions_handle_input(acts, BK_ACTION_INPUT_KEY, 0, BK_K_RETURN, 1.0), BK_OK);
        assert_eq!(bk_actions_update(acts), BK_OK);
        assert_eq!(bk_ui_handle_actions(ui, acts, &nav), 1);
        assert_eq!(bk_ui_clicked(ui, a), 1);
        assert_eq!(bk_ui_handle_actions(ui, acts, null()), BK_ERR_NULL);
        assert_eq!(bk_ui_handle_actions(ui, null(), &nav), BK_ERR_NULL);
        assert_eq!(bk_ui_handle_actions(ui, 4242usize as *const BkActions, &nav), BK_ERR_HANDLE);
        assert_eq!(bk_ui_handle_actions(ui, acts, &BkUiNav { back: 6, ..nav }), BK_ERR_INVALID);
        bk_actions_free(acts);
        bk_ui_free(ui);
    }
}

#[test]
fn draw_list_calls() {
    let ui = new_ui(100, 40);
    unsafe {
        let mut b = 0;
        let (p, n) = s("OK");
        assert_eq!(bk_ui_add_button(ui, BK_UI_ROOT, p, n, &mut b), BK_OK);
        let mut count = 0;
        assert_eq!(bk_ui_last_draw_list(ui, null_mut(), 0, &mut count), BK_OK);
        assert_eq!(count, 0); // nothing built yet
        assert_eq!(bk_ui_draw_list(ui, null_mut(), 0, &mut count), BK_OK);
        assert!(count >= 2);
        assert_eq!(bk_ui_draw_list(ui, null_mut(), 1, &mut count), BK_ERR_NULL);
        assert_eq!(bk_ui_draw_list(ui, null_mut(), 0, null_mut()), BK_ERR_NULL);
        let list = c_draw_list(ui);
        let text = list.iter().position(|(c, _)| c.kind == BK_UI_DRAW_TEXT).unwrap();
        assert_eq!(list[text].1, "OK");
        let rect = list.iter().position(|(c, _)| c.kind == BK_UI_DRAW_RECT).unwrap();
        let mut len = 0;
        assert_eq!(bk_ui_draw_text(ui, rect, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_ui_draw_text(ui, 999, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_ui_draw_text(ui, text, null_mut(), 0, null_mut()), BK_ERR_NULL);
        let mut buf = [0u8; 1];
        assert_eq!(bk_ui_draw_text(ui, text, buf.as_mut_ptr(), 1, &mut len), BK_OK);
        assert_eq!((buf[0], len), (b'O', 2));
        bk_ui_free(ui);
    }
}

#[cfg(feature = "window")]
fn ev(kind: u32, a: i32, b: i32, c: i32) -> InputEvent {
    InputEvent { kind, a, b, c, ..Default::default() }
}

#[cfg(feature = "window")]
#[test]
fn window_events() {
    let ui = new_ui(300, 200);
    unsafe {
        let mut ti = 0;
        let (p, n) = s("");
        assert_eq!(bk_ui_add_text_input(ui, BK_UI_ROOT, p, n, &mut ti), BK_OK);
        assert_eq!(bk_ui_focus(ui, ti), BK_OK);
        let mut typed = ev(BK_EV_TEXTINPUT, 0, 0, 0);
        typed.text[..2].copy_from_slice(b"hi");
        assert_eq!(bk_ui_handle_event(ui, &typed), 1);
        assert_eq!(c_text(ui, ti).as_deref(), Some("hi"));
        let back = ev(BK_EV_KEYDOWN, BK_K_BACKSPACE, -1, 0);
        assert_eq!(bk_ui_handle_event(ui, &back), 1);
        assert_eq!(c_text(ui, ti).as_deref(), Some("h"));
        assert_eq!(bk_ui_layout(ui), BK_OK);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_rect(ui, ti, &mut r), 1);
        let down = ev(BK_EV_MOUSEDOWN, 1, r.x + 1, r.y + 1);
        assert_eq!(bk_ui_handle_event(ui, &down), 1);
        let away = ev(BK_EV_MOUSEDOWN, 1, 299, 199);
        assert_eq!(bk_ui_handle_event(ui, &away), 0);
        assert_eq!(bk_ui_handle_event(ui, null()), BK_ERR_NULL);
        bk_ui_free(ui);
    }
}

#[cfg(feature = "gpu")]
#[test]
fn gpu_drawing_matches_software() {
    use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
    let Ok(ctx) = GpuContext::new_headless() else { return };
    let c = c_scene();
    let mut soft = Surface::new(ui_scene::W, ui_scene::H);
    soft.fill(Color::new(40, 70, 60, 255));
    let mut canvas = Canvas::new(&ctx, ui_scene::W, ui_scene::H).unwrap();
    canvas.clear(Color::new(40, 70, 60, 255));
    unsafe {
        assert_eq!(bk_ui_draw(c, &mut soft), BK_OK);
        assert_eq!(bk_ui_draw_canvas(c, &mut canvas), BK_OK);
        assert_eq!(bk_ui_draw_canvas(c, null_mut()), BK_ERR_NULL);
    }
    let got = canvas.read_pixels().unwrap();
    assert!(soft.diff(&got).is_some_and(|(max, _)| max <= 2));
    // A pinned GPU image: the C handle stays the caller's.
    let red = Surface::from_rgba(16, 12, [255, 0, 0, 255].repeat(16 * 12)).unwrap();
    let gimg = GpuImage::from_surface(&ctx, &red).unwrap();
    unsafe {
        // The viewport shows image 2 (16 x 12).
        assert_eq!(bk_ui_set_gpu_image(c, 2, &gimg), BK_OK);
        assert_eq!(bk_ui_set_gpu_image(c, 9, &gimg), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_gpu_image(c, 2, null()), BK_ERR_NULL);
        let wrong = GpuImage::from_surface(&ctx, &Surface::new(3, 3)).unwrap();
        assert_eq!(bk_ui_set_gpu_image(c, 2, &wrong), BK_ERR_INVALID);
        canvas.clear(Color::new(0, 0, 0, 255));
        assert_eq!(bk_ui_draw_canvas(c, &mut canvas), BK_OK);
        bk_ui_free(c);
    }
    drop(gimg);
    let px = canvas.read_pixels().unwrap();
    // The viewport (bottom right, 64 x 48 logical at scale 1.5) now shows red on the GPU.
    let (x, y) = (ui_scene::W as i32 - 6 - 48, ui_scene::H as i32 - 6 - 36);
    assert_eq!(px.get(x, y), Some(Color::new(255, 0, 0, 255)));
}

fn c_theme_text(t: &BkUiTheme) -> Result<String, i32> {
    let mut n = 0usize;
    let code = unsafe { bk_ui_theme_to_text(t, null_mut(), 0, &mut n) };
    if code != BK_OK {
        return Err(code);
    }
    let mut buf = vec![0u8; n];
    assert_eq!(unsafe { bk_ui_theme_to_text(t, buf.as_mut_ptr(), n, &mut n) }, BK_OK);
    assert_eq!(n, buf.len());
    Ok(String::from_utf8(buf).unwrap())
}

#[test]
fn theme_text_matches_rust() {
    unsafe {
        let mut t: BkUiTheme = std::mem::zeroed();
        assert_eq!(bk_ui_theme_default(&mut t), BK_OK);
        assert_eq!(c_theme_text(&t).unwrap(), ui::Theme::default().to_text());
        // a short buffer gets a prefix and the full length
        let mut small = [0u8; 10];
        let mut n = 0usize;
        assert_eq!(bk_ui_theme_to_text(&t, small.as_mut_ptr(), 10, &mut n), BK_OK);
        assert_eq!(&small, b"brightkiln");
        assert_eq!(n, ui::Theme::default().to_text().len());
        assert_eq!(bk_ui_theme_to_text(&t, null_mut(), 5, &mut n), BK_ERR_NULL);
        assert_eq!(bk_ui_theme_to_text(null(), null_mut(), 0, &mut n), BK_ERR_NULL);
        assert_eq!(bk_ui_theme_to_text(&t, null_mut(), 0, null_mut()), BK_ERR_NULL);
        let mut bad = t;
        bad.button.text_px = 0.0;
        assert_eq!(c_theme_text(&bad), Err(BK_ERR_INVALID));

        let text = "brightkiln theme 1\nbutton.text_px = 20\nfocus = 1 2 3 4\n";
        let (p, l) = s(text);
        let mut line = 99u32;
        let mut got: BkUiTheme = std::mem::zeroed();
        assert_eq!(bk_ui_theme_from_text(p, l, &mut line, &mut got), BK_OK);
        assert_eq!(line, 99); // untouched on success
        let rust = ui::Theme::from_text(text).unwrap();
        assert_eq!(c_theme_text(&got).unwrap(), rust.to_text());
        assert_eq!(got.focus, 0x01020304);

        let before = got;
        let (p, l) = s("brightkiln theme 1\n\nbutton.text_px = 900\n");
        assert_eq!(bk_ui_theme_from_text(p, l, &mut line, &mut got), BK_ERR_INVALID);
        assert_eq!(line, 3);
        assert_eq!(c_theme_text(&got), c_theme_text(&before)); // unchanged
        assert_eq!(bk_ui_theme_from_text(p, l, null_mut(), &mut got), BK_ERR_INVALID);
        assert_eq!(bk_ui_theme_from_text(p, l, null_mut(), null_mut()), BK_ERR_NULL);
        let raw = [0xffu8, 0xfe];
        assert_eq!(bk_ui_theme_from_text(raw.as_ptr() as *const c_char, 2, &mut line, &mut got), BK_ERR_INVALID);

        let dir = std::env::temp_dir().join(format!("bk_ffi_theme_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.txt");
        let ps = path.to_str().unwrap();
        let (pp, pl) = s(ps);
        assert_eq!(bk_ui_theme_save(&got, pp, pl), BK_OK);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), rust.to_text());
        let mut back: BkUiTheme = std::mem::zeroed();
        assert_eq!(bk_ui_theme_load(pp, pl, &mut line, &mut back), BK_OK);
        assert_eq!(c_theme_text(&back), c_theme_text(&got));
        assert_eq!(bk_ui_theme_save(&bad, pp, pl), BK_ERR_INVALID);
        std::fs::write(&path, "brightkiln theme 1\nfocus = x\n").unwrap();
        assert_eq!(bk_ui_theme_load(pp, pl, &mut line, &mut back), BK_ERR_INVALID);
        assert_eq!(line, 2);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(bk_ui_theme_load(pp, pl, &mut line, &mut back), BK_ERR_IO);
        assert_eq!(bk_ui_theme_save(&got, pp, pl), BK_ERR_IO);
    }
}

/// The same immediate-style frames through C and Rust: the same ids, answers and values.
#[test]
fn imm_matches_rust() {
    unsafe {
        let c = new_ui(320, 240);
        let mut r = Ui::new(320, 240);
        let mut cp = 0u32;
        assert_eq!(bk_ui_add_column(c, BK_UI_ROOT, &mut cp), BK_OK);
        let rp = r.add_column(r.root()).unwrap();
        assert_eq!(cp, rp.0);
        let (mut con, mut ron) = (0i32, false);
        let (mut cv, mut rv) = (0.5f32, 0.5f32);
        let (mut rname, mut cname) = (String::from("n"), String::from("n"));
        for frame in 0..6u32 {
            // C frame
            assert_eq!(bk_ui_imm_begin(c, cp), BK_OK);
            let (p, l) = s("hello");
            let mut lbl = 0;
            assert_eq!(bk_ui_imm_label(c, p, l, &mut lbl), BK_OK);
            let mut row = 0;
            assert_eq!(
                bk_ui_imm_begin_grid(c, [csize(Size::Fit), csize(Size::Fill(1.0))].as_ptr(), 2, &mut row),
                BK_OK
            );
            let (p, l) = s("on");
            let cch = bk_ui_imm_checkbox(c, p, l, &mut con);
            let csl = bk_ui_imm_slider(c, 0.0, 1.0, &mut cv);
            assert_eq!(bk_ui_imm_end_scope(c), BK_OK);
            let (p, l) = s(&cname);
            let ctx = bk_ui_imm_text_input(c, p, l);
            let mut ct = 0;
            assert_eq!(bk_ui_imm_last(c, &mut ct), BK_OK);
            if ctx == 1 {
                let mut n = 0usize;
                let mut buf = [0u8; 64];
                assert_eq!(bk_ui_text(c, ct, buf.as_mut_ptr(), 64, &mut n), BK_OK);
                cname = String::from_utf8(buf[..n].to_vec()).unwrap();
            }
            let mut cbtn = 0;
            if frame % 2 == 0 {
                let (p, l) = s("odd");
                assert_eq!(bk_ui_imm_id(c, p, l), BK_OK);
                let (p, l) = s("Go");
                assert_eq!(bk_ui_imm_button(c, p, l), 0);
                assert_eq!(bk_ui_imm_last(c, &mut cbtn), BK_OK);
            }
            assert_eq!(bk_ui_imm_end(c), BK_OK);

            // Rust frame
            r.imm_begin(rp).unwrap();
            assert_eq!(r.imm_label("hello").unwrap().0, lbl);
            assert_eq!(r.imm_begin_grid(&[Size::Fit, Size::Fill(1.0)]).unwrap().0, row);
            assert_eq!(i32::from(r.imm_checkbox("on", &mut ron).unwrap()), cch);
            assert_eq!(i32::from(r.imm_slider(0.0, 1.0, &mut rv).unwrap()), csl);
            r.imm_end_scope().unwrap();
            assert_eq!(i32::from(r.imm_text_input(&mut rname).unwrap()), ctx);
            assert_eq!(r.imm_last().unwrap().0, ct);
            if frame % 2 == 0 {
                r.imm_id("odd").unwrap();
                assert!(!r.imm_button("Go").unwrap());
                assert_eq!(r.imm_last().unwrap().0, cbtn);
            }
            r.imm_end().unwrap();
            assert_eq!((con != 0, cv.to_bits(), &cname), (ron, rv.to_bits(), &rname));

            // The user acts on both between frames.
            let kids = r.children(WidgetId(row)).unwrap().to_vec();
            match frame {
                1 => {
                    r.set_checked(kids[0], true).unwrap();
                    assert_eq!(bk_ui_set_checked(c, kids[0].0, 1), BK_OK);
                }
                2 => {
                    r.set_value(kids[1], 0.75).unwrap();
                    assert_eq!(bk_ui_set_value(c, kids[1].0, 0.75), BK_OK);
                }
                3 => {
                    r.focus(WidgetId(ct)).unwrap();
                    r.type_text("x");
                    assert_eq!(bk_ui_focus(c, ct), BK_OK);
                    let (p, l) = s("x");
                    assert!(bk_ui_type_text(c, p, l) >= 0);
                }
                _ => {}
            }
        }
        assert!(ron && rv == 0.75 && rname == "nx");
        // Misuse.
        let mut x = 0;
        assert_eq!(bk_ui_imm_end(c), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_end_scope(c), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_begin(c, 999), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_begin(c, cp), BK_OK);
        assert_eq!(bk_ui_imm_slider(c, 0.0, 1.0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_imm_begin_row(c, null_mut()), BK_OK); // the id is optional
        assert_eq!(bk_ui_imm_end_scope(c), BK_OK);
        assert_eq!(bk_ui_imm_last(c, &mut x), BK_OK);
        assert_ne!(x, 0);
        assert_eq!(bk_ui_imm_end(c), BK_OK);
        assert_eq!(bk_ui_imm_active(null()), BK_ERR_NULL);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}
