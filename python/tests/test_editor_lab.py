"""The editor_lab demo: python/editor_lab.py, examples/editor_lab.c and examples/editor_lab.rs do the same work and
write the same files, byte for byte, whatever the thread count (the browser's section, 4b3b, too: its disk cache's
file names are the MD5 of paths relative to its folder, so they are the same on every machine). Each runs in its
own temporary folder (removed after)."""
import io
import os
import shutil
import subprocess
import sys

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")
FILES = {"document/flat.png", "document/part.png", "document/plain.png", "document/deep.png", "document/summary.txt",
         "files/scene.bkimage", "files/preview.png", "files/scene.jpg", "files/layers/01-sky.png",
         "files/layers/02-sun.png", "files/layers/03-stripes.png", "files/layers/04-far hill.png",
         "files/layers/05-near hill.png", "archive/lab.zip", "archive/copy.zip", "openraster/scene.ora",
         "openraster/flat.png", "psd/scene.psd", "psd/composite.png", "history/edited.png", "history/undone.png",
         "history/redone.png", "history/session.json", "history/played.png", "selection/selection.png",
         "selection/masked.png", "selection/session.json", "painting/painted.png", "painting/session.json",
         "geometry/turned.png", "geometry/redone.png", "geometry/session.json", "transforms/transformed.png",
         "transforms/redone.png", "transforms/session.json", "text/text.png", "text/text.bkimage",
         "text/session.json", "filters/filtered.png", "filters/preview.png", "filters/session.json",
         "view/zoom_33.png", "view/zoom_50.png", "view/zoom_100.png", "view/zoom_200.png", "view/zoom_800.png",
         "view/retina_200.png", "view/ants_0.png", "view/ants_3.png", "view/overlays.png", "view/changed.png",
         "view/level_2.png", "ui/view_menu.png", "ui/context.png", "ui/file_menu.png", "ui/shortcuts.txt",
         "ui/dialog.png", "ui/message.png", "ui/picker.png", "ui/thumbs.png", "ui/thumbs_end.png",
         "tools/gradient_open.png", "tools/turned.png", "tools/final.png",
         "color/p3.png", "color/linear.png", "color/linear.bkimage", "color/display_srgb.png",
         "color/export_srgb.png", "color/gamma18.icc", "browser/pictures/a.png", "browser/pictures/b.png",
         "browser/pictures/c.png", "browser/pictures/d.png", "browser/cache/08c554b3a2b77968a57f8458b1df3eed.png",
         "browser/cache/9adba80e1c57ab3f17cb3c7e8482f550.png", "browser/cache/ec47a27b92511486310a85abdcee6c5a.png",
         "browser/cache/f2f5d05ae94ee92123fca8efb41c5a2d.png", "guides/guides.bkimage", "guides/guides.psd",
         "guides/final.png"}

COLOR_LINES = ["color: working profile sRGB", "color: converted to Display P3, pixel 308 164 is [73, 131, 52, 255]",
               "color: in linear light, pixel 308 164 is [104, 133, 54, 255]", "color: linear.bkimage is version 3",
               "color: P3 234 51 35 shows as [255, 0, 0, 255] on an sRGB display",
               'color: export_srgb.png embeds "sRGB"', "color: gamma18.icc, version 4.4, mntr RGB, 552 bytes"]

BROWSER_LINES = [
    "browser: by name: old/, a.png, b.png, c.png, d.png",
    "browser: by size: old/, c.png, b.png, a.png, d.png (858, 969, 1624, 4023 bytes)",
    "browser: by dimensions: old/, b.png, a.png, d.png, c.png (48x48, 96x64, 80x100, 160x90)",
    "browser: thumbnails, first pass: a.png decoded, b.png decoded, c.png decoded, d.png decoded",
    "browser: thumbnails, second pass: a.png disk, b.png disk, c.png disk, d.png disk",
    "browser: cache: 4 files",
    "browser:   08c554b3a2b77968a57f8458b1df3eed.png pictures/a.png 128",
    "browser:   9adba80e1c57ab3f17cb3c7e8482f550.png pictures/c.png 128",
    "browser:   ec47a27b92511486310a85abdcee6c5a.png pictures/d.png 128",
    "browser:   f2f5d05ae94ee92123fca8efb41c5a2d.png pictures/b.png 128",
    'browser: save dialog offers "Untitled.png"',
    'browser: "b.png" exists: asked to replace it',
    'browser: saved pictures/b.png as {"image": {"format": {"png": {}}}}',
]

GUIDE_LINES = [
    "guides: v 160.00, h 100.50, v 40.25",
    "guides: read back from .bkimage: v 160.00, h 100.50, v 40.25",
    "guides: read back from PSD: v 160.00, h 100.50, v 40.25 (1 warnings)",
    "guides: after a crop at 10 20: v 150.00, h 80.50, v 30.25",
    "rulers: top in pixels, 27 marks: 0@20.0 100@145.0 200@270.0",
    "rulers: left in millimeters, 13 marks: 0@30.0 20@100.9 40@171.7",
    "tools: ruler: v 160.00, h 100.50, v 40.25, v 160.00: step add guide",
    "tools: move snapped: the sun's left edge from 201 to 160: step move",
    "numbers: centre 207.00 78.00, 94.00 x 94.00, 0.00 degrees",
    "numbers: now 217.00 78.00, 141.00 x -94.00, 30.00 degrees, a rectangle: true",
    "tools: free transform: step free transform",
    "tools: sampled: sampled 149 129 162 255",
    "crop: drawn 180 x 120 at 110.0 80.0",
    "tools: crop: 240 x 160, guides v 120.00, h 80.50, v 0.25, v 120.00: step crop",
    "guides: 5 steps: guides, add guide, move, free transform, crop",
]


VIEW_LINES = ["view: fitted at 0.7500, origin 0 5", "view: zoom 0.3333, origin 33 24",
              "view: zoom 0.5000, origin 20 16", "view: zoom 1.0000, origin -20 -8",
              "view: zoom 2.0000, origin -100 -56", "view: zoom 8.0000, origin -580 -344",
              "view: the centre shows canvas pixel 87 53", "view: scale 2, 480x320 pixels",
              "view: hiding the stripes redrew 1 of 12 chunks", "pyramid: 10 levels, level 2 is 80x50"]

UI_LINES = ["ui: 10 commands, 5 menus", "ui: opened &View (widget 15)", "ui: opened &Zoom (widget 18)",
            "ui: closed &Zoom (widget 18)", "ui: closed &View (widget 15)", "ui: command view.actual (widget 20)",
            "ui: command view.grid (widget 1)", "ui: command tool.brush (widget 4)", "ui: opened Canvas (widget 21)",
            "ui: closed Canvas (widget 21)", "ui: command view.grid (widget 23)", "ui: opened &File (widget 5)",
            "ui: opened &Recent (widget 9)", "ui: closed &Recent (widget 9)", "ui: closed &File (widget 5)",
            "ui: grid false, actual size true, fit false", "ui: save is now F2",
            "ui: refused at line 2: f2 collides with f2 of file.save in that scope"]
COLOUR_LINES = [
    "colours: changed (widget 37)",
    "colours: changed (widget 37)",
    "colours: clicked (widget 65)",
    "colours: dialog_closed 1 (widget 34)",
    "colours: fill 12336 37008 49344 65535 at 16 bits",
    "colours: as floats 0.188235 0.564706 0.752941 1.000000",
    "colours: recent #30309090c0c0",
    "colours: square 127 110 63 255",
    "colours: preset 40 110 210 200 (#286ed2c8)",
    "colours: 2 changes, 9 images owned",
]
THUMB_LINES = [
    "thumbs: grid 2, 4 columns, 12 asked for, 0 to 11",
    "thumbs: the even ones given: 6 copies, 59136 bytes",
    "thumbs: the first copy 48x36 (image 0x80000000)",
    "thumbs: right, right, down: cursor 5, selection [5]",
    "thumbs: shift+down: cursor 9, selection [5 6 7 8 9]",
    "thumbs: right press on 6 (open menus: 1): cursor 6, selection [5 6 7 8 9]",
    "thumbs: budget 0: 12 copies, 117244 bytes",
    "thumbs: end: asked for 28 29 30 31 32 33 34 35 36 37 38 39",
    "thumbs: end given: 12 copies, 136748 bytes",
    "thumbs: end: cursor 39, selection [39]",
    "thumbs: 5 selection changes, 12 images owned",
]
DIALOG_LINES = [
    "dialogs: properties 5 (body 6), 0 dialogs open",
    "dialogs: focus on 9 inside 5",
    "dialogs: changed (widget 9)",
    "dialogs: changed (widget 10)",
    "dialogs: changed (widget 12)",
    "dialogs: changed (widget 12)",
    "dialogs: changed (widget 12)",
    "dialogs: clicked (widget 13)",
    "dialogs: dialog_response 1 (widget 5)",
    "dialogs: 2 open, focus on 20",
    "dialogs: clicked (widget 20)",
    "dialogs: dialog_closed 3 (widget 15)",
    "dialogs: question gone true",
    "dialogs: dialog_closed 3 (widget 5)",
    "dialogs: dialog_closed 1 (widget 23)",
    "dialogs: message 23 closed, focus back on 4, 0 open",
    "dialogs: Name: Morning sun",
    "dialogs: Visible: false",
    "dialogs: Opacity: 85.0",
]

FILTER_LINES = ["select a soft ellipse: selection 256x156 at 32,22", "blur the sky: 2 tiles",
                "smooth the far hill's mask: 2 tiles", "sharpen and brighten the sun: 2 tiles",
                "preview the near hill's median, then a blur instead", "preview: done, 2 of 2 tiles",
                "apply the preview: 2 tiles",
                "steps: select ellipse, feather selection, gaussian blur, median, filter, gaussian blur",
                "undone twice, redone once: 5 to undo"]


def tree(folder):
    files = {}
    for here, _, names in os.walk(folder):
        for n in names:
            rel = os.path.relpath(os.path.join(here, n), folder).replace(os.sep, "/")
            with open(os.path.join(here, n), "rb") as f:
                files[rel] = f.read()
    return files


def run_python(out, *args):
    r = subprocess.run([sys.executable, os.path.join(ROOT, "python", "editor_lab.py"), str(out), *args],
                       capture_output=True, text=True, timeout=300)
    assert r.returncode == 0, r.stderr
    return r.stdout


@pytest.fixture(scope="module")
def python_files(tmp_path_factory):
    out = tmp_path_factory.mktemp("editor_lab_py")
    stdout = run_python(out)
    yield tree(out), stdout
    shutil.rmtree(out, ignore_errors=True)


TOOL_LINES = [
    "tools: view at 1.0000, 4 options",
    "tools: marquee 40 30 80 60: step select rectangle",
    "tools: move: step move selected, step deselect",
    "tools: free transform: step free transform",
    "tools: brush 82 points, pressure 0.051 to 0.866: step brush",
    "tools: eraser end (eraser): step eraser",
    "tools: fill: step fill",
    "tools: gradient: step gradient",
    "tools: eyedropper: picked 149 132 175 255",
    'tools: text: text wanted for 0 at 20.00 20.00 (""), step add text, layer 8',
    "tools: crop to 304x188: step crop",
    "tools: turned 30.0, mirrored, 1 overlay shapes",
    "tools: 10 steps: select rectangle, move selected, deselect, free transform, brush, eraser, fill, gradient, "
    "add text, crop",
    "tools: played back: the same document",
]


def test_the_python_demo_writes_every_file(python_files):
    files, stdout = python_files
    assert set(files) == FILES
    summary = files["document/summary.txt"].decode().splitlines()
    assert summary[0] == "canvas 320x200, 8-bit, 7 layers"
    assert '3 pixels "stripes" multiply 0.500 clipped' in summary
    assert "renderer: 4 tiles drawn, 2 kept" in summary
    ora = summary.index("reopened: OpenRaster, 5 layers, 16-bit, 0 warnings")  # OpenRaster's lines follow (1b2b)
    tail, summary = summary[ora - 4:], summary[:ora - 4]
    assert summary[-9] == "deep: 16-bit"
    assert summary[-8].startswith("scene.bkimage: ") and summary[-8].endswith(" bytes, read back equal")
    assert summary[-7:-4] == ["preview: 256x160", 'imported flat.png: 1 layer "Background", 320x200, 8-bit',
                              "layers: 5 files"]
    assert summary[-4].startswith("lab.zip: 10 entries, ")
    assert summary[-3:-1] == ["read back: 8 files match", "safe paths: 10 of 10"]
    assert summary[-1].startswith("copy.zip: 9 entries, ")
    assert tail[0].startswith("scene.ora: ") and tail[0].endswith(" bytes, 3 warnings")
    psd = tail.index("reopened: PSD, 6 layers, 16-bit, 0 warnings")  # PSD's lines follow (1b3b)
    tail, psd_lines = tail[:psd - 4], tail[psd - 4:]
    sel = next(i for i, l in enumerate(psd_lines) if l.startswith("ellipse: "))  # the selections' lines (2b)
    psd_lines, sel_lines = psd_lines[:sel], psd_lines[sel:]
    paint = next(i for i, l in enumerate(sel_lines) if l.startswith("brush: "))  # painting's lines (2c1)
    sel_lines, paint_lines = sel_lines[:paint], sel_lines[paint:]
    geom = next(i for i, l in enumerate(paint_lines) if l.startswith("selection bounds: "))  # geometry's (2d1)
    paint_lines, geom_lines = paint_lines[:geom], paint_lines[geom:]
    xf = next(i for i, l in enumerate(geom_lines) if l.startswith("move the sun: "))  # layer transforms' (2d2)
    geom_lines, xf_lines = geom_lines[:xf], geom_lines[xf:]
    tx = next(i for i, l in enumerate(xf_lines) if l.startswith("add a title: "))  # text layers' (2d3)
    xf_lines, text_lines = xf_lines[:tx], xf_lines[tx:]
    assert text_lines[:10] == ["add a title: shows 120x54 at 100,16", "add a note, skewed: shows 78x15 at 221,158",
                               "edit the title: 2 lines, 24 carets", "move the note: shows 78x15 at 215,162",
                               "flip the title: shows 155x68 at 83,20", "turn the canvas: 200x320, 47516 bytes kept",
                               "rasterize the note: pixels",
                               "steps: add text, add text, edit text, move, flip layer horizontal, rotate canvas 90, "
                               "rasterize",
                               "undone twice, redone once: 6 to undo",
                               "text.bkimage: version 5, reads back as the same document"]
    fl = next(i for i, l in enumerate(text_lines) if l.startswith("select a soft ellipse: "))  # filters' (2e)
    text_lines, filter_lines = text_lines[:fl], text_lines[fl:]
    assert text_lines[10].endswith(" bytes, 10 entries") and text_lines[11:] == ["played back: the same document"]
    vl = next(i for i, l in enumerate(filter_lines) if l.startswith("view: "))  # the canvas view's (3a)
    filter_lines, view_lines = filter_lines[:vl], filter_lines[vl:]
    assert filter_lines[:-2] == FILTER_LINES, filter_lines
    assert filter_lines[-2].endswith(" bytes, 9 entries") and filter_lines[-1] == "played back: the same document"
    ul = next(i for i, l in enumerate(view_lines) if l.startswith("ui: "))  # the editor's UI's (3b)
    view_lines, ui_lines = view_lines[:ul], view_lines[ul:]
    dl = next(i for i, l in enumerate(ui_lines) if l.startswith("dialogs: "))  # the editor's dialogs (3b2)
    ui_lines, dialog_lines = ui_lines[:dl], ui_lines[dl:]
    cl = next(i for i, l in enumerate(dialog_lines) if l.startswith("colours: "))  # the editor's colours (3b2b)
    dialog_lines, colour_lines = dialog_lines[:cl], dialog_lines[cl:]
    tl = next(i for i, l in enumerate(colour_lines) if l.startswith("thumbs: "))  # the browser grid (3b3)
    colour_lines, thumb_lines = colour_lines[:tl], colour_lines[tl:]
    ol = next(i for i, l in enumerate(thumb_lines) if l.startswith("tools: "))  # the tool controller (3c3, 3c4)
    thumb_lines, tool_lines = thumb_lines[:ol], thumb_lines[ol:]
    kl = next(i for i, l in enumerate(tool_lines) if l.startswith("color: "))  # colour management (4a4)
    tool_lines, color_lines = tool_lines[:kl], tool_lines[kl:]
    bl = next(i for i, l in enumerate(color_lines) if l.startswith("browser: "))  # the image browser (4b3b)
    color_lines, browser_lines = color_lines[:bl], color_lines[bl:]
    gl = next(i for i, l in enumerate(browser_lines) if l.startswith("guides: "))  # guides, rulers, snapping (5a1)
    browser_lines, guide_lines = browser_lines[:gl], browser_lines[gl:]
    assert guide_lines == GUIDE_LINES, guide_lines
    assert browser_lines == BROWSER_LINES, browser_lines
    assert color_lines == COLOR_LINES, color_lines
    assert tool_lines == TOOL_LINES, tool_lines
    assert thumb_lines == THUMB_LINES, thumb_lines
    assert colour_lines == COLOUR_LINES, colour_lines
    assert dialog_lines == DIALOG_LINES, dialog_lines
    assert view_lines == VIEW_LINES, view_lines
    assert ui_lines == UI_LINES, ui_lines
    assert xf_lines[:11] == ["move the sun: shows 94x94 at 161,56", "move the stripes with it: shows 96x96 at 160,55",
                             "turn the stripes: shows 96x96 at 160,55", "flip the hills: shows 320x60 at 0,140",
                             "move the far hill's mask: shows 319x60 at 41,140", "tilt the sky: shows 336x224 at 0,-8",
                             "near hill in perspective: shows 320x55 at 0,145",
                             "move a part of the sky: selection 80x50 at 50,30", "squeeze it: selection 82x52 at 49,29",
                             "move the selection: selection 82x52 at 39,34",
                             "scale the selection: selection 123x78 at 58,51"]
    assert xf_lines[11] == ("steps: move, move, rotate layer 90, flip layer horizontal, move, free transform, "
                            "free transform, select rectangle, move selection contents, transform selection contents, "
                            "move selection, transform selection")
    assert xf_lines[12] == "kept: 64, 64, 64, 64, 64, 256323, 77129, 64, 293536, 293536, 64064, 64064"
    assert xf_lines[13] == "undone three times, redone once: 10 to undo"
    assert xf_lines[14].endswith(" bytes, 16 entries") and xf_lines[15] == "played back: the same document"
    assert geom_lines[:8] == ["selection bounds: 160x121 at 60,20", "crop with a margin: 340x212, 64064 bytes kept",
                              "crop to the selection: 160x121, 602103 bytes kept",
                              "canvas size: 200x141, 19424 bytes kept", "rotate 90: 141x200, 64 bytes kept",
                              "flip horizontal: 141x200, 64 bytes kept", "rotate 15: 189x230, 137135 bytes kept",
                              "image size: 150x160, 275357 bytes kept"]
    assert geom_lines[8] == ("steps: select ellipse, crop, crop, canvas size, rotate canvas 90, "
                             "flip canvas horizontal, rotate canvas, image size")
    assert geom_lines[9] == "undone three times, redone once: 141x200"
    assert geom_lines[10].endswith(" bytes, 12 entries") and geom_lines[11] == "played back: the same document"
    assert paint_lines[0] == "brush: 2 tiles, the layer now 512x512 at -192,-224"
    assert paint_lines[1:4] == ["eraser, 2 points: 1 tiles", "eraser, 3 points: 1 tiles", "eraser, 2 points: 2 tiles"]
    assert paint_lines[8:11] == ["fill: 1 tiles", "gradient: 2 tiles", "shapes: 2 tiles"]
    assert paint_lines[11] == ("steps: select ellipse, add layer, brush, eraser, clone stamp, brush, brush, fill, "
                               "gradient, rectangle, ellipse, polygon, line")
    assert paint_lines[12].endswith(" bytes, 13 entries, with hashes")
    assert paint_lines[-1] == "played back: the same document"
    assert [l.split(":")[0] for l in sel_lines[:6]] == ["ellipse", "add rectangle", "subtract lasso", "add wand",
                                                        "grow 4", "feather 3"]
    assert sel_lines[6:8] == ["selecting changed 0 tiles", "warm masked by the selection: 2 tiles changed"]
    assert sel_lines[8] == ("steps: select ellipse, select rectangle, lasso, magic wand, grow selection, "
                            "feather selection, selection to mask")
    assert sel_lines[-1] == "played back: the same document"
    assert tail[-1] == "flattened: the same pixels"
    assert psd_lines[0].startswith("scene.psd: ") and psd_lines[0].endswith(" bytes, 3 warnings")
    assert psd_lines[-2:] == ["flattened: different pixels", "composite: PSD, 320x200, 0 warnings"]
    # psd-tools (a test-only reference) reads the PSD file and its layers
    try:
        from psd_tools import PSDImage
    except ImportError:
        PSDImage = None
    if PSDImage is not None:
        p = PSDImage.open(io.BytesIO(files["psd/scene.psd"]))
        assert p.size == (320, 200) and p.depth == 16
        assert [l.name for l in p] == ["sky", "sun", "stripes", "hills"]
        assert p.topil() is not None
    # Python's zipfile reads the OpenRaster file: mimetype first and stored, every file stack.xml names there
    import xml.etree.ElementTree as ET
    import zipfile
    with zipfile.ZipFile(io.BytesIO(files["openraster/scene.ora"])) as z:
        assert z.testzip() is None
        first = z.infolist()[0]
        assert first.filename == "mimetype" and first.compress_type == zipfile.ZIP_STORED
        assert z.read("mimetype") == b"image/openraster"
        root = ET.fromstring(z.read("stack.xml"))
        assert (root.tag, root.get("w"), root.get("h")) == ("image", "320", "200")
        assert all(l.get("src") in z.namelist() for l in root.iter("layer"))
    # Python's zipfile reads the archive and its copy (1b2a)
    import zipfile
    with zipfile.ZipFile(io.BytesIO(files["archive/lab.zip"])) as z:
        assert z.testzip() is None
        assert z.read("files/scene.bkimage") == files["files/scene.bkimage"]
        assert z.getinfo("notes/über.txt").comment == b"a note"
    with zipfile.ZipFile(io.BytesIO(files["archive/copy.zip"])) as z:
        assert z.testzip() is None and "notes/uber.txt" in z.namelist()
    assert "editor_lab: done" in stdout


def test_the_thread_count_changes_nothing(python_files, tmp_path):
    run_python(tmp_path / "one", "--threads", "1")
    assert tree(tmp_path / "one") == python_files[0]


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = tmp_path / "editor_lab"
    build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-I" + os.path.join(ROOT, "include"),
                            os.path.join(ROOT, "examples", "editor_lab.c"), "-L" + LIB, "-lbrightkiln", "-o",
                            str(exe)], capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), str(tmp_path / "c"), "--threads", "2"], capture_output=True, text=True, env=env,
                       timeout=300)
    assert r.returncode == 0, r.stdout + r.stderr
    files = tree(tmp_path / "c")
    assert set(files) == FILES
    assert [n for n in files if files[n] != python_files[0][n]] == []


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile without default features (a release build without them would replace the library the
    # other tests load)
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example", "editor_lab", "--",
                        str(tmp_path / "rust")], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    files = tree(tmp_path / "rust")
    assert set(files) == FILES
    assert [n for n in files if files[n] != python_files[0][n]] == []
