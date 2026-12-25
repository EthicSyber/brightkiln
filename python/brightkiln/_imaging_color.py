"""Colour management: `imaging.Curve`, `imaging.Profile`, `imaging.Transform` and `imaging.profile_header` (the C
API's `bk_img_profile_*`, `bk_img_transform_*` and `bk_img_icc_header`; Rust's `brightkiln::imaging::color`), with
a document's working profile and linear light, a view's display profile and a colour picker's display map patched
onto `Document`, `View` and `ui.Ui`. Imported into `brightkiln.imaging`."""
import base64 as _base64
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_size_t, c_uint8, c_uint16, c_uint32, c_uint64, c_void_p

from . import _L
from . import ui as _ui
from ._imaging_doc import Document, View
from .imaging import Meta, PixelFormat, Raster, _check, _ctl, _fmt, _meta, _out

_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PP = POINTER(c_void_p)

_CURVE_KINDS = ("identity", "gamma", "sampled", "parametric")
_BUILTINS = ("srgb", "linear_srgb", "display_p3")


class _Curve(Structure):
    _fields_ = [("kind", c_uint32), ("para", c_uint32), ("params", c_double * 7), ("samples", POINTER(c_uint16)),
                ("count", c_size_t)]


class _Primaries(Structure):
    _fields_ = [("white", c_double * 2), ("red", c_double * 2), ("green", c_double * 2), ("blue", c_double * 2)]


class _Info(Structure):
    _fields_ = [("major", c_uint8), ("minor", c_uint8), ("grey", c_uint8), ("curves", c_uint8),
                ("matrix", c_double * 9), ("fingerprint", c_uint64)]


class _Header(Structure):
    _fields_ = [("major", c_uint8), ("minor", c_uint8), ("supported", c_uint8), ("reserved", c_uint8),
                ("cls", c_uint8 * 4), ("space", c_uint8 * 4), ("pcs", c_uint8 * 4)]


for _n, _a in {
    "bk_img_profile_parse": [_P, _S, _PP],
    "bk_img_profile_builtin": [_B, _S, _PP],
    "bk_img_profile_rgb": [POINTER(_Primaries), POINTER(_Curve), _B, _S, _PP],
    "bk_img_profile_grey": [POINTER(_Curve), _B, _S, _PP],
    "bk_img_profile_from_meta": [_P, _PP],
    "bk_img_profile_free": [_P],
    "bk_img_profile_icc": [_P, _P, _S, POINTER(c_size_t)],
    "bk_img_profile_name": [_P, _P, _S, POINTER(c_size_t)],
    "bk_img_profile_info": [_P, POINTER(_Info)],
    "bk_img_profile_curve": [_P, _S, POINTER(_Curve), POINTER(c_uint16), _S],
    "bk_img_profile_equal": [_P, _P],
    "bk_img_icc_header": [_P, _S, POINTER(_Header), _P, _S, POINTER(c_size_t)],
    "bk_img_transform_new": [_P, _P, _PP],
    "bk_img_transform_free": [_P],
    "bk_img_transform_is_identity": [_P],
    "bk_img_transform_apply": [_P, _P, _P, _PP],
    "bk_img_transform_apply_pixels": [_P, _P, _P, _S],
    "bk_img_doc_profile": [_P, _PP],
    "bk_img_doc_assign_profile": [_P, _P],
    "bk_img_doc_convert_profile": [_P, _P],
    "bk_img_doc_linear_light": [_P],
    "bk_img_doc_set_linear_light": [_P, c_uint8],
    "bk_img_view_set_display_profile": [_P, _P],
    "bk_img_view_display_profile": [_P, _PP],
    "bk_img_view_display_color": [_P, _P, POINTER(c_uint16), POINTER(c_uint8)],
    "bk_ui_set_color_picker_display": [_P, _U, _P],
    "bk_ui_set_thumbnail_display": [_P, _U, _P],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _bytes(data, what):
    if isinstance(data, (bytes, bytearray, memoryview)):
        return bytes(data)
    raise TypeError(f"{what} must be bytes, not {type(data).__name__}")


def _name_arg(name):
    if not isinstance(name, str):
        raise TypeError(f"a profile's name is a str, not {type(name).__name__}")
    return name.encode("utf-8")


class Curve:
    """A tone curve: how a stored value (0 to 1) maps to linear light. Make one with `Curve.identity()`,
    `Curve.gamma(g)`, `Curve.sampled(samples)` (2 or more values 0 to 65535, spread evenly over 0..1, interpolated
    linearly), `Curve.parametric(function, params)` (an ICC parametric curve: function 1 to 4 and its
    ``g, a, b, c, d, e, f``, unused ones 0) or `Curve.srgb()`. `kind` is ``"identity"``, ``"gamma"``,
    ``"sampled"`` or ``"parametric"``; `params` the gamma (one number) or ``(function, g, a, b, c, d, e, f)``;
    `samples` a tuple (sampled curves only)."""

    __slots__ = ("kind", "params", "samples")

    def __init__(self, kind, params=(), samples=()):
        self.kind, self.params, self.samples = kind, tuple(params), tuple(samples)

    def __eq__(self, other):
        if not isinstance(other, Curve):
            return NotImplemented
        return (self.kind, self.params, self.samples) == (other.kind, other.params, other.samples)

    def __hash__(self):
        return hash((self.kind, self.params, self.samples))

    def __repr__(self):
        return f"Curve({self.kind!r}, params={self.params}, samples={len(self.samples)})"

    @classmethod
    def identity(cls):
        """y = x."""
        return cls("identity", (), ())

    @classmethod
    def gamma(cls, g):
        """y = x^g (g above 0)."""
        return cls("gamma", (float(g),), ())

    @classmethod
    def sampled(cls, samples):
        """Samples 0 to 65535 spread evenly over 0..1 (at least 2)."""
        return cls("sampled", (), tuple(int(v) for v in samples))

    @classmethod
    def parametric(cls, function, params):
        """An ICC parametric curve: `function` 1 to 4 and up to 7 parameters ``g, a, b, c, d, e, f``."""
        p = [float(v) for v in params]
        if len(p) > 7:
            raise ValueError("a parametric curve has at most 7 parameters")
        return cls("parametric", (int(function),) + tuple(p + [0.0] * (7 - len(p))), ())

    @classmethod
    def srgb(cls):
        """sRGB's curve as an ICC profile holds it (parametric function 3, each parameter in 16.16 fixed point)."""
        return Profile.srgb().curves[0]

    def _c(self):
        c = _Curve()
        if self.kind not in _CURVE_KINDS:
            raise ValueError(f"a curve's kind is one of {', '.join(_CURVE_KINDS)}, not {self.kind!r}")
        c.kind = _CURVE_KINDS.index(self.kind)
        keep = None
        if self.kind == "gamma":
            c.params[0] = self.params[0]
        elif self.kind == "parametric":
            c.para = self.params[0]
            for i, v in enumerate(self.params[1:8]):
                c.params[i] = v
        elif self.kind == "sampled":
            keep = (c_uint16 * max(len(self.samples), 1))(*self.samples)
            c.samples = ctypes.cast(keep, POINTER(c_uint16))
            c.count = len(self.samples)
        return c, keep


class Profile:
    """An ICC colour profile brightkiln can apply: RGB matrix/TRC or grey TRC, version 2 or 4. `Profile(data)` (or
    `Profile.parse(data)`) reads one's bytes (other kinds fail: check them first with `profile_header`);
    `Profile.srgb()`, `linear_srgb()` and `display_p3()` are built in; `Profile.rgb(primaries, curve, name)` and
    `Profile.grey(curve, name)` build one (written as an ICC version 4 profile and read back); `Profile.from_meta(meta)`
    finds an image's (or None). Two profiles are equal when they map colours the same way, whatever their names.
    `icc` gives the bytes to embed; a Profile may be given wherever an option takes a profile."""

    def __init__(self, data):
        b = _bytes(data, "a profile's data")
        h = c_void_p()
        _check(_L.bk_img_profile_parse(b, len(b), ctypes.byref(h)))
        self._h = h.value

    @classmethod
    def _adopt(cls, handle):
        self = object.__new__(cls)
        self._h = handle
        return self

    def __del__(self, _free=_L.bk_img_profile_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @classmethod
    def parse(cls, data):
        """Reads an ICC profile's bytes."""
        return cls(data)

    @classmethod
    def builtin(cls, name):
        """A built-in profile: ``"srgb"``, ``"linear_srgb"`` or ``"display_p3"``."""
        n = _name_arg(name)
        h = c_void_p()
        _check(_L.bk_img_profile_builtin(n, len(n), ctypes.byref(h)))
        return cls._adopt(h.value)

    @classmethod
    def srgb(cls):
        """sRGB (BT.709 primaries, D65 white adapted to D50, the sRGB curve)."""
        return cls.builtin("srgb")

    @classmethod
    def linear_srgb(cls):
        """sRGB's primaries with no curve (the stored values are linear light)."""
        return cls.builtin("linear_srgb")

    @classmethod
    def display_p3(cls):
        """Display P3 (DCI-P3 primaries, D65 white, the sRGB curve)."""
        return cls.builtin("display_p3")

    @classmethod
    def rgb(cls, primaries, curve, name=""):
        """An RGB profile from `primaries` (``(white, red, green, blue)``, each an ``(x, y)`` chromaticity, or
        `SRGB_PRIMARIES` / `DISPLAY_P3_PRIMARIES`) and one `Curve` for the three channels."""
        if len(primaries) != 4:
            raise ValueError("primaries are (white, red, green, blue), each (x, y)")
        p = _Primaries()
        for f, xy in zip(("white", "red", "green", "blue"), primaries):
            x, y = xy
            getattr(p, f)[0], getattr(p, f)[1] = float(x), float(y)
        c, keep = _curve(curve)._c()
        n = _name_arg(name)
        h = c_void_p()
        _check(_L.bk_img_profile_rgb(ctypes.byref(p), ctypes.byref(c), n, len(n), ctypes.byref(h)))
        del keep
        return cls._adopt(h.value)

    @classmethod
    def grey(cls, curve, name=""):
        """A grey profile with this `Curve`."""
        c, keep = _curve(curve)._c()
        n = _name_arg(name)
        h = c_void_p()
        _check(_L.bk_img_profile_grey(ctypes.byref(c), n, len(n), ctypes.byref(h)))
        del keep
        return cls._adopt(h.value)

    @classmethod
    def from_meta(cls, meta):
        """The profile an image's `Meta` gives (its ICC profile, else the sRGB chunk, else gamma and
        chromaticities), or None when it gives none (most software then takes sRGB)."""
        if not isinstance(meta, Meta):
            raise TypeError(f"meta must be an imaging.Meta, not {type(meta).__name__}")
        h = c_void_p()
        if _check(_L.bk_img_profile_from_meta(_meta(meta), ctypes.byref(h))) == 0:
            return None
        return cls._adopt(h.value)

    @property
    def icc(self):
        """The profile's ICC bytes."""
        return _out(_L.bk_img_profile_icc, self._h, guess=1024)

    @property
    def name(self):
        """Its description."""
        return _out(_L.bk_img_profile_name, self._h).decode("utf-8", "replace")

    def _info(self):
        i = _Info()
        _check(_L.bk_img_profile_info(self._h, ctypes.byref(i)))
        return i

    @property
    def version(self):
        """``(major, minor)``."""
        i = self._info()
        return i.major, i.minor

    @property
    def is_grey(self):
        """True for a grey profile."""
        return bool(self._info().grey)

    @property
    def matrix(self):
        """Linear RGB to D50 XYZ, three rows (X, Y, Z) of three; None for a grey profile."""
        i = self._info()
        if i.grey:
            return None
        m = list(i.matrix)
        return (tuple(m[0:3]), tuple(m[3:6]), tuple(m[6:9]))

    @property
    def fingerprint(self):
        """The FNV-1a of its bytes (equal profiles can have other bytes)."""
        return self._info().fingerprint

    @property
    def curves(self):
        """Its tone curves (`Curve`): red, green and blue, or one for a grey profile."""
        out = []
        for k in range(self._info().curves):
            c = _Curve()
            _check(_L.bk_img_profile_curve(self._h, k, ctypes.byref(c), None, 0))
            kind = _CURVE_KINDS[c.kind]
            if kind == "sampled":
                buf = (c_uint16 * c.count)()
                _check(_L.bk_img_profile_curve(self._h, k, ctypes.byref(c), buf, c.count))
                out.append(Curve("sampled", (), tuple(buf)))
            elif kind == "gamma":
                out.append(Curve("gamma", (c.params[0],), ()))
            elif kind == "parametric":
                out.append(Curve("parametric", (c.para,) + tuple(c.params), ()))
            else:
                out.append(Curve.identity())
        return out

    def __eq__(self, other):
        if not isinstance(other, Profile):
            return NotImplemented
        return bool(_check(_L.bk_img_profile_equal(self._h, other._h)))

    def __hash__(self):
        return hash(tuple(self.curves)) ^ hash(self.matrix)

    def __repr__(self):
        return f"Profile({self.name!r}, version={self.version}, grey={self.is_grey})"

    def _json(self):
        return {"icc": _base64.b64encode(self.icc).decode("ascii")}


def _curve(c):
    if not isinstance(c, Curve):
        raise TypeError(f"a curve must be an imaging.Curve, not {type(c).__name__}")
    return c


SRGB_PRIMARIES = ((0.3127, 0.3290), (0.64, 0.33), (0.30, 0.60), (0.15, 0.06))
DISPLAY_P3_PRIMARIES = ((0.3127, 0.3290), (0.680, 0.320), (0.265, 0.690), (0.150, 0.060))

ProfileHeader = _namedtuple("ProfileHeader", "version cls space pcs name supported")
ProfileHeader.__doc__ = """What an ICC profile's header says (`profile_header`): `version` ``(major, minor)``, `cls`
(the class signature: ``"mntr"``, ``"scnr"``, ``"prtr"``, ``"link"``, ...), `space` (``"RGB "``, ``"GRAY"``,
``"CMYK"``, ``"Lab "``, ...), `pcs` (``"XYZ "`` or ``"Lab "``), `name` (its description) and `supported` (whether
`Profile` reads it)."""


def profile_header(data):
    """Describes any ICC profile's bytes without refusing kinds brightkiln cannot apply (a `ProfileHeader`); fails
    only for bytes that are not an ICC profile at all."""
    b = _bytes(data, "a profile's data")
    hd = _Header()
    n = c_size_t()
    _check(_L.bk_img_icc_header(b, len(b), ctypes.byref(hd), None, 0, ctypes.byref(n)))
    buf = ctypes.create_string_buffer(max(n.value, 1))
    _check(_L.bk_img_icc_header(b, len(b), ctypes.byref(hd), buf, n.value, ctypes.byref(n)))
    sig = lambda v: bytes(v).decode("latin-1")  # noqa: E731
    return ProfileHeader((hd.major, hd.minor), sig(hd.cls), sig(hd.space), sig(hd.pcs),
                         buf.raw[:n.value].decode("utf-8", "replace"), bool(hd.supported))


def _profile(p, what="profile"):
    if isinstance(p, Profile):
        return p
    if isinstance(p, str):
        return Profile.builtin(p)
    raise TypeError(f"{what} must be an imaging.Profile or a built-in name, not {type(p).__name__}")


class Transform:
    """A colour transform from one `Profile` to another (relative colorimetric): `apply(raster)` gives a new
    raster, `apply_pixels(fmt, buffer)` changes packed pixels in place; `is_identity` when the two profiles are
    equal."""

    def __init__(self, src, dst):
        s, d = _profile(src, "src"), _profile(dst, "dst")
        h = c_void_p()
        _check(_L.bk_img_transform_new(s._h, d._h, ctypes.byref(h)))
        self._h = h.value

    def __del__(self, _free=_L.bk_img_transform_free):
        h, self._h = getattr(self, "_h", None), None
        if h:
            _free(h)

    @property
    def is_identity(self):
        """Whether applying it changes nothing."""
        return bool(_check(_L.bk_img_transform_is_identity(self._h)))

    def apply(self, raster, control=None):
        """A new `Raster`: its size, depth and colour-space tag kept (grey becomes RGB with an RGB destination)."""
        if not isinstance(raster, Raster):
            raise TypeError(f"raster must be an imaging.Raster, not {type(raster).__name__}")
        h = c_void_p()
        _check(_L.bk_img_transform_apply(self._h, raster._handle, _ctl(control), ctypes.byref(h)))
        return Raster._adopt(h.value)

    def apply_pixels(self, fmt, data):
        """Transforms packed pixels of `fmt` (a `PixelFormat` whose mode stays as it is) in a writable buffer (a
        bytearray, say) in place."""
        f = _fmt(fmt)._c()
        mv = memoryview(data)
        if mv.readonly:
            raise TypeError("the pixels must be writable (a bytearray)")
        buf = (c_uint8 * mv.nbytes).from_buffer(mv.cast("B"))
        _check(_L.bk_img_transform_apply_pixels(self._h, ctypes.byref(f), buf, mv.nbytes))


# ------------------------------------------------------------------ documents, views and pickers


def _doc_profile(self):
    """The working profile (its metadata's; sRGB when none). Fails for a profile brightkiln does not apply."""
    h = c_void_p()
    _check(_L.bk_img_doc_profile(self._handle, ctypes.byref(h)))
    return Profile._adopt(h.value)


def _assign_profile(self, profile):
    """Assigns a `Profile` (None: none, so sRGB): the colours the pixels mean change, their values do not. A step
    when the history is on."""
    p = None if profile is None else _profile(profile)
    _check(_L.bk_img_doc_assign_profile(self._handle, p._h if p else None))


def _convert_profile(self, profile):
    """Converts every pixel layer's pixels and text colour to `profile`, which is then assigned. A step when the
    history is on."""
    _check(_L.bk_img_doc_convert_profile(self._handle, _profile(profile)._h))


def _get_linear(self):
    return bool(_check(_L.bk_img_doc_linear_light(self._handle)))


def _set_linear(self, on):
    _check(_L.bk_img_doc_set_linear_light(self._handle, 1 if on else 0))


Document.profile = property(_doc_profile)
Document.assign_profile = _assign_profile
Document.convert_profile = _convert_profile
Document.linear_light = property(_get_linear, _set_linear, doc="""Whether the document is drawn in linear light:
layers composite, and painting, gradients and resampling work, in the working profile's linear values (False by
default). Setting it is a step when the history is on and it changes.""")


def _get_display(self):
    h = c_void_p()
    if _check(_L.bk_img_view_display_profile(self._live(), ctypes.byref(h))) == 0:
        return None
    return Profile._adopt(h.value)


def _set_display(self, profile):
    p = None if profile is None else _profile(profile)
    _check(_L.bk_img_view_set_display_profile(self._live(), p._h if p else None))


def _display_color(self, doc, codes):
    """The 8-bit ``(r, g, b, a)`` a swatch of a document colour (four codes at its depth) should show in this
    view: through the display profile, as it is without one."""
    if len(codes) != 4:
        raise TypeError("a colour is four codes")
    c = (c_uint16 * 4)(*[int(v) for v in codes])
    o = (c_uint8 * 4)()
    _check(_L.bk_img_view_display_color(self._live(), View._doc(doc), c, o))
    return tuple(o)


View.display_profile = property(_get_display, _set_display, doc="""The monitor `Profile` the canvas is drawn
through (None, the default: the stored values shown as they are). Setting it draws the chunks again.""")
View.display_color = _display_color


def _set_picker_display(self, picker, transform):
    """Draws a colour picker's square, strips and swatches through a `Transform` (None: as they are); its colour
    and fields stay the stored codes."""
    if transform is not None and not isinstance(transform, Transform):
        raise TypeError(f"transform must be an imaging.Transform or None, not {type(transform).__name__}")
    _ui._check(_L.bk_ui_set_color_picker_display(self._handle, _ui._id(picker), transform._h if transform else None))


_ui.Ui.set_color_picker_display = _set_picker_display


def _set_thumbnail_display(self, grid, transform):
    """Shows a thumbnail grid's thumbnails through a `Transform` (None: as they are). Each copy is mapped when it is
    made, so a new transform (or None) drops the copies and the items that show are asked for again."""
    if transform is not None and not isinstance(transform, Transform):
        raise TypeError(f"transform must be an imaging.Transform or None, not {type(transform).__name__}")
    _ui._check(_L.bk_ui_set_thumbnail_display(self._handle, _ui._id(grid), transform._h if transform else None))


_ui.Ui.set_thumbnail_display = _set_thumbnail_display
