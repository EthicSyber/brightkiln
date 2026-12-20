//! Themes as text: round trips, errors and robustness.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::ui::{Edges, StateColors, Theme, ThemeError, Ui, WidgetStyle};
use brightkiln::Color;
use proptest::prelude::*;

fn parse_err(text: &str) -> (usize, String) {
    match Theme::from_text(text) {
        Err(ThemeError::Parse { line, message }) => (line, message),
        other => panic!("expected a parse error, got {other:?}"),
    }
}

#[test]
fn default_round_trips_and_text_is_stable() {
    let t = Theme::default();
    let text = t.to_text();
    assert_eq!(Theme::from_text(&text), Ok(t));
    assert_eq!(Theme::from_text(&text).unwrap().to_text(), text);
    // 26 styles (the menus' three from 0.34, the dialogs' two from 3b2a, the colour picker's from 3b2b, the
    // thumbnail grid's from 3b3) x (12 colours + padding + text_px + border_width) + 16 theme-wide (`dim` from 3b2a,
    // `placeholder` and `thumbnail_gap` from 3b3, `caret_blink` and `caret_width` from 0.35, `selection_inactive`,
    // `link`, `link_hover`, `find_match` and `find_current` from 0.36) + header
    assert_eq!(text.lines().count(), 26 * 15 + 23 + 1);
    assert!(text.starts_with("brightkiln theme 1\npanel.normal.background = 0 0 0 0\n"));
    assert!(text.contains("\nbutton.padding = 12 6\n"));
    assert!(text.ends_with(
        "focus = 255 196 64\nslider_length = 120\ntext_input_length = 160\nsplit_width = 6\nscrollbar_width = 10\n\
         dock_tear = 16\nfloat_border = 4\ndock_target = 32\ntree_indent = 16\nselection = 66 120 220 128\n\
         selection_inactive = 128 128 136 96\nfind_match = 255 196 64 72\n\
         find_current = 255 140 0 168\nlink = 110 168 255\n\
         link_hover = 166 204 255\ndim = 0 0 0 102\nplaceholder = 44 48 68\nthumbnail_gap = 4\nhover_fade = 0\n\
         tab_slide = 0\nfloat_fade = 0\n\
         caret_blink = 0.5\ncaret_width = 1\n"
    ));
    // just the header: the default theme
    assert_eq!(Theme::from_text("  # hi\n\nbrightkiln   theme 1  # ok\n"), Ok(t));
}

#[test]
fn every_value_form_reads() {
    let text = "brightkiln theme 1\n\
        label.disabled.text = 1 2 3 4\n\
        label.padding = 5\n\
        button.padding = 1 2\n\
        slider.padding = 1 2 3 4.5\n\
        text_input.border_width = 0.5\n\
        viewport.normal.border = 9 8 7\n\
        focus = 0 0 0 0\n\
        text_input_length = 1e3\n";
    let t = Theme::from_text(text).unwrap();
    assert_eq!(t.label.disabled.text, Color::new(1, 2, 3, 4));
    assert_eq!(t.label.padding, Edges::all(5.0));
    assert_eq!(t.button.padding, Edges::xy(1.0, 2.0));
    assert_eq!(t.slider.padding, Edges { left: 1.0, top: 2.0, right: 3.0, bottom: 4.5 });
    assert_eq!(t.text_input.border_width, 0.5);
    assert_eq!(t.viewport.normal.border, Color::new(9, 8, 7, 255));
    assert_eq!(t.focus, Color::new(0, 0, 0, 0));
    assert_eq!(t.text_input_length, 1000.0);
    assert_eq!(Theme::from_text(&t.to_text()), Ok(t));
    let mut ui = Ui::new(100, 100);
    ui.set_theme(t).unwrap(); // a loaded theme is always valid
}

#[test]
fn errors_name_the_line() {
    assert_eq!(parse_err(""), (1, "empty text (expected \"brightkiln theme 1\")".into()));
    assert_eq!(parse_err("\n# c\nbrightkiln theme 2\n").0, 3);
    assert!(parse_err("brightkiln theme 2\n").1.contains("version 2"));
    assert!(parse_err("focus = 1 2 3\n").1.contains("expected"));
    let h = "brightkiln theme 1\n";
    let cases: [(&str, &str); 14] = [
        ("button.text_px 16", "name = value"),
        ("button.txt_px = 16", "unknown setting"),
        ("buttons.text_px = 16", "unknown setting"),
        ("button.normal = 1 2 3", "unknown setting"),
        ("button.normal.fill = 1 2 3", "unknown setting"),
        ("button.text_px = 0", "text_px from 1 to 512"),
        ("button.text_px = 16 17", "one number"),
        ("button.text_px = nan", "finite"),
        ("button.border_width = 65", "border_width"),
        ("button.padding = 1 2 3", "1, 2 or 4"),
        ("button.padding = -1", "padding"),
        ("focus = 256 0 0", "0 to 255"),
        ("focus = 1 2", "R G B"),
        ("slider_length = 2e6", "control lengths"),
    ];
    for (line, want) in cases {
        let (n, m) = parse_err(&format!("{h}# x\n{line}\n"));
        assert_eq!(n, 3, "{line}");
        assert!(m.contains(want), "{line}: {m}");
    }
    let (n, m) = parse_err("brightkiln theme 1\nfocus = 1 2 3\n\nfocus = 1 2 3\n");
    assert_eq!((n, m.as_str()), (4, "focus is set twice (first on line 2)"));
    assert_eq!(
        Theme::from_text("brightkiln theme 1\nslider_length = -0\n").map(|t| t.slider_length.to_bits()),
        Ok((-0.0f32).to_bits())
    );
    let e = Theme::from_text("brightkiln theme 1\nx = 1\n").unwrap_err();
    assert_eq!(e.to_string(), "theme line 2: unknown setting \"x\"");
}

#[test]
fn files() {
    let dir = std::env::temp_dir().join(format!("bk_theme_text_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("t.txt");
    let mut t = Theme::default();
    t.checkbox.hovered.border = Color::new(1, 2, 3, 4);
    t.save(&p).unwrap();
    assert_eq!(Theme::load(&p), Ok(t));
    std::fs::write(&p, "brightkiln theme 1\nfocus = x\n").unwrap();
    assert!(matches!(Theme::load(&p), Err(ThemeError::Parse { line: 2, .. })));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(matches!(Theme::load(&p), Err(ThemeError::Io(_))));
    assert!(matches!(t.save(dir.join("no/such/t.txt")), Err(ThemeError::Io(_))));
}

fn length() -> impl Strategy<Value = f32> {
    prop_oneof![Just(0.0f32), Just(-0.0f32), Just(1e6f32), 0.0f32..=1e6, 0.0f32..=40.0]
}

/// Flat inputs (deeply nested tuple strategies overflow the debug-build stack): 321 colours, 117 lengths, 26 text
/// sizes, 26 border widths and 26 "symmetric padding" flags.
type Flat = (Vec<[u8; 4]>, Vec<f32>, Vec<f32>, Vec<f32>, Vec<bool>);

fn flat() -> impl Strategy<Value = Flat> {
    (
        prop::collection::vec(any::<[u8; 4]>(), 321),
        prop::collection::vec(length(), 117),
        prop::collection::vec(prop_oneof![Just(1.0f32), Just(512.0f32), 1.0f32..=512.0], 26),
        prop::collection::vec(prop_oneof![Just(0.0f32), 0.0f32..=64.0], 26),
        prop::collection::vec(any::<bool>(), 26),
    )
}

fn build(f: &Flat) -> Theme {
    let (cs, ls, px, bw, sym) = f;
    let c = |i: usize| Color::new(cs[i][0], cs[i][1], cs[i][2], cs[i][3]);
    let colors = |k: usize| StateColors { background: c(k), border: c(k + 1), text: c(k + 2) };
    let style = |s: usize| {
        let (k, l) = (s * 12, s * 4);
        let (left, top) = (ls[l], ls[l + 1]);
        let (right, bottom) = if sym[s] { (left, top) } else { (ls[l + 2], ls[l + 3]) };
        WidgetStyle {
            normal: colors(k),
            hovered: colors(k + 3),
            pressed: colors(k + 6),
            disabled: colors(k + 9),
            padding: Edges { left, top, right, bottom },
            text_px: px[s],
            border_width: bw[s],
        }
    };
    Theme {
        panel: style(0),
        label: style(1),
        button: style(2),
        image: style(3),
        checkbox: style(4),
        slider: style(5),
        text_input: style(6),
        viewport: style(7),
        split: style(8),
        tabs: style(9),
        tab: style(10),
        scroll: style(11),
        scrollbar: style(12),
        dock: style(13),
        float: style(14),
        dock_preview: style(15),
        view: style(16),
        row: style(17),
        column_header: style(18),
        menu_bar: style(19),
        menu: style(20),
        menu_item: style(21),
        dialog: style(22),
        dialog_title: style(23),
        color_picker: style(24),
        focus: c(312),
        slider_length: ls[104],
        text_input_length: ls[105],
        split_width: ls[106],
        scrollbar_width: ls[107],
        dock_tear: ls[108],
        float_border: ls[109],
        dock_target: ls[110],
        tree_indent: ls[111],
        selection: c(313),
        selection_inactive: c(316),
        find_match: c(319),
        find_current: c(320),
        link: c(317),
        link_hover: c(318),
        hover_fade: ls[112],
        tab_slide: ls[113],
        float_fade: ls[114],
        dim: c(314),
        thumbnail: style(25),
        placeholder: c(315),
        thumbnail_gap: ls[115],
        caret_blink: ls[116],
        caret_width: bw[0].clamp(0.25, 64.0),
    }
}

const TOKENS: [&str; 24] = [
    "brightkiln theme 1\n",
    "\n",
    "#",
    " = ",
    "=",
    " ",
    "button",
    ".",
    "normal",
    "hovered",
    "background",
    "text",
    "padding",
    "text_px",
    "focus",
    "slider_length",
    "1",
    "255",
    "300",
    "-1",
    "0.5",
    "1e40",
    "nan",
    "\t",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_valid_themes_round_trip(f in flat()) {
        let t = build(&f);
        let mut ui = Ui::new(10, 10);
        prop_assert!(ui.set_theme(t).is_ok());
        let text = t.to_text();
        let back = Theme::from_text(&text).unwrap();
        prop_assert_eq!(back, t);
        prop_assert_eq!(back.to_text(), text);
    }

    #[test]
    fn random_text_never_panics(s in ".{0,200}", toks in prop::collection::vec(0usize..TOKENS.len(), 0..60)) {
        let _ = Theme::from_text(&s);
        let text: String = toks.iter().map(|&i| TOKENS[i]).collect();
        if let Ok(t) = Theme::from_text(&text) {
            let mut ui = Ui::new(10, 10);
            prop_assert!(ui.set_theme(t).is_ok());
            prop_assert_eq!(Theme::from_text(&t.to_text()), Ok(t));
        }
    }
}
