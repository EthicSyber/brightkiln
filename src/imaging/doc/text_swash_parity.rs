//! Text layers' fonts against swash's reading of them (as text layers read fonts in 0.34), on real fonts and many
//! damaged ones: every file swash loaded still loads, with the same line metrics, characters' glyphs and advances,
//! and glyph outlines. Goes in piece 2 with swash, its answers kept as stored outputs.

use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use swash::scale::ScaleContext;
use swash::zeno::Verb;
use swash::FontRef;

/// What 0.34's text layers read with swash: the size of the em and line metrics, or `None` when not loaded.
fn swash_load(data: &[u8], face: u32) -> Option<(u16, f32, f32, f32)> {
    let tag = swash::tag_from_bytes;
    catch_unwind(AssertUnwindSafe(|| {
        let font = FontRef::from_index(data, face as usize)?;
        let hhea = font.table(tag(b"hhea")).unwrap_or(&[]);
        let long = hhea.get(34..36).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        if long == 0 || font.table(tag(b"hmtx")).is_none() {
            return None;
        }
        if font.table(tag(b"glyf")).is_none()
            && font.table(tag(b"CFF ")).is_none()
            && font.table(tag(b"CFF2")).is_none()
        {
            return None;
        }
        let m = font.metrics(&[]);
        (16..=16384).contains(&m.units_per_em).then_some((m.units_per_em, m.ascent, m.descent, m.leading))
    }))
    .ok()
    .flatten()
}

fn swash_char(data: &[u8], face: u32, ch: char) -> (u16, f64) {
    catch_unwind(AssertUnwindSafe(|| {
        let font = FontRef::from_index(data, face as usize).unwrap();
        let g = font.charmap().map(ch);
        (g, font.glyph_metrics(&[]).advance_width(g))
    }))
    .map_or((0, 0.0), |(g, a)| (g, if a.is_finite() && a.abs() <= 1e6 { a as f64 } else { 0.0 }))
}

fn swash_outline(data: &[u8], face: u32, g: u16) -> Vec<[f64; 2]> {
    catch_unwind(AssertUnwindSafe(|| {
        let font = FontRef::from_index(data, face as usize).unwrap();
        let mut ctx = ScaleContext::new();
        let mut scaler = ctx.builder(font).size(0.0).hint(false).build();
        let o = scaler.scale_outline(g)?;
        if o.points().len() > MAX_GLYPH_POINTS || o.points().iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
            return None;
        }
        let n: usize = o
            .verbs()
            .iter()
            .map(|v| match v {
                Verb::MoveTo | Verb::LineTo => 1,
                Verb::QuadTo => 2,
                Verb::CurveTo => 3,
                Verb::Close => 0,
            })
            .sum();
        (n == o.points().len())
            .then(|| flat(o.verbs().iter().map(verb), o.points().iter().map(|p| [p.x as f64, p.y as f64])))
    }))
    .ok()
    .flatten()
    .unwrap_or_default()
}

fn verb(v: &Verb) -> u8 {
    match v {
        Verb::MoveTo => 0,
        Verb::LineTo => 1,
        Verb::QuadTo => 2,
        Verb::CurveTo => 3,
        Verb::Close => 4,
    }
}

/// Verbs and points as one list (each verb a point of its code, then its points), to compare.
fn flat(verbs: impl Iterator<Item = u8>, mut pts: impl Iterator<Item = [f64; 2]>) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for v in verbs {
        out.push([-1e9, v as f64]);
        for _ in 0..[1, 1, 2, 3, 0][v as usize] {
            out.extend(pts.next());
        }
    }
    out
}

fn ours_flat(segs: &[Seg]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for s in segs {
        match s {
            Seg::Move(p) => out.extend([[-1e9, 0.0], *p]),
            Seg::Line(p) => out.extend([[-1e9, 1.0], *p]),
            Seg::Quad(a, b) => out.extend([[-1e9, 2.0], *a, *b]),
            Seg::Cubic(a, b, c) => out.extend([[-1e9, 3.0], *a, *b, *c]),
            Seg::Close => out.push([-1e9, 4.0]),
        }
    }
    out
}

/// Whether this build checks integer overflow (debug builds; the quick checks test release builds).
fn overflow_checks() -> bool {
    let one = std::hint::black_box(0u16);
    catch_unwind(|| one - 1).is_err()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/assets/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
}

const CHARS: &str = "Aa Bb.Ww\u{0} 0é€\u{F041}\u{1F600}ЖΩ\u{4E00}";

#[derive(Default, Debug)]
struct Counts {
    fonts: usize,
    loaded: usize,
    refused: usize,
    metrics: usize,
    chars: usize,
    outlines: usize,
    anchors: usize,
    compared: usize,
}

/// Compares one file's face with swash's reading; counts what differs.
fn compare(data: &[u8], face: u32, c: &mut Counts, note: &mut Vec<String>) {
    c.fonts += 1;
    let Some((upem, a, d, g)) = swash_load(data, face) else { return };
    c.loaded += 1;
    let ours = match Face::load(Arc::from(data), face, false) {
        Ok(f) => f,
        Err(e) => {
            c.refused += 1;
            note.push(format!("refused: {e}"));
            return;
        }
    };
    if (ours.upem, ours.ascent, ours.descent, ours.gap) != (upem as f64, a as f64, d as f64, g as f64) {
        c.metrics += 1;
        note.push(format!("metrics {:?} vs {:?}", (ours.upem, ours.ascent, ours.descent, ours.gap), (upem, a, d, g)));
    }
    let mut glyphs: Vec<u16> = (0..24).collect();
    // Without long metrics swash's debug build panicked on every advance (0.34's text layers drew nothing); its
    // release build wrapped, and the reader follows that.
    let chars = !(ours.sw.no_long_metrics() && overflow_checks());
    for ch in CHARS.chars().filter(|_| chars) {
        let want = swash_char(data, face, ch);
        let got = ours.char_glyph(ch);
        if got != want {
            c.chars += 1;
            note.push(format!("char {ch:?}: {got:?} vs {want:?}"));
        }
        glyphs.push(want.0);
    }
    for gl in glyphs {
        c.compared += 1;
        let want = swash_outline(data, face, gl);
        let got = ours_flat(&ours.outline(gl));
        if got != want {
            let why = match font::Face::for_text_layers(Arc::<[u8]>::from(data), face) {
                None => "face: none".to_string(),
                Some(f) => match f.outline_for_text_layers(font::GlyphId(gl)) {
                    Err(e) => format!("glyph: {e}"),
                    Ok(o) => format!("{} segments", o.segments().len()),
                },
            };
            // A component placed by point numbers past the points loaded so far: FreeType's readers read
            // whatever their point buffer holds there; the reader fails (the glyph draws nothing).
            if why.contains("anchor point") {
                c.anchors += 1;
                continue;
            }
            c.outlines += 1;
            note.push(format!("outline {gl}: {} vs {} items ({why})", got.len(), want.len()));
        }
    }
}

fn mutations(base: &[u8], rounds: usize, seed: u64, mut f: impl FnMut(&[u8])) {
    let mut s = seed;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    for i in 0..rounds {
        let mut d = base.to_vec();
        if i % 8 == 7 {
            d.truncate((next() >> 8) as usize % d.len());
        } else {
            for _ in 0..1 + next() % 4 {
                let k = if next() % 2 == 0 {
                    (next() >> 8) as usize % d.len().min(1024)
                } else {
                    (next() >> 8) as usize % d.len()
                };
                d[k] = (next() >> 40) as u8;
            }
        }
        f(&d);
    }
}

#[test]
fn fonts_read_as_swash_read_them() {
    let fonts: Vec<(Vec<u8>, u32)> = vec![
        (crate::Font::builtin_bytes().to_vec(), 0),
        (fixture("DejaVuSans.ttf"), 0),
        (fixture("fonts/dejavu_cff.otf"), 0),
        (fixture("fonts/cid.otf"), 0),
        (fixture("fonts/composite.ttf"), 0),
        (fixture("fonts/pair.ttc"), 1),
        (fixture("fonts/cmap_symbol.ttf"), 0),
        (fixture("fonts/metrics.ttf"), 0),
    ];
    let rounds: usize = std::env::var("BK_FONT_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let mut c = Counts::default();
    let mut note = Vec::new();
    for (k, (data, face)) in fonts.iter().enumerate() {
        compare(data, *face, &mut c, &mut note);
        // DejaVu is large: its damage is tried on fewer copies.
        let n = if data.len() > 100_000 { rounds / 5 } else { rounds };
        mutations(data, n, 0x9E37_79B9_7F4A_7C15 ^ k as u64, |d| compare(d, *face, &mut c, &mut note));
    }
    note.truncate(40);
    assert!(c.refused + c.metrics + c.chars + c.outlines == 0, "{c:?}\n{}", note.join("\n"));
    assert!(c.loaded > 300 && c.anchors * 1000 <= c.compared, "{c:?}");
}
