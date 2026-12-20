"""Unicode text by Unicode 17.0's rules (0.35): grapheme clusters, words and line breaks (UAX #29, #14), cell widths
as terminals count them, normalization (UAX #15), case folding and finding text (0.36), and a code point's script, general category, East Asian width
and combining class. A thin layer over the C
API's ``bk_unicode_*`` (Rust's ``brightkiln::unicode``).

    from brightkiln import unicode

    unicode.graphemes("e\\u0301x 👍🏽")        # ['é', 'x', ' ', '👍🏽']
    unicode.width("日本")                     # 4 cells

Positions are `str` indices. Text holding lone surrogates cannot be encoded and raises ``ValueError``.
"""
from __future__ import annotations

import ctypes
from ctypes import POINTER, Structure, c_char_p, c_int32, c_size_t, c_uint32, c_void_p
from typing import List, Tuple

from . import _L
from .text import _check, _Index, _read_list, _utf8

__all__ = [
    "VERSION",
    "char_width",
    "combining_class",
    "east_asian_width",
    "find_all",
    "fold_case",
    "general_category",
    "grapheme_boundaries",
    "graphemes",
    "is_nfc",
    "is_nfd",
    "line_breaks",
    "next_grapheme_boundary",
    "next_word_boundary",
    "nfc",
    "nfd",
    "prev_grapheme_boundary",
    "prev_word_boundary",
    "script",
    "width",
    "words",
]


class _CSegment(Structure):
    _fields_ = [("start", c_size_t), ("end", c_size_t), ("word_like", c_uint32), ("reserved", c_uint32)]


class _CBreak(Structure):
    _fields_ = [("offset", c_size_t), ("mandatory", c_uint32), ("reserved", c_uint32)]


class _CMatch(Structure):
    _fields_ = [("start", c_size_t), ("end", c_size_t)]


_PS = POINTER(c_size_t)
_TEXT = [c_char_p, c_size_t]
for _n, _a in {
    "bk_unicode_version": [POINTER(c_uint32)] * 3,
    "bk_unicode_graphemes": _TEXT + [POINTER(c_size_t), c_size_t, _PS],
    "bk_unicode_words": _TEXT + [POINTER(_CSegment), c_size_t, _PS],
    "bk_unicode_line_breaks": _TEXT + [POINTER(_CBreak), c_size_t, _PS],
    "bk_unicode_next_grapheme": _TEXT + [c_size_t, _PS],
    "bk_unicode_prev_grapheme": _TEXT + [c_size_t, _PS],
    "bk_unicode_next_word": _TEXT + [c_size_t, _PS],
    "bk_unicode_prev_word": _TEXT + [c_size_t, _PS],
    "bk_unicode_width": _TEXT + [c_uint32, _PS],
    "bk_unicode_char_width": [c_uint32, c_uint32, POINTER(c_uint32)],
    "bk_unicode_nfc": _TEXT + [c_void_p, c_size_t, _PS],
    "bk_unicode_nfd": _TEXT + [c_void_p, c_size_t, _PS],
    "bk_unicode_fold_case": _TEXT + [c_void_p, c_size_t, _PS],
    "bk_unicode_find": _TEXT + _TEXT + [c_uint32, POINTER(_CMatch), c_size_t, _PS],
    "bk_unicode_is_nfc": _TEXT + [POINTER(c_uint32)],
    "bk_unicode_is_nfd": _TEXT + [POINTER(c_uint32)],
    "bk_unicode_combining_class": [c_uint32, POINTER(c_uint32)],
    "bk_unicode_script": [c_uint32, c_void_p, c_size_t, _PS],
    "bk_unicode_general_category": [c_uint32, c_void_p, c_size_t, _PS],
    "bk_unicode_east_asian_width": [c_uint32, c_void_p, c_size_t, _PS],
}.items():
    _fn = getattr(_L, _n)
    _fn.restype, _fn.argtypes = c_int32, _a


def _version() -> Tuple[int, int, int]:
    a, b, c = c_uint32(), c_uint32(), c_uint32()
    _check(_L.bk_unicode_version(ctypes.byref(a), ctypes.byref(b), ctypes.byref(c)))
    return (a.value, b.value, c.value)


VERSION: Tuple[int, int, int] = _version()
"""The version of the Unicode data: ``(17, 0, 0)``."""


def grapheme_boundaries(s: str) -> List[int]:
    """The grapheme cluster boundaries of `s`, from 0 to ``len(s)`` (``[0]`` for empty text)."""
    b = _utf8(s)
    ix = _Index(s)
    return [ix.char(o) for o in _read_list(_L.bk_unicode_graphemes, c_size_t, b, len(b))]


def graphemes(s: str) -> List[str]:
    """The grapheme clusters of `s` (user-perceived characters: a letter with its marks, an emoji sequence, a flag,
    CR LF)."""
    at = grapheme_boundaries(s)
    return [s[a:z] for a, z in zip(at, at[1:])]


def words(s: str) -> List[Tuple[str, bool]]:
    """The word segments of `s` in order, covering it (UAX #29), each with whether it is word-like (holds a letter
    or a number, or a connector such as ``_``; spaces, punctuation, symbols and emoji are not)."""
    b = _utf8(s)
    ix = _Index(s)
    out = []
    for w in _read_list(_L.bk_unicode_words, _CSegment, b, len(b)):
        out.append((s[ix.char(w.start):ix.char(w.end)], bool(w.word_like)))
    return out


def line_breaks(s: str) -> List[Tuple[int, bool]]:
    """Where lines may end in `s` (UAX #14): ``(index, mandatory)`` pairs, the line ending before `index`;
    mandatory after line and paragraph separators and at the end (none for empty text)."""
    b = _utf8(s)
    ix = _Index(s)
    return [(ix.char(x.offset), bool(x.mandatory)) for x in _read_list(_L.bk_unicode_line_breaks, _CBreak, b, len(b))]


def _boundary(fn: object, s: str, i: int) -> int:
    b = _utf8(s)
    ix = _Index(s)
    o = c_size_t()
    _check(fn(b, len(b), ix.byte(i), ctypes.byref(o)))  # type: ignore[operator]
    return ix.char(o.value)


def next_grapheme_boundary(s: str, i: int) -> int:
    """The first grapheme cluster boundary after index `i` (``len(s)`` at or past the last)."""
    return _boundary(_L.bk_unicode_next_grapheme, s, i)


def prev_grapheme_boundary(s: str, i: int) -> int:
    """The last grapheme cluster boundary before index `i` (0 at 0)."""
    return _boundary(_L.bk_unicode_prev_grapheme, s, i)


def next_word_boundary(s: str, i: int) -> int:
    """The first word boundary after index `i` (``len(s)`` at or past the last)."""
    return _boundary(_L.bk_unicode_next_word, s, i)


def prev_word_boundary(s: str, i: int) -> int:
    """The last word boundary before index `i` (0 at 0)."""
    return _boundary(_L.bk_unicode_prev_word, s, i)


def width(s: str, ambiguous_wide: bool = False) -> int:
    """The cells `s` takes in a terminal: each grapheme cluster 0, 1 or 2 wide (as terminals with mode 2027 count);
    East Asian ambiguous characters wide when `ambiguous_wide`."""
    b = _utf8(s)
    n = c_size_t()
    _check(_L.bk_unicode_width(b, len(b), 1 if ambiguous_wide else 0, ctypes.byref(n)))
    return n.value


def _form(fn: object, s: str) -> str:
    b = _utf8(s)
    cap = 3 * len(b)  # the most either form grows by
    buf = ctypes.create_string_buffer(cap)
    n = c_size_t()
    _check(fn(b, len(b), buf, cap, ctypes.byref(n)))  # type: ignore[operator]
    return buf.raw[:n.value].decode("utf-8")


def nfc(s: str) -> str:
    """`s` in Normalization Form C (UAX #15): letters and their marks as one character where Unicode has it, the
    rest in one order (``nfc("e\\u0301") == "\\u00e9"``). By Unicode 17.0's tables, which may know newer characters
    than ``unicodedata``'s."""
    return _form(_L.bk_unicode_nfc, s)


def nfd(s: str) -> str:
    """`s` in Normalization Form D: every letter taken apart from its marks, the marks in one order. Texts that
    differ only in how their accents were typed have the same NFD."""
    return _form(_L.bk_unicode_nfd, s)


def fold_case(s: str) -> str:
    """`s` with its case folded away (Unicode's full case folding, as `str.casefold` does it, by Unicode 17.0's
    tables): for comparing text, not for showing it. ``fold_case("Stra\u00dfe") == fold_case("STRASSE")``."""
    return _form(_L.bk_unicode_fold_case, s)


def _find_flags(match_case: bool, whole_word: bool) -> int:
    return (1 if match_case else 0) | (2 if whole_word else 0)


def find_all(s: str, query: str, *, match_case: bool = False, whole_word: bool = False) -> List[Tuple[int, int]]:
    """Where `query` is in `s`: the matches as ``(start, end)`` indices, left to right, none overlapping (none for an
    empty query). Case is ignored unless `match_case`, and how accents were typed always (``\u00e9``, or ``e`` and
    U+0301). A match starts and ends between grapheme clusters, so ``"e"`` does not find ``"\u00e9"``; with
    `whole_word` also at word boundaries (``"can"`` is not found in ``"can't"``, one word)."""
    b, q = _utf8(s), _utf8(query)
    ix = _Index(s)
    flags = _find_flags(match_case, whole_word)
    return [(ix.char(m.start), ix.char(m.end))
            for m in _read_list(_L.bk_unicode_find, _CMatch, b, len(b), q, len(q), flags)]


def _yes(fn: object, s: str) -> bool:
    b = _utf8(s)
    n = c_uint32()
    _check(fn(b, len(b), ctypes.byref(n)))  # type: ignore[operator]
    return n.value != 0


def is_nfc(s: str) -> bool:
    """Whether `s` is in Normalization Form C already."""
    return _yes(_L.bk_unicode_is_nfc, s)


def is_nfd(s: str) -> bool:
    """Whether `s` is in Normalization Form D already."""
    return _yes(_L.bk_unicode_is_nfd, s)


def _cp(c: str) -> int:
    if not isinstance(c, str) or len(c) != 1:
        raise TypeError("a character is a str of length 1")
    return ord(c)


def char_width(c: str, ambiguous_wide: bool = False) -> int:
    """The cells one character takes as ``wcwidth`` counts (0, 1 or 2; controls 0). ``ValueError`` for a
    surrogate."""
    w = c_uint32()
    _check(_L.bk_unicode_char_width(_cp(c), 1 if ambiguous_wide else 0, ctypes.byref(w)))
    return w.value


def _abbr(fn: object, c: str) -> str:
    buf = ctypes.create_string_buffer(8)
    n = c_size_t()
    _check(fn(_cp(c), buf, 8, ctypes.byref(n)))  # type: ignore[operator]
    return buf.raw[:n.value].decode("ascii")


def combining_class(c: str) -> int:
    """A character's Canonical_Combining_Class: 0 for letters, 1 to 240 for marks (230 above, 220 below)."""
    n = c_uint32()
    _check(_L.bk_unicode_combining_class(_cp(c), ctypes.byref(n)))
    return n.value


def script(c: str) -> str:
    """A character's script as its ISO 15924 code: ``"Latn"``, ``"Grek"``, ``"Zyyy"`` for Common, ``"Zinh"`` for
    Inherited, ``"Zzzz"`` for Unknown."""
    return _abbr(_L.bk_unicode_script, c)


def general_category(c: str) -> str:
    """A character's General_Category: ``"Lu"``, ``"Nd"``, ``"Zs"``, ... (``"Cn"`` for unassigned). Unicode 17.0's,
    which may differ from ``unicodedata``'s for characters newer than Python's tables."""
    return _abbr(_L.bk_unicode_general_category, c)


def east_asian_width(c: str) -> str:
    """A character's East_Asian_Width: ``"N"``, ``"A"``, ``"H"``, ``"F"``, ``"Na"`` or ``"W"``."""
    return _abbr(_L.bk_unicode_east_asian_width, c)
