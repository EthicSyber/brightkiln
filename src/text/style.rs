//! The rich-text style model: CSS's font, colour, spacing and decoration properties, one field per property, and
//! how unset values inherit.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

/// A generic font family (CSS Fonts 4 `<generic-family>`), resolved by the [`FontSet`](super::FontSet): `sans-serif`,
/// `system-ui` and `ui-sans-serif` give bk_sans unless set otherwise; the rest give the set's default family until
/// one is set for them ([`FontSet::set_generic`](super::FontSet::set_generic)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Generic {
    /// `serif`.
    Serif,
    /// `sans-serif` (the default family).
    SansSerif,
    /// `monospace`.
    Monospace,
    /// `cursive`.
    Cursive,
    /// `fantasy`.
    Fantasy,
    /// `system-ui`.
    SystemUi,
    /// `ui-serif`.
    UiSerif,
    /// `ui-sans-serif`.
    UiSansSerif,
    /// `ui-monospace`.
    UiMonospace,
    /// `ui-rounded`.
    UiRounded,
    /// `math`.
    Math,
    /// `emoji`.
    Emoji,
    /// `fangsong`.
    Fangsong,
}

impl Generic {
    /// Every generic family, in the order above.
    pub const fn all() -> [Generic; 13] {
        [
            Generic::Serif,
            Generic::SansSerif,
            Generic::Monospace,
            Generic::Cursive,
            Generic::Fantasy,
            Generic::SystemUi,
            Generic::UiSerif,
            Generic::UiSansSerif,
            Generic::UiMonospace,
            Generic::UiRounded,
            Generic::Math,
            Generic::Emoji,
            Generic::Fangsong,
        ]
    }

    /// CSS's keyword, such as `"sans-serif"`.
    pub fn keyword(self) -> &'static str {
        match self {
            Generic::Serif => "serif",
            Generic::SansSerif => "sans-serif",
            Generic::Monospace => "monospace",
            Generic::Cursive => "cursive",
            Generic::Fantasy => "fantasy",
            Generic::SystemUi => "system-ui",
            Generic::UiSerif => "ui-serif",
            Generic::UiSansSerif => "ui-sans-serif",
            Generic::UiMonospace => "ui-monospace",
            Generic::UiRounded => "ui-rounded",
            Generic::Math => "math",
            Generic::Emoji => "emoji",
            Generic::Fangsong => "fangsong",
        }
    }

    /// The generic family of a CSS keyword (ASCII case-insensitive).
    pub fn from_keyword(k: &str) -> Option<Generic> {
        Generic::all().into_iter().find(|g| g.keyword().eq_ignore_ascii_case(k))
    }
}

/// One entry of a `font-family` list: a family name, or a generic family.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// A family by name, matched ASCII case-insensitively against the set's families.
    Named(String),
    /// A generic family.
    Generic(Generic),
}

impl Family {
    /// A family list from CSS's syntax: names separated by commas, quoted or not, generic keywords unquoted
    /// (`"DejaVu Sans", Verdana, sans-serif`). Empty entries are left out.
    ///
    /// ```
    /// use brightkiln::text::{Family, Generic};
    ///
    /// let list = Family::parse_list("\"DejaVu Sans\", bk_sans, sans-serif");
    /// assert_eq!(list, [Family::Named("DejaVu Sans".into()), Family::Named("bk_sans".into()), Family::Generic(Generic::SansSerif)]);
    /// ```
    pub fn parse_list(css: &str) -> Vec<Family> {
        let mut out = Vec::new();
        for part in css.split(',') {
            let t = part.trim();
            let quoted = t.len() >= 2
                && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')));
            if quoted {
                out.push(Family::Named(t[1..t.len() - 1].to_string()));
            } else if let Some(g) = Generic::from_keyword(t) {
                out.push(Family::Generic(g));
            } else if !t.is_empty() {
                // Unquoted names: runs of white space become one space, as CSS reads identifiers.
                out.push(Family::Named(t.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
        }
        out
    }
}

/// `font-weight` as given: a number from 1 to 1000 (400 normal, 700 bold), or relative to the parent's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontWeight {
    /// A weight, 1 to 1000 (others are clamped; not a number is 400).
    Absolute(f32),
    /// `bolder`: by CSS's table, from the parent's weight.
    Bolder,
    /// `lighter`: by CSS's table, from the parent's weight.
    Lighter,
}

impl FontWeight {
    /// `normal`, 400.
    pub const fn normal() -> FontWeight {
        FontWeight::Absolute(400.0)
    }

    /// `bold`, 700.
    pub const fn bold() -> FontWeight {
        FontWeight::Absolute(700.0)
    }
}

/// `font-style`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FontStyle {
    /// Upright (the default).
    #[default]
    Normal,
    /// Italic: an italic face, else an oblique one, else an oblique synthesized at 14°.
    Italic,
    /// Oblique by an angle in degrees, −90 to 90 (CSS's `oblique` alone is 14°): an oblique face, else an italic
    /// one, else an oblique synthesized at this angle (0° is upright).
    Oblique(f32),
}

impl FontStyle {
    /// CSS's `oblique` with no angle: 14°.
    pub const fn oblique() -> FontStyle {
        FontStyle::Oblique(14.0)
    }
}

/// A length in pixels or relative to the font size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    /// Pixels.
    Px(f32),
    /// A factor of the element's own font size (CSS's `em`; a percentage of the font size is `Em(p / 100)`).
    Em(f32),
}

impl Length {
    fn px(self, font_size: f32) -> f32 {
        let v = match self {
            Length::Px(v) => v,
            Length::Em(v) => v * font_size,
        };
        if v.is_finite() {
            v.clamp(-MAX_LENGTH, MAX_LENGTH)
        } else {
            0.0
        }
    }
}

/// `font-size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSize {
    /// Pixels per em.
    Px(f32),
    /// A factor of the parent's font size (CSS's `em`, or a percentage over 100).
    Em(f32),
}

/// `line-height`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineHeight {
    /// From the fonts' own ascent, descent and line gap (the default).
    #[default]
    Normal,
    /// A factor of the element's font size, inherited as the factor (CSS's unitless number).
    Number(f32),
    /// A length, computed at the element and inherited as pixels (an `Em` is the element's font size).
    Length(Length),
}

/// The lines of `text-decoration-line` (all off is `none`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DecorationLine {
    /// `underline`.
    pub underline: bool,
    /// `overline`.
    pub overline: bool,
    /// `line-through`.
    pub line_through: bool,
}

impl DecorationLine {
    /// No lines (`none`).
    pub const fn none() -> DecorationLine {
        DecorationLine { underline: false, overline: false, line_through: false }
    }

    /// `underline`.
    pub const fn underline() -> DecorationLine {
        DecorationLine { underline: true, overline: false, line_through: false }
    }

    /// `overline`.
    pub const fn overline() -> DecorationLine {
        DecorationLine { underline: false, overline: true, line_through: false }
    }

    /// `line-through`.
    pub const fn line_through() -> DecorationLine {
        DecorationLine { underline: false, overline: false, line_through: true }
    }

    /// Whether no line is on.
    pub fn is_none(self) -> bool {
        !(self.underline || self.overline || self.line_through)
    }
}

/// `text-decoration-style`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecorationStyle {
    /// One line (the default).
    #[default]
    Solid,
    /// Two lines.
    Double,
    /// Dots.
    Dotted,
    /// Dashes.
    Dashed,
    /// A wave.
    Wavy,
}

/// `text-decoration-thickness`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DecorationThickness {
    /// The font's own thickness where it gives one, else a sixteenth of the font size (the default).
    #[default]
    Auto,
    /// The font's own thickness (`post`'s underline thickness, `OS/2`'s strikeout size), else as `Auto`.
    FromFont,
    /// A length (an `Em` is the element's font size; a percentage is `Em(p / 100)`).
    Length(Length),
}

/// Straight (not premultiplied) sRGB red, green, blue and alpha, 0 to 1.
pub type Rgba = [f32; 4];

/// A text style: one optional field per CSS property (see the [module](super) documentation's "Styles"). Unset
/// (`None`) fields inherit from the enclosing span, or take the initial value at the root, as CSS's inherited
/// properties do; the `text_decoration_*` fields are not inherited (a span's decoration is drawn across everything
/// inside it instead).
///
/// ```
/// use brightkiln::text::{FontWeight, Style};
///
/// let heading = Style::new().family("bk_sans, sans-serif").size_px(24.0).weight(FontWeight::bold());
/// assert_eq!(heading.font_size, Some(brightkiln::text::FontSize::Px(24.0)));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Style {
    /// `font-family` (initial: `sans-serif`).
    pub font_family: Option<Vec<Family>>,
    /// `font-size` (initial: 16 px, CSS's `medium`).
    pub font_size: Option<FontSize>,
    /// `font-weight` (initial: 400).
    pub font_weight: Option<FontWeight>,
    /// `font-style` (initial: normal).
    pub font_style: Option<FontStyle>,
    /// `font-stretch` (CSS Fonts 4 `font-width`) in percent, 50 to 200 (initial: 100).
    pub font_stretch: Option<f32>,
    /// `color` (initial: opaque black).
    pub color: Option<Rgba>,
    /// `line-height` (initial: normal).
    pub line_height: Option<LineHeight>,
    /// `letter-spacing`, added after each grapheme cluster but a line's last (initial: 0, CSS's `normal`).
    pub letter_spacing: Option<Length>,
    /// `text-decoration-line` (not inherited; initial: none).
    pub text_decoration_line: Option<DecorationLine>,
    /// `text-decoration-color`, `None` meaning `currentcolor` (not inherited).
    pub text_decoration_color: Option<Rgba>,
    /// `text-decoration-style` (not inherited; initial: solid).
    pub text_decoration_style: Option<DecorationStyle>,
    /// `text-decoration-thickness` (not inherited; initial: auto).
    pub text_decoration_thickness: Option<DecorationThickness>,
}

impl Style {
    /// A style with every field unset (all inherited).
    pub fn new() -> Style {
        Style::default()
    }

    /// Sets `font-family` from CSS's syntax ([`Family::parse_list`]).
    pub fn family(mut self, css: &str) -> Style {
        self.font_family = Some(Family::parse_list(css));
        self
    }

    /// Sets `font-family` to a list.
    pub fn families(mut self, list: Vec<Family>) -> Style {
        self.font_family = Some(list);
        self
    }

    /// Sets `font-size` in pixels.
    pub fn size_px(mut self, px: f32) -> Style {
        self.font_size = Some(FontSize::Px(px));
        self
    }

    /// Sets `font-size` relative to the parent's.
    pub fn size_em(mut self, em: f32) -> Style {
        self.font_size = Some(FontSize::Em(em));
        self
    }

    /// Sets `font-weight`.
    pub fn weight(mut self, w: FontWeight) -> Style {
        self.font_weight = Some(w);
        self
    }

    /// Sets `font-style`.
    pub fn style(mut self, s: FontStyle) -> Style {
        self.font_style = Some(s);
        self
    }

    /// Sets `font-stretch` (percent).
    pub fn stretch(mut self, percent: f32) -> Style {
        self.font_stretch = Some(percent);
        self
    }

    /// Sets `color`.
    pub fn color(mut self, c: Rgba) -> Style {
        self.color = Some(c);
        self
    }

    /// Sets `line-height`.
    pub fn line_height(mut self, h: LineHeight) -> Style {
        self.line_height = Some(h);
        self
    }

    /// Sets `letter-spacing`.
    pub fn letter_spacing(mut self, l: Length) -> Style {
        self.letter_spacing = Some(l);
        self
    }

    /// Sets `text-decoration-line`.
    pub fn decoration(mut self, line: DecorationLine) -> Style {
        self.text_decoration_line = Some(line);
        self
    }

    /// Sets `text-decoration-color`.
    pub fn decoration_color(mut self, c: Rgba) -> Style {
        self.text_decoration_color = Some(c);
        self
    }

    /// Sets `text-decoration-style`.
    pub fn decoration_style(mut self, s: DecorationStyle) -> Style {
        self.text_decoration_style = Some(s);
        self
    }

    /// Sets `text-decoration-thickness`.
    pub fn decoration_thickness(mut self, t: DecorationThickness) -> Style {
        self.text_decoration_thickness = Some(t);
        self
    }

    /// This style's computed values inside `parent` (see the [module](super)'s "Styles").
    pub fn compute(&self, parent: &Computed) -> Computed {
        let size = match self.font_size {
            Some(FontSize::Px(v)) => clamp_size(v, parent.font_size),
            Some(FontSize::Em(v)) => clamp_size(v * parent.font_size, parent.font_size),
            None => parent.font_size,
        };
        let weight = match self.font_weight {
            Some(FontWeight::Absolute(w)) => clamp_weight(w),
            Some(FontWeight::Bolder) => bolder(parent.font_weight),
            Some(FontWeight::Lighter) => lighter(parent.font_weight),
            None => parent.font_weight,
        };
        let style = match self.font_style {
            Some(FontStyle::Oblique(a)) => FontStyle::Oblique(if a.is_finite() { a.clamp(-90.0, 90.0) } else { 14.0 }),
            Some(s) => s,
            None => parent.font_style,
        };
        let stretch = match self.font_stretch {
            Some(s) if s.is_finite() => s.clamp(50.0, 200.0),
            Some(_) => 100.0,
            None => parent.font_stretch,
        };
        let color = self.color.map_or(parent.color, clamp_rgba);
        let line_height = match self.line_height {
            Some(LineHeight::Normal) => ComputedLineHeight::Normal,
            Some(LineHeight::Number(n)) if n.is_finite() => ComputedLineHeight::Number(n.clamp(0.0, MAX_FACTOR)),
            Some(LineHeight::Number(_)) => ComputedLineHeight::Normal,
            Some(LineHeight::Length(l)) => ComputedLineHeight::Px(l.px(size).max(0.0)),
            None => parent.line_height,
        };
        let letter_spacing = self.letter_spacing.map_or(parent.letter_spacing, |l| l.px(size));
        let font_family = match &self.font_family {
            Some(list) => list.as_slice().into(),
            None => parent.font_family.clone(),
        };
        let mut decorations = parent.decorations.clone();
        if let Some(line) = self.text_decoration_line.filter(|l| !l.is_none()) {
            let thickness = match self.text_decoration_thickness.unwrap_or_default() {
                DecorationThickness::Auto => ComputedThickness::Auto,
                DecorationThickness::FromFont => ComputedThickness::FromFont,
                DecorationThickness::Length(l) => ComputedThickness::Px(l.px(size).max(0.0)),
            };
            let mut list = decorations.to_vec();
            list.push(Decoration {
                line,
                color: self.text_decoration_color.map_or(color, clamp_rgba),
                style: self.text_decoration_style.unwrap_or_default(),
                thickness,
                font_size: size,
                font_family: font_family.clone(),
                font_weight: weight,
                font_style: style,
                font_stretch: stretch,
            });
            decorations = list.into();
        }
        Computed {
            font_family,
            font_size: size,
            font_weight: weight,
            font_style: style,
            font_stretch: stretch,
            color,
            line_height,
            letter_spacing,
            decorations,
        }
    }
}

/// The largest font size, in pixels.
pub(crate) const MAX_SIZE: f32 = 4096.0;
/// The largest length (letter spacing, decoration thickness, line height), in pixels.
const MAX_LENGTH: f32 = 65_536.0;
/// The largest line height factor.
const MAX_FACTOR: f32 = 64.0;

fn clamp_size(v: f32, parent: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_SIZE)
    } else {
        parent
    }
}

pub(super) fn clamp_weight(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(1.0, 1000.0)
    } else {
        400.0
    }
}

fn clamp_rgba(c: Rgba) -> Rgba {
    c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
}

/// `bolder` (CSS Fonts 4's table).
pub(super) fn bolder(w: f32) -> f32 {
    if w < 350.0 {
        400.0
    } else if w < 550.0 {
        700.0
    } else if w < 900.0 {
        900.0
    } else {
        w
    }
}

/// `lighter` (CSS Fonts 4's table).
pub(super) fn lighter(w: f32) -> f32 {
    if w < 100.0 {
        w
    } else if w < 550.0 {
        100.0
    } else if w < 750.0 {
        400.0
    } else {
        700.0
    }
}

/// `line-height`'s computed value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ComputedLineHeight {
    /// From the fonts.
    Normal,
    /// A factor of each element's font size.
    Number(f32),
    /// Pixels.
    Px(f32),
}

/// `text-decoration-thickness`'s computed value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ComputedThickness {
    /// The font's, else a sixteenth of the decorating span's font size.
    Auto,
    /// The font's, else as `Auto`.
    FromFont,
    /// Pixels.
    Px(f32),
}

/// One decoration a span draws across its text (and everything inside it). Its lines are placed by the decorating
/// span's primary face (the first face its font properties match), at its font size.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Decoration {
    /// The lines.
    pub line: DecorationLine,
    /// The colour (the span's `color` where `text-decoration-color` was unset).
    pub color: Rgba,
    /// The style.
    pub style: DecorationStyle,
    /// The thickness.
    pub thickness: ComputedThickness,
    /// The decorating span's font size, which `Auto` thickness and the line positions follow.
    pub font_size: f32,
    /// The decorating span's family list (for its primary face).
    pub font_family: Arc<[Family]>,
    /// The decorating span's weight.
    pub font_weight: f32,
    /// The decorating span's style.
    pub font_style: FontStyle,
    /// The decorating span's stretch.
    pub font_stretch: f32,
}

/// A style's computed values: every property resolved, with the decorations of the span and the spans around it
/// (outermost first). [`Computed::default`] is CSS's initial values, the root's parent.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Computed {
    /// The family list.
    pub font_family: Arc<[Family]>,
    /// The font size in pixels, 0 to 4096.
    pub font_size: f32,
    /// The weight, 1 to 1000.
    pub font_weight: f32,
    /// The style (an oblique angle clamped to −90 to 90).
    pub font_style: FontStyle,
    /// The stretch in percent, 50 to 200.
    pub font_stretch: f32,
    /// The colour.
    pub color: Rgba,
    /// The line height.
    pub line_height: ComputedLineHeight,
    /// The letter spacing in pixels.
    pub letter_spacing: f32,
    /// The decorations drawn across this text.
    pub decorations: Arc<[Decoration]>,
}

impl Default for Computed {
    fn default() -> Computed {
        Computed {
            font_family: Arc::from([Family::Generic(Generic::SansSerif)]),
            font_size: 16.0,
            font_weight: 400.0,
            font_style: FontStyle::Normal,
            font_stretch: 100.0,
            color: [0.0, 0.0, 0.0, 1.0],
            line_height: ComputedLineHeight::Normal,
            letter_spacing: 0.0,
            decorations: Arc::from([]),
        }
    }
}

/// What went wrong building rich text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextError {
    message: String,
}

impl TextError {
    pub(crate) fn new(message: impl Into<String>) -> TextError {
        TextError { message: message.into() }
    }

    /// What went wrong.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TextError {}

/// A span of rich text: a byte range of the text, its style and its tag.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Span {
    /// The bytes it covers (on character boundaries).
    pub range: Range<usize>,
    /// Its style.
    pub style: Style,
    /// A number of the program's own that layout ignores and hit testing reports ([`Layout::span_at`](
    /// super::Layout::span_at); 0.36): a link's target in a table the program keeps, say. 0 for none.
    pub tag: u64,
}

#[cfg(feature = "html")]
impl Span {
    pub(crate) fn new(range: Range<usize>, style: Style, tag: u64) -> Span {
        Span { range, style, tag }
    }
}

/// A tagged span found by hit testing ([`RichText::tagged_span_at`], [`Layout::span_at`](super::Layout::span_at)):
/// its tag and the whole of its range.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TaggedSpan {
    /// The span's tag (never 0).
    pub tag: u64,
    /// The bytes the span covers.
    pub range: Range<usize>,
}

/// The innermost of `spans` with a tag whose range holds byte `at` (`start <= at < end`): the shortest, and of
/// equal ones the last (the innermost, as spans nest).
pub(crate) fn innermost_tagged<'a>(spans: impl Iterator<Item = &'a TaggedSpan>, at: usize) -> Option<TaggedSpan> {
    let mut best: Option<&TaggedSpan> = None;
    for s in spans.filter(|s| s.range.start <= at && at < s.range.end) {
        if best.is_none_or(|b| s.range.len() <= b.range.len()) {
            best = Some(s);
        }
    }
    best.cloned()
}

/// Text with styles: a root style for the whole text and spans that nest, as elements do in HTML (see the
/// [module](super)'s "Styles").
///
/// ```
/// use brightkiln::text::{FontWeight, RichText, Style};
///
/// let mut t = RichText::new("Hello, bold world", Style::new().size_px(20.0));
/// t.push_span(7..17, Style::new().weight(FontWeight::bold())).unwrap();
/// t.push_span(12..17, Style::new().color([0.8, 0.1, 0.1, 1.0])).unwrap(); // inside the bold span
/// assert!(t.push_span(3..9, Style::new()).is_err()); // crosses the bold span's start
/// let runs = t.style_runs();
/// assert_eq!(runs.len(), 3);
/// assert_eq!((runs[2].range.clone(), runs[2].style.font_weight, runs[2].style.color[0]), (12..17, 700.0, 0.8));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichText {
    text: String,
    root: Style,
    spans: Vec<Span>,
}

/// A piece of text with one computed style ([`RichText::style_runs`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct StyleRun {
    /// The bytes it covers.
    pub range: Range<usize>,
    /// Its computed style (runs of the same span share it).
    pub style: Arc<Computed>,
}

impl RichText {
    /// Text with a root style and no spans.
    pub fn new(text: &str, root: Style) -> RichText {
        RichText { text: text.to_string(), root, spans: Vec::new() }
    }

    /// Text with spans that are known to nest, those around others first.
    #[cfg(feature = "html")]
    pub(crate) fn from_parts(text: String, root: Style, spans: Vec<Span>) -> RichText {
        RichText { text, root, spans }
    }

    /// Text with the root's style alone, its fields unset (CSS's initial values).
    pub fn plain(text: &str) -> RichText {
        RichText::new(text, Style::new())
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The root style.
    pub fn root(&self) -> &Style {
        &self.root
    }

    /// The spans, in the order pushed.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Adds a span. Its range must lie in the text, on character boundaries, and nest with every span already
    /// there: either apart from it, or inside it, or around it. A span with the same range as one already there is
    /// inside it (it overrides it). Empty ranges are allowed and style nothing.
    pub fn push_span(&mut self, range: Range<usize>, style: Style) -> Result<(), TextError> {
        self.push_tagged_span(range, style, 0)
    }

    /// Adds a span with a tag ([`Span::tag`]; 0 for none), as [`RichText::push_span`] adds one (0.36). Layout
    /// ignores the tag, and hit testing reports the innermost tagged span at a point ([`Layout::span_at`](
    /// super::Layout::span_at)): links, for the UI and for web documents. A tag with an empty style tags text
    /// without styling it.
    ///
    /// ```
    /// use brightkiln::text::{Affinity, FontSet, LayoutOptions, RichText, Style};
    ///
    /// let mut t = RichText::new("see the guide", Style::new().size_px(10.0));
    /// t.push_tagged_span(8..13, Style::new(), 7).unwrap();
    /// assert_eq!(t.tagged_span_at(9).map(|s| (s.tag, s.range)), Some((7, 8..13)));
    /// assert_eq!(t.tagged_span_at(2), None);
    /// let l = FontSet::new().layout(&t, &LayoutOptions::new());
    /// let x = l.caret(10, Affinity::Downstream).x + 0.5; // inside "guide"
    /// assert_eq!(l.span_at(x, 5.0).map(|s| s.tag), Some(7));
    /// assert_eq!(l.span_at(1.0, 5.0), None);
    /// ```
    pub fn push_tagged_span(&mut self, range: Range<usize>, style: Style, tag: u64) -> Result<(), TextError> {
        let t = &self.text;
        if range.start > range.end || range.end > t.len() {
            return Err(TextError::new("a span's range lies outside the text"));
        }
        if !t.is_char_boundary(range.start) || !t.is_char_boundary(range.end) {
            return Err(TextError::new("a span's range does not start and end on character boundaries"));
        }
        for s in &self.spans {
            let r = &s.range;
            let apart = range.end <= r.start || r.end <= range.start;
            let inside = r.start <= range.start && range.end <= r.end;
            let around = range.start <= r.start && r.end <= range.end;
            if !(apart || inside || around) {
                return Err(TextError::new("a span crosses another span's edge (spans must nest)"));
            }
        }
        self.spans.push(Span { range, style, tag });
        Ok(())
    }

    /// The innermost tagged span holding byte `at` (`start <= at < end`; of nested ones the innermost), if any.
    pub fn tagged_span_at(&self, at: usize) -> Option<TaggedSpan> {
        innermost_tagged(self.tagged_spans().iter(), at)
    }

    /// The tagged spans that are not empty, in the order pushed.
    pub fn tagged_spans(&self) -> Vec<TaggedSpan> {
        self.spans
            .iter()
            .filter(|s| s.tag != 0 && !s.range.is_empty())
            .map(|s| TaggedSpan { tag: s.tag, range: s.range.clone() })
            .collect()
    }

    /// Replaces the root style.
    pub fn set_root(&mut self, root: Style) {
        self.root = root;
    }

    /// Replaces the bytes of `range` with `text`, carrying the spans along as a rich-text editor does: spans after
    /// the range move with the text, and a span's edges inside the range or at its start go to the end of the new
    /// text (a start at the text's very start stays there), so text typed where a span ends joins that span (at
    /// the text's start, the span starting there); spans left empty are dropped. Spans keep nesting.
    /// Fails, changing nothing, for a range outside the text or not on character boundaries.
    ///
    /// ```
    /// use brightkiln::text::{FontWeight, RichText, Style};
    ///
    /// let mut t = RichText::plain("one two");
    /// t.push_span(0..3, Style::new().weight(FontWeight::bold())).unwrap();
    /// t.replace_range(3..3, "ly").unwrap(); // typed at the bold span's end
    /// assert_eq!((t.text(), t.spans()[0].range.clone()), ("onely two", 0..5));
    /// t.replace_range(0..5, "").unwrap(); // the bold text deleted
    /// assert!(t.spans().is_empty());
    /// ```
    pub fn replace_range(&mut self, range: Range<usize>, text: &str) -> Result<(), TextError> {
        let t = &self.text;
        if range.start > range.end || range.end > t.len() {
            return Err(TextError::new("the range lies outside the text"));
        }
        if !t.is_char_boundary(range.start) || !t.is_char_boundary(range.end) {
            return Err(TextError::new("the range does not start and end on character boundaries"));
        }
        let (a, b, n) = (range.start, range.end, text.len());
        let after = |x: usize| x - (b - a) + n;
        let start = |x: usize| {
            if x < a || (x == a && a == 0) {
                x
            } else if x <= b {
                a + n
            } else {
                after(x)
            }
        };
        let end = |x: usize| {
            if x < a {
                x
            } else if x <= b {
                a + n
            } else {
                after(x)
            }
        };
        self.text.replace_range(range, text);
        let spans = std::mem::take(&mut self.spans);
        self.spans = spans
            .into_iter()
            .filter_map(|s| {
                let r = start(s.range.start)..end(s.range.end);
                (!r.is_empty()).then_some(Span { range: r, style: s.style, tag: s.tag })
            })
            .collect();
        Ok(())
    }

    /// The text cut into pieces of one computed style each, in order, covering the whole text (one empty run for
    /// empty text).
    pub fn style_runs(&self) -> Vec<StyleRun> {
        let root = Arc::new(self.root.compute(&Computed::default()));
        // Spans as a tree: sorted by start, longer (outer) first, then by the order pushed (later is inner).
        let mut order: Vec<usize> = (0..self.spans.len()).filter(|&i| !self.spans[i].range.is_empty()).collect();
        order.sort_by(|&a, &b| {
            let (ra, rb) = (&self.spans[a].range, &self.spans[b].range);
            ra.start.cmp(&rb.start).then(rb.end.cmp(&ra.end)).then(a.cmp(&b))
        });
        let mut out: Vec<StyleRun> = Vec::new();
        let mut push = |range: Range<usize>, style: &Arc<Computed>| {
            if range.is_empty() {
                return;
            }
            if let Some(last) = out.last_mut() {
                if Arc::ptr_eq(&last.style, style) && last.range.end == range.start {
                    last.range.end = range.end;
                    return;
                }
            }
            out.push(StyleRun { range, style: style.clone() });
        };
        // The open spans: (end, computed style).
        let mut stack: Vec<(usize, Arc<Computed>)> = vec![(self.text.len(), root.clone())];
        let mut at = 0usize;
        for &i in &order {
            let r = &self.spans[i].range;
            // Close the spans that end before this one starts.
            while let Some(&(end, _)) = stack.last() {
                if end > r.start || stack.len() == 1 {
                    break;
                }
                let (_, style) = stack.pop().unwrap_or((end, root.clone()));
                push(at..end, &style);
                at = end;
            }
            let parent = stack.last().map_or(root.clone(), |s| s.1.clone());
            push(at..r.start, &parent);
            at = r.start;
            stack.push((r.end, Arc::new(self.spans[i].style.compute(&parent))));
        }
        while let Some((end, style)) = stack.pop() {
            push(at..end, &style);
            at = at.max(end);
        }
        if out.is_empty() {
            out.push(StyleRun { range: 0..0, style: root });
        }
        out
    }
}
