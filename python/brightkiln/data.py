"""Data formats: JSON, XML, CSV, HTML and brightkiln's own binary form, read and written as plain Python objects, as
documents you can walk and edit, or as streams of events. A thin layer over the C data API (``bk_data_*``).

    from brightkiln import data

    level = data.loads_json('{"name": "cave", "size": [64, 32]}')      # {'name': 'cave', 'size': [64, 32]}
    text = data.dumps_json(level, pretty=True)
    rows = data.loads_csv("x,y\\n1,2\\n", header=True, infer=True)      # [{'x': 1, 'y': 2}]
    doc = data.Document.parse(text, "json")                              # nodes keep their line and column
    print(doc.root["size"][1].value, doc.root["size"].pos.line)

Plain objects: null is ``None``; bools, ints (of any size), floats (bit-exact) and strings are themselves; numbers
that neither an int nor a float can hold exactly come back as ints (whole numbers) or ``decimal.Decimal``; bytes are
``bytes``; arrays are lists (tuples are written as arrays too); objects are dicts, or `data.Pairs` lists of
``(key, value)`` pairs with ``pairs=True`` (which keep repeated keys); XML nodes are `data.Element`,
`data.Comment`, `data.CData`, `data.Instruction` and `data.Doctype`. Text formats are given and returned as
``str`` (bytes are accepted too); the binary form as ``bytes``. Bad input raises `data.DataError`, a ``ValueError``
that says where (line and column, or byte offset) and why.
"""
import base64 as _base64
import ctypes
import dataclasses as _dc
import decimal as _decimal
import enum as _enum
import os as _os
import re as _re
import struct as _struct
import types as _types
import typing as _typing
from collections import namedtuple as _namedtuple
from collections.abc import Mapping as _Mapping
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_int64, c_size_t, c_uint8, c_uint32, c_uint64
from ctypes import c_void_p
from fractions import Fraction as _Fraction

from . import BrightkilnError, _L, _last_error
from ._control import _check_cancel, _ctl
from ._paths import fspath as _fspath

_INVALID, _DECODE, _IO = -4, -5, -9
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -5: "decode error",
              -7: "not a live handle", -9: "file error"}
_FORMATS = {"json": 0, "xml": 1, "csv": 2, "binary": 3, "html": 4}
_FORMAT_NAMES = tuple(_FORMATS)
_EXTENSIONS = {".json": "json", ".xml": "xml", ".csv": "csv", ".html": "html", ".htm": "html"}
_HTML_NS = (None, "html", "svg", "mathml")
_HAS_HTML = hasattr(_L, "bk_html_parse")  # (a library can be built without the "html" feature)
_KINDS = ("null", "bool", "int", "float", "bignum", "string", "bytes", "array", "object", "element", "comment",
          "cdata", "instruction", "doctype")
_EVENTS = (None, "start_object", "end_object", "start_array", "end_array", "key", "null", "bool", "int", "float",
           "bignum", "string", "bytes", "start_element", "end_element", "comment", "cdata", "instruction",
           "doctype", "field", "end_row", "start_html_element")
_EVENT_IDS = {k: i for i, k in enumerate(_EVENTS) if k}
_I64_MIN, _I64_MAX = -(2**63), 2**63 - 1
_INT_TEXT = _re.compile(r"-?[0-9]+\Z")


class _CsvOpts(Structure):
    _fields_ = [("separator", c_uint32), ("quote", c_uint32), ("line_ending", c_uint32), ("header", c_uint8),
                ("infer", c_uint8), ("ragged", c_uint8), ("quote_all", c_uint8), ("skip_blank", c_uint8),
                ("comment", c_uint32)]


class _Opts(Structure):
    _fields_ = [("max_depth", c_uint64), ("max_string", c_uint64), ("max_nodes", c_uint64), ("max_input", c_uint64),
                ("duplicates", c_uint32), ("multiple", c_uint8), ("xml_comments", c_uint8), ("xml_cdata", c_uint8),
                ("xml_instructions", c_uint8), ("xml_whitespace", c_uint8), ("xml_trim", c_uint8),
                ("xml_namespaces", c_uint8), ("csv", _CsvOpts), ("indent", c_uint32), ("tabs", c_uint8),
                ("sort_keys", c_uint8), ("ascii_only", c_uint8), ("non_finite", c_uint32),
                ("xml_declaration", c_uint8), ("checksum", c_uint8), ("binary_positions", c_uint8)]


class _HtmlOpts(Structure):
    _fields_ = [("struct_size", c_size_t), ("encoding", c_uint32), ("fallback", c_uint32), ("max_errors", c_uint32),
                ("scripting", c_uint32)]


class _CPos(Structure):
    _fields_ = [("line", c_uint32), ("column", c_uint32), ("offset", c_uint64)]


class _CValue(Structure):
    _fields_ = [("kind", c_uint32), ("b", c_uint8), ("i", c_int64), ("f", c_double), ("text", c_char_p),
                ("text_len", c_size_t), ("name", c_char_p), ("name_len", c_size_t)]


class _CAttr(Structure):
    _fields_ = [("name", c_char_p), ("name_len", c_size_t), ("value", c_char_p), ("value_len", c_size_t)]


class _CEvent(Structure):
    _fields_ = [("kind", c_uint32), ("b", c_uint8), ("i", c_int64), ("f", c_double), ("text", c_char_p),
                ("text_len", c_size_t), ("name", c_char_p), ("name_len", c_size_t), ("attrs", POINTER(_CAttr)),
                ("attr_count", c_size_t), ("pos", _CPos)]


_P, _S, _U, _PS, _PU = c_void_p, c_size_t, c_uint32, POINTER(c_size_t), POINTER(c_uint32)
_O, _B = POINTER(_Opts), c_char_p
_sig = {
    "bk_data_options_default": [_O],
    "bk_data_error_position": [_PU, _PU, POINTER(c_uint64)],
    "bk_data_error_path": [_P, _S, _PS],
    "bk_data_error_text": [_P, _S, _PS],
    "bk_data_doc_new": [POINTER(_P)],
    "bk_data_doc_free": [_P],
    "bk_data_parse": [_U, _B, _S, _O, POINTER(_P)],
    "bk_data_load": [_U, _B, _S, _O, POINTER(_P)],
    "bk_data_parse_ctl": [_U, _B, _S, _O, _P, POINTER(_P)],
    "bk_data_load_ctl": [_U, _B, _S, _O, _P, POINTER(_P)],
    "bk_data_write": [_P, _U, _U, _O, _P, _S, _PS],
    "bk_data_save": [_P, _U, _U, _B, _S, _O],
    "bk_data_root": [_P, _PU],
    "bk_data_node_count": [_P, _PS],
    "bk_data_node_kind": [_P, _U, _PU],
    "bk_data_node_len": [_P, _U, _PS],
    "bk_data_node_parent": [_P, _U, _PU],
    "bk_data_node_child": [_P, _U, _S, _PU],
    "bk_data_node_key": [_P, _U, _S, _P, _S, _PS],
    "bk_data_object_find": [_P, _U, _B, _S, _PU],
    "bk_data_object_find_all": [_P, _U, _B, _S, _PU, _S, _PS],
    "bk_data_node_get": [_P, _U, POINTER(_CValue)],
    "bk_data_node_text": [_P, _U, _P, _S, _PS],
    "bk_data_node_name": [_P, _U, _P, _S, _PS],
    "bk_data_node_text_content": [_P, _U, _P, _S, _PS],
    "bk_data_node_pos": [_P, _U, POINTER(_CPos)],
    "bk_data_same": [_P, _U, _P, _U],
    "bk_data_element_attr_count": [_P, _U, _PS],
    "bk_data_element_attr_name": [_P, _U, _S, _P, _S, _PS],
    "bk_data_element_attr_value": [_P, _U, _S, _P, _S, _PS],
    "bk_data_element_attr": [_P, _U, _B, _S, _P, _S, _PS],
    "bk_data_element_attr_pos": [_P, _U, _B, _S, POINTER(_CPos)],
    "bk_data_element_set_attr": [_P, _U, _B, _S, _B, _S],
    "bk_data_element_remove_attr": [_P, _U, _B, _S],
    "bk_data_element_text": [_P, _U, _P, _S, _PS],
    "bk_data_element_namespace": [_P, _U, _P, _S, _PS],
    "bk_data_element_attr_namespace": [_P, _U, _B, _S, _P, _S, _PS],
    "bk_data_normalize_text": [_P, _U],
    "bk_data_add": [_P, _U, _B, _S, POINTER(_CValue), _PU],
    "bk_data_append": [_P, _U, _B, _S, POINTER(_CValue), _PU],
    "bk_data_set": [_P, _U, POINTER(_CValue)],
    "bk_data_remove": [_P, _U],
    "bk_data_add_copy": [_P, _U, _B, _S, _P, _U, _PU],
    "bk_data_reader_new": [_U, _O, POINTER(_P)],
    "bk_data_reader_free": [_P],
    "bk_data_reader_feed": [_P, _B, _S],
    "bk_data_reader_finish": [_P],
    "bk_data_reader_depth": [_P, _PS],
    "bk_data_reader_next": [_P, POINTER(_CEvent)],
    "bk_data_reader_next_document": [_P, POINTER(_P)],
    "bk_data_reader_text": [_P, _P, _S, _PS],
    "bk_data_reader_name": [_P, _P, _S, _PS],
    "bk_data_reader_attr_name": [_P, _S, _P, _S, _PS],
    "bk_data_reader_attr_value": [_P, _S, _P, _S, _PS],
    "bk_data_writer_new": [_U, _O, POINTER(_P)],
    "bk_data_writer_new_file": [_U, _B, _S, _O, POINTER(_P)],
    "bk_data_writer_new_lines": [_B, _S, _O, POINTER(_P)],
    "bk_data_writer_new_multiple": [_B, _S, _O, POINTER(_P)],
    "bk_data_writer_free": [_P],
    "bk_data_writer_write": [_P, POINTER(_CEvent)],
    "bk_data_writer_write_node": [_P, _P, _U],
    "bk_data_writer_columns": [_P, POINTER(_CAttr), _S],
    "bk_data_writer_depth": [_P, _PS],
    "bk_data_writer_finish": [_P],
    "bk_data_writer_pending": [_P, _PS],
    "bk_data_writer_take": [_P, _P, _S, _PS],
}
_H = POINTER(_HtmlOpts)
if _HAS_HTML:
    _sig.update({
        "bk_encoding_from_label": [_B, _S, _PU],
        "bk_html_options_default": [_H],
        "bk_html_parse": [_B, _S, _O, _H, _P, POINTER(_P), POINTER(_P)],
        "bk_html_load": [_B, _S, _O, _H, _P, POINTER(_P), POINTER(_P)],
        "bk_html_parse_fragment": [_B, _S, _B, _S, _O, _H, POINTER(_P)],
        "bk_html_set_inner": [_P, _U, _B, _S, _O, _H],
        "bk_html_inner": [_P, _U, _P, _S, _PS],
        "bk_html_add_class": [_P, _U, _B, _S],
        "bk_html_remove_class": [_P, _U, _B, _S],
        "bk_html_has_class": [_P, _U, _B, _S],
        "bk_html_set_style": [_P, _U, _B, _S, _B, _S],
        "bk_html_remove_style": [_P, _U, _B, _S],
        "bk_html_style": [_P, _U, _B, _S, _P, _S, _PS, _PU],
        "bk_html_check": [_P, _U, _P, _S, _PS],
        "bk_html_write": [_P, _U, _O, _H, _P, _S, _PS],
        "bk_html_save": [_P, _U, _B, _S, _O, _H],
        "bk_html_quirks": [_P, _PU],
        "bk_data_reader_new_html": [_O, _H, POINTER(_P)],
        "bk_data_reader_html_report": [_P, POINTER(_P)],
        "bk_data_query": [_P, _U, _B, _S, _PU],
        "bk_data_query_all": [_P, _U, _B, _S, _PU, _S, _PS],
        "bk_data_matches": [_P, _U, _B, _S],
        "bk_data_closest": [_P, _U, _B, _S, _PU],
    })
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_data_doc_live_handles", "bk_data_reader_live_handles", "bk_data_writer_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
del _n, _a, _fn


# ------------------------------------------------------------------ errors

class DataError(BrightkilnError, ValueError):
    """Data that could not be read, written or mapped. `line` and `column` (1-based; 0 when unknown) or `offset` (a
    byte offset, for the binary form) say where, `path` names the field when mapping (``players[2].hp``, else ''),
    and `message` says why; ``str(e)`` has all of it, as ``line 3, column 14: players[2].hp: msg``."""

    def __init__(self, message, line=0, column=0, offset=0, path=""):
        where = f"line {line}, column {column}: " if line else (f"byte {offset}: " if offset else "")
        super().__init__(where + (f"{path}: " if path else "") + message)
        self.message, self.line, self.column, self.offset, self.path = message, line, column, offset, path


def _err_text(fn):
    n = c_size_t()
    fn(None, 0, ctypes.byref(n))
    buf = ctypes.create_string_buffer(max(n.value, 1))
    fn(buf, n.value, ctypes.byref(n))
    return buf.raw[:n.value].decode("utf-8", "replace")


def _check(code, _L=_L):
    if code >= 0:
        return code
    _check_cancel(code)
    if code in (_INVALID, _DECODE):
        msg = _err_text(_L.bk_data_error_text)
        if msg:
            line, col, off = c_uint32(), c_uint32(), c_uint64()
            _L.bk_data_error_position(ctypes.byref(line), ctypes.byref(col), ctypes.byref(off))
            raise DataError(msg, line.value, col.value, off.value, _err_text(_L.bk_data_error_path))
        raise ValueError(_last_error())
    if code == _IO:
        raise OSError(_last_error())
    raise BrightkilnError(f"brightkiln: {_ERR_NAMES.get(code, 'error')} (code {code}): {_last_error()}")


def _out(fn, *args, guess=256):
    """Calls a (buf, cap, &len) function, growing the buffer until the whole result fits."""
    n = c_size_t()
    cap = guess
    while True:
        buf = ctypes.create_string_buffer(max(cap, 1))
        _check(fn(*args, buf, cap, ctypes.byref(n)))
        if n.value <= cap:
            return buf.raw[:n.value]
        cap = n.value


def _text_arg(s, name):
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str, not {type(s).__name__}")
    return s.encode("utf-8")


def _path(p):
    return _fspath(p)


def _input(src):
    if isinstance(src, str):
        return src.encode("utf-8")
    if isinstance(src, (bytes, bytearray, memoryview)):
        return bytes(src)
    raise TypeError(f"expected str or bytes, not {type(src).__name__}")


def _format(f):
    if not isinstance(f, str):
        raise TypeError(f"format must be a str, not {type(f).__name__}")
    try:
        return _FORMATS[f]
    except KeyError:
        raise ValueError(f"unknown data format {f!r} (json, xml, csv, binary or html)") from None


def _format_for(path, format):
    if format is not None:
        return _format(format)
    name = _os.fsdecode(path)
    ext = _os.path.splitext(name)[1].lower()
    if ext not in _EXTENSIONS:
        raise ValueError(f"cannot tell the format of {name!r} from its name: pass format=")
    return _FORMATS[_EXTENSIONS[ext]]


# ------------------------------------------------------------------ options

_LIMITS = ("max_depth", "max_string", "max_nodes", "max_input")
_READ_FLAGS = ("multiple", "xml_comments", "xml_cdata", "xml_instructions", "xml_whitespace", "xml_trim",
               "xml_namespaces")
_WRITE_FLAGS = ("tabs", "sort_keys", "ascii_only", "xml_declaration", "checksum", "binary_positions")
_CSV_FLAGS = ("header", "infer", "ragged", "quote_all", "skip_blank")
_CSV_KEYS = ("separator", "quote", "line_ending", "comment") + _CSV_FLAGS
_READ_KEYS = frozenset(_LIMITS + _READ_FLAGS + _CSV_KEYS + ("duplicates",))
_WRITE_KEYS = frozenset(_WRITE_FLAGS + _CSV_KEYS + ("indent", "pretty", "non_finite"))
_HTML_KEYS = frozenset(("encoding", "fallback", "max_errors", "scripting"))


def _flag(v, name):
    if not isinstance(v, bool):
        raise TypeError(f"{name} must be True or False, not {v!r}")
    return int(v)


def _char(v, name):
    if not isinstance(v, str) or len(v) != 1:
        raise ValueError(f"{name} must be a single character, not {v!r}")
    return ord(v)


def _choice(v, name, choices):
    if v not in choices:
        raise ValueError(f"{name} must be one of {', '.join(map(repr, choices))}, not {v!r}")
    return choices.index(v)


def _options(kw, allowed, limits=True):
    """Default options with the keyword arguments in `kw` applied (unknown ones raise TypeError)."""
    o = _Opts()
    _check(_L.bk_data_options_default(ctypes.byref(o)))
    if not limits:
        o.max_depth = o.max_string = o.max_nodes = o.max_input = 0
    for k, v in kw.items():
        if k not in allowed:
            raise TypeError(f"unexpected keyword argument {k!r}")
        if k in _LIMITS:
            if v is None:
                v = 0
            elif isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"{k} must be an int or None, not {type(v).__name__}")
            elif not 1 <= v < 2**64:
                raise ValueError(f"{k} must be at least 1 (None for no limit), not {v}")
            setattr(o, k, v)
        elif k in _READ_FLAGS or k in _WRITE_FLAGS:
            setattr(o, k, _flag(v, k))
        elif k in _CSV_FLAGS:
            setattr(o.csv, k, _flag(v, k))
        elif k in ("separator", "quote"):
            setattr(o.csv, k, _char(v, k))
        elif k == "comment":
            o.csv.comment = 0 if v is None else _char(v, k)
        elif k == "line_ending":
            o.csv.line_ending = _choice(v, k, ("lf", "crlf"))
        elif k == "duplicates":
            o.duplicates = _choice(v, k, ("error", "keep", "last"))
        elif k == "non_finite":
            o.non_finite = _choice(v, k, ("error", "null"))
        elif k == "indent":
            if isinstance(v, bool) or not isinstance(v, int):
                raise TypeError(f"indent must be an int, not {type(v).__name__}")
            if not 0 <= v <= 64:
                raise ValueError(f"indent must be 0 to 64, not {v}")
            o.indent = v
        elif k == "pretty":
            if _flag(v, k) and "indent" not in kw:
                o.indent = 2
    return o


def _encoding(v, name="encoding"):
    """The number of the encoding that the label `v` names."""
    b = _text_arg(v, name)
    n = c_uint32()
    if not _check(_L.bk_encoding_from_label(b, len(b), ctypes.byref(n))):
        raise ValueError(f"{name}: no encoding of the web is called {v!r}")
    return n.value


def _number(v, name):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an int, not {type(v).__name__}")
    if not 0 <= v < 2**32:
        raise ValueError(f"{name} must be 0 to {2**32 - 1}, not {v}")
    return v


def _need_html():
    if not _HAS_HTML:  # pragma: no cover - only for a library built without the "html" feature
        raise ValueError('this libbrightkiln was built without HTML (cargo feature "html")')


def _html_options(fmt, kw, src=None, keys=_HTML_KEYS):
    """HTML's own options, taken out of `kw` (None for another format, where they are no options)."""
    if fmt != 4:
        return None
    _need_html()
    o = _HtmlOpts()
    _check(_L.bk_html_options_default(ctypes.byref(o)))
    if isinstance(src, str):
        o.encoding = 1  # what a str becomes, whatever its <meta> says
    for k in keys.intersection(kw):
        v = kw.pop(k)
        if k == "scripting":
            o.scripting = _flag(v, k)
        elif k == "max_errors":
            o.max_errors = _number(v, k)
        elif v is not None and not (k == "encoding" and isinstance(src, str)):
            setattr(o, k, _encoding(v, k))
    return o


_RAW = None  # options for internal binary transfer: no limits, no checksum (made on first use)


def _raw():
    global _RAW
    if _RAW is None:
        o = _options({}, (), limits=False)
        o.checksum = 0
        o.duplicates = 1  # keep: Pairs may repeat keys
        _RAW = o
    return _RAW


# ------------------------------------------------------------------ XML nodes and pairs as plain objects

class Pairs(list):
    """An object as a list of ``(key, value)`` pairs, in order and with repeated keys kept. Reading with
    ``pairs=True`` gives these for every object; writing one gives an object."""

    def __repr__(self):
        return f"Pairs({list.__repr__(self)})"


class Element:
    """An XML or HTML element: `name`, `attrs` (a dict of attribute names to string values, in order) and `children` (a
    list of strings, elements, comments, CDATA sections and instructions). In HTML documents `html_namespace` is ``"html"``,
    ``"svg"`` or ``"mathml"``; an XML element's is None, as its ``xmlns`` attributes say it."""

    __slots__ = ("name", "attrs", "children", "html_namespace")

    def __init__(self, name, attrs=None, children=None, html_namespace=None):
        if html_namespace not in _HTML_NS:
            raise ValueError(f'html_namespace must be "html", "svg", "mathml" or None, not {html_namespace!r}')
        self.html_namespace = html_namespace
        self.name = name
        self.attrs = {} if attrs is None else attrs
        self.children = [] if children is None else children

    def __eq__(self, o):
        return type(o) is Element and (self.name, self.attrs, self.children, self.html_namespace) == (
            o.name, o.attrs, o.children, o.html_namespace)

    def __repr__(self):
        ns = f", html_namespace={self.html_namespace!r}" if self.html_namespace else ""
        return f"Element({self.name!r}, {self.attrs!r}, {self.children!r}{ns})"


class _Leaf:
    __slots__ = ("text",)

    def __init__(self, text):
        self.text = text

    def __eq__(self, o):
        return type(o) is type(self) and o.text == self.text

    def __hash__(self):
        return hash((type(self).__name__, self.text))

    def __repr__(self):
        return f"{type(self).__name__}({self.text!r})"


class Comment(_Leaf):
    """An XML comment: its `text` (without ``<!--`` and ``-->``)."""

    __slots__ = ()


class CData(_Leaf):
    """An XML CDATA section: its `text`. Read only with ``xml_cdata=True`` (otherwise CDATA is plain text)."""

    __slots__ = ()


class Doctype(_Leaf):
    """An XML DOCTYPE: its `text`, kept as written (never expanded)."""

    __slots__ = ()


class Instruction:
    """An XML processing instruction: its `target` and `data`."""

    __slots__ = ("target", "data")

    def __init__(self, target, data=""):
        self.target, self.data = target, data

    def __eq__(self, o):
        return type(o) is Instruction and (o.target, o.data) == (self.target, self.data)

    def __hash__(self):
        return hash(("Instruction", self.target, self.data))

    def __repr__(self):
        return f"Instruction({self.target!r}, {self.data!r})"


# ------------------------------------------------------------------ the binary form (internal transfer)

def _bignum(text):
    return int(text) if _INT_TEXT.match(text) else _decimal.Decimal(text)


def _decode(b, pairs=False, big=_bignum):
    """Plain objects from the binary form as the library writes it (no positions, no checksum)."""
    if b[:5] != b"BKDT\x01":
        raise BrightkilnError("brightkiln: unexpected binary data from the library")
    if b[5] & 2:
        raise BrightkilnError("brightkiln: unexpected positions in binary data from the library")
    unpack_d = _struct.Struct("<d").unpack_from
    table = []
    stack = []  # [kind, container, key]: kind 0 array, 1 object, 2 element
    pos = 6
    while True:
        closed = False
        if stack and stack[-1][0] == 1:
            ref = b[pos]
            pos += 1
            if ref >= 0x80:
                ref, shift = ref & 0x7F, 7
                while True:
                    x = b[pos]
                    pos += 1
                    ref |= (x & 0x7F) << shift
                    if x < 0x80:
                        break
                    shift += 7
            if ref == 0:
                v = stack.pop()[1]
                closed = True
            else:
                if ref == 1:
                    n, pos = _varint(b, pos)
                    key = b[pos:pos + n].decode("utf-8")
                    pos += n
                    if n <= 255 and len(table) < 65536:
                        table.append(key)
                else:
                    key = table[ref - 2]
                stack[-1][2] = key
        if not closed:
            t = b[pos]
            pos += 1
            if t >= 0x80:
                v = t - 0xA0
            elif t == 0x09:
                ref, pos = _varint(b, pos)
                if ref == 0:
                    n, pos = _varint(b, pos)
                    v = b[pos:pos + n].decode("utf-8")
                    pos += n
                    if n <= 255 and len(table) < 65536:
                        table.append(v)
                else:
                    v = table[ref - 1]
            elif t == 0x07:
                n, pos = _varint(b, pos)
                v = b[pos:pos + n].decode("utf-8")
                pos += n
            elif t == 0x04:
                z, pos = _varint(b, pos)
                v = (z >> 1) ^ -(z & 1)
            elif t == 0x05:
                v = unpack_d(b, pos)[0]
                pos += 8
            elif t == 0x01:
                v = None
            elif t == 0x02:
                v = False
            elif t == 0x03:
                v = True
            elif t == 0x0A:
                stack.append([0, [], None])
                continue
            elif t == 0x0B:
                stack.append([1, Pairs() if pairs else {}, None])
                continue
            elif t == 0x1F:
                v = stack.pop()[1]
            elif t == 0x08:
                n, pos = _varint(b, pos)
                v = b[pos:pos + n]
                pos += n
            elif t == 0x06:
                n, pos = _varint(b, pos)
                v = big(b[pos:pos + n].decode("ascii"))
                pos += n
            elif t in (0x0C, 0x11, 0x12, 0x13):
                name, pos = _sref(b, pos, table)
                count, pos = _varint(b, pos)
                attrs = {}
                for _ in range(count):
                    an, pos = _sref(b, pos, table)
                    n, pos = _varint(b, pos)
                    attrs[an] = b[pos:pos + n].decode("utf-8")
                    pos += n
                e = Element(name, attrs, None, _HTML_NS[t - 0x10] if t > 0x10 else None)
                stack.append([2, e, None])
                continue
            elif t in (0x0D, 0x0E, 0x0F):
                n, pos = _varint(b, pos)
                v = (Comment, CData, Doctype)[t - 0x0D](b[pos:pos + n].decode("utf-8"))
                pos += n
            elif t == 0x10:
                target, pos = _sref(b, pos, table)
                n, pos = _varint(b, pos)
                v = Instruction(target, b[pos:pos + n].decode("utf-8"))
                pos += n
            else:
                raise BrightkilnError(f"brightkiln: unexpected tag {t:#x} in binary data from the library")
        if not stack:
            return v
        top = stack[-1]
        if top[0] == 0:
            top[1].append(v)
        elif top[0] == 2:
            top[1].children.append(v)
        elif pairs:
            top[1].append((top[2], v))
        else:
            d = top[1]
            if top[2] in d:
                raise ValueError(f"repeated key {top[2]!r} in an object (read with pairs=True to keep both)")
            d[top[2]] = v


def _varint(b, pos):
    x = b[pos]
    pos += 1
    if x < 0x80:
        return x, pos
    v, shift = x & 0x7F, 7
    while True:
        x = b[pos]
        pos += 1
        v |= (x & 0x7F) << shift
        if x < 0x80:
            return v, pos
        shift += 7


def _sref(b, pos, table):
    ref, pos = _varint(b, pos)
    if ref:
        return table[ref - 1], pos
    n, pos = _varint(b, pos)
    s = b[pos:pos + n].decode("utf-8")
    if n <= 255 and len(table) < 65536:
        table.append(s)
    return s, pos + n


def _put(out, n):
    while n >= 0x80:
        out.append((n & 0x7F) | 0x80)
        n >>= 7
    out.append(n)


def _put_text(out, s, what="string"):
    if not isinstance(s, str):
        raise TypeError(f"{what} must be a str, not {type(s).__name__}")
    e = s.encode("utf-8")
    _put(out, len(e))
    out += e


class _Close:
    __slots__ = ("byte", "id")

    def __init__(self, byte, id):
        self.byte, self.id = byte, id


class _Key:
    __slots__ = ("key",)

    def __init__(self, key):
        self.key = key


def _bignum_text(d):
    if not d.is_finite():
        raise ValueError(f"cannot write the Decimal {d} (only finite numbers)")
    return str(d)


def _encode(obj):
    """The binary form of a plain object (no checksum)."""
    out = bytearray(b"BKDT\x01\x00")
    pack_d = _struct.Struct("<d").pack
    work = [obj]
    active = set()
    while work:
        x = work.pop()
        tx = type(x)
        if tx is str:
            e = x.encode("utf-8")
            n = len(e)
            if n < 0x80:
                out.append(0x07)
                out.append(n)
            else:
                out.append(0x07)
                _put(out, n)
            out += e
        elif tx is int and -32 <= x <= 95:
            out.append(x + 0xA0)
        elif tx is _Key:
            k = x.key
            if type(k) is not str and not isinstance(k, str):
                raise TypeError(f"object keys must be str, not {type(k).__name__}")
            e = k.encode("utf-8")
            out.append(1)
            if len(e) < 0x80:
                out.append(len(e))
            else:
                _put(out, len(e))
            out += e
        elif tx is _Close:
            out.append(x.byte)
            active.discard(x.id)
        elif x is None:
            out.append(0x01)
        elif x is True or x is False:
            out.append(0x03 if x else 0x02)
        elif isinstance(x, int) and not isinstance(x, bool):
            x = int(x)
            if -32 <= x <= 95:
                out.append(x + 0xA0)
            elif _I64_MIN <= x <= _I64_MAX:
                out.append(0x04)
                _put(out, ((x << 1) ^ (x >> 63)) & 0xFFFFFFFFFFFFFFFF)
            else:
                out.append(0x06)
                _put_text(out, str(x))
        elif isinstance(x, float):
            out.append(0x05)
            out += pack_d(x)
        elif isinstance(x, str):
            out.append(0x07)
            _put_text(out, x)
        elif isinstance(x, (bytes, bytearray, memoryview)):
            out.append(0x08)
            x = bytes(x)
            _put(out, len(x))
            out += x
        elif isinstance(x, _decimal.Decimal):
            out.append(0x06)
            _put_text(out, _bignum_text(x))
        else:
            i = id(x)
            if isinstance(x, (list, tuple, _Mapping, Element)):
                if i in active:
                    raise ValueError("cannot write a value that contains itself")
                active.add(i)
            if isinstance(x, Pairs):
                out.append(0x0B)
                work.append(_Close(0x00, i))
                for p in reversed(x):
                    try:
                        k, v = p
                    except (TypeError, ValueError):
                        raise TypeError(f"Pairs items must be (key, value) pairs, not {p!r}") from None
                    work.append(v)
                    work.append(_Key(k))
            elif isinstance(x, (list, tuple)):
                out.append(0x0A)
                work.append(_Close(0x1F, i))
                work.extend(reversed(x))
            elif isinstance(x, _Mapping):
                out.append(0x0B)
                work.append(_Close(0x00, i))
                for k, v in reversed(list(x.items())):
                    work.append(v)
                    work.append(_Key(k))
            elif tx is Element:
                ns = x.html_namespace
                out.append(0x10 + _HTML_NS.index(ns) if ns else 0x0C)
                out.append(0)
                _put_text(out, x.name, "an element's name")
                attrs = x.attrs
                if not isinstance(attrs, _Mapping):
                    raise TypeError(f"an element's attrs must be a dict, not {type(attrs).__name__}")
                _put(out, len(attrs))
                for k, v in attrs.items():
                    out.append(0)
                    _put_text(out, k, "an attribute name")
                    _put_text(out, v, "an attribute value")
                ch = x.children
                if not isinstance(ch, (list, tuple)):
                    raise TypeError(f"an element's children must be a list, not {type(ch).__name__}")
                work.append(_Close(0x1F, i))
                work.extend(reversed(ch))
            elif tx in (Comment, CData, Doctype):
                out.append({Comment: 0x0D, CData: 0x0E, Doctype: 0x0F}[tx])
                _put_text(out, x.text, "the text")
            elif tx is Instruction:
                out.append(0x10)
                out.append(0)
                _put_text(out, x.target, "an instruction's target")
                _put_text(out, x.data, "an instruction's data")
            else:
                raise TypeError(f"cannot write a {tx.__name__} as data")
    return bytes(out)


# ------------------------------------------------------------------ handles

def _parse(fmt, data, opts, control=None):
    h = c_void_p()
    _check(_L.bk_data_parse_ctl(fmt, data, len(data), ctypes.byref(opts), _ctl(control), ctypes.byref(h)))
    return h


def _read(fmt, src, kw, control=None, report=None):
    """The handle of `src` read in a format, with the options in `kw`."""
    html = _html_options(fmt, kw, src)
    opts, data = _options(kw, _READ_KEYS), _input(src)
    if html is None:
        return _parse(fmt, data, opts, control)
    h = c_void_p()
    _check(_L.bk_html_parse(data, len(data), ctypes.byref(opts), ctypes.byref(html), _ctl(control), ctypes.byref(h),
                            report))
    return h


def _free(h, _L=_L):
    if h:
        _L.bk_data_doc_free(h)


def _root(h):
    r = c_uint32()
    _check(_L.bk_data_root(h, ctypes.byref(r)))
    return r.value


def _write(h, node, fmt, opts, guess=256):
    return _out(_L.bk_data_write, h, node, fmt, ctypes.byref(opts), guess=guess)


def _write_text(h, node, fmt, kw, guess=256):
    """A node written in a format with the options in `kw`: str, or bytes for the binary form."""
    html = _html_options(fmt, kw, keys=frozenset(("scripting",)))
    opts = _options(kw, _WRITE_KEYS)
    if html is None:
        return _text_out(fmt, _write(h, node, fmt, opts, guess))
    b = _out(_L.bk_html_write, h, node, ctypes.byref(opts), ctypes.byref(html), guess=guess)
    return b.decode("utf-8")


def _to_python(h, node, pairs):
    return _decode(_write(h, node, 3, _raw(), guess=4096), pairs)


def _from_python(obj):
    return _parse(3, _encode(obj), _raw())


def _text_out(fmt, b):
    return b if fmt == 3 else b.decode("utf-8")


# ------------------------------------------------------------------ plain objects

def _loads(fmt, src, kw):
    control = kw.pop("control", None)
    pairs = kw.pop("pairs", False)
    if not isinstance(pairs, bool):
        raise TypeError(f"pairs must be True or False, not {pairs!r}")
    if kw.get("duplicates") == "keep" and not pairs:
        raise ValueError("duplicates='keep' needs pairs=True (a dict cannot hold a key twice)")
    h = _read(fmt, src, kw, control)
    try:
        return _to_python(h, _root(h), pairs)
    finally:
        _free(h)


def _many(fmt, obj, kw):
    if not isinstance(obj, (list, tuple)):
        raise TypeError(f"writing several values needs a list of them, not {type(obj).__name__}")
    w = Writer(_FORMAT_NAMES[fmt], lines=fmt == 0, multiple=fmt == 3, **kw)
    try:
        for v in obj:
            w.value(v)
        return w.finish()
    finally:
        w.close()


def _dumps(fmt, obj, kw, many=False):
    if many:
        return _many(fmt, obj, kw)
    h = _from_python(obj)
    try:
        return _write_text(h, _root(h), fmt, kw, guess=1024)
    finally:
        _free(h)


def loads_json(text, **options):
    """Reads JSON (a str or UTF-8 bytes) into plain objects. ``multiple=True`` reads JSON Lines (one value per
    line, returned as a list). Reading options: max_depth, max_string, max_nodes, max_input, duplicates,
    multiple, and pairs (objects as `data.Pairs`). ``control``, a `brightkiln.Control`, can cancel a long read
    (`brightkiln.Cancelled`): so can the other loads_* calls, `load`, `Document.parse` and `Document.load`."""
    return _loads(0, text, options)


def dumps_json(obj, *, lines=False, **options):
    """Writes plain objects as JSON text. ``lines=True`` writes a list as JSON Lines (one compact value per line).
    Writing options: indent, pretty, tabs, sort_keys, ascii_only, non_finite."""
    return _dumps(0, obj, options, lines)


def loads_xml(text, **options):
    """Reads XML into a list of its top-level nodes (`data.Element`, plus any comments, instructions and DOCTYPE
    kept by the xml_* options). Reading options: the limits and xml_comments, xml_cdata, xml_instructions,
    xml_whitespace, xml_trim, xml_namespaces."""
    return _loads(1, text, options)


def dumps_xml(obj, **options):
    """Writes a `data.Element` (or a list of top-level nodes holding exactly one element) as XML text. Writing
    options: indent, pretty, tabs, xml_declaration."""
    return _dumps(1, obj, options)


def loads_html(text, **options):
    """Reads an HTML page as browsers do into a list of its top-level nodes: a `data.Doctype`, comments, and the ``<html>``
    `data.Element`. Bad markup never fails, only the limits. Bytes are read in the encoding that a byte order mark,
    ``encoding`` or the page's ``<meta>`` says, else in ``fallback`` ("utf-8"). ``scripting=True`` reads what is in a
    ``<noscript>`` as text. To find things in a page, `data.Document.parse` it."""
    return _loads(4, text, options)


def dumps_html(obj, **options):
    """Writes a `data.Element`, or a list of nodes, as HTML text. Writing options: ascii_only, scripting."""
    return _dumps(4, obj, options)


def loads_csv(text, **options):
    """Reads CSV into a list of rows: lists of strings, or dicts with ``header=True``. ``infer=True`` types
    numbers, bools and empty fields (as None). Other options: separator, quote, ragged, skip_blank, comment."""
    return _loads(2, text, options)


def dumps_csv(rows, **options):
    """Writes a list of rows (lists, or dicts: the header is every key in first-seen order) as CSV text. Options:
    separator, quote, line_ending ("lf" or "crlf"), quote_all."""
    return _dumps(2, rows, options)


def loads_binary(data, **options):
    """Reads brightkiln's binary form (bytes) into plain objects (checking its checksum, if it has one)."""
    return _loads(3, data, options)


def dumps_binary(obj, *, multiple=False, **options):
    """Writes plain objects in brightkiln's binary form (bytes), exactly: every value comes back the same.
    ``multiple=True`` writes a list as several values (read back with ``multiple=True``). Options: checksum (on
    by default)."""
    return _dumps(3, obj, options, multiple)


def load(path, format=None, **options):
    """Reads a file into plain objects. `format` ("json", "xml", "csv", "html" or "binary") may be left out for .json,
    .xml, .csv, .html and .htm files. Takes the reading options of the matching loads_* call, and ``control``."""
    fmt = _format_for(path, format)
    pairs = options.pop("pairs", False)
    with Document.load(path, _FORMAT_NAMES[fmt], **options) as doc:
        return doc.to_python(pairs=pairs)


def save(obj, path, format=None, **options):
    """Writes plain objects to a file (replacing it). `format` as for `data.load`; the writing options of the
    matching dumps_* call."""
    fmt = _format_for(path, format)
    with Document(obj) as doc:
        doc.save(path, _FORMAT_NAMES[fmt], **options)


# ------------------------------------------------------------------ documents

Pos = _namedtuple("Pos", "line column offset")
Pos.__doc__ = """Where a node or event came from: `line` and `column` (1-based, in characters; line 0 when made in
code or read from the binary form without positions) and the byte `offset`."""


HtmlError = _namedtuple("HtmlError", "code pos")
HtmlError.__doc__ = """Something in a page that is not as the HTML Standard wants it: its name (`code`, such as
``"eof-in-comment"``) and its `pos`, a `data.Pos`."""

HtmlReport = _namedtuple("HtmlReport", "encoding errors decode_errors")
HtmlReport.__doc__ = """What reading a page found beside its tree: the name of the `encoding` it was read in, its `errors` (up to
``max_errors`` `data.HtmlError`), and how many byte sequences were not valid in the encoding (`decode_errors`)."""


def _report(h):
    """The report in the document `h`, which is freed."""
    try:
        r = _to_python(h, _root(h), False)
    finally:
        _free(h)
    errors = [HtmlError(e["code"], Pos(e["line"], e["column"], e["offset"])) for e in r["errors"]]
    return HtmlReport(r["encoding"], errors, r["decode_errors"])


def _selector(selector):
    """The handle of a `web.Selector`, or None and the bytes of a selector's text."""
    _need_html()
    h = getattr(selector, "_selector_handle", None)
    return (h, None) if h else (None, _text_arg(selector, "selector"))


def _query(doc, node, selector):
    h, b = _selector(selector)
    v = c_uint32()
    if h:
        _check(_L.bk_css_selector_query(h, doc._handle, node, ctypes.byref(v)))
    else:
        _check(_L.bk_data_query(doc._handle, node, b, len(b), ctypes.byref(v)))
    return Node(doc, v.value) if v.value else None


def _query_all(doc, node, selector):
    h, b = _selector(selector)
    n, cap = c_size_t(), 64
    while True:
        arr = (c_uint32 * cap)()
        if h:
            _check(_L.bk_css_selector_query_all(h, doc._handle, node, arr, cap, ctypes.byref(n)))
        else:
            _check(_L.bk_data_query_all(doc._handle, node, b, len(b), arr, cap, ctypes.byref(n)))
        if n.value <= cap:
            return [Node(doc, i) for i in arr[:n.value]]
        cap = n.value


def _cvalue(obj, keep):
    """A C value for a scalar or XML leaf (keep holds the encoded text alive), or None for containers."""
    v = _CValue()
    if obj is None:
        v.kind = 0
    elif obj is True or obj is False:
        v.kind, v.b = 1, int(obj)
    elif isinstance(obj, int):
        obj = int(obj)
        if _I64_MIN <= obj <= _I64_MAX:
            v.kind, v.i = 2, obj
        else:
            v.kind = 4
            _ctext(v, "text", str(obj).encode(), keep)
    elif isinstance(obj, float):
        v.kind, v.f = 3, obj
    elif isinstance(obj, _decimal.Decimal):
        v.kind = 4
        _ctext(v, "text", _bignum_text(obj).encode(), keep)
    elif isinstance(obj, str):
        v.kind = 5
        _ctext(v, "text", obj.encode("utf-8"), keep)
    elif isinstance(obj, (bytes, bytearray, memoryview)):
        v.kind = 6
        _ctext(v, "text", bytes(obj), keep)
    elif type(obj) in (Comment, CData, Doctype):
        v.kind = {Comment: 10, CData: 11, Doctype: 13}[type(obj)]
        _ctext(v, "text", _text_arg(obj.text, "the text"), keep)
    elif type(obj) is Instruction:
        v.kind = 12
        _ctext(v, "name", _text_arg(obj.target, "the target"), keep)
        _ctext(v, "text", _text_arg(obj.data, "the data"), keep)
    else:
        return None
    return v


def _ctext(v, field, b, keep):
    keep.append(b)
    setattr(v, field, b)
    setattr(v, field + "_len", len(b))


def _key(key):
    if key is None:
        return None, 0
    b = _text_arg(key, "key")
    return b, len(b)


class Document:
    """A tree of data nodes that keep where they were read from. ``Document()`` has a null root;
    ``Document(obj)`` holds plain objects; `Document.parse` and `Document.load` read text, bytes or files.
    Nodes are `data.Node` objects (``doc.root``); close the document (or use ``with``) to free it at once."""

    def __init__(self, obj=None):
        self._h = None
        if obj is None:
            h = c_void_p()
            _check(_L.bk_data_doc_new(ctypes.byref(h)))
        else:
            h = _from_python(obj)
        self._h = h

    @classmethod
    def _own(cls, h):
        d = cls.__new__(cls)
        d._h = h
        return d

    @classmethod
    def parse(cls, src, format, control=None, **options):
        """Reads `src` (str or bytes) in `format` ("json", "xml", "csv", "html" or "binary") with the reading options of
        the matching loads_* call. With a `brightkiln.Control`, setting its cancel flag (from any thread) stops the
        call with `brightkiln.Cancelled`."""
        return cls._own(_read(_format(format), src, options, control))

    @classmethod
    def parse_html_report(cls, src, control=None, *, max_errors=100, **options):
        """Reads an HTML page as ``Document.parse(src, "html")`` does, and gives ``(document, report)``: the
        `data.HtmlReport` has its encoding and up to `max_errors` of its errors."""
        r = c_void_p()
        options["max_errors"] = max_errors
        doc = cls._own(_read(4, src, options, control, ctypes.byref(r)))
        return doc, _report(r)

    @classmethod
    def parse_html_fragment(cls, text, context="body", **options):
        """Reads a piece of HTML (a str) as what is in a `context` element, as ``innerHTML`` does; the root is an array of its
        nodes. The context matters: ``<td>`` is one in a ``"tr"``, and left out in a ``"div"``. For SVG and MathML, write
        ``"svg g"`` or ``"math mi"``."""
        t, c = _text_arg(text, "text"), _text_arg(context, "context")
        html = _html_options(4, options, text)
        opts = _options(options, _READ_KEYS)
        h = c_void_p()
        _check(_L.bk_html_parse_fragment(t, len(t), c, len(c), ctypes.byref(opts), ctypes.byref(html), ctypes.byref(h)))
        return cls._own(h)

    @classmethod
    def load(cls, path, format=None, control=None, **options):
        """Reads a file (`format` may be left out for .json, .xml, .csv, .html and .htm); a missing file raises OSError.
        ``control`` as `Document.parse`'s."""
        fmt = _format_for(path, format)
        p = _path(path)
        html = _html_options(fmt, options)
        opts = _options(options, _READ_KEYS)
        h = c_void_p()
        if html is not None:
            _check(_L.bk_html_load(p, len(p), ctypes.byref(opts), ctypes.byref(html), _ctl(control), ctypes.byref(h), None))
            return cls._own(h)
        _check(_L.bk_data_load_ctl(fmt, p, len(p), ctypes.byref(opts), _ctl(control), ctypes.byref(h)))
        return cls._own(h)

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("this document is closed")
        return self._h

    def close(self):
        """Frees the document now (it is freed when garbage collected anyway); its nodes stop working."""
        h, self._h = self._h, None
        _free(h)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self, _free=_free):
        try:
            h, self._h = self._h, None
            _free(h)
        except Exception:
            pass

    @staticmethod
    def live_handles():
        """How many documents are alive in the library (for leak checks)."""
        return _L.bk_data_doc_live_handles()

    @property
    def root(self):
        """The root `data.Node` (an array of top-level nodes for XML and HTML, an array of rows for CSV)."""
        if not self._h:
            return None
        return Node(self, _root(self._h))

    @property
    def node_count(self):
        """How many nodes the document holds."""
        if not self._h:
            return 0
        n = c_size_t()
        _check(_L.bk_data_node_count(self._h, ctypes.byref(n)))
        return n.value

    def node(self, id):
        """The node with this id (ids are ints from 1, never reused); ValueError if there is none."""
        if isinstance(id, bool) or not isinstance(id, int):
            raise TypeError(f"id must be an int, not {type(id).__name__}")
        if not 1 <= id < 2**32:
            raise ValueError(f"no node {id} in this document (removed, or never made)")
        k = c_uint32()
        _check(_L.bk_data_node_kind(self._handle, id, ctypes.byref(k)))
        return Node(self, id)

    def dumps(self, format, node=None, **options):
        """The document (or the subtree at `node`) written in `format`: str for text formats, bytes for binary.
        Takes the writing options of the matching dumps_* call."""
        n = _root(self._handle) if node is None else self._mine(node)
        return _write_text(self._handle, n, _format(format), options)

    def save(self, path, format=None, node=None, **options):
        """Writes the document (or the subtree at `node`) to a file, replacing it; `format` as for
        `Document.load`."""
        fmt = _format_for(path, format)
        n = _root(self._handle) if node is None else self._mine(node)
        p = _path(path)
        html = _html_options(fmt, options, keys=frozenset(("scripting",)))
        opts = _options(options, _WRITE_KEYS)
        if html is not None:
            _check(_L.bk_html_save(self._handle, n, p, len(p), ctypes.byref(opts), ctypes.byref(html)))
            return
        _check(_L.bk_data_save(self._handle, n, fmt, p, len(p), ctypes.byref(opts)))

    def to_python(self, pairs=False):
        """The whole document as plain objects (``pairs=True``: objects as `data.Pairs`)."""
        return _to_python(self._handle, _root(self._handle), pairs)

    def same(self, other):
        """Whether `other` (a Document) holds the same tree: kinds, values (floats to the bit), keys in order and
        XML nodes; positions don't count."""
        if not isinstance(other, Document):
            raise TypeError(f"expected a Document, not {type(other).__name__}")
        return self.root.same(other.root)

    def copy(self):
        """A new document holding a copy of this one's tree (positions kept)."""
        d = Document()
        n = c_uint32()
        _check(_L.bk_data_add_copy(d._h, 0, None, 0, self._handle, _root(self._handle), ctypes.byref(n)))
        return d

    @property
    def html_quirks(self):
        """How a browser treats this page, by its DOCTYPE: "no" (as the standards say), "limited" or "full" (as very old
        browsers did: a page without a DOCTYPE)."""
        if not self._h:
            return None
        _need_html()
        q = c_uint32()
        _check(_L.bk_html_quirks(self._h, ctypes.byref(q)))
        return ("no", "limited", "full")[q.value]

    def query(self, selector):
        """The first element that a CSS selector (a str or a `web.Selector`) matches, in the document's order, or None. Works
        on HTML and XML. DataError says what is wrong with a selector, and where. Compare what it gives with ``is None``: a
        node with nothing in it, such as a ``<br>``, is false, as an empty list is."""
        return _query(self, 0, selector)

    def query_all(self, selector):
        """Every element that a CSS selector matches, as a list in the document's order. See `Document.query`."""
        return _query_all(self, 0, selector)

    def _mine(self, node):
        if not isinstance(node, Node):
            raise TypeError(f"expected a data.Node, not {type(node).__name__}")
        if node.document is not self:
            raise ValueError("that node belongs to another document")
        return node.id


def _cpos(p):
    return Pos(p.line, p.column, p.offset)


class Node:
    """One node of a `data.Document`: a small handle (document and `id`) that stays valid until the node is
    removed. Children are reached with ``node[i]`` (arrays and elements) and ``node["key"]`` (objects)."""

    __slots__ = ("document", "id")

    def __init__(self, document, id):
        self.document, self.id = document, id

    def __eq__(self, o):
        return type(o) is Node and o.document is self.document and o.id == self.id

    def __hash__(self):
        return hash((id(self.document), self.id))

    def __repr__(self):
        try:
            return f"<data.Node {self.id} {self.kind}>"
        except Exception:
            return f"<data.Node {self.id}>"

    @property
    def _h(self):
        return self.document._handle

    def _u32(self, fn, *args):
        v = c_uint32()
        _check(fn(self._h, self.id, *args, ctypes.byref(v)))
        return v.value

    def _size(self, fn):
        v = c_size_t()
        _check(fn(self._h, self.id, ctypes.byref(v)))
        return v.value

    def _node(self, id):
        return Node(self.document, id) if id else None

    @property
    def kind(self):
        """The kind as a name: "null", "bool", "int", "float", "bignum", "string", "bytes", "array", "object",
        "element", "comment", "cdata", "instruction" or "doctype"."""
        if not self.document._h:
            return None
        return _KINDS[self._u32(_L.bk_data_node_kind)]

    @property
    def pos(self):
        """Where the node was read from, a `data.Pos`."""
        if not self.document._h:
            return None
        p = _CPos()
        _check(_L.bk_data_node_pos(self._h, self.id, ctypes.byref(p)))
        return _cpos(p)

    @property
    def parent(self):
        """The parent node, or None at the root."""
        if not self.document._h:
            return None
        return self._node(self._u32(_L.bk_data_node_parent))

    def __len__(self):
        return self._size(_L.bk_data_node_len)

    def _child(self, i):
        n = len(self)
        if isinstance(i, bool) or not isinstance(i, int):
            raise TypeError(f"index must be an int, not {type(i).__name__}")
        if i < 0:
            i += n
        if not 0 <= i < n:
            raise IndexError(f"index {i} out of range ({n} children)")
        c = c_uint32()
        _check(_L.bk_data_node_child(self._h, self.id, i, ctypes.byref(c)))
        return Node(self.document, c.value)

    def __getitem__(self, i):
        if isinstance(i, str):
            n = self.get(i)
            if n is None:
                raise KeyError(i)
            return n
        return self._child(i)

    def __iter__(self):
        for i in range(len(self)):
            yield self._child(i)

    def __contains__(self, key):
        return self.get(key) is not None

    def get(self, key, default=None):
        """An object's first entry named `key` (a Node), or `default`."""
        b = _text_arg(key, "key")
        c = c_uint32()
        if _check(_L.bk_data_object_find(self._h, self.id, b, len(b), ctypes.byref(c))):
            return Node(self.document, c.value)
        return default

    def get_all(self, key):
        """Every entry of an object named `key` (repeated keys), as a list of Nodes."""
        b = _text_arg(key, "key")
        n = c_size_t()
        _check(_L.bk_data_object_find_all(self._h, self.id, b, len(b), None, 0, ctypes.byref(n)))
        while True:
            cap = n.value
            arr = (c_uint32 * max(cap, 1))()
            _check(_L.bk_data_object_find_all(self._h, self.id, b, len(b), arr, cap, ctypes.byref(n)))
            if n.value <= cap:
                return [Node(self.document, i) for i in arr[:n.value]]

    def key_at(self, index):
        """The key of an object's `index`-th entry."""
        return _out(_L.bk_data_node_key, self._h, self.id, index).decode("utf-8")

    def keys(self):
        """An object's keys in order (repeated keys appear each time)."""
        return [self.key_at(i) for i in range(len(self))]

    def items(self):
        """An object's ``(key, Node)`` entries in order."""
        return [(self.key_at(i), self._child(i)) for i in range(len(self))]

    @property
    def value(self):
        """The value of a scalar (None, bool, int, float, int or Decimal for a bignum, str, bytes), a comment's,
        CDATA's or DOCTYPE's text, or an `data.Instruction`; arrays, objects and elements raise ValueError (use
        `Node.to_python`)."""
        if not self.document._h:
            return None
        v = _CValue()
        _check(_L.bk_data_node_get(self._h, self.id, ctypes.byref(v)))
        k = v.kind
        if k == 0:
            return None
        if k == 1:
            return bool(v.b)
        if k == 2:
            return v.i
        if k == 3:
            return v.f
        if k in (7, 8, 9):
            raise ValueError(f"a node of kind {_KINDS[k]} has no single value (use to_python())")
        raw = _out(_L.bk_data_node_text, self._h, self.id, guess=max(v.text_len, 1))
        if k == 4:
            return _bignum(raw.decode("ascii"))
        if k == 6:
            return raw
        t = raw.decode("utf-8")
        if k == 12:
            return Instruction(self.name, t)
        return {5: str, 10: Comment, 11: CData, 13: Doctype}[k](t) if k != 5 else t

    def to_python(self, pairs=False):
        """The node and everything under it as plain objects (``pairs=True``: objects as `data.Pairs`)."""
        return _to_python(self._h, self.id, pairs)

    def same(self, other):
        """Whether the subtree at `other` (a Node, of any document) is the same as this one (positions don't
        count)."""
        if not isinstance(other, Node):
            raise TypeError(f"expected a data.Node, not {type(other).__name__}")
        return bool(_check(_L.bk_data_same(self._h, self.id, other._h, other.id)))

    # --- elements and instructions

    @property
    def name(self):
        """An element's name or an instruction's target (None for other kinds)."""
        if not self.document._h or self.kind not in ("element", "instruction"):
            return None
        return _out(_L.bk_data_node_name, self._h, self.id).decode("utf-8")

    @property
    def text(self):
        """An element's own text (its string and CDATA children joined), or the text of a string, comment, CDATA,
        DOCTYPE or instruction's data; ValueError for other kinds."""
        if not self.document._h:
            return None
        fn = _L.bk_data_element_text if self.kind == "element" else _L.bk_data_node_text
        return _out(fn, self._h, self.id).decode("utf-8")

    @property
    def text_content(self):
        """All the text in this node, as a page's ``textContent``: every string and CDATA section under it, however deep, joined.
        What a ``<template>`` in it holds is left out."""
        if not self.document._h:
            return None
        return _out(_L.bk_data_node_text_content, self._h, self.id).decode("utf-8")

    @property
    def attrs(self):
        """An element's attributes as a dict (in order)."""
        if not self.document._h:
            return {}
        n = self._size(_L.bk_data_element_attr_count)
        return {_out(_L.bk_data_element_attr_name, self._h, self.id, i).decode("utf-8"):
                _out(_L.bk_data_element_attr_value, self._h, self.id, i).decode("utf-8") for i in range(n)}

    def attr(self, name, default=None):
        """An element's attribute `name`, or `default`."""
        b = _text_arg(name, "name")
        n = c_size_t()
        if not _check(_L.bk_data_element_attr(self._h, self.id, b, len(b), None, 0, ctypes.byref(n))):
            return default
        return _out(_L.bk_data_element_attr, self._h, self.id, b, len(b), guess=n.value).decode("utf-8")

    def attr_pos(self, name):
        """Where an element's attribute `name` was read from (its name's position), or None."""
        b = _text_arg(name, "name")
        p = _CPos()
        if _check(_L.bk_data_element_attr_pos(self._h, self.id, b, len(b), ctypes.byref(p))):
            return _cpos(p)
        return None

    @property
    def namespace(self):
        """The namespace URI of an element's name (from the ``xmlns`` declarations in scope), or None."""
        if not self.document._h:
            return None
        n = c_size_t()
        if not _check(_L.bk_data_element_namespace(self._h, self.id, None, 0, ctypes.byref(n))):
            return None
        return _out(_L.bk_data_element_namespace, self._h, self.id, guess=n.value).decode("utf-8")

    def attr_namespace(self, name):
        """The namespace URI of an element's attribute `name` (prefixed attributes only), or None."""
        b = _text_arg(name, "name")
        n = c_size_t()
        if not _check(_L.bk_data_element_attr_namespace(self._h, self.id, b, len(b), None, 0, ctypes.byref(n))):
            return None
        return _out(_L.bk_data_element_attr_namespace, self._h, self.id, b, len(b), guess=n.value).decode("utf-8")

    @property
    def html_namespace(self):
        """Which language an element of an HTML document belongs to: "html", "svg" or "mathml"; None for all other nodes."""
        if not self.document._h or self.kind != "element":
            return None
        v = _CValue()
        _check(_L.bk_data_node_get(self._h, self.id, ctypes.byref(v)))
        return _HTML_NS[v.i]

    # --- HTML and selectors

    def query(self, selector):
        """The first element under this node that a CSS selector (a str or a `web.Selector`) matches, or None. The node
        itself is not looked at, but what it is in counts: ``body p`` finds a ``<p>`` from inside the body too."""
        return _query(self.document, self.id, selector)

    def query_all(self, selector):
        """Every element under this node that a CSS selector matches, as a list in the document's order."""
        return _query_all(self.document, self.id, selector)

    def matches(self, selector):
        """Whether this node is an element that a CSS selector matches."""
        h, b = _selector(selector)
        if h:
            return bool(_check(_L.bk_css_selector_matches(h, self._h, self.id)))
        return bool(_check(_L.bk_data_matches(self._h, self.id, b, len(b))))

    def closest(self, selector):
        """The nearest element that a CSS selector matches: this one, or one that it is in; None if there is none."""
        h, b = _selector(selector)
        if h:
            return self._node(self._u32(lambda d, n, out: _L.bk_css_selector_closest(h, d, n, out)))
        return self._node(self._u32(_L.bk_data_closest, b, len(b)))

    @property
    def inner_html(self):
        """What is in an element, as HTML text. Setting it reads the text as in that place and replaces what was there."""
        if not self.document._h:
            return None
        _need_html()
        return _out(_L.bk_html_inner, self._h, self.id).decode("utf-8")

    @inner_html.setter
    def inner_html(self, text):
        self.set_inner_html(text)

    def set_inner_html(self, text, **options):
        """Sets `Node.inner_html`, with reading options (the limits, scripting). If it fails, nothing changes."""
        t = _text_arg(text, "text")
        html = _html_options(4, options, text)
        opts = _options(options, _READ_KEYS)
        _check(_L.bk_html_set_inner(self._h, self.id, t, len(t), ctypes.byref(opts), ctypes.byref(html)))

    def set_attr(self, name, value):
        """Sets an element's attribute (an existing one keeps its place)."""
        nb, vb = _text_arg(name, "name"), _text_arg(value, "value")
        _check(_L.bk_data_element_set_attr(self._h, self.id, nb, len(nb), vb, len(vb)))

    def remove_attr(self, name):
        """Removes an element's attribute; returns whether it was there."""
        b = _text_arg(name, "name")
        return bool(_check(_L.bk_data_element_remove_attr(self._h, self.id, b, len(b))))

    def add_class(self, classes):
        """Adds classes, separated by spaces, that an element of an HTML document does not have yet."""
        _need_html()
        b = _text_arg(classes, "classes")
        _check(_L.bk_html_add_class(self._h, self.id, b, len(b)))

    def remove_class(self, classes):
        """Takes classes, separated by spaces, away from an element."""
        _need_html()
        b = _text_arg(classes, "classes")
        _check(_L.bk_html_remove_class(self._h, self.id, b, len(b)))

    def has_class(self, name):
        """Whether an element has the class."""
        _need_html()
        b = _text_arg(name, "name")
        return bool(_check(_L.bk_html_has_class(self._h, self.id, b, len(b))))

    def style(self, property):
        """The value of a CSS property in an element's own ``style``, with ``!important`` if it is so, or None. Style sheets are not
        looked at."""
        _need_html()
        b, important, there = _text_arg(property, "property"), c_uint32(), []

        def call(*out):
            there[:] = [_L.bk_html_style(self._h, self.id, b, len(b), *out, ctypes.byref(important))]
            return there[0]

        v = _out(call).decode("utf-8")
        return v + " !important" * important.value if there[0] else None

    def set_style(self, property, value):
        """Sets a CSS property in an element's ``style``. The value is one value and no more, which can end in ``!important``: a text that
        would end the declaration is a `data.DataError`."""
        _need_html()
        p, v = _text_arg(property, "property"), _text_arg(value, "value")
        _check(_L.bk_html_set_style(self._h, self.id, p, len(p), v, len(v)))

    def remove_style(self, property):
        """Takes a CSS property out of an element's ``style``; returns whether it was there."""
        _need_html()
        b = _text_arg(property, "property")
        return bool(_check(_L.bk_html_remove_style(self._h, self.id, b, len(b))))

    def check_html(self):
        """None if browsers read this node, once it is written, as the same tree; else the first place that comes out otherwise, as
        text: ``p > div: ...``. HTML has rules for what can be where, and text cannot say it all."""
        _need_html()
        return _out(_L.bk_html_check, self._h, self.id).decode("utf-8") or None

    def normalize_text(self):
        """Merges an element's adjacent text children and drops empty ones, all the way down."""
        _check(_L.bk_data_normalize_text(self._h, self.id))

    # --- building

    def set(self, obj):
        """Replaces this node's value in place (it keeps its id; its old children are removed). `obj` is any
        plain object."""
        keep = []
        v = _cvalue(obj, keep)
        if v is not None:
            _check(_L.bk_data_set(self._h, self.id, ctypes.byref(v)))
            return
        tmp = _from_python(obj)
        try:
            self._fill(tmp, _root(tmp))
        finally:
            _free(tmp)

    def _fill(self, src, sid):
        """Makes this node a copy of node `sid` of the document handle `src`."""
        par = c_uint32()
        _check(_L.bk_data_node_parent(self._h, self.id, ctypes.byref(par)))
        if not par.value:
            n = c_uint32()
            _check(_L.bk_data_add_copy(self._h, 0, None, 0, src, sid, ctypes.byref(n)))
            return
        k = c_uint32()
        _check(_L.bk_data_node_kind(src, sid, ctypes.byref(k)))
        keep = []
        v = _CValue(kind=k.value)
        if k.value == 9:
            was = _CValue()
            _check(_L.bk_data_node_get(src, sid, ctypes.byref(was)))
            if was.i:
                v.kind, v.i = 14, was.i
            _ctext(v, "name", _out(_L.bk_data_node_name, src, sid), keep)
        elif k.value not in (7, 8):
            # a scalar or XML leaf: copy it through the plain form
            sub = Document.__new__(Document)
            sub._h = src
            self.set(Node(sub, sid).value)
            sub._h = None
            return
        _check(_L.bk_data_set(self._h, self.id, ctypes.byref(v)))
        if k.value == 9:
            n = c_size_t()
            _check(_L.bk_data_element_attr_count(src, sid, ctypes.byref(n)))
            for i in range(n.value):
                an = _out(_L.bk_data_element_attr_name, src, sid, i)
                av = _out(_L.bk_data_element_attr_value, src, sid, i)
                _check(_L.bk_data_element_set_attr(self._h, self.id, an, len(an), av, len(av)))
        n = c_size_t()
        _check(_L.bk_data_node_len(src, sid, ctypes.byref(n)))
        seen = set()
        for i in range(n.value):
            c, out = c_uint32(), c_uint32()
            _check(_L.bk_data_node_child(src, sid, i, ctypes.byref(c)))
            if k.value != 8:
                _check(_L.bk_data_add_copy(self._h, self.id, None, 0, src, c.value, ctypes.byref(out)))
                continue
            key = _out(_L.bk_data_node_key, src, sid, i)
            if key not in seen:
                seen.add(key)
                _check(_L.bk_data_add_copy(self._h, self.id, key, len(key), src, c.value, ctypes.byref(out)))
            else:
                null = _CValue()
                _check(_L.bk_data_append(self._h, self.id, key, len(key), ctypes.byref(null), ctypes.byref(out)))
                Node(self.document, out.value)._fill(src, c.value)

    def add(self, obj, key=None):
        """Adds `obj` (any plain object) as a new child and returns its Node: pushed onto an array or element
        (no key), or put in an object under `key` (an existing entry with that key is replaced in place)."""
        kb, kn = _key(key)
        keep = []
        v = _cvalue(obj, keep)
        out = c_uint32()
        if v is not None:
            _check(_L.bk_data_add(self._h, self.id, kb, kn, ctypes.byref(v), ctypes.byref(out)))
            return Node(self.document, out.value)
        tmp = _from_python(obj)
        try:
            _check(_L.bk_data_add_copy(self._h, self.id, kb, kn, tmp, _root(tmp), ctypes.byref(out)))
        finally:
            _free(tmp)
        return Node(self.document, out.value)

    def append(self, key, obj):
        """Adds `obj` to an object under `key` even if the key is already there (a repeated key); returns its
        Node."""
        kb, kn = _key(key)
        keep = []
        v = _cvalue(obj, keep)
        out = c_uint32()
        _check(_L.bk_data_append(self._h, self.id, kb, kn, ctypes.byref(v if v is not None else _CValue()),
                                 ctypes.byref(out)))
        n = Node(self.document, out.value)
        if v is None:
            n.set(obj)
        return n

    def add_copy(self, src, key=None):
        """Adds a copy of the subtree at `src` (a Node of any document, positions kept) as a new child, like
        `Node.add`; returns its Node."""
        if not isinstance(src, Node):
            raise TypeError(f"expected a data.Node, not {type(src).__name__}")
        kb, kn = _key(key)
        out = c_uint32()
        _check(_L.bk_data_add_copy(self._h, self.id, kb, kn, src._h, src.id, ctypes.byref(out)))
        return Node(self.document, out.value)

    def remove(self):
        """Removes the node and everything under it (the root cannot be removed)."""
        _check(_L.bk_data_remove(self._h, self.id))


# ------------------------------------------------------------------ streaming

Event = _namedtuple("Event", "kind value name attrs quoted pos", defaults=(None, None, None, False, None))
Event.__doc__ = """One step of a data stream. `kind` is "start_object", "end_object", "start_array", "end_array",
"key" (value: the key), "null", "bool", "int", "float", "bignum", "string", "bytes" (value: the value),
"start_element" (name, attrs: a list of (name, value) pairs; value: in the binary form of an HTML document "html", "svg" or
"mathml"), "end_element", "comment", "cdata", "doctype" (value:
the text), "instruction" (name: the target, value: the data), and for CSV read as events "field" (value: the raw
text, quoted: whether it was quoted) and "end_row". HTML gives its tags, texts and comments as they were written, not a tree:
an "end_element" has a name and may have no start, or be missing, and a "start_element" has True as its value if it ends in
``/>``. `pos` is a `data.Pos` (end events of objects have none)."""


class Reader:
    """Reads data as a stream: iterate for `data.Event` objects, or call `Reader.documents` for one
    `data.Document` per top-level value (per row for CSV). `source` is bytes, a str, or anything with a ``read``
    method (a file opened in binary mode, a socket file); without one, `Reader.feed` the data yourself and
    iterating stops when more is needed. Takes the reading options of the matching loads_* call."""

    def __init__(self, format, source=None, *, chunk_size=65536, **options):
        self._h = None
        self._own = None
        fmt = _format(format)
        if isinstance(chunk_size, bool) or not isinstance(chunk_size, int):
            raise TypeError("chunk_size must be an int")
        if chunk_size < 1:
            raise ValueError(f"chunk_size must be at least 1, not {chunk_size}")
        html = _html_options(fmt, options, source)
        opts = _options(options, _READ_KEYS)
        h = c_void_p()
        if html is not None:
            _check(_L.bk_data_reader_new_html(ctypes.byref(opts), ctypes.byref(html), ctypes.byref(h)))
        else:
            _check(_L.bk_data_reader_new(fmt, ctypes.byref(opts), ctypes.byref(h)))
        self._html = html is not None
        self._h = h
        self._chunk = chunk_size
        self._ended = False
        self._src = None
        self._finished = False
        self._ev = _CEvent()
        if source is not None:
            if isinstance(source, (bytes, bytearray, memoryview, str)):
                self.feed(source)
                self.finish()
            elif callable(getattr(source, "read", None)):
                self._src = source
            else:
                raise TypeError(f"source must be bytes, a str or a readable object, not {type(source).__name__}")

    @classmethod
    def open(cls, path, format=None, **options):
        """A Reader over a file (closed with the reader); `format` may be left out as for `Document.load`."""
        fmt = _FORMAT_NAMES[_format_for(path, format)]
        f = open(path, "rb")
        try:
            r = cls(fmt, f, **options)
        except BaseException:
            f.close()
            raise
        r._own = f
        return r

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("this reader is closed")
        return self._h

    def close(self):
        """Frees the reader (and closes the file `Reader.open` opened)."""
        h, self._h = self._h, None
        if h:
            _L.bk_data_reader_free(h)
        f, self._own = self._own, None
        if f is not None:
            f.close()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self, _L=_L):
        try:
            h, self._h = self._h, None
            if h:
                _L.bk_data_reader_free(h)
        except Exception:
            pass

    @staticmethod
    def live_handles():
        """How many readers are alive in the library (for leak checks)."""
        return _L.bk_data_reader_live_handles()

    def feed(self, data):
        """Gives the reader more input (bytes, or a str as UTF-8)."""
        b = _input(data)
        _check(_L.bk_data_reader_feed(self._handle, b, len(b)))

    def finish(self):
        """Says the input is complete (a reader fed by hand needs this to end)."""
        self._finished = True
        _check(_L.bk_data_reader_finish(self._handle))

    @property
    def depth(self):
        """How many containers are open at this point of the stream (0 for CSV)."""
        if not self._h:
            return 0
        n = c_size_t()
        _check(_L.bk_data_reader_depth(self._h, ctypes.byref(n)))
        return n.value

    def _more(self):
        """Feeds the next chunk from the source; False when there is nothing more to feed."""
        if self._src is None or self._finished:
            return False
        chunk = self._src.read(self._chunk)
        if chunk:
            self.feed(chunk)
        else:
            self.finish()
        return True

    def _text(self, fn, *args):
        return _out(fn, self._h, *args)

    def __iter__(self):
        return self

    def __next__(self):
        if self._ended:
            raise StopIteration
        ev = self._ev
        while True:
            step = _check(_L.bk_data_reader_next(self._handle, ctypes.byref(ev)))
            if step == 1:
                break
            if step == 2:
                self._ended = True
                raise StopIteration
            if not self._more():
                raise StopIteration
        k = _EVENTS[ev.kind]
        pos = Pos(ev.pos.line, ev.pos.column, ev.pos.offset)
        if k == "end_element" and self._html:
            return Event(k, name=self._text(_L.bk_data_reader_name).decode("utf-8"), pos=pos)
        if k in ("start_object", "end_object", "start_array", "end_array", "end_element", "end_row", "null"):
            return Event(k, pos=pos)
        if k == "bool":
            return Event(k, bool(ev.b), pos=pos)
        if k == "int":
            return Event(k, ev.i, pos=pos)
        if k == "float":
            return Event(k, ev.f, pos=pos)
        if k in ("start_element", "start_html_element"):
            value = _HTML_NS[ev.i] if k == "start_html_element" else (True if ev.b else None)
            name = self._text(_L.bk_data_reader_name).decode("utf-8")
            attrs = [(self._text(_L.bk_data_reader_attr_name, i).decode("utf-8"),
                      self._text(_L.bk_data_reader_attr_value, i).decode("utf-8")) for i in range(ev.attr_count)]
            return Event("start_element", value, name, attrs, pos=pos)
        raw = self._text(_L.bk_data_reader_text)
        if k == "bytes":
            return Event(k, raw, pos=pos)
        if k == "bignum":
            return Event(k, _bignum(raw.decode("ascii")), pos=pos)
        if k == "instruction":
            return Event(k, raw.decode("utf-8"), self._text(_L.bk_data_reader_name).decode("utf-8"), pos=pos)
        return Event(k, raw.decode("utf-8"), quoted=bool(ev.b) if k == "field" else False, pos=pos)

    def html_report(self):
        """What an HTML reader found so far beside its events: a `data.HtmlReport`, with errors if the reader was given
        ``max_errors``. The encoding is None until it is settled, which takes up to 1024 bytes of the page."""
        h = c_void_p()
        _check(_L.bk_data_reader_html_report(self._handle, ctypes.byref(h)))
        return _report(h)

    def documents(self):
        """Yields one `data.Document` per top-level value: each JSON Lines line or binary value, each top-level
        XML node, or each CSV row (an array, or an object with ``header=True``)."""
        while not self._ended:
            h = c_void_p()
            step = _check(_L.bk_data_reader_next_document(self._handle, ctypes.byref(h)))
            if step == 1:
                yield Document._own(h)
            elif step == 2:
                self._ended = True
            elif not self._more():
                return


class Writer:
    """Writes data as a stream of events and values: to memory (`Writer.finish` returns the text, or bytes for
    the binary form) or to the file at `path`. ``lines=True`` writes JSON Lines (one value per line);
    ``multiple=True`` several binary values. Takes the writing options of the matching dumps_* call (a stream
    cannot sort keys). Use it with ``with`` to finish and free it."""

    def __init__(self, format, path=None, *, lines=False, multiple=False, **options):
        self._h = None
        self._fmt = fmt = _format(format)
        _flag(lines, "lines")
        _flag(multiple, "multiple")
        if lines and fmt != 0:
            raise ValueError("lines=True is for JSON only")
        if multiple and fmt != 3:
            raise ValueError("multiple=True is for the binary form only")
        opts = _options(options, _WRITE_KEYS)
        h = c_void_p()
        p = None if path is None else _path(path)
        pn = 0 if p is None else len(p)
        if lines:
            _check(_L.bk_data_writer_new_lines(p, pn, ctypes.byref(opts), ctypes.byref(h)))
        elif multiple:
            _check(_L.bk_data_writer_new_multiple(p, pn, ctypes.byref(opts), ctypes.byref(h)))
        elif p is None:
            _check(_L.bk_data_writer_new(fmt, ctypes.byref(opts), ctypes.byref(h)))
        else:
            _check(_L.bk_data_writer_new_file(fmt, p, pn, ctypes.byref(opts), ctypes.byref(h)))
        self._h = h
        self._file = p is not None
        self._done = False

    @property
    def _handle(self):
        if not self._h:
            raise ValueError("this writer is closed")
        return self._h

    def close(self):
        """Frees the writer (without finishing it)."""
        h, self._h = self._h, None
        if h:
            _L.bk_data_writer_free(h)

    def __enter__(self):
        return self

    def __exit__(self, exc_type, *exc):
        try:
            if exc_type is None and self._h and not self._done:
                self.finish()
        finally:
            self.close()

    def __del__(self, _L=_L):
        try:
            h, self._h = self._h, None
            if h:
                _L.bk_data_writer_free(h)
        except Exception:
            pass

    @staticmethod
    def live_handles():
        """How many writers are alive in the library (for leak checks)."""
        return _L.bk_data_writer_live_handles()

    @property
    def depth(self):
        """How many containers are open."""
        if not self._h:
            return 0
        n = c_size_t()
        _check(_L.bk_data_writer_depth(self._h, ctypes.byref(n)))
        return n.value

    def _event(self, kind, text=None, name=None, attrs=None, i=0, f=0.0, b=0, pos=None):
        e = _CEvent(kind=_EVENT_IDS[kind], b=b, i=i, f=f)
        keep = []
        if text is not None:
            _ctext(e, "text", text, keep)
        if name is not None:
            _ctext(e, "name", _text_arg(name, "name"), keep)
        if attrs:
            arr = (_CAttr * len(attrs))()
            for j, (an, av) in enumerate(_attr_pairs(attrs)):
                nb, vb = _text_arg(an, "an attribute name"), _text_arg(av, "an attribute value")
                keep += (nb, vb)
                arr[j] = _CAttr(nb, len(nb), vb, len(vb))
            e.attrs, e.attr_count = arr, len(attrs)
        if pos is not None:
            line, col, off = pos
            e.pos = _CPos(line, col, off)
        _check(_L.bk_data_writer_write(self._handle, ctypes.byref(e)))

    def write(self, event):
        """Writes one `data.Event` (its position is kept only with ``binary_positions=True``)."""
        if not isinstance(event, tuple) or not hasattr(event, "kind"):
            raise TypeError(f"expected a data.Event, not {type(event).__name__}")
        k, v, pos = event.kind, event.value, event.pos
        if k not in _EVENT_IDS:
            raise ValueError(f"unknown event kind {k!r}")
        if k in ("null", "bool", "int", "float", "bignum", "string", "bytes"):
            if not self._scalar(v, k, pos):
                raise TypeError(f"a {k} event cannot hold a {type(v).__name__}")
        elif k in ("key", "comment", "cdata", "doctype"):
            self._event(k, _text_arg(v, "the event's value"), pos=pos)
        elif k == "instruction":
            self._event(k, _text_arg(v if v is not None else "", "the data"), name=event.name, pos=pos)
        elif k == "start_element":
            if v in _HTML_NS[1:]:
                self._event("start_html_element", name=event.name, attrs=event.attrs, i=_HTML_NS.index(v), pos=pos)
            else:
                self._event(k, name=event.name, attrs=event.attrs, pos=pos)
        else:
            self._event(k, pos=pos)

    def _scalar(self, v, kind=None, pos=None):
        if v is None:
            k, args = "null", {}
        elif v is True or v is False:
            k, args = "bool", {"b": int(v)}
        elif isinstance(v, int):
            v = int(v)
            if _I64_MIN <= v <= _I64_MAX:
                k, args = "int", {"i": v}
            else:
                k, args = "bignum", {"text": str(v).encode()}
        elif isinstance(v, float):
            k, args = "float", {"f": v}
        elif isinstance(v, _decimal.Decimal):
            k, args = "bignum", {"text": _bignum_text(v).encode()}
        elif isinstance(v, str):
            k, args = "string", {"text": v.encode("utf-8")}
        elif isinstance(v, (bytes, bytearray, memoryview)):
            k, args = "bytes", {"text": bytes(v)}
        else:
            return False
        if kind is not None and kind != k and not (kind == "bignum" and k == "int"):
            raise TypeError(f"a {kind} event cannot hold {v!r}")
        if kind == "bignum" and k == "int":
            k, args = "bignum", {"text": str(v).encode()}
        self._event(k, pos=pos, **args)
        return True

    def start_object(self):
        """Starts an object (then alternate `Writer.key` and values, and `Writer.end_object`)."""
        self._event("start_object")

    def end_object(self):
        """Ends the innermost object."""
        self._event("end_object")

    def start_array(self):
        """Starts an array."""
        self._event("start_array")

    def end_array(self):
        """Ends the innermost array."""
        self._event("end_array")

    def key(self, key):
        """Writes an object's next key."""
        self._event("key", _text_arg(key, "key"))

    def value(self, obj):
        """Writes a whole value: a scalar, or any plain object (lists, dicts, elements, ...) at once."""
        if self._scalar(obj):
            return
        t = type(obj)
        if t in (Comment, CData, Doctype):
            self._event({Comment: "comment", CData: "cdata", Doctype: "doctype"}[t], _text_arg(obj.text, "the text"))
            return
        if t is Instruction:
            self.instruction(obj.target, obj.data)
            return
        tmp = _from_python(obj)
        try:
            _check(_L.bk_data_writer_write_node(self._handle, tmp, _root(tmp)))
        finally:
            _free(tmp)

    def start_element(self, name, attrs=None):
        """Starts an XML element; `attrs` is a dict (or a list of (name, value) pairs)."""
        self._event("start_element", name=name, attrs=attrs)

    def end_element(self):
        """Ends the innermost element."""
        self._event("end_element")

    def comment(self, text):
        """Writes an XML comment."""
        self._event("comment", _text_arg(text, "text"))

    def cdata(self, text):
        """Writes an XML CDATA section."""
        self._event("cdata", _text_arg(text, "text"))

    def instruction(self, target, data=""):
        """Writes an XML processing instruction."""
        self._event("instruction", _text_arg(data, "data"), name=target)

    def doctype(self, text):
        """Writes an XML DOCTYPE (its text as kept, e.g. ``"html"``)."""
        self._event("doctype", _text_arg(text, "text"))

    def write_node(self, node):
        """Writes a `data.Node` and everything under it."""
        if not isinstance(node, Node):
            raise TypeError(f"expected a data.Node, not {type(node).__name__}")
        _check(_L.bk_data_writer_write_node(self._handle, node._h, node.id))

    def columns(self, names):
        """Gives a CSV writer its columns up front (before the first row); the header is written even with no
        rows."""
        if isinstance(names, str):
            raise TypeError("names must be a list of str")
        names = list(names)
        keep = [_text_arg(n, "a column name") for n in names]
        arr = (_CAttr * max(len(keep), 1))()
        for j, b in enumerate(keep):
            arr[j] = _CAttr(b, len(b), None, 0)
        _check(_L.bk_data_writer_columns(self._handle, arr, len(keep)))

    def finish(self):
        """Checks that the stream is complete and finishes it: returns the text (bytes for the binary form) of a
        memory writer, None for a file writer."""
        _check(_L.bk_data_writer_finish(self._handle))
        self._done = True
        if self._file:
            return None
        n = c_size_t()
        _check(_L.bk_data_writer_pending(self._h, ctypes.byref(n)))
        parts = []
        while n.value:
            buf = ctypes.create_string_buffer(n.value)
            got = c_size_t()
            _check(_L.bk_data_writer_take(self._h, buf, n.value, ctypes.byref(got)))
            parts.append(buf.raw[:got.value])
            _check(_L.bk_data_writer_pending(self._h, ctypes.byref(n)))
        return _text_out(self._fmt, b"".join(parts))


def _attr_pairs(attrs):
    if isinstance(attrs, _Mapping):
        return list(attrs.items())
    out = []
    for p in attrs:
        try:
            k, v = p
        except (TypeError, ValueError):
            raise TypeError(f"attributes must be (name, value) pairs, not {p!r}") from None
        out.append((k, v))
    return out


# ------------------------------------------------------------------ mapping: classes <-> data

class _Big:
    """A bignum while mapping: its exact source text."""

    __slots__ = ("text",)

    def __init__(self, text):
        self.text = text


class _Absent:
    __slots__ = ()


_ABSENT = _Absent()
_I64 = (-2**63, 2**63)
_WS = "\t\n\x0b\x0c\r \x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029" \
    "\u202f\u205f\u3000"
_ESC = {'"': '\\"', "\\": "\\\\", "\n": "\\n", "\r": "\\r", "\t": "\\t", "\b": "\\b", "\f": "\\f"}
_FLOAT_TEXT = _re.compile(r"[+-]?(?:(?i:inf|infinity|nan)|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)\Z")
_PLAIN_KEY = _re.compile(r"[A-Za-z_][A-Za-z0-9_\-]*\Z")
_B64 = _re.compile(r"(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?\Z")
_HEX = _re.compile(r"#(?:[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})\Z")
_COLOR_WHAT = 'a color ("#rrggbbaa" or [r, g, b, a])'


def _trim(s):
    return s.strip(_WS)


def _q(s, clip=True):
    """Text quoted as JSON (cut to 40 characters), as the library's messages show it."""
    if clip:
        s = s[:40]
    out = []
    for ch in s:
        e = _ESC.get(ch)
        if e is not None:
            out.append(e)
        elif ch < " ":
            out.append(f"\\u{ord(ch):04x}")
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def _ffmt(f):
    """A float written the way the library writes floats (shortest form, `1e16`, `NaN`, `inf`)."""
    if f != f:
        return "NaN"
    if f in (float("inf"), float("-inf")):
        return "inf" if f > 0 else "-inf"
    r = repr(f)
    # Two shortest forms can be exactly as close (562949953421312.25 between ...312.2 and ...312.3): Python's
    # repr takes the even last digit, the library (Rust's formatting) the larger one.
    m, sep, e = r.partition("e")
    if m[-1] in "02468" and m.strip("-0.") != "":
        alt = m[:-1] + str(int(m[-1]) + 1) + sep + e
        if float(alt) == f and abs(_Fraction(alt) - _Fraction(f)) == abs(_Fraction(r) - _Fraction(f)):
            r = alt
    if "e" in r:
        m, e = r.split("e")
        return f"{m}e{int(e)}"
    return r


def _digits(v):
    try:
        return str(v)
    except ValueError:  # beyond the interpreter's integer string limit
        return "a number too long to show"


def _btext(v):
    return v.text if type(v) is _Big else _bignum_text(v)


def _join(seg, rest):
    if not rest:
        return seg
    return seg + rest if rest.startswith("[") else seg + "." + rest


class _Fail(Exception):
    """A mapping error on its way up: message, where (a loc) and the path built so far."""

    def __init__(self, msg, loc):
        super().__init__(msg)
        self.msg, self.loc, self.path = msg, loc, ""

    def key(self, k):
        seg = k if _PLAIN_KEY.match(k) else f"[{_q(k, False)}]"
        self.path = _join(seg, self.path)
        return self

    def index(self, i):
        self.path = _join(f"[{i}]", self.path)
        return self


def _kind(v):
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "bool"
    if isinstance(v, int):
        return "int" if _I64[0] <= v < _I64[1] else "bignum"
    if isinstance(v, float):
        return "float"
    if isinstance(v, (_Big, _decimal.Decimal)):
        return "bignum"
    if isinstance(v, str):
        return "string"
    if isinstance(v, (bytes, bytearray, memoryview)):
        return "bytes"
    if isinstance(v, Pairs):
        return "object"
    if isinstance(v, (list, tuple)):
        return "array"
    if isinstance(v, _Mapping):
        return "object"
    if isinstance(v, Element):
        return "element"
    if isinstance(v, Comment):
        return "comment"
    if isinstance(v, CData):
        return "cdata"
    if isinstance(v, Instruction):
        return "instruction"
    if isinstance(v, Doctype):
        return "doctype"
    raise TypeError(f"cannot read a {type(v).__name__} as data")


def _found(v):
    k = _kind(v)
    return "null" if k == "null" else ("an " if k[0] in "aeiou" else "a ") + k


def _expected(v, loc, what):
    return _Fail(f"expected {what}, found {_found(v)}", loc)


def _is_array(v):
    return isinstance(v, (list, tuple)) and not isinstance(v, Pairs)


def _is_object(v):
    return isinstance(v, (Pairs, _Mapping))


def _entries(v):
    return list(v) if isinstance(v, Pairs) else list(v.items())


def _blank(v, o):
    return o[1] and isinstance(v, str) and not _trim(v)


def _pos_of(node, loc):
    steps = []
    while loc is not None:
        loc, s = loc
        steps.append(s)
    n = node
    for s in reversed(steps):
        if isinstance(s, str):
            return n.attr_pos(s) or n.pos
        n = n._child(s)
    return n.pos


# --- XML elements read in place

def _xmlns(name):
    return name == "xmlns" or name.startswith("xmlns:")


def _own_text(el):
    return "".join(c if isinstance(c, str) else c.text for c in el.children if isinstance(c, (str, CData)))


def _text_only(el):
    return all(_xmlns(n) for n in el.attrs) and not any(isinstance(c, Element) for c in el.children)


def _with_items(el, loc, key):
    """The items an element holds for field `key`, as (value, loc) pairs."""
    if key == "#text":
        return [(_own_text(el), loc)]
    kids = [(c, (loc, i)) for i, c in enumerate(el.children) if isinstance(c, Element) and c.name == key]
    picks = []
    if key in el.attrs and not _xmlns(key):
        if kids:
            raise _Fail(f"{_q(key)} is both an attribute and a child element", kids[0][1])
        picks.append((el.attrs[key], (loc, key)))
    for c, cl in kids:
        picks.append((_own_text(c), cl) if _text_only(c) else (c, cl))
    return picks


def _check_fields(el, loc, known):
    for n in el.attrs:
        if not _xmlns(n) and n not in known:
            raise _Fail(f"unknown field {_q(n)}", (loc, n))
    for i, c in enumerate(el.children):
        if isinstance(c, Element):
            if c.name not in known:
                raise _Fail(f"unknown field {_q(c.name)}", (loc, i))
        elif isinstance(c, (str, CData)) and "#text" not in known:
            if _trim(c if isinstance(c, str) else c.text):
                raise _Fail('unknown field "#text"', (loc, i))


# --- readers (and writers) per type

def _int_of(v, loc, o):
    if isinstance(v, bool):
        raise _expected(v, loc, "an integer")
    if isinstance(v, int):
        return v
    if isinstance(v, (_Big, _decimal.Decimal)):
        t = _btext(v)
        if _INT_TEXT.match(t):
            return _int_text(t, loc)
        raise _expected(v, loc, "an integer")
    if o[1] and isinstance(v, str):
        t = _trim(v)
        if _INT_TEXT.match(t):
            return _int_text(t, loc)
        raise _Fail(f"expected an integer, found {_q(t)}", loc)
    raise _expected(v, loc, "an integer")


def _int_text(t, loc):
    try:
        return int(t)
    except ValueError:  # beyond the interpreter's integer string limit
        raise _Fail(f"out of range for int: {t[:40]}", loc) from None


class _R:
    """Reads one type from plain values (with locs for errors) and writes it back as plain values."""

    def items(self, items, key, o):
        if not items:
            return _ABSENT
        if len(items) == 1:
            return self.read(items[0][0], items[0][1], o)
        raise _Fail(f"expected one <{key}> element, found {len(items)}", items[1][1])

    def missing(self):
        return _ABSENT

    def write(self, v, seen):
        return _w(v, seen)


class _RInt(_R):
    def read(self, v, loc, o):
        return _int_of(v, loc, o)


class _RFloat(_R):
    def read(self, v, loc, o):
        if isinstance(v, bool):
            raise _expected(v, loc, "a number")
        if isinstance(v, float):
            return v
        if isinstance(v, int):
            try:
                return float(v)
            except OverflowError:
                raise _Fail(f"out of range for f64: {_digits(v)[:40]}", loc) from None
        if isinstance(v, (_Big, _decimal.Decimal)):
            t = _btext(v)
            f = float(t)
            if f - f != 0:
                raise _Fail(f"out of range for f64: {t[:40]}", loc)
            return f
        if o[1] and isinstance(v, str):
            t = _trim(v)
            if _FLOAT_TEXT.match(t):
                return float(t)
            raise _Fail(f"expected a number, found {_q(v)}", loc)
        raise _expected(v, loc, "a number")


class _RBool(_R):
    def read(self, v, loc, o):
        if isinstance(v, bool):
            return v
        if o[1] and isinstance(v, str):
            t = _trim(v)
            if t in ("true", "false"):
                return t == "true"
            raise _Fail(f"expected a bool, found {_q(t)}", loc)
        raise _expected(v, loc, "a bool")


class _RStr(_R):
    def read(self, v, loc, o):
        if isinstance(v, str):
            return v
        if o[1]:
            if isinstance(v, bool):
                return "true" if v else "false"
            if isinstance(v, int):
                return _digits(v)
            if isinstance(v, float):
                return _ffmt(v)
            if isinstance(v, (_Big, _decimal.Decimal)):
                return _btext(v)
        raise _expected(v, loc, "a string")


def _b64(s, loc):
    if _B64.match(s):
        b = _base64.b64decode(s)
        if _base64.b64encode(b).decode("ascii") == s:
            return b
    raise _Fail("not valid base64", loc)


class _RBytes(_R):
    def read(self, v, loc, o):
        if isinstance(v, (bytes, bytearray, memoryview)):
            return bytes(v)
        if isinstance(v, str):
            return _b64(v, loc)
        raise _expected(v, loc, "bytes or a base64 string")


class _RNone(_R):
    def read(self, v, loc, o):
        if v is None:
            return None
        raise _expected(v, loc, "null")


class _RAny(_R):
    def read(self, v, loc, o):
        return _plain(v)


def _plain(v):
    """A mapping-time value as loads_* would give it (bignums as int or Decimal, objects as dicts unless a key
    repeats)."""
    if type(v) is _Big:
        return _bignum(v.text)
    if isinstance(v, Pairs):
        items = [(k, _plain(x)) for k, x in v]
        keys = {k for k, _ in items}
        return dict(items) if len(keys) == len(items) else Pairs(items)
    if isinstance(v, list):
        return [_plain(x) for x in v]
    if isinstance(v, Element):
        return Element(v.name, dict(v.attrs), [_plain(c) for c in v.children])
    if isinstance(v, dict):
        return {k: _plain(x) for k, x in v.items()}
    return v


class _ROpt(_R):
    def __init__(self, inner):
        self.inner = inner

    def read(self, v, loc, o):
        if v is None or (o[1] and isinstance(v, str) and v == ""):
            return None
        return self.inner.read(v, loc, o)

    def missing(self):
        return None

    def items(self, items, key, o):
        if not items:
            return _ABSENT
        if len(items) == 1:
            return self.read(items[0][0], items[0][1], o)
        return self.inner.items(items, key, o)

    def write(self, v, seen):
        return None if v is None else self.inner.write(v, seen)


def _sorted(v):
    try:
        return sorted(v)
    except TypeError:
        return list(v)


class _RList(_R):
    """list, variadic tuple, set and frozenset."""

    def __init__(self, inner, make):
        self.inner, self.make = inner, make

    def _all(self, pairs, o):
        out = []
        seen = set() if self.make in (set, frozenset) else None
        for i, (x, xl) in enumerate(pairs):
            try:
                r = self.inner.read(x, xl, o)
            except _Fail as e:
                raise e.index(i)
            if seen is not None:
                if r in seen:
                    raise _Fail("repeated item", xl).index(i)
                seen.add(r)
            out.append(r)
        return out if self.make is list else self.make(out)

    def read(self, v, loc, o):
        if not _is_array(v):
            raise _expected(v, loc, "an array")
        return self._all([(x, (loc, i)) for i, x in enumerate(v)], o)

    def items(self, items, key, o):
        return self._all(items, o)

    def write(self, v, seen):
        if isinstance(v, (list, tuple, set, frozenset)) and not isinstance(v, Pairs):
            _enter(v, seen)
            try:
                src = _sorted(v) if isinstance(v, (set, frozenset)) else v
                return [self.inner.write(x, seen) for x in src]
            finally:
                seen.discard(id(v))
        return _w(v, seen)


def _count(want, got, loc):
    return _Fail(f"expected {want} item{'' if want == 1 else 's'}, found {got}", loc)


class _RTuple(_R):
    """A fixed-size tuple."""

    def __init__(self, types):
        self.types = types

    def _all(self, pairs, o):
        out = []
        for i, ((x, xl), t) in enumerate(zip(pairs, self.types)):
            try:
                out.append(t.read(x, xl, o))
            except _Fail as e:
                raise e.index(i)
        return tuple(out)

    def read(self, v, loc, o):
        if not _is_array(v):
            raise _expected(v, loc, "an array")
        if len(v) != len(self.types):
            raise _count(len(self.types), len(v), loc)
        return self._all([(x, (loc, i)) for i, x in enumerate(v)], o)

    def items(self, items, key, o):
        n = len(self.types)
        if not items:
            return _ABSENT
        if len(items) == n:
            return self._all(items, o)
        if len(items) == 1:
            return self.read(items[0][0], items[0][1], o)
        raise _count(n, len(items), items[-1][1])

    def write(self, v, seen):
        if isinstance(v, (list, tuple)) and not isinstance(v, Pairs) and len(v) == len(self.types):
            _enter(v, seen)
            try:
                return [t.write(x, seen) for t, x in zip(self.types, v)]
            finally:
                seen.discard(id(v))
        return _w(v, seen)


class _RDict(_R):
    def __init__(self, int_keys, inner):
        self.int_keys, self.inner = int_keys, inner

    def _key(self, k, loc):
        if not self.int_keys:
            return k
        if _INT_TEXT.match(k):
            return _int_text(k, loc)
        raise _Fail(f"expected an integer key, found {_q(k)}", loc)

    def read(self, v, loc, o):
        if isinstance(v, Element):
            return self._element(v, loc, o)
        if _blank(v, o):
            return {}
        if not _is_object(v):
            raise _expected(v, loc, "an object")
        out = {}
        for i, (k, x) in enumerate(_entries(v)):
            xl = (loc, i)
            key = self._key(k, xl)
            try:
                r = self.inner.read(x, xl, o)
            except _Fail as e:
                raise e.key(k)
            if key in out:
                raise _Fail(f"repeated key {_q(k)}", xl)
            out[key] = r
        return out

    def _element(self, el, loc, o):
        o2 = (o[0], True)
        names = [(n, (loc, n)) for n in el.attrs if not _xmlns(n)]
        seen = {n for n, _ in names}
        for i, c in enumerate(el.children):
            if isinstance(c, Element) and c.name not in seen:
                seen.add(c.name)
                names.append((c.name, (loc, i)))
        out = {}
        for n, nl in names:
            key = self._key(n, nl)
            try:
                r = self.inner.items(_with_items(el, loc, n), n, o2)
            except _Fail as e:
                raise e.key(n)
            if r is not _ABSENT:
                out[key] = r
        return out

    def write(self, v, seen):
        if isinstance(v, _Mapping):
            _enter(v, seen)
            try:
                return {_key_out(k): self.inner.write(x, seen) for k, x in v.items()}
            finally:
                seen.discard(id(v))
        return _w(v, seen)


def _label(m):
    v = m.value
    return v if isinstance(v, str) or (isinstance(v, int) and not isinstance(v, bool)) else m.name


class _REnum(_R):
    def __init__(self, cls):
        self.cls = cls
        members = list(cls)
        self.by_str = {}
        self.by_int = {}
        for m in members:
            lab = _label(m)
            (self.by_str if isinstance(lab, str) else self.by_int).setdefault(lab, m)
        self.by_name = dict(cls.__members__)
        self.names = ", ".join(str(_label(m)) for m in members)

    def read(self, v, loc, o):
        if isinstance(v, str):
            m = self.by_str.get(v)
            if m is None and o[1] and self.by_int:
                t = _trim(v)
                if _INT_TEXT.match(t):
                    m = self.by_int.get(_int_text(t, loc))
            if m is None:
                m = self.by_name.get(v)
            if m is None:
                raise _Fail(f"{_q(v)} is not one of: {self.names}", loc)
            return m
        if isinstance(v, int) and not isinstance(v, bool) and self.by_int:
            m = self.by_int.get(v)
            if m is None:
                raise _Fail(f"{_digits(v)} is not one of: {self.names}", loc)
            return m
        raise _expected(v, loc, "a string or an integer" if self.by_int else "a string")

    def write(self, v, seen):
        return _label(v) if isinstance(v, self.cls) else _w(v, seen)


class _F:
    __slots__ = ("attr", "name", "reader", "default", "init")

    def __init__(self, attr, name, reader, default, init=True):
        self.attr, self.name, self.reader, self.default, self.init = attr, name, reader, default, init


class _RClass(_R):
    """A dataclass, a NamedTuple or an annotated class (fields filled in by _fill_struct)."""

    def __init__(self, cls):
        self.cls, self.fields, self.names, self.make = cls, [], [], None

    def read(self, v, loc, o):
        names = self.names
        if isinstance(v, Element):
            if o[0]:
                _check_fields(v, loc, names)
            mode = 1
        elif _blank(v, o) or (o[1] and isinstance(v, str) and "#text" in names):
            mode = 2
        elif _is_object(v):
            ents = _entries(v)
            if o[0]:
                for i, (k, _) in enumerate(ents):
                    if k not in names:
                        raise _Fail(f"unknown field {_q(k)}", (loc, i))
            first = {}
            for i, (k, _) in enumerate(ents):
                first.setdefault(k, i)
            mode = 3
        else:
            raise _expected(v, loc, "an object")
        vals = {}
        for f in self.fields:
            try:
                if mode == 1:
                    r = f.reader.items(_with_items(v, loc, f.name), f.name, (o[0], True))
                elif mode == 2:
                    r = f.reader.read(v, loc, o) if f.name == "#text" else _ABSENT
                else:
                    i = first.get(f.name)
                    r = _ABSENT if i is None else f.reader.read(ents[i][1], (loc, i), o)
            except _Fail as e:
                raise e.key(f.name)
            if r is _ABSENT:
                if f.default:
                    continue
                r = f.reader.missing()
                if r is _ABSENT:
                    raise _Fail(f"missing field {_q(f.name, False)}", loc)
            vals[f.attr] = r
        return self.make(vals)

    def write(self, v, seen):
        if not isinstance(v, self.cls):
            return _w(v, seen)
        _enter(v, seen)
        try:
            return {f.name: f.reader.write(getattr(v, f.attr), seen) for f in self.fields}
        finally:
            seen.discard(id(v))


class _RVec2(_R):
    def __init__(self):
        self.f = _RFloat()
        self.obj = _RClass(tuple)
        self.obj.fields = [_F("x", "x", self.f, False), _F("y", "y", self.f, False)]
        self.obj.names = ["x", "y"]
        self.obj.make = lambda d: (d["x"], d["y"])

    def _two(self, pairs, o):
        out = []
        for i, (x, xl) in enumerate(pairs):
            try:
                out.append(self.f.read(x, xl, o))
            except _Fail as e:
                raise e.index(i)
        return tuple(out)

    def read(self, v, loc, o):
        if _is_array(v):
            if len(v) != 2:
                raise _count(2, len(v), loc)
            return self._two([(x, (loc, i)) for i, x in enumerate(v)], o)
        if _is_object(v) or isinstance(v, Element):
            return self.obj.read(v, loc, o)
        raise _expected(v, loc, "a vec2 ([x, y])")

    def items(self, items, key, o):
        if len(items) == 2:
            return self._two(items, o)
        if len(items) > 2:
            raise _count(2, len(items), items[-1][1])
        return self.read(items[0][0], items[0][1], o) if items else _ABSENT

    def write(self, v, seen):
        try:
            x, y = v
            return [float(x), float(y)]
        except (TypeError, ValueError):
            raise TypeError(f"a data.Vec2 value must be a pair of numbers, not {v!r}") from None


def _parse_color(s):
    if not _HEX.match(s):
        return None
    h = s[1:]
    c = tuple(int(h[i:i + 2], 16) for i in range(0, len(h), 2))
    return c if len(c) == 4 else c + (255,)


class _RColor(_R):
    def read(self, v, loc, o):
        if isinstance(v, str):
            c = _parse_color(v)
            if c is None:
                raise _Fail(f"expected {_COLOR_WHAT}, found {_q(v)}", loc)
            return c
        if _is_array(v):
            if len(v) not in (3, 4):
                raise _Fail(f"expected 3 or 4 items, found {len(v)}", loc)
            out = []
            for i, x in enumerate(v):
                xl = (loc, i)
                try:
                    n = _int_of(x, xl, o)
                    if not 0 <= n <= 255:
                        raise _Fail(f"out of range for u8: {_digits(n)[:40]}", xl)
                except _Fail as e:
                    raise e.index(i)
                out.append(n)
            return tuple(out) if len(out) == 4 else tuple(out) + (255,)
        raise _expected(v, loc, _COLOR_WHAT)

    def write(self, v, seen):
        if isinstance(v, str):
            c = _parse_color(v)
        else:
            try:
                c = tuple(v)
            except TypeError:
                c = None
            ok = c is not None and len(c) in (3, 4)
            ok = ok and all(isinstance(x, int) and not isinstance(x, bool) and 0 <= x <= 255 for x in c)
            c = (c if len(c) == 4 else c + (255,)) if ok else None
        if c is None:
            raise TypeError(f"a data.Color value must be (r, g, b[, a]) of 0-255 ints or \"#rrggbb[aa]\", not {v!r}")
        return "#%02x%02x%02x%02x" % c


class Vec2:
    """A type marker for `data.from_data` / `data.to_data`: a 2D vector read from ``[x, y]``, ``{"x": .., "y": ..}``
    (or x/y attributes or children in XML) as an ``(x, y)`` tuple of floats, and written as ``[x, y]``."""

    __slots__ = ()

    def __new__(cls, *args, **kw):
        raise TypeError("data.Vec2 is a type marker for annotations; vectors are (x, y) tuples")


class Color:
    """A type marker for `data.from_data` / `data.to_data`: a color read from ``"#rrggbbaa"``, ``"#rrggbb"``,
    ``[r, g, b]`` or ``[r, g, b, a]`` as an ``(r, g, b, a)`` tuple of 0-255 ints, and written as ``"#rrggbbaa"``."""

    __slots__ = ()

    def __new__(cls, *args, **kw):
        raise TypeError("data.Color is a type marker for annotations; colors are (r, g, b, a) tuples")


# --- plans (cached per type)

_PLANS = {}
_UNION_TYPES = tuple(t for t in (getattr(_types, "UnionType", None),) if t is not None)


def _hints(tp):
    try:
        hints = _typing.get_type_hints(tp)
    except Exception as e:
        raise TypeError(f"cannot read the annotations of {tp.__name__}: {e}") from None
    cv = _typing.ClassVar
    return {k: t for k, t in hints.items() if not (t is cv or _typing.get_origin(t) is cv)}


def _plan(tp):
    try:
        hit = _PLANS.get(tp)
    except TypeError:
        raise TypeError(f"cannot map type {tp!r}") from None
    if hit is None:
        hit = _make_plan(tp)
        _PLANS[tp] = hit
    return hit


_SIMPLE = {int: _RInt, float: _RFloat, bool: _RBool, str: _RStr, bytes: _RBytes, type(None): _RNone,
           Vec2: _RVec2, Color: _RColor}


def _make_plan(tp):
    if tp is _typing.Any or tp is object:
        return _RAny()
    if tp is None:
        tp = type(None)
    if tp in _SIMPLE:
        return _SIMPLE[tp]()
    origin, args = _typing.get_origin(tp), _typing.get_args(tp)
    if origin is _typing.Union or (_UNION_TYPES and origin in _UNION_TYPES):
        some = [a for a in args if a is not type(None)]
        if len(some) == 1 and len(some) < len(args):
            return _ROpt(_plan(some[0]))
        raise TypeError(f"cannot map type {tp!r} (only Optional unions are supported)")
    if tp in (list, tuple, set, frozenset, dict):
        origin, args = tp, ()
    if origin in (list, set, frozenset):
        return _RList(_plan(args[0]) if args else _RAny(), origin)
    if origin is tuple:
        if not args:
            return _RList(_RAny(), tuple)
        if len(args) == 2 and args[1] is Ellipsis:
            return _RList(_plan(args[0]), tuple)
        if args == ((),):
            return _RTuple([])
        return _RTuple([_plan(a) for a in args])
    if origin is dict:
        k, v = args if args else (str, object)
        if k not in (str, int):
            raise TypeError(f"cannot map type {tp!r} (map keys must be str or int)")
        return _RDict(k is int, _plan(v))
    if isinstance(tp, type) and issubclass(tp, _enum.Enum):
        return _REnum(tp)
    if _struct_kind(tp):
        r = _RClass(tp)
        _PLANS[tp] = r  # placeholder first: classes may refer to themselves
        try:
            _fill_struct(r)
        except BaseException:
            del _PLANS[tp]
            raise
        return r
    raise TypeError(f"cannot map type {tp!r}")


def _struct_kind(tp):
    if not isinstance(tp, type) or tp.__module__ == "builtins" or issubclass(tp, _enum.Enum):
        return None
    if _dc.is_dataclass(tp):
        return "dc"
    if issubclass(tp, tuple) and hasattr(tp, "_fields"):
        return "nt"
    if issubclass(tp, (list, dict, set, frozenset, bytes, str, int, float, _Mapping)):
        return None
    if tp in (Element, Comment, CData, Doctype, Instruction, Pairs):
        return None
    return "plain" if _hints(tp) else None


def _fill_struct(r):
    tp = r.cls
    kind = _struct_kind(tp)
    hints = _hints(tp)
    names = getattr(tp, "__data_names__", {}) if kind != "dc" else {}
    skip = set(getattr(tp, "__data_skip__", ())) if kind != "dc" else set()
    for a in list(names) + list(skip):
        if a not in hints and not (kind == "nt" and a in tp._fields):
            raise TypeError(f"{tp.__name__} has no annotated field {a!r} (in __data_names__ or __data_skip__)")
    fields = []
    if kind == "dc":
        for f in _dc.fields(tp):
            has = f.default is not _dc.MISSING or f.default_factory is not _dc.MISSING
            if f.metadata.get("data_skip"):
                if f.init and not has:
                    raise TypeError(f"{tp.__name__}.{f.name} is skipped (data_skip) but has no default")
                continue
            name = f.metadata.get("data", f.name)
            if not isinstance(name, str):
                raise TypeError(f"{tp.__name__}.{f.name}: the \"data\" name must be a str, not {name!r}")
            fields.append(_F(f.name, name, _plan(hints.get(f.name, _typing.Any)), has, f.init))
    elif kind == "nt":
        defaults = getattr(tp, "_field_defaults", {})
        for a in tp._fields:
            if a in skip:
                if a not in defaults:
                    raise TypeError(f"{tp.__name__}.{a} is skipped (__data_skip__) but has no default")
                continue
            fields.append(_F(a, names.get(a, a), _plan(hints.get(a, _typing.Any)), a in defaults))
    else:
        for a, t in hints.items():
            if a in skip:
                continue
            fields.append(_F(a, names.get(a, a), _plan(t), hasattr(tp, a)))
    seen = set()
    for f in fields:
        if not isinstance(f.name, str):
            raise TypeError(f"{tp.__name__}.{f.attr}: the data name must be a str, not {f.name!r}")
        if f.name in seen:
            raise TypeError(f"{tp.__name__}: two fields are named {f.name!r} in data")
        seen.add(f.name)
    r.fields, r.names = fields, [f.name for f in fields]
    if kind == "dc":
        late = [f.attr for f in fields if not f.init]

        def make(vals, tp=tp, late=late):
            kw = {a: v for a, v in vals.items() if a not in late}
            obj = tp(**kw)
            for a in late:
                if a in vals:
                    object.__setattr__(obj, a, vals[a])
            return obj
    elif kind == "nt":
        def make(vals, tp=tp):
            return tp(**vals)
    else:
        def make(vals, tp=tp):
            obj = tp.__new__(tp)
            for a, v in vals.items():
                setattr(obj, a, v)
            return obj
    r.make = make


# --- writing (runtime types)

def _enter(v, seen):
    if id(v) in seen:
        raise ValueError("cannot write a value that contains itself")
    seen.add(id(v))


def _key_out(k):
    if isinstance(k, str):
        return k
    if isinstance(k, int) and not isinstance(k, bool):
        return _digits(k)
    raise TypeError(f"a map key must be a str or an int, not {type(k).__name__}")


def _w(v, seen):
    if v is None or isinstance(v, (bool, int, float, str, bytes, _decimal.Decimal)):
        return v
    if isinstance(v, (bytearray, memoryview)):
        return bytes(v)
    if isinstance(v, _enum.Enum):
        return _label(v)
    if isinstance(v, (Element, _Leaf, Instruction)):
        return v
    if isinstance(v, Pairs):
        _enter(v, seen)
        try:
            return Pairs((_key_out(k), _w(x, seen)) for k, x in v)
        finally:
            seen.discard(id(v))
    if isinstance(v, _Mapping):
        _enter(v, seen)
        try:
            return {_key_out(k): _w(x, seen) for k, x in v.items()}
        finally:
            seen.discard(id(v))
    if _struct_kind(type(v)):
        return _plan(type(v)).write(v, seen)
    if isinstance(v, (list, tuple, set, frozenset)):
        _enter(v, seen)
        try:
            src = _sorted(v) if isinstance(v, (set, frozenset)) else v
            return [_w(x, seen) for x in src]
        finally:
            seen.discard(id(v))
    raise TypeError(f"cannot write a {type(v).__name__} as data")


# --- XML from plain values (as the library's to_element)

def _ptext(v):
    if v is None:
        return None
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return _digits(v)
    if isinstance(v, float):
        return _ffmt(v)
    if isinstance(v, _decimal.Decimal):
        return _bignum_text(v)
    if isinstance(v, str):
        return v
    if isinstance(v, bytes):
        return _base64.b64encode(v).decode("ascii")
    raise DataError("an attribute or #text must be a plain value, not an array or object")


def _el(name, v):
    attrs, children = {}, []
    if _is_object(v):
        for k, x in _entries(v):
            if _is_object(x):
                children.append(_el(k, x))
            elif _is_array(x):
                for item in x:
                    if _is_array(item):
                        raise DataError(f"{_q(k)}: an array in an array cannot be written as elements")
                    children.append(_el(k, item))
            elif k == "#text":
                t = _ptext(x)
                if t:
                    children.append(t)
            else:
                t = _ptext(x)
                if t is not None:
                    if k in attrs:
                        raise DataError(f"duplicate attribute {_q(k)}")
                    attrs[k] = t
    elif isinstance(v, (Element, _Leaf, Instruction)):
        raise DataError("from_plain takes plain values, not XML nodes")
    else:
        t = _ptext(v)
        if t:
            children.append(t)
    return Element(name, attrs, children)


# --- the public calls

def _map_opts(kw):
    lenient, strict = kw.pop("lenient", False), kw.pop("strict", False)
    for n, v in (("lenient", lenient), ("strict", strict)):
        if not isinstance(v, bool):
            raise TypeError(f"{n} must be True or False, not {v!r}")
    uf, ft = kw.pop("unknown_fields", None), kw.pop("from_text", None)
    if lenient and ft is not None:
        raise TypeError("pass lenient=True or from_text=, not both")
    if strict and uf is not None:
        raise TypeError("pass strict=True or unknown_fields=, not both")
    if ft is not None and not isinstance(ft, bool):
        raise TypeError(f"from_text must be True or False, not {ft!r}")
    if uf is not None and uf not in ("ignore", "error"):
        raise ValueError(f"unknown_fields must be 'ignore' or 'error', not {uf!r}")
    return (strict or uf == "error", lenient or bool(ft))


def _run(plan, src, o):
    node = src.root if isinstance(src, Document) else src if isinstance(src, Node) else None
    if node is not None:
        v = _decode(_write(node._h, node.id, 3, _raw(), guess=4096), True, _Big)
    else:
        v = src
    try:
        return plan.read(v, None, o)
    except _Fail as e:
        p = _pos_of(node, e.loc) if node is not None else Pos(0, 0, 0)
        raise DataError(e.msg, p.line, p.column, p.offset, e.path) from None


def from_data(cls, src, *, unknown_fields=None, from_text=None, lenient=False, strict=False):
    """Reads `src` (a `data.Node`, a `data.Document`, a `data.Element` or plain objects) as a `cls`: int, float,
    bool, str, bytes, None, Any, Optional, list, tuple, set, frozenset, dict (str or int keys), Enum, dataclasses,
    NamedTuples, annotated classes and the markers `data.Vec2` and `data.Color`, nested in any way. Errors raise
    `data.DataError` with the line and column (for Nodes and Documents) and the field path.
    ``unknown_fields="error"`` (or ``strict=True``) refuses fields the class doesn't have; ``from_text=True`` (or
    ``lenient=True``) reads numbers and bools from strings and strings from numbers and bools."""
    o = _map_opts(dict(unknown_fields=unknown_fields, from_text=from_text, lenient=lenient, strict=strict))
    return _run(_plan(cls), src, o)


def to_data(obj, type=None):
    """`obj` as plain objects (dicts, lists, scalars), ready for the dumps_* calls. Dataclasses, NamedTuples and
    annotated classes become dicts by their fields (renames and skips applied), enums their value (or name), sets
    sorted lists. `type` is only needed where `obj` itself is a marker such as `data.Color` (or holds them, as in
    ``list[data.Color]``); fields of classes go by their annotations."""
    seen = set()
    return _w(obj, seen) if type is None else _plan(type).write(obj, seen)


def _split(options, force_text=False):
    o = _map_opts(options)
    return (o[0], True) if force_text else o


def from_json(cls, text, **options):
    """Reads JSON text as a `cls` (see `data.from_data`); takes the mapping keywords and the reading options of
    `data.loads_json`."""
    o, plan = _split(options), _plan(cls)
    with Document.parse(text, "json", **options) as doc:
        return _run(plan, doc, o)


def to_json(obj, type=None, **options):
    """`data.to_data` written as JSON text; takes the options of `data.dumps_json`."""
    return dumps_json(to_data(obj, type), **options)


def from_binary(cls, data, **options):
    """Reads brightkiln's binary form as a `cls` (see `data.from_data`); takes the mapping keywords and the reading
    options of `data.loads_binary`."""
    o, plan = _split(options), _plan(cls)
    with Document.parse(data, "binary", **options) as doc:
        return _run(plan, doc, o)


def to_binary(obj, type=None, **options):
    """`data.to_data` written in brightkiln's binary form (bytes); takes the options of `data.dumps_binary`."""
    return dumps_binary(to_data(obj, type), **options)


def from_xml(cls, text, **options):
    """Reads an XML document's root element as a `cls`, in place: a field is the attribute of its name or every
    child element of its name (a child with only text is read as its text), ``"#text"`` is the element's own text,
    and values are read from text. Takes the mapping keywords and the reading options of `data.loads_xml`."""
    o, plan = _split(options), _plan(cls)
    with Document.parse(text, "xml", **options) as doc:
        root = next(n for n in doc.root if n.kind == "element")
        return _run(plan, root, o)


def to_xml(obj, root_name, type=None, **options):
    """`data.to_data` written as one XML element named `root_name`: plain values become attributes, objects child
    elements, lists repeated children, a ``"#text"`` field the text; None is left out. Takes the options of
    `data.dumps_xml`."""
    v = to_data(obj, type)
    if _is_array(v):
        raise DataError("an array cannot be written as one element (wrap it in a struct)")
    el = _el(root_name, v)
    try:
        return dumps_xml(el, **options)
    except DataError as e:  # a byte offset here is only where the value crossed into the library
        raise DataError(e.message, path=e.path) from None


def from_csv(cls, text, **options):
    """Reads CSV as a `cls` (usually ``list[Row]``, with ``header=True``), values read from text. Takes the mapping
    keywords and the reading options of `data.loads_csv`."""
    o, plan = _split(options, True), _plan(cls)
    with Document.parse(text, "csv", **options) as doc:
        return _run(plan, doc, o)


def to_csv(obj, type=None, **options):
    """`data.to_data` written as CSV (a list of rows); takes the options of `data.dumps_csv`."""
    return dumps_csv(to_data(obj, type), **options)
