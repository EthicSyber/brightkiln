//! text_lab: brightkiln's text engine from Rust, end to end, with no window.
//!
//! ```text
//! cargo run --release --example text_lab -- OUT_FOLDER [--font FONT_FILE]
//! ```
//!
//! It lays rich text out and draws it: styles as CSS on one paragraph (`styles.png`, with each span's normal CSS),
//! a paragraph wrapped at two widths in four alignments (`wrap/`, with every line's box), hit testing (`hit/`: the
//! nearest caret to points, a selection), glyphs drawn by a renderer of its own from their bitmaps, the same
//! pixels as the engine's (`glyphs/`), Unicode's rules on a mixed sample (`unicode.txt`), UI labels that wrap,
//! align, cut with an ellipsis and show rich text (`ui/`), and a document with a point and an area text layer,
//! saved, opened again and flattened (`layers/`). With `--font`, the font file's faces join the font set under
//! their own family (the `serif` family and the fallback) and the text layers use it as `Brand` (bk_sans
//! otherwise). Everything goes into OUT_FOLDER (made if missing), with `summary.txt`.
//! `python/text_lab.py` (Python) and `examples/text_lab.c` (C) do the same work and write the same files, byte for
//! byte (`python/tests/test_text_lab.py` checks it; `tests/text_lab.rs` runs this one). Positions in the files are
//! byte offsets in the text's UTF-8, and lengths are printed as thousandths of a pixel rounded the same way in all
//! three.

use brightkiln::imageio::encode_png;
use brightkiln::imaging::doc::{
    self, Content, Document, Layer, LoadOptions, RenderOptions, SaveOptions, TextAlign, TextFont, TextFrame, TextLayer,
    TextLayerFont,
};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{self, Depth, EncodeOptions, ImageMeta};
use brightkiln::text::{Affinity, Align, FontSet, Generic, Layout, LayoutOptions, LineEnd, RichText, Style};
use brightkiln::ui::{TextOverflow, Ui};
use brightkiln::unicode::{self, AmbiguousWidth, BreakKind, EastAsianWidth};
use brightkiln::{Color, Font, Rect, Surface};
use std::fs;
use std::path::Path;

/// A length in pixels as thousandths, rounded half up, so every language prints the same digits.
fn milli(v: f32) -> String {
    milli64(f64::from(v))
}

fn milli64(v: f64) -> String {
    let m = (v * 1000.0 + 0.5).floor() as i64;
    format!("{}{}.{:03}", if m < 0 { "-" } else { "" }, m.abs() / 1000, m.abs() % 1000)
}

/// A pixel coordinate: rounded half up.
fn px(v: f32) -> i32 {
    (f64::from(v) + 0.5).floor() as i32
}

const WHITE: Color = Color::new(255, 255, 255, 255);

fn css(s: &str) -> Result<Style, String> {
    Style::from_css(s).map_err(|e| format!("{s:?}: {e}"))
}

/// Rich text with a root style and spans over the first place each piece of text is found.
fn rich(text: &str, root: &str, spans: &[(&str, &str)]) -> Result<RichText, String> {
    let mut r = RichText::new(text, css(root)?);
    for &(piece, style) in spans {
        let at = text.find(piece).ok_or_else(|| format!("{piece:?} is not in the text"))?;
        r.push_span(at..at + piece.len(), css(style)?).map_err(|e| e.to_string())?;
    }
    Ok(r)
}

/// A white surface `pad` pixels larger than the layout on each side, the layout drawn in it.
fn drawn(set: &FontSet, layout: &Layout, pad: i32) -> Surface {
    let (w, h) = layout.size();
    let mut s = Surface::new(w.ceil() as u32 + 2 * pad as u32, h.ceil() as u32 + 2 * pad as u32);
    s.fill(WHITE);
    layout.draw(set, &mut s, pad, pad);
    s
}

fn write(out: &Path, rel: &str, data: &[u8]) -> Result<(), String> {
    let p = out.join(rel);
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))
}

fn write_png(out: &Path, rel: &str, s: &Surface) -> Result<(), String> {
    write(out, rel, &encode_png(s)?)
}

fn line_end(e: LineEnd) -> &'static str {
    match e {
        LineEnd::Wrap => "wrap",
        LineEnd::Break => "break",
        LineEnd::End => "end",
    }
}

fn affinity(a: Affinity) -> &'static str {
    match a {
        Affinity::Downstream => "downstream",
        Affinity::Upstream => "upstream",
    }
}

/// The font set: bk_sans, and the font file's faces (the `serif` family and the fallback) when given.
fn fonts(font: Option<&[u8]>, lines: &mut Vec<String>) -> Result<FontSet, String> {
    let mut set = FontSet::new();
    if let Some(bytes) = font {
        let ids = set.add_bytes(bytes).map_err(|e| format!("the font: {e}"))?;
        let family = set.families().last().copied().unwrap_or("bk_sans").to_string(); // the family added last
        set.set_generic(Generic::Serif, &family);
        set.push_fallback(&family);
        lines.push(format!("fonts: bk_sans, and {family} (faces: {}) as serif and the fallback", ids.len()));
    } else {
        lines.push("fonts: bk_sans".to_string());
    }
    Ok(set)
}

const STYLED: &str =
    "Styles are CSS: bold, italic, synthesized bold italic, coloured, spaced out, a larger size, a serif \
     family, and underlined, overlined, struck through, dotted, dashed and wavy text.";
const STYLE_ROOT: &str = "font-size: 18px; color: #202020; line-height: 1.4";
const STYLE_SPANS: &[(&str, &str)] = &[
    ("bold", "font-weight: bold"),
    ("italic", "font-style: italic"),
    ("synthesized bold italic", "font-weight: 800; font-style: oblique 20deg"),
    ("coloured", "color: rgb(176 58 46)"),
    ("spaced out", "letter-spacing: 3px"),
    ("a larger size", "font-size: 1.4em"),
    ("a serif family", "font-family: serif"),
    ("underlined", "text-decoration: underline"),
    ("overlined", "text-decoration: overline steelblue"),
    ("struck through", "text-decoration: line-through"),
    ("dotted", "text-decoration: underline dotted"),
    ("dashed", "text-decoration: underline dashed #1e8449"),
    ("wavy", "text-decoration: underline wavy #b03a2e"),
];

/// One paragraph showing every property, and each style's normal CSS.
fn styles(out: &Path, set: &FontSet, lines: &mut Vec<String>) -> Result<(), String> {
    let r = rich(STYLED, STYLE_ROOT, STYLE_SPANS)?;
    let layout = set.layout(&r, &LayoutOptions::new().width(360.0));
    write_png(out, "styles.png", &drawn(set, &layout, 8))?;
    let mut t = format!("root: {}\n", r.root().to_css());
    for s in r.spans() {
        t += &format!("{} {}: {}\n", s.range.start, s.range.end, s.style.to_css());
    }
    write(out, "styles.txt", t.as_bytes())?;
    lines.push(format!("styles: {} spans, {} lines", r.spans().len(), layout.lines().len()));
    Ok(())
}

const PARAGRAPH: &str = "A kiln turns raw clay into stoneware. Lines wrap where Unicode allows, and justified lines \
                         stretch to both edges.\nA line break ends a paragraph.";
const ALIGNS: &[(&str, Align)] =
    &[("start", Align::Start), ("end", Align::End), ("center", Align::Center), ("justify", Align::Justify)];
const WIDTHS: &[f32] = &[140.0, 220.0];

/// One paragraph at two widths in four alignments, the width marked, and every line's box.
fn wrap(out: &Path, set: &FontSet, lines: &mut Vec<String>) -> Result<(), String> {
    let r = rich(PARAGRAPH, "font-size: 16px; color: #202020", &[])?;
    let mut t = String::new();
    let mut counts = Vec::new();
    for &w in WIDTHS {
        for &(name, align) in ALIGNS {
            let layout = set.layout(&r, &LayoutOptions::new().width(w).align(align));
            let (_, h) = layout.size();
            let mut s = Surface::new(w as u32 + 16, h.ceil() as u32 + 16);
            s.fill(WHITE);
            let mark = Color::new(200, 210, 230, 255);
            s.rect(Rect { x: 7, y: 0, w: 1, h: s.height() as i32 }, mark);
            s.rect(Rect { x: 8 + w as i32, y: 0, w: 1, h: s.height() as i32 }, mark);
            layout.draw(set, &mut s, 8, 8);
            write_png(out, &format!("wrap/{name}_{w}.png"), &s)?;
            t += &format!("{name} {w}:\n");
            for l in layout.lines() {
                t += &format!(
                    "  {}-{} {} top {} baseline {} height {} x {} width {} hanging {}\n",
                    l.range.start,
                    l.range.end,
                    line_end(l.end),
                    milli(l.top),
                    milli(l.baseline),
                    milli(l.height),
                    milli(l.x),
                    milli(l.width),
                    milli(l.hanging)
                );
            }
            counts.push(layout.lines().len().to_string());
        }
    }
    write(out, "wrap/lines.txt", t.as_bytes())?;
    lines.push(format!("wrap: lines {}", counts.join(" ")));
    Ok(())
}

const CARETS: &str = "Carets: naïve café, e\u{301}, Ελληνικά, Ёлка; done.";
const POINTS: &[(f32, f32)] = &[(-5.0, 5.0), (40.0, 5.0), (400.0, 5.0), (0.0, 40.0), (61.0, 40.0), (100.0, 70.0)];

/// The nearest caret to points, carets at each, and a selection.
fn hit(out: &Path, set: &FontSet, lines: &mut Vec<String>) -> Result<(), String> {
    let r = rich(CARETS, "font-size: 20px; color: #202020", &[])?;
    let layout = set.layout(&r, &LayoutOptions::new().width(170.0));
    let (w, h) = layout.size();
    let mut s = Surface::new(w.ceil() as u32 + 16, h.ceil() as u32 + 16);
    s.fill(WHITE);
    let start = CARETS.find("café").ok_or("no café")?;
    let end = CARETS.find("ηνικά").ok_or("no ηνικά")?;
    let mut t = String::new();
    for rect in layout.selection_rects(start..end) {
        s.rect(
            Rect { x: 8 + px(rect.x), y: 8 + px(rect.y), w: px(rect.w), h: px(rect.h) },
            Color::new(207, 226, 243, 255),
        );
        t += &format!(
            "selection {start}-{end}: x {} y {} w {} h {}\n",
            milli(rect.x),
            milli(rect.y),
            milli(rect.w),
            milli(rect.h)
        );
    }
    layout.draw(set, &mut s, 8, 8);
    for &(x, y) in POINTS {
        let (at, a) = layout.offset_at(x, y);
        let c = layout.caret(at, a);
        s.rect(Rect { x: 8 + px(c.x), y: 8 + px(c.y), w: 1, h: px(c.h) }, Color::new(200, 30, 30, 255));
        t += &format!(
            "point {} {}: byte {at} {}, caret x {} y {} h {}\n",
            milli(x),
            milli(y),
            affinity(a),
            milli(c.x),
            milli(c.y),
            milli(c.h)
        );
    }
    write_png(out, "hit/hit.png", &s)?;
    write(out, "hit/hits.txt", t.as_bytes())?;
    lines.push(format!("hit: {} lines, {} points", layout.lines().len(), POINTS.len()));
    Ok(())
}

/// Alpha times coverage, rounded as the library rounds it.
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// The glyphs drawn from their bitmaps by this program, and by the engine: the same pixels.
fn glyphs(out: &Path, set: &FontSet, lines: &mut Vec<String>) -> Result<(), String> {
    let r = rich("Own renderer: Kiln ΩЖ", "font-size: 24px; color: #7a2e12", &[("Kiln", "font-weight: bold")])?;
    let layout = set.layout(&r, &LayoutOptions::new());
    let engine = drawn(set, &layout, 0);
    let mut own = Surface::new(engine.width(), engine.height());
    own.fill(WHITE);
    let mut t = String::new();
    for g in layout.glyphs() {
        let pen = g.pen_at(0.0, 0.0);
        let b = set.glyph_bitmap(g, pen.quarter);
        let c = g.color.map(|v| (f64::from(v.clamp(0.0, 1.0)) * 255.0 + 0.5).floor() as u32);
        for row in 0..b.height() {
            for col in 0..b.width() {
                let cov = u32::from(b.coverage()[row * b.width() + col]);
                if cov > 0 {
                    let x = pen.x + i64::from(b.left()) + col as i64;
                    let y = pen.baseline - i64::from(b.top()) + row as i64;
                    let a = mul255(c[3], cov) as u8;
                    own.set(x as i32, y as i32, Color::new(c[0] as u8, c[1] as u8, c[2] as u8, a));
                }
            }
        }
        t += &format!(
            "glyph {} face {} cluster {} pen {}+{}/4 {} bitmap {}x{} at {} {}\n",
            g.glyph.0,
            g.face_id.0,
            g.cluster,
            pen.x,
            pen.quarter,
            pen.baseline,
            b.width(),
            b.height(),
            b.left(),
            b.top()
        );
    }
    if own.as_bytes() != engine.as_bytes() {
        return Err("the glyphs drawn from their bitmaps differ from the engine's drawing".into());
    }
    write_png(out, "glyphs/own.png", &own)?;
    write_png(out, "glyphs/engine.png", &engine)?;
    write(out, "glyphs/glyphs.txt", t.as_bytes())?;
    lines.push(format!("glyphs: {} drawn from their bitmaps, the same pixels as the engine's", layout.glyphs().len()));
    Ok(())
}

/// East_Asian_Width as its abbreviation, as C and Python give it.
fn eaw(w: EastAsianWidth) -> &'static str {
    match w {
        EastAsianWidth::Neutral => "N",
        EastAsianWidth::Ambiguous => "A",
        EastAsianWidth::Halfwidth => "H",
        EastAsianWidth::Fullwidth => "F",
        EastAsianWidth::Narrow => "Na",
        EastAsianWidth::Wide => "W",
    }
}

const SAMPLE: &str = "e\u{301}👍🏽 日本語 don't 3.14 Ж\tend";

/// Unicode's rules on a mixed sample: clusters, words, breaks, widths and each character's properties.
fn unicode_rules(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    let mut t = format!("sample: {} bytes, {} code points (listed below)\n", SAMPLE.len(), SAMPLE.chars().count());
    let clusters: Vec<String> = unicode::grapheme_indices(SAMPLE).map(|(i, _)| i.to_string()).collect();
    t += &format!("grapheme clusters at: {}\n", clusters.join(" "));
    for (i, w) in unicode::word_segment_indices(SAMPLE) {
        t += &format!("word {}-{}{}\n", i, i + w.len(), if unicode::is_word_like(w) { " word-like" } else { "" });
    }
    for b in unicode::line_breaks(SAMPLE) {
        t += &format!("break {} {}\n", b.offset, if b.kind == BreakKind::Mandatory { "mandatory" } else { "allowed" });
    }
    let (narrow, wide) =
        (unicode::str_width(SAMPLE, AmbiguousWidth::Narrow), unicode::str_width(SAMPLE, AmbiguousWidth::Wide));
    t += &format!("width: {narrow} cells ({wide} with ambiguous characters wide)\n");
    for c in SAMPLE.chars() {
        t += &format!(
            "U+{:04X} {} {} {} {}\n",
            c as u32,
            unicode::script(c).code(),
            unicode::general_category(c).abbr(),
            eaw(unicode::east_asian_width(c)),
            unicode::char_width(c, AmbiguousWidth::Narrow)
        );
    }
    write(out, "unicode.txt", t.as_bytes())?;
    lines.push(format!("unicode: {} clusters, {narrow} cells", clusters.len()));
    Ok(())
}

/// UI labels on the text engine: wrapping, alignment, an ellipsis, a rich label, a placeholder, a wrapped text area.
fn ui(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: brightkiln::ui::UiError| e.to_string();
    let mut u = Ui::new(300, 260);
    let col = u.add_column(u.root()).map_err(e)?;
    let note = u.add_label(col, "A label long enough to wrap onto several lines, centred").map_err(e)?;
    u.set_wrap_width(note, Some(150.0)).map_err(e)?;
    u.set_text_align(note, Align::Center).map_err(e)?;
    let cut = u.add_label(col, "A label cut with an ellipsis where it stops fitting").map_err(e)?;
    u.set_wrap_width(cut, Some(170.0)).map_err(e)?;
    u.set_max_lines(cut, Some(1)).map_err(e)?;
    u.set_text_overflow(cut, TextOverflow::Ellipsis).map_err(e)?;
    let r = rich(
        "Rich labels: bold, red and underlined",
        "",
        &[("bold", "font-weight: bold"), ("red", "color: #e05040"), ("underlined", "text-decoration: underline")],
    )?;
    let rich_label = u.add_rich_label(col, &r).map_err(e)?;
    let name = u.add_text_input(col, "").map_err(e)?;
    u.set_placeholder(name, "A placeholder").map_err(e)?;
    let area =
        u.add_text_area(col, "A text area wraps its lines at its width, and edits by grapheme cluster.").map_err(e)?;
    u.set_wrap(area, true).map_err(e)?;
    let mut s = Surface::new(300, 260);
    s.fill(Color::new(32, 34, 40, 255));
    u.draw(&mut s);
    write_png(out, "ui/ui.png", &s)?;
    let flag = |b: bool| if b { "truncated" } else { "all shown" };
    let t = format!(
        "wrapped label: {}\nellipsis label: {}\nrich label: {}\n",
        flag(u.is_truncated(note)),
        flag(u.is_truncated(cut)),
        flag(u.is_truncated(rich_label))
    );
    write(out, "ui/labels.txt", t.as_bytes())?;
    lines.push(format!("ui: the ellipsis label {}", flag(u.is_truncated(cut))));
    Ok(())
}

const BODY: &str = "Area text wraps at its frame's width and justifies its lines; the lines below the frame's height \
                    are not drawn, and the layout says how many show.";

/// A document with a point and an area text layer, saved, opened again and flattened.
fn layers(out: &Path, font: &[u8], lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let brand = TextFont::from_bytes(font, 0).map_err(e)?;
    let mut doc = Document::new(320, 130, Depth::U8).map_err(e)?;

    let mut title = TextLayer::new("Text layers");
    title.text =
        rich("Text layers", "font-family: Brand; font-size: 30px; color: #7a2e12", &[("layers", "font-weight: bold")])?;
    title.fonts.push(TextLayerFont::new("Brand", brand.clone()));
    title.align = TextAlign::Centre;
    title.placement = Affine::translate(160.0, 8.0);
    doc.push(Layer::text("title", title)).map_err(e)?;

    let mut body = TextLayer::new(BODY);
    body.text = rich(
        BODY,
        "font-family: Brand; font-size: 15px; color: #202020; line-height: 1.3",
        &[("justifies", "font-style: italic")],
    )?;
    body.fonts.push(TextLayerFont::new("Brand", brand));
    body.frame = TextFrame::Area { width: 280.0, height: Some(60.0) };
    body.align = TextAlign::Justify;
    body.placement = Affine::translate(20.0, 56.0);
    doc.push(Layer::text("body", body)).map_err(e)?;

    let path = out.join("layers").join("text.bkimage");
    fs::create_dir_all(out.join("layers")).map_err(|e| e.to_string())?;
    doc.save(&path, &SaveOptions::default()).map_err(e)?;
    let back = doc::open(&path, &LoadOptions::default()).map_err(e)?.document;
    let flat = doc.flatten(&RenderOptions::default()).map_err(e)?;
    if back.flatten(&RenderOptions::default()).map_err(e)?.to_bytes() != flat.to_bytes() {
        return Err("the document read back draws differently".into());
    }
    let png = out.join("layers").join("flat.png");
    imaging::save(&png, &flat, &ImageMeta::default(), &EncodeOptions::for_path(&png).map_err(e)?).map_err(e)?;
    let mut t = String::new();
    for l in back.layers() {
        if let Content::Text(text) = &l.content {
            let laid = text.layout().map_err(e)?;
            t += &format!(
                "{}: {} lines, {} shown, offset {} {}\n",
                l.name,
                laid.layout.lines().len(),
                laid.shown,
                milli64(laid.offset.0),
                milli64(laid.offset.1)
            );
        }
    }
    write(out, "layers/layers.txt", t.as_bytes())?;
    lines.push(format!("layers: {} text layers saved, read back and flattened", back.layers().len()));
    Ok(())
}

/// Runs every section into `out`, with a font file's bytes if given, and gives the summary's lines.
pub fn run(out: &Path, font: Option<&[u8]>) -> Result<Vec<String>, String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut lines = Vec::new();
    let set = fonts(font, &mut lines)?;
    styles(out, &set, &mut lines)?;
    wrap(out, &set, &mut lines)?;
    hit(out, &set, &mut lines)?;
    glyphs(out, &set, &mut lines)?;
    unicode_rules(out, &mut lines)?;
    ui(out, &mut lines)?;
    layers(out, font.unwrap_or(Font::builtin_bytes()), &mut lines)?;
    write(out, "summary.txt", (lines.join("\n") + "\n").as_bytes())?;
    Ok(lines)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut out, mut font) = (None, None);
    while let Some(a) = args.next() {
        if a == "--font" {
            font = Some(args.next().unwrap_or_else(|| usage()));
        } else if out.is_none() && !a.starts_with('-') {
            out = Some(a);
        } else {
            usage();
        }
    }
    let out = out.unwrap_or_else(|| usage());
    let bytes = font.map(|p| {
        fs::read(&p).unwrap_or_else(|e| {
            eprintln!("text_lab: {p}: {e}");
            std::process::exit(1)
        })
    });
    match run(Path::new(&out), bytes.as_deref()) {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            println!("text_lab: done, files in {out}");
        }
        Err(e) => {
            eprintln!("text_lab: {e}");
            std::process::exit(1);
        }
    }
}

fn usage() -> ! {
    eprintln!("usage: text_lab OUT_FOLDER [--font FONT_FILE]");
    std::process::exit(2);
}
