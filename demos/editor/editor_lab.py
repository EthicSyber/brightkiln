"""editor_lab: the image editor's library from Python, with no window (0.34, growing piece by piece).

    python3 demos/editor/editor_lab.py OUT_FOLDER [--threads N]

It builds a layered document from formulas: a sky, a sun with stripes clipped to it, a group of two hills (the far
one through a mask) and a warming adjustment over everything. Then it flattens the document, draws a rectangle of it,
hides the adjustment (and counts the canvas tiles that changed), draws it with a renderer that keeps its tiles, and
turns it to 16 bits. Everything goes into OUT_FOLDER/document (made if missing), with a summary of the layers. Then
(1b1) its files, in OUT_FOLDER/files: it saves the document as scene.bkimage, reads it back (equal) and its preview,
exports it as a JPEG, imports flat.png as a document, and writes each layer to its own file, trimmed, in layers/.
Then (1b2a) a zip archive, in OUT_FOLDER/archive: lab.zip packs the flattened PNG and the .bkimage file (stored,
and deflated), the layer files and a note with a Unicode name, is read back and checked against the files, and its
entries are copied as they are into copy.zip, one renamed. Then (1b2b) OpenRaster, in OUT_FOLDER/openraster: the
document saved as scene.ora (what OpenRaster cannot hold baked into pixels, each change a warning, printed), opened
again, its layers listed and flattened into flat.png (the same picture as the document's). Then (1b3b) PSD, in
OUT_FOLDER/psd: the document saved as scene.psd (the warnings printed), opened again with its warnings, its layers
listed and flattened, and the file's flattened image decoded through imaging.open into composite.png. Then (2a1) the history, in OUT_FOLDER/history: the 8-bit document edited in five named steps
(a brush stroke of twelve dabs, the sun moved, an opacity slider merged into one step, the warm layer hidden, the
near hill removed), each step's bytes listed, then two steps undone and one redone, each with the canvas tiles it
changed, drawn by one renderer. Then (2a2) the session recorded as it went is saved as session.json, read back
and played onto the document as it was, giving the same document (flattened into played.png). Then (2b)
selections, in OUT_FOLDER/selection: an ellipse, a rectangle added, a lasso taken out, the magic wand met with it,
grown and feathered, each step's selected pixels counted (no canvas tile changes), the result saved as
selection.png, the warming layer masked by it (masked.png), undone and redone, and the session saved as
session.json and played back. Then (2c1) painting, in OUT_FOLDER/painting, inside an ellipse selected, recorded
with hashes: a brush stroke with pen pressure on a new layer (it grows), an eraser stroke painted live in three
parts (each part's tiles counted), a clone of the sun, the far hill's mask painted, a colour picked and painted with
an image tip, then (2c2) a bucket fill, a gradient over the sky, and shapes (a rectangle filled and stroked, an
ellipse, a polygon with round joins, a line with round caps); each step's changed tiles listed, the result flattened
into painted.png, and the session saved as session.json and played back (its hashes checked). Then (2d1) geometry,
in OUT_FOLDER/geometry, recorded with hashes: an ellipse selected and its bounds, the canvas cropped with a margin
around it, cropped to the selection (what is outside dropped), grown with the old canvas at the bottom right, turned
a quarter turn, mirrored, turned by 15 degrees (the canvas growing to fit) and resampled; each step's canvas and
bytes kept listed, the result saved as turned.png, three steps undone and one redone (redone.png), and the session
saved as session.json and played back. Then (2d2) layer transforms, in OUT_FOLDER/transforms, recorded with hashes:
the sun and its stripes moved, the stripes turned a quarter turn, the hills flipped, the far hill's mask moved on its
own, the sky tilted (a parallelogram) and the near hill put in perspective (a quad), a rectangle of the sky moved and
squeezed into a quad, the selection moved and scaled; what each layer shows listed, the result saved as
transformed.png, each step's bytes kept listed, three steps undone and one redone (redone.png), and the session
saved as session.json and played back. Then (2d3) text layers, in OUT_FOLDER/text: a title and a skewed note added,
edited, moved, flipped, turned with the canvas, one rasterized, saved as a version 5 text.bkimage and played back.
Then (2e) filters, in OUT_FOLDER/filters, recorded with hashes: a soft ellipse selected, the sky blurred inside it,
the far hill's mask smoothed, the sun sharpened and brightened (two steps as one), a preview of the near hill's
median replaced by a newer blur's preview of the view's lower half (its progress, saved as preview.png) and
applied; each step's changed tiles listed, the result saved as filtered.png, two steps undone and one redone, and
the session saved as session.json and played back. Then (3a) the canvas view, in OUT_FOLDER/view: a view of 240 x
160 pixels sharing the document's render cache, an ellipse selected, fitted, then rendered headless at 1/3, 1/2,
100%, 200% and 800% (the pixel grid shows) about one point (zoom_*.png), at a device scale of 2 (retina_200.png),
with the selection's ants at two phases (ants_0.png, ants_3.png), with a user grid, the sun's bounds, two guides and
a static outline (overlays.png), and after the stripes are hidden, which redraws only the chunks over them
(changed.png, the chunks counted); the canvas pixel under the view's centre, and level 2 of the tile pyramid
(level_2.png). Then (3b) the editor's UI, in OUT_FOLDER/ui: a menu bar (File with a Recent submenu, Edit, View with a Zoom
submenu), a context menu on the canvas viewport and shortcuts (one only while the canvas has focus), driven headless
from the keyboard and the pointer; the events listed, three frames drawn (view_menu.png, context.png, file_menu.png),
the shortcuts written as shortcuts.txt, then changed from text and a colliding change refused. Then (3b2) a layer's
properties in a modal dialog (dialog.png with a question stacked over it, message.png). Then (3b2b) colours: a
colour dialog at 16 bits answered from its fields, and a picker at 8 bits used by the pointer (picker.png). Then
(4a) colour, in OUT_FOLDER/color: the working profile, the document converted to Display P3 (p3.png) and drawn in
linear light (linear.png, linear.bkimage of version 3), a view through an sRGB display (display_srgb.png) and a
swatch's colour there, an export to sRGB with the profile embedded (export_srgb.png) and a profile of its own
(gamma18.icc). Then (4b) the image browser, in OUT_FOLDER/browser (the current folder for that section, so the paths
it prints are relative to it): four pictures and a folder with fixed dates in pictures/, listed by name, size and
dimensions (the details read on worker threads), thumbnails made twice through a disk cache in cache/ (decoded, then
found on disk; the cache's file names listed), and a save dialog driven headless: a name typed over an existing file,
the replace question answered Yes, the path and the format's text printed. Then (5a1) guides, in OUT_FOLDER/guides:
three guides kept in the document, read back from guides.bkimage (version 4) and guides.psd, moved by a crop
(undone); a view's ruler marks (pixels along the top, millimetres down the left); with snapping on, a guide dragged
out of the left ruler onto the canvas's centre, the sun moved until an edge meets a guide, a free transform set by
numbers (turned, mirrored, widened), a colour sampled for the app, and a crop box drawn with a 3:2 ratio, then set by
numbers and committed (the guides moving with it); the result in final.png and the steps listed.
editor_lab.rs (Rust) and editor_lab.c (C) do the same work and write the same files, byte for byte
(python/tests/test_editor_lab.py checks it).
"""
import argparse
import json
import math
import os
import struct
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
import brightkiln as bk  # noqa: E402
from brightkiln import browse, compress, imaging, keys, ui  # noqa: E402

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

    history(doc, out, control, lines)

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
    archive(out, lines)
    openraster(doc, out, control, lines)
    psd(doc, out, control, lines)
    selections(build(), out, control, threads, lines)
    painting(build(), out, control, threads, lines)
    geometry(build(), out, control, threads, lines)
    transforms(build(), out, control, threads, lines)
    texts(build(), out, control, threads, lines)
    filters(build(), out, control, threads, lines)
    canvas_view(build(), out, control, threads, lines)
    editor_ui(out, lines)
    editor_dialogs(out, lines)
    editor_colours(out, lines)
    editor_thumbs(out, lines)
    editor_tools(build(), out, control, threads, lines)
    editor_color(build(), out, control, threads, lines)
    editor_browser(out, lines)
    editor_guides(build(), out, control, threads, lines)

    with open(os.path.join(folder, "summary.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(l + "\n" for l in lines))
    return lines


def history(src, out, control, lines):
    """The history (2a1): five named steps, two undone and one redone, drawn by one renderer."""
    folder = os.path.join(out, "history")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.start_recording()
    sky, sun, stripes, near, warm = (doc.layer(i) for i in (1, 2, 3, 6, 7))
    dab = bytes([250, 240, 220, 255]) * 36
    with doc.step("brush"):
        for k in range(12):
            sky.write(dab, rect=(20 + 10 * k, 20 + (k * k) % 15, 6, 6))
    with doc.step("move sun"):
        x, y = sun.offset
        sun.offset = (x + 40, y)
    for v in (0.625, 0.75, 0.875):
        with doc.step("opacity", merge="stripes opacity"):
            stripes.opacity = v
    with doc.step("hide warm"):
        warm.visible = False
    with doc.step("remove near hill"):
        near.remove()
    h = doc.history
    lines.append("history: %d steps, %d bytes" % (len(h.steps), h.bytes))
    for s in h.steps:
        lines.append("  %s: %d bytes" % (s.name, s.bytes))
    view = imaging.Renderer()
    imaging.save(os.path.join(folder, "edited.png"), view.render(doc, control=control))
    for redo in (False, False, True):
        h = doc.history
        name = h.redo_name if redo else h.undo_name
        before = doc.stamp
        doc.redo() if redo else doc.undo()
        lines.append('%s "%s": %d tiles changed' % ("redo" if redo else "undo", name, len(doc.changed_since(before))))
        r = view.render(doc, control=control)
        if not redo and doc.history.redo_steps == 2:
            imaging.save(os.path.join(folder, "undone.png"), r)
    imaging.save(os.path.join(folder, "redone.png"), view.render(doc, control=control))
    lines.append("renderer: %d tiles drawn" % view.tiles_drawn)
    h = doc.history
    lines.append("history: %d to undo, %d to redo" % (h.undo_steps, h.redo_steps))
    # the session as a script (2a2), played back onto the document as it was
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))
    imaging.save(os.path.join(folder, "played.png"), played.flatten(control=control))


def selections(src, out, control, threads, lines):
    """Selections (2b): made and changed in named steps, a layer masked by one, the session played back."""
    folder = os.path.join(out, "selection")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording()
    stamp = doc.stamp
    ops = [
        ("ellipse", lambda: doc.select_ellipse(30, 15, 140, 100)),
        ("add rectangle", lambda: doc.select_rect(150.5, 60, 90, 40.25, combine="add", antialias=False)),
        ("subtract lasso", lambda: doc.select_lasso([(60, 40), (120, 30), (140, 90), (90, 70.5), (50, 100)],
                                                    combine="subtract")),
        ("add wand", lambda: doc.select_wand(5, 5, tolerance=24, combine="add")),
        ("grow 4", lambda: doc.grow_selection(4)),
        ("feather 3", lambda: doc.feather_selection(3)),
    ]
    for what, op in ops:
        op()
        v = doc.selection.tobytes()
        lines.append("%s: %d pixels selected, %d in all" % (what, sum(1 for b in v if b), sum(v)))
    lines.append("selecting changed %d tiles" % len(doc.changed_since(stamp)))
    imaging.save(os.path.join(folder, "selection.png"), doc.selection)
    before = doc.stamp
    doc.selection_to_mask(doc.layer(7))
    lines.append("warm masked by the selection: %d tiles changed" % len(doc.changed_since(before)))
    imaging.save(os.path.join(folder, "masked.png"), doc.flatten(control=control))
    lines.append("steps: " + ", ".join(s.name for s in doc.history.steps))
    doc.undo()
    doc.undo()
    doc.redo()
    s = doc.selection
    lines.append("undone twice, redone once: %d pixels selected" % (0 if s is None else
                                                                    sum(1 for b in s.tobytes() if b)))
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def wave(n, x0, dx, y0):
    """A wave of points with pressures in eighths (exact in every language)."""
    return [(x0 + dx * i, y0 - (i % 3) * 12, ((i % 8) + 1) / 8) for i in range(n)]


def diamond():
    """The image tip: a 7 x 7 grey diamond."""
    v = bytes(max(255 - 60 * (abs(i % 7 - 3) + abs(i // 7 - 3)), 0) for i in range(49))
    return imaging.Raster.from_bytes(7, 7, imaging.GREY8, v)


def painting(src, out, control, threads, lines):
    """Painting (2c1): strokes inside a selection, live and whole, recorded with hashes and played back."""
    folder = os.path.join(out, "painting")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording(hashes=True)
    doc.select_ellipse(20, 10, 280, 180)
    paint = doc.add_pixels(imaging.Raster.from_bytes(0, 0, imaging.RGBA8, b""), "paint", 64, 32)
    # a brush stroke with pen pressure on size and opacity
    st = doc.stamp
    doc.stroke(paint, wave(9, 40, 30, 150), color=(1, 0.5, 0.125, 1), size=18, hardness=0.5, flow=0.75,
               size_pressure=1, opacity_pressure=0.5)
    (w, h), (x, y) = paint.size, paint.offset
    lines.append("brush: %d tiles, the layer now %dx%d at %d,%d" % (len(doc.changed_since(st)), w, h, x, y))
    # an eraser stroke, live in three parts
    pts = wave(7, 70, 35, 140)
    with doc.live_stroke(paint, "eraser", size=10, spacing=0.5) as s:
        for part in (pts[:2], pts[2:5], pts[5:]):
            st = doc.stamp
            s.add(part)
            lines.append("eraser, %d points: %d tiles" % (len(part), len(doc.changed_since(st))))
    # the sun cloned onto the paint layer, 120 pixels left
    st = doc.stamp
    doc.clone_stamp(paint, wave(4, 90, 20, 90), (120, 0), source=doc.layer(2), size=40)
    lines.append("clone: %d tiles" % len(doc.changed_since(st)))
    # the far hill's mask painted black (hidden there)
    st = doc.stamp
    doc.stroke(doc.layer(5), wave(5, 30, 60, 175), color=(0, 0, 0, 1), size=24, mask=True)
    lines.append("mask: %d tiles" % len(doc.changed_since(st)))
    # a colour picked from the merged image, painted with an image tip
    c = doc.pick(230, 70, radius=2)
    lines.append("picked at 230,70: " + " ".join(str(math.floor(v * 255 + 0.5)) for v in c))
    st = doc.stamp
    doc.stroke(paint, wave(6, 150, 25, 60), color=c, size=14, spacing=0.75, tip=diamond())
    lines.append("tip: %d tiles" % len(doc.changed_since(st)))
    # a bucket fill of the merged image's colours near the middle, half opaque
    st = doc.stamp
    doc.fill(paint, 160, 100, (0.25, 0.5, 1, 1), tolerance=40, sample="merged", opacity=0.5)
    lines.append("fill: %d tiles" % len(doc.changed_since(st)))
    # a gradient over the sky, multiplied
    st = doc.stamp
    doc.gradient(doc.layer(1), (0, 0), (160, 50), [(0, (1, 0.75, 0.5, 1)), (0.5, (1, 1, 1, 1)), (1, (0.5, 0.75, 1, 1))],
                 spread="reflect", blend="multiply", opacity=0.75)
    lines.append("gradient: %d tiles" % len(doc.changed_since(st)))
    # shapes
    st = doc.stamp
    doc.draw_rect(paint, 40.5, 30, 60, 40, fill=(1, 1, 0.5, 0.75), stroke=(0.25, 0.125, 0, 1), line_width=4)
    doc.draw_ellipse(paint, 200, 120, 70, 36, fill=(0.5, 0, 0.5, 1), antialias=False)
    doc.draw_polygon(paint, [(120, 150), (180, 110), (150, 175)], stroke=(0, 0.5, 0.25, 1), line_width=6,
                     join="round")
    doc.draw_line(paint, [(60, 170), (100, 140), (130, 165)], stroke=(1, 0.25, 0.25, 1), line_width=5, cap="round",
                  join="bevel")
    lines.append("shapes: %d tiles" % len(doc.changed_since(st)))
    imaging.save(os.path.join(folder, "painted.png"), doc.flatten(control=control))
    lines.append("steps: " + ", ".join(s.name for s in doc.history.steps))
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    hashed = "with hashes" if script.has_hashes else "without hashes"
    lines.append("session.json: %d bytes, %d entries, %s" % (os.path.getsize(path), len(script), hashed))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def canvas_line(what, doc):
    """The canvas's size and what the newest step keeps."""
    w, h = doc.size
    return "%s: %dx%d, %d bytes kept" % (what, w, h, doc.history.steps[-1].bytes)


def geometry(src, out, control, threads, lines):
    """Geometry (2d1): the canvas cropped, resized and turned, undone and redone, played back."""
    folder = os.path.join(out, "geometry")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording(hashes=True)
    doc.select_ellipse(60, 20, 160, 120.5)
    x, y, w, h = doc.selection_bounds
    lines.append("selection bounds: %dx%d at %d,%d" % (w, h, x, y))
    # a margin around the canvas, then the selection's bounds with what is outside dropped
    doc.crop(-10, -6, W + 20, H + 12)
    lines.append(canvas_line("crop with a margin", doc))
    doc.crop_to_selection(delete=True)
    lines.append(canvas_line("crop to the selection", doc))
    w, h = doc.size
    doc.canvas_size(w + 40, h + 20, anchor="bottom_right")
    lines.append(canvas_line("canvas size", doc))
    doc.orient("rotate90")
    lines.append(canvas_line("rotate 90", doc))
    doc.flip_horizontal()
    lines.append(canvas_line("flip horizontal", doc))
    doc.rotate(15, sampler="bilinear")
    lines.append(canvas_line("rotate 15", doc))
    doc.image_size(150, 160)
    lines.append(canvas_line("image size", doc))
    imaging.save(os.path.join(folder, "turned.png"), doc.flatten(control=control))
    lines.append("steps: " + ", ".join(s.name for s in doc.history.steps))
    for _ in range(3):
        doc.undo()
    doc.redo()
    lines.append("undone three times, redone once: %dx%d" % doc.size)
    imaging.save(os.path.join(folder, "redone.png"), doc.flatten(control=control))
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def shows(what, doc, layer, parts="both"):
    """What a layer's parts show, as a line."""
    b = doc.content_bounds(layer, parts)
    return "%s: shows nothing" % what if b is None else "%s: shows %dx%d at %d,%d" % (what, b[2], b[3], b[0], b[1])


def selected(what, doc):
    """The selection's bounds, as a line."""
    b = doc.selection_bounds
    return "%s: nothing selected" % what if b is None else "%s: selection %dx%d at %d,%d" % (what, b[2], b[3], b[0], b[1])


def transforms(src, out, control, threads, lines):
    """Layer transforms (2d2): layers moved, turned, flipped and transformed, the selection's contents moved and
    transformed, the selection itself, undone and redone, played back."""
    folder = os.path.join(out, "transforms")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording(hashes=True)
    sky, sun, stripes, hills, far, near = 1, 2, 3, 4, 5, 6
    doc.translate_layer(sun, -40, 25)
    lines.append(shows("move the sun", doc, sun))
    doc.translate_layer(stripes, -40, 25)
    lines.append(shows("move the stripes with it", doc, stripes))
    doc.orient_layer(stripes, "rotate90")
    lines.append(shows("turn the stripes", doc, stripes))
    doc.flip_layer_horizontal(hills)
    lines.append(shows("flip the hills", doc, hills))
    doc.translate_layer(far, 40, 0, parts="mask")
    lines.append(shows("move the far hill's mask", doc, far, "mask"))
    tilt = imaging.Projective.quad((0, 0, 320, 200), [(16, -8), (336, 8), (320, 216), (0, 200)])
    doc.transform_layer(sky, tilt, sampler="bilinear")
    lines.append(shows("tilt the sky", doc, sky))
    keystone = imaging.Projective.quad((0, 140, 320, 60), [(40, 140), (280, 140), (320, 200), (0, 200)])
    doc.transform_layer(near, keystone)
    lines.append(shows("near hill in perspective", doc, near))
    doc.select_rect(20, 20, 80, 50, antialias=False)
    doc.move_selected(sky, 30, 10)
    lines.append(selected("move a part of the sky", doc))
    squeeze = imaging.Projective.quad((50, 30, 80, 50), [(60, 30), (120, 35), (130, 80), (50, 80)])
    doc.transform_selected(sky, squeeze)
    lines.append(selected("squeeze it", doc))
    doc.move_selection(-10, 5)
    lines.append(selected("move the selection", doc))
    doc.transform_selection(imaging.Projective.from_affine(1.5, 0, 0, 0, 1.5, 0), nearest=True)
    lines.append(selected("scale the selection", doc))
    imaging.save(os.path.join(folder, "transformed.png"), doc.flatten(control=control))
    steps = doc.history.steps
    lines.append("steps: " + ", ".join(s.name for s in steps))
    lines.append("kept: " + ", ".join(str(s.bytes) for s in steps))
    for _ in range(3):
        doc.undo()
    doc.redo()
    lines.append("undone three times, redone once: %d to undo" % doc.history.undo_steps)
    imaging.save(os.path.join(folder, "redone.png"), doc.flatten(control=control))
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def laid_out(what, doc, layer):
    """The lines and carets of a text layer's layout, as a line."""
    layout = doc.text_layout(layer)
    carets = sum(len(n["carets"]) for n in layout["lines"])
    return "%s: %d lines, %d carets" % (what, len(layout["lines"]), carets)


def texts(src, out, control, threads, lines):
    """Text layers (2d3): a title and a note added, edited, moved, flipped and turned with the canvas, one
    rasterized, undone and redone, saved as a version 5 .bkimage, played back."""
    folder = os.path.join(out, "text")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording(hashes=True)
    t = doc.add_text("brightkiln\neditor lab", size=28, color=(1, 0.95, 0.8, 1), align="centre",
                     placement=(1, 0, 160, 0, 1, 12), name="title")
    lines.append(shows("add a title", doc, t))
    n = doc.add_text("Hills at dusk", size=14, color=(0.1, 0.1, 0.2, 0.85), align="right",
                     placement=(1, -0.125, 300, 0.0625, 1, 160), name="note")
    lines.append(shows("add a note, skewed", doc, n))
    doc.set_text(t, text="brightkiln\nimage editor", line_spacing=1.25)
    lines.append(laid_out("edit the title", doc, t))
    doc.translate_layer(n, -6, 4)
    lines.append(shows("move the note", doc, n))
    doc.flip_layer_horizontal(t)
    lines.append(shows("flip the title", doc, t))
    doc.orient("rotate90")
    lines.append(canvas_line("turn the canvas", doc))
    doc.rasterize(n)
    lines.append("rasterize the note: %s" % n.kind)
    imaging.save(os.path.join(folder, "text.png"), doc.flatten(control=control))
    lines.append("steps: " + ", ".join(s.name for s in doc.history.steps))
    for _ in range(2):
        doc.undo()
    doc.redo()
    lines.append("undone twice, redone once: %d to undo" % doc.history.undo_steps)
    file = doc.to_bkimage(control=control)
    with open(os.path.join(folder, "text.bkimage"), "wb") as f:
        f.write(file)
    back = imaging.load_document(file, control=control).document
    lines.append("text.bkimage: version %d, reads back as %s document"
                 % (int.from_bytes(file[20:22], "little"), "the same" if back == doc else "another"))
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def filters(src, out, control, threads, lines):
    """Filters (2e): the sky blurred, a mask smoothed and the sun sharpened inside a soft selection, a preview
    replaced by a newer one and applied, undone and redone, played back."""
    folder = os.path.join(out, "filters")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording(hashes=True)
    sky, sun, far, near = 1, 2, 5, 6
    doc.select_ellipse(40, 30, 240, 140)
    doc.feather_selection(6)
    lines.append(selected("select a soft ellipse", doc))

    def tiles(what, since):
        return "%s: %d tiles" % (what, len(doc.changed_since(since)))

    st = doc.stamp
    doc.filter(sky, {"gaussian_blur": {"sigma_x": 4, "sigma_y": 4}})
    lines.append(tiles("blur the sky", st))
    st = doc.stamp
    doc.filter(far, {"median": {"radius": 3}}, mask=True)
    lines.append(tiles("smooth the far hill's mask", st))
    st = doc.stamp
    doc.filter(sun, [{"unsharp_mask": {"amount": 1, "sigma": 1.5}}, {"brightness_contrast": {"contrast": 0.15}}])
    lines.append(tiles("sharpen and brighten the sun", st))
    first = doc.preview(near, {"median": {"radius": 6}})
    view = (0, 100, 320, 100)
    p = doc.preview(near, {"gaussian_blur": {"sigma_x": 2.5, "sigma_y": 2.5}}, region=view)
    first.close()
    lines.append("preview the near hill's median, then a blur instead")
    if p.wait() != "done":
        raise RuntimeError("the preview did not finish")
    lines.append("preview: done, %d of %d tiles" % p.progress)
    imaging.save(os.path.join(folder, "preview.png"), p.render(doc, view, control=control))
    st = doc.stamp
    doc.apply_preview(p)
    p.close()
    lines.append(tiles("apply the preview", st))
    imaging.save(os.path.join(folder, "filtered.png"), doc.flatten(control=control))
    lines.append("steps: " + ", ".join(s.name for s in doc.history.steps))
    for _ in range(2):
        doc.undo()
    doc.redo()
    lines.append("undone twice, redone once: %d to undo" % doc.history.undo_steps)
    script = doc.take_script()
    path = os.path.join(folder, "session.json")
    script.save(path)
    lines.append("session.json: %d bytes, %d entries" % (os.path.getsize(path), len(script)))
    played = src.copy()
    imaging.Script.load(path).play(played, control=control)
    lines.append("played back: %s document" % ("the same" if played == doc else "another"))


def canvas_view(doc, out, control, threads, lines):
    """The canvas view (3a): headless renders at several zooms, a device scale of 2, the ants at two phases, grids,
    bounds and guides, and a document change redrawing only its chunks."""
    folder = os.path.join(out, "view")
    os.makedirs(folder, exist_ok=True)
    doc.set_threads(threads)
    doc.select_ellipse(60, 40, 200, 120)
    v = imaging.View(240, 160)
    v.cache = doc.render_cache
    v.threads = threads
    v.fit(doc)
    lines.append("view: fitted at %.4f, origin %d %d" % ((v.zoom,) + v.origin))
    for name, z in (("33", 1 / 3), ("50", 0.5), ("100", 1.0), ("200", 2.0), ("800", 8.0)):
        v.set_zoom(z, anchor=(60, 40))
        imaging.save(os.path.join(folder, "zoom_%s.png" % name), v.render(doc))
        lines.append("view: zoom %.4f, origin %d %d" % ((v.zoom,) + v.origin))
    lines.append("view: the centre shows canvas pixel %d %d" % v.pixel_at(120, 80))
    with imaging.View(480, 320, scale=2) as hi:
        hi.cache = doc.render_cache
        hi.threads = threads
        hi.set_zoom(2, anchor=(60, 40))
        r = hi.render(doc)
    lines.append("view: scale 2, %dx%d pixels" % r.size)
    imaging.save(os.path.join(folder, "retina_200.png"), r)
    v.fit(doc)
    for phase in (0, 3):
        v.ants_phase = phase
        imaging.save(os.path.join(folder, "ants_%d.png" % phase), v.render(doc))
    v.settings = {"grid": {"spacing": 32, "subdivisions": 4}, "bounds": 2, "outline": {"static": [255, 64, 0]}}
    doc.guides = [{"vertical": 160}, {"horizontal": 100.5}]
    imaging.save(os.path.join(folder, "overlays.png"), v.render(doc))
    _done, total = v.progress
    doc.layer(3).visible = False
    v.update(doc)
    v.wait()
    done, _total = v.progress
    lines.append("view: hiding the stripes redrew %d of %d chunks" % (done, total))
    imaging.save(os.path.join(folder, "changed.png"), v.render(doc))
    v.close()
    lw, lh = doc.level_size(2)
    lines.append("pyramid: %d levels, level 2 is %dx%d" % (doc.level_count, lw, lh))
    level = imaging.Renderer(doc.render_cache).render_level(doc, 2, control=control)
    imaging.save(os.path.join(folder, "level_2.png"), level)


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

    n = len(doc.export_layers_to(os.path.join(folder, "layers"), names="{index:2}-{name}", trim=True, control=control))
    lines.append("layers: %d files" % n)


def archive(out, lines):
    """A zip archive of the files (1b2a): written, read back and checked, its names made safe, and copied raw."""
    folder = os.path.join(out, "archive")
    os.makedirs(folder, exist_ok=True)

    def read(rel):
        with open(os.path.join(out, rel), "rb") as f:
            return f.read()

    parts = [("document/flat.png", read("document/flat.png"), True),
             ("files/scene.bkimage", read("files/scene.bkimage"), False)]
    for n in sorted(os.listdir(os.path.join(out, "files", "layers")), key=lambda n: n.encode("utf-8")):
        parts.append(("files/layers/" + n, read(os.path.join("files", "layers", n)), False))
    note = b"brightkiln editor_lab, 1b2a\n"

    w = compress.ZipWriter()
    w.add("mimetype", b"application/x-brightkiln-lab", method="stored")
    for i, (name, data, stored) in enumerate(parts):
        if i == 2:
            w.add_dir("files/layers")
        if stored:
            w.add(name, data, method="stored")
        else:
            w.add(name, data, level=9)
    w.add("notes/über.txt", note, time=(2026, 11, 26, 12, 0, 0), modified=1_764_158_400, comment="a note")
    w.set_comment(b"editor_lab")
    path = os.path.join(folder, "lab.zip")
    with open(path, "wb") as f:
        f.write(w.finish())

    with compress.ZipReader(path) as r:
        lines.append("lab.zip: %d entries, %d bytes" % (len(r), os.path.getsize(path)))
        matching = sum(r.read(name) == data for name, data, _ in parts) + (r.read("notes/über.txt") == note)
        lines.append("read back: %d files match" % matching)
        safe = 0
        for e in r.entries:
            try:
                compress.safe_path(e.name)
                safe += 1
            except ValueError:
                pass
        lines.append("safe paths: %d of %d" % (safe, len(r)))
        c = compress.ZipWriter()
        for i, e in enumerate(r.entries[1:], 1):
            c.add_raw(r, i, name="notes/uber.txt" if e.name == "notes/über.txt" else None)
        copy = c.finish()
        with open(os.path.join(folder, "copy.zip"), "wb") as f:
            f.write(copy)
        lines.append("copy.zip: %d entries, %d bytes" % (len(r) - 1, len(copy)))


def openraster(doc, out, control, lines):
    """OpenRaster (1b2b): saved with its warnings, opened again and compared."""
    folder = os.path.join(out, "openraster")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "scene.ora")
    warnings = doc.save_ora(path, control=control)
    lines.append("scene.ora: %d bytes, %d warnings" % (os.path.getsize(path), len(warnings)))
    for w in warnings:
        lines.append("  " + w.message)
    back = imaging.open_document(path, control=control)
    d = back.document
    name = {"openraster": "OpenRaster"}[back.format]
    lines.append("reopened: %s, %d layers, %d-bit, %d warnings"
                 % (name, len(d.all_layers()), d.depth, len(back.warnings)))
    describe(d.layers, 1, lines)
    flat = d.flatten(control=control)
    same = "the same" if flat.tobytes() == doc.flatten(control=control).tobytes() else "different"
    lines.append("flattened: %s pixels" % same)
    imaging.save(os.path.join(folder, "flat.png"), flat)


def psd(doc, out, control, lines):
    """PSD (1b3b): saved with its warnings, opened again with its warnings, and its flattened image decoded."""
    folder = os.path.join(out, "psd")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "scene.psd")
    warnings = doc.save_psd(path, control=control)
    lines.append("scene.psd: %d bytes, %d warnings" % (os.path.getsize(path), len(warnings)))
    for w in warnings:
        lines.append("  " + w.message)
    back = imaging.open_document(path, control=control)
    d = back.document
    lines.append("reopened: %s, %d layers, %d-bit, %d warnings"
                 % ({"psd": "PSD"}[back.format], len(d.all_layers()), d.depth, len(back.warnings)))
    for w in back.warnings:
        lines.append("  " + w.message)
    describe(d.layers, 1, lines)
    flat = d.flatten(control=control)
    same = "the same" if flat.tobytes() == doc.flatten(control=control).tobytes() else "different"
    lines.append("flattened: %s pixels" % same)
    c = imaging.open(path, control=control)
    lines.append("composite: %s, %dx%d, %d warnings" % (c.format.name, c.raster.width, c.raster.height,
                                                         len(c.warnings)))
    imaging.save(os.path.join(folder, "composite.png"), c.raster)


def editor_ui(out, lines):
    """The editor's UI (3b): a menu bar, a submenu, a context menu on the canvas viewport and shortcuts, driven by keys
    and the pointer headless; the events, the shortcuts text and three drawn frames."""
    folder = os.path.join(out, "ui")
    os.makedirs(folder, exist_ok=True)
    u = ui.Ui(480, 300)
    u.platform = "other"
    col = u.add_column(u.root)
    u.set_size(col, ui.Size.fill(1), ui.Size.fill(1))
    bar = u.add_menu_bar(col)
    u.set_size(bar, ui.Size.fill(1), ui.FIT)
    paper = bk.Surface((32, 32))
    paper.fill((70, 96, 88))
    canvas = u.add_viewport(col, u.register_image(paper))
    u.set_size(canvas, ui.Size.fill(1), ui.Size.fill(1))
    u.set_scope_name(canvas, "canvas")
    open_c, save, undo, redo, grid, fit, actual, brush = (
        u.add_command(n) for n in ("file.open", "file.save", "edit.undo", "edit.redo", "view.grid", "view.fit",
                                   "view.actual", "tool.brush"))
    u.set_command_check(grid, "check")
    u.set_command_check(fit, "radio", 1)
    u.set_command_check(actual, "radio", 1)
    u.set_command_checked(fit, True)
    u.set_command_enabled(redo, False)
    for c, k, scope in ((open_c, "primary+o", None), (save, "primary+s", None), (undo, "primary+z", None),
                        (redo, "primary+shift+z", None), (grid, "primary+quote", None), (brush, "b", canvas)):
        u.bind_shortcut(c, k, scope)
    file = u.add_menu(bar, "&File")
    u.add_menu_item(file, "&Open...", open_c)
    u.add_menu_item(file, "&Save", save)
    u.add_menu_separator(file)
    recent = u.add_menu(file, "&Recent")
    u.add_menu_item(recent, "hills.bkimage")
    u.add_menu_item(recent, "sky.bkimage")
    edit = u.add_menu(bar, "&Edit")
    u.add_menu_item(edit, "&Undo", undo)
    u.add_menu_item(edit, "&Redo", redo)
    view = u.add_menu(bar, "&View")
    u.add_menu_item(view, "Show &grid", grid)
    u.add_menu_separator(view)
    zoom = u.add_menu(view, "&Zoom")
    u.add_menu_item(zoom, "&Fit", fit)
    u.add_menu_item(zoom, "&Actual size", actual)
    context = u.add_menu(col, "Canvas")
    u.add_menu_item(context, "&Undo", undo)
    grid_row = u.add_menu_item(context, "Show &grid", grid)
    u.set_context_menu(canvas, context)
    lines.append("ui: %d commands, %d menus" % (u.command_count(), 5))

    def shot(name):
        s = bk.Surface((480, 300))
        s.fill((16, 18, 26))
        u.draw(s)
        imaging.save(os.path.join(folder, name), imaging.Raster.from_surface(s))

    def middle(r):
        return (r[0] + r[2] // 2, r[1] + r[3] // 2)

    u.key(keys.K_v, True, bk.KMOD_ALT)
    u.key(keys.K_DOWN, True)
    u.key(keys.K_RIGHT, True)
    u.key(keys.K_DOWN, True)
    shot("view_menu.png")
    u.key(keys.K_RETURN, True)
    u.key(keys.K_QUOTE, True, bk.KMOD_CTRL)
    u.key(keys.K_b, True)
    u.focus(canvas)
    u.key(keys.K_b, True)
    u.pointer_button(3, True, (300, 200))
    u.pointer_button(3, False, (300, 200))
    shot("context.png")
    p = middle(u.menu_row_rect(grid_row))
    u.pointer_moved(p)
    u.pointer_button(1, True, p)
    u.pointer_button(1, False, p)
    t = u.menu_title_rect(file)
    u.pointer_button(1, True, (t[0] + 4, t[1] + 4))
    u.pointer_button(1, False, (t[0] + 4, t[1] + 4))
    r = u.menu_row_rect(recent)
    u.pointer_moved((r[0] + 4, r[1] + 4))
    shot("file_menu.png")
    u.key(keys.K_ESCAPE, True)
    u.key(keys.K_ESCAPE, True)
    while (e := u.poll()) is not None:
        if e.kind == "command":
            what = "command " + (u.command_name(e.command) or "(unnamed)")
        elif e.kind in ("menu_opened", "menu_closed"):
            what = ("opened " if e.kind == "menu_opened" else "closed ") + u.text(e.widget)
        else:
            what = e.kind
        lines.append("ui: %s (widget %d)" % (what, e.widget))
    word = {True: "true", False: "false"}
    lines.append("ui: grid %s, actual size %s, fit %s" % (word[u.command_checked(grid)], word[u.command_checked(actual)],
                                                          word[u.command_checked(fit)]))
    with open(os.path.join(folder, "shortcuts.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write(u.shortcuts_text())
    u.set_shortcuts_text("brightkiln shortcuts 1\nfile.save = f2\n")
    lines.append("ui: save is now " + u.shortcut_label(u.shortcuts(save)[0][0]))
    try:
        u.set_shortcuts_text("brightkiln shortcuts 1\nfile.open = f2\n")
    except ui.ShortcutParseError as e:
        lines.append("ui: refused at line %d: %s" % (e.line, str(e).split(": ", 1)[1]))
    u.close()


def editor_dialogs(out, lines):
    """The editor's dialogs (3b2): a layer's properties in a dialog that holds, a question stacked over it and a
    message, driven by keys headless; the events and two drawn frames."""
    folder = os.path.join(out, "ui")
    u = ui.Ui(480, 300)
    u.platform = "other"
    col = u.add_column(u.root)
    u.add_label(col, "Layers: Sun, Hills, Sky")
    props_button = u.add_button(col, "Layer properties...")
    props = u.add_dialog("Layer properties")
    body = u.dialog_body(props)
    u.add_label(body, "Name:")
    name = u.add_text_input(body, "Sun")
    visible = u.add_checkbox(body, "Visible", True)
    u.add_label(body, "Opacity:")
    opacity = u.add_slider(body, 0, 100, 100)
    ok = u.add_dialog_button(props, "OK", 1)
    u.add_dialog_button(props, "Cancel", 0)
    u.set_dialog_default(props, ok)
    u.set_dialog_cancel(props, 0)
    u.set_dialog_hold(props, True)
    lines.append("dialogs: properties %d (body %d), %d dialogs open" % (props, body, len(u.dialogs())))

    def shot(file_name):
        s = bk.Surface((480, 300))
        s.fill((16, 18, 26))
        u.draw(s)
        imaging.save(os.path.join(folder, file_name), imaging.Raster.from_surface(s))

    def log():
        while (e := u.poll()) is not None:
            what = "%s %d" % (e.kind, e.result) if e.result is not None else e.kind
            lines.append("dialogs: %s (widget %d)" % (what, e.widget))

    u.focus(props_button)
    u.open_dialog(props)
    lines.append("dialogs: focus on %d inside %d" % (u.focused or 0, props))
    u.key(keys.K_a, True, bk.KMOD_CTRL)
    u.type_text("Morning sun")
    u.key(keys.K_TAB, True)
    u.key(keys.K_SPACE, True)
    u.key(keys.K_TAB, True)
    for _ in range(3):
        u.key(keys.K_LEFT, True)
    u.key(keys.K_RETURN, True)
    log()
    question = u.question_dialog("Apply", "Apply the changes to Sun?\nThis can be undone.", "yes_no_cancel")
    lines.append("dialogs: %d open, focus on %d" % (len(u.dialogs()), u.focused or 0))
    shot("dialog.png")
    u.key(keys.K_RETURN, True)
    log()
    lines.append("dialogs: question gone %s" % ("false" if u.contains(question) else "true"))
    u.close_dialog(props, ui.ANSWER_YES)
    log()
    text = "Name: %s\nVisible: %s\nOpacity: %.1f" % (u.text(name), "true" if u.checked(visible) else "false",
                                                       u.value(opacity))
    message = u.message_dialog("Layer properties", text)
    shot("message.png")
    u.key(keys.K_ESCAPE, True)
    log()
    lines.append("dialogs: message %d closed, focus back on %d, %d open" % (message, u.focused or 0,
                                                                            len(u.dialogs())))
    for t in text.split("\n"):
        lines.append("dialogs: " + t)
    u.close()


def editor_colours(out, lines):
    """The editor's colours (3b2b): a colour dialog at 16 bits answered from its fields, and a picker at 8 bits used by
    the pointer; the colours, the recent colours and a drawn frame."""
    folder = os.path.join(out, "ui")
    u = ui.Ui(520, 420)
    u.platform = "other"
    row = u.add_row(u.root)
    u.set_size(row, ui.Size.fill(1), ui.Size.fill(1))
    picker = u.add_color_picker(row, (255, 200, 40, 255), 8)
    u.set_color_picker_swatches(picker, [(200, 60, 50, 255), (60, 160, 90, 255), (40, 110, 210, 200)])

    def codes(c):
        return "%d %d %d %d" % tuple(c)

    d = u.color_dialog("Fill colour", (0, 0, 0, 65535), 16)
    p = u.dialog_color_picker(d)
    for part, text in (("hex", "#3080c0"), ("hue_field", "200")):
        u.focus(u.color_picker_part(p, part))
        u.key(keys.K_a, True, bk.KMOD_CTRL)
        u.type_text(text)
    u.key(keys.K_RETURN, True)
    fill = u.color_picker_value(p)
    floats = u.color_picker_float(p)
    while (e := u.poll()) is not None:
        what = "%s %d" % (e.kind, e.result) if e.result is not None else e.kind
        lines.append("colours: %s (widget %d)" % (what, e.widget))
    lines.append("colours: fill %s at 16 bits" % codes(fill))
    lines.append("colours: as floats %.6f %.6f %.6f %.6f" % floats)
    lines.append("colours: recent " + u.recent_colors_text().rstrip("\n").replace("\n", " "))
    u.remove(d)
    u.layout()
    sq = u.rect(u.color_picker_part(picker, "square"))
    p0 = (sq[0] + sq[2] // 2, sq[1] + sq[3] // 2)
    u.pointer_moved(p0)
    u.pointer_button(1, True, p0)
    u.pointer_button(1, False, p0)
    lines.append("colours: square " + codes(u.color_picker_value(picker)))
    presets_row = u.children(u.parent(u.color_picker_part(picker, "new")))[-1]
    r = u.rect(u.children(presets_row)[2])
    p1 = (r[0] + 2, r[1] + 2)
    u.pointer_moved(p1)
    u.pointer_button(1, True, p1)
    u.pointer_button(1, False, p1)
    lines.append("colours: preset %s (%s)" % (codes(u.color_picker_value(picker)),
                                             u.text(u.color_picker_part(picker, "hex"))))
    changed = sum(1 for e in iter(u.poll, None) if e.kind == "changed")
    lines.append("colours: %d changes, %d images owned" % (changed, u.owned_image_count()))
    s = bk.Surface((520, 420))
    s.fill((16, 18, 26))
    u.draw(s)
    imaging.save(os.path.join(folder, "picker.png"), imaging.Raster.from_surface(s))
    u.close()


def layer_picture(i):
    """A layer's picture for the browser grid: 48 + 13i % 80 by 36 + 7i % 60, from integer arithmetic."""
    w, h = 48 + (i * 13) % 80, 36 + (i * 7) % 60
    px = bytearray()
    for y in range(h):
        g = y * 255 // (h - 1)
        for x in range(w):
            px += bytes((((x * 255 // (w - 1)) ^ (i * 29)) & 255, g, (i * 41) % 256, 255))
    return bk.image.frombytes(bytes(px), (w, h))


class LayerItems(ui.RowSource):
    """The browser grid's items: 40 layers, keys their numbers."""

    def count(self, parent):
        return 40

    def row(self, parent, index, row):
        row.cell("The sun over the far hills" if index == 0 else f"Layer {index}")


def editor_thumbs(out, lines):
    """The editor's browser grid (3b3): 40 layer pictures as thumbnails, given late (the even ones first), moved
    through by keys, a context menu on an item, the byte budget and the grid's end; the events and two drawn
    frames."""
    folder = os.path.join(out, "ui")
    u = ui.Ui(400, 260)
    u.platform = "other"
    grid = u.add_thumbnail_grid(u.root)
    u.set_size(grid, ui.Size.fill(1), ui.Size.fill(1))
    u.set_thumbnail_size(grid, 64)
    u.set_view_source(grid, LayerItems())
    changed = [0]

    def drain():
        u.layout()
        keys_ = []
        for e in iter(u.poll, None):
            if e.kind == "thumbnail_wanted":
                keys_.append(e.key)
            elif e.kind == "changed":
                changed[0] += 1
        return keys_

    def give(ks):
        for k in ks:
            u.set_thumbnail(grid, k, layer_picture(k))

    def usage(what):
        n, b = u.thumbnail_usage(grid)
        lines.append(f"thumbs: {what}: {n} copies, {b} bytes")

    def state(what):
        cur = u.view_cursor(grid)
        sel = " ".join(str(k) for k in u.selection(grid))
        lines.append(f"thumbs: {what}: cursor {-1 if cur is None else cur}, selection [{sel}]")

    def shot(name):
        s = bk.Surface((400, 260))
        s.fill((16, 18, 26))
        u.draw(s)
        imaging.save(os.path.join(folder, name), imaging.Raster.from_surface(s))

    asked = drain()
    lines.append(f"thumbs: grid {grid}, {u.grid_columns(grid)} columns, {len(asked)} asked for, "
                 f"{asked[0]} to {asked[-1]}")
    give(k for k in asked if k % 2 == 0)
    usage("the even ones given")
    first = u.thumbnail_image(grid, 0)
    w, h = u.image_size(first)
    lines.append(f"thumbs: the first copy {w}x{h} (image {first:#x})")
    shot("thumbs.png")
    give(k for k in asked if k % 2 == 1)
    u.focus(grid)
    for k in (keys.K_RIGHT, keys.K_RIGHT, keys.K_DOWN):
        u.key(k, True)
    state("right, right, down")
    u.key(keys.K_DOWN, True, bk.KMOD_SHIFT)
    state("shift+down")
    menu = u.add_menu(u.root, "Layer")
    u.add_menu_item(menu, "Show in layers")
    u.set_context_menu(grid, menu)
    u.layout()
    r = u.thumbnail_rect(grid, 6)
    p = (r[0] + r[2] // 2, r[1] + r[3] // 2)
    u.pointer_button(3, True, p)
    state(f"right press on 6 (open menus: {len(u.open_menus())})")
    u.pointer_button(3, False, p)
    u.close_menus()
    u.set_thumbnail_budget(grid, 0)
    usage("budget 0")
    u.key(keys.K_END, True)
    end = drain()
    lines.append("thumbs: end: asked for " + " ".join(str(k) for k in end))
    give(end)
    usage("end given")
    state("end")
    drain()
    lines.append(f"thumbs: {changed[0]} selection changes, {u.owned_image_count()} images owned")
    shot("thumbs_end.png")
    u.close()


def _f32(v):
    """`v` rounded to a 32-bit float, as the other demos compute pressures."""
    return struct.unpack("f", struct.pack("f", v))[0]


class ToolRun:
    """A tool session: the controller, the document, the view, the clock and what the events said."""

    def __init__(self, tools, doc, view):
        self.t, self.d, self.v = tools, doc, view
        self.clock = 0.0
        self.notes = []

    def drain(self):
        for e in self.t.events():
            if e.kind == "step_made":
                self.notes.append("step " + e.text)
            elif e.kind == "refused":
                self.notes.append("refused " + e.text)
            elif e.kind == "color_picked":
                self.notes.append("picked %d %d %d %d%s" % (e.color + (" (background)" if e.background else "",)))
            elif e.kind == "text_wanted":
                self.notes.append('text wanted for %d at %.2f %.2f ("%s")' % (e.layer or 0, e.at[0], e.at[1], e.text))
            elif e.kind == "layer_chosen":
                self.notes.append("layer %d" % e.layer)
            elif e.kind == "sampled":
                self.notes.append("sampled %d %d %d %d" % e.color)

    def tick(self):
        self.clock += 1.0
        return self.clock

    def drag(self, a, b):
        """A mouse drag from canvas point `a` to `b` in four moves."""
        p = self.v.to_screen(*a)
        self.t.press(self.d, self.v, p[0], p[1], self.tick())
        self.drain()
        self.follow(a, b)

    def follow(self, a, b):
        """The moves of a drag from canvas point `a` to `b` (pressed already), four of them, and the release."""
        for k in range(1, 5):
            f = k / 4.0
            q = self.v.to_screen(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f)
            self.t.move(self.d, self.v, (q[0], q[1], self.tick()))
            self.drain()
        q = self.v.to_screen(*b)
        self.t.release(self.d, self.v, q[0], q[1], self.tick())
        self.drain()

    def click(self, c):
        self.drag(c, c)

    def key(self, key):
        self.t.key(self.d, self.v, key)
        self.drain()

    def command(self, name):
        self.t.run_command(self.d, self.v, name)
        self.drain()

    def tool(self, tool, layer):
        self.t.set_tool(self.d, self.v, tool)
        self.t.layer = layer
        self.drain()

    def pen(self, device, pts, per):
        """A pen stroke through canvas points with their pressures, `per` samples an event."""
        def sample(p, t):
            s = self.v.to_screen(p[0], p[1])
            return (s[0], s[1], t, p[2])
        x, y, t, pr = sample(pts[0], self.tick())
        self.t.press(self.d, self.v, x, y, t, pointer=1, device=device, pressure=pr)
        self.drain()
        for i in range(1, len(pts), per):
            t = self.tick()
            chunk = [sample(p, t + k * 0.01) for k, p in enumerate(pts[i:i + per])]
            self.t.move(self.d, self.v, chunk, pointer=1, device=device)
            self.drain()
        x, y, t, _ = sample(pts[-1], self.tick())
        self.t.release(self.d, self.v, x, y, t, pointer=1)
        self.drain()

    def line(self, what, lines):
        lines.append("tools: %s: %s" % (what, ", ".join(self.notes)))
        self.notes = []

    def shot(self, path):
        self.t.update_view(self.d, self.v)
        self.v.wait()
        imaging.save(path, self.v.pixels())


def editor_tools(src, out, control, threads, lines):
    """The tool controller (3c3, 3c4): a scripted session through a view at scale 1.5 (selections, a move, a free
    transform, a smoothed pen stroke with pressure, the pen's eraser end, a fill, a gradient with an end dragged, an
    eyedropper pick, text, a crop), the view turned and mirrored with the brush's outline over it, the steps played
    back from a script."""
    folder = os.path.join(out, "tools")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.start_recording()
    v = imaging.View(480, 300, scale=1.5)
    v.cache = doc.render_cache
    v.threads = threads
    v.fit(doc)
    t = imaging.Tools(platform="other")
    opts = ("brightkiln tools 1\nbrush.size = 14\nbrush.smoothing = 6\neraser.size = 10\n"
            "pen.pressure = 0 0, 0.5 0.2, 1 1\n")
    t.options = opts
    r = ToolRun(t, doc, v)
    lines.append("tools: view at %.4f, %d options" % (v.zoom, len(opts.splitlines()) - 1))

    r.tool("marquee", 1)
    r.drag((40, 30), (120, 90))
    r.line("marquee %d %d %d %d" % doc.selection_bounds, lines)
    r.tool("move", 1)
    r.drag((80, 60), (100, 70))
    r.command("select.none")
    r.line("move", lines)
    r.tool("move", 2)
    r.command("edit.free_transform")
    q = t.transform_quad[2]
    r.drag(q, (q[0] + 16.0, q[1] + 10.0))
    r.key(keys.K_RETURN)
    r.line("free transform", lines)

    r.tool("brush", 5)
    t.foreground = (_f32(0.9), _f32(0.3), _f32(0.1), 1.0)
    stroke = [(30.0 + k * 20.0, 150.0 + ((k * 7) % 11) * 2.0 - 10.0, _f32(_f32(0.2) + _f32(_f32(0.06) * k)))
              for k in range(13)]
    r.pen("pen", stroke, 4)
    pts = t.last_stroke
    r.line("brush %d points, pressure %.3f to %.3f" % (len(pts), pts[0][2], pts[-1][2]), lines)
    r.pen("eraser", [(60.0, 180.0, 1.0), (140.0, 185.0, 1.0), (220.0, 178.0, 1.0)], 1)
    r.line("eraser end (%s)" % t.active_tool, lines)

    r.tool("fill", 6)
    r.click((10.5, 190.5))
    r.line("fill", lines)
    r.tool("gradient", 1)
    t.foreground = (_f32(0.2), _f32(0.3), _f32(0.9), 1.0)
    t.background = (1.0, _f32(0.8), _f32(0.4), 1.0)
    r.drag((160, 0), (160, 80))
    r.shot(os.path.join(folder, "gradient_open.png"))
    r.drag((160, 80), (200, 110))
    r.key(keys.K_RETURN)
    r.line("gradient", lines)

    r.tool("eyedropper", 1)
    r.click((150.5, 60.5))
    r.line("eyedropper", lines)
    r.tool("text", 7)
    r.click((20, 20))
    t.set_text(doc, v, "brightkiln")
    r.drain()
    r.line("text", lines)
    r.tool("crop", 1)
    r.drag((8, 6), (312, 194))
    r.key(keys.K_RETURN)
    r.line("crop to %dx%d" % doc.size, lines)

    # the view turned and mirrored, the brush's outline over it
    v.fit(doc)
    v.rotation = 30
    v.flipped = True
    r.tool("brush", 5)
    p = v.to_screen(150, 90)
    t.move(doc, v, (p[0], p[1], r.tick()), buttons=0)
    r.drain()
    r.shot(os.path.join(folder, "turned.png"))
    lines.append("tools: turned %.1f, %s, %d overlay shapes"
                 % (v.rotation, "mirrored" if v.flipped else "not mirrored", len(v.overlay)))
    h = doc.history
    names = [s.name for s in h.steps[:h.undo_steps]]
    lines.append("tools: %d steps: %s" % (len(names), ", ".join(names)))
    imaging.save(os.path.join(folder, "final.png"), doc.flatten(control=control))
    script = doc.take_script()
    played = src.copy()
    played.history_on()
    script.play(played, control=control)
    lines.append("tools: played back: %s" % ("the same document" if played == doc else "a different document"))
    t.close()
    v.close()



def editor_color(doc, out, control, threads, lines):
    """Colour (4a): the working profile, the document converted to Display P3 and drawn in linear light, a view
    through an sRGB display, an export to sRGB with the profile embedded, and a profile of its own."""
    folder = os.path.join(out, "color")
    os.makedirs(folder, exist_ok=True)
    doc.set_threads(threads)

    def px(r):
        b = r.tobytes()
        i = (164 * W + 308) * 4
        return "[%d, %d, %d, %d]" % tuple(b[i:i + 4])

    lines.append("color: working profile %s" % doc.profile.name)
    doc.convert_profile(imaging.Profile.display_p3())
    flat = doc.flatten(control)
    lines.append("color: converted to %s, pixel 308 164 is %s" % (doc.profile.name, px(flat)))
    imaging.save(os.path.join(folder, "p3.png"), flat)
    doc.linear_light = True
    lin = doc.flatten(control)
    lines.append("color: in linear light, pixel 308 164 is %s" % px(lin))
    imaging.save(os.path.join(folder, "linear.png"), lin)
    data = doc.to_bkimage(control)
    lines.append("color: linear.bkimage is version %d" % struct.unpack("<H", data[20:22]))
    with open(os.path.join(folder, "linear.bkimage"), "wb") as f:
        f.write(data)
    with imaging.View(240, 160) as v:
        v.threads = threads
        v.fit(doc)
        v.display_profile = imaging.Profile.srgb()
        imaging.save(os.path.join(folder, "display_srgb.png"), v.render(doc))
        lines.append("color: P3 234 51 35 shows as [%d, %d, %d, %d] on an sRGB display"
                     % v.display_color(doc, (234, 51, 35, 255)))
    png = doc.export("png", control=control, profile=imaging.Profile.srgb())
    with open(os.path.join(folder, "export_srgb.png"), "wb") as f:
        f.write(png)
    icc = imaging.decode(png).meta.icc
    lines.append("color: export_srgb.png embeds \"%s\"" % (icc[0] if icc else "none"))
    g18 = imaging.Profile.rgb(imaging.SRGB_PRIMARIES, imaging.Curve.gamma(1.8), "sRGB primaries, gamma 1.8")
    with open(os.path.join(folder, "gamma18.icc"), "wb") as f:
        f.write(g18.icc)
    h = imaging.profile_header(g18.icc)
    lines.append("color: gamma18.icc, version %d.%d, %s %s, %d bytes"
                 % (h.version[0], h.version[1], h.cls, h.space.rstrip(), len(g18.icc)))

BROWSER_PICTURES = (("a.png", 96, 64, 3), ("b.png", 48, 48, 5), ("c.png", 160, 90, 0), ("d.png", 80, 100, 11))
BROWSER_DATE = 1_767_225_600  # 2026-01-01 00:00 UTC; the files a day apart


def browser_pixel(s):
    return lambda x, y: (((x * x + y * s) % 256), ((x * s + y * y) % 256), (((x ^ y) * s) % 256), 255)


def editor_browser(out, lines):
    """The image browser (4b), in OUT_FOLDER/browser, which this section works in (as the current folder, given
    back at the end) so that every path it uses or prints is relative to it: pictures and a folder with fixed
    dates, listed and sorted by name, size and dimensions (from file details on worker threads), thumbnails made
    twice through a disk cache (decoded, then found on disk; the cache's file names are the MD5 of the relative
    path, a 0 byte and the bucket), and a save dialog driven headless: "b" typed over the offered name, which gives
    an existing b.png, the replace question answered Yes, the path and format printed."""
    folder = os.path.join(out, "browser")
    os.makedirs(os.path.join(folder, "pictures", "old"), exist_ok=True)
    old_cwd = os.getcwd()
    os.chdir(folder)
    try:
        _browser(lines)
    finally:
        os.chdir(old_cwd)


def _until(fn, n, timeout=30.0):
    """Polls `fn` until it has given `n` answers (each a list of them) or the time is up."""
    got, end = [], time.monotonic() + timeout
    while len(got) < n and time.monotonic() < end:
        a = fn()
        if a is None:
            time.sleep(0.005)
        else:
            got.append(a)
    return got


def _browser(lines):
    # the thumbnails' cache, emptied first (a run into the same folder again starts afresh)
    cache = browse.DiskCache("cache", 1 << 20)
    cache.remove()
    for i, (name, w, h, s) in enumerate(BROWSER_PICTURES):
        p = os.path.join("pictures", name)
        imaging.save(p, picture(w, h, browser_pixel(s)))
        t = BROWSER_DATE + 86_400 * i
        os.utime(p, (t, t))
    f = browse.Folder("pictures")

    def shown():
        return ", ".join(e.name + "/" if e.kind == "folder" else e.name for e in f)

    lines.append("browser: by name: %s" % shown())
    f.sort("size")
    lines.append("browser: by size: %s (%s bytes)" % (shown(), ", ".join(str(e.size) for e in f
                                                                          if e.kind != "folder")))
    # the dimensions come from each file's details, read on worker threads
    files = [e for e in f if e.kind != "folder"]
    infos = browse.Infos(2)
    for e in files:
        infos.request(e.key, f.path_of(e.key))
    dims = dict(_until(infos.poll, len(files)))
    infos.close()
    for k, info in dims.items():
        f.set_dims(k, *info.size)
    f.sort("dimensions")
    lines.append("browser: by dimensions: %s (%s)" % (shown(), ", ".join("%dx%d" % dims[e.key].size for e in f
                                                                         if e.kind != "folder")))
    # thumbnails through a disk cache, twice: each pass with a thumbnailer of its own (an empty memory cache)
    for which in ("first", "second"):
        t = browse.Thumbnailer(threads=2, disk="cache", disk_min_file=0)
        for e in files:
            t.request(e.key, f.path_of(e.key), 64)
        got = sorted((f[f.index_of(k)].name, info.source) for k, _, info in _until(t.poll, len(files)))
        t.close()
        lines.append("browser: thumbnails, %s pass: %s" % (which, ", ".join("%s %s" % g for g in got)))
    # each file is named by the MD5 of the picture's path as given, a 0 byte and the bucket (64 asked: 128)
    whose = {os.path.basename(cache.file_for(f.path_of(e.key), 128)): f.path_of(e.key) for e in files}
    cache.close()
    cached = sorted(os.listdir("cache"))
    lines.append("browser: cache: %d files" % len(cached))
    for c in cached:
        lines.append("browser:   %s %s 128" % (c, whose.get(c, "?").replace(os.sep, "/")))
    # a save dialog: the name typed over an existing file, the replace question answered Yes (Enter)
    here = os.path.realpath(".")
    u = ui.Ui(1000, 680)
    u.platform = "other"
    formats = [{"image": {"format": {"png": {}}}}, {"image": {"format": {"jpeg": {}}}}]
    d = browse.FileDialog(u, mode="save", name="Untitled", formats=formats,
                          browser={"folder": os.path.join(here, "pictures"), "watch_ms": 0, "system_places": []})
    d.open()

    def pump():
        got, quiet, end = None, 0, time.monotonic() + 20
        while quiet < 3 and time.monotonic() < end:
            u.layout()
            for e in iter(u.poll, None):
                got = d.handle(e) or got
            quiet = 0 if d.update() or d.busy else quiet + 1
            time.sleep(0.005)
        return got

    pump()
    name = d.parts.name
    lines.append("browser: save dialog offers \"%s\"" % u.text(name))
    u.type_text("b")
    u.key(keys.K_RETURN, True)
    u.key(keys.K_RETURN, False)
    if pump() is not None or d.overlay("confirm") is None:
        raise RuntimeError("the save dialog did not ask before replacing b.png")
    lines.append("browser: \"%s\" exists: asked to replace it" % u.text(name))
    u.key(keys.K_RETURN, True)
    u.key(keys.K_RETURN, False)
    r = pump()
    if r is None or r.kind != "saved":
        raise RuntimeError("the save dialog gave %r" % (r,))
    rel = os.path.relpath(r.paths[0], here).replace(os.sep, "/")
    lines.append("browser: saved %s as %s" % (rel, json.dumps(r.format)))
    d.close()



def _guide_list(doc):
    return ", ".join("%s %.2f" % (("v", g["vertical"]) if "vertical" in g else ("h", g["horizontal"]))
                     for g in doc.guides)


def editor_guides(src, out, control, threads, lines):
    """Guides, rulers, snapping and numbers (5a1): guides kept in the document (saved in a version 4 .bkimage and in
    a PSD, moved by a crop), the rulers' marks of a view, a guide dragged out of a ruler and snapped to the canvas's
    centre, a layer moved until its edge snaps to a guide, a free transform set by numbers, a crop box set by
    numbers with a ratio, and a colour sampled for the app."""
    folder = os.path.join(out, "guides")
    os.makedirs(folder, exist_ok=True)
    doc = src.copy()
    doc.history_on()
    doc.set_threads(threads)
    doc.guides = [{"vertical": 160}, {"horizontal": 100.5}, {"vertical": 40.25}]
    lines.append("guides: %s" % _guide_list(doc))
    path = os.path.join(folder, "guides.bkimage")
    doc.save(path, control=control)
    back = imaging.open_document(path, control=control).document
    lines.append("guides: read back from .bkimage: %s" % _guide_list(back))
    psd = os.path.join(folder, "guides.psd")
    warnings = doc.save_psd(psd, control=control)
    back = imaging.open_document(psd, control=control).document
    lines.append("guides: read back from PSD: %s (%d warnings)" % (_guide_list(back), len(warnings)))
    doc.crop(10, 20, 300, 180)
    lines.append("guides: after a crop at 10 20: %s" % _guide_list(doc))
    doc.undo()

    v = imaging.View(480, 300, scale=1.5)
    v.cache = doc.render_cache
    v.threads = threads
    v.set_zoom(1.25)
    v.update(doc)
    v.origin = (30, 45)
    for vertical, units in ((False, "pixels"), (True, "millimeters")):
        m = v.ruler_marks(doc, vertical=vertical, units=units)
        labels = " ".join("%s@%.1f" % (k.label, k.at) for k in m if k.major)
        lines.append("rulers: %s in %s, %d marks: %s" % ("left" if vertical else "top", units, len(m), labels))

    t = imaging.Tools(platform="other")
    t.options = "brightkiln tools 1\ngeneral.snap = true\nmove.auto_select = false\ncrop.ratio = 3:2\n"
    r = ToolRun(t, doc, v)
    # a vertical guide out of the left ruler, let go near the canvas's centre (x 160)
    t.guide_from_ruler(doc, v, True, v.to_screen(-20, 50))
    r.follow((-20, 50), (162, 50))
    r.line("ruler: %s" % _guide_list(doc), lines)
    # the sun moved left until an edge meets a guide
    r.tool("move", 2)
    b0 = doc.content_bounds(2)
    r.drag((248, 78), (210, 78))
    b1 = doc.content_bounds(2)
    r.line("move snapped: the sun's left edge from %d to %d" % (b0[0], b1[0]), lines)
    # a free transform set by numbers
    r.command("edit.free_transform")
    n = t.transform_numbers
    lines.append("numbers: centre %.2f %.2f, %.2f x %.2f, %.2f degrees" % (n.x, n.y, n.width, n.height, n.angle))
    t.set_transform_numbers(doc, v, n.x + 10, n.y, n.width * 1.5, -n.height, angle=30)
    n = t.transform_numbers
    lines.append("numbers: now %.2f %.2f, %.2f x %.2f, %.2f degrees, a rectangle: %s"
                 % (n.x, n.y, n.width, n.height, n.angle, "true" if n.rectangle else "false"))
    r.key(13)
    r.line("free transform", lines)
    # a colour sampled for the app (the foreground stays)
    t.sample_once(doc, v)
    r.click((150.5, 60.5))
    r.line("sampled", lines)
    # a crop box: drawn with the ratio, then set by numbers
    r.tool("crop", 1)
    r.drag((20, 20), (200, 90))
    (cx, cy), bw, bh, _a = t.crop_box
    lines.append("crop: drawn %d x %d at %.1f %.1f" % (bw, bh, cx, cy))
    t.set_crop_box(doc, v, (160, 100), 240, 160)
    r.key(13)
    w, h = doc.size
    r.line("crop: %d x %d, guides %s" % (w, h, _guide_list(doc)), lines)
    imaging.save(os.path.join(folder, "final.png"), doc.flatten(control=control))
    h = doc.history
    names = [s.name for s in h.steps[:h.undo_steps]]
    lines.append("guides: %d steps: %s" % (len(names), ", ".join(names)))
    v.close()
    t.close()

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
