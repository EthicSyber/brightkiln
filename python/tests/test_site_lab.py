"""The site_lab demo: site_lab.py, site_lab.c and site_lab.rs do the same work and write the same files, byte for byte: a whole site with
its pictures, and what its pages look like. Each runs in its own temporary folder."""
import os
import shutil
import subprocess
import sys

import pytest

from demo_files import demo_path

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")


def tree(folder):
    return {p.relative_to(folder).as_posix(): p.read_bytes() for p in folder.rglob("*") if p.is_file()}


@pytest.fixture(scope="module")
def python_files(tmp_path_factory):
    folder = tmp_path_factory.mktemp("site_lab")
    r = subprocess.run([sys.executable, demo_path("site_lab.py"), str(folder / "py")], capture_output=True, timeout=120)
    assert r.returncode == 0, r.stderr.decode()
    return tree(folder / "py"), r.stdout.decode()


def test_the_python_demo_writes_every_file(python_files):
    files, stdout = python_files
    assert stdout.splitlines()[:-1] == files["summary.txt"].decode().splitlines()
    assert {n for n in files if "/" not in n} == {"look.txt", "text.txt", "summary.txt"}
    pages = {n for n in files if n.endswith(".html")}
    assert pages == {"site/index.html", "site/menu/index.html", "site/guests/index.html", "site/visit/index.html"}
    home, menu, guests = (files[n].decode() for n in ("site/index.html", "site/menu/index.html", "site/guests/index.html"))
    assert '<a href="visit/#the-tram">how to find us</a>' in home and '<source srcset="images/pot-320.webp 320w' in home.replace("type=\"image/webp\" ", "")
    assert "<td>Soup &lt;of the day&gt;" in menu and menu.count("tags-new") == 2
    assert "steal" not in guests and "<strong>plum tart</strong>" in guests
    look = files["look.txt"].decode()
    assert "  h1: block, 40.50px/48.6px, rgb(163, 68, 31), start, rgba(0, 0, 0, 0)\n" in look
    assert look.count("too pale") == 4 == look.count("from .hours on line 13")
    assert "Coffee\t2.80\n" in files["text.txt"].decode()


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    exe = tmp_path / "site_lab_c"
    build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-DBK_HTML", "-I" + os.path.join(ROOT, "include"),
                            demo_path("site_lab.c"), "-L" + LIB, "-lbrightkiln", "-lm", "-o", str(exe)], capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), str(tmp_path / "c")], capture_output=True, env=env, timeout=120)
    assert r.returncode == 0, r.stdout + r.stderr
    assert tree(tmp_path / "c") == python_files[0]


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    # the debug profile, as a release build with other features would replace the library that the other tests load
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--features", "html", "--example", "site_lab", "--",
                        str(tmp_path / "rust")], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert tree(tmp_path / "rust") == python_files[0]
