//! Pictures for pages: every file read back, the elements and CSS that show them, and what is refused.
#![cfg(feature = "html")]

use brightkiln::data::Document;
use brightkiln::imaging::{self, ConvertOptions, Format, OpenOptions, PixelFormat, Raster};
use brightkiln::web::pictures::{IconSet, Picture, SpriteSheet, WebFile};
use brightkiln::web::site::{Site, SitePage};

/// Soft colours with some noise, as a photo has; `clear` lets the left edge be seen through.
fn photo(w: u32, h: u32, clear: bool) -> Raster {
    let mut bytes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let n = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).wrapping_mul(2_246_822_519) >> 28;
            let alpha = if clear && x < w / 4 { 0 } else { 255 };
            bytes.extend([(x * 200 / w + n) as u8, (y * 200 / h + n) as u8, 90 + n as u8, alpha]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &bytes).unwrap()
}

fn open(f: &WebFile) -> (Raster, Format) {
    let file = imaging::decode(&f.bytes, &OpenOptions { expand_palette: true, ..Default::default() }).unwrap();
    assert!(file.warnings.is_empty());
    (file.raster.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap(), file.format)
}

fn difference(a: &Raster, b: &Raster) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let (a, b) = (a.to_bytes(), b.to_bytes());
    a.iter().zip(&b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
}

#[test]
fn a_picture_at_several_sizes() {
    let source = photo(300, 200, false);
    let made = Picture::new("i/a b", "Pots \"&\" plates").widths(&[150, 75, 600]).sizes("50vw").make(&source).unwrap();
    let names: Vec<_> = made.files.iter().map(|f| f.address.as_str()).collect();
    assert_eq!(
        names,
        ["i/a b-75.webp", "i/a b-150.webp", "i/a b-300.webp", "i/a b-75.jpg", "i/a b-150.jpg", "i/a b-300.jpg"]
    );
    for f in &made.files {
        let (r, format) = open(f);
        let width: u32 = f.address.trim_start_matches("i/a b-").split('.').next().unwrap().parse().unwrap();
        assert_eq!((r.width(), r.height()), (width, width * 2 / 3));
        assert_eq!(format, if f.address.ends_with("jpg") { Format::Jpeg } else { Format::WebP });
        if width == 300 {
            assert!(difference(&r, &source) < 6.0, "{}: {}", f.address, difference(&r, &source));
        }
    }
    let html = made.element("/x/").to_html().unwrap();
    assert_eq!(
        html,
        "<picture><source type=\"image/webp\" srcset=\"/x/i/a%20b-75.webp 75w, /x/i/a%20b-150.webp 150w, /x/i/a%20b-300.webp 300w\" \
         sizes=\"50vw\"><img src=\"/x/i/a%20b-300.jpg\" srcset=\"/x/i/a%20b-75.jpg 75w, /x/i/a%20b-150.jpg 150w, /x/i/a%20b-300.jpg 300w\" \
         sizes=\"50vw\" alt=\"Pots &quot;&amp;&quot; plates\" width=\"300\" height=\"200\" loading=\"lazy\" decoding=\"async\"></picture>"
    );
    // one size needs no list; what is at the top is not lazy
    let one = Picture::new("a", "").widths(&[300]).lazy(false).make(&source).unwrap().element("").to_html().unwrap();
    assert!(one.contains("<img src=\"a-300.jpg\" alt=\"\" width") && !one.contains("lazy"));

    // in a site, from any page
    let mut site = Site::new("https://a.example/", "A").unwrap();
    site.add(SitePage::new("b/c/", "C").child(made.element("site:"))).unwrap();
    made.files.iter().for_each(|f| site.add_file(&f.address, &f.bytes).unwrap());
    assert!(site.check().unwrap().problems.is_empty());
    assert!(site
        .page_html("b/c/")
        .unwrap()
        .contains("srcset=\"../../i/a%20b-75.webp 75w, ../../i/a%20b-150.webp 150w"));
}

#[test]
fn clear_and_exact_pictures() {
    let source = photo(64, 40, true);
    let made = Picture::new("a", "").widths(&[64]).make(&source).unwrap();
    assert_eq!(made.files.last().unwrap().address, "a-64.png");
    assert_eq!(open(made.files.last().unwrap()).0.get_pixel(0, 0).unwrap()[3], 0.0);
    let exact = Picture::new("a", "").widths(&[64, 100]).lossless(true).make(&photo(64, 40, false)).unwrap();
    assert!(exact.files.iter().all(|f| difference(&open(f).0, &photo(64, 40, false)) == 0.0));
    // 1 pixel high stays that
    let line = Picture::new("a", "").widths(&[10]).make(&photo(1000, 2, false)).unwrap();
    assert_eq!(open(&line.files[0]).0.height(), 1);
    // no kind of raster is refused
    for format in [
        PixelFormat::GREY8,
        PixelFormat::GREY16,
        PixelFormat::new(brightkiln::imaging::Mode::Cmyk, brightkiln::imaging::Depth::U8),
    ] {
        let r = photo(20, 20, false).convert(format, &ConvertOptions::default()).unwrap();
        assert!(Picture::new("a", "").make(&r).is_ok());
    }
    let r = photo(20, 20, false);
    assert!(Picture::new("", "").make(&r).is_err());
    assert!(
        Picture::new("a", "").widths(&[]).make(&r).is_err() && Picture::new("a", "").widths(&[0]).make(&r).is_err()
    );
    assert!(Picture::new("a", "").quality(0).make(&r).is_err() && Picture::new("a", "").quality(101).make(&r).is_err());
    assert!(Picture::new("a", "").make(&Raster::new(0, 5, PixelFormat::RGB8).unwrap()).is_err());
}

#[test]
fn opened_as_pages_show_it() {
    use brightkiln::imaging::color::Profile;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let mut meta = imaging::ImageMeta { icc: Some(Profile::display_p3().to_meta()), ..Default::default() };
    meta.orientation = imaging::Orientation::Rotate90;
    let mut red = Raster::new(4, 2, PixelFormat::RGB8).unwrap();
    red.fill([0.5, 0.2, 0.2, 1.0]);
    let path = dir.join("p3.png");
    imaging::save(&path, &red, &meta, &imaging::EncodeOptions::for_path(&path).unwrap()).unwrap();
    let got = brightkiln::web::pictures::open(&path).unwrap();
    assert_eq!((got.width(), got.height()), (2, 4));
    // the same colour is a stronger red in sRGB's numbers
    assert!(got.get_pixel(0, 0).unwrap()[0] > 0.52);
    assert!(brightkiln::web::pictures::open(dir.join("none.png")).is_err());
}

#[test]
fn sprite_sheets() {
    let sizes = [(16, 16), (30, 10), (7, 41), (16, 16), (1, 1), (64, 8)];
    for (scale, png) in [(1, false), (2, true)] {
        let mut sheet = SpriteSheet::new("s/icons");
        sheet.scale(scale);
        sheet.png(png);
        let pictures: Vec<_> = sizes.iter().map(|(w, h)| photo(*w, *h, w % 2 == 0)).collect();
        pictures.iter().enumerate().for_each(|(i, r)| sheet.add(&format!("p{i}"), r).unwrap());
        let made = sheet.make().unwrap();
        let (all, format) = open(&made.files[0]);
        assert_eq!((all.width(), all.height(), format == Format::Png), (made.width, made.height, png));
        let css = brightkiln::web::css::StyleSheet::parse(std::str::from_utf8(&made.files[1].bytes).unwrap()).unwrap();
        assert_eq!(css.rules.len(), sizes.len() + 1);
        for (i, (s, r)) in made.sprites.iter().zip(&pictures).enumerate() {
            let rect = brightkiln::Rect { x: s.x as i32, y: s.y as i32, w: s.width as i32, h: s.height as i32 };
            let cut = all.crop(rect).unwrap();
            // (what cannot be seen may have another colour)
            for y in 0..s.height {
                for x in 0..s.width {
                    let (a, b) = (cut.get_pixel(x, y).unwrap(), r.get_pixel(x, y).unwrap());
                    assert!(a == b || (a[3] == 0.0 && b[3] == 0.0), "{i} at {x}, {y}");
                }
            }
            // the CSS says the same place, in the page's pixels
            let rule = &css.rules[i + 1];
            assert_eq!(rule.prelude_text().trim(), format!(".icons-p{i}"));
            let at = rule.get("background-position").unwrap().value_text();
            let at: Vec<f64> =
                at.split(' ').map(|v| -v.trim_end_matches("px").parse::<f64>().unwrap() * f64::from(scale)).collect();
            assert_eq!(at, [f64::from(s.x), f64::from(s.y)]);
            let width = rule.get("width").unwrap().value_text();
            assert_eq!(width, format!("{}px", f64::from(s.width) / f64::from(scale)));
        }
        assert!(made.element("p0", "").unwrap().to_html().unwrap().contains("aria-hidden=\"true\""));
        assert!(made.element("none", "").is_none());
        let mut site = Site::new("https://a.example/", "A").unwrap();
        made.files.iter().for_each(|f| site.add_file(&f.address, &f.bytes).unwrap());
        assert!(site.check().unwrap().problems.is_empty());
    }
    let mut sheet = SpriteSheet::new("a");
    assert!(sheet.make().is_err());
    let one = photo(1, 1, false);
    sheet.add("a", &one).unwrap();
    assert!(
        sheet.add("a", &one).is_err()
            && sheet.add("a b", &one).is_err()
            && sheet.add("1", &one).is_err()
            && sheet.add("", &one).is_err()
    );
    assert!(sheet.add("b", &Raster::new(0, 0, PixelFormat::RGB8).unwrap()).is_err());
    sheet.scale(0);
    assert!(sheet.make().is_err());
    let mut named = SpriteSheet::new("a/1 b");
    named.add("a", &one).unwrap();
    assert!(named.make().is_err());
}

#[test]
fn icons_for_a_site() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"/>";
    let set = IconSet::new("Kiln & co").short_name("Kiln").background([10, 20, 30]).theme([255, 0, 1]).svg(svg);
    let made = set.make(&photo(600, 600, true)).unwrap();
    let file = |name: &str| made.files.iter().find(|f| f.address == name).unwrap();
    for (name, size) in
        [("apple-touch-icon.png", 180), ("icon-192.png", 192), ("icon-512.png", 512), ("icon-maskable-512.png", 512)]
    {
        let (r, format) = open(file(name));
        assert_eq!((r.width(), r.height(), format), (size, size, Format::Png), "{name}");
        // clear at the edge, or on the background
        let corner = r.get_pixel(0, 0).unwrap().map(|v| (v * 255.0).round() as u8);
        match name.starts_with("icon-1") || name == "icon-512.png" {
            true => assert_eq!(corner[3], 0, "{name}"),
            false => assert_eq!(corner, [10, 20, 30, 255], "{name}"),
        }
    }
    // the .ico file, by its own format
    let ico = &file("favicon.ico").bytes;
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!((u16_at(0), u16_at(2), u16_at(4)), (0, 1, 3));
    let mut end = 6 + 3 * 16;
    for (i, size) in [16u32, 32, 48].into_iter().enumerate() {
        let e = 6 + i * 16;
        assert_eq!((ico[e], ico[e + 1], u16_at(e + 4), u16_at(e + 6)), (size as u8, size as u8, 1, 32));
        assert_eq!(u32_at(e + 12), end);
        end += u32_at(e + 8);
        let r = imaging::decode(&ico[u32_at(e + 12)..end], &Default::default()).unwrap().raster;
        assert_eq!((r.width(), r.height()), (size, size));
    }
    assert_eq!(end, ico.len());

    let manifest = Document::parse_json(std::str::from_utf8(&file("site.webmanifest").bytes).unwrap()).unwrap();
    let root = manifest.node(manifest.root()).unwrap();
    let text = |k: &str| root.get(k).unwrap().as_str().unwrap().to_string();
    assert_eq!(
        [text("name"), text("short_name"), text("background_color"), text("theme_color")],
        ["Kiln & co", "Kiln", "#0a141e", "#ff0001"]
    );
    for icon in root.get("icons").unwrap().items() {
        file(icon.get("src").unwrap().as_str().unwrap());
    }

    let mut site = Site::new("https://a.example/k/", "A").unwrap();
    site.add(SitePage::new("b/", "B")).unwrap();
    site.icons(&made).unwrap();
    assert!(site.check().unwrap().problems.is_empty());
    let html = site.page_html("b/").unwrap();
    for part in
        ["href=\"../favicon.ico\"", "href=\"../icon.svg\"", "href=\"../site.webmanifest\"", "content=\"#ff0001\""]
    {
        assert!(html.contains(part), "{part}");
    }

    let good = photo(512, 512, false);
    assert!(
        IconSet::new("a").make(&photo(512, 511, false)).is_err()
            && IconSet::new("a").make(&photo(511, 511, false)).is_err()
    );
    assert!(IconSet::new("a").display("tv").make(&good).is_err());
    assert!(IconSet::new("a").svg("<b/>").make(&good).is_err() && IconSet::new("a").svg("<svg/>").make(&good).is_err());
    assert!(!IconSet::new("a").make(&good).unwrap().files.iter().any(|f| f.address == "icon.svg"));
}
