//! The C API of `num::chart` (`bk_chart_*`, `bk_ui_*chart*`), and of smooth shapes (`bk_draw_smooth_*`, `bk_gpu_smooth_*`). (0.39)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, invalid, lock, out};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_handle::{give_bytes, run};
use crate::ffi_imaging::{free_keep, path_arg};
use crate::ffi_num::nrun;
use crate::ffi_text::{set_of, BkFontSet};
use crate::ffi_tiles::text;
use crate::ffi_ui::{err, live, new_id, ok, with, BkUi};
use crate::imaging::path::{Cap, Join, LineStyle, Path};
use crate::num::chart::{Axis, Chart, Marker, Scale, Series, Theme};
use crate::num::{Array, NumError};
use crate::surface::{Color, Rect, Surface};
use crate::ui::WidgetId;
use crate::{BK_ERR_NULL, BK_OK};
use std::ffi::c_char;
use std::sync::{Arc, Mutex};

/// `BkChartSeries.kind`: a line through points.
pub const BK_CHART_LINE: u32 = 0;
/// A marker at each point.
pub const BK_CHART_SCATTER: u32 = 1;
/// A bar at each x.
pub const BK_CHART_BARS: u32 = 2;
/// Bars from edge to edge: `x` holds `n + 1` edges for `n` heights in `y`.
pub const BK_CHART_HISTOGRAM: u32 = 3;
/// A matrix as colours: `y` holds `rows * cols` numbers, row by row.
pub const BK_CHART_HEAT_MAP: u32 = 4;
/// The lines of one height of a matrix, `y` as in a heat map; `x` holds `n` levels, or none for about eight round ones. (0.40)
pub const BK_CHART_CONTOURS: u32 = 5;

/// The axis along the bottom.
pub const BK_CHART_AXIS_X: u32 = 0;
/// The axis at the side.
pub const BK_CHART_AXIS_Y: u32 = 1;
/// The colours of a heat map.
pub const BK_CHART_AXIS_COLOR: u32 = 2;

/// `bk_chart_set_scale`: numbers as far from each other lie as far apart.
pub const BK_CHART_SCALE_LINEAR: u32 = 0;
/// Each power of ten takes as much room as the next; 0 and less have no place.
pub const BK_CHART_SCALE_LOG: u32 = 1;

/// `BkChartSeries.marker`: none on a line; in a scatter plot, the next shape.
pub const BK_CHART_MARKER_DEFAULT: u32 = 0;
/// A disc.
pub const BK_CHART_MARKER_CIRCLE: u32 = 1;
/// A square.
pub const BK_CHART_MARKER_SQUARE: u32 = 2;
/// A triangle that points up.
pub const BK_CHART_MARKER_TRIANGLE: u32 = 3;
/// A square on its corner.
pub const BK_CHART_MARKER_DIAMOND: u32 = 4;

/// `bk_chart_set_theme`: dark text on white.
pub const BK_CHART_THEME_LIGHT: u32 = 0;
/// Light text on nearly black.
pub const BK_CHART_THEME_DARK: u32 = 1;

/// `bk_chart_set_legend`: the names of the series show if there are two or more.
pub const BK_CHART_LEGEND_AUTO: u32 = 0;
/// They never show.
pub const BK_CHART_LEGEND_OFF: u32 = 1;
/// They show also for one series.
pub const BK_CHART_LEGEND_ON: u32 = 2;

/// A chart. Free with `bk_chart_free`.
#[allow(dead_code)]
pub struct BkChart {
    _private: [u8; 0],
}

/// Numbers to show in a chart, and how. Fill it with `bk_chart_series_defaults` first, then set what you need; `bk_chart_add` copies the numbers.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkChartSeries {
    /// `sizeof(BkChartSeries)` as the caller's header has it (`bk_chart_series_defaults` sets it).
    pub struct_size: usize,
    /// A `BK_CHART_LINE`, `_SCATTER`, `_BARS`, `_HISTOGRAM`, `_HEAT_MAP` or `_CONTOURS`.
    pub kind: u32,
    /// The colour as `0xRRGGBBAA`; 0 for the next of eight.
    pub color: u32,
    /// The numbers for x, or the levels of contours (null in a heat map).
    pub x: *const f64,
    /// The numbers for y, the heights, or the cells.
    pub y: *const f64,
    /// How many numbers `y` has, or how many levels there are (not used in a heat map).
    pub n: usize,
    /// The rows of a heat map or of contours.
    pub rows: usize,
    /// Its columns.
    pub cols: usize,
    /// The name in the legend (`label_len` bytes of UTF-8).
    pub label: *const c_char,
    /// See `label`.
    pub label_len: usize,
    /// The width of a line, the size of markers or the width of bars, in pixels; 0 for the usual one.
    pub width: f64,
    /// A `BK_CHART_MARKER_*`.
    pub marker: u32,
    /// Not 0 to draw a line in dashes.
    pub dashed: u32,
    /// How far error bars reach above each point (`n` numbers), or null for none.
    pub y_error: *const f64,
    /// How far they reach below it, if that differs; else null.
    pub y_error_below: *const f64,
    /// Error bars along x, to larger numbers.
    pub x_error: *const f64,
    /// And to smaller ones, if that differs.
    pub x_error_below: *const f64,
    /// Not 0 if `extent` says where a heat map or contours lie; else its cells lie around the numbers of their columns and rows, the first row at the top.
    pub has_extent: u32,
    /// Where the first column begins and the last ends along x, then the same for the rows along y.
    pub extent: [f64; 4],
}

/// Where the numbers of a chart lie (`bk_chart_layout`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkChartLayout {
    /// The left, top, right and bottom edge of the box that the data is drawn in, in pixels from the chart's top left corner.
    pub plot: [f64; 4],
    /// The ends of the x axis.
    pub x_range: [f64; 2],
    /// The ends of the y axis.
    pub y_range: [f64; 2],
}

static CHARTS: Mutex<Option<Table<Chart>>> = Mutex::new(None);

/// A copy of a handle's chart: it shares the numbers, and leaves nothing locked while it is drawn.
fn chart_of(c: *const BkChart) -> Result<Chart, i32> {
    let h = find(&CHARTS, c as usize, "chart")?;
    let c = lock(&h).clone();
    Ok(c)
}

fn change(c: *mut BkChart, f: impl FnOnce(&mut Chart) -> Result<(), i32>) -> i32 {
    nrun(|| {
        let h = find(&CHARTS, c as usize, "chart")?;
        let mut c = lock(&h);
        f(&mut c)?;
        Ok(BK_OK)
    })
}

fn axis_of(n: u32) -> Result<Axis, i32> {
    Axis::try_from(n).map_err(NumError::fail)
}

/// Makes an empty chart, 800 by 500 pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_new(out_chart: *mut *mut BkChart) -> i32 {
    nrun(|| {
        let o = out(out_chart, "the new chart")?;
        *o = add(&CHARTS, Chart::new()) as *mut BkChart;
        Ok(BK_OK)
    })
}

/// A copy of a chart; the numbers are shared.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_clone(chart: *const BkChart, out_chart: *mut *mut BkChart) -> i32 {
    nrun(|| {
        let o = out(out_chart, "the new chart")?;
        *o = add(&CHARTS, chart_of(chart)?) as *mut BkChart;
        Ok(BK_OK)
    })
}

/// Frees a chart. Null is `BK_OK`; a handle that is not live is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_free(chart: *mut BkChart) -> i32 {
    free_keep(&CHARTS, chart as usize, "chart")
}

/// How many charts are live.
#[no_mangle]
pub extern "C" fn bk_chart_live_handles() -> usize {
    table(&CHARTS, |t| t.len())
}

/// Fills `series` with the defaults: a line without numbers, `struct_size` set.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_series_defaults(series: *mut BkChartSeries) -> i32 {
    nrun(|| {
        let none = std::ptr::null();
        let s = BkChartSeries {
            struct_size: std::mem::size_of::<BkChartSeries>(),
            kind: BK_CHART_LINE,
            color: 0,
            x: none,
            y: none,
            n: 0,
            rows: 0,
            cols: 0,
            label: std::ptr::null(),
            label_len: 0,
            width: 0.0,
            marker: BK_CHART_MARKER_DEFAULT,
            dashed: 0,
            y_error: none,
            y_error_below: none,
            x_error: none,
            x_error_below: none,
            has_extent: 0,
            extent: [0.0; 4],
        };
        *out(series, "the series")? = s;
        Ok(BK_OK)
    })
}

fn series_of(s: *const BkChartSeries) -> Result<Series, i32> {
    // SAFETY: the caller promises a series or null; its size is checked before anything past it is read.
    let s = unsafe { s.as_ref() }.ok_or_else(|| fail(BK_ERR_NULL, "the series is null"))?;
    if s.struct_size != std::mem::size_of::<BkChartSeries>() {
        return Err(invalid(
            "BkChartSeries.struct_size is not set: fill the series with bk_chart_series_defaults first",
        ));
    }
    let x = |n: usize| slice(s.x, n, "numbers for x");
    let y = || slice(s.y, s.n, "numbers for y");
    let mut o = match s.kind {
        BK_CHART_LINE => Series::line(x(s.n)?, y()?),
        BK_CHART_SCATTER => Series::scatter(x(s.n)?, y()?),
        BK_CHART_BARS => Series::bars(x(s.n)?, y()?),
        BK_CHART_HISTOGRAM => {
            let edges = s.n.checked_add(1).ok_or_else(|| invalid("too many numbers"))?;
            Series::histogram(x(if s.n == 0 { 0 } else { edges })?, y()?)
        }
        BK_CHART_HEAT_MAP | BK_CHART_CONTOURS => {
            let n = s.rows.checked_mul(s.cols).ok_or_else(|| invalid("too many cells"))?;
            let cells = Array::from(slice(s.y, n, "cells")?.to_vec());
            let cells = cells.reshape(&[s.rows as isize, s.cols as isize]).map_err(NumError::fail)?;
            if s.kind == BK_CHART_CONTOURS {
                Series::contours(&cells, slice(s.x, s.n, "levels")?)
            } else {
                Series::heat_map(&cells)
            }
        }
        k => return Err(invalid(format!("{k} is no kind of series"))),
    };
    if s.label_len > 0 {
        o = o.label(text(s.label, s.label_len, "label")?);
    }
    if s.color != 0 {
        o = o.color(Color::from_u32(s.color));
    }
    if s.width != 0.0 {
        o = o.width(s.width);
    }
    if s.marker != BK_CHART_MARKER_DEFAULT {
        o = o.marker(Marker::try_from(s.marker).map_err(NumError::fail)?);
    }
    if s.dashed != 0 {
        o = o.dashed();
    }
    let errors = |above: *const f64, below: *const f64| -> Result<Option<[&[f64]; 2]>, i32> {
        if above.is_null() && below.is_null() {
            return Ok(None);
        }
        let above = slice(above, s.n, "error bars")?;
        Ok(Some([if below.is_null() { above } else { slice(below, s.n, "error bars")? }, above]))
    };
    if let Some([below, above]) = errors(s.y_error, s.y_error_below)? {
        o = o.y_errors(below, above);
    }
    if let Some([below, above]) = errors(s.x_error, s.x_error_below)? {
        o = o.x_errors(below, above);
    }
    if s.has_extent != 0 {
        o = o.extent(s.extent[0], s.extent[1], s.extent[2], s.extent[3]);
    }
    Ok(o)
}

/// Adds numbers to show. Heat maps are drawn first, then bars, then lines and markers in the order they were added.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_add(chart: *mut BkChart, series: *const BkChartSeries) -> i32 {
    change(chart, |c| c.add(series_of(series)?).map(|_| ()).map_err(NumError::fail))
}

/// Takes all series out; the rest stays.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_clear(chart: *mut BkChart) -> i32 {
    change(chart, |c| {
        c.clear();
        Ok(())
    })
}

/// How many series a chart has.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_count(chart: *const BkChart, out_count: *mut usize) -> i32 {
    nrun(|| {
        *out(out_count, "the count")? = chart_of(chart)?.len();
        Ok(BK_OK)
    })
}

/// Sets the text over the chart (`len` bytes of UTF-8; none for 0).
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_title(chart: *mut BkChart, title: *const c_char, len: usize) -> i32 {
    change(chart, |c| {
        c.set_title(text(title, len, "title")?);
        Ok(())
    })
}

/// Sets the text beside an axis (a `BK_CHART_AXIS_*`): what its numbers are, and their unit.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_label(chart: *mut BkChart, axis: u32, label: *const c_char, len: usize) -> i32 {
    change(chart, |c| {
        c.set_label(axis_of(axis)?, text(label, len, "label")?);
        Ok(())
    })
}

/// Makes an axis linear or logarithmic (a `BK_CHART_SCALE_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_scale(chart: *mut BkChart, axis: u32, scale: u32) -> i32 {
    change(chart, |c| {
        c.set_scale(axis_of(axis)?, Scale::try_from(scale).map_err(NumError::fail)?);
        Ok(())
    })
}

/// Sets the ends of an axis, the lower one first; NaN for one that follows the numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_range(chart: *mut BkChart, axis: u32, low: f64, high: f64) -> i32 {
    let end = |v: f64| (!v.is_nan()).then_some(v);
    change(chart, |c| c.set_range(axis_of(axis)?, end(low), end(high)).map(|_| ()).map_err(NumError::fail))
}

/// Sets names along an axis instead of numbers, the first at 0, the next at 1 and so on: `n` texts of UTF-8 that end with a zero byte (0 for numbers
/// again).
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_names(
    chart: *mut BkChart,
    axis: u32,
    names: *const *const c_char,
    n: usize,
) -> i32 {
    change(chart, |c| {
        let name = |&p: &*const c_char| -> Result<&str, i32> {
            if p.is_null() {
                return Err(fail(BK_ERR_NULL, "a name is null"));
            }
            // SAFETY: the caller promises texts that end with a zero byte.
            unsafe { std::ffi::CStr::from_ptr(p) }.to_str().map_err(|_| invalid("a name is not UTF-8 text"))
        };
        let names = slice(names, n, "names")?.iter().map(name).collect::<Result<Vec<_>, _>>()?;
        c.set_names(axis_of(axis)?, &names);
        Ok(())
    })
}

/// Sets the number in the middle of a heat map's colours: what is less is blue, what is more is red. NaN for one colour, darker for more.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_middle(chart: *mut BkChart, middle: f64) -> i32 {
    change(chart, |c| {
        c.set_middle(Some(middle));
        Ok(())
    })
}

/// Sets the colours, a `BK_CHART_THEME_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_theme(chart: *mut BkChart, theme: u32) -> i32 {
    change(chart, |c| {
        c.set_theme(Theme::try_from(theme).map_err(NumError::fail)?);
        Ok(())
    })
}

/// Sets the colour behind the chart, `*rgba` as `0xRRGGBBAA`, or null for the theme's.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_background(chart: *mut BkChart, rgba: *const u32) -> i32 {
    change(chart, |c| {
        // SAFETY: the caller promises a colour or null.
        c.set_background(unsafe { rgba.as_ref() }.map(|&v| Color::from_u32(v)));
        Ok(())
    })
}

/// Sets when the names of the series show, a `BK_CHART_LEGEND_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_legend(chart: *mut BkChart, legend: u32) -> i32 {
    change(chart, |c| {
        c.set_legend(match legend {
            BK_CHART_LEGEND_AUTO => None,
            BK_CHART_LEGEND_OFF => Some(false),
            BK_CHART_LEGEND_ON => Some(true),
            v => return Err(invalid(format!("{v} is not a BK_CHART_LEGEND_*"))),
        });
        Ok(())
    })
}

/// Whether to draw lines across the chart at the numbers of its axes (not 0: yes, as from the start).
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_grid(chart: *mut BkChart, shown: i32) -> i32 {
    change(chart, |c| {
        c.set_grid(shown != 0);
        Ok(())
    })
}

/// Whether to lay the chart on its side: x at the side and y along the bottom, which leaves room for the names of bars.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_sideways(chart: *mut BkChart, on: i32) -> i32 {
    change(chart, |c| {
        c.set_sideways(on != 0);
        Ok(())
    })
}

/// Sets the size of pictures of the chart, in pixels: 1 to 16,384 each way.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_size(chart: *mut BkChart, w: u32, h: u32) -> i32 {
    change(chart, |c| c.set_size(w, h).map(|_| ()).map_err(NumError::fail))
}

/// The size of pictures of the chart.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_size(chart: *const BkChart, out_w: *mut u32, out_h: *mut u32) -> i32 {
    nrun(|| {
        let (w, h) = chart_of(chart)?.size();
        let (ow, oh) = (out(out_w, "the width")?, out(out_h, "the height")?);
        (*ow, *oh) = (w, h);
        Ok(BK_OK)
    })
}

/// Sets the fonts for the chart's texts: those that the set has now. Null for the built-in font.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_set_fonts(chart: *mut BkChart, fonts: *const BkFontSet) -> i32 {
    change(chart, |c| {
        c.set_fonts(if fonts.is_null() { None } else { Some(Arc::new(lock(&*set_of(fonts)?).clone())) });
        Ok(())
    })
}

/// Where numbers lie in a chart that is `w` by `h` pixels large.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_layout(chart: *const BkChart, w: f64, h: f64, out_layout: *mut BkChartLayout) -> i32 {
    nrun(|| {
        let l = chart_of(chart)?.layout(w, h);
        let l = BkChartLayout { plot: l.plot(), x_range: l.range(Axis::X), y_range: l.range(Axis::Y) };
        *out(out_layout, "the layout")? = l;
        Ok(BK_OK)
    })
}

/// Where a point is in a chart of `w` by `h` pixels, also outside the plot; `BK_ERR_INVALID` for one without a place.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_position(
    chart: *const BkChart,
    w: f64,
    h: f64,
    x: f64,
    y: f64,
    out_px: *mut f64,
    out_py: *mut f64,
) -> i32 {
    nrun(|| {
        let (ox, oy) = (out(out_px, "the place across")?, out(out_py, "the place down")?);
        let p = chart_of(chart)?
            .layout(w, h)
            .position(x, y)
            .ok_or_else(|| invalid("the point has no place in the chart"))?;
        [*ox, *oy] = p;
        Ok(BK_OK)
    })
}

/// The numbers of x and y at a pixel of a chart of `w` by `h` pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_numbers(
    chart: *const BkChart,
    w: f64,
    h: f64,
    px: f64,
    py: f64,
    out_x: *mut f64,
    out_y: *mut f64,
) -> i32 {
    nrun(|| {
        let (ox, oy) = (out(out_x, "x")?, out(out_y, "y")?);
        [*ox, *oy] = chart_of(chart)?.layout(w, h).numbers(px, py);
        Ok(BK_OK)
    })
}

/// Draws a chart on a surface, into the box of `w` by `h` pixels at (`x`, `y`), with `scale` pixels for each of its own (1, or 2 on displays with
/// twice the pixels).
#[no_mangle]
pub unsafe extern "C" fn bk_chart_draw(
    chart: *const BkChart,
    surface: *mut Surface,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f64,
) -> i32 {
    nrun(|| {
        let c = chart_of(chart)?;
        crate::with_surface(surface, |s| c.draw(s, Rect { x, y, w, h }, scale))?;
        Ok(BK_OK)
    })
}

/// A chart as a new surface of its size times `scale` (above 0, at most 16), to free with `bk_surface_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_to_surface(chart: *const BkChart, scale: f64, out_surface: *mut *mut Surface) -> i32 {
    nrun(|| {
        out(out_surface, "the new surface")?;
        crate::surface_out(chart_of(chart)?.to_surface(scale).map_err(NumError::fail)?, out_surface)
    })
}

/// A chart as the bytes of a PNG file, to release with `bk_buffer_free`; `scale` as for `bk_chart_to_surface`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_to_png(
    chart: *const BkChart,
    scale: f64,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    nrun(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        give_bytes(chart_of(chart)?.to_png(scale).map_err(NumError::fail)?, o, n);
        Ok(BK_OK)
    })
}

/// A chart as the bytes of an SVG file, to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_to_svg(chart: *const BkChart, out_data: *mut *mut u8, out_len: *mut usize) -> i32 {
    nrun(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        give_bytes(chart_of(chart)?.to_svg().into_bytes(), o, n);
        Ok(BK_OK)
    })
}

/// Saves a chart, as SVG if the path ends in `.svg`, and as PNG of twice its size in pixels if it ends in `.png`; `BK_ERR_UNSUPPORTED` for others.
#[no_mangle]
pub unsafe extern "C" fn bk_chart_save(chart: *const BkChart, path: *const c_char, path_len: usize) -> i32 {
    nrun(|| {
        chart_of(chart)?.save(path_arg(path, path_len)?).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the widget

/// Adds a widget that shows a chart, as it is now, and gives its id. It is as large as the chart unless told otherwise, draws it for the size it gets,
/// and lets clicks through.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_add_chart(ui: *mut BkUi, parent: u32, chart: *const BkChart, id: *mut u32) -> i32 {
    with(ui, |u| {
        let c = chart_of(chart)?;
        new_id(u.add_chart(WidgetId(parent), &c), id)
    })
}

/// Changes the chart that a chart widget shows (a widget keeps the chart as it was when it was given).
#[no_mangle]
pub unsafe extern "C" fn bk_ui_set_chart(ui: *mut BkUi, id: u32, chart: *const BkChart) -> i32 {
    with(ui, |u| {
        let (w, c) = (live(u, id)?, chart_of(chart)?);
        ok(u.set_chart(w, &c))
    })
}

/// The numbers of x and y at a pixel of the UI: 1, or 0 (and nothing written) outside the box that a chart widget draws its data in.
#[no_mangle]
pub unsafe extern "C" fn bk_ui_chart_at(
    ui: *mut BkUi,
    id: u32,
    x: i32,
    y: i32,
    out_x: *mut f64,
    out_y: *mut f64,
) -> i32 {
    with(ui, |u| {
        let w = live(u, id)?;
        if u.chart(w).is_none() {
            return Err(err(crate::ui::UiError::WrongKind));
        }
        let (ox, oy) = (out(out_x, "x")?, out(out_y, "y")?);
        Ok(match u.chart_at(w, x, y) {
            Some(p) => {
                [*ox, *oy] = p;
                1
            }
            None => 0,
        })
    })
}

// ------------------------------------------------------------------ smooth shapes

fn done(p: Path) -> Result<Path, i32> {
    p.check().map_err(|e| invalid(e.message))?;
    Ok(p)
}

/// `n` points (`x, y` pairs) as a polygon, or as a line `width` wide with round ends and corners.
fn shape(points: *const f32, n: usize, line: Option<(bool, f32)>) -> Result<Path, i32> {
    let v = slice(points, n.checked_mul(2).ok_or_else(|| invalid("too many points"))?, "points")?;
    let mut p = Path::new();
    for (i, q) in v.as_chunks::<2>().0.iter().enumerate() {
        if i == 0 {
            p.move_to(q[0], q[1]);
        } else {
            p.line_to(q[0], q[1]);
        }
    }
    match line {
        None => done(p),
        Some((closed, width)) => {
            if closed && n > 0 {
                p.close();
            }
            done(p.stroked(&LineStyle { join: Join::Round, cap: Cap::Round, ..LineStyle::new(width) }))
        }
    }
}

fn ellipse(x: f32, y: f32, w: f32, h: f32) -> Result<Path, i32> {
    let mut p = Path::new();
    p.ellipse(x, y, w, h);
    done(p)
}

fn draw(s: *mut Surface, path: Result<Path, i32>, rgba: u32) -> i32 {
    run(|| {
        let p = path?;
        crate::with_surface(s, |s| s.fill_path(&p, Color::from_u32(rgba)))?;
        Ok(BK_OK)
    })
}

/// Fills a polygon with smooth edges: `n` points at `points`, as `x, y` pairs in pixels, where whole numbers are the corners of pixels. Where it goes
/// around itself twice it is filled too. `BK_ERR_INVALID` for a coordinate that is not finite or past 2²⁴.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_smooth_polygon(s: *mut Surface, points: *const f32, n: usize, rgba: u32) -> i32 {
    draw(s, shape(points, n, None), rgba)
}

/// Draws a smooth line through `n` points, `width` pixels wide (at most 4,096), with round ends and corners; `closed` (not 0) joins the last to the
/// first.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_smooth_line(
    s: *mut Surface,
    points: *const f32,
    n: usize,
    closed: i32,
    width: f32,
    rgba: u32,
) -> i32 {
    draw(s, shape(points, n, Some((closed != 0, width))), rgba)
}

/// Fills the ellipse in the box of `w` by `h` pixels at (`x`, `y`), with a smooth edge.
#[no_mangle]
pub unsafe extern "C" fn bk_draw_smooth_ellipse(s: *mut Surface, x: f32, y: f32, w: f32, h: f32, rgba: u32) -> i32 {
    draw(s, ellipse(x, y, w, h), rgba)
}

#[cfg(feature = "gpu")]
pub use on_gpu::*;

#[cfg(feature = "gpu")]
mod on_gpu {
    use super::*;
    use crate::ffi_gpu::{failed, with_canvas};
    use crate::gpu::Canvas;

    fn draw(c: *mut Canvas, path: Result<Path, i32>, rgba: u32) -> i32 {
        run(|| {
            let p = path?;
            with_canvas(c, |c| c.fill_path(&p, Color::from_u32(rgba)))?;
            Ok(BK_OK)
        })
    }

    /// `bk_draw_smooth_polygon` on a GPU canvas.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_smooth_polygon(c: *mut Canvas, points: *const f32, n: usize, rgba: u32) -> i32 {
        draw(c, shape(points, n, None), rgba)
    }

    /// `bk_draw_smooth_line` on a GPU canvas.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_smooth_line(
        c: *mut Canvas,
        points: *const f32,
        n: usize,
        closed: i32,
        width: f32,
        rgba: u32,
    ) -> i32 {
        draw(c, shape(points, n, Some((closed != 0, width))), rgba)
    }

    /// `bk_draw_smooth_ellipse` on a GPU canvas.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_smooth_ellipse(c: *mut Canvas, x: f32, y: f32, w: f32, h: f32, rgba: u32) -> i32 {
        draw(c, ellipse(x, y, w, h), rgba)
    }

    /// `bk_chart_draw` on a GPU canvas: the same pixels, sent to the GPU as one image. To show a chart in every frame, make a surface of it once
    /// (`bk_chart_to_surface`) and an image of that, or use the UI's widget.
    #[no_mangle]
    pub unsafe extern "C" fn bk_gpu_chart_draw(
        chart: *const BkChart,
        canvas: *mut Canvas,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        scale: f64,
    ) -> i32 {
        run(|| {
            let c = chart_of(chart)?;
            with_canvas(canvas, |g| c.draw_gpu(g, Rect { x, y, w, h }, scale))?.map_err(|e| failed(&e))?;
            Ok(BK_OK)
        })
    }
}
