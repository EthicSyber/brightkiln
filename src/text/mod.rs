#![forbid(unsafe_code)]
//! Text: rich text styled as CSS styles it, shaped with a set of fonts, and UI text drawn onto surfaces.
//!
//! - [`Font`]: one TrueType/OpenType face drawing plain text onto [`Surface`]s, for the UI (see "UI text").
//! - [`Style`] and [`RichText`]: the style model, one field per CSS property, and text with nested styled spans.
//! - [`FontSet`]: faces grouped into families, matched as CSS matches them, with fallback per grapheme cluster,
//!   synthesized oblique and bold, and [`FontSet::shape`], which cuts rich text into kerned runs of glyphs
//!   ([`Shaped`]).
//!
//! - [`Layout`] ([`FontSet::layout`]): shaped text broken into lines, aligned, with line boxes, decorations'
//!   geometry and hit testing by grapheme cluster (see "Lines"), drawn onto surfaces ([`Layout::draw`]) and GPU
//!   canvases (`Canvas::draw_layout`, with the `gpu` feature).
//!
//! ```
//! use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
//! use brightkiln::{Color, Surface};
//!
//! let fonts = FontSet::new(); // holds bk_sans, the built-in font
//! let mut rich = RichText::new("Hello, bold world", Style::from_css("font-size: 20px; color: #203040").unwrap());
//! rich.push_span(7..11, Style::from_css("font-weight: bold").unwrap()).unwrap();
//! let layout = fonts.layout(&rich, &LayoutOptions::new().width(110.0));
//! assert_eq!(layout.lines().len(), 2); // wrapped after "bold "
//!
//! let mut page = Surface::new(120, 60);
//! page.fill(Color::new(255, 255, 255, 255));
//! layout.draw(&fonts, &mut page, 4, 4);
//! ```
//!
//! Right-to-left text is laid out left to right in the order it is stored until bidi reordering comes (with
//! shaping, in Type III).
//!
//! # Styles
//!
//! A [`Style`] has one optional field per property: `font-family` (a list of names and [`Generic`] families),
//! `font-size`, `font-weight`, `font-style`, `font-stretch`, `color`, `line-height`, `letter-spacing` and
//! `text-decoration`'s line, colour, style and thickness. [`RichText`] holds a root style and spans that nest (a
//! tree, as elements in HTML). Each span's values are computed inside its parent's ([`Style::compute`]):
//!
//! | Property | Initial value | Unset |
//! |---|---|---|
//! | `font-family` | `sans-serif` (bk_sans) | inherited |
//! | `font-size` | 16 px (`medium`); `Em` is a factor of the parent's | inherited |
//! | `font-weight` | 400; `bolder` / `lighter` by CSS Fonts 4's table | inherited |
//! | `font-style` | normal | inherited |
//! | `font-stretch` | 100 % (50 to 200) | inherited |
//! | `color` | opaque black | inherited |
//! | `line-height` | normal; a number inherits as a factor, a length as pixels | inherited |
//! | `letter-spacing` | 0; an `Em` is the span's own font size | inherited (as pixels) |
//! | `text-decoration-*` | none, `currentcolor`, solid, auto | not inherited |
//!
//! Decorations are not inherited, as in CSS: a span with decoration lines draws them, in its own colour, style
//! and thickness, across all of its text, spans inside it included; a span inside another decorated one adds its
//! own. Values out of range are clamped (sizes 0 to 4096 px, weights 1 to 1000, oblique angles −90° to 90°);
//! values that are not numbers fall back to the parent's (or the initial value).
//!
//! # Font sets
//!
//! A [`FontSet`] starts with bk_sans (family `bk_sans`); faces are added from bytes or as [`Face`]s, under
//! their own family names or names of one's own. A style's families are tried in order: named families as the set
//! names them (ASCII case-insensitively), generic families as the set maps them (`sans-serif`, `system-ui` and
//! `ui-sans-serif` give bk_sans, the others the set's default family, bk_sans until changed, until
//! [`FontSet::set_generic`] says otherwise), then the set's fallback families ([`FontSet::push_fallback`]), then
//! bk_sans. In each family one face is matched by CSS Fonts 4's rules: by stretch (at or below 100 % the nearest
//! narrower first, then the nearest wider; above 100 % the other way round), then by style (italic tries
//! italic, oblique, normal; oblique tries oblique, italic, normal; normal tries normal, oblique, italic), then
//! by weight (400 to 500: the lightest from the weight asked to 500, then the heaviest lighter one, then the
//! lightest above 500; below 400 lighter first, then heavier; above 500 heavier first, then lighter).
//!
//! Each grapheme cluster takes the first of those faces that has a glyph for every code point of it (joiners,
//! variation selectors and other default ignorable code points need none), else the first with its first code
//! point. A cluster no face has is drawn with the first family's `.notdef` glyph (glyph 0), or bk_sans's when that
//! one draws nothing.
//!
//! Synthesized styles ([`Synthesis`]), when the face matched lacks them: an oblique, for italic or oblique asked
//! of an upright face, shears outlines about the baseline by 14° (CSS's default oblique angle) or the oblique
//! angle asked, advances unchanged; a bold, for a weight of 600 or more where the face matched is 500 or lighter,
//! moves every edge outwards by an em over 48 (strokes and advances grow by an em over 24), as FreeType's
//! `FT_GlyphSlot_Embolden` does. Bold is applied before the shear.
//!
//! # Lines
//!
//! [`FontSet::layout`] lays rich text out as CSS lays out a block of inline text with `white-space: pre-wrap`
//! and `overflow-wrap: anywhere`, in [`LayoutOptions`]' width (none: no wrapping):
//!
//! - White space is kept. `\n` and the other mandatory breaks (CR, CR LF, NEL, VT, FF, U+2028, U+2029) end lines;
//!   text ending in one has an empty last line (as a text editor shows it). Tabs move the pen to the next stop,
//!   every `tab_size` (8) times the root style's space (its primary face's, with the root's letter spacing),
//!   counted from the line's start; a stop less than half the root's `0` away is passed for the next.
//! - Lines wrap at [`line_breaks`](crate::unicode::line_breaks)' opportunities that are grapheme cluster
//!   boundaries, as many clusters on each line as fit. Where not even the first piece of a line fits, it is cut
//!   after the last grapheme cluster that fits, one at least.
//! - Spaces, tabs and other space separators (not the no-break ones) at a line's end hang: they do not count when
//!   fitting the line nor when aligning it. Before a mandatory break (or the end) they hang only where they do not
//!   fit.
//! - Letter spacing goes between clusters, not after a line's last one (the last that does not hang). Kerning
//!   between the last cluster of a line and the first of the next is taken back.
//! - [`Align`]: start (left), end (right), center, or justify, which adds the room left on a wrapped line to its
//!   word separators (U+0020, U+00A0, U+1361, U+10100, U+10101, U+1039F, U+1091F), or between its grapheme
//!   clusters when it has none; the last line and lines ending in a mandatory break stay at the start. A line
//!   too long for the width starts at the start. Without a width, the layout is as wide as its widest line and
//!   lines align in that.
//!
//! Line boxes follow CSS's inline model: each style piece on a line takes its ascent and descent plus half its
//! leading above and below. With `line-height: normal` that is the largest over its primary face (the first its
//! families match) and every face its glyphs use, each with its own line gap as leading; with a number or a length
//! L it is the primary face's ascent A and descent D, with (L − A − D) / 2 above and below. The line box holds
//! those and the root style's strut (the same for the root style, on every line), lines stacking without gaps.
//! Line heights are never negative. Ascents, descents and line gaps are the faces' [`line_metrics`].
//!
//! Decorations ([`Layout::decorations`]) run across the text of the span that sets them, continuous along each
//! line (hanging white space left out), placed by that span's primary face at its font size: the underline's top
//! at the `post` underline position (else a tenth of an em below the baseline); the overline's top at the
//! ascent; the line-through's top at the `OS/2` strikeout position, else centred on half the x-height (`OS/2`'s,
//! else the top of the face's `x`, else half an em). Thickness `auto` and `from-font` take the `post` underline
//! thickness (the line-through the `OS/2` strikeout size first), else an em over 16. The styles around a stroke
//! of thickness t: `double` adds a second stroke t past the first (below an underline, above an overline, and for
//! a line-through the pair sits t above and below where one would be); `dotted` is round dots t across every 2t;
//! `dashed` dashes 3t long with 2t gaps; `wavy` a wave of period 6t and height 3t centred on the stroke.
//!
//! Hit testing goes by grapheme cluster: [`Layout::offset_at`] finds the line by y and the nearest cluster
//! boundary by x, [`Layout::caret`] gives a caret spanning the line box ([`Affinity`] deciding whether a wrap point
//! ends one line or starts the next), and [`Layout::selection_rects`] one rectangle per line, covering the
//! hanging white space and a mandatory break (a space wide) of a line the selection goes on past.
//!
//! Drawing ([`Layout::draw`], `Canvas::draw_layout`) puts underlines and overlines under the glyphs and
//! line-throughs over them. Glyphs are placed as UI text places them (pens to the nearest quarter pixel,
//! baselines to whole pixels) and drawn from the set's cache of glyph bitmaps (by face, glyph, size, quarter and
//! synthesis; shared by the set's clones; started over past 16 MB); glyphs above 512 px are drawn uncached, only
//! where they show. Decoration strokes are at least a pixel thick; solid, double and dashed ones are snapped to
//! whole pixels, dotted and wavy ones antialiased.
//!
//! [`line_metrics`]: crate::font::Face::line_metrics
//!
//! # UI text
//!
//! TrueType/OpenType text: glyphs read by brightkiln's font reader ([`font::Face`](crate::font::Face)) and drawn
//! by its coverage rasterizer ([`imaging::path`](crate::imaging::path)), with a per-font glyph cache. A [`Font`]
//! draws plain text with its own face at its own size; laid-out rich text ([`Layout`]) draws the same glyphs with
//! the same placement and rasterizer, so plain text in bk_sans looks the same either way.
//!
//! Layout (where each glyph goes) is done once, by `Font::layout`, and shared by the software renderer
//! (`Font::draw`) and the GPU renderer (`Canvas::draw_text`), so both put every glyph at the same pixel. Glyphs sit
//! at quarter-pixel horizontal positions: the pen (the sum of the advances) is rounded to the nearest quarter pixel
//! and each glyph is drawn at that quarter, so spacing follows the font's advances to a quarter pixel. Each line's
//! baseline is a whole pixel.

pub(crate) mod css;
pub(crate) mod flat;
#[doc(hidden)]
pub use flat::{check_same_look, flatten};
mod layout;
#[cfg(test)]
mod layout_tests;
mod raster;
#[cfg(test)]
mod rich_tests;
mod runs;
mod set;
mod style;

pub use layout::{
    Affinity, Align, DecorationKind, DecorationRect, Layout, LayoutOptions, Line, LineEnd, PositionedGlyph, TextRect,
};
pub use raster::{GlyphBitmap, GlyphPen};
pub use runs::{Shaped, ShapedGlyph, ShapedRun};
pub use set::{FaceId, FaceStyle, FontSet, Synthesis};
pub use style::{
    Computed, ComputedLineHeight, ComputedThickness, Decoration, DecorationLine, DecorationStyle, DecorationThickness,
    Family, FontSize, FontStyle, FontWeight, Generic, Length, LineHeight, Rgba, RichText, Span, Style, StyleRun,
    TaggedSpan, TextError,
};

use crate::font::{Face, GlyphId};
use crate::surface::{Color, Surface};
pub(crate) use raster::{painted, Glyph, Pen, INHERIT, MAX_CACHED_PX};
#[cfg(feature = "gpu")]
pub(crate) use raster::{path_coverage, DecorationShape, DrawItem};
use std::collections::HashMap;

/// A TrueType font that draws text onto surfaces (see [`Font::builtin`] for the built-in one).
pub struct Font {
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))] // only the GPU glyph atlas reads it
    id: u64,
    face: Face,
    cache: HashMap<GlyphKey, Glyph>,
    /// The bytes of the bitmaps in `cache`.
    cached: usize,
}

/// A glyph id, a pixel size's bits and a quarter-pixel offset (0 to 3).
type GlyphKey = (u16, u32, u8);

/// When the cached bitmaps of a font pass this many bytes, its cache starts over.
const CACHE_BYTES: usize = 16 << 20;

/// One visible glyph, positioned: its glyph id and quarter-pixel offset, its bitmap's top-left pixel and size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlacedGlyph {
    pub glyph: u16,
    pub quarter: u8,
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
}

const MAX_PX: f32 = 512.0;

fn clamp_px(px: f32) -> f32 {
    if px.is_finite() {
        px.clamp(1.0, MAX_PX)
    } else {
        16.0
    }
}

impl Font {
    /// Another `Font` over the same face (same id, so it shares GPU glyph atlases), with an empty cache: for handing a
    /// copy of a C font handle's font to something that keeps it.
    pub(crate) fn duplicate(&self) -> Font {
        Font { id: self.id, face: self.face.clone(), cache: HashMap::new(), cached: 0 }
    }

    /// Loads a font from the bytes of a TrueType or OpenType file (its first face), as
    /// [`font::Face::new`](crate::font::Face::new) reads it.
    pub fn from_bytes(data: &[u8]) -> Result<Self, TextError> {
        let face = Face::new(data.to_vec(), 0)
            .map_err(|e| TextError::new(format!("not a valid font file ({})", e.message())))?;
        Ok(Self { id: set::next_uid(), face, cache: HashMap::new(), cached: 0 })
    }

    /// brightkiln's built-in font, **bk_sans**: a monoline geometric sans covering ASCII, Latin-1, Latin
    /// Extended-A, monotonic Greek, Cyrillic and common punctuation, arrows and symbols (accented letters and shared
    /// shapes are composite glyphs), made in-house with [`fontgen`](crate::fontgen) from
    /// `assets/fonts/bk_sans.glyphs` and licensed like brightkiln (MIT OR
    /// Apache-2.0). Each call loads a fresh copy with its own glyph cache.
    ///
    /// ```
    /// let mut font = brightkiln::Font::builtin();
    /// let (w, h) = font.measure("Hello", 32.0);
    /// assert!(w > 0 && h > 0);
    /// ```
    pub fn builtin() -> Self {
        Self::from_bytes(Self::builtin_bytes()).expect("the built-in font is valid (checked by the tests)")
    }

    /// The built-in font's TrueType file, as [`builtin`](Self::builtin) loads it.
    ///
    /// ```
    /// assert_eq!(&brightkiln::Font::builtin_bytes()[..4], &[0, 1, 0, 0]);
    /// ```
    pub fn builtin_bytes() -> &'static [u8] {
        include_bytes!("../../assets/fonts/bk_sans.ttf")
    }

    /// The face it draws.
    pub(crate) fn face(&self) -> &Face {
        &self.face
    }

    /// Unique per loaded font; lets the GPU glyph atlas tell fonts apart.
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Pixels per font unit at `px`.
    fn scale(&self, px: f32) -> f32 {
        px / self.face.units_per_em() as f32
    }

    /// The glyph of `ch` (the missing glyph, 0, when the font has none) and its advance in pixels at `px`.
    fn char_glyph(&self, ch: char, px: f32) -> (u16, f32) {
        let g = self.face.glyph(ch).unwrap_or(GlyphId(0));
        (g.0, self.face.advance(g) as f32 * self.scale(px))
    }

    fn glyph(&mut self, g: u16, px: f32, quarter: u8) -> &Glyph {
        let key = (g, px.to_bits(), quarter);
        if !self.cache.contains_key(&key) {
            let glyph = self.rasterize(g, px, quarter);
            if self.cached + glyph.coverage.len() > CACHE_BYTES {
                self.cache.clear();
                self.cached = 0;
            }
            self.cached += glyph.coverage.len();
            self.cache.insert(key, glyph);
        }
        &self.cache[&key]
    }

    /// Draws glyph `g` at `px` with its pen `quarter / 4` pixel right of a whole pixel, on a baseline at y = 0. A
    /// glyph the reader cannot read, or with no outline, has no bitmap.
    fn rasterize(&self, g: u16, px: f32, quarter: u8) -> Glyph {
        raster::rasterize(self.face.outline(GlyphId(g)).ok(), self.scale(px), px, quarter, None)
    }

    /// The ascent in pixels at `px` (the baseline's distance below the top of the text `draw` draws).
    pub(crate) fn ascent(&self, px: f32) -> f32 {
        self.line_metrics(clamp_px(px)).0
    }

    /// (ascent, line height) in pixels at `px`.
    fn line_metrics(&self, px: f32) -> (f32, f32) {
        let (m, s) = (self.face.line_metrics(), self.scale(px));
        let ascent = m.ascent as f32 * s;
        (ascent, ascent + m.descent as f32 * s + m.line_gap as f32 * s)
    }

    /// Size in pixels of `text` (handles '\n').
    pub fn measure(&mut self, text: &str, px: f32) -> (i32, i32) {
        let px = clamp_px(px);
        let (_, line_h) = self.line_metrics(px);
        let (mut max_w, mut lines) = (0.0f32, 1);
        let mut pen = 0.0f32;
        for ch in text.chars() {
            if ch == '\n' {
                max_w = max_w.max(pen);
                pen = 0.0;
                lines += 1;
            } else {
                pen += self.char_glyph(ch, px).1;
            }
        }
        max_w = max_w.max(pen);
        (max_w.ceil() as i32, (line_h * lines as f32).ceil() as i32)
    }

    /// Where every visible glyph of `text` goes when its top-left corner is at (x, y), plus the pixel
    /// size actually used (sizes are clamped). Invisible glyphs (spaces) are left out.
    pub(crate) fn layout(&mut self, text: &str, x: i32, y: i32, px: f32) -> (Vec<PlacedGlyph>, f32) {
        let px = clamp_px(px);
        let (ascent, line_h) = self.line_metrics(px);
        let (mut pen_x, mut baseline) = (x as f32, y as f32 + ascent);
        let mut out = Vec::new();
        for ch in text.chars() {
            if ch == '\n' {
                pen_x = x as f32;
                baseline += line_h;
                continue;
            }
            let (g, advance) = self.char_glyph(ch, px);
            // The pen to the nearest quarter pixel: a whole pixel and a quarter.
            let quarters = (pen_x as f64 * 4.0).round() as i64;
            let (whole, quarter) = (quarters.div_euclid(4), quarters.rem_euclid(4) as u8);
            let m = self.glyph(g, px, quarter);
            if m.width > 0 && m.height > 0 {
                out.push(PlacedGlyph {
                    glyph: g,
                    quarter,
                    x: (whole + m.left as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    y: (baseline.round() as i32).saturating_sub(m.top),
                    width: m.width,
                    height: m.height,
                });
            }
            pen_x += advance;
        }
        (out, px)
    }

    /// Coverage (0-255, row-major, `width * height`) of a placed glyph at an already-clamped pixel size.
    pub(crate) fn coverage(&mut self, g: &PlacedGlyph, px: f32) -> &[u8] {
        &self.glyph(g.glyph, px, g.quarter).coverage
    }

    /// Draw `text` with its top-left corner at (x, y).
    pub fn draw(&mut self, dst: &mut Surface, text: &str, x: i32, y: i32, px: f32, color: Color) {
        let (glyphs, px) = self.layout(text, x, y, px);
        for g in glyphs {
            let bitmap = self.coverage(&g, px);
            for row in 0..g.height {
                for col in 0..g.width {
                    let cov = bitmap[row * g.width + col] as u32;
                    if cov > 0 {
                        let a = crate::sprite::mul255(cov, color.a as u32) as u8;
                        let c = Color::new(color.r, color.g, color.b, a);
                        dst.set(g.x.saturating_add(col as i32), g.y.saturating_add(row as i32), c);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_font_data_is_an_error() {
        assert!(Font::from_bytes(b"").is_err());
        assert!(Font::from_bytes(&[0u8; 64]).is_err());
    }

    #[test]
    fn fonts_get_distinct_ids() {
        let ttf = Font::builtin_bytes();
        let (a, b) = (Font::from_bytes(ttf).unwrap(), Font::from_bytes(ttf).unwrap());
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn layout_skips_spaces_and_follows_newlines() {
        let mut f = Font::builtin();
        let (g, px) = f.layout("a b\nc", 5, 7, 20.0);
        assert_eq!(px, 20.0);
        let ids: Vec<u16> = "abc".chars().map(|c| f.char_glyph(c, 20.0).0).collect();
        assert_eq!(g.iter().map(|g| g.glyph).collect::<Vec<_>>(), ids); // the space has no bitmap
        assert!(g[2].y > g[0].y, "the second line is lower");
        assert_eq!(f.layout("x", 0, 0, f32::NAN).1, 16.0); // bad sizes are clamped identically everywhere
    }

    #[test]
    fn pens_round_to_quarter_pixels() {
        let mut f = Font::builtin();
        let px = 13.0;
        let (g, adv) = f.char_glyph('i', px);
        let (placed, _) = f.layout("iiiiiiii", 0, 0, px);
        assert_eq!(placed.len(), 8);
        for (k, p) in placed.iter().enumerate() {
            let q = (k as f32 * adv * 4.0).round() as i32;
            assert_eq!((p.glyph, p.quarter as i32), (g, q.rem_euclid(4)), "glyph {k}");
        }
        // Each quarter is its own bitmap, shifted right by a quarter pixel: the ink moves right.
        let ink = |q: u8| {
            let b = f.glyph(g, px, q);
            let (w, c) = (b.width, &b.coverage);
            let sum: f64 = c.iter().map(|&v| v as f64).sum();
            let x: f64 = c.iter().enumerate().map(|(i, &v)| (i % w) as f64 * v as f64).sum();
            x / sum + b.left as f64
        };
        let centres: Vec<f64> = (0..4).map(ink).collect();
        for w in centres.windows(2) {
            assert!((w[1] - w[0] - 0.25).abs() < 0.02, "{centres:?}");
        }
    }

    #[test]
    fn the_same_glyph_is_cached_once() {
        let mut f = Font::builtin();
        // Two characters missing from bk_sans both draw the missing glyph, from one cached bitmap.
        let (a, b) = (f.char_glyph('\u{4E00}', 20.0).0, f.char_glyph('\u{4E01}', 20.0).0);
        assert_eq!((a, b), (0, 0));
        f.layout("\u{4E00}\u{4E01}", 0, 0, 20.0);
        assert!(f.cache.len() <= 2, "one bitmap per quarter used");
        assert!(f.cache.keys().all(|k| k.0 == 0));
    }
}
