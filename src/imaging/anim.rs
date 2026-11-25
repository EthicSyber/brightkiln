//! Animations: [`AnimatedRaster`] and composing its frames.

use super::raster::alloc_zeroed;
use super::{ConvertOptions, Depth, ImageMeta, ImagingError, Mode, PixelFormat, Raster};
use crate::Rect;

/// How long a frame is shown: `num / den` seconds. A `den` of 0 means 100 (hundredths of a second), as in APNG.
///
/// GIF stores hundredths of a second, WebP milliseconds and APNG a fraction of two 16-bit numbers; a fraction holds
/// each of them exactly. Equality compares the fields, so 1/10 and 10/100 are different values of the same length.
///
/// ```
/// use brightkiln::imaging::Delay;
/// let d = Delay { num: 1, den: 30 };
/// assert_eq!(d.ms_rounded(), 33);
/// assert_eq!(d.centis_rounded(), 3);
/// assert_eq!(Delay::from_ms(250).secs_f64(), 0.25);
/// assert_eq!(Delay { num: 7, den: 0 }.secs_f64(), 0.07);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Delay {
    /// The numerator, in seconds.
    pub num: u32,
    /// The denominator (0 means 100).
    pub den: u32,
}

impl Delay {
    /// A delay of `ms` milliseconds.
    pub fn from_ms(ms: u32) -> Delay {
        Delay { num: ms, den: 1000 }
    }

    /// A delay of `cs` hundredths of a second (GIF's unit).
    pub fn from_centis(cs: u32) -> Delay {
        Delay { num: cs, den: 100 }
    }

    /// The denominator, with 0 read as 100.
    pub fn denominator(self) -> u32 {
        if self.den == 0 {
            100
        } else {
            self.den
        }
    }

    /// The delay in seconds.
    pub fn secs_f64(self) -> f64 {
        self.num as f64 / self.denominator() as f64
    }

    /// The delay in whole units of `1 / per_second` of a second, rounded to nearest (halves up).
    pub(crate) fn in_units(self, per_second: u64) -> u64 {
        let d = self.denominator() as u64;
        (self.num as u64 * per_second + d / 2) / d
    }

    /// The delay in milliseconds, rounded to nearest.
    pub fn ms_rounded(self) -> u64 {
        self.in_units(1000)
    }

    /// The delay in hundredths of a second, rounded to nearest.
    pub fn centis_rounded(self) -> u64 {
        self.in_units(100)
    }
}

/// What happens to a frame's rectangle after the frame has been shown, before the next frame is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dispose {
    /// Leave the frame on the canvas (the default).
    #[default]
    None,
    /// Clear the frame's rectangle to the background (transparent, unless [`ComposeBackground::FileColour`]).
    Background,
    /// Put the frame's rectangle back as it was before the frame was drawn.
    Previous,
}

/// How a frame is drawn into its rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Replace the pixels there, alpha included (the default).
    #[default]
    Source,
    /// Draw over them ("over" compositing with straight alpha): clear pixels leave the canvas as it is.
    Over,
}

/// One frame of an [`AnimatedRaster`].
#[derive(Clone, Debug, PartialEq)]
pub struct AnimFrame {
    /// The frame's pixels, in any format (GIF frames are indexed, with their own palette).
    pub raster: Raster,
    /// Where the frame's left edge is on the canvas.
    pub x: u32,
    /// Where the frame's top edge is on the canvas.
    pub y: u32,
    /// How long the frame is shown.
    pub delay: Delay,
    /// What happens to the frame's rectangle after it is shown.
    pub dispose: Dispose,
    /// How the frame is drawn.
    pub blend: Blend,
}

impl AnimFrame {
    /// A frame at the canvas's top-left corner, left in place ([`Dispose::None`]) and drawn with
    /// [`Blend::Source`].
    pub fn new(raster: Raster, delay: Delay) -> AnimFrame {
        AnimFrame { raster, x: 0, y: 0, delay, dispose: Dispose::None, blend: Blend::Source }
    }

    /// The frame's rectangle on the canvas.
    pub fn rect(&self) -> Rect {
        Rect { x: self.x as i32, y: self.y as i32, w: self.raster.width() as i32, h: self.raster.height() as i32 }
    }
}

/// An animation: frames placed on a canvas, each shown for its delay, played `plays` times.
///
/// An animation is a canvas size and a list of [`AnimFrame`]s, each a [`Raster`] in any format placed somewhere on
/// the canvas, shown for its [`Delay`]. Frames are kept as the file stores them (a GIF frame stays indexed with its
/// own palette), not composed: [`AnimatedRaster::canvases`] composes them, one full canvas per frame, the way
/// players show them:
///
/// 1. the canvas starts transparent (or the [`AnimatedRaster::background`] colour, see [`ComposeBackground`]);
/// 2. each frame is drawn into its rectangle, replacing the pixels there ([`Blend::Source`]) or over them
///    ([`Blend::Over`]), and that canvas is the frame's picture;
/// 3. before the next frame, the frame's rectangle is left as it is ([`Dispose::None`]), cleared to the background
///    ([`Dispose::Background`]) or put back as it was before the frame was drawn ([`Dispose::Previous`]).
///
/// [`decode_animated`](super::decode_animated) reads animations from GIF, PNG (APNG) and WebP files and gives other
/// files as one frame;
/// [`encode_animated`](super::encode_animated) writes them.
///
/// ```
/// use brightkiln::imaging::{AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Dispose, PixelFormat, Raster};
///
/// let mut red = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
/// red.fill([1.0, 0.0, 0.0, 1.0]);
/// let mut blue = Raster::new(1, 1, PixelFormat::RGBA8).unwrap();
/// blue.fill([0.0, 0.0, 1.0, 1.0]);
/// let mut anim = AnimatedRaster::new(2, 2);
/// anim.frames.push(AnimFrame::new(red, Delay::from_ms(100)));
/// anim.frames.push(AnimFrame { x: 1, y: 1, dispose: Dispose::Background, blend: Blend::Over,
///                              ..AnimFrame::new(blue, Delay::from_ms(50)) });
/// let pictures: Vec<Raster> = anim.canvases(&ComposeOptions::default()).unwrap().map(|c| c.unwrap()).collect();
/// assert_eq!(pictures[1].get_pixel(0, 0), Some([1.0, 0.0, 0.0, 1.0])); // the red frame stays
/// assert_eq!(pictures[1].get_pixel(1, 1), Some([0.0, 0.0, 1.0, 1.0])); // with the blue one over it
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedRaster {
    /// The canvas width.
    pub width: u32,
    /// The canvas height.
    pub height: u32,
    /// The frames, in the order they are shown.
    pub frames: Vec<AnimFrame>,
    /// How many times the animation plays (0: forever). A GIF file's loop count is the number of times it plays
    /// again after the first, so a GIF that loops 3 times plays 4 times; a GIF without a loop count plays once.
    /// APNG's `num_plays` and WebP's loop count are the number of plays.
    pub plays: u32,
    /// A background colour the file suggests (8-bit straight RGBA). Players and [`AnimatedRaster::canvases`]
    /// use a transparent background unless asked ([`ComposeBackground::FileColour`]).
    pub background: Option<[u8; 4]>,
    /// An image for readers that do not animate, which is not one of the frames (APNG files can hold one).
    /// Writers of formats without such an image ignore it.
    pub still: Option<Raster>,
    /// The file's metadata (for GIF files: comments as `Comment` text entries, the ICC profile, XMP and the pixel
    /// aspect ratio as a [`Density`](super::Density) without a unit).
    pub meta: ImageMeta,
}

/// The background [`AnimatedRaster::canvases`] starts from and clears to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ComposeBackground {
    /// Transparent black, what browsers, libwebp and gifsicle use (the default).
    #[default]
    Transparent,
    /// The file's [`AnimatedRaster::background`] colour (transparent when there is none).
    FileColour,
}

/// The arithmetic of [`Blend::Over`] for pixels that are neither clear nor opaque.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OverMath {
    /// Straight-alpha "over", rounded to nearest (the default).
    #[default]
    Exact,
    /// libwebp's integer approximation (its animation decoder's), for canvases that match libwebp's bit for bit:
    /// as libwebp does, a key frame (the first frame; a frame covering the canvas that has no alpha or replaces
    /// what is there; or a frame after one cleared to the background that covered the canvas or was a key frame
    /// itself) is not blended, nor are a frame's pixels inside the rectangle of the frame before it when that one
    /// was cleared (those rules on the transparent background only). 16-bit canvases use [`OverMath::Exact`].
    Libwebp,
}

/// Options for [`AnimatedRaster::canvases`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposeOptions {
    /// The canvases' format: [`PixelFormat::RGBA8`] (the default) or [`PixelFormat::RGBA16`].
    pub format: PixelFormat,
    /// The background.
    pub background: ComposeBackground,
    /// The arithmetic of partly transparent pixels drawn over others.
    pub over: OverMath,
}

impl Default for ComposeOptions {
    fn default() -> Self {
        ComposeOptions {
            format: PixelFormat::RGBA8,
            background: ComposeBackground::default(),
            over: OverMath::default(),
        }
    }
}

impl AnimatedRaster {
    /// An animation with a `width` x `height` canvas and no frames yet, playing forever.
    pub fn new(width: u32, height: u32) -> AnimatedRaster {
        AnimatedRaster {
            width,
            height,
            frames: Vec::new(),
            plays: 0,
            background: None,
            still: None,
            meta: ImageMeta::default(),
        }
    }

    /// An animation of one frame: `raster` filling the canvas, played once.
    pub fn still_image(raster: Raster, meta: ImageMeta) -> AnimatedRaster {
        let (width, height) = (raster.width(), raster.height());
        AnimatedRaster {
            width,
            height,
            frames: vec![AnimFrame::new(raster, Delay::from_ms(0))],
            plays: 1,
            background: None,
            still: None,
            meta,
        }
    }

    /// Checks that the animation can be composed and written: a canvas with pixels, at least one frame, and every
    /// frame with pixels and inside the canvas.
    ///
    /// ```
    /// use brightkiln::imaging::{AnimFrame, AnimatedRaster, Delay, PixelFormat, Raster};
    /// let mut a = AnimatedRaster::new(4, 4);
    /// assert!(a.validate().is_err()); // no frames
    /// let f = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
    /// a.frames.push(AnimFrame { x: 3, ..AnimFrame::new(f, Delay::from_ms(10)) });
    /// assert_eq!(a.validate().unwrap_err().message, "frame 0 does not fit on the 4 x 4 canvas");
    /// ```
    pub fn validate(&self) -> Result<(), ImagingError> {
        if self.width == 0 || self.height == 0 {
            return Err(ImagingError::invalid("the canvas has no pixels"));
        }
        if self.width as u64 * self.height as u64 > crate::BK_MAX_PIXELS {
            return Err(ImagingError::limit("the canvas is too large"));
        }
        if self.frames.is_empty() {
            return Err(ImagingError::invalid("the animation has no frames"));
        }
        for (i, f) in self.frames.iter().enumerate() {
            let (w, h) = (f.raster.width() as u64, f.raster.height() as u64);
            if w == 0 || h == 0 {
                return Err(ImagingError::invalid(format!("frame {i} has no pixels")));
            }
            if f.x as u64 + w > self.width as u64 || f.y as u64 + h > self.height as u64 {
                return Err(ImagingError::invalid(format!(
                    "frame {i} does not fit on the {} x {} canvas",
                    self.width, self.height
                )));
            }
        }
        Ok(())
    }

    /// The composed canvases, one per frame, in order (see [`AnimatedRaster`]). Only one canvas (and, for
    /// [`Dispose::Previous`], one copy of a frame's rectangle) is held at a time.
    pub fn canvases(&self, opts: &ComposeOptions) -> Result<Canvases<'_>, ImagingError> {
        self.validate()?;
        let wide = match opts.format {
            f if f == PixelFormat::RGBA8 => false,
            f if f == PixelFormat::RGBA16 => true,
            _ => return Err(ImagingError::invalid("canvases are 8-bit or 16-bit RGBA")),
        };
        let bpp = if wide { 8 } else { 4 };
        let n = self.width as usize * self.height as usize * bpp;
        let mut canvas = alloc_zeroed(n)?;
        let bg = match (opts.background, self.background) {
            (ComposeBackground::FileColour, Some(c)) => pixel(c, wide),
            _ => [0; 8],
        };
        if bg != [0; 8] {
            for px in canvas.chunks_exact_mut(bpp) {
                px.copy_from_slice(&bg[..bpp]);
            }
        }
        Ok(Canvases {
            anim: self,
            opts: *opts,
            wide,
            bg,
            canvas,
            saved: Vec::new(),
            next: 0,
            pending: None,
            key: false,
        })
    }

    /// The composed canvas of frame `i` (composing frames 0 to `i`).
    pub fn compose_frame(&self, i: usize, opts: &ComposeOptions) -> Result<Raster, ImagingError> {
        if i >= self.frames.len() {
            return Err(ImagingError::invalid(format!("frame {i} asked for, but there are {}", self.frames.len())));
        }
        let mut c = self.canvases(opts)?;
        for _ in 0..i {
            c.advance()?;
        }
        c.next().unwrap_or_else(|| Err(ImagingError::invalid("no frame")))
    }

    /// An animation from full pictures, each shown for its delay. The canvas is the first picture's size, and
    /// every picture must be that size and in one format (with one palette, for indexed pictures). With `crop`,
    /// each frame after the first holds only the rectangle that changed since the picture before it (frames are
    /// drawn with [`Blend::Source`] and left in place, so the composed canvases are the pictures again); a picture
    /// that did not change at all keeps a 1 x 1 frame. Without `crop`, every frame is a whole picture.
    ///
    /// ```
    /// use brightkiln::imaging::{AnimatedRaster, ComposeOptions, Delay, PixelFormat, Raster};
    /// let a = Raster::new(8, 8, PixelFormat::RGB8).unwrap();
    /// let mut b = a.clone();
    /// b.set_pixel(5, 2, [1.0, 1.0, 1.0, 1.0]);
    /// b.set_pixel(6, 3, [1.0, 1.0, 1.0, 1.0]);
    /// let pics = vec![(a, Delay::from_ms(40)), (b.clone(), Delay::from_ms(40))];
    /// let anim = AnimatedRaster::from_canvases(pics, true).unwrap();
    /// let f = &anim.frames[1];
    /// assert_eq!((f.x, f.y, f.raster.width(), f.raster.height()), (5, 2, 2, 2));
    /// let last = anim.compose_frame(1, &ComposeOptions::default()).unwrap();
    /// assert_eq!(last.get_pixel(6, 3), b.get_pixel(6, 3));
    /// ```
    pub fn from_canvases(
        pictures: impl IntoIterator<Item = (Raster, Delay)>,
        crop: bool,
    ) -> Result<AnimatedRaster, ImagingError> {
        let mut it = pictures.into_iter();
        let Some((first, d0)) = it.next() else {
            return Err(ImagingError::invalid("no pictures"));
        };
        let mut anim = AnimatedRaster::new(first.width(), first.height());
        let mut prev = first.clone();
        anim.frames.push(AnimFrame::new(first, d0));
        for (i, (pic, delay)) in it.enumerate() {
            if pic.width() != anim.width || pic.height() != anim.height {
                return Err(ImagingError::invalid(format!("picture {} is not the size of the first", i + 1)));
            }
            if pic.format() != prev.format() || pic.palette() != prev.palette() {
                return Err(ImagingError::invalid(format!("picture {} is not in the first one's format", i + 1)));
            }
            let raster = if crop { changed(&prev, &pic)? } else { (pic.clone(), 0, 0) };
            let (r, x, y) = raster;
            anim.frames.push(AnimFrame { x, y, ..AnimFrame::new(r, delay) });
            prev = pic;
        }
        Ok(anim)
    }
}

/// The part of `b` that differs from `a` (same size and format), with its place; 1 x 1 at (0, 0) when nothing
/// differs.
pub(crate) fn changed(a: &Raster, b: &Raster) -> Result<(Raster, u32, u32), ImagingError> {
    let bpp = a.format().bytes_per_pixel();
    let w = a.width() as usize;
    let (mut ra, mut rb) = (vec![0u8; w * bpp], vec![0u8; w * bpp]);
    let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0usize, usize::MAX, 0usize);
    for y in 0..a.height() {
        a.raw_row(0, y, &mut ra);
        b.raw_row(0, y, &mut rb);
        if ra == rb {
            continue;
        }
        let first = ra.iter().zip(&rb).position(|(p, q)| p != q).unwrap_or(0) / bpp;
        let last = (ra.len() - 1 - ra.iter().rev().zip(rb.iter().rev()).position(|(p, q)| p != q).unwrap_or(0)) / bpp;
        x0 = x0.min(first);
        x1 = x1.max(last);
        y0 = y0.min(y as usize);
        y1 = y as usize;
    }
    if y0 == usize::MAX {
        (x0, x1, y0, y1) = (0, 0, 0, 0);
    }
    let rect = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0 + 1) as i32, h: (y1 - y0 + 1) as i32 };
    let mut out = Raster::new(rect.w as u32, rect.h as u32, b.format())?;
    if b.format().mode == Mode::Indexed {
        out.set_palette(b.palette().to_vec())?;
    }
    let mut row = vec![0u8; rect.w as usize * bpp];
    for j in 0..rect.h as u32 {
        b.raw_row(x0 as u32, y0 as u32 + j, &mut row);
        out.put_row(0, j, &row);
    }
    Ok((out, x0 as u32, y0 as u32))
}

/// An 8-bit RGBA colour as canvas bytes (16-bit: native-order samples).
fn pixel(c: [u8; 4], wide: bool) -> [u8; 8] {
    let mut p = [0u8; 8];
    if wide {
        for (d, v) in p.as_chunks_mut::<2>().0.iter_mut().zip(c) {
            *d = (v as u16 * 257).to_ne_bytes();
        }
    } else {
        p[..4].copy_from_slice(&c);
    }
    p
}

/// The composed canvases of an [`AnimatedRaster`], from [`AnimatedRaster::canvases`].
pub struct Canvases<'a> {
    anim: &'a AnimatedRaster,
    opts: ComposeOptions,
    wide: bool,
    bg: [u8; 8],
    canvas: Vec<u8>,
    /// The rectangle a [`Dispose::Previous`] frame drew over, as it was before.
    saved: Vec<u8>,
    next: usize,
    /// The disposal still to apply to the canvas, of the frame given last.
    pending: Option<usize>,
    /// With [`OverMath::Libwebp`]: whether the frame given last was a key frame to libwebp.
    key: bool,
}

impl Canvases<'_> {
    fn bpp(&self) -> usize {
        if self.wide {
            8
        } else {
            4
        }
    }

    /// The rows of frame `i`'s rectangle in the canvas: (byte offset, byte length) per row.
    fn rows(&self, i: usize) -> impl Iterator<Item = (usize, usize)> {
        let f = &self.anim.frames[i];
        let bpp = self.bpp();
        let stride = self.anim.width as usize * bpp;
        let (x, w) = (f.x as usize * bpp, f.raster.width() as usize * bpp);
        (f.y as usize..f.y as usize + f.raster.height() as usize).map(move |y| (y * stride + x, w))
    }

    /// Applies the disposal of the frame given last.
    fn dispose(&mut self) {
        let Some(i) = self.pending.take() else { return };
        match self.anim.frames[i].dispose {
            Dispose::None => {}
            Dispose::Background => {
                let (bg, bpp) = (self.bg, self.bpp());
                let rows: Vec<(usize, usize)> = self.rows(i).collect();
                for (o, n) in rows {
                    for px in self.canvas[o..o + n].chunks_exact_mut(bpp) {
                        px.copy_from_slice(&bg[..bpp]);
                    }
                }
            }
            Dispose::Previous => {
                let rows: Vec<(usize, usize)> = self.rows(i).collect();
                let mut at = 0;
                for (o, n) in rows {
                    self.canvas[o..o + n].copy_from_slice(&self.saved[at..at + n]);
                    at += n;
                }
            }
        }
    }

    /// Draws the next frame onto the canvas (after the previous frame's disposal).
    fn draw(&mut self) -> Result<(), ImagingError> {
        self.dispose();
        let i = self.next;
        let anim = self.anim;
        let f = &anim.frames[i];
        let rows: Vec<(usize, usize)> = self.rows(i).collect();
        if f.dispose == Dispose::Previous {
            self.saved.clear();
            for &(o, n) in &rows {
                self.saved.extend_from_slice(&self.canvas[o..o + n]);
            }
        }
        let fmt = if self.wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
        let px = frame_pixels(&f.raster, fmt)?;
        let libwebp = self.opts.over == OverMath::Libwebp;
        // libwebp's animation decoder does not blend a key frame (drawn on a cleared canvas), nor the pixels of a
        // frame inside the rectangle of a frame before it that was cleared: those pixels replace the canvas
        let emulate = libwebp && !self.wide && self.bg == [0; 8];
        let (cw, ch) = (anim.width, anim.height);
        let full = |g: &AnimFrame| (g.x, g.y, g.raster.width(), g.raster.height()) == (0, 0, cw, ch);
        let prev = i.checked_sub(1).map(|j| &anim.frames[j]);
        let cleared = prev.filter(|p| p.dispose == Dispose::Background);
        let key = emulate
            && match prev {
                None => true,
                Some(p) => {
                    ((!has_alpha(&f.raster) || f.blend == Blend::Source) && full(f))
                        || (p.dispose == Dispose::Background && (full(p) || self.key))
                }
            };
        self.key = key;
        let over = f.blend == Blend::Over && !key;
        let raw_in = cleared.filter(|_| emulate).map(|p| {
            let (x0, x1) = (p.x as usize, p.x as usize + p.raster.width() as usize);
            let (y0, y1) = (p.y as usize, p.y as usize + p.raster.height() as usize);
            (x0, x1, y0, y1)
        });
        let mut at = 0;
        for (j, (o, n)) in rows.into_iter().enumerate() {
            let src = &px[at..at + n];
            let dst = &mut self.canvas[o..o + n];
            let y = f.y as usize + j;
            if !over {
                dst.copy_from_slice(src);
            } else if let Some((x0, x1, _, _)) = raw_in.filter(|r| (r.2..r.3).contains(&y)) {
                for (k, (d, s)) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0).enumerate() {
                    let x = f.x as usize + k;
                    *d = if (x0..x1).contains(&x) { *s } else { over8_libwebp(*s, *d) };
                }
            } else if self.wide {
                for (d, s) in dst.as_chunks_mut::<8>().0.iter_mut().zip(src.as_chunks::<8>().0) {
                    *d = over16(s, d);
                }
            } else {
                for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                    *d = if libwebp { over8_libwebp(*s, *d) } else { over8(*s, *d) };
                }
            }
            at += n;
        }
        self.pending = Some(i);
        self.next += 1;
        Ok(())
    }

    /// Composes the next frame and lends its canvas (8- or 16-bit RGBA, row after row), without making a raster
    /// of it; `None` after the last frame.
    pub(crate) fn step(&mut self) -> Option<Result<&[u8], ImagingError>> {
        if self.next >= self.anim.frames.len() {
            return None;
        }
        if let Err(e) = self.draw() {
            self.next = self.anim.frames.len();
            return Some(Err(e));
        }
        Some(Ok(&self.canvas))
    }

    /// Composes the next frame without making a raster of it.
    pub(crate) fn advance(&mut self) -> Result<(), ImagingError> {
        if self.next < self.anim.frames.len() {
            self.draw()?;
        }
        Ok(())
    }
}

impl Iterator for Canvases<'_> {
    type Item = Result<Raster, ImagingError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.anim.frames.len() {
            return None;
        }
        if let Err(e) = self.draw() {
            self.next = self.anim.frames.len();
            return Some(Err(e));
        }
        let fmt = if self.wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
        Some(Raster::from_bytes(self.anim.width, self.anim.height, fmt, &self.canvas))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.anim.frames.len() - self.next;
        (n, Some(n))
    }
}

/// A raster's pixels as 8-bit RGBA bytes, row after row (indices past the palette are clear).
pub(crate) fn frame_rgba8(r: &Raster) -> Result<Vec<u8>, ImagingError> {
    frame_pixels(r, PixelFormat::RGBA8)
}

#[cfg(test)]
thread_local! {
    /// How many times [`frame_pixels`] took the indexed fast path.
    static INDEXED_FAST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A frame's pixels as 8-bit or 16-bit RGBA bytes, row after row.
pub(crate) fn frame_pixels(r: &Raster, fmt: PixelFormat) -> Result<Vec<u8>, ImagingError> {
    let (w, h) = (r.width() as usize, r.height() as usize);
    let bpp = fmt.bytes_per_pixel();
    let mut out = alloc_zeroed(w * h * bpp)?;
    if r.format().mode == Mode::Indexed && fmt.depth == Depth::U8 {
        #[cfg(test)]
        INDEXED_FAST.with(|c| c.set(c.get() + 1));
        // palette lookup by hand (the general converter is slow per pixel); indices past the palette are clear
        let mut lut = [[0u8; 4]; 256];
        for (d, s) in lut.iter_mut().zip(r.palette()) {
            *d = *s;
        }
        let mut row = vec![0u8; w];
        for (y, o) in out.chunks_exact_mut(w * 4).enumerate() {
            r.raw_row(0, y as u32, &mut row);
            for (d, &i) in o.as_chunks_mut::<4>().0.iter_mut().zip(&row) {
                *d = lut[i as usize];
            }
        }
        return Ok(out);
    }
    if r.format() == fmt {
        for (y, o) in out.chunks_exact_mut(w * bpp).enumerate() {
            r.raw_row(0, y as u32, o);
        }
        return Ok(out);
    }
    let co = ConvertOptions::default();
    r.read_rect_with(r.bounds(), fmt, &mut out, w * bpp, &co)?;
    Ok(out)
}

/// Straight-alpha "over" of 8-bit RGBA, rounded to nearest.
#[inline]
pub(crate) fn over8(s: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    let sa = s[3] as u32;
    if sa == 255 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    // alpha and colours scaled by 255 * 255: a = sa * 255 + da * (255 - sa)
    let dw = d[3] as u32 * (255 - sa);
    let a = sa * 255 + dw;
    let mut out = [0u8; 4];
    for ((o, &sc), &dc) in out.iter_mut().zip(&s).zip(&d).take(3) {
        *o = ((sc as u32 * sa * 255 + dc as u32 * dw + a / 2) / a) as u8;
    }
    out[3] = ((a + 127) / 255) as u8;
    out
}

/// Whether a frame's format can hold pixels that are not opaque (libwebp's "has alpha" of a frame).
pub(crate) fn has_alpha(r: &Raster) -> bool {
    match r.format().mode {
        Mode::Indexed => r.palette().iter().any(|p| p[3] != 255),
        m => m.has_alpha(),
    }
}

/// libwebp's "over" of non-premultiplied 8-bit RGBA (`BlendPixelRowNonPremult` in its animation decoder, which
/// keeps opaque pixels as they are).
#[inline]
pub(crate) fn over8_libwebp(s: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    let sa = s[3] as u32;
    if sa == 255 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    let dfa = (d[3] as u32 * (256 - sa)) >> 8;
    let ba = sa + dfa;
    let scale = (1u32 << 24) / ba;
    let mut out = [0u8; 4];
    for ((o, &sc), &dc) in out.iter_mut().zip(&s).zip(&d).take(3) {
        let v = sc as u32 * sa + dc as u32 * dfa;
        *o = ((v as u64 * scale as u64) >> 24) as u8;
    }
    out[3] = ba as u8;
    out
}

/// Straight-alpha "over" of native-order 16-bit RGBA, rounded to nearest.
#[inline]
pub(crate) fn over16(s: &[u8; 8], d: &[u8; 8]) -> [u8; 8] {
    let g = |p: &[u8; 8], k: usize| u16::from_ne_bytes([p[2 * k], p[2 * k + 1]]) as u64;
    let sa = g(s, 3);
    if sa == 65535 {
        return *s;
    }
    if sa == 0 {
        return *d;
    }
    const M: u64 = 65535;
    let dw = g(d, 3) * (M - sa);
    let a = sa * M + dw;
    let mut out = [0u8; 8];
    for k in 0..3 {
        let v = ((g(s, k) * sa * M + g(d, k) * dw + a / 2) / a) as u16;
        out[2 * k..2 * k + 2].copy_from_slice(&v.to_ne_bytes());
    }
    out[6..8].copy_from_slice(&(((a + M / 2) / M) as u16).to_ne_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "over" in floats, the reference for [`over8`].
    fn over_f(s: [u8; 4], d: [u8; 4]) -> [f64; 4] {
        let (sa, da) = (s[3] as f64 / 255.0, d[3] as f64 / 255.0);
        let a = sa + da * (1.0 - sa);
        let mut o = [0.0; 4];
        for ((o, &sc), &dc) in o.iter_mut().zip(&s).zip(&d).take(3) {
            *o = if a > 0.0 { (sc as f64 * sa + dc as f64 * da * (1.0 - sa)) / a } else { 0.0 };
        }
        o[3] = a * 255.0;
        o
    }

    #[test]
    fn over8_rounds_the_exact_result() {
        let vals = [0u8, 1, 2, 77, 128, 200, 254, 255];
        for &sa in &vals {
            for &da in &vals {
                for &sc in &[0u8, 3, 128, 255] {
                    for &dc in &[0u8, 90, 255] {
                        let (s, d) = ([sc, 255 - sc, sc / 2, sa], [dc, dc / 3, 255 - dc, da]);
                        let got = over8(s, d);
                        let want = over_f(s, d);
                        if sa == 0 {
                            assert_eq!(got, d);
                            continue;
                        }
                        for (g, w) in got.iter().zip(want) {
                            assert!((*g as f64 - w).abs() <= 0.5 + 1e-9, "{s:?} over {d:?}: {got:?} {want:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn indexed_fast_path_matches_the_converter() {
        let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
        let idx: Vec<u8> = (0..300u32 * 7).map(|i| (i * 37 % 11) as u8).collect();
        let mut r = Raster::from_bytes(300, 7, fmt, &idx).unwrap();
        r.set_palette((0..11u8).map(|k| [k * 20, 255 - k * 9, k, if k == 3 { 0 } else { 255 - k }]).collect()).unwrap();
        let before = INDEXED_FAST.with(|c| c.get());
        let fast = frame_pixels(&r, PixelFormat::RGBA8).unwrap();
        assert_eq!(INDEXED_FAST.with(|c| c.get()), before + 1);
        let slow = r.convert(PixelFormat::RGBA8, &ConvertOptions::default()).unwrap().to_bytes();
        assert_eq!(fast, slow);
        // indices past the palette are clear
        r.set_palette(vec![[1, 2, 3, 255]; 5]).unwrap();
        let px = frame_pixels(&r, PixelFormat::RGBA8).unwrap();
        for (p, &i) in px.as_chunks::<4>().0.iter().zip(&idx) {
            assert_eq!(*p, if i < 5 { [1, 2, 3, 255] } else { [0; 4] });
        }
    }

    #[test]
    fn libwebp_over_matches_its_formula() {
        // values worked out from libwebp's BlendPixelRowNonPremult
        assert_eq!(over8_libwebp([255, 0, 0, 128], [0, 0, 255, 255]), [127, 0, 126, 255]);
        assert_eq!(over8_libwebp([10, 200, 30, 1], [90, 90, 90, 90]), [89, 91, 89, 90]);
        assert_eq!(over8_libwebp([255, 255, 255, 255], [1, 2, 3, 4]), [255, 255, 255, 255]);
        assert_eq!(over8_libwebp([0, 128, 255, 77], [255, 0, 0, 0]), [0, 127, 254, 77]);
        assert_eq!(over8_libwebp([9, 9, 9, 0], [1, 2, 3, 4]), [1, 2, 3, 4]);
    }

    #[test]
    fn over16_matches_over8_on_widened_values() {
        let w = |p: [u8; 4]| pixel(p, true);
        for (s, d) in [([10, 20, 30, 128], [200, 100, 0, 255]), ([255, 0, 0, 1], [0, 0, 255, 77])] {
            let o = over16(&w(s), &w(d));
            let back: Vec<u8> =
                (0..4).map(|k| ((u16::from_ne_bytes([o[2 * k], o[2 * k + 1]]) as u32 + 128) / 257) as u8).collect();
            let o8 = over8(s, d);
            for (b, o) in back.iter().zip(o8) {
                assert!((*b as i32 - o as i32).abs() <= 1);
            }
        }
    }
}
