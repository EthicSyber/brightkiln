"""The reports (scripts/report.py) for golden images, fuzz runs and benches, made from planted failures."""
import base64
import os
import re
import subprocess
import sys

import pytest

from brightkiln import data, imaging

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import report  # noqa: E402

sys.path.pop(0)


def run(tmp_path, *arguments):
    """The page a command writes, checked for what holds for all of them, or None if it wrote none."""
    out = tmp_path / "out" / "report.html"
    done = subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "report.py"), *map(str, arguments), "--out", str(out)],
                          capture_output=True, text=True, encoding="utf-8")
    assert done.returncode == 0, done.stderr
    if not out.exists():
        assert done.stdout.strip() == "nothing to report"
        return None
    text = out.read_text(encoding="utf-8")
    page = data.Document.parse(text, "html")
    assert page.root.check_html() is None
    # one file that loads nothing and runs nothing
    assert not page.query_all("script, link, iframe, object, embed, form")
    for x in page.query_all("[src], [srcset]"):
        assert (x.attr("src") or x.attr("srcset")).startswith(("data:image/png;base64,", "data:image/svg+xml;base64,"))
    for x in page.query_all("a[href]"):
        assert x.attr("href").startswith("#")
    assert "url(" not in text and "@import" not in text
    return page


def words(page, selector):
    """The text of each, with a space between a row's cells."""
    return [" ".join(" ".join(c.text_content for c in x.query_all("td, th") or [x]).split()) for x in page.query_all(selector)]


def raster(w, h, change=()):
    """A picture of one colour, with some pixels changed: {(x, y): red}."""
    b = bytearray(b"\x20\x40\x60\xff" * (w * h))
    for (x, y), red in dict(change).items():
        b[4 * (y * w + x)] = red
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(b))


@pytest.fixture
def folders(tmp_path):
    for n in ("golden", "failures"):
        (tmp_path / n).mkdir()

    def put(folder, name, r):
        (tmp_path / folder / name).write_bytes(imaging.encode(r, "png"))
    return put, ["golden", "--failures", tmp_path / "failures", "--golden", tmp_path / "golden"]


def test_a_picture_that_differs(tmp_path, folders):
    put, command = folders
    put("golden", "ui.png", raster(200, 100))
    put("failures", "ui.png", raster(200, 100, {(50, 40): 0x23, (52, 41): 0x20 + 90}))
    page = run(tmp_path, *command)
    assert words(page, "h1") == ["1 picture not as expected"]
    assert words(page, ".result") == ["2 pixels (0.01%), by up to 90 of 255, within x 50 to 52, y 40 to 41."]
    assert words(page, "figcaption") == ["Expected", "Actual", "Difference: red where a pixel is not the same",
                                         "Expected", "Actual", "Difference"]
    assert words(page, "tbody td")[-4:] == ["1 to 4", "1", "65 to 255", "1"]
    shown = [imaging.decode(base64.b64decode(i.attr("src").partition(",")[2])).raster for i in page.query_all("img")]
    assert [s.size for s in shown[:3]] == [(200, 100)] * 3
    red = shown[2].tobytes(imaging.RGBA8)
    assert [i for i in range(200 * 100) if red[4 * i:4 * i + 3] == b"\xd6\x00\x28"] == [40 * 200 + 50, 41 * 200 + 52]
    # the part around them, from both pictures
    assert shown[3].size == shown[4].size and shown[3].width < 60
    assert shown[3].tobytes() != shown[4].tobytes()


@pytest.mark.parametrize("change", [{(0, 0): 255}, {(39, 29): 255}, {(0, 0): 255, (39, 29): 254}, {(39, 0): 33, (0, 29): 255}])
def test_differences_at_the_edges(tmp_path, folders, change):
    put, command = folders
    put("golden", "a.png", raster(40, 30))
    put("failures", "a.png", raster(40, 30, change))
    assert words(run(tmp_path, *command), ".result")[0].startswith(f"{len(change)} pixel")


def test_pictures_that_cannot_be_compared(tmp_path, folders):
    put, command = folders
    put("golden", "size.png", raster(20, 10))
    put("failures", "size.png", raster(21, 10))
    put("golden", "same.png", raster(20, 10))
    put("failures", "same.png", raster(20, 10))
    put("failures", "new <b>.png" if os.name != "nt" else "new b.png", raster(4, 4))
    put("golden", "broken.png", raster(4, 4))
    (tmp_path / "failures" / "broken.png").write_bytes(b"no picture")
    put("failures", "lines-gpu.png", raster(8, 8, {(1, 1): 9}))
    put("failures", "lines-software.png", raster(8, 8))
    rows = words(run(tmp_path, *command), "tbody tr")
    said = "\n".join(rows)
    assert "size 20 × 10 pixels before, 21 × 10 now" in said
    assert "same the same now" in said
    assert "Expected: there is no such picture" in said
    assert "broken Actual: " in said
    assert "lines 1 pixel (1.56%), by up to 23 of 255" in said
    assert "lines-" not in said


LOG = """INFO: Seed: 2411
#2\tINITED cov: 210 ft: 211 corp: 1/1b exec/s: 0 rss: 44Mb
#2048\tNEW    cov: 1312 ft: 3010 corp: 120/4kb lim: 21 exec/s: 1024 rss: 61Mb L: 20/21 MS: 1 CrossOver-
"""
CRASH = LOG + """
thread '<unnamed>' (77) panicked at src/web/url/parse.rs:88:13:
\x1b[31mindex out of bounds: <script>alert(1)</script>\x07
==77== ERROR: libFuzzer: deadly signal
    #5 0x55d3a2 in core::panicking::panic_bounds_check /rustc/abc/library/core/src/panicking.rs:271:5
    #6 0x55d3a3 in brightkiln::web::url::parse::host /home/x/brightkiln/src/web/url/parse.rs:88:13
SUMMARY: libFuzzer: deadly signal
"""


def test_fuzz_runs(tmp_path):
    logs, left = tmp_path / "logs", tmp_path / "artifacts"
    (left / "crashes").mkdir(parents=True)
    (left / "alone").mkdir()
    (left / "fine").mkdir()  # (cargo fuzz makes the folder even if nothing is found)
    logs.mkdir()
    for name, text in (("fine", LOG + "Done 4096 runs in 2 second(s)\n"), ("crashes", CRASH), ("stopped", LOG),
                       ("unbuilt", "error[E0425]: cannot find value `x`\n"), ("slow", LOG + "==1== ERROR: libFuzzer: timeout after 30 seconds\n")):
        (logs / f"{name}.log").write_text(text, encoding="utf-8")
    (left / "crashes" / "crash-1").write_bytes(b"http://\x00<b>" + bytes(range(256)) * 20)
    (left / "alone" / "oom-2").write_bytes(b"")
    page = run(tmp_path, "fuzz", "--logs", logs, "--artifacts", left)
    assert words(page, "h1") == ["5 fuzz targets of 6 failed"]
    rows = words(page, "tbody tr")
    assert rows[-1] == "fine ✓ nothing found 4,096 2,048 1,312 120 61 MB"
    assert rows[0] == "alone ✗ left an input that fails"
    assert rows[1].startswith("crashes ✗ panicked at src/web/url/parse.rs:88:13: index out of bounds: <script>alert(1)</script>\\x07 2,048")
    assert "timeout after 30 seconds" in rows[2] and "did not finish" in rows[3] and "did not build: error[E0425]" in rows[4]
    code = words(page, "pre")
    assert "src/web/url/parse.rs:88 brightkiln::web::url::parse::host" in code
    assert any(c.startswith("0000 68 74 74 70 3a 2f 2f 00 3c 62 3e 00") and c.endswith("…") for c in code)
    assert "(nothing)" in code


BEFORE = """
running 1 test
test web_bench ... html_tokens                   26.15 ms    40.1 MB/s  fnv 0123456789abcdef
html_tree                     80.00 ms    12.3 MB/s  fnv 0123456789abcdee
parse a color (short)         100.0 ns/call
gone                           1.00 ms
ok
test other ... JPEG (6 MP RGB)                     1 thread       all      bytes    PSNR
quality 50, 4:2:0                      151.8      61.4     186677   36.32 156ced128ce74110
  level 1              ratio  45.88%  deflate     50.0 MB/s
"""
AFTER = (BEFORE.replace("26.15 ms    40.1", "13.00 ms    80.7").replace("80.00 ms    12.3", "240.0 ms    4.1").replace("cdee", "cdef")
         .replace("100.0 ns", "103.0 ns").replace("gone ", "fresh").replace("61.4", "92.1").replace("36.32", "35.00").replace("50.0 MB", "25.0 MB"))


def test_benches_side_by_side(tmp_path):
    (tmp_path / "a.txt").write_text(BEFORE)
    (tmp_path / "b.txt").write_text(AFTER)
    page = run(tmp_path, "bench", tmp_path / "a.txt", tmp_path / "b.txt")
    assert words(page, ".result") == ["4 slower, 2 faster, 2 about the same (less than 10% apart)."]
    rows = words(page, "tr")
    for row in ("html_tokens 26.15 ms 13 ms 50% less time", "40.1 MB/s 80.7 MB/s 50% less time", "html_tree 80 ms 240 ms 3.0 times the time",
                "parse a color (short) 100 ns/call 103 ns/call about the same", "quality 50, 4:2:0 1 thread 151.8 151.8 about the same",
                "all 61.4 92.1 50% slower", "PSNR 36.32 35 -3.6%", "level 1 ratio 45.88 % 45.88 % same",
                "deflate 50 MB/s 25 MB/s 2.0 times the time", "fresh 1 ms only in the second run"):
        assert row in rows, (row, rows)
    assert words(page, "li") == ["web_bench · html_tree", "web_bench · gone"]  # (another check; only in the first)
    widths = {re.search(r"[\d.]+", i.attr("style")).group() for i in page.query_all("i.told.more")}
    assert "25.0" in widths and max(map(float, widths)) <= 50
    assert "4.1 MB/s" in words(run(tmp_path, "bench", tmp_path / "b.txt"), "table")[0]
    # a chart of the four times under the first heading, for each of the page's looks; none for one time, or for rates and ratios
    light, dark = page.query_all("img.chart"), page.query_all("picture source")
    assert len(light) == len(dark) == 1
    svg = base64.b64decode(light[0].attr("src").split(",")[1]).decode()
    assert all(f">{t}</text>" in svg for t in ("html_tokens", "gone", "fresh", "before", "after", "milliseconds"))
    assert "level 1" not in svg and light[0].attr("src") != dark[0].attr("srcset")


def test_nothing_to_report(tmp_path):
    (tmp_path / "empty.txt").write_text("running 0 tests\n")
    assert run(tmp_path, "golden", "--failures", tmp_path / "no") is None
    assert run(tmp_path, "fuzz", "--logs", tmp_path / "no", "--artifacts", tmp_path / "no") is None
    assert run(tmp_path, "bench", tmp_path / "empty.txt") is None


def test_the_benches_there_are():
    """Rows as the benches in `tests` print them."""
    for line, name, values in (
            ("  rle (level 6)        ratio  38.96%  deflate     80.6 MB/s  inflate    169.9 MB/s", "rle (level 6)",
             [("ratio", 38.96, "%"), ("deflate", 80.6, "MB/s"), ("inflate", 169.9, "MB/s")]),
            ("picker at scale 1.25: 9.21 ms", "picker at scale 1.25", [("", 9.21, "ms")]),
            ("1,234.5 ms", "", [("", 1234.5, "ms")])):
        row = report.Row("b", "", line)
        assert (row.name, row.values) == (name, values)
    assert report.Row("b", "", "photo-like, 8 MiB:").place is None
