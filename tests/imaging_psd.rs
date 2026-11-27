//! Reading PSD and PSB files (`imaging::doc` and `Format::Psd`, 0.34 1b3a): hand-made files of every part the
//! reader maps, the flattened image of every colour mode, metadata, and damaged and hostile files failing
//! cleanly.

#[path = "support/psd_fix.rs"]
mod psd_fix;

use brightkiln::imaging::adjust::{Curve, Level};
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{self, Content, DocFormat, Document, Layer, LoadOptions};
use brightkiln::imaging::{
    self, ColorSpace, Density, DensityUnit, Depth, ErrorKind, Format, ImagingError, Limits, Mode, OpenOptions,
    PixelFormat, Raster,
};
use psd_fix::{build, picture, planes8, PChannel, PFile, PLayer, PMask};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const RGB: u16 = 3;
const GREY: u16 = 1;

fn load(b: &[u8]) -> doc::Loaded {
    doc::load(b, &LoadOptions::default()).unwrap()
}

fn has(w: &[ImagingError], s: &str) -> bool {
    w.iter().any(|e| e.message.contains(s))
}

fn pixels(l: &Layer) -> (&Raster, i32, i32) {
    match &l.content {
        Content::Pixels { raster, x, y } => (raster, *x, *y),
        _ => panic!("{} is not a pixel layer", l.name),
    }
}

/// A layered RGB 8-bit file: a white background (no transparency channel, as Photoshop's background) and the
/// given layers above it.
fn layered(w: u32, h: u32, mut layers: Vec<PLayer>) -> PFile {
    let mut bg = PLayer::new("Background");
    bg.rect = [0, 0, h as i32, w as i32];
    for id in 0..3 {
        bg.channels.push(PChannel { id, plane: vec![255; (w * h) as usize], comp: 1 });
    }
    layers.insert(0, bg);
    let mut f = PFile::new(w, h, 8, RGB, vec![vec![255; (w * h) as usize]; 3]);
    f.layers = layers;
    f
}

#[test]
fn detect_probe_and_format_lists() {
    let f = build(&PFile::new(3, 2, 8, RGB, vec![vec![1; 6], vec![2; 6], vec![3; 6]]));
    assert_eq!(Format::detect(&f), Some(Format::Psd));
    assert_eq!(Format::detect(b"8BPS\0\x03"), None);
    assert_eq!(Format::from_extension("PSB"), Some(Format::Psd));
    assert_eq!((Format::Psd.extension(), Format::Psd.name()), ("psd", "PSD"));
    assert!(Format::Psd.can_decode() && !Format::Psd.can_encode() && !Format::Psd.can_animate());
    assert_eq!(Format::all().last(), Some(&Format::Psd));
    assert!(imaging::EncodeOptions::for_format(Format::Psd).is_err());
    let p = imaging::probe(&f[..26]).unwrap();
    assert_eq!((p.format, p.width, p.height, p.bytes_per_pixel), (Format::Psd, 3, 2, 3));
}

#[test]
fn flat_rgb_every_compression() {
    let (w, h) = (37u32, 5u32);
    let px = picture(w, h, 1);
    let rgb: Vec<u8> = px.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    for comp in 0..4u16 {
        let mut f = PFile::new(w, h, 8, RGB, planes8(&rgb, 3));
        f.image_comp = comp;
        let b = build(&f);
        let d = imaging::decode(&b, &OpenOptions::default()).unwrap();
        assert_eq!(d.format, Format::Psd);
        assert_eq!(d.raster.format(), PixelFormat::RGB8, "compression {comp}");
        assert_eq!(d.raster.to_bytes(), rgb, "compression {comp}");
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        // a file without layers is one layer
        let l = load(&b);
        assert_eq!(l.format, DocFormat::Psd);
        assert_eq!(l.document.layers().len(), 1);
        assert_eq!(l.document.layers()[0].name, "Background");
        let want =
            Raster::from_bytes(w, h, PixelFormat::RGB8, &rgb).unwrap().convert(PixelFormat::RGBA8, &Default::default());
        assert_eq!(pixels(&l.document.layers()[0]).0, &want.unwrap());
    }
}

#[test]
fn flat_transparency_is_unmatted() {
    // the flattened colour is stored over white: s = c·a + (1 − a)
    let (w, h) = (16u32, 4u32);
    let px = picture(w, h, 2);
    let mut stored = px.clone();
    for p in stored.chunks_mut(4) {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    let mut f = PFile::new(w, h, 8, RGB, planes8(&stored, 4));
    f.image_comp = 1;
    // no layers: the extra channel is the transparency
    let d = imaging::decode(&build(&f), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
    for (a, b) in d.raster.to_bytes().chunks(4).zip(px.chunks(4)) {
        assert_eq!(a[3], b[3]);
        if b[3] == 0 {
            continue;
        }
        let tol = (255 / b[3] as i32) / 2 + 1;
        for c in 0..3 {
            assert!((a[c] as i32 - b[c] as i32).abs() <= tol, "{a:?} {b:?}");
        }
    }
    // with layers and a positive count, an extra channel is a saved selection
    let mut f2 = layered(w, h, Vec::new());
    f2.image = planes8(&stored, 4);
    f2.channels = 4;
    let d = imaging::decode(&build(&f2), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::RGB8);
    assert!(has(&d.warnings, "alpha or spot channels"));
    f2.merged_alpha = true;
    let d = imaging::decode(&build(&f2), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::RGBA8);
}

#[test]
fn flat_grey_cmyk_indexed_bitmap_16() {
    let (w, h) = (9u32, 3u32);
    let n = (w * h) as usize;
    let g: Vec<u8> = (0..n).map(|i| (i * 9) as u8).collect();
    let d = imaging::decode(&build(&PFile::new(w, h, 8, GREY, vec![g.clone()])), &OpenOptions::default()).unwrap();
    assert_eq!((d.raster.format(), d.raster.to_bytes()), (PixelFormat::GREY8, g.clone()));

    // 16-bit grey, ZIP with prediction
    let g16: Vec<u16> = (0..n).map(|i| (i as u16).wrapping_mul(2311)).collect();
    let plane: Vec<u8> = g16.iter().flat_map(|v| v.to_be_bytes()).collect();
    let mut f = PFile::new(w, h, 16, GREY, vec![plane]);
    f.image_comp = 3;
    let d = imaging::decode(&build(&f), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format(), PixelFormat::GREY16);
    let want: Vec<u8> = g16.iter().flat_map(|v| v.to_ne_bytes()).collect();
    assert_eq!(d.raster.to_bytes(), want);

    // CMYK is stored with 255 = no ink
    let ink: Vec<Vec<u8>> = (0..4).map(|c| (0..n).map(|i| (i * 7 + c * 50) as u8).collect()).collect();
    let stored: Vec<Vec<u8>> = ink.iter().map(|p| p.iter().map(|v| 255 - v).collect()).collect();
    let d = imaging::decode(&build(&PFile::new(w, h, 8, 4, stored)), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format().mode, Mode::Cmyk);
    let want: Vec<u8> = (0..n).flat_map(|i| [ink[0][i], ink[1][i], ink[2][i], ink[3][i]]).collect();
    assert_eq!(d.raster.to_bytes(), want);

    // indexed with a transparent index
    let idx: Vec<u8> = (0..n).map(|i| (i % 5) as u8).collect();
    let mut f = PFile::new(w, h, 8, 2, vec![idx.clone()]);
    f.colour_data = (0..768).map(|i| (i % 256) as u8 ^ (i / 256 * 40) as u8).collect();
    f.resources.push((1047, 3u16.to_be_bytes().to_vec()));
    let d = imaging::decode(&build(&f), &OpenOptions::default()).unwrap();
    assert_eq!(d.raster.format().mode, Mode::Indexed);
    assert_eq!(d.raster.to_bytes(), idx);
    assert_eq!(d.raster.palette()[3][3], 0);
    assert_eq!(d.raster.palette()[2], [2, 2 ^ 40, 2 ^ 80, 255]);

    // bitmap: a set bit is black
    let mut f = PFile::new(10, 2, 1, 0, vec![vec![0b1010_0000, 0b1100_0000, 0xFF, 0x00]]);
    f.image_comp = 1;
    let d = imaging::decode(&build(&f), &OpenOptions::default()).unwrap();
    let want = [0, 255, 0, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255];
    assert_eq!(d.raster.to_bytes(), want);

    // Lab and 32 bits are refused
    for (depth, mode) in [(8, 9), (32, RGB)] {
        let f = PFile::new(2, 2, depth, mode, vec![vec![0; 4 * (depth as usize / 8)]; 3]);
        let e = imaging::decode(&build(&f), &OpenOptions::default()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Format);
        assert!(e.message.contains("not supported"), "{e}");
        assert!(doc::load(&build(&f), &LoadOptions::default()).is_err());
    }
}

#[test]
fn metadata_resources() {
    let mut f = PFile::new(2, 2, 8, GREY, vec![vec![7; 4]]);
    let icc = vec![1u8, 2, 3, 4, 5];
    f.resources.push((1039, icc.clone()));
    let mut res = Vec::new();
    for v in [300u32 << 16, 0x0001_0001, 72 << 16 | 0x8000, 0x0001_0001] {
        res.extend(v.to_be_bytes());
    }
    f.resources.push((1005, res));
    let exif = b"MM\0*\0\0\0\x08\0\0".to_vec();
    f.resources.push((1058, exif.clone()));
    f.resources.push((1060, b"<x:xmpmeta/>\0".to_vec()));
    f.resources.push((1028, vec![0x1c, 2, 0]));
    let b = build(&f);
    let d = imaging::decode(&b, &OpenOptions::default()).unwrap();
    assert_eq!(d.meta.icc.as_ref().unwrap().data, icc);
    assert_eq!(d.meta.density, Some(Density { x: 300, y: 73, unit: DensityUnit::Inch }));
    assert_eq!(d.meta.exif.as_deref(), Some(&exif[..]));
    assert_eq!(d.meta.text_value("XML:com.adobe.xmp"), Some("<x:xmpmeta/>"));
    assert!(has(&d.warnings, "IPTC"));
    let l = load(&b);
    assert_eq!(l.document.meta(), &d.meta);
    let none = imaging::decode(&b, &OpenOptions { keep_metadata: false, ..Default::default() }).unwrap();
    assert!(none.meta.is_empty());
}

#[test]
fn layers_offsets_opacity_blend_names() {
    let (w, h) = (20u32, 12u32);
    let a = picture(5, 4, 3);
    let b = picture(7, 3, 4);
    let layers = vec![
        PLayer::rgba8("one", 3, 2, 5, 4, &a, 1),
        {
            let mut l = PLayer::rgba8("Tw?", -2, 10, 7, 3, &b, 0).unicode("Two ✓ 二");
            l.opacity = 128;
            l.blend = *b"mul ";
            l.flags |= 2;
            l.clipping = 1;
            l
        },
        {
            let mut l = PLayer::rgba8("cafe", 0, 0, 1, 1, &[1, 2, 3, 4], 2);
            l.name = b"caf\x8e".to_vec();
            l.blend = *b"lLit";
            l
        },
        PLayer::rgba8("locked", 0, 0, 2, 1, &[9; 8], 3).block(b"lspf", 0x8000_0000u32.to_be_bytes().to_vec()),
        PLayer::rgba8("filled", 0, 0, 1, 1, &[5; 4], 0).block(b"iOpa", vec![51, 0, 0, 0]),
        PLayer::rgba8("text", 0, 0, 1, 1, &[5; 4], 0).block(b"TySh", vec![0; 8]),
        PLayer::rgba8("fx", 0, 0, 1, 1, &[5; 4], 0).block(b"lfx2", vec![0; 8]),
    ];
    let l = load(&build(&layered(w, h, layers)));
    let d = &l.document;
    assert_eq!((d.width(), d.height(), d.depth()), (w, h, Depth::U8));
    let ls = d.layers();
    assert_eq!(ls.len(), 8);
    assert!(ls[0].name == "Background" && ls[0].visible);
    let (r, x, y) = pixels(&ls[1]);
    assert_eq!((x, y, r.width(), r.height(), r.to_bytes()), (3, 2, 5, 4, a.clone()));
    let two = &ls[2];
    assert_eq!(two.name, "Two ✓ 二");
    assert_eq!((two.opacity, two.blend, two.visible, two.clip), (128.0 / 255.0, BlendMode::Multiply, false, true));
    assert_eq!(pixels(two).1, -2);
    assert_eq!(ls[3].name, "café");
    assert_eq!(ls[3].blend, BlendMode::Normal);
    assert!(has(&l.warnings, "linear light blend mode"));
    assert!(ls[4].locked && !ls[1].locked);
    assert_eq!(ls[5].opacity, 51.0 / 255.0);
    assert!(has(&l.warnings, "fill opacity 51"));
    assert!(has(&l.warnings, "a text layer: read as its pixels"));
    assert!(has(&l.warnings, "layer effects are not drawn"));
    // 4 channels' data each compression: equal to the pixels
    assert_eq!(pixels(&ls[4]).0.to_bytes(), vec![9; 8]);
}

#[test]
fn groups_isolated_pass_through_nested() {
    let px = picture(2, 2, 5);
    let layers = vec![
        PLayer::new("</Layer group>").divider(3, None),
        PLayer::rgba8("inner a", 0, 0, 2, 2, &px, 1),
        PLayer::new("</Layer group>").divider(3, None),
        PLayer::rgba8("deep", 1, 1, 2, 2, &px, 1),
        {
            let mut g = PLayer::new("pass").divider(1, Some(b"pass"));
            g.blend = *b"pass";
            g.opacity = 200;
            g
        },
        {
            let mut g = PLayer::new("outer").divider(2, Some(b"scrn"));
            g.blend = *b"scrn";
            g.flags |= 2;
            g
        },
        PLayer::rgba8("top", 0, 0, 2, 2, &px, 1),
    ];
    let l = load(&build(&layered(4, 4, layers)));
    assert!(l.warnings.is_empty(), "{:?}", l.warnings);
    let ls = l.document.layers();
    assert_eq!(ls.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Background", "outer", "top"]);
    let outer = &ls[1];
    assert!(matches!(outer.content, Content::Group { pass_through: false, .. }));
    assert_eq!((outer.blend, outer.visible), (BlendMode::Screen, false));
    let kids = outer.children();
    assert_eq!(kids.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["inner a", "pass"]);
    assert!(matches!(kids[1].content, Content::Group { pass_through: true, .. }));
    assert_eq!(kids[1].opacity, 200.0 / 255.0);
    assert_eq!(kids[1].children()[0].name, "deep");

    // unbalanced: a group's record with no start, a start never closed
    let bad = vec![
        PLayer::new("stray").divider(1, Some(b"norm")),
        PLayer::new("</Layer group>").divider(3, None),
        PLayer::rgba8("lost", 0, 0, 1, 1, &[1; 4], 0),
    ];
    let l = load(&build(&layered(2, 2, bad)));
    assert!(has(&l.warnings, "without the start of the group"));
    assert!(has(&l.warnings, "a group is not closed"));
    let names: Vec<&str> = l.document.layers().iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Background", "stray", "lost"]);
}

#[test]
fn masks_user_real_flags_density() {
    let px = picture(4, 4, 6);
    let mplane: Vec<u8> = (0..6).map(|i| (i * 40) as u8).collect();
    let mut a = PLayer::rgba8("masked", 0, 0, 4, 4, &px, 1);
    a.mask = Some(PMask { rect: [1, 1, 3, 4], default: 255, flags: 2 | 4, real: None, params: Vec::new() });
    a.channels.push(PChannel { id: -2, plane: mplane.clone(), comp: 1 });
    let mut b = PLayer::rgba8("real", 0, 0, 4, 4, &px, 0).block(b"vmsk", vec![0; 8]);
    b.mask = Some(PMask {
        rect: [0, 0, 1, 1],
        default: 0,
        flags: 0,
        real: Some((0, 255, [2, 2, 4, 3])),
        params: Vec::new(),
    });
    b.channels.push(PChannel { id: -2, plane: vec![77], comp: 0 });
    b.channels.push(PChannel { id: -3, plane: vec![10, 20], comp: 0 });
    let mut c = PLayer::rgba8("dense", 0, 0, 4, 4, &px, 0);
    c.mask = Some(PMask {
        rect: [0, 0, 1, 2],
        default: 255,
        flags: 16,
        real: None,
        params: vec![1 | 2, 128, 0x40, 0, 0, 0, 0, 0, 0, 0],
    });
    c.channels.push(PChannel { id: -2, plane: vec![0, 255], comp: 0 });
    let mut v = PLayer::rgba8("vector only", 0, 0, 1, 1, &[1; 4], 0).block(b"vsms", vec![0; 8]);
    v.blocks.push((*b"vogk", vec![0; 4]));
    let l = load(&build(&layered(4, 4, vec![a, b, c, v])));
    let ls = l.document.layers();
    let m = ls[1].mask.as_ref().unwrap();
    assert_eq!((m.x, m.y, m.raster.width(), m.raster.height()), (1, 1, 3, 2));
    assert!(!m.enabled && !m.reveal_outside); // inverted: the outside colour 255 becomes 0
    assert_eq!(m.raster.to_bytes(), mplane.iter().map(|v| 255 - v).collect::<Vec<_>>());
    let m = ls[2].mask.as_ref().unwrap();
    assert_eq!((m.x, m.y, m.raster.to_bytes(), m.reveal_outside), (2, 2, vec![10, 20], true));
    assert!(has(&l.warnings, "vector mask is read as pixels"));
    let m = ls[3].mask.as_ref().unwrap();
    // density 128: 0 → 255 − 128·255/255 = 127
    assert_eq!(m.raster.to_bytes(), vec![127, 255]);
    assert!(has(&l.warnings, "feather is not kept"));
    assert!(has(&l.warnings, "\"vector only\": its vector mask is not kept"));
}

fn levl(recs: &[[u16; 5]]) -> Vec<u8> {
    let mut d = 2u16.to_be_bytes().to_vec();
    for i in 0..29 {
        let r = recs.get(i).copied().unwrap_or([0, 255, 0, 255, 100]);
        for v in r {
            d.extend(v.to_be_bytes());
        }
    }
    d
}

fn curv(curves: &[(u16, &[(u16, u16)])]) -> Vec<u8> {
    let mut map = 0u32;
    for (id, _) in curves {
        map |= 1 << id;
    }
    let mut d = vec![0];
    d.extend(1u16.to_be_bytes());
    d.extend(map.to_be_bytes());
    for (_, pts) in curves {
        d.extend((pts.len() as u16).to_be_bytes());
        for (o, i) in *pts {
            d.extend(o.to_be_bytes());
            d.extend(i.to_be_bytes());
        }
    }
    d
}

#[test]
fn adjustment_layers() {
    let adj = |name: &str, key: &[u8; 4], d: Vec<u8>| {
        let mut l = PLayer::new(name).block(key, d);
        l.opacity = 204;
        l
    };
    let mut mixr = vec![0, 1, 0, 0];
    for rec in [[100i16, 0, 0, 0, 0], [0, 50, 50, 0, 10], [-20, 0, 120, 0, -5], [0, 0, 0, 0, 0]] {
        for v in rec {
            mixr.extend(v.to_be_bytes());
        }
    }
    let layers = vec![
        adj("inv", b"nvrt", Vec::new()),
        adj("post", b"post", vec![0, 4, 0, 0]),
        adj("post2", b"post", vec![0, 2, 0, 0]),
        adj("thr", b"thrs", vec![0, 128, 0, 0]),
        adj("lev", b"levl", levl(&[[10, 240, 5, 250, 120], [0, 255, 0, 255, 100], [20, 255, 0, 255, 100]])),
        adj("cur", b"curv", curv(&[(0, &[(0, 0), (200, 128), (255, 255)]), (2, &[(10, 0), (255, 255)])])),
        adj("mix", b"mixr", mixr),
        adj("hue", b"hue2", vec![0; 40]),
        adj("badpost", b"post", vec![0, 1, 0, 0]),
    ];
    let l = load(&build(&layered(2, 2, layers)));
    let ls = l.document.layers();
    let step = |i: usize| match &ls[i].content {
        Content::Adjustment(s) => s.clone(),
        _ => panic!("{} is not an adjustment", ls[i].name),
    };
    assert_eq!(ls.len(), 8, "{:?}", ls.iter().map(|l| &l.name).collect::<Vec<_>>());
    assert!(matches!(step(1), Step::Invert(_)));
    assert_eq!(ls[1].opacity, 204.0 / 255.0);
    assert!(matches!(step(2), Step::Posterize(p) if p.levels == 4));
    assert!(has(&l.warnings, "\"post\": posterize to 4 levels"));
    assert!(!has(&l.warnings, "\"post2\""));
    assert!(matches!(step(4), Step::Threshold(t) if t.level == 128.0 / 255.0 && !t.per_channel));
    assert!(has(&l.warnings, "\"thr\": threshold"));
    let Step::Levels(lv) = step(5) else { panic!() };
    assert_eq!(
        lv.master,
        Level {
            in_black: 10.0 / 255.0,
            in_white: 240.0 / 255.0,
            out_black: 5.0 / 255.0,
            out_white: 250.0 / 255.0,
            gamma: 1.2
        }
    );
    assert!(lv.red.is_identity() && lv.blue.is_identity());
    assert_eq!(lv.green.in_black, 20.0 / 255.0);
    let Step::Curves(cv) = step(6) else { panic!() };
    assert_eq!(cv.master, Curve::new(vec![[0.0, 0.0], [128.0 / 255.0, 200.0 / 255.0], [1.0, 1.0]]));
    assert_eq!(cv.green, Curve::new(vec![[0.0, 10.0 / 255.0], [1.0, 1.0]]));
    assert!(cv.red.is_identity());
    assert!(has(&l.warnings, "\"cur\": curves of more than two points"));
    let Step::ChannelMixer(m) = step(7) else { panic!() };
    assert_eq!(m.matrix[1], [0.0, 0.5, 0.5, 0.0, 0.1]);
    assert_eq!(m.matrix[2], [-0.2, 0.0, 1.2, 0.0, -0.05]);
    assert_eq!(m.matrix[3], [0.0, 0.0, 0.0, 1.0, 0.0]);
    assert!(has(&l.warnings, "\"hue\": a hue/saturation adjustment layer is not kept"));
    assert!(has(&l.warnings, "\"badpost\""));
    // the document draws them
    l.document.flatten(&Default::default()).unwrap();
}

#[test]
fn sixteen_bit_lr16_and_psb() {
    let (w, h) = (5u32, 3u32);
    let n = (w * h) as usize;
    let px: Vec<u16> = (0..n * 4).map(|i| (i as u16).wrapping_mul(4099)).collect();
    for (version, comp, lr16) in [(1u16, 3u16, true), (1, 1, false), (2, 1, false), (2, 2, true), (2, 0, false)] {
        let mut f = PFile::new(w, h, 16, RGB, vec![vec![0; n * 2]; 3]);
        f.version = version;
        f.lr16 = lr16;
        f.layers = vec![PLayer::rgba16("deep", 1, -1, w, h, &px, comp)];
        let l = load(&build(&f));
        assert!(l.warnings.is_empty(), "{version} {comp}: {:?}", l.warnings);
        assert_eq!(l.document.depth(), Depth::U16);
        let (r, x, y) = pixels(&l.document.layers()[0]);
        assert_eq!((x, y), (1, -1));
        let want: Vec<u8> = px.iter().flat_map(|v| v.to_ne_bytes()).collect();
        assert_eq!(r.to_bytes(), want, "{version} {comp}");
    }
}

#[test]
fn grey_layers_and_other_modes_fall_back() {
    let mut l = PLayer::new("g");
    l.rect = [0, 0, 1, 2];
    l.channels =
        vec![PChannel { id: 0, plane: vec![10, 200], comp: 1 }, PChannel { id: -1, plane: vec![255, 9], comp: 0 }];
    let mut f = PFile::new(2, 1, 8, GREY, vec![vec![0, 0]]);
    f.layers = vec![l.clone()];
    let d = load(&build(&f));
    assert_eq!(pixels(&d.document.layers()[0]).0.to_bytes(), vec![10, 10, 10, 255, 200, 200, 200, 9]);

    // CMYK layers are not read: the flattened image is, as one layer
    let mut f = PFile::new(2, 1, 8, 4, vec![vec![255, 0]; 4]);
    f.layers = vec![l];
    let d = load(&build(&f));
    assert!(has(&d.warnings, "layers of a 8-bit CMYK file are not read"));
    assert_eq!(d.document.layers().len(), 1);
    assert_eq!(pixels(&d.document.layers()[0]).0.to_bytes(), vec![255, 255, 255, 255, 0, 0, 0, 255]);
}

#[test]
fn no_merged_image_draws_the_layers() {
    let px = picture(3, 3, 7);
    let mut f = layered(3, 3, vec![PLayer::rgba8("a", 0, 0, 3, 3, &px, 1)]);
    f.image = vec![vec![255; 9]; 3];
    let mut vi = 1u32.to_be_bytes().to_vec();
    vi.push(0);
    f.resources.push((1057, vi));
    let b = build(&f);
    let d = imaging::decode(&b, &OpenOptions::default()).unwrap();
    assert!(has(&d.warnings, "saved without its flattened image"));
    let doc = load(&b).document;
    assert_eq!(d.raster, doc.flatten(&Default::default()).unwrap());
}

#[test]
fn limits() {
    let px = picture(4, 4, 8);
    let f = layered(4, 4, vec![PLayer::rgba8("a", 0, 0, 4, 4, &px, 1), PLayer::rgba8("b", 0, 0, 4, 4, &px, 1)]);
    let b = build(&f);
    let e = doc::load(&b, &LoadOptions { max_layers: 2, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let e = doc::load(&b, &LoadOptions { max_document_bytes: 100, ..Default::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    let small = OpenOptions { limits: Limits { max_width: 3, ..Default::default() }, ..Default::default() };
    assert_eq!(imaging::decode(&b, &small).unwrap_err().kind, ErrorKind::Limit);
    assert_eq!(doc::load(&b, &LoadOptions { open: small, ..Default::default() }).unwrap_err().kind, ErrorKind::Limit);
    // a layer far larger than the canvas
    let mut big = PLayer::new("big");
    big.rect = [0, 0, 1 << 20, 1 << 20];
    let e = doc::load(&build(&layered(2, 2, vec![big])), &LoadOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Limit);
    // metadata
    let mut f = PFile::new(1, 1, 8, GREY, vec![vec![0]]);
    f.resources.push((1039, vec![0; 2000]));
    let o = OpenOptions { limits: Limits { max_metadata: 1000, ..Default::default() }, ..Default::default() };
    assert_eq!(imaging::decode(&build(&f), &o).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn damaged_files_partial_and_strict() {
    let px = picture(6, 5, 9);
    let f = layered(6, 5, vec![PLayer::rgba8("a", 0, 0, 6, 5, &px, 1)]);
    let b = build(&f);
    let full = load(&b);
    // cut inside the last layer's channel data
    let mut cut = f.clone();
    // before the flattened image's data (raw: compression and 3 planes of 30 bytes) and the global mask info
    let at = b.len() - (2 + 90) - 4 - 10;
    cut.cut = Some(at);
    let cb = build(&cut);
    let r = doc::load(&cb, &LoadOptions::default());
    assert!(r.is_err(), "{:?}", r.map(|l| l.warnings));
    let part = OpenOptions { allow_partial: true, ..Default::default() };
    let l = doc::load(&cb, &LoadOptions { open: part, ..Default::default() }).unwrap();
    assert!(!l.warnings.is_empty());
    assert_eq!(l.document.layers().len(), full.document.layers().len());
    // data after a channel's run-length rows: a warning, an error under strict
    let mut long = f.clone();
    long.layers[1].channels[0].comp = 0;
    long.layers[1].channels[0].plane.push(1);
    let lb = build(&long);
    let l = load(&lb);
    assert!(has(&l.warnings, "longer than its pixels"));
    let strict = OpenOptions { strict: true, ..Default::default() };
    assert!(doc::load(&lb, &LoadOptions { open: strict, ..Default::default() }).is_err());
}

#[test]
fn every_cut_and_byte_flip_fails_cleanly() {
    let px = picture(5, 3, 10);
    let mut a = PLayer::rgba8("a", 1, 1, 5, 3, &px, 1).unicode("ä");
    a.mask = Some(PMask { rect: [0, 0, 1, 2], default: 0, flags: 0, real: None, params: Vec::new() });
    a.channels.push(PChannel { id: -2, plane: vec![3, 4], comp: 1 });
    let mut f = layered(
        6,
        4,
        vec![
            PLayer::new("</Layer group>").divider(3, None),
            a,
            PLayer::new("lev").block(b"levl", levl(&[])),
            PLayer::new("g").divider(1, Some(b"pass")),
        ],
    );
    f.resources.push((1005, vec![0; 16]));
    let b = build(&f);
    load(&b);
    let part = LoadOptions { open: OpenOptions { allow_partial: true, ..Default::default() }, ..Default::default() };
    for n in 0..b.len() {
        let _ = doc::load(&b[..n], &LoadOptions::default());
        let _ = doc::load(&b[..n], &part);
        let _ = imaging::decode(&b[..n], &OpenOptions::default());
        let _ = imaging::probe(&b[..n]);
    }
    for i in 0..b.len() {
        for x in [0x01u8, 0x80, 0xFF] {
            let mut c = b.clone();
            c[i] ^= x;
            let _ = doc::load(&c, &part);
            let _ = imaging::decode(&c, &OpenOptions::default());
        }
    }
}

#[test]
fn hostile_headers() {
    let base = build(&PFile::new(2, 2, 8, RGB, vec![vec![0; 4]; 3]));
    let set = |at: usize, v: &[u8]| {
        let mut b = base.clone();
        b[at..at + v.len()].copy_from_slice(v);
        b
    };
    for (b, want) in [
        (set(4, &[0, 3]), "known format"),
        (set(12, &[0, 0]), "channels"),
        (set(12, &[0, 57]), "channels"),
        (set(14, &[0, 0, 0, 0]), "no pixels"),
        (set(22, &[0, 12]), "bits per sample"),
        (set(24, &[0, 5]), "colour mode"),
        (set(22, &[0, 1]), "bitmap"),
    ] {
        let e = imaging::decode(&b, &OpenOptions::default()).unwrap_err();
        assert!(e.message.contains(want), "{want}: {e}");
    }
    // a huge layer count claimed in a short section
    let mut f = layered(2, 2, Vec::new());
    f.layers.push(PLayer::new("x"));
    let mut b = build(&f);
    // find the count: after the image resources' length and the two section lengths
    let lm = 26 + 4 + 4 + 4;
    b[lm + 4..lm + 6].copy_from_slice(&0x7FFFu16.to_be_bytes());
    assert!(doc::load(&b, &LoadOptions::default()).is_err());
}

#[test]
fn layer_info_padding_is_not_a_warning() {
    // a record whose name pads the layer info to an odd length: the builder adds 1 byte, writers add up to 3
    let f = layered(2, 2, vec![PLayer::rgba8("ab", 0, 0, 1, 1, &[1; 4], 0)]);
    let b = build(&f);
    assert!(load(&b).warnings.is_empty());
    // three more zero bytes inside the layer info's length: still none; a non-zero one warns
    let lm = 26 + 4 + 4;
    let info_len = u32::from_be_bytes([b[lm + 4], b[lm + 5], b[lm + 6], b[lm + 7]]) as usize;
    let end = lm + 8 + info_len;
    for (pad, warns) in [(vec![0u8; 3], false), (vec![0, 7], true)] {
        let mut c = b[..end].to_vec();
        c.extend(&pad);
        c.extend(&b[end..]);
        let grow = |c: &mut Vec<u8>, at: usize| {
            let v = u32::from_be_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]) + pad.len() as u32;
            c[at..at + 4].copy_from_slice(&v.to_be_bytes());
        };
        grow(&mut c, lm);
        grow(&mut c, lm + 4);
        assert_eq!(has(&load(&c).warnings, "bytes after the layers"), warns);
    }
}

#[test]
fn open_from_disk_and_c_kind() {
    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    static N: AtomicUsize = AtomicUsize::new(0);
    let t =
        Tmp(std::env::temp_dir().join(format!("bk_psd_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&t.0).unwrap();
    let p = t.0.join("a.psd");
    std::fs::write(&p, build(&layered(3, 2, vec![PLayer::rgba8("x", 0, 0, 1, 1, &[1, 2, 3, 4], 1)]))).unwrap();
    let l = doc::open(&p, &LoadOptions::default()).unwrap();
    assert_eq!(l.format, DocFormat::Psd);
    assert_eq!(DocFormat::Psd.name(), "PSD");
    let o = imaging::open(&p, &OpenOptions::default()).unwrap();
    assert_eq!((o.format, o.raster.width()), (Format::Psd, 3));
    let _: Option<Document> = None;
    let _ = ColorSpace::Srgb;
}
