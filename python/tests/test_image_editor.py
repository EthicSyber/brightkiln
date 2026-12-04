"""The image_editor demo: python/image_editor.py, examples/image_editor.c and examples/image_editor.rs run the same
script (examples/image_editor.txt) with no window and write the same files, byte for byte: six screenshots,
landscape.bkimage and landscape.png (and a settings folder of their own)."""
import os
import shutil
import subprocess
import sys

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")
FILES = {"01-new.png", "02-sky.png", "03-blur-preview.png", "04-hills.png", "05-adjusted.png", "06-info.png",
         "landscape.bkimage", "landscape.png"}
SUMMARY = "image_editor: 85 lines, 6 screenshots, quit true"


def tree(root):
    """The files directly in `root` (the settings folder left out: its recent files name the folder)."""
    out = {}
    for n in os.listdir(root):
        p = os.path.join(root, n)
        if os.path.isfile(p):
            with open(p, "rb") as f:
                out[n] = f.read()
    return out


@pytest.fixture(scope="module")
def python_files(tmp_path_factory):
    out = tmp_path_factory.mktemp("image_editor_py")
    r = subprocess.run([sys.executable, os.path.join(ROOT, "python", "image_editor.py"), "--script", str(out),
                        "--threads", "2"], capture_output=True, text=True, timeout=600)
    assert r.returncode == 0, r.stderr
    assert r.stdout.strip() == SUMMARY
    yield tree(out)
    shutil.rmtree(out, ignore_errors=True)


def test_python_writes_the_demo_files(python_files):
    assert set(python_files) == FILES
    assert os.path.isfile(os.path.join(ROOT, "examples", "image_editor.txt"))


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = tmp_path / "image_editor"
    build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-I" + os.path.join(ROOT, "include"),
                            os.path.join(ROOT, "examples", "image_editor.c"), "-L" + LIB, "-lbrightkiln", "-o",
                            str(exe)], capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), "--script", str(tmp_path / "c"), "--threads", "1"], cwd=ROOT,
                       capture_output=True, text=True, env=env, timeout=600)
    assert r.returncode == 0, r.stdout + r.stderr
    assert r.stdout.strip() == SUMMARY
    files = tree(tmp_path / "c")
    assert set(files) == FILES
    assert [n for n in files if files[n] != python_files[n]] == []


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile without default features (a release build without them would replace the library the
    # other tests load)
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example", "image_editor", "--",
                        "--script", str(tmp_path / "rust")], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert r.stdout.strip() == SUMMARY
    files = tree(tmp_path / "rust")
    assert [n for n in files if files.get(n) != python_files.get(n)] == []
    assert set(files) == FILES
