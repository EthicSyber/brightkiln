//! A 2D camera: which part of the world shows in which part of the screen, with scrolling, zoom, following a
//! target and screen shake.
//!
//! The camera shows the world point [`Camera2D::center`] at the middle of its [`Camera2D::viewport`] (a rectangle of
//! the screen, which is also the clip to draw with), magnified by [`Camera2D::zoom`]. World and screen coordinates
//! both have y pointing down. There is no rotation.
//!
//! Everything is `f32` math with only `+ - * /`, `floor` and `sqrt`, so the same inputs give bit-identical results
//! on the same machine; shake comes from seeded noise, not the clock.
//!
//! ```
//! use brightkiln::camera::Camera2D;
//! use brightkiln::collide::{Aabb, Vec2};
//! use brightkiln::Rect;
//!
//! // A 320 x 180 view of a 1000 x 400 world, zoomed in 2 times.
//! let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 }).unwrap();
//! cam.set_bounds(Some(Aabb::new(0.0, 0.0, 1000.0, 400.0))).unwrap();
//! cam.set_zoom(2.0).unwrap();
//! cam.set_center(Vec2::new(500.0, 200.0)).unwrap();
//! assert_eq!(cam.world_to_screen(Vec2::new(500.0, 200.0)), Vec2::new(160.0, 90.0));
//! assert_eq!(cam.screen_to_world(Vec2::new(0.0, 0.0)), Vec2::new(420.0, 155.0));
//!
//! // The bounds keep the view inside the world.
//! cam.set_center(Vec2::new(0.0, 0.0)).unwrap();
//! assert_eq!(cam.center(), Vec2::new(80.0, 45.0));
//! ```

use crate::collide::{Aabb, Vec2};
use crate::sprite::{BlitOptions, BK_MAX_COORD, BK_MAX_SCALE, BK_MIN_SCALE};
use crate::Rect;
use std::fmt;

/// Why a camera setting was refused. The camera is left unchanged.
///
/// ```
/// use brightkiln::{camera::Camera2D, collide::Vec2, CameraError, Rect};
/// assert_eq!(Camera2D::new(Rect { x: 0, y: 0, w: 0, h: 10 }), Err(CameraError::BadViewport));
/// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 10, h: 10 }).unwrap();
/// assert_eq!(cam.set_center(Vec2::new(f32::INFINITY, 0.0)), Err(CameraError::BadValue));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraError {
    /// A viewport with a width or height of 0 or less, or one that reaches past the `i32` range.
    BadViewport,
    /// A value that is not finite, is negative where it may not be, lies beyond ±[`BK_MAX_COORD`], or bounds
    /// whose `min` is past their `max`.
    BadValue,
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CameraError::BadViewport => f.write_str("a camera viewport needs a width and height above 0"),
            CameraError::BadValue => f.write_str("a camera value is negative, not finite or out of range"),
        }
    }
}

impl std::error::Error for CameraError {}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shake {
    amplitude: f32,
    duration: f32,
    left: f32,
    frequency: f32,
}

impl Shake {
    /// The amplitude now: it falls with the square of the time left.
    fn strength(&self) -> f32 {
        if self.left > 0.0 {
            let k = self.left / self.duration;
            self.amplitude * k * k
        } else {
            0.0
        }
    }
}

/// A 2D camera. See the [module documentation](self).
#[derive(Clone, Debug, PartialEq)]
pub struct Camera2D {
    viewport: Rect,
    center: Vec2,
    zoom: f32,
    bounds: Option<Aabb>,
    pixel_snap: bool,
    target: Option<Vec2>,
    dead_zone: Vec2,
    follow_speed: f32,
    shake: Shake,
    seed: u32,
    /// Noise time, in noise steps (seconds times frequency).
    shake_time: f64,
}

fn coord_ok(v: f32) -> bool {
    v.is_finite() && v.abs() <= BK_MAX_COORD
}

fn vec_ok(v: Vec2) -> bool {
    coord_ok(v.x) && coord_ok(v.y)
}

/// `v` rounded to the nearest whole number, halves up.
fn round(v: f32) -> f32 {
    (v + 0.5).floor()
}

/// `v` rounded to the nearest `i32` (halves up; saturating, NaN to 0).
fn round_i32(v: f32) -> i32 {
    round(v) as i32
}

/// A 32-bit integer mix: every input bit changes about half the output bits.
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

/// The noise value at whole step `i` for one axis, from -1 up to (not including) 1.
fn lattice(seed: u32, axis: u32, i: u32) -> f32 {
    let h = mix(seed ^ mix(i.wrapping_mul(2).wrapping_add(axis)));
    (h >> 8) as f32 / 8_388_608.0 - 1.0
}

/// Smooth value noise at time `t` (in steps): straight from one lattice value to the next, eased at both ends.
fn noise(seed: u32, axis: u32, t: f64) -> f32 {
    let i = t.floor();
    let f = (t - i) as f32;
    let i = i as i64 as u32;
    let a = lattice(seed, axis, i);
    let b = lattice(seed, axis, i.wrapping_add(1));
    let s = f * f * (3.0 - 2.0 * f);
    a + (b - a) * s
}

impl Camera2D {
    /// A camera drawing into `viewport`, at zoom 1, centred so world `(0, 0)` shows at the viewport's top-left
    /// corner: world and screen differ only by the viewport's position. Pixel snapping is on, there are no bounds,
    /// no target, a dead zone of size 0, a follow speed of 0 (follow at once) and shake seed 0.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, Rect};
    /// let cam = Camera2D::new(Rect { x: 10, y: 20, w: 200, h: 100 }).unwrap();
    /// assert_eq!(cam.center(), Vec2::new(100.0, 50.0));
    /// assert_eq!(cam.world_to_screen(Vec2::ZERO), Vec2::new(10.0, 20.0));
    /// assert!(Camera2D::new(Rect { x: 0, y: 0, w: 0, h: 100 }).is_err());
    /// ```
    pub fn new(viewport: Rect) -> Result<Camera2D, CameraError> {
        Self::check_viewport(viewport)?;
        Ok(Camera2D {
            viewport,
            center: Vec2::new(viewport.w as f32 * 0.5, viewport.h as f32 * 0.5),
            zoom: 1.0,
            bounds: None,
            pixel_snap: true,
            target: None,
            dead_zone: Vec2::ZERO,
            follow_speed: 0.0,
            shake: Shake::default(),
            seed: 0,
            shake_time: 0.0,
        })
    }

    fn check_viewport(r: Rect) -> Result<(), CameraError> {
        let ok = r.w > 0 && r.h > 0 && r.x.checked_add(r.w).is_some() && r.y.checked_add(r.h).is_some();
        if ok {
            Ok(())
        } else {
            Err(CameraError::BadViewport)
        }
    }

    /// The part of the screen the camera draws into. Pass it to `set_clip` before drawing through the camera.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// # use brightkiln::Surface;
    /// let cam = Camera2D::new(Rect { x: 8, y: 8, w: 100, h: 60 }).unwrap();
    /// let mut screen = Surface::new(116, 76);
    /// screen.set_clip(Some(cam.viewport())); // nothing drawn through the camera lands outside it
    /// assert_eq!(screen.clip(), Rect { x: 8, y: 8, w: 100, h: 60 });
    /// ```
    pub fn viewport(&self) -> Rect {
        self.viewport
    }

    /// Move or resize the viewport, keeping the centre and zoom (the bounds are applied again).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_viewport(Rect { x: 100, y: 50, w: 400, h: 200 }).unwrap();
    /// assert_eq!(cam.center(), Vec2::new(100.0, 50.0)); // the same world point...
    /// assert_eq!(cam.world_to_screen(cam.center()), Vec2::new(300.0, 150.0)); // ...at the new viewport's middle
    /// assert!(cam.set_viewport(Rect { x: 0, y: 0, w: 0, h: 10 }).is_err());
    /// ```
    pub fn set_viewport(&mut self, viewport: Rect) -> Result<(), CameraError> {
        Self::check_viewport(viewport)?;
        self.viewport = viewport;
        self.clamp_center();
        Ok(())
    }

    /// The world point shown at the middle of the viewport (before shake).
    pub fn center(&self) -> Vec2 {
        self.center
    }

    /// Look at `center` (kept inside the bounds, if there are any).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_center(Vec2::new(500.0, 300.0)).unwrap();
    /// assert_eq!(cam.world_to_screen(Vec2::new(500.0, 300.0)), Vec2::new(100.0, 50.0));
    /// assert!(cam.set_center(Vec2::new(f32::NAN, 0.0)).is_err());
    /// assert_eq!(cam.center(), Vec2::new(500.0, 300.0)); // a refused value changes nothing
    /// ```
    pub fn set_center(&mut self, center: Vec2) -> Result<(), CameraError> {
        if !vec_ok(center) {
            return Err(CameraError::BadValue);
        }
        self.center = center;
        self.clamp_center();
        Ok(())
    }

    /// Move the centre by `delta` world units.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.scroll(Vec2::new(-20.0, 10.0)).unwrap();
    /// assert_eq!(cam.center(), Vec2::new(80.0, 60.0));
    /// ```
    pub fn scroll(&mut self, delta: Vec2) -> Result<(), CameraError> {
        self.set_center(self.center + delta)
    }

    /// Screen pixels per world unit.
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Set the zoom, keeping the centre. It must be finite and above 0, and is held between
    /// [`BK_MIN_SCALE`] and [`BK_MAX_SCALE`].
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_zoom(4.0).unwrap(); // the 200 x 100 viewport now shows 50 x 25 world units
    /// let seen = cam.visible_world();
    /// assert_eq!((seen.width(), seen.height()), (50.0, 25.0));
    /// cam.set_zoom(1e9).unwrap();
    /// assert_eq!(cam.zoom(), brightkiln::BK_MAX_SCALE);
    /// assert!(cam.set_zoom(0.0).is_err());
    /// ```
    pub fn set_zoom(&mut self, zoom: f32) -> Result<(), CameraError> {
        if zoom.is_nan() || zoom <= 0.0 || zoom.is_infinite() {
            return Err(CameraError::BadValue);
        }
        self.zoom = zoom.clamp(BK_MIN_SCALE, BK_MAX_SCALE);
        self.clamp_center();
        Ok(())
    }

    /// Set the zoom so the world point under screen point `screen` stays there (as far as the bounds allow): for
    /// zooming with the mouse wheel.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    /// let mouse = Vec2::new(40.0, 30.0);
    /// let before = cam.screen_to_world(mouse);
    /// cam.zoom_about(mouse, 4.0).unwrap();
    /// assert_eq!(cam.screen_to_world(mouse), before);
    /// ```
    pub fn zoom_about(&mut self, screen: Vec2, zoom: f32) -> Result<(), CameraError> {
        if !vec_ok(screen) {
            return Err(CameraError::BadValue);
        }
        let vc = self.viewport_center();
        let world = self.center + (screen - vc) / self.zoom;
        let old = (self.zoom, self.center);
        self.set_zoom(zoom)?;
        let c = world - (screen - vc) / self.zoom;
        if !vec_ok(c) {
            (self.zoom, self.center) = old;
            return Err(CameraError::BadValue);
        }
        self.center = c;
        self.clamp_center();
        Ok(())
    }

    /// The world rectangle the view is kept inside, if any.
    pub fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }

    /// Keep the view inside `bounds` (`None` for no limit). Along an axis where the bounds are smaller than the
    /// view, the view is centred on them.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// // A level 1000 wide but only 50 high: shorter than the view.
    /// cam.set_bounds(Some(Aabb::new(0.0, 0.0, 1000.0, 50.0))).unwrap();
    /// cam.set_center(Vec2::new(-500.0, 0.0)).unwrap();
    /// assert_eq!(cam.center(), Vec2::new(100.0, 25.0)); // left edge on the bounds, centred up and down
    /// cam.set_bounds(None).unwrap();
    /// cam.set_center(Vec2::new(-500.0, 0.0)).unwrap();
    /// assert_eq!(cam.center(), Vec2::new(-500.0, 0.0));
    /// ```
    pub fn set_bounds(&mut self, bounds: Option<Aabb>) -> Result<(), CameraError> {
        if let Some(b) = bounds {
            if !vec_ok(b.min) || !vec_ok(b.max) || b.min.x > b.max.x || b.min.y > b.max.y {
                return Err(CameraError::BadValue);
            }
        }
        self.bounds = bounds;
        self.clamp_center();
        Ok(())
    }

    /// Whether the view's offset is rounded to whole screen pixels (on by default), so scrolling moves pixel art
    /// by whole pixels and does not shimmer.
    pub fn pixel_snap(&self) -> bool {
        self.pixel_snap
    }

    /// Turn pixel snapping on or off (see [`pixel_snap`](Self::pixel_snap)).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_center(Vec2::new(100.25, 50.0)).unwrap();
    /// assert_eq!(cam.origin(), Vec2::new(0.0, 0.0)); // -0.25 rounded to a whole pixel
    /// cam.set_pixel_snap(false);
    /// assert_eq!(cam.origin(), Vec2::new(-0.25, 0.0));
    /// ```
    pub fn set_pixel_snap(&mut self, on: bool) {
        self.pixel_snap = on;
    }

    fn viewport_center(&self) -> Vec2 {
        let r = self.viewport;
        Vec2::new(r.x as f32 + r.w as f32 * 0.5, r.y as f32 + r.h as f32 * 0.5)
    }

    /// Half the view's size in world units.
    fn half_view(&self) -> Vec2 {
        Vec2::new(self.viewport.w as f32 * 0.5 / self.zoom, self.viewport.h as f32 * 0.5 / self.zoom)
    }

    fn clamp_center(&mut self) {
        let Some(b) = self.bounds else { return };
        let h = self.half_view();
        let axis = |c: f32, lo: f32, hi: f32, h: f32| {
            if hi - lo <= 2.0 * h {
                (lo + hi) * 0.5
            } else {
                c.clamp(lo + h, hi - h)
            }
        };
        self.center = Vec2::new(axis(self.center.x, b.min.x, b.max.x, h.x), axis(self.center.y, b.min.y, b.max.y, h.y));
    }

    /// The screen position of world `(0, 0)`: `world_to_screen(p)` is `origin() + p * zoom()`. It includes the
    /// shake and, with pixel snapping, is a whole number of pixels.
    ///
    /// With snapping and bounds wider than the view, the rounded offset still keeps the bounds' edges at or
    /// beyond the viewport's edges (before shake), so nothing outside the bounds shows.
    pub fn origin(&self) -> Vec2 {
        let shake = self.shake_offset();
        if !self.pixel_snap {
            return self.base_origin() + shake;
        }
        self.base_origin() + Vec2::new(round(shake.x), round(shake.y))
    }

    /// [`origin`](Self::origin) without the shake.
    fn base_origin(&self) -> Vec2 {
        let vc = self.viewport_center();
        let base = vc - self.center * self.zoom;
        if !self.pixel_snap {
            return base;
        }
        let mut o = Vec2::new(round(base.x), round(base.y));
        if let Some(b) = self.bounds {
            let r = self.viewport;
            let fit = |o: f32, lo: f32, hi: f32, start: f32, len: f32| {
                // o + lo * zoom <= start and o + hi * zoom >= start + len, when the bounds are wide enough.
                let o_hi = start - lo * self.zoom;
                let o_lo = start + len - hi * self.zoom;
                if o_hi < o_lo {
                    o
                } else if o > o_hi {
                    o_hi.floor()
                } else if o < o_lo {
                    o_lo.ceil()
                } else {
                    o
                }
            };
            o.x = fit(o.x, b.min.x, b.max.x, r.x as f32, r.w as f32);
            o.y = fit(o.y, b.min.y, b.max.y, r.y as f32, r.h as f32);
        }
        o
    }

    /// A camera for a parallax layer that scrolls `fx` times as fast as this one across and `fy` times as fast
    /// down: 0 stays put (a sky), between 0 and 1 is behind (distant hills), 1 is this camera, above 1 is in front.
    ///
    /// The new camera looks at this one's centre (after its bounds) times the factors, so the layers line up at
    /// world `(0, 0)`; move a layer with its offset to line it up elsewhere. It keeps the viewport, zoom, pixel
    /// snapping and the current shake, and has no bounds or target. Use it for that layer's
    /// [`Surface::draw_tiles`](crate::Surface::draw_tiles) (or `Canvas::draw_tiles`) and [`place`](Self::place)
    /// calls, and make it again each frame after [`update`](Self::update). With both factors 1 and pixel snapping on it
    /// draws exactly like this camera.
    ///
    /// `fx` and `fy` must be finite and 0 or more: [`CameraError::BadValue`] otherwise, or if the centre would be
    /// too far out.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    /// cam.set_center(Vec2::new(400.0, 50.0)).unwrap();
    /// let far = cam.parallax(0.5, 1.0).unwrap();
    /// assert_eq!(far.center(), Vec2::new(200.0, 50.0));
    /// cam.scroll(Vec2::new(10.0, 0.0)).unwrap();
    /// assert_eq!(cam.parallax(0.5, 1.0).unwrap().center(), Vec2::new(205.0, 50.0)); // half as fast
    /// assert_eq!(cam.parallax(1.0, 1.0).unwrap().origin(), cam.origin());
    /// assert!(cam.parallax(-1.0, 1.0).is_err());
    /// ```
    pub fn parallax(&self, fx: f32, fy: f32) -> Result<Camera2D, CameraError> {
        if !(fx.is_finite() && fy.is_finite()) || fx < 0.0 || fy < 0.0 {
            return Err(CameraError::BadValue);
        }
        let vc = self.viewport_center();
        let base = self.base_origin();
        // The base origin this camera really uses, scaled about the viewport's centre; factor 1 keeps it exactly.
        let axis = |f: f32, vc: f32, b: f32| if f == 1.0 { b } else { vc - f * (vc - b) };
        let o = Vec2::new(axis(fx, vc.x, base.x), axis(fy, vc.y, base.y));
        let center = (vc - o) / self.zoom;
        if !vec_ok(center) {
            return Err(CameraError::BadValue);
        }
        let mut cam = self.clone();
        cam.bounds = None;
        cam.target = None;
        cam.center = center;
        Ok(cam)
    }

    /// Where world point `p` shows on the screen.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_zoom(2.0).unwrap();
    /// let p = Vec2::new(120.0, 40.0);
    /// assert_eq!(cam.world_to_screen(p), Vec2::new(140.0, 30.0));
    /// assert_eq!(cam.screen_to_world(cam.world_to_screen(p)), p);
    /// ```
    pub fn world_to_screen(&self, p: Vec2) -> Vec2 {
        self.origin() + p * self.zoom
    }

    /// The world point shown at screen point `s` (for example, under the mouse).
    pub fn screen_to_world(&self, s: Vec2) -> Vec2 {
        (s - self.origin()) / self.zoom
    }

    /// The world rectangle the viewport shows now (shake included): draw only what overlaps it.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_zoom(2.0).unwrap();
    /// cam.set_center(Vec2::ZERO).unwrap();
    /// assert_eq!(cam.visible_world(), Aabb::new(-50.0, -25.0, 100.0, 50.0));
    /// ```
    pub fn visible_world(&self) -> Aabb {
        let r = self.viewport;
        let a = self.screen_to_world(Vec2::new(r.x as f32, r.y as f32));
        let b = self.screen_to_world(Vec2::new(r.x as f32 + r.w as f32, r.y as f32 + r.h as f32));
        Aabb::from_corners(a, b)
    }

    /// The screen rectangle covering world rectangle `a`, each edge rounded to the nearest pixel on its own. Two
    /// world rectangles sharing an edge get screen rectangles sharing an edge, at any zoom, so tiles drawn into
    /// them leave no gaps or overlaps.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 100, h: 100 }).unwrap();
    /// cam.set_zoom(1.5).unwrap();
    /// let a = cam.world_rect_to_screen(Aabb::new(0.0, 0.0, 5.0, 5.0));
    /// let b = cam.world_rect_to_screen(Aabb::new(5.0, 0.0, 5.0, 5.0));
    /// assert_eq!(a.x + a.w, b.x);
    /// ```
    pub fn world_rect_to_screen(&self, a: Aabb) -> Rect {
        let o = self.origin();
        let x0 = round_i32(o.x + a.min.x * self.zoom);
        let y0 = round_i32(o.y + a.min.y * self.zoom);
        let x1 = round_i32(o.x + a.max.x * self.zoom);
        let y1 = round_i32(o.y + a.max.y * self.zoom);
        let len = |a: i32, b: i32| (b as i64 - a as i64).clamp(0, i32::MAX as i64) as i32;
        Rect { x: x0, y: y0, w: len(x0, x1), h: len(y0, y1) }
    }

    /// The `blit_ex` position and options that draw an image of size `image` (in pixels) placed at world point
    /// `pos` with `opts`: the pivot lands on `pos`, and the scale is multiplied by the zoom. `None` when nothing
    /// of it can show in the viewport (or the area misses the image), so the caller can skip it.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, BlitOptions, Rect, Surface};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 64, h: 64 }).unwrap();
    /// cam.set_zoom(2.0).unwrap();
    /// cam.set_center(Vec2::new(0.0, 0.0)).unwrap();
    /// let sprite = Surface::new(4, 4);
    /// let mut screen = Surface::new(64, 64);
    /// screen.set_clip(Some(cam.viewport()));
    /// let opts = BlitOptions { pivot: (2.0, 2.0), ..Default::default() };
    /// let (x, y, o) = cam.place((4, 4), Vec2::new(0.0, 0.0), &opts).unwrap();
    /// assert_eq!((x, y, o.scale), (32.0, 32.0, (2.0, 2.0)));
    /// screen.blit_ex(&sprite, x, y, &o);
    /// assert!(cam.place((4, 4), Vec2::new(100.0, 0.0), &opts).is_none());
    /// ```
    pub fn place(&self, image: (u32, u32), pos: Vec2, opts: &BlitOptions) -> Option<(f32, f32, BlitOptions)> {
        let (iw, ih) = (image.0 as i64, image.1 as i64);
        let (w, h) = match opts.area {
            None => (iw, ih),
            Some(r) => {
                let x0 = (r.x as i64).max(0);
                let y0 = (r.y as i64).max(0);
                let x1 = (r.x as i64 + r.w as i64).min(iw);
                let y1 = (r.y as i64 + r.h as i64).min(ih);
                (x1 - x0, y1 - y0)
            }
        };
        if w <= 0 || h <= 0 || !vec_ok(pos) {
            return None;
        }
        let s = self.world_to_screen(pos);
        let scale = (opts.scale.0 * self.zoom, opts.scale.1 * self.zoom);
        let (px, py) = opts.pivot;
        if !(s.is_finite() && scale.0.is_finite() && scale.1.is_finite() && px.is_finite() && py.is_finite()) {
            return None;
        }
        // How far the image can reach from the pivot: a box without rotation, a circle with it.
        let mut ex = px.abs().max((w as f32 - px).abs()) * scale.0.abs();
        let mut ey = py.abs().max((h as f32 - py).abs()) * scale.1.abs();
        if opts.angle.rem_euclid(360.0) != 0.0 {
            let r = (ex * ex + ey * ey).sqrt();
            (ex, ey) = (r, r);
        }
        let v = self.viewport;
        let (vx0, vy0) = (v.x as f32 - 1.0, v.y as f32 - 1.0);
        let (vx1, vy1) = (v.x as f32 + v.w as f32 + 1.0, v.y as f32 + v.h as f32 + 1.0);
        if s.x + ex < vx0 || s.x - ex > vx1 || s.y + ey < vy0 || s.y - ey > vy1 {
            return None;
        }
        Some((s.x, s.y, BlitOptions { scale, ..*opts }))
    }

    /// The point the camera follows, if any.
    pub fn target(&self) -> Option<Vec2> {
        self.target
    }

    /// Follow `target` from the next [`update`](Self::update) on. Call it again whenever the target moves.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.follow(Vec2::new(300.0, 80.0)).unwrap();
    /// assert_eq!(cam.target(), Some(Vec2::new(300.0, 80.0)));
    /// cam.update(1.0 / 60.0); // follow speed 0: there at once
    /// assert_eq!(cam.center(), Vec2::new(300.0, 80.0));
    /// cam.unfollow();
    /// assert_eq!(cam.target(), None);
    /// ```
    pub fn follow(&mut self, target: Vec2) -> Result<(), CameraError> {
        if !vec_ok(target) {
            return Err(CameraError::BadValue);
        }
        self.target = Some(target);
        Ok(())
    }

    /// Stop following (the camera stays where it is).
    pub fn unfollow(&mut self) {
        self.target = None;
    }

    /// The dead zone's size in world units: a rectangle around the centre the target can move in without the
    /// camera moving.
    pub fn dead_zone(&self) -> Vec2 {
        self.dead_zone
    }

    /// Set the dead zone's size (not negative; `(0, 0)`, the default, keeps the target at the centre).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_center(Vec2::ZERO).unwrap();
    /// cam.set_dead_zone(Vec2::new(40.0, 20.0)).unwrap(); // 20 either side, 10 above and below
    /// cam.follow(Vec2::new(15.0, -5.0)).unwrap();
    /// cam.update(0.1);
    /// assert_eq!(cam.center(), Vec2::ZERO); // inside the dead zone: no move
    /// cam.follow(Vec2::new(30.0, 0.0)).unwrap();
    /// cam.update(0.1);
    /// assert_eq!(cam.center(), Vec2::new(10.0, 0.0)); // just enough to put it back on the edge
    /// assert!(cam.set_dead_zone(Vec2::new(-1.0, 0.0)).is_err());
    /// ```
    pub fn set_dead_zone(&mut self, size: Vec2) -> Result<(), CameraError> {
        if !vec_ok(size) || size.x < 0.0 || size.y < 0.0 {
            return Err(CameraError::BadValue);
        }
        self.dead_zone = size;
        Ok(())
    }

    /// How fast the camera catches up: each update moves it `follow_speed * dt` of the way (at most all of it)
    /// toward keeping the target inside the dead zone. 0 (the default) catches up at once.
    pub fn follow_speed(&self) -> f32 {
        self.follow_speed
    }

    /// Set the follow speed (not negative; 0 follows at once).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.set_center(Vec2::ZERO).unwrap();
    /// cam.set_follow_speed(2.0).unwrap();
    /// cam.follow(Vec2::new(100.0, 0.0)).unwrap();
    /// cam.update(0.25); // half the way
    /// assert_eq!(cam.center(), Vec2::new(50.0, 0.0));
    /// cam.update(10.0); // never past the target
    /// assert_eq!(cam.center(), Vec2::new(100.0, 0.0));
    /// ```
    pub fn set_follow_speed(&mut self, speed: f32) -> Result<(), CameraError> {
        if !coord_ok(speed) || speed < 0.0 {
            return Err(CameraError::BadValue);
        }
        self.follow_speed = speed;
        Ok(())
    }

    /// Shake the view by up to `amplitude` screen pixels for `duration` seconds, with `frequency` new directions
    /// a second; the shake fades with the square of the time left. A shake weaker than the one running now is
    /// ignored; a stronger one replaces it. Amplitude or duration 0 does nothing.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 100, h: 100 }).unwrap();
    /// cam.shake(6.0, 0.5, 20.0).unwrap();
    /// cam.update(0.1);
    /// let o = cam.shake_offset();
    /// assert!(o.x.abs() <= 6.0 && o.y.abs() <= 6.0);
    /// cam.update(0.5);
    /// assert!(!cam.is_shaking());
    /// assert_eq!(cam.shake_offset(), Vec2::ZERO);
    /// ```
    pub fn shake(&mut self, amplitude: f32, duration: f32, frequency: f32) -> Result<(), CameraError> {
        for v in [amplitude, duration, frequency] {
            if !coord_ok(v) || v < 0.0 {
                return Err(CameraError::BadValue);
            }
        }
        if amplitude > 0.0 && duration > 0.0 && amplitude >= self.shake.strength() {
            self.shake = Shake { amplitude, duration, left: duration, frequency };
        }
        Ok(())
    }

    /// Stop shaking at once.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// cam.shake(8.0, 1.0, 20.0).unwrap();
    /// cam.update(0.1);
    /// cam.stop_shake();
    /// assert!(!cam.is_shaking());
    /// assert_eq!(cam.shake_offset(), Vec2::ZERO);
    /// ```
    pub fn stop_shake(&mut self) {
        self.shake = Shake::default();
    }

    /// Whether a shake is running.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///
    /// assert!(!cam.is_shaking());
    /// cam.shake(4.0, 0.2, 20.0).unwrap();
    /// assert!(cam.is_shaking());
    /// cam.update(0.2);
    /// assert!(!cam.is_shaking());
    /// ```
    pub fn is_shaking(&self) -> bool {
        self.shake.left > 0.0
    }

    /// The shake's seed: the same seed and the same calls give the same shake.
    pub fn shake_seed(&self) -> u32 {
        self.seed
    }

    /// Set the shake's seed (0 by default).
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::{Aabb, Vec2}, Rect};
    /// let shaken = |seed| {
    ///     let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 200, h: 100 }).unwrap();
    ///     cam.set_shake_seed(seed);
    ///     cam.shake(8.0, 1.0, 20.0).unwrap();
    ///     cam.update(0.25);
    ///     cam.shake_offset()
    /// };
    /// assert_eq!(shaken(7), shaken(7)); // the same seed, the same shake
    /// assert_ne!(shaken(7), shaken(8));
    /// ```
    pub fn set_shake_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    /// The shake's screen offset now, in pixels (not rounded; [`origin`](Self::origin) rounds it when snapping).
    pub fn shake_offset(&self) -> Vec2 {
        let s = self.shake.strength();
        if s == 0.0 {
            return Vec2::ZERO;
        }
        Vec2::new(noise(self.seed, 0, self.shake_time), noise(self.seed, 1, self.shake_time)) * s
    }

    /// Let `dt` seconds pass: follow the target and run the shake. Negative, zero and non-finite times are ignored.
    ///
    /// ```
    /// # use brightkiln::{camera::Camera2D, collide::Vec2, Rect};
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 100, h: 100 }).unwrap();
    /// cam.set_center(Vec2::ZERO).unwrap();
    /// cam.set_dead_zone(Vec2::new(20.0, 20.0)).unwrap();
    /// cam.set_follow_speed(5.0).unwrap();
    /// cam.follow(Vec2::new(30.0, 5.0)).unwrap();
    /// cam.update(0.1); // half of the 20 units past the dead zone's edge
    /// assert_eq!(cam.center(), Vec2::new(10.0, 0.0));
    /// ```
    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if let Some(t) = self.target {
            let half = self.dead_zone * 0.5;
            let d = t - self.center;
            let excess = Vec2::new(d.x - d.x.clamp(-half.x, half.x), d.y - d.y.clamp(-half.y, half.y));
            let k = self.follow_speed * dt;
            let step = if self.follow_speed == 0.0 || k >= 1.0 { excess } else { excess * k };
            let c = self.center + step;
            if vec_ok(c) {
                self.center = c;
                self.clamp_center();
            }
        }
        if self.shake.left > 0.0 {
            self.shake_time += self.shake.frequency as f64 * dt as f64;
            self.shake.left -= dt;
            // Steps that add up to the duration end it, despite rounding in the sum.
            if self.shake.left <= self.shake.duration * 1e-5 {
                self.shake = Shake::default();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(w: i32, h: i32) -> Camera2D {
        Camera2D::new(Rect { x: 0, y: 0, w, h }).unwrap()
    }

    #[test]
    fn rejects_bad_values() {
        let mut c = cam(100, 50);
        let before = c.clone();
        assert_eq!(c.set_zoom(0.0), Err(CameraError::BadValue));
        assert_eq!(c.set_zoom(f32::NAN), Err(CameraError::BadValue));
        assert_eq!(c.set_zoom(f32::INFINITY), Err(CameraError::BadValue));
        assert_eq!(c.set_center(Vec2::new(f32::NAN, 0.0)), Err(CameraError::BadValue));
        assert_eq!(c.set_center(Vec2::new(3e9, 0.0)), Err(CameraError::BadValue));
        assert_eq!(c.set_dead_zone(Vec2::new(-1.0, 0.0)), Err(CameraError::BadValue));
        assert_eq!(c.set_follow_speed(-1.0), Err(CameraError::BadValue));
        assert_eq!(c.shake(1.0, -1.0, 1.0), Err(CameraError::BadValue));
        let flipped = Aabb { min: Vec2::new(1.0, 0.0), max: Vec2::new(0.0, 1.0) };
        assert_eq!(c.set_bounds(Some(flipped)), Err(CameraError::BadValue));
        assert_eq!(c.set_viewport(Rect { x: i32::MAX, y: 0, w: 1, h: 1 }), Err(CameraError::BadViewport));
        assert_eq!(c.set_viewport(Rect { x: 0, y: 0, w: 1, h: -1 }), Err(CameraError::BadViewport));
        assert_eq!(c, before);
        c.set_zoom(1e9).unwrap();
        assert_eq!(c.zoom(), BK_MAX_SCALE);
        c.set_zoom(1e-9).unwrap();
        assert_eq!(c.zoom(), BK_MIN_SCALE);
    }

    #[test]
    fn small_bounds_centre_the_view() {
        let mut c = cam(100, 100);
        c.set_bounds(Some(Aabb::new(0.0, 0.0, 40.0, 400.0))).unwrap();
        c.set_center(Vec2::new(-50.0, -50.0)).unwrap();
        assert_eq!(c.center(), Vec2::new(20.0, 50.0));
        c.set_zoom(0.25).unwrap(); // the view is now 400 x 400 world units: centred on both axes
        assert_eq!(c.center(), Vec2::new(20.0, 200.0));
    }

    #[test]
    fn snapped_origin_keeps_bounds_covering_the_view() {
        let mut c = cam(101, 77);
        c.set_bounds(Some(Aabb::new(0.0, 0.0, 333.3, 222.2))).unwrap();
        for i in 0..400 {
            c.set_zoom(1.0 + i as f32 * 0.013).unwrap();
            c.set_center(Vec2::new(i as f32 * 1.37 - 50.0, 500.0 - i as f32 * 2.11)).unwrap();
            let r = c.world_rect_to_screen(c.bounds().unwrap());
            assert!(r.x <= 0 && r.y <= 0 && r.x + r.w >= 101 && r.y + r.h >= 77, "{i} {r:?}");
            let o = c.origin();
            assert_eq!((o.x.fract(), o.y.fract()), (0.0, 0.0));
        }
    }

    #[test]
    fn follow_snaps_with_speed_zero_and_respects_dead_zone() {
        let mut c = cam(100, 100);
        c.set_center(Vec2::ZERO).unwrap();
        c.set_dead_zone(Vec2::new(10.0, 4.0)).unwrap();
        c.follow(Vec2::new(3.0, -40.0)).unwrap();
        c.update(1.0 / 60.0);
        assert_eq!(c.center(), Vec2::new(0.0, -38.0));
        c.unfollow();
        c.update(1.0);
        assert_eq!(c.center(), Vec2::new(0.0, -38.0));
    }

    #[test]
    fn shake_is_deterministic_bounded_and_fades() {
        let run = |seed| {
            let mut c = cam(100, 100);
            c.set_shake_seed(seed);
            c.shake(8.0, 1.0, 30.0).unwrap();
            let mut out = Vec::new();
            for _ in 0..60 {
                c.update(1.0 / 60.0);
                out.push(c.shake_offset());
            }
            out
        };
        let a = run(7);
        assert_eq!(a, run(7));
        assert_ne!(a, run(8));
        for (i, o) in a.iter().enumerate() {
            let k = 1.0 - (i + 1) as f32 / 60.0;
            assert!(o.x.abs() <= 8.0 * k * k + 1e-4 && o.y.abs() <= 8.0 * k * k + 1e-4, "{i} {o:?}");
        }
        assert_eq!(*a.last().unwrap(), Vec2::ZERO);
        assert!(a.iter().any(|o| o.x.abs() > 1.0));
    }

    #[test]
    fn weaker_shake_is_ignored() {
        let mut c = cam(100, 100);
        c.shake(10.0, 1.0, 10.0).unwrap();
        c.shake(2.0, 5.0, 10.0).unwrap();
        c.update(0.5); // strength now 10 * 0.25 = 2.5
        c.shake(2.0, 5.0, 10.0).unwrap();
        assert!((c.shake.strength() - 2.5).abs() < 1e-6);
        c.shake(3.0, 5.0, 10.0).unwrap();
        assert_eq!(c.shake.strength(), 3.0);
    }

    #[test]
    fn noise_is_continuous_and_in_range() {
        let mut prev = noise(3, 0, 0.0);
        for i in 1..20_000 {
            let v = noise(3, 0, i as f64 * 0.001);
            assert!((-1.0..1.0).contains(&v));
            assert!((v - prev).abs() < 0.01, "{i}");
            prev = v;
        }
    }

    #[test]
    fn shake_moves_snapped_origin_by_whole_pixels() {
        let mut c = cam(100, 100);
        c.shake(5.0, 1.0, 13.0).unwrap();
        for _ in 0..30 {
            c.update(0.01);
            let o = c.origin();
            assert_eq!((o.x.fract(), o.y.fract()), (0.0, 0.0));
        }
    }

    #[test]
    fn place_culls_and_handles_areas() {
        let mut c = cam(64, 64);
        c.set_center(Vec2::ZERO).unwrap();
        let o = BlitOptions::default();
        assert!(c.place((8, 8), Vec2::new(-39.0, -39.0), &o).is_some());
        assert!(c.place((8, 8), Vec2::new(-42.0, 0.0), &o).is_none());
        assert!(c.place((8, 8), Vec2::new(42.0, 0.0), &o).is_none());
        let off = BlitOptions { area: Some(Rect { x: 8, y: 0, w: 4, h: 4 }), ..o };
        assert!(c.place((8, 8), Vec2::ZERO, &off).is_none());
        // Rotated: the corner can swing out to the diagonal.
        let spin = BlitOptions { pivot: (0.0, 0.0), angle: 45.0, ..o };
        assert!(c.place((8, 8), Vec2::new(-43.0, 0.0), &spin).is_some());
        assert!(c.place((8, 8), Vec2::new(-45.0, 0.0), &spin).is_none());
    }

    #[test]
    fn parallax_layers() {
        let mut c = cam(320, 180);
        c.set_bounds(Some(Aabb::new(0.0, 0.0, 1000.0, 400.0))).unwrap();
        c.set_zoom(1.7).unwrap();
        c.set_shake_seed(3);
        c.shake(6.0, 1.0, 20.0).unwrap();
        c.update(0.1);
        for x in [0.0, 13.3, 500.25, 999.0] {
            c.set_center(Vec2::new(x, 220.5)).unwrap();
            let same = c.parallax(1.0, 1.0).unwrap();
            assert_eq!(same.origin(), c.origin());
            assert_eq!(same.shake_offset(), c.shake_offset());
            assert_eq!(same.bounds(), None);
            let a = Aabb::new(10.0, 20.0, 33.0, 17.0);
            assert_eq!(same.world_rect_to_screen(a), c.world_rect_to_screen(a));
            // A still layer shows world (0, 0) at the viewport's centre, plus the shake.
            let sky = c.parallax(0.0, 0.0).unwrap();
            let shake = c.shake_offset();
            assert_eq!(sky.origin(), Vec2::new(160.0 + (shake.x + 0.5).floor(), 90.0 + (shake.y + 0.5).floor()));
        }
        // Half speed: scrolling the main camera by 20 world units moves the far layer by 10.
        let mut c = cam(320, 180);
        c.set_pixel_snap(false);
        c.set_center(Vec2::new(300.0, 90.0)).unwrap();
        let a = c.parallax(0.5, 0.25).unwrap().center();
        c.scroll(Vec2::new(20.0, 40.0)).unwrap();
        let b = c.parallax(0.5, 0.25).unwrap().center();
        assert_eq!(b - a, Vec2::new(10.0, 10.0));
        let opts = BlitOptions::default();
        let far = c.parallax(0.5, 0.5).unwrap();
        let mut plain = cam(320, 180);
        plain.set_pixel_snap(false);
        plain.set_center(far.center()).unwrap();
        let p = Vec2::new(155.0, 65.0);
        assert_eq!(far.place((8, 8), p, &opts), plain.place((8, 8), p, &opts));
        for bad in [f32::NAN, -0.5, f32::INFINITY] {
            assert_eq!(c.parallax(bad, 1.0), Err(CameraError::BadValue));
            assert_eq!(c.parallax(1.0, bad), Err(CameraError::BadValue));
        }
        c.set_center(Vec2::new(BK_MAX_COORD, 0.0)).unwrap();
        assert_eq!(c.parallax(3.0, 1.0), Err(CameraError::BadValue));
    }
}
