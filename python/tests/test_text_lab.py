"""The text_lab demo: python/text_lab.py, examples/text_lab.c and examples/text_lab.rs do the same work and write the
same files, byte for byte, with bk_sans alone and with a font file added (DejaVu Sans). Each runs in its own
temporary folder (removed after)."""
import os
import shutil
import subprocess
import sys

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")
DEJAVU = os.path.join(ROOT, "tests", "assets", "DejaVuSans.ttf")

FILES = {
    "styles.png", "styles.txt", "wrap/lines.txt", "hit/hit.png", "hit/hits.txt", "glyphs/own.png",
    "glyphs/engine.png", "glyphs/glyphs.txt", "unicode.txt", "ui/ui.png", "ui/labels.txt", "layers/text.bkimage",
    "layers/flat.png", "layers/layers.txt", "summary.txt",
} | {f"wrap/{a}_{w}.png" for a in ("start", "end", "center", "justify") for w in (140, 220)}

FONTS = {"bk_sans": [], "dejavu": ["--font", DEJAVU]}


def tree(folder):
    """Every file under `folder`, as {relative path: bytes}."""
    files = {}
    for here, _, names in os.walk(folder):
        for n in names:
            rel = os.path.relpath(os.path.join(here, n), folder).replace(os.sep, "/")
            with open(os.path.join(here, n), "rb") as f:
                files[rel] = f.read()
    return files


@pytest.fixture(scope="module", params=sorted(FONTS))
def python_files(request, tmp_path_factory):
    out = tmp_path_factory.mktemp("text_lab_py")
    r = subprocess.run([sys.executable, os.path.join(ROOT, "python", "text_lab.py"), str(out), *FONTS[request.param]],
                       capture_output=True, text=True, timeout=300)
    assert r.returncode == 0, r.stderr
    yield request.param, tree(out), r.stdout
    shutil.rmtree(out, ignore_errors=True)


def test_the_python_demo_writes_every_file(python_files):
    font, files, stdout = python_files
    assert set(files) == FILES
    summary = files["summary.txt"].decode().splitlines()
    assert summary[0] == ("fonts: bk_sans" if font == "bk_sans" else
                          "fonts: bk_sans, and DejaVu Sans (faces: 1) as serif and the fallback")
    assert "glyphs: 21 drawn from their bitmaps, the same pixels as the engine's" in summary
    assert "ui: the ellipsis label truncated" in summary
    assert stdout.splitlines()[:-1] == summary and stdout.splitlines()[-1].startswith("text_lab: done, files in ")
    assert files["glyphs/own.png"] == files["glyphs/engine.png"]
    layers = files["layers/layers.txt"].decode().splitlines()
    assert layers[0].startswith("title: 1 lines, 1 shown") and layers[1].startswith("body: 4 lines, 3 shown")


def test_the_font_changes_what_it_should(tmp_path):
    """The serif span, the fallback and the text layers' Brand family use the font file; the rest is bk_sans."""
    a, b = tmp_path / "a", tmp_path / "b"
    for out, extra in ((a, []), (b, ["--font", DEJAVU])):
        r = subprocess.run([sys.executable, os.path.join(ROOT, "python", "text_lab.py"), str(out), *extra],
                           capture_output=True, text=True, timeout=300)
        assert r.returncode == 0, r.stderr
    x, y = tree(a), tree(b)
    changed = sorted(n for n in x if x[n] != y[n])
    assert changed == ["layers/flat.png", "layers/layers.txt", "layers/text.bkimage", "styles.png", "summary.txt"]


def run_c(out, args):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = out.parent / "text_lab_c"
    if not exe.exists():
        build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-I" + os.path.join(ROOT, "include"),
                                os.path.join(ROOT, "examples", "text_lab.c"), "-L" + LIB, "-lbrightkiln", "-o",
                                str(exe)], capture_output=True, text=True)
        assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), str(out), *args], capture_output=True, text=True, env=env, timeout=300)
    assert r.returncode == 0, r.stdout + r.stderr


def test_c_writes_the_same_files(python_files, tmp_path):
    font, files, _ = python_files
    run_c(tmp_path / "c", FONTS[font])
    c = tree(tmp_path / "c")
    assert set(c) == set(files)
    assert [n for n in c if c[n] != files[n]] == []


def test_rust_writes_the_same_files(python_files, tmp_path):
    font, files, _ = python_files
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile without default features (a release build without them would replace the library the
    # other tests load)
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example", "text_lab", "--",
                        str(tmp_path / "rust"), *FONTS[font]], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    rust = tree(tmp_path / "rust")
    assert set(rust) == set(files)
    assert [n for n in rust if rust[n] != files[n]] == []
