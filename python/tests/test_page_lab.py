"""The page_lab demo: page_lab.py, page_lab.c and page_lab.rs do the same work and write the same files, byte for byte, for the
page beside them and for one that is odder. Each runs in its own temporary folder."""
import os
import shutil
import subprocess
import sys

import pytest

from demo_files import demo_path

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIB = os.path.join(ROOT, "target", "release")
FILES = {"read.txt", "links.txt", "styles.txt", "tags.txt", "clean.html", "clean.xml", "clean.bin", "encodings.txt", "addresses.txt",
         "summary.txt"}

# Quirks, a name that XML refuses, two bases, templates, several sheets, selectors that are none, headings that need escapes, frames
# of links that lead nowhere, and no encoding said.
ODD = """<p <"=1 onclick=x onclick=y>caf\xe9<base href="https://other.example/a/b?q"><base href=x>
<style>a:is(b, .c), #x > *::before { color: red; } b { } }</style><style>:nope { x: y } @import "a"; @media { @supports (x) { a { b: c } } }
</style><template><h2>Not here</h2><a href=t>t</a><script>1</script></template><svg><a href=#in>S</a><style>g { }</style></svg>
<h2 id="a b%&lt;">One &lt;two&gt; &amp; <!-- c -->three</h2><h2></h2><h2 id>\t Four\r\nfive </h2>
<a href="javascript:void(0)">j</a><a href=" ftp://u:p@F\xd6.example/;x ">f</a><a href="//">none</a><a href=?a=1&a=%E9&b>q</a><img src=>
<script>a</script><script src=b>"""


def tree(folder):
    return {n: (folder / n).read_bytes() for n in os.listdir(folder)}


@pytest.fixture(scope="module", params=["the page beside it", "an odd page"])
def python_files(request, tmp_path_factory):
    folder = tmp_path_factory.mktemp("page_lab")
    args = []
    if request.param == "an odd page":
        (folder / "odd.html").write_bytes(ODD.encode("latin-1"))
        args = [str(folder / "odd.html"), "https://kiln.example/odd/"]
    r = subprocess.run([sys.executable, demo_path("page_lab.py"), str(folder / "py"), *args], capture_output=True, timeout=120)
    assert r.returncode == 0, r.stderr.decode()
    return args, tree(folder / "py"), r.stdout.decode()


def test_the_python_demo_writes_every_file(python_files):
    args, files, stdout = python_files
    summary = files["summary.txt"].decode().splitlines()
    assert stdout.splitlines()[:-1] == summary and stdout.splitlines()[-1].startswith("page_lab: done, files in ")
    if args:
        assert set(files) == FILES - {"clean.xml"} and any(line.startswith("no XML: ") for line in summary)
        assert b"scripts and 1 handlers out" in files["summary.txt"]
        return
    assert set(files) == FILES
    assert summary[0] == "read: windows-1252, 4 errors, 4 headings"
    assert summary[4] == "clean: 1 scripts and 2 handlers out, the same page when read again"
    assert "  shown as: https://bücher.example/kilns" in files["links.txt"].decode().splitlines()
    assert '<li><a href="#find-us">Find us</a></li>' in files["clean.html"].decode()
    assert b"<script" not in files["clean.html"] and b"onload" not in files["clean.html"]


def test_c_writes_the_same_files(python_files, tmp_path):
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    args, files, _ = python_files
    exe = tmp_path / "page_lab_c"
    build = subprocess.run([cc, "-Wall", "-Wextra", "-Werror", "-DBK_HTML", "-I" + os.path.join(ROOT, "include"),
                            demo_path("page_lab.c"), "-L" + LIB, "-lbrightkiln", "-o", str(exe)], capture_output=True, text=True)
    assert build.returncode == 0, build.stderr
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    r = subprocess.run([str(exe), str(tmp_path / "c"), *args], capture_output=True, env=env, timeout=120)
    assert r.returncode == 0, r.stdout + r.stderr
    assert tree(tmp_path / "c") == files


def test_rust_writes_the_same_files(python_files, tmp_path):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to run the Rust demo")
    args, files, _ = python_files
    # the debug profile, as a release build with other features would replace the library that the other tests load
    r = subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--features", "html", "--example", "page_lab", "--",
                        str(tmp_path / "rust"), *args], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert tree(tmp_path / "rust") == files
