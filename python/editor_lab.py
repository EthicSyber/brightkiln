"""editor_lab: the image editor's library from Python, with no window (0.34, growing piece by piece).

    PYTHONPATH=python python3 python/editor_lab.py OUT_FOLDER [--threads N]

It builds a layered document from formulas: a sky, a sun with stripes clipped to it, a group of two hills (the far
one through a mask) and a warming adjustment over everything. Then it flattens the document, draws a rectangle of it,
hides the adjustment (and counts the canvas tiles that changed), draws it with a renderer that keeps its tiles, and
turns it to 16 bits. Everything goes into OUT_FOLDER/document (made if missing), with a summary of the layers. Then
(1b1) its files, in OUT_FOLDER/files: it saves the document as scene.bkimage, reads it back (equal) and its preview,
exports it as a JPEG, imports flat.png as a document, and writes each layer to its own file, trimmed, in layers/.
examples/editor_lab.rs (Rust) and examples/editor_lab.c (C) do the same work and write the same files, byte for byte
(python/tests/test_editor_lab.py checks it).
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from brightkiln import imaging  # noqa: E402

W, H = 320, 200


def picture(w, h, f):
    """An RGBA picture from a formula giving each pixel (integer arithmetic on values that are never negative, so
    every language makes the same bytes)."""
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(v for y in range(h) for x in range(w) for v in f(x, y)))


def sky(x, y):
    return (x * 255 // 319, 80 + y * 100 // 199, 200 - y * 150 // 199, 255)


def sun(x, y):
    d = (2 * x - 95) ** 2 + (2 * y - 95) ** 2
    return (255, 200, 60, 255) if d <= 95 * 95 else (0, 0, 0, 0)


def stripes(x, y):
    return (40, 20, 120, 255) if ((x + y) // 8) % 2 == 0 else (0, 0, 0, 0)


def far_hill(x, y):
    t = x % 64 - 32
    return (30, 120, 40, 255) if y >= 20 + t * t // 40 else (0, 0, 0, 0)


def near_hill(x, y):
    t = (x + 100) % 80 - 40
    return (20, 90, 30, 255) if y >= 10 + t * t // 60 else (0, 0, 0, 0)


def build():
    """The document: five layers in the document's own stack, two in the group."""
    doc = imaging.Document.new(W, H)
    doc.add_pixels(picture(W, H, sky), "sky")
    sun_layer = doc.add_pixels(picture(96, 96, sun), "sun", x=200, y=30)
    sun_layer.blend = "screen"
    st = doc.add_pixels(picture(96, 96, stripes), "stripes", x=200, y=30)
    st.blend, st.opacity, st.clip = "multiply", 0.5, True
    hills = doc.add_group("hills")
    hills.opacity = 0.875
    far = doc.add_pixels(picture(W, 80, far_hill), "far hill", x=0, y=120, parent=hills)
    ramp = imaging.Raster.from_bytes(W, 60, imaging.GREY8, bytes(x * 255 // 319 for _ in range(60) for x in range(W)))
    far.mask = imaging.LayerMask(ramp, 0, 140, reveal_outside=True)
    doc.add_pixels(picture(W, 60, near_hill), "near hill", x=0, y=140, parent=hills)
    warm = doc.add_adjustment({"hsl": {"hue": 12, "saturation": 1.25}}, "warm")
    warm.opacity = 0.75
    return doc


def describe(layers, depth, lines):
    """One line per layer, depth first, indented by group."""
    for l in layers:
        clip = " clipped" if l.clip else ""
        mask = " masked" if l.mask is not None else ""
        lines.append('%s%d %s "%s" %s %.3f%s%s' % ("  " * depth, l.id, l.kind, l.name, l.blend, l.opacity, clip, mask))
        describe(l.children, depth + 1, lines)


def run(out, threads=0):
    """Does everything; gives the summary lines (also written to document/summary.txt)."""
    folder = os.path.join(out, "document")
    os.makedirs(folder, exist_ok=True)
    control = imaging.Control(threads=threads)
    doc = build()
    lines = ["canvas %dx%d, 8-bit, %d layers" % (doc.width, doc.height, len(doc.all_layers()))]
    describe(doc.layers, 0, lines)

    imaging.save(os.path.join(folder, "flat.png"), doc.flatten(control=control))
    imaging.save(os.path.join(folder, "part.png"), doc.render((150, 20, 160, 120), control=control))

    view = imaging.Renderer()
    view.render(doc, control=control)
    before = doc.stamp
    doc.layers[-1].visible = False
    lines.append("hiding warm changed %d tiles" % len(doc.changed_since(before)))
    plain = view.render(doc, control=control)
    lines.append("renderer: %d tiles drawn, %d kept" % (view.tiles_drawn, view.tiles_kept))
    imaging.save(os.path.join(folder, "plain.png"), plain)

    doc.depth = 16
    imaging.save(os.path.join(folder, "deep.png"), doc.flatten(control=control))
    lines.append("deep: 16-bit")

    files(doc, out, control, lines)

    with open(os.path.join(folder, "summary.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(l + "\n" for l in lines))
    return lines


def files(doc, out, control, lines):
    """The document's files (1b1): saved, read back, exported, imported, and layer by layer."""
    folder = os.path.join(out, "files")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "scene.bkimage")
    doc.save(path, control=control)
    back = imaging.open_document(path, control=control)
    same = "equal" if back.document == doc else "different"
    lines.append("scene.bkimage: %d bytes, read back %s" % (os.path.getsize(path), same))
    with open(path, "rb") as f:
        preview = imaging.read_preview(f.read())
    lines.append("preview: %dx%d" % preview.size)
    imaging.save(os.path.join(folder, "preview.png"), preview)

    doc.export_to(os.path.join(folder, "scene.jpg"), "jpeg", quality=90, control=control)

    d = imaging.open_document(os.path.join(out, "document", "flat.png"), control=control).document
    lines.append('imported flat.png: %d layer "%s", %dx%d, %d-bit'
                 % (len(d.layers), d.layers[0].name, d.width, d.height, d.depth))

    n = doc.export_layers_to(os.path.join(folder, "layers"), names="{index:2}-{name}", trim=True, control=control)
    lines.append("layers: %d files" % n)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("out")
    ap.add_argument("--threads", type=int, default=0)
    a = ap.parse_args()
    for l in run(a.out, a.threads):
        print(l)
    print(f"editor_lab: done, files in {a.out}")


if __name__ == "__main__":
    main()
