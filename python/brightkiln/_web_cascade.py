"""The part of `brightkiln.web` that says what each element of a page looks like (0.38): `Media`, `Cascade`, `Styles` and what they give.
Rust's ``brightkiln::web::css``."""
import ctypes
from collections import namedtuple as _namedtuple
from collections.abc import Mapping as _Mapping
from ctypes import POINTER, Structure, c_char_p, c_double, c_float, c_int32, c_size_t, c_uint32, c_void_p

from . import _L
from ._web_make import _Handle, _again, _guard, _new, _string, _t
from .data import Document, Node, _CAttr, _check, _flag, _input, _out, _text_arg

if not hasattr(_L, "bk_css_cascade_new"):  # pragma: no cover - `brightkiln.web` says so first
    raise ImportError("this libbrightkiln was built without web documents (cargo feature \"html\")")


class _CMedia(Structure):
    _fields_ = [("struct_size", c_size_t), ("width", c_double), ("height", c_double), ("scale", c_double),
                ("features", POINTER(_CAttr)), ("feature_count", c_size_t), ("print", c_uint32), ("reserved", c_uint32)]


_READ_CB = ctypes.CFUNCTYPE(c_int32, c_void_p, c_void_p, c_size_t, POINTER(c_void_p), POINTER(c_size_t))


class _CFiles(Structure):
    _fields_ = [("user", c_void_p), ("read", _READ_CB)]


_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PS, _PP = POINTER(c_size_t), POINTER(c_void_p)
_TEXT_OUT = [_P, _S, _PS]
_CALLS = {
    "bk_css_media_default": [POINTER(_CMedia)],
    "bk_css_media_matches": [POINTER(_CMedia), _B, _S],
    "bk_css_cascade_new": [POINTER(_CMedia), _U, _PP],
    "bk_css_cascade_free": [_P],
    "bk_css_cascade_add": [_P, _B, _S, _U, _B, _S, _B, _S, POINTER(_CFiles)],
    "bk_css_cascade_add_page": [_P, _P, _B, _S, POINTER(_CFiles)],
    "bk_css_cascade_styles": [_P, _P, _PP],
    "bk_css_styles_free": [_P],
    "bk_css_styles_count": [_P, _PS],
    "bk_css_styles_has": [_P, _U],
    "bk_css_styles_get": [_P, _U, _B, _S, *_TEXT_OUT],
    "bk_css_styles_px": [_P, _U, _B, _S, POINTER(c_double), POINTER(c_double)],
    "bk_css_styles_number": [_P, _U, _B, _S, POINTER(c_double)],
    "bk_css_styles_color": [_P, _U, _B, _S, POINTER(c_float)],
    "bk_css_styles_text_style": [_P, _U, *_TEXT_OUT],
    "bk_css_styles_values": [_P, _U, _PP],
    "bk_css_styles_declarations": [_P, _U, _B, _S, _PP],
    "bk_css_styles_rich_text": [_P, _P, _U, _PP, _PP],
}
for _n, _a in _CALLS.items():
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_int32, _a
for _n in ("bk_css_cascade_live_handles", "bk_css_styles_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
del _n, _a

_ORIGINS = ("browser", "user", "author")


class Media:
    """The screen or paper that ``@media`` is about, in CSS pixels, of which 96 are an inch on paper. `scale` is how many of the screen's dots
    there are for one.

        phone = web.Media(390, 844, scale=3, hover="none", prefers_color_scheme="dark")
        phone.matches("(width < 600px) and (prefers-color-scheme: dark)")   # True
        paper = web.Media(794, 1123, print=True)

    Other features are named as in CSS, with ``_`` for ``-``: ``prefers_reduced_motion="reduce"``, ``pointer="coarse"``, ``color_gamut="p3"``.
    Those left out are as on a desktop computer in its light colours, or on paper. It cannot be changed."""

    __slots__ = ("_c", "_keep", "_features")

    def __init__(self, width=1280, height=720, *, scale=1, print=False, **features):
        c = _CMedia()
        _check(_L.bk_css_media_default(ctypes.byref(c)))
        for v, name in ((width, "width"), (height, "height"), (scale, "scale")):
            if isinstance(v, bool) or not isinstance(v, (int, float)):
                raise TypeError(f"{name} must be a number, not {type(v).__name__}")
            setattr(c, name, v)
        c.print = _flag(print, "print")
        self._features = {k.replace("_", "-"): str(v) for k, v in features.items()}
        pairs = [(_text_arg(k, "a feature"), _text_arg(v, k)) for k, v in self._features.items()]
        self._keep = (_CAttr * max(len(pairs), 1))(*(_CAttr(k, len(k), v, len(v)) for k, v in pairs)), pairs
        c.features, c.feature_count = self._keep[0], len(pairs)
        self._c = c
        self.matches("all")  # (says what is wrong)

    width = property(lambda self: self._c.width, doc="The width of the window or the page.")
    height = property(lambda self: self._c.height, doc="Its height.")
    scale = property(lambda self: self._c.scale, doc="How many dots there are for a CSS pixel, along one side.")
    print = property(lambda self: bool(self._c.print), doc="Whether it is paper.")
    features = property(lambda self: dict(self._features), doc="The other features that were given, by their names in CSS.")

    def matches(self, query):
        """Whether media queries, as they are after ``@media``, are true here. One that cannot be read is not, as in browsers."""
        return _check(_L.bk_css_media_matches(ctypes.byref(self._c), *_t(query, "query"))) == 1

    def _all(self):
        return self.width, self.height, self.scale, self.print, self._features

    def __eq__(self, o):
        return self._all() == o._all() if isinstance(o, Media) else NotImplemented

    __hash__ = None

    def __repr__(self):
        more = "".join(f", {k.replace('-', '_')}={v!r}" for k, v in self._features.items())
        return f"web.Media({self.width:g}, {self.height:g}, scale={self.scale:g}, print={self.print}{more})"


def _sheet(css, name):
    b = _input(css) if isinstance(css, (str, bytes, bytearray, memoryview)) else None
    if b is None:
        raise TypeError(f"{name} must be a str or bytes, not {type(css).__name__}")
    # (a str is read already, whatever it says of its encoding)
    return b"\xef\xbb\xbf" + b if isinstance(css, str) and b.startswith(b"@charset") else b


def _files(files):
    """What finds sheets, for one call."""
    if files is None:
        return None
    find = files.get if isinstance(files, _Mapping) else files
    if not callable(find):
        raise TypeError(f"files must be a function or a dict, not {type(files).__name__}")
    kept = []

    def run(user, address, address_len, out_css, out_len):
        css = find(_string(address, address_len))
        if css is None:
            return 0
        b = _sheet(css, "a style sheet from files")
        kept[:] = [b]
        out_css[0], out_len[0] = ctypes.cast(c_char_p(b), c_void_p), len(b)
        return 1

    return ctypes.byref(_CFiles(None, _READ_CB(_guard(run))))


class Cascade(_Handle):
    """Style sheets in the order they count in, for a `web.Media` (a desktop computer's screen if there is none): what a browser has before
    it looks at a page.

        page = data.Document.parse("<style>p { color: teal; margin: 1em 5% }</style><p>Clay <a href=/red>red</a>", "html")
        cascade = web.Cascade(web.Media(800, 600))
        cascade.add_page(page)
        styles = cascade.styles(page)
        styles[page.query("p")]["color"]                   # rgb(0, 128, 128)
        styles[page.query("p")].px("margin-left", 800)     # 40.0

    What holds, as in browsers: importance, whose a sheet is, the ``style`` attribute, layers, specificity and order; ``@media``, ``@supports``
    and ``@import``; nested rules; custom properties and ``var()``; HTML's own style sheet and its old attributes, unless `browser`
    is False. What does not: ``@container``, ``@scope``, ``@property``, animations and pseudo-elements, and nothing is laid out."""

    _name = "css_cascade"

    def __init__(self, media=None, *, browser=True):
        self._h = None
        if media is not None and not isinstance(media, Media):
            raise TypeError(f"media must be a web.Media, not {type(media).__name__}")
        self.media = Media() if media is None else media
        self._h = _new(_L.bk_css_cascade_new, ctypes.byref(self.media._c), _flag(browser, "browser"))

    def add(self, css, *, origin="author", media="", address="", files=None):
        """Adds a style sheet (a str, or a file's bytes) after those that are there. `origin` is whose it is: the page's own ("author"), the
        reader's ("user") or the browser's ("browser"). If `media`, as in a ``<link>``'s attribute, is not true, it is left out.

        `files` finds what ``@import`` asks for: a dict or a function that gets an address, made whole by the sheet's own `address`, and gives
        the sheet, or None if there is none. What it raises comes out here, and the cascade is as it was."""
        b = _sheet(css, "css")
        if origin not in _ORIGINS:
            raise ValueError(f"origin must be 'author', 'user' or 'browser', not {origin!r}")
        _again(lambda: _check(_L.bk_css_cascade_add(self._h, b, len(b), _ORIGINS.index(origin), *_t(media, "media"),
                                                    *_t(address, "address"), _files(files))))

    def add_page(self, page, address="", files=None):
        """Adds the sheets of an HTML page (a `data.Document`), in its order: what is in its ``<style>``s, and those its
        ``<link rel=stylesheet>``s ask `files` for, as in `add`. `address` is the page's own."""
        if not isinstance(page, Document):
            raise TypeError(f"page must be a data.Document, not {type(page).__name__}")
        _again(lambda: _check(_L.bk_css_cascade_add_page(self._h, page._handle, *_t(address, "address"), _files(files))))

    def styles(self, document):
        """The `web.Styles` of a `data.Document`, as it is now: when it changes, ask again."""
        if not isinstance(document, Document):
            raise TypeError(f"document must be a data.Document, not {type(document).__name__}")
        return Styles._of(_new(_L.bk_css_cascade_styles, self._h, document._handle), document)

    def __repr__(self):
        return f"<web.Cascade for {self.media!r}>"


AppliedDeclaration = _namedtuple(
    "AppliedDeclaration", "name value important selector specificity origin layer sheet line column offset")
AppliedDeclaration.__doc__ = """A declaration that applies to an element (`web.ComputedStyle.declarations`): the property as it was written, its value, whether it
is ``!important``; the selectors of its rule (None for the ``style`` attribute) and how much they count for, as (ids, classes, types);
whose it is ("author", "user", "browser"); its layer ("base.buttons") or None; the number of its sheet, from 0, in the order in which they were
read (None for the attribute and the browser's own); and its place there."""

TextLink = _namedtuple("TextLink", "href node")
TextLink.__doc__ = """A link in a page's text: its ``href`` as it is in the page, and its ``<a>`` (a `data.Node`)."""


class RichPage(_namedtuple("RichPage", "text links")):
    """A page's text as a `text.RichText`, and its links, a list of `web.TextLink`. The text of a link is in a span whose tag is the
    link's place in the list, counted from 1: `link` gives it."""

    __slots__ = ()

    def link(self, tag):
        """The link with a tag, as hit testing gives it (`text.Layout.span_at`), or None."""
        return self.links[tag - 1] if 0 < tag <= len(self.links) else None


class Styles(_Handle):
    """The styles of a document's elements, from `web.Cascade.styles`: ``styles[element]`` is a `web.ComputedStyle`. What is no element, or in a
    ``<template>``, has none (a ``KeyError``; None from `get`). ``len(styles)`` says how many elements have one."""

    _name = "css_styles"

    def __init__(self):
        raise TypeError("web.Cascade.styles makes these")

    @classmethod
    def _of(cls, h, document):
        s = cls.__new__(cls)
        s._h, s.document = h, document
        return s

    def __contains__(self, node):
        if not isinstance(node, Node):
            raise TypeError(f"expected a data.Node, not {type(node).__name__}")
        return node.document is self.document and _check(_L.bk_css_styles_has(self._h, node.id)) == 1

    def get(self, node, default=None):
        """The element's style, or `default` if it has none."""
        return ComputedStyle(self, node.id) if node in self else default

    def __getitem__(self, node):
        if node not in self:
            raise KeyError(node)
        return ComputedStyle(self, node.id)

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_css_styles_count(self._h, ctypes.byref(n)))
        return n.value

    __iter__ = None

    def rich_text(self, node=None):
        """The text of an element and all in it (None: of the whole document), with its styles, as a `web.RichPage`: for the text engine to lay
        out, and for the user interface's rich text. What is not shown is left out, white space is as ``white-space`` says, and
        each block starts a line of its own; there are no margins, pictures or list markers."""
        from .text import RichText
        if node is not None and (not isinstance(node, Node) or node.document is not self.document):
            raise ValueError("node must be a data.Node of the document that these styles are of")
        rich, links = c_void_p(), c_void_p()
        _check(_L.bk_css_styles_rich_text(self._h, self.document._handle, 0 if node is None else node.id, ctypes.byref(rich),
                                          ctypes.byref(links)))
        doc = Document._own(links)
        return RichPage(RichText._adopt(rich.value),
                        [TextLink(e["href"], self.document.node(e["node"])) for e in doc.to_python()])


class ComputedStyle(_Mapping):
    """The values of an element's properties, as ``getComputedStyle()`` gives them in browsers for what is not laid out: lengths in pixels, colours
    without names, percentages as they are. A mapping of names to CSS text: ``style["color"]``, ``dict(style)``.

    Known are the properties for text, colours, boxes and their borders, ``display``, ``position`` and flexible boxes, and the element's
    custom properties. Shorthands (``margin``) and names by the direction of text (``margin-inline-start``) can be asked for, but
    are not listed; a shorthand that no single value can say is empty, and ``background`` is not known. Fonts are not looked at: an
    ``ex`` and a ``ch`` are half an ``em``."""

    __slots__ = ("_styles", "_node")

    def __init__(self, styles, node):
        self._styles, self._node = styles, node

    def _value(self, fn, name, out, *more):
        return _check(fn(self._styles._h, self._node, *_t(name, "name"), *more, ctypes.byref(out))) == 1

    def __getitem__(self, name):
        found = []

        def run(*args):
            found[:] = [_check(_L.bk_css_styles_get(*args))]
            return 0

        text = _out(run, self._styles._h, self._node, *_t(name, "name"))
        if found != [1]:
            raise KeyError(name)
        return text.decode("utf-8")

    def _all(self):
        return Document._own(_new(_L.bk_css_styles_values, self._styles._h, self._node)).to_python()

    def __iter__(self):
        return iter(self._all())

    def __len__(self):
        return len(self._all())

    def items(self):
        """All names with their values."""
        return self._all().items()

    def values(self):
        """All values."""
        return self._all().values()

    def custom_properties(self):
        """The custom properties that have a value, with their ``--``: a dict."""
        return {k: v for k, v in self._all().items() if k.startswith("--")}

    def px(self, name, whole=None):
        """A length in pixels, or None for what is none, such as ``auto``. A percentage in it is of `whole`; without that there is no answer."""
        n = c_double()
        w = None if whole is None else ctypes.byref(c_double(whole))
        return n.value if self._value(_L.bk_css_styles_px, name, n, w) else None

    def number(self, name):
        """A plain number (``opacity``, ``font-weight``, ``flex-grow``, ``line-height`` where it is one), or None."""
        n = c_double()
        return n.value if self._value(_L.bk_css_styles_number, name, n) else None

    def color(self, name="color"):
        """A colour in sRGB as (red, green, blue, alpha), each 0 to 1, ``currentcolor`` looked up; or None for what is none."""
        c = (c_float * 4)()
        found = _check(_L.bk_css_styles_color(self._styles._h, self._node, *_t(name, "name"), c)) == 1
        return tuple(c) if found else None

    def text_style(self):
        """What it says of text, as a `text.Style`."""
        from .text import Style
        return Style.from_css(_out(_L.bk_css_styles_text_style, self._styles._h, self._node).decode("utf-8"))

    def declarations(self, name):
        """The declarations that set a property, or one of a shorthand's, from the strongest to the weakest: a list of
        `web.AppliedDeclaration`. The first is the one that counts, unless its value is ``revert`` or ``revert-layer``."""
        doc = Document._own(_new(_L.bk_css_styles_declarations, self._styles._h, self._node, *_t(name, "name")))
        return [AppliedDeclaration(**{**d, "origin": _ORIGINS[d["origin"]], "specificity": tuple(d["specificity"])})
                for d in doc.to_python()]

    def __repr__(self):
        return f"<web.ComputedStyle of {self._styles.document.node(self._node)!r}>"
