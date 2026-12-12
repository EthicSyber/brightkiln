//! Text layers' fonts on 8 fonts and many damaged copies of them: what loads, what each loaded copy reads (line
//! metrics, characters' glyphs and advances, outlines), kept as stored outputs (`tests/assets/fonts/ref/
//! text_fonts.txt`, written with `BK_BLESS_FONT_TEXT=1` in a release build), and that a document's font the
//! reader cannot read opens with bk_sans standing in. Until text layers left swash (0.35) these copies were compared
//! with its reading (`text_parity.txt`); the originals read the same as then.

use super::*;
use crate::font::stored::Fnv;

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

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/assets/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
}

const CHARS: &str = "Aa Bb.Ww\u{0} 0é€\u{F041}\u{1F600}ЖΩ\u{4E00}";

/// Hashes what a loaded face reads: line metrics, the characters' glyphs and advances, and the outlines of glyphs
/// 0 to 23 and the characters' glyphs (a glyph the reader cannot read hashes as empty).
fn hash_face(f: &Face, h: &mut Fnv) {
    for v in [f.upem, f.ascent, f.descent, f.gap] {
        h.f64(v);
    }
    let mut glyphs: Vec<u16> = (0..24).collect();
    for ch in CHARS.chars() {
        let (g, adv) = f.char_glyph(ch);
        h.u16(g);
        h.f64(adv);
        glyphs.push(g);
    }
    for g in glyphs {
        let flat = ours_flat(&f.outline(g));
        h.u32(flat.len() as u32);
        for p in flat {
            h.f64(p[0]);
            h.f64(p[1]);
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

/// Damaged copies hashed together in one stored record.
const BLOCK: usize = 25;
const ROUNDS: usize = 150;

fn fonts() -> Vec<(Vec<u8>, u32)> {
    vec![
        (crate::Font::builtin_bytes().to_vec(), 0),
        (fixture("DejaVuSans.ttf"), 0),
        (fixture("fonts/dejavu_cff.otf"), 0),
        (fixture("fonts/cid.otf"), 0),
        (fixture("fonts/composite.ttf"), 0),
        (fixture("fonts/pair.ttc"), 1),
        (fixture("fonts/cmap_symbol.ttf"), 0),
        (fixture("fonts/metrics.ttf"), 0),
    ]
}

/// Loads a copy (a bit in `mask` when it loads), hashing what it reads; a copy that does not load opens from a
/// document with bk_sans standing in, keeping its bytes.
fn try_copy(d: &[u8], face: u32, bit: u32, mask: &mut u32, h: &mut Fnv) {
    match Face::load(Arc::from(d), face, false) {
        Ok(f) => {
            *mask |= 1 << bit;
            hash_face(&f, h);
        }
        Err(_) => {
            let t = TextFont::from_document(d, face).expect("a stand-in");
            assert!(t.is_stand_in() && t.data() == d && t.face() == face);
            assert_eq!(t.0.char_glyph('A'), TextFont::builtin().0.char_glyph('A'));
        }
    }
}

#[test]
fn damaged_fonts_load_as_stored_or_stand_in() {
    let mut records = Vec::new();
    for (k, (data, face)) in fonts().iter().enumerate() {
        let (mut h, mut mask) = (Fnv::new(), 0u32);
        try_copy(data, *face, 0, &mut mask, &mut h);
        records.push(format!("font {k} original {mask} {:016x}", h.finish()));
        // DejaVu is large: its damage is tried on fewer copies.
        let n = if data.len() > 100_000 { ROUNDS / 5 } else { ROUNDS };
        let (mut i, mut mask) = (0, 0u32);
        let mut h = Fnv::new();
        mutations(data, n, 0x9E37_79B9_7F4A_7C15 ^ k as u64, |d| {
            try_copy(d, *face, (i % BLOCK) as u32, &mut mask, &mut h);
            if i % BLOCK == BLOCK - 1 {
                records.push(format!("font {k} rounds {}-{} {mask:07x} {:016x}", i + 1 - BLOCK, i, h.finish()));
                (h, mask) = (Fnv::new(), 0);
            }
            i += 1;
        });
    }
    let name = "text_fonts.txt";
    if std::env::var_os("BK_BLESS_FONT_TEXT").is_some() {
        let mut out = String::from(
            "# What text layers' fonts read, on 8 fonts (font k as listed in src/imaging/doc/text_fonts_tests.rs)\n\
             # and damaged copies (150 each, DejaVu Sans 30): per font, whether the original loads and which of each\n\
             # 25 damaged copies load (a bit per copy), with an FNV-1a 64 of what the reader read from them. Written\n\
             # with BK_BLESS_FONT_TEXT=1 in a release build (0.35, piece 4c1); the originals' records are those\n\
             # swash's reading gave in piece 2a's text_parity.txt. Font 0 (bk_sans) written again in piece 5, when\n\
             # bk_sans grew.\n",
        );
        for r in &records {
            out.push_str(r);
            out.push('\n');
        }
        std::fs::write(format!("{}/tests/assets/fonts/ref/{name}", env!("CARGO_MANIFEST_DIR")), out).unwrap();
    }
    crate::font::stored::check(name, "the reader", &records);
}

#[test]
fn documents_keep_a_font_they_cannot_read() {
    let mut data = fixture("fonts/composite.ttf");
    // No `head` table: the reader refuses the file.
    let at = (0..data.len() - 4).find(|&i| &data[i..i + 4] == b"head").unwrap();
    data[at..at + 4].copy_from_slice(b"hxad");
    assert!(TextFont::from_bytes(&data, 0).is_err());
    let font = TextFont::from_document(&data, 0).unwrap();
    assert!(font.is_stand_in() && !font.is_builtin() && font.data() == data.as_slice());
    assert_ne!(font, TextFont::builtin());
    assert!(!TextFont::builtin().is_stand_in());
    // Too large is still refused.
    let big = vec![0u8; MAX_FONT_BYTES + 1];
    assert!(TextFont::from_document(&big, 0).is_err());
}
