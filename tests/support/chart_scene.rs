//! The charts of the golden images, shared by `tests/charts.rs` (software) and `tests/gpu_golden.rs` (the GPU).

use brightkiln::num::{chart::*, Array};

/// Small charts of all kinds, with their names.
pub fn charts() -> Vec<(&'static str, Chart)> {
    let mut all = Vec::new();
    let x: Vec<f64> = (0..60).map(|i| f64::from(i) * 0.1).collect();
    let wave = |a: f64| x.iter().map(|x| (x * a - 3.0) * (x - 5.0) * x * 0.1).collect::<Vec<_>>();
    let mut c = Chart::new();
    c.set_title("Lines & dashes").set_label(Axis::X, "time (s)").set_label(Axis::Y, "height (m)");
    c.set_size(360, 240).unwrap();
    c.add(Series::line(&x, &wave(1.0)).label("one")).unwrap();
    c.add(Series::line(&x, &wave(1.5)).label("two").dashed()).unwrap();
    all.push(("chart_lines", c));

    let mut c = Chart::new();
    c.set_scale(Axis::X, Scale::Log).set_scale(Axis::Y, Scale::Log).set_theme(Theme::Dark).set_size(360, 240).unwrap();
    let n = [10.0, 100.0, 1000.0, 10000.0, 1e5];
    let y = [2e-7, 3e-6, 4e-5, 5e-4, 6e-3];
    // the first bars reach to 0 and below, which has no place on the axis
    c.add(Series::line(&n, &y).label("ours").marker(Marker::Circle).y_errors(&y.map(|v| v * 1.2), &y)).unwrap();
    c.add(
        Series::scatter(&n, &y.map(|v| v * 9.0)).label("theirs").marker(Marker::Diamond).x_error(&n.map(|v| v * 0.5)),
    )
    .unwrap();
    all.push(("chart_log", c));

    let mut c = Chart::new();
    c.set_names(Axis::X, &["apples", "pears", "plums"]).set_label(Axis::Y, "tonnes").set_size(360, 240).unwrap();
    c.add(Series::bars(&[0.0, 1.0, 2.0], &[12.0, 30.0, -8.0]).label("2025").y_error(&[2.0, 3.0, 1.0])).unwrap();
    c.add(Series::bars(&[0.0, 1.0, 2.0], &[15.0, 26.0, 5.0]).label("2026")).unwrap();
    all.push(("chart_bars", c.clone()));
    c.set_sideways(true).set_background(Some(brightkiln::Color::new(250, 240, 220, 255)));
    all.push(("chart_sideways", c));

    let mut c = Chart::new();
    c.set_title("Counts").set_size(360, 240).unwrap();
    c.add(Series::histogram(&[0.0, 1.0, 2.0, 3.0, 4.0, 6.0], &[1.0, 4.0, 9.0, 5.0, 2.0])).unwrap();
    c.add(Series::scatter(&[0.5, 2.5, 4.5], &[7.0, 3.0, 8.0]).marker(Marker::Triangle).width(12.0)).unwrap();
    all.push(("chart_histogram", c));

    let mut cells: Vec<f64> = (0..96).map(|i| f64::from(i % 12 - 5) * f64::from(i / 12 - 3)).collect();
    cells[30] = f64::NAN;
    let mut c = Chart::new();
    c.set_middle(Some(0.0)).set_label(Axis::Color, "strength").set_size(360, 240).unwrap();
    c.add(Series::heat_map(&Array::from(cells).reshape(&[8, 12]).unwrap())).unwrap();
    all.push(("chart_heat_map", c));

    let hills = |at: &[usize]| {
        let (x, y) = (at[1] as f64 * 0.1 - 3.0, at[0] as f64 * 0.1 - 2.0);
        40.0 / (1.0 + (x - 1.2) * (x - 1.2) + y * y)
            + 30.0 / (1.0 + (x + 1.3) * (x + 1.3) + 3.0 * (y - 0.4) * (y - 0.4))
    };
    let land = Array::from_fn(&[40, 60], hills).unwrap();
    let mut c = Chart::new();
    c.set_title("Two hills").set_label(Axis::Color, "metres").set_size(360, 240).unwrap();
    c.add(Series::contours(&land, &[]).extent(0.0, 600.0, 0.0, 400.0)).unwrap();
    all.push(("chart_contours", c));

    let mut c = Chart::new();
    c.set_theme(Theme::Dark).set_legend(Some(true)).set_size(360, 240).unwrap();
    c.add(Series::heat_map(&land).extent(0.0, 600.0, 0.0, 400.0)).unwrap();
    c.add(Series::contours(&land, &[15.0, 25.0, 35.0]).extent(0.0, 600.0, 0.0, 400.0).width(1.0).label("every 10 m"))
        .unwrap();
    all.push(("chart_contours_over", c));
    all
}
