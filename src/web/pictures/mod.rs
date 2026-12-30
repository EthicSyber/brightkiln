//! Pictures as pages need them: one at several sizes in WebP and JPEG or PNG ([`Picture`]), many small ones in one file
//! ([`SpriteSheet`]), and a site's icons ([`IconSet`]).
//!
//! Each makes its files in memory, for [`Site::add_file`](super::site::Site::add_file) or to be written anywhere, and the HTML or CSS
//! that shows them:
//!
//! ```
//! use brightkiln::imaging::{PixelFormat, Raster};
//! use brightkiln::web::pictures::Picture;
//! use brightkiln::web::site::{Site, SitePage};
//!
//! let mut photo = Raster::new(64, 48, PixelFormat::RGB8).unwrap(); // (or `pictures::open("pot.jpg")`)
//! photo.fill([0.8, 0.4, 0.1, 1.0]);
//! let pot = Picture::new("images/pot", "A red pot").widths(&[32, 64]).make(&photo).unwrap();
//! let names: Vec<_> = pot.files.iter().map(|f| f.address.as_str()).collect();
//! assert_eq!(names, ["images/pot-32.webp", "images/pot-64.webp", "images/pot-32.jpg", "images/pot-64.jpg"]);
//!
//! let mut site = Site::new("https://example.com/", "Kiln").unwrap();
//! site.add(SitePage::new("pots/", "Pots").child(pot.element("site:"))).unwrap();
//! for f in &pot.files {
//!     site.add_file(&f.address, &f.bytes).unwrap();
//! }
//! assert!(site.check().unwrap().problems.is_empty());
//! ```
//!
//! Colours are taken as sRGB, which browsers go by where a file says nothing. [`open`] turns a picture in other colours into it.

mod icons;
mod picture;
mod sprites;

use std::path::Path;

use super::url::percent_encode;
use crate::imaging::color::{Profile, Transform};
use crate::imaging::resample::{resize, Resize};
use crate::imaging::{self, EncodeOptions, ImageMeta, ImagingError, OpenOptions, PixelFormat, Raster, Runner};

pub use icons::{IconFiles, IconSet};
pub use picture::{Picture, PictureFiles};
pub use sprites::{Sprite, SpriteFiles, SpriteSheet};

/// A file that was made, and where it belongs in a site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebFile {
    /// Its address, such as `images/pot-480.webp`.
    pub address: String,
    /// What is in it.
    pub bytes: Vec<u8>,
}

/// Opens a picture from disk as pages show it: turned as its camera says, in sRGB colours.
pub fn open(path: impl AsRef<Path>) -> Result<Raster, ImagingError> {
    let file = imaging::open(path, &OpenOptions { expand_palette: true, ..OpenOptions::default() })?;
    match Profile::from_meta(&file.meta)? {
        Some(p) if !(p.is_grey() && file.raster.format().mode.channels() > 2) => {
            let to = Transform::new(&p, &Profile::srgb())?;
            if to.is_identity() {
                Ok(file.raster)
            } else {
                to.apply(&file.raster, &Runner::default())
            }
        }
        _ => Ok(file.raster),
    }
}

/// A picture as 8-bit sRGB, with alpha only if some of it can be seen through.
fn ready(r: &Raster) -> Result<Raster, ImagingError> {
    if r.width() == 0 || r.height() == 0 {
        return Err(ImagingError::invalid("the picture has no pixels"));
    }
    let r = r.convert(PixelFormat::RGBA8, &Default::default())?;
    let clear = r.to_bytes().as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    if clear {
        Ok(r)
    } else {
        r.convert(PixelFormat::RGB8, &Default::default())
    }
}

fn sized(r: &Raster, w: u32, h: u32) -> Result<Raster, ImagingError> {
    if (r.width(), r.height()) == (w, h) {
        Ok(r.clone())
    } else {
        resize(r, w, h, &Resize::default())
    }
}

fn png(r: &Raster) -> Result<Vec<u8>, ImagingError> {
    imaging::encode(r, &ImageMeta::default(), &EncodeOptions::Png(Default::default()))
}

/// The link to a file: what is in front, and its address as URLs have it.
fn link(root: &str, address: &str) -> String {
    let parts: Vec<_> = address.split('/').map(percent_encode).collect();
    format!("{root}{}", parts.join("/"))
}
