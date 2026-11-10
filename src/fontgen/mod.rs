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
//! Then each glyph starts with `glyph C ADVANCE`, where `C` is one character or `U+XXXX` (hex, up to `U+FFFE`), and
//! is followed by shapes. Coordinates are font units, y up, baseline 0. Strokes are centred on the given lines and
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
//!             glyph U+0020 250\n";
//! let source = FontSource::parse(text).unwrap();
//! let ttf = source.to_ttf().unwrap();
//! let mut font = Font::from_bytes(&ttf).unwrap();
//! let (w, _) = font.measure("lo", 100.0);
//! assert_eq!(w, 86); // (260 + 600) / 1000 * 100
//! ```

mod source;
#[cfg(test)]
mod tests;
mod ttf;

pub use source::{FontSource, FontSourceError, Shape, SourceGlyph};
pub use ttf::build_ttf;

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

/// One glyph for [`build_ttf`]: the character it draws, its advance width and its outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// The character it draws.
    pub ch: char,
    /// How far the pen moves after it, in font units.
    pub advance: u16,
    /// Its outlines.
    pub contours: Vec<Contour>,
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
