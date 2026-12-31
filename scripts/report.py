#!/usr/bin/env python3
"""Shows what tests, fuzz runs and benches found as a web page, made with brightkiln.web.

    python3 scripts/report.py golden                      # the pictures that failed golden tests left in target/golden-failures
    python3 scripts/report.py fuzz                        # the logs in fuzz/logs and the inputs in fuzz/artifacts
    python3 scripts/report.py bench before.txt after.txt  # what two runs of benches printed (or one)

Each writes one file with everything in it, target/reports/<kind>.html or `--out`, and nothing if there is nothing to show. The library has
to be built first: `cargo build --release`. A log for `fuzz` is what a run printed:

    mkdir -p fuzz/logs; cargo +nightly fuzz run web_site -- -max_total_time=60 2>&1 | tee fuzz/logs/web_site.log
"""
import argparse
import base64
import datetime
import math
import operator
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "python"))
try:
    from brightkiln import imaging, num, web
    from brightkiln.web import el
except (ImportError, OSError) as e:
    sys.exit(f"report.py needs the library, `cargo build --release`: {e}")
finally:
    sys.path.pop(0)


def shown(text):
    """Text from a program as a page can hold it: without colours, and with other control characters as `\\x07`."""
    text = re.sub(r"\x1b\[[0-9;?]*[ -/]*[@-~]", "", text).replace("\r\n", "\n")
    return re.sub(r"[^\t\n -~\u00a0-\ud7ff\ue000-\ufffd\U00010000-\U0010ffff]", lambda m: f"\\x{ord(m.group()):02x}", text)


def near(path, folder):
    """A path from a folder it is in, else as it is."""
    path = os.path.abspath(path)
    return os.path.relpath(path, folder) if path.startswith(os.path.abspath(folder) + os.sep) else path


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def page(title, about, content):
    with open(os.path.join(ROOT, "site", "report.css"), encoding="utf-8") as f:
        css = f.read()
    made = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    return web.page(title, el("h1", title), el("p", f"{about} Made {made}.", class_="about"), content, css=css)


def table(head, rows, numbers=()):
    """A table; `numbers` are the columns that hold numbers."""
    def line(tag, cells):
        return el("tr", [el(tag, c, class_="number" if i in numbers else None) for i, c in enumerate(cells)])
    return el("div", el("table", el("thead", line("th", head)), el("tbody", [line("td", r) for r in rows])), class_="wide")


def several(n, one, more=None):
    return f"{n:,} {one if n == 1 else more or one + 's'}"


# ---- Golden images ----

def picture(raster, alt):
    b = base64.b64encode(imaging.encode(raster, "png")).decode("ascii")
    return el("img", src="data:image/png;base64," + b, alt=alt, width=raster.width, height=raster.height)


def pictures(items, class_="pictures"):
    return el("div", [el("figure", el("figcaption", name), picture(r, f"{name}: {what}")) for name, r, what in items], class_=class_)


class Difference:
    """Where two pictures of one size differ. `levels` has the largest difference of a pixel's four channels, 0 to 255, for each."""

    def __init__(self, a, b):
        self.width, self.height = w, h = a.size
        self.pixels = a.tobytes(imaging.RGBA8)
        d = bytes(map(abs, map(operator.sub, self.pixels, b.tobytes(imaging.RGBA8))))
        self.levels = m = bytes(map(max, d[0::4], d[1::4], d[2::4], d[3::4]))
        self.count, self.largest = w * h - m.count(0), max(m, default=0)
        rows = [(y, m[y * w:(y + 1) * w]) for y in range(h)]
        rows = [(y, r) for y, r in rows if r.count(0) != w]
        self.box = None  # (left, top, right, bottom)
        if rows:
            left = min(w - len(r.lstrip(b"\0")) for _, r in rows)
            self.box = left, rows[0][0], max(len(r.rstrip(b"\0")) for _, r in rows), rows[-1][0] + 1

    def picture(self):
        """The first picture, pale, with each pixel that differs in red."""
        pale = bytes(200 + v * 55 // 255 for v in range(256))
        grey = self.pixels[1::4].translate(pale)
        same = bytes([1]) + bytes(255)
        out = bytearray(b"\xff" * (4 * len(grey)))
        for i, red in enumerate((214, 0, 40)):
            # (where a pixel is the same, its grey; else the red: one of the two is 0)
            keep = self.levels.translate(same)
            out[i::4] = bytes(map(lambda k, g, red=red: g if k else red, keep, grey))
        return imaging.Raster.from_bytes(self.width, self.height, imaging.RGBA8, bytes(out))

    def part(self):
        """The part to show enlarged, if what differs is a small part: up to 96 pixels a side, around the largest difference."""
        left, top, right, bottom = self.box
        if (right - left) * (bottom - top) * 4 > self.width * self.height:
            return None
        at = self.levels.index(self.largest)
        out = []
        for low, high, size, middle in ((left, right, self.width, at % self.width), (top, bottom, self.height, at // self.width)):
            if high - low > 80:
                low, high = middle - 40, middle + 40
            low = max(0, min(low, high - 16) - 8)
            out.append((low, min(size, max(high, low + 32) + 8)))
        (left, right), (top, bottom) = out
        return left, top, right - left, bottom - top


def cut(raster, rect):
    return imaging.Raster.from_bytes(rect[2], rect[3], imaging.RGBA8, raster.tobytes(imaging.RGBA8, rect))


def failed_pictures(folder, golden):
    """The failures in a folder: a name, and the two pictures, each with its name. `ui.png` is what a test drew in place of the golden
    folder's; `lines-gpu.png` and `lines-software.png` are what the two renderers drew."""
    names = sorted(n for n in (os.listdir(folder) if os.path.isdir(folder) else ()) if n.endswith(".png"))
    for name in names:
        stem = name[:-4]
        if stem.endswith("-software") and f"{stem[:-9]}-gpu.png" in names:
            continue
        path = os.path.join(folder, name)
        if stem.endswith("-gpu") and f"{stem[:-4]}-software.png" in names:
            yield stem[:-4], ("Software", os.path.join(folder, f"{stem[:-4]}-software.png")), ("GPU", path)
        else:
            yield stem, ("Expected", os.path.join(golden, name)), ("Actual", path)


def compared(name, expected, actual):
    """The section for one failure, and what the list says of it."""
    found = {}
    for what, path in (expected, actual):
        try:
            found[what] = imaging.open(path).raster
        except (OSError, imaging.ImagingError) as e:
            found[what] = None
            problem = f"{what}: {'there is no such picture' if not os.path.exists(path) else shown(str(e))} ({near(path, ROOT)})"
    (first, a), (second, b) = found.items()
    title = el("h2", name, id=f"p-{name}")
    if a is None or b is None:
        return [title, el("p", problem, class_="bad"), pictures([(k, r, name) for k, r in found.items() if r])], problem
    if a.size != b.size:
        said = f"{a.width} × {a.height} pixels before, {b.width} × {b.height} now"
        return [title, el("p", said, class_="result"), pictures([(k, r, name) for k, r in found.items()])], said
    d = Difference(b, a)
    if not d.count:
        said = "the same now: the stored picture has been changed since"
        return [title, el("p", f"The two are {said}.")], said
    share = 100 * d.count / len(d.levels)
    said = f"{several(d.count, 'pixel')} ({'under 0.01' if share < .01 else f'{share:.2f}'}%), by up to {d.largest} of 255"
    left, top, right, bottom = d.box
    steps = [(1, 4), (5, 16), (17, 64), (65, 255)]
    counts = [sum(map(d.levels.count, range(low, high + 1))) for low, high in steps]
    difference = d.picture()
    out = [title, el("p", said[0].upper() + said[1:] + f", within x {left} to {right - 1}, y {top} to {bottom - 1}.", class_="result"),
           pictures([(first, a, name), (second, b, name), ("Difference: red where a pixel is not the same", difference, name)])]
    part = d.part()
    if part:
        out += [el("h3", f"Enlarged: {part[2]} × {part[3]} pixels from {part[0]}, {part[1]}"),
                pictures([(k, cut(r, part), f"a part of {name}") for k, r in ((first, a), (second, b), ("Difference", difference))],
                         "pictures enlarged")]
    out += [el("h3", "How large the differences are"),
            table(["Off by", "Pixels"], [[f"{low} to {high}", f"{n:,}"] for (low, high), n in zip(steps, counts) if n], (1,))]
    return out, said


def golden(options):
    failures = list(failed_pictures(options.failures, options.golden))
    if not failures:
        return None
    sections, rows = [], []
    for failure in failures:
        section, said = compared(*failure)
        sections.append(section)
        rows.append([el("a", failure[0], href="#" + web.percent_encode(f"p-{failure[0]}")), said])
    about = "Pictures that tests drew, beside those they should be. A pixel's difference is that of its channel that is off most."
    return page(f"{several(len(failures), 'picture')} not as expected", about, [table(["Picture", "What differs"], rows), sections])


# ---- Fuzz runs ----

class Run:
    """What a log and the files it left say of one target's run."""

    def __init__(self, target, log, files):
        self.target, self.log, self.files = target, log, files
        # (libFuzzer's lines: "#2048 NEW    cov: 120 ft: 300 corp: 12/340b lim: 4 exec/s: 1024 rss: 40Mb L: ...")
        self.status = {}
        for line in re.finditer(r"^#(\d+)\s+[A-Za-z]+\s+(.*)$", log, re.M):
            self.status["runs"] = int(line.group(1))
            self.status.update((k, v) for k, v in re.findall(r"(cov|ft|corp|exec/s|rss): (\S+)", line.group(2)))
        done = re.search(r"^Done (\d+) runs in (\d+) second", log, re.M)
        if done:
            self.status["runs"], self.status["seconds"] = int(done.group(1)), int(done.group(2))
        self.what = self.found(done)

    def found(self, done):
        """What went wrong, in a few words, or None."""
        panic = re.search(r"^thread .* panicked at (.*):\n(.*)", self.log, re.M)
        if panic:
            return f"panicked at {panic.group(1)}: {panic.group(2)}"
        error = re.search(r"ERROR: (?:libFuzzer|\w+Sanitizer): (.*)", self.log)
        if error:
            return {"deadly signal": "crashed (deadly signal)"}.get(error.group(1).strip(), error.group(1).strip())
        built = re.search(r"^error(?:\[E\d+\])?: .*", self.log, re.M)
        if built and not self.status:
            return f"did not build: {built.group(0)}"
        if self.files:
            return "left an input that fails"
        return None if done else "did not finish"

    def cells(self):
        s = self.status
        rate = round(s["runs"] / s["seconds"]) if s.get("seconds") else s.get("exec/s")
        runs, rate = (f"{int(v):,}" if v is not None else "" for v in (s.get("runs"), rate))
        what = [el("span", "✗ ", class_="bad"), el("a", shown(self.what), href=f"#t-{self.target}")] if self.what \
            else el("span", "✓ nothing found", class_="good")
        return [self.target, what, runs, rate, f"{int(s['cov']):,}" if "cov" in s else "", s.get("corp", "").partition("/")[0],
                s.get("rss", "").replace("Mb", " MB")]

    def section(self):
        out = [el("h2", self.target, id=f"t-{self.target}"), el("p", shown(self.what), class_="bad")]
        frames = []
        for m in re.finditer(r"^\s*#\d+ 0x\w+ in (.+?) (/\S+?):(\d+)(?::\d+)?\s*$", self.log, re.M):
            place = re.search(r"/((?:src|fuzz_targets)/.*)", m.group(2))
            if place and not re.search(r"/rustc/|/\.cargo/|/library/std/", m.group(2)):
                frames.append(f"{place.group(1)}:{m.group(3)}  {m.group(1)}")
        if frames:
            out += [el("h3", "Where, the innermost first"), el("pre", shown("\n".join(frames[:20])))]
        for path in self.files:
            with open(path, "rb") as f:
                b = f.read()
            name = near(path, ROOT).replace(os.sep, "/")
            out += [el("h3", f"{os.path.basename(path)}, {several(len(b), 'byte')}"),
                    el("p", "To run it again: ", el("code", f"cargo +nightly fuzz run -O {self.target} {name}")),
                    el("pre", dump(b[:512]) + ("\n…" if len(b) > 512 else ""))]
            if len(b) <= 4096:
                out.append(el("details", el("summary", "The same in Base64"), el("pre", base64.encodebytes(b).decode("ascii"))))
        tail = [x for x in self.log.split("\n") if not re.match(r"#\d+\s+(NEW|REDUCE|pulse|RELOAD)\b", x) and len(x) < 2000][-60:]
        if self.log:
            out.append(el("details", el("summary", "The end of the log"), el("pre", shown("\n".join(tail)))))
        return out


def dump(b):
    """Bytes as numbers and as text, 16 to a line."""
    return "\n".join(f"{i:04x}  {b[i:i + 16].hex(' '):<47}  " + "".join(chr(c) if 32 <= c < 127 else "." for c in b[i:i + 16])
                     for i in range(0, len(b), 16)) or "(nothing)"


def fuzz(options):
    logs = {n[:-4]: read(os.path.join(options.logs, n)) for n in (os.listdir(options.logs) if os.path.isdir(options.logs) else ())
            if n.endswith(".log")}
    files = {}
    for target in os.listdir(options.artifacts) if os.path.isdir(options.artifacts) else ():
        folder = os.path.join(options.artifacts, target)
        found = sorted(os.path.join(folder, n) for n in os.listdir(folder)) if os.path.isdir(folder) else []
        if found:
            files[target] = found
    runs = [Run(t, logs.get(t, ""), files.get(t, [])) for t in sorted({*logs, *files})]
    if not runs:
        return None
    runs.sort(key=lambda r: r.what is None)
    bad = [r for r in runs if r.what]
    title = f"{several(len(bad), 'fuzz target')} of {len(runs)} failed" if bad else f"{several(len(runs), 'fuzz target')}, nothing found"
    head = ["Target", "Result", "Runs", "A second", "Coverage", "Corpus", "Memory"]
    about = "Programs that gave the library random and damaged input. Coverage is how many places in the code a run reached."
    return page(title, about, [table(head, [r.cells() for r in runs], range(2, 7)), [r.section() for r in bad]])


# ---- Benches ----

UNITS = {"ms": 1, "ns/call": 1, "ns": 1, "µs": 1, "s": 1, "MB/s": -1, "GB/s": -1, "%": 0}  # (1: less is better)
CAPTIONS = "decode encode deflate inflate ratio size reading render".split()
NOT_TIMES = ("ratio", "size", "PSNR")
_VALUE = re.compile(r"(?<![\w.])(\d[\d,]*\.\d+)(?:\s*(ms|ns/call|ns|µs|s|MB/s|GB/s|%)(?![\w/]))?(?![\w.:])")


class Row:
    """One line of a bench: its place (the bench, the heading above it, its name), and its numbers as (caption, number, unit)."""

    def __init__(self, bench, heading, line):
        columns = {m.end(): m.group() for m in re.finditer(r"[^\s|]+(?: [^\s|]+)*", heading)}
        marks = re.search(r"\b(?:fnv )?([0-9a-f]{16})\b", line)
        self.mark = marks.group(1) if marks else None
        bare = re.sub(r"\([^()]*[A-Za-z][^()]*\)", lambda m: " " * len(m.group()), line)  # (words in brackets are not the row's numbers)
        found = [m for m in _VALUE.finditer(bare) if not marks or m.start() < marks.start()]
        if any(m.group(2) not in (None, "%") for m in found):
            found = [m for m in found if m.group(2)]
        self.values, at = [], 0
        for i, m in enumerate(found):
            words = " ".join(line[at:m.start()].strip(" |,:(").split())
            if i == 0:
                last = words.split(" ")[-1]
                self.name = (words[:-len(last)] if last in CAPTIONS else words).strip(" |,:")
                words = last if last in CAPTIONS else ""
            if not re.fullmatch(r"[A-Za-z][A-Za-z0-9 ]*", words):
                words = columns.get(m.end(), "") if len(columns) > 1 else ""  # (a table's column, by where it ends)
            self.values.append((words, float(m.group(1).replace(",", "")), m.group(2) or ""))
            at = m.end()
        self.place = (bench, " ".join(heading.split()).rstrip(":"), self.name) if found else None


def rows(text):
    """What a bench printed, by place. Lines of cargo and the like are left out."""
    out, bench, heading = {}, "", ""
    for line in text.replace("\r", "").split("\n"):
        started = re.match(r"(?:test (\S+) \.\.\. ?|== bench (.*)|\s*Running (?:unittests )?tests/(\w+)\.rs.*)(.*)$", line)
        if started:
            bench, heading = started.group(1) or started.group(2) or started.group(3), ""
            line = "" if started.group(2) else started.group(4)
        if not line.strip() or re.match(r"\s*(Compiling|Finished|Running|Downloading|warning|error)\b|running \d|test result|ok$|== |fnv ok", line):
            continue
        row = Row(bench, heading, line)
        if row.place:
            n = 2
            while row.place in out:  # (the same name twice)
                row.place = (*row.place[:2], f"{row.name} [{n}]")
                n += 1
            out[row.place] = row
        else:
            heading = line.rstrip()
    return out


def change(value, before, noise):
    """How much a time changed: its words, its bar, and -1 (faster), 0 or 1 (slower)."""
    caption, now, unit = value
    way = 0 if caption in NOT_TIMES else UNITS.get(unit, 1)
    if not before or not now:
        return "", None, 0
    times = now / before
    percent = 100 * (times - 1)
    if not way:
        return (f"{percent:+.1f}%" if now != before else "same"), None, 0
    slower = times if way > 0 else 1 / times
    told = 0 if abs(slower - 1) * 100 < noise else 1 if slower > 1 else -1
    words = "about the same" if not told else f"{100 * (slower - 1):.0f}% slower" if slower < 2 and told > 0 \
        else f"{slower:.1f} times the time" if told > 0 else f"{100 * (1 - slower):.0f}% less time"
    # (twice and half the time are as far from the middle; four times and more fill the bar)
    width = min(abs(math.log2(slower)) / 2, 1) * 50
    side = "more" if slower > 1 else "less"
    bar = el("div", el("i", class_=[side, "told" if told else None], style=f"width: {width:.1f}%"), class_="scale",
             title=f"{before:g} {unit}, then {now:g} {unit}: {words}")
    return words, bar, told


MILLISECONDS = {"s": 1e3, "ms": 1, "µs": 1e-3, "ns": 1e-6, "ns/call": 1e-6}


def times_chart(runs, dark):
    """A dot for each time, in milliseconds on a logarithmic scale, the rows one below the other: `runs` has (label, {name: time})."""
    names = list(dict.fromkeys(name for _, times in runs for name in times))
    chart = num.Chart(ylabel="milliseconds", yscale="log", theme="dark" if dark else "light", size=(800, 70 + 24 * len(names)))
    chart.set_sideways().set_names("x", names)
    if dark:
        chart.set_background((27, 31, 41))  # (the page's own, in site/report.css)
    for (label, times), marker in zip(runs, ("circle", "diamond")):
        rows = [(i, times[n]) for i, n in enumerate(names) if n in times]
        chart.scatter([i for i, _ in rows], [t for _, t in rows], label=label, marker=marker)
    return "data:image/svg+xml;base64," + base64.b64encode(chart.to_svg().encode()).decode("ascii")


def times(rows):
    """The first time in each row that has one, by the row's name."""
    found = ((r.name, next((v * MILLISECONDS[u] for c, v, u in r.values if u in MILLISECONDS and v > 0), None)) for r in rows)
    return {name[:40]: t for name, t in found if t and name}


def charts(runs):
    """The rows of one heading as a chart, for the page's light and dark looks; nothing if they are few or not times."""
    runs = [(label, times(rows)) for label, rows in runs]
    if not 3 <= len(runs[-1][1]) <= 100:
        return None
    return el("picture", el("source", srcset=times_chart(runs, True), media="(prefers-color-scheme: dark)"),
              el("img", src=times_chart(runs, False), alt="The times below as a chart, on a logarithmic scale", class_="chart"))


def bench(options):
    texts = [rows(read(p)) for p in options.runs]
    if not any(texts):
        return None
    if len(texts) == 1:
        groups, found = {}, {}
        for (name, heading, _), row in texts[0].items():
            found.setdefault((name, heading), []).append(row)
            groups.setdefault((name, heading), []).append(
                [row.name, ", ".join(f"{c} {v:,.10g} {u}".strip() for c, v, u in row.values), row.mark or ""])
        parts = [[el("h2", " · ".join(filter(None, g)) or "Bench"), charts([("", found[g])]), table(["Row", "Measured", "Check"], r)] for g, r in groups.items()]
        return page(f"{several(len(texts[0]), 'bench row')}", "What one run of benches printed.", parts)
    old, new = texts
    groups, counts, other, slow = {}, {-1: 0, 0: 0, 1: 0}, [], []
    for place, row in new.items():
        lines = groups.setdefault(place[:2], [])
        was = old.get(place)
        if was is not None and row.mark != was.mark:
            other.append(" · ".join(filter(None, place)))
        before = was.values if was is not None and len(was.values) == len(row.values) else [None] * len(row.values)
        for i, (b, v) in enumerate(zip(before, row.values)):
            words, bar, told = change(v, b[1], options.noise) if b else ("only in the second run", None, None)
            if bar is not None:
                counts[told] += 1
            if told == 1:
                slow.append((max(v[1] / b[1], b[1] / v[1]), " · ".join(filter(None, (*place, v[0]))), words))
            said = el("span", words, class_="bad") if told == 1 else words
            unit = f" {v[2]}" if v[2] else ""
            lines.append([row.name if i == 0 else "", v[0], f"{b[1]:,.10g}{unit}" if b else "", f"{v[1]:,.10g}{unit}", el("div", bar, class_="change"), said])
    gone = [" · ".join(filter(None, p)) for p in old if p not in new]
    parts = [el("p", f"{counts[1]} slower, {counts[-1]} faster, {counts[0]} about the same (less than {options.noise:g}% apart).", class_="result"),
             el("p", el("i", class_="key less"), "less time", el("i", class_="key more"), "more time", el("i", class_="key even"),
                "about the same. A bar that reaches its end is a quarter of the time, or four times it.")]
    if other:
        parts += [el("p", "✗ Another result, not only another time, in:", class_="bad"), el("ul", [el("li", x) for x in other])]
    if slow:
        slow.sort(key=lambda s: -s[0])
        parts += [el("h2", "Slower, the most first" + (f": 20 of {len(slow)}" if len(slow) > 20 else "")),
                  table(["Where", "Change"], [s[1:] for s in slow[:20]])]
    for (name, heading), lines in groups.items():
        both = [(label, [r for place, r in run.items() if place[:2] == (name, heading)]) for label, run in (("before", old), ("after", new))]
        parts += [el("h2", " · ".join(filter(None, (name, heading))) or "Bench"), charts(both),
                  table(["Row", "", "Before", "After", "Change", ""], lines, (2, 3))]
    if gone:
        parts += [el("h2", "Only in the first run"), el("ul", [el("li", x) for x in gone])]
    names = [os.path.basename(p) for p in options.runs]
    title = f"{counts[1]} of {several(sum(counts.values()), 'time')} slower" if counts[1] else "Nothing slower"
    return page(title, f"Two runs of benches: {names[0]}, then {names[1]}.", parts)


def main():
    options = argparse.ArgumentParser(description="Shows what tests, fuzz runs and benches found as a web page.")
    kinds = options.add_subparsers(dest="kind", required=True)
    for name, make, about in (("golden", golden, "pictures that golden tests found to differ"), ("fuzz", fuzz, "runs of fuzz targets"),
                              ("bench", bench, "one run of benches, or two side by side")):
        kind = kinds.add_parser(name, help=about)
        kind.set_defaults(make=make)
        kind.add_argument("--out", default=os.path.join(ROOT, "target", "reports", f"{name}.html"), help="the file to write")
        if name == "golden":
            kind.add_argument("--failures", default=os.path.join(ROOT, "target", "golden-failures"), help="where the tests left them")
            kind.add_argument("--golden", default=os.path.join(ROOT, "tests", "golden"), help="where the stored pictures are")
        elif name == "fuzz":
            kind.add_argument("--logs", default=os.path.join(ROOT, "fuzz", "logs"), help="<target>.log for each run")
            kind.add_argument("--artifacts", default=os.path.join(ROOT, "fuzz", "artifacts"), help="where cargo fuzz left failing inputs")
        else:
            kind.add_argument("runs", nargs="+", help="what the benches printed, before and after")
            kind.add_argument("--noise", type=float, default=10, help="percent that is no change (10)")
    options = options.parse_args()
    if options.kind == "bench" and len(options.runs) > 2:
        sys.exit("report.py: give one run of benches, or two")
    try:
        made = options.make(options)
    except OSError as e:
        sys.exit(f"report.py: {e}")
    if made is None:
        print("nothing to report")
        return
    os.makedirs(os.path.dirname(os.path.abspath(options.out)), exist_ok=True)
    with open(options.out, "w", encoding="utf-8", newline="\n") as f:
        f.write(made.dumps("html"))
    print(near(options.out, os.getcwd()))


if __name__ == "__main__":
    main()
