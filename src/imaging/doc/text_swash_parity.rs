//! Text layers' fonts against swash's reading of them (as text layers read fonts in 0.34), on real fonts and many
//! damaged ones: every file swash loaded still loads, with the same line metrics, characters' glyphs and advances,
//! and glyph outlines. swash's answers are kept as stored outputs (`tests/assets/fonts/ref/text_parity.txt`): per
//! font, which of each 25 damaged copies swash loaded and a hash of what the reader read from them where it matched
//! swash's reading, written while swash was a dependency (0.35, piece 2a).

use super::*;
use crate::font::stored::{self, Fnv};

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

/// Hashes what the reader reads from a face swash loaded: line metrics, the characters' glyphs and advances, and
/// the outlines of glyphs 0 to 23 and the characters' glyphs (a glyph the reader cannot read hashes as empty).
fn hash_ours(data: &[u8], face: u32, h: &mut Fnv) {
    let Ok(ours) = Face::load(Arc::from(data), face, false) else {
        h.u8(0xFE);
        return;
    };
    for v in [ours.upem, ours.ascent, ours.descent, ours.gap] {
        h.f64(v);
    }
    let mut glyphs: Vec<u16> = (0..24).collect();
    for ch in CHARS.chars() {
        let (g, adv) = ours.char_glyph(ch);
        h.u16(g);
        h.f64(adv);
        glyphs.push(g);
    }
    for g in glyphs {
        let flat = ours_flat(&ours.outline(g));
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
    const DEFAULT_ROUNDS: usize = 150;
    let rounds: usize = std::env::var("BK_FONT_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_ROUNDS);
    let want = stored::load("text_parity.txt");
    // A stored record's flag or mask: which faces swash loaded.
    let loaded = |key: &str| -> u32 {
        let r = want.iter().find(|r| r.starts_with(&format!("{key} "))).expect("a stored record");
        u32::from_str_radix(r.rsplit(' ').nth(1).unwrap(), 16).unwrap()
    };
    let mut records = Vec::new();
    for (k, (data, face)) in fonts.iter().enumerate() {
        let key = format!("font {k} original");
        let mut h = Fnv::new();
        let was = loaded(&key);
        if was != 0 {
            hash_ours(data, *face, &mut h);
        }
        records.push(format!("{key} {was} {:016x}", h.finish()));
        // DejaVu is large: its damage is tried on fewer copies.
        let big = data.len() > 100_000;
        let n = if big { rounds / 5 } else { rounds };
        // Whole blocks only (DejaVu's last 5 of 30 copies were compared with swash, not stored).
        let stored_n = if big { DEFAULT_ROUNDS / 5 } else { DEFAULT_ROUNDS } / BLOCK * BLOCK;
        let (mut h, mut mask, mut i) = (Fnv::new(), 0u32, 0);
        mutations(data, n, 0x9E37_79B9_7F4A_7C15 ^ k as u64, |d| {
            if i < stored_n {
                let key = format!("font {k} rounds {}-{}", i - i % BLOCK, i - i % BLOCK + BLOCK - 1);
                if i % BLOCK == 0 {
                    mask = loaded(&key);
                }
                if mask & 1 << (i % BLOCK) != 0 {
                    hash_ours(d, *face, &mut h);
                }
                if i % BLOCK == BLOCK - 1 {
                    records.push(format!("{key} {mask:07x} {:016x}", h.finish()));
                    h = Fnv::new();
                }
            } else if let Ok(f) = Face::load(Arc::from(d), *face, false) {
                // Past the stored copies: only read.
                for ch in CHARS.chars() {
                    f.outline(f.char_glyph(ch).0);
                }
            }
            i += 1;
        });
    }
    // With fewer rounds only the blocks made are compared.
    for r in &records {
        let key = r.rsplitn(3, ' ').nth(2).unwrap();
        let w = want.iter().find(|w| w.rsplitn(3, ' ').nth(2) == Some(key));
        assert_eq!(w, Some(r), "text_parity.txt: the reader's reading differs from swash's");
    }
    if rounds >= DEFAULT_ROUNDS {
        assert_eq!(records.len(), want.len(), "text_parity.txt: records missing");
    }
}
