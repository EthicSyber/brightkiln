#!/usr/bin/env python3
"""Packs the HTML test suites that brightkiln's tests read.

    python3 -I scripts/gen_html_fixtures.py <web-data folder>          # write the files
    python3 -I scripts/gen_html_fixtures.py <web-data folder> --check  # compare with the committed ones

<web-data folder> is what scripts/fetch_web_data.sh packs. Python's standard library only. Written (or checked), relative
to the repository, from html5lib-tests (MIT License, tests/assets/web/LICENSE-html5lib-tests.txt):

- tests/assets/web/html_tokenizer.json.gz: {file: [[input, states, last start tag, tokens, errors]...]}, with the double
  escapes undone. Tests with a surrogate alone, which text in Rust cannot hold, are left out and counted.
- tests/assets/web/html_encoding.json.gz: {file: [[bytes as hex, the encoding's label]...]}.

and from web-platform-tests (BSD-3-Clause, tests/assets/web/LICENSE-WPT.md):

- tests/assets/web/html_trees.json.gz: {file: [[input, how many errors, the context element or "", "on", "off" or "" for
  scripting, the tree]...]}, but for the files whose pages run scripts.

`--check` compares the gzip files' contents, as zlib builds differ in the bytes.
"""
import argparse
import glob
import gzip
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "tests", "assets", "web")


def unescape(value):
    """`value` with every \\uHHHH in its strings undone."""
    if isinstance(value, str):
        text = re.sub(r"\\u([0-9A-Fa-f]{4})", lambda m: chr(int(m[1], 16)), value)
        return text.encode("utf-16", "surrogatepass").decode("utf-16", "surrogatepass")
    if isinstance(value, list):
        return [unescape(v) for v in value]
    if isinstance(value, dict):
        return {unescape(k): unescape(v) for k, v in value.items()}
    return value


def surrogates(value):
    return any("\ud800" <= c <= "\udfff" for c in json.dumps(value, ensure_ascii=False))


def tokenizer(suite):
    out, left_out = {}, 0
    for path in sorted(glob.glob(os.path.join(suite, "tokenizer", "*.test"))):
        name = os.path.basename(path)
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        if "tests" not in data:
            continue  # xmlViolation.test: what a page becomes when it is forced into XML, which brightkiln does not do
        cases = []
        for t in data["tests"]:
            source, tokens = t["input"], t["output"]
            if t.get("doubleEscaped"):
                source, tokens = unescape(source), unescape(tokens)
            if surrogates([source, tokens]):
                left_out += 1
                continue
            errors = [[e["code"], e["line"], e["col"]] for e in t.get("errors", [])]
            cases.append([source, t.get("initialStates", ["Data state"]), t.get("lastStartTag", ""), tokens, errors])
        out[name] = cases
    print(sum(map(len, out.values())), "tokenizer tests,", left_out, "left out for surrogates")
    return out


def encoding(suite):
    out = {}
    for path in sorted(glob.glob(os.path.join(suite, "encoding", "*.dat"))):
        with open(path, "rb") as f:
            text = f.read()
        cases = []
        for case in re.split(rb"(?:^|\n)#data\n", text)[1:]:
            data, label = case.split(b"\n#encoding\n")
            cases.append([data.hex(), label.split(b"\n")[0].decode()])
        out[os.path.basename(path)] = cases
    print(sum(map(len, out.values())), "encoding tests")
    return out


def trees(suite):
    out, left_out = {}, 0
    for path in sorted(glob.glob(os.path.join(suite, "html", "syntax", "parsing", "resources", "*.dat"))):
        name = os.path.basename(path)
        with open(path, encoding="utf-8", newline="") as f:
            text = "\n" + f.read()
        cases = []
        for case in re.split(r"(?:^|\n)\n?(?:#description\n(?:(?!#data).*\n)*)?#data\n", text)[1:]:
            source, rest = ("\n" + case).split("\n#errors", 1)
            rest, tree = rest.split("\n#document\n", 1)
            errors, context, script = 0, "", ""
            lines = iter(rest.split("\n"))
            for line in lines:
                if line == "#document-fragment":
                    context = next(lines)
                elif line in ("#script-on", "#script-off"):
                    script = line[len("#script-"):]
                elif line and line != "#new-errors":
                    errors += 1
            cases.append([source[1:], errors, context, script, tree.rstrip("\n")])
        if name.startswith("scripted_"):
            left_out += len(cases)
        else:
            out[name] = cases
    print(sum(map(len, out.values())), "tree tests,", left_out, "left out because they run scripts")
    return out


def main():
    args = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    args.add_argument("data")
    args.add_argument("--check", action="store_true")
    args = args.parse_args()
    suite = os.path.join(args.data, "suites", "html5lib-tests")
    with open(os.path.join(suite, "LICENSE"), "rb") as f:
        files = {"LICENSE-html5lib-tests.txt": f.read()}
    packs = {
        "html_tokenizer.json.gz": tokenizer(suite),
        "html_encoding.json.gz": encoding(suite),
        "html_trees.json.gz": trees(os.path.join(args.data, "suites", "wpt")),
    }
    for name, value in packs.items():
        files[name] = json.dumps(value, ensure_ascii=True, separators=(",", ":")).encode()
    bad = False
    for name, text in files.items():
        path = os.path.join(ASSETS, name)
        packed = name.endswith(".gz")
        if args.check:
            with (gzip.open(path) if packed else open(path, "rb")) as f:
                if f.read() != text:
                    bad = True
                    print("differs:", os.path.relpath(path, ROOT))
        elif packed:
            with open(path, "wb") as f, gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=0) as g:
                g.write(text)
        else:
            with open(path, "wb") as f:
                f.write(text)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
