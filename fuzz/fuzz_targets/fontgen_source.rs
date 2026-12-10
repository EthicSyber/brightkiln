#![no_main]
//! fontgen on any glyph text (0.35, piece 5): parsing (with `use` and `anchor` lines), building the font, and reading
//! it back. A source that parses and builds must give a font the reader takes, whose glyphs read the same as the
//! font built from the flattened glyphs (composites placed as the reader places them), and which draws. No panics.
use brightkiln::font::{Face, GlyphId};
use brightkiln::fontgen::{build_ttf, flatten, FontSource};
use brightkiln::{Color, Font, Surface};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    // Seeds may leave out the header line; add it when missing so the rest gets parsed.
    let text =
        if text.starts_with("brightkiln font 1") { text.into_owned() } else { format!("brightkiln font 1\n{text}") };
    let Ok(src) = FontSource::parse(&text) else { return };
    let Ok(glyphs) = src.to_glyphs() else { return };
    let Ok(ttf) = build_ttf(&src.info, &glyphs) else { return };
    let flat = flatten(&glyphs).expect("flattening what built");
    let twin = build_ttf(&src.info, &flat).expect("the flattened glyphs build too");
    let a = Face::new(ttf.clone(), 0).expect("fontgen's font reads");
    let b = Face::new(twin, 0).expect("its flattened twin reads");
    assert_eq!(a.glyph_count(), b.glyph_count());
    for g in 0..a.glyph_count().min(1024) {
        let id = GlyphId(g);
        assert_eq!(a.advance(id), b.advance(id));
        let (oa, ob) = (a.outline(id).expect("a glyph reads"), b.outline(id).expect("a flat glyph reads"));
        assert_eq!(oa.segments(), ob.segments(), "glyph {g}");
    }
    let mut chars = String::new();
    a.for_each_mapping(|c, _| {
        if chars.len() < 64 {
            chars.push(c);
        }
    });
    let mut font = Font::from_bytes(&ttf).expect("Font reads fontgen's font");
    let mut s = Surface::new(96, 48);
    font.draw(&mut s, &chars, 2, 4, 17.25, Color::new(255, 255, 255, 255));
});
