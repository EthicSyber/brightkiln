"""Particles: emitters that make, move and fade many small sprites or dots. A thin layer over the C particle API
(``bk_emitter_*``, ``bk_particleset_*``).

    from brightkiln import particles

    sparks = particles.EmitterConfig(rate=0, burst=30, duration=0.05, spread=360, speed=(40, 90),
                                     life=(0.3, 0.6), colors=[(255, 220, 80), (255, 60, 0, 0)])
    effects = particles.ParticleSet(seed=1)
    effects.spawn(sparks, (120, 80))          # fire and forget: removed by itself once its particles die
    ...
    effects.update(1 / 60)                    # every step
    screen.draw_particles(effects, particles.Style(blend="add"), cam)

An `Emitter` makes particles from an `EmitterConfig` while it emits (`start` to `stop`, or for its `duration`);
each particle draws its own values between the config's ``(min, max)`` pairs from the emitter's seeded generator, so
the same seed and the same steps give the same particles, bit for bit, in Rust, C and Python. Particles are drawn
oldest first, so newer ones land on top.

Configs save to and load from particle preset text (`EmitterConfig.to_text`, `EmitterConfig.from_text`,
`EmitterConfig.save`, `EmitterConfig.load`): a ``brightkiln particles 1`` line, then one setting per line, named as
the `EmitterConfig` properties are, in any order (settings left out keep their defaults); ``#`` starts a comment::

    brightkiln particles 1
    shape circle 6          # point, rect W H, circle R, ring R, line LEN
    rate 30
    life 1 2                # MIN MAX, or one number for both
    gravity 0 -20           # X Y
    colors 5a5a5ac8 3c3c3c00  # 1 to 4 stops, RRGGBBAA
    space world             # or local
    collision bounce        # off, die or bounce; then restitution, friction (0 to 1), collision_mask (8 hex digits)

Particles can collide with the shapes of a `collide.SpatialGrid` (feed tiles in with `tiles.TileCollider.sync`)
or the bodies of a `collide.World`: set `EmitterConfig.collision` to ``"die"`` or ``"bounce"`` and pass the grid or
world to `Emitter.update` / `ParticleSet.update`. Each particle's move is cast as a segment, so fast particles never
pass through thin walls::

    sparks.collision, sparks.restitution, sparks.friction = "bounce", 0.4, 0.2
    effects.update(1 / 60, level_grid)

Bad text raises `PresetParseError` (a ``ValueError``) with the line number.

Bad input (a NaN, a ``(min, max)`` pair with min above max, a spread over 360, an unknown shape) raises
``ValueError``; a wrong type raises ``TypeError``.
"""
import ctypes
from ctypes import POINTER, Structure, c_char_p, c_float, c_int32, c_size_t, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, Surface, SpriteSheet, _CSpriteSheet, _L, _blend, _last_error, _rgba
from .camera import Camera
from .collide import _V
from .collide import SpatialGrid as _SpatialGrid
from .collide import World as _World

MAX_PARTICLES = 262144
MAX_COLOR_STOPS = 4
MAX_VALUE = 1_000_000.0
MAX_LIFE = 3600.0

_INVALID, _IO = -4, -9
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -7: "not a live handle"}
_P = c_void_p
_LIST = [c_size_t, POINTER(c_size_t)]
_SHAPES = {"point": 0, "rect": 1, "circle": 2, "ring": 3, "line": 4}
_SHAPE_NAMES = {v: k for k, v in _SHAPES.items()}
_SPACES = {"world": 0, "local": 1}
_COLLISIONS = {"off": 0, "die": 1, "bounce": 2}
_COLLISION_NAMES = {v: k for k, v in _COLLISIONS.items()}
_STYLE_SHAPES = {"square": 0, "disc": 1}


class _Range(Structure):
    _fields_ = [("min", c_float), ("max", c_float)]


class _CConfig(Structure):
    """Mirrors BkEmitterConfig."""

    _fields_ = [
        ("shape", c_uint32), ("shape_a", c_float), ("shape_b", c_float), ("rate", c_float), ("burst", c_uint32),
        ("duration", c_float), ("max_particles", c_uint32), ("life", _Range), ("speed", _Range),
        ("direction", c_float), ("spread", c_float), ("gravity", _V), ("drag", c_float), ("size_start", _Range),
        ("size_end", _Range), ("spin", _Range), ("rotation", _Range), ("colors", c_uint32 * 4),
        ("color_count", c_uint32), ("space", c_uint32), ("collision", c_uint32), ("restitution", c_float),
        ("friction", c_float), ("collision_mask", c_uint32),
    ]


class _CParticle(Structure):
    """Mirrors BkParticle."""

    _fields_ = [
        ("pos", _V), ("vel", _V), ("age", c_float), ("life", c_float), ("size", c_float), ("angle", c_float),
        ("color", c_uint32), ("size_start", c_float), ("size_end", c_float), ("spin", c_float),
    ]


class _CStyle(Structure):
    """Mirrors BkParticleStyle."""

    _fields_ = [("shape", c_uint32), ("blend", c_uint32), ("sheet", POINTER(_CSpriteSheet)), ("first", c_uint32),
                ("frames", c_uint32)]


class _CRng(Structure):
    _fields_ = [("state", c_uint32)]


_sig = {
    "bk_rng_init": [POINTER(_CRng), c_uint32],
    "bk_rng_next_u32": [POINTER(_CRng), POINTER(c_uint32)],
    "bk_rng_next_f32": [POINTER(_CRng), POINTER(c_float)],
    "bk_rng_range": [POINTER(_CRng), c_float, c_float, POINTER(c_float)],
    "bk_rng_below": [POINTER(_CRng), c_uint32, POINTER(c_uint32)],
    "bk_rng_chance": [POINTER(_CRng), c_float],
    "bk_emitter_config_init": [POINTER(_CConfig)],
    "bk_emitter_config_validate": [POINTER(_CConfig)],
    "bk_emitter_config_color_at": [POINTER(_CConfig), c_float, POINTER(c_uint32)],
    "bk_emitter_config_to_text": [POINTER(_CConfig), c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_emitter_config_from_text": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CConfig)],
    "bk_emitter_config_load": [c_char_p, c_size_t, POINTER(c_uint32), POINTER(_CConfig)],
    "bk_emitter_config_save": [POINTER(_CConfig), c_char_p, c_size_t],
    "bk_particle_progress": [POINTER(_CParticle), POINTER(c_float)],
    "bk_particle_style_init": [POINTER(_CStyle)],
    "bk_emitter_new": [POINTER(_CConfig), c_uint32, POINTER(_P)],
    "bk_emitter_free": [_P],
    "bk_emitter_clone": [_P, POINTER(_P)],
    "bk_emitter_config": [_P, POINTER(_CConfig)],
    "bk_emitter_set_config": [_P, POINTER(_CConfig)],
    "bk_emitter_position": [_P, POINTER(_V)],
    "bk_emitter_set_position": [_P, _V],
    "bk_emitter_angle": [_P, POINTER(c_float)],
    "bk_emitter_set_angle": [_P, c_float],
    "bk_emitter_rng_state": [_P, POINTER(c_uint32)],
    "bk_emitter_set_rng_state": [_P, c_uint32],
    "bk_emitter_start": [_P],
    "bk_emitter_stop": [_P],
    "bk_emitter_is_emitting": [_P],
    "bk_emitter_is_done": [_P],
    "bk_emitter_burst": [_P, c_uint32],
    "bk_emitter_update": [_P, c_float],
    "bk_emitter_update_grid": [_P, c_float, _P],
    "bk_emitter_update_world": [_P, c_float, _P],
    "bk_emitter_hits": [_P, POINTER(c_uint64)],
    "bk_emitter_particles": [_P, POINTER(_CParticle)] + _LIST,
    "bk_emitter_count": [_P, POINTER(c_size_t)],
    "bk_emitter_dropped": [_P, POINTER(c_uint64)],
    "bk_emitter_clear": [_P],
    "bk_particleset_new": [c_uint32, POINTER(_P)],
    "bk_particleset_free": [_P],
    "bk_particleset_add": [_P, _P, POINTER(c_uint32)],
    "bk_particleset_spawn": [_P, POINTER(_CConfig), _V, POINTER(c_uint32)],
    "bk_particleset_emitter": [_P, c_uint32, POINTER(_P)],
    "bk_particleset_contains": [_P, c_uint32],
    "bk_particleset_is_one_shot": [_P, c_uint32],
    "bk_particleset_remove": [_P, c_uint32, POINTER(_P)],
    "bk_particleset_len": [_P, POINTER(c_size_t)],
    "bk_particleset_ids": [_P, POINTER(c_uint32)] + _LIST,
    "bk_particleset_particles": [_P, POINTER(_CParticle)] + _LIST,
    "bk_particleset_particle_count": [_P, POINTER(c_size_t)],
    "bk_particleset_clear": [_P],
    "bk_particleset_update": [_P, c_float],
    "bk_particleset_update_grid": [_P, c_float, _P],
    "bk_particleset_update_world": [_P, c_float, _P],
    "bk_surface_draw_particles": [_P, POINTER(_CParticle), c_size_t, POINTER(_CStyle), _P, _P],
    "bk_surface_draw_emitter": [_P, _P, POINTER(_CStyle), _P, _P],
    "bk_surface_draw_particleset": [_P, _P, POINTER(_CStyle), _P, _P],
    "bk_gpu_canvas_draw_particles": [_P, POINTER(_CParticle), c_size_t, POINTER(_CStyle), _P, _P],
    "bk_gpu_canvas_draw_emitter": [_P, _P, POINTER(_CStyle), _P, _P],
    "bk_gpu_canvas_draw_particleset": [_P, _P, POINTER(_CStyle), _P, _P],
}
for _n, _a in _sig.items():
    try:
        _fn = getattr(_L, _n)
    except AttributeError:  # bk_gpu_canvas_draw_*: this build has no GPU support
        continue
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_emitter_live_handles", "bk_particleset_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
_emitter_free, _set_free = _L.bk_emitter_free, _L.bk_particleset_free


class PresetParseError(ValueError):
    """Particle preset text that could not be read; `line` is its line number (from 1)."""

    def __init__(self, message, line):
        super().__init__(message)
        self.line = line


def _check(code):
    """A negative code becomes an exception with the library's message (ValueError for an invalid argument, OSError
    for a file that cannot be read or written); 0 and 1 (no / yes) pass."""
    if code == _INVALID:
        raise ValueError(_last_error())
    if code == _IO:
        raise OSError(_last_error())
    if code < 0:
        raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")
    return code


def _num(v, name):
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    v = float(v)
    if v != v or v in (float("inf"), float("-inf")):
        raise ValueError(f"{name} must be finite")
    return v


def _uint(v, name, top=2**32 - 1):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v <= top:
        raise ValueError(f"{name} must be 0 to {top}, not {v}")
    return v


def _vec(p, name):
    try:
        x, y = p
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be an (x, y) pair") from None
    return _V(_num(x, name), _num(y, name))


def _range(v, name):
    """A number (min = max) or a (min, max) pair."""
    if isinstance(v, (int, float)) and not isinstance(v, bool):
        n = _num(v, name)
        return _Range(n, n)
    try:
        lo, hi = v
    except (TypeError, ValueError):
        raise TypeError(f"{name} must be a number or a (min, max) pair") from None
    return _Range(_num(lo, name), _num(hi, name))


def _rgba_tuple(c):
    return ((c >> 24) & 255, (c >> 16) & 255, (c >> 8) & 255, c & 255)


def _seed(seed):
    return _uint(seed, "seed")


class Rng:
    """A seeded random number generator: the same seed gives the same numbers in Rust, C and Python. Copy it (with
    `copy`, or by saving `state`) to replay the same numbers from that point."""

    def __init__(self, seed=0):
        self._c = _CRng()
        _check(_L.bk_rng_init(ctypes.byref(self._c), _seed(seed)))

    @property
    def state(self):
        """Where the generator is now; setting it back replays the numbers from there."""
        return self._c.state

    @state.setter
    def state(self, value):
        self._c.state = _uint(value, "state")

    def copy(self):
        """A separate generator at the same state."""
        r = Rng()
        r._c.state = self._c.state
        return r

    def next_u32(self):
        """The next number, any 32-bit unsigned int."""
        out = c_uint32()
        _check(_L.bk_rng_next_u32(ctypes.byref(self._c), ctypes.byref(out)))
        return out.value

    def next_f32(self):
        """The next number from 0 up to but not including 1, in steps of 2**-24."""
        out = c_float()
        _check(_L.bk_rng_next_f32(ctypes.byref(self._c), ctypes.byref(out)))
        return out.value

    def range(self, a, b):
        """A number from `a` towards `b` (``a + (b - a) * next_f32()``, in float32)."""
        out = c_float()
        _check(_L.bk_rng_range(ctypes.byref(self._c), _num(a, "a"), _num(b, "b"), ctypes.byref(out)))
        return out.value

    def below(self, n):
        """A whole number from 0 up to but not including `n` (0 when `n` is 0)."""
        out = c_uint32()
        _check(_L.bk_rng_below(ctypes.byref(self._c), _uint(n, "n"), ctypes.byref(out)))
        return out.value

    def chance(self, p):
        """True with probability `p` (0 never, 1 always)."""
        if isinstance(p, bool) or not isinstance(p, (int, float)) or p != p:
            raise ValueError("p must be a number (not NaN)")
        return bool(_check(_L.bk_rng_chance(ctypes.byref(self._c), float(p))))

    def __repr__(self):
        return f"Rng(state={self._c.state})"


def _pair_prop(field, doc):
    def get(self):
        r = getattr(self._c, field)
        return (r.min, r.max)

    def put(self, v):
        setattr(self._c, field, _range(v, field))

    return property(get, put, doc=doc)


def _num_prop(field, doc):
    def get(self):
        return getattr(self._c, field)

    def put(self, v):
        setattr(self._c, field, _num(v, field))

    return property(get, put, doc=doc)


def _uint_prop(field, doc):
    def get(self):
        return getattr(self._c, field)

    def put(self, v):
        setattr(self._c, field, _uint(v, field))

    return property(get, put, doc=doc)


class EmitterConfig:
    """How an emitter makes particles. Keywords set any of the properties; the rest keep their defaults (10 white
    4-unit particles a second from a point, going up at 50 units a second for 1 second, at most 256). Pairs are
    ``(min, max)`` (a single number means min = max): each particle draws its own value between them. Setting a
    property checks its type; `validate` (and every use) checks the limits and raises ``ValueError``."""

    def __init__(self, **settings):
        self._c = _CConfig()
        _check(_L.bk_emitter_config_init(ctypes.byref(self._c)))
        for name, value in settings.items():
            if not isinstance(getattr(type(self), name, None), property):
                raise TypeError(f"EmitterConfig has no setting {name!r}")
            setattr(self, name, value)

    @classmethod
    def _from_c(cls, c):
        self = cls.__new__(cls)
        self._c = c
        return self

    @property
    def shape(self):
        """Where particles appear, around the emitter and turned by its angle: ``("point",)``,
        ``("rect", width, height)`` (anywhere inside, centred on the emitter), ``("circle", radius)`` (anywhere inside),
        ``("ring", radius)`` (on the edge) or ``("line", length)`` (along the emitter's angle). Set it to one of those
        or to ``"point"``."""
        kind = _SHAPE_NAMES.get(self._c.shape, "point")
        if kind == "point":
            return ("point",)
        if kind == "rect":
            return ("rect", self._c.shape_a, self._c.shape_b)
        return (kind, self._c.shape_a)

    @shape.setter
    def shape(self, v):
        parts = (v,) if isinstance(v, str) else tuple(v)
        if not parts or parts[0] not in _SHAPES:
            raise ValueError(f"shape must start with one of {sorted(_SHAPES)}, got {v!r}")
        need = {"point": 0, "rect": 2}.get(parts[0], 1)
        if len(parts) != need + 1:
            raise ValueError(f"a {parts[0]!r} shape takes {need} size(s), got {len(parts) - 1}")
        sizes = [_num(x, "shape") for x in parts[1:]] + [0.0, 0.0]
        self._c.shape, self._c.shape_a, self._c.shape_b = _SHAPES[parts[0]], sizes[0], sizes[1]

    rate = _num_prop("rate", "Particles per second while emitting, 0 to `MAX_VALUE` (fractions carry over).")
    burst = _uint_prop("burst", "Particles made at once by `Emitter.start`, 0 to `MAX_PARTICLES`.")
    duration = _num_prop("duration", "Seconds of emission after `Emitter.start`, then it stops by itself; 0 emits "
                                     "until `Emitter.stop`. Up to `MAX_LIFE`.")
    max_particles = _uint_prop("max_particles", "The most live particles, 1 to `MAX_PARTICLES`; new ones beyond it "
                                                "are dropped (and counted by `Emitter.dropped`).")
    life = _pair_prop("life", "Seconds each particle lives, above 0 and up to `MAX_LIFE`.")
    speed = _pair_prop("speed", "Starting speed in units per second.")
    direction = _num_prop("direction", "The middle of the directions particles leave in, degrees clockwise from "
                                       "right (270 is up), added to the emitter's angle.")
    spread = _num_prop("spread", "How wide the cone of directions is, 0 to 360 degrees (360 is every way).")
    drag = _num_prop("drag", "How fast particles slow down: each step multiplies speed by ``1 - drag * dt``.")
    size_start = _pair_prop("size_start", "Size at birth: a square's side, a disc's diameter, or a sprite's width.")
    size_end = _pair_prop("size_end", "Size at the end of life; it changes in a straight line from `size_start`.")
    spin = _pair_prop("spin", "Turning speed in degrees per second, clockwise.")
    rotation = _pair_prop("rotation", "Starting rotation in degrees.")

    @property
    def gravity(self):
        """Acceleration in units per second per second, an (x, y) pair (y positive pulls down)."""
        return (self._c.gravity.x, self._c.gravity.y)

    @gravity.setter
    def gravity(self, v):
        self._c.gravity = _vec(v, "gravity")

    @property
    def colors(self):
        """The colour stops, (r, g, b, a) tuples spread evenly over a particle's life (the first at birth, the last at
        death) and blended between, alpha included. Set it to 1 to `MAX_COLOR_STOPS` colours, or one colour."""
        return tuple(_rgba_tuple(self._c.colors[i]) for i in range(min(self._c.color_count, MAX_COLOR_STOPS)))

    @colors.setter
    def colors(self, v):
        if isinstance(v, (tuple, list)) and v and isinstance(v[0], int) and not isinstance(v[0], bool):
            v = [v]  # one colour
        try:
            cs = [_rgba(c) for c in v]
        except TypeError:
            raise TypeError("colors must be a colour or a list of colours") from None
        if not 1 <= len(cs) <= MAX_COLOR_STOPS:
            raise ValueError(f"colors needs 1 to {MAX_COLOR_STOPS} colours, got {len(cs)}")
        for i in range(MAX_COLOR_STOPS):
            self._c.colors[i] = cs[min(i, len(cs) - 1)]
        self._c.color_count = len(cs)

    @property
    def space(self):
        """``"world"`` (live particles stay put when the emitter moves: a trail) or ``"local"`` (they move with it:
        a carried torch)."""
        return "local" if self._c.space == 1 else "world"

    @space.setter
    def space(self, v):
        if v not in _SPACES:
            raise ValueError(f"space must be 'world' or 'local', got {v!r}")
        self._c.space = _SPACES[v]

    @property
    def collision(self):
        """What particles do when they meet a shape in `Emitter.update` with a grid or world: ``"off"`` (pass through,
        the default), ``"die"`` (removed where they hit) or ``"bounce"``. A particle is a point, and its move each
        step is cast as a segment, so it never passes through a wall however fast it goes. One whose move starts
        inside a shape dies with ``"die"`` and moves freely for that step with ``"bounce"`` (so it can get out)."""
        return _COLLISION_NAMES.get(self._c.collision, "off")

    @collision.setter
    def collision(self, v):
        if v not in _COLLISIONS:
            raise ValueError(f"collision must be 'off', 'die' or 'bounce', got {v!r}")
        self._c.collision = _COLLISIONS[v]

    restitution = _num_prop("restitution", "With ``collision=\"bounce\"``: how much of the speed into a surface comes "
                                           "back out of it, 0 (none: it slides along) to 1 (all). 0.5 by default.")
    friction = _num_prop("friction", "With ``collision=\"bounce\"``: how much of the speed along a surface each "
                                     "bounce takes away, 0 (none, the default) to 1 (all).")
    collision_mask = _uint_prop("collision_mask", "Which layers particles collide with: a shape is hit only when its "
                                                  "layer shares a bit with this mask. 0xFFFFFFFF (every layer) by "
                                                  "default; 0 collides with nothing.")

    def validate(self):
        """Check every limit; ``ValueError`` naming the problem if one fails."""
        _check(_L.bk_emitter_config_validate(ctypes.byref(self._c)))

    def color_at(self, t):
        """The colour (r, g, b, a) at `t` of the way through a life (0 at birth, 1 at death; clamped)."""
        out = c_uint32()
        _check(_L.bk_emitter_config_color_at(ctypes.byref(self._c), _num(t, "t"), ctypes.byref(out)))
        return _rgba_tuple(out.value)

    def copy(self):
        """A separate config with the same settings."""
        return EmitterConfig._from_c(_CConfig.from_buffer_copy(self._c))

    @classmethod
    def from_text(cls, text):
        """A config read from particle preset text (see the module notes). `PresetParseError` if the text is
        wrong."""
        if not isinstance(text, str):
            raise TypeError("text must be a str")
        b = text.encode("utf-8")
        return cls._read(_L.bk_emitter_config_from_text, b, len(b))

    @classmethod
    def load(cls, path):
        """A config read from the particle preset file at `path`. ``OSError`` if it cannot be read,
        `PresetParseError` if the text is wrong."""
        b = _path_arg(path)
        return cls._read(_L.bk_emitter_config_load, b, len(b))

    @classmethod
    def _read(cls, fn, *args):
        c, at = _CConfig(), c_uint32()
        code = fn(*args, ctypes.byref(at), ctypes.byref(c))
        if code == _INVALID and at.value:
            raise PresetParseError(_last_error(), at.value)
        _check(code)
        return cls._from_c(c)

    def to_text(self):
        """The config as particle preset text (see the module notes): every setting, one per line, with numbers
        that read back exactly. ``ValueError`` if the config is not valid."""
        n = c_size_t()
        _check(_L.bk_emitter_config_to_text(ctypes.byref(self._c), None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_emitter_config_to_text(ctypes.byref(self._c), buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def save(self, path):
        """Write the config as particle preset text to the file at `path`. ``ValueError`` if the config is not valid,
        ``OSError`` if the file cannot be written."""
        b = _path_arg(path)
        _check(_L.bk_emitter_config_save(ctypes.byref(self._c), b, len(b)))

    def __eq__(self, other):
        return isinstance(other, EmitterConfig) and bytes(self._c) == bytes(other._c)

    def __repr__(self):
        return (f"EmitterConfig(shape={self.shape}, rate={self.rate}, burst={self.burst}, life={self.life}, "
                f"speed={self.speed}, colors={self.colors})")


def _update(plain, grid_fn, world_fn, handle, dt, collide):
    dt = _num(dt, "dt")
    if collide is None:
        _check(plain(handle, dt))
    elif isinstance(collide, _SpatialGrid):
        _check(grid_fn(handle, dt, collide._handle))
    elif isinstance(collide, _World):
        _check(world_fn(handle, dt, collide._handle))
    else:
        raise TypeError("collide must be a collide.SpatialGrid, a collide.World or None")


def _path_arg(path):
    if hasattr(path, "__fspath__"):
        path = path.__fspath__()
    if isinstance(path, bytes):
        return path
    if not isinstance(path, str):
        raise TypeError("path must be a str, bytes or path-like object")
    return path.encode("utf-8")


def _config_arg(config):
    if config is None:
        return EmitterConfig()
    if not isinstance(config, EmitterConfig):
        raise TypeError("config must be a particles.EmitterConfig")
    return config


class Particle:
    """One live particle, as `Emitter.particles` reads it out (a snapshot; it does not change as the emitter
    updates). Make your own (keywords for any property) to draw particles you move yourself."""

    __slots__ = ("_c",)

    def __init__(self, pos=(0, 0), vel=(0, 0), age=0.0, life=1.0, size=1.0, angle=0.0, color=(255, 255, 255),
                 size_start=None, size_end=None, spin=0.0):
        size = _num(size, "size")
        self._c = _CParticle(_vec(pos, "pos"), _vec(vel, "vel"), _num(age, "age"), _num(life, "life"), size,
                             _num(angle, "angle"), _rgba(color),
                             size if size_start is None else _num(size_start, "size_start"),
                             size if size_end is None else _num(size_end, "size_end"), _num(spin, "spin"))

    @classmethod
    def _from_c(cls, c):
        self = cls.__new__(cls)
        self._c = c
        return self

    @property
    def pos(self):
        """Where it is, (x, y) in world coordinates."""
        return (self._c.pos.x, self._c.pos.y)

    @property
    def vel(self):
        """Its velocity (x, y) in units per second."""
        return (self._c.vel.x, self._c.vel.y)

    @property
    def age(self):
        """Seconds since it was born."""
        return self._c.age

    @property
    def life(self):
        """Seconds it lives in all; it is removed once `age` reaches this."""
        return self._c.life

    @property
    def size(self):
        """Its size now."""
        return self._c.size

    @property
    def angle(self):
        """Its rotation now, degrees clockwise, from 0 up to 360."""
        return self._c.angle

    @property
    def color(self):
        """Its colour now, (r, g, b, a)."""
        return _rgba_tuple(self._c.color)

    @property
    def size_start(self):
        """Its size at birth."""
        return self._c.size_start

    @property
    def size_end(self):
        """Its size at death."""
        return self._c.size_end

    @property
    def spin(self):
        """Its turning speed, degrees per second."""
        return self._c.spin

    @property
    def progress(self):
        """How far through its life it is: ``age / life``, from 0 up to 1."""
        out = c_float()
        _check(_L.bk_particle_progress(ctypes.byref(self._c), ctypes.byref(out)))
        return out.value

    def __eq__(self, other):
        return isinstance(other, Particle) and bytes(self._c) == bytes(other._c)

    def __repr__(self):
        return f"Particle(pos={self.pos}, age={self.age:g}, life={self.life:g}, size={self.size:g})"


def _read_list(fn, handle, count):
    """A (array, cap, count) list of particles."""
    n = count()
    while True:
        arr = (_CParticle * max(n, 1))()
        got = c_size_t()
        _check(fn(handle, arr, n, ctypes.byref(got)))
        if got.value <= n:
            return [Particle._from_c(arr[i]) for i in range(got.value)]
        n = got.value


class Emitter:
    """An emitter of particles: a stopped emitter at (0, 0) with angle 0, made from `config` (an `EmitterConfig`;
    the default one if None), drawing its randomness from `seed`. Call `start` to begin and `update` every step.
    ``ParticleSet.get`` also gives `Emitter` objects that refer to an emitter inside a set."""

    def __init__(self, config=None, seed=0):
        config = _config_arg(config)
        out = _P()
        _check(_L.bk_emitter_new(ctypes.byref(config._c), _seed(seed), ctypes.byref(out)))
        self._h = out.value

    @classmethod
    def _adopt(cls, handle, owner=None):
        self = cls.__new__(cls)
        self._h, self._owner = handle, owner
        return self

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the emitter is closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError); for an emitter from ``ParticleSet.get``,
        only this reference (the emitter stays in its set). Closing twice is harmless."""
        h, self._h = getattr(self, "_h", None), None
        if h is not None:
            _check(_emitter_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    def copy(self):
        """A new, separate emitter that is a copy of this one (particles, state and randomness included)."""
        out = _P()
        _check(_L.bk_emitter_clone(self._handle, ctypes.byref(out)))
        return Emitter._adopt(out.value)

    @property
    def config(self):
        """A copy of the config. Setting it changes the config: live particles keep the values they were born with
        but take the new gravity, drag and colours; if `max_particles` shrinks, the oldest particles go."""
        c = _CConfig()
        _check(_L.bk_emitter_config(self._handle, ctypes.byref(c)))
        return EmitterConfig._from_c(c)

    @config.setter
    def config(self, config):
        if not isinstance(config, EmitterConfig):
            raise TypeError("config must be a particles.EmitterConfig")
        _check(_L.bk_emitter_set_config(self._handle, ctypes.byref(config._c)))

    @property
    def position(self):
        """Where new particles appear, (x, y). Setting it moves the emitter (and its live particles, with
        ``space="local"``)."""
        out = _V()
        _check(_L.bk_emitter_position(self._handle, ctypes.byref(out)))
        return (out.x, out.y)

    @position.setter
    def position(self, p):
        _check(_L.bk_emitter_set_position(self._handle, _vec(p, "position")))

    @property
    def angle(self):
        """The emitter's angle, degrees clockwise: it turns the spawn shape and the direction of new particles."""
        out = c_float()
        _check(_L.bk_emitter_angle(self._handle, ctypes.byref(out)))
        return out.value

    @angle.setter
    def angle(self, degrees):
        _check(_L.bk_emitter_set_angle(self._handle, _num(degrees, "angle")))

    @property
    def rng_state(self):
        """The generator's state; setting it back replays the same randomness (or reseeds with any number)."""
        out = c_uint32()
        _check(_L.bk_emitter_rng_state(self._handle, ctypes.byref(out)))
        return out.value

    @rng_state.setter
    def rng_state(self, state):
        _check(_L.bk_emitter_set_rng_state(self._handle, _uint(state, "rng_state")))

    def start(self):
        """Begin emitting (again): make `burst` particles now, then `rate` a second for `duration` seconds (or until
        `stop` when it is 0). Live particles stay."""
        _check(_L.bk_emitter_start(self._handle))

    def stop(self):
        """Stop making new particles; live ones play out."""
        _check(_L.bk_emitter_stop(self._handle))

    def is_emitting(self):
        """Whether it is making particles (between `start` and `stop` or the end of `duration`)."""
        return bool(_check(_L.bk_emitter_is_emitting(self._handle)))

    def is_done(self):
        """Whether it is stopped with no particles left: a one-shot effect has finished."""
        return bool(_check(_L.bk_emitter_is_done(self._handle)))

    def burst(self, n):
        """Make `n` particles now (whether or not it is emitting); those that do not fit are dropped."""
        _check(_L.bk_emitter_burst(self._handle, _uint(n, "n")))

    def update(self, dt, collide=None):
        """Let `dt` seconds pass: move, age and remove particles, then make new ones. Times of 0 or less are
        ignored. With `collide` (a `collide.SpatialGrid` or a `collide.World`), particles die on or bounce off its
        shapes as `EmitterConfig.collision` says."""
        _update(_L.bk_emitter_update, _L.bk_emitter_update_grid, _L.bk_emitter_update_world, self._handle, dt, collide)

    def hits(self):
        """How many times the emitter's particles have hit a shape (bounces and deaths) since it was made."""
        out = c_uint64()
        _check(_L.bk_emitter_hits(self._handle, ctypes.byref(out)))
        return out.value

    def particles(self):
        """The live particles (a list of `Particle`), oldest first: the order to draw them in."""
        h = self._handle
        return _read_list(_L.bk_emitter_particles, h, self.count)

    def count(self):
        """How many particles are live."""
        out = c_size_t()
        _check(_L.bk_emitter_count(self._handle, ctypes.byref(out)))
        return out.value

    def dropped(self):
        """How many particles were not made because `max_particles` were live, since the emitter was made."""
        out = c_uint64()
        _check(_L.bk_emitter_dropped(self._handle, ctypes.byref(out)))
        return out.value

    def clear(self):
        """Remove every live particle (emission carries on if it was on)."""
        _check(_L.bk_emitter_clear(self._handle))

    def __len__(self):
        return self.count()

    def __repr__(self):
        if self._h is None:
            return "Emitter(closed)"
        try:
            return f"Emitter(position={self.position}, {self.count()} particles)"
        except ValueError:
            return "Emitter(no longer in its set)"


class ParticleSet:
    """A set of emitters updated and drawn together, each with an id (from 1, never reused). Emitters made with
    `spawn` take seeds drawn from `seed` and remove themselves once done."""

    def __init__(self, seed=0):
        out = _P()
        _check(_L.bk_particleset_new(_seed(seed), ctypes.byref(out)))
        self._h = out.value

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError("the particle set is closed")
        return self._h

    def close(self):
        """Free the native object now, emitters and all (later uses raise BrightkilnError). Closing twice is
        harmless."""
        h, self._h = getattr(self, "_h", None), None
        if h is not None:
            _check(_set_free(h))

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        try:
            self.close()
        except Exception:  # noqa: BLE001 (nothing to do about it at exit)
            pass

    def add(self, emitter):
        """Add a copy of `emitter` (yours stays separate and unchanged); it stays until `remove`. Returns its id."""
        if not isinstance(emitter, Emitter):
            raise TypeError("add needs a particles.Emitter")
        out = c_uint32()
        _check(_L.bk_particleset_add(self._handle, emitter._handle, ctypes.byref(out)))
        return out.value

    def spawn(self, config, pos):
        """Make an emitter from `config` at `pos` (seeded from the set), start it, and remove it by itself once it is
        done. Give it a `duration` (or stop it) or it never finishes. Returns its id."""
        config = _config_arg(config)
        out = c_uint32()
        _check(_L.bk_particleset_spawn(self._handle, ctypes.byref(config._c), _vec(pos, "pos"), ctypes.byref(out)))
        return out.value

    def get(self, id):  # noqa: A002
        """The emitter with this id as an `Emitter` that refers to it in the set (move it, stop it, read its
        particles), or None. Once it leaves the set, using it raises ``ValueError``."""
        out = _P()
        if not _check(_L.bk_particleset_emitter(self._handle, _uint(id, "id"), ctypes.byref(out))):
            return None
        return Emitter._adopt(out.value, self)

    def __contains__(self, id):  # noqa: A002
        return isinstance(id, int) and 0 <= id < 2**32 and bool(_check(_L.bk_particleset_contains(self._handle, id)))

    def is_one_shot(self, id):  # noqa: A002
        """Whether the emitter was made by `spawn` and so removes itself when done (False for no such id)."""
        return bool(_check(_L.bk_particleset_is_one_shot(self._handle, _uint(id, "id"))))

    def remove(self, id):  # noqa: A002
        """Take the emitter with this id out, particles and all, and return it as a separate `Emitter`; None if there
        is no such id."""
        out = _P()
        if not _check(_L.bk_particleset_remove(self._handle, _uint(id, "id"), ctypes.byref(out))):
            return None
        return Emitter._adopt(out.value)

    def __len__(self):
        out = c_size_t()
        _check(_L.bk_particleset_len(self._handle, ctypes.byref(out)))
        return out.value

    def ids(self):
        """The emitters' ids, lowest first (a list)."""
        n = len(self)
        arr, got = (c_uint32 * max(n, 1))(), c_size_t()
        _check(_L.bk_particleset_ids(self._handle, arr, n, ctypes.byref(got)))
        return list(arr[: min(n, got.value)])

    def particles(self):
        """Every live particle (a list of `Particle`): emitters lowest id first, each oldest first (the order to draw
        them in)."""
        h = self._handle
        return _read_list(_L.bk_particleset_particles, h, self.particle_count)

    def particle_count(self):
        """Live particles over all emitters."""
        out = c_size_t()
        _check(_L.bk_particleset_particle_count(self._handle, ctypes.byref(out)))
        return out.value

    def clear(self):
        """Remove every emitter. Ids are still never reused."""
        _check(_L.bk_particleset_clear(self._handle))

    def update(self, dt, collide=None):
        """Update every emitter (lowest id first), then remove one-shot emitters that are done. With `collide` (a
        `collide.SpatialGrid` or a `collide.World`), particles collide with it as their configs say (see
        `Emitter.update`)."""
        _update(_L.bk_particleset_update, _L.bk_particleset_update_grid, _L.bk_particleset_update_world, self._handle,
                dt, collide)

    def __repr__(self):
        if self._h is None:
            return "ParticleSet(closed)"
        return f"ParticleSet({len(self)} emitters, {self.particle_count()} particles)"


class Style:
    """How `Surface.draw_particles` and ``gpu.Canvas.draw_particles`` draw particles. Without an `image`, each is a
    solid `shape` (``"square"`` or ``"disc"``, `size` pixels across) in its colour; with one (a Surface for surfaces,
    a gpu.Image for GPU canvases) it is the image, or frames ``first .. first + frames`` of `sheet` played once over
    its life, scaled to `size` wide, turned by its angle about its centre and tinted by its colour. `blend` is
    ``"alpha"`` (see-through) or ``"add"`` (glowing: colour times alpha added to what is there)."""

    def __init__(self, shape="square", blend="alpha", image=None, sheet=None, first=0, frames=1):
        if shape not in _STYLE_SHAPES:
            raise ValueError(f"shape must be 'square' or 'disc', got {shape!r}")
        _blend(blend)
        if image is not None and not isinstance(image, Surface):
            from . import gpu

            if not isinstance(image, gpu.Image):
                raise TypeError("a particle image must be a Surface or a gpu.Image")
        if sheet is not None and not isinstance(sheet, SpriteSheet):
            raise TypeError("sheet must be a SpriteSheet")
        if sheet is not None and image is None:
            raise ValueError("a sheet needs an image to cut frames from")
        self._shape, self._blend, self._image, self._sheet = shape, blend, image, sheet
        self._first, self._frames = _uint(first, "first"), _uint(frames, "frames")

    @property
    def shape(self):
        """``"square"`` or ``"disc"``: the shape of solid particles."""
        return self._shape

    @property
    def blend(self):
        """``"alpha"`` or ``"add"``."""
        return self._blend

    @property
    def image(self):
        """The image each particle is drawn with (a Surface or a gpu.Image), or None for solid shapes."""
        return self._image

    @property
    def sheet(self):
        """The `SpriteSheet` that cuts the image into frames, or None for the whole image."""
        return self._sheet

    @property
    def first(self):
        """The first frame of the sheet to show."""
        return self._first

    @property
    def frames(self):
        """How many frames, from `first`, play once over each particle's life (0 counts as 1)."""
        return self._frames

    def _c(self):
        sheet = ctypes.pointer(self._sheet._c) if self._sheet is not None else None
        return _CStyle(_STYLE_SHAPES[self._shape], _blend(self._blend), sheet, self._first, self._frames)

    def __repr__(self):
        what = f"image={type(self._image).__name__}" if self._image is not None else f"shape={self._shape!r}"
        return f"Style({what}, blend={self._blend!r})"


def _draw(target, source, style, camera):
    """Draw for Surface.draw_particles and gpu.Canvas.draw_particles."""
    style = Style() if style is None else style
    if not isinstance(style, Style):
        raise TypeError("style must be a particles.Style")
    if camera is not None and not isinstance(camera, Camera):
        raise TypeError("camera must be a camera.Camera or None")
    cam = camera._handle if camera is not None else None
    cs = style._c()
    if isinstance(target, Surface):
        image = style.image
        if image is not None and not isinstance(image, Surface):
            raise TypeError("drawing on a Surface needs a style whose image is a Surface")
        if image is not None and image._handle == target._handle:
            raise ValueError("a surface cannot draw particles of itself; use copy() first")
        fns = (_L.bk_surface_draw_particles, _L.bk_surface_draw_emitter, _L.bk_surface_draw_particleset)
    else:
        from . import gpu

        image = style.image
        if image is not None and not isinstance(image, gpu.Image):
            raise TypeError("drawing on a gpu.Canvas needs a style whose image is a gpu.Image")
        fns = (_L.bk_gpu_canvas_draw_particles, _L.bk_gpu_canvas_draw_emitter, _L.bk_gpu_canvas_draw_particleset)
    img = image._handle if image is not None else None
    try:
        if isinstance(source, Emitter):
            _check(fns[1](target._handle, source._handle, ctypes.byref(cs), img, cam))
        elif isinstance(source, ParticleSet):
            _check(fns[2](target._handle, source._handle, ctypes.byref(cs), img, cam))
        else:
            try:
                items = list(source)
            except TypeError:
                raise TypeError("particles must be an Emitter, a ParticleSet or a list of Particle") from None
            if not all(isinstance(p, Particle) for p in items):
                raise TypeError("particles must be an Emitter, a ParticleSet or a list of Particle")
            arr = (_CParticle * max(len(items), 1))(*(p._c for p in items))
            _check(fns[0](target._handle, arr, len(items), ctypes.byref(cs), img, cam))
    except ValueError as e:
        if "different GPU contexts" in str(e):
            raise BrightkilnError(str(e)) from None
        raise


def live_handles():
    """How many native emitters and particle sets are alive, as (emitters, sets) (for finding leaks)."""
    return (_L.bk_emitter_live_handles(), _L.bk_particleset_live_handles())
