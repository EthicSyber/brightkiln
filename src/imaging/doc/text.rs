//! Text layers (0.34): text of one font, size and colour in several lines, drawn from the font's outlines
//! through brightkiln's own rasterizer, and the fonts they use.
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
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

/// The largest font file read.
const MAX_FONT_BYTES: usize = 64 << 20;
/// The most characters a text layer holds.
const MAX_CHARS: usize = 65_536;
/// The most lines.
const MAX_LINES: usize = 4096;
/// Sizes in pixels per em.
const MIN_SIZE: f64 = 0.5;
const MAX_SIZE: f64 = 4096.0;
/// The largest line spacing.
const MAX_SPACING: f64 = 16.0;
/// The largest magnitude of a placement's numbers.
const MAX_PLACEMENT: f64 = 1_073_741_824.0;
/// The smallest magnitude of a placement's determinant.
const MIN_DET: f64 = 1e-9;
/// The largest side and area of a text layer's pixels.
const MAX_SIDE: i64 = 32_768;
const MAX_AREA: i64 = 1 << 26;
/// The most points a glyph's outline may have (more: it draws nothing).
const MAX_GLYPH_POINTS: usize = 65_535;
/// The most points a text layer's flattened glyphs may have in all.
const MAX_POINTS: usize = 1 << 22;
/// The most points the tiles' fills may visit in all (each tile fills the glyphs whose bounds reach it).
const MAX_WORK: u64 = 1 << 26;
/// Glyphs and characters a font keeps, each.
const MAX_CACHE: usize = 4096;

/// Where a text layer's lines start, about the placement's origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextAlign {
    /// Lines start at the origin (the default).
    #[default]
    Left,
    /// Lines are centred on it.
    Centre,
    /// Lines end at it.
    Right,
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

/// What a font keeps of the glyphs it read.
#[derive(Default)]
struct Cache {
    chars: HashMap<char, (u16, f64)>,
    glyphs: HashMap<u16, Arc<Vec<Seg>>>,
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

    /// The shared bytes (for counting them once).
    pub(crate) fn shared(&self) -> &Arc<[u8]> {
        &self.0.data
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

    /// A character's glyph and advance (font units).
    fn char_glyph(&self, ch: char) -> (u16, f64) {
        if let Some(v) = self.cache().chars.get(&ch) {
            return *v;
        }
        let g = self.reader.glyph(ch).unwrap_or(font::GlyphId(0));
        let v = (g.0, f64::from(self.reader.advance(g)));
        let mut c = self.cache();
        if c.chars.len() >= MAX_CACHE {
            c.chars.clear();
        }
        c.chars.insert(ch, v);
        v
    }

    /// A glyph's outline (empty when it has none, or the reader fails on it, or it is too large).
    fn outline(&self, g: u16) -> Arc<Vec<Seg>> {
        if let Some(v) = self.cache().glyphs.get(&g) {
            return v.clone();
        }
        let segs = self
            .reader
            .outline_for_text_layers(font::GlyphId(g))
            .ok()
            .and_then(|o| segments(o.segments()))
            .unwrap_or_default();
        let v = Arc::new(segs);
        let mut c = self.cache();
        if c.glyphs.len() >= MAX_CACHE {
            c.glyphs.clear();
        }
        c.glyphs.insert(g, v.clone());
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

/// A text layer's settings, and (in a document) the pixels they draw.
///
/// Make one with [`TextLayer::new`], set its fields, and add it with [`Layer::text`]. Two text layers are equal
/// when their settings are. A document draws a text layer whenever its settings (or the document's depth) change,
/// so what it shows is always its settings' drawing ([`TextLayer::drawn`]), by the rule below; it then draws,
/// clips and masks as a pixel layer of those pixels. 0.35's text engine will draw the same settings again,
/// changing their pixels on purpose.
///
/// # The drawing rule
///
/// With `s = size / units_per_em` and the font's ascent `A`, descent `D` and line gap `G` (font units: `hhea`'s,
/// or `OS/2`'s typographic values when the font asks for them), the line height is
/// `L = (A + D + G) · s · line_spacing` and line `i` (lines break at `\n` only) has its baseline at
/// `y_i = A · s + i · L` in text space (y down). Each character takes the glyph the font's character map gives
/// (glyph 0 when it has none) and its advance from `hmtx` (no kerning or shaping). A line's width `W` is the sum
/// of its advances times `s`, added from 0 in order, and so is each glyph's pen offset `c_k` (the advances before
/// it); the line starts at `x_0 = 0` (left), `−W / 2` (centre) or `−W` (right), so the placement's origin is the
/// alignment point at the top of the first line. A glyph's outline point `(u, v)` (font units, y up, unhinted, the
/// font's default instance) goes to `placement(x_0 + c_k + u · s, y_i − v · s)` in 64-bit floats, then to a
/// 32-bit float as [`Path`] takes it; each glyph is one [`Path`] of its contours (lines, quadratic and cubic
/// curves, flattened as `Path` does).
///
/// The layer's pixels cover the union of the glyphs' [`Path::bounds`] (none: an empty raster at the origin). Each
/// of its tiles is drawn on its own: the glyphs whose bounds reach the tile, filled together by the nonzero rule
/// over the tile's rectangle ([`path::coverage`](crate::imaging::path::coverage)'s rule: antialiased, the
/// winding-weighted area capped at 1; or not, 1 where the winding number at the centre is not 0). With the colour
/// rounded to the document's codes `(R, G, B, A)` (`round(v · 255)` or `round(v · 65535)`), a pixel of coverage
/// `c` is `(R, G, B, round(A · c))`, and all zero when that alpha is 0.
///
/// # Fonts
///
/// [`TextFont::builtin`] is brightkiln's own font, bk_sans (printable ASCII, the arrows ← ↑ → ↓ and −; licensed as
/// brightkiln is); [`TextFont::from_bytes`] reads a TrueType or OpenType file (one face of a collection). A font's
/// bytes are shared by every layer and step using it. Fonts are read by brightkiln's own font reader
/// ([`font`](crate::font)), taking what text layers need from a damaged font where it can (`maxp` missing, `hmtx`
/// cut short, glyphs bounded by `loca`): a glyph it cannot read draws nothing. A document's font that the reader
/// cannot read at all opens with bk_sans standing in ([`TextFont::is_stand_in`]): the layer draws with bk_sans's
/// glyphs and metrics, and the file's bytes are kept and saved unchanged.
#[derive(Clone)]
#[non_exhaustive]
pub struct TextLayer {
    /// The text: lines break at `\n` (no other control character is allowed).
    pub text: String,
    /// The font (default the built-in one).
    pub font: TextFont,
    /// The size in pixels per em, 0.5 to 4096 (default 32).
    pub size: f64,
    /// The colour, straight RGBA 0 to 1 (default opaque black).
    pub color: [f32; 4],
    /// The line height as a factor of the font's (ascent, descent and line gap), 0 to 16 (default 1).
    pub line_spacing: f64,
    /// Where lines start about the origin (default left).
    pub align: TextAlign,
    /// Text space (pixels, y down, the origin at the top of the first line) to canvas (default the identity).
    /// Its numbers are finite, at most 2³⁰ in magnitude, and its determinant at least 1e-9 in magnitude.
    pub placement: Affine,
    /// Antialiased (default `true`).
    pub antialias: bool,
    drawn: Option<Arc<Drawn>>,
}

/// The pixels a text layer's settings drew, at a format.
struct Drawn {
    of: TextLayer,
    fmt: PixelFormat,
    raster: Raster,
    x: i32,
    y: i32,
}

impl PartialEq for TextLayer {
    fn eq(&self, o: &TextLayer) -> bool {
        self.text == o.text
            && self.font == o.font
            && self.size == o.size
            && self.color == o.color
            && self.line_spacing == o.line_spacing
            && self.align == o.align
            && self.placement == o.placement
            && self.antialias == o.antialias
    }
}

impl fmt::Debug for TextLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextLayer")
            .field("text", &self.text)
            .field("font", &self.font)
            .field("size", &self.size)
            .field("color", &self.color)
            .field("line_spacing", &self.line_spacing)
            .field("align", &self.align)
            .field("placement", &self.placement)
            .field("antialias", &self.antialias)
            .finish()
    }
}

/// One line of a [`TextLayout`], in text space.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextLine {
    /// Where the line starts in the text (a byte offset).
    pub start: usize,
    /// Where it ends (before its `\n`, or the end of the text).
    pub end: usize,
    /// The left edge (`x_0`).
    pub x: f64,
    /// Its width (`W`).
    pub width: f64,
    /// Its baseline.
    pub baseline: f64,
    /// The caret positions: `x_0 + c_k` before each character and the line's end, one more than its characters.
    pub carets: Vec<f64>,
}

/// Where a text layer's lines go in text space (pixels, y down, before the placement).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextLayout {
    /// The lines, top to bottom.
    pub lines: Vec<TextLine>,
    /// The font's ascent at the size (`A · s`).
    pub ascent: f64,
    /// Its descent (`D · s`).
    pub descent: f64,
    /// The distance between baselines (`L`).
    pub line_height: f64,
}

/// A glyph placed in text space: its pen position on the baseline.
struct Placed {
    glyph: u16,
    x: f64,
    baseline: f64,
}

impl TextLayer {
    /// A text layer of `text` with the default settings (the built-in font at 32 pixels, opaque black, left
    /// aligned, at the canvas's origin).
    pub fn new(text: &str) -> TextLayer {
        TextLayer {
            text: text.to_string(),
            font: TextFont::builtin(),
            size: 32.0,
            color: [0.0, 0.0, 0.0, 1.0],
            line_spacing: 1.0,
            align: TextAlign::Left,
            placement: Affine::IDENTITY,
            antialias: true,
            drawn: None,
        }
    }

    /// Checks the settings: at most 65 536 characters and 4096 lines, no control character but `\n`, and the
    /// ranges the fields give.
    pub fn check(&self) -> Result<(), ImagingError> {
        let bad = |m: &str| Err(ImagingError::invalid(m));
        let mut chars = 0usize;
        let mut lines = 1usize;
        for c in self.text.chars() {
            chars += 1;
            if c == '\n' {
                lines += 1;
            } else if c.is_control() {
                return bad("a text layer's text holds no control characters but line breaks");
            }
        }
        if chars > MAX_CHARS {
            return Err(ImagingError::limit("a text layer holds at most 65536 characters"));
        }
        if lines > MAX_LINES {
            return Err(ImagingError::limit("a text layer holds at most 4096 lines"));
        }
        if !(self.size.is_finite() && (MIN_SIZE..=MAX_SIZE).contains(&self.size)) {
            return bad("a text layer's size is 0.5 to 4096 pixels");
        }
        if !(self.line_spacing.is_finite() && (0.0..=MAX_SPACING).contains(&self.line_spacing)) {
            return bad("a text layer's line spacing is 0 to 16");
        }
        super::paint::check_color(&self.color)?;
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

    /// Where the lines and carets go (checks the settings first).
    pub fn layout(&self) -> Result<TextLayout, ImagingError> {
        self.check()?;
        Ok(self.lay_out().1)
    }

    /// The pixels the settings draw and their top-left corner on the canvas, when the layer is in a document (a
    /// layer read from one always has them).
    pub fn drawn(&self) -> Option<(&Raster, i32, i32)> {
        self.drawn.as_ref().map(|d| (&d.raster, d.x, d.y))
    }

    /// The glyphs placed, and the layout.
    fn lay_out(&self) -> (Vec<Placed>, TextLayout) {
        let face = &self.font.0;
        let s = self.size / face.upem;
        let line_height = (face.ascent + face.descent + face.gap) * s * self.line_spacing;
        let mut placed = Vec::new();
        let mut lines = Vec::new();
        let mut start = 0usize;
        for (i, line) in self.text.split('\n').enumerate() {
            let baseline = face.ascent * s + i as f64 * line_height;
            let glyphs: Vec<(u16, f64)> = line.chars().map(|c| face.char_glyph(c)).collect();
            let mut pens = Vec::with_capacity(glyphs.len() + 1);
            let mut w = 0.0f64;
            for (_, a) in &glyphs {
                pens.push(w);
                w += a * s;
            }
            pens.push(w);
            let x0 = match self.align {
                TextAlign::Left => 0.0,
                TextAlign::Centre => -w / 2.0,
                TextAlign::Right => -w,
            };
            for ((g, _), c) in glyphs.iter().zip(&pens) {
                placed.push(Placed { glyph: *g, x: x0 + c, baseline });
            }
            let end = start + line.len();
            lines.push(TextLine {
                start,
                end,
                x: x0,
                width: w,
                baseline,
                carets: pens.iter().map(|c| x0 + c).collect(),
            });
            start = end + 1;
        }
        let layout = TextLayout { lines, ascent: face.ascent * s, descent: face.descent * s, line_height };
        (placed, layout)
    }

    /// The glyphs as paths on the canvas, each with its bounds.
    fn paths(&self) -> Result<Vec<(Path, Rect)>, ImagingError> {
        let (placed, _) = self.lay_out();
        let face = &self.font.0;
        let s = self.size / face.upem;
        let p = self.placement;
        let mut out = Vec::new();
        let mut total = 0usize;
        for g in &placed {
            let segs = face.outline(g.glyph);
            if segs.is_empty() {
                continue;
            }
            let at = |q: [f64; 2]| -> [f32; 2] {
                let (x, y) = p.apply(g.x + q[0] * s, g.baseline - q[1] * s);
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
            if path.check().is_err() {
                return Err(ImagingError::limit("a text layer's glyphs would lie too far out (past 2^24 pixels)"));
            }
            total += path.len();
            if total > MAX_POINTS {
                return Err(ImagingError::limit("a text layer's glyphs are too complex to draw"));
            }
            if let Some(b) = path.bounds() {
                out.push((path, b));
            }
        }
        Ok(out)
    }

    /// The pixels the settings draw at `fmt` (the rule of [`TextLayer`]'s documentation), and their corner.
    fn draw(&self, fmt: PixelFormat) -> Result<(Raster, i32, i32), ImagingError> {
        self.check()?;
        let paths = self.paths()?;
        let Some(first) = paths.first().map(|p| p.1) else { return Ok((Raster::new(0, 0, fmt)?, 0, 0)) };
        let end = |r: &Rect| (r.x as i64 + r.w as i64, r.y as i64 + r.h as i64);
        let (mut x0, mut y0) = (first.x as i64, first.y as i64);
        let (mut x1, mut y1) = end(&first);
        for (_, b) in &paths {
            let (bx, by) = end(b);
            (x0, y0, x1, y1) = (x0.min(b.x as i64), y0.min(b.y as i64), x1.max(bx), y1.max(by));
        }
        let (w, h) = (x1 - x0, y1 - y0);
        if w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_AREA {
            return Err(ImagingError::limit(format!(
                "a text layer would draw {w} x {h} pixels (at most 32768 a side and 2^26 in all)"
            )));
        }
        // what filling costs: each glyph's points once for every tile its bounds reach
        let t = crate::imaging::TILE as i64;
        let work = paths.iter().fold(0u64, |acc, (p, b)| {
            let tx = (b.x as i64 + b.w as i64 - 1 - x0).div_euclid(t) - (b.x as i64 - x0).div_euclid(t) + 1;
            let ty = (b.y as i64 + b.h as i64 - 1 - y0).div_euclid(t) - (b.y as i64 - y0).div_euclid(t) + 1;
            acc.saturating_add((p.len() as u64).saturating_mul((tx * ty) as u64))
        });
        if work > MAX_WORK {
            return Err(ImagingError::limit("a text layer's glyphs are too complex to draw at this size"));
        }
        let shell = Raster::shell(w as u32, h as u32, fmt)?;
        let wide = fmt.depth == Depth::U16;
        let top: f32 = if wide { 65535.0 } else { 255.0 };
        let code = |v: f32| (v.clamp(0.0, 1.0) * top).round() as u32;
        let [r, g, b, a] = self.color.map(code);
        let bpp = fmt.bytes_per_pixel();
        let aa = self.antialias;
        let tiles = Runner::new(0).items(shell.tile_count(), |t| {
            let lr = shell.tile_rect(t);
            let cr = Rect { x: (x0 + lr.x as i64) as i32, y: (y0 + lr.y as i64) as i32, w: lr.w, h: lr.h };
            let reach: Vec<&Path> = paths.iter().filter(|(_, b)| meets(b, &cr)).map(|(p, _)| p).collect();
            if reach.is_empty() {
                return Ok(None);
            }
            let row = lr.w as usize * bpp;
            let mut buf = vec![0u8; row * lr.h as usize];
            let mut any = false;
            rows_of(&reach, cr, aa, |y, cov| {
                let line = &mut buf[y * row..(y + 1) * row];
                for (px, &c) in line.chunks_mut(bpp).zip(cov) {
                    let al = (a as f64 * c as f64).round() as u32;
                    if al == 0 {
                        continue;
                    }
                    any = true;
                    if wide {
                        for (k, v) in [r, g, b, al].into_iter().enumerate() {
                            px[2 * k..2 * k + 2].copy_from_slice(&(v as u16).to_ne_bytes());
                        }
                    } else {
                        px.copy_from_slice(&[r as u8, g as u8, b as u8, al as u8]);
                    }
                }
                Ok(())
            })?;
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
