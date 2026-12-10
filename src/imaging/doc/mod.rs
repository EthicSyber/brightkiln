//! Layered documents: the image editor's model, usable without a window.
//!
//! A [`Document`] is a canvas of a fixed size in one working format, 8-bit or 16-bit sRGB RGBA
//! ([`Document::format`]), holding a stack of [`Layer`]s drawn from the bottom up onto a transparent canvas. A layer
//! is one of four kinds ([`Content`]):
//!
//! - **pixels**: a [`Raster`] in the working format, placed at a whole-pixel offset (it may reach outside the
//!   canvas);
//! - **a group** of layers, drawn together: isolated (onto a transparent backdrop of their own, the result then
//!   blended down like one layer) or passing through (drawn straight onto what is below, as if not grouped);
//! - **an adjustment**: a colour adjustment [`Step`] (levels, curves, hue and saturation, ...) applied to everything
//!   below it in its stack;
//! - **text**: a [`TextLayer`] (text of one font, size and colour, several lines), drawn from the font's outlines
//!   whenever its settings change and then shown as a pixel layer of what it drew (see [`TextLayer`] for the
//!   rule). Tools that change pixels refuse a text layer until [`Command::Rasterize`] turns it into pixels.
//!
//! Every layer has a name, a visibility, a lock flag (for editors: the document itself never refuses a change on
//! it), an opacity, a [`BlendMode`] (any of the 19 of [`composite`](super::composite)), an optional grey
//! [`LayerMask`], and a clipping flag: a clipped layer shows only where the nearest layer below it that is not
//! clipped (its base) has alpha.
//!
//! Layers are named by [`LayerId`]s, unique in a document and never reused. Read them with [`Document::layers`]
//! and [`Document::layer`]; change them only through the document ([`Document::insert`], [`Document::edit`],
//! [`Document::edit_pixels`], [`Document::remove`], [`Document::move_layer`], ...), which keeps their pixels in
//! the working format and records which parts of the canvas changed ([`Document::changed_since`]), so a view
//! redraws only those. Cloning a document is cheap: its rasters share their tiles (copy on write), which is how
//! the editor's history keeps earlier states.
//!
//! **Drawing.** [`Document::render`] draws any rectangle of the canvas and [`Document::flatten`] the whole canvas;
//! a [`Renderer`] keeps the canvas tiles it drew and draws again only those that changed. Every result is defined
//! by [`composite`](super::composite::composite) calls, so a document of pixel layers flattens to exactly the bytes
//! of compositing its layers one after another onto a transparent canvas, and a rectangle of a render is the same
//! rectangle of the whole render, whatever the thread count. A stack is drawn onto its backdrop `B` from the
//! bottom up; hidden layers (and the layers clipped to them) are skipped:
//!
//! - pixels: `B = composite(B, pixels)` with the layer's offset, blend mode, opacity and mask;
//! - an isolated group: its layers drawn onto a transparent backdrop give `G`, then `B = composite(B, G)` with
//!   the group's blend mode, opacity and mask;
//! - a group passing through: its layers drawn onto `B` give `A`; at opacity 1 without a mask `B = A`, else `B`
//!   becomes `A` mixed with `B` by the opacity times the mask (a composite of `A` with [`PorterDuff::Source`]
//!   under that coverage), inside the rectangle its layers cover; its blend mode is not used;
//! - an adjustment: its step applied to `B` gives `A`; with the normal blend mode at opacity 1 without a mask
//!   `B = A`, else `B = composite(B, A)` with [`PorterDuff::Source`], the layer's blend mode and the opacity
//!   times the mask as coverage;
//! - a base with layers clipped to it: the base alone (with its mask, at opacity 1, normal) onto a transparent
//!   backdrop gives `R` (a group as base is drawn isolated); each clipped layer is then drawn onto `R` as above,
//!   but with [`PorterDuff::Atop`] in place of over (so `R` keeps the base's alpha), and finally
//!   `B = composite(B, R)` with the base's blend mode and opacity. An adjustment layer is never a base: the
//!   clipped layers right above one are each drawn as if not clipped. A clipped layer at the bottom of a stack is
//!   drawn as if not clipped (and is the base of the clipped layers above it).
//!
//! A mask is a grey raster in the working depth at its own offset ([`LayerMask`]): coverage is its value, and
//! outside its rectangle 0 (hidden) or 1 ([`LayerMask::reveal_outside`]). Composites use the stored values, no
//! dither and the Rec. 709 luma weights; a document drawn in linear light ([`Document::set_linear_light`]) runs the
//! same calls on its layers decoded into linear floats, and encodes the result.
//!
//! ```
//! use brightkiln::imaging::composite::BlendMode;
//! use brightkiln::imaging::doc::{Document, Layer};
//! use brightkiln::imaging::{Depth, PixelFormat, Raster};
//!
//! let mut doc = Document::new(4, 1, Depth::U8).unwrap();
//! let red = Raster::from_bytes(4, 1, PixelFormat::RGBA8, &[200, 0, 0, 255].repeat(4)).unwrap();
//! doc.push(Layer::pixels("paper", red)).unwrap();
//! let grey = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[128, 128, 128, 255].repeat(2)).unwrap();
//! let mut shade = Layer::pixels_at("shade", grey, 2, 0);
//! shade.blend = BlendMode::Multiply;
//! let id = doc.push(shade).unwrap();
//! assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes()[8..12], [100, 0, 0, 255]);
//!
//! doc.edit(id, |l| l.visible = false).unwrap();
//! assert_eq!(doc.flatten(&Default::default()).unwrap().to_bytes()[8..12], [200, 0, 0, 255]);
//! ```

mod bkimage;
mod cache;
mod color;
pub(crate) use color::rgb_of_grey as grey_as_rgb;
mod files;
mod fill;
mod filter;
mod geom;
mod guides;
mod history;
mod merge;
mod ora;
mod overlay;
mod paint;
mod psd;
mod render;
mod ruler;
mod save_format;
mod script;
mod select;
#[cfg(test)]
mod tests;
mod text;
pub mod tools;
mod view;
mod xform;

pub(crate) use bkimage::{meta_of, meta_rec, probe as bkimage_probe, SIGNATURE as BKIMAGE_SIGNATURE};
pub use cache::{CacheStats, RenderCache};
pub(crate) use files::check_template;
pub use files::{
    load, open, read_preview, DocFormat, ExportOptions, ExportedLayer, LayerExportOptions, LoadOptions, Loaded,
    Preview, SaveOptions,
};
pub use fill::{Fill, Gradient, GradientKind, Shape, ShapeKind, Spread};
pub use filter::{Filter, FilterPreview, PreviewState};
pub use geom::Resampling;
pub(crate) use guides::guides_ok;
pub use guides::{Guide, GUIDE_REACH, MAX_GUIDES};
pub use history::{Command, History, HistoryLimits, LayerSettings, StepInfo};
pub(crate) use ora::bake::multiply as bake_mask;
pub(crate) use ora::MIMETYPE as ORA_MIMETYPE;
pub use ora::{OraFile, OraOptions};
pub use overlay::{HandleKind, Overlay, OverlayLine};
pub(crate) use paint::check_brush;
pub use paint::{Brush, Stroke, StrokePoint, StrokeTool, Tip};
pub(crate) use psd::flatten as psd_flatten;
pub use psd::{PsdCompression, PsdFile, PsdGrey, PsdOptions};
pub use render::{RenderOptions, Renderer};
pub use ruler::{RulerMark, RulerUnits, RULER_MAJOR_GAP, RULER_MINOR_GAP};
pub use save_format::SaveFormat;
pub(crate) use script::{give_ids, Entry as ScriptEntry, Recorded};
pub use script::{PlayOptions, Script, ScriptSaveOptions};
pub use select::{ColorRange, Combine, LayerSource, Sample, SelectOp, Wand};
pub(crate) use text::line_carets as text_line_carets;
pub use text::{TextAlign, TextFont, TextFrame, TextLayer, TextLayerFont, TextLayout};
pub(crate) use view::{live_threads as view_threads, Waiter as ViewWaiter};
pub use view::{Grid, Outline, View, ViewSettings, ViewState};
pub use xform::Parts;

use super::batch::{Anchor, Step};
use super::composite::BlendMode;
#[allow(unused_imports)] // named in the documentation
use super::composite::PorterDuff;
use super::convert::ConvertOptions;
use super::{Depth, ImageMeta, ImagingError, Mode, Orientation, PixelFormat, Raster, TILE};
use crate::surface::Rect;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Groups nest at most this deep (the root's layers are at depth 1).
const MAX_DEPTH: usize = 64;

/// Change stamps for every document of the process: a stamp names one change, so two documents (a clone and the
/// original, say) never give one tile the same stamp for different pixels.
static STAMPS: AtomicU64 = AtomicU64::new(1);

fn new_stamp() -> u64 {
    STAMPS.fetch_add(1, Ordering::Relaxed)
}

/// A layer's name in its document: unique there and never reused. Numbers start at 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(u64);

impl LayerId {
    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The id with this number (whether a document has it is for [`Document::layer`] to say).
    pub fn from_u64(n: u64) -> LayerId {
        LayerId(n)
    }
}

/// A grey mask on a layer: its value is the coverage (0 hides the layer, the largest code shows it fully).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerMask {
    /// The mask: grey in the document's depth (a raster in another format is converted when it is stored, colour
    /// to grey by the converter's Rec. 709 luma; alpha is not used).
    pub raster: Raster,
    /// The mask's top-left corner on the canvas.
    pub x: i32,
    /// See [`LayerMask::x`].
    pub y: i32,
    /// The coverage outside the mask's rectangle: `false` (the default) hides the layer there, `true` shows it.
    pub reveal_outside: bool,
    /// `false` turns the mask off without removing it (default `true`).
    pub enabled: bool,
}

impl LayerMask {
    /// An enabled mask at `(x, y)`, hiding the layer outside it.
    pub fn new(raster: Raster, x: i32, y: i32) -> LayerMask {
        LayerMask { raster, x, y, reveal_outside: false, enabled: true }
    }
}

/// What a layer holds.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Content {
    /// Pixels in the document's format, the top-left one at `(x, y)` on the canvas.
    Pixels {
        /// The pixels.
        raster: Raster,
        /// The left edge on the canvas (may be negative).
        x: i32,
        /// The top edge.
        y: i32,
    },
    /// A group of layers, bottom to top.
    Group {
        /// The layers.
        children: Vec<Layer>,
        /// Drawn straight onto what is below (`true`) or isolated, then blended down (`false`, the default).
        pass_through: bool,
    },
    /// A colour adjustment applied to what is below: one of the steps that change each pixel on its own
    /// (`brightness_contrast`, `exposure`, `gamma`, `levels`, `curves`, `invert`, `posterize`, `threshold`, `hsl`,
    /// `vibrance`, `color_balance`, `white_balance`, `greyscale`, `channel_mixer`), without a dither.
    Adjustment(Step),
    /// Text, drawn from its settings: shown as the pixels [`TextLayer::drawn`] gives.
    Text(TextLayer),
}

impl Content {
    /// The pixels a pixel or text layer shows and their top-left corner on the canvas (none for other kinds, and
    /// for a text layer not drawn yet).
    pub(crate) fn placed(&self) -> Option<(&Raster, i32, i32)> {
        match self {
            Content::Pixels { raster, x, y } => Some((raster, *x, *y)),
            Content::Text(t) => t.drawn(),
            _ => None,
        }
    }
}

/// One layer and, for a group, the layers in it.
///
/// Make one with [`Layer::pixels`], [`Layer::pixels_at`], [`Layer::group`], [`Layer::adjustment`] or
/// [`Layer::text`], set its
/// fields, and add it with [`Document::insert`] (which gives it, and every layer in it, an id). A layer read from a
/// document ([`Document::layer`]) is a view: change it with [`Document::edit`].
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    id: LayerId,
    /// The name shown to the user (any text; names need not be unique).
    pub name: String,
    /// Hidden layers are not drawn (default `true`).
    pub visible: bool,
    /// For editors: a locked layer should not be painted or moved (default `false`). The document does not check
    /// it.
    pub locked: bool,
    /// From 0 to 1 (default 1).
    pub opacity: f32,
    /// How the layer blends with what is below (default normal; not used by a group passing through).
    pub blend: BlendMode,
    /// Clipped to the base below it (default `false`).
    pub clip: bool,
    /// An optional mask.
    pub mask: Option<LayerMask>,
    /// What the layer holds.
    pub content: Content,
}

impl Layer {
    fn with(name: &str, content: Content) -> Layer {
        Layer {
            id: LayerId(0),
            name: name.to_string(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: false,
            mask: None,
            content,
        }
    }

    /// A layer of pixels at the canvas's top-left corner.
    pub fn pixels(name: &str, raster: Raster) -> Layer {
        Layer::pixels_at(name, raster, 0, 0)
    }

    /// A layer of pixels with its top-left pixel at `(x, y)` on the canvas.
    pub fn pixels_at(name: &str, raster: Raster, x: i32, y: i32) -> Layer {
        Layer::with(name, Content::Pixels { raster, x, y })
    }

    /// An empty isolated group.
    pub fn group(name: &str) -> Layer {
        Layer::with(name, Content::Group { children: Vec::new(), pass_through: false })
    }

    /// An adjustment layer applying `step` (checked when it is added: see [`Content::Adjustment`]).
    pub fn adjustment(name: &str, step: Step) -> Layer {
        Layer::with(name, Content::Adjustment(step))
    }

    /// A text layer (its settings checked, and drawn, when it is added).
    pub fn text(name: &str, text: TextLayer) -> Layer {
        Layer::with(name, Content::Text(text))
    }

    /// The layer's id: 0 until it is added to a document.
    pub fn id(&self) -> LayerId {
        self.id
    }

    /// The layers in a group (bottom to top); none for other kinds.
    pub fn children(&self) -> &[Layer] {
        match &self.content {
            Content::Group { children, .. } => children,
            _ => &[],
        }
    }

    /// The rectangle of the canvas the layer can change (before cutting to the canvas; `None`: all of it).
    fn extent(&self) -> Option<Rect64> {
        match &self.content {
            Content::Pixels { raster, x, y } => {
                Some(Rect64::new(*x as i64, *y as i64, raster.width() as i64, raster.height() as i64))
            }
            Content::Group { children, .. } => {
                let mut r = Some(Rect64::EMPTY);
                for c in children {
                    r = union(r, c.extent());
                }
                r
            }
            Content::Adjustment(_) => None,
            Content::Text(t) => Some(t.drawn().map_or(Rect64::EMPTY, |(r, x, y)| {
                Rect64::new(x as i64, y as i64, r.width() as i64, r.height() as i64)
            })),
        }
    }
}

/// A rectangle with 64-bit corners (layers may lie anywhere an `i32` offset puts them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect64 {
    pub(crate) x0: i64,
    pub(crate) y0: i64,
    pub(crate) x1: i64,
    pub(crate) y1: i64,
}

impl Rect64 {
    const EMPTY: Rect64 = Rect64 { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub(crate) fn new(x: i64, y: i64, w: i64, h: i64) -> Rect64 {
        Rect64 { x0: x, y0: y, x1: x + w, y1: y + h }
    }

    pub(crate) fn of(r: Rect) -> Rect64 {
        Rect64::new(r.x as i64, r.y as i64, r.w as i64, r.h as i64)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub(crate) fn meet(&self, o: &Rect64) -> Rect64 {
        let r = Rect64 { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) };
        if r.is_empty() {
            Rect64::EMPTY
        } else {
            r
        }
    }
}

/// The union of two extents (`None`: the whole canvas).
fn union(a: Option<Rect64>, b: Option<Rect64>) -> Option<Rect64> {
    match (a, b) {
        (Some(a), Some(b)) if a.is_empty() => Some(b),
        (Some(a), Some(b)) if b.is_empty() => Some(a),
        (Some(a), Some(b)) => {
            Some(Rect64 { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) })
        }
        _ => None,
    }
}

/// A layered image (see the [module documentation](self)).
#[derive(Clone, Debug)]
pub struct Document {
    w: u32,
    h: u32,
    depth: Depth,
    layers: Vec<Layer>,
    next_id: u64,
    meta: ImageMeta,
    /// The stamp of the last change to each canvas tile (tiles of [`TILE`] pixels, row by row).
    tile_rev: Vec<u64>,
    stamp: u64,
    /// The selection (grey at the depth, canvas-sized; `None`: nothing selected).
    sel: Option<Raster>,
    sel_stamp: u64,
    /// The cache the tools read the merged image through (a history's; not compared, not saved).
    cache: Option<RenderCache>,
    /// Whether layers composite in the working profile's linear values (0.34).
    linear: bool,
    /// The working profile's curves while `linear` is on (made again whenever the metadata changes).
    lin: Option<std::sync::Arc<crate::imaging::color::lin::Lin>>,
    /// The guides (0.34).
    guides: Vec<Guide>,
}

/// Equal when the size, depth, metadata, linear light, layers (ids included), selection and guides are; change
/// records are left out.
impl PartialEq for Document {
    fn eq(&self, o: &Document) -> bool {
        self.w == o.w
            && self.h == o.h
            && self.depth == o.depth
            && self.meta == o.meta
            && self.linear == o.linear
            && self.layers == o.layers
            && self.sel == o.sel
            && self.guides == o.guides
    }
}

/// Where a layer is: the stack holding it (`None`: the document's own) and its index there.
type Place = (Option<LayerId>, usize);

impl Document {
    /// An empty `w` x `h` canvas at `depth` ([`Depth::U8`] or [`Depth::U16`]). Fails for other depths and for a
    /// canvas of no pixels or more than [`BK_MAX_PIXELS`](crate::BK_MAX_PIXELS).
    pub fn new(w: u32, h: u32, depth: Depth) -> Result<Document, ImagingError> {
        if depth == Depth::F32 {
            return Err(ImagingError::invalid("a document is 8 or 16 bits deep"));
        }
        if w == 0 || h == 0 {
            return Err(ImagingError::invalid("a document's canvas has at least one pixel"));
        }
        if w as u64 * h as u64 > crate::BK_MAX_PIXELS {
            return Err(ImagingError::limit("image too large"));
        }
        let tiles = w.div_ceil(TILE) as usize * h.div_ceil(TILE) as usize;
        let stamp = new_stamp();
        Ok(Document {
            w,
            h,
            depth,
            layers: Vec::new(),
            next_id: 1,
            meta: ImageMeta::default(),
            tile_rev: vec![stamp; tiles],
            stamp,
            sel: None,
            sel_stamp: stamp,
            cache: None,
            linear: false,
            lin: None,
            guides: Vec::new(),
        })
    }

    /// The canvas width in pixels.
    pub fn width(&self) -> u32 {
        self.w
    }

    /// The canvas height in pixels.
    pub fn height(&self) -> u32 {
        self.h
    }

    /// The canvas as a rectangle at the origin.
    pub fn bounds(&self) -> Rect {
        Rect { x: 0, y: 0, w: self.w as i32, h: self.h as i32 }
    }

    /// 8 or 16 bits per sample.
    pub fn depth(&self) -> Depth {
        self.depth
    }

    /// The working format: sRGB RGBA at the document's depth. Pixel layers and renders are in it.
    pub fn format(&self) -> PixelFormat {
        PixelFormat { mode: Mode::Rgba, depth: self.depth, space: super::ColorSpace::Srgb }
    }

    /// The format of masks: sRGB grey at the document's depth.
    pub fn mask_format(&self) -> PixelFormat {
        PixelFormat { mode: Mode::Grey, depth: self.depth, space: super::ColorSpace::Srgb }
    }

    /// The metadata kept for export (an opened image's ICC profile, EXIF, text, ...).
    pub fn meta(&self) -> &ImageMeta {
        &self.meta
    }

    /// Replaces the metadata. It does not change how the document draws, except in a document drawn in linear
    /// light ([`Document::linear_light`]) when the working profile's curves change: every canvas tile is marked
    /// changed then.
    pub fn set_meta(&mut self, meta: ImageMeta) {
        self.put_meta(meta);
    }

    /// Changes the depth, converting every layer's pixels and masks and the selection (16 to 8 bits rounds to the
    /// nearest code).
    pub fn set_depth(&mut self, depth: Depth) -> Result<(), ImagingError> {
        if depth == Depth::F32 {
            return Err(ImagingError::invalid("a document is 8 or 16 bits deep"));
        }
        if depth == self.depth {
            return Ok(());
        }
        let mut layers = self.layers.clone();
        let old = self.depth;
        self.depth = depth;
        let keep: HashSet<LayerId> = self.ids().into_iter().collect();
        for l in &mut layers {
            if let Err(e) = self.normalize(l, 1, &keep) {
                self.depth = old;
                return Err(e);
            }
        }
        if let Some(s) = &self.sel {
            match s.convert(self.mask_format(), &ConvertOptions::default()) {
                Ok(s) => self.sel = Some(s),
                Err(e) => {
                    self.depth = old;
                    return Err(e);
                }
            }
            self.sel_stamp = new_stamp();
        }
        self.layers = layers;
        self.mark(vec![None]);
        Ok(())
    }

    /// The document's own layers, bottom to top.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The layer with this id, wherever it is.
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        let (parent, i) = self.place(id)?;
        Some(&self.stack(parent)?[i])
    }

    /// Where the layer is: the group holding it (`None`: the document's own stack) and its index there (0 is the
    /// bottom).
    pub fn location(&self, id: LayerId) -> Option<(Option<LayerId>, usize)> {
        self.place(id)
    }

    /// Every layer's id, depth first: each stack from the bottom up, a group before the layers in it.
    pub fn ids(&self) -> Vec<LayerId> {
        fn walk(s: &[Layer], out: &mut Vec<LayerId>) {
            for l in s {
                out.push(l.id);
                walk(l.children(), out);
            }
        }
        let mut out = Vec::new();
        walk(&self.layers, &mut out);
        out
    }

    /// Adds a layer (and every layer in it, for a group) to the top of the document's own stack.
    pub fn push(&mut self, layer: Layer) -> Result<LayerId, ImagingError> {
        let n = self.layers.len();
        self.insert(None, n, layer)
    }

    /// Adds a layer at `index` (0: the bottom; the stack's length: the top) of the document's own stack
    /// (`parent` `None`) or of the group `parent`. Every layer added gets a new id; pixels and masks are converted
    /// to the document's formats. Fails, changing nothing, for a missing or non-group parent, an index past the
    /// top, an opacity outside 0..=1, an adjustment step that is not a colour adjustment (or dithers), or groups
    /// nested more than 64 deep.
    pub fn insert(&mut self, parent: Option<LayerId>, index: usize, mut layer: Layer) -> Result<LayerId, ImagingError> {
        let depth = self.check_parent(parent)?;
        let len = self.stack(parent).map_or(0, <[Layer]>::len);
        if index > len {
            return Err(ImagingError::invalid(format!("the stack has {len} layers: no place {index}")));
        }
        self.normalize(&mut layer, depth + 1, &HashSet::new())?;
        let id = layer.id;
        let before = self.affected(parent, index, None);
        self.stack_mut(parent).insert(index, layer);
        let after = self.affected(parent, index, Some(index));
        self.mark([before, after].concat());
        Ok(id)
    }

    /// Removes a layer (with everything in it) and returns it.
    pub fn remove(&mut self, id: LayerId) -> Result<Layer, ImagingError> {
        let (parent, i) = self.find(id)?;
        let before = self.affected(parent, i, Some(i));
        let l = self.stack_mut(parent).remove(i);
        let after = self.affected(parent, i, None);
        self.mark([before, after].concat());
        Ok(l)
    }

    /// Moves a layer to `index` of the stack of `parent` (`None`: the document's own), the index counted once the
    /// layer has left its old place. A group cannot go into itself or a group inside it.
    pub fn move_layer(&mut self, id: LayerId, parent: Option<LayerId>, index: usize) -> Result<(), ImagingError> {
        let (from, i) = self.find(id)?;
        let mut p = parent;
        while let Some(g) = p {
            if g == id {
                return Err(ImagingError::invalid("a group cannot go inside itself"));
            }
            p = self.find(g)?.0;
        }
        let depth = self.check_parent(parent)?;
        let len = self.stack(parent).map_or(0, <[Layer]>::len) - usize::from(from == parent);
        if index > len {
            return Err(ImagingError::invalid(format!("the stack has {len} layers: no place {index}")));
        }
        let moving = &self.stack(from).expect("the layer's stack")[i];
        if depth + nesting(moving) > MAX_DEPTH {
            return Err(ImagingError::invalid(format!("groups nest at most {MAX_DEPTH} deep")));
        }
        let before = self.affected(from, i, Some(i));
        let l = self.stack_mut(from).remove(i);
        let mid = self.affected(from, i, None);
        self.stack_mut(parent).insert(index, l);
        let after = self.affected(parent, index, Some(index));
        self.mark([before, mid, after].concat());
        Ok(())
    }

    /// Adds a copy of a layer (everything in it with new ids) right above it, and returns the copy's id.
    pub fn duplicate(&mut self, id: LayerId) -> Result<LayerId, ImagingError> {
        let (parent, i) = self.find(id)?;
        let copy = self.stack(parent).expect("the layer's stack")[i].clone();
        self.insert(parent, i + 1, copy)
    }

    /// Changes a layer through `f`, which gets the layer as it is (its id cannot change). Afterwards the layer is
    /// checked and converted as [`Document::insert`] does (new layers put into a group get new ids); if that fails
    /// the layer is left as it was. The canvas under the layer before and after the change is marked changed: for
    /// painting a small part of a large layer, [`Document::edit_pixels`] marks less.
    pub fn edit(&mut self, id: LayerId, f: impl FnOnce(&mut Layer)) -> Result<(), ImagingError> {
        let (parent, i) = self.find(id)?;
        let depth = self.check_parent(parent)?;
        let before = self.affected(parent, i, Some(i));
        let mut l = self.stack(parent).expect("the layer's stack")[i].clone();
        let mut keep = HashSet::new();
        subtree_ids(&l, &mut keep);
        f(&mut l);
        l.id = id;
        self.normalize(&mut l, depth + 1, &keep)?;
        self.stack_mut(parent)[i] = l;
        let after = self.affected(parent, i, Some(i));
        self.mark([before, after].concat());
        Ok(())
    }

    /// Changes a pixel layer's raster through `f`, marking only `rect` (in the raster's own coordinates) as
    /// changed: what painting uses. If `f` changes the raster's size the whole layer is marked, and if it changes
    /// its format the raster is converted back. Fails for a layer that holds no pixels, or with `f`'s error (the
    /// raster then stays as it was).
    pub fn edit_pixels(
        &mut self,
        id: LayerId,
        rect: Rect,
        f: impl FnOnce(&mut Raster) -> Result<(), ImagingError>,
    ) -> Result<(), ImagingError> {
        let (parent, i) = self.find(id)?;
        let fmt = self.format();
        let (mut r, x, y) = match &self.stack(parent).expect("the layer's stack")[i].content {
            Content::Pixels { raster, x, y } => (raster.clone(), *x, *y),
            _ => return Err(ImagingError::invalid("the layer holds no pixels")),
        };
        let size = (r.width(), r.height());
        f(&mut r)?;
        if r.format() != fmt {
            r = r.convert(fmt, &ConvertOptions::default())?;
        }
        let resized = (r.width(), r.height()) != size;
        let before = if resized { self.affected(parent, i, Some(i)) } else { Vec::new() };
        if let Content::Pixels { raster, .. } = &mut self.stack_mut(parent)[i].content {
            *raster = r;
        }
        if resized {
            let after = self.affected(parent, i, Some(i));
            self.mark([before, after].concat());
        } else {
            self.mark(vec![Some(Rect64::new(
                x as i64 + rect.x as i64,
                y as i64 + rect.y as i64,
                rect.w as i64,
                rect.h as i64,
            ))]);
        }
        Ok(())
    }

    /// Changes a layer's mask raster through `f`, marking only `rect` (in the mask's own coordinates) as changed:
    /// what painting a mask uses. If `f` changes the mask's size the whole layer is marked, and if it changes its
    /// format the mask is converted back (to grey at the document's depth). Fails for a layer without a mask, or
    /// with `f`'s error (the mask then stays as it was).
    pub fn edit_mask(
        &mut self,
        id: LayerId,
        rect: Rect,
        f: impl FnOnce(&mut Raster) -> Result<(), ImagingError>,
    ) -> Result<(), ImagingError> {
        let (parent, i) = self.find(id)?;
        let fmt = self.mask_format();
        let (mut r, x, y) = match &self.stack(parent).expect("the layer's stack")[i].mask {
            Some(m) => (m.raster.clone(), m.x, m.y),
            None => return Err(ImagingError::invalid(format!("layer {} has no mask", id.0))),
        };
        let size = (r.width(), r.height());
        f(&mut r)?;
        if r.format() != fmt {
            r = r.convert(fmt, &ConvertOptions::default())?;
        }
        let resized = (r.width(), r.height()) != size;
        let before = if resized { self.affected(parent, i, Some(i)) } else { Vec::new() };
        if let Some(m) = &mut self.stack_mut(parent)[i].mask {
            m.raster = r;
        }
        if resized {
            let after = self.affected(parent, i, Some(i));
            self.mark([before, after].concat());
        } else {
            self.mark(vec![Some(Rect64::new(
                x as i64 + rect.x as i64,
                y as i64 + rect.y as i64,
                rect.w as i64,
                rect.h as i64,
            ))]);
        }
        Ok(())
    }

    /// The stamp of the latest change (a number from a counter of the whole process: later changes, in any
    /// document, have larger stamps).
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The canvas tiles ([`TILE`] pixels square, cut to the canvas) changed after the change of stamp `since`, in
    /// tile order. A document's first stamp ([`Document::stamp`] right after [`Document::new`]) covers every tile.
    pub fn changed_since(&self, since: u64) -> Vec<Rect> {
        let tx = self.w.div_ceil(TILE) as usize;
        self.tile_rev.iter().enumerate().filter(|(_, &s)| s > since).map(|(t, _)| self.tile_rect(t, tx)).collect()
    }

    fn tile_rect(&self, t: usize, tx: usize) -> Rect {
        let (x, y) = ((t % tx) as u32 * TILE, (t / tx) as u32 * TILE);
        Rect { x: x as i32, y: y as i32, w: (self.w - x).min(TILE) as i32, h: (self.h - y).min(TILE) as i32 }
    }

    /// A document read from a file: its layers as given, ids kept (checked: none 0, none twice, all below
    /// `next_id`), then checked and converted as [`Document::insert`] does.
    pub(crate) fn assemble(
        w: u32,
        h: u32,
        depth: Depth,
        meta: ImageMeta,
        mut layers: Vec<Layer>,
        next_id: u64,
    ) -> Result<Document, ImagingError> {
        let mut d = Document::new(w, h, depth)?;
        let mut seen = HashSet::new();
        fn ids(s: &[Layer], seen: &mut HashSet<LayerId>, next: u64) -> Result<(), ImagingError> {
            for l in s {
                if l.id.0 == 0 || l.id.0 >= next || !seen.insert(l.id) {
                    return Err(ImagingError::format(format!(
                        "layer id {} is 0, repeated or not below next_id",
                        l.id.0
                    )));
                }
                ids(l.children(), seen, next)?;
            }
            Ok(())
        }
        ids(&layers, &mut seen, next_id)?;
        let (fmt, mask_fmt) = (d.format(), d.mask_format());
        for l in &mut layers {
            if nesting(l) > MAX_DEPTH {
                return Err(ImagingError::format(format!("groups nest more than {MAX_DEPTH} deep")));
            }
            check(l, &fmt, &mask_fmt, &mut |id| id)?;
        }
        d.layers = layers;
        d.meta = meta;
        d.next_id = next_id;
        Ok(d)
    }

    /// The stamp of each canvas tile's last change.
    pub(crate) fn tile_stamps(&self) -> &[u64] {
        &self.tile_rev
    }

    // ------------------------------------------------------------------ internals

    /// Marks the parts of the canvas in `rs` (`None`: all of it) changed, with one new stamp.
    fn mark(&mut self, rs: Vec<Option<Rect64>>) {
        let canvas = Rect64::new(0, 0, self.w as i64, self.h as i64);
        let rs: Vec<Rect64> =
            rs.into_iter().map(|r| r.map_or(canvas, |r| r.meet(&canvas))).filter(|r| !r.is_empty()).collect();
        if rs.is_empty() {
            return;
        }
        let stamp = new_stamp();
        self.stamp = stamp;
        let t = TILE as i64;
        let tx = self.w.div_ceil(TILE) as usize;
        for r in rs {
            for ty in (r.y0 / t)..(r.y1 - 1) / t + 1 {
                for txi in (r.x0 / t)..(r.x1 - 1) / t + 1 {
                    self.tile_rev[ty as usize * tx + txi as usize] = stamp;
                }
            }
        }
    }

    /// The canvas a layer at `index` of a stack affects, with the clipped layers above it (whose base may be it):
    /// from `first` (the layer itself, when given) up to the end of the clipped run after `index`.
    ///
    /// When the layer at `index` (the layer itself, or the one now in its place) is clipped, the base below it is
    /// affected too: a base draws through its clipping result (a group as base isolated) only while layers are
    /// clipped to it.
    fn affected(&self, parent: Option<LayerId>, index: usize, first: Option<usize>) -> Vec<Option<Rect64>> {
        let s = self.stack(parent).unwrap_or(&[]);
        let mut r = Vec::new();
        if s.get(index).is_some_and(|l| l.clip) {
            if let Some(b) = s[..index].iter().rev().find(|l| !l.clip) {
                if !matches!(b.content, Content::Adjustment(_)) {
                    r.push(b.extent());
                }
            }
        }
        let mut i = first.unwrap_or(index);
        if first.is_some() {
            if let Some(l) = s.get(i) {
                r.push(l.extent());
            }
            i += 1;
        }
        while let Some(l) = s.get(i) {
            if !l.clip {
                break;
            }
            r.push(l.extent());
            i += 1;
        }
        r
    }

    fn check_parent(&self, parent: Option<LayerId>) -> Result<usize, ImagingError> {
        let Some(p) = parent else { return Ok(0) };
        let l = self.layer(p).ok_or_else(|| no_layer(p))?;
        if !matches!(l.content, Content::Group { .. }) {
            return Err(ImagingError::invalid(format!("layer {} is not a group", p.0)));
        }
        let mut depth = 1;
        let mut q = self.place(p).and_then(|(g, _)| g);
        while let Some(g) = q {
            depth += 1;
            q = self.place(g).and_then(|(g, _)| g);
        }
        Ok(depth)
    }

    fn find(&self, id: LayerId) -> Result<Place, ImagingError> {
        self.place(id).ok_or_else(|| no_layer(id))
    }

    fn place(&self, id: LayerId) -> Option<Place> {
        fn walk(s: &[Layer], parent: Option<LayerId>, id: LayerId) -> Option<Place> {
            for (i, l) in s.iter().enumerate() {
                if l.id == id {
                    return Some((parent, i));
                }
                if let Some(p) = walk(l.children(), Some(l.id), id) {
                    return Some(p);
                }
            }
            None
        }
        if id.0 == 0 {
            return None;
        }
        walk(&self.layers, None, id)
    }

    fn stack(&self, parent: Option<LayerId>) -> Option<&[Layer]> {
        match parent {
            None => Some(&self.layers),
            Some(p) => match &self.layer(p)?.content {
                Content::Group { children, .. } => Some(children),
                _ => None,
            },
        }
    }

    fn stack_mut(&mut self, parent: Option<LayerId>) -> &mut Vec<Layer> {
        fn walk(s: &mut [Layer], id: LayerId) -> Option<&mut Vec<Layer>> {
            for l in s {
                if let Content::Group { children, .. } = &mut l.content {
                    if l.id == id {
                        return Some(children);
                    }
                    if let Some(c) = walk(children, id) {
                        return Some(c);
                    }
                }
            }
            None
        }
        match parent {
            None => &mut self.layers,
            Some(p) => walk(&mut self.layers, p).expect("the parent was checked"),
        }
    }

    /// Checks a layer (at nesting `depth`, 1 for the document's own stack) and everything in it, converts pixels
    /// and masks to the document's formats and gives new ids to its layers, but for those in `keep` (each once).
    fn normalize(&mut self, l: &mut Layer, depth: usize, keep: &HashSet<LayerId>) -> Result<(), ImagingError> {
        if depth + nesting(l) - 1 > MAX_DEPTH {
            return Err(ImagingError::invalid(format!("groups nest at most {MAX_DEPTH} deep")));
        }
        let mut used = HashSet::new();
        let mut next = self.next_id;
        check(l, &self.format(), &self.mask_format(), &mut |id| {
            if keep.contains(&id) && used.insert(id) {
                return id;
            }
            next += 1;
            LayerId(next - 1)
        })?;
        self.next_id = next;
        Ok(())
    }
}

/// The ids of a layer and everything in it.
fn subtree_ids(l: &Layer, out: &mut HashSet<LayerId>) {
    out.insert(l.id);
    for c in l.children() {
        subtree_ids(c, out);
    }
}

fn no_layer(id: LayerId) -> ImagingError {
    ImagingError::invalid(format!("the document has no layer {}", id.0))
}

/// How many levels a layer has (1 for a layer that is not a group).
fn nesting(l: &Layer) -> usize {
    1 + l.children().iter().map(nesting).max().unwrap_or(0)
}

fn check(
    l: &mut Layer,
    fmt: &PixelFormat,
    mask_fmt: &PixelFormat,
    ids: &mut dyn FnMut(LayerId) -> LayerId,
) -> Result<(), ImagingError> {
    if !(l.opacity.is_finite() && (0.0..=1.0).contains(&l.opacity)) {
        return Err(ImagingError::invalid("opacity is a number in 0..=1"));
    }
    match &mut l.content {
        Content::Pixels { raster, .. } => {
            if raster.format() != *fmt {
                *raster = raster.convert(*fmt, &ConvertOptions::default())?;
            }
        }
        Content::Group { children, .. } => {
            for c in children {
                check(c, fmt, mask_fmt, ids)?;
            }
        }
        Content::Adjustment(step) => check_step(step)?,
        Content::Text(t) => t.sync(*fmt)?,
    }
    if let Some(m) = &mut l.mask {
        if m.raster.format() != *mask_fmt {
            m.raster = m.raster.convert(*mask_fmt, &ConvertOptions::default())?;
        }
    }
    l.id = ids(l.id);
    Ok(())
}

/// The adjustment options of a step that may be an adjustment layer's.
pub(crate) fn adjust_base(step: &Step) -> Option<&super::adjust::AdjustOptions> {
    Some(match step {
        Step::BrightnessContrast(v) => &v.base,
        Step::Exposure(v) => &v.base,
        Step::Gamma(v) => &v.base,
        Step::Levels(v) => &v.base,
        Step::Curves(v) => &v.base,
        Step::Invert(b) => b,
        Step::Posterize(v) => &v.base,
        Step::Threshold(v) => &v.base,
        Step::Hsl(v) => &v.base,
        Step::Vibrance(v) => &v.base,
        Step::ColorBalance(v) => &v.base,
        Step::WhiteBalance(v) => &v.base,
        Step::Greyscale(v) => &v.base,
        Step::ChannelMixer(v) => &v.base,
        _ => return None,
    })
}

pub(crate) fn check_step(step: &Step) -> Result<(), ImagingError> {
    match adjust_base(step) {
        None => Err(ImagingError::invalid(format!(
            "an adjustment layer takes a colour adjustment step (brightness_contrast, exposure, gamma, levels, curves, \
             invert, posterize, threshold, hsl, vibrance, color_balance, white_balance, greyscale or channel_mixer), \
             not {}",
            step.name()
        ))),
        Some(b) if b.dither != super::Dither::None => {
            Err(ImagingError::invalid("an adjustment layer's step does not dither"))
        }
        Some(_) => {
            // the step's own checks of its values, on one pixel, so a document never holds a step it cannot draw
            let px = Raster::new(1, 1, PixelFormat::RGBA8)?;
            let o = super::batch::ApplyOptions { threads: 1, ..Default::default() };
            super::batch::run_step(step, px, ImageMeta::default(), &o).map(|_| ())
        }
    }
}
