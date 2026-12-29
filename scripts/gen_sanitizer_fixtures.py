#!/usr/bin/env python3
"""Packs web-platform-tests' tests for the HTML Standard's sanitizer.

    python3 -I scripts/gen_sanitizer_fixtures.py <web-data folder>          # write the file
    python3 -I scripts/gen_sanitizer_fixtures.py <web-data folder> --check  # compare with the committed one

<web-data folder> is what scripts/fetch_web_data.sh packs (since 0.38). Python's standard library only. Written (or checked),
from web-platform-tests (BSD-3-Clause, tests/assets/web/LICENSE-WPT.md), is tests/assets/web/sanitizer.json.gz:

- "cases": [[input, the context element or "", the configuration as JSON or "", the tree or "TypeError"]...];
- "elements": {"svg circle": [attributes]...} and "attributes": [...], the default configuration.
"""
import argparse
import gzip
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PATH = os.path.join(ROOT, "tests", "assets", "web", "sanitizer.json.gz")
SPACES = {
    "http://www.w3.org/1999/xhtml": "",
    "http://www.w3.org/1998/Math/MathML": "math ",
    "http://www.w3.org/2000/svg": "svg ",
}


def cases(text):
    out = []
    for case in re.split(r"(?:^|\n)#data\n", text)[1:]:
        parts = re.split(r"(?:^|\n)#(document-fragment|document|config|errors|error)(?:\n|$)", case)
        named = dict(zip(parts[1::2], (p.strip("\n") for p in parts[2::2])))
        tree = named["document"].replace("{{host}}", "a.org") if "document" in named else "TypeError"
        out.append([parts[0].replace("{{host}}", "a.org"), named.get("document-fragment", ""), named.get("config", ""), tree])
    return out


def main():
    args = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    args.add_argument("data")
    args.add_argument("--check", action="store_true")
    args = args.parse_args()
    folder = os.path.join(args.data, "suites", "wpt", "sanitizer-api")

    def read(name):
        with open(os.path.join(folder, name), encoding="utf-8") as f:
            return f.read()

    found = cases(read("sethtml-tree-construction.sub.dat")) + cases(read("sethtml-safety.sub.dat"))
    for script in re.findall(r'type="html5lib-testcases">(.*?)</script>', read("sanitizer-javascript-url.html"), re.S):
        # (their page allows all that is in them)
        found += [[text, context, "{}", tree] for text, context, _, tree in cases(script)]
    text = read("sanitizer-default-config.html")
    config, _ = json.JSONDecoder().raw_decode(text, text.index("{", text.index("assert_config(")))
    names = {SPACES[e["namespace"]] + e["name"]: sorted(a["name"] for a in e["attributes"]) for e in config["elements"]}
    value = {"cases": found, "elements": names, "attributes": sorted(a["name"] for a in config["attributes"])}
    packed = json.dumps(value, ensure_ascii=True, separators=(",", ":")).encode()
    print(len(found), "cases,", len(names), "elements,", len(value["attributes"]), "attributes")
    if args.check:
        with gzip.open(PATH) as f:
            if f.read() != packed:
                sys.exit("differs: " + os.path.relpath(PATH, ROOT))
    else:
        with open(PATH, "wb") as f, gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=0) as g:
            g.write(packed)


main()
