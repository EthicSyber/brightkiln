"""text_lab: brightkiln's text engine from Python, end to end, with no window.

    python3 demos/text/text_lab.py OUT_FOLDER [--font FONT_FILE]

It lays rich text out and draws it: styles as CSS on one paragraph (styles.png, with each span's normal CSS), a
paragraph wrapped at two widths in four alignments (wrap/, with every line's box), hit testing (hit/: the nearest
caret to points, a selection), glyphs drawn by a renderer of its own from their bitmaps, the same pixels as the
engine's (glyphs/), Unicode's rules on a mixed sample (unicode.txt), UI labels that wrap, align, cut with an ellipsis
and show rich text (ui/), and a document with a point and an area text layer, saved, opened again and flattened
(layers/). With --font, the font file's faces join the font set under their own family (the serif family and the
fallback) and the text layers use it as Brand (bk_sans otherwise). Everything goes into OUT_FOLDER (made if missing),
with summary.txt. text_lab.rs (Rust) and text_lab.c (C) do the same work and write the same files,
byte for byte (python/tests/test_text_lab.py checks it). Python's positions are str indices: the files give byte
offsets in the text's UTF-8 as the other two do (`utf8`), and lengths as thousandths of a pixel rounded the same way
in all three (`milli`).
"""
import argparse
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
import brightkiln as bk  # noqa: E402
from brightkiln import image, imaging, text, ui, unicode  # noqa: E402

WHITE = (255, 255, 255, 255)


def milli(v):
    """A length in pixels as thousandths, rounded half up, so every language prints the same digits."""
    m = math.floor(v * 1000.0 + 0.5)
    return f"{'-' if m < 0 else ''}{abs(m) // 1000}.{abs(m) % 1000:03d}"


def px(v):
    """A pixel coordinate: rounded half up."""
    return math.floor(v + 0.5)


def utf8(s, i):
    """The byte offset in `s`'s UTF-8 of str index `i`."""
    return len(s[:i].encode("utf-8"))


def rich(s, root, spans=()):
    """Rich text with a root style and spans over the first place each piece of text is found."""
    r = text.RichText(s, root)
    for piece, style in spans:
        at = s.index(piece)
        r.push_span(at, at + len(piece), style)
    return r


def drawn(layout, pad):
    """A white surface `pad` pixels larger than the layout on each side, the layout drawn in it."""
    w, h = layout.size
    s = bk.Surface((math.ceil(w) + 2 * pad, math.ceil(h) + 2 * pad))
    s.fill(WHITE)
    layout.draw(s, pad, pad)
    return s


def write(out, rel, data):
    p = os.path.join(out, *rel.split("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(data if isinstance(data, bytes) else data.encode("utf-8"))


def write_png(out, rel, surface):
    write(out, rel, image.dumps(surface))


def fonts(font, lines):
    """The font set: bk_sans, and the font file's faces (the serif family and the fallback) when given."""
    fs = text.FontSet()
    if font is not None:
        ids = fs.add(font)
        family = fs.families[-1]  # the family added last
        fs.set_generic("serif", family)
        fs.push_fallback(family)
        lines.append(f"fonts: bk_sans, and {family} (faces: {len(ids)}) as serif and the fallback")
    else:
        lines.append("fonts: bk_sans")
    return fs


STYLED = ("Styles are CSS: bold, italic, synthesized bold italic, coloured, spaced out, a larger size, a serif family, "
          "and underlined, overlined, struck through, dotted, dashed and wavy text.")
STYLE_ROOT = "font-size: 18px; color: #202020; line-height: 1.4"
STYLE_SPANS = [
    ("bold", "font-weight: bold"),
    ("italic", "font-style: italic"),
    ("synthesized bold italic", "font-weight: 800; font-style: oblique 20deg"),
    ("coloured", "color: rgb(176 58 46)"),
    ("spaced out", "letter-spacing: 3px"),
    ("a larger size", "font-size: 1.4em"),
    ("a serif family", "font-family: serif"),
    ("underlined", "text-decoration: underline"),
    ("overlined", "text-decoration: overline steelblue"),
    ("struck through", "text-decoration: line-through"),
    ("dotted", "text-decoration: underline dotted"),
    ("dashed", "text-decoration: underline dashed #1e8449"),
    ("wavy", "text-decoration: underline wavy #b03a2e"),
]


def styles(out, fs, lines):
    """One paragraph showing every property, and each style's normal CSS."""
    r = rich(STYLED, STYLE_ROOT, STYLE_SPANS)
    layout = fs.layout(r, width=360)
    write_png(out, "styles.png", drawn(layout, 8))
    t = f"root: {r.root.to_css()}\n"
    for sp in r.spans:
        t += f"{utf8(STYLED, sp.start)} {utf8(STYLED, sp.end)}: {sp.style.to_css()}\n"
    write(out, "styles.txt", t)
    lines.append(f"styles: {len(r.spans)} spans, {len(layout.lines())} lines")


PARAGRAPH = ("A kiln turns raw clay into stoneware. Lines wrap where Unicode allows, and justified lines stretch to "
             "both edges.\nA line break ends a paragraph.")
ALIGNS = ["start", "end", "center", "justify"]
WIDTHS = [140, 220]


def wrap(out, fs, lines):
    """One paragraph at two widths in four alignments, the width marked, and every line's box."""
    r = rich(PARAGRAPH, "font-size: 16px; color: #202020")
    t, counts = "", []
    for w in WIDTHS:
        for name in ALIGNS:
            layout = fs.layout(r, width=w, align=name)
            _, h = layout.size
            s = bk.Surface((w + 16, math.ceil(h) + 16))
            s.fill(WHITE)
            mark = (200, 210, 230, 255)
            bk.draw.rect(s, mark, (7, 0, 1, s.get_height()))
            bk.draw.rect(s, mark, (8 + w, 0, 1, s.get_height()))
            layout.draw(s, 8, 8)
            write_png(out, f"wrap/{name}_{w}.png", s)
            t += f"{name} {w}:\n"
            for ln in layout.lines():
                t += (f"  {utf8(PARAGRAPH, ln.start)}-{utf8(PARAGRAPH, ln.end)} {ln.ends} top {milli(ln.top)} "
                      f"baseline {milli(ln.baseline)} height {milli(ln.height)} x {milli(ln.x)} "
                      f"width {milli(ln.width)} hanging {milli(ln.hanging)}\n")
            counts.append(str(len(layout.lines())))
    write(out, "wrap/lines.txt", t)
    lines.append("wrap: lines " + " ".join(counts))


CARETS = "Carets: naïve café, é, Ελληνικά, Ёлка; done."
POINTS = [(-5.0, 5.0), (40.0, 5.0), (400.0, 5.0), (0.0, 40.0), (61.0, 40.0), (100.0, 70.0)]


def hit(out, fs, lines):
    """The nearest caret to points, carets at each, and a selection."""
    layout = fs.layout(rich(CARETS, "font-size: 20px; color: #202020"), width=170)
    w, h = layout.size
    s = bk.Surface((math.ceil(w) + 16, math.ceil(h) + 16))
    s.fill(WHITE)
    start, end = CARETS.index("café"), CARETS.index("ηνικά")
    t = ""
    for rc in layout.selection_rects(start, end):
        bk.draw.rect(s, (207, 226, 243, 255), (8 + px(rc.x), 8 + px(rc.y), px(rc.w), px(rc.h)))
        t += (f"selection {utf8(CARETS, start)}-{utf8(CARETS, end)}: x {milli(rc.x)} y {milli(rc.y)} w {milli(rc.w)} "
              f"h {milli(rc.h)}\n")
    layout.draw(s, 8, 8)
    for x, y in POINTS:
        at, a = layout.offset_at(x, y)
        c = layout.caret(at, a)
        bk.draw.rect(s, (200, 30, 30, 255), (8 + px(c.x), 8 + px(c.y), 1, px(c.h)))
        t += (f"point {milli(x)} {milli(y)}: byte {utf8(CARETS, at)} {a.name.lower()}, caret x {milli(c.x)} "
              f"y {milli(c.y)} h {milli(c.h)}\n")
    write_png(out, "hit/hit.png", s)
    write(out, "hit/hits.txt", t)
    lines.append(f"hit: {len(layout.lines())} lines, {len(POINTS)} points")


def mul255(a, b):
    """Alpha times coverage, rounded as the library rounds it."""
    t = a * b + 128
    return (t + (t >> 8)) >> 8


GLYPHS = "Own renderer: Kiln ΩЖ"


def glyphs(out, fs, lines):
    """The glyphs drawn from their bitmaps by this program, and by the engine: the same pixels."""
    layout = fs.layout(rich(GLYPHS, "font-size: 24px; color: #7a2e12", [("Kiln", "font-weight: bold")]))
    engine = drawn(layout, 0)
    own = bk.Surface(engine.get_size())
    own.fill(WHITE)
    t = ""
    for g in layout.glyphs():  # pens for the layout drawn at (0, 0)
        b = layout.glyph_bitmap(g)
        r, gr, bl, a = (math.floor(min(max(v, 0.0), 1.0) * 255 + 0.5) for v in g.color)
        for row in range(b.height):
            for col in range(b.width):
                cov = b.coverage[row * b.width + col]
                if cov:
                    own.set_at((g.pen_x + b.left + col, g.pen_y - b.top + row), (r, gr, bl, mul255(a, cov)))
        t += (f"glyph {g.glyph} face {g.face} cluster {utf8(GLYPHS, g.cluster)} pen {g.pen_x}+{g.quarter}/4 {g.pen_y} "
              f"bitmap {b.width}x{b.height} at {b.left} {b.top}\n")
    if own.to_bytes() != engine.to_bytes():
        raise RuntimeError("the glyphs drawn from their bitmaps differ from the engine's drawing")
    write_png(out, "glyphs/own.png", own)
    write_png(out, "glyphs/engine.png", engine)
    write(out, "glyphs/glyphs.txt", t)
    lines.append(f"glyphs: {len(layout.glyphs())} drawn from their bitmaps, the same pixels as the engine's")


SAMPLE = "é👍🏽 日本語 don't 3.14 Ж\tend"


def unicode_rules(out, lines):
    """Unicode's rules on a mixed sample: clusters, words, breaks, widths and each character's properties."""
    t = f"sample: {len(SAMPLE.encode('utf-8'))} bytes, {len(SAMPLE)} code points (listed below)\n"
    clusters = [utf8(SAMPLE, i) for i in unicode.grapheme_boundaries(SAMPLE)[:-1]]
    t += "grapheme clusters at: " + " ".join(map(str, clusters)) + "\n"
    i = 0
    for seg, word_like in unicode.words(SAMPLE):
        t += f"word {utf8(SAMPLE, i)}-{utf8(SAMPLE, i + len(seg))}{' word-like' if word_like else ''}\n"
        i += len(seg)
    for at, mandatory in unicode.line_breaks(SAMPLE):
        t += f"break {utf8(SAMPLE, at)} {'mandatory' if mandatory else 'allowed'}\n"
    narrow, wide = unicode.width(SAMPLE), unicode.width(SAMPLE, ambiguous_wide=True)
    t += f"width: {narrow} cells ({wide} with ambiguous characters wide)\n"
    for c in SAMPLE:
        t += (f"U+{ord(c):04X} {unicode.script(c)} {unicode.general_category(c)} {unicode.east_asian_width(c)} "
              f"{unicode.char_width(c)}\n")
    write(out, "unicode.txt", t)
    lines.append(f"unicode: {len(clusters)} clusters, {narrow} cells")


def ui_labels(out, lines):
    """UI labels on the text engine: wrapping, alignment, an ellipsis, a rich label, a placeholder, a wrapped text
    area."""
    u = ui.Ui(300, 260)
    col = u.add_column(u.root)
    note = u.add_label(col, "A label long enough to wrap onto several lines, centred")
    u.set_wrap_width(note, 150)
    u.set_text_align(note, "center")
    cut = u.add_label(col, "A label cut with an ellipsis where it stops fitting")
    u.set_wrap_width(cut, 170)
    u.set_max_lines(cut, 1)
    u.set_text_overflow(cut, "ellipsis")
    r = rich("Rich labels: bold, red and underlined", "",
             [("bold", "font-weight: bold"), ("red", "color: #e05040"), ("underlined", "text-decoration: underline")])
    rich_label = u.add_rich_label(col, r)
    name = u.add_text_input(col, "")
    u.set_placeholder(name, "A placeholder")
    area = u.add_text_area(col, "A text area wraps its lines at its width, and edits by grapheme cluster.")
    u.set_wrap(area, True)
    s = bk.Surface((300, 260))
    s.fill((32, 34, 40, 255))
    u.draw(s)
    write_png(out, "ui/ui.png", s)

    def flag(b):
        return "truncated" if b else "all shown"

    write(out, "ui/labels.txt", f"wrapped label: {flag(u.is_truncated(note))}\nellipsis label: "
          f"{flag(u.is_truncated(cut))}\nrich label: {flag(u.is_truncated(rich_label))}\n")
    lines.append(f"ui: the ellipsis label {flag(u.is_truncated(cut))}")


BODY = ("Area text wraps at its frame's width and justifies its lines; the lines below the frame's height are not "
        "drawn, and the layout says how many show.")


def spans(s, pieces):
    """Text layer spans, (start, end, style), over the first place each piece is found."""
    return [(s.index(p), s.index(p) + len(p), style) for p, style in pieces]


def layers(out, font, lines):
    """A document with a point and an area text layer, saved, opened again and flattened."""
    doc = imaging.Document.new(320, 130)
    title = doc.add_text("Text layers", style="font-family: Brand; font-size: 30px; color: #7a2e12",
                         spans=spans("Text layers", [("layers", "font-weight: bold")]), align="centre",
                         placement=(1, 0, 160, 0, 1, 8), name="title")
    doc.add_text_font(title, "Brand", font)
    body = doc.add_text(BODY, style="font-family: Brand; font-size: 15px; color: #202020; line-height: 1.3",
                        spans=spans(BODY, [("justifies", "font-style: italic")]), frame=(280, 60), align="justify",
                        placement=(1, 0, 20, 0, 1, 56), name="body")
    doc.add_text_font(body, "Brand", font)
    folder = os.path.join(out, "layers")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "text.bkimage")
    doc.save(path)
    back = imaging.open_document(path).document
    flat = doc.flatten()
    if back.flatten() != flat:
        raise RuntimeError("the document read back draws differently")
    imaging.save(os.path.join(folder, "flat.png"), flat)
    t = ""
    for layer in back.layers:
        if layer.kind == "text":
            info = back.text_layout_object(layer)
            t += (f"{layer.name}: {len(info.layout.lines())} lines, {info.shown} shown, offset {milli(info.offset[0])} "
                  f"{milli(info.offset[1])}\n")
    write(out, "layers/layers.txt", t)
    lines.append(f"layers: {len(back.layers)} text layers saved, read back and flattened")


def run(out, font=None):
    """Runs every section into `out`, with a font file's bytes if given, and gives the summary's lines."""
    os.makedirs(out, exist_ok=True)
    lines = []
    fs = fonts(font, lines)
    styles(out, fs, lines)
    wrap(out, fs, lines)
    hit(out, fs, lines)
    glyphs(out, fs, lines)
    unicode_rules(out, lines)
    ui_labels(out, lines)
    layers(out, font if font is not None else bk.Font.builtin_data(), lines)
    write(out, "summary.txt", "\n".join(lines) + "\n")
    return lines


def main():
    p = argparse.ArgumentParser(description="brightkiln's text engine, end to end")
    p.add_argument("out", help="the folder to write into (made if missing)")
    p.add_argument("--font", help="a TrueType or OpenType file to add to the font set")
    a = p.parse_args()
    font = None
    if a.font:
        with open(a.font, "rb") as f:
            font = f.read()
    for line in run(a.out, font):
        print(line)
    print(f"text_lab: done, files in {a.out}")


if __name__ == "__main__":
    main()
