//! Font sets: faces grouped into families, matched by CSS's rules, with fallback per grapheme cluster.

use super::raster::GlyphCache;
use super::style::{Computed, Family, FontStyle, Generic};
use crate::font::{Face, FontError, GlyphId};
use crate::unicode::Props;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static NEXT_FACE_UID: AtomicU64 = AtomicU64::new(1);

/// A new uid for a face of a set or a UI [`Font`](super::Font): one counter for both, so glyph caches and the GPU
/// atlas never mistake one for the other.
pub(crate) fn next_uid() -> u64 {
    NEXT_FACE_UID.fetch_add(1, Ordering::Relaxed)
}

/// The oblique angle synthesized for `italic` (CSS's default oblique angle).
const SYNTHETIC_OBLIQUE_DEGREES: f32 = 14.0;

/// The weight from which bold is synthesized, when the face matched is at most [`SYNTHETIC_BOLD_FROM`] − 100.
const SYNTHETIC_BOLD_FROM: f32 = 600.0;

/// A face's place in its [`FontSet`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceId(pub u32);

/// A face's style as matching sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaceStyle {
    /// Upright.
    Normal,
    /// Italic (`OS/2` fsSelection bit 0, or `head` macStyle bit 1).
    Italic,
    /// Oblique (`OS/2` fsSelection bit 9).
    Oblique,
}

/// What is synthesized for a face that lacks the style asked for: an oblique angle (0 for none) and bold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Synthesis {
    /// Degrees of shear (positive leans right), 0 for none.
    pub oblique: f32,
    /// Emboldened by [`Synthesis::bold_strength`].
    pub bold: bool,
}

impl Synthesis {
    /// Whether nothing is synthesized.
    pub fn is_none(self) -> bool {
        self.oblique == 0.0 && !self.bold
    }

    /// How far a synthesized bold moves each edge outwards, in the face's units: an em over 48, so strokes grow
    /// by an em over 24 and so does each advance (as FreeType's `FT_GlyphSlot_Embolden`).
    pub fn bold_strength(units_per_em: u16) -> f32 {
        f32::from(units_per_em) / 48.0
    }

    /// The outline of `glyph` with this synthesis: emboldened ([`Outline::embolden`](crate::font::Outline::embolden)),
    /// then sheared ([`Outline::oblique`](crate::font::Outline::oblique)).
    pub fn outline(self, face: &Face, glyph: GlyphId) -> Result<crate::font::Outline, FontError> {
        let mut o = face.outline(glyph)?;
        if self.bold {
            o = o.embolden(Synthesis::bold_strength(face.units_per_em()));
        }
        if self.oblique != 0.0 {
            o = o.oblique(self.oblique);
        }
        Ok(o)
    }

    /// What this synthesis adds to every advance, in font units.
    pub fn extra_advance(self, units_per_em: u16) -> f32 {
        if self.bold {
            2.0 * Synthesis::bold_strength(units_per_em)
        } else {
            0.0
        }
    }

    /// A key for caches: the angle's bits and the bold flag.
    pub(crate) fn key(self) -> (u32, bool) {
        (self.oblique.to_bits(), self.bold)
    }
}

/// One face of a set.
#[derive(Clone, Debug)]
struct SetFace {
    face: Face,
    /// The family it belongs to (an index into `families`).
    family: usize,
    weight: f32,
    style: FaceStyle,
    stretch: f32,
    uid: u64,
}

#[derive(Clone, Debug)]
struct SetFamily {
    name: String,
    faces: Vec<usize>,
}

/// The built-in bk_sans, read once (it always reads; the tests read it).
fn bk_sans() -> Option<Face> {
    static FACE: OnceLock<Option<Face>> = OnceLock::new();
    FACE.get_or_init(|| Face::new(crate::Font::builtin_bytes(), 0).ok()).clone()
}

/// The `OS/2` width class's percentage.
fn stretch_of(width_class: u16) -> f32 {
    match width_class {
        1 => 50.0,
        2 => 62.5,
        3 => 75.0,
        4 => 87.5,
        6 => 112.5,
        7 => 125.0,
        8 => 150.0,
        9 => 200.0,
        _ => 100.0,
    }
}

/// The faces text is drawn with: families of faces, matched by CSS's rules (see the [module](super)'s "Font
/// sets"). A new set holds bk_sans (family `bk_sans`), which is also the last fallback. Cloning shares the faces and the cache of glyph bitmaps.
///
/// ```
/// use brightkiln::text::{FontSet, Style, RichText};
///
/// let set = FontSet::new();
/// assert_eq!(set.families(), ["bk_sans"]);
/// let runs = set.shape(&RichText::plain("Hi"));
/// assert_eq!(set.family_of(runs.runs[0].face_id), "bk_sans");
/// ```
#[derive(Clone, Debug)]
pub struct FontSet {
    faces: Vec<SetFace>,
    families: Vec<SetFamily>,
    generics: Vec<(Generic, usize)>,
    fallback: Vec<usize>,
    default_family: usize,
    /// Glyph bitmaps drawn from the set's faces (shared by clones; keyed by face uid).
    glyphs: Arc<Mutex<GlyphCache>>,
}

impl Default for FontSet {
    fn default() -> FontSet {
        FontSet::new()
    }
}

/// The name of a family [`FontSet::drop_families`] took out whose faces keep their places (no style names it: a
/// control character is no part of a family's name).
const DROPPED: &str = "\u{0}";

/// The most faces a set holds.
const MAX_FACES: usize = 65_536;

impl FontSet {
    /// A set holding bk_sans.
    pub fn new() -> FontSet {
        let mut set = FontSet {
            faces: Vec::new(),
            families: Vec::new(),
            generics: Vec::new(),
            fallback: Vec::new(),
            default_family: 0,
            glyphs: Arc::default(),
        };
        if let Some(f) = bk_sans() {
            let _ = set.add_as(f, "bk_sans");
        }
        set
    }

    /// Adds a face under the family its `name` table gives (the typographic family, else the family; a face
    /// with neither is `"unnamed"`), and returns its id.
    pub fn add(&mut self, face: Face) -> Result<FaceId, FontError> {
        let names = face.names();
        let family = names.typographic_family.or(names.family).unwrap_or_else(|| "unnamed".to_string());
        self.add_as(face, &family)
    }

    /// Adds a face under a family name of one's own (matched ASCII case-insensitively).
    pub fn add_as(&mut self, face: Face, family: &str) -> Result<FaceId, FontError> {
        if self.faces.len() >= MAX_FACES {
            return Err(FontError::new(crate::font::FontErrorKind::Limit, "a font set holds at most 65 536 faces"));
        }
        let info = face.info();
        let style = if info.italic {
            FaceStyle::Italic
        } else if info.oblique {
            FaceStyle::Oblique
        } else {
            FaceStyle::Normal
        };
        let fi = match self.family_index(family) {
            Some(i) => i,
            None => {
                self.families.push(SetFamily { name: family.to_string(), faces: Vec::new() });
                self.families.len() - 1
            }
        };
        let id = self.faces.len();
        self.faces.push(SetFace {
            face,
            family: fi,
            weight: f32::from(info.weight.clamp(1, 1000)),
            style,
            stretch: stretch_of(info.width),
            uid: next_uid(),
        });
        self.families[fi].faces.push(id);
        Ok(FaceId(id as u32))
    }

    /// Adds every face of a font file (one for `.ttf` and `.otf`, each of a collection's), each under its own
    /// family name.
    pub fn add_bytes(&mut self, data: &[u8]) -> Result<Vec<FaceId>, FontError> {
        let count = crate::font::face_count(data)?;
        let shared: Arc<[u8]> = data.into();
        let mut ids = Vec::new();
        for i in 0..count {
            ids.push(self.add(Face::new(shared.clone(), i)?)?);
        }
        Ok(ids)
    }

    /// Takes the families whose names start with `prefix` out (0.36; fonts a dialog showed for a while). Their faces
    /// at the end of the set are dropped; ids of faces added after them stay what they were, so one between keeps its
    /// place with bk_sans in it, in a family no style can name.
    pub(crate) fn drop_families(&mut self, prefix: &str) {
        let gone = |f: &SetFamily| f.name.starts_with(prefix) || f.name == DROPPED;
        for s in &mut self.faces {
            if self.families[s.family].name.starts_with(prefix) {
                if let Some(f) = bk_sans() {
                    s.face = f;
                }
            }
        }
        while self.faces.last().is_some_and(|s| gone(&self.families[s.family])) {
            let s = self.faces.pop().expect("there is one");
            self.families[s.family].faces.retain(|&i| i != self.faces.len());
        }
        for f in &mut self.families {
            if f.name.starts_with(prefix) {
                f.name = DROPPED.to_string();
            }
        }
        while self.families.last().is_some_and(|f| f.name == DROPPED && f.faces.is_empty()) {
            self.families.pop();
        }
        let n = self.families.len();
        self.generics.retain(|g| g.1 < n);
        self.fallback.retain(|&f| f < n);
        if self.default_family >= n {
            self.default_family = 0;
        }
    }

    /// The family names, in the order first added.
    pub fn families(&self) -> Vec<&str> {
        self.families.iter().map(|f| f.name.as_str()).collect()
    }

    /// The face of an id.
    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.faces.get(id.0 as usize).map(|f| &f.face)
    }

    /// The family a face belongs to (`""` for an id not in the set).
    pub fn family_of(&self, id: FaceId) -> &str {
        self.faces.get(id.0 as usize).map_or("", |f| self.families[f.family].name.as_str())
    }

    /// A number naming the face across every set while the program runs (renderers key their glyph caches by it).
    pub fn face_uid(&self, id: FaceId) -> u64 {
        self.faces.get(id.0 as usize).map_or(0, |f| f.uid)
    }

    /// Makes a generic family give a family of the set (by name). `false` when the set has no such family.
    pub fn set_generic(&mut self, generic: Generic, family: &str) -> bool {
        let Some(fi) = self.family_index(family) else { return false };
        self.generics.retain(|(g, _)| *g != generic);
        self.generics.push((generic, fi));
        true
    }

    /// Makes a family the default: what generic families give when not set (bk_sans until then). `false` when the
    /// set has no such family.
    pub fn set_default_family(&mut self, family: &str) -> bool {
        let Some(fi) = self.family_index(family) else { return false };
        self.default_family = fi;
        true
    }

    /// Adds a family to the fallback list: tried, in the order added, for characters none of a style's families
    /// has, before bk_sans. `false` when the set has no such family.
    pub fn push_fallback(&mut self, family: &str) -> bool {
        let Some(fi) = self.family_index(family) else { return false };
        if !self.fallback.contains(&fi) {
            self.fallback.push(fi);
        }
        true
    }

    fn family_index(&self, name: &str) -> Option<usize> {
        self.families.iter().position(|f| f.name.eq_ignore_ascii_case(name))
    }

    fn generic(&self, g: Generic) -> usize {
        if let Some(&(_, fi)) = self.generics.iter().find(|(x, _)| *x == g) {
            return fi;
        }
        match g {
            Generic::SansSerif | Generic::SystemUi | Generic::UiSansSerif => {
                self.family_index("bk_sans").unwrap_or(self.default_family)
            }
            _ => self.default_family,
        }
    }

    /// The families a style tries, in order (its list, generics resolved, then the fallback list and bk_sans),
    /// each once.
    fn family_order(&self, list: &[Family]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut add = |fi: usize| {
            if !out.contains(&fi) {
                out.push(fi);
            }
        };
        for f in list {
            match f {
                Family::Named(n) => {
                    if let Some(fi) = self.family_index(n) {
                        add(fi);
                    }
                }
                Family::Generic(g) => add(self.generic(*g)),
            }
        }
        if list.is_empty() {
            add(self.generic(Generic::SansSerif));
        }
        for &fi in &self.fallback {
            add(fi);
        }
        if let Some(fi) = self.family_index("bk_sans") {
            add(fi);
        }
        out
    }

    /// The face of a family a style matches, by CSS Fonts 4's matching (stretch, then style, then weight), and what
    /// to synthesize on it.
    pub fn match_face(&self, family: &str, style: &Computed) -> Option<(FaceId, Synthesis)> {
        self.match_in(self.family_index(family)?, style)
    }

    fn match_in(&self, fi: usize, style: &Computed) -> Option<(FaceId, Synthesis)> {
        let mut cands: Vec<usize> = self.families.get(fi)?.faces.clone();
        if cands.is_empty() {
            return None;
        }
        // Stretch: at or below 100 %, the nearest narrower (or equal) first, then the nearest wider; above, the
        // other way round.
        let want = style.font_stretch;
        let pick_stretch = |c: &[usize]| -> f32 {
            let values: Vec<f32> = c.iter().map(|&i| self.faces[i].stretch).collect();
            let below = values.iter().copied().filter(|&v| v <= want).max_by(|a, b| a.total_cmp(b));
            let above = values.iter().copied().filter(|&v| v >= want).min_by(|a, b| a.total_cmp(b));
            if want <= 100.0 {
                below.or(above).unwrap_or(want)
            } else {
                above.or(below).unwrap_or(want)
            }
        };
        let s = pick_stretch(&cands);
        cands.retain(|&i| self.faces[i].stretch == s);
        // Style.
        let order: [FaceStyle; 3] = match style.font_style {
            FontStyle::Normal => [FaceStyle::Normal, FaceStyle::Oblique, FaceStyle::Italic],
            FontStyle::Italic => [FaceStyle::Italic, FaceStyle::Oblique, FaceStyle::Normal],
            FontStyle::Oblique(0.0) => [FaceStyle::Normal, FaceStyle::Oblique, FaceStyle::Italic],
            FontStyle::Oblique(_) => [FaceStyle::Oblique, FaceStyle::Italic, FaceStyle::Normal],
        };
        let st = order.into_iter().find(|o| cands.iter().any(|&i| self.faces[i].style == *o))?;
        cands.retain(|&i| self.faces[i].style == st);
        // Weight: 400 to 500 looks up to 500, then lighter, then heavier; below 400 lighter first, then heavier;
        // above 500 heavier first, then lighter.
        let w = style.font_weight;
        let weights: Vec<f32> = cands.iter().map(|&i| self.faces[i].weight).collect();
        let min_in =
            |lo: f32, hi: f32| weights.iter().copied().filter(|&v| v >= lo && v <= hi).min_by(|a, b| a.total_cmp(b));
        let max_in =
            |lo: f32, hi: f32| weights.iter().copied().filter(|&v| v >= lo && v <= hi).max_by(|a, b| a.total_cmp(b));
        let below = |x: f32| max_in(f32::MIN, x).filter(|&v| v < x);
        let above = |x: f32| min_in(x, f32::MAX).filter(|&v| v > x);
        let chosen = if (400.0..=500.0).contains(&w) {
            min_in(w, 500.0).or_else(|| below(w)).or_else(|| above(500.0))
        } else if w < 400.0 {
            max_in(f32::MIN, w).or_else(|| above(w))
        } else {
            min_in(w, f32::MAX).or_else(|| below(w))
        }?;
        let i = *cands.iter().find(|&&i| self.faces[i].weight == chosen)?;
        let face = &self.faces[i];
        let oblique = match (style.font_style, face.style) {
            (FontStyle::Italic, FaceStyle::Normal) => SYNTHETIC_OBLIQUE_DEGREES,
            (FontStyle::Oblique(a), FaceStyle::Normal) => a,
            _ => 0.0,
        };
        let bold = w >= SYNTHETIC_BOLD_FROM && face.weight <= SYNTHETIC_BOLD_FROM - 100.0;
        Some((FaceId(i as u32), Synthesis { oblique, bold }))
    }

    /// The faces a style tries for each cluster, in order, with their synthesis.
    pub(crate) fn candidates(&self, style: &Computed) -> Vec<(FaceId, Synthesis)> {
        self.family_order(&style.font_family).into_iter().filter_map(|fi| self.match_in(fi, style)).collect()
    }

    /// The set's glyph cache.
    pub(crate) fn glyph_cache(&self) -> &Mutex<GlyphCache> {
        &self.glyphs
    }

    /// The internal face record's `Face` by index (crate use; ids come from this set).
    pub(crate) fn face_at(&self, id: FaceId) -> &Face {
        &self.faces[(id.0 as usize).min(self.faces.len().saturating_sub(1))].face
    }
}

/// Whether a code point needs no glyph of its own for a face to show its cluster (default ignorable code points:
/// joiners, variation selectors and the like).
pub(crate) fn needs_no_glyph(c: char) -> bool {
    Props::of(c).ignorable()
}

/// The glyph of `c` in `face`, taking a variation selector after it into account.
pub(crate) fn glyph_of(face: &Face, c: char, selector: Option<char>) -> Option<GlyphId> {
    selector.and_then(|s| face.variant_glyph(c, s)).or_else(|| face.glyph(c))
}

/// The face, of `cands` (in order), for one grapheme cluster: the first that has a glyph for every code point of
/// it that needs one; else the first with its first code point; else `None` (missing).
pub(crate) fn face_for_cluster(set: &FontSet, cands: &[(FaceId, Synthesis)], cluster: &str) -> Option<usize> {
    let needed = || cluster.chars().filter(|&c| !needs_no_glyph(c));
    let has_all = |f: &Face| needed().all(|c| f.glyph(c).is_some());
    if let Some(i) = cands.iter().position(|(id, _)| has_all(set.face_at(*id))) {
        return Some(i);
    }
    let first = cluster.chars().next()?;
    cands.iter().position(|(id, _)| set.face_at(*id).glyph(first).is_some())
}
