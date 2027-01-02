"""Charts (0.39), as `num.Chart`: lines, scatter plots, bars, histograms, heat maps and contours, on linear or logarithmic axes, with error bars (Rust's ``num::chart``)."""
import ctypes
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_size_t, c_uint32, c_void_p

from . import Surface, _rgba
from . import gpu as _gpu
from ._paths import fspath as _fspath
from .num import _BYTES, _L, _P, _PP, _check, _operand, _sign, _take, histogram

_D, _PD, _S, _U, _I, _B = c_double, POINTER(c_double), c_size_t, c_uint32, c_int32, c_char_p

AXES = ("x", "y", "color")
SCALES = ("linear", "log")
MARKERS = ("circle", "square", "triangle", "diamond")
THEMES = ("light", "dark")
_LINE, _SCATTER, _BARS, _HISTOGRAM, _HEAT_MAP, _CONTOURS = range(6)


class _CSeries(Structure):
    _fields_ = [("struct_size", _S), ("kind", _U), ("color", _U), ("x", _P), ("y", _P), ("n", _S), ("rows", _S), ("cols", _S), ("label", _B), ("label_len", _S),
                ("width", _D), ("marker", _U), ("dashed", _U), ("y_error", _P), ("y_error_below", _P), ("x_error", _P), ("x_error_below", _P), ("has_extent", _U),
                ("extent", _D * 4)]


class _CLayout(Structure):
    _fields_ = [("plot", _D * 4), ("x_range", _D * 2), ("y_range", _D * 2)]


_sign({
    "bk_chart_new": [_PP],
    "bk_chart_clone": [_P, _PP],
    "bk_chart_free": [_P],
    "bk_chart_series_defaults": [POINTER(_CSeries)],
    "bk_chart_add": [_P, POINTER(_CSeries)],
    "bk_chart_clear": [_P],
    "bk_chart_count": [_P, POINTER(_S)],
    "bk_chart_set_title": [_P, _B, _S],
    "bk_chart_set_label": [_P, _U, _B, _S],
    "bk_chart_set_scale": [_P, _U, _U],
    "bk_chart_set_range": [_P, _U, _D, _D],
    "bk_chart_set_names": [_P, _U, POINTER(_B), _S],
    "bk_chart_set_middle": [_P, _D],
    "bk_chart_set_theme": [_P, _U],
    "bk_chart_set_background": [_P, POINTER(_U)],
    "bk_chart_set_legend": [_P, _U],
    "bk_chart_set_grid": [_P, _I],
    "bk_chart_set_sideways": [_P, _I],
    "bk_chart_set_size": [_P, _U, _U],
    "bk_chart_size": [_P, POINTER(_U), POINTER(_U)],
    "bk_chart_set_fonts": [_P, _P],
    "bk_chart_layout": [_P, _D, _D, POINTER(_CLayout)],
    "bk_chart_position": [_P, _D, _D, _D, _D, _PD, _PD],
    "bk_chart_numbers": [_P, _D, _D, _D, _D, _PD, _PD],
    "bk_chart_draw": [_P, _P, _I, _I, _I, _I, _D],
    "bk_chart_to_surface": [_P, _D, _PP],
    "bk_chart_to_png": [_P, _D, *_BYTES],
    "bk_chart_to_svg": [_P, *_BYTES],
    "bk_chart_save": [_P, _B, _S],
})
_L.bk_chart_live_handles.restype, _L.bk_chart_live_handles.argtypes = c_size_t, []
if _gpu.HAS_GPU:
    _sign({"bk_gpu_chart_draw": [_P, _P, _I, _I, _I, _I, _D]})


def _one_of(v, names, what):
    if v not in names:
        raise ValueError(f"{what} must be one of {', '.join(map(repr, names))}, not {v!r}")
    return names.index(v)


def _text(v, what):
    if not isinstance(v, str):
        raise TypeError(f"{what} must be a str, not {type(v).__name__}")
    return v.encode("utf-8", "replace")


def _doubles(v, what, ndim=1):
    """An array's numbers for C, and its shape."""
    a = _operand(v)
    if a.ndim != ndim:
        raise ValueError(f"{what} must have {ndim} dimension{'s' if ndim > 1 else ''}, not {a.ndim}")
    if a.dtype.startswith("complex"):
        raise TypeError(f"{what} must be real numbers")
    return (c_double * a.size).from_buffer_copy(a.astype("float64").tobytes()), a.shape


class ChartLayout:
    """Where the numbers of a chart lie when it has a certain size, made by `Chart.layout`: to find what is under the pointer, or to draw on top."""

    __slots__ = ("_chart", "_size", "plot", "x_range", "y_range")

    def __init__(self):
        raise TypeError("a ChartLayout is made with Chart.layout")

    def position(self, x, y):
        """Where a point is, in pixels, also outside the plot: ``(across, down)``, or None for one without a place (0 on a logarithmic axis, NaN)."""
        if self.x_range is None:
            return None
        a, b = c_double(), c_double()
        code = _L.bk_chart_position(self._chart._h, *self._size, x, y, ctypes.byref(a), ctypes.byref(b))
        return None if code == -4 else (_check(code), (a.value, b.value))[1]

    def numbers(self, px, py):
        """The numbers ``(x, y)`` at a place in pixels."""
        a, b = c_double(), c_double()
        _check(_L.bk_chart_numbers(self._chart._h, *self._size, px, py, ctypes.byref(a), ctypes.byref(b)))
        return a.value, b.value


class Chart:
    """A chart of numbers. Each kind of numbers is added with a call; then the chart is saved, drawn or shown in a UI (`Ui.add_chart`)::

        chart = num.Chart("Speed by run", xlabel="run", ylabel="m/s")
        chart.line(means, label="mean", yerr=errors)
        chart.save("speed.svg")                     # or .png

    `size` is the size of pictures in pixels, `theme` one of ``"light"`` and ``"dark"``, and a scale ``"linear"`` or ``"log"``. In a notebook a chart shows itself.

    Numbers may be lists, `Array`s or NumPy's arrays. Those that are not finite are left out (a line has a gap), and so is what is 0 or less on a logarithmic axis. The
    methods that add take the same options where they make sense: `label`, the name in the legend; `color`, ``(r, g, b)`` or ``(r, g, b, a)``, instead of the next of eight;
    `width`, of a line, the markers or the bars, in pixels; `marker`, one of ``"circle"``, ``"square"``, ``"triangle"`` and ``"diamond"``; `yerr` and `xerr`, how far error bars
    reach: a number for all, one for each point, or a pair ``(below, above)`` of such lists. All methods that change the chart give the chart back."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self, title="", *, xlabel="", ylabel="", xscale="linear", yscale="linear", size=(800, 500), theme="light"):
        self._h = c_void_p()
        _check(_L.bk_chart_new(ctypes.byref(self._h)))
        self.set_title(title).set_label("x", xlabel).set_label("y", ylabel).set_scale("x", xscale).set_scale("y", yscale).set_size(size).set_theme(theme)

    def __del__(self, _free=_L.bk_chart_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def __copy__(self):
        c = object.__new__(Chart)
        c._h = c_void_p()
        _check(_L.bk_chart_clone(self._h, ctypes.byref(c._h)))
        return c

    def __deepcopy__(self, memo):
        return self.__copy__()

    copy = __copy__
    copy.__doc__ = "A copy, to change on its own; the numbers are shared."

    def __len__(self):
        """How many series the chart has."""
        n = c_size_t()
        _check(_L.bk_chart_count(self._h, ctypes.byref(n)))
        return n.value

    def __bool__(self):
        return True

    def _add(self, kind, x, y, label="", color=None, width=None, marker=None, dashed=False, xerr=None, yerr=None, extent=None):
        s = _CSeries()
        _check(_L.bk_chart_series_defaults(ctypes.byref(s)))
        s.kind = kind
        hold = []
        if kind in (_HEAT_MAP, _CONTOURS):
            y, (s.rows, s.cols) = _doubles(y, "the matrix", 2)
            if x is not None:
                x, (s.n,) = _doubles(x, "the levels")
                s.x = ctypes.cast(x, _P)
        else:
            (y, (s.n,)), (x, (n,)) = _doubles(y, "the numbers"), _doubles(x, "x")
            if n != s.n + (kind == _HISTOGRAM):
                raise ValueError(f"{n} edges for {s.n} heights" if kind == _HISTOGRAM else f"{n} numbers for x but {s.n} for y")
            s.x = ctypes.cast(x, _P)
        s.y = ctypes.cast(y, _P)
        name = _text(label, "label")
        s.label, s.label_len = name, len(name)
        if color is not None:
            s.color = _rgba(color)
            if s.color == 0:
                s.color = 0xFFFFFF00  # as unseen, and not "the next colour"
        if width is not None:
            if not width > 0:
                raise ValueError(f"width must be more than 0, not {width!r}")
            s.width = width
        if marker is not None:
            s.marker = _one_of(marker, MARKERS, "marker") + 1
        s.dashed = bool(dashed)
        for what, e in (("x_error", xerr), ("y_error", yerr)):
            if e is None:
                continue
            for field, v in zip((what + "_below", what), e if isinstance(e, tuple) and len(e) == 2 else (e, e)):
                if isinstance(v, (int, float)):
                    v = [v] * s.n
                v, (n,) = _doubles(v, "error bars")
                if n != s.n:
                    raise ValueError(f"{n} error bars for {s.n} points")
                hold.append(v)
                setattr(s, field, ctypes.cast(v, _P))
        if extent is not None:
            s.has_extent, s.extent = 1, (c_double * 4)(*extent)
        _check(_L.bk_chart_add(self._h, ctypes.byref(s)))
        return self

    def line(self, x, y=None, *, label="", color=None, width=None, marker=None, dashed=False, xerr=None, yerr=None):
        """Add a line through points; with one list, that is `y`, and `x` counts from 0."""
        if y is None:
            x, y = range(len(x)), x
        return self._add(_LINE, x, y, label, color, width, marker, dashed, xerr, yerr)

    def scatter(self, x, y, *, label="", color=None, width=None, marker=None, xerr=None, yerr=None):
        """Add a marker at each point."""
        return self._add(_SCATTER, x, y, label, color, width, marker, False, xerr, yerr)

    def bar(self, x, height, *, label="", color=None, width=None, yerr=None):
        """Add bars. `x` holds where they stand, or their names, which then stand on the axis. Several calls give bars side by side."""
        x = list(x) if not hasattr(x, "shape") else x
        if isinstance(x, list) and x and all(isinstance(v, str) for v in x):
            names, x = x, range(len(x))
            self._add(_BARS, x, height, label, color, width, yerr=yerr)
            return self.set_names("x", names)
        return self._add(_BARS, x, height, label, color, width, yerr=yerr)

    def histogram(self, a, bins=10, range=None, density=False, *, label="", color=None):
        """Add a histogram of the numbers in `a`, counted as by `num.histogram`."""
        counts, edges = histogram(a, bins, range, density)
        return self._add(_HISTOGRAM, edges, counts, label, color)

    def heat_map(self, values, *, extent=None):
        """Add a matrix as colours, the first row at the top, each cell around the numbers of its column and row; NaN is left empty. `extent`, ``(x0, x1, y0, y1)``, says
        where the first column begins and the last ends, then the same for the rows; the y axis then goes up, as in other charts."""
        return self._add(_HEAT_MAP, None, values, extent=extent)

    def contours(self, values, levels=None, *, label="", color=None, width=None, dashed=False, extent=None):
        """Add lines along which the numbers of a matrix are the same, as heights on a map, at each of the `levels`, or at some eight round numbers. They lie as the cells of a `heat_map` do, which may be under them. Without a `color` they take
        the colours of their levels."""
        levels = None if levels is None or len(levels) == 0 else levels
        return self._add(_CONTOURS, levels, values, label, color, width, dashed=dashed, extent=extent)

    def clear(self):
        """Take out all that was added; titles, axes and the like stay."""
        _check(_L.bk_chart_clear(self._h))
        return self

    def set_title(self, text):
        """The text over the chart."""
        t = _text(text, "the title")
        _check(_L.bk_chart_set_title(self._h, t, len(t)))
        return self

    def set_label(self, axis, text):
        """The text beside an axis: ``"x"``, ``"y"`` or ``"color"``, the scale of a heat map's colours."""
        t = _text(text, "the label")
        _check(_L.bk_chart_set_label(self._h, _one_of(axis, AXES, "axis"), t, len(t)))
        return self

    def set_scale(self, axis, scale):
        """Make an axis ``"linear"`` or ``"log"``."""
        _check(_L.bk_chart_set_scale(self._h, _one_of(axis, AXES, "axis"), _one_of(scale, SCALES, "scale")))
        return self

    def set_range(self, axis, low=None, high=None):
        """The ends of an axis; None for one that follows the numbers."""
        nan = float("nan")
        for v in (low, high):
            if v is not None and v != v:
                raise ValueError("the ends of an axis are finite numbers")
        _check(_L.bk_chart_set_range(self._h, _one_of(axis, AXES, "axis"), nan if low is None else low, nan if high is None else high))
        return self

    def set_names(self, axis, names):
        """Names along an axis instead of numbers, the first at 0, the next at 1 and so on; an empty list for numbers again."""
        names = [_text(n, "a name").replace(b"\0", b" ") for n in names]
        _check(_L.bk_chart_set_names(self._h, _one_of(axis, AXES, "axis"), (c_char_p * len(names))(*names), len(names)))
        return self

    def set_middle(self, middle):
        """The number in the middle of a heat map's colours: what is less is blue, what is more is red. None for one colour, darker for more."""
        _check(_L.bk_chart_set_middle(self._h, float("nan") if middle is None else middle))
        return self

    def set_theme(self, theme):
        """The colours, ``"light"`` or ``"dark"``."""
        _check(_L.bk_chart_set_theme(self._h, _one_of(theme, THEMES, "theme")))
        return self

    def set_background(self, color):
        """The colour behind the chart, also a see-through one; None for the theme's."""
        _check(_L.bk_chart_set_background(self._h, None if color is None else ctypes.byref(c_uint32(_rgba(color)))))
        return self

    def set_legend(self, shown):
        """Whether to show the names of the series; None, as from the start, shows them if there are two or more."""
        _check(_L.bk_chart_set_legend(self._h, 0 if shown is None else 2 if shown else 1))
        return self

    def set_grid(self, shown):
        """Whether to draw lines across the chart at the numbers of its axes."""
        _check(_L.bk_chart_set_grid(self._h, bool(shown)))
        return self

    def set_sideways(self, on=True):
        """Lay the chart on its side, which leaves room for the names of bars: x goes down the side and y along the bottom."""
        _check(_L.bk_chart_set_sideways(self._h, bool(on)))
        return self

    def set_size(self, size):
        """The size of pictures in pixels, ``(width, height)``, 1 to 16,384 each."""
        w, h = size
        if not all(isinstance(v, int) and 1 <= v <= 16384 for v in (w, h)):
            raise ValueError(f"a chart is 1 to 16,384 pixels wide and high, not {size!r}")
        _check(_L.bk_chart_set_size(self._h, w, h))
        return self

    def set_fonts(self, fonts):
        """The fonts for the texts, a `text.FontSet` as it is now; None for the built-in one, which has no letters for some scripts."""
        _check(_L.bk_chart_set_fonts(self._h, None if fonts is None else fonts._live()))
        return self

    @property
    def size(self):
        """The size of pictures in pixels."""
        w, h = c_uint32(), c_uint32()
        _check(_L.bk_chart_size(self._h, ctypes.byref(w), ctypes.byref(h)))
        return w.value, h.value

    def layout(self, size=None):
        """Where the numbers lie when the chart has a size (its own, if None), as a `ChartLayout`: `plot`, the edges ``(left, top, right, bottom)`` of the box that the data is
        drawn in; `x_range` and `y_range`, the ends of the axes; `position` and `numbers`, from numbers to pixels and back."""
        w, h = self.size if size is None else size
        c, out = _CLayout(), object.__new__(ChartLayout)
        out._chart, out._size = self.copy(), (w, h)
        _check(_L.bk_chart_layout(self._h, w, h, ctypes.byref(c)))
        out.plot, out.x_range, out.y_range = tuple(c.plot), tuple(c.x_range), tuple(c.y_range)
        return out

    def draw(self, target, rect=None, scale=1.0):
        """Draw the chart on a `Surface` or a `gpu.Canvas`, into a rectangle ``(x, y, width, height)``, all of it if None. `scale` is how many pixels one of the chart's own takes: 2
        on a display with twice the pixels. To show one in every frame, use `to_surface` once, or `Ui.add_chart`."""
        if not (scale > 0 and scale < float("inf")):
            raise ValueError(f"scale must be more than 0, not {scale!r}")
        if not isinstance(target, (Surface, _gpu.Canvas)):
            raise TypeError("draw target must be a Surface or a gpu.Canvas")
        x, y, w, h = (0, 0, *target.get_size()) if rect is None else rect
        fn = _L.bk_chart_draw if isinstance(target, Surface) else _L.bk_gpu_chart_draw
        _check(fn(self._h, target._handle, x, y, w, h, scale))
        return self

    def to_surface(self, scale=1.0):
        """The chart as a new `Surface` of its size times `scale`."""
        h = c_void_p()
        _check(_L.bk_chart_to_surface(self._h, scale, ctypes.byref(h)))
        return Surface._adopt(h.value)

    def to_png(self, scale=2.0):
        """The chart as the bytes of a PNG file, of its size times `scale`."""
        return _take(_L.bk_chart_to_png, self._h, scale)

    def to_svg(self):
        """The chart as SVG, a str: sharp at any size, with its texts in the reader's own sans-serif font."""
        return _take(_L.bk_chart_to_svg, self._h).decode("utf-8")

    _repr_svg_ = to_svg

    def save(self, path):
        """Save the chart, as SVG if the path ends in ``.svg``, and as PNG with twice its size in pixels if it ends in ``.png``."""
        p = _fspath(path)
        _check(_L.bk_chart_save(self._h, p, len(p)))
        return self
