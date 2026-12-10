//! Random layered documents for the file tests and fuzz targets: every kind of layer, mask, clipping, blend mode,
//! adjustment step, name (Unicode included) and a full set of metadata. Included with `#[path]`.

#![allow(dead_code)]

use brightkiln::imaging::adjust::{
    BrightnessContrast, ChannelMixer, ColorBalance, Curve, Curves, Exposure, Gamma, Greyscale, Hsl, Level, Levels,
    Posterize, Threshold, Vibrance, WhiteBalance,
};
use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{
    Brush, ColorRange, Combine, Command, Content, Document, Fill, Filter, Gradient, GradientKind, Guide, Layer,
    LayerId, LayerMask, LayerSettings, LayerSource, Parts, Resampling, Sample, SelectOp, Shape, ShapeKind, Spread,
    Stroke, StrokePoint, StrokeTool, TextAlign, TextFont, TextFrame, TextLayer, TextLayerFont, Tip, Wand,
};
use brightkiln::imaging::filter::{
    AddNoise, BoxBlur, Convolve, EdgeDetect, FilterOptions, GaussianBlur, Kernel, Light, Median, MorphOp, Morphology,
    NoiseKind, Sharpen, UnsharpMask,
};
use brightkiln::imaging::path::{Cap, Join, LineStyle};
use brightkiln::imaging::resample::{Affine, Projective, Sampler};
use brightkiln::imaging::{
    Background, Chromaticities, ChunkPlace, ColorSpace, Density, DensityUnit, Depth, IccProfile, ImageMeta, Mode,
    Orientation, PixelFormat, Raster, RawChunk, RawSegment, RenderingIntent, TextEntry, TextKind, Timestamp,
};
use brightkiln::text::{DecorationLine, DecorationStyle, FontStyle, FontWeight, Style};
use brightkiln::Rect;

/// A small deterministic generator (an LCG; the same numbers on every machine).
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n.max(1)
    }

    pub fn unit(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.0
    }
}

pub fn fmt_of(depth: Depth) -> PixelFormat {
    PixelFormat { mode: Mode::Rgba, depth, space: ColorSpace::Srgb }
}

/// A `w` x `h` picture of noisy colour with alpha from 0 to opaque; with `sparse`, most of it all zero (whole
/// tiles of nothing, which files leave out).
pub fn picture(rng: &mut Lcg, w: u32, h: u32, depth: Depth, sparse: bool) -> Raster {
    let mut r = Raster::new(w, h, fmt_of(depth)).unwrap();
    let (a, b) = (rng.below(5), rng.below(7));
    for y in 0..h {
        for x in 0..w {
            if sparse && (x / 64 + y / 64) % 3 != 0 {
                continue;
            }
            let alpha = match (x * 7 + y * 3 + a) % 5 {
                0 => 0.0,
                1 | 2 => 1.0,
                _ => rng.unit(),
            };
            let v = ((x + y * b) % 17) as f32 / 16.0;
            r.set_pixel(x, y, [v, rng.unit(), 1.0 - v, alpha]);
        }
    }
    r
}

pub fn grey(rng: &mut Lcg, w: u32, h: u32, depth: Depth) -> Raster {
    let f = PixelFormat { mode: Mode::Grey, depth, space: ColorSpace::Srgb };
    let mut r = Raster::new(w, h, f).unwrap();
    for y in 0..h {
        for x in 0..w {
            let v = match (x + 2 * y) % 4 {
                0 => 0.0,
                1 => 1.0,
                _ => rng.unit(),
            };
            r.set_pixel(x, y, [v, v, v, 1.0]);
        }
    }
    r
}

/// Every adjustment step an adjustment layer may hold, with values that are not the defaults.
pub fn adjustment(rng: &mut Lcg) -> Step {
    match rng.below(14) {
        0 => Step::Hsl(Hsl { hue: 40.0, saturation: 1.4, ..Default::default() }),
        1 => Step::Levels(Levels {
            master: Level { in_black: 0.1, gamma: 1.3, ..Default::default() },
            ..Default::default()
        }),
        2 => Step::Curves(Curves { red: Curve::new(vec![[0.0, 0.2], [0.4, 0.5], [1.0, 0.8]]), ..Default::default() }),
        3 => Step::Invert(Default::default()),
        4 => Step::BrightnessContrast(BrightnessContrast { brightness: 0.1, contrast: -0.2, ..Default::default() }),
        5 => Step::Exposure(Exposure { stops: 0.7, ..Default::default() }),
        6 => Step::Gamma(Gamma { gamma: 1.7, ..Default::default() }),
        7 => Step::Posterize(Posterize { levels: 5, ..Default::default() }),
        8 => Step::Threshold(Threshold { level: 0.3, ..Default::default() }),
        9 => Step::Vibrance(Vibrance { amount: 0.6, ..Default::default() }),
        10 => Step::ColorBalance(ColorBalance { midtones: [0.1, -0.05, 0.02], ..Default::default() }),
        11 => Step::WhiteBalance(WhiteBalance { temperature: 5000.0, tint: 0.1, ..Default::default() }),
        12 => Step::Greyscale(Greyscale::default()),
        _ => Step::ChannelMixer(ChannelMixer {
            matrix: [
                [0.5, 0.3, 0.2, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0, 0.1],
                [0.0, 0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ],
            ..Default::default()
        }),
    }
}

/// A small font made in-house at test time (2048 units to the em, overlapping strokes, rings and dots), for
/// text layers whose font is not the built-in one.
pub fn test_font() -> TextFont {
    static FONT: std::sync::OnceLock<TextFont> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        let src = "brightkiln font 1\nfamily DocFix\nunits 2048\nascent 1600\ndescent 500\nline_gap 200\n\
                   stroke 160\n\
                   glyph A 1300\nline 100 0 650 1500 1200 0\nline 300 500 1000 500\n\
                   glyph o 1200\nring 600 520 420 470\n\
                   glyph x 1100\nline 80 0 1020 1040\nline 80 1040 1020 0\n\
                   glyph . 500\ndot 250 120 110\n\
                   glyph W 1800\nwidth 220\nline 60 1500 450 0 900 1100 1350 0 1740 1500\n\
                   glyph U+0020 600\n";
        let ttf = brightkiln::fontgen::FontSource::parse(src).unwrap().to_ttf().unwrap();
        TextFont::from_bytes(&ttf, 0).unwrap()
    })
    .clone()
}

const TEXTS: [&str; 7] = ["Hello", "two\nlines", "Ax.o Wx", "", "  a  ", "é → 日本", "W\n\nA"];

/// Random text settings for a `w` x `h` canvas: either font, sizes 6 to 40, every alignment, and placements that
/// move (by fractions), turn, mirror, scale and skew; from 0.35 also spans (weights, italics, colours, sizes,
/// decorations, the other font), area frames and justified text, drawn from a second generator seeded by the
/// first's numbers so the main sequence stays as 0.34 drew it.
pub fn text_layer(rng: &mut Lcg, w: u32, h: u32) -> TextLayer {
    let text = TEXTS[rng.below(TEXTS.len() as u32) as usize];
    let mut t = TextLayer::new(text);
    if rng.below(2) == 0 {
        t.set_font(test_font());
    }
    let size = 6.0 + rng.below(35) as f32;
    t.set_size(size);
    t.set_color([rng.unit(), rng.unit(), rng.unit(), if rng.below(3) == 0 { rng.unit() } else { 1.0 }]);
    t.set_line_spacing([1.0, 0.8, 1.5, 0.0][rng.below(4) as usize]);
    t.align = [TextAlign::Left, TextAlign::Centre, TextAlign::Right][rng.below(3) as usize];
    t.antialias = rng.below(5) != 0;
    let mut r2 = Lcg(rng.0 ^ 0x9e37_79b9_7f4a_7c15);
    rich(&mut r2, &mut t, size);
    let (x, y) = (rng.below(w * 4) as f64 / 4.0 - 5.0, rng.below(h * 4) as f64 / 4.0 - 5.0);
    let local = match rng.below(6) {
        0 | 1 => Affine::IDENTITY,
        2 => Affine::rotate([15.0, -40.0, 90.0, 180.0][rng.below(4) as usize]),
        3 => Affine::flip_h(0.0),
        4 => Affine::scale(0.5 + rng.below(6) as f64 / 4.0, 0.5 + rng.below(6) as f64 / 4.0),
        _ => Affine::shear(rng.below(5) as f64 / 10.0 - 0.2, rng.below(3) as f64 / 10.0),
    };
    t.placement = local.then(&Affine::translate(x, y));
    t
}

/// Spans, a frame and an alignment for a text layer of root size `size`.
fn rich(r: &mut Lcg, t: &mut TextLayer, size: f32) {
    let n = t.text.text().len() as u32;
    for _ in 0..r.below(4) {
        let (a, b) = (r.below(n + 1) as usize, r.below(n + 1) as usize);
        let (a, b) = (a.min(b), a.max(b));
        let mut st = Style::new();
        match r.below(6) {
            0 => st = st.weight(FontWeight::bold()),
            1 => st = st.style(FontStyle::Italic),
            2 => st = st.color([r.unit(), r.unit(), r.unit(), 1.0]),
            3 => st = st.size_px(size * (0.5 + r.below(4) as f32 / 2.0)),
            4 => {
                let k =
                    [DecorationStyle::Solid, DecorationStyle::Double, DecorationStyle::Dotted, DecorationStyle::Wavy];
                st = st
                    .decoration(DecorationLine { underline: true, overline: false, line_through: r.below(2) == 0 })
                    .decoration_style(k[r.below(4) as usize]);
            }
            _ => {
                if !t.fonts.iter().any(|f| f.family == "DocFix") {
                    t.fonts.push(TextLayerFont::named(test_font()));
                }
                st = st.family("DocFix");
            }
        }
        // spans that would cross another or cut a character are left out
        let _ = t.text.push_span(a..b, st);
    }
    if r.below(3) == 0 {
        let width = 20.0 + r.below(120) as f64;
        let height = if r.below(2) == 0 { Some(10.0 + r.below(60) as f64) } else { None };
        t.frame = TextFrame::Area { width, height };
        if r.below(3) == 0 {
            t.align = TextAlign::Justify;
        }
    }
}

const NAMES: [&str; 6] = ["p", "Sky layer", "émoji 🌄", "", "a\"quote\\and\nnewline", "日本語"];

/// A random layer (groups up to `depth` levels more).
pub fn layer(rng: &mut Lcg, w: u32, h: u32, d: Depth, depth: u32) -> Layer {
    let kind = rng.below(if depth == 0 { 6 } else { 8 });
    let name = NAMES[rng.below(NAMES.len() as u32) as usize];
    let mut l = match kind {
        0..=3 => {
            let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
            let (x, y) = (rng.below(w + 20) as i32 - 10, rng.below(h + 20) as i32 - 10);
            let sparse = rng.below(3) == 0;
            Layer::pixels_at(name, picture(rng, lw, lh, d, sparse), x, y)
        }
        4 => Layer::adjustment(name, adjustment(rng)),
        5 => Layer::text(name, text_layer(rng, w, h)),
        _ => {
            let mut g = Layer::group(name);
            let n = rng.below(4);
            let kids = (0..n).map(|_| layer(rng, w, h, d, depth - 1)).collect();
            g.content = Content::Group { children: kids, pass_through: rng.below(2) == 0 };
            g
        }
    };
    l.blend = BlendMode::ALL[rng.below(19) as usize];
    l.opacity = if rng.below(2) == 0 { 1.0 } else { rng.unit() * 0.999 };
    l.clip = rng.below(4) == 0;
    l.visible = rng.below(8) != 0;
    l.locked = rng.below(5) == 0;
    if rng.below(3) == 0 {
        let (mw, mh) = (1 + rng.below(w), 1 + rng.below(h));
        let mut m = LayerMask::new(grey(rng, mw, mh, d), rng.below(w) as i32 - 5, rng.below(h) as i32 - 5);
        m.reveal_outside = rng.below(2) == 0;
        m.enabled = rng.below(6) != 0;
        l.mask = Some(m);
    }
    l
}

/// A random document of `layers` layers at the top (groups two levels deep), some layers removed afterwards so
/// that ids have gaps.
pub fn random_doc(seed: u64, w: u32, h: u32, d: Depth, layers: u32) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = Document::new(w, h, d).unwrap();
    for _ in 0..layers {
        doc.push(layer(&mut rng, w, h, d, 2)).unwrap();
    }
    if layers > 2 && rng.below(2) == 0 {
        let id = doc.layers()[1].id();
        doc.remove(id).unwrap();
    }
    if rng.below(2) == 0 {
        doc.set_meta(full_meta(seed));
    }
    doc
}

/// Metadata with every field set.
pub fn full_meta(seed: u64) -> ImageMeta {
    let s = seed as u8;
    ImageMeta {
        gamma: Some(45455),
        chromaticities: Some(Chromaticities {
            white: [31270, 32900],
            red: [64000, 33000],
            green: [30000, 60000],
            blue: [15000, 6000],
        }),
        srgb_intent: Some(RenderingIntent::RelativeColorimetric),
        icc: Some(IccProfile { name: "Display P3 ✓".into(), data: (0..300u32).map(|i| (i * 7) as u8 ^ s).collect() }),
        text: vec![
            TextEntry {
                key: "Title".into(),
                value: "A \"test\"\nwith lines".into(),
                language: String::new(),
                translated_key: String::new(),
                kind: TextKind::Latin1,
                compressed: false,
            },
            TextEntry {
                key: "Comment".into(),
                value: "日本語のテキスト".into(),
                language: "ja".into(),
                translated_key: "コメント".into(),
                kind: TextKind::Utf8,
                compressed: true,
            },
        ],
        density: Some(Density { x: 2835, y: 2835, unit: DensityUnit::Meter }),
        modified: Some(Timestamp { year: 2026, month: 11, day: 26, hour: 23, minute: 59, second: 60 }),
        exif: Some(b"Exif\0\0MM\0*\0\0\0\x08\0\0".iter().map(|b| b ^ (s & 1)).collect()),
        orientation: Orientation::Rotate90,
        significant_bits: Some([5, 6, 5, 8]),
        background: Some(Background::Rgb([1, 2, 65535])),
        png_chunks: vec![
            RawChunk { name: *b"prVt", data: vec![1, 2, 3], place: ChunkPlace::BeforePlte },
            RawChunk { name: *b"zzZz", data: vec![], place: ChunkPlace::AfterIdat },
        ],
        jpeg_segments: vec![RawSegment { marker: 0xE5, data: vec![9; 40] }],
    }
}

/// The blend modes OpenRaster holds exactly (Add only where it is exact, so not in random documents).
pub const ORA_BLENDS: [BlendMode; 15] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
    BlendMode::SoftLight,
    BlendMode::Difference,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

/// A random layer OpenRaster holds exactly: pixels or groups (isolated, or passing through at opacity 1), no
/// masks, clipping or adjustments.
pub fn ora_layer(rng: &mut Lcg, w: u32, h: u32, d: Depth, depth: u32) -> Layer {
    let kind = rng.below(if depth == 0 { 4 } else { 6 });
    let name = NAMES[rng.below(NAMES.len() as u32) as usize];
    let mut l = match kind {
        0..=3 => {
            let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
            let (x, y) = (rng.below(w + 20) as i32 - 10, rng.below(h + 20) as i32 - 10);
            let sparse = rng.below(3) == 0;
            Layer::pixels_at(name, picture(rng, lw, lh, d, sparse), x, y)
        }
        _ => {
            let mut g = Layer::group(name);
            let n = rng.below(4);
            let kids = (0..n).map(|_| ora_layer(rng, w, h, d, depth - 1)).collect();
            g.content = Content::Group { children: kids, pass_through: rng.below(2) == 0 };
            g
        }
    };
    l.blend = ORA_BLENDS[rng.below(15) as usize];
    let pass = matches!(l.content, Content::Group { pass_through: true, .. });
    l.opacity = if pass || rng.below(2) == 0 { 1.0 } else { rng.unit() * 0.999 };
    l.visible = rng.below(8) != 0;
    l.locked = rng.below(5) == 0;
    l
}

/// A random document OpenRaster holds exactly, with metadata a PNG file keeps when `meta`.
pub fn ora_doc(seed: u64, w: u32, h: u32, d: Depth, layers: u32) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = Document::new(w, h, d).unwrap();
    for _ in 0..layers {
        doc.push(ora_layer(&mut rng, w, h, d, 2)).unwrap();
    }
    if rng.below(2) == 0 {
        doc.set_meta(png_meta(seed));
    }
    doc
}

/// Metadata a PNG file keeps whole (`full_meta` without JPEG segments, the sRGB intent that would hide the
/// profile, a profile name outside Latin-1, a background that fits 8 bits, and the orientation still to apply,
/// which PNG keeps only inside EXIF data that has the tag).
pub fn png_meta(seed: u64) -> ImageMeta {
    let mut icc = full_meta(seed).icc;
    if let Some(i) = icc.as_mut() {
        i.name = "Display P3".into();
    }
    ImageMeta {
        srgb_intent: None,
        icc,
        background: Some(Background::Rgb([1, 2, 255])),
        orientation: Orientation::Normal,
        jpeg_segments: Vec::new(),
        ..full_meta(seed)
    }
}

/// A random adjustment PSD holds exactly (its values on PSD's grid).
pub fn psd_adjustment(rng: &mut Lcg) -> Step {
    let k = |rng: &mut Lcg, lo: u32, hi: u32| (lo + rng.below(hi - lo + 1)) as f32 / 255.0;
    match rng.below(6) {
        0 => Step::Invert(Default::default()),
        1 => Step::Posterize(Posterize { levels: 2 + rng.below(254), ..Default::default() }),
        2 => Step::Threshold(Threshold { level: k(rng, 1, 255), ..Default::default() }),
        3 => {
            let lv = |rng: &mut Lcg| Level {
                in_black: k(rng, 0, 100),
                in_white: k(rng, 150, 255),
                out_black: k(rng, 0, 255),
                out_white: k(rng, 0, 255),
                gamma: (10 + rng.below(990)) as f32 / 100.0,
            };
            Step::Levels(Levels {
                master: lv(rng),
                red: lv(rng),
                green: Level::default(),
                blue: lv(rng),
                ..Default::default()
            })
        }
        4 => {
            let c = |rng: &mut Lcg| {
                let n = 2 + rng.below(4);
                let pts = (0..n).map(|i| [(i * 255 / (n - 1)) as f32 / 255.0, k(rng, 0, 255)]).collect();
                Curve::new(pts)
            };
            Step::Curves(Curves {
                master: c(rng),
                red: c(rng),
                green: Curve::default(),
                blue: c(rng),
                ..Default::default()
            })
        }
        _ => {
            let v = |rng: &mut Lcg| (rng.below(401) as i32 - 200) as f32 / 100.0;
            let row = |rng: &mut Lcg| [v(rng), v(rng), v(rng), 0.0, v(rng)];
            Step::ChannelMixer(ChannelMixer {
                matrix: [row(rng), row(rng), row(rng), [0.0, 0.0, 0.0, 1.0, 0.0]],
                ..Default::default()
            })
        }
    }
}

/// A random layer PSD holds exactly: pixels, adjustments PSD holds and groups, with masks and clipping, every
/// blend mode, opacity on PSD's 1/255 grid (pass-through groups keep the normal blend mode they do not use).
pub fn psd_layer(rng: &mut Lcg, w: u32, h: u32, d: Depth, depth: u32) -> Layer {
    let kind = rng.below(if depth == 0 { 5 } else { 7 });
    let name = NAMES[rng.below(NAMES.len() as u32) as usize];
    let mut l = match kind {
        0..=3 => {
            let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
            let (x, y) = (rng.below(w + 20) as i32 - 10, rng.below(h + 20) as i32 - 10);
            let sparse = rng.below(3) == 0;
            Layer::pixels_at(name, picture(rng, lw, lh, d, sparse), x, y)
        }
        4 => Layer::adjustment(name, psd_adjustment(rng)),
        _ => {
            let mut g = Layer::group(name);
            let n = rng.below(4);
            let kids = psd_stack((0..n).map(|_| psd_layer(rng, w, h, d, depth - 1)).collect());
            g.content = Content::Group { children: kids, pass_through: rng.below(2) == 0 };
            g
        }
    };
    let pass = matches!(l.content, Content::Group { pass_through: true, .. });
    l.blend = if pass { BlendMode::Normal } else { BlendMode::ALL[rng.below(19) as usize] };
    l.opacity = if rng.below(2) == 0 { 1.0 } else { rng.below(256) as f32 / 255.0 };
    l.clip = rng.below(4) == 0;
    l.visible = rng.below(8) != 0;
    l.locked = rng.below(5) == 0;
    if rng.below(3) == 0 {
        let (mw, mh) = (1 + rng.below(w), 1 + rng.below(h));
        let mut m = LayerMask::new(grey(rng, mw, mh, d), rng.below(w) as i32 - 5, rng.below(h) as i32 - 5);
        m.reveal_outside = rng.below(2) == 0;
        m.enabled = rng.below(6) != 0;
        l.mask = Some(m);
    }
    l
}

/// A stack with clipping only where it clips something (not at the bottom, not onto an adjustment layer).
pub fn psd_stack(mut s: Vec<Layer>) -> Vec<Layer> {
    let mut base_adj = true;
    for l in &mut s {
        if l.clip && base_adj {
            l.clip = false;
        }
        if !l.clip {
            base_adj = matches!(l.content, Content::Adjustment(_));
        }
    }
    s
}

/// A random document PSD holds exactly, with metadata PSD keeps when the seed says so.
pub fn psd_doc(seed: u64, w: u32, h: u32, d: Depth, layers: u32) -> Document {
    let mut rng = Lcg(seed);
    let mut doc = Document::new(w, h, d).unwrap();
    let s = psd_stack((0..layers).map(|_| psd_layer(&mut rng, w, h, d, 2)).collect());
    for l in s {
        doc.push(l).unwrap();
    }
    if rng.below(2) == 0 {
        doc.set_meta(psd_meta(seed));
    }
    doc
}

/// Metadata PSD keeps whole: an ICC profile (PSD has no name for it), the density in pixels per inch, EXIF and XMP.
pub fn psd_meta(seed: u64) -> ImageMeta {
    let full = full_meta(seed);
    ImageMeta {
        icc: full.icc.map(|i| IccProfile { name: String::new(), ..i }),
        density: Some(Density { x: 72 + (seed % 500) as u32, y: 300, unit: DensityUnit::Inch }),
        exif: full.exif,
        text: vec![TextEntry {
            kind: TextKind::Utf8,
            ..TextEntry::new("XML:com.adobe.xmp", "<x:xmpmeta>é</x:xmpmeta>")
        }],
        ..ImageMeta::default()
    }
}

fn pick(rng: &mut Lcg, v: &[LayerId]) -> Option<LayerId> {
    (!v.is_empty()).then(|| v[rng.below(v.len() as u32) as usize])
}

fn of_kind(d: &Document, f: impl Fn(&Content) -> bool) -> Vec<LayerId> {
    d.ids().into_iter().filter(|&i| f(&d.layer(i).unwrap().content)).collect()
}

/// A random command for the document as it is: every kind of [`Command`], most of them valid (some fail, which
/// must change nothing).
pub fn command(rng: &mut Lcg, d: &Document) -> Command {
    let (w, h, depth) = (d.width(), d.height(), d.depth());
    let ids = d.ids();
    let px = of_kind(d, |c| matches!(c, Content::Pixels { .. }));
    let groups = of_kind(d, |c| matches!(c, Content::Group { .. }));
    let adj = of_kind(d, |c| matches!(c, Content::Adjustment(_)));
    let texts = of_kind(d, |c| matches!(c, Content::Text(_)));
    let masked: Vec<LayerId> = ids.iter().copied().filter(|&i| d.layer(i).unwrap().mask.is_some()).collect();
    let any = |rng: &mut Lcg| pick(rng, &ids).unwrap_or(LayerId::from_u64(1));
    loop {
        return match rng.below(34) {
            33 => {
                // guides on whole and half pixels, some off the canvas
                let n = rng.below(4) as usize;
                let g = (0..n)
                    .map(|_| {
                        let len = if rng.below(2) == 0 { w } else { h } as i64;
                        let at = (rng.below(2 * len as u32 + 21) as i64 - 10) as f64 / 2.0;
                        if rng.below(2) == 0 {
                            Guide::Vertical(at)
                        } else {
                            Guide::Horizontal(at)
                        }
                    })
                    .collect();
                Command::SetGuides(g)
            }
            31 | 32 => match filter(rng, d) {
                Some(f) => Command::Filter(f),
                None => continue,
            },
            29 => match pick(rng, &texts) {
                Some(id) => {
                    let Content::Text(old) = &d.layer(id).unwrap().content else { unreachable!() };
                    let mut t = old.clone();
                    match rng.below(4) {
                        0 => t = text_layer(rng, w, h),
                        1 => t.set_plain_text(TEXTS[rng.below(TEXTS.len() as u32) as usize]),
                        2 => t.set_size(6.0 + rng.below(35) as f32),
                        _ => t.align = [TextAlign::Left, TextAlign::Centre, TextAlign::Right][rng.below(3) as usize],
                    }
                    Command::SetText { id, text: t }
                }
                None => continue,
            },
            30 => match pick(rng, &texts) {
                Some(id) => Command::Rasterize(id),
                None => continue,
            },
            27 | 28 => match layer_transform(rng, d) {
                Some(c) => c,
                None => continue,
            },
            25 | 26 => geometry(rng, d),
            20 | 21 => match stroke(rng, d) {
                Some(s) => Command::Stroke(s),
                None => continue,
            },
            22 => match fill(rng, d) {
                Some(f) => Command::Fill(f),
                None => continue,
            },
            23 => match gradient(rng, d) {
                Some(g) => Command::Gradient(g),
                None => continue,
            },
            24 => match shape(rng, d) {
                Some(s) => Command::Shape(s),
                None => continue,
            },
            16..=18 => {
                let (op, combine) = select_op(rng, d);
                Command::Select { op, combine }
            }
            19 => match rng.below(2) {
                0 => Command::SelectionToMask(any(rng)),
                _ => match pick(rng, &px) {
                    Some(id) => Command::SelectionToAlpha(id),
                    None => continue,
                },
            },
            0 | 1 => {
                let parent = if rng.below(3) == 0 { pick(rng, &groups) } else { None };
                let n = parent.map_or(d.layers().len(), |p| d.layer(p).unwrap().children().len());
                Command::Insert { parent, index: rng.below(n as u32 + 1) as usize, layer: layer(rng, w, h, depth, 1) }
            }
            2 => Command::Remove(any(rng)),
            3 => {
                let parent = if rng.below(2) == 0 { pick(rng, &groups) } else { None };
                Command::Move { id: any(rng), parent, index: rng.below(3) as usize }
            }
            4 => Command::Duplicate(any(rng)),
            5 | 6 => {
                let id = any(rng);
                let Some(l) = d.layer(id) else { continue };
                let mut s = LayerSettings::of(l);
                match rng.below(7) {
                    0 => s.visible = !s.visible,
                    1 => s.opacity = rng.unit(),
                    2 => s.blend = BlendMode::ALL[rng.below(19) as usize],
                    3 => s.clip = !s.clip,
                    4 => s.pass_through = !s.pass_through,
                    5 => s.locked = !s.locked,
                    _ => s.name = NAMES[rng.below(NAMES.len() as u32) as usize].to_string(),
                }
                Command::SetSettings { id, settings: s }
            }
            7 => match pick(rng, &px) {
                Some(id) => Command::SetOffset { id, x: rng.below(w) as i32 - 10, y: rng.below(h) as i32 - 10 },
                None => continue,
            },
            8 => match pick(rng, &px) {
                Some(id) => {
                    let (lw, lh) = (1 + rng.below(w), 1 + rng.below(h));
                    let sparse = rng.below(2) == 0;
                    Command::SetPixels { id, raster: picture(rng, lw, lh, depth, sparse) }
                }
                None => continue,
            },
            9 | 10 => match pick(rng, &px) {
                Some(id) => {
                    let Content::Pixels { raster, .. } = &d.layer(id).unwrap().content else { unreachable!() };
                    let (rw, rh) = (raster.width(), raster.height());
                    let (x, y) = (rng.below(rw), rng.below(rh));
                    let (pw, ph) = (1 + rng.below((rw - x).min(48)), 1 + rng.below((rh - y).min(48)));
                    let pixels = picture(rng, pw, ph, depth, false);
                    Command::WritePixels { id, x: x as i32, y: y as i32, pixels }
                }
                None => continue,
            },
            11 => {
                let m = (rng.below(4) != 0).then(|| {
                    let (mw, mh) = (1 + rng.below(w), 1 + rng.below(h));
                    let g = grey(rng, mw, mh, depth);
                    let mut m = LayerMask::new(g, rng.below(w) as i32 - 5, rng.below(h) as i32 - 5);
                    m.reveal_outside = rng.below(2) == 0;
                    m
                });
                Command::SetMask { id: any(rng), mask: m }
            }
            12 => match pick(rng, &masked) {
                Some(id) => {
                    let r = &d.layer(id).unwrap().mask.as_ref().unwrap().raster;
                    let (rw, rh) = (r.width(), r.height());
                    let (x, y) = (rng.below(rw), rng.below(rh));
                    let (pw, ph) = (1 + rng.below((rw - x).min(32)), 1 + rng.below((rh - y).min(32)));
                    Command::WriteMask { id, x: x as i32, y: y as i32, pixels: grey(rng, pw, ph, depth) }
                }
                None => continue,
            },
            13 => match pick(rng, &adj) {
                Some(id) => Command::SetStep { id, step: adjustment(rng) },
                None => continue,
            },
            14 => Command::Replace { id: any(rng), layer: layer(rng, w, h, depth, 1) },
            _ => match rng.below(3) {
                0 => Command::SetDepth(if depth == Depth::U8 { Depth::U16 } else { Depth::U8 }),
                1 => Command::SetMeta(full_meta(rng.next_u32() as u64)),
                _ => Command::SetMeta(ImageMeta::default()),
            },
        };
    }
}

pub const ANCHORS: [Anchor; 9] = [
    Anchor::TopLeft,
    Anchor::Top,
    Anchor::TopRight,
    Anchor::Left,
    Anchor::Centre,
    Anchor::Right,
    Anchor::BottomLeft,
    Anchor::Bottom,
    Anchor::BottomRight,
];

pub const SAMPLERS: [Sampler; 6] =
    [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];

/// A random geometry command (2d1) for the document as it is: crops (some to the selection, which may fail),
/// canvas and image sizes, orientations and rotations, keeping canvases small (only shrinking past 200 x 150).
pub fn geometry(rng: &mut Lcg, d: &Document) -> Command {
    let (w, h) = (d.width(), d.height());
    let big = w * h > 200 * 150;
    let grow = |rng: &mut Lcg, n: u32| 1 + if big { rng.below(n) } else { rng.below(n + n / 2 + 8) };
    let delete = rng.below(2) == 0;
    let how = Resampling::with(SAMPLERS[rng.below(6) as usize]);
    match rng.below(if big { 5 } else { 6 }) {
        0 => {
            let (cw, ch) = (grow(rng, w), grow(rng, h));
            let (x, y) = (rng.below(w + 8) as i32 - 4, rng.below(h + 8) as i32 - 4);
            Command::Crop { rect: Some(Rect { x, y, w: cw as i32, h: ch as i32 }), delete }
        }
        1 => Command::Crop { rect: None, delete },
        2 => Command::CanvasSize { w: grow(rng, w), h: grow(rng, h), anchor: ANCHORS[rng.below(9) as usize], delete },
        3 => Command::Orient(Orientation::from_exif(1 + rng.below(8) as u16).unwrap()),
        4 => Command::ImageSize { w: grow(rng, w), h: grow(rng, h), how },
        _ => {
            let degrees = [-30.5, 12.0, 45.0, 90.0, 180.0, -90.0, 7.25, 360.0][rng.below(8) as usize];
            Command::Rotate { degrees, how }
        }
    }
}

/// A random point near the canvas (some outside it), in quarters of a pixel.
fn point(rng: &mut Lcg, w: u32, h: u32) -> [f32; 2] {
    [(rng.below(w * 4 + 40) as f32 - 20.0) / 4.0, (rng.below(h * 4 + 40) as f32 - 20.0) / 4.0]
}

/// A random selection op for the document as it is, every kind, most of them valid.
pub fn select_op(rng: &mut Lcg, d: &Document) -> (SelectOp, Combine) {
    let (w, h, depth) = (d.width(), d.height(), d.depth());
    let px = of_kind(d, |c| matches!(c, Content::Pixels { .. }));
    let ids = d.ids();
    let masked: Vec<LayerId> = ids.iter().copied().filter(|&i| d.layer(i).unwrap().mask.is_some()).collect();
    let combine = [Combine::Replace, Combine::Add, Combine::Subtract, Combine::Intersect][rng.below(4) as usize];
    let aa = rng.below(3) != 0;
    let sample = |rng: &mut Lcg| match pick(rng, &px) {
        Some(id) if rng.below(2) == 0 => Sample::Layer(id),
        _ => Sample::Merged,
    };
    let op = match rng.below(17) {
        0 | 1 => {
            let [x, y] = point(rng, w, h);
            let (rw, rh) = (rng.below(w * 4) as f32 / 4.0, rng.below(h * 4) as f32 / 4.0);
            if rng.below(2) == 0 {
                SelectOp::Rect { x, y, w: rw, h: rh, antialias: aa }
            } else {
                SelectOp::Ellipse { x, y, w: rw, h: rh, antialias: aa }
            }
        }
        2 => SelectOp::Polygon { points: (0..3 + rng.below(5)).map(|_| point(rng, w, h)).collect(), antialias: aa },
        3 => SelectOp::Lasso { points: (0..10 + rng.below(20)).map(|_| point(rng, w, h)).collect(), antialias: aa },
        4 => {
            let mut wd = Wand::at(rng.below(w) as i32, rng.below(h) as i32);
            wd.tolerance = rng.below(120) as f32;
            wd.contiguous = rng.below(3) != 0;
            wd.diagonal = rng.below(2) == 0;
            wd.sample = sample(rng);
            SelectOp::Wand(wd)
        }
        5 => {
            let mut cr = ColorRange::default();
            cr.color = [rng.unit(), rng.unit(), rng.unit(), rng.unit()];
            cr.tolerance = rng.below(100) as f32;
            cr.softness = rng.below(80) as f32;
            cr.sample = sample(rng);
            SelectOp::ColorRange(cr)
        }
        6 => match (rng.below(2), pick(rng, &px), pick(rng, &masked)) {
            (0, Some(id), _) => SelectOp::FromLayer { id, source: LayerSource::Alpha },
            (_, _, Some(id)) => SelectOp::FromLayer { id, source: LayerSource::Mask },
            _ => SelectOp::All,
        },
        7 => SelectOp::Set(Some(grey(rng, w, h, depth))),
        8 => SelectOp::All,
        9 => SelectOp::None,
        10 => SelectOp::Invert,
        11 => SelectOp::Grow(rng.below(7)),
        12 => SelectOp::Shrink(rng.below(7)),
        13 => SelectOp::Feather(rng.below(9) as f32 / 2.0),
        15 => SelectOp::Translate { dx: rng.below(21) as i32 - 10, dy: rng.below(21) as i32 - 10 },
        16 => SelectOp::Transform { map: projective(rng, w, h), nearest: rng.below(3) == 0 },
        _ => SelectOp::Border(1 + rng.below(6)),
    };
    let combine = if op.combines() { combine } else { Combine::Replace };
    (op, combine)
}

/// A random brush: any size (some under a pixel), hardness, opacity, flow, spacing and pressure use, sometimes an
/// image tip.
pub fn brush(rng: &mut Lcg, depth: Depth) -> Brush {
    let mut b = Brush::default();
    b.size = match rng.below(5) {
        0 => rng.below(100) as f32 / 100.0,
        1 => 20.0 + rng.below(40) as f32,
        _ => 1.0 + rng.below(80) as f32 / 4.0,
    };
    b.hardness = rng.unit();
    b.opacity = if rng.below(3) == 0 { 1.0 } else { rng.unit() };
    b.flow = if rng.below(3) == 0 { 1.0 } else { rng.unit() };
    b.spacing = [0.05, 0.1, 0.25, 0.5, 1.0, 1.5][rng.below(6) as usize];
    if rng.below(2) == 0 {
        b.size_pressure = rng.unit();
        b.opacity_pressure = rng.unit();
    }
    if rng.below(4) == 0 {
        let (tw, th) = (1 + rng.below(16), 1 + rng.below(16));
        b.tip =
            Tip::Image(if rng.below(2) == 0 { grey(rng, tw, th, depth) } else { picture(rng, tw, th, depth, false) });
    }
    b
}

/// Random points of a stroke near the canvas, with pressures.
pub fn stroke_points(rng: &mut Lcg, w: u32, h: u32, n: u32) -> Vec<StrokePoint> {
    (0..n)
        .map(|_| {
            let [x, y] = point(rng, w, h);
            StrokePoint::with_pressure(x, y, rng.unit())
        })
        .collect()
}

/// A random stroke for the document as it is: the brush, the eraser or the clone stamp on a pixel layer or a
/// mask (`None` when it has neither).
pub fn stroke(rng: &mut Lcg, d: &Document) -> Option<Stroke> {
    let (w, h, depth) = (d.width(), d.height(), d.depth());
    let px = of_kind(d, |c| matches!(c, Content::Pixels { .. }));
    let masked: Vec<LayerId> = d.ids().into_iter().filter(|&i| d.layer(i).unwrap().mask.is_some()).collect();
    let (id, mask) = match (rng.below(4), pick(rng, &px), pick(rng, &masked)) {
        (0, _, Some(m)) => (m, true),
        (_, Some(p), _) => (p, false),
        (_, None, Some(m)) => (m, true),
        _ => return None,
    };
    let blend = if rng.below(3) == 0 { BlendMode::ALL[rng.below(19) as usize] } else { BlendMode::Normal };
    let tool = match rng.below(5) {
        0 => StrokeTool::Erase,
        1 => {
            let source = match pick(rng, &px) {
                Some(s) if rng.below(2) == 0 => Sample::Layer(s),
                _ => Sample::Merged,
            };
            StrokeTool::Clone { source, dx: rng.below(41) as i32 - 20, dy: rng.below(41) as i32 - 20, blend }
        }
        _ => StrokeTool::Paint { color: [rng.unit(), rng.unit(), rng.unit(), rng.unit()], blend },
    };
    let n = 1 + rng.below(8);
    let mut s = Stroke::new(id, tool, brush(rng, depth), stroke_points(rng, w, h, n));
    s.mask = mask;
    Some(s)
}

/// A paint target of the document as it is: a pixel layer, or a layer's mask (`None` when it has neither).
fn target(rng: &mut Lcg, d: &Document) -> Option<(LayerId, bool)> {
    let px = of_kind(d, |c| matches!(c, Content::Pixels { .. }));
    let masked: Vec<LayerId> = d.ids().into_iter().filter(|&i| d.layer(i).unwrap().mask.is_some()).collect();
    match (rng.below(4), pick(rng, &px), pick(rng, &masked)) {
        (0, _, Some(m)) => Some((m, true)),
        (_, Some(p), _) => Some((p, false)),
        (_, None, Some(m)) => Some((m, true)),
        _ => None,
    }
}

fn color(rng: &mut Lcg) -> [f32; 4] {
    [rng.unit(), rng.unit(), rng.unit(), if rng.below(3) == 0 { rng.unit() } else { 1.0 }]
}

fn blend_of(rng: &mut Lcg) -> BlendMode {
    if rng.below(3) == 0 {
        BlendMode::ALL[rng.below(19) as usize]
    } else {
        BlendMode::Normal
    }
}

fn opacity_of(rng: &mut Lcg) -> f32 {
    if rng.below(2) == 0 {
        1.0
    } else {
        rng.unit()
    }
}

/// A random bucket fill for the document as it is.
pub fn fill(rng: &mut Lcg, d: &Document) -> Option<Fill> {
    let (id, mask) = target(rng, d)?;
    let px = of_kind(d, |c| matches!(c, Content::Pixels { .. }));
    let mut f = Fill::new(id, rng.below(d.width()) as i32, rng.below(d.height()) as i32, color(rng));
    f.mask = mask;
    f.tolerance = [0.0, 8.0, 32.0, 100.0, 255.0][rng.below(5) as usize];
    f.contiguous = rng.below(4) != 0;
    f.diagonal = rng.below(2) == 0;
    f.sample = match rng.below(4) {
        0 => Some(Sample::Merged),
        1 => pick(rng, &px).map(Sample::Layer),
        _ => None,
    };
    (f.opacity, f.blend) = (opacity_of(rng), blend_of(rng));
    Some(f)
}

/// A random gradient for the document as it is: every kind and spread, one to five stops (some at one place).
pub fn gradient(rng: &mut Lcg, d: &Document) -> Option<Gradient> {
    let (id, mask) = target(rng, d)?;
    let (w, h) = (d.width(), d.height());
    let start = point(rng, w, h);
    let end = if rng.below(8) == 0 { start } else { point(rng, w, h) };
    let n = 1 + rng.below(5);
    let mut pos: Vec<f32> = (0..n).map(|_| [0.0, 0.25, 0.5, 0.75, 1.0, rng.unit()][rng.below(6) as usize]).collect();
    pos.sort_by(f32::total_cmp);
    let stops = pos.into_iter().map(|p| (p, color(rng))).collect();
    let kind = if rng.below(2) == 0 { GradientKind::Linear } else { GradientKind::Radial };
    let mut g = Gradient::new(id, kind, start, end, stops);
    g.mask = mask;
    g.spread = [Spread::Pad, Spread::Repeat, Spread::Reflect][rng.below(3) as usize];
    (g.opacity, g.blend) = (opacity_of(rng), blend_of(rng));
    Some(g)
}

/// A random shape for the document as it is: every kind, filled, stroked or both, every join and cap.
pub fn shape(rng: &mut Lcg, d: &Document) -> Option<Shape> {
    let (id, mask) = target(rng, d)?;
    let (w, h) = (d.width(), d.height());
    let [x, y] = point(rng, w, h);
    let (bw, bh) = (rng.below(w * 4) as f32 / 4.0, rng.below(h * 4) as f32 / 4.0);
    let kind = match rng.below(4) {
        0 => ShapeKind::Rect { x, y, w: bw, h: bh },
        1 => ShapeKind::Ellipse { x, y, w: bw, h: bh },
        2 => ShapeKind::Polygon((0..1 + rng.below(7)).map(|_| point(rng, w, h)).collect()),
        _ => ShapeKind::Line((0..1 + rng.below(6)).map(|_| point(rng, w, h)).collect()),
    };
    let line = matches!(kind, ShapeKind::Line(_));
    let mut s = Shape::new(id, kind);
    s.mask = mask;
    match rng.below(3) {
        0 if !line => s.fill = Some(color(rng)),
        1 if !line => {
            s.fill = Some(color(rng));
            s.stroke = Some(color(rng));
        }
        _ => s.stroke = Some(color(rng)),
    }
    let mut l = LineStyle::new(rng.below(48) as f32 / 4.0);
    l.join = match rng.below(3) {
        0 => Join::Miter(1.0 + rng.below(10) as f32),
        1 => Join::Round,
        _ => Join::Bevel,
    };
    l.cap = [Cap::Butt, Cap::Round, Cap::Square][rng.below(3) as usize];
    s.line = l;
    s.antialias = rng.below(4) != 0;
    (s.opacity, s.blend) = (opacity_of(rng), blend_of(rng));
    Some(s)
}

/// A random map (canvas to canvas) for a document of `w` x `h`: whole-pixel moves, turns, scales and shears about
/// the canvas's middle, perspectives (the canvas onto a quad near it), and some that fail (singular, folding).
pub fn projective(rng: &mut Lcg, w: u32, h: u32) -> Projective {
    let (fw, fh) = (w as f64, h as f64);
    let (cx, cy) = (fw / 2.0, fh / 2.0);
    match rng.below(9) {
        0 => Projective::from(Affine::translate(rng.below(31) as f64 - 15.0, rng.below(31) as f64 - 15.0)),
        1 => Projective::from(Affine::translate(rng.below(40) as f64 / 4.0 - 5.0, rng.below(40) as f64 / 4.0 - 5.0)),
        2 => {
            let deg = [12.0, -33.5, 90.0, 180.0, 7.25, -90.0][rng.below(6) as usize];
            Projective::from(Affine::rotate_about(deg, cx, cy))
        }
        3 => {
            let (sx, sy) = (0.5 + rng.below(12) as f64 / 8.0, 0.5 + rng.below(12) as f64 / 8.0);
            let m = Affine::translate(-cx, -cy).then(&Affine::scale(sx, sy)).then(&Affine::translate(cx, cy));
            let k = rng.below(5) as f64 / 10.0 - 0.2;
            Projective::from(m.then(&Affine::shear(k, 0.0)))
        }
        4 => Projective::from(Affine::flip_h(fw)),
        5..=7 => {
            let j = |rng: &mut Lcg, s: f64| (rng.below(41) as f64 - 20.0) / 80.0 * s;
            let to = [
                [j(rng, fw), j(rng, fh)],
                [fw + j(rng, fw), j(rng, fh)],
                [fw + j(rng, fw), fh + j(rng, fh)],
                [j(rng, fw), fh + j(rng, fh)],
            ];
            Projective::quad([0.0, 0.0, fw, fh], to).unwrap_or(Projective::IDENTITY)
        }
        _ => match rng.below(3) {
            0 => Projective { a: 0.0, b: 0.0, d: 0.0, e: 0.0, ..Projective::IDENTITY },
            1 => Projective { g: -2.0 / fw, ..Projective::IDENTITY },
            _ => Projective { c: f64::NAN, ..Projective::IDENTITY },
        },
    }
}

/// Which parts of a layer a layer transform changes.
pub fn parts(rng: &mut Lcg) -> Parts {
    [Parts::Both, Parts::Both, Parts::Content, Parts::Mask][rng.below(4) as usize]
}

pub const ORIENTS: [Orientation; 8] = [
    Orientation::Normal,
    Orientation::MirrorHorizontal,
    Orientation::Rotate180,
    Orientation::MirrorVertical,
    Orientation::Transpose,
    Orientation::Rotate90,
    Orientation::Transverse,
    Orientation::Rotate270,
];

/// A random layer transform (2d2) for the document as it is: moves, free transforms and turns of any layer (some
/// locked, or naming a part it lacks: those fail), and moves and transforms of the selection's contents.
pub fn layer_transform(rng: &mut Lcg, d: &Document) -> Option<Command> {
    let (w, h) = (d.width(), d.height());
    let ids = d.ids();
    let id = pick(rng, &ids)?;
    let how = Resampling::with(SAMPLERS[rng.below(6) as usize]);
    let (dx, dy) = (rng.below(41) as i32 - 20, rng.below(41) as i32 - 20);
    Some(match rng.below(6) {
        0 => Command::Translate { id, dx, dy, parts: parts(rng) },
        1 | 2 => Command::Transform { id, map: projective(rng, w, h), how, parts: parts(rng) },
        3 => Command::OrientLayer { id, orientation: ORIENTS[rng.below(8) as usize], parts: parts(rng) },
        4 => {
            let (id, mask) = target(rng, d)?;
            Command::MoveSelected { id, mask, dx, dy }
        }
        _ => {
            let (id, mask) = target(rng, d)?;
            Command::TransformSelected { id, mask, map: projective(rng, w, h), how }
        }
    })
}

/// Filter settings shared by the random filter steps: every edge (wrapping sometimes), light, and dithers.
fn filter_base(rng: &mut Lcg) -> FilterOptions {
    let edge = match rng.below(8) {
        0 => brightkiln::imaging::Edge::Mirror,
        1 => brightkiln::imaging::Edge::Reflect,
        2 => brightkiln::imaging::Edge::Transparent,
        3 => brightkiln::imaging::Edge::Wrap,
        4 => brightkiln::imaging::Edge::Constant([0.2, 0.4, 0.6, 1.0]),
        _ => brightkiln::imaging::Edge::Clamp,
    };
    let light = [Light::Auto, Light::Stored, Light::Linear][rng.below(3) as usize];
    FilterOptions { edge, light, dither: dither_of(rng), ..FilterOptions::default() }
}

fn dither_of(rng: &mut Lcg) -> brightkiln::imaging::Dither {
    match rng.below(10) {
        0 => brightkiln::imaging::Dither::Ordered { size: [2, 4, 8, 16][rng.below(4) as usize], amount: None },
        1 => brightkiln::imaging::Dither::Diffusion {
            kernel: brightkiln::imaging::DiffusionKernel::FloydSteinberg,
            serpentine: rng.below(2) == 0,
        },
        _ => brightkiln::imaging::Dither::None,
    }
}

/// A random filter step of every kind a filter takes: small blurs and windows (local), seeded noise, adjustments,
/// and the steps that measure the whole image.
pub fn filter_step(rng: &mut Lcg) -> Step {
    let base = filter_base(rng);
    match rng.below(17) {
        0 => {
            let mut g = GaussianBlur::new(0.5 + rng.below(40) as f32 / 10.0);
            g.sigma_y = [g.sigma_x, 0.0, 1.5][rng.below(3) as usize];
            g.base = base;
            Step::GaussianBlur(g)
        }
        1 => Step::BoxBlur(BoxBlur { radius_x: rng.below(4), radius_y: rng.below(4), base }),
        2 => Step::Sharpen(Sharpen { amount: rng.unit() * 2.0, base }),
        3 => Step::UnsharpMask(UnsharpMask {
            amount: rng.unit() * 2.0,
            sigma: 0.5 + rng.unit() * 2.0,
            threshold: 0.0,
            base,
        }),
        4 => {
            let w: Vec<f32> = (0..9).map(|_| rng.below(5) as f32 - 1.0).collect();
            let k = Kernel::new(3, 3, w).unwrap();
            Step::Convolve(Convolve { kernel: k, bias: 0.0, base })
        }
        5 => Step::Median(Median { radius: 1 + rng.below(2), base, ..Median::default() }),
        6 => Step::Morphology(Morphology {
            op: [MorphOp::Dilate, MorphOp::Erode, MorphOp::Open, MorphOp::Close][rng.below(4) as usize],
            radius: 1 + rng.below(2),
            base,
            ..Morphology::default()
        }),
        7 => Step::AddNoise(AddNoise {
            kind: match rng.below(3) {
                0 => NoiseKind::Gaussian { sigma: rng.unit() * 0.2 },
                1 => NoiseKind::Uniform { amount: rng.unit() * 0.2 },
                _ => NoiseKind::SaltAndPepper { density: rng.unit() * 0.1 },
            },
            seed: rng.below(1000) as u64,
            alpha: rng.below(2) == 0,
            base,
            ..AddNoise::default()
        }),
        8 => Step::DetectEdges(EdgeDetect { base, ..EdgeDetect::default() }),
        9 => Step::Invert(brightkiln::imaging::adjust::AdjustOptions { dither: dither_of(rng), ..Default::default() }),
        10 => Step::AutoLevels(Default::default()),
        11 => Step::Equalize(Default::default()),
        12 => Step::SetAlpha { value: rng.unit(), base: Default::default() },
        13 => Step::MultiplyAlpha { factor: rng.unit() * 1.5, base: Default::default() },
        14 => Step::AlphaToGrey,
        _ => adjustment(rng),
    }
}

/// Random filter steps, one to three.
pub fn filter_steps(rng: &mut Lcg) -> Pipeline {
    let k = if rng.below(3) == 0 { 3 } else { 1 };
    let n = 1 + rng.below(k);
    Pipeline { steps: (0..n).map(|_| filter_step(rng)).collect(), ..Pipeline::default() }
}

/// A random filter for the document as it is: a pixel layer's pixels, or any layer's mask.
pub fn filter(rng: &mut Lcg, d: &Document) -> Option<Filter> {
    let (id, mask) = target(rng, d)?;
    let mut f = Filter::new(id, filter_steps(rng));
    f.mask = mask;
    Some(f)
}
