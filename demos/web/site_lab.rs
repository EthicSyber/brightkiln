//! site_lab: a small website built from its sources, and looked at the way a browser would, with no window.
//!
//! ```text
//! cargo run --release --example site_lab -- OUT_FOLDER
//! ```
//!
//! The site of a café is in `cafe/` beside it: two pages in Markdown, a menu and a guest book as JSON, templates and a style
//! sheet. site_lab paints a picture, an icon and two small signs, cleans what guests wrote, puts each page into its template and writes
//! the whole site to `OUT_FOLDER/site`, ready for any web server, after every link in it was followed.
//!
//! Then it reads the pages back as a browser does and works out what they look like on a screen, a phone in the dark and on paper
//! (`look.txt`): sizes, colours, and which text is too pale to read, with the line of the style sheet that made it so. `text.txt` has the
//! words of each page as they are shown, with their links. `summary.txt` says what was done. `site_lab.py` (Python) and `site_lab.c`
//! (C) do the same work and write the same files, byte for byte (`python/tests/test_site_lab.py` checks it).

use brightkiln::data::{Document, Node, ReadOptions};
use brightkiln::imaging::{PixelFormat, Raster};
use brightkiln::web::css::{Cascade, Media, StyleSheet, Styles};
use brightkiln::web::markdown::Markdown;
use brightkiln::web::pictures::{IconSet, Picture, SpriteSheet};
use brightkiln::web::sanitize::Sanitizer;
use brightkiln::web::site::{Site, SitePage};
use brightkiln::web::template::Templates;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const CAFE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/demos/web/cafe");
const ADDRESS: &str = "https://kiln.example/cafe/";
const PAGES: [&str; 4] = ["", "menu/", "guests/", "visit/"];

/// Any error as its text.
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn source(name: &str) -> Result<String, String> {
    fs::read_to_string(Path::new(CAFE).join(name)).map_err(|e| format!("{name}: {e}"))
}

fn write(out: &Path, name: &str, content: &str) -> Result<(), String> {
    fs::write(out.join(name), content).map_err(|e| format!("{name}: {e}"))
}

/// A blue pot on a table, painted pixel by pixel.
fn pot(w: i32, h: i32) -> Result<Raster, String> {
    let (cx, cy, r) = (w / 2, h * 9 / 16, h * 5 / 16);
    let mut pixels = Vec::new();
    for y in 0..h {
        let shade = y * 40 / h;
        let table = y > h * 13 / 16;
        let neck = match y {
            _ if y >= cy - r * 5 / 4 => r / 2,      // half as wide as the pot
            _ if y >= cy - r * 11 / 8 => r * 2 / 3, // the rim
            _ => 0,
        };
        let band = (y * 16 / h) % 3 == 0;
        for x in 0..w {
            let (dx, dy) = (x - cx, y - cy);
            let color = if dx * dx + dy * dy < r * r || y < cy && dx.abs() < neck {
                let light = (dx + r) * 70 / (2 * r);
                if band {
                    [120 + light, 150 + light, 180 + light]
                } else {
                    [40 + light, 80 + light, 130 + light]
                }
            } else if table {
                [176, 132, 96]
            } else {
                [245 - shade, 232 - shade, 214 - shade]
            };
            pixels.extend(color.map(|c| c as u8));
        }
    }
    Raster::from_bytes(w as u32, h as u32, PixelFormat::RGB8, &pixels).map_err(text)
}

/// A sign of 16 by 16 pixels: a diamond, or a flame.
fn sign([red, green, blue]: [u8; 3], flame: bool) -> Result<Raster, String> {
    let mut pixels = Vec::new();
    for y in 0..16_i32 {
        for x in 0..16_i32 {
            let side = (2 * x - 15).abs();
            let inside = if flame { side <= y } else { side + (2 * y - 15).abs() < 16 };
            pixels.extend(if inside { [red, green, blue, 255] } else { [0; 4] });
        }
    }
    Raster::from_bytes(16, 16, PixelFormat::RGBA8, &pixels).map_err(text)
}

/// Makes the site and writes it.
fn build(out: &Path, lines: &mut Vec<String>) -> Result<PathBuf, String> {
    let mut site = Site::new(ADDRESS, "The Kiln Café").map_err(text)?;
    let mut templates = Templates::new();
    templates.load(CAFE).map_err(text)?; // page.html, menu.html, guests.html
    templates.check().map_err(text)?;
    site.templates(templates.clone(), "page");

    let photo = Picture::new("images/pot", "A blue pot on a table")
        .widths(&[320, 640])
        .sizes("(max-width: 44rem) 100vw, 44rem")
        .make(&pot(640, 400)?)
        .map_err(text)?;
    let mut signs = SpriteSheet::new("images/tags");
    signs.add("new", &sign([47, 125, 80], false)?).map_err(text)?;
    signs.add("hot", &sign([196, 62, 28], true)?).map_err(text)?;
    let signs = signs.make().map_err(text)?;
    let icons =
        IconSet::new("The Kiln Café").short_name("Kiln").theme([163, 68, 31]).make(&pot(512, 512)?).map_err(text)?;
    for file in photo.files.iter().chain(&signs.files) {
        site.add_file(&file.address, &file.bytes).map_err(text)?;
    }
    site.icons(&icons).map_err(text)?;
    site.add_file("cafe.css", source("cafe.css")?).map_err(text)?;
    site.stylesheet("cafe.css");
    site.stylesheet("images/tags.css");

    let markdown = Markdown::new().heading_ids(true);
    let home = SitePage::markdown("", &source("home.md")?, &markdown).map_err(text)?;
    site.add(home.child(photo.element("site:")).menu_title("Home").source("home.md")).map_err(text)?;
    let menu = Document::parse_json(&source("menu.json")?).map_err(text)?;
    let menu = templates.render("menu", &menu).map_err(text)?;
    site.add(SitePage::from_document("menu/", menu).map_err(text)?.source("menu.json")).map_err(text)?;

    // What guests write is Markdown too, but it is theirs: only what is on the sanitizer's list stays.
    let strangers = Markdown::new().sanitize(Sanitizer::new());
    let mut guests = Document::parse_json(&source("comments.json")?).map_err(text)?;
    let entries = guests.node(guests.root()).and_then(|r| r.get("entries")).ok_or("no entries")?;
    let entries: Vec<_> =
        entries.items().map(|e| (e.id(), e.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string())).collect();
    for (entry, words) in entries {
        let html = strangers.to_html(&words).map_err(text)?;
        guests.insert(entry, "html", html).map_err(text)?;
    }
    let guests = templates.render("guests", &guests).map_err(text)?;
    site.add(SitePage::from_document("guests/", guests).map_err(text)?.source("comments.json")).map_err(text)?;
    let visit = SitePage::markdown("visit/", &source("visit.md")?, &markdown).map_err(text)?;
    site.add(visit.source("visit.md")).map_err(text)?;

    let folder = out.join("site");
    let built = site.build(&folder).map_err(text)?; // an error, and nothing written, if a link leads nowhere
    lines.push(format!(
        "site: {} pages, {} files, {} links followed, {} to other sites",
        built.pages,
        built.files,
        built.report.links,
        built.report.outside.len()
    ));
    lines.push(format!("built again: {} files written", site.build(&folder).map_err(text)?.written));
    Ok(folder)
}

/// How much light a colour gives.
fn light(color: [f32; 4]) -> f64 {
    let [r, g, b, _] = color.map(|c| {
        let c = f64::from(c);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How well an element's text stands out from what is behind it, 1 to 21, as the accessibility guidelines count it. Below 4.5 is too
/// little. `None` for what is not shown.
fn contrast(styles: &Styles, node: Node) -> Option<f64> {
    let words = light(styles.get(node)?.color("color")?);
    let mut behind = None;
    let mut at = Some(node);
    while let Some(style) = at.and_then(|n| styles.get(n)) {
        if style.get("display").as_deref() == Some("none") {
            return None;
        }
        // (this site has no half-clear ones)
        behind = behind.or(style.color("background-color").filter(|c| c[3] > 0.0).map(light));
        at = at.and_then(|n| n.parent());
    }
    let behind = behind.unwrap_or(1.0); // a window is white
    Some((words.max(behind) + 0.05) / (words.min(behind) + 0.05))
}

fn screens() -> Result<[(&'static str, Media); 3], String> {
    let mut phone = Media::screen(390.0, 844.0);
    phone.scale = 3.0;
    for (feature, value) in [("hover", "none"), ("pointer", "coarse"), ("prefers-color-scheme", "dark")] {
        phone.set(feature, value).map_err(text)?;
    }
    Ok([
        ("a screen", Media::screen(1280.0, 720.0)),
        ("a phone in the dark", phone),
        ("paper", Media::paper(794.0, 1123.0)),
    ])
}

/// What the pages look like, worked out from the files as they were written.
fn look(out: &Path, folder: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    let (mut t, mut words, mut pale) = (String::new(), String::new(), 0);
    // The style sheet at an address of the site, from its folder.
    let mut sheet = |address: &str| {
        let bytes = fs::read_to_string(folder.join(address.strip_prefix(ADDRESS)?)).ok()?;
        StyleSheet::parse(&bytes).ok()
    };
    let screens = screens()?;
    for address in PAGES {
        let page = folder.join(address).join("index.html");
        let page = Document::load_html(page, &ReadOptions::default()).map_err(text)?;
        for (name, media) in &screens {
            let mut cascade = Cascade::new(media.clone());
            cascade.add_page(&page, &format!("{ADDRESS}{address}"), &mut sheet);
            let styles = cascade.styles(&page);
            let _ = writeln!(t, "/{address} on {name}");
            for selector in ["body", "nav", "h1", "h2", "td + td", "article", "footer p"] {
                let Some(s) = page.query(selector).map_err(text)?.and_then(|n| styles.get(n)) else { continue };
                let get = |name| s.get(name).unwrap_or_default();
                let _ = writeln!(
                    t,
                    "  {selector}: {}, {:.2}px/{}, {}, {}, {}",
                    get("display"),
                    s.px("font-size", None).unwrap_or(0.0),
                    get("line-height"),
                    get("color"),
                    get("text-align"),
                    get("background-color")
                );
            }
            for node in page.query_all("h1, h2, p, li, a, td, th").map_err(text)? {
                let Some(ratio) = contrast(&styles, node).filter(|r| *r < 4.5) else { continue };
                pale += 1;
                let why = styles.declarations(node, "color");
                let why = why.first().ok_or("a colour from nowhere")?;
                let (tag, rule) = (node.name().unwrap_or(""), why.selector.as_deref().unwrap_or("style"));
                let _ = writeln!(t, "  too pale: {tag}, {ratio:.2}, from {rule} on line {}", why.pos.line);
            }
            if media.print || media.width > 600.0 {
                continue;
            }
            let main = page.query("main").map_err(text)?.ok_or("a page with no main part")?;
            let rich = styles.rich_text(main);
            let _ = writeln!(words, "/{address}\n{}", rich.text.text());
            for (n, link) in rich.links.iter().enumerate() {
                let _ = writeln!(words, "  {}: {}", n + 1, link.href);
            }
        }
    }
    write(out, "look.txt", &t)?;
    write(out, "text.txt", &words)?;
    lines.push(format!("look: {} pages on {} screens, {pale} texts too pale", PAGES.len(), screens.len()));
    Ok(())
}

/// Builds the site into `out`, looks at it, and gives the summary's lines.
pub fn run(out: &Path) -> Result<Vec<String>, String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut lines = Vec::new();
    let folder = build(out, &mut lines)?;
    look(out, &folder, &mut lines)?;
    write(out, "summary.txt", &(lines.join("\n") + "\n"))?;
    Ok(lines)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out] = &args[..] else {
        eprintln!("usage: site_lab OUT_FOLDER");
        std::process::exit(2);
    };
    match run(Path::new(out)) {
        Ok(lines) => {
            lines.iter().for_each(|l| println!("{l}"));
            println!("site_lab: done, files in {out}");
        }
        Err(e) => {
            eprintln!("site_lab: {e}");
            std::process::exit(1);
        }
    }
}
