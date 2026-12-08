#![forbid(unsafe_code)]
//! brightkiln's own font reader: TrueType and OpenType files, read in-house.
//!
//! A [`Face`] is one face of a font file: a `.ttf` or `.otf` file holds one, a collection (`.ttc`, `.otc`) holds
//! several ([`face_count`]). A face gives its metrics ([`Face::line_metrics`], [`Face::info`]), its names
//! ([`Face::names`]), the glyph for a character ([`Face::glyph`], [`Face::variant_glyph`]), each glyph's advance
//! and outline ([`Face::advance`], [`Face::outline`]), and the bytes of any table ([`Face::table`]).
//!
//! ```
//! use brightkiln::font::{Face, Segment};
//!
//! let face = Face::new(brightkiln::Font::builtin_bytes(), 0).unwrap();
//! assert_eq!(face.units_per_em(), 1000);
//! let a = face.glyph('a').unwrap();
//! assert_eq!(face.advance(a), 575);
//! let outline = face.outline(a).unwrap();
//! assert!(matches!(outline.segments()[0], Segment::Move(_)));
//! assert_eq!(face.glyph('\u{4E00}'), None); // bk_sans has no CJK
//! ```
//!
//! # What is read
//!
//! - **Files**: TrueType (`00 01 00 00` or `true`), OpenType with CFF outlines (`OTTO`) and collections (`ttcf`).
//!   WOFF and WOFF2 files are refused as unsupported (they come with Type II).
//! - **Tables**: `head`, `hhea`, `maxp` and `hmtx` are required; `cmap`, `name`, `OS/2` and `post` are read when
//!   present; `glyf` and `loca` give TrueType outlines, `CFF ` gives CFF ones (`CFF2` is not read yet). A table is
//!   found as FreeType-compatible readers find it: by a binary search of the directory when its tags are in strictly
//!   increasing order, else the first record with the tag; a record at offset 0 or reaching past the end of the
//!   file is no table.
//! - **Characters** (`cmap`): formats 0, 4, 6, 12 and 13, and format 14 for variation sequences. The subtable used
//!   is the first, in the file's order, of: a full-repertoire Unicode one (platform 3 encoding 10, or platform 0
//!   encoding 4 or 6); a BMP Unicode one (platform 3 encoding 1, or platform 0 encodings 0 to 3); a Windows symbol
//!   one (platform 3 encoding 0), where a character U+0000 to U+00FF not found is looked up again at U+F000 more;
//!   a Mac Roman one (platform 1 encoding 0), looked up by the character's Mac Roman code. A glyph id of 0, or not
//!   below the face's glyph count, maps to nothing.
//! - **Line metrics**: `OS/2`'s typographic ascender, descender and line gap when its `USE_TYPO_METRICS` flag is
//!   set and the ascender is not 0, else `hhea`'s.
//! - **Outlines** (`glyf`): font units, y up, unhinted, the default instance of a variable font. Composite glyphs
//!   are built as FreeType builds them: a component's points times its scale or 2×2 matrix (F2Dot14 values, each
//!   product rounded to a whole unit, `(p·m + 0x8000 − [p·m < 0]) >> 16` on the 16.16 value), then moved by its
//!   offset (times the matrix's column lengths, approximated as FreeType does, when the scaled-offset flag is set
//!   alone) or by the difference of its matched points. Contours become segments as FreeType decomposes them: a
//!   contour starts at its first on-curve point when that is its first point; else at its last point, when that
//!   one is on the curve (which is then not repeated); else at the midpoint of the last and first points; two
//!   off-curve points in a row have an on-curve point at their midpoint; every contour ends with
//!   [`Segment::Close`], after a curve back to its start when its last point is off the curve. Before loading, a
//!   glyph's components are walked by their flags and glyph ids alone, and fail when one names a glyph that cannot
//!   be read; a component cut short ends the glyph there, and contour ends past a glyph's end give it no points.
//! - **Outlines** (`CFF `): Type 2 charstrings with local and global subroutines, CID-keyed fonts (each glyph's
//!   Font DICT from `FDSelect` formats 0, 3 and 4, with its own Private DICT and subroutines), `seac` accents
//!   (explicit, or `endchar` with four operands; base and accent found through StandardEncoding and the charset),
//!   the flex operators, Type 1 flex through `callothersubr`, and `div`; hints are skipped (only counted, for the
//!   length of hint masks), unknown operators clear the stack, and a charstring without `endchar` ends as if it had
//!   one. Points are in whole font units, as FreeType's unhinted CFF loading gives them: each coordinate's 16.16
//!   value times 1/64, its last 10 bits dropped, then the font matrix (the Top DICT's, concatenated with the Font
//!   DICT's, normalized) and, when that matrix's em is not `head`'s, the scale between them. Contours that draw
//!   nothing and lines of no length are left out, as FreeType leaves them. Limits: 513 operands, subroutines (and
//!   `seac` components) nested 10 deep, one `seac` level, 1 048 576 operators and operands and 262 144 segments a
//!   glyph.
//!
//! - **Kerning** ([`Face::kerning`]): from GPOS when the `kern` feature of its script (`latn`, else DFLT, else
//!   the first script listed; that script's default language system, with its required feature) lists lookups.
//!   [`Face::kerning_for`] and [`Face::kerner`] take the text's script: the first of its OpenType tags the face
//!   lists ([`Script::opentype_tags`](crate::unicode::Script::opentype_tags): `dev2` before `deva`), else DFLT,
//!   else no GPOS script (the `kern` table then); scripts without tags of their own (Common, Inherited, Unknown)
//!   kern as [`Face::kerning`] does. Then:
//!   those lookups, each once and in lookup-list order, each adding its values. A lookup's pair adjustment
//!   subtables (type 2, or type 9 extensions of it) are tried in order until one applies: format 1 when the first
//!   glyph is covered and the pair is listed; format 2 when the first glyph is covered and both glyphs' classes are
//!   below the class counts (the record applies even when all zero). The first glyph's x advance and the second
//!   glyph's x placement and x advance are taken; y values and device tables are not (default instance, unhinted),
//!   nor FeatureVariations. Without GPOS kerning: the `kern` table's format 0 subtables (Microsoft or Apple
//!   headers) that are horizontal, not minimum and not cross-stream (Apple: nor variation), their values added (a
//!   Microsoft subtable with the override bit replaces the sum so far). Pairs and coverage are found by binary
//!   search, as the tables are sorted.
//!
//! Nothing here panics on any input: a damaged file gives a [`FontError`] when the face is read, or when a glyph
//! is.

mod cff;
mod cmap;
mod glyf;
mod kern;
mod read;
mod synth;
#[cfg(test)]
pub(crate) use synth::shear;
#[cfg(test)]
pub(crate) mod stored;
#[cfg(test)]
mod tests;

use crate::unicode::Script;
use read::Bytes;
use std::fmt;
use std::sync::{Arc, Mutex};

/// A glyph's id within its face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphId(pub u16);

/// What went wrong reading a font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontErrorKind {
    /// The bytes are not a font file brightkiln reads.
    NotAFont,
    /// The file has no face of that index.
    NoSuchFace,
    /// The face has no glyph of that id.
    NoSuchGlyph,
    /// A table or glyph is cut short or inconsistent.
    Damaged,
    /// A valid font in a form not read yet (WOFF, CFF2 outlines, ...).
    Unsupported,
    /// A glyph goes past a limit (too many points, contours or nested components).
    Limit,
}

/// An error reading a font: its kind and a message saying what was wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontError {
    kind: FontErrorKind,
    message: String,
}

impl FontError {
    pub(crate) fn new(kind: FontErrorKind, message: impl Into<String>) -> FontError {
        FontError { kind, message: message.into() }
    }

    fn damaged(what: &str) -> FontError {
        FontError::new(FontErrorKind::Damaged, format!("damaged font: {what}"))
    }

    /// The kind of error.
    pub fn kind(&self) -> FontErrorKind {
        self.kind
    }

    /// What was wrong.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FontError {}

/// The lines of a face, in font units: the ascent above the baseline, the descent below it (positive downwards)
/// and the extra gap between lines (see the module's "Line metrics").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LineMetrics {
    /// Above the baseline.
    pub ascent: i32,
    /// Below the baseline, positive downwards.
    pub descent: i32,
    /// Between one line's descent and the next one's ascent.
    pub line_gap: i32,
}

/// What a face says about itself (`head`, `OS/2`, `post`), in font units. Values a face lacks are the defaults
/// listed.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FaceInfo {
    /// `OS/2` weight class, 1 to 1000 (400 when missing or 0; values above 1000 are taken as 1000).
    pub weight: u16,
    /// `OS/2` width class, 1 (ultra-condensed) to 9 (ultra-expanded) (5 when missing or out of range).
    pub width: u16,
    /// Italic (`OS/2` fsSelection bit 0, or `head` macStyle bit 1).
    pub italic: bool,
    /// Oblique (`OS/2` fsSelection bit 9).
    pub oblique: bool,
    /// Bold (`OS/2` fsSelection bit 5, or `head` macStyle bit 0).
    pub bold: bool,
    /// Every glyph has the same advance (`post` isFixedPitch).
    pub monospace: bool,
    /// Degrees counter-clockwise from vertical of the slant (`post`; 0 when missing).
    pub italic_angle: f32,
    /// Height of lowercase letters (`OS/2` version 2 and later), if given.
    pub x_height: Option<i32>,
    /// Height of capitals (`OS/2` version 2 and later), if given.
    pub cap_height: Option<i32>,
    /// Underline position (top edge, y up) and thickness (`post`; `None` when missing).
    pub underline: Option<(i32, i32)>,
    /// Strikeout position (top edge, y up) and thickness (`OS/2`; `None` when missing).
    pub strikeout: Option<(i32, i32)>,
    /// The bounds of all glyphs, `[x_min, y_min, x_max, y_max]` (`head`).
    pub bounds: [i32; 4],
}

/// A face's names, from its `name` table: English (United States) Windows names first, then any other Windows
/// Unicode name, then Unicode-platform names, then Mac Roman ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FaceNames {
    /// Family (name 1).
    pub family: Option<String>,
    /// Subfamily, such as "Bold Italic" (name 2).
    pub subfamily: Option<String>,
    /// Full name (name 4).
    pub full_name: Option<String>,
    /// PostScript name (name 6).
    pub postscript_name: Option<String>,
    /// Typographic family, for families of more than four styles (name 16).
    pub typographic_family: Option<String>,
    /// Typographic subfamily (name 17).
    pub typographic_subfamily: Option<String>,
}

/// The kerning of a pair of glyphs, in font units (see the module's "Kerning"): what a layout adds when the second
/// glyph follows the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Kerning {
    /// Added to the first glyph's advance (the usual kerning: negative brings the pair closer).
    pub left_advance: i32,
    /// Moves the second glyph along x, without moving the glyphs after it.
    pub right_offset: i32,
    /// Added to the second glyph's advance.
    pub right_advance: i32,
}

/// Where a face's outlines come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutlineFormat {
    /// `glyf` and `loca` (quadratic curves).
    TrueType,
    /// `CFF ` (cubic curves).
    Cff,
    /// `CFF2` (cubic curves, variable).
    Cff2,
    /// No outlines (a bitmap-only font, say).
    None,
}

/// One step of an outline, in font units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    /// Start a contour at a point.
    Move([f32; 2]),
    /// A straight line to a point.
    Line([f32; 2]),
    /// A quadratic curve: control point, end point.
    Quad([f32; 2], [f32; 2]),
    /// A cubic curve: two control points, end point.
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    /// Close the contour (a straight line back to its start, if not there).
    Close,
}

/// A glyph's outline: contours of [`Segment`]s, each starting with a `Move` and ending with a `Close`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    segments: Vec<Segment>,
}

impl Outline {
    /// The segments in order.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Whether the glyph has no contours (a space, say).
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// The smallest box around every point, control points included: `[x_min, y_min, x_max, y_max]`, or `None`
    /// for an empty outline.
    pub fn control_bounds(&self) -> Option<[f32; 4]> {
        let mut b: Option<[f32; 4]> = None;
        let mut add = |p: &[f32; 2]| {
            let v = b.get_or_insert([p[0], p[1], p[0], p[1]]);
            *v = [v[0].min(p[0]), v[1].min(p[1]), v[2].max(p[0]), v[3].max(p[1])];
        };
        for s in &self.segments {
            match s {
                Segment::Move(p) | Segment::Line(p) => add(p),
                Segment::Quad(c, p) => {
                    add(c);
                    add(p)
                }
                Segment::Cubic(c0, c1, p) => {
                    add(c0);
                    add(c1);
                    add(p)
                }
                Segment::Close => {}
            }
        }
        b
    }
}

/// A table's place in the file's bytes.
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    start: usize,
    len: usize,
}

#[derive(Default)]
struct Tables {
    head: Span,
    hhea: Span,
    maxp: Span,
    hmtx: Span,
    cmap: Option<Span>,
    name: Option<Span>,
    os2: Option<Span>,
    post: Option<Span>,
    glyf: Option<Span>,
    loca: Option<Span>,
    cff: Option<Span>,
    cff2: Option<Span>,
    gpos: Option<Span>,
    kern: Option<Span>,
}

struct Inner {
    data: Arc<[u8]>,
    index: u32,
    directory: usize,
    tables: Tables,
    upem: u16,
    glyphs: u16,
    long_metrics: u16,
    long_loca: bool,
    line: LineMetrics,
    info: FaceInfo,
    cmap: cmap::Cmap,
    /// The `CFF ` table read for outlines (`None` without one); its errors come with each outline.
    cff: Option<Result<cff::Cff, FontError>>,
    kerning: Arc<kern::Source>,
    /// Kerning by script ([`Face::kerner`]), read when first asked for.
    script_kerning: Mutex<Vec<(Script, Arc<kern::Source>)>>,
}

/// A face's kerning for one script ([`Face::kerner`]): kerns any number of glyph pairs without looking the
/// script's lookups up again. Cloning shares them.
#[derive(Clone)]
pub struct Kerner {
    face: Face,
    source: Arc<kern::Source>,
}

impl fmt::Debug for Kerner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Kerner({:?})", self.face)
    }
}

impl Kerner {
    /// The kerning of `first` followed by `second` (see [`Face::kerning`]).
    pub fn kerning(&self, first: GlyphId, second: GlyphId) -> Kerning {
        self.source.kerning(&self.face.0.data, first.0, second.0)
    }
}

/// One face of a TrueType or OpenType file (see the [module](self) documentation). Cloning shares the bytes.
#[derive(Clone)]
pub struct Face(Arc<Inner>);

impl fmt::Debug for Face {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Face({} bytes, face {}, {} glyphs)", self.0.data.len(), self.0.index, self.0.glyphs)
    }
}

/// The most faces a collection may list.
const MAX_FACES: u32 = 65_536;

/// Where each face's table directory starts.
fn directories(data: &[u8]) -> Result<Vec<usize>, FontError> {
    let b = Bytes(data);
    let not_font = || FontError::new(FontErrorKind::NotAFont, "not a TrueType or OpenType file");
    match b.slice(0, 4).ok_or_else(not_font)?.0 {
        [0, 1, 0, 0] | b"true" | b"OTTO" => Ok(vec![0]),
        b"ttcf" => {
            let count = b.u32(8).ok_or_else(|| FontError::damaged("the collection header is cut short"))?;
            if count == 0 || count > MAX_FACES {
                return Err(FontError::damaged("the collection lists no faces, or too many"));
            }
            (0..count as usize)
                .map(|i| {
                    b.u32(12 + i * 4)
                        .map(|o| o as usize)
                        .ok_or_else(|| FontError::damaged("the collection's face list is cut short"))
                })
                .collect()
        }
        b"wOFF" | b"wOF2" => Err(FontError::new(
            FontErrorKind::Unsupported,
            "WOFF and WOFF2 fonts are not read yet (Type II reads them)",
        )),
        _ => Err(not_font()),
    }
}

/// Finds a table's record as FreeType-compatible readers do: by binary search when the directory's tags are in
/// strictly increasing order, else the first record with the tag; a record at offset 0, or reaching past the end of
/// the file, is no table.
fn find_table(data: &[u8], records: Bytes<'_>, tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = records.len() / 16;
    let tag_at = |i: usize| records.0[i * 16..i * 16 + 4].try_into().unwrap_or([0u8; 4]);
    let sorted = (1..n).all(|i| tag_at(i - 1) < tag_at(i)) && (n == 0 || tag_at(0) > [0u8; 4]);
    let i = if sorted {
        // Tags strictly increasing: the one match, if any.
        let (mut lo, mut hi) = (0, n);
        loop {
            if lo >= hi {
                return None;
            }
            let mid = (lo + hi) / 2;
            match tag_at(mid).cmp(tag) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => break mid,
            }
        }
    } else {
        (0..n).find(|&i| tag_at(i) == *tag)?
    };
    let (start, len) = (records.u32(i * 16 + 8)? as usize, records.u32(i * 16 + 12)? as usize);
    if start == 0 {
        return None;
    }
    let end = start.checked_add(len)?;
    (end <= data.len()).then_some((start, len))
}

/// How many faces a font file holds: 1 for a `.ttf` or `.otf` file, the count listed for a collection.
///
/// ```
/// assert_eq!(brightkiln::font::face_count(brightkiln::Font::builtin_bytes()).unwrap(), 1);
/// assert!(brightkiln::font::face_count(b"not a font").is_err());
/// ```
pub fn face_count(data: &[u8]) -> Result<u32, FontError> {
    directories(data).map(|d| d.len() as u32)
}

impl Face {
    /// Reads face `index` (0 for a single font) of a font file. The bytes are kept (shared, not copied, when
    /// given as an `Arc<[u8]>`).
    ///
    /// Fails when the bytes are not a font file, the file has no such face, a required table (`head`, `hhea`,
    /// `maxp`, `hmtx`) is missing or cut short, the face has no glyphs or no horizontal metrics, its `glyf` has no
    /// `loca`, or its `loca` format is not 0 or 1.
    pub fn new(data: impl Into<Arc<[u8]>>, index: u32) -> Result<Face, FontError> {
        Face::open(data.into(), index, false)
    }

    fn open(data: Arc<[u8]>, index: u32, for_text: bool) -> Result<Face, FontError> {
        let dirs = directories(&data)?;
        let directory = *dirs.get(index as usize).ok_or_else(|| {
            FontError::new(FontErrorKind::NoSuchFace, format!("the file has no face {index} ({} faces)", dirs.len()))
        })?;
        let inner = Self::read(&data, directory, for_text)?;
        Ok(Face(Arc::new(Inner { data, index, directory, ..inner })))
    }

    /// Reads the face; `for_text` (text layers, [`Face::for_text_layers`]) asks less of damaged files: `maxp` may be
    /// missing, `hmtx` cut short, the face without glyphs, and a `loca` format other than 1 is the short one.
    fn read(data: &Arc<[u8]>, directory: usize, for_text: bool) -> Result<Inner, FontError> {
        let b = Bytes(data);
        let cut = || FontError::damaged("the table directory is cut short");
        let count = b.u16(directory.checked_add(4).ok_or_else(cut)?).ok_or_else(cut)? as usize;
        let records = b.slice(directory + 12, count * 16).ok_or_else(cut)?;
        let get = |t: &[u8; 4]| find_table(data, records, t).map(|(start, len)| Span { start, len });
        let need = |t: &[u8; 4], min: usize| -> Result<Span, FontError> {
            let name = String::from_utf8_lossy(t).trim_end().to_string();
            let s = get(t).ok_or_else(|| FontError::damaged(&format!("it has no `{name}` table")))?;
            if s.len < min {
                return Err(FontError::damaged(&format!("its `{name}` table is cut short")));
            }
            Ok(s)
        };
        let tables = Tables {
            head: need(b"head", 54)?,
            hhea: need(b"hhea", 36)?,
            maxp: if for_text { get(b"maxp").unwrap_or_default() } else { need(b"maxp", 6)? },
            hmtx: need(b"hmtx", 0)?,
            cmap: get(b"cmap"),
            name: get(b"name"),
            os2: get(b"OS/2"),
            post: get(b"post"),
            glyf: get(b"glyf"),
            loca: get(b"loca"),
            cff: get(b"CFF "),
            cff2: get(b"CFF2"),
            gpos: get(b"GPOS"),
            kern: get(b"kern"),
        };
        let t = |s: Span| Bytes(&data[s.start..s.start + s.len]);
        let (head, hhea, maxp) = (t(tables.head), t(tables.hhea), t(tables.maxp));
        let upem = head.u16(18).unwrap_or(0);
        let mut glyphs = maxp.u16(4).unwrap_or(0);
        let long_metrics = hhea.u16(34).unwrap_or(0);
        if glyphs == 0 && !for_text {
            return Err(FontError::damaged("it has no glyphs"));
        }
        if (long_metrics == 0 || tables.hmtx.len < long_metrics as usize * 4) && !for_text {
            return Err(FontError::damaged("it has no horizontal metrics, or they are cut short"));
        }
        let long_loca = match head.i16(50).unwrap_or(-1) {
            0 => false,
            1 => true,
            _ if tables.glyf.is_none() || for_text => false,
            _ => return Err(FontError::damaged("its `loca` format is not 0 or 1")),
        };
        if tables.glyf.is_some() && tables.loca.is_none() && !for_text {
            return Err(FontError::damaged("it has `glyf` outlines but no `loca` table"));
        }
        let mut tables = tables;
        if for_text {
            // Glyphs are bounded by `loca` (or the CFF CharStrings), as they were for swash; a `loca` whose length
            // is not a whole number of entries (or none) gives no TrueType outlines.
            let size = if long_loca { 4 } else { 2 };
            match tables.loca {
                Some(l) if l.len.is_multiple_of(size) => {
                    glyphs = (l.len / size).saturating_sub(1).min(u16::MAX as usize) as u16;
                }
                _ => tables.glyf = None,
            }
        }
        let os2 = tables.os2.map(t);
        let post = tables.post.map(t);
        let hhea_line = LineMetrics {
            ascent: hhea.i16(4).unwrap_or(0) as i32,
            descent: -(hhea.i16(6).unwrap_or(0) as i32),
            line_gap: hhea.i16(8).unwrap_or(0) as i32,
        };
        let line = match os2 {
            Some(o) if o.u16(62).unwrap_or(0) & 0x80 != 0 && o.i16(68).unwrap_or(0) != 0 => {
                match (o.i16(68), o.i16(70), o.i16(72)) {
                    (Some(a), Some(d), Some(g)) => {
                        LineMetrics { ascent: a as i32, descent: -(d as i32), line_gap: g as i32 }
                    }
                    _ => hhea_line,
                }
            }
            _ => hhea_line,
        };
        let mac_style = head.u16(44).unwrap_or(0);
        let selection = os2.and_then(|o| o.u16(62)).unwrap_or(0);
        let os2_v2 = os2.is_some_and(|o| o.u16(0).unwrap_or(0) >= 2 && o.len() >= 96);
        let info = FaceInfo {
            weight: match os2.and_then(|o| o.u16(4)).unwrap_or(400) {
                0 => 400,
                w => w.min(1000),
            },
            width: os2.and_then(|o| o.u16(6)).filter(|w| (1..=9).contains(w)).unwrap_or(5),
            italic: selection & 1 != 0 || mac_style & 2 != 0,
            oblique: selection & 0x200 != 0,
            bold: selection & 0x20 != 0 || mac_style & 1 != 0,
            monospace: post.and_then(|p| p.u32(12)).is_some_and(|v| v != 0),
            italic_angle: post.and_then(|p| p.i32(4)).map_or(0.0, |v| v as f32 / 65536.0),
            x_height: os2.filter(|_| os2_v2).and_then(|o| o.i16(86)).map(i32::from),
            cap_height: os2.filter(|_| os2_v2).and_then(|o| o.i16(88)).map(i32::from),
            underline: post.and_then(|p| Some((p.i16(8)? as i32, p.i16(10)? as i32))),
            strikeout: os2.and_then(|o| Some((o.i16(28)? as i32, o.i16(26)? as i32))),
            bounds: [36, 38, 40, 42].map(|o| head.i16(o).unwrap_or(0) as i32),
        };
        let cmap = cmap::Cmap::find(data, tables.cmap);
        let cff = tables.cff.map(|s| cff::Cff::read(&data[s.start..s.start + s.len]));
        let span = |s: Option<Span>| s.map(|s| (s.start, s.len));
        let kerning = Arc::new(kern::Source::find(data, span(tables.gpos), span(tables.kern), kern::Want::Default));
        Ok(Inner {
            data: data.clone(),
            index: 0,
            directory,
            tables,
            upem,
            glyphs,
            long_metrics,
            long_loca,
            line,
            info,
            cmap,
            cff,
            kerning,
            script_kerning: Mutex::new(Vec::new()),
        })
    }

    fn bytes(&self, s: Span) -> Bytes<'_> {
        Bytes(&self.0.data[s.start..s.start + s.len])
    }

    /// The font file's bytes (the whole file, for a collection).
    pub fn data(&self) -> &[u8] {
        &self.0.data
    }

    /// The shared bytes.
    pub fn shared_data(&self) -> &Arc<[u8]> {
        &self.0.data
    }

    /// The face's index in its file.
    pub fn index(&self) -> u32 {
        self.0.index
    }

    /// The bytes of a table (`b"GPOS"`, say), if the face has it (see the module's "Tables" for which record a
    /// damaged directory gives).
    pub fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        let b = Bytes(&self.0.data);
        let count = b.u16(self.0.directory + 4)? as usize;
        let records = b.slice(self.0.directory + 12, count * 16)?;
        find_table(&self.0.data, records, tag).map(|(s, l)| &self.0.data[s..s + l])
    }

    /// The size of the em in font units (`head`; may be any value the file gives, even 0).
    pub fn units_per_em(&self) -> u16 {
        self.0.upem
    }

    /// How many glyphs the face has (`maxp`; at least 1).
    pub fn glyph_count(&self) -> u16 {
        self.0.glyphs
    }

    /// Ascent, descent and line gap (see the module's "Line metrics").
    pub fn line_metrics(&self) -> LineMetrics {
        self.0.line
    }

    /// Weight, width, style flags and other metrics.
    pub fn info(&self) -> FaceInfo {
        self.0.info
    }

    /// Where the outlines come from.
    pub fn outline_format(&self) -> OutlineFormat {
        let t = &self.0.tables;
        if t.glyf.is_some() {
            OutlineFormat::TrueType
        } else if t.cff.is_some() {
            OutlineFormat::Cff
        } else if t.cff2.is_some() {
            OutlineFormat::Cff2
        } else {
            OutlineFormat::None
        }
    }

    /// The glyph of a character, or `None` when the face has none for it (see the module's "Characters").
    pub fn glyph(&self, ch: char) -> Option<GlyphId> {
        self.0.cmap.glyph(&self.0.data, ch).filter(|g| g.0 != 0 && g.0 < self.0.glyphs)
    }

    /// The glyph of a character followed by a variation selector (U+FE00 to U+FE0F, U+E0100 to U+E01EF), from a
    /// format 14 subtable: its own glyph, the character's usual glyph when the sequence is listed as the default,
    /// or `None` when the sequence is not listed (or the face has no format 14 subtable).
    pub fn variant_glyph(&self, ch: char, selector: char) -> Option<GlyphId> {
        match self.0.cmap.variant(&self.0.data, ch, selector)? {
            cmap::Variant::Default => self.glyph(ch),
            cmap::Variant::Glyph(g) => Some(g).filter(|g| g.0 != 0 && g.0 < self.0.glyphs),
        }
    }

    /// Calls `f` with every character the face maps to a glyph, and the glyph, in the subtable's order.
    pub fn for_each_mapping(&self, mut f: impl FnMut(char, GlyphId)) {
        let glyphs = self.0.glyphs;
        self.0.cmap.for_each(&self.0.data, &mut |ch, g| {
            if g.0 != 0 && g.0 < glyphs {
                f(ch, g)
            }
        });
    }

    /// A glyph's advance width in font units (`hmtx`; glyphs past its long metrics take the last one's).
    pub fn advance(&self, glyph: GlyphId) -> u16 {
        let i = glyph.0.min(self.0.long_metrics.saturating_sub(1)) as usize;
        self.bytes(self.0.tables.hmtx).u16(i * 4).unwrap_or(0)
    }

    /// A glyph's left side bearing in font units (`hmtx`; 0 when the table does not list it).
    pub fn left_side_bearing(&self, glyph: GlyphId) -> i16 {
        let (g, long) = (glyph.0 as usize, self.0.long_metrics as usize);
        let at = if g < long { g * 4 + 2 } else { long * 4 + (g - long) * 2 };
        self.bytes(self.0.tables.hmtx).i16(at).unwrap_or(0)
    }

    /// A glyph's outline (empty for a glyph with no contours). Fails for a glyph id not below
    /// [`glyph_count`](Self::glyph_count), a damaged glyph, one past the limits (TrueType: 65 535 points or contours,
    /// 32 levels of nested components, 65 535 components in all; CFF: see the module's "Outlines"), and outlines not
    /// read yet (CFF2).
    pub fn outline(&self, glyph: GlyphId) -> Result<Outline, FontError> {
        if glyph.0 >= self.0.glyphs {
            return Err(FontError::new(
                FontErrorKind::NoSuchGlyph,
                format!("the face has no glyph {} ({} glyphs)", glyph.0, self.0.glyphs),
            ));
        }
        self.outline_unchecked(glyph)
    }

    fn outline_unchecked(&self, glyph: GlyphId) -> Result<Outline, FontError> {
        match self.outline_format() {
            OutlineFormat::TrueType => {
                let (glyf, loca) = match (self.0.tables.glyf, self.0.tables.loca) {
                    (Some(g), Some(l)) => (self.bytes(g), self.bytes(l)),
                    _ => return Ok(Outline::default()),
                };
                let src = glyf::Source {
                    glyf,
                    loca,
                    long: self.0.long_loca,
                    glyphs: self.0.glyphs,
                    hmtx: self.bytes(self.0.tables.hmtx),
                    long_metrics: self.0.long_metrics,
                };
                glyf::outline(&src, glyph).map(|segments| Outline { segments })
            }
            OutlineFormat::Cff => match (&self.0.cff, self.0.tables.cff) {
                (Some(Ok(cff)), Some(s)) => {
                    cff.outline(self.bytes(s).0, self.0.upem, glyph.0).map(|segments| Outline { segments })
                }
                (Some(Err(e)), _) => Err(e.clone()),
                _ => Ok(Outline::default()),
            },
            OutlineFormat::None => Ok(Outline::default()),
            OutlineFormat::Cff2 => Err(FontError::new(FontErrorKind::Unsupported, "CFF2 outlines are not read yet")),
        }
    }

    /// Face `index` of a file for text layers, which take what they need from damaged fonts where they can:
    /// `maxp` may be missing, `hmtx` cut short, the face without glyphs, and a `loca` format other than 1 is the
    /// short one (text layers draw nothing for glyphs the reader cannot read).
    pub(crate) fn for_text_layers(data: Arc<[u8]>, index: u32) -> Result<Face, FontError> {
        Face::open(data, index, true)
    }

    /// A glyph's outline for text layers (glyphs bounded by `loca` or the CFF CharStrings, not `maxp`).
    pub(crate) fn outline_for_text_layers(&self, glyph: GlyphId) -> Result<Outline, FontError> {
        match self.outline_format() {
            OutlineFormat::Cff => self.outline_unchecked(glyph),
            _ if glyph.0 >= self.0.glyphs => {
                Err(FontError::new(FontErrorKind::NoSuchGlyph, format!("the face has no glyph {}", glyph.0)))
            }
            _ => self.outline_unchecked(glyph),
        }
    }

    /// The kerning of `first` followed by `second` (all zero when the face does not kern them; see the module's
    /// "Kerning"). Layout does not apply it yet.
    ///
    /// ```
    /// use brightkiln::font::{Face, GlyphId, Kerning};
    ///
    /// let face = Face::new(brightkiln::Font::builtin_bytes(), 0).unwrap();
    /// let (a, v) = (face.glyph('A').unwrap(), face.glyph('V').unwrap());
    /// assert_eq!(face.kerning(a, v), Kerning::default()); // bk_sans has no kerning
    /// ```
    pub fn kerning(&self, first: GlyphId, second: GlyphId) -> Kerning {
        self.0.kerning.kerning(&self.0.data, first.0, second.0)
    }

    /// The kerning of `first` followed by `second` in text of `script` (see the module's "Kerning"). Text layout
    /// uses [`Face::kerner`], which finds the script's lookups once for a run.
    ///
    /// ```
    /// use brightkiln::font::{Face, Kerning};
    /// use brightkiln::unicode::script;
    ///
    /// let face = Face::new(brightkiln::Font::builtin_bytes(), 0).unwrap();
    /// let (a, v) = (face.glyph('A').unwrap(), face.glyph('V').unwrap());
    /// assert_eq!(face.kerning_for(script('A'), a, v), Kerning::default());
    /// ```
    pub fn kerning_for(&self, script: Script, first: GlyphId, second: GlyphId) -> Kerning {
        self.kerner(script).kerning(first, second)
    }

    /// The kerning of text in `script`, for many pairs (see [`Kerner`]). A script with no OpenType tags of its own
    /// ([`Script::common()`] and the like) kerns as [`Face::kerning`] does.
    pub fn kerner(&self, script: Script) -> Kerner {
        let tags = script.opentype_tags();
        let gpos = self.0.tables.gpos;
        if tags.is_empty() || gpos.is_none() {
            // Without GPOS, every script reads the `kern` table: the default source.
            return Kerner { face: self.clone(), source: self.0.kerning.clone() };
        }
        let mut cache = self.0.script_kerning.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, s)) = cache.iter().find(|(s, _)| *s == script) {
            return Kerner { face: self.clone(), source: s.clone() };
        }
        let span = |s: Option<Span>| s.map(|s| (s.start, s.len));
        let source =
            Arc::new(kern::Source::find(&self.0.data, span(gpos), span(self.0.tables.kern), kern::Want::Tags(tags)));
        cache.push((script, source.clone()));
        Kerner { face: self.clone(), source }
    }

    /// The face's names (see [`FaceNames`]).
    pub fn names(&self) -> FaceNames {
        let Some(s) = self.0.tables.name else { return FaceNames::default() };
        let n = self.bytes(s);
        let pick = |id: u16| name(n, id);
        FaceNames {
            family: pick(1),
            subfamily: pick(2),
            full_name: pick(4),
            postscript_name: pick(6),
            typographic_family: pick(16),
            typographic_subfamily: pick(17),
        }
    }
}

/// Mac Roman's characters for codes 0x80 to 0xFF (below that it is ASCII).
const MAC_ROMAN: [u16; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7,
    0x00E9, 0x00E8, 0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3, 0x00F2, 0x00F4, 0x00F6, 0x00F5,
    0x00FA, 0x00F9, 0x00FB, 0x00FC, 0x2020, 0x00B0, 0x00A2, 0x00A3, 0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9,
    0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8, 0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211,
    0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8, 0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248,
    0x2206, 0x00AB, 0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, 0x2013, 0x2014, 0x201C, 0x201D,
    0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02, 0x2021, 0x00B7,
    0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x00D3, 0x00D4,
    0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC, 0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD,
    0x02DB, 0x02C7,
];

/// A character's Mac Roman code, if it has one.
fn mac_roman_code(ch: char) -> Option<u8> {
    let c = ch as u32;
    if c < 0x80 {
        return Some(c as u8);
    }
    MAC_ROMAN.iter().position(|&m| m as u32 == c).map(|i| 0x80 + i as u8)
}

fn mac_roman_char(code: u8) -> char {
    if code < 0x80 {
        code as char
    } else {
        char::from_u32(MAC_ROMAN[code as usize - 0x80] as u32).unwrap_or('\u{FFFD}')
    }
}

/// The most UTF-16 units or bytes of one name read.
const MAX_NAME: usize = 4096;

/// Name `id`, by the order [`FaceNames`] gives.
fn name(n: Bytes<'_>, id: u16) -> Option<String> {
    let count = n.u16(2)? as usize;
    let strings = n.u16(4)? as usize;
    let mut best: Option<(u8, usize, usize, bool)> = None; // rank, offset, length, UTF-16
    for i in 0..count {
        let Some(r) = n.slice(6 + i * 12, 12) else { break };
        let (platform, encoding, language, name_id) = (r.u16(0)?, r.u16(2)?, r.u16(4)?, r.u16(6)?);
        if name_id != id {
            continue;
        }
        let rank = match (platform, encoding) {
            (3, 1 | 10) if language == 0x0409 => 0,
            (3, 1 | 10) => 1,
            (0, _) => 2,
            (1, 0) => 3,
            _ => continue,
        };
        if best.is_none_or(|b| rank < b.0) {
            best = Some((rank, r.u16(10)? as usize, r.u16(8)? as usize, platform != 1));
        }
    }
    let (_, offset, len, utf16) = best?;
    let raw = n.slice(strings.checked_add(offset)?, len)?.0;
    let text: String = if utf16 {
        let units = raw.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).take(MAX_NAME);
        char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
    } else {
        raw.iter().take(MAX_NAME).map(|&c| mac_roman_char(c)).collect()
    };
    Some(text)
}
