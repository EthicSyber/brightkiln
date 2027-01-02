//! Charts of numbers: lines, scatter plots, bars, histograms, heat maps and contours, on linear or logarithmic axes, with error bars. (0.39)
//!
//! A [`Chart`] takes [`Series`], and is drawn on a [`Surface`] ([`Chart::draw`]) or a GPU canvas (`Chart::draw_gpu`), shown in a UI
//! ([`Ui::add_chart`](crate::ui::Ui::add_chart)), or saved as a PNG or SVG file ([`Chart::save`]). What it shows is the same everywhere.
//!
//! ```
//! use brightkiln::num::chart::{Axis, Chart, Scale, Series};
//!
//! let n = [10.0, 100.0, 1_000.0, 10_000.0];
//! let mut c = Chart::new();
//! c.set_title("Time to sort");
//! c.set_label(Axis::X, "numbers").set_label(Axis::Y, "seconds");
//! c.set_scale(Axis::X, Scale::Log).set_scale(Axis::Y, Scale::Log);
//! c.add(Series::line(&n, &[2e-7, 3e-6, 4e-5, 5e-4]).label("ours").y_error(&[5e-8, 4e-7, 3e-6, 2e-5]))?;
//! c.add(Series::line(&n, &[3e-7, 5e-6, 6e-5, 8e-4]).label("theirs"))?;
//! assert!(c.to_svg().starts_with("<svg "));
//! let picture = c.to_surface(2.0)?; // twice as many pixels, for a sharp display
//! assert_eq!((picture.width(), picture.height()), (1600, 1000));
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! **What is left out.** Numbers that are not finite have no place in a chart: a line has a gap there. The same goes for 0 and less on a
//! logarithmic axis. An axis goes a little further than the numbers on it, and as far as 0 for bars and histograms;
//! [`Chart::set_range`] sets its ends. Texts that are too long for their place end in an ellipsis, and a chart that is too small for its
//! numbers shows the data only.

mod axis;
mod draw;
mod look;
mod plan;
mod svg;

use super::{geometry, Array, NumError, Real};
use crate::surface::{Color, Surface};
use crate::text::FontSet;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// One of a chart's axes, or the scale of a heat map's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Axis {
    /// The axis along the bottom (at the side in a chart that [lies on its side](Chart::set_sideways)).
    X = 0,
    /// The axis at the side.
    Y = 1,
    /// The colours of a heat map, shown beside it.
    Color = 2,
}

/// How numbers lie along an axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Scale {
    /// Numbers as far from each other lie as far apart.
    #[default]
    Linear = 0,
    /// Each power of ten takes as much room as the next. 0 and less have no place.
    Log = 1,
}

/// The shape of a marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Marker {
    /// A disc.
    Circle = 1,
    /// A square.
    Square = 2,
    /// A triangle that points up.
    Triangle = 3,
    /// A square on its corner.
    Diamond = 4,
}

/// The colours of a chart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Theme {
    /// Dark text on white.
    #[default]
    Light = 0,
    /// Light text on nearly black.
    Dark = 1,
}

impl Theme {
    fn is_dark(self) -> bool {
        self == Theme::Dark
    }
}

macro_rules! from_number {
    ($t:ident, $($v:ident)*) => {
        impl From<$t> for u32 {
            fn from(v: $t) -> u32 {
                v as u32
            }
        }

        impl TryFrom<u32> for $t {
            type Error = NumError;

            /// From the number that C and Python use.
            fn try_from(v: u32) -> Result<$t, NumError> {
                $(if v == $t::$v as u32 {
                    return Ok($t::$v);
                })*
                Err(NumError::invalid(concat!("not the number of a chart's ", stringify!($t))))
            }
        }
    };
}
from_number!(Axis, X Y Color);
from_number!(Scale, Linear Log);
from_number!(Marker, Circle Square Triangle Diamond);
from_number!(Theme, Light Dark);

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Line,
    Scatter,
    Bars,
    /// `x` are the edges, one more than there are bars.
    Histogram,
    Cells {
        values: Vec<f64>,
        rows: usize,
        cols: usize,
        /// The first and the last edge along x, then along y.
        extent: Option<[f64; 4]>,
    },
    /// Lines through the cells of a heat map that is not shown itself.
    Contours {
        /// Each with its height, and with its places in columns and rows.
        lines: Vec<(f64, Vec<[f64; 2]>)>,
        /// The smallest and the largest of the values.
        span: [f64; 2],
        rows: usize,
        cols: usize,
        extent: Option<[f64; 4]>,
    },
}

impl Kind {
    /// Does it go by columns and rows?
    fn is_grid(&self) -> bool {
        matches!(self, Kind::Cells { .. } | Kind::Contours { .. })
    }
}

/// Numbers to show in a [`Chart`], and how. What does not fit together is told by [`Chart::add`].
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    kind: Kind,
    x: Vec<f64>,
    y: Vec<f64>,
    label: String,
    color: Option<Color>,
    width: Option<f64>,
    marker: Option<Marker>,
    dashed: bool,
    /// How far error bars reach below and above, for x and for y.
    errors: [Option<[Vec<f64>; 2]>; 2],
    wrong: Option<&'static str>,
}

impl Series {
    fn new(kind: Kind, x: &[f64], y: &[f64]) -> Series {
        Series {
            kind,
            x: x.to_vec(),
            y: y.to_vec(),
            label: String::new(),
            color: None,
            width: None,
            marker: None,
            dashed: false,
            errors: [None, None],
            wrong: None,
        }
    }

    /// A line through points, in the order they are given.
    pub fn line(x: &[f64], y: &[f64]) -> Series {
        Series::new(Kind::Line, x, y)
    }

    /// A marker at each point: a circle in a chart's first series, other shapes in the next ones.
    pub fn scatter(x: &[f64], y: &[f64]) -> Series {
        Series::new(Kind::Scatter, x, y)
    }

    /// A bar at each `x` as high as `heights`. Several series of bars stand side by side. For bars with names, put them at 0, 1, 2 and so on
    /// and give the names to [`Chart::set_names`].
    pub fn bars(x: &[f64], heights: &[f64]) -> Series {
        Series::new(Kind::Bars, x, heights)
    }

    /// Bars from edge to edge: one more edge than heights, going up. The counts of a [`Histogram`](super::stats::Histogram), or its density.
    ///
    /// ```
    /// use brightkiln::num::{chart::{Chart, Series}, stats::{histogram, Bins}, Array};
    ///
    /// let h = histogram(&Array::from(vec![1.0, 2.0, 2.5, 4.0]), &Bins::Count(3))?;
    /// let mut c = Chart::new();
    /// c.add(Series::histogram(&h.edges.to_vec(), &h.density()?.to_vec()))?;
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn histogram(edges: &[f64], heights: &[f64]) -> Series {
        Series::new(Kind::Histogram, edges, heights)
    }

    /// The numbers of a matrix as colours, its first row at the top, each in a square around the numbers of its column and row (from 0). A
    /// cell that is NaN is left empty.
    ///
    /// ```
    /// use brightkiln::num::{chart::{Axis, Chart, Series}, Array};
    ///
    /// let m = Array::from(vec![1.0, 0.2, -0.4, 0.2, 1.0, 0.1, -0.4, 0.1, 1.0]).reshape(&[3, 3])?;
    /// let mut c = Chart::new();
    /// c.set_names(Axis::X, &["a", "b", "c"]).set_names(Axis::Y, &["a", "b", "c"]);
    /// c.set_middle(Some(0.0)); // one colour for less, another for more
    /// c.add(Series::heat_map(&m))?;
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn heat_map<T: Real>(values: &Array<T>) -> Series {
        let mut s = Series::new(Kind::Line, &[], &[]);
        match *values.shape() {
            [rows, cols] => {
                s.kind = Kind::Cells { values: values.iter().map(T::to_f64).collect(), rows, cols, extent: None };
            }
            _ => s.wrong = Some("a heat map needs a matrix"),
        }
        s
    }

    /// Lines along which the numbers of a matrix are the same, as heights on a map, at each of the `levels`; if that is empty, at some eight round numbers. They lie as the cells of
    /// [`heat_map`](Series::heat_map) do, so both can be shown together, and [`extent`](Series::extent) is for both. Each line has the colour of its level, or that of the text over a heat map; with
    /// [`color`](Series::color) all have that one. Around numbers that are not finite there are no lines. (since 0.40)
    ///
    /// ```
    /// use brightkiln::num::{chart::{Chart, Series}, Array};
    ///
    /// let hill = Array::from_fn(&[40, 60], |at| {
    ///     let (x, y) = (at[1] as f64 - 30.0, at[0] as f64 - 20.0);
    ///     100.0 / (1.0 + (x * x + 2.0 * y * y) / 200.0)
    /// })?;
    /// let mut c = Chart::new();
    /// c.add(Series::heat_map(&hill).extent(0.0, 6.0, 0.0, 4.0))?;
    /// c.add(Series::contours(&hill, &[]).extent(0.0, 6.0, 0.0, 4.0).width(1.0))?;
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    ///
    /// The lines themselves are in [`geometry::contours`].
    pub fn contours<T: Real>(values: &Array<T>, levels: &[f64]) -> Series {
        let mut s = Series::new(Kind::Line, &[], &[]);
        match contour_lines(values, levels) {
            Ok(kind) => s.kind = kind,
            Err(what) => s.wrong = Some(what),
        }
        s
    }

    /// The name in the legend.
    pub fn label(mut self, text: &str) -> Series {
        self.label = one_line(text);
        self
    }

    /// The colour, instead of the next of eight.
    pub fn color(mut self, c: Color) -> Series {
        self.color = Some(c);
        self
    }

    /// The width of a line (2 without this), the size of markers (8), or the width of bars (as fits, at most 32), in pixels, above 0 and at
    /// most 1,000.
    pub fn width(mut self, px: f64) -> Series {
        self.width = Some(px);
        self
    }

    /// The shape of the markers. A line has markers only with this.
    pub fn marker(mut self, m: Marker) -> Series {
        self.marker = Some(m);
        self
    }

    /// Draw a line in dashes.
    pub fn dashed(mut self) -> Series {
        self.dashed = true;
        self
    }

    /// Error bars that reach as far up as down from each point (or the end of each bar). 0 and NaN draw none.
    pub fn y_error(self, by: &[f64]) -> Series {
        self.y_errors(by, by)
    }

    /// Error bars that reach `below` and `above` each point.
    pub fn y_errors(mut self, below: &[f64], above: &[f64]) -> Series {
        self.errors[1] = Some([below.to_vec(), above.to_vec()]);
        self
    }

    /// Error bars along x, for lines and scatter plots.
    pub fn x_error(self, by: &[f64]) -> Series {
        self.x_errors(by, by)
    }

    /// Error bars along x that reach `below` and `above` each point.
    pub fn x_errors(mut self, below: &[f64], above: &[f64]) -> Series {
        self.errors[0] = Some([below.to_vec(), above.to_vec()]);
        self
    }

    /// Where a heat map or contours lie: its first column begins at `x0` and its last ends at `x1`, its first row begins at `y0` and its last ends at
    /// `y1`. With this the y axis goes up, as in other charts; give the larger `y` first for a matrix with its first row at the top.
    pub fn extent(mut self, x0: f64, x1: f64, y0: f64, y1: f64) -> Series {
        match &mut self.kind {
            Kind::Cells { extent, .. } | Kind::Contours { extent, .. } => *extent = Some([x0, x1, y0, y1]),
            _ => self.wrong = self.wrong.or(Some("only heat maps and contours have an extent")),
        }
        self
    }

    fn shape(&self, i: usize) -> Option<Marker> {
        const SHAPES: [Marker; 4] = [Marker::Circle, Marker::Square, Marker::Triangle, Marker::Diamond];
        self.marker.or((self.kind == Kind::Scatter).then_some(SHAPES[i % 4]))
    }

    fn check(&self) -> Result<(), NumError> {
        let wrong = |what: &str| Err(NumError::invalid(what));
        if let Some(what) = self.wrong {
            return wrong(what);
        }
        if self.width.is_some_and(|w| !(w > 0.0 && w <= 1000.0)) {
            return wrong("the width of a series is above 0 and at most 1,000 pixels");
        }
        let (nx, ny) = (self.x.len(), self.y.len());
        match &self.kind {
            Kind::Histogram => {
                if ny == 0 && nx <= 1 {
                } else if nx != ny + 1 {
                    return Err(NumError::invalid(format!(
                        "a histogram has one more edge than heights, not {nx} for {ny}"
                    )));
                }
                if !self.x.windows(2).all(|w| w[0] < w[1]) || self.x.iter().any(|x| !x.is_finite()) {
                    return wrong("the edges of a histogram are finite and go up");
                }
            }
            Kind::Cells { extent: Some(e), .. } | Kind::Contours { extent: Some(e), .. } => {
                if !e.iter().all(|v| v.is_finite()) || e[0] == e[1] || e[2] == e[3] {
                    return wrong("the extent of a heat map is finite, and has some width and height");
                }
            }
            Kind::Cells { .. } | Kind::Contours { .. } => {}
            _ if nx != ny => return Err(NumError::invalid(format!("{nx} numbers for x but {ny} for y"))),
            _ => {}
        }
        for (axis, e) in self.errors.iter().enumerate() {
            let Some([below, above]) = e else { continue };
            match (&self.kind, axis) {
                (Kind::Line | Kind::Scatter, _) | (Kind::Bars, 1) => {}
                _ => return wrong("only lines, scatter plots and (along y) bars have error bars"),
            }
            if below.len() != nx || above.len() != nx {
                return wrong("there are not as many error bars as points");
            }
            if below.iter().chain(above).any(|&v| v < 0.0) {
                return wrong("an error bar cannot be shorter than 0");
            }
        }
        Ok(())
    }
}

/// The contours of a matrix, in columns and rows.
fn contour_lines<T: Real>(values: &Array<T>, levels: &[f64]) -> Result<Kind, &'static str> {
    let &[rows, cols] = values.shape() else { return Err("contours need a matrix") };
    let count = |n: usize| -> Vec<f64> { (0..n).map(|i| i as f64).collect() };
    let (x, y) = (count(cols), count(rows));
    let span = values.iter().map(T::to_f64).filter(|v| v.is_finite());
    let span = span.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| [a.min(v), b.max(v)]);
    let mut all = levels.to_vec();
    if levels.is_empty() && span[0] < span[1] {
        let axis = axis::Along { lo: span[0], hi: span[1], scale: Scale::Linear };
        all = axis::ticks(&axis, 9).0.iter().map(|t| t.at).filter(|v| span[0] < *v && *v < span[1]).collect();
    }
    let mut lines = Vec::new();
    for level in all {
        if !level.is_finite() {
            return Err("the levels of contours are finite");
        }
        for mut c in geometry::contours(values, &x, &y, level).map_err(|_| "there is no memory for the contours")? {
            if c.closed {
                c.points.push(c.points[0]);
            }
            lines.push((level, c.points));
        }
    }
    Ok(Kind::Contours { lines, span, rows, cols, extent: None })
}

/// Text for one line: what would break it, and what no file can hold, becomes a space; at most 500 characters.
fn one_line(text: &str) -> String {
    let bad = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}');
    text.chars().take(500).map(|c| if bad(c) { ' ' } else { c }).collect()
}

#[derive(Clone, Debug, Default)]
struct AxisOptions {
    label: String,
    scale: Scale,
    range: [Option<f64>; 2],
    names: Vec<String>,
}

/// A chart: [`Series`] of numbers with axes, a title and a legend. See the [module's documentation](self).
///
/// A clone shares the numbers.
#[derive(Clone, Debug)]
pub struct Chart {
    title: String,
    size: (u32, u32),
    series: Vec<Arc<Series>>,
    axes: [AxisOptions; 3],
    middle: Option<f64>,
    theme: Theme,
    background: Option<Color>,
    legend: Option<bool>,
    grid: bool,
    sideways: bool,
    fonts: Option<Arc<FontSet>>,
}

impl Default for Chart {
    fn default() -> Chart {
        Chart::new()
    }
}

impl Chart {
    /// An empty chart, 800 by 500 pixels.
    pub fn new() -> Chart {
        Chart {
            title: String::new(),
            size: (800, 500),
            series: Vec::new(),
            axes: Default::default(),
            middle: None,
            theme: Theme::Light,
            background: None,
            legend: None,
            grid: true,
            sideways: false,
            fonts: None,
        }
    }

    /// Adds numbers to show. Heat maps are drawn first, then contours, then bars, then lines and markers in the order they were added.
    ///
    /// ```
    /// use brightkiln::num::chart::{Chart, Series};
    /// let mut c = Chart::new();
    /// assert!(c.add(Series::line(&[1.0, 2.0], &[1.0])).is_err()); // two numbers for x but one for y
    /// ```
    pub fn add(&mut self, series: Series) -> Result<&mut Chart, NumError> {
        series.check()?;
        self.series.push(Arc::new(series));
        Ok(self)
    }

    /// How many series the chart has.
    pub fn len(&self) -> usize {
        self.series.len()
    }

    /// Has it none?
    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// Takes all series out; the rest stays.
    pub fn clear(&mut self) -> &mut Chart {
        self.series.clear();
        self
    }

    /// The text over the chart (none if empty).
    pub fn set_title(&mut self, text: &str) -> &mut Chart {
        self.title = one_line(text);
        self
    }

    /// The text beside an axis: what its numbers are, and their unit.
    pub fn set_label(&mut self, axis: Axis, text: &str) -> &mut Chart {
        self.axes[axis as usize].label = one_line(text);
        self
    }

    /// Whether an axis is linear or logarithmic.
    pub fn set_scale(&mut self, axis: Axis, scale: Scale) -> &mut Chart {
        self.axes[axis as usize].scale = scale;
        self
    }

    /// The ends of an axis, the lower one first; `None` for one that follows the numbers. Fails for ends that are not finite, in the wrong
    /// order or too close together. (On a logarithmic axis, an end that is 0 or less is not used.)
    pub fn set_range(&mut self, axis: Axis, low: Option<f64>, high: Option<f64>) -> Result<&mut Chart, NumError> {
        if low.into_iter().chain(high).any(|v| !v.is_finite()) {
            return Err(NumError::invalid("the ends of an axis are finite numbers"));
        }
        if let (Some(a), Some(b)) = (low, high) {
            if !axis::Along::wide_enough(a, b, Scale::Linear) {
                return Err(NumError::invalid("an axis ends some way above where it begins"));
            }
        }
        self.axes[axis as usize].range = [low, high];
        Ok(self)
    }

    /// Names along an axis instead of numbers: the first at 0, the next at 1 and so on. None for numbers again.
    pub fn set_names<S: AsRef<str>>(&mut self, axis: Axis, names: &[S]) -> &mut Chart {
        self.axes[axis as usize].names = names.iter().map(|n| one_line(n.as_ref())).collect();
        self
    }

    /// The number in the middle of a heat map's colours: what is less is blue, what is more is red. `None` for one colour, darker for more
    /// (lighter in the dark theme).
    pub fn set_middle(&mut self, middle: Option<f64>) -> &mut Chart {
        self.middle = middle.filter(|m| m.is_finite());
        self
    }

    /// The colours: for light or dark surroundings.
    pub fn set_theme(&mut self, theme: Theme) -> &mut Chart {
        self.theme = theme;
        self
    }

    /// The colour behind the chart, `None` for the theme's. See-through colours work.
    pub fn set_background(&mut self, color: Option<Color>) -> &mut Chart {
        self.background = color;
        self
    }

    /// Whether to show the names of the series; `None`, as from the start, shows them if there are two or more. They take at most a quarter
    /// of the height.
    pub fn set_legend(&mut self, shown: Option<bool>) -> &mut Chart {
        self.legend = shown;
        self
    }

    /// Whether to draw lines across the chart at the numbers of its axes.
    pub fn set_grid(&mut self, shown: bool) -> &mut Chart {
        self.grid = shown;
        self
    }

    /// Lay the chart on its side: x at the side and y along the bottom, which leaves room for the names of bars. With names at x, the first is
    /// at the top.
    pub fn set_sideways(&mut self, on: bool) -> &mut Chart {
        self.sideways = on;
        self
    }

    /// The size of pictures of the chart, in pixels: 1 to 16,384 each way.
    pub fn set_size(&mut self, w: u32, h: u32) -> Result<&mut Chart, NumError> {
        if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
            return Err(NumError::invalid("a chart is 1 to 16,384 pixels wide and high"));
        }
        self.size = (w, h);
        Ok(self)
    }

    /// The size of pictures of the chart.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The fonts for its texts, `None` for the built-in one: needed for scripts that that one has no letters of.
    pub fn set_fonts(&mut self, fonts: Option<Arc<FontSet>>) -> &mut Chart {
        self.fonts = fonts;
        self
    }

    /// Where numbers lie in the chart when it is `w` by `h` pixels large.
    pub fn layout(&self, w: f64, h: f64) -> ChartLayout {
        let ok = |v: f64| if v.is_finite() { v.clamp(1.0, 1e5) } else { 1.0 };
        ChartLayout { frame: plan::plan(self, ok(w), ok(h), self.fonts()).frame }
    }

    /// The chart as a picture of its [size](Self::set_size) times `scale` (above 0, at most 16): 2 or more for sharp displays and print.
    pub fn to_surface(&self, scale: f64) -> Result<Surface, NumError> {
        if !(scale > 0.0 && scale <= 16.0) {
            return Err(NumError::invalid("a chart's scale is above 0 and at most 16"));
        }
        let side = |v: u32| (f64::from(v) * scale).round().max(1.0) as u32;
        let (w, h) = (side(self.size.0), side(self.size.1));
        let mut s =
            Surface::try_new(w, h).ok_or_else(|| NumError::new(crate::ErrorKind::Limit, "the picture is too large"))?;
        self.draw(&mut s, crate::Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, scale);
        Ok(s)
    }

    /// The chart as a PNG file; `scale` as for [`to_surface`](Self::to_surface).
    pub fn to_png(&self, scale: f64) -> Result<Vec<u8>, NumError> {
        crate::image_io::encode_png(&self.to_surface(scale)?)
            .map_err(|e| NumError::new(crate::ErrorKind::Limit, e.message))
    }

    /// The chart as an SVG file, which stays sharp at any size. Its texts are texts, in the reader's own sans-serif font.
    pub fn to_svg(&self) -> String {
        svg::write(self)
    }

    /// Saves the chart, as an SVG file if the path ends in `.svg`, and as a PNG file if it ends in `.png` (twice its size in pixels; use
    /// [`to_png`](Self::to_png) for others).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), NumError> {
        let path = path.as_ref();
        let kind = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        let bytes = match kind.as_deref() {
            Some("svg") => self.to_svg().into_bytes(),
            Some("png") => self.to_png(2.0)?,
            _ => return Err(NumError::new(crate::ErrorKind::Unsupported, "a chart is saved as .svg or .png")),
        };
        std::fs::write(path, bytes).map_err(|e| NumError::new(crate::ErrorKind::Io, format!("{}: {e}", path.display())))
    }

    fn fonts(&self) -> &FontSet {
        static OURS: OnceLock<FontSet> = OnceLock::new();
        self.fonts.as_deref().unwrap_or_else(|| OURS.get_or_init(FontSet::new))
    }

    fn look(&self) -> look::Look {
        let mut l = look::look(self.theme);
        l.background = self.background.unwrap_or(l.background);
        l
    }

    fn color_of(&self, i: usize) -> Color {
        self.series[i].color.unwrap_or_else(|| look::series(i, self.theme))
    }
}

/// Where the numbers of a [`Chart`] lie, from [`Chart::layout`]: to find what is under the pointer, or to draw on top.
///
/// ```
/// use brightkiln::num::chart::{Axis, Chart, Series};
/// let mut c = Chart::new();
/// c.add(Series::line(&[0.0, 1.0], &[5.0, 7.0]))?.set_range(Axis::X, Some(0.0), Some(1.0))?;
/// let l = c.layout(400.0, 300.0);
/// let [x, y] = l.position(0.5, 6.0).unwrap();
/// let [a, b] = l.numbers(x, y);
/// assert!((a - 0.5).abs() < 1e-9 && (b - 6.0).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ChartLayout {
    frame: plan::Frame,
}

impl ChartLayout {
    /// The box that the data is drawn in: its left, top, right and bottom edge, in pixels from the chart's top left corner.
    pub fn plot(&self) -> [f64; 4] {
        self.frame.plot
    }

    /// The ends of the x or the y axis (of y for [`Axis::Color`]).
    pub fn range(&self, axis: Axis) -> [f64; 2] {
        let a = &self.frame.axes[(axis as usize).min(1)];
        [a.lo, a.hi]
    }

    /// Where a point is, in pixels, also outside the plot; `None` for one that has no place.
    pub fn position(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        let p = self.frame.at(x, y);
        (!p[0].is_nan() && !p[1].is_nan()).then_some(p)
    }

    /// The numbers of x and y at a place.
    pub fn numbers(&self, px: f64, py: f64) -> [f64; 2] {
        [self.frame.number(0, [px, py]), self.frame.number(1, [px, py])]
    }
}
