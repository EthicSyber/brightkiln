//! Build TrueType fonts in-house: glyph outlines in, a `.ttf` file out.
//!
//! brightkiln's built-in font, **bk_sans**, is made with this module from `assets/fonts/bk_sans.glyphs` and loaded
//! with [`Font::builtin`](crate::Font::builtin). Apps and tools can make their own fonts the same way.
//!
//! There are two levels:
//!
//! - [`build_ttf`] writes a TrueType file from [`FontInfo`] (names and metrics) and [`Glyph`]s, each a list of
//!   [`Contour`]s of quadratic [`Point`]s in font units (y up, baseline at 0).
//! - [`FontSource`] reads the **glyph text format** and turns its strokes into outlines, so a monoline font can be
//!   drawn with lines and arcs instead of hand-made contours.
//!
//! # The glyph text format
//!
//! The first line is `brightkiln font 1`. Blank lines and lines starting with `#` are ignored. Header lines come
//! before the first glyph, each optional:
//!
//! | Line | Meaning | Default |
//! |------|---------|---------|
//! | `family NAME` | family name (printable ASCII, no spaces at the ends) | `Untitled` |
//! | `units N` | units per em, 16 to 16384 | 1000 |
//! | `ascent N` / `descent N` | line extents above / below the baseline (both positive) | 800 / 200 |
//! | `line_gap N` | extra space between lines | 0 |
//! | `cap_height N` / `x_height N` | heights of capitals and of lowercase letters | 700 / 500 |
//! | `stroke N` | default stroke width | 80 |
//! | `copyright TEXT` / `license TEXT` | stored in the font's name table | empty |
//!
//! Then each glyph starts with `glyph C ADVANCE`, where `C` is one character or `U+XXXX` (hex, up to `U+FFFE`), or a
//! name starting with `.` (`.acute.cap`) for a glyph without a character that other glyphs place; it is followed by
//! shapes, anchors and uses. Coordinates are font units, y up, baseline 0. Strokes are centred on the given lines and
//! end with flat (butt) caps exactly at their end points; corners of a polyline get mitred joins (bevelled when
//! sharper than about 60 degrees). Shapes may overlap: the font is filled with the nonzero rule, so overlaps simply
//! join.
//!
//! | Line | Shape |
//! |------|-------|
//! | `width W` | stroke width for the rest of this glyph |
//! | `line X Y X Y ...` | open polyline, 2 or more points |
//! | `loop X Y X Y ...` | closed polyline, 3 or more points |
//! | `arc CX CY RX RY START SWEEP` | elliptical arc of the centre line; angles in degrees, 0 pointing right and 90 pointing down, growing clockwise as seen (as `blit_ex`); a negative sweep runs anticlockwise; at most 360 |
//! | `ring CX CY RX RY` | whole ellipse of the centre line (a stroke with a hole) |
//! | `dot CX CY R` | filled circle |
//! | `fill X Y X Y ...` | filled polygon, 3 or more points |
//!
//! A glyph can also place other glyphs (composites):
//!
//! | Line | Meaning |
//! |------|---------|
//! | `anchor NAME X Y` | a named point (1 to 32 letters, digits or `_`) other glyphs are placed by |
//! | `use G` | draw glyph `G` (a character, `U+XXXX` or a `.name`) as part of this one, where it is |
//! | `use G DX DY` | moved by `DX`, `DY` |
//! | `use G DX DY S` / `use G DX DY SX SY` | scaled about the origin first (from −2 up to 2, not 0; negative mirrors), then moved |
//! | `use G NAME [DX DY]` | placed so its anchor `_NAME` lands on anchor `NAME` of the glyph the first `use` placed, then moved |
//!
//! A glyph's anchors are its own `anchor` lines, else those of the glyph its first `use` places (moved with it), else
//! two defaults wherever it has ink: `top`, above the middle of its ink at the x height (when its ink reaches no more
//! than 60 units above it), at the cap height (likewise) or at its ink's top; and `bottom`, at the baseline under the
//! same middle. A mark (an accent, say) declares `_top` or `_bottom` where it attaches. So `glyph é 570`, `use e`,
//! `use U+0301 top` puts the acute over the e. Uses may name glyphs defined later; a glyph that places itself through
//! other glyphs (a cycle), uses nested more than 8 deep, or a name or anchor that does not exist fail with the line of
//! the `use`. A glyph made of uses alone is stored as a TrueType composite glyph (small, and drawn as its parts);
//! one mixing uses and shapes, or with a mirrored use, is stored flattened (see [`build_ttf`]).
//!
//! Arcs become quadratic curves of at most 45 degrees each, which stay within a fraction of a unit of the true
//! ellipse at font sizes. The same source always builds the same bytes.
//!
//! ```
//! use brightkiln::fontgen::FontSource;
//! use brightkiln::Font;
//!
//! let text = "brightkiln font 1\nfamily Tiny\nstroke 90\n\
//!             glyph o 600\nring 300 250 200 220\n\
//!             glyph l 260\nline 130 0 130 740\n\
//!             glyph U+0020 250\n\
//!             glyph U+00F6 600\nuse o\nuse .dots top\n\
//!             glyph .dots 0\nanchor _top 0 500\ndot -100 640 50\ndot 100 640 50\n";
//! let source = FontSource::parse(text).unwrap();
//! let ttf = source.to_ttf().unwrap();
//! let mut font = Font::from_bytes(&ttf).unwrap();
//! let (w, _) = font.measure("lo", 100.0);
//! assert_eq!(w, 86); // (260 + 600) / 1000 * 100
//! // ö: the dots' `_top` (0, 500) onto o's default `top` (300, 500): moved by 300 across.
//! assert_eq!(source.glyphs[3].uses[1].dx, 300);
//! assert_eq!(font.measure("\u{f6}", 100.0).0, 60);
//! ```

mod source;
#[cfg(test)]
mod tests;
mod ttf;

pub use source::{FontSource, FontSourceError, Shape, SourceGlyph, Use};
pub use ttf::{build_ttf, flatten};

/// One outline point in font units (y up). Off-curve points are quadratic control points; two off-curve points in a
/// row imply an on-curve point halfway between them, as TrueType defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    /// Across, in font units.
    pub x: i16,
    /// Up, in font units.
    pub y: i16,
    /// On the outline (true) or a control point (false).
    pub on_curve: bool,
}

/// A closed outline. Filled outlines run clockwise and holes anticlockwise (TrueType's convention, y up).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Contour {
    /// The points of one closed outline.
    pub points: Vec<Point>,
}

/// One glyph for [`build_ttf`]: the character it draws (if any), its advance width and its outline, made of contours
/// of its own and of other glyphs placed as components.
///
/// A glyph without a character is reached only as another glyph's component (the capital forms of accents, say).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glyph {
    /// The character it draws; `None` for a glyph only used as a component.
    pub ch: Option<char>,
    /// How far the pen moves after it, in font units.
    pub advance: u16,
    /// Its own outlines.
    pub contours: Vec<Contour>,
    /// Other glyphs drawn as part of it.
    pub components: Vec<Component>,
}

/// Another glyph drawn as part of a [`Glyph`]: scaled (or mirrored) about the origin, then moved.
///
/// A point `(x, y)` of the component's glyph lands at `(x · sx + dx, y · sy + dy)`. Scales are stored as TrueType
/// stores them (in steps of 1/16384, from −2 up to but not including 2) and applied as TrueType readers apply them,
/// each product rounded to a whole unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Component {
    /// The glyph placed: its index in the slice given to [`build_ttf`].
    pub glyph: usize,
    /// Moved across, in font units.
    pub dx: i16,
    /// Moved up, in font units.
    pub dy: i16,
    /// Scale across; negative mirrors.
    pub sx: f32,
    /// Scale up; negative mirrors.
    pub sy: f32,
}

impl Component {
    /// The glyph at `glyph` moved by `(dx, dy)`, unscaled.
    pub fn at(glyph: usize, dx: i16, dy: i16) -> Component {
        Component { glyph, dx, dy, sx: 1.0, sy: 1.0 }
    }
}

/// Names and metrics of a font. All lengths are font units.
///
/// ```
/// let info = brightkiln::fontgen::FontInfo::default();
/// assert_eq!((info.units_per_em, info.ascent, info.descent), (1000, 800, 200));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontInfo {
    /// Family name: printable ASCII, 1 to 63 characters, no spaces at the ends.
    pub family: String,
    /// Units per em, 16 to 16384.
    pub units_per_em: u16,
    /// Line extent above the baseline (positive).
    pub ascent: i16,
    /// Line extent below the baseline (positive).
    pub descent: i16,
    /// Extra space between lines.
    pub line_gap: i16,
    /// Height of capital letters.
    pub cap_height: i16,
    /// Height of lowercase letters such as x.
    pub x_height: i16,
    /// Copyright notice (may be empty).
    pub copyright: String,
    /// License notice (may be empty).
    pub license: String,
}

impl Default for FontInfo {
    fn default() -> Self {
        Self {
            family: "Untitled".to_string(),
            units_per_em: 1000,
            ascent: 800,
            descent: 200,
            line_gap: 0,
            cap_height: 700,
            x_height: 500,
            copyright: String::new(),
            license: String::new(),
        }
    }
}
