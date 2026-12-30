//! A site's icons.

use super::{link, png, ready, sized, WebFile};
use crate::data::{Document, Value, WriteOptions};
use crate::imaging::{ImagingError, PixelFormat, Raster};
use crate::web::html::{el, Element};
use crate::Rect;

/// The least a picture must have for the largest icon to be sharp.
const LEAST: u32 = 512;
/// How much of a "maskable" icon is shown whatever shape a phone cuts out: the square in a circle of four fifths.
const SAFE: u32 = 288;

/// How a site's icons are made from one picture: for browser tabs, bookmarks and the home screens of phones.
///
/// ```
/// use brightkiln::imaging::{PixelFormat, Raster};
/// use brightkiln::web::pictures::IconSet;
///
/// let logo = Raster::new(512, 512, PixelFormat::RGBA8).unwrap();
/// let icons = IconSet::new("The Kiln").short_name("Kiln").background([255, 240, 220]).make(&logo).unwrap();
/// assert!(icons.files.iter().any(|f| f.address == "favicon.ico"));
/// assert_eq!(
///     icons.links("/")[0].to_html().unwrap(),
///     "<link rel=\"icon\" href=\"/favicon.ico\" sizes=\"16x16 32x32 48x48\">"
/// );
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct IconSet {
    name: String,
    short_name: String,
    background: [u8; 3],
    theme: Option<[u8; 3]>,
    display: String,
    svg: Option<String>,
}

/// A site's icons as files, and their links.
#[derive(Clone, Debug)]
pub struct IconFiles {
    /// `favicon.ico`, `apple-touch-icon.png`, `icon-192.png`, `icon-512.png`, `icon-maskable-512.png`, `site.webmanifest`, and `icon.svg`
    /// if there is one. They belong at the start of a site: browsers look for some of them there.
    pub files: Vec<WebFile>,
    theme: Option<[u8; 3]>,
}

impl IconSet {
    /// Icons for a site of that name.
    pub fn new(name: &str) -> IconSet {
        IconSet {
            name: name.to_string(),
            short_name: name.to_string(),
            background: [255; 3],
            theme: None,
            display: "browser".to_string(),
            svg: None,
        }
    }

    /// The name under an icon on a home screen, where about 12 letters fit (default: the name).
    pub fn short_name(mut self, name: &str) -> IconSet {
        self.short_name = name.to_string();
        self
    }

    /// What is behind the clear parts where phones show none (default white), as red, green and blue.
    pub fn background(mut self, color: [u8; 3]) -> IconSet {
        self.background = color;
        self
    }

    /// The colour of the browser's own bars around the site, where it can have one.
    pub fn theme(mut self, color: [u8; 3]) -> IconSet {
        self.theme = Some(color);
        self
    }

    /// How a phone opens the site from its home screen (default `browser`): `standalone` is like an app, `fullscreen` like a game.
    pub fn display(mut self, mode: &str) -> IconSet {
        self.display = mode.to_string();
        self
    }

    /// The same icon as an SVG picture, which new browsers show in its place, sharp at every size.
    pub fn svg(mut self, svg: &str) -> IconSet {
        self.svg = Some(svg.to_string());
        self
    }

    /// Makes the files from a square picture of at least 512 pixels.
    pub fn make(&self, picture: &Raster) -> Result<IconFiles, ImagingError> {
        let (w, h) = (picture.width(), picture.height());
        if w != h || w < LEAST {
            return Err(ImagingError::invalid(format!(
                "icons are made from a square picture of {LEAST} pixels or more, and this is {w} x {h}"
            )));
        }
        if !["browser", "standalone", "minimal-ui", "fullscreen"].contains(&self.display.as_str()) {
            return Err(ImagingError::invalid(format!("{:?} is no way to open a site", self.display)));
        }
        let picture = ready(picture)?;
        let at = |size: u32| sized(&picture, size, size);
        let mut files = Vec::new();
        let mut add = |address: &str, bytes| files.push(WebFile { address: address.to_string(), bytes });
        let small = [16, 32, 48].map(|size| at(size).and_then(|r| Ok((size, png(&r)?))));
        add("favicon.ico", ico(&small.into_iter().collect::<Result<Vec<_>, _>>()?));
        add("apple-touch-icon.png", png(&self.on_background(&at(180)?, 180)?)?);
        add("icon-192.png", png(&at(192)?)?);
        add("icon-512.png", png(&at(512)?)?);
        add("icon-maskable-512.png", png(&self.on_background(&at(SAFE)?, 512)?)?);
        if let Some(svg) = &self.svg {
            let bad = |why: String| ImagingError::invalid(format!("the SVG icon is none: {why}"));
            let doc = Document::parse_xml(svg).map_err(|e| bad(e.to_string()))?;
            let root = doc.query("svg").map_err(|e| bad(e.to_string()))?;
            if root.is_none_or(|n| n.attr("xmlns") != Some("http://www.w3.org/2000/svg")) {
                return Err(bad("it has to start with <svg xmlns=\"http://www.w3.org/2000/svg\"".to_string()));
            }
            add("icon.svg", svg.clone().into_bytes());
        }
        let manifest = self.manifest().map_err(|e| ImagingError::invalid(e.to_string()))?;
        add("site.webmanifest", manifest.into_bytes());
        Ok(IconFiles { files, theme: self.theme })
    }

    /// An icon in the middle of a square of the background's colour.
    fn on_background(&self, icon: &Raster, size: u32) -> Result<Raster, ImagingError> {
        let icon_bytes = icon.convert(PixelFormat::RGBA8, &Default::default())?.to_bytes();
        let mut mixed = Vec::with_capacity(icon_bytes.len());
        for p in icon_bytes.as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            for (c, b) in p[..3].iter().zip(self.background) {
                mixed.push(((u32::from(*c) * a + u32::from(b) * (255 - a) + 127) / 255) as u8);
            }
        }
        let mut out =
            Raster::from_bytes(size, size, PixelFormat::RGB8, &self.background.repeat((size * size) as usize))?;
        let (side, edge) = (icon.width(), (size - icon.width()) / 2);
        let at = Rect { x: edge as i32, y: edge as i32, w: side as i32, h: side as i32 };
        out.write_rect(at, PixelFormat::RGB8, &mixed, side as usize * 3)?;
        Ok(out)
    }

    fn manifest(&self) -> Result<String, crate::data::DataError> {
        let text = |t: &str| Value::String(t.to_string());
        let object =
            |list: Vec<(&str, Value)>| Value::Object(list.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let icon = |name: &str, size: &str, purpose: &str| {
            object(vec![
                ("src", text(name)),
                ("sizes", text(size)),
                ("type", text("image/png")),
                ("purpose", text(purpose)),
            ])
        };
        let mut all = vec![
            ("name", text(&self.name)),
            ("short_name", text(&self.short_name)),
            ("start_url", text(".")),
            ("display", text(&self.display)),
            ("background_color", text(&hex(self.background))),
        ];
        if let Some(c) = self.theme {
            all.push(("theme_color", text(&hex(c))));
        }
        let icons = vec![
            icon("icon-192.png", "192x192", "any"),
            icon("icon-512.png", "512x512", "any"),
            icon("icon-maskable-512.png", "512x512", "maskable"),
        ];
        all.push(("icons", Value::Array(icons)));
        let doc = Document::from_value(&object(all))?;
        doc.to_json(doc.root(), &WriteOptions::pretty())
    }
}

impl IconFiles {
    /// The elements for a page's `<head>`. `root` is put in front of the files' names: `/`, or `site:` in a
    /// [`Site`](crate::web::site::Site), which [`Site::icons`](crate::web::site::Site::icons) does.
    pub fn links(&self, root: &str) -> Vec<Element> {
        let to = |rel: &str, name: &str| el("link").attr("rel", rel).attr("href", link(root, name));
        let mut out = vec![to("icon", "favicon.ico").attr("sizes", "16x16 32x32 48x48")];
        if self.files.iter().any(|f| f.address == "icon.svg") {
            out.push(to("icon", "icon.svg").attr("type", "image/svg+xml"));
        }
        out.push(to("apple-touch-icon", "apple-touch-icon.png"));
        out.push(to("manifest", "site.webmanifest"));
        out.extend(self.theme.map(|c| el("meta").attr("name", "theme-color").attr("content", hex(c))));
        out
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// An ICO file of PNG pictures.
fn ico(pictures: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend((pictures.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * pictures.len() as u32;
    for (size, bytes) in pictures {
        // Width, height, no palette, one plane, 32 bits a pixel, and where it is. (0 stands for 256.)
        out.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        at += bytes.len() as u32;
    }
    pictures.iter().for_each(|(_, bytes)| out.extend(bytes));
    out
}
