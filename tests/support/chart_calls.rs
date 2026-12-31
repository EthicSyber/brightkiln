//! The C API of charts, driven by bytes: two charts and some wrong handles, and every call with odd numbers, texts and sizes. Nothing may panic, a call that fails must leave its
//! outputs alone, and nothing may be left alive. `tests/charts.rs` and the fuzz target `chart_calls` share it.

use brightkiln::*;
use std::ptr::{null, null_mut};

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn get(&mut self) -> u8 {
        self.0.split_first().map_or(0, |(b, rest)| {
            self.0 = rest;
            *b
        })
    }
    fn number(&mut self) -> f64 {
        const ODD: [f64; 12] = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN,
            5e-324,
            -0.0,
            1e300,
            1e-300,
            1e9,
            -1e-9,
            1.0,
        ];
        match self.get() {
            b @ 0..=11 => ODD[usize::from(b)],
            b @ 12..=99 => f64::from(b) - 53.0,
            b => (f64::from(b) - 178.0) / 37.0 + f64::from(self.get()) / 9999.0,
        }
    }
    fn numbers(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.number()).collect()
    }
    fn text(&mut self) -> &'static str {
        [
            "",
            "speed",
            "a < b & \"c\"",
            "é ∑ 漢字 🙂",
            "\u{1}\n\t\u{202e}",
            "a very long text that has no room in any small chart at all, and then goes on",
        ][usize::from(self.get() % 6)]
    }
    /// Sizes and places in pixels.
    fn pixels(&mut self) -> i32 {
        match self.get() {
            0 => i32::MIN,
            1 => i32::MAX,
            b => i32::from(b) * 2 - 60,
        }
    }
}

/// Runs the program that `data` describes.
pub fn run(data: &[u8]) {
    let mut b = Bytes(data);
    // SAFETY: every pointer is null or to something alive, with its true length; handles may be anything.
    unsafe {
        let (mut one, mut two) = (null_mut(), null_mut());
        assert_eq!((bk_chart_new(&mut one), bk_chart_new(&mut two)), (0, 0));
        assert_eq!(bk_chart_set_size(two, 90, 60), 0);
        let mut s = null_mut();
        assert_eq!(bk_surface_new(80, 60, &mut s), 0);
        let mut ui = null_mut();
        assert_eq!(bk_ui_new(120, 90, &mut ui), 0);
        let mut widget = 0;
        assert_eq!(bk_ui_add_chart(ui, 1, one, &mut widget), 0);
        while !b.0.is_empty() {
            let c = match b.get() {
                0..=7 => null_mut(),
                8..=15 => 40 as *mut BkChart,
                16..=130 => one,
                _ => two,
            };
            let name = b.text();
            let (t, len) = (name.as_ptr().cast(), name.len());
            let code = match b.get() % 28 {
                0..=5 => {
                    let mut d = std::mem::zeroed::<BkChartSeries>();
                    assert_eq!(bk_chart_series_defaults(&mut d), 0);
                    d.kind = u32::from(b.get() % 6);
                    let n = usize::from(b.get() % 9);
                    (d.rows, d.cols) = (n / 3, 3);
                    let (x, y) = (b.numbers(n + 1), b.numbers(n));
                    let (e, f) = (b.numbers(n), b.numbers(n));
                    d.n = if d.kind == BK_CHART_HEAT_MAP { 0 } else { n };
                    (d.x, d.y) = (x.as_ptr(), y.as_ptr());
                    (d.label, d.label_len) = (t, len);
                    d.width = if b.get() < 60 { b.number() } else { 0.0 };
                    d.marker = u32::from(b.get() % 6);
                    d.dashed = u32::from(b.get() % 2);
                    match b.get() % 7 {
                        1 => (d.y_error, d.y_error_below) = (e.as_ptr(), f.as_ptr()),
                        2 => (d.y_error, d.x_error) = (e.as_ptr(), f.as_ptr()),
                        3 => (d.x_error, d.x_error_below) = (e.as_ptr(), f.as_ptr()),
                        4 => d.y = null(),
                        5 => (d.has_extent, d.extent) = (1, [b.number(), b.number(), b.number(), b.number()]),
                        _ => {}
                    }
                    d.color = if b.get() < 60 { 0x11223344 } else { 0 };
                    if b.get() == 1 {
                        d.struct_size = 3;
                    }
                    bk_chart_add(c, &d)
                }
                6 => bk_chart_clear(c),
                7 => bk_chart_set_title(c, t, len),
                8 => bk_chart_set_label(c, u32::from(b.get() % 4), t, len),
                9 | 10 => bk_chart_set_scale(c, u32::from(b.get() % 4), u32::from(b.get() % 3)),
                11 | 12 => bk_chart_set_range(c, u32::from(b.get() % 4), b.number(), b.number()),
                13 => {
                    let names: Vec<_> = (0..b.get() % 6)
                        .map(|_| {
                            [c"one".as_ptr(), c"".as_ptr(), c"thirty three".as_ptr(), null()][usize::from(b.get() % 4)]
                        })
                        .collect();
                    bk_chart_set_names(c, u32::from(b.get() % 4), names.as_ptr(), names.len())
                }
                14 => bk_chart_set_middle(c, b.number()),
                15 => bk_chart_set_theme(c, u32::from(b.get() % 3)),
                16 => bk_chart_set_background(c, if b.get() < 99 { null() } else { &0xff00ff40 }),
                17 => bk_chart_set_legend(c, u32::from(b.get() % 4)),
                18 => bk_chart_set_grid(c, i32::from(b.get() % 2)),
                19 => bk_chart_set_sideways(c, i32::from(b.get() % 2)),
                20 => bk_chart_set_size(c, u32::from(b.get()), u32::from(b.get())),
                21 => {
                    let mut l = std::mem::zeroed::<BkChartLayout>();
                    l.plot = [-7.0; 4];
                    let (w, h) = (b.number() * 100.0, b.number() * 100.0);
                    let code = bk_chart_layout(c, w, h, &mut l);
                    assert_eq!(code == 0, l.plot != [-7.0; 4]);
                    let (mut x, mut y) = (-7.5, -7.5);
                    if bk_chart_position(c, w, h, b.number(), b.number(), &mut x, &mut y) != 0 {
                        assert_eq!((x, y), (-7.5, -7.5));
                    } else {
                        assert!(!x.is_nan() && !y.is_nan());
                    }
                    bk_chart_numbers(c, w, h, b.number(), b.number(), &mut x, &mut y)
                }
                22 => bk_chart_draw(c, s, b.pixels(), b.pixels(), b.pixels(), b.pixels(), b.number()),
                23 => {
                    let mut p = null_mut();
                    let scale = if b.get() < 40 { b.number().min(3.0) } else { 0.5 };
                    let code = bk_chart_to_surface(c, scale, &mut p);
                    assert_eq!(code == 0, !p.is_null());
                    if code == 0 {
                        bk_surface_free(p);
                    }
                    code
                }
                24 => {
                    let (mut p, mut n) = (null_mut(), 0);
                    let code = if b.get() < 128 {
                        bk_chart_to_svg(c, &mut p, &mut n)
                    } else {
                        bk_chart_to_png(c, 0.3, &mut p, &mut n)
                    };
                    assert_eq!(code == 0, n > 0);
                    bk_buffer_free(p, n);
                    code
                }
                25 => {
                    let (mut x, mut y) = (-7.5, -7.5);
                    let code = bk_ui_set_chart(ui, widget, c);
                    assert_eq!(bk_ui_draw(ui, s), 0);
                    let inside = bk_ui_chart_at(ui, widget, b.pixels(), b.pixels(), &mut x, &mut y);
                    assert_eq!(inside == 1, (x, y) != (-7.5, -7.5));
                    code
                }
                26 => {
                    let mut p = null_mut();
                    let code = bk_chart_clone(c, &mut p);
                    if code == 0 {
                        assert_eq!(bk_chart_free(p), 0);
                    }
                    code
                }
                _ => {
                    let at: Vec<f32> = (0..b.get() % 12).map(|_| b.number() as f32).collect();
                    let color = 0x336699cc;
                    let ok = |code: i32| assert!(code <= 0);
                    ok(bk_draw_smooth_polygon(s, at.as_ptr(), at.len() / 2, color));
                    ok(bk_draw_smooth_line(
                        s,
                        at.as_ptr(),
                        at.len() / 2,
                        i32::from(b.get() % 2),
                        b.number() as f32,
                        color,
                    ));
                    ok(bk_draw_smooth_ellipse(
                        s,
                        b.number() as f32,
                        b.number() as f32,
                        b.number() as f32,
                        b.number() as f32,
                        color,
                    ));
                    0
                }
            };
            assert!(code <= 0);
            if !(c == one || c == two) && code == 0 {
                // only the last kind of step takes no chart
                assert!(bk_chart_clear(c) < 0);
            }
        }
        bk_surface_free(s);
        assert_eq!(bk_ui_free(ui), 0);
        assert_eq!((bk_chart_free(one), bk_chart_free(two)), (0, 0));
        assert!(bk_chart_free(one) < 0);
    }
}
