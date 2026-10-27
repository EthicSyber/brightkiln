"""A 2D camera: which part of the world shows in which part of the screen. A thin layer over the C camera API
(``bk_camera_*``).

    from brightkiln import camera

    cam = camera.Camera((0, 0, 640, 360))       # the screen rectangle it draws into (also its clip)
    cam.bounds = (0, 0, level_w, level_h)       # never show outside the level
    cam.dead_zone = (64, 48)
    cam.follow_speed = 8
    ...
    cam.follow(player_pos)                      # every frame, then
    cam.update(dt)
    screen.set_clip(cam.viewport)
    place = cam.place(sprite, player_pos, pivot="center")
    if place:
        screen.blit(sprite, place[0], **place[1])

The camera is centre-based: world point `center` shows at the middle of `viewport`, with `zoom` screen pixels per
world unit (no rotation). World coordinates are floats (stored as 32-bit floats), screen coordinates have y down, and
points are ``(x, y)`` tuples. World rectangles come back as `collide.Rect`; they may be given as a `collide.Rect` or an
``(x, y, width, height)`` sequence. Bad input (a NaN, a value beyond the library's coordinate range, a negative dead
zone) raises ``ValueError`` and changes nothing.
"""
import ctypes
from ctypes import POINTER, Structure, c_float, c_int32, c_size_t, c_uint32, c_void_p

from . import BrightkilnError, _CBlitOptions, _L, _blit_args, _i, _last_error
from .collide import Rect, _V, _num, _vec

_INVALID = -4
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_BLIT_FLIP_X, _BLIT_FLIP_Y, _BLIT_AREA, _BLIT_TINT = 1, 2, 4, 8


class _CRect(Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("w", c_int32), ("h", c_int32)]


class _CAabb(Structure):
    _fields_ = [("min", _V), ("max", _V)]


_P = c_void_p
_sig = {
    "bk_camera_new": [_CRect, POINTER(_P)],
    "bk_camera_parallax": [_P, _P, c_float, c_float],
    "bk_camera_free": [_P],
    "bk_camera_viewport": [_P, POINTER(_CRect)],
    "bk_camera_set_viewport": [_P, _CRect],
    "bk_camera_center": [_P, POINTER(_V)],
    "bk_camera_set_center": [_P, _V],
    "bk_camera_scroll": [_P, _V],
    "bk_camera_zoom": [_P, POINTER(c_float)],
    "bk_camera_set_zoom": [_P, c_float],
    "bk_camera_zoom_about": [_P, _V, c_float],
    "bk_camera_bounds": [_P, POINTER(_CAabb)],
    "bk_camera_set_bounds": [_P, POINTER(_CAabb)],
    "bk_camera_pixel_snap": [_P],
    "bk_camera_set_pixel_snap": [_P, c_int32],
    "bk_camera_origin": [_P, POINTER(_V)],
    "bk_camera_world_to_screen": [_P, _V, POINTER(_V)],
    "bk_camera_screen_to_world": [_P, _V, POINTER(_V)],
    "bk_camera_visible_world": [_P, POINTER(_CAabb)],
    "bk_camera_world_rect_to_screen": [_P, _CAabb, POINTER(_CRect)],
    "bk_camera_place": [_P, c_uint32, c_uint32, _V, POINTER(_CBlitOptions), POINTER(c_float), POINTER(c_float),
                        POINTER(_CBlitOptions)],
    "bk_camera_target": [_P, POINTER(_V)],
    "bk_camera_follow": [_P, _V],
    "bk_camera_unfollow": [_P],
    "bk_camera_dead_zone": [_P, POINTER(_V)],
    "bk_camera_set_dead_zone": [_P, _V],
    "bk_camera_follow_speed": [_P, POINTER(c_float)],
    "bk_camera_set_follow_speed": [_P, c_float],
    "bk_camera_shake": [_P, c_float, c_float, c_float],
    "bk_camera_stop_shake": [_P],
    "bk_camera_is_shaking": [_P],
    "bk_camera_shake_seed": [_P, POINTER(c_uint32)],
    "bk_camera_set_shake_seed": [_P, c_uint32],
    "bk_camera_shake_offset": [_P, POINTER(_V)],
    "bk_camera_update": [_P, c_float],
}
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_camera_live_handles.restype, _L.bk_camera_live_handles.argtypes = c_size_t, []
_camera_free = _L.bk_camera_free


def _check(code):
    """A negative code becomes an exception with the library's message (ValueError for an invalid argument); 0 and
    1 (no / yes) pass."""
    if code == _INVALID:
        raise ValueError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _tup(v):
    return (v.x, v.y)


def _screen_rect(r, name="viewport"):
    try:
        x, y, w, h = r
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y, width, height) sequence of ints") from None
    for v in (x, y, w, h):
        if isinstance(v, bool) or not isinstance(v, int):
            raise TypeError(f"{name} must be an (x, y, width, height) sequence of ints")
    return _CRect(_i(x, name), _i(y, name), _i(w, name), _i(h, name))


def _aabb(r, name="rect"):
    """A world rectangle from a collide.Rect or an (x, y, width, height) sequence (the width and height not
    negative)."""
    if isinstance(r, Rect):
        (x0, y0), (x1, y1) = r.min, r.max
        return _CAabb(_V(x0, y0), _V(x1, y1))
    try:
        x, y, w, h = r
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be a collide.Rect or an (x, y, width, height) sequence") from None
    x, y, w, h = (_num(v, name) for v in (x, y, w, h))
    if w < 0 or h < 0:
        raise ValueError(f"{name}'s width and height must not be negative")
    return _CAabb(_V(x, y), _V(x + w, y + h))


def _rect_out(a):
    return Rect(a.min.x, a.min.y, a.max.x - a.min.x, a.max.y - a.min.y)


def _image_size(image):
    if isinstance(image, (tuple, list)):
        w, h = image
    else:
        w, h = image.get_size()
    for v in (w, h):
        if isinstance(v, bool) or not isinstance(v, int) or not 0 <= v < 2**32:
            raise ValueError("an image size must be a pair of ints 0 to 2**32 - 1")
    return w, h


class Camera:
    """A 2D camera drawing into the screen rectangle `viewport` (x, y, width, height, ints; also its clip). It starts
    showing world point (width / 2, height / 2) at the viewport's middle, so world and viewport agree before anything
    moves, at zoom 1, with no bounds and pixel snapping on. Use it as a context manager, or `close` it, to free it at
    once."""

    def __init__(self, viewport):
        h = c_void_p()
        _check(_L.bk_camera_new(_screen_rect(viewport), ctypes.byref(h)))
        self._h = h.value

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the camera is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(_camera_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    def _get_v(self, fn):
        out = _V()
        _check(fn(self._handle, ctypes.byref(out)))
        return _tup(out)

    def _get_f(self, fn):
        out = c_float()
        _check(fn(self._handle, ctypes.byref(out)))
        return out.value

    @property
    def viewport(self):
        """The screen rectangle (x, y, width, height) the camera draws into and clips to; width and height above 0.
        Changing it keeps the centre on its world point."""
        out = _CRect()
        _check(_L.bk_camera_viewport(self._handle, ctypes.byref(out)))
        return (out.x, out.y, out.w, out.h)

    @viewport.setter
    def viewport(self, r):
        _check(_L.bk_camera_set_viewport(self._handle, _screen_rect(r)))

    @property
    def center(self):
        """The world point shown at the viewport's middle (before shake). Setting it keeps the view inside the
        bounds, if any."""
        return self._get_v(_L.bk_camera_center)

    @center.setter
    def center(self, p):
        _check(_L.bk_camera_set_center(self._handle, _vec(p, "center")))

    def scroll(self, delta):
        """Move the camera by `delta` (dx, dy) world units, kept inside the bounds."""
        _check(_L.bk_camera_scroll(self._handle, _vec(delta, "delta")))

    @property
    def zoom(self):
        """Screen pixels per world unit (above 0; clamped to the blit scale range 1/1024..1024). The centre stays
        put."""
        return self._get_f(_L.bk_camera_zoom)

    @zoom.setter
    def zoom(self, z):
        _check(_L.bk_camera_set_zoom(self._handle, _num(z, "zoom")))

    def zoom_about(self, screen, zoom):
        """Set the zoom keeping the world point under screen point `screen` where it is (zoom toward the mouse)."""
        _check(_L.bk_camera_zoom_about(self._handle, _vec(screen, "screen"), _num(zoom, "zoom")))

    @property
    def bounds(self):
        """The world rectangle (a `collide.Rect`) the view is kept inside, or None. Where the bounds are smaller than
        the view on an axis, the view is centred on them. Set a `collide.Rect`, an (x, y, width, height) sequence or
        None."""
        out = _CAabb()
        return _rect_out(out) if _check(_L.bk_camera_bounds(self._handle, ctypes.byref(out))) else None

    @bounds.setter
    def bounds(self, r):
        b = None if r is None else ctypes.byref(_aabb(r, "bounds"))
        _check(_L.bk_camera_set_bounds(self._handle, b))

    @property
    def pixel_snap(self):
        """Whether the drawing origin is rounded to whole pixels (default True), without showing anything outside
        the bounds. Keeps scrolling pixel art crisp."""
        return bool(_check(_L.bk_camera_pixel_snap(self._handle)))

    @pixel_snap.setter
    def pixel_snap(self, on):
        if not isinstance(on, bool):
            raise TypeError("pixel_snap must be a bool")
        _check(_L.bk_camera_set_pixel_snap(self._handle, int(on)))

    @property
    def origin(self):
        """The screen point world (0, 0) lands on now (shake included, rounded when snapping)."""
        return self._get_v(_L.bk_camera_origin)

    def world_to_screen(self, p):
        """The screen point where world point `p` shows."""
        out = _V()
        _check(_L.bk_camera_world_to_screen(self._handle, _vec(p), ctypes.byref(out)))
        return _tup(out)

    def screen_to_world(self, s):
        """The world point shown at screen point `s` (for example, under the mouse)."""
        out = _V()
        _check(_L.bk_camera_screen_to_world(self._handle, _vec(s, "screen point"), ctypes.byref(out)))
        return _tup(out)

    @property
    def visible_world(self):
        """The world rectangle (a `collide.Rect`) the viewport shows now, shake included: draw only what overlaps
        it."""
        out = _CAabb()
        _check(_L.bk_camera_visible_world(self._handle, ctypes.byref(out)))
        return _rect_out(out)

    def world_rect_to_screen(self, rect):
        """The screen rectangle (x, y, width, height, ints) covering world rectangle `rect`, each edge rounded to
        the nearest pixel on its own: world rectangles sharing an edge get screen rectangles sharing an edge at any
        zoom, so things drawn into them leave no gaps or overlaps."""
        out = _CRect()
        _check(_L.bk_camera_world_rect_to_screen(self._handle, _aabb(rect), ctypes.byref(out)))
        return (out.x, out.y, out.w, out.h)

    def place(self, image, pos, *, area=None, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None,
              blend=None):
        """How to draw `image` (a Surface, a gpu.Image or a (width, height) pair) placed at world point `pos`, with
        the same keywords as `Surface.blit`: returns ``(dest, options)`` for ``target.blit(image, dest, **options)``
        (the pivot lands on `pos`; the scale is multiplied by the zoom), or None when none of it can show in the
        viewport (or `area` misses the image), so it can be skipped. Clip the target to `viewport` too."""
        size = _image_size(image)
        _, _, o = _blit_args(size, (0, 0), area, scale, angle, flip, pivot, alpha, tint, blend)
        x, y, po = c_float(), c_float(), _CBlitOptions()
        shown = _check(_L.bk_camera_place(self._handle, size[0], size[1], _vec(pos, "pos"), ctypes.byref(o),
                                          ctypes.byref(x), ctypes.byref(y), ctypes.byref(po)))
        if not shown:
            return None
        opts = {
            "scale": (po.scale_x, po.scale_y),
            "angle": po.angle,
            "flip": (bool(po.flags & _BLIT_FLIP_X), bool(po.flags & _BLIT_FLIP_Y)),
            "pivot": (po.pivot_x, po.pivot_y),
            "alpha": po.alpha,
        }
        if po.flags & _BLIT_TINT:
            opts["tint"] = ((po.tint >> 24) & 255, (po.tint >> 16) & 255, (po.tint >> 8) & 255, po.tint & 255)
        if po.blend:
            opts["blend"] = "add"
        if po.flags & _BLIT_AREA:
            opts["area"] = (po.area_x, po.area_y, po.area_w, po.area_h)
        return (x.value, y.value), opts

    @property
    def target(self):
        """The world point the camera follows, or None."""
        out = _V()
        return _tup(out) if _check(_L.bk_camera_target(self._handle, ctypes.byref(out))) else None

    def follow(self, target):
        """Follow world point `target` from the next `update` on. Call it again whenever the target moves."""
        _check(_L.bk_camera_follow(self._handle, _vec(target, "target")))

    def unfollow(self):
        """Stop following (the camera stays where it is)."""
        _check(_L.bk_camera_unfollow(self._handle))

    @property
    def dead_zone(self):
        """The dead zone's (width, height) in world units, not negative: a rectangle around the centre the target
        can move in without the camera moving. Default (0, 0)."""
        return self._get_v(_L.bk_camera_dead_zone)

    @dead_zone.setter
    def dead_zone(self, size):
        _check(_L.bk_camera_set_dead_zone(self._handle, _vec(size, "dead_zone")))

    @property
    def follow_speed(self):
        """How fast the camera catches up (not negative): each `update` moves it ``follow_speed * dt`` of the way
        (at most all of it) toward keeping the target inside the dead zone, never overshooting. 0 (the default)
        catches up at once."""
        return self._get_f(_L.bk_camera_follow_speed)

    @follow_speed.setter
    def follow_speed(self, speed):
        _check(_L.bk_camera_set_follow_speed(self._handle, _num(speed, "follow_speed")))

    def shake(self, amplitude, duration, frequency=20.0):
        """Shake by up to `amplitude` pixels for `duration` seconds at `frequency` wobbles per second (all not
        negative), fading with the square of the time left. A shake weaker than the one running now is ignored."""
        _check(_L.bk_camera_shake(self._handle, _num(amplitude, "amplitude"), _num(duration, "duration"),
                                  _num(frequency, "frequency")))

    def stop_shake(self):
        """Stop shaking at once."""
        _check(_L.bk_camera_stop_shake(self._handle))

    @property
    def is_shaking(self):
        """True while a shake is running."""
        return bool(_check(_L.bk_camera_is_shaking(self._handle)))

    @property
    def shake_seed(self):
        """The shake's seed (an int 0 to 2**32 - 1, default 0): the same seed and the same calls give the same
        shake."""
        out = c_uint32()
        _check(_L.bk_camera_shake_seed(self._handle, ctypes.byref(out)))
        return out.value

    @shake_seed.setter
    def shake_seed(self, seed):
        if isinstance(seed, bool) or not isinstance(seed, int) or not 0 <= seed < 2**32:
            raise ValueError("shake_seed must be an int 0 to 2**32 - 1")
        _check(_L.bk_camera_set_shake_seed(self._handle, seed))

    @property
    def shake_offset(self):
        """The shake's screen offset now, in pixels (not rounded)."""
        return self._get_v(_L.bk_camera_shake_offset)

    def update(self, dt):
        """Move time on by `dt` seconds: follow the target and run the shake. A negative or non-finite `dt` does
        nothing."""
        _check(_L.bk_camera_update(self._handle, _num(dt, "dt")))

    def parallax(self, fx, fy, into=None):
        """A camera for a parallax layer that scrolls `fx` times as fast as this one across and `fy` times as fast
        down: 0 stays put (a sky), between 0 and 1 is behind (distant hills), 1 is this camera, above 1 is in front.
        It looks at this camera's centre (after its bounds) times the factors, so the layers line up at world (0, 0)
        (move a layer with its offset to line it up elsewhere), and keeps the viewport, zoom, pixel snapping and the
        current shake, with no bounds and no target. Draw and place that layer's things through it, and make it again
        each frame after `update`. With both factors 1 and pixel snapping on it draws exactly like this camera.

        Pass a Camera as `into` to fill that one in and get it back instead of making a new camera each frame.
        ``ValueError`` for a factor that is negative or not finite."""
        fx, fy = _num(fx, "fx"), _num(fy, "fy")
        if into is None:
            into = Camera(self.viewport)
        elif not isinstance(into, Camera):
            raise TypeError("into must be a Camera or None")
        _check(_L.bk_camera_parallax(into._handle, self._handle, fx, fy))
        return into

    def __repr__(self):
        if self._h is None:
            return "Camera(closed)"
        return f"Camera(viewport={self.viewport}, center={self.center}, zoom={self.zoom})"


def live_handles():
    """How many native cameras are alive (for finding leaks)."""
    return _L.bk_camera_live_handles()
