//! The UI C API against the Rust one: random trees built through C lay out exactly as in Rust, random input gives
//! the same events, focus and values, the draw list and the drawn pixels match, and every call checks its handle,
//! ids, pointers and values.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

#[path = "support/ui_scene.rs"]
mod ui_scene;

use brightkiln::actions::Mods;
use brightkiln::keys::*;
use brightkiln::ui::{
    Align, Anchor, DrawCmd, Edges, Orientation, Size, Ui, UiEvent, UiEventKind, WidgetId, WidgetKind,
};
use brightkiln::ui::{Anim, AnimProp, Ease, PropValue, Property, PropertySource};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::c_char;
use std::os::raw::c_void;
use std::ptr::{null, null_mut};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{bk_font_builtin, bk_surface_from_rgba, bk_surface_new, via_handle};
#[cfg(feature = "gpu")]
use old_api::{canvas_copy, canvas_handle, context_handle, gpu_image_handle};

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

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
        UiEventKind::Scrolled => BK_UI_EVENT_SCROLLED,
        UiEventKind::Reordered => BK_UI_EVENT_REORDERED,
        UiEventKind::Docked => BK_UI_EVENT_DOCKED,
        UiEventKind::Expanded { .. } => BK_UI_EVENT_EXPANDED,
        UiEventKind::Collapsed { .. } => BK_UI_EVENT_COLLAPSED,
        UiEventKind::Toggled { .. } => BK_UI_EVENT_TOGGLED,
        UiEventKind::Sorted { .. } => BK_UI_EVENT_SORTED,
        UiEventKind::ColumnResized { .. } => BK_UI_EVENT_COLUMN_RESIZED,
        UiEventKind::Edited { .. } => BK_UI_EVENT_EDITED,
        UiEventKind::AnimDone { .. } => BK_UI_EVENT_ANIM_DONE,
        _ => unreachable!(),
    }
}

/// A Rust event as the C struct the API should give.
fn cev(e: UiEvent) -> BkUiEvent {
    let (data, ascending) = match e.kind {
        UiEventKind::Expanded { key }
        | UiEventKind::Collapsed { key }
        | UiEventKind::Toggled { key }
        | UiEventKind::Edited { key } => (key, 0),
        UiEventKind::AnimDone { anim } => (u64::from(anim.0), 0),
        UiEventKind::Sorted { column, ascending } => (u64::from(column), u32::from(ascending)),
        UiEventKind::ColumnResized { column } => (u64::from(column), 0),
        _ => (0, 0),
    };
    BkUiEvent { widget: e.widget.0, kind: cevent(e.kind), data, ascending, ..Default::default() }
}

/// A Rust draw command as the C structs the API should give (one per line of laid-out text), plus their text.
fn ccmd(c: &DrawCmd) -> Vec<(BkUiDrawCmd, String)> {
    if let DrawCmd::Layout { x, y, layout, lines, color } = c {
        // Labels here use the built-in font (id 1) at one size.
        let px = layout.glyphs().first().map_or(0.0, |g| g.size);
        return layout.lines()[lines.clone()]
            .iter()
            .map(|l| {
                let t = &layout.text()[l.range.clone()];
                let t = t.strip_suffix('\n').unwrap_or(t).to_string();
                let cmd = BkUiDrawCmd {
                    kind: BK_UI_DRAW_LAYOUT,
                    x: (*x as f64 + l.x as f64).round() as i32,
                    y: (*y as f64 + l.top as f64).round() as i32,
                    px,
                    color: color.to_u32(),
                    font: 1,
                    text_len: t.len(),
                    ..BkUiDrawCmd::default()
                };
                (cmd, t)
            })
            .collect();
    }
    vec![ccmd1(c)]
}

fn ccmd1(c: &DrawCmd) -> (BkUiDrawCmd, String) {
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
        other => panic!("no C form for {other:?}"),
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
            let t = if c.kind == BK_UI_DRAW_TEXT || c.kind == BK_UI_DRAW_LAYOUT {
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
            Some(w) => prop_assert_eq!(e, cev(w)),
            None => break,
        }
    }
    let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().flat_map(ccmd).collect();
    prop_assert_eq!(c_draw_list(c), want);
    Ok(())
}

#[derive(Clone, Debug)]
enum Input {
    Move(i32, i32),
    Button(i32, bool, i32, i32),
    Left,
    Key(i32, bool, u32),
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
        (key, any::<bool>(), 0u32..16).prop_map(|(k, d, m)| Input::Key(k, d, m)),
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
        Input::Key(k, d, m) => {
            (i32::from(ui.key(*k, *d, Mods::from_bits(*m).unwrap())), unsafe { bk_ui_key(c, *k, i32::from(*d), *m) })
        }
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
    assert_eq!(unsafe { via_handle(&mut b, |h__| bk_ui_draw(c, h__)) }, BK_OK);
    assert_eq!(a.as_bytes(), b.as_bytes());
    let want: Vec<(BkUiDrawCmd, String)> = rust.draw_list().iter().flat_map(ccmd).collect();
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
        assert_eq!(bk_ui_layout(DEAD_HANDLE as *mut BkUi), BK_ERR_HANDLE);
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

        // 0.36: `struct_size` first, set by the caller; a wrong one is refused before anything is read or written.
        for size in [0, 8, std::mem::size_of::<BkUiTheme>() - 4, std::mem::size_of::<BkUiTheme>() + 8] {
            let bad = BkUiTheme { struct_size: size, ..t };
            assert_eq!(bk_ui_set_theme(ui, &bad), BK_ERR_INVALID);
            assert!(last_error().contains("BkUiTheme.struct_size"), "{}", last_error());
            let mut out = BkUiTheme { struct_size: size, focus: 7, ..BkUiTheme::default() };
            assert_eq!(bk_ui_theme(ui, &mut out), BK_ERR_INVALID);
            assert_eq!(bk_ui_theme_default(&mut out), BK_ERR_INVALID);
            assert_eq!((out.struct_size, out.focus), (size, 7), "untouched");
            let (p, n) = s("brightkiln theme 1\n");
            assert_eq!(bk_ui_theme_from_text(p, n, null_mut(), &mut out), BK_ERR_INVALID);
            assert_eq!(out.focus, 7);
        }
        let mut d = BkUiTheme::default();
        assert_eq!(bk_ui_theme_default(&mut d), BK_OK);
        assert_eq!(d.struct_size, std::mem::size_of::<BkUiTheme>());
        assert_eq!(d.selection_inactive, ui::Theme::default().selection_inactive.to_u32());
        // Byte for byte, padding included (C compares themes with `memcmp`).
        let size = std::mem::size_of::<BkUiTheme>();
        let bytes = |t: &BkUiTheme| std::slice::from_raw_parts((t as *const BkUiTheme).cast::<u8>(), size).to_vec();
        let mut junk = BkUiTheme::default();
        std::ptr::write_bytes((&mut junk as *mut BkUiTheme).cast::<u8>(), 0xa5, size);
        junk.struct_size = size;
        assert_eq!(bk_ui_theme_default(&mut junk), BK_OK);
        assert_eq!(bytes(&junk), bytes(&d));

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
        let f = bk_font_builtin();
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
        assert_eq!(caret, 6, "bytes, as the text engine counts (0.36)");
        let mut chars = 0;
        assert_eq!(bk_ui_text_chars(ui, ti, &mut chars), BK_OK);
        assert_eq!(chars, 5);
        assert_eq!(bk_ui_text_bytes_to_chars(ui, ti, 6, &mut chars), BK_OK);
        assert_eq!(chars, 5);
        assert_eq!(bk_ui_text_bytes_to_chars(ui, ti, 2, &mut chars), BK_ERR_INVALID, "inside \"é\"");
        assert_eq!(bk_ui_text_bytes_to_chars(ui, ti, 7, &mut chars), BK_ERR_INVALID, "past the end");
        assert_eq!(bk_ui_text_bytes_to_chars(ui, ti, 6, null_mut()), BK_ERR_NULL);
        let mut byte = 0;
        assert_eq!(bk_ui_text_chars_to_bytes(ui, ti, 2, &mut byte), BK_OK);
        assert_eq!(byte, 3);
        assert_eq!(bk_ui_text_chars_to_bytes(ui, ti, 6, &mut byte), BK_ERR_INVALID);
        assert_eq!(bk_ui_text_chars_to_bytes(ui, sl, 0, &mut byte), BK_ERR_INVALID);
        assert_eq!(bk_ui_text_chars(ui, sl, &mut chars), BK_ERR_INVALID);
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
        assert_eq!(e, BkUiEvent { widget: ti, kind: BK_UI_EVENT_CHANGED, ..Default::default() });
        assert_eq!(bk_ui_key(ui, BK_K_RETURN, 1, 0), 1);
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: ti, kind: BK_UI_EVENT_SUBMITTED, ..Default::default() });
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
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, BK_MOD_SHIFT), 1); // wraps backwards
        assert_eq!(bk_ui_focused(ui, &mut f), 1);
        assert_eq!(f, b);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 16), BK_ERR_INVALID);
        assert_eq!(bk_ui_key(ui, BK_K_TAB, 1, 0x101), BK_ERR_INVALID);
        assert_eq!(bk_ui_key(ui, BK_K_SPACE, 1, BK_MOD_CTRL | BK_MOD_ALT | BK_MOD_SUPER), 1);
        assert_eq!(bk_ui_clicked(ui, b), 1);
        assert_eq!(bk_ui_clicked(ui, a), 0);
        assert_eq!(bk_ui_key(ui, BK_K_ESCAPE, 1, 0), 1);
        let mut e = BkUiEvent::default();
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: b, kind: BK_UI_EVENT_CLICKED, ..Default::default() });
        assert_eq!(bk_ui_poll(ui, &mut e), 1);
        assert_eq!(e, BkUiEvent { widget: b, kind: BK_UI_EVENT_BACK, ..Default::default() });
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
        assert_eq!(bk_ui_handle_actions(ui, DEAD_HANDLE as *const BkActions, &nav), BK_ERR_HANDLE);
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

/// A label wrapping at the width the layout gives it (`bk_ui_set_wrap`, 0.35) comes as one `BK_UI_DRAW_LAYOUT` per
/// line, with its text, the same as the Rust list's lines.
#[test]
fn wrapping_labels_come_line_by_line() {
    let text = "A label long enough to wrap onto lines";
    let ui = new_ui(300, 200);
    let mut rust = Ui::new(300, 200);
    unsafe {
        let mut col = 0;
        assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut col), BK_OK);
        assert_eq!(bk_ui_set_size(ui, col, csize(Size::Fixed(90.0)), csize(Size::Fit)), BK_OK);
        let mut a = 0;
        let (p, n) = s(text);
        assert_eq!(bk_ui_add_label(ui, col, p, n, &mut a), BK_OK);
        assert_eq!(bk_ui_wrap(ui, a), 0);
        assert_eq!(bk_ui_set_wrap(ui, a, 1), BK_OK);
        assert_eq!(bk_ui_wrap(ui, a), 1);
        let rc = rust.add_column(rust.root()).unwrap();
        rust.set_size(rc, Size::Fixed(90.0), Size::Fit).unwrap();
        let ra = rust.add_label(rc, text).unwrap();
        rust.set_wrap(ra, true).unwrap();
        let list = c_draw_list(ui);
        let lines: Vec<&(BkUiDrawCmd, String)> = list.iter().filter(|(c, _)| c.kind == BK_UI_DRAW_LAYOUT).collect();
        assert!(lines.len() >= 3, "{lines:?}");
        assert_eq!(lines.iter().map(|(_, t)| t.as_str()).collect::<String>(), text);
        assert!(lines.windows(2).all(|w| w[1].0.y > w[0].0.y), "one under another");
        let want: Vec<(BkUiDrawCmd, String)> = rust.draw_list().iter().flat_map(ccmd).collect();
        assert_eq!(list, want);
        bk_ui_free(ui);
    }
}

#[cfg(feature = "window")]
fn ev(kind: u32, a: i32, b: i32, c: i32) -> InputEvent {
    InputEvent { kind, a, b, c, ..Default::default() }
}

/// An event's `mods` go straight into `bk_ui_key` (one set of bits since 0.37): for each of the 16 combinations the
/// key does what the event does through `bk_ui_handle_event`, and what Rust does with the event.
#[cfg(feature = "window")]
#[test]
fn an_events_mods_are_the_ui_keys_mods() {
    assert_eq!([BK_MOD_SHIFT, BK_MOD_CTRL, BK_MOD_ALT, BK_MOD_SUPER], [1, 2, 4, 8]);
    let mut results = std::collections::HashSet::new();
    for mods in 0..16u32 {
        for code in [BK_K_A, BK_K_LEFT, BK_K_HOME, BK_K_BACKSPACE, BK_K_Z] {
            let e = InputEvent { mods, ..ev(BK_EV_KEYDOWN, code, -1, 0) };
            assert_eq!(e.modifiers(), Mods::from_bits(mods).unwrap());
            // each of the three presses the key, then types over whatever it selected
            let mut rust = Ui::new(300, 200);
            rust.set_platform(brightkiln::ui::Platform::Other);
            let field = rust.add_text_input(rust.root(), "one two three").unwrap();
            rust.focus(field).unwrap();
            let took = i32::from(rust.handle_event(&e));
            rust.type_text("X");
            let want = (took, rust.text(field).map(str::to_string));
            for by_event in [true, false] {
                let ui = new_ui(300, 200);
                unsafe {
                    let mut ti = 0;
                    let (p, n) = s("one two three");
                    assert_eq!(bk_ui_add_text_input(ui, BK_UI_ROOT, p, n, &mut ti), BK_OK);
                    assert_eq!(bk_ui_focus(ui, ti), BK_OK);
                    assert_eq!(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER), BK_OK);
                    let took = if by_event { bk_ui_handle_event(ui, &e) } else { bk_ui_key(ui, code, 1, e.mods) };
                    let (p, n) = s("X");
                    bk_ui_type_text(ui, p, n);
                    assert_eq!((took, c_text(ui, ti)), want, "mods {mods}, key {code}, by event {by_event}");
                    bk_ui_free(ui);
                }
            }
            results.insert((code, want));
        }
    }
    assert!(results.len() > 8, "the modifiers must make a difference: {results:?}");
    // bits that are no modifier are refused by the calls and left out of an event's modifiers
    let ui = new_ui(300, 200);
    unsafe {
        assert_eq!(bk_ui_key(ui, BK_K_A, 1, 16), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_modifiers(ui, 1 << 31), BK_ERR_INVALID);
        bk_ui_free(ui);
    }
    let odd = InputEvent { mods: 16 | BK_MOD_CTRL, ..Default::default() };
    assert_eq!(odd.modifiers(), Mods::CTRL);
    assert_eq!(PointerState { mods: 32 | BK_MOD_SHIFT, ..Default::default() }.modifiers(), Mods::SHIFT);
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
    let Some(ctx) = (unsafe { context_handle() }) else { return };
    let c = c_scene();
    let mut soft = Surface::new(ui_scene::W, ui_scene::H);
    soft.fill(Color::new(40, 70, 60, 255));
    let canvas = unsafe { canvas_handle(ctx, ui_scene::W, ui_scene::H) };
    unsafe {
        assert_eq!(bk_gpu_canvas_clear(canvas, Color::new(40, 70, 60, 255).to_u32()), BK_OK);
        assert_eq!(via_handle(&mut soft, |h__| bk_ui_draw(c, h__)), BK_OK);
        assert_eq!(bk_ui_draw_canvas(c, canvas), BK_OK);
        assert_eq!(bk_ui_draw_canvas(c, null_mut()), BK_ERR_NULL);
    }
    let got = unsafe { canvas_copy(canvas) };
    assert!(soft.diff(&got).is_some_and(|(max, _)| max <= 2));
    // A pinned GPU image: the C handle stays the caller's.
    let red = Surface::from_rgba(16, 12, [255, 0, 0, 255].repeat(16 * 12)).unwrap();
    let gimg = unsafe { gpu_image_handle(ctx, &red) };
    unsafe {
        // The viewport shows image 2 (16 x 12).
        assert_eq!(bk_ui_set_gpu_image(c, 2, gimg), BK_OK);
        assert_eq!(bk_ui_set_gpu_image(c, 9, gimg), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_gpu_image(c, 2, null()), BK_ERR_NULL);
        let wrong = gpu_image_handle(ctx, &Surface::new(3, 3));
        assert_eq!(bk_ui_set_gpu_image(c, 2, wrong), BK_ERR_INVALID);
        assert_eq!(bk_gpu_image_free(wrong), BK_OK);
        assert_eq!(bk_gpu_canvas_clear(canvas, Color::new(0, 0, 0, 255).to_u32()), BK_OK);
        assert_eq!(bk_ui_draw_canvas(c, canvas), BK_OK);
        bk_ui_free(c);
        assert_eq!(bk_gpu_image_free(gimg), BK_OK);
    }
    let px = unsafe { canvas_copy(canvas) };
    unsafe {
        assert_eq!(bk_gpu_canvas_free(canvas), BK_OK);
        assert_eq!(bk_gpu_context_free(ctx), BK_OK);
    }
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
        let mut t = BkUiTheme::default();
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
        let mut got = BkUiTheme::default();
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
        let mut back = BkUiTheme::default();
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
        // Panels: a split of a list pane and tabs (one page holding a scroll box), with the user's tab choice,
        // tab order and pane weights kept by the widgets.
        let mut cq = 0u32;
        assert_eq!(bk_ui_add_column(c, BK_UI_ROOT, &mut cq), BK_OK);
        let rq = r.add_column(r.root()).unwrap();
        assert_eq!(cq, rq.0);
        let mut pages: Vec<&str> = vec!["Scene", "Assets", "Log"];
        for frame in 0..6u32 {
            if frame == 3 {
                pages = vec!["Log", "Scene", "Shader"];
            }
            assert_eq!(bk_ui_imm_begin(c, cq), BK_OK);
            r.imm_begin(rq).unwrap();
            let mut id = 0u32;
            let o = if frame < 4 { BK_UI_HORIZONTAL } else { BK_UI_VERTICAL };
            assert_eq!(bk_ui_imm_begin_split(c, o, &mut id), BK_OK);
            let ro = if frame < 4 { Orientation::Horizontal } else { Orientation::Vertical };
            assert_eq!(r.imm_begin_split(ro).unwrap().0, id);
            assert_eq!(bk_ui_imm_begin_scroll(c, &mut id), BK_OK);
            assert_eq!(r.imm_begin_scroll().unwrap().0, id);
            assert_eq!(bk_ui_imm_pane_weight(c, 2.0), BK_OK);
            r.imm_pane_weight(2.0).unwrap();
            let (p, l) = s("item");
            assert_eq!(bk_ui_imm_label(c, p, l, null_mut()), BK_OK);
            r.imm_label("item").unwrap();
            assert_eq!(bk_ui_imm_end_scope(c), BK_OK);
            r.imm_end_scope().unwrap();
            assert_eq!(bk_ui_imm_begin_tabs(c, &mut id), BK_OK);
            let tabs = r.imm_begin_tabs().unwrap();
            assert_eq!(tabs.0, id);
            for t in &pages {
                let (p, l) = s(t);
                let shown = bk_ui_imm_begin_tab(c, p, l);
                assert_eq!(i32::from(r.imm_begin_tab(t).unwrap()), shown);
                assert_eq!(bk_ui_imm_last(c, &mut id), BK_OK);
                assert_eq!(r.imm_last().unwrap().0, id);
                assert_eq!(bk_ui_imm_end_scope(c), BK_OK);
                r.imm_end_scope().unwrap();
            }
            assert_eq!(bk_ui_imm_end(c), BK_OK);
            r.imm_end().unwrap();
            let kids = r.children(tabs).unwrap().to_vec();
            let mut ck = [0u32; 8];
            let mut n = 0usize;
            assert_eq!(bk_ui_children(c, tabs.0, ck.as_mut_ptr(), 8, &mut n), BK_OK);
            assert_eq!(&ck[..n], kids.iter().map(|k| k.0).collect::<Vec<_>>());
            let split = r.children(rq).unwrap()[0];
            let pane = r.children(split).unwrap()[0];
            let mut w = 0.0f32;
            assert_eq!(bk_ui_pane_weight(c, pane.0, &mut w), BK_OK);
            assert_eq!(Some(w), r.pane_weight(pane));
            match frame {
                1 => {
                    r.select_tab(kids[2]).unwrap();
                    assert_eq!(bk_ui_select_tab(c, kids[2].0), BK_OK);
                }
                2 => {
                    r.set_pane_weight(pane, 0.5).unwrap();
                    assert_eq!(bk_ui_set_pane_weight(c, pane.0, 0.5), BK_OK);
                }
                _ => {}
            }
        }
        // Misuse of the panel calls.
        assert_eq!(bk_ui_imm_begin(c, cq), BK_OK);
        let (p, l) = s("t");
        assert_eq!(bk_ui_imm_begin_tab(c, p, l), BK_ERR_INVALID);
        assert!(last_error().contains("tabs scope"));
        assert_eq!(bk_ui_imm_begin_split(c, 7, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_pane_weight(c, 1.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_begin_split(c, BK_UI_VERTICAL, null_mut()), BK_OK);
        assert_eq!(bk_ui_imm_begin_tabs(c, null_mut()), BK_OK);
        assert_eq!(bk_ui_imm_pane_weight(c, -1.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_pane_weight(c, 1.0), BK_OK);
        assert_eq!(bk_ui_imm_begin_tab(c, null(), 1), BK_ERR_NULL);
        assert_eq!(bk_ui_imm_end(c), BK_OK);
        assert_eq!(bk_ui_imm_begin_scroll(c, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_pane_weight(c, 1.0), BK_ERR_INVALID);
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

// ------------------------------------------------------------------ 0.29: panels, docking, views, text editing

fn c_read(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> Result<String, i32> {
    let mut len = 0usize;
    let r = f(null_mut(), 0, &mut len);
    if r != BK_OK {
        return Err(r);
    }
    let mut buf = vec![0u8; len];
    assert_eq!(f(buf.as_mut_ptr(), len, &mut len), BK_OK);
    Ok(String::from_utf8(buf).unwrap())
}

fn last_error() -> String {
    let mut buf = [0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).trim_end_matches('\0').to_string()
}

fn c_poll_all(c: *mut BkUi) -> Vec<BkUiEvent> {
    let mut v = Vec::new();
    let mut e = BkUiEvent::default();
    while unsafe { bk_ui_poll(c, &mut e) } == 1 {
        v.push(e);
    }
    v
}

fn rust_poll_all(ui: &mut Ui) -> Vec<BkUiEvent> {
    std::iter::from_fn(|| ui.poll()).map(cev).collect()
}

#[test]
fn panels_match_rust() {
    let mut ui = Ui::new(400, 300);
    let c = new_ui(400, 300);
    unsafe {
        let mut split = 0;
        assert_eq!(bk_ui_add_split(c, BK_UI_ROOT, BK_UI_VERTICAL, &mut split), BK_OK);
        let r_split = ui.add_split(ui.root(), brightkiln::ui::Orientation::Vertical).unwrap();
        let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
        assert_eq!(bk_ui_set_size(c, split, fill, fill), BK_OK);
        ui.set_size(r_split, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        assert_eq!(split, r_split.0);
        assert_eq!(bk_ui_add_split(c, BK_UI_ROOT, 7, &mut 0), BK_ERR_INVALID);
        let mut o = 9;
        assert_eq!(bk_ui_split_orientation(c, split, &mut o), BK_OK);
        assert_eq!(o, BK_UI_VERTICAL);
        assert_eq!(bk_ui_split_orientation(c, BK_UI_ROOT, &mut o), BK_ERR_INVALID);
        assert!(last_error().contains("wrong kind") || !last_error().is_empty());

        let (mut tabs, mut scroll) = (0, 0);
        assert_eq!(bk_ui_add_tabs(c, split, &mut tabs), BK_OK);
        assert_eq!(bk_ui_add_scroll(c, split, &mut scroll), BK_OK);
        let r_tabs = ui.add_tabs(r_split).unwrap();
        let r_scroll = ui.add_scroll(r_split).unwrap();
        assert_eq!(bk_ui_set_pane_weight(c, tabs, 3.0), BK_OK);
        ui.set_pane_weight(r_tabs, 3.0).unwrap();
        assert_eq!(bk_ui_set_pane_weight(c, tabs, -1.0), BK_ERR_INVALID);
        let mut w = 0.0;
        assert_eq!(bk_ui_pane_weight(c, tabs, &mut w), BK_OK);
        assert_eq!(w, 3.0);

        let mut pages = Vec::new();
        for t in ["One", "Two", "Three"] {
            let mut p = 0;
            assert_eq!(bk_ui_add_column(c, tabs, &mut p), BK_OK);
            let (q, n) = s(t);
            assert_eq!(bk_ui_set_tab_title(c, p, q, n), BK_OK);
            let rp = ui.add_column(r_tabs).unwrap();
            ui.set_tab_title(rp, t).unwrap();
            assert_eq!(c_read(|b, cap, l| bk_ui_tab_title(c, p, b, cap, l)).unwrap(), t);
            pages.push(p);
        }
        assert_eq!(bk_ui_select_tab(c, pages[1]), BK_OK);
        ui.select_tab(WidgetId(pages[1])).unwrap();
        let mut sel = 0;
        assert_eq!(bk_ui_selected_tab(c, tabs, &mut sel), 1);
        assert_eq!(sel, pages[1]);
        assert_eq!(bk_ui_selected_tab(c, split, &mut sel), BK_ERR_INVALID);

        for i in 0..30 {
            let mut l = 0;
            let t = format!("line {i}");
            let (q, n) = s(&t);
            assert_eq!(bk_ui_add_label(c, scroll, q, n, &mut l), BK_OK);
            ui.add_label(r_scroll, &t).unwrap();
        }
        assert_eq!(bk_ui_set_scroll_axes(c, scroll, 0, 1), BK_OK);
        ui.set_scroll_axes(r_scroll, false, true).unwrap();
        assert_eq!(bk_ui_set_scroll_axes(c, tabs, 0, 1), BK_ERR_INVALID);
        let (mut ax, mut ay) = (5, 5);
        assert_eq!(bk_ui_scroll_axes(c, scroll, &mut ax, &mut ay), BK_OK);
        assert_eq!((ax, ay), (0, 1));
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_tab_rect(c, pages[2], &mut r), 1);
        assert_eq!(r, cr(ui.tab_rect(WidgetId(pages[2])).unwrap()));
        let (mut cw, mut ch) = (0.0, 0.0);
        assert_eq!(bk_ui_scroll_content_size(c, scroll, &mut cw, &mut ch), BK_OK);
        assert_eq!((cw, ch), ui.scroll_content_size(r_scroll).unwrap());
        let sr = ui.rect(r_scroll).unwrap();
        let (x, y) = (sr.x + 5, sr.y + 5);
        assert_eq!(bk_ui_pointer_wheel(c, 0.0, -2.0, x, y), i32::from(ui.pointer_wheel(0.0, -2.0, x, y)));
        assert_eq!(c_poll_all(c), rust_poll_all(&mut ui));
        let (mut ox, mut oy) = (0.0, 0.0);
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
        assert_eq!(bk_ui_scroll_offset(c, scroll, &mut ox, &mut oy), BK_OK);
        assert_eq!((ox, oy), ui.scroll_offset(r_scroll).unwrap());
        assert!(oy > 0.0);
        assert_eq!(bk_ui_set_scroll_offset(c, scroll, 0.0, 10.0), BK_OK);
        ui.set_scroll_offset(r_scroll, (0.0, 10.0)).unwrap();
        let last = *c_children(c, scroll).last().unwrap();
        assert_eq!(bk_ui_scroll_into_view(c, last), BK_OK);
        ui.scroll_into_view(WidgetId(last)).unwrap();
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
        assert_eq!(bk_ui_scroll_offset(c, scroll, &mut ox, null_mut()), BK_OK);
        assert_eq!(ox, ui.scroll_offset(r_scroll).unwrap().0);
        assert_eq!(bk_ui_scroll_offset(c, split, &mut ox, &mut oy), BK_ERR_INVALID);
        // a tab click through C gives the same events and draw list
        let tr = ui.tab_rect(WidgetId(pages[0])).unwrap();
        for d in [true, false] {
            assert_eq!(
                bk_ui_pointer_button(c, 1, i32::from(d), tr.x + 2, tr.y + 2),
                i32::from(ui.pointer_button(1, d, tr.x + 2, tr.y + 2))
            );
        }
        assert_eq!(c_poll_all(c), rust_poll_all(&mut ui));
        let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().flat_map(ccmd).collect();
        assert_eq!(c_draw_list(c), want);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

fn cr(r: Rect) -> BkUiRect {
    BkUiRect { x: r.x, y: r.y, w: r.w, h: r.h }
}

#[test]
fn docking_matches_rust() {
    use brightkiln::ui::{DockSide, DockTarget};
    let mut ui = Ui::new(500, 400);
    let c = new_ui(500, 400);
    unsafe {
        let mut dock = 0;
        assert_eq!(bk_ui_add_dock(c, BK_UI_ROOT, &mut dock), BK_OK);
        let rd = ui.add_dock(ui.root()).unwrap();
        let mut ids = Vec::new();
        for (n, t) in [("scene", "Scene"), ("tree", "Tree"), ("props", "Properties")] {
            let mut p = 0;
            let ((np, nl), (tp, tl)) = (s(n), s(t));
            assert_eq!(bk_ui_add_dock_panel(c, dock, np, nl, tp, tl, &mut p), BK_OK);
            assert_eq!(p, ui.add_dock_panel(rd, n, t).unwrap().0);
            ids.push(p);
        }
        let (np, nl) = s("bad name!");
        assert_eq!(bk_ui_add_dock_panel(c, dock, np, nl, np, nl, &mut 0), BK_ERR_INVALID);
        let mut p = 0;
        let (np, nl) = s("tree");
        assert_eq!(bk_ui_dock_panel(c, dock, np, nl, &mut p), 1);
        assert_eq!(p, ids[1]);
        let (np, nl) = s("nope");
        assert_eq!(bk_ui_dock_panel(c, dock, np, nl, &mut p), 0);
        assert_eq!(p, 0);
        assert_eq!(c_read(|b, cap, l| bk_ui_dock_panel_name(c, ids[2], b, cap, l)).unwrap(), "props");
        let mut root = 0;
        assert_eq!(bk_ui_dock_root(c, dock, &mut root), 1);
        let targets = [
            (
                BkUiDockTarget { kind: BK_UI_DOCK_SPLIT, node: root, side: BK_UI_SIDE_RIGHT, ..Default::default() },
                DockTarget::Split { node: WidgetId(root), side: DockSide::Right },
            ),
            (
                BkUiDockTarget { kind: BK_UI_DOCK_FLOAT, rect: [20.0, 30.0, 150.0, 100.0], ..Default::default() },
                DockTarget::Float { rect: (20.0, 30.0, 150.0, 100.0) },
            ),
        ];
        assert_eq!(bk_ui_dock_move(c, ids[1], &targets[0].0), BK_OK);
        ui.dock_move(WidgetId(ids[1]), targets[0].1).unwrap();
        assert_eq!(bk_ui_dock_move(c, ids[2], &targets[1].0), BK_OK);
        ui.dock_move(WidgetId(ids[2]), targets[1].1).unwrap();
        let bad = BkUiDockTarget { kind: 9, ..Default::default() };
        assert_eq!(bk_ui_dock_move(c, ids[0], &bad), BK_ERR_INVALID);
        assert_eq!(bk_ui_dock_move(c, ids[0], null()), BK_ERR_NULL);
        let stack = ui.parent(WidgetId(ids[1])).unwrap();
        let tab = BkUiDockTarget { kind: BK_UI_DOCK_TAB, node: stack.0, index: 0, ..Default::default() };
        assert_eq!(bk_ui_dock_move(c, ids[0], &tab), BK_OK);
        ui.dock_move(WidgetId(ids[0]), DockTarget::Tab { stack, index: 0 }).unwrap();

        let list = |f: unsafe extern "C" fn(*const BkUi, u32, *mut u32, usize, *mut usize) -> i32| {
            let mut n = 0usize;
            assert_eq!(f(c, dock, null_mut(), 0, &mut n), BK_OK);
            let mut v = vec![0u32; n];
            assert_eq!(f(c, dock, v.as_mut_ptr(), n, &mut n), BK_OK);
            v
        };
        let ws = |v: Vec<WidgetId>| v.into_iter().map(|w| w.0).collect::<Vec<_>>();
        assert_eq!(list(bk_ui_dock_panels), ws(ui.dock_panels(rd)));
        let floats = list(bk_ui_dock_floats);
        assert_eq!(floats, ws(ui.dock_floats(rd)));
        assert_eq!(floats.len(), 1);
        let mut d = 0;
        assert_eq!(bk_ui_dock_of(c, floats[0], &mut d), 1);
        assert_eq!(d, dock);
        assert_eq!(bk_ui_dock_of(c, BK_UI_ROOT, &mut d), 0);
        assert_eq!(bk_ui_set_float_rect(c, floats[0], 5.0, 6.0, 120.0, 90.0), BK_OK);
        ui.set_float_rect(WidgetId(floats[0]), (5.0, 6.0, 120.0, 90.0)).unwrap();
        let mut f = [0f32; 4];
        assert_eq!(bk_ui_float_rect(c, floats[0], &mut f[0], &mut f[1], &mut f[2], &mut f[3]), BK_OK);
        assert_eq!(f, [5.0, 6.0, 120.0, 90.0]);
        assert_eq!(bk_ui_raise_float(c, floats[0]), BK_OK);
        assert_eq!(bk_ui_raise_float(c, dock), BK_ERR_INVALID);

        let text = c_read(|b, cap, l| bk_ui_dock_layout_text(c, dock, b, cap, l)).unwrap();
        assert_eq!(text, ui.dock_layout_text(rd).unwrap());
        assert!(text.starts_with("brightkiln dock 1\n"));
        // errors: the line comes back
        let wrong = "brightkiln dock 1\nsplit horizontal\n  1 tabs scene\n  0 tabs tree\n";
        let mut line = 0;
        let (tp, tl) = s(wrong);
        assert_eq!(bk_ui_set_dock_layout_text(c, dock, tp, tl, &mut line), BK_ERR_INVALID);
        assert_eq!(line, 4);
        assert!(last_error().contains("dock layout line 4"));
        assert_eq!(c_read(|b, cap, l| bk_ui_dock_layout_text(c, dock, b, cap, l)).unwrap(), text);
        // save, rearrange, load back
        let path = std::env::temp_dir().join(format!("bk_ffi_dock_{}.txt", std::process::id()));
        let ps = path.to_str().unwrap().to_string();
        let (pp, pl) = s(&ps);
        assert_eq!(bk_ui_save_dock_layout(c, dock, pp, pl), BK_OK);
        let home = BkUiDockTarget { kind: BK_UI_DOCK_SPLIT, node: dock, side: BK_UI_SIDE_LEFT, ..Default::default() };
        assert_eq!(bk_ui_dock_move(c, ids[2], &home), BK_OK);
        assert_ne!(c_read(|b, cap, l| bk_ui_dock_layout_text(c, dock, b, cap, l)).unwrap(), text);
        assert_eq!(bk_ui_load_dock_layout(c, dock, pp, pl, null_mut()), BK_OK);
        assert_eq!(c_read(|b, cap, l| bk_ui_dock_layout_text(c, dock, b, cap, l)).unwrap(), text);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(bk_ui_load_dock_layout(c, dock, pp, pl, null_mut()), BK_ERR_IO);
        let (tp, tl) = s(&text);
        assert_eq!(bk_ui_set_dock_layout_text(c, dock, tp, tl, null_mut()), BK_OK);
        assert_eq!(bk_ui_dock_layout_text(c, BK_UI_ROOT, null_mut(), 0, &mut 0), BK_ERR_INVALID);
        let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().flat_map(ccmd).collect();
        assert_eq!(c_draw_list(c), want);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

// ---- views: the same data through a Rust RowSource and a C BkUiRowSource

/// Test data: `n` top-level rows (keys 1000 + i); every third has 4 children (keys parent * 10 + j).
#[derive(Clone)]
struct Data {
    n: usize,
    sorted_desc: bool,
}

impl Data {
    fn count(&self, parent: Option<u64>) -> usize {
        match parent {
            None => self.n,
            Some(k) if k < 10_000 && (k - 1000).is_multiple_of(3) => 4,
            Some(_) => 0,
        }
    }
    fn key(&self, parent: Option<u64>, i: usize) -> u64 {
        match parent {
            None if self.sorted_desc => 1000 + (self.n - 1 - i) as u64,
            None => 1000 + i as u64,
            Some(k) => k * 10 + i as u64,
        }
    }
    fn parent(&self, key: u64) -> Option<u64> {
        (key >= 10_000).then_some(key / 10)
    }
}

impl brightkiln::ui::RowSource for Data {
    fn count(&mut self, parent: Option<u64>) -> usize {
        Data::count(self, parent)
    }
    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut brightkiln::ui::ViewRow) {
        let k = Data::key(self, parent, index);
        row.key = k;
        row.cell(&format!("row {k}")).cell(&format!("{}", k % 7));
        row.check = (k < 10_000).then_some(k.is_multiple_of(2));
        row.has_children = self.count(Some(k)) > 0;
    }
    fn parent(&mut self, key: u64) -> Option<u64> {
        Data::parent(self, key)
    }
}

unsafe extern "C" fn d_count(user: *mut std::ffi::c_void, has: i32, parent: u64) -> usize {
    let d = &*(user as *const Data);
    d.count((has != 0).then_some(parent))
}

unsafe extern "C" fn d_row(user: *mut std::ffi::c_void, has: i32, parent: u64, index: usize, row: *mut BkUiRow) {
    let d = &*(user as *const Data);
    let k = d.key((has != 0).then_some(parent), index);
    assert_eq!(bk_ui_row_set_key(row, k), BK_OK);
    for t in [format!("row {k}"), format!("{}", k % 7)] {
        let (p, n) = s(&t);
        assert_eq!(bk_ui_row_add_cell(row, p, n), BK_OK);
    }
    if k < 10_000 {
        let checked = i32::from(k.is_multiple_of(2));
        assert_eq!(bk_ui_row_set_check(row, &checked), BK_OK);
    }
    assert_eq!(bk_ui_row_set_has_children(row, i32::from(d.count(Some(k)) > 0)), BK_OK);
}

unsafe extern "C" fn d_parent(user: *mut std::ffi::c_void, key: u64, out: *mut u64) -> i32 {
    let d = &*(user as *const Data);
    match d.parent(key) {
        Some(p) => {
            *out = p;
            1
        }
        None => 0,
    }
}

static RELEASED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe extern "C" fn d_release(user: *mut std::ffi::c_void) {
    drop(Box::from_raw(user as *mut Data));
    RELEASED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

fn c_source(d: &Data) -> BkUiRowSource {
    BkUiRowSource {
        user: Box::into_raw(Box::new(d.clone())) as *mut std::ffi::c_void,
        count: Some(d_count),
        row: Some(d_row),
        key: None,
        parent: Some(d_parent),
        find: None,
        release: Some(d_release),
    }
}

/// A view of `kind` (0 list, 1 tree, 2 table) in both, with the same data.
fn view_pair(kind: u8, n: usize) -> (Ui, *mut BkUi, u32) {
    let mut ui = Ui::new(360, 300);
    let c = new_ui(360, 300);
    let mut v = 0;
    let rv = unsafe {
        match kind {
            0 => {
                assert_eq!(bk_ui_add_list(c, BK_UI_ROOT, &mut v), BK_OK);
                ui.add_list(ui.root()).unwrap()
            }
            1 => {
                assert_eq!(bk_ui_add_tree(c, BK_UI_ROOT, &mut v), BK_OK);
                ui.add_tree(ui.root()).unwrap()
            }
            _ => {
                assert_eq!(bk_ui_add_table(c, BK_UI_ROOT, &mut v), BK_OK);
                let rv = ui.add_table(ui.root()).unwrap();
                for (t, w) in [("Name", Size::Fill(1.0)), ("Mod", Size::Fixed(60.0))] {
                    let (p, l) = s(t);
                    let mut col = 9;
                    assert_eq!(bk_ui_add_table_column(c, v, p, l, csize(w), &mut col), BK_OK);
                    assert_eq!(col, ui.add_table_column(rv, t, w).unwrap());
                }
                rv
            }
        }
    };
    assert_eq!(v, rv.0);
    unsafe {
        let fill = BkUiSize { kind: BK_UI_SIZE_FILL, value: 1.0 };
        assert_eq!(bk_ui_set_size(c, v, fill, fill), BK_OK);
        ui.set_size(rv, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        let d = Data { n, sorted_desc: false };
        assert_eq!(bk_ui_set_view_source(c, v, &c_source(&d)), BK_OK);
        ui.set_view_source(rv, Box::new(d)).unwrap();
        assert_eq!(bk_ui_set_selection_mode(c, v, BK_UI_SELECT_MULTI), BK_OK);
        ui.set_selection_mode(rv, brightkiln::ui::SelectionMode::Multi).unwrap();
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
    }
    (ui, c, v)
}

fn c_selection(c: *mut BkUi, v: u32) -> Vec<u64> {
    let mut n = 0usize;
    assert_eq!(unsafe { bk_ui_selection(c, v, null_mut(), 0, &mut n) }, BK_OK);
    let mut out = vec![0u64; n];
    assert_eq!(unsafe { bk_ui_selection(c, v, out.as_mut_ptr(), n, &mut n) }, BK_OK);
    out
}

fn same_view(ui: &mut Ui, c: *mut BkUi, v: u32) -> Result<(), TestCaseError> {
    let rv = WidgetId(v);
    prop_assert_eq!(c_poll_all(c), rust_poll_all(ui));
    let mut n = 0usize;
    prop_assert_eq!(unsafe { bk_ui_view_row_count(c, v, &mut n) }, BK_OK);
    prop_assert_eq!(n, ui.view_row_count(rv).unwrap());
    prop_assert_eq!(c_selection(c, v), ui.selection(rv).unwrap());
    let mut k = 7u64;
    let has = unsafe { bk_ui_view_cursor(c, v, &mut k) };
    let want = ui.view_cursor(rv);
    prop_assert_eq!((has, k), (i32::from(want.is_some()), want.unwrap_or(0)));
    let (mut ox, mut oy) = (0.0, 0.0);
    prop_assert_eq!(unsafe { bk_ui_scroll_offset(c, v, &mut ox, &mut oy) }, BK_OK);
    prop_assert_eq!((ox, oy), ui.scroll_offset(rv).unwrap());
    let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().flat_map(ccmd).collect();
    prop_assert_eq!(c_draw_list(c), want);
    Ok(())
}

#[derive(Clone, Debug)]
enum ViewInput {
    Key(i32, u32),
    Click(i32, i32, u32),
    Wheel(i8),
    Step,
    Invalidate,
}

fn view_input() -> impl Strategy<Value = ViewInput> {
    let key = proptest::sample::select(vec![
        BK_K_UP,
        BK_K_DOWN,
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_HOME,
        BK_K_END,
        BK_K_PAGEUP,
        BK_K_PAGEDOWN,
        BK_K_SPACE,
        BK_K_RETURN,
        BK_K_A,
    ]);
    prop_oneof![
        (key, 0u32..4).prop_map(|(k, m)| ViewInput::Key(k, m)),
        (0i32..360, 0i32..300, 0u32..4).prop_map(|(x, y, m)| ViewInput::Click(x, y, m)),
        (-3i8..4).prop_map(ViewInput::Wheel),
        Just(ViewInput::Step),
        Just(ViewInput::Invalidate),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn c_views_match_rust(kind in 0u8..3, n in 0usize..60, inputs in proptest::collection::vec(view_input(), 0..30)) {
        let (mut ui, c, v) = view_pair(kind, n);
        let rv = WidgetId(v);
        ui.focus(rv).unwrap();
        prop_assert_eq!(unsafe { bk_ui_focus(c, v) }, BK_OK);
        for (k, i) in inputs.iter().enumerate() {
            let (want, got) = match *i {
                ViewInput::Key(code, m) => {
                    let mods = Mods::from_bits(m).unwrap();
                    let r = i32::from(ui.key(code, true, mods));
                    ui.key(code, false, mods);
                    let g = unsafe { bk_ui_key(c, code, 1, m) };
                    unsafe { bk_ui_key(c, code, 0, m) };
                    (r, g)
                }
                ViewInput::Click(x, y, m) => {
                    ui.set_modifiers(Mods::from_bits(m).unwrap());
                    prop_assert_eq!(unsafe { bk_ui_set_modifiers(c, m) }, BK_OK);
                    let r = i32::from(ui.pointer_button(1, true, x, y)) + i32::from(ui.pointer_button(1, false, x, y));
                    let g = unsafe { bk_ui_pointer_button(c, 1, 1, x, y) + bk_ui_pointer_button(c, 1, 0, x, y) };
                    (r, g)
                }
                ViewInput::Wheel(d) => {
                    let r = i32::from(ui.pointer_wheel(0.0, f32::from(d), 50, 50));
                    (r, unsafe { bk_ui_pointer_wheel(c, 0.0, f32::from(d), 50, 50) })
                }
                ViewInput::Step => {
                    ui.step(0.25).unwrap();
                    (BK_OK, unsafe { bk_ui_step(c, 0.25) })
                }
                ViewInput::Invalidate => {
                    ui.view_invalidate(rv).unwrap();
                    (BK_OK, unsafe { bk_ui_view_invalidate(c, v) })
                }
            };
            prop_assert_eq!(got, want, "{:?}", i);
            if k % 5 == 4 {
                same_view(&mut ui, c, v)?;
            }
        }
        same_view(&mut ui, c, v)?;
        let mut t = 0.0f64;
        prop_assert_eq!(unsafe { bk_ui_time(c, &mut t) }, BK_OK);
        prop_assert_eq!(t, ui.time());
        prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    }
}

#[test]
fn view_calls_and_event_data() {
    let (mut ui, c, v) = view_pair(2, 20);
    let rv = WidgetId(v);
    unsafe {
        let mut key = 0u64;
        assert_eq!(bk_ui_view_row_at(c, v, 3, &mut key), 1);
        assert_eq!(key, 1003);
        assert_eq!(bk_ui_view_row_at(c, v, 999, &mut key), 0);
        assert_eq!(key, 0);
        let mut idx = 0usize;
        assert_eq!(bk_ui_view_row_index(c, v, 1005, &mut idx), 1);
        assert_eq!(idx, 5);
        assert_eq!(bk_ui_view_row_index(c, v, 10030, &mut idx), 0);
        assert_eq!(bk_ui_set_expanded(c, v, 1003, 1), BK_OK);
        ui.set_expanded(rv, 1003, true).unwrap();
        assert_eq!(bk_ui_is_expanded(c, v, 1003), 1);
        assert_eq!(bk_ui_view_row_index(c, v, 10030, &mut idx), 1);
        assert_eq!(idx, 4);
        assert_eq!(bk_ui_is_expanded(c, BK_UI_ROOT, 1003), BK_ERR_INVALID);
        let keys = [1001u64, 1002];
        assert_eq!(bk_ui_set_selection(c, v, keys.as_ptr(), 2), BK_OK);
        ui.set_selection(rv, &keys).unwrap();
        assert_eq!(bk_ui_is_selected(c, v, 1002), 1);
        assert_eq!(bk_ui_set_selection(c, v, null(), 2), BK_ERR_NULL);
        let mut m = 9;
        assert_eq!(bk_ui_selection_mode(c, v, &mut m), BK_OK);
        assert_eq!(m, BK_UI_SELECT_MULTI);
        assert_eq!(bk_ui_set_selection_mode(c, v, 5), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_view_cursor(c, v, 1003), BK_OK);
        ui.set_view_cursor(rv, 1003).unwrap();
        assert_eq!(bk_ui_scroll_to_row(c, v, 1019), 1);
        ui.scroll_to_row(rv, 1019).unwrap();
        // table columns
        let mut n = 0usize;
        assert_eq!(bk_ui_table_column_count(c, v, &mut n), BK_OK);
        assert_eq!(n, 2);
        assert_eq!(c_read(|b, cap, l| bk_ui_column_title(c, v, 1, b, cap, l)).unwrap(), "Mod");
        let (p, l) = s("Mod 7");
        assert_eq!(bk_ui_set_column_title(c, v, 1, p, l), BK_OK);
        ui.set_column_title(rv, 1, "Mod 7").unwrap();
        assert_eq!(bk_ui_column_title(c, v, 5, null_mut(), 0, &mut n), BK_ERR_INVALID);
        assert!(last_error().contains("no column 5"));
        let w = BkUiSize { kind: BK_UI_SIZE_FIXED, value: 80.0 };
        assert_eq!(bk_ui_set_column_width(c, v, 1, w), BK_OK);
        ui.set_column_width(rv, 1, Size::Fixed(80.0)).unwrap();
        let mut sz = BkUiSize::default();
        assert_eq!(bk_ui_column_size(c, v, 1, &mut sz), BK_OK);
        assert_eq!(sz, w);
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
        let mut cw = 0.0;
        assert_eq!(bk_ui_column_width(c, v, 0, &mut cw), BK_OK);
        assert_eq!(cw, ui.column_width(rv, 0).unwrap());
        let (mut col, mut asc) = (9usize, 9);
        assert_eq!(bk_ui_sort_indicator(c, v, &mut col, &mut asc), 0);
        assert_eq!((col, asc), (0, 0));
        assert_eq!(bk_ui_set_sort_indicator(c, v, &1usize, 0), BK_OK);
        ui.set_sort_indicator(rv, Some((1, false))).unwrap();
        assert_eq!(bk_ui_sort_indicator(c, v, &mut col, &mut asc), 1);
        assert_eq!((col, asc), (1, 0));
        assert_eq!(bk_ui_set_sort_indicator(c, v, null(), 0), BK_OK);
        ui.set_sort_indicator(rv, None).unwrap();

        // events with data: a header click sorts, a check click toggles, Right expands, Left collapses
        let r = ui.rect(rv).unwrap();
        let (hx, hy) = (r.x + 20, r.y + 8);
        for d in [true, false] {
            assert_eq!(bk_ui_pointer_button(c, 1, i32::from(d), hx, hy), i32::from(ui.pointer_button(1, d, hx, hy)));
        }
        let got = c_poll_all(c);
        assert_eq!(got, rust_poll_all(&mut ui));
        assert!(got.iter().any(|e| e.kind == BK_UI_EVENT_SORTED && e.data == 0 && e.ascending == 1), "{got:?}");
        assert_eq!(bk_ui_focus(c, v), BK_OK);
        ui.focus(rv).unwrap();
        assert_eq!(bk_ui_set_view_cursor(c, v, 1006), BK_OK);
        ui.set_view_cursor(rv, 1006).unwrap();
        for code in [BK_K_RIGHT, BK_K_SPACE, BK_K_LEFT] {
            assert_eq!(bk_ui_key(c, code, 1, 0), i32::from(ui.key(code, true, Mods::from_bits(0).unwrap())));
        }
        let got = c_poll_all(c);
        assert_eq!(got, rust_poll_all(&mut ui));
        let kinds: Vec<(u32, u64)> = got.iter().map(|e| (e.kind, e.data)).collect();
        assert!(kinds.contains(&(BK_UI_EVENT_EXPANDED, 1006)), "{kinds:?}");
        assert!(kinds.contains(&(BK_UI_EVENT_COLLAPSED, 1006)), "{kinds:?}");
        // a column edge drag resizes
        assert_eq!(bk_ui_layout(c), BK_OK);
        ui.layout();
        let edge = r.x + ui.column_width(rv, 0).unwrap().round() as i32;
        for (x, d) in [(edge, Some(true)), (edge - 30, None), (edge - 30, Some(false))] {
            match d {
                Some(d) => {
                    assert_eq!(
                        bk_ui_pointer_button(c, 1, i32::from(d), x, hy),
                        i32::from(ui.pointer_button(1, d, x, hy))
                    )
                }
                None => assert_eq!(bk_ui_pointer_moved(c, x, hy), i32::from(ui.pointer_moved(x, hy))),
            }
        }
        assert_eq!(c_poll_all(c), rust_poll_all(&mut ui));
        let mut hit = 0u64;
        let (px, py) = (r.x + 40, r.y + 60);
        let want = ui.view_row_at_point(rv, px, py);
        assert_eq!(bk_ui_view_row_at_point(c, v, px, py, &mut hit), i32::from(want.is_some()));
        assert_eq!(hit, want.unwrap_or(0));

        // replacing the source releases the old one; null clears; removing the view and freeing release too
        let before = RELEASED.load(std::sync::atomic::Ordering::SeqCst);
        let d = Data { n: 3, sorted_desc: true };
        assert_eq!(bk_ui_set_view_source(c, v, &c_source(&d)), BK_OK);
        assert!(RELEASED.load(std::sync::atomic::Ordering::SeqCst) > before);
        assert_eq!(bk_ui_view_row_at(c, v, 0, &mut key), 1);
        assert_eq!(key, 1002);
        let no_row = BkUiRowSource { row: None, ..c_source(&d) };
        assert_eq!(bk_ui_set_view_source(c, v, &no_row), BK_ERR_NULL);
        d_release(no_row.user);
        assert_eq!(bk_ui_set_view_source(c, v, null()), BK_OK);
        assert_eq!(bk_ui_view_row_count(c, v, &mut n), BK_OK);
        assert_eq!(n, 0);
        assert_eq!(bk_ui_set_view_source(c, BK_UI_ROOT, null()), BK_ERR_INVALID);
        assert_eq!(bk_ui_row_set_key(null_mut(), 1), BK_ERR_NULL);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

// ---- the reentrancy guard

static INNER: std::sync::Mutex<Vec<(i32, String)>> = std::sync::Mutex::new(Vec::new());

unsafe extern "C" fn sneaky_count(user: *mut std::ffi::c_void, _: i32, _: u64) -> usize {
    let mut n = 0usize;
    let r = bk_ui_view_row_count(user as *mut BkUi, 2, &mut n);
    INNER.lock().unwrap().push((r, last_error()));
    1
}

unsafe extern "C" fn plain_row(_: *mut std::ffi::c_void, _: i32, _: u64, _: usize, row: *mut BkUiRow) {
    let (p, n) = s("x");
    bk_ui_row_add_cell(row, p, n);
}

unsafe extern "C" fn sneaky_set(user: *mut std::ffi::c_void, _: *const c_char, _: usize) {
    let r = bk_ui_layout(user as *mut BkUi);
    INNER.lock().unwrap().push((r, last_error()));
}

unsafe extern "C" fn sneaky_free(user: *mut std::ffi::c_void) {
    let r = bk_ui_free(user as *mut BkUi);
    INNER.lock().unwrap().push((r, last_error()));
}

#[test]
fn callbacks_cannot_call_back_into_their_ui() {
    let c = new_ui(200, 200);
    unsafe {
        let mut v = 0;
        assert_eq!(bk_ui_add_list(c, BK_UI_ROOT, &mut v), BK_OK);
        assert_eq!(v, 2);
        let src = BkUiRowSource {
            user: c as *mut std::ffi::c_void,
            count: Some(sneaky_count),
            row: Some(plain_row),
            key: None,
            parent: None,
            find: None,
            release: Some(sneaky_free),
        };
        assert_eq!(bk_ui_set_view_source(c, v, &src), BK_OK);
        assert_eq!(bk_ui_layout(c), BK_OK);
        {
            let inner = INNER.lock().unwrap();
            assert!(!inner.is_empty());
            for (r, m) in inner.iter() {
                assert_eq!(*r, BK_ERR_INVALID);
                assert!(m.contains("inside a row callback"), "{m}");
            }
        }
        INNER.lock().unwrap().clear();
        // other Uis are fine from inside a callback; this one still works after it
        let mut n = 0usize;
        assert_eq!(bk_ui_view_row_count(c, v, &mut n), BK_OK);
        assert_eq!(n, 1);
        // the clipboard's callbacks
        let board = BkUiClipboard { user: c as *mut std::ffi::c_void, get: None, set: Some(sneaky_set), release: None };
        assert_eq!(bk_ui_set_clipboard(c, &board), BK_OK);
        let mut t = 0;
        let (p, l) = s("copy me");
        assert_eq!(bk_ui_add_text_input(c, BK_UI_ROOT, p, l, &mut t), BK_OK);
        assert_eq!(bk_ui_focus(c, t), BK_OK);
        assert_eq!(bk_ui_key(c, BK_K_A, 1, BK_MOD_CTRL), 1);
        assert_eq!(bk_ui_key(c, BK_K_C, 1, BK_MOD_CTRL), 1);
        {
            let inner = INNER.lock().unwrap();
            assert_eq!(inner.len(), 1);
            assert_eq!(inner[0].0, BK_ERR_INVALID);
            assert!(inner[0].1.contains("inside a clipboard callback"), "{}", inner[0].1);
        }
        INNER.lock().unwrap().clear();
        // releasing the row source while replacing it can't free the Ui either
        assert_eq!(bk_ui_set_view_source(c, v, null()), BK_OK);
        assert_eq!(INNER.lock().unwrap()[0].0, BK_ERR_INVALID);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

// ---- text editing

unsafe extern "C" fn board_get(user: *mut std::ffi::c_void, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    let b = &*(user as *const std::sync::Mutex<Option<String>>);
    match &*b.lock().unwrap() {
        None => 0,
        Some(t) => {
            *len = t.len();
            if t.len() <= cap {
                std::ptr::copy_nonoverlapping(t.as_ptr(), buf, t.len());
            }
            1
        }
    }
}

unsafe extern "C" fn board_set(user: *mut std::ffi::c_void, text: *const c_char, len: usize) {
    let b = &*(user as *const std::sync::Mutex<Option<String>>);
    let bytes = std::slice::from_raw_parts(text as *const u8, len);
    *b.lock().unwrap() = Some(String::from_utf8(bytes.to_vec()).unwrap());
}

#[derive(Clone, Debug)]
enum Edit {
    Type(String),
    Key(i32, u32),
    Replace(usize, usize, String),
    Select(usize, usize),
    Undo,
    Redo,
    Step,
    Preedit(String),
    Commit(String),
    Cancel,
}

fn edit() -> impl Strategy<Value = Edit> {
    let key = proptest::sample::select(vec![
        BK_K_LEFT,
        BK_K_RIGHT,
        BK_K_UP,
        BK_K_DOWN,
        BK_K_HOME,
        BK_K_END,
        BK_K_BACKSPACE,
        BK_K_DELETE,
        BK_K_RETURN,
        BK_K_A,
        BK_K_C,
        BK_K_X,
        BK_K_V,
        BK_K_Z,
        BK_K_Y,
    ]);
    prop_oneof![
        "[a-c é\n]{0,6}".prop_map(Edit::Type),
        (key, 0u32..4).prop_map(|(k, m)| Edit::Key(k, m)),
        (0usize..40, 0usize..40, "[xy\n]{0,3}").prop_map(|(a, b, t)| Edit::Replace(a, b, t)),
        (0usize..40, 0usize..40).prop_map(|(a, b)| Edit::Select(a, b)),
        Just(Edit::Undo),
        Just(Edit::Redo),
        Just(Edit::Step),
        "[pq]{0,3}".prop_map(Edit::Preedit),
        "[kl]{0,2}".prop_map(Edit::Commit),
        Just(Edit::Cancel),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn c_text_editing_matches_rust(area in any::<bool>(), edits in proptest::collection::vec(edit(), 0..40)) {
        let mut ui = Ui::new(300, 200);
        let c = new_ui(300, 200);
        let board: Box<std::sync::Mutex<Option<String>>> = Box::default(); // freed after the interface
        let cb = BkUiClipboard {
            user: &*board as *const std::sync::Mutex<Option<String>> as *mut std::ffi::c_void,
            get: Some(board_get),
            set: Some(board_set),
            release: None,
        };
        prop_assert_eq!(unsafe { bk_ui_set_clipboard(c, &cb) }, BK_OK);
        let mut t = 0;
        let (p, l) = s("start");
        let rt = if area {
            prop_assert_eq!(unsafe { bk_ui_add_text_area(c, BK_UI_ROOT, p, l, &mut t) }, BK_OK);
            ui.add_text_area(ui.root(), "start").unwrap()
        } else {
            prop_assert_eq!(unsafe { bk_ui_add_text_input(c, BK_UI_ROOT, p, l, &mut t) }, BK_OK);
            ui.add_text_input(ui.root(), "start").unwrap()
        };
        prop_assert_eq!(rt.0, t);
        ui.focus(rt).unwrap();
        prop_assert_eq!(unsafe { bk_ui_focus(c, t) }, BK_OK);
        for e in &edits {
            let code = |r: Result<(), brightkiln::ui::UiError>| if r.is_ok() { BK_OK } else { BK_ERR_INVALID };
            let (want, got) = unsafe {
                match e {
                    Edit::Type(x) => { let (p, l) = s(x); (i32::from(ui.type_text(x)), bk_ui_type_text(c, p, l)) }
                    Edit::Key(k, m) => {
                        let mods = Mods::from_bits(*m).unwrap();
                        (i32::from(ui.key(*k, true, mods)), bk_ui_key(c, *k, 1, *m))
                    }
                    Edit::Replace(a, b, x) => {
                        let (p, l) = s(x);
                        (code(ui.replace_range(rt, *a, *b, x)), bk_ui_replace_range(c, t, *a, *b, p, l))
                    }
                    Edit::Select(a, b) => (code(ui.set_text_selection(rt, *a, *b)), bk_ui_set_text_selection(c, t, *a, *b)),
                    Edit::Undo => (i32::from(ui.undo(rt).unwrap()), bk_ui_undo(c, t)),
                    Edit::Redo => (i32::from(ui.redo(rt).unwrap()), bk_ui_redo(c, t)),
                    Edit::Step => (code(ui.step(0.6)), bk_ui_step(c, 0.6)),
                    Edit::Preedit(x) => {
                        let (p, l) = s(x);
                        let r = BkUiRange { start: 0, end: x.chars().count() };
                        (i32::from(ui.ime_preedit(x, Some((0, r.end)))), bk_ui_ime_preedit(c, p, l, &r))
                    }
                    Edit::Commit(x) => { let (p, l) = s(x); (i32::from(ui.ime_commit(x)), bk_ui_ime_commit(c, p, l)) }
                    Edit::Cancel => (i32::from(ui.ime_cancel()), bk_ui_ime_cancel(c)),
                }
            };
            prop_assert_eq!(got, want, "{:?}", e);
            prop_assert_eq!(c_text(c, t).unwrap(), ui.text(rt).unwrap());
            let (mut a, mut k) = (0usize, 0usize);
            prop_assert_eq!(unsafe { bk_ui_text_selection(c, t, &mut a, &mut k) }, BK_OK);
            prop_assert_eq!((a, k), ui.text_selection(rt).unwrap());
            prop_assert_eq!(unsafe { bk_ui_can_undo(c, t) }, i32::from(ui.can_undo(rt)));
            prop_assert_eq!(unsafe { bk_ui_can_redo(c, t) }, i32::from(ui.can_redo(rt)));
        }
        prop_assert_eq!(c_poll_all(c), rust_poll_all(&mut ui));
        let (mut n, mut lines) = (0usize, 0usize);
        prop_assert_eq!(unsafe { bk_ui_text_len(c, t, &mut n) }, BK_OK);
        prop_assert_eq!(n, ui.text_len(rt).unwrap());
        prop_assert_eq!(unsafe { bk_ui_text_line_count(c, t, &mut lines) }, BK_OK);
        prop_assert_eq!(lines, ui.text_line_count(rt).unwrap());
        let sel = c_read(|b, cap, l| unsafe { bk_ui_selected_text(c, t, b, cap, l) }).unwrap();
        prop_assert_eq!(sel, ui.selected_text(rt).unwrap());
        let want: Vec<(BkUiDrawCmd, String)> = ui.draw_list().iter().flat_map(ccmd).collect();
        prop_assert_eq!(c_draw_list(c), want);
        prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    }
}

#[test]
fn text_area_calls() {
    let mut ui = Ui::new(300, 200);
    let c = new_ui(300, 200);
    unsafe {
        let mut t = 0;
        let (p, l) = s("one two\nthree");
        assert_eq!(bk_ui_add_text_area(c, BK_UI_ROOT, p, l, &mut t), BK_OK);
        let rt = ui.add_text_area(ui.root(), "one two\nthree").unwrap();
        let mut k = 0;
        assert_eq!(bk_ui_kind(c, t, &mut k), BK_OK);
        assert_eq!(k, BK_UI_KIND_TEXT_AREA);
        assert_eq!(bk_ui_wrap(c, t), 0);
        assert_eq!(bk_ui_set_wrap(c, t, 1), BK_OK);
        assert_eq!(bk_ui_wrap(c, t), 1);
        let mut input = 0;
        assert_eq!(bk_ui_add_text_input(c, BK_UI_ROOT, p, 3, &mut input), BK_OK);
        assert_eq!(bk_ui_set_wrap(c, input, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_wrap(c, BK_UI_ROOT), BK_ERR_INVALID);
        let mut lim = 0usize;
        assert_eq!(bk_ui_undo_limit(c, t, &mut lim), BK_OK);
        assert_eq!(lim, 1000);
        assert_eq!(bk_ui_set_undo_limit(c, t, 2), BK_OK);
        assert_eq!(bk_ui_undo_limit(c, t, &mut lim), BK_OK);
        assert_eq!(lim, 2);
        assert_eq!(bk_ui_set_text_selection(c, t, 99, 0), BK_ERR_INVALID);
        assert!(last_error().contains("a text position is at most the text's length in bytes"));
        let (x, xl) = s("X");
        assert_eq!(bk_ui_replace_range(c, t, 5, 2, x, xl), BK_ERR_INVALID);
        assert!(last_error().contains("a text range is start <= end"));
        assert_eq!(bk_ui_replace_range(c, t, 0, 3, x, xl), BK_OK);
        ui.replace_range(rt, 0, 3, "X").unwrap();
        assert_eq!(c_text(c, t).unwrap(), "X two\nthree");
        assert_eq!(bk_ui_can_undo(c, t), 1);
        assert_eq!(bk_ui_can_undo(c, BK_UI_ROOT), BK_ERR_INVALID);
        assert_eq!(bk_ui_undo(c, t), 1);
        assert_eq!(bk_ui_undo(c, t), 0);
        assert_eq!(bk_ui_redo(c, t), 1);
        let max = 4usize;
        assert_eq!(bk_ui_set_max_chars(c, t, &max), BK_OK);
        assert_eq!(c_text(c, t).unwrap(), "X tw");
        assert_eq!(bk_ui_set_max_chars(c, t, null()), BK_OK);
        // IME on the focused area
        assert_eq!(bk_ui_ime_wanted(c), 0);
        assert_eq!(bk_ui_focus(c, t), BK_OK);
        assert_eq!(bk_ui_ime_wanted(c), 1);
        assert_eq!(bk_ui_set_text_selection(c, t, 4, 4), BK_OK);
        let (q, ql) = s("かな");
        assert_eq!(bk_ui_ime_preedit(c, q, ql, null()), 1);
        let mut dst = Surface::new(300, 200);
        assert_eq!(via_handle(&mut dst, |h__| bk_ui_draw(c, h__)), BK_OK);
        let mut r = BkUiRect::default();
        assert_eq!(bk_ui_ime_rect(c, &mut r), 1);
        assert!(r.h > 0);
        assert_eq!(bk_ui_ime_commit(c, q, ql), 1);
        assert_eq!(c_text(c, t).unwrap(), "X twかな");
        assert_eq!(bk_ui_ime_cancel(c), 1);
        assert_eq!(bk_ui_clear_focus(c), BK_OK);
        assert_eq!(bk_ui_ime_rect(c, &mut r), 0);
        assert_eq!(r, BkUiRect::default());
        let mut e = c_poll_all(c);
        e.retain(|e| e.kind == BK_UI_EVENT_CHANGED);
        assert_eq!(e.len(), 1);
        // the default clipboard comes back with null
        assert_eq!(bk_ui_set_clipboard(c, null()), BK_OK);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

#[test]
fn full_theme_through_c() {
    unsafe {
        let mut t = BkUiTheme::default();
        assert_eq!(bk_ui_theme_default(&mut t), BK_OK);
        let d = brightkiln::ui::Theme::default();
        assert_eq!(t.split_width, d.split_width);
        assert_eq!(t.tree_indent, d.tree_indent);
        assert_eq!(t.selection, d.selection.to_u32());
        assert_eq!(c_theme_text(&t).unwrap(), d.to_text());
        t.split_width = 9.0;
        t.row.pressed.background = 0x11223344;
        t.column_header.text_px = 13.0;
        t.selection = 0x0000ff80;
        assert_eq!((t.hover_fade, t.tab_slide, t.float_fade), (0.0, 0.0, 0.0));
        t.hover_fade = 0.25;
        t.float_fade = 0.5;
        let c = new_ui(100, 100);
        assert_eq!(bk_ui_set_theme(c, &t), BK_OK);
        let mut back = BkUiTheme::default();
        assert_eq!(bk_ui_theme(c, &mut back), BK_OK);
        assert_eq!(back, t);
        let text = c_theme_text(&t).unwrap();
        assert!(text.contains("split_width = 9"));
        assert!(text.contains("selection = "));
        assert!(text.contains("hover_fade = 0.25") && text.contains("float_fade = 0.5"));
        let bad = BkUiTheme { tab_slide: -1.0, ..t };
        assert_eq!(bk_ui_set_theme(c, &bad), BK_ERR_INVALID);
        let bad = BkUiTheme { scrollbar_width: f32::NAN, ..t };
        assert_eq!(bk_ui_set_theme(c, &bad), BK_ERR_INVALID);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}

// ---------------------------------------------------------------- inspectors through C against Rust

fn sample_props() -> Vec<Property> {
    let d1 = |p: Property| Property { depth: 1, ..p };
    let unbounded = PropValue::number(70.0, f32::NEG_INFINITY, f32::INFINITY, 0.0);
    vec![
        Property::new(1, "Transform", PropValue::Group),
        d1(Property::new(2, "Position", PropValue::vector(&[1.0, 2.0]))),
        d1(Property::new(3, "Speed", PropValue::number(2.5, 0.0, 10.0, 0.5))),
        Property::new(4, "Visible", PropValue::Bool(true)),
        Property::new(5, "Name", PropValue::Text("hero".into())),
        Property::new(6, "Mode", PropValue::choice(1, &["walk", "run", "fly"])),
        Property::new(7, "Tint", PropValue::Color(Color::from_u32(0x336699ff))),
        Property { read_only: true, ..Property::new(8, "Mass", unbounded) },
        Property::new(9, "Locked", PropValue::Bool(false)),
    ]
}

/// The data behind a C property source; edits of key 9 are refused.
struct CObj {
    props: Vec<Property>,
    sets: Vec<(u64, BkUiPropValue, String)>,
    released: u32,
    /// When not null, `count` tries to call back into this Ui and records the code and error.
    ui: *mut BkUi,
    inner: Vec<(i32, String)>,
}

fn c_obj() -> CObj {
    CObj { props: sample_props(), sets: Vec::new(), released: 0, ui: null_mut(), inner: Vec::new() }
}

fn prop_source(o: &mut CObj) -> BkUiPropertySource {
    BkUiPropertySource {
        user: o as *mut CObj as *mut c_void,
        count: Some(obj_count),
        property: Some(obj_property),
        set: Some(obj_set),
        release: Some(obj_release),
    }
}

fn fill(p: *mut BkUiProperty, prop: &Property) {
    unsafe {
        let (n, l) = s(&prop.name);
        assert_eq!(bk_ui_property_set_key(p, prop.key), BK_OK);
        assert_eq!(bk_ui_property_set_name(p, n, l), BK_OK);
        assert_eq!(bk_ui_property_set_depth(p, u32::from(prop.depth)), BK_OK);
        assert_eq!(bk_ui_property_set_read_only(p, i32::from(prop.read_only)), BK_OK);
        let r = match &prop.value {
            PropValue::Group => bk_ui_property_group(p),
            PropValue::Bool(b) => bk_ui_property_bool(p, i32::from(*b)),
            PropValue::Number { value, min, max, step } => bk_ui_property_number(p, *value, *min, *max, *step),
            PropValue::Text(t) => {
                let (t, l) = s(t);
                bk_ui_property_text(p, t, l)
            }
            PropValue::Choice { index, options } => {
                assert_eq!(bk_ui_property_choice(p, *index), BK_OK);
                for o in options {
                    let (t, l) = s(o);
                    assert_eq!(bk_ui_property_add_option(p, t, l), BK_OK);
                }
                BK_OK
            }
            PropValue::Color(c) => bk_ui_property_color(p, c.to_u32()),
            PropValue::Vector { values, len, min, max, step } => {
                bk_ui_property_vector(p, values.as_ptr(), usize::from(*len), *min, *max, *step)
            }
            _ => unreachable!(),
        };
        assert_eq!(r, BK_OK);
    }
}

fn text_of(v: &BkUiPropValue) -> String {
    if v.text.is_null() {
        return String::new();
    }
    String::from_utf8(unsafe { std::slice::from_raw_parts(v.text as *const u8, v.text_len) }.to_vec()).unwrap()
}

/// A C value back as a Rust one (a choice keeps `old`'s options).
fn from_c(v: &BkUiPropValue, old: &PropValue) -> PropValue {
    match (v.kind, old) {
        (BK_UI_PROP_BOOL, _) => PropValue::Bool(v.index != 0),
        (BK_UI_PROP_NUMBER, _) => PropValue::number(v.number, v.min, v.max, v.step),
        (BK_UI_PROP_TEXT, _) => PropValue::Text(text_of(v)),
        (BK_UI_PROP_CHOICE, PropValue::Choice { options, .. }) => {
            PropValue::Choice { index: v.index, options: options.clone() }
        }
        (BK_UI_PROP_COLOR, _) => PropValue::Color(Color::from_u32(v.color)),
        (BK_UI_PROP_VECTOR, _) => {
            PropValue::Vector { values: v.values, len: v.len as u8, min: v.min, max: v.max, step: v.step }
        }
        _ => panic!("unexpected value {v:?}"),
    }
}

unsafe extern "C" fn obj_count(user: *mut c_void) -> usize {
    let o = &mut *(user as *mut CObj);
    if !o.ui.is_null() {
        let r = bk_ui_inspector_refresh(o.ui, 2);
        o.inner.push((r, last_error()));
    }
    o.props.len()
}

unsafe extern "C" fn obj_property(user: *mut c_void, index: usize, p: *mut BkUiProperty) {
    let o = &*(user as *const CObj);
    fill(p, &o.props[index]);
}

unsafe extern "C" fn obj_set(user: *mut c_void, key: u64, v: *const BkUiPropValue) -> i32 {
    let o = &mut *(user as *mut CObj);
    let v = &*v;
    o.sets.push((key, *v, text_of(v)));
    if key == 9 {
        return 0;
    }
    let p = o.props.iter_mut().find(|p| p.key == key).unwrap();
    p.value = from_c(v, &p.value);
    1
}

unsafe extern "C" fn obj_release(user: *mut c_void) {
    (*(user as *mut CObj)).released += 1;
}

/// The same data as a Rust source.
struct RObj(Vec<Property>);

impl PropertySource for RObj {
    fn count(&self) -> usize {
        self.0.len()
    }
    fn property(&self, index: usize, out: &mut Property) {
        *out = self.0[index].clone();
    }
    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        if key == 9 {
            return false;
        }
        self.0.iter_mut().find(|p| p.key == key).unwrap().value = value.clone();
        true
    }
}

/// An inspector filling a 320 x 420 Ui, in Rust and through C (over `o`).
fn two_inspectors(o: &mut CObj) -> (Ui, *mut BkUi, WidgetId) {
    let mut ui = Ui::new(320, 420);
    let w = ui.add_inspector(ui.root()).unwrap();
    ui.set_size(w, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_inspector_source(w, Some(Box::new(RObj(sample_props())))).unwrap();
    let c = new_ui(320, 420);
    let mut id = 0;
    unsafe {
        assert_eq!(bk_ui_add_inspector(c, BK_UI_ROOT, &mut id), BK_OK);
        assert_eq!(bk_ui_set_size(c, id, csize(Size::Fill(1.0)), csize(Size::Fill(1.0))), BK_OK);
        assert_eq!(bk_ui_set_inspector_source(c, id, &prop_source(o)), BK_OK);
    }
    assert_eq!(id, w.0);
    (ui, c, w)
}

/// The same draw list and events (the C ones returned).
fn same_insp(ui: &mut Ui, c: *mut BkUi) -> Vec<BkUiEvent> {
    let want: Vec<_> = ui.draw_list().iter().flat_map(ccmd).collect();
    assert_eq!(c_draw_list(c), want);
    let ev = c_poll_all(c);
    assert_eq!(ev, rust_poll_all(ui));
    ev
}

/// Clicks property `key`'s editor in both.
fn click_both(ui: &mut Ui, c: *mut BkUi, w: WidgetId, key: u64) {
    let e = ui.inspector_widget(w, key).unwrap();
    let mut ce = 0;
    let mut r = BkUiRect::default();
    unsafe {
        assert_eq!(bk_ui_inspector_widget(c, w.0, key, &mut ce), 1);
        assert_eq!(ce, e.0);
        assert_eq!(bk_ui_rect(c, ce, &mut r), 1);
        for down in [true, false] {
            let want = i32::from(ui.pointer_button(1, down, r.x + 3, r.y + 3));
            assert_eq!(bk_ui_pointer_button(c, 1, i32::from(down), r.x + 3, r.y + 3), want);
        }
    }
}

#[test]
fn inspector_through_c_matches_rust() {
    let mut o = c_obj();
    let (mut ui, c, w) = two_inspectors(&mut o);
    same_insp(&mut ui, c);
    click_both(&mut ui, c, w, 4); // Visible: off
    click_both(&mut ui, c, w, 6); // Mode: fly
    click_both(&mut ui, c, w, 9); // Locked: refused
    click_both(&mut ui, c, w, 5); // Name: focus, then type and Enter
    unsafe {
        let (t, l) = s("!");
        assert_eq!(bk_ui_type_text(c, t, l), i32::from(ui.type_text("!")));
        let want = i32::from(ui.key(BK_K_RETURN, true, Mods::NONE));
        assert_eq!(bk_ui_key(c, BK_K_RETURN, 1, 0), want);
    }
    let ev = same_insp(&mut ui, c);
    let edited: Vec<u64> = ev.iter().filter(|e| e.kind == BK_UI_EVENT_EDITED).map(|e| e.data).collect();
    assert_eq!(edited, [4, 6, 5]);
    let sets: Vec<(u64, u32, usize)> = o.sets.iter().map(|s| (s.0, s.1.kind, s.1.index)).collect();
    assert_eq!(
        sets,
        [(4, BK_UI_PROP_BOOL, 0), (6, BK_UI_PROP_CHOICE, 2), (9, BK_UI_PROP_BOOL, 1), (5, BK_UI_PROP_TEXT, 0)]
    );
    assert!(o.sets[3].2.contains("hero") && o.sets[3].2.contains('!'));
    assert_eq!(o.props[4].value, PropValue::Text(o.sets[3].2.clone()));
    unsafe {
        // Folding, name width, refresh.
        let (mut open, mut x, mut width) = (9, 9, 0.0);
        assert_eq!(bk_ui_inspector_expanded(c, w.0, 1, &mut open), 1);
        assert_eq!(open, 1);
        assert_eq!(bk_ui_set_inspector_expanded(c, w.0, 1, 0), BK_OK);
        ui.set_inspector_expanded(w, 1, false).unwrap();
        assert_eq!(bk_ui_inspector_expanded(c, w.0, 1, &mut open), 1);
        assert_eq!(open, 0);
        assert_eq!(bk_ui_inspector_expanded(c, w.0, 4, &mut open), 0);
        assert_eq!(bk_ui_inspector_widget(c, w.0, 3, &mut x), 0);
        assert_eq!(x, 0);
        assert_eq!(bk_ui_set_inspector_expanded(c, w.0, 4, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_set_inspector_name_width(c, w.0, 90.0), BK_OK);
        ui.set_inspector_name_width(w, 90.0).unwrap();
        assert_eq!(bk_ui_inspector_name_width(c, w.0, &mut width), BK_OK);
        assert_eq!(width, 90.0);
        assert_eq!(bk_ui_set_inspector_name_width(c, w.0, f32::NAN), BK_ERR_INVALID);
        assert_eq!(bk_ui_inspector_refresh(c, w.0), BK_OK);
        ui.inspector_refresh(w).unwrap();
        same_insp(&mut ui, c);
        // Wrong kinds and ids, null pointers.
        let mut id = 0;
        assert_eq!(bk_ui_inspector_refresh(c, BK_UI_ROOT), BK_ERR_INVALID);
        assert_eq!(bk_ui_inspector_name_width(c, BK_UI_ROOT, &mut width), BK_ERR_INVALID);
        assert_eq!(bk_ui_inspector_widget(c, 999, 1, &mut x), BK_ERR_INVALID);
        assert_eq!(bk_ui_inspector_widget(c, w.0, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_add_inspector(c, 999, &mut id), BK_ERR_INVALID);
        assert_eq!(bk_ui_add_inspector(c, BK_UI_ROOT, null_mut()), BK_ERR_NULL);
        let bad = BkUiPropertySource { count: None, ..prop_source(&mut o) };
        assert_eq!(bk_ui_set_inspector_source(c, w.0, &bad), BK_ERR_NULL);
        assert_eq!(bk_ui_set_inspector_source(c, BK_UI_ROOT, &prop_source(&mut o)), BK_ERR_INVALID);
        assert_eq!(o.released, 0);
        // Replacing and clearing release the old source once; freeing releases the last.
        let mut o2 = c_obj();
        assert_eq!(bk_ui_set_inspector_source(c, w.0, &prop_source(&mut o2)), BK_OK);
        assert_eq!(o.released, 1);
        assert_eq!(bk_ui_set_inspector_source(c, w.0, null()), BK_OK);
        assert_eq!(o2.released, 1);
        assert_eq!(bk_ui_set_inspector_source(c, w.0, &prop_source(&mut o)), BK_OK);
        assert_eq!(bk_ui_free(c), BK_OK);
        assert_eq!((o.released, o2.released), (2, 1));
    }
}

#[test]
fn property_setters_check_their_arguments() {
    let mut p = Property::default();
    let pp = &mut p as *mut Property as *mut BkUiProperty;
    let v = [1.0f32, 2.0, 3.0, 4.0, 5.0];
    unsafe {
        assert_eq!(bk_ui_property_group(null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_property_set_key(null_mut(), 1), BK_ERR_NULL);
        assert_eq!(bk_ui_property_set_depth(pp, 256), BK_ERR_INVALID);
        assert_eq!(bk_ui_property_set_depth(pp, 255), BK_OK);
        let (t, l) = s("x");
        assert_eq!(bk_ui_property_add_option(pp, t, l), BK_ERR_INVALID);
        assert!(last_error().contains("bk_ui_property_choice"));
        assert_eq!(bk_ui_property_text(pp, b"\xff".as_ptr() as *const c_char, 1), BK_ERR_INVALID);
        assert_eq!(bk_ui_property_text(pp, null(), 1), BK_ERR_NULL);
        assert_eq!(bk_ui_property_vector(pp, v.as_ptr(), 5, 0.0, 1.0, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_property_vector(pp, v.as_ptr(), 1, 0.0, 1.0, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_ui_property_vector(pp, null(), 3, 0.0, 1.0, 0.0), BK_ERR_NULL);
        assert_eq!(bk_ui_property_vector(pp, v.as_ptr(), 3, 0.0, 9.0, 0.5), BK_OK);
        assert_eq!(p.value, PropValue::Vector { values: [1.0, 2.0, 3.0, 0.0], len: 3, min: 0.0, max: 9.0, step: 0.5 });
        assert_eq!(p.depth, 255);
    }
}

#[test]
fn property_callbacks_cannot_call_back_into_their_ui() {
    let mut o = c_obj();
    let c = new_ui(200, 200);
    o.ui = c;
    let mut id = 0;
    unsafe {
        assert_eq!(bk_ui_add_inspector(c, BK_UI_ROOT, &mut id), BK_OK);
        assert_eq!(bk_ui_set_inspector_source(c, id, &prop_source(&mut o)), BK_OK);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
    assert!(!o.inner.is_empty());
    for (code, msg) in &o.inner {
        assert_eq!(*code, BK_ERR_INVALID);
        assert!(msg.contains("inside a property callback"), "{msg}");
    }
}

// ---------------------------------------------------------------- animation through C against Rust

fn t_prop(p: u32) -> Option<AnimProp> {
    use AnimProp::*;
    [Offset, Opacity, Tint, Size, Scroll, Value].get(p as usize).copied()
}

fn t_ease(e: u32) -> Option<Ease> {
    use Ease::*;
    [Linear, InQuad, OutQuad, InOutQuad, OutBack, Step].get(e as usize).copied()
}

/// A column with a button, a slider and a scroll box of labels, in Rust and through C; the ids tried (the root, those
/// three and 999, which is not a widget).
fn anim_scene() -> (Ui, *mut BkUi, Vec<u32>) {
    let mut ui = Ui::new(300, 200);
    let col = ui.add_column(ui.root()).unwrap();
    let b = ui.add_button(col, "Go").unwrap();
    let sl = ui.add_slider(col, 0.0, 10.0, 2.0).unwrap();
    let sc = ui.add_scroll(col).unwrap();
    ui.set_size(sc, Size::Fixed(120.0), Size::Fixed(60.0)).unwrap();
    for _ in 0..10 {
        ui.add_label(sc, "a line").unwrap();
    }
    let c = new_ui(300, 200);
    let (mut ccol, mut cb, mut csl, mut csc, mut x) = (0, 0, 0, 0, 0);
    unsafe {
        let (t, l) = s("Go");
        assert_eq!(bk_ui_add_column(c, BK_UI_ROOT, &mut ccol), BK_OK);
        assert_eq!(bk_ui_add_button(c, ccol, t, l, &mut cb), BK_OK);
        assert_eq!(bk_ui_add_slider(c, ccol, 0.0, 10.0, 2.0, &mut csl), BK_OK);
        assert_eq!(bk_ui_add_scroll(c, ccol, &mut csc), BK_OK);
        assert_eq!(bk_ui_set_size(c, csc, csize(Size::Fixed(120.0)), csize(Size::Fixed(60.0))), BK_OK);
        for _ in 0..10 {
            let (t, l) = s("a line");
            assert_eq!(bk_ui_add_label(c, csc, t, l, &mut x), BK_OK);
        }
    }
    assert_eq!((cb, csl, csc), (b.0, sl.0, sc.0));
    (ui, c, vec![1, b.0, sl.0, sc.0, 999])
}

#[derive(Clone, Debug)]
enum AnimOp {
    Animate { w: usize, prop: u32, to: [f32; 4], duration: f32, delay: f32, ease: u32 },
    Cancel(usize, u32),
    Finish(usize),
    Step(f32),
}

fn anim_op() -> impl Strategy<Value = AnimOp> {
    let v = prop_oneof![-0.5f32..1.5, -20.0f32..300.0];
    prop_oneof![
        4 => (0usize..5, 0u32..7, prop::array::uniform4(v), 0.0f32..1.0, 0.0f32..0.3, 0u32..7).prop_map(
            |(w, prop, to, duration, delay, ease)| AnimOp::Animate { w, prop, to, duration, delay, ease }
        ),
        1 => (0usize..5, 0u32..7).prop_map(|(w, p)| AnimOp::Cancel(w, p)),
        1 => (0usize..5).prop_map(AnimOp::Finish),
        4 => (0.0f32..0.4).prop_map(AnimOp::Step),
    ]
}

/// One operation on both, then the same events, values and (after a step) draw list.
fn anim_apply(ui: &mut Ui, c: *mut BkUi, ids: &[u32], op: &AnimOp) -> Result<(), TestCaseError> {
    match *op {
        AnimOp::Animate { w, prop, to, duration, delay, ease } => {
            let id = ids[w];
            let mut got = 0u32;
            let code = unsafe { bk_ui_animate(c, id, prop, to.as_ptr(), duration, delay, ease, &mut got) };
            let want = match (t_prop(prop), t_ease(ease)) {
                (Some(p), Some(e)) => ui.animate(WidgetId(id), Anim::new(p, to, duration).ease(e).delay(delay)).ok(),
                _ => None,
            };
            match want {
                Some(a) => prop_assert_eq!((code, got), (BK_OK, a.0)),
                None => prop_assert_eq!(code, BK_ERR_INVALID),
            }
        }
        AnimOp::Cancel(w, prop) => {
            let code = unsafe { bk_ui_cancel_anim(c, ids[w], prop) };
            let want = t_prop(prop).is_some_and(|p| ui.cancel_anim(WidgetId(ids[w]), p).is_ok());
            prop_assert_eq!(code, if want { BK_OK } else { BK_ERR_INVALID });
        }
        AnimOp::Finish(w) => {
            let want = ui.finish_anims(WidgetId(ids[w])).is_ok();
            prop_assert_eq!(unsafe { bk_ui_finish_anims(c, ids[w]) }, if want { BK_OK } else { BK_ERR_INVALID });
        }
        AnimOp::Step(dt) => {
            prop_assert_eq!(unsafe { bk_ui_step(c, dt) }, if ui.step(dt).is_ok() { BK_OK } else { BK_ERR_INVALID });
            let want: Vec<_> = ui.draw_list().iter().flat_map(ccmd).collect();
            prop_assert_eq!(c_draw_list(c), want);
        }
    }
    prop_assert_eq!(c_poll_all(c), rust_poll_all(ui));
    for &id in ids {
        let animating = unsafe { bk_ui_animating(c, id) };
        prop_assert_eq!(animating, if id == 999 { BK_ERR_INVALID } else { i32::from(ui.animating(WidgetId(id))) });
        for p in 0..6 {
            let mut v = [9.0f32; 4];
            let r = unsafe { bk_ui_anim_value(c, id, p, v.as_mut_ptr()) };
            if id == 999 {
                prop_assert_eq!(r, BK_ERR_INVALID);
                continue;
            }
            let want = ui.anim_value(WidgetId(id), t_prop(p).unwrap());
            prop_assert_eq!((r, v), (i32::from(want.is_some()), want.unwrap_or([0.0; 4])));
        }
    }
    Ok(())
}

fn anim_case(ops: &[AnimOp]) -> Result<(), TestCaseError> {
    let (mut ui, c, ids) = anim_scene();
    for op in ops {
        anim_apply(&mut ui, c, &ids, op)?;
    }
    prop_assert_eq!(unsafe { bk_ui_free(c) }, BK_OK);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]
    #[test]
    fn animation_through_c_matches_rust(ops in prop::collection::vec(anim_op(), 1..40)) {
        anim_case(&ops)?;
    }
}

#[test]
fn animation_calls() {
    let (mut ui, c, ids) = anim_scene();
    let to = [0.0f32, 8.0, 0.0, 0.0];
    let mut v = [0.0f32; 4];
    unsafe {
        assert_eq!(bk_ui_animate(c, ids[1], BK_UI_ANIM_OFFSET, null(), 1.0, 0.0, 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_animate(c, ids[1], 6, to.as_ptr(), 1.0, 0.0, 0, null_mut()), BK_ERR_INVALID);
        assert!(last_error().contains("BK_UI_ANIM_"));
        assert_eq!(bk_ui_animate(c, ids[1], 0, to.as_ptr(), 1.0, 0.0, 9, null_mut()), BK_ERR_INVALID);
        assert!(last_error().contains("BK_UI_EASE_"));
        assert_eq!(bk_ui_animate(c, ids[1], 0, to.as_ptr(), -1.0, 0.0, 0, null_mut()), BK_ERR_INVALID);
        assert!(last_error().contains("duration and delay"));
        assert_eq!(bk_ui_animate(c, ids[1], BK_UI_ANIM_OFFSET, to.as_ptr(), 1.0, 0.0, 0, null_mut()), BK_OK);
        ui.animate(WidgetId(ids[1]), Anim::new(AnimProp::Offset, to, 1.0).ease(Ease::Linear)).unwrap();
        assert_eq!(bk_ui_anim_value(c, ids[1], 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_ui_anim_value(c, ids[1], 7, v.as_mut_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_ui_cancel_anim(c, ids[1], 7), BK_ERR_INVALID);
        assert_eq!(bk_ui_imm_animate(c, 0, to.as_ptr(), 0.2, 0.0, BK_UI_EASE_OUT_QUAD), BK_ERR_INVALID);
        assert!(last_error().contains("no immediate frame"));
        // Immediate style: one animation however many frames ask for it.
        let mut panel = 0;
        assert_eq!(bk_ui_add_column(c, BK_UI_ROOT, &mut panel), BK_OK);
        let rpanel = ui.add_column(ui.root()).unwrap();
        for frame in 0..3 {
            let (t, l) = s("Play");
            assert_eq!(bk_ui_imm_begin(c, panel), BK_OK);
            ui.imm_begin(rpanel).unwrap();
            assert_eq!(bk_ui_imm_animate(c, 0, to.as_ptr(), 0.2, 0.0, BK_UI_EASE_OUT_QUAD), BK_ERR_INVALID);
            assert!(last_error().contains("needs a widget call before it"));
            assert_eq!(bk_ui_imm_button(c, t, l), 0);
            ui.imm_button("Play").unwrap();
            assert_eq!(bk_ui_imm_animate(c, BK_UI_ANIM_OFFSET, to.as_ptr(), 0.2, 0.0, BK_UI_EASE_OUT_QUAD), BK_OK);
            ui.imm_animate(Anim::offset(0.0, 8.0, 0.2)).unwrap();
            assert_eq!(bk_ui_imm_end(c), BK_OK);
            ui.imm_end().unwrap();
            let want: Vec<_> = ui.draw_list().iter().flat_map(ccmd).collect();
            assert_eq!(c_draw_list(c), want, "frame {frame}");
            assert_eq!(bk_ui_step(c, 0.1), BK_OK);
            ui.step(0.1).unwrap();
        }
        let events = c_poll_all(c);
        assert_eq!(events, rust_poll_all(&mut ui));
        let play = c_children(c, panel)[0];
        let done: Vec<_> = events.iter().filter(|e| e.kind == BK_UI_EVENT_ANIM_DONE && e.widget == play).collect();
        assert_eq!(done.len(), 1);
        assert_eq!(bk_ui_anim_value(c, play, BK_UI_ANIM_OFFSET, v.as_mut_ptr()), 1);
        assert_eq!(v, to);
        assert_eq!(bk_ui_free(c), BK_OK);
    }
}
