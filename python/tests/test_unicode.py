"""Unicode text from Python (0.35): every case of Unicode 17.0's GraphemeBreakTest, WordBreakTest and LineBreakTest
through `brightkiln.unicode` (as the Rust tests run them), str indices, widths, properties and bad values."""
import gzip
import os

import pytest

from brightkiln import unicode

HERE = os.path.dirname(os.path.abspath(__file__))
UCD = os.path.join(HERE, "..", "..", "tests", "assets", "unicode")


def cases(name):
    """Each case of a UCD break test file as its text and the str indices marked ``÷``."""
    with gzip.open(os.path.join(UCD, name + ".gz"), "rt", encoding="utf-8") as f:
        text = f.read()
    assert text.startswith(f"# {name[:-4]}-17.0.0.txt")
    for line in text.splitlines():
        body = line.split("#", 1)[0].strip()
        if not body:
            continue
        s, breaks = [], []
        for tok in body.split():
            if tok == "÷":
                breaks.append(len(s))
            elif tok != "×":
                s.append(chr(int(tok, 16)))
        yield "".join(s), breaks


def test_grapheme_break_test():
    n = 0
    for s, want in cases("GraphemeBreakTest.txt"):
        assert unicode.grapheme_boundaries(s) == want, s
        assert "".join(unicode.graphemes(s)) == s
        n += 1
    assert n == 766


def test_word_break_test():
    n = 0
    for s, want in cases("WordBreakTest.txt"):
        words = unicode.words(s)
        at = [0]
        for w, _ in words:
            at.append(at[-1] + len(w))
        assert at == want, s
        for i in range(len(s) + 1):
            nxt = min((b for b in want if b > i), default=len(s))
            assert unicode.next_word_boundary(s, i) == nxt, (s, i)
        n += 1
    assert n == 1944


def test_line_break_test():
    n = 0
    for s, want in cases("LineBreakTest.txt"):
        got = [i for i, _ in unicode.line_breaks(s)]
        assert got == [b for b in want if b != 0], s
        n += 1
    assert n == 19338


def test_indices_boundaries_and_kinds():
    s = "éx 👍🏽 🇫🇷 ok\r\nnext"
    assert unicode.graphemes(s) == ["é", "x", " ", "👍🏽", " ", "🇫🇷", " ", "o", "k", "\r\n", "n", "e", "x", "t"]
    assert unicode.grapheme_boundaries("") == [0] and unicode.graphemes("") == []
    assert unicode.next_grapheme_boundary(s, 0) == 2 and unicode.prev_grapheme_boundary(s, 2) == 0
    assert unicode.next_grapheme_boundary(s, 4) == 6  # past the emoji with its modifier
    assert unicode.next_grapheme_boundary(s, len(s)) == len(s)
    assert unicode.next_grapheme_boundary(s, -1) == len(s)  # negative indices count from the end
    words = unicode.words("don't 3.14 e.g, yes")
    assert words == [("don't", True), (" ", False), ("3.14", True), (" ", False), ("e.g", True), (",", False),
                     (" ", False), ("yes", True)]
    assert unicode.prev_word_boundary("one two", 5) == 4
    assert unicode.line_breaks("Hello, world!\nNext") == [(7, False), (14, True), (18, True)]
    assert unicode.line_breaks("") == []


def test_widths_and_properties():
    assert unicode.width("日本語") == 6
    assert unicode.width("é") == 1
    assert unicode.width("👍🏽") == 2
    assert unicode.width("±") == 1 and unicode.width("±", ambiguous_wide=True) == 2
    assert unicode.char_width("́") == 0 and unicode.char_width("中") == 2 and unicode.char_width("\t") == 0
    assert unicode.script("a") == "Latn" and unicode.script("ж") == "Cyrl" and unicode.script("1") == "Zyyy"
    assert unicode.script("́") == "Zinh"
    assert unicode.general_category("A") == "Lu" and unicode.general_category("٣") == "Nd"
    assert unicode.general_category("\U000E0080") == "Cn"
    assert unicode.east_asian_width("日") == "W" and unicode.east_asian_width("a") == "Na"
    assert unicode.east_asian_width("±") == "A" and unicode.east_asian_width("ｱ") == "H"
    assert unicode.VERSION == (17, 0, 0)


def test_bad_values():
    with pytest.raises(ValueError, match="surrogate"):
        unicode.graphemes("a\ud800b")
    with pytest.raises(ValueError, match="surrogate"):
        unicode.width("\udfff")
    with pytest.raises(ValueError):
        unicode.char_width("\ud800")
    with pytest.raises(ValueError, match="outside the text"):
        unicode.next_word_boundary("abc", 4)
    with pytest.raises(TypeError):
        unicode.script("ab")
    with pytest.raises(TypeError):
        unicode.next_word_boundary("abc", 1.5)
    with pytest.raises(TypeError):
        unicode.width(b"abc")
