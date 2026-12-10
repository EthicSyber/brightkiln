"""Writes the small fonts the font reader's tests use, into tests/assets/fonts/ (fontTools, test-only).

Run with `python3 -I scripts/make_font_fixtures.py` from the repository root. The fonts are committed; run this
again only to change them. `python3 -I scripts/make_font_fixtures.py bk_sans` writes only fontTools' reading of the
built-in font (`bk_sans.fonttools.txt`, 0.35 piece 5), which `fontgen`'s tests compare with what fontgen meant to build.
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


# CFF fixtures (0.35, 1b). Charstrings are encoded here, byte by byte, so that every operator the reader runs can be
# written (fontTools' compiler checks operands, and knows no `seac`).

T2_OPS = {
    "hstem": [1], "vstem": [3], "vmoveto": [4], "rlineto": [5], "hlineto": [6], "vlineto": [7], "rrcurveto": [8],
    "callsubr": [10], "return": [11], "endchar": [14], "hstemhm": [18], "hintmask": [19], "cntrmask": [20],
    "rmoveto": [21], "hmoveto": [22], "vstemhm": [23], "rcurveline": [24], "rlinecurve": [25], "vvcurveto": [26],
    "hhcurveto": [27], "callgsubr": [29], "vhcurveto": [30], "hvcurveto": [31], "dotsection": [12, 0],
    "seac": [12, 6], "div": [12, 12], "callothersubr": [12, 16], "pop": [12, 17], "hflex": [12, 34],
    "flex": [12, 35], "hflex1": [12, 36], "flex1": [12, 37],
}


def t2_number(v):
    if isinstance(v, float) and v != int(v):
        return bytes([255]) + int(round(v * 65536)).to_bytes(4, "big", signed=True)
    v = int(v)
    if -107 <= v <= 107:
        return bytes([v + 139])
    if 108 <= v <= 1131:
        return bytes([(v - 108 >> 8) + 247, (v - 108) & 0xFF])
    if -1131 <= v <= -108:
        return bytes([(-v - 108 >> 8) + 251, (-v - 108) & 0xFF])
    return bytes([28]) + v.to_bytes(2, "big", signed=True)


def t2_encode(program):
    """Bytes of a program: numbers, operator names, `bytes` (written as they are: masks, unknown operators)."""
    out = bytearray()
    for item in program:
        if isinstance(item, (bytes, bytearray)):
            out += item
        elif isinstance(item, str):
            out += bytes(T2_OPS[item])
        else:
            out += t2_number(item)
    return bytes(out)


def bias(count):
    return 107 if count < 1240 else 1131 if count < 33900 else 32768


def commands(program):
    """A program split into commands (operands and their operator)."""
    out, cur = [], []
    for item in program:
        cur.append(item)
        if isinstance(item, str):
            out.append(tuple(cur))
            cur = []
    if cur:
        out.append(tuple(cur))
    return out


def subroutinize(programs, sizes, min_count, call, pool, most):
    """Moves runs of 2 to `max(sizes)` commands found in at least `min_count` programs into subroutines (appended to
    `pool`, called with `call`), longest and most used first; the programs are rewritten in place."""
    counts = {}
    for prog in programs:
        seen = set()
        for n in sizes:
            for i in range(len(prog) - n + 1):
                run = tuple(prog[i:i + n])
                if any(c[-1] == "endchar" for c in run[:-1]) or run in seen:
                    continue
                seen.add(run)
                counts[run] = counts.get(run, 0) + 1
    def size(run):
        return sum(3 if cmd[0] == "CALL" else len(t2_encode(list(cmd))) for cmd in run)

    chosen = [r for r, c in counts.items() if c >= min_count and size(r) > 4]
    chosen.sort(key=lambda r: (-counts[r] * size(r), repr(r)))
    chosen = sorted(chosen[:most], key=lambda r: (-len(r), -counts[r], repr(r)))
    first = len(pool)
    index = {r: first + i for i, r in enumerate(chosen)}
    pool.extend([list(r) for r in chosen])
    for p, prog in enumerate(programs):
        out, i = [], 0
        while i < len(prog):
            for n in sorted(sizes, reverse=True):
                run = tuple(prog[i:i + n])
                if len(run) == n and run in index:
                    out.append(("CALL", call, index[run]))
                    i += n
                    break
            else:
                out.append(prog[i])
                i += 1
        programs[p] = out
    return len(chosen)


def prune(programs, gpool, lpool):
    """Drops subroutines nothing calls, renumbering the calls."""
    used = {"callgsubr": set(), "callsubr": set()}
    pools = {"callgsubr": gpool, "callsubr": lpool}
    todo = list(programs)
    while todo:
        for cmd in todo.pop():
            if cmd[0] == "CALL" and cmd[2] not in used[cmd[1]]:
                used[cmd[1]].add(cmd[2])
                todo.append(pools[cmd[1]][cmd[2]])
    new = {op: {old: i for i, old in enumerate(sorted(used[op]))} for op in used}

    def renum(prog):
        return [("CALL", c[1], new[c[1]][c[2]]) if c[0] == "CALL" else c for c in prog]

    programs[:] = [renum(p) for p in programs]
    return ([renum(gpool[i]) for i in sorted(used["callgsubr"])], [renum(lpool[i]) for i in sorted(used["callsubr"])])


def flatten(prog, counts):
    """A program of commands and calls as operands and operators (calls biased by their pool's count)."""
    out = []
    for cmd in prog:
        if cmd[0] == "CALL":
            _, op, i = cmd
            out += [i - bias(counts[op]), op]
        else:
            out += list(cmd)
    return out


def dejavu_cff():
    """DejaVu Sans with CFF outlines: quadratic curves become cubics (fractional points kept), runs of commands
    shared by many glyphs move into global and local subroutines (some calling others, some ending with `endchar`),
    and accented letters whose parts are in StandardEncoding become `seac` (one explicit)."""
    from fontTools.cffLib import GlobalSubrsIndex, SubrsIndex
    from fontTools.encodings.StandardEncoding import StandardEncoding
    from fontTools.misc.psCharStrings import T2CharString
    from fontTools.pens.t2CharStringPen import T2CharStringPen
    from fontTools.ttLib import TTFont

    src = TTFont(os.path.join("tests", "assets", "DejaVuSans.ttf"))
    # The first 2600 glyphs (Latin, Greek, Cyrillic and more), to keep the file small.
    order = src.getGlyphOrder()[:2600]
    gs = src.getGlyphSet()
    hmtx = src["hmtx"]
    progs = {}
    for i, name in enumerate(order):
        # Every fifth glyph keeps its fractional points (16.16 operands); the others are rounded.
        pen = T2CharStringPen(hmtx[name][0], gs, roundTolerance=0 if i % 5 == 0 else 0.5)
        gs[name].draw(pen)
        progs[name] = commands(pen.getCharString().program)
    code = {n: i for i, n in enumerate(StandardEncoding) if n != ".notdef"}
    glyf = src["glyf"]
    seacs = []
    for name in order:
        g = glyf[name]
        if not g.isComposite() or len(g.components) != 2 or not all(c.glyphName in order for c in g.components):
            continue
        base, accent = g.components
        if base.glyphName in code and accent.glyphName in code and (base.x, base.y) == (0, 0):
            seacs.append((name, base.glyphName, accent.glyphName, accent.x, accent.y))
    for k, (name, base, accent, x, y) in enumerate(seacs[:60]):
        w = hmtx[name][0]
        if k == 0:
            progs[name] = [(w, x, y, code[base], code[accent], "seac"), ("endchar",)]
        else:
            progs[name] = [(w, x, y, code[base], code[accent], "endchar")]
    names = list(order)
    programs = [progs[n] for n in names]
    gpool, lpool = [], []
    # Global first (many, so their bias is 1131), then local ones over the programs and the global bodies, twice
    # (so local subroutines call global ones and each other).
    subroutinize(programs, (4, 3, 2), 2, "callgsubr", gpool, 2500)
    for _ in range(2):
        n, m, k = len(programs), len(gpool), len(lpool)
        both = programs + gpool + lpool
        subroutinize(both, (3, 2), 3, "callsubr", lpool, 400)
        programs, gpool[:], lpool[:] = both[:n], both[n:n + m], both[n + m:] + lpool[k:]
    gpool, lpool = prune(programs, gpool, lpool)
    # More than 1240 global subroutines, so that their numbers are biased by 1131 (the extra ones are not called).
    gpool += [[(1, 1, "rlineto")]] * (1300 - len(gpool))
    counts = {"callgsubr": len(gpool), "callsubr": len(lpool)}
    fb = FontBuilder(src["head"].unitsPerEm, isTTF=False)
    fb.setupGlyphOrder(names)
    kept = set(names)
    fb.setupCharacterMap({c: n for c, n in src.getBestCmap().items() if n in kept})
    charstrings = {n: T2CharString(bytecode=t2_encode(flatten(p, counts))) for n, p in zip(names, programs)}
    fb.setupCFF("DejaVuSansCFF", {"FullName": "DejaVu Sans CFF"}, charstrings, {"defaultWidthX": 0, "nominalWidthX": 0})
    cff = fb.font["CFF "].cff
    top = cff.topDictIndex[0]
    gsubrs = GlobalSubrsIndex()
    for i, body in enumerate(gpool):
        tail = [] if body[-1][-1] == "endchar" or i % 2 else ["return"]
        gsubrs.append(T2CharString(bytecode=t2_encode(flatten(body, counts) + tail)))
    cff.GlobalSubrs = gsubrs
    top.GlobalSubrs = gsubrs
    lsubrs = SubrsIndex()
    for i, body in enumerate(lpool):
        tail = [] if body[-1][-1] == "endchar" or i % 2 else ["return"]
        lsubrs.append(T2CharString(bytecode=t2_encode(flatten(body, counts) + tail)))
    top.Private.Subrs = lsubrs
    for n in names:
        top.CharStrings[n].globalSubrs = gsubrs
    fb.setupHorizontalMetrics({n: hmtx[n] for n in names})
    hhea = src["hhea"]
    fb.setupHorizontalHeader(ascent=hhea.ascent, descent=hhea.descent, lineGap=hhea.lineGap)
    fb.setupNameTable({"familyName": "DejaVu Sans CFF", "styleName": "Book"})
    # Bounds copied, not recomputed (recomputing would decompile the charstrings, and fontTools cannot compile
    # `seac` again).
    fb.font.recalcBBoxes = False
    head = fb.font["head"]
    head.xMin, head.yMin, head.xMax, head.yMax = (getattr(src["head"], k) for k in ("xMin", "yMin", "xMax", "yMax"))
    fb.setupOS2()
    fb.setupPost()
    print(f"dejavu_cff: {len(gpool)} global and {len(lpool)} local subroutines, {len(seacs[:60])} seac", file=sys.stderr)
    return fb


def cid_font():
    """A small CID-keyed font: two Font DICTs (the second with its own font matrix) chosen by an FDSelect of format
    3, each with local subroutines, and glyphs using every kind of charstring operator: hints and masks, the flex
    operators, the curve forms with odd counts, Type 1 flex through `callothersubr`, `div`, an unknown operator,
    subroutines nested 10 deep (and 11, which fails), operands read past the stack's top, and no `endchar`."""
    from fontTools.cffLib import FDArrayIndex, FDSelect, FontDict, PrivateDict, SubrsIndex
    from fontTools.misc.psCharStrings import T2CharString

    def box(x0, y0, x1, y1):
        return [x0, y0, "rmoveto", x1 - x0, y1 - y0, -(x1 - x0), "hlineto"]

    # Local subroutines (the same numbering in both Font DICTs): 0 to 9 a chain, each calling the next (subroutine 9
    # draws a line), 10 a box ending with `endchar`, 11 a hint mask (two stems) and a line.
    chain = [[i + 1 - 107, "callsubr", "return"] for i in range(9)] + [[50, 0, "rlineto", "return"]]
    subrs = chain + [box(10, 10, 60, 80) + ["endchar"], ["hintmask", bytes([0xC0]), 30, 30, "rlineto", "return"]]
    deep = len(subrs)
    subrs.append([0 - 107, "callsubr", "return"])  # one more level: 11 deep from a glyph
    glyphs = {
        ".notdef": [500] + box(50, 0, 450, 700) + ["endchar"],
        "hints": [600, 10, 20, 300, 40, "hstemhm", 50, 60, "vstemhm", 70, 30, "hintmask", bytes([0xE0])]
        + box(20, 20, 300, 400) + ["cntrmask", bytes([0x80]), "endchar"],
        "flexes": [0, 0, "rmoveto", 10, 20, 30, 40, 50, 0, 60, -40, 70, -20, 80, 0, 50, "flex",
                   10, 20, 30, 40, 50, 60, 70, "hflex", 10, 20, 30, 40, 50, 60, 70, 80, 90, "hflex1",
                   -10, -20, -30, -40, -50, -60, -70, -80, -90, -100, -5, "flex1", "endchar"],
        "curves": [100, 100, "rmoveto", 5, 10, 20, 30, 40, 50, 60, 70, 80, "hhcurveto",
                   5, 10, 20, 30, 40, 50, 60, 70, 80, "vvcurveto",
                   10, 20, 30, 40, 50, 60, 70, 80, 15, "hvcurveto", 10, 20, 30, 40, 50, 60, 70, 80, 15, "vhcurveto",
                   10, 20, 30, 40, 50, 60, 5, 5, "rcurveline", 5, 5, 6, 6, 10, 20, 30, 40, 50, 60, "rlinecurve",
                   "endchar"],
        "moves": [300, 40, "hmoveto", 100, "vlineto", 100, 20, 30, "hlineto", 60, "vmoveto", 10, 10, 10, "vlineto",
                  2.5, 3.25, "rmoveto", 0, 0, "rlineto", 5, 0, "rlineto", -5, 0, "rlineto", "endchar"],
        "typeone_flex": [0, 0, "rmoveto", 0, 1, "callothersubr", 10, 0, "rmoveto", 5, 5, "rmoveto", 5, 5, "rmoveto",
                         5, 0, "rmoveto", 5, -5, "rmoveto", 5, -5, "rmoveto", 5, 0, "rmoveto", 50, 100, 0, 3, 0,
                         "callothersubr", "rlineto", "endchar"],
        "divide": [0, 0, "rmoveto", 7, 2, "div", 100, "rlineto", 1, 3, "div", 50, 9, 4, "div", "rlinecurve",
                   "dotsection", "endchar"],
        "unknown": [0, 0, "rmoveto", 99, 99, bytes([2]), 30, 40, "rlineto", 77, bytes([12, 40]), 10, "hlineto",
                    "endchar"],
        "stale": [0, 0, "rmoveto", 10, 20, 30, "rlineto", 1, 2, 3, 4, 5, 6, 7, "hvcurveto", 9, "rrcurveto", "endchar"],
        "nested": [0, 0, "rmoveto", 0 - 107, "callsubr", 11 - 107, "callsubr", "endchar"],
        "too_deep": [0, 0, "rmoveto", deep - 107, "callsubr", "endchar"],
        "subr_endchar": [500, 10 - 107, "callsubr"],
        "no_endchar": [0, 0, "rmoveto", 100, 0, 0, 100, "rlineto"],
        "empty": ["endchar"],
        "stack_full": [0, 0, "rmoveto"] + [1] * 514 + ["rlineto", "endchar"],
        "width_only": [250, "endchar"],
        "ab": [600] + box(0, 0, 200, 700) + box(300, 0, 500, 300) + ["endchar"],
    }
    names = list(glyphs)
    fds = [0 if i < len(names) // 2 else 1 for i in range(len(names))]
    fb = FontBuilder(1000, isTTF=False)
    cids = [".notdef"] + ["cid%05d" % i for i in range(1, len(names))]
    fb.setupGlyphOrder(cids)
    fb.setupCharacterMap({0x41 + i: cid for i, cid in enumerate(cids[1:])})
    charstrings = {cid: T2CharString(bytecode=t2_encode(glyphs[n])) for cid, n in zip(cids, names)}
    fb.setupCFF("CIDFixture", {"FullName": "CID Fixture"}, charstrings, {})
    cff = fb.font["CFF "].cff
    top = cff.topDictIndex[0]
    top.ROS = ("Adobe", "Identity", 0)
    top.CIDCount = len(cids)
    fdarray = FDArrayIndex()
    for k in range(2):
        fd = FontDict()
        fd.setCFF2(False)
        priv = PrivateDict()
        local = SubrsIndex()
        for body in subrs:
            local.append(T2CharString(bytecode=t2_encode(body)))
        priv.Subrs = local
        fd.Private = priv
        if k == 1:
            fd.FontMatrix = [1.2, 0, 0.25, 1.1, 0, 0]
        fdarray.append(fd)
    top.FDArray = fdarray
    sel = FDSelect()
    sel.format = 3
    sel.gidArray = fds
    top.FDSelect = sel
    del top.Private
    for cid, fd in zip(cids, fds):
        top.CharStrings[cid].private = fdarray[fd].Private
    fb.setupHorizontalMetrics({cid: (600, 0) for cid in cids})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": "CID Fixture", "styleName": "Regular"})
    fb.font.recalcBBoxes = False
    head = fb.font["head"]
    head.xMin, head.yMin, head.xMax, head.yMax = -200, -200, 1200, 1000
    fb.setupOS2()
    fb.setupPost(keepGlyphNames=False)
    return fb


# Kerning fixtures (0.35, 1c), and the kerning fontTools reads in them (the reference for the reader's tests).


def kern_fonts():
    """`kern` tables: a Microsoft one (an override subtable, a cross-stream and a minimum one ignored) and an Apple
    one (a vertical subtable ignored)."""
    from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

    def sub(cov, pairs, apple=False):
        st = KernTable_format_0(apple=apple)
        st.version, st.coverage, st.format, st.kernTable = 0, cov, 0, dict(pairs)
        if apple:
            st.tupleIndex = 0
        return st

    fb = with_cmap(base_font(), [subtable(4, 3, 1, {0x41 + i: n for i, n in enumerate(NAMES[1:])})])
    kern = newTable("kern")
    kern.version = 0
    kern.kernTables = [
        sub(0x01, {("A", "B"): -50, ("A", "C"): -30, ("B", "A"): 20, ("D", "E"): -10}),
        sub(0x09, {("A", "C"): -5, ("E", "A"): 40}),  # override
        sub(0x05, {("A", "B"): 999}),  # cross-stream
        sub(0x03, {("A", "B"): 777}),  # minimum
    ]
    fb.font["kern"] = kern
    save(fb, "kern0.ttf")
    fb = with_cmap(base_font(), [subtable(4, 3, 1, {0x41 + i: n for i, n in enumerate(NAMES[1:])})])
    kern = newTable("kern")
    kern.version = 1.0
    kern.kernTables = [sub(0x00, {("A", "B"): -60, ("C", "A"): 15}, True), sub(0x80, {("A", "B"): 5}, True)]
    fb.font["kern"] = kern
    save(fb, "kern_apple.ttf")


GPOS_FEA = """
languagesystem DFLT dflt;
languagesystem latn dflt;
@L1 = [A B];
@R1 = [C D];
lookup PAIRS {
    pos A C -40;
    pos A <0 0 -10 0> E <5 0 7 0>;
    subtable;
    pos @L1 @R1 -25;
} PAIRS;
lookup EXT useExtension {
    pos [B E] [A B] <0 0 -15 0>;
} EXT;
lookup MORE {
    pos B C <0 0 -3 0>;
} MORE;
lookup DFLT_ONLY {
    pos D A -99;
} DFLT_ONLY;
feature kern {
    script DFLT;
    language dflt;
    lookup DFLT_ONLY;
    script latn;
    language dflt;
    lookup PAIRS;
    lookup EXT;
    lookup MORE;
} kern;
"""


def gpos_font():
    """GPOS pair adjustment: formats 1 (with a second value record) and 2 in one lookup (format 1 tried first), one
    behind an extension lookup, values from two lookups added, and a lookup only DFLT uses (`latn` is chosen)."""
    from fontTools.feaLib.builder import addOpenTypeFeaturesFromString

    fb = with_cmap(base_font(), [subtable(4, 3, 1, {0x41 + i: n for i, n in enumerate(NAMES[1:])})])
    addOpenTypeFeaturesFromString(fb.font, GPOS_FEA)
    return fb


GPOS_SCRIPTS_FEA = """
languagesystem cyrl dflt;
languagesystem deva dflt;
languagesystem dev2 dflt;
lookup CYRL { pos A B -30; } CYRL;
lookup DEVA { pos A B -10; } DEVA;
lookup DEV2 { pos A B -20; } DEV2;
feature kern {
    script cyrl;
    language dflt;
    lookup CYRL;
    script deva;
    language dflt;
    lookup DEVA;
    script dev2;
    language dflt;
    lookup DEV2;
} kern;
"""


def gpos_scripts_font():
    """Kerning by script: `cyrl`, `deva` and `dev2` with their own values, no DFLT or `latn`, and a `kern` table
    for scripts GPOS does not list."""
    from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
    from fontTools.ttLib import newTable
    from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

    fb = with_cmap(base_font(), [subtable(4, 3, 1, {0x41 + i: n for i, n in enumerate(NAMES[1:])})])
    addOpenTypeFeaturesFromString(fb.font, GPOS_SCRIPTS_FEA)
    kern = newTable("kern")
    kern.version = 0
    st = KernTable_format_0()
    st.version, st.coverage, st.format = 0, 1, 0
    st.kernTable = {("A", "B"): -77, ("C", "D"): -5}
    kern.kernTables = [st]
    fb.font["kern"] = kern
    return fb


def kerning_reference(font, glyphs, tags=None):
    """The kerning of every pair of `glyphs` (ids) by the reader's documented rules, read from fontTools' parse of
    the tables: `{(first, second): (left_advance, right_offset, right_advance)}`, nonzero ones only. `tags`: a
    script's OpenType tags (`Face::kerner`'s rule: the first listed, else DFLT), or None for `Face::kerning`'s."""
    order = font.getGlyphOrder()
    lookups = []
    gpos = font["GPOS"].table if "GPOS" in font else None
    if gpos is not None and gpos.ScriptList and gpos.FeatureList and gpos.LookupList:
        recs = gpos.ScriptList.ScriptRecord
        if tags is None:
            pick = next((r for want in ("latn", "DFLT") for r in recs if r.ScriptTag == want),
                        recs[0] if recs else None)
        else:
            pick = next((r for want in list(tags) + ["DFLT"] for r in recs if r.ScriptTag == want), None)
        ls = pick.Script.DefaultLangSys if pick is not None else None
        if ls is not None:
            idx = ([ls.ReqFeatureIndex] if ls.ReqFeatureIndex != 0xFFFF else []) + list(ls.FeatureIndex)
            feats = gpos.FeatureList.FeatureRecord
            li = sorted({i for f in idx if f < len(feats) and feats[f].FeatureTag == "kern"
                         for i in feats[f].Feature.LookupListIndex})
            for i in li:
                lk = gpos.LookupList.Lookup[i]
                subs = []
                for st in lk.SubTable:
                    if lk.LookupType == 9:
                        if st.ExtensionLookupType != 2:
                            continue
                        st = st.ExtSubTable
                    elif lk.LookupType != 2:
                        break
                    subs.append(st)
                if subs:
                    lookups.append(subs)

    def vals(v1, v2):
        g = lambda v, a: getattr(v, a, 0) if v is not None else 0
        return (g(v1, "XAdvance"), g(v2, "XPlacement"), g(v2, "XAdvance"))

    def apply(st, a, b):
        cov = st.Coverage.glyphs
        if a not in cov:
            return None
        if st.Format == 1:
            ps = st.PairSet[cov.index(a)]
            for r in ps.PairValueRecord:
                if r.SecondGlyph == b:
                    return vals(getattr(r, "Value1", None), getattr(r, "Value2", None))
            return None
        c1 = st.ClassDef1.classDefs.get(a, 0) if st.ClassDef1 else 0
        c2 = st.ClassDef2.classDefs.get(b, 0) if st.ClassDef2 else 0
        if c1 >= st.Class1Count or c2 >= st.Class2Count:
            return None
        r = st.Class1Record[c1].Class2Record[c2]
        return vals(getattr(r, "Value1", None), getattr(r, "Value2", None))

    kern = []
    if not lookups and "kern" in font:
        for st in font["kern"].kernTables:
            if getattr(st, "format", None) != 0:
                continue
            if st.apple:
                if st.coverage & 0xE0 == 0:
                    kern.append((st.kernTable, False))
            elif st.coverage & 1 and not st.coverage & 6:
                kern.append((st.kernTable, bool(st.coverage & 8)))
    out = {}
    for x in glyphs:
        for y in glyphs:
            a, b = order[x], order[y]
            k = [0, 0, 0]
            for subs in lookups:
                for st in subs:
                    v = apply(st, a, b)
                    if v is not None:
                        k = [k[i] + v[i] for i in range(3)]
                        break
            for table, replace in kern:
                if (a, b) in table:
                    k[0] = table[(a, b)] if replace else k[0] + table[(a, b)]
            if any(k):
                out[(x, y)] = tuple(k)
    return out


def write_kerning(path, glyphs, tags=None, out=None):
    """Writes `<font>.kerning.txt` (or `out`): the glyphs compared, then each nonzero pair's kerning."""
    from fontTools.ttLib import TTFont

    font = TTFont(path)
    ref = kerning_reference(font, glyphs, tags)
    with open(out or path.rsplit(".", 1)[0] + ".kerning.txt", "w") as f:
        f.write("# Kerning by fontTools' reading (scripts/make_font_fixtures.py): glyphs, then\n")
        f.write("# first second left_advance right_offset right_advance\n")
        f.write(" ".join(map(str, glyphs)) + "\n")
        for (x, y), k in sorted(ref.items()):
            f.write(f"{x} {y} {k[0]} {k[1]} {k[2]}\n")
    return len(ref)


def kerning_fixtures():
    kern_fonts()
    save(gpos_font(), "gpos_pair.ttf")
    from fontTools.ttLib import TTFont

    for name in ("kern0.ttf", "kern_apple.ttf", "gpos_pair.ttf"):
        write_kerning(os.path.join(OUT, name), list(range(len(NAMES))))
    # DejaVu Sans (a GPOS `kern` feature): every pair of printable ASCII and Latin-1 letters' glyphs.
    dejavu = os.path.join("tests", "assets", "DejaVuSans.ttf")
    cmap = TTFont(dejavu).getBestCmap()
    order = TTFont(dejavu).getGlyphOrder()
    chars = [c for c in range(0x20, 0x7F)] + [c for c in range(0xC0, 0x100)]
    glyphs = sorted({order.index(cmap[c]) for c in chars if c in cmap})
    from fontTools.ttLib import TTFont as T

    font = T(dejavu)
    ref = kerning_reference(font, glyphs)
    with open(os.path.join(OUT, "dejavu.kerning.txt"), "w") as f:
        f.write("# DejaVuSans.ttf's kerning by fontTools' reading (scripts/make_font_fixtures.py): glyphs, then\n")
        f.write("# first second left_advance right_offset right_advance\n")
        f.write(" ".join(map(str, glyphs)) + "\n")
        for (x, y), k in sorted(ref.items()):
            f.write(f"{x} {y} {k[0]} {k[1]} {k[2]}\n")
    print(f"dejavu kerning: {len(ref)} pairs of {len(glyphs)} glyphs", file=sys.stderr)


def script_kerning_fixtures():
    """Kerning by script (piece 4a): `gpos_scripts.ttf`, and DejaVu Sans's Latin, Greek and Cyrillic letters
    kerned as text of each script (`dejavu_<tag>.kerning.txt`)."""
    from fontTools.ttLib import TTFont

    save(gpos_scripts_font(), "gpos_scripts.ttf")
    dejavu = os.path.join("tests", "assets", "DejaVuSans.ttf")
    font = TTFont(dejavu)
    cmap, order = font.getBestCmap(), font.getGlyphOrder()
    sets = {
        "latn": list(range(0x41, 0x5B)) + list(range(0x61, 0x7B)),
        "grek": [c for c in range(0x391, 0x3CA) if c != 0x3A2],
        "cyrl": list(range(0x410, 0x450)),
    }
    for tag, chars in sets.items():
        glyphs = sorted({order.index(cmap[c]) for c in chars if c in cmap})
        n = write_kerning(dejavu, glyphs, [tag], os.path.join(OUT, "dejavu_%s.kerning.txt" % tag))
        print(f"dejavu {tag} kerning: {n} pairs of {len(glyphs)} glyphs", file=sys.stderr)


def fnv(data):
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def bk_sans_reference():
    """fontTools' reading of assets/fonts/bk_sans.ttf: one line per glyph id with its character (or -), advance, left
    side bearing, kind (s simple, c composite, e empty), components (glyph:dx:dy:sx:sy, scales in F2Dot14) and an
    FNV-1a 64 of its points with every component placed (x and y as i16 LE, 1 if on the curve, then each contour's
    last point as u16 LE)."""
    import struct

    from fontTools.ttLib import TTFont

    font = TTFont(os.path.join("assets", "fonts", "bk_sans.ttf"))
    glyf, hmtx = font["glyf"], font["hmtx"]
    chars = {}
    for c, name in font.getBestCmap().items():
        chars.setdefault(name, c)
    lines = [
        "# fontTools' reading of assets/fonts/bk_sans.ttf (scripts/make_font_fixtures.py bk_sans; 0.35 piece 5):",
        "# glyph id, character, advance, lsb, kind (s simple, c composite, e empty), components, points' FNV-1a 64.",
    ]
    for gid, name in enumerate(font.getGlyphOrder()):
        g = glyf[name]
        adv, lsb = hmtx[name]
        kind, comps = "e", "-"
        if g.isComposite():
            kind = "c"
            parts = []
            for c in g.components:
                sx = sy = 16384
                if hasattr(c, "transform"):
                    (xx, xy), (yx, yy) = c.transform
                    assert xy == 0 and yx == 0
                    sx, sy = round(xx * 16384), round(yy * 16384)
                parts.append("%d:%d:%d:%d:%d" % (font.getGlyphID(c.glyphName), c.x, c.y, sx, sy))
            comps = ",".join(parts)
        elif g.numberOfContours > 0:
            kind = "s"
        data = b""
        if kind != "e":
            coords, ends, flags = g.getCoordinates(glyf)
            for (x, y), f in zip(coords, flags):
                data += struct.pack("<hhB", int(x), int(y), f & 1)
            for e in ends:
                data += struct.pack("<H", e)
        ch = "U+%04X" % chars[name] if name in chars else "-"
        lines.append("%d %s %d %d %s %s %016x" % (gid, ch, adv, lsb, kind, comps, fnv(data)))
    path = os.path.join(OUT, "bk_sans.fonttools.txt")
    with open(path, "w") as f:
        f.write("\n".join(lines) + "\n")
    print("wrote", path, len(lines) - 2, "glyphs", file=sys.stderr)


def main():
    if sys.argv[1:] == ["bk_sans"]:
        bk_sans_reference()
        return
    os.makedirs(OUT, exist_ok=True)
    cmap_fonts()
    save(composite_font(), "composite.ttf")
    save(metrics_font(), "metrics.ttf")
    save(dejavu_cff(), "dejavu_cff.otf")
    save(cid_font(), "cid.otf")
    kerning_fixtures()
    script_kerning_fixtures()
    from fontTools.ttLib import TTFont

    coll = TTCollection()
    coll.fonts = [TTFont(os.path.join(OUT, "cmap4.ttf")), TTFont(os.path.join(OUT, "composite.ttf"))]
    coll.save(os.path.join(OUT, "pair.ttc"))
    bk_sans_reference()
    print("wrote", sorted(os.listdir(OUT)), file=sys.stderr)


if __name__ == "__main__":
    main()
