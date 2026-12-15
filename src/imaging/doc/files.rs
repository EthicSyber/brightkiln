//! A document's files: the native `.bkimage` format, importing any image file as a document, and exporting a
//! document flattened or layer by layer through the codecs.

use super::{bkimage, color, ora, psd, Content, Document, Layer, LayerId, Rect64, RenderOptions};
use crate::compress::zip::ZipLimits;
use crate::imaging::color::{Profile, Transform};
use crate::imaging::composite::{composite, BlendMode, Composite};
use crate::imaging::file::{read_file, write_file};
use crate::imaging::{
    self, tiff, ComposeOptions, Delay, Depth, EncodeOptions, Format, ImageMeta, ImagingError, Mode, OpenOptions,
    PixelFormat, Raster,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// What a `.bkimage` file holds besides the document: its preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    /// No preview.
    None,
    /// The flattened document shrunk (never grown) to fit this many pixels on its longest side (the default:
    /// 256), averaging the pixels each one covers.
    Thumbnail(u32),
    /// The flattened document at full size.
    Full,
}

impl Default for Preview {
    fn default() -> Self {
        Preview::Thumbnail(256)
    }
}

/// How [`Document::to_bkimage`] and [`Document::save`] write a `.bkimage` file. The bytes do not depend on the
/// thread count.
#[derive(Clone, Debug)]
pub struct SaveOptions {
    /// The flattened 8-bit PNG kept at the file's start for browsers and other programs (default a 256-pixel
    /// thumbnail).
    pub preview: Preview,
    /// The DEFLATE level of the tiles, 0 (stored) to 9 (smallest; default 6).
    pub level: u8,
    /// Threads (0, the default: one per core).
    pub threads: usize,
    /// Checked between tiles: once set, writing stops with [`ErrorKind::Cancelled`](crate::imaging::ErrorKind).
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for SaveOptions {
    fn default() -> Self {
        SaveOptions { preview: Preview::default(), level: 6, threads: 0, cancel: None }
    }
}

/// How [`load`] and [`open`] read a document.
#[derive(Clone, Debug)]
pub struct LoadOptions {
    /// For image files, the codecs' options; for `.bkimage` files, its limits (`max_width`, `max_height` and
    /// `max_pixels` for the canvas and every raster, `max_chunk` for every chunk, `max_metadata` for the manifest
    /// and for the metadata's bytes), `strict` (unknown optional chunks and data after the end are errors, not
    /// warnings), `allow_partial` (a damaged tile or a file cut short gives the tiles it holds, the rest clear,
    /// with a warning), `max_file_bytes` and `threads`.
    pub open: OpenOptions,
    /// The most layers a `.bkimage`, OpenRaster or PSD file may hold, groups and the layers in them all counted
    /// (default 65 536; a PSD file's records, the ends of groups included).
    pub max_layers: usize,
    /// The most bytes of pixels and masks a document may hold once read (default 4 GiB).
    pub max_document_bytes: u64,
    /// Importing: an animation's frames or a TIFF file's pages become one layer each (default `true`); `false`
    /// reads only the first frame or page ([`OpenOptions::page`] picks another page).
    pub frames_as_layers: bool,
    /// The limits of an OpenRaster file's zip archive (default [`ZipLimits::default`]).
    pub zip: ZipLimits,
    /// Checked between tiles and frames: once set, reading stops with
    /// [`ErrorKind::Cancelled`](crate::imaging::ErrorKind).
    pub cancel: Option<Arc<AtomicBool>>,
    /// Converts the document to this colour profile once read ([`Document::convert_profile`]; each page of a
    /// TIFF file from its own profile), default none: the document keeps the file's profile (0.34). Either
    /// way a grey profile becomes an RGB profile of its curve, and a profile brightkiln does not apply is kept as
    /// it is, with a warning when an image is imported or a conversion was asked for.
    pub profile: Option<Profile>,
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions {
            open: OpenOptions::default(),
            max_layers: 1 << 16,
            max_document_bytes: 4 << 30,
            frames_as_layers: true,
            zip: ZipLimits::default(),
            cancel: None,
            profile: None,
        }
    }
}

/// Which kind of file a document came from.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocFormat {
    /// brightkiln's own `.bkimage`.
    BkImage,
    /// An OpenRaster file (`.ora`).
    OpenRaster,
    /// A Photoshop file (`.psd`, or `.psb`).
    Psd,
    /// An image file of one of the codecs, imported.
    Image(Format),
}

impl DocFormat {
    /// The format's name (`brightkiln image`, or the codec's: `PNG`, ...).
    pub fn name(self) -> &'static str {
        match self {
            DocFormat::BkImage => "brightkiln image",
            DocFormat::OpenRaster => "OpenRaster",
            DocFormat::Psd => "PSD",
            DocFormat::Image(f) => f.name(),
        }
    }
}

/// A document read by [`load`] or [`open`].
#[derive(Clone, Debug)]
pub struct Loaded {
    /// The document.
    pub document: Document,
    /// What it was read from.
    pub format: DocFormat,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// Reads a document from a file in memory, its kind found from its content: a `.bkimage` file is read whole (it
/// gives back the document that was saved, equal to it); an OpenRaster file (a zip archive whose `mimetype` entry
/// is `image/openraster`) gives its layers (see `docs/editor.md`, "OpenRaster"); a PSD or PSB file gives its layers
/// (see `docs/editor.md`, "PSD"); an image file of any codec is imported (see [`Document::import`]).
///
/// ```
/// use brightkiln::imaging::doc::{self, DocFormat, Document, Layer};
/// use brightkiln::imaging::{self, Depth, EncodeOptions, Format, PixelFormat, Raster};
///
/// let mut d = Document::new(3, 2, Depth::U8).unwrap();
/// d.push(Layer::pixels("dot", Raster::new(1, 1, PixelFormat::RGBA8).unwrap())).unwrap();
/// let file = d.to_bkimage(&Default::default()).unwrap();
/// let back = doc::load(&file, &Default::default()).unwrap();
/// assert_eq!((back.document == d, back.format), (true, DocFormat::BkImage));
///
/// let qoi = imaging::encode(&Raster::new(3, 2, PixelFormat::RGB8).unwrap(), &Default::default(), &EncodeOptions::Qoi);
/// let back = doc::load(&qoi.unwrap(), &Default::default()).unwrap();
/// assert_eq!((back.document.layers().len(), back.format), (1, DocFormat::Image(Format::Qoi)));
/// ```
pub fn load(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
    let mut l = if bytes.starts_with(&bkimage::SIGNATURE) {
        let (document, warnings) = bkimage::read(bytes, o)?;
        Loaded { document, format: DocFormat::BkImage, warnings }
    } else if ora::detect(bytes, o)? {
        ora::load(bytes, o)?
    } else if Format::detect(bytes) == Some(Format::Psd) {
        psd::load(bytes, o)?
    } else if Format::detect(bytes).is_none() {
        return Err(ImagingError::format("not a .bkimage file or an image file of a known format").at(0));
    } else {
        return Document::import(bytes, o);
    };
    settle_profile(&mut l, o, true, o.profile.is_some())?;
    Ok(l)
}

/// The profile step of loading: a grey profile becomes an RGB one of its curve, a profile that cannot be applied
/// is kept (with a warning when `warn`: images imported, or a conversion asked for), and with
/// [`LoadOptions::profile`] (and `convert`) the document is converted.
fn settle_profile(l: &mut Loaded, o: &LoadOptions, convert: bool, warn: bool) -> Result<(), ImagingError> {
    let d = &mut l.document;
    match Profile::from_meta(&d.meta) {
        Err(e) => {
            if warn {
                let msg = format!("the colour profile is kept as it is but cannot be applied ({})", e.message);
                l.warnings.push(ImagingError::new(imaging::ErrorKind::Format, msg));
            }
            return Ok(());
        }
        Ok(Some(p)) if p.is_grey() => d.assign_profile(Some(&p))?,
        _ => {}
    }
    if let (true, Some(to)) = (convert, &o.profile) {
        d.convert_profile(to, o.open.threads)?;
    }
    Ok(())
}

/// Reads a document from disk (see [`load`]; the kind comes from the content, not the name).
pub fn open(path: impl AsRef<Path>, o: &LoadOptions) -> Result<Loaded, ImagingError> {
    load(&read_file(path.as_ref(), &o.open)?, o)
}

/// Reads only the preview of a `.bkimage` file (8-bit RGBA; `None` when it was saved without one). Only the
/// chunk framing, the header and the preview are read, so this is quick on large files.
pub fn read_preview(bytes: &[u8], o: &OpenOptions) -> Result<Option<Raster>, ImagingError> {
    bkimage::read_preview(bytes, o)
}

/// How [`Document::export`] writes the flattened document.
#[derive(Clone, Debug)]
pub struct ExportOptions {
    /// The format and its options (default PNG). Metadata goes where the format can hold it, as
    /// [`imaging::encode`] writes it.
    pub encode: EncodeOptions,
    /// An 8-bit sRGB colour to flatten the image onto, leaving no transparency (default none). With none,
    /// formats that hold alpha keep it, JPEG fills it as its [`alpha`](crate::imaging::jpeg::EncodeOptions::alpha)
    /// option says (white by default) and PFM, which has no alpha, is flattened onto white.
    pub background: Option<[u8; 3]>,
    /// Threads (0, the default: one per core). The bytes do not depend on it.
    pub threads: usize,
    /// Checked while drawing and between layers: once set, exporting stops with
    /// [`ErrorKind::Cancelled`](crate::imaging::ErrorKind).
    pub cancel: Option<Arc<AtomicBool>>,
    /// Converts the flattened image (after the background) from the working profile to this one, and embeds it
    /// in place of the document's own (0.34; default none: the document's colours and profile as they are).
    /// Errors when the working profile cannot be applied.
    pub profile: Option<Profile>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            encode: EncodeOptions::Png(Default::default()),
            background: None,
            threads: 0,
            cancel: None,
            profile: None,
        }
    }
}

/// How [`Document::export_layers`] writes each layer to its own file.
#[derive(Clone, Debug)]
pub struct LayerExportOptions {
    /// The format and its options (default PNG).
    pub encode: EncodeOptions,
    /// As [`ExportOptions::background`].
    pub background: Option<[u8; 3]>,
    /// The file names: text with the fields `{index}` (the file's place in the export, from 1), `{index:N}` (the
    /// same zero-padded to N digits, 1 to 20), `{name}` (the layer's name made safe for file names) and `{id}`
    /// (the layer's id); `{{` and `}}` give braces. The format's extension is added. Default `{index:3}-{name}`.
    pub names: String,
    /// `false` (the default): every file is the canvas's size, the layer where it lies on the canvas. `true`:
    /// each file is the layer's own rectangle (a group's: its layers' bounding box, the canvas when it holds an
    /// adjustment), parts outside the canvas included; empty groups are left out.
    pub trim: bool,
    /// `false` (the default): groups are not written, the layers in them are. `true`: each group of the
    /// document's own stack is written as one file (drawn alone, isolated), and the layers in it are not.
    pub groups: bool,
    /// Write hidden layers too (default `true`); `false` leaves out hidden layers and everything in hidden groups.
    pub hidden: bool,
    /// Threads (0, the default: one per core). The bytes do not depend on it.
    pub threads: usize,
    /// As [`ExportOptions::cancel`].
    pub cancel: Option<Arc<AtomicBool>>,
    /// As [`ExportOptions::profile`].
    pub profile: Option<Profile>,
}

impl Default for LayerExportOptions {
    fn default() -> Self {
        LayerExportOptions {
            encode: EncodeOptions::Png(Default::default()),
            background: None,
            names: "{index:3}-{name}".to_string(),
            trim: false,
            groups: false,
            hidden: true,
            threads: 0,
            cancel: None,
            profile: None,
        }
    }
}

/// One file of [`Document::export_layers`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedLayer {
    /// The layer (or group) written.
    pub id: LayerId,
    /// The file name, extension included (unique in the export, even ignoring case).
    pub name: String,
    /// The file.
    pub data: Vec<u8>,
}

impl Document {
    /// The document as a `.bkimage` file: every layer, group, mask, adjustment step, id and the metadata, read back
    /// equal by [`load`] (see `docs/editor.md` for the layout).
    ///
    /// ```
    /// use brightkiln::imaging::doc::{self, Document, Layer, Preview, SaveOptions};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(300, 200, Depth::U16).unwrap();
    /// let mut px = Raster::new(40, 30, PixelFormat::RGBA16).unwrap();
    /// px.fill([0.2, 0.4, 0.6, 1.0]);
    /// let id = d.push(Layer::pixels_at("box", px, 10, 20)).unwrap();
    /// d.edit(id, |l| l.opacity = 0.5).unwrap();
    /// let file = d.to_bkimage(&SaveOptions { preview: Preview::None, ..Default::default() }).unwrap();
    /// assert_eq!(doc::load(&file, &Default::default()).unwrap().document, d);
    /// assert!(doc::read_preview(&file, &Default::default()).unwrap().is_none());
    /// ```
    pub fn to_bkimage(&self, o: &SaveOptions) -> Result<Vec<u8>, ImagingError> {
        bkimage::write(self, o)
    }

    /// Writes the document to disk as a `.bkimage` file (whatever the name; `.bkimage` is the usual extension),
    /// written beside its final name and then renamed onto it, so a failure never leaves a partly written file.
    pub fn save(&self, path: impl AsRef<Path>, o: &SaveOptions) -> Result<(), ImagingError> {
        let bytes = self.to_bkimage(o)?;
        write_file(path.as_ref(), &bytes)
    }

    /// A document of one layer named `Background` holding `raster` (converted to the working format: 8 bits for
    /// rasters of 8 bits or fewer, else 16 bits; float samples are clamped), with `meta`.
    pub fn from_image(raster: &Raster, meta: ImageMeta) -> Result<Document, ImagingError> {
        let mut d = Document::new(raster.width(), raster.height(), depth_for(raster.format()))?;
        d.meta = meta;
        d.push(Layer::pixels("Background", raster.clone()))?;
        Ok(d)
    }

    /// Imports an image file of any codec as a document, its metadata kept (and turned upright, unless
    /// [`OpenOptions::apply_orientation`] is off). A still image becomes one layer, `Background`; with
    /// [`LoadOptions::frames_as_layers`], an animation (GIF, APNG, WebP) gives one layer per frame, each the
    /// whole canvas as composed at that frame (`Frame 1 (100 ms)`, ...), and a TIFF file of several pages one
    /// layer per page at the top-left corner of page 0's canvas (`Page 1`, ...). Frames and pages go from the
    /// bottom up; only the first is visible, so the document flattens to the first frame or page. The document
    /// is 16 bits deep when any frame or page is deeper than 8 bits.
    pub fn import(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
        let mut oo = o.open;
        let check = || {
            if o.cancel.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                Err(ImagingError::cancelled())
            } else {
                Ok(())
            }
        };
        let probe = imaging::probe(bytes).ok();
        if o.frames_as_layers {
            if probe.as_ref().is_some_and(|p| p.animated) {
                let a = imaging::decode_animated(bytes, &oo)?;
                let anim = &a.animation;
                if anim.frames.len() > 1 {
                    let wide = anim.frames.iter().any(|f| f.raster.format().depth != Depth::U8);
                    let depth = if wide { Depth::U16 } else { Depth::U8 };
                    let mut d = Document::new(anim.width, anim.height, depth)?;
                    d.meta = anim.meta.clone();
                    let co = ComposeOptions { format: d.format(), ..ComposeOptions::default() };
                    let per = d.byte_size_of(anim.width, anim.height);
                    for (i, c) in anim.canvases(&co)?.enumerate() {
                        check()?;
                        if per.saturating_mul(i as u64 + 1) > o.max_document_bytes {
                            return Err(ImagingError::limit("the document's pixels are more than the limits allow"));
                        }
                        let mut l = Layer::pixels(&frame_name(i, anim.frames[i].delay), c?);
                        l.visible = i == 0;
                        d.push(l)?;
                    }
                    let mut l = Loaded { document: d, format: DocFormat::Image(a.format), warnings: a.warnings };
                    settle_profile(&mut l, o, true, true)?;
                    return Ok(l);
                }
            }
            if probe.as_ref().is_some_and(|p| p.format == Format::Tiff) {
                let pages = tiff::pages(bytes)?;
                if pages.len() > 1 {
                    let mut opened = Vec::with_capacity(pages.len().min(1 << 12));
                    let mut warnings = Vec::new();
                    let mut total = 0u64;
                    for i in 0..pages.len() {
                        check()?;
                        oo.page = i;
                        let p = imaging::decode(bytes, &oo)?;
                        total = total.saturating_add(p.raster.width() as u64 * p.raster.height() as u64 * 8);
                        if total > o.max_document_bytes {
                            return Err(ImagingError::limit("the document's pixels are more than the limits allow"));
                        }
                        warnings.extend(p.warnings.iter().cloned());
                        opened.push(p);
                    }
                    let depth = if opened.iter().any(|p| depth_for(p.raster.format()) == Depth::U16) {
                        Depth::U16
                    } else {
                        Depth::U8
                    };
                    let first = &opened[0];
                    let mut d = Document::new(first.raster.width(), first.raster.height(), depth)?;
                    d.meta = first.meta.clone();
                    let mut converted = o.profile.is_some();
                    for (i, p) in opened.iter().enumerate() {
                        let mut raster = p.raster.clone();
                        if let Some(to) = &o.profile {
                            match color::convert_image(&raster, &p.meta, to, o.open.threads) {
                                Some(r) => raster = r,
                                None => converted = false,
                            }
                        } else if p.meta.icc != first.meta.icc {
                            let msg = format!("page {} has another colour profile than page 1, whose is kept", i + 1);
                            warnings.push(ImagingError::new(imaging::ErrorKind::Format, msg));
                        }
                        let mut l = Layer::pixels(&format!("Page {}", i + 1), raster);
                        l.visible = i == 0;
                        d.push(l)?;
                    }
                    if let (true, Some(to)) = (converted, &o.profile) {
                        d.assign_profile(Some(to))?;
                    }
                    let mut l = Loaded { document: d, format: DocFormat::Image(Format::Tiff), warnings };
                    settle_profile(&mut l, o, false, true)?;
                    return Ok(l);
                }
            }
        }
        let p = imaging::decode(bytes, &oo)?;
        let mut warnings = p.warnings;
        if p.raster.format().depth == Depth::F32 {
            warnings.push(ImagingError::new(
                imaging::ErrorKind::Format,
                "float samples were clamped to 0..1 and stored in 16 bits",
            ));
        }
        let d = Document::from_image(&p.raster, p.meta)?;
        let mut l = Loaded { document: d, format: DocFormat::Image(p.format), warnings };
        settle_profile(&mut l, o, true, true)?;
        Ok(l)
    }

    /// The transform an export's `profile` asks for (none when it asks for none).
    fn export_profile(&self, to: Option<&Profile>) -> Result<Option<Transform>, ImagingError> {
        let Some(to) = to else { return Ok(None) };
        let to = if to.is_grey() { color::rgb_of_grey(to)? } else { to.clone() };
        Transform::new(&self.profile()?, &to).map(Some)
    }

    /// The bytes of pixels of a raster this size in the working format.
    fn byte_size_of(&self, w: u32, h: u32) -> u64 {
        w as u64 * h as u64 * self.format().bytes_per_pixel() as u64
    }

    /// The document flattened and written through a codec.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, ExportOptions, Layer};
    /// use brightkiln::imaging::{self, Depth, EncodeOptions, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(2, 1, Depth::U8).unwrap();
    /// d.push(Layer::pixels("half", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 255, 128]).unwrap())).unwrap();
    /// let o = ExportOptions { encode: EncodeOptions::Qoi, background: Some([255, 255, 255]), ..Default::default() };
    /// let back = imaging::decode(&d.export(&o).unwrap(), &Default::default()).unwrap().raster;
    /// assert_eq!(back.to_bytes(), [127, 127, 255, 255, 255, 255, 255, 255]);
    /// ```
    pub fn export(&self, o: &ExportOptions) -> Result<Vec<u8>, ImagingError> {
        let ro = RenderOptions { threads: o.threads, cancel: o.cancel.clone() };
        let flat = self.flatten(&ro)?;
        let to = self.export_profile(o.profile.as_ref())?;
        encode_flat(&flat, &self.meta, &o.encode, o.background, o.threads, to.as_ref())
    }

    /// Writes [`Document::export`]'s file to disk (beside its final name, then renamed onto it).
    pub fn export_to(&self, path: impl AsRef<Path>, o: &ExportOptions) -> Result<(), ImagingError> {
        let bytes = self.export(o)?;
        write_file(path.as_ref(), &bytes)
    }

    /// Writes each layer to its own file, in the order of [`Document::ids`] (each stack from the bottom up). Each
    /// is drawn alone onto a clear canvas: visible, with its opacity and mask, but normal and not clipped;
    /// adjustment layers are left out (they draw nothing alone). Every file gets the document's metadata.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, Layer, LayerExportOptions};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(8, 8, Depth::U8).unwrap();
    /// d.push(Layer::pixels("Sky", Raster::new(8, 8, PixelFormat::RGBA8).unwrap())).unwrap();
    /// d.push(Layer::pixels_at("sky", Raster::new(2, 2, PixelFormat::RGBA8).unwrap(), 3, 3)).unwrap();
    /// let o = LayerExportOptions { names: "{name}".into(), trim: true, ..Default::default() };
    /// let files = d.export_layers(&o).unwrap();
    /// let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    /// assert_eq!(names, ["Sky.png", "sky-2.png"]); // never two names differing only in case
    /// ```
    pub fn export_layers(&self, o: &LayerExportOptions) -> Result<Vec<ExportedLayer>, ImagingError> {
        let parts = parse_template(&o.names).map_err(ImagingError::invalid)?;
        let to = self.export_profile(o.profile.as_ref())?;
        let mut picked = Vec::new();
        pick(&self.layers, o, &mut picked);
        let ext = match &o.encode {
            EncodeOptions::Pfm => "pfm",
            e => e.format().extension(),
        };
        let ro = RenderOptions { threads: o.threads, cancel: o.cancel.clone() };
        let mut taken: Vec<String> = Vec::new();
        let mut out = Vec::with_capacity(picked.len());
        let mut index = 0usize;
        for l in picked {
            let Some(flat) = self.alone(l, o.trim, &ro)? else { continue };
            index += 1;
            let stem = fill(&parts, index, &l.name, l.id.0);
            let name = unique(&stem, ext, &mut taken);
            let data = encode_flat(&flat, &self.meta, &o.encode, o.background, o.threads, to.as_ref())?;
            out.push(ExportedLayer { id: l.id, name, data });
        }
        Ok(out)
    }

    /// Writes [`Document::export_layers`]'s files into the folder `dir` (made if missing; files of the same names
    /// are replaced) and gives their paths.
    pub fn export_layers_to(
        &self,
        dir: impl AsRef<Path>,
        o: &LayerExportOptions,
    ) -> Result<Vec<PathBuf>, ImagingError> {
        Ok(self.export_layers_written(dir.as_ref(), o)?.into_iter().map(|(_, p)| p).collect())
    }

    /// [`Document::export_layers_to`] giving each file (its bytes dropped once written) with its path, for C's
    /// ids.
    pub(crate) fn export_layers_written(
        &self,
        dir: &Path,
        o: &LayerExportOptions,
    ) -> Result<Vec<(ExportedLayer, PathBuf)>, ImagingError> {
        std::fs::create_dir_all(dir)
            .map_err(|e| ImagingError::new(imaging::ErrorKind::Io, format!("cannot make {}: {e}", dir.display())))?;
        let files = self.export_layers(o)?;
        let mut out = Vec::with_capacity(files.len());
        for mut f in files {
            let p = dir.join(&f.name);
            write_file(&p, &f.data)?;
            f.data = Vec::new();
            out.push((f, p));
        }
        Ok(out)
    }

    /// A layer drawn alone (see [`Document::export_layers`]): `None` when trimmed to nothing.
    fn alone(&self, l: &Layer, trim: bool, ro: &RenderOptions) -> Result<Option<Raster>, ImagingError> {
        let mut c = l.clone();
        c.visible = true;
        c.clip = false;
        c.blend = BlendMode::Normal;
        if let Content::Group { pass_through, .. } = &mut c.content {
            *pass_through = false;
        }
        let (w, h) = if trim {
            let r = l.extent().unwrap_or(Rect64::new(0, 0, self.w as i64, self.h as i64));
            if r.is_empty() {
                return Ok(None);
            }
            shift(&mut c, -r.x0, -r.y0)?;
            let side = |v: i64| u32::try_from(v).map_err(|_| ImagingError::limit("the layer is too large"));
            (side(r.x1 - r.x0)?, side(r.y1 - r.y0)?)
        } else {
            (self.w, self.h)
        };
        let mut d = Document::new(w, h, self.depth)?;
        d.push(c)?;
        Ok(Some(d.flatten(ro)?))
    }
}

/// Moves a layer and everything in it by `(dx, dy)`.
fn shift(l: &mut Layer, dx: i64, dy: i64) -> Result<(), ImagingError> {
    let mv = |v: &mut i32, d: i64| -> Result<(), ImagingError> {
        *v = i32::try_from(*v as i64 + d).map_err(|_| ImagingError::limit("the layer lies too far out"))?;
        Ok(())
    };
    if let Some(m) = &mut l.mask {
        mv(&mut m.x, dx)?;
        mv(&mut m.y, dy)?;
    }
    match &mut l.content {
        Content::Pixels { x, y, .. } => {
            mv(x, dx)?;
            mv(y, dy)?;
        }
        Content::Group { children, .. } => {
            for c in children {
                shift(c, dx, dy)?;
            }
        }
        Content::Adjustment(_) => {}
        Content::Text(t) => t.map(&crate::imaging::resample::Affine::translate(dx as f64, dy as f64)),
    }
    Ok(())
}

/// The layers to export, in order.
fn pick<'d>(s: &'d [Layer], o: &LayerExportOptions, out: &mut Vec<&'d Layer>) {
    for l in s {
        if !l.visible && !o.hidden {
            continue;
        }
        match &l.content {
            Content::Pixels { .. } | Content::Text(_) => out.push(l),
            Content::Group { children, .. } => {
                if o.groups {
                    out.push(l);
                } else {
                    pick(children, o, out);
                }
            }
            Content::Adjustment(_) => {}
        }
    }
}

/// A raster flattened onto a background when asked (or for PFM), then encoded.
fn encode_flat(
    flat: &Raster,
    meta: &ImageMeta,
    enc: &EncodeOptions,
    background: Option<[u8; 3]>,
    threads: usize,
    to: Option<&Transform>,
) -> Result<Vec<u8>, ImagingError> {
    let bg = match (background, enc) {
        (Some(c), _) => Some(c),
        (None, EncodeOptions::Pfm) => Some([255, 255, 255]),
        _ => None,
    };
    let flat = match bg {
        Some(c) => onto(flat, c)?,
        None => flat.clone(),
    };
    if let Some(t) = to {
        let mut m = meta.clone();
        color::tag(&mut m, Some(t.destination()));
        return imaging::encode(&t.apply(&flat, &imaging::Runner::new(threads))?, &m, &enc.with_threads(threads));
    }
    imaging::encode(&flat, meta, &enc.with_threads(threads))
}

/// `r` composited onto an opaque colour.
fn onto(r: &Raster, c: [u8; 3]) -> Result<Raster, ImagingError> {
    let mut b = Raster::new(r.width(), r.height(), r.format())?;
    b.fill([c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]);
    composite(&b, r, &Composite::default())
}

/// The working depth for a raster: 8 bits for 8 or fewer, else 16.
fn depth_for(f: PixelFormat) -> Depth {
    match f.depth {
        Depth::U8 => Depth::U8,
        _ if f.mode == Mode::Indexed => Depth::U8,
        _ => Depth::U16,
    }
}

/// `Frame 3 (40 ms)`: the delay in whole milliseconds, rounded.
fn frame_name(i: usize, d: Delay) -> String {
    let den = if d.den == 0 { 100 } else { d.den } as u64;
    let ms = (d.num as u64 * 1000 + den / 2) / den;
    format!("Frame {} ({ms} ms)", i + 1)
}

// ------------------------------------------------------------------ file names

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Lit(String),
    Index(usize),
    Name,
    Id,
}

/// Checks a layer file name template (the message names the problem and its column, counted in characters from 1).
pub(crate) fn check_template(t: &str) -> Result<(), String> {
    parse_template(t).map(|_| ())
}

fn parse_template(t: &str) -> Result<Vec<Part>, String> {
    let cs: Vec<char> = t.chars().collect();
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        match c {
            '{' if cs.get(i + 1) == Some(&'{') => {
                lit.push('{');
                i += 2;
            }
            '}' if cs.get(i + 1) == Some(&'}') => {
                lit.push('}');
                i += 2;
            }
            '{' => {
                let Some(end) = cs[i..].iter().position(|&c| c == '}') else {
                    return Err(format!("column {}: a field is not closed with }}", i + 1));
                };
                let field: String = cs[i + 1..i + end].iter().collect();
                let part = match field.as_str() {
                    "index" => Part::Index(0),
                    "name" => Part::Name,
                    "id" => Part::Id,
                    f => match f.strip_prefix("index:").and_then(|n| n.parse::<usize>().ok()) {
                        Some(n) if (1..=20).contains(&n) => Part::Index(n),
                        _ => {
                            return Err(format!(
                                "column {}: unknown field {{{f}}} (known: {{index}}, {{index:N}} with N from 1 to 20, \
                                 {{name}}, {{id}})",
                                i + 1
                            ))
                        }
                    },
                };
                if !lit.is_empty() {
                    out.push(Part::Lit(std::mem::take(&mut lit)));
                }
                out.push(part);
                i += end + 1;
            }
            '}' => return Err(format!("column {}: a }} with no field (write }}}} for a brace)", i + 1)),
            '/' | '\\' | '\0' => {
                return Err(format!("column {}: a file name holds no {c:?} (the files go into one folder)", i + 1))
            }
            c => {
                lit.push(c);
                i += 1;
            }
        }
    }
    if !lit.is_empty() {
        out.push(Part::Lit(lit));
    }
    if out.is_empty() {
        return Err("the template is empty".to_string());
    }
    Ok(out)
}

fn fill(parts: &[Part], index: usize, name: &str, id: u64) -> String {
    let mut s = String::new();
    for p in parts {
        match p {
            Part::Lit(l) => s.push_str(l),
            Part::Index(0) => s.push_str(&index.to_string()),
            Part::Index(n) => s.push_str(&format!("{index:0n$}", n = *n)),
            Part::Name => s.push_str(&safe(name)),
            Part::Id => s.push_str(&id.to_string()),
        }
    }
    safe(&s)
}

/// A name with the characters file systems refuse (`/ \ : * ? " < > |` and control characters) turned into `_`,
/// spaces and dots trimmed from its ends, at most 120 characters, and `layer` when nothing is left. Names
/// Windows keeps for devices (`CON`, `NUL`, `COM1`, ...) get a `_` in front.
fn safe(n: &str) -> String {
    let s: String =
        n.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).take(120).collect();
    let s = s.trim_matches(|c| c == ' ' || c == '.').to_string();
    if s.is_empty() {
        return "layer".to_string();
    }
    let up = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (up.len() == 4
            && (up.starts_with("COM") || up.starts_with("LPT"))
            && up.as_bytes()[3].is_ascii_digit()
            && up.as_bytes()[3] != b'0');
    if reserved {
        format!("_{s}")
    } else {
        s
    }
}

/// `stem.ext`, or `stem-2.ext`, `stem-3.ext`, ... when a name already taken differs from it only in case.
fn unique(stem: &str, ext: &str, taken: &mut Vec<String>) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
        let folded = name.to_lowercase();
        if !taken.contains(&folded) {
            taken.push(folded);
            return name;
        }
        n += 1;
    }
}
