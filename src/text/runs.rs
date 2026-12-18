//! Shaping without GSUB: text cut into runs of one face, size, synthesis, letter spacing and script, each
//! character's glyph found and advanced, and kerning applied within a run.

use super::set::{face_for_cluster, glyph_of, needs_no_glyph, FaceId, FontSet, Synthesis};
use super::style::{Computed, RichText, StyleRun};
use crate::font::{GlyphId, Kerning};
use crate::unicode::{grapheme_indices, script, Props, Script};
use std::ops::Range;
use std::sync::Arc;

/// One glyph of a [`ShapedRun`], in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShapedGlyph {
    /// The glyph (0, the face's `.notdef`, for a character no face of the set has).
    pub glyph: GlyphId,
    /// Where its grapheme cluster starts in the text (a byte offset).
    pub cluster: usize,
    /// The code point it shows (a tab shows as its face's space glyph).
    pub ch: char,
    /// How far the pen moves after it: the face's advance (with a synthesized bold's), kerning, and the letter
    /// spacing after the last glyph of each cluster.
    pub advance: f32,
    /// Where it sits along x from the pen (kerning's placement of a second glyph).
    pub offset: f32,
}

/// A run of text shaped with one face: one font size, synthesis, letter spacing and script. Colour and
/// decoration may change within a run (the [`Shaped::styles`] say where).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShapedRun {
    /// The bytes it covers (whole grapheme clusters).
    pub range: Range<usize>,
    /// The face (in the set that shaped it).
    pub face_id: FaceId,
    /// What is synthesized on the face.
    pub synthesis: Synthesis,
    /// The font size in pixels.
    pub size: f32,
    /// The script (Common characters take the script of the text around them).
    pub script: Script,
    /// The letter spacing in pixels added after each cluster (included in the glyphs' advances).
    pub letter_spacing: f32,
    /// The glyphs in text order. Characters that show nothing (line breaks, other controls, joiners and variation
    /// selectors) have none.
    pub glyphs: Vec<ShapedGlyph>,
}

impl ShapedRun {
    /// The sum of the advances.
    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|g| g.advance).sum()
    }
}

impl ShapedRun {
    /// What decides it ([`RunKey`]).
    fn key(&self) -> RunKey {
        (self.face_id, self.synthesis.key(), self.size.to_bits(), self.letter_spacing.to_bits(), self.script)
    }
}

impl Shaped {
    /// Bytes `range` of the shaped text (both ends grapheme cluster boundaries) as a text of their own, offsets from
    /// `range.start`: each glyph as it was shaped, its kerning with the glyph after it included (0.36 2b3: a piece of
    /// a long line cut again without shaping it again).
    pub(crate) fn slice(&self, range: Range<usize>) -> Shaped {
        let (a, b) = (range.start, range.end);
        let runs = self
            .runs
            .iter()
            .filter(|r| r.range.start < b && r.range.end > a)
            .map(|r| ShapedRun {
                range: r.range.start.max(a) - a..r.range.end.min(b) - a,
                face_id: r.face_id,
                synthesis: r.synthesis,
                size: r.size,
                script: r.script,
                letter_spacing: r.letter_spacing,
                glyphs: r
                    .glyphs
                    .iter()
                    .filter(|g| g.cluster >= a && g.cluster < b)
                    .map(|g| ShapedGlyph { cluster: g.cluster - a, ..*g })
                    .collect(),
            })
            .collect();
        let styles = self
            .styles
            .iter()
            .filter(|s| s.range.start < b && s.range.end > a)
            .map(|s| StyleRun { range: s.range.start.max(a) - a..s.range.end.min(b) - a, style: s.style.clone() })
            .collect();
        Shaped { runs, styles }
    }

    /// Put `other` (shaped text of its own) after this text's `at` bytes: a run (or style) going on into `other`'s
    /// first is joined with it, as shaping the two texts as one would have made it (0.36 2b3).
    pub(crate) fn append(&mut self, at: usize, other: Shaped) {
        for mut r in other.runs {
            r.range = r.range.start + at..r.range.end + at;
            for g in &mut r.glyphs {
                g.cluster += at;
            }
            match self.runs.last_mut() {
                Some(last) if last.range.end == r.range.start && last.key() == r.key() => {
                    last.range.end = r.range.end;
                    last.glyphs.append(&mut r.glyphs);
                }
                _ => self.runs.push(r),
            }
        }
        for s in other.styles {
            let range = s.range.start + at..s.range.end + at;
            match self.styles.last_mut() {
                Some(last) if last.range.end == range.start && *last.style == *s.style => last.range.end = range.end,
                _ => self.styles.push(StyleRun { range, style: s.style }),
            }
        }
    }
}

/// Rich text shaped by a [`FontSet`] ([`FontSet::shape`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Shaped {
    /// The shaping runs, in text order, covering the text.
    pub runs: Vec<ShapedRun>,
    /// The style runs ([`RichText::style_runs`]), for colours, decorations and line heights.
    pub styles: Vec<StyleRun>,
}

/// A style and the faces its clusters try, in order.
type StyleCandidates = (Arc<Computed>, Vec<(FaceId, Synthesis)>);

/// What decides a shaping run: the face, synthesis, size and letter spacing's bits, and the script.
type RunKey = (FaceId, (u32, bool), u32, u32, Script);

impl FontSet {
    /// Shapes rich text: each grapheme cluster takes its style (that of its first character), the first face of
    /// the style's families that has it (see the [module](super)'s "Font sets"), and the script of its first
    /// character; clusters agreeing on face, synthesis, size, letter spacing and script make one run, kerned with
    /// the face's kerning for that script. No glyph substitution (GSUB) is applied.
    ///
    /// ```
    /// use brightkiln::text::{FontSet, Length, RichText, Style};
    ///
    /// let set = FontSet::new();
    /// let mut t = RichText::new("ab", Style::new().size_px(10.0));
    /// t.push_span(1..2, Style::new().color([1.0, 0.0, 0.0, 1.0])).unwrap();
    /// let shaped = set.shape(&t);
    /// assert_eq!(shaped.runs.len(), 1); // a colour change does not cut the run
    /// assert_eq!(shaped.styles.len(), 2);
    /// assert_eq!(shaped.runs[0].glyphs[0].advance, 5.75); // bk_sans's 'a' is 575 of 1000 units
    /// ```
    pub fn shape(&self, text: &RichText) -> Shaped {
        let styles = text.style_runs();
        let t = text.text();
        let scripts = cluster_scripts(t);
        let mut runs: Vec<ShapedRun> = Vec::new();
        let mut cands_of: Vec<StyleCandidates> = Vec::new();
        let mut si = 0usize;
        let mut kerner: Option<crate::font::Kerner> = None;
        for ((start, cluster), &scr) in grapheme_indices(t).zip(&scripts) {
            while si + 1 < styles.len() && styles[si].range.end <= start {
                si += 1;
            }
            let style = &styles[si].style;
            let ci = match cands_of.iter().position(|(s, _)| Arc::ptr_eq(s, style)) {
                Some(i) => i,
                None => {
                    cands_of.push((style.clone(), self.candidates(style)));
                    cands_of.len() - 1
                }
            };
            let cands = &cands_of[ci].1;
            // The face: the first that shows the cluster; else the first candidate's `.notdef`, or bk_sans's
            // when that one draws nothing.
            let (face_id, synthesis, missing) = match face_for_cluster(self, cands, cluster) {
                Some(i) => (cands[i].0, cands[i].1, false),
                None => {
                    let first = cands.first().copied();
                    let shows = first.is_some_and(|(id, _)| {
                        self.face_at(id).outline(GlyphId(0)).map(|o| !o.is_empty()).unwrap_or(false)
                    });
                    match (first, shows) {
                        (Some((id, syn)), true) => (id, syn, true),
                        _ => match cands.last() {
                            Some(&(id, syn)) => (id, syn, true),
                            None => continue,
                        },
                    }
                }
            };
            let size = style.font_size;
            let key: RunKey = (face_id, synthesis.key(), size.to_bits(), style.letter_spacing.to_bits(), scr);
            let same = runs.last().is_some_and(|r| {
                (r.face_id, r.synthesis.key(), r.size.to_bits(), r.letter_spacing.to_bits(), r.script) == key
            });
            if !same {
                kerner = Some(self.face_at(face_id).kerner(scr));
                runs.push(ShapedRun {
                    range: start..start,
                    face_id,
                    synthesis,
                    size,
                    script: scr,
                    letter_spacing: style.letter_spacing,
                    glyphs: Vec::new(),
                });
            }
            let Some(run) = runs.last_mut() else { continue };
            run.range.end = start + cluster.len();
            let face = self.face_at(face_id);
            let upem = f32::from(face.units_per_em().max(1));
            let scale = size / upem;
            let extra = synthesis.extra_advance(face.units_per_em());
            let first_glyph = run.glyphs.len();
            let mut chars = cluster.chars().peekable();
            while let Some(c) = chars.next() {
                let selector = chars.peek().copied().filter(|&s| is_selector(s));
                let shown = match c {
                    '\t' => Some(face.glyph(' ').unwrap_or(GlyphId(0))),
                    _ if Props::of(c).is_control() || needs_no_glyph(c) => None,
                    _ if missing => Some(GlyphId(0)),
                    _ => Some(glyph_of(face, c, selector).unwrap_or(GlyphId(0))),
                };
                let Some(glyph) = shown else { continue };
                let advance = (f32::from(face.advance(glyph)) + extra) * scale;
                let g = ShapedGlyph { glyph, cluster: start, ch: c, advance, offset: 0.0 };
                if let (Some(prev), Some(k)) = (run.glyphs.last_mut(), &kerner) {
                    let Kerning { left_advance, right_offset, right_advance, .. } = k.kerning(prev.glyph, glyph);
                    prev.advance += left_advance as f32 * scale;
                    run.glyphs.push(ShapedGlyph {
                        advance: g.advance + right_advance as f32 * scale,
                        offset: right_offset as f32 * scale,
                        ..g
                    });
                } else {
                    run.glyphs.push(g);
                }
            }
            if run.glyphs.len() > first_glyph {
                if let Some(last) = run.glyphs.last_mut() {
                    last.advance += run.letter_spacing;
                }
            }
        }
        if runs.is_empty() {
            // Empty text (or nothing a face can be found for): one empty run of the root's first face.
            if let Some(style) = styles.first() {
                if let Some(&(face_id, synthesis)) = self.candidates(&style.style).first() {
                    runs.push(ShapedRun {
                        range: 0..t.len(),
                        face_id,
                        synthesis,
                        size: style.style.font_size,
                        script: Script::common(),
                        letter_spacing: style.style.letter_spacing,
                        glyphs: Vec::new(),
                    });
                }
            }
        }
        Shaped { runs, styles }
    }
}

/// A variation selector (U+FE00 to U+FE0F, U+E0100 to U+E01EF).
fn is_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Each grapheme cluster's script: its first character's, Common and Inherited (and Unknown) taking the script
/// of the text before them, or after them at the start; Common when the text has no script of its own.
pub(crate) fn cluster_scripts(text: &str) -> Vec<Script> {
    let mut out: Vec<Script> =
        grapheme_indices(text).map(|(_, c)| c.chars().next().map_or(Script::common(), script)).collect();
    let first = out.iter().copied().find(|s| s.is_explicit()).unwrap_or(Script::common());
    let mut current = first;
    for s in &mut out {
        if s.is_explicit() {
            current = *s;
        } else {
            *s = current;
        }
    }
    out
}
