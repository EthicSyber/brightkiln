#![no_main]
//! Text layers (0.34 2d3) from fuzzed text, settings and fonts (the built-in font, its bytes damaged, or a font
//! built in-house from fuzzed glyph text): adding one fails cleanly or draws pixels of its colour with alpha at
//! most the colour's, and moving, turning and undoing give the document back exactly.
use brightkiln::fontgen::FontSource;
use brightkiln::imaging::doc::{Content, Document, History, Layer, Parts, TextAlign, TextFont, TextLayer};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{Depth, Orientation};
use libfuzzer_sys::fuzz_target;
use std::sync::Once;

static HOOK: Once = Once::new();

/// Panics inside the font libraries are contained (a glyph they cannot read draws nothing); any other panic is
/// a failure (see the `load_font` target).
fn allow_contained_font_library_panics() {
    HOOK.call_once(|| {
        let libfuzzer_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let in_a_dependency = info.location().is_some_and(|l| l.file().contains(".cargo/registry/src/"));
            if !in_a_dependency {
                libfuzzer_hook(info);
            }
        }));
    });
}

fn num(b: &[u8], scale: f64) -> f64 {
    i16::from_le_bytes([b[0], b[1]]) as f64 / scale
}

fuzz_target!(|data: &[u8]| {
    allow_contained_font_library_panics();
    if data.len() < 24 {
        return;
    }
    let (head, rest) = data.split_at(24);
    let font = match head[0] % 3 {
        0 => TextFont::builtin(),
        1 => {
            let mut b = TextFont::builtin().data().to_vec();
            for p in rest.as_chunks::<3>().0.iter().take(8) {
                let k = u16::from_le_bytes([p[0], p[1]]) as usize % b.len();
                b[k] = p[2];
            }
            match TextFont::from_bytes(&b, 0) {
                Ok(f) => f,
                Err(_) => return,
            }
        }
        _ => {
            let src = format!("brightkiln font 1\nunits 1000\nstroke 90\n{}", String::from_utf8_lossy(rest));
            match FontSource::parse(&src).ok().and_then(|s| s.to_ttf().ok()) {
                Some(ttf) => match TextFont::from_bytes(&ttf, 0) {
                    Ok(f) => f,
                    Err(_) => return,
                },
                None => return,
            }
        }
    };
    let text: String = String::from_utf8_lossy(&rest[..rest.len().min(64)])
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let mut t = TextLayer::new(&text);
    t.font = font;
    t.size = 0.5 + (head[1] as f64) / 4.0;
    t.line_spacing = head[2] as f64 / 64.0;
    t.align = [TextAlign::Left, TextAlign::Centre, TextAlign::Right][head[3] as usize % 3];
    t.antialias = head[4] & 1 == 0;
    t.color = [head[5], head[6], head[7], head[8]].map(|v| v as f32 / 255.0);
    t.placement = Affine {
        a: num(&head[9..], 16384.0),
        b: num(&head[11..], 16384.0),
        c: num(&head[13..], 64.0),
        d: num(&head[15..], 16384.0),
        e: num(&head[17..], 16384.0),
        f: num(&head[19..], 64.0),
    };
    let depth = if head[21] & 1 == 0 { Depth::U8 } else { Depth::U16 };
    let mut d = Document::new(48, 48, depth).unwrap();
    let Ok(id) = d.push(Layer::text("t", t)) else { return };
    let Content::Text(t) = &d.layer(id).unwrap().content else { panic!("a text layer") };
    let (r, _, _) = t.drawn().expect("drawn");
    let wide = depth == Depth::U16;
    let top = if wide { 65535.0 } else { 255.0 };
    let code = |v: f32| (v * top).round() as u32;
    let want = t.color.map(code);
    let b = r.to_bytes();
    let samples: Vec<u32> = if wide {
        b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as u32).collect()
    } else {
        b.iter().map(|&v| v as u32).collect()
    };
    for p in samples.as_chunks::<4>().0 {
        if p[3] == 0 {
            assert_eq!(*p, [0, 0, 0, 0]);
        } else {
            assert!(p[3] <= want[3] && p[..3] == want[..3], "{p:?} for {want:?}");
        }
    }
    let flat = d.flatten(&Default::default()).unwrap();
    let mut h = History::new(d.clone(), Default::default());
    let _ = h.translate(id, 3, -2, Parts::Both);
    let _ = h.orient_layer(id, Orientation::Rotate90, Parts::Both);
    let _ = h.orient(Orientation::Transverse);
    while h.undo().unwrap() {}
    assert!(*h.document() == d);
    assert_eq!(h.document().flatten(&Default::default()).unwrap(), flat);
    let mut e = d.clone();
    e.rasterize(id).unwrap();
    assert_eq!(e.flatten(&Default::default()).unwrap(), flat);
});
