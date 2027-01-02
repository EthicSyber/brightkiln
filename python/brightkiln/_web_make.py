"""The part of `brightkiln.web` that makes things (0.38): pages, style sheets, templates, clean HTML, Markdown, sites and pictures.
Import it as `brightkiln.web`."""
import ctypes
import datetime as _datetime
import threading as _threading
from collections import namedtuple as _namedtuple
from collections.abc import Iterable as _Iterable, Mapping as _Mapping
from ctypes import CFUNCTYPE, POINTER, Structure, c_char_p, c_int32, c_size_t, c_uint32, c_void_p
from itertools import count as _count
from os import fspath as _fspath
from weakref import ref as _ref

from . import _L
from .data import (_READ_KEYS, Comment, DataError, Document, Element, Node, _CAttr, _check, _flag, _free, _from_python, _number,
                   _options, _Opts, _out, _path, _root, _text_arg, _to_python)

_LIMIT_KEYS = frozenset(k for k in _READ_KEYS if k.startswith("max_"))
_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PS, _PU, _PP, _O, _A = POINTER(c_size_t), POINTER(c_uint32), POINTER(c_void_p), POINTER(_Opts), POINTER(_CAttr)
_TEXT_OUT = [_P, _S, _PS]
_USUAL = 2

_RELEASE_CB = CFUNCTYPE(None, _P)
_CODE_CB = CFUNCTYPE(c_int32, _P, _P, _S, _P, _S, _PP)
_LAYOUT_CB = CFUNCTYPE(c_int32, _P, _P, _PP)
_ELSEWHERE_CB = CFUNCTYPE(c_int32, _P, _P, _S, _P, _S, _P, _S, _PS)


class _CCode(Structure):
    _fields_ = [("user", _P), ("run", _CODE_CB), ("release", _RELEASE_CB)]


class _CLayout(Structure):
    _fields_ = [("user", _P), ("run", _LAYOUT_CB), ("release", _RELEASE_CB)]


class _CElsewhere(Structure):
    _fields_ = [("user", _P), ("run", _ELSEWHERE_CB), ("release", _RELEASE_CB)]


class _CSitePage(Structure):
    _fields_ = [("struct_size", _S), ("menu_title", _B), ("menu_title_len", _S), ("description", _B), ("description_len", _S),
                ("source", _B), ("source_len", _S), ("under", _B), ("under_len", _S), ("changed", _B), ("changed_len", _S),
                ("data", _P), ("under_none", _U), ("in_menu", _U), ("in_sitemap", _U), ("in_search", _U), ("starts_part", _U)]


class _CPicture(Structure):
    _fields_ = [("struct_size", _S), ("widths", _PU), ("width_count", _S), ("sizes", _B), ("sizes_len", _S), ("quality", _U),
                ("lossless", _U), ("lazy", _U)]


class _CIcons(Structure):
    _fields_ = [("struct_size", _S), ("short_name", _B), ("short_name_len", _S), ("display", _B), ("display_len", _S),
                ("svg", _B), ("svg_len", _S), ("background", _U), ("theme", _U)]


class _CSprite(Structure):
    _fields_ = [("name", _B), ("name_len", _S), ("raster", _P)]


_CALLS = {
    "bk_html_page": [_B, _S, _B, _S, _PP, _PU, _PU],
    "bk_html_add": [_P, _U, _B, _S, _A, _S, _B, _S, _PU],
    "bk_html_add_comment": [_P, _U, _B, _S, _PU],
    "bk_html_add_document": [_P, _U, _P, _PU],
    "bk_css_rule": [_B, _S, _A, _S, _B, _S, *_TEXT_OUT],
    "bk_css_at_rule": [_B, _S, _B, _S, _A, _S, _B, _S, *_TEXT_OUT],
    "bk_css_style_text": [_B, _S, *_TEXT_OUT],
    "bk_templates_new": [_PP],
    "bk_templates_free": [_P],
    "bk_templates_set_options": [_P, _B, _S, _U, _O],
    "bk_templates_add": [_P, _B, _S, _B, _S, _B, _S],
    "bk_templates_load": [_P, _B, _S],
    "bk_templates_names": [_P, *_TEXT_OUT],
    "bk_templates_check": [_P],
    "bk_templates_render": [_P, _B, _S, _P, _PP],
    "bk_sanitizer_new": [_U, _PP],
    "bk_sanitizer_free": [_P],
    "bk_sanitizer_allow_element": [_P, _B, _S, _B, _S],
    "bk_sanitizer_remove_element": [_P, _B, _S, _U],
    "bk_sanitizer_allow_attributes": [_P, _B, _S],
    "bk_sanitizer_remove_attributes": [_P, _B, _S],
    "bk_sanitizer_allow_styles": [_P, _B, _S],
    "bk_sanitizer_allow_scheme": [_P, _B, _S],
    "bk_sanitizer_remove_scheme": [_P, _B, _S],
    "bk_sanitizer_link_rel": [_P, _B, _S],
    "bk_sanitizer_set_flags": [_P, _U],
    "bk_sanitizer_set_limits": [_P, _O],
    "bk_sanitizer_allows": [_P, _B, _S],
    "bk_sanitizer_clean": [_P, _B, _S, _B, _S, *_TEXT_OUT, _PP],
    "bk_sanitizer_clean_node": [_P, _P, _U],
    "bk_markdown_new": [_U, _PP],
    "bk_markdown_free": [_P],
    "bk_markdown_set_code_blocks": [_P, POINTER(_CCode)],
    "bk_markdown_set_sanitizer": [_P, _P],
    "bk_markdown_set_limits": [_P, _O],
    "bk_markdown_to_html": [_P, _B, _S, *_TEXT_OUT],
    "bk_markdown_to_document": [_P, _B, _S, _PP],
    "bk_formula_to_mathml": [_B, _S, c_int32, *_TEXT_OUT],
    "bk_site_new": [_B, _S, _B, _S, _PP],
    "bk_site_free": [_P],
    "bk_site_page_default": [POINTER(_CSitePage)],
    "bk_site_add_page": [_P, _B, _S, _B, _S, _P, POINTER(_CSitePage)],
    "bk_site_add_file": [_P, _B, _S, _B, _S],
    "bk_site_add_files": [_P, _P],
    "bk_site_copy": [_P, _B, _S, _B, _S],
    "bk_site_copy_folder": [_P, _B, _S, _B, _S],
    "bk_site_set_folder": [_P, _B, _S],
    "bk_site_set_lang": [_P, _B, _S],
    "bk_site_add_head": [_P, _P],
    "bk_site_stylesheet": [_P, _B, _S],
    "bk_site_set_templates": [_P, _P, _B, _S],
    "bk_site_set_layout": [_P, POINTER(_CLayout)],
    "bk_site_set_elsewhere": [_P, POINTER(_CElsewhere)],
    "bk_site_allow": [_P, _B, _S],
    "bk_site_set_search_index": [_P, _B, _S],
    "bk_site_set_sitemap": [_P, _B, _S],
    "bk_site_check": [_P, _PP],
    "bk_site_page_html": [_P, _B, _S, *_TEXT_OUT],
    "bk_site_build": [_P, _B, _S, _PP],
    "bk_web_picture_open": [_B, _S, _PP],
    "bk_web_picture_default": [POINTER(_CPicture)],
    "bk_web_picture_make": [_P, _B, _S, _B, _S, POINTER(_CPicture), _PP],
    "bk_web_sprites_make": [_B, _S, POINTER(_CSprite), _S, _U, _U, _PP],
    "bk_web_icons_default": [POINTER(_CIcons)],
    "bk_web_icons_make": [_P, _B, _S, POINTER(_CIcons), _PP],
    "bk_web_files_free": [_P],
    "bk_web_files_count": [_P, _PS],
    "bk_web_files_address": [_P, _S, *_TEXT_OUT],
    "bk_web_files_bytes": [_P, _S, *_TEXT_OUT],
    "bk_web_files_element": [_P, _B, _S, _PP],
    "bk_web_sprite_element": [_P, _B, _S, _B, _S, _PP],
    "bk_web_sprite_place": [_P, _S, _PU, _PU, _PU, _PU, _PU, _PU],
}
for _n, _a in _CALLS.items():
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_int32, _a
for _n in ("bk_templates_live_handles", "bk_sanitizer_live_handles", "bk_markdown_live_handles", "bk_site_live_handles",
           "bk_web_files_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
del _n, _a


def _new(fn, *args, check=_check):
    h = c_void_p()
    check(fn(*args, ctypes.byref(h)))
    return h


def _t(v, name):
    """Text and its length, as two arguments."""
    b = _text_arg(v, name)
    return b, len(b)


def _maybe(v, name):
    return (None, 0) if v is None else _t(v, name)


def _limits(options):
    return ctypes.byref(_options(options, _LIMIT_KEYS))


class _Handle:
    """Something the library holds, freed with this object."""

    _name = None

    def __del__(self, _L=_L):
        try:
            h, self._h = self._h, None
            if h:
                getattr(_L, f"bk_{self._name}_free")(h)
        except Exception:
            pass

    @classmethod
    def live_handles(cls):
        """How many of these are alive in the library (for leak checks)."""
        return getattr(_L, f"bk_{cls._name}_live_handles")()


# ------------------------------------------------------------------ callbacks

# An object has its callbacks in a `_Held`, by token, until the library releases them: so a callback that uses its own site is garbage with
# it. This says whose a token is.
_where = {}
_tokens = _count(1)
# What a callback raised on this thread: the call that it was for raises it again.
_raised = _threading.local()


class _Held(dict):
    __slots__ = ("__weakref__",)


@_RELEASE_CB
def _release(user, _where=_where):
    held = _where.pop(user, lambda: None)()
    if held is not None:
        held.pop(user, None)


def _set(fn, held, h, struct, kind, run):
    """Sets a callback with the C call `fn`, or takes it out."""
    if run is None:
        _check(fn(h, None))
        return
    token, c = next(_tokens), kind(run)
    held[token], _where[token] = c, _ref(held)
    try:
        _check(fn(h, ctypes.byref(struct(token, c, _release))))
    except BaseException:
        del held[token], _where[token]
        raise


def _guard(f):
    """A callback's body: what it raises is kept, and ends the call it is for."""
    def run(*args):
        try:
            return f(*args)
        except BaseException as e:
            _raised.error = e
            return -1
    return run


def _again(f, *args, **kw):
    """Runs a call that may use callbacks."""
    _raised.error = None
    try:
        return f(*args, **kw)
    except Exception:
        e, _raised.error = _raised.error, None
        if e is not None:
            raise e from None
        raise


def _string(p, n):
    return ctypes.string_at(p, n).decode("utf-8") if n else ""


# ------------------------------------------------------------------ pages and elements

class TrustedHtml:
    """Ready-made HTML as something in a page: ``web.el("td", web.TrustedHtml(text))``. It is read as in the place it is put, and is part of
    the page as it is, scripts and all: only for HTML that you trust. `web.Sanitizer` is for other."""

    __slots__ = ("html",)

    def __init__(self, html):
        _text_arg(html, "html")
        self.html = html

    def __eq__(self, o):
        return type(o) is TrustedHtml and o.html == self.html

    def __hash__(self):
        return hash(("TrustedHtml", self.html))

    def __repr__(self):
        return f"TrustedHtml({self.html!r})"


def _nodes(items, context):
    """What can be in a page as a flat list of plain nodes, with texts side by side as one."""
    out = []
    work = [iter((items,))]
    while work:
        x = next(work[-1], work)
        if x is work:
            work.pop()
            continue
        if x is None or x is False or x is True:
            continue
        if isinstance(x, TrustedHtml):
            with Document.parse_html_fragment(x.html, context) as d:
                x = d.to_python()
        elif isinstance(x, (Document, Node)):
            x = x.to_python()
        if isinstance(x, (int, float)):
            x = str(x)
        if isinstance(x, str):
            if out and isinstance(out[-1], str):
                out[-1] += x
            elif x:
                out.append(x)
        elif isinstance(x, _Iterable) and not isinstance(x, (_Mapping, bytes, bytearray, memoryview)):
            if len(work) > 100:
                raise ValueError("lists in lists more than 100 deep")
            work.append(iter(x))
        elif isinstance(x, (_Mapping, bytes, bytearray, memoryview)):
            raise TypeError(f"a {type(x).__name__} cannot be in a page")
        else:
            if type(x) is Comment:
                _refuse(lambda h: _L.bk_html_add_comment(h, 0, *_t(x.text, "text"), None))
            out.append(x)  # (an Element or the like; anything else is refused when it becomes a document)
    return out


def _refuse(add):
    """Raises what is wrong with something, if adding it to an empty document fails."""
    with Document() as d:
        _check(add(d._h))


def _attr(attrs, name, value):
    if value is None or value is False:
        attrs.pop(name, None)
        return
    if name == "style" and isinstance(value, _Mapping):
        value = "; ".join(f"{k}: {_declared(k, v)}" for k, v in value.items())
    elif name == "class" and not isinstance(value, str) and isinstance(value, _Iterable):
        value = " ".join(v for v in value if v)
    elif value is True:
        value = ""
    elif isinstance(value, (int, float)):
        value = str(value)
    elif not isinstance(value, str):
        raise TypeError(f"the attribute {name} must be a str, a number, a bool or None, not {type(value).__name__}")
    attrs[name] = value


def _declared(name, value):
    """A CSS value, if it is one and no more."""
    css_rule("a", {name: value})
    return value


def _make(space, name, children, attrs):
    all = {}
    kids = []
    for c in children:
        if isinstance(c, _Mapping):
            for k, v in c.items():
                _attr(all, k, v)
        else:
            kids.append(c)
    for k, v in attrs.items():
        _attr(all, k.rstrip("_").replace("_", "-"), v)
    _text_arg(name, "name")
    kids = _nodes(kids, name if space == "html" else f"{space} {name}")
    if kids and space == "html" and name in _NO_ESCAPES:
        # These hold nothing, or only text, which has to do without escapes.
        text = kids[0] if len(kids) == 1 and isinstance(kids[0], str) else None
        _refuse(lambda h: _L.bk_html_add(h, 0, *_t(name, "name"), None, 0, *_t(text or "x", "text"), None))
        if text is None:
            raise DataError(f"there can be only text in a <{name}>")
    return Element(name, all, kids, space)


_NO_ESCAPES = frozenset(("area base br col embed hr img input link meta param source track wbr basefont bgsound frame keygen "
                         "script style xmp iframe noembed noframes plaintext").split())


def el(name, /, *children, **attrs):
    """An HTML element, a `data.Element`: ``web.el("a", "Red & ", web.el("b", "blue"), href="clay/", class_="wide")``.

    A child is a text (any text: it is escaped when the page is written), a number, an element, a `data.Comment`, a `data.Document` or `data.Node`,
    a `web.TrustedHtml`, or a list of these; None, True and False are left out. In the names of `attrs`, ``_`` at the end goes and others
    become ``-`` (``data_id``); a dict among the children has attributes with any names. A value is a str, a number, True (the attribute
    alone, as in ``<input disabled>``), or None or False (no attribute); ``class`` can be a list, and ``style`` a dict of CSS properties.

    `data.dumps_html` writes it. What HTML has no way to write, such as a space in a name, is a `data.DataError` then."""
    return _make("html", name, children, attrs)


def svg(name, /, *children, **attrs):
    """An SVG element, as `web.el` makes HTML's: ``web.svg("svg", web.svg("circle", r=4), viewBox="0 0 9 9")``."""
    return _make("svg", name, children, attrs)


def _document(content, context="div"):
    """A new document with what can be in a page."""
    if isinstance(content, Document):
        return content.copy()
    return Document._own(_from_python(_nodes(content, context)))


def _give(content, place, context="div"):
    """Hands a document over to the library, which frees it."""
    d = _document(content, context)
    place[0], d._h = d._h, None


def page(title, *children, lang="en", description=None, stylesheets=(), css=None, scripts=(), head=()):
    """A whole page as a `data.Document`: ``web.page("Clay", web.el("h1", "Clay")).dumps("html")``. It is in UTF-8 and fits a phone's
    screen. `children` go in the ``<body>``, as in `web.el`; `head` has more for the ``<head>``.

    `description` is what search engines show, `stylesheets` and `scripts` are the addresses of files (scripts run once the page is read), and
    `css` is the text of a style sheet that is put into the page."""
    more = [el("meta", name="description", content=description)] if description is not None else []
    more += [el("link", rel="stylesheet", href=s) for s in _list(stylesheets)]
    if css is not None:
        more.append(el("style", css_style_text(css)))
    more += [el("script", src=s, defer=True) for s in _list(scripts)]
    h, at_head, at_body = c_void_p(), c_uint32(), c_uint32()
    _check(_L.bk_html_page(*_t(title, "title"), *_t(lang, "lang"), ctypes.byref(h), ctypes.byref(at_head), ctypes.byref(at_body)))
    doc = Document._own(h)
    for at, content, context in ((at_head, [more, head], "head"), (at_body, children, "body")):
        with _document(_nodes(content, context)) as d:
            _check(_L.bk_html_add_document(h, at, d._h, None))
    return doc


def _list(v):
    return [v] if isinstance(v, str) else v


# ------------------------------------------------------------------ CSS

def _properties(properties):
    items = properties.items() if isinstance(properties, _Mapping) else properties or ()
    items = [(_text_arg(n, "a property's name"), _text_arg(str(v) if isinstance(v, (int, float)) else v, "a property's value"))
             for n, v in items]
    arr = (_CAttr * max(len(items), 1))()
    for i, (n, v) in enumerate(items):
        arr[i] = _CAttr(n, len(n), v, len(v))
    return arr, len(items)


def css_rule(selectors, properties=None, *inside):
    """A rule of a style sheet, as text: ``web.css_rule("a:hover", {"color": "red"})``. `properties` is a dict, or pairs where a name comes
    twice; `inside` are the texts of rules in it. A sheet is its rules joined: ``"".join(rules)``.

    A selector or value that would end the rule, or that holds more than one, is a `data.DataError`: no text can get out of its place."""
    more = _t("".join(inside), "inside") if inside else (None, 0)
    return _out(_L.bk_css_rule, *_t(selectors, "selectors"), *_properties(properties), *more, guess=1024).decode("utf-8")


def css_at(name, prelude="", properties=None, *inside):
    """An at-rule, as text: ``web.css_at("media", "(width < 40em)", None, *rules)``. `name` is without the ``@``, `prelude` its conditions. With
    no properties and nothing inside it ends in a ``;``, as an ``@import`` does (an empty text inside gives an empty block)."""
    more = _t("".join(inside), "inside") if inside else (None, 0)
    return _out(_L.bk_css_at_rule, *_t(name, "name"), *_t(prelude, "prelude"), *_properties(properties), *more,
                guess=1024).decode("utf-8")


def css_style_text(css):
    """A style sheet as the text for a ``<style>`` element, which a ``</style`` in one of its strings would end."""
    b = _text_arg(css, "css")
    return _out(_L.bk_css_style_text, b, len(b), guess=2 * len(b) + 64).decode("utf-8")


# ------------------------------------------------------------------ templates

class Templates(_Handle):
    """Templates that use each other, by name, filled in from plain objects.

        pots = web.Templates()
        pots.add("card", '<li bk-if="pot.fired">{{pot.name}}</li>')
        pots.add("list", '<ul><bk-card bk-each="p in pots" pot="{{p}}"></bk-card></ul>')

    The guide says what can be in one. `schemes` are those that an address from a value may have (``("http", "https", "mailto")``); with
    ``comments=True`` the templates' comments stay in the pages. The limits (max_depth, max_string, max_nodes, max_input) are for a page."""

    _name = "templates"

    def __init__(self, *, schemes=None, comments=False, **limits):
        self._h = None
        o = _limits(limits)
        self._h = _new(_L.bk_templates_new)
        s = (None, 0) if schemes is None else _t(" ".join(_list(schemes)), "schemes")
        _check(_L.bk_templates_set_options(self._h, *s, _flag(comments, "comments"), o))

    def add(self, name, text, context=None):
        """Reads a template, or puts it in the place of the one with its name. It is a whole page if it starts with ``<!DOCTYPE html>`` or
        ``<html``. For a part of one that goes into an element such as a ``"tbody"`` or an ``"svg svg"``, that is the `context`.
        `data.DataError` says what is wrong in it, and where."""
        _check(_L.bk_templates_add(self._h, *_t(name, "name"), *_t(text, "text"), *_maybe(context, "context")))

    def load(self, folder):
        """Adds every ``.html`` file in a folder, not in those inside it, under its name without the ending."""
        p = _path(folder)
        _check(_L.bk_templates_load(self._h, p, len(p)))

    @property
    def names(self):
        """The templates' names, in order."""
        return _out(_L.bk_templates_names, self._h).decode("utf-8").splitlines()

    def check(self):
        """Raises `data.DataError` if a template uses a component or a slot that is not there."""
        _check(_L.bk_templates_check(self._h))

    def render(self, name, data=None):
        """Fills in a template from a dict or a `data.Document`: a `data.Document`, whose root is a list of what is in the page. A name that
        the data does not have, or a value that cannot be where it is put, is a `data.DataError` with its place in the template."""
        own = None if isinstance(data, Document) else Document({} if data is None else data)
        try:
            return Document._own(_new(_L.bk_templates_render, self._h, *_t(name, "name"), (own or data)._handle))
        finally:
            if own is not None:
                own.close()

    def render_html(self, name, data=None):
        """The same as HTML text."""
        with self.render(name, data) as d:
            return d.dumps("html")

    def __repr__(self):
        return f"web.Templates({self.names!r})"


# ------------------------------------------------------------------ the sanitizer

Removed = _namedtuple("Removed", "kind element attribute line column offset")
Removed.__doc__ = """What a `web.Sanitizer` took out: "element" (with all that was in it), "tags" (what was in it stayed), "attribute", "value" (of an
attribute that is on the list) or "comment"; the element's name, the attribute's or "", and its place."""


class Sanitizer(_Handle):
    """Cleans HTML from people you do not trust. It has a list of what is kept, at first the HTML Standard's, which has no pictures, forms
    or styles. Scripts, frames, ``on...`` attributes and ``javascript:`` are never kept: asking for one is a `data.DataError`.

        web.Sanitizer().clean('<p onclick="x()">Hi<script>x()</script></p>')   # <p>Hi</p>

    ``relative=False`` takes out addresses that go by the page they are on, such as ``/a``; ``comments``, ``data_attributes`` (``data-...``) and
    ``keep_text`` (of elements that are not on the list, such as a ``<font>``) keep these. The limits are max_depth, max_string,
    max_nodes and max_input."""

    _name = "sanitizer"
    _empty = 0

    def __init__(self, *, relative=True, comments=False, data_attributes=False, keep_text=False, **limits):
        self._h = None
        o = _limits(limits)
        self._h = _new(_L.bk_sanitizer_new, self._empty)
        flags = ((relative, "relative"), (comments, "comments"), (data_attributes, "data_attributes"), (keep_text, "keep_text"))
        _check(_L.bk_sanitizer_set_flags(self._h, sum(_flag(v, name) << i for i, (v, name) in enumerate(flags))))
        _check(_L.bk_sanitizer_set_limits(self._h, o))

    @classmethod
    def nothing(cls, **options):
        """One with nothing on its list."""
        self = cls.__new__(cls)
        self._empty = 1
        self.__init__(**options)
        return self

    def _names(self, fn, names, what):
        _check(fn(self._h, *_t(" ".join(names), what)))

    def allow_element(self, name, *attributes):
        """Keeps elements with that name (``"img"``, ``"svg image"``), with these attributes on them."""
        _check(_L.bk_sanitizer_allow_element(self._h, *_t(name, "name"), *_t(" ".join(attributes), "attributes")))

    def remove_element(self, name, keep_inside=False):
        """Takes out elements with that name: with all that is in them, or with ``keep_inside=True`` the element alone."""
        _check(_L.bk_sanitizer_remove_element(self._h, *_t(name, "name"), _flag(keep_inside, "keep_inside")))

    def allow_attributes(self, *names):
        """Keeps these attributes on every element. With ``id`` and ``name``, a text can take the names that a page's scripts look for."""
        self._names(_L.bk_sanitizer_allow_attributes, names, "names")

    def remove_attributes(self, *names):
        """Takes these attributes out everywhere."""
        self._names(_L.bk_sanitizer_remove_attributes, names, "names")

    def allow_styles(self, *properties):
        """Keeps these CSS properties in ``style`` attributes, with values that are plain: words, numbers, colours, sums."""
        self._names(_L.bk_sanitizer_allow_styles, properties, "properties")

    def allow_scheme(self, scheme):
        """Keeps addresses with this scheme, such as ``"tel"`` (at first "http", "https" and "mailto")."""
        _check(_L.bk_sanitizer_allow_scheme(self._h, *_t(scheme, "scheme")))

    def remove_scheme(self, scheme):
        """Takes out addresses with this scheme."""
        _check(_L.bk_sanitizer_remove_scheme(self._h, *_t(scheme, "scheme")))

    def link_rel(self, rel):
        """Gives each link this ``rel`` in the place of its own: ``"nofollow ugc"`` tells search engines that the link is not yours."""
        _check(_L.bk_sanitizer_link_rel(self._h, *_t(rel, "rel")))

    def allows(self, name):
        """Whether elements with that name are kept."""
        return bool(_check(_L.bk_sanitizer_allows(self._h, *_t(name, "name"))))

    def clean(self, html, context="div"):
        """The HTML with only what is on the list, for a place in a `context` element. Any text can be cleaned; only the limits are errors."""
        b = _text_arg(html, "html")
        c = _text_arg(context, "context")
        return _out(lambda *out: _L.bk_sanitizer_clean(self._h, b, len(b), c, len(c), *out, None), guess=2 * len(b) + 64).decode("utf-8")

    def clean_report(self, html, context="div"):
        """The same, and what was taken out: ``(html, a list of up to 1,000 web.Removed)``."""
        h, n = c_void_p(), c_size_t()
        _check(_L.bk_sanitizer_clean(self._h, *_t(html, "html"), *_t(context, "context"), None, 0, ctypes.byref(n), ctypes.byref(h)))
        return self.clean(html, context), [Removed(**{"attribute": r.pop("name"), **r}) for r in _plain(h)]

    def clean_node(self, node):
        """Cleans what is in a `data.Node`, such as a page's ``<body>``. The element itself stays as it is."""
        _check(_L.bk_sanitizer_clean_node(self._h, node._h, node.id))


def _plain(h):
    try:
        return _to_python(h, _root(h), False)
    finally:
        _free(h)


# ------------------------------------------------------------------ Markdown

class Markdown(_Handle):
    """Makes HTML from Markdown: CommonMark, and GitHub's additions unless they are turned off.

        web.Markdown().to_html("# Clay\\n\\nRed, *wet*")   # <h1>Clay</h1>\\n<p>Red, <em>wet</em></p>\\n

    ``heading_ids=True`` gives headings an ``id`` made from their words. ``formulas=True`` reads ``$x^2$`` in running text and ``$$x^2$$`` on
    a line of its own as formulas (see `web.formula`); one that cannot be read is shown as it is, marked as an error. `code_blocks` is a function that makes the element for a block of
    code, to colour it: it gets what is written behind the fence (``"rust"``) and the code, and returns what `web.el` takes as a child, or None for
    the usual ``<pre>``. What it raises comes out of the call it was for. `sanitizer` cleans all that comes out, for texts from
    people you do not trust (a copy: later changes to it do not count). The limits are max_depth, max_string, max_nodes and max_input."""

    _name = "markdown"

    def __init__(self, *, tables=True, strikethrough=True, task_lists=True, bare_links=True, heading_ids=False, formulas=False,
                 code_blocks=None, sanitizer=None, **limits):
        self._h, self._held = None, _Held()
        o = _limits(limits)
        flags = ((tables, "tables"), (strikethrough, "strikethrough"), (task_lists, "task_lists"), (bare_links, "bare_links"),
                 (heading_ids, "heading_ids"), (formulas, "formulas"))
        self._h = _new(_L.bk_markdown_new, sum(_flag(v, name) << i for i, (v, name) in enumerate(flags)))
        _check(_L.bk_markdown_set_limits(self._h, o))
        if sanitizer is not None:
            if not isinstance(sanitizer, Sanitizer):
                raise TypeError(f"sanitizer must be a web.Sanitizer, not {type(sanitizer).__name__}")
            _check(_L.bk_markdown_set_sanitizer(self._h, sanitizer._h))
        if code_blocks is not None:
            def run(user, info, info_len, code, code_len, out):
                made = code_blocks(_string(info, info_len), _string(code, code_len))
                if made is None:
                    return 0
                _give(made, out)
                return 1

            _set(_L.bk_markdown_set_code_blocks, self._held, self._h, _CCode, _CODE_CB, _guard(run))

    @classmethod
    def commonmark(cls, **options):
        """CommonMark and nothing else."""
        return cls(**{"tables": False, "strikethrough": False, "task_lists": False, "bare_links": False, **options})

    def to_html(self, text):
        """The HTML for a text. Every text is Markdown."""
        b = _text_arg(text, "text")
        return _again(_out, _L.bk_markdown_to_html, self._h, b, len(b), guess=8 * len(b) + 4096).decode("utf-8")

    def to_document(self, text):
        """The same as a `data.Document`, whose root is a list of what is in the text."""
        return Document._own(_again(_new, _L.bk_markdown_to_document, self._h, *_t(text, "text")))


def formula(tex, *, display=False):
    """A formula in TeX's notation as MathML, which browsers show by themselves: a `web.TrustedHtml` for `web.el`, whose ``html`` is the text.

        web.formula(r"\\frac{a}{2}").html   # <math><mfrac><mi>a</mi><mn>2</mn></mfrac></math>

    `tex` is without ``$`` around it. ``display=True`` is for one on a line of its own, with big sums. One that cannot be read is a
    `data.DataError`, which has the place. What comes from here is safe, whoever wrote the formula."""
    b = _text_arg(tex, "tex")
    how = _flag(display, "display")
    return TrustedHtml(_again(_out, _L.bk_formula_to_mathml, b, len(b), how, guess=40 * len(b) + 256).decode("utf-8"))


# ------------------------------------------------------------------ sites

Problem = _namedtuple("Problem", "place what kind message")
Problem.__doc__ = """Something wrong with a `web.Site`: the page or file that it is in (its address with a ``/`` in front), the link or what else is wrong,
and why, as a `kind` ("not-there", "no-slash", "no-place", "leaves-site", "bad-address", "no-source", "two-places", "same-file",
"not-in-menu", "other-tree") and a `message`."""
Problem.__str__ = lambda p: f"{p.place}: {p.what} ({p.message})"

OutsideLink = _namedtuple("OutsideLink", "place link")
OutsideLink.__doc__ = """A link to another site, and the page or style sheet that it is on. Such links are not looked at."""

SiteReport = _namedtuple("SiteReport", "problems outside links")
SiteReport.__doc__ = """What `web.Site.check` found: lists of `web.Problem` and `web.OutsideLink`, and how many links were followed."""

Built = _namedtuple("Built", "pages files written removed outside links")
Built.__doc__ = """What `web.Site.build` did: how many pages and files the site has, how many files were not there before or were other than now,
how many of an earlier build were taken away; and the links, as in `web.SiteReport`."""


def _found(r):
    r["problems"] = [Problem(**p) for p in r["problems"]]
    r["outside"] = [OutsideLink(**o) for o in r["outside"]]
    return r


def menu_list(items):
    """The ``menu`` or ``trail`` of a layout's view (`Site.layout`) as a ``<ul>`` of links, with more of them in it."""
    return el("ul", [el("li", el("a", m["title"], href=m["link"], aria_current="page" if m["here"] else None),
                        menu_list(m["inside"]) if m["inside"] else None) for m in items])


class Site(_Handle):
    """A site to be built: pages in a layout, with a menu, and links that are all followed before anything is written.

        site = web.Site("https://example.com/kiln/", "The Kiln")
        site.add("", web.Markdown().to_document("# Welcome\\n\\nSee [clay](clay.md)."), source="docs/home.md")
        site.add("clay/", web.el("p", "Red."), "Clay", source="docs/clay.md")
        site.build("out")

    The address is where it will be. A link in any page can start with ``site:``, for an address of the site. `folder` is the one that the
    paths of `Site.copy` start from (the one the program runs in); `search_index` and `sitemap` are the addresses of these files,
    or None for none."""

    _name = "site"

    def __init__(self, address, name, *, lang="en", folder=None, search_index="search.json", sitemap="sitemap.xml"):
        self._h, self._held = None, _Held()
        self._h = _new(_L.bk_site_new, *_t(address, "address"), *_t(name, "name"))
        _check(_L.bk_site_set_lang(self._h, *_t(lang, "lang")))
        if folder is not None:
            p = _path(folder)
            _check(_L.bk_site_set_folder(self._h, p, len(p)))
        _check(_L.bk_site_set_search_index(self._h, *_maybe(search_index, "search_index")))
        _check(_L.bk_site_set_sitemap(self._h, *_maybe(sitemap, "sitemap")))

    def add(self, address, content, title=None, *, menu_title=None, description=None, source=None, under="", changed=None, data=None,
            in_menu=None, in_sitemap=None, in_search=None, starts_part=False):
        """Adds a page at an address of the site: ``""`` for the first, ``"guides/audio/"``, ``"404.html"``. `content` is what `web.el` takes as
        a child, or a list of these; the title is the text of the first ``<h1>`` in it if there is no other.

        - `menu_title`: its name in menus, if that is not its title
        - `description`: what search engines show (else the start of its first paragraph)
        - `source`: the file it was written in, such as ``"docs/clay.md"``, by which links in other files name it. Links in the page's own
          text then start from that file
        - `under`: the address of the page that it is under in the menu, or None for none (``""``: the one whose address its own starts with)
        - `changed`: the day of its last change for the sitemap, a `datetime.date` or ``"2026-12-30"``
        - `data`: anything its layout needs to know
        - `in_menu`, `in_sitemap`, `in_search`: whether these have it (yes, but for ``404.html``)
        - `starts_part`: it is the first page of a part, such as a book: it has no page before it, and the last one under it none after it"""
        if isinstance(changed, _datetime.date):
            changed = changed.strftime("%Y-%m-%d")
        o = _CSitePage()
        _check(_L.bk_site_page_default(ctypes.byref(o)))
        for name, v in (("menu_title", menu_title), ("description", description), ("source", source), ("under", under or None),
                        ("changed", changed)):
            b, n = _maybe(v, name)
            setattr(o, name, b)
            setattr(o, name + "_len", n)
        o.under_none = under is None
        for name, v in (("in_menu", in_menu), ("in_sitemap", in_sitemap), ("in_search", in_search)):
            setattr(o, name, _USUAL if v is None else _flag(v, name))
        o.starts_part = _flag(starts_part, "starts_part")
        more = data if isinstance(data, Document) else None if data is None else Document(data)
        o.data = more._handle if more is not None else None
        with _document(content) as d:
            _check(_L.bk_site_add_page(self._h, *_t(address, "address"), *_maybe(title, "title"), d._h, ctypes.byref(o)))

    def add_file(self, address, content):
        """Adds a file from memory, bytes or a str (as UTF-8): a style sheet, a script, a picture."""
        b = content.encode("utf-8") if isinstance(content, str) else bytes(memoryview(content))
        _check(_L.bk_site_add_file(self._h, *_t(address, "address"), b, len(b)))

    def add_files(self, files):
        """Adds what `web.make_picture`, `web.make_sprites` or `web.make_icons` made. For icons, every page also gets their links."""
        if not isinstance(files, WebFiles):
            raise TypeError(f"expected web.WebFiles, not {type(files).__name__}")
        _check(_L.bk_site_add_files(self._h, files._h))

    def copy(self, path, address):
        """Adds a file from disk, which is read when the site is built. Its path is also its name for links in pages with a `source`."""
        _check(_L.bk_site_copy(self._h, *_t(_fspath(path), "path"), *_t(address, "address")))

    def copy_folder(self, path, address=""):
        """Adds all files in a folder and the folders in it, but for those whose names start with a dot. `address` is ``""`` or ends
        with ``/``."""
        _check(_L.bk_site_copy_folder(self._h, *_t(_fspath(path), "path"), *_t(address, "address")))

    def add_head(self, *elements):
        """Adds elements at the end of every page's ``<head>``, whatever its layout."""
        with _document(_nodes(elements, "head")) as d:
            _check(_L.bk_site_add_head(self._h, d._h))

    def stylesheet(self, address):
        """Links every page to a style sheet of the site."""
        _check(_L.bk_site_stylesheet(self._h, *_t(address, "address")))

    def templates(self, templates, name):
        """Makes each page with the template of that name, from a copy of the `web.Templates`. The names in it are those of `Site.layout`."""
        if not isinstance(templates, Templates):
            raise TypeError(f"expected web.Templates, not {type(templates).__name__}")
        _check(_L.bk_site_set_templates(self._h, templates._h, *_t(name, "name")))

    def layout(self, make):
        """Lets a function make each page (None: the plain layout again). It returns a `web.page`, or None for the plain layout, and gets a dict:

        - ``site``: ``name``, ``url``, ``lang``
        - ``page``: ``title``, ``description``, ``address``, ``url``, ``data``
        - ``body``: what is in the page, a `web.TrustedHtml`
        - ``menu``, ``trail``: lists of ``title``, ``link``, ``here``, ``inside`` (`web.menu_list` makes a ``<ul>`` of one)
        - ``previous``, ``next``: ``title`` and ``link``, or None
        - ``headings``: a list of ``id``, ``level``, ``text``, ``link``

        What it raises comes out of the call it was for. It can be used as a decorator."""
        def run(user, view, out):
            view = _to_python(view, _root(view), False)
            view["body"] = TrustedHtml(view["body"])
            made = make(view)
            if made is None:
                return 0
            _give(made, out)
            return 1

        _set(_L.bk_site_set_layout, self._held, self._h, _CLayout, _LAYOUT_CB, None if make is None else _guard(run))
        return make

    def elsewhere(self, find):
        """Says where links lead that name a file no page was made from. The function gets the file, from the folder that all sources are in, and what
        is after the ``#``, and returns the link, or None for nowhere. It can be used as a decorator."""
        def run(user, file, file_len, place, place_len, buf, cap, size):
            link = find(_string(file, file_len), _string(place, place_len))
            if link is None:
                return 0
            b = _text_arg(link, "the link")
            ctypes.memmove(buf, b, min(cap, len(b)))
            size[0] = len(b)
            return 1

        _set(_L.bk_site_set_elsewhere, self._held, self._h, _CElsewhere, _ELSEWHERE_CB, None if find is None else _guard(run))
        return find

    def allow(self, start):
        """Does not follow links to addresses that start with this: ``"reference/rust/"`` in the site, for pages that something else puts there, or
        ``"/shop/"`` beside it."""
        _check(_L.bk_site_allow(self._h, *_t(start, "start")))

    def check(self):
        """Makes every page and follows every link: a `web.SiteReport`."""
        h = c_void_p()
        _again(lambda: _check(_L.bk_site_check(self._h, ctypes.byref(h))))
        return SiteReport(**_found(_plain(h)))

    def page_html(self, address):
        """One page as HTML, as it will be written. Its links are not checked."""
        return _again(_out, _L.bk_site_page_html, self._h, *_t(address, "address"), guess=1 << 18).decode("utf-8")

    def build(self, folder):
        """Writes the site to a folder, which is made if there is none: a `web.Built`. If `Site.check` would find a problem, it is a
        `data.DataError` with all of them, and nothing is written.

        Built again into the same folder, files that are the same are left alone, and those that the last build wrote and this one does not
        are taken away. A folder that has other things in it, and no ``.brightkiln-site`` from an earlier build, is refused."""
        p = _path(folder)
        r = _found(_plain(_again(_new, _L.bk_site_build, self._h, p, len(p))))
        del r["problems"]
        return Built(**r)


# ------------------------------------------------------------------ pictures

WebFile = _namedtuple("WebFile", "address data")
WebFile.__doc__ = """A file that was made, and where it belongs in a site."""


def _raster(r):
    from .imaging import Raster
    if not isinstance(r, Raster):
        raise TypeError(f"expected an imaging.Raster, not {type(r).__name__}")
    return r._handle


def _icheck(code):
    from .imaging import _check
    return _check(code)


def _color(v, name):
    try:
        r, g, b = v
        ok = all(isinstance(c, int) and 0 <= c <= 255 for c in (r, g, b))
    except (TypeError, ValueError):
        ok = False
    if not ok:
        raise ValueError(f"{name} must be three numbers from 0 to 255, not {v!r}")
    return r << 16 | g << 8 | b


class WebFiles(_Handle):
    """Files that `web.make_picture`, `web.make_sprites` or `web.make_icons` made, and what shows them on a page. `Site.add_files` adds them to a
    site; `files` has them one by one."""

    _name = "web_files"

    def __init__(self, *args):
        raise TypeError("make these with web.make_picture, web.make_sprites or web.make_icons")

    @classmethod
    def _own(cls, h, names=()):
        self = object.__new__(cls)
        self._h, self._names = h, names
        return self

    @property
    def files(self):
        """The files: a list of `web.WebFile`, each an address such as ``"images/pot-480.webp"`` and bytes."""
        n = c_size_t()
        _check(_L.bk_web_files_count(self._h, ctypes.byref(n)))
        return [WebFile(_out(_L.bk_web_files_address, self._h, i).decode("utf-8"), _out(_L.bk_web_files_bytes, self._h, i, guess=1 << 16))
                for i in range(n.value)]

    def element(self, root="site:"):
        """The ``<picture>`` or ``<img>`` that shows a picture. `root` is put in front of the files' addresses: ``site:`` on a page of a `web.Site`,
        else ``/`` or ``../``."""
        return self.links(root)[0]

    def links(self, root="site:"):
        """The elements for a page's ``<head>`` that name a site's icons, which `Site.add_files` adds by itself."""
        return _plain(_new(_L.bk_web_files_element, self._h, *_t(root, "root")))

    def sprite(self, name, label=""):
        """The element that shows a sprite. `label` says what it is or does, for people who cannot see it; with ``""`` it is decoration, and not
        told."""
        return _plain(_new(_L.bk_web_sprite_element, self._h, *_t(name, "name"), *_t(label, "label")))[0]

    @property
    def sprites(self):
        """Where each sprite is in its sheet: a dict of names to ``(x, y, width, height)`` in the sheet's pixels."""
        return {name: self._place(i)[:4] for i, name in enumerate(self._names)}

    def _place(self, i):
        v = [c_uint32() for _ in range(6)]
        _check(_L.bk_web_sprite_place(self._h, i, *map(ctypes.byref, v)))
        return tuple(x.value for x in v)


def open_picture(path):
    """Opens a picture from disk as pages show it, an `imaging.Raster`: turned as its camera says, in sRGB colours."""
    from .imaging import Raster
    p = _path(path)
    return Raster._adopt(_new(_L.bk_web_picture_open, p, len(p), check=_icheck).value)


def make_picture(raster, name, alt="", *, widths=None, sizes=None, quality=80, lossless=False, lazy=True):
    """Makes a picture's files, of which a browser fetches the one that fits: `web.WebFiles`. Each of `widths` (480, 960, 1440 and 1920 pixels) is
    made as WebP, and as JPEG or PNG for older browsers, but none larger than the picture. Their addresses start with `name`:
    ``"images/pot"`` gives ``images/pot-480.webp``. `alt` says what is to be seen, for people who cannot see it; ``""`` if it is only
    decoration.

    `sizes` is how wide the page shows it, as in HTML: ``"(max-width: 40em) 100vw, 40em"`` (else the whole window). `quality` is 1 to 100;
    ``lossless=True`` keeps every pixel, for drawings and screenshots. ``lazy=False`` is for what is at the top of a page."""
    o = _CPicture()
    _icheck(_L.bk_web_picture_default(ctypes.byref(o)))
    if widths is not None:
        widths = [_number(w, "widths") for w in widths]
        o.widths, o.width_count = (c_uint32 * max(len(widths), 1))(*widths), len(widths)
    o.sizes, o.sizes_len = _maybe(sizes, "sizes")
    o.quality, o.lossless, o.lazy = _number(quality, "quality"), _flag(lossless, "lossless"), _flag(lazy, "lazy")
    return WebFiles._own(_new(_L.bk_web_picture_make, _raster(raster), *_t(name, "name"), *_t(alt, "alt"), ctypes.byref(o), check=_icheck))


def make_sprites(address, rasters, *, scale=1, png=False):
    """Puts small pictures into one file, with a style sheet that shows each: `web.WebFiles`. ``"images/icons"`` gives ``images/icons.webp``,
    ``images/icons.css`` and the CSS class ``icons``. `rasters` is a dict of names (ASCII letters, digits, ``-`` and ``_``) to
    `imaging.Raster`. `scale` is how many of their pixels are one of the page: with 2, they are sharp on screens with small pixels."""
    items = [(name, _text_arg(name, "name"), _raster(r)) for name, r in rasters.items()]
    arr = (_CSprite * max(len(items), 1))(*((b, len(b), h) for _, b, h in items))
    h = _new(_L.bk_web_sprites_make, *_t(address, "address"), arr, len(items), _number(scale, "scale"), _flag(png, "png"), check=_icheck)
    return WebFiles._own(h, tuple(name for name, _, _ in items))


def make_icons(raster, name, *, short_name=None, display=None, svg=None, background=(255, 255, 255), theme=None):
    """Makes a site's icons, for browser tabs, bookmarks and the home screens of phones, from a square picture of at least 512 pixels:
    `web.WebFiles`, which belong at the start of a site. `name` is the site's, and `short_name` the one under an icon (about 12 letters fit).

    `display` is how a phone opens the site from its home screen: ``"browser"``, ``"minimal-ui"``, ``"standalone"`` or ``"fullscreen"``. `svg` is
    the text of the same icon as an SVG picture, `background` what is behind its clear parts where phones show none, and `theme` the
    colour of the browser's own bars, both as ``(red, green, blue)``."""
    o = _CIcons()
    _icheck(_L.bk_web_icons_default(ctypes.byref(o)))
    for key, v in (("short_name", short_name), ("display", display), ("svg", svg)):
        b, n = _maybe(v, key)
        setattr(o, key, b)
        setattr(o, key + "_len", n)
    o.background = _color(background, "background")
    if theme is not None:
        o.theme = _color(theme, "theme")
    return WebFiles._own(_new(_L.bk_web_icons_make, _raster(raster), *_t(name, "name"), ctypes.byref(o), check=_icheck))
