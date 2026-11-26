"""The image_lab demo: python/image_lab.py, examples/image_lab.c and examples/image_lab.rs do the same work and write
the same files, byte for byte, whatever the thread count. Each runs in its own temporary folder (removed after).

`cancelled/` (the batch cancelled from its callback) is left out of the comparison: which items finish before the
cancel takes effect depends on timing; each demo checks that run itself (cancelled, at least two items done, the
rest not run, and exactly the done items' files written)."""
import os
import shutil
import subprocess
import sys

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")

FILES = {
    "sources/scene.png", "sources/logo.png",
    "codecs/scene.png", "codecs/scene.jpg", "codecs/scene_progressive.jpg", "codecs/scene.webp",
    "codecs/scene_lossy.webp", "codecs/scene.tif", "codecs/scene.gif", "codecs/scene.bmp", "codecs/scene.qoi",
    "anim/moving.gif", "anim/moving.png", "anim/moving.webp",
    "ops/blur.png", "ops/resize.png", "ops/levels.png", "ops/grey.png", "ops/rotate.png", "ops/overlay.png",
    "pipeline.json", "pipeline/scene.png", "pipeline_normal.json",
    "batch.json", "batch_report.json", "cancel.json", "summary.txt",
} | {f"batch/scene{s}.png" for s in ("_png", "_jpg", "_progressive_jpg", "_webp", "_lossy_webp", "_tif", "_bmp", "_qoi")}


def tree(folder):
    """Every file under `folder` but those in cancelled/, as {relative path: bytes}."""
    files = {}
    for here, _, names in os.walk(folder):
        for n in names:
            rel = os.path.relpath(os.path.join(here, n), folder).replace(os.sep, "/")
            if not rel.startswith("cancelled/"):
                with open(os.path.join(here, n), "rb") as f:
                    files[rel] = f.read()
    return files


def run_python(out, *args):
    r = subprocess.run([sys.executable, os.path.join(ROOT, "python", "image_lab.py"), str(out), *args],
                       capture_output=True, text=True, timeout=300)
    assert r.returncode == 0, r.stderr
    return r.stdout


@pytest.fixture(scope="module")
def python_files(tmp_path_factory):
    out = tmp_path_factory.mktemp("image_lab_py")
    stdout = run_python(out)
    yield tree(out), stdout, out
    shutil.rmtree(out, ignore_errors=True)


def test_the_python_demo_writes_every_file(python_files):
    files, stdout, out = python_files
    assert set(files) == FILES
    assert "batch: 8 items: 8 done" in stdout and "cancelled: 8 items:" in stdout
    summary = files["summary.txt"].decode().splitlines()
    assert summary[0] == "scene.png: PNG 96x64, %d bytes, read back as rgb u8" % len(files["codecs/scene.png"])
    assert "pipeline: auto_orient > resize > unsharp_mask > overlay, 64x43" in summary
    # nothing half-written: every name in the cancelled folder is a finished file
    cancelled = sorted(os.listdir(out / "cancelled"))
    assert 2 <= len(cancelled) < 8 and all(n.endswith(".png") for n in cancelled)


def test_the_thread_count_changes_nothing(python_files, tmp_path):
    run_python(tmp_path / "one", "--threads", "1")
    assert tree(tmp_path / "one") == python_files[0]


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = tmp_path / "image_lab"
    build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-I" + os.path.join(ROOT, "include"),
                            os.path.join(ROOT, "examples", "image_lab.c"), "-L" + LIB, "-lbrightkiln", "-o",
                            str(exe)], capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), str(tmp_path / "c"), "--threads", "2"], capture_output=True, text=True, env=env,
                       timeout=300)
    assert r.returncode == 0, r.stdout + r.stderr
    files = tree(tmp_path / "c")
    assert set(files) == set(python_files[0])
    assert [n for n in files if files[n] != python_files[0][n]] == []


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile without default features (a release build without them would replace the library the
    # other tests load)
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example", "image_lab", "--",
                        str(tmp_path / "rust")], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    files = tree(tmp_path / "rust")
    assert set(files) == set(python_files[0])
    assert [n for n in files if files[n] != python_files[0][n]] == []
