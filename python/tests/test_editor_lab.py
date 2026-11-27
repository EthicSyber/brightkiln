"""The editor_lab demo: python/editor_lab.py, examples/editor_lab.c and examples/editor_lab.rs do the same work and
write the same files, byte for byte, whatever the thread count. Each runs in its own temporary folder (removed
after)."""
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
         "files/layers/05-near hill.png"}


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


def test_the_python_demo_writes_every_file(python_files):
    files, stdout = python_files
    assert set(files) == FILES
    summary = files["document/summary.txt"].decode().splitlines()
    assert summary[0] == "canvas 320x200, 8-bit, 7 layers"
    assert '3 pixels "stripes" multiply 0.500 clipped' in summary
    assert "renderer: 4 tiles drawn, 2 kept" in summary
    assert summary[-5] == "deep: 16-bit"
    assert summary[-4].startswith("scene.bkimage: ") and summary[-4].endswith(" bytes, read back equal")
    assert summary[-3:] == ["preview: 256x160", 'imported flat.png: 1 layer "Background", 320x200, 8-bit',
                            "layers: 5 files"]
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
