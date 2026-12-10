#![no_main]
//! Text layers (0.34; rich text 0.35) from fuzzed text, styles, frames and fonts (the built-in font, its bytes
//! damaged, or a font built in-house from fuzzed glyph text, as a span's second family): adding one fails cleanly
//! or draws pixels whose alpha is 0 only when all is 0 (of the colour asked, when it has one paint), moving,
//! turning and undoing give the document back exactly, and a `.bkimage` file holds it exactly.
use brightkiln::fontgen::FontSource;
use brightkiln::imaging::doc::{
    load, Content, Document, History, Layer, Parts, TextAlign, TextFont, TextFrame, TextLayer, TextLayerFont,
};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{Depth, Orientation};
use brightkiln::text::Style;
use libfuzzer_sys::fuzz_target;

fn num(b: &[u8], scale: f64) -> f64 {
    i16::from_le_bytes([b[0], b[1]]) as f64 / scale
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 28 {
        return;
    }
    let (head, rest) = data.split_at(28);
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
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    let mut t = TextLayer::new(&text);
    let other = head[0] % 3 != 0;
    if head[22] & 1 == 0 {
        t.set_font(font.clone());
    } else if other {
        t.fonts.push(TextLayerFont::new("Fuzzed", font.clone()));
    }
    t.set_size(0.5 + (head[1] as f32) / 4.0);
    t.set_line_spacing(head[2] as f64 / 64.0);
    t.align = [TextAlign::Left, TextAlign::Centre, TextAlign::Right, TextAlign::Justify][head[3] as usize % 4];
    t.antialias = head[4] & 1 == 0;
    t.set_color([head[5], head[6], head[7], head[8]].map(|v| v as f32 / 255.0));
    t.placement = Affine {
        a: num(&head[9..], 16384.0),
        b: num(&head[11..], 16384.0),
        c: num(&head[13..], 64.0),
        d: num(&head[15..], 16384.0),
        e: num(&head[17..], 16384.0),
        f: num(&head[19..], 64.0),
    };
    if head[22] & 2 != 0 {
        let width = head[23] as f64 + 0.5;
        let height = (head[22] & 4 != 0).then_some(head[24] as f64 / 2.0);
        t.frame = TextFrame::Area { width, height };
    }
    // spans: styles read from the text after the layer's (CSS declarations), over ranges the head gives
    let css = String::from_utf8_lossy(&rest[rest.len().min(64)..]).to_string();
    let n = t.text.text().len();
    for (k, decl) in css.split('|').take(4).enumerate() {
        if let Ok(style) = Style::from_css(decl) {
            let (a, b) = (head[25 + k % 3] as usize % (n + 1), (head[25 + (k + 1) % 3] as usize) % (n + 1));
            let _ = t.text.push_span(a.min(b)..a.max(b), style);
        }
    }
    let one_paint = t.text.spans().iter().all(|s| s.style.color.is_none() && s.style.text_decoration_line.is_none());
    let depth = if head[21] & 1 == 0 { Depth::U8 } else { Depth::U16 };
    let mut d = Document::new(48, 48, depth).unwrap();
    let Ok(id) = d.push(Layer::text("t", t)) else { return };
    let Content::Text(t) = &d.layer(id).unwrap().content else { panic!("a text layer") };
    let (r, _, _) = t.drawn().expect("drawn");
    let wide = depth == Depth::U16;
    let top = if wide { 65535.0 } else { 255.0 };
    let code = |v: f32| (v * top).round() as u32;
    let want = t.root().color.map(code);
    // the pixels a band of rows at a time (a layer may be 2^26 pixels: the harness holds one band, not a copy)
    let fmt = r.format();
    let stride = r.width() as usize * fmt.bytes_per_pixel();
    let mut band = vec![0u8; stride * 64];
    for y in (0..r.height()).step_by(64) {
        let h = 64.min(r.height() - y);
        let rect = brightkiln::Rect { x: 0, y: y as i32, w: r.width() as i32, h: h as i32 };
        let buf = &mut band[..stride * h as usize];
        r.read_rect(rect, fmt, buf, stride).unwrap();
        for px in buf.chunks(fmt.bytes_per_pixel()) {
            let p: [u32; 4] = std::array::from_fn(|k| {
                if wide {
                    u16::from_ne_bytes([px[2 * k], px[2 * k + 1]]) as u32
                } else {
                    px[k] as u32
                }
            });
            if p[3] == 0 {
                assert_eq!(p, [0, 0, 0, 0]);
            } else if one_paint {
                assert!(p[3] <= want[3] && p[..3] == want[..3], "{p:?} for {want:?}");
            }
        }
    }
    let bytes = d.to_bkimage(&Default::default()).unwrap();
    assert!(load(&bytes, &Default::default()).unwrap().document == d);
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
