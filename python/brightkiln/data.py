"""Data formats: JSON, XML, CSV and brightkiln's own binary form, read and written as plain Python objects, as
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
import ctypes
import decimal as _decimal
import os as _os
import re as _re
import struct as _struct
from collections import namedtuple as _namedtuple
from collections.abc import Mapping as _Mapping
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_int64, c_size_t, c_uint8, c_uint32, c_uint64
from ctypes import c_void_p

from . import BrightkilnError, _L, _last_error

_INVALID, _DECODE, _IO = -4, -5, -9
_ERR_NAMES = {-1: "null handle", -2: "internal panic", -4: "invalid argument", -5: "decode error",
              -7: "not a live handle", -9: "file error"}
_FORMATS = {"json": 0, "xml": 1, "csv": 2, "binary": 3}
_EXTENSIONS = {".json": "json", ".xml": "xml", ".csv": "csv"}
_KINDS = ("null", "bool", "int", "float", "bignum", "string", "bytes", "array", "object", "element", "comment",
          "cdata", "instruction", "doctype")
_EVENTS = (None, "start_object", "end_object", "start_array", "end_array", "key", "null", "bool", "int", "float",
           "bignum", "string", "bytes", "start_element", "end_element", "comment", "cdata", "instruction",
           "doctype", "field", "end_row")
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
for _n, _a in _sig.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a
for _n in ("bk_data_doc_live_handles", "bk_data_reader_live_handles", "bk_data_writer_live_handles"):
    getattr(_L, _n).restype, getattr(_L, _n).argtypes = c_size_t, []
del _n, _a, _fn


# ------------------------------------------------------------------ errors

class DataError(ValueError):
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
    try:
        p = _os.fspath(p)
    except TypeError:
        raise TypeError(f"path must be a str or path-like, not {type(p).__name__}") from None
    return p.encode("utf-8") if isinstance(p, str) else p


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
        raise ValueError(f"unknown data format {f!r} (json, xml, csv or binary)") from None


def _format_for(path, format):
    if format is not None:
        return _format(format)
    ext = _os.path.splitext(_os.fspath(path))[1].lower()
    if ext not in _EXTENSIONS:
        raise ValueError(f"cannot tell the format of {_os.fspath(path)!r} from its name: pass format=")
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
    """An XML element: `name`, `attrs` (a dict of attribute names to string values, in order) and `children` (a
    list of strings, elements, comments, CDATA sections and instructions)."""

    __slots__ = ("name", "attrs", "children")

    def __init__(self, name, attrs=None, children=None):
        self.name = name
        self.attrs = {} if attrs is None else attrs
        self.children = [] if children is None else children

    def __eq__(self, o):
        return type(o) is Element and (self.name, self.attrs, self.children) == (o.name, o.attrs, o.children)

    def __repr__(self):
        return f"Element({self.name!r}, {self.attrs!r}, {self.children!r})"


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


def _decode(b, pairs=False):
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
                v = _bignum(b[pos:pos + n].decode("ascii"))
                pos += n
            elif t == 0x0C:
                name, pos = _sref(b, pos, table)
                count, pos = _varint(b, pos)
                attrs = {}
                for _ in range(count):
                    an, pos = _sref(b, pos, table)
                    n, pos = _varint(b, pos)
                    attrs[an] = b[pos:pos + n].decode("utf-8")
                    pos += n
                e = Element(name, attrs)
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
                out.append(0x0C)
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

def _parse(fmt, data, opts):
    h = c_void_p()
    _check(_L.bk_data_parse(fmt, data, len(data), ctypes.byref(opts), ctypes.byref(h)))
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


def _to_python(h, node, pairs):
    return _decode(_write(h, node, 3, _raw(), guess=4096), pairs)


def _from_python(obj):
    return _parse(3, _encode(obj), _raw())


def _text_out(fmt, b):
    return b if fmt == 3 else b.decode("utf-8")


# ------------------------------------------------------------------ plain objects

def _loads(fmt, src, kw):
    pairs = kw.pop("pairs", False)
    if not isinstance(pairs, bool):
        raise TypeError(f"pairs must be True or False, not {pairs!r}")
    opts = _options(kw, _READ_KEYS)
    if opts.duplicates == 1 and not pairs:
        raise ValueError("duplicates='keep' needs pairs=True (a dict cannot hold a key twice)")
    data = _input(src)
    h = _parse(fmt, data, opts)
    try:
        return _to_python(h, _root(h), pairs)
    finally:
        _free(h)


def _many(fmt, obj, kw):
    if not isinstance(obj, (list, tuple)):
        raise TypeError(f"writing several values needs a list of them, not {type(obj).__name__}")
    w = Writer(("json", "xml", "csv", "binary")[fmt], lines=fmt == 0, multiple=fmt == 3, **kw)
    try:
        for v in obj:
            w.value(v)
        return w.finish()
    finally:
        w.close()


def _dumps(fmt, obj, kw, many=False):
    if many:
        return _many(fmt, obj, kw)
    opts = _options(kw, _WRITE_KEYS)
    h = _from_python(obj)
    try:
        return _text_out(fmt, _write(h, _root(h), fmt, opts, guess=1024))
    finally:
        _free(h)


def loads_json(text, **options):
    """Reads JSON (a str or UTF-8 bytes) into plain objects. ``multiple=True`` reads JSON Lines (one value per
    line, returned as a list). Reading options: max_depth, max_string, max_nodes, max_input, duplicates,
    multiple, and pairs (objects as `data.Pairs`)."""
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
    """Reads a file into plain objects. `format` ("json", "xml", "csv" or "binary") may be left out for .json,
    .xml and .csv files. Takes the reading options of the matching loads_* call."""
    fmt = _format_for(path, format)
    pairs = options.pop("pairs", False)
    with Document.load(path, ("json", "xml", "csv", "binary")[fmt], **options) as doc:
        return doc.to_python(pairs=pairs)


def save(obj, path, format=None, **options):
    """Writes plain objects to a file (replacing it). `format` as for `data.load`; the writing options of the
    matching dumps_* call."""
    fmt = _format_for(path, format)
    with Document(obj) as doc:
        doc.save(path, ("json", "xml", "csv", "binary")[fmt], **options)


# ------------------------------------------------------------------ documents

Pos = _namedtuple("Pos", "line column offset")
Pos.__doc__ = """Where a node or event came from: `line` and `column` (1-based, in characters; line 0 when made in
code or read from the binary form without positions) and the byte `offset`."""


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
    def parse(cls, src, format, **options):
        """Reads `src` (str or bytes) in `format` ("json", "xml", "csv" or "binary") with the reading options of
        the matching loads_* call."""
        return cls._own(_parse(_format(format), _input(src), _options(options, _READ_KEYS)))

    @classmethod
    def load(cls, path, format=None, **options):
        """Reads a file (`format` may be left out for .json, .xml and .csv); a missing file raises OSError."""
        fmt = _format_for(path, format)
        p = _path(path)
        opts = _options(options, _READ_KEYS)
        h = c_void_p()
        _check(_L.bk_data_load(fmt, p, len(p), ctypes.byref(opts), ctypes.byref(h)))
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
        """The root `data.Node` (an array of top-level nodes for XML, an array of rows for CSV)."""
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
        return _text_out(_format(format), _write(self._handle, n, _format(format), _options(options, _WRITE_KEYS)))

    def save(self, path, format=None, node=None, **options):
        """Writes the document (or the subtree at `node`) to a file, replacing it; `format` as for
        `Document.load`."""
        fmt = _format_for(path, format)
        n = _root(self._handle) if node is None else self._mine(node)
        p = _path(path)
        opts = _options(options, _WRITE_KEYS)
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

    def set_attr(self, name, value):
        """Sets an element's attribute (an existing one keeps its place)."""
        nb, vb = _text_arg(name, "name"), _text_arg(value, "value")
        _check(_L.bk_data_element_set_attr(self._h, self.id, nb, len(nb), vb, len(vb)))

    def remove_attr(self, name):
        """Removes an element's attribute; returns whether it was there."""
        b = _text_arg(name, "name")
        return bool(_check(_L.bk_data_element_remove_attr(self._h, self.id, b, len(b))))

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
"start_element" (name, attrs: a list of (name, value) pairs), "end_element", "comment", "cdata", "doctype" (value:
the text), "instruction" (name: the target, value: the data), and for CSV read as events "field" (value: the raw
text, quoted: whether it was quoted) and "end_row". `pos` is a `data.Pos` (end events of objects have none)."""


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
        opts = _options(options, _READ_KEYS)
        h = c_void_p()
        _check(_L.bk_data_reader_new(fmt, ctypes.byref(opts), ctypes.byref(h)))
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
        """A Reader over a file (closed with the reader); `format` may be left out for .json, .xml and .csv."""
        fmt = ("json", "xml", "csv", "binary")[_format_for(path, format)]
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
        if k in ("start_object", "end_object", "start_array", "end_array", "end_element", "end_row", "null"):
            return Event(k, pos=pos)
        if k == "bool":
            return Event(k, bool(ev.b), pos=pos)
        if k == "int":
            return Event(k, ev.i, pos=pos)
        if k == "float":
            return Event(k, ev.f, pos=pos)
        if k == "start_element":
            name = self._text(_L.bk_data_reader_name).decode("utf-8")
            attrs = [(self._text(_L.bk_data_reader_attr_name, i).decode("utf-8"),
                      self._text(_L.bk_data_reader_attr_value, i).decode("utf-8")) for i in range(ev.attr_count)]
            return Event(k, name=name, attrs=attrs, pos=pos)
        raw = self._text(_L.bk_data_reader_text)
        if k == "bytes":
            return Event(k, raw, pos=pos)
        if k == "bignum":
            return Event(k, _bignum(raw.decode("ascii")), pos=pos)
        if k == "instruction":
            return Event(k, raw.decode("utf-8"), self._text(_L.bk_data_reader_name).decode("utf-8"), pos=pos)
        return Event(k, raw.decode("utf-8"), quoted=bool(ev.b) if k == "field" else False, pos=pos)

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
