//! Text layers (0.34; rich text since 0.35): rich text laid out by brightkiln's text engine
//! ([`text`](crate::text)) with the fonts the layer holds, drawn from the fonts' outlines through brightkiln's own
//! rasterizer.
//!
//! A text layer ([`Content::Text`]) holds a [`TextLayer`]: its settings, and the pixels they draw. A document
//! draws every text layer it holds whenever its settings change (or the document's depth), so what a text layer
//! shows is always exactly its settings drawn by its rule; it then draws, clips and masks as a pixel layer of
//! those pixels does. The drawing rule and the fonts are in [`TextLayer`]'s documentation.

use super::{Content, Document, Layer, LayerId};
use crate::font;
use crate::imaging::path::{rows_of, Path};
use crate::imaging::resample::Affine;
use crate::imaging::{Depth, ImagingError, PixelFormat, Raster, Runner};
use crate::surface::Rect;
use crate::text::{
    Affinity, Align, Computed, DecorationKind, DecorationRect, DecorationStyle, Family, FontSet, Layout, LayoutOptions,
    LineEnd, LineHeight, Rgba, RichText, Style, Synthesis,
};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

/// The largest font file read.
const MAX_FONT_BYTES: usize = 64 << 20;
/// The most characters a text layer holds.
const MAX_CHARS: usize = 65_536;
/// The most lines.
const MAX_LINES: usize = 4096;
/// The most spans.
const MAX_SPANS: usize = 4096;
/// The most fonts.
const MAX_FONTS: usize = 64;
/// The longest family name, in bytes.
const MAX_FAMILY: usize = 256;
/// The largest side of an area's box, in pixels.
const MAX_BOX: f64 = 1_048_576.0;
/// The largest magnitude of a placement's numbers.
const MAX_PLACEMENT: f64 = 1_073_741_824.0;
/// The smallest magnitude of a placement's determinant.
const MIN_DET: f64 = 1e-9;
/// The largest side and area of a text layer's pixels.
const MAX_SIDE: i64 = 32_768;
const MAX_AREA: i64 = 1 << 26;
/// The most points a glyph's outline may have (more: it draws nothing).
const MAX_GLYPH_POINTS: usize = 65_535;
/// The most points a text layer's flattened glyphs and decorations may have in all.
const MAX_POINTS: usize = 1 << 22;
/// The most points the tiles' fills may visit in all (each tile fills the shapes whose bounds reach it).
const MAX_WORK: u64 = 1 << 26;
/// The most dots, dashes or wave periods of one decoration line (more: drawn solid).
const MAX_PIECES: f64 = 65_536.0;
/// Outlines a font keeps.
const MAX_CACHE: usize = 4096;
/// How far a line box may reach below an area's height and still count as inside it (f32 rounding).
const FIT: f64 = 1.0 / 1024.0;

/// How a text layer's lines sit: about the origin (point text), or in the area's width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextAlign {
    /// Lines start at the origin, or at the area's left edge (the default).
    #[default]
    Left,
    /// Lines are centred on the origin, or in the area.
    Centre,
    /// Lines end at the origin, or at the area's right edge.
    Right,
    /// Area text: wrapped lines stretched to both edges (CSS's `text-align: justify`; the last line and lines
    /// ending in a line break start at the left). Point text: as `Left`.
    Justify,
}

/// Where a text layer's lines go: point text, one line per line break about the origin, or area text, wrapped in a
/// box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum TextFrame {
    /// Lines break only at line breaks and align about the origin (the default).
    #[default]
    Point,
    /// Lines wrap at `width` pixels and align in it; with a `height`, the lines whose box ends below it are not
    /// drawn ([`TextLayer::overflows`]). Sides are more than 0 and at most 2²⁰ (a height may be 0).
    Area {
        /// The box's width.
        width: f64,
        /// The box's height (`None`: as tall as the lines).
        height: Option<f64>,
    },
}

/// One segment of a glyph's outline in font units (y up).
#[derive(Clone, Copy, Debug)]
enum Seg {
    Move([f64; 2]),
    Line([f64; 2]),
    Quad([f64; 2], [f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

/// What a font keeps of the glyphs it read: outlines by glyph and synthesis.
#[derive(Default)]
struct Cache {
    glyphs: HashMap<(u16, u32, bool), Arc<Vec<Seg>>>,
}

struct Face {
    data: Arc<[u8]>,
    builtin: bool,
    face: u32,
    hash: u64,
    /// The face as brightkiln's font reader reads it for text layers (`Face::for_text_layers`); bk_sans for a
    /// font a document holds that the reader cannot read ([`TextFont::from_document`]).
    reader: font::Face,
    /// The font is drawn as bk_sans (see `reader`).
    stand_in: bool,
    upem: f64,
    ascent: f64,
    descent: f64,
    gap: f64,
    cache: Mutex<Cache>,
}

/// A font for text layers: the built-in bk_sans, or a TrueType / OpenType file's face (see [`TextLayer`]'s
/// "Fonts"). Cloning shares the bytes; two fonts are equal when their bytes and face are.
#[derive(Clone)]
pub struct TextFont(Arc<Face>);

fn fnv(bytes: &[u8], face: u32) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes.iter().chain(&face.to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl TextFont {
    /// brightkiln's built-in font, bk_sans (the bytes of [`Font::builtin_bytes`](crate::Font::builtin_bytes)).
    pub fn builtin() -> TextFont {
        static BUILTIN: OnceLock<TextFont> = OnceLock::new();
        BUILTIN
            .get_or_init(|| {
                let data: Arc<[u8]> = Arc::from(crate::Font::builtin_bytes());
                TextFont(Arc::new(Face::load(data, 0, true).expect("the built-in font is valid")))
            })
            .clone()
    }

    /// The face `face` (0 for a single font) of a TrueType or OpenType file. The bytes of the built-in font give
    /// the built-in font. Fails for files of more than 64 MiB, a face the file does not have, fonts without
    /// horizontal metrics or outlines, and a size of the em that is not 16 to 16384 units.
    pub fn from_bytes(data: &[u8], face: u32) -> Result<TextFont, ImagingError> {
        if face == 0 && data == crate::Font::builtin_bytes() {
            return Ok(TextFont::builtin());
        }
        if data.len() > MAX_FONT_BYTES {
            return Err(ImagingError::limit("a font file is at most 64 MiB"));
        }
        Ok(TextFont(Arc::new(Face::load(Arc::from(data), face, false)?)))
    }

    /// The font of a document's text layer: the file's face, or, when brightkiln's reader cannot read it (a
    /// damaged file), the file's bytes kept as they are (saved again unchanged) and drawn with bk_sans
    /// ([`TextFont::is_stand_in`]). Files over 64 MiB are still refused.
    pub(crate) fn from_document(data: &[u8], face: u32) -> Result<TextFont, ImagingError> {
        match TextFont::from_bytes(data, face) {
            Err(e) if e.kind == crate::imaging::ErrorKind::Limit => Err(e),
            Err(_) => {
                let reader = TextFont::builtin().0.reader.clone();
                Ok(TextFont(Arc::new(Face::with_reader(Arc::from(data), face, false, reader, true))))
            }
            ok => ok,
        }
    }

    /// Whether this font is drawn with bk_sans in its place: a document's font that brightkiln's reader cannot
    /// read (see [`TextLayer`]'s "Fonts"). Its bytes are kept and saved as they were.
    pub fn is_stand_in(&self) -> bool {
        self.0.stand_in
    }

    /// Whether this is the built-in font.
    pub fn is_builtin(&self) -> bool {
        self.0.builtin
    }

    /// The font file's bytes.
    pub fn data(&self) -> &[u8] {
        &self.0.data
    }

    /// The face of the file.
    pub fn face(&self) -> u32 {
        self.0.face
    }

    /// The font's size of the em, in font units.
    pub fn units_per_em(&self) -> u32 {
        self.0.upem as u32
    }

    /// The family its `name` table gives (the typographic family, else the family; `"unnamed"` for neither, as
    /// [`FontSet::add`] names faces); `"bk_sans"` for the built-in font and for a font with bk_sans standing in.
    pub fn family_name(&self) -> String {
        if self.0.builtin || self.0.stand_in {
            return "bk_sans".into();
        }
        let n = self.0.reader.names();
        n.typographic_family.or(n.family).unwrap_or_else(|| "unnamed".into())
    }

    /// The shared bytes (for counting them once).
    pub(crate) fn shared(&self) -> &Arc<[u8]> {
        &self.0.data
    }

    /// The face as the text layer's font set holds it.
    pub(crate) fn reader(&self) -> font::Face {
        self.0.reader.clone()
    }

    /// Ascent, descent and line gap in font units, and the size of the em.
    fn metrics(&self) -> (f64, f64, f64, f64) {
        (self.0.ascent, self.0.descent, self.0.gap, self.0.upem)
    }
}

impl PartialEq for TextFont {
    fn eq(&self, o: &TextFont) -> bool {
        Arc::ptr_eq(&self.0, &o.0) || (self.0.face == o.0.face && self.0.hash == o.0.hash && self.0.data == o.0.data)
    }
}

impl fmt::Debug for TextFont {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.builtin {
            write!(f, "TextFont(bk_sans)")
        } else {
            write!(f, "TextFont({} bytes, face {}, hash {:016x})", self.0.data.len(), self.0.face, self.0.hash)
        }
    }
}

impl Face {
    fn load(data: Arc<[u8]>, face: u32, builtin: bool) -> Result<Face, ImagingError> {
        let bad = |why: &str| ImagingError::invalid(format!("not a usable font: {why}"));
        let reader = font::Face::for_text_layers(data.clone(), face).map_err(|e| match e.kind() {
            font::FontErrorKind::NoSuchFace if face > 0 => bad(&format!("the file has no face {face}")),
            font::FontErrorKind::NotAFont => bad("not a TrueType or OpenType file"),
            _ => bad(e.message()),
        })?;
        let long = reader.table(b"hhea").and_then(|h| h.get(34..36)).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        if long == 0 || reader.table(b"hmtx").is_none() {
            return Err(bad("it has no horizontal metrics"));
        }
        if [b"glyf", b"CFF ", b"CFF2"].iter().all(|t| reader.table(t).is_none()) {
            return Err(bad("it has no outlines"));
        }
        let upem = reader.units_per_em();
        if !(16..=16384).contains(&upem) {
            return Err(bad("its size of the em is not 16 to 16384 units"));
        }
        Ok(Face::with_reader(data, face, builtin, reader, false))
    }

    /// The face of a file read by `reader` (its own, or bk_sans standing in).
    fn with_reader(data: Arc<[u8]>, face: u32, builtin: bool, reader: font::Face, stand_in: bool) -> Face {
        let m = reader.line_metrics();
        Face {
            builtin,
            face,
            hash: fnv(&data, face),
            upem: f64::from(reader.units_per_em()),
            ascent: f64::from(m.ascent),
            descent: f64::from(m.descent),
            gap: f64::from(m.line_gap),
            reader,
            stand_in,
            data,
            cache: Mutex::new(Cache::default()),
        }
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A character's glyph and advance (font units), as the font's `cmap` and `hmtx` give them.
    #[cfg(test)]
    fn char_glyph(&self, ch: char) -> (u16, f64) {
        let g = self.reader.glyph(ch).unwrap_or(font::GlyphId(0));
        (g.0, f64::from(self.reader.advance(g)))
    }

    /// A glyph's outline (empty when it has none, or the reader fails on it, or it is too large).
    #[cfg(test)]
    fn outline(&self, g: u16) -> Arc<Vec<Seg>> {
        self.outline_with(g, Synthesis::default())
    }

    /// A glyph's outline with what is synthesized on it (emboldened, then sheared, as the text engine does);
    /// empty when it has none, the reader fails on it, or it is too large.
    fn outline_with(&self, g: u16, syn: Synthesis) -> Arc<Vec<Seg>> {
        let key = (g, syn.oblique.to_bits(), syn.bold);
        if let Some(v) = self.cache().glyphs.get(&key) {
            return v.clone();
        }
        let segs = self
            .reader
            .outline_for_text_layers(font::GlyphId(g))
            .ok()
            .map(|mut o| {
                if syn.bold {
                    o = o.embolden(Synthesis::bold_strength(self.reader.units_per_em()));
                }
                if syn.oblique != 0.0 {
                    o = o.oblique(syn.oblique);
                }
                o
            })
            .and_then(|o| segments(o.segments()))
            .unwrap_or_default();
        let v = Arc::new(segs);
        let mut c = self.cache();
        if c.glyphs.len() >= MAX_CACHE {
            c.glyphs.clear();
        }
        c.glyphs.insert(key, v.clone());
        v
    }
}

/// An outline's segments in 64-bit floats; `None` when they have too many points.
fn segments(o: &[font::Segment]) -> Option<Vec<Seg>> {
    use font::Segment as S;
    let points: usize = o
        .iter()
        .map(|s| match s {
            S::Move(_) | S::Line(_) => 1,
            S::Quad(..) => 2,
            S::Cubic(..) => 3,
            S::Close => 0,
        })
        .sum();
    if points > MAX_GLYPH_POINTS {
        return None;
    }
    let p = |q: &[f32; 2]| [q[0] as f64, q[1] as f64];
    Some(
        o.iter()
            .map(|s| match s {
                S::Move(a) => Seg::Move(p(a)),
                S::Line(a) => Seg::Line(p(a)),
                S::Quad(a, b) => Seg::Quad(p(a), p(b)),
                S::Cubic(a, b, c) => Seg::Cubic(p(a), p(b), p(c)),
                S::Close => Seg::Close,
            })
            .collect(),
    )
}

/// A font of a text layer and the family name its styles call it by.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextLayerFont {
    /// The family name (matched ASCII case-insensitively; several fonts may share one, matched as CSS matches a
    /// family's faces).
    pub family: String,
    /// The font.
    pub font: TextFont,
}

impl TextLayerFont {
    /// A font under a family name of one's own.
    pub fn new(family: &str, font: TextFont) -> TextLayerFont {
        TextLayerFont { family: family.to_string(), font }
    }

    /// A font under the family name its file gives ([`TextFont::family_name`]).
    pub fn named(font: TextFont) -> TextLayerFont {
        TextLayerFont { family: font.family_name(), font }
    }
}

/// A text layer's settings, and (in a document) the pixels they draw.
///
/// Make one with [`TextLayer::new`], set its fields, and add it with [`Layer::text`]. Two text layers are equal
/// when their settings are. A document draws a text layer whenever its settings (or the document's depth) change,
/// so what it shows is always its settings' drawing ([`TextLayer::drawn`]), by the rule below; it then draws,
/// clips and masks as a pixel layer of those pixels.
///
/// # Text and styles
///
/// [`text`](TextLayer::text) is rich text ([`RichText`]): the text, a root style and nested spans, styled as
/// CSS styles text (see [`text`](crate::text)'s "Styles"): families, sizes, weights, styles, colours, line heights,
/// letter spacing and decorations. A new layer's root style sets `font-size: 32px` only, so it draws in bk_sans,
/// black, with `line-height: normal`. Lines break at `\n`; tabs move to the next tab stop; no other control
/// character is allowed.
///
/// # Fonts
///
/// [`fonts`](TextLayer::fonts) are the families the styles can name, each a [`TextFont`] under a family name; the
/// layer lays its text out with a [`FontSet`] of bk_sans (family `bk_sans`, which the generic families give) and
/// these fonts, so a family no font of the layer has falls back to bk_sans, per grapheme cluster as the text
/// engine falls back. [`TextFont::builtin`] is brightkiln's own font, bk_sans (Latin, Greek, Cyrillic and symbols;
/// licensed as brightkiln is); [`TextFont::from_bytes`] reads a TrueType or OpenType file (one face of a
/// collection). A font's bytes are shared by every layer and step using it. Fonts are read by brightkiln's own font
/// reader ([`font`](crate::font)), taking what text layers need from a damaged font where it can (`maxp` missing,
/// `hmtx` cut short, glyphs bounded by `loca`): a glyph it cannot read draws nothing. A document's font that the
/// reader cannot read at all opens with bk_sans standing in ([`TextFont::is_stand_in`]): the layer draws with
/// bk_sans's glyphs and metrics, and the file's bytes are kept and saved unchanged.
///
/// # The drawing rule
///
/// The text is laid out by [`FontSet::layout`] (shaping, kerning, fallback, synthesized styles, line boxes and
/// decorations as the [`text`](crate::text) module says), with no width for point text and the area's width for
/// area text, aligned as [`TextAlign`] says ([`TextAlign::Left`] is the layout's start, `Centre` its centre, `Right`
/// its end, `Justify` its justify). Text space is pixels, y down: for area text the layout's own space (its
/// origin the top-left corner of the first line box); for point text the layout moved left by none, half or all
/// of its width for left, centred and right text, so the origin is the alignment point at the top of the first
/// line box ([`TextLayout::offset`]). With an area's height, only the lines whose box ends within it are drawn
/// (the first lines, up to the first that does not fit).
///
/// Each glyph is its face's outline (unhinted, the default instance; emboldened, then sheared, where a style is
/// synthesized) scaled by `size / units_per_em`: a point `(u, v)` (font units, y up) of a glyph with pen `x` and
/// baseline `b` goes to `placement(x + u · k, b − v · k)` with `k = size / units_per_em` in 64-bit floats (the
/// layout's positions are 32-bit floats), then to a 32-bit float as [`Path`] takes it; each glyph is one [`Path`]
/// of its contours. Each decoration line is a path in text space through the placement: a stroke of its thickness
/// t from its top across its extent, and its style around it as the text engine draws it (double strokes t apart,
/// dashes 3t long with 2t gaps, round dots t across every 2t, a wave of period 6t and height 3t), unsnapped and
/// antialiased; one with more than 65 536 pieces is drawn solid.
///
/// Shapes are painted in order, underlines and overlines first, then the glyphs, then line-throughs; consecutive
/// shapes of the same colour are one paint (filled together by the nonzero rule, so overlapping glyphs of one
/// colour do not darken each other). The layer's pixels cover the union of the shapes' [`Path::bounds`] (none:
/// an empty raster at the origin). Each of its tiles is drawn on its own over the tile's rectangle
/// ([`path::coverage`](crate::imaging::path::coverage)'s rule: antialiased, the winding-weighted area capped at 1;
/// or not, 1 where the winding number at the centre is not 0). With one paint of colour `(R, G, B, A)` rounded to
/// the document's codes (`round(v · 255)` or `round(v · 65535)`), a pixel of coverage `c` is
/// `(R, G, B, round(A · c))`, all zero when that alpha is 0 (as 0.34 drew a layer of one colour). With several,
/// each paint goes over the ones before by source-over in 64-bit floats (premultiplied), then the alpha is
/// rounded to a code and the colour, unpremultiplied, too (all zero where the alpha is 0).
#[derive(Clone)]
#[non_exhaustive]
pub struct TextLayer {
    /// The text and its styles.
    pub text: RichText,
    /// The fonts the styles name (default none: bk_sans alone).
    pub fonts: Vec<TextLayerFont>,
    /// Point or area text (default point).
    pub frame: TextFrame,
    /// How lines align (default left).
    pub align: TextAlign,
    /// Text space (pixels, y down; see "The drawing rule") to canvas (default the identity). Its numbers are
    /// finite, at most 2³⁰ in magnitude, and its determinant at least 1e-9 in magnitude.
    pub placement: Affine,
    /// Antialiased (default `true`).
    pub antialias: bool,
    drawn: Option<Arc<Drawn>>,
    set: Arc<Mutex<Option<LayerSet>>>,
}

/// The pixels a text layer's settings drew, at a format.
struct Drawn {
    of: TextLayer,
    fmt: PixelFormat,
    raster: Raster,
    x: i32,
    y: i32,
}

/// A text layer's font set, for the fonts it was built from, and each of its faces' font (bk_sans first).
#[derive(Clone)]
struct LayerSet {
    fonts: Vec<TextLayerFont>,
    set: FontSet,
    faces: Vec<TextFont>,
}

impl PartialEq for TextLayer {
    fn eq(&self, o: &TextLayer) -> bool {
        self.text == o.text
            && self.fonts == o.fonts
            && self.frame == o.frame
            && self.align == o.align
            && self.placement == o.placement
            && self.antialias == o.antialias
    }
}

impl fmt::Debug for TextLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextLayer")
            .field("text", &self.text)
            .field("fonts", &self.fonts)
            .field("frame", &self.frame)
            .field("align", &self.align)
            .field("placement", &self.placement)
            .field("antialias", &self.antialias)
            .finish()
    }
}

/// A text layer laid out: the text engine's [`Layout`] (in its own space) and where it goes in text space.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextLayout {
    /// The layout: lines, glyphs, decorations, hit testing (its positions in its own space).
    pub layout: Layout,
    /// Where the layout's origin is in text space (add it to the layout's positions).
    pub offset: (f64, f64),
    /// The lines drawn: all of them, or those that fit an area's height.
    pub shown: usize,
}

/// Adds a shape to those painted (checking the limits).
type PushShape<'a> = dyn FnMut(Path, Rgba, &mut Vec<Shape>) -> Result<(), ImagingError> + 'a;

/// One shape a text layer paints, on the canvas.
struct Shape {
    path: Path,
    bounds: Rect,
    color: Rgba,
}

impl TextLayer {
    /// A text layer of `text` with the default settings (bk_sans at 32 pixels, opaque black, point text left
    /// aligned at the canvas's origin).
    pub fn new(text: &str) -> TextLayer {
        TextLayer {
            text: RichText::new(text, Style::new().size_px(32.0)),
            fonts: Vec::new(),
            frame: TextFrame::Point,
            align: TextAlign::Left,
            placement: Affine::IDENTITY,
            antialias: true,
            drawn: None,
            set: Arc::default(),
        }
    }

    /// The root style's computed values (size, colour, ...).
    pub fn root(&self) -> Computed {
        self.text.root().compute(&Computed::default())
    }

    /// Sets the root style's font size in pixels.
    pub fn set_size(&mut self, px: f32) {
        let mut r = self.text.root().clone();
        r.font_size = Some(crate::text::FontSize::Px(px));
        self.text.set_root(r);
    }

    /// Sets the root style's colour (straight RGBA 0 to 1).
    pub fn set_color(&mut self, c: [f32; 4]) {
        let mut r = self.text.root().clone();
        r.color = Some(c);
        self.text.set_root(r);
    }

    /// Sets the root's line height as 0.34's line spacing did, a factor of the main font's ([`TextLayer::font`]):
    /// unset (`normal`, the initial value) for 1, else that factor of its ascent, descent and line gap at the root's
    /// size, in pixels.
    pub fn set_line_spacing(&mut self, factor: f64) {
        let mut r = self.text.root().clone();
        r.line_height = (factor != 1.0).then(|| {
            let (a, d, g, upem) = self.font().metrics();
            let px = (a + d + g) * f64::from(self.root().font_size) / upem * factor;
            LineHeight::Length(crate::text::Length::Px(px as f32))
        });
        self.text.set_root(r);
    }

    /// Replaces the text, keeping the root style and the spans where they still fit ([`RichText::replace_range`]
    /// over the part that changed: the text between what the old and new text start and end with).
    pub fn set_plain_text(&mut self, text: &str) {
        let old = self.text.text();
        let mut a = old.bytes().zip(text.bytes()).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(a) || !text.is_char_boundary(a) {
            a -= 1;
        }
        let max_b = old.len().min(text.len()) - a;
        let mut b = old.bytes().rev().zip(text.bytes().rev()).take(max_b).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(old.len() - b) || !text.is_char_boundary(text.len() - b) {
            b -= 1;
        }
        let (oe, ne) = (old.len() - b, text.len() - b);
        let insert = text[a..ne].to_string();
        let _ = self.text.replace_range(a..oe, &insert);
    }

    /// Maps every colour the styles give (the root's colour, set to its computed value first, and each span's
    /// colours and decoration colours), as a document's colour conversion does.
    pub(crate) fn map_colors(&mut self, f: impl Fn([f32; 4]) -> [f32; 4]) {
        let map = |s: &Style| {
            let mut s = s.clone();
            s.color = s.color.map(&f);
            s.text_decoration_color = s.text_decoration_color.map(&f);
            s
        };
        let mut root = map(self.text.root());
        root.color = Some(f(self.root().color));
        let mut t = RichText::new(self.text.text(), root);
        for sp in self.text.spans() {
            let _ = t.push_tagged_span(sp.range.clone(), map(&sp.style), sp.tag);
        }
        self.text = t;
    }

    /// The layer's main font: the first family of the root's `font-family` that one of its fonts has, else
    /// bk_sans.
    pub fn font(&self) -> TextFont {
        let families = self.root().font_family;
        for f in families.iter() {
            if let Family::Named(n) = f {
                if let Some(lf) = self.fonts.iter().find(|lf| lf.family.eq_ignore_ascii_case(n)) {
                    return lf.font.clone();
                }
            }
        }
        TextFont::builtin()
    }

    /// Makes `font` the layer's only font and the root's family (bk_sans: no fonts, the root's family unset).
    pub fn set_font(&mut self, font: TextFont) {
        let mut r = self.text.root().clone();
        if font.is_builtin() {
            self.fonts.clear();
            r.font_family = None;
        } else {
            let lf = TextLayerFont::named(font);
            r.font_family = Some(vec![Family::Named(lf.family.clone())]);
            self.fonts = vec![lf];
        }
        self.text.set_root(r);
    }

    /// Checks the settings: at most 65 536 characters, 4096 lines and 4096 spans, no control character but `\n`
    /// and `\t`, styles that read back from their CSS text ([`Style::is_valid`]), at most 64 fonts with family
    /// names of 1 to 256 bytes and no control characters, and the ranges the fields give.
    pub fn check(&self) -> Result<(), ImagingError> {
        let bad = |m: &str| Err(ImagingError::invalid(m));
        let mut chars = 0usize;
        let mut lines = 1usize;
        for c in self.text.text().chars() {
            chars += 1;
            if c == '\n' {
                lines += 1;
            } else if c.is_control() && c != '\t' {
                return bad("a text layer's text holds no control characters but line breaks and tabs");
            }
        }
        if chars > MAX_CHARS {
            return Err(ImagingError::limit("a text layer holds at most 65536 characters"));
        }
        if lines > MAX_LINES {
            return Err(ImagingError::limit("a text layer holds at most 4096 lines"));
        }
        if self.text.spans().len() > MAX_SPANS {
            return Err(ImagingError::limit("a text layer holds at most 4096 spans"));
        }
        if !self.text.root().is_valid() || !self.text.spans().iter().all(|s| s.style.is_valid()) {
            return bad("a text layer's styles hold values out of range (see Style::from_css)");
        }
        if self.fonts.len() > MAX_FONTS {
            return Err(ImagingError::limit("a text layer holds at most 64 fonts"));
        }
        for f in &self.fonts {
            let n = &f.family;
            if n.is_empty() || n.len() > MAX_FAMILY || n.chars().any(char::is_control) {
                return bad("a text layer's family names are 1 to 256 bytes without control characters");
            }
        }
        if let TextFrame::Area { width, height } = self.frame {
            if !(width.is_finite() && width > 0.0 && width <= MAX_BOX) {
                return bad("a text area's width is more than 0 and at most 2^20 pixels");
            }
            if height.is_some_and(|h| !(h.is_finite() && (0.0..=MAX_BOX).contains(&h))) {
                return bad("a text area's height is 0 to 2^20 pixels");
            }
        }
        let p = &self.placement;
        let nums = [p.a, p.b, p.c, p.d, p.e, p.f];
        if !nums.iter().all(|v| v.is_finite() && v.abs() <= MAX_PLACEMENT) {
            return bad("a text layer's placement holds finite numbers up to 2^30");
        }
        let det = p.a * p.e - p.b * p.d;
        if det.abs() < MIN_DET {
            return bad("a text layer's placement is not singular (its determinant is at least 1e-9)");
        }
        Ok(())
    }

    /// The text laid out (checks the settings first).
    pub fn layout(&self) -> Result<TextLayout, ImagingError> {
        self.check()?;
        Ok(self.lay_out(&self.layer_set()))
    }

    /// The text laid out, with the font set it was laid out with (checks the settings first): the set bk_sans and
    /// the layer's [`fonts`](TextLayer::fonts) make, which a layout's glyphs are drawn and measured with
    /// ([`FontSet::glyph_bitmap`], [`Layout::draw`](crate::text::Layout::draw)).
    ///
    /// ```
    /// use brightkiln::imaging::doc::TextLayer;
    /// let (laid, set) = TextLayer::new("Kiln").layout_and_fonts().unwrap();
    /// assert_eq!(laid.layout.lines().len(), 1);
    /// assert!(set.families().contains(&"bk_sans"));
    /// ```
    pub fn layout_and_fonts(&self) -> Result<(TextLayout, FontSet), ImagingError> {
        self.check()?;
        let s = self.layer_set();
        Ok((self.lay_out(&s), s.set))
    }

    /// Whether an area's height leaves lines out (checks the settings first).
    pub fn overflows(&self) -> Result<bool, ImagingError> {
        let l = self.layout()?;
        Ok(l.shown < l.layout.lines().len())
    }

    /// The pixels the settings draw and their top-left corner on the canvas, when the layer is in a document (a
    /// layer read from one always has them).
    pub fn drawn(&self) -> Option<(&Raster, i32, i32)> {
        self.drawn.as_ref().map(|d| (&d.raster, d.x, d.y))
    }

    /// The layer's font set, built once for its fonts.
    fn layer_set(&self) -> LayerSet {
        let mut held = self.set.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = held.as_ref().filter(|s| s.fonts == self.fonts) {
            return s.clone();
        }
        let mut set = FontSet::new();
        let mut faces = vec![TextFont::builtin()];
        for f in &self.fonts {
            if set.add_as(f.font.reader(), &f.family).is_ok() {
                faces.push(f.font.clone());
            }
        }
        let s = LayerSet { fonts: self.fonts.clone(), set, faces };
        *held = Some(s.clone());
        s
    }

    fn lay_out(&self, s: &LayerSet) -> TextLayout {
        let (width, align) = match self.frame {
            TextFrame::Point => (None, self.align),
            TextFrame::Area { width, .. } => (Some(width as f32), self.align),
        };
        let mut options = LayoutOptions::new().align(match align {
            TextAlign::Centre => Align::Center,
            TextAlign::Right => Align::End,
            TextAlign::Justify => Align::Justify,
            _ => Align::Start,
        });
        options.width = width;
        let layout = s.set.layout(&self.text, &options);
        let w = f64::from(layout.size().0);
        let x = match (self.frame, self.align) {
            (TextFrame::Point, TextAlign::Centre) => -w / 2.0,
            (TextFrame::Point, TextAlign::Right) => -w,
            _ => 0.0,
        };
        let shown = match self.frame {
            TextFrame::Area { height: Some(h), .. } => {
                layout.lines().iter().take_while(|l| f64::from(l.top) + f64::from(l.height) <= h + FIT).count()
            }
            _ => layout.lines().len(),
        };
        TextLayout { layout, offset: (x, 0.0), shown }
    }

    /// The shapes painted, in order, on the canvas.
    fn shapes(&self) -> Result<Vec<Shape>, ImagingError> {
        let s = self.layer_set();
        let l = self.lay_out(&s);
        let (ox, oy) = l.offset;
        let p = self.placement;
        let mut out = Vec::new();
        let mut total = 0usize;
        let mut push = |path: Path, color: Rgba, out: &mut Vec<Shape>| -> Result<(), ImagingError> {
            if path.check().is_err() {
                return Err(ImagingError::limit("a text layer's glyphs would lie too far out (past 2^24 pixels)"));
            }
            total += path.len();
            if total > MAX_POINTS {
                return Err(ImagingError::limit("a text layer's glyphs are too complex to draw"));
            }
            if let Some(bounds) = path.bounds() {
                out.push(Shape { path, bounds, color });
            }
            Ok(())
        };
        let decorations = |under: bool, out: &mut Vec<Shape>, push: &mut PushShape<'_>| {
            for d in l.layout.decorations().iter().filter(|d| d.line < l.shown) {
                if (d.kind == DecorationKind::LineThrough) != under {
                    if let Some(path) = decoration_path(d, ox, oy, &p) {
                        push(path, d.color, out)?;
                    }
                }
            }
            Ok(())
        };
        decorations(true, &mut out, &mut push)?;
        for g in l.layout.glyphs().iter().filter(|g| g.line < l.shown) {
            let Some(font) = s.faces.get(g.face_id.0 as usize) else { continue };
            let segs = font.0.outline_with(g.glyph.0, g.synthesis);
            if segs.is_empty() {
                continue;
            }
            let k = f64::from(g.size) / font.0.upem;
            let (gx, gb) = (ox + f64::from(g.x), oy + f64::from(g.baseline));
            let at = |q: [f64; 2]| -> [f32; 2] {
                let (x, y) = p.apply(gx + q[0] * k, gb - q[1] * k);
                [x as f32, y as f32]
            };
            let mut path = Path::new();
            for seg in segs.iter() {
                match *seg {
                    Seg::Move(a) => {
                        let a = at(a);
                        path.move_to(a[0], a[1]);
                    }
                    Seg::Line(a) => {
                        let a = at(a);
                        path.line_to(a[0], a[1]);
                    }
                    Seg::Quad(c, a) => {
                        let (c, a) = (at(c), at(a));
                        path.quad_to(c[0], c[1], a[0], a[1]);
                    }
                    Seg::Cubic(c1, c2, a) => {
                        let (c1, c2, a) = (at(c1), at(c2), at(a));
                        path.cubic_to(c1, c2, a[0], a[1]);
                    }
                    Seg::Close => path.close(),
                }
            }
            push(path, g.color, &mut out)?;
        }
        decorations(false, &mut out, &mut push)?;
        Ok(out)
    }

    /// The pixels the settings draw at `fmt` (the rule of [`TextLayer`]'s documentation), and their corner.
    fn draw(&self, fmt: PixelFormat) -> Result<(Raster, i32, i32), ImagingError> {
        self.check()?;
        let shapes = self.shapes()?;
        let Some(first) = shapes.first().map(|p| p.bounds) else { return Ok((Raster::new(0, 0, fmt)?, 0, 0)) };
        let end = |r: &Rect| (r.x as i64 + r.w as i64, r.y as i64 + r.h as i64);
        let (mut x0, mut y0) = (first.x as i64, first.y as i64);
        let (mut x1, mut y1) = end(&first);
        for sh in &shapes {
            let b = &sh.bounds;
            let (bx, by) = end(b);
            (x0, y0, x1, y1) = (x0.min(b.x as i64), y0.min(b.y as i64), x1.max(bx), y1.max(by));
        }
        let (w, h) = (x1 - x0, y1 - y0);
        if w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_AREA {
            return Err(ImagingError::limit(format!(
                "a text layer would draw {w} x {h} pixels (at most 32768 a side and 2^26 in all)"
            )));
        }
        // what filling costs: each shape's points once for every tile its bounds reach
        let t = crate::imaging::TILE as i64;
        let work = shapes.iter().fold(0u64, |acc, sh| {
            let b = &sh.bounds;
            let tx = (b.x as i64 + b.w as i64 - 1 - x0).div_euclid(t) - (b.x as i64 - x0).div_euclid(t) + 1;
            let ty = (b.y as i64 + b.h as i64 - 1 - y0).div_euclid(t) - (b.y as i64 - y0).div_euclid(t) + 1;
            acc.saturating_add((sh.path.len() as u64).saturating_mul((tx * ty) as u64))
        });
        if work > MAX_WORK {
            return Err(ImagingError::limit("a text layer's glyphs are too complex to draw at this size"));
        }
        // paints: runs of shapes of one colour
        let mut paints: Vec<(Rgba, Vec<&Shape>)> = Vec::new();
        for sh in &shapes {
            match paints.last_mut() {
                Some((c, v)) if c.map(f32::to_bits) == sh.color.map(f32::to_bits) => v.push(sh),
                _ => paints.push((sh.color, vec![sh])),
            }
        }
        let shell = Raster::shell(w as u32, h as u32, fmt)?;
        let wide = fmt.depth == Depth::U16;
        let top: f32 = if wide { 65535.0 } else { 255.0 };
        let code = |v: f32| (v.clamp(0.0, 1.0) * top).round() as u32;
        let bpp = fmt.bytes_per_pixel();
        let aa = self.antialias;
        let put = |px: &mut [u8], v: [u32; 4]| {
            if wide {
                for (k, x) in v.into_iter().enumerate() {
                    px[2 * k..2 * k + 2].copy_from_slice(&(x as u16).to_ne_bytes());
                }
            } else {
                px.copy_from_slice(&v.map(|x| x as u8));
            }
        };
        let tiles = Runner::new(0).items(shell.tile_count(), |t| {
            let lr = shell.tile_rect(t);
            let cr = Rect { x: (x0 + lr.x as i64) as i32, y: (y0 + lr.y as i64) as i32, w: lr.w, h: lr.h };
            let reach: Vec<(Rgba, Vec<&Path>)> = paints
                .iter()
                .map(|(c, v)| (*c, v.iter().filter(|s| meets(&s.bounds, &cr)).map(|s| &s.path).collect::<Vec<_>>()))
                .filter(|(_, v)| !v.is_empty())
                .collect();
            if reach.is_empty() {
                return Ok(None);
            }
            let (tw, th) = (lr.w as usize, lr.h as usize);
            let row = tw * bpp;
            let mut buf = vec![0u8; row * th];
            let mut any = false;
            if let [(color, paths)] = reach.as_slice() {
                // one paint: 0.34's rule exactly
                let [r, g, b, a] = color.map(code);
                rows_of(paths, cr, aa, |y, cov| {
                    let line = &mut buf[y * row..(y + 1) * row];
                    for (px, &c) in line.chunks_mut(bpp).zip(cov) {
                        let al = (a as f64 * c as f64).round() as u32;
                        if al == 0 {
                            continue;
                        }
                        any = true;
                        put(px, [r, g, b, al]);
                    }
                    Ok(())
                })?;
                return Ok(any.then_some(buf));
            }
            // several: source-over, premultiplied, in 64-bit floats
            let mut acc = vec![[0f64; 4]; tw * th];
            for (color, paths) in &reach {
                let c = color.map(|v| f64::from(code(v)) / f64::from(top));
                rows_of(paths, cr, aa, |y, cov| {
                    for (d, &k) in acc[y * tw..(y + 1) * tw].iter_mut().zip(cov) {
                        let sa = c[3] * f64::from(k);
                        if sa <= 0.0 {
                            continue;
                        }
                        for i in 0..3 {
                            d[i] = c[i] * sa + d[i] * (1.0 - sa);
                        }
                        d[3] = sa + d[3] * (1.0 - sa);
                    }
                    Ok(())
                })?;
            }
            let tf = f64::from(top);
            for (px, d) in buf.chunks_mut(bpp).zip(&acc) {
                let al = (d[3] * tf).round();
                if al <= 0.0 {
                    continue;
                }
                any = true;
                let ch = |v: f64| ((v / d[3]).clamp(0.0, 1.0) * tf).round() as u32;
                put(px, [ch(d[0]), ch(d[1]), ch(d[2]), al.min(tf) as u32]);
            }
            Ok(any.then_some(buf))
        })?;
        let mut zeros: HashMap<usize, Arc<Vec<u8>>> = HashMap::new();
        let mut held = Vec::with_capacity(tiles.len());
        for (t, buf) in tiles.into_iter().enumerate() {
            held.push(match buf {
                Some(b) => Arc::new(b),
                None => {
                    let lr = shell.tile_rect(t);
                    let n = lr.w as usize * lr.h as usize * bpp;
                    match zeros.get(&n) {
                        Some(z) => z.clone(),
                        None => {
                            let z = Arc::new(crate::imaging::raster::alloc_zeroed(n)?);
                            zeros.insert(n, z.clone());
                            z
                        }
                    }
                }
            });
        }
        Ok((shell.with_tiles(held), x0 as i32, y0 as i32))
    }

    /// Draws the settings at `fmt` unless the pixels held are already theirs.
    pub(super) fn sync(&mut self, fmt: PixelFormat) -> Result<(), ImagingError> {
        if self.drawn.as_ref().is_some_and(|d| d.fmt == fmt && d.of == *self) {
            return Ok(());
        }
        let (raster, x, y) = self.draw(fmt)?;
        let of = TextLayer { drawn: None, ..self.clone() };
        self.drawn = Some(Arc::new(Drawn { of, fmt, raster, x, y }));
        Ok(())
    }

    /// The text mapped by `m` after its placement (`m` canvas to canvas).
    pub(super) fn map(&mut self, m: &Affine) {
        self.placement = self.placement.then(m);
    }

    /// A text layer of 0.34's settings (`.bkimage` versions 2 to 4, session scripts and settings text before
    /// 0.35), drawn where 0.34 drew it: point text in `font` at `size` pixels in `color`, its root's line height
    /// `line_spacing` times the font's (ascent, descent and line gap; `normal` for 1), and the placement moved by
    /// the half-leading 0.34 did not have (its first baseline was at the ascent, the origin at the top of the
    /// glyphs' line, not of the line box). Characters the font lacks now fall back to bk_sans, and fonts with
    /// kerning are kerned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_v4(
        text: &str,
        font: TextFont,
        size: f64,
        color: [f32; 4],
        line_spacing: f64,
        align: TextAlign,
        placement: Affine,
        antialias: bool,
    ) -> TextLayer {
        let mut t = TextLayer::new(text);
        t.set_font(font.clone());
        let mut root = t.text.root().clone();
        root.font_size = Some(crate::text::FontSize::Px(size as f32));
        root.color = Some(color);
        let (a, d, g, upem) = font.metrics();
        let s = f64::from(size as f32) / upem;
        let normal = (a + d + g) * s;
        let lh = normal * line_spacing;
        if line_spacing != 1.0 {
            root.line_height = Some(LineHeight::Length(crate::text::Length::Px(lh as f32)));
        }
        t.text.set_root(root);
        // the layout's first baseline is half the leading below 0.34's (at the ascent)
        let half = if line_spacing == 1.0 { g * s / 2.0 } else { (f64::from(lh as f32) - (a + d) * s) / 2.0 };
        t.align = align;
        t.placement = Affine::translate(0.0, -half).then(&placement);
        t.antialias = antialias;
        t
    }
}

/// A decoration line as a path in text space, through the placement.
fn decoration_path(d: &DecorationRect, ox: f64, oy: f64, p: &Affine) -> Option<Path> {
    let t = f64::from(d.thickness);
    let (x0, x1) = (ox + f64::from(d.x0), ox + f64::from(d.x1));
    let top = oy + f64::from(d.top);
    if !(t.is_finite() && t > 0.0 && x0.is_finite() && x1.is_finite() && top.is_finite()) || x1 <= x0 {
        return None;
    }
    let at = |x: f64, y: f64| -> [f32; 2] {
        let (u, v) = p.apply(x, y);
        [u as f32, v as f32]
    };
    let mut path = Path::new();
    let rect = |path: &mut Path, a: f64, b: f64, y: f64| {
        let pts = [at(a, y), at(b, y), at(b, y + t), at(a, y + t)];
        path.move_to(pts[0][0], pts[0][1]);
        for q in &pts[1..] {
            path.line_to(q[0], q[1]);
        }
        path.close();
    };
    let len = x1 - x0;
    let style = match d.style {
        DecorationStyle::Dashed if len / (5.0 * t) > MAX_PIECES => DecorationStyle::Solid,
        DecorationStyle::Dotted if len / (2.0 * t) > MAX_PIECES => DecorationStyle::Solid,
        DecorationStyle::Wavy if len / (6.0 * t) > MAX_PIECES / 16.0 => DecorationStyle::Solid,
        s => s,
    };
    match style {
        DecorationStyle::Solid | DecorationStyle::Double | DecorationStyle::Dashed => {
            let tops: Vec<f64> = match (style, d.kind) {
                (DecorationStyle::Double, DecorationKind::Underline) => vec![top, top + 2.0 * t],
                (DecorationStyle::Double, DecorationKind::Overline) => vec![top - 2.0 * t, top],
                (DecorationStyle::Double, DecorationKind::LineThrough) => vec![top - t, top + t],
                _ => vec![top],
            };
            for y in tops {
                if style == DecorationStyle::Dashed {
                    let mut a = x0;
                    while a < x1 {
                        rect(&mut path, a, (a + 3.0 * t).min(x1), y);
                        a += 5.0 * t;
                    }
                } else {
                    rect(&mut path, x0, x1, y);
                }
            }
        }
        DecorationStyle::Dotted => {
            // round dots t across every 2t, whole dots only (one at least), as four cubic arcs each
            const K: f64 = 0.552_284_749_830_793_6;
            let r = t / 2.0;
            let cy = top + r;
            let mut cx = x0 + r;
            let mut n = 0u32;
            while n == 0 || cx + r <= x1 + 0.01 {
                let q = |dx: f64, dy: f64| at(cx + dx, cy + dy);
                let s = q(r, 0.0);
                path.move_to(s[0], s[1]);
                for (c1, c2, e) in [
                    ((r, K * r), (K * r, r), (0.0, r)),
                    ((-K * r, r), (-r, K * r), (-r, 0.0)),
                    ((-r, -K * r), (-K * r, -r), (0.0, -r)),
                    ((K * r, -r), (r, -K * r), (r, 0.0)),
                ] {
                    let e = q(e.0, e.1);
                    path.cubic_to(q(c1.0, c1.1), q(c2.0, c2.1), e[0], e[1]);
                }
                path.close();
                cx += 2.0 * t;
                n += 1;
            }
        }
        DecorationStyle::Wavy => {
            // a sine wave of period 6t and height 3t through the stroke's centre, t thick
            let (period, amp) = (6.0 * t, 1.5 * t);
            let cy = top + t / 2.0;
            let steps = ((len / period * 16.0).ceil() as usize).clamp(1, 1 << 20);
            let wave = |i: usize| {
                let x = x0 + len * i as f64 / steps as f64;
                (x, cy - amp * ((x - x0) / period * std::f64::consts::TAU).sin())
            };
            let first = {
                let (x, y) = wave(0);
                at(x, y - t / 2.0)
            };
            path.move_to(first[0], first[1]);
            for i in 1..=steps {
                let (x, y) = wave(i);
                let q = at(x, y - t / 2.0);
                path.line_to(q[0], q[1]);
            }
            for i in (0..=steps).rev() {
                let (x, y) = wave(i);
                let q = at(x, y + t / 2.0);
                path.line_to(q[0], q[1]);
            }
            path.close();
        }
    }
    Some(path)
}

/// A line's caret positions at its grapheme cluster boundaries, in text space.
pub(crate) struct LineCarets {
    /// The line's start and end, without its line break.
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// The boundaries' offsets, and their x.
    pub(crate) offsets: Vec<usize>,
    pub(crate) xs: Vec<f64>,
}

/// Each line of a layout and the caret positions at its grapheme cluster boundaries.
pub(crate) fn line_carets(l: &TextLayout) -> Vec<LineCarets> {
    let text = l.layout.text();
    let mut out = Vec::new();
    for line in l.layout.lines() {
        let start = line.range.start;
        let mut end = line.range.end;
        if line.end == LineEnd::Break {
            end = crate::unicode::prev_grapheme_boundary(text, end);
        }
        let mut offsets = vec![start];
        let mut at = start;
        while at < end {
            at = crate::unicode::next_grapheme_boundary(text, at).min(end).max(at + 1);
            offsets.push(at);
        }
        let xs = offsets
            .iter()
            .map(|&o| {
                let aff = if o == end && line.end == LineEnd::Wrap { Affinity::Upstream } else { Affinity::Downstream };
                l.offset.0 + f64::from(l.layout.caret(o, aff).x)
            })
            .collect();
        out.push(LineCarets { start, end, offsets, xs });
    }
    out
}

fn meets(a: &Rect, b: &Rect) -> bool {
    (a.x as i64) < b.x as i64 + b.w as i64
        && (b.x as i64) < a.x as i64 + a.w as i64
        && (a.y as i64) < b.y as i64 + b.h as i64
        && (b.y as i64) < a.y as i64 + a.h as i64
}

/// Calls `f` on every text layer of `l` (itself, or the layers of a group, all the way down).
pub(super) fn each_text(
    l: &mut Layer,
    f: &mut dyn FnMut(&mut TextLayer) -> Result<(), ImagingError>,
) -> Result<(), ImagingError> {
    match &mut l.content {
        Content::Text(t) => f(t),
        Content::Group { children, .. } => children.iter_mut().try_for_each(|c| each_text(c, f)),
        _ => Ok(()),
    }
}

/// Draws every text layer of `s` whose pixels are not its settings' at `fmt`.
pub(super) fn sync_texts(s: &mut [Layer], fmt: PixelFormat) -> Result<(), ImagingError> {
    s.iter_mut().try_for_each(|l| each_text(l, &mut |t| t.sync(fmt)))
}

/// Every text layer in `s` (all the way down), with its id.
pub(super) fn texts_in(s: &[Layer], out: &mut Vec<(LayerId, TextLayer)>) {
    for l in s {
        if let Content::Text(t) = &l.content {
            out.push((l.id, t.clone()));
        }
        texts_in(l.children(), out);
    }
}

/// Fails for a text layer: tools that change pixels need it rasterized first.
pub(super) fn not_text(l: &Layer) -> Result<(), ImagingError> {
    if matches!(l.content, Content::Text(_)) {
        Err(ImagingError::invalid(format!("layer {} is a text layer: rasterize it first", l.id.0)))
    } else {
        Ok(())
    }
}

impl Document {
    /// Replaces a text layer's text and settings (checked, then drawn); fails for a layer that is not a text layer,
    /// settings out of their ranges and pixels past the limits, changing nothing then.
    pub fn set_text(&mut self, id: LayerId, text: TextLayer) -> Result<(), ImagingError> {
        let l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        if !matches!(l.content, Content::Text(_)) {
            return Err(ImagingError::invalid(format!("layer {} is not a text layer", id.0)));
        }
        self.edit(id, |l| l.content = Content::Text(text))
    }

    /// Turns a text layer into a pixel layer of what it draws (the same pixels at the same place).
    pub fn rasterize(&mut self, id: LayerId) -> Result<(), ImagingError> {
        let l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        let Content::Text(t) = &l.content else {
            return Err(ImagingError::invalid(format!("layer {} is not a text layer", id.0)));
        };
        let (raster, x, y) = t.drawn().map(|(r, x, y)| (r.clone(), x, y)).expect("a document's text layers are drawn");
        self.edit(id, |l| l.content = Content::Pixels { raster, x, y })
    }
}

#[cfg(test)]
#[path = "text_fonts_tests.rs"]
mod fonts_tests;
