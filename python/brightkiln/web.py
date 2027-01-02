"""Web documents: the web's encodings, CSS as data, CSS selectors, URLs and international host names, each as browsers have them (0.37);
pages, style sheets, templates, clean HTML, Markdown, sites and pictures for them, and what each element of a page looks like (0.38). HTML itself is a format of
`brightkiln.data`. A thin layer over the C calls ``bk_encoding_*``, ``bk_css_*``, ``bk_url_*``, ``bk_idna_*``, ``bk_html_*``, ``bk_templates_*``,
``bk_sanitizer_*``, ``bk_markdown_*``, ``bk_site_*`` and ``bk_web_*`` (Rust's ``brightkiln::web``).

    from brightkiln import data, web

    page = data.Document.parse('<nav><a href="a.html">A</a><a class=external href="//x.example">X</a></nav>', "html")
    for a in page.query_all("nav a[href]:not(.external)"):
        print(web.Url(a.attr("href"), base="https://example.com/docs/"))   # https://example.com/docs/a.html

    print(web.page("Clay", web.el("h1", "Red & blue")).dumps("html"))

Encodings are named by any of their labels ("utf-8", "latin1", "shift-jis"...) and come back by the standard's name. What is wrong
in a text raises `data.DataError`, a ``ValueError``; its places are lines and columns, or bytes of the text as UTF-8.
"""
import ctypes
import ipaddress as _ipaddress
from collections import namedtuple as _namedtuple
from collections.abc import Mapping as _Mapping
from ctypes import POINTER, Structure, c_char_p, c_int32, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from . import _L, _last_error
from ._web_cascade import (  # (each a file of its own)
    AppliedDeclaration, Cascade, ComputedStyle, Media, RichPage, Styles, TextLink,)
from ._web_make import (
    Built, Markdown, OutsideLink, Problem, Removed, Sanitizer,
    Site, SiteReport, Templates, TrustedHtml, WebFile, WebFiles,
    css_at, css_rule, css_style_text, el, formula, make_icons, make_picture,
    make_sprites, menu_list, open_picture, page, svg,)
from .data import (_READ_KEYS, DataError, Document, Node, _CAttr, _check, _number, _encoding, _err_text, _flag,
                   _input, _options, _Opts, _out, _query, _query_all, _root, _text_arg, _to_python, _free)

if not hasattr(_L, "bk_url_parse"):  # pragma: no cover - only for a library built without the "html" feature
    raise ImportError("this libbrightkiln was built without web documents (cargo feature \"html\")")

__all__ = [
    "AppliedDeclaration",
    "Built",
    "Cascade",
    "ComputedStyle",
    "Decoded",
    "Decoder",
    "Encoded",
    "Encoder",
    "Markdown",
    "Media",
    "OutsideLink",
    "Problem",
    "Removed",
    "RichPage",
    "Sanitizer",
    "Selector",
    "Site",
    "SiteReport",
    "Specificity",
    "Styles",
    "Templates",
    "TextLink",
    "TrustedHtml",
    "Url",
    "UrlError",
    "UrlIssue",
    "WebFile",
    "WebFiles",
    "check_url",
    "css_at",
    "css_rule",
    "css_style_text",
    "decode",
    "el",
    "encode",
    "encoding_from_bom",
    "encoding_from_html",
    "encoding_labels",
    "formula",
    "encoding_name",
    "encoding_output",
    "encodings",
    "format_query",
    "host_to_ascii",
    "host_to_unicode",
    "make_icons",
    "make_picture",
    "make_sprites",
    "menu_list",
    "open_picture",
    "page",
    "parse_css",
    "parse_css_components",
    "parse_css_declarations",
    "parse_query",
    "percent_decode",
    "percent_encode",
    "punycode_decode",
    "punycode_encode",
    "quote_ident",
    "quote_string",
    "svg",
]


class _CResult(Structure):
    _fields_ = [("encoding", c_uint32), ("reserved", c_uint32), ("errors", c_uint64)]


class _CCssOpts(Structure):
    _fields_ = [("struct_size", c_size_t), ("encoding", c_uint32), ("fallback", c_uint32), ("max_errors", c_uint32),
                ("reserved", c_uint32)]


class _CSpecificity(Structure):
    _fields_ = [("ids", c_uint32), ("classes", c_uint32), ("types", c_uint32)]


class _CUrlInfo(Structure):
    _fields_ = [("host_kind", c_uint32), ("address", c_uint8 * 16), ("port", c_int32), ("port_or_default", c_int32),
                ("is_special", c_uint8), ("is_opaque", c_uint8), ("has_query", c_uint8), ("has_fragment", c_uint8)]


_P, _S, _U, _B = c_void_p, c_size_t, c_uint32, c_char_p
_PS, _PU, _PP, _O, _C = POINTER(c_size_t), POINTER(c_uint32), POINTER(c_void_p), POINTER(_Opts), POINTER(_CCssOpts)
_TEXT_OUT = [_P, _S, _PS]
for _n, _a in {
    "bk_encoding_from_bom": [_B, _S, _PU, _PS],
    "bk_encoding_from_html": [_B, _S, _PU],
    "bk_encoding_name": [_U, *_TEXT_OUT],
    "bk_encoding_labels": [_U, *_TEXT_OUT],
    "bk_encoding_output": [_U, _PU],
    "bk_encoding_decode": [_U, _B, _S, *_TEXT_OUT, POINTER(_CResult)],
    "bk_encoding_decode_strict": [_U, _B, _S, *_TEXT_OUT],
    "bk_encoding_encode": [_U, _B, _S, *_TEXT_OUT, POINTER(_CResult)],
    "bk_encoding_encode_strict": [_U, _B, _S, *_TEXT_OUT],
    "bk_encoding_stream_new": [_U, _U, _PP],
    "bk_encoding_stream_free": [_P],
    "bk_encoding_stream_feed": [_P, _B, _S],
    "bk_encoding_stream_finish": [_P],
    "bk_encoding_stream_info": [_P, _PS, POINTER(c_uint64)],
    "bk_encoding_stream_take": [_P, *_TEXT_OUT],
    "bk_css_options_default": [_C],
    "bk_css_parse": [_B, _S, _O, _C, _PP],
    "bk_css_parse_declarations": [_B, _S, _O, _C, _PP],
    "bk_css_parse_components": [_B, _S, _O, _PP],
    "bk_css_quote_ident": [_B, _S, *_TEXT_OUT],
    "bk_css_quote_string": [_B, _S, *_TEXT_OUT],
    "bk_css_selector_new": [_B, _S, POINTER(_CAttr), _S, _S, _S, _PP],
    "bk_css_selector_free": [_P],
    "bk_css_selector_text": [_P, *_TEXT_OUT],
    "bk_css_selector_specificities": [_P, POINTER(_CSpecificity), _S, _PS],
    "bk_css_selector_query": [_P, _P, _U, _PU],
    "bk_css_selector_query_all": [_P, _P, _U, _PU, _S, _PS],
    "bk_css_selector_matches": [_P, _P, _U],
    "bk_css_selector_closest": [_P, _P, _U, _PU],
    "bk_url_parse": [_B, _S, _P, _U, _PP],
    "bk_url_check": [_B, _S, _P, _U, _S, _PP],
    "bk_url_error_code": _TEXT_OUT,
    "bk_url_clone": [_P, _PP],
    "bk_url_free": [_P],
    "bk_url_get": [_P, _U, *_TEXT_OUT],
    "bk_url_set": [_P, _U, _B, _S],
    "bk_url_info": [_P, POINTER(_CUrlInfo)],
    "bk_url_display": [_P, *_TEXT_OUT],
    "bk_url_segments": [_P, _PP],
    "bk_url_params_parse": [_B, _S, _PP],
    "bk_url_params_write": [POINTER(_CAttr), _S, _U, *_TEXT_OUT],
    "bk_url_percent_encode": [_B, _S, *_TEXT_OUT],
    "bk_url_percent_decode": [_B, _S, *_TEXT_OUT],
    "bk_idna_to_ascii": [_B, _S, _U, *_TEXT_OUT],
    "bk_idna_to_unicode": [_B, _S, _U, *_TEXT_OUT],
    "bk_idna_punycode_encode": [_B, _S, *_TEXT_OUT],
    "bk_idna_punycode_decode": [_B, _S, *_TEXT_OUT],
}.items():
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_int32, _a
for _n in ("bk_encoding_stream_live_handles", "bk_css_selector_live_handles", "bk_url_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
del _n, _a


def _text(fn, *args, guess=256):
    return _out(fn, *args, guess=guess).decode("utf-8")


def _bytes(v, name="data"):
    if not isinstance(v, (bytes, bytearray, memoryview)):
        raise TypeError(f"{name} must be bytes, not {type(v).__name__}")
    return bytes(v)


def _plain(h):
    """The document in the handle `h`, which is freed, as plain objects."""
    try:
        return _to_python(h, _root(h), False)
    finally:
        _free(h)


# ------------------------------------------------------------------ encodings

Decoded = _namedtuple("Decoded", "text encoding errors")
Decoded.__doc__ = """What `web.decode` read: the `text`, the name of the `encoding` it was in (a byte order mark wins over the one
asked for), and how many byte sequences were not valid (`errors`), each read as U+FFFD."""

Encoded = _namedtuple("Encoded", "data encoding errors")
Encoded.__doc__ = """What `web.encode` wrote: the bytes (`data`), the name of the `encoding` (see `web.encoding_output`), and how many
characters it lacks (`errors`), each written as ``&#1234;``."""


def _name(n):
    return _text(_L.bk_encoding_name, n, guess=16)


def encodings():
    """The names of the 40 encodings that the web has, in the standard's order."""
    return [_name(n) for n in range(1, 41)]


def encoding_name(label):
    """The name of the encoding that a label names (``"latin1"`` is ``"windows-1252"`` on the web), or None if no encoding has
    it. Case and spaces around it don't count."""
    b = _text_arg(label, "label")
    n = c_uint32()
    return _name(n.value) if _check(_L.bk_encoding_from_label(b, len(b), ctypes.byref(n))) else None


def encoding_labels(encoding):
    """Every label that names an encoding, in lower case."""
    return _text(_L.bk_encoding_labels, _encoding(encoding)).splitlines()


def encoding_output(encoding):
    """The name of the encoding to write where `encoding` was read: itself, but UTF-8 for UTF-16 and "replacement", which are
    never written. Everything here that encodes goes through it."""
    n = c_uint32()
    _check(_L.bk_encoding_output(_encoding(encoding), ctypes.byref(n)))
    return _name(n.value)


def encoding_from_bom(data):
    """The encoding that a byte order mark at the start of `data` names, as ``(name, the mark's length)``, or None."""
    b = _bytes(data)
    n, size = c_uint32(), c_size_t()
    if _check(_L.bk_encoding_from_bom(b, len(b), ctypes.byref(n), ctypes.byref(size))):
        return _name(n.value), size.value
    return None


def encoding_from_html(data):
    """The name of the encoding that the start of an HTML page declares in a ``<meta>``, or None. Reading a page does this by
    itself."""
    b = _bytes(data)
    n = c_uint32()
    return _name(n.value) if _check(_L.bk_encoding_from_html(b, len(b), ctypes.byref(n))) else None


def decode(data, encoding="utf-8", *, strict=False):
    """Reads bytes as browsers do: a `web.Decoded`, with what is not valid as U+FFFD. A byte order mark wins over `encoding` and
    is left out. ``strict=True`` raises `data.DataError` at the first byte that is not valid, and takes a mark as text."""
    b, n = _bytes(data), _encoding(encoding)
    if strict:
        return Decoded(_text(_L.bk_encoding_decode_strict, n, b, len(b), guess=2 * len(b) + 16), _name(n), 0)
    r, size = _CResult(), c_size_t()
    cap = 2 * len(b) + 16
    while True:
        buf = ctypes.create_string_buffer(cap)
        _check(_L.bk_encoding_decode(n, b, len(b), buf, cap, ctypes.byref(size), ctypes.byref(r)))
        if size.value <= cap:
            return Decoded(buf.raw[:size.value].decode("utf-8"), _name(r.encoding), r.errors)
        cap = size.value


def encode(text, encoding="utf-8", *, strict=False):
    """Writes text in an encoding (in `web.encoding_output` of it): a `web.Encoded`. Characters that it lacks become ``&#1234;``, as
    in forms on the web; ``strict=True`` raises `data.DataError` at the first."""
    b, n = _text_arg(text, "text"), _encoding(encoding)
    if strict:
        out = _out(_L.bk_encoding_encode_strict, n, b, len(b), guess=2 * len(b) + 16)
        return Encoded(out, encoding_output(encoding), 0)
    r, size = _CResult(), c_size_t()
    cap = 2 * len(b) + 16
    while True:
        buf = ctypes.create_string_buffer(cap)
        _check(_L.bk_encoding_encode(n, b, len(b), buf, cap, ctypes.byref(size), ctypes.byref(r)))
        if size.value <= cap:
            return Encoded(buf.raw[:size.value], _name(r.encoding), r.errors)
        cap = size.value


class _Handle:
    """Something the library holds, freed with this object."""

    _free_call = None

    def __del__(self, _L=_L):
        try:
            h, self._h = self._h, None
            if h:
                getattr(_L, self._free_call)(h)
        except Exception:
            pass


class _Stream(_Handle):
    _free_call = "bk_encoding_stream_free"

    def __init__(self, encoding, direction):
        self._h = None
        h = c_void_p()
        _check(_L.bk_encoding_stream_new(_encoding(encoding), direction, ctypes.byref(h)))
        self._h = h

    def _took(self):
        n = c_size_t()
        _check(_L.bk_encoding_stream_info(self._h, ctypes.byref(n), None))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_encoding_stream_take(self._h, buf, n.value, ctypes.byref(n)))
        return buf.raw[:n.value]

    def _feed(self, b):
        _check(_L.bk_encoding_stream_feed(self._h, b, len(b)))
        return self._took()

    def _finish(self):
        _check(_L.bk_encoding_stream_finish(self._h))
        return self._took()

    @property
    def errors(self):
        """How many errors there were so far (see `web.Decoded` and `web.Encoded`)."""
        n = c_uint64()
        _check(_L.bk_encoding_stream_info(self._h, None, ctypes.byref(n)))
        return n.value

    @staticmethod
    def live_handles():
        """How many decoders and encoders are alive in the library (for leak checks)."""
        return _L.bk_encoding_stream_live_handles()


class Decoder(_Stream):
    """Reads an encoding a piece at a time, however the pieces are cut: `Decoder.feed` bytes and `Decoder.finish`, each of which
    gives the text that came of it. Altogether the same as `web.decode`."""

    def __init__(self, encoding="utf-8"):
        super().__init__(encoding, 0)

    def feed(self, data):
        """Reads more bytes; returns the text so far as it is complete."""
        return self._feed(_bytes(data)).decode("utf-8")

    def finish(self):
        """Ends the input; returns the rest of the text. The decoder can then read another input."""
        return self._finish().decode("utf-8")


class Encoder(_Stream):
    """Writes an encoding a piece at a time: `Encoder.feed` text and `Encoder.finish`, each of which gives bytes. Altogether the
    same as `web.encode`."""

    def __init__(self, encoding="utf-8"):
        super().__init__(encoding, 1)

    def feed(self, text):
        """Writes more text; returns its bytes."""
        return self._feed(_text_arg(text, "text"))

    def finish(self):
        """Ends the text; returns the bytes that end it (ISO-2022-JP has some). The encoder can then write another."""
        return self._finish()


# ------------------------------------------------------------------ CSS

def _css(fn, src, options):
    o = _CCssOpts()
    _check(_L.bk_css_options_default(ctypes.byref(o)))
    for k in ("encoding", "fallback"):
        v = options.pop(k, None)
        if v is not None:
            setattr(o, k, _encoding(v, k))
    if isinstance(src, str):
        o.encoding = 1  # what a str becomes
    o.max_errors = _number(options.pop("max_errors", 0), "max_errors")
    b = _input(src)
    opts = _options(options, _LIMIT_KEYS)
    h = c_void_p()
    _check(fn(b, len(b), ctypes.byref(opts), ctypes.byref(o), ctypes.byref(h)))
    return Document._own(h)


_LIMIT_KEYS = frozenset(k for k in _READ_KEYS if k.startswith("max_"))


def parse_css(src, **options):
    """Reads a style sheet (a str, or bytes) into a `data.Document`, whose nodes keep their places. Bad CSS never fails, only the
    limits. The root is an object: ``encoding`` (a name), ``rules``, and ``errors``, objects with ``code``, ``line``, ``column``
    and ``offset``. Every rule, declaration and component is an object with a ``type``:

    - "rule": ``at`` (an at-rule's name, None for a style rule), ``text`` (what is before the block), ``prelude`` (the same as
      components), ``items`` (the declarations and rules in its block, None without one)
    - "declaration": ``name``, ``text`` (the value as text, without ``!important``), ``important``, ``value`` (as components)
    - "function": ``name``, ``args``; "block": ``bracket``, ``items``
    - "number", "percentage", "dimension": ``value``, ``text``, and a dimension's ``unit``
    - "ident", "string", "url", "at-keyword", "delim": ``value``; "hash": ``value``, ``id``
    - "unicode-range": ``start``, ``end``; "close": ``bracket``; "whitespace", "colon", "semicolon", "comma", "cdo", "cdc",
      "bad-string", "bad-url": nothing more

    Options: max_errors (0), encoding and fallback (for bytes; else a byte order mark or ``@charset`` says it, or "utf-8"), and
    the limits max_depth, max_string, max_nodes and max_input."""
    return _css(_L.bk_css_parse, src, options)


def parse_css_declarations(text, **options):
    """Reads what is in a block or in an HTML ``style`` attribute (a str) into a `data.Document`: an object with ``items``,
    declarations and rules as `web.parse_css` has them, and ``errors``. Options: max_errors and the limits."""
    _text_arg(text, "text")
    for k in ("encoding", "fallback"):
        if k in options:
            raise TypeError(f"unexpected keyword argument {k!r}")
    return _css(_L.bk_css_parse_declarations, text, options)


def parse_css_components(text, **options):
    """Reads a value, or anything else, into a `data.Document` that is an array of components, as `web.parse_css` has them.
    Options: the limits."""
    b = _text_arg(text, "text")
    opts = _options(options, _LIMIT_KEYS)
    h = c_void_p()
    _check(_L.bk_css_parse_components(b, len(b), ctypes.byref(opts), ctypes.byref(h)))
    return Document._own(h)


def quote_ident(text):
    """Any text as a CSS name, for ids and classes that go into a selector: ``quote_ident("2nd")`` is ``\\\\32 nd``."""
    b = _text_arg(text, "text")
    return _text(_L.bk_css_quote_ident, b, len(b))


def quote_string(text):
    """Any text as a CSS string in double quotes."""
    b = _text_arg(text, "text")
    return _text(_L.bk_css_quote_string, b, len(b))


Specificity = _namedtuple("Specificity", "ids classes types")
Specificity.__doc__ = """How much a selector counts for when rules disagree: `ids` first, then `classes` (with attributes and
pseudo-classes), then `types` (with pseudo-elements). They compare as such."""


def _pairs(pairs, what):
    """An array of name and value pairs, and what must stay alive with it."""
    items = pairs.items() if isinstance(pairs, _Mapping) else pairs
    items = [(_text_arg(n, f"a {what}'s name"), _text_arg(v, f"a {what}'s value")) for n, v in items]
    arr = (_CAttr * max(len(items), 1))()
    for i, (n, v) in enumerate(items):
        arr[i] = _CAttr(n, len(n), v, len(v))
    return arr, len(items), items


class Selector(_Handle):
    """CSS selectors, read once to be used often: ``web.Selector("nav a[href]")``. `data.Node.query` and the like take one, or a
    str. `namespaces` is what prefixes such as ``svg|a`` stand for (a dict; "" is for names without one). Limits: `max_length`
    in bytes (10,000) and `max_depth`, how deeply selectors may nest (16, at most 100). `data.DataError` says what is wrong with
    a selector, and where."""

    _free_call = "bk_css_selector_free"

    def __init__(self, text, namespaces=None, *, max_length=None, max_depth=None):
        self._h = None
        b = _text_arg(text, "text")
        for v, name in ((max_length, "max_length"), (max_depth, "max_depth")):
            if v is not None and not _number(v, name):
                raise ValueError(f"{name} must be at least 1")
        arr, n, keep = _pairs(namespaces or {}, "namespace")
        h = c_void_p()
        _check(_L.bk_css_selector_new(b, len(b), arr, n, max_length or 0, max_depth or 0, ctypes.byref(h)))
        del keep
        self._h = h

    @property
    def _selector_handle(self):
        return self._h

    def __str__(self):
        return _text(_L.bk_css_selector_text, self._h)

    def __repr__(self):
        return f"web.Selector({str(self)!r})"

    @property
    def specificities(self):
        """How much each of the selectors counts for, in order: a list of `web.Specificity`."""
        n = c_size_t()
        _check(_L.bk_css_selector_specificities(self._h, None, 0, ctypes.byref(n)))
        arr = (_CSpecificity * max(n.value, 1))()
        _check(_L.bk_css_selector_specificities(self._h, arr, n.value, ctypes.byref(n)))
        return [Specificity(s.ids, s.classes, s.types) for s in arr[:n.value]]

    def query(self, where):
        """The first element in a `data.Document`, or under a `data.Node`, that matches, or None."""
        doc, node = _where(where)
        return _query(doc, node, self)

    def query_all(self, where):
        """Every element in a `data.Document`, or under a `data.Node`, that matches."""
        doc, node = _where(where)
        return _query_all(doc, node, self)

    @staticmethod
    def live_handles():
        """How many selectors are alive in the library (for leak checks)."""
        return _L.bk_css_selector_live_handles()


def _where(where):
    if isinstance(where, Document):
        return where, 0
    if isinstance(where, Node):
        return where.document, where.id
    raise TypeError(f"expected a data.Document or a data.Node, not {type(where).__name__}")


# ------------------------------------------------------------------ URLs

class UrlError(DataError):
    """Text that is no URL, or a part of one that cannot be so. `code` is the error's name in the URL Standard, such as
    ``"host-missing"`` (for a part there are ``"invalid-scheme"``, ``"scheme-does-not-fit"`` and ``"cannot-have-this-part"``
    too), `offset` the byte where it is, and `message` says why."""

    def __init__(self, message, offset=0, code=""):
        super().__init__(message, offset=offset)
        self.code = code


UrlIssue = _namedtuple("UrlIssue", "code offset message")
UrlIssue.__doc__ = """Something in a URL that is not as the standard wants it: its name (`code`), the byte where it is (`offset`), and
a `message`."""


def _url_check(code):
    if code >= 0:
        return code
    name = _err_text(_L.bk_url_error_code)
    if not name:
        return _check(code)
    try:
        _check(code)
    except DataError as e:
        raise UrlError(e.message, e.offset, name) from None


def _base(base):
    """The handle of a base URL given as a `Url`, a str or None, and what keeps it alive."""
    if base is None:
        return None, None
    u = base if isinstance(base, Url) else Url(base)
    return u._h, u


def _part(number, name, doc):
    def get(self):
        return _text(_L.bk_url_get, self._h, number, guess=128)

    def set(self, value):
        b = _text_arg(value, name)
        _url_check(_L.bk_url_set(self._h, number, b, len(b)))

    return property(get, set if name != "origin" else None, None, doc)


class Url(_Handle):
    """A URL, exactly as browsers read it. ``web.Url("../a", base="https://example.org/x/y")`` resolves a relative one; `base` is a
    `Url` or a str. `encoding` is that of the page the URL is in, which its query is written in as browsers do. Text that is
    no URL raises `web.UrlError`.

    Its parts are those of JavaScript's ``URL``, which also take the same values: `href`, `origin`, `protocol`, `username`,
    `password`, `host`, `hostname`, `port`, `pathname`, `search` and `hash`. Setting one to what cannot be raises
    `web.UrlError`, where a page sees nothing happen. ``str(url)`` is all of it, in ASCII."""

    _free_call = "bk_url_free"

    def __init__(self, text, base=None, *, encoding="utf-8"):
        self._h = None
        b = _text_arg(text, "text")
        n = _encoding(encoding)
        base, keep = _base(base)
        h = c_void_p()
        _url_check(_L.bk_url_parse(b, len(b), base, n, ctypes.byref(h)))
        del keep
        self._h = h

    href = _part(0, "href", "All of it.")
    origin = _part(1, "origin", "``https://example.org:8080``, what browsers go by to keep pages apart; ``null`` if there is "
                   "nothing to go by. It cannot be set.")
    protocol = _part(2, "protocol", "``https:``, with the colon.")
    username = _part(3, "username", "The user name, in ``%XX``.")
    password = _part(4, "password", "The password, in ``%XX``.")
    host = _part(5, "host", "``example.org:8080``.")
    hostname = _part(6, "hostname", "``example.org``, in ASCII.")
    port = _part(7, "port", "``8080``, a str; empty if it is the scheme's own. See `Url.port_or_default`.")
    pathname = _part(8, "pathname", "``/docs/``.")
    search = _part(9, "search", "``?q=1``, with the question mark; empty if there is nothing after it. See `Url.params`.")
    hash = _part(10, "hash", "``#top``; empty if there is nothing after the ``#``.")

    def __str__(self):
        return self.href

    def __repr__(self):
        return f"web.Url({self.href!r})"

    def __eq__(self, o):
        return self.href == o.href if isinstance(o, Url) else NotImplemented

    __hash__ = None  # its parts can change

    def join(self, text):
        """The URL that `text`, which may be relative to this one, stands for: as a link in a page is to the page's."""
        return Url(text, self)

    def copy(self):
        """Another `Url` that is the same."""
        h = c_void_p()
        _check(_L.bk_url_clone(self._h, ctypes.byref(h)))
        u = Url.__new__(Url)
        u._h = h
        return u

    def _info(self):
        i = _CUrlInfo()
        _check(_L.bk_url_info(self._h, ctypes.byref(i)))
        return i

    @property
    def port_or_default(self):
        """The port to connect to, an int: 443 for ``https`` if nothing else is said. None if the scheme has none of its own."""
        p = self._info().port_or_default
        return p if p >= 0 else None

    @property
    def host_kind(self):
        """What the host is: "domain", "ipv4", "ipv6", "opaque" (of a scheme that browsers do not know), "empty" (as in
        ``file:///``), or None without one."""
        return (None, "domain", "ipv4", "ipv6", "opaque", "empty")[self._info().host_kind]

    @property
    def address(self):
        """The host's ``ipaddress.IPv4Address`` or ``IPv6Address``, or None if it is no address."""
        i = self._info()
        size = {2: 4, 3: 16}.get(i.host_kind)
        return _ipaddress.ip_address(bytes(i.address[:size])) if size else None

    @property
    def is_special(self):
        """Whether browsers have rules of their own for the scheme: http, https, ws, wss, ftp and file."""
        return bool(self._info().is_special)

    @property
    def is_opaque(self):
        """Whether the path is one text and no list, as in ``mailto:a@example.org``."""
        return bool(self._info().is_opaque)

    @property
    def segments(self):
        """The path's segments with their ``%XX`` decoded, a list of str; empty for an opaque path."""
        h = c_void_p()
        _check(_L.bk_url_segments(self._h, ctypes.byref(h)))
        return _plain(h)

    @property
    def params(self):
        """The query as a list of ``(name, value)`` pairs, decoded. Set it to a dict or to pairs to write a query from any names
        and values; an empty one takes the query away."""
        return parse_query(self.search[1:])

    @params.setter
    def params(self, pairs):
        self.search = format_query(pairs)

    def display(self):
        """The URL for showing it to someone: with a domain in Unicode, and without user name and password, which could be taken
        for the host. It is not for reading again."""
        return _text(_L.bk_url_display, self._h)

    @staticmethod
    def live_handles():
        """How many URLs are alive in the library (for leak checks)."""
        return _L.bk_url_live_handles()


def check_url(text, base=None, *, encoding="utf-8", max_errors=100):
    """What in a URL is not as the standard wants it, though browsers repair most of it: ``(whether it is a URL all the same, a
    list of web.UrlIssue)``. When it is no URL, the list has only what makes it none."""
    b, n = _text_arg(text, "text"), _encoding(encoding)
    limit = _number(max_errors, "max_errors")
    base, keep = _base(base)
    h = c_void_p()
    good = _check(_L.bk_url_check(b, len(b), base, n, limit, ctypes.byref(h)))
    del keep
    return bool(good), [UrlIssue(**e) for e in _plain(h)]


def parse_query(text):
    """Reads a query (without its ``?``) as forms write them, into a list of ``(name, value)`` pairs."""
    b = _text_arg(text, "text")
    h = c_void_p()
    _check(_L.bk_url_params_parse(b, len(b), ctypes.byref(h)))
    return [tuple(p) for p in _plain(h)]


def format_query(pairs, encoding="utf-8"):
    """Writes names and values (a dict, or pairs) as a query, as forms do: ``a=1&b=x+y``. `encoding` is a page's."""
    n = _encoding(encoding)
    arr, count, keep = _pairs(pairs, "pair")
    s = _text(_L.bk_url_params_write, arr, count, n)
    del keep
    return s


def percent_encode(text):
    """Any text as one value in any part of a URL: all but ASCII letters, digits and ``-_.!~*'()`` as ``%XX``, like JavaScript's
    ``encodeURIComponent``."""
    b = _text_arg(text, "text")
    return _text(_L.bk_url_percent_encode, b, len(b))


def percent_decode(text):
    """The bytes that a text with ``%XX`` in it stands for. A ``%`` with something else after it stays."""
    b = _text_arg(text, "text")
    return _out(_L.bk_url_percent_decode, b, len(b), guess=len(b))


# ------------------------------------------------------------------ host names

def _checks(strict, check_hyphens, check_bidi, check_joiners, std3, check_length):
    """The flags of these checks, None being what `strict` says."""
    usual = 31 if _flag(strict, "strict") else 6
    flags = 0
    for bit, v, name in ((1, check_hyphens, "check_hyphens"), (2, check_bidi, "check_bidi"),
                         (4, check_joiners, "check_joiners"), (8, std3, "std3"), (16, check_length, "check_length")):
        on = bool(usual & bit) if v is None else _flag(v, name)
        flags |= bit if on else 0
    return flags


def host_to_ascii(name, *, strict=False, check_hyphens=None, check_bidi=None, check_joiners=None, std3=None,
                  check_length=None):
    """A host name as ASCII, its parts in Punycode after ``xn--`` where they need it; `data.DataError` if it is none. What is
    asked is what browsers ask, or with ``strict=True`` all of it, names being as the DNS has them. Each check can be turned on
    or off: hyphens in odd places (`check_hyphens`), mixed directions (`check_bidi`), invisible joiners (`check_joiners`),
    ASCII other than letters, digits and hyphens (`std3`), and lengths (`check_length`)."""
    b = _text_arg(name, "name")
    flags = _checks(strict, check_hyphens, check_bidi, check_joiners, std3, check_length)
    return _text(_L.bk_idna_to_ascii, b, len(b), flags)


def host_to_unicode(name, *, strict=False, check_hyphens=None, check_bidi=None, check_joiners=None, std3=None):
    """A host name in Unicode, for showing it: ``(text, None)``, or ``(text, what is wrong)``, when it is safer to show the name
    that was given. The checks are those of `web.host_to_ascii`."""
    b = _text_arg(name, "name")
    flags = _checks(strict, check_hyphens, check_bidi, check_joiners, std3, False)
    n, cap = c_size_t(), 2 * len(b) + 64
    while True:
        buf = ctypes.create_string_buffer(cap)
        good = _check(_L.bk_idna_to_unicode(b, len(b), flags, buf, cap, ctypes.byref(n)))
        if n.value <= cap:
            return buf.raw[:n.value].decode("utf-8"), None if good else _last_error()
        cap = n.value


def punycode_encode(text):
    """Text in Punycode (RFC 3492), without ``xn--``."""
    b = _text_arg(text, "text")
    return _text(_L.bk_idna_punycode_encode, b, len(b))


def punycode_decode(code):
    """The text that Punycode (without ``xn--``) stands for; `data.DataError` if it is none."""
    b = _text_arg(code, "code")
    return _text(_L.bk_idna_punycode_decode, b, len(b))
