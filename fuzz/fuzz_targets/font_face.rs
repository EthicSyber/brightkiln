#![no_main]
//! brightkiln's own font reader on any bytes: every face, character lookups, names, every glyph's outline and the
//! kerning of glyph pairs (by default and by script), and synthesized bold and oblique outlines.
use brightkiln::font::{face_count, Face, GlyphId};
use brightkiln::unicode::{script, Script};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(count) = face_count(data) else { return };
    for index in 0..count.min(4) {
        let Ok(face) = Face::new(data.to_vec(), index) else { continue };
        let _ = (face.names(), face.info(), face.line_metrics(), face.outline_format());
        for ch in ['a', 'Ä', '\u{4E00}', '\u{1F600}', '\u{F041}'] {
            let _ = (face.glyph(ch), face.variant_glyph(ch, '\u{FE0F}'));
        }
        let mut mapped = 0u32;
        face.for_each_mapping(|_, _| mapped += 1);
        for g in 0..face.glyph_count().min(512) {
            let _ = (face.advance(GlyphId(g)), face.left_side_bearing(GlyphId(g)), face.outline(GlyphId(g)));
        }
        for a in 0..face.glyph_count().min(24) {
            for b in 0..face.glyph_count().min(24) {
                let _ = face.kerning(GlyphId(a), GlyphId(b));
            }
        }
        for s in [script('Ж'), script('क'), script('A'), Script::common()] {
            let k = face.kerner(s);
            for a in 0..face.glyph_count().min(8) {
                let _ = (k.kerning(GlyphId(a), GlyphId(a / 2)), face.kerning_for(s, GlyphId(a / 3), GlyphId(a)));
            }
        }
        for g in 0..face.glyph_count().min(64) {
            if let Ok(o) = face.outline(GlyphId(g)) {
                let b = o.embolden(f32::from(face.units_per_em()) / 48.0).oblique(14.0);
                assert_eq!(b.segments().len(), o.segments().len());
            }
        }
    }
});
