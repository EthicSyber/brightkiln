"""The documentation is tested: every example runs, every link resolves, and every public name is described.

Python examples in docs/*.md and README.md are run in a subprocess by docs_runner.py, in a temporary directory
that holds the font the examples load. Tags after the language say what an example needs:

    ```python           runs anywhere
    ```python window    opens a window (needs a display)
    ```python gpu       needs a GPU (or the software fallback)
    ```python sound     plays through the default sound output (a silent one here), and may read jump.wav and song.ogg
    ```python no-run    shown but never run (a fragment)
    ```c                compiled against the built library and run; the same tags (a window's loops get a frame
                        budget from tests/c/doc_budget.h, and the header's BK_WINDOW and BK_GPU are defined)

BRIGHTKILN_REQUIRE_GPU and BRIGHTKILN_REQUIRE_DISPLAY turn a missing GPU or display into a failure instead of
a skip, BRIGHTKILN_REQUIRE_CC a missing C compiler or library (CI's docs job sets all three)."""
import inspect
import os
import re
import shutil
import subprocess
import sys

import pytest

import brightkiln as bk
from brightkiln import actions, audio, browse, camera, collide, compress, data, ecs, editor, gamepad, gpu, imaging, num, particles, platform, text, tiles, ui, unicode, web

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
DOCS = os.path.join(ROOT, "docs")
RUNNER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "docs_runner.py")
FONT = os.path.join(ROOT, "tests", "assets", "DejaVuSans.ttf")
KNOWN_TAGS = {"window", "gpu", "sound", "no-run"}
SOUNDS = {"jump.wav": "tone_pcm16.wav", "song.ogg": "stereo_44k.ogg"}  # what examples call them, and which they are
FENCE = re.compile(r"^```(\w+)([^\n]*)\n(.*?)^```", re.M | re.S)


def doc_files():
    return sorted(f for f in os.listdir(DOCS) if f.endswith(".md"))


def examples():
    # docs/*.md, then the README (one level up)
    for name in doc_files() + [os.path.join(os.pardir, "README.md")]:
        text = open(os.path.join(DOCS, name), encoding="utf-8").read()
        for m in FENCE.finditer(text):
            lang, tags, code = m.group(1), m.group(2).split(), m.group(3)
            if lang in ("python", "c"):
                yield pytest.param(name, lang, tags, code, id=f"{name}:{text[:m.start()].count(chr(10)) + 1}:{lang}")


ALL = list(examples())
RUNNABLE = [p for p in ALL if "no-run" not in p.values[2]]


def _skip_or_fail(reason, require_env):
    if os.environ.get(require_env):
        pytest.fail(f"{reason} (and {require_env} is set)")
    pytest.skip(reason)


def test_the_examples_were_found():
    """Guards against the extraction quietly finding nothing."""
    tutorial = [p for p in ALL if p.values[0] == "tutorial.md" and p.values[1] == "python"]
    assert len(tutorial) >= 15, f"expected the tutorial's 15 Python examples, found {len(tutorial)}"
    assert any(p.values[1] == "c" for p in ALL), "expected at least one C example"
    for p in ALL:
        assert set(p.values[2]) <= KNOWN_TAGS, f"unknown tag in {p.id}: {p.values[2]}"


@pytest.mark.parametrize("doc,lang,tags,code", RUNNABLE)
def test_example_runs(doc, lang, tags, code, tmp_path):
    if "gpu" in tags and not (gpu.HAS_GPU and gpu.is_available()):
        _skip_or_fail("no GPU is available here", "BRIGHTKILN_REQUIRE_GPU")
    if "window" in tags:
        if not (os.environ.get("DISPLAY") or sys.platform == "darwin"):
            _skip_or_fail("no display is available here (try xvfb-run)", "BRIGHTKILN_REQUIRE_DISPLAY")
        if "gpu" in tags and not gpu.HAS_WINDOW:
            _skip_or_fail("the library has no GPU window support", "BRIGHTKILN_REQUIRE_GPU")
    shutil.copy(FONT, tmp_path / "DejaVuSans.ttf")
    if "sound" in tags:
        for name, asset in SOUNDS.items():
            shutil.copy(os.path.join(ROOT, "tests", "assets", "audio", asset), tmp_path / name)
    if lang == "c":
        return run_c_example(code, tmp_path, tags)
    script = tmp_path / "example.py"
    script.write_text(code, encoding="utf-8")
    r = subprocess.run([sys.executable, RUNNER, str(script)], cwd=tmp_path, capture_output=True, text=True, timeout=120)
    if r.returncode != 0 and "window" in tags and "could not open" in r.stderr:
        _skip_or_fail(f"a window could not be opened here: {r.stderr.strip().splitlines()[-1]}", "BRIGHTKILN_REQUIRE_DISPLAY")
    assert r.returncode == 0, f"{doc} example failed:\n{r.stderr}"


def run_c_example(code, tmp_path, tags=()):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    libdir = os.path.join(ROOT, "target", "release")
    has_lib = any(os.path.exists(os.path.join(libdir, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        _skip_or_fail("needs a C compiler and a built libbrightkiln (cargo build --release)", "BRIGHTKILN_REQUIRE_CC")
    (tmp_path / "prog.c").write_text(code, encoding="utf-8")
    extra = ["-DBK_HTML"] + (["-DBK_GPU"] if "gpu" in tags else [])
    extra += ["-DBK_WINDOW"] if "window" in tags else []
    extra += ["-DBK_AUDIO=1"] if "sound" in tags else []
    if "window" in tags or "sound" in tags:
        extra += ["-include", os.path.join(ROOT, "tests", "c", "doc_budget.h")]
    build = subprocess.run(
        [cc, "-Wall", "-Wextra", "-Werror", *extra, f"-I{os.path.join(ROOT, 'include')}", "prog.c", f"-L{libdir}", "-lbrightkiln", "-lm", "-o", "prog"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
    )
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=libdir, DYLD_LIBRARY_PATH=libdir)
    run = subprocess.run([str(tmp_path / "prog")], cwd=tmp_path, stdin=subprocess.DEVNULL, capture_output=True, text=True, env=env,
                         timeout=60)
    if run.returncode != 0 and "window" in tags and "could not open" in run.stderr:
        _skip_or_fail(f"a window could not be opened here: {run.stderr.strip().splitlines()[-1]}", "BRIGHTKILN_REQUIRE_DISPLAY")
    assert run.returncode == 0, f"the C example exited with {run.returncode}:\n{run.stdout}{run.stderr}"


# Every C function must be named in docs/c-api.md or docs/audio.md (scripts/check_c_docs.py).
C_DOCUMENTED = ("bk_",)


def test_the_c_api_docs_name_every_function():
    sys.path.insert(0, os.path.join(ROOT, "scripts"))
    try:
        import check_c_docs
    finally:
        sys.path.pop(0)
    missing = check_c_docs.undocumented(C_DOCUMENTED, ROOT)
    assert not missing, f"C functions not named in docs/c-api.md or docs/audio.md: {missing}"


# The guides that show Rust, C and Python side by side: a section with an example has one in each language.
GUIDES = ["audio.md", "compress.md", "editor.md", "imaging.md", "numerics.md", "text.md"]
# Sections that do not, and why. An entry no longer needed fails the test, so the list only says what is true.
NOT_IN_EVERY_LANGUAGE = {
    ("audio.md", "MP3 notes"): "about two of the test files; decoding is the same from C and Python",
}


def sections(text):
    """``(heading, languages)`` of each section, `#` lines inside examples left alone."""
    found, fence = [("", set())], False
    for line in text.splitlines():
        if line.startswith("```"):
            fence = not fence
            if fence:
                found[-1][1].add(re.match(r"\w*", line[3:]).group(0))
        elif not fence and re.match(r"#{2,6} ", line):
            found.append((line.lstrip("#").strip(), set()))
    return found


def test_the_guides_show_every_language():
    wanted = {"rust", "c", "python"}
    lacking = {}
    for doc in GUIDES:
        for heading, languages in sections(open(os.path.join(DOCS, doc), encoding="utf-8").read()):
            if languages & wanted and not languages >= wanted:
                lacking[(doc, heading)] = sorted(wanted - languages)
    unlisted = {k: v for k, v in lacking.items() if k not in NOT_IN_EVERY_LANGUAGE}
    assert not unlisted, f"guide sections with an example but not in every language: {unlisted}"
    done = [k for k in NOT_IN_EVERY_LANGUAGE if k not in lacking]
    assert not done, f"these have every language now; take them out of NOT_IN_EVERY_LANGUAGE: {done}"


# The tutorial in each language.
TUTORIALS = {"tutorial.md": "python", "tutorial-rust.md": "rust", "tutorial-c.md": "c"}


def test_the_tutorials_have_the_same_chapters():
    """The same headings at the same levels in the same order, and an example in the same sections."""
    def outline(doc):
        text = open(os.path.join(DOCS, doc), encoding="utf-8").read()
        levels = [len(m.group(1)) for m in re.finditer(r"^(#{2,6}) ", FENCE.sub("", text), re.M)]
        parts = sections(text)[1:]  # (after the page's title and what comes before the first heading)
        assert len(levels) == len(parts) and len(parts) > 10, f"{doc}: the headings were not found"
        return [(level, heading, TUTORIALS[doc] in languages) for level, (heading, languages) in zip(levels, parts)]

    python = outline("tutorial.md")
    for doc in ("tutorial-rust.md", "tutorial-c.md"):
        other = outline(doc)
        for there, here in zip(python, other):
            assert here == there, f"{doc} has {here} where tutorial.md has {there} (level, heading, has an example)"
        assert len(other) == len(python), f"only one has these: {(other[len(python):] or python[len(other):])}"


def anchors(text):
    """The anchors GitHub gives a page's headings."""
    found, counts, fence = set(), {}, False
    for line in text.splitlines():
        if line.startswith("```"):
            fence = not fence
        m = None if fence else re.match(r"#{1,6} (.*)", line)
        if m:
            words = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", m.group(1)).replace("`", "").strip().lower()
            slug = re.sub(r"[^\w\- ]", "", words).replace(" ", "-")
            n = counts.get(slug, 0)
            counts[slug] = n + 1
            found.add(f"{slug}-{n}" if n else slug)
    return found


# The pages outside docs/ whose links are checked too.
OTHER_PAGES = ("README.md", "ROADMAP.md", os.path.join("demos", "README.md"), "CLAUDE.md", os.path.join("dev", "plan.md"))


def test_links_to_headings_resolve():
    files = [os.path.join(DOCS, f) for f in doc_files()] + [os.path.join(ROOT, f) for f in OTHER_PAGES]
    broken = []
    for path in files:
        text = FENCE.sub("", open(path, encoding="utf-8").read())
        for target in re.findall(r"\[[^\]]*\]\(([^)\s]*#[^)\s]+)\)", text):
            file_part, anchor = target.split("#", 1)
            to = os.path.normpath(os.path.join(os.path.dirname(path), file_part)) if file_part else path
            if re.match(r"^https?:", target) or not to.endswith(".md") or not os.path.exists(to):
                continue  # (a missing file is test_relative_links_resolve's)
            if anchor not in anchors(open(to, encoding="utf-8").read()):
                broken.append(f"{os.path.relpath(path, ROOT)} -> {target}")
    assert not broken, broken


def test_the_docs_use_no_old_c_names():
    """Names that are gone, and those kept as `#define`s for one version, appear only where the C guide says what they became."""
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    # the deprecated names at the header's end (cbindgen.toml's trailer), when a version has any
    old = re.findall(r"^#define (\w+) (?:bk|BK|Bk)\w+$", header.partition("Deprecated names, kept")[2], re.M)
    # and names that are gone for good, which nothing in the header lists any more
    gone = r"\b(?:BK_UI_MOD_\w+|bk_(?:particleset|tilelayer|tilecollider|soundboard|img_control)_\w+|\w+_draw_particleset|BkImgControl)\b"
    used = []
    for name in doc_files() + [os.path.join(os.pardir, "README.md")]:
        text = open(os.path.join(DOCS, name), encoding="utf-8").read()
        if name == "c-api.md":
            text = re.sub(r"^- \*\*Naming\.\*\*.*?(?=^- )", "", text, flags=re.M | re.S)
        used += [f"{name}: {n}" for n in old + re.findall(gone, text) if re.search(rf"\b{n}\b", text)]
    assert not used, used


def split_arguments(text):
    """The arguments of a call, at the commas outside brackets."""
    parts, depth, part = [], 0, ""
    for ch in text:
        depth += (ch in "([{") - (ch in ")]}")
        if ch == "," and depth == 0:
            parts.append(part)
            part = ""
        else:
            part += ch
    return [p for p in parts + [part] if p.strip() not in ("", "void")]


def calls(text):
    """``(name, arguments)`` of each ``bk_...(...)``, its strings and comments taken out first."""
    text = re.sub(r"/\*.*?\*/", " ", text, flags=re.S)
    text = re.sub(r'"(?:[^"\\\n]|\\.)*"', "0", text)
    for m in re.finditer(r"\b(bk_\w+)\(", text):
        depth, end = 1, m.end()
        while depth and end < len(text):
            depth += (text[end] == "(") - (text[end] == ")")
            end += 1
        yield m.group(1), split_arguments(text[m.end():end - 1])


def test_the_docs_calls_match_the_header():
    """C calls written in the text, and in blocks that are not compiled, have the arguments the header has. (`c`
    blocks are compiled; `bk_x` alone, and `bk_x(...)`, say nothing of them.)"""
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    declared = {n: len(args) for n, args in calls(header)}
    wrong = []
    for name in doc_files() + [os.path.join(os.pardir, "README.md")]:
        text = re.sub(r"^```c\b.*?^```", "", open(os.path.join(DOCS, name), encoding="utf-8").read(), flags=re.M | re.S)
        for call, args in calls(text):
            if call not in declared:
                wrong.append(f"{name}: {call} is not in the header")
            elif "..." not in " ".join(args) and len(args) != declared[call]:
                wrong.append(f"{name}: {call}({', '.join(' '.join(a.split()) for a in args)}) takes {declared[call]}")
    assert not wrong, "\n".join(wrong)


def test_relative_links_resolve():
    files = [os.path.join(DOCS, f) for f in doc_files()] + [os.path.join(ROOT, f) for f in OTHER_PAGES]
    broken = []
    for path in files:
        # (what is in a block of code is no link: a program there can write Markdown of its own)
        text = re.sub(r"^```.*?^```", "", open(path, encoding="utf-8").read(), flags=re.S | re.M)
        for target in re.findall(r"\[[^\]]*\]\(([^)\s]+)\)", text):
            if re.match(r"^(https?:|mailto:|#)", target):
                continue
            file_part = target.split("#")[0]
            if file_part and not os.path.exists(os.path.normpath(os.path.join(os.path.dirname(path), file_part))):
                broken.append(f"{os.path.relpath(path, ROOT)} -> {target}")
    assert not broken, broken


PUBLIC = [
    ("Surface", bk.Surface), ("Font", bk.Font), ("Clock", bk.Clock), ("draw", bk.draw), ("image", bk.image),
    ("display", bk.display), ("event", bk.event), ("key", bk.key), ("mouse", bk.mouse), ("Context", gpu.Context), ("Canvas", gpu.Canvas),
    ("Image", gpu.Image), ("Window", gpu.Window), ("Scheduler", bk.Scheduler), ("Timer", bk.Timer),
    ("SpriteSheet", bk.SpriteSheet), ("Animation", bk.Animation),
    ("AudioBuffer", audio.AudioBuffer), ("Mixer", audio.Mixer), ("Soundboard", audio.Soundboard), ("Pad", audio.Pad),
    ("AudioOutput", audio.AudioOutput), ("AudioStream", audio.AudioStream), ("Effect", audio.Effect), ("Filter", audio.Filter), ("Delay", audio.Delay),
    ("Reverb", audio.Reverb), ("Compressor", audio.Compressor), ("Distortion", audio.Distortion), ("Chorus", audio.Chorus),
    ("Gamepads", gamepad.Gamepads), ("VirtualPad", gamepad.VirtualPad), ("Actions", actions.Actions),
    ("Shape", collide.Shape), ("SpatialGrid", collide.SpatialGrid), ("SlideResult", collide.SlideResult),
    ("World", collide.World), ("Body", collide.Body),
    ("Camera", camera.Camera), ("TileLayer", tiles.TileLayer), ("TileSet", tiles.TileSet),
    ("TileCollider", tiles.TileCollider),
    ("Rng", particles.Rng), ("EmitterConfig", particles.EmitterConfig), ("Emitter", particles.Emitter),
    ("ParticleSet", particles.ParticleSet), ("Particle", particles.Particle), ("Style", particles.Style),
    ("Ui", ui.Ui), ("Size", ui.Size), ("Edges", ui.Edges), ("StateColors", ui.StateColors),
    ("WidgetStyle", ui.WidgetStyle), ("Theme", ui.Theme), ("UiNav", ui.UiNav), ("UiEvent", ui.UiEvent),
    ("DrawCmd", ui.DrawCmd), ("RowSource", ui.RowSource), ("ViewRow", ui.ViewRow), ("DockTarget", ui.DockTarget),
    ("PropertySource", ui.PropertySource), ("Property", ui.Property), ("PropValue", ui.PropValue), ("Anim", ui.Anim),
    ("ecs.World", ecs.World), ("ecs.Commands", ecs.Commands), ("ecs.Schedule", ecs.Schedule),
    ("ecs.SystemCtx", ecs.SystemCtx), ("ecs.Transform", ecs.Transform),
    ("ecs.PhysicsSync", ecs.PhysicsSync), ("ecs.AnimSync", ecs.AnimSync), ("ecs.EmitterSync", ecs.EmitterSync),
    ("ecs.CameraSync", ecs.CameraSync), ("ecs.SpriteDraw", ecs.SpriteDraw),
    ("ecs.EntityInspector", ecs.EntityInspector), ("ecs.Outliner", ecs.Outliner),
    ("ecs.EntityMap", ecs.EntityMap),
    ("data.Document", data.Document), ("data.Node", data.Node), ("data.Reader", data.Reader),
    ("data.Writer", data.Writer),
    ("compress.ZipReader", compress.ZipReader), ("compress.ZipWriter", compress.ZipWriter),
    ("imaging.Format", imaging.Format), ("Control", bk.Control), ("imaging.Raster", imaging.Raster),
    ("imaging.Meta", imaging.Meta), ("imaging.Animation", imaging.Animation), ("imaging.Pipeline", imaging.Pipeline),
    ("imaging.Batch", imaging.Batch), ("imaging.Report", imaging.Report),
    ("imaging.Document", imaging.Document), ("imaging.Layer", imaging.Layer), ("imaging.Renderer", imaging.Renderer),
    ("imaging.View", imaging.View), ("imaging.Profile", imaging.Profile), ("imaging.Transform", imaging.Transform),
    ("imaging.Curve", imaging.Curve),
    ("Array", num.Array), ("Npz", num.Npz), ("Chart", num.Chart), ("ChartLayout", num.ChartLayout),
    ("Generator", num.random.Generator), ("Noise", num.random.Noise), ("Distribution", num.stats.Distribution),
    ("Running", num.stats.Running), ("RunningQuantiles", num.stats.RunningQuantiles), ("Spline", num.interpolate.Spline),
    ("Bezier", num.interpolate.Bezier), ("BezierPath", num.interpolate.BezierPath),
    ("text.Style", text.Style), ("text.RichText", text.RichText), ("text.FontSet", text.FontSet),
    ("text.Layout", text.Layout),
]
# The shape kinds share Shape's methods (described once, under Shape.*): only what each adds needs its own heading.
COLLIDE_SHAPES = [("Rect", collide.Rect), ("Circle", collide.Circle), ("Segment", collide.Segment),
                  ("Polygon", collide.Polygon)]


def own_members(cls):
    return [n for n, m in vars(cls).items() if not n.startswith("_") and (callable(m) or isinstance(m, (property, classmethod)))]
AUDIO_FUNCTIONS = [n for n, f in vars(audio).items() if inspect.isfunction(f) and not n.startswith("_")
                   and f.__module__ == audio.__name__]


def public_members(obj):
    return [n for n, m in inspect.getmembers(obj) if not n.startswith("_") and (callable(m) or isinstance(m, property))]


def test_the_reference_describes_every_public_name():
    reference = open(os.path.join(DOCS, "reference.md"), encoding="utf-8").read()
    reference += open(os.path.join(DOCS, "keys.md"), encoding="utf-8").read()  # the key constants are listed there
    missing = [f"{label}.{n}" for label, obj in PUBLIC for n in public_members(obj) if f"{label}.{n}" not in reference]
    # The software Window has display's methods (described once, under display.*): only what it adds needs its own.
    missing += [f"bk.Window.{n}" for n in public_members(bk.Window)
                if f"bk.Window.{n}" not in reference and f"display.{n}" not in reference]
    for name in ["BrightkilnError", "Control", "Cancelled", "Event", "Clock", "Font", "Surface", "HAS_GPU", "HAS_WINDOW", "is_available", "default_context", "Scheduler", "Timer", "timer"]:
        if name not in reference:
            missing.append(name)
    missing += [f"audio.{n}" for n in AUDIO_FUNCTIONS if f"audio.{n}" not in reference]
    missing += [f"audio.{n}" for n in dir(audio) if n.isupper() and not n.startswith("_") and n != "POINTER" and f"audio.{n}" not in reference]
    pad_functions = [n for n, f in vars(gamepad).items() if inspect.isfunction(f) and not n.startswith("_")
                     and f.__module__ == gamepad.__name__]
    missing += [f"gamepad.{n}" for n in pad_functions if f"gamepad.{n}" not in reference]
    missing += [f"gamepad.{n}" for n in ("PadEvent", "PadInfo", "VirtualPad", "Gamepads") if f"gamepad.{n}" not in reference]
    missing += [n for n in dir(gamepad) if n.isupper() and not n.startswith("_") and n != "POINTER" and n not in reference]
    action_functions = [n for n, f in vars(actions).items() if inspect.isfunction(f) and not n.startswith("_")
                        and f.__module__ == actions.__name__]
    missing += [f"actions.{n}" for n in action_functions + ["Actions"] if f"actions.{n}" not in reference]
    missing += [f"actions.{n}" for n in dir(actions) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"actions.{n}" not in reference]
    missing += [f"{label}.{n}" for label, cls in COLLIDE_SHAPES for n in own_members(cls) if f"{label}.{n}" not in reference]
    missing += [f"collide.{n}" for n in ("Shape", "Rect", "Circle", "Segment", "Polygon", "Contact", "RayHit", "CastHit",
                                          "SpatialGrid", "SlideResult", "SlideHit", "MAX_POLYGON_POINTS", "live_handles",
                                          "World", "Body", "BodyContact", "ContactEvent")
                if f"collide.{n}" not in reference]
    missing += [n for n in ("camera.Camera", "camera.live_handles", "tiles.TileLayer", "tiles.TileSet",
                            "tiles.TileParseError", "tiles.tile_id", "tiles.tile_frame", "tiles.live_handles",
                            "tiles.TileCollider", "tiles.live_colliders")
                if n not in reference]
    missing += [n for n in ("particles.Rng", "particles.EmitterConfig", "particles.Emitter", "particles.ParticleSet",
                            "particles.Particle", "particles.Style", "particles.live_handles",
                            "particles.PresetParseError") if n not in reference]
    missing += [f"particles.{n}" for n in dir(particles) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"particles.{n}" not in reference]
    missing += [f"ui.{n}" for n in ("Ui", "Size", "Edges", "StateColors", "WidgetStyle", "Theme", "UiNav",
                                     "UiEvent", "DrawCmd", "NoSuchWidget", "ThemeParseError",
                                     "live_handles", "RowSource", "ViewRow", "DockTarget", "DockLayoutError",
                                     "PropertySource", "Property", "PropValue", "Anim") if f"ui.{n}" not in reference]
    missing += [f"ui.{n}" for n in dir(ui) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"ui.{n}" not in reference]
    missing += [f"ecs.{n}" for n in ("World", "Commands", "Schedule", "SystemCtx", "Transform", "ComponentType",
                                      "EventType", "EventCursor", "WorldTextError", "Name", "Transform2D",
                                      "GlobalTransform2D", "Velocity", "Sprite", "SpriteAnim", "Body", "Collider",
                                      "Emitter", "CameraFollow", "Spawned", "Destroyed", "ComponentAdded",
                                      "ComponentRemoved", "Contact", "AnimFinished", "VelocitySystem",
                                      "PropagateSystem", "draw_sprites") if f"ecs.{n}" not in reference]
    missing += [f"ecs.{n}" for n in dir(ecs) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"ecs.{n}" not in reference]
    data_functions = [n for n, f in vars(data).items() if inspect.isfunction(f) and not n.startswith("_")
                      and f.__module__ == data.__name__]
    missing += [f"data.{n}" for n in data_functions + ["DataError", "Pos", "Pairs", "Element", "Comment", "CData",
                                                       "Instruction", "Doctype", "Event", "Document", "Node",
                                                       "Reader", "Writer", "HtmlError", "HtmlReport"] if f"data.{n}" not in reference]
    missing += [f"data.{n}" for n in dir(data) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"data.{n}" not in reference]
    compress_functions = [n for n, f in vars(compress).items() if inspect.isfunction(f) and not n.startswith("_")
                          and f.__module__ == compress.__name__]
    missing += [f"compress.{n}" for n in compress_functions + ["CompressError", "ZipEntry", "ZipReader", "ZipWriter"]
                if f"compress.{n}" not in reference]
    missing += [f"num.{n}" for n, f in vars(num).items() if not n.startswith("_") and getattr(f, "__module__", "") == num.__name__
                and f"num.{n}" not in reference]
    for part in ("linalg", "fft", "random", "stats", "optimize", "integrate", "interpolate"):
        module = getattr(num, part)
        missing += [f"num.{part}.{n}" for n, f in vars(module).items() if not n.startswith("_")
                    and getattr(f, "__module__", "") == module.__name__ and f"num.{part}.{n}" not in reference]
    # imaging: every exported name (classes, records, functions, presets) and PixelFormat's own properties
    missing += [f"imaging.{n}" for n in imaging.__all__ if f"imaging.{n}" not in reference]
    missing += [f"browse.{n}" for n in browse.__all__ if f"browse.{n}" not in reference]
    missing += [f"text.{n}" for n in text.__all__ if f"text.{n}" not in reference]
    missing += [f"platform.{n}" for n in platform.__all__ if f"platform.{n}" not in reference]
    missing += [f"TimeZone.{n}" for n in dir(platform.TimeZone) if not n.startswith("_") and f"TimeZone.{n}" not in reference]
    missing += [f"FolderWatch.{n}" for n in dir(platform.FolderWatch)
                if not n.startswith("_") and f"FolderWatch.{n}" not in reference]
    missing += [f"web.{n}" for n in web.__all__ if f"web.{n}" not in reference]
    missing += [f"unicode.{n}" for n in unicode.__all__ if f"unicode.{n}" not in reference]
    missing += [f"editor.{n}" for n in editor.__all__ if f"editor.{n}" not in reference]
    for cls in (browse.Folder, browse.Infos, browse.Thumbnailer, browse.DiskCache, browse.FileDialog, browse.Browser):
        missing += [f"browse.{cls.__name__}.{n}" for n in public_members(cls)
                    if f"browse.{cls.__name__}.{n}" not in reference]
    missing += [f"imaging.PixelFormat.{n}" for n in own_members(imaging.PixelFormat)
                if f"imaging.PixelFormat.{n}" not in reference]
    missing += [f"tiles.{n}" for n in dir(tiles) if n.isupper() and not n.startswith("_") and n != "POINTER"
                and f"tiles.{n}" not in reference]
    for name in dir(bk):
        constant = name.isupper() and name != "POINTER" and not name.startswith(("_", "K_"))
        named_key = name.startswith("K_") and len(name) > 3
        if (constant or named_key) and name not in reference:
            missing.append(name)
    for letters_and_digits in ("K_a", "K_z", "K_0", "K_9"):
        if letters_and_digits not in reference:
            missing.append(letters_and_digits)
    for attribute in bk.Event.__slots__:
        if f"`{attribute}`" not in reference:
            missing.append(f"Event.{attribute}")
    assert not missing, f"docs/reference.md does not describe: {missing}"


def test_every_public_api_member_has_a_docstring():
    undocumented = [f"{label}.{n}" for label, obj in PUBLIC for n in public_members(obj) if not inspect.getdoc(getattr(obj, n))]
    undocumented += [f"{label}.{n}" for label, cls in COLLIDE_SHAPES for n in own_members(cls)
                     if not inspect.getdoc(getattr(cls, n))]
    # imaging's records are namedtuples: their docstring must be written, not the generated "Name(fields)"
    for n in imaging.__all__:
        doc = getattr(imaging, n).__doc__ if not isinstance(getattr(imaging, n), tuple) else "a preset"
        if not doc or doc.startswith(f"{n}("):
            undocumented.append(f"imaging.{n}")
    assert not undocumented, f"missing docstrings: {undocumented}"
