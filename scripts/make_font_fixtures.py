"""Writes the small fonts the font reader's tests use, into tests/assets/fonts/ (fontTools, test-only).

Run with `python3 -I scripts/make_font_fixtures.py` from the repository root. The fonts are committed; run this
again only to change them.
"""

import os
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTCollection, newTable
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable
from fontTools.ttLib.tables._g_l_y_f import Glyph, GlyphComponent

OUT = os.path.join("tests", "assets", "fonts")
NAMES = [".notdef", "A", "B", "C", "D", "E"]


def square(pen, x0, y0, x1, y1):
    pen.moveTo((x0, y0))
    pen.lineTo((x0, y1))
    pen.lineTo((x1, y1))
    pen.lineTo((x1, y0))
    pen.closePath()


def simple_glyphs():
    glyphs = {}
    for i, name in enumerate(NAMES):
        pen = TTGlyphPen(None)
        square(pen, 50, 0, 150 + i * 50, 300 + i * 100)
        glyphs[name] = pen.glyph()
    return glyphs


def base_font(names=NAMES, glyphs=None, family="Fixture"):
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(list(names))
    fb.setupCharacterMap({})
    fb.setupGlyf(glyphs if glyphs is not None else simple_glyphs())
    fb.setupHorizontalMetrics({n: (500 + i * 10, 50) for i, n in enumerate(names)})
    fb.setupHorizontalHeader(ascent=800, descent=-200, lineGap=90)
    fb.setupNameTable({"familyName": family, "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=750, sTypoDescender=-250, sTypoLineGap=10, usWinAscent=900, usWinDescent=300)
    fb.setupPost()
    return fb


def subtable(fmt, platform, encoding, mapping, language=0):
    s = CmapSubtable.newSubtable(fmt)
    s.platformID, s.platEncID, s.language = platform, encoding, language
    s.cmap = dict(mapping)
    return s


def with_cmap(fb, subtables):
    cmap = newTable("cmap")
    cmap.tableVersion = 0
    cmap.tables = subtables
    fb.font["cmap"] = cmap
    return fb


def save(fb_or_font, name):
    font = getattr(fb_or_font, "font", fb_or_font)
    font.save(os.path.join(OUT, name))


def cmap_fonts():
    # Format 0 on Mac Roman: code 0x80 is Ä.
    save(with_cmap(base_font(), [subtable(0, 1, 0, {0x41: "A", 0x80: "B"})]), "cmap0.ttf")
    # Format 4 (BMP), with a gap and a far character.
    m4 = {0x41: "A", 0x42: "B", 0x44: "D", 0x4E00: "E", 0xFFEE: "C"}
    save(with_cmap(base_font(), [subtable(4, 3, 1, m4)]), "cmap4.ttf")
    # Format 6 on platform 0.
    save(with_cmap(base_font(), [subtable(6, 0, 3, {0x41: "A", 0x42: "B", 0x43: "C"})]), "cmap6.ttf")
    # Format 12 (full repertoire) listed after a format 4: the format 12 one is used.
    f4 = subtable(4, 3, 1, {0x41: "B"})
    f12 = subtable(12, 3, 10, {0x41: "A", 0x1F600: "E", 0x1F601: "D"})
    save(with_cmap(base_font(), [f4, f12]), "cmap12.ttf")
    # Format 13 (many to one) on platform 0 encoding 6.
    s13 = subtable(13, 0, 6, {c: "C" for c in range(0x100, 0x200)})
    save(with_cmap(base_font(), [s13]), "cmap13.ttf")
    # Windows symbol: U+F041 is A, so 'A' finds it at U+F000 more.
    save(with_cmap(base_font(), [subtable(4, 3, 0, {0xF041: "A", 0x42: "B"})]), "cmap_symbol.ttf")
    # Format 14: U+82A6 U+E0100 has its own glyph (D); U+82A6 U+E0101 is the default; plus the usual glyph (C).
    s14 = CmapSubtable.newSubtable(14)
    s14.platformID, s14.platEncID, s14.language = 0, 5, 0xFF
    s14.cmap = {}
    s14.uvsDict = {0xE0100: [(0x82A6, "D")], 0xE0101: [(0x82A6, None)]}
    save(with_cmap(base_font(), [subtable(4, 3, 1, {0x82A6: "C"}), s14]), "cmap14.ttf")


def component(name, x=0, y=0, flags=0, transform=None, anchor=None):
    c = GlyphComponent()
    c.glyphName = name
    c.flags = flags
    if anchor is not None:
        c.firstPt, c.secondPt = anchor
    else:
        c.x, c.y = x, y
    if transform is not None:
        c.transform = transform
    return c


def composite(components):
    g = Glyph()
    g.numberOfContours = -1
    g.components = components
    return g


def composite_font():
    names = [".notdef", "base", "curvy", "offset", "half", "xy", "rotate", "scaled_offset", "anchor", "nested",
             "alloff", "lastonstart"]
    glyphs = {}
    pen = TTGlyphPen(None)
    square(pen, 0, 0, 100, 100)
    glyphs[".notdef"] = pen.glyph()
    pen = TTGlyphPen(None)
    square(pen, 10, 20, 210, 330)
    glyphs["base"] = pen.glyph()
    # Quadratic contour with runs of off-curve points (implied on-curve points between them).
    pen = TTGlyphPen(None)
    pen.moveTo((0, 0))
    pen.qCurveTo((100, 301), (301, 301), (401, 0))
    pen.qCurveTo((201, -101), (0, 0))
    pen.closePath()
    glyphs["curvy"] = pen.glyph()
    glyphs["offset"] = composite([component("base", 37, -11), component("curvy", 500, 3)])
    glyphs["half"] = composite([component("curvy", 7, 9, transform=[[0.5, 0], [0, 0.5]])])
    glyphs["xy"] = composite([component("curvy", -3, 5, transform=[[0.75, 0], [0, -1.25]])])
    glyphs["rotate"] = composite([component("curvy", 11, 13, transform=[[0.6, 0.8], [-0.8, 0.6]])])
    glyphs["scaled_offset"] = composite([component("curvy", 100, 50, flags=0x800, transform=[[0.5, 0.25], [0, 0.7]])])
    glyphs["anchor"] = composite([component("base"), component("curvy", anchor=(2, 0))])
    glyphs["nested"] = composite([component("offset", 5, 5), component("rotate", -40, 60)])
    # A contour of off-curve points only, and one whose first point is off and last on.
    for n in ("alloff", "lastonstart"):
        g = Glyph()
        g.numberOfContours = 0
        glyphs[n] = g
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(names)
    fb.setupCharacterMap({0x61 + i: n for i, n in enumerate(names[1:])})
    fb.setupGlyf(glyphs)
    glyf = fb.font["glyf"]
    from fontTools.ttLib.tables._g_l_y_f import GlyphCoordinates

    def raw(name, pts, on):
        g = glyf[name]
        g.numberOfContours = 1
        g.coordinates = GlyphCoordinates(pts)
        g.flags = bytearray(1 if o else 0 for o in on)
        g.endPtsOfContours = [len(pts) - 1]
        g.program = __import__("fontTools.ttLib.tables.ttProgram", fromlist=["Program"]).Program()
        g.program.fromBytecode(b"")
        g.recalcBounds(glyf)

    raw("alloff", [(640, 128), (256, 64), (640, 64), (128, 128)], [0, 0, 0, 0])
    raw("lastonstart", [(640, 128), (256, 64), (640, 64), (128, 128)], [0, 1, 0, 1])
    fb.setupHorizontalMetrics({n: (600, 0) for n in names})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": "Composite", "styleName": "Regular"})
    fb.setupOS2()
    fb.setupPost()
    return fb


def metrics_font():
    fb = base_font(family="Typo")
    os2 = fb.font["OS/2"]
    os2.version = 4
    os2.fsSelection |= 0x80 | 0x01  # USE_TYPO_METRICS, italic
    fb.font["head"].macStyle |= 2
    os2.usWeightClass = 700
    os2.usWidthClass = 3
    os2.sxHeight, os2.sCapHeight = 480, 690
    os2.yStrikeoutSize, os2.yStrikeoutPosition = 44, 280
    post = fb.font["post"]
    post.italicAngle = -12.5
    post.underlinePosition, post.underlineThickness = -120, 50
    post.isFixedPitch = 1
    name = fb.font["name"]
    name.setName("Typo Mac", 1, 1, 0, 0)  # Mac Roman, ranked last
    name.setName("Café ™", 4, 1, 0, 0)  # only a Mac name for the full name
    name.setName("Typo Fam", 16, 3, 1, 0x0409)
    name.setName("Typo Fam FR", 16, 3, 1, 0x040C)
    return fb


def main():
    os.makedirs(OUT, exist_ok=True)
    cmap_fonts()
    save(composite_font(), "composite.ttf")
    save(metrics_font(), "metrics.ttf")
    from fontTools.ttLib import TTFont

    coll = TTCollection()
    coll.fonts = [TTFont(os.path.join(OUT, "cmap4.ttf")), TTFont(os.path.join(OUT, "composite.ttf"))]
    coll.save(os.path.join(OUT, "pair.ttc"))
    print("wrote", sorted(os.listdir(OUT)), file=sys.stderr)


if __name__ == "__main__":
    main()
