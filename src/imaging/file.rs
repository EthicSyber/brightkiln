//! One way in and out for every image format: [`Format::detect`], [`decode`] / [`open`] and [`encode`] /
//! [`save`], and for animations [`decode_animated`] / [`open_animated`] and [`encode_animated`] /
//! [`save_animated`].

use super::{
    bmp, gif, jpeg, png, pnm, qoi, tiff, webp, AnimatedRaster, ErrorKind, ImageMeta, ImagingError, Limits, Raster,
};
use std::io::{Read, Write};
use std::path::Path;

/// An image file format.
///
/// ```
/// use brightkiln::imaging::Format;
/// assert_eq!(Format::detect(b"qoif\0\0\0\x01\0\0\0\x01\x03\0"), Some(Format::Qoi));
/// assert_eq!(Format::detect(b"hello"), None);
/// assert_eq!(Format::from_extension("JPG"), Some(Format::Jpeg));
/// assert_eq!(Format::Png.extension(), "png");
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// The PNM family (PBM, PGM, PPM, PAM) and PFM.
    Pnm,
    /// PNG (and animated PNG).
    Png,
    /// JPEG (read in every process but the hierarchical one; baseline and progressive files are written).
    Jpeg,
    /// BMP.
    Bmp,
    /// TIFF (read; writing comes in a later release).
    Tiff,
    /// QOI.
    Qoi,
    /// WebP (lossless and lossy files are read and written; lossless by default, lossy with
    /// [`webp::EncodeOptions::lossy`]).
    WebP,
    /// GIF (still and animated).
    Gif,
    /// Photoshop's PSD and PSB, read only: [`decode`] gives the flattened image (the layers are read by
    /// [`doc::load`](crate::imaging::doc::load)).
    Psd,
}

impl Format {
    /// Every format, in a fixed order (new formats are added at the end).
    pub fn all() -> &'static [Format] {
        &[
            Format::Pnm,
            Format::Png,
            Format::Jpeg,
            Format::Bmp,
            Format::Tiff,
            Format::Qoi,
            Format::WebP,
            Format::Gif,
            Format::Psd,
        ]
    }

    /// The format of a file, from its first bytes (never from its name). Sixteen bytes are enough for every format.
    ///
    /// ```
    /// use brightkiln::imaging::Format;
    /// assert_eq!(Format::detect(b"GIF89a"), Some(Format::Gif));
    /// assert_eq!(Format::detect(b"P6\n1 1\n255\n\0\0\0"), Some(Format::Pnm));
    /// assert_eq!(Format::detect(b"BM"), None); // too short to tell
    /// ```
    pub fn detect(bytes: &[u8]) -> Option<Format> {
        let b = bytes;
        if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return Some(Format::Png);
        }
        if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Some(Format::Jpeg);
        }
        if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
            return Some(Format::Gif);
        }
        if b.starts_with(b"qoif") {
            return Some(Format::Qoi);
        }
        if super::psd::parse::detect(b) {
            return Some(Format::Psd);
        }
        if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            return Some(Format::WebP);
        }
        if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") || b.starts_with(b"II+\0") || b.starts_with(b"MM\0+") {
            return Some(Format::Tiff);
        }
        if b.len() >= 18 && b.starts_with(b"BM") {
            let hs = u32::from_le_bytes([b[14], b[15], b[16], b[17]]);
            if hs == 12 || (16..=64).contains(&hs) || hs == 108 || hs == 124 {
                return Some(Format::Bmp);
            }
        }
        if b.len() >= 3 && b[0] == b'P' && b"1234567fF".contains(&b[1]) && b[2].is_ascii_whitespace() {
            return Some(Format::Pnm);
        }
        None
    }

    /// The format a file-name extension usually means (any case, without the dot).
    pub fn from_extension(ext: &str) -> Option<Format> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "pbm" | "pgm" | "ppm" | "pnm" | "pam" | "pfm" => Format::Pnm,
            "png" | "apng" => Format::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Format::Jpeg,
            "bmp" | "dib" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "qoi" => Format::Qoi,
            "webp" => Format::WebP,
            "gif" => Format::Gif,
            "psd" | "psb" => Format::Psd,
            _ => return None,
        })
    }

    /// The format a path's extension usually means.
    pub fn from_path(path: impl AsRef<Path>) -> Option<Format> {
        Format::from_extension(path.as_ref().extension()?.to_str()?)
    }

    /// The format's usual extension (without the dot; "pnm" for the PNM family).
    pub fn extension(self) -> &'static str {
        match self {
            Format::Pnm => "pnm",
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Bmp => "bmp",
            Format::Tiff => "tif",
            Format::Qoi => "qoi",
            Format::WebP => "webp",
            Format::Gif => "gif",
            Format::Psd => "psd",
        }
    }

    /// The format's name ("PNG", "JPEG", ...).
    pub fn name(self) -> &'static str {
        match self {
            Format::Pnm => "PNM",
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Bmp => "BMP",
            Format::Tiff => "TIFF",
            Format::Qoi => "QOI",
            Format::WebP => "WebP",
            Format::Gif => "GIF",
            Format::Psd => "PSD",
        }
    }

    /// Whether [`decode`] reads this format.
    pub fn can_decode(self) -> bool {
        matches!(
            self,
            Format::Pnm
                | Format::Png
                | Format::Jpeg
                | Format::Bmp
                | Format::Qoi
                | Format::Tiff
                | Format::WebP
                | Format::Gif
                | Format::Psd
        )
    }

    /// Whether [`encode`] writes this format.
    pub fn can_encode(self) -> bool {
        matches!(
            self,
            Format::Pnm
                | Format::Png
                | Format::Jpeg
                | Format::Bmp
                | Format::Qoi
                | Format::Tiff
                | Format::WebP
                | Format::Gif
        )
    }

    /// Whether [`decode_animated`] reads every frame of this format's animations and [`encode_animated`] writes
    /// animations of more than one frame in it.
    ///
    /// ```
    /// use brightkiln::imaging::Format;
    /// assert!(Format::Gif.can_animate() && Format::Png.can_animate() && Format::WebP.can_animate());
    /// assert!(!Format::Bmp.can_animate());
    /// ```
    pub fn can_animate(self) -> bool {
        matches!(self, Format::Gif | Format::Png | Format::WebP)
    }
}

/// Options for [`decode`] and [`open`], shared by every format (each format's own `DecodeOptions` has more).
///
/// ```
/// use brightkiln::imaging::OpenOptions;
/// let o = OpenOptions::default();
/// assert!(o.apply_orientation && o.keep_metadata && !o.strict && !o.allow_partial && !o.expand_palette);
/// assert_eq!(o.max_file_bytes, 1 << 30);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenOptions {
    /// Size limits for untrusted files.
    pub limits: Limits,
    /// Turn the image as its EXIF orientation says (default true).
    pub apply_orientation: bool,
    /// Keep text, ICC profiles, EXIF and other metadata (default true).
    pub keep_metadata: bool,
    /// Treat recoverable damage as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose data ends early, with the missing part zero, plus a warning (default false).
    pub allow_partial: bool,
    /// Give palette images as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// The largest file [`open`] reads (default 1 GiB).
    pub max_file_bytes: u64,
    /// Which page of a multi-page file to read, from 0 (default 0; only TIFF files have more than one, other
    /// formats refuse anything but 0).
    pub page: usize,
    /// Threads for decoders that use them (JPEG, TIFF, WebP); 0 means one per core (the default). The pixels are
    /// the same with any count.
    pub threads: usize,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions {
            limits: Limits::default(),
            apply_orientation: true,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
            expand_palette: false,
            max_file_bytes: 1 << 30,
            page: 0,
            threads: 0,
        }
    }
}

/// An image read by [`decode`] or [`open`].
#[derive(Clone, Debug)]
pub struct Opened {
    /// The pixels.
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The file's format.
    pub format: Format,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// Reads an image file of any supported format, found from its content.
///
/// ```
/// use brightkiln::imaging::{self, Format, OpenOptions, PixelFormat, Raster};
///
/// let img = Raster::from_bytes(2, 1, PixelFormat::RGB8, &[10, 20, 30, 40, 50, 60]).unwrap();
/// for opts in [imaging::EncodeOptions::Bmp(Default::default()), imaging::EncodeOptions::Qoi] {
///     let file = imaging::encode(&img, &Default::default(), &opts).unwrap();
///     let back = imaging::decode(&file, &OpenOptions::default()).unwrap();
///     assert_eq!(back.format, opts.format());
///     assert_eq!(back.raster, img);
/// }
/// let e = imaging::decode(b"what is this", &OpenOptions::default()).unwrap_err();
/// assert_eq!(e.to_string(), "not an image file of a known format at byte 0");
/// ```
pub fn decode(bytes: &[u8], opts: &OpenOptions) -> Result<Opened, ImagingError> {
    let Some(format) = Format::detect(bytes) else {
        return Err(ImagingError::format("not an image file of a known format").at(0));
    };
    let o = opts;
    if o.page != 0 && format != Format::Tiff {
        return Err(ImagingError::invalid(format!(
            "page {} asked for, but {} files have one page",
            o.page,
            format.name()
        )));
    }
    let (raster, meta, warnings) = match format {
        Format::Pnm => (pnm::decode(bytes, &o.limits)?, ImageMeta::default(), Vec::new()),
        Format::Png => {
            let po = png::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                expand_palette: o.expand_palette,
                keep_metadata: o.keep_metadata,
                strict: o.strict,
                allow_partial: o.allow_partial,
            };
            let d = png::decode(bytes, &po)?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Jpeg => {
            let jo = jpeg::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                keep_metadata: o.keep_metadata,
                strict: o.strict,
                allow_partial: o.allow_partial,
                threads: o.threads,
                ..jpeg::DecodeOptions::default()
            };
            let d = jpeg::decode(bytes, &jo)?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Bmp => {
            let bo = bmp::DecodeOptions {
                limits: o.limits,
                expand_palette: o.expand_palette,
                keep_metadata: o.keep_metadata,
                strict: o.strict,
                allow_partial: o.allow_partial,
            };
            let d = bmp::decode(bytes, &bo)?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Qoi => {
            let qo = qoi::DecodeOptions { limits: o.limits, strict: o.strict, allow_partial: o.allow_partial };
            let d = qoi::decode(bytes, &qo)?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Tiff => {
            let to = tiff::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                expand_palette: o.expand_palette,
                keep_metadata: o.keep_metadata,
                strict: o.strict,
                allow_partial: o.allow_partial,
                threads: o.threads,
            };
            let d = tiff::decode_page(bytes, o.page, &to)?;
            return Ok(Opened { raster: d.raster, meta: d.meta, format, warnings: d.warnings });
        }
        Format::WebP => {
            let wo = webp::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                keep_metadata: o.keep_metadata,
                expand_palette: o.expand_palette,
                strict: o.strict,
                allow_partial: o.allow_partial,
                threads: o.threads,
                ..webp::DecodeOptions::default()
            };
            let d = webp::decode(bytes, &wo)?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Gif => {
            let d = gif::decode(bytes, &gif_options(o))?;
            (d.raster, d.meta, d.warnings)
        }
        Format::Psd => super::psd::decode(bytes, o)?,
    };
    Ok(Opened { raster, meta, format, warnings })
}

fn gif_options(o: &OpenOptions) -> gif::DecodeOptions {
    gif::DecodeOptions {
        limits: o.limits,
        expand_palette: o.expand_palette,
        keep_metadata: o.keep_metadata,
        strict: o.strict,
        allow_partial: o.allow_partial,
    }
}

/// An animation read by [`decode_animated`] or [`open_animated`].
#[derive(Clone, Debug)]
pub struct OpenedAnimation {
    /// The frames and their timing.
    pub animation: AnimatedRaster,
    /// The file's format.
    pub format: Format,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// Reads an animation from a file of any supported format, found from its content. GIF, PNG and WebP files give
/// every frame (see [`gif::decode_animated`], [`png::decode_animated`] and [`webp::decode_animated`]); files of
/// other formats give their image (as [`decode`] reads it) as one frame filling the canvas, played once, with its
/// metadata.
///
/// ```
/// use brightkiln::imaging::{self, EncodeOptions, Format, OpenOptions, PixelFormat, Raster};
///
/// let img = Raster::new(3, 2, PixelFormat::RGB8).unwrap();
/// let file = imaging::encode(&img, &Default::default(), &EncodeOptions::Qoi).unwrap();
/// let a = imaging::decode_animated(&file, &OpenOptions::default()).unwrap();
/// assert_eq!((a.format, a.animation.frames.len(), a.animation.plays), (Format::Qoi, 1, 1));
/// assert_eq!(a.animation.frames[0].raster, img);
/// ```
pub fn decode_animated(bytes: &[u8], opts: &OpenOptions) -> Result<OpenedAnimation, ImagingError> {
    let o = opts;
    match Format::detect(bytes) {
        Some(Format::Gif) => {
            let d = gif::decode_animated(bytes, &gif_options(o))?;
            return Ok(OpenedAnimation { animation: d.animation, format: Format::Gif, warnings: d.warnings });
        }
        Some(Format::Png) => {
            let po = png::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                expand_palette: o.expand_palette,
                keep_metadata: o.keep_metadata,
                strict: o.strict,
                allow_partial: o.allow_partial,
            };
            let d = png::decode_animated(bytes, &po)?;
            return Ok(OpenedAnimation { animation: d.animation, format: Format::Png, warnings: d.warnings });
        }
        Some(Format::WebP) => {
            let wo = webp::DecodeOptions {
                limits: o.limits,
                apply_orientation: o.apply_orientation,
                keep_metadata: o.keep_metadata,
                expand_palette: o.expand_palette,
                strict: o.strict,
                allow_partial: o.allow_partial,
                threads: o.threads,
                ..webp::DecodeOptions::default()
            };
            let d = webp::decode_animated(bytes, &wo)?;
            return Ok(OpenedAnimation { animation: d.animation, format: Format::WebP, warnings: d.warnings });
        }
        _ => {}
    }
    let d = decode(bytes, opts)?;
    Ok(OpenedAnimation {
        animation: AnimatedRaster::still_image(d.raster, d.meta),
        format: d.format,
        warnings: d.warnings,
    })
}

/// Reads an animation from disk (see [`decode_animated`]; the format comes from the content, not the name).
pub fn open_animated(path: impl AsRef<Path>, opts: &OpenOptions) -> Result<OpenedAnimation, ImagingError> {
    decode_animated(&read_file(path.as_ref(), opts)?, opts)
}

fn io_error(path: &Path, what: &str, e: std::io::Error) -> ImagingError {
    ImagingError::new(ErrorKind::Io, format!("{what} {}: {e}", path.display()))
}

/// Reads an image file from disk (see [`decode`]; the format comes from the content, not the name).
///
/// ```no_run
/// use brightkiln::imaging::{self, OpenOptions};
/// let img = imaging::open("photo.jpg", &OpenOptions::default()).unwrap();
/// println!("{} x {} {}", img.raster.width(), img.raster.height(), img.format.name());
/// ```
pub fn open(path: impl AsRef<Path>, opts: &OpenOptions) -> Result<Opened, ImagingError> {
    decode(&read_file(path.as_ref(), opts)?, opts)
}

/// Reads a whole file, up to the size limit.
pub(crate) fn read_file(path: &Path, opts: &OpenOptions) -> Result<Vec<u8>, ImagingError> {
    let f = std::fs::File::open(path).map_err(|e| io_error(path, "cannot open", e))?;
    let mut bytes = Vec::new();
    f.take(opts.max_file_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| io_error(path, "cannot read", e))?;
    if bytes.len() as u64 > opts.max_file_bytes {
        return Err(ImagingError::limit(format!("{} is larger than the file size limit", path.display())));
    }
    Ok(bytes)
}

/// How [`encode`] and [`save`] write a file: the format and its options.
///
/// ```
/// use brightkiln::imaging::{EncodeOptions, Format};
/// let o = EncodeOptions::for_path("out/photo.PNG").unwrap();
/// assert_eq!(o.format(), Format::Png);
/// assert_eq!(EncodeOptions::for_path("x.pfm").unwrap(), EncodeOptions::Pfm);
/// assert_eq!(EncodeOptions::for_path("x.jpg").unwrap().format(), Format::Jpeg);
/// assert!(EncodeOptions::for_path("x.heic").is_err()); // no such format
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum EncodeOptions {
    /// PGM, PPM or PAM, picked by the raster's mode (see [`pnm::encode`]).
    Pnm,
    /// PFM (32-bit float, linear light; see [`pnm::encode_pfm`]).
    Pfm,
    /// PNG.
    Png(png::EncodeOptions),
    /// JPEG.
    Jpeg(jpeg::EncodeOptions),
    /// BMP.
    Bmp(bmp::EncodeOptions),
    /// QOI.
    Qoi,
    /// TIFF (one page; see [`tiff::encode_pages`] for more).
    Tiff(tiff::EncodeOptions),
    /// WebP: lossless, or lossy with [`webp::EncodeOptions::lossy`].
    WebP(webp::EncodeOptions),
    /// GIF.
    Gif(gif::EncodeOptions),
}

impl EncodeOptions {
    /// The format written.
    pub fn format(&self) -> Format {
        match self {
            EncodeOptions::Pnm | EncodeOptions::Pfm => Format::Pnm,
            EncodeOptions::Png(_) => Format::Png,
            EncodeOptions::Jpeg(_) => Format::Jpeg,
            EncodeOptions::Bmp(_) => Format::Bmp,
            EncodeOptions::Qoi => Format::Qoi,
            EncodeOptions::Tiff(_) => Format::Tiff,
            EncodeOptions::WebP(_) => Format::WebP,
            EncodeOptions::Gif(_) => Format::Gif,
        }
    }

    /// The same options with `threads` threads for the encoders that use them (JPEG, TIFF, WebP, and GIF's
    /// quantizing; the others are unchanged). The bytes written are the same with any count; 0 is one per core.
    ///
    /// ```
    /// use brightkiln::imaging::{jpeg, EncodeOptions};
    /// let o = EncodeOptions::Jpeg(jpeg::EncodeOptions::default()).with_threads(4);
    /// assert!(matches!(&o, EncodeOptions::Jpeg(j) if j.threads == 4));
    /// assert_eq!(EncodeOptions::Qoi.with_threads(4), EncodeOptions::Qoi);
    /// ```
    pub fn with_threads(&self, threads: usize) -> EncodeOptions {
        let mut o = self.clone();
        match &mut o {
            EncodeOptions::Jpeg(j) => j.threads = threads,
            EncodeOptions::Tiff(t) => t.threads = threads,
            EncodeOptions::WebP(w) => w.threads = threads,
            EncodeOptions::Gif(g) => g.quantize.threads = threads,
            _ => {}
        }
        o
    }

    /// The default options for a format.
    pub fn for_format(f: Format) -> Result<EncodeOptions, ImagingError> {
        Ok(match f {
            Format::Pnm => EncodeOptions::Pnm,
            Format::Png => EncodeOptions::Png(png::EncodeOptions::default()),
            Format::Jpeg => EncodeOptions::Jpeg(jpeg::EncodeOptions::default()),
            Format::Bmp => EncodeOptions::Bmp(bmp::EncodeOptions::default()),
            Format::Qoi => EncodeOptions::Qoi,
            Format::Tiff => EncodeOptions::Tiff(tiff::EncodeOptions::default()),
            Format::WebP => EncodeOptions::WebP(webp::EncodeOptions::default()),
            Format::Gif => EncodeOptions::Gif(gif::EncodeOptions::default()),
            Format::Psd => {
                return Err(ImagingError::invalid(
                    "PSD files are not written as images (a document is: imaging::doc, Document::to_psd)",
                ))
            }
        })
    }

    /// The default options for the format a path's extension names (`.pfm` gives [`EncodeOptions::Pfm`]).
    pub fn for_path(path: impl AsRef<Path>) -> Result<EncodeOptions, ImagingError> {
        let path = path.as_ref();
        if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pfm")) {
            return Ok(EncodeOptions::Pfm);
        }
        match Format::from_path(path) {
            Some(f) => EncodeOptions::for_format(f),
            None => Err(ImagingError::invalid(format!("no image format for the name {}", path.display()))),
        }
    }
}

/// Writes an image file in memory. Metadata is written where the format can hold it (PNG: all of it; JPEG: the
/// density, EXIF with the orientation, XMP, the ICC profile, comments and kept application segments; TIFF: the
/// ICC profile, XMP, density, orientation, text, date and EXIF, see [`tiff`]; BMP: the density, ICC profile and sRGB
/// intent; GIF: comments, the ICC profile, XMP and the pixel aspect ratio; PNM and QOI: none).
pub fn encode(r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    match opts {
        EncodeOptions::Pnm => pnm::encode(r),
        EncodeOptions::Pfm => pnm::encode_pfm(r),
        EncodeOptions::Png(o) => png::encode_with(r, meta, o),
        EncodeOptions::Jpeg(o) => jpeg::encode(r, meta, o),
        EncodeOptions::Bmp(o) => bmp::encode_with(r, meta, o),
        EncodeOptions::Qoi => qoi::encode(r),
        EncodeOptions::Tiff(o) => tiff::encode(r, meta, o),
        EncodeOptions::WebP(o) => webp::encode(r, meta, o),
        EncodeOptions::Gif(o) => gif::encode(r, meta, o),
    }
}

/// Writes an animation file in memory. GIF, PNG and WebP hold animations (see [`gif::encode_animated`],
/// [`png::encode_animated`] and [`webp::encode_animated`]); in other formats an animation of one frame is written
/// as its composed canvas (with [`AnimatedRaster::meta`]), and longer ones are refused ([`Format::can_animate`]
/// says which formats hold them).
///
/// ```
/// use brightkiln::imaging::{self, AnimFrame, AnimatedRaster, Delay, EncodeOptions, OpenOptions, PixelFormat, Raster};
///
/// let mut anim = AnimatedRaster::new(2, 2);
/// for v in [0.0, 1.0] {
///     let mut f = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
///     f.fill([v, 0.0, 0.0, 1.0]);
///     anim.frames.push(AnimFrame::new(f, Delay::from_ms(100)));
/// }
/// let gif = imaging::encode_animated(&anim, &EncodeOptions::Gif(Default::default())).unwrap();
/// assert_eq!(imaging::decode_animated(&gif, &OpenOptions::default()).unwrap().animation.frames.len(), 2);
/// let e = imaging::encode_animated(&anim, &EncodeOptions::Qoi).unwrap_err();
/// assert_eq!(e.message, "QOI files cannot hold animations");
/// ```
pub fn encode_animated(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    match opts {
        EncodeOptions::Gif(o) => return gif::encode_animated(anim, o),
        EncodeOptions::Png(o) => return png::encode_animated(anim, o),
        EncodeOptions::WebP(o) => return webp::encode_animated(anim, o),
        _ => {}
    }
    anim.validate()?;
    if anim.frames.len() > 1 {
        let f = opts.format();
        return Err(ImagingError::invalid(format!("{} files cannot hold animations", f.name())));
    }
    let f = &anim.frames[0];
    if f.x == 0 && f.y == 0 && f.raster.width() == anim.width && f.raster.height() == anim.height {
        return encode(&f.raster, &anim.meta, opts);
    }
    let canvas = anim.compose_frame(0, &Default::default())?;
    encode(&canvas, &anim.meta, opts)
}

/// Writes an animation file to disk (see [`encode_animated`]; written beside its final name and then renamed, as
/// [`save`] does).
pub fn save_animated(path: impl AsRef<Path>, anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<(), ImagingError> {
    let bytes = encode_animated(anim, opts)?;
    write_file(path.as_ref(), &bytes)
}

/// Writes an image file to disk. The file is written beside its final name and then renamed onto it, so a failure
/// never leaves a partly written file; an existing file of that name is replaced.
///
/// ```
/// use brightkiln::imaging::{self, EncodeOptions, OpenOptions, PixelFormat, Raster};
///
/// let dir = std::env::temp_dir().join(format!("bk_save_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// let path = dir.join("tiny.bmp");
/// let img = Raster::new(3, 2, PixelFormat::RGB8).unwrap();
/// imaging::save(&path, &img, &Default::default(), &EncodeOptions::for_path(&path).unwrap()).unwrap();
/// assert_eq!(imaging::open(&path, &OpenOptions::default()).unwrap().raster, img);
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn save(path: impl AsRef<Path>, r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<(), ImagingError> {
    let bytes = encode(r, meta, opts)?;
    write_file(path.as_ref(), &bytes)
}

/// Writes `bytes` to the file at `path` as every brightkiln writer does: into a temporary file beside it, then
/// renamed onto it, so a reader never sees half a file and a failed write leaves the old file as it was.
///
/// ```
/// use brightkiln::imaging;
/// let dir = std::env::temp_dir().join(format!("bk_write_atomic_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// let path = dir.join("notes.txt");
/// imaging::write_atomic(&path, b"first").unwrap();
/// imaging::write_atomic(&path, b"second").unwrap();
/// assert_eq!(std::fs::read(&path).unwrap(), b"second");
/// assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn write_atomic(path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), ImagingError> {
    write_file(path.as_ref(), bytes)
}

/// Writes `bytes` to `path` through a temporary file in the same folder ([`write_atomic`]).
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), ImagingError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().ok_or_else(|| ImagingError::invalid(format!("{} has no file name", path.display())))?;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".bk-{}-{n}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp).map_err(|e| io_error(&tmp, "cannot create", e))?;
        f.write_all(bytes).map_err(|e| io_error(&tmp, "cannot write", e))?;
        f.sync_all().map_err(|e| io_error(&tmp, "cannot write", e))?;
        drop(f);
        std::fs::rename(&tmp, path).map_err(|e| io_error(path, "cannot replace", e))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
