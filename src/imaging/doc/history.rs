//! Commands and history: every change to a document as a command that can be undone and redone.
//!
//! A [`History`] owns a [`Document`] and changes it only through [`Command`]s, grouped into named steps. Each step
//! keeps what its commands replaced: the layer nodes they touched (cloned, their rasters sharing tiles with the
//! document's), so a step costs about what it changed. Undoing a step puts back what it replaced, redoing it puts
//! back what it made; both mark the canvas tiles they change ([`Document::changed_since`]), so a [`Renderer`]
//! redraws only those.

use super::paint::Engine;
use super::script::{Entry as Entry2, Logged, Recorder};
use super::xform::Moved;
use super::*;
use crate::imaging::color::Profile;
use crate::imaging::resample::Projective;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Bytes counted for each record a step keeps, besides its tiles.
const REC_BYTES: u64 = 64;
/// Bytes counted for each layer node a record keeps (besides its name and tiles).
const NODE_BYTES: u64 = 256;

/// The settings of a layer that are not its content: what [`Command::SetSettings`] sets.
///
/// Make one from a layer with [`LayerSettings::of`] and change its fields.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LayerSettings {
    /// The name.
    pub name: String,
    /// Drawn or hidden.
    pub visible: bool,
    /// Locked (for editors).
    pub locked: bool,
    /// From 0 to 1.
    pub opacity: f32,
    /// The blend mode.
    pub blend: BlendMode,
    /// Clipped to the base below.
    pub clip: bool,
    /// Groups: drawn straight onto what is below (ignored for other kinds).
    pub pass_through: bool,
}

impl LayerSettings {
    /// A layer's settings.
    pub fn of(l: &Layer) -> LayerSettings {
        LayerSettings {
            name: l.name.clone(),
            visible: l.visible,
            locked: l.locked,
            opacity: l.opacity,
            blend: l.blend,
            clip: l.clip,
            pass_through: matches!(l.content, Content::Group { pass_through: true, .. }),
        }
    }

    fn apply(&self, l: &mut Layer) {
        l.name.clone_from(&self.name);
        (l.visible, l.locked, l.opacity, l.blend, l.clip) =
            (self.visible, self.locked, self.opacity, self.blend, self.clip);
        if let Content::Group { pass_through, .. } = &mut l.content {
            *pass_through = self.pass_through;
        }
    }

    /// Equal settings for this kind of layer (`pass_through` counts for groups only; opacities bit for bit).
    fn same(&self, o: &LayerSettings, group: bool) -> bool {
        self.name == o.name
            && self.visible == o.visible
            && self.locked == o.locked
            && self.opacity.to_bits() == o.opacity.to_bits()
            && self.blend == o.blend
            && self.clip == o.clip
            && (!group || self.pass_through == o.pass_through)
    }
}

/// One change to a document, as [`History::apply`] takes it. Each does what the [`Document`] method of the same
/// meaning does, and fails as it fails, changing nothing.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Command {
    /// Adds a layer (and everything in it) at `index` of the stack of `parent` ([`Document::insert`]).
    Insert {
        /// The group to add it to (`None`: the document's own stack).
        parent: Option<LayerId>,
        /// Its place there (0: the bottom).
        index: usize,
        /// The layer.
        layer: Layer,
    },
    /// Removes a layer with everything in it ([`Document::remove`]).
    Remove(LayerId),
    /// Moves a layer ([`Document::move_layer`]).
    Move {
        /// The layer.
        id: LayerId,
        /// The stack it goes to (`None`: the document's own).
        parent: Option<LayerId>,
        /// Its place there, counted once it has left its old place.
        index: usize,
    },
    /// Adds a copy of a layer right above it ([`Document::duplicate`]).
    Duplicate(LayerId),
    /// Sets a layer's name, visibility, lock, opacity, blend mode, clipping and (groups) pass-through.
    SetSettings {
        /// The layer.
        id: LayerId,
        /// The new settings.
        settings: LayerSettings,
    },
    /// Moves a pixel layer's pixels to `(x, y)` on the canvas.
    SetOffset {
        /// The layer.
        id: LayerId,
        /// The new left edge.
        x: i32,
        /// The new top edge.
        y: i32,
    },
    /// Replaces a pixel layer's raster (converted to the document's format).
    SetPixels {
        /// The layer.
        id: LayerId,
        /// The new pixels.
        raster: Raster,
    },
    /// Copies `pixels` (converted to the document's format) into a pixel layer's raster with their top-left pixel
    /// at `(x, y)` in the raster's own coordinates; they must fit inside it. What painting gives.
    WritePixels {
        /// The layer.
        id: LayerId,
        /// The left edge in the raster.
        x: i32,
        /// The top edge.
        y: i32,
        /// The pixels written.
        pixels: Raster,
    },
    /// Gives a layer a mask (its raster converted to the mask format), or removes it (`None`).
    SetMask {
        /// The layer.
        id: LayerId,
        /// The new mask.
        mask: Option<LayerMask>,
    },
    /// Copies grey `pixels` into a layer's mask raster at `(x, y)` in the mask's own coordinates (they must fit).
    WriteMask {
        /// The layer.
        id: LayerId,
        /// The left edge in the mask.
        x: i32,
        /// The top edge.
        y: i32,
        /// The values written.
        pixels: Raster,
    },
    /// Replaces an adjustment layer's step.
    SetStep {
        /// The layer.
        id: LayerId,
        /// The new step.
        step: Step,
    },
    /// Replaces a layer with everything in it ([`Document::edit`] with the result given): what a change of a
    /// layer's kind, or of the layers in a group, becomes.
    Replace {
        /// The layer (its id is kept).
        id: LayerId,
        /// What it becomes.
        layer: Layer,
    },
    /// Replaces the document's metadata.
    SetMeta(ImageMeta),
    /// Changes the depth, converting every layer ([`Document::set_depth`]).
    SetDepth(Depth),
    /// Assigns a colour profile, or none ([`Document::assign_profile`]; 0.34).
    AssignProfile(Option<Profile>),
    /// Converts the document to a colour profile ([`Document::convert_profile`]; 0.34).
    ConvertProfile(Profile),
    /// Draws the document in linear light or on stored values ([`Document::set_linear_light`]; 0.34).
    SetLinearLight(bool),
    /// Replaces the guides ([`Document::set_guides`]; 0.34).
    SetGuides(Vec<Guide>),
    /// Changes the selection ([`Document::select`]).
    Select {
        /// What to do.
        op: SelectOp,
        /// How a selection made meets the one there is.
        combine: Combine,
    },
    /// Sets a layer's mask to the selection ([`Document::selection_to_mask`]).
    SelectionToMask(LayerId),
    /// Replaces a pixel layer's alpha with the selection ([`Document::selection_to_alpha`]).
    SelectionToAlpha(LayerId),
    /// A brush, eraser or clone stamp stroke ([`Stroke`]).
    Stroke(Stroke),
    /// A bucket fill ([`Fill`]).
    Fill(Fill),
    /// A gradient ([`Gradient`]).
    Gradient(Gradient),
    /// A shape filled and stroked ([`Shape`]).
    Shape(Shape),
    /// 0.33's steps on a layer's pixels or mask inside the selection ([`Filter`]).
    Filter(Filter),
    /// Crops the canvas ([`Document::crop`]; `None`: to the selection's bounds, [`Document::crop_to_selection`]).
    Crop {
        /// The rectangle kept (`None`: the selection's bounds).
        rect: Option<Rect>,
        /// Drops the parts of rasters outside the new canvas.
        delete: bool,
    },
    /// Changes the canvas size ([`Document::canvas_size`]).
    CanvasSize {
        /// The new width.
        w: u32,
        /// The new height.
        h: u32,
        /// Where the old canvas goes in the new one.
        anchor: Anchor,
        /// Drops the parts of rasters outside the new canvas.
        delete: bool,
    },
    /// Resamples the document to a new size ([`Document::image_size`]).
    ImageSize {
        /// The new width.
        w: u32,
        /// The new height.
        h: u32,
        /// How.
        how: Resampling,
    },
    /// Turns and mirrors the document ([`Document::orient`]).
    Orient(Orientation),
    /// Turns the document by any angle ([`Document::rotate`]).
    Rotate {
        /// Degrees clockwise.
        degrees: f64,
        /// How.
        how: Resampling,
    },
    /// Moves parts of a layer by whole pixels ([`Document::translate`]).
    Translate {
        /// The layer.
        id: LayerId,
        /// Pixels to the right.
        dx: i32,
        /// Pixels down.
        dy: i32,
        /// What moves.
        parts: Parts,
    },
    /// Maps parts of a layer through a projective map ([`Document::transform`]).
    Transform {
        /// The layer.
        id: LayerId,
        /// The map (canvas to canvas).
        map: Projective,
        /// How.
        how: Resampling,
        /// What is mapped.
        parts: Parts,
    },
    /// Turns and mirrors parts of a layer about what it shows ([`Document::orient_layer`]).
    OrientLayer {
        /// The layer.
        id: LayerId,
        /// How.
        orientation: Orientation,
        /// What turns.
        parts: Parts,
    },
    /// Moves the selection's contents by whole pixels ([`Document::move_selected`]).
    MoveSelected {
        /// The layer.
        id: LayerId,
        /// Its mask instead of its pixels.
        mask: bool,
        /// Pixels to the right.
        dx: i32,
        /// Pixels down.
        dy: i32,
    },
    /// Maps the selection's contents through a projective map ([`Document::transform_selected`]).
    TransformSelected {
        /// The layer.
        id: LayerId,
        /// Its mask instead of its pixels.
        mask: bool,
        /// The map (canvas to canvas).
        map: Projective,
        /// How.
        how: Resampling,
    },
    /// Replaces a text layer's settings and text ([`Document::set_text`]).
    SetText {
        /// The layer.
        id: LayerId,
        /// The new settings.
        text: TextLayer,
    },
    /// Turns a text layer into a pixel layer of what it draws ([`Document::rasterize`]).
    Rasterize(LayerId),
    /// Merges layers into one pixel layer ([`Document::merge`]; 0.34).
    Merge {
        /// The layers (in any order).
        layers: Vec<LayerId>,
        /// The merged layer's name.
        name: String,
    },
    /// Puts layers into a new group passing through ([`Document::group_layers`]; 0.34).
    Group {
        /// The layers (in any order).
        layers: Vec<LayerId>,
        /// The group's name.
        name: String,
    },
    /// Takes a group's layers out into its place and removes it ([`Document::ungroup`]; 0.34).
    Ungroup(LayerId),
}

impl Command {
    /// The name of a step holding this command alone (`"add layer"`, `"paint"`, ...).
    pub fn name(&self) -> &'static str {
        match self {
            Command::Insert { layer, .. } if matches!(layer.content, Content::Text(_)) => "add text",
            Command::Insert { .. } => "add layer",
            Command::Remove(_) => "remove layer",
            Command::Move { .. } => "move layer",
            Command::Duplicate(_) => "duplicate layer",
            Command::SetSettings { .. } => "layer settings",
            Command::SetOffset { .. } => "layer offset",
            Command::SetPixels { .. } => "layer pixels",
            Command::WritePixels { .. } => "paint",
            Command::SetMask { .. } => "layer mask",
            Command::WriteMask { .. } => "paint mask",
            Command::SetStep { .. } => "adjustment",
            Command::Replace { .. } => "edit layer",
            Command::SetMeta(_) => "metadata",
            Command::SetDepth(_) => "depth",
            Command::AssignProfile(_) => "assign profile",
            Command::ConvertProfile(_) => "convert to profile",
            Command::SetLinearLight(_) => "linear light",
            Command::SetGuides(_) => "guides",
            Command::Select { op, .. } => op.name(),
            Command::SelectionToMask(_) => "selection to mask",
            Command::SelectionToAlpha(_) => "selection to alpha",
            Command::Stroke(s) => s.name(),
            Command::Fill(_) => "fill",
            Command::Gradient(_) => "gradient",
            Command::Shape(s) => s.name(),
            Command::Filter(f) => f.name(),
            Command::Crop { .. } => "crop",
            Command::CanvasSize { .. } => "canvas size",
            Command::ImageSize { .. } => "image size",
            Command::Orient(o) => orient_name(*o),
            Command::Rotate { .. } => "rotate canvas",
            Command::Translate { .. } => "move",
            Command::Transform { .. } => "free transform",
            Command::OrientLayer { orientation, .. } => orient_layer_name(*orientation),
            Command::MoveSelected { .. } => "move selection contents",
            Command::TransformSelected { .. } => "transform selection contents",
            Command::SetText { .. } => "edit text",
            Command::Rasterize(_) => "rasterize",
            Command::Merge { .. } => "merge layers",
            Command::Group { .. } => "group layers",
            Command::Ungroup(_) => "ungroup",
        }
    }
}

/// The name of a step turning a layer as `o` says.
fn orient_layer_name(o: Orientation) -> &'static str {
    match o {
        Orientation::Normal => "orient layer",
        Orientation::MirrorHorizontal => "flip layer horizontal",
        Orientation::Rotate180 => "rotate layer 180",
        Orientation::MirrorVertical => "flip layer vertical",
        Orientation::Transpose => "transpose layer",
        Orientation::Rotate90 => "rotate layer 90",
        Orientation::Transverse => "transverse layer",
        Orientation::Rotate270 => "rotate layer 270",
    }
}

/// The name of a step turning the canvas as `o` says.
fn orient_name(o: Orientation) -> &'static str {
    match o {
        Orientation::Normal => "orient canvas",
        Orientation::MirrorHorizontal => "flip canvas horizontal",
        Orientation::Rotate180 => "rotate canvas 180",
        Orientation::MirrorVertical => "flip canvas vertical",
        Orientation::Transpose => "transpose canvas",
        Orientation::Rotate90 => "rotate canvas 90",
        Orientation::Transverse => "transverse canvas",
        Orientation::Rotate270 => "rotate canvas 270",
    }
}

/// How much a [`History`] keeps: the oldest steps are dropped first when either limit is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    /// The most bytes its steps may keep (default 1 GiB): tiles the document no longer holds, and the layer
    /// records. A step that alone holds more is dropped too, once it ends ([`History::oversize`] counts them).
    pub max_bytes: u64,
    /// The most steps kept, to undo and to redo (default 100).
    pub max_steps: usize,
}

impl Default for HistoryLimits {
    fn default() -> HistoryLimits {
        HistoryLimits { max_bytes: 1 << 30, max_steps: 100 }
    }
}

/// A step as [`History::steps`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepInfo {
    /// Its name.
    pub name: String,
    /// The bytes counted for it.
    pub bytes: u64,
}

/// What a record puts back: each is applied by swapping, giving the record that undoes it.
#[derive(Clone, Debug)]
enum Rec {
    /// A layer to put back at a place (ids kept).
    Put {
        parent: Option<LayerId>,
        index: usize,
        layer: Layer,
    },
    /// A layer to take out.
    Take(LayerId),
    /// A layer to move back.
    Move {
        id: LayerId,
        parent: Option<LayerId>,
        index: usize,
    },
    Settings {
        id: LayerId,
        s: LayerSettings,
    },
    Offset {
        id: LayerId,
        x: i32,
        y: i32,
    },
    /// A raster to swap in; `rect` (in its own coordinates) is the part that differs (`None`: all of it).
    Raster {
        id: LayerId,
        raster: Raster,
        rect: Option<Rect>,
    },
    /// A mask to swap in; with `rect`, only its raster differs, in that part.
    Mask {
        id: LayerId,
        mask: Option<LayerMask>,
        rect: Option<Rect>,
    },
    Step {
        id: LayerId,
        step: Step,
    },
    Replace {
        id: LayerId,
        layer: Layer,
    },
    Meta(ImageMeta),
    /// Guides to put back (0.34; first in a step's records, so they are put back after the canvas).
    Guides(Vec<Guide>),
    /// Linear light to set back.
    Linear(bool),
    /// The whole tree and the selection at a canvas size and depth.
    All {
        size: (u32, u32),
        depth: Depth,
        layers: Vec<Layer>,
        sel: Option<Raster>,
    },
    /// A selection to put back.
    Selection(Option<Raster>),
    /// Every layer and mask to move by `(dx, dy)` onto a `w` x `h` canvas holding `sel` (a crop or canvas size
    /// that dropped no pixels).
    Shift {
        w: u32,
        h: u32,
        dx: i64,
        dy: i64,
        sel: Option<Raster>,
    },
    /// An orientation to apply to the whole document (exact: undoes one).
    Orient(Orientation),
    /// Parts of a layer to move by whole pixels.
    Translate {
        id: LayerId,
        dx: i32,
        dy: i32,
        parts: Parts,
    },
    /// Parts of a layer to turn inside a box, the turned box's corner going to `to` (exact: undoes a turn).
    OrientLayer {
        id: LayerId,
        parts: Parts,
        o: Orientation,
        from: Rect,
        to: (i32, i32),
    },
    /// A record whose change maps text layers' placements (a move, a turn, a crop or canvas size, an orientation),
    /// with those text layers as they are to be once it is applied: put back exactly (an inverse map need not undo
    /// a placement to the last bit).
    Texts {
        inner: Box<Rec>,
        texts: Vec<(LayerId, TextLayer)>,
    },
    /// A painted raster (or mask) to put back with its offset; only `marks` (canvas rectangles) differ.
    Paint {
        id: LayerId,
        mask: bool,
        raster: Raster,
        x: i32,
        y: i32,
        marks: Vec<Rect>,
    },
}

impl Rec {
    /// Folds a later record of the same layer into this earlier one (both made by consecutive changes), keeping
    /// what this one puts back: true when it could.
    fn absorb(&mut self, later: &Rec) -> bool {
        fn grow(a: &mut Option<Rect>, b: &Option<Rect>) {
            *a = match (*a, b) {
                (Some(x), Some(y)) => Some(bbox(x, *y)),
                _ => None,
            };
        }
        match (self, later) {
            (Rec::Settings { id: a, .. }, Rec::Settings { id: b, .. })
            | (Rec::Offset { id: a, .. }, Rec::Offset { id: b, .. })
            | (Rec::Step { id: a, .. }, Rec::Step { id: b, .. }) => *a == *b,
            (Rec::Meta(_), Rec::Meta(_))
            | (Rec::Selection(_), Rec::Selection(_))
            | (Rec::Guides(_), Rec::Guides(_)) => true,
            (Rec::Paint { id: a, mask: m, marks, .. }, Rec::Paint { id: b, mask: n, marks: more, .. })
                if *a == *b && *m == *n =>
            {
                for r in more {
                    if !marks.contains(r) {
                        marks.push(*r);
                    }
                }
                true
            }
            (Rec::Raster { id: a, raster, rect }, Rec::Raster { id: b, raster: r2, rect: q }) if *a == *b => {
                // a size change in between must mark the whole layer when undone
                if (raster.width(), raster.height()) != (r2.width(), r2.height()) {
                    *rect = None;
                }
                grow(rect, q);
                true
            }
            (Rec::Mask { id: a, mask, rect }, Rec::Mask { id: b, mask: m2, rect: q }) if *a == *b => {
                let same_shape = match (mask.as_ref(), m2.as_ref()) {
                    (Some(x), Some(y)) => {
                        (x.raster.width(), x.raster.height(), x.x, x.y, x.reveal_outside, x.enabled)
                            == (y.raster.width(), y.raster.height(), y.x, y.y, y.reveal_outside, y.enabled)
                    }
                    _ => false,
                };
                if !same_shape {
                    *rect = None;
                }
                grow(rect, q);
                true
            }
            _ => false,
        }
    }

    /// Every raster the record keeps.
    fn rasters<'a>(&'a self, out: &mut Vec<&'a Raster>) {
        fn layer<'a>(l: &'a Layer, out: &mut Vec<&'a Raster>) {
            if let Some((raster, _, _)) = l.content.placed() {
                out.push(raster);
            }
            if let Some(m) = &l.mask {
                out.push(&m.raster);
            }
            for c in l.children() {
                layer(c, out);
            }
        }
        match self {
            Rec::Put { layer: l, .. } | Rec::Replace { layer: l, .. } => layer(l, out),
            Rec::All { layers, sel, .. } => {
                layers.iter().for_each(|l| layer(l, out));
                out.extend(sel);
            }
            Rec::Selection(Some(s)) | Rec::Shift { sel: Some(s), .. } => out.push(s),
            Rec::Raster { raster, .. } | Rec::Paint { raster, .. } => out.push(raster),
            Rec::Mask { mask: Some(m), .. } => out.push(&m.raster),
            Rec::Texts { inner, texts } => {
                inner.rasters(out);
                out.extend(texts.iter().filter_map(|(_, t)| t.drawn().map(|d| d.0)));
            }
            _ => {}
        }
    }

    /// The bytes of every font the record keeps.
    fn fonts<'a>(&'a self, out: &mut Vec<&'a Arc<[u8]>>) {
        match self {
            Rec::Put { layer: l, .. } | Rec::Replace { layer: l, .. } => layer_fonts(l, out),
            Rec::All { layers, .. } => layers.iter().for_each(|l| layer_fonts(l, out)),
            Rec::Texts { inner, texts } => {
                inner.fonts(out);
                out.extend(texts.iter().flat_map(|(_, t)| t.fonts.iter().map(|f| f.font.shared())));
            }
            _ => {}
        }
    }

    /// The bytes counted for the record besides its tiles.
    fn overhead(&self) -> u64 {
        fn layer(l: &Layer) -> u64 {
            let text = if let Content::Text(t) = &l.content { t.text.text().len() as u64 } else { 0 };
            NODE_BYTES + l.name.len() as u64 + text + l.children().iter().map(layer).sum::<u64>()
        }
        REC_BYTES
            + match self {
                Rec::Put { layer: l, .. } | Rec::Replace { layer: l, .. } => layer(l),
                Rec::All { layers, .. } => layers.iter().map(layer).sum(),
                Rec::Settings { s, .. } => s.name.len() as u64,
                Rec::Meta(m) => meta_bytes(m),
                Rec::Guides(g) => 16 * g.len() as u64,
                Rec::Paint { marks, .. } => 16 * marks.len() as u64,
                Rec::Texts { inner, texts } => {
                    inner.overhead() + texts.iter().map(|(_, t)| NODE_BYTES + t.text.text().len() as u64).sum::<u64>()
                }
                _ => 0,
            }
    }
}

/// The bytes of a metadata's variable parts.
fn meta_bytes(m: &ImageMeta) -> u64 {
    let icc = m.icc.as_ref().map_or(0, |p| p.name.len() + p.data.len());
    let text: usize =
        m.text.iter().map(|t| t.key.len() + t.value.len() + t.language.len() + t.translated_key.len() + 16).sum();
    let chunks: usize = m.png_chunks.iter().map(|c| c.data.len() + 16).sum();
    let segs: usize = m.jpeg_segments.iter().map(|c| c.data.len() + 16).sum();
    (icc + text + chunks + segs + m.exif.as_ref().map_or(0, Vec::len)) as u64
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    name: String,
    merge: Option<String>,
    recs: Vec<Rec>,
    bytes: u64,
    /// The history's [`state`](History::state) before and after the step.
    pub(super) before: u64,
    pub(super) after: u64,
}

/// Every history's states are numbered from one counter, so no two histories share a number.
static STATES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn new_state() -> u64 {
    STATES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A document with its history of changes (see the [module documentation](super) and the editor guide).
///
/// Every change goes through the history: the methods named as [`Document`]'s ([`push`](History::push),
/// [`insert`](History::insert), [`edit`](History::edit), [`edit_pixels`](History::edit_pixels), ...) or
/// [`apply`](History::apply) with a [`Command`]. A change made outside a step is a step of its own, named after
/// it; [`begin`](History::begin) and [`end`](History::end) put several changes into one named step. Undo and redo
/// go step by step, and mark the canvas tiles they change, so a [`Renderer`] redraws only those. Changes that
/// change nothing (settings set to what they are) make no step.
///
/// Inside a step, a layer's raster (or mask) is kept once, as it was before the step's first change to it: a
/// stroke of many small writes ([`Command::WritePixels`]) costs the tiles it touched, once. A step begun with
/// [`begin_merging`](History::begin_merging) continues the newest step when that has the same merge key (for a
/// slider dragged in many changes, say).
///
/// ```
/// use brightkiln::imaging::doc::{Document, History, Layer};
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
///
/// let doc = Document::new(4, 4, Depth::U8).unwrap();
/// let mut h = History::new(doc.clone(), Default::default());
/// let red = Raster::from_bytes(2, 2, PixelFormat::RGBA8, &[255, 0, 0, 255].repeat(4)).unwrap();
/// let id = h.push(Layer::pixels("red", red)).unwrap();
/// h.begin("fade");
/// h.edit(id, |l| l.opacity = 0.5).unwrap();
/// h.edit(id, |l| l.name = "faded".into()).unwrap();
/// h.end().unwrap();
/// assert_eq!(h.undo_name(), Some("fade"));
/// assert!(h.undo().unwrap() && h.undo().unwrap());
/// assert_eq!(*h.document(), doc);
/// assert!(h.redo().unwrap());
/// assert_eq!(h.document().layer(id).unwrap().name, "red");
/// ```
#[derive(Clone, Debug)]
pub struct History {
    pub(super) doc: Document,
    limits: HistoryLimits,
    pub(super) tracking: bool,
    pub(super) undo: VecDeque<Entry>,
    /// The next step to redo is the last.
    pub(super) redo: Vec<Entry>,
    open: Option<Entry>,
    /// What was left to redo when the open step first changed something: dropped when the step ends, put back
    /// when it is cancelled.
    stash: Option<Vec<Entry>>,
    /// How many records of the open step come from before it was opened (a merged step reopened).
    open_from: usize,
    nest: usize,
    oversize: u64,
    /// The script being recorded.
    pub(super) rec: Option<Recorder>,
    /// Threads the tools use (0: one per core).
    threads: usize,
    /// The live stroke.
    live: Option<Box<Engine>>,
    /// The cancel flag of the newest preview started by [`History::preview`].
    previewing: Option<Arc<AtomicBool>>,
    /// The number naming the document's state ([`History::state`]), and the one it had when made.
    pub(super) state: u64,
    pub(super) start: u64,
    /// The state when the open step was opened (put back when it is cancelled).
    open_state: u64,
    /// A finished preview's pixels, while [`History::apply_preview`] applies its filter.
    ready: Option<Box<super::filter::Ready>>,
}

type Done = (Vec<Rec>, Option<LayerId>);

impl History {
    /// A history of `doc`, holding no steps yet.
    pub fn new(mut doc: Document, limits: HistoryLimits) -> History {
        doc.cache = Some(super::RenderCache::default());
        let state = new_state();
        History {
            state,
            start: state,
            open_state: state,
            doc,
            limits,
            tracking: true,
            undo: VecDeque::new(),
            redo: Vec::new(),
            open: None,
            stash: None,
            open_from: 0,
            nest: 0,
            oversize: 0,
            rec: None,
            threads: 0,
            live: None,
            previewing: None,
            ready: None,
        }
    }

    /// Sets how many threads the selection and painting tools use (0, the default: one per core). Results never
    /// depend on it.
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads;
    }

    /// The tools' thread count ([`History::set_threads`]).
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// A number naming the document's state: each change gives a new one (no other state of any history has it),
    /// and undo and redo give back the number the state they return to had, so an app keeps the number of the
    /// state it saved and compares (an unsaved document is one whose state is not the saved one). Steps dropped by
    /// the limits and [`clear`](History::clear) change nothing here; a live stroke changes it when it ends, and a
    /// history without steps (C and Python's with their history off) still gives each change a new number.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, History, Layer};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut h = History::new(Document::new(4, 4, Depth::U8).unwrap(), Default::default());
    /// let saved = h.state();
    /// let id = h.push(Layer::pixels("dot", Raster::new(1, 1, PixelFormat::RGBA8).unwrap())).unwrap();
    /// let changed = h.state();
    /// assert_ne!(changed, saved);
    /// h.undo().unwrap();
    /// assert_eq!(h.state(), saved);
    /// h.redo().unwrap();
    /// assert_eq!(h.state(), changed);
    /// h.edit(id, |l| l.opacity = 1.0).unwrap(); // changes nothing: no new state
    /// assert_eq!(h.state(), changed);
    /// ```
    pub fn state(&self) -> u64 {
        self.state
    }

    /// A document changed through the history's calls but keeping no steps (the C and Python documents with their
    /// history off).
    pub(crate) fn untracked(doc: Document) -> History {
        let mut h = History::new(doc, HistoryLimits::default());
        h.tracking = false;
        h
    }

    /// Starts keeping steps with these limits (when already, only changes the limits).
    pub(crate) fn track(&mut self, limits: HistoryLimits) {
        self.tracking = true;
        self.set_limits(limits);
    }

    /// Stops keeping steps, dropping every step (the open one too; its changes stay).
    pub(crate) fn untrack(&mut self) {
        self.clear();
        self.stash = None;
        self.open = None;
        self.nest = 0;
        self.tracking = false;
    }

    /// Whether steps are kept.
    pub(crate) fn tracking(&self) -> bool {
        self.tracking
    }

    /// The document as it is now.
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// The document, the history dropped.
    pub fn into_document(mut self) -> Document {
        self.doc.cache = None;
        self.doc
    }

    /// The cache the tools read the merged image through (the magic wand, colour range and the fill sampling the
    /// merged image, the clone stamp's merged source, picking a colour): a [`RenderCache`](super::RenderCache) of the
    /// default budget, made with the history. Give it to a [`Renderer`](super::Renderer) (or a view) to share its
    /// tiles; the tools' results do not depend on it.
    pub fn render_cache(&self) -> &super::RenderCache {
        self.doc.cache.as_ref().expect("a history's document has a cache")
    }

    /// Makes the tools read the merged image through `cache` (shared with a renderer that draws the document, say).
    pub fn set_render_cache(&mut self, cache: super::RenderCache) {
        self.doc.cache = Some(cache);
    }

    /// The limits.
    pub fn limits(&self) -> HistoryLimits {
        self.limits
    }

    /// Changes the limits, dropping the oldest steps until the history fits them.
    pub fn set_limits(&mut self, limits: HistoryLimits) {
        self.flush(None);
        self.limits = limits;
        self.log_entry(Entry2::Limits(limits));
        self.account();
    }

    /// Drops every step to undo and redo (an open step stays open).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    // ------------------------------------------------------------------ changes

    /// Applies a command, as a step of its own unless a step is open; gives the id of the layer it added
    /// ([`Command::Insert`], [`Command::Duplicate`]). Fails, changing nothing, as the document's method fails.
    pub fn apply(&mut self, cmd: Command) -> Result<Option<LayerId>, ImagingError> {
        self.idle()?;
        self.flush(write_key(&cmd));
        let before = self.doc.next_id;
        let name = cmd.name();
        let logged = self.rec.is_some().then(|| cmd.clone());
        let (recs, id) = self.exec(cmd)?;
        let changed = !recs.is_empty();
        self.keep(name, recs);
        if let (true, Some(c)) = (changed, logged) {
            self.log(name, before, vec![logged_of(c, id)]);
        }
        Ok(id)
    }

    /// Applies commands in order as one step named `name` (or as part of the open step), giving each one's
    /// result; when one fails, those before it are undone and nothing is kept.
    pub fn apply_all(&mut self, name: &str, cmds: Vec<Command>) -> Result<Vec<Option<LayerId>>, ImagingError> {
        self.idle()?;
        self.flush(None);
        let before = self.doc.next_id;
        let mut all = Vec::new();
        let mut ids = Vec::with_capacity(cmds.len());
        let mut logged = Vec::new();
        for c in cmds {
            let copy = self.rec.is_some().then(|| c.clone());
            match self.exec(c) {
                Ok((recs, id)) => {
                    if let (false, Some(c)) = (recs.is_empty(), copy) {
                        logged.push(logged_of(c, id));
                    }
                    all.extend(recs);
                    ids.push(id);
                }
                Err(e) => {
                    self.revert(all)?;
                    return Err(e);
                }
            }
        }
        self.keep(name, all);
        self.log(name, before, logged);
        Ok(ids)
    }

    /// [`Document::push`] as a command.
    pub fn push(&mut self, layer: Layer) -> Result<LayerId, ImagingError> {
        let index = self.doc.layers().len();
        self.insert(None, index, layer)
    }

    /// [`Document::insert`] as a command.
    pub fn insert(&mut self, parent: Option<LayerId>, index: usize, layer: Layer) -> Result<LayerId, ImagingError> {
        Ok(self.apply(Command::Insert { parent, index, layer })?.expect("an added layer"))
    }

    /// [`Document::remove`] as a command.
    pub fn remove(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.apply(Command::Remove(id)).map(|_| ())
    }

    /// [`Document::move_layer`] as a command.
    pub fn move_layer(&mut self, id: LayerId, parent: Option<LayerId>, index: usize) -> Result<(), ImagingError> {
        self.apply(Command::Move { id, parent, index }).map(|_| ())
    }

    /// [`Document::duplicate`] as a command.
    pub fn duplicate(&mut self, id: LayerId) -> Result<LayerId, ImagingError> {
        Ok(self.apply(Command::Duplicate(id))?.expect("an added layer"))
    }

    /// [`Document::set_meta`] as a command.
    pub fn set_meta(&mut self, meta: ImageMeta) -> Result<(), ImagingError> {
        self.apply(Command::SetMeta(meta)).map(|_| ())
    }

    /// [`Document::assign_profile`] as a command (a step that marks no tiles, except in linear light).
    pub fn assign_profile(&mut self, p: Option<&Profile>) -> Result<(), ImagingError> {
        self.apply(Command::AssignProfile(p.cloned())).map(|_| ())
    }

    /// [`Document::convert_profile`] as a command, on the history's threads.
    pub fn convert_profile(&mut self, to: &Profile) -> Result<(), ImagingError> {
        self.apply(Command::ConvertProfile(to.clone())).map(|_| ())
    }

    /// [`Document::set_linear_light`] as a command (no step when the setting is already so).
    pub fn set_linear_light(&mut self, on: bool) -> Result<(), ImagingError> {
        self.apply(Command::SetLinearLight(on)).map(|_| ())
    }

    /// [`Document::set_guides`] as a command (no step when the guides are already so).
    pub fn set_guides(&mut self, guides: Vec<Guide>) -> Result<(), ImagingError> {
        self.apply(Command::SetGuides(guides)).map(|_| ())
    }

    /// [`Document::set_depth`] as a command.
    pub fn set_depth(&mut self, depth: Depth) -> Result<(), ImagingError> {
        self.apply(Command::SetDepth(depth)).map(|_| ())
    }

    /// [`Document::select`] as a command (a step named after the op: `"select rectangle"`, `"magic wand"`, ...).
    pub fn select(&mut self, op: SelectOp, combine: Combine) -> Result<(), ImagingError> {
        self.apply(Command::Select { op, combine }).map(|_| ())
    }

    /// [`Document::selection_to_mask`] as a command.
    pub fn selection_to_mask(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.apply(Command::SelectionToMask(id)).map(|_| ())
    }

    /// [`Document::selection_to_alpha`] as a command.
    pub fn selection_to_alpha(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.apply(Command::SelectionToAlpha(id)).map(|_| ())
    }

    /// [`Document::crop`] as a command (a step named `"crop"`). Without `delete` the step keeps no pixels.
    pub fn crop(&mut self, rect: Rect, delete: bool) -> Result<(), ImagingError> {
        self.apply(Command::Crop { rect: Some(rect), delete }).map(|_| ())
    }

    /// [`Document::crop_to_selection`] as a command (a step named `"crop"`).
    pub fn crop_to_selection(&mut self, delete: bool) -> Result<(), ImagingError> {
        self.apply(Command::Crop { rect: None, delete }).map(|_| ())
    }

    /// [`Document::canvas_size`] as a command (a step named `"canvas size"`).
    pub fn canvas_size(&mut self, w: u32, h: u32, anchor: Anchor, delete: bool) -> Result<(), ImagingError> {
        self.apply(Command::CanvasSize { w, h, anchor, delete }).map(|_| ())
    }

    /// [`Document::image_size`] as a command (a step named `"image size"`), on the history's threads.
    pub fn image_size(&mut self, w: u32, h: u32, how: &Resampling) -> Result<(), ImagingError> {
        self.apply(Command::ImageSize { w, h, how: *how }).map(|_| ())
    }

    /// [`Document::orient`] as a command (a step named `"rotate canvas 90"`, `"flip canvas horizontal"`, ...),
    /// which keeps no pixels: undoing it turns the document back.
    pub fn orient(&mut self, o: Orientation) -> Result<(), ImagingError> {
        self.apply(Command::Orient(o)).map(|_| ())
    }

    /// [`Document::rotate`] as a command (a step named `"rotate canvas"`), on the history's threads; a multiple of
    /// 90° keeps no pixels, as [`History::orient`].
    pub fn rotate(&mut self, degrees: f64, how: &Resampling) -> Result<(), ImagingError> {
        self.apply(Command::Rotate { degrees, how: *how }).map(|_| ())
    }

    /// [`Document::translate`] as a command (a step named `"move"`), which keeps no pixels.
    pub fn translate(&mut self, id: LayerId, dx: i32, dy: i32, parts: Parts) -> Result<(), ImagingError> {
        self.apply(Command::Translate { id, dx, dy, parts }).map(|_| ())
    }

    /// [`Document::transform`] as a command (a step named `"free transform"`), on the history's threads; the
    /// step keeps the layer as it was (a whole-pixel move keeps no pixels, as [`History::translate`]).
    pub fn transform(
        &mut self,
        id: LayerId,
        map: &Projective,
        how: &Resampling,
        parts: Parts,
    ) -> Result<(), ImagingError> {
        self.apply(Command::Transform { id, map: *map, how: *how, parts }).map(|_| ())
    }

    /// [`Document::orient_layer`] as a command (a step named `"flip layer horizontal"`, `"rotate layer 90"`, ...),
    /// which keeps no pixels.
    pub fn orient_layer(&mut self, id: LayerId, orientation: Orientation, parts: Parts) -> Result<(), ImagingError> {
        self.apply(Command::OrientLayer { id, orientation, parts }).map(|_| ())
    }

    /// [`Document::move_selected`] as a command (a step named `"move selection contents"`), on the history's
    /// threads; the step keeps the tiles it changed and the old selection.
    pub fn move_selected(&mut self, id: LayerId, mask: bool, dx: i32, dy: i32) -> Result<(), ImagingError> {
        self.apply(Command::MoveSelected { id, mask, dx, dy }).map(|_| ())
    }

    /// [`Document::transform_selected`] as a command (a step named `"transform selection contents"`), on the
    /// history's threads; the step keeps the tiles it changed and the old selection.
    pub fn transform_selected(
        &mut self,
        id: LayerId,
        mask: bool,
        map: &Projective,
        how: &Resampling,
    ) -> Result<(), ImagingError> {
        self.apply(Command::TransformSelected { id, mask, map: *map, how: *how }).map(|_| ())
    }

    /// [`Document::set_text`] as a step (`"edit text"`).
    pub fn set_text(&mut self, id: LayerId, text: TextLayer) -> Result<(), ImagingError> {
        self.apply(Command::SetText { id, text }).map(|_| ())
    }

    /// [`Document::rasterize`] as a step (`"rasterize"`).
    pub fn rasterize(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.apply(Command::Rasterize(id)).map(|_| ())
    }

    /// [`Document::merge`] as a step (`"merge layers"`), drawn on the history's threads; the step keeps the
    /// layers merged. Returns the merged layer's id.
    pub fn merge(&mut self, layers: &[LayerId], name: &str) -> Result<LayerId, ImagingError> {
        let id = self.apply(Command::Merge { layers: layers.to_vec(), name: name.to_string() })?;
        id.ok_or_else(|| ImagingError::invalid("the merge made no layer"))
    }

    /// Merges a layer with the one right below it in its stack, the result named after the lower one (a step
    /// `"merge layers"`). Fails when nothing is below it.
    pub fn merge_down(&mut self, id: LayerId) -> Result<LayerId, ImagingError> {
        let (parent, i) = self.doc.location(id).ok_or_else(|| no_layer(id))?;
        let below = match (i, parent) {
            (0, _) => None,
            (_, None) => self.doc.layers().get(i - 1),
            (_, Some(g)) => self.doc.layer(g).and_then(|g| g.children().get(i - 1)),
        };
        let Some(below) = below else {
            return Err(ImagingError::invalid(format!("layer {} has no layer below it", id.get())));
        };
        let (b, name) = (below.id(), below.name.clone());
        self.merge(&[b, id], &name)
    }

    /// Merges the visible layers of the document's own stack into one (a step `"merge layers"`), the hidden ones
    /// left as they are; the result is named after the lowest. Fails when none is visible.
    pub fn merge_visible(&mut self) -> Result<LayerId, ImagingError> {
        let shown: Vec<&Layer> = self.doc.layers().iter().filter(|l| l.visible).collect();
        let Some(first) = shown.first() else { return Err(ImagingError::invalid("no layer is visible")) };
        let name = first.name.clone();
        let ids: Vec<LayerId> = shown.iter().map(|l| l.id()).collect();
        self.merge(&ids, &name)
    }

    /// Flattens the document into one layer named `"Background"`: hidden layers of its own stack are removed and
    /// the rest merged (one step `"flatten"`). Fails when no layer is visible.
    pub fn flatten(&mut self) -> Result<LayerId, ImagingError> {
        let mut cmds: Vec<Command> =
            self.doc.layers().iter().filter(|l| !l.visible).map(|l| Command::Remove(l.id())).collect();
        let shown: Vec<LayerId> = self.doc.layers().iter().filter(|l| l.visible).map(Layer::id).collect();
        if shown.is_empty() {
            return Err(ImagingError::invalid("no layer is visible"));
        }
        cmds.push(Command::Merge { layers: shown, name: "Background".into() });
        let ids = self.apply_all("flatten", cmds)?;
        ids.last().copied().flatten().ok_or_else(|| ImagingError::invalid("the merge made no layer"))
    }

    /// [`Document::group_layers`] as a step (`"group layers"`). Returns the group's id.
    pub fn group_layers(&mut self, layers: &[LayerId], name: &str) -> Result<LayerId, ImagingError> {
        let id = self.apply(Command::Group { layers: layers.to_vec(), name: name.to_string() })?;
        id.ok_or_else(|| ImagingError::invalid("the group was not made"))
    }

    /// [`Document::ungroup`] as a step (`"ungroup"`).
    pub fn ungroup(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.apply(Command::Ungroup(id)).map(|_| ())
    }

    /// [`Document::edit`] through commands: what `f` changed becomes [`Command::SetSettings`],
    /// [`Command::SetOffset`], [`Command::WritePixels`] (the tiles of the raster that changed), [`Command::SetMask`]
    /// or [`Command::WriteMask`], [`Command::SetStep`] and [`Command::SetText`]; a change of kind or of the layers in
    /// a group becomes [`Command::Replace`]. One step named `"edit layer"` (`"edit text"` when only a text layer's
    /// text or settings changed) unless a step is open.
    pub fn edit(&mut self, id: LayerId, f: impl FnOnce(&mut Layer)) -> Result<(), ImagingError> {
        self.idle()?;
        let old = self.doc.layer(id).ok_or_else(|| no_layer(id))?;
        let mut new = old.clone();
        f(&mut new);
        new.id = id;
        let cmds = self.diff(old, new)?;
        // a change of a text layer's text or settings alone is the step set_text makes
        let name = if matches!(cmds.as_slice(), [Command::SetText { .. }]) { "edit text" } else { "edit layer" };
        self.apply_all(name, cmds).map(|_| ())
    }

    /// [`Document::edit_pixels`] as a command (one step named `"paint"` unless a step is open).
    pub fn edit_pixels(
        &mut self,
        id: LayerId,
        rect: Rect,
        f: impl FnOnce(&mut Raster) -> Result<(), ImagingError>,
    ) -> Result<(), ImagingError> {
        self.idle()?;
        self.flush(Some((id, false)));
        let old = match self.doc.layer(id).map(|l| &l.content) {
            Some(Content::Pixels { raster, .. }) => raster.clone(),
            Some(_) => return Err(ImagingError::invalid("the layer holds no pixels")),
            None => return Err(no_layer(id)),
        };
        self.doc.edit_pixels(id, rect, f)?;
        if pixels_of(&self.doc, id).is_ok_and(|new| *new == old) {
            // nothing changed: no step (as a script would play it)
            return Ok(());
        }
        if self.rec.is_some() {
            if let Ok(new) = pixels_of(&self.doc, id) {
                let l = written(&old, new, id, false);
                let next = self.doc.next_id;
                self.log("paint", next, l);
            }
        }
        self.keep("paint", vec![Rec::Raster { id, raster: old, rect: Some(rect) }]);
        Ok(())
    }

    /// [`Document::edit_mask`] as a command (one step named `"paint mask"` unless a step is open).
    pub fn edit_mask(
        &mut self,
        id: LayerId,
        rect: Rect,
        f: impl FnOnce(&mut Raster) -> Result<(), ImagingError>,
    ) -> Result<(), ImagingError> {
        self.idle()?;
        self.flush(Some((id, true)));
        let old = self.doc.layer(id).ok_or_else(|| no_layer(id))?.mask.clone();
        let Some(om) = &old else {
            return Err(ImagingError::invalid(format!("layer {} has no mask", id.0)));
        };
        self.doc.edit_mask(id, rect, f)?;
        if self.doc.layer(id).and_then(|l| l.mask.as_ref()).is_some_and(|m| m.raster == om.raster) {
            return Ok(());
        }
        if self.rec.is_some() {
            if let Some(m) = self.doc.layer(id).and_then(|l| l.mask.as_ref()) {
                let l = written(&om.raster, &m.raster, id, true);
                let next = self.doc.next_id;
                self.log("paint mask", next, l);
            }
        }
        self.keep("paint mask", vec![Rec::Mask { id, mask: old, rect: Some(rect) }]);
        Ok(())
    }

    // ------------------------------------------------------------------ filters

    /// Applies a filter ([`Command::Filter`]): one step named after it ([`Filter::name`]) unless a step is open.
    /// Changing nothing makes no step.
    pub fn filter(&mut self, f: Filter) -> Result<(), ImagingError> {
        self.apply(Command::Filter(f)).map(|_| ())
    }

    /// Starts a preview of a filter on the document as it is now ([`FilterPreview::start`] on the history's
    /// threads), cancelling the previous preview this history started. Fails while a stroke is live, and for what
    /// the filter refuses.
    pub fn preview(&mut self, f: Filter, region: Option<Rect>) -> Result<FilterPreview, ImagingError> {
        self.idle()?;
        if let Some(c) = self.previewing.take() {
            c.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let p = FilterPreview::start(&self.doc, &f, region, self.threads)?;
        self.previewing = Some(p.cancel_flag());
        Ok(p)
    }

    /// Makes a finished preview its filter's step ([`History::filter`]), keeping the tiles it computed and
    /// computing the others (the same pixels as the filter alone). Waits for the preview; fails for one cancelled
    /// or failed, and when the document's target, selection or canvas changed since it started.
    pub fn apply_preview(&mut self, p: &FilterPreview) -> Result<(), ImagingError> {
        self.idle()?;
        let r = p.take(&self.doc)?;
        let f = r.filter.clone();
        self.ready = Some(r);
        let out = self.apply(Command::Filter(f));
        self.ready = None;
        out.map(|_| ())
    }

    // ------------------------------------------------------------------ strokes

    /// Paints a stroke ([`Command::Stroke`]): one step named after its tool unless a step is open.
    pub fn stroke(&mut self, s: Stroke) -> Result<(), ImagingError> {
        self.apply(Command::Stroke(s)).map(|_| ())
    }

    /// Starts a live stroke on layer `id` (its pixels, or its mask): the points come with
    /// [`stroke_add`](History::stroke_add), each call painting at once (only the canvas tiles it touches are
    /// composited and marked), and [`stroke_end`](History::stroke_end) makes the stroke one step, exactly as
    /// [`stroke`](History::stroke) with every point given would (a script records it so). While a stroke is live,
    /// every other change, undo and redo fails; [`begin`](History::begin), [`set_limits`](History::set_limits) and
    /// [`clear`](History::clear) work, and [`record`](History::record) ends the stroke first. Fails when a stroke is
    /// already live, for a locked layer, a layer without pixels (or mask) and bad brush values.
    pub fn stroke_begin(
        &mut self,
        id: LayerId,
        mask: bool,
        tool: StrokeTool,
        brush: Brush,
    ) -> Result<(), ImagingError> {
        self.idle()?;
        let e = Engine::new(&self.doc, id, mask, &tool, &brush, self.threads)?;
        self.flush(None);
        self.live = Some(Box::new(e));
        Ok(())
    }

    /// Adds points to the live stroke and paints them. Fails, changing nothing, when no stroke is live, for bad
    /// points (coordinates not finite or past 2²⁴, a pressure outside 0 to 1) and past the limits (2²⁰ points,
    /// 2²⁴ dabs, 2³⁴ pixels of dabs in all); the stroke stays live.
    pub fn stroke_add(&mut self, points: &[StrokePoint]) -> Result<(), ImagingError> {
        let Some(e) = self.live.as_mut() else {
            return Err(ImagingError::invalid("no stroke is live"));
        };
        let fmt = if e.p.mask { self.doc.mask_format() } else { self.doc.format() };
        // the document gives its raster up while it is painted (so its tiles are not copied again)
        let placeholder = (Raster::shell(0, 0, fmt)?.with_tiles(Vec::new()), 0, 0);
        let mut cur = self.doc.put_target(e.p.id, e.p.mask, placeholder, &[])?;
        let r = e.add(points, &mut cur);
        let marks = r.as_deref().unwrap_or(&[]);
        self.doc.put_target(e.p.id, e.p.mask, cur, marks)?;
        r.map(|_| ())
    }

    /// Ends the live stroke: one step named after its tool (`"brush"`, `"eraser"`, `"clone stamp"`) unless a step is
    /// open, none when it changed nothing. Fails when no stroke is live.
    pub fn stroke_end(&mut self) -> Result<(), ImagingError> {
        let Some(e) = self.live.take() else {
            return Err(ImagingError::invalid("no stroke is live"));
        };
        let cur = self.doc.target(e.p.id, e.p.mask)?;
        if !e.changed(&cur) {
            // nothing painted: the layer gets its own tiles back
            self.doc.put_target(e.p.id, e.p.mask, e.p.base.clone(), &[])?;
            return Ok(());
        }
        let name = e.name();
        let before = self.doc.next_id;
        let (raster, x, y) = e.p.base.clone();
        self.keep(name, vec![Rec::Paint { id: e.p.id, mask: e.p.mask, raster, x, y, marks: e.marks() }]);
        if self.rec.is_some() {
            self.log(name, before, vec![Logged::Cmd(Box::new(Command::Stroke(e.stroke())), None)]);
        }
        Ok(())
    }

    /// Ends the live stroke leaving the layer as it was before it. Fails when no stroke is live.
    pub fn stroke_cancel(&mut self) -> Result<(), ImagingError> {
        let Some(e) = self.live.take() else {
            return Err(ImagingError::invalid("no stroke is live"));
        };
        self.doc.put_target(e.p.id, e.p.mask, e.p.base.clone(), &e.marks())?;
        Ok(())
    }

    /// Whether a stroke is live.
    pub fn stroke_active(&self) -> bool {
        self.live.is_some()
    }

    /// Fails while a stroke is live.
    fn idle(&self) -> Result<(), ImagingError> {
        if self.live.is_some() {
            Err(ImagingError::invalid("a stroke is live: end or cancel it first"))
        } else {
            Ok(())
        }
    }

    // ------------------------------------------------------------------ steps

    /// Opens a step named `name`: every change until [`end`](History::end) goes into it. Inside an open step it
    /// only counts one more `end` to come (the outer step's name is kept).
    pub fn begin(&mut self, name: &str) {
        self.open_step(name, None);
    }

    /// [`begin`](History::begin), but when no step is open, nothing is left to redo and the newest step has the
    /// same merge key, that step is opened again and continued (its name becomes `name`).
    pub fn begin_merging(&mut self, name: &str, key: &str) {
        self.open_step(name, Some(key));
    }

    fn open_step(&mut self, name: &str, key: Option<&str>) {
        self.nest += 1;
        if self.nest > 1 {
            return;
        }
        let again = key.is_some()
            && self.redo.is_empty()
            && self.undo.back().is_some_and(|s| s.merge.as_deref() == key && self.tracking);
        let mut e = if again {
            self.undo.pop_back().expect("checked")
        } else {
            let st = self.state;
            Entry {
                name: String::new(),
                merge: key.map(str::to_string),
                recs: Vec::new(),
                bytes: 0,
                before: st,
                after: st,
            }
        };
        e.name = name.to_string();
        self.open_state = self.state;
        self.open_from = e.recs.len();
        self.open = Some(e);
        self.log_open(name, key);
    }

    /// Ends the open step (one `end` per [`begin`](History::begin)). A step that changed nothing is not kept.
    /// Fails when no step is open.
    pub fn end(&mut self) -> Result<(), ImagingError> {
        self.idle()?;
        if self.nest == 0 {
            return Err(ImagingError::invalid("no step is open"));
        }
        self.nest -= 1;
        if self.nest == 0 {
            self.close_open();
        }
        Ok(())
    }

    /// Undoes the changes of the open step (all of it, however many `begin`s opened it) and closes it, leaving
    /// the history as it was before the step (a merged step opened again keeps what it had before, and what was
    /// left to redo is there again). Fails when no step is open.
    pub fn cancel(&mut self) -> Result<(), ImagingError> {
        self.idle()?;
        if self.nest == 0 {
            return Err(ImagingError::invalid("no step is open"));
        }
        self.nest = 0;
        self.log_close(false);
        let mut e = self.open.take().expect("an open step");
        let new = e.recs.split_off(self.open_from);
        let r = self.revert(new);
        self.state = self.open_state;
        e.after = self.open_state;
        if !e.recs.is_empty() {
            self.undo.push_back(e);
        }
        if let Some(redo) = self.stash.take() {
            self.redo = redo;
        }
        self.account();
        r
    }

    /// Whether a step is open.
    pub fn in_step(&self) -> bool {
        self.nest > 0
    }

    /// Ends the open step if there is one, then undoes the newest step: false when there was none.
    pub fn undo(&mut self) -> Result<bool, ImagingError> {
        self.idle()?;
        self.end_all();
        let Some(mut e) = self.undo.pop_back() else { return Ok(false) };
        let mut inv = Vec::with_capacity(e.recs.len());
        for r in std::mem::take(&mut e.recs).into_iter().rev() {
            match self.swap(r) {
                Ok(i) => inv.push(i),
                Err(err) => return Err(self.broken(err)),
            }
        }
        inv.reverse();
        e.recs = inv;
        self.state = e.before;
        self.redo.push(e);
        self.account();
        self.log_entry(Entry2::Undo);
        Ok(true)
    }

    /// Ends the open step if there is one (which leaves nothing to redo when it changed anything), then redoes the
    /// step undone last: false when there was none.
    pub fn redo(&mut self) -> Result<bool, ImagingError> {
        self.idle()?;
        self.end_all();
        let Some(mut e) = self.redo.pop() else { return Ok(false) };
        let mut inv = Vec::with_capacity(e.recs.len());
        for r in std::mem::take(&mut e.recs) {
            match self.swap(r) {
                Ok(i) => inv.push(i),
                Err(err) => return Err(self.broken(err)),
            }
        }
        e.recs = inv;
        self.state = e.after;
        self.undo.push_back(e);
        self.account();
        self.log_entry(Entry2::Redo);
        Ok(true)
    }

    /// Whether there is a step to undo (an open step counts once it changed something).
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.open.as_ref().is_some_and(|e| !e.recs.is_empty())
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The name of the step [`undo`](History::undo) would undo (the open step's, when it changed something).
    pub fn undo_name(&self) -> Option<&str> {
        match &self.open {
            Some(e) if !e.recs.is_empty() => Some(&e.name),
            _ => self.undo.back().map(|e| e.name.as_str()),
        }
    }

    /// The name of the step [`redo`](History::redo) would redo.
    pub fn redo_name(&self) -> Option<&str> {
        self.redo.last().map(|e| e.name.as_str())
    }

    /// The steps kept, in the order they were made: those to undo (oldest first), then those to redo (the next
    /// first). The first [`undo_count`](History::undo_count) are the ones to undo. An open step is not listed.
    pub fn steps(&self) -> Vec<StepInfo> {
        self.undo
            .iter()
            .chain(self.redo.iter().rev())
            .map(|e| StepInfo { name: e.name.clone(), bytes: e.bytes })
            .collect()
    }

    /// How many steps there are to undo (an open step not counted).
    pub fn undo_count(&self) -> usize {
        self.undo.len()
    }

    /// How many steps there are to redo.
    pub fn redo_count(&self) -> usize {
        self.redo.len()
    }

    /// The bytes counted for the steps kept (an open step is counted once it ends).
    pub fn bytes(&self) -> u64 {
        self.undo.iter().chain(&self.redo).map(|e| e.bytes).sum()
    }

    /// How many steps were dropped because each alone held more than [`HistoryLimits::max_bytes`].
    pub fn oversize(&self) -> u64 {
        self.oversize
    }

    // ------------------------------------------------------------------ internals

    fn end_all(&mut self) {
        if self.nest > 0 {
            self.nest = 0;
            self.close_open();
        }
    }

    fn close_open(&mut self) {
        self.log_close(true);
        self.stash = None;
        let Some(e) = self.open.take() else { return };
        if !e.recs.is_empty() {
            self.undo.push_back(e);
            self.account();
        }
    }

    /// Keeps the records of a change: into the open step, else as a step of its own.
    fn keep(&mut self, name: &str, recs: Vec<Rec>) {
        if recs.is_empty() {
            return;
        }
        let before = self.state;
        self.state = new_state();
        if !self.tracking {
            return;
        }
        let after = self.state;
        if self.open.is_some() {
            if self.stash.is_none() {
                self.stash = Some(std::mem::take(&mut self.redo));
            }
        } else {
            self.redo.clear();
        }
        let from = self.open_from;
        match &mut self.open {
            Some(e) => {
                e.after = after;
                for r in recs {
                    let merged = e.recs.len() > from && e.recs.last_mut().is_some_and(|last| last.absorb(&r));
                    if !merged {
                        e.recs.push(r);
                    }
                }
            }
            None => {
                let mut e = Entry { name: name.to_string(), merge: None, recs: Vec::new(), bytes: 0, before, after };
                for r in recs {
                    if !e.recs.last_mut().is_some_and(|last| last.absorb(&r)) {
                        e.recs.push(r);
                    }
                }
                self.undo.push_back(e);
                self.account();
            }
        }
    }

    /// Undoes records (newest last) of changes not kept.
    fn revert(&mut self, recs: Vec<Rec>) -> Result<(), ImagingError> {
        for r in recs.into_iter().rev() {
            if let Err(e) = self.swap(r) {
                return Err(self.broken(e));
            }
        }
        Ok(())
    }

    /// A record could not be put back (only running out of memory can do that): the history is dropped.
    fn broken(&mut self, e: ImagingError) -> ImagingError {
        self.clear();
        self.stash = None;
        self.open = None;
        self.nest = 0;
        e
    }

    /// Counts each step's bytes and drops the oldest steps (then the farthest to redo) until the limits hold.
    ///
    /// A tile counts once, for the newest step holding it in dropping order, and only when the document does not
    /// hold it: dropping steps in that order then frees exactly what they count.
    pub(super) fn account(&mut self) {
        let mut held = HashMap::new();
        for r in self.doc.rasters() {
            for t in 0..r.tile_count() {
                held.insert(Arc::as_ptr(r.tile(t)) as usize, usize::MAX);
            }
        }
        for f in self.doc.fonts() {
            held.insert(Arc::as_ptr(f).cast::<u8>() as usize, usize::MAX);
        }
        let n = self.undo.len() + self.redo.len();
        let mut bytes = vec![0u64; n];
        let mut sizes: Vec<(usize, u64)> = Vec::new();
        {
            let order = self.undo.iter().chain(&self.redo);
            for (k, e) in order.enumerate() {
                let mut rs = Vec::new();
                let mut fs = Vec::new();
                for r in &e.recs {
                    bytes[k] += r.overhead();
                    r.rasters(&mut rs);
                    r.fonts(&mut fs);
                }
                for f in fs {
                    let p = Arc::as_ptr(f).cast::<u8>() as usize;
                    match held.get_mut(&p) {
                        Some(o) if *o == usize::MAX => {}
                        Some(o) => *o = k,
                        None => {
                            held.insert(p, k);
                            sizes.push((p, f.len() as u64));
                        }
                    }
                }
                for r in rs {
                    for t in 0..r.tile_count() {
                        let a = r.tile(t);
                        let p = Arc::as_ptr(a) as usize;
                        match held.get_mut(&p) {
                            Some(o) if *o == usize::MAX => {}
                            Some(o) => *o = k,
                            None => {
                                held.insert(p, k);
                                sizes.push((p, a.len() as u64));
                            }
                        }
                    }
                }
            }
        }
        for (p, s) in sizes {
            bytes[held[&p]] += s;
        }
        for (e, b) in self.undo.iter_mut().chain(self.redo.iter_mut()).zip(bytes) {
            e.bytes = b;
        }
        let mut total: u64 = self.bytes();
        while total > self.limits.max_bytes || self.undo.len() + self.redo.len() > self.limits.max_steps {
            let gone = if let Some(e) = self.undo.pop_front() {
                e
            } else if !self.redo.is_empty() {
                self.redo.remove(0)
            } else {
                break;
            };
            if self.undo.is_empty() && self.redo.is_empty() && gone.bytes > self.limits.max_bytes {
                self.oversize += 1;
            }
            total -= gone.bytes;
        }
    }

    /// Applies a command to the document: the records that undo it (none when it changed nothing) and the id of a
    /// layer it added.
    fn exec(&mut self, cmd: Command) -> Result<Done, ImagingError> {
        // guides a command changes (its own, or moved with the canvas) are put back last when undone
        let before = self.doc.guides.clone();
        let (mut recs, id) = self.exec_cmd(cmd)?;
        if self.doc.guides != before {
            recs.insert(0, Rec::Guides(before));
        }
        Ok((recs, id))
    }

    fn exec_cmd(&mut self, cmd: Command) -> Result<Done, ImagingError> {
        let d = &mut self.doc;
        Ok(match cmd {
            Command::Insert { parent, index, layer } => {
                let id = d.insert(parent, index, layer)?;
                (vec![Rec::Take(id)], Some(id))
            }
            Command::Remove(id) => {
                let (parent, index) = d.find(id)?;
                let layer = d.remove(id)?;
                (vec![Rec::Put { parent, index, layer }], None)
            }
            Command::Move { id, parent, index } => {
                let (p0, i0) = d.find(id)?;
                if (p0, i0) == (parent, index) {
                    d.check_parent(parent)?;
                    return Ok((Vec::new(), None));
                }
                d.move_layer(id, parent, index)?;
                (vec![Rec::Move { id, parent: p0, index: i0 }], None)
            }
            Command::Duplicate(id) => {
                let c = d.duplicate(id)?;
                (vec![Rec::Take(c)], Some(c))
            }
            Command::SetSettings { id, settings } => {
                let l = d.layer(id).ok_or_else(|| no_layer(id))?;
                let old = LayerSettings::of(l);
                if old.same(&settings, matches!(l.content, Content::Group { .. })) {
                    return Ok((Vec::new(), None));
                }
                d.edit(id, |l| settings.apply(l))?;
                (vec![Rec::Settings { id, s: old }], None)
            }
            Command::SetOffset { id, x, y } => {
                let (x0, y0) = match &d.layer(id).ok_or_else(|| no_layer(id))?.content {
                    Content::Pixels { x, y, .. } => (*x, *y),
                    _ => return Err(ImagingError::invalid("the layer holds no pixels")),
                };
                if (x0, y0) == (x, y) {
                    return Ok((Vec::new(), None));
                }
                d.edit(id, |l| {
                    if let Content::Pixels { x: a, y: b, .. } = &mut l.content {
                        (*a, *b) = (x, y);
                    }
                })?;
                (vec![Rec::Offset { id, x: x0, y: y0 }], None)
            }
            Command::SetPixels { id, raster } => {
                let old = pixels_of(d, id)?.clone();
                let new = if raster.format() == d.format() {
                    raster
                } else {
                    raster.convert(d.format(), &ConvertOptions::default())?
                };
                let rect = if (old.width(), old.height()) == (new.width(), new.height()) {
                    match diff_rect(&old, &new) {
                        None => return Ok((Vec::new(), None)),
                        r => r,
                    }
                } else {
                    None
                };
                let mark = rect.unwrap_or(old.bounds());
                d.edit_pixels(id, mark, |r| {
                    *r = new;
                    Ok(())
                })?;
                (vec![Rec::Raster { id, raster: old, rect }], None)
            }
            Command::WritePixels { id, x, y, pixels } => {
                let old = pixels_of(d, id)?.clone();
                let fmt = d.format();
                let rect = Rect { x, y, w: pixels.width() as i32, h: pixels.height() as i32 };
                inside(rect, &old, "the pixels")?;
                let px =
                    if pixels.format() == fmt { pixels } else { pixels.convert(fmt, &ConvertOptions::default())? };
                let stride = rect.w as usize * fmt.bytes_per_pixel();
                d.edit_pixels(id, rect, |r| r.write_rect(rect, fmt, &px.to_bytes(), stride))?;
                (vec![Rec::Raster { id, raster: old, rect: Some(rect) }], None)
            }
            Command::SetMask { id, mask } => {
                let l = d.layer(id).ok_or_else(|| no_layer(id))?;
                if l.mask == mask {
                    return Ok((Vec::new(), None));
                }
                let old = l.mask.clone();
                d.edit(id, |l| l.mask = mask)?;
                (vec![Rec::Mask { id, mask: old, rect: None }], None)
            }
            Command::WriteMask { id, x, y, pixels } => {
                let old = d.layer(id).ok_or_else(|| no_layer(id))?.mask.clone();
                let Some(m) = &old else {
                    return Err(ImagingError::invalid(format!("layer {} has no mask", id.0)));
                };
                let fmt = d.mask_format();
                let rect = Rect { x, y, w: pixels.width() as i32, h: pixels.height() as i32 };
                inside(rect, &m.raster, "the mask values")?;
                let px =
                    if pixels.format() == fmt { pixels } else { pixels.convert(fmt, &ConvertOptions::default())? };
                let stride = rect.w as usize * fmt.bytes_per_pixel();
                d.edit_mask(id, rect, |r| r.write_rect(rect, fmt, &px.to_bytes(), stride))?;
                (vec![Rec::Mask { id, mask: old, rect: Some(rect) }], None)
            }
            Command::SetStep { id, step } => {
                let old = match &d.layer(id).ok_or_else(|| no_layer(id))?.content {
                    Content::Adjustment(s) => s.clone(),
                    _ => return Err(ImagingError::invalid(format!("layer {} is not an adjustment", id.0))),
                };
                if old == step {
                    return Ok((Vec::new(), None));
                }
                d.edit(id, |l| l.content = Content::Adjustment(step))?;
                (vec![Rec::Step { id, step: old }], None)
            }
            Command::Replace { id, layer } => {
                let old = d.replace(id, layer)?;
                (vec![Rec::Replace { id, layer: old }], None)
            }
            Command::SetMeta(m) => {
                if *d.meta() == m {
                    return Ok((Vec::new(), None));
                }
                let old = d.put_meta(m);
                (vec![Rec::Meta(old)], None)
            }
            Command::AssignProfile(p) => {
                let old = d.meta.clone();
                d.assign_profile(p.as_ref())?;
                if d.meta == old {
                    return Ok((Vec::new(), None));
                }
                (vec![Rec::Meta(old)], None)
            }
            Command::ConvertProfile(p) => {
                let old = (d.meta.clone(), d.depth(), d.layers.clone(), d.sel.clone());
                d.convert_profile(&p, self.threads)?;
                let all = Rec::All { size: (d.w, d.h), depth: old.1, layers: old.2, sel: old.3 };
                (vec![all, Rec::Meta(old.0)], None)
            }
            Command::SetLinearLight(on) => {
                if on == d.linear_light() {
                    return Ok((Vec::new(), None));
                }
                d.set_linear_light(on);
                (vec![Rec::Linear(!on)], None)
            }
            Command::SetGuides(g) => {
                d.set_guides(g)?;
                (Vec::new(), None)
            }
            Command::SetDepth(depth) => {
                if depth == d.depth() {
                    return Ok((Vec::new(), None));
                }
                let old = (d.depth(), d.layers.clone(), d.sel.clone());
                d.set_depth(depth)?;
                (vec![Rec::All { size: (d.w, d.h), depth: old.0, layers: old.1, sel: old.2 }], None)
            }
            Command::Select { op, combine } => {
                let old = d.sel.clone();
                if !d.select_changed(&op, combine, self.threads)? {
                    return Ok((Vec::new(), None));
                }
                (vec![Rec::Selection(old)], None)
            }
            Command::SelectionToMask(id) => {
                let m = d.mask_from_selection(id)?;
                return self.exec(Command::SetMask { id, mask: Some(m) });
            }
            Command::SelectionToAlpha(id) => {
                let r = d.alpha_from_selection(id)?;
                return self.exec(Command::SetPixels { id, raster: r });
            }
            Command::Stroke(s) => {
                let mut e = Engine::new(d, s.id, s.mask, &s.tool, &s.brush, self.threads)?;
                if s.points.is_empty() {
                    return Err(ImagingError::invalid("a stroke has at least one point"));
                }
                let mut cur = d.target(s.id, s.mask)?;
                e.add(&s.points, &mut cur)?;
                if !e.changed(&cur) {
                    return Ok((Vec::new(), None));
                }
                let marks = e.marks();
                let (raster, x, y) = d.put_target(s.id, s.mask, cur, &marks)?;
                (vec![Rec::Paint { id: s.id, mask: s.mask, raster, x, y, marks }], None)
            }
            Command::Fill(f) => painted(d, f.id, f.mask, super::fill::fill(d, &f, self.threads)?)?,
            Command::Gradient(g) => painted(d, g.id, g.mask, super::fill::gradient(d, &g, self.threads)?)?,
            Command::Shape(s) => painted(d, s.id, s.mask, super::fill::shape(d, &s, self.threads)?)?,
            Command::Filter(f) => {
                let pre = self.ready.take();
                painted(d, f.id, f.mask, super::filter::filter(d, &f, self.threads, pre)?)?
            }
            Command::Crop { rect, delete } => {
                let r = match rect {
                    Some(r) => r,
                    None => d.selection_bounds().ok_or_else(|| ImagingError::invalid("nothing is selected"))?,
                };
                if r.w <= 0 || r.h <= 0 {
                    return Err(ImagingError::invalid("a crop keeps at least one pixel"));
                }
                let texts = d.texts_of(None, Parts::Both);
                texts_kept(reframed(d, r.w as u32, r.h as u32, -(r.x as i64), -(r.y as i64), delete)?, texts)
            }
            Command::CanvasSize { w, h, anchor, delete } => {
                super::geom::check_canvas(w, h)?;
                let (dx, dy) = anchor.place((w, h), (d.w, d.h));
                let texts = d.texts_of(None, Parts::Both);
                texts_kept(reframed(d, w, h, dx as i64, dy as i64, delete)?, texts)
            }
            Command::Orient(o) => {
                let texts = d.texts_of(None, Parts::Both);
                texts_kept(oriented(d, o)?, texts)
            }
            Command::ImageSize { w, h, how } => {
                let old = whole(d);
                if !d.image_size_with(w, h, &how, self.threads)? {
                    return Ok((Vec::new(), None));
                }
                (vec![old], None)
            }
            Command::Rotate { degrees, how } => {
                if let Some(o) = super::geom::quarter(degrees)? {
                    let texts = d.texts_of(None, Parts::Both);
                    return Ok(texts_kept(oriented(d, o)?, texts));
                }
                let old = whole(d);
                d.rotate_with(degrees, &how, self.threads)?;
                (vec![old], None)
            }
            Command::Translate { id, dx, dy, parts } => {
                let texts = d.texts_of(Some(id), parts);
                d.translate(id, dx, dy, parts)?;
                if (dx, dy) == (0, 0) {
                    return Ok((Vec::new(), None));
                }
                (vec![with_texts(Rec::Translate { id, dx: -dx, dy: -dy, parts }, texts)], None)
            }
            Command::Transform { id, map, how, parts } => {
                let texts = d.texts_of(Some(id), parts);
                match d.transform_with(id, &map, &how, parts, self.threads)? {
                    Moved::Nothing => return Ok((Vec::new(), None)),
                    Moved::Shifted(dx, dy) => {
                        (vec![with_texts(Rec::Translate { id, dx: -dx, dy: -dy, parts }, texts)], None)
                    }
                    Moved::Replaced(old) => (vec![Rec::Replace { id, layer: *old }], None),
                }
            }
            Command::OrientLayer { id, orientation: o, parts } => {
                let texts = d.texts_of(Some(id), parts);
                match d.orient_layer_with(id, o, parts)? {
                    None => return Ok((Vec::new(), None)),
                    Some((from, to)) => {
                        let r = Rec::OrientLayer { id, parts, o: super::geom::inverse(o), from, to };
                        (vec![with_texts(r, texts)], None)
                    }
                }
            }
            Command::SetText { id, text } => {
                let l = d.layer(id).ok_or_else(|| no_layer(id))?;
                let Content::Text(old) = &l.content else {
                    return Err(ImagingError::invalid(format!("layer {} is not a text layer", id.0)));
                };
                if *old == text {
                    text.check()?;
                    return Ok((Vec::new(), None));
                }
                let before = l.clone();
                d.edit(id, |l| l.content = Content::Text(text))?;
                (vec![Rec::Replace { id, layer: before }], None)
            }
            Command::Rasterize(id) => {
                let l = d.layer(id).ok_or_else(|| no_layer(id))?;
                let Some((raster, x, y)) = (match &l.content {
                    Content::Text(t) => t.drawn().map(|(r, x, y)| (r.clone(), x, y)),
                    _ => return Err(ImagingError::invalid(format!("layer {} is not a text layer", id.0))),
                }) else {
                    return Err(ImagingError::invalid(format!("layer {} is not drawn", id.0)));
                };
                let before = l.clone();
                d.edit(id, |l| l.content = Content::Pixels { raster, x, y })?;
                (vec![Rec::Replace { id, layer: before }], None)
            }
            Command::Merge { layers, name } => {
                let (id, taken) = d.merge_with(&layers, &name, self.threads)?;
                let mut recs = vec![Rec::Take(id)];
                recs.extend(taken.into_iter().map(|(parent, index, layer)| Rec::Put { parent, index, layer }));
                (recs, Some(id))
            }
            Command::Group { layers, name } => {
                let (id, moved) = d.group_with(&layers, &name)?;
                let mut recs = vec![Rec::Take(id)];
                recs.extend(moved.into_iter().map(|(id, parent, index)| Rec::Move { id, parent, index }));
                (recs, Some(id))
            }
            Command::Ungroup(id) => {
                let (moved, (parent, index, layer)) = d.ungroup_with(id)?;
                let mut recs: Vec<Rec> =
                    moved.into_iter().map(|(id, parent, index)| Rec::Move { id, parent, index }).collect();
                recs.push(Rec::Put { parent, index, layer });
                (recs, None)
            }
            Command::MoveSelected { id, mask, dx, dy } => {
                let m = Projective::from(crate::imaging::resample::Affine::translate(dx as f64, dy as f64));
                return self.exec(Command::TransformSelected { id, mask, map: m, how: Resampling::default() });
            }
            Command::TransformSelected { id, mask, map, how } => {
                let Some((cur, marks, sel)) = d.lifted(id, mask, &map, &how, self.threads)? else {
                    return Ok((Vec::new(), None));
                };
                let (raster, x, y) = d.put_target(id, mask, cur, &marks)?;
                let mut recs = vec![Rec::Paint { id, mask, raster, x, y, marks }];
                if sel != d.sel {
                    recs.push(Rec::Selection(d.set_selection(sel)));
                }
                (recs, None)
            }
        })
    }

    /// Applies a record (what it puts back), giving the record that undoes that.
    fn swap(&mut self, rec: Rec) -> Result<Rec, ImagingError> {
        if let Rec::Texts { inner, texts } = rec {
            let ids: Vec<LayerId> = texts.iter().map(|(id, _)| *id).collect();
            let now = self.doc.texts_by_id(&ids);
            let back = self.swap(*inner)?;
            for (id, t) in texts {
                self.doc.put_text(id, t)?;
            }
            return Ok(Rec::Texts { inner: Box::new(back), texts: now });
        }
        let d = &mut self.doc;
        Ok(match rec {
            Rec::Put { parent, index, layer } => Rec::Take(d.put_back(parent, index, layer)?),
            Rec::Take(id) => {
                let (parent, index) = d.find(id)?;
                Rec::Put { parent, index, layer: d.remove(id)? }
            }
            Rec::Move { id, parent, index } => {
                let (p0, i0) = d.find(id)?;
                d.move_layer(id, parent, index)?;
                Rec::Move { id, parent: p0, index: i0 }
            }
            Rec::Settings { id, s } => {
                let old = LayerSettings::of(d.layer(id).ok_or_else(|| no_layer(id))?);
                d.edit(id, |l| s.apply(l))?;
                Rec::Settings { id, s: old }
            }
            Rec::Offset { id, x, y } => {
                let mut old = (0, 0);
                d.edit(id, |l| {
                    if let Content::Pixels { x: a, y: b, .. } = &mut l.content {
                        old = (*a, *b);
                        (*a, *b) = (x, y);
                    }
                })?;
                Rec::Offset { id, x: old.0, y: old.1 }
            }
            Rec::Raster { id, raster, rect } => {
                let mut old = None;
                let mark = rect.unwrap_or(raster.bounds());
                let resize = pixels_of(d, id)?.bounds() != raster.bounds();
                if rect.is_none() && !resize {
                    // the whole layer differs: mark all of it (edit_pixels marks the rectangle given)
                    d.edit(id, |l| {
                        if let Content::Pixels { raster: r, .. } = &mut l.content {
                            old = Some(std::mem::replace(r, raster));
                        }
                    })?;
                } else {
                    d.edit_pixels(id, mark, |r| {
                        old = Some(std::mem::replace(r, raster));
                        Ok(())
                    })?;
                }
                Rec::Raster { id, raster: old.expect("a pixel layer"), rect }
            }
            Rec::Mask { id, mask, rect } => match (rect, mask) {
                (Some(rc), Some(m)) => {
                    let mut old = None;
                    let LayerMask { raster: mr, x, y, reveal_outside, enabled } = m;
                    d.edit_mask(id, rc, |r| {
                        old = Some(std::mem::replace(r, mr));
                        Ok(())
                    })?;
                    let raster = old.expect("a mask");
                    Rec::Mask { id, mask: Some(LayerMask { raster, x, y, reveal_outside, enabled }), rect }
                }
                (_, mask) => {
                    let mut old = None;
                    d.edit(id, |l| old = Some(std::mem::replace(&mut l.mask, mask)))?;
                    Rec::Mask { id, mask: old.expect("edited"), rect: None }
                }
            },
            Rec::Step { id, step } => {
                let mut old = None;
                d.edit(id, |l| {
                    if let Content::Adjustment(s) = &mut l.content {
                        old = Some(std::mem::replace(s, step));
                    }
                })?;
                Rec::Step { id, step: old.ok_or_else(|| ImagingError::invalid("not an adjustment"))? }
            }
            Rec::Replace { id, layer } => Rec::Replace { id, layer: d.replace(id, layer)? },
            Rec::Meta(m) => Rec::Meta(d.put_meta(m)),
            Rec::Guides(g) => Rec::Guides(std::mem::replace(&mut d.guides, g)),
            Rec::Linear(on) => {
                d.set_linear_light(on);
                Rec::Linear(!on)
            }
            Rec::All { size, depth, layers, sel } => {
                let (size, depth, layers, sel) = d.swap_all(size, depth, layers, sel);
                Rec::All { size, depth, layers, sel }
            }
            Rec::Shift { w, h, dx, dy, sel } => {
                let (w0, h0, s0) = (d.w, d.h, d.sel.clone());
                d.shift_to(w, h, dx, dy, sel)?;
                Rec::Shift { w: w0, h: h0, dx: -dx, dy: -dy, sel: s0 }
            }
            Rec::Orient(o) => {
                d.orient(o)?;
                Rec::Orient(super::geom::inverse(o))
            }
            Rec::Translate { id, dx, dy, parts } => {
                d.shift_layer(id, dx, dy, parts)?;
                Rec::Translate { id, dx: -dx, dy: -dy, parts }
            }
            Rec::OrientLayer { id, parts, o, from, to } => {
                d.turn_layer(id, parts, o, from, to)?;
                let (w, h) = if o.swaps_size() { (from.h, from.w) } else { (from.w, from.h) };
                let back = Rect { x: to.0, y: to.1, w, h };
                Rec::OrientLayer { id, parts, o: super::geom::inverse(o), from: back, to: (from.x, from.y) }
            }
            Rec::Selection(s) => Rec::Selection(d.set_selection(s)),
            Rec::Paint { id, mask, raster, x, y, marks } => {
                let (raster, x, y) = d.put_target(id, mask, (raster, x, y), &marks)?;
                Rec::Paint { id, mask, raster, x, y, marks }
            }
            Rec::Texts { .. } => unreachable!("handled above"),
        })
    }

    /// What `f` changed in a layer, as commands.
    fn diff(&self, old: &Layer, mut new: Layer) -> Result<Vec<Command>, ImagingError> {
        let id = old.id;
        let (fmt, mfmt) = (self.doc.format(), self.doc.mask_format());
        if let Content::Pixels { raster, .. } = &mut new.content {
            if raster.format() != fmt {
                *raster = raster.convert(fmt, &ConvertOptions::default())?;
            }
        }
        if let Some(m) = &mut new.mask {
            if m.raster.format() != mfmt {
                m.raster = m.raster.convert(mfmt, &ConvertOptions::default())?;
            }
        }
        let content = match (&old.content, &new.content) {
            (Content::Pixels { .. }, Content::Pixels { .. }) | (Content::Adjustment(_), Content::Adjustment(_)) => true,
            (Content::Text(_), Content::Text(_)) => true,
            (Content::Group { children: a, .. }, Content::Group { children: b, .. }) => a == b,
            _ => false,
        };
        if !content {
            return Ok(vec![Command::Replace { id, layer: new }]);
        }
        let mut out = Vec::new();
        let s = LayerSettings::of(&new);
        if !LayerSettings::of(old).same(&s, matches!(old.content, Content::Group { .. })) {
            out.push(Command::SetSettings { id, settings: s });
        }
        match (&old.content, new.content) {
            (Content::Pixels { raster: a, x: x0, y: y0 }, Content::Pixels { raster: b, x, y }) => {
                if (*x0, *y0) != (x, y) {
                    out.push(Command::SetOffset { id, x, y });
                }
                out.extend(pixel_change(
                    a,
                    b,
                    |pixels, x, y| Command::WritePixels { id, x, y, pixels },
                    |raster| Command::SetPixels { id, raster },
                )?);
            }
            (Content::Adjustment(a), Content::Adjustment(b)) if *a != b => out.push(Command::SetStep { id, step: b }),
            (Content::Text(a), Content::Text(b)) if *a != b => out.push(Command::SetText { id, text: b }),
            _ => {}
        }
        match (&old.mask, new.mask) {
            (a, b) if *a == b => {}
            (Some(a), Some(b))
                if (a.x, a.y, a.reveal_outside, a.enabled, a.raster.bounds())
                    == (b.x, b.y, b.reveal_outside, b.enabled, b.raster.bounds()) =>
            {
                let LayerMask { raster: br, x, y, reveal_outside, enabled } = b;
                out.extend(pixel_change(
                    &a.raster,
                    br,
                    |pixels, x, y| Command::WriteMask { id, x, y, pixels },
                    |raster| Command::SetMask { id, mask: Some(LayerMask { raster, x, y, reveal_outside, enabled }) },
                )?);
            }
            (_, b) => out.push(Command::SetMask { id, mask: b }),
        }
        Ok(out)
    }

    /// For tests: the bytes of the tiles the steps keep that the document does not hold, each counted once.
    #[cfg(test)]
    pub(crate) fn held_exact(&self) -> u64 {
        let mut doc = std::collections::HashSet::new();
        for r in self.doc.rasters() {
            for t in 0..r.tile_count() {
                doc.insert(Arc::as_ptr(r.tile(t)) as usize);
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut total = 0;
        for e in self.undo.iter().chain(&self.redo) {
            let mut rs = Vec::new();
            e.recs.iter().for_each(|r| r.rasters(&mut rs));
            for r in rs {
                for t in 0..r.tile_count() {
                    let p = Arc::as_ptr(r.tile(t)) as usize;
                    if !doc.contains(&p) && seen.insert(p) {
                        total += r.tile(t).len() as u64;
                    }
                }
            }
        }
        total
    }
}

/// What a tool painted, put into the document: its record (none when it changed nothing).
fn painted(
    d: &mut Document,
    id: LayerId,
    mask: bool,
    done: Option<(super::paint::Placed, Vec<Rect>)>,
) -> Result<Done, ImagingError> {
    let Some((cur, marks)) = done else { return Ok((Vec::new(), None)) };
    let (raster, x, y) = d.put_target(id, mask, cur, &marks)?;
    Ok((vec![Rec::Paint { id, mask, raster, x, y, marks }], None))
}

/// The name and merge key of the open step.
impl History {
    pub(super) fn open_name(&self) -> Option<(String, Option<String>)> {
        self.open.as_ref().filter(|_| self.nest > 0).map(|e| (e.name.clone(), e.merge.clone()))
    }
}

/// The raster a write command goes to: a layer's pixels (`false`) or mask (`true`).
fn write_key(c: &Command) -> Option<(LayerId, bool)> {
    match c {
        Command::WritePixels { id, .. } => Some((*id, false)),
        Command::WriteMask { id, .. } => Some((*id, true)),
        _ => None,
    }
}

/// A command applied, as the recorder takes it (writes by their rectangle).
fn logged_of(c: Command, made: Option<LayerId>) -> Logged {
    match c {
        Command::WritePixels { id, x, y, pixels } => {
            Logged::Write(id, Rect { x, y, w: pixels.width() as i32, h: pixels.height() as i32 }, false)
        }
        Command::WriteMask { id, x, y, pixels } => {
            Logged::Write(id, Rect { x, y, w: pixels.width() as i32, h: pixels.height() as i32 }, true)
        }
        c => Logged::Cmd(Box::new(c), made),
    }
}

/// What a change of a raster through a closure records: a write of the pixels that differ, or (another size)
/// the raster as it is now.
fn written(old: &Raster, new: &Raster, id: LayerId, mask: bool) -> Vec<Logged> {
    if old.bounds() != new.bounds() || old.format() != new.format() {
        // another size: the raster (for a mask, the mask as the document holds it: the recorder looks it up)
        let cmd =
            if mask { Command::SetMask { id, mask: None } } else { Command::SetPixels { id, raster: new.clone() } };
        return vec![Logged::Cmd(Box::new(cmd), None)];
    }
    match pixel_bbox(old, new) {
        Some(r) => vec![Logged::Write(id, r, mask)],
        None => Vec::new(),
    }
}

/// The bounding box of the pixels where two rasters of one size and format differ (`None`: equal).
fn pixel_bbox(a: &Raster, b: &Raster) -> Option<Rect> {
    let bpp = a.format().bytes_per_pixel();
    let mut r: Option<Rect> = None;
    for t in 0..a.tile_count() {
        let (x, y) = (a.tile(t), b.tile(t));
        if Arc::ptr_eq(x, y) || x == y {
            continue;
        }
        let tr = a.tile_rect(t);
        let row = tr.w as usize * bpp;
        for j in 0..tr.h as usize {
            let (p, q) = (&x[j * row..(j + 1) * row], &y[j * row..(j + 1) * row]);
            if p == q {
                continue;
            }
            let first = p.iter().zip(q).position(|(u, v)| u != v).unwrap_or(0) / bpp;
            let last = row / bpp - 1 - p.iter().rev().zip(q.iter().rev()).position(|(u, v)| u != v).unwrap_or(0) / bpp;
            let pr = Rect { x: tr.x + first as i32, y: tr.y + j as i32, w: (last - first + 1) as i32, h: 1 };
            r = Some(r.map_or(pr, |q| bbox(q, pr)));
        }
    }
    r
}

/// A raster's change as one write of the tiles that differ (sizes equal) or a replacement; none when equal.
fn pixel_change(
    a: &Raster,
    b: Raster,
    write: impl FnOnce(Raster, i32, i32) -> Command,
    set: impl FnOnce(Raster) -> Command,
) -> Result<Option<Command>, ImagingError> {
    if a.bounds() != b.bounds() || a.format() != b.format() {
        return Ok(Some(set(b)));
    }
    let Some(rc) = diff_rect(a, &b) else { return Ok(None) };
    if rc == b.bounds() {
        return Ok(Some(set(b)));
    }
    Ok(Some(write(crop(&b, rc)?, rc.x, rc.y)))
}

/// The bounding box of the tiles where two rasters of one size and format differ (`None`: equal).
pub(super) fn diff_rect(a: &Raster, b: &Raster) -> Option<Rect> {
    let mut r: Option<Rect> = None;
    for t in 0..a.tile_count() {
        let (x, y) = (a.tile(t), b.tile(t));
        if !(Arc::ptr_eq(x, y) || x == y) {
            let tr = a.tile_rect(t);
            r = Some(r.map_or(tr, |q| bbox(q, tr)));
        }
    }
    r
}

pub(super) fn bbox(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

/// A rectangle of a raster as a raster of its own.
pub(super) fn crop(r: &Raster, rc: Rect) -> Result<Raster, ImagingError> {
    let fmt = r.format();
    let stride = rc.w as usize * fmt.bytes_per_pixel();
    let mut buf = crate::imaging::raster::alloc_zeroed(stride * rc.h as usize)?;
    r.read_rect(rc, fmt, &mut buf, stride)?;
    Raster::from_bytes(rc.w as u32, rc.h as u32, fmt, &buf)
}

fn inside(rc: Rect, r: &Raster, what: &str) -> Result<(), ImagingError> {
    let fits = rc.x >= 0
        && rc.y >= 0
        && rc.x as i64 + rc.w as i64 <= r.width() as i64
        && rc.y as i64 + rc.h as i64 <= r.height() as i64;
    if fits {
        Ok(())
    } else {
        Err(ImagingError::invalid(format!(
            "{what} ({} x {} at {}, {}) do not fit in the {} x {} raster",
            rc.w,
            rc.h,
            rc.x,
            rc.y,
            r.width(),
            r.height()
        )))
    }
}

fn pixels_of(d: &Document, id: LayerId) -> Result<&Raster, ImagingError> {
    let l = d.layer(id).ok_or_else(|| no_layer(id))?;
    super::text::not_text(l)?;
    match &l.content {
        Content::Pixels { raster, .. } => Ok(raster),
        _ => Err(ImagingError::invalid(format!("layer {} holds no pixels", id.0))),
    }
}

impl Document {
    /// Every raster of the document (pixels and masks).
    fn rasters(&self) -> Vec<&Raster> {
        let mut out = Vec::new();
        fn walk<'a>(s: &'a [Layer], out: &mut Vec<&'a Raster>) {
            for l in s {
                if let Some((raster, _, _)) = l.content.placed() {
                    out.push(raster);
                }
                if let Some(m) = &l.mask {
                    out.push(&m.raster);
                }
                walk(l.children(), out);
            }
        }
        walk(&self.layers, &mut out);
        out.extend(&self.sel);
        out
    }

    /// The bytes of every font the document's text layers use.
    fn fonts(&self) -> Vec<&Arc<[u8]>> {
        let mut out = Vec::new();
        self.layers.iter().for_each(|l| layer_fonts(l, &mut out));
        out
    }

    /// The text layers a change of `parts` of layer `id` (`None`: the whole document) maps, as they are.
    fn texts_of(&self, id: Option<LayerId>, parts: Parts) -> Vec<(LayerId, TextLayer)> {
        let mut out = Vec::new();
        match id.and_then(|i| self.layer(i)) {
            _ if parts == Parts::Mask => {}
            Some(l) => super::text::texts_in(std::slice::from_ref(l), &mut out),
            None if id.is_none() => super::text::texts_in(&self.layers, &mut out),
            None => {}
        }
        out
    }

    /// The text layers with these ids, as they are.
    fn texts_by_id(&self, ids: &[LayerId]) -> Vec<(LayerId, TextLayer)> {
        ids.iter()
            .filter_map(|&id| match &self.layer(id)?.content {
                Content::Text(t) => Some((id, t.clone())),
                _ => None,
            })
            .collect()
    }

    /// Puts a text layer's settings (and the pixels they drew) back as they were.
    fn put_text(&mut self, id: LayerId, mut t: TextLayer) -> Result<(), ImagingError> {
        let (parent, i) = self.find(id)?;
        t.sync(self.format())?;
        let before = self.affected(parent, i, Some(i));
        self.stack_mut(parent)[i].content = Content::Text(t);
        let after = self.affected(parent, i, Some(i));
        self.mark([before, after].concat());
        Ok(())
    }

    /// Puts a layer taken out back at a place, its ids kept (they are not in the document).
    fn put_back(&mut self, parent: Option<LayerId>, index: usize, mut layer: Layer) -> Result<LayerId, ImagingError> {
        let depth = self.check_parent(parent)?;
        let len = self.stack(parent).map_or(0, <[Layer]>::len);
        if index > len {
            return Err(ImagingError::invalid(format!("the stack has {len} layers: no place {index}")));
        }
        let mut keep = HashSet::new();
        subtree_ids(&layer, &mut keep);
        self.normalize(&mut layer, depth + 1, &keep)?;
        let id = layer.id;
        let before = self.affected(parent, index, None);
        self.stack_mut(parent).insert(index, layer);
        let after = self.affected(parent, index, Some(index));
        self.mark([before, after].concat());
        Ok(id)
    }

    /// Replaces a layer with `layer` (given the layer's id), keeping the ids in `layer` that no other layer of the
    /// document has and that the document has given before (below `next_id`); gives the layer replaced.
    fn replace(&mut self, id: LayerId, mut layer: Layer) -> Result<Layer, ImagingError> {
        let (parent, i) = self.find(id)?;
        let depth = self.check_parent(parent)?;
        let mut old_ids = HashSet::new();
        subtree_ids(&self.stack(parent).expect("the layer's stack")[i], &mut old_ids);
        layer.id = id;
        let mut keep = HashSet::new();
        subtree_ids(&layer, &mut keep);
        let next = self.next_id;
        keep.retain(|i| i.0 != 0 && i.0 < next);
        for other in self.ids() {
            if !old_ids.contains(&other) {
                keep.remove(&other);
            }
        }
        self.normalize(&mut layer, depth + 1, &keep)?;
        let before = self.affected(parent, i, Some(i));
        let old = std::mem::replace(&mut self.stack_mut(parent)[i], layer);
        let after = self.affected(parent, i, Some(i));
        self.mark([before, after].concat());
        Ok(old)
    }

    /// Swaps the whole tree, selection and depth (all already in that depth's formats), marking the whole canvas.
    fn swap_all(
        &mut self,
        size: (u32, u32),
        depth: Depth,
        layers: Vec<Layer>,
        sel: Option<Raster>,
    ) -> ((u32, u32), Depth, Vec<Layer>, Option<Raster>) {
        let same = self.sel == sel;
        let old = (
            (self.w, self.h),
            self.depth,
            std::mem::replace(&mut self.layers, layers),
            std::mem::replace(&mut self.sel, sel),
        );
        if !same {
            self.sel_stamp = new_stamp();
        }
        self.depth = depth;
        if size != (self.w, self.h) {
            (self.w, self.h) = size;
            self.tile_rev = vec![0; size.0.div_ceil(TILE) as usize * size.1.div_ceil(TILE) as usize];
        }
        self.mark(vec![None]);
        old
    }
}

/// Every font a layer's text layers use.
fn layer_fonts<'a>(l: &'a Layer, out: &mut Vec<&'a Arc<[u8]>>) {
    if let Content::Text(t) = &l.content {
        out.extend(t.fonts.iter().map(|f| f.font.shared()));
    }
    l.children().iter().for_each(|c| layer_fonts(c, out));
}

/// A record wrapped with the text layers its change maps (when there are any).
fn with_texts(r: Rec, texts: Vec<(LayerId, TextLayer)>) -> Rec {
    if texts.is_empty() {
        r
    } else {
        Rec::Texts { inner: Box::new(r), texts }
    }
}

/// [`with_texts`] for each record a change gave, except those that put back the whole tree (which hold the text
/// layers already).
fn texts_kept((recs, id): Done, texts: Vec<(LayerId, TextLayer)>) -> Done {
    let recs =
        recs.into_iter().map(|r| if matches!(r, Rec::All { .. }) { r } else { with_texts(r, texts.clone()) }).collect();
    (recs, id)
}

/// The whole document as a record that puts it back.
fn whole(d: &Document) -> Rec {
    Rec::All { size: (d.w, d.h), depth: d.depth, layers: d.layers.clone(), sel: d.sel.clone() }
}

/// A crop or canvas size: kept as a shift when no pixel is dropped.
fn reframed(d: &mut Document, w: u32, h: u32, dx: i64, dy: i64, delete: bool) -> Result<Done, ImagingError> {
    let old = whole(d);
    let (w0, h0, sel) = (d.w, d.h, d.sel.clone());
    if !d.reframe(w, h, dx, dy, delete)? {
        return Ok((Vec::new(), None));
    }
    Ok((vec![if delete { old } else { Rec::Shift { w: w0, h: h0, dx: -dx, dy: -dy, sel } }], None))
}

/// An orientation, kept as the one that undoes it.
fn oriented(d: &mut Document, o: Orientation) -> Result<Done, ImagingError> {
    if o == Orientation::Normal {
        return Ok((Vec::new(), None));
    }
    d.orient(o)?;
    Ok((vec![Rec::Orient(super::geom::inverse(o))], None))
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
