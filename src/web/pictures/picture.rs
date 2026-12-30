//! One picture at several sizes.

use super::{link, png, ready, sized, WebFile};
use crate::imaging::{self, jpeg, webp, EncodeOptions, ImageMeta, ImagingError, Raster};
use crate::web::html::{el, Element};

/// The widest and highest that a WebP file can be.
const WEBP_MOST: u32 = 16_383;
/// The width of the file for browsers that know nothing of sizes.
const PLAIN: u32 = 960;

/// How one picture is made into files of several sizes, of which a browser fetches the one that fits. See the [module](super).
#[derive(Clone, Debug)]
#[must_use]
pub struct Picture {
    name: String,
    alt: String,
    widths: Vec<u32>,
    sizes: String,
    quality: u8,
    lossless: bool,
    lazy: bool,
}

impl Picture {
    /// A picture whose files' addresses start with `name`: `images/pot` gives `images/pot-480.webp`. `alt` says what is to be seen,
    /// for people who cannot see it; `""` if it is only decoration.
    pub fn new(name: &str, alt: &str) -> Picture {
        Picture {
            name: name.to_string(),
            alt: alt.to_string(),
            widths: vec![480, 960, 1440, 1920],
            sizes: "100vw".to_string(),
            quality: 80,
            lossless: false,
            lazy: true,
        }
    }

    /// The widths in pixels (default 480, 960, 1440 and 1920). A picture is never made larger: in place of what it is too small for,
    /// there is one of its own width.
    pub fn widths(mut self, widths: &[u32]) -> Picture {
        self.widths = widths.to_vec();
        self
    }

    /// How wide the page shows it, as `sizes` in HTML says it: `(max-width: 40em) 100vw, 40em` (default `100vw`, the whole window).
    pub fn sizes(mut self, sizes: &str) -> Picture {
        self.sizes = sizes.to_string();
        self
    }

    /// The quality of WebP and JPEG, 1 to 100 (default 80).
    pub fn quality(mut self, quality: u8) -> Picture {
        self.quality = quality;
        self
    }

    /// Keeps every pixel, for drawings and screenshots: WebP without loss, and PNG (default false).
    pub fn lossless(mut self, on: bool) -> Picture {
        self.lossless = on;
        self
    }

    /// Lets browsers fetch it only when it is about to be seen (default true). Turn it off for what is at the top of a page.
    pub fn lazy(mut self, on: bool) -> Picture {
        self.lazy = on;
        self
    }

    /// Makes the files: each size as WebP, and as JPEG for older browsers, or PNG if the picture has clear parts or is to be kept as it
    /// is. If WebP would be no smaller, there is none.
    pub fn make(&self, picture: &Raster) -> Result<PictureFiles, ImagingError> {
        if self.name.is_empty() || self.widths.is_empty() || self.widths.contains(&0) {
            return Err(ImagingError::invalid("a picture for a page needs a name, and widths of 1 or more"));
        }
        if !(1..=100).contains(&self.quality) {
            return Err(ImagingError::invalid(format!("a quality of {} is not in 1 to 100", self.quality)));
        }
        let picture = ready(picture)?;
        let (w, h) = (picture.width(), picture.height());
        let mut widths: Vec<u32> = self.widths.iter().map(|x| (*x).min(w)).collect();
        widths.sort_unstable();
        widths.dedup();
        let keep = self.lossless || picture.format().mode.has_alpha();
        let ending = if keep { "png" } else { "jpg" };
        let lossy = webp::LossyOptions { quality: self.quality.into(), ..Default::default() };
        let as_webp =
            EncodeOptions::WebP(webp::EncodeOptions { lossy: (!self.lossless).then_some(lossy), ..Default::default() });
        let as_jpeg =
            EncodeOptions::Jpeg(jpeg::EncodeOptions { quality: self.quality, progressive: true, ..Default::default() });
        let (mut new, mut old, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
        for width in widths {
            let height = ((u64::from(h) * u64::from(width) * 2 + u64::from(w)) / (2 * u64::from(w))).max(1) as u32;
            let r = sized(&picture, width, height)?;
            let file = |ending: &str, bytes| WebFile { address: format!("{}-{width}.{ending}", self.name), bytes };
            if width.max(height) <= WEBP_MOST {
                new.push(file("webp", imaging::encode(&r, &ImageMeta::default(), &as_webp)?));
            }
            let bytes = if keep { png(&r)? } else { imaging::encode(&r, &ImageMeta::default(), &as_jpeg)? };
            old.push(file(ending, bytes));
            sizes.push((width, height));
        }
        let total = |files: &[WebFile]| files.iter().map(|f| f.bytes.len()).sum::<usize>();
        if new.len() < old.len() || total(&new) >= total(&old) {
            new.clear();
        }
        let modern = new.len();
        new.append(&mut old);
        Ok(PictureFiles { files: new, options: self.clone(), modern, sizes })
    }
}

/// A picture's files, and the element that shows them.
#[derive(Clone, Debug)]
pub struct PictureFiles {
    /// The files, WebP first, from the smallest size of each kind.
    pub files: Vec<WebFile>,
    options: Picture,
    /// How many are WebP.
    modern: usize,
    sizes: Vec<(u32, u32)>,
}

impl PictureFiles {
    /// The `<picture>`, or an `<img>` if there is no WebP. `root` is put in front of the files' addresses: `site:` on a page of a
    /// [`Site`](crate::web::site::Site), else `/` or `../`.
    pub fn element(&self, root: &str) -> Element {
        let set = |files: &[WebFile]| {
            let one = |(f, (w, _)): (&WebFile, &(u32, u32))| format!("{} {w}w", link(root, &f.address));
            files.iter().zip(&self.sizes).map(one).collect::<Vec<_>>().join(", ")
        };
        let (new, old) = self.files.split_at(self.modern);
        let plain = self.sizes.iter().position(|(w, _)| *w >= PLAIN).unwrap_or(self.sizes.len() - 1);
        let (w, h) = self.sizes[self.sizes.len() - 1];
        let mut img = el("img").attr("src", link(root, &old[plain].address));
        if old.len() > 1 {
            img = img.attr("srcset", set(old)).attr("sizes", &self.options.sizes);
        }
        // (with its size known, the page does not jump when it comes)
        img = img.attr("alt", &self.options.alt).attr("width", w).attr("height", h);
        if self.options.lazy {
            img = img.attr("loading", "lazy");
        }
        img = img.attr("decoding", "async");
        if new.is_empty() {
            return img;
        }
        let source =
            el("source").attr("type", "image/webp").attr("srcset", set(new)).attr("sizes", &self.options.sizes);
        el("picture").child(source).child(img)
    }
}
