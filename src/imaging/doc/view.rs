//! The canvas view: a document shown zoomed and panned on a screen of physical pixels (see [`View`]).

use super::cache::level_count;
use super::overlay::{self, Overlay, OverlayLine};
use super::{Document, Guide, LayerId, Rect64, RenderCache, RenderOptions, Renderer};
use crate::imaging::color::{Profile, Transform};
use crate::imaging::resample::Affine;
use crate::imaging::{Depth, ImagingError, Raster, Runner, TILE};
use crate::surface::{Rect, Surface};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The side of a chunk of the zoomed canvas, in physical pixels.
const CHUNK: i64 = 256;
/// The zoom limits.
const MIN_ZOOM: f64 = 1.0 / 128.0;
const MAX_ZOOM: f64 = 128.0;
/// The largest side of a view, and its most pixels.
const MAX_SIDE: u32 = 32768;
const MAX_PIXELS: u64 = 1 << 28;
/// The zoom steps of [`View::zoom_step`].
const STEPS: [f64; 30] = [
    1.0 / 128.0,
    1.0 / 96.0,
    1.0 / 64.0,
    1.0 / 48.0,
    1.0 / 32.0,
    1.0 / 24.0,
    1.0 / 16.0,
    1.0 / 12.0,
    1.0 / 8.0,
    1.0 / 6.0,
    1.0 / 4.0,
    1.0 / 3.0,
    1.0 / 2.0,
    2.0 / 3.0,
    1.0,
    2.0,
    3.0,
    4.0,
    5.0,
    6.0,
    7.0,
    8.0,
    12.0,
    16.0,
    24.0,
    32.0,
    48.0,
    64.0,
    96.0,
    128.0,
];
/// The weights of one axis sum to this (box sampling below 100%).
const ONE: u64 = 4096;

/// A user grid drawn over the canvas.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Grid {
    /// The distance between major lines, in canvas pixels (default 64; above 0).
    pub spacing: f64,
    /// Parts each major cell is cut into by minor lines (default 4; 1 for none).
    pub subdivisions: u32,
    /// The major lines' colour; minor lines get half its alpha (default `[77, 166, 255, 128]`).
    pub color: [u8; 4],
}

impl Default for Grid {
    fn default() -> Grid {
        Grid { spacing: 64.0, subdivisions: 4, color: [77, 166, 255, 128] }
    }
}

impl Grid {
    /// A grid of major lines `spacing` canvas pixels apart, each cell cut into `subdivisions` by minor lines, in
    /// the default colour.
    pub fn new(spacing: f64, subdivisions: u32) -> Grid {
        Grid { spacing, subdivisions, ..Grid::default() }
    }
}

/// How the selection's outline is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outline {
    /// Not shown.
    None,
    /// Dashes of black and white, moved along by [`View::set_ants_phase`] (the default).
    #[default]
    Ants,
    /// One colour.
    Static([u8; 3]),
}

/// What a view draws besides the document (see [`View`] for where each goes).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ViewSettings {
    /// The side of the checkerboard's squares under transparency, in logical pixels (default 8; from 1 to 256).
    pub checker_size: f64,
    /// Its light squares (default `[255, 255, 255]`).
    pub checker_light: [u8; 3],
    /// Its dark squares (default `[204, 204, 204]`).
    pub checker_dark: [u8; 3],
    /// Around the canvas (default `[40, 40, 40]`).
    pub background: [u8; 3],
    /// A line just outside the canvas's edge (default `Some([16, 16, 16])`).
    pub edge: Option<[u8; 3]>,
    /// The zoom from which the pixel grid shows (default `Some(8.0)`, 800%; `None`: never).
    pub pixel_grid: Option<f64>,
    /// The pixel grid's colour (default `[128, 128, 128, 96]`).
    pub pixel_grid_color: [u8; 4],
    /// A user grid (default none).
    pub grid: Option<Grid>,
    /// The selection's outline (default ants).
    pub outline: Outline,
    /// A layer whose bounds are outlined (default none).
    pub bounds: Option<LayerId>,
    /// The bounds' colour (default `[0, 160, 255]`).
    pub bounds_color: [u8; 3],
    /// The guides' colour (default `[0, 255, 255]`).
    pub guide_color: [u8; 3],
}

impl Default for ViewSettings {
    fn default() -> ViewSettings {
        ViewSettings {
            checker_size: 8.0,
            checker_light: [255, 255, 255],
            checker_dark: [204, 204, 204],
            background: [40, 40, 40],
            edge: Some([16, 16, 16]),
            pixel_grid: Some(8.0),
            pixel_grid_color: [128, 128, 128, 96],
            grid: None,
            outline: Outline::Ants,
            bounds: None,
            bounds_color: [0, 160, 255],
            guide_color: [0, 255, 255],
        }
    }
}

impl ViewSettings {
    fn check(&self) -> Result<(), ImagingError> {
        if !(self.checker_size.is_finite() && (1.0..=256.0).contains(&self.checker_size)) {
            return Err(ImagingError::invalid("the checker size is from 1 to 256 logical pixels"));
        }
        if self.pixel_grid.is_some_and(|z| !(z.is_finite() && z > 0.0)) {
            return Err(ImagingError::invalid("the pixel grid's zoom must be finite and above 0"));
        }
        if let Some(g) = &self.grid {
            if !(g.spacing.is_finite() && g.spacing > 0.0) || g.subdivisions == 0 || g.subdivisions > 1024 {
                return Err(ImagingError::invalid("a grid's spacing is above 0, its subdivisions 1 to 1024"));
            }
        }
        Ok(())
    }
}

/// Where a view's work stands ([`View::state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewState {
    /// Every chunk the view shows is drawn for the document it was last given: what it shows is exact.
    Current,
    /// Chunks are being drawn; until they are, older or coarser ones (or the background) show in their place.
    Working,
    /// Drawing failed ([`View::error`]); [`View::update`] tries again.
    Failed,
}

/// What a chunk's pixels depend on besides the document's: the look of the canvas.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    zoom: u64,
    scale: u64,
    checker: (u64, [u8; 3], [u8; 3]),
    background: [u8; 3],
    edge: Option<[u8; 3]>,
    pixel_grid: Option<(u64, [u8; 4])>,
    grid: Option<Grid>,
}

/// What a chunk's base was drawn from.
#[derive(Clone, Debug, PartialEq)]
struct BaseKey {
    look: Look,
    size: (u32, u32),
    depth: Depth,
    stamp: u64,
    /// The display transform's two profiles (0: none applied).
    display: u64,
}

/// What a chunk's outline was drawn from.
#[derive(Clone, Debug, PartialEq)]
struct OutKey {
    zoom: u64,
    scale: u64,
    size: (u32, u32),
    sel: u64,
}

/// Chunks by column and row.
type Chunks = HashMap<(i64, i64), Chunk>;

#[derive(Clone, Default)]
struct Chunk {
    /// RGBA8, `CHUNK` x `CHUNK`.
    base: Option<(BaseKey, Arc<Vec<u8>>)>,
    /// One byte per pixel, 1 on the outline (`None` inside: no outline in this chunk).
    outline: Option<(OutKey, Option<Arc<Vec<u8>>>)>,
}

/// One piece of work a job does.
#[derive(Clone)]
enum Task {
    Base((i64, i64), BaseKey),
    Outline((i64, i64), OutKey),
}

/// What a job made.
enum Made {
    Base((i64, i64), BaseKey, Arc<Vec<u8>>),
    Outline((i64, i64), OutKey, Option<Arc<Vec<u8>>>),
}

#[derive(Default)]
struct Shared {
    done: AtomicUsize,
    total: usize,
    made: Mutex<Vec<Made>>,
    /// Set when the job ends.
    end: Mutex<Option<Result<(), ImagingError>>>,
    ended: Condvar,
}

struct Job {
    cancel: Arc<AtomicBool>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// View threads running now (C and Python check none are left: `bk_img_view_live_threads`).
static LIVE_THREADS: AtomicUsize = AtomicUsize::new(0);

/// How many view threads are running.
pub(crate) fn live_threads() -> usize {
    LIVE_THREADS.load(Ordering::SeqCst)
}

/// The end of the drawing an update started, waited on without holding the view (the C and Python views let go
/// of their lock while they wait, so other calls on them work meanwhile).
pub(crate) struct Waiter(Arc<Shared>);

impl Waiter {
    /// Waits until the drawing ends, or at most `timeout`; whether it has ended.
    pub(crate) fn wait(&self, timeout: Option<Duration>) -> bool {
        let end = self.0.end.lock().unwrap_or_else(|e| e.into_inner());
        match timeout {
            None => {
                let mut end = end;
                while end.is_none() {
                    end = self.0.ended.wait(end).unwrap_or_else(|e| e.into_inner());
                }
                true
            }
            Some(t) => {
                let (end, _) =
                    self.0.ended.wait_timeout_while(end, t, |e| e.is_none()).unwrap_or_else(|e| e.into_inner());
                end.is_some()
            }
        }
    }
}

impl Job {
    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The geometry a chunk is drawn at, and the canvas.
#[derive(Clone, Copy, Debug)]
struct Geo {
    /// Physical pixels per canvas pixel.
    zs: f64,
    /// The logical zoom.
    zoom: f64,
    scale: f64,
    w: u32,
    h: u32,
}

impl Geo {
    /// Plane pixels showing the canvas along an axis of `n` canvas pixels: those whose centre falls inside, at
    /// least 1.
    fn extent(&self, n: u32) -> i64 {
        ((n as f64 * self.zs - 0.5).ceil() as i64).max(1)
    }

    /// The canvas pixel under plane pixel `q` (its centre), cut to the canvas's last.
    fn pixel(&self, q: i64, n: u32) -> i64 {
        (((q as f64 + 0.5) / self.zs).floor() as i64).clamp(0, n as i64 - 1)
    }

    /// The first plane pixel whose centre lies at or past canvas coordinate `x`.
    fn plane(&self, x: f64) -> i64 {
        (x * self.zs - 0.5).ceil() as i64
    }

    /// Lines' width, in physical pixels: one logical pixel.
    fn line(&self) -> i64 {
        (self.scale.round() as i64).max(1)
    }

    /// The level drawn from below 100%, and the plane's scale against it (in (1/2, 1]).
    fn level(&self) -> (u32, f64) {
        let top = level_count(self.w, self.h) - 1;
        let (mut l, mut r) = (0u32, self.zs);
        while r * 2.0 <= 1.0 && l < top {
            l += 1;
            r *= 2.0;
        }
        (l, r)
    }
}

/// A document shown zoomed and panned: what an editor's canvas shows, drawn exactly the same on the screen, in a
/// software [`Surface`], on the GPU and headless ([`View::render`]).
///
/// **Model.** A view is `width` x `height` physical pixels at a device `scale` (physical pixels per logical one,
/// 0.25 to 16). The zoom is logical (screen points per canvas pixel, from 1/128 to 128), so a canvas pixel covers
/// `zs = zoom · scale` physical pixels; the origin is where canvas point (0, 0) falls, in whole physical pixels. A
/// canvas point `p` is at physical `origin + p · zs` (logical: that over `scale`), and back. Panning keeps the view's
/// centre over the canvas. The view holds no document: give it one to [`View::update`] or [`View::render`].
///
/// **Chunks.** The canvas at the zoom is cut into chunks of 256 x 256 physical pixels counted from the origin. A
/// chunk's pixels do not depend on the pan (the origin is a whole pixel), so panning only moves chunks; a chunk is
/// kept with the newest stamp of the canvas tiles under it, so after a change only the chunks over changed tiles
/// are drawn again. A *plane* pixel `q` is a pixel of the zoomed canvas, counted from the origin.
///
/// **Sampling.** Plane pixels whose centre lies on the canvas show it (along each axis the first
/// `max(1, ceil(n · zs − ½))`); the others show the background. At `zs ≥ 1` a plane pixel shows the canvas pixel
/// under its centre, `floor((q + ½) / zs)` (nearest). Below that it shows level `L` of the tile pyramid
/// ([`Renderer::render_level`]), `L` the largest with `zs · 2^L ≤ 1` (at most the last level), whose pixels it
/// covers 1 to 2 times along each axis: its footprint `[q / r, (q + 1) / r)` on that level (`r = zs · 2^L`, cut to
/// the level) weighs each level pixel by its overlap along each axis, each weight the floor of 4096 times its share
/// of the footprint, the last pixel taking the rest; colour is weighed by alpha. Either way the canvas's colour is
/// put over the checkerboard premultiplied, at the document's depth, then rounded once to 8 bits (halves up).
///
/// **What is drawn.**
/// - The checkerboard under transparency: squares of `checker_size` logical pixels (rounded to physical, at least
///   1), anchored to the canvas's corner, light where the square's column plus row is even.
/// - The background around the canvas, and the edge: a line one logical pixel wide (rounded, at least 1 physical)
///   just outside the canvas.
/// - The pixel grid from `pixel_grid` zoom up: the first plane pixel of each canvas column and row past the first
///   (one physical pixel wide), mixed with its colour by its alpha (rounded halves up).
/// - A user grid: lines at multiples of `spacing / subdivisions` canvas pixels (majors at multiples of `spacing`)
///   on the first plane pixel whose centre lies at or past each, minors when they are at least 8 logical pixels
///   apart, majors when theirs are; mixed with the colour (minors at half its alpha), over the pixel grid.
/// - The selection's outline: a plane pixel is inside when the selection's value at the canvas pixel under its
///   centre is at least half; the outline is the inside pixels within one logical pixel (rounded, at least 1) of an
///   outside one along a row or column. Ants are black where `((qx + qy + phase · e) div 4e)` is even, white where
///   odd (`e` that width, `phase` 0 to 7).
/// - A layer's bounds: the inside border, one logical pixel wide, of the plane pixels from the first whose centre
///   is at or past the rectangle's left edge (top edge) to the last before its right (bottom) edge.
/// - Guides (the document's, [`Document::guides`]): a line one logical pixel wide from the first plane pixel at or past its position, across the view.
///
/// Everything but the outline, bounds and guides is part of the chunks; those three are drawn over them in that
/// order, opaque. Last come the tools' shapes ([`View::set_overlay`], [`Overlay`]).
///
/// **Rotation and flip.** A view can be turned by any angle ([`View::set_rotation`]) and mirrored left to right
/// ([`View::set_flip`]) about its centre `c = (⌊width / 2⌋, ⌊height / 2⌋)`: the plane is drawn as above (its chunks
/// do not depend on the rotation, so turning draws nothing again), and the view pixel `s` shows the plane at
/// `c + F·R(−θ)·(s + ½ − c)` (`F` the mirror, `R` the turn, exact at quarter turns), sampled bilinearly from the
/// four plane pixels around it, with weights rounded to 1/256 and the result rounded once. At quarter turns and in a
/// mirror every view pixel's centre falls on a plane pixel's, so the view shows the plane's pixels exactly. A turned
/// view draws the bounds and guides as overlay lines on the screen (sharp, antialiased), not on the plane; the
/// selection's outline turns with the plane. Mapping ([`View::to_canvas`] and the others), zooming about a point,
/// panning (by the screen's move) and fitting (the turned canvas's bounding box) all follow the turn. At 0° without
/// a mirror a view is exactly as it was before turning existed.
///
/// **Work.** [`View::update`] takes a copy of the document (cheap: tiles are shared) and draws the chunks the view
/// shows, and one more ring of them, on a thread of its own with the view's thread count; a newer update cancels
/// the older. Drawing is polled ([`View::state`], [`View::progress`], [`View::wait`]); chunks are put in whole as
/// they finish, and a chunk drawn for a document that has since changed under it is drawn again. Until then the
/// chunk drawn before (for an older document, or at the zoom before, scaled) shows. The pixels never depend on the
/// thread count. Canvas and level tiles go through a [`RenderCache`] (a history's can be shared).
///
/// ```
/// use brightkiln::imaging::doc::{Document, Layer, View};
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
/// let mut doc = Document::new(64, 32, Depth::U8).unwrap();
/// let mut red = Raster::new(32, 32, PixelFormat::RGBA8).unwrap();
/// red.fill([1.0, 0.0, 0.0, 1.0]);
/// doc.push(Layer::pixels("red", red)).unwrap();
/// let mut view = View::new(200, 100, 1.0).unwrap();
/// view.fit(&doc);
/// assert_eq!(view.zoom(), 3.125); // 200 / 64
/// let shown = view.render(&doc).unwrap();
/// assert_eq!(shown.get_pixel(10, 50), Some([1.0, 0.0, 0.0, 1.0])); // the red half
/// let px = shown.get_pixel(150, 50).unwrap(); // the other half: the checkerboard
/// assert!(px == [1.0; 4] || px == [0.8, 0.8, 0.8, 1.0]);
/// // the canvas point under a screen point, and back
/// let (x, y) = view.to_canvas(150.0, 50.0);
/// assert_eq!(view.to_screen(x, y), (150.0, 50.0));
/// ```
pub struct View {
    w: u32,
    h: u32,
    scale: f64,
    zoom: f64,
    origin: (i64, i64),
    settings: ViewSettings,
    guides: Vec<Guide>,
    phase: u8,
    /// The rotation in degrees, clockwise, in [0, 360).
    turn: f64,
    /// Mirrored left to right (before the rotation).
    flip: bool,
    overlay: Vec<Overlay>,
    cache: RenderCache,
    threads: usize,
    /// The canvas size and depth last seen.
    canvas: Option<(u32, u32)>,
    /// The bounds' rectangle on the canvas, from the last document given.
    bounds: Option<Rect64>,
    /// Chunks at the current zoom and scale.
    chunks: Chunks,
    /// The zoom and scale the chunks are drawn at.
    chunk_at: Option<(u64, u64)>,
    /// Chunks at the zoom before (and its geometry), while the current ones are drawn.
    old: Option<(Geo, Chunks)>,
    job: Option<Job>,
    error: Option<ImagingError>,
    /// The chunks the last update wanted, and their keys.
    wanted: Vec<Task>,
    /// The monitor's profile the canvas is drawn through (0.34).
    display: Option<Profile>,
    /// The last display transform made: the document's profile's and the display's fingerprints, and it.
    display_made: Option<(u64, u64, Transform)>,
    #[cfg(feature = "gpu")]
    gpu: HashMap<(i64, i64), GpuChunk>,
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View")
            .field("size", &(self.w, self.h))
            .field("scale", &self.scale)
            .field("zoom", &self.zoom)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

fn check_size(w: u32, h: u32, scale: f64) -> Result<(), ImagingError> {
    if w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > MAX_PIXELS {
        return Err(ImagingError::limit("a view is at most 32768 pixels a side and 2^28 pixels"));
    }
    if !(scale.is_finite() && (0.25..=16.0).contains(&scale)) {
        return Err(ImagingError::invalid("a view's scale is from 0.25 to 16"));
    }
    Ok(())
}

fn finite(v: &[f64]) -> Result<(), ImagingError> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(ImagingError::invalid("view coordinates must be finite"))
    }
}

impl View {
    /// A view of `width` x `height` physical pixels (0 for none) at a device `scale` (0.25 to 16), at 100%, the
    /// canvas's corner at the view's, with its own [`RenderCache`] of the default budget and default settings.
    pub fn new(width: u32, height: u32, scale: f64) -> Result<View, ImagingError> {
        check_size(width, height, scale)?;
        Ok(View {
            w: width,
            h: height,
            scale,
            zoom: 1.0,
            origin: (0, 0),
            settings: ViewSettings::default(),
            guides: Vec::new(),
            phase: 0,
            turn: 0.0,
            flip: false,
            overlay: Vec::new(),
            cache: RenderCache::default(),
            threads: 0,
            canvas: None,
            bounds: None,
            chunks: HashMap::new(),
            chunk_at: None,
            old: None,
            job: None,
            error: None,
            wanted: Vec::new(),
            display: None,
            display_made: None,
            #[cfg(feature = "gpu")]
            gpu: HashMap::new(),
        })
    }

    /// Draws through `cache` from now on (a [`History::render_cache`](super::History::render_cache), say, so the
    /// tools and the view share tiles).
    pub fn set_cache(&mut self, cache: RenderCache) {
        self.cache = cache;
    }

    /// The cache it draws through.
    pub fn cache(&self) -> &RenderCache {
        &self.cache
    }

    /// Threads for drawing (0, the default: one per core). The pixels never depend on it.
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads;
    }

    /// The size in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// The device scale.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Resizes the view (its origin kept, then clamped); a new scale keeps the zoom.
    pub fn set_size(&mut self, width: u32, height: u32, scale: f64) -> Result<(), ImagingError> {
        check_size(width, height, scale)?;
        if scale != self.scale {
            self.rezoom(self.zoom, None, scale);
        }
        if self.turned() {
            // a turned view turns about its centre: keep the canvas point there
            let (cx, cy) = self.centre();
            let (px, py) = self.to_canvas_px(cx, cy);
            (self.w, self.h) = (width, height);
            let (nx, ny) = self.centre();
            let zs = self.zoom * self.scale;
            let o = |c: f64, p: f64| (c - p * zs).round().clamp(-1e15, 1e15) as i64;
            self.origin = (o(nx, px), o(ny, py));
        }
        (self.w, self.h) = (width, height);
        self.clamp();
        Ok(())
    }

    /// The zoom: logical pixels per canvas pixel (1 is 100%).
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Where canvas point (0, 0) falls, in physical pixels from the view's corner.
    pub fn origin(&self) -> (i64, i64) {
        self.origin
    }

    /// Draws the canvas through a monitor profile (`None`, the default: the stored codes are shown as they are):
    /// each chunk's canvas pixels go from the document's profile ([`Document::profile`]) to `p` before they are
    /// put over the checkerboard; the checkerboard, background, grids, outline and overlay keep their colours. A
    /// document whose profile cannot be applied is shown as stored. Chunks are keyed by the two profiles, so
    /// changing either draws them again (the render cache's tiles are kept). The next [`View::update`] shows it.
    ///
    /// ```
    /// use brightkiln::imaging::color::Profile;
    /// use brightkiln::imaging::doc::View;
    /// let mut v = View::new(64, 64, 1.0).unwrap();
    /// v.set_display_profile(Some(Profile::display_p3()));
    /// assert_eq!(v.display_profile(), Some(&Profile::display_p3()));
    /// ```
    pub fn set_display_profile(&mut self, p: Option<Profile>) {
        self.display = p;
    }

    /// The monitor profile the canvas is drawn through.
    pub fn display_profile(&self) -> Option<&Profile> {
        self.display.as_ref()
    }

    /// The transform from `doc`'s profile to the display's, and the chunk key part naming it (0 and `None` when
    /// nothing is applied: no display profile, a document profile that cannot be applied, or equal profiles).
    fn display_for(&mut self, doc: &Document) -> (u64, Option<Transform>) {
        let Some(d) = &self.display else { return (0, None) };
        let Ok(src) = doc.profile() else { return (0, None) };
        let (a, b) = (src.fingerprint(), d.fingerprint());
        let t = match &self.display_made {
            Some((x, y, t)) if (*x, *y) == (a, b) => t.clone(),
            _ => match Transform::new(&src, d) {
                Ok(t) => {
                    self.display_made = Some((a, b, t.clone()));
                    t
                }
                Err(_) => return (0, None),
            },
        };
        if t.is_identity() {
            return (0, None);
        }
        ((a.rotate_left(1) ^ b) | 1, Some(t))
    }

    /// A document colour (codes at `doc`'s depth, straight RGBA) as the view shows it: 8-bit RGBA through the
    /// display transform when there is one (alpha kept), else the codes rounded to 8 bits. For a swatch beside the
    /// stored codes (an eyedropper's pick, say).
    ///
    /// ```
    /// use brightkiln::imaging::color::Profile;
    /// use brightkiln::imaging::doc::{Document, View};
    /// use brightkiln::imaging::Depth;
    /// let d = Document::new(1, 1, Depth::U8).unwrap();
    /// let mut v = View::new(8, 8, 1.0).unwrap();
    /// assert_eq!(v.display_color(&d, [255, 0, 0, 255]), [255, 0, 0, 255]);
    /// v.set_display_profile(Some(Profile::display_p3()));
    /// assert_eq!(v.display_color(&d, [255, 0, 0, 255]), [234, 51, 35, 255]);
    /// ```
    pub fn display_color(&mut self, doc: &Document, codes: [u16; 4]) -> [u8; 4] {
        let wide = doc.depth() == Depth::U16;
        let to8 = |v: u16| if wide { ((v as u32 * 255 + 32767) / 65535) as u8 } else { v.min(255) as u8 };
        let (_, t) = self.display_for(doc);
        let Some(t) = t else { return codes.map(to8) };
        let fmt = if wide { crate::imaging::PixelFormat::RGBA16 } else { crate::imaging::PixelFormat::RGBA8 };
        let mut px: Vec<u8> =
            if wide { codes.iter().flat_map(|v| v.to_ne_bytes()).collect() } else { codes.map(to8).to_vec() };
        if t.apply_pixels(fmt, &mut px).is_err() {
            return codes.map(to8);
        }
        if wide {
            let c: Vec<u16> = px.as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes(*b)).collect();
            [to8(c[0]), to8(c[1]), to8(c[2]), to8(c[3])]
        } else {
            [px[0], px[1], px[2], px[3]]
        }
    }

    /// The settings.
    pub fn settings(&self) -> &ViewSettings {
        &self.settings
    }

    /// Changes the settings (checked: see [`ViewSettings`]).
    pub fn set_settings(&mut self, s: ViewSettings) -> Result<(), ImagingError> {
        s.check()?;
        self.settings = s;
        Ok(())
    }

    /// The guides the view draws: the document's as of the last [`View::update`] (guides belong to the document:
    /// [`Document::set_guides`]).
    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    /// Takes the document's guides without drawing anything (what the tool controller does as a guide moves).
    pub(crate) fn take_guides(&mut self, doc: &Document) {
        if self.guides != doc.guides() {
            self.guides = doc.guides().to_vec();
        }
    }

    /// The ants' phase, 0 to 7.
    pub fn ants_phase(&self) -> u8 {
        self.phase
    }

    /// Sets the ants' phase (taken modulo 8): advance it by one about every 100 ms to march them.
    pub fn set_ants_phase(&mut self, phase: u8) {
        self.phase = phase % 8;
    }

    fn geo(&self) -> Geo {
        let (w, h) = self.canvas.unwrap_or((1, 1));
        Geo { zs: self.zoom * self.scale, zoom: self.zoom, scale: self.scale, w, h }
    }

    // ------------------------------------------------------------------ mapping

    /// The canvas point under logical point `(x, y)` of the view.
    pub fn to_canvas(&self, x: f64, y: f64) -> (f64, f64) {
        if self.turned() {
            return self.to_canvas_px(x * self.scale, y * self.scale);
        }
        let zs = self.zoom * self.scale;
        ((x * self.scale - self.origin.0 as f64) / zs, (y * self.scale - self.origin.1 as f64) / zs)
    }

    /// The logical point of the view where canvas point `(x, y)` falls.
    pub fn to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        if self.turned() {
            let (sx, sy) = self.to_screen_px(x, y);
            return (sx / self.scale, sy / self.scale);
        }
        let zs = self.zoom * self.scale;
        ((x * zs + self.origin.0 as f64) / self.scale, (y * zs + self.origin.1 as f64) / self.scale)
    }

    /// The canvas point under physical point `(x, y)` of the view.
    pub fn to_canvas_px(&self, x: f64, y: f64) -> (f64, f64) {
        let (x, y) = self.to_plane(x, y);
        let zs = self.zoom * self.scale;
        ((x - self.origin.0 as f64) / zs, (y - self.origin.1 as f64) / zs)
    }

    /// The physical point of the view where canvas point `(x, y)` falls.
    pub fn to_screen_px(&self, x: f64, y: f64) -> (f64, f64) {
        let zs = self.zoom * self.scale;
        self.onto_view(x * zs + self.origin.0 as f64, y * zs + self.origin.1 as f64)
    }

    /// The canvas pixel a physical pixel of the view shows (the one under its centre; it may lie off the canvas).
    pub fn pixel_at(&self, x: i64, y: i64) -> (i64, i64) {
        let zs = self.zoom * self.scale;
        if self.turned() {
            let (px, py) = self.to_plane(x as f64 + 0.5, y as f64 + 0.5);
            let f = |p: f64, o: i64| ((p - o as f64) / zs).floor().clamp(-1e18, 1e18) as i64;
            return (f(px, self.origin.0), f(py, self.origin.1));
        }
        let f = |q: i64| ((q as f64 + 0.5) / zs).floor() as i64;
        (f(x.saturating_sub(self.origin.0)), f(y.saturating_sub(self.origin.1)))
    }

    // ------------------------------------------------------------------ rotation and flip (0.34)

    /// The rotation, in degrees clockwise, from 0 up to 360.
    pub fn rotation(&self) -> f64 {
        self.turn
    }

    /// Turns the view by `degrees` clockwise (any finite angle, kept as its remainder in [0, 360)) about its centre
    /// (the physical point `(width / 2, height / 2)`, each rounded down), which keeps the canvas point it shows. The
    /// chunks are not drawn again: a turned view shows them turned (see [`View`]). Fails for an angle that is not
    /// finite.
    pub fn set_rotation(&mut self, degrees: f64) -> Result<(), ImagingError> {
        if !degrees.is_finite() {
            return Err(ImagingError::invalid("a view's rotation must be finite"));
        }
        let q = degrees.rem_euclid(360.0);
        self.turn = if q == 0.0 || q >= 360.0 { 0.0 } else { q };
        self.clamp();
        Ok(())
    }

    /// Whether the view is mirrored left to right.
    pub fn flipped(&self) -> bool {
        self.flip
    }

    /// Mirrors the view left to right about its centre (before turning it), or back.
    pub fn set_flip(&mut self, on: bool) {
        self.flip = on;
    }

    /// Whether the view is turned or mirrored.
    fn turned(&self) -> bool {
        self.turn != 0.0 || self.flip
    }

    /// The point a turned view turns about (physical).
    fn centre(&self) -> (f64, f64) {
        ((self.w / 2) as f64, (self.h / 2) as f64)
    }

    /// The plane point (physical, unturned) under view point `(x, y)` (physical).
    fn to_plane(&self, x: f64, y: f64) -> (f64, f64) {
        if !self.turned() {
            return (x, y);
        }
        let (cx, cy) = self.centre();
        let r = Affine::rotate(-self.turn);
        let (dx, dy) = (x - cx, y - cy);
        let (mut px, py) = (r.a * dx + r.b * dy, r.d * dx + r.e * dy);
        if self.flip {
            px = -px;
        }
        (cx + px, cy + py)
    }

    /// The view point (physical) where plane point `(x, y)` shows.
    fn onto_view(&self, x: f64, y: f64) -> (f64, f64) {
        if !self.turned() {
            return (x, y);
        }
        let (cx, cy) = self.centre();
        let r = Affine::rotate(self.turn);
        let (mut dx, dy) = (x - cx, y - cy);
        if self.flip {
            dx = -dx;
        }
        (cx + r.a * dx + r.b * dy, cy + r.d * dx + r.e * dy)
    }

    /// The plane box (physical, unturned) that view box `b` shows, grown by `m` pixels.
    fn plane_box(&self, b: Rect64, m: i64) -> Rect64 {
        if !self.turned() {
            return Rect64 { x0: b.x0 - m, y0: b.y0 - m, x1: b.x1 + m, y1: b.y1 + m };
        }
        let c =
            [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)].map(|(x, y)| self.to_plane(x as f64, y as f64));
        let f = |v: f64| v.clamp(-1e15, 1e15);
        let x0 = c.iter().map(|p| f(p.0)).fold(f64::INFINITY, f64::min).floor() as i64;
        let x1 = c.iter().map(|p| f(p.0)).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
        let y0 = c.iter().map(|p| f(p.1)).fold(f64::INFINITY, f64::min).floor() as i64;
        let y1 = c.iter().map(|p| f(p.1)).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
        Rect64 { x0: x0 - m, y0: y0 - m, x1: x1 + m, y1: y1 + m }
    }

    // ------------------------------------------------------------------ overlays (0.34)

    /// The shapes drawn over the canvas.
    pub fn overlay(&self) -> &[Overlay] {
        &self.overlay
    }

    /// Sets the shapes drawn over the canvas, last of all (tools' rubber bands, handles, outlines: see
    /// [`Overlay`]). They are not part of the chunks: changing them draws nothing again. Fails for coordinates that
    /// are not finite and past 2²⁰ points in all, changing nothing.
    pub fn set_overlay(&mut self, shapes: Vec<Overlay>) -> Result<(), ImagingError> {
        overlay::check(&shapes)?;
        self.overlay = shapes;
        Ok(())
    }

    // ------------------------------------------------------------------ zoom and pan

    /// The zoom steps [`View::zoom_step`] goes through: 1/128, 1/96, 1/64, ... 1/3, 1/2, 2/3, 1, 2, 3, ... 8, 12, 16,
    /// 24, ... 96, 128.
    pub fn zoom_steps() -> &'static [f64] {
        &STEPS
    }

    /// Sets the zoom (clamped to 1/128 to 128), keeping the canvas point under logical point `anchor` where it is
    /// (to the pixel; `None`: the view's centre). Fails for a zoom that is not finite and above 0.
    pub fn set_zoom(&mut self, zoom: f64, anchor: Option<(f64, f64)>) -> Result<(), ImagingError> {
        if !(zoom.is_finite() && zoom > 0.0) {
            return Err(ImagingError::invalid("a zoom must be finite and above 0"));
        }
        if let Some((x, y)) = anchor {
            finite(&[x, y])?;
        }
        self.rezoom(zoom.clamp(MIN_ZOOM, MAX_ZOOM), anchor, self.scale);
        self.clamp();
        Ok(())
    }

    fn rezoom(&mut self, zoom: f64, anchor: Option<(f64, f64)>, scale: f64) {
        let (ax, ay) = match anchor {
            Some((x, y)) => self.to_plane(x * self.scale, y * self.scale),
            None if self.turned() => self.centre(),
            None => (self.w as f64 / 2.0, self.h as f64 / 2.0),
        };
        let zs0 = self.zoom * self.scale;
        let (cx, cy) = ((ax - self.origin.0 as f64) / zs0, (ay - self.origin.1 as f64) / zs0);
        let ratio = scale / self.scale;
        let (ax, ay) = (ax * ratio, ay * ratio);
        let zs = zoom * scale;
        let o = |a: f64, c: f64| (a - c * zs).round().clamp(-1e15, 1e15) as i64;
        self.origin = (o(ax, cx), o(ay, cy));
        self.zoom = zoom;
        self.scale = scale;
    }

    /// Zooms `n` steps in (or out, for negative `n`) from the current zoom along [`View::zoom_steps`], keeping the
    /// point under `anchor` (as [`View::set_zoom`]).
    pub fn zoom_step(&mut self, n: i32, anchor: Option<(f64, f64)>) -> Result<(), ImagingError> {
        let z = self.zoom;
        let mut i: i64 = if n >= 0 {
            STEPS.iter().rposition(|&s| s <= z * (1.0 + 1e-9)).unwrap_or(0) as i64
        } else {
            STEPS.iter().position(|&s| s >= z * (1.0 - 1e-9)).unwrap_or(STEPS.len() - 1) as i64
        };
        i = (i + n as i64).clamp(0, STEPS.len() as i64 - 1);
        self.set_zoom(STEPS[i as usize], anchor)
    }

    /// 100%: one canvas pixel per logical pixel.
    pub fn actual_size(&mut self, anchor: Option<(f64, f64)>) -> Result<(), ImagingError> {
        self.set_zoom(1.0, anchor)
    }

    /// One canvas pixel per physical pixel (zoom `1 / scale`, clamped).
    pub fn actual_pixels(&mut self, anchor: Option<(f64, f64)>) -> Result<(), ImagingError> {
        self.set_zoom(1.0 / self.scale, anchor)
    }

    /// The zoom fitting the whole canvas in the view (clamped), the canvas centred.
    pub fn fit(&mut self, doc: &Document) {
        self.canvas = Some((doc.width(), doc.height()));
        let r = Rect64::new(0, 0, doc.width() as i64, doc.height() as i64);
        self.fit_to(r);
    }

    /// The zoom fitting canvas rectangle `rect` (non-empty) in the view (clamped), the rectangle centred.
    pub fn fit_rect(&mut self, doc: &Document, rect: Rect) -> Result<(), ImagingError> {
        if rect.w <= 0 || rect.h <= 0 {
            return Err(ImagingError::invalid("the rectangle to fit is empty"));
        }
        self.canvas = Some((doc.width(), doc.height()));
        self.fit_to(Rect64::of(rect));
        Ok(())
    }

    /// The zoom fitting the selection's bounds; `false` (and nothing changed) when nothing is selected.
    pub fn fit_selection(&mut self, doc: &Document) -> bool {
        match doc.selection_bounds() {
            Some(r) => self.fit_rect(doc, r).is_ok(),
            None => false,
        }
    }

    fn fit_to(&mut self, r: Rect64) {
        let (rw, rh) = ((r.x1 - r.x0) as f64, (r.y1 - r.y0) as f64);
        let s = self.scale;
        if self.turned() {
            // the turned rectangle's bounding box fits; its centre goes to the view's
            let t = Affine::rotate(self.turn);
            let (bw, bh) = (t.a.abs() * rw + t.b.abs() * rh, t.d.abs() * rw + t.e.abs() * rh);
            let z =
                if self.w == 0 || self.h == 0 { 1.0 } else { (self.w as f64 / (bw * s)).min(self.h as f64 / (bh * s)) };
            self.zoom = z.clamp(MIN_ZOOM, MAX_ZOOM);
            let zs = self.zoom * s;
            let (cx, cy) = self.centre();
            let o = |c: f64, x0: i64, len: f64| (c - (x0 as f64 + len / 2.0) * zs).round() as i64;
            self.origin = (o(cx, r.x0, rw), o(cy, r.y0, rh));
            self.clamp();
            return;
        }
        let z = if self.w == 0 || self.h == 0 { 1.0 } else { (self.w as f64 / (rw * s)).min(self.h as f64 / (rh * s)) };
        self.zoom = z.clamp(MIN_ZOOM, MAX_ZOOM);
        let zs = self.zoom * s;
        let o = |v: u32, x0: i64, len: f64| ((v as f64 - len * zs) / 2.0 - x0 as f64 * zs).round() as i64;
        self.origin = (o(self.w, r.x0, rw), o(self.h, r.y0, rh));
        self.clamp();
    }

    /// Moves the canvas by `(dx, dy)` logical pixels (rounded to physical), clamped.
    pub fn pan_by(&mut self, dx: f64, dy: f64) -> Result<(), ImagingError> {
        finite(&[dx, dy])?;
        let (dx, dy) = if self.turned() {
            // the plane moves by the screen's move turned back
            let (cx, cy) = self.centre();
            let (px, py) = self.to_plane(cx + dx, cy + dy);
            (px - cx, py - cy)
        } else {
            (dx, dy)
        };
        let d = |v: f64| (v * self.scale).round().clamp(-1e15, 1e15) as i64;
        self.origin = (self.origin.0.saturating_add(d(dx)), self.origin.1.saturating_add(d(dy)));
        self.clamp();
        Ok(())
    }

    /// Puts canvas point (0, 0) at physical point `(x, y)` of the view, clamped.
    pub fn set_origin(&mut self, x: i64, y: i64) {
        const FAR: i64 = 1_000_000_000_000_000;
        self.origin = (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
        self.clamp();
    }

    /// Keeps the view's centre over the canvas (once a document has been given).
    fn clamp(&mut self) {
        let Some((cw, ch)) = self.canvas else { return };
        let zs = self.zoom * self.scale;
        let turned = self.turned();
        let c = |o: i64, v: u32, n: u32| {
            // the view's centre (a turned view's, which it turns about)
            let m = if turned { (v / 2) as f64 } else { v as f64 / 2.0 };
            let hi = m.floor() as i64;
            let lo = (m - n as f64 * zs).ceil() as i64;
            o.clamp(lo.min(hi), hi)
        };
        self.origin = (c(self.origin.0, self.w, cw), c(self.origin.1, self.h, ch));
    }

    // ------------------------------------------------------------------ work

    fn look(&self) -> Look {
        let s = &self.settings;
        Look {
            zoom: self.zoom.to_bits(),
            scale: self.scale.to_bits(),
            checker: (s.checker_size.to_bits(), s.checker_light, s.checker_dark),
            background: s.background,
            edge: s.edge,
            pixel_grid: s.pixel_grid.map(|z| (z.to_bits(), s.pixel_grid_color)),
            grid: s.grid.clone(),
        }
    }

    /// The chunks the view shows and one ring more.
    fn visible(&self, ring: i64) -> Vec<(i64, i64)> {
        if self.w == 0 || self.h == 0 {
            return Vec::new();
        }
        let (ox, oy) = self.origin;
        // the plane box the view shows (a turned view's, and a pixel more for its sampling)
        let b = self.plane_box(Rect64::new(0, 0, self.w as i64, self.h as i64), if self.turned() { 1 } else { 0 });
        let (x0, x1) = ((b.x0 - ox).div_euclid(CHUNK) - ring, (b.x1 - 1 - ox).div_euclid(CHUNK) + ring);
        let (y0, y1) = ((b.y0 - oy).div_euclid(CHUNK) - ring, (b.y1 - 1 - oy).div_euclid(CHUNK) + ring);
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 1 << 20 {
            return Vec::new();
        }
        let mut v = Vec::new();
        for j in y0..=y1 {
            for i in x0..=x1 {
                v.push((i, j));
            }
        }
        v
    }

    /// The newest stamp of the canvas tiles a chunk's pixels are drawn from.
    fn chunk_stamp(doc: &Document, g: &Geo, (i, j): (i64, i64)) -> Option<u64> {
        let r = canvas_under(g, i, j)?;
        let stamps = doc.tile_stamps();
        let t = TILE as i64;
        let tx = doc.width().div_ceil(TILE) as i64;
        let mut m = 0;
        for ty in r.y0 / t..=(r.y1 - 1) / t {
            for txi in r.x0 / t..=(r.x1 - 1) / t {
                m = m.max(stamps[(ty * tx + txi) as usize]);
            }
        }
        Some(m)
    }

    /// Starts drawing what the view shows of `doc` (a copy of it is taken), cancelling the work of an earlier
    /// update; returns at once. Chunks already drawn for this document, zoom and settings are kept.
    pub fn update(&mut self, doc: &Document) {
        self.install();
        if let Some(mut j) = self.job.take() {
            j.stop();
            self.install_from(&j);
        }
        self.error = None;
        let size = (doc.width(), doc.height());
        if self.canvas != Some(size) {
            self.canvas = Some(size);
            self.clamp();
        }
        self.bounds = self.settings.bounds.and_then(|id| doc.layer(id)).and_then(|l| l.extent());
        self.take_guides(doc);
        let g = self.geo();
        let look = self.look();
        let (display, transform) = self.display_for(doc);
        // a new zoom or scale: the chunks drawn so far become the old ones
        let at = (look.zoom, look.scale);
        if self.chunk_at != Some(at) {
            let prev = std::mem::take(&mut self.chunks);
            if let Some((z, sc)) = self.chunk_at {
                if self.old.is_none() {
                    let (zoom, scale) = (f64::from_bits(z), f64::from_bits(sc));
                    self.old = Some((Geo { zs: zoom * scale, zoom, scale, ..g }, prev));
                }
            }
            self.chunk_at = Some(at);
            #[cfg(feature = "gpu")]
            self.gpu.clear();
        }
        let sel = doc.selection_stamp();
        let has_sel = doc.selection().is_some() && self.settings.outline != Outline::None;
        let mut tasks = Vec::new();
        let want = self.visible(1);
        for &at in &want {
            let c = self.chunks.get(&at);
            let stamp = View::chunk_stamp(doc, &g, at).unwrap_or(0);
            let key = BaseKey { look: look.clone(), size, depth: doc.depth(), stamp, display };
            if c.and_then(|c| c.base.as_ref()).is_none_or(|(k, _)| *k != key) {
                tasks.push(Task::Base(at, key));
            }
            let ok = OutKey { zoom: look.zoom, scale: look.scale, size, sel: if has_sel { sel } else { 0 } };
            if c.and_then(|c| c.outline.as_ref()).is_none_or(|(k, _)| *k != ok) {
                tasks.push(Task::Outline(at, ok));
            }
        }
        // forget chunks far from the view
        let keep = self.visible(2);
        self.chunks.retain(|k, _| keep.contains(k));
        self.wanted = tasks.clone();
        if tasks.is_empty() {
            self.old = None;
            return;
        }
        let shared = Arc::new(Shared { total: tasks.len(), ..Shared::default() });
        let cancel = Arc::new(AtomicBool::new(false));
        let (d, cache, threads, s2, c2) =
            (doc.clone(), self.cache.clone(), self.threads, shared.clone(), cancel.clone());
        let settings = self.settings.clone();
        LIVE_THREADS.fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::Builder::new().name("bk view".into()).spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let w = Work { doc: &d, cache: &cache, g, s: &settings, display: transform.as_ref() };
                run(&w, threads, &tasks, &c2, &s2)
            }))
            .unwrap_or_else(|_| Err(ImagingError::invalid("drawing the view failed")));
            *s2.end.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            s2.ended.notify_all();
            LIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
        });
        match thread {
            Ok(t) => self.job = Some(Job { cancel, shared, thread: Some(t) }),
            Err(_) => {
                LIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
                self.error = Some(ImagingError::invalid("could not start the view's thread"))
            }
        }
    }

    /// Puts in what a job finished.
    fn install_from(&mut self, j: &Job) {
        let made = std::mem::take(&mut *j.shared.made.lock().unwrap_or_else(|e| e.into_inner()));
        for m in made {
            match m {
                Made::Base(at, k, px) => {
                    let c = self.chunks.entry(at).or_default();
                    c.base = Some((k, px));
                }
                Made::Outline(at, k, o) => {
                    let c = self.chunks.entry(at).or_default();
                    c.outline = Some((k, o));
                }
            }
        }
    }

    fn install(&mut self) {
        let Some(j) = self.job.take() else { return };
        // The end first: a job that has ended has made everything, where one that ends just after its chunks were
        // looked at would be let go with its last ones. It stays in place, as a [`Waiter`] may be about to read it.
        let end = j.shared.end.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.install_from(&j);
        match end {
            None => self.job = Some(j),
            Some(r) => {
                drop(j);
                match r {
                    Ok(()) => {
                        if self.complete() {
                            self.old = None;
                        }
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }

    /// Whether every chunk the last update wanted is in.
    fn complete(&self) -> bool {
        self.wanted.iter().all(|t| match t {
            Task::Base(at, k) => self.chunks.get(at).and_then(|c| c.base.as_ref()).is_some_and(|(have, _)| have == k),
            Task::Outline(at, k) => {
                self.chunks.get(at).and_then(|c| c.outline.as_ref()).is_some_and(|(have, _)| have == k)
            }
        })
    }

    /// Where the work stands (what has finished is put in).
    pub fn state(&mut self) -> ViewState {
        self.install();
        if self.error.is_some() {
            ViewState::Failed
        } else if self.job.is_some() || !self.complete() {
            ViewState::Working
        } else {
            ViewState::Current
        }
    }

    /// The error that stopped the last update's drawing, if it failed.
    pub fn error(&self) -> Option<&ImagingError> {
        self.error.as_ref()
    }

    /// Chunks drawn and to draw for the last update (`(0, 0)` when nothing was to draw).
    pub fn progress(&self) -> (usize, usize) {
        match &self.job {
            Some(j) => (j.shared.done.load(Ordering::Relaxed).min(j.shared.total), j.shared.total),
            None => (self.wanted.len(), self.wanted.len()),
        }
    }

    /// Waits for the last update's drawing to end, then gives the state.
    pub fn wait(&mut self) -> ViewState {
        if let Some(j) = &self.job {
            let mut end = j.shared.end.lock().unwrap_or_else(|e| e.into_inner());
            while end.is_none() {
                end = j.shared.ended.wait(end).unwrap_or_else(|e| e.into_inner());
            }
        }
        self.state()
    }

    /// Waits at most `timeout` for the drawing to end, then gives the state.
    pub fn wait_for(&mut self, timeout: Duration) -> ViewState {
        if let Some(j) = &self.job {
            let end = j.shared.end.lock().unwrap_or_else(|e| e.into_inner());
            let _ = j.shared.ended.wait_timeout_while(end, timeout, |e| e.is_none());
        }
        self.state()
    }

    /// The drawing under way, to wait on without holding the view.
    pub(crate) fn waiter(&self) -> Option<Waiter> {
        self.job.as_ref().map(|j| Waiter(j.shared.clone()))
    }

    /// Stops the drawing (what has finished is kept); [`View::update`] starts again.
    pub fn cancel(&mut self) {
        if let Some(mut j) = self.job.take() {
            j.stop();
            self.install_from(&j);
        }
    }

    /// What the view shows of `doc`, exactly: [`View::update`], then [`View::wait`], then the view's pixels (RGBA8,
    /// its physical size).
    pub fn render(&mut self, doc: &Document) -> Result<Raster, ImagingError> {
        self.update(doc);
        if self.wait() == ViewState::Failed {
            return Err(self.error.clone().unwrap_or_else(|| ImagingError::invalid("drawing the view failed")));
        }
        let px = self.compose();
        Raster::from_bytes(self.w, self.h, crate::imaging::PixelFormat::RGBA8, &px)
    }

    /// The view's pixels as they are now (RGBA8, row by row): exact when [`View::state`] is
    /// [`ViewState::Current`], else with older chunks or the background where chunks are missing.
    pub fn pixels(&mut self) -> Vec<u8> {
        self.install();
        self.compose()
    }

    /// Draws the view into `out` (resized to the view's size), as [`View::pixels`].
    pub fn draw(&mut self, out: &mut Surface) {
        let px = self.pixels();
        *out = Surface::from_rgba(self.w, self.h, px).unwrap_or_else(|| Surface::new(0, 0));
    }

    /// Shows the view in a UI image (a viewport's, say: see [`Ui::add_viewport`](crate::ui::Ui::add_viewport)),
    /// replacing its pixels with [`View::pixels`].
    pub fn show(&mut self, ui: &mut crate::ui::Ui, image: crate::ui::ImageId) -> Result<(), crate::ui::UiError> {
        let mut s = Surface::new(0, 0);
        self.draw(&mut s);
        ui.update_image(image, &s)
    }
}

/// The canvas rectangle a chunk's pixels are drawn from (`None`: it shows none of the canvas): the canvas pixels
/// under its plane pixels' centres at 100% and above, the canvas under the level pixels its footprints cover below.
fn canvas_under(g: &Geo, i: i64, j: i64) -> Option<Rect64> {
    let (ex, ey) = (g.extent(g.w), g.extent(g.h));
    let (qx0, qy0) = ((i * CHUNK).max(0), (j * CHUNK).max(0));
    let (qx1, qy1) = (((i + 1) * CHUNK).min(ex), ((j + 1) * CHUNK).min(ey));
    if qx0 >= qx1 || qy0 >= qy1 {
        return None;
    }
    if g.zs >= 1.0 {
        let (x0, x1) = (g.pixel(qx0, g.w), g.pixel(qx1 - 1, g.w) + 1);
        let (y0, y1) = (g.pixel(qy0, g.h), g.pixel(qy1 - 1, g.h) + 1);
        return Some(Rect64 { x0, y0, x1, y1 });
    }
    let (l, _) = g.level();
    let span = |t: &[Taps], n: u32| {
        let k0 = t[0].first;
        let k1 = t.iter().map(|t| t.first + t.n as i64).max().unwrap_or(k0 + 1);
        ((k0 << l).min(n as i64), (k1 << l).min(n as i64))
    };
    let (x0, x1) = span(&taps(g, qx0, qx1, g.w), g.w);
    let (y0, y1) = span(&taps(g, qy0, qy1, g.h), g.h);
    Some(Rect64 { x0, y0, x1, y1 })
}

// ------------------------------------------------------------------ drawing a chunk

/// What drawing a chunk reads.
struct Work<'a> {
    doc: &'a Document,
    cache: &'a RenderCache,
    g: Geo,
    s: &'a ViewSettings,
    /// The display transform (none applied when `None`).
    display: Option<&'a Transform>,
}

fn run(
    w: &Work,
    threads: usize,
    tasks: &[Task],
    cancel: &Arc<AtomicBool>,
    shared: &Shared,
) -> Result<(), ImagingError> {
    let runner = Runner::new(threads).with_cancel(cancel.clone());
    let o = RenderOptions { threads: 1, cancel: Some(cancel.clone()) };
    runner.items(tasks.len(), |k| {
        let m = match &tasks[k] {
            Task::Base(at, key) => Made::Base(*at, key.clone(), Arc::new(base(w, *at, &o)?)),
            Task::Outline(at, key) => Made::Outline(*at, key.clone(), outline(w, *at)?.map(Arc::new)),
        };
        shared.made.lock().unwrap_or_else(|e| e.into_inner()).push(m);
        shared.done.fetch_add(1, Ordering::Relaxed);
        Ok(())
    })?;
    Ok(())
}

/// The level pixels one plane pixel's footprint covers along an axis, with their weights (summing to [`ONE`]).
#[derive(Clone, Copy, Default)]
struct Taps {
    first: i64,
    n: usize,
    w: [u64; 3],
}

/// The taps of plane pixels `q0..q1` (all showing the canvas) along an axis of `n` canvas pixels, below 100%.
fn taps(g: &Geo, q0: i64, q1: i64, n: u32) -> Vec<Taps> {
    let (l, r) = g.level();
    let len = (n as u64).div_ceil(1u64 << l) as f64;
    (q0..q1)
        .map(|q| {
            let a = (q as f64 / r).max(0.0);
            let b = ((q + 1) as f64 / r).min(len);
            let (k0, k1) = (a.floor() as i64, (b.ceil() as i64 - 1).max(a.floor() as i64));
            let count = ((k1 - k0 + 1) as usize).min(3);
            let span = b - a;
            let mut t = Taps { first: k0, n: count, w: [0; 3] };
            let mut sum = 0;
            for (m, w) in t.w.iter_mut().enumerate().take(count - 1) {
                let k = (k0 + m as i64) as f64;
                let ov = (k + 1.0).min(b) - k.max(a);
                *w = ((ov / span * ONE as f64).floor() as u64).min(ONE - sum);
                sum += *w;
            }
            t.w[count - 1] = ONE - sum;
            t
        })
        .collect()
}

/// The plane pixels of a chunk along an axis that show the canvas: `[from, to)`, chunk-local.
fn on_canvas(start: i64, extent: i64) -> (i64, i64) {
    ((-start).clamp(0, CHUNK), (extent - start).clamp(0, CHUNK))
}

/// The display byte of colour `c` of alpha `a` (codes up to `m`), weighed `wt` in all, over checker code `k`:
/// `num` is `Σ w · a · c + k · (m · wt − Σ w · a)`.
fn display(num: u128, m: u128, wt: u128) -> u8 {
    let d = m * m * wt;
    ((2 * num * 255 + d) / (2 * d)) as u8
}

/// `c` mixed with `line` by `line`'s alpha, rounded halves up.
fn mix(c: &mut [u8], line: [u8; 4]) {
    let a = line[3] as u32;
    for (v, l) in c.iter_mut().zip(line) {
        *v = ((2 * (l as u32 * a + *v as u32 * (255 - a)) + 255) / 510) as u8;
    }
}

/// A canvas raster's codes (RGBA), row by row.
fn codes(r: &Raster) -> Vec<u32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U16 {
        b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as u32).collect()
    } else {
        b.iter().map(|&v| v as u32).collect()
    }
}

/// A chunk's pixels (RGBA8): the background and edge around the canvas, the canvas over the checkerboard, the
/// grids.
fn base(w: &Work, (i, j): (i64, i64), o: &RenderOptions) -> Result<Vec<u8>, ImagingError> {
    let (g, s) = (&w.g, w.s);
    let n = CHUNK as usize;
    let mut px = vec![0u8; n * n * 4];
    let (qx0, qy0) = (i * CHUNK, j * CHUNK);
    let (ex, ey) = (g.extent(g.w), g.extent(g.h));
    let e = g.line();
    // around the canvas
    for y in 0..n {
        for x in 0..n {
            let (qx, qy) = (qx0 + x as i64, qy0 + y as i64);
            if (0..ex).contains(&qx) && (0..ey).contains(&qy) {
                continue;
            }
            let near = (-e..ex + e).contains(&qx) && (-e..ey + e).contains(&qy);
            let c = match s.edge {
                Some(c) if near => c,
                _ => s.background,
            };
            px[(y * n + x) * 4..(y * n + x) * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let (xa, xb) = on_canvas(qx0, ex);
    let (ya, yb) = on_canvas(qy0, ey);
    if xa >= xb || ya >= yb {
        return Ok(px);
    }
    let m: u128 = if w.doc.depth() == Depth::U16 { 65535 } else { 255 };
    let side = ((s.checker_size * g.scale).round() as i64).max(1);
    let checker = |c: [u8; 3]| c.map(|v| v as u128 * m / 255);
    let (light, dark) = (checker(s.checker_light), checker(s.checker_dark));
    let parity = |qx: i64, qy: i64| (qx.div_euclid(side) + qy.div_euclid(side)) & 1 == 1;
    if g.zs >= 1.0 {
        let cols: Vec<i64> = (xa..xb).map(|x| g.pixel(qx0 + x, g.w)).collect();
        let rows: Vec<i64> = (ya..yb).map(|y| g.pixel(qy0 + y, g.h)).collect();
        let (cx0, cy0) = (cols[0], rows[0]);
        let rect = Rect {
            x: cx0 as i32,
            y: cy0 as i32,
            w: (cols[cols.len() - 1] - cx0 + 1) as i32,
            h: (rows[rows.len() - 1] - cy0 + 1) as i32,
        };
        let r = Renderer::with_cache(w.cache.clone()).render(w.doc, rect, o)?;
        let r = match w.display {
            Some(t) => t.apply(&r, &Runner::new(1))?,
            None => r,
        };
        let c = codes(&r);
        let rw = rect.w as usize;
        for (y, &ny) in (ya..yb).zip(&rows) {
            for (x, &nx) in (xa..xb).zip(&cols) {
                let p = &c[(((ny - cy0) as usize) * rw + (nx - cx0) as usize) * 4..][..4];
                let k = if parity(qx0 + x, qy0 + y) { dark } else { light };
                let a = p[3] as u128;
                let o = ((y as usize) * n + x as usize) * 4;
                for ((d, &c), &kc) in px[o..o + 3].iter_mut().zip(&p[..3]).zip(&k) {
                    *d = display(c as u128 * a + kc * (m - a), m, 1);
                }
                px[o + 3] = 255;
            }
        }
    } else {
        let (l, _) = g.level();
        let tx = taps(g, qx0 + xa, qx0 + xb, g.w);
        let ty = taps(g, qy0 + ya, qy0 + yb, g.h);
        let kx0 = tx[0].first;
        let kx1 = tx.iter().map(|t| t.first + t.n as i64).max().unwrap_or(kx0 + 1);
        let ky0 = ty[0].first;
        let ky1 = ty.iter().map(|t| t.first + t.n as i64).max().unwrap_or(ky0 + 1);
        let rect = Rect { x: kx0 as i32, y: ky0 as i32, w: (kx1 - kx0) as i32, h: (ky1 - ky0) as i32 };
        let r = Renderer::with_cache(w.cache.clone()).render_level(w.doc, l, rect, o)?;
        let r = match w.display {
            Some(t) => t.apply(&r, &Runner::new(1))?,
            None => r,
        };
        let c = codes(&r);
        let rw = rect.w as usize;
        let wt = (ONE * ONE) as u128;
        for (y, t_y) in (ya..yb).zip(&ty) {
            for (x, t_x) in (xa..xb).zip(&tx) {
                let (mut p, mut alpha) = ([0u128; 3], 0u128);
                for (dy, &wy) in t_y.w[..t_y.n].iter().enumerate() {
                    let row = (t_y.first - ky0) as usize + dy;
                    for (dx, &wx) in t_x.w[..t_x.n].iter().enumerate() {
                        let q = &c[(row * rw + (t_x.first - kx0) as usize + dx) * 4..][..4];
                        let wa = (wx * wy) as u128 * q[3] as u128;
                        alpha += wa;
                        for (v, &cv) in p.iter_mut().zip(q) {
                            *v += wa * cv as u128;
                        }
                    }
                }
                let k = if parity(qx0 + x, qy0 + y) { dark } else { light };
                let o = ((y as usize) * n + x as usize) * 4;
                for ((d, &c), &kc) in px[o..o + 3].iter_mut().zip(&p).zip(&k) {
                    *d = display(c + kc * (m * wt - alpha), m, wt);
                }
                px[o + 3] = 255;
            }
        }
    }
    grids(g, s, &mut px, (qx0, qy0), (xa, xb), (ya, yb));
    Ok(px)
}

/// The grid line plane pixel `q` holds along an axis of `n` canvas pixels: `Some(true)` major, `Some(false)` minor.
fn grid_line(g: &Geo, grid: &Grid, q: i64, n: u32) -> Option<bool> {
    let sub = grid.subdivisions as f64;
    let step = grid.spacing / sub;
    let hits = |step: f64| {
        let k0 = ((q as f64 + 0.5) / (g.zs * step)).floor() as i64;
        (k0 - 1..=k0 + 1).find(|&k| k >= 1 && (k as f64 * step) < n as f64 && g.plane(k as f64 * step) == q)
    };
    if grid.spacing * g.zoom >= 8.0 && hits(grid.spacing).is_some() {
        return Some(true);
    }
    if grid.subdivisions > 1 && step * g.zoom >= 8.0 {
        return hits(step).map(|k| (k as u64).is_multiple_of(grid.subdivisions as u64));
    }
    None
}

/// The pixel grid and the user grid over a chunk's canvas pixels.
fn grids(g: &Geo, s: &ViewSettings, px: &mut [u8], (qx0, qy0): (i64, i64), (xa, xb): (i64, i64), (ya, yb): (i64, i64)) {
    let n = CHUNK as usize;
    let pixel_grid = s.pixel_grid.filter(|&z| g.zoom >= z).map(|_| s.pixel_grid_color);
    if let Some(line) = pixel_grid {
        let first = |q: i64, len: u32| q > 0 && g.pixel(q, len) != g.pixel(q - 1, len);
        let cols: Vec<bool> = (xa..xb).map(|x| first(qx0 + x, g.w)).collect();
        for y in ya..yb {
            let row = first(qy0 + y, g.h);
            for (x, &col) in (xa..xb).zip(&cols) {
                if row || col {
                    let o = (y as usize * n + x as usize) * 4;
                    mix(&mut px[o..o + 3], line);
                }
            }
        }
    }
    if let Some(grid) = &s.grid {
        let cols: Vec<Option<bool>> = (xa..xb).map(|x| grid_line(g, grid, qx0 + x, g.w)).collect();
        let major = grid.color;
        let minor = [major[0], major[1], major[2], major[3] / 2];
        for y in ya..yb {
            let row = grid_line(g, grid, qy0 + y, g.h);
            for (x, col) in (xa..xb).zip(&cols) {
                let line = match (row, *col) {
                    (Some(true), _) | (_, Some(true)) => major,
                    (Some(false), _) | (_, Some(false)) => minor,
                    _ => continue,
                };
                let o = (y as usize * n + x as usize) * 4;
                mix(&mut px[o..o + 3], line);
            }
        }
    }
}

/// A chunk's outline pixels (one byte each, 1 on the outline), or `None` when it holds none.
fn outline(w: &Work, (i, j): (i64, i64)) -> Result<Option<Vec<u8>>, ImagingError> {
    let (g, doc) = (&w.g, w.doc);
    let Some(sel) = doc.selection().filter(|_| w.s.outline != Outline::None) else { return Ok(None) };
    let e = g.line();
    let (ex, ey) = (g.extent(g.w), g.extent(g.h));
    let (qx0, qy0) = (i * CHUNK - e, j * CHUNK - e);
    let side = (CHUNK + 2 * e) as usize;
    let (xa, xb) = ((-qx0).clamp(0, side as i64), (ex - qx0).clamp(0, side as i64));
    let (ya, yb) = ((-qy0).clamp(0, side as i64), (ey - qy0).clamp(0, side as i64));
    if xa >= xb || ya >= yb {
        return Ok(None);
    }
    let cols: Vec<i64> = (xa..xb).map(|x| g.pixel(qx0 + x, g.w)).collect();
    let rows: Vec<i64> = (ya..yb).map(|y| g.pixel(qy0 + y, g.h)).collect();
    let (cx0, cy0) = (cols[0], rows[0]);
    let rect = Rect {
        x: cx0 as i32,
        y: cy0 as i32,
        w: (cols[cols.len() - 1] - cx0 + 1) as i32,
        h: (rows[rows.len() - 1] - cy0 + 1) as i32,
    };
    let fmt = sel.format();
    let mut buf = vec![0u8; rect.w as usize * rect.h as usize * fmt.bytes_per_pixel()];
    sel.read_rect(rect, fmt, &mut buf, rect.w as usize * fmt.bytes_per_pixel())?;
    let wide = fmt.depth == Depth::U16;
    let value = |x: i64, y: i64| -> bool {
        let k = ((y - cy0) * rect.w as i64 + (x - cx0)) as usize;
        if wide {
            u16::from_ne_bytes([buf[2 * k], buf[2 * k + 1]]) >= 32768
        } else {
            buf[k] >= 128
        }
    };
    let mut inside = vec![false; side * side];
    for (y, &ny) in (ya..yb).zip(&rows) {
        for (x, &nx) in (xa..xb).zip(&cols) {
            inside[y as usize * side + x as usize] = value(nx, ny);
        }
    }
    let at = |x: i64, y: i64| {
        x >= 0 && y >= 0 && (x as usize) < side && (y as usize) < side && inside[y as usize * side + x as usize]
    };
    let n = CHUNK as usize;
    let mut out = vec![0u8; n * n];
    let mut any = false;
    for y in 0..n as i64 {
        for x in 0..n as i64 {
            let (sx, sy) = (x + e, y + e);
            if !at(sx, sy) {
                continue;
            }
            let edge = (1..=e).any(|d| !at(sx - d, sy) || !at(sx + d, sy) || !at(sx, sy - d) || !at(sx, sy + d));
            if edge {
                out[y as usize * n + x as usize] = 1;
                any = true;
            }
        }
    }
    Ok(any.then_some(out))
}

// ------------------------------------------------------------------ putting the view together

impl View {
    /// The view's pixels from the chunks it holds (RGBA8).
    fn compose(&self) -> Vec<u8> {
        self.compose_box(Rect64::new(0, 0, self.w as i64, self.h as i64))
    }

    /// The view's pixels in view box `a` (physical, inside the view), RGBA8 row by row.
    fn compose_box(&self, a: Rect64) -> Vec<u8> {
        if a.is_empty() {
            return Vec::new();
        }
        let (aw, ah) = ((a.x1 - a.x0) as usize, (a.y1 - a.y0) as usize);
        let g = self.geo();
        let mut out;
        let mut extra = Vec::new();
        if !self.turned() {
            out = self.plane_pixels(a, &g);
            for (r, c) in self.rects(&g) {
                let m = r.meet(&a);
                for y in m.y0..m.y1 {
                    for x in m.x0..m.x1 {
                        let k = ((y - a.y0) as usize * aw + (x - a.x0) as usize) * 4;
                        out[k..k + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
            }
        } else {
            // the plane's pixels under the box, sampled at each pixel's centre turned back
            let p = self.plane_box(a, 1);
            let src = self.plane_pixels(p, &g);
            let (sw, sh) = (p.x1 - p.x0, p.y1 - p.y0);
            out = vec![0u8; aw * ah * 4];
            for y in a.y0..a.y1 {
                for x in a.x0..a.x1 {
                    let (px, py) = self.to_plane(x as f64 + 0.5, y as f64 + 0.5);
                    let (u, v) = (px - 0.5 - p.x0 as f64, py - 0.5 - p.y0 as f64);
                    let (fu, fv) = (u.floor(), v.floor());
                    let wx = ((u - fu) * 256.0).round() as u32;
                    let wy = ((v - fv) * 256.0).round() as u32;
                    let (iu, iv) = (fu.clamp(-1.0, sw as f64) as i64, fv.clamp(-1.0, sh as f64) as i64);
                    let at =
                        |i: i64, j: i64| (j.clamp(0, sh - 1) as usize * sw as usize + i.clamp(0, sw - 1) as usize) * 4;
                    let (k00, k10, k01, k11) = (at(iu, iv), at(iu + 1, iv), at(iu, iv + 1), at(iu + 1, iv + 1));
                    let k = ((y - a.y0) as usize * aw + (x - a.x0) as usize) * 4;
                    for c in 0..3 {
                        let top = src[k00 + c] as u32 * (256 - wx) + src[k10 + c] as u32 * wx;
                        let bot = src[k01 + c] as u32 * (256 - wx) + src[k11 + c] as u32 * wx;
                        out[k + c] = ((top * (256 - wy) + bot * wy + 32768) >> 16) as u8;
                    }
                    out[k + 3] = 255;
                }
            }
            extra = self.turned_rects();
        }
        let map = |x: f64, y: f64| self.to_screen_px(x, y);
        let d = overlay::Draw { map: &map, e: g.line(), scale: self.scale, phase: self.phase };
        if !extra.is_empty() {
            let _ = d.draw(&mut out, a, &extra);
        }
        if !self.overlay.is_empty() {
            let _ = d.draw(&mut out, a, &self.overlay);
        }
        out
    }

    /// The pixels of plane box `b` (physical, unturned; the view's own pixels when the view is not turned), from
    /// the chunks: the chunk's base, else the zoom before's or the background, then the outline.
    fn plane_pixels(&self, b: Rect64, g: &Geo) -> Vec<u8> {
        let (bw, bh) = ((b.x1 - b.x0) as usize, (b.y1 - b.y0) as usize);
        let mut out = vec![0u8; bw * bh * 4];
        let (ox, oy) = self.origin;
        let n = CHUNK as usize;
        let bg = self.settings.background;
        let (i0, i1) = ((b.x0 - ox).div_euclid(CHUNK), (b.x1 - 1 - ox).div_euclid(CHUNK));
        let (j0, j1) = ((b.y0 - oy).div_euclid(CHUNK), (b.y1 - 1 - oy).div_euclid(CHUNK));
        for j in j0..=j1 {
            for i in i0..=i1 {
                // the part of the box this chunk covers
                let (vx0, vy0) = (i * CHUNK + ox, j * CHUNK + oy);
                let (xa, xb) = (vx0.max(b.x0), (vx0 + CHUNK).min(b.x1));
                let (ya, yb) = (vy0.max(b.y0), (vy0 + CHUNK).min(b.y1));
                let chunk = self.chunks.get(&(i, j));
                match chunk.and_then(|c| c.base.as_ref()) {
                    Some((_, px)) => {
                        for y in ya..yb {
                            let src = ((y - vy0) as usize * n + (xa - vx0) as usize) * 4;
                            let dst = ((y - b.y0) as usize * bw + (xa - b.x0) as usize) * 4;
                            let len = (xb - xa) as usize * 4;
                            out[dst..dst + len].copy_from_slice(&px[src..src + len]);
                        }
                    }
                    None => {
                        // older chunks at the zoom before, scaled; else the background
                        for y in ya..yb {
                            for x in xa..xb {
                                let c = self.old_pixel(g, x - ox, y - oy).unwrap_or([bg[0], bg[1], bg[2], 255]);
                                out[((y - b.y0) as usize * bw + (x - b.x0) as usize) * 4..][..4].copy_from_slice(&c);
                            }
                        }
                    }
                }
                if let Some((_, Some(mask))) = chunk.and_then(|c| c.outline.as_ref()) {
                    let e = g.line();
                    for y in ya..yb {
                        for x in xa..xb {
                            let (lx, ly) = ((x - vx0) as usize, (y - vy0) as usize);
                            if mask[ly * n + lx] == 1 {
                                let c = self.outline_color(x - ox, y - oy, e);
                                out[((y - b.y0) as usize * bw + (x - b.x0) as usize) * 4..][..4].copy_from_slice(&c);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// A turned view's bounds and guides, as overlay lines (drawn on the screen, so they stay sharp).
    fn turned_rects(&self) -> Vec<Overlay> {
        let mut v = Vec::new();
        if let Some(b) = self.bounds.filter(|b| !b.is_empty()) {
            let (x0, y0, x1, y1) = (b.x0 as f64, b.y0 as f64, b.x1 as f64, b.y1 as f64);
            let c = self.settings.bounds_color;
            v.push(Overlay::Path {
                points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
                closed: true,
                line: OverlayLine::Solid([c[0], c[1], c[2], 255]),
            });
        }
        if !self.guides.is_empty() {
            // the canvas the view's corners show, so a guide reaches across the view
            let c = [(0.0, 0.0), (self.w as f64, 0.0), (0.0, self.h as f64), (self.w as f64, self.h as f64)]
                .map(|(x, y)| self.to_canvas_px(x, y));
            let lo = |k: usize| c.iter().map(|p| if k == 0 { p.0 } else { p.1 }).fold(f64::INFINITY, f64::min) - 1.0;
            let hi =
                |k: usize| c.iter().map(|p| if k == 0 { p.0 } else { p.1 }).fold(f64::NEG_INFINITY, f64::max) + 1.0;
            let gc = self.settings.guide_color;
            let line = OverlayLine::Solid([gc[0], gc[1], gc[2], 255]);
            for gd in &self.guides {
                let points = match *gd {
                    Guide::Vertical(x) => vec![(x, lo(1)), (x, hi(1))],
                    Guide::Horizontal(y) => vec![(lo(0), y), (hi(0), y)],
                };
                v.push(Overlay::Path { points, closed: false, line });
            }
        }
        v
    }

    /// The ants' (or the static outline's) colour at plane pixel `(qx, qy)`.
    fn outline_color(&self, qx: i64, qy: i64, e: i64) -> [u8; 4] {
        match self.settings.outline {
            Outline::Static(c) => [c[0], c[1], c[2], 255],
            _ => {
                if (qx + qy + self.phase as i64 * e).div_euclid(4 * e) & 1 == 0 {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                }
            }
        }
    }

    /// A pixel of the chunks at the zoom before, for plane pixel `(qx, qy)` now.
    fn old_pixel(&self, g: &Geo, qx: i64, qy: i64) -> Option<[u8; 4]> {
        let (og, chunks) = self.old.as_ref()?;
        let f = |q: i64| (((q as f64 + 0.5) / g.zs) * og.zs).floor() as i64;
        let (px, py) = (f(qx), f(qy));
        let c = chunks.get(&(px.div_euclid(CHUNK), py.div_euclid(CHUNK)))?;
        let (_, base) = c.base.as_ref()?;
        let k = (py.rem_euclid(CHUNK) * CHUNK + px.rem_euclid(CHUNK)) as usize * 4;
        Some([base[k], base[k + 1], base[k + 2], 255])
    }

    /// The bounds' border and the guides, as view rectangles (physical, not cut to the view) and their colours.
    fn rects(&self, g: &Geo) -> Vec<(Rect64, [u8; 3])> {
        let (ox, oy) = self.origin;
        let e = g.line();
        let mut v = Vec::new();
        if let Some(b) = self.bounds.filter(|b| !b.is_empty()) {
            let (p0, mut p1) = (g.plane(b.x0 as f64), g.plane(b.x1 as f64));
            let (q0, mut q1) = (g.plane(b.y0 as f64), g.plane(b.y1 as f64));
            p1 = p1.max(p0 + 1);
            q1 = q1.max(q0 + 1);
            let c = self.settings.bounds_color;
            let r = |x0: i64, y0: i64, x1: i64, y1: i64| Rect64 { x0: x0 + ox, y0: y0 + oy, x1: x1 + ox, y1: y1 + oy };
            v.push((r(p0, q0, p1, (q0 + e).min(q1)), c));
            v.push((r(p0, (q1 - e).max(q0), p1, q1), c));
            v.push((r(p0, q0, (p0 + e).min(p1), q1), c));
            v.push((r((p1 - e).max(p0), q0, p1, q1), c));
        }
        let c = self.settings.guide_color;
        for gd in &self.guides {
            match *gd {
                Guide::Vertical(x) => {
                    let p = g.plane(x).saturating_add(ox);
                    v.push((Rect64 { x0: p, y0: 0, x1: p.saturating_add(e), y1: self.h as i64 }, c));
                }
                Guide::Horizontal(y) => {
                    let p = g.plane(y).saturating_add(oy);
                    v.push((Rect64 { x0: 0, y0: p, x1: self.w as i64, y1: p.saturating_add(e) }, c));
                }
            }
        }
        v
    }
}

// ------------------------------------------------------------------ the GPU

#[cfg(feature = "gpu")]
struct GpuChunk {
    base: Option<(usize, crate::gpu::GpuImage)>,
    outline: Option<(usize, u8, crate::gpu::GpuImage)>,
}

#[cfg(feature = "gpu")]
impl View {
    /// Draws the view onto a GPU canvas with its top-left corner at `(x, y)`: each chunk is a texture uploaded
    /// once (again only when it is drawn again), the outline a texture per chunk holding some (uploaded again when
    /// the ants' phase moves), the bounds and guides filled rectangles: the same pixels as [`View::pixels`].
    pub fn draw_gpu(&mut self, canvas: &mut crate::gpu::Canvas, x: i32, y: i32) -> Result<(), crate::gpu::GpuError> {
        use crate::gpu::GpuImage;
        self.install();
        let ctx = canvas.context().clone();
        if self.turned() {
            // a turned view is put together on the CPU and shown as one picture (the same pixels)
            self.gpu.clear();
            if self.w > 0 && self.h > 0 {
                let s = Surface::from_rgba(self.w, self.h, self.compose()).expect("the view's pixels");
                canvas.blit(&GpuImage::from_surface(&ctx, &s)?, x, y);
            }
            return Ok(());
        }
        if self.gpu.values().any(|c| c.base.as_ref().is_some_and(|(_, g)| !Arc::ptr_eq(g.context(), &ctx))) {
            self.gpu.clear();
        }
        let g = self.geo();
        let (ox, oy) = self.origin;
        let (vw, vh) = (self.w as i64, self.h as i64);
        let view = Rect { x, y, w: vw as i32, h: vh as i32 };
        let old_clip = canvas.clip();
        canvas.set_clip(Some(view));
        let bg = self.settings.background;
        let vis = self.visible(0);
        let mut gpu = std::mem::take(&mut self.gpu);
        gpu.retain(|k, _| vis.contains(k));
        for &(i, j) in &vis {
            let (cx, cy) = ((i * CHUNK + ox) as i32 + x, (j * CHUNK + oy) as i32 + y);
            let chunk = self.chunks.get(&(i, j));
            let slot = gpu.entry((i, j)).or_insert(GpuChunk { base: None, outline: None });
            match chunk.and_then(|c| c.base.as_ref()) {
                Some((_, px)) => {
                    let id = Arc::as_ptr(px) as usize;
                    if slot.base.as_ref().is_none_or(|(have, _)| *have != id) {
                        let s = Surface::from_rgba(CHUNK as u32, CHUNK as u32, px.to_vec()).expect("a chunk");
                        slot.base = Some((id, GpuImage::from_surface(&ctx, &s)?));
                    }
                    if let Some((_, img)) = &slot.base {
                        canvas.blit(img, cx, cy);
                    }
                }
                None => {
                    // draw what the software path shows there
                    slot.base = None;
                    let mut px = vec![0u8; (CHUNK * CHUNK * 4) as usize];
                    for yy in 0..CHUNK {
                        for xx in 0..CHUNK {
                            let c = self
                                .old_pixel(&g, i * CHUNK + xx, j * CHUNK + yy)
                                .unwrap_or([bg[0], bg[1], bg[2], 255]);
                            px[((yy * CHUNK + xx) * 4) as usize..][..4].copy_from_slice(&c);
                        }
                    }
                    let s = Surface::from_rgba(CHUNK as u32, CHUNK as u32, px).expect("a chunk");
                    canvas.blit(&GpuImage::from_surface(&ctx, &s)?, cx, cy);
                }
            }
            match chunk.and_then(|c| c.outline.as_ref()) {
                Some((_, Some(mask))) => {
                    let id = Arc::as_ptr(mask) as usize;
                    let fresh = slot.outline.as_ref().is_some_and(|(have, p, _)| *have == id && *p == self.phase);
                    if !fresh {
                        let e = g.line();
                        let mut px = vec![0u8; (CHUNK * CHUNK * 4) as usize];
                        for (k, &m) in mask.iter().enumerate() {
                            if m == 1 {
                                let (lx, ly) = (k as i64 % CHUNK, k as i64 / CHUNK);
                                let c = self.outline_color(i * CHUNK + lx, j * CHUNK + ly, e);
                                px[k * 4..k * 4 + 4].copy_from_slice(&c);
                            }
                        }
                        let s = Surface::from_rgba(CHUNK as u32, CHUNK as u32, px).expect("a chunk");
                        slot.outline = Some((id, self.phase, GpuImage::from_surface(&ctx, &s)?));
                    }
                    if let Some((_, _, img)) = &slot.outline {
                        canvas.blit(img, cx, cy);
                    }
                }
                _ => slot.outline = None,
            }
        }
        for (r, c) in self.rects(&g) {
            let (x0, x1) = (r.x0.clamp(0, vw), r.x1.clamp(0, vw));
            let (y0, y1) = (r.y0.clamp(0, vh), r.y1.clamp(0, vh));
            if x1 > x0 && y1 > y0 {
                let rect = Rect { x: x0 as i32 + x, y: y0 as i32 + y, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
                canvas.fill_rect(rect, crate::surface::Color::new(c[0], c[1], c[2], 255));
            }
        }
        if !self.overlay.is_empty() {
            // the box the overlay draws on, put together on the CPU (chunks, outline, bounds, guides, overlay)
            let map = |cx: f64, cy: f64| self.to_screen_px(cx, cy);
            let d = overlay::Draw { map: &map, e: g.line(), scale: self.scale, phase: self.phase };
            let b = d.bounds(&self.overlay).map(|b| b.meet(&Rect64::new(0, 0, vw, vh)));
            if let Some(b) = b.filter(|b| !b.is_empty()) {
                let px = self.compose_box(b);
                let s = Surface::from_rgba((b.x1 - b.x0) as u32, (b.y1 - b.y0) as u32, px).expect("a box");
                canvas.blit(&GpuImage::from_surface(&ctx, &s)?, b.x0 as i32 + x, b.y0 as i32 + y);
            }
        }
        canvas.set_clip(Some(old_clip));
        self.gpu = gpu;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::Depth;

    /// A view whose drawing has ended with nothing looked at yet, and what its job shares.
    fn drawn() -> (View, Arc<Shared>) {
        let doc = Document::new(64, 64, Depth::U8).unwrap();
        let mut v = View::new(64, 64, 1.0).unwrap();
        v.update(&doc);
        let patience = Duration::from_secs(if cfg!(miri) { 600 } else { 60 });
        assert!(v.waiter().unwrap().wait(Some(patience)));
        let shared = v.job.as_ref().unwrap().shared.clone();
        (v, shared)
    }

    #[test]
    fn a_job_that_ends_while_it_is_looked_at_loses_nothing() {
        let (mut v, shared) = drawn();
        // back to just before the last chunks came; the lock holds `state` where it looks for the end
        let mut end = shared.end.lock().unwrap();
        let made = std::mem::take(&mut *shared.made.lock().unwrap());
        assert!(!made.is_empty());
        let result = end.take();
        std::thread::scope(|s| {
            let look = s.spawn(|| v.state());
            std::thread::sleep(Duration::from_millis(100));
            *shared.made.lock().unwrap() = made;
            *end = result;
            drop(end);
            assert_eq!(look.join().unwrap(), ViewState::Current);
        });
    }

    #[test]
    fn looking_at_the_state_leaves_the_end_for_a_waiter() {
        let (mut v, _shared) = drawn();
        let w = v.waiter().unwrap();
        assert_eq!(v.state(), ViewState::Current);
        assert!(w.wait(Some(Duration::from_millis(200))), "the drawing has ended");
    }
}
