//! Charts (`num::chart`): golden images, extremes, SVG, the widget and the C API.

use brightkiln::num::{chart::*, Array};
use brightkiln::ui::{Size, Ui, UiError};
use brightkiln::{bk_chart_live_handles, data::Document, imageio, Color, Rect, Surface};
use proptest::prelude::*;
use std::sync::Mutex;

#[path = "support/chart_calls.rs"]
mod chart_calls;
#[path = "support/chart_scene.rs"]
mod chart_scene;

/// (the handles are counted, so one test at a time)
static ONE: Mutex<()> = Mutex::new(());

/// Regenerate with: BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test charts golden
#[test]
fn golden_images() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for (name, chart) in chart_scene::charts() {
        let (drawn, path) = (chart.to_surface(1.0).unwrap(), dir.join(format!("tests/golden/{name}.png")));
        if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
            std::fs::write(&path, imageio::encode_png(&drawn).unwrap()).unwrap();
            continue;
        }
        let old = imageio::decode(&std::fs::read(&path).unwrap()).unwrap();
        // (the numbers are the same on every system, but curves and text go through its own sines and roots)
        if !drawn.diff(&old).is_some_and(|(most, _)| most <= 2) {
            let out = dir.join("target/golden-failures");
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(&drawn).unwrap()).unwrap();
            panic!("{name} differs: {:?}; see target/golden-failures", drawn.diff(&old));
        }
    }
}

/// Every text in an SVG picture, and that it is well-formed.
fn texts(svg: &str) -> Vec<String> {
    let page = Document::parse_xml(svg).unwrap_or_else(|e| panic!("{e}: {svg}"));
    drop(page);
    svg.split("<text")
        .skip(1)
        .map(|t| t.split_once('>').unwrap().1.split("</text>").next().unwrap().to_string())
        .collect()
}

#[test]
fn pictures_as_svg() {
    for (name, chart) in chart_scene::charts() {
        let svg = chart.to_svg();
        let t = texts(&svg);
        assert!(t.len() > 5, "{name}: {t:?}");
        assert!(!svg.contains("NaN") && !svg.contains("inf"), "{name}");
        assert_eq!(svg, chart.to_svg());
    }
    let mut c = Chart::new();
    c.set_title("a < b & \"c\" ]]> \u{1}\u{0}").set_label(Axis::X, "é ∑ 漢字 🙂");
    c.add(Series::line(&[0.0, 1.0], &[0.0, 1.0]).label("</text><script>")).unwrap();
    c.set_legend(Some(true));
    let svg = c.to_svg();
    let t = texts(&svg);
    assert!(t.iter().any(|t| t.contains("a &lt; b &amp;")) && t.iter().any(|t| t.contains("漢字 🙂")), "{t:?}");
    assert!(!svg.contains("<script"));
}

/// The place of a number and the number at a place are each other's inverse, on both kinds of axes and on its side.
#[test]
fn places_and_numbers() {
    for (name, chart) in chart_scene::charts() {
        for (w, h) in [(360.0, 240.0), (1900.0, 1000.0)] {
            let l = chart.layout(w, h);
            let [left, top, right, bottom] = l.plot();
            assert!(0.0 <= left && left < right && right <= w && 0.0 <= top && top < bottom && bottom <= h, "{name}");
            for (i, j) in (0..=4).flat_map(|i| (0..=4).map(move |j| (f64::from(i) / 4.0, f64::from(j) / 4.0))) {
                let p = [left + (right - left) * i, top + (bottom - top) * j];
                let [x, y] = l.numbers(p[0], p[1]);
                let q = l.position(x, y).unwrap();
                assert!((p[0] - q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6, "{name} {p:?} {q:?}");
            }
        }
    }
    let mut c = Chart::new();
    c.set_scale(Axis::X, Scale::Log).set_range(Axis::X, Some(1.0), Some(100.0)).unwrap();
    c.set_range(Axis::Y, Some(5.0), Some(-5.0)).unwrap_err();
    let l = c.layout(400.0, 300.0);
    assert_eq!(l.position(0.0, 0.0), None);
    assert_eq!(l.position(10.0, f64::NAN), None);
    let [a, _, b, _] = l.plot();
    assert!((l.position(10.0, 0.5).unwrap()[0] - (a + b) / 2.0).abs() < 1e-9);
}

/// Axes at the ends of what an f64 holds, in every pair of them.
#[test]
fn axes_at_extreme_ranges() {
    let ends = [f64::MIN, -1e300, -1.0, -5e-324, 0.0, 5e-324, 1e-300, 1.0, 1.0 + f64::EPSILON, 1e15, 1e300, f64::MAX];
    for (i, &a) in ends.iter().enumerate() {
        for &b in &ends[i..] {
            for scale in [Scale::Linear, Scale::Log] {
                let mut c = Chart::new();
                c.set_scale(Axis::X, scale).set_scale(Axis::Y, scale).set_size(300, 200).unwrap();
                c.add(Series::line(&[a, b], &[b, a]).marker(Marker::Circle).y_error(&[1.0, f64::MAX])).unwrap();
                let l = c.layout(300.0, 200.0);
                for axis in [Axis::X, Axis::Y] {
                    let [lo, hi] = l.range(axis);
                    assert!(lo < hi && lo.is_finite() && hi.is_finite(), "{a:e} {b:e} {scale:?} {lo:e} {hi:e}");
                }
                let svg = c.to_svg();
                assert!(
                    texts(&svg).len() >= 4 && !svg.contains("NaN") && !svg.contains("inf"),
                    "{a:e} {b:e} {scale:?}"
                );
                assert_eq!(c.to_surface(1.0).unwrap().width(), 300);
            }
        }
    }
}

/// Names on a logarithmic axis: the first, at 0, has no place.
#[test]
fn names_on_a_logarithmic_axis() {
    for n in 1..4 {
        let mut c = Chart::new();
        c.set_scale(Axis::X, Scale::Log).set_names(Axis::X, &["zero", "one", "two"][..n]);
        assert!(!texts(&c.to_svg()).contains(&"zero".into()));
        c.add(Series::bars(&[1.0, 2.0], &[3.0, 4.0])).unwrap();
        assert_eq!(texts(&c.to_svg()).contains(&"one".into()), n > 1);
    }
}

/// A line of a million points draws as one of its highest and lowest points per pixel would.
#[test]
fn many_points() {
    let n = 1_000_000;
    let x: Vec<f64> = (0..n).map(f64::from).collect();
    let y: Vec<f64> = (0..n).map(|i| if i == 654_321 { 9.0 } else { f64::from(i % 7) * 0.1 }).collect();
    let mut c = Chart::new();
    c.add(Series::line(&x, &y)).unwrap();
    let s = c.to_surface(1.0).unwrap();
    let p = c.layout(800.0, 500.0).position(654_321.0, 8.0).unwrap();
    let back = s.get(p[0] as i32 - 9, p[1] as i32).unwrap();
    assert!((-2..=2).any(|d| s.get(p[0] as i32 + d, p[1] as i32).unwrap() != back), "the one high point shows");
    assert!(c.to_svg().len() < 200_000, "{}", c.to_svg().len());
}

#[test]
fn what_cannot_be_shown() {
    let mut c = Chart::new();
    assert!(c.add(Series::line(&[1.0], &[1.0, 2.0])).is_err());
    assert!(c.add(Series::histogram(&[1.0, 2.0], &[1.0, 2.0])).is_err());
    assert!(c.add(Series::line(&[1.0], &[1.0]).y_error(&[1.0, 2.0])).is_err());
    assert!(c.add(Series::heat_map(&Array::from(vec![1.0, 2.0]))).is_err());
    assert!(c.add(Series::contours(&Array::from(vec![1.0, 2.0]), &[])).is_err());
    let m = Array::new(&[2, 2], vec![1.0, 2.0, f64::NAN, 4.0]).unwrap();
    assert!(c.add(Series::contours(&m, &[f64::NAN])).is_err());
    let mut none = Chart::new();
    for m in [m, Array::zeros(&[0, 3]).unwrap(), Array::zeros(&[1, 1]).unwrap(), Array::ones(&[3, 3]).unwrap()] {
        none.add(Series::contours(&m, &[])).unwrap().to_surface(1.0).unwrap();
    }
    assert!(c.set_size(0, 5).is_err() && c.set_size(5, 20_000).is_err());
    assert!(c.is_empty() && c.save("chart.jpg").is_err() && c.to_surface(f64::NAN).is_err());
    assert!(c.to_surface(0.0).is_err() && c.to_surface(1e9).is_err());
    c.to_surface(1.0).unwrap();
}

/// Contours over a heat map may be of other numbers, and leave its colours alone.
#[test]
fn contours_of_something_else_over_a_heat_map() {
    let map = Array::from_fn(&[4, 4], |at| at[1] as f64 / 3.0).unwrap();
    let other = Array::from_fn(&[4, 4], |at| 1e6 + at[0] as f64).unwrap();
    for color in [None, Some(Color::new(1, 2, 3, 255))] {
        let mut alone = Chart::new();
        alone.add(Series::heat_map(&map)).unwrap();
        let mut both = alone.clone();
        let lines = Series::contours(&other, &[1e6 + 1.5]);
        both.add(if let Some(c) = color { lines.color(c) } else { lines }).unwrap();
        assert_eq!(texts(&both.to_svg()), texts(&alone.to_svg()));
    }
    // by themselves with a colour of their own, they need no scale of colours
    let mut c = Chart::new();
    c.add(Series::contours(&other, &[1e6 + 1.5]).color(Color::new(1, 2, 3, 255))).unwrap();
    assert!(c.to_svg().starts_with("<svg") && !texts(&c.to_svg()).iter().any(|t| t.contains("000")));
}

#[test]
fn drawn_into_a_part_of_a_surface() {
    let (_, c) = chart_scene::charts().remove(0);
    let mut s = Surface::new(200, 150);
    let grey = Color::new(9, 9, 9, 255);
    s.fill(grey);
    c.draw(&mut s, Rect { x: 20, y: 30, w: 100, h: 80 }, 1.0);
    for (x, y) in (0..200).flat_map(|x| (0..150).map(move |y| (x, y))) {
        let inside = (20..120).contains(&x) && (30..110).contains(&y);
        assert_eq!(s.get(x, y) == Some(grey), !inside, "{x} {y}");
    }
    let mut far = s.clone();
    c.draw(&mut far, Rect { x: i32::MAX - 5, y: i32::MIN, w: i32::MAX, h: i32::MAX }, 1.0);
    c.draw(&mut far, Rect { x: 0, y: 0, w: -5, h: 0 }, 1.0);
    assert_eq!(far.diff(&s).unwrap().0, 0);
}

#[test]
fn in_a_ui() {
    let (_, mut c) = chart_scene::charts().remove(0);
    for scale in [1.0, 2.0] {
        let mut ui = Ui::new(300 * scale as u32, 200 * scale as u32);
        ui.set_scale(scale).unwrap();
        let root = ui.root();
        let (id, label) = (ui.add_chart(root, &c).unwrap(), ui.add_label(root, "x").unwrap());
        ui.set_size(id, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
        ui.set_visible(label, false).unwrap(); // (it would lie on the chart)
        let mut s = Surface::new(300 * scale as u32, 200 * scale as u32);
        ui.draw(&mut s);
        let r = ui.rect(id).unwrap();
        let mut plain = Surface::new(r.w as u32, r.h as u32);
        c.draw(&mut plain, Rect { x: 0, y: 0, w: r.w, h: r.h }, f64::from(scale));
        for (x, y) in (0..r.w).flat_map(|x| (0..r.h).map(move |y| (x, y))) {
            assert_eq!(s.get(r.x + x, r.y + y), plain.get(x, y), "{x} {y}");
        }
        assert!(ui.chart_at(id, r.x + r.w / 2, r.y + r.h / 2).is_some());
        assert_eq!(ui.chart_at(id, r.x, r.y), None);
        assert_eq!(ui.chart_at(label, 5, 5), None);
        assert_eq!(ui.set_chart(label, &c), Err(UiError::WrongKind));
        // a new chart shows at the next drawing, not before
        c.set_theme(Theme::Dark);
        ui.draw(&mut s);
        assert_eq!(s.get(r.x, r.y), plain.get(0, 0));
        ui.set_chart(id, &c).unwrap();
        ui.draw(&mut s);
        assert_ne!(s.get(r.x, r.y), plain.get(0, 0));
        ui.remove(id).unwrap();
        ui.draw(&mut s);
        c.set_theme(Theme::Light);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, ..ProptestConfig::default() })]

    #[test]
    fn random_calls(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = bk_chart_live_handles();
        chart_calls::run(&bytes);
        prop_assert_eq!(bk_chart_live_handles(), before);
    }
}
