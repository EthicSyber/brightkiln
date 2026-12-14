//! Running imaging work on several threads with results that do not depend on the thread count.

use super::raster::{alloc_zeroed, Raster, TILE};
use super::{ImagingError, PixelFormat};
use crate::surface::Rect;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Runs imaging work on threads.
///
/// Work is always cut into the same items for a given image (its tiles, or bands of a fixed height), never into
/// one piece per thread, and each item's result goes to its own slot, so a result is bit-identical whatever the
/// thread count. Threads take items in order from a shared counter. When items fail, the error of the first
/// failing item (in item order) is returned.
///
/// ```
/// use brightkiln::imaging::{PixelFormat, Runner};
/// // A gradient made tile by tile on all cores; the result matches a single-threaded run byte for byte.
/// let make = |threads| {
///     Runner::new(threads)
///         .map_tiles(600, 300, PixelFormat::GREY8, |r, px| {
///             for (i, p) in px.iter_mut().enumerate() {
///                 *p = ((r.x as usize + i % r.w as usize) % 256) as u8;
///             }
///             Ok(())
///         })
///         .unwrap()
/// };
/// assert_eq!(make(0), make(1));
/// assert!(Runner::new(0).threads() >= 1);
/// ```
#[derive(Clone, Debug, Default)]
pub struct Runner {
    threads: usize,
    cancel: Option<Arc<AtomicBool>>,
}

impl Runner {
    /// A runner using `threads` threads; 0 means one per available core.
    pub fn new(threads: usize) -> Runner {
        Runner { threads, cancel: None }
    }

    /// The number of threads this runner uses (at least 1).
    pub fn threads(&self) -> usize {
        match self.threads {
            0 => std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            n => n,
        }
    }

    /// Checks `flag` before each item: once it is set, no further items start and the run fails with
    /// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled).
    ///
    /// ```
    /// use brightkiln::imaging::{ErrorKind, Runner};
    /// use std::sync::{atomic::AtomicBool, Arc};
    /// let stop = Arc::new(AtomicBool::new(true));
    /// let e = Runner::new(2).with_cancel(stop).bands(1000, 10, |_, _| Ok(())).unwrap_err();
    /// assert_eq!(e.kind, ErrorKind::Cancelled);
    /// ```
    pub fn with_cancel(mut self, flag: Arc<AtomicBool>) -> Runner {
        self.cancel = Some(flag);
        self
    }

    /// The same runner on one thread (keeping its cancel flag).
    pub(crate) fn single(&self) -> Runner {
        self.with_threads(1)
    }

    /// The same runner on `n` threads (at least 1; keeping its cancel flag): for a call that takes a runner when
    /// its options already say how many threads to use.
    ///
    /// ```
    /// use brightkiln::imaging::Runner;
    /// assert_eq!(Runner::new(0).with_threads(3).threads(), 3);
    /// assert_eq!(Runner::new(4).with_threads(0).threads(), 1);
    /// ```
    pub fn with_threads(&self, n: usize) -> Runner {
        Runner { threads: n.max(1), cancel: self.cancel.clone() }
    }

    /// The cancel flag, if the runner has one.
    #[cfg_attr(not(feature = "audio"), allow(dead_code))]
    pub(crate) fn cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.cancel.clone()
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Whether this runner has a cancel flag: the long calls outside imaging (`_on` forms) then work in smaller
    /// steps so that they can stop soon after it is set. Their results never depend on it.
    pub(crate) fn has_cancel(&self) -> bool {
        self.cancel.is_some()
    }

    /// Runs `f(i, part)` for every part (each taken by one thread, by value: disjoint `&mut` slices, say).
    pub(crate) fn each<P: Send>(
        &self,
        parts: Vec<P>,
        f: impl Fn(usize, P) -> Result<(), ImagingError> + Sync,
    ) -> Result<(), ImagingError> {
        let slots: Vec<std::sync::Mutex<Option<P>>> =
            parts.into_iter().map(|p| std::sync::Mutex::new(Some(p))).collect();
        self.items(slots.len(), |i| {
            let p = slots[i].lock().unwrap_or_else(|e| e.into_inner()).take().expect("each part once");
            f(i, p)
        })?;
        Ok(())
    }

    /// Runs `f(i)` for every item `0..n` and returns the results in item order.
    pub(crate) fn items<T: Send>(
        &self,
        n: usize,
        f: impl Fn(usize) -> Result<T, ImagingError> + Sync,
    ) -> Result<Vec<T>, ImagingError> {
        let threads = self.threads().min(n);
        if threads <= 1 {
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                if self.cancelled() {
                    return Err(ImagingError::cancelled());
                }
                out.push(f(i)?);
            }
            return Ok(out);
        }
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let (f, next, stop) = (&f, &next, &stop);
        let parts: Vec<Vec<(usize, Result<T, ImagingError>)>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(move || {
                        let mut mine = Vec::new();
                        while !stop.load(Ordering::Relaxed) {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= n {
                                break;
                            }
                            let r = if self.cancelled() { Err(ImagingError::cancelled()) } else { f(i) };
                            if r.is_err() {
                                stop.store(true, Ordering::Relaxed);
                            }
                            mine.push((i, r));
                        }
                        mine
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
        });
        let mut all: Vec<(usize, Result<T, ImagingError>)> = parts.into_iter().flatten().collect();
        all.sort_by_key(|(i, _)| *i);
        // Every item before a failing one was taken before it, so the first error in item order is always here.
        let mut out = Vec::with_capacity(n);
        for (_, r) in all {
            out.push(r?);
        }
        Ok(out)
    }

    /// Builds a new raster of `w` x `h` pixels in `fmt` tile by tile: `f(rect, pixels)` fills one tile, given its
    /// rectangle in the image and its pixels tightly packed (`rect.w` pixels per row), starting at zero. An indexed
    /// raster made this way has an empty palette (set one with [`Raster::set_palette`]).
    pub fn map_tiles(
        &self,
        w: u32,
        h: u32,
        fmt: PixelFormat,
        f: impl Fn(Rect, &mut [u8]) -> Result<(), ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        let shell = Raster::shell(w, h, fmt)?;
        let bpp = fmt.bytes_per_pixel();
        let tiles = self.items(shell.tile_count(), |t| {
            let r = shell.tile_rect(t);
            let mut px = alloc_zeroed(r.w as usize * r.h as usize * bpp)?;
            f(r, &mut px)?;
            Ok(Arc::new(px))
        })?;
        Ok(shell.with_tiles(tiles))
    }

    /// Calls `f(y0, rows)` for each band of `band` rows (0 means [`TILE`]) of an image `h` rows tall, the last band
    /// cut to the image, and returns the results in band order. The bands depend only on `h` and `band`.
    ///
    /// ```
    /// use brightkiln::imaging::Runner;
    /// let bands = Runner::new(3).bands(600, 0, |y0, rows| Ok((y0, rows))).unwrap();
    /// assert_eq!(bands, vec![(0, 256), (256, 256), (512, 88)]);
    /// ```
    pub fn bands<T: Send>(
        &self,
        h: u32,
        band: u32,
        f: impl Fn(u32, u32) -> Result<T, ImagingError> + Sync,
    ) -> Result<Vec<T>, ImagingError> {
        let band = if band == 0 { TILE } else { band };
        let n = h.div_ceil(band) as usize;
        self.items(n, |i| {
            let y0 = i as u32 * band;
            f(y0, band.min(h - y0))
        })
    }
}
