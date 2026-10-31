//! UI layout properties and the software golden image. Regenerate the image with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

#[path = "support/ui_scene.rs"]
mod ui_scene;

use brightkiln::ui::{Align, Anchor, Edges, Size, Ui, WidgetId, WidgetKind};
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::path::PathBuf;

#[test]
fn golden_ui() {
    let mut ui = ui_scene::scene();
    let mut s = Surface::new(ui_scene::W, ui_scene::H);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui: {other:?}; actual saved to target/golden-failures");
        }
    }
}

/// A random widget tree. Containers (and grid tracks) are `Fit` or `Fill`, so every container is at least as big as its content and
/// the layout never has to overflow.
#[derive(Clone, Debug)]
enum Spec {
    Leaf {
        button: bool,
        text: String,
        w: Size,
        h: Size,
        max: Option<f32>,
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

fn align() -> impl Strategy<Value = Align> {
    prop_oneof![Just(Align::Start), Just(Align::Center), Just(Align::End), Just(Align::Stretch)]
}

fn anchor() -> impl Strategy<Value = Anchor> {
    proptest::sample::select(vec![
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ])
}

fn spec() -> impl Strategy<Value = Spec> {
    let leaf = (
        any::<bool>(),
        "[a-zA-Z ]{0,5}",
        leaf_size(),
        leaf_size(),
        proptest::option::of(0.0f32..20.0),
        0.0f32..4.0,
        proptest::bool::weighted(0.9),
    )
        .prop_map(|(button, text, w, h, max, margin, visible)| Spec::Leaf {
            button,
            text,
            w,
            h,
            max,
            margin,
            visible,
        });
    leaf.prop_recursive(3, 40, 4, |inner| {
        (
            0u8..4,
            proptest::collection::vec(box_size(), 1..4), // Fixed tracks can be narrower than their cells
            box_size(),
            box_size(),
            0.0f32..8.0,
            0.0f32..8.0,
            align(),
            anchor(),
            proptest::collection::vec(inner, 0..4),
        )
            .prop_map(|(kind, cols, w, h, gap, pad, align, anchor, kids)| Spec::Box {
                kind,
                cols,
                w,
                h,
                gap,
                pad,
                align,
                anchor,
                kids,
            })
    })
}

fn build(ui: &mut Ui, parent: WidgetId, spec: &Spec) {
    match spec {
        Spec::Leaf { button, text, w, h, max, margin, visible } => {
            let id = if *button { ui.add_button(parent, text) } else { ui.add_label(parent, text) }.unwrap();
            ui.set_size(id, *w, *h).unwrap();
            if let Some(m) = max {
                ui.set_min_max(id, (0.0, 0.0), (*m, f32::INFINITY)).unwrap();
            }
            ui.set_margin(id, Edges::all(*margin)).unwrap();
            ui.set_visible(id, *visible).unwrap();
        }
        Spec::Box { kind, cols, w, h, gap, pad, align, anchor, kids } => {
            let id = match kind {
                0 => ui.add_row(parent),
                1 => ui.add_column(parent),
                2 => ui.add_grid(parent, cols),
                _ => ui.add_anchor_box(parent),
            }
            .unwrap();
            ui.set_size(id, *w, *h).unwrap();
            ui.set_gap(id, *gap).unwrap();
            ui.set_padding(id, Some(Edges::all(*pad))).unwrap();
            ui.set_align(id, *align).unwrap();
            for k in kids {
                build(ui, id, k);
            }
            // Anchors only matter in anchor boxes; set them on every child anyway.
            for &k in ui.children(id).unwrap().to_vec().iter() {
                ui.set_anchor(k, *anchor, (0.0, 0.0)).unwrap();
            }
        }
    }
}

fn make(spec: &Spec, scale: f32) -> Ui {
    let mut ui = Ui::new(12_000, 12_000);
    ui.set_scale(scale).unwrap();
    let root = ui.root();
    build(&mut ui, root, spec);
    ui.layout();
    ui
}

fn inside(c: Rect, p: Rect) -> bool {
    c.x >= p.x && c.y >= p.y && c.x + c.w <= p.x + p.w && c.y + c.h <= p.y + p.h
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn children_stay_inside_and_rows_and_columns_never_overlap(
        spec in spec(),
        scale in proptest::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
    ) {
        let ui = make(&spec, scale);
        for id in all(&ui) {
            let Some(r) = ui.rect(id) else { continue };
            prop_assert!(r.w >= 0 && r.h >= 0);
            if let Some(p) = ui.parent(id) {
                let pr = ui.rect(p).unwrap();
                prop_assert!(inside(r, pr), "{id:?} {r:?} is outside its parent {pr:?}");
            }
            let shown: Vec<Rect> = ui.children(id).unwrap().iter().filter_map(|&c| ui.rect(c)).collect();
            match ui.kind(id) {
                Some(WidgetKind::Row) => {
                    for w in shown.windows(2) {
                        prop_assert!(w[0].x + w[0].w <= w[1].x, "row children overlap: {:?}", w);
                    }
                }
                Some(WidgetKind::Column) => {
                    for w in shown.windows(2) {
                        prop_assert!(w[0].y + w[0].h <= w[1].y, "column children overlap: {:?}", w);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn layout_and_drawing_are_deterministic(spec in spec(), scale in 0.5f32..3.0) {
        let (mut a, mut b) = (make(&spec, scale), make(&spec, scale));
        let ids = all(&a);
        prop_assert_eq!(&ids, &all(&b));
        for &id in &ids {
            prop_assert_eq!(a.rect(id), b.rect(id));
        }
        prop_assert_eq!(a.draw_list().to_vec(), b.draw_list().to_vec());
        // A rerun after an unrelated change gives the same layout again.
        a.set_viewport(12_000, 11_999);
        a.set_viewport(12_000, 12_000);
        a.layout();
        for &id in &ids {
            prop_assert_eq!(a.rect(id), b.rect(id));
        }
    }
}
