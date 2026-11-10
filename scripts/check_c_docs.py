#!/usr/bin/env python3
"""Lists the C functions in include/brightkiln.h that docs/c-api.md and docs/audio.md never mention.

The docs often name a family once and then its other members by suffix (`bk_data_node_kind`, `_len`, `_parent`):
a backticked or plain `_suffix` counts for the function it completes, trying the earlier full name's prefixes from
the longest. Usage: scripts/check_c_docs.py [prefix ...]; exits 1 when a function with one of the prefixes (all of
them by default) is not mentioned.
"""

import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
DOCS = ("docs/c-api.md", "docs/audio.md")


def header_functions(root=ROOT):
    with open(os.path.join(root, "include", "brightkiln.h"), encoding="utf-8") as f:
        return set(re.findall(r"\b(bk_[a-z0-9_]+)\s*\(", f.read()))


def mentioned(functions, root=ROOT):
    text = ""
    for name in DOCS:
        with open(os.path.join(root, name), encoding="utf-8") as f:
            text += f.read() + "\n\n"
    found = set()
    for part in re.split(r"\n\s*\n|\n- ", text):
        last = None
        for m in re.finditer(r"\b(bk_[a-z0-9_]+)|(?<![A-Za-z0-9])(_[a-z0-9_]+)", part):
            full, short = m.groups()
            if full:
                if full in functions:
                    found.add(full)
                last = full
            elif last:
                parts = last.split("_")
                for k in range(len(parts) - 1, 0, -1):
                    name = "_".join(parts[:k]) + short
                    if name in functions:
                        found.add(name)
                        break
    return found


def undocumented(prefixes=("bk_",), root=ROOT):
    functions = header_functions(root)
    missing = functions - mentioned(functions, root)
    return sorted(f for f in missing if f.startswith(tuple(prefixes)))


def main():
    prefixes = tuple(sys.argv[1:]) or ("bk_",)
    missing = undocumented(prefixes)
    for name in missing:
        print(name)
    print(f"{len(missing)} undocumented", file=sys.stderr)
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
