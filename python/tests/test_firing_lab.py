"""The firing_lab demo: firing_lab.py, firing_lab.c and firing_lab.rs do the same work and write the same files, byte for byte: readings, a summary and five charts. Each runs
in its own temporary folder."""
import os
import shutil
import subprocess
import sys

import pytest

from brightkiln import num
from demo_files import demo_path

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")


def files(folder):
    return {p.name: p.read_bytes() for p in folder.iterdir()}


@pytest.fixture(scope="module")
def python_files(tmp_path_factory):
    folder = tmp_path_factory.mktemp("firing_lab") / "py"
    r = subprocess.run([sys.executable, demo_path("firing_lab.py"), str(folder)], capture_output=True, timeout=120)
    assert r.returncode == 0, r.stderr.decode()
    return files(folder), r.stdout.decode()


def test_the_python_demo_writes_every_file(python_files):
    made, stdout = python_files
    assert stdout.splitlines()[:-1] == made["summary.txt"].decode().splitlines()
    assert sorted(made) == ["cooling.svg", "firing.png", "firing.svg", "noise.svg", "readings.npy", "shelf.svg", "summary.txt", "swing.svg"]
    assert num.load(made["readings.npy"]).shape == (3, 720)
    assert "it swings every 16.0 minutes" in stdout and ">spread x 10</text>" in made["firing.svg"].decode()


def test_numpy_reads_the_readings(python_files, tmp_path):
    np = pytest.importorskip("numpy")
    (tmp_path / "r.npy").write_bytes(python_files[0]["readings.npy"])
    a = np.load(tmp_path / "r.npy")
    assert a.shape == (3, 720) and abs((a[2] - a[:2].mean(axis=0)).mean() - 3.5) < 0.2


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = tmp_path / "firing_lab_c"
    build = subprocess.run([cc, "-O2", "-Wall", "-Wextra", "-Werror", "-I" + os.path.join(ROOT, "include"), demo_path("firing_lab.c"), "-L" + LIB, "-lbrightkiln", "-lm", "-o", str(exe)],
                           capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    r = subprocess.run([str(exe), str(tmp_path / "c")], capture_output=True, env=dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB), timeout=120)
    assert r.returncode == 0, r.stdout + r.stderr
    assert files(tmp_path / "c") == python_files[0]


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile, as a release build with other features would replace the library that the other tests load
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example", "firing_lab", "--", str(tmp_path / "rust")], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert files(tmp_path / "rust") == python_files[0]
