//! Drawing particles (see [`crate::particles`]): the shared geometry behind [`Surface::draw_particles`] and the GPU
//! `Canvas::draw_particles`, so both renderers cover the same pixels.
//!
//! The rule, for a particle at `pos` with size `size` (both mapped through the camera, if any: the position by
//! [`Camera2D::world_to_screen`], the size times the zoom):
//!
//! - [`ParticleShape::Square`]: a square of side `s = round(size)` pixels whose top-left pixel is
//!   `(round(x - s / 2), round(y - s / 2))` (halves round up); nothing when `s` is 0.
//! - [`ParticleShape::Disc`]: the filled circle (as [`Surface::circle`]) centred on pixel `(floor(x), floor(y))`
//!   with radius `round((size - 1) / 2)`, so size 1 is one pixel and size 3 a plus-shaped 3x3 disc; nothing when
//!   the size is under 0.5.
//! - Sprites: the image (or the sheet frame) is scaled uniformly so its width is `size`, turned by the particle's
//!   angle about its centre, which lands on the position, and tinted by the particle's colour, all through
//!   [`Surface::blit_ex`] (or [`Camera2D::place`] with a camera). With several frames, frame
//!   `first + floor(progress * frames)` is shown, so the animation runs once over the particle's life.
//!
//! Solid particles take the particle's colour (alpha included). With a camera, drawing is limited to the
//! camera's viewport (and the clip rectangle), and particles outside it are skipped cheaply.

use crate::anim::SpriteSheet;
use crate::camera::Camera2D;
use crate::particles::Particle;
use crate::sprite::{BlendMode, BlitOptions, BK_MAX_COORD};
use crate::surface::{Color, Rect, Surface};

/// The shape of a solid particle.
///
/// ```
/// # use brightkiln::collide::Vec2;
/// # use brightkiln::particles::*;
/// # use brightkiln::{Color, Surface};
/// let mut cfg = EmitterConfig::default();
/// cfg.size_start = (5.0, 5.0);
/// cfg.size_end = (5.0, 5.0);
/// let mut e = Emitter::new(cfg, 0).unwrap();
/// e.set_position(Vec2::new(8.0, 8.0)).unwrap();
/// e.burst(1);
/// let mut screen = Surface::new(16, 16);
/// screen.draw_particles(e.particles(), &ParticleStyle::solid(ParticleShape::Disc), None);
/// assert_eq!(screen.get(8, 8), Some(Color::new(255, 255, 255, 255))); // the centre
/// assert_eq!(screen.get(6, 6).unwrap().a, 0); // a disc leaves the corners out
/// screen.draw_particles(e.particles(), &ParticleStyle::solid(ParticleShape::Square), None);
/// assert_eq!(screen.get(6, 6), Some(Color::new(255, 255, 255, 255))); // a square fills them
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ParticleShape {
    /// A square `size` pixels across.
    #[default]
    Square,
    /// A disc `size` pixels across.
    Disc,
}

/// An image (or frames of a sprite sheet) to draw each particle with. `I` is the image type: [`Surface`] for the
/// software renderer, `GpuImage` for the GPU one.
///
/// ```
/// # use brightkiln::collide::Vec2;
/// # use brightkiln::particles::*;
/// # use brightkiln::{Color, Surface};
/// # use brightkiln::SpriteSheet;
/// // A sheet of two 4x4 frames: red, then green.
/// let mut sheet_image = Surface::new(8, 4);
/// for y in 0..4 {
///     for x in 0..8 {
///         let c = if x < 4 { Color::new(255, 0, 0, 255) } else { Color::new(0, 255, 0, 255) };
///         sheet_image.set(x, y, c);
///     }
/// }
/// let sheet = SpriteSheet::grid(8, 4, 4, 4).unwrap();
/// let mut cfg = EmitterConfig::default();
/// cfg.speed = (0.0, 0.0);
/// let mut e = Emitter::new(cfg, 0).unwrap(); // 4 across: frames are drawn at their own size
/// e.set_position(Vec2::new(8.0, 8.0)).unwrap();
/// e.burst(1);
/// let style = ParticleStyle::sprite(ParticleSprite::frames(&sheet_image, &sheet, 0, 2));
/// let mut screen = Surface::new(16, 16);
/// screen.draw_particles(e.particles(), &style, None);
/// assert_eq!(screen.get(8, 8), Some(Color::new(255, 0, 0, 255))); // first half of its life: frame 0
/// e.update(0.75);
/// screen.draw_particles(e.particles(), &style, None);
/// assert_eq!(screen.get(8, 8), Some(Color::new(0, 255, 0, 255))); // second half: frame 1
/// ```
pub struct ParticleSprite<'a, I> {
    /// The image.
    pub image: &'a I,
    /// Where the frames are in the image; `None` draws the whole image.
    pub sheet: Option<&'a SpriteSheet>,
    /// The first frame to show (ignored without a sheet).
    pub first: u32,
    /// How many frames, from `first`, play once over each particle's life (1 shows only `first`; 0 counts as 1).
    pub frames: u32,
}

impl<'a, I> ParticleSprite<'a, I> {
    /// The whole image, no animation.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::*;
    /// # use brightkiln::{Color, Surface};
    /// let mut cfg = EmitterConfig::default();
    /// cfg.size_start = (5.0, 5.0);
    /// cfg.size_end = (5.0, 5.0);
    /// let mut e = Emitter::new(cfg, 0).unwrap();
    /// e.set_position(Vec2::new(8.0, 8.0)).unwrap();
    /// e.burst(1);
    /// let mut dot = Surface::new(1, 1);
    /// dot.set(0, 0, Color::new(255, 255, 255, 255));
    /// let style = ParticleStyle::sprite(ParticleSprite::new(&dot)); // a 1x1 image scaled to 5 across
    /// let mut screen = Surface::new(16, 16);
    /// screen.draw_particles(e.particles(), &style, None);
    /// assert_eq!(screen.get(8, 8), Some(Color::new(255, 255, 255, 255)));
    /// ```
    pub fn new(image: &'a I) -> Self {
        Self { image, sheet: None, first: 0, frames: 1 }
    }

    /// Frames `first .. first + frames` of `sheet`, played once over each particle's life.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::*;
    /// # use brightkiln::{Color, Surface};
    /// # use brightkiln::SpriteSheet;
    /// // A sheet of two 4x4 frames: red, then green.
    /// let mut sheet_image = Surface::new(8, 4);
    /// for y in 0..4 {
    ///     for x in 0..8 {
    ///         let c = if x < 4 { Color::new(255, 0, 0, 255) } else { Color::new(0, 255, 0, 255) };
    ///         sheet_image.set(x, y, c);
    ///     }
    /// }
    /// let sheet = SpriteSheet::grid(8, 4, 4, 4).unwrap();
    /// let sprite = ParticleSprite::frames(&sheet_image, &sheet, 1, 1); // only the green frame
    /// assert_eq!((sprite.first, sprite.frames), (1, 1));
    /// assert!(sprite.sheet.is_some());
    /// ```
    pub fn frames(image: &'a I, sheet: &'a SpriteSheet, first: u32, frames: u32) -> Self {
        Self { image, sheet: Some(sheet), first, frames }
    }
}

impl<I> Clone for ParticleSprite<'_, I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I> Copy for ParticleSprite<'_, I> {}

impl<I> std::fmt::Debug for ParticleSprite<'_, I> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParticleSprite")
            .field("sheet", &self.sheet)
            .field("first", &self.first)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

/// How to draw particles: solid shapes or a sprite, mixed in by a blend mode.
///
/// ```
/// # use brightkiln::collide::Vec2;
/// # use brightkiln::particles::*;
/// # use brightkiln::{Color, Surface};
/// let mut cfg = EmitterConfig::default();
/// cfg.size_start = (5.0, 5.0);
/// cfg.size_end = (5.0, 5.0);
/// let mut e = Emitter::new(cfg, 0).unwrap();
/// e.set_position(Vec2::new(8.0, 8.0)).unwrap();
/// e.burst(1);
/// let mut screen = Surface::new(16, 16);
/// screen.fill(Color::new(0, 0, 100, 255));
/// let glow = ParticleStyle::<Surface>::solid(ParticleShape::Square).with_blend(BlendMode::Add);
/// screen.draw_particles(e.particles(), &glow, None);
/// assert_eq!(screen.get(8, 8), Some(Color::new(255, 255, 255, 255))); // added, saturating
/// ```
pub struct ParticleStyle<'a, I> {
    /// `None` draws solid shapes; `Some` draws the sprite.
    pub sprite: Option<ParticleSprite<'a, I>>,
    /// The shape of solid particles (ignored for sprites).
    pub shape: ParticleShape,
    /// [`BlendMode::Alpha`] (see-through) or [`BlendMode::Add`] (glowing).
    pub blend: BlendMode,
}

impl<'a, I> ParticleStyle<'a, I> {
    /// Solid particles of `shape`, alpha-blended.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::*;
    /// # use brightkiln::{Color, Surface};
    /// let style = ParticleStyle::<Surface>::solid(ParticleShape::Disc);
    /// assert!(style.sprite.is_none() && style.blend == BlendMode::Alpha);
    /// ```
    pub fn solid(shape: ParticleShape) -> Self {
        Self { sprite: None, shape, blend: BlendMode::Alpha }
    }

    /// Particles drawn with `sprite`, alpha-blended.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::*;
    /// # use brightkiln::{Color, Surface};
    /// let image = Surface::new(4, 4);
    /// let style = ParticleStyle::sprite(ParticleSprite::new(&image));
    /// assert!(style.sprite.is_some() && style.blend == BlendMode::Alpha);
    /// ```
    pub fn sprite(sprite: ParticleSprite<'a, I>) -> Self {
        Self { sprite: Some(sprite), shape: ParticleShape::Square, blend: BlendMode::Alpha }
    }

    /// The same style with blend mode `blend`.
    ///
    /// ```
    /// # use brightkiln::collide::Vec2;
    /// # use brightkiln::particles::*;
    /// # use brightkiln::{Color, Surface};
    /// let style = ParticleStyle::<Surface>::solid(ParticleShape::Square).with_blend(BlendMode::Add);
    /// assert_eq!(style.blend, BlendMode::Add);
    /// ```
    pub fn with_blend(self, blend: BlendMode) -> Self {
        Self { blend, ..self }
    }
}

impl<I> Clone for ParticleStyle<'_, I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<I> Copy for ParticleStyle<'_, I> {}

impl<I> std::fmt::Debug for ParticleStyle<'_, I> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParticleStyle")
            .field("sprite", &self.sprite)
            .field("shape", &self.shape)
            .field("blend", &self.blend)
            .finish()
    }
}

/// The pixels of one solid particle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dab {
    /// Top-left `(x, y)` and side.
    Square(i64, i64, i64),
    /// Centre pixel and radius.
    Disc(i32, i32, i32),
}

/// Where a particle lands on screen and how big it is there, or `None` if not finite or too far out.
fn on_screen(p: &Particle, camera: Option<&Camera2D>) -> Option<(f64, f64, f64)> {
    let (pos, size) = match camera {
        Some(c) => (c.world_to_screen(p.pos), p.size * c.zoom()),
        None => (p.pos, p.size),
    };
    let ok = |v: f32| v.is_finite() && v.abs() < BK_MAX_COORD;
    (ok(pos.x) && ok(pos.y) && ok(size)).then_some((pos.x as f64, pos.y as f64, size as f64))
}

/// The pixels of solid particle `p`, or `None` if they miss `clip` (`(x0, y0, x1, y1)`).
pub(crate) fn solid_dab(
    p: &Particle,
    shape: ParticleShape,
    camera: Option<&Camera2D>,
    clip: (i64, i64, i64, i64),
) -> Option<Dab> {
    let (x, y, size) = on_screen(p, camera)?;
    let (cx0, cy0, cx1, cy1) = clip;
    match shape {
        ParticleShape::Square => {
            let s = (size + 0.5).floor();
            if s < 1.0 {
                return None;
            }
            let (x0, y0, s) = ((x - s / 2.0 + 0.5).floor() as i64, (y - s / 2.0 + 0.5).floor() as i64, s as i64);
            (x0 < cx1 && y0 < cy1 && x0 + s > cx0 && y0 + s > cy0).then_some(Dab::Square(x0, y0, s))
        }
        ParticleShape::Disc => {
            if size < 0.5 {
                return None;
            }
            let r = ((size - 1.0) / 2.0 + 0.5).floor().max(0.0) as i64;
            let (cx, cy) = (x.floor() as i64, y.floor() as i64);
            let hit = cx - r < cx1 && cy - r < cy1 && cx + r >= cx0 && cy + r >= cy0;
            (hit && r <= i32::MAX as i64).then_some(Dab::Disc(cx as i32, cy as i32, r as i32))
        }
    }
}

/// Where and how to blit sprite particle `p` from an image of `image` size: `(x, y, options)`, or `None` when
/// nothing would show.
pub(crate) fn sprite_blit<I>(
    p: &Particle,
    sprite: &ParticleSprite<'_, I>,
    image: (u32, u32),
    blend: BlendMode,
    camera: Option<&Camera2D>,
) -> Option<(f32, f32, BlitOptions)> {
    let area = match sprite.sheet {
        None => Rect { x: 0, y: 0, w: image.0 as i32, h: image.1 as i32 },
        Some(sheet) => {
            let n = sprite.frames.max(1);
            let k = ((p.progress().clamp(0.0, 1.0) * n as f32).floor() as u32).min(n - 1);
            sheet.frame(sprite.first.checked_add(k)?)?
        }
    };
    if area.w <= 0 || area.h <= 0 || !p.size.is_finite() || p.size <= 0.0 {
        return None;
    }
    let k = p.size / area.w as f32;
    let opts = BlitOptions {
        area: sprite.sheet.map(|_| area),
        pivot: (area.w as f32 / 2.0, area.h as f32 / 2.0),
        scale: (k, k),
        angle: p.angle,
        tint: p.color,
        blend,
        ..BlitOptions::default()
    };
    match camera {
        Some(c) => c.place(image, p.pos, &opts),
        None => Some((p.pos.x, p.pos.y, opts)),
    }
}

/// `clip` narrowed to the camera's viewport, if there is a camera.
pub(crate) fn clip_for(clip: Rect, camera: Option<&Camera2D>) -> Rect {
    let Some(c) = camera else { return clip };
    let v = c.viewport();
    let (x0, y0) = (clip.x.max(v.x) as i64, clip.y.max(v.y) as i64);
    let x1 = (clip.x as i64 + clip.w as i64).min(v.x as i64 + v.w as i64);
    let y1 = (clip.y as i64 + clip.h as i64).min(v.y as i64 + v.h as i64);
    Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0).max(0) as i32, h: (y1 - y0).max(0) as i32 }
}

/// A clip [`Rect`] as `(x0, y0, x1, y1)`.
pub(crate) fn clip_box(r: Rect) -> (i64, i64, i64, i64) {
    (r.x as i64, r.y as i64, r.x as i64 + r.w as i64, r.y as i64 + r.h as i64)
}

impl Surface {
    /// Draw `particles` in order (pass [`Emitter::particles`](crate::Emitter::particles) or
    /// [`ParticleSet::particles`](crate::ParticleSet::particles), which give the oldest first) in `style`, seen
    /// through `camera` if there is one (world coordinates; drawing stays inside its viewport), else at their
    /// positions as screen pixels. See [`crate::particles`] for which pixels each particle covers.
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::particles::{BlendMode, Emitter, EmitterConfig, ParticleShape, ParticleStyle};
    /// use brightkiln::{Color, Surface};
    ///
    /// let mut cfg = EmitterConfig::default();
    /// cfg.burst = 1;
    /// cfg.speed = (0.0, 0.0);
    /// cfg.size_start = (4.0, 4.0);
    /// cfg.size_end = (4.0, 4.0);
    /// cfg.colors[0] = Color::new(200, 40, 0, 255);
    /// cfg.color_count = 1;
    /// let mut sparks = Emitter::new(cfg, 7).unwrap();
    /// sparks.set_position(Vec2::new(8.0, 8.0)).unwrap();
    /// sparks.start();
    ///
    /// let mut screen = Surface::new(16, 16);
    /// screen.fill(Color::new(0, 0, 50, 255));
    /// let style = ParticleStyle::<Surface>::solid(ParticleShape::Square).with_blend(BlendMode::Add);
    /// screen.draw_particles(sparks.particles(), &style, None);
    /// assert_eq!(screen.get(6, 6), Some(Color::new(200, 40, 50, 255))); // added to the blue
    /// assert_eq!(screen.get(5, 5), Some(Color::new(0, 0, 50, 255))); // outside the 4x4 square at (6, 6)
    /// ```
    pub fn draw_particles<'p>(
        &mut self,
        particles: impl IntoIterator<Item = &'p Particle>,
        style: &ParticleStyle<'_, Surface>,
        camera: Option<&Camera2D>,
    ) {
        let saved = self.clip();
        let clip = clip_for(saved, camera);
        self.set_clip(Some(clip));
        let cb = clip_box(clip);
        if cb.0 < cb.2 && cb.1 < cb.3 {
            match &style.sprite {
                None => {
                    for p in particles {
                        let c: Color = p.color;
                        match solid_dab(p, style.shape, camera, cb) {
                            Some(Dab::Square(x, y, s)) => self.rect_mode(x, y, s, s, c, style.blend),
                            Some(Dab::Disc(x, y, r)) => self.circle_mode(x, y, r, c, style.blend),
                            None => {}
                        }
                    }
                }
                Some(sprite) => {
                    let size = (sprite.image.width(), sprite.image.height());
                    for p in particles {
                        if let Some((x, y, o)) = sprite_blit(p, sprite, size, style.blend, camera) {
                            self.blit_ex(sprite.image, x, y, &o);
                        }
                    }
                }
            }
        }
        self.set_clip(Some(saved));
    }
}
