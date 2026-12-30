//! Many small pictures in one file.

use super::{png, WebFile};
use crate::imaging::{self, EncodeOptions, ImageMeta, ImagingError, PixelFormat, Raster};
use crate::web::css::{Rule, StyleSheet};
use crate::web::html::{el, Element};
use crate::Rect;

/// The widest and highest that a sheet may be: what WebP files can be.
const MOST: u32 = 16_383;

/// Small pictures that are put into one file, so that a page fetches them all at once, with the CSS that shows each.
///
/// ```
/// use brightkiln::imaging::{PixelFormat, Raster};
/// use brightkiln::web::pictures::SpriteSheet;
///
/// let mut icons = SpriteSheet::new("images/icons");
/// icons.add("save", &Raster::new(16, 16, PixelFormat::RGBA8).unwrap()).unwrap();
/// icons.add("open", &Raster::new(24, 16, PixelFormat::RGBA8).unwrap()).unwrap();
/// let made = icons.make().unwrap();
/// assert_eq!((made.files[0].address.as_str(), made.files[1].address.as_str()), ("images/icons.webp", "images/icons.css"));
/// let html = made.element("save", "Save").unwrap().to_html().unwrap();
/// assert_eq!(html, "<span class=\"icons icons-save\" role=\"img\" aria-label=\"Save\"></span>");
/// ```
#[derive(Clone, Debug)]
pub struct SpriteSheet {
    address: String,
    scale: u32,
    png: bool,
    pictures: Vec<(String, Raster)>,
}

/// Where a picture is in a sheet, in its pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    /// Its name.
    pub name: String,
    /// Its left edge.
    pub x: u32,
    /// Its top edge.
    pub y: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

/// A sheet's files, and where everything is in it.
#[derive(Clone, Debug)]
pub struct SpriteFiles {
    /// The picture and the style sheet, which belong side by side.
    pub files: Vec<WebFile>,
    /// The pictures in it, in the order they were added.
    pub sprites: Vec<Sprite>,
    /// The sheet's width in pixels.
    pub width: u32,
    /// Its height.
    pub height: u32,
    class: String,
}

impl SpriteSheet {
    /// A sheet with nothing in it. `images/icons` gives `images/icons.webp`, `images/icons.css` and the CSS class `icons`.
    pub fn new(address: &str) -> SpriteSheet {
        SpriteSheet { address: address.to_string(), scale: 1, png: false, pictures: Vec::new() }
    }

    /// How many pixels of the pictures are one of the page (default 1). With 2, one of 32 pixels is shown 16 wide, and is sharp on
    /// screens with small pixels.
    pub fn scale(&mut self, scale: u32) {
        self.scale = scale;
    }

    /// Writes a PNG file in place of a lossless WebP one.
    pub fn png(&mut self, on: bool) {
        self.png = on;
    }

    /// Adds a picture. The name becomes part of a CSS class: ASCII letters, digits, `-` and `_`.
    pub fn add(&mut self, name: &str, picture: &Raster) -> Result<(), ImagingError> {
        check_name(name)?;
        if self.pictures.iter().any(|(n, _)| n == name) {
            return Err(ImagingError::invalid(format!("the sheet has two pictures named {name:?}")));
        }
        let (w, h) = (picture.width(), picture.height());
        if w == 0 || h == 0 || w.max(h) > MOST {
            return Err(ImagingError::invalid(format!(
                "the picture {name:?} is {w} x {h}: 1 to {MOST} pixels each way fit"
            )));
        }
        self.pictures.push((name.to_string(), picture.convert(PixelFormat::RGBA8, &Default::default())?));
        Ok(())
    }

    /// Makes the files.
    pub fn make(&self) -> Result<SpriteFiles, ImagingError> {
        let class = self.address.rsplit('/').next().unwrap_or("");
        check_name(class)?;
        if self.pictures.is_empty() || !(1..=8).contains(&self.scale) {
            return Err(ImagingError::invalid("a sheet needs a picture, and a scale of 1 to 8"));
        }
        let sizes: Vec<_> = self.pictures.iter().map(|(_, r)| (r.width(), r.height())).collect();
        let too_large = || ImagingError::invalid(format!("the pictures do not fit into {MOST} x {MOST} pixels"));
        let Packed { places, width, height } = pack(&sizes, self.scale).ok_or_else(too_large)?;
        let mut sheet = Raster::new(width, height, PixelFormat::RGBA8)?;
        for ((_, r), (x, y)) in self.pictures.iter().zip(&places) {
            let at = Rect { x: *x as i32, y: *y as i32, w: r.width() as i32, h: r.height() as i32 };
            sheet.write_rect(at, PixelFormat::RGBA8, &r.to_bytes(), r.width() as usize * 4)?;
        }
        let (ending, bytes) = match self.png {
            true => ("png", png(&sheet)?),
            false => {
                ("webp", imaging::encode(&sheet, &ImageMeta::default(), &EncodeOptions::WebP(Default::default()))?)
            }
        };
        let sprites: Vec<Sprite> = self
            .pictures
            .iter()
            .zip(&places)
            .zip(&sizes)
            .map(|(((name, _), (x, y)), (w, h))| Sprite { name: name.clone(), x: *x, y: *y, width: *w, height: *h })
            .collect();
        let css = self.css(&sprites, (width, height), &format!("{class}.{ending}"));
        let css = css.map_err(|e| ImagingError::invalid(e.to_string()))?;
        let files = vec![
            WebFile { address: format!("{}.{ending}", self.address), bytes },
            WebFile { address: format!("{}.css", self.address), bytes: css.to_string().into_bytes() },
        ];
        Ok(SpriteFiles { files, sprites, width, height, class: class.to_string() })
    }

    fn css(&self, sprites: &[Sprite], size: (u32, u32), file: &str) -> Result<StyleSheet, crate::data::DataError> {
        let class = file.split('.').next().unwrap_or("");
        let px = |v: u32| match f64::from(v) / f64::from(self.scale) {
            0.0 => "0".to_string(),
            v => format!("{v}px"),
        };
        let mut sheet = StyleSheet::new();
        sheet.push(Rule::style(
            &format!(".{class}"),
            &[
                ("display", "inline-block"),
                ("background-image", &format!("url(\"{file}\")")),
                ("background-repeat", "no-repeat"),
                ("background-size", &format!("{} {}", px(size.0), px(size.1))),
            ],
        )?);
        let back = |v: u32| if v == 0 { "0".to_string() } else { format!("-{}", px(v)) };
        for s in sprites {
            sheet.push(Rule::style(
                &format!(".{class}-{}", s.name),
                &[
                    ("width", &px(s.width)),
                    ("height", &px(s.height)),
                    ("background-position", &format!("{} {}", back(s.x), back(s.y))),
                ],
            )?);
        }
        Ok(sheet)
    }
}

impl SpriteFiles {
    /// The element that shows a picture, or `None` if there is none of that name. `label` says what it is or does, for people who cannot
    /// see it; with `""` it is decoration, and not told.
    pub fn element(&self, name: &str, label: &str) -> Option<Element> {
        self.sprites.iter().find(|s| s.name == name)?;
        let e = el("span").class(&format!("{0} {0}-{name}", self.class));
        Some(match label.is_empty() {
            true => e.attr("aria-hidden", "true"),
            false => e.attr("role", "img").attr("aria-label", label),
        })
    }
}

fn check_name(name: &str) -> Result<(), ImagingError> {
    let good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(good) {
        return Ok(());
    }
    let why = "is no name for a CSS class: letters, digits, '-' and '_', and a letter first";
    Err(ImagingError::invalid(format!("{name:?} {why}")))
}

/// Where each picture goes, and the size of the sheet.
struct Packed {
    places: Vec<(u32, u32)>,
    width: u32,
    height: u32,
}

/// Puts rectangles in rows, the highest first, in the width that gives the smallest sheet. There is a gap between them, so that no
/// edge shows its neighbour when a page is zoomed, and all start at a multiple of `scale`.
fn pack(sizes: &[(u32, u32)], scale: u32) -> Option<Packed> {
    let room = |v: u32| u64::from((v + scale).next_multiple_of(scale));
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|i| (std::cmp::Reverse(sizes[*i].1), std::cmp::Reverse(sizes[*i].0), *i));
    let area: f64 = sizes.iter().map(|(w, h)| (room(*w) * room(*h)) as f64).sum();
    let widest = sizes.iter().map(|(w, _)| u64::from(*w)).max()?;
    let most = u64::from(MOST);
    let mut best: Option<Packed> = None;
    for step in 0..16 {
        let limit = ((area.sqrt() * (0.8 + 0.1 * f64::from(step))) as u64).clamp(widest, most);
        let (mut x, mut y, mut row, mut w, mut h) = (0, 0, 0, 0, 0);
        let mut places = vec![(0, 0); sizes.len()];
        for i in &order {
            let (pw, ph) = sizes[*i];
            if x > 0 && x + u64::from(pw) > limit {
                (x, y, row) = (0, y + row, 0);
            }
            places[*i] = (x as u32, u32::try_from(y).ok()?);
            (w, h) = (w.max(x + u64::from(pw)), h.max(y + u64::from(ph)));
            x += room(pw);
            row = row.max(room(ph));
        }
        if h <= most && best.as_ref().is_none_or(|b| w * h < u64::from(b.width) * u64::from(b.height)) {
            best = Some(Packed { places, width: w as u32, height: h as u32 });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) % n + 1
        };
        for round in 1..40 {
            let sizes: Vec<_> = (0..round * 3).map(|_| (next(40), next(60))).collect();
            let scale = round as u32 % 3 + 1;
            let Packed { places, width: w, height: h } = pack(&sizes, scale).unwrap();
            let all: Vec<_> = places.iter().zip(&sizes).map(|((x, y), (w, h))| (*x, *y, x + w, y + h)).collect();
            for (i, a) in all.iter().enumerate() {
                assert!(a.2 <= w && a.3 <= h && a.0 % scale == 0 && a.1 % scale == 0);
                for b in &all[..i] {
                    assert!(a.2 < b.0 || b.2 < a.0 || a.3 < b.1 || b.3 < a.1, "{a:?} {b:?}");
                }
            }
            let filled: u32 = sizes.iter().map(|(w, h)| w * h).sum();
            assert!(round < 8 || filled * 2 > w * h, "{filled} of {w} x {h}");
        }
        assert!(pack(&[(16_383, 9_000), (16_383, 9_000)], 1).is_none());
    }
}
